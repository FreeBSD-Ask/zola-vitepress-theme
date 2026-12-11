#!/usr/bin/env bun
/**
 * 构建产物审计：检查 `public/` 是否自包含、可解析、无外联。
 *
 * 覆盖以下回归点：
 * - 脚本与样式等主题资源不得指向站外（显式配置的 Google Analytics 除外）；
 * - 正文图片/视频的站外引用只提示，不阻断；
 * - 引用的本地文件必须真实存在（Linux 区分大小写，Windows 不区分，构建机与部署机不同）；
 * - 图片必须有 alt 属性；
 * - 开启 SRI 时，本地样式表与脚本必须带 integrity；
 * - 每页恰好一个 h1，标题层级不跳级；
 * - id 不重复，页内锚点必须能落到目标元素。
 *
 * 用法：`bun run bin/audit-build.ts [public] [--config=zola.toml]`，默认审计 `public/`。
 */
import fs from "node:fs";
import path from "node:path";

const args = process.argv.slice(2);
let siteArg = "";
let configArg = "";
for (const arg of args) {
  if (arg.startsWith("--config=")) configArg = arg.slice("--config=".length);
  else siteArg = arg;
}
const siteDir = path.resolve(siteArg || "public");
const configFile = path.resolve(configArg || "zola.toml");

function readConfig(): { baseUrl: string; integrity: boolean; allowGa: boolean } {
  const toml = fs.readFileSync(configFile, "utf8");
  const baseUrl = toml.match(/^base_url\s*=\s*"([^"]*)"/m)?.[1] ?? "http://localhost:1111";
  const extra = toml.split(/^\[extra\]\s*$/m)[1] ?? "";
  const integrity = !/^\s*integrity\s*=\s*false\s*$/m.test(extra);
  // 显式配置 Google Analytics 时，GA 的脚本与上报端点属于预期外联。
  const allowGa = /^\s*analytics_google\s*=\s*"/m.test(extra);
  return { baseUrl, integrity, allowGa };
}

const { baseUrl, integrity, allowGa } = readConfig();
let base: URL;
try {
  base = new URL(baseUrl.endsWith("/") ? baseUrl : `${baseUrl}/`);
} catch {
  console.error(`zola.toml 的 base_url 无法解析：${baseUrl}`);
  process.exit(1);
}
const basePath = base.pathname;

const errors: string[] = [];
const fail = (file: string, message: string) => errors.push(`${path.relative(siteDir, file)}: ${message}`);

const ASSET_TAGS = new Set(["script", "link", "img", "source", "iframe", "video", "audio", "embed"]);
// 正文媒体由作者 Markdown 控制，站外图片/视频只告警；脚本与样式必须自包含。
const MEDIA_TAGS = new Set(["img", "source", "iframe", "video", "audio", "embed"]);
const UNSAFE_SCHEME = /^(?:javascript|vbscript|file):/i;

// Browsers strip ASCII whitespace/control characters from URLs, so a raw
// "java\tscript:" would execute even though the prefix is not literal. Mirror
// the template/converter check instead of matching the raw attribute only.
function isUnsafeScheme(value: string) {
  return UNSAFE_SCHEME.test(value.replace(/[\u0000-\u0020]+/g, ""));
}

function isAllowedExternal(url: URL): boolean {
  return (
    allowGa &&
    (url.hostname === "www.googletagmanager.com" ||
      url.hostname === "google-analytics.com" ||
      url.hostname.endsWith(".google-analytics.com"))
  );
}

function* walk(dir: string): Generator<string> {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) yield* walk(full);
    else if (entry.isFile()) yield full;
  }
}

function attr(tag: string, name: string): string | null {
  const m = tag.match(new RegExp(`\\s${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s>]+))`, "i"));
  return m ? m[1] ?? m[2] ?? m[3] ?? "" : null;
}

function splitRef(ref: string): { pathname: string; hash: string; scheme: string } {
  const hashAt = ref.indexOf("#");
  const hash = hashAt >= 0 ? ref.slice(hashAt + 1) : "";
  const withoutHash = hashAt >= 0 ? ref.slice(0, hashAt) : ref;
  const queryAt = withoutHash.indexOf("?");
  const pathname = queryAt >= 0 ? withoutHash.slice(0, queryAt) : withoutHash;
  const scheme = pathname.match(/^([a-z][a-z0-9+.-]*):/i)?.[1]?.toLowerCase() ?? "";
  return { pathname, hash, scheme };
}

// Windows 的文件系统不区分大小写，`existsSync` 会放过 Linux 上 404 的路径。
// 逐段比对目录项，确保大小写与磁盘完全一致。
const dirCache = new Map<string, Set<string>>();
function entriesOf(dir: string): Set<string> {
  let names = dirCache.get(dir);
  if (!names) {
    try {
      names = new Set(fs.readdirSync(dir));
    } catch {
      names = new Set();
    }
    dirCache.set(dir, names);
  }
  return names;
}

