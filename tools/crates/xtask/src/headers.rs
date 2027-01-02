//! `cargo xtask check-headers` — 主题自带响应头与部署端配置的一致性校验。
//!
//! 主题的四份 `static/_headers`（严格版、Pagefind 版、analytics 版与
//! Pagefind + analytics 版）供 Cloudflare Pages / Netlify 使用；多书聚合站的
//! `vercel.json` 为 Vercel 再写一份。两处手写，本任务比对关键指令集，防止一边
//! 收紧或放宽、另一边没跟上：
//!
//! * 四份 `_headers` 必须声明同一组安全响应头；CSP 只允许各自声明的增量：
//!   Pagefind 版在 `script-src` 多 `'wasm-unsafe-eval'` 并加 `worker-src 'self' blob:`，
//!   analytics 版在 `script-src` 多 gtag loader、`connect-src` 多 GA 上报域、
//!   `img-src` 多 GA 图片域，合并版是两者的并集；
//! * 若显式传入 `--vercel <PATH>`，或同级目录存在聚合站的 `vercel.json`，其
//!   `/(.*)` 响应头必须包含同样的安全头，且 CSP 放行主题最宽的
//!   Pagefind + analytics 版的全部来源（可多不可少）。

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

/// CSP 基线：主题四种变体都必须具备的直接指令。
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
pub(crate) fn parse_headers(text: &str) -> Result<BTreeMap<String, String>> {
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
            bail!(
                "_headers 第 {} 行不是 `Name: value`：{line}",
                index.saturating_add(1)
            );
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
        if let Some(script) = csp.get("script-src")
            && script.iter().any(|token| token == "'unsafe-inline'")
        {
            failures.push(format!(
                "{label}: script-src 不得含 'unsafe-inline'（主题脚本已全部外置并带 SRI）"
            ));
        }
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

/// analytics 变体相对基准 CSP 额外放行的来源。
const GA_SCRIPT: &str = "https://www.googletagmanager.com";
const GA_IMG: &str = "https://www.google-analytics.com";
const GA_CONNECT: [&str; 3] = [
    "https://*.google-analytics.com",
    "https://*.analytics.google.com",
    "https://*.googletagmanager.com",
];

/// 比较两份 CSP 是否相等（忽略来源顺序）。
fn csp_directives_equal(
    left: &BTreeMap<String, Vec<String>>,
    right: &BTreeMap<String, Vec<String>>,
) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter().all(|(directive, tokens)| {
        let mut a = tokens.clone();
        a.sort();
        right.get(directive).is_some_and(|other| {
            let mut b = other.clone();
            b.sort();
            a == b
        })
    })
}

/// 以严格版为基线，按变体开关叠加允许的增量，得到该变体的完整 CSP。
///
/// Pagefind：`script-src` 多 `'wasm-unsafe-eval'` 并加 `worker-src 'self' blob:`；
/// analytics：`script-src` 多 gtag loader、`img-src` 多 GA 图片域、`connect-src` 多
/// GA 上报域。`templates/components/csp.html` 的 meta 形式与这里的构造一一对应。
fn expected_variant_csp(
    strict: &BTreeMap<String, Vec<String>>,
    want_pagefind: bool,
    want_analytics: bool,
) -> BTreeMap<String, Vec<String>> {
    let mut expected = strict.clone();
    if want_pagefind {
        let script = expected.entry("script-src".to_string()).or_default();
        if !script.iter().any(|token| token == "'wasm-unsafe-eval'") {
            script.push("'wasm-unsafe-eval'".to_string());
        }
        let worker = expected.entry("worker-src".to_string()).or_default();
        for token in ["'self'", "blob:"] {
            if !worker.iter().any(|existing| existing == token) {
                worker.push(token.to_string());
            }
        }
    }
    if want_analytics {
        let script = expected.entry("script-src".to_string()).or_default();
        if !script.iter().any(|token| token == GA_SCRIPT) {
            script.push(GA_SCRIPT.to_string());
        }
        let image = expected.entry("img-src".to_string()).or_default();
        if !image.iter().any(|token| token == GA_IMG) {
            image.push(GA_IMG.to_string());
        }
        let connect = expected.entry("connect-src".to_string()).or_default();
        for token in GA_CONNECT {
            if !connect.iter().any(|existing| existing == token) {
                connect.push(token.to_string());
            }
        }
    }
    expected
}

