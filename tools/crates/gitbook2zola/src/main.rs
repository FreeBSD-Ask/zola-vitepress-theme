#![forbid(unsafe_code)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "重复版本来自上游传递依赖，已在 tools/deny.toml skip 登记"
)]
#![expect(clippy::print_stdout, clippy::print_stderr, reason = "CLI 正常输出")]

//! `gitbook2zola` — `GitBook` importer CLI.
//!
//! `nav` parses `SUMMARY.md`, validates link targets, and writes a TOC v1
//! document. `build` materializes a stock-Zola site (content, section
//! indexes, `toc.json`, `zola.toml`, `build.sh`, `pagefind.yml`) with heading
//! IDs/numbering, link rewriting, static assets and pages missing from
//! SUMMARY.md, plus HTML sanitizing (`--html`, strict by default), `LANGS.md`
//! multilingual sites, the `--book` slug prefix and Pagefind indexing in
//! `build.sh`.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use gitbook2zola_core::build::{
    AssetMode, BuildError, BuildOptions, BuildReport, HtmlMode, LanguageBuild, MultilingualBuild,
    materialize,
};
use gitbook2zola_core::langs::{LangSpec, is_safe_lang_code, parse_langs};
use gitbook2zola_core::markdown;
use gitbook2zola_core::multidoc;
use gitbook2zola_core::{
    Diagnostic, ParseOptions, ParsedSummary, Severity, parse_summary_with_options,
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
    /// 把 SUMMARY.md 书稿物化成 stock Zola 能构建的最小站点；
    /// 给出 `--config` 时切换为多书聚合模式。
    Build(Box<BuildArgs>),
    /// 生成或校验逐文件 sha256 清单（parity 基线）。
    Parity(ParityArgs),
}

#[derive(Args)]
struct ParityArgs {
    /// `manifest`：为目录生成清单到 stdout；`check`：按清单校验目录。
    #[arg(value_enum)]
    mode: ParityMode,
    /// `manifest` 模式为被扫描的目录；`check` 模式为清单文件。
    input: PathBuf,
    /// `check` 模式为被比较的目录。
    directory: Option<PathBuf>,
    /// `manifest` 与 `check` 模式：先把换行统一为 LF 再哈希/比较。
    ///
    /// 跨 CRLF/LF 检出比较时，清单与目录两侧都要带这个开关（清单用归一后的
    /// 摘要生成，校验时再归一实际字节）。
    #[arg(long)]
    normalize_eol: bool,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ParityMode {
    Manifest,
    Check,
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
    /// 语言码，仅用于默认输出文件名 toc.`<lang>`.json。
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
#[expect(
    clippy::struct_excessive_bools,
    reason = "clap 参数结构：每个布尔字段对应一个独立的 CLI 开关"
)]
struct BuildArgs {
    /// 书稿根目录（只读）；多书模式改用 --config/--sources。
    #[arg(long)]
    source: Option<PathBuf>,
    /// SUMMARY.md 路径；相对路径按 --source 解析。
    #[arg(long, default_value = "SUMMARY.md")]
    summary: PathBuf,
    /// 站点输出目录；必须位于 --source 之外。
    #[arg(long)]
    output: PathBuf,
    /// 站点 `base_url，写入生成的` zola.toml。
    #[arg(long, default_value = "")]
    base_url: String,
    /// 多书 slug：写入 toc.json 的 book 字段，并给页面键、静态资源目录与导航键加 `<slug>/` 前缀。
    #[arg(long)]
    book: Option<String>,
    /// 站点标题；省略时取根 README 的首个 H1，再回退首个分组标题。
    #[arg(long)]
    title: Option<String>,
    /// 默认语言码，写入生成的 zola.toml；`auto` 按站点标题自动判断
    /// （假名/谚文/汉字/拉丁），省略时保持 Zola 的 en。
    #[arg(long)]
    lang: Option<String>,
    /// 站点级静态资源目录；目录内全部普通文件按相对路径复制到 static/，
    /// 拒绝符号链接。图标文件名由预设的 logo/favicon 指定，构建器不猜文件名。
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
    /// 跳过来自 Git 提交时间的 date/updated。
    #[arg(long)]
    no_git: bool,
    /// 多书模式：书稿目录缺失时按 docs.json 的 repo 完整克隆（页面的 date/updated
    /// 依赖完整提交历史，不能用 --depth 1）。正常走子模块，不需要它。
    #[arg(long)]
    auto_clone: bool,
    /// 多书模式：docs.json 路径（顶层数组或 {"docs": [...]}）。
    #[arg(long)]
    config: Option<PathBuf>,
    /// 多书模式：各书 checkout 的父目录。
    #[arg(long)]
    sources: Option<PathBuf>,
    /// 多书模式：主题根目录（提供 fonts.css、pagefind.yml 与 themes 挂载源）。
    #[arg(long)]
    theme_path: Option<PathBuf>,
    /// 多书模式：站点配置 TOML（标题、导航、社交链接、页脚、首页正文）。
    #[arg(long)]
    site_config: Option<PathBuf>,
    /// 多书模式：转换器预设；只用于无 README 书稿的兜底标题。
    #[arg(long)]
    preset: Option<PathBuf>,
    /// 多书模式：标记跳过内联关键字体（内联字体本就不生成；按页预加载子集始终写出）。
    #[arg(long)]
    no_critical_fonts: bool,
    /// 多书模式：并行书目数；当前顺序执行以保证确定性。
    #[arg(long, default_value_t = 1)]
    jobs: usize,
    /// 多书模式：构建后与参考产物逐文件比对（sha256），有差异时退出 1。
    #[arg(long)]
    parity: Option<PathBuf>,
    /// 多书比对：先统一换行再比较（跨平台复算用）。
    #[arg(long)]
    parity_eol: bool,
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

/// Validate `--base-url` for both the single-book and multi-book builders.
/// Only `http://` or `https://` URLs without control characters or inner
/// whitespace are accepted.
fn checked_base_url(raw: &str) -> Result<&str, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !(trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(format!("--base-url 必须是 http:// 或 https:// URL：{raw}"));
    }
    Ok(trimmed)
}

