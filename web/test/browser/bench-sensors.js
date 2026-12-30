// Measures the Monitor page (once Sensors) against another version of the website, as the
// research did (docs/research/ui-library.md, sections 4 and 8): Chrome's own
// counters per poll (main-thread task, script, style, layout), the share of one
// core, the heap after garbage collection, the DOM's size, when the rows first
// show after loading, how long the page takes to open once every module is
// loaded (as in the app, whose main.js loads them all at the start), and
// filtering; at 87 readings and one poll a second, and at 400 readings and ten.
// Each figure is the median of three runs in alternating order.
//
//   npm run bench:sensors [-- <ref>]     ref: the version to compare with (default: HEAD)
//
// The other version is `git archive <ref> web`, unpacked in a temporary folder.
// Both are served with the service's policy, an entry that opens only the
// Sensors page, and the same fake readings by part (fixtures.js, partsAnswer)
// with every part's card open.

import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { missing, start, WEB } from './harness.js';
import { partsAnswer } from './fixtures.js';

const ref = process.argv[2] || 'HEAD';
const why = await missing();
if (why) {
  console.log(`Benchmark skipped: ${why}.`);
  process.exit(0);
}

const BOOT = `import { PAGES, route } from '/js/core.js';
import '/js/pages/sensors.js';
// An empty page to open Sensors from.
PAGES.blank = { title: 'Blank', mount() {} };
window.addEventListener('hashchange', () => route());
route(false);
`;

const CASES = [
  { name: '87 readings, one poll a second', size: 87, hz: 1, polls: 15 },
  { name: '400 readings, ten polls a second', size: 400, hz: 10, polls: 100, filter: true },
];
const RUNS = 3;

/**
 * One run: opens the page, lets it warm up, and measures `polls` polls.
 * @param {Awaited<ReturnType<typeof start>>} h
 * @param {{ size: number, hz: number, polls: number, filter?: boolean }} c
 */
async function run(h, c) {
  let tick = 0;
  let asked = 0;
  // Every part's card open, so all readings are rows (the page folds them at first).
  const opened = [...new Set(partsAnswer(c.size, 0).readings.map((r) => `part:${r.part.key}`))];
  const { page, context } = await h.page({
    width: 1600,
    height: 1000,
    stored: { 'sensors.opened': opened },
    api: {
      '/api/sensors': () => { asked++; return partsAnswer(c.size, tick++); },
      '/api/quick': { sensors: [] },
      '/api/fans': { channels: [] },
      '/api/alerts': { alerts: [], log: [], limits: { alerts: 32 } },
      '/api/history/readings': { readings: [], max_logged: 512, max_asked: 32 },
      '/api/history': { from: 0, to: 0, step_s: 1, source: 'seconds', t: [], readings: [], latest_ms: null },
    },
  });
  // Ten polls a second: the pages' poll waits 1000 ms between answers.
  if (c.hz !== 1) {
    await page.addInitScript((ms) => {
      const later = window.setTimeout;
      // @ts-ignore: the same function, with one delay changed
      window.setTimeout = (fn, delay, ...rest) => later(fn, delay === 1000 ? ms : delay, ...rest);
    }, 1000 / c.hz);
  }
  const cdp = await context.newCDPSession(page);
  await cdp.send('Performance.enable');
  const metrics = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
  const polls = async (/** @type {number} */ n) => {
    const until = asked + n;
    while (asked < until) await page.waitForTimeout(20);
    await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => setTimeout(ok))));
  };

  const enough = Math.min(c.size, 60);
  await page.goto(`${h.url}/#/sensors`);
  await page.waitForFunction((n) => document.querySelectorAll('tbody tr').length >= n, enough);
  const shown = await page.evaluate(() => performance.now());

  // Opening the page from an empty one, every module loaded: until the frame
  // after the first rows are in.
  await page.goto(`${h.url}/#/blank`);
  await page.waitForFunction(() => document.title.startsWith('Blank'));
  await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => setTimeout(ok, 100))));
  const opens = await page.evaluate((n) => new Promise((done) => {
    const t = performance.now();
    const seen = new MutationObserver(() => {
      if (document.querySelectorAll('tbody tr').length < n) return;
      seen.disconnect();
      requestAnimationFrame(() => setTimeout(() => done(performance.now() - t)));
    });
    seen.observe(document.body, { childList: true, subtree: true });
    location.hash = '#/sensors';
  }), enough);
  await polls(5 * c.hz);

  await cdp.send('HeapProfiler.collectGarbage');
  const a = await metrics();
  const from = asked;
  const t0 = Date.now();
  await polls(c.polls);
  const b = await metrics();
  const n = asked - from;
  const wall = Date.now() - t0;
  const per = (/** @type {string} */ k) => ((b[k] - a[k]) * 1000) / n;

  let filter = NaN;
  if (c.filter) {
    /** @type {number[]} */
    const times = [];
    for (let i = 0; i < 5; i++) {
      times.push(await page.evaluate(async () => {
        const input = /** @type {HTMLInputElement} */ (document.querySelector('input[type="search"]'));
        const frame = () => new Promise((ok) => requestAnimationFrame(() => setTimeout(ok)));
        const t = performance.now();
        input.value = 'core';
        input.dispatchEvent(new Event('input', { bubbles: true }));
        await frame();
        input.value = '';
        input.dispatchEvent(new Event('input', { bubbles: true }));
        await frame();
        return performance.now() - t;
      }));
    }
    filter = median(times);
  }

  await cdp.send('HeapProfiler.collectGarbage');
  const after = await metrics();
  const out = {
    poll: per('TaskDuration'),
    script: per('ScriptDuration'),
    style: per('RecalcStyleDuration'),
    layout: per('LayoutDuration'),
    cpu: ((b.TaskDuration - a.TaskDuration) * 1000 * 100) / wall,
    heap: after.JSHeapUsedSize / 1e6,
    nodes: after.Nodes,
    shown,
    opens,
    filter,
  };
  await context.close();
  return out;
}

