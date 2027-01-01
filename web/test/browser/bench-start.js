// Measures the website's start, cold and warm, against other versions of it, as
// docs/develop/website.md, "Speed" asks: headless Chromium (WebView2's engine) with the
// service's policy, a server that answers as that version's service does, the
// whole site as the app loads it (js/main.js), and the same pretend service for
// every version, answered by that server (routing requests through Playwright
// would turn the browser's cache off). Each figure is the median of the runs, in
// alternating order.
//
//   npm run bench:start [-- <ref> …] [--runs=N] [--no-trace] [--only=own|dracula]
//                       [--tree=plain|kept|joined|preloaded,…] [--json=<file>]
//
// How a version's service serves the files, read from its assets.rs (harness.js,
// `serve`): "plain", each file with `no-cache` and an ETag, so the browser asks
// again and gets a 304; "kept", the files also under an address of their build
// that the browser keeps without asking (`immutable`); "joined", kept and the
// sheets joined into app.css. `--tree` measures this tree in the modes given, one
// after the other, as versions of their own; "preloaded" is joined with the
// modules of the start listed in index.html for the browser to load ahead
// (`<link rel="modulepreload">`).
//
// The versions to compare with default to v0.1.19-beta.1 and main; each is
// `git archive <ref> web`, unpacked in a temporary folder, and "this tree" is the
// working tree. Each run uses a browser profile of its own, kept on disk as the
// app's window keeps its own (WebView2's user data folder):
//
// - cold: a new profile, nothing in the browser's cache;
// - warm: the same profile opened again, as when the app opens its window after
//   the browser engine was freed (10 minutes hidden) or after a restart. The
//   first warm start makes the browser keep its compiled code; the second uses it,
//   as every later start does. Both are shown.
//
// Two places to start on: an empty page (only the shell, as bench:appearance) and
// Devices, where the app's window opens. With Candela's own themes, and with
// Dracula, which needs the theme engine. Then, in the warm profile, each page
// opened for the first time from the empty page, with and without the pointer
// resting on its link first (where the version preloads a page then).
//
// What it reports for each start:
// - first paint (the browser's), and "start": the frame after the page is routed
//   (and, with Dracula on a cold start, the theme shown);
// - requests the server answered (200 and 304) and those the browser's cache
//   answered alone, the modules and CSS loaded, the bytes sent, and the depth of
//   the waterfall: the longest chain of files that each waited for the one that
//   asked for it (from the devtools protocol's initiators);
// - from a trace of the renderer's main thread, from the navigation to "start":
//   parsing the page, parsing CSS, compiling scripts, running them, style, layout,
//   paint, garbage collection, and the rest.

import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { findChromium, findPlaywright, missing, serve, WEB } from './harness.js';
import { service } from './appearance-service.js';

const args = process.argv.slice(2);
const opt = (/** @type {string} */ name) => args.find((a) => a.startsWith(`--${name}=`))?.slice(name.length + 3);
const refs = args.filter((a) => !a.startsWith('--'));
if (!refs.length) refs.push('v0.1.19-beta.1', 'main');
const RUNS = Number(opt('runs') ?? 3);
const TRACE = !args.includes('--no-trace');
const why = await missing();
if (why) {
  console.log(`Benchmark skipped: ${why}.`);
  process.exit(0);
}

// The app's own entry, and an empty page to open the others from, set before
// main.js starts (imports run in order). Relative, so they load from wherever the
// version's index.html points.
const BOOT = `import './bench-blank.js';
import './js/main.js';
`;
const BLANK = `import { PAGES } from './js/core.js';
PAGES.blank = { title: 'Blank', mount() {} };
`;

const CASES = [
  { key: 'own', name: 'Candela’s own themes', scheme: /** @type {const} */ ('light'), appearance: {} },
  { key: 'dracula', name: 'Dracula', scheme: /** @type {const} */ ('dark'), appearance: { mode: 'dark', dark: 'dracula' } },
].filter((c) => !opt('only') || c.key === opt('only'));

/**
 * Where a start opens: the empty page; Devices; and no address, as the app's
 * window opens (Devices before the shell of 0.1.19, Home since). `pages`: the
 * router's names of the page in each version (renamed pages have two).
 */
const TARGETS = [
  { key: 'blank', name: 'empty page', hash: '#/blank', pages: ['blank'] },
  { key: 'devices', name: 'Devices', hash: '#/devices', pages: ['devices'] },
  { key: 'start', name: 'no address', hash: '', pages: ['devices', 'home'] },
];

