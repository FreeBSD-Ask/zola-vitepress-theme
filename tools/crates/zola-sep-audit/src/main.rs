//! `zola-sep-audit` — Zola 构建产物审计（替代 `bin/audit-build.ts`）。
//!
//! ```text
//! zola-sep-audit [SITE] [--config=PATH] [--json PATH] [--strict]
//! ```
//!
//! 默认审计 `public/`，读 `zola.toml`。退出码：0 通过，1 有失败项（或产物不可审计）。
//!
//! # 规则映射：`bin/audit-build.ts` → 本 crate
//!
//! "等价优先"：人类可读输出文案与原实现一致，新增的 `--json`／`--strict` 只做
//! **附加**。失败项集合在下文列出的几处比 TS 版更严，其余规则一致。
//!
//! | TS 里的位置 | 判定 | Rust 位置 | 规则编号 |
//! |---|---|---|---|
//! | `readConfig()` | 结构化解析 `zola.toml`，读 `base_url`、`extra.integrity`、`extra.analytics_google` | [`config::parse`](crate::config::parse) | `config/invalid-base-url`、`config/invalid-toml` |
//! | `walk()` | 收集 `.html` / `.css` | [`walk::collect`](crate::walk::collect) | `site/no-html` |
//! | `existsExact()` / `insideSite()` / `entriesOf()` | 逐段大小写精确、拒绝 `..` 越界 | [`refs::SiteFs::exists_exact`](crate::refs::SiteFs::exists_exact) | `css/path-escape` |
//! | `resolveLocal()` | 绝对/相对 → `[p, p/index.html, p.html]` 候选 | [`refs::Resolver::resolve`](crate::refs::Resolver::resolve) | `link/missing-target`、`asset/missing-file` |
//! | `split()`（`#`→`?`→scheme） | 引用拆分 | [`refs::split_ref`](crate::refs::split_ref) | — |
//! | `decodeURIComponent` + try/catch | 解码失败退回原文 | [`refs::decode_uri_component`](crate::refs::decode_uri_component) | — |
//! | `isUnsafeScheme()` | 先删 `U+0000..U+0020` 再判前缀 | [`refs::is_unsafe_scheme`](crate::refs::is_unsafe_scheme) | `link/unsafe-scheme`、`asset/unsafe-scheme` |
//! | `/h[1-6]\b/gi` + h1 计数 + 跳级 | 标题 | [`html::HtmlAudit::check_headings`](crate::html::HtmlAudit) | `html/heading-count`、`html/heading-order` |
//! | `\sid\s*=\s*"..."` | id 重复（三种引号形态都认） | [`html::HtmlAudit::check_duplicate_ids`](crate::html::HtmlAudit) | `html/duplicate-id` |
//! | `<a>` 分支（锚点/协议/存在性） | 链接 | [`html::HtmlAudit`]（`check_anchor`） | `link/*` |
//! | 资源标签分支（外联/媒体/alt/SRI/锚点） | 资源 | [`html::HtmlAudit`]（`check_asset`） | `asset/*` |
//! | `url(...)` / `@import` 两条正则 | CSS 引用 | [`css::scan`](crate::css::scan)、[`css::CssAudit`] | `css/*` |
//! | 末尾 `errors` 汇总与退出码 | 输出 | [`report::Report`](crate::report::Report) | — |
//! | ——（新增，默认关闭） | `--strict` 三条规范规则 | [`strict::check`](crate::strict::check) | `html/doctype-first`、`html/no-empty-class`、`html/line-endings` |
//!
//! # 与 TS 版的差异（都是"更严格地正确"，不是放宽）
//!
//! 1. **CSS 扫描器**：TS 用正则，会把 `/* url(a) */` 这类注释内容也算引用、也会在
//!    `url("a\)b.png")` 的转义括号处截断。这里改成按 CSS 词法扫描（跳过注释、正确处理
//!    引号与转义），合法 CSS 上结果集与 TS 一致。
//! 2. **HTML 扫描器**：TS 的标签正则在属性值出现 `>` 时截断标签、把注释与
//!    `script`/`style`/`textarea`/`title` 的内容当成标记、只认双引号 `id`。这里用
//!    同一个引号感知扫描器（[`html::HtmlAudit::scan`]）做标题、id 与链接/资源检查，
//!    漏检与误报同时消除。
//! 3. **同源绝对 URL**：TS 一律当外链跳过。这里剥成站内引用，照常检查文件、锚点与 SRI。
//! 4. **SRI**：TS 只看 `integrity` 属性在不在。这里实算 sha256/384/512 摘要比对，
//!    空值视同缺失，浏览器不识别的写法单独报出。
//! 5. **配置读取**：TS 在文本上跑正则。这里结构化解析，`[extra.footer]` 里的同名键
//!    不再误关全站 SRI，空字符串的 `analytics_google` 不再放行外联，语法错误报为失败项。
//! 6. **遍历顺序**：TS 依赖 `readdirSync` 的 OS 顺序；这里显式排序，保证问题顺序与
//!    `--json` 输出在任意平台上可复现（问题**集合**不受影响）。
//!
//! # 性能
//!
//! **审计必须用 release 运行**（`cargo run --release -p zola-sep-audit -- …`）；
//! debug 构建只用于调试单条规则。实测（3372 页 / 1.1 GB 产物）：
//!
//! | 构建 | 耗时 | 峰值 RSS |
//! |---|---|---|
//! | release | 13.6 s | 18.2 MB |
//! | debug | 4 分 39 秒 | —— |
//!
//! 差 20 倍的原因是瓶颈在 `regex` 的扫描循环，debug 下没有优化。内存与语料规模无关：
//! 逐页读取、逐页丢弃，只保留 id 缓存（跨页锚点要用）。

