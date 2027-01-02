#![forbid(unsafe_code)]

//! Pure Markdown transforms for the build pipeline.
//!
//! The rules mirror `bin/gitbook2zola.ts` so generated pages keep the reference
//! site's URLs and heading anchors:
//!
//! * [`rewrite_headings`] numbers `1.2` pages the same way as the reference
//!   converter and writes an explicit `{#id}` for every heading.
//! * [`rewrite_markdown`] rewrites inline links, reference definitions and
//!   `src=`/`href=` attributes while skipping fences, indented code and inline
//!   code spans. The actual target decision is delegated to a
//!   [`TargetRewriter`], because it needs the book's file index and may copy an
//!   asset.
//!
//! Nothing here touches the filesystem, so the transforms are cheap to test.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use regex::{Captures, Regex};
use unicode_normalization::UnicodeNormalization;

use crate::parse::strip_inline_markdown;
use crate::resolve::is_safe_url_target;
use crate::syntax;

/// Outcome of rewriting one link target.
///
/// The three cases are the reference implementation's three return values:
/// a replacement string, the original target (kept verbatim) and `null`, which
/// degrades `[text](target)` into its link text. Images degrade to their alt
/// text because a broken `<img>` is worse than a missing picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rewrite {
    /// Replace the target with this value.
    Replace(String),
    /// Keep the original target.
    Keep,
    /// Drop the link/image and keep only its text.
    Degrade,
}

/// Decides whether one Markdown link target is rewritten.
pub trait TargetRewriter {
    /// Classify `raw_target`. `line` is the one-based line in the page body.
    fn rewrite(&mut self, raw_target: &str, is_image: bool, line: usize) -> Rewrite;

    /// Rewrite an `href` attribute inside a raw HTML tag. Zola resolves `@/…`
    /// only in Markdown link syntax, not in raw HTML, so implementations that
    /// emit Zola page keys must return a concrete URL here. The default keeps
    /// the Markdown behaviour for rewriters that do not distinguish contexts.
    fn rewrite_html_href(&mut self, raw_target: &str, line: usize) -> Rewrite {
        self.rewrite(raw_target, false, line)
    }
}

/// Split a Markdown document the way `markdown.split(/\r?\n/)` does: CRLF is
/// accepted, the line terminator is dropped, and a trailing newline yields a
/// final empty line.
fn split_lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
}

/// Slugify a heading with the reference site's rules.
///
/// NFKD normalization and removal of U+0300–U+036F combining marks come first,
/// then whitespace and the reference converter's punctuation set collapse into
/// single dashes. Leading/trailing dashes are trimmed, a leading ASCII digit is
/// prefixed with `_`, and the result is lowercased. CJK characters survive
/// unchanged.
#[must_use]
pub fn heading_slug(text: &str) -> String {
    let decomposed: String = text.nfkd().collect();
    let mut out = String::with_capacity(decomposed.len());
    let mut pending_dash = false;
    for character in decomposed.chars() {
        let code = u32::from(character);
        if (0x0300..=0x036f).contains(&code) || code < 0x20 {
            continue;
        }
        if is_slug_separator(character) {
            if !out.is_empty() {
                pending_dash = true;
            }
            continue;
        }
        if pending_dash {
            out.push('-');
            pending_dash = false;
        }
        out.push(character);
    }
    let mut slug = out.to_lowercase();
    if slug.starts_with(|character: char| character.is_ascii_digit()) {
        slug.insert(0, '_');
    }
    slug
}

fn is_slug_separator(character: char) -> bool {
    character.is_whitespace()
        || character == '\u{feff}'
        || matches!(
            character,
            '~' | '`'
                | '!'
                | '@'
                | '#'
                | '$'
                | '%'
                | '^'
                | '&'
                | '*'
                | '('
                | ')'
                | '-'
                | '_'
                | '+'
                | '='
                | '['
                | ']'
                | '{'
                | '}'
                | '|'
                | '\\'
                | ';'
                | ':'
                | '"'
                | '\''
                | '“'
                | '”'
                | '‘'
                | '’'
                | '<'
                | '>'
                | ','
                | '.'
                | '?'
                | '/'
        )
}

fn unique_slug(base: &str, seen: &mut BTreeMap<String, usize>) -> String {
    if base.is_empty() {
        return String::new();
    }
    let count = seen.get(base).copied().unwrap_or(0);
    seen.insert(base.to_string(), count.saturating_add(1));
    if count == 0 {
        base.to_string()
    } else {
        format!("{base}-{count}")
    }
}

/// Number headings and append explicit IDs.
///
/// H1s that start with `1.2` style numbering set the page prefix; following
/// H2–H6 headings become `1.2.1`, `1.2.1.1`, and so on. An H1 without a numeric
/// prefix disables numbering for the rest of the page, matching the reference
/// site. Fenced code is never touched.
#[must_use]
pub fn rewrite_headings(markdown: &str) -> String {
    let mut h1_prefix = String::new();
    let mut skip_numbering = false;
    let mut counters = [0usize; 7];
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut out: Vec<String> = Vec::new();
    let fenced_lines = syntax::fenced_code_lines(markdown);

    for (index, line) in split_lines(markdown).enumerate() {
        if fenced_lines.contains(&index.saturating_add(1)) {
            out.push(line.to_string());
            continue;
        }

        let Some(captures) = heading_regex().captures(line) else {
            out.push(line.to_string());
            continue;
        };
        let hashes = captures.get(1).map_or("", |m| m.as_str());
        let level = hashes.len();
        let mut text = captures
            .get(2)
            .map_or("", |m| m.as_str())
            .trim()
            .to_string();
        let mut explicit_id = String::new();
        let id_parts = explicit_id_regex().captures(&text).map(|id_captures| {
            (
                id_captures.get(1).map_or("", |m| m.as_str()).to_string(),
                id_captures.get(2).map_or("", |m| m.as_str()).to_string(),
            )
        });
        if let Some((id_text, id)) = id_parts {
            text = id_text;
            explicit_id = id;
        }

        if !explicit_id.is_empty() {
            let count = seen.get(&explicit_id).copied().unwrap_or(0);
            seen.insert(explicit_id.clone(), count.saturating_add(1));
        }
        let slug = if explicit_id.is_empty() {
            unique_slug(&heading_slug(&strip_inline_markdown(&text)), &mut seen)
        } else {
            explicit_id
        };

        if level == 1 {
            if let Some(prefix) = h1_number_regex().captures(&text) {
                h1_prefix = prefix.get(1).map_or("", |m| m.as_str()).to_string();
                skip_numbering = false;
                if let Some(tail_counters) = counters.get_mut(2..) {
                    tail_counters.fill(0);
                }
            } else {
                h1_prefix.clear();
                skip_numbering = true;
            }
            if slug.is_empty() {
                out.push(format!("{hashes} {text}"));
            } else {
                out.push(format!("{hashes} {text} {{#{slug}}}"));
            }
            continue;
        }

        let numbered = if !skip_numbering && !h1_prefix.is_empty() {
            if let Some(counter) = counters.get_mut(level) {
                *counter = counter.saturating_add(1);
            }
            for deeper in counters.iter_mut().skip(level.saturating_add(1)) {
                *deeper = 0;
            }
            let mut parts = vec![h1_prefix.clone()];
            for counter in counters.iter().take(level.saturating_add(1)).skip(2) {
                parts.push(counter.to_string());
            }
            format!("{} {text}", parts.join("."))
        } else {
            text
        };
        if slug.is_empty() {
            out.push(format!("{hashes} {numbered}"));
        } else {
            out.push(format!("{hashes} {numbered} {{#{slug}}}"));
        }
    }

    out.join("\n")
}

/// Return the text of the first level-1 heading outside fenced code.
///
/// Used for pages that SUMMARY.md does not list.
#[must_use]
pub fn first_heading(markdown: &str) -> String {
    let fenced_lines = syntax::fenced_code_lines(markdown);
    for (index, line) in split_lines(markdown).enumerate() {
        if fenced_lines.contains(&index.saturating_add(1)) {
            continue;
        }
        let Some(captures) = heading_regex().captures(line) else {
            continue;
        };
        if captures.get(1).map_or(0, |m| m.as_str().len()) != 1 {
            continue;
        }
        let mut text = captures.get(2).map_or("", |m| m.as_str()).trim();
        if let Some(id_captures) = explicit_id_regex().captures(text) {
            text = id_captures.get(1).map_or("", |m| m.as_str()).trim();
        }
        let text = strip_inline_markdown(text);
        if !text.is_empty() {
            return text;
        }
    }
    String::new()
}

/// Keep the fence's typed language as `label=` metadata for the theme's code
/// block tag.
///
/// Zola passes unknown key=value pairs through as `data-*` attributes; the
/// theme reads `data-label` and prints the original alias (`sh` instead of the
/// canonical `shellscript` grammar name).
#[must_use]
pub fn annotate_fence_language(info: &str) -> String {
    let trimmed = info.trim();
    if trimmed.is_empty() || trimmed.contains("label=") {
        return info.to_string();
    }
    let language = trimmed
        .split(|character: char| character.is_whitespace() || character == ',' || character == '{')
        .next()
        .unwrap_or("");
    if language.is_empty() {
        return info.to_string();
    }
    format!("{trimmed},label={language}")
}

