#![forbid(unsafe_code)]

//! Converter preset (`--preset`): a JSON file with site-wide values.
//!
//! The preset is the single-book counterpart of `--site-config`: it carries
//! the deploying site's identity (title, description, navigation, social
//! links, edit-link pattern, language names, …). Keys that belong at the top
//! level of `zola.toml` are split out; everything else is kept as TOML so it
//! can be written verbatim under `[extra]`, preserving nested shapes such as
//! navigation groups (`items`), per-language labels (`texts`) or
//! `[extra.i18n.<lang>]` tables.
//!
//! Unknown keys are kept rather than rejected: the preset is also the place
//! where a site overrides theme options, and the theme's `[extra]` table is
//! open-ended by design.

use std::path::Path;

use serde_json::Value as JsonValue;
use thiserror::Error;
use toml::Value as TomlValue;

/// A parsed converter preset.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Preset {
    /// Top-level `title` of the generated site.
    pub title: Option<String>,
    /// Top-level `description` of the generated site.
    pub description: Option<String>,
    /// Top-level `default_language` of the generated site.
    pub default_language: Option<String>,
    /// Every other key, ready to be written under `[extra]`.
    pub extra: toml::Table,
}

impl Preset {
    /// `site_title` from the preset, falling back to the site title.
    pub fn site_title(&self) -> &str {
        self.extra
            .get("site_title")
            .and_then(TomlValue::as_str)
            .or(self.title.as_deref())
            .unwrap_or("")
    }
}

/// Errors raised while reading a preset.
#[derive(Debug, Error)]
pub enum PresetError {
    /// The preset file could not be read from disk.
    #[error("无法读取预设 {path}: {source}")]
    Read {
        /// Path shown to the user.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The preset text is not valid JSON.
    #[error("{path}: 预设不是合法 JSON: {source}")]
    Json {
        /// Path shown to the user.
        path: String,
        /// Underlying JSON parse error.
        #[source]
        source: serde_json::Error,
    },
    /// The top-level JSON value is not an object.
    #[error("{path}: 预设顶层必须是 JSON 对象")]
    NotObject {
        /// Path shown to the user.
        path: String,
    },
    /// A top-level key that must be a string has another JSON type.
    #[error("{path}: 预设的 `{key}` 必须是字符串")]
    InvalidType {
        /// Path shown to the user.
        path: String,
        /// Offending top-level key name.
        key: String,
    },
}

/// Read a preset file.
///
/// # Errors
///
/// Returns [`PresetError::Read`] when the file cannot be read, and the same
/// errors as [`from_json`] when its content is invalid.
pub fn load(path: &Path) -> Result<Preset, PresetError> {
    let text = std::fs::read_to_string(path).map_err(|source| PresetError::Read {
        path: path.display().to_string(),
        source,
    })?;
    from_json(&text, &path.display().to_string())
}

/// Parse preset JSON.
///
/// # Errors
///
/// Returns [`PresetError::Json`] when `text` is not valid JSON,
/// [`PresetError::NotObject`] when the top-level value is not an object, and
/// [`PresetError::InvalidType`] when `title`, `description` or
/// `default_language` is present but not a string (or `null`).
pub fn from_json(text: &str, label: &str) -> Result<Preset, PresetError> {
    let value: JsonValue = serde_json::from_str(text).map_err(|source| PresetError::Json {
        path: label.to_string(),
        source,
    })?;
    let JsonValue::Object(mut map) = value else {
        return Err(PresetError::NotObject {
            path: label.to_string(),
        });
    };

    let title = take_top_string(&mut map, "title", label)?;
    let description = take_top_string(&mut map, "description", label)?;
    let default_language = take_top_string(&mut map, "default_language", label)?;
    let extra = match json_to_toml(&JsonValue::Object(map)) {
        Some(TomlValue::Table(table)) => table,
        _ => toml::Table::new(),
    };

    Ok(Preset {
        title,
        description,
        default_language,
        extra,
    })
}

/// Take one of the top-level string keys (`title`, `description`,
/// `default_language`). A wrong type (for example a boolean `title`) is a
/// configuration error rather than a silently dropped value.
fn take_top_string(
    map: &mut serde_json::Map<String, JsonValue>,
    key: &str,
    label: &str,
) -> Result<Option<String>, PresetError> {
    match map.remove(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(text)) => Ok(Some(text)),
        Some(_) => Err(PresetError::InvalidType {
            path: label.to_string(),
            key: key.to_string(),
        }),
    }
}

