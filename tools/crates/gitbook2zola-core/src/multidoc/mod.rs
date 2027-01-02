#![forbid(unsafe_code)]

//! Multi-book aggregation: turn several `GitBook` checkouts into one Zola site.
//!
//! The pipeline mirrors `bin/build-multidoc-demo.ts` step by step:
//!
//! 1. validate `docs.json` and read the site configuration;
//! 2. refuse unsafe output directories (the tree is deleted and rebuilt);
//! 3. convert each book into `.build/<slug>/` with the single-book converter;
//! 4. rewrite its front matter, prefix its links and sidebar, and add edit
//!    links — then move it to `content/<slug>/` and `static/<slug>/`;
//! 5. repair the merged content tree (zero-width, fences, SUMMARY links,
//!    anchors, empty links);
//! 6. emit the site files (`zola.toml`, home page, `toc.json`, `build.sh`,
//!    `pagefind.yml`, theme mount) and drop `.build/`.
//!
//! Every step keeps the reference implementation's file bytes; the only
//! deliberate deviation is that the book checkouts are never modified (the
//! case-insensitive link repair is reported, not written).

pub mod book;
pub mod docs;
pub mod emit;
pub mod nav;
pub mod parity;
pub mod rewrite;
pub mod site;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::build::{
    AssetMode as BuildAssetMode, BuildError, BuildOptions, HtmlMode, materialize_with_git_dates,
};
use crate::content_fixes::{FixError, walk_markdown_files};
use crate::font_preload::{
    DEFAULT_PRELOAD, FontSubset, load_font_subsets, page_preload_subsets, rendered_markdown_text,
    subsets_for_text,
};

pub use book::{BookModel, PageFonts, PageRecord, scan_book};
pub use docs::{AssetMode, DocSpec};
pub use nav::SectionNavGroup;
pub use parity::{Normalizers, ParityReport, compare_trees};
pub use site::SiteConfig;

use book::FrontMatter;
use docs::DocsError;
use nav::NavError;
use site::SiteError;

/// Directories of the theme checkout that must never be a build output: the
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

/// Fixed UI labels that appear in every page's first screen; their subsets are
/// added to every page so the chrome never falls back to a system face. These
/// are the English defaults plus the Chinese translation, covering the shipped
/// catalogs without tying the converter to one site's copy.
const CHROME_LABELS: &str = "Search Menu On this page Theme Light System Dark Copy Copied Previous Next Edit this page Last updated 搜索 目录 本页目录 主题 浅色 深色 跟随系统 复制 已复制 上一页 下一页 编辑此页 最后更新于";

/// Options for [`build`]. Paths may be relative; they are resolved once at the
/// start of the run.
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "命令行开关在 CLI 与选项结构之间一一映射，拆成枚举反而改变调用方接口"
)]
pub struct MultiDocOptions {
    /// Path to `docs.json`.
    pub config: PathBuf,
    /// Directory holding the book checkouts.
    pub sources: PathBuf,
    /// Directory where the aggregate site is generated.
    pub output: PathBuf,
    /// `base_url` written to `zola.toml`; empty falls back to localhost.
    pub base_url: String,
    /// Path of the theme checkout to mount.
    pub theme_path: PathBuf,
    /// Optional converter preset; only its `site_title` is used.
    pub preset: Option<PathBuf>,
    /// Optional `--site-config` TOML path.
    pub site_config: Option<PathBuf>,
    /// Site-level static asset directory. Every regular file below it is
    /// copied into the generated site's `static/` root; symbolic links are
    /// rejected. Icon file names are chosen by the site configuration
    /// (`logo`, `favicon`), never guessed by the builder.
    pub site_assets: Option<PathBuf>,
    /// Request skipping inline font subsetting (inline font subsetting is never
    /// embedded; per-page preload subsets are always
    /// written either way). Recorded in the build report.
    pub no_critical_fonts: bool,
    /// Remove previously generated entries from a non-empty output directory.
    pub force: bool,
    /// Read `date`/`updated` from git; disabled by `--no-git`.
    pub git_dates: bool,
    /// Fetch a missing book with a complete `git clone` (history required).
    pub auto_clone: bool,
    /// Raw HTML handling for every book, same option as the single-book CLI.
    pub html_mode: HtmlMode,
}

impl Default for MultiDocOptions {
    fn default() -> Self {
        Self {
            config: PathBuf::new(),
            sources: PathBuf::from("sources"),
            output: PathBuf::from("demo"),
            base_url: String::new(),
            theme_path: PathBuf::from("."),
            preset: None,
            site_config: None,
            site_assets: None,
            no_critical_fonts: false,
            force: false,
            git_dates: true,
            auto_clone: false,
            html_mode: HtmlMode::Strict,
        }
    }
}

/// What [`build`] produced, for the CLI summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiDocReport {
    /// Number of books converted.
    pub books: usize,
    /// Number of listed pages converted.
    pub pages: usize,
    /// Number of unlisted pages converted.
    pub unlisted: usize,
    /// Number of files copied into the generated `static/` tree.
    pub static_files: usize,
    /// Number of case-mismatched links reported by the source audit.
    pub case_fixes: usize,
    /// The inline-font subsetter is not ported; only per-page `font_preload` is written.
    pub critical_fonts_skipped: bool,
    /// Absolute output directory that was written.
    pub output: PathBuf,
    /// Warning lines collected while scanning and rewriting books.
    pub diagnostics: Vec<String>,
}