mod config;
mod css;
mod html;
mod lines;
mod refs;
mod report;
mod strict;
mod walk;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;
use url::Url;

use crate::config::Config;
use crate::html::HtmlAudit;
use crate::refs::SiteFs;
use crate::report::{Issue, Report, count_by_rule, rule};
use crate::walk::Page;

/// 命令行接口。
#[derive(Debug, Parser)]
#[command(
    name = "zola-sep-audit",
    version,
    about = "Zola 构建产物审计：自包含性、可解析性、锚点/alt/SRI",
    disable_help_subcommand = true
)]
struct Cli {
    /// 要审计的站点目录（默认 public）。
    #[arg(value_name = "SITE", default_value = "public")]
    site: PathBuf,

    /// 读取的 Zola 配置（默认 zola.toml）。
    #[arg(long, value_name = "PATH", default_value = "zola.toml")]
    config: PathBuf,

    /// 把机器可读报告写到该路径（JSON，2 空格缩进）。
    #[arg(long, value_name = "PATH")]
    json: Option<PathBuf>,

    /// 启用规范规则（doctype-first / no-empty-class / line-endings）。
    #[arg(long)]
    strict: bool,
}

fn out_line(args: std::fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stdout(), "{args}");
}

fn err_line(args: std::fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stderr(), "{args}");
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            err_line(format_args!("error: {err:#}"));
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<u8> {
    let site_dir = absolute(&cli.site)?;
    let config_path = absolute(&cli.config)?;

    let mut report = base_report(cli, &site_dir, &config_path);
    let config = config::load(&config_path)?;
    report.base_url.clone_from(&config.base_url);
    // 配置不是合法 TOML 时按默认开关继续审计（产物问题照常列出），但必须失败。
    if let Some(error) = &config.error {
        report.issues.push(Issue::new(
            rule::CONFIG_INVALID_TOML,
            cli.config.display().to_string(),
            None,
            format!("zola.toml 不是合法 TOML，审计按默认开关继续：{error}"),
        ));
    }

    let Some(base) = parse_base(&config, &mut report) else {
        emit_json(cli, &report)?;
        err_line(format_args!(
            "zola.toml 的 base_url 无法解析：{}",
            config.base_url
        ));
        print_config_errors(&report);
        return Ok(1);
    };
    report.base_path = base.path().to_string();

    let files = walk::collect(&site_dir)?;
    report.pages = files.html.len();
    report.stylesheets = files.css.len();
    if files.html.is_empty() {
        report.issues.push(Issue::new(
            rule::SITE_NO_HTML,
            ".",
            None,
            format!("没有在 {} 找到 HTML，请先构建站点", site_dir.display()),
        ));
        emit_json(cli, &report)?;
        err_line(format_args!(
            "没有在 {} 找到 HTML，请先构建站点",
            site_dir.display()
        ));
        print_config_errors(&report);
        return Ok(1);
    }

    let site = SiteFs::new(site_dir.clone());

    let mut html_audit = HtmlAudit::new(&site, &base, &config);
    for page in &files.html {
        let html = read_page(&page.path)?;
        html_audit.scan(page, &html);
        if cli.strict {
            html_audit.issues.extend(strict_check(&page.label(), &html));
        }
    }
    report.asset_refs = html_audit.asset_refs;
    report.external_media = html_audit.external_media.len();
    report.issues.extend(html_audit.issues);

    let mut css_audit = css::CssAudit::new(&site, &base);
    for page in &files.css {
        let css = read_page(&page.path)?;
        css_audit.scan_file(page, &css);
    }
    report.issues.extend(css_audit.issues);

    // 订阅文件（RSS 2.0 / Atom 1.0）的最小结构校验：每个 feed 至少要有
    // 标题、链接与（RSS）描述，避免发布空壳 feed。
    let feed_files = collect_feed_files(&site_dir);
    for feed in &feed_files {
        match read_page(&feed.path) {
            Ok(text) => check_feed(&feed.label(), &text, &mut report),
            Err(error) => report.issues.push(Issue::new(
                rule::FEED_UNREADABLE,
                feed.label(),
                None,
                format!("无法读取订阅文件：{error}"),
            )),
        }
    }

    report.by_rule = count_by_rule(&report.issues);
    emit_json(cli, &report)?;

    if report.error_count() > 0 {
        err_line(format_args!(
            "构建产物审计失败，共 {} 项：",
            report.error_count()
        ));
        for issue in report.issues.iter().take(100) {
            err_line(format_args!("  - {}", issue.to_line()));
        }
        if report.error_count() > 100 {
            err_line(format_args!(
                "  ……另有 {} 项",
                report.error_count().saturating_sub(100)
            ));
        }
        return Ok(1);
    }

    out_line(format_args!("{}", report.success_line()));
    if report.external_media > 0 {
        out_line(format_args!("{}", report.media_line()));
    }
    Ok(0)
}

