// Segmented choices and tabs (kit/segmented.js, kit/tabs.js) on the kit page in
// a browser: more of them than fit stay in one line that scrolls sideways, the
// chosen one in view, the arrow keys bringing the next one in; the page never
// grows wider; on a touch screen they are 44 px targets.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

/** The light pane of the kit page, and the two samples with more than fit on a phone. */
const L = 'cd-section[data-theme="light"]';
const CURVE = `${L} cd-segmented[label="Fan curve"]`;
const MANY = `${L} cd-tabs[label="Many views"]`;

/**
 * A line of choices: whether it scrolls, whether its items stand in one row,
 * and which of them show whole.
 * @param {import('playwright-core').Page} page @param {string} line  its selector @param {string} items
 */
const line = (page, line, items) => page.evaluate(([l, i]) => {
  const box = /** @type {HTMLElement} */ (document.querySelector(l));
  const b = box.getBoundingClientRect();
  const all = [...box.querySelectorAll(i)];
  return {
    scrolls: box.scrollWidth > box.clientWidth,
    oneRow: new Set(all.map((e) => Math.round(e.getBoundingClientRect().top))).size === 1,
    whole: all.filter((e) => {
      const r = e.getBoundingClientRect();
      return r.left >= b.left - 0.5 && r.right <= b.right + 0.5;
    }).map((e) => e.textContent?.trim()),
    wider: document.documentElement.scrollWidth > window.innerWidth,
  };
}, [line, items]);

describe('choices and tabs in a line that scrolls', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('on a phone: one line that scrolls sideways, the chosen one in view; the page no wider', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${MANY} a`);
    const curve = await line(page, `${CURVE} .seg`, 'label');
    assert.equal(curve.scrolls, true);
    assert.equal(curve.oneRow, true);
    assert.ok(curve.whole.includes('Performance'), `whole: ${curve.whole}`);
    assert.equal(curve.wider, false);
    const tabs = await line(page, `${MANY} .page-tabs`, 'a');
    assert.equal(tabs.scrolls, true);
    assert.equal(tabs.oneRow, true);
    assert.ok(tabs.whole.includes('Sources'), `whole: ${tabs.whole}`);
    // The arrow keys choose the next one, and it comes into view.
    await page.focus(`${CURVE} input[value="performance"]`);
    await page.keyboard.press('ArrowRight');
    await until(page, (c) => /** @type {any} */ (document.querySelector(c))?.value === 'full speed', CURVE);
    await page.waitForTimeout(100);
    assert.ok((await line(page, `${CURVE} .seg`, 'label')).whole.includes('Full speed'));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('where they fit, nothing scrolls', async () => {
    const { page, problems, context } = await h.page({ width: 1600, height: 900 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${MANY} a`);
    assert.equal((await line(page, `${CURVE} .seg`, 'label')).scrolls, false);
    assert.equal((await line(page, `${L} cd-segmented[label="When it fires"] .seg`, 'label')).scrolls, false);
    assert.equal((await line(page, `${L} cd-tabs[label="Sensors views"] .page-tabs`, 'a')).scrolls, false);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the same tabs given again, as pages do when they draw, change and measure nothing; other tabs do', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${MANY} a`);
    const r = await page.evaluate(async (sel) => {
      const tabs = /** @type {any} */ (document.querySelector(sel));
      const own = tabs.items;
      const look = new MutationObserver(() => {});
      look.observe(tabs, { subtree: true, childList: true, attributes: true, characterData: true });
      let measured = 0;
      const width = /** @type {PropertyDescriptor} */ (Object.getOwnPropertyDescriptor(Element.prototype, 'scrollWidth'));
      Object.defineProperty(Element.prototype, 'scrollWidth', { ...width, get() { measured++; return width.get?.call(this); } });
      tabs.items = own.map((/** @type {any} */ i) => ({ ...i }));
      await tabs.updateComplete;
      const same = { writes: look.takeRecords().length, measured };
      // One, which fits: the ‹ and › go.
      tabs.items = own.slice(0, 1);
      await tabs.updateComplete;
      const steps = [...tabs.querySelectorAll('.kit-tabs-step')].map((e) => e.hidden);
      Object.defineProperty(Element.prototype, 'scrollWidth', width);
      return { same, other: measured > 0, steps };
    }, MANY);
    assert.deepEqual(r, { same: { writes: 0, measured: 0 }, other: true, steps: [true, true] });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on a touch screen, segments and tabs are 44 px targets', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844, touch: true });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${MANY} a`);
    const low = await page.evaluate((l) => [...document.querySelectorAll(`${l} :is(cd-segmented .seg label > span, cd-tabs .page-tabs :is(a, [role="tab"]))`)]
      .map((e) => ({ name: e.textContent?.trim(), height: e.getBoundingClientRect().height }))
      .filter((e) => e.height < 44), L);
    assert.deepEqual(low, []);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth), false);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
