//! 审计结果的内部表示与 JSON 报告。
//!
//! 人类可读输出必须与 `bin/audit-build.ts` 一致：
//!
//! * 单条问题 = `<相对站点根的路径>: <detail>`；
//! * 失败时 stderr 先打印 `构建产物审计失败，共 N 项：`，随后最多 100 条
//!   `  - <上面那行>`，超出部分打印 `  ……另有 M 项`。
//!
//! `detail` 的文案逐字照抄 TS 版，只有 JSON 报告是新增的。

use std::collections::BTreeMap;

use serde::Serialize;

/// 规则编号。`--json` 报告里的 `rule` 字段即取这些值，供 CI 做稳定匹配。
pub(crate) mod rule {
    /// 页面 h1 数量不为 1。
    pub(crate) const HEADING_COUNT: &str = "html/heading-count";
    /// 标题层级跳级。
    pub(crate) const HEADING_ORDER: &str = "html/heading-order";
    /// 同一页面内 id 重复。
    pub(crate) const DUPLICATE_ID: &str = "html/duplicate-id";
    /// 同一开始标签内属性名重复。
    pub(crate) const HTML_DUPLICATE_ATTRIBUTE: &str = "html/duplicate-attribute";
    /// 页面缺少 `<title>`。
    pub(crate) const HTML_MISSING_TITLE: &str = "html/missing-title";
    /// 页面 `<title>` 超过 1 个。
    pub(crate) const HTML_MULTIPLE_TITLE: &str = "html/multiple-title";
    /// `<html>` 缺少 `lang` 属性。
    pub(crate) const HTML_MISSING_LANG: &str = "html/missing-lang";
    /// `<a>` 的 href 使用 <javascript:/vbscript:/file>:。
    pub(crate) const LINK_UNSAFE_SCHEME: &str = "link/unsafe-scheme";
    /// `<a href="#x">` 的页内锚点不存在。
    pub(crate) const LINK_SELF_ANCHOR: &str = "link/self-anchor-missing";
    /// 内部链接目标文件不存在。
    pub(crate) const LINK_MISSING_TARGET: &str = "link/missing-target";
    /// 内部链接目标页里没有该锚点。
    pub(crate) const LINK_CROSS_ANCHOR: &str = "link/cross-anchor-missing";
    /// 资源地址无法解析。
    pub(crate) const ASSET_UNPARSABLE: &str = "asset/unparsable-url";
    /// 资源使用危险协议。
    pub(crate) const ASSET_UNSAFE_SCHEME: &str = "asset/unsafe-scheme";
    /// 脚本/样式等主题资源指向站外。
    pub(crate) const ASSET_EXTERNAL: &str = "asset/external";
    /// 资源使用未知协议。
    pub(crate) const ASSET_UNKNOWN_SCHEME: &str = "asset/unknown-scheme";
    /// 资源引用的本地文件不存在。
    pub(crate) const ASSET_MISSING_FILE: &str = "asset/missing-file";
    /// `<img>` 缺少 alt 属性。
    pub(crate) const ASSET_IMG_ALT: &str = "asset/img-missing-alt";
    /// 开启 SRI 时本地脚本/样式缺少 integrity。
    pub(crate) const ASSET_MISSING_SRI: &str = "asset/missing-integrity";
    /// `integrity` 声明与本地文件的真实摘要不一致。
    pub(crate) const ASSET_INTEGRITY_MISMATCH: &str = "asset/integrity-mismatch";
    /// `integrity` 里的摘要写法浏览器不识别（算法不是 sha256/384/512，或大小写不符）。
    pub(crate) const ASSET_INTEGRITY_UNSUPPORTED: &str = "asset/unsupported-integrity";
    /// 带 #hash 的资源的锚点目标不存在。
    pub(crate) const ASSET_ANCHOR_TARGET: &str = "asset/anchor-target-missing";
    /// 带 #hash 的资源的锚点不存在。
    pub(crate) const ASSET_ANCHOR: &str = "asset/anchor-missing";
    /// CSS 里的地址无法解析。
    pub(crate) const CSS_UNPARSABLE: &str = "css/unparsable-url";
    /// CSS 引用指向站外。
    pub(crate) const CSS_EXTERNAL: &str = "css/external";
    /// CSS 引用使用未知协议。
    pub(crate) const CSS_UNKNOWN_SCHEME: &str = "css/unknown-scheme";
    /// CSS 引用路径越出站点目录。
    pub(crate) const CSS_PATH_ESCAPE: &str = "css/path-escape";
    /// CSS 引用的本地文件不存在。
    pub(crate) const CSS_MISSING_FILE: &str = "css/missing-file";
    /// `zola.toml` 的 `base_url` 无法解析。
    pub(crate) const CONFIG_BASE_URL: &str = "config/invalid-base-url";
    /// `zola.toml` 不是合法 TOML。
    pub(crate) const CONFIG_INVALID_TOML: &str = "config/invalid-toml";
    /// 站点目录里没有 HTML。
    pub(crate) const SITE_NO_HTML: &str = "site/no-html";
    /// RSS/Atom 订阅文件缺少 `<title>`。
    pub(crate) const FEED_MISSING_TITLE: &str = "feed/missing-title";
    /// RSS/Atom 订阅文件缺少 `<link>`。
    pub(crate) const FEED_MISSING_LINK: &str = "feed/missing-link";
    /// RSS 订阅文件缺少 `<description>`。
    pub(crate) const FEED_MISSING_DESCRIPTION: &str = "feed/missing-description";
    /// Atom 订阅文件缺少 `<updated>`。
    pub(crate) const FEED_MISSING_UPDATED: &str = "feed/missing-updated";
    /// RFC 4287 §4.1.1/§4.2.1：Atom 必须有作者（feed 级或每个 entry）。
    pub(crate) const FEED_MISSING_AUTHOR: &str = "feed/missing-author";
    /// RSS/Atom 订阅文件没有任何 `<item>`/`<entry>`。
    pub(crate) const FEED_EMPTY: &str = "feed/empty";
    /// 订阅文件无法读取。
    pub(crate) const FEED_UNREADABLE: &str = "feed/unreadable";

