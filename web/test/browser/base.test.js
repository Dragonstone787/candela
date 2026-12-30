// The base of the Lit pages (js/base/, js/state.js) in a browser: a Lit page in
// the router's registry, the signal watcher, cleaning up when a page closes, the
// shared sensor poll, and the content security policy.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

describe('the base of the Lit pages', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  /** @type {import('playwright-core').Page} */
  let page;
  /** @type {string[]} */
  let problems;
  /** @type {{ method: string, path: string }[]} */
  let calls;

  before(async () => {
    h = await start({ boot: '/test/browser/base-boot.js' });
    ({ page, problems, calls } = await h.page({
      api: { '/api/sensors': { readings: [{ id: 'cpu/temp', label: 'CPU', hardware: 'CPU', kind: 'temperature', value: 50 }], sources: [] } },
    }));
    await page.goto(`${h.url}/#/watch/one`);
    await page.waitForSelector('cd-test-watch p.v');
  });
  after(() => h?.close());

  test('a Lit page opens in the router’s page and fills it', async () => {
    const r = await page.evaluate(() => {
      const el = /** @type {HTMLElement} */ (document.querySelector('cd-test-watch'));
      return { root: el.parentElement?.className, boxless: el.classList.contains('boxless'), route: el.querySelector('.r')?.textContent, title: document.title };
    });
    assert.deepEqual(r, { root: 'page page-watch page-kit', boxless: true, route: 'one', title: 'Watch – Candela' });
  });

  test('an element renders again when a signal it read changes, and only then', async () => {
    const before = await page.evaluate(() => /** @type {any} */ (window).t.renders);
    await page.evaluate(() => { /** @type {any} */ (window).t.shown.value = 2; });
    await until(page, () => document.querySelector('cd-test-watch .v')?.textContent === '2');
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).t.renders), before + 1);

    // A signal it never read: no render.
    await page.evaluate(() => { /** @type {any} */ (window).t.other.value = 5; });
    await page.waitForTimeout(50);
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).t.renders), before + 1);

    // Several changes in one go: one render.
    await page.evaluate(() => {
      const { t } = /** @type {any} */ (window);
      t.shown.value = 3;
      t.shown.value = 4;
      t.batch(() => { t.shown.value = 5; t.shown.value = 6; });
    });
    await until(page, () => document.querySelector('cd-test-watch .v')?.textContent === '6');
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).t.renders), before + 2);
  });

  test('the same view with other details only gets a new route', async () => {
    await page.evaluate(() => { /** @type {any} */ (window).t.first = /** @type {any} */ (window).t.el; location.hash = '#/watch/two'; });
    await until(page, () => document.querySelector('cd-test-watch .r')?.textContent === 'two');
    const same = await page.evaluate(() => { const { t } = /** @type {any} */ (window); return t.el === t.first && t.ended === 0; });
    assert.ok(same, 'the element stays, and nothing it started ends');
  });

  test('leaving the page ends what its element started, and it no longer watches', async () => {
    await page.evaluate(() => { location.hash = '#/plain'; });
    await until(page, () => document.querySelector('.page-plain'));
    const r = await page.evaluate(() => {
      const { t } = /** @type {any} */ (window);
      return { ended: t.ended, connected: t.first.isConnected, renders: t.renders };
    });
    assert.equal(r.ended, 1);
    assert.equal(r.connected, false);
    await page.evaluate(() => { /** @type {any} */ (window).t.shown.value = 10; });
    await page.waitForTimeout(50);
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).t.renders), r.renders, 'no render outside the page');

    // Back again: a new element, with the value as it is now.
    await page.evaluate(() => { location.hash = '#/watch'; });
    await until(page, () => document.querySelector('cd-test-watch .v')?.textContent === '10');
  });

  test('pages that follow the sensors share one poll, which stops when the last leaves', async () => {
    const count = () => calls.filter((c) => c.path === '/api/sensors').length;
    const start0 = count();
    await page.evaluate(() => {
      const { t } = /** @type {any} */ (window);
      t.a = new AbortController();
      t.b = new AbortController();
      t.followSensors(t.a.signal);
      t.followSensors(t.b.signal);
    });
    await until(page, () => /** @type {any} */ (window).t.sensors.value?.readings.length === 1);
    await page.waitForTimeout(2200);
    const shared = count() - start0;
    assert.ok(shared >= 2 && shared <= 4, `one poll a second for both, not two: ${shared} requests in 2.2 s`);

    await page.evaluate(() => /** @type {any} */ (window).t.a.abort());
    assert.ok(await page.evaluate(() => /** @type {any} */ (window).t.sensors.value !== null), 'one follower is left');
    await page.evaluate(() => /** @type {any} */ (window).t.b.abort());
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).t.sensors.value), null, 'nobody follows: the readings go');
    const stopped = count();
    await page.waitForTimeout(1500);
    assert.equal(count(), stopped, 'and the poll stops');
  });

  test('the policy blocks a style attribute and the tests see it; .style is fine', async () => {
    const seen = problems.length;
    await page.evaluate(() => { document.body.style.outlineOffset = '1px'; });
    await page.waitForTimeout(100);
    assert.equal(problems.length, seen, 'writing .style breaks no rule');
    await page.evaluate(() => { document.body.setAttribute('style', 'outline-offset: 2px'); });
    await until(page, () => true);
    await page.waitForTimeout(100);
    const caught = problems.splice(seen);
    assert.ok(caught.some((p) => /CSP violation: style-src-attr/.test(p)), `caught: ${caught.join('; ')}`);
  });

  test('no console errors, uncaught errors or policy violations', () => {
    assert.deepEqual(problems, []);
  });
});