// Return `ExitCode` instead of `std::process::exit`: `process::exit` skips
// C/Rust atexit handlers, which prevented LLVM profile runtime from writing
// `.profraw` data for child processes invoked by integration tests.
fn main() -> ExitCode {
    let cli = Cli::parse();
    let code = match run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            1
        }
    };
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

fn run(cli: Cli) -> Result<i32> {
    match cli.command {
        Command::Nav(args) => run_nav(&args),
        Command::Build(args) => run_build(&args),
        Command::Parity(args) => run_parity(args),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "nav 子命令的参数校验、解析与输出是线性早退流程，拆分会打散错误码分支"
)]
fn run_nav(args: &NavArgs) -> Result<i32> {
    if let Some(book) = &args.book
        && !is_identifier(book)
    {
        return Ok(usage(format!(
            "--book 必须匹配 ^[A-Za-z0-9][A-Za-z0-9_-]*$：{book}"
        )));
    }
    if let Some(lang) = &args.lang
        && !is_safe_lang_code(lang)
    {
        return Ok(usage(format!(
            "--lang 必须是 BCP 47 形式的语言代码（如 zh、zh-CN、pt-BR）：{lang}"
        )));
    }

    let source = args.source.clone();
    if !source.is_dir() {
        return Ok(usage(format!(
            "源目录不存在或不是目录: {}",
            source.display()
        )));
    }

    let summary_path = if args.summary.is_absolute() {
        args.summary.clone()
    } else {
        source.join(&args.summary)
    };
    let summary_label = summary_label(&summary_path, &source);
    let output_path = args.output.clone().unwrap_or_else(|| default_output(args));

    // The book checkout is read-only: both the SUMMARY input and the TOC
    // output must stay outside it (the output must never become a build input
    // on the next run). `multidoc::absolute` resolves the deepest existing
    // ancestor, so a not-yet-created output file and symlinked/junctioned
    // parents are compared by their real location.
    let source_abs = fs::canonicalize(&source)
        .with_context(|| format!("无法解析源目录: {}", source.display()))?;
    let summary_abs = fs::canonicalize(&summary_path)
        .with_context(|| format!("无法解析 SUMMARY 路径: {}", summary_path.display()))?;
    if !summary_abs.starts_with(&source_abs) {
        return Ok(unsafe_usage(format!(
            "--summary 必须位于 --source 之内: {}",
            summary_path.display()
        )));
    }
    let output_abs = multidoc::absolute(&output_path)
        .with_context(|| format!("无法解析输出路径: {}", output_path.display()))?;
    if output_abs
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Ok(unsafe_usage(format!(
            "--output 无法安全归一化: {}",
            output_path.display()
        )));
    }
    if output_abs.starts_with(&source_abs) || source_abs.starts_with(&output_abs) {
        return Ok(unsafe_usage(format!(
            "--output 不能与 --source 重叠: {}",
            output_path.display()
        )));
    }
    if let Ok(metadata) = fs::symlink_metadata(&output_abs)
        && metadata.file_type().is_symlink()
    {
        return Ok(unsafe_usage(format!(
            "--output 不能是符号链接: {}",
            output_path.display()
        )));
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
    document.book.clone_from(&args.book);
    document.title.clone_from(&args.title);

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
            if let Some(parent) = output_abs.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)
                    .with_context(|| format!("创建输出目录失败: {}", parent.display()))?;
            }
            // Re-check after creating parents: a symlink/junction could have
            // been swapped in between the first check and the write.
            let final_output = multidoc::absolute(&output_abs)
                .with_context(|| format!("无法解析输出路径: {}", output_abs.display()))?;
            if final_output.starts_with(&source_abs) || source_abs.starts_with(&final_output) {
                return Ok(unsafe_usage(format!(
                    "--output 不能与 --source 重叠: {}",
                    output_path.display()
                )));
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

#[expect(
    clippy::too_many_lines,
    reason = "build 子命令的单书/多语言/多书三条路径共享参数校验与输出，拆分会打散线性早退流程"
)]
fn run_build(args: &BuildArgs) -> Result<i32> {
    if args.config.is_some() {
        let mut single_only = Vec::new();
        if args.source.is_some() {
            single_only.push("--source");
        }
        if args.book.is_some() {
            single_only.push("--book");
        }
        if args.title.is_some() {
            single_only.push("--title");
        }
        if args.lang.is_some() {
            single_only.push("--lang");
        }
        if args.summary != Path::new("SUMMARY.md") {
            single_only.push("--summary");
        }
        if !matches!(args.assets, AssetModeArg::Referenced) {
            single_only.push("--assets");
        }
        if !single_only.is_empty() {
            return Ok(usage(format!(
                "多书模式（--config）不接受单书参数 {}，请移除或改用单书 --source 模式",
                single_only.join("、")
            )));
        }
        return run_multidoc(args);
    }
    let mut multi_only = Vec::new();
    if args.sources.is_some() {
        multi_only.push("--sources");
    }
    if args.auto_clone {
        multi_only.push("--auto-clone");
    }
    if !multi_only.is_empty() {
        return Ok(usage(format!(
            "单书模式（--source）不接受多书参数 {}，请改用 --config 模式或移除",
            multi_only.join("、")
        )));
    }
    if args.source.is_none() {
        return Ok(usage("单书模式必须给 --source，或多书模式给 --config"));
    }
    if let Some(book) = &args.book
        && !is_identifier(book)
    {
        return Ok(usage(format!(
            "--book 必须匹配 ^[A-Za-z0-9][A-Za-z0-9_-]*$：{book}"
        )));
    }
    if let Some(lang) = &args.lang
        && lang != "auto"
        && !is_safe_lang_code(lang)
    {
        return Ok(usage(format!(
            "--lang 必须是 auto 或 BCP 47 形式的语言代码（如 zh、zh-CN、pt-BR）：{lang}"
        )));
    }
    if let Some(site_assets) = &args.site_assets
        && !site_assets.is_dir()
    {
        return Ok(usage(format!(
            "--site-assets 必须是目录: {}",
            site_assets.display()
        )));
    }
    let base_url = match checked_base_url(&args.base_url) {
        Ok(value) => value,
        Err(message) => return Ok(usage(message)),
    };

    let source = args.source.clone().unwrap_or_default();
    if !source.is_dir() {
        return Ok(usage(format!(
            "源目录不存在或不是目录: {}",
            source.display()
        )));
    }
    let source_abs = fs::canonicalize(&source)
        .with_context(|| format!("无法解析源目录: {}", source.display()))?;

    // LANGS.md switches the build to a multilingual site. Each language
    // directory has its own SUMMARY.md resolved against that directory, so the
    // resulting keys are language-less and can be compared across languages.
    let mut languages: Vec<ParsedLanguage> = Vec::new();
    let mut language_diagnostics: Vec<Diagnostic> = Vec::new();
    let mut default_language_index = 0usize;
    let langs_path = source_abs.join("LANGS.md");
    let multilingual_mode = langs_path.is_file();
    if multilingual_mode {
        let langs_real = fs::canonicalize(&langs_path)
            .with_context(|| format!("无法解析 LANGS.md 路径: {}", langs_path.display()))?;
        if !langs_real.starts_with(&source_abs) {
            return Ok(unsafe_usage("LANGS.md 解析到书稿之外"));
        }
        let langs_text = match fs::read_to_string(&langs_path) {
            Ok(text) => text,
            Err(error) => {
                return Ok(report_langs_read_error(&source, &error));
            }
        };
        let (specs, mut diagnostics) = parse_langs(&langs_text, "LANGS.md");
        language_diagnostics.append(&mut diagnostics);
        if specs.is_empty() {
            print_diagnostics(&language_diagnostics, OutputFormat::Text);
            return Ok(usage("LANGS.md 中没有有效的语言目录"));
        }
        let default_code = match args.lang.as_deref().filter(|code| *code != "auto") {
            Some(code) => {
                if !specs.iter().any(|spec| spec.code == code) {
                    print_diagnostics(&language_diagnostics, OutputFormat::Text);
                    return Ok(usage(format!("--lang 不在 LANGS.md 中: {code}")));
                }
                code
            }
            None => specs.first().map_or("", |spec| spec.code.as_str()),
        };
        default_language_index = specs
            .iter()
            .position(|spec| spec.code == default_code)
            .unwrap_or(0);

        for spec in specs {
            let language_root = source_abs.join(&spec.code);
            let Ok(language_real) = fs::canonicalize(&language_root) else {
                print_diagnostics(&language_diagnostics, OutputFormat::Text);
                return Ok(usage(format!("LANGS.md 中的语言目录不存在: {}", spec.code)));
            };
            if !language_real.starts_with(&source_abs) || !language_real.is_dir() {
                print_diagnostics(&language_diagnostics, OutputFormat::Text);
                return Ok(usage(format!(
                    "语言目录不在书稿内或不是目录: {}",
                    spec.code
                )));
            }
            let summary_path = language_root.join("SUMMARY.md");
            let Ok(summary_real) = fs::canonicalize(&summary_path) else {
                print_diagnostics(&language_diagnostics, OutputFormat::Text);
                return Ok(usage(format!("语言目录缺少 SUMMARY.md: {}", spec.code)));
            };
            if !summary_real.starts_with(&source_abs) {
                print_diagnostics(&language_diagnostics, OutputFormat::Text);
                return Ok(usage(format!("语言 SUMMARY 解析到书稿之外: {}", spec.code)));
            }
            let label = format!("{}/SUMMARY.md", spec.code);
            let summary_text = match fs::read_to_string(&summary_path) {
                Ok(text) => text,
                Err(error) => {
                    language_diagnostics.push(Diagnostic::error(
                        "GB005",
                        &label,
                        None,
                        format!("无法读取 SUMMARY: {error}"),
                    ));
                    print_diagnostics(&language_diagnostics, OutputFormat::Text);
                    println!("source: {}", source.display());
                    println!("summary: {label}");
                    println!(
                        "diagnostics: {} errors, {} warnings",
                        language_diagnostics
                            .iter()
                            .filter(|item| item.is_error())
                            .count(),
                        language_diagnostics
                            .iter()
                            .filter(|item| !item.is_error())
                            .count()
                    );
                    return Ok(exit_code(&language_diagnostics));
                }
            };
            let mut parsed = parse_summary_with_options(
                &summary_text,
                &ParseOptions {
                    source_root: &language_root,
                    summary_label: &label,
                },
            );
            // The reference converter skips an unsafe link and keeps
            // converting; the diagnostic stays visible.
            Diagnostic::downgrade_unsafe_scheme(&mut parsed.diagnostics);
            if parsed.groups.is_empty() {
                parsed.diagnostics.push(Diagnostic::error(
                    "GB008",
                    &label,
                    None,
                    "SUMMARY 未产生任何有效分组",
                ));
            }
            let summary_title = markdown::first_heading(&summary_text);
            let title = if summary_title.is_empty() {
                spec.label.clone()
            } else {
                summary_title
            };
            if !parsed.groups.is_empty() {
                let mut document = TocDocument::new(parsed.groups.clone());
                document.book.clone_from(&args.book);
                document.title = Some(title.clone());
                if let Err(error) = document.validate() {
                    parsed.diagnostics.push(Diagnostic::error(
                        "GB008",
                        &label,
                        None,
                        format!("生成的 TOC 未通过 v1 校验: {error}"),
                    ));
                }
            }
            languages.push(ParsedLanguage {
                spec,
                parsed,
                title,
            });
        }

        // A language that could not be read still participates in the
        // diagnostic summary; stop before writing any output.
        let mut all_diagnostics = language_diagnostics.clone();
        for language in &languages {
            all_diagnostics.extend(language.parsed.diagnostics.iter().cloned());
        }
        if all_diagnostics.iter().any(Diagnostic::is_error) {
            let Some(selected) = languages.get(default_language_index) else {
                return Ok(usage("内部错误：默认语言索引越界"));
            };
            let mut summary = selected.parsed.clone();
            summary.diagnostics.clone_from(&all_diagnostics);
            print_diagnostics(&all_diagnostics, OutputFormat::Text);
            print_summary(&source, "LANGS.md", &summary);
            println!("languages: {}", languages.len());
            return Ok(exit_code(&all_diagnostics));
        }
    }

    // Same read-only boundary as `nav`: the book directory must not become a
    // parent or child of the generated site.
    let output_abs = multidoc::absolute(&args.output)
        .with_context(|| format!("无法解析输出路径: {}", args.output.display()))?;
    if output_abs
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Ok(unsafe_usage(format!(
            "--output 无法安全归一化: {}",
            args.output.display()
        )));
    }
    if output_abs.starts_with(&source_abs) || source_abs.starts_with(&output_abs) {
        return Ok(unsafe_usage(format!(
            "--output 不能与 --source 重叠: {}",
            args.output.display()
        )));
    }
    if let Ok(metadata) = fs::symlink_metadata(&output_abs) {
        if metadata.file_type().is_symlink() {
            return Ok(unsafe_usage(format!(
                "--output 不能是符号链接: {}",
                args.output.display()
            )));
        }
        if !metadata.is_dir() {
            return Ok(usage(format!(
                "--output 必须是目录: {}",
                args.output.display()
            )));
        }
    }

    // The preset carries the deploying site's identity (title, navigation,
    // language, icons, …). Load it once; an explicit `--preset` that cannot be
    // read is a hard error instead of a silent fallback to theme defaults.
    let preset = match args.preset.as_deref() {
        Some(path) => Some(gitbook2zola_core::preset::load(path)?),
        None => None,
    };

    // Single-language books keep the original path: `--summary` selects the
    // book and `--lang` only writes `default_language`.
    let mut single: Option<(String, ParsedSummary)> = None;
    if !multilingual_mode {
        let summary_path = if args.summary.is_absolute() {
            args.summary.clone()
        } else {
            source.join(&args.summary)
        };
        let summary_label = summary_label(&summary_path, &source);
        let summary_abs = fs::canonicalize(&summary_path)
            .with_context(|| format!("无法解析 SUMMARY 路径: {}", summary_path.display()))?;
        if !summary_abs.starts_with(&source_abs) {
            return Ok(unsafe_usage(format!(
                "--summary 必须位于 --source 之内: {}",
                summary_path.display()
            )));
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
        single = Some((summary_label, parsed));
    }

    let mut report: Option<BuildReport> = None;
    let mut status_code = 0;

    if let Some((summary_label, mut parsed)) = single {
        let title = match args
            .title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
        {
            Some(explicit) => explicit.to_string(),
            None => preset
                .as_ref()
                .and_then(|preset| preset.title.clone())
                .unwrap_or_else(|| site_title(None, &source_abs, &parsed)),
        };
        let mut document = TocDocument::new(parsed.groups.clone());
        document.book.clone_from(&args.book);
        document.title = Some(title.clone());
        if !parsed.groups.is_empty()
            && let Err(error) = document.validate()
        {
            parsed.diagnostics.push(Diagnostic::error(
                "GB008",
                &summary_label,
                None,
                format!("生成的 TOC 未通过 v1 校验: {error}"),
            ));
        }
        // The reference converter skips an unsafe link and keeps converting;
        // the diagnostic stays visible.
        Diagnostic::downgrade_unsafe_scheme(&mut parsed.diagnostics);
        if parsed.error_count() == 0 {
            let final_output = match create_output_dir(&output_abs, &source_abs, &args.output)? {
                OutputSetup::Ready(path) => path,
                OutputSetup::Exit(code) => return Ok(code),
            };
            let theme_root = args
                .theme_path
                .clone()
                .unwrap_or_else(|| PathBuf::from("."));
            let final_output = match check_theme_output(&final_output, &theme_root)? {
                OutputSetup::Ready(path) => path,
                OutputSetup::Exit(code) => return Ok(code),
            };

            let theme_name = multidoc::site::theme_name(&theme_root)?;
            let language = args
                .lang
                .as_deref()
                .filter(|code| *code != "auto")
                .map(str::to_string)
                .or_else(|| {
                    // `auto` only fills in a language when neither --lang nor
                    // the preset pins one; an explicit preset value wins.
                    if args.lang.as_deref() == Some("auto")
                        && preset
                            .as_ref()
                            .and_then(|preset| preset.default_language.as_deref())
                            .is_none()
                    {
                        Some(detect_language(&title).to_string())
                    } else {
                        None
                    }
                });
            let options = build_options(
                args,
                &source_abs,
                &final_output,
                base_url,
                &title,
                language.as_deref(),
                &theme_name,
                None,
                preset.as_ref(),
            );
            match materialize(&parsed, &options) {
                Ok(built) => {
                    report = Some(built);
                    // Book fix-ups: zero-width spaces, fenced blocks in
                    // nested list items, SUMMARY links in the body and the
                    // GitBook anchor style.
                    if let Err(error) = gitbook2zola_core::content_fixes::post_process_content(
                        &final_output.join("content"),
                    ) {
                        eprintln!("error: {error:#}");
                        status_code = 1;
                    }
                    if !link_theme(&final_output, &theme_root, &theme_name) {
                        eprintln!(
                            "提示: 无法把主题链接到 {}，请手动安装主题",
                            final_output.join("themes").display()
                        );
                        status_code = 1;
                    }
                }
                Err(BuildError::OutputNotEmpty(_)) => {
                    return Ok(usage(format!(
                        "输出目录非空，必须显式 --force: {}",
                        args.output.display()
                    )));
                }
                Err(BuildError::OutputNotDirectory(_)) => {
                    return Ok(usage(format!(
                        "--output 必须是目录: {}",
                        args.output.display()
                    )));
                }
                Err(error) => {
                    eprintln!("error: {error:#}");
                    status_code = 1;
                }
            }
        }

        if let Some(built) = &report {
            parsed.diagnostics.extend(built.diagnostics.iter().cloned());
        }

        print_diagnostics(&parsed.diagnostics, OutputFormat::Text);
        print_summary(&source, &summary_label, &parsed);
        if let Some(report) = &report {
            print_build_report(report, &args.output);
        }
        return Ok(exit_code(&parsed.diagnostics).max(status_code));
    }

    // Multilingual build. All languages parsed successfully above.
    let Some(default_language) = languages.get(default_language_index) else {
        return Ok(usage("内部错误：默认语言索引越界"));
    };
    // Zola rejects a default-language `title` that duplicates the top-level
    // one, so the default language's SUMMARY title becomes the site title and
    // other languages keep their own `[languages.<code>]` title.
    let title = match args
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
    {
        Some(explicit) => explicit.to_string(),
        None => preset
            .as_ref()
            .and_then(|preset| preset.title.clone())
            .unwrap_or_else(|| default_language.title.clone()),
    };
    let language_builds: Vec<LanguageBuild<'_>> = languages
        .iter()
        .map(|language| LanguageBuild {
            spec: &language.spec,
            title: &language.title,
            parsed: &language.parsed,
        })
        .collect();
    let multilingual = MultilingualBuild {
        default: &default_language.spec.code,
        languages: &language_builds,
    };

    let final_output = match create_output_dir(&output_abs, &source_abs, &args.output)? {
        OutputSetup::Ready(path) => path,
        OutputSetup::Exit(code) => return Ok(code),
    };
    let theme_root = args
        .theme_path
        .clone()
        .unwrap_or_else(|| PathBuf::from("."));
    let final_output = match check_theme_output(&final_output, &theme_root)? {
        OutputSetup::Ready(path) => path,
        OutputSetup::Exit(code) => return Ok(code),
    };
    let theme_name = multidoc::site::theme_name(&theme_root)?;
    let options = build_options(
        args,
        &source_abs,
        &final_output,
        base_url,
        &title,
        Some(&default_language.spec.code),
        &theme_name,
        Some(&multilingual),
        preset.as_ref(),
    );
    match materialize(&default_language.parsed, &options) {
        Ok(built) => {
            report = Some(built);
            // Book fix-ups: zero-width spaces, fenced blocks in nested list
            // items, SUMMARY links in the body and the GitBook anchor style.
            if let Err(error) = gitbook2zola_core::content_fixes::post_process_content(
                &final_output.join("content"),
            ) {
                eprintln!("error: {error:#}");
                status_code = 1;
            }
            if !link_theme(&final_output, &theme_root, &theme_name) {
                eprintln!(
                    "提示: 无法把主题链接到 {}，请手动安装主题",
                    final_output.join("themes").display()
                );
                status_code = 1;
            }
        }
        Err(BuildError::OutputNotEmpty(_)) => {
            return Ok(usage(format!(
                "输出目录非空，必须显式 --force: {}",
                args.output.display()
            )));
        }
        Err(BuildError::OutputNotDirectory(_)) => {
            return Ok(usage(format!(
                "--output 必须是目录: {}",
                args.output.display()
            )));
        }
        Err(error) => {
            eprintln!("error: {error:#}");
            status_code = 1;
        }
    }

    let mut all_diagnostics = language_diagnostics;
    for language in &languages {
        all_diagnostics.extend(language.parsed.diagnostics.iter().cloned());
    }
    if let Some(built) = &report {
        all_diagnostics.extend(built.diagnostics.iter().cloned());
    }
    let mut summary = default_language.parsed.clone();
    summary.diagnostics.clone_from(&all_diagnostics);

    print_diagnostics(&all_diagnostics, OutputFormat::Text);
    print_summary(&source, "LANGS.md", &summary);
    println!("languages: {}", languages.len());
    if let Some(report) = &report {
        print_build_report(report, &args.output);
    }

    Ok(exit_code(&all_diagnostics).max(status_code))
}

