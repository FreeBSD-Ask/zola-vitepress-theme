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
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use regex::Regex;
use thiserror::Error;

use crate::Diagnostic;
use crate::font_preload::FontSubset;
use crate::json::escape_json_string;
use crate::parse::{self, RawNode};
use crate::resolve::{content_path_for_source, is_safe_page_key};
use zola_toc::{TOC_VERSION, TocDocument, TocGroup as SchemaTocGroup, TocItem};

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
    /// A book file could not be read.
    #[error("无法读取 {path}: {source}")]
    Read {
        /// Path of the unreadable file.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// A book directory could not be listed.
    #[error("无法读取目录 {path}: {source}")]
    ReadDirectory {
        /// Path of the unreadable directory.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The checkout has no `SUMMARY.md`.
    #[error("{title}: SUMMARY.md not found in {path}")]
    MissingSummary {
        /// Book title echoed in diagnostics.
        title: String,
        /// Directory that was searched.
        path: String,
    },
    /// `SUMMARY.md` lists the same page more than once.
    #[error(
        "GB004 {path}:{line} SUMMARY 重复引用同一页面：{key}（多书模式与单书一致拒绝重复条目，请删除重复行）"
    )]
    DuplicateKey {
        /// Path of the `SUMMARY.md` file.
        path: String,
        /// Line of the duplicate entry.
        line: usize,
        /// Logical page key that was repeated.
        key: String,
    },
    /// The converted book has neither a root page nor a preset title.
    #[error("{title}: 转换后的书稿缺少 _index.md")]
    MissingRoot {
        /// Book title echoed in diagnostics.
        title: String,
    },
    /// A converted page could not be written.
    #[error("无法写入 {path}: {source}")]
    Write {
        /// Target path that failed.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The book has more pages than an `i64` weight can represent.
    #[error("书稿条目数量超出可表示的权重范围")]
    WeightOverflow,
}

/// One page of a book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRecord {
    /// Path relative to the book root, with forward slashes.
    pub source_rel: String,
    /// Content path under `content/` (`README.md` → `_index.md`).
    pub content_rel: String,
    /// Logical v1 sidebar key: identical to `content_rel` and `doc.relative_path`
    /// (`_index.md` for a README, `guide/a.md` otherwise, always with `.md`).
    pub key: String,
    /// Display title taken from SUMMARY or the page's first heading.
    pub title: String,
    /// `true` for pages listed in SUMMARY.md; those get a weight and a pager.
    pub listed: bool,
    /// Sidebar order weight; `0` for unlisted pages.
    pub weight: i64,
}

impl PageRecord {
    /// `@/` link target of the page.
    #[must_use]
    pub fn toc_path(&self) -> String {
        format!("@/{}", self.content_rel)
    }
}

/// Section directory metadata: the first chapter group that owns a directory
/// provides its title, and the group index provides its weight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirMeta {
    /// Section title shown in the sidebar.
    pub title: String,
    /// Sidebar order weight of the owning chapter group.
    pub weight: i64,
}

/// One sidebar entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocNode {
    /// Visible label of the sidebar entry.
    pub title: String,
    /// Logical v1 key of the page, when the entry links to one.
    pub key: Option<String>,
    /// `@/` link target of the page, when the entry links to one.
    pub path: Option<String>,
    /// External or root-relative `href`, when the entry links outside the site.
    pub href: Option<String>,
    /// Nested entries rendered below this one.
    pub children: Vec<TocNode>,
}

impl TocNode {
    /// Sidebar keys of this node, followed by every descendant key.
    #[must_use]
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
}

impl From<&TocNode> for TocItem {
    fn from(node: &TocNode) -> Self {
        let keys = node.keys();
        Self {
            title: node.title.clone(),
            titles: None,
            path: node.path.clone(),
            href: node.href.clone(),
            key: node.key.clone(),
            keys: if keys.is_empty() { None } else { Some(keys) },
            collapsed: None,
            children: if node.children.is_empty() {
                None
            } else {
                Some(node.children.iter().map(TocItem::from).collect())
            },
        }
    }
}

/// One sidebar group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocGroup {
    /// Group heading from the SUMMARY `#`/`##` line.
    pub title: String,
    /// Entries in sidebar order.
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
}

impl From<&TocGroup> for SchemaTocGroup {
    fn from(group: &TocGroup) -> Self {
        let keys = group.keys();
        Self {
            title: group.title.clone(),
            titles: None,
            collapsed: None,
            keys: if keys.is_empty() { None } else { Some(keys) },
            root: if group.root { Some(true) } else { None },
            link: None,
            items: group.items.iter().map(TocItem::from).collect(),
        }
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
    /// Warnings collected while scanning this book (same text as stderr).
    pub diagnostics: Vec<String>,
}

impl BookModel {
    /// Every page of the book: listed first (sidebar order), then the rest.
    pub fn pages(&self) -> impl Iterator<Item = &PageRecord> {
        self.listed.iter().chain(self.unlisted.iter())
    }

