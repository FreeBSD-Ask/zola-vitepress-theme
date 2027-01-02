#![forbid(unsafe_code)]

//! Materialize a stock-Zola site from a resolved SUMMARY.
//!
//! The site follows the reference converter's URL compatibility rules:
//! heading numbering plus explicit `{#id}` anchors, relative Markdown/asset
//! link rewriting, `.gitbook/assets`/`public/` copying, and pages that
//! SUMMARY.md does not list. Raw HTML is sanitized unless `--html allow` is
//! set, `book` adds the multi-book slug prefix, and `build.sh` plus
//! `pagefind.yml` are written for the standalone Pagefind binary. `LANGS.md`
//! sites are driven by the CLI, which passes a [`MultilingualBuild`] plan to
//! [`materialize`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;
use zola_toc::{TocDocument, TocGroup, TocItem};

use crate::assets::{AssetCopier, encode_path, relative_prefix, url_depth};
use crate::diagnostic::Diagnostic;
use crate::langs::LangSpec;
use crate::markdown::{
    Rewrite, TargetRewriter, first_heading, heading_ids, internal_link_anchors, rewrite_headings,
    rewrite_markdown, sanitize_raw_html,
};
use crate::resolve::{content_path_for_source, is_safe_page_key, is_safe_url_target, scheme_of};
use crate::{PageEntry, ParsedSummary};

/// Files and directories owned by `build`; `--force` removes only these.
const GENERATED_ENTRIES: &[&str] = &[
    "content",
    "static",
    "toc.json",
    "zola.toml",
    "build.sh",
    "pagefind.yml",
];

/// Directories never scanned for extra Markdown, mirroring the reference
/// converter's `walkMarkdown` skip set.
const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "themes",
    "public",
    ".gitbook",
    "target",
    "dist",
    "build",
];

/// How `.gitbook/assets/**` is copied into `static/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetMode {
    /// Copy the whole tree; safest when assets are referenced dynamically.
    All,
    /// Copy only files referenced by the body; the v1 contract default.
    Referenced,
}

/// How raw HTML inside Markdown is handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HtmlMode {
    /// Sanitize with the built-in HTML allowlist before link rewriting (v1 default).
    Strict,
    /// Keep raw HTML verbatim (`--html=allow`).
    Allow,
}

/// One language of a `LANGS.md` multilingual build.
#[derive(Debug, Clone, Copy)]
pub struct LanguageBuild<'a> {
    /// Parsed `LANGS.md` entry: language code, display label and directory.
    pub spec: &'a LangSpec,
    /// Title from the language's `SUMMARY.md` first H1, or its LANGS label.
    pub title: &'a str,
    /// SUMMARY resolved against `<source>/<spec.code>/`.
    pub parsed: &'a ParsedSummary,
}

/// Multilingual plan for [`materialize`].
///
/// `languages` keeps LANGS.md order, default language included. Entry
/// `parsed` summaries are resolved against their own language directory, so
/// their keys are already language-less; `materialize` only adds the book
/// slug and the translation filename suffix.
#[derive(Debug, Clone, Copy)]
pub struct MultilingualBuild<'a> {
    /// Language code selected by `--lang`, or the first LANGS entry.
    pub default: &'a str,
    /// All languages from `LANGS.md` in file order, including the default.
    pub languages: &'a [LanguageBuild<'a>],
}

/// Options for [`materialize`]. Paths must already be absolute and checked
/// against the book directory by the caller.
#[derive(Debug, Clone)]
pub struct BuildOptions<'a> {
    /// Book root used to read sources and check real-path containment.
    pub source_root: &'a Path,
    /// Directory where the generated site is written.
    pub output_dir: &'a Path,
    /// Site `base_url` written to `zola.toml`.
    pub base_url: &'a str,
    /// Site/book title written to `zola.toml` and TOC documents.
    pub title: &'a str,
    /// Site title from the converter preset. The root page of a book without
    /// a README uses it; without a preset the reference implementation falls
    /// back to "Home".
    pub site_title: String,
    /// Converter preset (`--preset`) applied to the generated `zola.toml`.
    /// `None` keeps the minimal configuration used by the multi-book pipeline,
    /// which writes its own site config.
    pub preset: Option<&'a crate::preset::Preset>,
    /// Multi-book slug: content, TOC and static URLs are prefixed with
    /// `<slug>/`.
    pub book: Option<&'a str>,
    /// Default language written to `zola.toml`. `None` keeps Zola's `en`.
    pub language: Option<&'a str>,
    /// Theme directory name written into `zola.toml` (`theme = "..."`).
    pub theme_name: &'a str,
    /// `LANGS.md` plan. `None` keeps the single-language output byte-stable.
    pub multilingual: Option<&'a MultilingualBuild<'a>>,
    /// Optional directory whose regular files are copied into `static/`.
    /// Symbolic links are rejected; icon names are not guessed from file names.
    pub site_assets: Option<&'a Path>,
    /// How `.gitbook/assets/**` is copied during this build.
    pub asset_mode: AssetMode,
    /// Whether raw HTML inside Markdown is sanitized or kept verbatim.
    pub html_mode: HtmlMode,
    /// Remove previously generated entries under `output_dir` before writing.
    pub force: bool,
    /// Import `LICENSE`/`COPYING` Markdown files as pages.
    ///
    /// The v1 contract excludes them, but the reference converter publishes
    /// every `.md` file, and the multi-book pipeline must match its output.
    pub include_license_files: bool,
    /// Write `date`/`updated` from git commit time; `--no-git` disables it.
    pub git_dates: bool,
    /// Vendored font subsets. `None` skips the per-page font fields; the
    /// multi-book pipeline writes them itself after the merge.
    pub font_subsets: Option<Vec<crate::font_preload::FontSubset>>,
}

/// What [`materialize`] wrote, for the CLI summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildReport {
    /// Number of content pages (non-index entries) written.
    pub pages: usize,
    /// Number of listed section `_index.md` pages written.
    pub section_indexes: usize,
    /// Markdown files imported without a SUMMARY entry.
    pub unlisted_pages: usize,
    /// Synthetic root and directory sections created beyond listed pages.
    pub generated_sections: usize,
    /// Number of chapter groups in the resolved SUMMARY.
    pub groups: usize,
    /// Distinct files written under `static/`.
    pub static_files: usize,
    /// Diagnostics produced while rewriting links and copying assets.
    pub diagnostics: Vec<Diagnostic>,
    /// Output directory the site was written to.
    pub output: PathBuf,
}

