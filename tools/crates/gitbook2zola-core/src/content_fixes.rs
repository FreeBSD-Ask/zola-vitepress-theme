#![forbid(unsafe_code)]

//! Legacy-book repairs shared by the single-book and multi-book pipelines,
//! ported from `bin/lib/content-fixes.ts`.
//!
//! `bin/build-multidoc-demo.ts` runs these five passes over the merged
//! `content/` tree in a fixed order — zero-width cleanup, fenced code blocks,
//! SUMMARY links, anchors, empty links — so the order is part of the contract:
//! anchor remapping depends on the heading text *after* zero-width removal.
//!
//! Every helper walks Markdown files with symlinks skipped: these passes write
//! back into the files they read, and a symlinked page would write through to a
//! host file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use thiserror::Error;

use crate::font_preload::JS_WS_CLASS;

/// Errors that stop a post-processing pass.
#[derive(Debug, Error)]
pub enum FixError {
    /// A directory could not be listed.
    #[error("无法读取目录 {path}: {source}")]
    ReadDirectory {
        /// Directory whose entries could not be read.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// A Markdown file could not be read.
    #[error("无法读取 {path}: {source}")]
    Read {
        /// File that could not be read.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// A Markdown file could not be written.
    #[error("无法写入 {path}: {source}")]
    Write {
        /// File that could not be written.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
}

/// Outcome of [`normalize_anchors`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnchorReport {
    /// Anchors remapped to an explicit heading id.
    pub fixed: usize,
    /// Anchors without a matching heading.
    pub unmatched: usize,
    /// Anchors dropped or degraded because no heading matched.
    pub stripped: usize,
    /// First ten unmatched anchors, for the verbose log.
    pub samples: Vec<String>,
}

/// Outcome of [`strip_zero_width`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ZeroWidthReport {
    /// Number of files rewritten because they contained zero-width characters.
    pub files: usize,
    /// Total number of zero-width characters removed.
    pub removed: usize,
}

/// Recursively list `*.md` files under `root`, skipping symlinks.
///
/// Entries are visited in sorted order so repeated runs write in the same
/// sequence; the reference implementation uses `readdir` order, but each file
/// is rewritten independently, so the final bytes do not depend on it.
///
/// # Errors
///
/// Returns [`FixError::ReadDirectory`] when `root` or any nested directory
/// cannot be listed.
#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "只把精确的小写 .md 后缀视为 Markdown 文件，保持原有遍历语义"
)]
pub fn walk_markdown_files(root: &Path) -> Result<Vec<PathBuf>, FixError> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|source| FixError::ReadDirectory {
            path: dir.display().to_string(),
            source,
        })?;
        let mut names: Vec<PathBuf> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| FixError::ReadDirectory {
                path: dir.display().to_string(),
                source,
            })?;
            names.push(entry.path());
        }
        names.sort();
        for path in names {
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                stack.push(path);
            } else if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".md"))
            {
                out.push(path);
            }
        }
    }
    Ok(out)
}

fn read(path: &Path) -> Result<String, FixError> {
    fs::read_to_string(path).map_err(|source| FixError::Read {
        path: path.display().to_string(),
        source,
    })
}