    /// Sidebar v1 document for this book, before the slug prefix is applied.
    pub fn toc_document(&self) -> TocDocument {
        TocDocument {
            version: TOC_VERSION,
            book: None,
            title: None,
            home: None,
            groups: self.groups.iter().map(SchemaTocGroup::from).collect(),
        }
    }
}

/// Scan a book checkout and build its model.
///
/// # Errors
///
/// Returns [`BookError::MissingSummary`] when the checkout has no
/// `SUMMARY.md`, [`BookError::Read`]/[`BookError::ReadDirectory`] when a file
/// or directory cannot be read, [`BookError::DuplicateKey`] when `SUMMARY.md`
/// lists a page twice, and [`BookError::WeightOverflow`] when the page count
/// cannot be represented as an `i64` weight.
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
    let mut all_case: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for source_rel in &all_md {
        all_case
            .entry(source_rel.to_lowercase())
            .or_default()
            .push(source_rel.clone());
    }

    let diag_path = format!("{title}/SUMMARY.md");
    let (raw, parse_diagnostics) = parse::parse(&summary_text, &diag_path);
    let mut diagnostics: Vec<String> = Vec::new();
    for diagnostic in &parse_diagnostics {
        diagnostics.push(diagnostic.to_text_line());
    }
    let mut dir_titles: BTreeMap<String, DirMeta> = BTreeMap::new();
    let mut listed: Vec<PageRecord> = Vec::new();
    let mut listed_sources: BTreeSet<String> = BTreeSet::new();
    let mut ordered: Vec<PageRecord> = Vec::new();
    let (groups, first_level) = {
        let mut ctx = BuildContext {
            diagnostic_path: &diag_path,
            source_root,
            all_set: &all_set,
            all_case: &all_case,
            dir_titles: &mut dir_titles,
            listed: &mut listed,
            listed_sources: &mut listed_sources,
            ordered: &mut ordered,
            diagnostics: &mut diagnostics,
        };
        let mut groups: Vec<TocGroup> = Vec::new();
        let mut first_level: Option<u8> = None;
        for (group_index, raw_group) in raw.groups.iter().enumerate() {
            if raw_group.title.is_empty() && raw_group.items.is_empty() {
                continue;
            }
            let items = build_nodes(&raw_group.items, &raw_group.title, group_index, &mut ctx)?;
            if items.is_empty() {
                warn_line(
                    ctx.diagnostics,
                    ctx.diagnostic_path,
                    raw_group.line.max(1),
                    "GB008",
                    format!("分组“{}”没有有效条目，已丢弃", raw_group.title),
                );
                continue;
            }
            if first_level.is_none() {
                first_level = Some(raw_group.level);
            }
            groups.push(TocGroup {
                title: raw_group.title.clone(),
                items,
                root: false,
            });
        }
        (groups, first_level)
    };

    // Pages missing from SUMMARY.md are still rendered, but they take no
    // weight and no pager slot: the reference implementation writes them with
    // `weight = 0` and without `prev`/`next`, and the pager of the last listed
    // page stops at the last listed page.
    let unlisted = collect_unlisted(source_root, &all_md, &listed_sources);

    // Section directories: the directory of every page, plus every ancestor.
    let page_indexes = collect_page_indexes(&listed, &unlisted);
    let section_dirs = collect_section_dirs(&listed, &unlisted, &dir_titles, &page_indexes);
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
    if groups.len() == 1
        && first_level == Some(1)
        && let Some(first) = groups.first_mut()
    {
        first.root = true;
    }

    Ok(BookModel {
        listed,
        unlisted,
        ordered,
        dir_titles,
        groups,
        section_dirs,
        root_title,
        diagnostics,
    })
}

fn collect_unlisted(
    source_root: &Path,
    all_md: &[String],
    listed_sources: &BTreeSet<String>,
) -> Vec<PageRecord> {
    let mut unlisted = Vec::new();
    for source_rel in all_md {
        if is_summary_name(source_rel) || listed_sources.contains(source_rel) {
            continue;
        }
        let content_rel = content_path_for_source(source_rel);
        let title = first_heading(source_root, source_rel);
        unlisted.push(PageRecord {
            source_rel: source_rel.clone(),
            key: content_rel.clone(),
            content_rel,
            title,
            listed: false,
            weight: 0,
        });
    }
    unlisted
}

fn collect_page_indexes(listed: &[PageRecord], unlisted: &[PageRecord]) -> BTreeSet<String> {
    listed
        .iter()
        .chain(unlisted.iter())
        .filter(|page| is_index_key(&page.content_rel))
        .map(|page| page.content_rel.clone())
        .collect()
}

