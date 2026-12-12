#!/usr/bin/env bun
/**
 * test-theme — build small fixture sites and assert the behaviours that are
 * easy to break: nav groups/activeMatch, outline=false, sidebar collapsed +
 * active trail, site footer, home layout, badge, SRI, and the converter's
 * path/scheme guards.
 *
 *   bun run bin/test-theme.ts
 *
 * Fixtures live in .cache/theme-tests (ignored). ZOLA may point at the binary;
 * otherwise `zola` on PATH or ../tools/zola.exe is used.
 */
import fs from "node:fs";
import path from "node:path";
import { normalizeAnchors } from "./lib/content-fixes";
import { loadFontSubsets, pagePreloadSubsets, renderedMarkdownText, subsetsForText } from "./lib/font-subsets";

const root = path.dirname(path.dirname(Bun.fileURLToPath(import.meta.url)));
const work = path.join(root, ".cache", "theme-tests");
const zola = process.env.ZOLA || Bun.which("zola") || path.join(root, "..", "tools", "zola.exe");
const themeName = "zola-vitepress-theme";

if (!fs.existsSync(zola)) {
  console.error(`zola not found: ${zola}`);
  process.exit(1);
}

fs.rmSync(work, { recursive: true, force: true });
fs.mkdirSync(work, { recursive: true });

let failures = 0;
function check(name: string, ok: boolean, detail = "") {
  if (ok) {
    console.log(`ok   ${name}`);
  } else {
    failures++;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
  }
}

function write(site: string, rel: string, text: string) {
  const file = path.join(work, site, rel);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
}

function linkTheme(site: string) {
  const dir = path.join(work, site, "themes");
  fs.mkdirSync(dir, { recursive: true });
  fs.symlinkSync(root, path.join(dir, themeName), process.platform === "win32" ? "junction" : "dir");
}

function run(args: string[], cwd: string) {
  const proc = Bun.spawnSync(args, { cwd, stdout: "pipe", stderr: "pipe" });
  return {
    code: proc.exitCode ?? 1,
    out: proc.stdout.toString(),
    err: proc.stderr.toString()
  };
}

function build(site: string) {
  const result = run([zola, "build", "--force"], path.join(work, site));
  check(`build ${site}`, result.code === 0, result.err.trim());
  return result;
}

/* -------------------------------------------------------------------------
 * Fixture-less checks: mapping first-screen text to vendored font subsets.
 * ---------------------------------------------------------------------- */
const fontCss = path.join(root, "static", "css", "fonts.css");
const fontSubsets = loadFontSubsets(fontCss);
check("font subsets: @font-face table parsed", fontSubsets.length >= 259, String(fontSubsets.length));
check("font subsets: fullwidth question mark maps to 256", subsetsForText("？", fontSubsets).includes(256));
check("font subsets: 伯 maps to 6", subsetsForText("伯", fontSubsets).includes(6));
check(
  "font subsets: default preloads are not repeated per page",
  !pagePreloadSubsets(fontCss, "？").includes(256),
);
check(
  "font subsets: fenced code is ignored",
  subsetsForText(renderedMarkdownText("```\n伯？\n```"), fontSubsets).length === 0,
);

function page(site: string, rel: string) {
  return fs.existsSync(path.join(work, site, "public", rel))
    ? fs.readFileSync(path.join(work, site, "public", rel), "utf8")
    : "";
}

// 只取侧栏 `<nav>` 内部的片段：页内翻页链接、导航栏与页脚不在其中，
// 下面的链接计数不会被它们干扰。
function sidebarNav(html: string) {
  const start = html.indexOf('id="VPSidebarNav"');
  if (start < 0) return "";
  const end = html.indexOf("</nav>", start);
  return html.slice(start, end < 0 ? undefined : end);
}

function count(text: string, needle: string) {
  return text.split(needle).length - 1;
}

/* -------------------------------------------------------------------------
 * Fixture: nav group, outline=false, collapsed sidebar, footer, home, badge.
 * ----------------------------------------------------------------------- */
const site = "site";
write(site, "zola.toml", `base_url = "http://example.com/"
title = "Fixture"
compile_sass = false
theme = "${themeName}"
generate_feeds = false

[extra]
site_title = "Fixture"
show_site_title = false
logo = "logo.svg"
logo_dark = "logo.svg"
footer = { message = "Footer message", copyright = "Copyright 2026" }
feed_url = "javascript:alert('feed')"
analytics_google = "</script><script>alert('ga')</script>"
not_found = { code = "404 - 页面未找到", title = "页面未找到", quote = "哎呀", link_text = "返回首页", link = "java\tscript:alert('tab-bypass')", link_label = "go to home" }
nav = [
  { text = "Guide", activeMatch = "^/guide/", items = [
    { text = "A", link = "@/guide/a.md" },
    { text = "B", link = "@/guide/b.md" }
  ] },
  { text = "Home", link = "@/_index.md" }
]
pagefind = false
social_links = [{ icon = "rss", link = "/", label = "RSS" }]
`);
write(site, "static/logo.svg", '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"></svg>\n');
write(site, "content/_index.md", `+++
title = "Fixture"
template = "index.html"
[extra]
layout = "home"
hero = { name = "Fixture", text = "Static docs", tagline = "hero tagline", image = "logo.svg", actions = [{ text = "Guide", link = "@/guide/a.md", theme = "brand" }] }
features = [
  { title = "Fast", details = "Static output", link = "@/guide/a.md" },
  { title = "Safe", details = "Escaped by default" }
]
+++
# Fixture
`);
write(site, "content/guide/_index.md", `+++
title = "Guide"
template = "section.html"
sort_by = "weight"
+++
# Guide
`);
write(site, "content/guide/a.md", `+++
title = "A"
template = "page.html"
weight = 1
[extra]
nav_key = "guide/a"
outline_level = false
+++
# A

## Hidden by outline=false
`);
write(site, "content/guide/b.md", `+++
title = "B"
template = "page.html"
weight = 2
[extra]
nav_key = "guide/b"
edit_link = "https://github.com/example/repo/edit/main/guide/b.md"
+++
# B

## Visible heading

{{<badge text="New" type="tip" />}}
`);
write(site, "content/other.md", `+++
title = "Other"
template = "page.html"
[extra]
edit_link = "javascript:alert(1)"
+++
# Other
`);
write(site, "toc.json", JSON.stringify({
  groups: [{
    title: "Guide",
    collapsed: true,
    keys: ["guide/a", "guide/b"],
    items: [
      { title: "A", path: "@/guide/a.md", key: "guide/a" },
      { title: "B", path: "@/guide/b.md", key: "guide/b" },
      { title: "Injected", href: "javascript:alert(document.domain)" }
    ]
  }]
}, null, 2) + "\n");
linkTheme(site);
build(site);
const audit = run([
  process.execPath,
  path.join(root, "bin", "audit-build.ts"),
  path.join(work, site, "public"),
  `--config=${path.join(work, site, "zola.toml")}`
], root);
check("fixture passes built-output audit", audit.code === 0, audit.err.trim());

const home = page(site, "index.html");
const a = page(site, "guide/a/index.html");
const b = page(site, "guide/b/index.html");
const other = page(site, "other/index.html");

