// Which LXGW WenKai GB Screen subsets does a page actually use?
//
// The theme vendors 259 unicode-range subsets and preloads only the handful
// that cover the most common glyphs. A page usually needs a few more (its
// heading, the first paragraph, the visible part of the sidebar), and those
// arrived after first paint, so only those glyphs fell back to a system face.
//
// The converters call this module while writing front matter: every page gets
// a `font_preload` list with the subsets its first screen uses. Preloading
// subsets the page was going to fetch anyway does not add bytes, it only
// starts the downloads during HTML parsing instead of after layout.

import fs from "node:fs";

export type FontSubset = {
  index: number;
  ranges: Array<[number, number]>;
};

/** Subsets base.html preloads for every page (0 = Latin, 3/26/4 = common
 *  hanzi, 256 = fullwidth punctuation). */
export const DEFAULT_PRELOAD = [0, 3, 4, 26, 256];

const CACHE = new Map<string, { mtimeMs: number; subsets: FontSubset[] }>();

/** Parse the `@font-face` rules of the vendored GB Screen family. */
export function loadFontSubsets(cssPath: string): FontSubset[] {
  let stat: fs.Stats;
  try {
    stat = fs.statSync(cssPath);
  } catch {
    return [];
  }
  const cached = CACHE.get(cssPath);
  if (cached && cached.mtimeMs === stat.mtimeMs) return cached.subsets;

  const css = fs.readFileSync(cssPath, "utf8");
  const subsets: FontSubset[] = [];
  const faceRe = /@font-face\s*\{([^}]*)\}/g;
  for (const face of css.matchAll(faceRe)) {
    const body = face[1];
    const url = /fonts\/lxgw-wenkai-gb-screen\/(\d+)\.woff2/.exec(body);
    const range = /unicode-range:\s*([^;]+);/.exec(body);
    if (!url || !range) continue;
    const ranges: Array<[number, number]> = [];
    for (const part of range[1].split(",")) {
      const value = part.trim().replace(/^U\+/i, "");
      if (!value) continue;
      if (value.includes("-")) {
        const [start, end] = value.split("-");
        ranges.push([parseInt(start, 16), parseInt(end, 16)]);
      } else {
        const cp = parseInt(value, 16);
        ranges.push([cp, cp]);
      }
    }
    if (ranges.length) subsets.push({ index: Number(url[1]), ranges });
  }
  CACHE.set(cssPath, { mtimeMs: stat.mtimeMs, subsets });
  return subsets;
}

/** Subset indices whose unicode-range covers at least one character. */
export function subsetsForText(text: string, subsets: FontSubset[]): number[] {
  const used = new Set<number>();
  for (const ch of text) {
    const cp = ch.codePointAt(0);
    if (cp === undefined || /\s/.test(ch)) continue;
    for (const subset of subsets) {
      if (used.has(subset.index)) continue;
      if (subset.ranges.some(([start, end]) => cp >= start && cp <= end)) used.add(subset.index);
    }
  }
  return [...used].sort((a, b) => a - b);
}

/**
 * Approximate the rendered text of a Markdown page. Code is excluded because
 * it renders in LXGW WenKai Mono GB Screen and would only cause useless
 * preloads of the proportional family. Over-inclusion is harmless (the page
 * fetches those subsets during layout anyway); under-inclusion would leave a
 * visible fallback, so keep link text and headings.
 */
export function renderedMarkdownText(markdown: string): string {
  return markdown
    .replace(/^---[\s\S]*?---\s*/m, "")
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/~~~[\s\S]*?~~~/g, " ")
    .replace(/`[^`\n]*`/g, " ")
    .replace(/<!--[\s\S]*?-->/g, " ")
    .replace(/<[^>]+>/g, " ")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, " ")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\[([^\]]*)\]\[[^\]]*\]/g, "$1")
    .replace(/^\s*\[[^\]]+\]:\s*\S+.*$/gm, " ")
    .replace(/https?:\/\/\S+/g, " ")
    .replace(/^\s*\|?[\s:|-]+\|[\s:|-]*$/gm, " ")
    .replace(/[|>*_~#-]+/g, " ");
}

/** First-screen text: title, the opening paragraphs, outline headings, the
 *  visible head of the sidebar and any site-wide chrome labels. */
export function firstScreenText(options: {
  title: string;
  body: string;
  headings: string[];
  sidebar: string[];
  extra?: string[];
  bodyLimit?: number;
}): string {
  const body = renderedMarkdownText(options.body).replace(/\s+/g, " ").trim();
  const limit = options.bodyLimit ?? 600;
  return [
    options.title,
    body.slice(0, limit),
    ...options.headings,
    ...options.sidebar,
    ...(options.extra ?? []),
  ].join("\n");
}

/** Subset indices to add to the page-level preload list: first-screen subsets
 *  minus the ones base.html already preloads. */
export function pagePreloadSubsets(cssPath: string, text: string, already: number[] = DEFAULT_PRELOAD): number[] {
  const subsets = loadFontSubsets(cssPath);
  if (!subsets.length) return [];
  const known = new Set(already);
  return subsetsForText(text, subsets).filter((index) => !known.has(index));
}