fn collect_section_dirs(
    listed: &[PageRecord],
    unlisted: &[PageRecord],
    dir_titles: &BTreeMap<String, DirMeta>,
    page_indexes: &BTreeSet<String>,
) -> Vec<(String, DirMeta)> {
    let mut dirs: BTreeSet<String> = BTreeSet::new();
    for page in listed.iter().chain(unlisted.iter()) {
        let mut current = parent_dir(&page.content_rel);
        while !current.is_empty() {
            dirs.insert(current.clone());
            current = parent_dir(&current);
        }
    }
    let mut section_dirs = Vec::new();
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
    section_dirs
}

/// Shared mutable state threaded through [`build_nodes`].
struct BuildContext<'a> {
    diagnostic_path: &'a str,
    source_root: &'a Path,
    all_set: &'a BTreeSet<String>,
    all_case: &'a BTreeMap<String, Vec<String>>,
    dir_titles: &'a mut BTreeMap<String, DirMeta>,
    listed: &'a mut Vec<PageRecord>,
    listed_sources: &'a mut BTreeSet<String>,
    ordered: &'a mut Vec<PageRecord>,
    diagnostics: &'a mut Vec<String>,
}

fn build_nodes(
    nodes: &[RawNode],
    group_title: &str,
    group_index: usize,
    ctx: &mut BuildContext<'_>,
) -> Result<Vec<TocNode>, BookError> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        let line = node.line;
        let mut toc_node = TocNode {
            title: node.title.clone(),
            key: None,
            path: None,
            href: None,
            children: Vec::new(),
        };
        if let Some(target) = &node.target {
            resolve_target(
                &mut toc_node,
                target,
                line,
                group_title,
                group_index,
                ctx,
            )?;
        }
        // The reference implementation walks a group depth-first and visits an
        // item *before* its children, so a parent page takes the slot that
        // comes before the pages nested under it. Visiting the children first
        // would shift every weight and pager link after a nested list.
        toc_node.children = build_nodes(&node.children, group_title, group_index, ctx)?;
        if !finish_node(&mut toc_node, node, ctx) {
            continue;
        }
        // TOC v1 forbids `children` on `href` items, and the sidebar `href`
        // branch renders no child list. Lift the children into sibling slots
        // right after the external link so they stay reachable.
        if toc_node.href.is_some() && !toc_node.children.is_empty() {
            warn_line(
                ctx.diagnostics,
                ctx.diagnostic_path,
                line,
                "GB008",
                "外链条目不能带子项（TOC v1），其子项已提升到同级".to_string(),
            );
            let promoted = std::mem::take(&mut toc_node.children);
            out.push(toc_node);
            out.extend(promoted);
            continue;
        }
        out.push(toc_node);
    }
    Ok(out)
}

