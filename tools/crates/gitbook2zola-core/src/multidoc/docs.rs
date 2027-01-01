#![forbid(unsafe_code)]

//! `docs.json` loading and validation, ported from `loadDocs` in
//! `bin/build-multidoc-demo.ts`.
//!
//! Every field ends up in a directory name, a `toc.doc.<slug>.json` file name
//! or an `activeMatch` regular expression, so the shapes are validated instead
//! of trusted. The messages keep the reference implementation's wording so
//! existing CI logs stay comparable.

use std::path::Path;

use serde_json::Value;
use thiserror::Error;

/// One book of the aggregate site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocSpec {
    /// Top-level directory under `content/`/`static/`; also the toc file name.
    pub slug: String,
    /// Book checkout directory, relative to `--sources`.
    pub dir: String,
    /// Sidebar heading and navigation label.
    pub title: String,
    /// `owner/repo`, used for the per-page edit link.
    pub repo: String,
    /// Branch the edit link points at; `main` when absent.
    pub branch: Option<String>,
    /// Asset copy mode; `None` keeps the reference default (`all`).
    pub assets: Option<AssetMode>,
    /// Top-bar section label; absent books fall back to `nav_docs_title`.
    pub group: Option<String>,
    /// Optional one-line subtitle shown under the book title in the top-bar menu.
    pub subtitle: Option<String>,
}

/// How `.gitbook/assets/**` is copied into `static/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetMode {
    /// Copy every asset file.
    All,
    /// Copy only assets referenced by Markdown.
    Referenced,
}

impl AssetMode {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "all" => Some(AssetMode::All),
            "referenced" => Some(AssetMode::Referenced),
            _ => None,
        }
    }

    /// CLI spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AssetMode::All => "all",
            AssetMode::Referenced => "referenced",
        }
    }
}

/// Errors raised while loading the document list.
#[derive(Debug, Error)]
pub enum DocsError {
    /// The document list file could not be read.
    #[error("无法读取 {path}: {source}")]
    Read {
        /// Path of the file that failed to load.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The document list file is not valid JSON.
    #[error("{path}: 不是合法 JSON: {source}")]
    Json {
        /// Path echoed in diagnostics.
        path: String,
        /// Underlying JSON parse error.
        #[source]
        source: serde_json::Error,
    },
    /// A field of the document list failed shape validation.
    #[error("{path}: {message}")]
    Invalid {
        /// Path echoed in diagnostics.
        path: String,
        /// Explanation of the rejected field.
        message: String,
    },
}

/// Load and validate a `docs.json` file.
///
/// # Errors
///
/// Returns [`DocsError::Read`] when the file cannot be read,
/// [`DocsError::Json`] when the text is not valid JSON, and
/// [`DocsError::Invalid`] when any entry fails validation.
pub fn load_docs(path: &Path) -> Result<Vec<DocSpec>, DocsError> {
    let text = std::fs::read_to_string(path).map_err(|source| DocsError::Read {
        path: path.display().to_string(),
        source,
    })?;
    parse_docs(&text, &path.display().to_string())
}

/// Validate `docs.json` text. `label` is echoed in diagnostics, normally the
/// path the user passed.
///
/// # Errors
///
/// Returns [`DocsError::Json`] when the text is not valid JSON, and
/// [`DocsError::Invalid`] when the structure or any field fails validation.
pub fn parse_docs(text: &str, label: &str) -> Result<Vec<DocSpec>, DocsError> {
    let raw: Value = serde_json::from_str(text).map_err(|source| DocsError::Json {
        path: label.to_string(),
        source,
    })?;
    let list = docs_list(&raw);
    if list.is_empty() {
        return Err(invalid(
            label,
            "expected a non-empty array or a \"docs\" array",
        ));
    }

    let mut docs: Vec<DocSpec> = Vec::with_capacity(list.len());
    let mut seen: Vec<String> = Vec::new();
    for (index, entry) in list.iter().enumerate() {
        docs.push(parse_entry(entry, index, label, &mut seen)?);
    }
    Ok(docs)
}

fn docs_list(raw: &Value) -> &[Value] {
    match raw {
        Value::Array(items) => items.as_slice(),
        Value::Object(map) => map
            .get("docs")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice),
        _ => &[],
    }
}

