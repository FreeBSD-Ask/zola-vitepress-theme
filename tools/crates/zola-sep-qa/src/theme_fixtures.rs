//! Template fixtures: navigation, outline, sidebar, footer, home layout and
//! the security guards that live in the templates.
//!
//! Ported from `bin/test-theme.ts`; the assertion names and the expected
//! markup are unchanged so the coverage stays comparable.

use crate::{Harness, count, sidebar_nav};
use gitbook2zola_core::font_preload::{
    DEFAULT_PRELOAD, load_font_subsets, page_preload_subsets, rendered_markdown_text,
    subsets_for_text,
};
use serde_json::json;

/// Write a JSON file with the same layout `JSON.stringify(value, null, 2)`
/// produces, so the fixture bytes match the Bun version.
fn json_text(value: &serde_json::Value) -> String {
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    format!("{text}\n")
}

/// Run all template fixture scenarios against `harness`.
pub fn run(harness: &mut Harness) {
    font_subsets(harness);
    main_site(harness);
    single_logo(harness);
    v1_multi_book(harness);
    doc_title(harness);
    chapter_toc(harness);
    sidebar_render_scope(harness);
    multilingual(harness);
    seo_footer_nav_regressions(harness);
}

/// Font subset table checks; they need no site.
fn font_subsets(harness: &mut Harness) {
    let css_path = harness.root.join("static").join("css").join("fonts.css");
    let Ok(css) = std::fs::read_to_string(&css_path) else {
        harness.check(
            "font subsets: fonts.css readable",
            false,
            &css_path.to_string_lossy(),
        );
        return;
    };
    let subsets = load_font_subsets(&css);
    harness.check(
        "font subsets: @font-face table parsed",
        subsets.len() >= 259,
        &subsets.len().to_string(),
    );
    harness.check(
        "font subsets: fullwidth question mark maps to 256",
        subsets_for_text("？", &subsets).contains(&256),
        "",
    );
    harness.check(
        "font subsets: 伯 maps to 6",
        subsets_for_text("伯", &subsets).contains(&6),
        "",
    );
    harness.check(
        "font subsets: default preloads are not repeated per page",
        !page_preload_subsets(&subsets, "？", &DEFAULT_PRELOAD).contains(&256),
        "",
    );
    harness.check(
        "font subsets: fenced code is ignored",
        subsets_for_text(&rendered_markdown_text("```\n伯？\n```"), &subsets).is_empty(),
        "",
    );
}

