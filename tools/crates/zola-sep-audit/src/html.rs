//! HTML 审计规则。
//!
//! ## 为什么用 `regex` 而不是 DOM 解析器
//!
//! `html5ever` / `scraper` 都是纯 safe Rust，与 `unsafe_code = "forbid"` 兼容，
//! 但它们会**改变可观察结果**，与本任务的"等价优先"冲突：
//!
//! * 注释里的标签（`<!-- <img src=x> -->`）DOM 里不存在，TS 版会检查；
//! * `<pre><code>` 里作为示例出现的 `<h1>`、`<img>` 在 DOM 里是文本，TS 版当标签；
//! * 实体解码（`&quot;`）、畸形标签修复、大小写归一都会让属性值变样。
//!
//! 因此这里逐条复刻 TS 的正则与属性提取逻辑（用已在 workspace 依赖里的 `regex`），
//! 保证失败项集合一致；解析代价也是单次线性扫描，不需要为 3000+ 页构建 DOM。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::LazyLock;

use regex::Regex;
use url::Url;

use crate::config::Config;
use crate::lines::LineIndex;
use crate::refs::{is_unsafe_scheme, split_ref, Resolver, SiteFs};
use crate::report::{rule, Issue};
use crate::walk::Page;

/// `/<h([1-6])\b/gi`
static HEADING_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)<h([1-6])\b").expect("静态正则必然有效"));

/// `\sid\s*=\s*"([^"]*)"`（TS 里没有 `i` 标志，这里保持一致）。
static ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\sid\s*=\s*"([^"]*)""#).expect("静态正则必然有效"));

/// `/<([a-z][a-z0-9-]*)\b[^>]*>/gi`
static TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)<([a-z][a-z0-9-]*)\b[^>]*>").expect("静态正则必然有效"));

/// `/^data:image\//i`
static DATA_IMAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^data:image/").expect("静态正则必然有效"));

/// 需要自包含的资源标签（TS 的 `ASSET_TAGS`）。
const ASSET_TAGS: [&str; 8] = [
    "script", "link", "img", "source", "iframe", "video", "audio", "embed",
];

/// 正文媒体：站外引用只提示不阻断（TS 的 `MEDIA_TAGS`）。
const MEDIA_TAGS: [&str; 6] = ["img", "source", "iframe", "video", "audio", "embed"];

/// 可以出现的属性名。每个对应一条 `\sNAME\s*=\s*(?:"…"|'…'|[^\s>]+)` 正则。
#[derive(Debug, Clone, Copy)]
pub enum AttrName {
    /// `href`
    Href,
    /// `src`
    Src,
    /// `poster`
    Poster,
    /// `alt`
    Alt,
    /// `rel`
    Rel,
    /// `integrity`
    Integrity,
}

impl AttrName {
    fn as_str(self) -> &'static str {
        match self {
            Self::Href => "href",
            Self::Src => "src",
            Self::Poster => "poster",
            Self::Alt => "alt",
            Self::Rel => "rel",
            Self::Integrity => "integrity",
        }
    }

    fn regex(self) -> &'static Regex {
        static RES: LazyLock<HashMap<&'static str, Regex>> = LazyLock::new(|| {
            let mut map = HashMap::new();
            for name in ["href", "src", "poster", "alt", "rel", "integrity"] {
                let pattern = format!(r#"(?i)\s{name}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#);
                map.insert(name, Regex::new(&pattern).expect("静态正则必然有效"));
            }
            map
        });
        &RES[self.as_str()]
    }
}

/// 取属性值；属性不存在时返回 `None`，存在但为空串时返回 `Some("")`。
///
/// 这个区别是必需的：`alt=""` 合法（通过），`<img>` 没有 alt 才报错。
pub fn attr(tag: &str, name: AttrName) -> Option<String> {
    let caps = AttrName::regex(name).captures(tag)?;
    let value = caps
        .get(1)
        .or_else(|| caps.get(2))
        .or_else(|| caps.get(3))
        .map(|m| m.as_str())
        .unwrap_or("");
    Some(value.to_string())
}

