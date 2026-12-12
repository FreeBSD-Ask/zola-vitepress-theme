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
import {
  fixFencedCodeBlocks,
  fixSummaryLinks,
  normalizeAnchors,
  softenEmptyLinks,
  stripZeroWidth,
  walkFiles,
} from "./lib/content-fixes";
import { DEFAULT_PRELOAD, firstScreenText, loadFontSubsets, pagePreloadSubsets, renderedMarkdownText, subsetsForText } from "./lib/font-subsets";
import { buildCriticalFonts } from "./lib/critical-fonts";

type DocSpec = {
  slug: string;
  dir: string;
  title: string;
  repo: string;
  /** 编辑链接指向的分支；缺省为 main。 */
  branch?: string;
  assets?: "all" | "referenced";
  /** 顶栏第二行的图书分类（首尾空白已去除，至多 40 个字符）；
   *  省略时归入以 nav_docs_title 命名的组。 */
  group?: string;
};

/** slug 可用的字符：它会成为目录名、toc 文件名，还会拼进 activeMatch 的正则。 */
const SAFE_SLUG_RE = /^[A-Za-z0-9][A-Za-z0-9_-]*$/;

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
    if (!SAFE_SLUG_RE.test(doc.slug)) {
      throw new Error(`${configPath}: docs[${index}].slug must be a single safe path segment`);
    }
    if (
      !/^[A-Za-z0-9][A-Za-z0-9._-]*(?:\/[A-Za-z0-9][A-Za-z0-9._-]*)*$/.test(doc.dir) ||
      doc.dir.split("/").some((part) => part === "." || part === "..")
    ) {
      throw new Error(`${configPath}: docs[${index}].dir must stay under --sources`);
    }
    if (
      doc.branch !== undefined &&
      (typeof doc.branch !== "string" ||
        !/^[A-Za-z0-9][A-Za-z0-9._/-]*$/.test(doc.branch) ||
        doc.branch.split("/").some((part) => !part || part === "." || part === ".."))
    ) {
      throw new Error(`${configPath}: docs[${index}].branch must be a safe git ref`);
    }
    if (doc.assets && doc.assets !== "all" && doc.assets !== "referenced") {
      throw new Error(`${configPath}: docs[${index}].assets must be "all" or "referenced"`);
    }
    if (doc.group !== undefined) {
      // 分类名会原样成为顶栏第二行的标题：去掉首尾空白后必须非空、保持
      // 短小且不含控制字符。归一化后的值写回 doc，分组与输出都以它为准。
      const group = typeof doc.group === "string" ? doc.group.trim() : "";
      if (!group) {
        throw new Error(`${configPath}: docs[${index}].group must be a non-empty string`);
      }
      // 按码点计数，中文与 emoji 都算一个字符。
      if ([...group].length > 40) {
        throw new Error(`${configPath}: docs[${index}].group must be at most 40 characters`);
      }
      if (/\p{Cc}/u.test(group)) {
        throw new Error(
          `${configPath}: docs[${index}].group must not contain control characters`,
        );
      }
      doc.group = group;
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

/**
 * 每本书的编辑入口都在自己的仓库里。多书站点只配置一个
 * `edit_link_pattern` 时，它只能指向其中一本书；这里按页面
 * `[extra] edit_path`（相对书稿仓库根目录）为每页写入绝对地址，
 * 主题优先使用该字段，单书站点继续走 `edit_link_pattern`。
 */
function addEditLinks(root: string, repo: string, branch: string) {
  const base = `https://github.com/${repo}/edit/${branch}/`;
  for (const file of walkFiles(root, (f) => f.endsWith(".md"))) {
    const text = fs.readFileSync(file, "utf8");
    const front = /^\+\+\+\r?\n([\s\S]*?)\r?\n\+\+\+\r?\n/.exec(text);
    if (!front) continue;
    if (/^\s*edit_link\s*=/m.test(front[1])) continue;
    const editPath = /^\s*edit_path\s*=\s*"([^"]*)"/m.exec(front[1]);
    if (!editPath || !editPath[1]) continue;
    const next = text.replace(
      /^\[extra\]\r?\n/m,
      `[extra]\nedit_link = ${JSON.stringify(base + editPath[1])}\n`,
    );
    if (next !== text) fs.writeFileSync(file, next);
  }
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
/** 站点页脚的两个文案；至少给出其一，由主题渲染为站点页脚。 */
type SiteFooter = { message?: string; copyright?: string };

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
  /** 顶栏文档菜单的标题；所有文档收进这个点击展开的菜单。启用了图书分类
   *  （section_nav）后菜单让位给第二行导航，它改作未分组文档所在分组的名字。 */
  nav_docs_title: string;
  /** 文档列表之后追加的顶部导航项。 */
  nav_extra: SiteNavItem[];
  social_links: SiteSocialLink[];
  /** 站点配置的 `[footer]` 表；未配置时为 undefined。 */
  footer?: SiteFooter;
};