check("home uses the home layout", home.includes("VPHome") && home.includes("VPHero") && home.includes("VPFeatures"));
check("home renders the site footer", home.includes("VPFooter") && home.includes("Footer message"));
check("home has no sidebar", !home.includes("VPSidebar"));
check("home hides the site title text", !home.includes('<span dir="auto">Fixture</span>'));
check("home renders light + dark logo", home.includes("VPImage logo light") && home.includes("VPImage logo dark"));
check("nav group drops down", home.includes("VPNavBarMenuGroup") && home.includes("vp-nav-menu-0"));
check("nav group activeMatch marks the group", a.includes("VPNavBarMenuGroup active"));
check("nav group renders mobile accordion", a.includes("VPNavScreenMenuGroup"));
check("bar pins the appearance switch", home.includes("VPNavBarAppearance"));
check("bar social links include RSS", home.includes("VPNavBarSocialLinks") && home.includes('aria-label="RSS"'));
check("nav overflow flyout has no appearance/social groups", !home.includes("data-nav-overflow-appearance") && !home.includes("data-nav-overflow-social"));
check("outline=false hides the aside", !a.includes("VPDocAside"));
check("default outline still renders", b.includes("VPDocAside"));
check("collapsed group is closed on an unrelated page", other.includes("VPSidebarItem level-0 collapsible collapsed"));
check("active page expands the sidebar group", a.includes("VPSidebarItem level-0 collapsible has-active"));
check("doc pages with a sidebar render the site footer", a.includes("VPFooter"));
check("badge component renders", b.includes("VPBadge tip"));
check("SRI is emitted by default", home.includes('integrity="sha384-'));
check("unsafe feed_url is dropped", !home.includes("javascript:alert('feed')"));
check("GA id cannot close the inline script", !home.includes("</script><script>alert('ga')") && home.includes("\\u003c/script"));
// An HTML parser ends a script element at the first closing tag, even inside a
// JS comment. The gtag() call must stay inside a script element instead of
// spilling into the document as text.
check("GA config stays inside a script element", !home.replace(/<script[\s\S]*?<\/script>/g, "").includes("gtag('config'"));
const scriptsTemplate = fs.readFileSync(path.join(root, "templates", "partials", "scripts.html"), "utf8");
check("inline script comments do not embed a closing tag", !/^\s*\/\/[^\n]*<\/script>/m.test(scriptsTemplate));
check("unsafe sidebar href is dropped", !a.includes("javascript:alert(document.domain)"));
check(
  "doc edit_link renders an edit link",
  b.includes('href="https://github.com/example/repo/edit/main/guide/b.md"') && b.includes("edit-link-button")
);
check("unsafe edit_link is dropped", !other.includes("edit-link-button") && !other.includes("javascript:alert(1)"));
const notFound = page(site, "404.html");
check("404 tab-bypass link is dropped", notFound.includes("返回首页") && !notFound.includes("java\tscript:") && !notFound.includes("javascript:"));

// `sidebar_toc` and the chapter key become part of a load_data path. A value
// with `..` must not read files above the site root.
write(site, "secret.json", JSON.stringify({
  groups: [{ title: "TRAVERSAL-SECRET", items: [{ title: "LEAKED", path: "@/guide/a.md", key: "guide/a" }] }]
}));
write(site, "content/guide/c.md", `+++
title = "C"
template = "page.html"
weight = 3
[extra]
nav_key = "guide/c"
sidebar_toc = "../../secret"
+++
# C
`);
build(site);
const c = page(site, "guide/c/index.html");
check(
  "sidebar_toc cannot traverse outside the site root",
  !c.includes("TRAVERSAL-SECRET") && !c.includes("LEAKED")
);

/* -------------------------------------------------------------------------
 * Fixture: a site with a single logo. VitePress uses one logo for both
 * themes; the dark-mode rule must not hide it when no dark variant exists.
 * ----------------------------------------------------------------------- */
const oneLogo = "one-logo";
write(oneLogo, "zola.toml", `base_url = "http://example.com/"
title = "One Logo"
compile_sass = false
theme = "${themeName}"
generate_feeds = false

[extra]
site_title = "One Logo"
logo = "logo.svg"
pagefind = false
feed_url = "https://example.com/feed\\\"><script>alert('feed-quote')</script>"
`);
write(oneLogo, "static/logo.svg", '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"></svg>\n');
write(oneLogo, "content/_index.md", `+++
title = "One Logo"
template = "index.html"
+++
# One Logo
`);
linkTheme(oneLogo);
build(oneLogo);
const oneLogoHome = page(oneLogo, "index.html");
check("single logo is not hidden by dark mode", oneLogoHome.includes('class="VPImage logo"') && !oneLogoHome.includes("VPImage logo light") && !oneLogoHome.includes("VPImage logo dark"));
check(
  "feed_url quotes cannot break out of the link tag",
  !oneLogoHome.includes("<script>alert('feed-quote')</script>") &&
    oneLogoHome.includes("&quot;&gt;&lt;script&gt;")
);

/* -------------------------------------------------------------------------
 * Fixture: TOC v1 multi-book (`toc.doc.<slug>.<lang>.json`) with `.md` keys.
 * The per-book file must beat toc.json, only the current book's sidebar must
 * render, and both v1 `.md` keys and 1.x bare keys must mark the active item.
 * ----------------------------------------------------------------------- */
const v1 = "v1";
write(v1, "zola.toml", `base_url = "http://example.com/"
title = "V1"
compile_sass = false
theme = "${themeName}"
generate_feeds = false

[extra]
site_title = ""
pagefind = false
`);
write(v1, "content/_index.md", `+++
title = "V1"
template = "index.html"
+++
# V1
`);
write(v1, "content/book/_index.md", `+++
title = "Book"
template = "section.html"
sort_by = "weight"
weight = 1
[extra]
nav_key = "book/_index.md"
+++
# Book
`);
write(v1, "content/book/page.md", `+++
title = "Book Page"
template = "page.html"
weight = 1
[extra]
nav_key = "book/page.md"
+++
# Book Page
`);
write(v1, "content/book/legacy.md", `+++
title = "Book Legacy"
template = "page.html"
weight = 2
[extra]
nav_key = "book/legacy.md"
+++
# Book Legacy
`);
write(v1, "content/other/_index.md", `+++
title = "Other"
template = "section.html"
sort_by = "weight"
weight = 2
[extra]
nav_key = "other/_index.md"
+++
# Other
`);
write(v1, "content/other/page.md", `+++
title = "Other Page"
template = "page.html"
weight = 1
[extra]
nav_key = "other/page.md"
+++
# Other Page
`);
write(v1, "toc.doc.book.en.json", JSON.stringify({
  version: 1,
  book: "book",
  groups: [{
    title: "Book Sidebar",
    keys: ["book/_index.md", "book/page.md", "book/legacy.md"],
    items: [
      { title: "Book Page", path: "@/book/page.md", key: "book/page.md", keys: ["book/page.md"] },
      { title: "Book Legacy", path: "@/book/legacy.md", key: "book/legacy", keys: ["book/legacy"] }
    ]
  }]
}, null, 2) + "\n");
write(v1, "toc.doc.other.en.json", JSON.stringify({
  version: 1,
  book: "other",
  groups: [{
    title: "Other Sidebar",
    keys: ["other/page.md"],
    items: [
      { title: "Other Page", path: "@/other/page.md", key: "other/page.md", keys: ["other/page.md"] }
    ]
  }]
}, null, 2) + "\n");
write(v1, "toc.json", JSON.stringify({
  groups: [{
    title: "Global",
    keys: ["_index.md"],
    items: [{ title: "Global Home", path: "@/_index.md", key: "_index.md", keys: ["_index.md"] }]
  }]
}, null, 2) + "\n");
linkTheme(v1);
build(v1);
const v1Root = page(v1, "index.html");
const v1Book = page(v1, "book/page/index.html");
const v1Legacy = page(v1, "book/legacy/index.html");
const v1Other = page(v1, "other/page/index.html");
check("v1 multi-book picks the book sidebar over toc.json", v1Book.includes("Book Sidebar") && !v1Book.includes("Global Home"));
check("v1 multi-book only renders the current book", v1Book.includes("Book Page") && !v1Book.includes("Other Page"));
check("v1 .md key marks the active sidebar item", v1Book.includes("VPSidebarItem level-1 collapsible is-link is-active") && v1Book.includes('aria-current="page"'));
check("v1 .md key expands the active group", v1Book.includes("VPSidebarItem level-0 collapsible has-active"));
check("bare toc key still matches a .md nav_key", v1Legacy.includes('aria-current="page"') && v1Legacy.includes("Book Legacy"));
check("other book shows only its own sidebar", v1Other.includes("Other Page") && !v1Other.includes("Book Page"));
check("root falls back to toc.json", v1Root.includes("Global Home"));
check("empty site_title falls back to config.title", v1Root.includes('<span dir="auto">V1</span>'));