/// Navigation groups, `outline = false`, collapsed sidebar, footer, home
/// layout, badge and the template-level security guards.
#[expect(
    clippy::too_many_lines,
    reason = "单个站点夹具从配置生成到逐项断言复核的完整线性流程，拆分会割裂上下文"
)]
fn main_site(harness: &mut Harness) {
    let site = "site";
    harness.write(
        site,
        "zola.toml",
        r#"base_url = "http://example.com/"
title = "Fixture"
compile_sass = false
theme = "zola-vitepress-theme"
generate_feeds = false

[extra]
site_title = "Fixture"
show_site_title = false
logo = "logo.svg"
logo_dark = "logo.svg"
sidebar_offset = "nav"
nav_title_fit = "content"
footer = { message = "Footer message", copyright = "Copyright 2026" }
feed_url = "javascript:alert('feed')"
analytics_google = "</script><script>alert('ga')</script>"
not_found = { code = "404 - 页面未找到", title = "页面未找到", quote = "哎呀", link_text = "返回首页", link = "java\tscript:alert('tab-bypass')", link_label = "go to home" }
nav = [
  { text = "Guide", activeMatch = "^/guide/", items = [
    { text = "A", link = "@/guide/a.md" },
    { text = "B", link = "@/guide/b.md" }
  ] },
  { text = "Home", link = "@/_index.md" }
]
pagefind = false
social_links = [{ icon = "rss", link = "/", label = "RSS" }, { icon = { svg = '<svg viewBox="0 0 1 1" onload = "alert(1)"><path d="M0 0"/></svg>' }, link = "/", label = "Bad" }]
"#,
    );
    harness.write(
        site,
        "static/logo.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"></svg>\n",
    );
    harness.write(
        site,
        "content/_index.md",
        r#"+++
title = "Fixture"
template = "index.html"
[extra]
layout = "home"
hero = { name = "Fixture", text = "Static docs", tagline = "hero tagline", image = "logo.svg", actions = [{ text = "Guide", link = "@/guide/a.md", theme = "brand" }] }
features = [
  { title = "Fast", details = "Static output", link = "@/guide/a.md" },
  { title = "Safe", details = "Escaped by default" }
]
+++
# Fixture
"#,
    );
    harness.write(
        site,
        "content/guide/_index.md",
        r#"+++
title = "Guide"
template = "section.html"
sort_by = "weight"
+++
# Guide
"#,
    );
    harness.write(
        site,
        "content/guide/a.md",
        r#"+++
title = "A"
template = "page.html"
weight = 1
[extra]
nav_key = "guide/a"
outline_level = false
+++
# A

## Hidden by outline=false
"#,
    );
    harness.write(
        site,
        "content/guide/b.md",
        r#"+++
title = "B"
template = "page.html"
weight = 2
[extra]
nav_key = "guide/b"
edit_link = "https://github.com/example/repo/edit/main/guide/b.md"
+++
# B

## Visible heading

{{<badge text="New" type="tip" />}}
"#,
    );
    harness.write(
        site,
        "content/other.md",
        r#"+++
title = "Other"
template = "page.html"
[extra]
edit_link = "javascript:alert(1)"
+++
# Other
"#,
    );
    harness.write(
        site,
        "toc.json",
        &json_text(&json!({
            "groups": [{
                "title": "Guide",
                "collapsed": true,
                "keys": ["guide/a", "guide/b"],
                "items": [
                    { "title": "A", "path": "@/guide/a.md", "key": "guide/a" },
                    { "title": "B", "path": "@/guide/b.md", "key": "guide/b" },
                    { "title": "Injected", "href": "javascript:alert(document.domain)" }
                ]
            }]
        })),
    );
    harness.link_theme(site);
    harness.build(site);

    let home = harness.page(site, "index.html");
    let a = harness.page(site, "guide/a/index.html");
    let b = harness.page(site, "guide/b/index.html");
    let other = harness.page(site, "other/index.html");

    harness.check(
        "home uses the home layout",
        home.contains("VPHome") && home.contains("VPHero") && home.contains("VPFeatures"),
        "",
    );
    harness.check(
        "home renders the site footer",
        home.contains("VPFooter") && home.contains("Footer message"),
        "",
    );
    harness.check("home has no sidebar", !home.contains("VPSidebar"), "");
    harness.check(
        "layout options are exported as html data attributes",
        home.contains("data-sidebar-offset=\"nav\"")
            && home.contains("data-nav-title-fit=\"content\""),
        "",
    );
    harness.check(
        "home hides the site title text",
        !home.contains("<span dir=\"auto\">Fixture</span>"),
        "",
    );
    harness.check(
        "home renders light + dark logo",
        home.contains("VPImage logo light") && home.contains("VPImage logo dark"),
        "",
    );
    harness.check(
        "nav group drops down",
        home.contains("VPNavBarMenuGroup") && home.contains("vp-nav-menu-0"),
        "",
    );
    harness.check(
        "nav group activeMatch marks the group",
        a.contains("VPNavBarMenuGroup active"),
        "",
    );
    harness.check(
        "nav group renders mobile accordion",
        a.contains("VPNavScreenMenuGroup"),
        "",
    );
    harness.check(
        "bar pins the appearance switch",
        home.contains("VPNavBarAppearance"),
        "",
    );
    harness.check(
        "bar social links include RSS",
        home.contains("VPNavBarSocialLinks") && home.contains("aria-label=\"RSS\""),
        "",
    );
    harness.check(
        "nav overflow flyout has no appearance/social groups",
        !home.contains("data-nav-overflow-appearance")
            && !home.contains("data-nav-overflow-social"),
        "",
    );
    harness.check(
        "outline=false hides the aside",
        !a.contains("VPDocAside"),
        "",
    );
    harness.check(
        "default outline still renders",
        b.contains("VPDocAside"),
        "",
    );
    harness.check(
        "collapsed group is closed on an unrelated page",
        other.contains("VPSidebarItem level-0 collapsible collapsed"),
        "",
    );
    harness.check(
        "active page expands the sidebar group",
        a.contains("VPSidebarItem level-0 collapsible has-active"),
        "",
    );
    harness.check(
        "doc pages with a sidebar render the site footer",
        a.contains("VPFooter"),
        "",
    );
    harness.check("badge component renders", b.contains("VPBadge tip"), "");
    harness.check(
        "SRI is emitted by default",
        home.contains("integrity=\"sha384-"),
        "",
    );
    harness.check(
        "unsafe feed_url is dropped",
        !home.contains("javascript:alert('feed')"),
        "",
    );
    harness.check(
        "inline svg event attributes with spaces before = are rejected",
        !home.contains("alert(1)") && !home.contains("onload"),
        "",
    );
    harness.check(
        "GA id is escaped in the meta tag and uses the external script",
        !home.contains("</script><script>alert('ga')")
            && home.contains("name=\"google-analytics-id\" content=\"&lt;/script&gt;")
            && !home.contains("gtag('config'(")
            && home.contains("js/analytics.js"),
        "",
    );
    // An HTML parser ends a script element at the first closing tag, even
    // inside a JS comment. The gtag() call must stay inside a script element.
    harness.check(
        "GA config stays inside a script element",
        !strip_scripts(&home).contains("gtag('config'"),
        "",
    );
    let scripts_template = std::fs::read_to_string(
        harness
            .root
            .join("templates")
            .join("partials")
            .join("scripts.html"),
    )
    .unwrap_or_default();
    harness.check(
        "inline script comments do not embed a closing tag",
        !crate::static_regex(r"(?m)^\s*//[^\n]*</script>").is_match(&scripts_template),
        "",
    );
    harness.check(
        "unsafe sidebar href is dropped",
        !a.contains("javascript:alert(document.domain)"),
        "",
    );
    harness.check(
        "doc edit_link renders an edit link",
        b.contains("href=\"https://github.com/example/repo/edit/main/guide/b.md\"")
            && b.contains("edit-link-button"),
        "",
    );
    harness.check(
        "unsafe edit_link is dropped",
        !other.contains("edit-link-button") && !other.contains("javascript:alert(1)"),
        "",
    );
    let not_found = harness.page(site, "404.html");
    harness.check(
        "404 tab-bypass link is dropped",
        not_found.contains("返回首页")
            && !not_found.contains("java\tscript:")
            && !not_found.contains("javascript:"),
        "",
    );

    // `sidebar_toc` becomes part of a `load_data` path. A value with `..` must
    // not read files above the site root.
    harness.write(
        site,
        "secret.json",
        &json_text(&json!({
            "groups": [{ "title": "TRAVERSAL-SECRET", "items": [{ "title": "LEAKED", "path": "@/guide/a.md", "key": "guide/a" }] }]
        })),
    );
    harness.write(
        site,
        "content/guide/c.md",
        r#"+++
title = "C"
template = "page.html"
weight = 3
[extra]
nav_key = "guide/c"
sidebar_toc = "../../secret"
+++
# C
"#,
    );
    harness.build(site);
    let c = harness.page(site, "guide/c/index.html");
    harness.check(
        "sidebar_toc cannot traverse outside the site root",
        !c.contains("TRAVERSAL-SECRET") && !c.contains("LEAKED"),
        "",
    );
}

/// Remove every `<script>…</script>` element, so what is left is the text the
/// browser would show outside a script.
fn strip_scripts(html: &str) -> String {
    crate::static_regex(r"(?s)<script.*?</script>")
        .replace_all(html, "")
        .into_owned()
}

/// A site with a single logo: the dark-mode rule must not hide it.
fn single_logo(harness: &mut Harness) {
    let site = "one-logo";
    harness.write(
        site,
        "zola.toml",
        r#"base_url = "http://example.com/"
title = "One Logo"
compile_sass = false
theme = "zola-vitepress-theme"
generate_feeds = false

[extra]
site_title = "One Logo"
logo = "logo.svg"
pagefind = false
feed_url = "https://example.com/feed\"><script>alert('feed-quote')</script>"
"#,
    );
    harness.write(
        site,
        "static/logo.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"></svg>\n",
    );
    harness.write(
        site,
        "content/_index.md",
        r#"+++
title = "One Logo"
template = "index.html"
+++
# One Logo
"#,
    );
    harness.link_theme(site);
    harness.build(site);
    let home = harness.page(site, "index.html");
    harness.check(
        "single logo is not hidden by dark mode",
        home.contains("class=\"VPImage logo\"")
            && !home.contains("VPImage logo light")
            && !home.contains("VPImage logo dark"),
        "",
    );
    harness.check(
        "feed_url quotes cannot break out of the link tag",
        !home.contains("<script>alert('feed-quote')</script>")
            && home.contains("&quot;&gt;&lt;script&gt;"),
        "",
    );
    harness.check(
        "layout options default to content/column",
        home.contains("data-sidebar-offset=\"content\"")
            && home.contains("data-nav-title-fit=\"column\""),
        "",
    );
}

