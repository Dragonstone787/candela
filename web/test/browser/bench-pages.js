// Measures what every page of the website costs while it is only watched, whether
// anything grows over time, and how fast a page is there: headless Chromium
// against a running Candela with demo devices (docs/research/ui-performance.md).
//
//   candela --demo --no-hid --open-local-api --web-dir web --bind 127.0.0.1:7871 …
//   npm run bench:pages -- --url=http://127.0.0.1:7871 [part …] [options]
//
// Parts (default: watch):
//   watch    per page: what the page does in a second while nobody touches it.
//            Two looks at each page: one counts (DOM writes, canvases drawn,
//            requests, live messages, styles, layouts, and the frames the browser
//            drew: what a graphics card has to do), one takes the time (main
//            thread, and the browser's processes together) without the counters
//   hidden   the same counts with the window hidden, after the live connection
//            has closed (15 s): everything should be 0
//   grow     one page kept open: heap, DOM nodes and listeners after opening and
//            after --minutes (5)
//   walk     all pages one after the other, --rounds (10) times: heap, nodes,
//            listeners and timers after each round
//   open     the start on each page, cold and warm, and going to it from another
//            page, the first time and again: when it holds 95 % of the elements it
//            ends up with, the script's time, requests and bytes
//
// Options:
//   --url=[name=]address[,…]  one or more services; with two or more, every
//                             measurement alternates between them (before, after)
//   --only=home,devices       pages by the names in PAGES below
//   --runs=3 --seconds=15     how often and how long each page is watched
//   --throttle=4              the processor slowed down (a slow phone)
//   --width=1440 --height=900 the window
//   --who                     watch, hidden: also which elements are written to
//   --json=<file>             everything measured, for later comparison
//
// Every figure is the median of the runs, with the lowest and highest behind it.
// The machine's other work changes the times, never the counts.

import { writeFileSync } from 'node:fs';
import { findChromium, findPlaywright, missing } from './harness.js';

const args = process.argv.slice(2);
const opt = (/** @type {string} */ name, /** @type {string} */ other) => args.find((a) => a.startsWith(`--${name}=`))?.slice(name.length + 3) ?? other;
const parts = args.filter((a) => !a.startsWith('--'));
if (!parts.length) parts.push('watch');
const RUNS = Number(opt('runs', '3'));
const SECONDS = Number(opt('seconds', '15'));
const THROTTLE = Number(opt('throttle', '1'));
const WHO = args.includes('--who');
const VIEW = { width: Number(opt('width', '1440')), height: Number(opt('height', '900')) };

const why = await missing();
if (why) {
  console.log(`Benchmark skipped: ${why}.`);
  process.exit(0);
}

/** The services to measure, by name. */
const SITES = opt('url', 'http://127.0.0.1:7733').split(',').map((s) => {
  const m = /^([\w.-]+)=(http.*)$/.exec(s);
  return { name: m ? m[1] : 'now', url: (m ? m[2] : s).replace(/\/$/, '') };
});

/** Every page, and the views under one that show other live things. */
const PAGES = [
  { name: 'home', hash: '#/home' },
  { name: 'devices', hash: '#/devices' },
  { name: 'device', hash: '#/devices/virtual:hub' },
  { name: 'keys', hash: '#/devices/virtual:keyboard' },
  { name: 'screen', hash: '#/devices/virtual:aio/screen' },
  { name: 'lighting', hash: '#/lighting' },
  { name: 'layout', hash: '#/lighting/layout' },
  { name: 'cooling', hash: '#/cooling' },
  { name: 'audio', hash: '#/audio' },
  { name: 'keyboard', hash: '#/keyboard' },
  { name: 'performance', hash: '#/performance' },
  { name: 'monitor', hash: '#/monitor' },
  { name: 'alerts', hash: '#/monitor/alerts' },
  { name: 'osd', hash: '#/osd' },
  { name: 'games', hash: '#/games' },
  { name: 'profiles', hash: '#/profiles' },
  { name: 'modules', hash: '#/modules' },
  { name: 'settings', hash: '#/settings' },
].filter((p) => !opt('only', '') || opt('only', '').split(',').includes(p.name));