/// `parity manifest` / `parity check`.
fn run_parity(args: ParityArgs) -> Result<i32> {
    match args.mode {
        ParityMode::Manifest => {
            print!(
                "{}",
                multidoc::parity::manifest_with_normalizers(&args.input, args.normalize_eol)?
            );
            Ok(0)
        }
        ParityMode::Check => {
            let Some(directory) = args.directory else {
                return Ok(usage("parity check 需要 <manifest> <dir>"));
            };
            // A manifest comparison has no `base_url` masking, but
            // `--normalize-eol` is honored by normalizing file bytes before
            // hashing (2026-12-30 审计 B33：此前该开关是空操作)。
            let report = multidoc::parity::check_manifest_with_normalizers(
                &args.input,
                &directory,
                args.normalize_eol,
            )?;
            println!("{}", report.summary());
            let mut unexpected: Vec<_> = report.unexpected().collect();
            unexpected.sort_by(|left, right| left.path.cmp(&right.path));
            for diff in unexpected.iter().take(20) {
                println!(
                    "diff: {} {:?} expected={} actual={}",
                    diff.path,
                    diff.kind,
                    diff.reference_sha256.as_deref().unwrap_or("-"),
                    diff.actual_sha256.as_deref().unwrap_or("-")
                );
            }
            if report.is_clean() {
                Ok(0)
            } else {
                println!("parity: FAILED ({} unexpected)", unexpected.len());
                Ok(1)
            }
        }
    }
}

