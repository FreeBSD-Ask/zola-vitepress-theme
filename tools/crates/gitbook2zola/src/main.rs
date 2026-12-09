#![forbid(unsafe_code)]

//! `gitbook2zola` — GitBook importer CLI.
//!
//! P2a implements `nav`: parse `SUMMARY.md`, validate link targets, and write
//! a TOC v1 document. P2b1 adds `build`: materialize the smallest stock-Zola
//! site (content, section indexes, `toc.json`, `zola.toml`, `build.sh`).
//! P2b2a adds heading IDs/numbering, link rewriting, static assets and pages
//! missing from SUMMARY.md. HTML sanitizing, `LANGS`, multi-book prefixes and
//! Pagefind belong to later phases.

use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use gitbook2zola_core::build::{
    materialize, AssetMode, BuildError, BuildOptions, BuildReport, HtmlMode,
};
use gitbook2zola_core::{
    parse_summary_with_options, Diagnostic, ParseOptions, ParsedSummary, Severity,
};
use zola_toc::TocDocument;

#[derive(Parser)]
#[command(
    name = "gitbook2zola",
    version,
    about = "GitBook 书稿导入工具（SUMMARY 解析、TOC v1 与最小站点物化）"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 解析 SUMMARY.md 并写出 TOC v1 文档。
    Nav(NavArgs),
    /// 把 SUMMARY.md 书稿物化成 stock Zola 能构建的最小站点。
    Build(BuildArgs),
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
    /// 人类可读标题，仅写入 TocDocument.title 供诊断使用。
    #[arg(long)]
    title: Option<String>,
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

#[derive(Args)]
struct BuildArgs {
    /// 书稿根目录（只读）。
    #[arg(long)]
    source: PathBuf,
    /// SUMMARY.md 路径；相对路径按 --source 解析。
    #[arg(long, default_value = "SUMMARY.md")]
    summary: PathBuf,
    /// 站点输出目录；必须位于 --source 之外。
    #[arg(long)]
    output: PathBuf,
    /// 站点 base_url，写入生成的 zola.toml。
    #[arg(long)]
    base_url: String,
    /// 多书 slug，写入 toc.json 的 book 字段（P2b2 再做路径前缀）。
    #[arg(long)]
    book: Option<String>,
    /// 站点标题；省略时取根 README 的首个 H1，再回退首个分组标题。
    #[arg(long)]
    title: Option<String>,
    /// 默认语言码，写入生成的 zola.toml；省略时保持 Zola 的 en。
    #[arg(long)]
    lang: Option<String>,
    /// 站点级品牌资源目录（logo.svg、favicon.ico）；覆盖书稿根的同名文件。
    #[arg(long)]
    site_assets: Option<PathBuf>,
    /// `.gitbook/assets` 复制模式：referenced 只复制正文引用（v1 默认），all 全量。
    #[arg(long, value_enum, default_value = "referenced")]
    assets: AssetModeArg,
    /// 原始 HTML 处理：strict 用白名单清洗（v1 默认），allow 原样放行。
    #[arg(long, value_enum, default_value = "strict")]
    html: HtmlModeArg,
    /// 输出目录非空时清掉本命令生成的条目（不删 themes/ 等其它内容）。
    #[arg(long)]
    force: bool,
    /// 已预留：P2b2 用它跳过来自 Git 提交时间的 date/updated。
    #[arg(long)]
    no_git: bool,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum AssetModeArg {
    All,
    Referenced,
}

impl From<AssetModeArg> for AssetMode {
    fn from(value: AssetModeArg) -> Self {
        match value {
            AssetModeArg::All => AssetMode::All,
            AssetModeArg::Referenced => AssetMode::Referenced,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum HtmlModeArg {
    Strict,
    Allow,
}

impl From<HtmlModeArg> for HtmlMode {
    fn from(value: HtmlModeArg) -> Self {
        match value {
            HtmlModeArg::Strict => HtmlMode::Strict,
            HtmlModeArg::Allow => HtmlMode::Allow,
        }
    }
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
        Command::Build(args) => run_build(args),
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
        return usage(format!("源目录不存在或不是目录: {}", source.display()));
    }

    let summary_path = if args.summary.is_absolute() {
        args.summary.clone()
    } else {
        source.join(&args.summary)
    };
    let summary_label = summary_label(&summary_path, &source);
    let output_path = args.output.clone().unwrap_or_else(|| default_output(&args));

    // The book checkout is read-only: both the SUMMARY input and the TOC
    // output must stay outside it (the output must never become a build input
    // on the next run). `canonicalize_lenient` resolves the deepest existing
    // ancestor, so a not-yet-created output file and symlinked/junctioned
    // parents are compared by their real location.
    let source_abs = fs::canonicalize(&source)
        .with_context(|| format!("无法解析源目录: {}", source.display()))?;
    let summary_abs = fs::canonicalize(&summary_path)
        .with_context(|| format!("无法解析 SUMMARY 路径: {}", summary_path.display()))?;
    if !summary_abs.starts_with(&source_abs) {
        return unsafe_usage(format!(
            "--summary 必须位于 --source 之内: {}",
            summary_path.display()
        ));
    }
    let output_abs = canonicalize_lenient(&output_path)
        .with_context(|| format!("无法解析输出路径: {}", output_path.display()))?;
    if output_abs
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return unsafe_usage(format!(
            "--output 无法安全归一化: {}",
            output_path.display()
        ));
    }
    if output_abs.starts_with(&source_abs) || source_abs.starts_with(&output_abs) {
        return unsafe_usage(format!(
            "--output 不能与 --source 重叠: {}",
            output_path.display()
        ));
    }
    if let Ok(metadata) = fs::symlink_metadata(&output_abs) {
        if metadata.file_type().is_symlink() {
            return unsafe_usage(format!(
                "--output 不能是符号链接: {}",
                output_path.display()
            ));
        }
    }
    let resolution_root = summary_path.parent().unwrap_or(&source);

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
            source_root: resolution_root,
            summary_label: &summary_label,
        },
    );