/// Errors that stop the aggregate build.
#[derive(Debug, Error)]
pub enum MultiDocError {
    /// `docs.json` could not be loaded or validated.
    #[error(transparent)]
    Docs(#[from] DocsError),
    /// The site configuration could not be loaded or validated.
    #[error(transparent)]
    Site(#[from] SiteError),
    /// A book checkout could not be scanned.
    #[error(transparent)]
    Book(#[from] book::BookError),
    /// Content repair failed on the merged tree.
    #[error(transparent)]
    Fix(#[from] FixError),
    /// The single-book converter or TOC validation failed.
    #[error(transparent)]
    Build(#[from] BuildError),
    /// Section navigation could not be built.
    #[error(transparent)]
    Nav(#[from] NavError),
    /// Tree parity comparison failed.
    #[error(transparent)]
    Parity(#[from] parity::ParityError),
    /// The output directory overlaps the workspace or sources.
    #[error("拒绝删除不安全的输出目录: {0}")]
    UnsafeOutput(String),
    /// `--site-assets` overlaps the generated `static/` directory.
    #[error("--site-assets 与生成的 static 目录重叠: {0}")]
    UnsafeSiteAssets(String),
    /// The output directory is non-empty and `--force` was not given.
    #[error("输出目录非空，必须显式 --force: {0}")]
    OutputNotEmpty(String),
    /// The output points into one of the theme's own source directories.
    #[error("拒绝删除主题源目录: {0}")]
    ThemeSource(String),
    /// A `repo` field is not an `owner/name` pair.
    #[error("docs.json 的仓库名不合法: {repo}")]
    InvalidRepo {
        /// Value of the rejected `repo` field.
        repo: String,
    },
    /// A book directory exists but is not an empty checkout target.
    #[error("目录存在但不是书稿: {path}（{title}）")]
    NotABook {
        /// Book title echoed in diagnostics.
        title: String,
        /// Directory that was rejected.
        path: String,
    },
    /// `git clone` of a missing book failed.
    #[error("克隆书稿失败: {repo}")]
    CloneFailed {
        /// Repository that failed to clone.
        repo: String,
    },
    /// An I/O operation failed.
    #[error("{0}")]
    Io(String),
    /// The book directory has no `SUMMARY.md`.
    #[error("{title}: SUMMARY.md not found in {path}")]
    MissingSummary {
        /// Book title echoed in diagnostics.
        title: String,
        /// Directory that was searched.
        path: String,
    },
    /// The single-book converter failed for a book.
    #[error("{title}: 转换失败")]
    Conversion {
        /// Book title that failed to convert.
        title: String,
    },
    /// A resolved book source directory escaped `--sources`.
    #[error("{title}: 源目录逃出 --sources: {dir}")]
    SourceEscape {
        /// Book title echoed in diagnostics.
        title: String,
        /// Escaping source directory.
        dir: String,
    },
    /// The converted book has no root `_index.md`.
    #[error("{title}: 转换后的书稿缺少 _index.md")]
    MissingRootIndex {
        /// Book title echoed in diagnostics.
        title: String,
    },
    /// A generated file could not be written.
    #[error("无法写入 {path}: {source}")]
    Write {
        /// Target path that failed.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
}

impl From<io::Error> for MultiDocError {
    fn from(error: io::Error) -> Self {
        MultiDocError::Io(error.to_string())
    }
}

fn write_file(path: &Path, content: &[u8]) -> Result<(), MultiDocError> {
    fs::write(path, content).map_err(|source| MultiDocError::Write {
        path: path.display().to_string(),
        source,
    })
}

fn write_text(path: &Path, content: &str) -> Result<(), MultiDocError> {
    write_file(path, content.as_bytes())
}

fn create_dir(path: &Path) -> Result<(), MultiDocError> {
    fs::create_dir_all(path).map_err(|source| MultiDocError::Write {
        path: path.display().to_string(),
        source,
    })
}

/// Entries owned by `build`: removed by `--force`, along with the generated
/// `toc.json` and `toc.doc.<slug>.json` files (other `toc.*.json`, such as a
/// hand-written `toc.notes.json`, are left untouched).
const GENERATED_ENTRIES: &[&str] = &[
    "content",
    "static",
    ".build",
    "zola.toml",
    "build.sh",
    "pagefind.yml",
];

/// Create the output skeleton, clearing only generated entries.
fn prepare_output(output: &Path, force: bool) -> Result<(), MultiDocError> {
    if let Ok(metadata) = fs::symlink_metadata(output) {
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(MultiDocError::Write {
                path: output.display().to_string(),
                source: io::Error::new(io::ErrorKind::InvalidInput, "输出路径已存在但不是目录"),
            });
        }
        let entries = fs::read_dir(output)
            .map_err(|source| MultiDocError::Write {
                path: output.display().to_string(),
                source,
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|source| MultiDocError::Write {
                path: output.display().to_string(),
                source,
            })?;
        if !entries.is_empty() {
            if !force {
                return Err(MultiDocError::OutputNotEmpty(output.display().to_string()));
            }
            for name in GENERATED_ENTRIES {
                remove_entry(&output.join(name))?;
            }
            for entry in entries {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if name == "toc.json"
                    || (name.starts_with("toc.doc.") && name.as_bytes().ends_with(b".json"))
                {
                    remove_entry(&entry.path())?;
                }
            }
        }
    }
    fs::create_dir_all(output).map_err(|source| MultiDocError::Write {
        path: output.display().to_string(),
        source,
    })
}

/// Remove one entry without following links: a `content/` junction must not
/// delete the directory it points at.
fn remove_entry(path: &Path) -> Result<(), MultiDocError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(MultiDocError::Write {
                path: path.display().to_string(),
                source,
            });
        }
    };
    let file_type = metadata.file_type();
    let result = if file_type.is_symlink() {
        fs::remove_file(path).or_else(|_| fs::remove_dir(path))
    } else if file_type.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    result.map_err(|source| MultiDocError::Write {
        path: path.display().to_string(),
        source,
    })
}

/// Remove `.build/` even when a later step fails.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Shared state for converting and emitting every book of one build.
struct BuildContext<'a> {
    options: &'a MultiDocOptions,
    site: &'a SiteConfig,
    docs: &'a [DocSpec],
    preset_title: &'a str,
    theme_name: &'a str,
    subsets: &'a [FontSubset],
    chrome_subsets: &'a [u32],
    all_slugs: &'a [String],
    sources: &'a Path,
    scratch: &'a Path,
    content_dir: &'a Path,
    static_dir: &'a Path,
    output: &'a Path,
}

/// Build the aggregate site.
///
/// # Errors
///
/// Returns [`MultiDocError`] when any input cannot be loaded or validated, a
/// book fails to convert or rewrite, the output layout is unsafe, or a
/// generated file cannot be written.
pub fn build(options: &MultiDocOptions) -> Result<MultiDocReport, MultiDocError> {
    let docs = docs::load_docs(&options.config)?;
    let theme_root = absolute(&options.theme_path)?;
    let site = site::load_site_config_for_theme(options.site_config.as_deref(), &theme_root)?;
    let preset_title = site::preset_site_title(options.preset.as_deref());

    let sources = absolute(&options.sources)?;
    let output = absolute(&options.output)?;
    let cwd = std::env::current_dir()?;
    assert_output_removable(&output, &cwd, &theme_root, &sources)?;

    // Rebuild in place: a non-empty output needs `--force`, and even then only
    // the files this command owns are removed. `themes/` holds the mounted
    // theme and is never deleted.
    prepare_output(&output, options.force)?;
    let content_dir = output.join("content");
    let static_dir = output.join("static");
    create_dir(&content_dir)?;
    create_dir(&static_dir)?;
    let scratch = output.join(".build");
    create_dir(&scratch)?;
    let _guard = Scratch(scratch.clone());

    let subsets = load_font_subsets_from(&theme_root);
    let theme_name = site::theme_name(&theme_root)?;
    let all_slugs: Vec<String> = docs.iter().map(|doc| doc.slug.clone()).collect();
    let chrome_subsets = compute_chrome_subsets(&site, &docs, &subsets);
    let mut report = MultiDocReport {
        books: docs.len(),
        pages: 0,
        unlisted: 0,
        static_files: 0,
        case_fixes: 0,
        critical_fonts_skipped: options.no_critical_fonts,
        output: output.clone(),
        diagnostics: Vec::new(),
    };
    let ctx = BuildContext {
        options,
        site: &site,
        docs: &docs,
        preset_title: &preset_title,
        theme_name: &theme_name,
        subsets: &subsets,
        chrome_subsets: &chrome_subsets,
        all_slugs: &all_slugs,
        sources: &sources,
        scratch: &scratch,
        content_dir: &content_dir,
        static_dir: &static_dir,
        output: &output,
    };
    for doc in &docs {
        build_book(doc, &ctx, &mut report)?;
    }
    apply_site_assets(options, &static_dir)?;
    // Content repairs run once on the merged, prefixed tree, in the reference order.
    crate::content_fixes::post_process_content(&content_dir)?;
    emit_site_files(&ctx, &theme_root)?;
    report.static_files = count_files(&static_dir)?;
    Ok(report)
}

/// Site chrome is visible on every page, so its glyphs are preloaded with
/// every page: top-bar labels, book titles, section names and UI strings.
fn compute_chrome_subsets(
    site: &SiteConfig,
    docs: &[DocSpec],
    subsets: &[FontSubset],
) -> Vec<u32> {
    let mut parts: Vec<String> = vec![
        site.title.clone(),
        site.site_title.clone().unwrap_or_default(),
        site.nav_docs_title.clone(),
    ];
    for doc in docs {
        parts.push(doc.title.clone());
        parts.push(doc.group.clone().unwrap_or_default());
    }
    for item in &site.nav_extra {
        parts.push(item.text.clone());
    }
    parts.push(CHROME_LABELS.to_string());
    let chrome_text = parts.join(" ");
    subsets_for_text(&rendered_markdown_text(&chrome_text), subsets)
        .into_iter()
        .filter(|index| !DEFAULT_PRELOAD.contains(index))
        .collect()
}

/// Resolve and check one book's checkout directory, fetching it when allowed.
fn ensure_book_source(
    doc: &DocSpec,
    options: &MultiDocOptions,
    sources: &Path,
) -> Result<PathBuf, MultiDocError> {
    let source = sources.join(doc.dir.replace('/', std::path::MAIN_SEPARATOR_STR));
    if !is_same_or_inside(&source, sources) {
        return Err(MultiDocError::SourceEscape {
            title: doc.title.clone(),
            dir: doc.dir.clone(),
        });
    }
    if !source.join("SUMMARY.md").is_file() {
        // A book that is not a submodule (SHA-256 object format cannot be
        // recorded in a SHA-1 superproject) is fetched here.
        if options.auto_clone {
            ensure_repo(&source, Some(&doc.repo), &doc.title, doc.branch.as_deref())?;
        }
        if !source.join("SUMMARY.md").is_file() {
            return Err(MultiDocError::MissingSummary {
                title: doc.title.clone(),
                path: source.display().to_string(),
            });
        }
    }
    Ok(source)
}

/// Convert, rewrite and copy one book into the aggregate tree.
fn build_book(
    doc: &DocSpec,
    ctx: &BuildContext<'_>,
    report: &mut MultiDocReport,
) -> Result<(), MultiDocError> {
    let source = ensure_book_source(doc, ctx.options, ctx.sources)?;
    let audit = rewrite::normalize_source_case(&source)?;
    report.case_fixes = report.case_fixes.saturating_add(audit.fixes);
    for conflict in &audit.conflicts {
        report.diagnostics.push(format!(
            "warning: case-insensitive path conflict: {conflict}"
        ));
    }

    let model = scan_book(&source, &doc.title, ctx.preset_title)?;
    report.diagnostics.extend(model.diagnostics.iter().cloned());
    report.pages = report.pages.saturating_add(model.listed.len());
    report.unlisted = report.unlisted.saturating_add(model.unlisted.len());

    // One `git log` scan per book, shared by materialization (front-matter
    // dates) and `rewrite_book` (pager/heading rewriting).
    let dates = if ctx.options.git_dates {
        book::git_dates_map(&source)
    } else {
        std::collections::BTreeMap::new()
    };
    let work = ctx.scratch.join(&doc.slug);
    materialize_book(doc, &source, &work, &model, &dates, ctx)?;
    // Content repair runs once, after merging and `@/` link prefixing (see
    // below); running it per book here too would traverse every Markdown
    // file twice and re-apply non-idempotent rewrites twice.
    let work_content = work.join("content");
    if !work_content.join("_index.md").is_file() && model.root_title.is_empty() {
        return Err(MultiDocError::MissingRootIndex {
            title: doc.title.clone(),
        });
    }
    rewrite_book(
        &model,
        &source,
        &work_content,
        ctx.subsets,
        ctx.chrome_subsets,
        &dates,
        ctx.options,
    )?;

    let destination = ctx.content_dir.join(&doc.slug);
    copy_tree(&work_content, &destination)?;
    let work_static = work.join("static");
    if work_static.is_dir() {
        copy_tree(&work_static, &ctx.static_dir.join(&doc.slug))?;
    }
    rewrite::prefix_markdown_links(&destination, &doc.slug, ctx.all_slugs)?;
    rewrite::prefix_nav_keys(&destination, &doc.slug, ctx.all_slugs)?;
    rewrite::add_edit_links(
        &destination,
        &doc.repo,
        doc.branch.as_deref().unwrap_or("main"),
    )?;
    write_book_toc(doc, &model, ctx.output)
}

/// Run the single-book converter for one book into its scratch directory.
fn materialize_book(
    doc: &DocSpec,
    source: &Path,
    work: &Path,
    _model: &BookModel,
    dates: &std::collections::BTreeMap<String, String>,
    ctx: &BuildContext<'_>,
) -> Result<(), MultiDocError> {
    let book_options = BuildOptions {
        source_root: source,
        output_dir: work,
        base_url: if ctx.options.base_url.is_empty() {
            "http://localhost:1111"
        } else {
            &ctx.options.base_url
        },
        title: &doc.title,
        site_title: ctx.preset_title.to_string(),
        // The multi-book pipeline writes its own site config from
        // `--site-config`; the preset only supplies the fallback title.
        preset: None,
        book: None,
        language: Some(&ctx.site.default_language),
        theme_name: ctx.theme_name,
        multilingual: None,
        site_assets: None,
        asset_mode: match doc.assets.unwrap_or(AssetMode::All) {
            AssetMode::All => BuildAssetMode::All,
            AssetMode::Referenced => BuildAssetMode::Referenced,
        },
        html_mode: ctx.options.html_mode,
        force: true,
        include_license_files: true,
        git_dates: ctx.options.git_dates,
        // The multi-book pipeline rewrites the front matter after the
        // merge, when the sidebar titles of the whole site are known.
        font_subsets: None,
    };
    materialize_with_git_dates(&model_as_summary(source)?, &book_options, Some(dates))?;
    Ok(())
}

/// Validate, serialize and write `toc.doc.<slug>.json`.
fn write_book_toc(doc: &DocSpec, model: &BookModel, output: &Path) -> Result<(), MultiDocError> {
    let mut toc = model.toc_document();
    crate::build::prefix_toc(&mut toc.groups, &doc.slug);
    toc.book = Some(doc.slug.clone());
    toc.title = Some(doc.title.clone());
    toc.home = Some(format!("@/{}/_index.md", doc.slug));
    toc.validate()
        .map_err(|error| MultiDocError::Build(BuildError::InvalidToc(error.to_string())))?;
    let toc_json = toc
        .to_json_pretty()
        .map_err(|error| MultiDocError::Build(BuildError::InvalidToc(error.to_string())))?;
    write_text(
        &output.join(format!("toc.doc.{}.json", doc.slug)),
        &toc_json,
    )
}

/// Copy `--site-assets` into `static/`, refusing overlap with its destination.
fn apply_site_assets(options: &MultiDocOptions, static_dir: &Path) -> Result<(), MultiDocError> {
    // Site brand files belong to the site repo's `static/`, not to whichever
    // book happens to be first in docs.json. Books are untrusted input, so the
    // builder never promotes a book icon to the site root: the site's own
    // `--site-assets` directory is the only source, and icon file names come
    // from the site configuration (`logo`, `favicon`).
    let Some(site_assets) = &options.site_assets else {
        return Ok(());
    };
    let assets_dir = absolute(site_assets)?;
    let assets_real = fs::canonicalize(&assets_dir)
        .map_err(|source| MultiDocError::Io(format!("无法解析 --site-assets: {source}")))?;
    let static_real = fs::canonicalize(static_dir)
        .map_err(|source| MultiDocError::Io(format!("无法解析 static 目录: {source}")))?;
    if assets_real == static_real
        || assets_real.starts_with(&static_real)
        || static_real.starts_with(&assets_real)
    {
        return Err(MultiDocError::UnsafeSiteAssets(
            assets_dir.display().to_string(),
        ));
    }
    copy_site_assets(&assets_dir, static_dir)
}

/// Emit site-level files (`_index.md`, `toc.json`, `zola.toml`, theme mount,
/// `pagefind.yml`, `build.sh`).
fn emit_site_files(ctx: &BuildContext<'_>, theme_root: &Path) -> Result<(), MultiDocError> {
    let home = emit::home_markdown(ctx.site, ctx.docs);
    let home_text = emit::home_critical_text(ctx.site, &home);
    let home_preload = page_preload_subsets(ctx.subsets, &home_text, &DEFAULT_PRELOAD);
    write_text(
        &ctx.content_dir.join("_index.md"),
        &emit::home_page(ctx.site, &home, &home_preload),
    )?;
    let toc_index = emit::toc_index_json(ctx.docs)
        .map_err(|error| MultiDocError::Build(BuildError::InvalidToc(error)))?;
    write_text(&ctx.output.join("toc.json"), &toc_index)?;
    let section_nav = nav::build_section_nav(ctx.docs, &ctx.site.nav_docs_title)?;
    write_text(
        &ctx.output.join("zola.toml"),
        &emit::zola_toml(
            &ctx.options.base_url,
            ctx.site,
            ctx.docs,
            &section_nav,
            ctx.theme_name,
        ),
    )?;

    create_dir(&ctx.output.join("themes"))?;
    link_theme(theme_root, &ctx.output.join("themes").join(ctx.theme_name))?;
    // Keep the theme's own Pagefind exclusions with the generated site.
    fs::copy(
        theme_root.join("pagefind.yml"),
        ctx.output.join("pagefind.yml"),
    )
    .map_err(|source| MultiDocError::Write {
        path: ctx.output.join("pagefind.yml").display().to_string(),
        source,
    })?;
    let build_script = ctx.output.join("build.sh");
    write_text(&build_script, emit::BUILD_SH)?;
    set_executable(&build_script);
    Ok(())
}

/// Convert one book for the single-book converter.
///
/// The aggregate pipeline only needs the pages and assets, but the converter's
/// input is a resolved SUMMARY; scanning the book once more is cheaper than
/// duplicating its resolution rules here.
fn model_as_summary(source: &Path) -> Result<crate::ParsedSummary, MultiDocError> {
    let summary_text = fs::read_to_string(source.join("SUMMARY.md"))
        .map_err(|error| MultiDocError::Io(format!("无法读取 SUMMARY.md: {error}")))?;
    Ok(crate::parse_summary(&summary_text, source))
}

/// Rewrite the converted book's front matter, sections and sidebar-ready state.
fn rewrite_book(
    model: &BookModel,
    _source: &Path,
    content: &Path,
    subsets: &[FontSubset],
    chrome_subsets: &[u32],
    dates: &std::collections::BTreeMap<String, String>,
    _options: &MultiDocOptions,
) -> Result<(), MultiDocError> {
    let sidebar: Vec<String> = model
        .listed
        .iter()
        .take(20)
        .map(|page| page.title.clone())
        .collect();
    let mut expected: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let page_list: Vec<&PageRecord> = model.pages().collect();
    let slug_assignments = crate::build::assign_dotted_slugs(
        &page_list
            .iter()
            .map(|page| {
                (
                    book::parent_dir(&page.content_rel),
                    page.content_rel.clone(),
                )
            })
            .collect::<Vec<_>>(),
    );
    let slugs: std::collections::BTreeMap<String, String> = page_list
        .iter()
        .zip(slug_assignments)
        .filter_map(|(page, slug)| slug.map(|slug| (page.content_rel.clone(), slug)))
        .collect();

    for page in &model.listed {
        let date = dates.get(&page.source_rel).cloned();
        // The pager follows the SUMMARY entries, duplicates included: the page
        // is written with its last entry, so its neighbours are the entries
        // around that position.
        let position = model
            .ordered
            .iter()
            .rposition(|record| record.source_rel == page.source_rel);
        let prev = position
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| model.ordered.get(index))
            .map(|record| (record.title.as_str(), record.toc_path()));
        let next = position
            .and_then(|index| index.checked_add(1))
            .and_then(|index| model.ordered.get(index))
            .map(|record| (record.title.as_str(), record.toc_path()));
        write_page(
            model,
            page,
            content,
            subsets,
            chrome_subsets,
            &sidebar,
            date.as_deref(),
            slugs.get(&page.content_rel).map(String::as_str),
            prev.as_ref().map(|(title, path)| (*title, path.as_str())),
            next.as_ref().map(|(title, path)| (*title, path.as_str())),
            true,
        )?;
        expected.insert(page.content_rel.clone());
    }
    for page in &model.unlisted {
        let date = dates.get(&page.source_rel).cloned();
        write_page(
            model,
            page,
            content,
            subsets,
            chrome_subsets,
            &sidebar,
            date.as_deref(),
            slugs.get(&page.content_rel).map(String::as_str),
            None,
            None,
            false,
        )?;
        expected.insert(page.content_rel.clone());
    }

    write_section_dirs(model, content, &mut expected)?;
    write_root_index(model, content, &mut expected)?;
    remove_stale_sections(content, &expected)?;
    Ok(())
}

/// Write the synthetic `_index.md` of every section directory in the model.
fn write_section_dirs(
    model: &BookModel,
    content: &Path,
    expected: &mut std::collections::BTreeSet<String>,
) -> Result<(), MultiDocError> {
    for (dir, meta) in &model.section_dirs {
        let target = content
            .join(dir.replace('/', std::path::MAIN_SEPARATOR_STR))
            .join("_index.md");
        if let Some(parent) = target.parent() {
            create_dir(parent)?;
        }
        let front = FrontMatter {
            title: &meta.title,
            slug: None,
            nav_key: Some(&format!("{dir}/_index.md")),
            edit_path: None,
            date: None,
            weight: Some(meta.weight),
            section: true,
            root: false,
            synthetic: true,
            sort_by_weight: true,
            prev: None,
            next: None,
            fonts: None,
        };
        write_text(&target, &book::front_matter(&front))?;
        expected.insert(format!("{dir}/_index.md"));
    }
    Ok(())
}

/// Write the book's root `_index.md` when the model supplies a title.
fn write_root_index(
    model: &BookModel,
    content: &Path,
    expected: &mut std::collections::BTreeSet<String>,
) -> Result<(), MultiDocError> {
    let root = content.join("_index.md");
    if !model.root_title.is_empty() {
        let title = model.root_title.clone();
        let front = FrontMatter {
            title: &title,
            slug: None,
            nav_key: None,
            edit_path: None,
            date: None,
            weight: None,
            section: true,
            root: true,
            synthetic: false,
            sort_by_weight: true,
            prev: None,
            next: None,
            fonts: None,
        };
        write_text(&root, &book::front_matter(&front))?;
        expected.insert("_index.md".to_string());
    } else if !root.is_file() {
        return Err(MultiDocError::MissingRootIndex {
            title: String::new(),
        });
    }
    Ok(())
}

/// Drop section files the converter created for directories this model does
/// not know about; the reference implementation only writes its own.
fn remove_stale_sections(
    content: &Path,
    expected: &std::collections::BTreeSet<String>,
) -> Result<(), MultiDocError> {
    for file in walk_markdown_files(content)? {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if name != "_index.md" {
            continue;
        }
        let relative = file
            .strip_prefix(content)
            .unwrap_or(&file)
            .display()
            .to_string()
            .replace('\\', "/");
        if !expected.contains(&relative) {
            let _ = fs::remove_file(&file);
        }
    }
    Ok(())
}

#[expect(clippy::too_many_arguments)]
fn write_page(
    model: &BookModel,
    page: &PageRecord,
    content: &Path,
    subsets: &[FontSubset],
    chrome_subsets: &[u32],
    sidebar: &[String],
    date: Option<&str>,
    slug: Option<&str>,
    prev: Option<(&str, &str)>,
    next: Option<(&str, &str)>,
    listed: bool,
) -> Result<(), MultiDocError> {
    let path = content.join(page.content_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    let text = fs::read_to_string(&path).map_err(|error| {
        MultiDocError::Io(format!("无法读取转换产物 {}: {error}", path.display()))
    })?;
    let (_, body) = book::split_generated(&text).ok_or_else(|| {
        MultiDocError::Io(format!("转换产物缺少 front matter: {}", path.display()))
    })?;
    let fonts = book::page_fonts(&page.title, body, subsets, chrome_subsets, sidebar);
    let is_section = page.content_rel.ends_with("_index.md");
    let is_root = page.content_rel == "_index.md";
    // TOC v1 `nav_key` equals the logical content path with `.md`
    // (`README.md` → `_index.md`), matching both toc `key` and `doc.relative_path`
    // once the book slug prefix is applied. The root section omits `nav_key` so
    // the theme falls back to `doc.relative_path` (`<slug>/_index.md`).
    let nav_key = if is_root {
        None
    } else {
        Some(page.key.as_str())
    };
    let weight = if is_section {
        // A section keeps its chapter weight; the reference implementation only
        // writes it when the directory belongs to a chapter group.
        model
            .dir_titles
            .get(&book::parent_dir(&page.content_rel))
            .map(|meta| meta.weight)
    } else {
        Some(if listed { page.weight } else { 0 })
    };
    let front = FrontMatter {
        title: &page.title,
        slug,
        nav_key,
        edit_path: Some(&page.source_rel),
        date,
        weight,
        section: is_section,
        root: is_root,
        synthetic: false,
        sort_by_weight: is_section,
        prev,
        next,
        fonts: Some(&fonts),
    };
    let mut out = book::front_matter(&front);
    // The front matter already ends with `+++\n`; the reference implementation
    // writes `front + "\n" + body` where `front` has no trailing newline, so the
    // body starts on the very next line.
    out.push_str(body);
    write_text(&path, &out)
}

fn load_font_subsets_from(theme_root: &Path) -> Vec<FontSubset> {
    let css = theme_root.join("static").join("css").join("fonts.css");
    match fs::read_to_string(&css) {
        Ok(text) => load_font_subsets(&text),
        Err(_) => Vec::new(),
    }
}

/// Resolve a path without requiring it to exist.
///
/// # Errors
///
/// Returns the underlying I/O error when the current directory cannot be read.
pub fn absolute(path: &Path) -> Result<PathBuf, io::Error> {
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
        let Some(name) = current.file_name().map(std::ffi::OsStr::to_os_string) else {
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

/// `true` when `child` is `parent` or lives under it (lexical check).
#[must_use]
pub fn is_same_or_inside(child: &Path, parent: &Path) -> bool {
    child == parent || child.starts_with(parent)
}

/// Refuse outputs whose deletion would remove the working copy, the theme or
/// the book sources.
///
/// # Errors
///
/// Returns [`MultiDocError::UnsafeOutput`] when the output overlaps the working
/// directory, theme, or sources, and [`MultiDocError::ThemeSource`] when it
/// points into one of the theme's own source directories.
pub fn assert_output_removable(
    output: &Path,
    cwd: &Path,
    theme_root: &Path,
    sources: &Path,
) -> Result<(), MultiDocError> {
    if output.parent().is_none()
        || output == cwd
        || is_same_or_inside(cwd, output)
        || is_same_or_inside(theme_root, output)
        || is_same_or_inside(sources, output)
        || is_same_or_inside(output, sources)
    {
        return Err(MultiDocError::UnsafeOutput(output.display().to_string()));
    }
    for name in THEME_SOURCE_DIRS {
        if is_same_or_inside(output, &theme_root.join(name)) {
            return Err(MultiDocError::ThemeSource(output.display().to_string()));
        }
    }
    Ok(())
}

/// Fetch a book that is not checked out yet.
///
/// `docs.json` may point at a repository whose object format is SHA-256; such
/// a repository cannot be recorded as a submodule of a SHA-1 superproject, so
/// the build fetches it here. The clone is **complete** — the converter
/// derives every page's `date`/`updated` from `git log`, so a shallow clone
/// would silently drop the dates. It lands in a temporary directory that is
/// moved into place, so an interrupted clone never leaves a half-written book
/// behind.
fn ensure_repo(
    dir: &Path,
    repo: Option<&str>,
    title: &str,
    branch: Option<&str>,
) -> Result<(), MultiDocError> {
    let Some(repo) = repo else {
        return Err(MultiDocError::MissingSummary {
            title: title.to_string(),
            path: dir.display().to_string(),
        });
    };
    let Some((owner, name)) = repo.split_once('/') else {
        return Err(MultiDocError::InvalidRepo {
            repo: repo.to_string(),
        });
    };
    // "." 与 ".." 会让 URL 变成路径穿越，必须显式拒绝。
    let is_name = |value: &str| {
        !value.is_empty()
            && value != "."
            && value != ".."
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    };
    if !is_name(owner) || !is_name(name) {
        return Err(MultiDocError::InvalidRepo {
            repo: repo.to_string(),
        });
    }
    if dir.exists() {
        let mut entries = fs::read_dir(dir).map_err(|source| {
            MultiDocError::Io(format!("无法读取目录 {}: {source}", dir.display()))
        })?;
        if entries.next().is_some() {
            // The directory exists and holds something else: refuse instead of
            // deleting content the build does not own.
            return Err(MultiDocError::NotABook {
                title: title.to_string(),
                path: dir.display().to_string(),
            });
        }
        fs::remove_dir(dir).map_err(|source| {
            MultiDocError::Io(format!("无法清理空目录 {}: {source}", dir.display()))
        })?;
    }
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(|source| {
            MultiDocError::Io(format!("无法创建目录 {}: {source}", parent.display()))
        })?;
    }
    let temporary = clone_temporary(dir);
    let _ = fs::remove_dir_all(&temporary);
    let url = format!("https://github.com/{repo}.git");
    // 必须是完整克隆，不许 --depth 1：转换器要用 git log 推导每页的
    // date/updated，浅克隆没有历史，日期会全部缺失。
    let mut command = std::process::Command::new("git");
    command.args(["clone", &url]);
    if let Some(branch) = branch {
        command.args(["--branch", branch]);
    }
    let status = command
        .arg(&temporary)
        .status()
        .map_err(|source| MultiDocError::Io(format!("无法执行 git: {source}")))?;
    if !status.success() {
        let _ = fs::remove_dir_all(&temporary);
        return Err(MultiDocError::CloneFailed {
            repo: repo.to_string(),
        });
    }
    fs::rename(&temporary, dir).map_err(|source| {
        MultiDocError::Io(format!("无法移动克隆结果到 {}: {source}", dir.display()))
    })?;
    Ok(())
}

/// Sibling temporary directory for a clone; replacing the extension would
/// collide between names such as `4.3BSD` and `4.x`.
fn clone_temporary(dir: &Path) -> PathBuf {
    let name = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("book");
    dir.with_file_name(format!("{name}.clone-tmp"))
}

/// Copy every regular file below the deployment owner's `--site-assets`
/// directory into the site's `static/` root, preserving subdirectories.
///
/// The directory is site-owned, but links are still rejected so a link inside
/// it cannot copy a host file into the published output. Icon and logo names
/// are not guessed here: `site.toml [extra]` points `logo` and `favicon` at the
/// files the site actually provides.
fn copy_site_assets(source: &Path, static_dir: &Path) -> Result<(), MultiDocError> {
    let source_root = fs::canonicalize(source).map_err(|error| {
        MultiDocError::Io(format!(
            "无法解析站点资源目录 {}: {error}",
            source.display()
        ))
    })?;
    let metadata = fs::symlink_metadata(source).map_err(|error| {
        MultiDocError::Io(format!(
            "无法读取站点资源目录 {}: {error}",
            source.display()
        ))
    })?;
    if metadata.file_type().is_symlink() {
        return Err(MultiDocError::Io(format!(
            "站点资源目录不能是符号链接: {}",
            source.display()
        )));
    }
    let mut stack = vec![source_root.clone()];
    let mut visited: Vec<PathBuf> = vec![source_root.clone()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|error| {
            MultiDocError::Io(format!("无法读取目录 {}: {error}", dir.display()))
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                MultiDocError::Io(format!("无法读取 {} 的目录项: {error}", dir.display()))
            })?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).map_err(|error| {
                MultiDocError::Io(format!("无法读取 {}: {error}", path.display()))
            })?;
            if metadata.file_type().is_symlink() {
                return Err(MultiDocError::Io(format!(
                    "站点资源不能是符号链接: {}",
                    path.display()
                )));
            }
            if metadata.is_dir() {
                let real = fs::canonicalize(&path).map_err(|error| {
                    MultiDocError::Io(format!("无法解析站点资源目录 {}: {error}", path.display()))
                })?;
                if !real.starts_with(&source_root) {
                    return Err(MultiDocError::Io(format!(
                        "站点资源越过资源目录: {}",
                        path.display()
                    )));
                }
                if visited.contains(&real) {
                    continue;
                }
                visited.push(real.clone());
                stack.push(real);
                continue;
            }
            if !metadata.is_file() {
                continue;
            }
            let relative = path
                .strip_prefix(&source_root)
                .map_err(|error| {
                    MultiDocError::Io(format!(
                        "站点资源越过资源目录: {}: {error}",
                        path.display()
                    ))
                })?
                .to_path_buf();
            let real = fs::canonicalize(&path).map_err(|error| {
                MultiDocError::Io(format!("无法解析站点资源 {}: {error}", path.display()))
            })?;
            if !real.starts_with(&source_root) {
                return Err(MultiDocError::Io(format!(
                    "站点资源越过资源目录: {}",
                    path.display()
                )));
            }
            let to = static_dir.join(&relative);
            if let Some(parent) = to.parent() {
                create_dir(parent)?;
            }
            fs::copy(&real, &to).map_err(|source| MultiDocError::Write {
                path: to.display().to_string(),
                source,
            })?;
        }
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), MultiDocError> {
    create_dir(to)?;
    let entries = fs::read_dir(from)
        .map_err(|error| MultiDocError::Io(format!("无法读取目录 {}: {error}", from.display())))?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            MultiDocError::Io(format!("无法读取 {} 的目录项: {error}", from.display()))
        })?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| MultiDocError::Io(format!("无法读取 {}: {error}", path.display())))?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        let target = to.join(entry.file_name());
        if metadata.is_dir() {
            copy_tree(&path, &target)?;
        } else {
            fs::copy(&path, &target).map_err(|source| MultiDocError::Write {
                path: target.display().to_string(),
                source,
            })?;
        }
    }
    Ok(())
}