fn write(path: &Path, text: &str) -> Result<(), FixError> {
    fs::write(path, text.as_bytes()).map_err(|source| FixError::Write {
        path: path.display().to_string(),
        source,
    })
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn link_target_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(r"\]\(([^){JS_WS_CLASS}]+)\)")).expect("markdown link target regex")
    })
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn heading_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^#{1,6}\s+(.+?)\s*$").expect("heading regex"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn explicit_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*\{#([^}]+)\}\s*$").expect("explicit id regex"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn heading_number_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(
            r"^([A-Za-z0-9]+(?:\.[A-Za-z0-9]+)+)\.?[{JS_WS_CLASS}]"
        ))
        .expect("heading number regex")
    })
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn anchor_dotted_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([A-Za-z0-9]+(?:\.[A-Za-z0-9]+)+)\.?(?:-|$)").expect("anchor dotted regex")
    })
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn anchor_compact_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{3,})(?:-|$)").expect("anchor compact regex"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn empty_link_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"!?\[([^\]]*)\]\(\)").expect("empty link regex"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn summary_link_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(r"\]\(@/([^){JS_WS_CLASS}]*?)SUMMARY\.md\)"))
            .expect("summary link regex")
    })
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn fence_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\s*)(`{3,}|~{3,})(.*)$").expect("fence regex"))
}

/// Byte ranges that must never be rewritten by text-level legacy fixes:
/// front matter, fenced code blocks (with CommonMark's fence-length rule)
/// and inline code spans. The regex passes used to touch all of them, turning
/// code examples into broken links/headings.
pub(crate) fn protected_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = crate::syntax::code_ranges(text);
    if let Some(front_matter) = crate::syntax::front_matter_range(text) {
        ranges.push(front_matter);
    }
    crate::syntax::normalize_ranges(ranges)
}

pub(crate) fn is_protected(ranges: &[(usize, usize)], start: usize, end: usize) -> bool {
    // `ranges` is sorted by start and non-overlapping, so binary search the
    // first range that can still reach `start`.
    let index = ranges.partition_point(|(_, range_end)| *range_end <= start);
    ranges
        .get(index)
        .is_some_and(|(range_start, range_end)| start < *range_end && end > *range_start)
}

/// Decode `%XX` escapes in one URL path component, leaving invalid escapes
/// verbatim.
#[must_use]
pub fn decode_component(value: &str) -> String {
    match percent_decode(value, false) {
        Some(decoded) => decoded,
        None => value.to_string(),
    }
}

/// Decode a URI the way `decodeURI` does: reserved ASCII escapes stay encoded.
#[must_use]
pub fn decode_uri(value: &str) -> String {
    match percent_decode(value, true) {
        Some(decoded) => decoded,
        None => value.to_string(),
    }
}

/// Decode `%XX` runs into UTF-8; `None` when the result is not valid UTF-8.
///
/// When `keep_reserved` is set, decoded ASCII characters from the URI reserved
/// set are re-escaped, which is what `decodeURI` leaves in place.
fn percent_decode(value: &str, keep_reserved: bool) -> Option<String> {
    const RESERVED: &[char] = &[';', '/', '?', ':', '@', '&', '=', '+', '$', ',', '#'];
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'%'
            && let Some(high) = index
                .checked_add(1)
                .and_then(|position| bytes.get(position))
                .copied()
                .and_then(hex_value)
            && let Some(low) = index
                .checked_add(2)
                .and_then(|position| bytes.get(position))
                .copied()
                .and_then(hex_value)
        {
            let decoded = high.saturating_mul(16).saturating_add(low);
            if keep_reserved && decoded.is_ascii() && RESERVED.contains(&char::from(decoded)) {
                let raw = bytes.get(index..index.saturating_add(3))?;
                out.extend_from_slice(raw);
            } else {
                out.push(decoded);
            }
            index = index.saturating_add(3);
            continue;
        }
        if byte.is_ascii() {
            out.push(byte);
            index = index.saturating_add(1);
            continue;
        }
        // Copy one whole UTF-8 character so multi-byte text stays intact.
        let text = value.get(index..)?;
        let character = text.chars().next()?;
        let mut buffer = [0u8; 4];
        out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
        index = index.saturating_add(character.len_utf8());
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte.saturating_sub(b'0')),
        b'a'..=b'f' => Some(byte.saturating_sub(b'a').saturating_add(10)),
        b'A'..=b'F' => Some(byte.saturating_sub(b'A').saturating_add(10)),
        _ => None,
    }
}

/// What one run of the post-processing passes changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PostProcessReport {
    /// Zero-width characters removed across all pages.
    pub zero_width_removed: usize,
    /// Number of files that had zero-width characters removed.
    pub zero_width_files: usize,
    /// Indented closing fences re-aligned to the opening marker.
    pub fenced_blocks: usize,
    /// Links to `SUMMARY.md` rewritten to directory indexes.
    pub summary_links: usize,
    /// Anchors remapped to an explicit heading id.
    pub anchors_fixed: usize,
    /// Anchors without a matching heading.
    pub anchors_unmatched: usize,
    /// Anchors dropped or degraded because no heading matched.
    pub anchors_stripped: usize,
    /// Empty `[text]()` links softened to plain text.
    pub empty_links: usize,
}

/// Run every book fix-up in the order the reference converter uses.
///
/// `GitBook` books carry constructs that make Zola's link checker fail:
/// anchors like `#id-2.8.6.-...`, empty links, SUMMARY links in the body
/// and fenced blocks inside nested list items. The order matters: the
/// anchor rewrite runs after the fence and link fixes, because it looks
/// at the final text.
///
/// # Errors
///
/// Returns [`FixError`] when any pass cannot read or rewrite a Markdown file.
pub fn post_process_content(root: &Path) -> Result<PostProcessReport, FixError> {
    let zero_width = strip_zero_width(root)?;
    let fenced_blocks = fix_fenced_code_blocks(root)?;
    let summary_links = fix_summary_links(root)?;
    let anchors = normalize_anchors(root)?;
    let empty_links = soften_empty_links(root)?;
    Ok(PostProcessReport {
        zero_width_removed: zero_width.removed,
        zero_width_files: zero_width.files,
        fenced_blocks,
        summary_links,
        anchors_fixed: anchors.fixed,
        anchors_stripped: anchors.stripped,
        anchors_unmatched: anchors.unmatched,
        empty_links,
    })
}

/// Remove zero-width spaces and BOMs from every page.
///
/// `GitBook`'s HTML export leaves U+200B at the end of headings and paragraphs and
/// sometimes a U+FEFF BOM. Both are invisible but end up in H1 text, breadcrumbs
/// and the search index; a trailing zero-width character also breaks anchors.
/// U+200C/U+200D are kept because the latter is part of emoji sequences.
///
/// # Errors
///
/// Returns [`FixError`] when a Markdown file cannot be read or rewritten.
pub fn strip_zero_width(root: &Path) -> Result<ZeroWidthReport, FixError> {
    let mut report = ZeroWidthReport::default();
    for file in walk_markdown_files(root)? {
        let text = read(&file)?;
        let next: String = text
            .chars()
            .filter(|character| !matches!(character, '\u{200b}' | '\u{feff}'))
            .collect();
        let removed = text.chars().count().saturating_sub(next.chars().count());
        if removed > 0 {
            report.files = report.files.saturating_add(1);
            report.removed = report.removed.saturating_add(removed);
            write(&file, &next)?;
        }
    }
    Ok(report)
}

/// Re-indent closing fences that were pushed to column zero.
///
/// Inside a list item the converter may move the opening fence to column zero
/// while the closing fence keeps its four-space indent; Zola then treats the
/// closing fence as code and swallows the following headings.
///
/// # Errors
///
/// Returns [`FixError`] when a Markdown file cannot be read or rewritten.
pub fn fix_fenced_code_blocks(root: &Path) -> Result<usize, FixError> {
    let mut fixed = 0usize;
    for file in walk_markdown_files(root)? {
        let text = read(&file)?;
        let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        let mut in_fence = false;
        let mut marker = ' ';
        let mut fence_length = 0usize;
        let mut indent = 0usize;
        let mut changed = false;
        for line in &mut lines {
            let Some(captures) = fence_regex().captures(line) else {
                continue;
            };
            let leading = captures.get(1).map_or("", |m| m.as_str());
            let fence = captures.get(2).map_or("", |m| m.as_str());
            let trailing = captures.get(3).map_or("", |m| m.as_str());
            let first = fence.chars().next().unwrap_or(' ');
            if !in_fence {
                // A backtick fence's info string may not contain a backtick.
                if first == '`' && trailing.contains('`') {
                    continue;
                }
                in_fence = true;
                marker = first;
                fence_length = fence.chars().count();
                indent = leading.chars().count();
                continue;
            }
            if first != marker
                || fence.chars().count() < fence_length
                || !trailing.trim().is_empty()
            {
                continue;
            }
            if indent == 0 && !leading.is_empty() {
                *line = fence.to_string();
                fixed = fixed.saturating_add(1);
                changed = true;
            }
            in_fence = false;
        }
        if changed {
            write(&file, &lines.join("\n"))?;
        }
    }
    Ok(fixed)
}

/// Point links to `SUMMARY.md` at the directory index instead.
///
/// SUMMARY.md is not a site page, so a link to it would 404. When the target
/// directory has an `_index.md`, the link is rewritten to it.
///
/// # Errors
///
/// Returns [`FixError`] when a Markdown file cannot be read or rewritten.
pub fn fix_summary_links(root: &Path) -> Result<usize, FixError> {
    let mut fixed = 0usize;
    for file in walk_markdown_files(root)? {
        let text = read(&file)?;
        let ranges = protected_ranges(&text);
        let mut changed = false;
        let mut next = String::with_capacity(text.len());
        let mut last = 0usize;
        for captures in summary_link_regex().captures_iter(&text) {
            let Some(whole) = captures.get(0) else {
                continue;
            };
            if is_protected(&ranges, whole.start(), whole.end()) {
                continue;
            }
            let prefix = captures.get(1).map_or("", |m| m.as_str());
            let relative = format!("{prefix}_index.md");
            if !root.join(&relative).exists() {
                continue;
            }
            let Some(before) = text.get(last..whole.start()) else {
                continue;
            };
            next.push_str(before);
            let _ = write!(next, "](@/{relative})");
            last = whole.end();
            fixed = fixed.saturating_add(1);
            changed = true;
        }
        if changed {
            if let Some(tail) = text.get(last..) {
                next.push_str(tail);
            }
            write(&file, &next)?;
        }
    }
    Ok(fixed)
}

/// Turn `[text]()` into plain `text`; Zola cannot render an empty link target.
///
/// # Errors
///
/// Returns [`FixError`] when a Markdown file cannot be read or rewritten.
pub fn soften_empty_links(root: &Path) -> Result<usize, FixError> {
    let mut count = 0usize;
    for file in walk_markdown_files(root)? {
        let text = read(&file)?;
        let ranges = protected_ranges(&text);
        let mut changed = false;
        let mut next = String::with_capacity(text.len());
        let mut last = 0usize;
        for captures in empty_link_regex().captures_iter(&text) {
            let Some(whole) = captures.get(0) else {
                continue;
            };
            if is_protected(&ranges, whole.start(), whole.end()) {
                continue;
            }
            let Some(before) = text.get(last..whole.start()) else {
                continue;
            };
            next.push_str(before);
            next.push_str(captures.get(1).map_or("", |m| m.as_str()));
            last = whole.end();
            changed = true;
        }
        if changed {
            if let Some(tail) = text.get(last..) {
                next.push_str(tail);
            }
            count = count.saturating_add(1);
            write(&file, &next)?;
        }
    }
    Ok(count)
}

/// Explicit legacy-fragment → heading-number aliases that have no numbering to
/// derive from automatically (`docs/contracts/gitbook.md` §锚点策略 例外登记).
///
/// Each entry must document its source page when added:
/// - `"diao-shi-pxe-wen-ti"` → `"35.10.3"`: FreeBSD 中文书稿 PXE 调试小节旧 `GitBook`
///   锚点（见契约 `ANCHOR_ALIASES` 唯一例外项），旧链接不含数字编号无法按规则推导。
const ANCHOR_ALIASES: &[(&str, &str)] = &[("diao-shi-pxe-wen-ti", "35.10.3")];

/// Remap `GitBook`'s numbered anchors onto the converter's explicit heading ids.
///
/// The book text links to `#id-23.3.16.-kuo-zhan-chi`, while the converter
/// writes Chinese explicit ids derived from the heading; the heading numbering
/// is the only thing both sides share.
///
/// # Errors
///
/// Returns [`FixError`] when a Markdown file cannot be read or rewritten.
pub fn normalize_anchors(root: &Path) -> Result<AnchorReport, FixError> {
    let (headings, direct_anchors) = collect_headings(root)?;
    let mut report = AnchorReport::default();
    for file in walk_markdown_files(root)? {
        let text = read(&file)?;
        let ranges = protected_ranges(&text);
        let mut changed = false;
        let mut next = String::with_capacity(text.len());
        let mut last = 0usize;
        for captures in link_target_regex().captures_iter(&text) {
            let Some(whole) = captures.get(0) else {
                continue;
            };
            if is_protected(&ranges, whole.start(), whole.end()) {
                continue;
            }
            // Images and non-page resources keep their fragment (an SVG
            // symbol `#icon` or a PDF `#page=2` is not a heading anchor).
            if whole
                .start()
                .checked_sub(1)
                .and_then(|index| text.as_bytes().get(index))
                == Some(&b'!')
            {
                continue;
            }
            let raw_target = captures.get(1).map_or("", |m| m.as_str());
            let Some(hash) = raw_target.find('#') else {
                continue;
            };
            let Some(target) = raw_target.get(..hash) else {
                continue;
            };
            if has_scheme(target) {
                continue;
            }
            if !target.is_empty() {
                let path = target.strip_prefix("@/").unwrap_or(target);
                if !path
                    .split(['?', '#'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .ends_with(".md")
                {
                    continue;
                }
            }
            let Some(raw_fragment) = raw_target.get(hash.saturating_add(1)..) else {
                continue;
            };
            let fragment = decode_component(raw_fragment);
            let key = match fragment.strip_prefix("id-") {
                Some(rest) => rest.to_string(),
                None => fragment.clone(),
            };
            let candidates = anchor_candidates(&fragment, &key);
            let target_file = anchor_target_file(target, root, &file);
            let id = heading_id_for(&headings, &target_file, &candidates);
            // Non-heading anchors (`<span id="...">`, `<a name="...">`) are
            // legal targets too: keep the link untouched instead of stripping
            // a fragment that happens not to match a heading id.
            if id.is_empty()
                && direct_anchors
                    .get(&target_file)
                    .is_some_and(|anchors| anchors.contains(&fragment))
            {
                continue;
            }
            let Some(before) = text.get(last..whole.start()) else {
                continue;
            };
            next.push_str(before);
            if id.is_empty() {
                report.unmatched = report.unmatched.saturating_add(1);
                if report.samples.len() < 10 {
                    let label = target_file
                        .strip_prefix(root)
                        .unwrap_or(&target_file)
                        .display()
                        .to_string()
                        .replace('\\', "/");
                    report.samples.push(format!("{label}#{fragment}"));
                }
                report.stripped = report.stripped.saturating_add(1);
                // A cross-page anchor keeps its page link; a same-page anchor
                // falls back to the page top. Both beat a dead anchor.
                if target.is_empty() {
                    next.push_str("](#)");
                } else {
                    let _ = write!(next, "]({target})");
                }
            } else {
                report.fixed = report.fixed.saturating_add(1);
                let _ = write!(next, "]({target}#{id})");
            }
            last = whole.end();
            changed = true;
        }
        if changed {
            if let Some(tail) = text.get(last..) {
                next.push_str(tail);
            }
            write(&file, &next)?;
        }
    }
    Ok(report)
}

fn anchor_candidates(fragment: &str, key: &str) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(captures) = anchor_dotted_regex().captures(key)
        && let Some(value) = captures.get(1)
    {
        candidates.push(value.as_str().to_lowercase());
    }
    if let Some(captures) = anchor_compact_regex().captures(key)
        && let Some(value) = captures.get(1)
    {
        candidates.push(value.as_str().to_string());
    }
    for (alias, target_number) in ANCHOR_ALIASES {
        if fragment == *alias {
            candidates.push((*target_number).to_string());
        }
    }
    candidates.push(key.trim_start_matches('_').to_lowercase());
    candidates
}

fn anchor_target_file(target: &str, root: &Path, current_file: &Path) -> PathBuf {
    if target.is_empty() {
        current_file.to_path_buf()
    } else {
        let relative = decode_component(target.strip_prefix("@/").unwrap_or(target));
        root.join(relative)
    }
}

fn heading_id_for(
    headings: &BTreeMap<PathBuf, HeadingMap>,
    target_file: &Path,
    candidates: &[String],
) -> String {
    let mut id = String::new();
    if let Some(map) = headings.get(target_file) {
        for candidate in candidates {
            if let Some(hit) = map.get(candidate) {
                id.clone_from(hit);
                break;
            }
        }
    }
    id
}

fn has_scheme(target: &str) -> bool {
    if target.starts_with("//") {
        return true;
    }
    let Some((scheme, _)) = target.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|character| character.is_ascii_alphanumeric() || matches!(character, '+' | '.' | '-'))
}

/// `"编号 → 显式 ID"` maps per file, used by [`normalize_anchors`].
type HeadingMap = BTreeMap<String, String>;

type AnchorSet = BTreeSet<String>;

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn direct_anchor_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)\b(?:id|name)\s*=\s*["']([^"']+)["']"#).expect("anchor regex")
    })
}

