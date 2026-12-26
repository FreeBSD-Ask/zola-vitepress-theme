#![forbid(unsafe_code)]

//! `zola-sep-qa` — theme fixture acceptance CLI.
//!
//! All behaviour lives in the `zola_sep_qa` library; this entry point only
//! parses arguments and maps the result to a process exit code.

use std::process::ExitCode;

use clap::Parser;

fn main() -> ExitCode {
    match zola_sep_qa::run(zola_sep_qa::Arguments::parse()) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