/** @param {number[]} xs */
function median(xs) {
  const s = [...xs].sort((x, y) => x - y);
  return s[Math.floor(s.length / 2)];
}

const root = execFileSync('git', ['-C', WEB, 'rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim();
const dir = mkdtempSync(join(tmpdir(), 'candela-bench-'));
try {
  execFileSync('tar', ['-x', '-C', dir], { input: execFileSync('git', ['-C', root, 'archive', '--format=tar', ref, 'web'], { maxBuffer: 1 << 28 }) });
  const files = { '/bench-boot.js': BOOT };
  const versions = [
    { name: `${ref} (before)`, h: await start({ root: join(dir, 'web'), boot: '/bench-boot.js', files }) },
    { name: 'this tree', h: await start({ boot: '/bench-boot.js', files }) },
  ];
  try {
    for (const c of CASES) {
      /** @type {Record<string, Awaited<ReturnType<typeof run>>[]>} */
      const results = {};
      for (let i = 0; i < RUNS; i++) {
        // Alternating order: before, now; now, before; …
        const order = i % 2 ? [...versions].reverse() : versions;
        for (const v of order) (results[v.name] ||= []).push(await run(v.h, c));
      }
      console.log(`\n### Sensors, ${c.name}\n`);
      console.log('| Version | ms per poll | script | style | layout | CPU | heap | DOM nodes | rows shown | opens | filter |');
      console.log('|---|---|---|---|---|---|---|---|---|---|---|');
      for (const v of versions) {
        const rs = results[v.name];
        const m = (/** @type {keyof typeof rs[0]} */ k) => median(rs.map((r) => r[k]));
        console.log(`| ${v.name} | ${m('poll').toFixed(2)} | ${m('script').toFixed(2)} | ${m('style').toFixed(2)} | ${m('layout').toFixed(2)} | `
          + `${m('cpu').toFixed(2)} % | ${m('heap').toFixed(2)} MB | ${Math.round(m('nodes'))} | ${Math.round(m('shown'))} ms | ${Math.round(m('opens'))} ms | ${c.filter ? `${Math.round(m('filter'))} ms` : '–'} |`);
      }
    }
  } finally {
    for (const v of versions) await v.h.close();
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