/// HTML 审计的累积状态。
pub struct HtmlAudit<'a> {
    /// 站点目录（大小写精确的存在性判断）。
    pub site: &'a SiteFs,
    /// 引用解析器。
    pub resolver: Resolver<'a>,
    /// base_url（用于同源判定）。
    pub base: &'a Url,
    /// 审计开关。
    pub config: &'a Config,
    /// 问题列表（按发现顺序）。
    pub issues: Vec<Issue>,
    /// 计入的资源引用数。
    pub asset_refs: usize,
    /// 站外媒体引用（只提示）。
    pub external_media: Vec<String>,
    /// 已解析过的页面 id 集合，按页面标签缓存。
    ids: HashMap<String, HashSet<String>>,
    /// 当前页面标签。
    label: String,
    /// 当前页面行号索引。
    lines: LineIndex,
}

impl<'a> HtmlAudit<'a> {
    /// 构造。
    pub fn new(site: &'a SiteFs, base: &'a Url, config: &'a Config) -> Self {
        Self {
            site,
            resolver: Resolver {
                site,
                base_path: base.path(),
            },
            base,
            config,
            issues: Vec::new(),
            asset_refs: 0,
            external_media: Vec::new(),
            ids: HashMap::new(),
            label: String::new(),
            lines: LineIndex::new(""),
        }
    }

    /// 审计一个页面。
    pub fn scan(&mut self, page: &Page, html: &str) {
        self.label = page.label();
        self.lines = LineIndex::new(html);
        // 一次扫描拿到本页所有 id：既写进跨页缓存，又用于本页重复检测。
        let ids = collect_ids(html);
        self.ids.insert(
            self.label.clone(),
            ids.iter().map(|(id, _)| id.clone()).collect(),
        );

        self.check_headings(html);
        self.check_duplicate_ids(&ids);
        self.check_tags(page, html);
    }

    fn report(&mut self, rule_id: &'static str, offset: usize, detail: String) {
        let line = Some(self.lines.line_of(offset));
        let issue = Issue::new(rule_id, self.label.clone(), line, detail);
        self.issues.push(issue);
    }

    /// 1) 标题：每页恰好 1 个 h1，且层级不跳级。
    fn check_headings(&mut self, html: &str) {
        let headings: Vec<(usize, usize)> = HEADING_RE
            .find_iter(html)
            .filter_map(|matched| {
                let level = matched.as_str().chars().last()?.to_digit(10)? as usize;
                Some((matched.start(), level))
            })
            .collect();
        if headings.is_empty() {
            return;
        }
        let h1_count = headings.iter().filter(|(_, level)| *level == 1).count();
        if h1_count != 1 {
            let offset = headings[0].0;
            self.report(
                rule::HEADING_COUNT,
                offset,
                format!("应有 1 个 h1，实际 {h1_count} 个"),
            );
        }
        let mut previous = 1usize;
        for (offset, level) in &headings {
            if *level > previous + 1 {
                self.report(
                    rule::HEADING_ORDER,
                    *offset,
                    format!("标题层级从 h{previous} 跳到 h{level}"),
                );
            }
            previous = *level;
        }
    }

    /// 2) id 不得重复。
    fn check_duplicate_ids(&mut self, ids: &[(String, usize)]) {
        let mut seen: HashSet<&str> = HashSet::new();
        for (id, offset) in ids {
            if !seen.insert(id.as_str()) {
                let detail = format!("id 重复：{id}");
                self.report(rule::DUPLICATE_ID, *offset, detail);
            }
        }
    }

    /// 3) 逐个标签检查链接与资源。
    fn check_tags(&mut self, page: &Page, html: &str) {
        for matched in TAG_RE.find_iter(html) {
            let tag = matched.as_str();
            let Some(name) = tag_name(tag) else {
                continue;
            };
            let offset = matched.start();
            if name == "a" {
                self.check_anchor(tag, offset, page);
                continue;
            }
            if !ASSET_TAGS.contains(&name.as_str()) {
                continue;
            }
            self.check_asset(tag, &name, offset, page);
        }
    }