/// Errors that stop materialization.
#[derive(Debug, Error)]
pub enum BuildError {
    /// The output directory exists and is not empty while `--force` is off.
    #[error("输出目录非空，必须显式 --force: {0}")]
    OutputNotEmpty(String),
    /// The output path exists but is a symlink or not a directory.
    #[error("输出路径已存在但不是目录（或为链接）: {0}")]
    OutputNotDirectory(String),
    /// Reading a book file or its metadata failed.
    #[error("无法读取书稿文件 {path}: {source}")]
    Read {
        /// Book-relative path shown to the user.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// Reading a book directory or its entries failed.
    #[error("无法读取书稿目录 {path}: {source}")]
    ReadDirectory {
        /// Book-relative directory path shown to the user.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// Writing a generated file or creating a directory failed.
    #[error("无法写入 {path}: {source}")]
    Write {
        /// Output path shown to the user.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// A content or asset path would escape the allowed root.
    #[error("内容路径不安全: {0}")]
    UnsafePath(String),
    /// The generated TOC v1 document failed validation or serialization.
    #[error("生成的 TOC 未通过 v1 校验: {0}")]
    InvalidToc(String),
    /// The multilingual plan has no entry matching its default language.
    #[error("多语言计划缺少默认语言: {0}")]
    MissingDefaultLanguage(String),
    /// Serializing or validating the generated site configuration failed.
    #[error("生成的站点配置无效: {0}")]
    Config(String),
}

/// Write a stock Zola site for `parsed` into `options.output_dir`.
///
/// # Errors
///
/// Returns [`BuildError`] when the output directory cannot be prepared, a book
/// source cannot be read, a generated file cannot be written, or the TOC /
/// configuration fails validation.
pub fn materialize(
    parsed: &ParsedSummary,
    options: &BuildOptions<'_>,
) -> Result<BuildReport, BuildError> {
    materialize_with_git_dates(parsed, options, None)
}

/// [`materialize`] with a precomputed git date map so multi-book builds can
/// reuse one `git log` scan for both front-matter dates and pager/rewrite dates.
///
/// # Errors
///
/// Returns the same errors as [`materialize`], plus
/// [`BuildError::MissingDefaultLanguage`] when a multilingual plan has no
/// matching default language.
#[expect(
    clippy::too_many_lines,
    reason = "站点物化的线性流水线：各阶段共享 runs、dir_metas、tasks、page_indexes、slug_lookup 等十余项中间状态，拆分需引入贯穿全函数的上下文结构体并改变既有调用形态，留待独立重构"
)]
pub fn materialize_with_git_dates(
    parsed: &ParsedSummary,
    options: &BuildOptions<'_>,
    dates: Option<&BTreeMap<String, String>>,
) -> Result<BuildReport, BuildError> {
    prepare_output(options.output_dir, options.force, options)?;

    let prefix = options.book.map_or_default(|book| format!("{book}/"));
    let content_dir = options.output_dir.join("content");
    fs::create_dir_all(&content_dir).map_err(|source| BuildError::Write {
        path: content_dir.display().to_string(),
        source,
    })?;
    let static_dir = if let Some(book) = options.book {
        options.output_dir.join("static").join(book)
    } else {
        options.output_dir.join("static")
    };
    fs::create_dir_all(&static_dir).map_err(|source| BuildError::Write {
        path: static_dir.display().to_string(),
        source,
    })?;

    let mut diagnostics: Vec<Diagnostic> = Vec::new();

    // Languages are processed default first so the default SUMMARY defines the
    // stable page weights; every other language is emitted as a Zola
    // translation at the same logical key.
    let runs = language_runs(parsed, options)?;
    let default_run = runs
        .iter()
        .find(|run| run.is_default)
        .ok_or_else(|| BuildError::MissingDefaultLanguage("LANGS.md".to_string()))?;
    let default_dir_meta = prefix_dir_meta(directory_metadata(&parsed.groups), &prefix);
    let mut dir_metas: BTreeMap<String, BTreeMap<String, DirMeta>> = BTreeMap::new();
    let mut weights_by_logical: BTreeMap<String, usize> = BTreeMap::new();

    // Imported pages, keyed by lowercase physical content path so the same file
    // cannot be emitted twice. Translations reuse the logical key but get a
    // distinct `.<lang>.md` suffix, so they are compared by target path.
    let mut used_physical: BTreeMap<String, String> = BTreeMap::new();
    let mut tasks: Vec<PageTask> = Vec::new();
    let mut default_listed_count = 0usize;

    for run in &runs {
        let source_prefix = source_prefix(run.dir);
        let lang_key = language_key(run);
        let dir_meta = if run.is_default {
            default_dir_meta.clone()
        } else {
            let mut meta = prefix_dir_meta(directory_metadata(&run.parsed.groups), &prefix);
            for (dir, value) in &default_dir_meta {
                meta.entry(dir.clone()).or_insert_with(|| value.clone());
            }
            meta
        };
        dir_metas.insert(lang_key.clone(), dir_meta);

        let task_start = tasks.len();
        for entry in ordered_entries(run.parsed) {
            let key = format!("{prefix}{}", entry.key);
            let physical_key = if run.is_default {
                key.clone()
            } else {
                with_lang_suffix(&key, run.code)
            };
            let source_rel = format!("{source_prefix}{}", entry.source_rel);
            if let Some(existing) = used_physical.get(&physical_key.to_lowercase()) {
                diagnostics.push(Diagnostic::error(
                    "GB007",
                    &source_rel,
                    None,
                    format!("内容路径大小写冲突（{existing} 与 {physical_key}），已跳过后者"),
                ));
                continue;
            }
            used_physical.insert(physical_key.to_lowercase(), physical_key.clone());

            // Default-language order is authoritative: translated pages keep
            // the same weight even when their SUMMARY lists them differently.
            let weight = if let Some(weight) = weights_by_logical.get(&key) {
                *weight
            } else {
                let next = weights_by_logical.len().saturating_add(1);
                weights_by_logical.insert(key.clone(), next);
                next
            };

            tasks.push(PageTask {
                title: entry.title.clone(),
                key: key.clone(),
                physical_key,
                source_rel,
                lang: translation_lang(run),
                lang_dir: if run.dir.is_empty() {
                    None
                } else {
                    Some(run.dir.to_string())
                },
                depth: page_depth(&entry.key, options.book.is_some(), !run.is_default),
                weight,
                is_index: is_index_key(&key),
                listed: true,
                prev: None,
                next: None,
            });
        }
        // One pager per language: translations only pair with their own
        // language's neighbours, never with the default-language sequence.
        if let Some(language_tasks) = tasks.get_mut(task_start..) {
            assign_pager(language_tasks);
        }
        if run.is_default {
            default_listed_count = tasks.len();
        }
    }

    // Pages missing from SUMMARY.md are imported from the default language
    // only; guessing a translation for every language would invent content.
    let all_markdown = walk_markdown(options.source_root, default_run.dir, &mut diagnostics)?;
    let default_source_prefix = source_prefix(default_run.dir);
    let listed_sources: BTreeSet<String> = ordered_entries(default_run.parsed)
        .iter()
        .map(|entry| format!("{default_source_prefix}{}", entry.source_rel).to_lowercase())
        .collect();

    let mut unlisted_pages = 0usize;
    for source_rel in &all_markdown {
        if listed_sources.contains(&source_rel.to_lowercase()) {
            continue;
        }
        if is_summary_file(source_rel) {
            continue;
        }
        if options.multilingual.is_some() && is_langs_file(source_rel) {
            continue;
        }
        if is_license_file(source_rel) && !options.include_license_files {
            diagnostics.push(Diagnostic::warning(
                "GB008",
                source_rel,
                None,
                "许可文件不作为内容页导入，已跳过",
            ));
            continue;
        }
        let logical_source = strip_dir_prefix(source_rel, default_run.dir);
        let inner_key = content_path_for_source(logical_source);
        let content_key = format!("{prefix}{inner_key}");
        if let Some(existing) = used_physical.get(&content_key.to_lowercase()) {
            diagnostics.push(Diagnostic::error(
                "GB004",
                source_rel,
                None,
                format!("重复 key：{existing} 与 {content_key}，已跳过后者"),
            ));
            continue;
        }
        used_physical.insert(content_key.to_lowercase(), content_key.clone());

        let raw = read_source(options.source_root, source_rel)?;
        let body = strip_front_matter(&raw);
        let title = first_heading(body.text);
        let title = if title.is_empty() {
            file_stem(source_rel)
        } else {
            title
        };
        unlisted_pages = unlisted_pages.saturating_add(1);
        let is_index = is_index_key(&content_key);
        tasks.push(PageTask {
            title,
            key: content_key.clone(),
            physical_key: content_key,
            source_rel: source_rel.clone(),
            lang: None,
            lang_dir: if default_run.dir.is_empty() {
                None
            } else {
                Some(default_run.dir.to_string())
            },
            depth: page_depth(&inner_key, options.book.is_some(), false),
            weight: default_listed_count.saturating_add(unlisted_pages),
            is_index,
            listed: false,
            prev: None,
            next: None,
        });
    }

    // Static files: the asset trees, public/, and brand files first; body
    // rewriting may copy more files on demand. Translations share `static/`.
    let mut assets = AssetCopier::new(options.source_root, &static_dir);
    if options.asset_mode == AssetMode::All {
        assets.copy_book_assets()?;
        for run in &runs {
            assets.copy_book_assets_under(run.dir)?;
        }
    }
    assets.copy_public()?;
    assets.copy_brand_files()?;
    if let Some(site_assets) = options.site_assets {
        // Copying a directory into itself (or an ancestor/descendant overlap)
        // can truncate generated static files or recurse into fresh output.
        let source_real = fs::canonicalize(site_assets).map_err(|error| BuildError::Read {
            path: site_assets.display().to_string(),
            source: error,
        })?;
        let static_real = fs::canonicalize(&static_dir).map_err(|error| BuildError::Read {
            path: static_dir.display().to_string(),
            source: error,
        })?;
        if source_real == static_real
            || source_real.starts_with(&static_real)
            || static_real.starts_with(&source_real)
        {
            return Err(BuildError::UnsafePath(site_assets.display().to_string()));
        }
        copy_site_assets(site_assets, &static_dir)?;
    }

    // Page indexes are per language: a link inside `en/` must never resolve a
    // French or default-language source path by accident.
    let mut page_indexes: BTreeMap<String, CaseIndex> = BTreeMap::new();
    for task in &tasks {
        page_indexes
            .entry(task.lang_key())
            .or_default()
            .insert(&task.source_rel);
    }
    for index in page_indexes.values_mut() {
        index.finalize();
    }
    let file_index = build_file_index(options.source_root)?;
    let asset_prefix = prefix.clone();
    // The visible head of the sidebar is part of the first screen, so its
    // titles take part in the font subset calculation.
    let sidebar_titles: Vec<String> = tasks
        .iter()
        .take(20)
        .map(|task| task.title.clone())
        .collect();

    // One batched `git log` per build (empty map when --no-git or no git repo),
    // unless the caller already scanned it once for the whole multi-book build.
    let computed_dates;
    let git_dates: &BTreeMap<String, String> = if let Some(map) = dates {
        map
    } else {
        computed_dates = if options.git_dates {
            crate::multidoc::book::git_dates_map(options.source_root)
        } else {
            BTreeMap::new()
        };
        &computed_dates
    };
    let mut pages = 0usize;
    let mut section_indexes = 0usize;
    let mut heading_map: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut anchor_links: Vec<AnchorLink> = Vec::new();
    let slug_inputs: Vec<(String, String)> = tasks
        .iter()
        .map(|task| {
            (
                slug_namespace(&task.lang_key(), &task.physical_key),
                task.key.clone(),
            )
        })
        .collect();
    let assigned_slugs = assign_dotted_slugs(&slug_inputs);
    let mut slug_lookup: BTreeMap<(String, String), String> = BTreeMap::new();
    for ((namespace, key), slug) in slug_inputs.iter().zip(assigned_slugs.iter()) {
        if let Some(slug) = slug {
            slug_lookup.insert((namespace.clone(), key.clone()), slug.clone());
        }
    }
    for (task_index, task) in tasks.iter().enumerate() {
        if task.listed {
            if task.is_index {
                section_indexes = section_indexes.saturating_add(1);
            } else {
                pages = pages.saturating_add(1);
            }
        }

        let raw = read_source(options.source_root, &task.source_rel)?;
        let body = strip_front_matter(&raw);
        let lang_key = task.lang_key();
        let page_index = page_indexes.get(&lang_key).ok_or_else(|| {
            BuildError::InvalidToc(format!("页面没有可用的同语言索引: {}", task.source_rel))
        })?;
        let mut rewriter = PageLinkRewriter::new(
            &file_index,
            page_index,
            &mut assets,
            &task.source_rel,
            task.depth,
            body.line_offset,
            task.lang_dir.as_deref(),
            options.book,
            &asset_prefix,
            task.lang_key(),
            &slug_lookup,
        );
        let body_text = if options.html_mode == HtmlMode::Strict {
            sanitize_raw_html(body.text)
        } else {
            body.text.to_string()
        };
        let rewritten = rewrite_markdown(&body_text, &mut rewriter);
        let numbered = rewrite_headings(&rewritten);
        heading_map.insert((lang_key.clone(), task.key.clone()), heading_ids(&numbered));
        for (target, anchor) in internal_link_anchors(&numbered) {
            anchor_links.push(AnchorLink {
                source: task.source_rel.clone(),
                lang: lang_key.clone(),
                current_key: task.key.clone(),
                target,
                anchor,
            });
        }
        let (mut page_diagnostics, error) = rewriter.finish();
        diagnostics.append(&mut page_diagnostics);
        if let Some(error) = error {
            return Err(error);
        }

        let target = content_path(&content_dir, &task.physical_key)?;
        create_parent(&target)?;
        let dir_meta = dir_metas.get(&lang_key).unwrap_or(&default_dir_meta);
        let fonts = options.font_subsets.as_deref().map(|subsets| {
            crate::multidoc::book::page_fonts(&task.title, &numbered, subsets, &[], &sidebar_titles)
        });
        let date = git_dates.get(&task.source_rel).map(String::as_str);
        let front_matter = task_front_matter(
            task,
            dir_meta,
            fonts.as_ref(),
            date,
            assigned_slugs.get(task_index).and_then(Option::as_deref),
        );
        write_generated(&target, &front_matter, numbered.trim_start())?;
    }

    // Cross-page anchor validation (GB003), scoped to one language. The anchor
    // is kept in the body; the diagnostic tells the author to fix the
    // heading/link rather than silently emitting a dead fragment.
    for link in anchor_links {
        let key = link.target.as_deref().unwrap_or(&link.current_key);
        if let Some(ids) = heading_map.get(&(link.lang, key.to_string()))
            && !ids.contains(&link.anchor)
        {
            diagnostics.push(Diagnostic::warning(
                "GB003",
                &link.source,
                None,
                format!("锚点 #{} 在 {key} 中不存在", link.anchor),
            ));
        }
    }

    let mut asset_diagnostics = std::mem::take(&mut assets.diagnostics);
    asset_diagnostics.append(&mut diagnostics);
    let diagnostics = asset_diagnostics;
    let static_files = assets.static_files();

    let mut generated_sections = 0usize;
    for run in &runs {
        let lang_key = language_key(run);
        let dir_meta = dir_metas.get(&lang_key).unwrap_or(&default_dir_meta);
        let task_keys: Vec<&str> = tasks
            .iter()
            .filter(|task| task.lang_key() == lang_key)
            .map(|task| task.key.as_str())
            .collect();
        for dir in required_dirs(&task_keys) {
            let key = format!("{dir}/_index.md");
            let physical_key = if run.is_default {
                key.clone()
            } else {
                with_lang_suffix(&key, run.code)
            };
            if used_physical.contains_key(&physical_key.to_lowercase()) {
                continue;
            }
            let target = content_path(&content_dir, &physical_key)?;
            create_parent(&target)?;
            let title = dir_meta.get(&dir).map_or_else(
                || dir.rsplit('/').next().unwrap_or(&dir).to_string(),
                |meta| meta.title.clone(),
            );
            let weight = dir_meta.get(&dir).map_or(999, |meta| meta.weight);
            let front_matter = synthetic_section_front_matter(&title, &key, weight);
            write_generated(&target, &front_matter, "")?;
            generated_sections = generated_sections.saturating_add(1);
        }
    }

    // Zola renders the site root with `index.html`; keep an explicit root
    // section even when the book has no root README so the theme's home route
    // always exists. In multi-book mode the site root belongs to the
    // aggregator, so the book root lives at `content/<slug>/_index.md`.
    if options.book.is_none() {
        for run in &runs {
            let key = "_index.md";
            let physical_key = if run.is_default {
                key.to_string()
            } else {
                with_lang_suffix(key, run.code)
            };
            if used_physical.contains_key(&physical_key.to_lowercase()) {
                continue;
            }
            let target = content_path(&content_dir, &physical_key)?;
            create_parent(&target)?;
            let title = if run.is_default {
                if options.site_title.is_empty() {
                    "Home"
                } else {
                    options.site_title.as_str()
                }
            } else {
                run.title
            };
            let front_matter = root_section_front_matter(title);
            write_generated(&target, &front_matter, "")?;
            generated_sections = generated_sections.saturating_add(1);
        }
    }

    write_toc(parsed, options)?;
    write_zola_config(options)?;
    write_build_script(options.output_dir)?;
    write_pagefind_config(options.output_dir)?;

    Ok(BuildReport {
        pages,
        section_indexes,
        unlisted_pages,
        generated_sections,
        groups: parsed.group_count(),
        static_files,
        diagnostics,
        output: options.output_dir.to_path_buf(),
    })
}

/// One language of a materialization run.
struct LanguageRun<'a> {
    code: &'a str,
    title: &'a str,
    parsed: &'a ParsedSummary,
    dir: &'a str,
    is_default: bool,
}

/// Default language first, then the remaining LANGS.md order.
fn language_runs<'a>(
    parsed: &'a ParsedSummary,
    options: &'a BuildOptions<'a>,
) -> Result<Vec<LanguageRun<'a>>, BuildError> {
    let Some(multilingual) = options.multilingual else {
        return Ok(vec![LanguageRun {
            code: "",
            title: options.title,
            parsed,
            dir: "",
            is_default: true,
        }]);
    };

    let default = multilingual
        .languages
        .iter()
        .find(|language| language.spec.code == multilingual.default)
        .ok_or_else(|| BuildError::MissingDefaultLanguage(multilingual.default.to_string()))?;
    let mut runs = Vec::with_capacity(multilingual.languages.len());
    runs.push(LanguageRun {
        code: &default.spec.code,
        title: default.title,
        parsed,
        dir: &default.spec.code,
        is_default: true,
    });
    for language in multilingual.languages {
        if language.spec.code != multilingual.default {
            runs.push(LanguageRun {
                code: &language.spec.code,
                title: language.title,
                parsed: language.parsed,
                dir: &language.spec.code,
                is_default: false,
            });
        }
    }
    Ok(runs)
}

/// Language bucket for pager, indexes and heading maps. The default language
/// uses the empty key so single-language output keeps the same shape.
fn language_key(run: &LanguageRun<'_>) -> String {
    if run.is_default {
        String::new()
    } else {
        run.code.to_string()
    }
}

fn translation_lang(run: &LanguageRun<'_>) -> Option<String> {
    if run.is_default {
        None
    } else {
        Some(run.code.to_string())
    }
}

fn source_prefix(dir: &str) -> String {
    if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    }
}

fn strip_dir_prefix<'a>(path: &'a str, dir: &str) -> &'a str {
    if dir.is_empty() {
        return path;
    }
    path.strip_prefix(dir)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(path)
}

