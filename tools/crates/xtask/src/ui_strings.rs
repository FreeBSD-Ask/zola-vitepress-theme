//! `cargo xtask check-ui-strings` — 校验界面文案的键集在各副本间保持一致。
//!
//! 对应 `bin/check-ui-strings.ts`。文案**值**允许不同，只有**键集**必须一致：
//!
//! * `theme.toml [extra.i18n.en]`
//! * `theme.toml [extra.i18n.zh-CN]`
//! * `templates/components/i18n.html` 的 `defaults` 表（键集基准）
//! * `zola.toml [extra]`（演示站点，只要求覆盖全部界面键）
//! * `bin/gitbook2zola.ts` 的 `uiStrings` 表（**可选**，见下）
//!
//! ## 与 TS 版的差异（有意为之）
//!
//! TS 版直接正则扫描 `bin/gitbook2zola.ts` 源码。P5 阶段会删除 `bin/*.ts`，那时这条
//! 来源不再存在，因此 Rust 版把它降级为**可选**来源：
//!
//! * 文件存在 → 仍然解析它的 `const uiStrings = { … }` 机器可读键表并按精确集合比对，
//!   与 TS 版行为一致（当前仓库即如此）；
//! * 文件不存在 → 跳过该来源，改为在 `theme.toml` + `templates/components/i18n.html`
//!   + `zola.toml` 三处之间比对，并在输出里说明跳过。
//!
//! 端口后的转换器（`gitbook2zola-core`）一旦成为唯一文案来源，只要让这里的可选来源
//! 指向它即可，无需再改判定逻辑。
//!
//! `theme.toml` / `zola.toml` 用真正的 TOML 解析（键集语义比行正则可靠），模板与 TS
//! 源码这两处仍按 TS 版的定位规则切片后提取。

use std::collections::BTreeSet;

use anyhow::{bail, Context, Result};
use regex::Regex;

use crate::paths::{read_text, Repo};

/// 一处文案来源。
struct SourceSet {
    /// 展示名，直接进错误信息。
    label: String,
    /// 该来源声明的键集。
    keys: BTreeSet<String>,
    /// 是否要求与基准完全相等（`zola.toml [extra]` 还带非界面键，只做子集检查）。
    exact: bool,
}

/// 执行任务，返回进程退出码。
pub fn run(repo: &Repo) -> Result<i32> {
    let theme_toml = read_text(&repo.join("theme.toml"))?;
    let zola_toml = read_text(&repo.join("zola.toml"))?;
    let i18n_html = read_text(&repo.join("templates/components/i18n.html"))?;

    let theme = parse_toml(&theme_toml, "theme.toml")?;
    let en = table_keys(
        &theme,
        &["extra", "i18n", "en"],
        "theme.toml [extra.i18n.en]",
    )?;
    let zh = table_keys(
        &theme,
        &["extra", "i18n", "zh-CN"],
        "theme.toml [extra.i18n.zh-CN]",
    )?;

    let defaults = template_defaults(&i18n_html)?;

    let demo_toml = parse_toml(&zola_toml, "zola.toml")?;
    let demo = table_keys(&demo_toml, &["extra"], "zola.toml [extra]")?;

    let mut sources = vec![
        SourceSet {
            label: "theme.toml [extra.i18n.en]".to_string(),
            keys: en,
            exact: true,
        },
        SourceSet {
            label: "theme.toml [extra.i18n.zh-CN]".to_string(),
            keys: zh,
            exact: true,
        },
        SourceSet {
            label: "templates/components/i18n.html defaults".to_string(),
            keys: defaults.clone(),
            exact: true,
        },
    ];

    let converter = repo.join("bin/gitbook2zola.ts");
    if converter.is_file() {
        let text = read_text(&converter)?;
        sources.push(SourceSet {
            label: "bin/gitbook2zola.ts uiStrings".to_string(),
            keys: converter_ui_strings(&text)?,
            exact: true,
        });
    } else {
        eprintln!(
            "note: 未找到 bin/gitbook2zola.ts（P5 已删除 TS 脚本？），跳过该来源；\
             改为 theme.toml + i18n.html + zola.toml 三处比对"
        );
    }

    sources.push(SourceSet {
        label: "zola.toml [extra]".to_string(),
        keys: demo,
        // 演示配置还带着非界面键，只要求界面键都存在。
        exact: false,
    });

    let mut failed = false;
    for source in &sources {
        let missing: Vec<&String> = defaults
            .iter()
            .filter(|key| !source.keys.contains(*key))
            .collect();
        let extra: Vec<&String> = if source.exact {
            source
                .keys
                .iter()
                .filter(|key| !defaults.contains(*key))
                .collect()
        } else {
            Vec::new()
        };
        if missing.is_empty() && extra.is_empty() {
            continue;
        }
        failed = true;
        if !missing.is_empty() {
            eprintln!("{}: missing {}", source.label, join(&missing));
        }
        if !extra.is_empty() {
            eprintln!("{}: extra {}", source.label, join(&extra));
        }
    }

    if failed {
        return Ok(1);
    }
    println!(
        "UI strings in sync ({} keys, {} sources)",
        defaults.len(),
        sources.len()
    );
    Ok(0)
}