/// Multi-book build (`build --config docs.json`).
fn run_multidoc(args: &BuildArgs) -> Result<i32> {
    let Some(config) = args.config.clone() else {
        return Ok(usage("多书模式必须给 --config"));
    };
    let sources = args
        .sources
        .clone()
        .unwrap_or_else(|| PathBuf::from("sources"));
    let theme_path = args
        .theme_path
        .clone()
        .unwrap_or_else(|| PathBuf::from("."));
    // The reference implementation strips one trailing slash so
    // `https://example.com/` and `https://example.com` build the same file.
    let raw_base = match checked_base_url(&args.base_url) {
        Ok(value) => value,
        Err(message) => return Ok(usage(message)),
    };
    let base_url = raw_base.trim_end_matches('/').to_string();
    if let Some(site_assets) = &args.site_assets
        && !site_assets.is_dir()
    {
        return Ok(usage(format!(
            "--site-assets 必须是目录: {}",
            site_assets.display()
        )));
    }
    let options = multidoc::MultiDocOptions {
        config,
        sources,
        output: args.output.clone(),
        base_url,
        theme_path,
        preset: args.preset.clone(),
        site_config: args.site_config.clone(),
        site_assets: args.site_assets.clone(),
        no_critical_fonts: args.no_critical_fonts,
        force: args.force,
        git_dates: !args.no_git,
        auto_clone: args.auto_clone,
        html_mode: args.html.into(),
    };

    if args.jobs > 1 {
        eprintln!("提示: --jobs 目前按顺序执行，以保证产物确定性");
    }

    match multidoc::build(&options) {
        Ok(report) => {
            for diagnostic in &report.diagnostics {
                eprintln!("{diagnostic}");
            }
            println!("books: {}", report.books);
            println!("pages: {}", report.pages);
            println!("unlisted pages: {}", report.unlisted);
            println!("static files: {}", report.static_files);
            if report.case_fixes > 0 {
                println!("case-insensitive links: {}", report.case_fixes);
            }
            if report.critical_fonts_skipped {
                println!(
                    "critical fonts: inline subsetting skipped by --no-critical-fonts (按页预加载子集已写出)"
                );
            }
            println!("wrote: {}", args.output.display());

            if let Some(reference) = &args.parity {
                let rules = multidoc::Normalizers {
                    normalize_eol: args.parity_eol,
                };
                let parity = multidoc::compare_trees(reference, &report.output, &rules)?;
                println!("{}", parity.summary());
                let mut unexpected: Vec<_> = parity.unexpected().collect();
                unexpected.sort_by(|left, right| left.path.cmp(&right.path));
                for diff in unexpected.iter().take(20) {
                    println!(
                        "diff: {} {:?} reference={} actual={}",
                        diff.path,
                        diff.kind,
                        diff.reference_sha256.as_deref().unwrap_or("-"),
                        diff.actual_sha256.as_deref().unwrap_or("-")
                    );
                }
                if !parity.is_clean() {
                    println!("parity: FAILED ({} unexpected)", unexpected.len());
                    return Ok(1);
                }
                println!("parity: ok");
            }
            Ok(0)
        }
        Err(multidoc::MultiDocError::OutputNotEmpty(path)) => {
            Ok(usage(format!("输出目录非空，必须显式 --force: {path}")))
        }
        Err(multidoc::MultiDocError::UnsafeOutput(path)) => {
            Ok(unsafe_usage(format!("拒绝删除不安全的输出目录: {path}")))
        }
        Err(multidoc::MultiDocError::ThemeSource(path)) => {
            Ok(unsafe_usage(format!("拒绝删除主题源目录: {path}")))
        }
        Err(error) => {
            eprintln!("error: {error:#}");
            Ok(1)
        }
    }
}

