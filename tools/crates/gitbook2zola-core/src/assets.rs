#![forbid(unsafe_code)]

//! Asset copying for the generated site.
//!
//! Every file that ends up under `static/` is copied here:
//!
//! * `.gitbook/assets/**` → `static/assets/**` (only with `--assets all`; the
//!   v1 default `referenced` copies just the files the pages reference);
//! * `public/**` → `static/**` (full tree, used as the root-relative fallback);
//! * referenced book files → `static/<book relative path>`;
//! * root `logo.svg` / `favicon.ico` → `static/`.
//!
//! The book is untrusted input: symlinks and directory junctions are never
//! followed during tree copies, single-file copies are checked with
//! `canonicalize` against the book root, and all destinations stay under
//! `static/`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::build::BuildError;
use crate::diagnostic::Diagnostic;

/// Copies one file or tree into the site's `static/` directory.
#[derive(Debug)]
pub struct AssetCopier<'a> {
    source_root: &'a Path,
    source_root_real: PathBuf,
    static_dir: &'a Path,
    copied: BTreeSet<String>,
    /// Diagnostics produced while copying, in traversal order.
    pub diagnostics: Vec<Diagnostic>,
}

impl<'a> AssetCopier<'a> {
    /// `source_root` must already be canonical; `static_dir` is created lazily.
    #[must_use]
    pub fn new(source_root: &'a Path, static_dir: &'a Path) -> Self {
        let source_root_real =
            fs::canonicalize(source_root).unwrap_or_else(|_| source_root.to_path_buf());
        Self {
            source_root,
            source_root_real,
            static_dir,
            copied: BTreeSet::new(),
            diagnostics: Vec::new(),
        }
    }

    /// Number of distinct files written to `static/`.
    #[must_use]
    pub fn static_files(&self) -> usize {
        self.copied.len()
    }

    /// Copy the whole `.gitbook/assets` tree to `static/assets`.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::Read`] or [`BuildError::ReadDirectory`] when the
    /// source tree cannot be inspected, and [`BuildError::Write`] when a file
    /// cannot be copied into `static/`.
    pub fn copy_book_assets(&mut self) -> Result<(), BuildError> {
        self.copy_tree_if_dir(".gitbook/assets", "assets")
    }

    /// Copy `<prefix>/.gitbook/assets` into the shared `static/assets/` tree.
    ///
    /// Multilingual books sometimes keep a separate asset tree per language;
    /// all of them are published under the site-level `assets/` URL so a page
    /// in `/fr/...` can reuse the same relative prefix as the default language.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::Read`] or [`BuildError::ReadDirectory`] when the
    /// source tree cannot be inspected, and [`BuildError::Write`] when a file
    /// cannot be copied into `static/`.
    pub fn copy_book_assets_under(&mut self, prefix: &str) -> Result<(), BuildError> {
        let source_rel = if prefix.is_empty() {
            ".gitbook/assets".to_string()
        } else {
            format!("{prefix}/.gitbook/assets")
        };
        self.copy_tree_if_dir(&source_rel, "assets")
    }

