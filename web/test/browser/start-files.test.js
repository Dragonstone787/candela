// @ts-check
// A start that lost a file (index.html's inline script, js/main.js, core.js's reloadOnce):
// a module of the start or a sheet it needs that didn't come loads the page again by itself,
// at most three times in a row, then the words and one button; a page's module that didn't
// come loads the website again once; a start that had every file loads once and keeps
// nothing; a service that doesn't answer stays as it was. The files fail as the browser
// fails them when the network changes (route.abort), each at the moment the test names.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** A module of the start's graph (core.js imports it), a sheet app.css imports, and a page's module. */
const MODULE = '/js/kit/toast.js';
const SHEET = '/css/kit/meter.css';
const PAGE_MODULE = '/js/pages/devices.js';
const FAILED = /^console error: Failed to load resource: net::ERR_FAILED$/;

describe('a start that lost a file', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * The website, with `path` failed by the browser for its first `times` loads (Infinity:
   * every time) until `back()`; `loads` are the times the page itself was loaded. `gone`:
   * the service doesn't answer when it is asked whether it does (HEAD of the page).
   * @param {string} [path] @param {number} [times] @param {{ gone?: boolean }} [o]
   */
  async function site(path, times = 0, { gone = false } = {}) {
    const p = await h.page({ api: pretend() });
    await liveService(p.page);
    /** @type {number[]} */
    const loads = [];
    p.page.on('request', (r) => { if (r.isNavigationRequest() && r.frame() === p.page.mainFrame()) loads.push(Date.now()); });
    let failing = times;
    if (path) {
      await p.page.route(`**${path}`, async (route) => {
        if (failing > 0) {
          failing--;
          await route.abort('failed');
        } else await route.fallback();
      });
    }
    if (gone) await p.page.route((u) => u.pathname === '/', (route) => (route.request().method() === 'HEAD' ? route.abort('failed') : route.fallback()));
    /** What this browser keeps for the tab. */
    const kept = () => p.page.evaluate(() => Object.fromEntries(Object.entries(sessionStorage)));
    return { ...p, loads, kept, back: () => { failing = 0; } };
  }

  test('every file came: the page loads once and nothing is kept', async () => {
    const { page, problems, context, loads, kept } = await site();
    await page.goto(`${h.url}/#/devices`);
    await shows(page, 'devices');
    await until(page, () => document.readyState === 'complete');
    assert.equal(loads.length, 1);
    assert.deepEqual(await kept(), {});
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a file from elsewhere that fails in the page’s head, as a browser extension may put one there: the page loads once and shows', async () => {
    const { page, problems, context, loads, kept } = await site();
    // Put there once the start watches for lost files (index.html's inline script ran), long before the page has loaded.
    await page.addInitScript(() => {
      const put = () => {
        if (!document.head || !(/** @type {any} */ (window).candelaStart)) return false;
        const script = document.createElement('script');
        script.src = 'http://127.0.0.1:9/elsewhere.js';
        const sheet = document.createElement('link');
        sheet.rel = 'stylesheet';
        sheet.href = 'http://127.0.0.1:9/elsewhere.css';
        for (const el of [script, sheet]) el.addEventListener('error', () => { document.documentElement.dataset.elsewhereFailed = `${document.documentElement.dataset.elsewhereFailed ?? ''}${el.localName}:${document.readyState === 'complete' ? 'loaded' : 'loading'} `; });
        document.head.append(script, sheet);
        return true;
      };
      const seen = new MutationObserver(() => { if (put()) seen.disconnect(); });
      seen.observe(document, { childList: true, subtree: true });
    });
    await page.goto(`${h.url}/#/devices`);
    await shows(page, 'devices');
    await until(page, () => document.readyState === 'complete');
    // Both failed before the page had loaded, in its head: the moment the start watches.
    assert.deepEqual(await page.evaluate(() => (document.documentElement.dataset.elsewhereFailed ?? '').trim().split(' ').sort()), ['link:loading', 'script:loading']);
    assert.equal(loads.length, 1);
    assert.deepEqual(await kept(), {});
    assert.deepEqual(real(problems).filter((p) => !p.includes('elsewhere.')), []);
    await context.close();
  });

  test('a module of the start fails once: the page loads again by itself and shows, and no count is left', async () => {
    const { page, problems, context, loads, kept } = await site(MODULE, 1);
    await page.goto(`${h.url}/#/devices`);
    await shows(page, 'devices');
    assert.equal(loads.length, 2);
    assert.ok(loads[1] - loads[0] >= 300, `${loads[1] - loads[0]} ms before it loaded again`);
    await until(page, () => document.readyState === 'complete');
    assert.deepEqual(await kept(), {});
    assert.equal(real(problems).length, 1);
    assert.match(real(problems)[0], FAILED);
    await context.close();
  });

  test('a module of the start fails every time: three loads again, then the words and one button, no fourth; the button with the file back shows the page', async () => {
    const { page, problems, context, loads, kept, back } = await site(MODULE, Infinity);
    await page.goto(`${h.url}/#/devices`);
    const button = page.locator('#boot button');
    await button.waitFor({ timeout: 15000 });
    assert.equal(loads.length, 4);
    // A wait before each: 0.3 s, 1 s, 3 s.
    const waits = loads.slice(1).map((at, i) => at - loads[i]);
    assert.ok(waits[0] >= 300 && waits[1] >= 1000 && waits[2] >= 3000, `waits ${waits}`);
    assert.equal(await page.locator('#boot').innerText(), 'Candela’s page couldn’t be loaded\nLoad again');
    assert.equal(await button.getAttribute('type'), 'button');
    assert.deepEqual(await kept(), { 'candela.reloads': '3' });
    // Longer than the longest wait: no fourth.
    await page.waitForTimeout(3500);
    assert.equal(loads.length, 4);
    assert.equal(await page.locator('#boot').innerText(), 'Candela’s page couldn’t be loaded\nLoad again');
    assert.equal(real(problems).length, 4);
    for (const p of real(problems)) assert.match(p, FAILED);
    // The file is back: the button loads the page, which shows, and the count goes.
    back();
    await button.click();
    await shows(page, 'devices');
    assert.equal(loads.length, 5);
    await until(page, () => document.readyState === 'complete');
    assert.deepEqual(await kept(), {});
    assert.equal(real(problems).length, 4);
    await context.close();
  });

  test('a module of the start fails while the service doesn’t answer: no load again (the browser’s page), the words after the tries', async () => {
    const { page, problems, context, loads, kept } = await site(MODULE, Infinity, { gone: true });
    await page.goto(`${h.url}/#/devices`);
    assert.equal(await page.locator('#boot').innerText(), 'Connecting to Candela…');
    await page.locator('#boot button').waitFor({ timeout: 15000 });
    assert.equal(loads.length, 1);
    assert.equal(await page.locator('#boot').innerText(), 'Candela’s page couldn’t be loaded\nLoad again');
    assert.deepEqual(await kept(), { 'candela.reloads': '3' });
    assert.equal(real(problems).length, 4, real(problems).join('\n'));
    for (const p of real(problems)) assert.match(p, FAILED);
    await context.close();
  });

  test('a sheet the start imports fails once: the page loads again by itself, with the sheet', async () => {
    const { page, problems, context, loads, kept } = await site(SHEET, 1);
    await page.goto(`${h.url}/#/devices`);
    await shows(page, 'devices');
    assert.equal(loads.length, 2);
    const rules = await page.evaluate((s) => {
      /** @param {CSSStyleSheet} sheet @returns {CSSRule[]} */
      const all = (sheet) => [...sheet.cssRules].flatMap((r) => (r instanceof CSSImportRule && r.styleSheet ? [r, ...all(r.styleSheet)] : [r]));
      const rule = [...document.styleSheets].flatMap(all).find((r) => r instanceof CSSImportRule && r.href.endsWith(s.slice(1)));
      return rule instanceof CSSImportRule ? rule.styleSheet?.cssRules.length ?? 0 : -1;
    }, SHEET);
    assert.ok(rules > 0, `${rules} rules in ${SHEET}`);
    await until(page, () => document.readyState === 'complete');
    assert.deepEqual(await kept(), {});
    assert.equal(real(problems).length, 1);
    assert.match(real(problems)[0], FAILED);
    await context.close();
  });

  test('a sheet the start imports fails every time: the words stay, and the website, whose modules came, doesn’t start over them', async () => {
    const { page, problems, context, loads, kept } = await site(SHEET, Infinity);
    await page.goto(`${h.url}/#/devices`);
    await page.locator('#boot button').waitFor({ timeout: 15000 });
    assert.equal(loads.length, 4);
    // Its modules come and run (the words show as soon as the sheet failed), but it doesn't
    // start: given the time to, it draws no shell and no page, and the words stay.
    await until(page, () => !!customElements.get('cd-app'), undefined, 8000);
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).candelaStart), true);
    await page.waitForTimeout(1500);
    assert.equal(loads.length, 4);
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('#main > *')].map((e) => e.id || e.className)), ['boot']);
    assert.equal(await page.locator('#boot').innerText(), 'Candela’s page couldn’t be loaded\nLoad again');
    assert.equal(await page.locator('cd-banners').getAttribute('aria-label'), null);
    assert.deepEqual(await kept(), { 'candela.reloads': '3' });
    assert.equal(real(problems).length, 4);
    for (const p of real(problems)) assert.match(p, FAILED);
    await context.close();
  });

  test('a page’s module fails once: the website loads again by itself and the page shows', async () => {
    const { page, problems, context, loads, kept } = await site(PAGE_MODULE, 1);
    await page.goto(`${h.url}/#/devices`);
    await shows(page, 'devices');
    assert.equal(loads.length, 2);
    assert.ok(loads[1] - loads[0] >= 1000, `${loads[1] - loads[0]} ms before it loaded again`);
    assert.deepEqual(await kept(), {});
    assert.equal(real(problems).length, 2);
    assert.match(real(problems)[0], FAILED);
    assert.match(real(problems)[1], /^console warning: Candela: the devices page couldn't be loaded; loading the website again\./);
    await context.close();
  });

  test('a page’s module fails every time: one load again, then the page says so, and its button with the file back shows it', async () => {
    const { page, problems, context, loads, kept, back } = await site(PAGE_MODULE, Infinity);
    await page.goto(`${h.url}/#/devices`);
    await shows(page, 'unloaded');
    assert.equal(loads.length, 2);
    // Longer than the wait before loading again: once only.
    await page.waitForTimeout(1500);
    assert.equal(loads.length, 2);
    assert.deepEqual(await kept(), { 'candela.page-reload': 'devices' });
    assert.ok(real(problems).some((p) => p.includes('the devices page couldn\'t be loaded.')), real(problems).join('\n'));
    back();
    await page.locator('.page-unloaded').getByRole('button', { name: 'Load again' }).click();
    await shows(page, 'devices');
    assert.equal(loads.length, 3);
    assert.deepEqual(await kept(), {});
    await context.close();
  });

  test('a page’s module fails while the service doesn’t answer: no load again; the page says so, as before', async () => {
    const { page, problems, context, loads, kept } = await site(PAGE_MODULE, 1, { gone: true });
    await page.goto(`${h.url}/#/devices`);
    await shows(page, 'unloaded');
    assert.equal(loads.length, 1);
    assert.deepEqual(await kept(), {});
    assert.ok(real(problems).some((p) => p.includes('the devices page couldn\'t be loaded.')), real(problems).join('\n'));
    assert.ok(!real(problems).some((p) => p.includes('loading the website again')), real(problems).join('\n'));
    await context.close();
  });

  test('the service doesn’t answer: no load again, the start says it can’t reach it as before', async () => {
    const { page, context, loads, kept } = await site('/api/status', Infinity);
    await page.goto(`${h.url}/#/devices`);
    await until(page, () => document.querySelector('#boot.down')?.textContent?.startsWith('Can’t reach the Candela service at'), undefined, 8000);
    await until(page, () => document.readyState === 'complete');
    assert.equal(loads.length, 1);
    assert.equal(await page.locator('#boot button').count(), 0);
    assert.deepEqual(await kept(), {});
    await context.close();
  });
});
