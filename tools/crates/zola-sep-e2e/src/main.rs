//! `zola-sep-e2e`：浏览器验收门。
//!
//! 自建 CDP 客户端（WebSocket），不依赖 Playwright/Puppeteer：
//!
//! 1. 启动无头 Chrome（`--remote-debugging-port=0`，端口写进
//!    `DevToolsActivePort`）；
//! 2. 托管构建产物（`--site`）或直接访问线上源（`--url`）；
//! 3. 逐页 × 双视口导航，收集：控制台 error/warning、JS 异常、
//!    加载失败的请求、4xx/5xx 响应；
//! 4. 任何一条都算违规，报告并返回非零退出码。
//!
//! 这是“构建与线上所有页面控制台零告警/零错误”要求的常态化门。

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command as SpawnCommand;
use std::process::{Child, ExitCode, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use clap::Parser;

use serde_json::{Value, json};

mod profile;

/// 命令行参数。
#[expect(
    clippy::struct_excessive_bools,
    reason = "命令行开关是一对一的 --flag 布尔参数，拆成枚举会改变 CLI 形态"
)]
#[derive(Parser, Debug)]
#[command(about = "浏览器验收门：控制台零告警/零错误 + 无失败请求")]
struct Args {
    /// 构建产物目录（public/）；与 --url 二选一。
    #[arg(long)]
    site: Option<PathBuf>,
    /// 线上站点源（如 <https://doc.bsdcn.org）；与> --site 二选一。
    #[arg(long)]
    url: Option<String>,
    /// 页面清单文件（每行一个路径，如 /book/…/）；本地模式缺省时爬取全部
    /// HTML，线上模式缺省时只测首页。
    #[arg(long)]
    pages: Option<PathBuf>,
    /// 抽样页数（0 = 全量）。
    #[arg(long, default_value_t = 0)]
    sample: usize,
    /// 视口：desktop / mobile / both。
    #[arg(long, default_value = "both")]
    viewport: String,
    /// Chrome 可执行文件路径；缺省按常见位置探测。
    #[arg(long)]
    chrome: Option<PathBuf>,
    /// 覆盖浏览器 User-Agent（线上站点经 Cloudflare 等代理时用普通 Chrome UA）。
    #[arg(long)]
    user_agent: Option<String>,
    /// 以有头模式启动 Chrome（本地人工排查线上站点时使用；CI 保持无头）。
    #[arg(long)]
    headed: bool,
    /// 每页加载后依次操作搜索弹窗、外观切换、移动端菜单、复制按钮与图片放大，
    /// 再收集控制台消息（默认只做加载验收）。
    #[arg(long)]
    interact: bool,
    /// 禁用 JavaScript 后加载页面，验证渐进增强：正文与导航仍可见。开启时
    /// 自动关闭 --interact（交互依赖脚本）。
    #[arg(long = "no-js")]
    no_js: bool,
    /// JSON 报告输出路径（可选）。
    #[arg(long)]
    out: Option<PathBuf>,
    /// 本地模式监听的端口；0 表示随机端口。需要与构建时的 `base_url` 端口一致。
    #[arg(long, default_value_t = 0)]
    port: u16,
    /// 每页加载后的静默等待（毫秒）。
    #[arg(long, default_value_t = 1200)]
    settle_ms: u64,
    /// 性能采样模式：把 CPU profile、Web 指标与 SVG 火焰图写入该目录。
    #[arg(long, value_name = "DIR")]
    profile_dir: Option<PathBuf>,
    /// 采样模式：load（冷加载）、search（首次搜索）、scroll（滚动）或 all，可逗号分隔。
    #[arg(long = "profile-mode", value_delimiter = ',', default_value = "load")]
    profile_modes: Vec<String>,
    /// 采样产物的文件名前缀；默认本地为 local、线上为 deploy。
    #[arg(long, default_value = "")]
    profile_label: String,
    /// 采样页面路径（配合 --url 或 --site）；默认 /。
    #[arg(long, default_value = "/")]
    profile_path: String,
    /// 把已有的 V8 .cpuprofile 转成 SVG 火焰图（不需要启动浏览器）。
    #[arg(long, value_name = "FILE")]
    flamegraph: Option<PathBuf>,
    /// 火焰图输出路径（配合 --flamegraph）。
    #[arg(long, value_name = "FILE")]
    flamegraph_out: Option<PathBuf>,
    /// 火焰图标题。
    #[arg(long, default_value = "CPU profile")]
    flamegraph_title: String,
    /// 单页超时（毫秒）。
    #[arg(long, default_value_t = 30_000)]
    timeout_ms: u64,
    /// 只托管 `--site` 的静态文件并阻塞服务，不启动浏览器。供 Lighthouse CI
    /// 等外部工具在本地构建产物上采样（与验收测试共用同一静态服务器）。
    #[arg(long)]
    serve_only: bool,
}

fn out_line(args: std::fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stdout(), "{args}");
}

fn err_line(args: std::fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stderr(), "{args}");
}

fn instant_after(duration: Duration) -> anyhow::Result<Instant> {
    Instant::now()
        .checked_add(duration)
        .ok_or_else(|| anyhow::anyhow!("超时时间溢出"))
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args) {
        Ok(0) => {
            out_line(format_args!("e2e: 通过（控制台零告警/零错误，无失败请求）"));
            ExitCode::SUCCESS
        }
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            err_line(format_args!("e2e: {error}"));
            ExitCode::from(2)
        }
    }
}

#[derive(Clone)]
struct PageSpec {
    url: String,
}

