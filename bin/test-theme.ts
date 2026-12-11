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

function page(site: string, rel: string) {
  return fs.existsSync(path.join(work, site, "public", rel))
    ? fs.readFileSync(path.join(work, site, "public", rel), "utf8")
    : "";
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
check("doc pages with a sidebar skip the site footer", !a.includes("VPFooter"));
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
 * Fixture: converter path/scheme guards.
 * ----------------------------------------------------------------------- */
const conv = "conv";
write(conv, "src/SUMMARY.md", "# Test\n\n* [Home](README.md)\n* [Bad](javascript:alert(1))\n");
write(conv, "src/README.md", "# Test\n\n[bad](javascript:alert(1))\n\n[good](https://example.com)\n");
write(conv, "src/logo.svg", '<svg xmlns="http://www.w3.org/2000/svg"/>\n');
write(conv, "src/favicon.ico", "ICO\n");
const convOut = path.join(work, conv, "out");
const convResult = run([
  process.execPath,
  path.join(root, "bin", "gitbook2zola.ts"),
  "--source", path.join(work, conv, "src"),
  "--output", convOut,
  "--base-url", "https://example.com",
  "--no-git"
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
check("converter keeps safe external links", convIndex.includes("https://example.com"));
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
  "--no-git"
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
  "--no-git"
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
  "--no-git"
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
  "--no-git"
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
    "--no-git"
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
    "--no-git"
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
    "--no-git"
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
    "--no-git"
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