/* -------------------------------------------------------------------------
 * Fixture: 侧栏书名去重与右侧目录去编号。
 *
 * 多书站点的 partials/sidebar.html 会在分组上方先渲染书名行
 * （`VPSidebarDocTitle`，链接到 `toc.home`）。toc.groups 根组的首项往往就是
 * 同一本书的标题项，不能重复渲染；但同名而指向另一页的条目必须保留。
 * 同一 fixture 里有一页的标题带节号，右侧 aside 与移动端下拉都应去掉节号显示。
 * ----------------------------------------------------------------------- */
const docTitle = "doc-title";
write(docTitle, "zola.toml", `base_url = "http://example.com/"
title = "Doc Title"
compile_sass = false
theme = "${themeName}"
generate_feeds = false

[extra]
site_title = ""
pagefind = false
`);
write(docTitle, "content/_index.md", `+++
title = "Doc Title"
template = "index.html"
+++
# Doc Title
`);
// 分节索引页与普通页面的 front matter。
const dtSection = (title: string, navKey: string, weight: number) => `+++
title = "${title}"
template = "section.html"
sort_by = "weight"
weight = ${weight}
[extra]
nav_key = "${navKey}"
+++
# ${title}
`;
const dtPage = (title: string, navKey: string, weight: number, body = "") => `+++
title = "${title}"
template = "page.html"
weight = ${weight}
[extra]
nav_key = "${navKey}"
+++
# ${title}
${body}`;

// book：真实书稿的形态。根组首项就是书名，且指向本书首页；`home` 与条目的
// 写法不同（`/book` 对 `@/book/_index.md`），解析后只差一个末尾斜杠，应视为
// 同一页。首项还带子项且默认折叠。
write(docTitle, "content/book/_index.md", dtSection("Example Book", "book/_index", 1));
write(docTitle, "content/book/intro.md", dtPage("Intro Page", "book/intro", 1));
write(docTitle, "content/book/same-name.md", dtPage("Same Name Page", "book/same-name", 2));
write(docTitle, "content/book/child.md", dtPage("Child Page", "book/child", 3));
write(docTitle, "toc.doc.book.json", JSON.stringify({
  title: "Example Book",
  home: "/book",
  groups: [{
    title: "Table of contents",
    collapsed: true,
    keys: ["book/_index", "book/child", "book/same-name", "book/intro"],
    items: [
      {
        title: "Example Book",
        path: "@/book/_index.md",
        key: "book/README",
        collapsed: true,
        children: [{ title: "Child Page", path: "@/book/child.md", key: "book/child" }]
      },
      // 与书名相同，但指向另一页：对应真实书稿里的“FreeBSD 中文手册”→ freebsd-shou-ce。
      { title: "Example Book", path: "@/book/same-name.md", key: "book/same-name" },
      { title: "Intro Page", path: "@/book/intro.md", key: "book/intro" }
    ]
  }]
}, null, 2) + "\n");

// other：没有 `title`/`home`（单书站点的数据形态），根组标题是中文“目录”，
// 另有一个标题同为“目录”的普通条目。
write(docTitle, "content/other/_index.md", dtSection("Other Book", "other/_index", 2));
write(docTitle, "content/other/page.md", dtPage("Other Page", "other/page", 1, `
## 3.1 乔治·贝克莱与 BSD 文化传统

### 7.2.1 I/O 重定向

## 第 7 章 UNIX 历史

## 2024

## 4.4BSD 文档

## 无编号标题
`));
write(docTitle, "content/other/toc-page.md", dtPage("目录", "other/toc-page", 2));
write(docTitle, "toc.doc.other.json", JSON.stringify({
  groups: [{
    title: "目录",
    keys: ["other/_index", "other/page", "other/toc-page"],
    items: [
      { title: "Other Book", path: "@/other/_index.md", key: "other/README" },
      { title: "目录", path: "@/other/toc-page.md", key: "other/toc-page" },
      { title: "Other Page", path: "@/other/page.md", key: "other/page" }
    ]
  }]
}, null, 2) + "\n");

// gamma：只靠路径认定的两种情形。`home` 写成 `/gamma`，条目写 `@/gamma/_index.md`，
// 解析后只差一个末尾斜杠。首项指向首页但标题不是书名（对应“FreeBSD 中文
// 翻译文章”→“FreeBSD 网络文章集锦”）；第二个条目与书名同名但指向另一页，必须
// 保留；深层还有一个链回首页的条目。
write(docTitle, "content/gamma/_index.md", dtSection("Gamma Guide", "gamma/_index", 3));
write(docTitle, "content/gamma/more.md", dtPage("More", "gamma/more", 2));
write(docTitle, "content/gamma/nested.md", dtPage("Nested Page", "gamma/nested", 3));
write(docTitle, "toc.doc.gamma.json", JSON.stringify({
  title: "Gamma Guide",
  home: "/gamma",
  groups: [{
    title: "Table of contents",
    keys: ["gamma/more", "gamma/nested"],
    items: [
      { title: "Cover Page", path: "@/gamma/_index.md", key: "gamma/README" },
      { title: "Gamma Guide", path: "@/gamma/more.md", key: "gamma/more" },
      {
        title: "Nested Page",
        path: "@/gamma/nested.md",
        key: "gamma/nested",
        children: [{ title: "Back to Home", path: "@/gamma/_index.md", key: "gamma/README" }]
      }
    ]
  }]
}, null, 2) + "\n");

// delta：路径对不上，只能凭标题认定。首项与书名同名，应隐藏；第二个同名条目
// 不是首项，必须保留。
write(docTitle, "content/delta/_index.md", dtSection("Delta Notes", "delta/_index", 4));
write(docTitle, "content/delta/intro.md", dtPage("Intro", "delta/intro", 1));
write(docTitle, "content/delta/more.md", dtPage("More", "delta/more", 2));
write(docTitle, "toc.doc.delta.json", JSON.stringify({
  title: "Delta Notes",
  home: "@/delta/_index.md",
  groups: [{
    title: "Table of contents",
    keys: ["delta/intro", "delta/more"],
    items: [
      { title: "Delta Notes", path: "@/delta/intro.md", key: "delta/intro" },
      { title: "Delta Notes", path: "@/delta/more.md", key: "delta/more" }
    ]
  }]
}, null, 2) + "\n");
linkTheme(docTitle);
build(docTitle);