/// `guide/a.md` in a translated language becomes `guide/a.<lang>.md`.
fn with_lang_suffix(key: &str, lang: &str) -> String {
    match key.strip_suffix(".md") {
        Some(stem) => format!("{stem}.{lang}.md"),
        None => key.to_string(),
    }
}

/// Depth of the rendered URL below the site root.
///
/// The language prefix and the book slug are both URL path segments, so each
/// adds one `../` to the asset-relative prefix. `url_depth` already counts the
/// book prefix because callers pass the logical key without it.
fn page_depth(inner_key: &str, book: bool, translated: bool) -> usize {
    url_depth(inner_key)
        .saturating_add(usize::from(book))
        .saturating_add(usize::from(translated))
}

fn assign_pager(tasks: &mut [PageTask]) {
    let pager: Vec<(String, String)> = tasks
        .iter()
        .map(|task| (task.title.clone(), format!("@/{}", task.key)))
        .collect();
    for (index, task) in tasks.iter_mut().enumerate() {
        task.prev = index
            .checked_sub(1)
            .and_then(|previous| pager.get(previous))
            .cloned();
        task.next = index
            .checked_add(1)
            .and_then(|next| pager.get(next))
            .cloned();
    }
}

#[derive(Debug, Clone)]
struct PageTask {
    title: String,
    /// Logical content key without language suffix or language directory.
    key: String,
    /// File written under `content/`; translated pages carry `.<lang>.md`.
    physical_key: String,
    /// Source path relative to the book root, including the language directory.
    source_rel: String,
    /// `None` for the default language, `Some(code)` for translations.
    lang: Option<String>,
    /// Language directory used to strip `@/` targets; `None` when the book has
    /// no LANGS.md.
    lang_dir: Option<String>,
    /// Number of `../` needed to reach the site root from the page URL.
    depth: usize,
    weight: usize,
    is_index: bool,
    listed: bool,
    prev: Option<(String, String)>,
    next: Option<(String, String)>,
}

impl PageTask {
    fn lang_key(&self) -> String {
        self.lang.clone().unwrap_or_default()
    }
}

struct AnchorLink {
    source: String,
    lang: String,
    current_key: String,
    target: Option<String>,
    anchor: String,
}

fn ordered_entries(parsed: &ParsedSummary) -> Vec<&PageEntry> {
    let mut ordered: Vec<&PageEntry> = parsed.pages.iter().chain(parsed.indexes.iter()).collect();
    // SUMMARY lines increase in document order, and a parent is always listed
    // before its children, so sorting by line reproduces the flat pager order.
    ordered.sort_by_key(|entry| entry.line);
    ordered
}

#[derive(Debug, Clone)]
struct DirMeta {
    title: String,
    weight: usize,
}

/// Map a content directory to the chapter group that owns it.
fn directory_metadata(groups: &[TocGroup]) -> BTreeMap<String, DirMeta> {
    let mut map: BTreeMap<String, DirMeta> = BTreeMap::new();
    for group in groups {
        for (index, item) in group.items.iter().enumerate() {
            if let Some(children) = &item.children {
                collect_dir_meta(children, &item.title, index.saturating_add(1), &mut map);
            }
        }
    }

    // Nested directories inherit the nearest mapped descendant's chapter.
    let leaves: Vec<(String, String, usize)> = map
        .iter()
        .map(|(dir, meta)| (dir.clone(), meta.title.clone(), meta.weight))
        .collect();
    for (dir, title, weight) in leaves {
        let mut current = parent_dir(&dir);
        while !current.is_empty() {
            map.entry(current.clone()).or_insert_with(|| DirMeta {
                title: title.clone(),
                weight,
            });
            current = parent_dir(&current);
        }
    }
    map
}

fn prefix_dir_meta(map: BTreeMap<String, DirMeta>, prefix: &str) -> BTreeMap<String, DirMeta> {
    if prefix.is_empty() {
        return map;
    }
    map.into_iter()
        .map(|(dir, meta)| (format!("{prefix}{dir}"), meta))
        .collect()
}

fn collect_dir_meta(
    items: &[TocItem],
    chapter: &str,
    ordinal: usize,
    map: &mut BTreeMap<String, DirMeta>,
) {
    for item in items {
        if let Some(key) = &item.key {
            let dir = parent_dir(key);
            if !dir.is_empty() {
                map.entry(dir).or_insert_with(|| DirMeta {
                    title: chapter.to_string(),
                    weight: ordinal,
                });
            }
        }
        if let Some(children) = &item.children {
            collect_dir_meta(children, chapter, ordinal, map);
        }
    }
}

fn required_dirs(keys: &[&str]) -> BTreeSet<String> {
    let mut dirs = BTreeSet::new();
    for key in keys {
        let mut dir = parent_dir(key);
        while !dir.is_empty() {
            dirs.insert(dir.clone());
            dir = parent_dir(&dir);
        }
    }
    dirs
}

fn section_weight(dir: &str, meta: &BTreeMap<String, DirMeta>, fallback: usize) -> usize {
    if dir.is_empty() {
        // The root section is not part of any chapter group.
        return 0;
    }
    meta.get(dir).map_or(fallback, |entry| entry.weight)
}

fn task_front_matter(
    task: &PageTask,
    dir_meta: &BTreeMap<String, DirMeta>,
    fonts: Option<&crate::multidoc::book::PageFonts>,
    date: Option<&str>,
    slug: Option<&str>,
) -> String {
    if task.is_index {
        let dir = parent_dir(&task.key);
        let weight = if task.listed {
            section_weight(&dir, dir_meta, task.weight)
        } else if dir.is_empty() {
            0
        } else {
            // A directory that SUMMARY.md never mentions sorts after every
            // chapter, matching the reference converter's `999` fallback.
            dir_meta.get(&dir).map_or(999, |meta| meta.weight)
        };
        section_front_matter(
            &task.title,
            &task.key,
            Some(task.source_rel.as_str()),
            weight,
            &dir,
            task.prev.as_ref(),
            task.next.as_ref(),
            fonts,
            date,
        )
    } else {
        page_front_matter(
            &task.title,
            &task.key,
            &task.source_rel,
            task.weight,
            task.prev.as_ref(),
            task.next.as_ref(),
            fonts,
            date,
            slug,
        )
    }
}

#[expect(clippy::too_many_arguments)]
fn page_front_matter(
    title: &str,
    key: &str,
    source_rel: &str,
    weight: usize,
    prev: Option<&(String, String)>,
    next: Option<&(String, String)>,
    fonts: Option<&crate::multidoc::book::PageFonts>,
    date: Option<&str>,
    slug: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str("+++\n");
    push_key_value(&mut out, "title", title);
    out.push_str("template = \"page.html\"\n");
    let _ = writeln!(out, "weight = {weight}");
    if let Some(slug) = slug {
        push_key_value(&mut out, "slug", slug);
    }
    if let Some(date) = date {
        // `%cI` is strict RFC 3339 and valid as an unquoted TOML datetime.
        let _ = writeln!(out, "date = {date}");
    }
    out.push_str("[extra]\n");
    push_key_value(&mut out, "nav_key", key);
    push_key_value(&mut out, "edit_path", source_rel);
    if let Some(date) = date {
        push_key_value(&mut out, "updated", date);
    }
    push_prev_next(&mut out, prev, next);
    push_font_fields(&mut out, fonts);
    out.push_str("+++\n");
    out
}

#[expect(clippy::too_many_arguments)]
fn section_front_matter(
    title: &str,
    key: &str,
    source_rel: Option<&str>,
    weight: usize,
    dir: &str,
    prev: Option<&(String, String)>,
    next: Option<&(String, String)>,
    fonts: Option<&crate::multidoc::book::PageFonts>,
    date: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str("+++\n");
    push_key_value(&mut out, "title", title);
    if dir.is_empty() {
        out.push_str("template = \"index.html\"\n");
    } else {
        out.push_str("template = \"section.html\"\n");
    }
    out.push_str("sort_by = \"weight\"\n");
    // Root section omits `nav_key`; the theme falls back to `doc.relative_path`
    // (`_index.md`) which matches the root toc item's v1 key. Sections in Zola
    // do not accept top-level `date`/`updated`, so only `extra.updated` is set.
    if !dir.is_empty() {
        let _ = writeln!(out, "weight = {weight}");
    }
    out.push_str("[extra]\n");
    if !dir.is_empty() {
        push_key_value(&mut out, "nav_key", key);
    }
    if let Some(source_rel) = source_rel {
        push_key_value(&mut out, "edit_path", source_rel);
    }
    if let Some(date) = date {
        push_key_value(&mut out, "updated", date);
    }
    push_prev_next(&mut out, prev, next);
    push_font_fields(&mut out, fonts);
    out.push_str("+++\n");
    out
}

/// `font_preload`: the per-page subset list the theme preloads. The
/// first-screen text used to select those subsets is not written to the front
/// matter (templates never read it; 2026-12-30 审计 B45 移除死数据).
fn push_font_fields(out: &mut String, fonts: Option<&crate::multidoc::book::PageFonts>) {
    let Some(fonts) = fonts else {
        return;
    };
    if !fonts.preload.is_empty() {
        let list = fonts
            .preload
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(out, "font_preload = [{list}]");
    }
}

fn synthetic_section_front_matter(title: &str, nav_key: &str, weight: usize) -> String {
    let mut out = String::new();
    out.push_str("+++\n");
    push_key_value(&mut out, "title", title);
    out.push_str("template = \"section.html\"\n");
    // The directory exists only to keep the Zola section hierarchy; it has no
    // page of its own.
    out.push_str("render = false\n");
    out.push_str("sort_by = \"weight\"\n");
    let _ = writeln!(out, "weight = {weight}");
    out.push_str("[extra]\n");
    // The directory exists only to keep the Zola section hierarchy; the
    // page itself is not rendered. `no_page` is a boolean, so it must not be
    // written as a quoted string.
    out.push_str("no_page = true\n");
    push_key_value(&mut out, "nav_key", nav_key);
    out.push_str("+++\n");
    out
}

fn root_section_front_matter(title: &str) -> String {
    let mut out = String::new();
    out.push_str("+++\n");
    push_key_value(&mut out, "title", title);
    out.push_str("template = \"index.html\"\n");
    out.push_str("sort_by = \"weight\"\n");
    out.push_str("[extra]\n");
    // TOC v1 keys carry `.md` and match `doc.relative_path` (`_index.md`).
    push_key_value(&mut out, "nav_key", "_index.md");
    out.push_str("+++\n");
    out
}

fn natural_file_stem(content_rel: &str) -> Option<String> {
    let file = content_rel.rsplit('/').next().unwrap_or(content_rel);
    if file.eq_ignore_ascii_case("_index.md") || file.eq_ignore_ascii_case("index.md") {
        return None;
    }
    let stem = match file.get(file.len().saturating_sub(3)..) {
        Some(extension) if extension.eq_ignore_ascii_case(".md") => {
            file.get(..file.len().saturating_sub(3)).unwrap_or(file)
        }
        _ => file,
    };
    if stem.is_empty() {
        None
    } else {
        Some(stem.to_string())
    }
}

fn dotted_slug_base(content_rel: &str) -> Option<String> {
    if content_rel.ends_with("_index.md") {
        return None;
    }
    let stem = natural_file_stem(content_rel)?;
    if !stem.contains('.') {
        return None;
    }
    let slug = stem.replace('.', "-");
    if slug.trim_matches('-').is_empty() {
        None
    } else {
        Some(slug)
    }
}

/// Explicit slugs for non-section pages whose filename stem contains `.`
/// (`foo.org.md` → `foo-org`, `13.2.md` → `13-2`). Zola's `slugify.paths =
/// "safe"` keeps dots, and static hosts with trailing-slash redirects treat a
/// dot suffix in the last URL segment as a file extension and 308-strip the
/// trailing slash, breaking page-relative image URLs.
///
/// Natural dot-free slugs are reserved first so a dotted file never steals an
/// existing `foo-org` slug from `foo-org.md`; conflicts get `-2`, `-3` suffixes
/// in deterministic input order. Returns `Vec<Option<String>>` parallel to
/// `entries`, each entry being `(namespace_dir, stem_source_rel)`. Sections
/// (`_index.md`) and dot-free stems stay `None` so output is unchanged for them.
pub(crate) fn assign_dotted_slugs(entries: &[(String, String)]) -> Vec<Option<String>> {
    let mut used: BTreeSet<(String, String)> = BTreeSet::new();
    for (ns_dir, source) in entries {
        if let Some(stem) = natural_file_stem(source)
            && !stem.contains('.')
        {
            used.insert((ns_dir.clone(), stem));
        }
    }
    entries
        .iter()
        .map(|(ns_dir, source)| {
            let base = dotted_slug_base(source)?;
            let mut candidate = base.clone();
            let mut suffix = 1usize;
            while used.contains(&(ns_dir.clone(), candidate.clone())) {
                suffix = suffix.saturating_add(1);
                candidate = format!("{base}-{suffix}");
            }
            used.insert((ns_dir.clone(), candidate.clone()));
            Some(candidate)
        })
        .collect()
}

fn push_key_value(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(" = ");
    out.push_str(&toml_string(value));
    out.push('\n');
}