/// 确定性抽样：均匀取点，保证每次运行覆盖相同页面。
fn sample_pages(pages: Vec<PageSpec>, sample: usize) -> anyhow::Result<Vec<PageSpec>> {
    if sample == 0 || sample >= pages.len() {
        return Ok(pages);
    }
    let total = pages.len();
    let mut sampled = Vec::with_capacity(sample);
    for index in 0..sample {
        let numerator = index
            .checked_mul(total)
            .ok_or_else(|| anyhow::anyhow!("抽样索引溢出"))?;
        let position = numerator
            .checked_div(sample)
            .ok_or_else(|| anyhow::anyhow!("抽样步长为零"))?;
        let page = pages
            .get(position)
            .ok_or_else(|| anyhow::anyhow!("抽样索引越界"))?;
        sampled.push(page.clone());
    }
    Ok(sampled)
}

fn run(args: &Args) -> anyhow::Result<u8> {
    if args.serve_only {
        let site = args
            .site
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("--serve-only 需要 --site"))?;
        let site = site
            .canonicalize()
            .map_err(|e| anyhow::anyhow!("站点目录 {} 不存在: {e}", site.display()))?;
        let server = Server::start(&site, args.port)?;
        out_line(format_args!("serving http://127.0.0.1:{}", server.port));
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }
    if args.profile_dir.is_some() || args.flamegraph.is_some() {
        return profile::run(args);
    }
    let (pages, server) = match (&args.site, args.url.as_deref()) {
        (Some(_), Some(_)) => anyhow::bail!("--site 与 --url 只能给一个"),
        (None, None) => anyhow::bail!("需要 --site 或 --url"),
        (Some(site), None) => {
            let site = site
                .canonicalize()
                .map_err(|e| anyhow::anyhow!("站点目录 {} 不存在: {e}", site.display()))?;
            let pages = collect_pages(&site, args.pages.as_deref())?;
            (pages, Some(Server::start(&site, args.port)?))
        }
        (None, Some(origin)) => {
            anyhow::ensure!(
                origin.starts_with("http://") || origin.starts_with("https://"),
                "--url 必须是 http(s) 源: {origin}"
            );
            (collect_remote_pages(args.pages.as_deref())?, None)
        }
    };
    anyhow::ensure!(!pages.is_empty(), "没有可验收的页面");
    let pages = sample_pages(pages, args.sample)?;

    if !matches!(args.viewport.as_str(), "desktop" | "mobile" | "both") {
        anyhow::bail!("未知视口: {}（可选 desktop、mobile、both）", args.viewport);
    }
    let viewports: &[(&str, u32, u32, bool)] = match args.viewport.as_str() {
        "desktop" => &[("desktop", 1440, 900, false)],
        "mobile" => &[("mobile", 390, 844, true)],
        _ => &[("desktop", 1440, 900, false), ("mobile", 390, 844, true)],
    };

    let chrome = Chrome::launch(
        args.chrome.as_deref(),
        args.user_agent.as_deref(),
        args.headed,
    )?;
    let mut cdp = Cdp::connect(&chrome.ws_url())?;

    let mut report: Vec<Value> = Vec::new();
    let mut violations = 0usize;

    for (index, page) in pages.iter().enumerate() {
        let url = match &server {
            Some(server) => server.url(&page.url),
            None => remote_url(args.url.as_deref().unwrap_or_default(), &page.url),
        };
        for (name, width, height, mobile) in viewports {
            let outcome = audit_page(&mut cdp, &url, *width, *height, *mobile, args)?;
            let count = outcome.len();
            violations = violations.saturating_add(count);
            report.push(json!({
                "page": page.url,
                "viewport": name,
                "violations": outcome,
            }));
            if count > 0 {
                out_line(format_args!("✗ {name} {}（{count} 条）", page.url));
                for item in outcome.iter().take(5) {
                    out_line(format_args!("    {}", compact(item)));
                }
            } else {
                out_line(format_args!("✓ {name} {}", page.url));
            }
        }
        let _ = index;
    }

    if let Some(out) = &args.out {
        std::fs::write(out, serde_json::to_vec_pretty(&report)?)?;
    }

    if violations > 0 {
        out_line(format_args!("e2e: {violations} 条违规"));
        Ok(1)
    } else {
        Ok(0)
    }
}

fn compact(item: &Value) -> String {
    let text = item
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .replace('\n', " ");
    let truncated: String = text.chars().take(160).collect();
    truncated
}

/// 收集站点里全部 HTML 页面（目录形式与独立文件）。
fn collect_pages(site: &Path, list: Option<&Path>) -> anyhow::Result<Vec<PageSpec>> {
    if let Some(list) = list {
        return read_page_list(list);
    }
    let mut out = Vec::new();
    walk(site, site, &mut out)?;
    out.sort_by(|a, b| a.url.cmp(&b.url));
    Ok(out)
}

/// 线上模式的页面清单：`--pages` 给出路径列表，缺省只测首页。
///
/// 不在这里抓 sitemap：验收二进制不引入 HTTP 客户端，页面清单由调用方
/// 用 `curl https://…/sitemap.xml` 之类的工具准备好，保持零额外依赖。
fn collect_remote_pages(list: Option<&Path>) -> anyhow::Result<Vec<PageSpec>> {
    match list {
        Some(list) => read_page_list(list),
        None => Ok(vec![PageSpec {
            url: "/".to_string(),
        }]),
    }
}

/// 读取页面清单文件（每行一个路径或完整 URL，`#` 开头为注释）。
fn read_page_list(list: &Path) -> anyhow::Result<Vec<PageSpec>> {
    let text = std::fs::read_to_string(list)?;
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| PageSpec {
            url: line.to_string(),
        })
        .collect())
}

