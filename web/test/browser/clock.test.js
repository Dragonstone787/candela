// The one clock of everything drawn live (js/kit/clock.js) in a browser: what
// the pages' LEDs, the kit's drawings and moving pictures ask for goes into one
// frame, and nothing asks for frames when there is nothing to draw.
import { after, before, beforeEach, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start } from './harness.js';

const skip = await skipReason();

describe('the clock of what is drawn live', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  /** @type {import('playwright-core').Page} */
  let page;
  /** @type {string[]} */
  let problems;

  before(async () => {
    h = await start({ boot: '/test/browser/clock-boot.js' });
    ({ page, problems } = await h.page());
    // Which frame each drawing is in: the time the browser gives its callbacks.
    await page.addInitScript(() => {
      const raf = window.requestAnimationFrame.bind(window);
      const w = /** @type {any} */ (window);
      w.asked = 0;
      window.requestAnimationFrame = (fn) => { w.asked++; return raf((at) => { w.at = at; fn(at); }); };
    });
    await page.goto(h.url);
    await page.waitForSelector('#ready', { state: 'attached' });
  });
  beforeEach(() => page.evaluate(() => { /** @type {any} */ (window).asked = 0; }));
  after(() => h?.close());

  test('a drawing asked for by another one is in the same frame', async () => {
    const r = await page.evaluate(async () => {
      const w = /** @type {any} */ (window);
      /** @type {number[]} */
      const at = [];
      const thumb = { draw() { at.push(w.at); } };
      const watch = () => { at.push(w.at); w.t.frame(thumb); };
      const stop = w.t.drawLeds(watch);
      w.t.requestDraw();
      await new Promise((ok) => setTimeout(ok, 120));
      stop();
      return { at, asked: w.asked };
    });
    assert.equal(r.at.length, 2);
    assert.equal(r.at[0], r.at[1]);
    assert.equal(r.asked, 1);
  });

  test('one that asks for itself again waits for the next frame', async () => {
    const at = await page.evaluate(async () => {
      const w = /** @type {any} */ (window);
      /** @type {number[]} */
      const seen = [];
      const d = { draw() { seen.push(w.at); if (seen.length < 3) w.t.frame(d); } };
      w.t.frame(d);
      await new Promise((ok) => setTimeout(ok, 200));
      return seen;
    });
    assert.equal(at.length, 3);
    assert.ok(at[0] < at[1] && at[1] < at[2], String(at));
  });

  test('a page that draws no LEDs asks for no frame when they come', async () => {
    const asked = await page.evaluate(async () => {
      const w = /** @type {any} */ (window);
      for (let i = 0; i < 5; i++) { w.t.requestDraw(); await new Promise((ok) => setTimeout(ok, 20)); }
      return w.asked;
    });
    assert.equal(asked, 0);
  });

  test('what moves by itself goes along with another drawing’s frame, or has its own', async () => {
    const r = await page.evaluate(async () => {
      const w = /** @type {any} */ (window);
      const wait = (/** @type {number} */ ms) => new Promise((ok) => setTimeout(ok, ms));
      /** @type {number[]} */
      const moved = [], other = [];
      const mover = { draw() { moved.push(w.at); } };
      const leds = { draw() { other.push(w.at); } };
      w.t.frameIn(mover, 0);
      await wait(2);
      w.t.frame(leds);
      await wait(100);
      const along = { moved: [...moved], other: [...other], asked: w.asked };
      w.t.frameIn(mover, 10);
      await wait(120);
      return { along, alone: moved.length, asked: w.asked };
    });
    assert.deepEqual(r.along.moved, r.along.other);
    assert.equal(r.along.moved.length, 1);
    assert.equal(r.along.asked, 1);
    assert.equal(r.alone, 2);
    assert.equal(r.asked, 2);
  });

  test('a drawing that fails leaves the others and the next frames alone', async () => {
    const n = await page.evaluate(async () => {
      const w = /** @type {any} */ (window);
      let drawn = 0;
      const bad = { draw() { throw new Error('broken on purpose'); } };
      const good = { draw() { drawn++; } };
      w.t.frame(bad);
      w.t.frame(good);
      await new Promise((ok) => setTimeout(ok, 80));
      w.t.frame(good);
      await new Promise((ok) => setTimeout(ok, 80));
      return drawn;
    });
    assert.equal(n, 2);
    assert.deepEqual(problems.splice(0), ['uncaught: broken on purpose']);
  });

  test('the effect behind a stage’s devices is painted once for each picture of it, and looks as if painted every time', async () => {
    // (With less motion the stage draws every 2 s only.)
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    const r = await page.evaluate(async () => {
      const { Stage, live, requestDraw } = /** @type {any} */ (window).t;
      const wait = (/** @type {number} */ ms) => new Promise((ok) => setTimeout(ok, ms));
      const s = new Stage();
      Object.assign(s.el.style, { position: 'fixed', left: '0', top: '0', width: '600px', height: '300px' });
      document.body.append(s.el);
      s.setLayout({ canvas: [200, 100], devices: [], leds: Array.from({ length: 20 }, (_, i) => [(i + 0.5) / 20, 0.5]) });
      const picture = (/** @type {number} */ k) => ({ cols: 16, rows: 8, view: [0, 0, 1, 1], rgb: Uint8Array.from({ length: 16 * 8 * 3 }, (_, i) => (i * 37 + k * 90) % 256) });
      /** The next LED frame, other colours each time. */
      let k = 0;
      const next = async () => {
        k++;
        live.frame = Uint8Array.from({ length: 5 + 60 }, (_, i) => (i < 5 ? 0 : (i * 11 + k * 40) % 256));
        requestDraw();
        await wait(80);
      };
      let painted = 0, drawn = 0;
      const { paintEffect: own, drawEffect: put } = s;
      s.drawEffect = function (/** @type {any[]} */ ...a) { drawn++; return put.apply(this, a); };
      s.paintEffect = function (/** @type {any[]} */ ...a) { painted++; return own.apply(this, a); };
      const copy = document.createElement('canvas');
      const pixels = () => {
        copy.width = s.canvas.width;
        copy.height = s.canvas.height;
        const c = /** @type {CanvasRenderingContext2D} */ (copy.getContext('2d', { willReadFrequently: true }));
        c.drawImage(s.canvas, 0, 0);
        return c.getImageData(0, 0, copy.width, copy.height).data;
      };
      await wait(100);
      /** @type {Record<string, unknown>} */
      const out = {};
      live.canvas = picture(1);
      s.setBackground('effect');
      await next(); await next(); await next();
      out.same = [drawn, painted];
      // The same frame with the effect painted straight onto the stage.
      const kept = pixels();
      s.drawEffect = s.paintEffect;
      s.dirty = true;
      requestDraw();
      await wait(80);
      const direct = pixels();
      out.size = kept.length;
      out.coloured = kept.some((/** @type {number} */ v, /** @type {number} */ i) => i % 4 < 3 && v > 60);
      out.differs = kept.reduce((/** @type {number} */ n, /** @type {number} */ v, /** @type {number} */ i) => n + (v === direct[i] ? 0 : 1), 0);
      s.drawEffect = put;
      painted = 0;
      live.canvas = picture(2);
      await next(); await next();
      out.another = painted;
      s.pan(15, 0);
      await next(); await next();
      out.moved = painted;
      s.setBackground('plain');
      out.freed = s.effect === null;
      s.destroy();
      s.el.remove();
      live.canvas = null;
      return out;
    });
    await page.emulateMedia({ reducedMotion: 'reduce' });
    assert.deepEqual(r.same, [3, 1], 'three LED frames, one picture');
    assert.ok(Number(r.size) > 0 && r.coloured, 'the effect shows');
    assert.equal(r.differs, 0, 'not a byte of the stage differs');
    assert.equal(r.another, 1, 'a new picture is painted');
    assert.equal(r.moved, 2, 'and so is one in another place');
    assert.equal(r.freed, true);
    assert.deepEqual(problems, []);
  });
});
