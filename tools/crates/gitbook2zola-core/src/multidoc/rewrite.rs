#![forbid(unsafe_code)]

//! Per-book rewriting that turns a converted book into one directory of the
//! aggregate site.
//!
//! Four passes, each mirroring `bin/build-multidoc-demo.ts`:
//!
//! 1. [`prefix_markdown_links`] — every `@/` link in the body and in the
//!    front-matter `prev`/`next` paths gets the current slug;
//! 2. [`prefix_nav_keys`] — the front-matter `nav_key` is prefixed in lockstep,
//!    otherwise the theme's strict comparison would break the active highlight;
//! 3. [`add_edit_links`] — each page gets an absolute edit URL pointing at its
//!    own repository, because a multi-book site has only one
//!    `edit_link_pattern`;
//! 4. [`prefix_toc`] — sidebar `path`/`link`/`key`/`keys` values are prefixed.
//!
//! The reference implementation used a negative lookahead to avoid
//! double-prefixing; this port prefixes every generated target exactly once,
//! because a book's own directory can legitimately share the book slug.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

use crate::assets::encode_path;
use crate::content_fixes::{
    FixError, decode_component, is_protected, protected_ranges, walk_markdown_files,
};
use crate::font_preload::JS_WS_CLASS;
use crate::json::{Json, escape_json_string};

/// Rewrite internal `@/…` links so the whole book lands under its own slug.
///
/// Each book is converted fresh, so every `@/` target in the body is
/// unprefixed and gets exactly one prefix; a directory that happens to share
/// the book's slug (`handbook/x.md` inside a `handbook` book) is a genuine
/// directory and needs it too. Fenced blocks and inline code are skipped. The
/// front matter is left alone except for `prev`/`next` `path = "@/…"` values,
/// which the theme resolves with `get_url` and therefore need the slug as
/// well.
///
/// # Errors
///
/// Returns [`FixError::Read`] or [`FixError::Write`] when a Markdown file under
/// `root` cannot be read or rewritten.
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
            fixed = fixed.saturating_add(1);
            fs::write(&file, next.as_bytes()).map_err(|source| FixError::Write {
                path: file.display().to_string(),
                source,
            })?;
        }
    }
    Ok(fixed)
}

/// Pure core of [`prefix_markdown_links`], for tests.
#[must_use]
pub fn prefix_links_in_text(text: &str, slug: &str, _all_slugs: &[String]) -> String {
    if !text.contains("@/") {
        return text.to_string();
    }
    let front_matter_end = front_matter_range(text).map(|(_, end)| end);
    let ranges = protected_ranges(text);
    let bytes = text.as_bytes();

    let mut out = String::with_capacity(text.len().saturating_add(16));
    let body_start = match front_matter_end {
        // Front matter: only `path = "@/"` values are rewritten.
        Some(end) => {
            let Some(front) = text.get(..end) else {
                return text.to_string();
            };
            out.push_str(&prefix_front_matter_paths(front, slug));
            out.push_str("\n+++\n");
            end.saturating_add(5)
        }
        None => 0,
    };

    let mut index = body_start;
    let mut copied = body_start;
    while index.saturating_add(1) < bytes.len() {
        let marker = bytes.get(index) == Some(&b'@')
            && bytes.get(index.saturating_add(1)) == Some(&b'/')
            && !is_protected(&ranges, index, index.saturating_add(2));
        if marker {
            if let Some(chunk) = text.get(copied..index) {
                out.push_str(chunk);
            } else {
                return text.to_string();
            }
            out.push_str("@/");
            out.push_str(slug);
            out.push('/');
            copied = index.saturating_add(2);
            index = index.saturating_add(2);
            continue;
        }
        index = index.saturating_add(1);
    }
    if let Some(rest) = text.get(copied..) {
        out.push_str(rest);
    }
    out
}