fn push_prev_next(
    out: &mut String,
    prev: Option<&(String, String)>,
    next: Option<&(String, String)>,
) {
    for (name, entry) in [("prev", prev), ("next", next)] {
        let Some((title, path)) = entry else {
            continue;
        };
        out.push_str(name);
        out.push_str(" = { title = ");
        out.push_str(&toml_string(title));
        out.push_str(", path = ");
        out.push_str(&toml_string(path));
        out.push_str(" }\n");
    }
}

fn write_toc(parsed: &ParsedSummary, options: &BuildOptions<'_>) -> Result<(), BuildError> {
    let Some(multilingual) = options.multilingual else {
        let mut groups = parsed.groups.clone();
        if let Some(book) = options.book {
            prefix_toc(&mut groups, book);
        }
        let filename = match options.book {
            Some(book) => format!("toc.doc.{book}.json"),
            None => "toc.json".to_string(),
        };
        if options.book.is_none() {
            // The site-level sidebar data of a single-book site carries only
            // the groups. A title would make the theme render a book-title row
            // that links to the current section, which does not exist as a
            // page.
            return write_site_toc(&groups, &options.output_dir.join(filename));
        }
        return write_toc_document(&groups, options, options.title, &filename);
    };

    for language in multilingual.languages {
        let mut groups = language.parsed.groups.clone();
        if let Some(book) = options.book {
            prefix_toc(&mut groups, book);
        }
        let filename = match options.book {
            Some(book) => format!("toc.doc.{book}.{}.json", language.spec.code),
            None if language.spec.code == multilingual.default => "toc.json".to_string(),
            None => format!("toc.{}.json", language.spec.code),
        };
        if options.book.is_none() {
            write_site_toc(&groups, &options.output_dir.join(filename))?;
            continue;
        }
        write_toc_document(&groups, options, language.title, &filename)?;
    }

    // Multi-book sites keep a language-less default TOC as a fallback for the
    // theme's candidate order; the site-level `toc.json` belongs to the
    // aggregator and must not be written here.
    if let Some(book) = options.book {
        let default = multilingual
            .languages
            .iter()
            .find(|language| language.spec.code == multilingual.default)
            .ok_or_else(|| BuildError::MissingDefaultLanguage(multilingual.default.to_string()))?;
        let mut groups = default.parsed.groups.clone();
        prefix_toc(&mut groups, book);
        write_toc_document(
            &groups,
            options,
            default.title,
            &format!("toc.doc.{book}.json"),
        )?;
    }

    Ok(())
}

/// Write the site-level sidebar data as a validated TOC v1 document without
/// `book`/`title`/`home` (single-book sites omit those per contract).
fn write_site_toc(groups: &[TocGroup], path: &Path) -> Result<(), BuildError> {
    let document = TocDocument::new(groups.to_vec());
    write_validated_toc(&document, path)
}

fn write_validated_toc(document: &TocDocument, path: &Path) -> Result<(), BuildError> {
    document
        .validate()
        .map_err(|error| BuildError::InvalidToc(error.to_string()))?;
    let json = document
        .to_json_pretty()
        .map_err(|error| BuildError::InvalidToc(error.to_string()))?;
    fs::write(path, json.as_bytes()).map_err(|source| BuildError::Write {
        path: path.display().to_string(),
        source,
    })
}

fn write_toc_document(
    groups: &[TocGroup],
    options: &BuildOptions<'_>,
    title: &str,
    filename: &str,
) -> Result<(), BuildError> {
    let mut document = TocDocument::new(groups.to_vec());
    document.book = options.book.map(str::to_string);
    document.title = Some(title.to_string());
    write_validated_toc(&document, &options.output_dir.join(filename))
}

pub(crate) fn prefix_toc(groups: &mut [TocGroup], book: &str) {
    for group in groups {
        if let Some(link) = &mut group.link
            && let Some(rest) = link.strip_prefix("@/")
        {
            *link = format!("@/{book}/{rest}");
        }
        if let Some(keys) = &mut group.keys {
            for key in keys {
                key.insert_str(0, &format!("{book}/"));
            }
        }
        for item in &mut group.items {
            prefix_item(item, book);
        }
    }
}

fn prefix_item(item: &mut TocItem, book: &str) {
    if let Some(path) = &mut item.path
        && let Some(rest) = path.strip_prefix("@/")
    {
        *path = format!("@/{book}/{rest}");
    }
    if let Some(key) = &mut item.key {
        key.insert_str(0, &format!("{book}/"));
    }
    if let Some(keys) = &mut item.keys {
        for key in keys {
            key.insert_str(0, &format!("{book}/"));
        }
    }
    if let Some(children) = &mut item.children {
        for child in children {
            prefix_item(child, book);
        }
    }
}

fn write_zola_config(options: &BuildOptions<'_>) -> Result<(), BuildError> {
    let mut config = String::new();
    config.push_str("# Generated by `gitbook2zola build` (P2b2a). Edit the book, not this file.\n");
    config.push_str("base_url = ");
    config.push_str(&toml_string(options.base_url));
    config.push('\n');
    config.push_str("title = ");
    config.push_str(&toml_string(options.title));
    config.push('\n');
    if let Some(description) = options
        .preset
        .and_then(|preset| preset.description.as_deref())
    {
        config.push_str("description = ");
        config.push_str(&toml_string(description));
        config.push('\n');
    }
    let default_language = options
        .multilingual
        .map(|multilingual| multilingual.default)
        .or(options.language)
        .or_else(|| {
            options
                .preset
                .and_then(|preset| preset.default_language.as_deref())
        });
    if let Some(language) = default_language {
        config.push_str("default_language = ");
        config.push_str(&toml_string(language));
        config.push('\n');
    }
    let _ = writeln!(config, "theme = {}", toml_string(options.theme_name));
    config.push_str("compile_sass = false\n");
    // 与多书构建器一致：主题脚本按 DOM 读值，不受 HTML 压缩影响。
    config.push_str("minify_html = true\n");
    // GitBook bodies may contain `{{ … }}` or `{% … %}` fragments; keep them
    // untouched instead of letting Tera evaluate book text.
    config.push_str("skip_content_templating = [\"**/*.md\"]\n");
    if options.preset.is_some() {
        // The reference converter always generated a feed; preset RSS links
        // point at /feed.rss, which build.sh aliases from feed.xml. The theme
        // ships templates/atom.xml as well, so publish Atom alongside RSS.
        config.push_str(
            "generate_feeds = true\nfeed_filenames = [\"feed.xml\", \"atom.xml\"]\nfeed_limit = 20\n",
        );
    }
    // Explicit IDs written by `rewrite_headings` are used verbatim; the
    // fallback slugifier is fixed so pages without an ID stay deterministic.
    config.push_str("\n[slugify]\nanchors = \"on\"\npaths = \"safe\"\n");
    // Keep the Markdown/rendering settings in sync with the TS converter and
    // the theme's `pre.giallo` CSS. Without `[markdown.highlighting]`, Zola
    // emits a bare `<pre><code>` and the code block loses its background,
    // line numbers, language label and copy button.
    config.push_str(
        "\n[markdown]\n\
         smart_punctuation = false\n\
         bottom_footnotes = true\n\
         lazy_async_image = true\n\
         github_alerts = true\n\
         insert_anchor_links = \"right\"\n\
         external_links_target_blank = true\n\
         external_links_no_referrer = true\n\
         external_links_external = false\n\
         \n[markdown.highlighting]\n\
         style = \"inline\"\n\
         light_theme = \"github-light-high-contrast\"\n\
         dark_theme = \"github-dark-high-contrast\"\n\
         error_on_missing_language = false\n\
         add_color_scheme = false\n\
         data_attr_position = \"pre\"\n",
    );
    if options.preset.is_some() {
        // The reference converter treated broken internal links as errors.
        config.push_str("\n[link_checker]\ninternal_level = \"error\"\n");
    }
    // The theme hides the search UI unless the site opts in. `build.sh` runs
    // Pagefind after `zola build`, so the two settings stay in lockstep.
    let mut extra = toml::Table::new();
    if let Some(preset) = options.preset {
        for (key, value) in &preset.extra {
            extra.insert(key.clone(), value.clone());
        }
    }
    extra.insert("pagefind".to_string(), toml::Value::Boolean(true));
    if let Some(multilingual) = options.multilingual {
        // The theme's switcher reads `extra.language_names`; `[translations]`
        // only exists for non-default languages in `config.languages`, so the
        // default language's display name must live here too.
        let mut names = toml::Table::new();
        for language in multilingual.languages {
            names.insert(
                language.spec.code.clone(),
                toml::Value::String(language.spec.label.clone()),
            );
        }
        extra.insert("language_names".to_string(), toml::Value::Table(names));
    }
    // `--site-assets` copies files verbatim; the preset names `logo` and
    // `favicon`, so the converter never guesses icon file names.
    config.push_str("\n[extra]\n");
    config.push_str(&render_extra(&extra)?);

    if let Some(multilingual) = options.multilingual {
        // Zola 只把顶层的 generate_feeds / feed_filenames 合进默认语言，不会
        // 继承给其他 [languages.*]；每种语言都要显式写出，才会各自生成一份
        // <lang>/feed.xml，满足“每种语言生成自己的 feed.xml”的契约。
        let generate_feeds = options.preset.is_some();
        for language in multilingual.languages {
            let code = &language.spec.code;
            let _ = writeln!(config, "\n[languages.{code}]");
            // Zola rejects a default-language `title` that duplicates the
            // top-level one; the default language uses the site title there.
            if code != multilingual.default {
                let _ = writeln!(config, "title = {}", toml_string(language.title));
            }
            if generate_feeds {
                config.push_str(
                    "generate_feeds = true\nfeed_filenames = [\"feed.xml\", \"atom.xml\"]\n",
                );
            }
            let _ = writeln!(
                config,
                "\n[languages.{code}.translations]\nlanguage_name = {}",
                toml_string(&language.spec.label)
            );
        }
    }

    let path = options.output_dir.join("zola.toml");
    fs::write(&path, config.as_bytes()).map_err(|source| BuildError::Write {
        path: path.display().to_string(),
        source,
    })
}

/// Serialize an `[extra]` table as the body of that section.
///
/// Nested arrays of tables must come out as `[[extra.nav]]`, not `[[nav]]`,
/// so the table is serialized under its real key and the leading `[extra]`
/// header is stripped.
fn render_extra(extra: &toml::Table) -> Result<String, BuildError> {
    let mut wrapper = toml::Table::new();
    wrapper.insert("extra".to_string(), toml::Value::Table(extra.clone()));
    let text = toml::to_string(&wrapper)
        .map_err(|error| BuildError::Config(format!("无法序列化 [extra]: {error}")))?;
    Ok(text.strip_prefix("[extra]\n").unwrap_or(&text).to_string())
}

fn write_build_script(output_dir: &Path) -> Result<(), BuildError> {
    let path = output_dir.join("build.sh");
    fs::write(&path, crate::BUILD_SCRIPT.as_bytes()).map_err(|source| BuildError::Write {
        path: path.display().to_string(),
        source,
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(&path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o755);
            let _ = fs::set_permissions(&path, permissions);
        }
    }
    Ok(())
}

fn write_pagefind_config(output_dir: &Path) -> Result<(), BuildError> {
    let config = "site: public
exclude_selectors:
  - \"a.header-anchor\"
  - \".VPSidebar\"
  - \".VPDocAside\"
  - \".VPLocalNav\"
  - \".VPDocFooter\"
  - \".VPNav\"
";
    let path = output_dir.join("pagefind.yml");
    fs::write(&path, config.as_bytes()).map_err(|source| BuildError::Write {
        path: path.display().to_string(),
        source,
    })
}

fn prepare_output(
    output: &Path,
    force: bool,
    options: &BuildOptions<'_>,
) -> Result<(), BuildError> {
    match fs::symlink_metadata(output) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(BuildError::OutputNotDirectory(output.display().to_string()));
            }
            let mut entries = fs::read_dir(output).map_err(|source| BuildError::Write {
                path: output.display().to_string(),
                source,
            })?;
            if entries.next().is_some() && !force {
                return Err(BuildError::OutputNotEmpty(output.display().to_string()));
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(BuildError::Write {
                path: output.display().to_string(),
                source,
            });
        }
    }

    fs::create_dir_all(output).map_err(|source| BuildError::Write {
        path: output.display().to_string(),
        source,
    })?;
    if force {
        for name in GENERATED_ENTRIES {
            remove_generated(&output.join(name))?;
        }
        // `toc.<lang>.json` and `toc.doc.<slug>.<lang>.json` are generated too;
        // leaving a stale language file behind would switch the site to an old
        // sidebar after the LANGS list changes. Only the exact names this
        // build can emit are removed: `--force` must never delete a user's
        // `toc.notes.json` or any other unrelated file.
        remove_generated_tocs(output, options)?;
    }
    Ok(())
}