const sleep = (/** @type {number} */ ms) => new Promise((ok) => setTimeout(ok, ms));
/** @param {number[]} xs */
const median = (xs) => [...xs].sort((a, b) => a - b)[Math.floor((xs.length - 1) / 2)];
/** @param {number} x */
const short = (x) => (Math.abs(x) >= 100 ? x.toFixed(0) : Math.abs(x) >= 10 ? x.toFixed(1) : x.toFixed(2)).replace(/\.?0+$/, (z) => (z.startsWith('.') ? '' : z));
/** Median (lowest–highest). @param {number[]} xs */
const spread = (xs) => (xs.length < 2 || Math.min(...xs) === Math.max(...xs) ? short(median(xs)) : `${short(median(xs))} (${short(Math.min(...xs))}–${short(Math.max(...xs))})`);

const pw = await findPlaywright();
/** Everything measured, by part, page, site. @type {Record<string, any>} */
const all = {};

/**
 * In the page, before its scripts: counts what the page does. `bench.take()` gives
 * the counts since the last time; `bench.hide()` makes the page believe that its
 * window is hidden.
 */
function counters() {
  const zero = () => ({ writes: 0, attributes: 0, texts: 0, children: 0, drawn: 0, frames: 0, requests: 0, messages: 0, bytes: 0, timeouts: 0, intervals: 0 });
  let n = zero();
  /** What was written to, by element. @type {Map<string, number>} */
  let who = new Map();
  const name = (/** @type {Node} */ node) => {
    let el = node instanceof Element ? node : node.parentElement;
    const out = [];
    for (let i = 0; el && i < 4; i++, el = el.parentElement) {
      out.unshift(el.localName + (typeof el.className === 'string' && el.className ? `.${el.className.trim().split(/\s+/).slice(0, 2).join('.')}` : ''));
      if (el.id) { out[0] = `#${el.id}`; break; }
    }
    return out.join(' > ');
  };
  new MutationObserver((records) => {
    for (const r of records) {
      n.writes++;
      if (r.type === 'attributes') n.attributes++;
      else if (r.type === 'characterData') n.texts++;
      else n.children++;
      const k = `${name(r.target)} ${r.type === 'attributes' ? `[${r.attributeName}]` : r.type === 'characterData' ? 'text' : 'children'}`;
      who.set(k, (who.get(k) ?? 0) + 1);
    }
  }).observe(document, { subtree: true, childList: true, attributes: true, characterData: true });

  // A canvas counts once a frame, however much is drawn on it.
  /** @type {Set<HTMLCanvasElement | OffscreenCanvas>} */
  const touched = new Set();
  let ending = false;
  const drew = (/** @type {any} */ canvas) => {
    if (!touched.has(canvas)) {
      touched.add(canvas);
      n.drawn++;
      const k = `${canvas instanceof HTMLCanvasElement ? name(canvas) : 'offscreen'} drawn`;
      who.set(k, (who.get(k) ?? 0) + 1);
    }
    if (!ending) { ending = true; setTimeout0(() => { ending = false; touched.clear(); }, 0); }
  };
  const setTimeout0 = window.setTimeout.bind(window);
  const setInterval0 = window.setInterval.bind(window);
  for (const [proto, names] of /** @type {[any, string[]][]} */ ([
    [CanvasRenderingContext2D.prototype, ['fillRect', 'clearRect', 'strokeRect', 'fill', 'stroke', 'drawImage', 'putImageData', 'fillText']],
    [ImageBitmapRenderingContext.prototype, ['transferFromImageBitmap']],
  ])) {
    for (const f of names) {
      const was = proto[f];
      proto[f] = function draw(/** @type {any[]} */ ...a) { drew(this.canvas); return was.apply(this, a); };
    }
  }
  const raf = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (fn) => raf((t) => { n.frames++; fn(t); });
  /** Timers on: intervals, by number. @type {Set<number>} */
  const intervals = new Set();
  window.setTimeout = /** @type {any} */ ((/** @type {any} */ fn, /** @type {number} */ ms, /** @type {any[]} */ ...a) => setTimeout0(typeof fn === 'function' ? () => { n.timeouts++; fn(...a); } : fn, ms));
  window.setInterval = /** @type {any} */ ((/** @type {any} */ fn, /** @type {number} */ ms, /** @type {any[]} */ ...a) => {
    const id = setInterval0(() => { n.intervals++; fn(...a); }, ms);
    intervals.add(id);
    return id;
  });
  const clear0 = window.clearInterval.bind(window);
  const clearT0 = window.clearTimeout.bind(window);
  window.clearInterval = (id) => { intervals.delete(/** @type {number} */ (id)); clear0(id); };
  window.clearTimeout = (id) => { intervals.delete(/** @type {number} */ (id)); clearT0(id); };
  const fetch0 = window.fetch.bind(window);
  window.fetch = (...a) => {
    n.requests++;
    const k = `asks ${String(a[1]?.method ?? 'GET')} ${new URL(String(/** @type {any} */ (a[0]).url ?? a[0]), location.href).pathname}`;
    who.set(k, (who.get(k) ?? 0) + 1);
    return fetch0(...a);
  };
  const WS = window.WebSocket;
  window.WebSocket = class extends WS {
    constructor(/** @type {string} */ url, /** @type {any} */ protocols) {
      super(url, protocols);
      this.addEventListener('message', (e) => {
        n.messages++;
        n.bytes += typeof e.data === 'string' ? e.data.length : e.data.byteLength;
        const k = `hears ${typeof e.data === 'string' ? JSON.parse(e.data).type : `frame ${new Uint8Array(e.data)[0]}`}`;
        who.set(k, (who.get(k) ?? 0) + 1);
      });
    }
  };
  let hidden = false;
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => (hidden ? 'hidden' : 'visible') });
  /** @type {any} */ (window).bench = {
    take() {
      const out = { ...n, on: intervals.size, who: [...who].sort((a, b) => b[1] - a[1]).slice(0, 25) };
      n = zero();
      who = new Map();
      return out;
    },
    hide(/** @type {boolean} */ v) { hidden = v; document.dispatchEvent(new Event('visibilitychange')); },
  };
}