/// Insert Zola's `<!-- more -->` summary divider after the first top-level
/// paragraph.
///
/// Zola only produces `page.summary` when the marker exists; the feed templates
/// then publish that summary instead of the whole rendered page. Pages without
/// any top-level paragraph (and pages that already contain a marker) are
/// returned unchanged.
#[must_use]
pub fn insert_summary_marker(markdown: &str) -> String {
    if has_summary_marker(markdown) {
        return markdown.to_string();
    }
    let mut depth = 0usize;
    let mut in_paragraph = false;
    for (event, range) in Parser::new_ext(markdown, syntax::markdown_options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Paragraph) if depth == 0 && !in_paragraph => {
                in_paragraph = true;
            }
            Event::End(TagEnd::Paragraph) if in_paragraph && depth == 0 => {
                let end = range.end.min(markdown.len());
                let before = markdown
                    .get(..end)
                    .unwrap_or(markdown)
                    .trim_end_matches(['\n', '\r']);
                let rest = markdown
                    .get(end..)
                    .unwrap_or("")
                    .trim_start_matches(['\n', '\r']);
                let capacity = markdown.len().saturating_add(24);
                let mut out = String::with_capacity(capacity);
                out.push_str(before);
                out.push_str("\n\n<!-- more -->");
                if rest.is_empty() {
                    out.push('\n');
                } else {
                    out.push_str("\n\n");
                    out.push_str(rest);
                }
                return out;
            }
            Event::Start(_) => depth = depth.saturating_add(1),
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    markdown.to_string()
}

fn has_summary_marker(markdown: &str) -> bool {
    let lower = markdown.to_ascii_lowercase();
    let compact: String = lower.chars().filter(|ch| !ch.is_whitespace()).collect();
    compact.contains("<!--more-->")
}

/// Rewrite links in a Markdown body.
///
/// Fenced blocks, indented code, and inline code spans are preserved verbatim.
/// `$$` math conversion mirrors the reference converter so display math keeps
/// rendering; math lines are never link-rewritten.
///
/// Indented code is told apart from list-item content the way CommonMark does:
/// a list marker fixes the content indent of its item, and a line indented
/// into that region belongs to the item however deep it is indented. An image
/// four spaces under a `1. ` item is therefore content, not code.
#[must_use]
pub fn rewrite_markdown(markdown: &str, rewriter: &mut dyn TargetRewriter) -> String {
    let code_ranges = syntax::code_ranges(markdown);
    let line_starts = syntax::line_starts(markdown);
    let mut edits: Vec<(std::ops::Range<usize>, String)> = fence_info_edits(markdown);

    // 1. Fence language labels on real CommonMark fenced openings only; the
    //    leading indentation and fence marker run stay byte-identical.
    // 2. Display math wrappers outside code, recording math spans so links
    //    inside them are left literal just like before.
    let math_ranges = math_wrapper_edits(markdown, &code_ranges, &mut edits);

    // 3. Inline links and images from pulldown-cmark source offsets.
    let links = collect_link_spans(markdown, &math_ranges);
    let outer_spans = apply_link_rewrites(markdown, &links, rewriter, &line_starts, &mut edits);

    // 4. Reference definition targets on non-code, non-link lines.
    reference_definition_edits(
        markdown,
        &code_ranges,
        &outer_spans,
        &math_ranges,
        &line_starts,
        rewriter,
        &mut edits,
    );

    // 5. Raw HTML tag attributes outside code and math.
    html_attribute_edits(
        markdown,
        &code_ranges,
        &math_ranges,
        &line_starts,
        rewriter,
        &mut edits,
    );

    apply_edits(markdown, edits)
}

fn fence_info_edits(markdown: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut edits = Vec::new();
    for (info_range, info) in syntax::fenced_info_spans(markdown) {
        let annotated = annotate_fence_language(info);
        if annotated != info {
            edits.push((info_range, annotated));
        }
    }
    edits
}

fn math_wrapper_edits(
    markdown: &str,
    code_ranges: &[(usize, usize)],
    edits: &mut Vec<(std::ops::Range<usize>, String)>,
) -> Vec<(usize, usize)> {
    let mut math_ranges: Vec<(usize, usize)> = Vec::new();
    let mut in_math = false;
    let mut math_start = 0usize;
    let mut ls = 0usize;
    for raw_line in markdown.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let line = line.strip_suffix('\r').unwrap_or(line);
        let le = ls.saturating_add(line.len());
        let next_ls = ls.saturating_add(raw_line.len());
        let in_code = offset_in_ranges_disjoint(code_ranges, ls);
        if in_math {
            if !in_code && math_block_regex().is_match(line) {
                edits.push((ls..le, "$$</div>".to_string()));
                math_ranges.push((math_start, le));
                in_math = false;
            }
        } else if !in_code {
            if let Some(captures) = math_single_line_regex().captures(line) {
                let inner = captures.get(1).map_or("", |m| m.as_str());
                edits.push((
                    ls..le,
                    format!("<div class=\"math math-display\">$$ {inner} $$</div>"),
                ));
            } else if math_block_regex().is_match(line) {
                edits.push((ls..le, "<div class=\"math math-display\">$$".to_string()));
                in_math = true;
                math_start = ls;
            }
        }
        ls = next_ls;
    }
    if in_math {
        math_ranges.push((math_start, markdown.len()));
        edits.push((markdown.len()..markdown.len(), "$$</div>".to_string()));
    }
    syntax::normalize_ranges(math_ranges)
}

fn collect_link_spans(markdown: &str, math_ranges: &[(usize, usize)]) -> Vec<LinkSpan> {
    let mut links: Vec<LinkSpan> = Vec::new();
    for (event, range) in Parser::new_ext(markdown, syntax::markdown_options()).into_offset_iter() {
        let (is_image, link_type) = match event {
            Event::Start(Tag::Link { link_type, .. }) => (false, link_type),
            Event::Start(Tag::Image { link_type, .. }) => (true, link_type),
            _ => continue,
        };
        // Parser events never emit a Link inside code, but a link or image
        // label may legitimately contain inline code (`[`zfs`](./b.md)` or
        // `![alt `x`](img.png)`): only math spans suppress link rewriting.
        if link_type != LinkType::Inline
            || syntax::range_intersects(math_ranges, range.start, range.end)
        {
            continue;
        }
        if let Some(link) = link_span_from_source(markdown, range, is_image) {
            links.push(link);
        }
    }
    links.sort_by(|a, b| {
        a.outer
            .start
            .cmp(&b.outer.start)
            .then(b.outer.end.cmp(&a.outer.end))
    });
    links
}

fn apply_link_rewrites(
    markdown: &str,
    links: &[LinkSpan],
    rewriter: &mut dyn TargetRewriter,
    line_starts: &[usize],
    edits: &mut Vec<(std::ops::Range<usize>, String)>,
) -> Vec<(usize, usize)> {
    let mut skip_until = 0usize;
    let mut outer_spans: Vec<(usize, usize)> = Vec::new();
    for link in links {
        if link.outer.start < skip_until {
            continue;
        }
        skip_until = link.outer.end;
        outer_spans.push((link.outer.start, link.outer.end));
        let line_no = syntax::line_number_at(line_starts, link.outer.start);
        let label_start = link.outer.start.saturating_add(link.label.start);
        let label_end = link.outer.start.saturating_add(link.label.end);
        let label_abs = label_start..label_end;
        let Some(label_text) = markdown.get(label_abs.clone()) else {
            continue;
        };
        let rendered_label =
            render_label_images(label_text, label_abs.start, links, rewriter, line_starts);
        let outcome = rewriter.rewrite(link.target(markdown), link.is_image, line_no);
        match outcome {
            Rewrite::Keep => {
                if let Some(rendered) = rendered_label {
                    edits.push((label_abs, rendered));
                }
            }
            Rewrite::Replace(target) => {
                if let Some(rendered) = rendered_label {
                    edits.push((label_abs, rendered));
                }
                let dest_start = link.outer.start.saturating_add(link.dest.start);
                let dest_end = link.outer.start.saturating_add(link.dest.end);
                let mut rendered_target = String::new();
                push_target(&mut rendered_target, &target, link.angle);
                edits.push((dest_start..dest_end, rendered_target));
            }
            Rewrite::Degrade => {
                let replacement = rendered_label.unwrap_or_else(|| label_text.to_string());
                edits.push((link.outer.clone(), replacement));
            }
        }
    }
    outer_spans
}

