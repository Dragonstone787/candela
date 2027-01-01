// The context menu (kit/menu.js, docs/develop/website-frame.md, "Context menus") on the kit page
// in a browser: a right click on a row shows the row's actions at the pointer, the
// same as its "⋯"; an action runs; Shift+F10 and the Menu key open it at the
// focused row and the focus comes back; the browser keeps its own menu in a
// text field, on selected text and with Shift; it stays in the window at its
// edges; and it closes with Escape, a click or a right click elsewhere, a
// scroll and a change of the window's size.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

/** The light pane of the kit page, and its sample rows. */
const L = 'cd-section[data-theme="light"]';
const ROWS = `${L} [data-sample="context-menu"] cd-item`;
const row = (/** @type {string} */ name) => `${ROWS}[heading="${name}"]`;

describe('the context menu', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  /** @type {import('playwright-core').Page} */
  let page;
  /** @type {string[]} */
  let problems;
  before(async () => {
    h = await start();
    ({ page, problems } = await h.page({ width: 1400, height: 900 }));
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${row('Port 1')}[data-actions]`);
    // Whether the browser would show its own menu: the last contextmenu event's defaultPrevented, seen after every listener.
    await page.evaluate(() => {
      window.addEventListener('contextmenu', (e) => { /** @type {any} */ (window).browserMenu = !e.defaultPrevented; });
    });
  });
  after(() => h?.close());

  /** The open context menu: its name, items (danger marked) and box, or null. */
  const menu = () => page.evaluate(() => {
    const panel = document.querySelector('cd-context-menu [role="menu"]:popover-open');
    if (!panel) return null;
    const r = panel.getBoundingClientRect();
    return {
      name: panel.getAttribute('aria-label'),
      items: [...panel.querySelectorAll('.kit-menu-item, .kit-menu-sep')].map((el) => (el.matches('.kit-menu-sep') ? '—' : `${el.textContent?.trim()}${el.matches('.danger') ? ' (danger)' : ''}`)),
      box: { left: Math.round(r.left), top: Math.round(r.top), right: Math.round(r.right), bottom: Math.round(r.bottom) },
      focus: document.activeElement?.textContent?.trim() ?? '',
    };
  });
  const opened = () => until(page, () => !!document.querySelector('cd-context-menu [role="menu"]:popover-open'));
  const closed = () => until(page, () => !document.querySelector('cd-context-menu [role="menu"]:popover-open'));
  const browserMenu = () => page.evaluate(() => /** @type {any} */ (window).browserMenu);
  /** The toasts' texts. */
  const toasts = () => page.evaluate(() => [...document.querySelectorAll('cd-toast')].map((t) => t.textContent?.trim().replace(/\s+/g, ' ')));
  /** Right-clicks `sel` at its middle, or `at` inside it. @param {string} sel @param {{ x: number, y: number }} [at] @param {string[]} [modifiers] */
  const rightClick = (sel, at, modifiers) => page.click(sel, { button: 'right', position: at, modifiers: /** @type {any} */ (modifiers) });

  const ITEMS = ['Open', 'Rename…', 'Identify', 'Copy name', 'Copy value', '—', 'Remove (danger)'];

  test('a right click on a row shows its actions at the pointer, named after it, the same as its "⋯"; the browser’s menu doesn’t show', async () => {
    await rightClick(row('Port 1'), { x: 40, y: 10 });
    await opened();
    const box = /** @type {{ x: number, y: number, width: number, height: number }} */ (await page.locator(row('Port 1')).boundingBox());
    const m = await menu();
    assert.equal(m?.name, 'Menu for Port 1');
    assert.deepEqual(m?.items, ITEMS);
    assert.deepEqual([m?.box.left, m?.box.top], [Math.round(box.x + 40), Math.round(box.y + 10)], 'right of and below the pointer');
    assert.equal(m?.focus, 'Open', 'the first item has the focus');
    assert.equal(await browserMenu(), false);
    await page.keyboard.press('Escape');
    await closed();
    // The "⋯" shows the same.
    await page.click(`${row('Port 1')} cd-menu cd-button button`);
    await until(page, () => !!document.querySelector('cd-item cd-menu [role="menu"]:popover-open'));
    const dots = await page.evaluate(() => [...document.querySelectorAll('cd-item cd-menu [role="menu"]:popover-open :is(.kit-menu-item, .kit-menu-sep)')]
      .map((el) => (el.matches('.kit-menu-sep') ? '—' : `${el.textContent?.trim()}${el.matches('.danger') ? ' (danger)' : ''}`)));
    assert.deepEqual(dots, ITEMS);
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector(':popover-open'));
  });

  test('an item runs its action; the arrows and a letter move, Enter chooses', async () => {
    await rightClick(row('Port 2'));
    await opened();
    await page.keyboard.press('i');
    assert.equal((await menu())?.focus, 'Identify');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    assert.equal((await menu())?.focus, 'Copy value');
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('Enter');
    await closed();
    await until(page, () => [...document.querySelectorAll('cd-toast')].some((t) => t.textContent?.includes('Port 2 identified')));
    // With the mouse.
    await rightClick(row('Pump'));
    await opened();
    await page.click('cd-context-menu .kit-menu-item:has-text("Remove")');
    await closed();
    assert.ok((await toasts()).some((t) => t.includes('Pump removed')));
  });

  test('Shift+F10 and the Menu key open the focused row’s menu at it; Escape gives the focus back', async () => {
    const btn = `${row('Port 2')} cd-menu cd-button button`;
    for (const keys of ['Shift+F10', 'ContextMenu']) {
      await page.focus(btn);
      await page.keyboard.press(keys);
      await opened();
      const m = await menu();
      assert.equal(m?.name, 'Menu for Port 2', keys);
      assert.deepEqual(m?.items, ITEMS, keys);
      const at = /** @type {{ x: number, y: number, height: number }} */ (await page.locator(btn).boundingBox());
      assert.ok(Math.abs((m?.box.top ?? 0) - (at.y + at.height + 4)) <= 1, `${keys}: under the focused element`);
      assert.equal(await page.evaluate(() => document.querySelectorAll(':popover-open').length), 1, `${keys}: one menu`);
      await page.keyboard.press('Escape');
      await closed();
      assert.ok(await page.evaluate((s) => document.activeElement === document.querySelector(s), btn), `${keys}: the focus is back`);
    }
    // An action chosen with the keyboard gives the focus back before it runs.
    await page.focus(btn);
    await page.keyboard.press('Shift+F10');
    await opened();
    await page.keyboard.press('Enter');
    await closed();
    assert.ok(await page.evaluate((s) => document.activeElement === document.querySelector(s), btn));
  });

  test('the browser keeps its menu in a text field, on selected text and with Shift; elsewhere in the app nothing shows', async () => {
    const field = `${L} cd-field[label="A note"] input`;
    await rightClick(field);
    assert.equal(await browserMenu(), true, 'a text field');
    assert.equal(await menu(), null);
    // Selected text in a row.
    await page.evaluate((s) => {
      const name = /** @type {Element} */ (document.querySelector(s)?.querySelector('.kit-item-heading, [class*="heading"]') ?? document.querySelector(s));
      const range = document.createRange();
      range.selectNodeContents(name);
      getSelection()?.removeAllRanges();
      getSelection()?.addRange(range);
    }, row('Port 1'));
    const sel = await page.evaluate(() => {
      const r = getSelection()?.getRangeAt(0).getClientRects()[0];
      return r ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null;
    });
    assert.ok(sel);
    await page.mouse.click(sel.x, sel.y, { button: 'right' });
    assert.equal(await browserMenu(), true, 'selected text');
    assert.equal(await menu(), null);
    await page.evaluate(() => getSelection()?.removeAllRanges());
    // Shift held.
    await rightClick(row('Port 1'), undefined, ['Shift']);
    assert.equal(await browserMenu(), true, 'Shift');
    assert.equal(await menu(), null);
    // The page's empty space: neither.
    await page.mouse.click(5, 890, { button: 'right' });
    assert.equal(await browserMenu(), false, 'an empty area');
    assert.equal(await menu(), null);
  });

  test('at the window’s edges it opens to the left of and above the pointer, inside the window', async () => {
    const size = page.viewportSize() ?? { width: 1400, height: 900 };
    // A row moved to the bottom right corner.
    await page.evaluate((s) => {
      const el = /** @type {HTMLElement} */ (document.querySelector(s));
      el.style.position = 'fixed';
      el.style.right = '0';
      el.style.bottom = '0';
      el.style.width = '300px';
    }, row('Pump'));
    const box = /** @type {{ x: number, y: number, width: number, height: number }} */ (await page.locator(row('Pump')).boundingBox());
    const x = Math.round(box.x + box.width - 6);
    const y = Math.round(box.y + box.height - 6);
    await page.mouse.click(x, y, { button: 'right' });
    await opened();
    const m = /** @type {any} */ (await menu());
    assert.equal(m.box.right, x, 'its right edge at the pointer');
    assert.equal(m.box.bottom, y, 'its bottom edge at the pointer');
    assert.ok(m.box.left >= 0 && m.box.top >= 0 && m.box.right <= size.width && m.box.bottom <= size.height);
    await page.keyboard.press('Escape');
    await closed();
    await page.evaluate((s) => { /** @type {HTMLElement} */ (document.querySelector(s)).removeAttribute('style'); }, row('Pump'));
  });

  test('it closes with a click elsewhere, a scroll and a change of size; a right click elsewhere opens the other’s', async () => {
    await rightClick(row('Port 1'));
    await opened();
    await page.mouse.click(5, 890);
    await closed();

    await rightClick(row('Port 1'));
    await opened();
    await rightClick(row('Port 2'));
    await until(page, () => document.querySelector('cd-context-menu [role="menu"]:popover-open')?.getAttribute('aria-label') === 'Menu for Port 2');
    assert.equal(await page.evaluate(() => document.querySelectorAll(':popover-open').length), 1);
    // A right click where there is nothing closes it, and shows nothing.
    await page.mouse.click(5, 890, { button: 'right' });
    await closed();

    await rightClick(row('Port 1'));
    await opened();
    await page.mouse.wheel(0, 200);
    await closed();

    await page.evaluate(() => window.scrollTo(0, 0));
    await rightClick(row('Port 1'));
    await opened();
    await page.setViewportSize({ width: 1300, height: 900 });
    await closed();
    await page.setViewportSize({ width: 1400, height: 900 });
    assert.deepEqual(problems, []);
  });
});
