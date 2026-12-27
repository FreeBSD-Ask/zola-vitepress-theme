//! `cargo xtask check-headers` — 主题自带响应头与部署端配置的一致性校验。
//!
//! 主题的 `static/_headers`（严格版）与 `static/_headers.pagefind`（Pagefind 版）
//! 供 Cloudflare Pages / Netlify 使用；多书聚合站的 `vercel.json` 为 Vercel 再写
//! 一份。两处手写，本任务比对关键指令集，防止一边收紧或放宽、另一边没跟上：
//!
//! * 两份 `_headers` 必须声明同一组安全响应头；CSP 只允许在 `script-src` 上多出
//!   `'wasm-unsafe-eval'`，Pagefind 版另加 `worker-src 'self' blob:`；
//! * 若显式传入 `--vercel <PATH>`，或同级目录存在聚合站的 `vercel.json`，其
//!   `/(.*)` 响应头必须包含同样的安全头，且 CSP 放行主题 Pagefind 版的全部来源
//!   （可多不可少：聚合站可以额外允许统计域名）。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::paths::Repo;

/// 两份 `_headers` 必须声明的安全响应头（小写键）。
const REQUIRED_HEADERS: [&str; 5] = [
    "strict-transport-security",
    "x-content-type-options",
    "x-frame-options",
    "referrer-policy",
    "permissions-policy",
];

/// 展示用的响应头正式大小写。
fn display_header(key: &str) -> &str {
    match key {
        "strict-transport-security" => "Strict-Transport-Security",
        "x-content-type-options" => "X-Content-Type-Options",
        "x-frame-options" => "X-Frame-Options",
        "referrer-policy" => "Referrer-Policy",
        "permissions-policy" => "Permissions-Policy",
        "content-security-policy" => "Content-Security-Policy",
        _ => key,
    }
}

/// CSP 基线：主题两种变体都必须具备的直接指令。
const BASELINE_CSP: [(&str, &str); 5] = [
    ("default-src", "'none'"),
    ("base-uri", "'self'"),
    ("object-src", "'none'"),
    ("frame-ancestors", "'none'"),
    ("form-action", "'self'"),
];

/// 解析 `_headers` 里根路径 `/*` 块内的响应头。
///
/// `_headers` 的语法是：未缩进的行为路径（`/*`、`/*.js` …），缩进的行为
/// `Name: value`。这里只收集 `/*` 块，键统一小写。
fn parse_headers(text: &str) -> Result<BTreeMap<String, String>> {
    let mut headers = BTreeMap::new();
    let mut in_root = false;
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let indented = raw.starts_with(' ') || raw.starts_with('\t');
        if !indented {
            // 路径行；只有根块参与比对。
            in_root = line == "/*";
            continue;
        }
        if !in_root {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            bail!("_headers 第 {} 行不是 `Name: value`：{line}", index + 1);
        };
        headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
    }
    Ok(headers)
}

/// 把 CSP 字符串拆成指令 → 来源列表（指令名小写）。
fn parse_csp(value: &str) -> BTreeMap<String, Vec<String>> {
    let mut directives = BTreeMap::new();
    for part in value.split(';') {
        let mut tokens = part.split_whitespace();
        let Some(name) = tokens.next() else {
            continue;
        };
        directives.insert(
            name.to_ascii_lowercase(),
            tokens.map(str::to_string).collect::<Vec<_>>(),
        );
    }
    directives
}

/// 检查 `headers` 是否含齐主题要求的安全头与 CSP 基线。
fn check_required(label: &str, headers: &BTreeMap<String, String>) -> Vec<String> {
    let mut failures = Vec::new();
    for key in REQUIRED_HEADERS {
        match headers.get(key) {
            Some(value) if !value.is_empty() => {}
            _ => failures.push(format!("{label}: 缺少安全响应头 {}", display_header(key))),
        }
    }
    if let Some(hsts) = headers.get("strict-transport-security") {
        let lower = hsts.to_ascii_lowercase();
        if !lower.contains("max-age=") || !lower.contains("includesubdomains") {
            failures.push(format!(
                "{label}: Strict-Transport-Security 需要 max-age 与 includeSubDomains：{hsts}"
            ));
        }
    }
    if let Some(csp_value) = headers.get("content-security-policy") {
        let csp = parse_csp(csp_value);
        for (directive, expected) in BASELINE_CSP {
            let ok = csp
                .get(directive)
                .is_some_and(|tokens| tokens.iter().any(|token| token == expected));
            if !ok {
                failures.push(format!("{label}: CSP 需要 `{directive} {expected}`"));
            }
        }
    }
    failures
}

