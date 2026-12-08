#![forbid(unsafe_code)]

//! `gitbook2zola` — GitBook importer CLI.
//!
//! P2a implements only `nav`: parse `SUMMARY.md`, validate link targets, and
//! write a TOC v1 document. Content materialization, asset copying, and
//! Pagefind belong to P2b.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use gitbook2zola_core::{
    parse_summary_with_options, Diagnostic, ParseOptions, ParsedSummary, Severity,
};
use zola_toc::TocDocument;

#[derive(Parser)]
#[command(
    name = "gitbook2zola",
    version,
    about = "GitBook 书稿导入工具（P2a：SUMMARY 解析与 TOC v1 输出）"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 解析 SUMMARY.md 并写出 TOC v1 文档。
    Nav(NavArgs),
}

#[derive(Args)]
struct NavArgs {
    /// 书稿根目录（只读）。
    #[arg(long)]
    source: PathBuf,
    /// SUMMARY.md 路径；相对路径按 --source 解析。
    #[arg(long, default_value = "SUMMARY.md")]
    summary: PathBuf,
    /// 多书 slug，写入 TocDocument.book，并用于默认输出文件名。
    #[arg(long)]
    book: Option<String>,
    /// 语言码，仅用于默认输出文件名 toc.<lang>.json。
    #[arg(long)]
    lang: Option<String>,
    /// 输出文件；省略时按 book/lang 推导。
    #[arg(long)]
    output: Option<PathBuf>,
    /// 诊断输出格式。
    #[arg(long, value_enum, default_value = "text")]
    format: OutputFormat,
    /// 不写文件，重新生成后与现有输出逐字节比较。
    #[arg(long)]
    check: bool,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

fn main() {
    let cli = Cli::parse();
    let code = match run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            1
        }
    };
    std::process::exit(code);
}

fn run(cli: Cli) -> Result<i32> {
    match cli.command {
        Command::Nav(args) => run_nav(args),
    }
}

fn run_nav(args: NavArgs) -> Result<i32> {
    if let Some(book) = &args.book {
        if !is_identifier(book) {
            return usage(format!(
                "--book 必须匹配 ^[A-Za-z0-9][A-Za-z0-9_-]*$：{book}"
            ));
        }
    }
    if let Some(lang) = &args.lang {
        if !is_identifier(lang) {
            return usage(format!(
                "--lang 必须匹配 ^[A-Za-z0-9][A-Za-z0-9_-]*$：{lang}"
            ));
        }
    }

    let source = args.source.clone();
    if !source.is_dir() {
        return Err(anyhow::anyhow!(
            "源目录不存在或不是目录: {}",
            source.display()
        ));
    }

    let summary_path = if args.summary.is_absolute() {
        args.summary.clone()
    } else {
        source.join(&args.summary)
    };
    let summary_label = summary_label(&summary_path, &source);
    let output_path = args.output.clone().unwrap_or_else(|| default_output(&args));

    let summary_text = match fs::read_to_string(&summary_path) {
        Ok(text) => text,
        Err(error) => {
            let diagnostic = Diagnostic::error(
                "GB005",
                &summary_label,
                None,
                format!("无法读取 SUMMARY: {error}"),
            );
            print_diagnostics(std::slice::from_ref(&diagnostic), args.format);
            println!("source: {}", source.display());
            println!("summary: {summary_label}");
            println!("diagnostics: 1 errors, 0 warnings");
            println!("by code: GB005=1");
            return Ok(1);
        }
    };

    let mut parsed = parse_summary_with_options(
        &summary_text,
        &ParseOptions {
            source_root: &source,
            summary_label: &summary_label,
        },
    );

    let mut document = TocDocument::new(parsed.groups.clone());
    document.book = args.book.clone();
    document.title = args.book.clone();

    let valid = if parsed.groups.is_empty() {
        parsed.diagnostics.push(Diagnostic::error(
            "GB008",
            &summary_label,
            None,
            "SUMMARY 未产生任何有效分组",
        ));
        false
    } else {
        match document.validate() {
            Ok(()) => true,
            Err(error) => {
                parsed.diagnostics.push(Diagnostic::error(
                    "GB008",
                    &summary_label,
                    None,
                    format!("生成的 TOC 未通过 v1 校验: {error}"),
                ));
                false
            }
        }
    };

    let generated = document
        .to_json_pretty()
        .context("序列化 TOC v1 文档失败")?;

    let mut status = None;
    let mut status_code = 0;

    if valid {
        if args.check {
            match fs::read(&output_path) {
                Ok(existing) if existing == generated.as_bytes() => {
                    status = Some(format!("check: ok ({})", output_path.display()));
                }
                Ok(_) => {
                    status = Some(format!("check: mismatch ({})", output_path.display()));
                    status_code = 1;
                }
                Err(error) => {
                    status = Some(format!(
                        "check: missing or unreadable ({}): {error}",
                        output_path.display()
                    ));
                    status_code = 1;
                }
            }
        } else {
            if let Some(parent) = output_path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .with_context(|| format!("创建输出目录失败: {}", parent.display()))?;
                }
            }
            fs::write(&output_path, generated.as_bytes())
                .with_context(|| format!("写入输出文件失败: {}", output_path.display()))?;
            status = Some(format!("wrote: {}", output_path.display()));
        }
    }

    print_diagnostics(&parsed.diagnostics, args.format);
    print_summary(&source, &summary_label, &parsed);
    if let Some(status) = status {
        println!("{status}");
    }

    Ok(exit_code(&parsed.diagnostics).max(status_code))
}

