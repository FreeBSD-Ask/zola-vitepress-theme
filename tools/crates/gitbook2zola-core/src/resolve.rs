#![forbid(unsafe_code)]

//! Link resolution: classify targets, validate paths against the book tree,
//! normalize letter case, and build the final `zola-toc` tree.
//!
//! This stage is the only one that touches the filesystem. It never writes:
//! the book directory is treated as read-only input.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use walkdir::WalkDir;
use zola_toc::{TocGroup, TocItem};

use crate::PageEntry;
use crate::diagnostic::Diagnostic;
use crate::parse::{RawGroup, RawNode, RawSummary};

/// Directories never scanned for Markdown, mirroring the reference converter.
const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "themes",
    "public",
    ".gitbook",
    "target",
    "dist",
    "build",
];

/// Internally produced resolved tree plus diagnostics and page lists.
pub(crate) struct Resolved {
    pub groups: Vec<TocGroup>,
    pub diagnostics: Vec<Diagnostic>,
    pub pages: Vec<PageEntry>,
    pub indexes: Vec<PageEntry>,
}

/// Run resolution over a parsed SUMMARY.
pub(crate) fn resolve(raw: &RawSummary, source_root: &Path, diagnostic_path: &str) -> Resolved {
    let mut resolver = Resolver {
        diagnostic_path,
        case_index: build_case_index(source_root),
        seen_keys: HashSet::new(),
        diagnostics: Vec::new(),
        pages: Vec::new(),
        indexes: Vec::new(),
    };

    let mut groups = Vec::new();
    let mut first_level: Option<u8> = None;
    for group in &raw.groups {
        if let Some(resolved) = resolver.resolve_group(group) {
            if first_level.is_none() {
                first_level = Some(group.level);
            }
            groups.push(resolved);
        }
    }

    let Resolver {
        mut diagnostics,
        pages,
        indexes,
        ..
    } = resolver;
    let mut groups = nest_groups(groups, &mut diagnostics, diagnostic_path);
    // The SUMMARY `#` heading is the root wrapper: the theme hides its title
    // row and renders the items directly. Nested `##` groups remain visible.
    if groups.len() == 1
        && first_level == Some(1)
        && let Some(first) = groups.first_mut()
    {
        first.root = Some(true);
    }

    Resolved {
        groups,
        diagnostics,
        pages,
        indexes,
    }
}

struct Resolver<'a> {
    diagnostic_path: &'a str,
    case_index: BTreeMap<String, Vec<String>>,
    seen_keys: HashSet<String>,
    diagnostics: Vec<Diagnostic>,
    pages: Vec<PageEntry>,
    indexes: Vec<PageEntry>,
}

enum TargetKind {
    Drop,
    External(String),
    Internal {
        source_rel: String,
        key: String,
        anchor: Option<String>,
    },
}

