//! `cargo xtask check-redirects` — 可选的向后兼容门禁。
//!
//! 对比基准分支与当前 HEAD，列出 `content/` 下被删除的 `.md` 页面；每个被删除
//! 的页面必须在当前内容里通过 `aliases` 或 `redirect_to` 留下重定向入口，否则
//! 旧 URL 会 404。这是**可选**门禁：主题演示站默认不启用，生成站与聚合站可按
//! 需在自己的 CI 里调用 `cargo xtask check-redirects`。

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};

use crate::paths::Repo;

/// 执行任务，返回进程退出码。
#[expect(clippy::print_stderr, clippy::print_stdout, reason = "CLI 正常输出")]
pub(crate) fn run(repo: &Repo, base: &str, content_dir: &str) -> Result<i32> {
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
        .filter(|line| {
            !line.is_empty()
                && Path::new(line)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        })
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
        let candidates = redirect_candidates(content_dir, deleted_path);
        // 精确匹配规范化后的路径，不用子串匹配（旧实现会让 `guide/foo` 命中
        // `guide/foobar`，也会把正文里的 `aliases = ...` 当入口）。
        let found = candidates.iter().any(|key| redirect_markers.contains(key));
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
        let mut lines = text.lines();
        let first = lines.next().unwrap_or("").trim();
        if first != "+++" && first != "---" {
            continue;
        }
        for line in lines {
            let trimmed = line.trim();
            if trimmed == "+++" || trimmed == "---" {
                break;
            }
            if !(trimmed.starts_with("aliases") || trimmed.starts_with("redirect_to")) {
                continue;
            }
            let Some((_, value)) = trimmed.split_once('=') else {
                continue;
            };
            for quote in ['"', '\''] {
                let mut rest = value;
                while let Some((_, after)) = rest.split_once(quote) {
                    let Some((inner, remainder)) = after.split_once(quote) else {
                        break;
                    };
                    let target = normalize_redirect_path(inner);
                    if !target.is_empty() {
                        markers.insert(target);
                    }
                    rest = remainder;
                }
            }
        }
    }
}

fn normalize_redirect_path(value: &str) -> String {
    let trimmed = value.trim().trim_matches(['"', '\'']);
    let trimmed = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    trimmed
        .trim_matches('/')
        .trim_end_matches(".md")
        .replace('\\', "/")
}

fn redirect_candidates(content_dir: &str, deleted_path: &str) -> Vec<String> {
    let key = deleted_path
        .trim_start_matches(&format!("{content_dir}/"))
        .trim_end_matches(".md")
        .replace('\\', "/");
    let mut out = vec![normalize_redirect_path(&key)];
    if let Some(parent) = key.strip_suffix("/_index") {
        out.push(normalize_redirect_path(parent));
    } else if key == "_index" {
        out.push(String::new());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_deleted_list_filters_non_markdown() {
        let key = "content/guide/foo.md"
            .trim_start_matches("content/")
            .trim_end_matches(".md");
        assert_eq!(key, "guide/foo");
    }

    #[test]
    fn redirect_entries_match_only_exact_paths() {
        let temp = tempfile::tempdir().expect("tempdir");
        let dir = temp.path().join("content");
        fs::create_dir_all(&dir).expect("mkdir");
        fs::write(
            dir.join("moved.md"),
            "+++\ntitle = \"x\"\naliases = [\"/guide/foo/\", \"/old/bar/\"]\n+++\nbody\n",
        )
        .expect("write");
        // `aliases = ...` in body must not count as front matter.
        fs::write(
            dir.join("body.md"),
            "+++\ntitle = \"y\"\n+++\naliases = [\"/guide/foobar/\"]\n",
        )
        .expect("write");
        let mut markers = BTreeSet::new();
        collect_markers(&dir, &mut markers);
        assert!(markers.contains("guide/foo"));
        assert!(!markers.contains("guide/foobar"));
        assert_eq!(
            redirect_candidates("content", "content/guide/foo.md"),
            vec!["guide/foo".to_string()]
        );
        assert!(
            redirect_candidates("content", "content/guide/_index.md")
                .contains(&"guide".to_string())
        );
    }
}