/// 把页面路径拼到线上源上；完整 URL 原样返回。
fn remote_url(origin: &str, path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    let origin = origin.trim_end_matches('/');
    if path.starts_with('/') {
        format!("{origin}{path}")
    } else {
        format!("{origin}/{path}")
    }
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<PageSpec>) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        // 不跟随符号链接目录（与审计器的目录遍历一致，避免越出站点目录）。
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && (name == "pagefind" || name == "fonts" || name.starts_with('.'))
            {
                continue;
            }
            walk(root, &path, out)?;
        } else if file_type.is_file() && path.extension().and_then(|e| e.to_str()) == Some("html") {
            let relative = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            let url = if relative == "index.html" {
                "/".to_string()
            } else if let Some(stripped) = relative.strip_suffix("index.html") {
                format!("/{stripped}")
            } else {
                format!("/{relative}")
            };
            out.push(PageSpec { url });
        }
    }
    Ok(())
}

/// 极简静态文件服务器：只为验收服务，不追求通用。
struct Server {
    port: u16,
}

impl Server {
    fn start(site: &Path, port: u16) -> anyhow::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let port = listener.local_addr()?.port();
        let site = site.to_path_buf();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let site = site.clone();
                std::thread::spawn(move || handle_connection(stream, &site));
            }
        });
        Ok(Server { port })
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }
}

fn handle_connection(mut stream: TcpStream, site: &Path) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(stream) => stream,
        Err(_) => return,
    });
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/").to_string();
    if method != "GET" && method != "HEAD" {
        let _ = write_response(&mut stream, 405, "text/plain", b"method not allowed", false);
        return;
    }
    let head_only = method == "HEAD";
    // 读完请求头再响应。
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok() && line != "\r\n" && line != "\n" {
        line.clear();
    }
    // Drop the query string, decode the path, then map it segment by segment
    // so `..`, backslashes and NUL can never leave the site directory. A
    // canonical containment check rejects symlinks pointing outside as well.
    let path_only = path.split(['?', '#']).next().unwrap_or("/");
    let decoded = url_decode(path_only);
    let mut target = site.to_path_buf();
    let mut unsafe_path = false;
    for part in decoded.trim_start_matches('/').split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains('\\') || part.contains('\0') {
            unsafe_path = true;
            break;
        }
        target.push(part);
    }
    if unsafe_path {
        let _ = write_response(&mut stream, 400, "text/plain", b"bad path", head_only);
        return;
    }
    if decoded.ends_with('/') {
        target = target.join("index.html");
    }
    let inside_site = match (std::fs::canonicalize(site), std::fs::canonicalize(&target)) {
        (Ok(site_real), Ok(real)) => real.starts_with(&site_real),
        _ => false,
    };
    let mut status = 200u16;
    if !inside_site || !target.exists() {
        target = site.join("404.html");
        status = 404;
    }
    if !target.exists() {
        let _ = write_response(&mut stream, 404, "text/plain", b"not found", head_only);
        return;
    }
    let mime = match target.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("xml") => "application/xml; charset=utf-8",
        Some("txt") => "text/plain; charset=utf-8",
        Some("webmanifest") => "application/manifest+json",
        _ => "application/octet-stream",
    };
    match std::fs::read(&target) {
        Ok(body) => {
            let _ = write_response(&mut stream, status, mime, &body, head_only);
        }
        Err(_) => {
            let _ = write_response(&mut stream, 500, "text/plain", b"read error", head_only);
        }
    }
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    mime: &str,
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        _ => "Error",
    };
    stream.write_all(
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .as_bytes(),
    )?;
    if !head_only {
        stream.write_all(body)?;
    }
    Ok(())
}

fn url_decode(input: &str) -> String {
    fn hex(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte.wrapping_sub(b'0')),
            b'a'..=b'f' => Some(byte.wrapping_sub(b'a').wrapping_add(10)),
            b'A'..=b'F' => Some(byte.wrapping_sub(b'A').wrapping_add(10)),
            _ => None,
        }
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while let Some(byte) = bytes.get(index).copied() {
        if byte == b'%'
            && index.checked_add(3).is_some_and(|end| end <= bytes.len())
            && let (Some(high), Some(low)) = (
                index
                    .checked_add(1)
                    .and_then(|at| bytes.get(at))
                    .copied()
                    .and_then(hex),
                index
                    .checked_add(2)
                    .and_then(|at| bytes.get(at))
                    .copied()
                    .and_then(hex),
            )
        {
            out.push((high << 4) | low);
            index = index.saturating_add(3);
            continue;
        }
        out.push(byte);
        index = index.saturating_add(1);
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 无头 Chrome 进程与它的调试端口。
struct Chrome {
    child: Child,
    port: u16,
    user_data: PathBuf,
}

impl Drop for Chrome {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.user_data);
    }
}

impl Chrome {
    fn launch(
        explicit: Option<&Path>,
        user_agent: Option<&str>,
        headed: bool,
    ) -> anyhow::Result<Self> {
        let program = explicit
            .map(PathBuf::from)
            .or_else(|| std::env::var("CHROME_PATH").ok().map(PathBuf::from))
            .unwrap_or_else(find_chrome);
        let user_data = std::env::temp_dir().join(format!(
            "zola-sep-e2e-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis()
        ));
        std::fs::create_dir_all(&user_data)?;
        let mut child = SpawnCommand::new(&program)
            .args(if headed {
                vec!["--window-size=1440,900"]
            } else {
                vec!["--headless=new"]
            })
            .arg("--remote-debugging-port=0")
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg("--disable-gpu")
            .arg("--disable-extensions")
            .arg("--disable-background-networking")
            .arg(format!("--user-data-dir={}", user_data.display()))
            .args(match user_agent {
                Some(ua) => vec![format!("--user-agent={ua}")],
                None => Vec::new(),
            })
            .args(if std::env::var("CI").as_deref() == Ok("true") {
                vec!["--no-sandbox"]
            } else {
                Vec::new()
            })
            .arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| anyhow::anyhow!("无法启动 Chrome ({}): {error}", program.display()))?;
        let port = wait_for_port(&user_data, Duration::from_secs(20));
        if port == 0 {
            let _ = child.kill();
            anyhow::bail!("Chrome 未在超时内写出 DevToolsActivePort");
        }
        Ok(Chrome {
            child,
            port,
            user_data,
        })
    }

    fn ws_url(&self) -> String {
        // DevToolsActivePort 第一行是端口，第二行是浏览器级 ws 路径。
        let text =
            std::fs::read_to_string(self.user_data.join("DevToolsActivePort")).unwrap_or_default();
        let path = text.lines().nth(1).unwrap_or("").trim();
        if path.is_empty() {
            format!("ws://127.0.0.1:{}/devtools/browser", self.port)
        } else {
            format!("ws://127.0.0.1:{}{}", self.port, path)
        }
    }
}