    let mut document = TocDocument::new(parsed.groups.clone());
    document.book = args.book.clone();
    document.title = args.title.clone();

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
            match fs::read(&output_abs) {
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
            if let Some(parent) = output_abs.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .with_context(|| format!("创建输出目录失败: {}", parent.display()))?;
                }
            }
            // Re-check after creating parents: a symlink/junction could have
            // been swapped in between the first check and the write.
            let final_output = canonicalize_lenient(&output_abs)
                .with_context(|| format!("无法解析输出路径: {}", output_abs.display()))?;
            if final_output.starts_with(&source_abs) || source_abs.starts_with(&final_output) {
                return unsafe_usage(format!(
                    "--output 不能与 --source 重叠: {}",
                    output_path.display()
                ));
            }
            fs::write(&final_output, generated.as_bytes())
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

fn run_build(args: BuildArgs) -> Result<i32> {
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
    if let Some(site_assets) = &args.site_assets {
        if !site_assets.is_dir() {
            return usage(format!(
                "--site-assets 必须是目录: {}",
                site_assets.display()
            ));
        }
    }
    let base_url = args.base_url.trim();
    if base_url.is_empty() || !(base_url.starts_with("http://") || base_url.starts_with("https://"))
    {
        return usage(format!(
            "--base-url 必须是 http:// 或 https:// URL：{}",
            args.base_url
        ));
    }

    let source = args.source.clone();
    if !source.is_dir() {
        return usage(format!("源目录不存在或不是目录: {}", source.display()));
    }
    let summary_path = if args.summary.is_absolute() {
        args.summary.clone()
    } else {
        source.join(&args.summary)
    };
    let summary_label = summary_label(&summary_path, &source);

    // Same read-only boundary as `nav`: the book directory must not become a
    // parent or child of the generated site.
    let source_abs = fs::canonicalize(&source)
        .with_context(|| format!("无法解析源目录: {}", source.display()))?;
    let summary_abs = fs::canonicalize(&summary_path)
        .with_context(|| format!("无法解析 SUMMARY 路径: {}", summary_path.display()))?;
    if !summary_abs.starts_with(&source_abs) {
        return unsafe_usage(format!(
            "--summary 必须位于 --source 之内: {}",
            summary_path.display()
        ));
    }
    let output_abs = canonicalize_lenient(&args.output)
        .with_context(|| format!("无法解析输出路径: {}", args.output.display()))?;
    if output_abs
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return unsafe_usage(format!(
            "--output 无法安全归一化: {}",
            args.output.display()
        ));
    }
    if output_abs.starts_with(&source_abs) || source_abs.starts_with(&output_abs) {
        return unsafe_usage(format!(
            "--output 不能与 --source 重叠: {}",
            args.output.display()
        ));
    }
    if let Ok(metadata) = fs::symlink_metadata(&output_abs) {
        if metadata.file_type().is_symlink() {
            return unsafe_usage(format!(
                "--output 不能是符号链接: {}",
                args.output.display()
            ));
        }
        if !metadata.is_dir() {
            return usage(format!("--output 必须是目录: {}", args.output.display()));
        }
    }
    let resolution_root = summary_path.parent().unwrap_or(&source);

    let summary_text = match fs::read_to_string(&summary_path) {
        Ok(text) => text,
        Err(error) => {
            let diagnostic = Diagnostic::error(
                "GB005",
                &summary_label,
                None,
                format!("无法读取 SUMMARY: {error}"),
            );
            print_diagnostics(std::slice::from_ref(&diagnostic), OutputFormat::Text);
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
            source_root: resolution_root,
            summary_label: &summary_label,
        },
    );

    if parsed.groups.is_empty() {
        parsed.diagnostics.push(Diagnostic::error(
            "GB008",
            &summary_label,
            None,
            "SUMMARY 未产生任何有效分组",
        ));
    }

    let title = site_title(args.title.as_deref(), &source_abs, &parsed);
    let mut document = TocDocument::new(parsed.groups.clone());
    document.book = args.book.clone();
    document.title = Some(title.clone());
    if !parsed.groups.is_empty() {
        if let Err(error) = document.validate() {
            parsed.diagnostics.push(Diagnostic::error(
                "GB008",
                &summary_label,
                None,
                format!("生成的 TOC 未通过 v1 校验: {error}"),
            ));
        }
    }

    let mut report: Option<BuildReport> = None;
    let mut status_code = 0;

    if parsed.error_count() == 0 {
        fs::create_dir_all(&output_abs)
            .with_context(|| format!("创建输出目录失败: {}", output_abs.display()))?;
        // Re-check after creating the output directory: a symlink/junction
        // could have been swapped in between the first check and the write.
        let final_output = canonicalize_lenient(&output_abs)
            .with_context(|| format!("无法解析输出路径: {}", output_abs.display()))?;
        if final_output.starts_with(&source_abs) || source_abs.starts_with(&final_output) {
            return unsafe_usage(format!(
                "--output 不能与 --source 重叠: {}",
                args.output.display()
            ));
        }

        // P2b1 emits no Git-derived `date`/`updated`; keep accepting the flag
        // so build scripts written for P2b2 do not change.
        let _ = args.no_git;

        let options = BuildOptions {
            source_root: &source_abs,
            output_dir: &final_output,
            base_url,
            title: &title,
            book: args.book.as_deref(),
            language: args.lang.as_deref(),
            site_assets: args.site_assets.as_deref(),
            asset_mode: args.assets.into(),
            html_mode: args.html.into(),
            force: args.force,
        };
        match materialize(&parsed, &options) {
            Ok(built) => report = Some(built),
            Err(BuildError::OutputNotEmpty(_)) => {
                return usage(format!(
                    "输出目录非空，必须显式 --force: {}",
                    args.output.display()
                ));
            }
            Err(BuildError::OutputNotDirectory(_)) => {
                return usage(format!("--output 必须是目录: {}", args.output.display()));
            }
            Err(error) => {
                eprintln!("error: {error:#}");
                status_code = 1;
            }
        }
    }

    // Build-stage diagnostics (links, assets, unlisted pages) join the parse
    // diagnostics so the summary and exit code see one stable list.
    if let Some(built) = &report {
        parsed.diagnostics.extend(built.diagnostics.iter().cloned());
    }

    print_diagnostics(&parsed.diagnostics, OutputFormat::Text);
    print_summary(&source, &summary_label, &parsed);
    if let Some(report) = &report {
        println!("unlisted pages: {}", report.unlisted_pages);
        println!(
            "content files: {}",
            report.pages + report.section_indexes + report.unlisted_pages
        );
        println!("static files: {}", report.static_files);
        println!("generated sections: {}", report.generated_sections);
        println!("wrote: {}", args.output.display());
    }

    Ok(exit_code(&parsed.diagnostics).max(status_code))
}