fn strict_check(label: &str, html: &str) -> Vec<Issue> {
    strict::check(label, html)
}

/// 提前退出时把配置语法错误一并打到 stderr（其余问题要等产物审计才会列出）。
fn print_config_errors(report: &Report) {
    for issue in report
        .issues
        .iter()
        .filter(|issue| issue.rule == rule::CONFIG_INVALID_TOML)
    {
        err_line(format_args!("  - {}", issue.to_line()));
    }
}

/// 报告骨架（尚未审计时也保证字段齐全、可序列化）。
///
/// `site` / `config` 记录**命令行给出的原样路径**而不是展开后的绝对路径：JSON 报告
/// 要能跨机器、跨检出目录做 diff，绝对路径会让每次比较都不同。
fn base_report(cli: &Cli, _site_dir: &Path, _config_path: &Path) -> Report {
    Report {
        site: cli.site.display().to_string(),
        config: cli.config.display().to_string(),
        base_url: String::new(),
        base_path: String::new(),
        integrity: true,
        allow_ga: false,
        strict: cli.strict,
        pages: 0,
        stylesheets: 0,
        asset_refs: 0,
        external_media: 0,
        by_rule: BTreeMap::default(),
        issues: Vec::new(),
    }
}

/// 复刻 `new URL(baseUrl.endsWith("/") ? baseUrl : baseUrl + "/")`。
fn parse_base(config: &Config, report: &mut Report) -> Option<Url> {
    let candidate = if config.base_url.ends_with('/') {
        config.base_url.clone()
    } else {
        format!("{}/", config.base_url)
    };
    report.integrity = config.integrity;
    report.allow_ga = config.allow_ga;
    if let Ok(url) = Url::parse(&candidate) {
        Some(url)
    } else {
        report.issues.push(Issue::new(
            rule::CONFIG_BASE_URL,
            "zola.toml",
            None,
            format!("base_url 无法解析：{}", config.base_url),
        ));
        report.by_rule = count_by_rule(&report.issues);
        None
    }
}

fn emit_json(cli: &Cli, report: &Report) -> Result<()> {
    let Some(path) = cli.json.as_ref() else {
        return Ok(());
    };
    let json = report
        .to_json()
        .context("无法序列化审计报告（这属于实现缺陷）")?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("无法创建 {}", parent.display()))?;
    }
    std::fs::write(path, json.as_bytes()).with_context(|| format!("无法写入 {}", path.display()))
}

