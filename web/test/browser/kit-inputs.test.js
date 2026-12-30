// Colours, palettes and files (kit/colour.js, kit/swatches.js, kit/file-drop.js)
// on the kit page in a browser: worked with the keyboard alone and with the
// mouse, what they tell their owners, and what screen readers are told.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

/** The light pane of the kit page. */
const L = 'cd-section[data-theme="light"]';

describe('colours, palettes and files', { skip }, () => {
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
    await page.waitForSelector(`${L} cd-file-drop .kit-drop`);
    // What reaches the page from the components (their inner events stop inside).
    await page.evaluate(() => {
      const w = /** @type {any} */ (window);
      w.told = [];
      for (const type of ['change', 'input', 'reject']) {
        document.addEventListener(type, (e) => {
          const t = /** @type {HTMLElement} */ (e.target);
          if (t.localName?.startsWith('cd-')) w.told.push(`${type} ${t.getAttribute('label') || t.localName}`);
        });
      }
    });
  });
  after(() => h?.close());

  const told = () => page.evaluate(() => /** @type {any} */ (window).told.splice(0));
  /** The focused element's name: its aria-label, its label's text, else its text. */
  const focused = () => page.evaluate(() => {
    const a = /** @type {HTMLInputElement | null} */ (document.activeElement);
    if (!a) return '';
    const labels = a.labels?.length ? [...a.labels].map((l) => l.textContent?.trim()).join(' ') : '';
    const by = (a.getAttribute('aria-labelledby') ?? '').split(' ').map((id) => document.getElementById(id)?.textContent?.trim() ?? '').join(' ').trim();
    return a.getAttribute('aria-label') || by || labels || a.textContent?.trim() || a.localName;
  });
  const isFocused = (/** @type {string} */ sel) => page.evaluate((s) => document.activeElement === document.querySelector(s), sel);
  const value = (/** @type {string} */ sel) => page.evaluate((s) => /** @type {any} */ (document.querySelector(s))?.value, sel);
  const opened = () => until(page, () => !!document.querySelector(':popover-open'));
  const closed = () => until(page, () => !document.querySelector(':popover-open'));

  test('a colour control: the palette, the colour area, the hex field and “Original” change it; Escape gives the focus back', async () => {
    const accent = `${L} cd-colour[label="Accent"]`;
    const btn = `${accent} > cd-popover > .kit-colour-btn`;
    assert.equal(await page.getAttribute(btn, 'aria-haspopup'), 'dialog');
    await told();
    await page.focus(btn);
    await page.keyboard.press('Enter');
    await opened();
    assert.equal(await focused(), 'Canvas, #17181b', 'the palette first: its first swatch, as none is chosen');
    await page.keyboard.press('ArrowRight');
    assert.equal(await value(accent), '#2a2c31');
    assert.deepEqual(await told(), ['input Accent', 'change Accent']);

    await page.keyboard.press('Tab');
    assert.equal(await focused(), 'Saturation');
    const s0 = await page.evaluate(() => document.activeElement?.getAttribute('aria-valuetext'));
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowUp');
    const s1 = await page.evaluate(() => document.activeElement?.getAttribute('aria-valuetext'));
    assert.match(String(s1), /% saturation, \d+ % brightness/);
    assert.notEqual(s1, s0);
    assert.notEqual(await value(accent), '#2a2c31');
    assert.ok((await told()).includes('change Accent'));

    await page.keyboard.press('Tab');
    assert.equal(await focused(), 'Hue');
    await page.keyboard.press('Tab');
    assert.equal(await focused(), 'Hex');
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('ff0000');
    await page.keyboard.press('Enter');
    assert.equal(await value(accent), '#ff0000');
    assert.equal(await page.textContent(`${btn} .kit-colour-text`), '#ff0000');

    // Not a colour: told, and Escape puts the last good one back without closing.
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('zz');
    await page.keyboard.press('Enter');
    const err = await page.evaluate(() => {
      const f = /** @type {HTMLInputElement} */ (document.activeElement);
      return [f.getAttribute('aria-invalid'), document.getElementById(f.getAttribute('aria-describedby') ?? '')?.textContent];
    });
    assert.deepEqual(err, ['true', 'Use a hex colour, such as #5b9bff.']);
    await page.keyboard.press('Escape');
    assert.equal(await page.evaluate(() => /** @type {HTMLInputElement} */ (document.activeElement).value), '#ff0000');
    assert.ok(await page.evaluate(() => !!document.querySelector(':popover-open')), 'still open');

    await page.keyboard.press('Tab');
    assert.equal(await focused(), 'Back to #5b9bff');
    await page.keyboard.press('Enter');
    assert.equal(await value(accent), '#5b9bff');
    assert.equal(await page.getAttribute(':popover-open .kit-colour-original', 'aria-disabled'), 'true', 'it stays, with the focus');
    assert.equal(await focused(), 'Back to #5b9bff');
    await told();
    await page.keyboard.press('Escape');
    await closed();
    assert.ok(await isFocused(btn), 'the focus is back on the control');
    assert.equal(await page.getAttribute(btn, 'aria-expanded'), 'false');
  });

  test('a colour too faint for its background is marked, and its picker says what it needs', async () => {
    const faint = `${L} cd-colour[label="Faint text"]`;
    const btn = `${faint} > cd-popover > .kit-colour-btn`;
    const described = await page.evaluate((s) => {
      const b = /** @type {HTMLElement} */ (document.querySelector(s));
      return (b.getAttribute('aria-describedby') ?? '').split(' ').map((id) => document.getElementById(id)?.textContent?.trim()).join(' | ');
    }, btn);
    assert.match(described, /#a3a9b3, Low contrast/);
    assert.match(described, /Too faint on white/);
    assert.equal(await page.locator(`${btn} .kit-colour-low`).count(), 1);
    await page.click(btn);
    await opened();
    assert.match(String(await page.textContent(':popover-open .kit-colour-contrast.low')), /2\.\d\d : 1 on white: needs 4\.5 : 1/);
    await page.keyboard.press('Escape');
    await closed();
    // A colour that is enough isn't marked, nor one without a background to read on.
    await page.evaluate((s) => { /** @type {any} */ (document.querySelector(s)).value = '#3b82f6'; }, `${L} cd-colour[label="Accent"]`);
    await until(page, (s) => !document.querySelector(s), `${L} cd-colour[label="Accent"] .kit-colour-low`);
    assert.equal(await page.locator(`${L} cd-colour[label="Glow"] .kit-colour-low`).count(), 0);
  });

  test('a see-through colour has an opacity slider; the picker in the page takes a click in its area', async () => {
    const glow = `${L} cd-colour[label="Glow"]`;
    await page.click(`${glow} > cd-popover > .kit-colour-btn`);
    await opened();
    await page.focus(':popover-open input[aria-label="Opacity"]');
    assert.equal(await page.inputValue(':popover-open input[aria-label="Opacity"]'), '50');
    await page.keyboard.press('End');
    assert.equal(await value(glow), '#ff3355', 'opaque: six digits');
    await page.keyboard.press('ArrowLeft');
    assert.equal(await value(glow), '#ff3355fc');
    await page.keyboard.press('Escape');
    await closed();

    await told();
    const picker = `${L} cd-colour-picker[label="Button colour"]`;
    assert.match(String(await page.textContent(`${picker} .kit-colour-contrast`)), /4\.\d\d : 1 with white text: easy to read/);
    await page.locator(`${picker} .kit-colour-area`).scrollIntoViewIfNeeded();
    const box = await page.locator(`${picker} .kit-colour-area`).boundingBox();
    assert.ok(box);
    // Near the top left corner: nearly white, so white text on it is too faint.
    await page.mouse.click(box.x + 4, box.y + 4);
    const hex = String(await value(picker));
    assert.notEqual(hex, '#2f6fd6');
    assert.ok((await told()).includes('change Button colour'));
    assert.equal(await page.locator(`${picker} .kit-colour-contrast.low`).count(), 1, hex);
  });

  test('a palette to edit: arrows move, Enter changes a colour, Delete removes, Alt+arrows move, “+” adds', async () => {
    const sw = `${L} cd-swatches[label="Effect colours"]`;
    const tools = `${sw} .kit-sw-tools > button`;
    const colours = () => page.evaluate((s) => /** @type {any} */ (document.querySelector(s)).colours, sw);
    assert.equal(await page.getAttribute(`${sw} .kit-sw-tools`, 'role'), 'toolbar');
    await told();
    await page.focus(`${tools}:nth-child(1)`);
    await page.keyboard.press('ArrowRight');
    assert.equal(await focused(), 'Change Colour 2, #ffaa00');
    await page.keyboard.press('Enter');
    await opened();
    assert.equal(await focused(), 'Saturation');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    assert.equal(await focused(), 'Hex');
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('123456');
    await page.keyboard.press('Enter');
    assert.deepEqual(await colours(), ['#ff3355', '#123456', '#33cc66', '#3399ff', '#9b5cff']);
    assert.ok((await told()).includes('change Effect colours'));
    await page.keyboard.press('Escape');
    await closed();
    await until(page, (s) => document.activeElement === document.querySelector(s), `${tools}:nth-child(2)`);

    await page.keyboard.press('Delete');
    assert.deepEqual(await colours(), ['#ff3355', '#33cc66', '#3399ff', '#9b5cff']);
    await until(page, (s) => /removed/.test(document.querySelector(`${s} [role="status"]`)?.textContent ?? ''), sw);
    assert.equal(await focused(), 'Change Colour 2, #33cc66');
    await page.keyboard.press('Alt+ArrowLeft');
    assert.deepEqual(await colours(), ['#33cc66', '#ff3355', '#3399ff', '#9b5cff']);
    assert.equal(await focused(), 'Change Colour 1, #33cc66');
    assert.match(String(await page.textContent(`${sw} [role="status"]`)), /moved to place 1 of 4/);

    await page.keyboard.press('End');
    assert.equal(await focused(), 'Add a colour');
    await page.keyboard.press('Enter');
    await opened();
    assert.deepEqual(await colours(), ['#33cc66', '#ff3355', '#3399ff', '#9b5cff', '#9b5cff']);
    await page.keyboard.press('Escape');
    await closed();
    // On the new swatch, which the picker stood by (not the "+" it opened from).
    await until(page, (s) => document.activeElement === document.querySelector(s), `${tools}:nth-child(5)`);
    assert.equal(await page.evaluate((s) => [...document.querySelectorAll(`${s} .kit-sw-tools > button`)].filter((b) => b.getAttribute('tabindex') === '0').length, sw), 1, 'one Tab stop');
  });

  test('a palette’s swatches can be dragged into another order, and the drag opens nothing', async () => {
    const sw = `${L} cd-swatches[label="Effect colours"]`;
    const before = await page.evaluate((s) => /** @type {any} */ (document.querySelector(s)).colours, sw);
    await page.locator(`${sw} .kit-sw-tools`).scrollIntoViewIfNeeded();
    const first = await page.locator(`${sw} .kit-sw-tools > button:nth-child(1)`).boundingBox();
    const third = await page.locator(`${sw} .kit-sw-tools > button:nth-child(3)`).boundingBox();
    assert.ok(first && third);
    await page.mouse.move(first.x + first.width / 2, first.y + first.height / 2);
    await page.mouse.down();
    await page.mouse.move(third.x + third.width / 2, third.y + third.height / 2, { steps: 6 });
    await page.mouse.up();
    const after = await page.evaluate((s) => /** @type {any} */ (document.querySelector(s)).colours, sw);
    assert.deepEqual(after, [before[1], before[2], before[0], ...before.slice(3)]);
    await page.waitForTimeout(100);
    assert.equal(await page.evaluate(() => document.querySelectorAll(':popover-open').length), 0);
  });

  test('a click on another swatch while the picker is open moves the picker there', async () => {
    const sw = `${L} cd-swatches[label="Effect colours"]`;
    const tools = `${sw} .kit-sw-tools > button`;
    await page.click(`${tools}:nth-child(2)`);
    await opened();
    const at = async () => page.evaluate((s) => {
      const panel = /** @type {HTMLElement} */ (document.querySelector(':popover-open'));
      const b = /** @type {HTMLElement} */ (document.querySelector(s));
      return Math.abs(panel.getBoundingClientRect().left - b.getBoundingClientRect().left) < 1;
    }, `${tools}:nth-child(3)`);
    // The click closes the picker (a click outside) and opens it again, by the third.
    await page.click(`${tools}:nth-child(3)`);
    await until(page, () => !!document.querySelector(':popover-open'));
    await page.waitForTimeout(100);
    assert.equal(await page.evaluate(() => document.querySelectorAll(':popover-open').length), 1, 'open again');
    assert.ok(await at(), 'beside the third swatch');
    const label = await page.evaluate(() => document.querySelector(':popover-open cd-colour-picker')?.getAttribute('label'));
    assert.match(String(label), /^Colour 3, /);
    await page.keyboard.press('Escape');
    await closed();
  });

  test('a palette to pick from is a group of radio buttons the arrows choose in', async () => {
    const sw = `${L} cd-swatches[label="Theme palette"]`;
    await told();
    const group = await page.evaluate((s) => {
      const g = /** @type {HTMLElement} */ (document.querySelector(`${s} [role="radiogroup"]`));
      return document.getElementById(g.getAttribute('aria-labelledby') ?? '')?.textContent;
    }, sw);
    assert.equal(group, 'Theme palette');
    await page.focus(`${sw} [role="radio"][aria-checked="true"]`);
    assert.equal(await focused(), 'Accent, #5b9bff');
    await page.keyboard.press('ArrowRight');
    assert.equal(await value(sw), '#2f6fd6');
    assert.equal(await focused(), 'Link, #2f6fd6');
    assert.deepEqual(await told(), ['change Theme palette']);
    assert.equal(await page.evaluate((s) => document.querySelectorAll(`${s} [role="radio"][aria-checked="true"]`).length, sw), 1);
    // Read only and disabled: nothing to change.
    assert.equal(await page.locator(`${L} cd-swatches[label="Read only"] .kit-sw-add`).count(), 0);
    assert.equal(await page.evaluate((s) => [...document.querySelectorAll(`${s} cd-swatches[label="Disabled"] button`)].every((b) => /** @type {HTMLButtonElement} */ (b).disabled), L), true);
  });

  /**
   * Sends a drag of files to an element, as the browser does.
   * @param {string} sel @param {string} type @param {{ name: string, type: string, size?: number }[]} files
   */
  const drag = (sel, type, files) => page.evaluate(({ sel, type, files }) => {
    const dt = new DataTransfer();
    for (const f of files) dt.items.add(new File(['x'.repeat(f.size ?? 2)], f.name, { type: f.type }));
    const e = new DragEvent(type, { dataTransfer: dt, bubbles: true, cancelable: true });
    /** @type {Element} */ (document.querySelector(sel)).dispatchEvent(e);
    return { prevented: e.defaultPrevented, effect: dt.dropEffect };
  }, { sel, type, files });

  test('a file drop: a file dragged over shows ready or wrong; a wrong one is turned away with a message; a right one is taken', async () => {
    const drop = `${L} cd-file-drop[label="Open a .json or .vsix file"]`;
    const zone = `${drop} .kit-drop`;
    await told();
    assert.equal((await drag(zone, 'dragover', [{ name: 'a.png', type: 'image/png' }])).prevented, true);
    assert.equal(await page.getAttribute(drop, 'drag'), 'wrong');
    assert.equal(await page.textContent(`${zone} .kit-drop-title`), 'Wrong file type');
    await drag(zone, 'dragover', [{ name: 'a.json', type: 'application/json' }]);
    assert.equal(await page.getAttribute(drop, 'drag'), 'over');
    assert.equal(await page.textContent(`${zone} .kit-drop-title`), 'Drop to open');

    await drag(zone, 'drop', [{ name: 'photo.png', type: 'image/png' }]);
    assert.equal(await page.textContent(`${drop} [role="alert"]`), 'photo.png isn’t a .json or .vsix file.');
    assert.equal(await page.getAttribute(zone, 'aria-invalid'), 'true');
    assert.deepEqual(await told(), ['reject Open a .json or .vsix file']);
    assert.equal(await page.getAttribute(drop, 'drag'), null);

    await drag(zone, 'drop', [{ name: 'a.json', type: 'application/json' }, { name: 'b.json', type: 'application/json' }]);
    assert.equal(await page.textContent(`${drop} [role="alert"]`), 'One file at a time.');
    await page.evaluate((s) => { /** @type {any} */ (document.querySelector(s)).maxSize = 10; }, drop);
    await drag(zone, 'drop', [{ name: 'big.vsix', type: '', size: 11 }]);
    assert.equal(await page.textContent(`${drop} [role="alert"]`), 'big.vsix is 11 bytes; the most is 10 bytes.');
    await told();

    await drag(zone, 'drop', [{ name: 'Nord.JSON', type: 'application/json' }]);
    assert.equal(await page.textContent(`${drop} [role="alert"]`), '');
    assert.match(String(await page.textContent(`${drop} .kit-drop-files`)), /Nord\.JSON\s*2 bytes/);
    assert.deepEqual(await told(), ['change Open a .json or .vsix file']);
    assert.equal(await page.getAttribute(zone, 'aria-invalid'), null);
  });

  test('a file drop: files dragged anywhere over the page show where to drop, and a drop beside the zone opens nothing', async () => {
    const drop = `${L} cd-file-drop[label="Open a .json or .vsix file"]`;
    const out = await drag('cd-page', 'dragover', [{ name: 'a.json', type: 'application/json' }]);
    assert.equal(out.prevented, true);
    assert.equal(await page.getAttribute(drop, 'drag'), 'window');
    await until(page, (s) => !document.querySelector(s)?.hasAttribute('drag'), drop);
    assert.equal((await drag('cd-page', 'drop', [{ name: 'a.json', type: 'application/json' }])).prevented, true);
    // A drag of text, not files, is left alone.
    const text = await page.evaluate(() => {
      const dt = new DataTransfer();
      dt.setData('text/plain', 'hello');
      const e = new DragEvent('dragover', { dataTransfer: dt, bubbles: true, cancelable: true });
      document.querySelector('cd-page')?.dispatchEvent(e);
      return e.defaultPrevented;
    });
    assert.equal(text, false);
  });

  test('a file drop is a button: Enter opens the file chooser, and the file chosen is taken', async () => {
    const drop = `${L} cd-file-drop[label="Open a .json or .vsix file"]`;
    await page.evaluate((s) => { const d = /** @type {any} */ (document.querySelector(s)); d.files = []; d.maxSize = 20000000; d.drag = ''; }, drop);
    await told();
    // Waiting for the chooser has Playwright catch it, a step that isn't waited
    // for: started at the key press, it sometimes came too late (1 time in 6).
    const choosing = page.waitForEvent('filechooser');
    await page.focus(`${drop} .kit-drop`);
    assert.equal(await focused(), 'Open a .json or .vsix file');
    await page.keyboard.press('Enter');
    const chooser = await choosing;
    assert.equal(chooser.isMultiple(), false);
    await chooser.setFiles({ name: 'dracula.json', mimeType: 'application/json', buffer: Buffer.from('{"colors":{}}') });
    await until(page, (s) => /dracula\.json/.test(document.querySelector(`${s} .kit-drop-files`)?.textContent ?? ''), drop);
    assert.deepEqual(await told(), ['change Open a .json or .vsix file']);
    const described = await page.evaluate((s) => (document.querySelector(`${s} .kit-drop`)?.getAttribute('aria-describedby') ?? '')
      .split(' ').map((id) => document.getElementById(id)?.textContent?.trim()), drop);
    assert.match(String(described[0]), /^From VS Code/);
    assert.equal(await page.isDisabled(`${L} cd-file-drop[label="Disabled"] .kit-drop`), true);
  });

  test('nothing went wrong on the way', () => {
    assert.deepEqual(problems, []);
  });
});