    /// `--strict`：`<!DOCTYPE` 前存在内容。
    pub(crate) const STRICT_DOCTYPE_FIRST: &str = "html/doctype-first";
    /// `--strict`：`<html class="">` 空属性。
    pub(crate) const STRICT_EMPTY_CLASS: &str = "html/no-empty-class";
    /// `--strict`：产物含 CRLF 行尾。
    pub(crate) const STRICT_LINE_ENDINGS: &str = "html/line-endings";
}

/// 一条审计问题。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Issue {
    /// 规则编号（见 [`rule`]）。
    pub rule: &'static str,
    /// 相对站点根的路径，统一用 `/` 分隔，保证跨平台输出一致。
    pub file: String,
    /// 行号（1 起）；无法定位时为 `null`。
    pub line: Option<usize>,
    /// 与 TS 版逐字一致的说明文案。
    pub detail: String,
    /// 固定为 `error`（本工具只产出错误级问题）。
    pub severity: &'static str,
}

impl Issue {
    /// 构造一条问题。
    pub(crate) fn new(
        rule: &'static str,
        file: impl Into<String>,
        line: Option<usize>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            rule,
            file: file.into(),
            line,
            detail: detail.into(),
            severity: "error",
        }
    }

    /// 人类可读的一行：`<file>: <detail>`。
    pub(crate) fn to_line(&self) -> String {
        format!("{}: {}", self.file, self.detail)
    }
}

