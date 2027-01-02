#![forbid(unsafe_code)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "重复版本来自上游传递依赖（windows-link/windows-sys 等），已在 tools/deny.toml skip 登记"
)]

//! Parsing and tree building for `GitBook` `SUMMARY.md` → TOC v1.
//!
//! The crate is split into two stages:
//!
//! * [`parse`] turns SUMMARY text into a raw tree. It performs no I/O and is
//!   therefore cheap to unit-test.
//! * [`resolve`] validates link targets against the book directory, applies
//!   case normalization, and produces `zola-toc` values plus diagnostics.
//!
//! [`parse_summary`] composes both. Missing and ambiguous files are reported
//! with the stable `GB00x` codes from `docs/contracts/gitbook.md`.

pub mod assets;
pub mod build;
pub mod content_fixes;
pub mod diagnostic;
pub mod font_preload;
pub mod json;
pub mod langs;
pub mod markdown;
pub mod multidoc;
pub mod parse;
pub mod preset;
pub mod resolve;
pub(crate) mod syntax;

use std::collections::BTreeMap;
use std::path::Path;

use zola_toc::{TocGroup, TocItem};

pub use diagnostic::{Diagnostic, Severity};
pub use parse::{RawGroup, RawNode, RawSummary};

/// Canonical site build script, embedded from the theme repository so every
/// generated `build.sh` and deployment pipeline runs the same pipeline.
pub const BUILD_SCRIPT: &str = include_str!("../../../../scripts/build-site.sh");

/// One page listed in SUMMARY.md.
///
/// `key`/`path` use the logical content path (with `.md`, `README.md` and
/// `index.md` mapped to `_index.md`). `source_rel` keeps the on-disk relative
/// path with its real letter case so later stages can read the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageEntry {
    /// Display title: the SUMMARY link text, or the file stem when empty.
    pub title: String,
    /// Logical content key without `@/` or a trailing fragment, for example
    /// `guide/page.md` or `guide/_index.md`.
    pub key: String,
    /// Zola internal link form `@/<key>`, as written into TOC items.
    pub path: String,
    /// On-disk path relative to the book root, keeping its real letter case.
    pub source_rel: String,
    /// Fragment from the SUMMARY link, if any (`page.md#intro` → `intro`).
    pub anchor: Option<String>,
    /// One-based SUMMARY line, used by P2b to interleave section indexes and
    /// pages when building `prev`/`next`.
    pub line: usize,
}

/// Result of parsing and resolving one SUMMARY.md.
#[derive(Debug, Clone, Default)]
pub struct ParsedSummary {
    /// The final v1 group tree (after the reference site's root nesting).
    pub groups: Vec<TocGroup>,
    /// Stable, ordered diagnostics.
    pub diagnostics: Vec<Diagnostic>,
    /// Pages in SUMMARY order, excluding directory indexes (`_index.md`).
    pub pages: Vec<PageEntry>,
    /// Directory indexes (`README.md`/`index.md` → `_index.md`) in SUMMARY
    /// order. Kept separate so `pages` matches the "content pages" count while
    /// later stages can still emit `prev`/`next` for section indexes.
    pub indexes: Vec<PageEntry>,
}

impl ParsedSummary {
    /// Number of `error` diagnostics.
    #[must_use]
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    /// Number of `warning` diagnostics.
    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    }

    /// Number of chapter groups: title-only tree items with children.
    ///
    /// For a book shaped like the reference site (`# Table of contents` plus
    /// 47 `##` chapters) this is 47, matching the "47 groups" metric used in
    /// the P2a acceptance check.
    #[must_use]
    pub fn group_count(&self) -> usize {
        fn count(items: &[TocItem]) -> usize {
            items
                .iter()
                .map(|item| {
                    let is_group =
                        item.path.is_none() && item.href.is_none() && item.children.is_some();
                    usize::from(is_group).saturating_add(item.children.as_deref().map_or(0, count))
                })
                .sum()
        }
        self.groups.iter().map(|group| count(&group.items)).sum()
    }

    /// Number of pages whose SUMMARY link carried an anchor. v1 keeps the
    /// page path and leaves anchor availability to P2b (`GB003`).
    #[must_use]
    pub fn anchor_count(&self) -> usize {
        self.pages
            .iter()
            .chain(self.indexes.iter())
            .filter(|page| page.anchor.is_some())
            .count()
    }

    /// Diagnostic counts keyed by code, sorted by code for stable output.
    #[must_use]
    pub fn counts_by_code(&self) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        for diagnostic in &self.diagnostics {
            let count = counts.entry(diagnostic.code.clone()).or_insert(0usize);
            *count = (*count).saturating_add(1);
        }
        counts
    }
}

/// Options for [`parse_summary_with_options`].
#[derive(Debug, Clone, Copy)]
pub struct ParseOptions<'a> {
    /// Book root used for file existence and case checks. No files are
    /// written.
    pub source_root: &'a Path,
    /// Path shown in diagnostics, normally the SUMMARY.md path as the user
    /// wrote it.
    pub summary_label: &'a str,
}

/// Parse SUMMARY text only. No filesystem access; useful for tests and for
/// callers that resolve targets themselves.
#[must_use]
pub fn parse_summary_text(summary: &str) -> (RawSummary, Vec<Diagnostic>) {
    parse::parse(summary, "SUMMARY.md")
}

/// Parse and resolve a SUMMARY.md against `source_root`.
#[must_use]
pub fn parse_summary(summary: &str, source_root: &Path) -> ParsedSummary {
    parse_summary_with_options(
        summary,
        &ParseOptions {
            source_root,
            summary_label: "SUMMARY.md",
        },
    )
}

/// Parse and resolve a SUMMARY.md, using `summary_label` in diagnostics.
#[must_use]
pub fn parse_summary_with_options(summary: &str, options: &ParseOptions<'_>) -> ParsedSummary {
    let (raw, mut diagnostics) = parse::parse(summary, options.summary_label);
    let mut resolved = resolve::resolve(&raw, options.source_root, options.summary_label);
    diagnostics.append(&mut resolved.diagnostics);
    ParsedSummary {
        groups: resolved.groups,
        diagnostics,
        pages: resolved.pages,
        indexes: resolved.indexes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_summary_yields_no_groups() {
        let parsed = parse_summary_text("");
        assert_eq!(parsed.0.groups.len(), 0);
        assert_eq!(parsed.1, []);
    }

    #[test]
    fn counts_by_code_is_sorted() {
        let mut parsed = ParsedSummary::default();
        parsed
            .diagnostics
            .push(Diagnostic::warning("GB009", "SUMMARY.md", Some(1), "x"));
        parsed
            .diagnostics
            .push(Diagnostic::error("GB001", "SUMMARY.md", Some(2), "y"));
        parsed
            .diagnostics
            .push(Diagnostic::warning("GB001", "SUMMARY.md", Some(3), "z"));
        let counts = parsed.counts_by_code();
        let keys: Vec<_> = counts.keys().cloned().collect();
        assert_eq!(keys, vec!["GB001".to_string(), "GB009".to_string()]);
        assert_eq!(counts.get("GB001"), Some(&2));
    }
}
