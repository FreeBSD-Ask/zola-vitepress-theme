#![forbid(unsafe_code)]

//! Stable diagnostics for the `GitBook` importer.
//!
//! Codes are frozen by `docs/contracts/gitbook.md`; the CLI turns `error`
//! diagnostics into exit code 1 and path/scheme safety errors into exit
//! code 3.

use std::fmt;

use serde_json::to_string;

/// Severity of a diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Content or contract error.
    Error,
    /// Non-fatal issue; the build may still succeed.
    Warning,
}

impl Severity {
    /// Lowercase name used in both text and JSON output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One diagnostic tied to a SUMMARY.md line (or a page, in later stages).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Stable code such as `GB001`.
    pub code: String,
    /// Whether the diagnostic blocks the build (`Error`) or only informs
    /// (`Warning`).
    pub severity: Severity,
    /// Path shown to the user, normally the SUMMARY.md path.
    pub path: String,
    /// One-based line number when the diagnostic comes from a source line.
    pub line: Option<usize>,
    /// Human-readable Chinese message.
    pub message: String,
}

impl Diagnostic {
    /// Construct a diagnostic.
    pub fn new(
        code: impl Into<String>,
        severity: Severity,
        path: impl Into<String>,
        line: Option<usize>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            severity,
            path: path.into(),
            line,
            message: message.into(),
        }
    }

    /// Construct an error diagnostic.
    pub fn error(
        code: impl Into<String>,
        path: impl Into<String>,
        line: Option<usize>,
        message: impl Into<String>,
    ) -> Self {
        Self::new(code, Severity::Error, path, line, message)
    }

    /// Construct a warning diagnostic.
    pub fn warning(
        code: impl Into<String>,
        path: impl Into<String>,
        line: Option<usize>,
        message: impl Into<String>,
    ) -> Self {
        Self::new(code, Severity::Warning, path, line, message)
    }

    /// Downgrade the unsafe-scheme (`GB002`) diagnostics to warnings.
    ///
    /// `build` replaces dangerous links with `#` (or drops them) and keeps
    /// converting, so the book still gets the diagnostic without an error
    /// exit; `nav` stays strict because it only validates.
    pub fn downgrade_unsafe_scheme(diagnostics: &mut [Diagnostic]) {
        for diagnostic in diagnostics {
            if diagnostic.code == "GB002" && diagnostic.is_error() {
                diagnostic.severity = Severity::Warning;
            }
        }
    }

    /// Whether this diagnostic has [`Severity::Error`].
    #[must_use]
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// Default line-oriented form: `CODE severity path:line message`.
    #[must_use]
    pub fn to_text_line(&self) -> String {
        match self.line {
            Some(line) => format!(
                "{} {} {}:{} {}",
                self.code, self.severity, self.path, line, self.message
            ),
            None => format!(
                "{} {} {} {}",
                self.code, self.severity, self.path, self.message
            ),
        }
    }

    /// JSON Lines form. Field order follows the contract example:
    /// `code`, `severity`, `path`, `line`, `message`.
    #[must_use]
    pub fn to_json_line(&self) -> String {
        let mut out = String::from("{\"code\":");
        out.push_str(&quote(&self.code));
        out.push_str(",\"severity\":");
        out.push_str(&quote(self.severity.as_str()));
        out.push_str(",\"path\":");
        out.push_str(&quote(&self.path));
        if let Some(line) = self.line {
            out.push_str(",\"line\":");
            out.push_str(&line.to_string());
        }
        out.push_str(",\"message\":");
        out.push_str(&quote(&self.message));
        out.push('}');
        out
    }
}

fn quote(value: &str) -> String {
    // Serializing a `&str` to JSON cannot fail; the empty-string fallback is
    // unreachable and only keeps this formatting helper panic-free.
    match to_string(value) {
        Ok(quoted) => quoted,
        Err(_) => String::from("\"\""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_line_without_line_number() {
        let diagnostic = Diagnostic::error("GB005", "SUMMARY.md", None, "缺失文件");
        assert_eq!(diagnostic.to_text_line(), "GB005 error SUMMARY.md 缺失文件");
    }

    #[test]
    fn text_line_with_line_number() {
        let diagnostic = Diagnostic::warning("GB009", "SUMMARY.md", Some(7), "分隔线");
        assert_eq!(
            diagnostic.to_text_line(),
            "GB009 warning SUMMARY.md:7 分隔线"
        );
    }

    #[test]
    fn json_line_has_contract_field_order() {
        let diagnostic = Diagnostic::error("GB002", "SUMMARY.md", Some(3), "危险 scheme");
        assert_eq!(
            diagnostic.to_json_line(),
            r#"{"code":"GB002","severity":"error","path":"SUMMARY.md","line":3,"message":"危险 scheme"}"#
        );
    }

    #[test]
    fn json_line_omits_missing_line() {
        let diagnostic = Diagnostic::error("GB005", "SUMMARY.md", None, "x");
        assert_eq!(
            diagnostic.to_json_line(),
            r#"{"code":"GB005","severity":"error","path":"SUMMARY.md","message":"x"}"#
        );
    }
}