const dtBookNav = sidebarNav(page(docTitle, "book/intro/index.html"));
check(
  "根组首项等于书名时不重复渲染",
  count(dtBookNav, 'href="http://example.com/book"') === 1 &&
    count(dtBookNav, 'href="http://example.com/book/"') === 0 &&
    dtBookNav.includes('<a class="VPSidebarDocTitle" href="http://example.com/book"><bdi>Example Book</bdi></a>'),
  "侧栏里只应剩书名行这一个指向本书首页的链接",
);
check(
  "被隐藏的重复项保留子项，且不再折叠",
  dtBookNav.includes('href="http://example.com/book/child/"') &&
    dtBookNav.includes("VPSidebarItem level-2 collapsible is-link") &&
    !dtBookNav.includes("VPSidebarItem level-2 collapsible is-link collapsed"),
);
check(
  "同名但指向另一页的条目不被隐藏",
  count(dtBookNav, "<bdi>Example Book</bdi>") === 2 &&
    dtBookNav.includes('href="http://example.com/book/same-name/"'),
);
const dtGammaNav = sidebarNav(page(docTitle, "gamma/nested/index.html"));
check(
  "标题不是书名、但链接到本书首页的条目按路径隐藏",
  !dtGammaNav.includes("<bdi>Cover Page</bdi>") &&
    !dtGammaNav.includes("<bdi>Back to Home</bdi>") &&
    count(dtGammaNav, 'href="http://example.com/gamma/"') === 0 &&
    count(dtGammaNav, 'href="http://example.com/gamma"') === 1,
  "书名行与这些条目只差末尾斜杠，应视为同一页；深层链回首页的条目同样隐藏",
);
check(
  "与书名同名、但不是首项的条目保留",
  dtGammaNav.includes('href="http://example.com/gamma/more/"') &&
    count(dtGammaNav, "<bdi>Gamma Guide</bdi>") === 2,
);
const dtDeltaNav = sidebarNav(page(docTitle, "delta/intro/index.html"));
check(
  "路径对不上时仅根组首项可按标题认定为重复",
  !dtDeltaNav.includes('href="http://example.com/delta/intro/"') &&
    dtDeltaNav.includes('href="http://example.com/delta/more/"') &&
    count(dtDeltaNav, "<bdi>Delta Notes</bdi>") === 2,
  "首项按标题隐藏，第二个同名条目保留",
);
const dtOther = page(docTitle, "other/page/index.html");
const dtOtherNav = sidebarNav(dtOther);
check(
  "没有 toc.title 时不隐藏任何条目",
  !dtOther.includes("VPSidebarDocTitle") && dtOtherNav.includes("<p class=\"text\"><bdi>Other Book</bdi></p>"),
);
check(
  "根组标题为“目录”时同样标记为根组",
  dtOtherNav.includes("VPSidebarItem level-0 collapsible is-root") &&
    dtOtherNav.includes("<h2 class=\"text\"><bdi>目录</bdi></h2>"),
);
check(
  "标题为“目录”的普通条目不受影响",
  dtOtherNav.includes("<p class=\"text\"><bdi>目录</bdi></p>") &&
    dtOtherNav.includes('href="http://example.com/other/toc-page/"'),
);

// 目录的 HTML 在 document.html 里只渲染一次，右侧 aside 与移动端下拉共用。
const dtAsideAt = dtOther.indexOf("<div class=\"VPDocAside\">");
const dtLocalAt = dtOther.indexOf('id="vp-local-outline"');
const dtAsideOutline = dtAsideAt >= 0 ? dtOther.slice(dtAsideAt) : "";
const dtLocalOutline = dtLocalAt >= 0 ? dtOther.slice(dtLocalAt, dtAsideAt > dtLocalAt ? dtAsideAt : undefined) : "";
const dtNumbered = [
  'title="7.2.1 I/O 重定向"><bdi>I/O 重定向</bdi></a>',
  'title="3.1 乔治·贝克莱与 BSD 文化传统"><bdi>乔治·贝克莱与 BSD 文化传统</bdi></a>'
];
check(
  "目录去编号：可见文本去掉节号，title 保留完整标题",
  dtNumbered.every((needle) => count(dtAsideOutline, needle) === 1),
);
check(
  "移动端下拉的目录同样去编号",
  dtNumbered.every((needle) => count(dtLocalOutline, needle) === 1),
);
check(
  "目录去编号不误伤其他标题",
  ["第 7 章 UNIX 历史", "2024", "4.4BSD 文档", "无编号标题"].every(
    (title) =>
      count(dtAsideOutline, `title="${title}"><bdi>${title}</bdi></a>`) === 1 &&
      count(dtLocalOutline, `title="${title}"><bdi>${title}</bdi></a>`) === 1
  ),
);

/* -------------------------------------------------------------------------
 * Fixture: chapter-level sidebar (`toc.doc.<book>.<chapter>.json`) for very
 * large books. Pages inside a chapter must load that chapter's toc instead of
 * the whole book; the volume index must keep the book-level toc.
 * ----------------------------------------------------------------------- */