/// TOC v1 multi-book data (`toc.doc.<slug>.<lang>.json`) with `.md` keys.
#[expect(
    clippy::too_many_lines,
    reason = "单个站点夹具从配置生成到逐项断言复核的完整线性流程，拆分会割裂上下文"
)]
fn v1_multi_book(harness: &mut Harness) {
    let site = "v1";
    harness.write(
        site,
        "zola.toml",
        r#"base_url = "http://example.com/"
title = "V1"
compile_sass = false
theme = "zola-vitepress-theme"
generate_feeds = false

[extra]
site_title = ""
pagefind = false
"#,
    );
    harness.write(
        site,
        "content/_index.md",
        r#"+++
title = "V1"
template = "index.html"
+++
# V1
"#,
    );
    harness.write(
        site,
        "content/book/_index.md",
        r#"+++
title = "Book"
template = "section.html"
sort_by = "weight"
weight = 1
[extra]
nav_key = "book/_index.md"
+++
# Book
"#,
    );
    harness.write(
        site,
        "content/book/page.md",
        r#"+++
title = "Book Page"
template = "page.html"
weight = 1
[extra]
nav_key = "book/page.md"
+++
# Book Page
"#,
    );
    harness.write(
        site,
        "content/book/legacy.md",
        r#"+++
title = "Book Legacy"
template = "page.html"
weight = 2
[extra]
nav_key = "book/legacy.md"
+++
# Book Legacy
"#,
    );
    harness.write(
        site,
        "content/other/_index.md",
        r#"+++
title = "Other"
template = "section.html"
sort_by = "weight"
weight = 2
[extra]
nav_key = "other/_index.md"
+++
# Other
"#,
    );
    harness.write(
        site,
        "content/other/page.md",
        r#"+++
title = "Other Page"
template = "page.html"
weight = 1
[extra]
nav_key = "other/page.md"
+++
# Other Page
"#,
    );
    harness.write(
        site,
        "toc.doc.book.en.json",
        &json_text(&json!({
            "version": 1,
            "book": "book",
            "groups": [{
                "title": "Book Sidebar",
                "keys": ["book/_index.md", "book/page.md", "book/legacy.md"],
                "items": [
                    { "title": "Book Page", "path": "@/book/page.md", "key": "book/page.md", "keys": ["book/page.md"] },
                    { "title": "Book Legacy", "path": "@/book/legacy.md", "key": "book/legacy", "keys": ["book/legacy"] }
                ]
            }]
        })),
    );
    harness.write(
        site,
        "toc.doc.other.en.json",
        &json_text(&json!({
            "version": 1,
            "book": "other",
            "groups": [{
                "title": "Other Sidebar",
                "keys": ["other/page.md"],
                "items": [
                    { "title": "Other Page", "path": "@/other/page.md", "key": "other/page.md", "keys": ["other/page.md"] }
                ]
            }]
        })),
    );
    harness.write(
        site,
        "toc.json",
        &json_text(&json!({
            "groups": [
                {
                    "title": "Global",
                    "keys": ["_index.md"],
                    "items": [{ "title": "Global Home", "path": "@/_index.md", "key": "_index.md", "keys": ["_index.md"] }]
                },
                {
                    "title": "Linked Book",
                    "link": "@/other/_index.md"
                }
            ]
        })),
    );
    harness.link_theme(site);
    harness.build(site);

    let root = harness.page(site, "index.html");
    let book = harness.page(site, "book/page/index.html");
    let legacy = harness.page(site, "book/legacy/index.html");
    let other = harness.page(site, "other/page/index.html");
    harness.check(
        "v1 multi-book picks the book sidebar over toc.json",
        book.contains("Book Sidebar") && !book.contains("Global Home"),
        "",
    );
    harness.check(
        "v1 multi-book only renders the current book",
        book.contains("Book Page") && !book.contains("Other Page"),
        "",
    );
    harness.check(
        "v1 .md key marks the active sidebar item",
        book.contains("VPSidebarItem level-1 collapsible is-link is-active")
            && book.contains("aria-current=\"page\""),
        "",
    );
    harness.check(
        "v1 .md key expands the active group",
        book.contains("VPSidebarItem level-0 collapsible has-active"),
        "",
    );
    harness.check(
        "bare toc key still matches a .md nav_key",
        legacy.contains("aria-current=\"page\"") && legacy.contains("Book Legacy"),
        "",
    );
    harness.check(
        "other book shows only its own sidebar",
        other.contains("Other Page") && !other.contains("Book Page"),
        "",
    );
    harness.check(
        "root falls back to toc.json",
        root.contains("Global Home"),
        "",
    );
    harness.check(
        "link-only group renders the title as a link without item rows",
        root.contains("VPSidebarGroupLink")
            && root.contains("href=\"http://example.com/other/\"")
            && !root.contains("开始阅读"),
        "",
    );
    harness.check(
        "empty site_title falls back to config.title",
        root.contains("<span dir=\"auto\">V1</span>"),
        "",
    );
}

