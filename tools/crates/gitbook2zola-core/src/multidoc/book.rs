#![forbid(unsafe_code)]

//! Book model, front-matter emission and sidebar (TOC) building.
//!
//! The single-book converter inside [`crate`] writes its own TOC v1 documents,
//! but a multi-book site must reproduce the *reference* sidebar shape exactly:
//! keys without the `.md` suffix, `children`/`keys` on every node, and the
//! chapter nesting rule. That shape is derived directly from `SUMMARY.md` here,
//! so the aggregate pipeline never parses JSON just to re-serialize it.
//!
//! The same model produces the per-page front matter, because the reference
//! implementation's field order, weights and `nav_key` spelling are part of the
//! byte-level parity contract.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use regex::Regex;
use thiserror::Error;

use crate::font_preload::FontSubset;
use crate::json::{escape_json_string, Json};
use crate::parse::{self, strip_inline_markdown, RawNode};
use crate::resolve::content_path_for_source;

use super::docs::DocSpec;

/// Directories never scanned for pages, mirroring the reference converter.
const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "themes",
    "public",
    ".gitbook",
    "target",
    "dist",
    "build",
];

/// Errors raised while scanning a book.
#[derive(Debug, Error)]
pub enum BookError {
    #[error("无法读取 {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("无法读取目录 {path}: {source}")]
    ReadDirectory {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{title}: SUMMARY.md not found in {path}")]
    MissingSummary { title: String, path: String },
    #[error("{title}: 转换后的书稿缺少 _index.md")]
    MissingRoot { title: String },
    #[error("无法写入 {path}: {source}")]
    Write {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

/// One page of a book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRecord {
    /// Path relative to the book root, with forward slashes.
    pub source_rel: String,
    /// Content path under `content/` (`README.md` → `_index.md`).
    pub content_rel: String,
    /// Sidebar key: `source_rel` without the `.md` suffix.
    pub key: String,
    pub title: String,
    /// `true` for pages listed in SUMMARY.md; those get a weight and a pager.
    pub listed: bool,
    pub weight: i64,
}

impl PageRecord {
    /// `@/` link target of the page.
    pub fn toc_path(&self) -> String {
        format!("@/{}", self.content_rel)
    }
}

/// Section directory metadata: the first chapter group that owns a directory
/// provides its title, and the group index provides its weight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirMeta {
    pub title: String,
    pub weight: i64,
}

/// One sidebar entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocNode {
    pub title: String,
    pub key: Option<String>,
    pub path: Option<String>,
    pub href: Option<String>,
    pub children: Vec<TocNode>,
}

impl TocNode {
    /// Sidebar keys of this node, followed by every descendant key.
    pub fn keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        if let Some(key) = &self.key {
            keys.push(key.clone());
        }
        for child in &self.children {
            keys.extend(child.keys());
        }
        keys
    }

    fn to_json(&self) -> Json {
        let mut entries: Vec<(&str, Json)> = vec![
            ("title", Json::string(&self.title)),
            (
                "children",
                Json::Array(self.children.iter().map(TocNode::to_json).collect()),
            ),
            (
                "keys",
                Json::Array(self.keys().into_iter().map(Json::String).collect()),
            ),
        ];
        if let Some(path) = &self.path {
            entries.push(("path", Json::string(path)));
        } else if let Some(href) = &self.href {
            entries.push(("href", Json::string(href)));
        }
        if let Some(key) = &self.key {
            entries.push(("key", Json::string(key)));
        }
        Json::Object(
            entries
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect(),
        )
    }
}

/// One sidebar group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocGroup {
    pub title: String,
    pub items: Vec<TocNode>,
    /// The SUMMARY `#` wrapper group: the theme hides its title row.
    pub root: bool,
}