/// One language parsed from `LANGS.md` + `<dir>/SUMMARY.md`.
struct ParsedLanguage {
    spec: LangSpec,
    parsed: ParsedSummary,
    title: String,
}

#[expect(clippy::too_many_arguments)]
fn build_options<'a>(
    args: &'a BuildArgs,
    source_abs: &'a Path,
    output_abs: &'a Path,
    base_url: &'a str,
    title: &'a str,
    language: Option<&'a str>,
    theme_name: &'a str,
    multilingual: Option<&'a MultilingualBuild<'a>>,
    preset: Option<&'a gitbook2zola_core::preset::Preset>,
) -> BuildOptions<'a> {
    let theme_root = args
        .theme_path
        .clone()
        .unwrap_or_else(|| PathBuf::from("."));
    BuildOptions {
        source_root: source_abs,
        output_dir: output_abs,
        base_url,
        title,
        site_title: preset.map_or_default(|preset| preset.site_title().to_string()),
        preset,
        book: args.book.as_deref(),
        language,
        theme_name,
        multilingual,
        site_assets: args.site_assets.as_deref(),
        asset_mode: args.assets.into(),
        html_mode: args.html.into(),
        force: args.force,
        include_license_files: false,
        git_dates: !args.no_git,
        font_subsets: {
            let subsets = load_font_subsets(&theme_root);
            if subsets.is_empty() {
                None
            } else {
                Some(subsets)
            }
        },
    }
}