impl Resolver<'_> {
    fn resolve_group(&mut self, group: &RawGroup) -> Option<TocGroup> {
        let items: Vec<TocItem> = group
            .items
            .iter()
            .filter_map(|node| self.resolve_node(node))
            .collect();
        if items.is_empty() {
            // The implicit leading group (line 0, empty title) is expected to
            // be empty when the SUMMARY starts with a heading.
            if !group.title.is_empty() {
                self.warn(
                    group.line.max(1),
                    "GB008",
                    format!("分组“{}”没有有效条目，已丢弃", group.title),
                );
            }
            return None;
        }

        let keys = collect_keys(&items);
        Some(TocGroup {
            title: group.title.clone(),
            titles: None,
            collapsed: None,
            keys,
            root: None,
            link: None,
            items,
        })
    }

    fn resolve_node(&mut self, node: &RawNode) -> Option<TocItem> {
        if let Some(target) = &node.target {
            match self.classify_target(target, node.line) {
                TargetKind::Drop => None,
                TargetKind::External(href) => {
                    if !node.children.is_empty() {
                        self.warn(node.line, "GB008", "外链条目不能带子项，子项已丢弃");
                    }
                    let title = self.non_empty_title(&node.title, "未命名", node.line);
                    Some(TocItem {
                        title,
                        titles: None,
                        path: None,
                        href: Some(href),
                        key: None,
                        keys: None,
                        collapsed: None,
                        children: None,
                    })
                }
                TargetKind::Internal {
                    source_rel,
                    key,
                    anchor,
                } => {
                    let title = if node.title.is_empty() {
                        file_stem(&source_rel)
                    } else {
                        node.title.clone()
                    };
                    let title = if title.is_empty() {
                        file_stem(&key)
                    } else {
                        title
                    };
                    let path = format!("@/{key}");
                    let page = PageEntry {
                        title: title.clone(),
                        key: key.clone(),
                        path: path.clone(),
                        source_rel,
                        anchor,
                        line: node.line,
                    };
                    if is_index_key(&key) {
                        self.indexes.push(page);
                    } else {
                        self.pages.push(page);
                    }

                    let children = self.resolve_children(&node.children);
                    let keys = collect_item_keys(&key, &children);
                    Some(TocItem {
                        title,
                        titles: None,
                        path: Some(path),
                        href: None,
                        key: Some(key),
                        keys,
                        collapsed: None,
                        children: optional_children(children),
                    })
                }
            }
        } else {
            let children = self.resolve_children(&node.children);
            if children.is_empty() {
                self.warn(node.line, "GB008", "无链接条目必须带子项，已丢弃");
                return None;
            }
            let title = self.non_empty_title(&node.title, "未命名", node.line);
            let keys = collect_keys(&children);
            Some(TocItem {
                title,
                titles: None,
                path: None,
                href: None,
                key: None,
                keys,
                collapsed: None,
                children: Some(children),
            })
        }
    }

    fn resolve_children(&mut self, children: &[RawNode]) -> Vec<TocItem> {
        children
            .iter()
            .filter_map(|child| self.resolve_node(child))
            .collect()
    }

    fn non_empty_title(&mut self, title: &str, fallback: &str, line: usize) -> String {
        if title.is_empty() {
            self.warn(line, "GB008", format!("条目标题为空，已用“{fallback}”代替"));
            fallback.to_string()
        } else {
            title.to_string()
        }
    }

    fn classify_target(&mut self, raw: &str, line: usize) -> TargetKind {
        let raw = raw.trim();
        if raw.is_empty() {
            self.error(line, "GB005", "SUMMARY 链接目标为空");
            return TargetKind::Drop;
        }
        if raw.contains('\\') {
            self.error(line, "GB001", format!("链接目标含反斜杠，已拒绝: {raw}"));
            return TargetKind::Drop;
        }
        if raw.starts_with("//") {
            self.error(
                line,
                "GB002",
                format!("v1 不允许协议相对链接，已丢弃: {raw}"),
            );
            return TargetKind::Drop;
        }
        if is_windows_drive(raw) {
            self.error(line, "GB001", format!("SUMMARY 中不允许盘符路径: {raw}"));
            return TargetKind::Drop;
        }
        if let Some(scheme) = scheme_of(raw) {
            let lower = scheme.to_ascii_lowercase();
            if matches!(lower.as_str(), "http" | "https" | "mailto" | "tel") {
                // The schema requires a lowercase scheme; normalize instead of
                // rejecting an otherwise valid external link.
                let rest = raw.strip_prefix(scheme).unwrap_or(raw);
                let normalized = format!("{lower}{rest}");
                return TargetKind::External(normalized);
            }
            self.error(
                line,
                "GB002",
                format!("不安全的链接 scheme {scheme}，已丢弃: {raw}"),
            );
            return TargetKind::Drop;
        }
        if raw.starts_with('/') {
            self.error(line, "GB001", format!("SUMMARY 中不允许绝对路径: {raw}"));
            return TargetKind::Drop;
        }

        let (path_and_query, anchor) = match raw.split_once('#') {
            Some((path, anchor)) => (path, Some(anchor.to_string())),
            None => (raw, None),
        };
        let (path_part, query) = match path_and_query.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (path_and_query, None),
        };
        if query.is_some() {
            self.warn(
                line,
                "GB008",
                format!("链接的查询串已丢弃（v1 不表达查询串）: {raw}"),
            );
        }

        let decoded = percent_decode(path_part);
        let normalized = match normalize_relative(&decoded) {
            Ok(path) => path,
            Err(reason) => {
                self.error(line, "GB001", format!("链接路径非法（{reason}）: {raw}"));
                return TargetKind::Drop;
            }
        };
        if !is_markdown_path(&normalized) {
            self.error(
                line,
                "GB005",
                format!("SUMMARY 目标必须是 .md 文件，已跳过: {raw}"),
            );
            return TargetKind::Drop;
        }

        let Some(source_rel) = self.lookup_case(&normalized, line) else {
            return TargetKind::Drop;
        };
        let key = content_path_for_source(&source_rel);
        if !is_safe_page_key(&key) {
            self.error(
                line,
                "GB001",
                format!("页面路径包含不允许的字符或保留名，已跳过: {key}"),
            );
            return TargetKind::Drop;
        }
        if !self.seen_keys.insert(key.clone()) {
            self.error(line, "GB004", format!("重复 key: {key}"));
            return TargetKind::Drop;
        }

        TargetKind::Internal {
            source_rel,
            key,
            anchor,
        }
    }

    fn lookup_case(&mut self, target: &str, line: usize) -> Option<String> {
        let candidates = if let Some(candidates) = self.case_index.get(&target.to_lowercase()) {
            candidates.clone()
        } else {
            self.error(line, "GB005", format!("SUMMARY 引用的文件不存在: {target}"));
            return None;
        };

        let exact = candidates
            .iter()
            .find(|candidate| candidate.as_str() == target);
        if candidates.len() > 1 {
            let message = format!(
                "大小写冲突：存在多个仅大小写不同的文件（{}）: {target}",
                candidates.join(", ")
            );
            if exact.is_none() {
                self.error(line, "GB007", message);
            } else {
                self.warn(line, "GB007", message);
            }
        }
        match (exact, candidates.len()) {
            (Some(candidate), _) => Some(candidate.clone()),
            (None, 1) => candidates.first().cloned(),
            (None, _) => None,
        }
    }

    fn error(&mut self, line: usize, code: &str, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic::error(
            code,
            self.diagnostic_path,
            Some(line),
            message,
        ));
    }

    fn warn(&mut self, line: usize, code: &str, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic::warning(
            code,
            self.diagnostic_path,
            Some(line),
            message,
        ));
    }
}

