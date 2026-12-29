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

use pulldown_cmark::{Event, Options, Parser};
use regex::{Captures, Regex};
use unicode_normalization::UnicodeNormalization;

use crate::parse::strip_inline_markdown;
use crate::resolve::is_safe_url_target;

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

/// Opening fence: returns `(character, run length)` when `line` opens a fence.
///
/// CommonMark: backtick fences whose info string itself contains a backtick are
/// not fence openings (e.g. an inline code span line starting with ```).
fn fence_opening(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let marker = trimmed.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == marker).count();
    if count < 3 {
        return None;
    }
    let info = &trimmed[count..];
    if marker == '`' && info.contains('`') {
        return None;
    }
    Some((marker, count))
}

/// Closing fence: same char, at least as long as the opener, and only whitespace
/// after the run (CommonMark forbids an info string on a closing fence).
fn fence_closes(line: &str, character: char, min_len: usize) -> bool {
    let trimmed = line.trim_start();
    let count = trimmed.chars().take_while(|&c| c == character).count();
    count >= min_len && trimmed[count..].chars().all(char::is_whitespace)
}

/// Slugify a heading with the reference site's rules.
///
/// NFKD normalization and removal of U+0300–U+036F combining marks come first,
/// then whitespace and the reference converter's punctuation set collapse into
/// single dashes. Leading/trailing dashes are trimmed, a leading ASCII digit is
/// prefixed with `_`, and the result is lowercased. CJK characters survive
/// unchanged.
pub fn heading_slug(text: &str) -> String {
    let decomposed: String = text.nfkd().collect();
    let mut out = String::with_capacity(decomposed.len());
    let mut pending_dash = false;
    for character in decomposed.chars() {
        let code = character as u32;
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
    seen.insert(base.to_string(), count + 1);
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
pub fn rewrite_headings(markdown: &str) -> String {
    let mut h1_prefix = String::new();
    let mut skip_numbering = false;
    let mut counters = [0usize; 7];
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut fence_character = '\0';
    let mut fence_len = 0usize;
    let mut out: Vec<String> = Vec::new();

    for line in split_lines(markdown) {
        if fence_len > 0 {
            if fence_closes(line, fence_character, fence_len) {
                fence_len = 0;
                fence_character = '\0';
            }
            out.push(line.to_string());
            continue;
        }
        if let Some((marker, len)) = fence_opening(line) {
            fence_character = marker;
            fence_len = len;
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
            seen.insert(explicit_id.clone(), count + 1);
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
                counters[2..].fill(0);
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
            counters[level] += 1;
            for deeper in counters.iter_mut().skip(level + 1) {
                *deeper = 0;
            }
            let mut parts = vec![h1_prefix.clone()];
            for counter in counters.iter().take(level + 1).skip(2) {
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
pub fn first_heading(markdown: &str) -> String {
    let mut fence_character = '\0';
    let mut fence_len = 0usize;
    for line in split_lines(markdown) {
        if fence_len > 0 {
            if fence_closes(line, fence_character, fence_len) {
                fence_len = 0;
                fence_character = '\0';
            }
            continue;
        }
        if let Some((marker, len)) = fence_opening(line) {
            fence_character = marker;
            fence_len = len;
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
pub fn rewrite_markdown(markdown: &str, rewriter: &mut dyn TargetRewriter) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fence_character = '\0';
    let mut fence_len = 0usize;
    let mut in_math = false;
    let mut lists = ListContext::default();

    for (index, line) in split_lines(markdown).enumerate() {
        let line_number = index + 1;
        if fence_len > 0 {
            if fence_closes(line, fence_character, fence_len) {
                fence_len = 0;
                fence_character = '\0';
            }
            out.push(line.to_string());
            continue;
        }
        if let Some(captures) = math_single_line_regex().captures(line) {
            let inner = captures.get(1).map_or("", |m| m.as_str());
            lists.block(line);
            out.push(format!(
                "<div class=\"math math-display\">$$ {inner} $$</div>"
            ));
            continue;
        }
        if math_block_regex().is_match(line) {
            lists.block(line);
            if in_math {
                in_math = false;
                out.push("$$</div>".to_string());
            } else {
                in_math = true;
                out.push("<div class=\"math math-display\">$$".to_string());
            }
            continue;
        }
        if in_math {
            out.push(line.to_string());
            continue;
        }

        if let Some(captures) = fence_regex().captures(line) {
            let marker_text = captures.get(1).map_or("", |m| m.as_str());
            let marker = marker_text.chars().next().unwrap_or('\0');
            let info = captures.get(2).map_or("", |m| m.as_str());
            if !(marker == '`' && info.contains('`')) {
                lists.block(line);
                fence_character = marker;
                fence_len = marker_text.chars().count();
                out.push(format!("{marker_text}{}", annotate_fence_language(info)));
                continue;
            }
        }

        let in_list_item = lists.track(line);
        out.push(rewrite_line(line, line_number, rewriter, in_list_item));
    }

    out.join("\n")
}

fn rewrite_line(
    line: &str,
    line_number: usize,
    rewriter: &mut dyn TargetRewriter,
    in_list_item: bool,
) -> String {
    // Indented code blocks are not parsed for links. Content of a list item is
    // not code however deep it is indented, and a four-space indent that still
    // carries a list marker is an item rather than code, so both get rewritten.
    if !in_list_item && is_indented_code(line) {
        return line.to_string();
    }

    // A reference definition block occupies its own line. Keep its target
    // verbatim when the rewriter declines it, and run the inline scanner on
    // any trailing text so mixed legacy lines behave as before.
    if let Some(captures) = reference_definition_regex().captures(line) {
        let whole = captures.get(0).map_or("", |m| m.as_str());
        let prefix = captures.get(1).map_or("", |m| m.as_str());
        let target = captures.get(2).map_or("", |m| m.as_str());
        let rest = captures.get(3).map_or("", |m| m.as_str());
        return match rewriter.rewrite(target, false, line_number) {
            Rewrite::Replace(rewritten) => {
                format!(
                    "{prefix}{rewritten}{}",
                    rewrite_inline_segment(rest, line_number, rewriter, true)
                )
            }
            Rewrite::Keep | Rewrite::Degrade => whole.to_string(),
        };
    }

    rewrite_inline_segment(line, line_number, rewriter, true)
}

/// Left-to-right deterministic inline scanner for Markdown links, images and
/// raw HTML `src=`/`href=` attributes.
///
/// Unlike the old two-pass regex pipeline (`protect_inline_code` placeholders +
/// `inline_link_regex` + `badge_link_regex`), this never re-reads text it has
/// already emitted and never matches an outer `[` with an inner image's `]`.
/// Escaped ASCII punctuation and backtick code spans (with matched run length,
/// so `` ``a`b`` `` works) pass through verbatim without NUL placeholders.
///
/// `links_allowed` is `false` when processing the label of an outer link: inner
/// images inside the label are still rewritten (`![alt](img)`), while nested
/// link syntax is left literal (CommonMark forbids nested links).
fn rewrite_inline_segment(
    line: &str,
    line_number: usize,
    rewriter: &mut dyn TargetRewriter,
    links_allowed: bool,
) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
            out.push_str(&line[i..i + 2]);
            i += 2;
            continue;
        }
        if b == b'`' {
            let run = bytes[i..].iter().take_while(|&&c| c == b'`').count();
            if let Some(end) = find_matching_backtick_run(bytes, i + run, run) {
                out.push_str(&line[i..end]);
                i = end;
            } else {
                out.push_str(&line[i..i + run]);
                i += run;
            }
            continue;
        }
        if b == b'<' && bytes.get(i + 1).is_some_and(u8::is_ascii_alphabetic) {
            let end = find_tag_end(bytes, i);
            if end > i && bytes.get(end - 1) == Some(&b'>') {
                out.push_str(&rewrite_html_tag(&line[i..end], line_number, rewriter));
                i = end;
                continue;
            }
        }
        if b == b'!'
            && bytes.get(i + 1) == Some(&b'[')
            && let Some(link) = parse_inline_link(line, i)
        {
            match rewriter.rewrite(link.target, true, line_number) {
                Rewrite::Replace(target) => {
                    out.push_str("![");
                    out.push_str(link.text);
                    out.push_str("](");
                    push_target(&mut out, &target, link.angle);
                    out.push_str(link.title);
                    out.push(')');
                }
                Rewrite::Keep => out.push_str(&line[link.start..link.end]),
                // Images degrade to their alt text.
                Rewrite::Degrade => out.push_str(link.text),
            }
            i = link.end;
            continue;
        }
        if links_allowed
            && b == b'['
            && let Some(link) = parse_inline_link(line, i)
        {
            match rewriter.rewrite(link.target, false, line_number) {
                Rewrite::Replace(target) => {
                    out.push('[');
                    push_link_label(&mut out, link.text, line_number, rewriter);
                    out.push_str("](");
                    push_target(&mut out, &target, link.angle);
                    out.push_str(link.title);
                    out.push(')');
                }
                Rewrite::Keep => {
                    if link.text.contains("![") {
                        out.push('[');
                        push_link_label(&mut out, link.text, line_number, rewriter);
                        out.push_str("](");
                        push_target(&mut out, link.target, link.angle);
                        out.push_str(link.title);
                        out.push(')');
                    } else {
                        out.push_str(&line[link.start..link.end]);
                    }
                }
                // Dropping an outer link must never corrupt inner images
                // (old code turned `[![alt](img)](dead.md)` into
                // `![alt](dead.md)`): keep the label content and images.
                Rewrite::Degrade => {
                    push_link_label(&mut out, link.text, line_number, rewriter);
                }
            }
            i = link.end;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or('\u{fffd}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn push_link_label(
    out: &mut String,
    text: &str,
    line_number: usize,
    rewriter: &mut dyn TargetRewriter,
) {
    if text.contains("![") {
        out.push_str(&rewrite_inline_segment(text, line_number, rewriter, false));
    } else {
        out.push_str(text);
    }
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

struct ParsedInlineLink<'a> {
    text: &'a str,
    target: &'a str,
    angle: bool,
    title: &'a str,
    start: usize,
    end: usize,
}

/// Byte index just past a closing backtick run of exactly `run` backticks.
fn find_matching_backtick_run(bytes: &[u8], mut pos: usize, run: usize) -> Option<usize> {
    while pos < bytes.len() {
        if bytes[pos] != b'`' {
            pos += 1;
            continue;
        }
        let found = bytes[pos..].iter().take_while(|&&c| c == b'`').count();
        if found == run {
            return Some(pos + found);
        }
        pos += found;
    }
    None
}

/// Parse one inline link `[label](dest "title")` or image `![alt](dest)` at
/// byte offset `start` (on a char boundary, pointing at `!` or `[`).
///
/// Handles balanced nested brackets (`[![alt](img)](page.md)`), escaped
/// delimiters, code spans inside labels, angle-bracket destinations `<a b.md>`,
/// balanced parentheses inside bare destinations (`Foo_(bar)`), and both
/// double- and single-quoted titles. Returns `None` for reference links or
/// malformed constructs so the caller leaves the literal source untouched.
fn parse_inline_link(line: &str, start: usize) -> Option<ParsedInlineLink<'_>> {
    let bytes = line.as_bytes();
    let is_image = bytes.get(start) == Some(&b'!');
    let bracket_open = if is_image { start + 1 } else { start };
    if bytes.get(bracket_open) != Some(&b'[') {
        return None;
    }
    let label_start = bracket_open + 1;
    let mut pos = label_start;
    let mut depth = 1usize;
    let label_end;
    loop {
        if pos >= bytes.len() {
            return None;
        }
        match bytes[pos] {
            b'\\' if pos + 1 < bytes.len() && bytes[pos + 1].is_ascii_punctuation() => {
                pos += 2;
            }
            b'`' => {
                let run = bytes[pos..].iter().take_while(|&&c| c == b'`').count();
                if let Some(end) = find_matching_backtick_run(bytes, pos + run, run) {
                    pos = end;
                } else {
                    pos += run;
                }
            }
            b'[' => {
                depth += 1;
                if depth > 64 {
                    return None;
                }
                pos += 1;
            }
            b']' => {
                depth -= 1;
                if depth == 0 {
                    label_end = pos;
                    pos += 1;
                    break;
                }
                pos += 1;
            }
            _ => pos += 1,
        }
    }

    if bytes.get(pos) != Some(&b'(') {
        return None;
    }
    pos += 1;
    while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
        pos += 1;
    }

    let (target, angle, after_dest);
    if bytes.get(pos) == Some(&b'<') {
        let inner_start = pos + 1;
        let mut p = inner_start;
        loop {
            if p >= bytes.len() {
                return None;
            }
            if bytes[p] == b'\\' && p + 1 < bytes.len() && bytes[p + 1].is_ascii_punctuation() {
                p += 2;
                continue;
            }
            if bytes[p] == b'<' {
                return None;
            }
            if bytes[p] == b'>' {
                target = &line[inner_start..p];
                after_dest = p + 1;
                break;
            }
            p += 1;
        }
        angle = true;
    } else {
        let dest_start = pos;
        let mut paren_depth = 0usize;
        loop {
            if pos >= bytes.len() {
                return None;
            }
            match bytes[pos] {
                b'\\' if pos + 1 < bytes.len() && bytes[pos + 1].is_ascii_punctuation() => {
                    pos += 2;
                }
                b'(' => {
                    paren_depth += 1;
                    if paren_depth > 32 {
                        return None;
                    }
                    pos += 1;
                }
                b')' => {
                    if paren_depth == 0 {
                        return Some(ParsedInlineLink {
                            text: &line[label_start..label_end],
                            target: &line[dest_start..pos],
                            angle: false,
                            title: "",
                            start,
                            end: pos + 1,
                        });
                    }
                    paren_depth -= 1;
                    pos += 1;
                }
                b' ' | b'\t' => {
                    target = &line[dest_start..pos];
                    after_dest = pos;
                    angle = false;
                    break;
                }
                _ => pos += 1,
            }
        }
    }

    pos = after_dest;
    while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
        pos += 1;
    }
    if pos < bytes.len() && bytes[pos] == b')' {
        return Some(ParsedInlineLink {
            text: &line[label_start..label_end],
            target,
            angle,
            title: "",
            start,
            end: pos + 1,
        });
    }
    // Optional quoted title: `"…"` or `'…'`, followed only by whitespace and `)`.
    if pos < bytes.len() && (bytes[pos] == b'"' || bytes[pos] == b'\'') {
        let quote = bytes[pos];
        let mut q = pos + 1;
        let title_end;
        loop {
            if q >= bytes.len() {
                return None;
            }
            if bytes[q] == b'\\' && q + 1 < bytes.len() && bytes[q + 1].is_ascii_punctuation() {
                q += 2;
                continue;
            }
            if bytes[q] == quote {
                title_end = q + 1;
                break;
            }
            q += 1;
        }
        let mut close = title_end;
        while close < bytes.len() && (bytes[close] == b' ' || bytes[close] == b'\t') {
            close += 1;
        }
        if bytes.get(close) != Some(&b')') {
            return None;
        }
        return Some(ParsedInlineLink {
            text: &line[label_start..label_end],
            target,
            angle,
            title: &line[after_dest..title_end],
            start,
            end: close + 1,
        });
    }
    None
}

/// `true` for a line that starts an indented code block (`    code`).
///
/// A four-space indent followed by a list marker (`    * item`) keeps the
/// reading as a list item rather than code, so its links are rewritten too.
fn is_indented_code(line: &str) -> bool {
    let mut spaces = 0usize;
    let mut rest = line;
    while let Some(stripped) = rest.strip_prefix(' ') {
        spaces += 1;
        rest = stripped;
    }
    if spaces < 4 {
        return false;
    }
    if list_item_content_indent(rest.trim_start_matches([' ', '\t'])).is_some() {
        return false;
    }
    rest.chars().next().is_some_and(|c| !c.is_whitespace())
}

/// The list items that are open at the current line, outermost first.
///
/// Each item is known by its content indent, the column its text starts in.
/// CommonMark reads a line indented at least that far, but less than four
/// columns further, as content of the item rather than as indented code, so
/// the links on such a line have to be rewritten. An image indented four
/// spaces under a `1. ` item lies in that item's content region, columns
/// three to six, and is content.
#[derive(Default)]
struct ListContext {
    /// Content indent of each open item, ascending.
    items: Vec<usize>,
    /// A paragraph is still open in the innermost item, so a less indented
    /// text line may continue it lazily.
    paragraph_open: bool,
}

impl ListContext {
    /// Record a line that starts another block, such as a fence, a heading or
    /// a block quote. It never continues a paragraph, so it ends every item
    /// whose content region does not reach it.
    fn block(&mut self, line: &str) {
        self.close_deeper_than(split_indent(line).0);
        self.paragraph_open = false;
    }

    /// Record `line` and return whether it is content of an open list item,
    /// in which case its links are rewritten however deep it is indented.
    fn track(&mut self, line: &str) -> bool {
        let (indent, rest) = split_indent(line);
        if rest.is_empty() {
            // Blank lines separate blocks, but a list item may contain any
            // number of them.
            self.paragraph_open = false;
            return false;
        }
        if let Some(content_indent) = list_item_content_indent(line) {
            self.close_deeper_than(indent);
            // A marker four or more columns deep with no open item around it
            // is an indented code block, not a list, so it opens no item. The
            // marker line itself keeps the reading as an item either way.
            if self.contains(indent) || (self.items.is_empty() && indent < 4) {
                self.items.push(content_indent);
                self.paragraph_open = true;
            }
            return true;
        }
        if starts_block(rest) {
            self.block(line);
            return self.contains(indent);
        }
        if indent == 0 {
            // Back at the margin: whatever follows is not item content.
            self.items.clear();
            self.paragraph_open = false;
            return false;
        }

        // Paragraph text. While a paragraph is open in the innermost item, a
        // line outside its region continues that paragraph lazily. Any other
        // such line closes the item, and the enclosing item, if any, is asked
        // next.
        let lazy = self.paragraph_open && self.items.last().is_some_and(|&c| indent < c);
        if !lazy {
            self.close_deeper_than(indent);
        }
        let inside = self.contains(indent);
        self.paragraph_open = inside || lazy;
        inside || lazy
    }

    /// Close every item whose content region starts deeper than `indent`.
    fn close_deeper_than(&mut self, indent: usize) {
        while self
            .items
            .last()
            .is_some_and(|&content_indent| content_indent > indent)
        {
            self.items.pop();
        }
    }

    /// Whether a line indented `indent` columns lies in the content region of
    /// the innermost open item.
    fn contains(&self, indent: usize) -> bool {
        self.items
            .last()
            .is_some_and(|&content_indent| content_indent <= indent && indent < content_indent + 4)
    }
}

/// Column of the first character of `line` that is neither a space nor a tab,
/// and the rest of the line from that character on. A tab advances to the next
/// multiple of four, as in CommonMark.
fn split_indent(line: &str) -> (usize, &str) {
    skip_indentation(0, line)
}

/// The same as [`split_indent`] for `text`, which begins in `column`.
fn skip_indentation(mut column: usize, mut text: &str) -> (usize, &str) {
    while let Some(character) = text.chars().next() {
        match character {
            ' ' => column += 1,
            '\t' => column += 4 - column % 4,
            _ => break,
        }
        text = &text[character.len_utf8()..];
    }
    (column, text)
}

/// Column the text of the list item that `line` starts begins in.
///
/// CommonMark gives an item the content indent `W + N`: the width `W` of its
/// marker plus the `N` columns of whitespace after it, which is the column
/// the text starts in. More than four columns after the marker mean an item
/// that starts with a code block or a blank line, where only one column
/// counts. A thematic break such as `* * *` and a marker with nothing after it
/// are not list items.
fn list_item_content_indent(line: &str) -> Option<usize> {
    let (indent, rest) = split_indent(line);
    let marker_width = list_marker_width(rest)?;
    if is_thematic_break(rest) {
        return None;
    }
    let marker_end = indent + marker_width;
    let (text_column, text) = skip_indentation(marker_end, &rest[marker_width..]);
    if text.is_empty() || text_column == marker_end {
        return None;
    }
    Some(if text_column > marker_end + 4 {
        marker_end + 1
    } else {
        text_column
    })
}

/// Width of the CommonMark list marker at the start of `rest`: `*`, `+` or
/// `-`, or digits followed by `.` or `)`.
fn list_marker_width(rest: &str) -> Option<usize> {
    match rest.as_bytes().first()? {
        b'*' | b'+' | b'-' => Some(1),
        first if first.is_ascii_digit() => {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            matches!(rest.as_bytes().get(digits), Some(b'.') | Some(b')')).then_some(digits + 1)
        }
        _ => None,
    }
}

/// `true` for `***`, `* * *`, `---` or `___`. A thematic break takes
/// precedence over a list item.
fn is_thematic_break(rest: &str) -> bool {
    let mut count = 0usize;
    let mut first = ' ';
    for character in rest.chars().filter(|character| !character.is_whitespace()) {
        if count == 0 {
            if !matches!(character, '*' | '-' | '_') {
                return false;
            }
            first = character;
        } else if character != first {
            return false;
        }
        count += 1;
    }
    count >= 3
}

/// `true` when `rest` starts a block that can interrupt a paragraph: a
/// thematic break, an ATX heading, a block quote, raw HTML or a setext
/// underline. Fences and `$$` math are consumed before lines get here.
fn starts_block(rest: &str) -> bool {
    if is_thematic_break(rest) {
        return true;
    }
    let mut characters = rest.chars();
    match characters.next() {
        Some('>') => true,
        Some('#') => {
            let hashes = 1 + characters.by_ref().take_while(|&c| c == '#').count();
            hashes <= 6 && characters.next().is_none_or(char::is_whitespace)
        }
        Some('<') => characters.next().is_some_and(|character| {
            character.is_ascii_alphabetic() || matches!(character, '/' | '!' | '?')
        }),
        Some(underline @ ('=' | '-')) => rest
            .trim_end()
            .chars()
            .all(|character| character == underline),
        _ => false,
    }
}

fn heading_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(#{1,6})\s+(.*)$").expect("heading regex is valid"))
}

fn explicit_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(.*?)\s*\{#([^}]+)\}\s*$").expect("explicit id regex is valid"))
}

fn h1_number_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([0-9]+\.[0-9]+)\s+").expect("h1 number regex is valid"))
}

fn math_single_line_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*\$\$(.+?)\$\$\s*$").expect("single line math regex is valid")
    })
}

fn math_block_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*\$\$\s*$").expect("math block regex is valid"))
}

