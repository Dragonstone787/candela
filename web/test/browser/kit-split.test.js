// A list and its detail (<cd-split> in kit/layout.js) on the kit page in a
// browser: side by side where there is room, the list 280 to 340 px wide; on a
// phone the list or the detail, with a back button, the focus following; and a
// page that may say no to going back.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

/** The kit page's split (in its Layout section, outside the theme panes). */
const SPLIT = 'cd-split';

/** What shows of the split: its panes and the back button, by what they are. @param {import('playwright-core').Page} page */
const showing = (page) => page.evaluate((s) => {
  const split = /** @type {HTMLElement} */ (document.querySelector(s));
  return [...split.children].filter((c) => c.getBoundingClientRect().height > 0)
    .map((c) => (c.classList.contains('kit-split-back') ? 'back' : c.localName === 'cd-list' ? 'list' : `detail ${c.getAttribute('heading')}`));
}, SPLIT);
/** The focused element's name. @param {import('playwright-core').Page} page */
const focused = (page) => page.evaluate(() => {
  const a = document.activeElement;
  return a?.getAttribute('aria-label') || a?.querySelector('.kit-item-heading')?.textContent || a?.textContent?.trim() || a?.localName;
});

describe('a list and its detail', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('where there is room: side by side, the list 280 to 340 px wide', async () => {
    for (const [width, list] of [[1280, 280], [2560, 340]]) {
      const { page, problems, context } = await h.page({ width, height: 900 });
      await page.goto(`${h.url}/#/kit`);
      await page.waitForSelector(`${SPLIT} cd-item`);
      const r = await page.evaluate((s) => {
        const [, a, b] = [...(document.querySelector(s)?.children ?? [])].map((c) => c.getBoundingClientRect());
        return { list: Math.round(a.width), beside: Math.round(a.top) === Math.round(b.top) && b.left > a.right };
      }, SPLIT);
      assert.deepEqual(r, { list, beside: true }, `${width} px`);
      assert.deepEqual(await showing(page), ['list', 'detail CPU']);
      assert.deepEqual(problems, []);
      await context.close();
    }
  });

  test('on a phone: the list, or the detail with a back button; the focus follows both ways', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844, touch: true });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${SPLIT} cd-item`);
    assert.deepEqual(await showing(page), ['list']);
    await page.focus(`${SPLIT} cd-item[heading="GPU"] button`);
    await page.keyboard.press('Enter');
    await until(page, (s) => document.querySelector(s)?.getAttribute('showing') === 'detail', SPLIT);
    assert.deepEqual(await showing(page), ['back', 'detail GPU']);
    assert.equal(await focused(page), 'All things');
    const back = await page.evaluate((s) => {
      const b = /** @type {HTMLElement} */ (document.querySelector(`${s} > .kit-split-back button`)).getBoundingClientRect();
      return { height: Math.round(b.height), wider: document.documentElement.scrollWidth > window.innerWidth };
    }, SPLIT);
    assert.deepEqual(back, { height: 44, wider: false });
    await page.keyboard.press('Enter');
    await until(page, (s) => document.querySelector(s)?.getAttribute('showing') === 'list', SPLIT);
    assert.deepEqual(await showing(page), ['list']);
    assert.equal(await focused(page), 'GPU');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a page may say no to going back (unsaved work), and the detail stays', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${SPLIT} cd-item`);
    const r = await page.evaluate(async () => {
      const split = /** @type {any} */ (document.createElement('cd-split'));
      const list = document.createElement('cd-list');
      const detail = document.createElement('cd-card');
      detail.setAttribute('heading', 'Unsaved');
      split.append(list, detail);
      split.showing = 'detail';
      let asked = 0;
      split.addEventListener('back', (/** @type {Event} */ e) => { asked++; e.preventDefault(); });
      document.querySelector('cd-page')?.append(split);
      await split.updateComplete;
      /** @type {HTMLElement} */ (split.querySelector('.kit-split-back button')).click();
      await split.updateComplete;
      const out = { asked, showing: split.showing, detail: detail.getBoundingClientRect().height > 0 };
      split.remove();
      return out;
    });
    assert.deepEqual(r, { asked: 1, showing: 'detail', detail: true });
    assert.deepEqual(problems, []);
    await context.close();
  });
});
