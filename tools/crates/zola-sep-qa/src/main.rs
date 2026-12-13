#![forbid(unsafe_code)]

//! Theme fixture acceptance: build small sites with Zola and assert on the
//! generated HTML.
//!
//! This is the Rust port of `bin/test-theme.ts`. The assertions are the same
//! ones the Bun version made, so the behaviour guarded by the test suite does
//! not change when the toolchain moves off Node and Bun.
//!
//! Every fixture lives in `.cache/theme-tests/` (git-ignored) and is rebuilt
//! from scratch on each run. The Zola binary comes from `ZOLA`, the `PATH`, or
//! `../tools/zola.exe` next to the repository.

mod converter_fixtures;
mod theme_fixtures;

use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Parser;

/// A finished process run.
pub struct Outcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Shared state of one acceptance run.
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
    pub fn write(&self, site: &str, rel: &str, text: &str) {
        let file = self.work.join(site).join(rel);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).expect("create fixture directory");
        }
        std::fs::write(&file, text).expect("write fixture file");
    }

    /// Read a file below the fixture directory of `site`.
    pub fn read(&self, site: &str, rel: &str) -> String {
        std::fs::read_to_string(self.work.join(site).join(rel)).unwrap_or_default()
    }

    /// `true` when the file exists below the fixture directory of `site`.
    pub fn exists(&self, site: &str, rel: &str) -> bool {
        self.work.join(site).join(rel).exists()
    }

    /// Link the theme into the fixture so Zola picks it up.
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
    pub fn build_quiet(&self, site: &str) -> Outcome {
        let dir = self.work.join(site);
        self.run(
            self.zola.to_string_lossy().as_ref(),
            &["build", "--force"],
            &dir,
        )
    }

    /// Read a generated page; an empty string when it does not exist.
    pub fn page(&self, site: &str, rel: &str) -> String {
        let file = self.work.join(site).join("public").join(rel);
        std::fs::read_to_string(file).unwrap_or_default()
    }

    /// Record one assertion.
    pub fn check(&mut self, name: &str, ok: bool, detail: &str) {
        if ok {
            self.passed += 1;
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
pub fn sidebar_nav(html: &str) -> String {
    let start = match html.find("id=\"VPSidebarNav\"") {
        Some(start) => start,
        None => return String::new(),
    };
    let end = html[start..].find("</nav>").map(|offset| start + offset);
    match end {
        Some(end) => html[start..end].to_string(),
        None => html[start..].to_string(),
    }
}

/// Number of non-overlapping occurrences of `needle` in `text`.
pub fn count(text: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    text.matches(needle).count()
}

/// Locate the Zola binary: `ZOLA`, the `PATH`, then `../tools/zola.exe`.
fn find_zola(root: &Path) -> PathBuf {
    if let Ok(explicit) = std::env::var("ZOLA") {
        return PathBuf::from(explicit);
    }
    let sibling = root
        .parent()
        .map(|parent| parent.join("tools").join("zola.exe"));
    if let Some(candidate) = sibling {
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from("zola")
}

/// Repository root: the directory that holds `theme.toml` and `tools/`.
fn find_root(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(root) = explicit {
        return root;
    }
    let mut current = std::env::current_dir().expect("current directory");
    loop {
        if current.join("theme.toml").is_file() && current.join("tools").is_dir() {
            return current;
        }
        if !current.pop() {
            break;
        }
    }
    std::env::current_dir().expect("current directory")
}

fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse();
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
        println!("\nAll theme tests passed ({} assertions)", harness.passed);
        return Ok(());
    }
    println!(
        "\n{} of {} assertions failed:",
        harness.failures.len(),
        harness.passed + harness.failures.len()
    );
    for failure in &harness.failures {
        println!("  - {failure}");
    }
    std::process::exit(1);
}

#[derive(clap::Parser)]
struct Arguments {
    /// 仓库根目录；默认自当前目录向上查找含 theme.toml 的目录。
    #[arg(long)]
    root: Option<PathBuf>,
}