    /// `<a>` 的处理分支。
    fn check_anchor(&mut self, tag: &str, offset: usize, page: &Page) {
        let Some(href) = attr(tag, AttrName::Href) else {
            return;
        };
        if href.is_empty() {
            return;
        }
        let value = trim_js(&href);
        if is_unsafe_scheme(&value) {
            self.report(
                rule::LINK_UNSAFE_SCHEME,
                offset,
                format!("危险链接：{value}"),
            );
            return;
        }
        if value.is_empty() || value.starts_with('#') {
            let rest = value.strip_prefix('#').unwrap_or_default();
            let decoded = crate::refs::decode_uri_component(rest);
            if js_length(&value) > 1 && !self.has_id(&page.parts, &decoded) {
                self.report(
                    rule::LINK_SELF_ANCHOR,
                    offset,
                    format!("页内锚点不存在：{value}"),
                );
            }
            return;
        }
        let parsed = split_ref(&value);
        if !parsed.scheme.is_empty() || parsed.pathname.is_empty() || value.starts_with("//") {
            return;
        }
        let Some(resolved) = self.resolver.resolve(&value, &page.parts) else {
            self.report(
                rule::LINK_MISSING_TARGET,
                offset,
                format!("链接目标不存在：{}", parsed.pathname),
            );
            return;
        };
        if parsed.hash.is_empty() {
            return;
        }
        let is_html = resolved
            .last()
            .map(|name| name.ends_with(".html"))
            .unwrap_or(false);
        if !is_html {
            return;
        }
        let id = crate::refs::decode_uri_component(&parsed.hash);
        if !self.has_id(&resolved, &id) {
            self.report(
                rule::LINK_CROSS_ANCHOR,
                offset,
                format!("锚点不存在：{value}"),
            );
        }
    }

    /// 资源标签（script/link/img/…）的处理分支。
    fn check_asset(&mut self, tag: &str, name: &str, offset: usize, page: &Page) {
        let reference = attr(tag, AttrName::Src)
            .or_else(|| attr(tag, AttrName::Href))
            .or_else(|| attr(tag, AttrName::Poster));
        let Some(reference) = reference else {
            return;
        };
        if reference.is_empty() {
            return;
        }
        self.asset_refs += 1;
        let value = trim_js(&reference);
        if value.is_empty() || value.starts_with('#') {
            return;
        }
        if DATA_IMAGE_RE.is_match(&value) {
            return;
        }

        let mut external: Option<Url> = None;
        if value.starts_with("//") {
            match Url::parse(&format!("https:{value}")) {
                Ok(url) => external = Some(url),
                Err(_) => {
                    self.report(
                        rule::ASSET_UNPARSABLE,
                        offset,
                        format!("<{name}> 无法解析的地址：{value}"),
                    );
                    return;
                }
            }
        }
        if is_unsafe_scheme(&value) {
            self.report(
                rule::ASSET_UNSAFE_SCHEME,
                offset,
                format!("<{name}> 使用危险协议：{value}"),
            );
            return;
        }

        let parsed = split_ref(&value);
        if parsed.scheme == "http" || parsed.scheme == "https" {
            match Url::parse(&value) {
                Ok(url) => external = Some(url),
                Err(_) => {
                    self.report(
                        rule::ASSET_UNPARSABLE,
                        offset,
                        format!("<{name}> 无法解析的地址：{value}"),
                    );
                    return;
                }
            }
        }
        if let Some(url) = external {
            let same_site =
                url.origin() == self.base.origin() && url.path().starts_with(self.base.path());
            if same_site || self.is_allowed_external(&url) {
                return;
            }
            if MEDIA_TAGS.contains(&name) {
                self.external_media.push(value);
                return;
            }
            self.report(
                rule::ASSET_EXTERNAL,
                offset,
                format!("<{name}> 指向站外：{value}"),
            );
            return;
        }
        if parsed.scheme == "mailto" || parsed.scheme == "tel" {
            return;
        }
        if !parsed.scheme.is_empty() {
            self.report(
                rule::ASSET_UNKNOWN_SCHEME,
                offset,
                format!("<{name}> 未知协议：{value}"),
            );
            return;
        }

        let Some(resolved) = self.resolver.resolve(&value, &page.parts) else {
            self.report(
                rule::ASSET_MISSING_FILE,
                offset,
                format!("<{name}> 引用的文件不存在：{}", parsed.pathname),
            );
            return;
        };

        if name == "img" && attr(tag, AttrName::Alt).is_none() {
            self.report(
                rule::ASSET_IMG_ALT,
                offset,
                format!("<img> 缺少 alt：{value}"),
            );
        }

        if self.config.integrity {
            let rel = if name == "link" {
                attr(tag, AttrName::Rel).unwrap_or_default().to_lowercase()
            } else {
                String::new()
            };
            let has_integrity = attr(tag, AttrName::Integrity).is_some();
            let needs_sri = (name == "script" && !has_integrity)
                || (name == "link"
                    && rel.split_whitespace().any(|token| token == "stylesheet")
                    && !has_integrity);
            if needs_sri {
                self.report(
                    rule::ASSET_MISSING_SRI,
                    offset,
                    format!("<{name}> 缺少 integrity：{value}"),
                );
            }
        }

        if parsed.hash.is_empty() {
            return;
        }
        let target = self.site.path_of(&resolved);
        if !target.exists() {
            self.report(
                rule::ASSET_ANCHOR_TARGET,
                offset,
                format!("锚点目标不存在：{value}"),
            );
        } else {
            let is_html = resolved
                .last()
                .map(|name| name.ends_with(".html"))
                .unwrap_or(false);
            let id = crate::refs::decode_uri_component(&parsed.hash);
            if is_html && !self.has_id(&resolved, &id) {
                self.report(rule::ASSET_ANCHOR, offset, format!("锚点不存在：{value}"));
            }
        }
    }