const DEFAULT_SITE: SiteConfig = {
  title: "多文档站点",
  description: "",
  site_title: "",
  default_language: "zh-CN",
  logo: "logo.svg",
  logo_width: 32,
  logo_height: 32,
  favicon: "favicon.ico",
  analytics_google: "",
  analytics_google_loader: "",
  home: "",
  nav_docs_title: "文档",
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
  const footerTable: Record<string, unknown> =
    raw.footer && typeof raw.footer === "object" && !Array.isArray(raw.footer)
      ? (raw.footer as Record<string, unknown>)
      : {};
  // 两个文案都是可选字符串，空白值视同未配置；全都没有时保持 undefined，
  // 生成的 zola.toml 也就不输出 footer。
  const footerText = (key: string) => {
    const value = footerTable[key];
    return typeof value === "string" && value.trim() ? value.trim() : undefined;
  };
  const footerMessage = footerText("message");
  const footerCopyright = footerText("copyright");
  const footer: SiteFooter | undefined =
    footerMessage !== undefined || footerCopyright !== undefined
      ? { message: footerMessage, copyright: footerCopyright }
      : undefined;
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
    nav_docs_title: text("nav_docs_title", DEFAULT_SITE.nav_docs_title),
    nav_extra: navExtra,
    social_links: socialLinks,
    footer,
  };
}

/** 顶栏第二行的一个图书分类。`items` 是组内书目；只有一本书的分类另带
 *  `link`，模板据此渲染成直接链接而不是下拉菜单。 */
type SectionNavGroup = {
  title: string;
  activeMatch: string;
  link?: string;
  items: Array<SiteNavItem & { activeMatch: string }>;
};

/**
 * 顶栏第二行的图书分类。只要有一本书声明了 `group` 就启用：分组按在 docs
 * 中首次出现的顺序排列，没有 `group` 的书归入以 `docsTitle` 命名的组，保证
 * 书目一本不丢。没有书分组时返回空数组，顶栏维持原来的“文档”菜单。
 */
function buildSectionNav(docs: DocSpec[], docsTitle: string): SectionNavGroup[] {
  if (!docs.some((doc) => doc.group?.trim())) return [];
  const fallback = docsTitle.trim() || DEFAULT_SITE.nav_docs_title;
  const members = new Map<string, DocSpec[]>();
  for (const doc of docs) {
    const title = doc.group?.trim() || fallback;
    const list = members.get(title);
    if (list) list.push(doc);
    else members.set(title, [doc]);
  }
  return [...members].map(([title, list]) => {
    const slugs = list.map((doc) => {
      // slug 会拼进正则的 alternation：字符集受限时连字符与下划线都是
      // 字面量。内置 DOCS 不经过 loadDocs 的校验，所以这里再查一次。
      if (!SAFE_SLUG_RE.test(doc.slug)) {
        throw new Error(`docs: slug "${doc.slug}" must be a single safe path segment`);
      }
      return doc.slug;
    });
    // 每本书也带 activeMatch，菜单里当前书目的高亮才能覆盖到书内页面。
    const items = list.map((doc) => ({
      text: doc.title,
      link: `@/${doc.slug}/_index.md`,
      activeMatch: `^/${doc.slug}/`,
    }));
    return {
      title,
      activeMatch: `^/(${slugs.join("|")})/`,
      // 组里只有一本书时，分类本身就是这本书的入口。
      ...(list.length === 1 ? { link: items[0].link } : {}),
      items,
    };
  });
}

