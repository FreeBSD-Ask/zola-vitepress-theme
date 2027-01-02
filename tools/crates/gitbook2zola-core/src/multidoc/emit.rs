#![forbid(unsafe_code)]

//! Site-level file emission: `zola.toml`, the home page, `toc.json`,
//! `build.sh` and `pagefind.yml`.
//!
//! These functions are pure (values in, file contents out) so the byte-level
//! parity with the TypeScript pipeline can be asserted in unit tests instead of
//! by diffing a generated site. Every string goes through
//! [`escape_json_string`], which is what the
//! reference implementation uses via `JSON.stringify`.

use std::fmt::Write as _;

use super::docs::DocSpec;
use super::nav::{SectionNavGroup, nav_toml, section_nav_toml};
use super::site::{NotFound, SiteConfig, SocialLink, format_js_number};
use crate::font_preload::first_screen_text;
use crate::json::escape_json_string;

/// Content of the generated `build.sh`: the theme's canonical
/// `scripts/build-site.sh` copied verbatim so generated sites and deployment
/// pipelines share one implementation.
pub const BUILD_SH: &str = crate::BUILD_SCRIPT;

/// 404 copy as a TOML inline table; only the fields the site supplied are
/// written, so Zola merges the rest from the theme's `not_found` default.
fn not_found_toml(not_found: &NotFound) -> String {
    let fields = [
        ("code", &not_found.code),
        ("title", &not_found.title),
        ("quote", &not_found.quote),
        ("link_text", &not_found.link_text),
        ("link", &not_found.link),
        ("link_label", &not_found.link_label),
    ]
    .into_iter()
    .filter_map(|(key, value)| {
        value
            .as_ref()
            .map(|text| format!("{key} = {}", escape_json_string(text)))
    })
    .collect::<Vec<_>>();
    if fields.is_empty() {
        String::new()
    } else {
        format!("not_found = {{ {} }}\n", fields.join(", "))
    }
}

/// Footer table as a TOML inline table; only the fields that exist are written.
fn footer_toml(footer: &super::site::Footer) -> String {
    let mut fields: Vec<String> = Vec::new();
    if let Some(message) = &footer.message {
        fields.push(format!("message = {}", escape_json_string(message)));
    }
    if let Some(copyright) = &footer.copyright {
        fields.push(format!("copyright = {}", escape_json_string(copyright)));
    }
    if let Some(logo) = &footer.logo {
        fields.push(format!("logo = {}", escape_json_string(logo)));
    }
    if let Some(logo_alt) = &footer.logo_alt {
        fields.push(format!("logo_alt = {}", escape_json_string(logo_alt)));
    }
    if fields.is_empty() {
        String::new()
    } else {
        format!("footer = {{ {} }}\n", fields.join(", "))
    }
}

/// The home page Markdown with `{{docs}}` expanded to the book list.
///
/// `String.replace` with a string pattern replaces only the first occurrence,
/// which is kept here.
#[must_use]
pub fn home_markdown(site: &SiteConfig, docs: &[DocSpec]) -> String {
    let doc_list = docs
        .iter()
        .map(|doc| format!("- [{}](@/{}/_index.md)", doc.title, doc.slug))
        .collect::<Vec<_>>()
        .join("\n");
    let home = if site.home.is_empty() {
        format!(
            "# {}\n\nDocuments in this site:\n\n{{{{docs}}}}\n",
            site.title
        )
    } else {
        site.home.clone()
    };
    match home.split_once("{{docs}}") {
        Some((before, after)) => {
            let mut out = String::with_capacity(home.len().saturating_add(doc_list.len()));
            out.push_str(before);
            out.push_str(&doc_list);
            out.push_str(after);
            out
        }
        None => home,
    }
}

/// First-screen text of the home page, used to pick the subset preloads.
#[must_use]
pub fn home_critical_text(site: &SiteConfig, home: &str) -> String {
    first_screen_text(&site.title, home, &[], &[], &[], 600)
}

/// `content/_index.md` for the aggregate site root.
pub fn home_page(site: &SiteConfig, home: &str, font_preload: &[u32]) -> String {
    let mut out = String::new();
    out.push_str("+++\n");
    let _ = writeln!(out, "title = {}", escape_json_string(&site.title));
    out.push_str("sort_by = \"weight\"\n");
    out.push_str("template = \"index.html\"\n");
    if !font_preload.is_empty() {
        out.push_str("[extra]\n");
        let list = font_preload
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(out, "font_preload = [{list}]");
    }
    out.push_str("+++\n");
    out.push_str(home.trim());
    out.push('\n');
    out
}