    fn is_allowed_external(&self, url: &Url) -> bool {
        if !self.config.allow_ga {
            return false;
        }
        let host = url.host_str().unwrap_or_default();
        host == "www.googletagmanager.com"
            || host == "google-analytics.com"
            || host.ends_with(".google-analytics.com")
    }

    /// 目标页面是否包含 `id`（按需读取并缓存）。
    fn has_id(&mut self, parts: &[String], id: &str) -> bool {
        if id.is_empty() {
            // 与 TS 一致：空 id 不在集合里（`filter(Boolean)` 已把它们剔掉）。
            return false;
        }
        self.ensure_ids(parts);
        let key = parts.join("/");
        self.ids
            .get(&key)
            .map(|set| set.contains(id))
            .unwrap_or(false)
    }

    fn ensure_ids(&mut self, parts: &[String]) {
        let key = parts.join("/");
        if self.ids.contains_key(&key) {
            return;
        }
        let path = self.site.path_of(parts);
        let text = fs::read(&path)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default();
        self.ids.insert(
            key,
            collect_ids(&text).into_iter().map(|(id, _)| id).collect(),
        );
    }
}

/// 抽取一段 HTML 里所有非空的 `id`。
fn collect_ids(html: &str) -> Vec<(String, usize)> {
    let mut ids = Vec::new();
    // 用 `find_iter` 而不是 `captures_iter`：后者要走 PikeVM 才能取捕获组，
    // 在 3000+ 页、1 GB 级产物上会慢一个数量级；这里直接从匹配文本里切值。
    for matched in ID_RE.find_iter(html) {
        let text = matched.as_str();
        let id = id_of_match(text);
        if !id.is_empty() {
            ids.push((id.to_string(), matched.start()));
        }
    }
    ids
}

/// 从 ` id="value"` 这样的匹配文本里取出 `value`。
fn id_of_match(matched: &str) -> &str {
    match matched.find('"') {
        Some(first) => matched[first + 1..].strip_suffix('"').unwrap_or(""),
        None => "",
    }
}

/// 从 `<tag …>` 里取出小写的标签名。
fn tag_name(tag: &str) -> Option<String> {
    let rest = tag.strip_prefix('<')?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    Some(rest[..end].to_ascii_lowercase())
}

/// `String.prototype.trim()`：去掉首尾空白（含 `\u{feff}`）与换行。
fn trim_js(value: &str) -> String {
    value
        .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .to_string()
}

