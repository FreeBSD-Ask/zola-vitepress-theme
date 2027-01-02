#![forbid(unsafe_code)]

//! 构建缓存预算检查与安全清理。
//!
//! 目标：给 `tools/target`（或 `CARGO_TARGET_DIR` 指向的目录）的膨胀设可验收
//! 的上限，并提供默认 dry-run、显式 `--apply` 才删除的清理动作。
//!
//! 清理分两个范围：
//!
//! * `--scope target`（默认）：`--profile` 选中的 Cargo 产物目录；默认范围是
//!   `dev` 与 `llvm-cov-target`，`release` 只在显式 `--profile release|all`
//!   时纳入；当前正在运行的 `xtask` 可执行文件所在目录永不允许被删除。
//! * `--scope work`：可重建的工作区产物（`.cache/theme-tests`、`.cache/e2e-site`、
//!   `public`、`.local`、`node_modules` 与仓库内任意层级的 `.mimosa` 状态目录）。
//! * `--scope all`：两者都清理。
//!
//! 预算判定用字节比较（避免 MiB 整数截断在边界处漏判）；`max_binary_mb`
//! 只检查 `release` 产物——`dev`/`test` 的二进制天然更大，且 lto/strip 只作用于
//! release，把 debug 二进制计入会制造假阳性。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::paths::Repo;

const BUDGET_REL: &str = "cache-budget.toml";
const TARGET_REL: &str = "tools/target";
const MIB: u64 = 1024 * 1024;

/// `--profile`：Cargo 产物目录的清理/检查范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum CacheProfile {
    /// dev 与 llvm-cov-target（默认；不含 release）
    Default,
    Dev,
    Coverage,
    Release,
    All,
}

/// `--scope`：清理范围（预算检查始终针对 Cargo target 目录）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum CacheScope {
    /// 只清理 Cargo target 目录（默认）
    Target,
    /// 只清理可重建的工作区产物（.cache/theme-tests、.cache/e2e-site、public、
    /// .`local、node_modules` 与 .mimosa 状态目录）
    Work,
    /// 两者都清理
    All,
}

#[derive(Debug, Deserialize)]
struct BudgetFile {
    budget: Budget,
}

#[derive(Debug, Deserialize, Clone)]
pub(crate) struct Budget {
    /// `cache-budget.toml` 的 `total_mb`。
    #[serde(rename = "total_mb")]
    pub total: u64,
    /// `cache-budget.toml` 的 `dev_mb`。
    #[serde(rename = "dev_mb")]
    pub dev: u64,
    /// `cache-budget.toml` 的 `release_mb`。
    #[serde(rename = "release_mb")]
    pub release: u64,
    /// `cache-budget.toml` 的 `llvm_cov_mb`。
    #[serde(rename = "llvm_cov_mb")]
    pub llvm_cov: u64,
    /// `cache-budget.toml` 的 `max_binary_mb`。
    #[serde(rename = "max_binary_mb")]
    pub max_binary: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DirSize {
    pub name: String,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Violation {
    pub subject: String,
    pub measured_mb: u64,
    pub limit_mb: u64,
}

pub(crate) fn load_budget(path: &Path) -> Result<Budget> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("无法读取缓存预算文件: {}", path.display()))?;
    let parsed: BudgetFile = toml::from_str(&text)
        .with_context(|| format!("缓存预算 TOML 解析失败: {}", path.display()))?;
    Ok(parsed.budget)
}

/// 递归统计目录占用（不跟随符号链接，避免把链接目标算进来或死循环）。
pub(crate) fn dir_size(path: &Path) -> Result<(u64, u64)> {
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
                bytes = bytes.saturating_add(meta.len());
                files = files.saturating_add(1);
            }
        }
    }
    Ok((bytes, files))
}

/// 向上取整到 MiB，仅用于展示与 `Violation` 字段；判定本身按字节比较。
fn mb_ceil(bytes: u64) -> u64 {
    bytes.div_ceil(MIB)
}

fn exceeds(bytes: u64, limit_mb: u64) -> bool {
    bytes > limit_mb.saturating_mul(MIB)
}

/// 顶层目录占用与（路径, 字节数）大文件清单。
type ScanResult = (Vec<DirSize>, Vec<(String, u64)>);