fn join(keys: &[&String]) -> String {
    keys.iter()
        .map(|key| key.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_toml(text: &str, label: &str) -> Result<toml::Table> {
    toml::from_str(text).with_context(|| format!("{label} 不是合法 TOML"))
}

fn table_keys(table: &toml::Table, path: &[&str], label: &str) -> Result<BTreeSet<String>> {
    let mut current = toml::Value::Table(table.clone());
    for segment in path {
        let next = current
            .get(*segment)
            .with_context(|| format!("{label}: 缺少 [{segment}] 小节"))?
            .clone();
        current = next;
    }
    let table = current
        .as_table()
        .with_context(|| format!("{label} 应为表"))?;
    Ok(table.keys().cloned().collect())
}

/// 从 `templates/components/i18n.html` 的 `{%- set defaults = { … } -%}` 里取键集。
fn template_defaults(html: &str) -> Result<BTreeSet<String>> {
    let start = html
        .find("{%- set defaults = {")
        .context("无法在 templates/components/i18n.html 里找到 defaults 表")?;
    let end = html[start..]
        .find("} -%}")
        .map(|offset| start + offset)
        .context("无法确定 templates/components/i18n.html defaults 表的结束位置")?;
    let block = &html[start..end];
    let re = Regex::new(r#""([A-Za-z_]\w*)":"#).expect("静态正则必然有效");
    let keys: BTreeSet<String> = re
        .captures_iter(block)
        .map(|caps| caps[1].to_string())
        .collect();
    if keys.is_empty() {
        bail!("templates/components/i18n.html defaults 表里没有解析出任何键");
    }
    Ok(keys)
}

/// 从 `bin/gitbook2zola.ts` 的 `const uiStrings … = { … };` 里取键集。
fn converter_ui_strings(text: &str) -> Result<BTreeSet<String>> {
    let start = text
        .find("const uiStrings")
        .context("无法在 bin/gitbook2zola.ts 里找到 uiStrings 表")?;
    let end = text[start..]
        .find("};")
        .map(|offset| start + offset)
        .context("无法确定 bin/gitbook2zola.ts uiStrings 表的结束位置")?;
    let block = &text[start..end];
    let re = Regex::new(r"(?m)^\s*([A-Za-z_]\w*):").expect("静态正则必然有效");
    let keys: BTreeSet<String> = re
        .captures_iter(block)
        .map(|caps| caps[1].to_string())
        .collect();
    if keys.is_empty() {
        bail!("bin/gitbook2zola.ts uiStrings 表里没有解析出任何键");
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTML: &str = r#"{%- set defaults = {
  "nav_menu_label": "Main Navigation",
  "rss_only_key": "x",
} -%}
<span>{{ defaults }}</span>"#;

    const TS: &str = r#"
    const uiStrings: Record<string, string> = {
      nav_menu_label: "Main Navigation",
      rss_only_key: "x"
    };
    const pickBool = () => true;
"#;

    const TOML_TEXT: &str = r#"[extra]
site_title = "t"
nav_menu_label = "Main Navigation"
rss_only_key = "x"

[extra.i18n]
"#;

    const TOML_THEME: &str = r#"[extra.i18n.en]
nav_menu_label = "Main Navigation"
rss_only_key = "x"

[extra.i18n.zh-CN]
nav_menu_label = "主导航"
rss_only_key = "x"
"#;

    #[test]
    fn template_defaults_extracts_quoted_keys() {
        let keys = template_defaults(HTML).expect("可解析");
        assert_eq!(keys.len(), 2);
        assert!(keys.contains("nav_menu_label"));
        assert!(keys.contains("rss_only_key"));
    }

    #[test]
    fn converter_ui_strings_extracts_unquoted_keys() {
        let keys = converter_ui_strings(TS).expect("可解析");
        assert_eq!(keys.len(), 2);
        assert!(keys.contains("nav_menu_label"));
    }

    #[test]
    fn table_keys_reads_nested_toml_extra() {
        let table = parse_toml(TOML_TEXT, "zola.toml").expect("合法 TOML");
        let keys = table_keys(&table, &["extra"], "zola.toml [extra]").expect("可取键");
        assert!(keys.contains("nav_menu_label"));
        // [extra] 表也包含子表名 i18n，与 TS 版切片语义不同但不影响子集检查。
        assert!(keys.contains("i18n"));
    }

    #[test]
    fn table_keys_reports_missing_table() {
        let table = parse_toml(TOML_TEXT, "zola.toml").expect("合法 TOML");
        let err = table_keys(&table, &["extra", "nope"], "[extra.nope]").expect_err("应报错");
        assert!(err.to_string().contains("[extra.nope]"));
    }

    #[test]
    fn parsing_failures_are_reported() {
        assert!(template_defaults("<span>nothing</span>").is_err());
        assert!(converter_ui_strings("const other = 1;").is_err());
        assert!(parse_toml("not = = toml", "x.toml").is_err());
    }

    #[test]
    fn optional_converter_source_is_skipped_when_absent() {
        // 仓库里没有 bin/gitbook2zola.ts 时（P5 之后），判定必须退化为三处比对。
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        std::fs::create_dir_all(repo.join("templates/components")).expect("mkdir");
        std::fs::write(repo.join("theme.toml"), TOML_THEME).expect("write");
        std::fs::write(repo.join("zola.toml"), TOML_TEXT).expect("write");
        std::fs::write(repo.join("templates/components/i18n.html"), HTML).expect("write");

        let code = run(&repo).expect("缺失可选来源不应报错");
        assert_eq!(code, 0, "三处一致时退出码应为 0");
        assert!(!repo.join("bin/gitbook2zola.ts").exists());
    }
}
