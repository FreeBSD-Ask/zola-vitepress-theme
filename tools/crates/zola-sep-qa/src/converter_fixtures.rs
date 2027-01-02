//! Converter fixtures: the `GitBook` importer and the multi-book builder.
//!
//! Ported from `bin/test-theme.ts`. The importer itself is the Rust
//! `gitbook2zola` CLI, so these fixtures now exercise the implementation that
//! ships, not a script that is about to be removed.

use std::fmt::Write as _;

use crate::Harness;
use serde_json::json;

/// Locate a built binary of this workspace (`tools/target/<profile>/<name>`).
///
/// `GITBOOK2ZOLA` overrides the search: CI's coverage job builds the converter
/// into the normal target directory while the QA binary runs under
/// cargo-llvm-cov's separate target directory.
fn binary(root: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    let override_var = match name {
        "gitbook2zola" => Some("GITBOOK2ZOLA"),
        "zola-sep-audit" => Some("ZOLA_SEP_AUDIT"),
        _ => None,
    };
    if let Some(var) = override_var
        && let Some(explicit) = std::env::var_os(var)
    {
        let path = std::path::PathBuf::from(explicit);
        if path.exists() {
            return Some(path);
        }
    }
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    let target_dir = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || root.join("tools").join("target"),
        std::path::PathBuf::from,
    );
    let mut dirs = vec![target_dir];
    let default_target = root.join("tools").join("target");
    if !dirs.contains(&default_target) {
        dirs.push(default_target);
    }
    for target in dirs {
        for profile in ["release", "debug"] {
            let candidate = target.join(profile).join(&exe);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

fn json_text(value: &serde_json::Value) -> String {
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    format!("{text}\n")
}

/// Run the importer on a single book.
#[expect(
    clippy::expect_used,
    reason = "验收夹具：未构建转换器二进制属于环境配置错误，应立即中止"
)]
fn convert_book(harness: &Harness, source: &str, output: &str, extra: &[&str]) -> crate::Outcome {
    let cli = binary(&harness.root, "gitbook2zola")
        .expect("gitbook2zola binary not found; run `cargo build --release -p gitbook2zola` first");
    let mut args: Vec<String> = vec![
        "build".to_string(),
        "--source".to_string(),
        source.to_string(),
        "--output".to_string(),
        output.to_string(),
        "--base-url".to_string(),
        "https://example.com".to_string(),
        "--no-git".to_string(),
        "--no-critical-fonts".to_string(),
    ];
    args.extend(extra.iter().map(ToString::to_string));
    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    harness.run(cli.to_string_lossy().as_ref(), &borrowed, &harness.root)
}

/// Run the multi-book builder.
#[expect(
    clippy::expect_used,
    reason = "验收夹具：未构建转换器二进制属于环境配置错误，应立即中止"
)]
fn convert_multi(harness: &Harness, sources: &str, output: &str, extra: &[&str]) -> crate::Outcome {
    let cli = binary(&harness.root, "gitbook2zola")
        .expect("gitbook2zola binary not found; run `cargo build --release -p gitbook2zola` first");
    let mut args: Vec<String> = vec![
        "build".to_string(),
        "--sources".to_string(),
        sources.to_string(),
        "--output".to_string(),
        output.to_string(),
        "--base-url".to_string(),
        "https://example.com".to_string(),
        "--no-critical-fonts".to_string(),
    ];
    args.extend(extra.iter().map(ToString::to_string));
    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    harness.run(cli.to_string_lossy().as_ref(), &borrowed, &harness.root)
}

/// Run the converter and audit fixture scenarios against `harness`.
pub fn run(harness: &mut Harness) {
    multi_book(harness);
    section_nav(harness);
    converter_guards(harness);
    nested_summary(harness);
    path_guards(harness);
    audit_guards(harness);
    auto_language(harness);
}

