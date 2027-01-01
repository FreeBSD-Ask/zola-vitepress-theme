#![forbid(unsafe_code)]

//! Pure SUMMARY.md parsing: text in, raw tree plus line diagnostics out.
//!
//! No filesystem access happens here, so link targets stay unresolved strings
//! until [`crate::resolve`] validates them.

use std::sync::OnceLock;

use pulldown_cmark::{Event, Options, Parser};
use regex::Regex;

use crate::diagnostic::Diagnostic;

/// Maximum list nesting kept from SUMMARY.md.
///
/// The tree is walked recursively by resolution, validation, serialization
/// and the theme templates, so an adversarial SUMMARY with tens of thousands
/// of indentation levels would overflow the stack. Real `GitBook` navigation
/// stays far below this; deeper entries are dropped with one `GB008`.
const MAX_DEPTH: usize = 64;

/// A parsed SUMMARY before link resolution.
#[derive(Debug, Clone, Default)]
pub struct RawSummary {
    /// Groups in source order, including an implicit leading group only when
    /// it actually holds items.
    pub groups: Vec<RawGroup>,
}

/// One `#`/`##` group.
#[derive(Debug, Clone, Default)]
pub struct RawGroup {
    /// Heading text with inline Markdown stripped; empty for the implicit
    /// leading group.
    pub title: String,
    /// One-based line of the heading, or 0 for the implicit leading group.
    pub line: usize,
    /// Heading level that opened the group: 1 for `#`, 2 for `##`, 0 for the
    /// implicit leading group. Used to mark the SUMMARY root wrapper.
    pub level: u8,
    /// Direct child entries of this group.
    pub items: Vec<RawNode>,
}

/// One list entry, possibly with indented children.
#[derive(Debug, Clone, Default)]
pub struct RawNode {
    /// Entry text with inline Markdown stripped.
    pub title: String,
    /// Raw link target, still unvalidated.
    pub target: Option<String>,
    /// One-based SUMMARY line of the entry.
    pub line: usize,
    /// Indented child entries.
    pub children: Vec<RawNode>,
}

struct ArenaNode {
    title: String,
    target: Option<String>,
    line: usize,
    children: Vec<usize>,
}

struct GroupBuilder {
    title: String,
    line: usize,
    level: u8,
    roots: Vec<usize>,
}

enum HeadingOutcome {
    Group { title: String, level: u8 },
    Unsupported,
    NotAHeading,
}

struct ParsedItem {
    indent: usize,
    title: String,
    target: Option<String>,
}

/// Parse SUMMARY text.
///
/// `diagnostic_path` is copied into diagnostics, normally the SUMMARY.md path
/// as shown to the user.
#[must_use]
pub fn parse(summary: &str, diagnostic_path: &str) -> (RawSummary, Vec<Diagnostic>) {
    // A UTF-8 BOM would otherwise hide the leading `#` and turn the first
    // group into an unrecognized line.
    let summary = summary.strip_prefix('\u{feff}').unwrap_or(summary);
    let mut diagnostics = Vec::new();
    let mut arena: Vec<ArenaNode> = Vec::new();
    let mut groups = vec![GroupBuilder {
        title: String::new(),
        line: 0,
        level: 0,
        roots: Vec::new(),
    }];
    let mut current_group = 0usize;
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut depth_limit_warned = false;
    let fenced_lines = crate::syntax::fenced_code_lines(summary);

    for (index, raw_line) in summary.lines().enumerate() {
        let line_no = index.saturating_add(1);
        if fenced_lines.contains(&line_no) {
            continue;
        }
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.trim().is_empty() {
            continue;
        }

        match parse_heading(line, line_no, diagnostic_path, &mut diagnostics) {
            HeadingOutcome::Group { title, level } => {
                let group_index = groups.len();
                groups.push(GroupBuilder {
                    title,
                    line: line_no,
                    level,
                    roots: Vec::new(),
                });
                current_group = group_index;
                stack.clear();
                continue;
            }
            HeadingOutcome::Unsupported => continue,
            HeadingOutcome::NotAHeading => {}
        }

        let Some(item) = parse_item(line, line_no, diagnostic_path, &mut diagnostics) else {
            continue;
        };

        while let Some(&(top_indent, _)) = stack.last() {
            if item.indent <= top_indent {
                stack.pop();
            } else {
                break;
            }
        }

        if stack.len() >= MAX_DEPTH {
            if !depth_limit_warned {
                depth_limit_warned = true;
                diagnostics.push(Diagnostic::warning(
                    "GB008",
                    diagnostic_path,
                    Some(line_no),
                    format!("SUMMARY 嵌套超过 {MAX_DEPTH} 层，更深的条目已丢弃"),
                ));
            }
            continue;
        }

        let node_index = arena.len();
        arena.push(ArenaNode {
            title: item.title,
            target: item.target,
            line: line_no,
            children: Vec::new(),
        });

        if let Some(&(_, parent)) = stack.last() {
            // `parent` was pushed into `arena` before being stored on the stack.
            if let Some(parent_node) = arena.get_mut(parent) {
                parent_node.children.push(node_index);
            }
        } else if let Some(group) = groups.get_mut(current_group) {
            // `current_group` is either 0 or the index of the last pushed group.
            group.roots.push(node_index);
        }
        stack.push((item.indent, node_index));
    }

    if crate::syntax::unclosed_fence(summary) {
        diagnostics.push(Diagnostic::warning(
            "GB008",
            diagnostic_path,
            Some(summary.lines().count().max(1)),
            "SUMMARY 结束时围栏代码块仍未闭合，其后内容已跳过",
        ));
    }

    let raw_groups = finish_groups(groups, &arena);
    (RawSummary { groups: raw_groups }, diagnostics)
}