/** The pages opened for the first time from the empty page, by their router names (old and new). */
const OPENS = [
  { name: 'Devices', hash: '#/devices', pages: ['devices'] },
  { name: 'Lighting', hash: '#/lighting/effects', pages: ['lighting'] },
  { name: 'Sensors', hash: '#/sensors', pages: ['sensors', 'monitor'] },
  { name: 'Performance', hash: '#/performance/gpu', pages: ['performance'] },
  { name: 'Games', hash: '#/games', pages: ['games'] },
  { name: 'Settings', hash: '#/settings', pages: ['settings'] },
];

/** A selector of page `names` on show. @param {string[]} names */
const shownPage = (names) => names.map((n) => `#main > .page-${n}`).join(', ');

/** What the rest of the site asks for at the start, the same for every version. Anything else is a 404, as from an older service. */
const REST = {
  '/api/capture/status': {},
  '/api/profiles': {},
  '/api/layout': {},
  '/api/fans': { channels: [], sensors: [], presets: [] },
  '/api/lcds': [],
  '/api/pairing': {},
  '/api/devices': [],
  '/api/effects': [],
  '/api/supported': {},
  '/api/groups': [],
};

/**
 * In the page, before its scripts: notes when the page is routed and when the
 * theme's colours are on <html>, and when the frame after each is painted
 * (`<name>Shown`).
 * @param {string} target  a selector of the page to wait for (shownPage)
 */
function watch(target) {
  performance.setResourceTimingBufferSize(5000);
  /** @type {Record<string, number>} */
  const marks = {};
  /** @type {any} */ (window).benchMarks = marks;
  // Once the frame is painted, ahead of tasks the page queued meanwhile.
  const painted = (/** @type {() => void} */ fn) => requestAnimationFrame(() => /** @type {any} */ (globalThis).scheduler.postTask(fn, { priority: 'user-blocking' }));
  /** @type {any} */ (window).benchPainted = painted;
  const mark = (/** @type {string} */ k) => {
    if (marks[k]) return;
    marks[k] = performance.now();
    painted(() => {
      marks[`${k}Shown`] = performance.now();
      performance.mark(`bench-${k}`);
    });
  };
  new MutationObserver(() => {
    if (document.querySelector(target)) mark('routed');
    if (document.documentElement.style.getPropertyValue('--canvas')) mark('themed');
  }).observe(document, { subtree: true, childList: true, attributes: true });
}

/** In the page: the browser's own figures, and what loaded (KB of modules and CSS, files from the cache alone). */
function figures() {
  const nav = /** @type {PerformanceNavigationTiming} */ (performance.getEntriesByType('navigation')[0]);
  let js = 0;
  let css = 0;
  let sent = nav.transferSize;
  let files = 1;
  for (const e of /** @type {PerformanceResourceTiming[]} */ (performance.getEntriesByType('resource'))) {
    const url = new URL(e.name);
    if (url.pathname.startsWith('/api/') || url.origin !== location.origin) continue;
    files++;
    sent += e.transferSize;
    if (url.pathname.endsWith('.js')) js += e.decodedBodySize;
    else if (url.pathname.endsWith('.css')) css += e.decodedBodySize;
  }
  return {
    paint: performance.getEntriesByName('first-contentful-paint')[0]?.startTime ?? NaN,
    load: nav.loadEventEnd,
    js: js / 1024,
    css: css / 1024,
    sent: sent / 1024,
    files,
    marks: /** @type {Record<string, number>} */ ({ .../** @type {any} */ (window).benchMarks }),
  };
}

/* ─── The main thread, from a trace ─── */

