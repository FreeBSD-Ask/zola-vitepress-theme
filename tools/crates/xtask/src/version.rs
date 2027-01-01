//! `cargo xtask check-min-version` — 主动校验 Zola 版本不低于 theme.toml 的 `min_version`。
//!
//! Zola 不做运行时强制（`theme.toml` 的 `min_version` 只是元数据），因此主题在
//! 构建前主动检查，把“晦涩模板错误”转成明确的版本错误。

use std::fs;
use std::process::Command;

use anyhow::{Context, Result};

use crate::paths::Repo;

/// 执行任务，返回进程退出码。
#[expect(clippy::print_stderr, clippy::print_stdout, reason = "CLI 正常输出")]
pub(crate) fn run(repo: &Repo) -> Result<i32> {
    let theme_toml =
        fs::read_to_string(repo.join("theme.toml")).with_context(|| "无法读取 theme.toml")?;
    let parsed: toml::Value = match toml::from_str(&theme_toml) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("error: theme.toml 不是合法 TOML：{error}");
            return Ok(1);
        }
    };
    let Some(min_version) = parsed.get("min_version").and_then(toml::Value::as_str) else {
        eprintln!("error: theme.toml 缺少 min_version");
        return Ok(1);
    };
    let min = parse_version(min_version)
        .ok_or_else(|| anyhow::anyhow!("min_version 格式无法解析：{min_version}"))?;

    let output = Command::new("zola")
        .arg("--version")
        .output()
        .context("无法运行 zola --version（请把 zola 加入 PATH）")?;
    if !output.status.success() {
        eprintln!(
            "error: zola --version 失败：{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return Ok(1);
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let Some(zola_version) = stdout.split_whitespace().last() else {
        eprintln!("error: 无法从 `{}` 解析 zola 版本", stdout.trim());
        return Ok(1);
    };
    let zola = parse_version(zola_version)
        .ok_or_else(|| anyhow::anyhow!("zola 版本格式无法解析：{zola_version}"))?;

    if zola < min {
        eprintln!("error: Zola 版本过低：当前 {zola_version}，主题要求 >= {min_version}");
        return Ok(1);
    }
    println!("check-min-version: zola {zola_version} >= {min_version} ok");
    Ok(0)
}

fn parse_version(value: &str) -> Option<(u64, u64, u64)> {
    let value = value.trim().trim_start_matches('v');
    let mut parts = value.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.split('-').next()?.parse().ok()?;
    Some((major, minor, patch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_version_handles_v_prefix_and_prerelease() {
        assert_eq!(parse_version("v0.23.6"), Some((0, 23, 6)));
        assert_eq!(parse_version("0.23.6-rc.1"), Some((0, 23, 6)));
        assert_eq!(parse_version("not a version"), None);
    }
}
