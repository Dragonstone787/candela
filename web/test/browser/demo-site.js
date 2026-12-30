// @ts-check
// The demo (web/demo/) as it is published, for its browser tests: built into a folder of
// its own and served as plain files under /candela/demo/, as GitHub Pages does.

import { createServer } from 'node:http';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { extname, join } from 'node:path';
import { gzipSync } from 'node:zlib';
import { build } from '../../demo/tools/build.js';
import { findChromium, findPlaywright, missing, watch } from './harness.js';

const UNDER = '/candela/demo/';
const TYPES = /** @type {Record<string, string>} */ ({ '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.json': 'application/json' });

export async function startDemo() {
  const pw = await findPlaywright(), executablePath = findChromium();
  if (!pw || !executablePath) throw new Error(await missing());
  const dir = await mkdtemp(join(tmpdir(), 'candela-demo-'));
  await build(dir);
  /** What the server answered, and what it is answering (describePage()). @type {import('./harness.js').Seen} */
  const seen = { requests: [], answering: new Set() };
  const server = createServer(async (req, res) => {
    const path = decodeURIComponent(new URL(req.url ?? '/', 'http://x').pathname);
    const now = { method: req.method ?? 'GET', path, since: Date.now() };
    seen.answering.add(now);
    res.on('close', () => { seen.answering.delete(now); seen.requests.push({ method: now.method, path, status: res.statusCode }); });
    try {
      if (!path.startsWith(UNDER) || path.includes('..')) throw new Error('outside');
      const name = path.slice(UNDER.length) || 'index.html', body = gzipSync(await readFile(join(dir, name)));
      res.writeHead(200, { 'Content-Type': TYPES[extname(name)] ?? 'application/octet-stream', 'Content-Encoding': 'gzip', 'Content-Length': body.length, 'Cache-Control': 'max-age=600' });
      res.end(body);
    } catch {
      res.writeHead(404).end();
    }
  });
  await new Promise((ok) => { server.listen(0, '127.0.0.1', () => ok(undefined)); });
  const origin = `http://127.0.0.1:${/** @type {import('node:net').AddressInfo} */ (server.address()).port}`;
  const browser = await pw.chromium.launch({ executablePath, args: ['--disable-gpu', '--force-color-profile=srgb'] });
  return {
    url: origin + UNDER,
    /** A file of the demo by its address, as it was built. @param {string} url */
    file: (url) => readFile(join(dir, decodeURIComponent(new URL(url).pathname).slice(UNDER.length)), 'utf8'),
    /** @param {{ width?: number, height?: number, scheme?: 'light' | 'dark', touch?: boolean, language?: string }} [o] */
    async page({ width = 1440, height = 900, scheme = 'light', touch = false, language = 'en-GB' } = {}) {
      const context = await browser.newContext({ viewport: { width, height }, colorScheme: scheme, hasTouch: touch, locale: language });
      const page = await context.newPage();
      page.setDefaultTimeout(8000);
      /** What went wrong, and every request to anywhere but the demo's own folder. @type {string[]} */
      const problems = [];
      page.on('console', (m) => { if (m.type() === 'error' || m.type() === 'warning') problems.push(`console ${m.type()}: ${m.text()}`); });
      page.on('pageerror', (e) => problems.push(`uncaught: ${e.message}`));
      // Its files come over the browser's network, with its cache, not through Node as the other
      // tests' do (harness.js, throughNode()): without the cache the many pages it opens take too
      // long. So a change of this machine's addresses can still fail a load
      // (net::ERR_NETWORK_CHANGED), and describePage() says so.
      watch(page, problems, seen);
      page.on('requestfailed', (r) => { if (r.failure()?.errorText !== 'net::ERR_ABORTED') problems.push(`failed: ${r.url()} ${r.failure()?.errorText}`); });
      let bytes = 0;
      page.on('response', (r) => {
        bytes += Number(r.headers()['content-length'] ?? 0);
        if (r.status() >= 400) problems.push(`${r.status()}: ${r.url()}`);
      });
      page.on('request', (r) => { if (!r.url().startsWith(origin + UNDER) && !/^(data|blob):/.test(r.url())) problems.push(`elsewhere: ${r.url()}`); });
      page.on('websocket', (w) => problems.push(`a real live connection: ${w.url()}`));
      return { page, context, problems, /** The bytes sent to it, compressed. */ sent: () => bytes };
    },
    async close() {
      await browser.close();
      server.closeAllConnections();
      await new Promise((ok) => { server.close(ok); });
      await rm(dir, { recursive: true });
    },
  };
}
