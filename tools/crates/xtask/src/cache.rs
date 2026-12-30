#![forbid(unsafe_code)]

//! 构建缓存预算检查与安全清理。
//!
//! 目标：给 `tools/target` 的膨胀设可验收的上限，并提供默认 dry-run、显式
//! `--apply` 才删除的清理动作；清理默认范围是 `dev` 与 `llvm-cov-target`，
//! `release` 只在显式 `--profile release|all` 时纳入，当前正在运行的
//! `xtask` 可执行文件所在目录永不允许被删除。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::paths::Repo;

const BUDGET_REL: &str = "cache-budget.toml";
const TARGET_REL: &str = "tools/target";

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum CacheProfile {
    /// dev 与 llvm-cov-target（默认；不含 release）
    Default,
    Dev,
    Coverage,
    Release,
    All,
}

#[derive(Debug, Deserialize)]
struct BudgetFile {
    budget: Budget,
}

#[derive(Debug, Deserialize, Clone)]
pub struct Budget {
    pub total_mb: u64,
    pub dev_mb: u64,
    pub release_mb: u64,
    pub llvm_cov_mb: u64,
    pub max_binary_mb: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirSize {
    pub name: String,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub subject: String,
    pub measured_mb: u64,
    pub limit_mb: u64,
}

pub fn load_budget(path: &Path) -> Result<Budget> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("无法读取缓存预算文件: {}", path.display()))?;
    let parsed: BudgetFile = toml::from_str(&text)
        .with_context(|| format!("缓存预算 TOML 解析失败: {}", path.display()))?;
    Ok(parsed.budget)
}

/// 递归统计目录占用（不跟随符号链接，避免把链接目标算进来或死循环）。
pub fn dir_size(path: &Path) -> Result<(u64, u64)> {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries =
            fs::read_dir(&dir).with_context(|| format!("无法读取目录: {}", dir.display()))?;
        for entry in entries {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                bytes += meta.len();
                files += 1;
            }
        }
    }
    Ok((bytes, files))
}

fn mb(bytes: u64) -> u64 {
    bytes / (1024 * 1024)
}

/// 顶层目录占用与（路径, 字节数）大文件清单。
type ScanResult = (Vec<DirSize>, Vec<(String, u64)>);

/// 汇总 tools/target 顶层目录与 release/debug 下超过 `max_binary_mb` 的产物。
pub fn scan_target(target: &Path) -> Result<ScanResult> {
    let mut dirs = Vec::new();
    let mut big_binaries = Vec::new();
    if !target.is_dir() {
        return Ok((dirs, big_binaries));
    }
    for entry in fs::read_dir(target)? {
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        if meta.is_dir() && !meta.file_type().is_symlink() {
            let (bytes, files) = dir_size(&entry.path())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "release" || name == "debug" {
                collect_large_files(&entry.path(), &mut big_binaries)?;
            }
            dirs.push(DirSize { name, bytes, files });
        }
    }
    dirs.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
    big_binaries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok((dirs, big_binaries))
}

fn collect_large_files(dir: &Path, out: &mut Vec<(String, u64)>) -> Result<()> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current)? {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file()
                && meta.len() > 8 * 1024 * 1024
                && entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "exe" || ext.eq_ignore_ascii_case("pdb"))
            {
                out.push((entry.path().to_string_lossy().into_owned(), meta.len()));
            }
        }
    }
    Ok(())
}

/// 按预算计算违规项（dirs 仅含 tools/target 的子目录）。
pub fn evaluate(
    budget: &Budget,
    dirs: &[DirSize],
    big_binaries: &[(String, u64)],
) -> Vec<Violation> {
    let mut violations = Vec::new();
    let total: u64 = dirs.iter().map(|d| d.bytes).sum();
    if mb(total) > budget.total_mb {
        violations.push(Violation {
            subject: "tools/target 总占用".to_string(),
            measured_mb: mb(total),
            limit_mb: budget.total_mb,
        });
    }
    for dir in dirs {
        let limit = match dir.name.as_str() {
            "debug" => Some(budget.dev_mb),
            "release" => Some(budget.release_mb),
            "llvm-cov-target" => Some(budget.llvm_cov_mb),
            _ => None,
        };
        if let Some(limit) = limit
            && mb(dir.bytes) > limit
        {
            violations.push(Violation {
                subject: format!("tools/target/{}", dir.name),
                measured_mb: mb(dir.bytes),
                limit_mb: limit,
            });
        }
    }
    for (path, bytes) in big_binaries {
        if mb(*bytes) > budget.max_binary_mb {
            violations.push(Violation {
                subject: path.clone(),
                measured_mb: mb(*bytes),
                limit_mb: budget.max_binary_mb,
            });
        }
    }
    violations
}

/// 解析 profile 对应的待清理目录名（相对 tools/target 的顶层名）。
pub fn profiles_for(profile: CacheProfile) -> Vec<&'static str> {
    match profile {
        CacheProfile::Default | CacheProfile::Dev => vec!["debug", "llvm-cov-target", "tmp"],
        CacheProfile::Coverage => vec!["llvm-cov-target"],
        CacheProfile::Release => vec!["release"],
        CacheProfile::All => vec!["debug", "llvm-cov-target", "release", "tmp"],
    }
}

