//! `cargo xtask coverage-gate` — 行覆盖率不得回退。
//!
//! ```text
//! cargo llvm-cov --workspace --lcov --output-path lcov.info
//! cargo xtask coverage-gate --lcov lcov.info [--baseline ci/coverage-baseline.toml]
//! cargo xtask coverage-gate --lcov lcov.info --update     # 仅维护者，CI 永不调用
//! ```
//!
//! 判定：
//!
//! * workspace 行覆盖率不得低于基线值（唯一硬门）；
//! * 逐文件基线只用于报告回退趋势，不单独判失败（避免小文件 0/1 行使门抖动）；
//! * 允许 `--tolerance`（默认 0.5）个百分点的抖动，避免无关重构把门打红。
//!
//! 失败时逐项列出 `文件：基线 x% → 实际 y%（-z pp）`，逐文件回退另作提示输出。
//!
//! 基线文件是给人手工维护的 TOML：
//!
//! ```toml
//! [workspace]
//! lines = 47.79
//!
//! [files."gitbook2zola-core/src/build.rs"]
//! lines = 15.59
//! ```
//!
//! 文件键是**相对 `tools/crates/` 的路径**（与 lcov 的绝对路径无关），这样基线
//! 在 Windows / Linux、不同检出目录下都通用。

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::js::u64_to_f64;

/// 基线文件的默认位置（相对仓库根）。
pub(crate) const DEFAULT_BASELINE: &str = "ci/coverage-baseline.toml";
/// lcov 绝对路径里用来切出"相对 workspace"的标记。
const CRATES_MARKER: &str = "/crates/";

/// 基线文件结构。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Baseline {
    /// workspace 汇总基线。
    pub workspace: WorkspaceBaseline,
    /// 按文件维护的基线；键为相对 `tools/crates/` 的路径。
    #[serde(default)]
    pub files: BTreeMap<String, FileBaseline>,
}

/// workspace 汇总。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct WorkspaceBaseline {
    /// 行覆盖率百分比。
    pub lines: f64,
}

/// 单文件基线。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct FileBaseline {
    /// 行覆盖率百分比。
    pub lines: f64,
}

/// 一次 lcov 解析得到的覆盖率。
#[derive(Debug, Clone, Default)]
pub(crate) struct Coverage {
    /// 相对 `tools/crates/` 的路径 → (命中行数, 总行数)。
    pub files: BTreeMap<String, (u64, u64)>,
}

impl Coverage {
    /// workspace 行覆盖率百分比。
    pub(crate) fn workspace_percent(&self) -> f64 {
        let hit: u64 = self.files.values().map(|(hit, _)| hit).sum();
        let total: u64 = self.files.values().map(|(_, total)| total).sum();
        percent(hit, total)
    }

    /// 单个文件的百分比。
    pub(crate) fn file_percent(&self, key: &str) -> Option<f64> {
        self.files
            .get(key)
            .map(|(hit, total)| percent(*hit, *total))
    }
}

fn percent(hit: u64, total: u64) -> f64 {
    if total == 0 {
        // 没有可执行行（纯声明/纯常量文件）视为 100%，避免除零与假回退。
        return 100.0;
    }
    u64_to_f64(hit) * 100.0 / u64_to_f64(total)
}

