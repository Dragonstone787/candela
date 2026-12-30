// The component kit (js/kit/) on its page (#/kit) in a browser: every sample in
// both themes without errors or policy violations, every control named for
// screen readers, and each component worked with the keyboard alone.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { packProblems, skipReason, start, unnamedControls, until } from './harness.js';

const skip = await skipReason();

/** The light pane of the kit page: every sample is in it once. */
const L = 'cd-section[data-theme="light"]';
const TAGS = ['cd-page', 'cd-section', 'cd-grid', 'cd-split', 'cd-prose', 'cd-toolbar', 'cd-stack', 'cd-form', 'cd-form-row', 'cd-setting-row',
  'cd-button', 'cd-field', 'cd-switch', 'cd-select', 'cd-segmented', 'cd-slider', 'cd-help', 'cd-card', 'cd-tabs', 'cd-dialog',
  'cd-toast', 'cd-badge', 'cd-note', 'cd-empty', 'cd-list', 'cd-item', 'cd-value-table',
  'cd-popover', 'cd-menu', 'cd-tooltip', 'cd-sheet', 'cd-colour', 'cd-colour-picker', 'cd-swatches', 'cd-file-drop',
  'cd-input', 'cd-number', 'cd-hotkey', 'cd-keys', 'cd-keymap', 'cd-mousemap', 'cd-keyboard', 'cd-banner', 'cd-status-chips',
  'cd-progress', 'cd-steps', 'cd-qr', 'cd-theme-card', 'cd-contrast-report', 'cd-harvest', 'cd-part-row'];

