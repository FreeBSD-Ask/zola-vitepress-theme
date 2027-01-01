#![forbid(unsafe_code)]

//! Byte-level tree comparison used as the switch gate for the multi-book
//! pipeline.
//!
//! The only accepted differences are the environmental ones documented in
//! `docs/contracts/gitbook.md`:
//!
//! * `D3` — `base_url` in `zola.toml`, which is a run parameter;
//! * `D4` — line endings, normalized to `\n` only when the caller asks for it
//!   (the Rust pipeline always writes `\n`, the TS pipeline inherits the
//!   checkout's `core.autocrlf`);
//! * `D5` — the `.build/` scratch directory, never compared.
//!
//! Everything else is an implementation bug and is reported with a file name
//! and both digests.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

/// Entries never compared: build output and the scratch tree.
const IGNORED_ENTRIES: &[&str] = &["public", ".build"];

/// How differences are classified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    /// File exists only in the reference tree.
    Missing,
    /// File exists only in the generated tree.
    Extra,
    /// Same name, different bytes.
    Changed,
    /// Different bytes explained by a documented rule.
    Accepted(DiffCode),
}

/// Documented, accepted difference codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffCode {
    /// `D3`: `base_url` differs between runs.
    BaseUrl,
    /// `D4`: line endings differ (only when normalized comparison is limited).
    LineEndings,
}

impl DiffCode {
    /// Short `D`-code used in parity reports.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DiffCode::BaseUrl => "D3",
            DiffCode::LineEndings => "D4",
        }
    }
}

/// One compared path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    /// Path relative to the tree root, with forward slashes.
    pub path: String,
    /// Classification of the difference.
    pub kind: DiffKind,
    /// SHA-256 of the reference-side bytes, when the file exists there.
    pub reference_sha256: Option<String>,
    /// SHA-256 of the generated-side bytes, when the file exists there.
    pub actual_sha256: Option<String>,
}

/// Comparison options.
#[derive(Debug, Clone, Copy, Default)]
pub struct Normalizers {
    /// Normalize CRLF to LF before hashing (cross-platform re-computation).
    pub normalize_eol: bool,
}

/// Result of [`compare_trees`].
#[derive(Debug, Clone)]
pub struct ParityReport {
    /// Root of the reference tree.
    pub reference: PathBuf,
    /// Root of the generated tree.
    pub actual: PathBuf,
    /// Number of paths present in both trees.
    pub shared: usize,
    /// Differences, ordered by path.
    pub diffs: Vec<FileDiff>,
}

impl ParityReport {
    /// `true` when every difference is a documented one.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.diffs
            .iter()
            .all(|diff| matches!(diff.kind, DiffKind::Accepted(_)))
    }

    /// Differences that must be fixed.
    pub fn unexpected(&self) -> impl Iterator<Item = &FileDiff> {
        self.diffs
            .iter()
            .filter(|diff| !matches!(diff.kind, DiffKind::Accepted(_)))
    }

    /// Counts keyed by classification, for the CI log.
    #[must_use]
    pub fn counts(&self) -> (usize, usize, usize, usize) {
        let mut missing = 0usize;
        let mut extra = 0usize;
        let mut changed = 0usize;
        let mut accepted = 0usize;
        for diff in &self.diffs {
            match diff.kind {
                DiffKind::Missing => missing = missing.saturating_add(1),
                DiffKind::Extra => extra = extra.saturating_add(1),
                DiffKind::Changed => changed = changed.saturating_add(1),
                DiffKind::Accepted(_) => accepted = accepted.saturating_add(1),
            }
        }
        (missing, extra, changed, accepted)
    }

    /// Human-readable one-line summary.
    #[must_use]
    pub fn summary(&self) -> String {
        let (missing, extra, changed, accepted) = self.counts();
        format!(
            "parity: {} shared, {missing} missing, {extra} extra, {changed} changed, {accepted} accepted",
            self.shared
        )
    }
}

