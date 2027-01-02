#![forbid(unsafe_code)]

//! First-screen font subset preloading, ported from `bin/lib/font-subsets.ts`.
//!
//! The theme vendors 259 `unicode-range` subsets of LXGW `WenKai` GB Screen and
//! preloads five of them for every page. A page usually needs a few more (its
//! heading, the first paragraph, the visible head of the sidebar), so the
//! converter writes a per-page `font_preload` list. Preloading subsets the page
//! would fetch during layout anyway costs no extra bytes and removes the
//! first-paint font fallback.
//!
//! Everything here is pure: CSS text in, subset indices out. The caller reads
//! `static/css/fonts.css` once and reuses the parsed table for every page.

use std::sync::OnceLock;

use regex::Regex;

/// Subsets `base.html` preloads for every page: 0 = Latin, 3/4/26 = common
/// hanzi, 256 = fullwidth punctuation.
pub const DEFAULT_PRELOAD: [u32; 5] = [0, 3, 4, 26, 256];

/// One vendored `@font-face` subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontSubset {
    /// Number in `fonts/lxgw-wenkai-gb-screen/<index>.woff2`.
    pub index: u32,
    /// Inclusive code point ranges from `unicode-range`.
    pub ranges: Vec<(u32, u32)>,
}

/// Bracket-expression body matching exactly the characters JavaScript's `\s`
/// matches, for use in regular expressions that must behave like the TS
/// reference implementation.
pub const JS_WS_CLASS: &str = "\\s\\u{feff}";

/// Characters JavaScript's `\s` matches (and Rust's `char::is_whitespace`
/// does not, and vice versa). Parity depends on this exact set.
#[must_use]
pub fn is_js_whitespace(character: char) -> bool {
    matches!(
        character,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}'
    ) || matches!(u32::from(character), 0x2000..=0x200a)
        || matches!(
            character,
            '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
        )
}

#[expect(
    clippy::expect_used,
    reason = "静态正则字面量已由单元测试覆盖，编译失败只可能是开发期拼写错误"
)]
fn face_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"@font-face\s*\{([^}]*)\}").expect("font-face regex"))
}

#[expect(
    clippy::expect_used,
    reason = "静态正则字面量已由单元测试覆盖，编译失败只可能是开发期拼写错误"
)]
fn url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"fonts/lxgw-wenkai-gb-screen/(\d+)\.woff2").expect("subset url regex")
    })
}

#[expect(
    clippy::expect_used,
    reason = "静态正则字面量已由单元测试覆盖，编译失败只可能是开发期拼写错误"
)]
fn range_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"unicode-range:\s*([^;]+);").expect("unicode-range regex"))
}

/// Parse the `@font-face` rules of the vendored GB Screen family.
///
/// Blocks without a subset URL or without a `unicode-range` are ignored, which
/// mirrors the reference implementation and keeps a hand-edited `fonts.css`
/// from producing bogus preloads.
#[must_use]
pub fn load_font_subsets(css: &str) -> Vec<FontSubset> {
    let mut subsets = Vec::new();
    for face in face_regex().captures_iter(css) {
        let Some(body) = face.get(1).map(|m| m.as_str()) else {
            continue;
        };
        let Some(url) = url_regex().captures(body) else {
            continue;
        };
        let Some(range) = range_regex().captures(body) else {
            continue;
        };
        // `Number(url[1])`, not `parseInt(..., 16)`: the file name is decimal.
        let Some(index) = url.get(1).and_then(|m| m.as_str().parse::<u32>().ok()) else {
            continue;
        };
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        for part in range[1].split(',') {
            let value = part.trim();
            let value = strip_u_plus(value);
            if value.is_empty() {
                continue;
            }
            match value.split_once('-') {
                Some((start, end)) => {
                    let start = parse_js_hex(start.trim());
                    let end = parse_js_hex(end.trim());
                    if let (Some(start), Some(end)) = (start, end) {
                        ranges.push((start, end));
                    }
                }
                None => {
                    if let Some((start, end)) = parse_unicode_wildcard(value) {
                        ranges.push((start, end));
                    }
                }
            }
        }
        if !ranges.is_empty() {
            subsets.push(FontSubset { index, ranges });
        }
    }
    subsets
}

fn strip_u_plus(value: &str) -> &str {
    value
        .strip_prefix("U+")
        .or_else(|| value.strip_prefix("u+"))
        .unwrap_or(value)
}