fn fence_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*(```+|~~~+)(.*)$").expect("fence regex is valid"))
}

fn reference_definition_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(\s*\[[^\]]+\]:\s*)(\S+)(.*)$").expect("reference regex is valid")
    })
}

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
pub fn heading_ids(markdown: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    let mut in_fence = false;
    let mut fence_char = ' ';
    let mut fence_len = 0usize;

    for line in markdown.lines() {
        if in_fence {
            let trimmed = line.trim_start();
            let len = trimmed.chars().take_while(|&c| c == fence_char).count();
            if len >= fence_len && trimmed.chars().skip(len).all(char::is_whitespace) {
                in_fence = false;
            }
            continue;
        }
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().unwrap_or(' ');
        let len = trimmed.chars().take_while(|&c| c == marker).count();
        if (marker == '`' || marker == '~') && len >= 3 {
            in_fence = true;
            fence_char = marker;
            fence_len = len;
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
pub fn internal_link_anchors(markdown: &str) -> Vec<(Option<String>, String)> {
    let mut anchors = Vec::new();
    let mut in_fence = false;
    let mut fence_char = ' ';
    let mut fence_len = 0usize;

    for line in markdown.lines() {
        if in_fence {
            let trimmed = line.trim_start();
            let len = trimmed.chars().take_while(|&c| c == fence_char).count();
            if len >= fence_len && trimmed.chars().skip(len).all(char::is_whitespace) {
                in_fence = false;
            }
            continue;
        }
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().unwrap_or(' ');
        let len = trimmed.chars().take_while(|&c| c == marker).count();
        if (marker == '`' || marker == '~') && len >= 3 {
            in_fence = true;
            fence_char = marker;
            fence_len = len;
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

fn inline_code_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"`[^`]*`").expect("inline code regex is valid"))
}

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
        out.push_str(&markdown[cursor..range.start]);
        out.push_str(&sanitize_html_fragment(&markdown[range.clone()]));
        cursor = range.end;
    }
    out.push_str(&markdown[cursor..]);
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
    while i < bytes.len() {
        if bytes[i] != b'&' {
            let Some(ch) = value[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let rest = &value[i..];
        let Some(rel) = rest.find(';') else {
            out.push('&');
            i += 1;
            continue;
        };
        if rel > 32 {
            out.push('&');
            i += 1;
            continue;
        }
        let entity = &rest[1..rel];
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
        match decoded {
            Some(ch) => {
                out.push(ch);
                i += rel + 1;
            }
            None => {
                // Unknown or invalid entity (`Tom & Jerry;`, `&bogus;`):
                // keep the literal `&` rather than dropping the whole
                // attribute. Callers re-escape it once via `escape_html_attr`,
                // so browsers decode back to the exact literal text and never
                // see a hidden scheme.
                out.push('&');
                i += 1;
            }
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
    while i < bytes.len() {
        if bytes[i] != b'<' {
            let ch = fragment[i..].chars().next().expect("valid utf8 slice");
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if fragment[i..].starts_with("<!--") {
            let end = fragment[i + 4..]
                .find("-->")
                .map(|rel| i + 4 + rel + 3)
                .unwrap_or(fragment.len());
            append_newlines(fragment, i, end, &mut out);
            i = end;
            continue;
        }
        if fragment[i..].starts_with("<![CDATA[") {
            let end = fragment[i + 9..]
                .find("]]>")
                .map(|rel| i + 9 + rel + 3)
                .unwrap_or(fragment.len());
            append_newlines(fragment, i, end, &mut out);
            i = end;
            continue;
        }
        if fragment[i..].starts_with("<!") || fragment[i..].starts_with("<?") {
            let end = fragment[i..]
                .find('>')
                .map(|rel| i + rel + 1)
                .unwrap_or(fragment.len());
            append_newlines(fragment, i, end, &mut out);
            i = end;
            continue;
        }
        let next = bytes.get(i + 1).copied().unwrap_or(0);
        let starts_tag = next.is_ascii_alphabetic()
            || (next == b'/' && bytes.get(i + 2).is_some_and(u8::is_ascii_alphabetic));
        if !starts_tag {
            out.push_str("&lt;");
            i += 1;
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
    let mut i = start + 1;
    let mut closing = false;
    if bytes.get(i) == Some(&b'/') {
        closing = true;
        i += 1;
    }
    let name_start = i;
    if !bytes.get(i).is_some_and(u8::is_ascii_alphabetic) {
        return (TagOutcome::NotATag, start + 1);
    }
    while bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-')
    {
        i += 1;
    }
    let name = fragment[name_start..i].to_ascii_lowercase();
    if closing {
        while bytes.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
        if bytes.get(i) == Some(&b'>') {
            let outcome = if tag_allowed(&name) && !is_void_tag(&name) {
                TagOutcome::Keep(format!("</{name}>"))
            } else {
                TagOutcome::Drop
            };
            return (outcome, i + 1);
        }
        return (TagOutcome::Drop, find_gt(bytes, i));
    }
    if !tag_allowed(&name) {
        return (TagOutcome::Drop, find_tag_end(bytes, i));
    }
    let mut attrs: Vec<(String, String)> = Vec::new();
    loop {
        while bytes.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
        match bytes.get(i) {
            Some(b'>') => return (render_open_tag(&name, &attrs), i + 1),
            Some(b'/') if bytes.get(i + 1) == Some(&b'>') => {
                return (render_open_tag(&name, &attrs), i + 2);
            }
            Some(b'/') if bytes.get(i + 1).is_some_and(|b| b.is_ascii_whitespace()) => {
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
            i += 1;
        }
        let attr_lower = fragment[attr_start..i].to_ascii_lowercase();
        if bytes
            .get(i)
            .is_some_and(|b| !b.is_ascii_whitespace() && *b != b'=' && *b != b'>' && *b != b'/')
        {
            return (TagOutcome::Drop, find_gt(bytes, i));
        }
        while bytes.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
        let mut raw_value: Option<&str> = None;
        if bytes.get(i) == Some(&b'=') {
            i += 1;
            while bytes.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
                i += 1;
            }
            match bytes.get(i) {
                Some(&quote @ (b'"' | b'\'')) => {
                    let value_start = i + 1;
                    let mut j = value_start;
                    while bytes.get(j).is_some_and(|b| *b != quote) {
                        j += 1;
                    }
                    if bytes.get(j).is_none() {
                        return (TagOutcome::Drop, len);
                    }
                    raw_value = Some(&fragment[value_start..j]);
                    i = j + 1;
                }
                Some(_) => {
                    let value_start = i;
                    while bytes
                        .get(i)
                        .is_some_and(|b| !b.is_ascii_whitespace() && *b != b'>')
                    {
                        i += 1;
                    }
                    raw_value = Some(&fragment[value_start..i]);
                }
                None => return (TagOutcome::Drop, len),
            }
        }
        if let Some(raw) = raw_value
            && attribute_allowed(&name, &attr_lower)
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
    match bytes[start.min(bytes.len())..]
        .iter()
        .position(|b| *b == b'>')
    {
        Some(rel) => start + rel + 1,
        None => bytes.len(),
    }
}

fn find_tag_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    let mut quote: Option<u8> = None;
    let mut after_eq = false;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => {
                if b == b'>' {
                    return i + 1;
                }
                if b == b'=' {
                    after_eq = true;
                } else if after_eq && (b == b'"' || b == b'\'') {
                    quote = Some(b);
                    after_eq = false;
                } else if b != b' ' && b != b'\t' {
                    after_eq = false;
                }
            }
        }
        i += 1;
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
    fn first_heading_finds_h1_only() {
        assert_eq!(first_heading("intro\n\n# Title\n"), "Title");
        assert_eq!(first_heading("## Sub\n"), "");
        assert_eq!(first_heading("```\n# Not\n```\n# Yes\n"), "Yes");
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
        let source = "    * [nested](n.md)\n\n    [code](c.md)\n";
        assert_eq!(
            rewrite_markdown(source, &mut Prefix),
            "    * [nested](Xn.md)\n\n    [code](c.md)\n"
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
            "Paragraph.\n\n    * item [a](Xa.md)\n      continued [b](b.md)\n"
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
        rewrite_markdown("a\n\n[b](b.md)\n", &mut record);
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