fn print_diagnostics(diagnostics: &[Diagnostic], format: OutputFormat) {
    for diagnostic in diagnostics {
        match format {
            OutputFormat::Text => eprintln!("{}", diagnostic.to_text_line()),
            OutputFormat::Json => eprintln!("{}", diagnostic.to_json_line()),
        }
    }
}

fn print_summary(source: &Path, summary_label: &str, parsed: &ParsedSummary) {
    println!("source: {}", source.display());
    println!("summary: {summary_label}");
    println!("pages: {}", parsed.pages.len());
    println!("section indexes: {}", parsed.indexes.len());
    println!("groups: {}", parsed.group_count());
    println!("top-level groups: {}", parsed.groups.len());
    println!("anchors: {}", parsed.anchor_count());
    println!(
        "diagnostics: {} errors, {} warnings",
        parsed.error_count(),
        parsed.warning_count()
    );
    let counts = parsed.counts_by_code();
    if counts.is_empty() {
        println!("by code: none");
    } else {
        let text = counts
            .iter()
            .map(|(code, count)| format!("{code}={count}"))
            .collect::<Vec<_>>()
            .join(", ");
        println!("by code: {text}");
    }
}

fn exit_code(diagnostics: &[Diagnostic]) -> i32 {
    let mut code = 0;
    for diagnostic in diagnostics {
        if diagnostic.severity == Severity::Error {
            if diagnostic.code == "GB001" || diagnostic.code == "GB002" {
                return 3;
            }
            code = 1;
        }
    }
    code
}

fn usage(message: impl std::fmt::Display) -> Result<i32> {
    eprintln!("用法错误: {message}");
    Ok(2)
}

fn is_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn default_output(args: &NavArgs) -> PathBuf {
    let name = match (&args.book, &args.lang) {
        (Some(book), Some(lang)) => format!("toc.doc.{book}.{lang}.json"),
        (Some(book), None) => format!("toc.doc.{book}.json"),
        (None, Some(lang)) => format!("toc.{lang}.json"),
        (None, None) => "toc.json".to_string(),
    };
    PathBuf::from(name)
}

fn summary_label(path: &Path, source: &Path) -> String {
    match path.strip_prefix(source) {
        Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
        Err(_) => path.display().to_string(),
    }
}
