#![forbid(unsafe_code)]

//! TOC v1 data types shared by the `GitBook` importer and the theme validator.
//!
//! The shape is frozen by `schema/toc.schema.json`. Field order follows the
//! schema, optional values are omitted instead of serialized as `null`, and
//! deserialization rejects unknown keys so a typo cannot silently become a
//! new field.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Contract version written by every v1 document.
pub const TOC_VERSION: u32 = 1;

/// Language code → localized text. Kept ordered so serialization is stable.
pub type LocalizedTitles = BTreeMap<String, String>;

/// A sidebar document (`toc.json`, `toc.<lang>.json`, `toc.doc.<slug>.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TocDocument {
    /// Contract version. v1 is always `1`.
    pub version: u32,
    /// Book slug for multi-book sites; omitted for single-book files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book: Option<String>,
    /// Human-readable book title metadata (multi-book builders write it; the
    /// sidebar renders `groups` entries as-is and does not render a title row).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Book home page (`@/…md`) metadata; entries in `groups` are still all
    /// rendered (including the book home entry).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    /// Sidebar groups in SUMMARY.md order. Must contain at least one group.
    pub groups: Vec<TocGroup>,
}

impl TocDocument {
    /// Build a v1 document with the fixed version and no book slug.
    #[must_use]
    pub fn new(groups: Vec<TocGroup>) -> Self {
        Self {
            version: TOC_VERSION,
            book: None,
            title: None,
            home: None,
            groups,
        }
    }

    /// Attach the multi-book slug.
    #[must_use]
    pub fn with_book(mut self, book: impl Into<String>) -> Self {
        self.book = Some(book.into());
        self
    }

    /// Serialize as pretty JSON with two-space indentation and a trailing
    /// newline, matching the repository convention for committed `toc.json`.
    ///
    /// # Errors
    ///
    /// Returns the `serde_json` error if the document cannot be serialized.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        let mut out = serde_json::to_string_pretty(self)?;
        out.push('\n');
        Ok(out)
    }

    /// Parse a document. Unknown fields are rejected by serde.
    ///
    /// # Errors
    ///
    /// Returns the `serde_json` error if the input is not valid JSON or does
    /// not match the schema.
    pub fn from_json_str(input: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(input)
    }

    /// Validate the invariants that JSON Schema expresses but serde cannot:
    /// version, non-empty groups/items, and item shape exclusivity.
    ///
    /// # Errors
    ///
    /// Returns a [`ValidationError`] describing the first violated invariant.
    pub fn validate(&self) -> Result<(), ValidationError> {
        if self.version != TOC_VERSION {
            return Err(ValidationError::Version {
                version: self.version,
                expected: TOC_VERSION,
            });
        }
        if self.groups.is_empty() {
            return Err(ValidationError::EmptyGroups);
        }
        if let Some(book) = &self.book
            && !is_identifier(book)
        {
            return Err(ValidationError::InvalidBook(book.clone()));
        }
        if let Some(home) = &self.home {
            validate_group_link(home)?;
        }
        for group in &self.groups {
            if group.items.is_empty() && group.link.is_none() {
                return Err(ValidationError::EmptyGroupItems {
                    title: group.title.clone(),
                });
            }
            validate_titles(group.titles.as_ref())?;
            if let Some(link) = &group.link {
                validate_group_link(link)?;
            }
            if let Some(keys) = &group.keys {
                for key in keys {
                    validate_key(key)?;
                }
            }
            for item in &group.items {
                validate_item(item)?;
            }
        }
        Ok(())
    }
}

fn validate_titles(titles: Option<&LocalizedTitles>) -> Result<(), ValidationError> {
    if let Some(titles) = titles {
        for (lang, title) in titles {
            if !is_identifier(lang) {
                return Err(ValidationError::InvalidLang(lang.clone()));
            }
            if title.is_empty() {
                return Err(ValidationError::EmptyLocalizedTitle);
            }
        }
    }
    Ok(())
}