/// Convert JSON to TOML. JSON `null` has no TOML equivalent and is dropped,
/// matching the reference converter, which skipped undefined values.
fn json_to_toml(value: &JsonValue) -> Option<TomlValue> {
    match value {
        JsonValue::Null => None,
        JsonValue::Bool(value) => Some(TomlValue::Boolean(*value)),
        JsonValue::Number(number) => number
            .as_i64()
            .map(TomlValue::Integer)
            .or_else(|| number.as_f64().map(TomlValue::Float)),
        JsonValue::String(text) => Some(TomlValue::String(text.clone())),
        JsonValue::Array(items) => Some(TomlValue::Array(
            items.iter().filter_map(json_to_toml).collect(),
        )),
        JsonValue::Object(map) => {
            let mut table = toml::Table::new();
            for (key, item) in map {
                if let Some(item) = json_to_toml(item) {
                    table.insert(key.clone(), item);
                }
            }
            Some(TomlValue::Table(table))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_top_level_keys_from_extra() {
        let preset = from_json(
            r#"{
              "title": "书名",
              "description": "描述",
              "default_language": "zh-CN",
              "site_title": "社区",
              "logo": "logo.svg"
            }"#,
            "preset.json",
        )
        .expect("preset");
        assert_eq!(preset.title.as_deref(), Some("书名"));
        assert_eq!(preset.description.as_deref(), Some("描述"));
        assert_eq!(preset.default_language.as_deref(), Some("zh-CN"));
        assert_eq!(
            preset.extra.get("site_title").and_then(TomlValue::as_str),
            Some("社区")
        );
        assert_eq!(preset.site_title(), "社区");
    }

    #[test]
    fn keeps_nested_nav_shape() {
        let preset = from_json(
            r#"{
              "nav": [
                { "text": "文档", "link": "@/_index.md" },
                { "text": "资源", "activeMatch": "^/resources/", "items": [
                  { "text": "文章", "link": "/posts/", "texts": { "en": "Articles" } }
                ] }
              ]
            }"#,
            "preset.json",
        )
        .expect("preset");
        let nav = preset
            .extra
            .get("nav")
            .and_then(TomlValue::as_array)
            .expect("nav array");
        assert_eq!(nav.len(), 2);
        let second = nav
            .get(1)
            .expect("second nav item")
            .as_table()
            .expect("table");
        assert_eq!(
            second.get("activeMatch").and_then(TomlValue::as_str),
            Some("^/resources/")
        );
        let items = second
            .get("items")
            .and_then(TomlValue::as_array)
            .expect("items");
        let texts = items
            .first()
            .expect("first nav item")
            .as_table()
            .and_then(|item| item.get("texts"))
            .and_then(TomlValue::as_table)
            .expect("texts");
        assert_eq!(
            texts.get("en").and_then(TomlValue::as_str),
            Some("Articles")
        );
    }

    #[test]
    fn drops_null_and_keeps_numbers_and_booleans() {
        let preset = from_json(
            r#"{"logo_width": 24, "show_site_title": true, "og_image": null}"#,
            "preset.json",
        )
        .expect("preset");
        assert_eq!(
            preset
                .extra
                .get("logo_width")
                .and_then(TomlValue::as_integer),
            Some(24)
        );
        assert_eq!(
            preset
                .extra
                .get("show_site_title")
                .and_then(TomlValue::as_bool),
            Some(true)
        );
        assert!(!preset.extra.contains_key("og_image"));
    }

    #[test]
    fn site_title_falls_back_to_title() {
        let preset = from_json(r#"{"title": "书名"}"#, "preset.json").expect("preset");
        assert_eq!(preset.site_title(), "书名");
    }

    #[test]
    fn rejects_non_string_top_level_values() {
        for (json, key) in [
            (r#"{"title": false}"#, "title"),
            (r#"{"description": 12}"#, "description"),
            (r#"{"default_language": ["zh"]}"#, "default_language"),
        ] {
            let error = from_json(json, "preset.json").expect_err("must reject");
            let PresetError::InvalidType { key: got, .. } = error else {
                panic!("unexpected error for {json}");
            };
            assert_eq!(got, key);
        }
        // null 与缺失等同，视为未设置。
        let preset = from_json(r#"{"title": null, "nav": []}"#, "preset.json").expect("preset");
        assert!(preset.title.is_none());
    }

    #[test]
    fn rejects_non_object_and_broken_json() {
        assert!(matches!(
            from_json("[1, 2]", "preset.json"),
            Err(PresetError::NotObject { .. })
        ));
        assert!(matches!(
            from_json("{", "preset.json"),
            Err(PresetError::Json { .. })
        ));
    }

    #[test]
    fn missing_file_is_reported_with_its_path() {
        let error = load(Path::new("does-not-exist.json")).expect_err("missing");
        assert!(error.to_string().contains("does-not-exist.json"));
    }
}