/// Apply the reference site's nesting: with several groups, the first titled
/// group becomes the only top-level group and later groups become its
/// title-only children.
fn nest_groups(
    groups: Vec<TocGroup>,
    diagnostics: &mut Vec<Diagnostic>,
    diagnostic_path: &str,
) -> Vec<TocGroup> {
    if groups.len() <= 1 || groups.first().is_some_and(|group| group.title.is_empty()) {
        return groups;
    }

    let mut iter = groups.into_iter();
    let Some(head) = iter.next() else {
        return Vec::new();
    };
    let mut items = head.items;
    for group in iter {
        let TocGroup {
            title,
            titles,
            collapsed,
            keys,
            items: children,
            ..
        } = group;
        let title = if title.is_empty() {
            diagnostics.push(Diagnostic::warning(
                "GB008",
                diagnostic_path,
                None,
                "分组标题为空，已用“未命名”代替",
            ));
            "未命名".to_string()
        } else {
            title
        };
        items.push(TocItem {
            title,
            titles,
            path: None,
            href: None,
            key: None,
            keys,
            collapsed,
            children: Some(children),
        });
    }

    let keys = collect_keys(&items);
    vec![TocGroup {
        title: head.title,
        titles: head.titles,
        collapsed: head.collapsed,
        keys,
        root: head.root,
        link: head.link,
        items,
    }]
}

fn optional_children(children: Vec<TocItem>) -> Option<Vec<TocItem>> {
    if children.is_empty() {
        None
    } else {
        Some(children)
    }
}