impl TocGroup {
    fn keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        for item in &self.items {
            keys.extend(item.keys());
        }
        keys
    }

    fn to_json(&self) -> Json {
        let mut entries = vec![
            ("title", Json::string(&self.title)),
            (
                "items",
                Json::Array(self.items.iter().map(TocNode::to_json).collect()),
            ),
            (
                "keys",
                Json::Array(self.keys().into_iter().map(Json::String).collect()),
            ),
        ];
        if self.root {
            entries.push(("root", Json::Bool(true)));
        }
        Json::object(entries)
    }
}

/// Everything the aggregate pipeline needs to know about one book.
#[derive(Debug, Clone)]
pub struct BookModel {
    /// Pages listed in SUMMARY.md, in sidebar order.
    pub listed: Vec<PageRecord>,
    /// Pages found on disk but missing from SUMMARY.md, in name order.
    pub unlisted: Vec<PageRecord>,
    /// Every SUMMARY entry in document order, duplicates included, followed by
    /// the pages that are missing from SUMMARY.md.
    ///
    /// The reference implementation keeps one record per SUMMARY *entry*
    /// rather than per file: a file listed twice gets two records, and the
    /// file is written with the last one. Weights and the pager therefore
    /// follow the entry positions, not the deduplicated page count.
    pub ordered: Vec<PageRecord>,
    /// Section directory → chapter metadata.
    pub dir_titles: BTreeMap<String, DirMeta>,
    /// Sidebar groups after the reference implementation's root nesting.
    pub groups: Vec<TocGroup>,
    /// Directory names that need a synthetic `_index.md` (no README of their
    /// own), with the weight and title the reference implementation writes.
    pub section_dirs: Vec<(String, DirMeta)>,
    /// Title used for a root section when the book has no root page.
    pub root_title: String,
}

impl BookModel {
    /// Every page of the book: listed first (sidebar order), then the rest.
    pub fn pages(&self) -> impl Iterator<Item = &PageRecord> {
        self.listed.iter().chain(self.unlisted.iter())
    }

    /// Sidebar document for this book, before the slug prefix is applied.
    pub fn toc_json(&self) -> Json {
        Json::object(vec![(
            "groups",
            Json::Array(self.groups.iter().map(TocGroup::to_json).collect()),
        )])
    }
}

