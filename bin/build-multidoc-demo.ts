#!/usr/bin/env bun
/**
 * 多文档演示站构建脚本。
 *
 * 把多个 GitBook 仓库分别转换后合并成一个 Zola 站点：
 *   content/<slug>/   每本书的内容
 *   static/<slug>/    每本书的静态资源（页面里的相对路径随 URL 前缀自然生效）
 *   toc.doc.<slug>.json  每本书独立的侧栏，主题按当前页面所属的顶层目录读取
 *
 * 用法：
 *   bun run bin/build-multidoc-demo.ts --sources sources --output demo \
 *     --base-url https://example.com/docs --theme-path . \
 *     --site-config path/to/theme.toml
 *
 * 站点标题、导航、统计与首页正文全部来自 `--site-config`（TOML）；
 * 主题仓库不保存任何部署方的站点值。未提供时使用通用占位内容。
 */
import fs from "node:fs";
import path from "node:path";
import { GENERATED_BUILD_SH } from "./lib/build-script";

type DocSpec = {
  slug: string;
  dir: string;
  title: string;
  repo: string;
  assets?: "all" | "referenced";
};

/** 演示站收录的文档。顺序同时用于顶部导航与首页。 */
const DOCS: DocSpec[] = [
  {
    slug: "book",
    dir: "book",
    title: "FreeBSD 从入门到跑路",
    repo: "FreeBSD-Ask/FreeBSD-Ask",
  },
  {
    slug: "handbook",
    dir: "handbook",
    title: "FreeBSD 中文手册",
    repo: "FreeBSD-Ask/Handbook",
  },
  {
    slug: "journal",
    dir: "journal",
    title: "FreeBSD 期刊",
    repo: "FreeBSD-Ask/freebsd-journal-cn",
    assets: "referenced",
  },
];

/** Read the document list from `--config` (an array or `{ "docs": [...] }`),
 *  falling back to the demo's three-book list. */
function loadDocs(configPath?: string): DocSpec[] {
  if (!configPath) return DOCS;
  const raw = JSON.parse(fs.readFileSync(path.resolve(configPath), "utf8"));
  const list = Array.isArray(raw) ? raw : raw.docs;
  if (!Array.isArray(list) || list.length === 0) {
    throw new Error(`${configPath}: expected a non-empty array or a "docs" array`);
  }
  const seen = new Set<string>();
  return list.map((entry, index) => {
    const doc = entry as DocSpec;
    for (const key of ["slug", "dir", "title", "repo"] as const) {
      if (typeof doc[key] !== "string" || !doc[key]) {
        throw new Error(`${configPath}: docs[${index}].${key} is required`);
      }
    }
    if (seen.has(doc.slug)) {
      throw new Error(`${configPath}: duplicate slug "${doc.slug}"`);
    }
    seen.add(doc.slug);
    // slug becomes a directory under content/static and a toc file name;
    // dir is joined under --sources. Reject separators and dot segments.
    if (!/^[A-Za-z0-9][A-Za-z0-9_-]*$/.test(doc.slug)) {
      throw new Error(`${configPath}: docs[${index}].slug must be a single safe path segment`);
    }
    if (
      !/^[A-Za-z0-9][A-Za-z0-9._-]*(?:\/[A-Za-z0-9][A-Za-z0-9._-]*)*$/.test(doc.dir) ||
      doc.dir.split("/").some((part) => part === "." || part === "..")
    ) {
      throw new Error(`${configPath}: docs[${index}].dir must stay under --sources`);
    }
    if (doc.assets && doc.assets !== "all" && doc.assets !== "referenced") {
      throw new Error(`${configPath}: docs[${index}].assets must be "all" or "referenced"`);
    }
    return doc;
  });
}

function parseArgs(argv: string[]) {
  const args: Record<string, string> = {};
  for (let i = 0; i < argv.length; i++) {
    const key = argv[i];
    if (!key.startsWith("--")) continue;
    const name = key.slice(2);
    const value = argv[i + 1];
    if (!value || value.startsWith("--")) {
      args[name] = "true";
    } else {
      args[name] = value;
      i++;
    }
  }
  return args;
}