fn parse_entry(
    entry: &Value,
    index: usize,
    label: &str,
    seen: &mut Vec<String>,
) -> Result<DocSpec, DocsError> {
    let object = entry
        .as_object()
        .ok_or_else(|| invalid(label, &format!("docs[{index}] must be an object")))?;
        for key in ["slug", "dir", "title", "repo"] {
            match object.get(key) {
                Some(Value::String(value)) if !value.is_empty() => {}
                _ => return Err(invalid(label, &format!("docs[{index}].{key} is required"))),
            }
        }
        let string = |key: &str| -> String {
            object
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let slug = string("slug");
        let dir = string("dir");
        let title = string("title");
        if title.chars().any(is_control) {
            return Err(invalid(
                label,
                &format!("docs[{index}].title must not contain control characters"),
            ));
        }
        let repo = string("repo");

        if seen.contains(&slug) {
            return Err(invalid(label, &format!("duplicate slug \"{slug}\"")));
        }
        seen.push(slug.clone());
        // The slug becomes a directory under content/static and a toc file
        // name; dir is joined under --sources. Reject separators and dot
        // segments.
        if !is_safe_slug(&slug) {
            return Err(invalid(
                label,
                &format!("docs[{index}].slug must be a single safe path segment"),
            ));
        }
        if !is_safe_dir(&dir) {
            return Err(invalid(
                label,
                &format!("docs[{index}].dir must stay under --sources"),
            ));
        }
        // `repo` is spliced into `https://github.com/<repo>/edit/...`; the
        // reference implementation accepts any non-empty string, but an unsafe
        // value would only produce a broken link, so keep the same leniency and
        // validate the shape loosely.
        if !is_safe_repo(&repo) {
            return Err(invalid(
                label,
                &format!("docs[{index}].repo must be an owner/repo pair"),
            ));
        }

        let branch = parse_branch(object, index, label)?;
        let assets = parse_assets(object, index, label)?;
        let group = parse_group(object, index, label)?;
        let subtitle = parse_subtitle(object, index, label)?;

    Ok(DocSpec {
        slug,
        dir,
        title,
        repo,
        branch,
        assets,
        group,
        subtitle,
    })
}

fn parse_branch(
    object: &serde_json::Map<String, Value>,
    index: usize,
    label: &str,
) -> Result<Option<String>, DocsError> {
    match object.get("branch") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => {
            if !is_safe_branch(value) {
                return Err(invalid(
                    label,
                    &format!("docs[{index}].branch must be a safe git ref"),
                ));
            }
            Ok(Some(value.clone()))
        }
        Some(_) => Err(invalid(
            label,
            &format!("docs[{index}].branch must be a safe git ref"),
        )),
    }
}

fn parse_assets(
    object: &serde_json::Map<String, Value>,
    index: usize,
    label: &str,
) -> Result<Option<AssetMode>, DocsError> {
    match object.get("assets") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => match AssetMode::parse(value) {
            Some(mode) => Ok(Some(mode)),
            None => Err(invalid(
                label,
                &format!("docs[{index}].assets must be \"all\" or \"referenced\""),
            )),
        },
        Some(_) => Err(invalid(
            label,
            &format!("docs[{index}].assets must be \"all\" or \"referenced\""),
        )),
    }
}

fn parse_group(
    object: &serde_json::Map<String, Value>,
    index: usize,
    label: &str,
) -> Result<Option<String>, DocsError> {
    match object.get("group") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => {
            let group = value.trim().to_string();
            if group.is_empty() {
                return Err(invalid(
                    label,
                    &format!("docs[{index}].group must be a non-empty string"),
                ));
            }
            // Counted by code point: CJK and emoji both count as one.
            if group.chars().count() > 40 {
                return Err(invalid(
                    label,
                    &format!("docs[{index}].group must be at most 40 characters"),
                ));
            }
            if group.chars().any(is_control) {
                return Err(invalid(
                    label,
                    &format!("docs[{index}].group must not contain control characters"),
                ));
            }
            Ok(Some(group))
        }
        Some(_) => Err(invalid(
            label,
            &format!("docs[{index}].group must be a non-empty string"),
        )),
    }
}

fn parse_subtitle(
    object: &serde_json::Map<String, Value>,
    index: usize,
    label: &str,
) -> Result<Option<String>, DocsError> {
    match object.get("subtitle") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => {
            let subtitle = value.trim().to_string();
            if subtitle.is_empty() {
                Ok(None)
            } else {
                // Counted by code point: CJK and emoji both count as one.
                if subtitle.chars().count() > 200 {
                    return Err(invalid(
                        label,
                        &format!("docs[{index}].subtitle must be at most 200 characters"),
                    ));
                }
                if subtitle.chars().any(is_control) {
                    return Err(invalid(
                        label,
                        &format!("docs[{index}].subtitle must not contain control characters"),
                    ));
                }
                Ok(Some(subtitle))
            }
        }
        Some(_) => Err(invalid(
            label,
            &format!("docs[{index}].subtitle must be a string"),
        )),
    }
}