/// `--lang auto` picks a language from the title, while an explicit
/// `--lang` or a preset `default_language` wins.
fn auto_language(harness: &mut Harness) {
    let site = "auto-lang";
    harness.write(
        site,
        "src/SUMMARY.md",
        "# 中文手册\n\n* [首页](README.md)\n",
    );
    harness.write(site, "src/README.md", "# 中文手册\n\n正文\n");
    let source = harness.work.join(site).join("src");
    let out = harness.work.join(site).join("out");
    let result = convert_book(
        harness,
        &source.to_string_lossy(),
        &out.to_string_lossy(),
        &["--lang", "auto"],
    );
    let config = std::fs::read_to_string(out.join("zola.toml")).unwrap_or_default();
    harness.check_with(
        "converter auto-detects Chinese from the title",
        result.code == 0 && config.contains("default_language = \"zh-CN\"\n"),
        result.stderr.trim(),
        &config,
    );

    let preset_site = "auto-lang-preset";
    harness.write(
        preset_site,
        "src/SUMMARY.md",
        "# English title\n\n* [Home](README.md)\n",
    );
    harness.write(preset_site, "src/README.md", "# English title\n\nBody\n");
    harness.write(
        preset_site,
        "preset.json",
        &json_text(&json!({ "title": "English title", "default_language": "de" })),
    );
    let source = harness.work.join(preset_site).join("src");
    let out = harness.work.join(preset_site).join("out");
    let preset = harness.work.join(preset_site).join("preset.json");
    let result = convert_book(
        harness,
        &source.to_string_lossy(),
        &out.to_string_lossy(),
        &["--lang", "auto", "--preset", &preset.to_string_lossy()],
    );
    let config = std::fs::read_to_string(out.join("zola.toml")).unwrap_or_default();
    harness.check_with(
        "preset default_language wins over auto",
        result.code == 0 && config.contains("default_language = \"de\"\n"),
        result.stderr.trim(),
        &config,
    );
}

/// Multi-book merge keeps `nav_key` in sync with the toc keys.
fn multi_book(harness: &mut Harness) {
    let site = "multi";
    harness.write(
        site,
        "sources/alpha/SUMMARY.md",
        "# Alpha\n\n* [One](one.md)\n* [Two](two.md)\n",
    );
    harness.write(site, "sources/alpha/one.md", "# One\n");
    harness.write(site, "sources/alpha/two.md", "# Two\n");
    harness.write(
        site,
        "sources/beta/SUMMARY.md",
        "# Beta\n\n* [Three](three.md)\n",
    );
    harness.write(site, "sources/beta/three.md", "# Three\n");
    // A book-root favicon stays book scoped; it is never promoted to the
    // merged site root (site brand files come from --site-assets).
    harness.write(site, "sources/alpha/favicon.ico", "ICO\n");
    harness.write(
        site,
        "docs.json",
        &json_text(&json!([
            { "slug": "alpha", "dir": "alpha", "title": "Alpha", "repo": "x/alpha" },
            { "slug": "beta", "dir": "beta", "title": "Beta", "repo": "x/beta" }
        ])),
    );
    let out = harness.work.join(site).join("out");
    let sources = harness.work.join(site).join("sources");
    let docs = harness.work.join(site).join("docs.json");
    let theme = harness.root.to_string_lossy().to_string();
    let result = convert_multi(
        harness,
        &sources.to_string_lossy(),
        &out.to_string_lossy(),
        &["--theme-path", &theme, "--config", &docs.to_string_lossy()],
    );
    harness.check(
        "multi-doc merge succeeds",
        result.code == 0,
        result.stderr.trim(),
    );

    let alpha_page = harness.read(site, "out/content/alpha/one.md");
    let alpha_toc = harness.read(site, "out/toc.doc.alpha.json");
    harness.check_with(
        "multi-doc prefixes nav_key like toc keys",
        alpha_page.contains("nav_key = \"alpha/one.md\"")
            && alpha_toc.contains("\"key\": \"alpha/one.md\"")
            && alpha_toc.contains("\"path\": \"@/alpha/one.md\""),
        "",
        "expected nav_key and toc key to share the slug prefix",
    );
    harness.check_with(
        "multi-doc writes a per-book edit link",
        alpha_page.contains("edit_link = \"https://github.com/x/alpha/edit/main/one.md\""),
        "",
        "each book must link to its own repository, not the first book's",
    );
    harness.check(
        "multi-doc sidebar data carries the document title and home",
        alpha_toc.contains("\"title\": \"Alpha\"")
            && alpha_toc.contains("\"home\": \"@/alpha/_index.md\""),
        "",
    );
    let build = harness.run(
        harness.zola.to_string_lossy().as_ref(),
        &["build", "--force"],
        &out,
    );
    harness.check(
        "multi-doc site builds",
        build.code == 0,
        build.stderr.trim(),
    );
    let alpha_html = harness.read(site, "out/public/alpha/one/index.html");
    harness.check_with(
        "multi-doc active highlight matches prefixed nav_key",
        crate::count_attr(&alpha_html, "aria-current", "page") == 1,
        "",
        "expected exactly one active sidebar item",
    );
    harness.check(
        "multi-doc renders the per-book edit link",
        crate::count_attr(
            &alpha_html,
            "href",
            "https://github.com/x/alpha/edit/main/one.md",
        ) == 1,
        "",
    );
    harness.check(
        "multi-doc omits the sidebar document title row",
        !alpha_html.contains("VPSidebarDocTitle"),
        "",
    );
}

