#![forbid(unsafe_code)]

//! JavaScript-compatible JSON and TOML string emitting.
//!
//! The reference implementation (`bin/build-multidoc-demo.ts`) builds its
//! `zola.toml`, `toc.json` and front-matter values with `JSON.stringify`, so
//! every string in the generated site is escaped by the JavaScript rules, not
//! by the TOML or `serde_json` rules:
//!
//! * `0x08`/`0x0c` become the short escapes `\b`/`\f`, not `\u0008`/`\u000c`;
//! * other control characters below `0x20` become lowercase `\u00xx`;
//! * `0x7f` (DEL) is *not* escaped;
//! * everything else, including CJK and emoji, is written verbatim.
//!
//! `JSON.stringify` output is a valid TOML basic string (every escape it
//! produces is a TOML escape), which is why the same function can fill both
//! files. Byte-level parity with the TS pipeline depends on these details, so
//! they are implemented here once and unit-tested explicitly.
//!
//! The pretty printer reproduces `JSON.stringify(value, null, 2)` with a
//! trailing newline: two-space indentation, `[]`/`{}` for empty containers,
//! and insertion order for object keys (never sorted).

use std::fmt::Write as _;

/// A JSON value that keeps object keys in insertion order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Json {
    /// A JSON boolean (`true` / `false`).
    Bool(bool),
    /// A pre-rendered number; the emitter never re-formats it.
    Number(String),
    /// A JSON string, escaped with JavaScript rules on output.
    String(String),
    /// A JSON array in element order.
    Array(Vec<Json>),
    /// Object entries in insertion order; duplicate keys are the caller's bug.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// Build a string value.
    pub fn string(value: impl Into<String>) -> Self {
        Json::String(value.into())
    }

    /// Build an integer value.
    #[must_use]
    pub fn number(value: i64) -> Self {
        Json::Number(value.to_string())
    }

    /// Build an object from ordered pairs.
    #[must_use]
    pub fn object(entries: Vec<(&str, Json)>) -> Self {
        Json::Object(
            entries
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect(),
        )
    }

    /// Render `JSON.stringify(self, null, 2)` plus a trailing newline.
    #[must_use]
    pub fn to_pretty(&self) -> String {
        let mut out = String::new();
        self.write_pretty(&mut out, 0);
        out.push('\n');
        out
    }

    /// Render `JSON.stringify(self)` without indentation.
    #[must_use]
    pub fn to_compact(&self) -> String {
        let mut out = String::new();
        self.write_compact(&mut out);
        out
    }

    fn write_pretty(&self, out: &mut String, depth: usize) {
        match self {
            Json::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Json::Number(value) => out.push_str(value),
            Json::String(value) => out.push_str(&escape_json_string(value)),
            Json::Array(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push_str("[\n");
                let last = items.len().saturating_sub(1);
                for (index, item) in items.iter().enumerate() {
                    indent(out, depth.saturating_add(1));
                    item.write_pretty(out, depth.saturating_add(1));
                    if index < last {
                        out.push(',');
                    }
                    out.push('\n');
                }
                indent(out, depth);
                out.push(']');
            }
            Json::Object(entries) => {
                if entries.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push_str("{\n");
                let last = entries.len().saturating_sub(1);
                for (index, (key, value)) in entries.iter().enumerate() {
                    indent(out, depth.saturating_add(1));
                    out.push_str(&escape_json_string(key));
                    out.push_str(": ");
                    value.write_pretty(out, depth.saturating_add(1));
                    if index < last {
                        out.push(',');
                    }
                    out.push('\n');
                }
                indent(out, depth);
                out.push('}');
            }
        }
    }

    fn write_compact(&self, out: &mut String) {
        match self {
            Json::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Json::Number(value) => out.push_str(value),
            Json::String(value) => out.push_str(&escape_json_string(value)),
            Json::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.write_compact(out);
                }
                out.push(']');
            }
            Json::Object(entries) => {
                out.push('{');
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push_str(&escape_json_string(key));
                    out.push(':');
                    value.write_compact(out);
                }
                out.push('}');
            }
        }
    }
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

/// Escape a string exactly like `JSON.stringify(value)`.
///
/// The result includes the surrounding double quotes, so callers can push it
/// straight into JSON or a TOML basic string.
#[must_use]
pub fn escape_json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len().saturating_add(2));
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character
                if u32::from(character) < 0x20 || (0x7f..=0x9f).contains(&u32::from(character)) =>
            {
                let code = u32::from(character);
                let _ = write!(&mut out, "\\u{code:04x}");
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
    fn escapes_quotes_and_backslashes() {
        assert_eq!(escape_json_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
    }

    #[test]
    fn uses_javascript_short_escapes_for_control_characters() {
        assert_eq!(
            escape_json_string("\u{8}\u{c}\n\r\t"),
            "\"\\b\\f\\n\\r\\t\""
        );
    }

    #[test]
    fn uses_lowercase_unicode_escapes_for_other_controls() {
        assert_eq!(escape_json_string("\u{1}\u{1f}"), "\"\\u0001\\u001f\"");
    }

    #[test]
    fn escapes_del_and_keeps_cjk_and_emoji_verbatim() {
        // DEL is a C0/C1 boundary control character and must be escaped like
        // the other controls; CJK and emoji stay raw UTF-8.
        assert_eq!(escape_json_string("\u{7f}中文🎉"), "\"\\u007f中文🎉\"");
    }

    #[test]
    fn escapes_c1_controls_as_unicode() {
        assert_eq!(
            escape_json_string("\u{80}\u{85}\u{9f}"),
            "\"\\u0080\\u0085\\u009f\""
        );
    }

    #[test]
    fn pretty_prints_with_two_spaces_and_trailing_newline() {
        let value = Json::object(vec![
            ("groups", Json::Array(vec![])),
            ("title", Json::string("书")),
        ]);
        assert_eq!(
            value.to_pretty(),
            "{\n  \"groups\": [],\n  \"title\": \"书\"\n}\n"
        );
    }

    #[test]
    fn pretty_prints_nested_arrays() {
        let value = Json::Array(vec![
            Json::number(1),
            Json::Array(vec![Json::Bool(true), Json::Bool(false)]),
        ]);
        assert_eq!(
            value.to_pretty(),
            "[\n  1,\n  [\n    true,\n    false\n  ]\n]\n"
        );
    }

    #[test]
    fn compact_prints_without_spaces() {
        let value = Json::object(vec![("a", Json::Array(vec![Json::number(1)]))]);
        assert_eq!(value.to_compact(), "{\"a\":[1]}");
    }
}
