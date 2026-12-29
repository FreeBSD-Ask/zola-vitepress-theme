#![forbid(unsafe_code)]

//! `LANGS.md` parsing for multilingual GitBook books.
//!
//! GitBook lists one directory per language:
//!
//! ```md
//! * [简体中文](zh/)
//! * [English](en/)
//! ```
//!
//! The directory name becomes the Zola language code, the filename suffix for
//! translated content (`page.<lang>.md`) and part of the TOC filename. Only a
//! single safe path segment is accepted; `../`, absolute paths, nested paths
//! and empty segments are rejected instead of normalised.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use regex::Regex;

use crate::diagnostic::Diagnostic;
use crate::parse::strip_inline_markdown;

/// One language directory from `LANGS.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LangSpec {
    /// Zola language code, equal to the directory name without the trailing
    /// slash. Matches `^[A-Za-z0-9][A-Za-z0-9_-]*$`.
    pub code: String,
    /// Display name from the link text (`简体中文`, `English`).
    pub label: String,
}

/// Parse `LANGS.md` into language entries plus non-fatal diagnostics.
///
/// Invalid or duplicate entries are skipped with `GB008`; an empty result
/// means the caller must stop with a usage error. The returned order is the
/// file order, which also defines the default language when `--lang` is not
/// given.
pub fn parse_langs(markdown: &str, diagnostic_path: &str) -> (Vec<LangSpec>, Vec<Diagnostic>) {
    let markdown = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let mut diagnostics = Vec::new();
    let mut languages: Vec<LangSpec> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut in_fence = false;
    let mut fence_marker = ' ';
    let mut fence_len = 0usize;

    for (index, raw_line) in markdown.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);

        if in_fence {
            if is_closing_fence(line, fence_marker, fence_len) {
                in_fence = false;
            }
            continue;
        }
        if let Some((marker, len)) = opening_fence(line) {
            in_fence = true;
            fence_marker = marker;
            fence_len = len;
            continue;
        }
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }

        let Some(captures) = item_regex().captures(line) else {
            diagnostics.push(Diagnostic::warning(
                "GB008",
                diagnostic_path,
                Some(line_no),
                "无法识别的 LANGS 行，已忽略",
            ));
            continue;
        };

        let label = strip_inline_markdown(captures.get(1).map_or("", |value| value.as_str()));
        let raw_dir = captures.get(2).map_or("", |value| value.as_str()).trim();
        let raw_dir = raw_dir.strip_prefix("./").unwrap_or(raw_dir);
        let code = raw_dir.trim_end_matches('/');

        if !is_safe_lang_code(code) {
            diagnostics.push(Diagnostic::warning(
                "GB008",
                diagnostic_path,
                Some(line_no),
                format!(
                    "LANGS 语言目录不合法（必须匹配 ^[A-Za-z0-9][A-Za-z0-9_-]*$ 且不是 . 或 ..）: {raw_dir}"
                ),
            ));
            continue;
        }
        if !seen.insert(code.to_string()) {
            diagnostics.push(Diagnostic::warning(
                "GB008",
                diagnostic_path,
                Some(line_no),
                format!("LANGS 语言目录重复，已跳过: {code}"),
            ));
            continue;
        }

        languages.push(LangSpec {
            code: code.to_string(),
            label: if label.is_empty() {
                code.to_string()
            } else {
                label
            },
        });
    }

    if in_fence {
        diagnostics.push(Diagnostic::warning(
            "GB008",
            diagnostic_path,
            Some(markdown.lines().count().max(1)),
            "LANGS.md 结束时围栏代码块仍未闭合，其后内容已跳过",
        ));
    }

    (languages, diagnostics)
}

/// Whether a `LANGS.md` link target is a single safe directory name.
pub fn is_safe_lang_code(code: &str) -> bool {
    if code.is_empty() || code.len() > 35 {
        return false;
    }
    let mut parts = code.split('-');
    let Some(language) = parts.next() else {
        return false;
    };
    if !(2..=8).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    parts.all(|part| {
        (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

fn item_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*[*+-]\s+\[(.*?)\]\((.+?)\)\s*$").expect("LANGS item regex is valid")
    })
}

fn opening_fence(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let marker = trimmed.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let len = trimmed
        .chars()
        .take_while(|&character| character == marker)
        .count();
    (len >= 3).then_some((marker, len))
}

fn is_closing_fence(line: &str, marker: char, min_len: usize) -> bool {
    let trimmed = line.trim_start();
    let len = trimmed
        .chars()
        .take_while(|&character| character == marker)
        .count();
    len >= min_len && trimmed.chars().skip(len).all(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_language_directories_in_file_order() {
        let (languages, diagnostics) = parse_langs(
            "* [简体中文](zh/)\n* [English](en/)\n* [Deutsch](./de/)\n",
            "LANGS.md",
        );
        assert!(diagnostics.is_empty());
        assert_eq!(languages.len(), 3);
        assert_eq!(languages[0].code, "zh");
        assert_eq!(languages[0].label, "简体中文");
        assert_eq!(languages[1].code, "en");
        assert_eq!(languages[2].code, "de");
    }

    #[test]
    fn rejects_unsafe_and_nested_directories() {
        let (languages, diagnostics) = parse_langs(
            "* [A](../zh/)\n* [B](/abs/)\n* [C](zh/guide/)\n* [D](.)\n* [E](..)\n* [F](zh old/)\n",
            "LANGS.md",
        );
        assert!(languages.is_empty());
        assert_eq!(diagnostics.len(), 6);
        assert!(diagnostics.iter().all(|item| item.code == "GB008"));
    }

    #[test]
    fn skips_duplicates_and_external_targets() {
        let (languages, diagnostics) = parse_langs(
            "* [中文](zh/)\n* [Again](zh/)\n* [Web](https://example.com/)\n",
            "LANGS.md",
        );
        assert_eq!(languages.len(), 1);
        assert_eq!(languages[0].code, "zh");
        assert_eq!(diagnostics.len(), 2);
        assert!(diagnostics.iter().all(|item| item.code == "GB008"));
    }

    #[test]
    fn empty_labels_fall_back_to_the_code() {
        let (languages, diagnostics) = parse_langs("* [](en/)\n", "LANGS.md");
        assert!(diagnostics.is_empty());
        assert_eq!(languages[0].label, "en");
    }

    #[test]
    fn fenced_blocks_and_headings_are_ignored() {
        let (languages, diagnostics) = parse_langs(
            "# Languages\n\n```md\n* [Fake](xx/)\n```\n\n* [中文](zh/)\n",
            "LANGS.md",
        );
        assert!(diagnostics.is_empty());
        assert_eq!(languages.len(), 1);
        assert_eq!(languages[0].code, "zh");
    }

    #[test]
    fn language_codes_are_validated() {
        for code in ["zh", "en-US", "zh-Hans-CN", "pt-BR", "es-419"] {
            assert!(is_safe_lang_code(code), "{code} should be safe");
        }
        for code in [
            "", ".", "..", "../zh", "zh/en", "zh old", "-zh", "_zh", "zh\\en", "pt_BR", "0", "123",
            "a-b_c", "zh-", "zh--CN", "x",
        ] {
            assert!(!is_safe_lang_code(code), "{code} should be rejected");
        }
    }
}
