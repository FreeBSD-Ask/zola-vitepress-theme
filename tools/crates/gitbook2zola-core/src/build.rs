//! Materialize a stock-Zola site from a resolved SUMMARY.
//!
//! P2b1 writes the smallest site that `zola build` accepts: content pages,
//! section indexes, `toc.json`, `zola.toml` and `build.sh`. Link rewriting,
//! asset copying, anchors, HTML sanitizing, `LANGS` and multi-book prefixes are
//! deliberately left to P2b2; the Markdown body is copied as-is.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;
use zola_toc::{TocDocument, TocGroup, TocItem};

use crate::{PageEntry, ParsedSummary};

/// Files and directories owned by `build`; `--force` removes only these.
const GENERATED_ENTRIES: &[&str] = &["content", "toc.json", "zola.toml", "build.sh"];

/// Options for [`materialize`]. Paths must already be absolute and checked
/// against the book directory by the caller.
#[derive(Debug, Clone, Copy)]
pub struct BuildOptions<'a> {
    pub source_root: &'a Path,
    pub output_dir: &'a Path,
    pub base_url: &'a str,
    pub title: &'a str,
    pub book: Option<&'a str>,
    pub force: bool,
}

/// What [`materialize`] wrote, for the CLI summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildReport {
    pub pages: usize,
    pub section_indexes: usize,
    pub generated_sections: usize,
    pub groups: usize,
    pub output: PathBuf,
}

/// Errors that stop materialization.
#[derive(Debug, Error)]
pub enum BuildError {
    #[error("输出目录非空，必须显式 --force: {0}")]
    OutputNotEmpty(String),
    #[error("输出路径已存在但不是目录（或为链接）: {0}")]
    OutputNotDirectory(String),
    #[error("无法读取书稿文件 {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("无法写入 {path}: {source}")]
    Write {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("内容路径不安全: {0}")]
    UnsafePath(String),
    #[error("生成的 TOC 未通过 v1 校验: {0}")]
    InvalidToc(String),
}