/// Scan a book checkout and build its model.
pub fn scan_book(
    source_root: &Path,
    title: &str,
    preset_site_title: &str,
) -> Result<BookModel, BookError> {
    let summary_path = source_root.join("SUMMARY.md");
    if !summary_path.is_file() {
        return Err(BookError::MissingSummary {
            title: title.to_string(),
            path: source_root.display().to_string(),
        });
    }
    let summary_text = fs::read_to_string(&summary_path).map_err(|source| BookError::Read {
        path: summary_path.display().to_string(),
        source,
    })?;
    let all_md = walk_markdown(source_root)?;
    let all_set: BTreeSet<String> = all_md.iter().cloned().collect();

    let (raw, _diagnostics) = parse::parse(&summary_text, "SUMMARY.md");
    let mut dir_titles: BTreeMap<String, DirMeta> = BTreeMap::new();
    let mut listed: Vec<PageRecord> = Vec::new();
    let mut listed_sources: BTreeSet<String> = BTreeSet::new();
    let mut ordered: Vec<PageRecord> = Vec::new();
    let mut groups: Vec<TocGroup> = Vec::new();
    let mut first_level: Option<u8> = None;

    for (group_index, raw_group) in raw.groups.iter().enumerate() {
        if raw_group.title.is_empty() && raw_group.items.is_empty() {
            continue;
        }
        if first_level.is_none() {
            first_level = Some(raw_group.level);
        }
        let items = build_nodes(
            &raw_group.items,
            source_root,
            &all_set,
            &raw_group.title,
            group_index,
            &mut dir_titles,
            &mut listed,
            &mut listed_sources,
            &mut ordered,
        )?;
        groups.push(TocGroup {
            title: raw_group.title.clone(),
            items,
            root: false,
        });
    }

    // Pages missing from SUMMARY.md are still rendered, but they take no
    // weight and no pager slot: the reference implementation writes them with
    // `weight = 0` and without `prev`/`next`, and the pager of the last listed
    // page stops at the last listed page.
    let mut unlisted: Vec<PageRecord> = Vec::new();
    for source_rel in &all_md {
        if is_summary_name(source_rel) || listed_sources.contains(source_rel) {
            continue;
        }
        let content_rel = content_path_for_source(source_rel);
        let title = first_heading(source_root, source_rel);
        unlisted.push(PageRecord {
            source_rel: source_rel.clone(),
            content_rel,
            key: strip_md_suffix(source_rel),
            title,
            listed: false,
            weight: 0,
        });
    }

    // Section directories: the directory of every page, plus every ancestor.
    let mut dirs: BTreeSet<String> = BTreeSet::new();
    for page in listed.iter().chain(unlisted.iter()) {
        let mut current = parent_dir(&page.content_rel);
        while !current.is_empty() {
            dirs.insert(current.clone());
            current = parent_dir(&current);
        }
    }
    let page_indexes: BTreeSet<String> = listed
        .iter()
        .chain(unlisted.iter())
        .filter(|page| is_index_key(&page.content_rel))
        .map(|page| page.content_rel.clone())
        .collect();
    let mut section_dirs: Vec<(String, DirMeta)> = Vec::new();
    for dir in dirs {
        if page_indexes.contains(&format!("{dir}/_index.md")) {
            continue;
        }
        let meta = dir_titles.get(&dir).cloned().unwrap_or_else(|| DirMeta {
            title: dir.rsplit('/').next().unwrap_or(&dir).to_string(),
            weight: 999,
        });
        section_dirs.push((dir, meta));
    }
    // A book without a README still needs a root section; its title comes from
    // the preset, never from the chapter metadata.
    let root_title = if page_indexes.contains("_index.md") {
        String::new()
    } else if preset_site_title.is_empty() {
        // A book without a README still needs a root page; the reference
        // implementation titles it after the site, or "Home" without a preset.
        "Home".to_string()
    } else {
        preset_site_title.to_string()
    };

    let mut groups = nest_toc_roots(groups);
    // The SUMMARY `#` heading is the root wrapper: hide its title row in the
    // theme instead of matching locale-specific wrapper titles in templates.
    if groups.len() == 1 && first_level == Some(1) {
        groups[0].root = true;
    }

    Ok(BookModel {
        listed,
        unlisted,
        ordered,
        dir_titles,
        groups,
        section_dirs,
        root_title,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_nodes(
    nodes: &[RawNode],
    source_root: &Path,
    all_set: &BTreeSet<String>,
    group_title: &str,
    group_index: usize,
    dir_titles: &mut BTreeMap<String, DirMeta>,
    listed: &mut Vec<PageRecord>,
    listed_sources: &mut BTreeSet<String>,
    ordered: &mut Vec<PageRecord>,
) -> Result<Vec<TocNode>, BookError> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        let mut toc_node = TocNode {
            title: node.title.clone(),
            key: None,
            path: None,
            href: None,
            children: Vec::new(),
        };
        if let Some(target) = &node.target {
            let target = target.trim();
            if is_external(target) {
                if is_safe_external(target) {
                    toc_node.href = Some(target.to_string());
                }
            } else {
                let clean = decode_target(strip_fragment(target));
                if clean.to_lowercase().ends_with(".md") {
                    let source_rel = normalize_relative(&clean);
                    if all_set.contains(&source_rel) {
                        let content_rel = content_path_for_source(&source_rel);
                        let key = strip_md_suffix(&source_rel);
                        let title = if toc_node.title.is_empty() {
                            first_heading(source_root, &source_rel)
                        } else {
                            toc_node.title.clone()
                        };
                        toc_node.key = Some(key.clone());
                        toc_node.path = Some(format!("@/{content_rel}"));
                        // The reference implementation creates one record per
                        // SUMMARY entry, so a file listed twice occupies two
                        // slots: the file is written with the last entry, and
                        // its weight is that entry's position. Earlier entries
                        // of the same file still count towards the weights of
                        // the pages that follow.
                        let mut record = PageRecord {
                            source_rel: source_rel.clone(),
                            content_rel: content_rel.clone(),
                            key,
                            title: title.clone(),
                            listed: true,
                            weight: 0,
                        };
                        ordered.push(record.clone());
                        record.weight = ordered.len() as i64;
                        if listed_sources.insert(source_rel.clone()) {
                            listed.push(record);
                        } else if let Some(existing) =
                            listed.iter_mut().find(|page| page.source_rel == source_rel)
                        {
                            existing.title = title.clone();
                            existing.weight = record.weight;
                        }
                        let dir = parent_dir(&content_rel);
                        if !dir.is_empty() && !dir_titles.contains_key(&dir) {
                            dir_titles.insert(
                                dir,
                                DirMeta {
                                    title: group_title.to_string(),
                                    weight: group_index as i64,
                                },
                            );
                        }
                    }
                }
            }
        }
        if toc_node.title.is_empty() && toc_node.path.is_none() {
            // A title-only node with no children and no target is useless in the
            // sidebar; the reference keeps it, so keep it too.
        }
        // The reference implementation walks a group depth-first and visits an
        // item *before* its children, so a parent page takes the slot that
        // comes before the pages nested under it. Visiting the children first
        // would shift every weight and pager link after a nested list.
        toc_node.children = build_nodes(
            &node.children,
            source_root,
            all_set,
            group_title,
            group_index,
            dir_titles,
            listed,
            listed_sources,
            ordered,
        )?;
        out.push(toc_node);
    }
    Ok(out)
}

/// Nest every chapter group inside the leading heading group.
///
/// The reference site renders one level-0 group with level-1 chapter groups
/// under it. The transform only fires when there is more than one group and the
/// first one has a title, which is the normal `# Table of contents` shape.
pub fn nest_toc_roots(groups: Vec<TocGroup>) -> Vec<TocGroup> {
    if groups.len() <= 1 || groups[0].title.is_empty() {
        return groups;
    }
    let mut iter = groups.into_iter();
    let head = iter.next().expect("non-empty");
    let mut items = head.items;
    for group in iter {
        items.push(TocNode {
            title: group.title,
            key: None,
            path: None,
            href: None,
            children: group.items,
        });
    }
    vec![TocGroup {
        title: head.title,
        items,
        root: head.root,
    }]
}

/// Walk the book for Markdown files, sorted, skipping symlinks and build
/// directories.
pub fn walk_markdown(root: &Path) -> Result<Vec<String>, BookError> {
    let mut out = Vec::new();
    walk_markdown_dir(root, "", &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_markdown_dir(root: &Path, relative: &str, out: &mut Vec<String>) -> Result<(), BookError> {
    let directory = if relative.is_empty() {
        root.to_path_buf()
    } else {
        root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR))
    };
    let entries = fs::read_dir(&directory).map_err(|source| BookError::ReadDirectory {
        path: directory.display().to_string(),
        source,
    })?;
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| BookError::ReadDirectory {
            path: directory.display().to_string(),
            source,
        })?;
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            continue;
        }
        let child = if relative.is_empty() {
            name.to_string()
        } else {
            format!("{relative}/{name}")
        };
        if metadata.is_dir() {
            if SKIP_DIRS.contains(&name) {
                continue;
            }
            walk_markdown_dir(root, &child, out)?;
        } else if metadata.is_file() && name.to_lowercase().ends_with(".md") {
            out.push(child);
        }
    }
    Ok(())
}