/// Errors raised while comparing.
#[derive(Debug, Error)]
pub enum ParityError {
    /// A file could not be read.
    #[error("无法读取 {path}: {source}")]
    Read {
        /// Path of the unreadable file.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// A directory could not be listed.
    #[error("无法读取目录 {path}: {source}")]
    ReadDirectory {
        /// Path of the unreadable directory.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// The manifest text contained no usable entries.
    #[error("清单 {path} 无效：{reason}")]
    InvalidManifest {
        /// Path echoed in the error.
        path: String,
        /// Why the manifest was rejected.
        reason: String,
    },
}

/// Compare two generated trees.
///
/// # Errors
///
/// Returns [`ParityError::ReadDirectory`] when either tree cannot be walked and
/// [`ParityError::Read`] when a compared file cannot be read.
pub fn compare_trees(
    reference: &Path,
    actual: &Path,
    rules: &Normalizers,
) -> Result<ParityReport, ParityError> {
    let reference_files = walk(reference)?;
    let actual_files = walk(actual)?;
    let names: BTreeSet<&String> = reference_files.iter().chain(actual_files.iter()).collect();
    let mut diffs = Vec::new();
    let mut shared = 0usize;
    for name in names {
        let reference_has = reference_files.contains(name);
        let actual_has = actual_files.contains(name);
        match (reference_has, actual_has) {
            (true, false) => diffs.push(FileDiff {
                path: name.clone(),
                kind: DiffKind::Missing,
                reference_sha256: Some(sha256_hex(&read(reference, name)?)),
                actual_sha256: None,
            }),
            (false, true) => diffs.push(FileDiff {
                path: name.clone(),
                kind: DiffKind::Extra,
                reference_sha256: None,
                actual_sha256: Some(sha256_hex(&read(actual, name)?)),
            }),
            _ => {
                shared = shared.saturating_add(1);
                let reference_bytes = read(reference, name)?;
                let actual_bytes = read(actual, name)?;
                if reference_bytes == actual_bytes {
                    continue;
                }
                let reference_normalized = normalize(&reference_bytes, *rules);
                let actual_normalized = normalize(&actual_bytes, *rules);
                if reference_normalized == actual_normalized {
                    diffs.push(FileDiff {
                        path: name.clone(),
                        kind: DiffKind::Accepted(if rules.normalize_eol {
                            DiffCode::LineEndings
                        } else {
                            DiffCode::BaseUrl
                        }),
                        reference_sha256: Some(sha256_hex(&reference_bytes)),
                        actual_sha256: Some(sha256_hex(&actual_bytes)),
                    });
                    continue;
                }
                // `base_url` is a run parameter: compare `zola.toml` with the
                // line masked so a different deployment URL is not a diff.
                if name == "zola.toml" {
                    let reference_masked = mask_base_url(&reference_bytes);
                    let actual_masked = mask_base_url(&actual_bytes);
                    if reference_masked == actual_masked {
                        diffs.push(FileDiff {
                            path: name.clone(),
                            kind: DiffKind::Accepted(DiffCode::BaseUrl),
                            reference_sha256: Some(sha256_hex(&reference_bytes)),
                            actual_sha256: Some(sha256_hex(&actual_bytes)),
                        });
                        continue;
                    }
                }
                diffs.push(FileDiff {
                    path: name.clone(),
                    kind: DiffKind::Changed,
                    reference_sha256: Some(sha256_hex(&reference_bytes)),
                    actual_sha256: Some(sha256_hex(&actual_bytes)),
                });
            }
        }
    }
    Ok(ParityReport {
        reference: reference.to_path_buf(),
        actual: actual.to_path_buf(),
        shared,
        diffs,
    })
}

fn normalize(bytes: &[u8], rules: Normalizers) -> Vec<u8> {
    if !rules.normalize_eol {
        return bytes.to_vec();
    }
    let text = String::from_utf8_lossy(bytes);
    text.replace("\r\n", "\n").into_bytes()
}

/// Replace the `base_url` value with a placeholder so runs with a different
/// deployment URL still compare equal.
fn mask_base_url(bytes: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("base_url") {
            out.push_str("base_url = <BASE_URL>\n");
        } else {
            out.push_str(line);
        }
    }
    out.into_bytes()
}

fn read(root: &Path, name: &str) -> Result<Vec<u8>, ParityError> {
    let path = root.join(name.replace('/', std::path::MAIN_SEPARATOR_STR));
    fs::read(&path).map_err(|source| ParityError::Read {
        path: path.display().to_string(),
        source,
    })
}

fn walk(root: &Path) -> Result<BTreeSet<String>, ParityError> {
    let mut out = BTreeSet::new();
    walk_dir(root, root, &mut out)?;
    Ok(out)
}

fn walk_dir(root: &Path, dir: &Path, out: &mut BTreeSet<String>) -> Result<(), ParityError> {
    let entries = fs::read_dir(dir).map_err(|source| ParityError::ReadDirectory {
        path: dir.display().to_string(),
        source,
    })?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| ParityError::ReadDirectory {
            path: dir.display().to_string(),
            source,
        })?;
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if metadata.file_type().is_symlink() {
            // The theme mount is a symlink/junction; it is not part of the
            // generated bytes on either side.
            continue;
        }
        if metadata.is_dir() {
            if IGNORED_ENTRIES.contains(&name) {
                continue;
            }
            walk_dir(root, &path, out)?;
        } else {
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string()
                .replace('\\', "/");
            out.insert(relative);
        }
    }
    Ok(())
}