fn reference_definition_edits(
    markdown: &str,
    code_ranges: &[(usize, usize)],
    outer_spans: &[(usize, usize)],
    math_ranges: &[(usize, usize)],
    line_starts: &[usize],
    rewriter: &mut dyn TargetRewriter,
    edits: &mut Vec<(std::ops::Range<usize>, String)>,
) {
    let mut ls = 0usize;
    for raw_line in markdown.split_inclusive('\n') {
        let next_ls = ls.saturating_add(raw_line.len());
        if !syntax::range_intersects(code_ranges, ls, next_ls)
            && !syntax::range_intersects(outer_spans, ls, next_ls)
            && !syntax::offset_in_ranges(math_ranges, ls)
            && let Some(captures) =
                reference_definition_regex().captures(raw_line.trim_end_matches(['\r', '\n']))
            && let Some(target) = captures.get(2)
        {
            let start = ls.saturating_add(target.start());
            let end = ls.saturating_add(target.end());
            if let Rewrite::Replace(rewritten) = rewriter.rewrite(
                target.as_str(),
                false,
                syntax::line_number_at(line_starts, ls),
            ) {
                edits.push((start..end, rewritten));
            }
        }
        ls = next_ls;
    }
}

fn html_attribute_edits(
    markdown: &str,
    code_ranges: &[(usize, usize)],
    math_ranges: &[(usize, usize)],
    line_starts: &[usize],
    rewriter: &mut dyn TargetRewriter,
    edits: &mut Vec<(std::ops::Range<usize>, String)>,
) {
    for (event, range) in Parser::new_ext(markdown, syntax::markdown_options()).into_offset_iter() {
        if !matches!(event, Event::Html(_) | Event::InlineHtml(_))
            || syntax::range_intersects(code_ranges, range.start, range.end)
            || syntax::range_intersects(math_ranges, range.start, range.end)
        {
            continue;
        }
        let Some(fragment) = markdown.get(range.clone()) else {
            continue;
        };
        let mut cursor = 0usize;
        let fb = fragment.as_bytes();
        while let Some(&byte) = fb.get(cursor) {
            if byte == b'<'
                && fb
                    .get(cursor.saturating_add(1))
                    .is_some_and(u8::is_ascii_alphabetic)
            {
                let end = find_tag_end(fb, cursor);
                if end > cursor
                    && end <= fragment.len()
                    && fb.get(end.saturating_sub(1)) == Some(&b'>')
                    && let Some(tag) = fragment.get(cursor..end)
                {
                    let line_no =
                        syntax::line_number_at(line_starts, range.start.saturating_add(cursor));
                    let rewritten = rewrite_html_tag(tag, line_no, rewriter);
                    if rewritten != tag {
                        let edit_start = range.start.saturating_add(cursor);
                        let edit_end = range.start.saturating_add(end);
                        edits.push((edit_start..edit_end, rewritten));
                    }
                    cursor = end;
                    continue;
                }
            }
            cursor = cursor.saturating_add(1);
        }
    }
}

fn offset_in_ranges_disjoint(ranges: &[(usize, usize)], offset: usize) -> bool {
    syntax::offset_in_ranges(ranges, offset)
}

struct LinkSpan {
    outer: std::ops::Range<usize>,
    label: std::ops::Range<usize>,
    dest: std::ops::Range<usize>,
    is_image: bool,
    angle: bool,
}

impl LinkSpan {
    fn target<'a>(&self, markdown: &'a str) -> &'a str {
        let start = self.outer.start.saturating_add(self.dest.start);
        let end = self.outer.start.saturating_add(self.dest.end);
        // Offsets come from `pulldown-cmark` and are checked by
        // `link_span_from_source`; an unexpected range degrades to no target.
        let raw = markdown.get(start..end).unwrap_or("");
        if self.angle {
            raw.strip_prefix('<')
                .and_then(|s| s.strip_suffix('>'))
                .unwrap_or(raw)
        } else {
            raw
        }
    }
}

/// Extract label and destination byte ranges (relative to `range`) from a
/// pulldown-cmark-verified inline link/image span, preserving exact source
/// spacing and title quoting.
fn link_span_from_source(
    markdown: &str,
    range: std::ops::Range<usize>,
    is_image: bool,
) -> Option<LinkSpan> {
    let slice = markdown.get(range.clone())?;
    let bytes = slice.as_bytes();
    let label_open: usize = if is_image { 2 } else { 1 };
    if bytes.len() < label_open.saturating_add(3) {
        return None;
    }
    let label_close = find_label_close(bytes, label_open)?;
    let cursor = label_close.saturating_add(1);
    let (dest_start, dest_end, angle) = inline_destination_span(bytes, cursor)?;
    Some(LinkSpan {
        outer: range,
        label: label_open..label_close,
        dest: dest_start..dest_end,
        is_image,
        angle,
    })
}

fn find_label_close(bytes: &[u8], start: usize) -> Option<usize> {
    let mut pos = start;
    let mut depth = 1usize;
    loop {
        let byte = *bytes.get(pos)?;
        match byte {
            b'\\' if pos.saturating_add(1) < bytes.len() => pos = pos.saturating_add(2),
            b'`' => {
                let run = bytes.get(pos..)?.iter().take_while(|&&b| b == b'`').count();
                pos = pos.saturating_add(run);
                while let Some(&current) = bytes.get(pos) {
                    if current == b'`' {
                        let found = bytes
                            .get(pos..)
                            .map_or(0, |rest| rest.iter().take_while(|&&b| b == b'`').count());
                        pos = pos.saturating_add(found);
                        if found == run {
                            break;
                        }
                    } else {
                        pos = pos.saturating_add(1);
                    }
                }
            }
            b'[' => {
                depth = depth.saturating_add(1);
                pos = pos.saturating_add(1);
            }
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(pos);
                }
                pos = pos.saturating_add(1);
            }
            _ => pos = pos.saturating_add(1),
        }
    }
}

fn inline_destination_span(bytes: &[u8], mut cursor: usize) -> Option<(usize, usize, bool)> {
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor = cursor.saturating_add(1);
    }
    if bytes.get(cursor) != Some(&b'(') {
        return None;
    }
    cursor = cursor.saturating_add(1);
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor = cursor.saturating_add(1);
    }
    if bytes.get(cursor) == Some(&b'<') {
        let inner_start = cursor.saturating_add(1);
        let mut p = inner_start;
        while let Some(&byte) = bytes.get(p) {
            if byte == b'\\' && p.saturating_add(1) < bytes.len() {
                p = p.saturating_add(2);
                continue;
            }
            if byte == b'>' {
                break;
            }
            p = p.saturating_add(1);
        }
        if p >= bytes.len() {
            return None;
        }
        Some((cursor, p.saturating_add(1), true))
    } else {
        let start = cursor;
        let mut paren_depth = 0usize;
        while let Some(&byte) = bytes.get(cursor) {
            match byte {
                b'\\' if cursor.saturating_add(1) < bytes.len() => {
                    cursor = cursor.saturating_add(2);
                }
                b'(' => {
                    paren_depth = paren_depth.saturating_add(1);
                    cursor = cursor.saturating_add(1);
                }
                b')' => {
                    if paren_depth == 0 {
                        break;
                    }
                    paren_depth = paren_depth.saturating_sub(1);
                    cursor = cursor.saturating_add(1);
                }
                b if b.is_ascii_whitespace() && paren_depth == 0 => break,
                _ => cursor = cursor.saturating_add(1),
            }
        }
        Some((start, cursor, false))
    }
}

fn render_label_images(
    label_text: &str,
    label_abs_start: usize,
    links: &[LinkSpan],
    rewriter: &mut dyn TargetRewriter,
    line_starts: &[usize],
) -> Option<String> {
    let label_abs_end = label_abs_start.saturating_add(label_text.len());
    let mut inner: Vec<&LinkSpan> = links
        .iter()
        .filter(|link| {
            link.is_image && link.outer.start >= label_abs_start && link.outer.end <= label_abs_end
        })
        .collect();
    if inner.is_empty() {
        return None;
    }
    inner.sort_by_key(|link| link.outer.start);
    let mut edits = Vec::new();
    for image in inner {
        let target = markdown_source_slice(label_text, label_abs_start, image);
        let line_no = syntax::line_number_at(line_starts, image.outer.start);
        match rewriter.rewrite(target, true, line_no) {
            Rewrite::Keep => {}
            Rewrite::Replace(next) => {
                let mut rendered = String::new();
                push_target(&mut rendered, &next, image.angle);
                let rel_start = image
                    .outer
                    .start
                    .saturating_add(image.dest.start)
                    .saturating_sub(label_abs_start);
                let rel_end = image
                    .outer
                    .start
                    .saturating_add(image.dest.end)
                    .saturating_sub(label_abs_start);
                edits.push((rel_start..rel_end, rendered));
            }
            Rewrite::Degrade => {
                let rel_start = image
                    .outer
                    .start
                    .saturating_add(image.label.start)
                    .saturating_sub(label_abs_start);
                let rel_end = image
                    .outer
                    .start
                    .saturating_add(image.label.end)
                    .saturating_sub(label_abs_start);
                // The image lies inside the label by construction above.
                let Some(label) = label_text.get(rel_start..rel_end) else {
                    continue;
                };
                let rel_outer_start = image.outer.start.saturating_sub(label_abs_start);
                let rel_outer_end = image.outer.end.saturating_sub(label_abs_start);
                edits.push((rel_outer_start..rel_outer_end, label.to_string()));
            }
        }
    }
    Some(apply_edits(label_text, edits))
}

