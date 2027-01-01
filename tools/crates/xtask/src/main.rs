#![forbid(unsafe_code)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "重复版本来自上游传递依赖，已在 tools/deny.toml skip 登记"
)]

//! `cargo xtask` 的命令行入口；实现与单测在 `xtask` 库中。

fn main() -> std::process::ExitCode {
    xtask::run_cli()
}
