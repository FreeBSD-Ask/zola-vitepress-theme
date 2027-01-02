//! HTML 审计规则。
//!
//! ## 为什么用扫描器而不是 DOM 解析器
//!
//! `html5ever` / `scraper` 都是纯 safe Rust，与 `unsafe_code = "forbid"` 兼容，
//! 但它们会**改变可观察结果**，与本任务的"等价优先"冲突：
//!
//! * 注释里的标签（`<!-- <img src=x> -->`）DOM 里不存在，TS 版会检查；
//! * `<pre><code>` 里作为示例出现的 `<h1>`、`<img>` 在 DOM 里是文本，TS 版当标签；
//! * 实体解码（`&quot;`）、畸形标签修复、大小写归一都会让属性值变样。
//!
//! 因此这里用手写扫描（不引入 DOM 构建），但**不再逐条复刻 TS 的缺陷**。
//! TS 版只认双引号 `id`、标签正则会属性值里的 `>` 截断、同源绝对 URL 一律跳过、
//! `integrity` 只看有没有，这些都会让真实产物上的漏检静默通过。现在的做法：
//!
//! * [`element_tags`] 是标题计数、`id` 收集与链接/资源检查共用的唯一扫描器：
//!   引号感知（属性值里的 `>` 不结束标签），并按浏览器语义跳过注释与
//!   `script`/`style`/`textarea`/`title` 的内容——那些位置上出现的标记不是元素；
//! * 属性值认双引号、单引号与无引号三种形态（Zola 在 `minify_html = true`
//!   时输出无引号属性，如 `id=VPSidebarNav`）；
//! * 同源绝对 URL（线上侧栏与翻页链接就是 `https://doc.bsdcn.org/…` 这种形态）
//!   剥成站内引用，照常参与目标文件、锚点与 SRI 检查；
//! * `integrity` 按算法实算摘要比对，空值与全部无效算法视同缺少 SRI。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use regex::Regex;
use sha2::{Digest, Sha256, Sha384, Sha512};
use url::Url;

use crate::config::Config;
use crate::lines::LineIndex;
use crate::refs::{Resolver, SiteFs, Splitted, is_unsafe_scheme, split_ref};
use crate::report::{Issue, rule};
use crate::walk::Page;

/// 一个元素开始标签：`(在页面里的字节偏移, `<name …>`)`。
type Tag<'a> = (usize, &'a str);

/// 读取指定偏移的字节；越界返回 `None`。
fn byte_at(bytes: &[u8], index: usize) -> Option<u8> {
    bytes.get(index).copied()
}

/// `/^data:image\//i`
static DATA_IMAGE_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)^data:image/").ok());

fn is_data_image(value: &str) -> bool {
    DATA_IMAGE_RE
        .as_ref()
        .is_some_and(|regex| regex.is_match(value))
}

/// 需要自包含的资源标签（TS 的 `ASSET_TAGS`）。
const ASSET_TAGS: [&str; 8] = [
    "script", "link", "img", "source", "iframe", "video", "audio", "embed",
];

/// 正文媒体：站外引用只提示不阻断（TS 的 `MEDIA_TAGS`）。
const MEDIA_TAGS: [&str; 6] = ["img", "source", "iframe", "video", "audio", "embed"];

/// 可以出现的属性名。每个对应一条 `\sNAME\s*=\s*(?:"…"|'…'|[^\s>]+)` 正则。
#[derive(Debug, Clone, Copy)]
pub(crate) enum AttrName {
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
    /// `id`
    Id,
    /// `lang`
    Lang,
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
            Self::Id => "id",
            Self::Lang => "lang",
        }
    }

    fn regex(self) -> Option<&'static Regex> {
        static RES: LazyLock<HashMap<&'static str, Regex>> = LazyLock::new(|| {
            let mut map = HashMap::new();
            for name in [
                "href",
                "src",
                "poster",
                "alt",
                "rel",
                "integrity",
                "id",
                "lang",
            ] {
                // HTML5 allows a bare attribute (`alt` with no `=`) to mean an
                // empty value; minified HTML drops the `=""` (Zola's minify_html),
                // so accept the attribute name alone as well.
                let pattern =
                    format!(r#"(?i)\s{name}(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?"#);
                if let Ok(regex) = Regex::new(&pattern) {
                    map.insert(name, regex);
                }
            }
            map
        });
        RES.get(self.as_str())
    }
}

/// 取属性值；属性不存在时返回 `None`，存在但为空串时返回 `Some("")`。
///
/// 这个区别是必需的：`alt=""` 合法（通过），`<img>` 没有 alt 才报错。
pub(crate) fn attr(tag: &str, name: AttrName) -> Option<String> {
    attr_span(tag, name).map(|(value, _)| value)
}

/// 取属性值及其在 `tag` 内的字节偏移（定位行号用）；语义同 [`attr`]。
fn attr_span(tag: &str, name: AttrName) -> Option<(String, usize)> {
    let caps = AttrName::regex(name)?.captures(tag)?;
    let matched = caps.get(1).or_else(|| caps.get(2)).or_else(|| caps.get(3));
    // HTML 解析器会解码属性值里的字符引用；审计器若直接比较原文，`id="a&amp;b"`
    // 与 `#a&b` 这类本来匹配的锚点会被误报（见 2026-12-30 审计 B29）。
    // minified HTML can drop the `=""` for an empty attribute, in which case the
    // attribute name alone stands for the empty string (see the regex above).
    let position = matched
        .map(|m| m.start())
        .unwrap_or_else(|| caps.get(0).map(|m| m.start()).unwrap_or(0));
    let value = matched
        .map(|m| decode_html_entities(m.as_str()))
        .unwrap_or_default();
    Some((value, position))
}

