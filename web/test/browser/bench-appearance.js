// Measures Settings → Appearance and the theme's start against other versions of
// the website, as docs/develop/website.md, "Speed" asks and as bench:sensors does:
// headless Chromium with the service's policy, the whole site as the app loads it
// (js/main.js), and the same pretend service for every version
// (appearance-service.js). Each figure is the median of three runs in alternating
// order.
//
//   npm run bench:appearance [-- <ref> …]     the versions to compare with
//                                             (default: v0.1.19-beta.1 and main)
//
// Each version is `git archive <ref> web`, unpacked in a temporary folder. It runs
// with Candela's own themes, and with Dracula, which needs the theme engine at the
// start. What it measures:
//
// - Cold load: a new browser profile opens the site on Settings → Appearance.
//   "First paint" and "load" are the browser's. "In" is the frame after the page's
//   content is in: the Appearance section of Settings in 0.1.19-beta.1, which had
//   no page of its own; the first theme drawn now. "All" is when every theme is
//   drawn.
// - Start: a new profile opens the site on an empty page, so without the page:
//   until the page is routed, and the theme shown if it needs the engine. The
//   modules and CSS loaded by then.
// - Opens: Appearance from the empty page, with the site loaded, as in the app:
//   the first time (the page loads its own modules then, counted under "loads")
//   and again. The heap after garbage collection and the DOM's size after that.

import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { missing, start, WEB } from './harness.js';
import { service, THEMES } from './appearance-service.js';

const refs = process.argv.slice(2);
if (!refs.length) refs.push('v0.1.19-beta.1', 'main');
const why = await missing();
if (why) {
  console.log(`Benchmark skipped: ${why}.`);
  process.exit(0);
}

// The app's own entry, and an empty page to open Appearance from, set before
// main.js starts (imports run in order): the website loads the page it opens on
// ahead, and would load Devices for an address it doesn't know yet.
const BOOT = `import './bench-blank.js';
import './js/main.js';
`;
const BLANK = `import { PAGES } from './js/core.js';
PAGES.blank = { title: 'Blank', mount() {} };
`;

/** The page's content: the Appearance section of Settings before, a theme drawn now. */
const IN = '#set-appearance, cd-appearance-settings .kit-theme-mini:not(.kit-theme-empty)';
const N = THEMES.length;

const CASES = [
  { name: 'Candela’s own themes', scheme: /** @type {const} */ ('light'), appearance: {} },
  { name: 'Dracula', scheme: /** @type {const} */ ('dark'), appearance: { mode: 'dark', dark: 'dracula' } },
];
const RUNS = 3;

/** What the rest of the site asks for at the start, the same for every version. */
const REST = {
  '/api/capture/status': {},
  '/api/profiles': {},
  '/api/layout': {},
  '/api/fans': { channels: [], sensors: [], presets: [] },
  '/api/lcds': [],
  '/api/pairing': {},
};

/**
 * In the page, before its scripts: notes when each thing first happens, and when
 * the frame after it is painted (`<name>Shown`).
 * @param {{ IN: string, N: number }} o
 */
function watch({ IN, N }) {
  performance.setResourceTimingBufferSize(5000);
  /** @type {Record<string, number>} */
  const marks = {};
  /** @type {any} */ (window).benchMarks = marks;
  // Once the frame is painted, ahead of tasks the page queued meanwhile: a timer
  // set in the same frame would also count the work those do.
  const painted = (/** @type {() => void} */ fn) => requestAnimationFrame(() => /** @type {any} */ (globalThis).scheduler.postTask(fn, { priority: 'user-blocking' }));
  /** @type {any} */ (window).benchPainted = painted;
  const mark = (/** @type {string} */ k) => {
    if (marks[k]) return;
    marks[k] = performance.now();
    painted(() => { marks[`${k}Shown`] = performance.now(); });
  };
  const drawn = () => document.querySelectorAll('cd-appearance-settings .kit-theme-mini:not(.kit-theme-empty)').length;
  new MutationObserver(() => {
    if (document.title.startsWith('Blank')) mark('routed');
    if (document.documentElement.style.getPropertyValue('--canvas')) mark('themed');
    if (document.querySelector(IN)) mark('in');
    if (document.querySelector('#set-appearance') || drawn() >= N) mark('all');
  }).observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
}