fn markdown_source_slice<'a>(
    label_text: &'a str,
    label_abs_start: usize,
    image: &LinkSpan,
) -> &'a str {
    let rel_start = image
        .outer
        .start
        .saturating_add(image.dest.start)
        .saturating_sub(label_abs_start);
    let rel_end = image
        .outer
        .start
        .saturating_add(image.dest.end)
        .saturating_sub(label_abs_start);
    // The destination lies inside the label by construction of the caller.
    let raw = label_text.get(rel_start..rel_end).unwrap_or("");
    if image.angle {
        raw.strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
            .unwrap_or(raw)
    } else {
        raw
    }
}

fn apply_edits(text: &str, mut edits: Vec<(std::ops::Range<usize>, String)>) -> String {
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for (range, replacement) in edits {
        if range.start < cursor
            || range.end > text.len()
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
        {
            continue;
        }
        let Some(prefix) = text.get(cursor..range.start) else {
            continue;
        };
        out.push_str(prefix);
        out.push_str(&replacement);
        cursor = range.end;
    }
    if let Some(tail) = text.get(cursor..) {
        out.push_str(tail);
    }
    out
}

fn push_target(out: &mut String, target: &str, angle: bool) {
    if angle {
        out.push('<');
        out.push_str(target);
        out.push('>');
    } else {
        out.push_str(target);
    }
}

fn rewrite_html_tag(tag: &str, line_number: usize, rewriter: &mut dyn TargetRewriter) -> String {
    html_attribute_regex()
        .replace_all(tag, |attributes: &Captures<'_>| {
            let whole = attributes.get(0).map_or("", |m| m.as_str());
            let attribute = attributes.get(1).map_or("", |m| m.as_str());
            let double = attributes.get(2);
            let single = attributes.get(3);
            let bare = attributes.get(4);
            let target = double.or(single).or(bare).map_or("", |m| m.as_str()).trim();
            if target.is_empty()
                || target.starts_with("http://")
                || target.starts_with("https://")
                || target.starts_with("//")
                || target.starts_with('#')
                || target.starts_with("mailto:")
            {
                return whole.to_string();
            }
            let quote = if double.is_some() {
                "\""
            } else if single.is_some() {
                "'"
            } else {
                "\""
            };
            let is_image = attribute.eq_ignore_ascii_case("src");
            let outcome = if attribute.eq_ignore_ascii_case("href") {
                rewriter.rewrite_html_href(target, line_number)
            } else {
                rewriter.rewrite(target, is_image, line_number)
            };
            match outcome {
                Rewrite::Replace(rewritten) => format!("{attribute}={quote}{rewritten}{quote}"),
                Rewrite::Keep | Rewrite::Degrade => whole.to_string(),
            }
        })
        .into_owned()
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn heading_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(#{1,6})\s+(.*)$").expect("heading regex is valid"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn explicit_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(.*?)\s*\{#([^}]+)\}\s*$").expect("explicit id regex is valid"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn h1_number_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([0-9]+\.[0-9]+)\s+").expect("h1 number regex is valid"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn math_single_line_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*\$\$(.+?)\$\$\s*$").expect("single line math regex is valid")
    })
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn math_block_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*\$\$\s*$").expect("math block regex is valid"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn reference_definition_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(\s*\[[^\]]+\]:\s*)(\S+)(.*)$").expect("reference regex is valid")
    })
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn html_attribute_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)\b(src|href)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
            .expect("html attribute regex is valid")
    })
}

/// Explicit heading IDs written by [`rewrite_headings`].
///
/// Used by the build stage to validate cross-page `page.md#anchor` links
/// (`GB003`) without re-parsing Markdown with a full AST.
#[must_use]
pub fn heading_ids(markdown: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    let fenced_lines = syntax::fenced_code_lines(markdown);

    for (index, line) in markdown.lines().enumerate() {
        if fenced_lines.contains(&index.saturating_add(1)) {
            continue;
        }
        let Some(captures) = heading_regex().captures(line) else {
            continue;
        };
        let text = captures.get(2).map_or("", |m| m.as_str());
        if let Some(id) = explicit_id_regex().captures(text)
            && let Some(id) = id.get(2)
        {
            ids.insert(id.as_str().to_string());
        }
    }
    ids
}

/// Anchors used by internal links: `(None, id)` for `#id`, and
/// `(Some("other.md"), id)` for `@/other.md#id`.
///
/// Fenced blocks and inline code are skipped; external links, images without an
/// internal target, and links without an anchor are ignored.
#[must_use]
pub fn internal_link_anchors(markdown: &str) -> Vec<(Option<String>, String)> {
    let mut anchors = Vec::new();
    let fenced_lines = syntax::fenced_code_lines(markdown);

    for (index, line) in markdown.lines().enumerate() {
        if fenced_lines.contains(&index.saturating_add(1)) {
            continue;
        }

        let line = inline_code_regex().replace_all(line, "");
        for captures in link_anchor_regex().captures_iter(&line) {
            let target = captures.get(1).map_or("", |m| m.as_str());
            let anchor = captures.get(2).map_or("", |m| m.as_str());
            if anchor.is_empty() {
                continue;
            }
            if target.is_empty() {
                anchors.push((None, anchor.to_string()));
            } else if let Some(key) = target.strip_prefix("@/") {
                anchors.push((Some(key.to_string()), anchor.to_string()));
            }
        }
    }
    anchors
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn inline_code_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"`[^`]*`").expect("inline code regex is valid"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn link_anchor_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\]\(([^)\s#]*)#([^)\s]+)\)").expect("link anchor regex is valid")
    })
}

/// Sanitize raw HTML in a Markdown body before link rewriting.
///
/// The Markdown block/inline structure is taken from `pulldown-cmark`, so
/// fenced/indented code, list content, inline code spans and HTML blocks are
/// classified the same way the renderer (Zola) classifies them. Only
/// `Event::Html` / `Event::InlineHtml` ranges are rewritten, with the custom
/// allowlist from docs/contracts/gitbook.md: disallowed tags and attributes
/// are dropped while text is kept, URL attributes must pass the shared
/// scheme allowlist, and HTML entities in attribute values are decoded before
/// validation and escaped again on output (fail closed on unknown entities).
#[must_use]
pub fn sanitize_raw_html(markdown: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_HEADING_ATTRIBUTES);

    let mut out = String::with_capacity(markdown.len());
    let mut cursor = 0usize;
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        if !matches!(event, Event::Html(_) | Event::InlineHtml(_)) || range.start < cursor {
            continue;
        }
        let Some(prefix) = markdown.get(cursor..range.start) else {
            continue;
        };
        out.push_str(prefix);
        if let Some(fragment) = markdown.get(range.clone()) {
            out.push_str(&sanitize_html_fragment(fragment));
        }
        cursor = range.end;
    }
    if let Some(tail) = markdown.get(cursor..) {
        out.push_str(tail);
    }
    out
}

#[derive(Debug)]
enum TagOutcome {
    Keep(String),
    Drop,
    NotATag,
}

fn tag_allowed(name: &str) -> bool {
    matches!(
        name,
        "a" | "abbr"
            | "b"
            | "blockquote"
            | "br"
            | "code"
            | "dd"
            | "del"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "em"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "hr"
            | "i"
            | "img"
            | "kbd"
            | "li"
            | "mark"
            | "ol"
            | "p"
            | "pre"
            | "s"
            | "small"
            | "span"
            | "strong"
            | "sub"
            | "summary"
            | "sup"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "u"
            | "ul"
    )
}

fn is_void_tag(name: &str) -> bool {
    matches!(name, "br" | "hr" | "img")
}

fn attribute_allowed(tag: &str, attr: &str) -> bool {
    match attr {
        "title" | "lang" | "dir" | "href" | "src" | "alt" | "width" | "height" | "colspan"
        | "rowspan" | "start" => true,
        "align" => matches!(
            tag,
            "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th"
        ),
        _ => false,
    }
}

fn escape_html_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