/// Compile one of the module's fixed regex literals.
///
/// The patterns are literals covered by the unit tests; a failure here would
/// mean a programming error in the pattern text.
#[expect(
    clippy::expect_used,
    reason = "正则表达式是模块内静态字面量且由测试覆盖，编译失败只可能是源码写错"
)]
fn static_regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("静态正则表达式必须合法")
}

/// Prefix `path = "@/"` values inside the front-matter block (delimiters
/// included). The emitted tables are single-line
/// (`prev = { title = "…", path = "@/…" }`), so a regex over the block is
/// enough; unrelated `@/` text in other fields stays untouched.
fn prefix_front_matter_paths(front_block: &str, slug: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let regex = RE.get_or_init(|| static_regex(r#"path = "@/([^"]*)""#));
    regex
        .replace_all(front_block, |captures: &regex::Captures<'_>| {
            format!("path = \"@/{slug}/{}\"", &captures[1])
        })
        .into_owned()
}

/// Byte range of the leading TOML front matter block, delimiters excluded.
fn front_matter_range(text: &str) -> Option<(usize, usize)> {
    let rest = text.strip_prefix("+++\n")?;
    let offset = rest.find("\n+++\n")?;
    let end = 4usize.checked_add(offset)?;
    Some((4, end))
}

fn nav_key_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        static_regex(&format!(
            r#"(?m)^([{JS_WS_CLASS}]*nav_key[{JS_WS_CLASS}]*=[{JS_WS_CLASS}]*")([^"]*)(")"#
        ))
    })
}

/// Prefix the front-matter `nav_key` of every page.
///
/// The theme compares `nav_key` with the toc key strictly, so both sides must be
/// prefixed or the active highlight stops working across books. Only the
/// front-matter block is scanned, and every non-empty key is prefixed once.
///
/// # Errors
///
/// Returns [`FixError::Read`] or [`FixError::Write`] when a Markdown file under
/// `root` cannot be read or rewritten.
pub fn prefix_nav_keys(root: &Path, slug: &str, _all_slugs: &[String]) -> Result<usize, FixError> {
    let mut fixed = 0usize;
    for file in walk_markdown_files(root)? {
        let text = fs::read_to_string(&file).map_err(|source| FixError::Read {
            path: file.display().to_string(),
            source,
        })?;
        let Some(front) = front_matter_regex().captures(&text) else {
            continue;
        };
        let Some(inner) = front.get(1) else {
            continue;
        };
        let mut replaced = 0usize;
        let next_inner = nav_key_regex()
            .replace_all(inner.as_str(), |captures: &regex::Captures<'_>| {
                let key = captures.get(2).map_or("", |m| m.as_str());
                if key.is_empty() {
                    return captures.get(0).map_or("", |m| m.as_str()).to_string();
                }
                replaced = replaced.saturating_add(1);
                format!(
                    "{}{slug}/{key}{}",
                    captures.get(1).map_or("", |m| m.as_str()),
                    captures.get(3).map_or("", |m| m.as_str())
                )
            })
            .into_owned();
        if replaced == 0 {
            continue;
        }
        let (Some(prefix), Some(suffix)) = (
            text.get(..inner.start()),
            text.get(inner.end()..),
        ) else {
            return Err(FixError::Read {
                path: file.display().to_string(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "front matter range is not on Char boundaries",
                ),
            });
        };
        fixed = fixed.saturating_add(replaced);
        let next = format!("{prefix}{next_inner}{suffix}");
        fs::write(&file, next.as_bytes()).map_err(|source| FixError::Write {
            path: file.display().to_string(),
            source,
        })?;
    }
    Ok(fixed)
}

fn front_matter_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| static_regex(r"(?s)^\+\+\+\r?\n(.*?)\r?\n\+\+\+\r?\n"))
}

fn edit_link_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| static_regex(r"(?m)^\s*edit_link\s*="))
}

fn edit_path_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| static_regex(r#"(?m)^\s*edit_path\s*=\s*"([^"]*)""#))
}

