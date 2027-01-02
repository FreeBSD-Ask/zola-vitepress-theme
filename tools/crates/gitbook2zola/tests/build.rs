//! End-to-end `gitbook2zola build` integration tests.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    use tempfile::{TempDir, tempdir};
    use zola_toc::{TocDocument, TocItem};

    struct Fixture {
        book: TempDir,
        site: TempDir,
    }

    impl Fixture {
        fn new(files: &[(&str, &str)]) -> Self {
            let book = tempdir().expect("tempdir");
            for (relative, content) in files {
                let path = book.path().join(relative);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).expect("create parent");
                }
                fs::write(path, content).expect("write fixture");
            }
            Self {
                book,
                site: tempdir().expect("tempdir"),
            }
        }

        fn book(&self) -> &Path {
            self.book.path()
        }

        fn site(&self) -> &Path {
            self.site.path()
        }
    }

    fn bin() -> Command {
        Command::new(env!("CARGO_BIN_EXE_gitbook2zola"))
    }

    fn run_build(source: &Path, output: &Path, extra: &[&str]) -> Output {
        let mut command = build_command(source, output);
        command.arg("--title").arg("Fixture");
        for arg in extra {
            command.arg(*arg);
        }
        command.output().expect("run gitbook2zola build")
    }

    fn run_build_without_title(source: &Path, output: &Path, extra: &[&str]) -> Output {
        let mut command = build_command(source, output);
        for arg in extra {
            command.arg(*arg);
        }
        command.output().expect("run gitbook2zola build")
    }

    fn build_command(source: &Path, output: &Path) -> Command {
        let mut command = bin();
        command
            .arg("build")
            .arg("--source")
            .arg(source)
            .arg("--summary")
            .arg("SUMMARY.md")
            .arg("--output")
            .arg(output)
            .arg("--base-url")
            .arg("https://example.com");
        command
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).expect("read generated file")
    }

    fn sample_book() -> Fixture {
        Fixture::new(&[
            (
                "SUMMARY.md",
                "# Sample Book\n\n\
             * [Home](README.md)\n\
             * [Changelog](CHANGELOG.md)\n\n\
             ## Guide\n\n\
             * [Guide home](guide/index.md)\n\
             * [A](guide/a.md)\n\
             * [B](guide/b.md)\n\n\
             ## Deep\n\n\
             * [C](guide/deep/c.md)\n",
            ),
            ("README.md", "# Sample Home\n\nWelcome.\n"),
            ("CHANGELOG.md", "# Changelog\n\nNotes.\n"),
            ("guide/index.md", "# Guide home\n\nStart here.\n"),
            ("guide/a.md", "# A\n\nPage A.\n"),
            (
                "guide/b.md",
                "+++\ntitle = \"Old title\"\n+++\n\n# B\n\nPage B.\n",
            ),
            ("guide/deep/c.md", "# C\n\nPage C.\n"),
        ])
    }

    /// Fixture covering the P2b2a surface: relative `.md` links, README links,
    /// `.gitbook/assets`, `public/`, fences and inline code, duplicate/CJK
    /// headings, numbered H1s, and Markdown files missing from SUMMARY.md.
    fn linked_book() -> Fixture {
        Fixture::new(&[
            (
                "SUMMARY.md",
                "# Linked Book\n\n\
             * [Home](README.md)\n\n\
             ## One\n\n\
             * [A](guide/a.md)\n\
             * [B](guide/b.md)\n\n\
             ## Deep\n\n\
             * [C](guide/deep/c.md)\n",
            ),
            (
                "README.md",
                "# Linked Home\n\nRead [A](guide/a.md) and [missing](missing.md).\n",
            ),
            (
                "guide/a.md",
                "# A\n\n\
             ![Pic](../.gitbook/assets/pic.png)\n\n\
             ![Public](/pic2.png)\n\n\
             [Notes](notes.txt)\n\n\
             [Back](../README.md#linked-home)\n\n\
             ```sh\n[not a link](../../missing.md)\n```\n\n\
             \x20\x20\x20\x20[indented](missing.md)\n\n\
             `[inline](missing.md)`\n\n\
             ## 基本认证\n\n\
             See [anchor](#基本认证).\n\n\
             ## 基本认证\n",
            ),
            ("guide/b.md", "# 2.3 B\n\n## Setup\n\n### Deep\n"),
            (
                "guide/deep/c.md",
                "# C\n\n[Up](../a.md)\n\n![Pic](../../.gitbook/assets/pic.png)\n",
            ),
            ("guide/notes.txt", "notes"),
            (".gitbook/assets/pic.png", "png"),
            ("public/pic2.png", "png"),
            ("logo.svg", "<svg></svg>"),
            ("favicon.ico", "ico"),
            (
                "extra/README.md",
                "# Extra Home\n\n![Extra](../.gitbook/assets/pic.png)\n\n[Orphan](orphan.md)\n",
            ),
            (
                "extra/orphan.md",
                "# Orphan\n\n[Home](../README.md)\n\n[License](LICENSE.md)\n",
            ),
            ("LICENSE.md", "# License\n\nDo not import.\n"),
        ])
    }

    fn generated_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
            let mut entries: Vec<_> = fs::read_dir(dir)
                .expect("read dir")
                .map(|entry| entry.expect("entry"))
                .collect();
            entries.sort_by_key(fs::DirEntry::file_name);
            for entry in entries {
                let path = entry.path();
                if path.is_dir() {
                    walk(root, &path, out);
                } else {
                    let relative = path
                        .strip_prefix(root)
                        .expect("relative")
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.insert(relative, fs::read(&path).expect("read"));
                }
            }
        }

        let mut out = BTreeMap::new();
        walk(root, root, &mut out);
        out
    }

    /// The site-level sidebar data of a single-book site carries only the
    /// groups, like the reference converter writes it. A title would make the
    /// theme render a book-title row that links to the current section.
    fn parse_site_toc(text: &str) -> TocDocument {
        TocDocument::from_json_str(text).expect("parse site toc v1 document")
    }

    fn toc_page_counts(document: &TocDocument) -> (usize, usize) {
        fn walk(items: &[TocItem], pages: &mut usize, indexes: &mut usize) {
            for item in items {
                if let Some(path) = &item.path {
                    if path.ends_with("_index.md") {
                        *indexes = indexes.saturating_add(1);
                    } else {
                        *pages = pages.saturating_add(1);
                    }
                }
                if let Some(children) = &item.children {
                    walk(children, pages, indexes);
                }
            }
        }

        let mut pages = 0;
        let mut indexes = 0;
        for group in &document.groups {
            walk(&group.items, &mut pages, &mut indexes);
        }
        (pages, indexes)
    }

    #[test]
    fn build_materializes_front_matter_nav_keys_and_pager() {
        let fixture = sample_book();
        let result = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        let root = read(&fixture.site().join("content/_index.md"));
        assert!(root.starts_with("+++\ntitle = \"Home\"\ntemplate = \"index.html\"\n"));
        assert!(root.contains("sort_by = \"weight\"\n"));
        // The book root is the site's index; it must not be marked as a sidebar
        // entry, so it carries no nav_key.
        assert!(!root.contains("nav_key"));
        assert!(root.contains("next = { title = \"Changelog\", path = \"@/CHANGELOG.md\" }\n"));
        assert!(root.contains("\n# Sample Home {#sample-home}\n"));

        let changelog = read(&fixture.site().join("content/CHANGELOG.md"));
        assert!(changelog.contains("template = \"page.html\"\n"));
        assert!(changelog.contains("weight = 2\n"));
        assert!(changelog.contains("nav_key = \"CHANGELOG.md\"\n"));
        assert!(changelog.contains("edit_path = \"CHANGELOG.md\"\n"));
        assert!(changelog.contains("prev = { title = \"Home\", path = \"@/_index.md\" }\n"));
        assert!(
            changelog.contains("next = { title = \"Guide home\", path = \"@/guide/_index.md\" }\n")
        );

        let guide_index = read(&fixture.site().join("content/guide/_index.md"));
        assert!(guide_index.contains("template = \"section.html\"\n"));
        assert!(guide_index.contains("sort_by = \"weight\"\n"));
        assert!(guide_index.contains("weight = 3\n"));
        assert!(guide_index.contains("nav_key = \"guide/_index.md\"\n"));
        assert!(
            guide_index.contains("prev = { title = \"Changelog\", path = \"@/CHANGELOG.md\" }\n")
        );
        assert!(guide_index.contains("next = { title = \"A\", path = \"@/guide/a.md\" }\n"));

        let a = read(&fixture.site().join("content/guide/a.md"));
        assert!(a.contains("weight = 4\n"));
        assert!(a.contains("prev = { title = \"Guide home\", path = \"@/guide/_index.md\" }\n"));
        assert!(a.contains("next = { title = \"B\", path = \"@/guide/b.md\" }\n"));

        // The old front matter is replaced, not nested in the body.
        let b = read(&fixture.site().join("content/guide/b.md"));
        assert!(b.starts_with("+++\ntitle = \"B\"\n"));
        assert!(!b.contains("Old title"));
        assert!(b.matches("+++\n").count() >= 2);
        assert!(b.contains("\n# B {#b}\n\nPage B.\n"));

        // A directory without README keeps the section hierarchy but has no route.
        let deep = read(&fixture.site().join("content/guide/deep/_index.md"));
        assert!(deep.contains("template = \"section.html\"\n"));
        assert!(deep.contains("render = false\n"));
        assert!(deep.contains("sort_by = \"weight\"\n"));
        assert!(deep.contains("weight = 4\n"));
        assert!(deep.contains("nav_key = \"guide/deep/_index.md\"\n"));

        let c = read(&fixture.site().join("content/guide/deep/c.md"));
        assert!(c.contains("weight = 6\n"));
        assert!(c.contains("prev = { title = \"B\", path = \"@/guide/b.md\" }\n"));
        assert!(!c.contains("next = "));

        let toc_text = read(&fixture.site().join("toc.json"));
        let document = parse_site_toc(&toc_text);
        document.validate().expect("valid toc");
        assert_eq!(toc_page_counts(&document), (4, 2));
        // The site-level sidebar data has no title of its own.
        assert_eq!(document.title.as_deref(), None);
        let toc_value: serde_json::Value = serde_json::from_str(&toc_text).expect("parse site toc");
        assert_eq!(toc_value.as_object().map(serde_json::Map::len), Some(2));
        assert_eq!(
            toc_value.get("version").and_then(serde_json::Value::as_u64),
            Some(1)
        );

        let config = read(&fixture.site().join("zola.toml"));
        assert!(config.contains("base_url = \"https://example.com\"\n"));
        assert!(config.contains("title = \"Fixture\"\n"));
        assert!(config.contains("theme = \"zola-vitepress-theme\"\n"));
        assert!(config.contains("compile_sass = false\n"));
        assert!(config.contains("[markdown.highlighting]\n"));
        assert!(config.contains("data_attr_position = \"pre\"\n"));

        let build_script = read(&fixture.site().join("build.sh"));
        assert!(build_script.contains("zola build \"$@\"\n"));
        assert!(build_script.contains("pagefind --site public\n"));
    }

    #[test]
    fn build_applies_the_preset_to_the_generated_config() {
        let fixture = Fixture::new(&[
            ("README.md", "# 书\n\n正文。\n"),
            ("SUMMARY.md", "# Summary\n\n* [书](README.md)\n"),
        ]);
        let preset = fixture.book().join("preset.json");
        fs::write(
            &preset,
            r#"{
          "title": "预设标题",
          "description": "预设描述",
          "default_language": "zh-CN",
          "site_title": "社区",
          "logo": "logo.svg",
          "favicon": "favicon.ico",
          "language_names": {"zh-CN": "简体中文"},
          "edit_link_pattern": "https://example.com/edit/:path",
          "nav": [
            {"text": "首页", "link": "@/_index.md"},
            {"text": "分组", "items": [{"text": "子项", "link": "/sub/", "texts": {"en": "Child"}}]}
          ]
        }"#,
        )
        .expect("write preset");
        let preset_arg = preset.to_string_lossy().to_string();
        let result =
            run_build_without_title(fixture.book(), fixture.site(), &["--preset", &preset_arg]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        let config = read(&fixture.site().join("zola.toml"));
        // Top-level keys come from the preset when no --title is given.
        assert!(config.contains("title = \"预设标题\"\n"));
        assert!(config.contains("description = \"预设描述\"\n"));
        assert!(config.contains("default_language = \"zh-CN\"\n"));
        assert!(config.contains("generate_feeds = true\n"));
        assert!(config.contains("feed_filenames = [\"feed.xml\", \"atom.xml\"]\n"));
        // Every other preset key lands under [extra], including nested shapes.
        assert!(config.contains("site_title = \"社区\"\n"));
        assert!(config.contains("edit_link_pattern = \"https://example.com/edit/:path\"\n"));
        assert!(config.contains("[[extra.nav]]\n"));
        assert!(config.contains("text = \"首页\"\n"));
        assert!(config.contains("en = \"Child\"\n"));
        assert!(config.contains("[extra.language_names]\n"));
    }

    #[test]
    fn explicit_title_beats_the_preset_title() {
        let fixture = Fixture::new(&[
            ("README.md", "# 书\n\n正文。\n"),
            ("SUMMARY.md", "# Summary\n\n* [书](README.md)\n"),
        ]);
        let preset = fixture.book().join("preset.json");
        fs::write(&preset, r#"{"title": "预设标题", "site_title": "社区"}"#).expect("write preset");
        let preset_arg = preset.to_string_lossy().to_string();
        let result = run_build(fixture.book(), fixture.site(), &["--preset", &preset_arg]);
        assert_eq!(result.status.code(), Some(0));
        let config = read(&fixture.site().join("zola.toml"));
        assert!(config.contains("title = \"Fixture\"\n"));
        assert!(config.contains("site_title = \"社区\"\n"));
    }

    #[test]
    fn invalid_preset_fails_loudly() {
        let fixture = Fixture::new(&[
            ("README.md", "# 书\n"),
            ("SUMMARY.md", "# Summary\n\n* [书](README.md)\n"),
        ]);
        let preset = fixture.book().join("preset.json");
        fs::write(&preset, "{").expect("write preset");
        let preset_arg = preset.to_string_lossy().to_string();
        let result = run_build(fixture.book(), fixture.site(), &["--preset", &preset_arg]);
        assert_ne!(result.status.code(), Some(0));
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("预设不是合法 JSON"),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    #[test]
    fn build_rewrites_links_assets_headings_and_unlisted_pages() {
        let fixture = linked_book();
        let result = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(stdout.contains("pages: 3"), "stdout: {stdout}");
        assert!(stdout.contains("section indexes: 1"), "stdout: {stdout}");
        assert!(stdout.contains("unlisted pages: 2"), "stdout: {stdout}");
        assert!(stdout.contains("content files: 6"), "stdout: {stdout}");
        assert!(stdout.contains("static files: 5"), "stdout: {stdout}");

        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            stderr.contains("GB008") && stderr.contains("LICENSE.md"),
            "license files must be reported: {stderr}"
        );
        assert!(stderr.contains("GB006"), "stderr: {stderr}");

        let readme = read(&fixture.site().join("content/_index.md"));
        // A `.md` link that resolves inside the book but has no file is a dead link;
        // it degrades to plain text, matching the reference converter.
        assert!(readme.contains("Read [A](@/guide/a.md) and missing."));
        assert!(readme.contains("\n# Linked Home {#linked-home}\n"));

        let a = read(&fixture.site().join("content/guide/a.md"));
        assert!(a.contains("![Pic](../../assets/pic.png)"));
        assert!(a.contains("![Public](../../pic2.png)"));
        assert!(a.contains("[Notes](../../guide/notes.txt)"));
        assert!(a.contains("[Back](@/_index.md#linked-home)"));
        assert!(a.contains("```sh,label=sh\n[not a link](../../missing.md)\n```"));
        assert!(a.contains("    [indented](missing.md)"));
        assert!(a.contains("`[inline](missing.md)`"));
        assert!(a.contains("\n## 基本认证 {#基本认证}\n"));
        assert!(a.contains("\n## 基本认证 {#基本认证-1}\n"));
        assert!(a.contains("[anchor](#基本认证)"));

        let b = read(&fixture.site().join("content/guide/b.md"));
        assert!(b.contains("\n# 2.3 B {#_2-3-b}\n"));
        assert!(b.contains("\n## 2.3.1 Setup {#setup}\n"));
        assert!(b.contains("\n### 2.3.1.1 Deep {#deep}\n"));

        let c = read(&fixture.site().join("content/guide/deep/c.md"));
        assert!(c.contains("[Up](@/guide/a.md)"));
        assert!(c.contains("![Pic](../../../assets/pic.png)"));

        // Unlisted pages render with their H1 title, a weight after every SUMMARY
        // page, the logical nav key, and no pager entry.
        let orphan = read(&fixture.site().join("content/extra/orphan.md"));
        assert!(orphan.contains("title = \"Orphan\"\n"));
        assert!(orphan.contains("weight = 6\n"));
        assert!(orphan.contains("nav_key = \"extra/orphan.md\"\n"));
        assert!(orphan.contains("[Home](@/_index.md)"));
        assert!(orphan.contains(
            "[Home](@/_index.md)

License"
        ));
        assert!(!orphan.contains("prev = "));

        // An unlisted README becomes a real section index, not render=false.
        let extra = read(&fixture.site().join("content/extra/_index.md"));
        assert!(extra.contains("template = \"section.html\"\n"));
        assert!(!extra.contains("render = false"));
        assert!(extra.contains("![Extra](../assets/pic.png)"));
        assert!(extra.contains("[Orphan](@/extra/orphan.md)"));

        // The directory without a README keeps its hierarchy without a route.
        let deep = read(&fixture.site().join("content/guide/deep/_index.md"));
        assert!(deep.contains("render = false\n"));

        assert!(fixture.site().join("static/assets/pic.png").is_file());
        assert!(fixture.site().join("static/pic2.png").is_file());
        assert!(fixture.site().join("static/guide/notes.txt").is_file());
        assert!(fixture.site().join("static/logo.svg").is_file());
        assert!(fixture.site().join("static/favicon.ico").is_file());
        assert!(
            !fixture.site().join("static/.gitbook").exists(),
            "assets must not be copied twice under static/.gitbook"
        );
        assert!(
            !fixture.site().join("content/LICENSE.md").exists(),
            "license files must not be imported"
        );
    }

    #[test]
    fn generated_site_rewrites_links_assets_and_anchors() {
        let Some(zola) = zola_binary() else {
            eprintln!("skipping zola build check: no zola binary found");
            return;
        };

        let fixture = linked_book();
        let built = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(built.status.code(), Some(0));
        link_theme(fixture.site());

        let output = Command::new(&zola)
            .arg("build")
            .current_dir(fixture.site())
            .output()
            .expect("run zola build");
        assert!(
            output.status.success(),
            "zola build failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );

        assert!(fixture.site().join("public/assets/pic.png").is_file());
        assert!(fixture.site().join("public/pic2.png").is_file());
        assert!(fixture.site().join("public/guide/notes.txt").is_file());
        assert!(fixture.site().join("public/logo.svg").is_file());
        assert!(
            fixture
                .site()
                .join("public/extra/orphan/index.html")
                .is_file()
        );
        assert!(fixture.site().join("public/extra/index.html").is_file());
        assert!(!fixture.site().join("public/guide/deep/index.html").exists());

        let page = read(&fixture.site().join("public/guide/a/index.html"));
        assert!(
            page.contains("id=\"基本认证\"") || page.contains("id=基本认证"),
            "missing CJK heading id"
        );
        assert!(
            page.contains("id=\"基本认证-1\"") || page.contains("id=基本认证-1"),
            "missing duplicate id"
        );
        assert!(
            page.contains("href=\"#基本认证\"")
                || page.contains("href=\"#%E5%9F%BA%E6%9C%AC%E8%AE%A4%E8%AF%81\"")
                || page.contains("href=#%E5%9F%BA%E6%9C%AC%E8%AE%A4%E8%AF%81")
                || page.contains("href=#基本认证"),
            "same-page anchor changed"
        );
        assert!(
            page.contains("src=\"../../assets/pic.png\"")
                || page.contains("src=../../assets/pic.png"),
            "asset URL has the wrong depth"
        );
        let home = read(&fixture.site().join("public/index.html"));
        assert!(
            home.contains("Read <a href=\"https://example.com/guide/a/\">A</a>")
                || home.contains("Read <a href=https://example.com/guide/a/>A</a>"),
            "relative .md link was not resolved by Zola"
        );
        assert!(
            page.contains("missing.md") && !page.contains("href=\"../../missing.md\""),
            "fenced code must stay verbatim"
        );

        let numbered = read(&fixture.site().join("public/guide/b/index.html"));
        assert!(numbered.contains("id=\"_2-3-b\"") || numbered.contains("id=_2-3-b"));
        assert!(numbered.contains("id=\"setup\"") || numbered.contains("id=setup"));
        assert!(numbered.contains("id=\"deep\"") || numbered.contains("id=deep"));
    }

    #[test]
    fn build_degrades_dead_in_book_markdown_links() {
        // A `.md` target that resolves inside the book but does not exist is a
        // guaranteed 404: the reference converter drops the link and keeps the text.
        let fixture = Fixture::new(&[
            ("SUMMARY.md", "* [A](a.md)\n"),
            ("a.md", "# A\n\n[gone](gone.md)\n"),
        ]);
        let result = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            stderr.contains("unresolved markdown link: gone.md (in a.md)"),
            "stderr: {stderr}"
        );
        let page = read(&fixture.site().join("content/a.md"));
        assert!(page.contains("\n\ngone\n"), "{page}");
    }

    #[test]
    fn build_degrades_unresolvable_image_links_only() {
        // A missing image becomes its alt text; a missing plain link keeps its text
        // and its target, which is what the reference implementation does.
        let fixture = Fixture::new(&[
            ("SUMMARY.md", "* [A](a.md)\n"),
            ("a.md", "# A\n\n![shot](missing.png)\n"),
        ]);
        let result = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(result.status.code(), Some(0));
        let page = read(&fixture.site().join("content/a.md"));
        assert!(page.contains("\n\nshot\n"), "{page}");
    }

    #[test]
    fn build_rewrites_badge_outer_links() {
        let fixture = Fixture::new(&[
            ("SUMMARY.md", "* [A](a.md)\n"),
            (
                "a.md",
                "# A\n\n[![badge](badge.svg)](https://example.com)\n",
            ),
            ("badge.svg", "<svg></svg>"),
        ]);
        let result = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let page = read(&fixture.site().join("content/a.md"));
        // The badge image gets the usual relative asset path; the outer target is
        // external and stays exactly as written.
        assert!(
            page.contains("[![badge](../badge.svg)](https://example.com)"),
            "{page}"
        );
    }

    #[test]
    fn build_reports_dangerous_schemes_and_escapes() {
        let fixture = Fixture::new(&[
            ("SUMMARY.md", "* [A](a.md)\n"),
            (
                "a.md",
                "# A\n\n[bad](javascript:void)\n\n[escape](../../outside.md)\n",
            ),
        ]);
        let result = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(3),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains("GB002"), "stderr: {stderr}");
        assert!(stderr.contains("GB001"), "stderr: {stderr}");

        let page = read(&fixture.site().join("content/a.md"));
        assert!(
            page.contains("[bad](#)"),
            "unsafe scheme not dropped: {page}"
        );
        assert!(
            page.contains("[escape](../../outside.md)"),
            "escaping link must stay verbatim"
        );
    }

    #[test]
    fn build_is_byte_stable_across_runs() {
        let fixture = linked_book();
        let first = fixture.site().join("first");
        let second = fixture.site().join("second");
        assert_eq!(
            run_build(fixture.book(), &first, &[]).status.code(),
            Some(0)
        );
        assert_eq!(
            run_build(fixture.book(), &second, &[]).status.code(),
            Some(0)
        );

        let first_files = generated_files(&first);
        let second_files = generated_files(&second);
        assert_eq!(
            first_files.keys().collect::<Vec<_>>(),
            second_files.keys().collect::<Vec<_>>()
        );
        for (name, bytes) in &first_files {
            assert_eq!(
                bytes,
                second_files.get(name).expect("两侧生成文件集合相同"),
                "generated file differs between runs: {name}"
            );
        }
    }

    #[test]
    fn build_rejects_output_inside_source() {
        let fixture = sample_book();
        let output = fixture.book().join("site");
        let result = run_build(fixture.book(), &output, &[]);
        assert_eq!(
            result.status.code(),
            Some(3),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!output.exists());
    }

    #[test]
    fn build_rejects_source_inside_output() {
        let container = tempdir().expect("tempdir");
        let book = container.path().join("book");
        fs::create_dir_all(&book).expect("book dir");
        fs::write(book.join("SUMMARY.md"), "* [A](a.md)\n").expect("summary");
        fs::write(book.join("a.md"), "# A\n").expect("page");

        let result = run_build(&book, container.path(), &[]);
        assert_eq!(
            result.status.code(),
            Some(3),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!container.path().join("content").exists());
    }

    #[test]
    fn build_requires_force_and_preserves_foreign_entries() {
        let fixture = sample_book();
        let site = fixture.site();
        fs::write(site.join("keep.txt"), "keep").expect("keep file");
        fs::create_dir_all(site.join("themes/other")).expect("themes dir");
        fs::write(site.join("themes/other/marker"), "marker").expect("theme marker");
        fs::create_dir_all(site.join("content")).expect("stale content");
        fs::write(site.join("content/stale.md"), "# Stale\n").expect("stale page");
        fs::create_dir_all(site.join("static")).expect("stale static");
        fs::write(site.join("static/stale.png"), "stale").expect("stale asset");

        let refused = run_build(fixture.book(), site, &[]);
        assert_eq!(
            refused.status.code(),
            Some(2),
            "stderr: {}",
            String::from_utf8_lossy(&refused.stderr)
        );
        assert!(site.join("content/stale.md").is_file());

        let forced = run_build(fixture.book(), site, &["--force"]);
        assert_eq!(
            forced.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&forced.stderr)
        );
        assert!(site.join("keep.txt").is_file(), "foreign file removed");
        assert!(
            site.join("themes/other/marker").is_file(),
            "themes/ must survive --force"
        );
        assert!(!site.join("content/stale.md").exists(), "stale page kept");
        assert!(!site.join("static/stale.png").exists(), "stale static kept");
        assert!(site.join("content/guide/a.md").is_file());
    }

    #[test]
    fn build_rejects_file_as_output() {
        let fixture = sample_book();
        let output = fixture.site().join("site.txt");
        fs::write(&output, "not a directory").expect("write file");

        let result = run_build(fixture.book(), &output, &["--force"]);
        assert_eq!(
            result.status.code(),
            Some(2),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(read(&output), "not a directory");
    }

    #[test]
    fn build_reports_content_errors_without_materializing() {
        let fixture = Fixture::new(&[("SUMMARY.md", "* [Missing](missing.md)\n")]);
        let result = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(1),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stderr).contains("GB005"));
        assert!(!fixture.site().join("content").exists());
        assert!(!fixture.site().join("toc.json").exists());
    }

    #[test]
    fn build_records_book_slug_in_toc() {
        let fixture = sample_book();
        let result = run_build(fixture.book(), fixture.site(), &["--book", "demo"]);
        assert_eq!(result.status.code(), Some(0));
        assert!(
            !fixture.site().join("toc.json").exists(),
            "multi-book mode must not write the site-wide toc.json"
        );
        let document = TocDocument::from_json_str(&read(&fixture.site().join("toc.doc.demo.json")))
            .expect("parse toc");
        document.validate().expect("valid toc");
        assert_eq!(document.book.as_deref(), Some("demo"));
        assert!(fixture.site().join("content/demo/guide/a.md").is_file());
        let a = read(&fixture.site().join("content/demo/guide/a.md"));
        assert!(a.contains("nav_key = \"demo/guide/a.md\"\n"));
        let first = document
            .groups
            .first()
            .and_then(|group| group.items.first())
            .expect("首个分组首项");
        assert_eq!(first.path.as_deref(), Some("@/demo/_index.md"));
        assert_eq!(first.key.as_deref(), Some("demo/_index.md"));
    }

    fn repo_root() -> PathBuf {
        let canonical = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .expect("canonicalize repo root");
        #[cfg(windows)]
        {
            // `canonicalize` returns a verbatim (`\\?\`) path; mklink /J accepts
            // it, but a plain path keeps the generated junction readable.
            let text = canonical.to_string_lossy();
            if let Some(stripped) = text.strip_prefix(r"\\?\") {
                return PathBuf::from(stripped);
            }
        }
        canonical
    }

    fn zola_binary() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os("ZOLA_BIN") {
            let path = PathBuf::from(path);
            if path.is_file() {
                return Some(path);
            }
        }
        let workspace_parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..");
        for candidate in [
            workspace_parent.join("tools/zola.exe"),
            workspace_parent.join("tools/zola"),
        ] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        match Command::new("zola").arg("--version").output() {
            Ok(probe) if probe.status.success() => Some(PathBuf::from("zola")),
            _ => {
                assert!(
                    std::env::var("CI").as_deref() != Ok("true"),
                    "zola binary not found in CI; install Zola before running the tests"
                );
                None
            }
        }
    }

    fn link_theme(site: &Path) {
        let themes = site.join("themes");
        fs::create_dir_all(&themes).expect("create themes dir");
        let link = themes.join("zola-vitepress-theme");
        // The converter defaults `--theme-path` to the process cwd (the crate
        // directory under `cargo test`), so replace any pre-existing link with the
        // actual repository theme before asking Zola to build the site.
        if link.exists() || fs::symlink_metadata(&link).is_ok() {
            let _ = fs::remove_dir(&link).or_else(|_| fs::remove_file(&link));
        }
        let target = repo_root();

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&target, &link).expect("link theme");
        }
        #[cfg(windows)]
        {
            // Junctions need no elevation and keep working after the test removes
            // the site directory (the link is removed, not the theme).
            let status = Command::new("cmd")
                .arg("/C")
                .arg("mklink")
                .arg("/J")
                .arg(&link)
                .arg(&target)
                .status()
                .expect("run mklink");
            if !status.success() {
                std::os::windows::fs::symlink_dir(&target, &link).expect("symlink theme");
            }
        }
    }

    #[test]
    fn generated_site_builds_with_stock_zola() {
        let Some(zola) = zola_binary() else {
            eprintln!("skipping zola build check: no zola binary found");
            return;
        };

        let fixture = sample_book();
        let built = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(built.status.code(), Some(0));
        link_theme(fixture.site());

        let output = Command::new(&zola)
            .arg("build")
            .current_dir(fixture.site())
            .output()
            .expect("run zola build");
        assert!(
            output.status.success(),
            "zola build failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );

        assert!(fixture.site().join("public/index.html").is_file());
        assert!(fixture.site().join("public/guide/a/index.html").is_file());
        assert!(
            !fixture.site().join("public/guide/deep/index.html").exists(),
            "render = false sections must not produce a route"
        );

        let page = read(&fixture.site().join("public/guide/a/index.html"));
        assert!(page.contains("pager-link prev"));
        assert!(page.contains("pager-link next"));
        assert!(page.contains("/guide/b/"));
        assert!(
            page.contains("is-active"),
            "sidebar must highlight the page"
        );
    }

    #[test]
    fn freebsd_book_materializes_expected_shape() {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../freebsd-ask-src");
        if !source.join("SUMMARY.md").is_file() {
            eprintln!(
                "skipping FreeBSD book check: {} has no SUMMARY.md",
                source.display()
            );
            return;
        }

        let output_dir = tempdir().expect("tempdir");
        let result = run_build(&source, output_dir.path(), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(stdout.contains("pages: 253"), "stdout: {stdout}");
        assert!(stdout.contains("section indexes: 1"), "stdout: {stdout}");
        assert!(stdout.contains("unlisted pages: 3"), "stdout: {stdout}");
        assert!(stdout.contains("content files: 257"), "stdout: {stdout}");
        assert!(stdout.contains("groups: 47"), "stdout: {stdout}");
        assert!(
            stdout.contains("generated sections: 47"),
            "stdout: {stdout}"
        );
        assert!(
            !String::from_utf8_lossy(&result.stderr).contains("GB001"),
            "unexpected unsafe-path diagnostic: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        let content = output_dir.path().join("content");
        let index_count = fs::read_dir(&content)
            .expect("read content")
            .filter_map(Result::ok)
            .filter(|entry| entry.path().is_dir())
            .filter(|entry| entry.path().join("_index.md").is_file())
            .count();
        assert_eq!(index_count, 47, "one generated index per chapter directory");

        let mut markdown = 0;
        let mut stack = vec![content.clone()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).expect("read dir") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().and_then(|value| value.to_str()) == Some("md") {
                    markdown += 1;
                }
            }
        }
        assert_eq!(
            markdown,
            253 + 1 + 3 + 47,
            "pages + root index + unlisted + sections"
        );

        // P2b2a: CJK headings get explicit IDs, and assets land in static/assets.
        let prometheus = read(
            &content
                .join("di-37-zhang-jian-kong-xi-tong/di-37.2-jie-prometheus-jian-kong-bu-shu.md"),
        );
        assert!(prometheus.contains("基本认证 {#基本认证}\n"));
        assert!(prometheus.contains("[基本认证](#基本认证)"));
        assert!(
            output_dir.path().join("static/assets").is_dir(),
            "the full asset tree must be copied by default"
        );

        let document = parse_site_toc(&read(&output_dir.path().join("toc.json")));
        document.validate().expect("valid toc");
        assert_eq!(toc_page_counts(&document), (253, 1));
    }

    #[test]
    fn referenced_assets_copy_only_referenced_files() {
        let files = [
            ("SUMMARY.md", "* [Home](README.md)\n"),
            ("README.md", "# Home\n\n![Pic](.gitbook/assets/pic.png)\n"),
            (".gitbook/assets/pic.png", "PIC"),
            (".gitbook/assets/orphan.png", "ORPHAN"),
        ];
        let referenced = Fixture::new(&files);
        let result = run_build(
            referenced.book(),
            referenced.site(),
            &["--assets", "referenced"],
        );
        assert_eq!(
            result.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(referenced.site().join("static/assets/pic.png").is_file());
        assert!(
            !referenced.site().join("static/assets/orphan.png").exists(),
            "unreferenced assets must not be copied in referenced mode"
        );

        let all = Fixture::new(&files);
        let result = run_build(all.book(), all.site(), &["--assets", "all"]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(all.site().join("static/assets/pic.png").is_file());
        assert!(all.site().join("static/assets/orphan.png").is_file());
    }

    #[test]
    fn missing_cross_page_anchors_are_gb003_warnings() {
        let fixture = Fixture::new(&[
            ("SUMMARY.md", "* [A](a.md)\n* [B](b.md)\n"),
            (
                "a.md",
                "# A\n\n[good](b.md#b)\n[bad](b.md#missing)\n[self](#missing-self)\n",
            ),
            ("b.md", "# B\n"),
        ]);
        let result = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "GB003 must stay a warning: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains("GB003"), "stderr: {stderr}");
        assert!(stderr.contains("#missing"), "stderr: {stderr}");
        assert!(stderr.contains("#missing-self"), "stderr: {stderr}");
        assert!(!stderr.contains("#b 在 b.md 中不存在"), "stderr: {stderr}");
    }

    #[test]
    fn html_strict_sanitizes_scripts_and_allow_preserves_them() {
        let source = "* [Home](README.md)\n";
        let body = "# Home\n\n<script>alert(1)</script>\n\n<b>ok</b>\n";
        let strict = Fixture::new(&[("SUMMARY.md", source), ("README.md", body)]);
        let result = run_build(strict.book(), strict.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let page = read(&strict.site().join("content/_index.md"));
        assert!(!page.contains("<script"), "{page}");
        assert!(page.contains("<b>ok</b>"), "{page}");

        let allow = Fixture::new(&[("SUMMARY.md", source), ("README.md", body)]);
        let result = run_build(allow.book(), allow.site(), &["--html", "allow"]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let page = read(&allow.site().join("content/_index.md"));
        assert!(page.contains("<script>alert(1)</script>"), "{page}");
    }

    /// Minimal `LANGS.md` book: both languages have the same structure, different
    /// titles, and their own `.gitbook/assets` tree.
    fn multilingual_book() -> Fixture {
        Fixture::new(&[
            ("LANGS.md", "* [简体中文](zh/)\n* [English](en/)\n"),
            (
                "zh/SUMMARY.md",
                "# 中文手册\n\n\
             * [首页](README.md)\n\n\
             ## 指南\n\n\
             * [指南首页](guide/index.md)\n\
             * [甲](guide/a.md)\n",
            ),
            ("zh/README.md", "# 中文首页\n\n欢迎。\n"),
            ("zh/guide/index.md", "# 指南\n\n开始。\n"),
            (
                "zh/guide/a.md",
                "# 甲\n\n![图](../.gitbook/assets/pic.png)\n\n[指南](index.md)\n",
            ),
            ("zh/.gitbook/assets/pic.png", "png"),
            (
                "en/SUMMARY.md",
                "# English Manual\n\n\
             * [Home](README.md)\n\n\
             ## Guide\n\n\
             * [Guide home](guide/index.md)\n\
             * [A](guide/a.md)\n",
            ),
            ("en/README.md", "# English Home\n\nWelcome.\n"),
            ("en/guide/index.md", "# Guide\n\nStart.\n"),
            (
                "en/guide/a.md",
                "# A\n\n![Pic](../.gitbook/assets/pic.png)\n\n[Guide](index.md)\n",
            ),
            ("en/.gitbook/assets/pic.png", "png"),
        ])
    }

    fn find_toc_item<'a>(items: &'a [TocItem], key: &str) -> Option<&'a TocItem> {
        for item in items {
            if item.key.as_deref() == Some(key) {
                return Some(item);
            }
            if let Some(children) = &item.children
                && let Some(found) = find_toc_item(children, key)
            {
                return Some(found);
            }
        }
        None
    }

    fn find_document_item<'a>(document: &'a TocDocument, key: &str) -> Option<&'a TocItem> {
        document
            .groups
            .iter()
            .find_map(|group| find_toc_item(&group.items, key))
    }

    #[test]
    fn multilingual_build_writes_translations_and_per_language_tocs() {
        let fixture = multilingual_book();
        let result = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(stdout.contains("languages: 2"), "stdout: {stdout}");

        let zh = read(&fixture.site().join("content/guide/a.md"));
        assert!(zh.contains("title = \"甲\"\n"));
        assert!(zh.contains("nav_key = \"guide/a.md\"\n"));
        assert!(zh.contains("edit_path = \"zh/guide/a.md\"\n"));
        assert!(zh.contains("prev = { title = \"指南首页\", path = \"@/guide/_index.md\" }"));
        assert!(!zh.contains("next = "));
        assert!(zh.contains("![图](../../assets/pic.png)"));
        assert!(zh.contains("[指南](@/guide/_index.md)"));

        let en = read(&fixture.site().join("content/guide/a.en.md"));
        assert!(en.contains("title = \"A\"\n"));
        assert!(en.contains("nav_key = \"guide/a.md\"\n"));
        assert!(en.contains("edit_path = \"en/guide/a.md\"\n"));
        assert!(en.contains("prev = { title = \"Guide home\", path = \"@/guide/_index.md\" }"));
        assert!(!en.contains("next = "));
        // `/en/guide/a/` sits one level deeper than `/guide/a/`.
        assert!(en.contains("![Pic](../../../assets/pic.png)"));
        assert!(en.contains("[Guide](@/guide/_index.md)"));

        assert!(fixture.site().join("content/_index.en.md").is_file());
        let en_root = read(&fixture.site().join("content/_index.en.md"));
        assert!(en_root.contains("title = \"Home\"\n"));
        assert!(en_root.contains("template = \"index.html\"\n"));
        assert!(!en_root.contains("nav_key"));
        assert!(
            read(&fixture.site().join("content/guide/_index.en.md"))
                .contains("title = \"Guide home\"\n")
        );
        assert!(fixture.site().join("static/assets/pic.png").is_file());

        let zh_toc = parse_site_toc(&read(&fixture.site().join("toc.json")));
        zh_toc.validate().expect("valid zh toc");
        assert_eq!(zh_toc.title.as_deref(), None);
        assert_eq!(zh_toc.book, None);
        let zh_a = find_document_item(&zh_toc, "guide/a.md").expect("zh guide/a");
        assert_eq!(zh_a.path.as_deref(), Some("@/guide/a.md"));
        assert_eq!(zh_a.title, "甲");

        let en_toc = parse_site_toc(&read(&fixture.site().join("toc.en.json")));
        en_toc.validate().expect("valid en toc");
        assert_eq!(en_toc.title.as_deref(), None);
        let en_a = find_document_item(&en_toc, "guide/a.md").expect("en guide/a");
        assert_eq!(en_a.path.as_deref(), Some("@/guide/a.md"));
        assert_eq!(en_a.title, "A");
        assert!(
            !fixture.site().join("toc.zh.json").exists(),
            "the default language uses toc.json, not toc.<default>.json"
        );

        let config = read(&fixture.site().join("zola.toml"));
        assert!(config.contains("title = \"Fixture\"\n"));
        assert!(config.contains("default_language = \"zh\"\n"));
        assert!(config.contains("[extra.language_names]\n"));
        assert!(config.contains("zh = \"简体中文\"\n"));
        assert!(config.contains("en = \"English\"\n"));
        assert!(config.contains("[languages.zh]\n"));
        assert!(config.contains("[languages.zh.translations]\nlanguage_name = \"简体中文\"\n"));
        assert!(config.contains("[languages.en]\ntitle = \"English Manual\"\n"));
        assert!(config.contains("[languages.en.translations]\nlanguage_name = \"English\"\n"));
    }

    #[test]
    fn multilingual_preset_build_generates_a_feed_for_every_language() {
        // Zola 不把顶层 generate_feeds / feed_filenames 继承给 [languages.*]；
        // 少了每语言这两行，非默认语言（/en/feed.xml、/en/feed.rss）就不存在。
        let fixture = multilingual_book();
        let preset = fixture.book().join("preset.json");
        fs::write(
        &preset,
        r#"{"title":"Multilingual","description":"Two languages","site_title":"Site","nav":[{"text":"Home","link":"@/_index.md"}]}"#,
    )
    .expect("write preset");
        let preset_arg = preset.to_string_lossy().to_string();
        let result =
            run_build_without_title(fixture.book(), fixture.site(), &["--preset", &preset_arg]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        let config = read(&fixture.site().join("zola.toml"));
        assert!(
            config
                .contains("generate_feeds = true\nfeed_filenames = [\"feed.xml\", \"atom.xml\"]\n")
        );
        assert!(config.contains(
            "[languages.zh]\ngenerate_feeds = true\nfeed_filenames = [\"feed.xml\", \"atom.xml\"]\n"
        ));
        assert!(config.contains(
        "[languages.en]\ntitle = \"English Manual\"\ngenerate_feeds = true\nfeed_filenames = [\"feed.xml\", \"atom.xml\"]\n"
    ));
    }

    #[test]
    fn multilingual_build_uses_default_summary_title_without_override() {
        let fixture = multilingual_book();
        let result = run_build_without_title(fixture.book(), fixture.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let config = read(&fixture.site().join("zola.toml"));
        assert!(config.contains("title = \"中文手册\"\n"));
        assert!(config.contains("[languages.en]\ntitle = \"English Manual\"\n"));
    }

    #[test]
    fn multilingual_build_supports_default_language_selection() {
        let fixture = multilingual_book();
        let result = run_build(fixture.book(), fixture.site(), &["--lang", "en"]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        let en = read(&fixture.site().join("content/guide/a.md"));
        assert!(en.contains("title = \"A\"\n"));
        assert!(!fixture.site().join("content/guide/a.en.md").exists());
        let zh = read(&fixture.site().join("content/guide/a.zh.md"));
        assert!(zh.contains("title = \"甲\"\n"));
        // zh is now the translated language, so its URL gains `/zh/`.
        assert!(zh.contains("![图](../../../assets/pic.png)"));

        let config = read(&fixture.site().join("zola.toml"));
        assert!(config.contains("default_language = \"en\"\n"));
        let toc = parse_site_toc(&read(&fixture.site().join("toc.json")));
        assert_eq!(toc.title.as_deref(), None);
        let zh_toc = parse_site_toc(&read(&fixture.site().join("toc.zh.json")));
        assert_eq!(zh_toc.title.as_deref(), None);
    }

    #[test]
    fn multilingual_build_rejects_unknown_language_and_missing_summary() {
        let fixture = multilingual_book();
        let result = run_build(fixture.book(), fixture.site(), &["--lang", "fr"]);
        assert_eq!(
            result.status.code(),
            Some(2),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stderr).contains("fr"));

        let broken = Fixture::new(&[
            ("LANGS.md", "* [简体中文](zh/)\n* [Français](fr/)\n"),
            ("zh/SUMMARY.md", "# 中文手册\n\n* [首页](README.md)\n"),
            ("zh/README.md", "# 中文首页\n"),
        ]);
        let result = run_build(broken.book(), broken.site(), &[]);
        assert_eq!(
            result.status.code(),
            Some(2),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stderr).contains("fr"));
        assert!(!broken.site().join("content").exists());
    }

    #[test]
    fn multilingual_book_slug_keeps_toc_keys_prefixed() {
        let fixture = multilingual_book();
        let result = run_build(fixture.book(), fixture.site(), &["--book", "demo"]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        assert!(!fixture.site().join("toc.json").exists());
        assert!(fixture.site().join("toc.doc.demo.json").is_file());
        let en_toc =
            TocDocument::from_json_str(&read(&fixture.site().join("toc.doc.demo.en.json")))
                .expect("parse en toc");
        en_toc.validate().expect("valid en toc");
        assert_eq!(en_toc.book.as_deref(), Some("demo"));
        assert_eq!(en_toc.title.as_deref(), Some("English Manual"));
        let item = find_document_item(&en_toc, "demo/guide/a.md").expect("prefixed key");
        assert_eq!(item.path.as_deref(), Some("@/demo/guide/a.md"));

        let en = read(&fixture.site().join("content/demo/guide/a.en.md"));
        assert!(en.contains("nav_key = \"demo/guide/a.md\"\n"));
        // `/en/demo/guide/a/` -> `/demo/assets/pic.png`.
        assert!(en.contains("![Pic](../../../../demo/assets/pic.png)"));
        assert!(fixture.site().join("static/demo/assets/pic.png").is_file());
    }

    #[test]
    fn single_language_build_stays_without_language_artifacts() {
        let fixture = sample_book();
        let result = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(result.status.code(), Some(0));
        assert!(fixture.site().join("content/guide/a.md").is_file());
        assert!(!fixture.site().join("content/guide/a.en.md").exists());
        assert!(!fixture.site().join("toc.en.json").exists());
        let config = read(&fixture.site().join("zola.toml"));
        assert!(!config.contains("[languages."), "{config}");
        assert!(!config.contains("language_names"), "{config}");
    }

    #[test]
    fn multilingual_generated_site_builds_with_stock_zola() {
        let Some(zola) = zola_binary() else {
            eprintln!("skipping zola build check: no zola binary found");
            return;
        };

        let fixture = multilingual_book();
        let built = run_build(fixture.book(), fixture.site(), &[]);
        assert_eq!(
            built.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        link_theme(fixture.site());

        let output = Command::new(&zola)
            .arg("build")
            .current_dir(fixture.site())
            .output()
            .expect("run zola build");
        assert!(
            output.status.success(),
            "zola build failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );

        assert!(fixture.site().join("public/guide/a/index.html").is_file());
        assert!(
            fixture
                .site()
                .join("public/en/guide/a/index.html")
                .is_file()
        );
        assert!(fixture.site().join("public/en/index.html").is_file());
        assert!(fixture.site().join("public/assets/pic.png").is_file());

        let en_page = read(&fixture.site().join("public/en/guide/a/index.html"));
        assert!(
            en_page.contains("src=\"../../../assets/pic.png\"")
                || en_page.contains("src=../../../assets/pic.png"),
            "translated page asset URL has the wrong depth: {en_page}"
        );
        let zh_page = read(&fixture.site().join("public/guide/a/index.html"));
        assert!(
            zh_page.contains("src=\"../../assets/pic.png\"")
                || zh_page.contains("src=../../assets/pic.png"),
            "default page asset URL changed: {zh_page}"
        );
        assert!(
            zh_page.contains("/guide/a/") || zh_page.contains("is-active"),
            "default sidebar did not render"
        );
    }
}