/// Resolve one `SUMMARY.md` target into a page, a root-relative link, an
/// external `href`, or a warning.
fn resolve_target(
    toc_node: &mut TocNode,
    raw_target: &str,
    line: usize,
    group_title: &str,
    group_index: usize,
    ctx: &mut BuildContext<'_>,
) -> Result<(), BookError> {
    let target = raw_target.trim();
    if is_external(target) {
        if is_valid_v1_href(target) {
            toc_node.href = Some(normalize_href_scheme(target));
        } else {
            warn_line(
                ctx.diagnostics,
                ctx.diagnostic_path,
                line,
                "GB002",
                format!(
                    "外链地址不在 v1 允许范围（限 http/https/mailto/tel，禁止 // 与空白字符），已从侧栏链接中移除：{target}"
                ),
            );
        }
        return Ok(());
    }
    let clean = decode_target(strip_fragment(target));
    if clean.to_lowercase().ends_with(".md") {
        let wanted = normalize_relative(&clean).unwrap_or_default();
        // Same case-insensitive rule as `resolve::lookup_case`: a uniquely
        // matching file with different casing resolves to its real path instead
        // of being dropped.
        let source_rel = if ctx.all_set.contains(&wanted) {
            Some(wanted.clone())
        } else {
            ctx.all_case
                .get(&wanted.to_lowercase())
                .filter(|matches| matches.len() == 1)
                .and_then(|matches| matches.first().cloned())
        }
        .unwrap_or(wanted);
        let content_rel = content_path_for_source(&source_rel);
        if !source_rel.is_empty()
            && ctx.all_set.contains(&source_rel)
            && is_safe_page_key(&content_rel)
        {
            let fallback = if toc_node.title.is_empty() {
                first_heading(ctx.source_root, &source_rel)
            } else {
                toc_node.title.clone()
            };
            let stem = source_stem(&source_rel);
            let title = non_empty_or(&fallback, &non_empty_or(&stem, "未命名"));
            toc_node.title.clone_from(&title);
            toc_node.key = Some(content_rel.clone());
            toc_node.path = Some(format!("@/{content_rel}"));
            // The reference implementation creates one record per SUMMARY
            // entry, so a file listed twice occupies two slots: the file is
            // written with the last entry, and its weight is that entry's
            // position. Earlier entries of the same file still count towards
            // the weights of the pages that follow.
            let mut record = PageRecord {
                source_rel: source_rel.clone(),
                content_rel: content_rel.clone(),
                key: content_rel.clone(),
                title: title.clone(),
                listed: true,
                weight: 0,
            };
            ctx.ordered.push(record.clone());
            record.weight =
                i64::try_from(ctx.ordered.len()).map_err(|_error| BookError::WeightOverflow)?;
            if ctx.listed_sources.insert(source_rel.clone()) {
                ctx.listed.push(record);
            } else {
                return Err(BookError::DuplicateKey {
                    path: ctx.diagnostic_path.to_string(),
                    line,
                    key: content_rel,
                });
            }
            let dir = parent_dir(&content_rel);
            if !dir.is_empty() && !ctx.dir_titles.contains_key(&dir) {
                ctx.dir_titles.insert(
                    dir,
                    DirMeta {
                        title: group_title.to_string(),
                        weight: i64::try_from(group_index)
                            .map_err(|_error| BookError::WeightOverflow)?,
                    },
                );
            }
        } else {
            warn_line(
                ctx.diagnostics,
                ctx.diagnostic_path,
                line,
                "GB005",
                format!(
                    "SUMMARY 引用的 Markdown 文件不存在或路径不安全，已从侧栏链接中跳过：{target}"
                ),
            );
        }
    } else if target.starts_with('/') && is_valid_v1_href(target) {
        toc_node.href = Some(normalize_href_scheme(target));
    }
    Ok(())
}

/// Fill in fallback titles and drop childless title-only entries; returns
/// `false` when the node must be skipped.
fn finish_node(toc_node: &mut TocNode, node: &RawNode, ctx: &mut BuildContext<'_>) -> bool {
    if toc_node.path.is_none() && toc_node.href.is_none() {
        if toc_node.children.is_empty() {
            warn_line(
                ctx.diagnostics,
                ctx.diagnostic_path,
                node.line,
                "GB008",
                format!(
                    "无链接条目“{}”没有有效子项，已丢弃（TOC v1 不生成空条目）",
                    node.title
                ),
            );
            return false;
        }
        if toc_node.title.is_empty() {
            warn_line(
                ctx.diagnostics,
                ctx.diagnostic_path,
                node.line,
                "GB008",
                "分组条目标题为空，已用“未命名”代替".to_string(),
            );
            toc_node.title = "未命名".to_string();
        }
    } else if toc_node.title.is_empty() {
        warn_line(
            ctx.diagnostics,
            ctx.diagnostic_path,
            node.line,
            "GB008",
            "条目标题为空，已用“未命名”代替".to_string(),
        );
        toc_node.title = "未命名".to_string();
    }
    true
}

/// Nest every chapter group inside the leading heading group.
///
/// The reference site renders one level-0 group with level-1 chapter groups
/// under it. The transform only fires when there is more than one group and the
/// first one has a title, which is the normal `# Table of contents` shape.
#[must_use]
pub fn nest_toc_roots(groups: Vec<TocGroup>) -> Vec<TocGroup> {
    if groups.len() <= 1 {
        return groups;
    }
    let Some(first) = groups.first() else {
        return groups;
    };
    if first.title.is_empty() {
        return groups;
    }
    let mut iter = groups.into_iter();
    let Some(head) = iter.next() else {
        return Vec::new();
    };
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
///
/// # Errors
///
/// Returns [`BookError::ReadDirectory`] when a directory cannot be listed.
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
    // Reuse the fence-aware implementation from markdown.rs instead of a raw
    // regex that could pick a `# comment` from inside a fenced code block.
    crate::markdown::first_heading(text)
}

fn is_summary_name(source_rel: &str) -> bool {
    source_rel
        .rsplit('/')
        .next()
        .unwrap_or(source_rel)
        .eq_ignore_ascii_case("SUMMARY.md")
}

fn source_stem(value: &str) -> String {
    let file = value.rsplit('/').next().unwrap_or(value);
    let Some(index) = file.len().checked_sub(3) else {
        return file.to_string();
    };
    let Some((stem, suffix)) = file.split_at_checked(index) else {
        return file.to_string();
    };
    if suffix.eq_ignore_ascii_case(".md") {
        stem.to_string()
    } else {
        file.to_string()
    }
}