fn remove_generated_tocs(output: &Path, options: &BuildOptions<'_>) -> Result<(), BuildError> {
    let mut names = BTreeSet::new();
    names.insert("toc.json".to_string());
    if let Some(multilingual) = options.multilingual {
        for language in multilingual.languages {
            names.insert(format!("toc.{}.json", language.spec.code));
        }
    }
    if let Some(book) = options.book {
        names.insert(format!("toc.doc.{book}.json"));
        if let Some(multilingual) = options.multilingual {
            for language in multilingual.languages {
                names.insert(format!("toc.doc.{book}.{}.json", language.spec.code));
            }
        }
    }
    for name in names {
        remove_generated(&output.join(name))?;
    }
    Ok(())
}

/// Remove one generated entry without following links. A pre-existing
/// `content/` junction must never delete the directory it points at.
fn remove_generated(path: &Path) -> Result<(), BuildError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(BuildError::Write {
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
    result.map_err(|source| BuildError::Write {
        path: path.display().to_string(),
        source,
    })
}

fn read_source(root: &Path, source_rel: &str) -> Result<String, BuildError> {
    let mut path = root.to_path_buf();
    for part in source_rel.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(BuildError::UnsafePath(source_rel.to_string()));
        }
        path.push(part);
    }
    // A symlink committed to a book repository could point outside the
    // checkout and publish a host file as a page. Reject links directly and
    // also verify the resolved target stays inside the canonical book root
    // (which catches symlinked parent directories).
    let metadata = fs::symlink_metadata(&path).map_err(|source| BuildError::Read {
        path: source_rel.to_string(),
        source,
    })?;
    if metadata.file_type().is_symlink() {
        return Err(BuildError::UnsafePath(source_rel.to_string()));
    }
    let root_real = canonical_root(root)?;
    if !real_inside(&root_real, &path) {
        return Err(BuildError::UnsafePath(source_rel.to_string()));
    }
    fs::read_to_string(&path).map_err(|source| BuildError::Read {
        path: source_rel.to_string(),
        source,
    })
}

/// A Markdown body plus the number of lines removed with its front matter.
struct Body<'a> {
    text: &'a str,
    line_offset: usize,
}

/// Drop a leading TOML or YAML front matter block.
///
/// `GitBook` books rarely have one, but a migrated page may; the converter
/// writes its own front matter and must not nest the old block inside the
/// body. `line_offset` keeps diagnostics pointed at the original file.
fn strip_front_matter(content: &str) -> Body<'_> {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    for delimiter in ["+++", "---"] {
        let Some(rest) = content.strip_prefix(delimiter) else {
            continue;
        };
        let Some(rest) = rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix('\n'))
        else {
            continue;
        };
        // `---` 开头的 Markdown 也可能是主题分隔线（水平线）而非 YAML 前置元数据：
        // 只有其后第一行形如 YAML 键值（`key:`）时才把 `---...---` 当作 front matter，
        // 否则保留正文原样。`+++` 是 TOML front matter 的专用围栏，仍按配对剥离。
        if delimiter == "---" {
            let first_line = rest
                .split_inclusive('\n')
                .next()
                .unwrap_or("")
                .trim_end_matches(['\r', '\n']);
            let looks_like_yaml = {
                let mut chars = first_line.chars();
                match chars.next() {
                    Some(first) if first.is_ascii_alphabetic() || first == '_' => {
                        let head = first_line.split_once(':').is_some_and(|(key, _)| {
                            key.chars().all(|c| {
                                c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ' ')
                            })
                        });
                        head && !first_line.trim_start().starts_with('#')
                    }
                    _ => false,
                }
            };
            if !looks_like_yaml {
                continue;
            }
        }
        let mut offset = 0usize;
        for line in rest.split_inclusive('\n') {
            let trimmed = line.trim_end_matches(['\r', '\n']).trim_end();
            offset = offset.saturating_add(line.len());
            if trimmed == delimiter {
                let Some(body) = rest.get(offset..) else {
                    break;
                };
                let removed_len = content.len().saturating_sub(body.len());
                let Some(removed) = content.get(..removed_len) else {
                    break;
                };
                return Body {
                    text: body,
                    line_offset: removed.matches('\n').count(),
                };
            }
        }
    }
    Body {
        text: content,
        line_offset: 0,
    }
}

fn content_path(content_dir: &Path, key: &str) -> Result<PathBuf, BuildError> {
    let mut path = content_dir.to_path_buf();
    for part in key.split('/') {
        if !crate::resolve::is_safe_path_segment(part) {
            return Err(BuildError::UnsafePath(key.to_string()));
        }
        path.push(part);
    }
    Ok(path)
}

fn create_parent(path: &Path) -> Result<(), BuildError> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    fs::create_dir_all(parent).map_err(|source| BuildError::Write {
        path: parent.display().to_string(),
        source,
    })
}

/// Copy every regular file below `--site-assets` into `static/`, preserving
/// subdirectories. The directory is an explicit CLI input, not part of the
/// (untrusted) book, but links are rejected so a link inside `--site-assets`
/// cannot copy a host file into the published output. Icon names are chosen by
/// the preset (`logo`, `favicon`), not guessed here.
fn copy_site_assets(source: &Path, static_dir: &Path) -> Result<(), BuildError> {
    let source_root = fs::canonicalize(source).map_err(|error| BuildError::Read {
        path: source.display().to_string(),
        source: error,
    })?;
    let metadata = fs::symlink_metadata(source).map_err(|error| BuildError::Read {
        path: source.display().to_string(),
        source: error,
    })?;
    if metadata.file_type().is_symlink() {
        return Err(BuildError::UnsafePath(source.display().to_string()));
    }
    let mut stack = vec![source_root.clone()];
    let mut visited: Vec<PathBuf> = vec![source_root.clone()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|source| BuildError::ReadDirectory {
            path: dir.display().to_string(),
            source,
        })?;
        for entry in entries {
            let entry = entry.map_err(|source| BuildError::ReadDirectory {
                path: dir.display().to_string(),
                source,
            })?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).map_err(|source| BuildError::Read {
                path: path.display().to_string(),
                source,
            })?;
            if metadata.file_type().is_symlink() {
                return Err(BuildError::UnsafePath(path.display().to_string()));
            }
            if metadata.is_dir() {
                let real = fs::canonicalize(&path).map_err(|source| BuildError::Read {
                    path: path.display().to_string(),
                    source,
                })?;
                if !real.starts_with(&source_root) {
                    return Err(BuildError::UnsafePath(path.display().to_string()));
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
            // `strip_prefix` only fails when `path` is not under `source_root`;
            // the original error is a unit `StripPrefixError` with no detail.
            let relative = path
                .strip_prefix(&source_root)
                .map_err(|_error| BuildError::UnsafePath(path.display().to_string()))?;
            let real = fs::canonicalize(&path).map_err(|source| BuildError::Read {
                path: path.display().to_string(),
                source,
            })?;
            if !real.starts_with(&source_root) {
                return Err(BuildError::UnsafePath(path.display().to_string()));
            }
            let to = static_dir.join(relative);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|source| BuildError::Write {
                    path: parent.display().to_string(),
                    source,
                })?;
            }
            fs::copy(&real, &to).map_err(|source| BuildError::Read {
                path: path.display().to_string(),
                source,
            })?;
        }
    }
    Ok(())
}

fn write_generated(path: &Path, front_matter: &str, body: &str) -> Result<(), BuildError> {
    let mut content = String::with_capacity(
        front_matter
            .len()
            .saturating_add(body.len())
            .saturating_add(1),
    );
    content.push_str(front_matter);
    content.push('\n');
    content.push_str(body);
    fs::write(path, content.as_bytes()).map_err(|source| BuildError::Write {
        path: path.display().to_string(),
        source,
    })
}

fn is_index_key(key: &str) -> bool {
    key.rsplit('/').next() == Some("_index.md")
}

fn parent_dir(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((parent, _)) => parent.to_string(),
        None => String::new(),
    }
}

fn file_stem(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    match file.rfind('.') {
        Some(index) => file.get(..index).unwrap_or(file).to_string(),
        None => file.to_string(),
    }
}

fn is_summary_file(source_rel: &str) -> bool {
    let file = source_rel.rsplit('/').next().unwrap_or(source_rel);
    file.eq_ignore_ascii_case("summary.md")
}

fn is_langs_file(source_rel: &str) -> bool {
    let file = source_rel.rsplit('/').next().unwrap_or(source_rel);
    file.eq_ignore_ascii_case("langs.md")
}

fn is_license_file(source_rel: &str) -> bool {
    let file = source_rel.rsplit('/').next().unwrap_or(source_rel);
    let upper = file.to_uppercase();
    ["LICENSE", "COPYING"]
        .iter()
        .any(|stem| upper == *stem || upper.starts_with(&format!("{stem}.")))
}

/// Encode a TOML basic string. Book titles can contain quotes, backslashes and
/// newlines, so this is not a `replace('"', "\\\"")` shortcut.
#[must_use]
pub fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len().saturating_add(2));
    out.push('"');
    for character in value.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character => {
                let code = u32::from(character);
                if code < 0x20 || character == '\u{7f}' {
                    let _ = write!(out, "\\u{code:04X}");
                } else {
                    out.push(character);
                }
            }
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------------------
// Markdown discovery
// ---------------------------------------------------------------------------

/// Sorted, depth-first list of Markdown files in the book, optionally starting
/// at `start_rel` (a language directory) while returning paths relative to the
/// book root.
fn walk_markdown(
    root: &Path,
    start_rel: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<String>, BuildError> {
    let root_real = canonical_root(root)?;
    let mut files = Vec::new();
    walk_markdown_dir(root, &root_real, start_rel, diagnostics, &mut files)?;
    Ok(files)
}

fn walk_markdown_dir(
    root: &Path,
    root_real: &Path,
    relative: &str,
    diagnostics: &mut Vec<Diagnostic>,
    files: &mut Vec<String>,
) -> Result<(), BuildError> {
    let directory = if relative.is_empty() {
        root.to_path_buf()
    } else {
        root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR))
    };
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(&directory)
        .map_err(|source| BuildError::ReadDirectory {
            path: if relative.is_empty() {
                ".".to_string()
            } else {
                relative.to_string()
            },
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| BuildError::ReadDirectory {
            path: if relative.is_empty() {
                ".".to_string()
            } else {
                relative.to_string()
            },
            source,
        })?;
    entries.sort_by(|left, right| {
        left.file_name()
            .to_string_lossy()
            .cmp(&right.file_name().to_string_lossy())
    });

    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            diagnostics.push(Diagnostic::warning(
                "GB008",
                relative,
                None,
                "文件名不是 UTF-8，已跳过",
            ));
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let child_relative = if relative.is_empty() {
            name.clone()
        } else {
            format!("{relative}/{name}")
        };
        let file_type = entry
            .file_type()
            .map_err(|source| BuildError::ReadDirectory {
                path: child_relative.clone(),
                source,
            })?;
        if file_type.is_symlink() {
            diagnostics.push(Diagnostic::warning(
                "GB001",
                &child_relative,
                None,
                "符号链接或目录联接已跳过",
            ));
            continue;
        }
        if file_type.is_dir() {
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            // A directory junction that reports as a directory must still
            // resolve inside the book before it is walked.
            if !real_inside(root_real, &entry.path()) {
                diagnostics.push(Diagnostic::error(
                    "GB001",
                    &child_relative,
                    None,
                    "目录解析到书稿之外，已跳过",
                ));
                continue;
            }
            walk_markdown_dir(root, root_real, &child_relative, diagnostics, files)?;
        } else if file_type.is_file() && has_markdown_extension(&name) {
            // Filenames that would break Markdown links, TOC JSON or path
            // validation are skipped (with a diagnostic) instead of aborting
            // the whole site in content_path later.
            if !is_safe_page_key(&content_path_for_source(&child_relative)) {
                diagnostics.push(Diagnostic::warning(
                    "GB001",
                    &child_relative,
                    None,
                    "页面路径包含不允许的字符或保留名，已跳过",
                ));
                continue;
            }
            files.push(child_relative);
        }
    }
    Ok(())
}

fn has_markdown_extension(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("md"))
}

/// Canonical book root used for real-path containment checks.
fn canonical_root(root: &Path) -> Result<PathBuf, BuildError> {
    fs::canonicalize(root).map_err(|source| BuildError::ReadDirectory {
        path: root.display().to_string(),
        source,
    })
}

/// `true` when `candidate` really lives under the canonical `root_real`.
fn real_inside(root_real: &Path, candidate: &Path) -> bool {
    fs::canonicalize(candidate).is_ok_and(|real| real.starts_with(root_real))
}

// ---------------------------------------------------------------------------
// Case-insensitive lookup
// ---------------------------------------------------------------------------

/// File and page indexes that resolve link targets to their on-disk case.
#[derive(Default)]
struct CaseIndex {
    by_lower: BTreeMap<String, Vec<String>>,
}

enum CaseLookup {
    Exact(String),
    Normalized(String),
    Ambiguous(Vec<String>),
    Missing,
}

impl CaseIndex {
    fn insert(&mut self, path: &str) {
        self.by_lower
            .entry(path.to_lowercase())
            .or_default()
            .push(path.to_string());
    }

    fn finalize(&mut self) {
        for candidates in self.by_lower.values_mut() {
            candidates.sort();
        }
    }