fn wait_for_port(user_data: &Path, timeout: Duration) -> u16 {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Ok(text) = std::fs::read_to_string(user_data.join("DevToolsActivePort"))
            && let Some(first) = text.lines().next()
            && let Ok(port) = first.trim().parse::<u16>()
        {
            return port;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    0
}

fn find_chrome() -> PathBuf {
    let candidates = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files\Google\Chrome Beta\Application\chrome.exe",
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    ];
    for candidate in candidates {
        let path = PathBuf::from(candidate);
        if path.exists() {
            return path;
        }
    }
    PathBuf::from("chrome")
}

/// CDP 客户端：全部套接字 I/O 都在泵线程里，主线程通过通道收发。
///
/// 命令按 `id` 应答进 `responses`，事件按方法名进 `events`；套接字的读
/// 超时设为 100ms，泵线程在"没有消息"的间隙继续取命令，避免为每个命令
/// 单独做一次阻塞往返。
struct Cdp {
    next_id: AtomicU64,
    commands: mpsc::Sender<Command>,
    responses: mpsc::Receiver<Response>,
    events: mpsc::Receiver<(String, Value)>,
    #[expect(dead_code)]
    pump: std::thread::JoinHandle<()>,
}

struct Command {
    id: u64,
    session: Option<String>,
    method: String,
    params: Value,
}

struct Response {
    id: u64,
    result: Result<Value, String>,
}

/// 正常关闭（浏览器退出、对端重置连接）不算错误，不打印。
///
/// Windows 关闭 Chrome 时读端会得到 `os error 10054`
/// （`WSAECONNRESET` → `ConnectionReset`）；Linux 上是 EOF 或
/// `ConnectionAborted`。这些都是收尾现象，不是验收失败。
fn is_closed(error: &tungstenite::Error) -> bool {
    match error {
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => true,
        tungstenite::Error::Io(io) => matches!(
            io.kind(),
            std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::UnexpectedEof
        ),
        _ => false,
    }
}

impl Cdp {
    fn connect(url: &str) -> anyhow::Result<Self> {
        let (socket, _response) =
            tungstenite::connect(url).map_err(|error| anyhow::anyhow!("无法连接 CDP: {error}"))?;
        // 读超时 100ms：泵线程靠它实现"读一下、看一眼命令队列"的循环。
        if let tungstenite::stream::MaybeTlsStream::Plain(stream) = socket.get_ref() {
            stream.set_read_timeout(Some(Duration::from_millis(100)))?;
        }
        let (command_sender, command_receiver) = mpsc::channel::<Command>();
        let (response_sender, responses) = mpsc::channel::<Response>();
        let (event_sender, events) = mpsc::channel::<(String, Value)>();
        let pump = std::thread::spawn(move || {
            let mut socket = socket;
            loop {
                // 1) 有命令就发。
                match command_receiver.try_recv() {
                    Ok(command) => {
                        let mut message = json!({ "id": command.id, "method": command.method, "params": command.params });
                        if let Some(session) = &command.session
                            && let Some(map) = message.as_object_mut()
                        {
                            map.insert("sessionId".to_string(), json!(session));
                        }
                        if let Err(error) =
                            socket.send(tungstenite::Message::Text(message.to_string().into()))
                        {
                            if !is_closed(&error) {
                                err_line(format_args!("[e2e 泵] 发送失败: {error}"));
                            }
                            break;
                        }
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        // The CDP owner was dropped: normal shutdown.
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                // 2) 读一条消息（读超时视为空闲）。
                let idle = match socket.read() {
                    Ok(tungstenite::Message::Text(text)) => Some(text.to_string()),
                    Ok(tungstenite::Message::Binary(data)) => {
                        Some(String::from_utf8_lossy(&data).into_owned())
                    }
                    Ok(tungstenite::Message::Ping(payload)) => {
                        let _ = socket.send(tungstenite::Message::Pong(payload));
                        None
                    }
                    Ok(_) => None,
                    Err(tungstenite::Error::Io(error))
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            || error.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        None
                    }
                    Err(error) if is_closed(&error) => break,
                    Err(error) => {
                        err_line(format_args!("[e2e 泵] 读取失败: {error}"));
                        break;
                    }
                };
                let Some(text) = idle else {
                    continue;
                };
                let Ok(value) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                if let Some(id) = value.get("id").and_then(Value::as_u64) {
                    let result = match value.get("error") {
                        Some(error) => Err(error.to_string()),
                        None => Ok(value.get("result").cloned().unwrap_or(Value::Null)),
                    };
                    if response_sender.send(Response { id, result }).is_err() {
                        break;
                    }
                } else if let (Some(method), Some(params)) = (
                    value.get("method").and_then(Value::as_str),
                    value.get("params").cloned(),
                ) && event_sender.send((method.to_string(), params)).is_err()
                {
                    break;
                }
            }
        });
        Ok(Cdp {
            next_id: AtomicU64::new(1),
            commands: command_sender,
            responses,
            events,
            pump,
        })
    }

    fn send(&self, session: Option<&str>, method: &str, params: Value) -> anyhow::Result<u64> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        self.commands
            .send(Command {
                id,
                session: session.map(String::from),
                method: method.to_string(),
                params,
            })
            .map_err(|error| anyhow::anyhow!("CDP 泵线程已退出: {error}"))?;
        Ok(id)
    }