/// `toc.json` of the aggregate site: a TOC v1 document with one linked group
/// per book. The group title links straight to the book index, so no
/// placeholder item is emitted. Validated before serialization.
///
/// # Errors
///
/// Returns the validator's message when the generated document violates the
/// TOC v1 schema, and the serializer's message when pretty-printing fails.
pub fn toc_index_json(docs: &[DocSpec]) -> Result<String, String> {
    let groups = docs
        .iter()
        .map(|doc| zola_toc::TocGroup {
            title: doc.title.clone(),
            titles: None,
            collapsed: None,
            keys: None,
            root: None,
            link: Some(format!("@/{}/_index.md", doc.slug)),
            items: Vec::new(),
        })
        .collect();
    let document = zola_toc::TocDocument::new(groups);
    document.validate().map_err(|error| error.to_string())?;
    document.to_json_pretty().map_err(|error| error.to_string())
}

/// TOML key: bare when it only uses `A-Za-z0-9_-`, quoted otherwise.
fn toml_key(key: &str) -> String {
    if !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        key.to_string()
    } else {
        escape_json_string(key)
    }
}

/// Serialize any TOML value as an inline TOML expression. Tables become inline
/// tables so nested theme options (`i18n`, `language_names`, `hero`, …) can be
/// passed through without hand-written emitters. Datetimes are dropped.
fn render_toml_inline(value: &toml::Value) -> Option<String> {
    match value {
        toml::Value::String(text) => Some(escape_json_string(text)),
        toml::Value::Integer(number) => Some(number.to_string()),
        toml::Value::Float(number) => Some(format_js_number(*number)),
        toml::Value::Boolean(flag) => Some(flag.to_string()),
        toml::Value::Array(items) => {
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(render_toml_inline(item)?);
            }
            Some(format!("[{}]", parts.join(", ")))
        }
        toml::Value::Table(table) => {
            if table.is_empty() {
                return Some("{}".to_string());
            }
            let mut parts = Vec::with_capacity(table.len());
            for (key, item) in table {
                parts.push(format!("{} = {}", toml_key(key), render_toml_inline(item)?));
            }
            Some(format!("{{ {} }}", parts.join(", ")))
        }
        toml::Value::Datetime(_) => None,
    }
}

/// `[extra]` keys already emitted from the typed `SiteConfig` fields. Anything
/// else in `site.extra` is emitted verbatim after them.
const TYPED_EXTRA_KEYS: &[&str] = &[
    "site_title",
    "show_site_title",
    "logo",
    "logo_dark",
    "logo_alt",
    "logo_link",
    "logo_width",
    "logo_height",
    "favicon",
    "favicon_version",
    "og_image",
    "og_locale",
    "custom_css",
    "analytics_google",
    "analytics_google_loader",
    "feed_url",
    "outline_level",
    "pagefind",
    "math",
    "lightbox",
    "copy_code",
    "integrity",
    "last_updated_date_style",
    "last_updated_time_style",
    "last_updated_locale",
    "not_found",
    "nav",
    "section_nav",
    "social_links",
    "footer",
];

fn zola_bool(site: &SiteConfig, key: &str, default: bool) -> bool {
    site.zola
        .get(key)
        .and_then(toml::Value::as_bool)
        .unwrap_or(default)
}

fn zola_int(site: &SiteConfig, key: &str, default: i64) -> i64 {
    site.zola
        .get(key)
        .and_then(toml::Value::as_integer)
        .unwrap_or(default)
}