    /// Copy `public/` onto `static/` (so `/pic.png` works).
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::Read`] or [`BuildError::ReadDirectory`] when the
    /// source tree cannot be inspected, and [`BuildError::Write`] when a file
    /// cannot be copied into `static/`.
    pub fn copy_public(&mut self) -> Result<(), BuildError> {
        self.copy_tree_if_dir("public", "")
    }

    /// Copy the book-root brand files referenced by presets.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::Read`] when a brand file's metadata cannot be
    /// read, and [`BuildError::Write`] when it cannot be copied.
    pub fn copy_brand_files(&mut self) -> Result<(), BuildError> {
        for name in ["logo.svg", "favicon.ico"] {
            let source = self.source_root.join(name);
            let metadata = match fs::symlink_metadata(&source) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(source_error) => {
                    return Err(BuildError::Read {
                        path: name.to_string(),
                        source: source_error,
                    });
                }
            };
            if metadata.file_type().is_symlink() {
                self.warn(
                    "GB001",
                    name,
                    format!("站点品牌文件是符号链接或目录联接，已跳过: {name}"),
                );
                continue;
            }
            if !metadata.is_file() {
                continue;
            }
            if !self.real_inside(&source) {
                self.error(
                    "GB001",
                    name,
                    format!("站点品牌文件解析到书稿之外，已拒绝: {name}"),
                );
                continue;
            }
            self.copy_file(&source, name)?;
        }
        Ok(())
    }

    /// Copy one book file to `static/<source_rel>`.
    ///
    /// Returns `false` when the source does not exist, is not a regular file,
    /// or resolves outside the book. Symlinks inside the book are followed
    /// only after the real path check.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::Read`] when the source metadata cannot be read,
    /// and [`BuildError::Write`] when the copy into `static/` fails.
    pub fn ensure_book_file(&mut self, source_rel: &str) -> Result<bool, BuildError> {
        self.ensure_file(source_rel, source_rel)
    }

    /// Copy `public/<public_rel>` to `static/<public_rel>`.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::Read`] when the source metadata cannot be read,
    /// and [`BuildError::Write`] when the copy into `static/` fails.
    pub fn ensure_public_file(&mut self, public_rel: &str) -> Result<bool, BuildError> {
        let source_rel = format!("public/{public_rel}");
        self.ensure_file(&source_rel, public_rel)
    }

    /// Copy `.gitbook/assets/<relative>` to `static/assets/<relative>`.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::Read`] when the source metadata cannot be read,
    /// and [`BuildError::Write`] when the copy into `static/` fails.
    pub fn ensure_asset(&mut self, source_rel: &str, relative: &str) -> Result<bool, BuildError> {
        let dest_rel = format!("assets/{relative}");
        self.ensure_file(source_rel, &dest_rel)
    }

    fn ensure_file(&mut self, source_rel: &str, dest_rel: &str) -> Result<bool, BuildError> {
        let Some(source) = safe_join(self.source_root, source_rel) else {
            self.error(
                "GB001",
                source_rel,
                format!("资源路径不安全，已拒绝: {source_rel}"),
            );
            return Ok(false);
        };
        let metadata = match fs::symlink_metadata(&source) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(source_error) => {
                return Err(BuildError::Read {
                    path: source_rel.to_string(),
                    source: source_error,
                });
            }
        };
        if metadata.file_type().is_symlink() && !self.real_inside(&source) {
            self.error(
                "GB001",
                source_rel,
                format!("符号链接指向书稿之外，已拒绝: {source_rel}"),
            );
            return Ok(false);
        }
        let followed = match fs::metadata(&source) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(source_error) => {
                return Err(BuildError::Read {
                    path: source_rel.to_string(),
                    source: source_error,
                });
            }
        };
        if !followed.is_file() {
            return Ok(false);
        }
        if !self.real_inside(&source) {
            self.error(
                "GB001",
                source_rel,
                format!("资源解析到书稿之外，已拒绝: {source_rel}"),
            );
            return Ok(false);
        }
        if self.copied.contains(dest_rel) {
            return Ok(true);
        }
        self.copy_file(&source, dest_rel)?;
        Ok(true)
    }

    fn copy_tree_if_dir(&mut self, source_rel: &str, dest_rel: &str) -> Result<(), BuildError> {
        let Some(source) = safe_join(self.source_root, source_rel) else {
            self.error(
                "GB001",
                source_rel,
                format!("目录路径不安全，已跳过: {source_rel}"),
            );
            return Ok(());
        };
        let metadata = match fs::symlink_metadata(&source) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(source_error) => {
                return Err(BuildError::Read {
                    path: source_rel.to_string(),
                    source: source_error,
                });
            }
        };
        // The directory itself may be a symlink or junction; check the real
        // path before following it. Entries are never followed.
        let followed = if metadata.file_type().is_symlink() {
            if let Ok(metadata) = fs::metadata(&source) {
                metadata
            } else {
                self.warn(
                    "GB001",
                    source_rel,
                    format!("目录是失效的符号链接，已跳过: {source_rel}"),
                );
                return Ok(());
            }
        } else {
            metadata
        };
        if !followed.is_dir() {
            return Ok(());
        }
        if !self.real_inside(&source) {
            self.error(
                "GB001",
                source_rel,
                format!("目录解析到书稿之外，已跳过: {source_rel}"),
            );
            return Ok(());
        }
        self.copy_dir(&source, source_rel, dest_rel)
    }

    fn copy_dir(
        &mut self,
        source: &Path,
        source_rel: &str,
        dest_rel: &str,
    ) -> Result<(), BuildError> {
        let mut entries: Vec<fs::DirEntry> = fs::read_dir(source)
            .map_err(|source_error| BuildError::ReadDirectory {
                path: source_rel.to_string(),
                source: source_error,
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|source_error| BuildError::ReadDirectory {
                path: source_rel.to_string(),
                source: source_error,
            })?;
        // Filesystem order is not stable; sort by the UTF-8 name so two runs
        // produce byte-identical output.
        entries.sort_by(|left, right| {
            let left_name = left.file_name().to_string_lossy().into_owned();
            let right_name = right.file_name().to_string_lossy().into_owned();
            left_name.cmp(&right_name)
        });

        for entry in entries {
            let name = if let Some(name) = entry.file_name().to_str() {
                name.to_string()
            } else {
                self.warn(
                    "GB008",
                    source_rel,
                    format!("文件名不是 UTF-8，已跳过: {source_rel}"),
                );
                continue;
            };
            let child_source_rel = if source_rel.is_empty() {
                name.clone()
            } else {
                format!("{source_rel}/{name}")
            };
            let child_dest_rel = if dest_rel.is_empty() {
                name.clone()
            } else {
                format!("{dest_rel}/{name}")
            };
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(source_error) => {
                    return Err(BuildError::ReadDirectory {
                        path: child_source_rel,
                        source: source_error,
                    });
                }
            };
            if file_type.is_symlink() {
                self.warn(
                    "GB001",
                    &child_source_rel,
                    format!("符号链接或目录联接已跳过: {child_source_rel}"),
                );
                continue;
            }
            if file_type.is_dir() {
                // Defense in depth: a directory junction that `file_type`
                // reports as a directory must still resolve inside the book.
                if !self.real_inside(&entry.path()) {
                    self.error(
                        "GB001",
                        &child_source_rel,
                        format!("目录解析到书稿之外，已跳过: {child_source_rel}"),
                    );
                    continue;
                }
                self.copy_dir(&entry.path(), &child_source_rel, &child_dest_rel)?;
            } else if file_type.is_file() {
                self.copy_file(&entry.path(), &child_dest_rel)?;
            }
        }
        Ok(())
    }

    fn copy_file(&mut self, source: &Path, dest_rel: &str) -> Result<(), BuildError> {
        let Some(dest) = safe_join(self.static_dir, dest_rel) else {
            self.error(
                "GB001",
                dest_rel,
                format!("目标路径不安全，已拒绝: {dest_rel}"),
            );
            return Ok(());
        };
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|source_error| BuildError::Write {
                path: parent.display().to_string(),
                source: source_error,
            })?;
        }
        fs::copy(source, &dest).map_err(|source_error| BuildError::Write {
            path: dest.display().to_string(),
            source: source_error,
        })?;
        self.copied.insert(dest_rel.to_string());
        Ok(())
    }

    fn real_inside(&self, candidate: &Path) -> bool {
        match fs::canonicalize(candidate) {
            Ok(real) => real.starts_with(&self.source_root_real),
            Err(_) => false,
        }
    }

    fn warn(&mut self, code: &str, path: &str, message: String) {
        self.diagnostics
            .push(Diagnostic::warning(code, path, None, message));
    }

    fn error(&mut self, code: &str, path: &str, message: String) {
        self.diagnostics
            .push(Diagnostic::error(code, path, None, message));
    }
}

