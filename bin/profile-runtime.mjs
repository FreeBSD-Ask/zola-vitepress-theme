// Runtime profiling for the theme: cold load + Pagefind search + scroll.
//
// Writes .cpuprofile files (fed to bin/flamegraph.mjs) and a metrics JSON
// (Web Vitals, long tasks, resource weight, top self-time functions).
//
// Environment:
//   CHROME_PATH  Chrome/Chromium executable (defaults to the Windows path)
//   TARGETS      comma-separated subset of local,deploy,theme-pages
//   OUT          output directory (default: tmp/perf)
//   BASE_LOCAL   local build origin (default: http://127.0.0.1:1130)
//   ARTICLE      article path (default: /di-1-zhang-freebsd-chu-jian/di-1.1-jie-shen-me-shi-unix/)
//
// The `theme-pages` target documents the Cloudflare bot challenge on
// docs.bsdcn.org: the page's scripts are delayed by the challenge, so it
// only records a static snapshot instead of a CPU profile.
import { chromium } from 'playwright-core';
import { mkdirSync, writeFileSync } from 'node:fs';

const CHROME = process.env.CHROME_PATH || 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const OUT = process.env.OUT || 'tmp/perf';
const ARTICLE = process.env.ARTICLE || '/di-1-zhang-freebsd-chu-jian/di-1.1-jie-shen-me-shi-unix/';
const BASE_LOCAL = process.env.BASE_LOCAL || 'http://127.0.0.1:1130';
mkdirSync(OUT, { recursive: true });

const targets = [
  { id: 'local', label: '主题站（本地同构构建）', url: BASE_LOCAL + ARTICLE },
  { id: 'deploy', label: '实际部署（doc.bsdcn.org）', url: 'https://doc.bsdcn.org/book' + ARTICLE },
  { id: 'theme-pages', label: '主题站（docs.bsdcn.org，Cloudflare 挑战）', url: 'https://docs.bsdcn.org/zola-vitepress-theme' + ARTICLE, staticOnly: true },
].filter((t) => !process.env.TARGETS || process.env.TARGETS.split(',').map((s) => s.trim()).includes(t.id));

const INIT = () => {
  window.__perf = { lcp: 0, lcpEl: null, cls: 0, longTasks: [] };
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        if (e.startTime > window.__perf.lcp) {
          window.__perf.lcp = e.startTime;
          const el = e.element;
          window.__perf.lcpEl = el ? { tag: el.tagName, cls: String(el.className || '').slice(0, 80), size: e.size } : null;
        }
      }
    }).observe({ type: 'largest-contentful-paint', buffered: true });
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) if (!e.hadRecentInput) window.__perf.cls += e.value;
    }).observe({ type: 'layout-shift', buffered: true });
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) window.__perf.longTasks.push({ start: Math.round(e.startTime), dur: Math.round(e.duration) });
    }).observe({ type: 'longtask', buffered: true });
  } catch (e) { window.__perf.error = String(e); }
};

function summarize(profile, meta) {
  const nodes = new Map(profile.nodes.map((n) => [n.id, n]));
  const self = new Map();
  for (const id of profile.samples || []) self.set(id, (self.get(id) || 0) + 1);
  const total = profile.samples?.length || 0;
  const spanUs = profile.endTime - profile.startTime;
  const usPerSample = total ? spanUs / total : 0;
  const rows = [];
  let idleUs = 0;
  for (const [id, count] of self) {
    const n = nodes.get(id);
    if (!n) continue;
    const cf = n.callFrame;
    if (cf.functionName === '(idle)' || cf.functionName === '(program)') { idleUs += count * usPerSample; continue; }
    rows.push({
      fn: cf.functionName || '(anonymous)',
      url: cf.url ? cf.url.replace(/^https?:\/\/[^/]+/, '') : '',
      line: cf.lineNumber + 1,
      selfMs: +((count * usPerSample) / 1000).toFixed(1),
    });
  }
  rows.sort((a, b) => b.selfMs - a.selfMs);
  const byScript = new Map();
  for (const r of rows) {
    const key = r.url || '(browser/native)';
    byScript.set(key, +(byScript.get(key) || 0) + r.selfMs);
  }
  return {
    ...meta,
    samples: total,
    spanMs: +(spanUs / 1000).toFixed(0),
    jsBusyMs: +((spanUs - idleUs) / 1000).toFixed(0),
    busyPct: +(((spanUs - idleUs) / spanUs) * 100).toFixed(1),
    topSelf: rows.slice(0, 30),
    byScript: [...byScript].sort((a, b) => b[1] - a[1]).slice(0, 12).map(([url, ms]) => ({ url, ms: +ms.toFixed(1) })),
  };
}