/// 解码 HTML 属性值中的字符引用（命名字符引用与数字引用）。
///
/// 只覆盖浏览器会稳定解码的常用命名与全部数字引用即可满足审计比对；未知
/// 命名引用原样保留（浏览器同样保持字面文本）。
fn decode_html_entities(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(pos) = rest.find('&') {
        out.push_str(rest.get(..pos).unwrap_or(""));
        let after = rest.get(pos.saturating_add(1)..).unwrap_or("");
        let decoded = if let Some(body) = after.strip_prefix('#') {
            let (digits, consumed, radix) = if let Some(hex) = body.strip_prefix(['x', 'X']) {
                let len = hex.bytes().take_while(u8::is_ascii_hexdigit).count();
                (hex.get(..len).unwrap_or(""), len.saturating_add(2), 16)
            } else {
                let len = body.bytes().take_while(u8::is_ascii_digit).count();
                (body.get(..len).unwrap_or(""), len.saturating_add(1), 10)
            };
            let semi = after
                .get(consumed..)
                .is_some_and(|tail| tail.starts_with(';'));
            let total = consumed.saturating_add(usize::from(semi));
            if digits.is_empty() {
                None
            } else {
                u32::from_str_radix(digits, radix)
                    .ok()
                    .and_then(char::from_u32)
                    .map(|ch| (ch.to_string(), total))
            }
        } else {
            let len = after.bytes().take_while(u8::is_ascii_alphanumeric).count();
            let name = after.get(..len).unwrap_or("");
            let replacement = match name {
                "amp" => Some("&"),
                "lt" => Some("<"),
                "gt" => Some(">"),
                "quot" => Some("\""),
                "apos" => Some("'"),
                "nbsp" => Some("\u{a0}"),
                _ => None,
            };
            replacement.and_then(|text| {
                after
                    .get(len..)
                    .is_some_and(|tail| tail.starts_with(';'))
                    .then(|| (text.to_string(), len.saturating_add(1)))
            })
        };
        if let Some((text, total)) = decoded {
            out.push_str(&text);
            rest = after.get(total..).unwrap_or("");
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// HTML 审计的累积状态。
pub(crate) struct HtmlAudit<'a> {
    /// 站点目录（大小写精确的存在性判断）。
    pub site: &'a SiteFs,
    /// 引用解析器。
    pub resolver: Resolver<'a>,
    /// `base_url（用于同源判定`）。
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
    /// 本地文件的 SRI 摘要缓存，键为 `(文件路径, 算法)`，避免逐页重算同一资源。
    digests: HashMap<(String, String), String>,
    /// 当前页面标签。
    label: String,
    /// 当前页面行号索引。
    lines: LineIndex,
}

impl<'a> HtmlAudit<'a> {
    /// 构造。
    pub(crate) fn new(site: &'a SiteFs, base: &'a Url, config: &'a Config) -> Self {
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
            digests: HashMap::new(),
            label: String::new(),
            lines: LineIndex::new(""),
        }
    }

    /// 审计一个页面。
    pub(crate) fn scan(&mut self, page: &Page, html: &str) {
        self.label = page.label();
        self.lines = LineIndex::new(html);
        // 只扫描一次：标题、id 与链接/资源检查共用同一批开始标签。
        let tags = element_tags(html);
        // 一次拿到本页所有 id：既写进跨页缓存，又用于本页重复检测。
        let ids = ids_of(&tags);
        self.ids.insert(
            self.label.clone(),
            ids.iter().map(|(id, _)| id.clone()).collect(),
        );

        self.check_headings(&tags);
        self.check_duplicate_ids(&ids);
        self.check_duplicate_attributes(&tags);
        self.check_title(&tags);
        self.check_html_lang(html);
        self.check_tags(page, &tags);
    }

    fn report(&mut self, rule_id: &'static str, offset: usize, detail: String) {
        let line = Some(self.lines.line_of(offset));
        let issue = Issue::new(rule_id, self.label.clone(), line, detail);
        self.issues.push(issue);
    }

    /// 1) 标题：每页恰好 1 个 h1，且层级不跳级。
    fn check_headings(&mut self, tags: &[Tag<'_>]) {
        let headings: Vec<(usize, usize)> = tags
            .iter()
            .filter_map(|(offset, tag)| Some((*offset, heading_level(tag)?)))
            .collect();
        let is_document = tags
            .iter()
            .any(|(_, tag)| raw_name(tag).is_some_and(|name| name.eq_ignore_ascii_case("html")));
        if headings.is_empty() {
            // 完整文档一个标题都没有同样是缺陷；局部片段（测试夹具）维持豁免。
            if is_document {
                let offset = tags.first().map_or(0, |(offset, _)| *offset);
                self.report(
                    rule::HEADING_COUNT,
                    offset,
                    "应有 1 个 h1，实际 0 个".to_string(),
                );
            }
            return;
        }
        let h1_count = headings.iter().filter(|(_, level)| *level == 1).count();
        if h1_count != 1 {
            let offset = headings.first().map_or(0, |(offset, _)| *offset);
            self.report(
                rule::HEADING_COUNT,
                offset,
                format!("应有 1 个 h1，实际 {h1_count} 个"),
            );
        }
        // 只在实际出现过的相邻标题之间比较跳级；页面完全没有 h1 时由
        // HEADING_COUNT 报告，不再给出“从 h1 跳到 h3”这类不存在起点的文案。
        let mut previous: Option<usize> = None;
        for (offset, level) in &headings {
            if let Some(prev) = previous
                && *level > prev.saturating_add(1)
            {
                self.report(
                    rule::HEADING_ORDER,
                    *offset,
                    format!("标题层级从 h{prev} 跳到 h{level}"),
                );
            }
            previous = Some(*level);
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

    /// 2b) 同一开始标签内不得出现同名属性。
    ///
    /// HTML 禁止重复属性（浏览器与 Pagefind 只读第一个），例如同一元素上的
    /// 两个 `data-pagefind-meta`。标签名与闭合斜杠之后按 HTML 语法扫描属性名
    /// （大小写不敏感），跳过引号值内的等号与空白。
    fn check_duplicate_attributes(&mut self, tags: &[Tag<'_>]) {
        for (offset, tag) in tags {
            let Some(name) = raw_name(tag) else {
                continue;
            };
            let bytes = tag.as_bytes();
            let mut index = 1usize.saturating_add(name.len());
            let mut seen: HashSet<String> = HashSet::new();
            while index < bytes.len() {
                while index < bytes.len()
                    && byte_at(bytes, index)
                        .is_some_and(|byte| byte.is_ascii_whitespace() || byte == b'/')
                {
                    index = index.saturating_add(1);
                }
                if index >= bytes.len() || byte_at(bytes, index) == Some(b'>') {
                    break;
                }
                let start = index;
                while index < bytes.len()
                    && byte_at(bytes, index).is_some_and(|byte| {
                        !byte.is_ascii_whitespace() && byte != b'=' && byte != b'>' && byte != b'/'
                    })
                {
                    index = index.saturating_add(1);
                }
                let attr = tag.get(start..index).unwrap_or("").to_ascii_lowercase();
                if attr.is_empty() {
                    index = index.saturating_add(1);
                    continue;
                }
                if !seen.insert(attr.clone()) {
                    self.report(
                        rule::HTML_DUPLICATE_ATTRIBUTE,
                        *offset,
                        format!("属性重复：{attr}"),
                    );
                }
                while index < bytes.len()
                    && byte_at(bytes, index).is_some_and(|byte| byte.is_ascii_whitespace())
                {
                    index = index.saturating_add(1);
                }
                if index < bytes.len() && byte_at(bytes, index) == Some(b'=') {
                    index = index.saturating_add(1);
                    while index < bytes.len()
                        && byte_at(bytes, index).is_some_and(|byte| byte.is_ascii_whitespace())
                    {
                        index = index.saturating_add(1);
                    }
                    if let Some(quote @ (b'"' | b'\'')) = byte_at(bytes, index) {
                        index = index.saturating_add(1);
                        while index < bytes.len() && byte_at(bytes, index) != Some(quote) {
                            index = index.saturating_add(1);
                        }
                        if index < bytes.len() {
                            index = index.saturating_add(1);
                        }
                    } else {
                        while index < bytes.len()
                            && byte_at(bytes, index)
                                .is_some_and(|byte| !byte.is_ascii_whitespace() && byte != b'>')
                        {
                            index = index.saturating_add(1);
                        }
                    }
                }
            }
        }
    }

    /// 3a) 每个 HTML 页面必须有且仅有一个 `<title>`。
    ///
    /// 只对包含 `<html>` 的完整文档生效：测试夹具与局部片段没有 `<html>`，
    /// 不应被当作缺标题的页面。
    fn check_title(&mut self, tags: &[Tag<'_>]) {
        if !tags
            .iter()
            .any(|(_, tag)| raw_name(tag).is_some_and(|name| name.eq_ignore_ascii_case("html")))
        {
            return;
        }
        let titles: Vec<usize> = tags
            .iter()
            .filter_map(|(offset, tag)| {
                raw_name(tag)
                    .filter(|name| name.eq_ignore_ascii_case("title"))
                    .map(|_| *offset)
            })
            .collect();
        if titles.is_empty() {
            let offset = tags.first().map_or(0, |tag| tag.0);
            self.report(rule::HTML_MISSING_TITLE, offset, "缺少 <title>".to_string());
        } else if let Some(second) = titles.get(1) {
            self.report(
                rule::HTML_MULTIPLE_TITLE,
                *second,
                format!("<title> 超过 1 个（{} 个）", titles.len()),
            );
        }
    }

    /// 3b) `<html>` 必须声明 lang 属性，供无障碍与搜索引擎使用。
    fn check_html_lang(&mut self, html: &str) {
        let tags = element_tags(html);
        let Some((offset, tag)) = tags.iter().find_map(|(offset, tag)| {
            raw_name(tag)
                .filter(|name| name.eq_ignore_ascii_case("html"))
                .map(|_| (*offset, *tag))
        }) else {
            return;
        };
        let ok = attr(tag, AttrName::Lang).is_some_and(|value| !value.trim().is_empty());
        if !ok {
            self.report(
                rule::HTML_MISSING_LANG,
                offset,
                "<html> 缺少 lang 属性".to_string(),
            );
        }
    }

    /// 3) 逐个标签检查链接与资源。
    fn check_tags(&mut self, page: &Page, tags: &[Tag<'_>]) {
        for (offset, tag) in tags {
            let Some(raw) = raw_name(tag) else {
                continue;
            };
            if raw.eq_ignore_ascii_case("a") {
                self.check_anchor(tag, *offset, page);
                continue;
            }
            if !ASSET_TAGS
                .iter()
                .any(|asset| raw.eq_ignore_ascii_case(asset))
            {
                continue;
            }
            let name = raw.to_ascii_lowercase();
            self.check_asset(tag, &name, *offset, page);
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
        let Some(local) = self.link_reference(&value, &parsed) else {
            return;
        };
        let local_parsed = split_ref(&local);
        let Some(resolved) = self.resolver.resolve(&local, &page.parts) else {
            self.report(
                rule::LINK_MISSING_TARGET,
                offset,
                format!("链接目标不存在：{}", local_parsed.pathname),
            );
            return;
        };
        if local_parsed.hash.is_empty() {
            return;
        }
        let is_html = resolved.last().is_some_and(|name| is_html_file_name(name));
        if !is_html {
            return;
        }
        let id = crate::refs::decode_uri_component(&local_parsed.hash);
        if !self.has_id(&resolved, &id) {
            self.report(
                rule::LINK_CROSS_ANCHOR,
                offset,
                format!("锚点不存在：{value}"),
            );
        }
    }

    /// 把链接值还原成可在站点内解析的引用。
    ///
    /// 相对与根相对链接原样返回；同源绝对 URL（线上侧栏与翻页链接就是
    /// `https://doc.bsdcn.org/…` 这种形态）按 `base_url` 的 path 前缀剥成
    /// 站内引用，同样参与目标文件与锚点检查；站外链接返回 `None`。
    fn link_reference(&self, value: &str, parsed: &Splitted) -> Option<String> {
        if parsed.scheme.is_empty() {
            if parsed.pathname.is_empty() || value.starts_with("//") {
                return None;
            }
            return Some(value.to_string());
        }
        if parsed.scheme != "http" && parsed.scheme != "https" {
            return None;
        }
        let url = Url::parse(value).ok()?;
        let mut reference = self.same_site_reference(&url)?;
        if let Some(fragment) = url.fragment() {
            reference.push('#');
            reference.push_str(fragment);
        }
        Some(reference)
    }

    /// 同源 URL → 保留 `base_url` 前缀的站内根相对引用（`/sub/guide/`）；不同源，
    /// 或越出 `base_url` 的部署子路径时返回 `None`。保留部署前缀是为了让
    /// `Resolver` 对“根相对引用必须落在部署子路径内”的检查同样覆盖绝对 URL。
    fn same_site_reference(&self, url: &Url) -> Option<String> {
        if url.origin() != self.base.origin() {
            return None;
        }
        // 不依赖尾斜杠形态：先去掉再比，`/sub` 不会把 `/submarine/` 算进来，
        // `base_url` 写成 `https://e.example/sub` 也不会拼出 `//guide/`。
        let base = self.base.path().trim_end_matches('/');
        let rest = url.path().strip_prefix(base)?;
        rest.starts_with('/').then(|| url.path().to_string())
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
        if name == "link" {
            let rel = attr(tag, AttrName::Rel).unwrap_or_default();
            if !is_subresource_link_rel(&rel) {
                // `<link rel="canonical">`、hreflang alternate、preconnect 等不是
                // 子资源：只保留危险协议检查，不要求目标落在站内/存在。见 B27。
                self.check_non_subresource_link(offset, &reference);
                return;
            }
        }
        let Some(value) = self.preparse_asset_value(offset, &reference) else {
            return;
        };
        let Some((value, parsed)) = self.classify_asset_external(name, offset, &value) else {
            return;
        };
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
        let target = self.site.path_of(&resolved);
        if self.config.integrity {
            let rel = if name == "link" {
                attr(tag, AttrName::Rel).unwrap_or_default()
            } else {
                String::new()
            };
            self.check_integrity(name, &rel, &resolved, tag, offset, &value);
        }
        if parsed.hash.is_empty() {
            return;
        }
        if target.exists() {
            let is_html = resolved.last().is_some_and(|name| is_html_file_name(name));
            let id = crate::refs::decode_uri_component(&parsed.hash);
            if is_html && !self.has_id(&resolved, &id) {
                self.report(rule::ASSET_ANCHOR, offset, format!("锚点不存在：{value}"));
            }
        } else {
            self.report(
                rule::ASSET_ANCHOR_TARGET,
                offset,
                format!("锚点目标不存在：{value}"),
            );
        }
    }

    /// 非子资源 `<link>` 只检查危险协议，其余目标不做站内约束。
    fn check_non_subresource_link(&mut self, offset: usize, reference: &str) {
        let probe = trim_js(reference);
        if !probe.is_empty()
            && !probe.starts_with('#')
            && !is_data_image(&probe)
            && is_unsafe_scheme(&probe)
        {
            self.report(
                rule::ASSET_UNSAFE_SCHEME,
                offset,
                format!("<link> 使用危险协议：{probe}"),
            );
        }
    }

    /// 统计资源引用并做空值/页内锚点/data URI 的早期过滤。
    fn preparse_asset_value(&mut self, _offset: usize, reference: &str) -> Option<String> {
        self.asset_refs = self.asset_refs.saturating_add(1);
        let value = trim_js(reference);
        if value.is_empty() || value.starts_with('#') {
            return None;
        }
        if is_data_image(&value) {
            return None;
        }
        Some(value)
    }

    /// 处理协议、外链与同源绝对 URL；返回可继续按站内解析的 `(值, 拆分结果)`。
    fn classify_asset_external(
        &mut self,
        name: &str,
        offset: usize,
        value: &str,
    ) -> Option<(String, Splitted)> {
        let mut value = value.to_string();
        let mut external: Option<Url> = None;
        if value.starts_with("//") {
            if let Ok(url) = Url::parse(&format!("https:{value}")) {
                external = Some(url);
            } else {
                self.report(
                    rule::ASSET_UNPARSABLE,
                    offset,
                    format!("<{name}> 无法解析的地址：{value}"),
                );
                return None;
            }
        }
        if is_unsafe_scheme(&value) {
            self.report(
                rule::ASSET_UNSAFE_SCHEME,
                offset,
                format!("<{name}> 使用危险协议：{value}"),
            );
            return None;
        }

        let mut parsed = split_ref(&value);
        if parsed.scheme == "http" || parsed.scheme == "https" {
            if let Ok(url) = Url::parse(&value) {
                external = Some(url);
            } else {
                self.report(
                    rule::ASSET_UNPARSABLE,
                    offset,
                    format!("<{name}> 无法解析的地址：{value}"),
                );
                return None;
            }
        }
        if let Some(url) = external {
            if let Some(mut reference) = self.same_site_reference(&url) {
                // 同源绝对 URL 是站内资源：剥成站内引用后照常检查文件存在性、
                // 图片 alt、SRI 与锚点，不再因为“看起来像外链”而整体跳过。
                if let Some(fragment) = url.fragment() {
                    reference.push('#');
                    reference.push_str(fragment);
                }
                value = reference;
                parsed = split_ref(&value);
            } else {
                if self.is_allowed_external(&url) {
                    return None;
                }
                if MEDIA_TAGS.contains(&name) {
                    self.external_media.push(value);
                    return None;
                }
                self.report(
                    rule::ASSET_EXTERNAL,
                    offset,
                    format!("<{name}> 指向站外：{value}"),
                );
                return None;
            }
        }
        if parsed.scheme == "mailto" || parsed.scheme == "tel" {
            return None;
        }
        if !parsed.scheme.is_empty() {
            self.report(
                rule::ASSET_UNKNOWN_SCHEME,
                offset,
                format!("<{name}> 未知协议：{value}"),
            );
            return None;
        }
        Some((value, parsed))
    }

    /// 校验 `integrity`。
    ///
    /// * 脚本与样式表（子资源）没有有效的 `integrity` 属性，或属性为空白，等同缺少 SRI；
    /// * `sha256`/`sha384`/`sha512-…` 摘要与本地文件逐一实算比对。比浏览器更严：
    ///   浏览器只要列表里任一摘要匹配就放行，这里任一不匹配都报，让写错的那个算法
    ///   在上线前改对，而不是靠另一个算法碰巧兜住；
    /// * 其余写法（`md5-…`、`SHA256-…`、无连字符）浏览器会整个忽略，等于白写，单独报出。
    fn check_integrity(
        &mut self,
        name: &str,
        rel: &str,
        parts: &[String],
        tag: &str,
        offset: usize,
        reference: &str,
    ) {
        // `rel` 的取值不区分大小写。
        let is_subresource = name == "script"
            || (name == "link"
                && rel
                    .split_whitespace()
                    .any(|token| token.eq_ignore_ascii_case("stylesheet")));
        let integrity = attr(tag, AttrName::Integrity).unwrap_or_default();
        let tokens: Vec<&str> = integrity.split_whitespace().collect();
        if is_subresource && tokens.is_empty() {
            self.report(
                rule::ASSET_MISSING_SRI,
                offset,
                format!("<{name}> 缺少 integrity：{reference}"),
            );
            return;
        }
        for token in tokens {
            match token.split_once('-') {
                // SRI 只定义这三个算法，且大小写敏感。
                Some((algorithm @ ("sha256" | "sha384" | "sha512"), expected)) => {
                    let Some(actual) = self.digest(parts, algorithm) else {
                        continue;
                    };
                    if actual != expected {
                        self.report(
                            rule::ASSET_INTEGRITY_MISMATCH,
                            offset,
                            format!("integrity 哈希不匹配：{reference}"),
                        );
                    }
                }
                _ => self.report(
                    rule::ASSET_INTEGRITY_UNSUPPORTED,
                    offset,
                    format!(
                        "integrity 无法识别（应为 sha256/sha384/sha512-…）：{reference} 的 `{token}`"
                    ),
                ),
            }
        }
    }

    /// 计算本地文件的 SRI 摘要（base64），按 `(文件, 算法)` 缓存避免逐页重算。
    fn digest(&mut self, parts: &[String], algorithm: &str) -> Option<String> {
        let key = (parts.join("/"), algorithm.to_string());
        if let Some(cached) = self.digests.get(&key) {
            return Some(cached.clone());
        }
        let bytes = fs::read(self.site.path_of(parts)).ok()?;
        let encoded = match algorithm {
            "sha256" => BASE64.encode(Sha256::digest(&bytes)),
            "sha384" => BASE64.encode(Sha384::digest(&bytes)),
            _ => BASE64.encode(Sha512::digest(&bytes)),
        };
        self.digests.insert(key, encoded.clone());
        Some(encoded)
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
        self.ids.get(&key).is_some_and(|set| set.contains(id))
    }

    fn ensure_ids(&mut self, parts: &[String]) {
        let key = parts.join("/");
        if self.ids.contains_key(&key) {
            return;
        }
        let path = self.site.path_of(parts);
        let text =
            fs::read(&path).map_or_default(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let ids = ids_of(&element_tags(&text))
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        self.ids.insert(key, ids);
    }
}

/// 抽取一批开始标签里所有非空的 `id`：`(id, 在页面里的字节偏移)`。
fn ids_of(tags: &[Tag<'_>]) -> Vec<(String, usize)> {
    tags.iter()
        .filter_map(|(offset, tag)| {
            let (id, at) = attr_span(tag, AttrName::Id)?;
            (!id.is_empty()).then(|| (id, offset.saturating_add(at)))
        })
        .collect()
}

/// `<link>` 中真正取回子资源、需要做同源/存在性/SRI 检查的 `rel` 取值。
/// canonical、alternate、preconnect、dns-prefetch 等指向的是元数据或外部站点，
/// 不属于子资源。
fn is_subresource_link_rel(rel: &str) -> bool {
    rel.split_whitespace().any(|token| {
        matches!(
            token.to_ascii_lowercase().as_str(),
            "stylesheet"
                | "preload"
                | "modulepreload"
                | "prefetch"
                | "icon"
                | "apple-touch-icon"
                | "mask-icon"
                | "manifest"
        )
    })
}

/// 内容不是标记的元素（HTML 的 raw text / RCDATA 元素）。
const RAW_TEXT_TAGS: [&str; 4] = ["script", "style", "textarea", "title"];

/// 逐个返回元素开始标签：`(字节偏移, `<name …>`)`。
///
/// 取代 `<([a-z][a-z0-9-]*)\b[^>]*>`：该正则在属性值出现 `>`（如
/// `title="a>b"`）时会提前截断标签，导致同标签内靠后的 `href`/`src`/`id` 全被漏检。
/// 这里按引号感知扫描，属性值里的 `>` 不再结束标签。
///
/// 与浏览器一致，下面这些位置上的 `<` 不是元素开始标签：
///
/// * 注释 `<!-- … -->`；
/// * [`RAW_TEXT_TAGS`] 的开始标签之后、对应结束标签之前的内容（那里出现的
///   `<a href=…>` 是脚本文本，不是链接）。
///
/// `</div>`、`<!DOCTYPE>`、`<?xml …?>` 与 `a < b` 之类同样跳过。找不到结束标签的
/// raw text 元素不吞掉后续内容：页面本身已经损坏，让其余检查照常进行。
fn element_tags(html: &str) -> Vec<Tag<'_>> {
    let bytes = html.as_bytes();
    let mut tags = Vec::new();
    let mut index = 0usize;
    while index.saturating_add(1) < bytes.len() {
        if byte_at(bytes, index) != Some(b'<') {
            index = index.saturating_add(1);
            continue;
        }
        // 注释到 `-->` 为止；没有结束符的注释延伸到文件尾。
        if html
            .get(index..)
            .is_some_and(|rest| rest.starts_with("<!--"))
        {
            match html
                .get(index.saturating_add(4)..)
                .and_then(|rest| rest.find("-->"))
            {
                Some(end) => {
                    index = index
                        .saturating_add(4)
                        .saturating_add(end)
                        .saturating_add(3);
                }
                None => break,
            }
            continue;
        }
        let start = index;
        let Some(next) = byte_at(bytes, index.saturating_add(1)) else {
            break;
        };
        if !next.is_ascii_alphabetic() {
            index = index.saturating_add(1);
            continue;
        }
        let mut cursor = index.saturating_add(1);
        while byte_at(bytes, cursor)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            cursor = cursor.saturating_add(1);
        }
        let name = html.get(start.saturating_add(1)..cursor).unwrap_or("");
        let mut quote: Option<u8> = None;
        while let Some(byte) = byte_at(bytes, cursor) {
            match quote {
                Some(open) => {
                    if byte == open {
                        quote = None;
                    }
                }
                None => match byte {
                    b'"' | b'\'' => quote = Some(byte),
                    b'>' => break,
                    _ => {}
                },
            }
            cursor = cursor.saturating_add(1);
        }
        if cursor >= bytes.len() {
            break;
        }
        let Some(tag) = html.get(start..=cursor) else {
            break;
        };
        tags.push((start, tag));
        index = cursor.saturating_add(1);
        if RAW_TEXT_TAGS
            .iter()
            .any(|raw| name.eq_ignore_ascii_case(raw))
            && let Some(close) = html.get(index..).and_then(|rest| closing_tag(rest, name))
        {
            index = index.saturating_add(close);
        }
    }
    tags
}

/// 在 `rest` 里查找 `</name`（大小写不敏感）并返回它的偏移。
///
/// `name` 之后必须紧跟 `>`、`/` 或空白，`</titlex>` 不会被当成 `</title>`。
fn closing_tag(rest: &str, name: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let needle_len = name.len();
    let mut index = 0usize;
    while index
        .checked_add(2)
        .and_then(|value| value.checked_add(needle_len))
        .is_some_and(|end| end < bytes.len())
    {
        if byte_at(bytes, index) == Some(b'<')
            && byte_at(bytes, index.saturating_add(1)) == Some(b'/')
        {
            let start = index.saturating_add(2);
            let end = start.saturating_add(needle_len);
            if let (Some(candidate), Some(after)) = (bytes.get(start..end), byte_at(bytes, end))
                && candidate.eq_ignore_ascii_case(name.as_bytes())
                && (after == b'>' || after == b'/' || after.is_ascii_whitespace())
            {
                return Some(index);
            }
        }
        index = index.saturating_add(1);
    }
    None
}

/// 从 `<tag …>` 里取出标签名（原样大小写，不含 `<`）。
fn raw_name(tag: &str) -> Option<&str> {
    let rest = tag.strip_prefix('<')?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(rest.len());
    if end == 0 { None } else { rest.get(..end) }
}

/// `h1`..`h6` 的开始标签 → 层级；`h7`、`h1-x` 这类自定义元素不算标题。
fn heading_level(tag: &str) -> Option<usize> {
    let name = raw_name(tag)?.as_bytes();
    if name.len() != 2 {
        return None;
    }
    let first = name.first()?;
    let second = name.get(1)?;
    if !first.eq_ignore_ascii_case(&b'h') {
        return None;
    }
    match second {
        b'1'..=b'6' => Some(usize::from(second.saturating_sub(b'0'))),
        _ => None,
    }
}

/// 文件名是否以字面小写 `.html` 结尾（大小写敏感）。
fn is_html_file_name(name: &str) -> bool {
    Path::new(name).extension().and_then(|ext| ext.to_str()) == Some("html")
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
        Config::default()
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
    fn attr_reads_double_single_and_unquoted_forms() {
        assert_eq!(attr("<i id=\"a\">", AttrName::Id), Some("a".to_string()));
        assert_eq!(attr("<i id='a'>", AttrName::Id), Some("a".to_string()));
        assert_eq!(attr("<i ID = a>", AttrName::Id), Some("a".to_string()));
        // 与浏览器分词器一致：无引号值里的 `/` 属于值本身，不是自闭合标志。
        assert_eq!(attr("<i id=a/>", AttrName::Id), Some("a/".to_string()));
        // 前缀相近的属性名不算。
        assert_eq!(attr("<i data-id=\"a\">", AttrName::Id), None);
        assert_eq!(attr("<a xhref=\"a\">", AttrName::Href), None);
        // 属性值里的 `>` 不截断标签，排在其后的属性照样读得到。
        assert_eq!(
            attr("<a title=\"a>b\" href=\"/x/\">", AttrName::Href),
            Some("/x/".to_string())
        );
    }

    #[test]
    fn heading_level_accepts_only_h1_to_h6() {
        assert_eq!(heading_level("<h1>"), Some(1));
        assert_eq!(heading_level("<H6 class=\"x\">"), Some(6));
        assert_eq!(heading_level("<h7>"), None);
        // 旧正则 `<h([1-6])\b` 会把 `<h1-x` 当成 h1。
        assert_eq!(heading_level("<h1-x>"), None);
        assert_eq!(heading_level("<header>"), None);
    }

    #[test]
    fn scanner_returns_only_element_start_tags() {
        let html = "<!DOCTYPE html><?xml version=\"1.0\"?><html lang=\"zh-CN\">\n\
                    <!-- <i id=\"c\"> --><body>a < b && c > d</body><br/><x-1/><h1-x></h1-x>";
        let tags: Vec<&str> = element_tags(html).into_iter().map(|(_, tag)| tag).collect();
        assert_eq!(
            tags,
            vec![
                "<html lang=\"zh-CN\">",
                "<body>",
                "<br/>",
                "<x-1/>",
                "<h1-x>",
            ]
        );
    }

    #[test]
    fn scanner_skips_raw_text_until_the_matching_end_tag() {
        let html = "<title>a<b</title><SCRIPT type=\"json\">{\"s\":\"</X>\"}</sCrIpT>\
                    <textarea></textarea></textarea><style>x</style><p>";
        let tags: Vec<&str> = element_tags(html).into_iter().map(|(_, tag)| tag).collect();
        assert_eq!(
            tags,
            vec![
                "<title>",
                "<SCRIPT type=\"json\">",
                "<textarea>",
                "<style>",
                "<p>",
            ]
        );
    }

    #[test]
    fn scanner_keeps_scanning_after_an_unclosed_raw_text_element() {
        // 结束标签缺失时页面已经损坏；不吞掉后续内容，让其余检查照常进行。
        let html = "<script>var a = 1;<p id=\"after\"></p><a href=\"/missing/\">x</a>";
        let tags: Vec<&str> = element_tags(html).into_iter().map(|(_, tag)| tag).collect();
        assert_eq!(
            tags,
            vec!["<script>", "<p id=\"after\">", "<a href=\"/missing/\">"]
        );
    }

    #[test]
    fn closing_tag_requires_the_exact_name() {
        assert_eq!(closing_tag("x</TITLE>y", "title"), Some(1));
        assert_eq!(closing_tag("</title >", "title"), Some(0));
        assert_eq!(closing_tag("</title/>", "title"), Some(0));
        assert_eq!(closing_tag("</titlex></title>", "title"), Some(9));
        assert_eq!(closing_tag("</title", "title"), None);
        assert_eq!(closing_tag("no end", "title"), None);
    }

    #[test]
    fn heading_rules_report_count_and_skipped_levels() {
        let with_h1 = fixture(&[("index.html", "<h1>t</h1><h3>x</h3><h3>y</h3>")]);
        let (issues, _, _) = scan(&with_h1, "index.html");
        let rules: Vec<&str> = issues.iter().map(|issue| issue.rule).collect();
        assert!(rules.contains(&rule::HEADING_ORDER));
        assert_eq!(
            issues
                .iter()
                .find(|issue| issue.rule == rule::HEADING_ORDER)
                .map(|issue| issue.detail.as_str()),
            Some("标题层级从 h1 跳到 h3")
        );

        // A page whose first heading is h3 already gets HEADING_COUNT; it must
        // not also claim a nonexistent h1 -> h3 jump.
        let no_h1 = fixture(&[("index.html", "<h3>x</h3><h3>y</h3>")]);
        let (issues, _, _) = scan(&no_h1, "index.html");
        let rules: Vec<&str> = issues.iter().map(|issue| issue.rule).collect();
        assert!(rules.contains(&rule::HEADING_COUNT));
        assert!(!rules.contains(&rule::HEADING_ORDER));

        // A complete document without any heading still needs exactly one h1.
        let zero = fixture(&[(
            "index.html",
            "<!DOCTYPE html><html lang=\"en\"><head><title>t</title></head><body><p>x</p></body></html>",
        )]);
        let (issues, _, _) = scan(&zero, "index.html");
        assert!(issues.iter().any(|issue| {
            issue.rule == rule::HEADING_COUNT && issue.detail == "应有 1 个 h1，实际 0 个"
        }));
    }

    #[test]
    fn headings_inside_escaped_samples_are_text_but_unescaped_ones_are_elements() {
        // 转义后的示例代码是文本，不算标题。
        let escaped = fixture(&[(
            "index.html",
            "<h1>real</h1><pre><code>&lt;h1&gt;</code></pre>",
        )]);
        let (issues, _, _) = scan(&escaped, "index.html");
        assert!(
            issues.iter().all(|issue| issue.rule != rule::HEADING_COUNT),
            "只有一个真实 h1，示例里的已转义"
        );

        // 未转义的 `<pre><h1>` 在浏览器里就是真实的 h1 元素，照样计数。
        let raw_fixture = fixture(&[("index.html", "<h1>real</h1><pre><h1>raw</h1></pre>")]);
        let (issues, _, _) = scan(&raw_fixture, "index.html");
        assert!(issues.iter().any(|issue| issue.rule == rule::HEADING_COUNT));
    }

    #[test]
    fn duplicate_attributes_on_one_element_are_reported() {
        let fixture = fixture(&[(
            "index.html",
            "<h1>Title</h1>\
             <div data-pagefind-meta=\"date:1\" data-pagefind-meta=\"description:x\"></div>\
             <p title=\"a=b\" title='c'></p>",
        )]);
        let (issues, _, _) = scan(&fixture, "index.html");
        let duplicates: Vec<_> = issues
            .iter()
            .filter(|issue| issue.rule == rule::HTML_DUPLICATE_ATTRIBUTE)
            .collect();
        assert_eq!(duplicates.len(), 2, "{issues:?}");
        assert!(
            duplicates
                .iter()
                .all(|issue| issue.detail.contains("属性重复"))
        );
    }

    #[test]
    fn markup_inside_comments_and_raw_text_is_not_an_element() {
        // 浏览器不会把注释或 script/style/title/textarea 的内容解析成元素，
        // 其中的标题、链接与资源都不该参与审计；raw text 结束后的标记照常检查。
        let fixture = fixture(&[
            (
                "index.html",
                "<h1>real</h1>\
                 <!-- <h1>c</h1><a href=\"/missing/\">c</a><img src=\"/missing.png\"> -->\
                 <script>var sample = '<h1>s</h1><a href=\"/missing/\">s</a><img src=\"/missing.png\">';</script>\
                 <style>.x > a[href=\"/missing/\"] {}</style>\
                 <title><h1>t</h1></title>\
                 <textarea><a href=\"/missing/\">x</a></textarea>",
            ),
            (
                "after.html",
                "<h1>real</h1><script>var a = 1;</script><a href=\"/missing/\">after</a>",
            ),
        ]);
        let (issues, refs, _) = scan(&fixture, "index.html");
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(refs, 0);

        let (issues, _, _) = scan(&fixture, "after.html");
        assert_eq!(
            issues.iter().map(|issue| issue.rule).collect::<Vec<_>>(),
            vec![rule::LINK_MISSING_TARGET]
        );
    }

    #[test]
    fn tags_with_gt_inside_attribute_values_are_not_truncated() {
        let fixture = fixture(&[(
            "index.html",
            "<h2 title=\"a>b\" id=\"dup\"></h2>\
             <p title=\"x>y\" id=\"dup\"></p>\
             <a title=\"1>0\" href=\"/missing/\">truncated</a>\
             <img alt=\"x>y\" src=\"/missing.png\">",
        )]);
        let (issues, refs, _) = scan(&fixture, "index.html");
        assert_eq!(refs, 1);
        assert_eq!(
            issues.iter().map(|issue| issue.rule).collect::<Vec<_>>(),
            vec![
                rule::HEADING_COUNT,
                rule::DUPLICATE_ID,
                rule::LINK_MISSING_TARGET,
                rule::ASSET_MISSING_FILE,
            ]
        );
    }

    #[test]
    fn ids_in_every_quote_form_join_duplicate_and_anchor_checks() {
        let fixture = fixture(&[(
            "index.html",
            "<h1 id='top'></h1><p id=top></p><a href=\"#top\">ok</a><a href=\"#TOP\">bad</a>",
        )]);
        let (issues, _, _) = scan(&fixture, "index.html");
        assert_eq!(
            issues.iter().map(|issue| issue.rule).collect::<Vec<_>>(),
            vec![rule::DUPLICATE_ID, rule::LINK_SELF_ANCHOR]
        );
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
            ("guide/index.html", r#"<h1 id="intro">x</h1>"#),
            (
                "link.html",
                r#"<h1>t</h1><a href="/guide/#intro">ok</a><a href="/guide/#nope">bad</a>"#,
            ),
        ]);
        let (issues, _, _) = scan(&fixture, "index.html");
        assert_eq!(
            issues.first().map(|issue| issue.detail.clone()),
            Some("页内锚点不存在：#nope".to_string())
        );

        let (issues, _, _) = scan(&fixture, "link.html");
        assert!(
            issues
                .iter()
                .any(|issue| issue.rule == rule::LINK_CROSS_ANCHOR)
        );
        assert!(
            !issues
                .iter()
                .any(|issue| issue.rule == rule::LINK_MISSING_TARGET)
        );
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
    fn same_origin_absolute_urls_are_checked_against_the_site() {
        // 线上侧栏与翻页链接是 `https://doc.bsdcn.org/…` 形态：同源绝对 URL 必须回落到
        // 站内检查。旧实现在这里整体跳过，文件缺失、SRI 失配、锚点失效都发现不了。
        let fixture = fixture(&[
            (
                "index.html",
                "<h1>x</h1>\
                 <script src=\"http://localhost:1111/js/missing.js\"></script>\
                 <script src=\"http://localhost:1111/js/a.js\" integrity=\"sha256-AAAA\"></script>\
                 <a href=\"http://localhost:1111/guide/#nope\">bad</a>\
                 <a href=\"http://localhost:1111/guide/#intro\">ok</a>",
            ),
            ("js/a.js", "abc"),
            ("guide/index.html", "<h1 id=\"intro\">x</h1>"),
        ]);
        let (issues, refs, _) = scan(&fixture, "index.html");
        assert_eq!(refs, 2);
        assert_eq!(
            issues.iter().map(|issue| issue.rule).collect::<Vec<_>>(),
            vec![
                rule::ASSET_MISSING_FILE,
                rule::ASSET_INTEGRITY_MISMATCH,
                rule::LINK_CROSS_ANCHOR,
            ]
        );
    }

    #[test]
    fn same_site_fallback_respects_the_base_url_sub_path() {
        // 子路径部署：产物在站点根，base_url 带子路径；站内绝对链接以 `/sub/` 开头。
        let fixture = fixture(&[
            (
                "index.html",
                "<h1>x</h1>\
                 <a href=\"http://localhost:1111/sub/guide/#intro\">inside</a>\
                 <a href=\"http://localhost:1111/other/\">outside-base</a>\
                 <a href=\"http://localhost:1111/submarine/\">lookalike</a>\
                 <a href=\"http://other.example/sub/guide/\">other-origin</a>",
            ),
            ("guide/index.html", "<h1 id=\"intro\">x</h1>"),
        ]);
        let sub = Url::parse("http://localhost:1111/sub/").expect("base");
        let mut audit = HtmlAudit::new(&fixture.site, &sub, &fixture.config);
        let page = Page {
            path: fixture.site.path_of(&["index.html".to_string()]),
            parts: vec!["index.html".to_string()],
        };
        audit.scan(&page, &fs::read_to_string(&page.path).expect("read page"));
        assert!(audit.issues.is_empty(), "{:?}", audit.issues);

        // base_url 不带尾斜杠也不会拼出 `//guide/`；前缀相近的路径与异源都不算站内。
        let url = |value: &str| Url::parse(value).expect("url");
        let flat = Url::parse("http://localhost:1111/sub").expect("base");
        let audit = HtmlAudit::new(&fixture.site, &flat, &fixture.config);
        assert_eq!(
            audit
                .same_site_reference(&url("http://localhost:1111/sub/guide/"))
                .as_deref(),
            Some("/sub/guide/")
        );
        assert_eq!(
            audit
                .same_site_reference(&url("http://localhost:1111/sub/"))
                .as_deref(),
            Some("/sub/")
        );
        assert_eq!(
            audit.same_site_reference(&url("http://localhost:1111/submarine/")),
            None
        );
        assert_eq!(
            audit.same_site_reference(&url("http://localhost:1111/sub")),
            None
        );
        assert_eq!(
            audit.same_site_reference(&url("http://other.example/sub/a/")),
            None
        );
    }

    /// `sha256("abc")` 的 base64，取自公开测试向量，不依赖被测代码算出。
    const SHA256_ABC: &str = "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=";

    fn rules_of(fixture: &Fixture) -> Vec<&'static str> {
        let (issues, _, _) = scan(fixture, "index.html");
        issues.iter().map(|issue| issue.rule).collect()
    }

    /// 一个带 `integrity` 的脚本，引用内容为 `abc` 的 `/js/a.js`。
    fn script_with_integrity(integrity: &str) -> Fixture {
        fixture(&[
            (
                "index.html",
                &format!("<h1>x</h1><script src=\"/js/a.js\" integrity=\"{integrity}\"></script>"),
            ),
            ("js/a.js", "abc"),
        ])
    }

    #[test]
    fn integrity_matches_the_real_file_digest() {
        let sha384 = BASE64.encode(Sha384::digest(b"abc"));
        let sha512 = BASE64.encode(Sha512::digest(b"abc"));
        for integrity in [
            format!("sha256-{SHA256_ABC}"),
            format!("sha384-{sha384}"),
            format!("sha512-{sha512}"),
            // 多算法列表全部正确时通过。
            format!("sha256-{SHA256_ABC} sha512-{sha512}"),
        ] {
            let rules = rules_of(&script_with_integrity(&integrity));
            assert!(rules.is_empty(), "{integrity}: {rules:?}");
        }
    }

    #[test]
    fn integrity_mismatch_and_unusable_values_are_reported() {
        // 摘要对不上：浏览器会拒绝加载整个资源，上线前必须发现。
        assert_eq!(
            rules_of(&script_with_integrity(&format!("sha256-{SHA256_ABC}x"))),
            vec![rule::ASSET_INTEGRITY_MISMATCH]
        );
        // 多算法里只要有一个写错就报（比浏览器严，见 `check_integrity` 的说明）。
        assert_eq!(
            rules_of(&script_with_integrity(&format!(
                "sha256-{SHA256_ABC} sha384-wrong"
            ))),
            vec![rule::ASSET_INTEGRITY_MISMATCH]
        );
        // 空值等于没有 SRI。
        assert_eq!(
            rules_of(&script_with_integrity("")),
            vec![rule::ASSET_MISSING_SRI]
        );
        assert_eq!(
            rules_of(&script_with_integrity("   ")),
            vec![rule::ASSET_MISSING_SRI]
        );
        // 浏览器不识别的写法等于白写：算法名不在 SRI 之列、大小写不符、没有连字符。
        for integrity in [
            format!("md5-{SHA256_ABC}"),
            format!("SHA256-{SHA256_ABC}"),
            "s".to_string(),
        ] {
            assert_eq!(
                rules_of(&script_with_integrity(&integrity)),
                vec![rule::ASSET_INTEGRITY_UNSUPPORTED],
                "{integrity}"
            );
        }
    }

    #[test]
    fn integrity_on_links_depends_on_rel() {
        let link = |attrs: &str| {
            fixture(&[
                ("index.html", &format!("<h1>x</h1><link {attrs}>")),
                ("fonts/a.woff2", "abc"),
                ("css/a.css", ""),
            ])
        };
        // 预加载字体不是子资源：不强制 SRI，写了正确的摘要也通过。
        assert!(
            rules_of(&link("rel=\"preload\" as=\"font\" href=\"/fonts/a.woff2\"")).is_empty(),
            "预加载字体不是子资源，不强制 SRI"
        );
        assert!(
            rules_of(&link(&format!(
                "rel=\"preload\" as=\"font\" href=\"/fonts/a.woff2\" integrity=\"sha256-{SHA256_ABC}\""
            )))
            .is_empty(),
            "正确摘要的预加载字体应通过"
        );
        // 但写了无法识别的摘要照样指出。
        assert_eq!(
            rules_of(&link(
                "rel=\"preload\" as=\"font\" href=\"/fonts/a.woff2\" integrity=\"md5-abc\""
            )),
            vec![rule::ASSET_INTEGRITY_UNSUPPORTED]
        );
        // 样式表按子资源对待：缺失即报；`rel` 的大小写与多余空格不影响判定。
        for rel in ["stylesheet", "STYLESHEET ", " alternate stylesheet"] {
            assert_eq!(
                rules_of(&link(&format!("rel=\"{rel}\" href=\"/css/a.css\""))),
                vec![rule::ASSET_MISSING_SRI],
                "rel={rel:?}"
            );
        }
    }

    #[test]
    fn missing_alt_and_missing_sri_are_reported() {
        let fixture = fixture(&[
            (
                "index.html",
                "<h1>x</h1><img src=\"/logo.svg\"><script src=\"/js/a.js\"></script><link rel=\"stylesheet\" href=\"/css/a.css\">",
            ),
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
        assert!(issues.is_empty(), "data:image 不应报问题");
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
