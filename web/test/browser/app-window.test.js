// What the Candela app's window and the page tell each other (js/app-window.js):
// what closing the page would lose, so the app doesn't free the memory of a page
// with work in it, and the page's background, which the window opens in next time.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { liveService, pretend, real } from './site-service.js';

const skip = await skipReason();

describe('the page in the app’s window', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('says what closing it would lose: nothing, a dialog, unsaved work', async () => {
    const { page, context, problems } = await h.page({ api: pretend({}) });
    await liveService(page);
    await page.goto(`${h.url}/#/settings`);
    await until(page, () => typeof (/** @type {any} */ (window).candelaHolds) === 'function');
    const holds = () => page.evaluate(() => /** @type {any} */ (window).candelaHolds());
    assert.equal(await holds(), '');

    // The search is open: nothing to lose. Any other modal dialog counts.
    await page.keyboard.press('Control+K');
    await until(page, () => !!document.querySelector('dialog.shell-palette[open]'));
    assert.equal(await holds(), '');
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog.shell-palette[open]'));
    await page.evaluate(async () => {
      const { confirmDialog } = await import(/** @type {any} */ ('/js/ui.js'));
      confirmDialog({ title: 'Import?', message: 'Two curves', confirm: 'Import' });
    });
    await until(page, () => !!document.querySelector('dialog:modal'));
    assert.equal(await holds(), 'dialog');
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog:modal'));
    assert.equal(await holds(), '');

    // Unsaved work wins over a dialog; saved, there is nothing left.
    await page.evaluate(async () => {
      const { guardUnsaved } = await import(/** @type {any} */ ('/js/core.js'));
      const life = new AbortController();
      Object.assign(window, { life });
      guardUnsaved(() => 'the new curve', life.signal);
    });
    assert.equal(await holds(), 'unsaved');
    await page.evaluate(() => /** @type {any} */ (window).life.abort());
    assert.equal(await holds(), '');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('tells the app its background, and again when the theme changes', async () => {
    const { page, context, problems } = await h.page({ api: pretend({}) });
    await liveService(page);
    await page.emulateMedia({ colorScheme: 'light' });
    await page.addInitScript(() => {
      const said = /** @type {string[]} */ ([]);
      Object.assign(window, { said, ipc: { postMessage: (/** @type {string} */ text) => said.push(text) } });
    });
    await page.goto(`${h.url}/#/settings`);
    const said = () => page.evaluate(() => /** @type {any} */ (window).said);
    await until(page, () => /** @type {any} */ (window).said.length > 0);
    assert.deepEqual(await said(), ['background #f3f3f4']);
    await page.emulateMedia({ colorScheme: 'dark' });
    await until(page, () => /** @type {any} */ (window).said.length > 1);
    assert.deepEqual(await said(), ['background #f3f3f4', 'background #111214']);
    // A theme's own background.
    await page.evaluate(() => document.documentElement.style.setProperty('--canvas', '#203040'));
    await until(page, () => /** @type {any} */ (window).said.length > 2);
    assert.equal((await said()).at(-1), 'background #203040');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