/// One `sha256  path` line per file, sorted by path.
///
/// This is the committed baseline format: a single file that pins the whole
/// generated tree without shipping the tree itself.
///
/// # Errors
///
/// Returns [`ParityError::ReadDirectory`] when the tree cannot be walked and
/// [`ParityError::Read`] when a file cannot be read.
pub fn manifest(root: &Path) -> Result<String, ParityError> {
    manifest_with_normalizers(root, false)
}

/// [`manifest`], optionally normalizing line endings to LF before hashing
/// (for cross-CRLF/LF checkouts: a manifest and its verification must use the
/// same normalization rule).
///
/// # Errors
///
/// Returns [`ParityError::ReadDirectory`] when the tree cannot be walked and
/// [`ParityError::Read`] when a file cannot be read.
pub fn manifest_with_normalizers(root: &Path, normalize_eol: bool) -> Result<String, ParityError> {
    let files = walk(root)?;
    let mut out = String::new();
    for name in files {
        let bytes = read(root, &name)?;
        let digest = if normalize_eol {
            sha256_hex(&normalize(
                &bytes,
                Normalizers {
                    normalize_eol: true,
                },
            ))
        } else {
            sha256_hex(&bytes)
        };
        out.push_str(&digest);
        out.push_str("  ");
        out.push_str(&name);
        out.push('\n');
    }
    Ok(out)
}

/// Compare a generated tree against a committed manifest.
///
/// # Errors
///
/// Returns [`ParityError::Read`] when the manifest or a compared file cannot be
/// read, [`ParityError::ReadDirectory`] when the tree cannot be walked, and
/// [`ParityError::InvalidManifest`] when the manifest contains no entries.
pub fn check_manifest(manifest_path: &Path, root: &Path) -> Result<ParityReport, ParityError> {
    check_manifest_with_normalizers(manifest_path, root, false)
}

/// [`check_manifest`], optionally normalizing line endings before hashing.
///
/// # Errors
///
/// Returns [`ParityError::Read`] when the manifest or a compared file cannot be
/// read, [`ParityError::ReadDirectory`] when the tree cannot be walked, and
/// [`ParityError::InvalidManifest`] when the manifest contains no entries.
pub fn check_manifest_with_normalizers(
    manifest_path: &Path,
    root: &Path,
    normalize_eol: bool,
) -> Result<ParityReport, ParityError> {
    let text = fs::read_to_string(manifest_path).map_err(|source| ParityError::Read {
        path: manifest_path.display().to_string(),
        source,
    })?;
    compare_with_manifest_with_normalizers(&text, root, manifest_path, normalize_eol)
}

/// Compare `root` against manifest text (see [`manifest`]).
///
/// # Errors
///
/// Returns [`ParityError::Read`] when a compared file cannot be read,
/// [`ParityError::ReadDirectory`] when the tree cannot be walked, and
/// [`ParityError::InvalidManifest`] when the manifest text contains no entries.
pub fn compare_with_manifest(text: &str, root: &Path) -> Result<ParityReport, ParityError> {
    compare_with_manifest_with_normalizers(text, root, Path::new("<manifest>"), false)
}