/** In the page: the browser's own figures, and the modules and CSS loaded so far (KB). */
function figures() {
  const nav = /** @type {PerformanceNavigationTiming} */ (performance.getEntriesByType('navigation')[0]);
  let js = 0;
  let css = 0;
  for (const e of /** @type {PerformanceResourceTiming[]} */ (performance.getEntriesByType('resource'))) {
    const path = new URL(e.name).pathname;
    if (path.endsWith('.js')) js += e.encodedBodySize;
    else if (path.endsWith('.css')) css += e.encodedBodySize;
  }
  return {
    paint: performance.getEntriesByName('first-contentful-paint')[0]?.startTime ?? NaN,
    load: nav.loadEventEnd,
    js: js / 1024,
    css: css / 1024,
    marks: /** @type {Record<string, number>} */ ({ .../** @type {any} */ (window).benchMarks }),
  };
}

/** A page for one run, with the pretend service. @param {Awaited<ReturnType<typeof start>>} h @param {typeof CASES[0]} c */
async function open(h, c) {
  const { api } = service({ appearance: c.appearance });
  const { page, context } = await h.page({ width: 1600, height: 1000, scheme: c.scheme, api: { ...REST, ...api } });
  await page.addInitScript(watch, { IN, N });
  return { page, context };
}

/** Waits until a mark's frame is there. @param {import('playwright-core').Page} page @param {string} name */
const shown = (page, name) => page.waitForFunction((k) => /** @type {any} */ (window).benchMarks?.[`${k}Shown`], name, { timeout: 20000 });
/** @param {import('playwright-core').Page} page @param {number} ms */
const settle = (page, ms) => page.evaluate((t) => new Promise((ok) => requestAnimationFrame(() => setTimeout(ok, t))), ms);

/**
 * Cold load: the site opened on Settings → Appearance.
 * @param {Awaited<ReturnType<typeof start>>} h @param {typeof CASES[0]} c
 */
async function cold(h, c) {
  const { page, context } = await open(h, c);
  await page.goto(`${h.url}/#/settings/appearance`);
  await shown(page, 'all');
  await settle(page, 300);
  const f = await page.evaluate(figures);
  await context.close();
  return { paint: f.paint, load: f.load, in: f.marks.inShown, all: f.marks.allShown };
}

/**
 * The start on an empty page, then Appearance opened from it twice.
 * @param {Awaited<ReturnType<typeof start>>} h @param {typeof CASES[0]} c
 */
async function opens(h, c) {
  const { page, context } = await open(h, c);
  const cdp = await context.newCDPSession(page);
  await cdp.send('Performance.enable');
  await page.goto(`${h.url}/#/blank`);
  await shown(page, 'routed');
  // A theme that needs the engine is shown well within this.
  await settle(page, 1000);
  const atStart = await page.evaluate(figures);
  const started = Math.max(atStart.marks.routedShown, atStart.marks.themedShown || 0);

  const appearance = () => page.evaluate(({ IN, N }) => new Promise((done) => {
    const t = performance.now();
    const painted = /** @type {any} */ (window).benchPainted;
    /** @type {{ in?: number, seen?: boolean }} */
    const r = {};
    const drawn = () => document.querySelectorAll('cd-appearance-settings .kit-theme-mini:not(.kit-theme-empty)').length;
    const seen = new MutationObserver(() => {
      if (!r.seen && document.querySelector(IN)) {
        r.seen = true;
        painted(() => { r.in = performance.now() - t; });
      }
      if (document.querySelector('#set-appearance') || drawn() >= N) {
        seen.disconnect();
        painted(() => done({ in: r.in ?? performance.now() - t, all: performance.now() - t }));
      }
    });
    seen.observe(document.body, { childList: true, subtree: true, attributes: true });
    location.hash = '#/settings/appearance';
  }), { IN, N });
  const blank = async () => {
    await page.evaluate(() => { location.hash = '#/blank'; });
    await page.waitForFunction(() => document.title.startsWith('Blank'));
    await settle(page, 300);
  };

  const first = /** @type {{ in: number, all: number }} */ (await appearance());
  await settle(page, 300);
  const loaded = await page.evaluate(figures);
  await blank();
  const again = /** @type {{ in: number, all: number }} */ (await appearance());
  await settle(page, 300);
  await cdp.send('HeapProfiler.collectGarbage');
  const m = Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((x) => [x.name, x.value]));
  await context.close();
  return {
    started,
    js: atStart.js,
    css: atStart.css,
    firstIn: first.in,
    firstAll: first.all,
    loads: loaded.js + loaded.css - atStart.js - atStart.css,
    againIn: again.in,
    againAll: again.all,
    heap: m.JSHeapUsedSize / 1e6,
    nodes: m.Nodes,
  };
}