fn decode_html_entities(value: &str) -> String {
    if !value.contains('&') {
        return value.to_string();
    }
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut i = 0usize;
    while let Some(&byte) = bytes.get(i) {
        if byte != b'&' {
            let Some(ch) = value.get(i..).and_then(|rest| rest.chars().next()) else {
                break;
            };
            out.push(ch);
            i = i.saturating_add(ch.len_utf8());
            continue;
        }
        let Some(rest) = value.get(i..) else {
            break;
        };
        let Some(rel) = rest.find(';') else {
            out.push('&');
            i = i.saturating_add(1);
            continue;
        };
        if rel > 32 {
            out.push('&');
            i = i.saturating_add(1);
            continue;
        }
        let Some(entity) = rest.get(1..rel) else {
            out.push('&');
            i = i.saturating_add(1);
            continue;
        };
        let decoded = if let Some(hex) = entity
            .strip_prefix("#x")
            .or_else(|| entity.strip_prefix("#X"))
        {
            u32::from_str_radix(hex, 16)
                .ok()
                .and_then(char::from_u32)
                .filter(|&c| c != '\0')
        } else if let Some(dec) = entity.strip_prefix('#') {
            dec.parse::<u32>()
                .ok()
                .and_then(char::from_u32)
                .filter(|&c| c != '\0')
        } else {
            match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "colon" => Some(':'),
                "Tab" => Some('\t'),
                "NewLine" => Some('\n'),
                "nbsp" => Some('\u{a0}'),
                "sol" => Some('/'),
                "bsol" => Some('\\'),
                "lpar" => Some('('),
                "rpar" => Some(')'),
                "semi" => Some(';'),
                "comma" => Some(','),
                "period" => Some('.'),
                "copy" => Some('©'),
                "reg" => Some('®'),
                "hellip" => Some('…'),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                _ => None,
            }
        };
        if let Some(ch) = decoded {
            out.push(ch);
            i = i.saturating_add(rel).saturating_add(1);
        } else {
            // Unknown or invalid entity (`Tom & Jerry;`, `&bogus;`):
            // keep the literal `&` rather than dropping the whole
            // attribute. Callers re-escape it once via `escape_html_attr`,
            // so browsers decode back to the exact literal text and never
            // see a hidden scheme.
            out.push('&');
            i = i.saturating_add(1);
        }
    }
    out
}

fn ascii_attr_name_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'.' | b'-')
}

fn sanitize_html_fragment(fragment: &str) -> String {
    let bytes = fragment.as_bytes();
    let mut out = String::with_capacity(fragment.len());
    let mut i = 0usize;
    while let Some(&byte) = bytes.get(i) {
        let Some(rest) = fragment.get(i..) else {
            break;
        };
        if byte != b'<' {
            let Some(ch) = rest.chars().next() else {
                break;
            };
            out.push(ch);
            i = i.saturating_add(ch.len_utf8());
            continue;
        }
        if rest.starts_with("<!--") {
            let end = fragment
                .get(i.saturating_add(4)..)
                .and_then(|after| after.find("-->"))
                .map_or(fragment.len(), |rel| {
                    i.saturating_add(4).saturating_add(rel).saturating_add(3)
                });
            append_newlines(fragment, i, end, &mut out);
            i = end;
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            let end = fragment
                .get(i.saturating_add(9)..)
                .and_then(|after| after.find("]]>"))
                .map_or(fragment.len(), |rel| {
                    i.saturating_add(9).saturating_add(rel).saturating_add(3)
                });
            append_newlines(fragment, i, end, &mut out);
            i = end;
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            let end = rest.find('>').map_or(fragment.len(), |rel| {
                i.saturating_add(rel).saturating_add(1)
            });
            append_newlines(fragment, i, end, &mut out);
            i = end;
            continue;
        }
        let next = bytes.get(i.saturating_add(1)).copied().unwrap_or(0);
        let starts_tag = next.is_ascii_alphabetic()
            || (next == b'/'
                && bytes
                    .get(i.saturating_add(2))
                    .is_some_and(u8::is_ascii_alphabetic));
        if !starts_tag {
            out.push_str("&lt;");
            i = i.saturating_add(1);
            continue;
        }
        let (outcome, end) = sanitize_tag_at(fragment, i);
        if let TagOutcome::Keep(tag) = outcome {
            out.push_str(&tag);
        }
        append_newlines(fragment, i, end, &mut out);
        i = end;
    }
    out
}

fn append_newlines(fragment: &str, start: usize, end: usize, out: &mut String) {
    let end = end.min(fragment.len());
    let start = start.min(end);
    if let Some(slice) = fragment.get(start..end) {
        for ch in slice.chars() {
            if ch == '\n' {
                out.push('\n');
            }
        }
    }
}

// Parse one tag beginning at `start` (which points at '<'), returning the
// outcome and the byte index just past it (or `fragment.len()` on malformed
// input). Any malformed tag is dropped together with its attributes so a
// malformed token can never smuggle an event handler through.
fn sanitize_tag_at(fragment: &str, start: usize) -> (TagOutcome, usize) {
    let bytes = fragment.as_bytes();
    let len = bytes.len();
    let mut i = start.saturating_add(1);
    let mut closing = false;
    if bytes.get(i) == Some(&b'/') {
        closing = true;
        i = i.saturating_add(1);
    }
    let name_start = i;
    if !bytes.get(i).is_some_and(u8::is_ascii_alphabetic) {
        return (TagOutcome::NotATag, start.saturating_add(1));
    }
    while bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-')
    {
        i = i.saturating_add(1);
    }
    let Some(name_slice) = fragment.get(name_start..i) else {
        return (TagOutcome::Drop, len);
    };
    let name = name_slice.to_ascii_lowercase();
    if closing {
        return closing_tag_outcome(bytes, &name, i);
    }
    if !tag_allowed(&name) {
        return (TagOutcome::Drop, find_tag_end(bytes, i));
    }
    let mut attrs: Vec<(String, String)> = Vec::new();
    loop {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i = i.saturating_add(1);
        }
        match bytes.get(i) {
            Some(b'>') => return (render_open_tag(&name, &attrs), i.saturating_add(1)),
            Some(b'/') if bytes.get(i.saturating_add(1)) == Some(&b'>') => {
                return (render_open_tag(&name, &attrs), i.saturating_add(2));
            }
            Some(b'/')
                if bytes
                    .get(i.saturating_add(1))
                    .is_some_and(u8::is_ascii_whitespace) =>
            {
                return (TagOutcome::Drop, find_tag_end(bytes, i));
            }
            Some(_) => {}
            None => return (TagOutcome::Drop, len),
        }
        let attr_start = i;
        if !bytes
            .get(i)
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_' || *b == b':')
        {
            return (TagOutcome::Drop, find_gt(bytes, i));
        }
        while bytes.get(i).is_some_and(|b| ascii_attr_name_char(*b)) {
            i = i.saturating_add(1);
        }
        let Some(attr_slice) = fragment.get(attr_start..i) else {
            return (TagOutcome::Drop, len);
        };
        let attr_lower = attr_slice.to_ascii_lowercase();
        if bytes
            .get(i)
            .is_some_and(|b| !b.is_ascii_whitespace() && *b != b'=' && *b != b'>' && *b != b'/')
        {
            return (TagOutcome::Drop, find_gt(bytes, i));
        }
        let ParsedAttrValue {
            value: raw_range,
            next,
        } = match parse_attr_value(fragment, bytes, i) {
            Ok(parsed) => parsed,
            Err(failure) => return failure,
        };
        i = next;
        if let Some((raw_start, raw_end)) = raw_range
            && attribute_allowed(&name, &attr_lower)
            && let Some(raw) = fragment.get(raw_start..raw_end)
        {
            let decoded = decode_html_entities(raw);
            if matches!(attr_lower.as_str(), "href" | "src") && !is_safe_url_target(&decoded) {
                continue;
            }
            if !attrs.iter().any(|(existing, _)| existing == &attr_lower) {
                attrs.push((attr_lower, decoded));
            }
        }
    }
}

fn closing_tag_outcome(bytes: &[u8], name: &str, start: usize) -> (TagOutcome, usize) {
    let mut i = start;
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i = i.saturating_add(1);
    }
    if bytes.get(i) == Some(&b'>') {
        let outcome = if tag_allowed(name) && !is_void_tag(name) {
            TagOutcome::Keep(format!("</{name}>"))
        } else {
            TagOutcome::Drop
        };
        return (outcome, i.saturating_add(1));
    }
    (TagOutcome::Drop, find_gt(bytes, i))
}

struct ParsedAttrValue {
    value: Option<(usize, usize)>,
    next: usize,
}

fn parse_attr_value(
    fragment: &str,
    bytes: &[u8],
    start: usize,
) -> Result<ParsedAttrValue, (TagOutcome, usize)> {
    let mut i = start;
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i = i.saturating_add(1);
    }
    if bytes.get(i) != Some(&b'=') {
        return Ok(ParsedAttrValue {
            value: None,
            next: i,
        });
    }
    i = i.saturating_add(1);
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i = i.saturating_add(1);
    }
    match bytes.get(i) {
        Some(&quote @ (b'"' | b'\'')) => {
            let value_start = i.saturating_add(1);
            let mut j = value_start;
            while bytes.get(j).is_some_and(|b| *b != quote) {
                j = j.saturating_add(1);
            }
            if bytes.get(j).is_none() || fragment.get(value_start..j).is_none() {
                return Err((TagOutcome::Drop, bytes.len()));
            }
            Ok(ParsedAttrValue {
                value: Some((value_start, j)),
                next: j.saturating_add(1),
            })
        }
        Some(_) => {
            let value_start = i;
            while bytes
                .get(i)
                .is_some_and(|b| !b.is_ascii_whitespace() && *b != b'>')
            {
                i = i.saturating_add(1);
            }
            if fragment.get(value_start..i).is_none() {
                return Err((TagOutcome::Drop, bytes.len()));
            }
            Ok(ParsedAttrValue {
                value: Some((value_start, i)),
                next: i,
            })
        }
        None => Err((TagOutcome::Drop, bytes.len())),
    }
}

