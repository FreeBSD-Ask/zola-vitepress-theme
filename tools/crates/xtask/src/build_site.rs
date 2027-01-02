//! `cargo xtask build` — 演示站点的构建流程：Zola → feed.rss 别名 → Pagefind 索引。
//!
//! 对应 `build.ts`。`zola` 与 `pagefind` 都按 `PATH` 查找，找不到时给出明确的安装
//! 提示；子进程的退出码原样透传。
//!
//! 顺序（与 `scripts/build-site.sh` 一致）：`zola build` → 为 `public/` 下
//! 任意深度的每一份 `rss.xml` 生成同目录 `feed.rss` 与（尚不存在时）`feed.xml`
//! 兼容别名，并为历史 `feed.xml` 补齐 `feed.rss` → 按产物 HTML 实际引用的
//! `js/search.js` 与 GA 脚本（`pagefind.yml` 也可显式触发 Pagefind）选择
//! `_headers` 变体 → 需要时执行 `pagefind --site public`。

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
pub(crate) fn run(repo: &Repo, base_url: Option<&str>) -> Result<i32> {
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
pub(crate) fn run_with(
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
    let pagefind_enabled = repo.join("pagefind.yml").is_file()
        || public_contains(&repo.join("public"), "js/search.js");
    let analytics_enabled = public_contains(&repo.join("public"), "googletagmanager.com/gtag/js");
    select_theme_headers(&repo.join("public"), pagefind_enabled, analytics_enabled)?;

    if pagefind_enabled {
        let pagefind = resolve("pagefind").ok_or_else(|| anyhow::anyhow!(PAGEFIND_HINT))?;
        let code = execute(&pagefind, &["--site", "public"])?;
        if code != 0 {
            return Ok(code);
        }
    }

    Ok(0)
}

/// 主题自带响应头的第一行标记；站点覆写 `static/_headers` 时应删去这一行，
/// 构建脚本据此不再用 Pagefind 变体替换。
const HEADERS_MARKER: &str = "# zola-vitepress-theme default headers";

/// Whether any built HTML page under `public` contains `needle`.
///
/// Reading the built HTML (instead of grepping `zola.toml` lines) is robust to
/// every TOML spelling of the option (dotted keys, \[extra\] tables, comments)
/// and matches `scripts/build-site.sh` exactly.
fn public_contains(public: &Path, needle: &str) -> bool {
    let mut stack = vec![public.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("html"))
                && fs::read_to_string(&path).is_ok_and(|text| text.contains(needle))
            {
                return true;
            }
        }
    }
    false
}

/// 根据 Pagefind 与 analytics 开关选择主题自带的安全响应头，并删除额外的
/// 模板文件。
///
/// 四个变体：`_headers`（严格默认）、`_headers.pagefind`（放行 Pagefind 的
/// WebAssembly 与 Web Worker）、`_headers.analytics`（放行 Google Analytics
/// 的脚本与上报域名）、`_headers.pagefind.analytics`（两者合并）。只有当前
/// `_headers` 仍是主题默认值（首行带标记）或尚不存在时才替换；站点自定义的
/// `_headers` 原样保留。额外的模板无论是否选用都不应发布到产物里。
fn select_theme_headers(
    public: &Path,
    pagefind_enabled: bool,
    analytics_enabled: bool,
) -> Result<()> {
    let template_names = [
        "_headers.pagefind",
        "_headers.analytics",
        "_headers.pagefind.analytics",
    ];
    let variant = match (pagefind_enabled, analytics_enabled) {
        (true, true) => Some("_headers.pagefind.analytics"),
        (true, false) => Some("_headers.pagefind"),
        (false, true) => Some("_headers.analytics"),
        (false, false) => None,
    };
    if let Some(name) = variant {
        let template = public.join(name);
        if template.is_file() {
            let headers = public.join("_headers");
            let keep_site_header = if headers.is_file() {
                let text = fs::read_to_string(&headers)
                    .with_context(|| format!("无法读取 {}", headers.display()))?;
                !text
                    .lines()
                    .next()
                    .is_some_and(|line| line.starts_with(HEADERS_MARKER))
            } else {
                false
            };
            if !keep_site_header {
                fs::copy(&template, &headers).with_context(|| {
                    format!("无法把 {} 复制为 {}", template.display(), headers.display())
                })?;
            }
        }
    }
    for name in template_names {
        let template = public.join(name);
        if template.is_file() {
            fs::remove_file(&template)
                .with_context(|| format!("无法删除 {}", template.display()))?;
        }
    }
    Ok(())
}

