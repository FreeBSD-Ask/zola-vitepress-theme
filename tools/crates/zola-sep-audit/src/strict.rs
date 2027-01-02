//! `--strict` 才启用的规范规则。
//!
//! 这三条都是**已实测的真实缺陷**（当前产物 9/9 页命中前两条），默认关闭是因为
//! 修复要先改模板；CI 打开它们的时机由 P5 的编排决定。它们与默认规则一样以 error
//! 计：命中即计入失败项、退出码 1。

use std::sync::LazyLock;

use regex::Regex;

use crate::lines::LineIndex;
use crate::report::{Issue, rule};

/// `<html … class="" …>`（大小写不敏感；`class` 前必须有空白，避免命中 `data-class`）。
static EMPTY_CLASS_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"(?i)<html[^>]*?\sclass\s*=\s*(?:""|'')"#).ok());

/// 对单个页面执行 strict 规则，返回命中的问题。
pub(crate) fn check(label: &str, html: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    let lines = LineIndex::new(html);

    if let Some(issue) = check_doctype_first(label, html) {
        issues.push(issue);
    }
    if let Some(issue) = check_empty_class(label, html, &lines) {
        issues.push(issue);
    }
    if let Some(issue) = check_line_endings(label, html, &lines) {
        issues.push(issue);
    }
    issues
}

/// `<!DOCTYPE` 之前出现任何字符（含空白/CRLF）都算缺陷。
fn check_doctype_first(label: &str, html: &str) -> Option<Issue> {
    let lower = html.to_ascii_lowercase();
    let Some(index) = lower.find("<!doctype") else {
        return Some(Issue::new(
            rule::STRICT_DOCTYPE_FIRST,
            label,
            Some(1),
            "缺少 <!DOCTYPE 声明",
        ));
    };
    if index == 0 {
        return None;
    }
    let prefix = html.get(..index).unwrap_or("");
    let escaped = escape_prefix(prefix);
    Some(Issue::new(
        rule::STRICT_DOCTYPE_FIRST,
        label,
        Some(1),
        format!(
            "<!DOCTYPE 前存在 {} 个字符：{escaped}",
            prefix.chars().count()
        ),
    ))
}

/// `<html class="">` 是空属性，不利于样式钩子与校验。
fn check_empty_class(label: &str, html: &str, lines: &LineIndex) -> Option<Issue> {
    let found = EMPTY_CLASS_RE.as_ref()?.find(html)?;
    Some(Issue::new(
        rule::STRICT_EMPTY_CLASS,
        label,
        Some(lines.line_of(found.start())),
        "<html> 的 class 属性为空字符串",
    ))
}

/// 产物含 CRLF 行尾（线上部署为 LF，本地 Windows 检出/生成为 CRLF）。
fn check_line_endings(label: &str, html: &str, lines: &LineIndex) -> Option<Issue> {
    let first = html.find("\r\n")?;
    let count = html.matches("\r\n").count();
    Some(Issue::new(
        rule::STRICT_LINE_ENDINGS,
        label,
        Some(lines.line_of(first)),
        format!("含 CRLF 行尾（共 {count} 处），线上应为 LF"),
    ))
}

/// 只把前缀里最容易看懂的字符显示出来：CR/LF 转义，其余原样，超长截断。
fn escape_prefix(prefix: &str) -> String {
    const LIMIT: usize = 24;
    let mut out = String::new();
    for (index, character) in prefix.chars().enumerate() {
        if index >= LIMIT {
            out.push('…');
            break;
        }
        match character {
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 夹具 1：DOCTYPE 前有 CRLF 前缀（正是当前产物的形态）。
    const WITH_PREFIX: &str = "\r\n\r\n\r\n<!DOCTYPE html>\r\n<html class=\"\">\r\n</html>\r\n";

    /// 夹具 2：规范形态，不应命中任何 strict 规则。
    const CLEAN: &str = "<!DOCTYPE html>\n<html lang=\"zh\">\n</html>\n";

    #[test]
    fn clean_page_passes_all_strict_rules() {
        assert!(
            check("index.html", CLEAN).is_empty(),
            "干净夹具不应命中 strict 规则"
        );
    }

    #[test]
    fn doctype_prefix_is_reported() {
        let issues = check("index.html", WITH_PREFIX);
        let issue = issues
            .iter()
            .find(|issue| issue.rule == rule::STRICT_DOCTYPE_FIRST)
            .expect("应命中 doctype-first");
        assert_eq!(issue.line, Some(1));
        // 3 个 CRLF = 6 个字符。
        assert!(issue.detail.contains("6 个字符"), "{}", issue.detail);
        assert!(issue.detail.contains("\\r\\n"), "{}", issue.detail);
    }

    #[test]
    fn missing_doctype_is_reported() {
        let issues = check("index.html", "<html></html>");
        let issue = issues
            .iter()
            .find(|issue| issue.rule == rule::STRICT_DOCTYPE_FIRST)
            .expect("缺少 DOCTYPE 也要报");
        assert!(issue.detail.contains("缺少"));
    }

    #[test]
    fn empty_class_is_reported() {
        let issues = check("index.html", CLEAN);
        // 干净夹具里没有 class=""。
        assert!(
            !issues
                .iter()
                .any(|issue| issue.rule == rule::STRICT_EMPTY_CLASS)
        );

        let page = "<!DOCTYPE html>\n<html dir=\"ltr\" class=\"\">\n</html>\n";
        let issues = check("index.html", page);
        let issue = issues
            .iter()
            .find(|issue| issue.rule == rule::STRICT_EMPTY_CLASS)
            .expect("应命中 no-empty-class");
        assert_eq!(issue.line, Some(2));

        // 单引号形式同样命中。
        assert!(
            check("index.html", "<html class=''>x</html>")
                .iter()
                .any(|issue| issue.rule == rule::STRICT_EMPTY_CLASS)
        );
        // 非空 class 不命中；`data-class` 也不命中。
        assert!(
            !check("index.html", "<html class=\"main\">x</html>")
                .iter()
                .any(|issue| issue.rule == rule::STRICT_EMPTY_CLASS)
        );
        assert!(
            !check("index.html", "<html data-class=\"\">x</html>")
                .iter()
                .any(|issue| issue.rule == rule::STRICT_EMPTY_CLASS)
        );
    }

    #[test]
    fn crlf_line_endings_are_reported() {
        let issues = check("index.html", WITH_PREFIX);
        let issue = issues
            .iter()
            .find(|issue| issue.rule == rule::STRICT_LINE_ENDINGS)
            .expect("应命中 line-endings");
        assert!(issue.detail.contains("CRLF"), "{}", issue.detail);
        assert!(
            issue
                .detail
                .contains(&format!("{} 处", WITH_PREFIX.matches("\r\n").count()))
        );

        // 纯 LF 不命中。
        assert!(
            !check("index.html", CLEAN)
                .iter()
                .any(|issue| issue.rule == rule::STRICT_LINE_ENDINGS)
        );
    }

    #[test]
    fn issues_are_deterministic() {
        let first = check("index.html", WITH_PREFIX);
        let second = check("index.html", WITH_PREFIX);
        assert_eq!(first, second);
        assert_eq!(first.len(), 3, "前缀 + 空 class + CRLF 各一条");
    }

    #[test]
    fn prefix_escaping_truncates_long_runs() {
        let long = "x".repeat(40);
        let escaped = escape_prefix(&long);
        assert!(escaped.ends_with('…'));
        assert_eq!(escaped.chars().count(), 25);
    }
}
