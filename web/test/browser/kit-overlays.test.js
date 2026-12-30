// Popovers, menus, tooltips and sheets (kit/popover.js, menu.js, tooltip.js,
// sheet.js) on the kit page in a browser: opened with the keyboard, the mouse and
// a finger, closed by Escape, a click elsewhere and Tab, the focus given back,
// kept in the window at its edges, and usable inside a modal dialog.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

/** The light pane of the kit page. */
const L = 'cd-section[data-theme="light"]';

describe('popovers and menus', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  /** @type {import('playwright-core').Page} */
  let page;
  /** @type {string[]} */
  let problems;
  before(async () => {
    h = await start();
    ({ page, problems } = await h.page({ width: 1600, height: 1000 }));
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${L} cd-menu[label="More for the CPU fan"] button`);
  });
  after(() => h?.close());

  /** The names of the panels that show. */
  const shown = () => page.evaluate(() => [...document.querySelectorAll(':popover-open')]
    .map((p) => p.getAttribute('aria-label') || document.getElementById(p.getAttribute('aria-labelledby') ?? '')?.textContent?.trim() || p.id));
  /** The focused element's name: its aria-label, its label's text, else its text. */
  const focused = () => page.evaluate(() => {
    const a = /** @type {HTMLInputElement | null} */ (document.activeElement);
    if (!a) return '';
    const labels = a.labels?.length ? [...a.labels].map((l) => l.textContent?.trim()).join(' ') : '';
    return a.getAttribute('aria-label') || labels || a.textContent?.trim() || a.localName;
  });
  const isFocused = (/** @type {string} */ sel) => page.evaluate((s) => document.activeElement === document.querySelector(s), sel);
  const closed = () => until(page, () => !document.querySelector(':popover-open'));

  test('a popover opens from its button with the focus inside; Escape closes it and gives the focus back', async () => {
    const btn = `${L} cd-popover[label="Rename the fan"] > cd-button > button`;
    await page.focus(btn);
    await page.keyboard.press('Enter');
    await until(page, () => !!document.querySelector(':popover-open'));
    assert.deepEqual(await shown(), ['Rename the fan']);
    const a11y = await page.evaluate((s) => {
      const b = /** @type {HTMLElement} */ (document.querySelector(s));
      const panel = document.getElementById(b.getAttribute('aria-controls') ?? '');
      return [b.getAttribute('aria-haspopup'), b.getAttribute('aria-expanded'), panel?.getAttribute('role'), panel?.getAttribute('aria-label')];
    }, btn);
    assert.deepEqual(a11y, ['dialog', 'true', 'dialog', 'Rename the fan']);
    assert.equal(await focused(), 'Name', 'the first control inside has the focus');
    await page.keyboard.press('Escape');
    await closed();
    assert.ok(await isFocused(btn), 'the focus is back on the button');
    assert.equal(await page.getAttribute(btn, 'aria-expanded'), 'false');
  });

  test('Tab past its last control closes a popover and goes on from its button', async () => {
    const btn = `${L} cd-popover[label="Rename the fan"] > cd-button > button`;
    await page.focus(btn);
    await page.keyboard.press('Enter');
    await until(page, () => !!document.querySelector(':popover-open'));
    await page.keyboard.press('Tab');
    assert.equal(await focused(), 'Cancel');
    await page.keyboard.press('Tab');
    assert.equal(await focused(), 'Save');
    await page.keyboard.press('Tab');
    await closed();
    assert.equal(await focused(), 'Shows only', 'the next control after the button');
  });

  test('a popover that only shows something leaves the focus on its button', async () => {
    const btn = `${L} cd-popover[label="About the reading"] > cd-button > button`;
    await page.focus(btn);
    await page.keyboard.press('Space');
    await until(page, () => !!document.querySelector(':popover-open'));
    assert.ok(await isFocused(btn));
    await page.keyboard.press('Escape');
    await closed();
    assert.ok(await isFocused(btn));
  });

  test('with the mouse: its button opens and closes it, and a click elsewhere closes it', async () => {
    const btn = `${L} cd-popover[label="Rename the fan"] > cd-button > button`;
    await page.click(btn);
    await until(page, () => !!document.querySelector(':popover-open'));
    await page.click(btn);
    await closed();
    await page.waitForTimeout(100);
    assert.deepEqual(await shown(), [], 'the click that closed it didn’t open it again');
    await page.click(btn);
    await until(page, () => !!document.querySelector(':popover-open'));
    await page.mouse.click(4, 4);
    await closed();
    // A click inside doesn't close it.
    await page.click(btn);
    await until(page, () => !!document.querySelector(':popover-open'));
    await page.click(':popover-open .kit-label');
    assert.deepEqual(await shown(), ['Rename the fan']);
    await page.click(`:popover-open cd-button[label="Save"] button`);
    await closed();
  });

  test('a menu: Enter opens it on the first item; arrows, Home, End and letters move; Enter chooses and the focus goes back', async () => {
    const btn = `${L} cd-menu[label="More for the CPU fan"] > cd-button > button`;
    await page.focus(btn);
    await page.keyboard.press('Enter');
    await until(page, () => document.activeElement?.getAttribute('role') === 'menuitem');
    assert.equal(await page.getAttribute(btn, 'aria-haspopup'), 'menu');
    assert.deepEqual(await shown(), ['More for the CPU fan']);
    assert.equal(await focused(), 'Rename');
    const steps = [['ArrowDown', 'Duplicate'], ['End', 'Remove'], ['ArrowDown', 'Rename'], ['ArrowUp', 'Remove'], ['Home', 'Rename'], ['g', 'Graph'], ['p', 'Pinned to the dashboard']];
    for (const [key, name] of steps) {
      await page.keyboard.press(key);
      assert.ok((await focused()).startsWith(name), `${key}: ${await focused()}`);
    }
    const items = await page.evaluate(() => [...document.querySelectorAll(':popover-open .kit-menu-item')]
      .map((i) => `${i.getAttribute('role')}:${i.getAttribute('aria-checked') ?? ''}:${i.getAttribute('aria-disabled') ?? ''}`));
    assert.deepEqual(items, ['menuitem::', 'menuitem::', 'menuitemcheckbox:true:', 'menuitemradio:true:', 'menuitemradio:false:', 'menuitem::true', 'menuitem::']);
    const group = await page.evaluate(() => {
      const g = document.querySelector(':popover-open [role="group"]');
      return document.getElementById(g?.getAttribute('aria-labelledby') ?? '')?.textContent;
    });
    assert.equal(group, 'Show as');
    // A disabled item is reached, but Enter doesn't choose it.
    await page.keyboard.press('End');
    await page.keyboard.press('ArrowUp');
    assert.ok((await focused()).startsWith('Export'));
    await page.keyboard.press('Enter');
    assert.deepEqual(await shown(), ['More for the CPU fan']);
    await page.keyboard.press('Home');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await closed();
    assert.ok(await isFocused(btn));
    await until(page, () => [...document.querySelectorAll('#toasts cd-toast')].some((t) => t.textContent?.includes('Duplicate chosen')));
  });

  test('a menu: Up on its button opens it on the last item; Tab closes it and goes on; Escape gives the focus back', async () => {
    const btn = `${L} cd-menu[label="More for the CPU fan"] > cd-button > button`;
    await page.focus(btn);
    await page.keyboard.press('ArrowUp');
    await until(page, () => document.activeElement?.getAttribute('role') === 'menuitem');
    assert.equal(await focused(), 'Remove');
    await page.keyboard.press('Tab');
    await closed();
    assert.equal(await focused(), 'Add', 'the control after the menu’s button');
    await page.focus(btn);
    await page.keyboard.press('ArrowDown');
    await until(page, () => document.activeElement?.getAttribute('role') === 'menuitem');
    assert.equal(await focused(), 'Rename');
    await page.keyboard.press('Escape');
    await closed();
    assert.ok(await isFocused(btn));
    // Without a label of its own, the button names the menu.
    await page.focus(`${L} cd-menu:not([label]):not([inline]) > cd-button > button`);
    await page.keyboard.press('Enter');
    await until(page, () => document.activeElement?.getAttribute('role') === 'menuitem');
    assert.deepEqual(await shown(), ['Add']);
    await page.keyboard.press('Escape');
    await closed();
  });

  test('a panel stays in the window: it flips above at the bottom, shifts in at the sides, and scrolls when too high', async () => {
    const at = await page.evaluate(async () => {
      const make = (/** @type {string} */ id, /** @type {Record<string, string>} */ where, /** @type {number} */ n, /** @type {string} */ placement) => {
        const m = /** @type {any} */ (document.createElement('cd-menu'));
        m.id = id;
        m.placement = placement;
        m.items = Array.from({ length: n }, (_, i) => ({ label: `A rather long item number ${i + 1}` }));
        const b = document.createElement('button');
        b.textContent = id;
        b.style.position = 'fixed';
        for (const [k, v] of Object.entries(where)) b.style.setProperty(k, v);
        m.append(b);
        document.body.append(m);
        return /** @type {HTMLButtonElement} */ (b);
      };
      const out = /** @type {Record<string, unknown>} */ ({});
      const view = { w: document.documentElement.clientWidth, h: document.documentElement.clientHeight };
      for (const [id, where, n, placement] of /** @type {const} */ ([
        ['bottom-right', { right: '2px', bottom: '2px' }, 4, 'bottom-start'],
        ['top-left', { left: '2px', top: '2px' }, 4, 'bottom-end'],
        ['tall', { left: '300px', top: '600px' }, 60, 'bottom-start'],
      ])) {
        const b = make(id, where, n, placement);
        const menu = /** @type {any} */ (b.parentElement);
        await menu.updateComplete;
        b.click();
        const panel = /** @type {HTMLElement} */ (await new Promise((done, fail) => {
          let frames = 0;
          const look = () => {
            if (menu.shown) done(menu.panel);
            else if (++frames > 120) fail(new Error(`${id} never opened`));
            else requestAnimationFrame(look);
          };
          look();
        }));
        const r = panel.getBoundingClientRect();
        const br = b.getBoundingClientRect();
        out[id] = {
          placement: panel.dataset.placement,
          inside: r.left >= 7.5 && r.top >= 7.5 && r.right <= view.w - 7.5 && r.bottom <= view.h - 7.5,
          clear: r.bottom <= br.top + 0.5 || r.top >= br.bottom - 0.5,
          scrolls: panel.scrollHeight > panel.clientHeight + 1,
        };
        menu.hide();
        await new Promise((done) => requestAnimationFrame(done));
        b.parentElement?.remove();
      }
      return out;
    });
    assert.deepEqual(at, {
      'bottom-right': { placement: 'top-start', inside: true, clear: true, scrolls: false },
      'top-left': { placement: 'bottom-end', inside: true, clear: true, scrolls: false },
      tall: { placement: 'top-start', inside: true, clear: true, scrolls: true },
    });
  });

  test('in a modal dialog a menu works, and Escape closes the menu before the dialog', async () => {
    await page.evaluate(async () => {
      const { html } = await import('/js/base/lit.js');
      const { openDialog } = await import('/js/kit/index.js');
      openDialog({
        heading: 'A dialog with a menu',
        body: html`<cd-menu .items=${[{ label: 'First' }, { label: 'Second' }]}><cd-button label="Choose"></cd-button></cd-menu>`,
      });
    });
    const btn = 'body > cd-dialog cd-button[label="Choose"] button';
    await page.waitForSelector(btn);
    await page.click(btn);
    await until(page, () => document.activeElement?.getAttribute('role') === 'menuitem');
    assert.equal(await focused(), 'First');
    await page.keyboard.press('ArrowDown');
    assert.equal(await focused(), 'Second', 'not inert under the dialog');
    await page.keyboard.press('Escape');
    await closed();
    assert.ok(await isFocused(btn));
    assert.ok(await page.evaluate(() => !!document.querySelector('body > cd-dialog dialog[open]')), 'the dialog stays');
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('body > cd-dialog'));
  });

  test('a dialog that is a form sends with Enter, one that says no to Cancel stays, and a tall one keeps its height', async () => {
    await page.evaluate(async () => {
      const { html } = await import('/js/base/lit.js');
      const { openDialog } = await import('/js/kit/index.js');
      const w = /** @type {any} */ (window);
      w.sent = 0; w.asked = 0; w.stay = true; w.more = false;
      w.dlg = openDialog({
        heading: 'A form', tall: true,
        body: () => html`<cd-input autofocus label="Name" .value=${'Desk'}></cd-input>${w.more ? Array.from({ length: 60 }, () => html`<p>More</p>`) : ''}`,
        footer: html`<cd-button type="submit" primary label="Save"></cd-button>`,
        submit: () => { w.sent++; },
        onCancel: () => { w.asked++; return !w.stay; },
      });
    });
    const box = 'body > cd-dialog dialog[open]';
    await until(page, () => document.activeElement?.matches('dialog[open] input'));
    assert.equal(await page.evaluate(() => { const i = /** @type {HTMLInputElement} */ (document.activeElement); return i.value.slice(Number(i.selectionStart), Number(i.selectionEnd)); }), 'Desk', 'typed over');
    await page.keyboard.press('Enter');
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).sent), 1);
    const before = (await page.locator(box).boundingBox())?.height;
    await page.evaluate(async () => { const w = /** @type {any} */ (window); w.more = true; w.dlg.requestUpdate(); await w.dlg.updateComplete; });
    assert.equal((await page.locator(box).boundingBox())?.height, before);
    await page.keyboard.press('Escape');
    assert.equal(await page.locator(box).count(), 1, 'kept open');
    await page.evaluate(() => { /** @type {any} */ (window).stay = false; });
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('body > cd-dialog'));
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).asked), 2);
  });

  test('a tooltip shows at once for the keyboard, describes its control, and Escape hides it without moving the focus', async () => {
    const btn = `${L} cd-tooltip[text="Sync all lighting to this device"] > cd-button > button`;
    await page.focus(`${L} cd-tooltip[text="Identify"] > cd-button > button`);
    await page.keyboard.press('Shift+Tab');
    assert.ok(await isFocused(btn));
    await until(page, () => !!document.querySelector('.kit-tip:popover-open'));
    const r = await page.evaluate((s) => {
      const b = /** @type {HTMLElement} */ (document.querySelector(s));
      const tip = /** @type {HTMLElement} */ (document.querySelector('.kit-tip:popover-open'));
      const tr = tip.getBoundingClientRect();
      const br = b.getBoundingClientRect();
      return { text: tip.textContent, role: tip.getAttribute('role'), described: b.getAttribute('aria-describedby') === tip.id, above: tr.bottom <= br.top };
    }, btn);
    assert.deepEqual(r, { text: 'Sync all lighting to this device', role: 'tooltip', described: true, above: true });
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('.kit-tip:popover-open'));
    assert.ok(await isFocused(btn), 'the focus stays');
    // Only repeating the name, it isn't read twice.
    assert.equal(await page.getAttribute(`${L} cd-tooltip[text="Identify"] > cd-button > button`, 'aria-describedby'), null);
    await page.keyboard.press('Tab');
    await until(page, () => document.querySelector('.kit-tip:popover-open')?.textContent === 'Identify');
    await page.keyboard.press('Tab');
    await until(page, () => document.querySelector('.kit-tip:popover-open')?.textContent === 'Ctrl+Z');
    await page.keyboard.press('Tab');
    await until(page, () => !document.querySelector('.kit-tip:popover-open'));
  });

  test('a tooltip shown by the keyboard stays when the focus scrolls its control into view', async () => {
    const btn = `${L} cd-tooltip[text="Sync all lighting to this device"] > cd-button > button`;
    await page.focus(`${L} cd-tooltip[text="Identify"] > cd-button > button`);
    await page.evaluate(() => { for (const el of document.querySelectorAll('*')) if (el.scrollTop) el.scrollTop = 0; });
    await page.evaluate((s) => {
      const b = /** @type {HTMLElement} */ (document.querySelector(s));
      const from = b.getBoundingClientRect().top;
      const space = document.createElement('div');
      space.id = 'space';
      space.style.height = `${Math.max(0, innerHeight * 2 - from)}px`;
      /** @type {HTMLElement} */ (b.closest('cd-section')).before(space);
      for (const el of document.querySelectorAll('*')) if (el.scrollTop) el.scrollTop = 0;
    }, btn);
    await page.keyboard.press('Shift+Tab');
    await page.waitForTimeout(300);
    const r = await page.evaluate((s) => {
      const b = /** @type {HTMLElement} */ (document.querySelector(s)).getBoundingClientRect();
      const tip = document.querySelector('.kit-tip:popover-open')?.getBoundingClientRect();
      return { seen: b.top >= 0 && b.bottom <= innerHeight, gap: tip ? Math.round(Math.max(b.top - tip.bottom, tip.top - b.bottom)) : null };
    }, btn);
    assert.deepEqual(r, { seen: true, gap: 6 });
    await page.keyboard.press('Escape');
    await page.evaluate(() => document.getElementById('space')?.remove());
  });

  test('a tooltip shows for a pointer that rests, stays while it moves onto it, and goes when it leaves', async () => {
    const btn = `${L} cd-tooltip[text="Ctrl+Z"] > cd-button > button`;
    await page.hover(btn);
    assert.equal(await page.evaluate(() => !!document.querySelector('.kit-tip:popover-open')), false, 'not at once');
    await until(page, () => !!document.querySelector('.kit-tip:popover-open'));
    const tip = await page.locator('.kit-tip:popover-open').boundingBox();
    assert.ok(tip);
    await page.mouse.move(tip.x + tip.width / 2, tip.y + tip.height / 2, { steps: 4 });
    await page.waitForTimeout(250);
    assert.equal(await page.evaluate(() => !!document.querySelector('.kit-tip:popover-open')), true, 'it stays under the pointer');
    await page.mouse.move(2, 2);
    await until(page, () => !document.querySelector('.kit-tip:popover-open'));
  });

  test('a sheet beside the page: the focus goes in, the page stays in use, Escape closes it and the focus comes back', async () => {
    const btn = `${L} cd-button[label="Add a card"] > button`;
    await page.click(btn);
    await until(page, () => !!document.querySelector('dialog.kit-sheet:popover-open'));
    assert.equal(await focused(), 'Find a card');
    const r = await page.evaluate(() => {
      const d = /** @type {HTMLDialogElement} */ (document.querySelector('dialog.kit-sheet:popover-open'));
      const box = d.getBoundingClientRect();
      return { modal: d.matches(':modal'), right: Math.round(box.right) === document.documentElement.clientWidth, width: Math.round(box.width), name: document.getElementById(d.getAttribute('aria-labelledby') ?? '')?.textContent };
    });
    assert.deepEqual(r, { modal: false, right: true, width: 360, name: 'Add a card' });
    // The page beside it takes the focus and clicks.
    await page.focus(`${L} cd-button[label="Open a modal sheet"] > button`);
    assert.equal(await focused(), 'Open a modal sheet');
    assert.equal(await page.evaluate(() => !!document.querySelector('dialog.kit-sheet:popover-open')), true, 'still open');
    // Wider and back, from its header.
    await page.click('dialog.kit-sheet:popover-open .kit-sheet-size');
    assert.equal(await page.evaluate(() => Math.round(/** @type {HTMLElement} */ (document.querySelector('dialog.kit-sheet:popover-open')).getBoundingClientRect().width)), 720);
    assert.equal(await page.getAttribute('dialog.kit-sheet:popover-open .kit-sheet-size', 'aria-label'), 'Narrower');
    await page.click('dialog.kit-sheet:popover-open .kit-sheet-size');
    await page.focus('dialog.kit-sheet:popover-open input');
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog.kit-sheet:popover-open'));
    await until(page, (s) => document.activeElement === document.querySelector(s), btn);
  });

  test('a modal sheet keeps the focus, puts it on the control marked autofocus, and Escape gives it back', async () => {
    const btn = `${L} cd-button[label="Open a modal sheet"] > button`;
    await page.focus(btn);
    await page.keyboard.press('Enter');
    await until(page, () => !!document.querySelector('dialog.kit-sheet:modal'));
    assert.equal(await focused(), 'Title');
    for (let i = 0; i < 6; i++) {
      await page.keyboard.press('Tab');
      assert.ok(await page.evaluate(() => !!document.activeElement?.closest('dialog.kit-sheet:modal') || document.activeElement === document.body), `Tab ${i + 1} stays in the sheet`);
    }
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog.kit-sheet:modal'));
    await until(page, (s) => document.activeElement === document.querySelector(s), btn);
  });

  test('nothing went wrong on the way', () => {
    assert.deepEqual(problems, []);
  });
});

describe('a sheet on a phone', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('it comes up from the bottom; its handle switches half and full height, and a drag down closes it', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844, touch: true });
    await page.goto(`${h.url}/#/kit`);
    const btn = `${L} cd-button[label="Add a card"] > button`;
    await page.waitForSelector(btn);
    await page.click(btn);
    await until(page, () => !!document.querySelector('dialog.kit-sheet:popover-open'));
    const box = () => page.evaluate(() => {
      const r = /** @type {HTMLElement} */ (document.querySelector('dialog.kit-sheet:popover-open')).getBoundingClientRect();
      return { top: Math.round(r.top), bottom: Math.round(r.bottom), width: Math.round(r.width) };
    });
    const half = await box();
    assert.equal(half.bottom, 844);
    assert.equal(half.width, 390);
    assert.ok(half.top > 300 && half.top < 450, `about half: ${half.top}`);
    const handle = 'dialog.kit-sheet:popover-open .kit-sheet-handle';
    assert.equal(await page.getAttribute(handle, 'aria-label'), 'Full height');
    const size = await page.evaluate((s) => {
      const r = /** @type {HTMLElement} */ (document.querySelector(s)).getBoundingClientRect();
      return Math.round(r.height);
    }, handle);
    assert.ok(size >= 32, `the handle is a ${size} px target`);
    await page.focus(handle);
    await page.keyboard.press('Enter');
    await until(page, () => /** @type {HTMLElement} */ (document.querySelector('dialog.kit-sheet:popover-open')).getBoundingClientRect().top === 0);
    assert.equal(await page.getAttribute(handle, 'aria-label'), 'Half height');
    await page.keyboard.press('Enter');
    await until(page, () => /** @type {HTMLElement} */ (document.querySelector('dialog.kit-sheet:popover-open')).getBoundingClientRect().top > 300);
    // A drag down by a third of its height closes it.
    const h0 = await page.locator(handle).boundingBox();
    assert.ok(h0);
    await page.mouse.move(h0.x + h0.width / 2, h0.y + h0.height / 2);
    await page.mouse.down();
    await page.mouse.move(h0.x + h0.width / 2, h0.y + h0.height / 2 + 200, { steps: 8 });
    await page.mouse.up();
    await until(page, () => !document.querySelector('dialog.kit-sheet:popover-open'));

    // A touch on a control shows no tooltip (a long press is the system's).
    await page.tap(`${L} cd-tooltip[text="Ctrl+Z"] > cd-button > button`);
    await page.waitForTimeout(600);
    assert.equal(await page.evaluate(() => !!document.querySelector('.kit-tip:popover-open')), false);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
