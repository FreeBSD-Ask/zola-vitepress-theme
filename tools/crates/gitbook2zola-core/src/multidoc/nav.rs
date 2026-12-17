#![forbid(unsafe_code)]

//! Top-bar navigation emission: the "documents" dropdown and the grouped
//! `section_nav` row.
//!
//! The reference implementation writes one inline TOML table per group, with
//! a trailing comma on every line (TOML allows a trailing comma in an array),
//! and a single-book group carries a `link` so the template renders it as a
//! direct link instead of a dropdown.

use thiserror::Error;

use crate::json::escape_json_string;

use super::docs::{is_safe_slug, DocSpec};

/// One book inside a section-nav group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteNavItem {
    pub text: String,
    pub link: String,
    /// `^/<slug>/` — highlights the group entry on every page of that book.
    pub active_match: String,
    /// Optional subtitle shown under the book title in the dropdown.
    pub subtitle: Option<String>,
}

/// One top-bar group (a row of books under a shared label).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionNavGroup {
    pub title: String,
    /// `^/(<slug>|<slug>)/` — highlights the group across all its books.
    pub active_match: String,
    /// Present when the group has exactly one book: the label is the link.
    pub link: Option<String>,
    pub items: Vec<SiteNavItem>,
}

/// Errors raised while building the section navigation.
#[derive(Debug, Error)]
pub enum NavError {
    #[error("docs: slug \"{0}\" must be a single safe path segment")]
    UnsafeSlug(String),
}

/// Build the top-bar groups.
///
/// Enabled as soon as one book declares a `group`. Groups keep the order of
/// their first appearance, and books without a group land in the category named
/// by `docs_title`, so no book can be lost.
pub fn build_section_nav(
    docs: &[DocSpec],
    docs_title: &str,
) -> Result<Vec<SectionNavGroup>, NavError> {
    let has_group = docs.iter().any(|doc| {
        doc.group
            .as_deref()
            .map(str::trim)
            .is_some_and(|group| !group.is_empty())
    });
    if !has_group {
        return Ok(Vec::new());
    }
    let fallback = {
        let title = docs_title.trim();
        if title.is_empty() {
            "文档".to_string()
        } else {
            title.to_string()
        }
    };

    // Insertion-ordered buckets: the first appearance of a title fixes its slot.
    let mut order: Vec<String> = Vec::new();
    let mut members: Vec<Vec<&DocSpec>> = Vec::new();
    for doc in docs {
        let title = doc
            .group
            .as_deref()
            .map(str::trim)
            .filter(|group| !group.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| fallback.clone());
        match order.iter().position(|existing| existing == &title) {
            Some(index) => members[index].push(doc),
            None => {
                order.push(title);
                members.push(vec![doc]);
            }
        }
    }

    let mut groups = Vec::with_capacity(order.len());
    for (title, list) in order.into_iter().zip(members) {
        let mut slugs = Vec::with_capacity(list.len());
        for doc in &list {
            // The slug is spliced into an alternation; the character set is
            // restricted, so `-` and `_` stay literal, but re-check anyway.
            if !is_safe_slug(&doc.slug) {
                return Err(NavError::UnsafeSlug(doc.slug.clone()));
            }
            slugs.push(doc.slug.clone());
        }
        let items: Vec<SiteNavItem> = list
            .iter()
            .map(|doc| SiteNavItem {
                text: doc.title.clone(),
                link: format!("@/{}/_index.md", doc.slug),
                active_match: format!("^/{}/", doc.slug),
                subtitle: doc.subtitle.clone(),
            })
            .collect();
        let link = if items.len() == 1 {
            Some(items[0].link.clone())
        } else {
            None
        };
        groups.push(SectionNavGroup {
            title,
            active_match: format!("^/({})/", slugs.join("|")),
            link,
            items,
        });
    }
    Ok(groups)
}