function existsExact(rel: string): boolean {
  const parts = rel.split(/[\\/]+/).filter((part) => part && part !== ".");
  let current = siteDir;
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    // Internal links are resolved relative to siteDir. A `..` here would climb
    // out of the build output and let the audit inspect host files.
    if (part === "..") return false;
    const names = entriesOf(current);
    if (!names.has(part)) return false;
    current = path.join(current, part);
  }
  try {
    return fs.statSync(current).isFile();
  } catch {
    return false;
  }
}

/** True for a path that stays at or below `siteDir`. */
function insideSite(value: string): boolean {
  return (
    value !== ".." &&
    !value.startsWith(`..${path.sep}`) &&
    !value.startsWith("../") &&
    !path.isAbsolute(value)
  );
}

// 把引用解析成 public/ 下的真实文件；找不到时返回候选路径用于报错。
function resolveLocal(ref: string, pageFile: string): string | null {
  const { pathname } = splitRef(ref);
  if (!pathname) return null;
  let p: string;
  try {
    p = decodeURIComponent(pathname);
  } catch {
    p = pathname;
  }
  if (p.startsWith("/")) {
    if (basePath !== "/" && p.startsWith(basePath)) p = `/${p.slice(basePath.length)}`;
    p = p.slice(1);
  } else {
    p = path.relative(siteDir, path.resolve(path.dirname(pageFile), p));
  }
  if (!insideSite(p)) return null;
  const candidates = [p, path.join(p, "index.html"), `${p}.html`];
  return candidates.find((c) => existsExact(c)) ?? null;
}

