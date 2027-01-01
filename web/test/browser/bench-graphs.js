// Measures what the kit's live drawings cost (js/kit/graph.js, sparkline.js,
// stat.js, device-art.js), as docs/develop/website.md, "Speed" asks and as
// bench:sensors measures the Sensors page: headless Chromium with the service's
// policy, Chrome's own counters per update (main-thread task, script, style,
// layout), the share of one core, and the heap after garbage collection. Each
// figure is the median of three runs.
//
//   npm run bench:graphs [-- <case>,<case>]     cases: dashboard, page, day, stats, hidden, art
//
// The website had no graphs before the kit, so there is nothing to compare
// with: the Sensors page's figures (bench:sensors, about 9 ms per poll at 87
// readings) put these in proportion. The cases:
//
// - a dashboard graph: 3 readings of 10 minutes, a value a second;
// - a page of graphs: 8 graphs of 4 readings of an hour each;
// - a day: 8 readings of 24 hours at a value a second (691,200 values) in one
//   graph, live, and zooming into it;
// - 24 big numbers with a sparkline each;
// - the same page of graphs scrolled out of view (it should cost nothing);
// - device drawings: a keyboard and six fans with live LEDs at 30 frames a second.
//
// Each update adds a value to every reading, once a second (the drawings take
// a frame 30 times a second), as the service's readings arrive.

import { missing, start } from './harness.js';

const why = await missing();
if (why) {
  console.log(`Benchmark skipped: ${why}.`);
  process.exit(0);
}