/// Resolve the site title: explicit `--title`, then the root README's first
/// H1, then the first non-empty SUMMARY group, then a neutral fallback.
fn site_title(explicit: Option<&str>, source: &Path, parsed: &ParsedSummary) -> String {
    if let Some(title) = explicit.map(str::trim).filter(|title| !title.is_empty()) {
        return title.to_string();
    }
    if let Some(index) = parsed.indexes.iter().find(|entry| entry.key == "_index.md") {
        if let Some(title) = first_h1(&source.join(&index.source_rel)) {
            return title;
        }
    }
    parsed
        .groups
        .iter()
        .find(|group| !group.title.is_empty())
        .map(|group| group.title.clone())
        .unwrap_or_else(|| "GitBook".to_string())
}

fn first_h1(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    for line in text.lines() {
        if let Some(title) = line.trim_end().strip_prefix("# ") {
            let title = title.trim();
            if !title.is_empty() {
                return Some(title.to_string());
            }
        }
    }
    None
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

fn unsafe_usage(message: impl std::fmt::Display) -> Result<i32> {
    eprintln!("不安全输入: {message}");
    Ok(3)
}

/// Canonicalize the deepest existing ancestor and re-append the missing tail.
///
/// `fs::canonicalize` fails for a not-yet-created output file, and on Windows
/// it returns a verbatim (`\\?\`) path, so comparing it with
/// `std::path::absolute` would silently accept an output inside the book.
fn canonicalize_lenient(path: &Path) -> Result<PathBuf> {
    let mut current = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(mut base) = fs::canonicalize(&current) {
            for part in suffix.iter().rev() {
                base.push(part);
            }
            return Ok(base);
        }
        let Some(name) = current.file_name().map(|name| name.to_os_string()) else {
            break;
        };
        suffix.push(name);
        if !current.pop() {
            break;
        }
    }
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    })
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
