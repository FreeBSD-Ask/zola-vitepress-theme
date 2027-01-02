//! `cargo xtask gen-vercel-json` — 为主题构建的静态站点生成 Vercel 的
//! `vercel.json`。
//!
//! 单一来源：安全头与 CSP 取自主题的 `static/_headers.pagefind.analytics`
//! （最宽的变体；Vercel 只有一份配置，要同时放行全部主题功能），所以
//! Cloudflare Pages / Netlify 的 `_headers` 与 Vercel 不会漂移。入口命令委托
//! 给随部署分支一起复制的 `vercel-install.sh` / `vercel-build.sh` 两个薄
//! shim，它们在构建时从 `<site>/zola.toml` 解析主题目录，这里不写死目录名。
//!
//! 用法：
//!   cargo xtask gen-vercel-json [--root THEME] [--site-dir demo]
//!                               [--redirects FILE] [--out FILE]
//!
//! 不给 `--out` 时写到标准输出。`--redirects` 把一个 JSON 数组文件原样嵌入为
//! 顶层 `redirects`（缺省 `[]`）。

#![expect(
    clippy::format_push_string,
    clippy::print_stdout,
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    reason = "vercel.json 生成器：按固定模板逐行拼接；CLI 正常输出"
)]

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::headers::parse_headers;
use crate::paths::Repo;

/// Vercel 上 HTML 页面的缓存策略。
///
/// `max-age=0` 让浏览器每次回源校验；`s-maxage` 是 Vercel CDN 的缓存时间。
/// 静态站点只在部署时变化，而 Vercel 在每次部署时让旧缓存失效，所以取官方
/// 推荐的一天（Vercel 文档对“所有访客看到相同内容”页面的建议值），而不是
/// 早先的 600 秒；`stale-while-revalidate` 让过期后的第一个请求仍能立即拿到
/// 旧副本、后台再刷新。
pub(crate) const HTML_CACHE_CONTROL: &str =
    "public, max-age=0, s-maxage=86400, stale-while-revalidate=86400";

/// 带 `?h=<内容哈希>` 的 Zola 资源（`get_url(cachebust=true)`）。
const HASHED_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

/// 文件名带内容哈希的 Pagefind 索引分片。
const PAGEFIND_INDEX_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

/// 文件名固定但内容随部署变化的入口文件。
const MUST_REVALIDATE_CACHE_CONTROL: &str = "public, max-age=0, must-revalidate";

/// 执行任务，返回进程退出码。
pub(crate) fn run(
    repo: &Repo,
    site_dir: &str,
    redirects: Option<&Path>,
    out: Option<&Path>,
) -> Result<i32> {
    let json = render(repo.root(), site_dir, redirects)?;
    match out {
        Some(path) => {
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)
                    .with_context(|| format!("无法创建目录 {}", parent.display()))?;
            }
            fs::write(path, &json).with_context(|| format!("无法写入 {}", path.display()))?;
            println!("gen-vercel-json: 已写入 {}", path.display());
        }
        None => print!("{json}"),
    }
    Ok(0)
}

/// 一条缓存规则：`source`、`Cache-Control` 值，以及可选的查询串键（只在该
/// 查询参数存在时命中，用于 `get_url(cachebust=true)` 生成的 `?h=<哈希>`）。
struct CacheRule {
    source: &'static str,
    value: &'static str,
    has_query: Option<&'static str>,
}

