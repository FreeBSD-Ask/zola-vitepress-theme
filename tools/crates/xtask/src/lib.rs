#![forbid(unsafe_code)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "重复版本来自上游传递依赖，已在 tools/deny.toml skip 登记"
)]

//! `xtask` — 主题构建链的 Rust 任务入口。
//!
//! 把原先由 Bun/TypeScript 承担的资源生成脚本与站点构建入口移植到 Rust，使整条
//! 构建链不依赖 Node / Bun / Python（CI 只需 Rust 工具链 + `zola` + `pagefind`）。
//!
//! 设计约束：
//!
//! * **逐字节一致**：`sync-vendor-css` / `build-fonts` 的产物必须与原 TS 脚本完全
//!   相同，`--check` 就是这条约束的可执行形式；
//! * **确定性**：不写时间戳、不依赖 `HashMap` 迭代顺序（只用 `BTreeMap`/`BTreeSet`
//!   或显式顺序）、文件写入顺序固定；
//! * **`--check` 只读**：比较与报告之外绝不落盘；
//! * **不引入运行时**：只用 Rust 生态（`ureq` + rustls，不用 openssl）。
//!
//! 命令一览：
//!
//! ```text
//! cargo xtask sync-vendor-css [--check]
//! cargo xtask build-icons    [--check]
//! cargo xtask build-fonts    [--check]
//! cargo xtask check-ui-strings
//! cargo xtask check-headers [--vercel PATH]
//! cargo xtask gen-vercel-json [--site-dir demo] [--redirects FILE] [--out FILE]
//! cargo xtask build
//! ```
//!
//! 命令行解析与分发放在本库中以便单测覆盖；`main.rs` 只负责调用
//! [`run_cli`]。

mod build_site;
mod cache;
mod check;
mod coverage;
mod fetch;
mod fonts;
mod gallery;
mod guard;
mod headers;
mod icons;
mod integrity;
mod js;
mod paths;
mod redirects;
mod ui_strings;
mod vendor_css;
mod vercel;
mod version;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::paths::Repo;

/// 命令行接口。
#[derive(Debug, Parser)]
#[command(
    name = "xtask",
    version,
    about = "主题构建链的 Rust 任务入口（替代 build.ts 与 bin/*.ts 资源脚本）",
    disable_help_subcommand = true
)]
struct Cli {
    /// 仓库根目录；默认自当前目录向上查找含 theme.toml 与 tools/Cargo.toml 的目录。
    #[arg(long, global = true, value_name = "PATH")]
    root: Option<PathBuf>,

    /// 要执行的任务。
    #[command(subcommand)]
    command: Command,
}