fn count_files(root: &Path) -> Result<usize, MultiDocError> {
    let mut count = 0usize;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|error| {
            MultiDocError::Io(format!("无法读取目录 {}: {error}", dir.display()))
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                MultiDocError::Io(format!("无法读取 {} 的目录项: {error}", dir.display()))
            })?;
            let metadata = fs::symlink_metadata(entry.path())
                .map_err(|error| MultiDocError::Io(error.to_string()))?;
            if metadata.is_dir() {
                stack.push(entry.path());
            } else {
                count = count.saturating_add(1);
            }
        }
    }
    Ok(count)
}

/// Mount the theme under `themes/<name>`.
///
/// A directory symlink is not enough on Windows without Developer Mode: the
/// reference implementation uses a junction there, which needs no privilege.
/// `std` does not expose junctions, so a `mklink /J` fallback is used when the
/// symlink call is refused.
fn link_theme(theme_root: &Path, destination: &Path) -> Result<(), MultiDocError> {
    let Some(dest_name) = destination.file_name().and_then(|name| name.to_str()) else {
        return Err(MultiDocError::Io(format!(
            "主题链接目标缺少名称: {}",
            destination.display()
        )));
    };
    if !site::is_safe_theme_name(dest_name) {
        return Err(MultiDocError::Io(format!(
            "主题链接目标名不安全: {dest_name}"
        )));
    }
    if fs::symlink_metadata(destination).is_ok() {
        // Remove the old mount without ever walking into it: a directory
        // junction is deleted with `remove_dir`, which unlinks the junction
        // itself instead of recursing into the theme. Never fall back to
        // `remove_dir_all`: a real directory at this path may be a user's
        // theme copy, and `themes/` is documented as never deleted.
        let removed = fs::remove_file(destination).or_else(|_| fs::remove_dir(destination));
        removed.map_err(|source| MultiDocError::Write {
            path: destination.display().to_string(),
            source,
        })?;
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(theme_root, destination).map_err(|source| {
            MultiDocError::Write {
                path: destination.display().to_string(),
                source,
            }
        })?;
        return Ok(());
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(theme_root, destination).is_ok() {
            return Ok(());
        }
        let status = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(destination)
            .arg(theme_root)
            .status()
            .map_err(|source| MultiDocError::Write {
                path: destination.display().to_string(),
                source,
            })?;
        if !status.success() {
            return Err(MultiDocError::Io(format!(
                "无法挂载主题目录: {}",
                destination.display()
            )));
        }
        return Ok(());
    }
    #[expect(unreachable_code)]
    Ok(())
}