fn parse_heading(
    line: &str,
    line_no: usize,
    diagnostic_path: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> HeadingOutcome {
    let Some(captures) = heading_regex().captures(line) else {
        return HeadingOutcome::NotAHeading;
    };
    let level = captures
        .get(1)
        .map_or(0, |m| u8::try_from(m.as_str().len()).unwrap_or(u8::MAX));
    let text = captures.get(2).map_or("", |m| m.as_str());
    let title = strip_inline_markdown(text);
    if level >= 3 {
        diagnostics.push(Diagnostic::warning(
            "GB008",
            diagnostic_path,
            Some(line_no),
            format!(
                "不支持的标题层级 {}（v1 只把 # 与 ## 定义为分组）",
                "#".repeat(usize::from(level))
            ),
        ));
        return HeadingOutcome::Unsupported;
    }
    HeadingOutcome::Group { title, level }
}

fn parse_item(
    line: &str,
    line_no: usize,
    diagnostic_path: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ParsedItem> {
    if separator_regex().is_match(line) {
        diagnostics.push(Diagnostic::warning(
            "GB009",
            diagnostic_path,
            Some(line_no),
            "SUMMARY 分隔线已丢弃（TOC v1 不表达分隔线）",
        ));
        return None;
    }

    let Some(item_captures) = item_regex().captures(line) else {
        diagnostics.push(Diagnostic::warning(
            "GB008",
            diagnostic_path,
            Some(line_no),
            "无法识别的 SUMMARY 行，已忽略",
        ));
        return None;
    };

    let indent_raw = item_captures.get(1).map_or("", |m| m.as_str());
    let body = item_captures.get(2).map_or("", |m| m.as_str()).trim();
    let indent = indent_width(indent_raw);

    let (title, target) = if let Some((text, target)) = split_link_target(body) {
        (strip_inline_markdown(text), Some(target.to_string()))
    } else {
        if body.contains("](") {
            diagnostics.push(Diagnostic::warning(
                "GB008",
                diagnostic_path,
                Some(line_no),
                "列表项的链接必须占满整行，已按纯文本处理",
            ));
        }
        (strip_inline_markdown(body), None)
    };

    Some(ParsedItem {
        indent,
        title,
        target,
    })
}

fn finish_groups(groups: Vec<GroupBuilder>, arena: &[ArenaNode]) -> Vec<RawGroup> {
    groups
        .into_iter()
        .map(|group| RawGroup {
            title: group.title,
            line: group.line,
            level: group.level,
            items: group
                .roots
                .iter()
                .filter_map(|&root| build_node(root, arena))
                .collect(),
        })
        // Drop the implicit leading group when SUMMARY.md starts with a
        // heading; keep an untitled group that actually holds items.
        .filter(|group| !group.title.is_empty() || !group.items.is_empty())
        .collect()
}

fn build_node(index: usize, arena: &[ArenaNode]) -> Option<RawNode> {
    let node = arena.get(index)?;
    Some(RawNode {
        title: node.title.clone(),
        target: node.target.clone(),
        line: node.line,
        children: node
            .children
            .iter()
            .filter_map(|&child| build_node(child, arena))
            .collect(),
    })
}

fn indent_width(indent: &str) -> usize {
    indent.chars().map(|c| if c == '\t' { 2 } else { 1 }).sum()
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn heading_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(#{1,6})\s+(.+?)\s*$").expect("heading regex is valid"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn separator_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*(?:\*\*\*|---|___)\s*$").expect("separator regex is valid"))
}

#[expect(
    clippy::expect_used,
    reason = "正则字面量为常量且已人工校验，构造失败属于程序缺陷"
)]
fn item_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(\s*)(?:[*+-]|\d{1,9}[.)])\s+(.*)$").expect("item regex is valid")
    })
}

