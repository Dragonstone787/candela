// Buttons (kit/button.js) on the kit page in a browser: a busy one shows a ring
// where its icon was, is busy for screen readers, keeps the focus and ignores
// clicks; on a touch screen each is a 44 px target.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

/** The light pane of the kit page. */
const L = 'cd-section[data-theme="light"]';

describe('busy buttons', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('a busy button: a ring in place of its icon, told as busy, and the label it has for that', async () => {
    const { page, problems, context } = await h.page({ width: 1280, height: 900 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${L} cd-button[label="Apply"] button`);
    const busy = await page.evaluate((l) => [...document.querySelectorAll(`${l} cd-button[busy]`)].map((b) => {
      const inner = /** @type {HTMLElement} */ (b.querySelector(':scope > button'));
      return {
        name: inner.getAttribute('aria-label') || inner.textContent?.trim(),
        ring: !!inner.querySelector('.kit-spin[aria-hidden="true"]'),
        icon: !!inner.querySelector('svg'),
        told: [inner.getAttribute('aria-busy'), inner.getAttribute('aria-disabled')],
      };
    }), L);
    assert.deepEqual(busy, [
      { name: 'Saving…', ring: true, icon: false, told: ['true', 'true'] },
      { name: 'Apply', ring: true, icon: false, told: ['true', 'true'] },
      { name: 'Look again', ring: true, icon: false, told: ['true', 'true'] },
    ]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('run(): busy while the work runs, the focus kept, a second press ignored; then as it was', async () => {
    const { page, problems, context } = await h.page({ width: 1280, height: 900 });
    await page.goto(`${h.url}/#/kit`);
    const sel = `${L} cd-button[label="Busy for 2 s"]`;
    await page.waitForSelector(`${sel} button`);
    await page.evaluate((s) => {
      /** @type {any} */ (window).runs = 0;
      const b = /** @type {any} */ (document.querySelector(s));
      const run = b.run.bind(b);
      b.run = (/** @type {() => unknown} */ fn) => { /** @type {any} */ (window).runs++; return run(fn); };
    }, sel);
    await page.focus(`${sel} button`);
    await page.keyboard.press('Enter');
    await until(page, (s) => document.querySelector(`${s} button`)?.getAttribute('aria-busy') === 'true', sel);
    await page.keyboard.press('Enter');
    const during = await page.evaluate((s) => ({
      ring: !!document.querySelector(`${s} .kit-spin`),
      focus: document.activeElement === document.querySelector(`${s} button`),
      runs: /** @type {any} */ (window).runs,
    }), sel);
    assert.deepEqual(during, { ring: true, focus: true, runs: 1 });
    await until(page, (s) => !document.querySelector(`${s} button`)?.hasAttribute('aria-busy'), sel, 5000);
    assert.equal(await page.evaluate((s) => !!document.querySelector(`${s} .kit-spin`), sel), false);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on a touch screen every button is a 44 px target, small and icon-only ones too', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844, touch: true });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${L} cd-button button`);
    const small = await page.evaluate((l) => [...document.querySelectorAll(`${l} cd-button > :is(button, a)`)]
      .map((b) => ({ name: b.getAttribute('aria-label') || b.textContent?.trim(), r: b.getBoundingClientRect() }))
      .filter(({ r }) => r.width > 0 && (r.height < 44 || r.width < 44))
      .map(({ name, r }) => `${name}: ${Math.round(r.width)}×${Math.round(r.height)}`), L);
    assert.deepEqual(small, []);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth), false);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
