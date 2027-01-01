// The game effects' pages in the demo, on a touch phone and in a very wide window: an
// effect's page with its level bar, an event's page with the animation editor, the
// effects card on a game's page and an iCUE game's page. On the phone every control is
// 44 px for a finger and nothing is wider than the window; at 5120 px the levels stand
// beside the look and an iCUE game's names go into columns.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { startDemo } from './demo-site.js';
import { firstWait, skipReason, smallTargets, until } from './harness.js';

const skip = await skipReason();

describe('game effects on a phone and on a very wide screen', { skip, concurrency: 2 }, () => {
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
  /** How many pixels the page is wider than the window. @param {import('playwright-core').Page} page */
  const wider = (page) => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);

  test('on a touch phone every control of the effects card, an effect, an event and an iCUE game is 44 px, and nothing is wider than the window', async () => {
    const { page, context, problems } = await h.page({ width: 390, height: 844, touch: true });
    await open(page, 'games/cs2', 'cd-game-effects .gfx-start');
    assert.equal(await wider(page), 0);
    assert.deepEqual((await smallTargets(page, { within: 'cd-game-effects', except: 'cd-help' })).small, []);

    await page.locator('.gfx-start[data-start="health_bar"]').click();
    await until(page, () => !!document.querySelector('cd-game-effect-page cd-level-bar .lvb-handle') && !!document.querySelector('cd-game-effect-page cd-anim-timeline .atl-bar'));
    assert.equal(await wider(page), 0);
    const effect = await smallTargets(page, { within: 'cd-game-effect-page', except: 'cd-help' });
    assert.ok(effect.count > 40, `${effect.count} controls`);
    assert.deepEqual(effect.small, []);

    await open(page, 'games/wt/event/wt.achievement', 'cd-game-event-page cd-anim-timeline .atl-head');
    assert.equal(await wider(page), 0);
    assert.deepEqual((await smallTargets(page, { within: 'cd-game-event-page', except: 'cd-help' })).small, []);

    await open(page, 'games/icue_farcry6', 'cd-maker-game-page .mk-row');
    assert.equal(await wider(page), 0);
    assert.deepEqual((await smallTargets(page, { within: 'cd-maker-game-page', except: 'cd-help' })).small, []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('at 5120 px the levels stand beside the look, and an iCUE game\'s names go into columns with Try near each', async () => {
    const { page, context, problems } = await h.page({ width: 5120, height: 1440, scheme: 'dark' });
    await open(page, 'games/cs2', 'cd-game-effects .gfx-start');
    await page.locator('.gfx-start[data-start="health_bar"]').click();
    await until(page, () => !!document.querySelector('cd-game-effect-page cd-animation-editor .anim-insp'));
    const sides = await page.evaluate(() => {
      const when = /** @type {Element} */ (document.querySelector('.gfe-when')).getBoundingClientRect();
      const look = /** @type {Element} */ (document.querySelector('.gfe > cd-animation-editor')).getBoundingClientRect();
      return { beside: look.left >= when.right, sameTop: Math.abs(look.top - when.top) < 2, whenWidth: Math.round(when.width) };
    });
    assert.deepEqual(sides, { beside: true, sameTop: true, whenWidth: 1100 });

    await open(page, 'games/icue_farcry6', 'cd-maker-game-page .mk-row');
    const rows = await page.evaluate(() => [...document.querySelectorAll('.mk-row')].map((r) => {
      const label = /** @type {Element} */ (r.querySelector('.mk-label')).getBoundingClientRect();
      const tryIt = /** @type {Element} */ (r.querySelector('.mk-acts cd-button')).getBoundingClientRect();
      return { top: Math.round(r.getBoundingClientRect().top), reach: Math.round(tryIt.left - label.left) };
    }));
    assert.ok(new Set(rows.map((r) => r.top)).size < rows.length / 2, 'several names on a line');
    assert.ok(rows.every((r) => r.reach < 700), `Try near each name: ${rows.map((r) => r.reach)}`);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