/// Split a SUMMARY list item body `[title](target "optional title")`.
///
/// Follows CommonMark closely enough for navigation files: balanced brackets
/// in the title, balanced parentheses / `<...>` / quoted titles in the
/// destination, and backslash escapes.
fn split_link_target(body: &str) -> Option<(&str, &str)> {
    let body = body.trim();
    if !body.starts_with('[') {
        return None;
    }
    let bytes = body.as_bytes();
    let mut depth = 0usize;
    let mut title_end = None;
    let mut i = 0usize;
    while let Some(&byte) = bytes.get(i) {
        match byte {
            b'\\' => {
                i = i.saturating_add(2);
                continue;
            }
            b'[' => depth = depth.saturating_add(1),
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    title_end = Some(i);
                    break;
                }
            }
            _ => {}
        }
        i = i.saturating_add(1);
    }
    let title_end = title_end?;
    if bytes.get(title_end.saturating_add(1)) != Some(&b'(') {
        return None;
    }
    let start = title_end.saturating_add(2);
    let mut depth = 1usize;
    let mut in_angle = false;
    let mut quote: Option<u8> = None;
    let mut end = None;
    let mut j = start;
    while let Some(&byte) = bytes.get(j) {
        if byte == b'\\' {
            j = j.saturating_add(2);
            continue;
        }
        if let Some(active) = quote {
            if byte == active {
                quote = None;
            }
            j = j.saturating_add(1);
            continue;
        }
        if in_angle {
            if byte == b'>' {
                in_angle = false;
            }
            j = j.saturating_add(1);
            continue;
        }
        match byte {
            b'<' => in_angle = true,
            b'"' | b'\'' => quote = Some(byte),
            b'(' => depth = depth.saturating_add(1),
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end = Some(j);
                    break;
                }
            }
            _ => {}
        }
        j = j.saturating_add(1);
    }
    let end = end?;
    if !body
        .get(end.saturating_add(1)..)
        .unwrap_or("")
        .trim()
        .is_empty()
    {
        return None;
    }
    let title = body.get(1..title_end)?;
    let target = parse_link_destination(body.get(start..end)?.trim())?;
    Some((title, target))
}

fn parse_link_destination(inner: &str) -> Option<&str> {
    if inner.is_empty() {
        return Some("");
    }
    if let Some(rest) = inner.strip_prefix('<') {
        let close = rest.find('>')?;
        let target = rest.get(..close)?;
        let trailing = rest.get(close.checked_add(1)?..)?.trim();
        if !trailing.is_empty() && !is_link_title(trailing) {
            return None;
        }
        return Some(target);
    }
    if let Some(index) = inner.find(char::is_whitespace) {
        let (target, trailing) = inner.split_at_checked(index)?;
        if !is_link_title(trailing.trim()) {
            return None;
        }
        Some(target)
    } else {
        Some(inner)
    }
}

fn is_link_title(value: &str) -> bool {
    let bytes = value.as_bytes();
    let Some(&first) = bytes.first() else {
        return true;
    };
    match first {
        b'"' | b'\'' => bytes.len() >= 2 && bytes.last() == Some(&first),
        b'(' => bytes.len() >= 2 && bytes.last() == Some(&b')'),
        _ => false,
    }
}