/// 按严格版基线检查一个变体的 CSP 是否恰好等于预期（只允许该变体声明的增量）。
fn check_csp_variant(
    label: &str,
    strict: &BTreeMap<String, Vec<String>>,
    variant: &BTreeMap<String, Vec<String>>,
    want_pagefind: bool,
    want_analytics: bool,
    failures: &mut Vec<String>,
) {
    let expected = expected_variant_csp(strict, want_pagefind, want_analytics);
    if csp_directives_equal(&expected, variant) {
        return;
    }
    for directive in expected
        .keys()
        .chain(variant.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let render = |tokens: Option<&Vec<String>>| {
            tokens.map_or_else(
                || "（无）".to_string(),
                |tokens| {
                    let mut sorted = tokens.clone();
                    sorted.sort();
                    sorted.join(" ")
                },
            )
        };
        let want = render(expected.get(directive));
        let got = render(variant.get(directive));
        if want != got {
            failures.push(format!(
                "{label}: CSP {directive} 与预期不符（期望 {want}，实际 {got}）"
            ));
        }
    }
}

/// 校验主题仓库内的四份 `_headers`：严格版、Pagefind 版、analytics 版与
/// Pagefind + analytics 版。非 CSP 安全头四份必须一致；CSP 只允许变体声明的
/// 增量（Pagefind：`'wasm-unsafe-eval'` + `worker-src`；analytics：gtag loader、
/// GA 上报域与 GA 图片域）。
fn check_theme_headers(root: &Path) -> Result<Vec<String>> {
    let names = [
        "_headers",
        "_headers.pagefind",
        "_headers.analytics",
        "_headers.pagefind.analytics",
    ];
    let mut maps = BTreeMap::new();
    let mut failures = Vec::new();
    for name in names {
        let path = root.join("static").join(name);
        let text =
            fs::read_to_string(&path).with_context(|| format!("无法读取 {}", path.display()))?;
        let headers = parse_headers(&text)?;
        failures.extend(check_required(&format!("static/{name}"), &headers));
        maps.insert(name, headers);
    }

    let strict = maps.get("_headers").cloned().unwrap_or_default();
    for name in &names[1..] {
        let other = maps.get(*name).cloned().unwrap_or_default();
        for key in REQUIRED_HEADERS {
            if let (Some(left), Some(right)) = (strict.get(key), other.get(key))
                && left != right
            {
                failures.push(format!(
                    "static/{name}: {} 与严格版取值不同（{} vs {}）",
                    display_header(key),
                    left,
                    right
                ));
            }
        }
    }

    let Some(strict_csp_value) = strict.get("content-security-policy") else {
        return Ok(failures);
    };
    let strict_csp = parse_csp(strict_csp_value);
    if strict_csp.contains_key("worker-src") {
        failures.push("static/_headers: 严格版不应声明 worker-src".to_string());
    }
    let strict_script = strict_csp.get("script-src").cloned().unwrap_or_default();
    if strict_script
        .iter()
        .any(|token| token == "'wasm-unsafe-eval'" || token == GA_SCRIPT)
    {
        failures.push(
            "static/_headers: 严格版 script-src 不应含 'wasm-unsafe-eval' 或 GA 来源".to_string(),
        );
    }
    let strict_connect = strict_csp.get("connect-src").cloned().unwrap_or_default();
    let strict_img = strict_csp.get("img-src").cloned().unwrap_or_default();
    if strict_connect
        .iter()
        .any(|token| GA_CONNECT.contains(&token.as_str()))
        || strict_img.iter().any(|token| token == GA_IMG)
    {
        failures.push("static/_headers: 严格版不应含 GA 上报或图片来源".to_string());
    }

    let variants: [(&str, bool, bool); 3] = [
        ("_headers.pagefind", true, false),
        ("_headers.analytics", false, true),
        ("_headers.pagefind.analytics", true, true),
    ];
    for (name, pagefind, analytics) in variants {
        let Some(headers) = maps.get(name) else {
            continue;
        };
        let Some(csp_value) = headers.get("content-security-policy") else {
            continue;
        };
        let csp = parse_csp(csp_value);
        check_csp_variant(
            &format!("static/{name}"),
            &strict_csp,
            &csp,
            pagefind,
            analytics,
            &mut failures,
        );
    }
    failures.extend(check_meta_csp(root, &strict_csp));
    Ok(failures)
}

