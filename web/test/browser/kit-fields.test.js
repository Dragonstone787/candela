// Text, numbers and keys (kit/input.js, number.js, hotkey.js) on the kit page in
// a browser: typed, stepped, recorded and emptied with the keyboard and the
// mouse, what they tell their owners, what screen readers are told, and their
// size on a touch screen.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

/** The light pane of the kit page. */
const L = 'cd-section[data-theme="light"]';

/** @param {import('playwright-core').Page} page */
async function listen(page) {
  // What reaches the page from the components (their inner events stop inside),
  // and the keys that get past them.
  await page.evaluate(() => {
    const w = /** @type {any} */ (window);
    w.told = [];
    for (const type of ['change', 'input']) {
      document.addEventListener(type, (e) => {
        const t = /** @type {HTMLElement} */ (e.target);
        w.told.push(t.localName?.startsWith('cd-') ? `${type} ${t.getAttribute('label') || t.localName}` : `${type} from ${t.localName}`);
      });
    }
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape') w.told.push('Escape reached the page'); });
  });
}

describe('text, numbers and keys', { skip }, () => {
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
    await page.waitForSelector(`${L} cd-number .kit-number`);
    await listen(page);
  });
  after(() => h?.close());

  const told = () => page.evaluate(() => /** @type {any} */ (window).told.splice(0));
  const value = (/** @type {string} */ sel) => page.evaluate((s) => /** @type {any} */ (document.querySelector(s))?.value, sel);
  const shown = (/** @type {string} */ sel) => page.inputValue(`${sel} input`);
  const isFocused = (/** @type {string} */ sel) => page.evaluate((s) => document.activeElement === document.querySelector(s), sel);
  /** @param {string} sel @param {string[]} names */
  const attrs = (sel, names) => page.evaluate(([s, n]) => {
    const el = document.querySelector(/** @type {string} */ (s));
    return Object.fromEntries(/** @type {string[]} */ (n).map((a) => [a, el?.getAttribute(a) ?? null]));
  }, [sel, names]);
  /** The text of the elements that describe a control. @param {string} sel */
  const description = (sel) => page.evaluate((s) => (document.querySelector(s)?.getAttribute('aria-describedby') ?? '')
    .split(' ').filter(Boolean).map((id) => document.getElementById(id)?.textContent?.trim()).join(' | '), sel);

  test('a text field: `input` at each key, `change` on Enter and on leaving; its label names it', async () => {
    const name = `${L} cd-input[label="Name"]`;
    assert.equal(await page.evaluate((s) => /** @type {HTMLInputElement} */ (document.querySelector(s))?.labels?.[0]?.textContent, `${name} input`), 'Name');
    assert.equal(await description(`${name} input`), 'Shown in lists and alerts.');
    assert.equal(await page.getAttribute(`${name} .kit-box`, 'data-part'), 'input');
    await page.focus(`${name} input`);
    await page.keyboard.press('Control+A');
    await page.keyboard.type('Pump');
    assert.deepEqual(await told(), ['input Name', 'input Name', 'input Name', 'input Name']);
    assert.equal(await value(name), 'Pump');
    await page.keyboard.press('Enter');
    assert.deepEqual(await told(), ['change Name']);
    await page.keyboard.type('s');
    await page.keyboard.press('Tab');
    assert.deepEqual(await told(), ['input Name', 'change Name']);
    assert.equal(await value(name), 'Pumps');

    const program = `${L} cd-input[label="Program"] input`;
    assert.equal(await page.getAttribute(program, 'aria-invalid'), 'true');
    assert.equal(await description(program), 'A program is needed.');
  });

  test('a search: × and Escape empty it, the focus stays; Escape on an empty one goes on to the page', async () => {
    const find = `${L} cd-input[label="Find a sensor"]`;
    assert.equal(await page.getAttribute(`${find} input`, 'aria-label'), 'Find a sensor', 'named without a label that shows');
    assert.equal(await page.getAttribute(`${find} .kit-input-clear`, 'aria-label'), 'Clear');
    await page.click(`${find} .kit-input-clear`);
    assert.equal(await value(find), '');
    assert.ok(await isFocused(`${find} input`), 'the focus is in the field');
    assert.equal(await page.$(`${find} .kit-input-clear`), null, '× goes with the text');
    assert.deepEqual(await told(), ['input Find a sensor', 'change Find a sensor']);

    await page.keyboard.type('gpu');
    await told();
    await page.keyboard.press('Escape');
    assert.equal(await value(find), '');
    assert.deepEqual(await told(), ['input Find a sensor', 'change Find a sensor'], 'Escape emptied it, and went no further');
    await page.keyboard.press('Escape');
    assert.deepEqual(await told(), ['Escape reached the page'], 'nothing to empty: Escape goes on (to close a dialog, say)');
  });

  test('a password: Show shows it as text, Hide hides it again', async () => {
    const token = `${L} cd-input[label="Token"]`;
    assert.equal(await page.getAttribute(`${token} input`, 'type'), 'password');
    assert.equal(await page.getAttribute(`${token} input`, 'autocomplete'), 'new-password');
    await page.click(`${token} .kit-input-show`);
    assert.equal(await page.getAttribute(`${token} input`, 'type'), 'text');
    assert.deepEqual(await attrs(`${token} .kit-input-show`, ['aria-label']), { 'aria-label': 'Hide Token' });
    assert.equal((await page.textContent(`${token} .kit-input-show`))?.trim(), 'Hide');
    await page.keyboard.press('Enter');
    assert.equal(await page.getAttribute(`${token} input`, 'type'), 'password', 'the button keeps the focus, and Enter works it');
    assert.equal(await page.getAttribute(`${token} .kit-input-show`, 'aria-label'), 'Show Token');
  });

  test('a click on the icon or beside the text is a click in the field', async () => {
    await page.click(`${L} cd-input[label="Address"] .kit-box > .i`);
    assert.ok(await isFocused(`${L} cd-input[label="Address"] input`));
    await page.click(`${L} cd-number[label="Limit"] .kit-number-unit`);
    assert.ok(await isFocused(`${L} cd-number[label="Limit"] input`));
    await page.keyboard.press('Tab');
    await told();
  });

  test('a number is a spin button: arrows step, Page Up and Down ten steps, Home and End go to the ends', async () => {
    const limit = `${L} cd-number[label="Limit"]`;
    const input = `${limit} input`;
    assert.deepEqual(await attrs(input, ['role', 'aria-valuenow', 'aria-valuemin', 'aria-valuemax', 'aria-valuetext', 'inputmode']),
      { role: 'spinbutton', 'aria-valuenow': '40', 'aria-valuemin': '0', 'aria-valuemax': '120', 'aria-valuetext': '40 °C', inputmode: 'numeric' });
    await page.focus(input);
    await page.keyboard.press('ArrowUp');
    assert.equal(await value(limit), 41);
    assert.equal(await shown(limit), '41');
    assert.equal(await page.getAttribute(input, 'aria-valuetext'), '41 °C');
    assert.deepEqual(await told(), ['input Limit', 'change Limit']);

    // A key held down steps on; the value counts when it is let go.
    await page.keyboard.down('ArrowUp');
    await page.keyboard.down('ArrowUp');
    await page.keyboard.down('ArrowUp');
    assert.deepEqual(await told(), ['input Limit', 'input Limit', 'input Limit']);
    await page.keyboard.up('ArrowUp');
    assert.deepEqual(await told(), ['change Limit']);
    assert.equal(await value(limit), 44);

    await page.keyboard.press('PageUp');
    assert.equal(await value(limit), 54);
    await page.keyboard.press('Shift+ArrowDown');
    assert.equal(await value(limit), 44, 'Shift with an arrow: ten steps too');
    await page.keyboard.press('Home');
    assert.equal(await value(limit), 0);
    await page.keyboard.press('End');
    assert.equal(await value(limit), 120);
    await told();
    await page.keyboard.press('End');
    await page.keyboard.press('ArrowUp');
    assert.deepEqual(await told(), [], 'at the most: nothing more to tell');
    assert.equal(await page.isDisabled(`${limit} .kit-number-more`), true, '+ is off at the most');
  });

  test('typed text counts on Enter, with a comma or a point; out of range is said at once and kept in the range', async () => {
    const delay = `${L} cd-number[label="Delay"]`;
    const input = `${delay} input`;
    await page.focus(input);
    await page.keyboard.press('Control+A');
    await page.keyboard.type('2,5');
    assert.deepEqual(await told(), [], 'nothing counts while typing');
    await page.keyboard.press('Enter');
    assert.equal(await value(delay), 2.5);
    assert.deepEqual(await told(), ['input Delay', 'change Delay']);

    await page.keyboard.press('Control+A');
    await page.keyboard.type('15');
    assert.equal(await page.getAttribute(input, 'aria-invalid'), 'true');
    assert.equal(await description(input), 'Out of range: from 0 to 10 s.');
    assert.equal((await page.textContent(`${delay} [role="status"]`))?.trim(), 'Out of range: from 0 to 10 s.', 'said to screen readers as it shows');
    await page.keyboard.press('Enter');
    assert.equal(await value(delay), 10);
    assert.equal(await shown(delay), '10');
    assert.equal(await page.getAttribute(input, 'aria-invalid'), null);
    assert.equal((await page.textContent(`${delay} [role="status"]`))?.trim(), '');
    await told();

    await page.keyboard.press('Control+A');
    await page.keyboard.type('abc');
    await page.keyboard.press('Tab');
    assert.equal(await value(delay), 10);
    assert.equal(await shown(delay), '10', 'the value comes back');
    assert.equal(await description(input), '“abc” isn’t a number.');
    assert.deepEqual(await told(), []);

    await page.focus(input);
    await page.keyboard.press('Control+A');
    await page.keyboard.type('7');
    assert.equal(await description(input), '', 'typing again: the note goes');
    await page.keyboard.press('Escape');
    assert.equal(await shown(delay), '10', 'Escape puts back what was there');
    assert.deepEqual(await told(), [], 'and goes no further');
    await page.keyboard.press('Escape');
    assert.deepEqual(await told(), ['Escape reached the page']);
    await page.keyboard.press('Tab');
  });

  test('− and + step, keep the focus where it was, stop at the ends; held down, they step on until let go', async () => {
    const fan = `${L} cd-number[label="Fan speed"]`;
    assert.equal(await page.isDisabled(`${fan} .kit-number-more`), true);
    assert.deepEqual(await attrs(`${fan} .kit-number-less`, ['aria-label', 'tabindex']), { 'aria-label': 'Less', tabindex: '-1' });
    await page.focus(`${L} cd-number[label="Limit"] input`);
    await page.click(`${fan} .kit-number-less`);
    assert.equal(await value(fan), 95);
    assert.deepEqual(await told(), ['input Fan speed', 'change Fan speed']);
    assert.ok(await isFocused(`${L} cd-number[label="Limit"] input`), 'a click on − leaves the focus where it was');

    const box = await page.locator(`${fan} .kit-number-less`).boundingBox();
    assert.ok(box);
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await until(page, (s) => /** @type {any} */ (document.querySelector(s)).value <= 70, fan);
    await page.mouse.up();
    const v = await value(fan);
    const events = await told();
    assert.ok(events.filter((e) => e === 'input Fan speed').length >= 5, events.join(', '));
    assert.deepEqual(events.filter((e) => e !== 'input Fan speed'), ['change Fan speed'], 'one change, when let go');
    await page.waitForTimeout(200);
    assert.equal(await value(fan), v, 'it stops when let go');
    assert.deepEqual(await told(), []);
  });

  test('a value out of range shows as it is, marked, until it is changed', async () => {
    const bright = `${L} cd-number[label="Brightness"]`;
    assert.equal(await shown(bright), '135');
    assert.equal(await page.getAttribute(`${bright} input`, 'aria-invalid'), 'true');
    assert.equal(await page.getAttribute(`${bright} .kit-number`, 'data-warn'), '');
    assert.equal(await description(`${bright} input`), 'Out of range: from 0 to 100 %. | Set by an older version: out of range until it is changed.');
    await page.focus(`${bright} input`);
    await page.keyboard.press('ArrowDown');
    assert.equal(await value(bright), 100, 'a step goes into the range');
    assert.equal(await page.getAttribute(`${bright} input`, 'aria-invalid'), null);
    await page.keyboard.press('Tab');
    await told();
  });

  test('a number that may be empty: “Auto” until one is typed or stepped, and empty again', async () => {
    const pump = `${L} cd-number[label="Pump speed"]`;
    assert.equal(await value(pump), null);
    assert.deepEqual(await attrs(`${pump} input`, ['placeholder', 'aria-valuenow', 'aria-valuetext']), { placeholder: 'Auto', 'aria-valuenow': null, 'aria-valuetext': null });
    assert.equal(await page.$(`${pump} .kit-number-unit`), null, 'no unit after “Auto”');
    await page.focus(`${pump} input`);
    await page.keyboard.press('ArrowUp');
    assert.equal(await value(pump), 500, 'from empty, up goes to the least');
    await page.keyboard.press('ArrowUp');
    assert.equal(await value(pump), 600);
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Delete');
    await page.keyboard.press('Enter');
    assert.equal(await value(pump), null);
    assert.equal(await shown(pump), '');
    const events = await told();
    assert.deepEqual(events.slice(-2), ['input Pump speed', 'change Pump speed']);
    await page.keyboard.press('Tab');
  });

  /** A key field's name, pressed state and what describes it. @param {string} label */
  const keyField = async (label) => {
    const sel = `${L} cd-hotkey[label="${label}"] .kit-hotkey-key`;
    return { ...(await attrs(sel, ['aria-label', 'aria-pressed', 'aria-invalid'])), description: await description(sel), shown: (await page.textContent(sel))?.replace(/\s+/g, '') };
  };

  test('a key field records a key: the modifiers show as they are held, and a key with them sets it', async () => {
    const light = `${L} cd-hotkey[label="Lighting on and off"]`;
    assert.deepEqual(await keyField('Lighting on and off'), {
      'aria-label': 'Lighting on and off: None', 'aria-pressed': 'false', 'aria-invalid': null,
      description: 'Press it, then the keys you want. Escape keeps the key it had; Backspace removes it.', shown: 'None',
    });
    assert.equal(await page.getAttribute(`${light} .kit-hotkey-key`, 'data-part'), 'input');
    await page.focus(`${light} .kit-hotkey-key`);
    await page.keyboard.press('Enter');
    assert.deepEqual(await attrs(`${light} .kit-hotkey-key`, ['aria-label', 'aria-pressed']), { 'aria-label': 'Lighting on and off: Press the keys.', 'aria-pressed': 'true' });
    assert.equal((await keyField('Lighting on and off')).shown, 'Pressthekeys…');
    await page.keyboard.down('Control');
    await page.keyboard.down('Alt');
    assert.equal((await keyField('Lighting on and off')).shown, 'Ctrl+Alt+', 'the modifiers held show');
    await page.keyboard.press('KeyL');
    await page.keyboard.up('Alt');
    await page.keyboard.up('Control');
    assert.equal(await value(light), 'Ctrl+Alt+L');
    assert.deepEqual(await told(), ['input Lighting on and off', 'change Lighting on and off']);
    assert.deepEqual(await attrs(`${light} .kit-hotkey-key`, ['aria-label', 'aria-pressed']), { 'aria-label': 'Lighting on and off: Ctrl+Alt+L', 'aria-pressed': 'false' });
    assert.ok(await isFocused(`${light} .kit-hotkey-key`));
  });

  test('a key that can’t be one, or that another hotkey has, is said, and the recording goes on; Escape keeps the key', async () => {
    const light = `${L} cd-hotkey[label="Lighting on and off"]`;
    const alert = `${light} [role="alert"]`;
    /** What is said once a key was pressed; the service answers first. @param {string} keys @param {string} text */
    const says = async (keys, text) => {
      await page.keyboard.press(keys);
      await until(page, ([sel, want]) => document.querySelector(sel)?.textContent?.trim() === want, [alert, text]);
    };
    await page.focus(`${light} .kit-hotkey-key`);
    await page.keyboard.press('Space');
    await says('Shift+KeyO', 'Shift+O types something, so it needs Ctrl, Alt or Win as well.');
    assert.deepEqual(await keyField('Lighting on and off'), {
      'aria-label': 'Lighting on and off: Press the keys.', 'aria-pressed': 'true', 'aria-invalid': 'true',
      description: 'Press it, then the keys you want. Escape keeps the key it had; Backspace removes it. | Shift+O types something, so it needs Ctrl, Alt or Win as well.',
      shown: 'Shift+O',
    }, 'still recording, with the key it is about');
    await says('F5', 'Every program uses F5, so it needs Ctrl, Alt, Shift or Win as well.');
    await says('Control+Alt+KeyP', 'Ctrl+Alt+P is already the key for “Next profile”. Choose another one.');
    await says('Control+Semicolon', 'Candela can’t use this key. Choose another one.');
    assert.deepEqual(await told(), [], 'nothing counted');
    await page.keyboard.press('Escape');
    assert.equal(await value(light), 'Ctrl+Alt+L', 'Escape keeps the key it had');
    assert.equal((await page.textContent(alert))?.trim(), '');
    assert.equal(await page.getAttribute(`${light} .kit-hotkey-key`, 'aria-pressed'), 'false');
    assert.deepEqual(await told(), [], 'and goes no further');
  });

  test('Backspace and × remove a key, the focus stays on the field; Tab ends a recording', async () => {
    const light = `${L} cd-hotkey[label="Lighting on and off"]`;
    await page.focus(`${light} .kit-hotkey-key`);
    await page.keyboard.press('Enter');
    await page.keyboard.press('Backspace');
    assert.equal(await value(light), '');
    assert.deepEqual(await told(), ['input Lighting on and off', 'change Lighting on and off']);

    const show = `${L} cd-hotkey[label="Show and hide"]`;
    assert.equal(await page.getAttribute(`${show} .kit-hotkey-clear`, 'aria-label'), 'No key for Show and hide');
    await page.click(`${show} .kit-hotkey-clear`);
    assert.equal(await value(show), '');
    assert.ok(await isFocused(`${show} .kit-hotkey-key`), 'the focus goes to the field as × goes');
    assert.deepEqual(await told(), ['input Show and hide', 'change Show and hide']);

    await page.keyboard.press('Enter');
    await page.keyboard.press('Tab');
    assert.equal(await page.getAttribute(`${show} .kit-hotkey-key`, 'aria-pressed'), 'false', 'Tab moves on and ends it');
    assert.ok(!(await isFocused(`${show} .kit-hotkey-key`)));
    assert.equal(await value(show), '');
  });

  test('modifiers can be added with their buttons; a key another hotkey has can be taken where the owner says so', async () => {
    const bright = `${L} cd-hotkey[label="Brightness up"]`;
    const field = await keyField('Brightness up');
    assert.deepEqual([field['aria-label'], field.shown, field['aria-invalid']], ['Brightness up: Ctrl+Alt+Ö', 'Ctrl+Alt+Ö', null], 'the sign on the key, not Windows’ name for it');
    const add = (/** @type {string} */ name) => page.locator(`${bright} .kit-hotkey-with`).getByRole('button', { name, exact: true });
    const pressed = () => page.locator(`${bright} .kit-hotkey-with button`).evaluateAll((all) => all.map((b) => `${b.textContent?.trim()} ${b.getAttribute('aria-pressed')}`));
    assert.equal(await page.getAttribute(`${bright} .kit-hotkey-with`, 'aria-label'), 'Together with the key');
    assert.deepEqual(await pressed(), ['Ctrl true', 'Alt true', 'Shift false', 'Win false']);
    // While it records they go with the key pressed next, and the field keeps the focus.
    await page.focus(`${bright} .kit-hotkey-key`);
    await page.keyboard.press('Enter');
    assert.deepEqual(await pressed(), ['Ctrl false', 'Alt false', 'Shift false', 'Win false']);
    await add('Ctrl').click();
    await add('Alt').click();
    assert.equal((await keyField('Brightness up')).shown, 'Ctrl+Alt+');
    await page.keyboard.press('KeyP');
    await until(page, (sel) => /** @type {any} */ (document.querySelector(sel))?.value === 'Ctrl+Alt+P', bright);
    assert.deepEqual(await told(), ['input Brightness up', 'change Brightness up'], 'taken: its owner tells whose key it was');
    assert.equal(await page.evaluate((sel) => /** @type {any} */ (document.querySelector(sel)).found.used_by.name, bright), 'Next profile');
    // Afterwards they change the key there is.
    await add('Shift').click();
    await until(page, (sel) => /** @type {any} */ (document.querySelector(sel))?.value === 'Ctrl+Alt+Shift+P', bright);
    assert.deepEqual(await pressed(), ['Ctrl true', 'Alt true', 'Shift true', 'Win false']);
    await told();
  });

  test('what the service said is said; a required key has no ×; a key only to look at', async () => {
    const next = await keyField('Next profile');
    assert.equal(next['aria-invalid'], 'true');
    assert.match(next.description, /Another program has this key; Candela can’t use it\.$/);
    const required = `${L} cd-hotkey[label="Overlay key"]`;
    assert.equal(await page.$(`${required} .kit-hotkey-clear`), null);
    assert.equal((await keyField('Overlay key')).description, 'Press it, then the keys you want. Escape keeps the key it had.');
    await page.focus(`${required} .kit-hotkey-key`);
    await page.keyboard.press('Enter');
    await page.keyboard.press('Backspace');
    await until(page, (sel) => document.querySelector(sel)?.textContent?.trim() === 'Candela can’t use this key. Choose another one.', `${required} [role="alert"]`);
    assert.equal(await value(required), 'Shift+F12', 'Backspace removes nothing');
    await page.keyboard.press('Escape');
    assert.deepEqual(await told(), []);
    assert.deepEqual(await page.locator(`${L} cd-keys kbd`).allTextContents(), ['Ctrl', 'Alt', 'Ö']);
  });

  test('number fields, sliders and plain number fields read a comma or a point, in English and German; text that reads two ways says how before it counts', async () => {
    await page.evaluate(async () => {
      const w = /** @type {any} */ (window);
      const { numberInput, fader } = await import('/js/ui.js');
      const box = document.createElement('div');
      box.id = 'typed';
      box.innerHTML = '<cd-field label="Typed" type="number" unit="°C"></cd-field><cd-slider label="Moved" min="0" max="5000" step="0.1" value="0"></cd-slider>';
      w.got = {};
      box.append(numberInput({ value: 0, label: 'Plain', onChange: (/** @type {number} */ v) => { w.got.plain = v; } }));
      box.append(fader({ value: 0, min: 0, max: 5000, step: 0.1, label: 'Fader', onCommit: (/** @type {number} */ v) => { w.got.fader = v; } }).el);
      document.body.append(box);
    });
    const fields = {
      field: '#typed cd-field input', slider: '#typed cd-slider input.num', plain: '#typed > input[aria-label="Plain"]', fader: '#typed .fader:not(cd-slider *) input.num',
    };
    const read = (/** @type {string} */ which) => page.evaluate((k) => {
      const w = /** @type {any} */ (window);
      if (k === 'field') return w.document.querySelector('#typed cd-field').value;
      if (k === 'slider') return w.document.querySelector('#typed cd-slider').value;
      return w.got[k];
    }, which);
    /** @param {string} which @param {string} text @param {boolean} [paste] */
    const enter = async (which, text, paste = false) => {
      await page.focus(fields[which]);
      await page.keyboard.press('Control+A');
      if (paste) await page.keyboard.insertText(text);
      else await page.keyboard.type(text);
    };
    const note = () => page.evaluate(() => document.querySelector('#typed .num-read')?.textContent?.trim() ?? '');
    for (const [lang, mark] of [['en', '.'], ['de', ',']]) {
      await page.evaluate(async (l) => {
        const words = l === 'en' ? {} : (await import(`/js/i18n/${l}/shell.js`)).default;
        (await import(/** @type {any} */ ('/js/lib/i18n.js'))).setLanguage(l, words);
        for (const el of document.querySelectorAll('#typed *')) /** @type {any} */ (el).requestUpdate?.();
      }, lang);
      for (const which of Object.keys(fields)) {
        for (const [text, want] of [['62,5', 62.5], ['62.5', 62.5], ['1.234,5', 1234.5], ['1,234.5', 1234.5]]) {
          for (const paste of [false, true]) {
            await enter(which, String(text), paste);
            assert.equal(await note(), '', `${lang} ${which} ${text}: reads one way`);
            await page.keyboard.press('Enter');
            assert.equal(await read(which), want, `${lang} ${which} ${text}${paste ? ' pasted' : ''}`);
            assert.equal(await page.inputValue(fields[which]), String(want).replace('.', mark), `${lang} ${which}: shown as it counted`);
          }
        }
        // Read two ways: said before it counts.
        const [text, want, said] = lang === 'en' ? ['1,500', 1500, 'Read as 1500'] : ['1.500', 1.5, 'Verstanden als 1,5'];
        await enter(which, text);
        assert.match(await note(), new RegExp(`^${said}( °C)?$`), `${lang} ${which}`);
        await page.keyboard.press('Enter');
        assert.equal(await read(which), want, `${lang} ${which} ${text}`);
        assert.equal(await note(), '', `${lang} ${which}: the note goes once it counts`);
      }
    }
    await page.evaluate(async () => {
      (await import(/** @type {any} */ ('/js/lib/i18n.js'))).setLanguage('en', {});
      document.getElementById('typed')?.remove();
    });
  });

  test('nothing went wrong on the way', () => {
    assert.deepEqual(problems, []);
  });
});

describe('text, numbers and keys on a touch screen', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('fields and their buttons are 44 px targets', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844, touch: true });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${L} cd-number .kit-number`);
    const small = await page.evaluate((l) => [...document.querySelectorAll(`${l} :is(cd-input, cd-number, cd-hotkey) :is(.kit-box, .kit-box-btn, .kit-hotkey-key, .kit-hotkey-clear)`)]
      .map((el) => ({ el, r: el.getBoundingClientRect() }))
      .filter(({ el, r }) => r.height < 44 || (el.matches('.kit-box-btn, .kit-hotkey-clear') && r.width < 44))
      .map(({ el, r }) => `${el.closest('[label]')?.getAttribute('label')} ${el.className}: ${Math.round(r.width)}×${Math.round(r.height)}`), L);
    assert.deepEqual(small, []);
    // A tap on + steps once.
    await page.tap(`${L} cd-number[label="Limit"] .kit-number-more`);
    assert.equal(await page.evaluate((s) => /** @type {any} */ (document.querySelector(s))?.value, `${L} cd-number[label="Limit"]`), 41);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
