#![forbid(unsafe_code)]

//! CommonMark block boundaries derived from `pulldown-cmark` offset events.
//!
//! Every module in this crate that needs to know "is this line inside a fence",
//! "is this byte range code or front matter" or "where are the real links"
//! delegates here, so CommonMark's 0–3 leading-space fence rule, fence-length
//! closing rule, list-content indentation and tab expansion have a single
//! source of truth instead of four diverging `trim_start()` scanners.

use std::collections::BTreeSet;
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser};

/// Parser flags matching Zola's default CommonMark feature set.
pub(crate) fn markdown_options() -> Options {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_HEADING_ATTRIBUTES);
    options
}

/// Byte ranges of code blocks (fenced and indented, expanded back to the start
/// of their opening line so leading indentation is protected too) and inline
/// code spans (exact backtick-delimited spans). Ranges are sorted and merged so
/// they are strictly non-overlapping and monotonic.
pub(crate) fn code_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut raw: Vec<(usize, usize)> = Vec::new();
    for (event, range) in Parser::new_ext(text, markdown_options()).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_)) => {
                raw.push((line_start_of(text, range.start), range.end));
            }
            Event::Code(_) => {
                raw.push((range.start, range.end));
            }
            _ => {}
        }
    }
    normalize_ranges(raw)
}

/// Merge overlapping or touching `(start, end)` intervals into a sorted,
/// disjoint union.
pub(crate) fn normalize_ranges(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.retain(|(start, end)| start < end);
    ranges.sort_unstable_by_key(|(start, _)| *start);
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        if let Some(last) = out.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
            continue;
        }
        out.push((start, end));
    }
    out
}

/// Whether byte `offset` falls inside one of the sorted disjoint `ranges`.
pub(crate) fn offset_in_ranges(ranges: &[(usize, usize)], offset: usize) -> bool {
    let index = ranges.partition_point(|(_, end)| *end <= offset);
    ranges
        .get(index)
        .is_some_and(|(start, end)| offset >= *start && offset < *end)
}

/// Whether `[start, end)` intersects any of the sorted disjoint `ranges`.
pub(crate) fn range_intersects(ranges: &[(usize, usize)], start: usize, end: usize) -> bool {
    let index = ranges.partition_point(|(_, range_end)| *range_end <= start);
    ranges
        .get(index)
        .is_some_and(|(range_start, range_end)| start < *range_end && end > *range_start)
}

/// 1-based line numbers that belong to a fenced code block (opening fence,
/// body, and closing fence when present), as classified by CommonMark.
pub(crate) fn fenced_code_lines(text: &str) -> BTreeSet<usize> {
    let line_starts = line_starts(text);
    let mut lines = BTreeSet::new();
    for (event, range) in Parser::new_ext(text, markdown_options()).into_offset_iter() {
        if matches!(
            event,
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_)))
        ) {
            let last_byte = range.end.saturating_sub(1).max(range.start);
            let first_line = line_starts.partition_point(|&s| s <= range.start);
            let last_line = line_starts.partition_point(|&s| s <= last_byte);
            for line_no in first_line.max(1)..=last_line.max(first_line) {
                lines.insert(line_no);
            }
        }
    }
    lines
}

/// Byte range `(start_of_marker, end_of_line_without_cr)` for the opening
/// fence info string of each fenced code block, paired with the raw info text.
/// Only the info segment after the marker run is returned so callers replacing
/// it preserve the leading indentation and exact fence marker run.
pub(crate) fn fenced_info_spans(text: &str) -> Vec<(Range<usize>, &str)> {
    let mut spans = Vec::new();
    let bytes = text.as_bytes();
    for (event, range) in Parser::new_ext(text, markdown_options()).into_offset_iter() {
        let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) = event else {
            continue;
        };
        let marker_start = range.start.min(text.len());
        let marker = bytes.get(marker_start).copied().unwrap_or(b'`');
        let mut cursor = marker_start;
        while bytes.get(cursor) == Some(&marker) {
            cursor = cursor.saturating_add(1);
        }
        let line_end = text
            .get(cursor..)
            .and_then(|rest| rest.find('\n'))
            .map_or(text.len(), |rel| cursor.saturating_add(rel))
            .min(text.len());
        let trimmed_end =
            if line_end > cursor && bytes.get(line_end.saturating_sub(1)) == Some(&b'\r') {
                line_end.saturating_sub(1)
            } else {
                line_end
            };
        if cursor <= trimmed_end
            && text.is_char_boundary(cursor)
            && text.is_char_boundary(trimmed_end)
            && let Some(info) = text.get(cursor..trimmed_end)
        {
            spans.push((cursor..trimmed_end, info));
        }
    }
    spans
}

/// Byte offsets where each line begins, starting with `0`.
pub(crate) fn line_starts(text: &str) -> Vec<usize> {
    let capacity = text.len().div_euclid(32).saturating_add(2);
    let mut starts = Vec::with_capacity(capacity);
    starts.push(0);
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index.saturating_add(1));
        }
    }
    starts
}

/// 1-based line number containing byte `pos`.
pub(crate) fn line_number_at(line_starts: &[usize], pos: usize) -> usize {
    line_starts.partition_point(|&start| start <= pos).max(1)
}

fn line_start_of(text: &str, offset: usize) -> usize {
    text.get(..offset.min(text.len()))
        .and_then(|slice| slice.rfind('\n'))
        .map_or(0, |newline| newline.saturating_add(1))
}

