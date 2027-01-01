// The browser tests' harness (`npm run test:browser`): a headless Chromium that is
// already on this machine, driven by playwright-core, and a small server that
// serves web/ as the Candela service does, with its content security policy.
// Nothing is downloaded: without playwright-core or the browser the tests skip.
//
// Where it looks:
//   playwright-core   CANDELA_PLAYWRIGHT (its folder), else `import('playwright-core')`,
//                     else ~/.npm/_npx/*/node_modules/playwright-core
//   Chromium          CANDELA_CHROMIUM (the program), else the newest
//                     ~/.cache/ms-playwright/chromium_headless_shell-*/chrome-linux/headless_shell
//
// CANDELA_BROWSER_TESTS=required turns "skipped" into a failure (CI sets it).

import { createServer } from 'node:http';
import { createHash } from 'node:crypto';
import { existsSync, readdirSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { extname, join, normalize, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

/** The website's folder. */
export const WEB = fileURLToPath(new URL('../../', import.meta.url));

/** playwright-core's module, or null. */
export async function findPlaywright() {
  const dirs = [];
  if (process.env.CANDELA_PLAYWRIGHT) dirs.push(process.env.CANDELA_PLAYWRIGHT);
  try {
    const m = await import('playwright-core');
    if (m.chromium) return m;
  } catch { /* not installed here */ }
  const npx = join(homedir(), '.npm', '_npx');
  if (existsSync(npx)) for (const d of readdirSync(npx)) dirs.push(join(npx, d, 'node_modules', 'playwright-core'));
  for (const d of dirs) {
    const entry = join(d, 'index.mjs');
    if (!existsSync(entry)) continue;
    try {
      const m = await import(pathToFileURL(entry).href);
      if (m.chromium) return m;
    } catch { /* try the next */ }
  }
  return null;
}

/** The Chromium program, or null. */
export function findChromium() {
  const own = process.env.CANDELA_CHROMIUM;
  if (own) return existsSync(own) ? own : null;
  const base = join(homedir(), '.cache', 'ms-playwright');
  if (!existsSync(base)) return null;
  const dirs = readdirSync(base).filter((d) => /^chromium(_headless_shell)?-\d+$/.test(d))
    .sort((a, b) => Number(b.split('-').pop()) - Number(a.split('-').pop()));
  for (const d of dirs) {
    for (const p of [join(base, d, 'chrome-linux', 'headless_shell'), join(base, d, 'chrome-linux', 'chrome')]) if (existsSync(p)) return p;
  }
  return null;
}

/** Why the browser tests can't run here, or '' when they can. */
export async function missing() {
  if (!(await findPlaywright())) return 'playwright-core is not installed (set CANDELA_PLAYWRIGHT to its folder)';
  if (process.env.CANDELA_CHROMIUM && !findChromium()) return `CANDELA_CHROMIUM is ${process.env.CANDELA_CHROMIUM}, which isn't there`;
  if (!findChromium()) return 'no Chromium headless shell under ~/.cache/ms-playwright (set CANDELA_CHROMIUM to the program)';
  return '';
}

/**
 * The `skip` option of a browser test suite: false where the tests can run, else
 * the reason, which is also printed so a run without a browser says so plainly.
 * With CANDELA_BROWSER_TESTS=required (CI) a missing browser is an error instead:
 * the run fails rather than passing with nothing tested.
 * @returns {Promise<string | false>}
 */
export async function skipReason() {
  const why = await missing();
  if (!why) return false;
  if (process.env.CANDELA_BROWSER_TESTS === 'required') throw new Error(`The browser tests must run here (CANDELA_BROWSER_TESTS=required), but ${why}.`);
  console.log(`# Browser tests skipped: ${why}.`);
  return `browser tests skipped: ${why}`;
}

/**
 * Waits until `fn` (run in the page) returns something truthy, and returns it.
 * @template T
 * @param {import('playwright-core').Page} page
 * @param {(arg: any) => T} fn
 * @param {unknown} [arg]
 * @param {number} [timeout]
 * @returns {Promise<T>}
 */
export async function until(page, fn, arg, timeout = 4000) {
  const handle = await page.waitForFunction(fn, arg, { timeout });
  return /** @type {T} */ (await handle.jsonValue());
}

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.json': 'application/json',
};

/** The SHA-256 of each inline script, as the service's policy allows them (request_checks.rs). @param {string} page */
export function scriptHashes(page) {
  return [...page.matchAll(/<script(\s[^>]*)?>([\s\S]*?)<\/script/gi)]
    .filter((m) => !/\ssrc[\s=]/i.test(m[1] || ''))
    .map((m) => `'sha256-${createHash('sha256').update(m[2].replace(/\r\n?/g, '\n')).digest('base64')}'`);
}

/** The service's content security policy (request_checks.rs, `policy`). @param {string} host @param {string[]} hashes */
export function policy(host, hashes) {
  return `default-src 'self'; script-src 'self'${hashes.map((h) => ` ${h}`).join('')}; style-src 'self'; img-src 'self' data: blob:; `
    + `connect-src 'self' ws://${host}; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'`;
}

const REPLY = Symbol('reply');

/**
 * A pretend service's answer with a status other than 200, from a function in
 * `api`: `return reply(409, { error: 'another theme is being read' })`.
 * @param {number} status @param {unknown} body
 */
export const reply = (status, body) => ({ [REPLY]: status, body });

const RAW = Symbol('raw');

/**
 * A pretend service's answer that isn't JSON, from a function in a page's
 * `api`: `return raw('audio/wav', bytes)`, with more `headers` if given.
 * @param {string} type @param {Uint8Array} body @param {Record<string, string>} [headers]
 */
export const raw = (type, body, headers = {}) => ({ [RAW]: type, body, headers });

const TAG = Symbol('tag');

/**
 * A pretend service's JSON answer with an `ETag`, from a function in a page's
 * `api`: `return tagged('"5"', scene)`.
 * @param {string} tag @param {unknown} body
 */
export const tagged = (tag, body) => ({ [TAG]: tag, body });

/** A strong ETag for a body: 64 bits of a hash, quoted, as the service's (assets.rs, `etag`). @param {string | Buffer} body */
const etag = (body) => `"${createHash('sha1').update(body).digest('hex').slice(0, 16)}"`;

/** Whether a request's If-None-Match names `tag` (or is `*`), weak tags too (assets.rs, `matches_etag`). @param {import('node:http').IncomingMessage} req @param {string} tag */
const matches = (req, tag) => String(req.headers['if-none-match'] ?? '').split(',').map((t) => t.trim()).some((t) => t === '*' || t.replace(/^W\//, '') === tag);

/**
 * The sheets app.css imports, joined into it as the service joins them for its
 * compiled-in files (assets.rs, `join_sheets`): each `@import url("…") layer(x);`
 * becomes `@layer x { … }` with the sheet's text, in the same order.
 * @param {string} app  app.css @param {(path: string) => Promise<string>} sheet  a sheet's text by its path from app.css
 */
export async function joinSheets(app, sheet) {
  let out = '';
  let at = 0;
  for (const m of app.matchAll(/^@import url\("([^"]+)"\) layer\(([\w-]+)\);$/gm)) {
    out += app.slice(at, m.index) + `@layer ${m[2]} {\n${await sheet(m[1])}\n}`;
    at = /** @type {number} */ (m.index) + m[0].length;
  }
  if (!at) throw new Error('app.css imports no sheet');
  return out + app.slice(at);
}

/**
 * The modules an entry module imports as it starts, followed (static imports and
 * re-exports, not `import()`), by their paths from the website's root, the entry
 * first: what index.html would list for the browser to load ahead.
 * @param {string} root @param {string} entry  such as `/js/main.js`
 */
export async function startModules(root, entry) {
  const seen = new Set([entry]);
  const todo = [entry];
  while (todo.length) {
    const path = /** @type {string} */ (todo.pop());
    const text = (await readFile(join(root, path), 'utf8')).replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
    for (const m of text.matchAll(/^\s*(?:import|export)\b[^'"`;]*?\bfrom\s*['"]([^'"]+)['"]|^\s*import\s*['"]([^'"]+)['"]/gm)) {
      const next = new URL(m[1] ?? m[2], `http://x${path}`).pathname;
      if (!seen.has(next)) {
        seen.add(next);
        todo.push(next);
      }
    }
  }
  return [...seen];
}

/**
 * Serves a website folder on 127.0.0.1, as the service does (assets.rs): every file
 * with `Cache-Control: no-cache` and an ETag, so a file the browser has costs a
 * `304 Not Modified`. `/` is its index.html with the entry module swapped for
 * `boot` (a path); `files` adds files by path (their text). `requests` counts what
 * was asked for, by status.
 *
 * `build` serves the files as the service serves its compiled-in ones: also under
 * `/v/<build>/`, kept by the browser for good (`immutable`), with index.html
 * naming that address for every file it loads; another build's address is a
 * 404. `joinSheets` then serves app.css there with its sheets joined into it.
 * `preload` lists the modules js/main.js imports as it starts in index.html, for
 * the browser to load ahead (`<link rel="modulepreload">`).
 *
 * `api` answers the API from the server itself, for a page whose requests aren't
 * routed through Playwright (routing turns the browser's HTTP cache off, which a
 * measured warm start needs): the call's method, path and query give the value to
 * send as JSON, a `reply()` with another status, or undefined (a 404).
 * @param {{ root?: string, boot: string, files?: Record<string, string>,
 *   api?: (call: { method: string, path: string, query: URLSearchParams }) => unknown,
 *   build?: string, joinSheets?: boolean, preload?: boolean }} opts
 */
export async function serve({ root = WEB, boot, files = {}, api, build, joinSheets: joining = false, preload = false }) {
  let index = (await readFile(join(root, 'index.html'), 'utf8'))
    .replace(/<script type="module" src="\/js\/main\.js"><\/script>/, `<script type="module" src="${boot}"></script>`);
  if (!index.includes(boot)) throw new Error('index.html has no entry module to swap');
  if (preload) {
    const links = (await startModules(root, '/js/main.js')).map((m) => `<link rel="modulepreload" href="${m}">\n  `).join('');
    index = index.replace(`<script type="module" src="${boot}">`, `${links}<script type="module" src="${boot}">`);
  }
  const kept = build ? `/v/${build}/` : null;
  if (kept) {
    index = index.replace(/\b(href|src)="\/([^"#?]+)"/g, (all, attr, path) => (Object.hasOwn(files, `/${path}`) || existsSync(join(root, path)) ? `${attr}="${kept}${path}"` : all));
  }
  const hashes = scriptHashes(index);
  /** @type {{ method: string, path: string, status: number }[]} */
  const requests = [];
  /** What it has been asked and not answered yet, since when (ms). @type {Set<{ method: string, path: string, since: number }>} */
  const answering = new Set();
  /** The files read so far, and their tags: the service keeps them in memory too. @type {Map<string, Buffer>} */
  const read = new Map();
  /** @type {Map<string | Buffer, string>} */
  const tags = new Map();
  const server = createServer(async (req, res) => {
    const host = req.headers.host || '127.0.0.1';
    const asked = decodeURIComponent(new URL(req.url || '/', 'http://x').pathname);
    const now = { method: req.method || 'GET', path: asked, since: Date.now() };
    answering.add(now);
    res.on('close', () => answering.delete(now));
    // A file of the build: kept for good. Another build's: none.
    const ofBuild = !!kept && asked.startsWith(kept);
    const path = ofBuild ? asked.slice(kept.length - 1) : asked;
    const headers = {
      'Content-Security-Policy': policy(host, hashes),
      'Cache-Control': ofBuild ? 'public, max-age=31536000, immutable' : 'no-cache',
      'X-Content-Type-Options': 'nosniff',
    };
    /** @param {string} type @param {string | Buffer} body */
    const send = (type, body) => {
      if (!tags.has(body)) tags.set(body, etag(body));
      const tag = /** @type {string} */ (tags.get(body));
      if (matches(req, tag)) {
        // As the service: a 304 carries no policy (request_checks.rs keeps the page's).
        res.writeHead(304, { 'Cache-Control': headers['Cache-Control'], 'X-Content-Type-Options': headers['X-Content-Type-Options'], ETag: tag });
        res.end();
        requests.push({ method: req.method || 'GET', path: asked, status: 304 });
        return;
      }
      res.writeHead(200, { ...headers, 'Content-Type': type, ETag: tag });
      res.end(body);
      requests.push({ method: req.method || 'GET', path: asked, status: 200 });
    };
    try {
      if (api && path.startsWith('/api/')) {
        const value = await api({ method: req.method || 'GET', path, query: new URL(req.url || '/', 'http://x').searchParams });
        const status = value === undefined ? 404 : value && typeof value === 'object' && REPLY in value ? Number(value[REPLY]) : 200;
        const out = value === undefined ? { error: 'not faked' } : status === 200 ? value : /** @type {{ body: unknown }} */ (value).body;
        res.writeHead(status, { ...headers, 'Cache-Control': 'no-store', 'Content-Type': 'application/json' });
        res.end(JSON.stringify(out ?? {}));
        requests.push({ method: req.method || 'GET', path, status });
        return;
      }
      if (asked.startsWith('/v/') && !ofBuild) throw new Error('another build');
      if (!ofBuild && (path === '/' || path === '/index.html')) {
        send(TYPES['.html'], index);
        return;
      }
      if (ofBuild && joining && path === '/app.css') {
        if (!read.has('joined app.css')) {
          const text = await joinSheets(await readFile(join(root, 'app.css'), 'utf8'), (sheet) => readFile(join(root, sheet.replace(/^\//, '')), 'utf8'));
          read.set('joined app.css', Buffer.from(text));
        }
        send(TYPES['.css'], /** @type {Buffer} */ (read.get('joined app.css')));
        return;
      }
      if (Object.hasOwn(files, path)) {
        send(TYPES[extname(path)] || 'text/plain', files[path]);
        return;
      }
      const file = normalize(join(root, path));
      if (!file.startsWith(normalize(root + sep)) || path.startsWith('/api/')) throw new Error('not here');
      if (!read.has(file)) read.set(file, await readFile(file));
      send(TYPES[extname(file)] || 'application/octet-stream', /** @type {Buffer} */ (read.get(file)));
    } catch {
      res.writeHead(404, { ...headers, 'Cache-Control': 'no-cache', 'Content-Type': 'text/plain' });
      res.end('not found');
      requests.push({ method: req.method || 'GET', path: asked, status: 404 });
    }
  });
  // Its connections stay open while idle, as the service's do: closing them after a while
  // races a request sent on one just then (ECONNRESET), which Node's fetch doesn't send again.
  server.keepAliveTimeout = 0;
  await new Promise((ok) => server.listen(0, '127.0.0.1', () => ok(undefined)));
  const addr = /** @type {import('node:net').AddressInfo} */ (server.address());
  return { url: `http://127.0.0.1:${addr.port}`, requests, answering, close: () => new Promise((ok) => server.close(() => ok(undefined))) };
}

/**
 * @typedef {{ requests: { method: string, path: string, status: number }[],
 *   answering: Set<{ method: string, path: string, since: number }> }} Seen What a test's server saw.
 * @typedef {{ open: Map<import('playwright-core').Request, { since: number, seen: number }>, failed: { at: number, text: string }[],
 *   held: Set<import('playwright-core').Request>, routed: WeakSet<import('playwright-core').Request>,
 *   fetching: Set<import('playwright-core').Request>, started: number, loaded: number, problems: string[], site?: Seen }} Net
 */
/** @type {WeakMap<import('playwright-core').Page, Net>} */
const watched = new WeakMap();

/**
 * Keeps, for describePage(), every request of `page` on its way (and how far the
 * server's list was then), those that failed with the browser's reason, those the
 * test's routes took (`routed`) and hold (`held`), and those Node fetches for it
 * (`fetching`, throughNode()): the routes add and remove them.
 * @param {import('playwright-core').Page} page @param {string[]} problems @param {Seen} [site]
 */
export function watch(page, problems, site) {
  /** @type {Net} */
  const net = { open: new Map(), failed: [], held: new Set(), routed: new WeakSet(), fetching: new Set(), started: Date.now(), loaded: Date.now(), problems, site };
  page.on('request', (r) => {
    net.open.set(r, { since: Date.now(), seen: site?.requests.length ?? 0 });
    if (r.isNavigationRequest() && r.frame() === page.mainFrame()) net.loaded = Date.now();
  });
  page.on('requestfinished', (r) => net.open.delete(r));
  page.on('requestfailed', (r) => {
    net.open.delete(r);
    net.failed.push({ at: Date.now(), text: `${r.method()} ${r.url()}: ${r.failure()?.errorText}` });
  });
  watched.set(page, net);
  return net;
}

/**
 * What a page holds and waits for, as words for a failed wait's error: its address
 * and state, what #main holds and how far the website's start came (by what it
 * leaves in the page), what it recorded as wrong, and every request still on its
 * way or failed, which of them a route holds and what the server saw of them.
 * @param {import('playwright-core').Page} page
 */
export async function describePage(page) {
  const net = watched.get(page);
  const t0 = net?.started ?? Date.now();
  const at = (/** @type {number} */ ms) => `${((ms - t0) / 1000).toFixed(1)}s`;
  const made = new Date(t0 - new Date(t0).getTimezoneOffset() * 60000).toISOString().slice(11, 23);
  const lines = [`-- the page at ${at(Date.now())} after it was made (${made})${page.isClosed() ? ', closed' : ''}: ${page.url()}`];
  /** @type {unknown} */
  let inside;
  try {
    inside = await Promise.race([
      page.evaluate(() => {
        const el = (/** @type {Element} */ e) => `${e.tagName.toLowerCase()}${e.id ? `#${e.id}` : ''}${[...e.classList].map((c) => `.${c}`).join('')}${/** @type {HTMLElement} */ (e).hidden ? ' [hidden]' : ''}`;
        const nav = /** @type {PerformanceNavigationTiming | undefined} */ (performance.getEntriesByType('navigation')[0]);
        const res = /** @type {PerformanceResourceTiming[]} */ (performance.getEntriesByType('resource'));
        const main = document.querySelector('#main');
        return {
          readyState: document.readyState,
          'its clock': `${Math.round(performance.now())} ms; DOMContentLoaded ${Math.round(nav?.domContentLoadedEventEnd ?? 0)}, load ${Math.round(nav?.loadEventEnd ?? 0)}`,
          html: `lang="${document.documentElement.lang}" ${JSON.stringify({ ...document.documentElement.dataset })}`,
          '#main': main ? [...main.children].map(el).join(', ') || '(empty)' : '(none)',
          '#boot': document.querySelector('#boot')?.outerHTML.slice(0, 300) ?? '(none)',
          shell: `cd-app ${document.querySelector('cd-app') ? 'there' : 'missing'}, ${customElements.get('cd-app') ? 'defined' : 'not defined'}`,
          // How far js/main.js came: the words in the frame (after the language), the banners' name (startShell), the Now block (after a page).
          start: `skip "${document.querySelector('.skip')?.textContent?.trim() ?? ''}", #toasts label "${document.querySelector('#toasts')?.getAttribute('aria-label') ?? ''}", `
            + `cd-banners label "${document.querySelector('cd-banners')?.getAttribute('aria-label') ?? ''}", cd-now ${customElements.get('cd-now') ? 'defined' : 'not defined'}`,
          'resources done': `${res.length}, the last: ${res.slice(-6).map((r) => `${r.name.replace(location.origin, '')} @${Math.round(r.responseEnd)}`).join(', ')}`,
        };
      }),
      new Promise((ok) => { setTimeout(() => ok('(no answer in 3 s)'), 3000).unref(); }),
    ]);
  } catch (e) {
    inside = `(can't ask it: ${e instanceof Error ? e.message.split('\n')[0] : e})`;
  }
  if (inside && typeof inside === 'object') for (const [k, v] of Object.entries(inside)) lines.push(`  ${k}: ${v}`);
  else lines.push(`  ${inside}`);
  if (!net) return `${lines.join('\n')}\n  (its requests weren't watched)`;
  lines.push(`  problems: ${net.problems.length ? net.problems.join(' | ') : 'none'}`);
  lines.push(`  requests on their way: ${net.open.size || 'none'}`);
  for (const [r, { since, seen }] of net.open) {
    const path = new URL(r.url()).pathname;
    const answering = [...net.site?.answering ?? []].find((a) => a.method === r.method() && a.path === path);
    const answered = net.site?.requests.slice(seen).filter((a) => a.method === r.method() && a.path === path) ?? [];
    const server = net.held.has(r) ? '; the test\'s route holds it' : net.routed.has(r) ? '; the test\'s route answered it'
      : !net.site || !r.url().startsWith('http') ? ''
      : `${net.fetching.has(r) ? '; Node fetches it' : ''}${answering ? `; the server is answering it since ${at(answering.since)}`
        : answered.length ? `; the server answered it ${answered.map((a) => a.status).join(', ')}` : '; the server never saw it'}`;
    lines.push(`    ${at(since)} ${r.method()} ${r.url()} (${r.resourceType()})${server}`);
  }
  const failed = net.failed.filter((f) => f.at >= net.loaded), before = net.failed.length - failed.length;
  lines.push(`  failed since it was last loaded (${at(net.loaded)}): ${failed.length ? failed.map((f) => `${at(f.at)} ${f.text}`).join(' | ') : 'none'}${before ? `; ${before} before` : ''}`);
  const busy = [...net.site?.answering ?? []];
  if (busy.length) lines.push(`  the server still answering: ${busy.map((a) => `${a.method} ${a.path} since ${at(a.since)}`).join(', ')}`);
  return lines.join('\n');
}

/**
 * Has `page` get what it asks of the server at `url` (but the API, which the tests
 * route) through Node, not the browser's network. Chromium drops every request still
 * waiting for a connection when this machine's addresses change (a container that
 * starts or stops beside the tests: net::ERR_NETWORK_CHANGED), and a module that never
 * comes leaves the page unstarted for good. Routing keeps the browser's cache out of it,
 * as every route does.
 * @param {import('playwright-core').Page} page @param {string} url @param {string[]} problems
 */
export async function throughNode(page, url, problems) {
  const origin = new URL(url).origin;
  await page.route((u) => u.origin === origin && !u.pathname.startsWith('/api/'), async (route) => {
    const fetching = watched.get(page)?.fetching, req = route.request();
    fetching?.add(req);
    try {
      let response;
      try {
        response = await route.fetch();
      } catch (e) {
        problems.push(`not fetched: ${req.url()}: ${e instanceof Error ? e.message.split('\n')[0] : e}`);
        await route.abort('failed').catch(() => {});
        return;
      }
      // The page may be gone meanwhile.
      await route.fulfill({ response }).catch(() => {});
    } finally {
      fetching?.delete(req);
    }
  });
}

/**
 * A page's first wait after it opens: when it fails, the error says what the page
 * held then (describePage()).
 * @template T @param {import('playwright-core').Page} page @param {() => Promise<T>} wait
 */
export async function firstWait(page, wait) {
  try {
    return await wait();
  } catch (e) {
    throw new Error(`${e instanceof Error ? e.message : e}\n${await describePage(page)}`, { cause: e });
  }
}

/**
 * A browser, a server for web/ with the test entry, and pages that record every
 * console error, uncaught error and content security policy violation, get the
 * server's files through Node (throughNode()) and say what they held when a first
 * wait fails (firstWait()). With `build`, the files also come from the build's
 * address, as the service's compiled-in ones do (serve()).
 * @param {{ root?: string, boot?: string, files?: Record<string, string>, build?: string }} [opts]
 */
export async function start({ root = WEB, boot = '/test/browser/boot.js', files = {}, build } = {}) {
  const pw = await findPlaywright();
  const executablePath = findChromium();
  if (!pw || !executablePath) throw new Error(await missing());
  // In English whatever the computer's language is: the tests compare dates and numbers.
  const env = { ...process.env, LANG: 'en_US.UTF-8', LC_ALL: 'en_US.UTF-8', LANGUAGE: 'en_US' };
  const browser = await pw.chromium.launch({ executablePath, env, args: ['--disable-gpu', '--force-color-profile=srgb'] });
  const site = await serve({ root, boot, files, build });
  return {
    browser,
    url: site.url,
    /** What the browser asked the server for (its method and path), with each answer’s status. */
    requests: site.requests,
    /**
     * @param {{ width?: number, height?: number, scheme?: 'light' | 'dark', api?: Record<string, unknown>, touch?: boolean, stored?: Record<string, unknown> }} [opts]
     *   `api`: answers by path (`/api/sensors`): a value (sent as JSON) or a
     *   function of the request (its result is sent; it may be a promise, or a
     *   `reply()` with another status). The function gets the method, the path,
     *   the body (JSON, else text), the query and Playwright's request.
     *   `touch`: a touch screen, so `(pointer: coarse)` matches.
     *   `stored`: what this browser keeps before the page starts (`core.js`'s
     *   storage, its keys without the `candela.` prefix).
     */
    async page({ width = 1280, height = 900, scheme = 'light', api = {}, touch = false, stored = {} } = {}) {
      const context = await browser.newContext({ viewport: { width, height }, colorScheme: scheme, reducedMotion: 'reduce', hasTouch: touch });
      const page = await context.newPage();
      /** @type {string[]} */
      const problems = [];
      /** @type {{ method: string, path: string, body: unknown }[]} */
      const calls = [];
      page.on('console', (m) => { if (m.type() === 'error' || m.type() === 'warning') problems.push(`console ${m.type()}: ${m.text()}`); });
      page.on('pageerror', (e) => problems.push(`uncaught: ${e.message}`));
      const net = watch(page, problems, site);
      // Chromium 141 now and then crashes after its accessibility tree was read: said at
      // once, as whatever waits for the page would only run out of time.
      page.on('crash', () => {
        console.log(`# The browser's page crashed at ${page.url()} (Chromium itself, not the website): run the test again.`);
        context.close().catch(() => {});
      });
      if (Object.keys(stored).length) {
        await page.addInitScript((kept) => {
          for (const [k, v] of Object.entries(kept)) localStorage.setItem(`candela.${k}`, JSON.stringify(v));
        }, stored);
      }
      await page.addInitScript(() => {
        document.addEventListener('securitypolicyviolation', (e) => {
          console.error(`CSP violation: ${e.violatedDirective} ${e.blockedURI} ${e.sourceFile}:${e.lineNumber}`);
        });
      });
      await throughNode(page, site.url, problems);
      await page.route('**/api/**', async (route) => {
        const req = route.request();
        net.held.add(req);
        net.routed.add(req);
        try { await answerRoute(route, req); } finally { net.held.delete(req); }
      });
      return { page, context, problems, calls };

      /** @param {import('playwright-core').Route} route @param {import('playwright-core').Request} req */
      async function answerRoute(route, req) {
        const url = new URL(req.url());
        const path = url.pathname;
        let body;
        try { body = req.postDataJSON(); } catch { body = req.postData(); }
        calls.push({ method: req.method(), path, body });
        const answer = api[`${req.method()} ${path}`] ?? api[path];
        if (answer === undefined) {
          problems.push(`not faked: ${req.method()} ${path}`);
          await route.fulfill({ status: 404, contentType: 'application/json', body: '{"error":"not faked"}' });
          return;
        }
        const value = typeof answer === 'function' ? await answer({ method: req.method(), path, body, query: url.searchParams, request: req }) : answer;
        if (value && typeof value === 'object' && RAW in value) {
          await route.fulfill({ status: 200, contentType: String(value[RAW]), headers: { 'Cache-Control': 'no-store', .../** @type {any} */ (value).headers }, body: Buffer.from(/** @type {any} */ (value).body) });
          return;
        }
        if (value && typeof value === 'object' && TAG in value) {
          await route.fulfill({ status: 200, contentType: 'application/json', headers: { ETag: String(value[TAG]) }, body: JSON.stringify(/** @type {any} */ (value).body) });
          return;
        }
        const status = value && typeof value === 'object' && REPLY in value ? Number(value[REPLY]) : 200;
        const out = status === 200 ? value : /** @type {{ body: unknown }} */ (value).body;
        await route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(out ?? {}) });
      }
    },
    async close() {
      await browser.close();
      await site.close();
    },
  };
}

/**
 * Opens an address of the website (`#/kit`) and waits until the page is there.
 * @param {import('playwright-core').Page} page
 * @param {string} base
 * @param {string} hash
 * @param {string} ready A selector that shows the page has rendered.
 */
export async function open(page, base, hash, ready) {
  await page.goto(`${base}/${hash}`);
  await page.waitForSelector(ready);
}

/**
 * Every control in the page's accessibility tree that has no name: buttons,
 * fields, switches, sliders, tabs, radio buttons, check boxes, lists to pick from.
 * @param {import('playwright-core').Page} page
 */
export async function unnamedControls(page) {
  const cdp = await page.context().newCDPSession(page);
  const { nodes } = await cdp.send('Accessibility.getFullAXTree');
  await cdp.detach();
  const roles = new Set(['button', 'textbox', 'searchbox', 'combobox', 'checkbox', 'switch', 'slider', 'spinbutton', 'tab', 'radio', 'link', 'radiogroup', 'tablist', 'dialog']);
  return nodes
    .filter((n) => !n.ignored && roles.has(n.role?.value) && !String(n.name?.value ?? '').trim())
    .map((n) => `${n.role?.value} (backend node ${n.backendDOMNodeId})`);
}

/**
 * The controls a finger can't hit well, on a page with a touch screen: what it reaches is
 * less than 44 × 44 px. A control's target is the control, the label around it, or the box
 * it sits in (a field with its buttons); a small one may reach further with a
 * pseudo-element, which counts from its padding box. Then nothing else may lie over the
 * edges of that square: elementFromPoint tests the 1 × 1 px square whose corner is the
 * point (Chromium), so the probes sit on the first and the last pixel of each side, and
 * two 44 px targets that touch don't count as one over the other.
 * @param {import('playwright-core').Page} page
 * @param {{ within?: string, except?: string }} [o]  Selectors: where to look, and what to leave out.
 * @returns {Promise<{ count: number, small: string[] }>}  `count`: how many were looked at.
 */
export async function smallTargets(page, { within = 'body', except = '' } = {}) {
  const count = await page.evaluate(({ roots, leave }) => {
    for (const el of document.querySelectorAll('[data-touch]')) el.removeAttribute('data-touch');
    const sel = 'button, a[href], input, select, textarea, [role="button"], [role="tab"], [role="switch"], [role="slider"]';
    const all = [...document.querySelectorAll(roots)].flatMap((r) => [...r.querySelectorAll(sel)]).filter((el) => {
      // Not for a finger: hidden ones (a file input behind its button, the
      // keyboard's way into a colour area), and links and private words in a sentence.
      if (el.closest('[aria-hidden="true"], .vh, [hidden], [inert]')) return false;
      if (el.localName === 'a' && el.closest('p, cd-prose, .kit-banner-text')) return false;
      if (el.closest('cd-secret[parts]')) return false;
      if (leave && el.closest(leave)) return false;
      // In a folded list it has a size, and isn't there.
      if (!el.checkVisibility()) return false;
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    });
    all.forEach((el, i) => el.setAttribute('data-touch', String(i)));
    return all.length;
  }, { roots: within, leave: except });
  /** @type {string[]} */
  const small = [];
  for (let i = 0; i < count; i++) {
    const miss = await page.evaluate((n) => {
      const el = /** @type {HTMLElement} */ (document.querySelector(`[data-touch="${n}"]`));
      const target = el.closest('label, .kit-box') ?? el;
      target.scrollIntoView({ block: 'center', inline: 'nearest' });
      const r = target.getBoundingClientRect();
      let [left, top, right, bottom] = [r.left, r.top, r.right, r.bottom];
      const own = getComputedStyle(target);
      for (const which of ['::before', '::after']) {
        const p = getComputedStyle(target, which);
        if (p.content === 'none' || p.position !== 'absolute' || p.pointerEvents === 'none' || own.position === 'static') continue;
        left = Math.min(left, r.left + parseFloat(own.borderLeftWidth) + parseFloat(p.left));
        top = Math.min(top, r.top + parseFloat(own.borderTopWidth) + parseFloat(p.top));
        right = Math.max(right, r.right - parseFloat(own.borderRightWidth) - parseFloat(p.right));
        bottom = Math.max(bottom, r.bottom - parseFloat(own.borderBottomWidth) - parseFloat(p.bottom));
      }
      const [w, h] = [right - left, bottom - top];
      const cx = (left + right) / 2;
      const cy = (top + bottom) / 2;
      const missed = [[cx - 22, cy, 'left'], [cx + 21, cy, 'right'], [cx, cy - 22, 'top'], [cx, cy + 21, 'bottom']]
        .filter(([x, y]) => {
          const at = document.elementFromPoint(/** @type {number} */ (x), /** @type {number} */ (y));
          return !at || !(target.contains(at) || at === target);
        })
        .map(([x, y, side]) => {
          const at = document.elementFromPoint(/** @type {number} */ (x), /** @type {number} */ (y));
          return `${side} (${at ? `${at.localName}.${String(at.className).split(' ')[0]}` : 'nothing'})`;
        });
      if (w < 43.99) missed.unshift('narrow');
      if (h < 43.99) missed.unshift('low');
      if (!missed.length) return '';
      let host = el;
      while (host.parentElement && !host.localName.startsWith('cd-')) host = host.parentElement;
      const name = el.getAttribute('aria-label') || el.textContent?.trim().slice(0, 24) || el.getAttribute('type') || el.localName;
      return `${host.localName} "${name}" ${Math.round(w * 10) / 10}×${Math.round(h * 10) / 10}: ${missed.join(', ')}`;
    }, i);
    if (miss) small.push(miss);
  }
  return { count, small };
}

/**
 * What is wrong with the packed grids (<cd-grid pack>) on the page: children
 * lying over each other, or a space under a child that isn't the grid's gap.
 * Empty when nothing is.
 * @param {import('playwright-core').Page} page
 */
export async function packProblems(page) {
  return page.evaluate(() => {
    /** @param {Element} el */
    const name = (el) => (el.getAttribute('heading') ?? el.textContent ?? '').trim().slice(0, 40);
    const found = [];
    for (const grid of document.querySelectorAll('cd-grid[pack]')) {
      const gap = parseFloat(getComputedStyle(grid).columnGap);
      const kids = [...grid.children].map((el) => ({ el, r: el.getBoundingClientRect() })).filter((k) => k.r.height > 0);
      for (const [i, a] of kids.entries()) {
        for (const b of kids.slice(i + 1)) {
          const across = a.r.left < b.r.right - 0.5 && b.r.left < a.r.right - 0.5;
          if (across && a.r.top < b.r.bottom - 0.5 && b.r.top < a.r.bottom - 0.5) found.push(`${name(a.el)} lies over ${name(b.el)}`);
        }
        // The next one down in the same column starts one gap under it.
        const under = kids.filter((b) => Math.abs(b.r.left - a.r.left) < 0.5 && b.r.top > a.r.top).sort((x, y) => x.r.top - y.r.top)[0];
        const space = under && under.r.top - a.r.bottom;
        if (under && (space < gap - 0.5 || space > gap + 1.5)) found.push(`${name(under.el)} is ${space.toFixed(1)} px under ${name(a.el)}, not ${gap}`);
      }
    }
    return found;
  });
}

/**
 * The names that two or more buttons of the page have (what a screen reader says
 * of each), with how many: "Remove" five times can't tell which one goes.
 * Hidden ones don't count.
 * @param {import('playwright-core').Page} page
 * @returns {Promise<Record<string, number>>}
 */
export async function sameNamedButtons(page) {
  const cdp = await page.context().newCDPSession(page);
  const { nodes } = await cdp.send('Accessibility.getFullAXTree');
  await cdp.detach();
  /** @type {Record<string, number>} */
  const count = {};
  for (const n of nodes) {
    const name = String(n.name?.value ?? '').trim();
    if (n.ignored || n.role?.value !== 'button' || !name) continue;
    count[name] = (count[name] ?? 0) + 1;
  }
  return Object.fromEntries(Object.entries(count).filter(([, k]) => k > 1));
}
