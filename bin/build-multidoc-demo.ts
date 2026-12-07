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
 *     --base-url https://example.com/docs --theme-path .
 */
import fs from "node:fs";
import path from "node:path";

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

function walkFiles(root: string, predicate: (file: string) => boolean) {
  const out: string[] = [];
  const stack = [root];
  while (stack.length) {
    const dir = stack.pop()!;
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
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
      const number = text.match(/^([A-Za-z0-9]+(?:\.[A-Za-z0-9]+)+)\.?\s/);
      if (!number) continue;
      const dotted = number[1].toLowerCase();
      map.set(dotted, explicit[1]);
      const compact = dotted.replace(/\./g, "");
      if (/^\d+$/.test(compact)) map.set(compact, explicit[1]);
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
  const samples: string[] = [];

  for (const file of walkFiles(contentRoot, (f) => f.endsWith(".md"))) {
    const text = fs.readFileSync(file, "utf8");
    const next = text.replace(/\]\(([^)\s]+)\)/g, (whole, rawTarget: string) => {
      const hash = rawTarget.indexOf("#");
      if (hash < 0) return whole;
      const target = rawTarget.slice(0, hash);
      const fragment = decodeURIComponent(rawTarget.slice(hash + 1));
      // GitBook 的锚点有 `id-23.3.16.-...`、`a.2.6.-...`、`35511-...`
      // 几种形式；前两种带编号，第三种把编号里的点省掉了。
      const key = fragment.startsWith("id-") ? fragment.slice(3) : fragment;
      const dotted = key.match(/^([A-Za-z0-9]+(?:\.[A-Za-z0-9]+)+)\.?(?:-|$)/);
      const compact = key.match(/^(\d{3,})(?:-|$)/);
      const headingKey = dotted?.[1].toLowerCase() ?? compact?.[1] ?? ANCHOR_ALIASES[fragment];
      if (!headingKey) return whole;
      const targetFile = target
        ? path.join(contentRoot, decodeURIComponent(target.replace(/^@\//, "")))
        : file;
      const id = headings.get(targetFile)?.get(headingKey);
      if (!id) {
        unmatched++;
        if (samples.length < 10) samples.push(`${path.relative(contentRoot, targetFile)}#${fragment}`);
        return whole;
      }
      fixed++;
      return `](${target}#${id})`;
    });
    if (next !== text) fs.writeFileSync(file, next);
  }
  return { fixed, unmatched, samples };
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

function writeSiteFiles(options: {
  output: string;
  baseUrl: string;
  themeRoot: string;
}) {
  const { output, baseUrl, themeRoot } = options;
  const feedUrl = baseUrl ? `${baseUrl}/feed.rss` : "";

  fs.writeFileSync(
    path.join(output, "content", "_index.md"),
    `+++
title = "FreeBSD 中文文档"
sort_by = "weight"
template = "index.html"
+++
# FreeBSD 中文文档

这里汇总 FreeBSD 中文社区维护的中文文档：

${DOCS.map((doc) => `- [《${doc.title}》](@/${doc.slug}/_index.md)`).join("\n")}

每本书都有独立的目录树；顶部导航可以在文档之间切换。搜索框会检索全部文档。
`,
  );

  fs.writeFileSync(
    path.join(output, "toc.json"),
    JSON.stringify(
      {
        groups: DOCS.map((doc) => ({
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
base_url = "${baseUrl}"
title = "FreeBSD 中文文档"
description = "FreeBSD 中文社区多文档演示"
default_language = "zh-CN"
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
site_title = "FreeBSD 中文社区"
logo = "logo.svg"
logo_width = 24
logo_height = 24
favicon = "favicon.ico"
feed_url = "${feedUrl}"
outline_level = "deep"
pagefind = true
math = true
lightbox = true
copy_code = true
nav = [
${DOCS.map((doc) => `  { text = "${doc.title.replace(/"/g, '\\"')}", link = "@/${doc.slug}/_index.md" },`).join("\n")}
  { text = "FreeBSD 中文社区", link = "https://bsdcn.org" },
  { text = "视频教程Ⅰ", link = "https://www.bilibili.com/video/BV1Qji2YLEgS/" },
]
social_links = [
  { icon = "rss", link = "/feed.rss", label = "RSS" }
]
`;
  fs.writeFileSync(path.join(output, "zola.toml"), zola);

  ensureDir(path.join(output, "themes"));
  const themeDest = path.join(output, "themes", "zola-vitepress-theme");
  if (fs.existsSync(themeDest)) fs.rmSync(themeDest, { recursive: true, force: true });
  fs.symlinkSync(themeRoot, themeDest, process.platform === "win32" ? "junction" : "dir");

  fs.copyFileSync(path.join(themeRoot, "build.ts"), path.join(output, "build.ts"));
  fs.copyFileSync(path.join(themeRoot, "pagefind.yml"), path.join(output, "pagefind.yml"));
  fs.writeFileSync(
    path.join(output, "package.json"),
    JSON.stringify(
      {
        private: true,
        type: "module",
        devDependencies: { pagefind: "^1.6.0" },
      },
      null,
      2,
    ) + "\n",
  );
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const themeRoot = path.resolve(args["theme-path"] || ".");
  const sources = path.resolve(args.sources || "sources");
  const output = path.resolve(args.output || "demo");
  const baseUrl = (args["base-url"] || "").replace(/\/$/, "");
  const preset = path.resolve(args.preset || path.join(themeRoot, "presets", "freebsd.json"));

  if (output === path.parse(output).root || output === process.cwd()) {
    throw new Error(`refusing to remove unsafe output directory: ${output}`);
  }
  fs.rmSync(output, { recursive: true, force: true });
  ensureDir(path.join(output, "content"));
  ensureDir(path.join(output, "static"));

  const allSlugs = DOCS.map((doc) => doc.slug);
  const workRoot = path.join(output, ".build");
  ensureDir(workRoot);

  try {
    for (const doc of DOCS) {
      const source = path.join(sources, doc.dir);
      if (!fs.existsSync(path.join(source, "SUMMARY.md"))) {
        throw new Error(`${doc.title}: SUMMARY.md not found in ${source}`);
      }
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

      const toc = JSON.parse(fs.readFileSync(path.join(work, "toc.json"), "utf8"));
      for (const group of toc.groups ?? []) prefixToc(group, doc.slug, allSlugs);
      fs.writeFileSync(
        path.join(output, `toc.doc.${doc.slug}.json`),
        JSON.stringify(toc, null, 2) + "\n",
      );
    }

    // 站点级图标取自第一本书的 static 根目录。
    for (const name of ["favicon.ico", "logo.svg"]) {
      const file = path.join(workRoot, DOCS[0].slug, "static", name);
      if (fs.existsSync(file)) fs.copyFileSync(file, path.join(output, "static", name));
    }

    const anchors = normalizeAnchors(path.join(output, "content"));
    const empty = softenEmptyLinks(path.join(output, "content"));
    console.log(
      `\nAnchors: fixed ${anchors.fixed}, unmatched ${anchors.unmatched}; empty links softened: ${empty}`,
    );
    if (anchors.samples.length) {
      console.log("Unmatched anchor samples:");
      for (const sample of anchors.samples) console.log(`  - ${sample}`);
    }

    writeSiteFiles({ output, baseUrl, themeRoot });
    console.log(`\nMulti-document site generated at ${output}`);
  } finally {
    fs.rmSync(workRoot, { recursive: true, force: true });
  }
}

await main();