/// 分级缓存规则，顺序即输出顺序。
const CACHE_RULES: [CacheRule; 14] = [
    CacheRule {
        source: "/",
        value: HTML_CACHE_CONTROL,
        has_query: None,
    },
    CacheRule {
        source: "/(.*)/",
        value: HTML_CACHE_CONTROL,
        has_query: None,
    },
    CacheRule {
        source: "/pagefind/index/(.*)",
        value: PAGEFIND_INDEX_CACHE_CONTROL,
        has_query: None,
    },
    CacheRule {
        source: "/pagefind/fragment/(.*)",
        value: PAGEFIND_INDEX_CACHE_CONTROL,
        has_query: None,
    },
    CacheRule {
        source: "/pagefind/filter/(.*)",
        value: PAGEFIND_INDEX_CACHE_CONTROL,
        has_query: None,
    },
    CacheRule {
        source: "/pagefind/wasm.(.*)",
        value: "public, max-age=604800",
        has_query: None,
    },
    CacheRule {
        source: "/pagefind/pagefind-entry.json",
        value: MUST_REVALIDATE_CACHE_CONTROL,
        has_query: None,
    },
    CacheRule {
        source: "/pagefind/pagefind.js",
        value: MUST_REVALIDATE_CACHE_CONTROL,
        has_query: None,
    },
    CacheRule {
        source: "/main.css",
        value: HASHED_CACHE_CONTROL,
        has_query: Some("h"),
    },
    CacheRule {
        source: "/css/(.*)",
        value: HASHED_CACHE_CONTROL,
        has_query: Some("h"),
    },
    CacheRule {
        source: "/js/(.*)",
        value: HASHED_CACHE_CONTROL,
        has_query: Some("h"),
    },
    CacheRule {
        source: "/fonts/(.*)",
        value: "public, max-age=2592000",
        has_query: None,
    },
    CacheRule {
        source: "/logo.svg",
        value: "public, max-age=604800",
        has_query: None,
    },
    CacheRule {
        source: "/favicon.ico",
        value: "public, max-age=604800",
        has_query: None,
    },
];