/// 校验主题仓库内的两份 `_headers`。
fn check_theme_headers(root: &Path) -> Result<Vec<String>> {
    let strict_path = root.join("static/_headers");
    let pagefind_path = root.join("static/_headers.pagefind");
    let strict_text = fs::read_to_string(&strict_path)
        .with_context(|| format!("无法读取 {}", strict_path.display()))?;
    let pagefind_text = fs::read_to_string(&pagefind_path)
        .with_context(|| format!("无法读取 {}", pagefind_path.display()))?;
    let strict = parse_headers(&strict_text)?;
    let pagefind = parse_headers(&pagefind_text)?;

    let mut failures = Vec::new();
    failures.extend(check_required("static/_headers", &strict));
    failures.extend(check_required("static/_headers.pagefind", &pagefind));

    // 两份文件只有 CSP 可以不同（script-src 多一个指令，外加 worker-src）。
    for key in REQUIRED_HEADERS {
        if let (Some(left), Some(right)) = (strict.get(key), pagefind.get(key))
            && left != right
        {
            failures.push(format!(
                "{}: 两份 _headers 取值不同（{} vs {}）",
                display_header(key),
                left,
                right
            ));
        }
    }

    if let (Some(strict_csp), Some(pagefind_csp)) = (
        strict.get("content-security-policy"),
        pagefind.get("content-security-policy"),
    ) {
        let strict_csp = parse_csp(strict_csp);
        let pagefind_csp = parse_csp(pagefind_csp);

        if strict_csp.contains_key("worker-src") {
            failures.push("static/_headers: 严格版不应声明 worker-src".to_string());
        }
        let strict_script = strict_csp.get("script-src").cloned().unwrap_or_default();
        if strict_script.iter().any(|t| t == "'wasm-unsafe-eval'") {
            failures
                .push("static/_headers: 严格版 script-src 不应含 'wasm-unsafe-eval'".to_string());
        }
        let pagefind_script = pagefind_csp.get("script-src").cloned().unwrap_or_default();
        if !pagefind_script.iter().any(|t| t == "'wasm-unsafe-eval'") {
            failures.push(
                "static/_headers.pagefind: script-src 需要 'wasm-unsafe-eval'（Pagefind 的 WebAssembly）"
                    .to_string(),
            );
        }
        for token in &strict_script {
            if !pagefind_script.contains(token) {
                failures.push(format!(
                    "static/_headers.pagefind: script-src 缺少严格版的来源 {token}"
                ));
            }
        }
        let worker_ok = pagefind_csp.get("worker-src").is_some_and(|tokens| {
            tokens.iter().any(|t| t == "'self'") && tokens.iter().any(|t| t == "blob:")
        });
        if !worker_ok {
            failures.push(
                "static/_headers.pagefind: worker-src 需要 'self' 与 blob:（Pagefind 的 Web Worker）"
                    .to_string(),
            );
        }

        // 除 script-src / worker-src 外，两份 CSP 的指令必须逐项相同。
        for (directive, strict_tokens) in &strict_csp {
            if directive == "script-src" {
                continue;
            }
            match pagefind_csp.get(directive) {
                Some(pagefind_tokens) if pagefind_tokens == strict_tokens => {}
                Some(pagefind_tokens) => failures.push(format!(
                    "CSP {directive}: 两份 _headers 取值不同（{} vs {}）",
                    strict_tokens.join(" "),
                    pagefind_tokens.join(" ")
                )),
                None => failures.push(format!("CSP {directive}: Pagefind 版缺少该指令")),
            }
        }
        for directive in pagefind_csp.keys() {
            if directive != "worker-src" && !strict_csp.contains_key(directive) {
                failures.push(format!(
                    "CSP {directive}: 严格版缺少该指令（只允许 Pagefind 版多出 worker-src）"
                ));
            }
        }
    }
    Ok(failures)
}

