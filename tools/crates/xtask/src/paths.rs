//! 仓库根目录解析与外部命令查找。
//!
//! `xtask` 既可以 `cd tools && cargo run -p xtask -- …`，也可以从仓库任意子目录
//! 运行，因此根目录不依赖当前工作目录，而是向上查找同时含 `theme.toml` 与
//! `tools/Cargo.toml` 的目录。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// 一个已定位的主题仓库根目录。
#[derive(Debug, Clone)]
pub(crate) struct Repo {
    root: PathBuf,
}

impl Repo {
    /// 定位仓库根目录。
    ///
    /// 顺序：显式 `--root` → 自当前工作目录向上查找 → 自编译期清单目录向上查找。
    pub(crate) fn discover(explicit: Option<&Path>) -> Result<Self> {
        if let Some(path) = explicit {
            let root = path.to_path_buf();
            if !is_repo_root(&root) {
                bail!(
                    "{} 不是主题仓库根目录（缺少 theme.toml 或 tools/Cargo.toml）",
                    root.display()
                );
            }
            return Ok(Self { root });
        }
        if let Ok(cwd) = std::env::current_dir()
            && let Some(root) = walk_up(&cwd)
        {
            return Ok(Self { root });
        }
        if let Some(root) = walk_up(Path::new(env!("CARGO_MANIFEST_DIR"))) {
            return Ok(Self { root });
        }
        bail!("无法定位主题仓库根目录：请在仓库内运行，或使用 --root <PATH> 显式指定");
    }

    /// 用已知根目录构造（仅测试使用）。
    #[cfg(test)]
    pub(crate) fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 仓库根目录。
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// 相对仓库根目录解析路径。
    pub(crate) fn join(&self, rel: impl AsRef<Path>) -> PathBuf {
        self.root.join(rel)
    }

    /// 以仓库根目录为基准的相对路径，统一使用 `/` 分隔符输出到日志。
    pub(crate) fn relative(&self, path: &Path) -> String {
        let rel = path.strip_prefix(&self.root).unwrap_or(path);
        rel.to_string_lossy().replace('\\', "/")
    }
}

fn is_repo_root(dir: &Path) -> bool {
    dir.join("theme.toml").is_file() && dir.join("tools").join("Cargo.toml").is_file()
}

fn walk_up(start: &Path) -> Option<PathBuf> {
    for dir in start.ancestors() {
        if is_repo_root(dir) {
            return Some(dir.to_path_buf());
        }
    }
    None
}

/// 在 `PATH` 中查找外部命令（Windows 会按 `PATHEXT` 补充可执行扩展名）。
pub(crate) fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let candidates = program_names(name);
    for dir in std::env::split_paths(&path) {
        for candidate in &candidates {
            let full = dir.join(candidate);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

fn program_names(name: &str) -> Vec<String> {
    let mut names = vec![name.to_string()];
    if cfg!(windows) {
        let pathext =
            std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
        for ext in pathext.split(';').filter(|ext| !ext.is_empty()) {
            names.push(format!("{name}{ext}"));
            names.push(format!("{name}{}", ext.to_ascii_lowercase()));
        }
    }
    names
}

/// 读取文本文件，非法 UTF-8 序列按替换字符处理（对齐 `readFileSync(…, "utf8")`）。
pub(crate) fn read_text(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("无法读取 {}", path.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// 读取文件，不存在时返回 `None`。
pub(crate) fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("无法读取 {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_uses_forward_slashes() {
        let repo = Repo::at("/tmp/repo");
        let path = Path::new("/tmp/repo")
            .join("sass")
            .join("vendor")
            .join("_vars.scss");
        assert_eq!(repo.relative(&path), "sass/vendor/_vars.scss");
    }

    #[test]
    fn discover_rejects_non_repo_directory() {
        let temp = tempfile::tempdir().expect("tempdir");
        // 目录里没有 theme.toml，必须报错而不是静默接受。
        let err = Repo::discover(Some(temp.path())).expect_err("应拒绝非仓库目录");
        assert!(err.to_string().contains("不是主题仓库根目录"));
    }

    #[test]
    fn program_names_always_contains_bare_name() {
        assert_eq!(
            program_names("zola").first().map(String::as_str),
            Some("zola")
        );
    }
}