/// JavaScript 里 `value.length` 的量（UTF-16 码元数）。
fn js_length(value: &str) -> usize {
    value.chars().map(char::len_utf16).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn config() -> Config {
        Config {
            base_url: "http://localhost:1111/".to_string(),
            integrity: true,
            allow_ga: false,
        }
    }

    struct Fixture {
        _temp: tempfile::TempDir,
        site: SiteFs,
        base: Url,
        config: Config,
    }

    fn fixture(files: &[(&str, &str)]) -> Fixture {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("public");
        for (name, body) in files {
            let path = root.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("mkdir");
            }
            fs::write(path, body).expect("write");
        }
        fs::create_dir_all(&root).expect("mkdir root");
        Fixture {
            _temp: temp,
            site: SiteFs::new(root),
            base: Url::parse("http://localhost:1111/").expect("base"),
            config: config(),
        }
    }

    fn scan(fixture: &Fixture, page: &str) -> (Vec<Issue>, usize, Vec<String>) {
        let parts: Vec<String> = page.split('/').map(str::to_string).collect();
        let path = fixture.site.path_of(&parts);
        let html = fs::read_to_string(&path).expect("read page");
        let mut audit = HtmlAudit::new(&fixture.site, &fixture.base, &fixture.config);
        let page = Page { path, parts };
        audit.scan(&page, &html);
        (audit.issues, audit.asset_refs, audit.external_media)
    }

    #[test]
    fn attr_distinguishes_missing_from_empty() {
        assert_eq!(attr("<img src=\"a.png\">", AttrName::Alt), None);
        assert_eq!(attr("<img alt=\"\">", AttrName::Alt), Some(String::new()));
        assert_eq!(attr("<img ALT='x'>", AttrName::Alt), Some("x".to_string()));
        assert_eq!(attr("<img data-alt=\"y\">", AttrName::Alt), None);
        assert_eq!(attr("<a href=k>", AttrName::Href), Some("k".to_string()));
    }

    #[test]
    fn heading_rules_report_count_and_skipped_levels() {
        let fixture = fixture(&[("index.html", "<h3>x</h3><h3>y</h3>")]);
        let (issues, _, _) = scan(&fixture, "index.html");
        let rules: Vec<&str> = issues.iter().map(|issue| issue.rule).collect();
        assert!(rules.contains(&rule::HEADING_COUNT));
        assert!(rules.contains(&rule::HEADING_ORDER));
        assert_eq!(
            issues
                .iter()
                .find(|issue| issue.rule == rule::HEADING_ORDER)
                .map(|issue| issue.detail.as_str()),
            Some("标题层级从 h1 跳到 h3")
        );
    }

    #[test]
    fn heading_regex_also_counts_tags_inside_code_samples() {
        // 与 TS 一致：示例代码里的 <h1> 也算（这正是选 regex 而非 DOM 的原因）。
        let escaped = fixture(&[(
            "index.html",
            "<h1>real</h1><pre><code>&lt;h1&gt;</code></pre>",
        )]);
        let (issues, _, _) = scan(&escaped, "index.html");
        assert!(
            issues.iter().all(|issue| issue.rule != rule::HEADING_COUNT),
            "只有一个真实 h1，示例里的已转义"
        );

        let raw_fixture = fixture(&[("index.html", "<h1>real</h1><pre><h1>raw</h1></pre>")]);
        let (issues, _, _) = scan(&raw_fixture, "index.html");
        assert!(issues.iter().any(|issue| issue.rule == rule::HEADING_COUNT));
    }

    #[test]
    fn duplicate_ids_are_reported_once_per_repeat() {
        let fixture = fixture(&[(
            "index.html",
            r#"<h1 id="a">x</h1><p id="a"></p><p id="a"></p>"#,
        )]);
        let (issues, _, _) = scan(&fixture, "index.html");
        let duplicates = issues
            .iter()
            .filter(|issue| issue.rule == rule::DUPLICATE_ID)
            .count();
        assert_eq!(duplicates, 2, "第二次、第三次出现各报一条");
    }

    #[test]
    fn self_anchor_and_cross_page_anchor_are_checked() {
        let fixture = fixture(&[
            (
                "index.html",
                r##"<h1 id="ok">x</h1><a href="#ok">a</a><a href="#nope">b</a>"##,
            ),
            ("guide/index.html", r##"<h1 id="intro">x</h1>"##),
            (
                "link.html",
                r##"<h1>t</h1><a href="/guide/#intro">ok</a><a href="/guide/#nope">bad</a>"##,
            ),
        ]);
        let (issues, _, _) = scan(&fixture, "index.html");
        assert_eq!(
            issues.first().map(|issue| issue.detail.clone()),
            Some("页内锚点不存在：#nope".to_string())
        );

        let (issues, _, _) = scan(&fixture, "link.html");
        assert!(issues
            .iter()
            .any(|issue| issue.rule == rule::LINK_CROSS_ANCHOR));
        assert!(!issues
            .iter()
            .any(|issue| issue.rule == rule::LINK_MISSING_TARGET));
    }

    #[test]
    fn unsafe_link_scheme_is_rejected_before_resolution() {
        let fixture = fixture(&[(
            "index.html",
            "<h1>x</h1><a href=\"java\tscript:alert(1)\">a</a>",
        )]);
        let (issues, _, _) = scan(&fixture, "index.html");
        assert_eq!(
            issues.iter().map(|issue| issue.rule).collect::<Vec<_>>(),
            vec![rule::LINK_UNSAFE_SCHEME]
        );
    }

    #[test]
    fn external_assets_fail_but_external_media_only_warns() {
        let fixture = fixture(&[(
            "index.html",
            "<h1>x</h1><script src=\"https://cdn.example/x.js\"></script>\
             <img src=\"https://cdn.example/x.png\" alt=\"x\">",
        )]);
        let (issues, refs, media) = scan(&fixture, "index.html");
        assert_eq!(refs, 2);
        assert_eq!(media, vec!["https://cdn.example/x.png".to_string()]);
        assert_eq!(
            issues.iter().map(|issue| issue.rule).collect::<Vec<_>>(),
            vec![rule::ASSET_EXTERNAL]
        );
    }

    #[test]
    fn same_origin_absolute_urls_are_not_resolved_against_disk() {
        let fixture = fixture(&[(
            "index.html",
            "<h1>x</h1><script src=\"http://localhost:1111/js/a.js\" integrity=\"s\"></script>",
        )]);
        let (issues, refs, _) = scan(&fixture, "index.html");
        // 与 TS 一致：一旦判定成绝对 URL（哪怕同源）就走 external 分支后 continue，
        // 不会再回落到本地存在性检查。
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(refs, 1);
    }

    #[test]
    fn missing_alt_and_missing_sri_are_reported() {
        let fixture = fixture(&[
            ("index.html", "<h1>x</h1><img src=\"/logo.svg\"><script src=\"/js/a.js\"></script><link rel=\"stylesheet\" href=\"/css/a.css\">"),
            ("logo.svg", "<svg/>"),
            ("js/a.js", ""),
            ("css/a.css", ""),
        ]);
        let (issues, _, _) = scan(&fixture, "index.html");
        let mut by_rule: BTreeMap<&str, usize> = BTreeMap::new();
        for issue in &issues {
            *by_rule.entry(issue.rule).or_insert(0) += 1;
        }
        assert_eq!(by_rule.get(rule::ASSET_IMG_ALT), Some(&1));
        assert_eq!(by_rule.get(rule::ASSET_MISSING_SRI), Some(&2));
    }

    #[test]
    fn integrity_can_be_disabled_by_config() {
        let mut fixture = fixture(&[
            ("index.html", "<h1>x</h1><script src=\"/js/a.js\"></script>"),
            ("js/a.js", ""),
        ]);
        fixture.config.integrity = false;
        let (issues, _, _) = scan(&fixture, "index.html");
        assert!(issues.is_empty(), "关闭 SRI 后不应报缺失");
    }

    #[test]
    fn data_image_uri_is_skipped() {
        let fixture = fixture(&[(
            "index.html",
            "<h1>x</h1><img src=\"data:image/svg+xml,%3Csvg%3E\" alt=\"x\">",
        )]);
        let (issues, refs, _) = scan(&fixture, "index.html");
        assert_eq!(refs, 1);
        assert!(issues.is_empty());
    }

    #[test]
    fn malformed_urls_produce_audit_errors_instead_of_panics() {
        // 上一轮安全审计的回归点：畸形地址必须报审计错误，不能让进程崩。
        let fixture = fixture(&[(
            "index.html",
            "<h1>x</h1><script src=\"//exa mple .com/x.js\"></script>\
             <script src=\"https://[::1/x.js\"></script>",
        )]);
        let (issues, _, _) = scan(&fixture, "index.html");
        assert!(
            issues
                .iter()
                .any(|issue| issue.rule == rule::ASSET_UNPARSABLE),
            "畸形 URL 应产生 audit 错误：{issues:?}"
        );
    }

    #[test]
    fn ga_hosts_are_allowed_only_when_configured() {
        let mut fixture = fixture(&[(
            "index.html",
            "<h1>x</h1><script src=\"https://www.googletagmanager.com/gtag/js\" integrity=\"s\"></script>",
        )]);
        let (issues, _, _) = scan(&fixture, "index.html");
        assert_eq!(issues.len(), 1, "默认不放行 GA");

        fixture.config.allow_ga = true;
        let (issues, _, _) = scan(&fixture, "index.html");
        assert!(issues.is_empty(), "显式配置 GA 后放行");
    }
}