/// 当前可执行文件是否位于待删除目录内（在 Windows 上删除正在运行的 exe 会失败，
/// 在 Unix 上会留下已删除但仍占空间的 inode）。命中即拒绝删除。
pub fn current_exe_inside(dir: &Path, current_exe: &Path) -> bool {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let exe = current_exe
        .canonicalize()
        .unwrap_or_else(|_| current_exe.to_path_buf());
    exe.starts_with(&dir)
}

pub fn run(repo: &Repo, action: &super::CacheAction) -> Result<i32> {
    match action {
        super::CacheAction::Check => run_check(repo),
        super::CacheAction::Clean { profile, apply } => run_clean(repo, *profile, *apply),
    }
}

pub fn run_check(repo: &Repo) -> Result<i32> {
    let budget = load_budget(&repo.root().join("tools").join(BUDGET_REL))?;
    let target = repo.root().join(TARGET_REL);
    let (dirs, big) = scan_target(&target)?;
    let total: u64 = dirs.iter().map(|d| d.bytes).sum();
    println!(
        "cache budget ({}, total {:.1} MiB / limit {} MiB):",
        target.display(),
        total as f64 / (1024.0 * 1024.0),
        budget.total_mb
    );
    for dir in &dirs {
        println!(
            "  {:<18} {:>8.1} MiB  {:>6} files",
            dir.name,
            dir.bytes as f64 / (1024.0 * 1024.0),
            dir.files
        );
    }
    let violations = evaluate(&budget, &dirs, &big);
    for v in &violations {
        println!(
            "VIOLATION {}: {} MiB > limit {} MiB",
            v.subject, v.measured_mb, v.limit_mb
        );
    }
    Ok(if violations.is_empty() { 0 } else { 1 })
}

