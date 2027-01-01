#![forbid(unsafe_code)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "重复版本来自上游传递依赖，已在 tools/deny.toml skip 登记"
)]

//! `zola-sep-qa` — theme fixture acceptance CLI.
//!
//! All behaviour lives in the `zola_sep_qa` library; this entry point only
//! parses arguments and maps the result to a process exit code.

use std::process::ExitCode;

use clap::Parser;

#[expect(clippy::print_stderr, reason = "CLI 错误输出")]
fn main() -> ExitCode {
    match zola_sep_qa::run(zola_sep_qa::Arguments::parse()) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