const BOOT = `import { html, render } from '/js/base/lit.js';
import '/js/kit/index.js';
import { Series } from '/js/lib/series.js';
import { genericDrawing } from '/js/lib/drawing.js';

const SECOND = 1000, MINUTE = 60 * SECOND, HOUR = 60 * MINUTE;
const which = new URLSearchParams(location.search).get('case');
const root = document.createElement('main');
document.body.append(root);

/** A believable reading, the same for the same seed. */
function wave(seed) {
  return (k) => 50 + 12 * Math.sin(k / 37 + seed) + 5 * Math.sin(k / 7 + seed * 3) + 2 * Math.sin(k * 1.7 + seed);
}

/** n readings of m values a second, ending now. */
function readings(n, m, label) {
  const end = Math.floor(Date.now() / SECOND) * SECOND;
  return Array.from({ length: n }, (_, i) => {
    const f = wave(i + 1);
    const s = new Series(m);
    for (let k = 0; k < m; k++) s.add(f(k), end - (m - 1 - k) * SECOND);
    s.version++;
    return { key: label + i, label: label + ' ' + (i + 1), unit: '°C', data: s, f, k: m };
  });
}

/** Adds a value to each reading: one update, as a poll brings them. */
function step(list) {
  const t = Date.now();
  for (const r of list) r.data.push(r.f(r.k++), t);
}

let update = () => {};
let rate = SECOND;
if (which === 'dashboard') {
  const rs = readings(3, 600, 'Reading');
  render(html\`<cd-card><cd-graph label="Dashboard" stats .span=\${10 * MINUTE} .series=\${rs}></cd-graph></cd-card>\`, root);
  update = () => step(rs);
} else if (which === 'page' || which === 'hidden') {
  const graphs = Array.from({ length: 8 }, (_, g) => readings(4, 3600, 'G' + g));
  render(html\`\${which === 'hidden' ? html\`<p>The graphs are under this, out of view.</p><div class="bench-spacer"></div>\` : ''}
    <cd-grid min="560px">\${graphs.map((rs, g) => html\`<cd-card><cd-graph label=\${'Graph ' + (g + 1)} rows="2" .span=\${HOUR} .series=\${rs}></cd-graph></cd-card>\`)}</cd-grid>\`, root);
  if (which === 'hidden') root.querySelector('.bench-spacer').style.setProperty('height', '4000px');
  update = () => { for (const rs of graphs) step(rs); };
} else if (which === 'day') {
  const rs = readings(8, 86400, 'Day');
  render(html\`<cd-card><cd-graph label="A day" rows="4" stats .span=\${24 * HOUR} .series=\${rs}></cd-graph></cd-card>\`, root);
  update = () => step(rs);
  window.zoom = (key) => {
    const plot = root.querySelector('.kit-graph-plot');
    plot.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
  };
} else if (which === 'stats') {
  const rs = readings(24, 120, 'Stat');
  const draw = () => render(html\`<cd-grid min="150px" gap="s">\${rs.map((r) => html\`<cd-card><cd-stat label=\${r.label} kind="temperature" unit="°C"
    .value=\${r.data.last} .trend=\${r.data} .span=\${2 * MINUTE}></cd-stat></cd-card>\`)}</cd-grid>\`, root);
  draw();
  update = () => { step(rs); draw(); };
} else if (which === 'art') {
  rate = SECOND / 30;
  const map = Array.from({ length: 22 * 6 }, (_, i) => i < 104 ? i : null);
  const keyboard = genericDrawing({ info: { kind: 'keyboard' }, zones: [{ name: 'Keys', led_count: 104, layout: { type: 'matrix', width: 22, height: 6, map } }] }, { driverLeds: 104 });
  const fan = genericDrawing({ info: { kind: 'fan' }, zones: [{ name: 'Fan', led_count: 16, layout: { type: 'ring' } }] }, { driverLeds: 16 });
  const count = 104 + 6 * 16;
  const watchers = new Set();
  const feed = { frame: new Uint8Array(5 + 3 * count), watch(fn) { watchers.add(fn); return () => watchers.delete(fn); } };
  let k = 0;
  update = () => {
    const f = new Uint8Array(5 + 3 * count);
    f[0] = 1;
    for (let i = 0; i < count; i++) {
      const h = (i * 7 + k * 5) % 360;
      f[5 + 3 * i] = 128 + 127 * Math.sin(h / 57.3);
      f[6 + 3 * i] = 128 + 127 * Math.sin(h / 57.3 + 2.1);
      f[7 + 3 * i] = 128 + 127 * Math.sin(h / 57.3 + 4.2);
    }
    k++;
    feed.frame = f;
    for (const fn of watchers) fn();
  };
  render(html\`<cd-grid min="300px">
    <cd-card><cd-device-art label="Keyboard" .drawing=\${keyboard} .feed=\${feed} .start=\${0}></cd-device-art></cd-card>
    \${[0, 1, 2, 3, 4, 5].map((i) => html\`<cd-card><cd-device-art label=\${'Fan ' + (i + 1)} .drawing=\${fan} .feed=\${feed} .start=\${104 + 16 * i}></cd-device-art></cd-card>\`)}
  </cd-grid>\`, root);
}
window.updates = 0;
setInterval(() => { update(); window.updates++; }, rate);
requestAnimationFrame(() => setTimeout(() => { window.benchReady = true; }, 300));
`;

const CASES = [
  { name: 'dashboard', what: 'a dashboard graph: 3 readings × 600 values', updates: 8 },
  { name: 'page', what: 'a page of graphs: 8 graphs × 4 readings × 3,600 values', updates: 8 },
  { name: 'day', what: 'a day: 8 readings × 86,400 values in one graph', updates: 8, zoom: true },
  { name: 'stats', what: '24 big numbers with a sparkline of 120 values each', updates: 8 },
  { name: 'hidden', what: 'the page of graphs, out of view', updates: 8 },
  { name: 'art', what: 'device drawings: a keyboard (104 LEDs) and 6 fans (16 LEDs), 30 frames a second', updates: 90 },
];
const RUNS = 3;
const only = process.argv[2] ? process.argv[2].split(',') : null;

/**
 * One run of a case: opens it, lets it warm up, and measures `updates` updates.
 * @param {Awaited<ReturnType<typeof start>>} h
 * @param {{ name: string, updates: number, zoom?: boolean }} c
 */
