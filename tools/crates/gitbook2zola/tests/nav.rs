//! End-to-end `gitbook2zola nav` integration tests.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    use tempfile::{TempDir, tempdir};
    use zola_toc::{TocDocument, TocItem};

    struct Book {
        dir: TempDir,
        out: TempDir,
    }

    impl Book {
        fn new(files: &[(&str, &str)]) -> Self {
            let dir = tempdir().expect("tempdir");
            for (relative, content) in files {
                let path = dir.path().join(relative);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).expect("create parent");
                }
                fs::write(path, content).expect("write fixture");
            }
            Self {
                dir,
                out: tempdir().expect("tempdir"),
            }
        }

        fn path(&self) -> &Path {
            self.dir.path()
        }

        /// The CLI refuses to write its output inside the book, so tests keep a
        /// separate output directory.
        fn out(&self) -> &Path {
            self.out.path()
        }
    }

    fn bin() -> Command {
        Command::new(env!("CARGO_BIN_EXE_gitbook2zola"))
    }

    fn run_nav(source: &Path, summary: &str, output: &Path, extra: &[&str]) -> Output {
        let mut command = bin();
        command
            .arg("nav")
            .arg("--source")
            .arg(source)
            .arg("--summary")
            .arg(summary)
            .arg("--output")
            .arg(output);
        for arg in extra {
            command.arg(*arg);
        }
        command.output().expect("run gitbook2zola")
    }

    fn read_document(path: &Path) -> TocDocument {
        let text = fs::read_to_string(path).expect("read output");
        let document = TocDocument::from_json_str(&text).expect("parse output");
        document.validate().expect("valid v1 document");
        document
    }

    #[derive(Default)]
    struct Stats {
        pages: usize,
        indexes: usize,
        group_items: usize,
    }

    fn stats(document: &TocDocument) -> Stats {
        fn walk(items: &[TocItem], stats: &mut Stats) {
            for item in items {
                if let Some(path) = &item.path {
                    if path.ends_with("_index.md") {
                        stats.indexes = stats.indexes.saturating_add(1);
                    } else {
                        stats.pages = stats.pages.saturating_add(1);
                    }
                }
                if item.path.is_none() && item.href.is_none() && item.children.is_some() {
                    stats.group_items = stats.group_items.saturating_add(1);
                }
                if let Some(children) = &item.children {
                    walk(children, stats);
                }
            }
        }

        let mut stats = Stats::default();
        for group in &document.groups {
            walk(&group.items, &mut stats);
        }
        stats
    }

    #[test]
    fn nav_writes_valid_v1_document() {
        let book = Book::new(&[
            (
                "SUMMARY.md",
                "# Table of contents\n\n* [Home](README.md)\n\n## Guide\n\n* [A](guide/a.md)\n",
            ),
            ("README.md", "# Home\n"),
            ("guide/_index.md", "# Guide\n"),
            ("guide/a.md", "# A\n"),
        ]);
        let output = book.out().join("out/toc.doc.demo.json");
        let result = run_nav(book.path(), "SUMMARY.md", &output, &["--book", "demo"]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        let document = read_document(&output);
        assert_eq!(document.version, 1);
        assert_eq!(document.book.as_deref(), Some("demo"));
        assert_eq!(document.groups.len(), 1);

        let stats = stats(&document);
        assert_eq!(stats.pages, 1);
        assert_eq!(stats.indexes, 1);
        assert_eq!(stats.group_items, 1);

        let root = document.groups.first().expect("首个分组");
        assert_eq!(root.title, "Table of contents");
        let guide = root.items.get(1).expect("第二个条目");
        assert_eq!(guide.title, "Guide");
        assert_eq!(guide.path, None);
    }

    #[test]
    fn nested_group_titles_and_order_are_preserved() {
        let book = Book::new(&[("a.md", "# A\n"), ("b.md", "# B\n")]);
        let summary = "# Book\n\n* [Intro](README.md)\n\n## Part One\n\n* [A](a.md)\n\n## Part Two\n\n* [B](b.md)\n";
        fs::write(book.path().join("SUMMARY.md"), summary).expect("write summary");
        fs::write(book.path().join("README.md"), "# Home\n").expect("write readme");

        let output = book.out().join("toc.json");
        let result = run_nav(book.path(), "SUMMARY.md", &output, &[]);
        assert_eq!(result.status.code(), Some(0));

        let document = read_document(&output);
        let titles: Vec<_> = document
            .groups
            .first()
            .expect("首个分组")
            .items
            .iter()
            .map(|item| item.title.as_str())
            .collect();
        assert_eq!(titles, vec!["Intro", "Part One", "Part Two"]);
    }

    #[test]
    fn external_links_use_href_and_have_no_page_key() {
        let book = Book::new(&[("a.md", "# A\n")]);
        let summary = "* [Web](https://example.com)\n* [A](a.md)\n";
        fs::write(book.path().join("SUMMARY.md"), summary).expect("write summary");
        let output = book.out().join("toc.json");

        let result = run_nav(book.path(), "SUMMARY.md", &output, &[]);
        assert_eq!(result.status.code(), Some(0));
        let document = read_document(&output);
        let item = document
            .groups
            .first()
            .expect("首个分组")
            .items
            .first()
            .expect("首个条目");
        assert_eq!(item.href.as_deref(), Some("https://example.com"));
        assert_eq!(item.key, None);
        assert_eq!(item.path, None);
    }

    #[test]
    fn output_inside_source_is_rejected() {
        let book = Book::new(&[("a.md", "# A\n")]);
        fs::write(book.path().join("SUMMARY.md"), "* [A](a.md)\n").expect("write summary");
        let output = book.path().join("inside.json");

        let result = run_nav(book.path(), "SUMMARY.md", &output, &[]);
        assert_eq!(
            result.status.code(),
            Some(3),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            !output.exists(),
            "output must not be created inside the book"
        );
    }

    #[test]
    fn nested_summary_resolves_links_relative_to_its_directory() {
        let book = Book::new(&[
            ("zh/SUMMARY.md", "* [A](a.md)\n"),
            ("zh/a.md", "# A\n"),
            ("a.md", "# default\n"),
        ]);
        let output = book.out().join("toc.zh.json");
        let result = run_nav(book.path(), "zh/SUMMARY.md", &output, &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let document = read_document(&output);
        let first_item = document
            .groups
            .first()
            .expect("首个分组")
            .items
            .first()
            .expect("首个条目");
        assert_eq!(first_item.key.as_deref(), Some("a.md"));
        assert_eq!(first_item.path.as_deref(), Some("@/a.md"));
    }

    #[test]
    fn generated_toc_passes_v1_validation() {
        let book = Book::new(&[("a.md", "# A\n"), ("b.md", "# B\n")]);
        fs::write(book.path().join("SUMMARY.md"), "* [A](a.md)\n* [B](b.md)\n")
            .expect("write summary");
        let output = book.out().join("toc.json");
        let result = run_nav(book.path(), "SUMMARY.md", &output, &[]);
        assert_eq!(result.status.code(), Some(0));
        let document = read_document(&output);
        document.validate().expect("generated TOC must satisfy v1");
    }

    #[test]
    fn check_is_byte_stable_then_detects_changes() {
        let book = Book::new(&[("a.md", "# A\n")]);
        fs::write(book.path().join("SUMMARY.md"), "* [A](a.md)\n").expect("write summary");
        let output = book.out().join("toc.json");

        let write = run_nav(book.path(), "SUMMARY.md", &output, &[]);
        assert_eq!(write.status.code(), Some(0));

        let ok = run_nav(book.path(), "SUMMARY.md", &output, &["--check"]);
        assert_eq!(
            ok.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&ok.stderr)
        );
        let stdout = String::from_utf8_lossy(&ok.stdout);
        assert!(stdout.contains("check: ok"));

        let mut changed = fs::read_to_string(&output).expect("read output");
        changed.push('\n');
        fs::write(&output, changed).expect("tamper output");

        let mismatch = run_nav(book.path(), "SUMMARY.md", &output, &["--check"]);
        assert_eq!(mismatch.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&mismatch.stdout).contains("check: mismatch"));
    }

    #[test]
    fn check_reports_missing_output() {
        let book = Book::new(&[("a.md", "# A\n")]);
        fs::write(book.path().join("SUMMARY.md"), "* [A](a.md)\n").expect("write summary");
        let output = book.out().join("missing.json");

        let result = run_nav(book.path(), "SUMMARY.md", &output, &["--check"]);
        assert_eq!(result.status.code(), Some(1));
        assert!(!output.exists());
    }

    #[test]
    fn unsafe_scheme_exits_with_three() {
        let book = Book::new(&[("a.md", "# A\n")]);
        fs::write(
            book.path().join("SUMMARY.md"),
            "* [X](javascript:alert(1))\n* [A](a.md)\n",
        )
        .expect("write summary");
        let output = book.out().join("toc.json");

        let result = run_nav(book.path(), "SUMMARY.md", &output, &[]);
        assert_eq!(result.status.code(), Some(3));
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains("GB002"), "stderr: {stderr}");
    }

    #[test]
    fn missing_file_exits_with_one() {
        let book = Book::new(&[]);
        fs::write(book.path().join("SUMMARY.md"), "* [A](missing.md)\n").expect("write summary");
        let output = book.out().join("toc.json");

        let result = run_nav(book.path(), "SUMMARY.md", &output, &[]);
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("GB005"));
    }

    #[test]
    fn unknown_option_exits_with_two() {
        let book = Book::new(&[]);
        let result = bin()
            .arg("nav")
            .arg("--source")
            .arg(book.path())
            .arg("--bogus")
            .output()
            .expect("run");
        assert_eq!(result.status.code(), Some(2));
    }

    #[test]
    fn invalid_book_slug_exits_with_two() {
        let book = Book::new(&[]);
        let result = bin()
            .arg("nav")
            .arg("--source")
            .arg(book.path())
            .arg("--book")
            .arg("../bad")
            .output()
            .expect("run");
        assert_eq!(result.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&result.stderr).contains("--book"));
    }

    #[test]
    fn json_format_emits_one_object_per_line() {
        let book = Book::new(&[("a.md", "# A\n")]);
        fs::write(book.path().join("SUMMARY.md"), "# Book\n* [A](a.md)\n***\n")
            .expect("write summary");
        let output = book.out().join("toc.json");

        let result = run_nav(book.path(), "SUMMARY.md", &output, &["--format", "json"]);
        assert_eq!(result.status.code(), Some(0));

        let stderr = String::from_utf8_lossy(&result.stderr);
        let lines: Vec<_> = stderr.lines().filter(|line| !line.is_empty()).collect();
        assert_eq!(lines.len(), 1);
        let value: serde_json::Value =
            serde_json::from_str(lines.first().expect("json line")).expect("json line");
        assert_eq!(
            value.get("code").and_then(serde_json::Value::as_str),
            Some("GB009")
        );
        assert_eq!(
            value.get("severity").and_then(serde_json::Value::as_str),
            Some("warning")
        );
        assert_eq!(
            value.get("path").and_then(serde_json::Value::as_str),
            Some("SUMMARY.md")
        );
        assert_eq!(
            value.get("line").and_then(serde_json::Value::as_u64),
            Some(3)
        );
        assert!(
            value
                .get("message")
                .and_then(serde_json::Value::as_str)
                .is_some()
        );
    }

    #[test]
    fn crlf_and_tabs_are_accepted() {
        let book = Book::new(&[("a.md", "# A\n"), ("b.md", "# B\n")]);
        fs::write(
            book.path().join("SUMMARY.md"),
            "# Book\r\n* [A](a.md)\r\n\t* [B](b.md)\r\n",
        )
        .expect("write summary");
        let output = book.out().join("toc.json");

        let result = run_nav(book.path(), "SUMMARY.md", &output, &[]);
        assert_eq!(result.status.code(), Some(0));
        let document = read_document(&output);
        let item = document
            .groups
            .first()
            .expect("首个分组")
            .items
            .first()
            .expect("首个条目");
        assert_eq!(item.children.as_ref().map(Vec::len), Some(1));
    }

    #[test]
    fn default_output_name_uses_book_and_lang() {
        let book = Book::new(&[("a.md", "# A\n")]);
        fs::write(book.path().join("SUMMARY.md"), "* [A](a.md)\n").expect("write summary");

        let result = bin()
            .arg("nav")
            .arg("--source")
            .arg(book.path())
            .arg("--book")
            .arg("demo")
            .arg("--lang")
            .arg("zh")
            .arg("--output")
            .arg(book.out().join("toc.doc.demo.zh.json"))
            .output()
            .expect("run");
        assert_eq!(result.status.code(), Some(0));
        assert!(book.out().join("toc.doc.demo.zh.json").is_file());
    }

    #[test]
    fn freebsd_book_matches_expected_counts() {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../freebsd-ask-src");
        if !source.join("SUMMARY.md").is_file() {
            eprintln!(
                "skipping FreeBSD book check: {} has no SUMMARY.md",
                source.display()
            );
            return;
        }

        let output_dir = tempdir().expect("tempdir");
        let output = output_dir.path().join("toc.doc.freebsd.json");
        let result = bin()
            .arg("nav")
            .arg("--source")
            .arg(&source)
            .arg("--summary")
            .arg("SUMMARY.md")
            .arg("--book")
            .arg("freebsd")
            .arg("--output")
            .arg(&output)
            .output()
            .expect("run");

        assert_eq!(
            result.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );

        let document = read_document(&output);
        let stats = stats(&document);
        assert_eq!(stats.pages, 253, "content pages");
        assert_eq!(stats.indexes, 1, "section indexes (README → _index.md)");
        assert_eq!(stats.group_items, 47, "chapter groups");

        let first_group = document.groups.first().expect("首个分组");
        assert_eq!(first_group.title, "Table of contents");
        let summary_text = fs::read_to_string(source.join("SUMMARY.md")).expect("read SUMMARY.md");
        let expected_groups: Vec<&str> = summary_text
            .lines()
            .filter_map(|line| line.strip_prefix("## "))
            .map(str::trim)
            .collect();
        let actual_groups: Vec<&str> = first_group
            .items
            .iter()
            .filter(|item| item.path.is_none() && item.href.is_none() && item.children.is_some())
            .map(|item| item.title.as_str())
            .collect();
        assert_eq!(actual_groups, expected_groups, "chapter group titles/order");

        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(stdout.contains("pages: 253"), "stdout: {stdout}");
        assert!(stdout.contains("section indexes: 1"), "stdout: {stdout}");
        assert!(stdout.contains("groups: 47"), "stdout: {stdout}");
        assert!(
            stdout.contains("diagnostics: 0 errors, 1 warnings"),
            "stdout: {stdout}"
        );
        assert!(stdout.contains("by code: GB009=1"), "stdout: {stdout}");
    }
}