fn is_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "toc.schema.json 的 pattern 要求字面小写 .md，.MD 不合法"
)]
fn validate_key(key: &str) -> Result<(), ValidationError> {
    if key.is_empty()
        || key.contains('\\')
        || key.contains('#')
        || key.contains('?')
        || key.chars().any(char::is_whitespace)
        || !key.ends_with(".md")
        || key
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(ValidationError::InvalidKey(key.to_string()));
    }
    Ok(())
}

fn validate_href(href: &str) -> Result<(), ValidationError> {
    let value = href.trim();
    if value.is_empty() || value.chars().any(char::is_whitespace) {
        return Err(ValidationError::InvalidHref(href.to_string()));
    }
    if value.starts_with("//") {
        return Err(ValidationError::InvalidHref(href.to_string()));
    }
    if value.starts_with('/') {
        return Ok(());
    }
    let Some((scheme, _)) = value.split_once(':') else {
        return Err(ValidationError::InvalidHref(href.to_string()));
    };
    // `toc.schema.json` href pattern uses a case-sensitive scheme group, so
    // only lowercase schemes match the JSON Schema regex.
    if matches!(scheme, "http" | "https" | "mailto" | "tel") {
        Ok(())
    } else {
        Err(ValidationError::InvalidHref(href.to_string()))
    }
}

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "toc.schema.json 的 pattern 要求字面小写 .md，.MD 不合法"
)]
fn validate_group_link(link: &str) -> Result<(), ValidationError> {
    let Some(rest) = link.strip_prefix("@/") else {
        return Err(ValidationError::InvalidPath(link.to_string()));
    };
    if link.contains("//")
        || rest.contains('\\')
        || rest.contains('#')
        || rest.contains('?')
        || !rest.ends_with(".md")
        || rest.chars().any(char::is_whitespace)
        || rest
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(ValidationError::InvalidPath(link.to_string()));
    }
    Ok(())
}

fn validate_item(item: &TocItem) -> Result<(), ValidationError> {
    if item.title.is_empty() {
        return Err(ValidationError::EmptyItemTitle);
    }
    validate_titles(item.titles.as_ref())?;
    let has_path = item.path.is_some();
    let has_href = item.href.is_some();
    let has_children = item.children.is_some();

    if has_path && has_href {
        return Err(ValidationError::PathAndHref);
    }
    if has_href && has_children {
        return Err(ValidationError::HrefWithChildren);
    }
    if !has_path && !has_href && !has_children {
        return Err(ValidationError::EmptyItem);
    }
    if let Some(key) = &item.key {
        validate_key(key)?;
    }
    if let Some(path) = &item.path {
        validate_group_link(path)?;
        if let Some(key) = &item.key
            && path != &format!("@/{key}")
        {
            return Err(ValidationError::InvalidPath(path.clone()));
        }
    }
    if let Some(href) = &item.href {
        validate_href(href)?;
    }
    if let Some(keys) = &item.keys {
        for key in keys {
            validate_key(key)?;
        }
    }
    if let Some(children) = &item.children {
        if children.is_empty() {
            return Err(ValidationError::EmptyChildren);
        }
        for child in children {
            validate_item(child)?;
        }
    }
    Ok(())
}

/// A sidebar group (`## Part` or the leading `# Title`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TocGroup {
    /// Plain-text group title. An empty string means the theme renders no
    /// title row.
    pub title: String,
    /// Localized group titles keyed by Zola language code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub titles: Option<LocalizedTitles>,
    /// Whether the group starts collapsed. The theme force-expands the group
    /// containing the current page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<bool>,
    /// Union of every descendant key, for branch highlighting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<String>>,
    /// Whether this group is the SUMMARY `#` wrapper. The theme hides its
    /// title row and renders `items` directly as top-level entries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<bool>,
    /// Optional `@/…md` page path rendered as the group title link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Sidebar entries in SUMMARY.md order. May be empty only when `link`
    /// is set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<TocItem>,
}