fn compare_with_manifest_with_normalizers(
    text: &str,
    root: &Path,
    manifest_path: &Path,
    normalize_eol: bool,
) -> Result<ParityReport, ParityError> {
    let mut expected: BTreeMap<String, String> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((digest, name)) = line.split_once("  ") else {
            continue;
        };
        expected.insert(name.to_string(), digest.to_string());
    }
    if expected.is_empty() {
        return Err(ParityError::InvalidManifest {
            path: manifest_path.display().to_string(),
            reason: "清单没有任何 sha256 条目".to_string(),
        });
    }
    let files = walk(root)?;
    let mut names: BTreeSet<&String> = files.iter().collect();
    names.extend(expected.keys());
    let mut diffs = Vec::new();
    let mut shared = 0usize;
    for name in names {
        let expected_digest = expected.get(name);
        let actual_has = files.contains(name);
        match (expected_digest, actual_has) {
            (Some(digest), true) => {
                shared = shared.saturating_add(1);
                let bytes = read(root, name)?;
                let actual = if normalize_eol {
                    sha256_hex(&normalize(
                        &bytes,
                        Normalizers {
                            normalize_eol: true,
                        },
                    ))
                } else {
                    sha256_hex(&bytes)
                };
                if &actual != digest {
                    diffs.push(FileDiff {
                        path: name.clone(),
                        kind: DiffKind::Changed,
                        reference_sha256: Some(digest.clone()),
                        actual_sha256: Some(actual),
                    });
                }
            }
            (Some(digest), false) => diffs.push(FileDiff {
                path: name.clone(),
                kind: DiffKind::Missing,
                reference_sha256: Some(digest.clone()),
                actual_sha256: None,
            }),
            (None, true) => {
                let bytes = read(root, name)?;
                diffs.push(FileDiff {
                    path: name.clone(),
                    kind: DiffKind::Extra,
                    reference_sha256: None,
                    actual_sha256: Some(sha256_hex(&bytes)),
                });
            }
            (None, false) => {}
        }
    }
    Ok(ParityReport {
        reference: PathBuf::from("<manifest>"),
        actual: root.to_path_buf(),
        shared,
        diffs,
    })
}

/// Lowercase sha256 hex digest.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let bytes: &[u8] = digest.as_ref();
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        out.push(nibble(byte >> 4));
        out.push(nibble(byte & 0x0f));
    }
    out
}