/// 汇总 target 顶层目录与 release 下超过 `max_binary_mb` 的产物。
pub(crate) fn scan_target(target: &Path) -> Result<ScanResult> {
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
            // 只有 release 产物受 max_binary_mb 约束：lto/strip 只作用于该
            // profile；debug 二进制带行号表，天然更大。
            if name == "release" {
                collect_large_binaries(&entry.path(), &mut big_binaries)?;
            }
            dirs.push(DirSize { name, bytes, files });
        }
    }
    dirs.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
    big_binaries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok((dirs, big_binaries))
}

/// 是否为需要纳入单产物预算的可执行文件。
///
/// Windows 上是 `.exe`（以及意外残留的 `.pdb`：release 已 `strip = "debuginfo"`，
/// 出现大 `.pdb` 本身就是回归信号）；Unix 上是无扩展名且带可执行位的文件
/// （`.rlib`/`.rmeta`/`.d` 等库与中间文件有扩展名，不会被误判）。
fn is_release_binary(path: &Path, meta: &fs::Metadata) -> bool {
    if cfg!(windows) {
        return path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("pdb"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.extension().is_none() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = (path, meta);
        false
    }
}

fn collect_large_binaries(dir: &Path, out: &mut Vec<(String, u64)>) -> Result<()> {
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
                && meta.len() > 8 * MIB
                && is_release_binary(&entry.path(), &meta)
            {
                out.push((entry.path().to_string_lossy().into_owned(), meta.len()));
            }
        }
    }
    Ok(())
}

/// 按预算计算违规项（dirs 仅含 target 的子目录）。
pub(crate) fn evaluate(
    budget: &Budget,
    dirs: &[DirSize],
    big_binaries: &[(String, u64)],
) -> Vec<Violation> {
    let mut violations = Vec::new();
    let total: u64 = dirs.iter().map(|d| d.bytes).sum();
    if exceeds(total, budget.total) {
        violations.push(Violation {
            subject: "tools/target 总占用".to_string(),
            measured_mb: mb_ceil(total),
            limit_mb: budget.total,
        });
    }
    for dir in dirs {
        let limit = match dir.name.as_str() {
            "debug" => Some(budget.dev),
            "release" => Some(budget.release),
            "llvm-cov-target" => Some(budget.llvm_cov),
            _ => None,
        };
        if let Some(limit) = limit
            && exceeds(dir.bytes, limit)
        {
            violations.push(Violation {
                subject: format!("tools/target/{}", dir.name),
                measured_mb: mb_ceil(dir.bytes),
                limit_mb: limit,
            });
        }
    }
    for (path, bytes) in big_binaries {
        if exceeds(*bytes, budget.max_binary) {
            violations.push(Violation {
                subject: path.clone(),
                measured_mb: mb_ceil(*bytes),
                limit_mb: budget.max_binary,
            });
        }
    }
    violations
}

/// 解析 profile 对应的待清理目录名（相对 target 根的顶层名）。
pub(crate) fn profiles_for(profile: CacheProfile) -> Vec<&'static str> {
    match profile {
        CacheProfile::Default | CacheProfile::Dev => vec!["debug", "llvm-cov-target", "tmp"],
        CacheProfile::Coverage => vec!["llvm-cov-target"],
        CacheProfile::Release => vec!["release"],
        CacheProfile::All => vec!["debug", "llvm-cov-target", "release", "tmp"],
    }
}

/// 解析实际使用的 target 目录：`CARGO_TARGET_DIR` 优先，其次 `tools/target`。
///
/// 相对路径按 Cargo 的语义相对当前工作目录解析（绝对路径原样使用）。
pub(crate) fn resolve_target(repo: &Repo, override_dir: Option<&Path>) -> PathBuf {
    match override_dir {
        Some(dir) if !dir.as_os_str().is_empty() => {
            if dir.is_absolute() {
                dir.to_path_buf()
            } else {
                std::env::current_dir().map_or_else(|_| dir.to_path_buf(), |cwd| cwd.join(dir))
            }
        }
        _ => repo.join(TARGET_REL),
    }
}

/// 读取 `CARGO_TARGET_DIR` 并解析 target 目录。
pub(crate) fn target_dir(repo: &Repo) -> PathBuf {
    let from_env = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from);
    resolve_target(repo, from_env.as_deref())
}