/// 一份审计报告。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Report {
    /// 被审计的站点目录（原样输出，便于日志里定位）。
    pub site: String,
    /// 读取的配置文件路径。
    pub config: String,
    /// `zola.toml` 的 `base_url` 原文。
    pub base_url: String,
    /// `base_url` 的 pathname，内部链接的站点根前缀。
    pub base_path: String,
    /// 是否要求本地脚本/样式带 integrity。
    pub integrity: bool,
    /// 是否放行显式配置的 Google Analytics 外联。
    pub allow_ga: bool,
    /// 是否开启了 `--strict` 规范规则。
    pub strict: bool,
    /// 页面（.html）数量。
    pub pages: usize,
    /// 样式表（.css）数量。
    pub stylesheets: usize,
    /// 计入的资源引用数（`tagCount`）。
    pub asset_refs: usize,
    /// 正文里的站外媒体（作者内容，只提示不阻断）。
    pub external_media: usize,
    /// 规则命中统计，键已排序。
    pub by_rule: BTreeMap<String, usize>,
    /// 全部问题，按发现顺序（遍历目录已排序，因此顺序确定）。
    pub issues: Vec<Issue>,
}

impl Report {
    /// 问题总数。
    pub(crate) fn error_count(&self) -> usize {
        self.issues.len()
    }

    /// 成功摘要行（与 TS 版逐字一致）。
    pub(crate) fn success_line(&self) -> String {
        format!(
            "构建产物审计通过：{} 页、{} 个样式表、{} 个资源引用；无外联，锚点、alt 与 SRI 正常。",
            self.pages, self.stylesheets, self.asset_refs
        )
    }

    /// 站外媒体提示行。
    pub(crate) fn media_line(&self) -> String {
        format!(
            "  提示：正文引用了 {} 处站外媒体（作者内容，不阻断）",
            self.external_media
        )
    }

    /// 序列化为 JSON（缩进 2 空格，结尾带换行）。
    pub(crate) fn to_json(&self) -> Result<String, serde_json::Error> {
        let mut json = serde_json::to_string_pretty(self)?;
        json.push('\n');
        Ok(json)
    }
}

/// 统计各规则的命中次数（键排序，保证输出确定）。
pub(crate) fn count_by_rule(issues: &[Issue]) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for issue in issues {
        let count = counts.entry(issue.rule.to_string()).or_insert(0);
        *count = count.saturating_add(1);
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_renders_like_the_typescript_version() {
        let issue = Issue::new(
            rule::DUPLICATE_ID,
            "guide/index.html",
            Some(12),
            "id 重复：main",
        );
        assert_eq!(issue.to_line(), "guide/index.html: id 重复：main");
        assert_eq!(issue.severity, "error");
    }

    #[test]
    fn counts_are_sorted_by_rule() {
        let issues = vec![
            Issue::new(rule::CSS_MISSING_FILE, "a.css", None, "x"),
            Issue::new(rule::DUPLICATE_ID, "a.html", None, "y"),
            Issue::new(rule::CSS_MISSING_FILE, "b.css", None, "z"),
        ];
        let counts = count_by_rule(&issues);
        let keys: Vec<&String> = counts.keys().collect();
        assert_eq!(keys, vec!["css/missing-file", "html/duplicate-id"]);
        assert_eq!(counts.get("css/missing-file"), Some(&2));
    }

    #[test]
    fn json_report_is_stable() {
        let report = Report {
            site: "public".to_string(),
            config: "zola.toml".to_string(),
            base_url: "http://localhost:1111".to_string(),
            base_path: "/".to_string(),
            integrity: true,
            allow_ga: false,
            strict: false,
            pages: 1,
            stylesheets: 1,
            asset_refs: 2,
            external_media: 0,
            by_rule: BTreeMap::new(),
            issues: vec![],
        };
        let first = report.to_json().expect("序列化");
        let second = report.to_json().expect("序列化");
        assert_eq!(first, second);
        assert!(first.ends_with("}\n"));
        assert!(first.contains("\"pages\": 1"));
    }
}
