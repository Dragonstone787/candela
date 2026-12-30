// The sliders of the website with a finger (<cd-slider>, ui.js's fader, an
// effect's speed, the colour picker's hue): a finger that scrolls the page past one
// changes nothing, a tap and a drag along it set it, and a mouse, a pen and the keys
// set it at once. A binding's curve keeps a value typed for one point with that point
// when the next is pressed. Touches are fed to the browser as a touch screen gives them.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start } from './harness.js';

const skip = await skipReason();

/** The sliders under test, by the name they tell with, and where each one's range is. */
const SLIDERS = { slider: 'cd-slider input[type=range]', fader: '.fader:not(cd-slider *) input[type=range]', speed: '.pc-speed input[type=range]', hue: 'cd-colour-picker input.kit-colour-range' };

describe('sliders and a curve', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/test/browser/controls-boot.js' }); });
  after(() => h?.close());

  /** A phone's page with the controls, and its touch screen. @param {boolean} [touch] */
  async function phone(touch = true) {
    const opened = await h.page({ width: 390, height: 844, touch });
    await opened.page.goto(`${h.url}/`);
    await opened.page.waitForSelector('#ready', { state: 'attached' });
    const cdp = await opened.context.newCDPSession(opened.page);
    /** A finger down at the first point, through the others, and up. @param {{ x: number, y: number }[]} at */
    const finger = async (at) => {
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [at[0]] });
      for (const p of at.slice(1)) await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [p] });
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
      await opened.page.waitForTimeout(100);
    };
    /** A point of a slider, scrolled into view: `share` of the way along, in its middle. @param {string} name @param {number} share */
    const on = async (name, share) => {
      await opened.page.locator(/** @type {any} */ (SLIDERS)[name]).scrollIntoViewIfNeeded();
      const b = /** @type {any} */ (await opened.page.locator(/** @type {any} */ (SLIDERS)[name]).boundingBox());
      return { x: b.x + b.width * share, y: b.y + b.height / 2 };
    };
    const told = () => opened.page.evaluate(() => /** @type {any} */ (window).t.told.splice(0));
    return { ...opened, cdp, finger, on, told };
  }

  test('a finger that scrolls the page past a slider changes nothing and tells nothing', async () => {
    const { page, problems, context, finger, on, told } = await phone();
    /** @type {Record<string, unknown>} */
    const seen = {}, want = {};
    for (const name of Object.keys(SLIDERS)) {
      const range = page.locator(/** @type {any} */ (SLIDERS)[name]);
      want[name] = { value: await range.inputValue(), scrolled: true, told: [] };
      const a = await on(name, 0.85);
      const from = await page.evaluate(() => scrollY);
      await finger([a, ...Array.from({ length: 10 }, (_, i) => ({ x: a.x, y: a.y - 14 * (i + 1) }))]);
      seen[name] = { value: await range.inputValue(), scrolled: await page.evaluate(() => scrollY) > from + 50, told: await told() };
      await page.evaluate(() => scrollTo(0, 0));
    }
    assert.deepEqual(seen, want);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a tap and a drag along a slider with a finger set it, as before', async () => {
    const { page, problems, context, finger, on, told } = await phone();
    for (const name of Object.keys(SLIDERS)) {
      await finger([await on(name, 0.8)]);
      const stands = await page.evaluate(() => scrollY);
      const tapped = await told();
      assert.ok(tapped.length && tapped.every(([n, , v]) => n === name && v > 0.7), `${name}: a tap ${JSON.stringify(tapped)}`);
      const from = await on(name, 0.3);
      await finger([from, ...Array.from({ length: 10 }, (_, i) => ({ x: from.x + (i + 1) * 4, y: from.y }))]);
      const dragged = await told();
      assert.ok(dragged.length > 2 && dragged.at(-1)?.[2] < 0.5, `${name}: a drag ${JSON.stringify(dragged)}`);
      assert.equal(await page.evaluate(() => scrollY), stands, `${name}: the page stays`);
    }
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a mouse, a pen and the keys set a slider at once', async () => {
    const { page, problems, context, cdp, on, told } = await phone(false);
    for (const name of Object.keys(SLIDERS)) {
      const m = await on(name, 0.8);
      await page.mouse.click(m.x, m.y);
      assert.ok((await told()).some(([n, e, v]) => n === name && e === 'input' && v > 0.7), `${name}: the mouse`);
      const p = await on(name, 0.2);
      for (const type of ['mousePressed', 'mouseReleased']) await cdp.send('Input.dispatchMouseEvent', { type, x: p.x, y: p.y, button: 'left', clickCount: 1, pointerType: 'pen' });
      assert.ok((await told()).some(([n, e, v]) => n === name && e === 'input' && v < 0.3), `${name}: the pen`);
      await page.keyboard.press('ArrowRight');
      assert.ok((await told()).some(([n, e]) => n === name && e === 'input'), `${name}: the keys`);
    }
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a binding’s curve: a value typed for one point stays with it when the next point is pressed', async () => {
    const { page, problems, context } = await h.page({ width: 1280, height: 900 });
    await page.goto(`${h.url}/`);
    await page.waitForSelector('#ready', { state: 'attached' });
    const dots = page.locator('.bind-curve .c-pt[data-i]');
    const centre = async (/** @type {number} */ i) => { const b = /** @type {any} */ (await dots.nth(i).boundingBox()); return [b.x + b.width / 2, b.y + b.height / 2]; };
    await page.mouse.click(...await centre(0));
    await page.getByLabel('Value at the selected point').fill('0.3');
    const [x, y] = await centre(2);
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.up();
    const told = await page.evaluate(() => /** @type {any} */ (window).t.told.filter((/** @type {any} */ t) => t[0] === 'curve'));
    assert.deepEqual(told.at(-1)?.[2], [[0, 0.3], [50, 0.5], [100, 1]]);
    assert.equal(await page.getByLabel('Value at the selected point').inputValue(), '1', 'the field shows the point pressed');
    assert.deepEqual(problems, []);
    await context.close();
  });
});