/// Second navigation row from `group` and the site footer passthrough.
#[expect(
    clippy::too_many_lines,
    reason = "单个站点夹具从配置生成到断言复核的完整线性流程，拆分会割裂上下文"
)]
fn section_nav(harness: &mut Harness) {
    let site = "sections";
    for (slug, title, page) in [
        ("alpha", "Alpha", "one"),
        ("beta", "Beta", "two"),
        ("gamma", "Gamma", "three"),
    ] {
        harness.write(
            site,
            &format!("sources/{slug}/SUMMARY.md"),
            &format!("# {title}\n\n* [{title}](README.md)\n"),
        );
        harness.write(
            site,
            &format!("sources/{slug}/README.md"),
            &format!("# {title}\u{200b}\n\nBody.\n"),
        );
        harness.write(site, &format!("sources/{slug}/favicon.ico"), "ICO\n");
        let _ = page;
    }
    harness.write(
        site,
        "docs.json",
        &json_text(&json!([
            { "slug": "alpha", "dir": "alpha", "title": "Alpha", "group": "Docs", "repo": "x/alpha" },
            { "slug": "beta", "dir": "beta", "title": "Beta", "group": "Docs", "repo": "x/beta" },
            { "slug": "gamma", "dir": "gamma", "title": "Gamma", "group": "Solo", "repo": "x/gamma" }
        ])),
    );
    harness.write(
        site,
        "site.toml",
        "title = \"Sections\"\nnav_docs_title = \"Documents\"\n[[nav_extra]]\ntext = \"Community\"\nlink = \"https://example.com/community\"\n[footer]\nmessage = \"Docs\"\ncopyright = \"© Example\"\n",
    );
    let out = harness.work.join(site).join("out");
    let sources = harness.work.join(site).join("sources");
    let docs = harness.work.join(site).join("docs.json");
    let site_config = harness.work.join(site).join("site.toml");
    let theme = harness.root.to_string_lossy().to_string();
    let result = convert_multi(
        harness,
        &sources.to_string_lossy(),
        &out.to_string_lossy(),
        &[
            "--theme-path",
            &theme,
            "--config",
            &docs.to_string_lossy(),
            "--site-config",
            &site_config.to_string_lossy(),
        ],
    );
    harness.check(
        "section-nav build succeeds",
        result.code == 0,
        result.stderr.trim(),
    );

    let toml_text = harness.read(site, "out/zola.toml");
    let parsed: toml::Value =
        toml::from_str(&toml_text).unwrap_or(toml::Value::Table(toml::map::Map::default()));
    let extra = parsed
        .get("extra")
        .cloned()
        .unwrap_or(toml::Value::Table(toml::map::Map::default()));
    let section_nav = extra
        .get("section_nav")
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let nav = extra
        .get("nav")
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default();

    // A navigation entry carries `text`, a section group carries `title`.
    let title_of = |value: &toml::Value| {
        value
            .get("text")
            .or_else(|| value.get("title"))
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    harness.check_with(
        "section-nav groups follow first appearance",
        section_nav.len() == 2
            && section_nav
                .first()
                .is_some_and(|group| title_of(group) == "Docs")
            && section_nav
                .get(1)
                .is_some_and(|group| title_of(group) == "Solo"),
        "",
        "expected Docs then Solo",
    );
    let items = section_nav
        .first()
        .and_then(|group| group.get("items"))
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let active = section_nav
        .first()
        .and_then(|group| group.get("activeMatch"))
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .to_string();
    harness.check_with(
        "section-nav marks active paths for every book",
        active == "^/(alpha|beta)/"
            && items.len() == 2
            && items.iter().all(|item| {
                item.get("activeMatch")
                    .and_then(toml::Value::as_str)
                    .is_some_and(|value| value == "^/alpha/" || value == "^/beta/")
            }),
        "",
        "expected one activeMatch per book",
    );
    harness.check_with(
        "single-book section is a direct link",
        section_nav
            .get(1)
            .and_then(|group| group.get("link"))
            .and_then(toml::Value::as_str)
            == Some("@/gamma/_index.md")
            && section_nav
                .first()
                .and_then(|group| group.get("link"))
                .is_none(),
        "",
        "expected a link only on the single-book group",
    );
    harness.check_with(
        "section-nav replaces the document dropdown",
        !nav.iter().any(|item| title_of(item) == "Documents")
            && nav.iter().any(|item| title_of(item) == "Community"),
        "",
        "expected nav_extra only",
    );
    let footer = extra
        .get("footer")
        .cloned()
        .unwrap_or(toml::Value::Table(toml::map::Map::default()));
    harness.check_with(
        "footer table is passed through to extra",
        footer.get("message").and_then(toml::Value::as_str) == Some("Docs")
            && footer.get("copyright").and_then(toml::Value::as_str) == Some("© Example"),
        "",
        "expected footer message and copyright",
    );
    let build = harness.run(
        harness.zola.to_string_lossy().as_ref(),
        &["build", "--force"],
        &out,
    );
    harness.check(
        "section-nav site builds",
        build.code == 0,
        build.stderr.trim(),
    );
    let html = harness.read(site, "out/public/alpha/index.html");
    harness.check_with(
        "section-nav renders the category row",
        crate::count_attr(&html, "class", "has-section-nav") == 1
            && html.contains("VPNavBarSections")
            && html.contains("section-toggle")
            && html.contains("section-link"),
        "",
        "expected the class, row, dropdown and direct link",
    );
    harness.check_with(
        "section-nav marks the current category and book",
        crate::static_regex(
            r#"class=(?:"button section-toggle active"|button\s+section-toggle\s+active)"#,
        )
        .is_match(&html)
            && crate::count_attr(&html, "href", "https://example.com/beta/") == 1,
        "",
        "expected the Docs category and the Beta item highlighted",
    );
    harness.check(
        "site footer renders on a document page",
        html.contains("VPFooter") && html.contains("© Example"),
        "",
    );
}

/// The importer on a normal book: link guards, badges, assets and fonts.
#[expect(
    clippy::too_many_lines,
    reason = "单个站点夹具从配置生成到断言复核的完整线性流程，拆分会割裂上下文"
)]
fn converter_guards(harness: &mut Harness) {
    let site = "conv";
    harness.write(
        site,
        "src/SUMMARY.md",
        "# Test\n\n* [Home](README.md)\n* [中文](zh.md)\n* [Bad](javascript:alert(1))\n\n## Chapter 1\n\n* [One](ch1/one.md)\n",
    );
    harness.write(
        site,
        "src/README.md",
        "# Test\u{200b}\n\n[bad](javascript:alert(1))\n\n[good](https://example.com)\n",
    );
    harness.write(
        site,
        "src/zh.md",
        "# 中文标题？\n\n伯克利与全角标点：测试。\n",
    );
    harness.write(
        site,
        "src/ch1/one.md",
        "# One\n\n* outer\n    * nested：[Two](two.md)\n\n[![badge](https://example.com/b.svg)](two.md)\n\n[gone](missing.md)\n",
    );
    harness.write(site, "src/ch1/two.md", "# Two\n\nBody.\n");
    harness.write(
        site,
        "src/logo.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\"/>\n",
    );
    harness.write(site, "src/favicon.ico", "ICO\n");

    let source = harness.work.join(site).join("src");
    let out = harness.work.join(site).join("out");
    let theme = harness.root.to_string_lossy().to_string();
    let result = convert_book(
        harness,
        &source.to_string_lossy(),
        &out.to_string_lossy(),
        &["--theme-path", &theme],
    );
    harness.check(
        "converter succeeds on a normal book",
        result.code == 0,
        result.stderr.trim(),
    );

    harness.check(
        "converter writes a bun-free build script",
        harness.exists(site, "out/build.sh")
            && !harness.exists(site, "out/build.ts")
            && !harness.exists(site, "out/package.json")
            && harness
                .read(site, "out/build.sh")
                .contains("pagefind --site public"),
        "expected build.sh without build.ts/package.json",
    );
    let index = harness.read(site, "out/content/_index.md");
    harness.check(
        "converter drops javascript: links",
        !index.contains("javascript:") && index.contains("](#"),
        "",
    );
    harness.check(
        "converter strips zero-width spaces from headings",
        !index.contains('\u{200b}'),
        "",
    );
    harness.check(
        "converter keeps safe external links",
        index.contains("https://example.com"),
        "",
    );
    harness.check(
        "converter marks non-rendered sections as no_page",
        harness.exists(site, "out/content/ch1/_index.md")
            && harness
                .read(site, "out/content/ch1/_index.md")
                .contains("no_page = true"),
        "expected no_page in the generated section",
    );
    let one = harness.read(site, "out/content/ch1/one.md");
    harness.check_with(
        "converter rewrites the target of an image-wrapped badge link",
        one.contains("](@/ch1/two.md)") && !one.contains("](two.md)"),
        &one.lines()
            .filter(|line| line.contains("badge"))
            .collect::<Vec<_>>()
            .join(" | "),
        "",
    );
    harness.check_with(
        "converter demotes unresolved in-book .md links to text",
        one.contains("gone") && !one.contains("missing.md"),
        &one.lines()
            .filter(|line| line.contains("gone"))
            .collect::<Vec<_>>()
            .join(" | "),
        "",
    );
    harness.check_with(
        "converter rewrites links in four-space nested list items",
        one.contains("@/ch1/two.md") && !one.contains("(two.md)"),
        &one.lines()
            .filter(|line| line.contains("Two"))
            .collect::<Vec<_>>()
            .join(" | "),
        "",
    );
    let build = harness.run(
        harness.zola.to_string_lossy().as_ref(),
        &["build", "--force"],
        &out,
    );
    harness.check(
        "converter output builds",
        build.code == 0,
        build.stderr.trim(),
    );
    let chapter_html = harness.read(site, "out/public/ch1/one/index.html");
    harness.check_with(
        "breadcrumb renders a non-rendered chapter as text",
        crate::count_attr(&chapter_html, "class", "breadcrumb-static") == 1
            && crate::count_attr(&chapter_html, "href", "https://example.com/ch1/") == 0,
        "",
        "expected a static chapter crumb instead of a 404 link",
    );
    let chinese = harness.read(site, "out/content/zh.md");
    harness.check(
        "converter omits the unused critical_text field",
        !chinese.contains("critical_text"),
        "critical_text is dead data and must not be written",
    );
    harness.check(
        "converter writes per-page font preloads",
        chinese.contains("font_preload = [6, 27]"),
        &chinese
            .lines()
            .filter(|line| line.contains("font_preload"))
            .collect::<Vec<_>>()
            .join(" | "),
    );
    harness.check(
        "converter copies root-level brand assets",
        harness.exists(site, "out/static/logo.svg")
            && harness.exists(site, "out/static/favicon.ico"),
        "expected logo.svg and favicon.ico under static/",
    );
}