    fn lookup(&self, target: &str) -> CaseLookup {
        let Some(candidates) = self.by_lower.get(&target.to_lowercase()) else {
            return CaseLookup::Missing;
        };
        if let Some(exact) = candidates
            .iter()
            .find(|candidate| candidate.as_str() == target)
        {
            return CaseLookup::Exact(exact.clone());
        }
        if candidates.len() == 1 {
            candidates
                .first()
                .cloned()
                .map_or(CaseLookup::Missing, CaseLookup::Normalized)
        } else {
            CaseLookup::Ambiguous(candidates.clone())
        }
    }
}

/// Every file that link targets may reference, keyed by lowercase relative
/// path. `.git` and build output directories are skipped; `public/` and
/// `.gitbook/` are kept because root-relative and asset links target them.
fn build_file_index(root: &Path) -> Result<CaseIndex, BuildError> {
    let root_real = canonical_root(root)?;
    let mut index = CaseIndex::default();
    index_files(root, &root_real, "", &mut index)?;
    index.finalize();
    Ok(index)
}

fn index_files(
    root: &Path,
    root_real: &Path,
    relative: &str,
    index: &mut CaseIndex,
) -> Result<(), BuildError> {
    let directory = if relative.is_empty() {
        root.to_path_buf()
    } else {
        root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR))
    };
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(&directory)
        .map_err(|source| BuildError::ReadDirectory {
            path: if relative.is_empty() {
                ".".to_string()
            } else {
                relative.to_string()
            },
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| BuildError::ReadDirectory {
            path: if relative.is_empty() {
                ".".to_string()
            } else {
                relative.to_string()
            },
            source,
        })?;
    entries.sort_by(|left, right| {
        left.file_name()
            .to_string_lossy()
            .cmp(&right.file_name().to_string_lossy())
    });

    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let child_relative = if relative.is_empty() {
            name.clone()
        } else {
            format!("{relative}/{name}")
        };
        let file_type = entry
            .file_type()
            .map_err(|source| BuildError::ReadDirectory {
                path: child_relative.clone(),
                source,
            })?;
        if file_type.is_symlink() {
            // Tree copies never follow links, but a single-file link may
            // resolve through one after the real-path check in AssetCopier.
            index.insert(&child_relative);
            continue;
        }
        if file_type.is_dir() {
            if matches!(
                name.as_str(),
                ".git" | "node_modules" | "themes" | "target" | "dist" | "build"
            ) {
                continue;
            }
            if name.starts_with('.') && name != ".gitbook" {
                continue;
            }
            if !real_inside(root_real, &entry.path()) {
                continue;
            }
            index_files(root, root_real, &child_relative, index)?;
        } else if file_type.is_file() {
            index.insert(&child_relative);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Link rewriting
// ---------------------------------------------------------------------------

/// Decides one link target: rewrites `.md` pages to `@/…`, copies assets into
/// `static/`, and reports problems with the stable GB codes.
struct PageLinkRewriter<'a, 'b> {
    file_index: &'a CaseIndex,
    page_index: &'a CaseIndex,
    assets: &'a mut AssetCopier<'b>,
    source_rel: String,
    dir: String,
    depth: usize,
    line_offset: usize,
    /// Language directory stripped from `@/` targets (`None` without LANGS).
    lang_dir: Option<String>,
    /// Multi-book slug prefixed to `@/` targets and static URLs.
    book: Option<String>,
    /// Book slug plus `/` for static URLs, or an empty string.
    asset_prefix: String,
    /// 当前语言键（与 `assign_dotted_slugs` 的命名空间一致）。
    lang_key: String,
    /// 含点文件名生成的显式 slug，键为 `(命名空间, 逻辑 key)`。
    slug_lookup: &'a BTreeMap<(String, String), String>,
    diagnostics: Vec<Diagnostic>,
    error: Option<BuildError>,
}

impl<'a, 'b> PageLinkRewriter<'a, 'b> {
    /// `true` when the path exists on disk with exactly this spelling.
    fn file_exists(&self, path: &str) -> bool {
        matches!(self.file_index.lookup(path), CaseLookup::Exact(_))
    }

    #[expect(clippy::too_many_arguments)]
    fn new(
        file_index: &'a CaseIndex,
        page_index: &'a CaseIndex,
        assets: &'a mut AssetCopier<'b>,
        source_rel: &str,
        depth: usize,
        line_offset: usize,
        lang_dir: Option<&str>,
        book: Option<&str>,
        asset_prefix: &str,
        lang_key: String,
        slug_lookup: &'a BTreeMap<(String, String), String>,
    ) -> Self {
        Self {
            file_index,
            page_index,
            assets,
            source_rel: source_rel.to_string(),
            dir: parent_dir(source_rel),
            depth,
            line_offset,
            lang_dir: lang_dir.map(str::to_string),
            book: book.map(str::to_string),
            asset_prefix: asset_prefix.to_string(),
            lang_key,
            slug_lookup,
            diagnostics: Vec::new(),
            error: None,
        }
    }

    /// 解析原始 HTML `@/…` 目标时，查出含点文件名对应的显式 slug（若有）。
    fn lookup_page_slug(&self, logical_key: &str) -> Option<String> {
        // Must match the namespace used to build `slug_lookup` in
        // `materialize`.
        let namespace = slug_namespace(&self.lang_key, logical_key);
        self.slug_lookup
            .get(&(namespace, logical_key.to_string()))
            .cloned()
    }

    /// 把 `@/…md`（含可能的 `book/`、语言目录前缀与 `#fragment`）转成原始 HTML 可用的
    /// 相对 URL，并把含点文件名替换为 `assign_dotted_slugs` 分配的 slug。
    fn html_page_target(&self, key: &str) -> String {
        let trimmed = key.trim();
        let Some(rest) = trimmed.strip_prefix("@/") else {
            return trimmed.to_string();
        };
        if rest.contains('?') {
            return trimmed.to_string();
        }
        let (target, fragment) = match rest.find('#') {
            Some(index) => rest.split_at_checked(index).unwrap_or((rest, "")),
            None => (rest, ""),
        };
        let mut logical = target;
        if let Some(book) = self.book.as_deref() {
            let prefix = format!("{book}/");
            if let Some(stripped) = logical.strip_prefix(&prefix) {
                logical = stripped;
            }
        }
        if let Some(dir) = self.lang_dir.as_deref() {
            let prefix = format!("{dir}/");
            if let Some(stripped) = logical.strip_prefix(&prefix) {
                logical = stripped;
            }
        }
        let slug = self.lookup_page_slug(logical);
        relative_page_url_with_slug(
            &self.source_rel,
            self.lang_dir.as_deref(),
            self.book.as_deref(),
            &format!("@/{logical}{fragment}"),
            slug.as_deref(),
        )
    }

    fn finish(self) -> (Vec<Diagnostic>, Option<BuildError>) {
        (self.diagnostics, self.error)
    }

    fn rewrite_target(
        &mut self,
        raw_target: &str,
        is_image: bool,
        line: usize,
    ) -> Result<Rewrite, BuildError> {
        let line = line.saturating_add(self.line_offset);
        let target = raw_target.trim();
        if target.is_empty() {
            return Ok(Rewrite::Keep);
        }
        if target.starts_with('#') || target.starts_with("@/") {
            return Ok(Rewrite::Keep);
        }

        let (path_part, fragment) = match target.find('#') {
            Some(index) => target.split_at_checked(index).unwrap_or((target, "")),
            None => (target, ""),
        };
        if path_part.is_empty() {
            return Ok(Rewrite::Keep);
        }

        let clean = decode_uri(path_part);

        // Shared allowlist (resolve::is_safe_url_target): browsers strip
        // whitespace/control characters before parsing a scheme, so a hidden
        // `java\tscript:` must be checked on the stripped probe. Only images
        // may keep `data:image/` (and get a warning so it shows in the report).
        let data_image = is_image && clean.to_ascii_lowercase().starts_with("data:image/");
        if data_image {
            self.warn("GB002", line, "图片内联 data:image URI 已保留".to_string());
        } else if !is_safe_url_target(&clean) {
            // The reference implementation keeps the link text and
            // replaces the target with "#"; the book still converts.
            self.warn(
                "GB002",
                line,
                format!("危险链接 scheme 已替换为 #: {clean}"),
            );
            return Ok(if is_image {
                Rewrite::Degrade
            } else {
                Rewrite::Replace("#".to_string())
            });
        }

        if is_external(&clean) {
            return Ok(Rewrite::Keep);
        }

        // A backslash in a local target is either a Markdown escape or a
        // Windows-style separator; neither is a valid POSIX book path.
        if clean.contains('\\') {
            self.error(
                "GB001",
                line,
                format!("链接目标含反斜杠，已保留原样: {clean}"),
            );
            return Ok(unresolved(is_image));
        }

        if let Some((before, _)) = clean.split_once('?')
            && before.to_ascii_lowercase().ends_with(".md")
        {
            self.warn(
                "GB006",
                line,
                format!("带查询串的页面链接未改写，已保留原样: {clean}"),
            );
            return Ok(unresolved(is_image));
        }

        let Some(resolved) = self.resolve_link_path(&clean, is_image) else {
            self.error("GB001", line, format!("链接路径越界，已保留原样: {clean}"));
            return Ok(unresolved(is_image));
        };

        if resolved.to_ascii_lowercase().ends_with(".md") {
            return Ok(self.rewrite_page_link(&resolved, fragment, line));
        }

        match self.file_index.lookup(&resolved) {
            CaseLookup::Exact(actual) => return self.copy_asset(&actual, fragment, is_image),
            CaseLookup::Normalized(actual) => {
                self.warn(
                    "GB007",
                    line,
                    format!("链接大小写已按磁盘文件名归一化: {resolved} → {actual}"),
                );
                return self.copy_asset(&actual, fragment, is_image);
            }
            CaseLookup::Ambiguous(candidates) => {
                self.error(
                    "GB007",
                    line,
                    format!(
                        "大小写冲突，无法确定目标: {resolved}（候选：{}）",
                        candidates.join(", ")
                    ),
                );
                return Ok(unresolved(is_image));
            }
            CaseLookup::Missing => {}
        }

        if let Some(result) = self.public_fallback(&clean, fragment, is_image, line)? {
            return Ok(result);
        }

        self.warn(
            "GB006",
            line,
            format!("链接目标不存在，已保留原样: {resolved}"),
        );
        Ok(unresolved(is_image))
    }

    /// Resolve a local target, retrying an image path that points above the
    /// book root with its leading `../` segments stripped.
    fn resolve_link_path(&self, clean: &str, is_image: bool) -> Option<String> {
        let resolved = self.resolve_path(clean);
        // Books often write `../.gitbook/assets/x.png`, one level above the
        // book root. The reference implementation retries such an image with
        // the leading `../` segments removed and keeps it when the file
        // really exists inside the book, instead of dropping the picture.
        if is_image
            && !resolved
                .as_deref()
                .is_some_and(|path| self.file_exists(path))
        {
            let in_book = strip_leading_parents(clean);
            if in_book != clean
                && let Some(candidate) = self.resolve_path(&in_book)
                && self.file_exists(&candidate)
            {
                return Some(candidate);
            }
        }
        resolved
    }

    /// Root-relative links fall back to `public/`.
    fn public_fallback(
        &mut self,
        clean: &str,
        fragment: &str,
        is_image: bool,
        line: usize,
    ) -> Result<Option<Rewrite>, BuildError> {
        let Some(public_rel) = clean.strip_prefix('/') else {
            return Ok(None);
        };
        let candidate = format!("public/{public_rel}");
        match self.file_index.lookup(&candidate) {
            CaseLookup::Exact(actual) => {
                let actual_rel = actual.strip_prefix("public/").unwrap_or(public_rel);
                Ok(Some(
                    self.public_asset_rewrite(actual_rel, fragment, is_image)?,
                ))
            }
            CaseLookup::Normalized(actual) => {
                let actual_rel = actual.strip_prefix("public/").unwrap_or(public_rel);
                self.warn(
                    "GB007",
                    line,
                    format!("public/ 路径大小写已按磁盘文件名归一化: {candidate} → {actual}"),
                );
                Ok(Some(
                    self.public_asset_rewrite(actual_rel, fragment, is_image)?,
                ))
            }
            CaseLookup::Ambiguous(candidates) => {
                self.error(
                    "GB007",
                    line,
                    format!(
                        "public/ 大小写冲突，无法确定目标: {candidate}（候选：{}）",
                        candidates.join(", ")
                    ),
                );
                Ok(Some(unresolved(is_image)))
            }
            CaseLookup::Missing => Ok(None),
        }
    }

    fn public_asset_rewrite(
        &mut self,
        actual_rel: &str,
        fragment: &str,
        is_image: bool,
    ) -> Result<Rewrite, BuildError> {
        if self.assets.ensure_public_file(actual_rel)? {
            Ok(Rewrite::Replace(format!(
                "{}{}{}{}",
                relative_prefix(self.depth),
                self.asset_prefix,
                encode_path(actual_rel),
                fragment
            )))
        } else {
            Ok(unresolved(is_image))
        }
    }

    fn rewrite_page_link(&mut self, resolved: &str, fragment: &str, line: usize) -> Rewrite {
        match self.page_index.lookup(resolved) {
            CaseLookup::Exact(actual) => Rewrite::Replace(page_url(
                &actual,
                fragment,
                self.lang_dir.as_deref(),
                self.book.as_deref(),
            )),
            CaseLookup::Normalized(actual) => {
                self.warn(
                    "GB007",
                    line,
                    format!("页面链接大小写已按磁盘文件名归一化: {resolved} → {actual}"),
                );
                Rewrite::Replace(page_url(
                    &actual,
                    fragment,
                    self.lang_dir.as_deref(),
                    self.book.as_deref(),
                ))
            }
            CaseLookup::Ambiguous(candidates) => {
                self.error(
                    "GB007",
                    line,
                    format!(
                        "大小写冲突，无法确定页面: {resolved}（候选：{}）",
                        candidates.join(", ")
                    ),
                );
                Rewrite::Keep
            }
            CaseLookup::Missing => {
                // A file that exists in the book tree but is not an imported
                // page (LICENSE, SUMMARY.md, an excluded file) has no content
                // file under content/, so turning it into `@/...md` produced a
                // dead link that `link_checker = "error"` rejected. Degrade it
                // to plain text like any other unresolved Markdown link.
                self.warn(
                    "GB006",
                    line,
                    format!(
                        "unresolved markdown link: {resolved} (in {})",
                        self.source_rel
                    ),
                );
                Rewrite::Degrade
            }
        }
    }

    fn copy_asset(
        &mut self,
        actual: &str,
        fragment: &str,
        is_image: bool,
    ) -> Result<Rewrite, BuildError> {
        if let Some(relative) = asset_relative(actual, self.lang_dir.is_some()) {
            if self.assets.ensure_asset(actual, relative)? {
                return Ok(Rewrite::Replace(format!(
                    "{}{}assets/{}{}",
                    relative_prefix(self.depth),
                    self.asset_prefix,
                    encode_path(relative),
                    fragment
                )));
            }
            return Ok(unresolved(is_image));
        }
        if self.assets.ensure_book_file(actual)? {
            return Ok(Rewrite::Replace(format!(
                "{}{}{}{}",
                relative_prefix(self.depth),
                self.asset_prefix,
                encode_path(actual),
                fragment
            )));
        }
        Ok(unresolved(is_image))
    }

    fn resolve_path(&self, clean: &str) -> Option<String> {
        let combined = if let Some(stripped) = clean.strip_prefix('/') {
            stripped.to_string()
        } else if self.dir.is_empty() {
            clean.to_string()
        } else {
            format!("{}/{}", self.dir, clean)
        };
        normalize_posix(&combined)
    }

    fn warn(&mut self, code: &str, line: usize, message: String) {
        self.diagnostics.push(Diagnostic::warning(
            code,
            &self.source_rel,
            Some(line),
            message,
        ));
    }

    fn error(&mut self, code: &str, line: usize, message: String) {
        self.diagnostics.push(Diagnostic::error(
            code,
            &self.source_rel,
            Some(line),
            message,
        ));
    }
}

impl TargetRewriter for PageLinkRewriter<'_, '_> {
    fn rewrite(&mut self, raw_target: &str, is_image: bool, line: usize) -> Rewrite {
        if self.error.is_some() {
            return Rewrite::Keep;
        }
        match self.rewrite_target(raw_target, is_image, line) {
            Ok(result) => result,
            Err(error) => {
                self.error = Some(error);
                Rewrite::Keep
            }
        }
    }

    fn rewrite_html_href(&mut self, raw_target: &str, line: usize) -> Rewrite {
        if self.error.is_some() {
            return Rewrite::Keep;
        }
        let raw = raw_target.trim();
        if raw.starts_with("@/") {
            return Rewrite::Replace(self.html_page_target(raw));
        }
        match self.rewrite_target(raw_target, false, line) {
            Ok(Rewrite::Replace(value)) if value.starts_with("@/") => {
                Rewrite::Replace(self.html_page_target(&value))
            }
            Ok(result) => result,
            Err(error) => {
                self.error = Some(error);
                Rewrite::Keep
            }
        }
    }
}

/// Turn a Zola page key (`@/guide/page.md#frag`) into a relative URL for a raw
/// HTML `href`. Zola leaves `@/…` untouched inside raw HTML, so the converter
/// has to produce a URL the browser can follow. Both pages belong to the same
/// book, and the site's URL depth mirrors the content path.
#[cfg(test)]
fn relative_page_url(
    source_rel: &str,
    lang_dir: Option<&str>,
    book: Option<&str>,
    key: &str,
) -> String {
    relative_page_url_with_slug(source_rel, lang_dir, book, key, None)
}

/// Namespace used by `assign_dotted_slugs` and `slug_lookup`: the task's
/// language key plus the directory of its physical key. Both the table build
/// and the raw-HTML lookup (which has a logical key) must use the same rule.
fn slug_namespace(lang_key: &str, key: &str) -> String {
    format!("{}/{}", lang_key, parent_dir(key))
}

fn relative_page_url_with_slug(
    source_rel: &str,
    lang_dir: Option<&str>,
    book: Option<&str>,
    key: &str,
    slug: Option<&str>,
) -> String {
    fn strip_lang<'a>(source: &'a str, lang_dir: Option<&str>) -> &'a str {
        lang_dir
            .and_then(|dir| source.strip_prefix(dir))
            .and_then(|rest| rest.strip_prefix('/'))
            .unwrap_or(source)
    }
    fn url_dir(source: &str, lang_dir: Option<&str>) -> Vec<String> {
        let inner = strip_lang(source, lang_dir);
        let content = content_path_for_source(inner);
        let stem = content.strip_suffix(".md").unwrap_or(&content);
        let dir = stem.strip_suffix("/_index").unwrap_or(stem);
        let dir = if dir == "_index" { "" } else { dir };
        dir.split('/')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect()
    }
    let (target, fragment) = match key.find('#') {
        Some(index) => key.split_at_checked(index).unwrap_or((key, "")),
        None => (key, ""),
    };
    let target = target.strip_prefix("@/").unwrap_or(target);
    let prefix = book.map_or_default(|book| format!("{book}/"));
    let target = target.strip_prefix(&prefix).unwrap_or(target);
    // The target key is relative to the book root; the current page's source
    // path also drops the language directory, so both are in the same space.
    let current = url_dir(source_rel, lang_dir);
    let mut target_dir: Vec<String> = {
        let stem = target.strip_suffix(".md").unwrap_or(target);
        let dir = stem.strip_suffix("/_index").unwrap_or(stem);
        let dir = if dir == "_index" { "" } else { dir };
        dir.split('/')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect()
    };
    if let Some(slug) = slug
        && !target.ends_with("/_index.md")
        && target != "_index.md"
        && let Some(last) = target_dir.last_mut()
    {
        *last = slug.to_string();
    }
    let common = current
        .iter()
        .zip(target_dir.iter())
        .take_while(|(left, right)| left == right)
        .count();
    let mut parts: Vec<String> = vec!["..".to_string(); current.len().saturating_sub(common)];
    parts.extend(target_dir.into_iter().skip(common));
    let encoded = parts
        .iter()
        .map(|part| encode_path(part))
        .collect::<Vec<_>>()
        .join("/");
    let path = if encoded.is_empty() {
        "./".to_string()
    } else {
        format!("{encoded}/")
    };
    format!("{path}{fragment}")
}