fn first_heading(root: &Path, source_rel: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let regex = RE.get_or_init(|| Regex::new(r"(?m)^#\s+(.+?)\s*$").expect("first heading"));
    let path = root.join(source_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    // Do not follow symlinks or leave the canonical book root: a linked
    // README could otherwise pull a host file's heading into the site.
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return String::new();
    };
    if metadata.file_type().is_symlink() {
        return String::new();
    }
    let Ok(root_real) = fs::canonicalize(root) else {
        return String::new();
    };
    let Ok(real) = fs::canonicalize(&path) else {
        return String::new();
    };
    if !real.starts_with(&root_real) {
        return String::new();
    }
    let Ok(text) = fs::read_to_string(&real) else {
        return String::new();
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    match regex.captures(text) {
        Some(captures) => strip_inline_markdown(captures.get(1).map_or("", |m| m.as_str())),
        None => String::new(),
    }
}

fn is_summary_name(source_rel: &str) -> bool {
    source_rel.rsplit('/').next().unwrap_or(source_rel) == "SUMMARY.md"
}

fn strip_md_suffix(value: &str) -> String {
    match value.to_lowercase().ends_with(".md") {
        true => value[..value.len() - 3].to_string(),
        false => value.to_string(),
    }
}

fn strip_fragment(target: &str) -> &str {
    let without_hash = target.split('#').next().unwrap_or("");
    without_hash.split('?').next().unwrap_or("")
}

fn decode_target(target: &str) -> String {
    // GitBook escapes underscores as `\_`; decode before looking up the file.
    static RE: OnceLock<Regex> = OnceLock::new();
    let regex =
        RE.get_or_init(|| Regex::new(r"\\([\\`*_{}\[\]()#+\-.!])").expect("unescape regex"));
    let unescaped = regex.replace_all(target, "$1").into_owned();
    crate::content_fixes::decode_uri(&unescaped)
}

fn normalize_relative(value: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in value.trim_start_matches('/').split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn is_external(target: &str) -> bool {
    if target.starts_with("//") {
        return true;
    }
    match target.split_once(':') {
        Some((scheme, _)) => {
            let mut chars = scheme.chars();
            matches!(chars.next(), Some(first) if first.is_ascii_alphabetic())
                && chars.all(|character| {
                    character.is_ascii_alphanumeric() || matches!(character, '+' | '.' | '-')
                })
        }
        None => false,
    }
}

fn is_safe_external(target: &str) -> bool {
    let lower = target.to_lowercase();
    lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.starts_with("mailto:")
        || lower.starts_with("//")
}

/// Directory part of a content path (`"a/b.md"` → `"a"`).
pub fn parent_dir(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((parent, _)) => parent.to_string(),
        None => String::new(),
    }
}

fn is_index_key(key: &str) -> bool {
    key.rsplit('/').next().is_some_and(|name| {
        name == "_index.md" || name == "index.md" || name.eq_ignore_ascii_case("readme.md")
    })
}

/// First-screen font data of one page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageFonts {
    pub preload: Vec<u32>,
    pub critical_text: String,
}