fn collect_item_keys(key: &str, children: &[TocItem]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    push_unique(&mut out, &mut seen, key);
    walk_keys(children, &mut out, &mut seen);
    if out.is_empty() { None } else { Some(out) }
}

fn collect_keys(items: &[TocItem]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    walk_keys(items, &mut out, &mut seen);
    if out.is_empty() { None } else { Some(out) }
}

fn walk_keys(items: &[TocItem], out: &mut Vec<String>, seen: &mut HashSet<String>) {
    for item in items {
        if let Some(key) = &item.key {
            push_unique(out, seen, key);
        }
        if let Some(keys) = &item.keys {
            for key in keys {
                push_unique(out, seen, key);
            }
        }
        if let Some(children) = &item.children {
            walk_keys(children, out, seen);
        }
    }
}

fn push_unique(out: &mut Vec<String>, seen: &mut HashSet<String>, key: &str) {
    if seen.insert(key.to_string()) {
        out.push(key.to_string());
    }
}

/// URL target policy shared by Markdown links and raw HTML attributes.
///
/// Browsers ignore ASCII whitespace/control characters when resolving a scheme
/// (`java\tscript:` still executes), so the probe strips them first. Relative
/// targets (including `/root`, `#fragment`, `?query` and `//host/path` when no
/// scheme is present) are accepted; a scheme must be on the content allowlist.
/// `data:`, `blob:`, `javascript:`, `file:`, `intent:` and unknown schemes are
/// rejected. Images handle `data:image/` separately where the contract allows.
#[must_use]
pub fn is_safe_url_target(target: &str) -> bool {
    let probe: String = target
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    let Some(first) = probe.chars().next() else {
        return true;
    };
    if !first.is_ascii_alphabetic() {
        return true;
    }
    let mut colon = None;
    for (index, ch) in probe.char_indices().skip(1) {
        if ch == ':' {
            colon = Some(index);
            break;
        }
        if !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')) {
            return true;
        }
    }
    let Some(index) = colon else {
        return true;
    };
    let Some(scheme_raw) = probe.get(..index) else {
        return false;
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    matches!(scheme.as_str(), "http" | "https" | "mailto" | "tel")
}

/// A single path segment that is safe to place in Markdown links, TOC JSON and
/// output file paths. Unicode letters (CJK names) are allowed; whitespace,
/// control characters, Markdown/HTML metacharacters, Windows-reserved names
/// and trailing dots/spaces are rejected. `page_url` writes keys verbatim
/// into Markdown `@/` targets (Zola resolves those by path, not percent
/// encoding), so `)` or whitespace in a filename would otherwise break out of
/// the link syntax after sanitization has already run.
#[must_use]
pub fn is_safe_path_segment(segment: &str) -> bool {
    if segment.is_empty() || segment == "." || segment == ".." {
        return false;
    }
    if segment.ends_with('.') || segment.ends_with(' ') {
        return false;
    }
    if segment.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(
                c,
                '\\' | '/'
                    | ':'
                    | '<'
                    | '>'
                    | '"'
                    | '\''
                    | '|'
                    | '?'
                    | '*'
                    | '#'
                    | '%'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '{'
                    | '}'
                    | '&'
                    | ','
                    | ';'
                    | '='
                    | '@'
                    | '!'
                    | '~'
                    | '^'
                    | '`'
            )
    }) {
        return false;
    }
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem
                .as_bytes()
                .get(3)
                .is_some_and(|byte| byte.is_ascii_digit() && *byte != b'0'));
    !reserved
}

/// `true` when every slash-separated segment of `key` passes
/// [`is_safe_path_segment`].
pub fn is_safe_page_key(key: &str) -> bool {
    !key.is_empty() && key.split('/').all(is_safe_path_segment)
}