    /// 等待指定 id 的应答；期间的事件留在队列里，由调用方消费。
    fn wait_for(&self, id: u64, deadline: Instant) -> anyhow::Result<Value> {
        loop {
            anyhow::ensure!(Instant::now() < deadline, "CDP 应答超时");
            match self.responses.recv_timeout(Duration::from_millis(200)) {
                Ok(response) if response.id == id => {
                    return response
                        .result
                        .map_err(|error| anyhow::anyhow!("CDP 错误: {error}"));
                }
                Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {
                    // 别的 id（上一个会话的迟到应答）丢弃；超时则回到循环顶部重试。
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    anyhow::bail!("CDP 泵线程已退出")
                }
            }
        }
    }

    fn drain(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        while let Ok(message) = self.events.try_recv() {
            out.push(message);
        }
        out
    }

    fn recv_timeout(&self, timeout: Duration) -> Option<(String, Value)> {
        self.events.recv_timeout(timeout).ok()
    }
}

/// 单页验收：返回违规清单（json 对象数组）。
fn audit_page(
    cdp: &mut Cdp,
    url: &str,
    width: u32,
    height: u32,
    mobile: bool,
    args: &Args,
) -> anyhow::Result<Vec<Value>> {
    audit_page_attempt(cdp, url, width, height, mobile, args, 0)
}

/// 页面加载后的交互脚本：打开再关闭搜索、切换外观并还原、移动端开关菜单、
/// 点击复制按钮与图片放大。只操作页面上存在的控件，不依赖固定页面。
const INTERACT_SCRIPT: &str = r#"
(async () => {
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const q = (selector) => document.querySelector(selector);
  const out = { search: null, appearance: null, menu: null, copy: null, zoom: null };
  try {
    const openSearch = q('[data-search-open]');
    if (openSearch) {
      const s = { opened: false, typed: false, settled: false, results: 0, emptyShown: false, closed: false };
      out.search = s;
      openSearch.click();
      await wait(250);
      s.opened = !!q('#VPSearchInput');
      const input = q('#VPSearchInput');
      if (input) {
        s.typed = true;
        input.focus();
        input.value = '部署';
        input.dispatchEvent(new Event('input', { bubbles: true }));
        await wait(1500);
        s.results = document.querySelectorAll('#VPSearchList [command-item]').length;
        const empty = q('[data-search-empty]');
        s.emptyShown = !!empty && !empty.hidden;
        s.settled = s.results > 0 || s.emptyShown;
      }
      const close = q('[data-search-close]');
      if (close) close.click();
      await wait(200);
      const modal = q('#VPSearchModal');
      s.closed = !modal || modal.hidden;
    }
    const toggle = q('[data-appearance-toggle]');
    if (toggle) {
      const before = document.documentElement.classList.contains('dark');
      const s = { opened: false, darkApplied: false, restored: false };
      out.appearance = s;
      toggle.click();
      await wait(120);
      s.opened = toggle.getAttribute('aria-expanded') === 'true';
      const dark = q('[data-appearance-option="dark"]');
      if (dark) {
        dark.click();
        await wait(80);
        s.darkApplied = document.documentElement.classList.contains('dark');
      }
      toggle.click();
      await wait(120);
      const auto = q('[data-appearance-option="auto"]');
      if (auto) auto.click();
      await wait(80);
      s.restored = document.documentElement.classList.contains('dark') === before;
    }
    const burger = q('[data-nav-toggle]');
    if (burger && burger.offsetParent !== null) {
      const s = { opened: false, closed: false };
      out.menu = s;
      burger.click();
      await wait(200);
      s.opened = burger.getAttribute('aria-expanded') === 'true';
      burger.click();
      await wait(200);
      s.closed = burger.getAttribute('aria-expanded') !== 'true';
    }
    const copy = q('.vp-doc pre.giallo button.copy');
    if (copy) {
      const s = { feedback: false };
      out.copy = s;
      copy.click();
      await wait(350);
      s.feedback = copy.classList.contains('copied');
    }
    const image = q('.vp-doc img:not(a img):not([data-no-zoom])');
    if (image) {
      const s = { opened: false };
      out.zoom = s;
      image.click();
      await wait(300);
      s.opened = !!q('.medium-zoom-overlay') || !!q('.medium-zoom-image--opened');
      const overlay = q('.medium-zoom-overlay');
      if (overlay) overlay.click();
      await wait(200);
    }
  } catch (error) {
    return { error: String(error) };
  }
  return out;
})()
"#;