pub fn run_clean(repo: &Repo, profile: CacheProfile, apply: bool) -> Result<i32> {
    let target = repo.root().join(TARGET_REL);
    let exe = std::env::current_exe().ok();
    let mut planned: Vec<(PathBuf, u64, u64)> = Vec::new();
    for name in profiles_for(profile) {
        let dir = target.join(name);
        if !dir.is_dir() {
            continue;
        }
        if let Some(exe) = exe.as_deref()
            && current_exe_inside(&dir, exe)
        {
            bail!(
                "拒绝删除包含当前运行中 xtask 的目录: {}（请改用已安装的 release 版 xtask 或先 cargo clean 对应 profile）",
                dir.display()
            );
        }
        let (bytes, files) = dir_size(&dir)?;
        planned.push((dir, bytes, files));
    }
    if planned.is_empty() {
        println!("没有可清理的缓存目录（profile={profile:?}）");
        return Ok(0);
    }
    let total: u64 = planned.iter().map(|(_, b, _)| *b).sum();
    for (dir, bytes, files) in &planned {
        println!(
            "{} {:<48} {:>8.1} MiB  {:>6} files",
            if apply { "remove" } else { "would remove" },
            dir.display(),
            *bytes as f64 / (1024.0 * 1024.0),
            files
        );
    }
    println!(
        "total: {:.1} MiB（{}）",
        total as f64 / (1024.0 * 1024.0),
        if apply {
            "已清理"
        } else {
            "dry-run，加 --apply 才删除"
        }
    );
    if apply {
        for (dir, _, _) in &planned {
            fs::remove_dir_all(dir)
                .with_context(|| format!("删除缓存目录失败: {}", dir.display()))?;
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget() -> Budget {
        Budget {
            total_mb: 100,
            dev_mb: 60,
            release_mb: 50,
            llvm_cov_mb: 20,
            max_binary_mb: 8,
        }
    }

    fn dir(name: &str, mb: u64) -> DirSize {
        DirSize {
            name: name.to_string(),
            bytes: mb * 1024 * 1024,
            files: 1,
        }
    }

    #[test]
    fn budget_flags_total_and_per_profile_and_binary() {
        let dirs = vec![dir("debug", 70), dir("llvm-cov-target", 40)];
        let big = vec![(
            "tools/target/release/xtask.exe".to_string(),
            9 * 1024 * 1024,
        )];
        let violations = evaluate(&budget(), &dirs, &big);
        let subjects: Vec<_> = violations.iter().map(|v| v.subject.as_str()).collect();
        assert!(subjects.iter().any(|s| s.contains("总占用")));
        assert!(subjects.iter().any(|s| s.ends_with("debug")));
        assert!(subjects.iter().any(|s| s.ends_with("llvm-cov-target")));
        assert!(subjects.iter().any(|s| s.ends_with("xtask.exe")));
    }

    #[test]
    fn budget_passes_under_limits() {
        let dirs = vec![dir("debug", 10), dir("release", 5)];
        assert!(evaluate(&budget(), &dirs, &[]).is_empty());
    }

    #[test]
    fn profiles_default_excludes_release() {
        let def = profiles_for(CacheProfile::Default);
        assert!(def.contains(&"debug"));
        assert!(def.contains(&"llvm-cov-target"));
        assert!(!def.contains(&"release"));
        assert!(profiles_for(CacheProfile::All).contains(&"release"));
    }

    #[test]
    fn current_exe_protection_matches_inside_only() {
        let temp = tempfile::tempdir().expect("tempdir");
        let dir = temp.path().join("debug");
        fs::create_dir_all(&dir).expect("mkdir");
        let inside = dir.join("xtask.exe");
        fs::write(&inside, b"x").expect("write");
        let outside = temp.path().join("release").join("xtask.exe");
        fs::create_dir_all(outside.parent().unwrap()).expect("mkdir");
        fs::write(&outside, b"x").expect("write");
        assert!(current_exe_inside(&dir, &inside));
        assert!(!current_exe_inside(&dir, &outside));
    }

    #[test]
    fn dir_size_counts_files_without_following_symlinks() {
        let temp = tempfile::tempdir().expect("tempdir");
        fs::create_dir_all(temp.path().join("a/b")).expect("mkdir");
        fs::write(temp.path().join("a/b/f.bin"), vec![0u8; 1024]).expect("write");
        let (bytes, files) = dir_size(temp.path()).expect("size");
        assert_eq!(files, 1);
        assert!(bytes >= 1024);
    }

    #[test]
    fn scan_target_reports_dirs_and_large_executables() {
        let temp = tempfile::tempdir().expect("tempdir");
        let target = temp.path();
        for dir in ["debug", "release", "llvm-cov-target"] {
            std::fs::create_dir_all(target.join(dir)).expect("mkdir");
        }
        std::fs::write(target.join("debug/small.o"), vec![0u8; 2048]).expect("write");
        std::fs::write(target.join("release/big.exe"), vec![0u8; 9 * 1024 * 1024]).expect("write");
        std::fs::write(target.join("llvm-cov-target/prof.raw"), b"x").expect("write");

        let (dirs, big) = scan_target(target).expect("scan");
        let names: Vec<&str> = dirs.iter().map(|d| d.name.as_str()).collect();
        assert!(names.contains(&"debug"));
        assert!(names.contains(&"release"));
        assert!(names.contains(&"llvm-cov-target"));
        assert!(big.iter().any(|(path, _)| path.ends_with("big.exe")));
    }

    #[test]
    fn scan_target_of_missing_directory_is_empty() {
        let temp = tempfile::tempdir().expect("tempdir");
        let (dirs, big) = scan_target(&temp.path().join("nope")).expect("scan");
        assert!(dirs.is_empty() && big.is_empty());
    }

    #[test]
    fn run_check_fails_over_budget_and_run_clean_is_dry_run_by_default() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = crate::paths::Repo::at(temp.path());
        std::fs::create_dir_all(repo.root().join("tools/target/debug")).expect("mkdir");
        std::fs::write(
            repo.root().join("tools/cache-budget.toml"),
            "[budget]\ntotal_mb = 1\ndev_mb = 1\nrelease_mb = 1\nllvm_cov_mb = 1\nmax_binary_mb = 1\n",
        )
        .expect("budget");
        std::fs::write(
            repo.root().join("tools/target/debug/blob.bin"),
            vec![0u8; 2 * 1024 * 1024],
        )
        .expect("blob");

        let code = run_check(&repo).expect("check");
        assert_eq!(code, 1);

        run_clean(&repo, CacheProfile::Dev, false).expect("dry-run");
        assert!(repo.root().join("tools/target/debug/blob.bin").exists());

        run_clean(&repo, CacheProfile::Release, false).expect("release dry-run");
        assert!(repo.root().join("tools/target/debug/blob.bin").exists());

        run_clean(&repo, CacheProfile::Coverage, false).expect("coverage dry-run");
        assert!(repo.root().join("tools/target/debug/blob.bin").exists());
    }

    #[test]
    fn run_clean_apply_removes_dev_directory() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = crate::paths::Repo::at(temp.path());
        std::fs::create_dir_all(repo.root().join("tools/target/debug")).expect("mkdir");
        let blob = repo.root().join("tools/target/debug/blob.bin");
        std::fs::write(&blob, vec![0u8; 1024]).expect("blob");
        run_clean(&repo, CacheProfile::Dev, true).expect("clean");
        assert!(!blob.exists());
        // Cleaning again on an empty/missing target is a no-op.
        run_clean(&repo, CacheProfile::Dev, true).expect("clean again");
    }

    #[test]
    fn load_budget_reports_missing_file() {
        let temp = tempfile::tempdir().expect("tempdir");
        assert!(load_budget(&temp.path().join("missing.toml")).is_err());
    }

    #[test]
    fn budget_toml_parses() {
        let temp = tempfile::tempdir().expect("tempdir");
        let p = temp.path().join("b.toml");
        fs::write(
            &p,
            "[budget]\ntotal_mb = 1\ndev_mb = 1\nrelease_mb = 1\nllvm_cov_mb = 1\nmax_binary_mb = 1\n",
        )
        .expect("write");
        let parsed = load_budget(&p).expect("parse");
        assert_eq!(parsed.total_mb, 1);
    }
}