fn zola_array(site: &SiteConfig, key: &str) -> Option<String> {
    site.zola
        .get(key)
        .and_then(toml::Value::as_array)
        .map(|items| {
            format!(
                "[{}]",
                items
                    .iter()
                    .filter_map(render_toml_inline)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
}

fn zola_table<'a>(site: &'a SiteConfig, key: &str) -> Option<&'a toml::Table> {
    site.zola.get(key).and_then(toml::Value::as_table)
}

/// Emit a flat `[name]` table header and its scalar lines. Defaults keep their
/// documented order; override-only keys follow in sorted order.
fn emit_table(out: &mut String, header: &str, table: &toml::Table, defaults: &[(&str, &str)]) {
    let _ = writeln!(out, "\n[{header}]");
    let mut seen: Vec<&str> = Vec::new();
    for (key, fallback) in defaults {
        seen.push(key);
        let value = table
            .get(*key)
            .and_then(render_toml_inline)
            .unwrap_or_else(|| (*fallback).to_string());
        let _ = writeln!(out, "{} = {}", toml_key(key), value);
    }
    for (key, value) in table {
        if seen.contains(&key.as_str()) {
            continue;
        }
        if let Some(text) = render_toml_inline(value) {
            let _ = writeln!(out, "{} = {}", toml_key(key), text);
        }
    }
}

/// Render the `social_links` TOML array, empty when no links are configured.
fn social_section_toml(links: Option<&Vec<SocialLink>>) -> String {
    let Some(links) = links else {
        return String::new();
    };
    let social = links
        .iter()
        .map(|item| {
            format!(
                "  {{ icon = {}, link = {}, label = {} }},",
                escape_json_string(&item.icon),
                escape_json_string(&item.link),
                escape_json_string(&item.label)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    if social.is_empty() {
        "social_links = []\n".to_string()
    } else {
        format!("social_links = [\n{social}\n]\n")
    }
}

/// Generate `zola.toml`.
///
/// Only keys supplied by the project configuration are written; theme-owned
/// defaults stay in the theme's `theme.toml` and are merged by Zola.
pub fn zola_toml(
    base_url: &str,
    site: &SiteConfig,
    docs: &[DocSpec],
    section_nav: &[SectionNavGroup],
    theme_name: &str,
) -> String {
    let feed_url = site.feed_url.clone().unwrap_or_default();
    let analytics = [
        if site.analytics_google.is_empty() {
            String::new()
        } else {
            format!(
                "analytics_google = {}",
                escape_json_string(&site.analytics_google)
            )
        },
        if site.analytics_google_loader.is_empty() {
            String::new()
        } else {
            format!(
                "analytics_google_loader = {}",
                escape_json_string(&site.analytics_google_loader)
            )
        },
    ]
    .into_iter()
    .filter(|line| !line.is_empty())
    .collect::<Vec<_>>()
    .join("\n");

    let nav = nav_toml(docs, &site.nav_extra, &site.nav_docs_title, section_nav);
    let section_nav = section_nav_toml(section_nav);
    let social_section = social_section_toml(site.social_links.as_ref());
    let footer = site.footer.as_ref().map_or_default(footer_toml);

    let mut out = String::new();
    out.push_str("# 由 gitbook2zola 生成，请勿手工修改。\n");
    let _ = writeln!(out, "base_url = {}", escape_json_string(base_url));
    let _ = writeln!(out, "title = {}", escape_json_string(&site.title));
    let _ = writeln!(out, "description = {}", escape_json_string(&site.description));
    let _ = writeln!(
        out,
        "default_language = {}",
        escape_json_string(&site.default_language)
    ));
    if let Some(author) = site.zola.get("author").and_then(toml::Value::as_str) {
        let _ = writeln!(out, "author = {}", escape_json_string(author));
    }
    let _ = writeln!(out, "theme = {}", escape_json_string(theme_name));
    let _ = writeln!(
        out,
        "compile_sass = {}",
        zola_bool(site, "compile_sass", false)
    );
    // HTML 压缩默认开启：主题脚本按 DOM 读值，不受去空白与去引号影响；
    // 大站（librebsd 19363 页）已长期开启。站点可用 [zola] minify_html = false 关闭。
    let _ = writeln!(
        out,
        "minify_html = {}",
        zola_bool(site, "minify_html", true)
    );
    let _ = writeln!(
        out,
        "build_search_index = {}",
        zola_bool(site, "build_search_index", false)
    );
        zola_bool(site, "build_search_index", false)
    );
    let _ = writeln!(
        out,
        "generate_feeds = {}",
        zola_bool(site, "generate_feeds", true)
    );
    let feed_filenames = zola_array(site, "feed_filenames")
        .unwrap_or_else(|| r#"["rss.xml", "atom.xml"]"#.to_string());
    let _ = writeln!(out, "feed_filenames = {feed_filenames}");
    let _ = writeln!(out, "feed_limit = {}", zola_int(site, "feed_limit", 20));
    if site.zola.contains_key("generate_sitemap") {
        let _ = writeln!(
            out,
            "generate_sitemap = {}",
            zola_bool(site, "generate_sitemap", true)
        );
    }
    if site.zola.contains_key("generate_robots_txt") {
        let _ = writeln!(
            out,
            "generate_robots_txt = {}",
            zola_bool(site, "generate_robots_txt", true)
        );
    }
    let _ = writeln!(
        out,
        "hard_link_static = {}",
        zola_bool(site, "hard_link_static", false)
    );
    let skip_templating =
        zola_array(site, "skip_content_templating").unwrap_or_else(|| "[\"**/*.md\"]".to_string());
    let _ = writeln!(out, "skip_content_templating = {skip_templating}");

    let empty = toml::Table::new();
    let slugify = zola_table(site, "slugify").unwrap_or(&empty);
    emit_table(
        &mut out,
        "slugify",
        slugify,
        &[
            ("paths", "\"safe\""),
            ("taxonomies", "\"on\""),
            ("anchors", "\"on\""),
        ],
    );

    let markdown = zola_table(site, "markdown").unwrap_or(&empty);
    let mut markdown_flat = markdown.clone();
    let highlighting_override = markdown_flat.remove("highlighting");
    emit_table(
        &mut out,
        "markdown",
        &markdown_flat,
        &[
            ("smart_punctuation", "false"),
            ("bottom_footnotes", "true"),
            // Zola 内建懒加载：书稿里的 Markdown 图片全部靠它获得
            // loading="lazy" decoding="async"；image 组件只覆盖显式使用它的页面。
            ("lazy_async_image", "true"),
            ("github_alerts", "true"),
            ("insert_anchor_links", "\"right\""),
            ("external_links_target_blank", "true"),
            ("external_links_no_referrer", "true"),
            ("external_links_external", "false"),
        ],
    );
    let highlighting = highlighting_override
        .as_ref()
        .and_then(toml::Value::as_table)
        .unwrap_or(&empty);
    // `theme` 与 `light_theme`/`dark_theme` 在 Zola 中互斥：用户显式指定单主题
    // 时不能再补默认的双主题键，否则生成出的 `zola.toml` 会让 Zola 初始化失败。
    let single_theme = highlighting.contains_key("theme");
    let mut highlighting_defaults: Vec<(&str, &str)> = vec![("style", "\"inline\"")];
    if !single_theme {
        highlighting_defaults.push(("light_theme", "\"github-light-high-contrast\""));
        highlighting_defaults.push(("dark_theme", "\"github-dark-high-contrast\""));
    }
    highlighting_defaults.extend([
        ("error_on_missing_language", "false"),
        ("add_color_scheme", "false"),
        ("data_attr_position", "\"pre\""),
    ]);
    emit_table(
        &mut out,
        "markdown.highlighting",
        highlighting,
        &highlighting_defaults,
    );

    let link_checker = zola_table(site, "link_checker").unwrap_or(&empty);
    emit_table(
        &mut out,
        "link_checker",
        link_checker,
        &[("internal_level", "\"error\"")],
    );

    if let Some(search) = zola_table(site, "search") {
        emit_table(&mut out, "search", search, &[]);
    }

    out.push_str("\n[extra]\n");
    if let Some(value) = &site.site_title {
        let _ = writeln!(out, "site_title = {}", escape_json_string(value));
    }
    if let Some(value) = site.show_site_title {
        let _ = writeln!(out, "show_site_title = {value}");
    }
    if let Some(value) = &site.logo {
        let _ = writeln!(out, "logo = {}", escape_json_string(value));
    }
    if let Some(value) = &site.logo_dark {
        let _ = writeln!(out, "logo_dark = {}", escape_json_string(value));
    }
    if let Some(value) = &site.logo_alt {
        let _ = writeln!(out, "logo_alt = {}", escape_json_string(value));
    }
    if let Some(value) = &site.logo_link {
        let _ = writeln!(out, "logo_link = {}", escape_json_string(value));
    }
    if let Some(value) = site.logo_width {
        let _ = writeln!(out, "logo_width = {}", format_js_number(value));
    }
    if let Some(value) = site.logo_height {
        let _ = writeln!(out, "logo_height = {}", format_js_number(value));
    }
    if let Some(value) = &site.favicon {
        let _ = writeln!(out, "favicon = {}", escape_json_string(value));
    }
    if let Some(value) = &site.favicon_version {
        let _ = writeln!(out, "favicon_version = {}", escape_json_string(value));
    }
    if let Some(value) = &site.og_image {
        let _ = writeln!(out, "og_image = {}", escape_json_string(value));
    }
    if let Some(value) = &site.og_locale {
        let _ = writeln!(out, "og_locale = {}", escape_json_string(value));
    }
    if let Some(value) = &site.custom_css {
        let _ = writeln!(out, "custom_css = {}", escape_json_string(value));
    }
    let _ = writeln!(out, "feed_url = {}", escape_json_string(&feed_url));
    if let Some(value) = &site.outline_level
        && let Some(rendered) = render_toml_inline(value)
    {
        let _ = writeln!(out, "outline_level = {rendered}");
    }
    if let Some(value) = site.pagefind {
        let _ = writeln!(out, "pagefind = {value}");
    }
    if let Some(value) = site.math {
        let _ = writeln!(out, "math = {value}");
    }
    if let Some(value) = site.lightbox {
        let _ = writeln!(out, "lightbox = {value}");
    }
    if let Some(value) = site.copy_code {
        let _ = writeln!(out, "copy_code = {value}");
    }
    if let Some(value) = site.integrity {
        let _ = writeln!(out, "integrity = {value}");
    }
    if let Some(value) = &site.last_updated_date_style {
        let _ = writeln!(
            out,
            "last_updated_date_style = {}",
            escape_json_string(value)
        );
    }
    if let Some(value) = &site.last_updated_time_style {
        let _ = writeln!(
            out,
            "last_updated_time_style = {}",
            escape_json_string(value)
        );
    }
    if let Some(value) = &site.last_updated_locale {
        let _ = writeln!(
            out,
            "last_updated_locale = {}",
            escape_json_string(value)
        );
    }
    if !analytics.is_empty() {
        out.push_str(&analytics);
        out.push('\n');
    }
    out.push_str(&nav);
    out.push_str(&section_nav);
    out.push_str(&social_section);
    if let Some(value) = &site.not_found {
        out.push_str(&not_found_toml(value));
    }
    out.push_str(&footer);
    // 通用透传：`[extra]` 中未被强类型字段消费的键原样写出（含嵌套表与数组
    // 的数组），这样主题新增选项时构建器不需要跟着改。
    for (key, value) in &site.extra {
        if TYPED_EXTRA_KEYS.contains(&key.as_str()) {
            continue;
        }
        if let Some(rendered) = render_toml_inline(value) {
            let _ = writeln!(out, "{} = {}", toml_key(key), rendered);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multidoc::site::{Footer, NavItem, SiteConfig};

    fn doc(slug: &str, title: &str) -> DocSpec {
        DocSpec {
            slug: slug.to_string(),
            dir: slug.to_string(),
            title: title.to_string(),
            repo: "owner/repo".to_string(),
            branch: None,
            assets: None,
            group: None,
            subtitle: None,
        }
    }

    #[test]
    fn expands_the_docs_placeholder_once() {
        let site = SiteConfig {
            title: "站点".to_string(),
            home: "# 欢迎\n\n{{docs}}\n\n{{docs}}\n".to_string(),
            ..SiteConfig::default()
        };
        let docs = vec![doc("a", "甲"), doc("b", "乙")];
        let home = home_markdown(&site, &docs);
        assert_eq!(
            home,
            "# 欢迎\n\n- [甲](@/a/_index.md)\n- [乙](@/b/_index.md)\n\n{{docs}}\n"
        );
    }

    #[test]
    fn default_home_lists_the_books() {
        let site = SiteConfig {
            title: "多文档".to_string(),
            ..SiteConfig::default()
        };
        let docs = vec![doc("a", "甲")];
        assert_eq!(
            home_markdown(&site, &docs),
            "# 多文档\n\nDocuments in this site:\n\n- [甲](@/a/_index.md)\n"
        );
    }

    #[test]
    fn home_page_carries_font_preload_without_critical_text() {
        let site = SiteConfig {
            title: "站点".to_string(),
            ..SiteConfig::default()
        };
        let page = home_page(&site, "# 站点\n\n正文\n", &[5, 7]);
        assert_eq!(
            page,
            "+++\ntitle = \"站点\"\nsort_by = \"weight\"\ntemplate = \"index.html\"\n[extra]\nfont_preload = [5, 7]\n+++\n# 站点\n\n正文\n"
        );
    }

    #[test]
    fn home_page_without_fonts_has_no_extra_table() {
        let site = SiteConfig {
            title: "站点".to_string(),
            ..SiteConfig::default()
        };
        let page = home_page(&site, "正文\n", &[]);
        assert_eq!(
            page,
            "+++\ntitle = \"站点\"\nsort_by = \"weight\"\ntemplate = \"index.html\"\n+++\n正文\n"
        );
    }

    #[test]
    fn toc_index_has_one_group_per_book() {
        let docs = vec![doc("a", "甲"), doc("b", "乙")];
        let json = toc_index_json(&docs).expect("valid toc index");
        assert_eq!(
            json,
            "{\n  \"version\": 1,\n  \"groups\": [\n    {\n      \"title\": \"甲\",\n      \"link\": \"@/a/_index.md\"\n    },\n    {\n      \"title\": \"乙\",\n      \"link\": \"@/b/_index.md\"\n    }\n  ]\n}\n"
        );
        let parsed = zola_toc::TocDocument::from_json_str(&json).expect("parse");
        parsed.validate().expect("validate v1");
        assert_eq!(parsed.to_json_pretty().expect("pretty"), json);
    }

    #[test]
    fn zola_toml_starts_with_the_reference_header_and_omits_theme_defaults() {
        let docs = vec![doc("a", "甲")];
        let site = SiteConfig::default();
        let toml = zola_toml(
            "https://example.com",
            &site,
            &docs,
            &[],
            "zola-vitepress-theme",
        );
        assert!(toml.starts_with("# 由 gitbook2zola 生成，请勿手工修改。\nbase_url = \"https://example.com\"\ntitle = \"Multi-document site\"\n"));
        assert!(toml.contains("\n[link_checker]\ninternal_level = \"error\"\n"));
        assert!(toml.contains("feed_url = \"\"\n"));
        assert!(toml.contains("feed_filenames = [\"rss.xml\", \"atom.xml\"]\n"));
        // Theme-owned keys come from the theme's `theme.toml` when the project
        // config does not override them.
        assert!(!toml.contains("logo = "));
        assert!(!toml.contains("logo_width"));
        assert!(!toml.contains("favicon"));
        assert!(!toml.contains("pagefind"));
        assert!(!toml.contains("outline_level"));
        assert!(!toml.contains("social_links"));
        assert!(!toml.contains("last_updated_date_style"));
        assert!(toml.contains("nav = ["));
    }

    #[test]
    fn zola_toml_defaults_enable_html_minify_and_lazy_images() {
        // 书稿里的 Markdown 图片只能靠 Zola 内建懒加载（image 组件只覆盖显式
        // 使用它的页面）；HTML 压缩不影响按 DOM 读值的主题脚本。两项默认开启，
        // 站点都能用 [zola] 显式关闭。
        let docs = vec![doc("a", "甲")];
        let toml = zola_toml(
            "https://example.com",
            &SiteConfig::default(),
            &docs,
            &[],
            "zola-vitepress-theme",
        );
        assert!(toml.contains("\nminify_html = true\n"), "{toml}");
        assert!(toml.contains("\nlazy_async_image = true\n"), "{toml}");

        let mut markdown = toml::Table::new();
        markdown.insert("lazy_async_image".to_string(), toml::Value::Boolean(false));
        let mut zola = toml::Table::new();
        zola.insert("minify_html".to_string(), toml::Value::Boolean(false));
        zola.insert("markdown".to_string(), toml::Value::Table(markdown));
        let site = SiteConfig {
            zola,
            ..SiteConfig::default()
        };
        let toml = zola_toml(
            "https://example.com",
            &site,
            &docs,
            &[],
            "zola-vitepress-theme",
        );
        assert!(toml.contains("\nminify_html = false\n"), "{toml}");
        assert!(toml.contains("\nlazy_async_image = false\n"), "{toml}");
    }

    #[test]
    fn zola_toml_writes_theme_overrides_when_present() {
        let docs = vec![doc("a", "甲")];
        let site = SiteConfig {
            site_title: Some("社区".to_string()),
            logo: Some("brand.svg".to_string()),
            logo_width: Some(48.0),
            logo_height: Some(40.0),
            favicon: Some("icon.ico".to_string()),
            favicon_version: Some("4".to_string()),
            feed_url: Some("/feed.rss".to_string()),
            outline_level: Some(toml::Value::Array(vec![
                toml::Value::Integer(2),
                toml::Value::Integer(4),
            ])),
            pagefind: Some(true),
            integrity: Some(false),
            last_updated_date_style: Some("long".to_string()),
            last_updated_time_style: Some("short".to_string()),
            last_updated_locale: Some("zh-CN".to_string()),
            social_links: Some(vec![SocialLink {
                icon: "rss".to_string(),
                link: "/feed.rss".to_string(),
                label: "RSS".to_string(),
            }]),
            ..SiteConfig::default()
        };
        let toml = zola_toml(
            "https://example.com",
            &site,
            &docs,
            &[],
            "zola-vitepress-theme",
        );
        assert!(toml.contains("\nsite_title = \"社区\"\n"));
        assert!(toml.contains("\nlogo = \"brand.svg\"\n"));
        assert!(toml.contains("\nlogo_width = 48\nlogo_height = 40\n"));
        assert!(toml.contains("\nfavicon = \"icon.ico\"\n"));
        assert!(toml.contains("\nfavicon_version = \"4\"\n"));
        assert!(toml.contains("\nfeed_url = \"/feed.rss\"\n"));
        assert!(toml.contains("\noutline_level = [2, 4]\n"));
        assert!(toml.contains("\npagefind = true\n"));
        assert!(toml.contains("\nintegrity = false\n"));
        assert!(toml.contains("\nlast_updated_date_style = \"long\"\n"));
        assert!(toml.contains("\nlast_updated_time_style = \"short\"\n"));
        assert!(toml.contains("\nlast_updated_locale = \"zh-CN\"\n"));
        assert!(toml.ends_with(
            "social_links = [\n  { icon = \"rss\", link = \"/feed.rss\", label = \"RSS\" },\n]\n"
        ));
    }

    #[test]
    fn zola_toml_passes_through_unknown_extra_keys() {
        let docs = vec![doc("a", "甲")];
        let mut extra = toml::Table::new();
        extra.insert(
            "outline_strip_numbering".to_string(),
            toml::Value::Boolean(false),
        );
        extra.insert(
            "font_preload".to_string(),
            toml::Value::Array(vec![toml::Value::String("fonts/x.woff2".to_string())]),
        );
        let mut zh = toml::Table::new();
        zh.insert(
            "outline_label".to_string(),
            toml::Value::String("本页".to_string()),
        );
        let mut i18n = toml::Table::new();
        i18n.insert("zh-CN".to_string(), toml::Value::Table(zh));
        extra.insert("i18n".to_string(), toml::Value::Table(i18n));
        let site = SiteConfig {
            extra,
            ..SiteConfig::default()
        };
        let toml = zola_toml(
            "https://example.com",
            &site,
            &docs,
            &[],
            "zola-vitepress-theme",
        );
        assert!(toml.contains("\noutline_strip_numbering = false\n"));
        assert!(toml.contains("font_preload = [\"fonts/x.woff2\"]\n"));
        assert!(toml.contains("i18n = { zh-CN = { outline_label = \"本页\" } }\n"));
    }

    #[test]
    fn zola_toml_applies_zola_overrides() {
        let docs = vec![doc("a", "甲")];
        let mut markdown = toml::Table::new();
        markdown.insert(
            "insert_anchor_links".to_string(),
            toml::Value::String("false".to_string()),
        );
        let mut highlighting = toml::Table::new();
        highlighting.insert(
            "light_theme".to_string(),
            toml::Value::String("github-light-high-contrast".to_string()),
        );
        markdown.insert("highlighting".to_string(), toml::Value::Table(highlighting));
        let mut link_checker = toml::Table::new();
        link_checker.insert(
            "external_level".to_string(),
            toml::Value::String("warn".to_string()),
        );
        let mut zola = toml::Table::new();
        zola.insert("minify_html".to_string(), toml::Value::Boolean(true));
        zola.insert(
            "author".to_string(),
            toml::Value::String("FreeBSD 中文社区".to_string()),
        );
        zola.insert("feed_limit".to_string(), toml::Value::Integer(50));
        zola.insert("generate_sitemap".to_string(), toml::Value::Boolean(true));
        zola.insert(
            "feed_filenames".to_string(),
            toml::Value::Array(vec![toml::Value::String("atom.xml".to_string())]),
        );
        zola.insert("markdown".to_string(), toml::Value::Table(markdown));
        zola.insert("link_checker".to_string(), toml::Value::Table(link_checker));
        let site = SiteConfig {
            zola,
            ..SiteConfig::default()
        };
        let toml = zola_toml("https://example.com", &site, &docs, &[], "my-theme");
        assert!(toml.contains("theme = \"my-theme\"\n"));
        assert!(toml.contains("minify_html = true\n"));
        assert!(toml.contains("author = \"FreeBSD 中文社区\"\n"));
        assert!(toml.contains("feed_filenames = [\"atom.xml\"]\n"));
        assert!(toml.contains("feed_limit = 50\n"));
        assert!(toml.contains("generate_sitemap = true\n"));
        assert!(toml.contains("[markdown]\n"));
        assert!(toml.contains("insert_anchor_links = \"false\"\n"));
        assert!(toml.contains("[markdown.highlighting]\n"));
        assert!(toml.contains("light_theme = \"github-light-high-contrast\"\n"));
        assert!(
            toml.contains(
                "[link_checker]\ninternal_level = \"error\"\nexternal_level = \"warn\"\n"
            )
        );
        // 生成的 zola.toml 必须能被 TOML 解析器读回（覆盖手写/转义错误）。
        let _parsed: toml::Table = toml::from_str(&toml).expect("generated zola.toml must parse");
    }

    #[test]
    fn zola_toml_keeps_single_highlight_theme_exclusive() {
        let docs = vec![doc("a", "甲")];
        let mut highlighting = toml::Table::new();
        highlighting.insert(
            "theme".to_string(),
            toml::Value::String("github-dark".to_string()),
        );
        let mut markdown = toml::Table::new();
        markdown.insert("highlighting".to_string(), toml::Value::Table(highlighting));
        let mut zola = toml::Table::new();
        zola.insert("markdown".to_string(), toml::Value::Table(markdown));
        let site = SiteConfig {
            zola,
            ..SiteConfig::default()
        };
        let toml = zola_toml("https://example.com", &site, &docs, &[], "my-theme");
        assert!(toml.contains("theme = \"github-dark\"\n"));
        assert!(!toml.contains("light_theme"));
        assert!(!toml.contains("dark_theme"));
    }

    #[test]
    fn zola_toml_writes_empty_social_links_when_explicitly_cleared() {
        let docs = vec![doc("a", "甲")];
        let site = SiteConfig {
            social_links: Some(Vec::new()),
            ..SiteConfig::default()
        };
        let toml = zola_toml("", &site, &docs, &[], "zola-vitepress-theme");
        assert!(toml.ends_with("social_links = []\n"));
        assert!(toml.contains("feed_url = \"\"\n"));
    }

    #[test]
    fn zola_toml_writes_analytics_nav_and_footer_in_order() {
        let docs = vec![doc("a", "甲")];
        let site = SiteConfig {
            analytics_google: "G-1".to_string(),
            analytics_google_loader: "G-2".to_string(),
            nav_extra: vec![NavItem {
                text: "社区".to_string(),
                link: "https://example.com".to_string(),
            }],
            footer: Some(Footer {
                message: Some("页脚".to_string()),
                copyright: Some("© 2026".to_string()),
                logo: Some("footer-logo.svg".to_string()),
                logo_alt: Some("页脚标志".to_string()),
            }),
            ..SiteConfig::default()
        };
        let toml = zola_toml("", &site, &docs, &[], "zola-vitepress-theme");
        let extra = toml.split("[extra]").nth(1).expect("extra");
        let analytics = extra.find("analytics_google = \"G-1\"").expect("analytics");
        let loader = extra
            .find("analytics_google_loader = \"G-2\"")
            .expect("loader");
        let nav = extra.find("nav = [").expect("nav");
        assert!(analytics < loader && loader < nav);
        assert!(extra.contains("  { text = \"Documents\", items = ["));
        assert!(extra.ends_with(
            "footer = { message = \"页脚\", copyright = \"© 2026\", logo = \"footer-logo.svg\", logo_alt = \"页脚标志\" }\n"
        ));
        assert!(toml.contains("feed_url = \"\"\n"));
    }

    #[test]
    fn build_script_is_the_theme_canonical_script() {
        assert_eq!(BUILD_SH, crate::BUILD_SCRIPT);
        assert!(BUILD_SH.starts_with("#!/bin/sh\n# Unified site build:"));
        assert!(BUILD_SH.ends_with("fi\n"));
        assert!(BUILD_SH.contains("pagefind_extended --site public"));
    }

    #[test]
    fn not_found_table_is_emitted_only_for_supplied_fields() {
        let mut site = SiteConfig::default();
        let docs = vec![doc("a", "甲")];
        assert!(
            !zola_toml(
                "https://example.com",
                &site,
                &docs,
                &[],
                "zola-vitepress-theme"
            )
            .contains("not_found")
        );

        site.not_found = Some(NotFound {
            code: Some("404".to_string()),
            quote: Some("哎呀".to_string()),
            ..NotFound::default()
        });
        let toml = zola_toml(
            "https://example.com",
            &site,
            &docs,
            &[],
            "zola-vitepress-theme",
        );
        assert!(toml.contains("not_found = { code = \"404\", quote = \"哎呀\" }\n"));
    }
}
