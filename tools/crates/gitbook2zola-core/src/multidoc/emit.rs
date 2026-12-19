#![forbid(unsafe_code)]

//! Site-level file emission: `zola.toml`, the home page, `toc.json`,
//! `build.sh` and `pagefind.yml`.
//!
//! These functions are pure (values in, file contents out) so the byte-level
//! parity with the TypeScript pipeline can be asserted in unit tests instead of
//! by diffing a generated site. Every string goes through
//! [`escape_json_string`](crate::json::escape_json_string), which is what the
//! reference implementation uses via `JSON.stringify`.

use super::docs::DocSpec;
use super::nav::{nav_toml, section_nav_toml, SectionNavGroup};
use super::site::{format_js_number, NotFound, SiteConfig};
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

/// Footer table as a TOML inline table; only the texts that exist are written.
fn footer_toml(footer: &super::site::Footer) -> String {
    let mut fields: Vec<String> = Vec::new();
    if let Some(message) = &footer.message {
        fields.push(format!("message = {}", escape_json_string(message)));
    }
    if let Some(copyright) = &footer.copyright {
        fields.push(format!("copyright = {}", escape_json_string(copyright)));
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
pub fn home_markdown(site: &SiteConfig, docs: &[DocSpec]) -> String {
    let doc_list = docs
        .iter()
        .map(|doc| format!("- [《{}》](@/{}/_index.md)", doc.title, doc.slug))
        .collect::<Vec<_>>()
        .join("\n");
    let home = if site.home.is_empty() {
        format!("# {}\n\n这里汇总以下文档：\n\n{{{{docs}}}}\n", site.title)
    } else {
        site.home.clone()
    };
    match home.find("{{docs}}") {
        Some(index) => {
            let mut out = String::with_capacity(home.len() + doc_list.len());
            out.push_str(&home[..index]);
            out.push_str(&doc_list);
            out.push_str(&home[index + "{{docs}}".len()..]);
            out
        }
        None => home,
    }
}

/// First-screen text of the home page, used for `critical_text` and for the
/// subset preloads.
pub fn home_critical_text(site: &SiteConfig, home: &str) -> String {
    first_screen_text(&site.title, home, &[], &[], &[], 600)
}

/// `content/_index.md` for the aggregate site root.
pub fn home_page(
    site: &SiteConfig,
    home: &str,
    font_preload: &[u32],
    critical_text: &str,
) -> String {
    let mut out = String::new();
    out.push_str("+++\n");
    out.push_str(&format!("title = {}\n", escape_json_string(&site.title)));
    out.push_str("sort_by = \"weight\"\n");
    out.push_str("template = \"index.html\"\n");
    if !font_preload.is_empty() || !critical_text.is_empty() {
        out.push_str("[extra]\n");
        if !font_preload.is_empty() {
            let list = font_preload
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("font_preload = [{list}]\n"));
        }
        if !critical_text.is_empty() {
            out.push_str(&format!(
                "critical_text = {}\n",
                escape_json_string(critical_text)
            ));
        }
    }
    out.push_str("+++\n");
    out.push_str(home.trim());
    out.push('\n');
    out
}

/// `toc.json` of the aggregate site: one group per book. The group title
/// links straight to the book index, so no placeholder item is emitted.
pub fn toc_index_json(docs: &[DocSpec]) -> String {
    let mut out = String::new();
    out.push_str("{\n  \"groups\": [\n");
    for (index, doc) in docs.iter().enumerate() {
        out.push_str("    {\n");
        out.push_str(&format!(
            "      \"title\": {},\n      \"link\": {}\n",
            escape_json_string(&format!("《{}》", doc.title)),
            escape_json_string(&format!("@/{}/_index.md", doc.slug))
        ));
        out.push_str("    }");
        if index + 1 < docs.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("  ]\n}\n");
    out
}

/// Serialize a scalar/array TOML value using TOML basic strings.
fn render_toml_value(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => escape_json_string(text),
        toml::Value::Integer(number) => number.to_string(),
        toml::Value::Float(number) => format_js_number(*number),
        toml::Value::Boolean(flag) => flag.to_string(),
        toml::Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(render_toml_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => String::new(),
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
) -> String {
    let feed_url = match &site.feed_url {
        Some(value) => value.clone(),
        None if base_url.is_empty() => String::new(),
        None => format!("{base_url}/feed.rss"),
    };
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
    let social_section = match &site.social_links {
        None => String::new(),
        Some(links) => {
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
    };
    let footer = site.footer.as_ref().map(footer_toml).unwrap_or_default();

    let mut out = String::new();
    out.push_str("# 由 gitbook2zola 生成，请勿手工修改。\n");
    out.push_str(&format!("base_url = {}\n", escape_json_string(base_url)));
    out.push_str(&format!("title = {}\n", escape_json_string(&site.title)));
    out.push_str(&format!(
        "description = {}\n",
        escape_json_string(&site.description)
    ));
    out.push_str(&format!(
        "default_language = {}\n",
        escape_json_string(&site.default_language)
    ));
    out.push_str("theme = \"zola-vitepress-theme\"\n");
    out.push_str("compile_sass = false\n");
    out.push_str("minify_html = false\n");
    out.push_str("build_search_index = false\n");
    out.push_str("generate_feeds = true\n");
    out.push_str("feed_filenames = [\"feed.xml\"]\n");
    out.push_str("feed_limit = 20\n");
    out.push_str("hard_link_static = false\n");
    out.push_str("skip_content_templating = [\"**/*.md\"]\n");
    out.push_str("\n[slugify]\npaths = \"safe\"\ntaxonomies = \"on\"\nanchors = \"on\"\n");
    out.push_str(
        "\n[markdown]\n\
         smart_punctuation = false\n\
         bottom_footnotes = true\n\
         lazy_async_image = false\n\
         github_alerts = true\n\
         insert_anchor_links = \"right\"\n\
         external_links_target_blank = true\n\
         external_links_no_referrer = true\n\
         external_links_external = false\n",
    );
    out.push_str(
        "\n[markdown.highlighting]\n\
         style = \"inline\"\n\
         light_theme = \"github-light\"\n\
         dark_theme = \"github-dark\"\n\
         error_on_missing_language = false\n\
         add_color_scheme = false\n\
         data_attr_position = \"pre\"\n",
    );
    out.push_str("\n[link_checker]\ninternal_level = \"error\"\n");
    out.push_str("\n[extra]\n");
    if let Some(value) = &site.site_title {
        out.push_str(&format!("site_title = {}\n", escape_json_string(value)));
    }
    if let Some(value) = site.show_site_title {
        out.push_str(&format!("show_site_title = {value}\n"));
    }
    if let Some(value) = &site.logo {
        out.push_str(&format!("logo = {}\n", escape_json_string(value)));
    }
    if let Some(value) = &site.logo_dark {
        out.push_str(&format!("logo_dark = {}\n", escape_json_string(value)));
    }
    if let Some(value) = &site.logo_alt {
        out.push_str(&format!("logo_alt = {}\n", escape_json_string(value)));
    }
    if let Some(value) = &site.logo_link {
        out.push_str(&format!("logo_link = {}\n", escape_json_string(value)));
    }
    if let Some(value) = site.logo_width {
        out.push_str(&format!("logo_width = {}\n", format_js_number(value)));
    }
    if let Some(value) = site.logo_height {
        out.push_str(&format!("logo_height = {}\n", format_js_number(value)));
    }
    if let Some(value) = &site.favicon {
        out.push_str(&format!("favicon = {}\n", escape_json_string(value)));
    }
    if let Some(value) = &site.favicon_version {
        out.push_str(&format!(
            "favicon_version = {}\n",
            escape_json_string(value)
        ));
    }
    if let Some(value) = &site.og_image {
        out.push_str(&format!("og_image = {}\n", escape_json_string(value)));
    }
    if let Some(value) = &site.og_locale {
        out.push_str(&format!("og_locale = {}\n", escape_json_string(value)));
    }
    if let Some(value) = &site.custom_css {
        out.push_str(&format!("custom_css = {}\n", escape_json_string(value)));
    }
    out.push_str(&format!("feed_url = {}\n", escape_json_string(&feed_url)));
    if let Some(value) = &site.outline_level {
        out.push_str(&format!("outline_level = {}\n", render_toml_value(value)));
    }
    if let Some(value) = site.pagefind {
        out.push_str(&format!("pagefind = {value}\n"));
    }
    if let Some(value) = site.math {
        out.push_str(&format!("math = {value}\n"));
    }
    if let Some(value) = site.lightbox {
        out.push_str(&format!("lightbox = {value}\n"));
    }
    if let Some(value) = site.copy_code {
        out.push_str(&format!("copy_code = {value}\n"));
    }
    if let Some(value) = site.integrity {
        out.push_str(&format!("integrity = {value}\n"));
    }
    if let Some(value) = &site.last_updated_date_style {
        out.push_str(&format!(
            "last_updated_date_style = {}\n",
            escape_json_string(value)
        ));
    }
    if let Some(value) = &site.last_updated_time_style {
        out.push_str(&format!(
            "last_updated_time_style = {}\n",
            escape_json_string(value)
        ));
    }
    if let Some(value) = &site.last_updated_locale {
        out.push_str(&format!(
            "last_updated_locale = {}\n",
            escape_json_string(value)
        ));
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
            "# 欢迎\n\n- [《甲》](@/a/_index.md)\n- [《乙》](@/b/_index.md)\n\n{{docs}}\n"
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
            "# 多文档\n\n这里汇总以下文档：\n\n- [《甲》](@/a/_index.md)\n"
        );
    }

    #[test]
    fn home_page_carries_font_preload_and_critical_text() {
        let site = SiteConfig {
            title: "站点".to_string(),
            ..SiteConfig::default()
        };
        let page = home_page(&site, "# 站点\n\n正文\n", &[5, 7], "站点\n正文");
        assert_eq!(
            page,
            "+++\ntitle = \"站点\"\nsort_by = \"weight\"\ntemplate = \"index.html\"\n[extra]\nfont_preload = [5, 7]\ncritical_text = \"站点\\n正文\"\n+++\n# 站点\n\n正文\n"
        );
    }

    #[test]
    fn home_page_without_fonts_has_no_extra_table() {
        let site = SiteConfig {
            title: "站点".to_string(),
            ..SiteConfig::default()
        };
        let page = home_page(&site, "正文\n", &[], "");
        assert_eq!(
            page,
            "+++\ntitle = \"站点\"\nsort_by = \"weight\"\ntemplate = \"index.html\"\n+++\n正文\n"
        );
    }

    #[test]
    fn toc_index_has_one_group_per_book() {
        let docs = vec![doc("a", "甲"), doc("b", "乙")];
        assert_eq!(
            toc_index_json(&docs),
            "{\n  \"groups\": [\n    {\n      \"title\": \"《甲》\",\n      \"link\": \"@/a/_index.md\"\n    },\n    {\n      \"title\": \"《乙》\",\n      \"link\": \"@/b/_index.md\"\n    }\n  ]\n}\n"
        );
    }

    #[test]
    fn zola_toml_starts_with_the_reference_header_and_omits_theme_defaults() {
        let docs = vec![doc("a", "甲")];
        let site = SiteConfig::default();
        let toml = zola_toml("https://example.com", &site, &docs, &[]);
        assert!(toml.starts_with("# 由 gitbook2zola 生成，请勿手工修改。\nbase_url = \"https://example.com\"\ntitle = \"多文档站点\"\n"));
        assert!(toml.contains("\n[link_checker]\ninternal_level = \"error\"\n"));
        assert!(toml.contains("feed_url = \"https://example.com/feed.rss\"\n"));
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
            social_links: Some(vec![crate::multidoc::site::SocialLink {
                icon: "rss".to_string(),
                link: "/feed.rss".to_string(),
                label: "RSS".to_string(),
            }]),
            ..SiteConfig::default()
        };
        let toml = zola_toml("https://example.com", &site, &docs, &[]);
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
    fn zola_toml_writes_empty_social_links_when_explicitly_cleared() {
        let docs = vec![doc("a", "甲")];
        let site = SiteConfig {
            social_links: Some(Vec::new()),
            ..SiteConfig::default()
        };
        let toml = zola_toml("", &site, &docs, &[]);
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
            }),
            ..SiteConfig::default()
        };
        let toml = zola_toml("", &site, &docs, &[]);
        let extra = toml.split("[extra]").nth(1).expect("extra");
        let analytics = extra.find("analytics_google = \"G-1\"").expect("analytics");
        let loader = extra
            .find("analytics_google_loader = \"G-2\"")
            .expect("loader");
        let nav = extra.find("nav = [").expect("nav");
        assert!(analytics < loader && loader < nav);
        assert!(extra.contains("  { text = \"文档\", items = ["));
        assert!(extra.ends_with("footer = { message = \"页脚\", copyright = \"© 2026\" }\n"));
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
        assert!(!zola_toml("https://example.com", &site, &docs, &[]).contains("not_found"));

        site.not_found = Some(NotFound {
            code: Some("404".to_string()),
            quote: Some("哎呀".to_string()),
            ..NotFound::default()
        });
        let toml = zola_toml("https://example.com", &site, &docs, &[]);
        assert!(toml.contains("not_found = { code = \"404\", quote = \"哎呀\" }\n"));
    }
}