/// 当前可执行文件是否位于待删除目录内（在 Windows 上删除正在运行的 exe 会失败，
/// 在 Unix 上会留下已删除但仍占空间的 inode）。命中即拒绝删除。
pub(crate) fn current_exe_inside(dir: &Path, current_exe: &Path) -> bool {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let exe = current_exe
        .canonicalize()
        .unwrap_or_else(|_| current_exe.to_path_buf());
    exe.starts_with(&dir)
}

/// `--scope work` 的固定清理项（相对仓库根）；不存在的会被跳过。
const WORK_DIRS: [&str; 5] = [
    ".cache/theme-tests",
    ".cache/e2e-site",
    "public",
    ".local",
    "node_modules",
];

/// 递归查找仓库内所有 `.mimosa` 状态目录（工具/编辑器钩子留下的、已被忽略的
/// 缓存），跳过 `.git`、依赖与构建产物目录。
pub(crate) fn find_mimosa_dirs(root: &Path) -> Vec<PathBuf> {
    let skip = [
        ".git",
        "node_modules",
        "target",
        ".cache",
        "public",
        "public-check",
        "demo",
        "tmp",
        "logs",
        "test-output",
    ];
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() || file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == ".mimosa" {
                out.push(entry.path());
                continue;
            }
            if skip.contains(&name.as_ref()) {
                continue;
            }
            stack.push(entry.path());
        }
    }
    out.sort();
    out
}

/// `--scope work` 的全部清理目标（存在的固定目录 + 全部 `.mimosa` 目录）。
pub(crate) fn work_targets(repo: &Repo) -> Vec<PathBuf> {
    let root = repo.root();
    let mut out: Vec<PathBuf> = WORK_DIRS
        .iter()
        .map(|rel| root.join(rel))
        .filter(|path| path.is_dir())
        .collect();
    out.extend(find_mimosa_dirs(root));
    out.sort();
    out.dedup();
    out
}

pub(crate) fn run(repo: &Repo, action: super::CacheAction) -> Result<i32> {
    match action {
        super::CacheAction::Check => run_check(repo),
        super::CacheAction::Clean {
            profile,
            scope,
            apply,
        } => run_clean(repo, profile, scope, apply),
    }
}

/// 以 MiB 显示字节数（保留一位小数），全程整数运算，避免浮点精度截断。
fn format_mib(bytes: u64) -> String {
    let mib = u128::from(MIB);
    let tenths = u128::from(bytes)
        .saturating_mul(10)
        .saturating_add(mib.div_euclid(2))
        .div_euclid(mib);
    format!("{}.{}", tenths.div_euclid(10), tenths.rem_euclid(10))
}