/// Options for front-matter rendering.
pub struct FrontMatter<'a> {
    pub title: &'a str,
    pub nav_key: Option<&'a str>,
    pub edit_path: Option<&'a str>,
    pub date: Option<&'a str>,
    pub weight: Option<i64>,
    pub section: bool,
    pub root: bool,
    /// Directory kept only for the section hierarchy: the reference
    /// implementation emits `render = false` and `no_page = true`, in a
    /// different field order than a real section.
    pub synthetic: bool,
    pub sort_by_weight: bool,
    pub prev: Option<(&'a str, &'a str)>,
    pub next: Option<(&'a str, &'a str)>,
    pub fonts: Option<&'a PageFonts>,
}

/// Render a front-matter block in the reference implementation's field order.
pub fn front_matter(front: &FrontMatter<'_>) -> String {
    let mut out = String::new();
    out.push_str("+++\n");
    out.push_str(&format!("title = {}\n", escape_json_string(front.title)));
    let synthetic = front.synthetic;
    if synthetic {
        // Directory without a page of its own.
        out.push_str("template = \"section.html\"\n");
        out.push_str("render = false\n");
        if front.sort_by_weight {
            out.push_str("sort_by = \"weight\"\n");
        }
        if let Some(weight) = front.weight {
            out.push_str(&format!("weight = {weight}\n"));
        }
        out.push_str("[extra]\n");
        out.push_str("no_page = true\n");
        if let Some(nav_key) = front.nav_key {
            out.push_str(&format!("nav_key = {}\n", escape_json_string(nav_key)));
        }
        out.push_str("+++\n");
        return out;
    }
    if front.section {
        if front.sort_by_weight {
            out.push_str("sort_by = \"weight\"\n");
        }
        if front.root {
            out.push_str("template = \"index.html\"\n");
        } else {
            out.push_str("template = \"section.html\"\n");
        }
        if let Some(weight) = front.weight {
            out.push_str(&format!("weight = {weight}\n"));
        }
    } else {
        out.push_str("template = \"page.html\"\n");
        if let Some(weight) = front.weight {
            out.push_str(&format!("weight = {weight}\n"));
        }
        if let Some(date) = front.date {
            // The reference implementation writes the raw RFC 3339 timestamp,
            // not a quoted string.
            out.push_str(&format!("date = {date}\n"));
        }
    }
    out.push_str("[extra]\n");
    if let Some(nav_key) = front.nav_key {
        out.push_str(&format!("nav_key = {}\n", escape_json_string(nav_key)));
    }
    if let Some(edit_path) = front.edit_path {
        out.push_str(&format!("edit_path = {}\n", escape_json_string(edit_path)));
    }
    // Every page, section index included, records its last commit date.
    if let Some(date) = front.date {
        out.push_str(&format!("updated = {}\n", escape_json_string(date)));
    }
    if let Some((title, path)) = front.prev {
        out.push_str(&format!(
            "prev = {{ title = {}, path = {} }}\n",
            escape_json_string(title),
            escape_json_string(path)
        ));
    }
    if let Some((title, path)) = front.next {
        out.push_str(&format!(
            "next = {{ title = {}, path = {} }}\n",
            escape_json_string(title),
            escape_json_string(path)
        ));
    }
    if let Some(fonts) = front.fonts {
        if !fonts.preload.is_empty() {
            let list = fonts
                .preload
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("font_preload = [{list}]\n"));
        }
        if !fonts.critical_text.is_empty() {
            out.push_str(&format!(
                "critical_text = {}\n",
                escape_json_string(&fonts.critical_text)
            ));
        }
    }
    out.push_str("+++\n");
    out
}

