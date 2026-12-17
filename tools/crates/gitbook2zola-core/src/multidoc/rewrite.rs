#![forbid(unsafe_code)]

//! Per-book rewriting that turns a converted book into one directory of the
//! aggregate site.
//!
//! Four passes, each mirroring `bin/build-multidoc-demo.ts`:
//!
//! 1. [`prefix_markdown_links`] — every `@/` link that does not already point
//!    at a book gets the current slug;
//! 2. [`prefix_nav_keys`] — the front-matter `nav_key` is prefixed in lockstep,
//!    otherwise the theme's strict comparison would break the active highlight;
//! 3. [`add_edit_links`] — each page gets an absolute edit URL pointing at its
//!    own repository, because a multi-book site has only one
//!    `edit_link_pattern`;
//! 4. [`prefix_toc`] — sidebar `path`/`key`/`keys` values are prefixed.
//!
//! The reference implementation uses a negative lookahead
//! (`@/(?!(?:a|b)/)`); the `regex` crate has no lookaround, so the same
//! predicate is applied by scanning the original text by hand.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use regex::Regex;

use crate::content_fixes::{decode_component, walk_markdown_files, FixError};
use crate::font_preload::JS_WS_CLASS;
use crate::json::{escape_json_string, Json};

/// Rewrite internal `@/…` links so the whole book lands under its own slug.
///
/// Only Markdown files are touched. A link that already starts with this
/// book's own slug is left alone so a second run does not double-prefix;
/// links that happen to start with another book's slug are still prefixed,
/// because a book may legitimately contain a root directory with that name
/// (for example a `handbook/` folder under a book whose slug is not
/// `handbook`). The pipeline converts each book fresh, so an unprefixed link
/// can never be a real cross-book reference.
pub fn prefix_markdown_links(
    root: &Path,
    slug: &str,
    all_slugs: &[String],
) -> Result<usize, FixError> {
    let mut fixed = 0usize;
    for file in walk_markdown_files(root)? {
        let text = fs::read_to_string(&file).map_err(|source| FixError::Read {
            path: file.display().to_string(),
            source,
        })?;
        let next = prefix_links_in_text(&text, slug, all_slugs);
        if next != text {
            fixed += 1;
            fs::write(&file, next.as_bytes()).map_err(|source| FixError::Write {
                path: file.display().to_string(),
                source,
            })?;
        }
    }
    Ok(fixed)
}

/// Pure core of [`prefix_markdown_links`], for tests.
///
/// Every `@/` in the original text is considered once and the replacement
/// text itself is never rescanned. `_all_slugs` is retained for parity with
/// the reference call shape; only the current `slug` decides whether a link
/// was already prefixed.
pub fn prefix_links_in_text(text: &str, slug: &str, _all_slugs: &[String]) -> String {
    if !text.contains("@/") {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 16);
    let mut index = 0usize;
    let mut copied = 0usize;
    let mut replaced = false;
    let own_prefix = format!("{slug}/");
    while index + 1 < bytes.len() {
        if bytes[index] == b'@' && bytes[index + 1] == b'/' {
            let rest = &text[index + 2..];
            let already = rest.starts_with(&own_prefix);
            if !already {
                out.push_str(&text[copied..index]);
                out.push_str("@/");
                out.push_str(slug);
                out.push('/');
                copied = index + 2;
                replaced = true;
            }
            index += 2;
            continue;
        }
        index += 1;
    }
    if !replaced {
        return text.to_string();
    }
    out.push_str(&text[copied..]);
    out
}

fn nav_key_regex() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(
            r#"(?m)^([{ws}]*nav_key[{ws}]*=[{ws}]*")([^"]*)(")"#,
            ws = JS_WS_CLASS
        ))
        .expect("nav_key regex")
    })
}

