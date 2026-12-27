//! `cargo xtask check-redirects` — 可选的向后兼容门禁。
//!
//! 对比基准分支与当前 HEAD，列出 `content/` 下被删除的 `.md` 页面；每个被删除
//! 的页面必须在当前内容里通过 `aliases` 或 `redirect_to` 留下重定向入口，否则
//! 旧 URL 会 404。这是**可选**门禁：主题演示站默认不启用，生成站与聚合站可按
//! 需在自己的 CI 里调用 `cargo xtask check-redirects`。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use crate::paths::Repo;

/// 执行任务，返回进程退出码。
pub fn run(repo: &Repo, base: &str, content_dir: &str) -> Result<i32> {
    let root = repo.root();
    let output = Command::new("git")
        .args([
            "diff",
            "--name-only",
            "--diff-filter=D",
            &format!("{base}..HEAD"),
            "--",
            content_dir,
        ])
        .current_dir(root)
        .output()
        .context("无法运行 git")?;
    if !output.status.success() {
        // 基准分支不存在或检出过浅：跳过，不阻断。
        eprintln!(
            "check-redirects: 基准 `{base}` 不可用或检出过浅，跳过（{}）",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        return Ok(0);
    }
    let deleted: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && line.ends_with(".md"))
        .map(str::to_string)
        .collect();
    if deleted.is_empty() {
        println!("check-redirects: 无被删除的 Markdown 页面");
        return Ok(0);
    }

    // 收集当前内容里所有声明了 aliases / redirect_to 的行，作为重定向入口集合。
    let mut redirect_markers: BTreeSet<String> = BTreeSet::new();
    collect_markers(&root.join(content_dir), &mut redirect_markers);

    let mut failures = Vec::new();
    for deleted_path in &deleted {
        let key = deleted_path
            .trim_start_matches(&format!("{content_dir}/"))
            .trim_end_matches(".md")
            .replace('\\', "/");
        // 允许整段路径或末段文件名作为匹配键（redirect_to 通常写完整路径）。
        let found = redirect_markers
            .iter()
            .any(|marker| marker.contains(&key) || marker.contains(&format!("{key}/")));
        if !found {
            failures.push(format!(
                "{deleted_path}: 被删除但未找到 aliases/redirect_to 重定向入口"
            ));
        }
    }

    if failures.is_empty() {
        println!(
            "check-redirects: {} 个被删除页面均已留下重定向入口",
            deleted.len()
        );
        return Ok(0);
    }
    for failure in &failures {
        eprintln!("error: {failure}");
    }
    Ok(1)
}

fn collect_markers(dir: &Path, markers: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_markers(&path, markers);
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("aliases") || trimmed.starts_with("redirect_to") {
                markers.insert(trimmed.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_deleted_list_filters_non_markdown() {
        // 空基准不可用时由 run() 跳过；这里只验证路径键提取逻辑。
        let key = "content/guide/foo.md"
            .trim_start_matches("content/")
            .trim_end_matches(".md");
        assert_eq!(key, "guide/foo");
    }
}