fn extra_table_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| static_regex(r"(?m)^\[extra\]\r?\n"))
}

/// Write a per-page `edit_link` pointing at the page's own repository.
///
/// # Errors
///
/// Returns [`FixError::Read`] or [`FixError::Write`] when a Markdown file under
/// `root` cannot be read or rewritten.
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
        // Percent-encode the path so spaces, plus signs and CJK filenames
        // produce a valid GitHub edit URL; split on `/` first so separators
        // stay literal.
        let url_path = encode_path(path);
        let url = escape_json_string(&format!("{base}{url_path}"));
        let replaced =
            extra_table_regex().replace(&text, format!("[extra]\nedit_link = {url}\n").as_str());
        if replaced != text {
            fixed = fixed.saturating_add(1);
            fs::write(&file, replaced.as_bytes()).map_err(|source| FixError::Write {
                path: file.display().to_string(),
                source,
            })?;
        }
    }
    Ok(fixed)
}

#[expect(
    clippy::only_used_in_recursion,
    reason = "all_slugs 仅在递归 descending 时使用，根调用仍须传入供子节点复用"
)]
/// Prefix `path`/`link`/`key`/`keys` of a TOC document (and its children) in
/// place. Every book is converted fresh, so each non-empty target receives the
/// current book's slug exactly once; a directory whose name happens to match a
/// slug is a real directory and is prefixed too.
pub fn prefix_toc(node: &mut Json, slug: &str, all_slugs: &[String]) {
    let Json::Object(entries) = node else {
        return;
    };
    for (key, value) in entries.iter_mut() {
        match key.as_str() {
            "path" | "link" => {
                if let Json::String(path) = value
                    && let Some(rest) = path.strip_prefix("@/")
                    && !rest.is_empty()
                {
                    *path = format!("@/{slug}/{rest}");
                }
            }
            "key" => {
                if let Json::String(key_value) = value
                    && !key_value.is_empty()
                {
                    *key_value = format!("{slug}/{key_value}");
                }
            }
            "keys" => {
                if let Json::Array(items) = value {
                    for item in items.iter_mut() {
                        if let Json::String(item) = item
                            && !item.is_empty()
                        {
                            *item = format!("{slug}/{item}");
                        }
                    }
                }
            }
            "groups" | "children" | "items" => {
                if let Json::Array(items) = value {
                    for item in items.iter_mut() {
                        prefix_toc(item, slug, all_slugs);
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
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| static_regex(&format!(r"\]\(([^){JS_WS_CLASS}]+)\)")))
}

fn external_prefix_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| static_regex(r"^(?:[a-z][a-z0-9+.-]*:|//|#|@/)"))
}

/// Audit links whose case does not match the file names on disk.
///
/// `GitBook` exports occasionally link `11-Why_UNIX.md` while the file is
/// `11-Why_Unix.md`. Windows resolves that; Linux does not. The reference
/// implementation rewrites the *book checkout in place*; this port only reports,
/// because the multi-book pipeline must not mutate the caller's repositories —
/// the converter already resolves link targets case-insensitively when it emits
/// the pages, which produces the same output without the side effect.
///
/// # Errors
///
/// Returns [`FixError::ReadDirectory`] when a directory cannot be listed and
/// [`FixError::Read`] when a Markdown file cannot be read.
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
    // Only exact lowercase `.md` paths are book pages; interpreting this as a
    // platform extension check would change behaviour on other suffixes.
    for file in files
        .iter()
        .filter(|name| name.as_bytes().ends_with(b".md"))
    {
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
                Some(actual) if actual != &resolved => {
                    audit.fixes = audit.fixes.saturating_add(1);
                }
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
#[must_use]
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
    fn prefixes_links_once_even_when_the_path_starts_with_the_slug() {
        let slugs = vec!["a".to_string(), "b".to_string()];
        // Each book is converted fresh, so a directory that shares the book
        // slug is a real directory and gets the prefix too.
        assert_eq!(
            prefix_links_in_text("[x](@/guide/x.md) [y](@/a/y.md)", "a", &slugs),
            "[x](@/a/guide/x.md) [y](@/a/a/y.md)"
        );
    }

    #[test]
    fn prefixes_links_under_a_directory_named_like_any_slug() {
        let slugs = vec!["handbook".to_string(), "dragonflybsd".to_string()];
        assert_eq!(
            prefix_links_in_text("[x](@/handbook/Installation.md)", "dragonflybsd", &slugs),
            "[x](@/dragonflybsd/handbook/Installation.md)"
        );
        assert_eq!(
            prefix_links_in_text("[x](@/handbook/Booting.md)", "handbook", &slugs),
            "[x](@/handbook/handbook/Booting.md)"
        );
    }

    #[test]
    fn prefix_links_rewrites_prev_next_paths_but_not_other_front_matter() {
        let slugs = vec!["book".to_string()];
        let source = "+++\ntitle = \"@/x\"\nprev = { title = \"p\", path = \"@/guide/p.md\" }\n+++\n\n`@/inline.md`\n\n```\n@/fenced.md\n```\n\n[real](@/real.md)\n";
        let out = prefix_links_in_text(source, "book", &slugs);
        assert!(out.contains("title = \"@/x\""), "{out}");
        assert!(out.contains("path = \"@/book/guide/p.md\""), "{out}");
        // The terminator must stay on its own line, otherwise later passes
        // cannot recognise the front matter at all.
        assert!(out.contains("}\n+++\n\n`@/inline.md`"), "{out}");
        assert!(out.contains("`@/inline.md`"), "{out}");
        assert!(out.contains("@/fenced.md\n```"), "{out}");
        assert!(out.contains("[real](@/book/real.md)"), "{out}");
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
    fn prefixes_nav_keys_in_front_matter_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("a.md");
        fs::write(
            &file,
            "+++\ntitle = \"x\"\n[extra]\nnav_key = \"guide/x\"\n+++\n\nnav_key = \"not-front-matter\"\n",
        )
        .expect("w");
        let slugs = vec!["book".to_string()];
        assert_eq!(
            prefix_nav_keys(dir.path(), "book", &slugs).expect("prefix"),
            1
        );
        let text = fs::read_to_string(&file).expect("read");
        assert!(text.contains("nav_key = \"book/guide/x\""), "{text}");
        assert!(text.contains("nav_key = \"not-front-matter\"\n"), "{text}");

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
        // `book/y` is a directory inside this book whose name equals another
        // slug, so it gets the prefix too; the reference heuristic skipped it.
        assert!(text.contains("\"keys\":[\"book/guide/x\",\"book/book/y\"]"));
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
    fn prefixes_group_links_in_toc() {
        let mut node = Json::object(vec![(
            "groups",
            Json::Array(vec![Json::object(vec![(
                "link",
                Json::string("@/guide/_index.md"),
            )])]),
        )]);
        prefix_toc(&mut node, "book", &["book".to_string()]);
        assert!(
            node.to_compact()
                .contains("\"link\":\"@/book/guide/_index.md\"")
        );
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
        assert_eq!(audit.conflicts, Vec::<String>::new());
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
        assert_eq!(
            by_lower.get("case.md").map(String::as_str),
            Some("Case.md")
        );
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
        assert_eq!(audit.conflicts, Vec::<String>::new());
    }

    #[test]
    fn normalizes_posix_paths() {
        assert_eq!(normalize_posix("a/b", "../c.md"), "a/c.md");
        assert_eq!(normalize_posix(".", "x.md"), "x.md");
        assert_eq!(normalize_posix("", "./x.md"), "x.md");
        assert_eq!(normalize_posix("a", "/x.md"), "a/x.md");
    }
}