fn set_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o755);
            let _ = fs::set_permissions(path, permissions);
        }
    }
    #[cfg(not(unix))]
    {
        // Windows has no executable bit.
        let _ = path;
    }
}

#[cfg(test)]
mod ensure_repo_tests {
    use super::*;

    /// `owner/repo` 之外的名字一律拒绝，不落到 git。
    #[test]
    fn ensure_repo_rejects_invalid_repo_names() {
        let dir = std::env::temp_dir().join("g2z-ensure-repo-invalid");
        let _ = fs::remove_dir_all(&dir);
        for repo in ["dev-model", "", "a/b/c", "../escape", "a b/cd", "a/b c"] {
            let error = ensure_repo(&dir, Some(repo), "测试书", None).expect_err(repo);
            assert!(
                matches!(error, MultiDocError::InvalidRepo { .. }),
                "{repo} 应判为非法仓库名，实际 {error:?}"
            );
        }
        assert!(!dir.exists(), "非法仓库名不得创建目录");
    }

    /// 目录已存在且有内容时拒绝，绝不删除不是自己创建的数据。
    #[test]
    fn ensure_repo_refuses_to_touch_a_filled_directory() {
        let dir = std::env::temp_dir().join("g2z-ensure-repo-filled");
        fs::create_dir_all(&dir).expect("mkdir");
        fs::write(dir.join("something.txt"), b"x").expect("write");
        let error = ensure_repo(&dir, Some("FreeBSD-Ask/does-not-exist-zz"), "测试书", None)
            .expect_err("非空目录必须拒绝");
        assert!(matches!(error, MultiDocError::NotABook { .. }), "{error:?}");
        assert!(dir.join("something.txt").exists(), "目录内容必须原样保留");
        let _ = fs::remove_dir_all(&dir);
    }