function decode(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

const htmlFiles: string[] = [];
const cssFiles: string[] = [];
for (const file of walk(siteDir)) {
  if (file.endsWith(".html")) htmlFiles.push(file);
  else if (file.endsWith(".css")) cssFiles.push(file);
}

if (htmlFiles.length === 0) {
  console.error(`没有在 ${siteDir} 找到 HTML，请先构建站点`);
  process.exit(1);
}

const idCache = new Map<string, Set<string>>();
function idsOf(file: string): Set<string> {
  let ids = idCache.get(file);
  if (!ids) {
    const html = fs.readFileSync(file, "utf8");
    ids = new Set(
      [...html.matchAll(/\sid\s*=\s*"([^"]*)"/g)].map((m) => m[1]).filter(Boolean)
    );
    idCache.set(file, ids);
  }
  return ids;
}

let tagCount = 0;
const externalMedia: string[] = [];
for (const file of htmlFiles) {
  const html = fs.readFileSync(file, "utf8");

  // 标题层级与唯一 h1。
  const headings = [...html.matchAll(/<h([1-6])\b/gi)].map((m) => Number(m[1]));
  if (headings.length) {
    const h1 = headings.filter((h) => h === 1).length;
    if (h1 !== 1) fail(file, `应有 1 个 h1，实际 ${h1} 个`);
    let previous = 1;
    for (const level of headings) {
      if (level > previous + 1) fail(file, `标题层级从 h${previous} 跳到 h${level}`);
      previous = level;
    }
  }

  // id 重复。
  const seen = new Set<string>();
  for (const m of html.matchAll(/\sid\s*=\s*"([^"]*)"/g)) {
    const id = m[1];
    if (!id) continue;
    if (seen.has(id)) fail(file, `id 重复：${id}`);
    seen.add(id);
  }

  for (const m of html.matchAll(/<([a-z][a-z0-9-]*)\b[^>]*>/gi)) {
    const tag = m[0];
    const name = m[1].toLowerCase();
    if (name === "a") {
      const href = attr(tag, "href");
      if (!href) continue;
      const value = href.trim();
      if (isUnsafeScheme(value)) {
        fail(file, `危险链接：${value}`);
        continue;
      }
      if (!value || value.startsWith("#")) {
        if (value.length > 1 && !idsOf(file).has(decode(value.slice(1)))) {
          fail(file, `页内锚点不存在：${value}`);
        }
        continue;
      }
      const { pathname, hash, scheme } = splitRef(value);
      if (scheme || !pathname || value.startsWith("//")) continue;
      // 内部链接同样要能在 Linux 上解析；Windows 的大小写不敏感会掩盖问题。
      const resolved = resolveLocal(value, file);
      if (!resolved) {
        fail(file, `链接目标不存在：${pathname}`);
        continue;
      }
      const target = path.join(siteDir, resolved);
      if (hash && resolved.endsWith(".html") && !idsOf(target).has(decode(hash))) {
        fail(file, `锚点不存在：${value}`);
      }
      continue;
    }
    if (!ASSET_TAGS.has(name)) continue;

    const ref = attr(tag, "src") ?? attr(tag, "href") ?? attr(tag, "poster");
    if (!ref) continue;
    tagCount++;
    const value = ref.trim();
    if (!value || value.startsWith("#")) continue;
    if (/^data:image\//i.test(value)) continue;
    let externalUrl: URL | null = null;
    if (value.startsWith("//")) {
      try {
        externalUrl = new URL(`https:${value}`);
      } catch {
        fail(file, `<${name}> 无法解析的地址：${value}`);
        continue;
      }
    }
    if (isUnsafeScheme(value)) {
      fail(file, `<${name}> 使用危险协议：${value}`);
      continue;
    }

    const { pathname, hash, scheme } = splitRef(value);
    if (scheme === "http" || scheme === "https") {
      try {
        externalUrl = new URL(value);
      } catch {
        fail(file, `<${name}> 无法解析的地址：${value}`);
        continue;
      }
    }
    if (externalUrl) {
      const sameSite =
        externalUrl.origin === base.origin && externalUrl.pathname.startsWith(basePath);
      if (isAllowedExternal(externalUrl) || sameSite) continue;
      if (MEDIA_TAGS.has(name)) {
        externalMedia.push(value);
        continue;
      }
      fail(file, `<${name}> 指向站外：${value}`);
      continue;
    }
    if (scheme === "mailto" || scheme === "tel") continue;
    if (scheme) {
      fail(file, `<${name}> 未知协议：${value}`);
      continue;
    }

    const resolved = resolveLocal(value, file);
    if (!resolved) {
      fail(file, `<${name}> 引用的文件不存在：${pathname}`);
      continue;
    }
    if (name === "img" && attr(tag, "alt") === null) fail(file, `<img> 缺少 alt：${value}`);

    if (integrity) {
      const rel = name === "link" ? (attr(tag, "rel") ?? "").toLowerCase() : "";
      const needsSri =
        (name === "script" && attr(tag, "integrity") === null) ||
        (name === "link" && rel.split(/\s+/).includes("stylesheet") && attr(tag, "integrity") === null);
      if (needsSri) fail(file, `<${name}> 缺少 integrity：${value}`);
    }

    if (hash) {
      const target = path.join(siteDir, resolved);
      if (!fs.existsSync(target)) {
        fail(file, `锚点目标不存在：${value}`);
      } else if (target.endsWith(".html") && !idsOf(target).has(decode(hash))) {
        fail(file, `锚点不存在：${value}`);
      }
    }
  }
}

// 本地 CSS 里的 url() 与 @import 同样不得外联，引用的文件必须存在。
for (const file of cssFiles) {
  const css = fs.readFileSync(file, "utf8");
  const refs = [
    ...css.matchAll(/url\(\s*(?:"([^"]*)"|'([^']*)'|([^)'"]*))\s*\)/gi),
    ...css.matchAll(/@import\s+(?:"([^"]*)"|'([^']*)')/gi)
  ];
  for (const m of refs) {
    const value = (m[1] ?? m[2] ?? m[3] ?? "").trim();
    if (!value || value.startsWith("#") || /^data:/i.test(value)) continue;
    const { pathname, scheme } = splitRef(value);
    if (scheme === "http" || scheme === "https") {
      let url: URL;
      try {
        url = new URL(value);
      } catch {
        fail(file, `CSS 无法解析的地址：${value}`);
        continue;
      }
      if (url.origin !== base.origin || !url.pathname.startsWith(basePath)) {
        fail(file, `CSS 指向站外：${value}`);
      }
      continue;
    }
    if (scheme) {
      fail(file, `CSS 未知协议：${value}`);
      continue;
    }
    let p: string;
    try {
      p = decodeURIComponent(pathname);
    } catch {
      p = pathname;
    }
    if (p.startsWith("/")) {
      if (basePath !== "/" && p.startsWith(basePath)) p = p.slice(basePath.length - 1);
      p = p.slice(1);
    } else {
      p = path.relative(siteDir, path.resolve(path.dirname(file), p));
    }
    if (!insideSite(p)) {
      fail(file, `CSS 引用的路径越界：${pathname}`);
      continue;
    }
    if (!existsExact(p)) fail(file, `CSS 引用的文件不存在：${pathname}`);
  }
}

if (errors.length) {
  console.error(`构建产物审计失败，共 ${errors.length} 项：`);
  for (const error of errors.slice(0, 100)) console.error(`  - ${error}`);
  if (errors.length > 100) console.error(`  ……另有 ${errors.length - 100} 项`);
  process.exit(1);
}

console.log(
  `构建产物审计通过：${htmlFiles.length} 页、${cssFiles.length} 个样式表、${tagCount} 个资源引用；无外联，锚点、alt 与 SRI 正常。`
);
if (externalMedia.length) {
  console.log(`  提示：正文引用了 ${externalMedia.length} 处站外媒体（作者内容，不阻断）`);
}
