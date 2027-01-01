//! CSS 审计：`url(...)` 与 `@import` 引用。
//!
//! ## 手写扫描器而不是 `url\(...\)` 正则
//!
//! TS 版用两条正则。正则无法区分"注释里的 url"与"字符串里的 )"，于是
//!
//! * `/* url(a.png) */` 这种注释掉的引用会被误报；
//! * `url("a\)b.png")` 这种带转义括号的文件名会被截断。
//!
//! 这里改成按 CSS 词法逐字符扫描：跳过注释、正确处理引号与反斜杠转义，
//! 因此在**合法 CSS** 上得到的引用集合与 TS 一致，而对上面两类畸形/注释内容
//! 给出正确答案（更少的假阳性，不做假阴性）。

use crate::report::rule;
use url::Url;

/// 一条 CSS 引用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CssRef {
    /// 引用值（去掉外层引号，保留内部转义原文，与 TS 的捕获结果一致）。
    pub value: String,
    /// 在文件里的字节偏移，用于行号。
    pub offset: usize,
    /// 是否来自 `@import`（用于日志区分）。
    pub from_import: bool,
}

/// 读取指定偏移的字节；越界返回 `None`。
fn byte_at(bytes: &[u8], index: usize) -> Option<u8> {
    bytes.get(index).copied()
}

/// 扫描 CSS，按出现顺序返回所有引用。
pub(crate) fn scan(css: &str) -> Vec<CssRef> {
    let bytes = css.as_bytes();
    let mut refs = Vec::new();
    let mut index = 0usize;
    while let Some(byte) = byte_at(bytes, index) {
        // 注释：整段跳过（TS 的正则会误报注释里的 url）。
        if byte == b'/' && byte_at(bytes, index.saturating_add(1)) == Some(b'*') {
            index = skip_comment(bytes, index.saturating_add(2));
            continue;
        }
        // 字符串：整体跳过，避免把字符串里的 `url(` 当成函数。
        if byte == b'"' || byte == b'\'' {
            index = skip_string(bytes, index).unwrap_or(bytes.len());
            continue;
        }
        if matches_identifier(bytes, index, b"url")
            && byte_at(bytes, index.saturating_add(3)) == Some(b'(')
            && let Some((value, end)) = parse_url_function(bytes, index.saturating_add(4))
        {
            refs.push(CssRef {
                value,
                offset: index,
                from_import: false,
            });
            index = end;
            continue;
        }
        if matches_identifier(bytes, index, b"@import")
            && let Some((value, end, offset)) = parse_import(bytes, index.saturating_add(7))
        {
            refs.push(CssRef {
                value,
                offset,
                from_import: true,
            });
            index = end;
            continue;
        }
        index = index.saturating_add(1);
    }
    refs
}

fn matches_identifier(bytes: &[u8], index: usize, keyword: &[u8]) -> bool {
    // CSS 函数名与 at-rule 名不区分 ASCII 大小写（URL()、@IMPORT 均合法）。
    let Some(end) = index.checked_add(keyword.len()) else {
        return false;
    };
    let Some(window) = bytes.get(index..end) else {
        return false;
    };
    if !window
        .iter()
        .zip(keyword)
        .all(|(actual, expected)| actual.eq_ignore_ascii_case(expected))
    {
        return false;
    }
    // 前面不能紧贴标识符字符，否则是 `myurl(` / `@media@import` 之类。
    if index > 0 {
        let Some(previous) = index.checked_sub(1).and_then(|at| byte_at(bytes, at)) else {
            return false;
        };
        if previous.is_ascii_alphanumeric() || previous == b'-' || previous == b'_' {
            return false;
        }
    }
    true
}

/// 从 `/*` 之后开始，跳到注释结束；未闭合时返回文本末尾。
fn skip_comment(bytes: &[u8], mut index: usize) -> usize {
    while let Some(byte) = byte_at(bytes, index) {
        if byte == b'*' && byte_at(bytes, index.saturating_add(1)) == Some(b'/') {
            return index.saturating_add(2);
        }
        index = index.saturating_add(1);
    }
    bytes.len()
}

/// 跳过一段字符串，返回结束引号之后的位置。
fn skip_string(bytes: &[u8], index: usize) -> Option<usize> {
    let quote = byte_at(bytes, index)?;
    let mut cursor = index.checked_add(1)?;
    while let Some(byte) = byte_at(bytes, cursor) {
        match byte {
            b'\\' => cursor = cursor.saturating_add(2),
            byte if byte == quote => return Some(cursor.saturating_add(1)),
            _ => cursor = cursor.saturating_add(1),
        }
    }
    None
}