    /// 空目录允许克隆：git 会在空目录上失败（测试环境无法真正克隆），
    /// 这里断言的是"走到了克隆这一步"而不是目录被拒绝。
    #[test]
    fn ensure_repo_attempts_clone_for_an_empty_directory() {
        let dir =
            std::env::temp_dir().join(format!("g2z-ensure-repo-empty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let error = ensure_repo(&dir, Some("FreeBSD-Ask/does-not-exist-zz"), "测试书", None)
            .expect_err("离线环境必然克隆失败");
        assert!(
            matches!(error, MultiDocError::CloneFailed { .. }),
            "{error:?}"
        );
        assert!(!dir.exists(), "失败后不得留下半个目录");
        let temporary = clone_temporary(&dir);
        assert!(!temporary.exists(), "失败后必须清理临时目录");
        let _ = fs::remove_dir_all(&dir);
    }

    /// 没有 repo 字段的书稿直接按缺 SUMMARY 报错。
    #[test]
    fn ensure_repo_reports_missing_summary_without_repo() {
        let dir = std::env::temp_dir().join("g2z-ensure-repo-norepo");
        let error = ensure_repo(&dir, None, "测试书", None).expect_err("必须有错误");
        assert!(
            matches!(error, MultiDocError::MissingSummary { .. }),
            "{error:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_guard_refuses_dangerous_layouts() {
        let cwd = PathBuf::from("/work/theme");
        let theme = PathBuf::from("/work/theme");
        let sources = PathBuf::from("/work/sources");
        assert!(
            assert_output_removable(&PathBuf::from("/work/demo"), &cwd, &theme, &sources).is_ok()
        );
        assert!(matches!(
            assert_output_removable(&cwd.clone(), &cwd, &theme, &sources),
            Err(MultiDocError::UnsafeOutput(_))
        ));
        // Output that contains the working copy would delete it.
        assert!(assert_output_removable(&PathBuf::from("/"), &cwd, &theme, &sources).is_err());
        assert!(assert_output_removable(&PathBuf::from("/work"), &cwd, &theme, &sources).is_err());
        // Output inside the sources (or containing them) is refused.
        assert!(
            assert_output_removable(&PathBuf::from("/work/sources/out"), &cwd, &theme, &sources)
                .is_err()
        );
        assert!(assert_output_removable(&PathBuf::from("/work"), &cwd, &theme, &sources).is_err());
        // Theme source directories are refused by name.
        assert!(matches!(
            assert_output_removable(
                &PathBuf::from("/work/theme/templates"),
                &cwd,
                &theme,
                &sources
            ),
            Err(MultiDocError::ThemeSource(_))
        ));
    }

    #[test]
    fn source_containment_is_lexical() {
        assert!(is_same_or_inside(Path::new("/a/b"), Path::new("/a")));
        assert!(is_same_or_inside(Path::new("/a"), Path::new("/a")));
        assert!(!is_same_or_inside(Path::new("/ab"), Path::new("/a")));
    }

    #[test]
    fn absolute_resolves_missing_tails() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("not-yet/here");
        let resolved = absolute(&missing).expect("absolute");
        assert!(resolved.ends_with("not-yet/here") || resolved.ends_with("not-yet\\here"));
        assert!(resolved.is_absolute());
    }

    #[test]
    fn copies_trees_without_following_symlinks() {
        let from = tempfile::tempdir().expect("from");
        let to = tempfile::tempdir().expect("to");
        fs::create_dir_all(from.path().join("a")).expect("dir");
        fs::write(from.path().join("a/x.md"), "x").expect("write");
        copy_tree(from.path(), &to.path().join("dest")).expect("copy");
        assert_eq!(
            fs::read_to_string(to.path().join("dest/a/x.md")).expect("read"),
            "x"
        );
        assert_eq!(count_files(&to.path().join("dest")).expect("count"), 1);
    }

    #[test]
    fn site_assets_copy_the_whole_directory() {
        let assets = tempfile::tempdir().expect("assets");
        let out = tempfile::tempdir().expect("out");
        fs::write(assets.path().join("brand-mark.svg"), "site-logo").expect("write");
        fs::create_dir_all(assets.path().join("css")).expect("dir");
        fs::write(assets.path().join("css/site.css"), "body{}").expect("write");
        copy_site_assets(assets.path(), out.path()).expect("copy");
        assert_eq!(
            fs::read_to_string(out.path().join("brand-mark.svg")).expect("read"),
            "site-logo"
        );
        assert_eq!(
            fs::read_to_string(out.path().join("css/site.css")).expect("read"),
            "body{}"
        );
    }

    #[test]
    fn site_assets_reject_directory_links() {
        let assets = tempfile::tempdir().expect("assets");
        let outside = tempfile::tempdir().expect("outside");
        let out = tempfile::tempdir().expect("out");
        fs::create_dir_all(assets.path().join("nested")).expect("dir");
        fs::write(outside.path().join("secret.txt"), "secret").expect("write");
        let link = assets.path().join("nested").join("escape");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.path(), &link).expect("symlink");
        }
        #[cfg(windows)]
        {
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(outside.path())
                .status()
                .expect("mklink");
            if !status.success() {
                std::os::windows::fs::symlink_dir(outside.path(), &link).expect("symlink_dir");
            }
        }
        let result = copy_site_assets(assets.path(), out.path());
        assert!(result.is_err(), "directory link must be rejected");
        assert!(!out.path().join("nested/escape/secret.txt").exists());
    }