/// Sidebar title de-duplication and outline numbering.
#[expect(
    clippy::too_many_lines,
    reason = "单个站点夹具从配置生成到逐项断言复核的完整线性流程，拆分会割裂上下文"
)]
fn doc_title(harness: &mut Harness) {
    let site = "doc-title";
    harness.write(
        site,
        "zola.toml",
        r#"base_url = "http://example.com/"
title = "Doc Title"
compile_sass = false
theme = "zola-vitepress-theme"
generate_feeds = false

[extra]
site_title = ""
pagefind = false
"#,
    );
    harness.write(
        site,
        "content/_index.md",
        r#"+++
title = "Doc Title"
template = "index.html"
+++
# Doc Title
"#,
    );
    let section = |title: &str, nav_key: &str, weight: u32| {
        format!(
            "+++\ntitle = \"{title}\"\ntemplate = \"section.html\"\nsort_by = \"weight\"\nweight = {weight}\n[extra]\nnav_key = \"{nav_key}\"\n+++\n# {title}\n"
        )
    };
    let page = |title: &str, nav_key: &str, weight: u32, body: &str| {
        format!(
            "+++\ntitle = \"{title}\"\ntemplate = \"page.html\"\nweight = {weight}\n[extra]\nnav_key = \"{nav_key}\"\n+++\n# {title}\n{body}"
        )
    };

    harness.write(
        site,
        "content/book/_index.md",
        &section("Example Book", "book/_index", 1),
    );
    harness.write(
        site,
        "content/book/intro.md",
        &page("Intro Page", "book/intro", 1, ""),
    );
    harness.write(
        site,
        "content/book/same-name.md",
        &page("Same Name Page", "book/same-name", 2, ""),
    );
    harness.write(
        site,
        "content/book/child.md",
        &page("Child Page", "book/child", 3, ""),
    );
    harness.write(
        site,
        "toc.doc.book.json",
        &json_text(&json!({
            "title": "Example Book",
            "home": "/book",
            "groups": [{
                "title": "Table of contents",
                "root": true,
                "collapsed": true,
                "keys": ["book/_index", "book/child", "book/same-name", "book/intro"],
                "items": [
                    {
                        "title": "Example Book",
                        "path": "@/book/_index.md",
                        "key": "book/_index.md",
                        "collapsed": true,
                        "children": [{ "title": "Child Page", "path": "@/book/child.md", "key": "book/child" }]
                    },
                    { "title": "Example Book", "path": "@/book/same-name.md", "key": "book/same-name" },
                    { "title": "Intro Page", "path": "@/book/intro.md", "key": "book/intro" }
                ]
            }]
        })),
    );

    harness.write(
        site,
        "content/other/_index.md",
        &section("Other Book", "other/_index", 2),
    );
    harness.write(
        site,
        "content/other/page.md",
        &page(
            "Other Page",
            "other/page",
            1,
            "\n## 3.1 乔治·贝克莱与 BSD 文化传统\n\n### 7.2.1 I/O 重定向\n\n## 第 7 章 UNIX 历史\n\n## 2024\n\n## 4.4BSD 文档\n\n## 无编号标题\n",
        ),
    );
    harness.write(
        site,
        "content/other/toc-page.md",
        &page("目录", "other/toc-page", 2, ""),
    );
    harness.write(
        site,
        "toc.doc.other.json",
        &json_text(&json!({
            "groups": [{
                "title": "目录",
                "root": true,
                "keys": ["other/_index", "other/page", "other/toc-page"],
                "items": [
                    { "title": "Other Book", "path": "@/other/_index.md", "key": "other/README" },
                    { "title": "目录", "path": "@/other/toc-page.md", "key": "other/toc-page" },
                    { "title": "Other Page", "path": "@/other/page.md", "key": "other/page" }
                ]
            }]
        })),
    );

    harness.write(
        site,
        "content/gamma/_index.md",
        &section("Gamma Guide", "gamma/_index", 3),
    );
    harness.write(
        site,
        "content/gamma/more.md",
        &page("More", "gamma/more", 2, ""),
    );
    harness.write(
        site,
        "content/gamma/nested.md",
        &page("Nested Page", "gamma/nested", 3, ""),
    );
    harness.write(
        site,
        "toc.doc.gamma.json",
        &json_text(&json!({
            "title": "Gamma Guide",
            "home": "/gamma",
            "groups": [{
                "title": "Table of contents",
                "root": true,
                "keys": ["gamma/more", "gamma/nested"],
                "items": [
                    { "title": "Cover Page", "path": "@/gamma/_index.md", "key": "gamma/README" },
                    { "title": "Gamma Guide", "path": "@/gamma/more.md", "key": "gamma/more" },
                    {
                        "title": "Nested Page",
                        "path": "@/gamma/nested.md",
                        "key": "gamma/nested",
                        "children": [{ "title": "Back to Home", "path": "@/gamma/_index.md", "key": "gamma/README" }]
                    }
                ]
            }]
        })),
    );

    harness.write(
        site,
        "content/delta/_index.md",
        &section("Delta Notes", "delta/_index", 4),
    );
    harness.write(
        site,
        "content/delta/intro.md",
        &page("Intro", "delta/intro", 1, ""),
    );
    harness.write(
        site,
        "content/delta/more.md",
        &page("More", "delta/more", 2, ""),
    );
    harness.write(
        site,
        "toc.doc.delta.json",
        &json_text(&json!({
            "title": "Delta Notes",
            "home": "@/delta/_index.md",
            "groups": [{
                "title": "Table of contents",
                "root": true,
                "keys": ["delta/intro", "delta/more"],
                "items": [
                    { "title": "Delta Notes", "path": "@/delta/intro.md", "key": "delta/intro" },
                    { "title": "Delta Notes", "path": "@/delta/more.md", "key": "delta/more" }
                ]
            }]
        })),
    );
    harness.link_theme(site);
    harness.build(site);

    let book_nav = sidebar_nav(&harness.page(site, "book/intro/index.html"));
    harness.check_with(
        "书名行不渲染时首页条目也照常出现在侧栏",
        count(&book_nav, "href=\"http://example.com/book/\"") == 1
            && !book_nav.contains("VPSidebarDocTitle"),
        "",
        "侧栏没有书名行，更不能把首页条目本身删掉",
    );
    harness.check(
        "首页条目带 children 时子项正常渲染",
        book_nav.contains("href=\"http://example.com/book/child/\"")
            && book_nav.contains("VPSidebarItem level-2 collapsible is-link"),
        "",
    );
    harness.check(
        "同名条目分别保留各自链接",
        count(&book_nav, "<bdi>Example Book</bdi>") == 2
            && book_nav.contains("href=\"http://example.com/book/same-name/\"")
            && count(&book_nav, "href=\"http://example.com/book/\"") == 1,
        "",
    );
    let book_home_nav = sidebar_nav(&harness.page(site, "book/index.html"));
    harness.check(
        "书首页在侧栏里对首页条目输出 aria-current 与 is-active",
        book_home_nav.contains(
            "<a class=\"VPLink link\" href=\"http://example.com/book/\" aria-current=\"page\">",
        ) && book_home_nav.contains("VPSidebarItem level-1 collapsible is-link is-active"),
        "",
    );
    let gamma_nav = sidebar_nav(&harness.page(site, "gamma/nested/index.html"));
    harness.check(
        "链接到本书首页的不同条目全部按 SUMMARY 保留渲染",
        gamma_nav.contains("<bdi>Cover Page</bdi>")
            && gamma_nav.contains("<bdi>Back to Home</bdi>")
            && count(&gamma_nav, "href=\"http://example.com/gamma/\"") == 2,
        "",
    );
    harness.check(
        "与书名同名、但不是首项的条目保留",
        gamma_nav.contains("href=\"http://example.com/gamma/more/\"")
            && count(&gamma_nav, "<bdi>Gamma Guide</bdi>") == 1,
        "",
    );
    let delta_nav = sidebar_nav(&harness.page(site, "delta/intro/index.html"));
    harness.check_with(
        "同名条目中当前页对应的首项高亮而不是被隐藏",
        delta_nav.contains(
            "<a class=\"VPLink link\" href=\"http://example.com/delta/intro/\" aria-current=\"page\">",
        ) && delta_nav.contains("href=\"http://example.com/delta/more/\"")
            && count(&delta_nav, "<bdi>Delta Notes</bdi>") == 2,
        "",
        "两个同名条目都应渲染，当前页条目带 aria-current",
    );
    let other = harness.page(site, "other/page/index.html");
    let other_nav = sidebar_nav(&other);
    harness.check(
        "没有 toc.title 时不隐藏任何条目",
        !other.contains("VPSidebarDocTitle")
            && other_nav.contains("<p class=\"text\"><bdi>Other Book</bdi></p>"),
        "",
    );
    harness.check(
        "root 字段标记根组，与标题文案无关",
        other_nav.contains("VPSidebarItem level-0 collapsible is-root")
            && other_nav.contains("<p class=\"text\"><bdi>目录</bdi></p>"),
        "",
    );
    harness.check(
        "标题为“目录”的普通条目不受影响",
        other_nav.contains("<p class=\"text\"><bdi>目录</bdi></p>")
            && other_nav.contains("href=\"http://example.com/other/toc-page/\""),
        "",
    );

    // The outline is rendered once; the aside and the mobile dropdown share it.
    let aside_at = other.find("<div class=\"VPDocAside\">").unwrap_or(0);
    let local_at = other.find("id=\"vp-local-outline\"").unwrap_or(0);
    let aside_outline = other.get(aside_at..).unwrap_or_default();
    let local_outline = if local_at < aside_at {
        other.get(local_at..aside_at).unwrap_or_default()
    } else {
        ""
    };
    let numbered = [
        "title=\"7.2.1 I/O 重定向\"><bdi>I/O 重定向</bdi></a>",
        "title=\"3.1 乔治·贝克莱与 BSD 文化传统\"><bdi>乔治·贝克莱与 BSD 文化传统</bdi></a>",
    ];
    harness.check(
        "目录去编号：可见文本去掉节号，title 保留完整标题",
        numbered
            .iter()
            .all(|needle| count(aside_outline, needle) == 1),
        "",
    );
    harness.check(
        "移动端下拉的目录同样去编号",
        numbered
            .iter()
            .all(|needle| count(local_outline, needle) == 1),
        "",
    );
    harness.check(
        "目录去编号不误伤其他标题",
        ["第 7 章 UNIX 历史", "2024", "4.4BSD 文档", "无编号标题"]
            .iter()
            .all(|title| {
                let needle = format!("title=\"{title}\"><bdi>{title}</bdi></a>");
                count(aside_outline, &needle) == 1 && count(local_outline, &needle) == 1
            }),
        "",
    );
}