/// An unresolvable target: images disappear, links keep their text.
fn unresolved(is_image: bool) -> Rewrite {
    if is_image {
        Rewrite::Degrade
    } else {
        Rewrite::Keep
    }
}

fn page_url(
    source_rel: &str,
    fragment: &str,
    lang_dir: Option<&str>,
    book: Option<&str>,
) -> String {
    let inner = lang_dir
        .and_then(|dir| source_rel.strip_prefix(dir))
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(source_rel);
    let prefix = book.map_or_default(|book| format!("{book}/"));
    format!("@/{prefix}{}{}", content_path_for_source(inner), fragment)
}

/// Relative path inside a `.gitbook/assets` directory.
///
/// The book-root tree is always recognized. In multilingual mode a language
/// directory's own tree (`zh/.gitbook/assets/pic.png` → `pic.png`) is also
/// shared under `static/assets/`; single-language builds keep the previous
/// behavior for nested `.gitbook/assets` directories.
fn asset_relative(actual: &str, nested: bool) -> Option<&str> {
    const ROOT_MARKER: &str = ".gitbook/assets/";
    let lower = actual.to_ascii_lowercase();
    if lower.starts_with(ROOT_MARKER) {
        return actual.get(ROOT_MARKER.len()..);
    }
    if !nested {
        return None;
    }
    let marker = "/.gitbook/assets/";
    lower.find(marker).and_then(|index| {
        let start = index.checked_add(marker.len())?;
        actual.get(start..)
    })
}

/// Normalize a POSIX path; leading `..` segments escape the book and yield
/// `None`.
/// Remove the leading `../` segments of a path.
///
/// The reference implementation retries an image whose path points above the
/// book root with the parent segments stripped, which is how books that write
/// `../.gitbook/assets/x.png` still get their picture.
fn strip_leading_parents(value: &str) -> String {
    let mut rest = value;
    while let Some(next) = rest.strip_prefix("../") {
        rest = next;
    }
    rest.to_string()
}

fn normalize_posix(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            value => parts.push(value),
        }
    }
    Some(parts.join("/"))
}

/// `decodeURI` semantics: percent escapes for reserved characters stay
/// literal, malformed sequences leave the target untouched.
fn decode_uri(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while let Some(&current) = bytes.get(index) {
        if current == b'%'
            && let Some(high_byte) = bytes.get(index.saturating_add(1))
            && let Some(low_byte) = bytes.get(index.saturating_add(2))
            && let (Some(high), Some(low)) = (hex_value(*high_byte), hex_value(*low_byte))
        {
            let byte = high.saturating_mul(16).saturating_add(low);
            if matches!(
                byte,
                b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#'
            ) && let Some(triplet) = bytes.get(index..index.saturating_add(3))
            {
                out.extend_from_slice(triplet);
            } else {
                out.push(byte);
            }
            index = index.saturating_add(3);
            continue;
        }
        out.push(current);
        index = index.saturating_add(1);
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => byte.checked_sub(b'0'),
        b'a'..=b'f' => byte
            .checked_sub(b'a')
            .and_then(|value| value.checked_add(10)),
        b'A'..=b'F' => byte
            .checked_sub(b'A')
            .and_then(|value| value.checked_add(10)),
        _ => None,
    }
}