    fn write_book_files(root: &Path, summary: &str, files: &[(&str, &str)]) {
        fs::create_dir_all(root).expect("mkdir book");
        fs::write(root.join("SUMMARY.md"), summary).expect("write SUMMARY");
        for (rel, content) in files {
            let target = root.join(rel);
            fs::create_dir_all(target.parent().expect("parent")).expect("mkdir parent");
            fs::write(target, content).expect("write page");
        }
    }

    fn toc_keys(doc: &zola_toc::TocDocument) -> Vec<String> {
        fn walk(items: &[zola_toc::TocItem], out: &mut Vec<String>) {
            for item in items {
                if let Some(key) = &item.key {
                    out.push(key.clone());
                }
                if let Some(children) = &item.children {
                    walk(children, out);
                }
            }
        }
        let mut out = Vec::new();
        for group in &doc.groups {
            if let Some(keys) = &group.keys {
                out.extend(keys.iter().cloned());
            }
            walk(&group.items, &mut out);
        }
        out
    }

#[expect(
    clippy::too_many_lines,
    reason = "端到端集成测试：覆盖单书/多书/多语言全链路，拆分会失去整体可读性"
)]
#[test]
    fn multidoc_build_emits_valid_v1_tocs_and_matching_nav_keys() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let sources = tmp.path().join("sources");
        let alpha = sources.join("alpha");
        let beta = sources.join("beta");
        write_book_files(
            &alpha,
            "# Alpha\n\n* [首页](README.md)\n* [第一章](guide/one.md)\n* [官网](https://example.com)\n* 无子项孤立标题\n",
            &[
                ("README.md", "# Alpha 书\n\n欢迎。\n"),
                ("guide/one.md", "# 第一章\n\n参见 [首页](../README.md)。\n"),
            ],
        );
        write_book_files(
            &beta,
            "# Beta\n\n* [Beta 首页](README.md)\n",
            &[("README.md", "# Beta 书\n")],
        );

        let theme = tmp.path().join("mock-theme");
        fs::create_dir_all(&theme).expect("mkdir theme");
        fs::write(
            theme.join("theme.toml"),
            "name = \"zola-vitepress-theme\"\n",
        )
        .expect("theme.toml");
        fs::write(theme.join("pagefind.yml"), "site: public\n").expect("pagefind.yml");

        let config = tmp.path().join("docs.json");
        fs::write(
            &config,
            r#"[{"slug":"alpha","dir":"alpha","title":"Alpha 书","repo":"org/alpha"},{"slug":"beta","dir":"beta","title":"Beta 书","repo":"org/beta"}]"#,
        )
        .expect("docs.json");
        let output = tmp.path().join("site-out");
        let options = MultiDocOptions {
            config,
            sources,
            output: output.clone(),
            base_url: "https://example.com".to_string(),
            theme_path: theme,
            preset: None,
            site_config: None,
            site_assets: None,
            no_critical_fonts: true,
            force: true,
            git_dates: false,
            auto_clone: false,
            html_mode: HtmlMode::Strict,
        };

        let report = build(&options).expect("multidoc build");
        assert_eq!(report.books, 2);

        let root_toc_text = fs::read_to_string(output.join("toc.json")).expect("root toc");
        let root_toc =
            zola_toc::TocDocument::from_json_str(&root_toc_text).expect("parse root toc");
        root_toc.validate().expect("root toc valid v1");
        assert_eq!(root_toc.version, 1);
        assert_eq!(root_toc.groups.len(), 2);
        assert_eq!(
            root_toc
                .groups
                .first()
                .and_then(|group| group.link.as_deref()),
            Some("@/alpha/_index.md")
        );

        let alpha_toc_text =
            fs::read_to_string(output.join("toc.doc.alpha.json")).expect("alpha toc");
        let alpha_toc =
            zola_toc::TocDocument::from_json_str(&alpha_toc_text).expect("parse alpha toc");
        alpha_toc.validate().expect("alpha toc valid v1");
        assert_eq!(alpha_toc.book.as_deref(), Some("alpha"));
        assert_eq!(alpha_toc.title.as_deref(), Some("Alpha 书"));
        assert_eq!(alpha_toc.home.as_deref(), Some("@/alpha/_index.md"));
        assert!(!alpha_toc_text.contains("\"children\": []"));

        // Every key in toc is a content-relative path with .md and book prefix.
        for key in toc_keys(&alpha_toc) {
            assert!(key.starts_with("alpha/"), "key must carry book slug: {key}");
            assert!(
                key.as_bytes().ends_with(b".md"),
                "v1 key carries .md: {key}"
            );
            assert!(
                !key.contains("/README.md"),
                "README maps to _index.md: {key}"
            );
        }

        // Root README maps to content/alpha/_index.md: omitting nav_key makes
        // the theme fall back to doc.relative_path = "alpha/_index.md", which
        // is now present among toc keys (regression for missing home highlight).
        let alpha_home =
            fs::read_to_string(output.join("content/alpha/_index.md")).expect("alpha home");
        assert!(!alpha_home.contains("nav_key ="));
        let keys = toc_keys(&alpha_toc);
        assert!(keys.contains(&"alpha/_index.md".to_string()));
        assert!(!keys.contains(&"alpha/README".to_string()));

        let one = fs::read_to_string(output.join("content/alpha/guide/one.md")).expect("one.md");
        assert!(one.contains("nav_key = \"alpha/guide/one.md\""), "{one}");
        assert!(
            one.contains("@/alpha/_index.md"),
            "prefixed link kept: {one}"
        );
        assert!(!one.contains("\nupdated ="), "--no-git omits updated");
        assert!(!one.contains("\ndate ="), "--no-git omits date");

        // Second build over an existing output is byte-for-byte deterministic.
        build(&options).expect("second build");
        let alpha_toc_again =
            fs::read_to_string(output.join("toc.doc.alpha.json")).expect("toc again");
        assert_eq!(alpha_toc_text, alpha_toc_again);
        assert_eq!(
            one,
            fs::read_to_string(output.join("content/alpha/guide/one.md")).expect("one again"),
            "content bytes reproducible"
        );
    }

    #[test]
    fn multidoc_build_refuses_nonempty_output_without_force() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let sources = tmp.path().join("sources");
        write_book_files(
            &sources.join("alpha"),
            "* [首页](README.md)\n",
            &[("README.md", "# A\n")],
        );
        let theme = tmp.path().join("mock-theme");
        fs::create_dir_all(&theme).expect("mkdir theme");
        fs::write(
            theme.join("theme.toml"),
            "name = \"zola-vitepress-theme\"\n",
        )
        .expect("theme.toml");
        fs::write(theme.join("pagefind.yml"), "site: public\n").expect("pagefind.yml");
        let config = tmp.path().join("docs.json");
        fs::write(
            &config,
            r#"[{"slug":"alpha","dir":"alpha","title":"A","repo":"org/a"}]"#,
        )
        .expect("docs.json");
        let output = tmp.path().join("out");
        fs::create_dir_all(&output).expect("mkdir out");
        fs::write(output.join("keep-me.txt"), "important").expect("marker");

        let mut options = MultiDocOptions {
            config,
            sources,
            output: output.clone(),
            base_url: "https://example.com".to_string(),
            theme_path: theme,
            preset: None,
            site_config: None,
            site_assets: None,
            no_critical_fonts: true,
            force: false,
            git_dates: false,
            auto_clone: false,
            html_mode: HtmlMode::Strict,
        };
        assert!(matches!(
            build(&options),
            Err(MultiDocError::OutputNotEmpty(_))
        ));
        assert!(
            output.join("keep-me.txt").exists(),
            "refusal must not delete files"
        );

        options.force = true;
        build(&options).expect("build with --force");
        assert!(
            output.join("keep-me.txt").exists(),
            "force only removes generated entries"
        );
    }
}