function ensureDir(dir: string) {
  fs.mkdirSync(dir, { recursive: true });
}

function escapeToml(value: string) {
  return JSON.stringify(value);
}

/** True when `child` is `parent` or lives under it (lexical check). */
function isSameOrInside(child: string, parent: string) {
  const c = path.resolve(child);
  const p = path.resolve(parent);
  return c === p || c.startsWith(p + path.sep);
}

function walkFiles(root: string, predicate: (file: string) => boolean) {
  const out: string[] = [];
  const stack = [root];
  while (stack.length) {
    const dir = stack.pop()!;
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      // Book checkouts can contain symlinks. The post-processing helpers below
      // write back into these paths, so a symlinked .md would write through to
      // a host file; skip links entirely, as the converter does.
      if (entry.isSymbolicLink()) continue;
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) stack.push(full);
      else if (predicate(full)) out.push(full);
    }
  }
  return out;
}

function prefixToc(node: any, slug: string, allSlugs: string[]) {
  const already = (value: string) => allSlugs.some((s) => value.startsWith(`${s}/`));
  if (typeof node.path === "string" && node.path.startsWith("@/")) {
    const rest = node.path.slice(2);
    if (rest && !already(rest)) node.path = `@/${slug}/${rest}`;
  }
  if (typeof node.key === "string" && node.key && !already(node.key)) {
    node.key = `${slug}/${node.key}`;
  }
  if (Array.isArray(node.keys)) {
    node.keys = node.keys.map((key: string) => (already(key) ? key : `${slug}/${key}`));
  }
  for (const child of node.children ?? []) prefixToc(child, slug, allSlugs);
  for (const item of node.items ?? []) prefixToc(item, slug, allSlugs);
}

/** 改写 GitBook 转换后的内部链接，让整本书落到自己的顶层目录下。 */
function prefixMarkdownLinks(root: string, slug: string, allSlugs: string[]) {
  const re = new RegExp(`@/(?!(?:${allSlugs.join("|")})/)`, "g");
  for (const file of walkFiles(root, (f) => f.endsWith(".md"))) {
    const text = fs.readFileSync(file, "utf8");
    const next = text.replace(re, `@/${slug}/`);
    if (next !== text) fs.writeFileSync(file, next);
  }
}

/**
 * 页面 front matter 的 `[extra] nav_key` 必须与 toc 的 `key` 同步加 `slug/`
 * 前缀，否则主题的严格比较会让多书站点的 active 高亮全部失效。
 */
function prefixNavKeys(root: string, slug: string, allSlugs: string[]) {
  const re = /^(\s*nav_key\s*=\s*")([^"]*)(")/gm;
  for (const file of walkFiles(root, (f) => f.endsWith(".md"))) {
    const text = fs.readFileSync(file, "utf8");
    const next = text.replace(re, (whole, prefix: string, key: string, suffix: string) => {
      if (!key || allSlugs.some((s) => key.startsWith(`${s}/`))) return whole;
      return `${prefix}${slug}/${key}${suffix}`;
    });
    if (next !== text) fs.writeFileSync(file, next);
  }
}

type HeadingMap = Map<string, string>;

/** 少见的旧锚点没有编号可对照，这里登记演示书稿里的已知别名。 */
const ANCHOR_ALIASES: Record<string, string> = {
  "diao-shi-pxe-wen-ti": "35.10.3",
};

/** 从标题行里收集“编号 → 显式 ID”，用于修复 GitBook 留下的旧锚点。
 * 同时登记去点形式（35.5.11 → 35511），兼容旧站省略小数点的锚点。 */
