// The animation editor (editors/animation/) and an effect's page (pages/game-effects/
// effect-page.js) in the demo, worked with the keyboard: a level's border moved with
// the arrow keys, saved, and taken back with Ctrl+Z; a track's bar moved and stretched,
// a new track put first with Alt+Up and removed with Delete, saved as an animation
// reaction of the event; a preset found by its name; an area drawn with Space and the
// arrow keys and kept under a name.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { startDemo } from './demo-site.js';
import { firstWait, skipReason, until } from './harness.js';

const skip = await skipReason();

describe('the animation editor with the keyboard', { skip, concurrency: 2 }, () => {
  /** @type {Awaited<ReturnType<typeof startDemo>>} */
  let h;
  before(async () => { h = await startDemo(); });
  after(async () => { await h?.close(); });

  /** Opens an address of the demo and waits until `ready` is on the page. @param {import('playwright-core').Page} page @param {string} hash @param {string} ready */
  async function open(page, hash, ready) {
    await firstWait(page, async () => {
      await page.goto(`${h.url}#/${hash}`);
      await until(page, (sel) => !!document.querySelector(sel), ready, 15000);
    });
  }
  /** Waits until the running profile, as the demo's service keeps it, is as `right` wants it. @param {import('playwright-core').Page} page @param {(profile: any) => unknown} right */
  async function saved(page, right) {
    let p;
    for (let i = 0; i < 80; i++) {
      p = await page.evaluate(() => fetch('/api/profiles/Default').then((r) => r.json()));
      if (right(p)) return p;
      await page.waitForTimeout(100);
    }
    return assert.fail(`the profile is still ${JSON.stringify(p).slice(0, 600)}`);
  }
  /** The tracks' rows as the timeline names them. @param {import('playwright-core').Page} page */
  const rows = (page) => page.locator('cd-anim-timeline .atl-title').allTextContents();

  test('an effect\'s level border moves with the arrow keys, is saved, and Ctrl+Z takes it back', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await open(page, 'games/cs2', 'cd-game-effects .gfx-start');
    await page.locator('.gfx-start[data-start="health_bar"]').click();
    await until(page, () => !!document.querySelector('cd-game-effect-page cd-level-bar .lvb-handle'));
    assert.equal(await page.locator('cd-level-bar .lvb-seg').count(), 3);

    const border = page.getByRole('slider', { name: 'Where orange starts' });
    const before = Number(await border.getAttribute('aria-valuenow'));
    await border.focus();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    const moved = Number(await border.getAttribute('aria-valuenow'));
    assert.ok(moved > before, `${before} → ${moved}`);
    await saved(page, (p) => p.game_effects?.[0]?.levels?.[1]?.from === moved);

    await page.keyboard.press('Control+z');
    await until(page, (b) => Number(document.querySelector('cd-level-bar .lvb-handle[data-border="1"]')?.getAttribute('aria-valuenow')) === b, before);
    await saved(page, (p) => p.game_effects?.[0]?.levels?.[1]?.from === before);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a track\'s bar moves and stretches with the arrows, a new one goes first with Alt+Up and away with Delete, and the event keeps an animation', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await open(page, 'games/wt/event/wt.achievement', 'cd-game-event-page cd-anim-timeline .atl-bar');
    assert.deepEqual(await rows(page), ['Ring']);

    // A round of 1.4 s moves in steps of 0.2 s.
    const bar = page.locator('cd-anim-timeline .atl-bar').first();
    await bar.focus();
    await page.keyboard.press('Shift+ArrowLeft');
    await page.keyboard.press('ArrowRight');
    assert.match(String(await bar.getAttribute('aria-valuetext')), /^Ring: from 0\.2 s to 1\.4 s$/);

    await page.getByRole('button', { name: 'Add a track' }).click();
    await until(page, () => document.querySelectorAll('cd-anim-timeline .atl-bar').length === 2);
    const added = (await rows(page))[1];
    await page.locator('cd-anim-timeline .atl-bar').nth(1).focus();
    await page.keyboard.press('Alt+ArrowUp');
    await until(page, (name) => document.querySelector('cd-anim-timeline .atl-title')?.textContent === name, added);
    assert.deepEqual(await rows(page), [added, 'Ring']);
    assert.equal(await page.evaluate(() => document.activeElement?.closest('.atl-row')?.querySelector('.atl-title')?.textContent), added, 'the moved bar keeps the focus');
    await page.keyboard.press('Delete');
    await until(page, () => document.querySelectorAll('cd-anim-timeline .atl-bar').length === 1);
    assert.deepEqual(await rows(page), ['Ring']);

    const profile = await saved(page, (p) => p.reactions?.some((/** @type {any} */ r) => r.event === 'wt.achievement' && r.effect?.type === 'animation' && r.effect.tracks?.length === 1 && r.effect.tracks[0].start_ms === 200));
    const rule = profile.reactions.find((/** @type {any} */ r) => r.event === 'wt.achievement');
    assert.equal(rule.effect.tracks[0].motion, 'ring');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a preset is found by its name and takes the tracks\' place; an area drawn with Space and the arrow keys is kept under its name', async () => {
    const { page, context, problems } = await h.page({ width: 1440, height: 1000 });
    await open(page, 'games/wt/event/wt.achievement', 'cd-game-event-page cd-anim-timeline .atl-bar');

    await page.getByRole('button', { name: 'Presets' }).first().click();
    await page.getByRole('searchbox', { name: 'Find a preset' }).fill('alarm');
    const picks = page.locator('.anim-preset-pick');
    await until(page, () => document.querySelectorAll('.anim-preset-pick').length === 1);
    assert.equal((await picks.first().textContent())?.trim(), 'Alarm');
    await picks.first().click();
    await until(page, () => !document.querySelector('.anim-preset-pick'));
    await until(page, () => [...document.querySelectorAll('cd-anim-timeline .atl-title')].some((r) => r.textContent !== 'Ring'));

    await page.locator('[data-role="draw-area"]').click();
    const map = page.locator('.anim-draw-canvas');
    await map.focus();
    await page.keyboard.press('Space');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Space');
    assert.equal((await page.locator('.anim-draw-count').textContent())?.trim(), '2 lights picked');
    await page.getByRole('textbox', { name: 'Keep as' }).fill('Two lights');
    await page.locator('[data-role="use-area"]').click();
    await until(page, () => [...document.querySelectorAll('cd-anim-areas .anim-chip')].some((c) => c.textContent?.trim() === 'Two lights'));
    assert.equal((await page.locator('cd-anim-timeline .atl-row.is-on .atl-sub').textContent())?.trim(), 'Two lights');
    await saved(page, (p) => p.reactions?.some((/** @type {any} */ r) => r.event === 'wt.achievement' && r.effect?.tracks?.some((/** @type {any} */ t) => Array.isArray(t.area))));
    assert.deepEqual(problems, []);
    await context.close();
  });
});
