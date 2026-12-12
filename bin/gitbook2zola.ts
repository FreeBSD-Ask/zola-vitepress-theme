#!/usr/bin/env bun
/**
 * gitbook2zola — convert a GitBook project into a Zola site using
 * zola-vitepress-theme.
 *
 * The converter is deliberately a build-time tool: GitBook keeps navigation in
 * SUMMARY.md and content in flat Markdown files, while Zola derives pages and
 * sections from the content tree. This script bridges the two without patching
 * either format:
 *
 *   - SUMMARY.md                     -> toc.json (sidebar) + page weights
 *   - README.md / dir/README.md      -> _index.md (Zola sections)
 *   - relative *.md links            -> @/ internal links (validated by Zola)
 *   - .gitbook/assets and public/    -> static/ assets
 *   - Reference-site heading numbering -> written into the generated Markdown
 *
 * Usage:
 *   bun run bin/gitbook2zola.ts --source ../FreeBSD-Ask --output ../site \
 *     --base-url https://docs.bsdcn.org --preset presets/freebsd.json
 */

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { GENERATED_BUILD_SH } from "./lib/build-script";
import {
  fixFencedCodeBlocks,
  fixSummaryLinks,
  normalizeAnchors,
  softenEmptyLinks,
  stripZeroWidth,
} from "./lib/content-fixes";
import { firstScreenText, pagePreloadSubsets } from "./lib/font-subsets";
import { buildCriticalFonts } from "./lib/critical-fonts";

type NavItem = {
  title: string;
  target?: string;
  href?: string;
  key?: string;
  path?: string;
  editPath?: string;
  children: NavItem[];
  keys?: string[];
};

type NavGroup = {
  title: string;
  items: NavItem[];
  keys?: string[];
};

type PageRecord = {
  sourceRel: string;
  /** Path the page would have in the default language (used for links/keys). */
  contentRel: string;
  key: string;
  title: string;
  group: NavGroup;
  item: NavItem;
  /** Language code when converting a multilingual book (LANGS.md). */
  lang?: string;
  /** File path under content/: `page.<lang>.md` for non-default languages. */
  physicalRel?: string;
};

type LangSpec = { code: string; label: string; dir: string };

const EXTERNAL_RE = /^(?:[a-z][a-z0-9+.-]*:|\/\/)/i;
const SAFE_EXTERNAL_RE = /^(?:https?:|mailto:|\/\/)/i;
const UNSAFE_SCHEME_RE = /^(?:javascript|vbscript|file):/i;
const DATA_IMAGE_RE = /^data:image\//i;
const SAFE_LANG_RE = /^[A-Za-z0-9][A-Za-z0-9_-]*$/;
const MD_RE = /\.md$/i;

/**
 * Maximum SUMMARY nesting. The tree is walked recursively by tocGroups() and
 * by the theme's sidebar template, so an adversarial SUMMARY with tens of
 * thousands of indentation levels would overflow the call stack. Mirrors
 * MAX_DEPTH in the Rust importer; deeper entries are dropped with a warning.
 */
const MAX_SUMMARY_DEPTH = 64;

/** Resolve `rel` under `root`, or return null when it escapes the directory. */
function resolveInside(root: string, rel: string) {
  const base = path.resolve(root);
  const candidate = path.resolve(root, rel);
  return candidate === base || candidate.startsWith(base + path.sep) ? candidate : null;
}

/** True when `child` is `parent` or lives under it (lexical check). */
function isSameOrInside(child: string, parent: string) {
  const c = path.resolve(child);
  const p = path.resolve(parent);
  return c === p || c.startsWith(p + path.sep);
}

/**
 * True when `candidate` really lives under `root` after resolving symlinks and
 * junctions. `resolveInside()` is lexical only: a book can ship an asset
 * symlink that passes that check but points at a host file, and copyFileSync()
 * would publish it. Every source read that ends up in static/ must use this.
 */
function realInside(root: string, candidate: string) {
  try {
    return isSameOrInside(fs.realpathSync(candidate), fs.realpathSync(root));
  } catch {
    return false;
  }
}

/** True for a real directory (following links) that stays under `root`. */
function realDirectoryInside(root: string, candidate: string) {
  try {
    return fs.statSync(candidate).isDirectory() && realInside(root, candidate);
  } catch {
    return false;
  }
}

/**
 * Language directories come from the book's LANGS.md. They become Zola
 * language codes, translation-file suffixes and output file names, so only a
 * single path segment is accepted; `../`, absolute paths and empty segments
 * are rejected rather than normalised.
 */
function isSafeLangCode(code: string) {
  return SAFE_LANG_RE.test(code) && code !== "." && code !== "..";
}

function parseArgs(argv: string[]) {
  const args: Record<string, string | boolean> = {};
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (!arg.startsWith("--")) continue;
    const key = arg.slice(2);
    const next = argv[i + 1];
    if (!next || next.startsWith("--")) {
      args[key] = true;
    } else {
      args[key] = next;
      i++;
    }
  }
  return args;
}

function posix(p: string) {
  return p.split(path.sep).join("/");
}

function ensureDir(dir: string) {
  fs.mkdirSync(dir, { recursive: true });
}

function escapeToml(value: string) {
  return JSON.stringify(value);
}

/** Serialise a JSON value as a TOML inline value (tables/arrays/scalars). */
function tomlInline(value: any): string {
  if (typeof value === "string") return escapeToml(value);
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (Array.isArray(value)) return `[${value.map(tomlInline).join(", ")}]`;
  if (value && typeof value === "object") {
    const fields = Object.entries(value)
      .filter(([, v]) => v !== undefined)
      .map(([key, v]) => `${/^[A-Za-z0-9_-]+$/.test(key) ? key : escapeToml(key)} = ${tomlInline(v)}`);
    return `{ ${fields.join(", ")} }`;
  }
  return '""';
}