enum OutputSetup {
    Ready(PathBuf),
    Exit(i32),
}

fn create_output_dir(output_abs: &Path, source_abs: &Path, display: &Path) -> Result<OutputSetup> {
    fs::create_dir_all(output_abs)
        .with_context(|| format!("创建输出目录失败: {}", output_abs.display()))?;
    // Re-check after creating the output directory: a symlink/junction could
    // have been swapped in between the first check and the write.
    let final_output = multidoc::absolute(output_abs)
        .with_context(|| format!("无法解析输出路径: {}", output_abs.display()))?;
    if final_output.starts_with(source_abs) || source_abs.starts_with(&final_output) {
        eprintln!(
            "不安全输入: --output 不能与 --source 重叠: {}",
            display.display()
        );
        return Ok(OutputSetup::Exit(3));
    }
    Ok(OutputSetup::Ready(final_output))
}

/// Directories of a theme checkout that must never be a build output: the
/// delete-and-rebuild step would remove the theme's own sources.
const THEME_SOURCE_DIRS: &[&str] = &[
    ".github",
    "bin",
    "content",
    "docs",
    "licenses",
    "presets",
    "sass",
    "schema",
    "static",
    "templates",
    "themes",
    "tools",
];

/// Refuse an output directory that would clear a theme's own sources.
///
/// The reference implementation checks the same list: a `demo/` inside the
/// theme checkout is fine, but `--force` must never empty `templates/`,
/// `sass/`, `tools/` and the rest.
fn check_theme_output(output: &Path, theme_root: &Path) -> Result<OutputSetup> {
    if !theme_root.is_dir() {
        return Ok(OutputSetup::Ready(output.to_path_buf()));
    }
    let theme_root = multidoc::absolute(theme_root)
        .with_context(|| format!("无法解析主题目录: {}", theme_root.display()))?;
    let output = multidoc::absolute(output)
        .with_context(|| format!("无法解析输出路径: {}", output.display()))?;
    if output == theme_root || theme_root.starts_with(&output) {
        eprintln!(
            "不安全输入: --output 不能包含主题目录: {}",
            output.display()
        );
        return Ok(OutputSetup::Exit(3));
    }
    for name in THEME_SOURCE_DIRS {
        let protected = theme_root.join(name);
        if protected.is_dir() && output.starts_with(&protected) {
            eprintln!(
                "不安全输入: --output 不能位于主题源码目录内: {}",
                output.display()
            );
            return Ok(OutputSetup::Exit(3));
        }
    }
    Ok(OutputSetup::Ready(output))
}