const chapterToc = "chapter-toc";
write(chapterToc, "zola.toml", `base_url = "http://example.com/"
title = "Chapter TOC"
compile_sass = false
theme = "${themeName}"
generate_feeds = false

[extra]
site_title = ""
pagefind = false
`);
write(chapterToc, "content/_index.md", `+++
title = "Chapter TOC"
template = "index.html"
+++
# Chapter TOC
`);
write(chapterToc, "content/v1/_index.md", `+++
title = "Volume One"
template = "section.html"
sort_by = "weight"
weight = 1
[extra]
nav_key = "v1"
+++
# Volume One
`);
write(chapterToc, "content/v1/c1/_index.md", `+++
title = "Chapter One"
template = "section.html"
sort_by = "weight"
weight = 1
[extra]
nav_key = "v1/c1"
+++
# Chapter One
`);
write(chapterToc, "content/v1/c1/p1.md", `+++
title = "Page One"
template = "page.html"
weight = 1
[extra]
nav_key = "v1/c1/p1.md"
sidebar_toc = "v1.c1.s1"
+++
# Page One
`);
write(chapterToc, "content/v1/c2/_index.md", `+++
title = "Chapter Two"
template = "section.html"
sort_by = "weight"
weight = 2
[extra]
nav_key = "v1/c2"
+++
# Chapter Two
`);
write(chapterToc, "content/v1/c2/p2.md", `+++
title = "Page Two"
template = "page.html"
weight = 1
[extra]
nav_key = "v1/c2/p2.md"
+++
# Page Two
`);
write(chapterToc, "toc.doc.v1.json", JSON.stringify({
  groups: [{
    title: "Book Level",
    keys: ["v1"],
    items: [{ title: "Volume One", path: "@/v1/_index.md", key: "v1", keys: ["v1"] }]
  }]
}, null, 2) + "\n");
write(chapterToc, "toc.doc.v1.c1.json", JSON.stringify({
  groups: [{
    title: "Chapter One Sidebar",
    keys: ["v1/c1", "v1/c1/p1"],
    items: [{ title: "Page One", path: "@/v1/c1/p1.md", key: "v1/c1/p1", keys: ["v1/c1/p1"] }]
  }]
}, null, 2) + "\n");
write(chapterToc, "toc.doc.v1.c1.s1.json", JSON.stringify({
  groups: [{
    title: "Section One Sidebar",
    keys: ["v1/c1/p1"],
    items: [{ title: "Page One", path: "@/v1/c1/p1.md", key: "v1/c1/p1", keys: ["v1/c1/p1"] }]
  }]
}, null, 2) + "\n");
write(chapterToc, "toc.doc.v1.c2.json", JSON.stringify({
  groups: [{
    title: "Chapter Two Sidebar",
    keys: ["v1/c2", "v1/c2/p2"],
    items: [{ title: "Page Two", path: "@/v1/c2/p2.md", key: "v1/c2/p2" }]
  }]
}, null, 2) + "\n");
// A CJK directory name must keep working: the traversal guard only rejects
// path separators, not non-ASCII chapter keys.
write(chapterToc, "content/v1/中2/_index.md", `+++
title = "中二"
template = "section.html"
sort_by = "weight"
weight = 3
[extra]
nav_key = "v1/中2"
+++
# 中二
`);
write(chapterToc, "toc.doc.v1.中2.json", JSON.stringify({
  groups: [{
    title: "CJK Chapter Sidebar",
    keys: ["v1/中2"],
    items: [{ title: "中二", path: "@/v1/中2/_index.md", key: "v1/中2" }]
  }]
}, null, 2) + "\n");
linkTheme(chapterToc);
build(chapterToc);
const ctPage = page(chapterToc, "v1/c1/p1/index.html");
const ctSibling = page(chapterToc, "v1/c2/p2/index.html");
const ctVolume = page(chapterToc, "v1/index.html");
const ctChapter = page(chapterToc, "v1/c1/index.html");
check("chapter toc wins for pages inside the chapter", ctSibling.includes("Chapter Two Sidebar") && !ctSibling.includes("Book Level"));
check("chapter toc wins for the chapter index", ctChapter.includes("Chapter One Sidebar") && !ctChapter.includes("Book Level"));
check("volume index keeps the book-level toc", ctVolume.includes("Book Level") && !ctVolume.includes("Chapter One Sidebar"));
check("chapter toc marks the active page", ctSibling.includes('aria-current="page"'));
check("sidebar_toc overrides the chapter toc for one page", ctPage.includes("Section One Sidebar") && !ctPage.includes("Chapter One Sidebar"));
check("sibling page keeps its own chapter toc", ctSibling.includes("Chapter Two Sidebar"));
check(
  "CJK chapter directory still gets its chapter toc",
  page(chapterToc, "v1/中2/index.html").includes("CJK Chapter Sidebar")
);

/* -------------------------------------------------------------------------
 * Fixture: multilingual sidebar with missing translations. `toc.fr.json`
 * points at a default-language-only page (must fall back, not fail) and at a
 * page that exists in no language (must disappear, not become a dead link).
 * ----------------------------------------------------------------------- */
const ml = "ml";
write(ml, "zola.toml", `base_url = "http://example.com/"
default_language = "en"
compile_sass = false
theme = "${themeName}"
generate_feeds = false

[languages.en]
title = "ML En"

[languages.fr]
title = "ML Fr"

[extra]
pagefind = false
`);
write(ml, "content/_index.md", `+++
title = "Home"
template = "index.html"
+++
# Home
`);
write(ml, "content/_index.fr.md", `+++
title = "Accueil"
template = "index.html"
+++
# Accueil
`);
write(ml, "content/guide/_index.md", `+++
title = "Guide"
template = "section.html"
sort_by = "weight"
+++
# Guide
`);
write(ml, "content/guide/_index.fr.md", `+++
title = "Guide FR"
template = "section.html"
sort_by = "weight"
+++
# Guide FR
`);
write(ml, "content/guide/page.md", `+++
title = "Guide Page"
template = "page.html"
weight = 1
[extra]
nav_key = "guide/page.md"
+++
# Guide Page
`);
write(ml, "toc.fr.json", JSON.stringify({
  groups: [{
    title: "FR",
    keys: ["guide/page.md", "guide/ghost.md"],
    items: [
      { title: "Page traduite", path: "@/guide/page.md", key: "guide/page.md", keys: ["guide/page.md"] },
      { title: "Fantome", path: "@/guide/ghost.md", key: "guide/ghost.md", keys: ["guide/ghost.md"] }
    ]
  }]
}, null, 2) + "\n");
linkTheme(ml);
build(ml);
const mlFr = page(ml, "fr/index.html");
const mlEn = page(ml, "index.html");
const mlPage = page(ml, "guide/page/index.html");
check("missing translation falls back to the default language", mlFr.includes("Page traduite") && mlFr.includes('href="http://example.com/guide/page/"'));
check("entry missing in every language is hidden", !mlFr.includes("Fantome") && !mlFr.includes("guide/ghost"));
check("default-language pages still build", mlEn.includes("Home") && mlPage.includes("Guide Page"));
check("auto sidebar marks the active page", mlPage.includes('aria-current="page"'));

/* -------------------------------------------------------------------------
 * Fixture: multi-book merge keeps nav_key in sync with toc keys.
 * ----------------------------------------------------------------------- */
const multi = "multi";
write(multi, "sources/alpha/SUMMARY.md", "# Alpha\n\n* [One](one.md)\n* [Two](two.md)\n");
write(multi, "sources/alpha/one.md", "# One\n");
write(multi, "sources/alpha/two.md", "# Two\n");
write(multi, "sources/beta/SUMMARY.md", "# Beta\n\n* [Three](three.md)\n");
write(multi, "sources/beta/three.md", "# Three\n");
// The builder points the merged site at the first book's favicon; cachebust
// needs the file to exist, as it would in a real book.
write(multi, "sources/alpha/favicon.ico", "ICO\n");
fs.writeFileSync(
  path.join(work, multi, "docs.json"),
  JSON.stringify([
    { slug: "alpha", dir: "alpha", title: "Alpha", repo: "x/alpha" },
    { slug: "beta", dir: "beta", title: "Beta", repo: "x/beta" }
  ]),
  null, 2,
);
const multiOut = path.join(work, multi, "out");
const multiResult = run([
  process.execPath,
  path.join(root, "bin", "build-multidoc-demo.ts"),
  "--no-critical-fonts",
  "--sources", path.join(work, multi, "sources"),
  "--output", multiOut,
  "--theme-path", root,
  "--config", path.join(work, multi, "docs.json"),
  "--base-url", "https://example.com"
], root);
check("multi-doc merge succeeds", multiResult.code === 0, multiResult.err.trim());
const alphaPage = fs.existsSync(path.join(multiOut, "content", "alpha", "one.md"))
  ? fs.readFileSync(path.join(multiOut, "content", "alpha", "one.md"), "utf8")
  : "";
check(
  "multi-doc prefixes nav_key like toc keys",
  alphaPage.includes('nav_key = "alpha/one"') &&
    fs.readFileSync(path.join(multiOut, "toc.doc.alpha.json"), "utf8").includes('"alpha/one"'),
  "expected nav_key and toc key to share the slug prefix",
);
const alphaToc = fs.existsSync(path.join(multiOut, "toc.doc.alpha.json"))
  ? fs.readFileSync(path.join(multiOut, "toc.doc.alpha.json"), "utf8")
  : "";