fn render_open_tag(name: &str, attrs: &[(String, String)]) -> TagOutcome {
    let mut out = format!("<{name}");
    for (attr, value) in attrs {
        out.push(' ');
        out.push_str(attr);
        out.push_str("=\"");
        out.push_str(&escape_html_attr(value));
        out.push('"');
    }
    out.push('>');
    TagOutcome::Keep(out)
}

fn find_gt(bytes: &[u8], start: usize) -> usize {
    match bytes
        .get(start.min(bytes.len())..)
        .unwrap_or(&[])
        .iter()
        .position(|b| *b == b'>')
    {
        Some(rel) => start.saturating_add(rel).saturating_add(1),
        None => bytes.len(),
    }
}

fn find_tag_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    let mut quote: Option<u8> = None;
    let mut after_eq = false;
    while let Some(&b) = bytes.get(i) {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'>' {
            return i.saturating_add(1);
        } else if b == b'=' {
            after_eq = true;
        } else if after_eq && (b == b'"' || b == b'\'') {
            quote = Some(b);
            after_eq = false;
        } else if b != b' ' && b != b'\t' {
            after_eq = false;
        }
        i = i.saturating_add(1);
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct KeepTargets;

    impl TargetRewriter for KeepTargets {
        fn rewrite(&mut self, _target: &str, _is_image: bool, _line: usize) -> Rewrite {
            Rewrite::Keep
        }
    }

    fn unchanged(markdown: &str) -> String {
        rewrite_markdown(markdown, &mut KeepTargets)
    }

    #[test]
    fn slug_keeps_cjk_and_removes_punctuation() {
        assert_eq!(heading_slug("基本认证"), "基本认证");
        assert_eq!(heading_slug("Hello, World!"), "hello-world");
        assert_eq!(heading_slug("1.2 Intro"), "_1-2-intro");
        assert_eq!(heading_slug("A  --  B"), "a-b");
        assert_eq!(heading_slug("“引号”与（括号）"), "引号-与-括号");
        assert_eq!(heading_slug("Café"), "cafe");
    }

    #[test]
    fn headings_get_numbered_and_explicit_ids() {
        let source = "# 2.3 B\n\n## Setup\n\n### Deep\n";
        assert_eq!(
            rewrite_headings(source),
            "# 2.3 B {#_2-3-b}\n\n## 2.3.1 Setup {#setup}\n\n### 2.3.1.1 Deep {#deep}\n"
        );
    }

    #[test]
    fn h1_without_number_disables_numbering() {
        let source = "# Intro\n\n## Setup\n";
        assert_eq!(
            rewrite_headings(source),
            "# Intro {#intro}\n\n## Setup {#setup}\n"
        );
    }

    #[test]
    fn duplicate_and_explicit_heading_ids_are_stable() {
        let source = "## 基本认证\n\n## 基本认证\n\n## Kept {#custom}\n\n## Kept\n";
        assert_eq!(
            rewrite_headings(source),
            "## 基本认证 {#基本认证}\n\n## 基本认证 {#基本认证-1}\n\n## Kept {#custom}\n\n## Kept {#kept}\n"
        );
    }

    #[test]
    fn fenced_headings_are_not_rewritten() {
        let source = "```md\n## Code\n```\n\n## Real\n";
        assert_eq!(
            rewrite_headings(source),
            "```md\n## Code\n```\n\n## Real {#real}\n"
        );
    }

    #[test]
    fn fence_language_annotation_matches_reference() {
        assert_eq!(annotate_fence_language("sh"), "sh,label=sh");
        assert_eq!(annotate_fence_language("  sh  "), "sh,label=sh");
        assert_eq!(
            annotate_fence_language("python {.foo}"),
            "python {.foo},label=python"
        );
        assert_eq!(annotate_fence_language("sh,label=sh"), "sh,label=sh");
        assert_eq!(annotate_fence_language(""), "");
        assert_eq!(annotate_fence_language("{.python}"), "{.python}");
    }

    #[test]
    fn summary_marker_is_inserted_after_the_first_top_level_paragraph() {
        let source = "# Title\n\nIntro paragraph.\n\nSecond paragraph.\n";
        assert_eq!(
            insert_summary_marker(source),
            "# Title\n\nIntro paragraph.\n\n<!-- more -->\n\nSecond paragraph.\n"
        );
    }

    #[test]
    fn summary_marker_skips_leading_blocks_and_respects_existing_markers() {
        let with_fence = "```sh\ncode\n```\n\n> quoted\n\n- item\n\nBody text.\n";
        assert_eq!(
            insert_summary_marker(with_fence),
            "```sh\ncode\n```\n\n> quoted\n\n- item\n\nBody text.\n\n<!-- more -->\n"
        );
        let existing = "Intro.\n\n<!-- more -->\n\nRest.\n";
        assert_eq!(insert_summary_marker(existing), existing);
        let heading_only = "# Title\n\n## Sub\n";
        assert_eq!(insert_summary_marker(heading_only), heading_only);
    }

    #[test]
    fn first_heading_finds_h1_only() {
        assert_eq!(first_heading("intro\n\n# Title\n"), "Title");
        assert_eq!(first_heading("## Sub\n"), "");
        assert_eq!(first_heading("```\n# Not\n```\n# Yes\n"), "Yes");
    }

    #[test]
    fn labels_with_inline_code_are_still_rewritten() {
        let source = "Use [`zfs`](./b.md).\n\n![alt `code` img](../.gitbook/assets/x.png)\n\n[`x`](b.md#anchor)\n";
        assert_eq!(
            mark_targets(source),
            "Use [`zfs`](X./b.md).\n\n![alt `code` img](X../.gitbook/assets/x.png)\n\n[`x`](Xb.md#anchor)\n"
        );
    }

    #[test]
    fn inline_links_and_images_call_the_rewriter() {
        struct Prefix;
        impl TargetRewriter for Prefix {
            fn rewrite(&mut self, target: &str, is_image: bool, _line: usize) -> Rewrite {
                Rewrite::Replace(format!(
                    "{}{target}",
                    if is_image { "img:" } else { "link:" }
                ))
            }
        }
        let source = "[A](a.md) ![P](p.png) [T](t.md \"title\")\n";
        assert_eq!(
            rewrite_markdown(source, &mut Prefix),
            "[A](link:a.md) ![P](img:p.png) [T](link:t.md \"title\")\n"
        );
    }

    #[test]
    fn badge_links_rewrite_the_outer_target() {
        struct Prefix;
        impl TargetRewriter for Prefix {
            fn rewrite(&mut self, target: &str, _is_image: bool, _line: usize) -> Rewrite {
                Rewrite::Replace(format!("X{target}"))
            }
        }
        // The first pass sees the inner image, the second the outer link.
        assert_eq!(
            rewrite_markdown("[![alt](img.png)](a.md)\n", &mut Prefix),
            "[![alt](Ximg.png)](Xa.md)\n"
        );
        // Spaces inside the link text are fine too.
        assert_eq!(
            rewrite_markdown("[ ![alt](img.png) ](a.md)\n", &mut Prefix),
            "[ ![alt](Ximg.png) ](Xa.md)\n"
        );
    }

    #[test]
    fn badge_links_degrade_when_the_outer_target_is_rejected() {
        struct Degrade;
        impl TargetRewriter for Degrade {
            fn rewrite(&mut self, target: &str, is_image: bool, _line: usize) -> Rewrite {
                if is_image {
                    Rewrite::Keep
                } else {
                    let _ = target;
                    Rewrite::Degrade
                }
            }
        }
        // Dropping the broken outer link must preserve the badge image itself
        // (old regex pass matched `[![alt](img.png)` as a link and produced the
        // corrupted `![alt](dead.md)`).
        assert_eq!(
            rewrite_markdown("[![alt](img.png)](dead.md)\n", &mut Degrade),
            "![alt](img.png)\n"
        );
        assert_eq!(
            rewrite_markdown("[see **bold**](dead.md)\n", &mut Degrade),
            "see **bold**\n"
        );
    }

    #[test]
    fn nested_brackets_double_backticks_urls_and_titles_are_parsed_correctly() {
        let out = mark_targets("[a [b] c](page.md)\n");
        assert_eq!(out, "[a [b] c](Xpage.md)\n");

        // Wikipedia-style URL containing parentheses and single-quoted title.
        assert_eq!(
            mark_targets("[w](https://en.wikipedia.org/wiki/Foo_(bar) 'title (x)')"),
            "[w](Xhttps://en.wikipedia.org/wiki/Foo_(bar) 'title (x)')"
        );
        // Angle-bracket destination containing spaces keeps its angle wrapper.
        assert_eq!(
            mark_targets("[a](<my file.md> \"t\")"),
            "[a](<Xmy file.md> \"t\")"
        );
        // Double-backtick code span containing single backtick and link syntax.
        let code = "``[x](y.md) ` tick`` and [real](r.md)";
        assert_eq!(mark_targets(code), "``[x](y.md) ` tick`` and [real](Xr.md)");
        // Escaped link syntax and escaped closing bracket in label.
        assert_eq!(
            mark_targets("\\[not](a.md) [a\\]b](ok.md)"),
            "\\[not](a.md) [a\\]b](Xok.md)"
        );
        // Literal placeholder-looking bytes in source are never substituted.
        let adversarial = "literal \u{0}CODE0\u{0} [ok](a.md)";
        assert_eq!(
            mark_targets(adversarial),
            "literal \u{0}CODE0\u{0} [ok](Xa.md)"
        );
        // Link-wrapped badge with Replace rewrites both outer link and inner image.
        assert_eq!(
            mark_targets("[![alt](img.png)](a.md)"),
            "[![alt](Ximg.png)](Xa.md)"
        );
    }

    #[test]
    fn html_tags_with_gt_in_quotes_and_http_named_files_are_handled() {
        struct Prefix;
        impl TargetRewriter for Prefix {
            fn rewrite(&mut self, target: &str, is_image: bool, _line: usize) -> Rewrite {
                Rewrite::Replace(format!("{}{target}", if is_image { "I:" } else { "L:" }))
            }
            fn rewrite_html_href(&mut self, raw_target: &str, line: usize) -> Rewrite {
                self.rewrite(raw_target, false, line)
            }
        }
        let source = "<a title=\"a>b\" href=\"page.md\">x</a> <img src = \"http-commands.png\"> <img src=\"https://cdn.example/x.png\">";
        assert_eq!(
            rewrite_markdown(source, &mut Prefix),
            "<a title=\"a>b\" href=\"L:page.md\">x</a> <img src=\"I:http-commands.png\"> <img src=\"https://cdn.example/x.png\">"
        );
        // Inline code containing an HTML tag is never rewritten.
        let code_only = "`<a href=\"page.md\">` <a href=\"page.md\">ok</a>";
        assert_eq!(
            rewrite_markdown(code_only, &mut Prefix),
            "`<a href=\"page.md\">` <a href=\"L:page.md\">ok</a>"
        );
    }

    #[test]
    fn empty_heading_slug_omits_braces() {
        let out = rewrite_headings("# ![](only.png)\n\n## Real\n");
        assert!(!out.contains("{#}"), "{out}");
        assert!(out.contains("{#real}"), "{out}");
    }

    #[test]
    fn nested_list_items_still_get_their_links_rewritten() {
        struct Prefix;
        impl TargetRewriter for Prefix {
            fn rewrite(&mut self, target: &str, _is_image: bool, _line: usize) -> Rewrite {
                Rewrite::Replace(format!("X{target}"))
            }
        }
        // Per CommonMark, four-space-indented lines at the start of a document
        // are an indented code block (not a list item), so neither line is a link.
        let source = "    * [nested](n.md)\n\n    [code](c.md)\n";
        assert_eq!(
            rewrite_markdown(source, &mut Prefix),
            "    * [nested](n.md)\n\n    [code](c.md)\n"
        );
        // Under an actual list marker, four spaces ARE item content and rewrite.
        let in_list = "- top\n    * [nested](n.md)\n\n    [code](c.md)\n";
        assert_eq!(
            rewrite_markdown(in_list, &mut Prefix),
            "- top\n    * [nested](Xn.md)\n\n    [code](Xc.md)\n"
        );
    }

    /// Rewrite every target of `markdown`, prefixing it with `X`.
    fn mark_targets(markdown: &str) -> String {
        struct Prefix;
        impl TargetRewriter for Prefix {
            fn rewrite(&mut self, target: &str, _is_image: bool, _line: usize) -> Rewrite {
                Rewrite::Replace(format!("X{target}"))
            }
        }
        rewrite_markdown(markdown, &mut Prefix)
    }

    #[test]
    fn indented_images_in_list_items_are_rewritten() {
        // Four spaces lie in the content region of a `1. ` item, columns three
        // to six, so the image is item content and not indented code.
        let source = "1. 取下 M.2 HAT+ 上的 5 颗螺丝。\n\n    ![安装主动散热器](../.gitbook/assets/a.png)\n\n2. 将 GPIO 排针……\n\n    ![测试散热器](../.gitbook/assets/b.png)\n";
        assert_eq!(
            mark_targets(source),
            "1. 取下 M.2 HAT+ 上的 5 颗螺丝。\n\n    ![安装主动散热器](X../.gitbook/assets/a.png)\n\n2. 将 GPIO 排针……\n\n    ![测试散热器](X../.gitbook/assets/b.png)\n"
        );
    }

    #[test]
    fn indented_code_outside_list_items_is_still_skipped() {
        // Top-level indented code stays verbatim before any list, and again
        // once a line back at the margin has ended the list context.
        let source = "Paragraph.\n\n    [code](c.md)\n\n1. item\n\n    [in item](i.md)\n\nBack at the margin.\n\n    [code again](c2.md)\n";
        assert_eq!(
            mark_targets(source),
            "Paragraph.\n\n    [code](c.md)\n\n1. item\n\n    [in item](Xi.md)\n\nBack at the margin.\n\n    [code again](c2.md)\n"
        );
    }

    #[test]
    fn list_context_follows_the_marker_and_its_indentation() {
        // `10. ` is four columns wide, so its content starts in column four.
        // `  1)  ` starts in column two and its text in column six; five
        // spaces after a blank line are outside the item and therefore code.
        let source =
            "10. item\n\n    [a](a.md)\n\n  1)  item\n\n      [b](b.md)\n\n     [c](c.md)\n";
        assert_eq!(
            mark_targets(source),
            "10. item\n\n    [a](Xa.md)\n\n  1)  item\n\n      [b](Xb.md)\n\n     [c](c.md)\n"
        );
    }

    #[test]
    fn nested_items_fall_back_to_the_enclosing_item() {
        // The `    * ` item has its content in columns six to nine. Once it is
        // closed, four spaces are content of the enclosing `* ` item again,
        // while eight spaces are indented code inside that item.
        let source = "* outer\n    * nested [n](n.md)\n\n      [in nested](a.md)\n\n    [in outer](b.md)\n\n        [code in outer](c.md)\n";
        assert_eq!(
            mark_targets(source),
            "* outer\n    * nested [n](Xn.md)\n\n      [in nested](Xa.md)\n\n    [in outer](Xb.md)\n\n        [code in outer](c.md)\n"
        );
    }

    #[test]
    fn fences_keep_or_end_the_list_context() {
        // A fence indented into the item leaves the item open for the image
        // after it. A fence back at the margin ends the item, so the indented
        // line after that fence is indented code and stays verbatim.
        let source = "1. item\n\n    ```sh\n    [fenced](f.md)\n    ```\n\n    ![img](i.png)\n\n```sh\n[fenced](f2.md)\n```\n\n    [code](c.md)\n";
        let output = mark_targets(source);
        assert!(output.contains("![img](Xi.png)"), "{output}");
        for verbatim in ["[fenced](f.md)", "[fenced](f2.md)", "    [code](c.md)"] {
            assert!(output.contains(verbatim), "{output}");
            assert!(!output.contains(&verbatim.replace("](", "](X")), "{output}");
        }
    }

    #[test]
    fn lazy_continuation_lines_stay_in_the_list_item() {
        // `  1. ` puts the content region in columns five to eight. The line
        // indented four spaces continues the open paragraph of the item and is
        // text; after a blank line the same indent is indented code again.
        let source = "  1. item text\n    lazy continuation [l](l.md)\n\n  2. next\n\n    after a blank [c](c.md)\n";
        assert_eq!(
            mark_targets(source),
            "  1. item text\n    lazy continuation [l](Xl.md)\n\n  2. next\n\n    after a blank [c](c.md)\n"
        );
    }

    #[test]
    fn deep_markers_outside_list_items_open_no_context() {
        // `    * item` at the top level is an indented code block that merely
        // looks like a list: the marker line keeps its historical rewrite, but
        // it does not turn the lines after it into item content.
        let source = "Paragraph.\n\n    * item [a](a.md)\n      continued [b](b.md)\n";
        assert_eq!(
            mark_targets(source),
            "Paragraph.\n\n    * item [a](a.md)\n      continued [b](b.md)\n"
        );
    }

    #[test]
    fn fences_indented_code_and_inline_code_are_skipped() {
        struct Mark;
        impl TargetRewriter for Mark {
            fn rewrite(&mut self, target: &str, _is_image: bool, _line: usize) -> Rewrite {
                Rewrite::Replace(format!("X{target}"))
            }
        }
        let source =
            "```sh\n[a](a.md)\n```\n\n    [indented](i.md)\n\n`[inline](c.md)` and [real](r.md)\n";
        assert_eq!(
            rewrite_markdown(source, &mut Mark),
            "```sh,label=sh\n[a](a.md)\n```\n\n    [indented](i.md)\n\n`[inline](c.md)` and [real](Xr.md)\n"
        );
    }

    #[test]
    fn reference_definitions_and_html_attributes_are_rewritten() {
        struct Prefix;
        impl TargetRewriter for Prefix {
            fn rewrite(&mut self, target: &str, _is_image: bool, _line: usize) -> Rewrite {
                Rewrite::Replace(format!("X{target}"))
            }
        }
        let source = "[id]: ref.md \"Ref\"\n\n<img src=\"p.png\" alt=\"p\"> <a href='a.md'>x</a> <a href=\"https://example.com\">e</a>\n";
        assert_eq!(
            rewrite_markdown(source, &mut Prefix),
            "[id]: Xref.md \"Ref\"\n\n<img src=\"Xp.png\" alt=\"p\"> <a href='Xa.md'>x</a> <a href=\"https://example.com\">e</a>\n"
        );
    }

    #[test]
    fn math_lines_are_wrapped_and_not_rewritten() {
        let source = "$$\nx [a](a.md)\n$$\n\n$$ x $$\n";
        assert_eq!(
            unchanged(source),
            "<div class=\"math math-display\">$$\nx [a](a.md)\n$$</div>\n\n<div class=\"math math-display\">$$  x  $$</div>\n"
        );
    }

    #[test]
    fn fence_language_is_annotated_but_content_is_kept() {
        let source = "```sh\n[a](a.md)\n```\n";
        assert_eq!(unchanged(source), "```sh,label=sh\n[a](a.md)\n```\n");
    }

    #[test]
    fn line_numbers_are_one_based() {
        struct Record(std::cell::RefCell<Vec<(usize, String)>>);
        impl TargetRewriter for Record {
            fn rewrite(&mut self, target: &str, _is_image: bool, line: usize) -> Rewrite {
                self.0.borrow_mut().push((line, target.to_string()));
                Rewrite::Keep
            }
        }
        let mut record = Record(std::cell::RefCell::new(Vec::new()));
        let _ = rewrite_markdown("a\n\n[b](b.md)\n", &mut record);
        assert_eq!(record.0.into_inner(), vec![(3, "b.md".to_string())]);
    }

    #[test]
    fn sanitize_raw_html_removes_scripts_and_event_handlers() {
        let source = "text <b onclick=\"x\">bold</b>\n<script>alert(1)</script>\n";
        let cleaned = sanitize_raw_html(source);
        assert!(!cleaned.contains("<script"), "{cleaned}");
        assert!(!cleaned.contains("onclick"), "{cleaned}");
        assert!(cleaned.contains("<b>bold</b>"), "{cleaned}");
    }

    #[test]
    fn sanitize_raw_html_skips_fences_and_plain_markdown() {
        let source = "```\n<script>x</script>\n```\n\n[a](a.md?a=1&b=2)\n";
        assert_eq!(sanitize_raw_html(source), source);
    }

    #[test]
    fn sanitize_raw_html_strips_block_attributes() {
        let cleaned = sanitize_raw_html("<div class=\"x\">hi</div>\n");
        assert!(!cleaned.contains("class="), "{cleaned}");
        assert!(cleaned.contains("hi"), "{cleaned}");
    }

    #[test]
    fn sanitize_raw_html_keeps_markdown_autolinks_and_ampersands() {
        let source = "- ref <https://example.com/a?x=1&y=2>.\n";
        assert_eq!(sanitize_raw_html(source), source);
        let mail = "mail <user@example.com>\n";
        assert_eq!(sanitize_raw_html(mail), mail);
    }

    #[test]
    fn sanitize_raw_html_keeps_tags_inside_inline_code() {
        let source = "code `pcm6: <Realtek ALC892 (Rear Digital)> (play)` text\n";
        assert_eq!(sanitize_raw_html(source), source);
    }

    #[test]
    fn sanitize_raw_html_cleans_four_space_list_html() {
        // CommonMark treats four spaces under `1. ` as list-item content, not
        // an indented code block; the old line-based sanitizer skipped it.
        let source = "1. item\n\n    <img src=x onerror=alert(1)>\n";
        let cleaned = sanitize_raw_html(source);
        assert!(!cleaned.contains("onerror"), "{cleaned}");
        assert!(cleaned.contains("<img src=\"x\">"), "{cleaned}");
    }

    #[test]
    fn sanitize_raw_html_rejects_entity_hidden_schemes_and_unknown_attrs() {
        let source = "<a href=\"java&#x73;cript:alert(1)\" onclick=\"x\" class=\"y\">x</a>\n";
        let cleaned = sanitize_raw_html(source);
        assert!(!cleaned.contains("href"), "{cleaned}");
        assert!(!cleaned.contains("onclick"), "{cleaned}");
        assert!(!cleaned.contains("class="), "{cleaned}");
        assert!(cleaned.contains("<a>x</a>"), "{cleaned}");
    }

    #[test]
    fn sanitize_raw_html_uses_the_contract_tag_allowlist() {
        let source = "<article class=\"a\">hi</article>\n\n<figure>f</figure>\n\n<span align=\"left\" title=\"t\">s</span>\n";
        let cleaned = sanitize_raw_html(source);
        assert!(!cleaned.contains("<article"), "{cleaned}");
        assert!(!cleaned.contains("<figure"), "{cleaned}");
        assert!(!cleaned.contains("class="), "{cleaned}");
        assert!(!cleaned.contains("align="), "{cleaned}");
        assert!(cleaned.contains("hi"), "{cleaned}");
        assert!(cleaned.contains("<span title=\"t\">s</span>"), "{cleaned}");
    }

    #[test]
    fn sanitize_raw_html_escapes_quotes_and_keeps_query_ampersands() {
        let source =
            "<a href=\"https://example.com/?a=1&amp;b=2\" title=\"A &amp; &quot;B&quot;\">x</a>\n";
        let cleaned = sanitize_raw_html(source);
        assert!(
            cleaned.contains("href=\"https://example.com/?a=1&amp;b=2\""),
            "{cleaned}"
        );
        assert!(
            cleaned.contains("title=\"A &amp; &quot;B&quot;\""),
            "{cleaned}"
        );
    }

    #[test]
    fn sanitize_raw_html_leaves_code_fences_untouched() {
        let source = "````md\n```\n<img src=x onerror=alert(1)>\n````\n";
        assert_eq!(sanitize_raw_html(source), source);
    }

    #[test]
    fn sanitize_raw_html_keeps_safe_relative_and_content_links() {
        let source = "<a href=\"../guide/a.md\">a</a> <a href=\"ftp://host/x\">f</a>\n";
        let cleaned = sanitize_raw_html(source);
        assert!(cleaned.contains("href=\"../guide/a.md\""), "{cleaned}");
        // 契约只允许 http/https/mailto/tel 与相对地址，ftp 属性的 href 被移除。
        assert!(!cleaned.contains("ftp://host/x"), "{cleaned}");
    }

    #[test]
    fn sanitize_raw_html_keeps_unknown_entities_without_losing_attributes() {
        let cleaned = sanitize_raw_html(
            "<span title=\"Tom & Jerry;\">x</span> <a href=\"https://x.example/?a=1&b=2\">y</a>\n",
        );
        assert!(cleaned.contains("title=\"Tom &amp; Jerry;\""), "{cleaned}");
        assert!(
            cleaned.contains("href=\"https://x.example/?a=1&amp;b=2\""),
            "{cleaned}"
        );

        // Known entity `&colon;` hiding a javascript: scheme must still be
        // decoded before the scheme allowlist and rejected.
        let unsafe_href = sanitize_raw_html("<a href=\"javascript&colon;alert(1)\">x</a>\n");
        assert!(!unsafe_href.contains("href"), "{unsafe_href}");
        assert!(unsafe_href.contains("<a>x</a>"), "{unsafe_href}");
    }

    #[test]
    fn longer_fences_are_not_closed_by_shorter_or_infostring_lines() {
        let source =
            "````md\n```\n## [inside](x.md)\n```rust\n## still inside\n```\n````\n## After\n";
        let rewritten = rewrite_headings(source);
        assert!(rewritten.contains("## [inside](x.md)"), "{rewritten}");
        assert!(rewritten.contains("## still inside"), "{rewritten}");
        assert!(!rewritten.contains("inside {#"), "{rewritten}");
        assert!(rewritten.contains("## After {#after}"), "{rewritten}");
        assert_eq!(first_heading("````md\n```\n# fake\n````\n# real\n"), "real");
    }
}
