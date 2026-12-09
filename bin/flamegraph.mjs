// Render a V8 .cpuprofile as a self-contained SVG flame graph.
// Usage: bun run tools/flamegraph.mjs <profile.cpuprofile> <out.svg> [title]
// Frames are laid out by inclusive sample time; hover shows self/inclusive
// time, function, source location. No dependencies.
import { readFileSync, writeFileSync } from 'node:fs';

const [input, output, title = 'CPU profile'] = process.argv.slice(2);
if (!input || !output) {
  console.error('usage: bun run tools/flamegraph.mjs <profile.cpuprofile> <out.svg> [title]');
  process.exit(1);
}

const profile = JSON.parse(readFileSync(input, 'utf8'));
const nodes = new Map(profile.nodes.map((n) => [n.id, n]));
const selfCount = new Map();
for (const id of profile.samples || []) selfCount.set(id, (selfCount.get(id) || 0) + 1);
const total = profile.samples?.length || 1;
const usPerSample = (profile.endTime - profile.startTime) / total;

// Inclusive sample counts (post-order).
const inclusive = new Map();
function walk(id) {
  const node = nodes.get(id);
  if (!node) return 0;
  let sum = selfCount.get(id) || 0;
  for (const child of node.children || []) sum += walk(child);
  inclusive.set(id, sum);
  return sum;
}
walk(profile.nodes[0].id);

const root = nodes.get(profile.nodes[0].id);
const frameH = 18;
const padTop = 34;
const padBottom = 10;
const width = 1600;
const labelW = 200;
const graphW = width - labelW - 20;

// Depth-first layout, children sorted by inclusive time descending.
const frames = [];
function layout(id, depth, x0, scale) {
  const node = nodes.get(id);
  if (!node) return;
  const inc = inclusive.get(id) || 0;
  if (!inc) return;
  const w = Math.max(inc * scale, 0.6);
  frames.push({ id, depth, x: x0, w, inc, self: selfCount.get(id) || 0, node });
  let cursor = x0;
  const kids = (node.children || [])
    .map((cid) => ({ cid, inc: inclusive.get(cid) || 0 }))
    .filter((k) => k.inc > 0)
    .sort((a, b) => b.inc - a.inc);
  for (const { cid } of kids) {
    const cInc = inclusive.get(cid) || 0;
    layout(cid, depth + 1, cursor, scale);
    cursor += cInc * scale;
  }
}
layout(root.id, 0, labelW + 10, graphW / total);
const maxDepth = frames.reduce((m, f) => Math.max(m, f.depth), 0);
const height = padTop + (maxDepth + 1) * frameH + padBottom;

function esc(s) {
  return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}
function hue(url) {
  let h = 0;
  for (let i = 0; i < url.length; i++) h = (h * 31 + url.charCodeAt(i)) >>> 0;
  return h % 360;
}
function fmt(ms) {
  return ms >= 1000 ? (ms / 1000).toFixed(2) + 's' : ms.toFixed(1) + 'ms';
}

const rects = [];
for (const f of frames) {
  const cf = f.node.callFrame;
  const name = cf.functionName || (cf.url ? '(anonymous)' : '(native)');
  const url = cf.url || '';
  const shortUrl = url.replace(/^https?:\/\/[^/]+/, '').split('?')[0];
  const selfMs = (f.self * usPerSample) / 1000;
  const incMs = (f.inc * usPerSample) / 1000;
  const color = url ? `hsl(${hue(url)} 62% 58%)` : '#9aa0a6';
  const y = padTop + f.depth * frameH;
  const tip = `${name}  —  self ${fmt(selfMs)} / total ${fmt(incMs)}${shortUrl ? '  ' + shortUrl + ':' + (cf.lineNumber + 1) : ''}`;
  rects.push(`<g><rect x="${f.x.toFixed(2)}" y="${y}" width="${f.w.toFixed(2)}" height="${frameH - 1}" fill="${color}" fill-opacity="0.9" stroke="#fff" stroke-width="0.4"><title>${esc(tip)}</title></rect>`);
  if (f.w > 46) {
    const label = name.length > Math.floor(f.w / 6.6) ? name.slice(0, Math.max(3, Math.floor(f.w / 6.6) - 1)) + '…' : name;
    rects.push(`<text x="${(f.x + 3).toFixed(2)}" y="${y + 12}" font-family="Consolas,monospace" font-size="10.5" fill="#1b1b1b" pointer-events="none">${esc(label)}</text>`);
  }
  rects.push('</g>');
}

const scriptTotals = new Map();
for (const f of frames) {
  const url = f.node.callFrame.url || '(browser/native)';
  scriptTotals.set(url, (scriptTotals.get(url) || 0) + f.self);
}
const legend = [...scriptTotals]
  .sort((a, b) => b[1] - a[1])
  .slice(0, 8)
  .map(([url, n]) => {
    const short = url === '(browser/native)' ? url : url.replace(/^https?:\/\/[^/]+/, '').split('?')[0];
    return `<g><rect x="0" y="0" width="10" height="10" rx="1" fill="${url === '(browser/native)' ? '#9aa0a6' : `hsl(${hue(url)} 62% 58%)`}"/><text x="14" y="9" font-family="system-ui,sans-serif" font-size="11" fill="#333">${esc(short)} — ${fmt((n * usPerSample) / 1000)}</text></g>`;
  })
  .join('\n');

const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height + 22}" viewBox="0 0 ${width} ${height + 22}" font-family="system-ui,sans-serif">
<rect width="100%" height="100%" fill="#fbfbfc"/>
<text x="12" y="21" font-size="14" font-weight="600" fill="#111">${esc(title)}</text>
<text x="${width - 12}" y="21" text-anchor="end" font-size="11" fill="#666">${total} samples · ${fmt((profile.endTime - profile.startTime) / 1000)} wall · ${frames.length} frames</text>
<g transform="translate(0,4)">${rects.join('\n')}</g>
<g transform="translate(0,${height})">${legend}</g>
</svg>
`;

writeFileSync(output, svg);
console.log(`wrote ${output} (${frames.length} frames, depth ${maxDepth}, ${total} samples)`);