/// Read the commit date of one page, like `git log -1 --format=%cI`.
pub fn git_date(source_root: &Path, source_rel: &str) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(source_root)
        .arg("log")
        .arg("-1")
        .arg("--format=%cI")
        .arg("--")
        .arg(source_rel)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

/// Compute the first-screen font data of one page.
pub fn page_fonts(
    title: &str,
    body: &str,
    subsets: &[FontSubset],
    extra: &[u32],
    sidebar: &[String],
) -> PageFonts {
    static HEADING: OnceLock<Regex> = OnceLock::new();
    let heading = HEADING.get_or_init(|| Regex::new(r"(?m)^#{1,6}\s+(.+)$").expect("heading"));
    let headings: Vec<String> = heading
        .captures_iter(body)
        .map(|captures| captures.get(1).map_or("", |m| m.as_str()).to_string())
        .collect();
    let text = crate::font_preload::first_screen_text(title, body, &headings, sidebar, &[], 600);
    let mut preload = crate::font_preload::page_preload_subsets(
        subsets,
        &text,
        &crate::font_preload::DEFAULT_PRELOAD,
    );
    preload.extend(extra.iter().copied());
    preload.sort_unstable();
    preload.dedup();
    PageFonts {
        preload,
        critical_text: text,
    }
}

/// Split a generated page into its front matter and body.
///
/// The converter writes `front matter` + `\n` + body, so the body of the
/// reference implementation (front matter + `\n` + `trimStart(body)`) is the
/// text after the second `+++` line with the extra newline removed.
pub fn split_generated(text: &str) -> Option<(&str, &str)> {
    let start = text.find("+++\n")?;
    if start != 0 {
        return None;
    }
    let rest = &text[4..];
    let end = rest.find("\n+++\n")?;
    let body = &rest[end + 5..];
    let body = body.strip_prefix('\n').unwrap_or(body);
    Some((&text[..end + 9], body))
}

