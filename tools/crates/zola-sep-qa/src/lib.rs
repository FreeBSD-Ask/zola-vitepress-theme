#![forbid(unsafe_code)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "重复版本来自上游传递依赖，已在 tools/deny.toml skip 登记"
)]

//! Theme fixture acceptance: build small sites with Zola and assert on the
//! generated HTML.
//!
//! This is the Rust port of `bin/test-theme.ts`. The assertions are the same
//! ones the Bun version made, so the behaviour guarded by the test suite does
//! not change when the toolchain moves off Node and Bun.
//!
//! Every fixture lives in `.cache/theme-tests/` (git-ignored) and is rebuilt
//! from scratch on each run; a fully passing run removes the directory again
//! (a failing run keeps it for inspection). The Zola binary comes from
//! `ZOLA`, the `PATH`, or `../tools/zola.exe` next to the repository.
//!
//! The harness and the two fixture suites live in this library so unit tests
//! can cover them; `main.rs` is only the command-line entry point.

pub mod converter_fixtures;
pub mod theme_fixtures;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// A finished process run.
#[derive(Debug)]
pub struct Outcome {
    /// Process exit code, or `-1` when the process was terminated by a signal.
    pub code: i32,
    /// Captured standard output (lossy UTF-8).
    pub stdout: String,
    /// Captured standard error (lossy UTF-8).
    pub stderr: String,
}

/// Shared state of one acceptance run.
#[derive(Debug)]
pub struct Harness {
    /// Repository root (the theme checkout).
    pub root: PathBuf,
    /// Scratch directory for the generated fixtures.
    pub work: PathBuf,
    /// Zola binary used to build the fixtures.
    pub zola: PathBuf,
    /// Name of the assertions that failed.
    pub failures: Vec<String>,
    /// Number of assertions that passed.
    pub passed: usize,
}

impl Harness {
    /// Write a file below the fixture directory of `site`.
    ///
    /// # Panics
    ///
    /// Panics when the fixture directory or file cannot be created.
    #[expect(
        clippy::expect_used,
        reason = "验收夹具：写入夹具失败属于环境错误，应立即指出具体步骤"
    )]
    pub fn write(&self, site: &str, rel: &str, text: &str) {
        let file = self.work.join(site).join(rel);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).expect("create fixture directory");
        }
        std::fs::write(&file, text).expect("write fixture file");
    }

    /// Read a file below the fixture directory of `site`.
    #[must_use]
    pub fn read(&self, site: &str, rel: &str) -> String {
        std::fs::read_to_string(self.work.join(site).join(rel)).unwrap_or_default()
    }

    /// `true` when the file exists below the fixture directory of `site`.
    #[must_use]
    pub fn exists(&self, site: &str, rel: &str) -> bool {
        self.work.join(site).join(rel).exists()
    }

    /// Link the theme into the fixture so Zola picks it up.
    ///
    /// # Panics
    ///
    /// Panics when the themes directory or the link cannot be created.
    #[expect(
        clippy::expect_used,
        reason = "验收夹具：创建主题链接失败属于环境错误，应立即中止并保留现场"
    )]
    pub fn link_theme(&self, site: &str) {
        let dir = self.work.join(site).join("themes");
        std::fs::create_dir_all(&dir).expect("create themes directory");
        let link = dir.join("zola-vitepress-theme");
        if link.exists() {
            return;
        }
        #[cfg(windows)]
        {
            // A junction needs no elevated privileges; a symlink would.
            let status = Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&self.root)
                .status()
                .expect("run mklink");
            assert!(status.success(), "mklink /J failed for {}", link.display());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&self.root, &link).expect("link theme");
        }
    }

    /// Run a command inside `cwd`.
    ///
    /// # Panics
    ///
    /// Panics when the command cannot be spawned.
    #[expect(
        clippy::panic,
        reason = "验收夹具：无法启动被测命令属于环境错误，需立即中止并给出程序名"
    )]
    #[must_use]
    pub fn run(&self, program: &str, args: &[&str], cwd: &Path) -> Outcome {
        let output = Command::new(program)
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap_or_else(|error| panic!("run {program}: {error}"));
        Outcome {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }

    /// Build the fixture site with Zola.
    pub fn build(&mut self, site: &str) {
        let dir = self.work.join(site);
        let outcome = self.run(
            self.zola.to_string_lossy().as_ref(),
            &["build", "--force"],
            &dir,
        );
        self.check(
            &format!("build {site}"),
            outcome.code == 0,
            outcome.stderr.trim(),
        );
    }

    /// Build a fixture site without recording the build as an assertion.
    #[must_use]
    pub fn build_quiet(&self, site: &str) -> Outcome {
        let dir = self.work.join(site);
        self.run(
            self.zola.to_string_lossy().as_ref(),
            &["build", "--force"],
            &dir,
        )
    }

    /// Read a generated page; an empty string when it does not exist.
    #[must_use]
    pub fn page(&self, site: &str, rel: &str) -> String {
        let file = self.work.join(site).join("public").join(rel);
        std::fs::read_to_string(file).unwrap_or_default()
    }

    /// Record one assertion.
    #[expect(clippy::print_stdout, reason = "CLI 验收结果逐条输出")]
    pub fn check(&mut self, name: &str, ok: bool, detail: &str) {
        if ok {
            self.passed = self.passed.saturating_add(1);
            println!("ok   {name}");
        } else {
            let message = if detail.is_empty() {
                name.to_string()
            } else {
                format!("{name}: {detail}")
            };
            println!("FAIL {message}");
            self.failures.push(message);
        }
    }

    /// Record one assertion that carries a detail message on failure.
    pub fn check_with(&mut self, name: &str, ok: bool, detail: &str, hint: &str) {
        let detail = if ok || hint.is_empty() {
            detail.to_string()
        } else {
            format!("{detail}（{hint}）")
        };
        self.check(name, ok, &detail);
    }
}