/// 从构建产物页面里取出 `components/csp.html` 输出的 meta CSP 的 `content`
/// 原文（仍是 HTML 属性里的转义形式）。
///
/// 兼容带引号与 `minify_html` 去掉引号两种写法：`http-equiv="…"` 与
/// `http-equiv=…`，`content="…"` 与 `content=…`（CSP 值含空格，无引号形式只在
/// 值被整体转义后才可能出现，这里按属性边界 `>` 截断）。
fn extract_meta_csp(html: &str) -> Option<String> {
    // Minified HTML can reorder attributes (`content` before `http-equiv`),
    // so try both orders.
    let patterns = [
        r#"(?is)<meta\b[^>]*?http-equiv\s*=\s*(?:"content-security-policy"|content-security-policy)[^>]*?content\s*=\s*(?:"([^"]*)"|([^>\s]+))"#,
        r#"(?is)<meta\b[^>]*?content\s*=\s*(?:"([^"]*)"|([^>\s]+))[^>]*?http-equiv\s*=\s*(?:"content-security-policy"|content-security-policy)"#,
    ];
    for pattern in patterns {
        let Ok(re) = regex::Regex::new(pattern) else {
            continue;
        };
        if let Some(caps) = re.captures(html)
            && let Some(m) = caps.get(1).or_else(|| caps.get(2))
        {
            return Some(m.as_str().to_string());
        }
    }
    None
}