/// 读取页面/样式表源码，非法 UTF-8 按替换字符处理（对齐 `readFileSync(…, "utf8")`）。
fn read_page(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("无法读取 {}", path.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// 递归收集站点根下的订阅文件（RSS 2.0 / Atom 1.0），按路径排序。
fn collect_feed_files(root: &Path) -> Vec<Page> {
    let mut files = Vec::new();
    let mut parts: Vec<String> = Vec::new();
    collect_feed_files_into(root, &mut parts, &mut files);
    files.sort_by(|left, right| left.parts.cmp(&right.parts));
    files
}

fn collect_feed_files_into(dir: &Path, parts: &mut Vec<String>, files: &mut Vec<Page>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<std::fs::DirEntry> = entries.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if file_type.is_dir() {
            parts.push(name);
            collect_feed_files_into(&entry.path(), parts, files);
            parts.pop();
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower == "feed.xml" || lower == "feed.rss" || lower == "atom.xml" || lower == "rss.xml" {
            let mut child = parts.clone();
            child.push(name);
            files.push(Page {
                path: entry.path(),
                parts: child,
            });
        }
    }
}

/// 最小结构校验：每个 feed 至少要有标题、链接；RSS 还要有描述。
fn check_feed(label: &str, text: &str, report: &mut Report) {
    let lower = text.to_ascii_lowercase();
    let is_rss = lower.contains("<rss");
    let is_atom = lower.contains("<feed");
    if !is_rss && !is_atom {
        return;
    }
    let has_title = lower.contains("<title") && lower.contains("</title>");
    let has_link = if is_rss {
        lower.contains("<link") && lower.contains("</link>")
    } else {
        lower.contains("<link")
    };
    let has_description = lower.contains("<description") && lower.contains("</description>");

    if !has_title {
        report.issues.push(Issue::new(
            rule::FEED_MISSING_TITLE,
            label,
            None,
            "订阅文件缺少 <title>".to_string(),
        ));
    }
    if !has_link {
        report.issues.push(Issue::new(
            rule::FEED_MISSING_LINK,
            label,
            None,
            "订阅文件缺少 <link>".to_string(),
        ));
    }
    if is_rss && !has_description {
        report.issues.push(Issue::new(
            rule::FEED_MISSING_DESCRIPTION,
            label,
            None,
            "RSS 订阅文件缺少 <description>".to_string(),
        ));
    }
    // RFC 4287 §4.1.1：Atom feed 必须包含一条 feed 级 <updated>。
    if is_atom && !(lower.contains("<updated") && lower.contains("</updated>")) {
        report.issues.push(Issue::new(
            rule::FEED_MISSING_UPDATED,
            label,
            None,
            "Atom 订阅文件缺少 <updated>".to_string(),
        ));
    }
    // RFC 4287 §4.1.1/§4.2.1：Atom 必须有作者，feed 级或每个 entry 至少其一。
    // 主题模板恒写 feed 级 author（缺省回退站点标题），缺 <author> 即不合规。
    if is_atom && !(lower.contains("<author") && lower.contains("</author>")) {
        report.issues.push(Issue::new(
            rule::FEED_MISSING_AUTHOR,
            label,
            None,
            "Atom 订阅文件缺少 <author>（RFC 4287 要求 feed 或 entry 提供作者）".to_string(),
        ));
    }
    // 空壳订阅（标题/链接齐全但 0 条 item/entry）仍然不可用；librebsd 曾以此
    // 通过全部门禁，见 2026-12-30 审计 E02/B26。
    let has_items = if is_rss {
        lower.contains("<item")
    } else {
        lower.contains("<entry")
    };
    if !has_items {
        report.issues.push(Issue::new(
            rule::FEED_EMPTY,
            label,
            None,
            "订阅文件没有任何条目".to_string(),
        ));
    }
}

/// `path.resolve()` 的等价：相对当前目录展开成绝对路径（不做符号链接解析）。
fn absolute(path: &Path) -> Result<PathBuf> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let cwd = std::env::current_dir().context("无法取得当前工作目录")?;
    Ok(cwd.join(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_issue(report: &Report) -> &Issue {
        report.issues.first().expect("report has an issue")
    }

    #[test]
    fn absolute_keeps_absolute_paths() {
        let path = if cfg!(windows) {
            Path::new("C:\\site\\public")
        } else {
            Path::new("/site/public")
        };
        assert_eq!(absolute(path).expect("ok"), path);
    }

    #[test]
    fn absolute_joins_relative_paths_onto_the_cwd() {
        let resolved = absolute(Path::new("public")).expect("ok");
        assert!(resolved.is_absolute());
        assert!(resolved.ends_with("public"));
    }

    #[test]
    fn atom_feed_without_updated_is_reported() {
        let mut report = base_report_for_test();
        check_feed(
            "atom.xml",
            "<feed><title>T</title><link href=\"https://x/\"/><author><name>T</name></author><entry></entry></feed>",
            &mut report,
        );
        assert_eq!(report.issues.len(), 1);
        assert_eq!(first_issue(&report).rule, rule::FEED_MISSING_UPDATED);

        let mut ok = base_report_for_test();
        check_feed(
            "atom.xml",
            "<feed><title>T</title><link href=\"https://x/\"/><updated>2026-01-01T00:00:00Z</updated><author><name>T</name></author><entry></entry></feed>",
            &mut ok,
        );
        assert!(ok.issues.is_empty(), "{:?}", ok.issues);
    }

    #[test]
    fn atom_feed_without_author_is_reported() {
        let mut report = base_report_for_test();
        check_feed(
            "atom.xml",
            "<feed><title>T</title><link href=\"https://x/\"/><updated>2026-01-01T00:00:00Z</updated><entry></entry></feed>",
            &mut report,
        );
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.rule == rule::FEED_MISSING_AUTHOR)
        );
    }

    #[test]
    fn empty_rss_and_atom_feeds_are_reported() {
        let mut rss = base_report_for_test();
        check_feed(
            "feed.xml",
            "<rss><channel><title>T</title><link>https://x/</link><description>D</description></channel></rss>",
            &mut rss,
        );
        assert_eq!(rss.issues.len(), 1);
        assert_eq!(first_issue(&rss).rule, rule::FEED_EMPTY);

        let mut atom = base_report_for_test();
        check_feed(
            "atom.xml",
            "<feed><title>T</title><link href=\"https://x/\"/><updated>2026-01-01T00:00:00Z</updated><author><name>T</name></author></feed>",
            &mut atom,
        );
        assert_eq!(atom.issues.len(), 1);
        assert_eq!(first_issue(&atom).rule, rule::FEED_EMPTY);
    }

    #[test]
    fn base_url_error_is_reported_as_an_issue() {
        let mut report = Report {
            site: "public".to_string(),
            config: "zola.toml".to_string(),
            base_url: String::new(),
            base_path: String::new(),
            integrity: true,
            allow_ga: false,
            strict: false,
            pages: 0,
            stylesheets: 0,
            asset_refs: 0,
            external_media: 0,
            by_rule: BTreeMap::default(),
            issues: Vec::new(),
        };
        let config = Config {
            base_url: "not a url".to_string(),
            integrity: false,
            allow_ga: true,
            error: None,
        };
        assert!(parse_base(&config, &mut report).is_none());
        assert_eq!(report.issues.len(), 1);
        assert_eq!(first_issue(&report).rule, rule::CONFIG_BASE_URL);
        assert!(!report.integrity);
        assert!(report.allow_ga);
    }

    #[test]
    fn trailing_slash_is_added_before_parsing() {
        let mut report = base_report_for_test();
        let config = Config {
            base_url: "http://localhost:1111".to_string(),
            ..Config::default()
        };
        let url = parse_base(&config, &mut report).expect("可解析");
        assert_eq!(url.path(), "/");
        assert!(report.issues.is_empty(), "合法 base_url 不应产生问题");
    }

    fn base_report_for_test() -> Report {
        Report {
            site: "public".to_string(),
            config: "zola.toml".to_string(),
            base_url: String::new(),
            base_path: String::new(),
            integrity: true,
            allow_ga: false,
            strict: false,
            pages: 0,
            stylesheets: 0,
            asset_refs: 0,
            external_media: 0,
            by_rule: BTreeMap::default(),
            issues: Vec::new(),
        }
    }
}