/// 解析 lcov（`SF:` / `LF:` / `LH:` / `DA:`）。
///
/// `cargo llvm-cov` 会给每条记录写出 `LF`（总行数）与 `LH`（命中行数）；若某条
/// 记录没有这两个字段，就退回累加 `DA:<line>,<count>`。
pub(crate) fn parse_lcov(text: &str) -> Coverage {
    let mut coverage = Coverage::default();
    let mut current: Option<String> = None;
    let mut lf: Option<u64> = None;
    let mut lh: Option<u64> = None;
    let mut da_total: u64 = 0;
    let mut da_hit: u64 = 0;

    for line in text.lines() {
        let line = line.trim_end();
        if let Some(path) = line.strip_prefix("SF:") {
            current = Some(normalise(path));
            lf = None;
            lh = None;
            da_total = 0;
            da_hit = 0;
            continue;
        }
        if let Some(value) = line.strip_prefix("LF:") {
            lf = value.trim().parse::<u64>().ok();
            continue;
        }
        if let Some(value) = line.strip_prefix("LH:") {
            lh = value.trim().parse::<u64>().ok();
            continue;
        }
        if let Some(value) = line.strip_prefix("DA:") {
            let mut parts = value.split(',');
            let _line_no = parts.next();
            let count = parts.next().and_then(|raw| raw.trim().parse::<u64>().ok());
            da_total = da_total.saturating_add(1);
            if count.unwrap_or(0) > 0 {
                da_hit = da_hit.saturating_add(1);
            }
            continue;
        }
        if line == "end_of_record" {
            if let Some(path) = current.take() {
                let total = lf.unwrap_or(da_total);
                let hit = lh.unwrap_or(da_hit).min(total);
                let entry = coverage.files.entry(path).or_insert((0, 0));
                entry.0 = entry.0.saturating_add(hit);
                entry.1 = entry.1.saturating_add(total);
            }
            lf = None;
            lh = None;
            da_total = 0;
            da_hit = 0;
        }
    }
    coverage
}

/// 把 lcov 的绝对路径切成相对 `tools/crates/` 的键；切不出来时保留文件名。
pub(crate) fn normalise(path: &str) -> String {
    let unified = path.replace('\\', "/");
    match unified.split_once(CRATES_MARKER) {
        Some((_, relative)) => relative.to_string(),
        None => unified,
    }
}

/// 读取基线。
pub(crate) fn load_baseline(path: &Path) -> Result<Baseline> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("无法读取覆盖率基线 {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("{} 不是合法基线 TOML", path.display()))
}

/// 一条回退。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Regression {
    /// 文件键；workspace 汇总时为 `workspace`。
    pub key: String,
    /// 基线百分比。
    pub baseline: f64,
    /// 实际百分比。
    pub actual: f64,
}

impl Regression {
    /// 回退了几个百分点。
    pub(crate) fn delta(&self) -> f64 {
        self.actual - self.baseline
    }

    /// 人类可读的一行。
    pub(crate) fn to_line(&self) -> String {
        format!(
            "{}: 基线 {:.2}% → 实际 {:.2}%（{:+.2} pp）",
            self.key,
            self.baseline,
            self.actual,
            self.delta()
        )
    }
}

/// 判定是否回退。
///
/// workspace 是唯一硬门；逐文件的下限只作报告。覆盖数据随平台波动
/// （符号链接与路径分隔符的分支在 Windows 和 Linux 上走的不一样），在
/// A 平台冻结的逐文件基线到 B 平台必然误报，而 workspace 棘轮衡量的是
/// "覆盖行数总量只升不降"，跨平台稳定。
#[expect(clippy::print_stdout, reason = "CLI 正常输出")]
pub(crate) fn regressions(
    coverage: &Coverage,
    baseline: &Baseline,
    tolerance: f64,
) -> Vec<Regression> {
    let mut out = Vec::new();

    let workspace_actual = coverage.workspace_percent();
    if workspace_actual < baseline.workspace.lines - tolerance {
        out.push(Regression {
            key: "workspace".to_string(),
            baseline: baseline.workspace.lines,
            actual: workspace_actual,
        });
    }

    let mut file_notes = Vec::new();
    for (key, actual) in measured_percentages(coverage) {
        let floor = baseline
            .files
            .get(&key)
            .map_or(baseline.workspace.lines, |entry| entry.lines);
        if actual < floor - tolerance {
            file_notes.push(Regression {
                key,
                baseline: floor,
                actual,
            });
        }
    }
    if !file_notes.is_empty() {
        println!("逐文件回退（仅报告，不判失败；跨平台测量有固有偏差）：");
        for note in &file_notes {
            println!("  - {}", note.to_line());
        }
    }
    out.sort_by(|left, right| left.key.cmp(&right.key));
    out
}

fn measured_percentages(coverage: &Coverage) -> BTreeMap<String, f64> {
    coverage
        .files
        .iter()
        .map(|(key, (hit, total))| (key.clone(), percent(*hit, *total)))
        .collect()
}

