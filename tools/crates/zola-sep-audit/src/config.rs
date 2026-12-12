//! `zola.toml` 的最小读取，逐条镜像 `bin/audit-build.ts` 的 `readConfig()`。
//!
//! 这里刻意**不用** TOML 解析器：TS 版就是在文本上跑四条正则，`[extra]` 之后用
//! 切片判断，行为（含"只看第一个 `[extra]` 小节""空字符串也算配置了 Analytics"这类
//! 细节）必须保持一致，换成结构化解析会改变判定结果。

use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use regex::Regex;

/// `^base_url\s*=\s*"([^"]*)"`（多行）。
static BASE_URL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^base_url\s*=\s*"([^"]*)""#).expect("静态正则必然有效"));

/// `^\[extra\]\s*$`（多行）。
static EXTRA_HEADER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\[extra\]\s*$").expect("静态正则必然有效"));

/// `^\s*integrity\s*=\s*false\s*$`（多行）。
static INTEGRITY_OFF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*integrity\s*=\s*false\s*$").expect("静态正则必然有效"));

/// `^\s*analytics_google\s*=\s*"`（多行）。
static ANALYTICS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^\s*analytics_google\s*=\s*""#).expect("静态正则必然有效"));

/// 从 `zola.toml` 读出的审计开关。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// `base_url` 原文；缺省为 `http://localhost:1111`。
    pub base_url: String,
    /// 是否要求本地脚本/样式带 integrity（`[extra] integrity = false` 时关闭）。
    pub integrity: bool,
    /// 是否放行显式配置的 Google Analytics 外联（只看是否出现带引号的 key）。
    pub allow_ga: bool,
}

/// 读取并解析配置文件。
pub fn load(path: &Path) -> Result<Config> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("无法读取配置文件 {}", path.display()))?;
    Ok(parse(&text))
}

/// 在文本上复现 TS 版的四条判定。
pub fn parse(text: &str) -> Config {
    let base_url = BASE_URL_RE
        .captures(text)
        .map(|caps| caps[1].to_string())
        .unwrap_or_else(|| "http://localhost:1111".to_string());

    let extra = extra_section(text);
    let integrity = !INTEGRITY_OFF_RE.is_match(&extra);
    let allow_ga = ANALYTICS_RE.is_match(&extra);

    Config {
        base_url,
        integrity,
        allow_ga,
    }
}

/// `toml.split(/^\[extra\]\s*$/m)[1] ?? ""` 的等价切片。
///
/// `split` 取 `[1]` 即"第一个 `[extra]` 之后、第二个 `[extra]` 之前"的片段；只有
/// 一个 `[extra]` 时就是文件剩余部分。
fn extra_section(text: &str) -> String {
    let Some(first) = EXTRA_HEADER_RE.find(text) else {
        return String::new();
    };
    let rest = &text[first.end()..];
    match EXTRA_HEADER_RE.find(rest) {
        Some(second) => rest[..second.start()].to_string(),
        None => rest.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_typescript_fallbacks() {
        let config = parse("");
        assert_eq!(config.base_url, "http://localhost:1111");
        assert!(config.integrity, "缺少 [extra] 时默认要求 SRI");
        assert!(!config.allow_ga);
    }

    #[test]
    fn base_url_is_taken_from_the_first_match() {
        let config = parse("base_url = \"https://a.example/x/\"\ntitle = \"t\"\n");
        assert_eq!(config.base_url, "https://a.example/x/");
    }

    #[test]
    fn integrity_false_disables_sri() {
        let text = "base_url = \"http://x/\"\n[extra]\nintegrity = false\n";
        assert!(!parse(text).integrity);
        // 缩进写法也算关闭。
        assert!(!parse("[extra]\n  integrity = false  \n").integrity);
        // `integrity = true` 或其它值不影响开启状态。
        assert!(parse("[extra]\nintegrity = true\n").integrity);
    }

    #[test]
    fn analytics_detection_matches_empty_string_too() {
        // 与 TS 一致：只要出现 `analytics_google = "` 就放行，即使是空字符串。
        assert!(parse("[extra]\nanalytics_google = \"\"\n").allow_ga);
        assert!(parse("[extra]\nanalytics_google = \"G-XXXX\"\n").allow_ga);
        // 写在 [extra] 之前不算。
        assert!(!parse("analytics_google = \"G-X\"\n[extra]\ntitle = \"t\"\n").allow_ga);
        assert!(!parse("[extra]\n# analytics_google = \"G-X\"\n").allow_ga);
    }

    #[test]
    fn extra_section_stops_at_the_next_extra_header() {
        let text = "[extra]integrity = false\n[extra]\nintegrity = false\n";
        // 第一个 `[extra]` 后面没有换行，正则要求 `$` 紧跟，所以只命中第二个。
        let extra = extra_section(text);
        assert!(extra.contains("integrity = false"));
        assert_eq!(extra.matches("[extra]").count(), 0);

        let two = "[extra]\nintegrity = false\n[extra]\nintegrity = true\n";
        let extra = extra_section(two);
        assert!(extra.contains("integrity = false"));
        assert!(!extra.contains("integrity = true"), "只取第一段");
    }

    #[test]
    fn section_before_extra_is_ignored() {
        let text = "base_url = \"http://x/\"\nintegrity = false\n[extra]\ntitle = \"t\"\n";
        assert!(parse(text).integrity, "不在 [extra] 里的 integrity 不生效");
    }
}