/// `nav = [...]` block, or `nav = []` when there is nothing to emit.
///
/// Once the grouped row is enabled the books live in the second row, so the
/// first row keeps only the flat `nav_extra` entries.
pub fn nav_toml(
    docs: &[DocSpec],
    nav_extra: &[super::site::NavItem],
    nav_docs_title: &str,
    section_nav: &[SectionNavGroup],
) -> String {
    let nav_extra_lines: Vec<String> = nav_extra
        .iter()
        .map(|item| {
            format!(
                "  {{ text = {}, link = {} }},",
                escape_json_string(&item.text),
                escape_json_string(&item.link)
            )
        })
        .collect();
    let lines: Vec<String> = if section_nav.is_empty() {
        let doc_menu_items: Vec<String> = docs
            .iter()
            .map(|doc| {
                format!(
                    "    {{ text = {}, link = {} }},",
                    escape_json_string(&doc.title),
                    escape_json_string(&format!("@/{}/_index.md", doc.slug))
                )
            })
            .collect();
        let mut lines = vec![
            format!(
                "  {{ text = {}, items = [",
                escape_json_string(nav_docs_title)
            ),
            doc_menu_items.join("\n"),
            "  ] },".to_string(),
        ];
        lines.extend(nav_extra_lines);
        lines
    } else {
        nav_extra_lines
    };
    if lines.is_empty() {
        return "nav = []\n".to_string();
    }
    format!("nav = [\n{}\n]\n", lines.join("\n"))
}