/// Deeply nested SUMMARYs must be capped instead of overflowing the stack.
fn nested_summary(harness: &mut Harness) {
    let site = "deep";
    let mut summary = String::from("# Deep\n");
    for index in 0usize..70 {
        let _ = writeln!(
            summary,
            "{}* [N{index}](n{index}.md)",
            "  ".repeat(index.saturating_add(1))
        );
        harness.write(site, &format!("src/n{index}.md"), &format!("# N{index}\n"));
    }
    harness.write(site, "src/SUMMARY.md", &summary);
    let source = harness.work.join(site).join("src");
    let out = harness.work.join(site).join("out");
    let result = convert_book(
        harness,
        &source.to_string_lossy(),
        &out.to_string_lossy(),
        &[],
    );
    let toc_text = harness.read(site, "out/toc.json");
    // A deeply nested SUMMARY produces a toc document deeper than
    // serde_json's default recursion limit allows.
    let depth = {
        use serde::Deserialize;
        let mut deserializer = serde_json::Deserializer::from_str(&toc_text);
        deserializer.disable_recursion_limit();
        serde_json::Value::deserialize(&mut deserializer).map_or(0, |toc| toc_depth(&toc))
    };
    harness.check_with(
        "converter caps SUMMARY nesting instead of overflowing",
        result.code == 0 && depth > 0 && depth <= 64 && result.stderr.contains("嵌套超过"),
        &format!("depth={depth} code={}", result.code),
        "",
    );
}