/// Chapter-level sidebar data for very large books.
#[expect(
    clippy::too_many_lines,
    reason = "单个站点夹具从配置生成到逐项断言复核的完整线性流程，拆分会割裂上下文"
)]
fn chapter_toc(harness: &mut Harness) {
    let site = "chapter-toc";
    harness.write(
        site,
        "zola.toml",
        r#"base_url = "http://example.com/"
title = "Chapter TOC"
compile_sass = false
theme = "zola-vitepress-theme"
generate_feeds = false

[extra]
site_title = ""
pagefind = false
"#,
    );
    harness.write(
        site,
        "content/_index.md",
        r#"+++
title = "Chapter TOC"
template = "index.html"
+++
# Chapter TOC
"#,
    );
    let section = |title: &str, nav_key: &str, weight: u32| {
        format!(
            "+++\ntitle = \"{title}\"\ntemplate = \"section.html\"\nsort_by = \"weight\"\nweight = {weight}\n[extra]\nnav_key = \"{nav_key}\"\n+++\n# {title}\n"
        )
    };
    harness.write(
        site,
        "content/v1/_index.md",
        &section("Volume One", "v1", 1),
    );
    harness.write(
        site,
        "content/v1/c1/_index.md",
        &section("Chapter One", "v1/c1", 1),
    );
    harness.write(
        site,
        "content/v1/c1/p1.md",
        "+++\ntitle = \"Page One\"\ntemplate = \"page.html\"\nweight = 1\n[extra]\nnav_key = \"v1/c1/p1.md\"\nsidebar_toc = \"v1.c1.s1\"\n+++\n# Page One\n",
    );
    harness.write(
        site,
        "content/v1/c2/_index.md",
        &section("Chapter Two", "v1/c2", 2),
    );
    harness.write(
        site,
        "content/v1/c2/p2.md",
        "+++\ntitle = \"Page Two\"\ntemplate = \"page.html\"\nweight = 1\n[extra]\nnav_key = \"v1/c2/p2.md\"\n+++\n# Page Two\n",
    );
    harness.write(
        site,
        "toc.doc.v1.json",
        &json_text(&json!({
            "groups": [{
                "title": "Book Level",
                "keys": ["v1"],
                "items": [{ "title": "Volume One", "path": "@/v1/_index.md", "key": "v1", "keys": ["v1"] }]
            }]
        })),
    );
    harness.write(
        site,
        "toc.doc.v1.c1.json",
        &json_text(&json!({
            "groups": [{
                "title": "Chapter One Sidebar",
                "keys": ["v1/c1", "v1/c1/p1"],
                "items": [{ "title": "Page One", "path": "@/v1/c1/p1.md", "key": "v1/c1/p1", "keys": ["v1/c1/p1"] }]
            }]
        })),
    );
    harness.write(
        site,
        "toc.doc.v1.c1.s1.json",
        &json_text(&json!({
            "groups": [{
                "title": "Section One Sidebar",
                "keys": ["v1/c1/p1"],
                "items": [{ "title": "Page One", "path": "@/v1/c1/p1.md", "key": "v1/c1/p1", "keys": ["v1/c1/p1"] }]
            }]
        })),
    );
    harness.write(
        site,
        "toc.doc.v1.c2.json",
        &json_text(&json!({
            "groups": [{
                "title": "Chapter Two Sidebar",
                "keys": ["v1/c2", "v1/c2/p2"],
                "items": [{ "title": "Page Two", "path": "@/v1/c2/p2.md", "key": "v1/c2/p2" }]
            }]
        })),
    );
    // A CJK directory name must keep working: the traversal guard only
    // rejects path separators, not non-ASCII chapter keys.
    harness.write(
        site,
        "content/v1/中2/_index.md",
        &section("中二", "v1/中2", 3),
    );
    harness.write(
        site,
        "toc.doc.v1.中2.json",
        &json_text(&json!({
            "groups": [{
                "title": "CJK Chapter Sidebar",
                "keys": ["v1/中2"],
                "items": [{ "title": "中二", "path": "@/v1/中2/_index.md", "key": "v1/中2" }]
            }]
        })),
    );
    harness.link_theme(site);
    harness.build(site);

    let page = harness.page(site, "v1/c1/p1/index.html");
    let sibling = harness.page(site, "v1/c2/p2/index.html");
    let volume = harness.page(site, "v1/index.html");
    let chapter = harness.page(site, "v1/c1/index.html");
    harness.check(
        "chapter toc wins for pages inside the chapter",
        sibling.contains("Chapter Two Sidebar") && !sibling.contains("Book Level"),
        "",
    );
    harness.check(
        "chapter toc wins for the chapter index",
        chapter.contains("Chapter One Sidebar") && !chapter.contains("Book Level"),
        "",
    );
    harness.check(
        "volume index keeps the book-level toc",
        volume.contains("Book Level") && !volume.contains("Chapter One Sidebar"),
        "",
    );
    harness.check(
        "chapter toc marks the active page",
        sibling.contains("aria-current=\"page\""),
        "",
    );
    harness.check(
        "sidebar_toc overrides the chapter toc for one page",
        page.contains("Section One Sidebar") && !page.contains("Chapter One Sidebar"),
        "",
    );
    harness.check(
        "sibling page keeps its own chapter toc",
        sibling.contains("Chapter Two Sidebar"),
        "",
    );
    harness.check(
        "CJK chapter directory still gets its chapter toc",
        harness
            .page(site, "v1/中2/index.html")
            .contains("CJK Chapter Sidebar"),
        "",
    );
}