/// Link the theme into the generated site.
///
/// Zola only finds a theme under `themes/<name>`; the reference converter
/// creates a link so the generated site builds straight away.
fn link_theme(output: &Path, theme_root: &Path, theme_name: &str) -> bool {
    if !multidoc::site::is_safe_theme_name(theme_name) {
        return false;
    }
    let dest = strip_verbatim_prefix(&output.join("themes").join(theme_name));
    let theme_root = match fs::canonicalize(theme_root) {
        Ok(resolved) => strip_verbatim_prefix(&resolved),
        Err(_) => theme_root.to_path_buf(),
    };
    if let Ok(meta) = fs::symlink_metadata(&dest) {
        // Existing link to the same theme checkout is fine; a link to another
        // checkout (or a dangling link) is replaced so repeated `--force`
        // builds never silently keep an older theme.
        let same_target = match fs::canonicalize(&dest) {
            Ok(existing) => strip_verbatim_prefix(&existing) == theme_root,
            Err(_) => false,
        };
        if same_target {
            return true;
        }
        #[cfg(windows)]
        let link_like = {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            meta.file_type().is_symlink()
                || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        };
        #[cfg(not(windows))]
        let link_like = meta.file_type().is_symlink();
        if link_like {
            if fs::remove_dir(&dest).is_err() && fs::remove_file(&dest).is_err() {
                return false;
            }
        } else {
            // A real directory the converter did not create: refuse rather
            // than delete or reuse someone else's copy of the theme.
            return false;
        }
    }
    // `mklink` is a Windows command and needs a native path; a POSIX-style
    // path would create a broken junction.
    let theme_root = theme_root.as_path();
    if let Some(parent) = dest.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    #[cfg(windows)]
    {
        // Prefer the safe API: a symlink needs Developer Mode or elevation, a
        // junction needs neither. Fall back to `mklink /J` only when both
        // paths are free of characters cmd.exe would re-parse; a path with
        // `&`, `%` or quotes could inject commands into the `cmd /C` line.
        if std::os::windows::fs::symlink_dir(theme_root, &dest).is_ok() {
            return true;
        }
        if !cmd_path_is_safe(&dest) || !cmd_path_is_safe(theme_root) {
            return false;
        }
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&dest)
            .arg(theme_root)
            .output()
            .is_ok_and(|output| output.status.success())
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(theme_root, &dest).is_ok()
    }
}