/// Map `README.md`/`index.md` to `_index.md` while keeping other paths.
#[must_use]
pub fn content_path_for_source(source_rel: &str) -> String {
    let (parent, file) = match source_rel.rsplit_once('/') {
        Some((parent, file)) => (Some(parent), file),
        None => (None, source_rel),
    };
    if file.eq_ignore_ascii_case("readme.md") || file.eq_ignore_ascii_case("index.md") {
        match parent {
            Some(parent) => format!("{parent}/_index.md"),
            None => "_index.md".to_string(),
        }
    } else {
        source_rel.to_string()
    }
}

fn is_index_key(key: &str) -> bool {
    key.rsplit('/').next() == Some("_index.md")
}

fn file_stem(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    match file.rfind('.') {
        Some(index) => file.get(..index).unwrap_or(file).to_string(),
        None => file.to_string(),
    }
}

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "SUMMARY 目标按契约只接受精确的小写 .md 后缀"
)]
fn is_markdown_path(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.ends_with(".md") && file.len() > 3
}

/// `C:/book/a.md` is not a URL scheme; classify it as a path before the
/// generic scheme check so it reports `GB001` instead of `GB002`.
fn is_windows_drive(target: &str) -> bool {
    let bytes = target.as_bytes();
    bytes.len() >= 2
        && bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1) == Some(&b':')
        && (bytes.len() == 2
            || bytes
                .get(2)
                .is_some_and(|byte| *byte == b'/' || *byte == b'\\'))
}

pub(crate) fn scheme_of(target: &str) -> Option<&str> {
    let index = target.find(':')?;
    let scheme = target.get(..index)?;
    let mut chars = scheme.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    Some(scheme)
}

fn normalize_relative(path: &str) -> Result<String, &'static str> {
    if path.is_empty() {
        return Err("空路径");
    }
    if path.starts_with('/') {
        return Err("绝对路径");
    }
    let mut parts: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" => return Err("空路径段"),
            "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err("越界");
                }
            }
            value => parts.push(value),
        }
    }
    if parts.is_empty() {
        return Err("空路径");
    }
    Ok(parts.join("/"))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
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
            out.push(high.saturating_mul(16).saturating_add(low));
            index = index.saturating_add(3);
            continue;
        }
        out.push(byte);
        index = index.saturating_add(1);
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte.saturating_sub(b'0')),
        b'a'..=b'f' => Some(byte.saturating_sub(b'a').saturating_add(10)),
        b'A'..=b'F' => Some(byte.saturating_sub(b'A').saturating_add(10)),
        _ => None,
    }
}

/// How a case-insensitive lookup resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaseResolution {
    /// A candidate matched the target exactly, preserving the on-disk spelling.
    Exact(String),
    /// Exactly one candidate matched after case folding.
    Normalized(String),
    /// Several candidates differ only by letter case.
    Ambiguous,
    /// No candidate exists for the target.
    Missing,
}

/// Pure helper used by tests and the resolver's conflict logic.
#[must_use]
pub fn resolve_case(candidates: &[String], target: &str) -> CaseResolution {
    match candidates {
        [] => CaseResolution::Missing,
        [only] => {
            if only.as_str() == target {
                CaseResolution::Exact(only.clone())
            } else {
                CaseResolution::Normalized(only.clone())
            }
        }
        _ => CaseResolution::Ambiguous,
    }
}

fn build_case_index(source_root: &Path) -> BTreeMap<String, Vec<String>> {
    let mut index: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let walker = WalkDir::new(source_root)
        .follow_links(false)
        .into_iter()
        .filter_entry(should_visit);

    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !has_md_extension(path) {
            continue;
        }
        let Ok(relative) = path.strip_prefix(source_root) else {
            continue;
        };
        let relative = to_posix(relative);
        if relative.is_empty() {
            continue;
        }
        index
            .entry(relative.to_lowercase())
            .or_default()
            .push(relative);
    }

    for candidates in index.values_mut() {
        candidates.sort();
    }
    index
}

fn should_visit(entry: &walkdir::DirEntry) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    let name = entry.file_name().to_string_lossy();
    if name.starts_with('.') {
        return false;
    }
    if entry.file_type().is_dir() && SKIP_DIRS.contains(&name.as_ref()) {
        return false;
    }
    true
}