fn invalid(label: &str, message: &str) -> DocsError {
    DocsError::Invalid {
        path: label.to_string(),
        message: message.to_string(),
    }
}

/// Unicode `\p{Cc}`: C0 and C1 control characters.
fn is_control(character: char) -> bool {
    let cp = u32::from(character);
    (0x00..=0x1f).contains(&cp) || (0x7f..=0x9f).contains(&cp)
}

fn is_segment_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
}

fn is_segment(part: &str) -> bool {
    let mut chars = part.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphanumeric())
        && chars.all(is_segment_char)
}

/// `^[A-Za-z0-9][A-Za-z0-9_-]*$`: a single path segment, no separators.
#[must_use]
pub fn is_safe_slug(value: &str) -> bool {
    let mut chars = value.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphanumeric())
        && chars.all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

/// Segmented path with no `.`/`..`/empty segment.
#[must_use]
pub fn is_safe_dir(value: &str) -> bool {
    !value.is_empty()
        && value
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != ".." && is_segment(part))
}

/// Safe git ref: letters/digits/`. _ / -`, no empty, `.` or `..` segment.
#[must_use]
pub fn is_safe_branch(value: &str) -> bool {
    let mut chars = value.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphanumeric())
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '/' | '-')
        })
        && !value
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
}