/// Join a POSIX relative path under `root`, rejecting escapes and separators.
#[must_use]
pub fn safe_join(root: &Path, relative: &str) -> Option<PathBuf> {
    if relative.is_empty() {
        return Some(root.to_path_buf());
    }
    let mut path = root.to_path_buf();
    for part in relative.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.contains('\\')
            || part.contains(':')
            || part.contains('\0')
        {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

/// Depth of a content path's rendered URL below the site root.
///
/// `_index.md` → 0, `guide/_index.md` → 1, `guide/a.md` → 2. This is the
/// reference converter's `urlDepth`, which counts the page directory plus the
/// trailing slash route.
#[must_use]
pub fn url_depth(content_rel: &str) -> usize {
    let parts: Vec<&str> = content_rel.split('/').collect();
    let is_index = matches!(parts.last(), Some(&"_index.md" | &"index.md"));
    if is_index {
        parts.len().saturating_sub(1)
    } else {
        parts.len()
    }
}

/// `../` repeated `depth` times.
#[must_use]
pub fn relative_prefix(depth: usize) -> String {
    "../".repeat(depth)
}

/// URL-encode each path segment like JavaScript's `encodeURIComponent`.
pub fn encode_path(path: &str) -> String {
    path.split('/')
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for &byte in segment.as_bytes() {
        let character = char::from(byte);
        if character.is_ascii_alphanumeric()
            || matches!(
                character,
                '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')'
            )
        {
            out.push(character);
        } else {
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_depth_matches_the_reference_converter() {
        assert_eq!(url_depth("_index.md"), 0);
        assert_eq!(url_depth("a.md"), 1);
        assert_eq!(url_depth("guide/_index.md"), 1);
        assert_eq!(url_depth("guide/a.md"), 2);
        assert_eq!(url_depth("guide/deep/c.md"), 3);
    }

    #[test]
    fn relative_prefix_is_depth_bound() {
        assert_eq!(relative_prefix(0), "");
        assert_eq!(relative_prefix(2), "../../");
    }

    #[test]
    fn encode_path_matches_encode_uri_component() {
        assert_eq!(encode_path("assets/a b.png"), "assets/a%20b.png");
        assert_eq!(
            encode_path("assets/中文.png"),
            "assets/%E4%B8%AD%E6%96%87.png"
        );
        assert_eq!(encode_path("a!~*'()-.b"), "a!~*'()-.b");
        assert_eq!(encode_path("a+b&c.png"), "a%2Bb%26c.png");
    }

    #[test]
    fn safe_join_rejects_escapes() {
        let root = Path::new("book");
        assert!(safe_join(root, "a/b.png").is_some());
        assert!(safe_join(root, "../a.png").is_none());
        assert!(safe_join(root, "a//b.png").is_none());
        assert!(safe_join(root, "a\\b.png").is_none());
        assert!(safe_join(root, "C:/a.png").is_none());
    }

    fn write(root: &Path, relative: &str, content: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, content).expect("write fixture");
    }

    #[test]
    fn copies_book_assets_public_tree_and_brand_files() {
        let book = tempfile::tempdir().expect("book");
        let statics = tempfile::tempdir().expect("static");
        write(book.path(), ".gitbook/assets/a.png", "a");
        write(book.path(), ".gitbook/assets/nested/b.png", "b");
        write(book.path(), "public/root.txt", "r");
        write(book.path(), "logo.svg", "logo");
        write(book.path(), "favicon.ico", "icon");
        let static_dir = statics.path().join("static");
        let mut copier = AssetCopier::new(book.path(), &static_dir);

        copier.copy_book_assets().expect("assets");
        copier.copy_public().expect("public");
        copier.copy_brand_files().expect("brand");

        let read =
            |relative: &str| fs::read_to_string(static_dir.join(relative)).expect("copied file");
        assert_eq!(read("assets/a.png"), "a");
        assert_eq!(read("assets/nested/b.png"), "b");
        assert_eq!(read("root.txt"), "r");
        assert_eq!(read("logo.svg"), "logo");
        assert_eq!(read("favicon.ico"), "icon");
        assert_eq!(copier.static_files(), 5);
        assert_eq!(copier.diagnostics, []);
    }

    #[test]
    fn missing_trees_and_files_are_ignored() {
        let book = tempfile::tempdir().expect("book");
        let statics = tempfile::tempdir().expect("static");
        let static_dir = statics.path().join("static");
        let mut copier = AssetCopier::new(book.path(), &static_dir);

        copier.copy_book_assets().expect("assets");
        copier.copy_public().expect("public");
        copier.copy_brand_files().expect("brand");

        assert!(!copier.ensure_book_file("missing.png").expect("book file"));
        assert!(!copier.ensure_public_file("missing.png").expect("public"));
        assert!(
            !copier
                .ensure_asset(".gitbook/assets/missing.png", "missing.png")
                .expect("asset")
        );
        assert_eq!(copier.static_files(), 0);
        assert_eq!(copier.diagnostics, []);
    }

    #[test]
    fn ensure_file_maps_destinations_and_deduplicates() {
        let book = tempfile::tempdir().expect("book");
        let statics = tempfile::tempdir().expect("static");
        write(book.path(), ".gitbook/assets/x.png", "x");
        write(book.path(), "public/y.png", "y");
        write(book.path(), "z.png", "z");
        let static_dir = statics.path().join("static");
        let mut copier = AssetCopier::new(book.path(), &static_dir);

        assert!(copier.ensure_book_file("z.png").expect("book"));
        assert!(copier.ensure_public_file("y.png").expect("public"));
        assert!(
            copier
                .ensure_asset(".gitbook/assets/x.png", "x.png")
                .expect("asset")
        );
        // A second reference to the same destination is a no-op.
        assert!(copier.ensure_book_file("z.png").expect("duplicate"));

        assert_eq!(copier.static_files(), 3);
        assert_eq!(
            fs::read_to_string(static_dir.join("z.png")).expect("z"),
            "z"
        );
        assert_eq!(
            fs::read_to_string(static_dir.join("y.png")).expect("y"),
            "y"
        );
        assert_eq!(
            fs::read_to_string(static_dir.join("assets/x.png")).expect("x"),
            "x"
        );
    }

    #[test]
    fn unsafe_paths_are_rejected_with_a_diagnostic() {
        let book = tempfile::tempdir().expect("book");
        let statics = tempfile::tempdir().expect("static");
        let static_dir = statics.path().join("static");
        let mut copier = AssetCopier::new(book.path(), &static_dir);

        assert!(
            !copier
                .ensure_book_file("../escape.png")
                .expect("unsafe path")
        );
        assert_eq!(copier.diagnostics.len(), 1);
        assert_eq!(
            copier.diagnostics.first().expect("diagnostic").code,
            "GB001"
        );
        assert_eq!(copier.static_files(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn tree_copy_skips_symlinks() {
        use std::os::unix::fs::symlink;

        let book = tempfile::tempdir().expect("book");
        let statics = tempfile::tempdir().expect("static");
        write(book.path(), ".gitbook/assets/real.png", "real");
        symlink(
            book.path().join(".gitbook/assets/real.png"),
            book.path().join(".gitbook/assets/link.png"),
        )
        .expect("symlink");
        let static_dir = statics.path().join("static");
        let mut copier = AssetCopier::new(book.path(), &static_dir);

        copier.copy_book_assets().expect("assets");

        assert!(static_dir.join("assets/real.png").is_file());
        assert!(!static_dir.join("assets/link.png").exists());
        assert_eq!(copier.static_files(), 1);
        assert!(copier.diagnostics.iter().any(|d| d.code == "GB001"));
    }
}
