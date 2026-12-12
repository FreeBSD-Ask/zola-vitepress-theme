#![forbid(unsafe_code)]

//! Site-level configuration read from `--site-config` (TOML).
//!
//! The theme repository stores no deployment-specific values: title,
//! description, navigation, analytics, social links, footer and the home page
//! body all come from the deploying repository. Missing keys fall back to the
//! generic defaults below, which is what the reference implementation does.

use std::path::Path;

use serde_json::Value as JsonValue;
use thiserror::Error;
use toml::Value as TomlValue;

/// One top-level navigation entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavItem {
    pub text: String,
    pub link: String,
}

/// One social link in the footer area.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocialLink {
    pub icon: String,
    pub link: String,
    pub label: String,
}

/// Footer text; at least one field is present.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Footer {
    pub message: Option<String>,
    pub copyright: Option<String>,
}

/// Site-wide configuration used to emit `zola.toml`, the home page and
/// `toc.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct SiteConfig {
    pub title: String,
    pub description: String,
    pub site_title: String,
    pub default_language: String,
    pub logo: String,
    pub logo_width: f64,
    pub logo_height: f64,
    pub favicon: String,
    pub analytics_google: String,
    pub analytics_google_loader: String,
    /// Home page Markdown; `{{docs}}` expands to the document list.
    pub home: String,
    /// Title of the grouped fallback category / the "documents" menu.
    pub nav_docs_title: String,
    pub nav_extra: Vec<NavItem>,
    pub social_links: Vec<SocialLink>,
    pub footer: Option<Footer>,
}

impl Default for SiteConfig {
    fn default() -> Self {
        Self {
            title: "多文档站点".to_string(),
            description: String::new(),
            site_title: String::new(),
            default_language: "zh-CN".to_string(),
            logo: "logo.svg".to_string(),
            logo_width: 32.0,
            logo_height: 32.0,
            favicon: "favicon.ico".to_string(),
            analytics_google: String::new(),
            analytics_google_loader: String::new(),
            home: String::new(),
            nav_docs_title: "文档".to_string(),
            nav_extra: Vec::new(),
            social_links: vec![SocialLink {
                icon: "rss".to_string(),
                link: "/feed.rss".to_string(),
                label: "RSS".to_string(),
            }],
            footer: None,
        }
    }
}

/// Errors raised while reading the site configuration.
#[derive(Debug, Error)]
pub enum SiteError {
    #[error("无法读取 {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}: 不是合法 TOML: {source}")]
    Toml {
        path: String,
        #[source]
        source: toml::de::Error,
    },
}

/// Load the site configuration, falling back to [`SiteConfig::default`].
pub fn load_site_config(path: Option<&Path>) -> Result<SiteConfig, SiteError> {
    let Some(path) = path else {
        return Ok(SiteConfig::default());
    };
    let text = std::fs::read_to_string(path).map_err(|source| SiteError::Read {
        path: path.display().to_string(),
        source,
    })?;
    parse_site_config(&text, &path.display().to_string())
}