fn is_external(target: &str) -> bool {
    target.starts_with("//") || scheme_of(target).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_string_escapes_control_characters_and_quotes() {
        assert_eq!(toml_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(toml_string("line\nbreak"), "\"line\\nbreak\"");
        assert_eq!(toml_string("标题"), "\"标题\"");
        assert_eq!(toml_string("\u{1}"), "\"\\u0001\"");
    }

    #[test]
    fn site_assets_copy_every_regular_file() {
        let assets = tempfile::tempdir().expect("assets");
        let out = tempfile::tempdir().expect("out");
        fs::write(assets.path().join("brand.svg"), "<svg/>").expect("write");
        fs::create_dir_all(assets.path().join("css")).expect("dir");
        fs::write(assets.path().join("css/site.css"), "body{}").expect("write");
        copy_site_assets(assets.path(), out.path()).expect("copy");
        assert_eq!(
            fs::read_to_string(out.path().join("brand.svg")).expect("read"),
            "<svg/>"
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

    #[test]
    fn materialize_writes_preset_values_into_the_site_config() {
        let book = tempfile::tempdir().expect("book");
        let summary = "# Summary\n\n* [书](README.md)\n";
        fs::write(book.path().join("README.md"), "# 书\n\n正文。\n").expect("readme");
        fs::write(book.path().join("SUMMARY.md"), summary).expect("summary");
        let output = tempfile::tempdir().expect("output");
        let parsed = crate::parse_summary(summary, book.path());
        let preset = crate::preset::from_json(
            r#"{"title":"预设标题","description":"预设描述","default_language":"zh-CN","site_title":"社区","nav":[{"text":"首页","link":"@/_index.md"}]}"#,
            "preset.json",
        )
        .expect("preset");
        let options = BuildOptions {
            source_root: book.path(),
            output_dir: output.path(),
            base_url: "https://example.com",
            title: "预设标题",
            site_title: preset.site_title().to_string(),
            preset: Some(&preset),
            book: None,
            language: None,
            theme_name: "zola-vitepress-theme",
            multilingual: None,
            site_assets: None,
            asset_mode: AssetMode::Referenced,
            html_mode: HtmlMode::Strict,
            force: true,
            include_license_files: false,
            git_dates: false,
            font_subsets: None,
        };

        materialize(&parsed, &options).expect("materialize");

        let config = fs::read_to_string(output.path().join("zola.toml")).expect("config");
        assert!(config.contains("default_language = \"zh-CN\"\n"));
        assert!(config.contains("description = \"预设描述\"\n"));
        assert!(config.contains("generate_feeds = true\n"));
        assert!(config.contains("site_title = \"社区\"\n"));
        assert!(config.contains("[[extra.nav]]\n"));
        assert!(config.contains("[link_checker]\ninternal_level = \"error\"\n"));
    }

    #[test]
    fn parent_dir_handles_root_and_nested_paths() {
        assert_eq!(parent_dir("_index.md"), "");
        assert_eq!(parent_dir("a.md"), "");
        assert_eq!(parent_dir("guide/a.md"), "guide");
        assert_eq!(parent_dir("a/b/c.md"), "a/b");
        assert_eq!(parent_dir("guide/_index.md"), "guide");
    }

    #[test]
    fn content_path_rejects_unsafe_keys() {
        let root = Path::new("site/content");
        assert!(content_path(root, "guide/a.md").is_ok());
        assert!(content_path(root, "../a.md").is_err());
        assert!(content_path(root, "guide//a.md").is_err());
        assert!(content_path(root, "guide\\a.md").is_err());
        assert!(content_path(root, "C:/a.md").is_err());
    }

    #[test]
    fn strip_front_matter_removes_toml_and_yaml_blocks() {
        assert_eq!(
            strip_front_matter("+++\ntitle = \"A\"\n+++\n\n# A\n").text,
            "\n# A\n"
        );
        assert_eq!(
            strip_front_matter("---\ntitle: A\n---\n# A\n").text,
            "# A\n"
        );
        assert_eq!(strip_front_matter("# A\n").text, "# A\n");
        assert_eq!(
            strip_front_matter("+++\ntitle = \"A\"\n").text,
            "+++\ntitle = \"A\"\n"
        );
    }

    #[test]
    fn strip_front_matter_handles_crlf_and_bom() {
        assert_eq!(
            strip_front_matter("\u{feff}+++\r\ntitle = \"A\"\r\n+++\r\nbody").text,
            "body"
        );
    }

    #[test]
    fn strip_front_matter_counts_removed_lines() {
        assert_eq!(
            strip_front_matter("+++\ntitle = \"A\"\n+++\nbody").line_offset,
            3
        );
        assert_eq!(strip_front_matter("# A\n").line_offset, 0);
    }

    #[test]
    fn strip_front_matter_keeps_leading_horizontal_rules() {
        let source = "---\n# Title\n\nParagraph.\n---\nAfter\n";
        assert_eq!(strip_front_matter(source).text, source);
        // Closing delimiter with trailing spaces still closes YAML front matter.
        assert_eq!(
            strip_front_matter("---\ntitle: A\n---  \n# A\n").text,
            "# A\n"
        );
    }

    #[test]
    fn relative_page_url_applies_explicit_slug() {
        assert_eq!(
            relative_page_url_with_slug(
                "mu-lu.md",
                None,
                None,
                "@/shu-mei-pai/config.txt.md",
                Some("config-txt")
            ),
            "../shu-mei-pai/config-txt/"
        );
        assert_eq!(
            relative_page_url_with_slug(
                "mu-lu.md",
                None,
                Some("book"),
                "@/book/foo.org.md",
                Some("foo-org")
            ),
            "../foo-org/"
        );
    }

    #[test]
    fn slug_namespace_matches_logical_and_physical_keys() {
        // Default language (empty lang_key) with a nested dotted page: the old
        // lookup dropped the parent directory and missed `config-txt`.
        assert_eq!(
            slug_namespace("", "shu-mei-pai/config.txt.md"),
            "/shu-mei-pai"
        );
        assert_eq!(slug_namespace("", "config.txt.md"), "/");
        assert_eq!(
            slug_namespace("zh-CN", "shu-mei-pai/config.txt.zh-CN.md"),
            "zh-CN/shu-mei-pai"
        );
    }

    #[test]
    fn normalize_posix_collapses_and_rejects_escapes() {
        assert_eq!(normalize_posix("a//b/./c"), Some("a/b/c".to_string()));
        assert_eq!(normalize_posix("a/../b"), Some("b".to_string()));
        assert_eq!(normalize_posix("../a"), None);
        assert_eq!(normalize_posix("a/../../b"), None);
    }

    #[test]
    fn decode_uri_keeps_reserved_escapes() {
        assert_eq!(decode_uri("a%20b.png"), "a b.png");
        assert_eq!(decode_uri("a%23b.png"), "a%23b.png");
        assert_eq!(decode_uri("%2E%2E/a.md"), "../a.md");
        assert_eq!(decode_uri("%FF"), "%FF");
    }

    #[test]
    fn license_and_summary_files_are_recognized() {
        assert!(is_license_file("LICENSE.md"));
        assert!(is_license_file("docs/COPYING.zh.md"));
        assert!(!is_license_file("docs/licensed.md"));
        assert!(is_summary_file("SUMMARY.md"));
        assert!(is_summary_file("zh/summary.md"));
    }

    #[test]
    fn case_index_prefers_exact_and_reports_ambiguity() {
        let mut index = CaseIndex::default();
        index.insert("Guide/Page.md");
        index.insert("Other.md");
        index.finalize();

        assert!(matches!(
            index.lookup("Guide/Page.md"),
            CaseLookup::Exact(_)
        ));
        assert!(matches!(
            index.lookup("guide/page.md"),
            CaseLookup::Normalized(_)
        ));
        assert!(matches!(index.lookup("missing.md"), CaseLookup::Missing));

        let mut ambiguous = CaseIndex::default();
        ambiguous.insert("A.md");
        ambiguous.insert("a.md");
        ambiguous.finalize();
        assert!(matches!(ambiguous.lookup("a.md"), CaseLookup::Exact(_)));
        assert!(matches!(ambiguous.lookup("q.md"), CaseLookup::Missing));
    }

    #[test]
    fn page_depth_counts_language_and_book_prefixes() {
        assert_eq!(page_depth("_index.md", false, false), 0);
        assert_eq!(page_depth("guide/a.md", false, false), 2);
        assert_eq!(page_depth("guide/a.md", false, true), 3);
        assert_eq!(page_depth("guide/a.md", true, false), 3);
        assert_eq!(page_depth("guide/a.md", true, true), 4);
        assert_eq!(page_depth("guide/_index.md", true, true), 3);
    }

    #[test]
    fn asset_relative_handles_root_and_language_trees() {
        assert_eq!(
            asset_relative(".gitbook/assets/pic.png", false),
            Some("pic.png")
        );
        assert_eq!(asset_relative("guide/pic.png", false), None);
        assert_eq!(
            asset_relative("zh/.gitbook/assets/pic.png", true),
            Some("pic.png")
        );
        assert_eq!(
            asset_relative("zh/.gitbook/assets/deep/pic.png", true),
            Some("deep/pic.png")
        );
        assert_eq!(asset_relative("zh/.gitbook/assets/pic.png", false), None);
    }

    #[test]
    fn with_lang_suffix_keeps_the_md_extension_last() {
        assert_eq!(with_lang_suffix("guide/a.md", "en"), "guide/a.en.md");
        assert_eq!(
            with_lang_suffix("guide/_index.md", "zh-Hans"),
            "guide/_index.zh-Hans.md"
        );
    }

    #[test]
    fn raw_html_page_links_become_relative_urls() {
        assert_eq!(
            relative_page_url("mu-lu.md", None, None, "@/shu-mei-pai/ru-men.md"),
            "../shu-mei-pai/ru-men/"
        );
        assert_eq!(
            relative_page_url("mu-lu.md", None, None, "@/shu-mei-pai/ru-men.md#intro"),
            "../shu-mei-pai/ru-men/#intro"
        );
        assert_eq!(
            relative_page_url(
                "guide/configuration.md",
                None,
                Some("book"),
                "@/book/guide/getting-started.md"
            ),
            "../getting-started/"
        );
        assert_eq!(
            relative_page_url("guide/configuration.md", None, None, "@/guide/_index.md"),
            "../"
        );
        assert_eq!(
            relative_page_url("_index.md", None, None, "@/guide/page.md"),
            "guide/page/"
        );
        assert_eq!(
            relative_page_url("guide/page.md", Some("zh"), None, "@/guide/page.md"),
            "./"
        );
    }

    fn git_commit_all(dir: &Path, message: &str) {
        for args in [
            vec![
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@example.com",
                "add",
                ".",
            ],
            vec![
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-q",
                "-m",
                message,
            ],
        ] {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(&args)
                .env("GIT_AUTHOR_DATE", "2026-05-06T07:08:09+08:00")
                .env("GIT_COMMITTER_DATE", "2026-05-06T07:08:09+08:00")
                .output()
                .expect("git");
            assert!(out.status.success(), "git {args:?}");
        }
    }

    #[test]
    fn single_book_git_dates_follow_no_git_and_section_rules() {
        let book = tempfile::tempdir().expect("book");
        let summary = "# Book\n\n* [首页](README.md)\n* [章节](ch/_index.md)\n* [A](ch/a.md)\n";
        fs::write(book.path().join("SUMMARY.md"), summary).expect("summary");
        fs::write(book.path().join("README.md"), "# Book\n").expect("readme");
        fs::create_dir_all(book.path().join("ch")).expect("mkdir ch");
        fs::write(book.path().join("ch/_index.md"), "# 章节\n").expect("ch index");
        fs::write(book.path().join("ch/a.md"), "# A\n").expect("ch a");
        std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(book.path())
            .output()
            .expect("git init");
        git_commit_all(book.path(), "init");

        let build_once = |git_dates: bool| -> tempfile::TempDir {
            let out = tempfile::tempdir().expect("out");
            let parsed = crate::parse_summary(summary, book.path());
            let options = BuildOptions {
                source_root: book.path(),
                output_dir: out.path(),
                base_url: "https://example.com",
                title: "Book",
                site_title: "Book".to_string(),
                preset: None,
                book: None,
                language: Some("zh-CN"),
                theme_name: "zola-vitepress-theme",
                multilingual: None,
                site_assets: None,
                asset_mode: AssetMode::Referenced,
                html_mode: HtmlMode::Strict,
                force: true,
                include_license_files: false,
                git_dates,
                font_subsets: None,
            };
            materialize(&parsed, &options).expect("materialize");
            out
        };

        let with_dates = build_once(true);
        let page_fm = fs::read_to_string(with_dates.path().join("content/ch/a.md")).expect("page");
        let page_inner = page_fm.split("+++\n").nth(1).expect("front matter");
        let page_table: toml::Value = toml::from_str(page_inner).expect("page toml");
        assert!(
            page_table
                .get("date")
                .and_then(toml::Value::as_datetime)
                .is_some()
        );
        assert_eq!(
            page_table
                .get("extra")
                .and_then(|e| e.get("updated"))
                .and_then(toml::Value::as_str),
            Some("2026-05-06T07:08:09+08:00")
        );

        let sec_fm =
            fs::read_to_string(with_dates.path().join("content/ch/_index.md")).expect("section");
        let sec_inner = sec_fm.split("+++\n").nth(1).expect("section front matter");
        let sec_table: toml::Value = toml::from_str(sec_inner).expect("section toml");
        assert!(
            sec_table.get("date").is_none() && sec_table.get("updated").is_none(),
            "sections must not get top-level date/updated (Zola rejects them)"
        );
        assert_eq!(
            sec_table
                .get("extra")
                .and_then(|e| e.get("updated"))
                .and_then(toml::Value::as_str),
            Some("2026-05-06T07:08:09+08:00")
        );

        let without_dates = build_once(false);
        let page_no =
            fs::read_to_string(without_dates.path().join("content/ch/a.md")).expect("page no");
        assert!(!page_no.contains("\ndate =") && !page_no.contains("\nupdated ="));
    }

    #[test]
    fn assign_dotted_slugs_cleans_dots_and_resolves_collisions() {
        let entries = vec![
            (String::new(), "a/foo.org.md".to_string()),
            (String::new(), "a/foo-org.md".to_string()),
            (String::new(), "13.2.md".to_string()),
            (String::new(), "a/bar.html.md".to_string()),
            (String::new(), "a/bar-html.md".to_string()),
            (String::new(), "a/_index.md".to_string()),
            ("en/a".to_string(), "a/plain.md".to_string()),
        ];
        let out = assign_dotted_slugs(&entries);
        assert_eq!(
            out,
            vec![
                Some("foo-org-2".to_string()),
                None,
                Some("13-2".to_string()),
                Some("bar-html-2".to_string()),
                None,
                None,
                None,
            ]
        );

        // Different namespaces (e.g. languages) do not share slug claims.
        let ns = vec![
            ("en".to_string(), "foo.org.md".to_string()),
            ("zh".to_string(), "foo.org.md".to_string()),
        ];
        assert_eq!(
            assign_dotted_slugs(&ns),
            vec![Some("foo-org".to_string()), Some("foo-org".to_string())]
        );
    }

    #[test]
    fn dotted_slug_written_as_top_level_and_section_untouched() {
        let page = page_front_matter(
            "T",
            "foo.org.md",
            "foo.org.md",
            1,
            None,
            None,
            None,
            None,
            Some("foo-org"),
        );
        let table: toml::Value =
            toml::from_str(page.split("+++\n").nth(1).expect("fm")).expect("toml");
        assert_eq!(
            table.get("slug").and_then(toml::Value::as_str),
            Some("foo-org")
        );
        assert!(table.get("extra").and_then(|e| e.get("slug")).is_none());
    }
}