/// Depth of the deepest item in a toc document.
fn toc_depth(toc: &serde_json::Value) -> usize {
    fn items_depth(items: &[serde_json::Value], depth: usize) -> usize {
        items
            .iter()
            .map(|item| {
                let children = item
                    .get("children")
                    .and_then(serde_json::Value::as_array)
                    .map_or(0, |children| items_depth(children, depth.saturating_add(1)));
                depth.max(children)
            })
            .max()
            .unwrap_or(0)
    }
    toc.get("groups")
        .and_then(serde_json::Value::as_array)
        .map_or(0, |groups| {
            groups
                .iter()
                .map(|group| {
                    group
                        .get("items")
                        .and_then(serde_json::Value::as_array)
                        .map_or(0, |items| items_depth(items, 1))
                })
                .max()
                .unwrap_or(0)
        })
}

/// The importer must refuse to write into its own source or into a theme.
fn path_guards(harness: &mut Harness) {
    let site = "guard";
    harness.write(site, "src/SUMMARY.md", "# T\n\n* [Home](README.md)\n");
    harness.write(site, "src/README.md", "# T\n");
    harness.write(site, "keep.txt", "keep\n");
    let source = harness.work.join(site).join("src");
    let result = convert_book(
        harness,
        &source.to_string_lossy(),
        &source.to_string_lossy(),
        &["--force"],
    );
    harness.check(
        "converter refuses to delete its source",
        result.code != 0 && harness.exists(site, "keep.txt"),
        "",
    );

    let theme_site = "theme-guard";
    let fake_theme = harness.work.join(theme_site).join("theme");
    harness.write(theme_site, "theme/theme.toml", "name = \"fake\"\n");
    harness.write(theme_site, "theme/bin/marker.sh", "marker\n");
    harness.write(theme_site, "src/SUMMARY.md", "# T\n\n* [Home](README.md)\n");
    harness.write(theme_site, "src/README.md", "# T\n");
    let source = harness.work.join(theme_site).join("src");
    let result = convert_book(
        harness,
        &source.to_string_lossy(),
        &fake_theme.join("bin").to_string_lossy(),
        &["--theme-path", &fake_theme.to_string_lossy(), "--force"],
    );
    harness.check_with(
        "converter refuses to clear a theme source directory",
        result.code != 0 && fake_theme.join("bin").join("marker.sh").exists(),
        result.stderr.trim(),
        "",
    );

    let multi_site = "multi-guard";
    let fake_theme = harness.work.join(multi_site).join("theme");
    harness.write(multi_site, "theme/sass/marker.scss", "marker\n");
    harness.write(
        multi_site,
        "sources/book/SUMMARY.md",
        "# T\n\n* [Home](README.md)\n",
    );
    harness.write(multi_site, "sources/book/README.md", "# T\n");
    harness.write(
        multi_site,
        "docs.json",
        &json_text(&json!([{ "slug": "book", "dir": "book", "title": "T", "repo": "owner/repo" }])),
    );
    let sources = harness.work.join(multi_site).join("sources");
    let docs = harness.work.join(multi_site).join("docs.json");
    let result = convert_multi(
        harness,
        &sources.to_string_lossy(),
        &fake_theme.join("sass").to_string_lossy(),
        &[
            "--theme-path",
            &fake_theme.to_string_lossy(),
            "--config",
            &docs.to_string_lossy(),
        ],
    );
    harness.check_with(
        "multi-doc builder refuses to clear a theme source directory",
        result.code != 0 && fake_theme.join("sass").join("marker.scss").exists(),
        result.stderr.trim(),
        "",
    );

    let langs = "langs";
    harness.write(langs, "src/LANGS.md", "* [Evil](../evil/)\n");
    harness.write(langs, "src/en/SUMMARY.md", "# En\n\n* [Home](README.md)\n");
    harness.write(langs, "src/en/README.md", "# En\n");
    let source = harness.work.join(langs).join("src");
    let out = harness.work.join(langs).join("out");
    let result = convert_book(
        harness,
        &source.to_string_lossy(),
        &out.to_string_lossy(),
        &[],
    );
    harness.check(
        "converter rejects ../ language directories",
        result.code != 0 && !out.join("evil").exists(),
        "",
    );
}

