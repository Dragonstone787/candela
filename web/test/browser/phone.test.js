// Candela on a phone (docs/guide/other-computers.md): every page of the demo at 360 px, a small phone,
// with a touch screen. None is wider than the screen, the end of each can be scrolled out
// from under the tab bar, and a finger can hit every control (44 px, harness.js,
// smallTargets).
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { startDemo } from './demo-site.js';
import { skipReason, smallTargets, until } from './harness.js';

const skip = await skipReason();

const PAGES = [
  'home', 'devices', 'lighting', 'lighting/layout', 'cooling', 'cooling/safety', 'performance', 'monitor', 'monitor/alerts', 'osd',
  'audio', 'audio/profiles', 'audio/lighting', 'keyboard', 'keyboard/keys', 'keyboard/layouts', 'keyboard/games', 'games', 'profiles', 'modules',
  ...['general', 'appearance', 'pc', 'connections', 'expert', 'about'].map((c) => `settings/${c}`),
];

/**
 * Left out: devices and layers drawn to scale (each is in a list as well), the "?" (its
 * size is tested on the kit's page), and the names whose link is the whole card or row.
 */
const EXCEPT = '.stage, .osdp-stage, cd-help, .ap-theme-pick, .mb-result .mb-name, .mb-mod .mb-name, .pf-tile-link';