type AnchorMaps = (BTreeMap<PathBuf, HeadingMap>, BTreeMap<PathBuf, AnchorSet>);

fn collect_headings(root: &Path) -> Result<AnchorMaps, FixError> {
    let mut maps: BTreeMap<PathBuf, HeadingMap> = BTreeMap::new();
    let mut anchors: BTreeMap<PathBuf, AnchorSet> = BTreeMap::new();
    for file in walk_markdown_files(root)? {
        let text = read(&file)?;
        let ranges = protected_ranges(&text);
        let mut direct: AnchorSet = BTreeSet::new();
        for captures in direct_anchor_regex().captures_iter(&text) {
            let Some(whole) = captures.get(0) else {
                continue;
            };
            if is_protected(&ranges, whole.start(), whole.end()) {
                continue;
            }
            if let Some(value) = captures.get(1) {
                direct.insert(decode_component(value.as_str()));
            }
        }
        anchors.insert(file.clone(), direct);
        let mut map: HeadingMap = HeadingMap::new();
        let mut offset = 0usize;
        for line in text.split_inclusive('\n') {
            let line_start = offset;
            offset = offset.saturating_add(line.len());
            if is_protected(&ranges, line_start, line_start.saturating_add(1)) {
                continue;
            }
            let line = line.trim_end_matches('\n');
            let line = line.strip_suffix('\r').unwrap_or(line);
            let Some(captures) = heading_regex().captures(line) else {
                continue;
            };
            let mut text = captures.get(1).map_or("", |m| m.as_str()).to_string();
            let Some(explicit) = explicit_id_regex().captures(&text) else {
                continue;
            };
            let id = explicit.get(1).map_or("", |m| m.as_str()).to_string();
            if let Some(whole) = explicit.get(0) {
                text = text.get(..whole.start()).unwrap_or("").trim().to_string();
            }
            // Some books link to `#4-故障排除`, the generated id without the
            // leading underscore; register that spelling too.
            map.insert(id.trim_start_matches('_').to_lowercase(), id.clone());
            let Some(number) = heading_number_regex().captures(&text) else {
                continue;
            };
            let dotted = number.get(1).map_or("", |m| m.as_str()).to_lowercase();
            map.insert(dotted.clone(), id.clone());
            let compact = dotted.replace('.', "");
            if !compact.is_empty() && compact.chars().all(|character| character.is_ascii_digit()) {
                map.insert(compact, id);
            }
        }
        maps.insert(file, map);
    }
    Ok((maps, anchors))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        for (relative, content) in files {
            let path = dir.path().join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent");
            }
            fs::write(path, content).expect("write fixture");
        }
        dir
    }

    #[test]
    fn indented_list_continuation_is_not_protected_code() {
        let text = "2. 第一步\n\n    这是[组织](a.md)的说明。\n\n    还有[第二段](b.md)。\n";
        let ranges = protected_ranges(text);
        let line = text.find("这是").expect("line");
        assert!(
            !is_protected(&ranges, line, line.saturating_add(1)),
            "{ranges:?}"
        );
        let second = text.find("还有").expect("second line");
        assert!(
            !is_protected(&ranges, second, second.saturating_add(1)),
            "{ranges:?}"
        );
        // A genuine indented code block after a paragraph is still protected.
        let code = "普通段落\n\n    let x = [a](b.md);\n";
        let ranges = protected_ranges(code);
        let pos = code.find("let x").expect("code");
        assert!(
            is_protected(&ranges, pos, pos.saturating_add(1)),
            "{ranges:?}"
        );
    }

    #[test]
    fn strips_zero_width_but_keeps_zwj() {
        let dir = fixture(&[("a.md", "标题\u{200b} 👨\u{200d}👩\u{200d}👧\u{feff}\n")]);
        let report = strip_zero_width(dir.path()).expect("strip");
        assert_eq!(report.files, 1);
        assert_eq!(report.removed, 2);
        let text = fs::read_to_string(dir.path().join("a.md")).expect("read");
        assert_eq!(text, "标题 👨\u{200d}👩\u{200d}👧\n");
    }

    #[test]
    fn fixes_indented_closing_fence() {
        let dir = fixture(&[("a.md", "* 列表\n```sh\n  echo\n    ```\n\n# 标题\n")]);
        assert_eq!(fix_fenced_code_blocks(dir.path()).expect("fence"), 1);
        let text = fs::read_to_string(dir.path().join("a.md")).expect("read");
        assert!(text.contains("\n```\n\n# 标题"));
    }

    #[test]
    fn rewrites_summary_links_only_when_index_exists() {
        let dir = fixture(&[
            ("guide/_index.md", "# 指南\n"),
            (
                "a.md",
                "- [目录](@/guide/SUMMARY.md) [其它](@/nope/SUMMARY.md)\n",
            ),
        ]);
        assert_eq!(fix_summary_links(dir.path()).expect("summary"), 1);
        let text = fs::read_to_string(dir.path().join("a.md")).expect("read");
        assert!(text.contains("[目录](@/guide/_index.md)"));
        assert!(text.contains("[其它](@/nope/SUMMARY.md)"));
    }

    #[test]
    fn softens_empty_links() {
        let dir = fixture(&[("a.md", "[文字]() ![图]()\n")]);
        assert_eq!(soften_empty_links(dir.path()).expect("empty"), 1);
        let text = fs::read_to_string(dir.path().join("a.md")).expect("read");
        assert_eq!(text, "文字 图\n");
    }

    #[test]
    fn remaps_numbered_anchors_to_explicit_ids() {
        let dir = fixture(&[(
            "a.md",
            "# 35.10.3 调试 PXE 问题 {#diao-shi-pxe-wen-ti}\n\n[链接](#id-35.10.3.-diao-shi-pxe-wen-ti)\n",
        )]);
        let report = normalize_anchors(dir.path()).expect("anchors");
        assert_eq!(report.fixed, 1);
        let text = fs::read_to_string(dir.path().join("a.md")).expect("read");
        assert!(text.contains("](#diao-shi-pxe-wen-ti)"));
    }

    #[test]
    fn explicit_alias_table_maps_registered_legacy_fragment() {
        let dir = fixture(&[(
            "a.md",
            "## PXE 调试 {#35.10.3}\n\n[直达](#diao-shi-pxe-wen-ti)\n",
        )]);
        let report = normalize_anchors(dir.path()).expect("anchors");
        assert_eq!(report.fixed, 1, "{report:?}");
        let text = fs::read_to_string(dir.path().join("a.md")).expect("read");
        assert!(text.contains("](#35.10.3)"), "{text}");
    }

    #[test]
    fn unmatched_cross_page_anchor_keeps_the_page_link() {
        let dir = fixture(&[
            ("b.md", "# 无编号\n"),
            ("a.md", "[链接](@/b.md#dead-anchor)\n"),
        ]);
        let report = normalize_anchors(dir.path()).expect("anchors");
        assert_eq!(report.unmatched, 1);
        assert_eq!(report.stripped, 1);
        let text = fs::read_to_string(dir.path().join("a.md")).expect("read");
        assert!(text.contains("[链接](@/b.md)"));
        assert_eq!(report.samples, vec!["b.md#dead-anchor".to_string()]);
    }

    #[test]
    fn unmatched_same_page_anchor_falls_back_to_page_top() {
        let dir = fixture(&[("a.md", "# 标题\n\n[链接](#dead)\n")]);
        normalize_anchors(dir.path()).expect("anchors");
        let text = fs::read_to_string(dir.path().join("a.md")).expect("read");
        assert!(text.contains("[链接](#)"));
    }

    #[test]
    fn keeps_non_heading_html_anchors() {
        let dir = fixture(&[(
            "a.md",
            "# 标题 {#biao-ti}\n\n<span id=\"custom-anchor\"></span>\n\n[链接](#custom-anchor) [坏](#missing)\n",
        )]);
        let report = normalize_anchors(dir.path()).expect("anchors");
        assert_eq!(report.unmatched, 1, "{report:?}");
        let text = fs::read_to_string(dir.path().join("a.md")).expect("read");
        assert!(text.contains("[链接](#custom-anchor)"), "{text}");
        assert!(text.contains("[坏](#)"), "{text}");
    }

    #[test]
    fn skips_external_targets() {
        let dir = fixture(&[("a.md", "[x](https://example.com#dead)\n")]);
        let report = normalize_anchors(dir.path()).expect("anchors");
        assert_eq!(report.fixed, 0);
        assert_eq!(report.unmatched, 0);
    }

    #[test]
    fn decode_helpers_follow_javascript_rules() {
        assert_eq!(decode_component("%E4%B8%AD"), "中");
        assert_eq!(decode_component("%ZZ"), "%ZZ");
        assert_eq!(decode_uri("%E4%B8%AD%2F"), "中%2F");
        assert_eq!(decode_uri("a+b"), "a+b");
    }

    #[test]
    fn walks_only_markdown_and_skips_symlinks() {
        let dir = fixture(&[("a.md", "a"), ("b.txt", "b"), ("dir/c.md", "c")]);
        let files = walk_markdown_files(dir.path()).expect("walk");
        let names: Vec<String> = files
            .iter()
            .map(|path| {
                path.strip_prefix(dir.path())
                    .expect("inside")
                    .display()
                    .to_string()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(names, vec!["a.md".to_string(), "dir/c.md".to_string()]);
    }
}
