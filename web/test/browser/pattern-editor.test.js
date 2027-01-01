// Patterns drawn in the animation editor (editors/animation/pattern-*.js), in the demo:
// a line dragged with the mouse leaves no gap and is one step back, saved and still there
// after a reload; the keyboard alone paints, chooses colours and changes frames; frames
// are added, moved, copied and removed; a shape is put down; a finger draws on a phone
// without scrolling the page; the view keeps together at 1440 and 2560 in the light theme.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { startDemo } from './demo-site.js';
import { firstWait, skipReason, smallTargets, unnamedControls, until } from './harness.js';

const skip = await skipReason();

describe('patterns drawn in the animation editor', { skip, concurrency: 2 }, () => {
  /** @type {Awaited<ReturnType<typeof startDemo>>} */
  let h;
  before(async () => { h = await startDemo(); });
  after(async () => { await h?.close(); });

  const EVENT = 'games/wt/event/wt.achievement';

  /** Opens the event's page and makes its track a pattern: the drawing shows. @param {import('playwright-core').Page} page */
  async function drawing(page) {
    await firstWait(page, async () => {
      await page.goto(`${h.url}#/${EVENT}`);
      await until(page, () => !!document.querySelector('cd-anim-inspector [data-role="motion"]'), undefined, 15000);
    });
    await page.locator('cd-anim-inspector [data-role="motion"]').click();
    await page.locator('[data-motion="pattern"]').click();
    await until(page, () => !!document.querySelector('cd-pattern-pad canvas') && !!/** @type {any} */ (document.querySelector('cd-pattern-pad'))?.geo);
  }
  /** The middle of cell `c`, `r` of the pad, on the page. @param {import('playwright-core').Page} page @param {number} c @param {number} r */
  const cell = (page, c, r) => page.evaluate(([c, r]) => {
    const pad = /** @type {any} */ (document.querySelector('cd-pattern-pad'));
    const box = pad.querySelector('canvas').getBoundingClientRect();
    const [x, y, w, hh] = pad.cellRect(c, r);
    return { x: box.left + pad.geo.x + (x + w / 2) * pad.geo.k, y: box.top + pad.geo.y + (y + hh / 2) * pad.geo.k };
  }, [c, r]);
  /** The pattern of the chosen track, as the editor has it. @param {import('playwright-core').Page} page */
  const pattern = (page) => page.evaluate(() => /** @type {any} */ (document.querySelector('cd-pattern-editor'))?.track?.pattern);
  /** The chosen frame's rows. @param {import('playwright-core').Page} page */
  const rows = (page) => page.evaluate(() => {
    const ed = /** @type {any} */ (document.querySelector('cd-pattern-editor'));
    return /** @type {string[]} */ (ed.track.pattern.frames[ed.frame]);
  });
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

  test('a line dragged with the mouse has no gap, is one step back, and is saved and there after a reload', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000, scheme: 'dark' });
    await drawing(page);
    const start = await pattern(page);
    assert.equal(start.frames.length, 2, 'a new pattern is a heart in two frames');
    assert.deepEqual([start.frames[0].length, start.frames[0][0].length], [6, 24], 'on a keyboard\'s 24 × 6');

    await page.locator('cd-pattern-tools [data-role="clear"]').click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).track.pattern.frames[0].every((/** @type {string} */ r) => !/[1-8]/.test(r)));
    // From the second column to the twenty-second in two quick moves.
    const a = await cell(page, 1, 2), b = await cell(page, 21, 2);
    await page.mouse.move(a.x, a.y);
    await page.mouse.down();
    await page.mouse.move(b.x, b.y, { steps: 2 });
    await page.mouse.up();
    const drawn = await rows(page);
    for (let c = 1; c <= 21; c++) assert.ok(drawn.some((row) => row[c] !== '.'), `column ${c + 1} has a painted cell: ${drawn.join(' | ')}`);
    await saved(page, (e) => e.tracks?.[0]?.pattern?.frames?.[0]?.[2]?.[10] === '1');

    // Shift and a click draw a straight line from the last cell.
    const s0 = await cell(page, 2, 4), s1 = await cell(page, 12, 4);
    await page.mouse.click(s0.x, s0.y);
    await page.keyboard.down('Shift');
    await page.mouse.click(s1.x, s1.y);
    await page.keyboard.up('Shift');
    const lined = await rows(page);
    for (let c = 2; c <= 12; c++) assert.ok(lined.some((row) => row[c] !== '.'), `Shift and a click: column ${c + 1} is in the line`);
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).track.pattern.frames[0][4].slice(2, 13) === '...........');

    // The right button clears.
    const mid = await cell(page, 10, 2);
    await page.mouse.click(mid.x, mid.y, { button: 'right' });
    assert.equal((await rows(page))[2][10], '.', 'the right button clears');
    await page.keyboard.press('Control+z');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).track.pattern.frames[0][2][10] === '1');
    // The stroke was one step: one more Ctrl+Z empties the frame again.
    await page.keyboard.press('Control+z');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).track.pattern.frames[0].every((/** @type {string} */ r) => !/[1-8]/.test(r)));
    await page.keyboard.press('Control+Shift+z');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).track.pattern.frames[0][2][10] === '1');
    const kept = await saved(page, (e) => e.tracks?.[0]?.motion === 'pattern' && e.tracks[0].pattern.frames[0][2][10] === '1');

    await page.reload();
    await until(page, () => !!document.querySelector('cd-pattern-pad canvas'), undefined, 15000);
    assert.deepEqual((await pattern(page)).frames, kept.tracks[0].pattern.frames, 'the pattern is there after a reload');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a click on a key lights that key and no other, the space bar whole; the outline says which', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000, scheme: 'dark' });
    await drawing(page);
    await page.locator('cd-pattern-tools [data-role="clear"]').click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).track.pattern.frames[0].every((/** @type {string} */ r) => !/[1-8]/.test(r)));
    /** What would light if the pen were put down on each key, and whether every cell has one key at most. */
    const got = await page.evaluate(() => {
      const pad = /** @type {any} */ (document.querySelector('cd-pattern-pad'));
      const { w, h } = pad.sheet;
      const seen = new Set();
      let shared = 0, count = 0;
      /** @type {string[]} */
      const wrong = [];
      pad.piece.lights.forEach((/** @type {any} */ l, /** @type {number} */ i) => {
        if (l.shape !== 'key') return;
        count++;
        const f = new Uint8Array(w * h);
        for (const [c, r] of pad.keyCells[i]) { if (seen.has(r * w + c)) shared++; seen.add(r * w + c); f[r * w + c] = 1; }
        const lit = pad.litFrame(f).flatMap((/** @type {number[]} */ v, /** @type {number} */ k) => (v[3] > 0 ? [k] : []));
        if (lit.length !== 1 || lit[0] !== i) wrong.push(`${l.label}: ${lit.map((/** @type {number} */ k) => pad.piece.lights[k].label)}`);
      });
      return { wrong, shared, count };
    });
    assert.ok(got.count > 90, `${got.count} keys`);
    assert.deepEqual(got.wrong, [], 'each key lights alone');
    assert.equal(got.shared, 0, 'no cell belongs to two keys');

    // The real thing: the space bar clicked near its left end.
    const space = await page.evaluate(() => {
      const pad = /** @type {any} */ (document.querySelector('cd-pattern-pad'));
      const i = pad.piece.lights.findIndex((/** @type {any} */ l) => l.key === 'Space');
      const l = pad.piece.lights[i], box = pad.querySelector('canvas').getBoundingClientRect();
      return { i, x: box.left + pad.geo.x + (l.x - l.w * 0.45) * pad.geo.k, y: box.top + pad.geo.y + l.y * pad.geo.k };
    });
    await page.mouse.click(space.x, space.y);
    const lit = await page.evaluate(() => {
      const pad = /** @type {any} */ (document.querySelector('cd-pattern-pad'));
      return pad.litFrame(pad.current).flatMap((/** @type {number[]} */ v, /** @type {number} */ k) => (v[3] > 0 ? [k] : []));
    });
    assert.deepEqual(lit, [space.i], 'only the space bar lights');
    // The arrow keys treat it as one place: one step leaves it.
    await page.keyboard.press('ArrowRight');
    assert.notEqual(await page.evaluate(() => { const pad = /** @type {any} */ (document.querySelector('cd-pattern-pad')); return pad.keyOf[pad.at[1] * pad.sheet.w + pad.at[0]]; }), space.i);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the keyboard alone paints, picks colours and frames; frames are added, moved, copied and removed; a shape is put down', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await drawing(page);
    await page.locator('cd-pattern-tools [data-role="clear"]').click();

    const pad = page.getByRole('application', { name: /^Frame 1 of 2, 24 by 6 cells$/ });
    await pad.focus();
    await page.keyboard.press('Home');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Space');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('2');
    await page.keyboard.press('Space');
    // The focus starts in the middle (column 13, row 4): Home and Down take it to column 1,
    // row 5, the left Shift, which covers two cells; the next place is the Z.
    assert.equal((await rows(page))[4].slice(0, 4), '112.', 'the Shift in colour 1, the Z in colour 2');
    assert.match(String(await page.locator('cd-pattern-pad .pat-said').textContent()), /^Column 3, row 5: colour 2, key Z/);
    assert.equal(await page.locator('cd-pattern-tools .pat-colour[aria-checked="true"]').getAttribute('data-colour'), '2');
    await page.keyboard.press('Delete');
    assert.equal((await rows(page))[4].slice(0, 3), '11.', 'Delete clears the key');
    await page.keyboard.press('PageDown');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).frame === 1);
    await page.keyboard.press('PageUp');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).frame === 0);

    // Frames: + Frame copies the chosen one to the end; Alt+Left moves it; Ctrl+C and Ctrl+V copy; Delete removes.
    await page.locator('[data-role="add-frame"]').click();
    await until(page, () => document.querySelectorAll('cd-pattern-frames .pat-thumb').length === 3);
    assert.deepEqual((await pattern(page)).frames[2], (await pattern(page)).frames[0], 'the new frame is a copy of the chosen one');
    await page.locator('cd-pattern-frames .pat-thumb[data-frame="2"]').click();
    await page.keyboard.press('Alt+ArrowLeft');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).frame === 1);
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('data-frame')), '1', 'the moved frame keeps the focus');
    await page.keyboard.press('Control+c');
    await page.keyboard.press('Control+v');
    await until(page, () => document.querySelectorAll('cd-pattern-frames .pat-thumb').length === 4);
    await page.keyboard.press('Delete');
    await until(page, () => document.querySelectorAll('cd-pattern-frames .pat-thumb').length === 3);
    // The last frame (the large heart) dragged before the first moves there.
    const before = (await pattern(page)).frames;
    assert.notDeepEqual(before[2], before[0]);
    const f2 = /** @type {any} */ (await page.locator('cd-pattern-frames .pat-thumb[data-frame="2"]').boundingBox());
    const f0 = /** @type {any} */ (await page.locator('cd-pattern-frames .pat-thumb[data-frame="0"]').boundingBox());
    await page.mouse.move(f2.x + f2.width / 2, f2.y + 12);
    await page.mouse.down();
    await page.mouse.move(f0.x + f0.width * 0.2, f0.y + 12, { steps: 6 });
    await page.mouse.up();
    await until(page, (first) => JSON.stringify(/** @type {any} */ (document.querySelector('cd-pattern-editor')).track.pattern.frames[0]) === first, JSON.stringify(before[2]));
    assert.deepEqual((await pattern(page)).frames.slice(1), before.slice(0, 2), 'the others move up one');

    // A shape hangs on the pointer until it is put down; Escape drops it.
    await page.locator('cd-pattern-frames .pat-thumb[data-frame="0"]').click();
    await page.locator('cd-pattern-tools [data-role="clear"]').click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).track.pattern.frames[0].every((/** @type {string} */ r) => !/[1-8]/.test(r)));
    await page.locator('cd-pattern-tools [data-tool="shapes"]').click();
    await page.locator('.pat-shape[data-shape-id="heart"]').click();
    const at = await cell(page, 12, 3);
    await page.mouse.move(at.x, at.y);
    await page.mouse.click(at.x, at.y);
    const lit = (await rows(page)).join('').replace(/\./g, '').length;
    assert.ok(lit >= 20 && lit <= 27, `the heart (27 cells) is down on an empty frame: ${lit} cells`);
    assert.equal(await page.evaluate(() => /** @type {any} */ (document.querySelector('cd-pattern-tools [data-tool="shapes"]')).pressed), true, 'the shape stays on the pointer');
    await page.keyboard.press('Escape');
    await until(page, () => !/** @type {any} */ (document.querySelector('cd-pattern-editor'))._stamp);

    const saidFrames = await saved(page, (e) => e.tracks?.[0]?.pattern?.frames?.length === 3);
    assert.equal(saidFrames.tracks[0].motion, 'pattern');
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a pattern switched to another motion and back is given back; Preview plays it; the inspector shows its fields', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await drawing(page);
    await page.locator('cd-pattern-tools [data-role="clear"]').click();
    const a = await cell(page, 3, 1);
    await page.mouse.click(a.x, a.y);
    const mine = (await pattern(page)).frames;

    await page.locator('cd-anim-inspector [data-role="motion"]').click();
    await page.locator('[data-motion="wave"]').click();
    await until(page, () => !document.querySelector('cd-pattern-editor'));
    await page.locator('cd-anim-inspector [data-role="motion"]').click();
    await page.locator('[data-motion="pattern"]').click();
    await until(page, () => !!document.querySelector('cd-pattern-editor'));
    assert.deepEqual((await pattern(page)).frames, mine, 'the pattern drawn before is back');

    await page.locator('.pat-switch').getByRole('radio', { name: 'Preview' }).click();
    await until(page, () => !!document.querySelector('cd-anim-preview') && !document.querySelector('cd-pattern-pad'));
    await page.locator('.pat-switch').getByRole('radio', { name: 'Draw' }).click();
    await until(page, () => !!document.querySelector('cd-pattern-pad'));

    // Movement: Way shows for sliding; Frames and Crossfade with two frames or more.
    assert.equal(await page.locator('cd-pattern-fields cd-slider').filter({ hasText: 'Way' }).count(), 0);
    await page.locator('cd-pattern-fields [data-role="pattern-move"] select').selectOption('slide');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-pattern-editor')).track.pattern.move === 'slide');
    await until(page, () => [...document.querySelectorAll('cd-pattern-fields cd-slider')].some((s) => /Way/.test(s.textContent ?? '')));
    assert.equal(await page.locator('cd-pattern-fields [data-role="pattern-order"]').count(), 1);
    // The timeline marks where the frames change.
    assert.ok(await page.locator('cd-anim-timeline .atl-row.is-on .atl-frame').count() >= 1);
    await saved(page, (e) => e.tracks?.[0]?.pattern?.move === 'slide');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on a phone a finger draws without scrolling the page, and the targets are large enough', async () => {
    const { page, context, problems } = await h.page({ width: 390, height: 844, touch: true, scheme: 'dark' });
    await drawing(page);
    await page.locator('cd-pattern-tools [data-role="clear"]').click();
    await page.locator('cd-pattern-pad').scrollIntoViewIfNeeded();
    const scrolled = await page.evaluate(() => document.scrollingElement?.scrollTop ?? 0);
    const a = await cell(page, 2, 3), b = await cell(page, 20, 3);
    const cdp = await context.newCDPSession(page);
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [a] });
    // Sideways and a little up: a finger that scrolled would move the page.
    for (let i = 1; i <= 6; i++) await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: a.x + ((b.x - a.x) * i) / 6, y: a.y - i }] });
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await page.waitForTimeout(150);
    assert.equal(await page.evaluate(() => document.scrollingElement?.scrollTop ?? 0), scrolled, 'the page stays where it was');
    const painted = (await rows(page)).join('').replace(/\./g, '').length;
    assert.ok(painted >= 8, `the finger painted ${painted} cells`);
    assert.deepEqual((await smallTargets(page, { within: 'cd-pattern-editor, cd-pattern-fields', except: 'cd-help' })).small, []);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), 'nothing sticks out sideways');
    assert.deepEqual(problems, []);
    await context.close();
  });

  for (const width of [1440, 2560]) {
    test(`at ${width} px in the light theme the drawing keeps together`, async () => {
      const { page, context, problems } = await h.page({ width, height: 1100, scheme: 'light' });
      await drawing(page);
      const fits = await page.evaluate(() => {
        const stage = /** @type {HTMLElement} */ (document.querySelector('.anim-stage')).getBoundingClientRect();
        const pad = /** @type {HTMLElement} */ (document.querySelector('cd-pattern-pad canvas')).getBoundingClientRect();
        const tools = /** @type {HTMLElement} */ (document.querySelector('.pat-tools')).getBoundingClientRect();
        return { pad: pad.left >= stage.left && pad.right <= stage.right + 0.5, tall: pad.height, tools: tools.height, wide: document.documentElement.scrollWidth <= innerWidth + 1 };
      });
      assert.ok(fits.pad && fits.wide, JSON.stringify(fits));
      assert.ok(fits.tall >= 150 && fits.tall <= 460, `the drawing is ${fits.tall} px high`);
      assert.ok(fits.tools <= 60, `the tools are one line: ${fits.tools} px`);
      assert.deepEqual(problems, []);
      await context.close();
    });
  }
});
