//! `zola.toml` 的配置读取。
//!
//! 早期实现逐条复刻 TS 版在文本上跑的正则与 `[extra]` 切片，带来三处真实误判：
//! `analytics_google = ""` 空字符串也被当成“配置了 Analytics”、
//! `[extra.footer]` 里的 `integrity = false` 会被切片当成 `[extra]` 的键而误关
//! SRI、TOML 语法错误被静默当成默认值。这里改用 workspace 已有的 `toml`
//! 解析器，按 Zola 的真实取值路径读 `extra.analytics_google` 与 `extra.integrity`。

use std::path::Path;

use anyhow::{Context, Result};

/// 从 `zola.toml` 读出的审计开关。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Config {
    /// `base_url` 原文；缺省为 `http://localhost:1111`。
    pub base_url: String,
    /// 是否要求本地脚本/样式带 integrity（`[extra] integrity = false` 时关闭）。
    pub integrity: bool,
    /// 是否放行显式配置的 Google Analytics 外联（`extra.analytics_google` 为非空字符串）。
    pub allow_ga: bool,
    /// 配置不是合法 TOML 时的错误信息。此时三个开关都取默认值，让其余检查照常列出
    /// 产物问题；调用方必须把它作为一条失败项报出，不能静默放过。
    pub error: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_url: "http://localhost:1111".to_string(),
            integrity: true,
            allow_ga: false,
            error: None,
        }
    }
}

/// 读取并解析配置文件。
pub(crate) fn load(path: &Path) -> Result<Config> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("无法读取配置文件 {}", path.display()))?;
    Ok(parse(&text))
}

/// 解析 TOML，按 Zola 的真实取值路径读 `base_url`、`extra.integrity` 与
/// `extra.analytics_google`。语法错误记入 [`Config::error`]，开关取默认值。
pub(crate) fn parse(text: &str) -> Config {
    let (table, error) = match toml::from_str::<toml::Table>(text) {
        Ok(table) => (table, None),
        Err(err) => (toml::Table::new(), Some(err.message().to_string())),
    };
    let extra = table.get("extra").and_then(toml::Value::as_table);

    Config {
        error,
        base_url: table
            .get("base_url")
            .and_then(toml::Value::as_str)
            .unwrap_or("http://localhost:1111")
            .to_string(),
        integrity: extra.and_then(|extra| extra.get("integrity"))
            != Some(&toml::Value::Boolean(false)),
        allow_ga: extra
            .and_then(|extra| extra.get("analytics_google"))
            .and_then(toml::Value::as_str)
            .is_some_and(|value| !value.trim().is_empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_fallbacks() {
        let config = parse("");
        assert_eq!(config.base_url, "http://localhost:1111");
        assert!(config.integrity, "缺少 [extra] 时默认要求 SRI");
        assert!(!config.allow_ga);
    }

    #[test]
    fn base_url_is_read_from_the_top_level() {
        let config = parse("base_url = \"https://a.example/x/\"\ntitle = \"t\"\n");
        assert_eq!(config.base_url, "https://a.example/x/");
    }

    #[test]
    fn invalid_toml_keeps_defaults_and_records_the_error() {
        let config = parse("base_url = [unterminated\n");
        assert_eq!(config.base_url, "http://localhost:1111");
        assert!(config.integrity);
        assert!(!config.allow_ga);
        let error = config.error.expect("语法错误必须被记录，不能静默放过");
        assert!(!error.trim().is_empty(), "错误信息不能为空");
    }

    #[test]
    fn valid_toml_has_no_error() {
        assert_eq!(parse("").error, None);
        assert_eq!(parse("[extra]\nintegrity = false\n").error, None);
    }

    #[test]
    fn wrong_value_types_fall_back_instead_of_failing() {
        // Zola 启动时会拒绝类型错误的配置；审计工具只取类型正确的值，其余按默认处理。
        let config = parse("base_url = 42\n[extra]\nintegrity = \"false\"\nanalytics_google = 1\n");
        assert_eq!(config.base_url, "http://localhost:1111");
        assert!(config.integrity);
        assert!(!config.allow_ga);
        assert_eq!(config.error, None);
    }

    #[test]
    fn integrity_false_disables_sri() {
        let text = "base_url = \"http://x/\"\n[extra]\nintegrity = false\n";
        assert!(!parse(text).integrity);
        // 缩进写法同样有效（TOML 不关心缩进）。
        assert!(!parse("[extra]\n  integrity = false  \n").integrity);
        // `integrity = true` 或其它值不影响开启状态。
        assert!(parse("[extra]\nintegrity = true\n").integrity);
        // 非布尔值不会被当成关闭。
        assert!(parse("[extra]\nintegrity = \"false\"\n").integrity);
    }

    #[test]
    fn nested_extra_tables_do_not_disable_sri() {
        // 回归点：旧切片会把 `[extra.footer]` 的内容也算进 `[extra]`，
        // 导致子表里的同名键误关全站 SRI 检查。
        let text = "[extra.footer]\nintegrity = false\n";
        assert!(parse(text).integrity);
    }

    #[test]
    fn analytics_requires_a_non_empty_extra_string() {
        assert!(!parse("[extra]\nanalytics_google = \"\"\n").allow_ga);
        assert!(!parse("[extra]\nanalytics_google = \"   \"\n").allow_ga);
        assert!(parse("[extra]\nanalytics_google = \"G-XXXX\"\n").allow_ga);
        // 写在 [extra] 之前（顶层）不算。
        assert!(!parse("analytics_google = \"G-X\"\n[extra]\ntitle = \"t\"\n").allow_ga);
        // 注释不算。
        assert!(!parse("[extra]\n# analytics_google = \"G-X\"\n").allow_ga);
        // 嵌在 [extra] 的子表里不是 Zola 的取值路径。
        assert!(!parse("[extra.footer]\nanalytics_google = \"G-X\"\n").allow_ga);
    }

    #[test]
    fn section_before_extra_is_ignored() {
        let text = "base_url = \"http://x/\"\nintegrity = false\n[extra]\ntitle = \"t\"\n";
        assert!(parse(text).integrity, "不在 [extra] 里的 integrity 不生效");
    }
}