/// 把 --user-agent 同时写入 UA 与 UA 客户端提示元数据。
///
/// 只传 --user-agent 时 Chrome 仍会在 `Sec-CH-UA` 里暴露 `HeadlessChrome`，
/// 经 Cloudflare 代理的站点会据此把无头浏览器送进挑战页；把 brands 换成
/// 普通 Chrome 后，`zola-sep-e2e --url` 才能稳定验收真实页面。
pub(crate) fn apply_user_agent(
    cdp: &Cdp,
    session: &str,
    user_agent: &str,
    deadline: Instant,
) -> anyhow::Result<()> {
    let major = user_agent
        .split("Chrome/")
        .nth(1)
        .and_then(|rest| rest.split('.').next())
        .filter(|value| !value.is_empty())
        .unwrap_or("143");
    let full = format!("{major}.0.0.0");
    let params = json!({
        "userAgent": user_agent,
        "acceptLanguage": "zh-CN,zh;q=0.9,en;q=0.8",
        "platform": "Windows",
        "userAgentMetadata": {
            "brands": [
                { "brand": "Google Chrome", "version": major },
                { "brand": "Chromium", "version": major },
                { "brand": "Not_A Brand", "version": "24" }
            ],
            "fullVersionList": [
                { "brand": "Google Chrome", "version": full },
                { "brand": "Chromium", "version": full },
                { "brand": "Not_A Brand", "version": "24.0.0.0" }
            ],
            "fullVersion": full,
            "platform": "Windows",
            "platformVersion": "10.0.0",
            "architecture": "x86",
            "model": "",
            "mobile": false
        }
    });
    let id = cdp.send(Some(session), "Emulation.setUserAgentOverride", params)?;
    cdp.wait_for(id, deadline)?;
    Ok(())
}

/// 判断当前文档是不是 Cloudflare 等代理的挑战页，而不是目标页面。
fn is_challenge_page(cdp: &Cdp, session: &str, deadline: Instant) -> bool {
    let Ok(id) = cdp.send(
        Some(session),
        "Runtime.evaluate",
        json!({
            "expression": "(() => { const t = (document.title || '').toLowerCase(); return /just a moment|attention required|请稍候/.test(t) || !!document.querySelector('#challenge-error-text, #challenge-running, #challenge-stage, #cf-challenge-running'); })()",
            "returnByValue": true,
        }),
    ) else {
        return false;
    };
    cdp.wait_for(id, deadline)
        .ok()
        .and_then(|value| value.pointer("/result/value").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn url_origin(url: &str) -> String {
    if let Some((scheme, rest)) = url.split_once("://") {
        let host = rest.split('/').next().unwrap_or(rest);
        format!("{scheme}://{host}")
    } else {
        url.to_string()
    }
}

fn open_page(cdp: &Cdp, deadline: Instant) -> anyhow::Result<(String, String)> {
    let result = cdp.send(None, "Target.createTarget", json!({ "url": "about:blank" }))?;
    let target = cdp.wait_for(result, deadline)?;
    let target_id = target
        .get("targetId")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("createTarget 未返回 targetId"))?
        .to_string();
    let attached = cdp.send(
        None,
        "Target.attachToTarget",
        json!({ "targetId": target_id, "flatten": true }),
    )?;
    let attached = cdp.wait_for(attached, deadline)?;
    let session = attached
        .get("sessionId")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("attachToTarget 未返回 sessionId"))?
        .to_string();
    for method in [
        "Page.enable",
        "Runtime.enable",
        "Log.enable",
        "Network.enable",
        "Audits.enable",
    ] {
        let id = cdp.send(Some(&session), method, json!({}))?;
        cdp.wait_for(id, deadline)?;
    }
    Ok((target_id, session))
}

fn configure_page(
    cdp: &Cdp,
    session: &str,
    url: &str,
    viewport: (u32, u32, bool),
    args: &Args,
    deadline: Instant,
) -> anyhow::Result<()> {
    let (width, height, mobile) = viewport;
    if args.interact && !args.no_js {
        // The copy-button check clicks a real button and waits for the
        // "Copied" feedback; grant clipboard access for this origin and make
        // sure the tab has focus so `execCommand('copy')` works headless too.
        let origin = url_origin(url);
        if let Ok(id) = cdp.send(
            None,
            "Browser.grantPermissions",
            json!({
                "origin": origin,
                "permissions": ["clipboardReadWrite", "clipboardSanitizedWrite"],
            }),
        ) {
            let _ = cdp.wait_for(id, deadline);
        }
        if let Ok(id) = cdp.send(Some(session), "Page.bringToFront", json!({})) {
            let _ = cdp.wait_for(id, deadline);
        }
    }
    if let Some(ua) = args.user_agent.as_deref() {
        apply_user_agent(cdp, session, ua, deadline)?;
    }
    let id = cdp.send(
        Some(session),
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": width,
            "height": height,
            "deviceScaleFactor": if mobile { 3 } else { 1 },
            "mobile": mobile,
        }),
    )?;
    cdp.wait_for(id, deadline)?;

    if args.no_js {
        let id = cdp.send(
            Some(session),
            "Emulation.setScriptExecutionDisabled",
            json!({ "value": true }),
        )?;
        cdp.wait_for(id, deadline)?;
    }
    cdp.drain();
    let id = cdp.send(Some(session), "Page.navigate", json!({ "url": url }))?;
    cdp.wait_for(id, deadline)?;
    wait_for_load(cdp, session, url, deadline)?;
    wait_for_quiet(cdp, url, args.settle_ms, deadline)
}

fn wait_for_load(cdp: &Cdp, session: &str, url: &str, deadline: Instant) -> anyhow::Result<()> {
    let mut loaded = false;
    let mut probe_at = Instant::now();
    while !loaded {
        anyhow::ensure!(Instant::now() < deadline, "页面加载超时: {url}");
        // load 事件偶发丢失（实测 1/90），以 document.readyState 轮询兜底。
        if probe_at.elapsed() >= Duration::from_millis(500) {
            probe_at = Instant::now();
            let id = cdp.send(
                Some(session),
                "Runtime.evaluate",
                json!({ "expression": "document.readyState", "returnByValue": true }),
            )?;
            let state = cdp.wait_for(id, deadline)?;
            if state.pointer("/result/value") == Some(&json!("complete")) {
                break;
            }
        }
        if let Some((method, _)) = cdp.recv_timeout(Duration::from_millis(150))
            && method == "Page.loadEventFired"
        {
            loaded = true;
        }
    }
    Ok(())
}