/// `sidebar_render = "active-chapter"` prunes inactive branches from the
/// static sidebar; the default `full` keeps the complete tree.
#[expect(
    clippy::too_many_lines,
    reason = "单个站点夹具从配置生成到逐项断言复核的完整线性流程，拆分会割裂上下文"
)]
fn sidebar_render_scope(harness: &mut Harness) {
    let active = "sidebar-render-active";
    let full = "sidebar-render-full";
    let write_site = |harness: &mut Harness, site: &str, sidebar_render: Option<&str>| {
        let render_line =
            sidebar_render.map_or_default(|value| format!("sidebar_render = \"{value}\"\n"));
        harness.write(
            site,
            "zola.toml",
            &format!(
                "base_url = \"http://example.com/\"\ntitle = \"Sidebar Render\"\ncompile_sass = false\ntheme = \"zola-vitepress-theme\"\ngenerate_feeds = false\n\n[extra]\nsite_title = \"\"\npagefind = false\n{render_line}"
            ),
        );
        harness.write(
            site,
            "content/_index.md",
            "+++\ntitle = \"Sidebar Render\"\ntemplate = \"index.html\"\n+++\n# Sidebar Render\n",
        );
        let page = |title: &str, nav_key: &str| {
            format!(
                "+++\ntitle = \"{title}\"\ntemplate = \"page.html\"\nweight = 1\n[extra]\nnav_key = \"{nav_key}\"\n+++\n# {title}\n"
            )
        };
        harness.write(
            site,
            "content/guide/alpha.md",
            &page("Alpha", "guide/alpha"),
        );
        harness.write(site, "content/guide/beta.md", &page("Beta", "guide/beta"));
        harness.write(
            site,
            "content/guide/child.md",
            &page("Alpha Child", "guide/alpha/child"),
        );
        harness.write(site, "content/other.md", &page("Other", "other"));
        harness.write(
            site,
            "toc.json",
            &json_text(&json!({
                "groups": [
                    {
                        "title": "Guide Group",
                        "keys": ["guide/alpha", "guide/beta"],
                        "items": [
                            {
                                "title": "Alpha Entry",
                                "path": "@/guide/alpha.md",
                                "key": "guide/alpha",
                                "keys": ["guide/alpha", "guide/alpha/child"],
                                "children": [
                                    { "title": "Alpha Child Entry", "path": "@/guide/child.md", "key": "guide/alpha/child" }
                                ]
                            },
                            {
                                "title": "Beta Entry",
                                "path": "@/guide/beta.md",
                                "key": "guide/beta",
                                "keys": ["guide/beta"],
                                "children": [
                                    { "title": "Beta Child Entry", "path": "@/guide/child.md", "key": "guide/beta/child" }
                                ]
                            }
                        ]
                    },
                    {
                        "title": "Other Group",
                        "keys": ["other"],
                        "items": [
                            { "title": "Other Entry", "path": "@/other.md", "key": "other" }
                        ]
                    }
                ]
            })),
        );
        harness.link_theme(site);
        harness.build(site);
    };

    write_site(harness, active, Some("active-chapter"));
    write_site(harness, full, None);

    let active_sidebar = sidebar_nav(&harness.page(active, "guide/alpha/index.html"));
    let full_sidebar = sidebar_nav(&harness.page(full, "guide/alpha/index.html"));

    harness.check(
        "active-chapter keeps the active chapter expanded",
        active_sidebar.contains("Alpha Entry") && active_sidebar.contains("Alpha Child Entry"),
        "",
    );
    harness.check(
        "active-chapter prunes inactive sibling children but keeps the entry link",
        active_sidebar.contains("Beta Entry") && !active_sidebar.contains("Beta Child Entry"),
        "",
    );
    harness.check(
        "active-chapter prunes inactive groups",
        active_sidebar.contains("Other Group") && !active_sidebar.contains("Other Entry"),
        "",
    );
    harness.check(
        "full keeps the complete sidebar tree",
        full_sidebar.contains("Alpha Child Entry")
            && full_sidebar.contains("Beta Child Entry")
            && full_sidebar.contains("Other Entry"),
        "",
    );
}

