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
+++
# B

## Visible heading

{{<badge text="New" type="tip" />}}
`);
write(site, "content/other.md", `+++
title = "Other"
template = "page.html"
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
check("unsafe sidebar href is dropped", !a.includes("javascript:alert(document.domain)"));
const notFound = page(site, "404.html");
check("404 tab-bypass link is dropped", notFound.includes("返回首页") && !notFound.includes("java\tscript:") && !notFound.includes("javascript:"));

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

if (failures) {
  console.error(`\n${failures} test(s) failed`);
  process.exit(1);
}
console.log("\nAll theme tests passed");