fn wait_for_quiet(cdp: &Cdp, url: &str, settle_ms: u64, deadline: Instant) -> anyhow::Result<()> {
    // 静默期：等待网络平静（有事件就重置计时）。
    let settle = Duration::from_millis(settle_ms);
    let mut quiet = Instant::now();
    while quiet.elapsed() < settle {
        anyhow::ensure!(Instant::now() < deadline, "静默期超时: {url}");
        // 只有网络事件才算"还有活动"：控制台/日志等事件在加载完成后就不再
        // 产生，把它们当活动会让静默期永远等不到头。
        if let Some((method, _)) = cdp.recv_timeout(Duration::from_millis(100))
            && method.starts_with("Network.")
        {
            quiet = Instant::now();
        }
    }
    Ok(())
}

fn run_interactions(cdp: &Cdp, session: &str, deadline: Instant) -> anyhow::Result<Option<String>> {
    let id = cdp.send(
        Some(session),
        "Runtime.evaluate",
        json!({
            "expression": INTERACT_SCRIPT,
            "awaitPromise": true,
            "returnByValue": true,
        }),
    )?;
    let mut interact_error: Option<String> = None;
    match cdp.wait_for(id, deadline) {
        Err(error) => interact_error = Some(error.to_string()),
        Ok(value) => {
            let result = value
                .pointer("/result/value")
                .cloned()
                .unwrap_or(Value::Null);
            if let Some(error) = result.get("error").and_then(Value::as_str) {
                interact_error = Some(format!("交互脚本抛出异常：{error}"));
            } else if !result.is_object() {
                interact_error = Some("交互脚本没有返回结构化结果".to_string());
            } else {
                let mut failed = Vec::new();
                if let Some(search) = result.get("search").filter(|v| !v.is_null()) {
                    if search["opened"] != json!(true) {
                        failed.push("搜索弹窗未打开".to_string());
                    }
                    if search["typed"] == json!(true) && search["settled"] != json!(true) {
                        failed.push("搜索请求未在 1.5s 内给出结果或空态".to_string());
                    }
                    if search["closed"] != json!(true) {
                        failed.push("搜索弹窗关闭后仍可见".to_string());
                    }
                }
                if let Some(appearance) = result.get("appearance").filter(|v| !v.is_null()) {
                    if appearance["opened"] != json!(true) {
                        failed.push("外观菜单未展开".to_string());
                    }
                    if appearance["darkApplied"] != json!(true) {
                        failed.push("选择深色后 html 未加 dark 类".to_string());
                    }
                    if appearance["restored"] != json!(true) {
                        failed.push("恢复跟随系统后未还原初始明暗".to_string());
                    }
                }
                if let Some(menu) = result.get("menu").filter(|v| !v.is_null())
                    && (menu["opened"] != json!(true) || menu["closed"] != json!(true))
                {
                    failed.push("移动端菜单未正常开合".to_string());
                }
                if let Some(copy) = result.get("copy").filter(|v| !v.is_null())
                    && copy["feedback"] != json!(true)
                {
                    failed.push("复制按钮点击后没有出现已复制反馈".to_string());
                }
                if let Some(zoom) = result.get("zoom").filter(|v| !v.is_null())
                    && zoom["opened"] != json!(true)
                {
                    failed.push("点击正文图片后未打开缩放遮罩".to_string());
                }
                if !failed.is_empty() {
                    interact_error = Some(failed.join("；"));
                }
            }
        }
    }
    Ok(interact_error)
}

fn check_no_js(
    cdp: &Cdp,
    session: &str,
    url: &str,
    deadline: Instant,
    violations: &mut Vec<Value>,
) -> anyhow::Result<()> {
    let id = cdp.send(
        Some(session),
        "Runtime.evaluate",
        json!({
            "expression": "(() => { const main = document.querySelector('main'); const text = main ? main.innerText.trim().length : 0; const links = document.querySelectorAll('a[href]').length; return { text, links }; })()",
            "returnByValue": true,
        }),
    )?;
    let probe = cdp
        .wait_for(id, deadline)
        .ok()
        .and_then(|value| value.pointer("/result/value").cloned())
        .unwrap_or(Value::Null);
    let main_text = probe.get("text").and_then(Value::as_u64).unwrap_or(0);
    let link_count = probe.get("links").and_then(Value::as_u64).unwrap_or(0);
    if main_text == 0 || link_count == 0 {
        violations.push(json!({
            "kind": "no-content",
            "level": "error",
            "text": format!("无脚本模式下页面缺少可见正文或导航链接（main 文字 {main_text}，链接 {link_count}）：{url}"),
        }));
    }
    Ok(())
}

