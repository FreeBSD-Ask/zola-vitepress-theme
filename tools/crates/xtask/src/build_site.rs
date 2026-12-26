//! `cargo xtask build` — 演示站点的构建流程：Zola → feed.rss 别名 → Pagefind 索引。
//!
//! 对应 `build.ts`。`zola` 与 `pagefind` 都按 `PATH` 查找，找不到时给出明确的安装
//! 提示；子进程的退出码原样透传。
//!
//! 顺序（与原脚本一致）：`zola build` → 把 `public/` 下每一份 `feed.xml`
//! 复制为同名的 `feed.rss`（Zola 只加载 `.xml` 扩展名的 feed 模板，站点却沿用
//! 历史的 `/feed.rss` 地址；其他语言在 `public/<lang>/feed.xml`，同样需要别名）
//! → 若 `pagefind.yml` 存在则执行 `pagefind --site public`。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use crate::paths::{Repo, find_program};

/// zola 可执行文件不在 PATH 时的提示。
const ZOLA_HINT: &str = "zola 不在 PATH 中 — 安装 zola\
（https://www.getzola.org/documentation/getting-started/installation/）\
或把包含 zola 可执行文件的目录加入 PATH";

/// pagefind 可执行文件不在 PATH 时的提示。
const PAGEFIND_HINT: &str = "pagefind 不在 PATH 中 — 安装 pagefind 1.6+\
（`cargo install pagefind` 或下载官方 release 二进制）并加入 PATH";

/// 执行任务，返回进程退出码（子进程失败时透传其退出码）。
///
/// `base_url` 非空时作为 `zola build --base-url <url>` 传入，供部署流水线
/// 使用托管平台报告的实际地址（例如 GitHub Pages 的自定义域名或子路径）。
pub fn run(repo: &Repo, base_url: Option<&str>) -> Result<i32> {
    let root = repo.root().to_path_buf();
    run_with(
        repo,
        base_url,
        find_program,
        move |program: &Path, args: &[&str]| {
            let status = Command::new(program)
                .args(args)
                .current_dir(&root)
                .status()
                .with_context(|| format!("无法运行 {}", program.display()))?;
            Ok(status.code().unwrap_or(1))
        },
    )
}

/// 可注入"查找器"与"执行器"的实现，便于在没有 zola/pagefind 的环境里测试分支。
pub fn run_with(
    repo: &Repo,
    base_url: Option<&str>,
    resolve: impl Fn(&str) -> Option<PathBuf>,
    execute: impl Fn(&Path, &[&str]) -> Result<i32>,
) -> Result<i32> {
    let zola = resolve("zola").ok_or_else(|| anyhow::anyhow!(ZOLA_HINT))?;
    let mut zola_args: Vec<&str> = vec!["build"];
    if let Some(url) = base_url {
        zola_args.push("--base-url");
        zola_args.push(url);
    }
    let code = execute(&zola, &zola_args)?;
    if code != 0 {
        // zola 已经把错误打印到 stderr；这里只透传退出码，不再重复。
        return Ok(code);
    }

    copy_feed_aliases(&repo.join("public"))?;

    if repo.join("pagefind.yml").is_file() {
        let pagefind = resolve("pagefind").ok_or_else(|| anyhow::anyhow!(PAGEFIND_HINT))?;
        let code = execute(&pagefind, &["--site", "public"])?;
        if code != 0 {
            return Ok(code);
        }
    }

    Ok(0)
}