function stripInlineMarkdown(text: string) {
  // 标题里的下划线通常属于标识符（xxx_isa_probe），不能当成强调标记删掉；
  // 先剥离链接与强调，再还原 GitBook 导出的 `\_` 等转义。
  return text
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/[*~`]/g, "")
    .replace(/<[^>]+>/g, "")
    .replace(/\\([\\`*_{}\[\]()#+\-.!])/g, "$1")
    .trim();
}

function decodeTarget(target: string) {
  // GitBook 导出的 SUMMARY/正文常把下划线等转义成 `\_`；不还原就查不到文件。
  const unescaped = target.replace(/\\([\\`*_{}\[\]()#+\-.!])/g, "$1");
  try {
    return decodeURI(unescaped);
  } catch {
    return unescaped;
  }
}

function encodePath(p: string) {
  return p
    .split("/")
    .map((part) => encodeURIComponent(part))
    .join("/");
}

function parseSummary(summary: string, warn?: (message: string) => void): NavGroup[] {
  const groups: NavGroup[] = [];
  let current: NavGroup = { title: "", items: [] };
  groups.push(current);
  const stack: Array<{ indent: number; item: NavItem }> = [];
  let inFence = false;
  let depthWarned = false;

  const lines = summary.split(/\r?\n/);
  for (const line of lines) {
    if (/^\s*```/.test(line)) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;

    const h1 = line.match(/^#\s+(.+?)\s*$/);
    if (h1) {
      current = { title: stripInlineMarkdown(h1[1]), items: [] };
      groups.push(current);
      stack.length = 0;
      continue;
    }

    const h2 = line.match(/^##\s+(.+?)\s*$/);
    if (h2) {
      current = { title: stripInlineMarkdown(h2[1]), items: [] };
      groups.push(current);
      stack.length = 0;
      continue;
    }

    if (/^\s*(?:\*\*\*|---|___)\s*$/.test(line)) continue;

    const itemMatch = line.match(/^(\s*)[*-]\s+(.*)$/);
    if (!itemMatch) continue;

    const indent = itemMatch[1].replace(/\t/g, "  ").length;
    const raw = itemMatch[2].trim();
    const link = raw.match(/^\[(.*?)\]\((.*?)\)\s*$/);
    let title: string;
    let target: string | undefined;
    if (link) {
      title = stripInlineMarkdown(link[1]);
      target = link[2].trim();
    } else {
      title = stripInlineMarkdown(raw);
    }
    const item: NavItem = { title, target, children: [] };

    while (stack.length && indent <= stack[stack.length - 1].indent) {
      stack.pop();
    }
    if (stack.length >= MAX_SUMMARY_DEPTH) {
      if (!depthWarned) {
        depthWarned = true;
        warn?.(`SUMMARY nesting exceeds ${MAX_SUMMARY_DEPTH} levels; deeper entries dropped`);
      }
      continue;
    }
    if (stack.length) {
      stack[stack.length - 1].item.children.push(item);
    } else {
      current.items.push(item);
    }
    stack.push({ indent, item });
  }

  return groups.filter((group) => group.title || group.items.length);
}

function walkMarkdown(root: string, skipDirs: Set<string>) {
  const files: string[] = [];
  function walk(rel: string) {
    const abs = rel ? path.join(root, rel) : root;
    for (const entry of fs.readdirSync(abs, { withFileTypes: true })) {
      if (entry.name.startsWith(".")) continue;
      const childRel = rel ? `${rel}/${entry.name}` : entry.name;
      const childAbs = path.join(abs, entry.name);
      // Never follow symlinks/junctions out of the book: a malicious checkout
      // could otherwise make the converter read (and publish) host files.
      let stat: ReturnType<typeof fs.lstatSync>;
      try {
        stat = fs.lstatSync(childAbs);
      } catch {
        continue;
      }
      if (stat.isSymbolicLink()) continue;
      if (stat.isDirectory()) {
        if (skipDirs.has(entry.name)) continue;
        walk(childRel);
      } else if (stat.isFile() && /\.md$/i.test(entry.name)) {
        files.push(childRel);
      }
    }
  }
  walk("");
  return files;
}

function firstHeading(markdown: string) {
  const match = markdown.match(/^#\s+(.+?)\s*$/m);
  return match ? stripInlineMarkdown(match[1]) : "";
}

function contentPathForSource(sourceRel: string) {
  const normalized = posix(sourceRel);
  const parts = normalized.split("/");
  const file = parts.pop()!;
  if (file.toLowerCase() === "readme.md") {
    return parts.length ? `${parts.join("/")}/_index.md` : "_index.md";
  }
  // The reference site serves both README.md and index.md as the directory route
  // (`/dir/`), so both become the Zola section index.
  if (file.toLowerCase() === "index.md") {
    return parts.length ? `${parts.join("/")}/_index.md` : "_index.md";
  }
  return normalized;
}

function urlDepth(contentRel: string) {
  const parts = posix(contentRel).split("/");
  const file = parts.pop()!;
  if (file === "_index.md" || file === "index.md") return parts.length;
  return parts.length + 1;
}

function relativePrefix(depth: number) {
  return depth ? "../".repeat(depth) : "";
}

/**
 * Slugify headings with the same rules as the reference site, so the heading
 * ids stay compatible with existing deep links.
 */
function headingSlug(text: string) {
  return text
    .normalize("NFKD")
    .replace(/[\u0300-\u036F]/g, "")
    .replace(/[\u0000-\u001f]/g, "")
    .replace(/[\s~`!@#$%^&*()\-_+=[\]{}|\\;:"'“”‘’<>,.?/]+/g, "-")
    .replace(/-{2,}/g, "-")
    .replace(/^-+|-+$/g, "")
    .replace(/^(\d)/, "_$1")
    .toLowerCase();
}

function rewriteHeadings(markdown: string) {
  let h1Prefix = "";
  let skipNumbering = false;
  const counters = new Array(7).fill(0);
  const seen = new Map<string, number>();
  let inFence = false;
  let fenceMarker = "";
  const out: string[] = [];

  const uniqueSlug = (base: string) => {
    if (!base) return "";
    const count = seen.get(base) ?? 0;
    seen.set(base, count + 1);
    return count === 0 ? base : `${base}-${count}`;
  };

  for (const line of markdown.split(/\r?\n/)) {
    const fence = line.match(/^\s*(```+|~~~+)/);
    if (fence) {
      if (!inFence) {
        inFence = true;
        fenceMarker = fence[1][0];
      } else if (fence[1][0] === fenceMarker) {
        inFence = false;
      }
      out.push(line);
      continue;
    }
    if (inFence) {
      out.push(line);
      continue;
    }

    const heading = line.match(/^(#{1,6})\s+(.*)$/);
    if (!heading) {
      out.push(line);
      continue;
    }

    const hashes = heading[1];
    const level = hashes.length;
    let text = heading[2].trim();
    let explicitId = "";
    const idMatch = text.match(/^(.*?)\s*\{#([^}]+)\}\s*$/);
    if (idMatch) {
      text = idMatch[1];
      explicitId = idMatch[2];
    }

    if (explicitId) seen.set(explicitId, (seen.get(explicitId) ?? 0) + 1);
    const slug = explicitId || uniqueSlug(headingSlug(stripInlineMarkdown(text)));

    if (level === 1) {
      const match = text.match(/^(\d+\.\d+)\s+/);
      if (match) {
        h1Prefix = match[1];
        skipNumbering = false;
        counters.fill(0, 2);
      } else {
        h1Prefix = "";
        skipNumbering = true;
      }
      out.push(`${hashes} ${text} {#${slug}}`);
      continue;
    }

    let numbered = text;
    if (!skipNumbering && h1Prefix) {
      counters[level]++;
      for (let deeper = level + 1; deeper <= 6; deeper++) counters[deeper] = 0;
      const parts = [h1Prefix];
      for (let l = 2; l <= level; l++) parts.push(String(counters[l]));
      numbered = `${parts.join(".")} ${text}`;
    }
    out.push(`${hashes} ${numbered} {#${slug}}`);
  }

  return out.join("\n");
}

/**
 * Keep the fence's typed language as `label=` metadata. Giallo resolves aliases
 * to a canonical grammar name (`sh` → `shellscript`), while the reference site
 * prints the fence text verbatim; Zola passes unknown key=value pairs through
 * as data-* attributes, and the theme reads `data-label` for the code-block tag.
 */
function annotateFenceLanguage(info: string) {
  const trimmed = info.trim();
  if (!trimmed || trimmed.includes("label=")) return info;
  const lang = trimmed.match(/^([^\s,{]+)/)?.[1];
  if (!lang) return info;
  return `${trimmed},label=${lang}`;
}

/** Parse a GitBook LANGS.md (`* [English](en/)`) into language entries. */
function parseLangsMarkdown(markdown: string): Array<{ label: string; dir: string }> {
  const out: Array<{ label: string; dir: string }> = [];
  const seen = new Set<string>();
  for (const line of markdown.split(/\r?\n/)) {
    const m = line.match(/^\s*[*+-]\s+\[(.+?)\]\((.+?)\)\s*$/);
    if (!m) continue;
    const label = stripInlineMarkdown(m[1]);
    const dir = m[2].trim().replace(/^\.\//, "").replace(/\/+$/, "");
    if (!dir || EXTERNAL_RE.test(dir) || !isSafeLangCode(dir)) continue;
    if (seen.has(dir)) continue;
    seen.add(dir);
    out.push({ label, dir });
  }
  return out;
}

/** `dir/page.md` + `en` -> `dir/page.en.md` (Zola's translation file naming). */
function withLangSuffix(contentRel: string, lang: string) {
  return contentRel.replace(/\.md$/i, `.${lang}.md`);
}

class Converter {
  source: string;
  output: string;
  contentDir: string;
  staticDir: string;
  assetMode: "all" | "referenced";
  useGit: boolean;
  baseUrl: string;
  themeName: string;
  themePath?: string;
  preset: Record<string, any>;
  /** Site-wide subsets (section-nav labels) added to every page. */
  fontPreloadExtra: number[] = [];
  /** Vendored @font-face table used to map first-screen text to subsets. */
  fontCssPath = "";
  copiedAssets = new Set<string>();
  warnings: string[] = [];
  pages = new Map<string, PageRecord>();
  orderedPages: PageRecord[] = [];
  groups: NavGroup[] = [];
  dirTitles = new Map<string, { title: string; weight: number }>();
  /** Multilingual books (LANGS.md): one directory per language. */
  langSpecs: LangSpec[] = [];
  defaultLangCode = "";
  /** Logical page path -> weight, so translations sort like the default language. */
  weightByLogical = new Map<string, number>();
  /** Logical page path -> language code -> title. */
  titlesByLogical = new Map<string, Record<string, string>>();
  /** Group index -> language code -> title. */
  groupTitles: Record<string, string>[] = [];
  /** Language code -> that language's parsed SUMMARY groups (multilingual). */
  langGroups = new Map<string, NavGroup[]>();

  constructor(options: {
    source: string;
    output: string;
    baseUrl: string;
    themeName: string;
    themePath?: string;
    assetMode: "all" | "referenced";
    useGit: boolean;
    preset: Record<string, any>;
    fontPreloadExtra?: number[];
  }) {
    this.source = path.resolve(options.source);
    this.output = path.resolve(options.output);
    this.contentDir = path.join(this.output, "content");
    this.staticDir = path.join(this.output, "static");
    this.baseUrl = options.baseUrl.replace(/\/$/, "");
    this.themeName = options.themeName;
    this.themePath = options.themePath ? path.resolve(options.themePath) : undefined;
    this.assetMode = options.assetMode;
    this.useGit = options.useGit;
    this.preset = options.preset;
    this.fontPreloadExtra = options.fontPreloadExtra ?? [];
    // The vendored @font-face table is shipped by this theme, not by the book.
    const themeRoot = this.themePath ?? path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
    this.fontCssPath = path.join(themeRoot, "static", "css", "fonts.css");
  }

  /** Language code of the book's default language (file names carry it). */
  defaultLanguage() {
    if (this.defaultLangCode) return this.defaultLangCode;
    return String(this.preset.default_language || "zh");
  }

  log(message: string) {
    console.log(message);
  }

  warn(message: string) {
    this.warnings.push(message);
    console.warn(`warning: ${message}`);
  }

  run() {
    const langsPath = path.join(this.source, "LANGS.md");
    if (fs.existsSync(langsPath)) {
      return this.runMultilingual(langsPath);
    }
    const summaryPath = path.join(this.source, "SUMMARY.md");
    if (!fs.existsSync(summaryPath)) {
      throw new Error(`SUMMARY.md not found in ${this.source}`);
    }
    const summary = fs.readFileSync(summaryPath, "utf8");
    this.groups = parseSummary(summary, (message) => this.warn(message));
    if (!this.groups.length) throw new Error("SUMMARY.md contains no navigation items");

    this.prepareOutput();
    this.collectPages();
    this.assignPrevNext();
    this.writePages();
    this.writeSections();
    this.writeToc();
    this.copyStaticAssets();
    this.writeConfig();
    this.writeBuildFiles();
    this.linkTheme();
    this.log(`\nDone: ${this.pages.size} pages, ${this.groups.length} sidebar groups`);
    if (this.warnings.length) {
      this.log(`Warnings: ${this.warnings.length} (see above)`);
    }
  }

  prepareOutput() {
    ensureDir(this.contentDir);
    ensureDir(this.staticDir);
    ensureDir(path.join(this.output, "themes"));
  }

  /**
   * Multilingual GitBook: LANGS.md lists one directory per language, each with
   * its own SUMMARY.md. The default language becomes the unprefixed content;
   * the others become Zola translation files (`page.<lang>.md`) at the same
   * logical paths, with the sidebar titles collected per language.
   */
  runMultilingual(langsPath: string) {
    const entries = parseLangsMarkdown(fs.readFileSync(langsPath, "utf8"));
    if (!entries.length) throw new Error("LANGS.md contains no languages");
    this.multi = true;
    this.langSpecs = entries.map((entry) => ({ code: entry.dir, label: entry.label, dir: entry.dir }));

    const wanted = String(this.preset.default_language || "");
    const def = this.langSpecs.find((lang) => lang.code === wanted) || this.langSpecs[0];
    this.defaultLangCode = def.code;

    const summaryPath = path.join(this.source, def.dir, "SUMMARY.md");
    if (!fs.existsSync(summaryPath)) {
      throw new Error(`SUMMARY.md not found in ${def.dir}`);
    }
    this.groups = parseSummary(fs.readFileSync(summaryPath, "utf8"), (message) => this.warn(message));
    if (!this.groups.length) throw new Error("SUMMARY.md contains no navigation items");

    this.prepareOutput();
    this.collectLangPages(def, true);
    for (const lang of this.langSpecs) {
      if (lang.code !== def.code) this.collectLangPages(lang, false);
    }
    this.assignPrevNext();
    this.writePages();
    this.writeSectionsMultilingual();
    this.writeToc();
    this.copyStaticAssets();
    this.writeConfig();
    this.writeBuildFiles();
    this.linkTheme();
    this.log(`\nDone: ${this.pages.size} pages in ${this.langSpecs.length} languages, ${this.groups.length} sidebar groups`);
    if (this.warnings.length) this.log(`Warnings: ${this.warnings.length} (see above)`);
  }

  collectLangPages(lang: LangSpec, isDefault: boolean) {
    const skipDirs = new Set(["node_modules", "themes", "public", ".gitbook", "target", "dist", "build"]);
    const root = path.join(this.source, lang.dir);
    const allMd = walkMarkdown(root, skipDirs);
    const allMdSet = new Set(allMd.map(posix));
    const groups = isDefault
      ? this.groups
      : parseSummary(fs.readFileSync(path.join(root, "SUMMARY.md"), "utf8"), (message) => this.warn(message));
    this.langGroups.set(lang.code, groups);

    const addRecord = (sourceRel: string, logicalRel: string, title: string, group: NavGroup, item: NavItem) => {
      const contentRel = contentPathForSource(logicalRel);
      const physicalRel = isDefault ? contentRel : withLangSuffix(contentRel, lang.code);
      const key = logicalRel.replace(/\.md$/i, "");
      const record: PageRecord = {
        sourceRel: path.posix.join(lang.dir, sourceRel),
        contentRel,
        physicalRel,
        key,
        title: title || firstHeading(fs.readFileSync(path.join(root, sourceRel), "utf8")),
        group,
        item,
        lang: lang.code
      };
      this.pages.set(record.sourceRel, record);
      this.orderedPages.push(record);
      if (!this.titlesByLogical.has(contentRel)) this.titlesByLogical.set(contentRel, {});
      this.titlesByLogical.get(contentRel)![lang.code] = record.title;
      return record;
    };

    let order = 0;
    for (let g = 0; g < groups.length; g++) {
      const group = groups[g];
      if (isDefault) {
        this.groupTitles[g] = this.groupTitles[g] || {};
        this.groupTitles[g][lang.code] = group.title;
      } else if (this.groupTitles[g]) {
        this.groupTitles[g][lang.code] = group.title;
      }
      this.walkItems(group.items, (item) => {
        if (!item.target) return;
        if (EXTERNAL_RE.test(item.target)) {
          if (SAFE_EXTERNAL_RE.test(item.target)) {
            item.href = item.target;
          } else {
            this.warn(`unsafe SUMMARY link skipped: ${item.target}`);
          }
          return;
        }
        const clean = decodeTarget(item.target.split("#")[0].split("?")[0]);
        if (!MD_RE.test(clean)) return;
        const logicalRel = posix(path.posix.normalize(clean.replace(/^\/+/, "")));
        if (!allMdSet.has(logicalRel)) {
          this.warn(`SUMMARY references missing file: ${lang.dir}/${logicalRel}`);
          return;
        }
        item.key = logicalRel.replace(/\.md$/i, "");
        item.path = `@/${contentPathForSource(logicalRel)}`;
        item.editPath = path.posix.join(lang.dir, logicalRel);
        if (isDefault) {
          order++;
          this.weightByLogical.set(contentPathForSource(logicalRel), order);
        }
        const record = addRecord(logicalRel, logicalRel, item.title, group, item);
        item.key = record.key;
        const dir = path.posix.dirname(record.contentRel);
        if (dir !== "." && !this.dirTitles.has(dir)) {
          this.dirTitles.set(dir, { title: group.title, weight: g });
        }
      });
    }

    // Pages not listed in SUMMARY.md are still rendered.
    for (const sourceRel of allMd) {
      if (sourceRel === "SUMMARY.md") continue;
      if (this.pages.has(path.posix.join(lang.dir, sourceRel))) continue;
      const logicalRel = contentPathForSource(sourceRel);
      const key = sourceRel.replace(/\.md$/i, "");
      const title = firstHeading(fs.readFileSync(path.join(root, sourceRel), "utf8"));
      const record = addRecord(sourceRel, sourceRel, title, groups[0] || { title: "", items: [] }, {
        title,
        children: [],
        key,
        path: `@/${logicalRel}`,
        editPath: path.posix.join(lang.dir, sourceRel)
      });
      record.key = key;
    }
  }

  /** Sections of the default language, mirrored as `_index.<lang>.md` for every other one. */
  writeSectionsMultilingual() {
    const dirs = new Set<string>();
    for (const record of this.pages.values()) {
      const dir = path.posix.dirname(record.contentRel);
      if (dir !== ".") dirs.add(dir);
    }
    for (const dir of Array.from(dirs)) {
      let current = dir;
      while (current.includes("/")) {
        current = path.posix.dirname(current);
        if (current !== ".") dirs.add(current);
      }
    }

    const sectionRecords = new Map<string, PageRecord>();
    for (const record of this.pages.values()) {
      if (record.contentRel.endsWith("_index.md")) sectionRecords.set(record.contentRel, record);
    }

    for (const dir of dirs) {
      const logical = `${dir}/_index.md`;
      const meta = this.dirTitles.get(dir) || { title: dir.split("/").pop()!, weight: 999 };
      const defaultRecord = sectionRecords.get(logical);
      const defaultTitle = defaultRecord?.title || meta.title;
      const weight = meta.weight >= 0 ? meta.weight : 999;
      if (!defaultRecord) {
        const abs = path.join(this.contentDir, logical);
        if (!fs.existsSync(abs)) {
          ensureDir(path.dirname(abs));
          fs.writeFileSync(
            abs,
            `+++\ntitle = ${escapeToml(defaultTitle)}\ntemplate = "section.html"\nrender = false\nsort_by = "weight"\nweight = ${weight}\n[extra]\nno_page = true\nnav_key = ${escapeToml(dir + "/_index")}\n+++\n`
          );
        }
      }
      for (const lang of this.langSpecs) {
        if (lang.code === this.defaultLangCode) continue;
        const physical = withLangSuffix(logical, lang.code);
        const abs = path.join(this.contentDir, physical);
        if (fs.existsSync(abs)) continue;
        ensureDir(path.dirname(abs));
        const title = this.titlesByLogical.get(logical)?.[lang.code] || defaultTitle;
        fs.writeFileSync(
          abs,
          `+++\ntitle = ${escapeToml(title)}\ntemplate = "section.html"\nsort_by = "weight"\nweight = ${weight}\n[extra]\nnav_key = ${escapeToml(dir + "/_index")}\n+++\n`
        );
      }
    }

    const root = path.join(this.contentDir, "_index.md");
    if (!fs.existsSync(root)) {
      const meta = this.dirTitles.get(".") || { title: this.preset.site_title || "Home" };
      fs.writeFileSync(
        root,
        `+++\ntitle = ${escapeToml(meta.title)}\ntemplate = "index.html"\nsort_by = "weight"\n[extra]\nnav_key = "_index"\n+++\n`
      );
    }
    for (const lang of this.langSpecs) {
      if (lang.code === this.defaultLangCode) continue;
      const abs = path.join(this.contentDir, withLangSuffix("_index.md", lang.code));
      if (fs.existsSync(abs)) continue;
      const meta = this.dirTitles.get(".") || { title: this.preset.site_title || "Home" };
      const title = this.titlesByLogical.get("_index.md")?.[lang.code] || meta.title;
      fs.writeFileSync(
        abs,
        `+++\ntitle = ${escapeToml(title)}\ntemplate = "index.html"\nsort_by = "weight"\n[extra]\nnav_key = "_index"\n+++\n`
      );
    }
  }

  collectPages() {
    const skipDirs = new Set(["node_modules", "themes", "public", ".gitbook", "target", "dist", "build"]);
    const allMd = walkMarkdown(this.source, skipDirs);
    const allMdSet = new Set(allMd.map(posix));

    let order = 0;
    for (let g = 0; g < this.groups.length; g++) {
      const group = this.groups[g];
      this.walkItems(group.items, (item) => {
        if (!item.target) return;
        if (EXTERNAL_RE.test(item.target)) {
          if (SAFE_EXTERNAL_RE.test(item.target)) {
            item.href = item.target;
          } else {
            this.warn(`unsafe SUMMARY link skipped: ${item.target}`);
          }
          return;
        }
        const clean = decodeTarget(item.target.split("#")[0].split("?")[0]);
        if (!MD_RE.test(clean)) return;
        const sourceRel = posix(path.posix.normalize(clean.replace(/^\/+/, "")));
        if (!allMdSet.has(sourceRel)) {
          this.warn(`SUMMARY references missing file: ${sourceRel}`);
          return;
        }
        const contentRel = contentPathForSource(sourceRel);
        const key = sourceRel.replace(/\.md$/i, "");
        item.key = key;
        item.path = `@/${contentRel}`;
        item.editPath = sourceRel;
        const record: PageRecord = {
          sourceRel,
          contentRel,
          key,
          title: item.title || firstHeading(fs.readFileSync(path.join(this.source, sourceRel), "utf8")),
          group,
          item
        };
        this.pages.set(sourceRel, record);
        this.orderedPages.push(record);
        order++;
        const dir = path.posix.dirname(contentRel);
        if (dir !== "." && !this.dirTitles.has(dir)) {
          this.dirTitles.set(dir, { title: group.title, weight: g });
        }
      });
    }

    // Copy every non-SUMMARY Markdown file too: all .md pages are rendered,
    // even when they are not listed in SUMMARY.md.
    for (const sourceRel of allMd) {
      if (sourceRel === "SUMMARY.md") continue;
      if (this.pages.has(sourceRel)) continue;
      const contentRel = contentPathForSource(sourceRel);
      const raw = fs.readFileSync(path.join(this.source, sourceRel), "utf8");
      const key = sourceRel.replace(/\.md$/i, "");
      const record: PageRecord = {
        sourceRel,
        contentRel,
        key,
        title: firstHeading(raw),
        group: this.groups[0],
        item: { title: firstHeading(raw), children: [], key, path: `@/${contentRel}`, editPath: sourceRel }
      };
      this.pages.set(sourceRel, record);
    }

    // Ensure the root section exists even without a README.
    if (!fs.existsSync(path.join(this.contentDir, "_index.md"))) {
      const rootReadme = this.pages.get("README.md");
      if (!rootReadme) {
        this.dirTitles.set(".", { title: this.preset.site_title || "Home", weight: 0 });
      }
    }
  }

  walkItems(items: NavItem[], visit: (item: NavItem) => void) {
    for (const item of items) {
      visit(item);
      this.walkItems(item.children, visit);
    }
  }

  assignPrevNext() {
    // one pager per language: translations keep the order of their own SUMMARY.md
    const buckets = new Map<string, PageRecord[]>();
    for (const record of this.orderedPages) {
      const key = record.lang || "";
      if (!buckets.has(key)) buckets.set(key, []);
      buckets.get(key)!.push(record);
    }
    for (const pages of buckets.values()) {
      for (let i = 0; i < pages.length; i++) {
        const current = pages[i];
        const prev = pages[i - 1];
        const next = pages[i + 1];
        if (prev) {
          current.item.children = current.item.children || [];
          (current.item as any).prev = { title: prev.title, path: prev.item.path };
        }
        if (next) {
          (current.item as any).next = { title: next.title, path: next.item.path };
        }
      }
    }
  }

  writePages() {
    // The sidebar renders the whole book, but only its first entries are in
    // the initial viewport. Those titles seed the per-page font preloads.
    const sidebarTitles = this.orderedPages.slice(0, 20).map((record) => record.title);
    for (const record of this.pages.values()) {
      const physical = record.physicalRel || record.contentRel;
      const absOut = resolveInside(this.contentDir, physical);
      if (!absOut) {
        throw new Error(`refusing to write outside content/: ${physical}`);
      }
      ensureDir(path.dirname(absOut));
      const raw = fs.readFileSync(path.join(this.source, record.sourceRel), "utf8");
      const depth = urlDepth(physical);
      const rewritten = this.rewriteMarkdown(raw, record.sourceRel, depth);
      const numbered = rewriteHeadings(rewritten);
      const headings = [...numbered.matchAll(/^#{1,6}\s+(.+)$/gm)].map((match) => match[1]);
      const text = this.pageFontText(record, numbered, headings, sidebarTitles);
      const preload = this.pageFontPreload(text);
      const front = this.frontMatter(record, preload, text);
      fs.writeFileSync(absOut, `${front}\n${numbered.trimStart()}`);
    }
  }

  /** Text that can be visible in the page's first viewport. */
  pageFontText(record: PageRecord, body: string, headings: string[], sidebar: string[]) {
    return firstScreenText({ title: record.title, body, headings, sidebar });
  }

  /** Subsets needed by the first screen, minus the theme defaults. */
  pageFontPreload(text: string) {
    if (!this.fontCssPath) return [];
    const subsets = pagePreloadSubsets(this.fontCssPath, text);
    const extra = this.fontPreloadExtra.filter((index) => Number.isInteger(index) && index >= 0);
    return [...new Set([...subsets, ...extra])].sort((a, b) => a - b);
  }

  frontMatter(record: PageRecord, fontPreload: number[] = [], criticalText = "") {
    const isSection = /(^|\/)_index(\.[\w-]+)?\.md$/.test(record.physicalRel || record.contentRel);
    const isRoot = /^_index(\.[\w-]+)?\.md$/.test(record.physicalRel || record.contentRel);
    const lines: string[] = ["+++"];
    lines.push(`title = ${escapeToml(record.title)}`);
    if (isSection) {
      lines.push(`sort_by = "weight"`);
      if (isRoot) {
        lines.push(`template = "index.html"`);
      } else {
        lines.push(`template = "section.html"`);
        const dir = path.posix.dirname(record.contentRel);
        const meta = this.dirTitles.get(dir);
        if (meta) lines.push(`weight = ${meta.weight}`);
      }
    } else {
      lines.push(`template = "page.html"`);
      const stableWeight = record.lang ? this.weightByLogical.get(record.contentRel) : undefined;
      lines.push(`weight = ${stableWeight ?? this.orderedPages.indexOf(record) + 1}`);
      const date = this.gitDate(record.sourceRel);
      if (date) {
        lines.push(`date = ${date}`);
      }
    }
    lines.push("[extra]");
    // README.md is served at /README (clean URL) and the site root is a
    // separate route. Its sidebar link is therefore never active on "/", so
    // do not mark the root page as the README entry.
    if (!isRoot) lines.push(`nav_key = ${escapeToml(record.key)}`);
    lines.push(`edit_path = ${escapeToml(record.sourceRel)}`);
    const updated = this.gitDate(record.sourceRel);
    if (updated) lines.push(`updated = ${escapeToml(updated)}`);
    const item = record.item as any;
    if (item.prev) {
      lines.push(`prev = { title = ${escapeToml(item.prev.title)}, path = ${escapeToml(item.prev.path)} }`);
    }
    if (item.next) {
      lines.push(`next = { title = ${escapeToml(item.next.title)}, path = ${escapeToml(item.next.path)} }`);
    }
    if (fontPreload.length) lines.push(`font_preload = [${fontPreload.join(", ")}]`);
    // Post-processed into `critical_font` (a base64 woff2 of these glyphs) by
    // bin/lib/critical-fonts.ts. Keeping the plain text here lets a build
    // without fontTools fall back to the subset preloads above.
    if (criticalText) lines.push(`critical_text = ${escapeToml(criticalText)}`);
    lines.push("+++");
    return lines.join("\n");
  }

  gitDate(sourceRel: string) {
    if (!this.useGit) return "";
    const result = Bun.spawnSync(
      ["git", "-C", this.source, "log", "-1", "--format=%cI", "--", sourceRel],
      { stdout: "pipe", stderr: "ignore" }
    );
    if (result.exitCode !== 0) return "";
    const value = result.stdout.toString().trim();
    return value || "";
  }

  rewriteMarkdown(markdown: string, sourceRel: string, depth: number) {
    const dir = path.posix.dirname(posix(sourceRel));
    const rewriteTarget = (rawTarget: string, isImage: boolean): string | null => {
      const target = rawTarget.trim();
      if (!target) return rawTarget;
      if (target.startsWith("#") || target.startsWith("@/")) return rawTarget;

      const hashIndex = target.indexOf("#");
      const fragment = hashIndex >= 0 ? target.slice(hashIndex) : "";
      const withoutHash = hashIndex >= 0 ? target.slice(0, hashIndex) : target;
      if (!withoutHash) return rawTarget;
      const clean = decodeTarget(withoutHash);

      // Check dangerous schemes before treating the target as an external URL:
      // "javascript:" also matches EXTERNAL_RE, so the old order let it pass.
      // Browsers strip ASCII tab/newline characters from URLs, so test the
      // scheme after removing them ("java\tscript:" still executes).
      const probe = clean.replace(/[\u0000-\u0020]+/g, "");
      if (UNSAFE_SCHEME_RE.test(probe) || (probe.toLowerCase().startsWith("data:") && !(isImage && DATA_IMAGE_RE.test(probe)))) {
        this.warn(`unsafe link skipped: ${clean} (in ${sourceRel})`);
        return isImage ? null : "#";
      }
      if (isImage && DATA_IMAGE_RE.test(probe)) return rawTarget;
      if (EXTERNAL_RE.test(clean)) return rawTarget;

      const resolveRelative = (value: string) =>
        value.startsWith("/")
          ? posix(path.posix.normalize(value.replace(/^\/+/, "")))
          : posix(path.posix.normalize(path.posix.join(dir === "." ? "" : dir, value)));

      let resolved = resolveRelative(clean);
      let resolvedAbs = resolveInside(this.source, resolved);

      // 书稿里把 `../.gitbook/assets/x.png` 写成比书根多一层是常见笔误；
      // 图片回退到书根 `.gitbook/assets/x.png`，避免整张图丢失。
      if (isImage && (!resolvedAbs || !fs.existsSync(resolvedAbs) || !fs.statSync(resolvedAbs).isFile())) {
        const inBook = clean.replace(/^(?:\.\.\/)+/, "");
        if (inBook !== clean) {
          const candidate = resolveRelative(inBook);
          const candidateAbs = resolveInside(this.source, candidate);
          if (candidateAbs && fs.existsSync(candidateAbs) && fs.statSync(candidateAbs).isFile()) {
            resolved = candidate;
            resolvedAbs = candidateAbs;
          }
        }
      }

      if (resolvedAbs && fs.existsSync(resolvedAbs) && fs.statSync(resolvedAbs).isFile()) {
        if (MD_RE.test(resolved)) {
          return `@/${contentPathForSource(resolved)}${fragment}`;
        }
        if (resolved.startsWith(".gitbook/assets/")) {
          const rel = resolved.slice(".gitbook/assets/".length);
          if (this.ensureAsset(resolved)) {
            return `${relativePrefix(depth)}assets/${encodePath(rel)}${fragment}`;
          }
          return isImage ? null : rawTarget;
        }
        if (this.ensureStaticFile(resolved)) {
          return `${relativePrefix(depth)}${encodePath(resolved)}${fragment}`;
        }
        return isImage ? null : rawTarget;
      }

      if (clean.startsWith("/")) {
        const publicRel = clean.replace(/^\/+/, "");
        const publicAbs = resolveInside(path.join(this.source, "public"), publicRel);
        if (publicAbs && fs.existsSync(publicAbs)) {
          if (this.ensurePublic(publicRel)) {
            return `${relativePrefix(depth)}${encodePath(publicRel)}${fragment}`;
          }
          return isImage ? null : rawTarget;
        }
      }

      // 书内目标不存在时，挂着的 `.md` 链接在站点里一定是 404
      // （例如 5.x 发行说明里早已删除的分架构页面）。退化成纯文本，
      // 比留下死链干净；指向书稿之外的目标仍保留原样。
      if (!isImage && resolvedAbs && MD_RE.test(clean)) {
        this.warn(`unresolved markdown link: ${clean} (in ${sourceRel})`);
        return null;
      }

      // 相对链接可能指向书稿之外（跨书或站点根）。这类目标在浏览器里按
      // 页面深度解析，转换器无从判断，保留原样即可；无法解析的图片退化
      // 为替代文字，避免生成 404 与无意义的告警。
      return isImage ? null : rawTarget;
    };

    const rewriteLine = (line: string) => {
      // 四空格缩进按 CommonMark 可能是缩进代码块，也可能是嵌套列表项。
      // 列表标记在四空格缩进时仍是正文；整行跳过会让其中的链接保持
      // `.md` 原样（4.3BSD 词汇表里就有这种嵌套项），所以要放行。
      if (/^ {4,}(?!\s*(?:[*+-]|\d+[.)])\s)\S/.test(line)) return line;

      const inlineCode: string[] = [];
      let protectedLine = line.replace(/`[^`]*`/g, (match) => {
        inlineCode.push(match);
        return `\u0000CODE${inlineCode.length - 1}\u0000`;
      });

      protectedLine = protectedLine.replace(/(!?)\[([^\]]*)\]\(([^)\s]*)(\s+"[^"]*")?\)/g, (all, bang, alt, target, title) => {
        const isImage = bang === "!";
        const rewritten = rewriteTarget(target, isImage);
        // 找不到的图片退化为替代文字，比留下 404 的 <img> 更干净。
        if (rewritten === null) return alt;
        return `${bang}[${alt}](${rewritten}${title || ""})`;
      });

      // 徽章之类“链接文字里再嵌一个链接/图片”的写法，上面的正则按
      // 最内层匹配，外层目标会漏掉。这里只补处理文字里含方括号对的外层。
      protectedLine = protectedLine.replace(/(!?)\[((?:[^\[\]]*\[[^\[\]]*\][^\[\]]*)+)\]\(([^)\s]*)(\s+"[^"]*")?\)/g, (all, bang, alt, target, title) => {
        const isImage = bang === "!";
        const rewritten = rewriteTarget(target, isImage);
        if (rewritten === null) return alt;
        return `${bang}[${alt}](${rewritten}${title || ""})`;
      });

      protectedLine = protectedLine.replace(/^(\s*\[[^\]]+\]:\s*)(\S+)(.*)$/gm, (all, prefix, target, rest) => {
        const rewritten = rewriteTarget(target, false);
        return `${prefix}${rewritten === null ? target : rewritten}${rest}`;
      });

      // 只处理真正的 HTML 标签内部，避免把正文里的 `src = 值` 或 URL 里的
      // `&src=typd` 误当成属性重写（曾产生“unresolved image: typd)”）。
      protectedLine = protectedLine.replace(/<[^<>]+>/g, (tag) =>
        tag.replace(
          /\b(src|href)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/gi,
          (all, attr, dq, sq, uq) => {
            const target = String(dq ?? sq ?? uq ?? "").trim();
            if (!target || target.startsWith("http") || target.startsWith("//") || target.startsWith("#") || target.startsWith("mailto:") || target.startsWith("@/")) {
              return all;
            }
            const rewritten = rewriteTarget(target, attr.toLowerCase() === "src");
            if (rewritten === null) return all;
            const quote = dq !== undefined ? '"' : sq !== undefined ? "'" : '"';
            return `${attr}=${quote}${rewritten}${quote}`;
          }
        )
      );

      return protectedLine.replace(/\u0000CODE(\d+)\u0000/g, (_, index) => inlineCode[Number(index)]);
    };

    const lines = markdown.split(/\r?\n/);
    const out: string[] = [];
    let inFence = false;
    let fenceChar = "";
    let inMath = false;
    for (const line of lines) {
      if (!inFence) {
        const single = line.match(/^\s*\$\$(.+?)\$\$\s*$/);
        if (single) {
          out.push(`<div class="math math-display">$$ ${single[1]} $$</div>`);
          continue;
        }
        if (/^\s*\$\$\s*$/.test(line)) {
          if (!inMath) {
            inMath = true;
            out.push('<div class="math math-display">$$');
          } else {
            inMath = false;
            out.push('$$</div>');
          }
          continue;
        }
      }
      if (inMath) {
        out.push(line);
        continue;
      }
      const fence = line.match(/^\s*(\`\`\`+|~~~+)(.*)$/);
      if (fence) {
        if (!inFence) {
          inFence = true;
          fenceChar = fence[1][0];
          out.push(fence[1] + annotateFenceLanguage(fence[2]));
        } else if (fence[1][0] === fenceChar) {
          inFence = false;
          out.push(line);
        } else {
          out.push(line);
        }
        continue;
      }
      out.push(inFence ? line : rewriteLine(line));
    }
    return out.join("\n");
  }

  ensureAsset(sourceRel: string) {
    const rel = sourceRel.slice(".gitbook/assets/".length);
    const src = resolveInside(this.source, sourceRel);
    const dest = resolveInside(this.staticDir, path.join("assets", rel));
    if (!src || !dest) {
      this.warn(`asset path escapes the output directory: ${sourceRel}`);
      return false;
    }
    if (!realInside(this.source, src)) {
      this.warn(`asset resolves outside the source directory: ${sourceRel}`);
      return false;
    }
    if (this.copiedAssets.has(dest)) return true;
    ensureDir(path.dirname(dest));
    fs.copyFileSync(src, dest);
    this.copiedAssets.add(dest);
    return true;
  }

  ensureStaticFile(sourceRel: string) {
    const src = resolveInside(this.source, sourceRel);
    const dest = resolveInside(this.staticDir, sourceRel);
    if (!src || !dest) {
      this.warn(`static path escapes the output directory: ${sourceRel}`);
      return false;
    }
    if (!realInside(this.source, src)) {
      this.warn(`static asset resolves outside the source directory: ${sourceRel}`);
      return false;
    }
    if (this.copiedAssets.has(dest)) return true;
    ensureDir(path.dirname(dest));
    fs.copyFileSync(src, dest);
    this.copiedAssets.add(dest);
    return true;
  }

  ensurePublic(publicRel: string) {
    const publicRoot = path.join(this.source, "public");
    const src = resolveInside(publicRoot, publicRel);
    const dest = resolveInside(this.staticDir, publicRel);
    if (!src || !dest) {
      this.warn(`public path escapes the output directory: ${publicRel}`);
      return false;
    }
    // Check against the book root, not publicRoot: public/ itself may be a
    // symlink, in which case comparing to its target would accept host files.
    if (!realInside(this.source, src)) {
      this.warn(`public asset resolves outside the source directory: ${publicRel}`);
      return false;
    }
    if (this.copiedAssets.has(dest)) return true;
    ensureDir(path.dirname(dest));
    fs.copyFileSync(src, dest);
    this.copiedAssets.add(dest);
    return true;
  }

  writeSections() {
    const dirs = new Set<string>();
    for (const record of this.pages.values()) {
      const dir = path.posix.dirname(record.contentRel);
      if (dir !== ".") dirs.add(dir);
    }
    // Add parent directories for nested sections.
    for (const dir of Array.from(dirs)) {
      let current = dir;
      while (current.includes("/")) {
        current = path.posix.dirname(current);
        if (current !== ".") dirs.add(current);
      }
    }

    for (const dir of dirs) {
      const abs = path.join(this.contentDir, dir, "_index.md");
      if (fs.existsSync(abs)) continue;
      ensureDir(path.dirname(abs));
      const meta = this.dirTitles.get(dir) || { title: dir.split("/").pop()!, weight: 999 };
      const weight = meta.weight >= 0 ? meta.weight : 999;
      // Only files listed by the source router are rendered; an intermediate
      // directory without README/index is not a page. Keep the section for
      // Zola's hierarchy but do not emit a route for it.
      fs.writeFileSync(
        abs,
        `+++\ntitle = ${escapeToml(meta.title)}\ntemplate = "section.html"\nrender = false\nsort_by = "weight"\nweight = ${weight}\n[extra]\nno_page = true\nnav_key = ${escapeToml(dir + "/_index")}\n+++\n`
      );
    }

    // Root section.
    const root = path.join(this.contentDir, "_index.md");
    if (!fs.existsSync(root)) {
      const meta = this.dirTitles.get(".") || { title: this.preset.site_title || "Home" };
      fs.writeFileSync(root, `+++\ntitle = ${escapeToml(meta.title)}\ntemplate = "index.html"\nsort_by = "weight"\n[extra]\nnav_key = ${escapeToml("_index")}\n+++\n`);
    }
  }

  tocGroups() {
    const build = (items: NavItem[]): any[] =>
      items.map((item) => {
        const children = build(item.children);
        const keys = [
          ...(item.key ? [item.key] : []),
          ...children.flatMap((child: any) => child.keys || [])
        ];
        const node: any = { title: item.title, children, keys };
        if (item.path) node.path = item.path;
        else if (item.href) node.href = item.href;
        if (item.key) node.key = item.key;
        if (this.multi && item.path) {
          const titles = this.titlesByLogical.get(item.path.replace(/^@\//, ""));
          if (titles && Object.keys(titles).length > 1) node.titles = titles;
        }
        return node;
      });

    const roots = this.groups.map((group, index) => {
      const items = build(group.items);
      return {
        title: group.title,
        titles: this.multi ? this.groupTitles[index] : undefined,
        items,
        keys: items.flatMap((item: any) => item.keys || [])
      };
    });

    return this.nestTocRoots(roots);
  }

  /**
   * The reference site's auto-nav nests every "##" chapter inside the leading
   * H1 group: one level-0 group, level-1 chapter groups, level-2 pages. Kept as
   * one transform so the global toc.json and the per-language files agree.
   */
  nestTocRoots(roots: any[]) {
    if (roots.length > 1 && roots[0].title) {
      const head = roots[0];
      const chapters = roots.slice(1).map((group) => ({
        title: group.title,
        children: group.items,
        keys: group.keys
      }));
      const items = [...head.items, ...chapters];
      return [{
        title: head.title,
        items,
        keys: items.flatMap((item: any) => item.keys || [])
      }];
    }
    return roots;
  }

  writeToc() {
    const toc = { groups: this.tocGroups() };
    fs.writeFileSync(path.join(this.output, "toc.json"), JSON.stringify(toc, null, 2) + "\n");
    if (!this.multi) return;
    // One sidebar per language: entries missing from a language's SUMMARY.md
    // must not appear in that language, or they would link to untranslated
    // pages. The theme reads `toc.<lang>.json` and falls back to `toc.json`.
    for (const lang of this.langSpecs) {
      const groups = this.langGroups.get(lang.code);
      if (!groups) continue;
      const localized = { groups: this.tocGroupsFor(groups) };
      fs.writeFileSync(path.join(this.output, `toc.${lang.code}.json`), JSON.stringify(localized, null, 2) + "\n");
    }
  }

  /** Same node shape as tocGroups(), built from one language's own SUMMARY. */
  tocGroupsFor(groups: NavGroup[]) {
    const build = (items: NavItem[]): any[] =>
      items.map((item) => {
        const children = build(item.children);
        const keys = [
          ...(item.key ? [item.key] : []),
          ...children.flatMap((child: any) => child.keys || [])
        ];
        const node: any = { title: item.title, children, keys };
        if (item.path) node.path = item.path;
        else if (item.href) node.href = item.href;
        if (item.key) node.key = item.key;
        return node;
      });
    const roots = groups.map((group) => {
      const items = build(group.items);
      return {
        title: group.title,
        items,
        keys: items.flatMap((item: any) => item.keys || [])
      };
    });
    return this.nestTocRoots(roots);
  }

  copyStaticAssets() {
    const assetsDir = path.join(this.source, ".gitbook", "assets");
    if (this.assetMode === "all" && fs.existsSync(assetsDir)) {
      // The directory itself can be a symlink/junction; copyTreeSafe only
      // inspects its entries, so check the root before following it.
      if (realDirectoryInside(this.source, assetsDir)) {
        this.log("Copying .gitbook/assets ...");
        this.copyTreeSafe(assetsDir, path.join(this.staticDir, "assets"));
      } else {
        this.warn("skipping .gitbook/assets: it is not a directory inside the source");
      }
    }
    const publicDir = path.join(this.source, "public");
    if (fs.existsSync(publicDir)) {
      if (realDirectoryInside(this.source, publicDir)) {
        this.log("Copying public/ ...");
        this.copyTreeSafe(publicDir, this.staticDir);
      } else {
        this.warn("skipping public/: it is not a directory inside the source");
      }
    }
    // Site-level brand assets may live at the book root instead of public/
    // (VitePress projects keep them in public/, plain GitBook repos at the top
    // level). Presets reference them as /logo.svg and /favicon.ico.
    for (const name of ["logo.svg", "favicon.ico"]) {
      const src = path.join(this.source, name);
      const dest = resolveInside(this.staticDir, name);
      let stat: ReturnType<typeof fs.lstatSync>;
      try {
        stat = fs.lstatSync(src);
      } catch {
        continue;
      }
      if (!dest || stat.isSymbolicLink() || !stat.isFile()) continue;
      ensureDir(path.dirname(dest));
      fs.copyFileSync(src, dest);
    }
  }

  /**
   * Recursive copy that refuses symlinks and keeps every destination inside
   * `destDir`. Node's `fs.cpSync` would happily copy a symlink pointing at a
   * host file, which a malicious book checkout could publish through static/.
   */
  copyTreeSafe(sourceDir: string, destDir: string) {
    for (const entry of fs.readdirSync(sourceDir, { withFileTypes: true })) {
      const src = path.join(sourceDir, entry.name);
      const dest = resolveInside(destDir, entry.name);
      if (!dest) {
        this.warn(`copy path escapes the output directory: ${src}`);
        continue;
      }
      let stat: ReturnType<typeof fs.lstatSync>;
      try {
        stat = fs.lstatSync(src);
      } catch {
        continue;
      }
      if (stat.isSymbolicLink()) {
        this.warn(`symlink skipped: ${src}`);
        continue;
      }
      if (stat.isDirectory()) {
        ensureDir(dest);
        this.copyTreeSafe(src, dest);
      } else if (stat.isFile()) {
        ensureDir(path.dirname(dest));
        fs.copyFileSync(src, dest);
      }
    }
  }

  writeConfig() {
    const preset = this.preset;
    const title = preset.title || this.preset.site_title || "GitBook";
    const description = preset.description || title;
    const nav = preset.nav || [];
    const social = preset.social_links || [];

    // Preserve the full nav/social shape: groups (`items`), per-language
    // labels (`texts`), `activeMatch`, `target`, `rel` and `noIcon`.
    const navToml = nav.length
      ? `[\n${nav.map((item: any) => `  ${tomlInline(item)}`).join(",\n")}\n]`
      : "[]";
    const socialToml = social.length
      ? `[\n${social.map((item: any) => `  ${tomlInline(item)}`).join(",\n")}\n]`
      : "[]";

    // Every theme option is written out, so a generated config is a complete
    // reference instead of relying on hidden theme.toml defaults.
    const uiStrings: Record<string, string> = {
      nav_menu_label: "Main Navigation",
      menu_label: "Menu",
      extra_menu_label: "More options",
      skip_to_content_label: "Skip to content",
      outline_label: "此页目录",
      outline_close_label: "关闭",
      sidebar_menu_label: "目录",
      return_to_top_label: "回到顶部",
      dark_mode_switch_label: "主题",
      light_mode_switch_title: "切换到浅色模式",
      dark_mode_switch_title: "切换到深色模式",
      lang_menu_label: "多语言",
      search_label: "搜索",
      search_placeholder: "搜索文档",
      search_empty_text: "空空如也",
      search_loading_text: "正在搜索…",
      search_heading: "共: {{searchResult}} 条结果",
      search_close: "Close search",
      search_detail: "Display detailed list",
      search_reset: "Reset search",
      search_by: "Search by",
      search_select: "to select",
      search_navigate: "to navigate",
      edit_link_text: "在 GitHub 上编辑此页面",
      last_updated_text: "最后更新于",
      prev_text: "上一页",
      next_text: "下一页",
      copy_code_label: "复制",
      copied_label: "已复制",
      toggle_section_label: "展开或收起本节",
      sidebar_nav_label: "侧栏导航",
      pager_label: "翻页",
      auto_mode_switch_title: "跟随系统",
      light_mode_option: "浅色",
      auto_mode_option: "跟随系统",
      dark_mode_option: "深色",
      breadcrumb_label: "面包屑",
      section_nav_label: "图书分类",
      section_scroll_prev: "向后滚动",
      section_scroll_next: "向前滚动"
    };
    const pickBool = (key: string, fallback: boolean) =>
      preset[key] === undefined ? fallback : Boolean(preset[key]);
    const notFound = preset.not_found || {
      code: "404 - 页面未找到",
      title: "页面未找到",
      quote: "哎呀，抱歉！您访问的页面好像去“捉迷藏”了，没找着呀！",
      link_text: "返回首页",
      link: "",
      link_label: "go to home"
    };

    const extraLines: string[] = [];
    extraLines.push(`site_title = ${escapeToml(preset.site_title || title)}`);
    extraLines.push(`show_site_title = ${preset.show_site_title === false ? "false" : "true"}`);
    extraLines.push(`logo = ${escapeToml(preset.logo || "")}`);
    extraLines.push(`logo_dark = ${escapeToml(preset.logo_dark || "")}`);
    extraLines.push(`logo_alt = ${escapeToml(preset.logo_alt || "")}`);
    extraLines.push(`logo_link = ${escapeToml(preset.logo_link || "/")}`);
    extraLines.push(`logo_width = ${Number(preset.logo_width ?? 24)}`);
    extraLines.push(`logo_height = ${Number(preset.logo_height ?? 24)}`);
    extraLines.push(`favicon = ${escapeToml(preset.favicon || "favicon.ico")}`);
    extraLines.push(`og_image = ${escapeToml(preset.og_image || "")}`);
    extraLines.push(`og_locale = ${escapeToml(preset.og_locale || "")}`);
    extraLines.push(`custom_css = ${escapeToml(preset.custom_css || "")}`);
    extraLines.push(`feed_url = ${escapeToml(preset.feed_url || this.baseUrl + "/feed.rss")}`);
    let languageSection = "";
    if (this.multi) {
      const defaultLabel =
        this.langSpecs.find((lang) => lang.code === this.defaultLangCode)?.label || this.defaultLangCode;
      const blocks = [`[translations]\nlanguage_name = ${escapeToml(defaultLabel)}`];
      for (const lang of this.langSpecs) {
        if (lang.code === this.defaultLangCode) continue;
        const bookTitle = firstHeading(
          fs.readFileSync(path.join(this.source, lang.dir, "SUMMARY.md"), "utf8")
        );
        blocks.push(
          `[languages.${lang.code}]\ntitle = ${escapeToml(bookTitle || title)}\ngenerate_feeds = true\nfeed_filenames = ["feed.xml"]\n\n[languages.${lang.code}.translations]\nlanguage_name = ${escapeToml(lang.label)}`
        );
      }
      languageSection = blocks.join("\n\n") + "\n";
      const names = this.langSpecs
        .map((lang) => `${escapeToml(lang.code)} = ${escapeToml(lang.label)}`)
        .join(", ");
      extraLines.push(`language_names = { ${names} }`);
    } else if (preset.language_names) {
      const names = Object.entries(preset.language_names as Record<string, string>)
        .map(([code, label]) => `${escapeToml(code)} = ${escapeToml(String(label))}`)
        .join(", ");
      extraLines.push(`language_names = { ${names} }`);
    }
    extraLines.push(`nav = ${navToml}`);
    extraLines.push(`social_links = ${socialToml}`);
    extraLines.push(`outline_level = ${escapeToml(preset.outline_level || "deep")}`);
    for (const [key, value] of Object.entries(uiStrings)) {
      extraLines.push(`${key} = ${escapeToml(String(preset[key] ?? value))}`);
    }
    extraLines.push(
      `not_found = { code = ${escapeToml(notFound.code)}, title = ${escapeToml(notFound.title)}, quote = ${escapeToml(notFound.quote)}, link_text = ${escapeToml(notFound.link_text)}, link = ${escapeToml(notFound.link || "")}, link_label = ${escapeToml(notFound.link_label)} }`
    );
    extraLines.push(`edit_link_pattern = ${escapeToml(preset.edit_link_pattern || "")}`);
    extraLines.push(`last_updated_date_style = ${escapeToml(preset.last_updated_date_style || "full")}`);
    extraLines.push(`last_updated_time_style = ${escapeToml(preset.last_updated_time_style || "full")}`);
    extraLines.push(`last_updated_locale = ${escapeToml(preset.last_updated_locale || "")}`);
    extraLines.push(`math = ${pickBool("math", true)}`);
    extraLines.push(`lightbox = ${pickBool("lightbox", true)}`);
    extraLines.push(`copy_code = ${pickBool("copy_code", true)}`);
    extraLines.push(`integrity = ${pickBool("integrity", true)}`);
    extraLines.push(`pagefind = ${pickBool("pagefind", true)}`);
    extraLines.push(`analytics_google = ${escapeToml(preset.analytics_google || "")}`);
    extraLines.push(`analytics_google_loader = ${escapeToml(preset.analytics_google_loader || "")}`);

    // Per-language UI strings are tables under [extra.i18n.<lang>]; they must
    // come after every top-level [extra] key or TOML would nest those keys.
    let i18nSection = "";
    if (preset.i18n) {
      const blocks: string[] = [];
      for (const [code, strings] of Object.entries(preset.i18n as Record<string, Record<string, string>>)) {
        if (!isSafeLangCode(code)) {
          this.warn(`invalid i18n language code skipped: ${code}`);
          continue;
        }
        const lines = Object.entries(strings).map(
          ([key, value]) => `${key} = ${escapeToml(String(value))}`
        );
        blocks.push(`[extra.i18n.${code}]\n${lines.join("\n")}`);
      }
      i18nSection = "\n" + blocks.join("\n\n") + "\n";
    }

    const config = `# Generated by bin/gitbook2zola.ts. Edit the preset or the converter,
# not this file, if you want reproducible output.
base_url = ${escapeToml(this.baseUrl)}
title = ${escapeToml(title)}
description = ${escapeToml(description)}
default_language = ${escapeToml(this.defaultLanguage() || "zh")}
theme = ${escapeToml(this.themeName)}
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
# Keep images eager, matching the reference site's Markdown renderer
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
# the theme's light/dark switch drives light-dark(); Giallo must not pin the OS scheme
add_color_scheme = false
# the code-block language tag reads data-lang via attr()
data_attr_position = "pre"

[link_checker]
internal_level = "error"

${languageSection}
[extra]
${extraLines.join("\n")}
${i18nSection}`;

    fs.writeFileSync(path.join(this.output, "zola.toml"), config);

    const pagefind = `site: public
exclude_selectors:
  - "a.header-anchor"
  - ".VPSidebar"
  - ".VPDocAside"
  - ".VPLocalNav"
  - ".VPDocFooter"
  - ".VPNav"
`;
    fs.writeFileSync(path.join(this.output, "pagefind.yml"), pagefind);
  }

  writeBuildFiles() {
    const buildScript = path.join(this.output, "build.sh");
    fs.writeFileSync(buildScript, GENERATED_BUILD_SH);
    try {
      fs.chmodSync(buildScript, 0o755);
    } catch {
      // Windows has no executable bit.
    }
  }

  linkTheme() {
    if (!this.themePath) return;
    const dest = path.join(this.output, "themes", this.themeName);
    if (fs.existsSync(dest)) return;
    try {
      fs.symlinkSync(this.themePath, dest, process.platform === "win32" ? "junction" : "dir");
      this.log(`Linked theme: ${dest} -> ${this.themePath}`);
    } catch (error: any) {
      this.warn(`could not link theme (${error.message}); install it under themes/${this.themeName}`);
    }
  }
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  if (!args.source || !args.output) {
    console.error("Usage: bun run bin/gitbook2zola.ts --source <gitbook dir> --output <zola dir> [options]");
    console.error("Options: --base-url, --theme, --theme-path, --preset, --assets all|referenced, --no-git");
    process.exit(1);
  }

  let preset: Record<string, any> = {};
  if (args.preset) {
    const presetPath = path.resolve(String(args.preset));
    preset = JSON.parse(fs.readFileSync(presetPath, "utf8"));
  }
  if (args["base-url"]) preset.base_url = String(args["base-url"]);
  if (args.title) preset.title = String(args.title);
  if (args.description) preset.description = String(args.description);

  const output = path.resolve(String(args.output));
  const source = path.resolve(String(args.source));
  const themePath = args["theme-path"] ? path.resolve(String(args["theme-path"])) : "";
  const cwd = process.cwd();
  // `--force` deletes everything under the output directory except themes/.
  // Refuse outputs that contain the source, the theme or the working
  // directory, and refuse an output inside the source (it would be walked
  // back in on the next run and can delete checked-in files).
  if (output === cwd || isSameOrInside(cwd, output)) {
    console.error(`Output directory must not contain the working directory: ${output}`);
    process.exit(1);
  }
  if (output === source || isSameOrInside(output, source) || isSameOrInside(source, output)) {
    console.error(`Output directory must not overlap the source directory: ${output}`);
    process.exit(1);
  }
  if (themePath && (output === themePath || isSameOrInside(themePath, output))) {
    console.error(`Output directory must not contain the theme: ${output}`);
    process.exit(1);
  }
  // A `demo/` inside the theme checkout is fine, but `--force` must never
  // clear one of the theme's own source trees (bin/, templates/, …).
  const THEME_SOURCE_DIRS = [
    ".github", "bin", "content", "docs", "licenses", "presets",
    "sass", "schema", "static", "templates", "themes", "tools",
  ];
  if (
    themePath &&
    THEME_SOURCE_DIRS.some((dir) => isSameOrInside(output, path.join(themePath, dir)))
  ) {
    console.error(`Output directory must not be inside a theme source directory: ${output}`);
    process.exit(1);
  }
  const themeName = String(args.theme || "zola-vitepress-theme");
  if (!/^[A-Za-z0-9._-]+$/.test(themeName) || themeName === "." || themeName === "..") {
    console.error(`Invalid theme name: ${themeName}`);
    process.exit(1);
  }
  if (fs.existsSync(output) && fs.readdirSync(output).length) {
    if (!args.force) {
      console.error(`Output directory is not empty: ${output}\nPass --force to overwrite generated content.`);
      process.exit(1);
    }
    for (const entry of fs.readdirSync(output)) {
      if (entry === "themes") continue;
      fs.rmSync(path.join(output, entry), { recursive: true, force: true });
    }
  }

  const converter = new Converter({
    source,
    output,
    baseUrl: String(args["base-url"] || preset.base_url || "http://localhost:1111"),
    themeName,
    themePath: themePath || undefined,
    assetMode: args.assets === "referenced" ? "referenced" : "all",
    useGit: !args["no-git"],
    preset,
    fontPreloadExtra: String(args["font-preload-extra"] || "")
      .split(",")
      .map((value) => Number.parseInt(value.trim(), 10))
      .filter((value) => Number.isInteger(value) && value >= 0),
  });
  converter.run();

  // 单书转换也要做旧书稿修复：GitBook 的 `#id-2.8.6.-…` 锚点、空链接、
  // SUMMARY.md 链接和列表内围栏缩进都会让 `zola build` 的链接检查失败。
  const contentRoot = path.join(output, "content");
  const zeroWidth = stripZeroWidth(contentRoot);
  const fences = fixFencedCodeBlocks(contentRoot);
  const summaryLinks = fixSummaryLinks(contentRoot);
  const anchors = normalizeAnchors(contentRoot);
  const empty = softenEmptyLinks(contentRoot);
  // 统计与未匹配锚点样本默认不打印：正常构建只保留进度与告警，需要排查
  // 旧书稿链接时设 GITBOOK_VERBOSE=1。
  if (process.env.GITBOOK_VERBOSE === "1") {
    console.log(
      `\nPost-process: zero-width ${zeroWidth.removed} in ${zeroWidth.files} files; fences ${fences}; anchors fixed ${anchors.fixed}, stripped ${anchors.stripped}, unmatched ${anchors.unmatched}; SUMMARY links ${summaryLinks}; empty links ${empty}`,
    );
    if (anchors.samples.length) {
      console.log("Unmatched anchor samples:");
      for (const sample of anchors.samples) console.log(`  - ${sample}`);
    }
  }

  // First-screen fonts: one small inline woff2 per page. Runs after every
  // Markdown fix-up so the front matter is final. Missing Python/fontTools is
  // not fatal: the subset preloads written above remain in place.
  if (!args["no-critical-fonts"]) {
    const fontRoot = themePath || path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
    const critical = buildCriticalFonts(contentRoot, fontRoot);
    console.log(
      `Critical fonts: ${critical.generated}/${critical.pages} pages` +
        (critical.skipped ? ` (skipped: ${critical.skipped})` : ""),
    );
  }
}

main();