/** A browser of its own, its page on `hash`, and what to measure it with. @param {{ url: string }} site @param {string} hash @param {{ count?: boolean }} [o] */
async function visit(site, hash, { count = false } = {}) {
  const browser = await /** @type {any} */ (pw).chromium.launch({ executablePath: findChromium() ?? undefined, args: ['--disable-gpu', '--force-color-profile=srgb', '--js-flags=--expose-gc'] });
  const context = await browser.newContext({ viewport: VIEW, colorScheme: 'dark' });
  const page = await context.newPage();
  /** @type {string[]} */
  const problems = [];
  page.on('pageerror', (/** @type {Error} */ e) => problems.push(e.message));
  if (count) await page.addInitScript(counters);
  const cdp = await context.newCDPSession(page);
  const whole = await browser.newBrowserCDPSession();
  await cdp.send('Performance.enable');
  if (THROTTLE > 1) await cdp.send('Emulation.setCPUThrottlingRate', { rate: THROTTLE });
  await page.goto(`${site.url}/${hash}`);
  await page.waitForSelector('#main > *', { timeout: 30000 });
  return {
    browser, page, cdp, problems,
    /** Chrome's own counters, in ms where they are times. */
    async metrics() {
      const m = Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((/** @type {any} */ x) => [x.name, x.value]));
      const { processInfo } = await whole.send('SystemInfo.getProcessInfo');
      const cpu = (/** @type {(type: string) => boolean} */ which) => processInfo.filter((/** @type {any} */ p) => which(p.type)).reduce((/** @type {number} */ s, /** @type {any} */ p) => s + p.cpuTime, 0) * 1000;
      return {
        at: m.Timestamp * 1000, task: m.TaskDuration * 1000, script: m.ScriptDuration * 1000, style: m.RecalcStyleDuration * 1000, layout: m.LayoutDuration * 1000,
        layouts: m.LayoutCount, styles: m.RecalcStyleCount, heap: m.JSHeapUsedSize / 1e6, nodes: m.Nodes, listeners: m.JSEventListeners,
        cpu: cpu(() => true), renderer: cpu((t) => t === 'renderer'),
      };
    },
    /** The heap after garbage collection, and what is on the page. */
    async size() {
      for (let i = 0; i < 3; i++) { await cdp.send('HeapProfiler.collectGarbage'); await sleep(100); }
      const { heap, nodes, listeners } = await this.metrics();
      return { heap, nodes, listeners };
    },
    close: () => browser.close(),
  };
}

