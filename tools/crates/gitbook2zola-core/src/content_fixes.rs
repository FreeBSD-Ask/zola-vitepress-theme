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
    #[error("无法读取目录 {path}: {source}")]
    ReadDirectory {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("无法读取 {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("无法写入 {path}: {source}")]
    Write {
        path: String,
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ZeroWidthReport {
    pub files: usize,
    pub removed: usize,
}

/// Recursively list `*.md` files under `root`, skipping symlinks.
///
/// Entries are visited in sorted order so repeated runs write in the same
/// sequence; the reference implementation uses `readdir` order, but each file
/// is rewritten independently, so the final bytes do not depend on it.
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
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(_) => continue,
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

fn link_target_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(r"\]\(([^){ws}]+)\)", ws = JS_WS_CLASS))
            .expect("markdown link target regex")
    })
}

fn heading_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^#{1,6}\s+(.+?)\s*$").expect("heading regex"))
}

fn explicit_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*\{#([^}]+)\}\s*$").expect("explicit id regex"))
}

fn heading_number_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(
            r"^([A-Za-z0-9]+(?:\.[A-Za-z0-9]+)+)\.?[{ws}]",
            ws = JS_WS_CLASS
        ))
        .expect("heading number regex")
    })
}

fn anchor_dotted_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([A-Za-z0-9]+(?:\.[A-Za-z0-9]+)+)\.?(?:-|$)").expect("anchor dotted regex")
    })
}

fn anchor_compact_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{3,})(?:-|$)").expect("anchor compact regex"))
}

fn empty_link_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"!?\[([^\]]*)\]\(\)").expect("empty link regex"))
}

fn summary_link_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(
            r"\]\(@/([^){ws}]*?)SUMMARY\.md\)",
            ws = JS_WS_CLASS
        ))
        .expect("summary link regex")
    })
}

fn fence_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\s*)(`{3,}|~{3,})(.*)$").expect("fence regex"))
}

/// Byte ranges that must never be rewritten by text-level legacy fixes:
/// front matter, fenced code blocks (with CommonMark's fence-length rule)
/// and inline code spans. The regex passes used to touch all of them, turning
/// code examples into broken links/headings.
pub(crate) fn protected_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let bom = if text.starts_with('\u{feff}') {
        3usize
    } else {
        0usize
    };
    let body = &text[bom.min(text.len())..];
    for delimiter in ["+++", "---"] {
        if let Some(rest) = body.strip_prefix(delimiter) {
            let rest = rest
                .strip_prefix("\r\n")
                .or_else(|| rest.strip_prefix('\n'));
            if let Some(rest) = rest {
                if delimiter == "---" {
                    // A leading `---` is a horizontal rule unless the first
                    // line looks like a YAML `key: value` entry (same rule as
                    // `build::strip_front_matter`).
                    let first_line = rest.split_inclusive('\n').next().unwrap_or("");
                    if !looks_like_yaml_key_line(first_line) {
                        continue;
                    }
                }
                let mut offset = text.len() - rest.len();
                for line in rest.split_inclusive('\n') {
                    offset += line.len();
                    if line.trim_end_matches(['\r', '\n']) == delimiter {
                        ranges.push((0, offset));
                        break;
                    }
                }
                if !ranges.is_empty() {
                    break;
                }
            }
        }
    }

    // Fences, tracking character and length so a ```` block is not closed by
    // a bare ``` line.
    let mut fence: Option<(char, usize, usize)> = None;
    let mut offset = 0usize;
    for line in text.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        if let Some((marker, length, start)) = fence {
            let trimmed = line.trim_start();
            let count = trimmed.chars().take_while(|&c| c == marker).count();
            let closing = count >= length && trimmed.chars().skip(count).all(char::is_whitespace);
            if closing {
                ranges.push((start, offset));
                fence = None;
            }
            let _ = line_start;
            continue;
        }
        let trimmed = line.trim_start();
        let marker = match trimmed.chars().next() {
            Some(c @ ('`' | '~')) => c,
            _ => continue,
        };
        let count = trimmed.chars().take_while(|&c| c == marker).count();
        if count < 3 {
            continue;
        }
        let info = trimmed.chars().skip(count).collect::<String>();
        if marker == '`' && info.contains('`') {
            continue;
        }
        fence = Some((marker, count, line_start));
    }
    if let Some((_, _, start)) = fence {
        ranges.push((start, text.len()));
    }

    // Indented code blocks: a line indented by four spaces or a tab that
    // starts after a blank line (or at the start of the document) opens a
    // block that continues over indented and blank lines. List continuations
    // directly after a list item are not code and stay editable.
    let mut in_indented: Option<usize> = None;
    let mut last_code_end = 0usize;
    let mut previous_blank = true;
    let mut previous_was_list = false;
    let mut offset = 0usize;
    for line in text.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        if ranges
            .iter()
            .any(|(start, end)| line_start >= *start && line_start < *end)
        {
            continue;
        }
        let content = line.trim_end_matches(['\r', '\n']);
        let is_blank = content.trim().is_empty();
        let indented = line.starts_with("    ") || line.starts_with('\t');
        if let Some(start) = in_indented {
            if is_blank || indented {
                if !is_blank {
                    last_code_end = offset;
                }
                continue;
            }
            ranges.push((start, last_code_end));
            in_indented = None;
        }
        if !is_blank && indented && previous_blank && !previous_was_list {
            in_indented = Some(line_start);
            last_code_end = offset;
        }
        if is_blank {
            previous_blank = true;
        } else {
            previous_blank = false;
            // Indented lines continue the current list item instead of ending
            // it, so keep the list context across them.
            if !line.starts_with("    ") && !line.starts_with('\t') {
                previous_was_list = is_list_marker_line(content.trim_start());
            }
        }
    }
    if let Some(start) = in_indented {
        ranges.push((start, last_code_end.max(start)));
    }

    // Inline code spans outside the fenced ranges, matching backtick runs of
    // the same length.
    let mut i = 0usize;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        if offset_protected(&ranges, i) {
            i += 1;
            continue;
        }
        let run_end = bytes[i..].iter().take_while(|b| **b == b'`').count();
        let run_length = run_end;
        let mut j = i + run_length;
        let mut found = None;
        while j < bytes.len() {
            if bytes[j] == b'`' && !offset_protected(&ranges, j) {
                let count = bytes[j..].iter().take_while(|b| **b == b'`').count();
                if count == run_length {
                    found = Some(j + count);
                    break;
                }
                j += count;
                continue;
            }
            j += 1;
        }
        match found {
            Some(end) => {
                ranges.push((i, end));
                i = end;
            }
            None => i += run_length,
        }
    }
    ranges.sort_by_key(|range| range.0);
    ranges
}