/// Write a minimal Zola site for `parsed` into `options.output_dir`.
pub fn materialize(
    parsed: &ParsedSummary,
    options: &BuildOptions<'_>,
) -> Result<BuildReport, BuildError> {
    prepare_output(options.output_dir, options.force)?;

    let content_dir = options.output_dir.join("content");
    fs::create_dir_all(&content_dir).map_err(|source| BuildError::Write {
        path: content_dir.display().to_string(),
        source,
    })?;

    let ordered = ordered_entries(parsed);
    let dir_meta = directory_metadata(&parsed.groups);
    let index_keys: BTreeSet<&str> = parsed
        .indexes
        .iter()
        .map(|entry| entry.key.as_str())
        .collect();

    let mut pages = 0usize;
    let mut section_indexes = 0usize;
    for (position, entry) in ordered.iter().enumerate() {
        let weight = position + 1;
        let prev = position.checked_sub(1).map(|index| ordered[index]);
        let next = ordered.get(position + 1).copied();
        let raw = read_source(options.source_root, &entry.source_rel)?;
        let body = strip_front_matter(&raw);
        let target = content_path(&content_dir, &entry.key)?;
        create_parent(&target)?;
        let front_matter = if is_index_key(&entry.key) {
            let dir = parent_dir(&entry.key);
            let section_weight = section_weight(&dir, &dir_meta, weight);
            section_indexes += 1;
            section_front_matter(entry, section_weight, &dir, prev, next)
        } else {
            pages += 1;
            page_front_matter(entry, weight, prev, next)
        };
        write_generated(&target, &front_matter, body)?;
    }

    let mut generated_sections = 0usize;
    for dir in required_dirs(&ordered) {
        let key = format!("{dir}/_index.md");
        if index_keys.contains(key.as_str()) {
            continue;
        }
        let target = content_path(&content_dir, &key)?;
        create_parent(&target)?;
        let title = dir_meta
            .get(&dir)
            .map(|meta| meta.title.clone())
            .unwrap_or_else(|| dir.rsplit('/').next().unwrap_or(&dir).to_string());
        let weight = dir_meta.get(&dir).map_or(999, |meta| meta.weight);
        let front_matter = synthetic_section_front_matter(&title, &key, weight);
        write_generated(&target, &front_matter, "")?;
        generated_sections += 1;
    }

    // Zola renders the site root with `index.html`; keep an explicit root
    // section even when the book has no root README so the theme's home route
    // always exists.
    if !index_keys.contains("_index.md") {
        let target = content_path(&content_dir, "_index.md")?;
        create_parent(&target)?;
        let front_matter = root_section_front_matter(options.title);
        write_generated(&target, &front_matter, "")?;
        generated_sections += 1;
    }

    write_toc(parsed, options)?;
    write_zola_config(options)?;
    write_build_script(options.output_dir)?;

    Ok(BuildReport {
        pages,
        section_indexes,
        generated_sections,
        groups: parsed.group_count(),
        output: options.output_dir.to_path_buf(),
    })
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
                collect_dir_meta(children, &item.title, index + 1, &mut map);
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

fn required_dirs(entries: &[&PageEntry]) -> BTreeSet<String> {
    let mut dirs = BTreeSet::new();
    for entry in entries {
        let mut dir = parent_dir(&entry.key);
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

fn page_front_matter(
    entry: &PageEntry,
    weight: usize,
    prev: Option<&PageEntry>,
    next: Option<&PageEntry>,
) -> String {
    let mut out = String::new();
    out.push_str("+++\n");
    push_key_value(&mut out, "title", &entry.title);
    out.push_str("template = \"page.html\"\n");
    out.push_str(&format!("weight = {weight}\n"));
    out.push_str("[extra]\n");
    push_key_value(&mut out, "nav_key", &entry.key);
    push_key_value(&mut out, "edit_path", &entry.source_rel);
    push_prev_next(&mut out, prev, next);
    out.push_str("+++\n");
    out
}

fn section_front_matter(
    entry: &PageEntry,
    weight: usize,
    dir: &str,
    prev: Option<&PageEntry>,
    next: Option<&PageEntry>,
) -> String {
    let mut out = String::new();
    out.push_str("+++\n");
    push_key_value(&mut out, "title", &entry.title);
    if dir.is_empty() {
        out.push_str("template = \"index.html\"\n");
    } else {
        out.push_str("template = \"section.html\"\n");
    }
    out.push_str("sort_by = \"weight\"\n");
    out.push_str(&format!("weight = {weight}\n"));
    out.push_str("[extra]\n");
    push_key_value(&mut out, "nav_key", &entry.key);
    push_prev_next(&mut out, prev, next);
    out.push_str("+++\n");
    out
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
    out.push_str(&format!("weight = {weight}\n"));
    out.push_str("[extra]\n");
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
    out.push_str("weight = 0\n");
    out.push_str("[extra]\n");
    push_key_value(&mut out, "nav_key", "_index.md");
    out.push_str("+++\n");
    out
}

fn push_key_value(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(" = ");
    out.push_str(&toml_string(value));
    out.push('\n');
}

fn push_prev_next(out: &mut String, prev: Option<&PageEntry>, next: Option<&PageEntry>) {
    for (name, entry) in [("prev", prev), ("next", next)] {
        let Some(entry) = entry else {
            continue;
        };
        out.push_str(name);
        out.push_str(" = { title = ");
        out.push_str(&toml_string(&entry.title));
        out.push_str(", path = ");
        out.push_str(&toml_string(&entry.path));
        out.push_str(" }\n");
    }
}

fn write_toc(parsed: &ParsedSummary, options: &BuildOptions<'_>) -> Result<(), BuildError> {
    let mut document = TocDocument::new(parsed.groups.clone());
    document.book = options.book.map(str::to_string);
    document.title = Some(options.title.to_string());
    document
        .validate()
        .map_err(|error| BuildError::InvalidToc(error.to_string()))?;
    let json = document
        .to_json_pretty()
        .map_err(|error| BuildError::InvalidToc(error.to_string()))?;
    let path = options.output_dir.join("toc.json");
    fs::write(&path, json.as_bytes()).map_err(|source| BuildError::Write {
        path: path.display().to_string(),
        source,
    })
}

fn write_zola_config(options: &BuildOptions<'_>) -> Result<(), BuildError> {
    let mut config = String::new();
    config.push_str("# Generated by `gitbook2zola build` (P2b1). Edit the book, not this file.\n");
    config.push_str("base_url = ");
    config.push_str(&toml_string(options.base_url));
    config.push('\n');
    config.push_str("title = ");
    config.push_str(&toml_string(options.title));
    config.push('\n');
    config.push_str("theme = \"zola-vitepress-theme\"\n");
    config.push_str("compile_sass = false\n");
    // GitBook bodies may contain `{{ … }}` or `{% … %}` fragments; P2b1 keeps
    // them untouched instead of letting Tera evaluate book text.
    config.push_str("skip_content_templating = [\"**/*.md\"]\n");

    let path = options.output_dir.join("zola.toml");
    fs::write(&path, config.as_bytes()).map_err(|source| BuildError::Write {
        path: path.display().to_string(),
        source,
    })
}

fn write_build_script(output_dir: &Path) -> Result<(), BuildError> {
    let script = "#!/bin/sh\n# Generated by `gitbook2zola build`.\nset -eu\n\nzola build\n";
    let path = output_dir.join("build.sh");
    fs::write(&path, script.as_bytes()).map_err(|source| BuildError::Write {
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

fn prepare_output(output: &Path, force: bool) -> Result<(), BuildError> {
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
            })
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
            })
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
    fs::read_to_string(&path).map_err(|source| BuildError::Read {
        path: source_rel.to_string(),
        source,
    })
}

/// Drop a leading TOML or YAML front matter block. GitBook books rarely have
/// one, but a migrated page may; the converter writes its own front matter and
/// must not nest the old block inside the body.
fn strip_front_matter(content: &str) -> &str {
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
        let mut offset = 0usize;
        for line in rest.split_inclusive('\n') {
            let trimmed = line.trim_end_matches(['\r', '\n']);
            offset += line.len();
            if trimmed == delimiter {
                return &rest[offset..];
            }
        }
    }
    content
}

fn content_path(content_dir: &Path, key: &str) -> Result<PathBuf, BuildError> {
    let mut path = content_dir.to_path_buf();
    for part in key.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.contains('\\')
            || part.contains(':')
            || part.contains('\0')
        {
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

fn write_generated(path: &Path, front_matter: &str, body: &str) -> Result<(), BuildError> {
    let mut content = String::with_capacity(front_matter.len() + body.len() + 1);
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

/// Encode a TOML basic string. Book titles can contain quotes, backslashes and
/// newlines, so this is not a `replace('"', "\\\"")` shortcut.
pub fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character if (character as u32) < 0x20 || character == '\u{7f}' => {
                out.push_str(&format!("\\u{:04X}", character as u32));
            }
            character => out.push(character),
        }
    }
    out.push('"');
    out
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
            strip_front_matter("+++\ntitle = \"A\"\n+++\n\n# A\n"),
            "\n# A\n"
        );
        assert_eq!(strip_front_matter("---\ntitle: A\n---\n# A\n"), "# A\n");
        assert_eq!(strip_front_matter("# A\n"), "# A\n");
        assert_eq!(
            strip_front_matter("+++\ntitle = \"A\"\n"),
            "+++\ntitle = \"A\"\n"
        );
    }

    #[test]
    fn strip_front_matter_handles_crlf_and_bom() {
        assert_eq!(
            strip_front_matter("\u{feff}+++\r\ntitle = \"A\"\r\n+++\r\nbody"),
            "body"
        );
    }
}