/// `section_nav = [...]` block, empty when no book declares a group.
pub fn section_nav_toml(groups: &[SectionNavGroup]) -> String {
    if groups.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = groups
        .iter()
        .map(|group| {
            let mut head = vec![
                format!("title = {}", escape_json_string(&group.title)),
                format!("activeMatch = {}", escape_json_string(&group.active_match)),
            ];
            if let Some(link) = &group.link {
                head.push(format!("link = {}", escape_json_string(link)));
            }
            let items: Vec<String> = group
                .items
                .iter()
                .map(|item| {
                    let subtitle = item
                        .subtitle
                        .as_deref()
                        .map(|subtitle| format!(", subtitle = {}", escape_json_string(subtitle)))
                        .unwrap_or_default();
                    format!(
                        "      {{ text = {}, link = {}, activeMatch = {}{} }},",
                        escape_json_string(&item.text),
                        escape_json_string(&item.link),
                        escape_json_string(&item.active_match),
                        subtitle
                    )
                })
                .collect();
            format!(
                "  {{ {}, items = [\n{}\n  ] }},",
                head.join(", "),
                items.join("\n")
            )
        })
        .collect();
    format!("section_nav = [\n{}\n]\n", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multidoc::docs::DocSpec;

    fn doc(slug: &str, group: Option<&str>) -> DocSpec {
        doc_with_subtitle(slug, group, None)
    }

    fn doc_with_subtitle(slug: &str, group: Option<&str>, subtitle: Option<&str>) -> DocSpec {
        DocSpec {
            slug: slug.to_string(),
            dir: slug.to_string(),
            title: format!("《{slug}》"),
            repo: "owner/repo".to_string(),
            branch: None,
            assets: None,
            group: group.map(str::to_string),
            subtitle: subtitle.map(str::to_string),
        }
    }

    #[test]
    fn no_groups_disables_section_nav() {
        let docs = vec![doc("a", None), doc("b", Some("  "))];
        assert!(build_section_nav(&docs, "文档").expect("nav").is_empty());
    }

    #[test]
    fn groups_follow_first_appearance_and_keep_order() {
        let docs = vec![
            doc("a", Some("官方文档")),
            doc("b", Some("期刊")),
            doc("c", Some("官方文档")),
        ];
        let groups = build_section_nav(&docs, "文档").expect("nav");
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].title, "官方文档");
        assert_eq!(groups[0].active_match, "^/(a|c)/");
        assert_eq!(groups[0].link, None);
        assert_eq!(groups[0].items.len(), 2);
        assert_eq!(groups[1].title, "期刊");
    }

    #[test]
    fn single_book_group_links_directly() {
        let docs = vec![doc("a", Some("期刊"))];
        let groups = build_section_nav(&docs, "文档").expect("nav");
        assert_eq!(groups[0].link.as_deref(), Some("@/a/_index.md"));
        assert_eq!(groups[0].active_match, "^/(a)/");
    }

    #[test]
    fn ungrouped_books_fall_back_to_docs_title() {
        let docs = vec![doc("a", None), doc("b", Some("期刊"))];
        let groups = build_section_nav(&docs, " 书籍 ").expect("nav");
        assert_eq!(groups[0].title, "书籍");
        assert_eq!(groups[0].items[0].text, "《a》");
        let groups = build_section_nav(&docs, "   ").expect("nav");
        assert_eq!(groups[0].title, "文档");
    }

    #[test]
    fn rejects_unsafe_slugs_in_groups() {
        let docs = vec![doc("a/b", Some("组"))];
        assert!(build_section_nav(&docs, "文档").is_err());
    }

    #[test]
    fn nav_with_section_nav_keeps_only_extra_items() {
        let docs = vec![doc("a", Some("组"))];
        let groups = build_section_nav(&docs, "文档").expect("nav");
        let extra = vec![super::super::site::NavItem {
            text: "社区".to_string(),
            link: "https://example.com".to_string(),
        }];
        let toml = nav_toml(&docs, &extra, "文档", &groups);
        assert_eq!(
            toml,
            "nav = [\n  { text = \"社区\", link = \"https://example.com\" },\n]\n"
        );
    }

    #[test]
    fn nav_without_section_nav_emits_the_documents_dropdown() {
        let docs = vec![doc("a", None), doc("b", None)];
        let toml = nav_toml(&docs, &[], "文档", &[]);
        assert_eq!(
            toml,
            "nav = [\n  { text = \"文档\", items = [\n    { text = \"《a》\", link = \"@/a/_index.md\" },\n    { text = \"《b》\", link = \"@/b/_index.md\" },\n  ] },\n]\n"
        );
    }

    #[test]
    fn empty_nav_is_an_empty_array() {
        // Only reachable when the grouped row carries every book and no
        // `nav_extra` entry is configured.
        let docs = vec![doc("a", Some("组"))];
        let groups = build_section_nav(&docs, "文档").expect("nav");
        assert_eq!(nav_toml(&[], &[], "文档", &groups), "nav = []\n");
    }

    #[test]
    fn build_section_nav_copies_subtitles() {
        let docs = vec![
            doc_with_subtitle("a", Some("官方文档"), Some("FreeBSD 手册")),
            doc("b", Some("官方文档")),
        ];
        let groups = build_section_nav(&docs, "文档").expect("nav");
        assert_eq!(groups[0].items[0].subtitle.as_deref(), Some("FreeBSD 手册"));
        assert_eq!(groups[0].items[1].subtitle, None);
    }

    #[test]
    fn section_nav_table_lists_items_with_trailing_commas() {
        let docs = vec![doc("a", Some("组")), doc("b", Some("组"))];
        let groups = build_section_nav(&docs, "文档").expect("nav");
        let toml = section_nav_toml(&groups);
        assert!(toml.starts_with(
            "section_nav = [\n  { title = \"组\", activeMatch = \"^/(a|b)/\", items = [\n"
        ));
        assert!(toml.contains(
            "      { text = \"《a》\", link = \"@/a/_index.md\", activeMatch = \"^/a/\" },"
        ));
        assert!(toml.ends_with("  ] },\n]\n"));
    }

    #[test]
    fn empty_section_nav_emits_nothing() {
        assert_eq!(section_nav_toml(&[]), "");
    }

    #[test]
    fn section_nav_table_writes_subtitles_only_when_present() {
        let docs = vec![
            doc_with_subtitle("a", Some("组"), Some("FreeBSD 手册")),
            doc("b", Some("组")),
        ];
        let groups = build_section_nav(&docs, "文档").expect("nav");
        assert_eq!(
            section_nav_toml(&groups),
            "section_nav = [\n  { title = \"组\", activeMatch = \"^/(a|b)/\", items = [\n      { text = \"《a》\", link = \"@/a/_index.md\", activeMatch = \"^/a/\", subtitle = \"FreeBSD 手册\" },\n      { text = \"《b》\", link = \"@/b/_index.md\", activeMatch = \"^/b/\" },\n  ] },\n]\n"
        );

        let docs = vec![doc("a", Some("组")), doc("b", Some("组"))];
        let groups = build_section_nav(&docs, "文档").expect("nav");
        assert_eq!(
            section_nav_toml(&groups),
            "section_nav = [\n  { title = \"组\", activeMatch = \"^/(a|b)/\", items = [\n      { text = \"《a》\", link = \"@/a/_index.md\", activeMatch = \"^/a/\" },\n      { text = \"《b》\", link = \"@/b/_index.md\", activeMatch = \"^/b/\" },\n  ] },\n]\n"
        );
    }

    #[test]
    fn section_nav_subtitle_uses_json_escapes() {
        let docs = vec![doc_with_subtitle("a", Some("组"), Some("他说 \"你好\""))];
        let groups = build_section_nav(&docs, "文档").expect("nav");
        let toml = section_nav_toml(&groups);
        assert!(toml.contains(r#"subtitle = "他说 \"你好\"" },"#));
    }
}