#[expect(clippy::print_stdout, reason = "CLI 正常输出")]
pub(crate) fn run_check(repo: &Repo) -> Result<i32> {
    let budget = load_budget(&repo.root().join("tools").join(BUDGET_REL))?;
    let target = target_dir(repo);
    let (dirs, big) = scan_target(&target)?;
    let total: u64 = dirs.iter().map(|d| d.bytes).sum();
    println!(
        "cache budget ({}, total {} MiB / limit {} MiB):",
        target.display(),
        format_mib(total),
        budget.total
    );
    if std::env::var_os("CARGO_TARGET_DIR").is_some() {
        println!("  (target 目录来自 CARGO_TARGET_DIR)");
    }
    for dir in &dirs {
        println!(
            "  {:<18} {:>8} MiB  {:>6} files",
            dir.name,
            format_mib(dir.bytes),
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
    Ok(i32::from(!violations.is_empty()))
}

#[expect(clippy::print_stdout, reason = "CLI 正常输出")]
pub(crate) fn run_clean(
    repo: &Repo,
    profile: CacheProfile,
    scope: CacheScope,
    apply: bool,
) -> Result<i32> {
    let exe = std::env::current_exe().ok();
    let mut planned: Vec<(PathBuf, u64, u64)> = Vec::new();

    if matches!(scope, CacheScope::Target | CacheScope::All) {
        let target = target_dir(repo);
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
    }

    if matches!(scope, CacheScope::Work | CacheScope::All) {
        for dir in work_targets(repo) {
            if let Some(exe) = exe.as_deref()
                && current_exe_inside(&dir, exe)
            {
                bail!(
                    "拒绝删除包含当前运行中 xtask 的目录: {}（请改用已安装的 release 版 xtask）",
                    dir.display()
                );
            }
            let (bytes, files) = dir_size(&dir)?;
            planned.push((dir, bytes, files));
        }
    }

    if planned.is_empty() {
        println!("没有可清理的缓存目录（profile={profile:?}, scope={scope:?}）");
        return Ok(0);
    }
    let total: u64 = planned.iter().map(|(_, b, _)| *b).sum();
    for (dir, bytes, files) in &planned {
        println!(
            "{} {:<48} {:>8} MiB  {:>6} files",
            if apply { "remove" } else { "would remove" },
            dir.display(),
            format_mib(*bytes),
            files
        );
    }
    println!(
        "total: {} MiB（{}）",
        format_mib(total),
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
            total: 100,
            dev: 60,
            release: 50,
            llvm_cov: 20,
            max_binary: 8,
        }
    }

    fn dir(name: &str, mb: u64) -> DirSize {
        DirSize {
            name: name.to_string(),
            bytes: mb.checked_mul(MIB).expect("测试值不溢出"),
            files: 1,
        }
    }

    fn mib_bytes(mib: usize) -> usize {
        mib.checked_mul(usize::try_from(MIB).expect("MIB 可放入 usize"))
            .expect("测试字节数不溢出")
    }

    #[test]
    fn budget_flags_total_and_per_profile_and_binary() {
        let dirs = vec![dir("debug", 70), dir("llvm-cov-target", 40)];
        let big = vec![("tools/target/release/xtask.exe".to_string(), 9 * MIB)];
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
        assert_eq!(evaluate(&budget(), &dirs, &[]), Vec::new());
    }

    #[test]
    fn budget_boundary_is_exact_bytes_not_truncated_mib() {
        // 恰好等于上限不违规；多 1 字节违规（旧实现按 MiB 整数截断会漏判）。
        let exact = Budget {
            total: 1,
            dev: 1,
            release: 1,
            llvm_cov: 1,
            max_binary: 1,
        };
        let ok = vec![DirSize {
            name: "debug".to_string(),
            bytes: MIB,
            files: 1,
        }];
        assert_eq!(evaluate(&exact, &ok, &[]), Vec::new());
        let over = vec![DirSize {
            name: "debug".to_string(),
            bytes: MIB.saturating_add(1),
            files: 1,
        }];
        // 1 字节超出同时触发总占用与单目录两条违规（旧实现按 MiB 截断会漏判）。
        assert_eq!(evaluate(&exact, &over, &[]).len(), 2);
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
    fn scan_target_reports_dirs_and_large_release_binaries_only() {
        let temp = tempfile::tempdir().expect("tempdir");
        let target = temp.path();
        for dir in ["debug", "release", "llvm-cov-target"] {
            fs::create_dir_all(target.join(dir)).expect("mkdir");
        }
        // release 产物的判定按平台：Windows 看 .exe，Unix 看“无扩展名 + 可执行位”。
        let (big_name, huge_name) = if cfg!(windows) {
            ("big.exe", "huge.exe")
        } else {
            ("big", "huge")
        };
        fs::write(target.join("debug/small.o"), vec![0u8; 2048]).expect("write");
        // debug 下的大可执行文件不应计入 max_binary_mb（只约束 release）。
        let debug_big = target.join("debug").join(huge_name);
        fs::write(&debug_big, vec![0u8; mib_bytes(9)]).expect("write");
        let release_big = target.join("release").join(big_name);
        fs::write(&release_big, vec![0u8; mib_bytes(9)]).expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&debug_big, &release_big] {
                let mut perms = std::fs::metadata(path).expect("meta").permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(path, perms).expect("chmod");
            }
        }
        fs::write(target.join("llvm-cov-target/prof.raw"), b"x").expect("write");

        let (dirs, big) = scan_target(target).expect("scan");
        let names: Vec<&str> = dirs.iter().map(|d| d.name.as_str()).collect();
        assert!(names.contains(&"debug"));
        assert!(names.contains(&"release"));
        assert!(names.contains(&"llvm-cov-target"));
        assert!(
            big.iter().any(|(path, _)| path.ends_with(big_name)),
            "release 大二进制应被计入: {big:?}"
        );
        assert!(
            !big.iter().any(|(path, _)| path.ends_with(huge_name)),
            "debug 二进制不应进入 release 单产物预算: {big:?}"
        );
    }

    #[test]
    fn scan_target_of_missing_directory_is_empty() {
        let temp = tempfile::tempdir().expect("tempdir");
        let (dirs, big) = scan_target(&temp.path().join("nope")).expect("scan");
        assert!(dirs.is_empty() && big.is_empty());
    }

    #[test]
    fn resolve_target_prefers_absolute_override_and_falls_back_to_repo() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        let custom = temp.path().join("custom-target");
        assert_eq!(resolve_target(&repo, Some(&custom)), custom);
        assert_eq!(resolve_target(&repo, None), repo.join(TARGET_REL));
        assert_eq!(
            resolve_target(&repo, Some(Path::new(""))),
            repo.join(TARGET_REL)
        );
    }

    #[test]
    fn find_mimosa_dirs_finds_nested_states_and_skips_ignored_trees() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path();
        for rel in [
            ".mimosa",
            "templates/partials/.mimosa",
            "tools/.mimosa",
            "node_modules/pkg/.mimosa",
            "target/.mimosa",
        ] {
            fs::create_dir_all(root.join(rel)).expect("mkdir");
        }
        let found = find_mimosa_dirs(root);
        let names: Vec<String> = found
            .iter()
            .map(|p| {
                p.strip_prefix(root)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert!(names.contains(&".mimosa".to_string()));
        assert!(names.contains(&"templates/partials/.mimosa".to_string()));
        assert!(names.contains(&"tools/.mimosa".to_string()));
        assert!(!names.iter().any(|n| n.contains("node_modules")));
        assert!(!names.iter().any(|n| n.contains("target")));
    }

    #[test]
    fn run_check_fails_over_budget_and_run_clean_is_dry_run_by_default() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        fs::create_dir_all(repo.root().join("tools/target/debug")).expect("mkdir");
        fs::write(
            repo.root().join("tools/cache-budget.toml"),
            "[budget]\ntotal_mb = 1\ndev_mb = 1\nrelease_mb = 1\nllvm_cov_mb = 1\nmax_binary_mb = 1\n",
        )
        .expect("budget");
        fs::write(
            repo.root().join("tools/target/debug/blob.bin"),
            vec![0u8; mib_bytes(2)],
        )
        .expect("blob");

        let code = run_check(&repo).expect("check");
        assert_eq!(code, 1);

        run_clean(&repo, CacheProfile::Dev, CacheScope::Target, false).expect("dry-run");
        assert!(repo.root().join("tools/target/debug/blob.bin").exists());

        run_clean(&repo, CacheProfile::Release, CacheScope::Target, false)
            .expect("release dry-run");
        assert!(repo.root().join("tools/target/debug/blob.bin").exists());

        run_clean(&repo, CacheProfile::Coverage, CacheScope::Target, false)
            .expect("coverage dry-run");
        assert!(repo.root().join("tools/target/debug/blob.bin").exists());
    }

    #[test]
    fn run_clean_apply_removes_dev_directory() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        fs::create_dir_all(repo.root().join("tools/target/debug")).expect("mkdir");
        let blob = repo.root().join("tools/target/debug/blob.bin");
        fs::write(&blob, vec![0u8; 1024]).expect("blob");
        run_clean(&repo, CacheProfile::Dev, CacheScope::Target, true).expect("clean");
        assert!(!blob.exists());
        // Cleaning again on an empty/missing target is a no-op.
        run_clean(&repo, CacheProfile::Dev, CacheScope::Target, true).expect("clean again");
    }

    #[test]
    fn run_clean_work_scope_dry_run_and_apply() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        for rel in [
            ".cache/theme-tests/site/a.txt",
            ".cache/e2e-site/index.html",
            "public/index.html",
            "tools/.mimosa/state.json",
            "tools/target/debug/keep.bin",
        ] {
            let path = repo.root().join(rel);
            fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
            fs::write(&path, b"x").expect("write");
        }

        // dry-run 不删除任何东西。
        run_clean(&repo, CacheProfile::Default, CacheScope::Work, false).expect("dry-run");
        assert!(repo.root().join("public/index.html").exists());
        assert!(repo.root().join(".cache/theme-tests/site/a.txt").exists());

        run_clean(&repo, CacheProfile::Default, CacheScope::Work, true).expect("apply");
        assert!(!repo.root().join(".cache/theme-tests").exists());
        assert!(!repo.root().join(".cache/e2e-site").exists());
        assert!(!repo.root().join("public").exists());
        assert!(!repo.root().join("tools/.mimosa").exists());
        // work 范围不触碰 target。
        assert!(repo.root().join("tools/target/debug/keep.bin").exists());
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
        assert_eq!(parsed.total, 1);
    }
}