/// Multilingual sidebar with missing translations.
fn multilingual(harness: &mut Harness) {
    let site = "ml";
    harness.write(
        site,
        "zola.toml",
        r#"base_url = "http://example.com/"
default_language = "en"
compile_sass = false
theme = "zola-vitepress-theme"
generate_feeds = false

[languages.en]
title = "ML En"

[languages.fr]
title = "ML Fr"

[extra]
pagefind = false
"#,
    );
    harness.write(
        site,
        "content/_index.md",
        "+++\ntitle = \"Home\"\ntemplate = \"index.html\"\n+++\n# Home\n",
    );
    harness.write(
        site,
        "content/_index.fr.md",
        "+++\ntitle = \"Accueil\"\ntemplate = \"index.html\"\n+++\n# Accueil\n",
    );
    harness.write(
        site,
        "content/guide/_index.md",
        "+++\ntitle = \"Guide\"\ntemplate = \"section.html\"\nsort_by = \"weight\"\n+++\n# Guide\n",
    );
    harness.write(
        site,
        "content/guide/_index.fr.md",
        "+++\ntitle = \"Guide FR\"\ntemplate = \"section.html\"\nsort_by = \"weight\"\n+++\n# Guide FR\n",
    );
    harness.write(
        site,
        "content/guide/page.md",
        "+++\ntitle = \"Guide Page\"\ntemplate = \"page.html\"\nweight = 1\n[extra]\nnav_key = \"guide/page.md\"\n+++\n# Guide Page\n",
    );
    harness.write(
        site,
        "toc.fr.json",
        &json_text(&json!({
            "groups": [{
                "title": "FR",
                "keys": ["guide/page.md", "guide/ghost.md"],
                "items": [
                    { "title": "Page traduite", "path": "@/guide/page.md", "key": "guide/page.md", "keys": ["guide/page.md"] },
                    { "title": "Fantome", "path": "@/guide/ghost.md", "key": "guide/ghost.md", "keys": ["guide/ghost.md"] }
                ]
            }]
        })),
    );
    harness.link_theme(site);
    harness.build(site);

    let french = harness.page(site, "fr/index.html");
    let english = harness.page(site, "index.html");
    let guide = harness.page(site, "guide/page/index.html");
    harness.check(
        "missing translation falls back to the default language",
        french.contains("Page traduite")
            && french.contains("href=\"http://example.com/guide/page/\""),
        "",
    );
    harness.check(
        "entry missing in every language is hidden",
        !french.contains("Fantome") && !french.contains("guide/ghost"),
        "",
    );
    harness.check(
        "default-language pages still build",
        english.contains("Home") && guide.contains("Guide Page"),
        "",
    );
    harness.check(
        "auto sidebar marks the active page",
        guide.contains("aria-current=\"page\""),
        "",
    );
    harness.check(
        "auto sidebar group labels are paragraphs, not document headings",
        !sidebar_nav(&guide).contains("<h") && sidebar_nav(&guide).contains("<p class=\"text\">"),
        "",
    );
}