pub(crate) fn is_protected(ranges: &[(usize, usize)], start: usize, end: usize) -> bool {
    // `ranges` is sorted by start and non-overlapping, so binary search the
    // first range that can still reach `start`.
    let index = ranges.partition_point(|(_, range_end)| *range_end <= start);
    ranges
        .get(index)
        .is_some_and(|(range_start, range_end)| start < *range_end && end > *range_start)
}

fn offset_protected(ranges: &[(usize, usize)], offset: usize) -> bool {
    let index = ranges.partition_point(|(_, range_end)| *range_end <= offset);
    ranges
        .get(index)
        .is_some_and(|(range_start, range_end)| offset >= *range_start && offset < *range_end)
}

/// First line of a `---` block looks like `key: value` (YAML key chars only).
fn looks_like_yaml_key_line(line: &str) -> bool {
    let line = line.trim_end_matches(['\r', '\n']);
    let trimmed = line.trim_start();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return false;
    }
    let Some((key, _)) = trimmed.split_once(':') else {
        return false;
    };
    let Some(first) = key.chars().next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '))
}

/// CommonMark list marker (`-`, `*`, `+`, `1.`, `1)`) followed by whitespace.
fn is_list_marker_line(line: &str) -> bool {
    let mut chars = line.chars().peekable();
    match chars.peek() {
        Some('-' | '*' | '+') => {
            let mut rest = chars;
            rest.next();
            rest.next().is_some_and(char::is_whitespace)
        }
        Some(c) if c.is_ascii_digit() => {
            let mut index = 0usize;
            while line[index..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
                && index < 9
            {
                index += line[index..].chars().next().map_or(1, char::len_utf8);
            }
            let rest = &line[index..];
            (rest.starts_with('.') || rest.starts_with(')'))
                && rest[1..].chars().next().is_some_and(char::is_whitespace)
        }
        _ => false,
    }
}

/// Decode one URI component the way `decodeURIComponent` does.
///
/// Book links are author content, so `%` need not form a valid escape. A raw
/// decoder would fail and abort the conversion, so malformed input is kept
/// verbatim instead.
pub fn decode_component(value: &str) -> String {
    match percent_decode(value, false) {
        Some(decoded) => decoded,
        None => value.to_string(),
    }
}

/// Decode a URI the way `decodeURI` does: reserved ASCII escapes stay encoded.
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
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = hex_value(bytes[index + 1]);
            let low = hex_value(bytes[index + 2]);
            if let (Some(high), Some(low)) = (high, low) {
                let byte = high * 16 + low;
                if keep_reserved && byte.is_ascii() && RESERVED.contains(&(byte as char)) {
                    out.extend_from_slice(&bytes[index..index + 3]);
                } else {
                    out.push(byte);
                }
                index += 3;
                continue;
            }
        }
        if bytes[index].is_ascii() {
            out.push(bytes[index]);
            index += 1;
            continue;
        }
        // Copy one whole UTF-8 character so multi-byte text stays intact.
        let text = &value[index..];
        let character = text.chars().next()?;
        let mut buffer = [0u8; 4];
        out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
        index += character.len_utf8();
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Remove zero-width spaces and BOMs from every page.
///
/// GitBook's HTML export leaves U+200B at the end of headings and paragraphs and
/// sometimes a U+FEFF BOM. Both are invisible but end up in H1 text, breadcrumbs
/// and the search index; a trailing zero-width character also breaks anchors.
/// U+200C/U+200D are kept because the latter is part of emoji sequences.
/// What the post-processing changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PostProcessReport {
    pub zero_width_removed: usize,
    pub zero_width_files: usize,
    pub fenced_blocks: usize,
    pub summary_links: usize,
    pub anchors_fixed: usize,
    pub anchors_stripped: usize,
    pub anchors_unmatched: usize,
    pub empty_links: usize,
}