check(
  "multi-doc writes a per-book edit link",
  alphaPage.includes('edit_link = "https://github.com/x/alpha/edit/main/one.md"'),
  "each book must link to its own repository, not the first book's",
);
check(
  "multi-doc sidebar data carries the document title and home",
  alphaToc.includes('"title": "Alpha"') && alphaToc.includes('"home": "@/alpha/_index.md"'),
);
const multiBuild = run([zola, "build", "--force"], multiOut);
check("multi-doc site builds", multiBuild.code === 0, multiBuild.err.trim());
const alphaHtml = fs.existsSync(path.join(multiOut, "public", "alpha", "one", "index.html"))
  ? fs.readFileSync(path.join(multiOut, "public", "alpha", "one", "index.html"), "utf8")
  : "";
check(
  "multi-doc active highlight matches prefixed nav_key",
  (alphaHtml.match(/aria-current="page"/g) || []).length === 1,
  "expected exactly one active sidebar item",
);
check(
  "multi-doc renders the per-book edit link",
  alphaHtml.includes('href="https://github.com/x/alpha/edit/main/one.md"'),
);
check(
  "multi-doc renders the sidebar document title",
  alphaHtml.includes("VPSidebarDocTitle") && alphaHtml.includes(">Alpha<"),
);

/* -------------------------------------------------------------------------
 * Fixture: second navigation row from `group` + site footer passthrough.
 * ----------------------------------------------------------------------- */
const sections = "sections";
for (const [slug, title, page] of [
  ["alpha", "Alpha", "one"],
  ["beta", "Beta", "two"],
  ["gamma", "Gamma", "three"],
] as const) {
  write(sections, `sources/${slug}/SUMMARY.md`, `# ${title}\n\n* [${title}](README.md)\n`);
  write(sections, `sources/${slug}/README.md`, `# ${title}\u200b\n\nBody.\n`);
  write(sections, `sources/${slug}/favicon.ico`, "ICO\n");
}
fs.writeFileSync(
  path.join(work, sections, "docs.json"),
  JSON.stringify([
    { slug: "alpha", dir: "alpha", title: "Alpha", group: "Docs", repo: "x/alpha" },
    { slug: "beta", dir: "beta", title: "Beta", group: "Docs", repo: "x/beta" },
    { slug: "gamma", dir: "gamma", title: "Gamma", group: "Solo", repo: "x/gamma" },
  ]),
  null,
  2,
);
write(sections, "site.toml", `title = "Sections"
nav_docs_title = "Documents"
[[nav_extra]]
text = "Community"
link = "https://example.com/community"
[footer]
message = "Docs"
copyright = "© Example"
`);
const sectionsOut = path.join(work, sections, "out");
const sectionsResult = run([
  process.execPath,
  path.join(root, "bin", "build-multidoc-demo.ts"),
  "--no-critical-fonts",
  "--sources", path.join(work, sections, "sources"),
  "--output", sectionsOut,
  "--theme-path", root,
  "--config", path.join(work, sections, "docs.json"),
  "--site-config", path.join(work, sections, "site.toml"),
  "--base-url", "https://example.com",
], root);
check("section-nav build succeeds", sectionsResult.code === 0, sectionsResult.err.trim());
const sectionsToml = fs.existsSync(path.join(sectionsOut, "zola.toml"))
  ? Bun.TOML.parse(fs.readFileSync(path.join(sectionsOut, "zola.toml"), "utf8"))
  : ({} as any);
const sectionExtra = sectionsToml.extra ?? {};
const sectionNav = Array.isArray(sectionExtra.section_nav) ? sectionExtra.section_nav : [];
check(
  "section-nav groups follow first appearance",
  sectionNav.length === 2 && sectionNav[0]?.title === "Docs" && sectionNav[1]?.title === "Solo",
  "expected Docs then Solo",
);
check(
  "section-nav marks active paths for every book",
  sectionNav[0]?.activeMatch === "^/(alpha|beta)/" &&
    sectionNav[0]?.items?.length === 2 &&
    sectionNav[0]?.items?.every((item: any) => /^\^\/(alpha|beta)\/$/.test(item.activeMatch)),
  "expected one activeMatch per book",
);
check(
  "single-book section is a direct link",
  sectionNav[1]?.link === "@/gamma/_index.md" && !sectionNav[0]?.link,
  "expected a link only on the single-book group",
);
check(
  "section-nav replaces the document dropdown",
  Array.isArray(sectionExtra.nav) &&
    !sectionExtra.nav.some((item: any) => item.text === "Documents") &&
    sectionExtra.nav.some((item: any) => item.text === "Community"),
  "expected nav_extra only",
);
check(
  "footer table is passed through to extra",
  sectionExtra.footer?.message === "Docs" && sectionExtra.footer?.copyright === "© Example",
  "expected footer message and copyright",
);
const sectionsBuild = run([zola, "build", "--force"], sectionsOut);
check("section-nav site builds", sectionsBuild.code === 0, sectionsBuild.err.trim());
const sectionsHtml = fs.existsSync(path.join(sectionsOut, "public", "alpha", "index.html"))
  ? fs.readFileSync(path.join(sectionsOut, "public", "alpha", "index.html"), "utf8")
  : "";
check(
  "section-nav renders the category row",
  sectionsHtml.includes('class="has-section-nav"') &&
    sectionsHtml.includes("VPNavBarSections") &&
    sectionsHtml.includes("section-toggle") &&
    sectionsHtml.includes('class="section-link"'),
  "expected the class, row, dropdown and direct link",
);
check(
  "section-nav marks the current category and book",
  /class="button section-toggle active"/.test(sectionsHtml) &&
    sectionsHtml.includes('href="https://example.com/beta/"'),
  "expected the Docs category and the Beta item highlighted",
);
check(
  "site footer renders on a document page",
  sectionsHtml.includes("VPFooter") && sectionsHtml.includes("© Example"),
  "expected the configured footer",
);

/* -------------------------------------------------------------------------
 * Fixture: converter path/scheme guards.
 * ----------------------------------------------------------------------- */
const conv = "conv";
write(conv, "src/SUMMARY.md", "# Test\n\n* [Home](README.md)\n* [中文](zh.md)\n* [Bad](javascript:alert(1))\n\n## Chapter 1\n\n* [One](ch1/one.md)\n");
write(conv, "src/README.md", "# Test\u200b\n\n[bad](javascript:alert(1))\n\n[good](https://example.com)\n");
write(conv, "src/zh.md", "# 中文标题？\n\n伯克利与全角标点：测试。\n");
write(conv, "src/ch1/one.md", "# One\n\n* outer\n    * nested：[Two](two.md)\n\n[![badge](https://example.com/b.svg)](two.md)\n\n[gone](missing.md)\n");
write(conv, "src/ch1/two.md", "# Two\n\nBody.\n");
write(conv, "src/logo.svg", '<svg xmlns="http://www.w3.org/2000/svg"/>\n');
write(conv, "src/favicon.ico", "ICO\n");
const convOut = path.join(work, conv, "out");
const convResult = run([
  process.execPath,
  path.join(root, "bin", "gitbook2zola.ts"),
  "--source", path.join(work, conv, "src"),
  "--output", convOut,
  "--base-url", "https://example.com",
  "--theme-path", root,
  "--no-git",
  "--no-critical-fonts"
], root);
check("converter succeeds on a normal book", convResult.code === 0, convResult.err.trim());
const convBuild = path.join(convOut, "build.sh");
check(
  "converter writes a bun-free build script",
  fs.existsSync(convBuild) &&
    !fs.existsSync(path.join(convOut, "build.ts")) &&
    !fs.existsSync(path.join(convOut, "package.json")) &&
    fs.readFileSync(convBuild, "utf8").includes("pagefind --site public"),
  "expected build.sh without build.ts/package.json",
);
const convIndex = fs.existsSync(path.join(convOut, "content", "_index.md"))
  ? fs.readFileSync(path.join(convOut, "content", "_index.md"), "utf8")
  : "";