fn has_md_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

fn to_posix(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;
    use crate::parse::parse;

    fn book(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempdir().expect("tempdir");
        for (relative, content) in files {
            let path = dir.path().join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("mkdir");
            }
            fs::write(path, content).expect("write");
        }
        dir
    }

    fn resolve_text(summary: &str, root: &Path) -> Resolved {
        let (raw, _) = parse(summary, "SUMMARY.md");
        resolve(&raw, root, "SUMMARY.md")
    }

    fn group_at(parsed: &Resolved, index: usize) -> &TocGroup {
        parsed.groups.get(index).expect("group index in range")
    }

    fn item_at(group: &TocGroup, index: usize) -> &TocItem {
        group.items.get(index).expect("item index in range")
    }

    fn page_at(pages: &[PageEntry], index: usize) -> &PageEntry {
        pages.get(index).expect("page index in range")
    }

    fn index_at(indexes: &[PageEntry], index: usize) -> &PageEntry {
        indexes.get(index).expect("index entry in range")
    }

    fn diag_at(diagnostics: &[Diagnostic], index: usize) -> &Diagnostic {
        diagnostics.get(index).expect("diagnostic index in range")
    }

    #[test]
    fn external_links_become_href_without_pages() {
        let dir = book(&[]);
        let parsed = resolve_text(
            "* [Web](https://example.com)\n* [Mail](mailto:a@example.com)\n* [Tel](tel:123)\n",
            dir.path(),
        );
        assert!(parsed.diagnostics.is_empty(), "no diagnostics expected");
        assert!(parsed.pages.is_empty(), "external links create no pages");
        let group = group_at(&parsed, 0);
        assert_eq!(
            item_at(group, 0).href.as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            item_at(group, 1).href.as_deref(),
            Some("mailto:a@example.com")
        );
        assert_eq!(item_at(group, 2).href.as_deref(), Some("tel:123"));
    }

    #[test]
    fn protocol_relative_and_unsafe_schemes_are_gb002() {
        let dir = book(&[]);
        let parsed = resolve_text(
            "* [A](//example.com/x)\n* [B](javascript:alert(1))\n* [C](data:text/html,x)\n",
            dir.path(),
        );
        assert!(parsed.groups.is_empty(), "all groups should be dropped");
        assert_eq!(parsed.diagnostics.len(), 3);
        assert!(
            parsed.diagnostics.iter().all(|d| d.code == "GB002"),
            "{:?}",
            parsed.diagnostics
        );
        assert!(
            parsed.diagnostics.iter().all(Diagnostic::is_error),
            "{:?}",
            parsed.diagnostics
        );
    }

    #[test]
    fn anchor_is_kept_on_page_but_removed_from_path() {
        let dir = book(&[("guide/a.md", "# A")]);
        let parsed = resolve_text("* [A](guide/a.md#old-id)\n", dir.path());
        assert!(parsed.diagnostics.is_empty(), "no diagnostics expected");
        assert_eq!(parsed.pages.len(), 1);
        assert_eq!(page_at(&parsed.pages, 0).key, "guide/a.md");
        assert_eq!(page_at(&parsed.pages, 0).anchor.as_deref(), Some("old-id"));
        assert_eq!(
            item_at(group_at(&parsed, 0), 0).path.as_deref(),
            Some("@/guide/a.md")
        );
    }

    #[test]
    fn readme_and_index_map_to_section_index() {
        let dir = book(&[("README.md", "# Home"), ("guide/index.md", "# Guide")]);
        let parsed = resolve_text(
            "* [Home](README.md)\n* [Guide](guide/index.md)\n",
            dir.path(),
        );
        assert!(
            parsed.pages.is_empty(),
            "readme/index are not content pages"
        );
        assert_eq!(parsed.indexes.len(), 2);
        assert_eq!(index_at(&parsed.indexes, 0).key, "_index.md");
        assert_eq!(index_at(&parsed.indexes, 1).key, "guide/_index.md");
    }

    #[test]
    fn duplicate_keys_are_gb004_and_dropped() {
        let dir = book(&[("a.md", "# A")]);
        let parsed = resolve_text("* [A](a.md)\n* [Again](a.md)\n", dir.path());
        assert_eq!(parsed.pages.len(), 1);
        assert_eq!(parsed.diagnostics.len(), 1);
        assert_eq!(diag_at(&parsed.diagnostics, 0).code, "GB004");
    }

    #[test]
    fn path_escapes_are_gb001() {
        let dir = book(&[]);
        let parsed = resolve_text(
            "* [A](../outside.md)\n* [B](/absolute.md)\n* [C](dir\\a.md)\n* [D](a//b.md)\n* [E](a.txt)\n",
            dir.path(),
        );
        assert!(parsed.groups.is_empty(), "all groups should be dropped");
        assert_eq!(parsed.diagnostics.len(), 5);
        let first_four = parsed
            .diagnostics
            .get(..4)
            .expect("four leading diagnostics");
        assert!(
            first_four.iter().all(|d| d.code == "GB001"),
            "{first_four:?}"
        );
        assert_eq!(diag_at(&parsed.diagnostics, 4).code, "GB005");
    }

    #[test]
    fn missing_files_are_gb005_and_dropped() {
        let dir = book(&[]);
        let parsed = resolve_text("* [A](missing.md)\n", dir.path());
        assert!(parsed.groups.is_empty(), "all groups should be dropped");
        assert_eq!(parsed.diagnostics.len(), 1);
        assert_eq!(diag_at(&parsed.diagnostics, 0).code, "GB005");
    }

    #[test]
    fn case_is_normalized_to_disk_case() {
        let dir = book(&[("Guide/Page.md", "# Page")]);
        let parsed = resolve_text("* [A](guide/page.md)\n", dir.path());
        assert!(parsed.diagnostics.is_empty(), "no diagnostics expected");
        assert_eq!(parsed.pages.len(), 1);
        assert_eq!(page_at(&parsed.pages, 0).key, "Guide/Page.md");
        assert_eq!(page_at(&parsed.pages, 0).source_rel, "Guide/Page.md");
    }

    #[test]
    fn resolve_case_detects_ambiguity() {
        let candidates = vec!["A.md".to_string(), "a.md".to_string()];
        assert_eq!(resolve_case(&candidates, "a.md"), CaseResolution::Ambiguous);
        assert_eq!(
            resolve_case(&["A.md".to_string()], "a.md"),
            CaseResolution::Normalized("A.md".to_string())
        );
        assert_eq!(
            resolve_case(&["A.md".to_string()], "A.md"),
            CaseResolution::Exact("A.md".to_string())
        );
        assert_eq!(resolve_case(&[], "a.md"), CaseResolution::Missing);
    }

    #[test]
    fn groups_are_nested_into_the_first_titled_group() {
        let dir = book(&[("a.md", "# A"), ("b.md", "# B")]);
        let parsed = resolve_text("# Book\n* [A](a.md)\n## Part\n* [B](b.md)\n", dir.path());
        assert_eq!(parsed.groups.len(), 1);
        let root = group_at(&parsed, 0);
        assert_eq!(root.title, "Book");
        assert_eq!(root.items.len(), 2);
        assert_eq!(item_at(root, 1).title, "Part");
        assert_eq!(item_at(root, 1).path, None);
        assert!(item_at(root, 1).children.is_some());
        assert_eq!(
            root.keys.as_deref(),
            Some(["a.md".to_string(), "b.md".to_string()].as_slice())
        );
    }

    #[test]
    fn group_keys_include_descendants() {
        let dir = book(&[("a.md", "# A"), ("b.md", "# B")]);
        let parsed = resolve_text("## Part\n* [A](a.md)\n  * [B](b.md)\n", dir.path());
        let group = group_at(&parsed, 0);
        assert_eq!(
            group.keys.as_deref(),
            Some(["a.md".to_string(), "b.md".to_string()].as_slice())
        );
        assert_eq!(
            item_at(group, 0).keys.as_deref(),
            Some(["a.md".to_string(), "b.md".to_string()].as_slice())
        );
    }

    #[test]
    fn title_falls_back_to_file_stem() {
        let dir = book(&[("guide/getting-started.md", "# X")]);
        let parsed = resolve_text("* [](guide/getting-started.md)\n", dir.path());
        assert_eq!(item_at(group_at(&parsed, 0), 0).title, "getting-started");
    }

    #[test]
    fn title_only_leaf_is_dropped() {
        let dir = book(&[]);
        let parsed = resolve_text("* Just a label\n", dir.path());
        assert!(parsed.groups.is_empty(), "all groups should be dropped");
        assert_eq!(parsed.diagnostics.len(), 1);
        assert_eq!(diag_at(&parsed.diagnostics, 0).code, "GB008");
    }

    #[test]
    fn title_only_group_is_kept_with_children() {
        let dir = book(&[("a.md", "# A")]);
        let parsed = resolve_text("* Group\n  * [A](a.md)\n", dir.path());
        let group = group_at(&parsed, 0);
        assert_eq!(item_at(group, 0).title, "Group");
        assert_eq!(item_at(group, 0).path, None);
        assert_eq!(item_at(group, 0).children.as_ref().map(Vec::len), Some(1));
    }

    #[test]
    fn percent_encoded_paths_are_decoded() {
        let dir = book(&[("a-b.md", "# A")]);
        let parsed = resolve_text("* [A](a%2Db.md)\n", dir.path());
        assert!(parsed.diagnostics.is_empty(), "no diagnostics expected");
        assert_eq!(page_at(&parsed.pages, 0).key, "a-b.md");
    }

    #[test]
    fn paths_with_spaces_are_rejected() {
        let dir = book(&[("has space.md", "# A")]);
        let parsed = resolve_text("* [A](has%20space.md)\n", dir.path());
        assert!(parsed.pages.is_empty(), "unsafe paths are not pages");
        assert_eq!(diag_at(&parsed.diagnostics, 0).code, "GB001");
    }

    #[test]
    fn unsafe_page_segments_are_rejected() {
        assert!(is_safe_page_key("guide/a.md"));
        assert!(is_safe_page_key("参考/3.7.-c++.md"));
        assert!(!is_safe_page_key("guide/a)b.md"));
        assert!(!is_safe_page_key("guide/has space.md"));
        assert!(!is_safe_page_key("guide/a<b>.md"));
        assert!(!is_safe_page_key("guide/CON.md"));
        assert!(!is_safe_page_key("guide/a.md."));
        assert!(!is_safe_page_key("guide/a%20b.md"));
        assert!(!is_safe_page_key("guide/a\\b.md"));
    }

    #[test]
    fn url_target_allowlist_blocks_schemes_after_whitespace() {
        assert!(is_safe_url_target("https://example.com/a"));
        assert!(is_safe_url_target("../page.md#anchor"));
        assert!(!is_safe_url_target("ftp://host/file"));
        assert!(is_safe_url_target("mailto:a@example.com"));
        assert!(is_safe_url_target("tel:+123"));
        assert!(!is_safe_url_target("java\tscript:alert(1)"));
        assert!(!is_safe_url_target("JaVaScRiPt:alert(1)"));
        assert!(!is_safe_url_target("data:text/html,x"));
        assert!(!is_safe_url_target("file:///etc/passwd"));
        assert!(!is_safe_url_target("blob:https://x/y"));
        assert!(!is_safe_url_target("intent://x"));
    }

    #[test]
    fn content_path_mapping_is_case_insensitive() {
        assert_eq!(content_path_for_source("README.md"), "_index.md");
        assert_eq!(
            content_path_for_source("guide/readme.md"),
            "guide/_index.md"
        );
        assert_eq!(content_path_for_source("guide/INDEX.MD"), "guide/_index.md");
        assert_eq!(content_path_for_source("guide/a.md"), "guide/a.md");
    }
}