/** `[footer]` 透传为 `[extra] footer` 内联表；两个文案只写存在的那些。 */
function footerToml(footer: SiteFooter): string {
  const fields: string[] = [];
  if (footer.message !== undefined) fields.push(`message = ${escapeToml(footer.message)}`);
  if (footer.copyright !== undefined) fields.push(`copyright = ${escapeToml(footer.copyright)}`);
  return fields.length ? `footer = { ${fields.join(", ")} }\n` : "";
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
  const homeText = firstScreenText({ title: site.title, body: home, headings: [], sidebar: [] });
  const homePreload = pagePreloadSubsets(
    path.join(themeRoot, "static", "css", "fonts.css"),
    homeText,
  );
  const docMenuItems = docs
    .map(
      (doc) =>
        `    { text = ${escapeToml(doc.title)}, link = ${escapeToml(`@/${doc.slug}/_index.md`)} },`,
    )
    .join("\n");
  const sectionNav = buildSectionNav(docs, site.nav_docs_title);
  const navExtraLines = site.nav_extra.map(
    (item) => `  { text = ${escapeToml(item.text)}, link = ${escapeToml(item.link)} },`,
  );
  // 默认所有文档收进一个点击展开的菜单，顶栏只留一个“文档”按钮；其余站点
  // 链接平铺在它右侧。避免十几本书把顶栏挤成一排、在中等宽度下全部折进 ⋯。
  // 启用第二行分类导航后书目都在第二行，第一行只留 nav_extra 的平铺项。
  const navLines = sectionNav.length
    ? navExtraLines
    : [
        `  { text = ${escapeToml(site.nav_docs_title)}, items = [`,
        docMenuItems,
        `  ] },`,
        ...navExtraLines,
      ];
  // 每个分类是一个内联表：首行是标题、activeMatch（单本书的分类再加 link），
  // 其后逐行列出书目。内联表跨行与上面 nav 的写法一致，Zola 的解析器接受。
  const sectionNavLines = sectionNav
    .map((group) => {
      const head = [
        `title = ${escapeToml(group.title)}`,
        `activeMatch = ${escapeToml(group.activeMatch)}`,
        ...(group.link ? [`link = ${escapeToml(group.link)}`] : []),
      ];
      const items = group.items
        .map(
          (item) =>
            // 每行都以逗号结尾（TOML 数组允许尾随逗号），否则多本书的分组无法解析。
            `      { text = ${escapeToml(item.text)}, link = ${escapeToml(item.link)}, activeMatch = ${escapeToml(item.activeMatch)} },`,
        )
        .join("\n");
      return `  { ${head.join(", ")}, items = [\n${items}\n  ] },`;
    })
    .join("\n");
  const navToml = navLines.length ? `nav = [\n${navLines.join("\n")}\n]\n` : "nav = []\n";
  const sectionNavToml = sectionNav.length
    ? `section_nav = [\n${sectionNavLines}\n]\n`
    : "";
  const footerLine = site.footer ? footerToml(site.footer) : "";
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
${homePreload.length || homeText ? `[extra]\n${homePreload.length ? `font_preload = [${homePreload.join(", ")}]\n` : ""}${homeText ? `critical_text = ${JSON.stringify(homeText)}\n` : ""}` : ""}+++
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
${analyticsToml ? `${analyticsToml}\n` : ""}${navToml}${sectionNavToml}social_links = [
${socialLines}
]
${footerLine}`;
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
  // A `demo/` inside the theme checkout is the normal deployment layout, but
  // the delete-and-rebuild step must never target one of its source trees.
  const THEME_SOURCE_DIRS = [
    ".github", "bin", "content", "docs", "licenses", "presets",
    "sass", "schema", "static", "templates", "themes", "tools",
  ];
  if (THEME_SOURCE_DIRS.some((dir) => isSameOrInside(output, path.join(themeRoot, dir)))) {
    throw new Error(`refusing to remove a theme source directory: ${output}`);
  }
  fs.rmSync(output, { recursive: true, force: true });
  ensureDir(path.join(output, "content"));
  ensureDir(path.join(output, "static"));

  const allSlugs = docs.map((doc) => doc.slug);
  const workRoot = path.join(output, ".build");
  ensureDir(workRoot);

  // 顶栏的站点名、第二行分类名与书目标题在每一页都可见；把它们的子集并进
  // 每页的预加载列表，避免这些固定文案在首屏单独回退。界面文案（搜索、
  // 目录、主题等）不来自文档，单独列一份。
  const chromeText = [
    site.title,
    site.site_title,
    site.nav_docs_title,
    ...docs.flatMap((doc) => [doc.title, doc.group || ""]),
    ...site.nav_extra.map((item) => item.text),
    "搜索 目录 本页目录 主题 浅色 深色 跟随系统 复制 已复制 上一页 下一页 编辑此页 最后修改于",
  ].join(" ");
  const chromeSubsets = subsetsForText(
    renderedMarkdownText(chromeText),
    loadFontSubsets(path.join(themeRoot, "static", "css", "fonts.css")),
  ).filter((index) => !DEFAULT_PRELOAD.includes(index));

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
        "--font-preload-extra",
        chromeSubsets.join(","),
        // Per-book converters only record the first-screen text; the inline
        // fonts are built once below, after all books are merged.
        "--no-critical-fonts",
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
      addEditLinks(
        path.join(output, "content", doc.slug),
        doc.repo,
        doc.branch || "main",
      );

      const toc = JSON.parse(fs.readFileSync(path.join(work, "toc.json"), "utf8"));
      for (const group of toc.groups ?? []) prefixToc(group, doc.slug, allSlugs);
      // 侧栏顶部显示当前文档标题，并指向本书首页；单书站点没有这两个
      // 字段时主题不渲染该行，行为不变。
      toc.title = doc.title;
      toc.home = `@/${doc.slug}/_index.md`;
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

    const zeroWidth = stripZeroWidth(path.join(output, "content"));
    const fences = fixFencedCodeBlocks(path.join(output, "content"));
    const summaryLinks = fixSummaryLinks(path.join(output, "content"));
    const anchors = normalizeAnchors(path.join(output, "content"));
    const empty = softenEmptyLinks(path.join(output, "content"));
    // 汇总统计只在显式开启调试时输出；正常构建保持控制台干净。
    if (process.env.GITBOOK_VERBOSE === "1") {
      console.log(
        `\nZero-width removed: ${zeroWidth.removed} in ${zeroWidth.files} files; fences fixed: ${fences}; anchors: fixed ${anchors.fixed}, stripped ${anchors.stripped}, unmatched ${anchors.unmatched}; SUMMARY links fixed: ${summaryLinks}; empty links softened: ${empty}`,
      );
      if (anchors.samples.length) {
        console.log("Unmatched anchor samples:");
        for (const sample of anchors.samples) console.log(`  - ${sample}`);
      }
    }

    writeSiteFiles({ output, baseUrl, themeRoot, docs, site });
    if (!args["no-critical-fonts"]) {
      const critical = buildCriticalFonts(path.join(output, "content"), themeRoot);
      console.log(
        `Critical fonts: ${critical.generated}/${critical.pages} pages` +
          (critical.skipped ? ` (skipped: ${critical.skipped})` : ""),
      );
    }
    console.log(`\nMulti-document site generated at ${output}`);
  } finally {
    fs.rmSync(workRoot, { recursive: true, force: true });
  }
}

await main();