/// 解析 `url(` 之后的部分，返回 `(值, 结束位置)`。
fn parse_url_function(bytes: &[u8], index: usize) -> Option<(String, usize)> {
    let index = skip_ascii_space(bytes, index);
    let byte = byte_at(bytes, index)?;
    if byte == b'"' || byte == b'\'' {
        let quote = byte;
        let start = index.checked_add(1)?;
        let mut cursor = start;
        while let Some(byte) = byte_at(bytes, cursor) {
            match byte {
                b'\\' => cursor = cursor.saturating_add(2),
                byte if byte == quote => {
                    let value = String::from_utf8_lossy(bytes.get(start..cursor).unwrap_or(&[]))
                        .into_owned();
                    let mut after = skip_ascii_space(bytes, cursor.saturating_add(1));
                    if byte_at(bytes, after) == Some(b')') {
                        after = after.saturating_add(1);
                    }
                    return Some((value, after));
                }
                _ => cursor = cursor.saturating_add(1),
            }
        }
        return None;
    }
    // 未加引号：读到未转义的 `)` 为止；反斜杠转义（如 `url(a\)b.png)`）按
    // CSS 规则去掉反斜杠、保留被转义字符本身。
    let mut cursor = index;
    let mut value_bytes: Vec<u8> = Vec::new();
    while let Some(byte) = byte_at(bytes, cursor) {
        if byte == b')' {
            break;
        }
        if byte == b'\\' {
            if let Some(next) = byte_at(bytes, cursor.saturating_add(1)) {
                value_bytes.push(next);
                cursor = cursor.saturating_add(2);
                continue;
            }
            cursor = cursor.saturating_add(1);
            continue;
        }
        if byte == b'"' || byte == b'\'' {
            // 未加引号的 url 里出现未转义引号不是合法 CSS，放弃这次匹配。
            return None;
        }
        value_bytes.push(byte);
        cursor = cursor.saturating_add(1);
    }
    let raw = String::from_utf8_lossy(&value_bytes).into_owned();
    let value = trim_ascii(&raw);
    let end = if cursor < bytes.len() {
        cursor.saturating_add(1)
    } else {
        cursor
    };
    Some((value, end))
}

/// 解析 `@import` 之后的字符串形式引用，返回 `(值, 结束位置, 偏移)`。
fn parse_import(bytes: &[u8], index: usize) -> Option<(String, usize, usize)> {
    let index = skip_ascii_space(bytes, index);
    let quote = byte_at(bytes, index)?;
    if quote != b'"' && quote != b'\'' {
        // `@import url(...)` 由 url() 分支处理（TS 的 @import 正则也只认字符串）。
        return None;
    }
    let start = index.checked_add(1)?;
    let mut cursor = start;
    while let Some(byte) = byte_at(bytes, cursor) {
        match byte {
            b'\\' => cursor = cursor.saturating_add(2),
            byte if byte == quote => {
                let value =
                    String::from_utf8_lossy(bytes.get(start..cursor).unwrap_or(&[])).into_owned();
                return Some((value, cursor.saturating_add(1), index));
            }
            _ => cursor = cursor.saturating_add(1),
        }
    }
    None
}

fn skip_ascii_space(bytes: &[u8], mut index: usize) -> usize {
    while let Some(byte) = byte_at(bytes, index) {
        if byte == b' ' || byte == b'\t' || byte == b'\n' || byte == b'\r' || byte == 0x0c {
            index = index.saturating_add(1);
        } else {
            break;
        }
    }
    index
}

fn trim_ascii(value: &str) -> String {
    value.trim().to_string()
}

/// CSS 审计的累积状态。
pub(crate) struct CssAudit<'a> {
    /// 站点目录。
    pub site: &'a crate::refs::SiteFs,
    /// `base_url（同源判定`）。
    pub base: &'a Url,
    /// 问题列表。
    pub issues: Vec<crate::report::Issue>,
    /// 当前样式表标签。
    label: String,
    /// 当前样式表的行号索引。
    lines: crate::lines::LineIndex,
}

impl<'a> CssAudit<'a> {
    /// 构造。
    pub(crate) fn new(site: &'a crate::refs::SiteFs, base: &'a Url) -> Self {
        Self {
            site,
            base,
            issues: Vec::new(),
            label: String::new(),
            lines: crate::lines::LineIndex::new(""),
        }
    }