/// Strip inline Markdown from a title, keeping only plain text.
///
/// Uses `pulldown-cmark`'s CommonMark event stream instead of regexes so HTML
/// tags are stripped (`Event::InlineHtml`/`Html`) while autolinks like
/// `<jbo@freebsd.org>` and `<https://freebsd.org>` survive as their text
/// (`Event::Text`). Previously `<[^>]+>` deleted email autolinks wholesale,
/// turning `Joel Bodenmann (<jbo@freebsd.org>)` into `Joel Bodenmann ()`.
/// Emphasis/strong/strikethrough markers disappear, code spans keep their
/// literal text (including `*`/`` ` `` content), links keep their text, images
/// keep their alt text, backslash escapes and HTML entities are decoded by the
/// parser, and HTML tags without inner events vanish.
#[must_use]
pub fn strip_inline_markdown(text: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);
    let mut out = String::with_capacity(text.len());
    for event in Parser::new_ext(text, options) {
        match event {
            Event::Text(value) | Event::Code(value) => out.push_str(&value),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            _ => {}
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    fn group_at(raw: &RawSummary, index: usize) -> &RawGroup {
        raw.groups.get(index).expect("group index in range")
    }

    fn item_at(group: &RawGroup, index: usize) -> &RawNode {
        group.items.get(index).expect("item index in range")
    }

    fn child_at(node: &RawNode, index: usize) -> &RawNode {
        node.children.get(index).expect("child index in range")
    }

    fn diag_at(diagnostics: &[Diagnostic], index: usize) -> &Diagnostic {
        diagnostics.get(index).expect("diagnostic index in range")
    }

    #[test]
    fn parses_groups_and_items_in_order() {
        let summary = "# Book\n\n* [Intro](README.md)\n\n## Part\n\n* [A](a.md)\n";
        let (raw, diagnostics) = parse(summary, "SUMMARY.md");
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(raw.groups.len(), 2);
        assert_eq!(group_at(&raw, 0).title, "Book");
        assert_eq!(group_at(&raw, 0).line, 1);
        assert_eq!(item_at(group_at(&raw, 0), 0).title, "Intro");
        assert_eq!(
            item_at(group_at(&raw, 0), 0).target.as_deref(),
            Some("README.md")
        );
        assert_eq!(group_at(&raw, 1).title, "Part");
        assert_eq!(item_at(group_at(&raw, 1), 0).title, "A");
    }

    #[test]
    fn indentation_builds_children_and_tabs_count_as_two_spaces() {
        let summary = "* [A](a.md)\n\t* [B](b.md)\n  * [C](c.md)\n* [D](d.md)\n";
        let (raw, _) = parse(summary, "SUMMARY.md");
        let group = group_at(&raw, 0);
        assert_eq!(group.items.len(), 2);
        assert_eq!(item_at(group, 0).title, "A");
        assert_eq!(item_at(group, 0).children.len(), 2);
        assert_eq!(child_at(item_at(group, 0), 0).title, "B");
        assert_eq!(child_at(item_at(group, 0), 1).title, "C");
        assert_eq!(item_at(group, 1).title, "D");
    }

    #[test]
    fn fenced_blocks_are_skipped_entirely() {
        let summary = "```\n# Not a group\n* [X](x.md)\n```\n* [Y](y.md)\n";
        let (raw, diagnostics) = parse(summary, "SUMMARY.md");
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(raw.groups.len(), 1);
        assert_eq!(group_at(&raw, 0).items.len(), 1);
        assert_eq!(item_at(group_at(&raw, 0), 0).title, "Y");
    }

    #[test]
    fn tilde_fences_are_skipped() {
        let summary = "~~~md\n* [X](x.md)\n~~~\n* [Y](y.md)\n";
        let (raw, diagnostics) = parse(summary, "SUMMARY.md");
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(group_at(&raw, 0).items.len(), 1);
        assert_eq!(item_at(group_at(&raw, 0), 0).title, "Y");
    }

    #[test]
    fn crlf_is_handled() {
        let summary = "# Book\r\n* [A](a.md)\r\n";
        let (raw, diagnostics) = parse(summary, "SUMMARY.md");
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(group_at(&raw, 0).title, "Book");
        assert_eq!(item_at(group_at(&raw, 0), 0).title, "A");
        assert_eq!(
            item_at(group_at(&raw, 0), 0).target.as_deref(),
            Some("a.md")
        );
    }

    #[test]
    fn separators_are_reported_with_gb009() {
        let summary = "* [A](a.md)\n***\n* [B](b.md)\n";
        let (raw, diagnostics) = parse(summary, "SUMMARY.md");
        assert_eq!(group_at(&raw, 0).items.len(), 2);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diag_at(&diagnostics, 0).code, "GB009");
        assert_eq!(diag_at(&diagnostics, 0).line, Some(2));
    }

    #[test]
    fn deeper_headings_are_reported_with_gb008() {
        let summary = "# Book\n### Deep\n";
        let (raw, diagnostics) = parse(summary, "SUMMARY.md");
        assert_eq!(raw.groups.len(), 1);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diag_at(&diagnostics, 0).code, "GB008");
        assert_eq!(diag_at(&diagnostics, 0).line, Some(2));
    }

    #[test]
    fn unrecognized_lines_are_reported_with_gb008() {
        let summary = "# Book\nsome prose\n* [A](a.md)\n";
        let (_, diagnostics) = parse(summary, "SUMMARY.md");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diag_at(&diagnostics, 0).code, "GB008");
        assert_eq!(diag_at(&diagnostics, 0).line, Some(2));
    }

    #[test]
    fn inline_links_must_cover_the_whole_line() {
        let summary = "* [A](a.md) trailing\n";
        let (raw, diagnostics) = parse(summary, "SUMMARY.md");
        let group = group_at(&raw, 0);
        assert_eq!(item_at(group, 0).target, None);
        assert_eq!(item_at(group, 0).title, "A trailing");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diag_at(&diagnostics, 0).code, "GB008");
    }

    #[test]
    fn strips_inline_markdown() {
        assert_eq!(strip_inline_markdown("**Bold** and *it*"), "Bold and it");
        assert_eq!(strip_inline_markdown("[Link](x.md)"), "Link");
        assert_eq!(strip_inline_markdown("![Alt](x.png)"), "Alt");
        assert_eq!(strip_inline_markdown("<b>Hi</b>"), "Hi");
        assert_eq!(strip_inline_markdown("`code`"), "code");
    }

    #[test]
    fn strip_inline_markdown_keeps_email_autolinks_and_code_literals() {
        assert_eq!(
            strip_inline_markdown("新的 Ports 提交者：Joel Bodenmann (<jbo@freebsd.org>)"),
            "新的 Ports 提交者：Joel Bodenmann (jbo@freebsd.org)"
        );
        assert_eq!(
            strip_inline_markdown("见 <https://freebsd.org> 文档"),
            "见 https://freebsd.org 文档"
        );
        assert_eq!(strip_inline_markdown("`a*b` and *em*"), "a*b and em");
        assert_eq!(
            strip_inline_markdown("\\*literal\\* and ~~del~~"),
            "*literal* and del"
        );
        assert_eq!(strip_inline_markdown("a_b_c"), "a_b_c");
        assert_eq!(strip_inline_markdown("Tom &amp; Jerry"), "Tom & Jerry");
        assert_eq!(
            strip_inline_markdown("<span title=\"x\">文字</span><img src=\"y\">"),
            "文字"
        );
    }

    #[test]
    fn empty_heading_is_unsupported() {
        let summary = "#\n";
        let (_, diagnostics) = parse(summary, "SUMMARY.md");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diag_at(&diagnostics, 0).code, "GB008");
    }

    #[test]
    fn plus_and_ordered_markers_and_link_titles_are_supported() {
        let summary =
            "\n+ [Plus](plus.md)\n1. [Ordered](one.md \"title\")\n2) [Angle](<two words.md> 't')\n";
        let (raw, diagnostics) = parse(summary, "SUMMARY.md");
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let group = group_at(&raw, 0);
        assert_eq!(group.items.len(), 3);
        assert_eq!(item_at(group, 0).target.as_deref(), Some("plus.md"));
        assert_eq!(item_at(group, 1).target.as_deref(), Some("one.md"));
        assert_eq!(item_at(group, 2).target.as_deref(), Some("two words.md"));
    }

    #[test]
    fn list_markers_star_and_dash_are_equivalent() {
        let summary = "* [A](a.md)\n- [B](b.md)\n";
        let (raw, _) = parse(summary, "SUMMARY.md");
        assert_eq!(group_at(&raw, 0).items.len(), 2);
    }

    #[test]
    fn utf8_bom_does_not_hide_the_first_heading() {
        let summary = "\u{feff}# Book\n* [A](a.md)\n";
        let (raw, diagnostics) = parse(summary, "SUMMARY.md");
        assert_eq!(raw.groups.len(), 1);
        assert_eq!(group_at(&raw, 0).title, "Book");
        assert_eq!(group_at(&raw, 0).items.len(), 1);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    #[test]
    fn unclosed_fence_is_reported() {
        let summary = "* [A](a.md)\n```\n* [B](b.md)\n";
        let (_, diagnostics) = parse(summary, "SUMMARY.md");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diag_at(&diagnostics, 0).code, "GB008");
    }

    #[test]
    fn nesting_is_capped_at_max_depth() {
        let mut summary = String::new();
        for depth in 0..MAX_DEPTH.saturating_add(5) {
            summary.push_str(&"\t".repeat(depth.saturating_add(1)));
            let _ = writeln!(summary, "* [N{depth}](n{depth}.md)");
        }
        let (raw, diagnostics) = parse(&summary, "SUMMARY.md");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diag_at(&diagnostics, 0).code, "GB008");

        let mut nodes = 1usize;
        let mut node = item_at(group_at(&raw, 0), 0);
        while let Some(child) = node.children.first() {
            nodes = nodes.saturating_add(1);
            node = child;
        }
        assert_eq!(nodes, MAX_DEPTH);
    }
}