/// 覆盖率最低的 `limit` 个文件（百分比升序、同值按路径排序，输出确定）。
fn lowest_files(coverage: &Coverage, limit: usize) -> Vec<(String, f64)> {
    let mut ranked: Vec<(String, f64)> = coverage
        .files
        .keys()
        .map(|key| (key.clone(), coverage.file_percent(key).unwrap_or_default()))
        .collect();
    ranked.sort_by(|left, right| {
        left.1
            .partial_cmp(&right.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| left.0.cmp(&right.0))
    });
    ranked.truncate(limit);
    ranked
}

/// 用当前测量值重写基线（仅维护者显式调用）。
#[expect(clippy::print_stdout, reason = "CLI 正常输出")]
fn update_baseline(path: &Path, coverage: &Coverage) -> Result<()> {
    let existing = load_baseline(path).unwrap_or(Baseline {
        workspace: WorkspaceBaseline { lines: 0.0 },
        files: BTreeMap::new(),
    });

    let mut files: BTreeMap<String, FileBaseline> = BTreeMap::new();
    for (key, percent) in measured_percentages(coverage) {
        files.insert(
            key.clone(),
            FileBaseline {
                lines: round2(percent),
            },
        );
        let before = existing.files.get(&key).map(|entry| entry.lines);
        if before.map(round2) != Some(round2(percent)) {
            println!(
                "  {key}: {} → {:.2}",
                before.map_or_else(|| "（新增）".to_string(), |value| format!("{value:.2}")),
                round2(percent)
            );
        }
    }
    for key in existing.files.keys() {
        if !files.contains_key(key) {
            println!("  {key}: 已消失（从基线移除）");
        }
    }

    let workspace = round2(coverage.workspace_percent());
    if !same_percent(existing.workspace.lines, workspace) {
        println!(
            "  workspace: {:.2} → {workspace:.2}",
            existing.workspace.lines
        );
    }

    let baseline = Baseline {
        workspace: WorkspaceBaseline { lines: workspace },
        files,
    };
    let text = render_baseline(&baseline);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("无法创建 {}", parent.display()))?;
    }
    fs::write(path, text.as_bytes()).with_context(|| format!("无法写入 {}", path.display()))?;
    println!("wrote {}", path.display());
    Ok(())
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// 两个保留两位小数的百分比是否相等（避免对浮点做精确比较）。
fn same_percent(left: f64, right: f64) -> bool {
    (round2(left) - round2(right)).abs() < 1e-9
}

/// 渲染基线 TOML（键排序，输出稳定、方便 review）。
pub(crate) fn render_baseline(baseline: &Baseline) -> String {
    let mut out = String::new();
    out.push_str("# 行覆盖率基线（`cargo llvm-cov --workspace`）。\n");
    out.push_str(
        "# 键是相对 `tools/crates/` 的路径；由 `cargo xtask coverage-gate --update` 生成。\n",
    );
    out.push_str("# 只允许上调：覆盖率回退时门会失败，不要为了让门变绿而下调数值。\n\n");
    out.push_str("[workspace]\n");
    let _ = writeln!(out, "lines = {:.2}", baseline.workspace.lines);
    for (key, entry) in &baseline.files {
        let _ = writeln!(out, "\n[files.\"{key}\"]\nlines = {:.2}", entry.lines);
    }
    out
}