/// 从 `vercel.json` 的 `headers` 数组里找根路径块，返回响应头键值（键小写）。
fn parse_vercel_headers(text: &str, path: &Path) -> Result<BTreeMap<String, String>> {
    let value: Value =
        serde_json::from_str(text).with_context(|| format!("{} 不是合法 JSON", path.display()))?;
    let blocks = value
        .get("headers")
        .and_then(Value::as_array)
        .with_context(|| format!("{} 缺少 headers 数组", path.display()))?;
    let root = blocks
        .iter()
        .find(|block| {
            block
                .get("source")
                .and_then(Value::as_str)
                .is_some_and(|source| source == "/(.*)" || source == "/*")
        })
        .with_context(|| format!("{} 的 headers 里没有 `/(.*)` 或 `/*` 块", path.display()))?;
    let entries = root
        .get("headers")
        .and_then(Value::as_array)
        .with_context(|| format!("{} 的根 header 块缺少 headers 数组", path.display()))?;
    let mut headers = BTreeMap::new();
    for entry in entries {
        let key = entry
            .get("key")
            .and_then(Value::as_str)
            .with_context(|| format!("{} 的 header 条目缺少 key", path.display()))?;
        let value = entry
            .get("value")
            .and_then(Value::as_str)
            .with_context(|| format!("{} 的 header 条目缺少 value", path.display()))?;
        headers.insert(key.to_ascii_lowercase(), value.trim().to_string());
    }
    Ok(headers)
}

/// 校验 `vercel.json` 放行主题 Pagefind 版要求的全部响应头与 CSP 来源。
fn check_vercel(
    headers: &BTreeMap<String, String>,
    theme: &BTreeMap<String, String>,
    label: &str,
) -> Vec<String> {
    let mut failures = Vec::new();
    for key in REQUIRED_HEADERS {
        match headers.get(key) {
            Some(value) if !value.is_empty() => {}
            _ => failures.push(format!("{label}: 缺少安全响应头 {}", display_header(key))),
        }
    }
    let Some(vercel_csp_value) = headers.get("content-security-policy") else {
        failures.push(format!("{label}: 缺少 Content-Security-Policy"));
        return failures;
    };
    let vercel_csp = parse_csp(vercel_csp_value);
    let Some(theme_csp_value) = theme.get("content-security-policy") else {
        return failures;
    };
    let theme_csp = parse_csp(theme_csp_value);
    for (directive, tokens) in &theme_csp {
        for token in tokens {
            if token == "'none'" {
                continue;
            }
            let effective = vercel_csp
                .get(directive)
                .or_else(|| vercel_csp.get("default-src"));
            if !effective.is_some_and(|allowed| allowed.contains(token)) {
                failures.push(format!(
                    "{label}: CSP 未放行主题需要的 `{directive} {token}`"
                ));
            }
        }
    }
    failures
}

/// 通过 `--vercel` 显式指定的路径永远不跳过；省略时仅在同级目录存在聚合站
/// 检出时才校验，便于主题仓库单独 CI 时运行。
fn resolve_vercel(repo: &Repo, explicit: Option<&Path>) -> (Option<PathBuf>, bool) {
    if let Some(path) = explicit {
        return (Some(path.to_path_buf()), true);
    }
    let candidate = repo
        .root()
        .parent()
        .map(|parent| parent.join("FreeBSD-Ask.github.io").join("vercel.json"));
    match candidate {
        Some(path) if path.is_file() => (Some(path), false),
        _ => (None, false),
    }
}