fn event_violation(method: &str, params: &Value) -> Option<Value> {
    match method {
        "Runtime.consoleAPICalled" => {
            let level = params.get("type").and_then(Value::as_str).unwrap_or("");
            // 门禁语义是“控制台零告警/零错误”；log/info/debug 不属于违规。
            if !matches!(level, "error" | "warning" | "assert") {
                return None;
            }
            Some(json!({
                "kind": "console",
                "level": level,
                "text": console_text(params),
            }))
        }
        "Runtime.exceptionThrown" => {
            let text = params
                .pointer("/exceptionDetails/exception/value")
                .and_then(Value::as_str)
                .or_else(|| {
                    params
                        .pointer("/exceptionDetails/text")
                        .and_then(Value::as_str)
                })
                .unwrap_or("uncaught exception");
            Some(json!({ "kind": "exception", "level": "error", "text": text }))
        }
        "Log.entryAdded" => {
            let level = params
                .pointer("/entry/level")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !matches!(level, "error" | "warning") {
                return None;
            }
            let source = params
                .pointer("/entry/source")
                .and_then(Value::as_str)
                .unwrap_or("");
            let text = params
                .pointer("/entry/text")
                .and_then(Value::as_str)
                .unwrap_or("");
            Some(json!({
                "kind": "log",
                "level": level,
                "source": source,
                "text": text,
            }))
        }
        "Network.responseReceived" => {
            let status = params
                .pointer("/response/status")
                .and_then(Value::as_i64)
                .unwrap_or(200);
            if status >= 400 {
                let request_url = params
                    .pointer("/response/url")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                Some(json!({
                    "kind": "response",
                    "level": "error",
                    "text": format!("HTTP {status} {request_url}"),
                }))
            } else {
                None
            }
        }
        "Audits.issueAdded" => {
            let code = params
                .pointer("/issue/code")
                .and_then(Value::as_str)
                .unwrap_or("");
            let title = params
                .pointer("/issue/details/title")
                .or_else(|| params.pointer("/issue/details/deprecationIssue/detail"))
                .and_then(Value::as_str)
                .unwrap_or("");
            Some(json!({
                "kind": "issue",
                "level": "warning",
                "code": code,
                "text": title,
            }))
        }
        "Network.loadingFailed" => {
            let text = params
                .get("errorText")
                .and_then(Value::as_str)
                .unwrap_or("loading failed");
            Some(json!({ "kind": "request", "level": "error", "text": text }))
        }
        _ => None,
    }
}

fn audit_page_attempt(
    cdp: &mut Cdp,
    url: &str,
    width: u32,
    height: u32,
    mobile: bool,
    args: &Args,
    attempt: u32,
) -> anyhow::Result<Vec<Value>> {
    let deadline = instant_after(Duration::from_millis(args.timeout_ms))?;
    let (target_id, session) = open_page(cdp, deadline)?;
    configure_page(cdp, &session, url, (width, height, mobile), args, deadline)?;

    if is_challenge_page(cdp, &session, deadline) {
        // Cloudflare's managed challenge often clears by itself after the JS
        // proof-of-work finishes and reloads the target page. Wait for that
        // before giving up and retrying in a fresh tab.
        let clear_by = instant_after(Duration::from_secs(20))?;
        while is_challenge_page(cdp, &session, deadline) && Instant::now() < clear_by {
            std::thread::sleep(Duration::from_millis(500));
        }
        if is_challenge_page(cdp, &session, deadline) {
            let id = cdp.send(None, "Target.closeTarget", json!({ "targetId": target_id }))?;
            let _ = cdp.wait_for(id, deadline);
            if attempt < 2 {
                std::thread::sleep(Duration::from_secs(2));
                return audit_page_attempt(
                    cdp,
                    url,
                    width,
                    height,
                    mobile,
                    args,
                    attempt.saturating_add(1),
                );
            }
            return Ok(vec![json!({
                "kind": "challenge",
                "level": "error",
                "text": format!("代理返回了挑战页而不是目标页面：{url}"),
            })]);
        }
        std::thread::sleep(Duration::from_millis(args.settle_ms));
    }

    let interact = args.interact && !args.no_js;
    let interact_error = if interact {
        let error = run_interactions(cdp, &session, deadline)?;
        std::thread::sleep(Duration::from_millis(400));
        error
    } else {
        None
    };

    let mut violations: Vec<Value> = Vec::new();
    if let Some(error) = interact_error {
        violations.push(json!({
            "kind": "interact",
            "level": "error",
            "text": format!("交互验收脚本执行失败：{error}"),
        }));
    }
    if args.no_js {
        check_no_js(cdp, &session, url, deadline, &mut violations)?;
    }
    for (method, params) in cdp.drain() {
        if let Some(violation) = event_violation(&method, &params) {
            violations.push(violation);
        }
    }
    let id = cdp.send(None, "Target.closeTarget", json!({ "targetId": target_id }))?;
    let _ = cdp.wait_for(id, deadline);
    Ok(violations)
}

fn console_text(params: &Value) -> String {
    let args = params
        .get("args")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    args.iter()
        .map(|arg| {
            arg.get("value")
                .map(|value| match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .or_else(|| {
                    arg.get("description")
                        .and_then(Value::as_str)
                        .map(String::from)
                })
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 去重辅助：报告里同一 URL 的失败只出现一次。
#[expect(dead_code)]
fn dedup(urls: &[String]) -> Vec<String> {
    let seen: BTreeSet<String> = urls.iter().cloned().collect();
    seen.into_iter().collect()
}

/// 读取流到字符串（供服务器线程复用）。
#[expect(dead_code)]
fn read_to_string(stream: &mut TcpStream) -> anyhow::Result<String> {
    let mut buffer = Vec::new();
    stream.read_to_end(&mut buffer)?;
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_reset_is_a_normal_close() {
        let reset =
            tungstenite::Error::Io(std::io::Error::from(std::io::ErrorKind::ConnectionReset));
        assert!(is_closed(&reset));
        assert!(is_closed(&tungstenite::Error::ConnectionClosed));
        assert!(is_closed(&tungstenite::Error::AlreadyClosed));
    }

    #[test]
    fn other_errors_are_still_reported() {
        let timeout = tungstenite::Error::Io(std::io::Error::from(std::io::ErrorKind::TimedOut));
        assert!(!is_closed(&timeout));
    }

    #[test]
    fn remote_url_joins_origin_and_path() {
        assert_eq!(
            remote_url("https://doc.bsdcn.org/", "/zfs/"),
            "https://doc.bsdcn.org/zfs/"
        );
        assert_eq!(
            remote_url("https://doc.bsdcn.org", "zfs/"),
            "https://doc.bsdcn.org/zfs/"
        );
        assert_eq!(
            remote_url("https://doc.bsdcn.org", "https://example.com/x"),
            "https://example.com/x"
        );
    }
}