/// Title of the book used in diagnostics.
pub fn describe(doc: &DocSpec) -> String {
    format!("{} ({})", doc.title, doc.repo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        for (relative, content) in files {
            let path = dir.path().join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("parent");
            }
            fs::write(path, content).expect("write");
        }
        dir
    }

    #[test]
    fn builds_pages_groups_and_weights() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            (
                "SUMMARY.md",
                "# 目录\n\n* [首页](README.md)\n* [第一章](chapter/one.md)\n",
            ),
            ("chapter/one.md", "# 第一章\n"),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        assert_eq!(model.listed.len(), 2);
        assert_eq!(model.listed[0].key, "README");
        assert_eq!(model.listed[0].content_rel, "_index.md");
        assert_eq!(model.listed[0].weight, 1);
        assert_eq!(model.listed[1].content_rel, "chapter/one.md");
        assert_eq!(model.listed[1].weight, 2);
        assert_eq!(
            model.dir_titles.get("chapter"),
            Some(&DirMeta {
                title: "目录".to_string(),
                weight: 0
            })
        );
    }

    #[test]
    fn nests_chapter_groups_under_the_leading_group() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            (
                "SUMMARY.md",
                "# 目录\n\n* [首页](README.md)\n\n## 第一部分\n\n* [一](one.md)\n",
            ),
            ("one.md", "# 一\n"),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        assert_eq!(model.groups.len(), 1);
        assert_eq!(model.groups[0].items.len(), 2);
        let chapter = &model.groups[0].items[1];
        assert_eq!(chapter.title, "第一部分");
        assert_eq!(chapter.children.len(), 1);
        assert_eq!(chapter.children[0].key.as_deref(), Some("one"));
        assert_eq!(chapter.keys(), vec!["one".to_string()]);
    }

    #[test]
    fn keeps_multiple_groups_when_the_leading_group_has_no_title() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            (
                "SUMMARY.md",
                "* [一](one.md)\n\n## 第二部分\n\n* [二](two.md)\n",
            ),
            ("one.md", "# 一\n"),
            ("two.md", "# 二\n"),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        assert_eq!(model.groups.len(), 2);
        assert_eq!(model.groups[0].title, "");
    }

    #[test]
    fn lists_unlisted_pages_with_weight_zero() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            ("SUMMARY.md", "* [首页](README.md)\n"),
            ("extra.md", "# 附加\n"),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        assert_eq!(model.unlisted.len(), 1);
        assert_eq!(model.unlisted[0].key, "extra");
        assert_eq!(model.unlisted[0].title, "附加");
        assert_eq!(model.unlisted[0].weight, 0);
    }

    #[test]
    fn skips_summary_targets_that_do_not_exist() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            ("SUMMARY.md", "* [首页](README.md)\n* [缺失](missing.md)\n"),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        assert_eq!(model.listed.len(), 1);
        assert_eq!(model.groups[0].items[1].path, None);
        assert_eq!(model.groups[0].items[1].title, "缺失");
    }

    #[test]
    fn keeps_safe_external_links_as_href() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            (
                "SUMMARY.md",
                "* [首页](README.md)\n* [站外](https://example.com)\n* [危险](javascript:alert(1))\n",
            ),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        assert_eq!(
            model.groups[0].items[1].href.as_deref(),
            Some("https://example.com")
        );
        assert_eq!(model.groups[0].items[2].href, None);
    }

    #[test]
    fn decodes_escaped_and_percent_encoded_targets() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            ("a_b.md", "# 下划线\n"),
            ("SUMMARY.md", "* [首页](README.md)\n* [下划线](a\\_b.md)\n"),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        assert_eq!(model.listed.len(), 2);
        assert_eq!(model.listed[1].source_rel, "a_b.md");
    }

    #[test]
    fn creates_section_dirs_with_the_reference_weight() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            (
                "SUMMARY.md",
                "# 目录\n\n## 第一部分\n\n* [一](part/one.md)\n",
            ),
            ("part/one.md", "# 一\n"),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        assert_eq!(
            model.section_dirs,
            vec![(
                "part".to_string(),
                DirMeta {
                    title: "第一部分".to_string(),
                    weight: 1
                }
            )]
        );
    }

    #[test]
    fn missing_summary_is_an_error() {
        let dir = book(&[("README.md", "# 书\n")]);
        assert!(matches!(
            scan_book(dir.path(), "书", "站点"),
            Err(BookError::MissingSummary { .. })
        ));
    }

    #[test]
    fn renders_page_front_matter_in_reference_order() {
        let fonts = PageFonts {
            preload: vec![5, 7],
            critical_text: "标题\n正文".to_string(),
        };
        let text = front_matter(&FrontMatter {
            title: "编辑日志",
            nav_key: Some("bian-ji-ri-zhi"),
            edit_path: Some("bian-ji-ri-zhi.md"),
            date: Some("2026-12-11T19:48:56+08:00"),
            weight: Some(2),
            section: false,
            root: false,
            synthetic: false,
            sort_by_weight: false,
            prev: Some(("架构手册", "@/_index.md")),
            next: None,
            fonts: Some(&fonts),
        });
        assert_eq!(
            text,
            "+++\ntitle = \"编辑日志\"\ntemplate = \"page.html\"\nweight = 2\ndate = 2026-12-11T19:48:56+08:00\n[extra]\nnav_key = \"bian-ji-ri-zhi\"\nedit_path = \"bian-ji-ri-zhi.md\"\nupdated = \"2026-12-11T19:48:56+08:00\"\nprev = { title = \"架构手册\", path = \"@/_index.md\" }\nfont_preload = [5, 7]\ncritical_text = \"标题\\n正文\"\n+++\n"
        );
    }

    #[test]
    fn renders_section_front_matter_without_nav_key_for_the_root() {
        let text = front_matter(&FrontMatter {
            title: "书",
            nav_key: None,
            edit_path: Some("README.md"),
            date: None,
            weight: None,
            section: true,
            root: true,
            synthetic: false,
            sort_by_weight: true,
            prev: None,
            next: None,
            fonts: None,
        });
        assert_eq!(
            text,
            "+++\ntitle = \"书\"\nsort_by = \"weight\"\ntemplate = \"index.html\"\n[extra]\nedit_path = \"README.md\"\n+++\n"
        );
    }

    #[test]
    fn renders_synthetic_section_front_matter() {
        let text = front_matter(&FrontMatter {
            title: "第一部分",
            nav_key: Some("part/_index"),
            edit_path: None,
            date: None,
            weight: Some(1),
            section: true,
            root: false,
            synthetic: true,
            sort_by_weight: true,
            prev: None,
            next: None,
            fonts: None,
        });
        assert_eq!(
            text,
            "+++\ntitle = \"第一部分\"\ntemplate = \"section.html\"\nrender = false\nsort_by = \"weight\"\nweight = 1\n[extra]\nno_page = true\nnav_key = \"part/_index\"\n+++\n"
        );
    }

    #[test]
    fn splits_a_generated_page() {
        let text = "+++\ntitle = \"x\"\n+++\n\n# body\n";
        let (front, body) = split_generated(text).expect("split");
        assert_eq!(front, "+++\ntitle = \"x\"\n+++\n");
        assert_eq!(body, "# body\n");
    }

    #[test]
    fn page_fonts_merges_extra_subsets_and_dedups() {
        let css = "@font-face { src: url(fonts/lxgw-wenkai-gb-screen/5.woff2); unicode-range: U+4E00-9FFF; }";
        let subsets = crate::font_preload::load_font_subsets(css);
        let fonts = page_fonts("标题", "# 标题\n\n正文", &subsets, &[7, 5], &[]);
        assert_eq!(fonts.preload, vec![5, 7]);
        assert_eq!(fonts.critical_text, "标题\n标题 正文\n标题");
    }
}