/// Prefix the front-matter `nav_key` of every page.
///
/// The theme compares `nav_key` with the toc key strictly, so both sides must be
/// prefixed or the active highlight stops working across books. Only this
/// book's own slug marks a key as already prefixed; a key starting with another
/// book's slug can be a real directory inside this book (slug collisions).
pub fn prefix_nav_keys(root: &Path, slug: &str, _all_slugs: &[String]) -> Result<usize, FixError> {
    let mut fixed = 0usize;
    let own_prefix = format!("{slug}/");
    for file in walk_markdown_files(root)? {
        let text = fs::read_to_string(&file).map_err(|source| FixError::Read {
            path: file.display().to_string(),
            source,
        })?;
        let mut replaced = 0usize;
        let next = nav_key_regex()
            .replace_all(&text, |captures: &regex::Captures<'_>| {
                let key = captures.get(2).map_or("", |m| m.as_str());
                let whole = captures.get(0).map_or("", |m| m.as_str()).to_string();
                if key.is_empty() || key.starts_with(&own_prefix) {
                    return whole;
                }
                replaced += 1;
                format!(
                    "{}{slug}/{key}{}",
                    captures.get(1).map_or("", |m| m.as_str()),
                    captures.get(3).map_or("", |m| m.as_str())
                )
            })
            .into_owned();
        fixed += replaced;
        if next != text {
            fs::write(&file, next.as_bytes()).map_err(|source| FixError::Write {
                path: file.display().to_string(),
                source,
            })?;
        }
    }
    Ok(fixed)
}

fn front_matter_regex() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)^\+\+\+\r?\n(.*?)\r?\n\+\+\+\r?\n").expect("front matter"))
}

fn edit_link_regex() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*edit_link\s*=").expect("edit_link"))
}

fn edit_path_regex() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?m)^\s*edit_path\s*=\s*"([^"]*)""#).expect("edit_path"))
}

fn extra_table_regex() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\[extra\]\r?\n").expect("extra table"))
}

/// Write a per-page `edit_link` pointing at the page's own repository.
pub fn add_edit_links(root: &Path, repo: &str, branch: &str) -> Result<usize, FixError> {
    let base = format!("https://github.com/{repo}/edit/{branch}/");
    let mut fixed = 0usize;
    for file in walk_markdown_files(root)? {
        let text = fs::read_to_string(&file).map_err(|source| FixError::Read {
            path: file.display().to_string(),
            source,
        })?;
        let Some(front) = front_matter_regex().captures(&text) else {
            continue;
        };
        let front_body = front.get(1).map_or("", |m| m.as_str());
        if edit_link_regex().is_match(front_body) {
            continue;
        }
        let Some(edit_path) = edit_path_regex().captures(front_body) else {
            continue;
        };
        let path = edit_path.get(1).map_or("", |m| m.as_str());
        if path.is_empty() {
            continue;
        }
        let url = escape_json_string(&format!("{base}{path}"));
        let replaced =
            extra_table_regex().replace(&text, format!("[extra]\nedit_link = {url}\n").as_str());
        if replaced != text {
            fixed += 1;
            fs::write(&file, replaced.as_bytes()).map_err(|source| FixError::Write {
                path: file.display().to_string(),
                source,
            })?;
        }
    }
    Ok(fixed)
}

/// Prefix `path`/`key`/`keys` of a TOC document (and its children) in place.
///
/// Like [`prefix_nav_keys`], only the current `slug` marks an entry as
/// already prefixed, so entries inside a root directory whose name collides
/// with another book's slug (e.g. `handbook/`) still receive this book's
/// prefix.
pub fn prefix_toc(node: &mut Json, slug: &str, _all_slugs: &[String]) {
    let own_prefix = format!("{slug}/");
    let already = |value: &str| value.starts_with(&own_prefix);
    let Json::Object(entries) = node else {
        return;
    };
    for (key, value) in entries.iter_mut() {
        match key.as_str() {
            "path" => {
                if let Json::String(path) = value {
                    if let Some(rest) = path.strip_prefix("@/") {
                        if !rest.is_empty() && !already(rest) {
                            *path = format!("@/{slug}/{rest}");
                        }
                    }
                }
            }
            "key" => {
                if let Json::String(key_value) = value {
                    if !key_value.is_empty() && !already(key_value) {
                        *key_value = format!("{slug}/{key_value}");
                    }
                }
            }
            "keys" => {
                if let Json::Array(items) = value {
                    for item in items.iter_mut() {
                        if let Json::String(item) = item {
                            if !already(item) {
                                *item = format!("{slug}/{item}");
                            }
                        }
                    }
                }
            }
            "groups" | "children" | "items" => {
                if let Json::Array(items) = value {
                    for item in items.iter_mut() {
                        prefix_toc(item, slug, _all_slugs);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Outcome of a case-insensitive link audit of a book checkout.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaseAudit {
    /// Links whose target differs from the on-disk letter case.
    pub fixes: usize,
    /// Lower-cased paths that exist in more than one case; left untouched.
    pub conflicts: Vec<String>,
}

fn link_target_case_regex() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(r"\]\(([^){ws}]+)\)", ws = JS_WS_CLASS)).expect("case link regex")
    })
}

fn external_prefix_regex() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(?:[a-z][a-z0-9+.-]*:|//|#|@/)").expect("external prefix regex")
    })
}