fn non_empty_or(primary: &str, fallback: &str) -> String {
    if primary.trim().is_empty() {
        fallback.to_string()
    } else {
        primary.to_string()
    }
}

fn warn_line(diagnostics: &mut Vec<String>, path: &str, line: usize, code: &str, message: String) {
    let text = Diagnostic::warning(code, path, Some(line), message).to_text_line();
    diagnostics.push(text);
}

/// Lowercase an external URL's scheme so `href` satisfies the case-sensitive
/// scheme group in `toc.schema.json` (`HTTPS://` → `https://`, path untouched).
fn normalize_href_scheme(value: &str) -> String {
    if value.starts_with('/') {
        return value.to_string();
    }
    if let Some((scheme, rest)) = value.split_once(':') {
        format!("{}:{}", scheme.to_ascii_lowercase(), rest)
    } else {
        value.to_string()
    }
}

/// Mirror `zola-toc` `validate_href` (TOC v1 `href` schema) before emitting an
/// external/root-relative `href`: http/https/mailto/tel or a single `/` root
/// path, never `//` and never any whitespace or control character.
fn is_valid_v1_href(value: &str) -> bool {
    if value.is_empty() || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if value.starts_with("//") {
        return false;
    }
    if value.starts_with('/') {
        return true;
    }
    let Some((scheme, _)) = value.split_once(':') else {
        return false;
    };
    matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "mailto" | "tel"
    )
}

fn strip_fragment(target: &str) -> &str {
    let without_hash = target.split('#').next().unwrap_or("");
    without_hash.split('?').next().unwrap_or("")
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

fn decode_target(target: &str) -> String {
    // GitBook escapes underscores as `\_`; decode before looking up the file.
    static RE: OnceLock<Regex> = OnceLock::new();
    let regex = RE.get_or_init(|| static_regex(r"\\([\\`*_{}\[\]()#+\-.!])"));
    let unescaped = regex.replace_all(target, "$1").into_owned();
    crate::content_fixes::decode_uri(&unescaped)
}

fn normalize_relative(value: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in value.trim_start_matches('/').split('/') {
        match part {
            "" | "." => {}
            ".." => {
                // Same rule as `resolve::normalize_relative`: a path that
                // escapes the book root is rejected instead of clamping to
                // an unrelated file inside the book.
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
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

/// Directory part of a content path (`"a/b.md"` → `"a"`).
#[must_use]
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
    /// Font subset numbers preloaded for the page.
    pub preload: Vec<u32>,
    /// Visible text of the first screen, used to pick the subsets.
    pub critical_text: String,
}

/// Options for front-matter rendering.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "四个布尔字段逐一对应 TOML 输出开关，拆成枚举只会增加转换层"
)]
pub struct FrontMatter<'a> {
    /// Page or section title.
    pub title: &'a str,
    /// Optional explicit top-level slug (written only for dot-free replacement
    /// on dotted non-section page filenames; omitted on sections).
    pub slug: Option<&'a str>,
    /// Logical v1 sidebar key written under `[extra]`.
    pub nav_key: Option<&'a str>,
    /// Repository-relative source path written under `[extra]`.
    pub edit_path: Option<&'a str>,
    /// RFC 3339 commit timestamp for `date`/`updated`.
    pub date: Option<&'a str>,
    /// Sidebar order weight; omitted when `None`.
    pub weight: Option<i64>,
    /// Emit a section instead of a page.
    pub section: bool,
    /// Section is the site or book root (`index.html`).
    pub root: bool,
    /// Directory kept only for the section hierarchy: the reference
    /// implementation emits `render = false` and `no_page = true`, in a
    /// different field order than a real section.
    pub synthetic: bool,
    /// Write `sort_by = "weight"` for sections.
    pub sort_by_weight: bool,
    /// Previous page (`title`, `@/` path) in the pager.
    pub prev: Option<(&'a str, &'a str)>,
    /// Next page (`title`, `@/` path) in the pager.
    pub next: Option<(&'a str, &'a str)>,
    /// Per-page preload subsets written under `[extra]`.
    pub fonts: Option<&'a PageFonts>,
}

/// Render a front-matter block in the reference implementation's field order.
pub fn front_matter(front: &FrontMatter<'_>) -> String {
    let mut out = String::new();
    out.push_str("+++\n");
    let _ = writeln!(out, "title = {}", escape_json_string(front.title));
    let synthetic = front.synthetic;
    if synthetic {
        // Directory without a page of its own.
        out.push_str("template = \"section.html\"\n");
        out.push_str("render = false\n");
        if front.sort_by_weight {
            out.push_str("sort_by = \"weight\"\n");
        }
        if let Some(weight) = front.weight {
            let _ = writeln!(out, "weight = {weight}");
        }
        out.push_str("[extra]\n");
        out.push_str("no_page = true\n");
        if let Some(nav_key) = front.nav_key {
            let _ = writeln!(out, "nav_key = {}", escape_json_string(nav_key));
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
            let _ = writeln!(out, "weight = {weight}");
        }
    } else {
        out.push_str("template = \"page.html\"\n");
        if let Some(weight) = front.weight {
            let _ = writeln!(out, "weight = {weight}");
        }
        if let Some(slug) = front.slug {
            let _ = writeln!(out, "slug = {}", escape_json_string(slug));
        }
        if let Some(date) = front.date {
            // The reference implementation writes the raw RFC 3339 timestamp,
            // not a quoted string.
            let _ = writeln!(out, "date = {date}");
            // 原生 `updated` 供 Zola sitemap lastmod 与主题 Atom 模板读取；
            // 节不支持顶层 updated，`[extra] updated` 仍供页脚/JSON-LD 使用。
            let _ = writeln!(out, "updated = {date}");
        }
    }
    out.push_str("[extra]\n");
    if let Some(nav_key) = front.nav_key {
        let _ = writeln!(out, "nav_key = {}", escape_json_string(nav_key));
    }
    if let Some(edit_path) = front.edit_path {
        let _ = writeln!(out, "edit_path = {}", escape_json_string(edit_path));
    }
    // Every page, section index included, records its last commit date.
    if let Some(date) = front.date {
        let _ = writeln!(out, "updated = {}", escape_json_string(date));
    }
    if let Some((title, path)) = front.prev {
        let _ = writeln!(
            out,
            "prev = {{ title = {}, path = {} }}",
            escape_json_string(title),
            escape_json_string(path)
        );
    }
    if let Some((title, path)) = front.next {
        let _ = writeln!(
            out,
            "next = {{ title = {}, path = {} }}",
            escape_json_string(title),
            escape_json_string(path)
        );
    }
    if let Some(fonts) = front.fonts
        && !fonts.preload.is_empty()
    {
        let list = fonts
            .preload
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(out, "font_preload = [{list}]");
    }
    out.push_str("+++\n");
    out
}

/// Read the commit date of one page, like `git log -1 --format=%cI`.
#[must_use]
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
    if value.is_empty() { None } else { Some(value) }
}