/// The output audit must not read files outside the site directory and must
/// report malformed URLs instead of crashing.
#[expect(clippy::print_stdout, reason = "CLI 验收输出")]
fn audit_guards(harness: &mut Harness) {
    let Some(audit) = binary(&harness.root, "zola-sep-audit") else {
        assert!(
            std::env::var("CI").as_deref() != Ok("true"),
            "zola-sep-audit binary not built; audit fixture assertions must not be skipped in CI"
        );
        println!("skip audit fixtures (zola-sep-audit binary not built)");
        return;
    };
    let site = "audit-bad";
    harness.write(site, "zola.toml", "base_url = \"http://example.com/\"\n");
    harness.write(
        site,
        "host.html",
        "<!doctype html><html><body>host</body></html>\n",
    );
    harness.write(
        site,
        "public/index.html",
        "<!doctype html><html><body><a href=\"../host.html\">leak</a><img src=\"http://[bad\" alt=\"bad\"></body></html>\n",
    );
    let public = harness.work.join(site).join("public");
    let config = harness.work.join(site).join("zola.toml");
    let result = harness.run(
        audit.to_string_lossy().as_ref(),
        &[
            &public.to_string_lossy(),
            &format!("--config={}", config.to_string_lossy()),
        ],
        &harness.root,
    );
    harness.check(
        "output audit rejects links that escape the site directory",
        result.code == 1 && result.stderr.contains("链接目标不存在：../host.html"),
        result.stderr.trim(),
    );
    harness.check(
        "output audit reports malformed external URLs instead of crashing",
        result.code == 1 && result.stderr.contains("无法解析的地址"),
        result.stderr.trim(),
    );
}