/// Audit links whose case does not match the file names on disk.
///
/// GitBook exports occasionally link `11-Why_UNIX.md` while the file is
/// `11-Why_Unix.md`. Windows resolves that; Linux does not. The reference
/// implementation rewrites the *book checkout in place*; this port only reports,
/// because the multi-book pipeline must not mutate the caller's repositories —
/// the converter already resolves link targets case-insensitively when it emits
/// the pages, which produces the same output without the side effect.
pub fn normalize_source_case(source_dir: &Path) -> Result<CaseAudit, FixError> {
    let mut files: Vec<String> = Vec::new();
    for path in walk_all_files(source_dir)? {
        let relative = path
            .strip_prefix(source_dir)
            .unwrap_or(&path)
            .display()
            .to_string()
            .replace('\\', "/");
        files.push(relative);
    }
    let (by_lower, conflicts) = case_index(&files);

    let mut audit = CaseAudit::default();
    for file in files.iter().filter(|name| name.ends_with(".md")) {
        let absolute = source_dir.join(file);
        let text = fs::read_to_string(&absolute).map_err(|source| FixError::Read {
            path: absolute.display().to_string(),
            source,
        })?;
        let dir = match file.rsplit_once('/') {
            Some((parent, _)) => parent,
            None => ".",
        };
        for captures in link_target_case_regex().captures_iter(&text) {
            let raw = captures.get(1).map_or("", |m| m.as_str());
            if external_prefix_regex().is_match(raw) {
                continue;
            }
            let without_fragment = raw.split('#').next().unwrap_or("");
            let clean = without_fragment.split('?').next().unwrap_or("");
            if clean.is_empty() {
                continue;
            }
            let decoded = decode_component(clean);
            let resolved = normalize_posix(dir, &decoded);
            let key = resolved.to_lowercase();
            if conflicts.contains(&key) {
                continue;
            }
            match by_lower.get(&key) {
                Some(actual) if actual != &resolved => audit.fixes += 1,
                _ => {}
            }
        }
    }
    audit.conflicts = conflicts;
    Ok(audit)
}

/// Lower-cased path → on-disk spelling, plus the keys that exist in more than
/// one case. A conflict is never "fixed": guessing which file a link meant would
/// silently publish the wrong page.
pub fn case_index(files: &[String]) -> (BTreeMap<String, String>, Vec<String>) {
    let mut by_lower: BTreeMap<String, String> = BTreeMap::new();
    let mut conflicts: Vec<String> = Vec::new();
    for file in files {
        let key = file.to_lowercase();
        match by_lower.get(&key) {
            Some(existing) if existing != file => {
                if !conflicts.contains(&key) {
                    conflicts.push(key);
                }
            }
            Some(_) => {}
            None => {
                by_lower.insert(key, file.clone());
            }
        }
    }
    (by_lower, conflicts)
}