check("converter drops javascript: links", !convIndex.includes("javascript:") && convIndex.includes("](#"));
check("converter strips zero-width spaces from headings", !convIndex.includes("\u200b"));
check("converter keeps safe external links", convIndex.includes("https://example.com"));
const convChapter = path.join(convOut, "content", "ch1", "_index.md");
check(
  "converter marks non-rendered sections as no_page",
  fs.existsSync(convChapter) && fs.readFileSync(convChapter, "utf8").includes("no_page = true"),
  "expected no_page in the generated section",
);
const convOne = fs.existsSync(path.join(convOut, "content", "ch1", "one.md"))
  ? fs.readFileSync(path.join(convOut, "content", "ch1", "one.md"), "utf8")
  : "";
check(
  "converter rewrites the target of an image-wrapped badge link",
  convOne.includes("](@/ch1/two.md)") && !convOne.includes("](two.md)"),
  convOne.split("\n").filter((line) => line.includes("badge")).join(" | ") || "missing",
);
check(
  "converter demotes unresolved in-book .md links to text",
  convOne.includes("gone") && !convOne.includes("missing.md"),
  convOne.split("\n").filter((line) => line.includes("gone")).join(" | ") || "missing",
);
check(
  "converter rewrites links in four-space nested list items",
  convOne.includes("@/ch1/two.md") && !convOne.includes("(two.md)"),
  convOne.split("\n").filter((line) => line.includes("Two")).join(" | ") || "missing",
);
const convSiteBuild = run([zola, "build", "--force"], convOut);
check("converter output builds", convSiteBuild.code === 0, convSiteBuild.err.trim());
const convChapterHtml = fs.existsSync(path.join(convOut, "public", "ch1", "one", "index.html"))
  ? fs.readFileSync(path.join(convOut, "public", "ch1", "one", "index.html"), "utf8")
  : "";
check(
  "breadcrumb renders a non-rendered chapter as text",
  convChapterHtml.includes('class="breadcrumb-static"') &&
    !convChapterHtml.includes('href="https://example.com/ch1/"'),
  "expected a static chapter crumb instead of a 404 link",
);
const convZh = fs.existsSync(path.join(convOut, "content", "zh.md"))
  ? fs.readFileSync(path.join(convOut, "content", "zh.md"), "utf8")
  : "";
check(
  "converter records first-screen text for the inline font",
  convZh.includes("critical_text = "),
  "missing critical_text",
);
check(
  "converter writes per-page font preloads",
  convZh.includes("font_preload = [6, 27]"),
  convZh.split("\n").filter((line) => line.includes("font_preload")).join(" | ") || "missing",
);
check(
  "converter copies root-level brand assets",
  fs.existsSync(path.join(convOut, "static", "logo.svg")) &&
    fs.existsSync(path.join(convOut, "static", "favicon.ico")),
  "expected logo.svg and favicon.ico under static/",
);

// Deeply nested SUMMARYs are recursive in tocGroups() and the sidebar template;
// the converter must cap the tree instead of overflowing the stack.
const deep = "deep";
let deepSummary = "# Deep\n";
for (let i = 0; i < 70; i++) {
  deepSummary += `${"  ".repeat(i + 1)}* [N${i}](n${i}.md)\n`;
  write(deep, `src/n${i}.md`, `# N${i}\n`);
}
write(deep, "src/SUMMARY.md", deepSummary);
const deepOut = path.join(work, deep, "out");
const deepResult = run([
  process.execPath,
  path.join(root, "bin", "gitbook2zola.ts"),
  "--source", path.join(work, deep, "src"),
  "--output", deepOut,
  "--base-url", "https://example.com",
  "--no-git",
  "--no-critical-fonts"
], root);
const tocDepth = (items: any[], depth = 1): number =>
  items.reduce((max, item) => Math.max(max, depth, tocDepth(item.children ?? [], depth + 1)), 0);
const deepToc = fs.existsSync(path.join(deepOut, "toc.json"))
  ? JSON.parse(fs.readFileSync(path.join(deepOut, "toc.json"), "utf8"))
  : { groups: [] };
const deepMax = deepToc.groups.reduce(
  (max: number, group: any) => Math.max(max, tocDepth(group.items ?? [])),
  0
);
check(
  "converter caps SUMMARY nesting instead of overflowing",
  deepResult.code === 0 && deepMax > 0 && deepMax <= 64 && deepResult.err.includes("nesting exceeds"),
  `depth=${deepMax} code=${deepResult.code}`
);

const langs = "langs";
write(langs, "src/LANGS.md", "* [Evil](../evil/)\n");
write(langs, "src/en/SUMMARY.md", "# En\n\n* [Home](README.md)\n");
write(langs, "src/en/README.md", "# En\n");
const badLangs = run([
  process.execPath,
  path.join(root, "bin", "gitbook2zola.ts"),
  "--source", path.join(work, langs, "src"),
  "--output", path.join(work, langs, "out"),
  "--base-url", "https://example.com",
  "--no-git",
  "--no-critical-fonts"
], root);
check("converter rejects ../ language directories", badLangs.code !== 0 && !fs.existsSync(path.join(work, langs, "out", "evil")));

const guard = "guard";
write(guard, "src/SUMMARY.md", "# T\n\n* [Home](README.md)\n");
write(guard, "src/README.md", "# T\n");
write(guard, "keep.txt", "keep\n");
const guardResult = run([
  process.execPath,
  path.join(root, "bin", "gitbook2zola.ts"),
  "--source", path.join(work, guard, "src"),
  "--output", path.join(work, guard, "src"),
  "--force",
  "--no-git",
  "--no-critical-fonts"
], root);
check("converter refuses to delete its source", guardResult.code !== 0 && fs.existsSync(path.join(work, guard, "keep.txt")));

const themeGuard = "theme-guard";
const fakeTheme = path.join(work, themeGuard, "theme");
fs.mkdirSync(path.join(fakeTheme, "bin"), { recursive: true });
fs.writeFileSync(path.join(fakeTheme, "theme.toml"), "name = \"fake\"\n");
fs.writeFileSync(path.join(fakeTheme, "bin", "marker.sh"), "marker\n");
write(themeGuard, "src/SUMMARY.md", "# T\n\n* [Home](README.md)\n");
write(themeGuard, "src/README.md", "# T\n");
const themeGuardResult = run([
  process.execPath,
  path.join(root, "bin", "gitbook2zola.ts"),
  "--source", path.join(work, themeGuard, "src"),
  "--output", path.join(fakeTheme, "bin"),
  "--theme-path", fakeTheme,
  "--force",
  "--no-git",
  "--no-critical-fonts"
], root);
check(
  "converter refuses to clear a theme source directory",
  themeGuardResult.code !== 0 && fs.existsSync(path.join(fakeTheme, "bin", "marker.sh")),
  themeGuardResult.err.trim()
);

