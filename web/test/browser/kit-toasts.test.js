// Toasts (kit/toast.js) in a browser: a message goes by itself, but one with
// Undo stays until it is used or closed, or another page opens; a newer Undo
// takes the older one's place; Undo runs once and the focus goes back to where
// it was; Escape closes the toast the focus is in.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { sensorsAnswer } from './fixtures.js';

const skip = await skipReason();

/** The light pane of the kit page, and its button that deletes with Undo. */
const L = 'cd-section[data-theme="light"]';
const DELETE = `${L} cd-button[label="Delete, with Undo"] button`;

/** The toasts in the corner that aren't going, by their text. @param {import('playwright-core').Page} page */
const shown = (page) => page.evaluate(() => [...document.querySelectorAll('#toasts cd-toast:not(.out)')]
  .map((t) => t.querySelector('.toast-msg')?.textContent ?? ''));
/** The focused element's name. @param {import('playwright-core').Page} page */
const focused = (page) => page.evaluate(() => {
  const a = document.activeElement;
  return a?.getAttribute('aria-label') || a?.textContent?.trim() || a?.localName;
});

describe('toasts', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('a message goes by itself; one with Undo stays, however long it waits', async () => {
    const { page, problems, context } = await h.page({ width: 1280, height: 900 });
    await page.clock.install();
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(DELETE);
    await page.click(`${L} cd-button[label="Show a toast"] button`);
    await page.click(DELETE);
    await page.mouse.move(0, 0);
    assert.deepEqual(await shown(page), ['Profile saved', '“Coolant” deleted']);
    await page.clock.runFor(10 * 60 * 1000);
    assert.deepEqual(await shown(page), ['“Coolant” deleted']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Undo runs once and closes the toast; the focus goes back to where it was', async () => {
    const { page, problems, context } = await h.page({ width: 1280, height: 900 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(DELETE);
    await page.focus(DELETE);
    await page.keyboard.press('Enter');
    await until(page, () => !!document.querySelector('#toasts cd-toast cd-button[label="Undo"] button'));
    await page.focus('#toasts cd-toast cd-button[label="Undo"] button');
    await page.keyboard.press('Enter');
    await until(page, () => [...document.querySelectorAll('#toasts cd-toast')].some((t) => t.textContent?.includes('is back')));
    assert.equal(await focused(page), 'Delete, with Undo');
    assert.deepEqual(await shown(page), ['“Coolant” is back']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a newer Undo takes the older one’s place; Escape closes it and gives the focus back', async () => {
    const { page, problems, context } = await h.page({ width: 1280, height: 900 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(DELETE);
    await page.focus(DELETE);
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    assert.deepEqual(await shown(page), ['“Coolant” deleted']);
    await until(page, () => document.querySelectorAll('#toasts cd-toast').length === 1);
    await page.focus('#toasts cd-toast cd-button[label="Dismiss"] button');
    await page.keyboard.press('Escape');
    assert.deepEqual(await shown(page), []);
    assert.equal(await focused(page), 'Delete, with Undo');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('another page opens: the Undo goes, a toast with its own time stays; another view of the page keeps both', async () => {
    const { page, context } = await h.page({ width: 1280, height: 900, api: { '/api/sensors': () => sensorsAnswer(20, 0) } });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(DELETE);
    await page.click(DELETE);
    await page.evaluate(async () => {
      const { toast } = await import('/js/kit/index.js');
      toast('Candela 0.2 is running', { kind: 'warn', timeout: 600000, action: { label: 'Reload now', run: () => {} } });
    });
    await page.evaluate(() => { location.hash = '#/kit/one'; });
    await page.waitForTimeout(300);
    assert.deepEqual(await shown(page), ['“Coolant” deleted', 'Candela 0.2 is running']);
    await page.evaluate(() => { location.hash = '#/sensors'; });
    await until(page, () => document.querySelectorAll('#toasts cd-toast').length === 1);
    assert.deepEqual(await shown(page), ['Candela 0.2 is running']);
    await context.close();
  });
});
