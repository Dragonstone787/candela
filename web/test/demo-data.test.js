// What the demo carries (web/demo/data/, recorded by scripts/record-demo.sh) and how it is
// built: nothing of the PC it was recorded on, an answer for every GET route the service
// has, and nothing of the demo in Candela itself.
import { describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import { DemoService } from '../demo/service.js';
import { ROUTES } from '../demo/routes.js';
import { asVersion, assets, cargoVersion, demoPage } from '../demo/tools/build.js';
import { OWN_FILES, PLAN } from '../demo/tools/plan.js';
import { privateIn, thisMachine } from '../demo/tools/privacy.js';
import { getRoutes } from '../demo/tools/routes.js';

const DATA = new URL('../demo/data/', import.meta.url);
const read = (/** @type {string} */ name) => readFileSync(new URL(name, DATA), 'utf8');
const api = JSON.parse(read('api.json'));
const RECORD = 'web/demo/tools/plan.js says what the demo makes of each GET route; then record again: scripts/record-demo.sh';

describe('the recorded data', () => {
  test('has nothing private in it', () => {
    const machine = thisMachine();
    /** @type {string[]} */
    const found = [];
    for (const [path, k] of Object.entries(api)) found.push(...privateIn(k.file ? JSON.parse(read(k.file)) : k, machine, path));
    assert.deepEqual(found, []);
  });

  test('the graphics cards don’t say how they were recorded', () => {
    const gpu = api['/api/gpu'].is;
    assert.deepEqual([gpu.notes, gpu.start_switch], [[], null]);
  });

  test('that check finds what it should', () => {
    const at = (/** @type {unknown} */ v, /** @type {[string, string][]} */ machine = []) => privateIn({ a: [v] }, machine).length;
    for (const v of ['/home/jo/x', 'C:\\Users\\Jo\\AppData', '192.168.1.20', '100.64.3.2:7733', 'fe80::1ff:fe23:4567:890a', '00:1a:2b:3c:4d:5e', '4f1c2a9b8e7d6c5b4f1c2a9b8e7d6c5b', 'GPU-afc4d0e5-1111-2222-3333-444455556666', 'jo@example.org', '2026-12-24T10:00:00Z', 1_766_500_000_000]) assert.ok(at(v) > 0, `${v}`);
    for (const v of ['127.0.0.1:8085', '%APPDATA%\\candela', '#ff8800', '1.2.3', 'virtual:aio', 42]) assert.equal(at(v), 0, `${v}`);
    assert.ok(at('The PC BATTLESTATION is on', [['this machine’s name', 'battlestation']]) > 0);
  });

  test('knows every GET route of the service', () => {
    assert.deepEqual(getRoutes().filter((r) => !Object.hasOwn(PLAN, r)), [], `new routes: ${RECORD}`);
    assert.deepEqual(Object.keys(PLAN).filter((r) => !getRoutes().includes(r)), [], `routes that are gone: ${RECORD}`);
  });

  test('answers all of them but those left out on purpose', async () => {
    const s = new DemoService({ api: JSON.stringify(api), load: async (f) => JSON.parse(read(f)), storage: null, notHere: () => 'no' });
    // The live connection is a class of its own (live.js).
    const live = Object.entries(PLAN).filter(([r, how]) => 'live' in how && r !== '/api/live').map(([r]) => r);
    for (const r of live) assert.ok(ROUTES.some(([m, p]) => m === 'GET' && p.test(r.replaceAll(/\{\w+\}/g, 'x'))), `${r} is worked out in the browser`);
    for (const r of Object.keys(PLAN).filter((x) => 'keep' in PLAN[x])) assert.ok(api[r], `${r} is recorded`);
    // What is made up is what the recorder writes, not a line put into its file by hand.
    for (const [r, how] of Object.entries(PLAN)) if ('made' in how) assert.deepEqual(api[r]?.is, how.made((p) => api[p].is), `${r}: ${RECORD}`);
    for (const path of Object.keys(api)) {
      const a = await s.answer('GET', path);
      assert.equal(a.status, api[path].status ?? 200, path);
      assert.notEqual(a.body, undefined, path);
    }
    assert.deepEqual(s.unknown, []);
  });

  test('no file is left over', () => {
    const named = Object.values(api).flatMap((k) => (k.file ? [k.file] : []));
    assert.deepEqual(readdirSync(DATA).sort(), ['api.json', ...OWN_FILES, ...named].sort());
  });
});

describe('Candela and its demo', () => {
  const web = (/** @type {string} */ p) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');

  test('Candela carries nothing of the demo', async () => {
    const files = await assets();
    assert.deepEqual(files.filter((f) => f.includes('demo')), []);
    for (const f of files) assert.doesNotMatch(web(f), /demo\/(?:demo|service|live|data)\b|candelaDemo/, f);
  });

  test('the demo’s page: nothing from the root of the server, a strict policy, the demo before the website', () => {
    const page = demoPage(web('index.html'), ['js/main.js', 'demo/demo.js']);
    assert.doesNotMatch(page, /\b(?:href|src)="\//);
    const policy = /Content-Security-Policy" content="([^"]+)"/.exec(page)?.[1] ?? '';
    assert.match(policy, /^default-src 'self'; script-src 'self'(?: 'sha256-[^']+')+; style-src 'self';/);
    // Its inline scripts (the look before the sheet, and the start that lost a file), each by its hash.
    const inline = [...page.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((m) => `'sha256-${createHash('sha256').update(m[1]).digest('base64')}'`);
    assert.equal(inline.length, 2);
    assert.equal(/script-src ([^;]+);/.exec(policy)?.[1], ["'self'", ...inline].join(' '));
    assert.doesNotMatch(policy, /unsafe|https?:|ws:|\*/);
    assert.ok(page.indexOf('src="demo/demo.js"') > page.indexOf('Content-Security-Policy') && page.indexOf('src="demo/demo.js"') < page.indexOf('src="js/main.js"'));
    assert.equal(page.match(/<script type="module"/g)?.length, 2);
  });
});

test('the built demo calls itself the version in Cargo.toml', async () => {
  const v = await cargoVersion();
  assert.match(v, /^\d+\.\d+\.\d+/);
  const text = JSON.stringify({ '/api/status': { is: { version: '0.1.0-beta.1' } }, '/api/update': { is: { current: '0.1.0-beta.1' } } });
  assert.deepEqual(JSON.parse(asVersion(text, v)), { '/api/status': { is: { version: v } }, '/api/update': { is: { current: v } } });
});
