#![forbid(unsafe_code)]

//! `cargo xtask` 的命令行入口；实现与单测在 `xtask` 库中。

fn main() -> std::process::ExitCode {
    xtask::run_cli()
}