/// 为 `public/` 下任意深度的订阅文件生成历史兼容别名。
///
/// 主题与转换器默认 `feed_filenames = ["rss.xml", "atom.xml", "feed.json"]`：每份
/// `rss.xml` 生成同目录的 `feed.rss`，并在同目录尚无 `feed.xml` 时再复制一份
/// `feed.xml`；只产出历史 `feed.xml` 的旧站点则补齐 `feed.rss`。已有文件不被
/// 覆盖（`rss.xml` 与 `feed.xml` 同时存在时各自保持原样）。
fn copy_feed_aliases(public: &Path) -> Result<()> {
    let mut feeds = Vec::new();
    collect_feed_files(public, &mut feeds)?;
    for (dir, name, path) in &feeds {
        let copy_to = |target_name: &str, overwrite: bool| -> Result<()> {
            let target = dir.join(target_name);
            if !overwrite && target.exists() {
                return Ok(());
            }
            if &target == path {
                return Ok(());
            }
            fs::copy(path, &target).with_context(|| {
                format!("无法把 {} 复制为 {}", path.display(), target.display())
            })?;
            Ok(())
        };
        match name.as_str() {
            "rss.xml" => {
                copy_to("feed.rss", true)?;
                copy_to("feed.xml", false)?;
            }
            "feed.xml" => {
                copy_to("feed.rss", false)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn collect_feed_files(dir: &Path, out: &mut Vec<(PathBuf, String, PathBuf)>) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(
                anyhow::Error::new(error).context(format!("无法读取站点目录 {}", dir.display()))
            );
        }
    };
    for entry in entries {
        let entry = entry.with_context(|| format!("无法读取 {}", dir.display()))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .with_context(|| format!("无法读取文件类型 {}", path.display()))?;
        if file_type.is_dir() {
            collect_feed_files(&path, out)?;
        } else if file_type.is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "rss.xml" || name == "feed.xml" {
                out.push((dir.to_path_buf(), name, path));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(
        clippy::unnecessary_wraps,
        reason = "符合 run_with 注入点要求的 Result 返回类型"
    )]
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
    fn rss_xml_creates_feed_rss_and_legacy_feed_xml() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        fs::create_dir_all(repo.join("public/en/guide")).expect("mkdir");
        fs::write(repo.join("public/rss.xml"), b"<rss>root</rss>").expect("write");
        fs::write(repo.join("public/en/guide/rss.xml"), b"<rss>deep</rss>").expect("write");
        fs::write(repo.join("public/en/guide/feed.xml"), b"<rss>legacy</rss>").expect("write");

        let code =
            run_with(&repo, None, |_| Some(PathBuf::from("zola")), noop_execute).expect("无错误");
        assert_eq!(code, 0);
        assert_eq!(
            fs::read(repo.join("public/feed.rss")).unwrap(),
            b"<rss>root</rss>"
        );
        assert_eq!(
            fs::read(repo.join("public/feed.xml")).unwrap(),
            b"<rss>root</rss>"
        );
        assert_eq!(
            fs::read(repo.join("public/en/guide/feed.rss")).unwrap(),
            b"<rss>deep</rss>"
        );
        // An existing legacy feed.xml is never overwritten by rss.xml.
        assert_eq!(
            fs::read(repo.join("public/en/guide/feed.xml")).unwrap(),
            b"<rss>legacy</rss>"
        );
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

    fn write_headers_fixture(repo: &Repo, with_pagefind_config: bool) {
        fs::create_dir_all(repo.join("public")).expect("mkdir");
        fs::write(
            repo.join("public/_headers"),
            format!("{HEADERS_MARKER}\n/*\n  Content-Security-Policy: default-src 'none'\n"),
        )
        .expect("write strict");
        fs::write(
            repo.join("public/_headers.pagefind"),
            format!("{HEADERS_MARKER}\n/*\n  Content-Security-Policy: script-src 'self' 'wasm-unsafe-eval'\n"),
        )
        .expect("write pagefind");
        fs::write(
            repo.join("public/_headers.analytics"),
            format!(
                "{HEADERS_MARKER}\n/*\n  Content-Security-Policy: script-src 'self' https://www.googletagmanager.com\n"
            ),
        )
        .expect("write analytics");
        fs::write(
            repo.join("public/_headers.pagefind.analytics"),
            format!(
                "{HEADERS_MARKER}\n/*\n  Content-Security-Policy: script-src 'self' 'wasm-unsafe-eval' https://www.googletagmanager.com\n"
            ),
        )
        .expect("write pagefind analytics");
        if with_pagefind_config {
            fs::write(repo.join("pagefind.yml"), "site: public\n").expect("write pagefind.yml");
        }
    }

    #[test]
    fn analytics_enabled_selects_analytics_header_variants() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        write_headers_fixture(&repo, false);
        fs::create_dir_all(repo.join("public")).expect("mkdir");
        fs::write(
            repo.join("public/index.html"),
            "<script src=\"https://www.googletagmanager.com/gtag/js?id=G-TEST123\"></script>",
        )
        .expect("write html");
        let code =
            run_with(&repo, None, |name| Some(PathBuf::from(name)), noop_execute).expect("无错误");
        assert_eq!(code, 0);
        let headers = fs::read_to_string(repo.join("public/_headers")).expect("read");
        assert!(headers.contains("googletagmanager.com"), "{headers}");
        assert!(!headers.contains("'wasm-unsafe-eval'"), "{headers}");
        assert!(!repo.join("public/_headers.analytics").exists());
        assert!(!repo.join("public/_headers.pagefind.analytics").exists());

        // 同时启用 Pagefind：选合并变体。
        write_headers_fixture(&repo, true);
        fs::write(
            repo.join("public/index.html"),
            "<script src=\"https://www.googletagmanager.com/gtag/js?id=G-TEST123\"></script>",
        )
        .expect("write html");
        let code =
            run_with(&repo, None, |name| Some(PathBuf::from(name)), noop_execute).expect("无错误");
        assert_eq!(code, 0);
        let headers = fs::read_to_string(repo.join("public/_headers")).expect("read");
        assert!(headers.contains("'wasm-unsafe-eval'"), "{headers}");
        assert!(headers.contains("googletagmanager.com"), "{headers}");

        // 未渲染 GA 脚本时不启用 analytics 变体。
        write_headers_fixture(&repo, true);
        fs::write(repo.join("public/index.html"), "<html></html>").expect("write html");
        let code =
            run_with(&repo, None, |name| Some(PathBuf::from(name)), noop_execute).expect("无错误");
        assert_eq!(code, 0);
        let headers = fs::read_to_string(repo.join("public/_headers")).expect("read");
        assert!(!headers.contains("googletagmanager.com"), "{headers}");
    }

    #[test]
    fn pagefind_enabled_swaps_the_default_headers_and_removes_the_template() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        write_headers_fixture(&repo, true);
        let code =
            run_with(&repo, None, |name| Some(PathBuf::from(name)), noop_execute).expect("无错误");
        assert_eq!(code, 0);
        let headers = fs::read_to_string(repo.join("public/_headers")).expect("read");
        assert!(headers.contains("'wasm-unsafe-eval'"), "{headers}");
        assert!(!repo.join("public/_headers.pagefind").exists());
        assert!(!repo.join("public/_headers.pagefind.analytics").exists());
    }

    #[test]
    fn pagefind_disabled_keeps_strict_headers_and_removes_the_template() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        write_headers_fixture(&repo, false);
        let code =
            run_with(&repo, None, |name| Some(PathBuf::from(name)), noop_execute).expect("无错误");
        assert_eq!(code, 0);
        let headers = fs::read_to_string(repo.join("public/_headers")).expect("read");
        assert!(!headers.contains("'wasm-unsafe-eval'"), "{headers}");
        assert!(!repo.join("public/_headers.pagefind").exists());
    }

    #[test]
    fn site_headers_without_the_marker_are_not_overwritten() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(temp.path());
        write_headers_fixture(&repo, true);
        fs::write(
            repo.join("public/_headers"),
            "# site override\n/*\n  X-Test: 1\n",
        )
        .expect("write site headers");
        let code =
            run_with(&repo, None, |name| Some(PathBuf::from(name)), noop_execute).expect("无错误");
        assert_eq!(code, 0);
        let headers = fs::read_to_string(repo.join("public/_headers")).expect("read");
        assert!(headers.contains("X-Test: 1"), "{headers}");
        assert!(!repo.join("public/_headers.pagefind").exists());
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