/** Keeps one run's figures. @param {string} part @param {string} page @param {string} site @param {Record<string, any>} got */
function keep(part, page, site, got) {
  const at = ((((all[part] ??= {})[page] ??= {})[site] ??= {}));
  for (const [k, v] of Object.entries(got)) (at[k] ??= []).push(v);
}

/** A table of a part's figures: a line for each page and site. @param {string} part @param {[string, string][]} columns  figure and heading */
function table(part, columns) {
  console.log(`| Page |${SITES.length > 1 ? ' Site |' : ''} ${columns.map((c) => c[1]).join(' | ')} |`);
  console.log(`|---|${SITES.length > 1 ? '---|' : ''}${columns.map(() => '---:|').join('')}`);
  for (const [page, sites] of Object.entries(all[part] ?? {})) {
    for (const [site, got] of Object.entries(sites)) {
      console.log(`| ${page} |${SITES.length > 1 ? ` ${site} |` : ''} ${columns.map(([k]) => (got[k] ? spread(got[k]) : '–')).join(' | ')} |`);
    }
  }
  console.log('');
}

/** What was written to and asked for most, per second. @param {string} part */
function whoTable(part) {
  if (!WHO) return;
  for (const [page, sites] of Object.entries(all[part] ?? {})) {
    for (const [site, got] of Object.entries(sites)) {
      console.log(`${page} (${site}), a second:`);
      for (const [k, v] of got.who?.[0] ?? []) console.log(`  ${short(v / SECONDS)}  ${k}`);
    }
  }
  console.log('');
}

/** Runs `fn` for every page and site, `RUNS` times, the sites taking turns. @param {(site: typeof SITES[0], page: typeof PAGES[0], run: number) => Promise<void>} fn @param {number} [runs] */
async function rounds(fn, runs = RUNS) {
  for (const p of PAGES) {
    for (let run = 0; run < runs; run++) {
      for (const site of run % 2 ? [...SITES].reverse() : SITES) await fn(site, p, run);
    }
    process.stderr.write(`${p.name} `);
  }
  process.stderr.write('\n');
}

/** How long a page gets to settle after it opened, in ms. */
const SETTLE = 4000;
/** How long an opening is looked at. */
const OPENING = 2500;

/** The frames the browser drew in `TRACED` seconds, a second. @param {Awaited<ReturnType<typeof visit>>} v */
async function framesOf(v) {
  await v.browser.startTracing(v.page, { categories: ['cc'] });
  await sleep(TRACED * 1000);
  const { traceEvents } = JSON.parse((await v.browser.stopTracing()).toString());
  return traceEvents.filter((/** @type {any} */ e) => e.name === 'ProxyImpl::ScheduledActionDraw' && e.ph !== 'E').length / TRACED;
}
const TRACED = 5;

/** Counts for `SECONDS`, a second. @param {Awaited<ReturnType<typeof visit>>} v */
async function countFor(v) {
  const shown = await framesOf(v);
  await v.page.evaluate(() => /** @type {any} */ (window).bench.take());
  const a = await v.metrics();
  await sleep(SECONDS * 1000);
  const b = await v.metrics();
  const n = await v.page.evaluate(() => /** @type {any} */ (window).bench.take());
  const s = (b.at - a.at) / 1000;
  /** @type {Record<string, any>} */
  const out = { shown, layouts: (b.layouts - a.layouts) / s, styles: (b.styles - a.styles) / s, on: n.on, who: n.who };
  for (const k of Object.keys(n)) if (k !== 'who' && k !== 'on') out[k] = n[k] / s;
  return out;
}