/// 把 HTML 属性值里的转义还原成 CSP 原文。Tera 只转义 `& < > " '`，顺序上先
/// 还原 `&amp;` 之外的实体，最后还原 `&amp;`，避免二次解码。
fn decode_html_entities(value: &str) -> String {
    value
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// 校验构建产物 `public/index.html` 里的 meta CSP 与 `_headers` 同源。
///
/// 变体按页面实际引用的脚本判定（与 `build-site.sh` 选 `_headers` 的依据相同：
/// `js/search.js` 对应 Pagefind，`googletagmanager.com/gtag/js` 对应 analytics），
/// 再与 `_headers` 同变体的 CSP 比对全部指令；meta 形式按 HTML 标准省略
/// `frame-ancestors`，比较时从预期里去掉这一条。没有构建产物时跳过。
fn check_meta_csp(root: &Path, strict_csp: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let page_path = root.join("public").join("index.html");
    let Ok(html) = fs::read_to_string(&page_path) else {
        return Vec::new();
    };
    let label = "public/index.html";
    let Some(raw) = extract_meta_csp(&html) else {
        return vec![format!(
            "{label}: 未找到 meta Content-Security-Policy（components/csp.html 应在 build 模式输出）"
        )];
    };
    let meta_csp = parse_csp(&decode_html_entities(&raw));
    let mut failures = Vec::new();
    if meta_csp.contains_key("frame-ancestors") {
        failures.push(format!(
            "{label}: meta CSP 不得含 frame-ancestors（HTML 标准规定 meta 形式忽略它）"
        ));
    }
    let pagefind = html.contains("js/search.js");
    let analytics = html.contains("googletagmanager.com/gtag/js");
    let mut expected = expected_variant_csp(strict_csp, pagefind, analytics);
    expected.remove("frame-ancestors");
    if csp_directives_equal(&expected, &meta_csp) {
        return failures;
    }
    for directive in expected
        .keys()
        .chain(meta_csp.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let render = |tokens: Option<&Vec<String>>| {
            tokens.map_or_else(
                || "（无）".to_string(),
                |tokens| {
                    let mut sorted = tokens.clone();
                    sorted.sort();
                    sorted.join(" ")
                },
            )
        };
        let want = render(expected.get(directive));
        let got = render(meta_csp.get(directive));
        if want != got {
            failures.push(format!(
                "{label}: meta CSP {directive} 与 _headers 同变体不符（期望 {want}，实际 {got}）"
            ));
        }
    }
    failures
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
    if let Some(script) = vercel_csp.get("script-src")
        && script.iter().any(|token| token == "'unsafe-inline'")
    {
        failures.push(format!(
            "{label}: script-src 不得含 'unsafe-inline'（主题脚本已全部外置并带 SRI）"
        ));
    }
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
            // `https:` 通配放行任意 https 来源（聚合站用它覆盖外链图片）。
            let allowed = effective.is_some_and(|allowed| {
                allowed.contains(token)
                    || (token.starts_with("https://") && allowed.iter().any(|t| t == "https:"))
            });
            if !allowed {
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
#[expect(clippy::print_stderr, clippy::print_stdout, reason = "CLI 正常输出")]
pub(crate) fn run(repo: &Repo, vercel: Option<&Path>) -> Result<i32> {
    let mut failures = check_theme_headers(repo.root())?;

    let theme_text = fs::read_to_string(repo.join("static/_headers.pagefind.analytics"))?;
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
            if std::env::var_os("CI").is_some() {
                failures.push(
                    "CI 环境未找到同级聚合站 vercel.json（可用 --vercel 指定，或像 ci.yml 那样先下载固定提交）"
                        .to_string(),
                );
            } else {
                println!("check-headers: 未发现同级聚合站 vercel.json，跳过部署端比对");
            }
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

    const STRICT: &str = "# zola-vitepress-theme default headers\n/*\n  Strict-Transport-Security: max-age=63072000; includeSubDomains; preload\n  X-Content-Type-Options: nosniff\n  X-Frame-Options: DENY\n  Referrer-Policy: strict-origin-when-cross-origin\n  Permissions-Policy: camera=()\n  Content-Security-Policy: default-src 'none'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; font-src 'self'; connect-src 'self'; manifest-src 'self'\n";
    const PAGEFIND: &str = "# zola-vitepress-theme default headers\n/*\n  Strict-Transport-Security: max-age=63072000; includeSubDomains; preload\n  X-Content-Type-Options: nosniff\n  X-Frame-Options: DENY\n  Referrer-Policy: strict-origin-when-cross-origin\n  Permissions-Policy: camera=()\n  Content-Security-Policy: default-src 'none'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; font-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self' blob:\n";

    const ANALYTICS: &str = "# zola-vitepress-theme default headers\n/*\n  Strict-Transport-Security: max-age=63072000; includeSubDomains; preload\n  X-Content-Type-Options: nosniff\n  X-Frame-Options: DENY\n  Referrer-Policy: strict-origin-when-cross-origin\n  Permissions-Policy: camera=()\n  Content-Security-Policy: default-src 'none'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' https://www.googletagmanager.com; style-src 'self' 'unsafe-inline'; img-src 'self' data: https: https://www.google-analytics.com; font-src 'self'; connect-src 'self' https://*.google-analytics.com https://*.analytics.google.com https://*.googletagmanager.com; manifest-src 'self'\n";
    const PAGEFIND_ANALYTICS: &str = "# zola-vitepress-theme default headers\n/*\n  Strict-Transport-Security: max-age=63072000; includeSubDomains; preload\n  X-Content-Type-Options: nosniff\n  X-Frame-Options: DENY\n  Referrer-Policy: strict-origin-when-cross-origin\n  Permissions-Policy: camera=()\n  Content-Security-Policy: default-src 'none'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' 'wasm-unsafe-eval' https://www.googletagmanager.com; style-src 'self' 'unsafe-inline'; img-src 'self' data: https: https://www.google-analytics.com; font-src 'self'; connect-src 'self' https://*.google-analytics.com https://*.analytics.google.com https://*.googletagmanager.com; manifest-src 'self'; worker-src 'self' blob:\n";

    fn temp_repo() -> tempfile::TempDir {
        let temp = tempfile::tempdir().expect("tempdir");
        fs::create_dir_all(temp.path().join("static")).expect("mkdir");
        fs::write(temp.path().join("static/_headers"), STRICT).expect("write");
        fs::write(temp.path().join("static/_headers.pagefind"), PAGEFIND).expect("write");
        fs::write(temp.path().join("static/_headers.analytics"), ANALYTICS).expect("write");
        fs::write(
            temp.path().join("static/_headers.pagefind.analytics"),
            PAGEFIND_ANALYTICS,
        )
        .expect("write");
        temp
    }

    #[test]
    fn valid_theme_headers_pass() {
        let temp = temp_repo();
        let repo = Repo::at(temp.path());
        let failures = check_theme_headers(repo.root()).expect("ok");
        assert_eq!(failures, Vec::<String>::new());
    }

    #[test]
    fn strict_header_with_wasm_is_rejected() {
        let temp = temp_repo();
        let strict = STRICT.replace("script-src 'self'", "script-src 'self' 'wasm-unsafe-eval'");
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
                .any(|failure| failure.contains("CSP worker-src 与预期不符")),
            "{failures:?}"
        );
    }

    #[test]
    fn analytics_header_without_ga_sources_is_rejected() {
        let temp = temp_repo();
        let analytics = ANALYTICS.replace(" https://www.googletagmanager.com", "");
        fs::write(temp.path().join("static/_headers.analytics"), analytics).expect("write");
        let failures = check_theme_headers(temp.path()).expect("ok");
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("CSP script-src 与预期不符")),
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
              { "key": "Content-Security-Policy", "value": "default-src 'self'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' 'wasm-unsafe-eval' https://www.googletagmanager.com; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; font-src 'self'; connect-src 'self' https://*.google-analytics.com https://*.analytics.google.com https://*.googletagmanager.com; worker-src 'self' blob:" }
            ]
          }]
        }"#;
        let path = temp.path().join("vercel.json");
        fs::write(&path, vercel).expect("write");
        let parsed = parse_vercel_headers(vercel, &path).expect("parse");
        let theme = parse_headers(PAGEFIND_ANALYTICS).expect("theme");
        let failures = check_vercel(&parsed, &theme, "vercel.json");
        assert_eq!(failures, Vec::<String>::new());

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
        let csp = parse_csp("default-src 'none'; script-src 'self'");
        assert_eq!(
            csp.get("script-src").map(Vec::as_slice),
            Some(["'self'".to_string()].as_slice())
        );
    }

    fn write_built_page(root: &Path, body: &str) {
        fs::create_dir_all(root.join("public")).expect("mkdir public");
        fs::write(root.join("public/index.html"), body).expect("write page");
    }

    /// `components/csp.html` 的 Pagefind 变体输出（Tera 把 `'` 转义成 `&#39;`），
    /// 页面同时引用 search.js，对应 `_headers.pagefind`。
    fn page_with(meta_csp: &str, pagefind: bool, analytics: bool) -> String {
        let mut body = String::from("<!DOCTYPE html><html><head><meta charset=utf-8>");
        body.push_str("<meta http-equiv=\"content-security-policy\" content=\"");
        body.push_str(meta_csp);
        body.push_str("\"></head><body>");
        if pagefind {
            body.push_str("<script src=\"https://example.com/js/search.js?h=1\" defer></script>");
        }
        if analytics {
            body.push_str(
                "<script async src=\"https://www.googletagmanager.com/gtag/js?id=G-1\"></script>",
            );
        }
        body.push_str("</body></html>");
        body
    }

    const META_PAGEFIND: &str = "default-src &#39;none&#39;; base-uri &#39;self&#39;; object-src &#39;none&#39;; form-action &#39;self&#39;; script-src &#39;self&#39; &#39;wasm-unsafe-eval&#39;; style-src &#39;self&#39; &#39;unsafe-inline&#39;; img-src &#39;self&#39; data: https:; font-src &#39;self&#39;; connect-src &#39;self&#39;; manifest-src &#39;self&#39;; worker-src &#39;self&#39; blob:";

    #[test]
    fn meta_csp_extractor_handles_quoted_and_unquoted_forms() {
        let quoted = page_with(META_PAGEFIND, true, false);
        let raw = extract_meta_csp(&quoted).expect("quoted meta");
        assert_eq!(
            decode_html_entities(&raw),
            META_PAGEFIND.replace("&#39;", "'")
        );
        // minify_html 会去掉能省的引号：http-equiv 的值不含空格，首当其冲。
        let unquoted = quoted.replace(
            "http-equiv=\"content-security-policy\"",
            "http-equiv=content-security-policy",
        );
        assert!(extract_meta_csp(&unquoted).is_some(), "unquoted http-equiv");
        assert!(extract_meta_csp("<html><head></head></html>").is_none());
    }

    #[test]
    fn meta_csp_matching_the_headers_variant_passes() {
        let temp = temp_repo();
        let strict = parse_headers(STRICT).expect("strict");
        let strict_csp = parse_csp(strict.get("content-security-policy").expect("CSP"));
        write_built_page(temp.path(), &page_with(META_PAGEFIND, true, false));
        let failures = check_meta_csp(temp.path(), &strict_csp);
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn meta_csp_variant_is_selected_by_scripts_on_the_page() {
        // 页面同时有 search.js 与 gtag：meta 必须是合并变体；只给 Pagefind 变体时
        // 缺 GA 来源，必须判失败。
        let temp = temp_repo();
        let strict = parse_headers(STRICT).expect("strict");
        let strict_csp = parse_csp(strict.get("content-security-policy").expect("CSP"));
        write_built_page(temp.path(), &page_with(META_PAGEFIND, true, true));
        let failures = check_meta_csp(temp.path(), &strict_csp);
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("meta CSP script-src 与 _headers 同变体不符")),
            "{failures:?}"
        );
    }

    #[test]
    fn meta_csp_with_frame_ancestors_is_rejected() {
        let temp = temp_repo();
        let strict = parse_headers(STRICT).expect("strict");
        let strict_csp = parse_csp(strict.get("content-security-policy").expect("CSP"));
        let with_frame = format!("{META_PAGEFIND}; frame-ancestors &#39;none&#39;");
        write_built_page(temp.path(), &page_with(&with_frame, true, false));
        let failures = check_meta_csp(temp.path(), &strict_csp);
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("不得含 frame-ancestors")),
            "{failures:?}"
        );
    }

    #[test]
    fn built_page_without_meta_csp_is_rejected() {
        let temp = temp_repo();
        let strict = parse_headers(STRICT).expect("strict");
        let strict_csp = parse_csp(strict.get("content-security-policy").expect("CSP"));
        write_built_page(temp.path(), "<!DOCTYPE html><html><head></head></html>");
        let failures = check_meta_csp(temp.path(), &strict_csp);
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("未找到 meta Content-Security-Policy")),
            "{failures:?}"
        );
    }
}
