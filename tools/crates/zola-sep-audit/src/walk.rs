//! 站点目录遍历。
//!
//! TS 版用 `fs.readdirSync` 的返回顺序（OS 相关）。这里**显式排序**目录项，
//! 保证同一份产物在任何平台上得到相同的问题顺序与相同顺序的 `--json` 报告。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// 一个被审计的文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Page {
    /// 磁盘上的绝对路径。
    pub path: PathBuf,
    /// 相对站点根的分量序列（用于存在性判断与日志标签）。
    pub parts: Vec<String>,
}

impl Page {
    /// 相对站点根的标签，`/` 分隔。
    pub(crate) fn label(&self) -> String {
        self.parts.join("/")
    }
}

/// 遍历结果。
#[derive(Debug, Clone, Default)]
pub(crate) struct SiteFiles {
    /// 所有 `.html`，按路径排序。
    pub html: Vec<Page>,
    /// 所有 `.css`，按路径排序。
    pub css: Vec<Page>,
}

/// 递归收集 `.html` 与 `.css`，目录项按名字排序。
pub(crate) fn collect(root: &Path) -> Result<SiteFiles> {
    let mut files = SiteFiles::default();
    let mut parts: Vec<String> = Vec::new();
    visit(root, &mut parts, &mut files)
        .with_context(|| format!("无法遍历站点目录 {}", root.display()))?;
    Ok(files)
}

fn visit(dir: &Path, parts: &mut Vec<String>, files: &mut SiteFiles) -> Result<()> {
    let mut entries: Vec<fs::DirEntry> = Vec::new();
    for entry in fs::read_dir(dir)? {
        entries.push(entry?);
    }
    entries.sort_by_key(fs::DirEntry::file_name);

    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            parts.push(name);
            visit(&entry.path(), parts, files)?;
            parts.pop();
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        if Path::new(&name).extension().and_then(|ext| ext.to_str()) == Some("html") {
            let mut child = parts.clone();
            child.push(name);
            files.html.push(Page {
                path: entry.path(),
                parts: child,
            });
        } else if Path::new(&name).extension().and_then(|ext| ext.to_str()) == Some("css") {
            let mut child = parts.clone();
            child.push(name);
            files.css.push(Page {
                path: entry.path(),
                parts: child,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_is_sorted_and_filters_by_extension() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path();
        fs::create_dir_all(root.join("b")).expect("mkdir");
        fs::create_dir_all(root.join("a")).expect("mkdir");
        for name in [
            "z.html",
            "a.html",
            "b/index.html",
            "a/style.css",
            "notes.txt",
        ] {
            fs::write(root.join(name), b"x").expect("write");
        }

        let files = collect(root).expect("遍历成功");
        let labels: Vec<String> = files.html.iter().map(Page::label).collect();
        // 目录项按名字排序：`a`(目录) < `a.html` < `b`(目录) < `z.html`。
        assert_eq!(labels, vec!["a.html", "b/index.html", "z.html"]);
        assert_eq!(files.css.len(), 1);
        assert_eq!(
            files.css.first().expect("css fixture").label(),
            "a/style.css"
        );
    }

    #[test]
    fn collect_returns_empty_for_empty_directory() {
        let temp = tempfile::tempdir().expect("tempdir");
        let files = collect(temp.path()).expect("遍历成功");
        assert!(files.html.is_empty(), "空目录不应发现 HTML");
        assert!(files.css.is_empty(), "空目录不应发现 CSS");
    }
}
