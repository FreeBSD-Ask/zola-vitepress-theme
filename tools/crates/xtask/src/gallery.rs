//! `cargo xtask check-gallery` — 主题画廊提交要求的自查。
//!
//! 对齐官方 `creating-a-theme.md` 的三项要求：
//! * `screenshot.png` 存在且尺寸约 2000×1000；
//! * `theme.toml` 含 `name`/`description`/`license`/`homepage`/`min_version`/`demo`/`tags`；
//! * 仓库自带可构建的默认站点（`zola.toml` + `content/` 下至少一个 Markdown）。

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use crate::paths::Repo;

const REQUIRED_THEME_KEYS: [&str; 7] = [
    "name",
    "description",
    "license",
    "homepage",
    "min_version",
    "demo",
    "tags",
];

/// 执行任务，返回进程退出码。
#[expect(clippy::print_stderr, clippy::print_stdout, reason = "CLI 正常输出")]
pub(crate) fn run(repo: &Repo) -> Result<i32> {
    let mut failures = Vec::new();

    // 1) screenshot.png
    let screenshot = repo.join("screenshot.png");
    if screenshot.is_file() {
        match png_dimensions(&screenshot) {
            Ok((width, height)) => {
                if !(1500..=2600).contains(&width) || !(700..=1400).contains(&height) {
                    failures.push(format!(
                        "screenshot.png 尺寸 {width}×{height}，官方画廊要求约 2000×1000"
                    ));
                }
            }
            Err(error) => failures.push(format!("无法读取 screenshot.png 尺寸：{error}")),
        }
    } else {
        failures.push("缺少 screenshot.png（官方画廊要求约 2000×1000 的截图）".to_string());
    }

    // 2) theme.toml 必填键
    let theme_toml =
        fs::read_to_string(repo.join("theme.toml")).with_context(|| "无法读取 theme.toml")?;
    let parsed: toml::Value = match toml::from_str(&theme_toml) {
        Ok(value) => value,
        Err(error) => {
            failures.push(format!("theme.toml 不是合法 TOML：{error}"));
            toml::Value::Table(toml::map::Map::new())
        }
    };
    let table = parsed.as_table();
    for key in REQUIRED_THEME_KEYS {
        let present = table.and_then(|table| table.get(key)).is_some_and(|value| {
            !value.to_string().trim().is_empty() && value.to_string() != "\"\""
        });
        if !present {
            failures.push(format!("theme.toml 缺少或为空：{key}"));
        }
    }

    // 3) 默认站点
    if !repo.join("zola.toml").is_file() {
        failures.push("缺少 zola.toml（画廊要求仓库自带可构建的默认站点）".to_string());
    }
    let content_dir = repo.join("content");
    let has_markdown = has_markdown(&content_dir);
    if !has_markdown {
        failures.push("content/ 下没有 Markdown 文件（画廊要求仓库自带默认站点）".to_string());
    }

    if failures.is_empty() {
        println!("check-gallery: ok");
        return Ok(0);
    }
    for failure in &failures {
        eprintln!("error: {failure}");
    }
    Ok(1)
}

/// 读取 PNG 的宽高（PNG 头：字节 16-19 宽，20-23 高，大端）。
fn png_dimensions(path: &Path) -> Result<(u32, u32)> {
    let bytes = fs::read(path).with_context(|| format!("无法读取 {}", path.display()))?;
    let signature = b"\x89PNG\r\n\x1a\n".as_slice();
    if bytes.len() < 24 || bytes.get(..8) != Some(signature) {
        anyhow::bail!("不是 PNG 文件");
    }
    let width = bytes
        .get(16..20)
        .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
        .map(u32::from_be_bytes);
    let height = bytes
        .get(20..24)
        .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
        .map(u32::from_be_bytes);
    match (width, height) {
        (Some(width), Some(height)) => Ok((width, height)),
        _ => anyhow::bail!("PNG 头不完整"),
    }
}

fn has_markdown(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if has_markdown(&path) {
                    return true;
                }
            } else if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_dimensions_reads_the_header() {
        // 一个最小合法 PNG 头（1×1），其余字节不重要。
        let mut bytes = vec![0u8; 24];
        bytes
            .get_mut(0..8)
            .expect("签名区段存在")
            .copy_from_slice(b"\x89PNG\r\n\x1a\n");
        bytes
            .get_mut(16..20)
            .expect("宽度区段存在")
            .copy_from_slice(&1u32.to_be_bytes());
        bytes
            .get_mut(20..24)
            .expect("高度区段存在")
            .copy_from_slice(&1u32.to_be_bytes());
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("t.png");
        fs::write(&path, &bytes).expect("write");
        assert_eq!(png_dimensions(&path).expect("ok"), (1, 1));
    }

    #[test]
    fn png_dimensions_rejects_non_png() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("t.png");
        fs::write(&path, b"not a png").expect("write");
        assert!(png_dimensions(&path).is_err());
    }
}