/// `path.posix.normalize(path.posix.join(dir, value))`.
fn normalize_posix(dir: &str, value: &str) -> String {
    let joined = if dir.is_empty() || dir == "." {
        value.to_string()
    } else if value.starts_with('/') {
        // `posix.join` keeps the left side; only `..` may climb.
        format!("{dir}/{value}")
    } else {
        format!("{dir}/{value}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if !parts.is_empty() {
                    parts.pop();
                }
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

/// Every regular file under `root`, symlinks skipped.
fn walk_all_files(root: &Path) -> Result<Vec<std::path::PathBuf>, FixError> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|source| FixError::ReadDirectory {
            path: dir.display().to_string(),
            source,
        })?;
        let mut paths: Vec<std::path::PathBuf> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| FixError::ReadDirectory {
                path: dir.display().to_string(),
                source,
            })?;
            paths.push(entry.path());
        }
        paths.sort();
        for path in paths {
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                // `.git` holds thousands of unrelated files and never contains
                // book pages; skipping it keeps the audit cheap.
                if path.file_name().and_then(|name| name.to_str()) == Some(".git") {
                    continue;
                }
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_links_once_and_respects_existing_slugs() {
        let slugs = vec!["a".to_string(), "b".to_string()];
        assert_eq!(
            prefix_links_in_text("[x](@/guide/x.md) [y](@/a/y.md)", "a", &slugs),
            "[x](@/a/guide/x.md) [y](@/a/y.md)"
        );
    }

    #[test]
    fn prefixes_links_under_a_directory_named_like_another_slug() {
        let slugs = vec!["handbook".to_string(), "dragonflybsd".to_string()];
        assert_eq!(
            prefix_links_in_text("[x](@/handbook/Installation.md)", "dragonflybsd", &slugs),
            "[x](@/dragonflybsd/handbook/Installation.md)"
        );
        assert_eq!(
            prefix_links_in_text(
                "[x](@/dragonflybsd/handbook/Installation.md)",
                "dragonflybsd",
                &slugs
            ),
            "[x](@/dragonflybsd/handbook/Installation.md)"
        );
    }

    #[test]
    fn prefixes_every_occurrence_in_the_original_text() {
        let slugs = vec!["a".to_string()];
        // The second `@/` sits right after the first one and is matched too,
        // exactly like the global regular expression in the reference version.
        assert_eq!(prefix_links_in_text("@/@/x", "a", &slugs), "@/a/@/a/x");
    }

    #[test]
    fn leaves_text_without_links_untouched() {
        let slugs = vec!["a".to_string()];
        assert_eq!(prefix_links_in_text("普通文本", "a", &slugs), "普通文本");
    }

    #[test]
    fn prefixes_nav_keys_and_skips_already_prefixed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("a.md");
        fs::write(
            &file,
            "+++\ntitle = \"x\"\n[extra]\nnav_key = \"guide/x\"\n+++\n",
        )
        .expect("w");
        let other = dir.path().join("b.md");
        fs::write(
            &other,
            "+++\ntitle = \"y\"\n[extra]\nnav_key = \"book/y\"\n+++\n",
        )
        .expect("w");
        let slugs = vec!["book".to_string()];
        assert_eq!(
            prefix_nav_keys(dir.path(), "book", &slugs).expect("prefix"),
            1
        );
        let text = fs::read_to_string(&file).expect("read");
        assert!(text.contains("nav_key = \"book/guide/x\""));
        let text = fs::read_to_string(&other).expect("read");
        assert!(text.contains("nav_key = \"book/y\""));

        let collision_dir = tempfile::tempdir().expect("tempdir");
        let file = collision_dir.path().join("c.md");
        fs::write(
            &file,
            "+++\ntitle = \"z\"\n[extra]\nnav_key = \"handbook/Booting\"\n+++\n",
        )
        .expect("w");
        let slugs = vec!["handbook".to_string(), "dragonflybsd".to_string()];
        assert_eq!(
            prefix_nav_keys(collision_dir.path(), "dragonflybsd", &slugs).expect("prefix"),
            1
        );
        let text = fs::read_to_string(&file).expect("read");
        assert!(text.contains("nav_key = \"dragonflybsd/handbook/Booting\""));
    }

    #[test]
    fn adds_edit_links_after_the_extra_header() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("a.md");
        fs::write(
            &file,
            "+++\ntitle = \"x\"\n[extra]\nnav_key = \"a\"\nedit_path = \"dir/a.md\"\n[extra]\nprev = { }\n+++\nbody\n",
        )
        .expect("w");
        assert_eq!(
            add_edit_links(dir.path(), "owner/repo", "main").expect("edit"),
            1
        );
        let text = fs::read_to_string(&file).expect("read");
        assert!(text.starts_with(
            "+++\ntitle = \"x\"\n[extra]\nedit_link = \"https://github.com/owner/repo/edit/main/dir/a.md\"\n"
        ));
        // The second `[extra]` marker is untouched.
        assert!(text.contains("edit_path = \"dir/a.md\"\n[extra]\nprev = { }\n+++\n"));
    }

    #[test]
    fn keeps_existing_edit_links() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("a.md");
        fs::write(
            &file,
            "+++\n[extra]\nedit_link = \"https://x/\"\nedit_path = \"a.md\"\n+++\n",
        )
        .expect("w");
        assert_eq!(add_edit_links(dir.path(), "o/r", "main").expect("edit"), 0);
    }

    #[test]
    fn skips_pages_without_edit_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("a.md");
        fs::write(&file, "+++\n[extra]\nnav_key = \"a\"\n+++\n").expect("w");
        assert_eq!(add_edit_links(dir.path(), "o/r", "main").expect("edit"), 0);
    }

    #[test]
    fn prefixes_toc_nodes_recursively() {
        let mut node = Json::object(vec![
            (
                "items",
                Json::Array(vec![
                    Json::object(vec![
                        ("path", Json::string("@/guide/x.md")),
                        ("key", Json::string("guide/x")),
                        (
                            "keys",
                            Json::Array(vec![Json::string("guide/x"), Json::string("book/y")]),
                        ),
                    ]),
                    Json::object(vec![("key", Json::string("other"))]),
                ]),
            ),
            ("title", Json::string("组")),
        ]);
        let slugs = vec!["book".to_string()];
        prefix_toc(&mut node, "book", &slugs);
        let text = node.to_compact();
        assert!(text.contains("\"path\":\"@/book/guide/x.md\""));
        assert!(text.contains("\"key\":\"book/guide/x\""));
        assert!(text.contains("\"keys\":[\"book/guide/x\",\"book/y\"]"));
        assert!(text.contains("\"key\":\"book/other\""));
        assert!(text.contains("\"title\":\"组\""));

        let mut collision = Json::object(vec![
            ("path", Json::string("@/handbook/Booting.md")),
            ("key", Json::string("handbook/Booting")),
        ]);
        let slugs = vec!["handbook".to_string(), "dragonflybsd".to_string()];
        prefix_toc(&mut collision, "dragonflybsd", &slugs);
        let text = collision.to_compact();
        assert!(text.contains("\"path\":\"@/dragonflybsd/handbook/Booting.md\""));
        assert!(text.contains("\"key\":\"dragonflybsd/handbook/Booting\""));
    }

    #[test]
    fn audits_case_mismatched_links() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("Why_Unix.md"), "# t\n").expect("w");
        fs::write(
            dir.path().join("a.md"),
            "[x](Why_UNIX.md) [y](https://x/Why_UNIX.md)\n",
        )
        .expect("w");
        let audit = normalize_source_case(dir.path()).expect("audit");
        assert_eq!(audit.fixes, 1);
        assert!(audit.conflicts.is_empty());
    }

    #[test]
    fn reports_case_conflicts() {
        // A conflict needs two files whose names differ only in case, which not
        // every file system allows; the pure index is tested directly and the
        // directory walk is exercised by the audit test above.
        let files = vec![
            "Case.md".to_string(),
            "a.md".to_string(),
            "case.md".to_string(),
        ];
        let (by_lower, conflicts) = case_index(&files);
        assert_eq!(conflicts, vec!["case.md".to_string()]);
        assert_eq!(by_lower["case.md"], "Case.md");
    }

    #[test]
    fn conflicting_links_are_left_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        // On a case-insensitive file system the second write replaces the first,
        // so build the audit input from a synthetic listing instead.
        let files = vec![
            "Case.md".to_string(),
            "case.md".to_string(),
            "a.md".to_string(),
        ];
        let (_, conflicts) = case_index(&files);
        assert!(conflicts.contains(&"case.md".to_string()));
        fs::write(dir.path().join("a.md"), "[x](CASE.md)\n").expect("w");
        fs::write(dir.path().join("Case.md"), "# t\n").expect("w");
        let audit = normalize_source_case(dir.path()).expect("audit");
        // No conflict on this file system, so the single spelling is reported.
        assert_eq!(audit.fixes, 1);
        assert!(audit.conflicts.is_empty());
    }

    #[test]
    fn normalizes_posix_paths() {
        assert_eq!(normalize_posix("a/b", "../c.md"), "a/c.md");
        assert_eq!(normalize_posix(".", "x.md"), "x.md");
        assert_eq!(normalize_posix("", "./x.md"), "x.md");
        assert_eq!(normalize_posix("a", "/x.md"), "a/x.md");
    }
}