/// Run every book fix-up in the order the reference converter uses.
///
/// GitBook books carry constructs that make Zola's link checker fail:
/// anchors like `#id-2.8.6.-...`, empty links, SUMMARY links in the body
/// and fenced blocks inside nested list items. The order matters: the
/// anchor rewrite runs after the fence and link fixes, because it looks
/// at the final text.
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

pub fn strip_zero_width(root: &Path) -> Result<ZeroWidthReport, FixError> {
    let mut report = ZeroWidthReport::default();
    for file in walk_markdown_files(root)? {
        let text = read(&file)?;
        let next: String = text
            .chars()
            .filter(|character| !matches!(character, '\u{200b}' | '\u{feff}'))
            .collect();
        let removed = text.chars().count() - next.chars().count();
        if removed > 0 {
            report.files += 1;
            report.removed += removed;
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
        for line in lines.iter_mut() {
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
                fixed += 1;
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
pub fn fix_summary_links(root: &Path) -> Result<usize, FixError> {
    let mut fixed = 0usize;
    for file in walk_markdown_files(root)? {
        let text = read(&file)?;
        let ranges = protected_ranges(&text);
        let mut changed = false;
        let mut next = String::with_capacity(text.len());
        let mut last = 0usize;
        for captures in summary_link_regex().captures_iter(&text) {
            let whole = captures.get(0).expect("whole match");
            if is_protected(&ranges, whole.start(), whole.end()) {
                continue;
            }
            let prefix = captures.get(1).map_or("", |m| m.as_str());
            let relative = format!("{prefix}_index.md");
            if !root.join(&relative).exists() {
                continue;
            }
            next.push_str(&text[last..whole.start()]);
            next.push_str(&format!("](@/{relative})"));
            last = whole.end();
            fixed += 1;
            changed = true;
        }
        if changed {
            next.push_str(&text[last..]);
            write(&file, &next)?;
        }
    }
    Ok(fixed)
}

/// Turn `[text]()` into plain `text`; Zola cannot render an empty link target.
pub fn soften_empty_links(root: &Path) -> Result<usize, FixError> {
    let mut count = 0usize;
    for file in walk_markdown_files(root)? {
        let text = read(&file)?;
        let ranges = protected_ranges(&text);
        let mut changed = false;
        let mut next = String::with_capacity(text.len());
        let mut last = 0usize;
        for captures in empty_link_regex().captures_iter(&text) {
            let whole = captures.get(0).expect("whole match");
            if is_protected(&ranges, whole.start(), whole.end()) {
                continue;
            }
            next.push_str(&text[last..whole.start()]);
            next.push_str(captures.get(1).map_or("", |m| m.as_str()));
            last = whole.end();
            changed = true;
        }
        if changed {
            next.push_str(&text[last..]);
            count += 1;
            write(&file, &next)?;
        }
    }
    Ok(count)
}

/// Explicit legacy-fragment → heading-number aliases that have no numbering to
/// derive from automatically (`docs/contracts/gitbook.md` §锚点策略 例外登记).
///
/// Each entry must document its source page when added:
/// - `"diao-shi-pxe-wen-ti"` → `"35.10.3"`: FreeBSD 中文书稿 PXE 调试小节旧 GitBook
///   锚点（见契约 `ANCHOR_ALIASES` 唯一例外项），旧链接不含数字编号无法按规则推导。
const ANCHOR_ALIASES: &[(&str, &str)] = &[("diao-shi-pxe-wen-ti", "35.10.3")];

/// Remap GitBook's numbered anchors onto the converter's explicit heading ids.
///
/// The book text links to `#id-23.3.16.-kuo-zhan-chi`, while the converter
/// writes Chinese explicit ids derived from the heading; the heading numbering
/// is the only thing both sides share.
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
            let whole = captures.get(0).expect("whole match");
            if is_protected(&ranges, whole.start(), whole.end()) {
                continue;
            }
            // Images and non-page resources keep their fragment (an SVG
            // symbol `#icon` or a PDF `#page=2` is not a heading anchor).
            if whole.start() > 0 && text.as_bytes()[whole.start() - 1] == b'!' {
                continue;
            }
            let raw_target = captures.get(1).map_or("", |m| m.as_str());
            let Some(hash) = raw_target.find('#') else {
                continue;
            };
            let target = &raw_target[..hash];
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
            let raw_fragment = &raw_target[hash + 1..];
            let fragment = decode_component(raw_fragment);
            let key = match fragment.strip_prefix("id-") {
                Some(rest) => rest.to_string(),
                None => fragment.clone(),
            };
            let mut candidates: Vec<String> = Vec::new();
            if let Some(captures) = anchor_dotted_regex().captures(&key)
                && let Some(value) = captures.get(1)
            {
                candidates.push(value.as_str().to_lowercase());
            }
            if let Some(captures) = anchor_compact_regex().captures(&key)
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

            let target_file = if target.is_empty() {
                file.clone()
            } else {
                let relative = decode_component(target.strip_prefix("@/").unwrap_or(target));
                root.join(relative)
            };
            let mut id = String::new();
            if let Some(map) = headings.get(&target_file) {
                for candidate in &candidates {
                    if let Some(hit) = map.get(candidate) {
                        id = hit.clone();
                        break;
                    }
                }
            }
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
            next.push_str(&text[last..whole.start()]);
            if id.is_empty() {
                report.unmatched += 1;
                if report.samples.len() < 10 {
                    let label = target_file
                        .strip_prefix(root)
                        .unwrap_or(&target_file)
                        .display()
                        .to_string()
                        .replace('\\', "/");
                    report.samples.push(format!("{label}#{fragment}"));
                }
                report.stripped += 1;
                // A cross-page anchor keeps its page link; a same-page anchor
                // falls back to the page top. Both beat a dead anchor.
                if target.is_empty() {
                    next.push_str("](#)");
                } else {
                    next.push_str(&format!("]({target})"));
                }
            } else {
                report.fixed += 1;
                next.push_str(&format!("]({target}#{id})"));
            }
            last = whole.end();
            changed = true;
        }
        if changed {
            next.push_str(&text[last..]);
            write(&file, &next)?;
        }
    }
    Ok(report)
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
            offset += line.len();
            if is_protected(&ranges, line_start, line_start + 1) {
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
                text = text[..whole.start()].trim().to_string();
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
        assert!(!is_protected(&ranges, line, line + 1), "{ranges:?}");
        let second = text.find("还有").expect("second line");
        assert!(!is_protected(&ranges, second, second + 1), "{ranges:?}");
        // A genuine indented code block after a paragraph is still protected.
        let code = "普通段落\n\n    let x = [a](b.md);\n";
        let ranges = protected_ranges(code);
        let pos = code.find("let x").expect("code");
        assert!(is_protected(&ranges, pos, pos + 1), "{ranges:?}");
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