/// Strip the Windows verbatim prefix (`\\?\`) that `canonicalize` adds.
///
/// `cmd /C mklink /J` and some symlink APIs reject verbatim paths, so links
/// must be created from the ordinary drive-letter or UNC form.
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(text) = path.to_str() {
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// `cmd /C` 会重新解析命令行：含 cmd 元字符的路径不能安全地传给 `mklink`。
///
/// 含空格可以（Rust 会给参数加引号），但 `&`、`|`、`<`、`>`、`^`、`%`（环境
/// 变量展开，引号内也生效）、`!`、`"`、括号与换行在 cmd 里都有特殊含义。
#[cfg(any(windows, test))]
fn cmd_path_is_safe(path: &Path) -> bool {
    let Some(text) = path.to_str() else {
        return false;
    };
    !text.chars().any(|c| {
        matches!(
            c,
            '&' | '|' | '<' | '>' | '^' | '%' | '!' | '"' | '(' | ')' | '\r' | '\n'
        )
    })
}

/// Load the vendored font subset table of the theme.
fn load_font_subsets(theme_root: &Path) -> Vec<gitbook2zola_core::font_preload::FontSubset> {
    let css_path = theme_root.join("static").join("css").join("fonts.css");
    match fs::read_to_string(&css_path) {
        Ok(css) => gitbook2zola_core::font_preload::load_font_subsets(&css),
        Err(_) => Vec::new(),
    }
}

fn print_build_report(report: &BuildReport, output: &Path) {
    let content_files = report
        .pages
        .saturating_add(report.section_indexes)
        .saturating_add(report.unlisted_pages);
    println!("unlisted pages: {}", report.unlisted_pages);
    println!("content files: {content_files}");
    println!("static files: {}", report.static_files);
    println!("generated sections: {}", report.generated_sections);
    println!("wrote: {}", output.display());
}

fn report_langs_read_error(source: &Path, error: &std::io::Error) -> i32 {
    let diagnostic = Diagnostic::error(
        "GB005",
        "LANGS.md",
        None,
        format!("无法读取 LANGS.md: {error}"),
    );
    print_diagnostics(std::slice::from_ref(&diagnostic), OutputFormat::Text);
    println!("source: {}", source.display());
    println!("summary: LANGS.md");
    println!("diagnostics: 1 errors, 0 warnings");
    println!("by code: GB005=1");
    1
}

/// Resolve the site title: explicit `--title`, then the root README's first
/// H1, then the first non-empty SUMMARY group, then a neutral fallback.
fn site_title(explicit: Option<&str>, source: &Path, parsed: &ParsedSummary) -> String {
    if let Some(title) = explicit.map(str::trim).filter(|title| !title.is_empty()) {
        return title.to_string();
    }
    if let Some(index) = parsed.indexes.iter().find(|entry| entry.key == "_index.md")
        && let Ok(raw) = fs::read_to_string(source.join(&index.source_rel))
    {
        let heading = markdown::first_heading(&raw);
        if !heading.is_empty() {
            return heading;
        }
    }
    parsed
        .groups
        .iter()
        .find(|group| !group.title.is_empty())
        .map_or_else(|| "GitBook".to_string(), |group| group.title.clone())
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

fn usage(message: impl std::fmt::Display) -> i32 {
    eprintln!("用法错误: {message}");
    2
}

fn unsafe_usage(message: impl std::fmt::Display) -> i32 {
    eprintln!("不安全输入: {message}");
    3
}

/// Pick a default language from the site title. Kana and Hangul win over Han
/// so Japanese and Korean titles are not misread as Chinese; anything without
/// CJK script stays English (Zola's default). An explicit `--lang` or a
/// preset `default_language` always overrides this guess.
fn detect_language(title: &str) -> &'static str {
    if title.chars().any(is_kana) {
        "ja"
    } else if title.chars().any(is_hangul) {
        "ko"
    } else if title.chars().any(is_han) {
        "zh-CN"
    } else {
        "en"
    }
}

fn is_han(c: char) -> bool {
    matches!(
        u32::from(c),
        0x3400..=0x4dbf
            | 0x4e00..=0x9fff
            | 0xf900..=0xfaff
            | 0x20000..=0x2ebef
            | 0x30000..=0x323af
    )
}

fn is_kana(c: char) -> bool {
    matches!(u32::from(c), 0x3040..=0x30ff | 0x31f0..=0x31ff | 0xff66..=0xff9f)
}

fn is_hangul(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x11ff | 0x3130..=0x318f | 0xac00..=0xd7af)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_language_from_the_site_title() {
        assert_eq!(detect_language("FreeBSD Handbook"), "en");
        assert_eq!(detect_language("Café 指南"), "zh-CN");
        assert_eq!(detect_language("FreeBSD 中文手册"), "zh-CN");
        assert_eq!(detect_language("はじめに"), "ja");
        assert_eq!(detect_language("FreeBSD ガイド"), "ja");
        assert_eq!(detect_language("한국어 안내"), "ko");
        assert_eq!(detect_language("12345"), "en");
    }

    #[test]
    fn cmd_path_safety_rejects_metacharacters() {
        for safe in ["C:\\Users\\demo\\site", "/tmp/a b/themes/t"] {
            assert!(cmd_path_is_safe(Path::new(safe)), "{safe}");
        }
        for unsafe_path in [
            "C:\\a&b\\site",
            "C:\\a|b",
            "C:\\a<b",
            "C:\\a>b",
            "C:\\a^b",
            "C:\\100%\\site",
            "C:\\a!b",
            "C:\\a\"b",
            "C:\\a(b)",
            "C:\\a\nb",
        ] {
            assert!(!cmd_path_is_safe(Path::new(unsafe_path)), "{unsafe_path:?}");
        }
    }

    #[test]
    fn site_title_prioritizes_explicit_then_skips_fenced_fake_h1_then_group() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(
            dir.path().join("README.md"),
            "```sh\n# Fake Heading In Fence\n```\n\n# **真实书标题**\n",
        )
        .expect("readme");
        let summary = "# 分组标题\n\n* [首页](README.md)\n";
        let parsed = gitbook2zola_core::parse_summary(summary, dir.path());

        assert_eq!(
            site_title(Some("  显式名称  "), dir.path(), &parsed),
            "显式名称"
        );
        assert_eq!(site_title(None, dir.path(), &parsed), "真实书标题");
        assert_eq!(site_title(Some("   "), dir.path(), &parsed), "真实书标题");

        let empty_dir = tempfile::tempdir().expect("empty dir");
        let group_summary = "# 分组标题\n\n* [官网](https://example.com)\n";
        let parsed_no_index = gitbook2zola_core::parse_summary(group_summary, empty_dir.path());
        assert_eq!(
            site_title(None, empty_dir.path(), &parsed_no_index),
            "分组标题",
            "missing README on disk falls back to first non-empty surviving group title"
        );
        let empty_summary = gitbook2zola_core::parse_summary("", empty_dir.path());
        assert_eq!(
            site_title(None, empty_dir.path(), &empty_summary),
            "GitBook",
            "no title sources falls back to neutral default"
        );
    }
}
