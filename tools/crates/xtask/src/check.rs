//! `--check` 的共用逻辑：陈旧判定与差异摘要。
//!
//! 语义统一为"只读不写"：`--check` 只比较、只打印，绝不落盘。

use std::fmt;

use crate::integrity::sha256_short;

/// 一处产物的差异摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Diff {
    /// 相对仓库根目录的路径（`/` 分隔）。
    pub path: String,
    /// 期望内容的 sha256 前 12 位。
    pub expected: String,
    /// 实际内容的 sha256 前 12 位；文件不存在时为 `None`。
    pub actual: Option<String>,
}

impl fmt::Display for Diff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.actual {
            Some(actual) => write!(
                f,
                "stale: {} (expected sha256={}, actual sha256={})",
                self.path, self.expected, actual
            ),
            None => write!(
                f,
                "stale: {} (expected sha256={}, actual <missing>)",
                self.path, self.expected
            ),
        }
    }
}

/// 内容不一致（或文件缺失）时返回差异摘要。
pub(crate) fn diff_if_stale(path: &str, expected: &[u8], actual: Option<&[u8]>) -> Option<Diff> {
    match actual {
        Some(actual) if actual == expected => None,
        Some(actual) => Some(Diff {
            path: path.to_string(),
            expected: sha256_short(expected),
            actual: Some(sha256_short(actual)),
        }),
        None => Some(Diff {
            path: path.to_string(),
            expected: sha256_short(expected),
            actual: None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_content_is_not_stale() {
        assert!(diff_if_stale("a.scss", b"same", Some(b"same")).is_none());
    }

    #[test]
    fn different_content_is_stale() {
        let diff = diff_if_stale("a.scss", b"new", Some(b"old")).expect("应判定为陈旧");
        assert_eq!(diff.path, "a.scss");
        assert_eq!(diff.expected.len(), 12);
        assert_eq!(diff.actual.as_deref().map(str::len), Some(12));
        let rendered = diff.to_string();
        assert!(
            rendered.starts_with("stale: a.scss (expected sha256="),
            "{rendered}"
        );
        assert!(rendered.contains("actual sha256="), "{rendered}");
    }

    #[test]
    fn missing_file_is_stale() {
        let diff = diff_if_stale("a.scss", b"new", None).expect("缺失应判定为陈旧");
        assert!(diff.to_string().contains("actual <missing>"));
    }

    #[test]
    fn diff_is_deterministic() {
        let first = diff_if_stale("a.scss", b"new", Some(b"old"));
        let second = diff_if_stale("a.scss", b"new", Some(b"old"));
        assert_eq!(first, second);
        assert_eq!(
            first.map(|diff| diff.to_string()),
            second.map(|diff| diff.to_string())
        );
    }
}
