#!/usr/bin/env bun
/**
 * check-ui-strings — keep the four copies of the UI-string key set in sync:
 *
 *   theme.toml [extra.i18n.en]
 *   theme.toml [extra.i18n.zh-CN]
 *   templates/components/i18n.html defaults
 *   bin/gitbook2zola.ts uiStrings
 *   zola.toml [extra] (demo site)
 *
 * Values are allowed to differ; only the key sets must match. Run from the
 * repository root: `bun run bin/check-ui-strings.ts`.
 */
import fs from "node:fs";
import path from "node:path";

const root = path.dirname(path.dirname(Bun.fileURLToPath(import.meta.url)));
const read = (file: string) => fs.readFileSync(path.join(root, file), "utf8");

function sectionKeys(text: string, header: string, nextHeaders: string[]) {
  const start = text.search(new RegExp(`^${header.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*$`, "m"));
  if (start < 0) throw new Error(`missing section ${header}`);
  let body = text.slice(text.indexOf("\n", start) + 1);
  for (const next of nextHeaders) {
    const i = body.search(new RegExp(`^${next.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*$`, "m"));
    if (i >= 0) {
      body = body.slice(0, i);
      break;
    }
  }
  return new Set([...body.matchAll(/^([A-Za-z_][\w]*)\s*=/gm)].map((m) => m[1]));
}

const themeToml = read("theme.toml");
const i18nHtml = read("templates/components/i18n.html");
const converter = read("bin/gitbook2zola.ts");
const zolaToml = read("zola.toml");

const en = sectionKeys(themeToml, "[extra.i18n.en]", ["[extra.i18n.zh-CN]", "[author]"]);
const zh = sectionKeys(themeToml, "[extra.i18n.zh-CN]", ["[author]", "[original]"]);
const defaultsStart = i18nHtml.indexOf("{%- set defaults = {");
const defaultsEnd = i18nHtml.indexOf("} -%}", defaultsStart);
if (defaultsStart < 0 || defaultsEnd < 0) throw new Error("cannot find i18n defaults table");
const defaults = new Set(
  [...i18nHtml.slice(defaultsStart, defaultsEnd).matchAll(/"([A-Za-z_][\w]*)":/g)].map((m) => m[1])
);
const convStart = converter.indexOf("const uiStrings");
const convEnd = converter.indexOf("};", convStart);
if (convStart < 0 || convEnd < 0) throw new Error("cannot find converter uiStrings table");
const conv = new Set(
  [...converter.slice(convStart, convEnd).matchAll(/^\s*([A-Za-z_][\w]*):/gm)].map((m) => m[1])
);
const demo = sectionKeys(zolaToml, "[extra]", ["[extra.i18n]"]);

const sources: Array<[string, Set<string>, boolean]> = [
  ["theme.toml [extra.i18n.en]", en, true],
  ["theme.toml [extra.i18n.zh-CN]", zh, true],
  ["templates/components/i18n.html defaults", defaults, true],
  ["bin/gitbook2zola.ts uiStrings", conv, true],
  // The demo config also carries non-UI keys; only require the UI keys to exist.
  ["zola.toml [extra]", demo, false],
];

let failed = false;
for (const [name, keys, exact] of sources) {
  const missing = [...defaults].filter((key) => !keys.has(key)).sort();
  const extra = exact ? [...keys].filter((key) => !defaults.has(key)).sort() : [];
  if (missing.length || extra.length) {
    failed = true;
    if (missing.length) console.error(`${name}: missing ${missing.join(", ")}`);
    if (extra.length) console.error(`${name}: extra ${extra.join(", ")}`);
  }
}
if (failed) process.exit(1);
console.log(`UI strings in sync (${defaults.size} keys, ${sources.length} sources)`);