const CATEGORIES = ['devtools.timeline', 'disabled-by-default-devtools.timeline', 'v8', 'v8.execute', 'disabled-by-default-v8.compile', 'blink.resource', 'blink.user_timing', 'loading'];
/** Main-thread work by kind, as the browser's devtools sort it, with the requests' own work apart. */
const KINDS = /** @type {const} */ ([
  ['html', 'parse HTML', /^ParseHTML$/],
  ['css', 'parse CSS', /^ParseAuthorStyleSheet$/],
  ['loading', 'requests', /^(ResourceFetcher::requestResource|DocumentModuleScriptFetcher::NotifyFinished|ResourceSendRequest|ResourceReceiveResponse|ResourceReceivedData|ResourceFinish)$/],
  ['compile', 'compile', /compile|^V8\.(PreParse|ParseFunction|ParseProgram|StreamingFinalization|OffThreadFinalization|DeserializeContext)|^v8\.parseOnBackground|produce.*cache|deserialize|^Cache(Script|Module)$/i],
  ['gc', 'GC', /GC/],
  ['script', 'run scripts', /^(EvaluateScript|v8\.evaluateModule|FunctionCall|TimerFire|EventDispatch|FireAnimationFrame|FireIdleCallback|RunMicrotasks|v8\.run|V8\.Execute|v8\.callFunction|v8\.callModuleMethod|XHRReadyStateChange|XHRLoad|HandlePostMessage)$/],
  ['style', 'style', /^(UpdateLayoutTree|RecalculateStyles)$/],
  ['layout', 'layout', /^(Layout|UpdateLayout)$/],
  ['paint', 'paint', /^(PrePaint|Paint|Layerize|UpdateLayer|UpdateLayerTree|Commit|CompositeLayers|PaintImage|PaintSetup|RasterTask|ScrollLayer)$/],
]);

/**
 * Sums the main thread's work from the navigation to the mark `bench-<until>`:
 * each event's own time (its time less its children's), by kind; "other" is
 * what the browser does around tasks.
 * @param {any[]} events @param {string} until
 */
function mainThread(events, until) {
  const end = events.find((e) => e.name === `bench-${until}` && e.cat?.includes('blink.user_timing'));
  if (!end) return null;
  const starts = events.filter((e) => e.name === 'navigationStart' && e.pid === end.pid && e.args?.data?.isLoadingMainFrame !== false && /^https?:/.test(e.args?.data?.documentLoaderURL ?? ''));
  const start = starts.filter((e) => e.ts <= end.ts).at(-1);
  if (!start) return null;
  const thread = events.filter((e) => e.pid === end.pid && e.tid === start.tid && e.ph === 'X' && typeof e.dur === 'number' && e.ts >= start.ts && e.ts < end.ts)
    .sort((a, b) => a.ts - b.ts || b.dur - a.dur);
  /** @type {Record<string, number>} */
  const out = { busy: 0, other: 0, span: (end.ts - start.ts) / 1000 };
  for (const [k] of KINDS) out[k] = 0;
  /** @type {{ e: any, kind: string, child: number }[]} */
  const stack = [];
  const close = (/** @type {{ e: any, kind: string, child: number }} */ f) => { out[f.kind] += Math.max(0, Math.min(f.e.dur, (end.ts - f.e.ts)) - f.child) / 1000; };
  for (const e of thread) {
    while (stack.length && stack.at(-1).e.ts + stack.at(-1).e.dur <= e.ts) close(/** @type {any} */ (stack.pop()));
    const kind = KINDS.find(([, , re]) => re.test(e.name))?.[0] ?? (stack.at(-1)?.kind ?? 'other');
    const dur = Math.min(e.dur, end.ts - e.ts);
    if (stack.length) stack.at(-1).child += dur;
    else out.busy += dur / 1000;
    stack.push({ e, kind, child: 0 });
  }
  while (stack.length) close(/** @type {any} */ (stack.pop()));
  return out;
}

/* ─── One start ─── */

const pw = await findPlaywright();
const executablePath = /** @type {string} */ (findChromium());

/** @param {string} dir @param {typeof CASES[0]} c */
const launch = (dir, c) => pw.chromium.launchPersistentContext(dir, {
  executablePath,
  headless: true,
  args: ['--disable-gpu', '--force-color-profile=srgb'],
  viewport: { width: 1600, height: 1000 },
  colorScheme: c.scheme,
  reducedMotion: 'reduce',
});

/** Waits until a mark's frame is there. @param {import('playwright-core').Page} page @param {string} name */
const shown = (page, name) => page.waitForFunction((k) => /** @type {any} */ (window).benchMarks?.[`${k}Shown`], name, { timeout: 20000 });
/** @param {import('playwright-core').Page} page @param {number} ms */
const settle = (page, ms) => page.evaluate((t) => new Promise((ok) => requestAnimationFrame(() => setTimeout(ok, t))), ms);

/**
 * Opens the site in the profile at `dir` on `target`, and measures the start.
 * @param {Version} v @param {typeof CASES[0]} c @param {typeof TARGETS[0]} target @param {string} dir
 * @param {{ trace: boolean, opens?: 'direct' | 'rested' }} o  opens: then opens each page of OPENS for the first time
 */