    /// 审计一个样式表。
    pub(crate) fn scan_file(&mut self, page: &crate::walk::Page, css: &str) {
        self.label = page.label();
        self.lines = crate::lines::LineIndex::new(css);
        for reference in scan(css) {
            self.check(&reference, &page.parts);
        }
    }

    fn report(&mut self, rule_id: &'static str, offset: usize, detail: String) {
        let line = Some(self.lines.line_of(offset));
        self.issues.push(crate::report::Issue::new(
            rule_id,
            self.label.clone(),
            line,
            detail,
        ));
    }

    fn check(&mut self, reference: &CssRef, page: &[String]) {
        let value = reference.value.trim();
        if value.is_empty() || value.starts_with('#') {
            return;
        }
        if value.to_ascii_lowercase().starts_with("data:") {
            return;
        }
        let parsed = crate::refs::split_ref(value);
        if parsed.scheme == "http" || parsed.scheme == "https" {
            let Ok(url) = Url::parse(value) else {
                self.report(
                    rule::CSS_UNPARSABLE,
                    reference.offset,
                    format!("CSS 无法解析的地址：{value}"),
                );
                return;
            };
            let same_site =
                url.origin() == self.base.origin() && url.path().starts_with(self.base.path());
            if !same_site {
                self.report(
                    rule::CSS_EXTERNAL,
                    reference.offset,
                    format!("CSS 指向站外：{value}"),
                );
            }
            return;
        }
        if !parsed.scheme.is_empty() {
            self.report(
                rule::CSS_UNKNOWN_SCHEME,
                reference.offset,
                format!("CSS 未知协议：{value}"),
            );
            return;
        }

        let decoded = crate::refs::decode_uri_component(&parsed.pathname);
        let parts = if let Some(stripped) = decoded.strip_prefix('/') {
            let base_path = self.base.path();
            let rest = if base_path == "/" {
                stripped
            } else if let Some(tail) = decoded.strip_prefix(base_path) {
                tail
            } else if decoded == base_path.trim_end_matches('/') {
                ""
            } else {
                // 子路径部署时根相对引用 `url(/fonts/x.woff2)` 会被浏览器请求到
                // 域名根（部署前缀之外），不能回退按站点根解析，否则真实 404 被漏报。
                self.report(
                    rule::CSS_PATH_ESCAPE,
                    reference.offset,
                    format!("CSS 根相对引用不在部署子路径内：{}", parsed.pathname),
                );
                return;
            };
            crate::refs::components_of(rest)
        } else {
            let dirname = page.get(..page.len().saturating_sub(1)).unwrap_or(&[]);
            if let Some(parts) = crate::refs::join_from(dirname, &decoded) {
                parts
            } else {
                self.report(
                    rule::CSS_PATH_ESCAPE,
                    reference.offset,
                    format!("CSS 引用的路径越界：{}", parsed.pathname),
                );
                return;
            }
        };

        if !self.site.exists_exact(&parts) {
            self.report(
                rule::CSS_MISSING_FILE,
                reference.offset,
                format!("CSS 引用的文件不存在：{}", parsed.pathname),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(css: &str) -> Vec<String> {
        scan(css).into_iter().map(|item| item.value).collect()
    }

    #[test]
    fn scan_finds_quoted_and_unquoted_urls() {
        let css = "a{background:url(\"x.png\")}b{src:url('y.woff2')}c{src:url( z.svg )}";
        assert_eq!(values(css), vec!["x.png", "y.woff2", "z.svg"]);
    }

    #[test]
    fn scan_handles_import_forms() {
        assert_eq!(values("@import \"a.css\";"), vec!["a.css"]);
        assert_eq!(values("@import 'b.css';"), vec!["b.css"]);
        // @import url(...) 只被 url() 分支捕获一次（与 TS 一致）。
        assert_eq!(values("@import url(\"c.css\");"), vec!["c.css"]);
        assert!(
            !scan("@import url(\"c.css\");")
                .first()
                .expect("one ref")
                .from_import
        );
    }

    #[test]
    fn scan_skips_comments() {
        // 被注释掉的引用不再产生假阳性（相对 TS 的改进，已在模块文档说明）。
        let css = "/* url(gone.png) */ a{background:url(keep.png)}";
        assert_eq!(values(css), vec!["keep.png"]);
    }

    #[test]
    fn scan_respects_string_boundaries_and_escapes() {
        // 字符串里的 `url(` 不是函数调用。
        assert_eq!(values("a{content:\"url(fake.png)\"}"), Vec::<String>::new());
        // 带转义括号的文件名要被完整取出，而不是在第一个 ) 处截断。
        assert_eq!(
            values(r#"a{background:url("a\)b.png")}"#),
            vec![r"a\)b.png"]
        );
    }

    #[test]
    fn scan_ignores_identifier_prefixes() {
        // `myurl(` 不是 url 函数。
        assert_eq!(values("a{src:myurl(x.png)}"), Vec::<String>::new());
    }

    #[test]
    fn scan_reports_offsets_for_line_numbers() {
        let css = "a{}\nb{background:url(x.png)}";
        let refs = scan(css);
        assert_eq!(refs.len(), 1);
        let line = crate::lines::LineIndex::new(css).line_of(refs.first().expect("one ref").offset);
        assert_eq!(line, 2);
    }

    #[test]
    fn scan_handles_unclosed_comment_and_string_without_panicking() {
        assert!(
            scan("/* unclosed url(x.png)").is_empty(),
            "未闭合注释里没有引用"
        );
        assert!(
            scan("a{content:\"unclosed").is_empty(),
            "未闭合字符串里没有引用"
        );
        assert_eq!(values("a{background:url(x.png"), vec!["x.png"]);
    }

    struct Fixture {
        _temp: tempfile::TempDir,
        site: crate::refs::SiteFs,
        base: Url,
    }

    fn fixture(files: &[(&str, &str)]) -> Fixture {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("public");
        std::fs::create_dir_all(&root).expect("mkdir");
        for (name, body) in files {
            let path = root.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("mkdir");
            }
            std::fs::write(path, body).expect("write");
        }
        Fixture {
            _temp: temp,
            site: crate::refs::SiteFs::new(root),
            base: Url::parse("http://localhost:1111/").expect("base"),
        }
    }

    fn audit(fixture: &Fixture, page: &str, css: &str) -> Vec<&'static str> {
        let parts: Vec<String> = page.split('/').map(str::to_string).collect();
        let path = fixture.site.path_of(&parts);
        let mut css_audit = CssAudit::new(&fixture.site, &fixture.base);
        css_audit.scan_file(&crate::walk::Page { path, parts }, css);
        css_audit.issues.iter().map(|issue| issue.rule).collect()
    }

    #[test]
    fn local_refs_are_resolved_and_missing_files_reported() {
        let fixture = fixture(&[("css/main.css", ""), ("fonts/a.woff2", "")]);
        let rules = audit(
            &fixture,
            "css/main.css",
            "a{src:url(/css/main.css)}b{src:url(../fonts/a.woff2)}c{src:url(/fonts/gone.woff2)}",
        );
        assert_eq!(rules, vec![rule::CSS_MISSING_FILE]);
    }

    #[test]
    fn external_and_unknown_schemes_are_reported() {
        let fixture = fixture(&[("css/main.css", "")]);
        let rules = audit(
            &fixture,
            "css/main.css",
            "@import \"https://fonts.example/x.css\";a{src:url(ftp://x/y.woff2)}",
        );
        assert_eq!(rules, vec![rule::CSS_EXTERNAL, rule::CSS_UNKNOWN_SCHEME]);
    }

    #[test]
    fn same_origin_absolute_urls_pass() {
        let fixture = fixture(&[("css/main.css", "")]);
        let rules = audit(
            &fixture,
            "css/main.css",
            "@import \"http://localhost:1111/main.css\";",
        );
        assert!(rules.is_empty(), "{rules:?}");
    }

    #[test]
    fn escaping_the_site_directory_is_reported() {
        let fixture = fixture(&[("css/main.css", "")]);
        let rules = audit(&fixture, "css/main.css", "a{src:url(../../../etc/passwd)}");
        assert_eq!(rules, vec![rule::CSS_PATH_ESCAPE]);
    }

    #[test]
    fn data_uris_are_skipped() {
        let fixture = fixture(&[("css/main.css", "")]);
        let rules = audit(
            &fixture,
            "css/main.css",
            "a{src:url(data:font/woff2;base64,AAA)}",
        );
        assert!(rules.is_empty(), "data URI 不应产生引用问题");
    }

    #[test]
    fn malformed_url_reports_an_error_instead_of_panicking() {
        let fixture = fixture(&[("css/main.css", "")]);
        let rules = audit(&fixture, "css/main.css", "a{src:url(https://[::1/x.woff2)}");
        assert_eq!(rules, vec![rule::CSS_UNPARSABLE]);
    }
}