/// A single code point or a CSS `?` wildcard like `4??` (U+0400..U+04FF).
fn parse_unicode_wildcard(value: &str) -> Option<(u32, u32)> {
    let value = value.trim();
    if let Some(prefix) = value.strip_suffix('?') {
        let trimmed = prefix.trim_end_matches('?');
        let questions = value.len().saturating_sub(trimmed.len());
        // `?` is a hex-digit placeholder; more than six digits is invalid.
        if questions > 6 || trimmed.len().saturating_add(questions) > 6 {
            return None;
        }
        if trimmed.is_empty() {
            return None;
        }
        if !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            // Reject e.g. `4?g` while still allowing a single `?` placeholder.
            return None;
        }
        let mut start_digits = trimmed.to_string();
        let mut end_digits = trimmed.to_string();
        start_digits.extend(std::iter::repeat_n('0', questions));
        end_digits.extend(std::iter::repeat_n('F', questions));
        let start = u32::from_str_radix(&start_digits, 16).ok()?;
        let end = u32::from_str_radix(&end_digits, 16).ok()?;
        return Some((start, end));
    }
    let cp = parse_js_hex(value)?;
    Some((cp, cp))
}

/// Leading hexadecimal digits of `value`, like `parseInt(value, 16)`.
fn parse_js_hex(value: &str) -> Option<u32> {
    let digits: String = value.chars().take_while(char::is_ascii_hexdigit).collect();
    if digits.is_empty() {
        return None;
    }
    u32::from_str_radix(&digits, 16).ok()
}

/// Subset indices whose `unicode-range` covers at least one character.
///
/// Whitespace is ignored because it never renders glyphs, and the result is
/// sorted so the emitted `font_preload` list is deterministic.
#[must_use]
pub fn subsets_for_text(text: &str, subsets: &[FontSubset]) -> Vec<u32> {
    let mut used: Vec<u32> = Vec::new();
    for character in text.chars() {
        if is_js_whitespace(character) {
            continue;
        }
        let cp = u32::from(character);
        for subset in subsets {
            if used.contains(&subset.index) {
                continue;
            }
            if subset
                .ranges
                .iter()
                .any(|(start, end)| cp >= *start && cp <= *end)
            {
                used.push(subset.index);
            }
        }
    }
    used.sort_unstable();
    used
}

/// Approximate the rendered text of a Markdown page.
///
/// Code is excluded because it renders in LXGW `WenKai` Mono GB Screen and would
/// only cause useless preloads of the proportional family. Over-inclusion is
/// harmless, under-inclusion would leave a visible fallback, so link text and
/// headings are kept.
#[must_use]
pub fn rendered_markdown_text(markdown: &str) -> String {
    // The front-matter rule in the reference implementation has no `g` flag, so
    // only its *first* match is removed. That matters for books that use `---`
    // as a horizontal rule: the second rule pair is left in place, and the text
    // between it stays visible.
    let mut text = front_matter_text_regex().replace(markdown, "").into_owned();
    for (regex, replacement) in markdown_text_patterns() {
        text = regex.replace_all(&text, *replacement).into_owned();
    }
    text
}

/// The front-matter stripper used by [`rendered_markdown_text`].
///
/// Compiled once: the function runs per page (4000+ pages for the aggregate
/// site), and compiling 14 regexes on every call was measurable overhead.
#[expect(
    clippy::expect_used,
    reason = "模板由内置常量与静态空白字符类拼接而成，已由单元测试覆盖"
)]
fn front_matter_text_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let ws = JS_WS_CLASS;
        Regex::new(&format!("(?ms)^---.*?---[{ws}]*")).expect("front matter text regex")
    })
}

/// The ordered Markdown-to-text rewrite rules used by
/// [`rendered_markdown_text`], compiled once.
#[expect(
    clippy::expect_used,
    reason = "模式来自内置静态列表，已由单元测试覆盖，编译失败只可能是开发期拼写错误"
)]
fn markdown_text_patterns() -> &'static [(Regex, &'static str)] {
    static RE: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    RE.get_or_init(|| {
        let ws = JS_WS_CLASS;
        let patterns: Vec<(String, &'static str)> = vec![
            (r"(?s)```.*?```".to_string(), " "),
            (r"(?s)~~~.*?~~~".to_string(), " "),
            (r"`[^`\n]*`".to_string(), " "),
            (r"(?s)<!--.*?-->".to_string(), " "),
            (r"<[^>]+>".to_string(), " "),
            (r"(?m)[ \t]*\{#[^}]*\}[ \t]*$".to_string(), " "),
            (r"!\[[^\]]*\]\([^)]*\)".to_string(), " "),
            (r"\[([^\]]*)\]\([^)]*\)".to_string(), "$1"),
            (r"\[([^\]]*)\]\[[^\]]*\]".to_string(), "$1"),
            (format!("(?m)^[{ws}]*\\[[^\\]]+\\]:[{ws}]*\\S+.*$"), " "),
            (r"https?://\S+".to_string(), " "),
            (format!("(?m)^[{ws}]*\\|?[{ws}:|-]+\\|[{ws}:|-]*$"), " "),
            (r"[|>*_~#-]+".to_string(), " "),
        ];
        patterns
            .into_iter()
            .map(|(pattern, replacement)| {
                (
                    Regex::new(&pattern).expect("markdown text regex"),
                    replacement,
                )
            })
            .collect()
    })
}