async function startOnce(v, c, target, dir, o) {
  const context = await launch(dir, c);
  try {
    const page = context.pages()[0] ?? await context.newPage();
    await page.addInitScript(watch, shownPage(target.pages));
    const cdp = await context.newCDPSession(page);
    await cdp.send('Network.enable');
    // The waterfall: each file of the site one step below the file that asked for
    // it; a file a script asked for while running (import(), fetch) below
    // everything asked for before it, since the script ran only once all that was
    // there.
    /** @type {Map<string, number>} */
    const depth = new Map();
    /** @type {Map<string, string>} */
    const ids = new Map();
    let deepest = 0;
    /** @type {Set<string>} */
    const cacheOnly = new Set();
    const ours = (/** @type {string} */ url) => url.startsWith(v.server.url) && !new URL(url).pathname.startsWith('/api/');
    cdp.on('Network.requestWillBeSent', (e) => {
      const url = e.request.url.replace(/#.*/, '');
      if (!ours(url) || depth.has(url)) return;
      ids.set(e.requestId, url);
      const from = e.initiator?.url?.replace(/#.*/, '');
      const d = e.initiator?.type === 'script' && e.initiator.stack ? deepest + 1 : 1 + (from ? depth.get(from) ?? 0 : 0);
      depth.set(url, d);
      deepest = Math.max(deepest, d);
    });
    cdp.on('Network.requestServedFromCache', (e) => { const url = ids.get(e.requestId); if (url) cacheOnly.add(url); });
    cdp.on('Network.responseReceived', (e) => { const url = ids.get(e.requestId); if (url && (e.response.fromDiskCache || e.response.fromPrefetchCache)) cacheOnly.add(url); });
    /** @type {any[]} */
    const events = [];
    if (o.trace) {
      cdp.on('Tracing.dataCollected', (e) => { events.push(...e.value); });
      await cdp.send('Tracing.start', { traceConfig: { includedCategories: CATEGORIES, recordMode: 'recordAsMuchAsPossible' }, transferMode: 'ReportEvents' });
    }
    const asked = v.server.requests.length;
    await page.goto(`${v.server.url}/${target.hash}`);
    await shown(page, 'routed');
    // With Dracula and nothing remembered, the start ends once the theme shows
    // (a version without themes shows Candela's own).
    const dracula = c.key === 'dracula' && v.themes;
    const themed = dracula ? await shown(page, 'themed').then(() => true, () => false) : false;
    await settle(page, 1000);
    const f = await page.evaluate(figures);
    const served = v.server.requests.slice(asked).filter((r) => !r.path.startsWith('/api/'));
    /** @type {Record<string, number> | null} */
    let main = null;
    if (o.trace) {
      const done = new Promise((ok) => cdp.once('Tracing.tracingComplete', ok));
      await cdp.send('Tracing.end');
      await done;
      main = mainThread(events, themed && (f.marks.themedShown ?? 0) > (f.marks.routedShown ?? 0) ? 'themed' : 'routed');
    }
    const start = Math.max(f.marks.routedShown, dracula ? f.marks.themedShown ?? 0 : 0);
    const result = {
      start,
      paint: f.paint,
      load: f.load,
      js: f.js,
      css: f.css,
      sent: f.sent,
      ok: served.filter((r) => r.status === 200).length,
      notModified: served.filter((r) => r.status === 304).length,
      fromCache: cacheOnly.size,
      depth: deepest,
      main,
      /** @type {Record<string, number>} */
      opens: {},
    };
    if (o.opens) result.opens = await openPages(page, o.opens === 'rested');
    return result;
  } finally {
    await context.close();
  }
}

/**
 * Each page of OPENS opened for the first time, from the empty page, by setting
 * the address; with `rest`, after the pointer rested on the page's link in the
 * navigation for 150 ms, as before a click.
 * @param {import('playwright-core').Page} page @param {boolean} rest
 */
async function openPages(page, rest) {
  /** @type {Record<string, number>} */
  const out = {};
  const open = (/** @type {string} */ hash, /** @type {string} */ sel) => page.evaluate(({ hash, sel }) => new Promise((done) => {
    const t = performance.now();
    const painted = /** @type {any} */ (window).benchPainted;
    const seen = new MutationObserver(() => {
      if (!document.querySelector(sel)) return;
      seen.disconnect();
      painted(() => done(performance.now() - t));
    });
    seen.observe(document.getElementById('main') ?? document.body, { childList: true });
    location.hash = hash;
  }), { hash, sel });
  const blank = async () => {
    await page.evaluate(() => { location.hash = '#/blank'; });
    await page.waitForFunction(() => !!document.querySelector('#main > .page-blank'));
    await settle(page, 300);
  };
  for (const p of OPENS) {
    if (rest) {
      // The navigation's link: in the sidebar before the shell of 0.1.19, in <cd-nav> since.
      await page.hover(p.pages.map((n) => `:is(.side .nav, cd-nav) a[data-page="${n}"]`).join(', '));
      await page.waitForTimeout(150);
    }
    out[p.name] = /** @type {number} */ (await open(p.hash, shownPage(p.pages)));
    if (rest) await page.mouse.move(800, 900);
    await blank();
  }
  return out;
}

/* ─── The versions ─── */

/** @typedef {{ name: string, server: Awaited<ReturnType<typeof serve>>, themes: boolean }} Version */

/** @typedef {'plain' | 'kept' | 'joined' | 'preloaded'} Mode */
/**
 * How a version's service serves the website's files, from its assets.rs.
 * @param {string} assets @returns {Mode}
 */
const modeOf = (assets) => (/fn join_sheets/.test(assets) ? 'joined' : /immutable/.test(assets) ? 'kept' : 'plain');
/**
 * The server's options for a mode: a build of its own (the service's is a hash of
 * the files; any name does here).
 * @param {Mode} mode
 */
const served = (mode) => (mode === 'plain' ? {} : { build: randomBytes(8).toString('hex'), joinSheets: mode !== 'kept', preload: mode === 'preloaded' });

/** The pretend service of the case on show (the servers answer from it). */
let pretend = /** @type {Record<string, unknown>} */ ({});
/** @param {{ method: string, path: string, query: URLSearchParams }} call */
const answer = (call) => {
  const a = pretend[`${call.method} ${call.path}`] ?? pretend[call.path];
  return typeof a === 'function' ? a({ ...call, body: undefined }) : a;
};

/** @param {number[]} xs */
function median(xs) {
  const s = xs.filter((x) => Number.isFinite(x)).sort((x, y) => x - y);
  return s.length ? s[Math.floor(s.length / 2)] : NaN;
}

const root = execFileSync('git', ['-C', WEB, 'rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim();
const dir = mkdtempSync(join(tmpdir(), 'candela-bench-start-'));
/** @type {Record<string, any>} */
const raw = {};
try {
  const files = { '/bench-boot.js': BOOT, '/bench-blank.js': BLANK };
  /** @type {Version[]} */
  const versions = [];
  for (const [i, ref] of refs.entries()) {
    const to = join(dir, String(i));
    mkdirSync(to);
    execFileSync('tar', ['-x', '-C', to], { input: execFileSync('git', ['-C', root, 'archive', '--format=tar', ref, 'web'], { maxBuffer: 1 << 28 }) });
    const web = join(to, 'web');
    const mode = modeOf(execFileSync('git', ['-C', root, 'show', `${ref}:crates/candela-daemon/src/web/assets.rs`], { encoding: 'utf8', maxBuffer: 1 << 26 }));
    const name = mode === 'plain' ? ref : `${ref}, ${mode}`;
    versions.push({ name, server: await serve({ root: web, boot: '/bench-boot.js', files, api: answer, ...served(mode) }), themes: existsSync(join(web, 'js/theme/engine.js')) });
  }
  const modes = /** @type {Mode[]} */ (opt('tree')?.split(',') ?? [modeOf(readFileSync(join(root, 'crates/candela-daemon/src/web/assets.rs'), 'utf8'))]);
  for (const mode of modes) {
    if (!['plain', 'kept', 'joined', 'preloaded'].includes(mode)) throw new Error(`--tree: no mode ${mode}`);
    const name = opt('tree') ? `this tree, ${mode}` : mode === 'plain' ? 'this tree' : `this tree, ${mode}`;
    versions.push({ name, server: await serve({ boot: '/bench-boot.js', files, api: answer, ...served(mode) }), themes: true });
  }
  try {
    for (const c of CASES) {
      pretend = { ...REST, ...service({ appearance: c.appearance }).api };
      /** @type {Record<string, Record<string, any[]>>} */
      const res = {};
      const passes = TRACE ? [false, true] : [false];
      for (const trace of passes) {
        for (let i = 0; i < RUNS; i++) {
          const order = i % 2 ? [...versions].reverse() : versions;
          for (const v of order) {
            for (const target of TARGETS) {
              const profile = mkdtempSync(join(dir, 'profile-'));
              const o = { trace };
              const opens = !trace && target.key === 'blank';
              const runs = [
                await startOnce(v, c, target, profile, o),
                await startOnce(v, c, target, profile, o),
                await startOnce(v, c, target, profile, { ...o, opens: opens ? 'direct' : undefined }),
              ];
              // The pages once more, in a start of their own, with the pointer resting on their links first.
              if (opens) runs.push(await startOnce(v, c, target, profile, { trace, opens: 'rested' }));
              rmSync(profile, { recursive: true, force: true });
              ((res[v.name] ||= {})[`${target.key}${trace ? ':trace' : ''}`] ||= []).push(runs);
            }
          }
        }
      }
      raw[c.key] = res;
      report(c, versions, res);
    }
  } finally {
    for (const v of versions) await v.server.close();
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
const json = opt('json');
if (json) writeFileSync(json, JSON.stringify(raw, null, 1));

/**
 * The tables of one case.
 * @param {typeof CASES[0]} c @param {Version[]} versions @param {Record<string, Record<string, any[]>>} res
 */
function report(c, versions, res) {
  const ms = (/** @type {number} */ x) => (Number.isFinite(x) ? `${Math.round(x)} ms` : '–');
  const kb = (/** @type {number} */ x) => (Number.isFinite(x) ? `${Math.round(x)} KB` : '–');
  const n = (/** @type {number} */ x) => (Number.isFinite(x) ? String(Math.round(x)) : '–');
  const STARTS = [['cold', 0], ['warm', 1], ['warm again', 2]];
  // A version without themes shows Candela's own look in the Dracula case.
  const named = (/** @type {Version} */ v) => (c.key === 'dracula' && !v.themes ? `${v.name} (no themes)` : v.name);
  for (const target of TARGETS) {
    console.log(`\n### ${c.name}: start on ${target.name}\n`);
    console.log('| Version | start | first paint | requests 200 / 304 / cache only | modules, CSS | sent | waterfall |');
    console.log('|---|---|---|---|---|---|---|');
    for (const v of versions) {
      const runs = res[v.name]?.[target.key] ?? [];
      for (const [label, i] of STARTS) {
        const m = (/** @type {string} */ k) => median(runs.map((r) => r[i][k]));
        console.log(`| ${named(v)}, ${label} | ${ms(m('start'))} | ${ms(m('paint'))} | ${n(m('ok'))} / ${n(m('notModified'))} / ${n(m('fromCache'))} | ${kb(m('js'))}, ${kb(m('css'))} | ${kb(m('sent'))} | ${n(m('depth'))} |`);
      }
    }
    const traced = versions.some((v) => res[v.name]?.[`${target.key}:trace`]);
    if (traced) {
      console.log(`\n#### Main thread until the start (${target.name}), from a trace\n`);
      console.log(`| Version | ${KINDS.map(([, label]) => label).join(' | ')} | other | busy | span |`);
      console.log(`|---|${KINDS.map(() => '---|').join('')}---|---|---|`);
      for (const v of versions) {
        const runs = res[v.name]?.[`${target.key}:trace`] ?? [];
        for (const [label, i] of STARTS) {
          const m = (/** @type {string} */ k) => median(runs.map((r) => r[i].main?.[k] ?? NaN));
          console.log(`| ${named(v)}, ${label} | ${KINDS.map(([k]) => ms(m(k))).join(' | ')} | ${ms(m('other'))} | ${ms(m('busy'))} | ${ms(m('span'))} |`);
        }
      }
    }
  }
  console.log(`\n### ${c.name}: opening a page for the first time (warm profile, from the empty page)\n`);
  console.log(`| Version | ${OPENS.map((p) => p.name).join(' | ')} |`);
  console.log(`|---|${OPENS.map(() => '---|').join('')}`);
  for (const v of versions) {
    const runs = res[v.name]?.blank ?? [];
    for (const [label, i] of [['address set', 2], ['pointer rested first', 3]]) {
      console.log(`| ${named(v)}, ${label} | ${OPENS.map((p) => ms(median(runs.map((r) => r[i]?.opens?.[p.name] ?? NaN)))).join(' | ')} |`);
    }
  }
}
