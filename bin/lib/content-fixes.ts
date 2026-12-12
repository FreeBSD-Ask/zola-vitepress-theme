// Post-processing helpers shared by the GitBook converters.
//
// `gitbook2zola.ts` (single book) and `build-multidoc-demo.ts` (many books)
// both need the same legacy-book repairs: anchor remapping, empty links,
// SUMMARY links and list-fence indentation. They live here so a fix lands in
// both pipelines at once.

import fs from "node:fs";
import path from "node:path";

type HeadingMap = Map<string, string>;

/** Decode one URI component; malformed input is kept verbatim.
 *
 * Book links are author content, so `%` need not form a valid escape. A raw
 * `decodeURIComponent` would throw URIError and abort the whole conversion. */
function decodeComponent(value: string) {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

/** 少见的旧锚点没有编号可对照，这里登记已知别名。 */
const ANCHOR_ALIASES: Record<string, string> = {
  "diao-shi-pxe-wen-ti": "35.10.3",
};

export function walkFiles(root: string, predicate: (file: string) => boolean) {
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
export function normalizeAnchors(contentRoot: string) {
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
      const fragment = decodeComponent(rawTarget.slice(hash + 1));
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
        ? path.join(contentRoot, decodeComponent(target.replace(/^@\//, "")))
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
export function softenEmptyLinks(contentRoot: string) {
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

/**
 * GitBook 的 HTML 导出常在标题与段落末尾留下零宽空格（U+200B），有时还带
 * BOM（U+FEFF）。它们肉眼不可见，却进入 H1、面包屑与搜索索引；标题末尾的
 * 零宽字符还会让锚点与目录对不上。只删这两个码点，保留 U+200C/U+200D——
 * 后者是 emoji 组合序列的一部分，删掉会把 👨‍👩‍👧 拆开。
 */
export function stripZeroWidth(contentRoot: string) {
  let files = 0;
  let removed = 0;
  for (const file of walkFiles(contentRoot, (f) => f.endsWith(".md"))) {
    const text = fs.readFileSync(file, "utf8");
    const next = text.replace(/[\u200B\uFEFF]/g, "");
    const count = text.length - next.length;
    if (count > 0) {
      files++;
      removed += count;
      fs.writeFileSync(file, next);
    }
  }
  return { files, removed };
}

/** SUMMARY.md 不是站点页面；把指向它的链接改到所在目录的首页。 */export function fixSummaryLinks(contentRoot: string) {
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
export function fixFencedCodeBlocks(contentRoot: string) {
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