/// Collapse JavaScript whitespace runs into single spaces and trim.
#[must_use]
pub fn normalize_js_whitespace(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut pending_space = false;
    for character in value.chars() {
        if is_js_whitespace(character) {
            pending_space = !out.is_empty();
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(character);
    }
    out
}

/// First-screen text: page title, the opening paragraphs, outline headings, the
/// visible head of the sidebar and any site-wide chrome labels.
///
/// `body_limit` counts UTF-16 code units, not `char`s, because that is what
/// `String.prototype.slice` does; a cut that would split a surrogate pair stops
/// one unit earlier.
#[must_use]
pub fn first_screen_text(
    title: &str,
    body: &str,
    headings: &[String],
    sidebar: &[String],
    extra: &[String],
    body_limit: usize,
) -> String {
    let body = normalize_js_whitespace(&rendered_markdown_text(body));
    let body = slice_utf16_units(&body, body_limit);
    let mut parts: Vec<String> = Vec::with_capacity(
        3usize
            .saturating_add(headings.len())
            .saturating_add(sidebar.len()),
    );
    parts.push(title.to_string());
    parts.push(body);
    parts.extend(headings.iter().cloned());
    parts.extend(sidebar.iter().cloned());
    parts.extend(extra.iter().cloned());
    parts.join("\n")
}

/// `value.slice(0, units)` over UTF-16 code units, never splitting a pair.
#[must_use]
pub fn slice_utf16_units(value: &str, units: usize) -> String {
    let mut used = 0usize;
    let mut out = String::new();
    for character in value.chars() {
        let width = character.len_utf16();
        let Some(next) = used.checked_add(width) else {
            break;
        };
        if next > units {
            break;
        }
        used = next;
        out.push(character);
    }
    out
}

/// Subset indices to add to a page-level preload list: first-screen subsets
/// minus the ones `base.html` already preloads.
#[must_use]
pub fn page_preload_subsets(subsets: &[FontSubset], text: &str, already: &[u32]) -> Vec<u32> {
    if subsets.is_empty() {
        return Vec::new();
    }
    subsets_for_text(text, subsets)
        .into_iter()
        .filter(|index| !already.contains(index))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSS: &str = r"
@font-face {
  font-family: 'LXGW WenKai GB Screen';
  src: url(fonts/lxgw-wenkai-gb-screen/0.woff2) format('woff2');
  unicode-range: U+0000-00FF, U+0131;
}
@font-face {
  font-family: 'LXGW WenKai GB Screen';
  src: url(fonts/lxgw-wenkai-gb-screen/256.woff2) format('woff2');
  unicode-range: U+3000-303F;
}
@font-face {
  font-family: 'Other';
  src: url(fonts/other.woff2) format('woff2');
}
";

    #[test]
    fn parses_subsets_and_ranges() {
        let subsets = load_font_subsets(CSS);
        assert_eq!(subsets.len(), 2);
        let latin = subsets.first().expect("latin subset");
        let fullwidth = subsets.get(1).expect("fullwidth subset");
        assert_eq!(latin.index, 0);
        assert_eq!(latin.ranges, vec![(0x0000, 0x00ff), (0x0131, 0x0131)]);
        assert_eq!(fullwidth.index, 256);
        assert_eq!(fullwidth.ranges, vec![(0x3000, 0x303f)]);
    }

    #[test]
    fn subsets_for_text_ignores_whitespace_and_sorts() {
        let subsets = load_font_subsets(CSS);
        assert_eq!(subsets_for_text("a　、 \n\t", &subsets), vec![0, 256]);
        assert_eq!(subsets_for_text(" \n\t", &subsets), Vec::<u32>::new());
    }

    #[test]
    fn page_preload_drops_theme_defaults() {
        let subsets = load_font_subsets(CSS);
        assert_eq!(page_preload_subsets(&subsets, "a、", &[0]), vec![256]);
        // 256 is itself a theme default, so nothing is added on top.
        assert_eq!(
            page_preload_subsets(&subsets, "a、", &DEFAULT_PRELOAD),
            Vec::<u32>::new()
        );
        assert_eq!(
            page_preload_subsets(&[], "a", &DEFAULT_PRELOAD),
            Vec::<u32>::new()
        );
    }

    #[test]
    fn rendered_text_drops_code_and_keeps_link_text() {
        let text = rendered_markdown_text(
            "---\ntitle: hidden\n---\n# 标题\n\n`code` [链接](https://x) ![图片](a.png)\n```\ncode\n```\n",
        );
        assert!(!text.contains("hidden"));
        assert!(!text.contains("code"));
        assert!(text.contains("标题"));
        assert!(text.contains("链接"));
        assert!(!text.contains("图片"));
    }

    #[test]
    fn rendered_text_strips_explicit_heading_id_attributes() {
        let text = rendered_markdown_text(
            "# 新的提交者 {#xin-de-ti-jiao-zhe}\n\n正文 {#inline} 保留非行尾花括号\n",
        );
        assert!(!text.contains("xin-de-ti-jiao-zhe"), "{text}");
        let first_line = text.lines().next().unwrap_or("");
        assert!(
            !first_line.contains('{') && !first_line.contains('}'),
            "{text}"
        );
        assert!(text.contains("新的提交者"));
        assert!(text.contains("保留非行尾花括号"));
        let inline_keep = rendered_markdown_text("前缀 {#note} 后缀\n");
        assert!(
            inline_keep.contains("{ note}"),
            "only trailing heading ids stripped: {inline_keep}"
        );
    }

    #[test]
    fn removes_only_the_first_horizontal_rule_pair() {
        // The reference rule has no `g` flag: only the first `---`…`---` span
        // goes away. Later rules and the text after them stay visible.
        let text = rendered_markdown_text("前\n\n---\n\n中间\n\n---\n\n后\n\n---\n\n末");
        assert!(!text.contains("中间"), "{text:?}");
        assert!(text.contains('后'), "{text:?}");
        assert!(text.contains('末'), "{text:?}");
    }

    #[test]
    fn removes_text_between_horizontal_rules_like_the_reference() {
        // The YAML-front-matter rule is greedy-by-accident: `^---` matches a
        // horizontal rule, and the lazy body then swallows everything up to the
        // next rule. Parity keeps that behaviour instead of "fixing" it.
        assert_eq!(
            rendered_markdown_text("前\n\n---\n\n中间\n\n---\n\n后"),
            "前\n\n后"
        );
    }

    #[test]
    fn first_screen_text_joins_parts_with_newlines() {
        let text = first_screen_text(
            "标题",
            "# 标题\n\n正文",
            &["标题 {#biao-ti}".to_string()],
            &["侧栏".to_string()],
            &[],
            600,
        );
        assert_eq!(text, "标题\n标题 正文\n标题 {#biao-ti}\n侧栏");
    }

    #[test]
    fn slice_counts_utf16_units_and_keeps_pairs_whole() {
        assert_eq!(slice_utf16_units("abc", 2), "ab");
        // 😀 is two UTF-16 units, so a limit of two stops before it.
        assert_eq!(slice_utf16_units("a😀b", 2), "a");
        assert_eq!(slice_utf16_units("a😀b", 3), "a😀");
        assert_eq!(slice_utf16_units("a😀b", 4), "a😀b");
    }

    #[test]
    fn unicode_range_wildcards_expand_like_css() {
        let css = "@font-face { src: url(fonts/lxgw-wenkai-gb-screen/7.woff2); unicode-range: U+4??, U+00A0-00FF; }";
        let subsets = load_font_subsets(css);
        assert_eq!(subsets.len(), 1);
        assert_eq!(
            subsets.first().expect("wildcard subset").ranges,
            vec![(0x0400, 0x04FF), (0x00A0, 0x00FF)]
        );
    }

    #[test]
    fn js_whitespace_matches_the_javascript_set() {
        assert!(is_js_whitespace('\u{feff}'));
        assert!(is_js_whitespace('\u{3000}'));
        assert!(is_js_whitespace('\u{a0}'));
        assert!(!is_js_whitespace('\u{200b}'));
    }
}