fn nibble(value: u8) -> char {
    match value {
        0..=9 => char::from(b'0'.saturating_add(value)),
        _ => char::from(b'a'.saturating_add(value.saturating_sub(10))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(path, content).expect("write");
    }

    #[test]
    fn manifest_lists_sorted_digests() {
        let dir = tempfile::tempdir().expect("dir");
        write(&dir.path().join("b.md"), "b");
        write(&dir.path().join("a/x.md"), "x");
        let text = manifest(dir.path()).expect("manifest");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let first = lines.first().expect("first manifest line");
        let second = lines.get(1).expect("second manifest line");
        assert!(first.ends_with("  a/x.md"));
        assert!(second.ends_with("  b.md"));
        assert_eq!(
            first.split("  ").next().expect("digest prefix").len(),
            64
        );
    }

    #[test]
    fn manifest_check_reports_changed_missing_and_extra() {
        let dir = tempfile::tempdir().expect("dir");
        write(&dir.path().join("a.md"), "one");
        let text = manifest(dir.path()).expect("manifest");
        write(&dir.path().join("a.md"), "two");
        write(&dir.path().join("extra.md"), "x");
        let report = compare_with_manifest(&text, dir.path()).expect("compare");
        // (missing, extra, changed, accepted)
        assert_eq!(report.counts(), (0, 1, 1, 0));
        assert!(!report.is_clean());

        let text = manifest(dir.path()).expect("manifest");
        let report = compare_with_manifest(&text, dir.path()).expect("compare");
        assert!(report.is_clean());
        assert_eq!(report.shared, 2);
    }

    #[test]
    fn manifest_check_ignores_comments_and_blank_lines() {
        let dir = tempfile::tempdir().expect("dir");
        write(&dir.path().join("a.md"), "one");
        let text = format!(
            "# generator: test\n\n{}",
            manifest(dir.path()).expect("manifest")
        );
        let report = compare_with_manifest(&text, dir.path()).expect("compare");
        assert!(report.is_clean());
    }

    #[test]
    fn identical_trees_are_clean() {
        let a = tempfile::tempdir().expect("a");
        let b = tempfile::tempdir().expect("b");
        write(&a.path().join("content/x.md"), "x");
        write(&b.path().join("content/x.md"), "x");
        let report = compare_trees(a.path(), b.path(), &Normalizers::default()).expect("compare");
        assert!(report.is_clean());
        assert_eq!(report.shared, 1);
        assert_eq!(
            report.summary(),
            "parity: 1 shared, 0 missing, 0 extra, 0 changed, 0 accepted"
        );
    }

    #[test]
    fn reports_missing_extra_and_changed() {
        let a = tempfile::tempdir().expect("a");
        let b = tempfile::tempdir().expect("b");
        write(&a.path().join("only-ref.md"), "x");
        write(&b.path().join("only-actual.md"), "y");
        write(&a.path().join("changed.md"), "1");
        write(&b.path().join("changed.md"), "2");
        let report = compare_trees(a.path(), b.path(), &Normalizers::default()).expect("compare");
        assert!(!report.is_clean());
        assert_eq!(report.counts(), (1, 1, 1, 0));
        assert_eq!(report.unexpected().count(), 3);
    }

    #[test]
    fn accepts_a_different_base_url_only() {
        let a = tempfile::tempdir().expect("a");
        let b = tempfile::tempdir().expect("b");
        write(
            &a.path().join("zola.toml"),
            "# header\nbase_url = \"https://a\"\ntitle = \"t\"\n",
        );
        write(
            &b.path().join("zola.toml"),
            "# header\nbase_url = \"https://b\"\ntitle = \"t\"\n",
        );
        let report = compare_trees(a.path(), b.path(), &Normalizers::default()).expect("compare");
        assert!(report.is_clean());
        assert_eq!(report.counts(), (0, 0, 0, 1));
    }

    #[test]
    fn other_zola_toml_changes_are_still_reported() {
        let a = tempfile::tempdir().expect("a");
        let b = tempfile::tempdir().expect("b");
        write(
            &a.path().join("zola.toml"),
            "base_url = \"x\"\ntitle = \"a\"\n",
        );
        write(
            &b.path().join("zola.toml"),
            "base_url = \"y\"\ntitle = \"b\"\n",
        );
        let report = compare_trees(a.path(), b.path(), &Normalizers::default()).expect("compare");
        assert!(!report.is_clean());
    }

    #[test]
    fn normalized_manifest_matches_an_lf_tree() {
        let crlf = tempfile::tempdir().expect("crlf");
        let lf = tempfile::tempdir().expect("lf");
        write(&crlf.path().join("x.md"), "a\r\nb\r\n");
        write(&lf.path().join("x.md"), "a\nb\n");
        let raw = manifest(crlf.path()).expect("raw manifest");
        let raw_dir = tempfile::tempdir().expect("raw dir");
        let raw_path = raw_dir.path().join("manifest.sha256");
        fs::write(&raw_path, &raw).expect("write manifest");
        let report =
            check_manifest_with_normalizers(&raw_path, lf.path(), true).expect("check raw");
        assert!(!report.is_clean(), "CRLF hash must not match LF bytes");

        let normalized = manifest_with_normalizers(crlf.path(), true).expect("normalized");
        let norm_dir = tempfile::tempdir().expect("norm dir");
        let norm_path = norm_dir.path().join("manifest.sha256");
        fs::write(&norm_path, &normalized).expect("write manifest");
        let report =
            check_manifest_with_normalizers(&norm_path, lf.path(), true).expect("check norm");
        assert!(report.is_clean());
    }

    #[test]
    fn normalizes_line_endings_when_asked() {
        let a = tempfile::tempdir().expect("a");
        let b = tempfile::tempdir().expect("b");
        write(&a.path().join("x.md"), "a\r\nb\r\n");
        write(&b.path().join("x.md"), "a\nb\n");
        let report = compare_trees(a.path(), b.path(), &Normalizers::default()).expect("compare");
        assert!(!report.is_clean());
        let report = compare_trees(
            a.path(),
            b.path(),
            &Normalizers {
                normalize_eol: true,
            },
        )
        .expect("compare");
        assert!(report.is_clean());
        assert_eq!(
            report.diffs.first().map(|diff| diff.kind),
            Some(DiffKind::Accepted(DiffCode::LineEndings))
        );
    }

    #[test]
    fn skips_public_and_scratch_directories() {
        let a = tempfile::tempdir().expect("a");
        let b = tempfile::tempdir().expect("b");
        write(&a.path().join("public/index.html"), "x");
        write(&a.path().join(".build/x.md"), "x");
        let report = compare_trees(a.path(), b.path(), &Normalizers::default()).expect("compare");
        assert_eq!(report.shared, 0);
        assert!(report.is_clean());
    }

    #[test]
    fn hashes_match_known_digests() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