describe('on a phone', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof startDemo>>} */
  let h;
  before(async () => { h = await startDemo(); });
  after(async () => { await h?.close(); });

  test('every page fits, ends above the tab bar, and has controls for fingers', async () => {
    const left = [...PAGES];
    /** @type {string[]} */
    const wrong = [];
    const visitor = async () => {
      const { page, context } = await h.page({ width: 360, height: 740, touch: true });
      for (let hash; (hash = left.shift()) !== undefined;) {
        await page.goto('about:blank');
        await page.goto(`${h.url}#/${hash}`);
        await until(page, () => document.querySelector('.page:not([hidden]) h1, cd-page-header h1, .shell-title-text')?.textContent?.trim(), undefined, 15000);
        await page.waitForTimeout(900);
        // A panel over the page is what one works in.
        const within = await page.evaluate(() => (document.querySelector('dialog[open]') ? 'dialog[open]' : '#main'));
        const { count, small } = await smallTargets(page, { within, except: EXCEPT });
        const { over, under } = await page.evaluate(async () => {
          const box = /** @type {HTMLElement} */ (document.scrollingElement);
          box.scrollTo(0, box.scrollHeight);
          await new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok)));
          const bar = /** @type {HTMLElement} */ (document.querySelector('cd-tab-bar .shell-tab-bar')).getBoundingClientRect().top;
          const end = /** @type {HTMLElement} */ (document.querySelector('#main > .page:not([hidden])')).getBoundingClientRect().bottom;
          return { over: box.scrollWidth - innerWidth, under: Math.round(end - bar) };
        });
        if (!count) wrong.push(`#/${hash}: no controls found`);
        if (over > 0) wrong.push(`#/${hash}: ${over} px wider than the screen`);
        if (within === '#main' && under > 0) wrong.push(`#/${hash}: its last ${under} px stay under the tab bar`);
        // Its size only: what lies over its edge is tested where it is made.
        wrong.push(...small.filter((s) => /: (?:narrow|low)/.test(s)).map((s) => `#/${hash}: ${s}`));
      }
      await context.close();
    };
    await Promise.all([1, 2, 3, 4].map(visitor));
    assert.deepEqual(wrong, []);
  });

  /**
   * Real fingers, so the browser itself decides what scrolls: each path is one finger's
   * points, all moved together in steps.
   * @param {import('playwright-core').Page} page
   */
  const hand = async (page) => {
    const cdp = await page.context().newCDPSession(page);
    /** @param {[number, number][]} points @param {'touchStart' | 'touchMove' | 'touchEnd'} type */
    const send = (type, points) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });
    /** @param {[number, number][]} from @param {[number, number][]} to */
    const drag = async (from, to, { release = true } = {}) => {
      // One after the other, as fingers land.
      for (let n = 1; n <= from.length; n++) await send('touchStart', from.slice(0, n));
      for (let s = 1; s <= 10; s++) {
        await send('touchMove', from.map(([x, y], n) => [x + ((to[n][0] - x) * s) / 10, y + ((to[n][1] - y) * s) / 10]));
        await page.waitForTimeout(16);
      }
      if (release) await send('touchEnd', []);
      await page.waitForTimeout(120);
    };
    return { drag, send };
  };
  const scrolled = (/** @type {import('playwright-core').Page} */ page) => page.evaluate(() => Math.round(/** @type {HTMLElement} */ (document.scrollingElement).scrollTop));

  for (const mode of /** @type {const} */ (['effects', 'layout'])) {
    test(`the lighting canvas (${mode}): two fingers zoom and move it, one scrolls the page past it until then`, async () => {
      const { page, problems, context } = await h.page({ width: 360, height: 740, touch: true });
      await page.goto(`${h.url}#/lighting${mode === 'layout' ? '/layout' : ''}`);
      await page.waitForSelector('.lt-stage .dev-box', { state: 'attached', timeout: 15000 });
      await page.waitForTimeout(600);
      const { drag } = await hand(page);
      /** The devices on the canvas, from the canvas's corner. */
      const look = () => page.evaluate(() => {
        const s = /** @type {HTMLElement} */ (document.querySelector('.lt-stage > .stage')).getBoundingClientRect();
        const boxes = [...document.querySelectorAll('.lt-stage .dev-box')].map((el) => { const r = el.getBoundingClientRect(); return { x: r.left - s.left, y: r.top - s.top, w: r.width }; });
        return { stage: { x: s.left, y: s.top, w: s.width, h: s.height }, first: boxes[0], boxes, fit: !!document.querySelector('.stage.at-fit') };
      });
      const was = await look();
      assert.ok(was.fit);
      const { stage } = was;
      const cx = stage.x + stage.w / 2, cy = stage.y + stage.h / 2;
      // A free place at the canvas's edge.
      const free = await page.evaluate(({ x, y, w, h: tall }) => {
        for (let dy = tall - 6; dy > 100; dy -= 6) for (let dx = 6; dx < w; dx += 6) if (document.elementFromPoint(x + dx, y + dy)?.matches('.stage, .stage-canvas')) return [x + dx, y + dy];
        return null;
      }, stage);
      assert.ok(free, 'a free place on the canvas');
      const [fx, fy] = free;

      // One finger up over it: the page scrolls, the canvas keeps its view.
      await drag([[fx, fy]], [[fx, fy - 90]]);
      assert.ok(await scrolled(page) > 30, `the page scrolls: ${await scrolled(page)}`);
      assert.deepEqual((await look()).first, was.first, 'the canvas is as it was');
      assert.ok((await look()).fit);
      await page.evaluate(() => scrollTo(0, 0));
      await page.waitForTimeout(100);

      // Two fingers apart, and up a little: larger around their middle, moved with it; the page stays.
      const near = 40, far = 80, up = 20;
      await drag([[cx - near, cy], [cx + near, cy]], [[cx - far, cy - up], [cx + far, cy - up]]);
      const big = await look();
      assert.equal(await scrolled(page), 0, 'the page stays');
      assert.equal(big.fit, false);
      assert.ok(Math.abs(big.first.w / was.first.w - 2) < 0.1, `twice as large: ${was.first.w} → ${big.first.w}`);
      const mx = stage.w / 2, my = stage.h / 2;
      assert.ok(Math.abs(big.first.x - (mx + (was.first.x - mx) * 2)) < 3 && Math.abs(big.first.y - (my - up + (was.first.y - my) * 2)) < 3, `around the fingers' middle: ${JSON.stringify([was.first, big.first])}`);

      // Zoomed in, one finger moves the view.
      if (mode === 'effects') {
        await drag([[cx, cy]], [[cx + 30, cy - 40]]);
        const moved = await look();
        assert.equal(await scrolled(page), 0);
        assert.ok(Math.abs(moved.first.x - big.first.x - 30) < 5 && Math.abs(moved.first.y - big.first.y + 40) < 5, `moved with the finger: ${JSON.stringify([big.first, moved.first])}`);
      }

      // Pinched smaller than it was: everything fits again, and the page scrolls again.
      await drag([[cx - 120, cy], [cx + 120, cy]], [[cx - 20, cy], [cx + 20, cy]]);
      const back = await look();
      assert.ok(back.fit, 'Fit again');
      assert.ok(Math.abs(back.first.x - was.first.x) < 1 && Math.abs(back.first.w - was.first.w) < 1);
      await drag([[fx, fy]], [[fx, fy - 90]]);
      assert.ok(await scrolled(page) > 30, 'the page scrolls again');
      assert.deepEqual(problems.filter((p) => !/favicon/.test(p)), []);
      await context.close();
    });
  }

  test('a device being placed is back where it was when a second finger makes it a pinch, and nothing is saved', async () => {
    const { page, context } = await h.page({ width: 360, height: 740, touch: true });
    await page.goto(`${h.url}#/lighting/layout`);
    await page.waitForSelector('.lt-stage .dev-box', { state: 'attached', timeout: 15000 });
    await page.waitForTimeout(600);
    const { drag, send } = await hand(page);
    const at = () => page.evaluate(() => Object.fromEntries([...document.querySelectorAll('.lt-stage .dev-box')].map((el) => {
      const s = /** @type {HTMLElement} */ (el), r = s.getBoundingClientRect();
      return [`${s.dataset.i}/${s.dataset.k}`, [Math.round(r.left), Math.round(r.top)]];
    })));
    const spot = await page.evaluate(() => {
      for (const el of document.querySelectorAll('.lt-stage .dev-box')) {
        const r = el.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2;
        if (document.elementFromPoint(x, y)?.closest('.dev-box') === el) return { x, y, key: `${/** @type {HTMLElement} */ (el).dataset.i}/${/** @type {HTMLElement} */ (el).dataset.k}` };
      }
      return null;
    });
    assert.ok(spot);
    const undo = page.locator('[data-role="undo"], button[aria-label="Undo"]').first();
    const was = await at();
    // Dragged with one finger …
    await drag([[spot.x, spot.y]], [[spot.x + 24, spot.y - 30]], { release: false });
    assert.notDeepEqual((await at())[spot.key], was[spot.key], 'the finger drags it');
    // … then a second lands.
    await send('touchStart', [[spot.x + 24, spot.y - 30], [spot.x + 90, spot.y + 40]]);
    await page.waitForTimeout(100);
    assert.deepEqual(await at(), was, 'back where it was');
    await send('touchEnd', []);
    await page.waitForTimeout(300);
    assert.deepEqual(await at(), was);
    assert.equal(await undo.isDisabled(), true, 'nothing to undo: nothing was saved');
    // Let go where it is, it is saved (which the demo refuses, so it doesn't stay there).
    await drag([[spot.x, spot.y]], [[spot.x + 24, spot.y - 30]]);
    assert.equal(await undo.isDisabled(), false);
    await context.close();
  });

  test('the on-screen display’s preview: two fingers zoom it, also upwards, and the page stays', async () => {
    const { page, problems, context } = await h.page({ width: 360, height: 740, touch: true });
    await page.goto(`${h.url}#/osd`);
    await page.waitForSelector('.osdp-stage .osdp-layer', { state: 'attached', timeout: 15000 });
    await page.waitForTimeout(600);
    // It may open on the layer: the whole screen first.
    await page.locator('.osds').getByText('Fit', { exact: true }).first().click();
    await page.waitForTimeout(400);
    const { drag } = await hand(page);
    const look = () => page.evaluate(() => {
      const s = /** @type {HTMLElement} */ (document.querySelector('.osdp-stage')), r = s.getBoundingClientRect();
      return { x: r.left, y: r.top, w: r.width, h: r.height, zoomed: s.dataset.zoomed, layer: /** @type {HTMLElement} */ (s.querySelector('.osdp-layer')).getBoundingClientRect().width };
    });
    const was = await look();
    assert.notEqual(was.zoomed, 'true');
    const cx = was.x + was.w / 2, cy = was.y + was.h / 2, top = await scrolled(page);
    await drag([[cx - 30, cy], [cx + 30, cy]], [[cx - 90, cy - 40], [cx + 90, cy - 40]]);
    const big = await look();
    assert.equal(await scrolled(page), top, 'the page stays');
    assert.equal(big.zoomed, 'true');
    assert.ok(big.layer > was.layer * 2, `larger: ${was.layer} → ${big.layer}`);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