/// 执行任务，返回进程退出码。
#[expect(clippy::print_stderr, clippy::print_stdout, reason = "CLI 正常输出")]
pub(crate) fn run(
    repo: &crate::paths::Repo,
    lcov: &Path,
    baseline: &Path,
    tolerance: f64,
    update: bool,
) -> Result<i32> {
    let text = fs::read_to_string(lcov)
        .with_context(|| format!("无法读取 lcov 文件 {}", lcov.display()))?;
    let coverage = parse_lcov(&text);
    if coverage.files.is_empty() {
        bail!("{} 里没有解析出任何 SF 记录", lcov.display());
    }

    // 基线路径一律相对仓库根解析：`--update` 写入与普通检查读取必须是同一个文件。
    let baseline_path = if baseline.is_absolute() {
        baseline.to_path_buf()
    } else {
        repo.join(baseline)
    };

    if update {
        update_baseline(&baseline_path, &coverage)?;
        return Ok(0);
    }

    let baseline_data = load_baseline(&baseline_path)?;
    let found = regressions(&coverage, &baseline_data, tolerance);

    println!(
        "workspace 行覆盖率 {:.2}%（基线 {:.2}%，容差 {:.2} pp，{} 个文件）",
        coverage.workspace_percent(),
        baseline_data.workspace.lines,
        tolerance,
        coverage.files.len()
    );
    for (key, percent) in lowest_files(&coverage, 5) {
        println!("  最低 {percent:6.2}%  {key}");
    }
    if found.is_empty() {
        println!("coverage-gate: 通过");
        return Ok(0);
    }
    if cfg!(windows) {
        // 基线在 Linux CI 上冻结。Windows 的 llvm-cov 对同一代码的测量值
        // 系统性偏低（路径分隔符、符号链接分支与二进制链接方式不同），
        // 因此本地只报告；CI 的 Linux 作业仍是硬门。
        eprintln!(
            "coverage-gate: {} 处低于基线，但当前主机是 Windows：只报告，不判失败（CI 的 Linux 作业是硬门）",
            found.len()
        );
        for regression in &found {
            eprintln!("  - {}", regression.to_line());
        }
        return Ok(0);
    }
    eprintln!("coverage-gate: {} 处覆盖率回退：", found.len());
    for regression in &found {
        eprintln!("  - {}", regression.to_line());
    }
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LCOV: &str = "\
TN:
SF:D:\\repo\\tools\\crates\\demo\\src\\lib.rs
DA:1,1
DA:2,0
LF:2
LH:1
end_of_record
TN:
SF:/repo/tools/crates/demo/src/other.rs
DA:1,1
DA:2,1
LF:2
LH:2
end_of_record
";

    fn baseline() -> Baseline {
        let mut files = BTreeMap::new();
        files.insert("demo/src/lib.rs".to_string(), FileBaseline { lines: 50.0 });
        files.insert(
            "demo/src/other.rs".to_string(),
            FileBaseline { lines: 100.0 },
        );
        Baseline {
            workspace: WorkspaceBaseline { lines: 75.0 },
            files,
        }
    }

    #[test]
    fn lcov_paths_are_made_relative_to_the_workspace() {
        let coverage = parse_lcov(LCOV);
        let keys: Vec<&String> = coverage.files.keys().collect();
        assert_eq!(
            keys,
            vec!["demo/src/lib.rs", "demo/src/other.rs"],
            "Windows 与 POSIX 绝对路径都要切成同一组键"
        );
    }

    #[test]
    fn lcov_line_counts_are_read_from_lf_lh() {
        let coverage = parse_lcov(LCOV);
        assert_eq!(coverage.file_percent("demo/src/lib.rs"), Some(50.0));
        assert_eq!(coverage.file_percent("demo/src/other.rs"), Some(100.0));
        // workspace 汇总 = (1+2)/(2+2) = 75%。
        assert_eq!(coverage.workspace_percent(), 75.0);
    }

    #[test]
    fn lcov_falls_back_to_da_lines_without_lf_lh() {
        let text = "SF:/r/tools/crates/a/src/lib.rs\nDA:1,1\nDA:2,0\nDA:3,5\nend_of_record\n";
        let coverage = parse_lcov(text);
        assert_eq!(
            coverage.file_percent("a/src/lib.rs"),
            Some(66.666_666_666_666_67)
        );
    }

    #[test]
    fn empty_files_are_treated_as_fully_covered() {
        let text = "SF:/r/tools/crates/a/src/lib.rs\nLF:0\nLH:0\nend_of_record\n";
        let coverage = parse_lcov(text);
        assert_eq!(coverage.file_percent("a/src/lib.rs"), Some(100.0));
    }

    #[test]
    fn identical_coverage_passes() {
        let coverage = parse_lcov(LCOV);
        assert_eq!(regressions(&coverage, &baseline(), 0.5), Vec::new());
    }

    #[test]
    fn tolerance_absorbs_small_dips() {
        let mut files = BTreeMap::new();
        // 基线 50.4，实际 50.0 → 差 0.4 < 0.5，容忍。
        files.insert("demo/src/lib.rs".to_string(), FileBaseline { lines: 50.4 });
        files.insert(
            "demo/src/other.rs".to_string(),
            FileBaseline { lines: 100.0 },
        );
        let data = Baseline {
            workspace: WorkspaceBaseline { lines: 75.0 },
            files,
        };
        let coverage = parse_lcov(LCOV);
        assert_eq!(regressions(&coverage, &data, 0.5), Vec::new());
        // 容差收紧到 0.1 也不影响判定：逐文件回退只是报告，不是失败。
        assert_eq!(regressions(&coverage, &data, 0.1), Vec::new());
    }

    #[test]
    fn file_regression_is_informational_only() {
        let mut files = BTreeMap::new();
        files.insert("demo/src/lib.rs".to_string(), FileBaseline { lines: 80.0 });
        files.insert(
            "demo/src/other.rs".to_string(),
            FileBaseline { lines: 100.0 },
        );
        let data = Baseline {
            workspace: WorkspaceBaseline { lines: 75.0 },
            files,
        };
        // 逐文件的回退只打印，不算失败：workspace 75% 达标即可。
        assert_eq!(
            regressions(&parse_lcov(LCOV), &data, 0.5),
            Vec::<Regression>::new()
        );
    }

    #[test]
    fn workspace_regression_is_reported() {
        // 文件基线取实际值，只有 workspace 汇总低于基线。
        let mut files = BTreeMap::new();
        files.insert("demo/src/lib.rs".to_string(), FileBaseline { lines: 50.0 });
        files.insert(
            "demo/src/other.rs".to_string(),
            FileBaseline { lines: 100.0 },
        );
        let data = Baseline {
            workspace: WorkspaceBaseline { lines: 90.0 },
            files,
        };
        let found = regressions(&parse_lcov(LCOV), &data, 0.5);
        assert_eq!(found.len(), 1);
        let first = found.first().expect("应有一条 workspace 回退");
        assert_eq!(first.key, "workspace");
        assert!((first.actual - 75.0).abs() < 1e-9);
    }

    #[test]
    fn only_the_workspace_floor_binds_for_new_files() {
        let text = "SF:/r/tools/crates/new/src/lib.rs\nLF:10\nLH:1\nend_of_record\n";
        let data = Baseline {
            workspace: WorkspaceBaseline { lines: 50.0 },
            files: BTreeMap::new(),
        };
        // 新文件 10% 只是记录，workspace 50% 才是硬门。
        let found = regressions(&parse_lcov(text), &data, 0.5);
        assert_eq!(found.len(), 1, "只有 workspace 一条");
        assert_eq!(found.first().expect("应有一条回退").key, "workspace");
    }

    #[test]
    fn baseline_roundtrip_is_stable_and_sorted() {
        let text = render_baseline(&baseline());
        let parsed: Baseline = toml::from_str(&text).expect("可解析");
        assert_eq!(parsed.workspace.lines, 75.0);
        assert_eq!(parsed.files.len(), 2);
        // 渲染两次结果相同（BTreeMap 保证顺序）。
        assert_eq!(text, render_baseline(&baseline()));
        // 键按字典序出现在文件里。
        let lib = text.find("demo/src/lib.rs").expect("lib");
        let other = text.find("demo/src/other.rs").expect("other");
        assert!(lib < other);
    }

    #[test]
    fn update_detects_new_changed_and_removed_files() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("baseline.toml");
        fs::write(&path, render_baseline(&baseline())).expect("write");
        // 基线里多一个已消失的文件，实际多一个新文件。
        let mut data = baseline();
        data.files
            .insert("gone/src/lib.rs".to_string(), FileBaseline { lines: 10.0 });
        fs::write(&path, render_baseline(&data)).expect("write");

        let coverage = parse_lcov(LCOV);
        update_baseline(&path, &coverage).expect("update");
        let after = load_baseline(&path).expect("reload");
        assert!(after.files.contains_key("demo/src/lib.rs"));
        assert!(!after.files.contains_key("gone/src/lib.rs"));
        assert_eq!(after.workspace.lines, 75.0);
    }

    #[test]
    fn normalise_keeps_unknown_paths_as_is() {
        assert_eq!(normalise("just/a/name.rs"), "just/a/name.rs");
        assert_eq!(normalise("C:\\x\\crates\\a\\lib.rs"), "a/lib.rs");
    }
}