/// 把 `public/` 下每一份 `feed.xml` 复制为同目录的 `feed.rss`。
///
/// 默认语言的 feed 在站点根，其他语言在 `<lang>/feed.xml`；Zola 只生成
/// `.xml` 扩展名的 feed 模板，而历史地址 `/feed.rss` 与各语言的社交链接都
/// 指向 `.rss` 别名。逐层递归，section feed 也一并覆盖。
fn copy_feed_aliases(public: &Path) -> Result<()> {
    let entries = match fs::read_dir(public) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(
                anyhow::Error::new(error).context(format!("无法读取站点目录 {}", public.display()))
            );
        }
    };
    for entry in entries {
        let entry = entry.with_context(|| format!("无法读取 {}", public.display()))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .with_context(|| format!("无法读取文件类型 {}", path.display()))?;
        if file_type.is_dir() {
            copy_feed_aliases(&path)?;
        } else if file_type.is_file() && entry.file_name() == "feed.xml" {
            let alias = path.with_extension("rss");
            fs::copy(&path, &alias)
                .with_context(|| format!("无法把 {} 复制为 {}", path.display(), alias.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noop_execute(_: &Path, _: &[&str]) -> Result<i32> {
        Ok(0)
    }

    #[test]
    fn hints_name_the_missing_program() {
        assert!(ZOLA_HINT.contains("zola"));
        assert!(PAGEFIND_HINT.contains("pagefind"));
        assert!(PAGEFIND_HINT.contains("cargo install pagefind"));
    }

    #[test]
    fn search_finds_a_program_that_exists_on_path() {
        // Windows 与 Linux 都必然存在一个 shell 可执行文件，用它验证 PATH 查找。
        let name = if cfg!(windows) { "cmd" } else { "sh" };
        assert!(
            find_program(name).is_some(),
            "PATH 查找未能找到 {name}，说明 find_program 有问题"
        );
    }

    #[test]
    fn search_ignores_unknown_program() {
        assert!(find_program("xtask-definitely-not-a-real-program").is_none());
    }

    #[test]
    fn missing_zola_is_reported_with_an_install_hint() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        let err = run_with(&repo, None, |_| None, noop_execute).expect_err("缺少 zola 必须失败");
        assert!(err.to_string().contains("zola 不在 PATH 中"), "{err}");
        assert!(!repo.join("public/feed.rss").exists());
    }

    #[test]
    fn missing_pagefind_is_reported_when_config_present() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        fs::write(repo.join("pagefind.yml"), "site: public\n").expect("write");
        let fake_zola = PathBuf::from("zola");
        let err = run_with(
            &repo,
            None,
            |name| match name {
                "zola" => Some(fake_zola.clone()),
                _ => None,
            },
            noop_execute,
        )
        .expect_err("pagefind 缺失必须失败");
        assert!(err.to_string().contains("pagefind 不在 PATH 中"), "{err}");
    }

    #[test]
    fn zola_exit_code_is_propagated_and_skips_the_rest() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        fs::create_dir_all(repo.join("public")).expect("mkdir");
        fs::write(repo.join("public/feed.xml"), b"<rss/>").expect("write");

        let code =
            run_with(&repo, None, |_| Some(PathBuf::from("zola")), |_, _| Ok(3)).expect("无错误");
        assert_eq!(code, 3, "子进程退出码必须透传");
        // zola 失败时不应继续复制 feed。
        assert!(!repo.join("public/feed.rss").exists());
    }

    #[test]
    fn feed_xml_is_copied_to_feed_rss() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        fs::create_dir_all(repo.join("public")).expect("mkdir");
        fs::write(repo.join("public/feed.xml"), b"<rss>demo</rss>").expect("write");

        let code =
            run_with(&repo, None, |_| Some(PathBuf::from("zola")), noop_execute).expect("无错误");
        assert_eq!(code, 0);
        let copied = fs::read(repo.join("public/feed.rss")).expect("应已复制");
        assert_eq!(copied, b"<rss>demo</rss>");
    }

    #[test]
    fn feed_aliases_cover_every_language_and_section_directory() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        for name in [
            "public/feed.xml",
            "public/en/feed.xml",
            "public/guide/feed.xml",
        ] {
            let path = repo.join(name);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(&path, format!("<rss>{name}</rss>")).expect("write");
        }
        // 不是 feed.xml 的文件不产生别名。
        fs::write(repo.join("public/en/index.html"), b"<html/>").expect("write");

        let code =
            run_with(&repo, None, |_| Some(PathBuf::from("zola")), noop_execute).expect("无错误");
        assert_eq!(code, 0);
        for name in [
            "public/feed.rss",
            "public/en/feed.rss",
            "public/guide/feed.rss",
        ] {
            let copied = fs::read(repo.join(name)).expect("应已复制");
            let xml = name.replace(".rss", ".xml");
            assert_eq!(copied, format!("<rss>{xml}</rss>").as_bytes(), "{name}");
        }
        assert!(!repo.join("public/en/index.rss").exists());
    }

    #[test]
    fn feed_aliases_are_a_noop_without_a_site_directory() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        let code =
            run_with(&repo, None, |_| Some(PathBuf::from("zola")), noop_execute).expect("无错误");
        assert_eq!(code, 0);
    }

    #[test]
    fn pagefind_is_invoked_only_with_config_and_passes_its_args() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        fs::write(repo.join("pagefind.yml"), "site: public\n").expect("write");

        let calls = std::cell::RefCell::new(Vec::<String>::new());
        let code = run_with(
            &repo,
            None,
            |name| Some(PathBuf::from(name)),
            |program, args| {
                calls
                    .borrow_mut()
                    .push(format!("{} {}", program.display(), args.join(" ")));
                Ok(0)
            },
        )
        .expect("无错误");
        assert_eq!(code, 0);
        assert_eq!(
            calls.borrow().as_slice(),
            [
                "zola build".to_string(),
                "pagefind --site public".to_string()
            ]
        );
    }

    #[test]
    fn base_url_is_forwarded_to_zola() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        let calls = std::cell::RefCell::new(Vec::<String>::new());
        let code = run_with(
            &repo,
            Some("https://docs.example.org/sub/"),
            |name| Some(PathBuf::from(name)),
            |program, args| {
                calls
                    .borrow_mut()
                    .push(format!("{} {}", program.display(), args.join(" ")));
                Ok(0)
            },
        )
        .expect("无错误");
        assert_eq!(code, 0);
        assert_eq!(
            calls.borrow().as_slice(),
            ["zola build --base-url https://docs.example.org/sub/".to_string()]
        );
    }
}