function collectHeadings(root: string): Map<string, HeadingMap> {
  const maps = new Map<string, HeadingMap>();
  for (const file of walkFiles(root, (f) => f.endsWith(".md"))) {
    const map: HeadingMap = new Map();
    for (const line of fs.readFileSync(file, "utf8").split(/\r?\n/)) {
      const heading = line.match(/^#{1,6}\s+(.+?)\s*$/);
      if (!heading) continue;
      let text = heading[1];
      const explicit = text.match(/\s*\{#([^}]+)\}\s*$/);
      if (!explicit) continue;
      text = text.slice(0, explicit.index).trim();
      const id = explicit[1];
      // Some books link to `#4-故障排除`, which is the generated id without
      // the leading underscore; register that spelling too.
      map.set(id.replace(/^_/, "").toLowerCase(), id);
      const number = text.match(/^([A-Za-z0-9]+(?:\.[A-Za-z0-9]+)+)\.?\s/);
      if (!number) continue;
      const dotted = number[1].toLowerCase();
      map.set(dotted, id);
      const compact = dotted.replace(/\./g, "");
      if (/^\d+$/.test(compact)) map.set(compact, id);
    }
    maps.set(file, map);
  }
  return maps;
}

/**
 * 书稿里的跨页链接沿用 GitBook 的 `#id-23.3.16.-kuo-zhan-chi` 形式，
 * 转换器生成的是标题的中文显式 ID；按标题编号把两者对应起来。
 */
function normalizeAnchors(contentRoot: string) {
  const headings = collectHeadings(contentRoot);
  let fixed = 0;
  let unmatched = 0;
  let stripped = 0;
  const samples: string[] = [];

  for (const file of walkFiles(contentRoot, (f) => f.endsWith(".md"))) {
    const text = fs.readFileSync(file, "utf8");
    const next = text.replace(/\]\(([^)\s]+)\)/g, (whole, rawTarget: string) => {
      const hash = rawTarget.indexOf("#");
      if (hash < 0) return whole;
      const target = rawTarget.slice(0, hash);
      // Only internal `@/…` links have heading targets to remap.
      if (/^(?:[a-z][a-z0-9+.-]*:|\/\/)/i.test(target)) return whole;
      const fragment = decodeURIComponent(rawTarget.slice(hash + 1));
      // GitBook 的锚点有 `id-23.3.16.-...`、`a.2.6.-...`、`35511-...`
      // 几种形式；前两种带编号，第三种把编号里的点省掉了。
      const key = fragment.startsWith("id-") ? fragment.slice(3) : fragment;
      const dotted = key.match(/^([A-Za-z0-9]+(?:\.[A-Za-z0-9]+)+)\.?(?:-|$)/);
      const compact = key.match(/^(\d{3,})(?:-|$)/);
      const candidates = [
        dotted?.[1]?.toLowerCase(),
        compact?.[1],
        ANCHOR_ALIASES[fragment],
        key.replace(/^_/, "").toLowerCase(),
      ].filter(Boolean) as string[];
      const targetFile = target
        ? path.join(contentRoot, decodeURIComponent(target.replace(/^@\//, "")))
        : file;
      const map = headings.get(targetFile);
      let id = "";
      for (const candidate of candidates) {
        const hit = map?.get(candidate);
        if (hit) {
          id = hit;
          break;
        }
      }
      if (!id) {
        unmatched++;
        if (samples.length < 10) samples.push(`${path.relative(contentRoot, targetFile)}#${fragment}`);
        // Cross-page anchors without a heading match still keep the page link;
        // same-page anchors fall back to the page top. Both beat a dead anchor.
        if (target) {
          stripped++;
          return `](${target})`;
        }
        stripped++;
        return "](#)";
      }
      fixed++;
      return `](${target}#${id})`;
    });
    if (next !== text) fs.writeFileSync(file, next);
  }
  return { fixed, unmatched, stripped, samples };
}

/** 转换器会保留原书里的空链接（`[文字]()`），Zola 无法解析，退化为纯文本。 */
function softenEmptyLinks(contentRoot: string) {
  let count = 0;
  for (const file of walkFiles(contentRoot, (f) => f.endsWith(".md"))) {
    const text = fs.readFileSync(file, "utf8");
    const next = text.replace(/!?\[([^\]]*)\]\(\)/g, "$1");
    if (next !== text) {
      count++;
      fs.writeFileSync(file, next);
    }
  }
  return count;
}

/** SUMMARY.md 不是站点页面；把指向它的链接改到所在目录的首页。 */
function fixSummaryLinks(contentRoot: string) {
  let fixed = 0;
  for (const file of walkFiles(contentRoot, (f) => f.endsWith(".md"))) {
    const text = fs.readFileSync(file, "utf8");
    const next = text.replace(/\]\(@\/([^)\s]*?)SUMMARY\.md\)/g, (whole, prefix: string) => {
      const rel = `${prefix}_index.md`;
      if (!fs.existsSync(path.join(contentRoot, rel))) return whole;
      fixed++;
      return `](@/${rel})`;
    });
    if (next !== text) fs.writeFileSync(file, next);
  }
  return fixed;
}

/**
 * 列表项里的围栏代码块：转换器给开启围栏加了 `label=` 后可能把它顶格化，
 * 结束围栏仍保留四空格缩进，Zola 会把结束围栏当作代码内容，后面的标题
 * 也随之丢失。把这种“顶格开启、缩进结束”的结束围栏改回顶格。
 */
function fixFencedCodeBlocks(contentRoot: string) {
  let fixed = 0;
  for (const file of walkFiles(contentRoot, (f) => f.endsWith(".md"))) {
    const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
    let inFence = false;
    let marker = "";
    let indent = 0;
    let changed = false;
    for (let i = 0; i < lines.length; i++) {
      const match = lines[i].match(/^(\s*)(`{3,}|~{3,})(.*)$/);
      if (!match) continue;
      if (!inFence) {
        inFence = true;
        marker = match[2][0];
        indent = match[1].length;
        continue;
      }
      if (match[2][0] !== marker || match[3].trim() !== "") continue;
      if (indent === 0 && match[1].length > 0) {
        lines[i] = match[2];
        fixed++;
        changed = true;
      }
      inFence = false;
    }
    if (changed) fs.writeFileSync(file, lines.join("\n"));
  }
  return fixed;
}

/**
 * GitBook 书稿里偶有链接大小写与磁盘文件名不一致（例如 `11-Why_UNIX.md`
 * 指向 `11-Why_Unix.md`）。Windows 不区分大小写，Linux 会直接找不到文件；
 * 构建前按实际文件名把书稿内的链接改回正确大小写。
 */
function normalizeSourceCase(sourceDir: string) {
  const files = walkFiles(sourceDir, () => true).map((file) =>
    path.relative(sourceDir, file).split(path.sep).join("/"),
  );
  const byLower = new Map<string, string>();
  const conflicts = new Set<string>();
  for (const file of files) {
    const key = file.toLowerCase();
    if (byLower.has(key) && byLower.get(key) !== file) {
      conflicts.add(key);
    } else {
      byLower.set(key, file);
    }
  }
  let fixed = 0;
  for (const file of files.filter((name) => name.endsWith(".md"))) {
    const abs = path.join(sourceDir, file);
    const text = fs.readFileSync(abs, "utf8");
    const dir = path.posix.dirname(file);
    const next = text.replace(/\]\(([^)\s]+)\)/g, (whole, raw: string) => {
      if (/^(?:[a-z][a-z0-9+.-]*:|\/\/|#|@\/)/i.test(raw)) return whole;
      const clean = raw.split("#")[0].split("?")[0];
      if (!clean) return whole;
      let decoded: string;
      try {
        decoded = decodeURIComponent(clean);
      } catch {
        return whole;
      }
      const resolved = path.posix.normalize(
        path.posix.join(dir === "." ? "" : dir, decoded),
      );
      const key = resolved.toLowerCase();
      if (conflicts.has(key)) return whole;
      const actual = byLower.get(key);
      if (!actual || actual === resolved) return whole;
      fixed++;
      return `](${actual}${raw.slice(clean.length)})`;
    });
    if (next !== text) fs.writeFileSync(abs, next);
  }
  for (const key of conflicts) {
    console.warn(`warning: case-insensitive path conflict: ${key}`);
  }
  return fixed;
}

type SiteNavItem = { text: string; link: string };
type SiteSocialLink = { icon: string; link: string; label: string };

/** 站点级配置（`--site-config`，TOML）。主题仓库不保存任何站点专属值：
 *  标题、导航、统计与首页正文都由部署它的仓库提供。 */
type SiteConfig = {
  title: string;
  description: string;
  site_title: string;
  default_language: string;
  logo: string;
  logo_width: number;
  logo_height: number;
  favicon: string;
  analytics_google: string;
  analytics_google_loader: string;
  /** 首页 Markdown；`{{docs}}` 会替换成文档列表。 */
  home: string;
  /** 文档列表之后追加的顶部导航项。 */
  nav_extra: SiteNavItem[];
  social_links: SiteSocialLink[];
};

const DEFAULT_SITE: SiteConfig = {
  title: "多文档站点",
  description: "",
  site_title: "",
  default_language: "zh-CN",
  logo: "logo.svg",
  logo_width: 24,
  logo_height: 24,
  favicon: "favicon.ico",
  analytics_google: "",
  analytics_google_loader: "",
  home: "",
  nav_extra: [],
  social_links: [{ icon: "rss", link: "/feed.rss", label: "RSS" }],
};

function loadSiteConfig(configPath?: string): SiteConfig {
  if (!configPath) return DEFAULT_SITE;
  const raw = Bun.TOML.parse(fs.readFileSync(path.resolve(configPath), "utf8")) as Record<
    string,
    unknown
  >;
  const text = (key: string, fallback: string) =>
    typeof raw[key] === "string" ? (raw[key] as string) : fallback;
  const size = (key: string, fallback: number) =>
    typeof raw[key] === "number" ? (raw[key] as number) : fallback;
  const navExtra = Array.isArray(raw.nav_extra)
    ? (raw.nav_extra as Record<string, unknown>[])
        .filter((item) => typeof item?.text === "string" && typeof item?.link === "string")
        .map((item) => ({ text: String(item.text), link: String(item.link) }))
    : DEFAULT_SITE.nav_extra;
  const socialLinks = Array.isArray(raw.social_links)
    ? (raw.social_links as Record<string, unknown>[])
        .filter((item) => typeof item?.icon === "string" && typeof item?.link === "string")
        .map((item) => ({
          icon: String(item.icon),
          link: String(item.link),
          label: typeof item.label === "string" ? item.label : "",
        }))
    : DEFAULT_SITE.social_links;
  return {
    title: text("title", DEFAULT_SITE.title),
    description: text("description", DEFAULT_SITE.description),
    site_title: text("site_title", DEFAULT_SITE.site_title),
    default_language: text("default_language", DEFAULT_SITE.default_language),
    logo: text("logo", DEFAULT_SITE.logo),
    logo_width: size("logo_width", DEFAULT_SITE.logo_width),
    logo_height: size("logo_height", DEFAULT_SITE.logo_height),
    favicon: text("favicon", DEFAULT_SITE.favicon),
    analytics_google: text("analytics_google", ""),
    analytics_google_loader: text("analytics_google_loader", ""),
    home: text("home", ""),
    nav_extra: navExtra,
    social_links: socialLinks,
  };
}

function writeSiteFiles(options: {
  output: string;
  baseUrl: string;
  themeRoot: string;
  docs: DocSpec[];
  site: SiteConfig;
}) {
  const { output, baseUrl, themeRoot, docs, site } = options;
  const feedUrl = baseUrl ? `${baseUrl}/feed.rss` : "";
  const analyticsToml = [
    site.analytics_google ? `analytics_google = ${escapeToml(site.analytics_google)}` : "",
    site.analytics_google_loader
      ? `analytics_google_loader = ${escapeToml(site.analytics_google_loader)}`
      : "",
  ]
    .filter(Boolean)
    .join("\n");
  const docList = docs
    .map((doc) => `- [《${doc.title}》](@/${doc.slug}/_index.md)`)
    .join("\n");
  const home = (
    site.home || `# ${site.title}\n\n这里汇总以下文档：\n\n{{docs}}\n`
  ).replace("{{docs}}", docList);
  const navLines = [
    ...docs.map(
      (doc) =>
        `  { text = ${escapeToml(doc.title)}, link = ${escapeToml(`@/${doc.slug}/_index.md`)} },`,
    ),
    ...site.nav_extra.map(
      (item) => `  { text = ${escapeToml(item.text)}, link = ${escapeToml(item.link)} },`,
    ),
  ].join("\n");
  const socialLines = site.social_links
    .map(
      (item) =>
        `  { icon = ${escapeToml(item.icon)}, link = ${escapeToml(item.link)}, label = ${escapeToml(item.label)} },`,
    )
    .join("\n");

  fs.writeFileSync(
    path.join(output, "content", "_index.md"),
    `+++
title = ${escapeToml(site.title)}
sort_by = "weight"
template = "index.html"
+++
${home.trim()}
`,
  );

  fs.writeFileSync(
    path.join(output, "toc.json"),
    JSON.stringify(
      {
        groups: docs.map((doc) => ({
          title: `《${doc.title}》`,
          items: [
            {
              title: "开始阅读",
              path: `@/${doc.slug}/_index.md`,
            },
          ],
        })),
      },
      null,
      2,
    ) + "\n",
  );

  const zola = `# 由 bin/build-multidoc-demo.ts 生成，请勿手工修改。
base_url = ${escapeToml(baseUrl)}
title = ${escapeToml(site.title)}
description = ${escapeToml(site.description)}
default_language = ${escapeToml(site.default_language)}
theme = "zola-vitepress-theme"
compile_sass = false
minify_html = false
build_search_index = false
generate_feeds = true
feed_filenames = ["feed.xml"]
feed_limit = 20
hard_link_static = false
skip_content_templating = ["**/*.md"]

[slugify]
paths = "safe"
taxonomies = "on"
anchors = "on"

[markdown]
smart_punctuation = false
bottom_footnotes = true
lazy_async_image = false
github_alerts = true
insert_anchor_links = "right"
external_links_target_blank = true
external_links_no_referrer = true
external_links_external = false

[markdown.highlighting]
style = "inline"
light_theme = "github-light"
dark_theme = "github-dark"
error_on_missing_language = false
add_color_scheme = false
data_attr_position = "pre"

[link_checker]
internal_level = "error"

[extra]
site_title = ${escapeToml(site.site_title)}
logo = ${escapeToml(site.logo)}
logo_width = ${site.logo_width}
logo_height = ${site.logo_height}
favicon = ${escapeToml(site.favicon)}
feed_url = ${escapeToml(feedUrl)}
outline_level = "deep"
pagefind = true
math = true
lightbox = true
copy_code = true
${analyticsToml ? `${analyticsToml}\n` : ""}nav = [
${navLines}
]
social_links = [
${socialLines}
]
`;
  fs.writeFileSync(path.join(output, "zola.toml"), zola);

  ensureDir(path.join(output, "themes"));
  const themeDest = path.join(output, "themes", "zola-vitepress-theme");
  if (fs.existsSync(themeDest)) fs.rmSync(themeDest, { recursive: true, force: true });
  fs.symlinkSync(themeRoot, themeDest, process.platform === "win32" ? "junction" : "dir");

  fs.copyFileSync(path.join(themeRoot, "pagefind.yml"), path.join(output, "pagefind.yml"));
  const buildScript = path.join(output, "build.sh");
  fs.writeFileSync(buildScript, GENERATED_BUILD_SH);
  try {
    fs.chmodSync(buildScript, 0o755);
  } catch {
    // Windows has no executable bit.
  }
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const themeRoot = path.resolve(args["theme-path"] || ".");
  const sources = path.resolve(args.sources || "sources");
  const output = path.resolve(args.output || "demo");
  const baseUrl = (args["base-url"] || "").replace(/\/$/, "");
  const preset = path.resolve(args.preset || path.join(themeRoot, "presets", "freebsd.json"));
  const site = loadSiteConfig(args["site-config"]);
  const docs = loadDocs(args.config);

  // The script deletes the output tree before rebuilding it. Refuse outputs
  // that would remove the working copy, the theme or the book sources.
  if (
    output === path.parse(output).root ||
    output === process.cwd() ||
    isSameOrInside(process.cwd(), output) ||
    isSameOrInside(themeRoot, output) ||
    isSameOrInside(sources, output) ||
    isSameOrInside(output, sources)
  ) {
    throw new Error(`refusing to remove unsafe output directory: ${output}`);
  }
  fs.rmSync(output, { recursive: true, force: true });
  ensureDir(path.join(output, "content"));
  ensureDir(path.join(output, "static"));

  const allSlugs = docs.map((doc) => doc.slug);
  const workRoot = path.join(output, ".build");
  ensureDir(workRoot);

  try {
    for (const doc of docs) {
      const source = path.join(sources, doc.dir);
      if (!isSameOrInside(source, sources)) {
        throw new Error(`${doc.title}: source escapes --sources: ${doc.dir}`);
      }
      if (!fs.existsSync(path.join(source, "SUMMARY.md"))) {
        throw new Error(`${doc.title}: SUMMARY.md not found in ${source}`);
      }
      const caseFixes = normalizeSourceCase(source);
      if (caseFixes) console.log(`  normalized ${caseFixes} case-sensitive link(s)`);
      const work = path.join(workRoot, doc.slug);
      console.log(`\n==> ${doc.title} (${doc.repo})`);
      const command = [
        "run",
        path.join(themeRoot, "bin", "gitbook2zola.ts"),
        "--source",
        source,
        "--output",
        work,
        "--base-url",
        baseUrl || "http://localhost:1111",
        "--preset",
        preset,
        "--theme-path",
        themeRoot,
      ];
      if (doc.assets) command.push("--assets", doc.assets);
      const proc = Bun.spawn(["bun", ...command], {
        cwd: themeRoot,
        stdout: "inherit",
        stderr: "inherit",
      });
      if ((await proc.exited) !== 0) {
        throw new Error(`${doc.title}: conversion failed`);
      }

      const content = path.join(work, "content");
      const staticDir = path.join(work, "static");
      if (!fs.existsSync(path.join(content, "_index.md"))) {
        throw new Error(`${doc.title}: converted book has no _index.md`);
      }
      fs.cpSync(content, path.join(output, "content", doc.slug), { recursive: true });
      if (fs.existsSync(staticDir)) {
        fs.cpSync(staticDir, path.join(output, "static", doc.slug), { recursive: true });
      }
      prefixMarkdownLinks(path.join(output, "content", doc.slug), doc.slug, allSlugs);
      prefixNavKeys(path.join(output, "content", doc.slug), doc.slug, allSlugs);

      const toc = JSON.parse(fs.readFileSync(path.join(work, "toc.json"), "utf8"));
      for (const group of toc.groups ?? []) prefixToc(group, doc.slug, allSlugs);
      fs.writeFileSync(
        path.join(output, `toc.doc.${doc.slug}.json`),
        JSON.stringify(toc, null, 2) + "\n",
      );
    }

    // 站点级图标取自第一本书的 static 根目录。
    for (const name of ["favicon.ico", "logo.svg"]) {
      const file = path.join(workRoot, docs[0].slug, "static", name);
      if (fs.existsSync(file)) fs.copyFileSync(file, path.join(output, "static", name));
    }

    const fences = fixFencedCodeBlocks(path.join(output, "content"));
    const summaryLinks = fixSummaryLinks(path.join(output, "content"));
    const anchors = normalizeAnchors(path.join(output, "content"));
    const empty = softenEmptyLinks(path.join(output, "content"));
    console.log(
      `\nFences fixed: ${fences}; anchors: fixed ${anchors.fixed}, stripped ${anchors.stripped}, unmatched ${anchors.unmatched}; SUMMARY links fixed: ${summaryLinks}; empty links softened: ${empty}`,
    );
    if (anchors.samples.length) {
      console.log("Unmatched anchor samples:");
      for (const sample of anchors.samples) console.log(`  - ${sample}`);
    }

    writeSiteFiles({ output, baseUrl, themeRoot, docs, site });
    console.log(`\nMulti-document site generated at ${output}`);
  } finally {
    fs.rmSync(workRoot, { recursive: true, force: true });
  }
}

await main();