/// 子命令。
#[derive(Debug, Subcommand)]
enum Command {
    /// 把上游默认主题的样式表同步到 sass/vendor/。
    SyncVendorCss {
        /// 只比较不写盘；产物陈旧时退出 1。
        #[arg(long)]
        check: bool,
    },
    /// 生成 sass/vendor/_simple-icons.scss。
    BuildIcons {
        /// 只比较不写盘；产物陈旧时退出 1。
        #[arg(long)]
        check: bool,
    },
    /// 生成 static/css/fonts.css 与 static/fonts/。
    BuildFonts {
        /// 只比较不写盘；产物陈旧时退出 1。
        #[arg(long)]
        check: bool,
    },
    /// 校验界面文案键集在各副本间一致。
    CheckUiStrings,
    /// 校验主题画廊提交要求（screenshot.png、theme.toml 必填键、默认站点）。
    CheckGallery,
    /// 校验 Zola 版本不低于 theme.toml 的 `min_version`。
    CheckMinVersion,
    /// 可选：被删除的 Markdown 页面必须留下 `aliases/redirect_to` 重定向入口。
    CheckRedirects {
        /// 基准分支或提交。
        #[arg(long, value_name = "REF", default_value = "main")]
        base: String,
        /// 内容目录。
        #[arg(long, value_name = "DIR", default_value = "content")]
        content_dir: String,
    },
    /// 校验主题响应头两份文件与聚合站 vercel.json 的关键指令集一致。
    CheckHeaders {
        /// 项目 vercel.json 路径；省略时尝试同级目录的 FreeBSD-Ask.github.io/vercel.json。
        #[arg(long, value_name = "PATH")]
        vercel: Option<PathBuf>,
    },
    /// 构建演示站点：zola build → feed.rss → pagefind。
    Build {
        /// 覆盖站点 `base_url（等价于` zola build --base-url）；CI 用 Pages 报告的地址。
        #[arg(long, value_name = "URL")]
        base_url: Option<String>,
    },
    /// 防止 Node/Bun/Python 回潮的仓库门。
    Guard {
        /// 跑全部六项检查；任一失败退出 1。
        #[arg(long)]
        check: bool,
        /// 三条篡改负例：证明 --check 真的会拦住回潮（结束后逐字节复原）。
        #[arg(long = "self-test")]
        self_test: bool,
        /// 按当前实际命中重写白名单（仅维护者显式调用）。
        #[arg(long = "write-whitelist")]
        write_whitelist: bool,
    },
    /// 构建缓存预算检查与 dry-run/apply 清理（Cargo target 与工作区产物）。
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },
    /// 行覆盖率回退门（读 `cargo llvm-cov --lcov` 的产物）。
    CoverageGate {
        /// lcov 文件路径。
        #[arg(long, value_name = "PATH")]
        lcov: PathBuf,
        /// 基线文件；默认 `ci/coverage-baseline.toml`。
        #[arg(long, value_name = "PATH", default_value = coverage::DEFAULT_BASELINE)]
        baseline: PathBuf,
        /// 允许的抖动（百分点）。
        #[arg(long, value_name = "PP", default_value_t = 0.5)]
        tolerance: f64,
        /// 用当前实测值重写基线（仅维护者显式调用，CI 永不调用）。
        #[arg(long)]
        update: bool,
    },
    /// 生成 Vercel 的 vercel.json（安全头取自 static/_headers.pagefind.analytics）。
    GenVercelJson {
        /// 部署分支上的站点目录名。
        #[arg(long, value_name = "DIR", default_value = "demo")]
        site_dir: String,
        /// 原样嵌入为顶层 redirects 的 JSON 数组文件。
        #[arg(long, value_name = "FILE")]
        redirects: Option<PathBuf>,
        /// 输出文件；省略时写到标准输出。
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
}

/// `cache` 子命令的动作。
#[derive(Debug, Clone, Copy, Subcommand)]
pub enum CacheAction {
    /// 对照 tools/cache-budget.toml 检查 tools/target 各项占用，超限退出 1。
    Check,
    /// 清理缓存目录；默认 dry-run，加 --apply 才删除。
    Clean {
        /// 清理范围（Cargo target）：default=dev+llvm-cov-target（不含 release）。
        #[arg(long, value_enum, default_value_t = cache::CacheProfile::Default)]
        profile: cache::CacheProfile,
        /// 清理对象：target=Cargo 产物目录（默认）；work=可重建的工作区产物
        /// （.cache/theme-tests、.cache/e2e-site、public、.local、node_modules 与
        /// .mimosa 状态目录）；all=两者。
        #[arg(long, value_enum, default_value_t = cache::CacheScope::Target)]
        scope: cache::CacheScope,
        /// 真正删除；不加只打印将删除的目录与字节数。
        #[arg(long)]
        apply: bool,
    },
}