/// Only the `<nav>` part of the sidebar: the pager, the navigation bar and the
/// footer live outside it and would disturb the link counts.
///
/// `minify_html` 会把 `id="VPSidebarNav"` 压缩成 `id=VPSidebarNav`，所以定位
/// 标记时同时接受两种形态。
#[must_use]
pub fn sidebar_nav(html: &str) -> String {
    const PATTERN: &str = r#"id=(?:"VPSidebarNav"|VPSidebarNav)"#;
    let Ok(re) = regex::Regex::new(PATTERN) else {
        return String::new();
    };
    let Some(found) = re.find(html) else {
        return String::new();
    };
    let tail = html.get(found.start()..).unwrap_or("");
    let body = tail.split_once("</nav>").map_or(tail, |(before, _)| before);
    body.to_string()
}

/// Compile a fixture regex from a static pattern.
#[expect(
    clippy::expect_used,
    reason = "静态正则字面量固定有效，编译期无法表达校验"
)]
pub(crate) fn static_regex(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).expect("静态正则必然有效")
}

/// Number of non-overlapping occurrences of `needle` in `text`.
#[must_use]
pub fn count(text: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    text.matches(needle).count()
}

/// 统计 HTML 里属性 `name` 出现的次数，兼容 `minify_html` 与未压缩两种产物。
///
/// Zola 的 `minify_html = true`（本仓库默认，见 `zola.toml` 与多书构建器的
/// `minify_html`）会**去掉可省的属性引号**并重排属性顺序，于是
/// `aria-current="page"` 变成 `aria-current=page`、`href="…"` 变成 `href=…`。
/// 断言若只匹配带引号的字面量，在压缩产物上必然为 0 次命中，与代码是否正确
/// 无关。这里按「属性名 + 值」两段匹配：值可带引号，也可无引号，因此压缩前后
/// 结果一致。
///
/// 只匹配属性名边界（前面是空白），避免把 `data-aria-current="x"` 算进来。
#[must_use]
pub fn count_attr(html: &str, name: &str, value: &str) -> usize {
    if name.is_empty() || value.is_empty() {
        return 0;
    }
    let pattern = format!(
        r#"\s{}\s*=\s*(?:"{v}"|'{v}'|{v}(?:\s|>|/))"#,
        regex::escape(name),
        v = regex::escape(value)
    );
    match regex::Regex::new(&pattern) {
        Ok(re) => re.find_iter(html).count(),
        Err(_) => 0,
    }
}

/// 判断 HTML 里是否存在属性 `name`（不论值有无引号）。
#[must_use]
pub fn has_attr(html: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let pattern = format!(r"\s{}\s*=", regex::escape(name));
    match regex::Regex::new(&pattern) {
        Ok(re) => re.is_match(html),
        Err(_) => false,
    }
}