async function run(h, c) {
  // The drawings as people see them: no "less motion" (the tests' pages ask for it).
  const context = await h.browser.newContext({ viewport: { width: 1600, height: 1000 }, colorScheme: 'light' });
  const page = await context.newPage();
  /** @type {string[]} */
  const problems = [];
  page.on('pageerror', (e) => problems.push(e.message));
  page.on('console', (m) => { if (m.type() === 'error') problems.push(m.text()); });
  const cdp = await context.newCDPSession(page);
  await cdp.send('Performance.enable');
  const metrics = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
  const updates = async (/** @type {number} */ n) => {
    const from = await page.evaluate(() => /** @type {any} */ (window).updates);
    await page.waitForFunction((k) => /** @type {any} */ (window).updates >= k, from + n, { timeout: 60000, polling: 50 });
    await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => setTimeout(ok))));
    return (await page.evaluate(() => /** @type {any} */ (window).updates)) - from;
  };

  const t = Date.now();
  await page.goto(`${h.url}/?case=${c.name}`);
  await page.waitForFunction(() => /** @type {any} */ (window).benchReady === true, undefined, { timeout: 60000 });
  const shown = Date.now() - t;
  await updates(c.name === 'art' ? 15 : 2);

  await cdp.send('HeapProfiler.collectGarbage');
  const a = await metrics();
  const t0 = Date.now();
  const n = await updates(c.updates);
  const b = await metrics();
  const wall = Date.now() - t0;
  const per = (/** @type {string} */ k) => ((b[k] - a[k]) * 1000) / n;

  let zoom = NaN;
  if (c.zoom) {
    // Zooming in and out by keyboard, a frame each: main-thread time per step.
    const z0 = await metrics();
    const steps = 8;
    for (let i = 0; i < steps; i++) {
      await page.evaluate((key) => {
        /** @type {any} */ (window).zoom(key);
        return new Promise((ok) => requestAnimationFrame(() => setTimeout(ok)));
      }, i < steps / 2 ? '+' : '-');
    }
    const z1 = await metrics();
    zoom = ((z1.TaskDuration - z0.TaskDuration) * 1000) / steps;
  }

  await cdp.send('HeapProfiler.collectGarbage');
  const after = await metrics();
  const out = {
    update: per('TaskDuration'),
    script: per('ScriptDuration'),
    style: per('RecalcStyleDuration'),
    layout: per('LayoutDuration'),
    cpu: ((b.TaskDuration - a.TaskDuration) * 1000 * 100) / wall,
    heap: after.JSHeapUsedSize / 1e6,
    nodes: after.Nodes,
    shown,
    zoom,
  };
  await context.close();
  if (problems.length) throw new Error(`${c.name}: ${problems.join('; ')}`);
  return out;
}

/** @param {number[]} xs */
function median(xs) {
  const s = [...xs].sort((x, y) => x - y);
  return s[Math.floor(s.length / 2)];
}

const h = await start({ boot: '/bench-boot.js', files: { '/bench-boot.js': BOOT } });
try {
  console.log('\n### The kit’s graphs and drawings\n');
  console.log('| Case | ms per update | script | style | layout | CPU (one core) | heap | DOM nodes | shown | zoom step |');
  console.log('|---|---|---|---|---|---|---|---|---|---|');
  for (const c of CASES.filter((x) => !only || only.includes(x.name))) {
    /** @type {Awaited<ReturnType<typeof run>>[]} */
    const rs = [];
    for (let i = 0; i < RUNS; i++) rs.push(await run(h, c));
    const m = (/** @type {keyof typeof rs[0]} */ k) => median(rs.map((r) => r[k]));
    console.log(`| ${c.what} | ${m('update').toFixed(2)} | ${m('script').toFixed(2)} | ${m('style').toFixed(2)} | ${m('layout').toFixed(2)} | `
      + `${m('cpu').toFixed(2)} % | ${m('heap').toFixed(2)} MB | ${Math.round(m('nodes'))} | ${Math.round(m('shown'))} ms | ${c.zoom ? `${m('zoom').toFixed(2)} ms` : '–'} |`);
  }
} finally {
  await h.close();
}