/// A sidebar entry: an internal page, an external link, a group header, or a
/// page with children.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TocItem {
    /// Display text. Must be non-empty.
    pub title: String,
    /// Localized display text keyed by Zola language code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub titles: Option<LocalizedTitles>,
    /// Internal page path (`@/…` with a `.md` suffix).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// External or root-relative URL. Mutually exclusive with `path`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// Page key identical to Zola's `doc.relative_path` (with `.md`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// This item plus every descendant key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<String>>,
    /// Whether the branch starts collapsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<bool>,
    /// Child entries. When present the array must not be empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<TocItem>>,
}

/// Structural errors that JSON Schema would report but serde does not.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ValidationError {
    /// Unsupported TOC version; v1 must be this value.
    #[error("不支持的 TOC 版本 {version}，v1 必须是 {expected}")]
    Version {
        /// The version actually found in the document.
        version: u32,
        /// The only version v1 accepts.
        expected: u32,
    },
    /// The TOC must contain at least one group.
    #[error("TOC 必须至少包含一个分组")]
    EmptyGroups,
    /// Invalid book slug.
    #[error("非法的 book slug：{0}")]
    InvalidBook(String),
    /// Invalid page key.
    #[error("非法的页面 key：{0}")]
    InvalidKey(String),
    /// Invalid page path.
    #[error("非法的页面 path：{0}")]
    InvalidPath(String),
    /// Invalid external link href.
    #[error("非法的外链 href：{0}")]
    InvalidHref(String),
    /// Localized title must not be empty.
    #[error("本地化标题不能为空")]
    EmptyLocalizedTitle,
    /// Invalid localized language code.
    #[error("非法的本地化语言码：{0}")]
    InvalidLang(String),
    /// A group must contain at least one item or link.
    #[error("分组“{title}”没有条目或 link，v1 不允许空分组")]
    EmptyGroupItems {
        /// The offending group's title.
        title: String,
    },
    /// An item's title must not be empty.
    #[error("条目标题不能为空")]
    EmptyItemTitle,
    /// An item cannot set both path and href.
    #[error("条目不能同时设置 path 与 href")]
    PathAndHref,
    /// An external-link item cannot have children.
    #[error("外链条目不能带 children")]
    HrefWithChildren,
    /// An item needs at least one of path, href, or children.
    #[error("条目必须至少有 path、href 或 children 之一")]
    EmptyItem,
    /// A children array must not be empty when present.
    #[error("children 出现时不能为空数组")]
    EmptyChildren,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item() -> TocItem {
        TocItem {
            title: "简介".to_string(),
            titles: None,
            path: Some("@/_index.md".to_string()),
            href: None,
            key: Some("_index.md".to_string()),
            keys: Some(vec!["_index.md".to_string()]),
            collapsed: None,
            children: None,
        }
    }

    fn sample_doc() -> TocDocument {
        TocDocument::new(vec![TocGroup {
            title: "Table of contents".to_string(),
            titles: None,
            collapsed: None,
            keys: Some(vec!["_index.md".to_string()]),
            root: Some(true),
            link: None,
            items: vec![sample_item()],
        }])
    }

    fn first_group(doc: &mut TocDocument) -> &mut TocGroup {
        doc.groups.first_mut().expect("fixture has a group")
    }

    fn first_item(doc: &mut TocDocument) -> &mut TocItem {
        first_group(doc)
            .items
            .first_mut()
            .expect("fixture has an item")
    }

    #[test]
    fn serializes_v1_shape_and_omits_empty_optionals() {
        let json = sample_doc().to_json_pretty().expect("serialize");
        assert!(json.starts_with("{\n  \"version\": 1,\n  \"groups\": ["));
        assert!(!json.contains("null"));
        assert!(!json.contains("\"book\""));
        assert!(!json.contains("\"collapsed\""));
        assert!(!json.contains("\"children\""));
        assert!(json.ends_with("}\n"));
        assert!(json.contains("\"path\": \"@/_index.md\""));
        assert!(json.contains("\"key\": \"_index.md\""));
        assert!(json.contains("\"root\": true"));
    }

    #[test]
    fn accepts_link_only_group_and_omits_empty_items() {
        let mut doc = sample_doc();
        first_group(&mut doc).items.clear();
        first_group(&mut doc).link = Some("@/book/_index.md".to_string());
        doc.validate().expect("link-only group is valid");
        let json = doc.to_json_pretty().expect("serialize");
        assert!(json.contains("\"link\": \"@/book/_index.md\""));
        assert!(!json.contains("\"items\""));
    }

    #[test]
    fn rejects_invalid_group_link() {
        for bad in [
            "https://example.com",
            "@/../secret.md",
            "@/book/page",
            "@/book//page.md",
            "@/book/a b.md",
        ] {
            let mut doc = sample_doc();
            first_group(&mut doc).link = Some(bad.to_string());
            assert_eq!(
                doc.validate(),
                Err(ValidationError::InvalidPath(bad.to_string()))
            );
        }
    }

    #[test]
    fn serializes_book_when_present() {
        let json = sample_doc()
            .with_book("freebsd")
            .to_json_pretty()
            .expect("serialize");
        assert!(json.contains("\"book\": \"freebsd\""));
    }

    #[test]
    fn rejects_unknown_fields_on_deserialize() {
        let json = r#"{"version":1,"groups":[],"unexpected":true}"#;
        assert!(TocDocument::from_json_str(json).is_err());

        let item_json =
            r#"{"version":1,"groups":[{"title":"x","items":[{"title":"a","noIcon":true}]}]}"#;
        assert!(TocDocument::from_json_str(item_json).is_err());
    }

    #[test]
    fn accepts_camel_case_field_names() {
        let json = r#"{"version":1,"groups":[{"title":"x","collapsed":true,"items":[{"title":"a","href":"https://example.com","noIcon":false}]}]}"#;
        // noIcon is not part of v1, so it must be rejected.
        assert!(TocDocument::from_json_str(json).is_err());

        let json = r#"{"version":1,"groups":[{"title":"x","collapsed":true,"items":[{"title":"a","href":"https://example.com"}]}]}"#;
        let doc = TocDocument::from_json_str(json).expect("parse");
        assert_eq!(
            doc.groups.first().and_then(|group| group.collapsed),
            Some(true)
        );
    }

    #[test]
    fn rejects_empty_groups() {
        let doc = TocDocument::new(Vec::new());
        assert_eq!(doc.validate(), Err(ValidationError::EmptyGroups));
    }

    #[test]
    fn rejects_empty_group_items() {
        let doc = TocDocument::new(vec![TocGroup {
            title: "x".to_string(),
            titles: None,
            collapsed: None,
            keys: None,
            root: None,
            link: None,
            items: Vec::new(),
        }]);
        assert_eq!(
            doc.validate(),
            Err(ValidationError::EmptyGroupItems {
                title: "x".to_string()
            })
        );
    }

    #[test]
    fn accepts_valid_document() {
        sample_doc().validate().expect("valid");
    }

    #[test]
    fn href_requires_lowercase_scheme_matching_json_schema() {
        let mut doc = sample_doc();
        {
            let item = first_item(&mut doc);
            item.path = None;
            item.key = None;
            item.href = Some("HTTPS://example.com/x".to_string());
        }
        assert_eq!(
            doc.validate(),
            Err(ValidationError::InvalidHref(
                "HTTPS://example.com/x".to_string()
            ))
        );
        first_item(&mut doc).href = Some("https://example.com/x".to_string());
        assert!(doc.validate().is_ok());
    }

    #[test]
    fn rejects_path_and_href_together() {
        let mut doc = sample_doc();
        first_item(&mut doc).href = Some("https://example.com".to_string());
        assert_eq!(doc.validate(), Err(ValidationError::PathAndHref));
    }

    #[test]
    fn rejects_href_with_children() {
        let mut doc = sample_doc();
        let item = first_item(&mut doc);
        item.path = None;
        item.key = None;
        item.keys = None;
        item.href = Some("https://example.com".to_string());
        item.children = Some(vec![sample_item()]);
        assert_eq!(doc.validate(), Err(ValidationError::HrefWithChildren));
    }

    #[test]
    fn rejects_empty_item() {
        let mut doc = sample_doc();
        let item = first_item(&mut doc);
        item.path = None;
        item.key = None;
        item.keys = None;
        assert_eq!(doc.validate(), Err(ValidationError::EmptyItem));
    }

    #[test]
    fn rejects_empty_title() {
        let mut doc = sample_doc();
        first_item(&mut doc).title.clear();
        assert_eq!(doc.validate(), Err(ValidationError::EmptyItemTitle));
    }

    #[test]
    fn rejects_wrong_version() {
        let mut doc = sample_doc();
        doc.version = 2;
        assert_eq!(
            doc.validate(),
            Err(ValidationError::Version {
                version: 2,
                expected: 1
            })
        );
    }

    #[test]
    fn home_is_serialized_and_validated_when_present() {
        let mut doc = sample_doc();
        doc.home = Some("@/guide/_index.md".to_string());
        doc.validate().expect("valid home");
        let json = doc.to_json_pretty().expect("serialize");
        assert!(json.contains("\"home\": \"@/guide/_index.md\""));
        assert_eq!(TocDocument::from_json_str(&json).expect("parse"), doc);

        doc.home = Some("@/guide/../secret.md".to_string());
        assert_eq!(
            doc.validate(),
            Err(ValidationError::InvalidPath(
                "@/guide/../secret.md".to_string()
            ))
        );
        doc.home = Some("@/guide/a b.md".to_string());
        assert_eq!(
            doc.validate(),
            Err(ValidationError::InvalidPath("@/guide/a b.md".to_string()))
        );
    }

    #[test]
    fn item_paths_reject_whitespace_and_double_slashes() {
        for bad in ["@/guide/a b.md", "@/guide//b.md", "@/guide/a#x.md"] {
            let mut doc = sample_doc();
            let item = first_item(&mut doc);
            item.path = Some(bad.to_string());
            item.key = None;
            assert_eq!(
                doc.validate(),
                Err(ValidationError::InvalidPath(bad.to_string())),
                "bad path: {bad}"
            );
        }
    }

    #[test]
    fn item_without_key_but_with_path_is_schema_valid() {
        let mut doc = sample_doc();
        first_item(&mut doc).key = None;
        doc.validate().expect("path-only item is allowed by schema");
    }

    #[test]
    fn keys_on_external_items_and_titles_langs_are_validated() {
        let mut doc = sample_doc();
        let item = first_item(&mut doc);
        item.path = None;
        item.key = Some("bad key.md".to_string());
        item.href = Some("https://example.com".to_string());
        assert_eq!(
            doc.validate(),
            Err(ValidationError::InvalidKey("bad key.md".to_string()))
        );

        let mut doc = sample_doc();
        let mut titles = LocalizedTitles::new();
        titles.insert("bad lang".to_string(), "标题".to_string());
        first_group(&mut doc).titles = Some(titles);
        assert_eq!(
            doc.validate(),
            Err(ValidationError::InvalidLang("bad lang".to_string()))
        );
    }

    #[test]
    fn repository_root_toc_is_strict_v1() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../toc.json");
        let text = std::fs::read_to_string(&path).expect("read repository root toc.json");
        let doc = TocDocument::from_json_str(&text).expect("parse root toc.json");
        doc.validate()
            .expect("root toc.json must pass v1 validation");
        let round_trip = doc.to_json_pretty().expect("serialize root toc.json");
        assert_eq!(
            text, round_trip,
            "root toc.json must use canonical two-space JSON serialization"
        );
    }
}