/// Parse `--site-config` text.
pub fn parse_site_config(text: &str, label: &str) -> Result<SiteConfig, SiteError> {
    let raw: TomlValue = toml::from_str(text).map_err(|source| SiteError::Toml {
        path: label.to_string(),
        source,
    })?;
    let table = match &raw {
        TomlValue::Table(table) => table.clone(),
        _ => Default::default(),
    };
    let default = SiteConfig::default();

    let string = |key: &str, fallback: &str| -> String {
        match table.get(key) {
            // TOML multi-line strings keep their newlines; a CRLF checkout would
            // otherwise leak `\r` into the generated Markdown, while the
            // reference parser normalizes newlines to LF.
            Some(TomlValue::String(value)) => value.replace("\r\n", "\n"),
            _ => fallback.to_string(),
        }
    };
    let number = |key: &str, fallback: f64| -> f64 {
        match table.get(key) {
            Some(TomlValue::Integer(value)) => *value as f64,
            Some(TomlValue::Float(value)) => *value,
            _ => fallback,
        }
    };

    let nav_extra = match table.get("nav_extra") {
        Some(TomlValue::Array(items)) => items
            .iter()
            .filter_map(|item| {
                let table = item.as_table()?;
                let text = table.get("text")?.as_str()?;
                let link = table.get("link")?.as_str()?;
                Some(NavItem {
                    text: text.to_string(),
                    link: link.to_string(),
                })
            })
            .collect(),
        _ => default.nav_extra.clone(),
    };

    let social_links = match table.get("social_links") {
        Some(TomlValue::Array(items)) => items
            .iter()
            .filter_map(|item| {
                let table = item.as_table()?;
                let icon = table.get("icon")?.as_str()?;
                let link = table.get("link")?.as_str()?;
                let label = table
                    .get("label")
                    .and_then(TomlValue::as_str)
                    .unwrap_or_default();
                Some(SocialLink {
                    icon: icon.to_string(),
                    link: link.to_string(),
                    label: label.to_string(),
                })
            })
            .collect(),
        _ => default.social_links.clone(),
    };

    // Both footer texts are optional; blank counts as unset, and when neither
    // is set the generated `zola.toml` has no `footer` field at all.
    let footer_table = table
        .get("footer")
        .and_then(TomlValue::as_table)
        .cloned()
        .unwrap_or_default();
    let footer_text = |key: &str| -> Option<String> {
        footer_table
            .get(key)
            .and_then(TomlValue::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let footer_message = footer_text("message");
    let footer_copyright = footer_text("copyright");
    let footer = if footer_message.is_some() || footer_copyright.is_some() {
        Some(Footer {
            message: footer_message,
            copyright: footer_copyright,
        })
    } else {
        None
    };

    Ok(SiteConfig {
        title: string("title", &default.title),
        description: string("description", &default.description),
        site_title: string("site_title", &default.site_title),
        default_language: string("default_language", &default.default_language),
        logo: string("logo", &default.logo),
        logo_width: number("logo_width", default.logo_width),
        logo_height: number("logo_height", default.logo_height),
        favicon: string("favicon", &default.favicon),
        analytics_google: string("analytics_google", ""),
        analytics_google_loader: string("analytics_google_loader", ""),
        home: string("home", ""),
        nav_docs_title: string("nav_docs_title", &default.nav_docs_title),
        nav_extra,
        social_links,
        footer,
    })
}

/// Render a number the way JavaScript's `String(number)` does.
pub fn format_js_number(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// Read `site_title` out of a converter preset (`--preset`).
///
/// The multi-book pipeline discards the per-book `zola.toml`, so the only
/// preset value it needs is the fallback title for a book without a root
/// README. Unknown or missing presets keep the empty default.
pub fn preset_site_title(preset: Option<&Path>) -> String {
    let Some(path) = preset else {
        return String::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let Ok(JsonValue::Object(map)) = serde_json::from_str::<JsonValue>(&text) else {
        return String::new();
    };
    map.get("site_title")
        .and_then(JsonValue::as_str)
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_reference() {
        let site = SiteConfig::default();
        assert_eq!(site.title, "多文档站点");
        assert_eq!(site.default_language, "zh-CN");
        assert_eq!(site.nav_docs_title, "文档");
        assert_eq!(site.logo_width, 32.0);
        assert!(site.footer.is_none());
        assert_eq!(site.social_links.len(), 1);
    }

    #[test]
    fn loads_every_field_from_toml() {
        let text = r##"
title = "站点"
description = "描述"
site_title = "社区"
default_language = "zh-CN"
logo = "brand.svg"
logo_width = 48
logo_height = 40
favicon = "icon.ico"
analytics_google = "G-1"
analytics_google_loader = "G-2"
home = "# 首页\n"
nav_docs_title = "书籍"

[[nav_extra]]
text = "社区"
link = "https://example.com"

[[nav_extra]]
text = "缺少链接"

[[social_links]]
icon = "rss"
link = "/feed.rss"

[footer]
message = "  页脚  "
copyright = "© 2026"
"##;
        let site = parse_site_config(text, "theme.toml").expect("site");
        assert_eq!(site.title, "站点");
        assert_eq!(site.logo_width, 48.0);
        assert_eq!(site.logo_height, 40.0);
        assert_eq!(site.home, "# 首页\n");
        // An entry without a link is dropped, not defaulted.
        assert_eq!(site.nav_extra.len(), 1);
        assert_eq!(site.nav_extra[0].text, "社区");
        // A social link without a label keeps an empty label.
        assert_eq!(site.social_links[0].label, "");
        let footer = site.footer.expect("footer");
        assert_eq!(footer.message.as_deref(), Some("页脚"));
        assert_eq!(footer.copyright.as_deref(), Some("© 2026"));
    }

    #[test]
    fn blank_footer_texts_disable_the_table() {
        let site = parse_site_config("[footer]\nmessage = \"   \"\n", "theme.toml").expect("site");
        assert!(site.footer.is_none());
    }

    #[test]
    fn missing_keys_fall_back_to_defaults() {
        let site = parse_site_config("", "theme.toml").expect("site");
        assert_eq!(site.title, SiteConfig::default().title);
        assert_eq!(site.analytics_google, "");
        assert_eq!(site.home, "");
    }

    #[test]
    fn formats_numbers_like_javascript() {
        assert_eq!(format_js_number(32.0), "32");
        assert_eq!(format_js_number(0.0), "0");
        assert_eq!(format_js_number(32.5), "32.5");
    }

    #[test]
    fn rejects_broken_toml() {
        assert!(parse_site_config("title = ", "theme.toml").is_err());
    }

    #[test]
    fn preset_site_title_is_optional() {
        assert_eq!(preset_site_title(None), "");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("preset.json");
        std::fs::write(&path, r#"{"site_title":"FreeBSD 中文社区"}"#).expect("write");
        assert_eq!(preset_site_title(Some(&path)), "FreeBSD 中文社区");
        let missing = dir.path().join("missing.json");
        assert_eq!(preset_site_title(Some(&missing)), "");
    }
}