/// 执行任务，返回进程退出码。
pub fn run(repo: &Repo, vercel: Option<&Path>) -> Result<i32> {
    let mut failures = check_theme_headers(repo.root())?;

    let theme_text = fs::read_to_string(repo.join("static/_headers.pagefind"))?;
    let theme_headers = parse_headers(&theme_text)?;

    let (vercel_path, explicit) = resolve_vercel(repo, vercel);
    match vercel_path {
        Some(path) => {
            let label = path.display().to_string();
            match fs::read_to_string(&path) {
                Ok(text) => match parse_vercel_headers(&text, &path) {
                    Ok(headers) => failures.extend(check_vercel(&headers, &theme_headers, &label)),
                    Err(error) => failures.push(format!("{error:#}")),
                },
                Err(error) => failures.push(format!("无法读取 {label}：{error}")),
            }
        }
        None if explicit => failures.push("--vercel 指定的文件不存在".to_string()),
        None => {
            println!("check-headers: 未发现同级聚合站 vercel.json，跳过部署端比对");
        }
    }

    if failures.is_empty() {
        println!("check-headers: ok");
        return Ok(0);
    }
    for failure in &failures {
        eprintln!("error: {failure}");
    }
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRICT: &str = "# zola-vitepress-theme default headers\n/*\n  Strict-Transport-Security: max-age=63072000; includeSubDomains; preload\n  X-Content-Type-Options: nosniff\n  X-Frame-Options: DENY\n  Referrer-Policy: strict-origin-when-cross-origin\n  Permissions-Policy: camera=()\n  Content-Security-Policy: default-src 'none'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'\n";
    const PAGEFIND: &str = "# zola-vitepress-theme default headers\n/*\n  Strict-Transport-Security: max-age=63072000; includeSubDomains; preload\n  X-Content-Type-Options: nosniff\n  X-Frame-Options: DENY\n  Referrer-Policy: strict-origin-when-cross-origin\n  Permissions-Policy: camera=()\n  Content-Security-Policy: default-src 'none'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self' blob:\n";

    fn temp_repo() -> tempfile::TempDir {
        let temp = tempfile::tempdir().expect("tempdir");
        fs::create_dir_all(temp.path().join("static")).expect("mkdir");
        fs::write(temp.path().join("static/_headers"), STRICT).expect("write");
        fs::write(temp.path().join("static/_headers.pagefind"), PAGEFIND).expect("write");
        temp
    }

    #[test]
    fn valid_theme_headers_pass() {
        let temp = temp_repo();
        let repo = Repo::at(temp.path());
        assert!(check_theme_headers(repo.root()).expect("ok").is_empty());
    }

    #[test]
    fn strict_header_with_wasm_is_rejected() {
        let temp = temp_repo();
        let strict = STRICT.replace("'unsafe-inline'", "'unsafe-inline' 'wasm-unsafe-eval'");
        fs::write(temp.path().join("static/_headers"), strict).expect("write");
        let failures = check_theme_headers(temp.path()).expect("ok");
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("严格版 script-src 不应含")),
            "{failures:?}"
        );
    }

    #[test]
    fn pagefind_header_without_worker_src_is_rejected() {
        let temp = temp_repo();
        let pagefind = PAGEFIND.replace("; worker-src 'self' blob:", "");
        fs::write(temp.path().join("static/_headers.pagefind"), pagefind).expect("write");
        let failures = check_theme_headers(temp.path()).expect("ok");
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("worker-src 需要")),
            "{failures:?}"
        );
    }

    #[test]
    fn vercel_csp_must_allow_every_theme_source() {
        let temp = temp_repo();
        let vercel = r#"{
          "headers": [{
            "source": "/(.*)",
            "headers": [
              { "key": "Strict-Transport-Security", "value": "max-age=63072000; includeSubDomains; preload" },
              { "key": "X-Content-Type-Options", "value": "nosniff" },
              { "key": "X-Frame-Options", "value": "DENY" },
              { "key": "Referrer-Policy", "value": "strict-origin-when-cross-origin" },
              { "key": "Permissions-Policy", "value": "camera=()" },
              { "key": "Content-Security-Policy", "value": "default-src 'self'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; font-src 'self'; connect-src 'self' https://example.com; worker-src 'self' blob:" }
            ]
          }]
        }"#;
        let path = temp.path().join("vercel.json");
        fs::write(&path, vercel).expect("write");
        let parsed = parse_vercel_headers(vercel, &path).expect("parse");
        let theme = parse_headers(PAGEFIND).expect("theme");
        assert!(check_vercel(&parsed, &theme, "vercel.json").is_empty());

        let missing_wasm = vercel.replace(" 'wasm-unsafe-eval'", "");
        let parsed = parse_vercel_headers(&missing_wasm, &path).expect("parse");
        let failures = check_vercel(&parsed, &theme, "vercel.json");
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("'wasm-unsafe-eval'")),
            "{failures:?}"
        );
    }

    #[test]
    fn headers_parser_ignores_other_path_blocks() {
        let text = "/*\n  X-Frame-Options: DENY\n\n/*.js\n  Cache-Control: public\n";
        let headers = parse_headers(text).expect("parse");
        assert_eq!(
            headers.get("x-frame-options").map(String::as_str),
            Some("DENY")
        );
        assert!(!headers.contains_key("cache-control"));
    }

    #[test]
    fn csp_parser_splits_directives() {
        let csp = parse_csp("default-src 'none'; script-src 'self' 'unsafe-inline'");
        assert_eq!(
            csp.get("script-src").map(Vec::as_slice),
            Some(["'self'".to_string(), "'unsafe-inline'".to_string()].as_slice())
        );
    }
}
