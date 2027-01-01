// The device search on the website's front page (site/static/site.js), on the site
// as it is built: more than eight models found can all be shown, what Candela
// doesn't drive comes last, and nothing found names the whole list.
import { describe, test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { findChromium, findPlaywright, skipReason } from './harness.js';

const skip = await skipReason();
const REPO = fileURLToPath(new URL('../../../', import.meta.url));
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml' };

describe('the device search on the website', { skip }, () => {
  /** @type {string} */ let dir;
  /** @type {any} */ let browser;
  /** @type {any} */ let page;
  /** @type {string[]} */ const missing = [];
  before(async () => {
    dir = mkdtempSync(join(tmpdir(), 'candela-site-'));
    execFileSync('node', [join(REPO, 'site/build.mjs'), dir], { cwd: REPO, stdio: 'ignore' });
    const pw = /** @type {any} */ (await findPlaywright());
    browser = await pw.chromium.launch({ executablePath: findChromium() });
    page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    await page.route('http://site.test/**', (/** @type {any} */ r) => {
      let p = new URL(r.request().url()).pathname;
      if (p.endsWith('/')) p += 'index.html';
      const f = join(dir, p);
      if (!existsSync(f)) { missing.push(p); return r.fulfill({ status: 404, body: '' }); }
      return r.fulfill({ body: readFileSync(f), contentType: TYPES[/** @type {keyof TYPES} */ (extname(f))] || 'application/octet-stream' });
    });
    await page.goto('http://site.test/');
    await page.locator('#devices').scrollIntoViewIfNeeded();
    await page.locator('#devices tbody tr td b').first().waitFor();
  });
  after(async () => {
    await browser?.close();
    if (dir) rmSync(dir, { recursive: true, force: true });
  });

  /** @param {string} words */
  const search = async (words) => {
    await page.locator('#devices input').fill(words);
    return {
      told: await page.locator('#devices [aria-live]').innerHTML(),
      rows: await page.locator('#devices tbody tr:not([aria-hidden])').count(),
      states: await page.locator('#devices tbody tr:not([aria-hidden]) td:last-child').allTextContents(),
      more: await page.locator('#devices .all').isVisible() ? await page.locator('#devices .all').textContent() : null,
    };
  };

  test('the front page has every file it asks for, and draws the on-screen display in the screens’ font', async () => {
    await page.waitForFunction(() => [...document.fonts].some((f) => f.family.includes('Candela Screen') && f.status === 'loaded'));
    assert.deepEqual(missing, []);
  });

  test('more than eight found: the first eight, and a button that shows them all', async () => {
    const lianli = await search('lian li');
    const n = Number(/^(\d+) models, the first 8:$/.exec(lianli.told)?.[1]);
    assert.ok(n > 8, lianli.told);
    assert.deepEqual([lianli.rows, lianli.more], [8, `Show all ${n}`]);
    await page.locator('#devices .all').click();
    const all = { rows: await page.locator('#devices tbody tr').count(), told: await page.locator('#devices [aria-live]').textContent() };
    assert.deepEqual(all, { rows: n, told: `${n} models` });
    assert.equal(await page.locator('#devices .all').isVisible(), false);
    // Another search starts with eight again.
    assert.equal((await search('kraken')).rows, 8);
  });

  test('what Candela does not drive comes after what it drives', async () => {
    const { states } = await search('nzxt');
    const known = states.indexOf('Known');
    assert.ok(known === -1 || states.slice(known).every((s) => s === 'Known'), states.join(', '));
    await page.locator('#devices .all').click();
    const every = await page.locator('#devices tbody td:last-child').allTextContents();
    assert.ok(every.includes('Known'), 'NZXT has a model it does not drive');
    assert.ok(every.slice(every.indexOf('Known')).every((s) => s === 'Known'), every.join(', '));
  });

  test('nothing found names the page with the whole list', async () => {
    const { told, rows, more } = await search('qqzzxx');
    assert.match(told, /^Nothing by that name\. Check the spelling\. Or look in <a href="http:\/\/site\.test\/docs\/devices-list\/">the whole list<\/a>\.$/);
    assert.deepEqual([rows, more], [0, null]);
  });
});