/** @param {number[]} xs */
function median(xs) {
  const s = [...xs].sort((x, y) => x - y);
  return s[Math.floor(s.length / 2)];
}

const root = execFileSync('git', ['-C', WEB, 'rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim();
const dir = mkdtempSync(join(tmpdir(), 'candela-bench-'));
try {
  const files = { '/bench-boot.js': BOOT, '/bench-blank.js': BLANK };
  /** @type {{ name: string, h: Awaited<ReturnType<typeof start>> }[]} */
  const versions = [];
  for (const [i, ref] of refs.entries()) {
    const to = join(dir, String(i));
    mkdirSync(to);
    execFileSync('tar', ['-x', '-C', to], { input: execFileSync('git', ['-C', root, 'archive', '--format=tar', ref, 'web'], { maxBuffer: 1 << 28 }) });
    versions.push({ name: ref, h: await start({ root: join(to, 'web'), boot: '/bench-boot.js', files }) });
  }
  versions.push({ name: 'this tree', h: await start({ boot: '/bench-boot.js', files }) });
  try {
    for (const c of CASES) {
      /** @type {Record<string, { cold: Awaited<ReturnType<typeof cold>>, opens: Awaited<ReturnType<typeof opens>> }[]>} */
      const results = {};
      for (let i = 0; i < RUNS; i++) {
        // Alternating order: oldest first, then newest first, …
        const order = i % 2 ? [...versions].reverse() : versions;
        for (const v of order) (results[v.name] ||= []).push({ cold: await cold(v.h, c), opens: await opens(v.h, c) });
      }
      const ms = (/** @type {number} */ x) => (Number.isFinite(x) ? `${Math.round(x)} ms` : '–');
      const kb = (/** @type {number} */ x) => `${Math.round(x)} KB`;
      console.log(`\n### ${c.name}: cold load\n`);
      console.log('| Version | first paint | load | Appearance in | all drawn | start (empty page) | modules at start | CSS at start |');
      console.log('|---|---|---|---|---|---|---|---|');
      for (const v of versions) {
        const rs = results[v.name];
        const a = (/** @type {keyof typeof rs[0]['cold']} */ k) => median(rs.map((r) => r.cold[k]));
        const b = (/** @type {keyof typeof rs[0]['opens']} */ k) => median(rs.map((r) => r.opens[k]));
        console.log(`| ${v.name} | ${ms(a('paint'))} | ${ms(a('load'))} | ${ms(a('in'))} | ${ms(a('all'))} | ${ms(b('started'))} | ${kb(b('js'))} | ${kb(b('css'))} |`);
      }
      console.log(`\n### ${c.name}: opening Appearance from another page\n`);
      console.log('| Version | first time: in | all drawn | loads | again: in | all drawn | heap | DOM nodes |');
      console.log('|---|---|---|---|---|---|---|---|');
      for (const v of versions) {
        const rs = results[v.name];
        const b = (/** @type {keyof typeof rs[0]['opens']} */ k) => median(rs.map((r) => r.opens[k]));
        console.log(`| ${v.name} | ${ms(b('firstIn'))} | ${ms(b('firstAll'))} | ${kb(b('loads'))} | ${ms(b('againIn'))} | ${ms(b('againAll'))} | ${b('heap').toFixed(2)} MB | ${Math.round(b('nodes'))} |`);
      }
    }
  } finally {
    for (const v of versions) await v.h.close();
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