describe('the component kit', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  for (const scheme of /** @type {const} */ (['light', 'dark'])) {
    test(`${scheme}: every sample shows, without errors, and every control has a name`, async () => {
      const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme });
      await page.goto(`${h.url}/#/kit`);
      await page.waitForSelector(`${L} cd-value-table table`);
      const absent = await page.evaluate((tags) => tags.filter((t) => !document.querySelector(t)), TAGS);
      assert.deepEqual(absent, [], 'every component has a sample');
      const panes = await page.evaluate(() => [...document.querySelectorAll('cd-section[data-theme]')]
        .map((s) => s.querySelectorAll('cd-card').length));
      assert.equal(panes.length, 2);
      assert.equal(panes[0], panes[1], 'both themes show the same samples');
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(problems, []);
      await context.close();
    });
  }

  describe('with the keyboard', () => {
    /** @type {import('playwright-core').Page} */
    let page;
    /** @type {string[]} */
    let problems;
    before(async () => {
      ({ page, problems } = await h.page({ width: 1600, height: 1000 }));
      await page.goto(`${h.url}/#/kit`);
      await page.waitForSelector(`${L} cd-value-table table`);
      // What the components tell their owners, in order.
      await page.evaluate(() => {
        const w = /** @type {any} */ (window);
        w.told = [];
        for (const type of ['change', 'input', 'toggle', 'open']) {
          document.addEventListener(type, (e) => {
            const t = /** @type {HTMLElement} */ (e.target);
            if (t.localName?.startsWith('cd-')) w.told.push(`${type} ${t.getAttribute('label') || t.getAttribute('heading') || t.localName}`);
          }, true);
        }
      });
    });
    const told = () => page.evaluate(() => /** @type {any} */ (window).told.splice(0));
    /** The focused element's name: its aria-label, its label's text, else its text. */
    const focused = () => page.evaluate(() => {
      const a = /** @type {HTMLInputElement | null} */ (document.activeElement);
      if (!a) return '';
      const labels = a.labels?.length ? [...a.labels].map((l) => l.textContent?.trim()).join(' ') : '';
      return a.getAttribute('aria-label') || labels || a.textContent?.trim() || a.localName;
    });
    const toastSaid = (/** @type {string} */ text) => until(page,
      (t) => [...document.querySelectorAll('#toasts cd-toast')].some((x) => x.textContent?.includes(t)), text);

    test('buttons: Enter and Space press them; disabled ones are skipped; busy and toggle states are told', async () => {
      await told();
      await page.focus(`${L} cd-button[label="Default"] button`);
      await page.keyboard.press('Enter');
      await toastSaid('Default pressed');
      const n = await page.locator('#toasts cd-toast').count();
      await page.focus(`${L} cd-button[label="Default"] button`);
      await page.keyboard.press('Space');
      await until(page, (k) => document.querySelectorAll('#toasts cd-toast').length > k, n);
      const r = await page.evaluate((sel) => {
        const b = (/** @type {string} */ l) => /** @type {HTMLButtonElement} */ (document.querySelector(`${sel} cd-button[label="${l}"] :is(button, a)`));
        return {
          disabled: b('Disabled').disabled,
          busy: [document.querySelector(`${sel} cd-button[busy] button`)?.getAttribute('aria-busy'), document.querySelector(`${sel} cd-button[busy] button`)?.textContent?.trim()],
          pressed: b('Linked').getAttribute('aria-pressed'),
          iconOnly: b('Edit').getAttribute('aria-label'),
        };
      }, L);
      assert.deepEqual(r, { disabled: true, busy: ['true', 'Saving…'], pressed: 'true', iconOnly: 'Edit' });
      // Shift+Tab from the busy button skips the two disabled ones before it.
      await page.focus(`${L} cd-button[busy] button`);
      await page.keyboard.press('Shift+Tab');
      assert.equal(await focused(), 'Linked');
    });

    test('fields: a number is clamped when it counts; Escape empties a search', async () => {
      await told();
      const limit = `${L} cd-field[label="Limit"] input`;
      await page.focus(limit);
      await page.keyboard.press('ControlOrMeta+a');
      await page.keyboard.type('500');
      await page.keyboard.press('Enter');
      assert.equal(await page.inputValue(limit), '120');
      assert.equal(await page.evaluate((s) => /** @type {any} */ (document.querySelector(s)?.closest('cd-field'))?.value, limit), 120);
      assert.deepEqual(await told(), ['input Limit', 'change Limit']);

      const search = `${L} cd-field[label="Search"] input`;
      await page.focus(search);
      await page.keyboard.type('fan');
      assert.equal((await told()).length, 3, 'input at each keystroke');
      await page.keyboard.press('Escape');
      assert.equal(await page.inputValue(search), '');
      assert.deepEqual(await told(), ['input Search', 'change Search']);

      // The error and the help are read with the field.
      const described = await page.evaluate((sel) => {
        const input = /** @type {HTMLInputElement} */ (document.querySelector(`${sel} cd-field[error] input`));
        return (input.getAttribute('aria-describedby') || '').split(' ').map((id) => document.getElementById(id)?.textContent?.trim());
      }, L);
      assert.ok(described.includes('A name is needed.'), `described by: ${described.join(' | ')}`);
    });

    test('a switch turns with Space; a disabled one is out of reach', async () => {
      await told();
      const sw = `${L} cd-switch[label="Show in the tray"] input`;
      await page.focus(sw);
      assert.equal(await page.getAttribute(sw, 'role'), 'switch');
      await page.keyboard.press('Space');
      assert.equal(await page.isChecked(sw), true);
      assert.equal(await page.evaluate((s) => /** @type {any} */ (document.querySelector(s)?.closest('cd-switch'))?.checked, sw), true);
      await page.keyboard.press('Space');
      assert.equal(await page.isChecked(sw), false);
      assert.deepEqual(await told(), ['change Show in the tray', 'change Show in the tray']);
      assert.equal(await page.isDisabled(`${L} cd-switch[label="Off and disabled"] input`), true);
    });

    test('a segmented choice moves with the arrow keys', async () => {
      await told();
      const group = `${L} cd-segmented[label="When it fires"]`;
      await page.focus(`${group} input[value="none"]`);
      await page.keyboard.press('ArrowRight');
      assert.equal(await page.isChecked(`${group} input[value="shutdown"]`), true);
      assert.equal(await page.evaluate((s) => /** @type {any} */ (document.querySelector(s)).value, group), 'shutdown');
      assert.equal(await page.getAttribute(`${group} [role="radiogroup"]`, 'aria-label'), 'When it fires');
      assert.deepEqual(await told(), ['change When it fires']);
    });

    test('a list: arrow steps count on Enter, and Escape puts the last choice back', async () => {
      await told();
      const sel = `${L} cd-select[label="Fan speed"] select`;
      await page.focus(sel);
      await page.keyboard.press('ArrowDown');
      assert.equal(await page.inputValue(sel), 'max');
      await page.keyboard.press('Escape');
      assert.equal(await page.inputValue(sel), 'quiet');
      assert.deepEqual(await told(), [], 'nothing counted');
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('Enter');
      assert.equal(await page.evaluate((s) => /** @type {any} */ (document.querySelector(s)?.closest('cd-select'))?.value, sel), 'max');
      assert.deepEqual(await told(), ['change Fan speed']);
      const unknown = await page.evaluate((s) => /** @type {HTMLSelectElement} */ (document.querySelector(`${s} cd-select[label="Unknown value"] select`)).selectedOptions[0].textContent, L);
      assert.equal(unknown, 'turbo (unknown)');
    });

    test('a slider steps with the arrow keys; its field takes an exact number, clamped', async () => {
      await told();
      const slider = `${L} cd-slider[label="Clock offset"]`;
      await page.focus(`${slider} input[type="range"]`);
      await page.keyboard.press('ArrowRight');
      assert.equal(await page.inputValue(`${slider} input[type="number"]`), '-70');
      await page.keyboard.press('End');
      assert.equal(await page.inputValue(`${slider} input[type="number"]`), '200');
      await told();
      await page.focus(`${slider} input[type="number"]`);
      await page.keyboard.press('ControlOrMeta+a');
      await page.keyboard.type('-999');
      await page.keyboard.press('Enter');
      assert.equal(await page.inputValue(`${slider} input[type="number"]`), '-200');
      assert.equal(await page.inputValue(`${slider} input[type="range"]`), '-200');
      assert.deepEqual(await told(), ['input Clock offset', 'change Clock offset']);
      assert.equal(await page.getAttribute(`${slider} input[type="number"]`, 'aria-label'), 'Clock offset in MHz');
    });

    test('a "?" opens its help with Enter, and Escape closes it and gives the focus back', async () => {
      await told();
      const btn = `${L} cd-field[label="Reference with long help"] cd-help button`;
      await page.focus(btn);
      await page.keyboard.press('Enter');
      const tip = await until(page, () => {
        const pop = document.querySelector('.tip');
        return pop && { text: pop.textContent, inside: pop.contains(document.activeElement) };
      });
      assert.match(String(tip.text), /Long help goes behind the question mark/);
      assert.ok(tip.inside, 'the focus is in the popover');
      assert.equal(await page.getAttribute(btn, 'aria-expanded'), 'true');
      await page.keyboard.press('Escape');
      await until(page, () => !document.querySelector('.tip'));
      assert.equal(await page.evaluate((s) => document.activeElement === document.querySelector(s), btn), true);
      assert.equal(await page.getAttribute(btn, 'aria-expanded'), 'false');
    });

    test('tabs: the arrow keys, Home and End move between them, past a disabled one', async () => {
      await told();
      const tabs = `${L} cd-tabs[label="Sample tabs"]`;
      const selected = () => page.evaluate((s) => document.querySelector(`${s} [aria-selected="true"]`)?.textContent?.trim(), tabs);
      await page.focus(`${tabs} [aria-selected="true"]`);
      await page.keyboard.press('ArrowRight');
      assert.equal(await selected(), 'Calculated');
      assert.equal(await focused(), 'Calculated');
      assert.match(String(await page.evaluate((s) => document.getElementById(String(document.querySelector(`${s} [role="tab"]`)?.getAttribute('aria-controls')))?.textContent, tabs)), /Calculated/);
      await page.keyboard.press('End');
      assert.equal(await selected(), 'Alerts');
      await page.keyboard.press('ArrowRight');
      assert.equal(await selected(), 'Readings', 'round to the first');
      await page.keyboard.press('ArrowLeft');
      assert.equal(await selected(), 'Alerts');
      await page.keyboard.press('Home');
      assert.equal(await selected(), 'Readings');
      // Only the selected tab is in the Tab order.
      assert.deepEqual(await page.evaluate((s) => [...document.querySelectorAll(`${s} [role="tab"]`)].map((t) => t.getAttribute('tabindex')), tabs), ['0', '-1', '-1', '-1']);
      // Link tabs: the current one says so; a disabled one is not a link.
      const links = await page.evaluate((s) => [...document.querySelectorAll(`${s} cd-tabs[label="Sensors views"] a`)]
        .map((a) => `${a.textContent?.trim()}:${a.getAttribute('aria-current') || a.getAttribute('aria-disabled') || a.hasAttribute('href')}`), L);
      assert.deepEqual(links, ['Readings:page', 'Calculated:true', 'Alerts:true', 'Archived:true']);
      assert.equal(await page.evaluate((s) => document.querySelector(`${s} cd-tabs[label="Sensors views"] a[aria-disabled]`)?.hasAttribute('href'), L), false);
    });

    test('a dialog takes the focus, Escape closes it, and unsaved work is asked about first', async () => {
      await told();
      // A dialog over the page is a <cd-dialog> in the body until its `close` event.
      const open = `${L} cd-button[label="Open a dialog"] button`;
      await page.focus(open);
      await page.keyboard.press('Enter');
      await until(page, () => !!document.activeElement?.closest('dialog[open]:not(.kit-inline)'));
      assert.equal(await page.evaluate(() => document.querySelector('dialog[open]:not(.kit-inline) h2')?.textContent), 'Rename the sensor');
      assert.equal(await focused(), 'Name');
      await page.keyboard.press('Escape');
      await until(page, () => !document.querySelector('body > cd-dialog'));
      assert.equal(await page.evaluate((s) => document.activeElement === document.querySelector(s), open), true, 'the focus goes back');

      await page.keyboard.press('Enter');
      await until(page, () => !!document.activeElement?.closest('dialog[open]:not(.kit-inline)'));
      await page.keyboard.type(' loop');
      await page.keyboard.press('Escape');
      await until(page, () => document.querySelectorAll('body > cd-dialog').length === 2);
      assert.equal(await focused(), 'Keep editing');
      await page.keyboard.press('Enter');
      await until(page, () => document.querySelectorAll('body > cd-dialog').length === 1);
      await page.keyboard.press('Escape');
      await until(page, () => document.querySelectorAll('body > cd-dialog').length === 2);
      await page.keyboard.press('Tab');
      assert.equal(await focused(), 'Discard');
      await page.keyboard.press('Enter');
      await until(page, () => !document.querySelector('body > cd-dialog'));
      assert.equal(await page.evaluate((s) => document.activeElement === document.querySelector(s), open), true);
    });

    test('a confirmation has the safe answer focused; Escape gives it too', async () => {
      await told();
      await page.focus(`${L} cd-button[label="Ask to confirm"] button`);
      await page.keyboard.press('Enter');
      await until(page, () => !!document.activeElement?.closest('dialog[open]:not(.kit-inline)'));
      assert.equal(await focused(), 'Cancel');
      await page.keyboard.press('Escape');
      await toastSaid('Kept');
      await page.keyboard.press('Enter');
      await until(page, () => !!document.activeElement?.closest('dialog[open]:not(.kit-inline)'));
      await page.keyboard.press('Tab');
      assert.equal(await focused(), 'Delete');
      await page.keyboard.press('Enter');
      await toastSaid('Deleted');
    });

    test('toasts: polite unless urgent, and × closes one', async () => {
      await told();
      await page.focus(`${L} cd-button[label="Show a toast"] button`);
      await page.keyboard.press('Enter');
      await toastSaid('Profile saved');
      const r = await page.evaluate((sel) => ({
        live: document.getElementById('toasts')?.getAttribute('aria-live'),
        urgent: [...document.querySelectorAll(`${sel} cd-toast`)].map((t) => `${t.getAttribute('kind')}:${t.getAttribute('role') || ''}`),
      }), L);
      assert.equal(r.live, 'polite');
      assert.deepEqual(r.urgent, ['info:', 'ok:', 'warn:alert', 'error:alert', 'ok:']);
      const n = await page.locator('#toasts cd-toast').count();
      await page.focus('#toasts cd-toast:last-child cd-button[label="Dismiss"] button');
      await page.keyboard.press('Enter');
      await until(page, (k) => document.querySelectorAll('#toasts cd-toast').length < k, n);
    });

    test('a collapsible card and a table’s groups open and close with the keyboard', async () => {
      await told();
      const card = `${L} cd-card[heading="Collapsible"]`;
      await page.focus(`${card} .kit-card-toggle`);
      await page.keyboard.press('Enter');
      assert.equal(await page.getAttribute(`${card} .kit-card-toggle`, 'aria-expanded'), 'false');
      assert.equal(await page.isVisible(`${card} cd-value-table`), false);
      await page.keyboard.press('Space');
      assert.equal(await page.getAttribute(`${card} .kit-card-toggle`, 'aria-expanded'), 'true');
      assert.equal(await page.isVisible(`${card} cd-value-table`), true);
      assert.deepEqual(await told(), ['toggle Collapsible', 'toggle Collapsible']);

      const rows = () => page.locator(`${card} tbody tr:not(.kit-vt-group)`).count();
      assert.equal(await rows(), 2, 'Fans starts closed');
      await page.focus(`${card} tbody:nth-of-type(2) .kit-vt-toggle`);
      await page.keyboard.press('Enter');
      assert.equal(await rows(), 4);
      assert.equal(await page.getAttribute(`${card} tbody:nth-of-type(2) .kit-vt-toggle`, 'aria-expanded'), 'true');
      await page.keyboard.press('Enter');
      assert.equal(await rows(), 2);
    });

    test('list rows open with Enter; their switches work on their own', async () => {
      await told();
      const row = `${L} cd-item[heading="Total power"] .kit-item-main`;
      await page.focus(row);
      await page.keyboard.press('Enter');
      assert.deepEqual(await told(), ['open Total power']);
      assert.equal(await page.evaluate((s) => document.querySelector(`${s} cd-item[heading="A row that opens nothing"] button`), L), null);
      const sw = `${L} cd-switch[label="Room alert on"] input`;
      await page.focus(sw);
      await page.keyboard.press('Space');
      assert.equal(await page.isChecked(sw), true);
      assert.deepEqual(await told(), ['change Room alert on']);
    });

    test('a mouse: marks on all seven parts in the series colours, the picked part pressed, the arrow keys through the parts that can be picked', async () => {
      const game = `${L} cd-mousemap[label="A game's mouse"]`;
      const hotkeys = `${L} cd-mousemap[label="Hotkeys"]`;
      const r = await page.evaluate(([game, hotkeys, look]) => {
        const parts = (/** @type {string} */ s) => /** @type {HTMLElement[]} */ ([...document.querySelectorAll(`${s} [data-button]`)]);
        const at = (/** @type {string} */ s, /** @type {string} */ id) => /** @type {HTMLElement} */ (document.querySelector(`${s} [data-button="${id}"]`));
        /** A series colour as the theme there has it. @param {number} n */
        const series = (n) => {
          const probe = document.createElement('span');
          probe.style.color = `var(--series-${n})`;
          document.querySelector(game)?.append(probe);
          const colour = getComputedStyle(probe).color;
          probe.remove();
          return colour;
        };
        /** A part's shape: the last of its two paths has its colour and its line. @param {string} id */
        const shape = (id) => getComputedStyle(/** @type {Element} */ (at(game, id).querySelector('.kit-mousemap-shape > path:last-child')));
        const line = (/** @type {string} */ id) => shape(id).stroke;
        /** What a click gets near the top, in the middle and near the bottom of a part. @param {string} s @param {string} id */
        const hit = (s, id) => {
          const b = at(s, id).getBoundingClientRect();
          return [b.top + 2, b.top + b.height / 2, b.bottom - 2].map((y) => /** @type {HTMLElement | null} */ (document.elementFromPoint(b.left + b.width / 2, y)?.closest('[data-button]'))?.dataset.button);
        };
        document.querySelector(game)?.scrollIntoView({ block: 'center' });
        return {
          labels: parts(game).filter((p) => p.localName === 'button').map((p) => p.getAttribute('aria-label')),
          colours: parts(game).map((p) => `${p.dataset.button}:${p.dataset.color}`),
          lines: [line('MouseLeft') === series(1), line('MouseMiddle') === series(2), line('WheelDown') === series(3), line('MouseBack') === series(2)],
          words: parts(game).map((p) => p.textContent?.trim()).filter(Boolean),
          // One of Candela's hotkeys on a part: a dot at its nose end.
          dots: parts(game).filter((p) => p.querySelector('.kit-mousemap-corner')).map((p) => p.dataset.button),
          pressed: parts(game).filter((p) => p.getAttribute('aria-pressed') === 'true').map((p) => p.dataset.button),
          accent: line('MouseRight') === shape('MouseRight').fill && shape('MouseRight').fillOpacity === '1',
          hotkeys: parts(hotkeys).map((p) => `${p.localName}:${p.dataset.button}`),
          never: at(hotkeys, 'MouseLeft').title,
          look: parts(look).filter((p) => p.localName === 'button').map((p) => /** @type {HTMLButtonElement} */ (p).disabled),
          // The wheel's press as big with the turns drawn as without; each turn hit where it is.
          press: [hit(game, 'MouseMiddle'), at(game, 'MouseMiddle').offsetHeight === at(hotkeys, 'MouseMiddle').offsetHeight, hit(game, 'WheelUp'), hit(game, 'WheelDown')],
        };
      }, [game, hotkeys, `${L} cd-mousemap[label="Only to look at"]`]);
      assert.deepEqual(r, {
        labels: ['Left button: Fire', 'Right button: Aim down sights', 'Wheel turned up: Next weapon', 'Middle button: Ping', 'Wheel turned down: Previous weapon',
          'Forward button: Push to talk\nMark the map', 'Back button: Team voice\nCandela: Back button, Next profile'],
        colours: ['MouseLeft:1', 'MouseRight:1', 'WheelUp:3', 'MouseMiddle:2', 'WheelDown:3', 'MouseForward:2', 'MouseBack:2'],
        lines: [true, true, true, true],
        words: ['2'],
        dots: ['MouseBack'],
        pressed: ['MouseRight'],
        accent: true,
        // As hotkeys have them, by default: the wheel's press and the side buttons; no turns drawn.
        hotkeys: ['span:MouseLeft', 'span:MouseRight', 'button:MouseMiddle', 'button:MouseForward', 'button:MouseBack'],
        never: 'Left button: Every program needs the left and right buttons, so they can’t be hotkeys.',
        look: [true, true, true],
        press: [['MouseMiddle', 'MouseMiddle', 'MouseMiddle'], true, ['WheelUp', 'WheelUp', 'WheelUp'], ['WheelDown', 'WheelDown', 'WheelDown']],
      });
      // One stop for Tab, at the picked part; the arrow keys, Home and End from the nose back.
      assert.equal(await page.locator(`${game} button[tabindex="0"]`).getAttribute('data-button'), 'MouseRight');
      await page.focus(`${game} button[tabindex="0"]`);
      const on = () => page.evaluate(() => /** @type {HTMLElement} */ (document.activeElement).dataset.button);
      for (const [key, id] of [['ArrowRight', 'MouseForward'], ['ArrowDown', 'MouseBack'], ['ArrowRight', 'MouseBack'], ['Home', 'MouseLeft'],
        ['ArrowDown', 'WheelUp'], ['ArrowRight', 'MouseMiddle'], ['ArrowDown', 'WheelDown'], ['ArrowLeft', 'MouseMiddle'], ['End', 'MouseBack']]) {
        await page.keyboard.press(key);
        assert.equal(await on(), id, key);
      }
      // A part without a menu tells which it is.
      await page.evaluate(() => document.addEventListener('button', (e) => /** @type {any} */ (window).told.push(`button ${/** @type {CustomEvent} */ (e).detail.id}`)));
      await page.keyboard.press('ArrowUp');
      await page.keyboard.press('Enter');
      await page.focus(`${hotkeys} button[tabindex="0"]`);
      assert.equal(await on(), 'MouseMiddle');
      await page.keyboard.press('End');
      await page.keyboard.press('Space');
      assert.deepEqual(await told(), ['button MouseForward', 'button MouseBack']);
    });

    test('nothing went wrong on the way', () => {
      assert.deepEqual(problems, []);
    });
  });

  test('the two themes differ and share a wide window, packed cards fit together, and the page never runs wider than the window', async () => {
    for (const width of [280, 390, 1280, 2560, 5120]) {
      const { page, problems, context } = await h.page({ width, height: 900 });
      await page.goto(`${h.url}/#/kit`);
      await page.waitForSelector(`${L} cd-value-table table`);
      const r = await page.evaluate(() => {
        const [light, dark] = [...document.querySelectorAll('cd-section[data-theme]')].map((s) => getComputedStyle(s));
        const panes = [...document.querySelectorAll('cd-section[data-theme]')];
        return {
          over: document.documentElement.scrollWidth - window.innerWidth,
          halves: panes.map((s) => s.getBoundingClientRect().width / (s.parentElement?.getBoundingClientRect().width ?? 1)),
          backgrounds: [light.backgroundColor, dark.backgroundColor],
          text: [light.color, dark.color],
        };
      });
      assert.ok(r.over <= 0, `${width} px: ${r.over} px too wide`);
      // Side by side on a wide screen, each theme takes half the width.
      if (width >= 2560) assert.ok(r.halves.every((f) => f > 0.48), `${width} px: ${r.halves}`);
      assert.deepEqual(await packProblems(page), [], `${width} px`);
      assert.notEqual(r.backgrounds[0], r.backgrounds[1]);
      assert.notEqual(r.text[0], r.text[1]);
      assert.deepEqual(problems, []);
      await context.close();
    }
  });
});
