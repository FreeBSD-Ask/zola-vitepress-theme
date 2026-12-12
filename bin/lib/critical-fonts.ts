// Turn each page's first-screen text into a tiny inline woff2.
//
// `critical_text` is written by the converter; this wrapper runs the Python
// subsetter (fontTools) once per site, then replaces that line with a base64
// `critical_font` in the same front matter. If Python or fontTools is not
// available the page keeps `critical_text` (ignored by the template) and the
// subset preloads still prevent most of the fallback, so the build goes on.

import fs from "node:fs";
import path from "node:path";

export type CriticalFontResult = {
  pages: number;
  generated: number;
  skipped?: string;
};

function pythonCandidates() {
  return process.platform === "win32" ? ["python", "py", "python3"] : ["python3", "python"];
}

export function buildCriticalFonts(contentDir: string, themeRoot: string): CriticalFontResult {
  const script = path.join(themeRoot, "bin", "lib", "critical-fonts.py");
  const fontsDir = path.join(themeRoot, "static", "fonts", "lxgw-wenkai-gb-screen");
  if (!fs.existsSync(script) || !fs.existsSync(fontsDir)) {
    return { pages: 0, generated: 0, skipped: "subsetter or fonts missing" };
  }
  const out = path.join(contentDir, ".critical-fonts.json");
  let stderr = "";
  let ran = false;
  for (const python of pythonCandidates()) {
    let proc;
    try {
      proc = Bun.spawnSync([python, script, contentDir, fontsDir, out], {
        stdout: "pipe",
        stderr: "pipe",
      });
    } catch (error: any) {
      stderr = String(error?.message ?? error);
      continue; // interpreter not installed under this name
    }
    stderr = proc.stderr.toString();
    if (proc.exitCode === 0) {
      ran = true;
      break;
    }
    // A missing interpreter is worth retrying; a fontTools failure is not.
    if (!/ENOENT|not found|cannot find|No module named/i.test(stderr)) break;
  }
  if (!ran) {
    fs.rmSync(out, { force: true });
    return {
      pages: 0,
      generated: 0,
      skipped: stderr.trim().split("\n").slice(-1)[0]?.slice(0, 160) || "subsetter failed",
    };
  }

  let map: Record<string, string> = {};
  try {
    map = JSON.parse(fs.readFileSync(out, "utf8"));
  } finally {
    fs.rmSync(out, { force: true });
  }

  let generated = 0;
  for (const [file, font] of Object.entries(map)) {
    if (!font) continue;
    let markdown: string;
    try {
      markdown = fs.readFileSync(file, "utf8");
    } catch {
      continue;
    }
    if (!markdown.startsWith("+++")) continue;
    const end = markdown.indexOf("\n+++", 3);
    if (end < 0) continue;
    const front = markdown.slice(0, end);
    if (!/^critical_text = /m.test(front)) continue;
    const replaced = front.replace(/^critical_text = .*$/m, `critical_font = "${font}"`);
    fs.writeFileSync(file, replaced + markdown.slice(end));
    generated++;
  }

  return { pages: Object.keys(map).length, generated };
}