/// `owner/repo`, both segments non-empty and free of URL separators.
#[must_use]
pub fn is_safe_repo(value: &str) -> bool {
    let Some((owner, name)) = value.split_once('/') else {
        return false;
    };
    let mut owner_chars = owner.chars();
    let owner_ok = matches!(owner_chars.next(), Some(first) if first.is_ascii_alphanumeric())
        && owner_chars.all(is_segment_char);
    let name_ok = !name.is_empty() && name.chars().all(is_segment_char);
    owner_ok && name_ok && !value.contains("..")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(slug: &str, dir: &str) -> String {
        format!(r#"{{"slug":"{slug}","dir":"{dir}","title":"书名","repo":"owner/repo"}}"#)
    }

    #[test]
    fn accepts_a_top_level_array() {
        let docs = parse_docs(&format!("[{}]", doc("book", "book")), "docs.json").expect("docs");
        assert_eq!(docs.len(), 1);
        assert_eq!(docs.first().map(|doc| doc.slug.as_str()), Some("book"));
        assert_eq!(docs.first().and_then(|doc| doc.branch.clone()), None);
        assert_eq!(docs.first().and_then(|doc| doc.assets), None);
    }

    #[test]
    fn accepts_a_docs_object() {
        let docs =
            parse_docs(&format!(r#"{{"docs":[{}]}}"#, doc("book", "book")), "d").expect("docs");
        assert_eq!(docs.len(), 1);
    }

    #[test]
    fn rejects_empty_and_missing_lists() {
        assert!(parse_docs("[]", "docs.json").is_err());
        assert!(parse_docs("{}", "docs.json").is_err());
        assert!(parse_docs(r#"{"docs":[]}"#, "docs.json").is_err());
    }

    #[test]
    fn rejects_missing_required_fields() {
        let error = parse_docs(r#"[{"slug":"a","dir":"a","title":"t"}]"#, "docs.json")
            .expect_err("missing repo");
        assert_eq!(error.to_string(), "docs.json: docs[0].repo is required");
    }

    #[test]
    fn rejects_duplicate_and_unsafe_slugs() {
        let duplicate = parse_docs(
            &format!("[{},{}]", doc("a", "a"), doc("a", "b")),
            "docs.json",
        )
        .expect_err("duplicate");
        assert!(duplicate.to_string().contains("duplicate slug \"a\""));
        for slug in ["a/b", "../a", ".a", "-a", "a b", ""] {
            let text = format!(r#"[{{"slug":"{slug}","dir":"a","title":"t","repo":"o/r"}}]"#);
            assert!(parse_docs(&text, "docs.json").is_err(), "slug {slug}");
        }
    }

    #[test]
    fn rejects_dirs_that_escape_sources() {
        for dir in ["..", "./a", "a/../b", "/abs", "a//b", "a b"] {
            let text = format!(r#"[{{"slug":"a","dir":"{dir}","title":"t","repo":"o/r"}}]"#);
            assert!(parse_docs(&text, "docs.json").is_err(), "dir {dir}");
        }
        let ok = r#"[{"slug":"a","dir":"a/b.c","title":"t","repo":"o/r"}]"#.to_string();
        assert!(parse_docs(&ok, "docs.json").is_ok());
    }

    #[test]
    fn validates_branch_assets_and_group() {
        let branch = r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","branch":"release/1.0"}]"#;
        assert_eq!(
            parse_docs(branch, "d").expect("branch").remove(0).branch,
            Some("release/1.0".to_string())
        );
        let bad_branch = r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","branch":"a//b"}]"#;
        assert!(parse_docs(bad_branch, "d").is_err());

        let assets = r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","assets":"referenced"}]"#;
        assert_eq!(
            parse_docs(assets, "d").expect("assets").remove(0).assets,
            Some(AssetMode::Referenced)
        );
        let bad_assets = r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","assets":"none"}]"#;
        assert!(parse_docs(bad_assets, "d").is_err());

        let group = r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","group":" 官方文档 "}]"#;
        assert_eq!(
            parse_docs(group, "d").expect("group").remove(0).group,
            Some("官方文档".to_string())
        );
        let blank = r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","group":"  "}]"#;
        assert!(parse_docs(blank, "d").is_err());
    }

    #[test]
    fn counts_group_length_by_code_point() {
        let emoji = "🎉".repeat(40);
        let text =
            format!(r#"[{{"slug":"a","dir":"a","title":"t","repo":"o/r","group":"{emoji}"}}]"#);
        assert!(parse_docs(&text, "d").is_ok());
        let long = "🎉".repeat(41);
        let text =
            format!(r#"[{{"slug":"a","dir":"a","title":"t","repo":"o/r","group":"{long}"}}]"#);
        assert!(parse_docs(&text, "d").is_err());
    }

    #[test]
    fn rejects_control_characters_in_group() {
        let text = "[{\"slug\":\"a\",\"dir\":\"a\",\"title\":\"t\",\"repo\":\"o/r\",\"group\":\"a\\u0007b\"}]";
        assert!(parse_docs(text, "d").is_err());
    }

    #[test]
    fn accepts_and_trims_subtitle() {
        let text =
            r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","subtitle":"  FreeBSD 手册 "}]"#;
        assert_eq!(
            parse_docs(text, "d").expect("subtitle").remove(0).subtitle,
            Some("FreeBSD 手册".to_string())
        );
        for text in [
            r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r"}]"#,
            r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","subtitle":"  "}]"#,
            r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","subtitle":null}]"#,
        ] {
            assert_eq!(
                parse_docs(text, "d").expect("subtitle").remove(0).subtitle,
                None
            );
        }
        let numeric = r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","subtitle":1}]"#;
        let error = parse_docs(numeric, "d").expect_err("numeric");
        assert_eq!(error.to_string(), "d: docs[0].subtitle must be a string");
    }

    #[test]
    fn counts_subtitle_length_by_code_point() {
        let emoji = "🎉".repeat(200);
        let text =
            format!(r#"[{{"slug":"a","dir":"a","title":"t","repo":"o/r","subtitle":"{emoji}"}}]"#);
        assert!(parse_docs(&text, "d").is_ok());
        let long = "🎉".repeat(201);
        let text =
            format!(r#"[{{"slug":"a","dir":"a","title":"t","repo":"o/r","subtitle":"{long}"}}]"#);
        let error = parse_docs(&text, "d").expect_err("long");
        assert_eq!(
            error.to_string(),
            "d: docs[0].subtitle must be at most 200 characters"
        );
    }

    #[test]
    fn rejects_control_characters_in_subtitle() {
        let text = r#"[{"slug":"a","dir":"a","title":"t","repo":"o/r","subtitle":"a\u0007b"}]"#;
        let error = parse_docs(text, "d").expect_err("control");
        assert_eq!(
            error.to_string(),
            "d: docs[0].subtitle must not contain control characters"
        );
    }

    #[test]
    fn rejects_unpaired_repo() {
        let text = r#"[{"slug":"a","dir":"a","title":"t","repo":"owner"}]"#;
        assert!(parse_docs(text, "d").is_err());
        let text = r#"[{"slug":"a","dir":"a","title":"t","repo":"owner/re po"}]"#;
        assert!(parse_docs(text, "d").is_err());
    }
}
