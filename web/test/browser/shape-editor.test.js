// Shapes with keyframes in the animation editor (editors/animation/shape-*.js), in the demo:
// a transition made by dragging alone (the shape moved at another moment adds a keyframe
// there), one step back and saved, still there after a reload; the curve to the next
// keyframe by its handles, its chips and the keyboard; snapping an odd size to the middle
// of a key and an even one to a border, Alt dragging freely; keys picked as the form,
// lighting exactly those keys; the stage with the keyboard alone, told to a screen reader;
// a finger dragging on a phone without scrolling the page; the view at 768, 1440 and 2560.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { startDemo } from './demo-site.js';
import { firstWait, skipReason, smallTargets, unnamedControls, until } from './harness.js';

const skip = await skipReason();

describe('shapes with keyframes in the animation editor', { skip, concurrency: 2 }, () => {
  /** @type {Awaited<ReturnType<typeof startDemo>>} */
  let h;
  before(async () => { h = await startDemo(); });
  after(async () => { await h?.close(); });

  const EVENT = 'games/wt/event/wt.achievement';

  /** Opens the event's page and makes its track a shape: the stage shows. @param {import('playwright-core').Page} page */
  async function stage(page) {
    await firstWait(page, async () => {
      await page.goto(`${h.url}#/${EVENT}`);
      await until(page, () => !!document.querySelector('cd-anim-inspector [data-role="motion"]'), undefined, 15000);
    });
    await page.locator('cd-anim-inspector [data-role="motion"]').click();
    await page.locator('[data-motion="shape"]').click();
    await until(page, () => !!/** @type {any} */ (document.querySelector('cd-shape-stage'))?.geo);
  }
  /** The chosen track's shape, as the stage has it. @param {import('playwright-core').Page} page */
  const shape = (page) => page.evaluate(() => /** @type {any} */ (document.querySelector('cd-shape-stage'))?.track?.shape);
  /** The keyframes. @param {import('playwright-core').Page} page @returns {Promise<any[]>} */
  const frames = async (page) => (await shape(page))?.keyframes ?? [];
  /** The editor's keyframe at the play head (-1 between two) and its play head in ms. @param {import('playwright-core').Page} page */
  const chosen = (page) => page.evaluate(() => {
    const ed = /** @type {any} */ (document.querySelector('cd-animation-editor'));
    return { keyframe: ed._keyframe, clock: ed._clock, duration: ed.animation.duration_ms };
  });

  /**
   * What the stage shows at moment `k` of a run (the play head's when left out): the
   * shape's middle in keys and on the page, and the keys it lights.
   * @param {import('playwright-core').Page} page @param {number} [k]
   */
  const seen = (page, k) => page.evaluate(async (k) => {
    const at = (/** @type {string} */ p) => new URL(p, document.baseURI).href;
    const P = await import(at('js/editors/animation/shape-place.js'));
    const D = await import(at('js/lib/shape-draw.js'));
    const F = await import(at('js/lib/shape-frames.js'));
    const st = /** @type {any} */ (document.querySelector('cd-shape-stage'));
    const ed = /** @type {any} */ (document.querySelector('cd-animation-editor'));
    const phase = k ?? F.phaseAt(st.track, ed.animation.duration_ms, ed._clock);
    const got = P.poseOn(st.track.shape, phase, st.track);
    const middle = D.poseMiddle(got.pose, st.keyIs);
    const [x, y] = st.px(middle[0], middle[1]);
    const box = st.canvas.getBoundingClientRect();
    const place = st.place;
    const lit = P.litOn(place, st.track, st.track.shape, phase)
      .map((/** @type {number[]} */ c, /** @type {number} */ i) => (c[3] > 0 ? i : -1)).filter((/** @type {number} */ i) => i >= 0);
    return {
      phase, middle, page: { x: box.left + x, y: box.top + y },
      lit: lit.map((/** @type {number} */ i) => place.piece.lights[i].key ?? `light ${i}`),
      rects: lit.map((/** @type {number} */ i) => place.rects[i]),
      under: place.piece.lights[P.lightUnder(place, middle)]?.key ?? null,
      keyPx: 1 / Math.abs(st.px(1, 0)[0] - st.px(0, 0)[0]),
    };
  }, k);
  /** A point `dx`, `dy` keys from the shape's middle on the page. @param {Awaited<ReturnType<typeof seen>>} s @param {number} dx @param {number} dy */
  const aside = (s, dx, dy) => ({ x: s.page.x + dx / s.keyPx, y: s.page.y + dy / s.keyPx });
  /** The middle of key `code` of the stage's device, on the page. @param {import('playwright-core').Page} page @param {string} code */
  const keyAt = (page, code) => page.evaluate((code) => {
    const st = /** @type {any} */ (document.querySelector('cd-shape-stage'));
    const l = st.place.piece.lights.find((/** @type {any} */ x) => x.key === code);
    const box = st.canvas.getBoundingClientRect();
    return { x: box.left + st.geo.ox + l.x * st.geo.s, y: box.top + st.geo.oy + l.y * st.geo.s };
  }, code);
  /** Drags with the mouse in a few steps. @param {import('playwright-core').Page} page @param {{x: number, y: number}} a @param {{x: number, y: number}} b */
  async function drag(page, a, b) {
    await page.mouse.move(a.x, a.y);
    await page.mouse.down();
    await page.mouse.move(b.x, b.y, { steps: 6 });
    await page.mouse.up();
  }
  /** Waits until the running profile keeps the event's animation as `right` wants it. @param {import('playwright-core').Page} page @param {(effect: any) => unknown} right */
  async function saved(page, right) {
    let effect;
    for (let i = 0; i < 80; i++) {
      const p = await page.evaluate(() => fetch('/api/profiles/Default').then((r) => r.json()));
      effect = p.reactions?.find((/** @type {any} */ r) => r.event === 'wt.achievement')?.effect;
      if (effect && right(effect)) return effect;
      await page.waitForTimeout(100);
    }
    return assert.fail(`the event's animation is still ${JSON.stringify(effect).slice(0, 600)}`);
  }
  /** The middle of a key's rectangle. @param {number[]} r */
  const mid = (r) => [(r[0] + r[2]) / 2, (r[1] + r[3]) / 2];

  test('a transition made only by dragging: moved at another moment, the shape gains a keyframe there; one step back, saved, there after a reload', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000, scheme: 'dark' });
    await stage(page);
    const start = await frames(page);
    assert.equal(start.length, 2, 'a new shape has two keyframes');
    assert.deepEqual([start[0].form, start[0].w, start[1].form, start[1].w], ['circle', 1, 'circle', 3], 'a circle of one key becomes one of three');

    // It starts on the middle of a key. Dragged three keys right, it lands on a key and lights exactly that one.
    const s0 = await seen(page, 0);
    assert.equal(s0.lit.length, 1, `a shape of one key lights one: ${s0.lit}`);
    assert.ok(Math.hypot(s0.middle[0] - mid(s0.rects[0])[0], s0.middle[1] - mid(s0.rects[0])[1]) < 0.01, `on the middle of ${s0.lit}: ${s0.middle}`);
    // While it is placed nothing plays: the button offers Play, which shows the preview.
    const play = page.locator('.anim-bar [data-role="play"], [data-role="play"]').first();
    assert.equal(await play.getAttribute('label'), 'Play');
    await drag(page, s0.page, aside(s0, 3.2, 0.1));
    const s1 = await seen(page, 0);
    assert.equal((await frames(page)).length, 2, 'moving a keyframe adds none');
    assert.ok(Math.abs(s1.middle[0] - s0.middle[0] - 3) < 0.6, `it moved three keys: ${s0.middle} → ${s1.middle}`);
    assert.equal(s1.lit.length, 1, `still one key: ${s1.lit}`);
    const [kx, ky] = mid(s1.rects[0]);
    assert.ok(Math.abs(s1.middle[0] - kx) < 0.01 && Math.abs(s1.middle[1] - ky) < 0.01, `snapped on the middle of ${s1.lit[0]}: ${s1.middle} and ${[kx, ky]}`);

    // Another moment, picked on the ruler: the shape dragged there makes the transition.
    const ruler = /** @type {any} */ (await page.locator('cd-anim-timeline .atl-scale').boundingBox());
    const { duration } = await chosen(page);
    await page.mouse.click(ruler.x + ruler.width * 0.2, ruler.y + ruler.height / 2);
    await until(page, () => /** @type {any} */ (document.querySelector('cd-animation-editor'))._clock > 0);
    const between = await chosen(page);
    assert.match(String(await page.locator('cd-shape-fields').textContent()), /Between keyframes 1 and 2/);
    assert.ok(between.clock > 0 && between.clock < duration / 2, `the play head at ${between.clock} ms`);
    const before = await frames(page);
    const s2 = await seen(page);
    await drag(page, s2.page, aside(s2, 0, 2));
    const after = await frames(page);
    assert.equal(after.length, 3, 'a keyframe is added where the shape was changed');
    // The curve out of the first is split where the new one is, so that nothing else moves.
    const first = { ...after[0] };
    delete first.ease;
    assert.deepEqual([first, after[2]], before, 'the others stay where they were');
    assert.ok(Math.abs(after[1].at - (await seen(page)).phase) < 0.002, 'at the play head');
    assert.equal((await chosen(page)).keyframe, 1, 'and it is the chosen one');
    const s3 = await seen(page);
    assert.ok(Math.abs(s3.middle[1] - s2.middle[1] - 2) < 0.6, `two keys down: ${s2.middle} → ${s3.middle}`);

    // The drag was one step.
    await page.keyboard.press('Control+z');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes.length === 2);
    await page.keyboard.press('Control+Shift+z');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes.length === 3);
    const kept = await saved(page, (e) => e.tracks?.[0]?.shape?.keyframes?.length === 3);

    await page.reload();
    await until(page, () => !!/** @type {any} */ (document.querySelector('cd-shape-stage'))?.geo, undefined, 15000);
    assert.deepEqual(await shape(page), kept.tracks[0].shape, 'the shape is there after a reload');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the curve to the next keyframe: its handles, its chips and the keyboard change it, one step each', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await stage(page);
    const box = page.locator('cd-shape-fields cd-curve-box');
    await box.scrollIntoViewIfNeeded();
    assert.equal((await frames(page))[0].ease, undefined, 'a new transition is soft');

    // The first handle dragged up: the curve starts faster.
    const handle = box.locator('[role="slider"]').first();
    const hb = /** @type {any} */ (await handle.boundingBox());
    await drag(page, { x: hb.x + hb.width / 2, y: hb.y + hb.height / 2 }, { x: hb.x + hb.width / 2, y: hb.y + hb.height / 2 - 30 });
    const dragged = (await frames(page))[0].ease;
    assert.ok(Array.isArray(dragged) && dragged[1] > 0.1, `the handle moved up: ${JSON.stringify(dragged)}`);
    await page.keyboard.press('Control+z');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes[0].ease === undefined);

    await page.locator('cd-shape-fields [data-ease="straight"]').click();
    await until(page, () => JSON.stringify(/** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes[0].ease) === '[0,0,1,1]');
    assert.equal(await page.locator('cd-shape-fields [data-ease="straight"]').getAttribute('aria-pressed'), 'true');

    // The second handle by the keyboard: Down by 0.05 of the way, with Shift by 0.01.
    await box.locator('[role="slider"]').nth(1).focus();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Shift+ArrowDown');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes[0].ease?.[3] === 0.94);
    assert.match(String(await box.locator('[role="slider"]').nth(1).getAttribute('aria-valuetext')), /94 %/);

    await page.locator('cd-shape-fields [data-ease="hold"]').click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes[0].ease === 'hold');
    await saved(page, (e) => e.tracks?.[0]?.shape?.keyframes?.[0]?.ease === 'hold');
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('snapping puts one key on the middle of a key and two on a border; Alt drags freely', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await stage(page);
    const s0 = await seen(page, 0);
    await drag(page, s0.page, aside(s0, 5.35, 0.3));
    const s1 = await seen(page, 0);
    const [kx, ky] = mid(s1.rects[0]);
    assert.ok(Math.hypot(s1.middle[0] - kx, s1.middle[1] - ky) < 0.01, `on the middle of ${s1.lit}: ${s1.middle}`);

    // Two keys: + grows it and puts it on a border, between two rows. Rows stand aside from
    // each other, so a round shape there lights three keys or four.
    await page.locator('.shp-canvas-wrap').focus();
    await page.keyboard.press('+');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes[0].w === 2);
    const s2 = await seen(page, 0);
    assert.ok(s2.lit.length === 3 || s2.lit.length === 4, `a circle of two keys on a border lights three or four: ${s2.lit}`);
    const rows = new Set(s2.rects.map((/** @type {number[]} */ r) => Math.round(mid(r)[1] * 4)));
    assert.equal(rows.size, 2, 'in two rows');
    const top = Math.min(...s2.rects.map((/** @type {number[]} */ r) => r[3]));
    const bottom = Math.max(...s2.rects.map((/** @type {number[]} */ r) => r[1]));
    assert.ok(s2.middle[1] >= top - 0.3 && s2.middle[1] <= bottom + 0.3, `its middle between the rows: ${s2.middle[1]}, ${top}…${bottom}`);

    // With Alt it goes where it is dragged.
    await page.keyboard.down('Alt');
    await drag(page, s2.page, aside(s2, 1.3, 0));
    await page.keyboard.up('Alt');
    const s3 = await seen(page, 0);
    assert.ok(Math.abs(s3.middle[0] - s2.middle[0] - 1.3) < 0.08, `freely 1.3 keys: ${s2.middle[0]} → ${s3.middle[0]}`);

    // Snapping off by its button: a drag stays where it ends.
    await page.locator('cd-shape-stage [data-role="snap"]').click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).snap === false);
    await drag(page, s3.page, aside(s3, -0.6, 0));
    const s4 = await seen(page, 0);
    assert.ok(Math.abs(s4.middle[0] - s3.middle[0] + 0.6) < 0.08, `0.6 keys back: ${s3.middle[0]} → ${s4.middle[0]}`);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('keys as the form: picked on the stage, the shape is those keys and lights exactly them', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await stage(page);
    const [lit] = (await seen(page, 0)).lit;
    await page.locator('cd-shape-fields .shp-form[data-form="keys"]').click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).tool === 'keys');
    // Picking starts from the key the circle lit; Shift and a click take it out.
    const count = page.locator('cd-shape-stage .anim-draw-count');
    assert.equal(String(await count.textContent()).trim(), '1 key');
    const was = await keyAt(page, lit);
    await page.keyboard.down('Shift');
    await page.mouse.click(was.x, was.y);
    await page.keyboard.up('Shift');
    assert.equal(String(await count.textContent()).trim(), '0 keys');
    for (const code of ['KeyW', 'KeyA', 'KeyS', 'KeyD']) {
      const at = await keyAt(page, code);
      await page.mouse.click(at.x, at.y);
    }
    assert.equal(String(await count.textContent()).trim(), '4 keys');
    await page.locator('cd-shape-stage [data-role="shape-keys-done"]').click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).tool === 'place');
    const f = (await frames(page))[0];
    assert.equal(f.form, 'keys');
    assert.deepEqual([...f.keys].sort(), ['KeyA', 'KeyD', 'KeyS', 'KeyW']);
    assert.deepEqual([f.w, f.h], [3, 2], 'as wide and high as the keys');
    assert.deepEqual([...(await seen(page, 0)).lit].sort(), ['KeyA', 'KeyD', 'KeyS', 'KeyW'], 'it lights those keys and no other');
    await saved(page, (e) => e.tracks?.[0]?.shape?.keyframes?.[0]?.form === 'keys');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a drawing as the form: cells painted one by one over the keys under the shape light the key they cover', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await stage(page);
    await page.locator('.shp-canvas-wrap').focus();
    await page.keyboard.press('+');
    await page.keyboard.press('+');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes[0].w === 3);
    const { under } = await seen(page, 0);
    await page.locator('cd-shape-fields .shp-form[data-form="drawing"]').click();
    await until(page, () => !!/** @type {any} */ (document.querySelector('cd-shape-pad'))?.geo);
    const f0 = (await frames(page))[0];
    assert.equal(f0.form, 'drawing');
    assert.deepEqual([f0.cells.length, f0.cells[0].length], [6, 6], 'two cells a key, like the circle it was');
    await page.locator('cd-shape-stage .shp-tool-bar').getByRole('button', { name: 'Clear' }).click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes[0].cells.every((/** @type {string} */ r) => !r.includes('1')));
    // A click paints the one cell under it; the four in the middle cover the key there.
    const cells = await page.evaluate(() => {
      const pad = /** @type {any} */ (document.querySelector('cd-shape-pad'));
      const box = pad.querySelector('canvas').getBoundingClientRect();
      return [[2, 2], [3, 2], [2, 3], [3, 3]].map(([c, r]) => {
        const [x, y, w, h] = pad.cellRect(c, r);
        return { x: box.left + pad.geo.x + (x + w / 2) * pad.geo.k, y: box.top + pad.geo.y + (y + h / 2) * pad.geo.k };
      });
    });
    const painted = async () => (await frames(page))[0].cells.join('').replaceAll('.', '').length;
    await page.mouse.click(cells[0].x, cells[0].y);
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes[0].cells.join('').includes('1'));
    assert.equal(await painted(), 1, 'one cell for one click');
    for (const c of cells.slice(1)) await page.mouse.click(c.x, c.y);
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes[0].cells.join('').replaceAll('.', '').length === 4);
    await page.locator('cd-shape-stage [data-role="shape-drawn"]').click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).tool === 'place');
    assert.deepEqual((await seen(page, 0)).lit, [under], 'it lights the key painted and no other');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a preset with a shape plays at once; Place shows its keyframes', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await stage(page);
    await page.locator('cd-animation-editor [data-role="presets"]').click();
    await page.getByRole('searchbox', { name: 'Find a preset' }).fill('comet trail');
    await until(page, () => document.querySelectorAll('.anim-preset-pick').length === 1);
    await page.locator('.anim-preset-pick').click();
    await until(page, () => !document.querySelector('.anim-preset-pick') && !!document.querySelector('cd-anim-preview') && !document.querySelector('cd-shape-stage'));
    await until(page, () => /** @type {any} */ (document.querySelector('cd-anim-preview')).elapsed > 100);
    await page.locator('.anim-stage').getByRole('button', { name: 'Place' }).or(page.locator('.anim-stage label', { hasText: 'Place' })).first().click();
    await until(page, () => !!/** @type {any} */ (document.querySelector('cd-shape-stage'))?.geo);
    assert.equal((await frames(page)).length, 3);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the keyboard alone moves, sizes, turns, adds and takes out keyframes, and a screen reader hears where the shape is', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await stage(page);
    const wrap = page.getByRole('application', { name: /^The shape on / });
    await wrap.focus();
    // The first arrow puts the shape on a key; from there each goes one key on.
    await page.keyboard.press('ArrowRight');
    const s0 = await seen(page, 0);
    await page.keyboard.press('ArrowRight');
    const s1 = await seen(page, 0);
    assert.ok(Math.abs(s1.middle[0] - s0.middle[0] - 1) < 0.01 && Math.abs(s1.middle[1] - s0.middle[1]) < 0.01, `one key right: ${s0.middle} → ${s1.middle}`);
    await page.keyboard.press('Shift+ArrowDown');
    const s2 = await seen(page, 0);
    assert.ok(Math.abs(s2.middle[1] - s1.middle[1] - 0.25) < 0.01, `a quarter down: ${s1.middle} → ${s2.middle}`);
    await page.keyboard.press('+');
    await page.keyboard.press(']');
    await until(page, () => {
      const f = /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes[0];
      return f.w === 2 && f.turn === 15;
    });
    assert.match(String(await page.locator('cd-shape-stage .pat-said').textContent()), /^Circle, 2 by 2 keys, on .+, turned 15°$/);

    // Page Down goes to the next keyframe, K at another moment adds one, Delete takes it out.
    await page.keyboard.press('PageDown');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-animation-editor'))._keyframe === 1);
    assert.match(String(await page.locator('cd-shape-stage .pat-said').textContent()), /Keyframe 2 of 2/);
    await page.evaluate(() => /** @type {any} */ (document.querySelector('cd-animation-editor')).seekTo(200));
    await wrap.focus();
    await page.keyboard.press('k');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes.length === 3);
    assert.equal((await chosen(page)).keyframe, 1);
    // Changes within 0.7 s of each other are one step, as typing is: a pause makes the next its own.
    await page.waitForTimeout(800);
    await page.keyboard.press('Delete');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes.length === 2);
    await page.keyboard.press('Control+z');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-shape-stage')).track.shape.keyframes.length === 3);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on a phone a finger drags the shape without scrolling the page, and the targets are large enough', async () => {
    const { page, context, problems } = await h.page({ width: 390, height: 844, touch: true, scheme: 'dark' });
    await stage(page);
    await page.locator('cd-shape-stage .shp-canvas').scrollIntoViewIfNeeded();
    const scrolled = await page.evaluate(() => document.scrollingElement?.scrollTop ?? 0);
    const s0 = await seen(page, 0);
    const a = s0.page, b = aside(s0, 4, 0);
    const cdp = await context.newCDPSession(page);
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [a] });
    for (let i = 1; i <= 6; i++) await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: a.x + ((b.x - a.x) * i) / 6, y: a.y - i }] });
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await page.waitForTimeout(150);
    assert.equal(await page.evaluate(() => document.scrollingElement?.scrollTop ?? 0), scrolled, 'the page stays where it was');
    const s1 = await seen(page, 0);
    assert.ok(s1.middle[0] - s0.middle[0] > 2.5, `the finger moved it: ${s0.middle} → ${s1.middle}`);
    assert.deepEqual((await smallTargets(page, { within: 'cd-shape-stage, cd-shape-fields', except: 'cd-help' })).small, []);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), 'nothing sticks out sideways');
    assert.deepEqual(problems, []);
    await context.close();
  });

  for (const width of [768, 1440, 2560]) {
    test(`at ${width} px in the light theme the stage and its fields keep together`, async () => {
      const { page, context, problems } = await h.page({ width, height: 1100, scheme: 'light' });
      await stage(page);
      const fits = await page.evaluate(() => {
        const box = (/** @type {string} */ s) => /** @type {HTMLElement} */ (document.querySelector(s)).getBoundingClientRect();
        const stage = box('.anim-stage'), canvas = box('cd-shape-stage canvas');
        // The fields' controls, none over another.
        const els = [...document.querySelectorAll('cd-shape-fields button, cd-shape-fields cd-number, cd-shape-fields cd-slider, cd-shape-fields cd-segmented, cd-shape-fields cd-curve-box')]
          .filter((e) => e.getBoundingClientRect().width > 0);
        const over = [];
        for (let i = 0; i < els.length; i++) for (let j = i + 1; j < els.length; j++) {
          if (els[i].contains(els[j]) || els[j].contains(els[i])) continue;
          const r = els[i].getBoundingClientRect(), q = els[j].getBoundingClientRect();
          if (Math.min(r.right, q.right) - Math.max(r.left, q.left) > 1 && Math.min(r.bottom, q.bottom) - Math.max(r.top, q.top) > 1) {
            over.push(`${els[i].getAttribute('aria-label') || els[i].localName} × ${els[j].getAttribute('aria-label') || els[j].localName}`);
          }
        }
        return { inside: canvas.left >= stage.left && canvas.right <= stage.right + 0.5, tall: canvas.height, wide: document.documentElement.scrollWidth <= innerWidth + 1, over };
      });
      assert.ok(fits.inside && fits.wide, JSON.stringify(fits));
      assert.ok(fits.tall >= 120 && fits.tall <= 520, `the stage is ${fits.tall} px high`);
      assert.deepEqual(fits.over, []);
      assert.deepEqual(problems, []);
      await context.close();
    });
  }
});