if (parts.includes('watch')) {
  await rounds(async (site, p, run) => {
    if (run < Math.min(2, RUNS)) {
      const v = await visit(site, p.hash, { count: true });
      try {
        await sleep(SETTLE);
        keep('watch', p.name, site.name, await countFor(v));
      } finally { await v.close(); }
    }
    const v = await visit(site, p.hash);
    try {
      await sleep(SETTLE);
      const a = await v.metrics();
      await sleep(SECONDS * 1000);
      const b = await v.metrics();
      const s = (b.at - a.at) / 1000;
      /** @type {Record<string, any>} */
      const out = {};
      for (const k of /** @type {const} */ (['task', 'script', 'style', 'layout', 'cpu', 'renderer'])) out[`${k}Ms`] = (b[k] - a[k]) / s;
      if (v.problems.length) throw new Error(`${p.name}: ${v.problems.join('; ')}`);
      keep('watch', p.name, site.name, out);
    } finally { await v.close(); }
  });
  console.log(`\n### Watched, a second (${RUNS} runs of ${SECONDS} s${THROTTLE > 1 ? `, processor ${THROTTLE}× slower` : ''}, ${VIEW.width} × ${VIEW.height})\n`);
  table('watch', [['shown', 'frames drawn'], ['frames', 'frame callbacks'], ['drawn', 'canvases drawn'], ['writes', 'DOM writes'], ['styles', 'styles'], ['layouts', 'layouts'], ['requests', 'requests'], ['messages', 'live messages'],
    ['taskMs', 'main thread, ms'], ['scriptMs', 'script'], ['styleMs', 'style'], ['layoutMs', 'layout'], ['cpuMs', 'all processes, ms']]);
  whoTable('watch');
}

if (parts.includes('hidden')) {
  await rounds(async (site, p) => {
    const v = await visit(site, p.hash, { count: true });
    try {
      await sleep(SETTLE);
      await v.page.evaluate(() => /** @type {any} */ (window).bench.hide(true));
      await sleep(16500);
      keep('hidden', p.name, site.name, await countFor(v));
    } finally { await v.close(); }
  }, 1);
  console.log(`\n### Hidden, a second\n`);
  table('hidden', [['shown', 'frames drawn'], ['writes', 'DOM writes'], ['drawn', 'canvases drawn'], ['frames', 'frame callbacks'], ['timeouts', 'timeouts'], ['intervals', 'intervals'], ['requests', 'requests'], ['messages', 'live messages']]);
  whoTable('hidden');
}

if (parts.includes('grow')) {
  const minutes = Number(opt('minutes', '5'));
  // All pages at once, each in a browser of its own: the sizes don't depend on how busy the machine is.
  for (const p of PAGES) (all.grow ??= {})[p.name] = {};
  for (const site of SITES) {
    await Promise.all(PAGES.map(async (p) => {
      const v = await visit(site, p.hash);
      try {
        await sleep(SETTLE + 6000);
        const a = await v.size();
        await sleep(minutes * 30000);
        const half = await v.size();
        await sleep(minutes * 30000);
        const b = await v.size();
        keep('grow', p.name, site.name, { heap: a.heap, heapHalf: half.heap, heapThen: b.heap, nodes: a.nodes, nodesThen: b.nodes, listeners: a.listeners, listenersThen: b.listeners });
      } finally { await v.close(); }
    }));
  }
  console.log(`\n### Kept open for ${minutes} minutes\n`);
  table('grow', [['heap', 'heap, MB'], ['heapHalf', `after ${minutes / 2} min`], ['heapThen', `after ${minutes} min`], ['nodes', 'DOM nodes'], ['nodesThen', 'then'], ['listeners', 'listeners'], ['listenersThen', 'then']]);
}

if (parts.includes('walk')) {
  const n = Number(opt('rounds', '10'));
  for (const site of SITES) {
    const v = await visit(site, '#/home', { count: true });
    try {
      await sleep(SETTLE);
      console.log(`\n### All pages, ${n} times (${site.name})\n\n| Round | heap, MB | DOM nodes | listeners | intervals on |\n|---:|---:|---:|---:|---:|`);
      for (let k = 0; k <= n; k++) {
        if (k) {
          for (const p of PAGES) {
            await v.page.evaluate((/** @type {string} */ h) => { location.hash = h; }, p.hash);
            await sleep(900);
          }
          await v.page.evaluate(() => { location.hash = '#/home'; });
          await sleep(2500);
        }
        const s = await v.size();
        const on = (await v.page.evaluate(() => /** @type {any} */ (window).bench.take())).on;
        keep('walk', String(k), site.name, { ...s, on });
        console.log(`| ${k} | ${s.heap.toFixed(2)} | ${s.nodes} | ${s.listeners} | ${on} |`);
      }
      if (v.problems.length) console.log(`\nErrors: ${v.problems.join('; ')}`);
    } finally { await v.close(); }
  }
}