const multiGuard = "multi-guard";
const fakeTheme2 = path.join(work, multiGuard, "theme");
fs.mkdirSync(path.join(fakeTheme2, "sass"), { recursive: true });
fs.writeFileSync(path.join(fakeTheme2, "sass", "marker.scss"), "marker\n");
write(multiGuard, "sources/book/SUMMARY.md", "# T\n\n* [Home](README.md)\n");
write(multiGuard, "sources/book/README.md", "# T\n");
write(multiGuard, "docs.json", JSON.stringify([{ slug: "book", dir: "book", title: "T", repo: "owner/repo" }]));
const multiGuardResult = run([
  process.execPath,
  path.join(root, "bin", "build-multidoc-demo.ts"),
  "--no-critical-fonts",
  "--sources", path.join(work, multiGuard, "sources"),
  "--output", path.join(fakeTheme2, "sass"),
  "--theme-path", fakeTheme2,
  "--config", path.join(work, multiGuard, "docs.json")
], root);
check(
  "multi-doc builder refuses to clear a theme source directory",
  multiGuardResult.code !== 0 && fs.existsSync(path.join(fakeTheme2, "sass", "marker.scss")),
  multiGuardResult.err.trim()
);

// Symlinks are rejected on platforms where the test could create one.
try {
  fs.writeFileSync(path.join(work, conv, "secret.txt"), "TOP SECRET\n");
  fs.symlinkSync(path.join(work, conv, "secret.txt"), path.join(work, conv, "src", "secret.md"));
  write(conv, "src/SUMMARY.md", "# Test\n\n* [Home](README.md)\n* [Secret](secret.md)\n");
  const symOut = path.join(work, conv, "sym-out");
  run([
    process.execPath,
    path.join(root, "bin", "gitbook2zola.ts"),
    "--source", path.join(work, conv, "src"),
    "--output", symOut,
    "--base-url", "https://example.com",
    "--no-git",
  "--no-critical-fonts"
  ], root);
  check("converter does not follow symlinked pages", !fs.existsSync(path.join(symOut, "content", "secret.md")));
} catch {
  console.log("skip symlink fixture (platform does not allow creating symlinks)");
}

// A referenced asset that is (or goes through) a symlink/junction must not be
// copied: otherwise a malicious book can publish a host file through static/.
try {
  const outside = path.join(work, conv, "outside");
  fs.mkdirSync(outside, { recursive: true });
  fs.writeFileSync(path.join(outside, "secret.txt"), "TOP SECRET ASSET\n");
  fs.symlinkSync(outside, path.join(work, conv, "src", "leak"), process.platform === "win32" ? "junction" : "dir");
  write(conv, "src/README.md", "# Test\n\n![leak](leak/secret.txt)\n");
  write(conv, "src/SUMMARY.md", "# Test\n\n* [Home](README.md)\n");
  const linkOut = path.join(work, conv, "link-out");
  run([
    process.execPath,
    path.join(root, "bin", "gitbook2zola.ts"),
    "--source", path.join(work, conv, "src"),
    "--output", linkOut,
    "--base-url", "https://example.com",
    "--no-git",
  "--no-critical-fonts"
  ], root);
  check(
    "converter does not copy assets through symlinked directories",
    !fs.existsSync(path.join(linkOut, "static", "leak", "secret.txt")),
  );
} catch {
  console.log("skip directory symlink asset fixture (platform does not allow creating links)");
}

try {
  fs.writeFileSync(path.join(work, conv, "secret.png"), "TOP SECRET IMAGE\n");
  fs.symlinkSync(path.join(work, conv, "secret.png"), path.join(work, conv, "src", "secret.png"));
  write(conv, "src/README.md", "# Test\n\n![leak](secret.png)\n");
  const fileOut = path.join(work, conv, "file-out");
  run([
    process.execPath,
    path.join(root, "bin", "gitbook2zola.ts"),
    "--source", path.join(work, conv, "src"),
    "--output", fileOut,
    "--base-url", "https://example.com",
    "--no-git",
  "--no-critical-fonts"
  ], root);
  check(
    "converter does not copy symlinked asset files",
    !fs.existsSync(path.join(fileOut, "static", "secret.png")),
  );
} catch {
  console.log("skip file symlink asset fixture (platform does not allow creating symlinks)");
}

try {
  const outside = path.join(work, conv, "outside-public");
  fs.mkdirSync(outside, { recursive: true });
  fs.writeFileSync(path.join(outside, "secret.txt"), "TOP SECRET PUBLIC\n");
  fs.symlinkSync(outside, path.join(work, conv, "src", "public"), process.platform === "win32" ? "junction" : "dir");
  write(conv, "src/README.md", "# Test\n\n[leak](/secret.txt)\n");
  const publicOut = path.join(work, conv, "public-out");
  run([
    process.execPath,
    path.join(root, "bin", "gitbook2zola.ts"),
    "--source", path.join(work, conv, "src"),
    "--output", publicOut,
    "--base-url", "https://example.com",
    "--no-git",
  "--no-critical-fonts"
  ], root);
  check(
    "converter does not copy a symlinked public/ root",
    !fs.existsSync(path.join(publicOut, "static", "secret.txt")),
  );
} catch {
  console.log("skip public symlink fixture (platform does not allow creating links)");
}

/* -------------------------------------------------------------------------
 * Post-processing must tolerate malformed percent escapes in book links and
 * must not let the output audit read files outside the build directory.
 * ----------------------------------------------------------------------- */
const fixes = "fixes";
write(fixes, "content/a.md", "# A\n\n[bad](b.md#%)\n\n[also-bad](%E0%A4%A)\n");
let fixesCrash = "";
try {
  normalizeAnchors(path.join(work, fixes, "content"));
} catch (error) {
  fixesCrash = String(error);
}
check("malformed percent escapes do not crash anchor normalization", fixesCrash === "", fixesCrash);

const auditBad = "audit-bad";
write(auditBad, "zola.toml", 'base_url = "http://example.com/"\n');
write(auditBad, "host.html", "<!doctype html><html><body>host</body></html>\n");
write(
  auditBad,
  "public/index.html",
  '<!doctype html><html><body><a href="../host.html">leak</a><img src="http://[bad" alt="bad"></body></html>\n'
);
const auditBadRun = run([
  process.execPath,
  path.join(root, "bin", "audit-build.ts"),
  path.join(work, auditBad, "public"),
  `--config=${path.join(work, auditBad, "zola.toml")}`
], root);
check(
  "output audit rejects links that escape the site directory",
  auditBadRun.code === 1 && auditBadRun.err.includes("链接目标不存在：../host.html"),
  auditBadRun.err.trim()
);
check(
  "output audit reports malformed external URLs instead of crashing",
  auditBadRun.code === 1 && auditBadRun.err.includes("无法解析的地址"),
  auditBadRun.err.trim()
);

if (failures) {
  console.error(`\n${failures} test(s) failed`);
  process.exit(1);
}
console.log("\nAll theme tests passed");