async function metrics(page) {
  return page.evaluate(() => {
    const nav = performance.getEntriesByType('navigation')[0];
    const paint = performance.getEntriesByType('paint');
    const fcp = paint.find((p) => p.name === 'first-contentful-paint');
    const res = performance.getEntriesByType('resource');
    const byType = {};
    for (const r of res) {
      const t = r.initiatorType || 'other';
      byType[t] = byType[t] || { n: 0, transfer: 0, decoded: 0 };
      byType[t].n++;
      byType[t].transfer += r.transferSize || 0;
      byType[t].decoded += r.decodedBodySize || 0;
    }
    return {
      ttfb: nav ? Math.round(nav.responseStart) : null,
      domContentLoaded: nav ? Math.round(nav.domContentLoadedEventEnd) : null,
      load: nav ? Math.round(nav.loadEventEnd) : null,
      fcp: fcp ? Math.round(fcp.startTime) : null,
      lcp: Math.round(window.__perf.lcp),
      lcpEl: window.__perf.lcpEl,
      cls: +window.__perf.cls.toFixed(3),
      longTasks: window.__perf.longTasks,
      readyState: document.readyState,
      resources: byType,
      resourceTotal: res.length,
      heapMB: performance.memory ? +(performance.memory.usedJSHeapSize / 1048576).toFixed(1) : null,
    };
  });
}

const browser = await chromium.launch({ executablePath: CHROME, headless: true });
const report = [];

for (const t of targets) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: 'light' });
  await context.addInitScript(INIT);
  const page = await context.newPage();
  const client = await context.newCDPSession(page);
  await client.send('Network.enable');
  await client.send('Network.setCacheDisabled', { cacheDisabled: true });
  await client.send('Profiler.enable');
  await client.send('Profiler.setSamplingInterval', { interval: 250 });

  const pf = [];
  page.on('response', (r) => { if (/pagefind/.test(r.url())) pf.push(`${r.status()} ${r.url().split('/').slice(-2).join('/')}`); });

  const rec = { target: t.id, label: t.label, url: t.url };
  try {
    if (!t.staticOnly) {
      await client.send('Profiler.start');
      await page.goto(t.url, { waitUntil: 'domcontentloaded', timeout: 120000 });
      await page.waitForFunction(() => document.readyState === 'complete', { timeout: 120000 }).catch(() => {});
      await page.waitForTimeout(3000);
      const { profile } = await client.send('Profiler.stop');
      writeFileSync(`${OUT}/${t.id}-load.cpuprofile`, JSON.stringify(profile));
      rec.load = await metrics(page);
      rec.loadSummary = summarize(profile, { target: t.id, phase: 'cold-load' });

      // search interaction
      const searchBtn = await page.$('[data-search-open]');
      if (searchBtn) {
        await client.send('Profiler.start');
        await searchBtn.click();
        await page.waitForTimeout(600);
        const input = await page.$('#VPSearchInput');
        if (input) await input.type('freebsd', { delay: 40 });
        const deadline = Date.now() + 25000;
        let results = 0;
        while (Date.now() < deadline) {
          results = await page.evaluate(() => document.querySelectorAll('[data-search-items] > *').length);
          if (results > 0) break;
          await page.waitForTimeout(500);
        }
        const { profile: sp } = await client.send('Profiler.stop');
        writeFileSync(`${OUT}/${t.id}-search.cpuprofile`, JSON.stringify(sp));
        rec.searchSummary = summarize(sp, { target: t.id, phase: 'search' });
        rec.search = {
          results,
          pagefindCount: pf.length,
          timing: await page.evaluate(() => performance.getEntriesByType('resource')
            .filter((r) => /pagefind/.test(r.name))
            .map((r) => ({ name: r.name.split('/').slice(-2).join('/'), transfer: r.transferSize, ms: Math.round(r.responseEnd) }))),
        };
        await page.keyboard.press('Escape');
        await page.waitForTimeout(400);
      }

      // scroll interaction: 80 wheel events, ~16ms apart
      await page.evaluate(() => window.scrollTo(0, 0));
      await page.waitForTimeout(300);
      await client.send('Profiler.start');
      for (let i = 0; i < 80; i++) {
        await page.mouse.wheel(0, 120);
        await page.waitForTimeout(16);
      }
      await page.waitForTimeout(800);
      const { profile: scrollProfile } = await client.send('Profiler.stop');
      writeFileSync(`${OUT}/${t.id}-scroll.cpuprofile`, JSON.stringify(scrollProfile));
      rec.scrollSummary = summarize(scrollProfile, { target: t.id, phase: 'scroll' });
    } else {
      await page.goto(t.url, { waitUntil: 'domcontentloaded', timeout: 120000 }).catch((e) => { rec.gotoError = String(e).slice(0, 200); });
      await page.waitForTimeout(15000);
      rec.load = await metrics(page);
      rec.challenge = await page.evaluate(() => ({
        title: document.title,
        readyState: document.readyState,
        cdn: !!document.querySelector('script[src*="rocket-loader"], script[src*="challenge-platform"]'),
      }));
    }
  } catch (e) {
    rec.error = String(e).slice(0, 400);
  }
  report.push(rec);
  console.log(`[${t.id}]`, JSON.stringify({
    ttfb: rec.load?.ttfb, fcp: rec.load?.fcp, lcp: rec.load?.lcp, cls: rec.load?.cls,
    load: rec.load?.load, busy: rec.loadSummary?.jsBusyMs, scrollBusy: rec.scrollSummary?.jsBusyMs,
    results: rec.search?.results, challenge: rec.challenge, error: rec.error,
  }));
  await context.close();
}

writeFileSync(`${OUT}/report.json`, JSON.stringify(report, null, 2));
await browser.close();