/// Front matter block at the very start of `text` (`+++` TOML or leading
/// `---` followed by a YAML `key:` line), returned as a byte range.
pub(crate) fn front_matter_range(text: &str) -> Option<(usize, usize)> {
    let bom = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let body = text.get(bom.min(text.len())..)?;
    for delimiter in ["+++", "---"] {
        let Some(rest) = body.strip_prefix(delimiter) else {
            continue;
        };
        let Some(rest) = rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix('\n'))
        else {
            continue;
        };
        if delimiter == "---" {
            let first_line = rest.split_inclusive('\n').next().unwrap_or("");
            if !looks_like_yaml_key_line(first_line) {
                continue;
            }
        }
        let mut offset = text.len().saturating_sub(rest.len());
        for line in rest.split_inclusive('\n') {
            offset = offset.saturating_add(line.len());
            if line.trim_end_matches(['\r', '\n']) == delimiter {
                return Some((0, offset));
            }
        }
    }
    None
}

fn looks_like_yaml_key_line(line: &str) -> bool {
    let trimmed = line.trim_end_matches(['\r', '\n']).trim_start();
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

/// Whether the last fenced code block in `text` reaches EOF without a matching
/// CommonMark closing fence (same marker character, run length >= opener, only
/// trailing whitespace).
pub(crate) fn unclosed_fence(text: &str) -> bool {
    let mut last_range: Option<Range<usize>> = None;
    for (event, range) in Parser::new_ext(text, markdown_options()).into_offset_iter() {
        if matches!(
            event,
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_)))
        ) {
            last_range = Some(range);
        }
    }
    let Some(range) = last_range else {
        return false;
    };
    let bytes = text.as_bytes();
    let marker = bytes.get(range.start).copied().unwrap_or(b'`');
    let open_len = bytes
        .get(range.start.min(bytes.len())..)
        .unwrap_or(&[])
        .iter()
        .take_while(|&&b| b == marker)
        .count();
    let mut lines: Vec<&str> = text
        .get(range.clone())
        .unwrap_or("")
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .collect();
    if lines.len() < 2 {
        return true;
    }
    let last = lines.pop().unwrap_or("");
    let trimmed = last.trim_start();
    let close_len = trimmed.bytes().take_while(|&b| b == marker).count();
    let valid_close = close_len >= open_len
        && trimmed
            .get(close_len..)
            .is_some_and(|rest| rest.chars().all(char::is_whitespace));
    !valid_close
}

use pulldown_cmark::Tag;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_merge_overlap_and_are_monotonic() {
        let merged = normalize_ranges(vec![(10, 30), (5, 12), (30, 40), (60, 65)]);
        assert_eq!(merged, vec![(5, 40), (60, 65)]);
        assert!(offset_in_ranges(&merged, 5));
        assert!(offset_in_ranges(&merged, 39));
        assert!(!offset_in_ranges(&merged, 40));
        assert!(!offset_in_ranges(&merged, 50));
    }

    #[test]
    fn indented_fence_is_not_a_fence_in_commonmark() {
        // Four-space indented after a blank line is an indented code block,
        // and its inner ``` is content, not a fence.
        let text = "Paragraph.\n\n    ```\n    [not a link](x.md)\n\n[real](y.md)\n";
        let ranges = code_ranges(text);
        let real = text.find("[real]").expect("real link marker");
        assert!(!range_intersects(&ranges, real, real.saturating_add(6)));
        let fenced = fenced_code_lines(text);
        assert!(fenced.is_empty(), "indented block is not fenced");
    }

    #[test]
    fn front_matter_recognises_toml_yaml_and_skips_horizontal_rule() {
        let toml = "+++\ntitle = \"x\"\n+++\nbody\n";
        let (start, end) = front_matter_range(toml).expect("toml front matter");
        assert_eq!(toml.get(start..end), Some("+++\ntitle = \"x\"\n+++\n"));
        let yaml = "---\ntitle: x\n---\nbody\n";
        let (s2, e2) = front_matter_range(yaml).expect("yaml front matter");
        assert_eq!(yaml.get(s2..e2), Some("---\ntitle: x\n---\n"));
        assert!(
            front_matter_range("---\n\nparagraph\n").is_none(),
            "horizontal rule is not front matter"
        );
        assert!(
            front_matter_range("no front matter").is_none(),
            "plain text has no front matter"
        );
    }

    #[test]
    fn unclosed_fence_detects_open_blocks_and_accepts_closed_ones() {
        assert!(unclosed_fence("```sh\necho hi\n"));
        assert!(!unclosed_fence("```sh\necho hi\n```\n"));
        assert!(!unclosed_fence("plain text"));
        assert!(!unclosed_fence("````md\n```\n````\n"));
        assert!(unclosed_fence("```\n"));
    }

    #[test]
    fn fenced_code_lines_and_line_numbers_track_exact_offsets() {
        let text = "intro\n```sh\nbody\n```\nafter\n";
        let lines = fenced_code_lines(text);
        assert_eq!(lines.into_iter().collect::<Vec<_>>(), vec![2, 3, 4]);
        let starts = line_starts(text);
        assert_eq!(line_number_at(&starts, 0), 1);
        assert_eq!(
            line_number_at(&starts, text.find("body").expect("body marker")),
            3
        );
    }

    #[test]
    fn fence_allows_up_to_three_spaces_and_longer_close_rule() {
        let text = "   ````rust\n```\n# inside\n````\n\n## After\n";
        let lines = fenced_code_lines(text);
        assert_eq!(lines.iter().copied().collect::<Vec<_>>(), vec![1, 2, 3, 4]);
        let spans = fenced_info_spans(text);
        assert_eq!(spans.len(), 1);
        let Some((range, info)) = spans.first() else {
            panic!("expected one fenced info span");
        };
        assert_eq!(*info, "rust");
        assert_eq!(text.get(..range.start), Some("   ````"));
    }
}