/// 解析命令行参数并执行；`main.rs` 直接调用这个入口。
#[expect(clippy::print_stderr, reason = "CLI 错误信息输出")]
pub fn run_cli() -> ExitCode {
    install_crypto_provider();
    let cli = Cli::parse();
    match dispatch(cli) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

/// 把 ring 装成 rustls 的进程级默认 `CryptoProvider`。
///
/// `ureq` 只启用 `rustls-no-provider`（见 workspace 的依赖注释：默认的 aws-lc-rs
/// 在 windows-gnu 上需要 CMake/nasm 级别的 C 工具链），因此 TLS 后端必须由我们
/// 自己声明。选 ring 而不是 aws-lc-rs，同时保证不引入 openssl。
///
/// upstream 从 rustls 0.23.48 起把 `ring::default_provider` 标为 deprecated，理由是
/// ring 后端没有后量子密钥交换算法。对本任务（从固定 integrity 的 npm 源下载公开
/// tarball）这不构成风险，而 aws-lc-rs 会重新引入需要完整 C 工具链的构建依赖，所以
/// 这里显式允许该 deprecation。
#[expect(deprecated)]
fn install_crypto_provider() {
    // 已经装过（例如被嵌入为库时）就复用现有 provider，不算错误。
    let _ = rustls::crypto::ring::default_provider().install_default();
}

fn dispatch(cli: Cli) -> Result<i32> {
    let repo = Repo::discover(cli.root.as_deref())?;
    match cli.command {
        Command::SyncVendorCss { check } => vendor_css::run(&repo, check),
        Command::BuildIcons { check } => icons::run(&repo, check),
        Command::BuildFonts { check } => fonts::run(&repo, check),
        Command::CheckUiStrings => ui_strings::run(&repo),
        Command::CheckHeaders { vercel } => headers::run(&repo, vercel.as_deref()),
        Command::GenVercelJson {
            site_dir,
            redirects,
            out,
        } => vercel::run(&repo, &site_dir, redirects.as_deref(), out.as_deref()),
        Command::CheckGallery => gallery::run(&repo),
        Command::CheckMinVersion => version::run(&repo),
        Command::CheckRedirects { base, content_dir } => redirects::run(&repo, &base, &content_dir),
        Command::Build { base_url } => build_site::run(&repo, base_url.as_deref()),
        Command::Cache { action } => cache::run(&repo, action),
        Command::Guard {
            check,
            self_test,
            write_whitelist,
        } => {
            let mode = match (check, self_test, write_whitelist) {
                (true, false, false) => guard::Mode::Check,
                (false, true, false) => guard::Mode::SelfTest,
                (false, false, true) => guard::Mode::WriteWhitelist,
                _ => {
                    anyhow::bail!(
                        "guard 需要且只需要一个动作：--check、--self-test 或 --write-whitelist"
                    )
                }
            };
            guard::run(&repo, mode)
        }
        Command::CoverageGate {
            lcov,
            baseline,
            tolerance,
            update,
        } => coverage::run(&repo, &lcov, &baseline, tolerance, update),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_repo() -> tempfile::TempDir {
        let temp = tempfile::tempdir().expect("tempdir");
        std::fs::write(temp.path().join("theme.toml"), "name = \"x\"\n").expect("theme");
        std::fs::create_dir_all(temp.path().join("tools")).expect("tools");
        std::fs::write(
            temp.path().join("tools").join("Cargo.toml"),
            "[workspace]\n",
        )
        .expect("workspace");
        temp
    }

    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn dispatch_rejects_a_missing_repo_root() {
        let empty = tempfile::tempdir().expect("tempdir");
        let error = dispatch(Cli {
            root: Some(empty.path().to_path_buf()),
            command: Command::CheckUiStrings,
        })
        .expect_err("a directory without theme.toml is not a repo root");
        assert!(error.to_string().contains("不是主题仓库根目录"), "{error}");
    }

    #[test]
    fn guard_requires_exactly_one_action() {
        let repo = fake_repo();
        for (check, self_test, write_whitelist) in [
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            let error = dispatch(Cli {
                root: Some(repo.path().to_path_buf()),
                command: Command::Guard {
                    check,
                    self_test,
                    write_whitelist,
                },
            })
            .expect_err("invalid guard action combination must fail");
            assert!(
                error.to_string().contains("guard 需要且只需要一个动作"),
                "{error}"
            );
        }
    }

    #[test]
    fn coverage_gate_reports_a_missing_lcov_file() {
        let repo = fake_repo();
        let error = dispatch(Cli {
            root: Some(repo.path().to_path_buf()),
            command: Command::CoverageGate {
                lcov: repo.path().join("missing.info"),
                baseline: "ci/coverage-baseline.toml".into(),
                tolerance: 0.5,
                update: false,
            },
        })
        .expect_err("missing lcov must be an error");
        assert!(error.to_string().contains("无法读取 lcov 文件"), "{error}");
    }

    #[test]
    fn installing_the_crypto_provider_twice_is_safe() {
        install_crypto_provider();
        install_crypto_provider();
    }
}