/// 生成 `vercel.json` 的完整文本（以换行结尾）。
pub(crate) fn render(
    theme_root: &Path,
    site_dir: &str,
    redirects_file: Option<&Path>,
) -> Result<String> {
    let headers_src = theme_root
        .join("static")
        .join("_headers.pagefind.analytics");
    let headers_text = fs::read_to_string(&headers_src)
        .with_context(|| format!("gen-vercel-json: 无法读取 {}", headers_src.display()))?;
    let headers = parse_headers(&headers_text)?;

    let header_value = |name: &str| -> Result<String> {
        headers
            .get(name)
            .filter(|value| !value.is_empty())
            .cloned()
            .with_context(|| {
                format!(
                    "gen-vercel-json: {} 的 /* 块缺少 {name}",
                    headers_src.display()
                )
            })
    };
    let security = [
        (
            "Strict-Transport-Security",
            header_value("strict-transport-security")?,
        ),
        (
            "X-Content-Type-Options",
            header_value("x-content-type-options")?,
        ),
        ("X-Frame-Options", header_value("x-frame-options")?),
        ("Referrer-Policy", header_value("referrer-policy")?),
        ("Permissions-Policy", header_value("permissions-policy")?),
        (
            "Content-Security-Policy",
            header_value("content-security-policy")?,
        ),
    ];

    let redirects_json = match redirects_file {
        None => "[]".to_string(),
        Some(path) => {
            let text = fs::read_to_string(path)
                .with_context(|| format!("gen-vercel-json: 无法读取 {}", path.display()))?;
            let parsed = serde_json::from_str::<Value>(&text)
                .with_context(|| format!("gen-vercel-json: {} 必须是合法 JSON", path.display()))?;
            if !parsed.is_array() {
                bail!("gen-vercel-json: {} 必须是 JSON 数组", path.display());
            }
            text.trim_end_matches(['\r', '\n']).to_string()
        }
    };

    let (install_command, build_command) = if site_dir == "demo" {
        (
            "bash ./vercel-install.sh".to_string(),
            "bash ./vercel-build.sh".to_string(),
        )
    } else {
        (
            format!("SITE_DIR={site_dir} bash ./vercel-install.sh"),
            format!("SITE_DIR={site_dir} bash ./vercel-build.sh"),
        )
    };

    let quoted = |value: &str| serde_json::to_string(value).expect("字符串总能序列化为 JSON");

    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"$schema\": \"https://openapi.vercel.sh/vercel.json\",\n");
    out.push_str("  \"framework\": null,\n");
    out.push_str(&format!(
        "  \"installCommand\": {},\n",
        quoted(&install_command)
    ));
    out.push_str(&format!(
        "  \"buildCommand\": {},\n",
        quoted(&build_command)
    ));
    out.push_str(&format!(
        "  \"outputDirectory\": {},\n",
        quoted(&format!("{site_dir}/public"))
    ));
    out.push_str("  \"cleanUrls\": true,\n");
    out.push_str("  \"trailingSlash\": true,\n");
    out.push_str(&format!("  \"redirects\": {redirects_json},\n"));
    out.push_str("  \"headers\": [\n");

    // 全站安全头：`/(.*)` 命中每个路径，与下面的缓存规则叠加生效。
    out.push_str("    {\n      \"source\": \"/(.*)\",\n      \"headers\": [\n");
    for (index, (key, value)) in security.iter().enumerate() {
        let comma = if index + 1 < security.len() { "," } else { "" };
        out.push_str(&format!(
            "        {{ \"key\": {}, \"value\": {} }}{comma}\n",
            quoted(key),
            quoted(value)
        ));
    }
    out.push_str("      ]\n    },\n");

    for (index, rule) in CACHE_RULES.iter().enumerate() {
        out.push_str("    {\n");
        out.push_str(&format!("      \"source\": {},\n", quoted(rule.source)));
        if let Some(key) = rule.has_query {
            out.push_str(&format!(
                "      \"has\": [{{ \"type\": \"query\", \"key\": {} }}],\n",
                quoted(key)
            ));
        }
        out.push_str("      \"headers\": [\n");
        out.push_str(&format!(
            "        {{ \"key\": \"Cache-Control\", \"value\": {} }}\n",
            quoted(rule.value)
        ));
        out.push_str("      ]\n");
        // 数组最后一个元素后面不能有逗号。
        out.push_str(if index + 1 < CACHE_RULES.len() {
            "    },\n"
        } else {
            "    }\n"
        });
    }

    out.push_str("  ]\n}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::indexing_slicing,
        reason = "测试固定夹具：索引常量字符串与已知长度数组"
    )]
    use super::*;

    const HEADERS: &str = "# zola-vitepress-theme default headers (Cloudflare Pages / Netlify `_headers`).\n/*\n  Strict-Transport-Security: max-age=63072000; includeSubDomains; preload\n  X-Content-Type-Options: nosniff\n  X-Frame-Options: DENY\n  Referrer-Policy: strict-origin-when-cross-origin\n  Permissions-Policy: camera=()\n  Cache-Control: public, max-age=9999\n  Content-Security-Policy: default-src 'none'; script-src 'self'\n";

    fn theme() -> tempfile::TempDir {
        let temp = tempfile::tempdir().expect("tempdir");
        fs::create_dir_all(temp.path().join("static")).expect("mkdir static");
        fs::write(
            temp.path().join("static/_headers.pagefind.analytics"),
            HEADERS,
        )
        .expect("write headers");
        temp
    }

    #[test]
    fn output_is_valid_json_with_the_expected_shape() {
        let temp = theme();
        let json = render(temp.path(), "demo", None).expect("render");
        let value: Value = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(value["framework"], Value::Null);
        assert_eq!(value["outputDirectory"], "demo/public");
        assert_eq!(value["cleanUrls"], true);
        assert_eq!(value["trailingSlash"], true);
        assert_eq!(value["redirects"], Value::Array(vec![]));
        assert_eq!(value["installCommand"], "bash ./vercel-install.sh");
        assert_eq!(value["buildCommand"], "bash ./vercel-build.sh");
        let headers = value["headers"].as_array().expect("headers array");
        assert_eq!(headers.len(), 15, "1 security + 14 cache rules");
        let root = &headers[0];
        assert_eq!(root["source"], "/(.*)");
        let root_headers = root["headers"].as_array().expect("root headers");
        assert_eq!(root_headers.len(), 6, "only the six security headers");
        // 只有根块里的安全头进入 vercel.json；同块里的 Cache-Control 不得泄漏成全站规则。
        assert!(
            root_headers.iter().all(|h| h["key"] != "Cache-Control"),
            "{root_headers:?}"
        );
        assert_eq!(root_headers[0]["key"], "Strict-Transport-Security");
        assert_eq!(root_headers[5]["key"], "Content-Security-Policy");
        assert!(json.ends_with("  ]\n}\n"), "trailing structure");
    }

    #[test]
    fn html_cache_uses_the_recommended_edge_ttl() {
        let temp = theme();
        let json = render(temp.path(), "demo", None).expect("render");
        assert!(json.contains(HTML_CACHE_CONTROL), "{json}");
        assert!(!json.contains("s-maxage=600"), "the old 600 s TTL is gone");
    }

    #[test]
    fn hashed_assets_are_matched_by_query_key() {
        let temp = theme();
        let value: Value =
            serde_json::from_str(&render(temp.path(), "demo", None).expect("render"))
                .expect("json");
        let main_css = value["headers"]
            .as_array()
            .expect("headers")
            .iter()
            .find(|rule| rule["source"] == "/main.css")
            .expect("main.css rule");
        assert_eq!(main_css["has"][0]["type"], "query");
        assert_eq!(main_css["has"][0]["key"], "h");
        assert_eq!(main_css["headers"][0]["value"], HASHED_CACHE_CONTROL);
    }

    #[test]
    fn redirects_file_is_embedded_verbatim_after_array_validation() {
        let temp = theme();
        let redirects = temp.path().join("vercel.redirects.json");
        fs::write(&redirects, "  [\n    {\n      \"source\": \"/a\",\n      \"destination\": \"/b/\",\n      \"permanent\": true\n    }\n  ]\n\n")
            .expect("write redirects");
        let json = render(temp.path(), "demo", Some(&redirects)).expect("render");
        // 原样嵌入（含前导空格），只去掉文件末尾换行，保证仍是合法 JSON。
        assert!(
            json.contains("  \"redirects\":   [\n    {\n      \"source\": \"/a\""),
            "{json}"
        );
        let value: Value = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(value["redirects"][0]["source"], "/a");

        fs::write(&redirects, "{\"source\": \"/a\"}").expect("write object");
        let err = render(temp.path(), "demo", Some(&redirects)).expect_err("must reject object");
        assert!(err.to_string().contains("必须是 JSON 数组"), "{err:#}");

        fs::write(&redirects, "not json").expect("write junk");
        assert!(render(temp.path(), "demo", Some(&redirects)).is_err());
    }

    #[test]
    fn custom_site_dir_prefixes_the_shim_commands() {
        let temp = theme();
        let value: Value =
            serde_json::from_str(&render(temp.path(), "site", None).expect("render"))
                .expect("json");
        assert_eq!(
            value["installCommand"],
            "SITE_DIR=site bash ./vercel-install.sh"
        );
        assert_eq!(
            value["buildCommand"],
            "SITE_DIR=site bash ./vercel-build.sh"
        );
        assert_eq!(value["outputDirectory"], "site/public");
    }

    #[test]
    fn missing_security_header_is_an_error() {
        let temp = theme();
        fs::write(
            temp.path().join("static/_headers.pagefind.analytics"),
            HEADERS.replace("  X-Frame-Options: DENY\n", ""),
        )
        .expect("write headers");
        let err = render(temp.path(), "demo", None).expect_err("must fail");
        assert!(err.to_string().contains("x-frame-options"), "{err:#}");
    }

    #[test]
    fn run_writes_the_file_and_creates_parent_directories() {
        let temp = theme();
        let repo = Repo::at(temp.path());
        let out = temp.path().join("nested/dir/vercel.json");
        let code = run(&repo, "demo", None, Some(&out)).expect("run");
        assert_eq!(code, 0);
        let written = fs::read_to_string(&out).expect("read");
        assert!(serde_json::from_str::<Value>(&written).is_ok());
        assert!(written.contains(HTML_CACHE_CONTROL));
    }

    #[test]
    fn last_cache_rule_has_no_trailing_comma() {
        // JSON 数组末尾多一个逗号会让 Vercel 拒绝整份配置。
        let temp = theme();
        let json = render(temp.path(), "demo", None).expect("render");
        let value: Value = serde_json::from_str(&json).expect("valid JSON");
        let headers = value["headers"].as_array().expect("headers");
        let last = headers.last().expect("last rule");
        assert_eq!(last["source"], "/favicon.ico");
        assert_eq!(last["headers"][0]["value"], "public, max-age=604800");
    }

    #[test]
    fn values_are_json_escaped() {
        // CSP 里有引号与反斜杠时必须被正确转义，而不是像 shell 版那样靠 sed。
        let temp = theme();
        fs::write(
            temp.path().join("static/_headers.pagefind.analytics"),
            HEADERS.replace("script-src 'self'", "script-src 'self' \"x\" \\\\y"),
        )
        .expect("write headers");
        let json = render(temp.path(), "demo", None).expect("render");
        let value: Value = serde_json::from_str(&json).expect("valid JSON");
        let csp = &value["headers"][0]["headers"][5]["value"];
        // 往返后仍是两个反斜杠：serde_json 在输出里写成 \\，解析时再还原。
        assert_eq!(csp, "default-src 'none'; script-src 'self' \"x\" \\\\y");
    }
}
