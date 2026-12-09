#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::{tempdir, TempDir};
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
        .arg("https://example.com")
        .arg("--title")
        .arg("Fixture");
    for arg in extra {
        command.arg(*arg);
    }
    command.output().expect("run gitbook2zola build")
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

fn generated_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .expect("read dir")
            .map(|entry| entry.expect("entry"))
            .collect();
        entries.sort_by_key(|entry| entry.file_name());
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

fn toc_page_counts(document: &TocDocument) -> (usize, usize) {
    fn walk(items: &[TocItem], pages: &mut usize, indexes: &mut usize) {
        for item in items {
            if let Some(path) = &item.path {
                if path.ends_with("_index.md") {
                    *indexes += 1;
                } else {
                    *pages += 1;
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
    assert!(root.contains("nav_key = \"_index.md\"\n"));
    assert!(root.contains("next = { title = \"Changelog\", path = \"@/CHANGELOG.md\" }\n"));
    assert!(root.contains("\n# Sample Home\n"));

    let changelog = read(&fixture.site().join("content/CHANGELOG.md"));
    assert!(changelog.contains("template = \"page.html\"\n"));
    assert!(changelog.contains("weight = 2\n"));
    assert!(changelog.contains("nav_key = \"CHANGELOG.md\"\n"));
    assert!(changelog.contains("edit_path = \"CHANGELOG.md\"\n"));
    assert!(changelog.contains("prev = { title = \"Home\", path = \"@/_index.md\" }\n"));
    assert!(changelog.contains("next = { title = \"Guide home\", path = \"@/guide/_index.md\" }\n"));

    let guide_index = read(&fixture.site().join("content/guide/_index.md"));
    assert!(guide_index.contains("template = \"section.html\"\n"));
    assert!(guide_index.contains("sort_by = \"weight\"\n"));
    assert!(guide_index.contains("weight = 3\n"));
    assert!(guide_index.contains("nav_key = \"guide/_index.md\"\n"));
    assert!(guide_index.contains("prev = { title = \"Changelog\", path = \"@/CHANGELOG.md\" }\n"));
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
    assert!(b.contains("\n# B\n\nPage B.\n"));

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
    let document = TocDocument::from_json_str(&toc_text).expect("parse toc");
    document.validate().expect("valid toc");
    assert_eq!(toc_page_counts(&document), (4, 2));
    assert_eq!(document.title.as_deref(), Some("Fixture"));

    let config = read(&fixture.site().join("zola.toml"));
    assert!(config.contains("base_url = \"https://example.com\"\n"));
    assert!(config.contains("title = \"Fixture\"\n"));
    assert!(config.contains("theme = \"zola-vitepress-theme\"\n"));
    assert!(config.contains("compile_sass = false\n"));

    let build_script = read(&fixture.site().join("build.sh"));
    assert!(build_script.contains("zola build\n"));
    assert!(!build_script.contains("pagefind"));
}

#[test]
fn build_is_byte_stable_across_runs() {
    let fixture = sample_book();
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
            bytes, &second_files[name],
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
    let document =
        TocDocument::from_json_str(&read(&fixture.site().join("toc.json"))).expect("parse toc");
    document.validate().expect("valid toc");
    assert_eq!(document.book.as_deref(), Some("demo"));
    // P2b1 does not prefix content paths; the slug only labels the TOC.
    assert!(fixture.site().join("content/guide/a.md").is_file());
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
    let probe = Command::new("zola").arg("--version").output().ok()?;
    probe.status.success().then(|| PathBuf::from("zola"))
}

fn link_theme(site: &Path) {
    let themes = site.join("themes");
    fs::create_dir_all(&themes).expect("create themes dir");
    let link = themes.join("zola-vitepress-theme");
    if link.exists() {
        return;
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
    assert!(stdout.contains("groups: 47"), "stdout: {stdout}");
    assert!(
        stdout.contains("generated sections: 47"),
        "stdout: {stdout}"
    );

    let content = output_dir.path().join("content");
    let index_count = fs::read_dir(&content)
        .expect("read content")
        .filter_map(|entry| entry.ok())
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
    assert_eq!(markdown, 253 + 1 + 47, "pages + root index + sections");

    let document =
        TocDocument::from_json_str(&read(&output_dir.path().join("toc.json"))).expect("parse toc");
    document.validate().expect("valid toc");
    assert_eq!(toc_page_counts(&document), (253, 1));
}