/// SEO/hreflang, native `date`/`updated`, safe pager links, local nav URLs and
/// the `image` component against Zola 0.23's serialization rules.
#[expect(
    clippy::too_many_lines,
    reason = "单个站点夹具从配置生成到逐项断言复核的完整线性流程，拆分会割裂上下文"
)]
fn seo_footer_nav_regressions(harness: &mut Harness) {
    let site = "seo-reg";
    harness.write(
        site,
        "zola.toml",
        r#"base_url = "http://localhost:8080/sub/"
default_language = "en"
compile_sass = false
theme = "zola-vitepress-theme"
generate_feeds = false

[languages.en]
title = "EN Site"

[languages.fr]
title = "FR Site"

[extra]
pagefind = false
logo = "logo.svg"
logo_link = "/"
og_image = "missing-og-card.png"
nav = [
  { text = "Local trailing", link = "/guide/" },
  { text = "Repeated base", link = "/sub/repeat/" }
]
"#,
    );
    harness.write(
        site,
        "content/_index.md",
        "+++\ntitle = \"Home\"\ntemplate = \"index.html\"\n+++\n# Home\n",
    );
    harness.write(
        site,
        "content/_index.fr.md",
        "+++\ntitle = \"Accueil\"\ntemplate = \"index.html\"\n+++\n# Accueil\n",
    );
    harness.write(
        site,
        "content/guide/_index.md",
        "+++\ntitle = \"Guide\"\ntemplate = \"section.html\"\nsort_by = \"weight\"\n[extra]\nupdated = \"2026-12-18T08:00:00+08:00\"\n+++\n# Guide\n",
    );
    harness.write(
        site,
        "content/guide/_index.fr.md",
        "+++\ntitle = \"Guide FR\"\ntemplate = \"section.html\"\nsort_by = \"weight\"\n+++\n# Guide FR\n",
    );
    harness.write(
        site,
        "content/pair.md",
        "+++\ndate = 2026-01-02T03:04:05+08:00\ntitle = \"Pair EN\"\ntemplate = \"page.html\"\nupdated = 2026-12-20T10:20:30+08:00\n+++\n# Pair EN\n",
    );
    harness.write(
        site,
        "content/pair.fr.md",
        "+++\ntitle = \"Pair FR\"\ntemplate = \"page.html\"\n+++\n# Pair FR\n",
    );
    harness.write(
        site,
        "content/p1.md",
        "+++\ntitle = \"P1\"\ntemplate = \"page.html\"\n+++\n# P1\n",
    );
    harness.write(
        site,
        "content/p2.md",
        "+++\ntitle = \"P2\"\ntemplate = \"page.html\"\n[extra]\nprev = { title = \"Ghost\", path = \"@/ghost-does-not-exist.md\" }\nnext = { title = \"P1\", path = \"@/p1.md\" }\n+++\n# P2\n",
    );
    harness.write(
        site,
        "content/p2.fr.md",
        "+++\ntitle = \"P2 FR\"\ntemplate = \"page.html\"\n[extra]\nprev = { title = \"P1\", path = \"@/p1.md\" }\n+++\n# P2 FR\n",
    );
    harness.write(
        site,
        "content/sub/repeat/_index.md",
        "+++\ntitle = \"Repeat\"\ntemplate = \"section.html\"\nsort_by = \"weight\"\n+++\n# Repeat\n",
    );
    harness.write(
        site,
        "content/img-test.md",
        "+++\ntitle = \"Img\"\ntemplate = \"page.html\"\n+++\n{{<image src=\"http-commands.png\" alt=\"http asset\" />}}\n{{<image src=\"https://cdn.example.com/ok.png\" alt=\"external\" />}}\n",
    );
    harness.write(
        site,
        "content/ld-xss.md",
        "+++\ntitle = \"</script><script>alert(1)</script>\"\ntemplate = \"page.html\"\n+++\n# X\n",
    );
    harness.link_theme(site);
    harness.build(site);

    let en = harness.page(site, "pair/index.html");
    let fr = harness.page(site, "fr/pair/index.html");
    harness.check(
        "SEO hreflang emits self, translations and a single x-default on default page",
        en.contains("hreflang=\"en\" href=\"http://localhost:8080/sub/pair/\"")
            && en.contains("hreflang=\"fr\" href=\"http://localhost:8080/sub/fr/pair/\"")
            && count(&en, "hreflang=\"x-default\"") == 1
            && en.contains("hreflang=\"x-default\" href=\"http://localhost:8080/sub/pair/\""),
        "",
    );
    harness.check(
        "SEO hreflang emits self and x-default to default language on non-default page",
        fr.contains("hreflang=\"fr\" href=\"http://localhost:8080/sub/fr/pair/\"")
            && fr.contains("hreflang=\"en\" href=\"http://localhost:8080/sub/pair/\"")
            && count(&fr, "hreflang=\"x-default\"") == 1
            && fr.contains("hreflang=\"x-default\" href=\"http://localhost:8080/sub/pair/\""),
        "",
    );
    harness.check(
        "native page.date and page.updated drive OpenGraph, footer time and Pagefind date",
        en.contains("content=\"2026-01-02T03:04:05")
            && en.contains("property=\"article:modified_time\" content=\"2026-12-20T10:20:30")
            && en.contains("datetime=\"2026-12-20T10:20:30")
            && en.contains("data-pagefind-meta=\"date:"),
        "",
    );
    harness.check(
        "page without translations emits no hreflang alternate cluster",
        !harness
            .page(site, "p1/index.html")
            .contains("rel=\"alternate\" hreflang="),
        "",
    );
    harness.check(
        "section pages build with native updated and missing translations on pager targets",
        harness
            .page(site, "guide/index.html")
            .contains("datetime=\"2026-12-18T08:00:00")
            && harness
                .page(site, "fr/guide/index.html")
                .contains("Guide FR"),
        "",
    );

    let p2 = harness.page(site, "p2/index.html");
    let p2_fr = harness.page(site, "fr/p2/index.html");
    harness.check(
        "missing prev target is hidden instead of failing or emitting empty href",
        !p2.contains("pager-link prev") && p2.contains("pager-link next"),
        "",
    );
    harness.check(
        "prev/next page missing in current language falls back to default language",
        p2_fr.contains("pager-link prev")
            && p2_fr.contains("href=\"http://localhost:8080/sub/p1/\""),
        "",
    );

    let home_en = harness.page(site, "index.html");
    let home_fr = harness.page(site, "fr/index.html");
    let repeat = harness.page(site, "sub/repeat/index.html");
    harness.check(
        "local root-relative nav link keeps trailing slash and language prefix",
        home_en.contains("href=\"http://localhost:8080/sub/guide/\"")
            && home_fr.contains("href=\"http://localhost:8080/sub/fr/guide/\""),
        "",
    );
    harness.check(
        "nav.active strips only the leading base_url prefix under nested repeated paths",
        repeat.contains("href=\"http://localhost:8080/sub/sub/repeat/\" aria-current=\"page\""),
        &repeat
            .lines()
            .filter(|line| line.contains("sub/repeat"))
            .take(3)
            .collect::<Vec<_>>()
            .join(" | "),
    );

    let og_image_meta = en
        .split("<meta")
        .find(|part| part.contains("property=\"og:image\""))
        .map_or_default(|part| part.split('>').next().unwrap_or("").to_string());
    harness.check(
        "missing local og_image builds without cachebust failure and omits query",
        og_image_meta.contains("content=\"http://localhost:8080/sub/missing-og-card.png\""),
        &og_image_meta,
    );

    let img = harness.page(site, "img-test/index.html");
    harness.check(
        "image component treats http-prefixed relative filename as local and keeps https external",
        img.contains("src=\"http://localhost:8080/sub/http-commands.png\"")
            && img.contains("src=\"https://cdn.example.com/ok.png\""),
        "",
    );
    harness.check(
        "dead check-mac-os inline script is not emitted",
        !home_en.contains("id=\"check-mac-os\""),
        "",
    );
    harness.check(
        "theme-color meta is emitted and defaults to light background",
        home_en.contains("<meta name=\"theme-color\" content=\"#ffffff\" data-theme-color>")
            && en.contains("<meta name=\"theme-color\" content=\"#ffffff\" data-theme-color>"),
        "",
    );
    let guide = harness.page(site, "guide/index.html");
    harness.check(
        "JSON-LD uses WebSite on home, Article on pages and WebPage on sections",
        home_en.contains("\"@type\":\"WebSite\"")
            && en.contains("\"@type\":\"Article\"")
            && en.contains("\"headline\":\"Pair EN\"")
            && en.contains("\"datePublished\":\"2026-01-02T03:04:05")
            && en.contains("\"dateModified\":\"2026-12-20T10:20:30")
            && guide.contains("\"@type\":\"WebPage\"")
            && guide.contains("\"name\":\"Guide\""),
        "",
    );
    harness.check(
        "breadcrumb JSON-LD lists visible ancestors and the current page",
        en.contains("\"@type\":\"BreadcrumbList\"")
            && en.contains("\"position\":1")
            && en.contains("\"name\":\"Pair EN\",\"item\":\"http://localhost:8080/sub/pair/\""),
        "",
    );
    // 发布者 logo 曾经只在 page 分支计算，section 页的 JSON-LD 渲染成 "logo":null。
    // page 与 section 断言 URL 正确；首页的 WebSite 实体不带 publisher，只断言不出现 null。
    let logo_url = "\"logo\":\"http://localhost:8080/sub/logo.svg\"";
    let logo_context = format!(
        "page={} section={}",
        en.contains(logo_url),
        guide.contains(logo_url)
    );
    harness.check(
        "JSON-LD publisher logo resolves to the logo URL on pages and sections, never null",
        en.contains(logo_url)
            && guide.contains(logo_url)
            && !home_en.contains("\"logo\":null")
            && !en.contains("\"logo\":null")
            && !guide.contains("\"logo\":null"),
        &logo_context,
    );
    let ld_xss = harness.page(site, "ld-xss/index.html");
    harness.check(
        "JSON-LD escapes < so a page title cannot close the script element",
        ld_xss.contains("\\u003c/script>") && !ld_xss.contains("<script>alert(1)"),
        "",
    );
}