/// Locate the Zola binary: `ZOLA`, the `PATH`, then `../tools/zola.exe`.
#[must_use]
pub fn find_zola(root: &Path) -> PathBuf {
    find_zola_with(root, std::env::var("ZOLA").ok())
}

/// [`find_zola`] with the environment value injected (testable without
/// mutating process-wide state).
#[must_use]
pub fn find_zola_with(root: &Path, explicit: Option<String>) -> PathBuf {
    if let Some(explicit) = explicit {
        return PathBuf::from(explicit);
    }
    let sibling = root
        .parent()
        .map(|parent| parent.join("tools").join("zola.exe"));
    if let Some(candidate) = sibling
        && candidate.exists()
    {
        return candidate;
    }
    PathBuf::from("zola")
}

/// Repository root: the directory that holds `theme.toml` and `tools/`.
#[must_use]
pub fn find_root(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(root) = explicit {
        return root;
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    discover_root(&cwd)
}

/// Walk up from `start` to the nearest directory holding `theme.toml` and a
/// `tools/` directory; returns `start` itself when none is found.
#[must_use]
pub fn discover_root(start: &Path) -> PathBuf {
    let mut current = start.to_path_buf();
    loop {
        if current.join("theme.toml").is_file() && current.join("tools").is_dir() {
            return current;
        }
        if !current.pop() {
            break;
        }
    }
    start.to_path_buf()
}

/// Command-line arguments of the QA binary.
#[derive(Debug, clap::Parser)]
pub struct Arguments {
    /// 仓库根目录；默认自当前目录向上查找含 theme.toml 的目录。
    #[arg(long)]
    pub root: Option<PathBuf>,
}

/// Run the full fixture acceptance suite and return the process exit code.
///
/// # Errors
///
/// Returns an error when the fixture working directory cannot be prepared or
/// when fixture files cannot be written.
#[expect(
    clippy::print_stderr,
    clippy::print_stdout,
    reason = "CLI 验收摘要与失败明细输出"
)]
pub fn run(arguments: Arguments) -> anyhow::Result<ExitCode> {
    let root = find_root(arguments.root);
    let work = root.join(".cache").join("theme-tests");
    if work.exists() {
        std::fs::remove_dir_all(&work)?;
    }
    std::fs::create_dir_all(&work)?;

    let mut harness = Harness {
        zola: find_zola(&root),
        root,
        work,
        failures: Vec::new(),
        passed: 0,
    };

    theme_fixtures::run(&mut harness);
    converter_fixtures::run(&mut harness);

    if harness.failures.is_empty() {
        // 全部断言通过后清理 fixture 目录（单次运行约 400 MiB）：下次运行本来就会
        // 整体重建；失败时保留现场以便排查（目录位置会打印在失败摘要之前）。
        let work = harness.work.clone();
        match std::fs::remove_dir_all(&work) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => eprintln!("warning: 无法清理 fixture 目录 {}: {error}", work.display()),
        }
        println!("\nAll theme tests passed ({} assertions)", harness.passed);
        return Ok(ExitCode::SUCCESS);
    }
    println!(
        "\n{} of {} assertions failed:",
        harness.failures.len(),
        harness.passed.saturating_add(harness.failures.len())
    );
    for failure in &harness.failures {
        println!("  - {failure}");
    }
    println!("fixture 目录保留供排查：{}", harness.work.display());
    Ok(ExitCode::from(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_counts_non_overlapping_matches() {
        assert_eq!(count("aaaa", "aa"), 2);
        assert_eq!(count("abc", ""), 0);
        assert_eq!(count("", "x"), 0);
        assert_eq!(count("one two one", "one"), 2);
    }

    #[test]
    fn sidebar_nav_extracts_only_the_nav_element() {
        let html = "<div>before</div><nav id=\"VPSidebarNav\"><ul><li>a</li></ul></nav><footer>after</footer>";
        assert_eq!(sidebar_nav(html), "id=\"VPSidebarNav\"><ul><li>a</li></ul>");
        assert_eq!(sidebar_nav("<p>no nav</p>"), "");
        assert_eq!(
            sidebar_nav("<nav id=\"VPSidebarNav\">unclosed"),
            "id=\"VPSidebarNav\">unclosed"
        );
    }

    #[test]
    fn count_attr_matches_quoted_and_minified_attributes() {
        // 未压缩产物：属性值带引号。
        let pretty = r#"<a aria-current="page" href="https://x/y/edit">a</a>"#;
        assert_eq!(count_attr(pretty, "aria-current", "page"), 1);
        assert_eq!(count_attr(pretty, "href", "https://x/y/edit"), 1);
        // minify_html 产物：引号被省掉，属性顺序也可能变。
        let minified = "<a href=https://x/y/edit aria-current=page>a</a>";
        assert_eq!(count_attr(minified, "aria-current", "page"), 1);
        assert_eq!(count_attr(minified, "href", "https://x/y/edit"), 1);
        // 值必须整体匹配：前缀相同的更长值不算。
        assert_eq!(count_attr(pretty, "href", "https://x"), 0);
        // 属性名必须边界匹配：`data-aria-current` 不是 `aria-current`。
        assert_eq!(
            count_attr(
                r#"<b data-aria-current="page">b</b>"#,
                "aria-current",
                "page"
            ),
            0
        );
        // 空参数不误报。
        assert_eq!(count_attr(pretty, "", "page"), 0);
        assert_eq!(count_attr(pretty, "href", ""), 0);
    }

    #[test]
    fn has_attr_accepts_both_quoting_styles() {
        assert!(has_attr(r#"<i class="breadcrumb-static">i</i>"#, "class"));
        assert!(has_attr("<i class=breadcrumb-static>i</i>", "class"));
        assert!(!has_attr("<i id=x>i</i>", "class"));
        assert!(!has_attr("<i class=x>i</i>", ""));
    }

    #[test]
    fn harness_records_checks_and_reads_files() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mut harness = Harness {
            root: temp.path().to_path_buf(),
            work: temp.path().join("work"),
            zola: PathBuf::from("zola"),
            failures: Vec::new(),
            passed: 0,
        };
        std::fs::create_dir_all(&harness.work).expect("mkdir");
        harness.write("site", "content/page.md", "# Hi\n");
        assert_eq!(harness.read("site", "content/page.md"), "# Hi\n");
        assert!(harness.exists("site", "content/page.md"));
        assert!(!harness.exists("site", "missing.md"));
        assert_eq!(harness.read("site", "missing.md"), "");
        assert_eq!(harness.page("site", "index.html"), "");
        harness.check("passes", true, "");
        harness.check("fails", false, "detail");
        assert_eq!(harness.passed, 1);
        assert_eq!(harness.failures, vec!["fails: detail".to_string()]);
        // check_with only appends the hint on failure.
        harness.check_with("ok", true, "d", "hint");
        harness.check_with("bad", false, "d", "hint");
        assert_eq!(harness.passed, 2);
        assert_eq!(
            harness.failures.last().map(String::as_str),
            Some("bad: d（hint）")
        );
    }

    #[test]
    fn discover_root_walks_up_to_theme_and_tools() {
        let temp = tempfile::tempdir().expect("tempdir");
        std::fs::write(temp.path().join("theme.toml"), "name = \"x\"\n").expect("theme");
        std::fs::create_dir_all(temp.path().join("tools")).expect("tools");
        let nested = temp.path().join("a").join("b");
        std::fs::create_dir_all(&nested).expect("nested");
        assert_eq!(discover_root(&nested), temp.path().to_path_buf());
        // Without both markers it returns the starting directory.
        let other = tempfile::tempdir().expect("other");
        assert_eq!(discover_root(other.path()), other.path().to_path_buf());
        // `find_root(Some(...))` passes an explicit root through unchanged.
        assert_eq!(
            find_root(Some(other.path().to_path_buf())),
            other.path().to_path_buf()
        );
    }

    #[test]
    fn find_zola_prefers_explicit_then_sibling_then_path() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = temp.path().join("repo");
        std::fs::create_dir_all(&repo).expect("repo");
        assert_eq!(
            find_zola_with(&repo, Some("CUSTOM".to_string())),
            PathBuf::from("CUSTOM")
        );
        let sibling_tools = temp.path().join("tools");
        std::fs::create_dir_all(&sibling_tools).expect("tools");
        let sibling = sibling_tools.join("zola.exe");
        std::fs::write(&sibling, b"stub").expect("write");
        assert_eq!(find_zola_with(&repo, None), sibling);
        let other_parent = temp.path().join("other");
        let bare = other_parent.join("bare");
        std::fs::create_dir_all(&bare).expect("bare");
        assert_eq!(find_zola_with(&bare, None), PathBuf::from("zola"));
    }

    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Arguments::command().debug_assert();
    }
}