/// Commit dates for every tracked file under `source_root` in one `git log`
/// invocation instead of spawning one `git` process per Markdown page.
///
/// Reverse-chronological `git log` output is scanned top-down; the first
/// occurrence of each path is its latest commit date. `--relative` makes paths
/// relative to `source_root` and `core.quotepath=false` keeps non-ASCII file
/// names as UTF-8 instead of octal escapes. Returns an empty map when git
/// history is unavailable (matching `git_date` returning `None`).
#[must_use]
pub fn git_dates_map(source_root: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(output) = Command::new("git")
        .arg("-C")
        .arg(source_root)
        .args([
            "-c",
            "core.quotepath=false",
            "log",
            "--format=COMMIT%x09%cI",
            "--name-only",
            "--no-renames",
            "--relative",
            "--",
            ".",
        ])
        .output()
    else {
        return map;
    };
    if !output.status.success() {
        return map;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut current_date: Option<&str> = None;
    for raw_line in text.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some(date) = line.strip_prefix("COMMIT\t") {
            current_date = Some(date);
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if let Some(date) = current_date {
            map.entry(line.to_string())
                .or_insert_with(|| date.to_string());
        }
    }
    map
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
    static HEADING_ID: OnceLock<Regex> = OnceLock::new();
    let heading = HEADING.get_or_init(|| static_regex(r"(?m)^#{1,6}\s+(.+)$"));
    // Converter writes `{#id}` at end of headings; it is markup, not visible text,
    // so exclude it from font-subset glyph selection.
    let heading_id = HEADING_ID.get_or_init(|| static_regex(r"\s*\{#[^}]*\}\s*$"));
    let headings: Vec<String> = heading
        .captures_iter(body)
        .map(|captures| {
            let raw = captures.get(1).map_or("", |m| m.as_str());
            heading_id.replace(raw, "").trim().to_string()
        })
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
#[must_use]
pub fn split_generated(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("+++\n")?;
    let end = rest.find("\n+++\n")?;
    let after = rest.get(end.checked_add(5)?..)?;
    let body = after.strip_prefix('\n').unwrap_or(after);
    let front_end = end.checked_add(9)?;
    let front = text.get(..front_end)?;
    Some((front, body))
}

/// Title of the book used in diagnostics.
#[must_use]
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

    fn at<T>(items: &[T], index: usize) -> &T {
        items.get(index).expect("index must exist")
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
        assert_eq!(at(&model.listed, 0).key, "_index.md");
        assert_eq!(at(&model.listed, 0).content_rel, "_index.md");
        assert_eq!(at(&model.listed, 0).weight, 1);
        assert_eq!(at(&model.listed, 1).content_rel, "chapter/one.md");
        assert_eq!(at(&model.listed, 1).weight, 2);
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
        let first_group = at(&model.groups, 0);
        assert_eq!(first_group.items.len(), 2);
        let chapter = at(&first_group.items, 1);
        assert_eq!(chapter.title, "第一部分");
        assert_eq!(chapter.children.len(), 1);
        assert_eq!(at(&chapter.children, 0).key.as_deref(), Some("one.md"));
        assert_eq!(chapter.keys(), vec!["one.md".to_string()]);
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
        assert_eq!(at(&model.groups, 0).title, "");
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
        assert_eq!(at(&model.unlisted, 0).key, "extra.md");
        assert_eq!(at(&model.unlisted, 0).title, "附加");
        assert_eq!(at(&model.unlisted, 0).weight, 0);
    }

    #[test]
    fn skips_summary_targets_that_do_not_exist() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            ("SUMMARY.md", "* [首页](README.md)\n* [缺失](missing.md)\n"),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        assert_eq!(model.listed.len(), 1);
        let items = &at(&model.groups, 0).items;
        assert_eq!(
            items.len(),
            1,
            "missing target item is dropped, not kept as title-only"
        );
        assert_eq!(
            at(items, 0).path.as_deref(),
            Some("@/_index.md")
        );
        model.toc_document().validate().expect("valid v1 toc");
    }

    #[test]
    fn keeps_safe_external_links_as_href() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            (
                "SUMMARY.md",
                "* [首页](README.md)\n* [站外](https://example.com)\n* [电话](tel:10086)\n* [危险](javascript:alert(1))\n* [协议相对](//cdn.example.com)\n",
            ),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        let items = &at(&model.groups, 0).items;
        assert_eq!(items.len(), 3, "unsafe and // links drop out of items");
        assert_eq!(at(items, 1).href.as_deref(), Some("https://example.com"));
        assert_eq!(at(items, 2).href.as_deref(), Some("tel:10086"));
        assert!(at(items, 1).children.is_empty() && at(items, 1).key.is_none());
        model.toc_document().validate().expect("valid v1 toc");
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
        assert_eq!(at(&model.listed, 1).source_rel, "a_b.md");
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
            slug: None,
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
            "+++\ntitle = \"编辑日志\"\ntemplate = \"page.html\"\nweight = 2\ndate = 2026-12-11T19:48:56+08:00\nupdated = 2026-12-11T19:48:56+08:00\n[extra]\nnav_key = \"bian-ji-ri-zhi\"\nedit_path = \"bian-ji-ri-zhi.md\"\nupdated = \"2026-12-11T19:48:56+08:00\"\nprev = { title = \"架构手册\", path = \"@/_index.md\" }\nfont_preload = [5, 7]\n+++\n"
        );
    }

    #[test]
    fn renders_section_front_matter_without_nav_key_for_the_root() {
        let text = front_matter(&FrontMatter {
            title: "书",
            slug: None,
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
            slug: None,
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
    fn front_matter_slug_is_top_level_before_extra() {
        let text = front_matter(&FrontMatter {
            title: "带点页",
            slug: Some("foo-org"),
            nav_key: Some("foo-org.md"),
            edit_path: Some("foo.org.md"),
            date: None,
            weight: Some(1),
            section: false,
            root: false,
            synthetic: false,
            sort_by_weight: false,
            prev: None,
            next: None,
            fonts: None,
        });
        let inner = text.split("+++\n").nth(1).expect("front matter");
        let table: toml::Value = toml::from_str(inner).expect("parse toml");
        assert_eq!(
            table.get("slug").and_then(toml::Value::as_str),
            Some("foo-org")
        );
        assert!(table.get("extra").and_then(|e| e.get("slug")).is_none());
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

    #[test]
    fn toc_document_is_strict_v1_and_omits_empty_arrays() {
        let dir = book(&[
            ("README.md", "# 书\n"),
            ("ch/a.md", "# A\n"),
            ("ch/b.md", "# B\n"),
            ("ch/c.md", "# C\n"),
            ("ch/d.md", "# D\n"),
            (
                "SUMMARY.md",
                "# 目录\n\n* [首页](README.md)\n* [A](ch/a.md)\n  * [B](ch/b.md)\n* [官网](https://example.com)\n  * [子页](ch/c.md)\n* 孤立标题\n* [](ch/d.md)\n* [外链不安全](javascript:alert(1))\n* [协议相对](//cdn.example.com)\n",
            ),
        ]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        let mut doc = model.toc_document();
        doc.book = Some("book".to_string());
        doc.title = Some("书".to_string());
        doc.home = Some("@/book/_index.md".to_string());
        doc.validate()
            .expect("book toc must satisfy zola-toc v1 rules");

        let items = &at(&doc.groups, 0).items;
        assert_eq!(at(items, 0).key.as_deref(), Some("_index.md"));
        assert_eq!(at(items, 0).path.as_deref(), Some("@/_index.md"));
        assert!(at(items, 0).children.is_none(), "leaf omits children");
        assert_eq!(
            at(items, 2).title,
            "官网",
            "protocol-relative href item lost link and had no children, or unsafe items dropped"
        );

        let json = doc.to_json_pretty().expect("serialize");
        assert!(json.starts_with("{\n  \"version\": 1,"));
        assert!(!json.contains("\"children\": []"));
        assert!(!json.contains("javascript:"));
        assert!(!json.contains("//cdn.example.com"));
        assert!(
            !json.contains("孤立标题"),
            "childless title-only item dropped"
        );
    }

    #[test]
    fn unsafe_or_missing_md_targets_are_dropped_but_groups_with_children_survive() {
        let dir = book(&[(
            "SUMMARY.md",
            "* [坏路径](../outside.md)\n* 只有坏子项\n  * [缺文件](nope.md)\n",
        )]);
        let model = scan_book(dir.path(), "书", "站点").expect("model");
        let doc = model.toc_document();
        assert!(
            doc.groups.is_empty(),
            "all-empty group is dropped, not an invalid empty group"
        );
    }

    #[test]
    fn is_valid_v1_href_rules() {
        assert!(is_valid_v1_href("https://example.com/a"));
        assert!(is_valid_v1_href("mailto:a@b.c"));
        assert!(is_valid_v1_href("tel:10086"));
        assert!(is_valid_v1_href("/root/path"));
        for bad in [
            "//cdn.example.com/x",
            "javascript:alert(1)",
            "ftp://x.example/a",
            "https://x.example/a b",
            "https://x.example/a\tb",
            "",
        ] {
            assert!(!is_valid_v1_href(bad), "must reject {bad:?}");
        }
        assert_eq!(
            normalize_href_scheme("HTTPS://Example.com/Path"),
            "https://Example.com/Path"
        );
        assert_eq!(normalize_href_scheme("/Root/Path"), "/Root/Path");
    }

    #[test]
    fn git_dates_map_matches_per_file_git_log() {
        let dir = tempfile::tempdir().expect("tempdir");
        let run = |args: &[&str], date: Option<&str>| {
            let mut cmd = Command::new("git");
            cmd.arg("-C")
                .arg(dir.path())
                .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
                .args(args);
            if let Some(date) = date {
                cmd.env("GIT_AUTHOR_DATE", date)
                    .env("GIT_COMMITTER_DATE", date);
            }
            let out = cmd.output().expect("git run");
            assert!(
                out.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run(&["init", "-q"], None);
        fs::create_dir_all(dir.path().join("章")).expect("mkdir");
        fs::write(dir.path().join("a.md"), "v1").expect("w");
        fs::write(dir.path().join("章/中文 名.md"), "v1").expect("w");
        run(&["add", "."], None);
        run(
            &["commit", "-q", "-m", "first"],
            Some("2026-01-02T03:04:05+08:00"),
        );
        fs::write(dir.path().join("a.md"), "v2").expect("w");
        run(&["add", "."], None);
        run(
            &["commit", "-q", "-m", "second"],
            Some("2026-03-04T05:06:07+08:00"),
        );

        let map = git_dates_map(dir.path());
        assert_eq!(
            map.get("a.md").map(String::as_str),
            git_date(dir.path(), "a.md").as_deref(),
            "batched map must match git log -1 %cI"
        );
        assert_eq!(
            map.get("a.md").map(String::as_str),
            Some("2026-03-04T05:06:07+08:00")
        );
        assert_eq!(
            map.get("章/中文 名.md").map(String::as_str),
            Some("2026-01-02T03:04:05+08:00"),
            "non-ASCII path must not be octal-escaped"
        );
        assert_eq!(
            git_date(dir.path(), "章/中文 名.md").as_deref(),
            map.get("章/中文 名.md").map(String::as_str)
        );
    }

    #[test]
    fn multidoc_duplicate_summary_entry_is_gb004_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("a.md"), "# A\n").expect("write a");
        fs::write(
            dir.path().join("SUMMARY.md"),
            "# Summary\n\n- [A](a.md)\n- [A again](a.md)\n",
        )
        .expect("write summary");
        let err = scan_book(dir.path(), "书", "站点").expect_err("duplicate must fail");
        assert!(matches!(err, BookError::DuplicateKey { .. }), "{err}");
        assert!(err.to_string().contains("GB004"), "{err}");
    }
}