/** In the page: how many elements the page's view holds, at every change (by frame, times would come in steps of 16 ms). */
function growth() {
  const w = /** @type {any} */ (window);
  w.benchGrowth = { from: 0, seen: [] };
  new MutationObserver(() => {
    const n = document.getElementById('main')?.getElementsByTagName('*').length ?? 0;
    const { seen } = w.benchGrowth;
    if (seen.at(-1)?.[1] !== n) seen.push([performance.now(), n]);
  }).observe(document, { subtree: true, childList: true });
}

/** The page is there once it holds 95 % of the elements it has in the end, and no longer less. @param {{ from: number, seen: number[][] }} g */
function thereAt(g) {
  const end = g.seen.at(-1)?.[1] ?? 0;
  let at = 0;
  for (const [t, n] of g.seen) {
    if (n < end * 0.95) at = 0;
    else if (!at) at = t;
  }
  return at - g.from;
}

if (parts.includes('open')) {
  await rounds(async (site, p) => {
    const browser = await /** @type {any} */ (pw).chromium.launch({ executablePath: findChromium() ?? undefined, args: ['--disable-gpu', '--force-color-profile=srgb'] });
    try {
      const context = await browser.newContext({ viewport: VIEW, colorScheme: 'dark' });
      await context.addInitScript(growth);
      /** A tab with its counts. */
      const tab = async () => {
        const page = await context.newPage();
        const cdp = await context.newCDPSession(page);
        await cdp.send('Network.enable');
        await cdp.send('Performance.enable');
        if (THROTTLE > 1) await cdp.send('Emulation.setCPUThrottlingRate', { rate: THROTTLE });
        const n = { requests: 0, bytes: 0 };
        cdp.on('Network.requestWillBeSent', () => { n.requests++; });
        cdp.on('Network.loadingFinished', (/** @type {any} */ e) => { n.bytes += e.encodedDataLength; });
        const script = async () => (await cdp.send('Performance.getMetrics')).metrics.find((/** @type {any} */ m) => m.name === 'ScriptDuration').value * 1000;
        return { page, n, script };
      };
      /** @param {string} kind @param {Awaited<ReturnType<typeof tab>>} t @param {number} script */
      const note = async (kind, t, script) => {
        await sleep(OPENING);
        const there = thereAt(await t.page.evaluate(() => /** @type {any} */ (window).benchGrowth));
        keep('open', p.name, site.name, { [`${kind}There`]: there, [`${kind}Requests`]: t.n.requests, [`${kind}Kb`]: t.n.bytes / 1000, [`${kind}Script`]: await t.script() - script });
      };
      for (const kind of ['cold', 'warm']) {
        const t = await tab();
        await t.page.goto(`${site.url}/${p.hash}`);
        await note(kind, t, 0);
        await t.page.close();
      }
      // From another page by its address, the first time and again.
      const from = p.name === 'games' ? '#/profiles' : '#/games';
      const t = await tab();
      await t.page.goto(`${site.url}/${from}`);
      await sleep(OPENING);
      for (const kind of ['go', 'again']) {
        t.n.requests = 0;
        t.n.bytes = 0;
        const script = await t.script();
        await t.page.evaluate((/** @type {string} */ to) => {
          const w = /** @type {any} */ (window);
          w.benchGrowth.from = performance.now();
          w.benchGrowth.seen = [];
          location.hash = to;
        }, p.hash);
        await note(kind, t, script);
        await t.page.evaluate((/** @type {string} */ to) => { location.hash = to; }, from);
        await sleep(OPENING / 2);
      }
    } finally { await browser.close(); }
  });
  for (const [title, a, b] of [['Starting on each page: cold, warm', 'cold', 'warm'], ['Going to each page: the first time, again', 'go', 'again']]) {
    console.log(`\n### ${title} (${RUNS} runs${THROTTLE > 1 ? `, processor ${THROTTLE}× slower` : ''})\n`);
    table('open', [a, b].flatMap((k) => [[`${k}There`, 'there, ms'], [`${k}Script`, 'script, ms'], [`${k}Requests`, 'requests'], [`${k}Kb`, 'KB']]));
  }
}

const file = opt('json', '');
if (file) writeFileSync(file, JSON.stringify(all, null, 1));
process.exit(0);
