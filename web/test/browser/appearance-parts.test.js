// Settings → Appearance → Parts of the theme (js/pages/settings/theme-parts.js) in a
// browser, against the pretend service of the Appearance tests: the palette and
// what each part uses; a part's colours in a side sheet; a colour picked from the
// palette or any colour, shown at once and saved as Candela's own key; a colour
// still moving shown without being saved, and not undone by news of an older
// save; each colour and every part back to the theme's own, with Undo; a theme
// of one's own from two colours; the export for VS Code; the keyboard, and a
// name for every control. Every console error, uncaught error, policy violation
// or request the pretend service doesn't answer fails a test.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { fromTwo, hex, ownKey, parse, resolve, toVsCode } from '../../js/theme/engine.js';
import { byId, card, changes, inline, openSheet, PAGE, service } from './appearance-service.js';

const skip = await skipReason();

const DRACULA = byId('dracula');
/** Dracula as it shows with these parts changed. @param {Record<string, string>} [parts] */
const dracula = (parts = {}) => resolve({ ...DRACULA, colors: { ...DRACULA.colors, ...parts } }, { nudges: true });
/** A colour as #rrggbb. @param {string} css */
const solid = (css) => hex(/** @type {any} */ (parse(css)));
/** The appearance saves, as the pretend service got them. @param {{ method: string, path: string, body: unknown }[]} calls */
const saves = (calls) => changes(calls).filter((c) => c.startsWith('PUT /api/appearance '));

describe('Settings → Appearance → Parts of the theme', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/test/browser/appearance-boot.js' }); });
  after(() => h?.close());

  /** The page with Dracula on show, its parts card ready. @param {{ appearance?: Record<string, unknown> }} [o] */
  async function open(o = {}) {
    const { api, state } = service({ appearance: { mode: 'dark', dark: 'dracula', ...o.appearance } });
    const opened = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await opened.page.goto(`${h.url}/${PAGE}`);
    await opened.page.waitForSelector(card('dracula'));
    await openSheet(opened.page, 'theme-parts', 'cd-part-row[data-role="canvas"]');
    return { ...opened, api, state };
  }

  test('the palette, what each part uses, and a part’s colours in a side sheet, each named', async () => {
    const { page, problems, context } = await open();
    const r = dracula();
    const card = await page.evaluate(() => {
      const parts = /** @type {HTMLElement} */ (document.querySelector('cd-theme-parts'));
      return {
        heading: parts.querySelector('cd-card')?.getAttribute('heading'),
        two: [...parts.querySelectorAll('cd-card > cd-stack > cd-section:first-child cd-part-row')].map((x) => [x.getAttribute('label'), /** @type {any} */ (x).value]),
        palette: parts.querySelectorAll('cd-harvest:not([flat]) .kit-harvest-swatch').length,
        families: [...parts.querySelectorAll('cd-harvest:not([flat]) .kit-harvest-family')].map((f) => f.textContent),
        items: [...parts.querySelectorAll('cd-item')].map((i) => `${i.getAttribute('heading')}: ${i.getAttribute('description')}`),
      };
    });
    assert.equal(card.heading, 'Parts of “Dracula”');
    assert.deepEqual(card.two, [['Background', solid(r.roles.canvas)], ['Accent', solid(r.roles.accent)]]);
    assert.equal(card.palette, r.palette.all.length);
    assert.equal(card.families[0], 'Greys');
    assert.deepEqual(card.items, [
      'Page and cards: 7 colours', 'Text: 3 colours · 1 made readable', 'Lines and focus: 3 colours · 1 made readable',
      'Accent: 3 colours · 1 made readable', 'Status: 3 colours · 1 made readable', 'Charts: 10 colours', 'Scene editor: 9 colours',
      'Device drawings: 8 colours', 'Dashboard tiles: 6 colours',
    ]);
    // A part opens beside the page, which stays in view and in use.
    await page.locator('cd-theme-parts cd-item[heading="Text"] button').click();
    const sheet = page.getByRole('dialog', { name: 'Text in “Dracula”' });
    await sheet.waitFor();
    assert.deepEqual(await page.evaluate(() => {
      const d = /** @type {Element} */ (document.querySelector('cd-theme-parts cd-sheet dialog'));
      return [d.matches(':modal'), getComputedStyle(d, '::backdrop').backgroundColor];
    }), [false, 'rgba(0, 0, 0, 0)'], 'not modal, and the page isn’t dimmed');
    const rows = await sheet.locator('cd-part-row').evaluateAll((all) => all.map((x) => ({
      label: x.getAttribute('label'), from: x.querySelector('.kit-part-from')?.textContent, value: /** @type {any} */ (x).value,
      badge: x.querySelector('cd-badge')?.textContent?.trim() ?? null, name: x.querySelector('[data-part="swatch"]')?.getAttribute('aria-label'),
    })));
    const nudge = r.nudges.find((n) => n.role === 'text-3');
    assert.ok(nudge);
    assert.deepEqual(rows, [
      { label: 'Text', from: 'foreground', value: solid(r.roles.text), badge: null, name: 'Text' },
      { label: 'Secondary text', from: r.from['text-2'], value: solid(r.roles['text-2']), badge: null, name: 'Secondary text' },
      { label: 'Faint text', from: 'input.placeholderForeground', value: solid(r.roles['text-3']), badge: 'Made readable', name: 'Faint text' },
    ]);
    assert.match(await sheet.locator('cd-part-row[data-role="text-3"]').evaluate((x) => x.textContent || ''), new RegExp(`Moved from ${nudge.from.toFixed(2)} : 1 to ${nudge.to.toFixed(2)} : 1`));
    assert.deepEqual(await unnamedControls(page), []);
    // The picker: the theme's palette by family first, the colour on cards and how well it reads.
    await sheet.locator('cd-part-row[data-role="text"] [data-part="swatch"]').click();
    const picker = page.getByRole('dialog', { name: 'Text', exact: true });
    await picker.waitFor();
    assert.equal(await picker.getByRole('radio').count(), r.palette.all.length);
    assert.match(await picker.locator('.kit-colour-contrast').innerText(), /: 1 on cards: easy to read/);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a colour from the palette shows at once and is saved as Candela’s own key; the theme’s own comes back', async () => {
    const { page, problems, context, calls, state } = await open();
    await page.locator('cd-theme-parts cd-item[heading="Text"] button').click();
    const sheet = page.getByRole('dialog', { name: 'Text in “Dracula”' });
    await sheet.locator('cd-part-row[data-role="text-3"] [data-part="swatch"]').click();
    const picker = page.getByRole('dialog', { name: 'Faint text', exact: true });
    await picker.getByRole('radio', { name: /^#bd93f9,/ }).click();
    const parts = { [ownKey('text-3')]: '#bd93f9ff' };
    await until(page, () => document.querySelector('cd-part-row[data-role="text-3"]')?.hasAttribute('changed'));
    assert.deepEqual(saves(calls), [`PUT /api/appearance ${JSON.stringify({ parts: { dracula: parts } })}`]);
    assert.deepEqual(state.appearance.parts, { dracula: parts });
    // Too faint on Dracula's cards: it shows made readable, and the row says so.
    const shown = dracula(parts).roles['text-3'];
    assert.notEqual(shown, dracula().roles['text-3']);
    assert.equal(await inline(page, '--text-3'), shown);
    const row = sheet.locator('cd-part-row[data-role="text-3"]');
    assert.deepEqual(await row.evaluate((x) => [/** @type {any} */ (x).value, x.querySelector('.kit-part-from')?.textContent, x.querySelector('cd-badge')?.textContent?.trim()]),
      ['#bd93f9', 'Changed by you', 'Made readable']);
    assert.match(await page.locator('cd-theme-parts cd-item[heading="Text"]').innerText(), /1 changed/);
    // The picker offers the theme's own colour back; the row has a button for it too.
    assert.equal(await picker.getByRole('button', { name: `Back to ${solid(dracula().roles['text-3'])}` }).count(), 1);
    await page.keyboard.press('Escape');
    await row.getByRole('button', { name: 'Use the theme’s own' }).click();
    await until(page, () => !document.querySelector('cd-part-row[data-role="text-3"]')?.hasAttribute('changed'));
    assert.equal(saves(calls).at(-1), `PUT /api/appearance ${JSON.stringify({ parts: { dracula: null } })}`);
    assert.deepEqual(state.appearance.parts, {});
    assert.equal(await inline(page, '--text-3'), dracula().roles['text-3']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a colour still moving shows without being saved, news of an older save doesn’t undo it, and letting go saves it once', async () => {
    const { page, problems, context, calls, state } = await open();
    await page.locator('cd-theme-parts cd-item[heading="Page and cards"] button').click();
    const sheet = page.getByRole('dialog', { name: 'Page and cards in “Dracula”' });
    await sheet.locator('cd-part-row[data-role="surface-1"] [data-part="swatch"]').click();
    const picker = page.getByRole('dialog', { name: 'Cards', exact: true });
    const area = await picker.locator('.kit-colour-area').boundingBox();
    assert.ok(area);
    const before = await inline(page, '--surface-1');
    await page.mouse.move(area.x + area.width * 0.2, area.y + area.height * 0.8);
    await page.mouse.down();
    await page.mouse.move(area.x + area.width * 0.4, area.y + area.height * 0.75, { steps: 4 });
    await until(page, (b) => document.documentElement.style.getPropertyValue('--surface-1') !== b, before);
    const moving = await inline(page, '--surface-1');
    assert.deepEqual(saves(calls), [], 'nothing saved while it moves');
    // The service tells every screen of a change saved before (here: none): the colour being chosen stays.
    await page.evaluate((a) => /** @type {any} */ (window).t.emit('live-appearance', { appearance: a }), structuredClone(state.appearance));
    await page.waitForTimeout(30);
    assert.equal(await inline(page, '--surface-1'), moving);
    await page.mouse.move(area.x + area.width * 0.5, area.y + area.height * 0.7, { steps: 2 });
    await page.mouse.up();
    await until(page, () => !!document.querySelector('cd-part-row[data-role="surface-1"][changed]'));
    await page.waitForTimeout(400);
    const all = saves(calls);
    assert.equal(all.length, 1, `saved once: ${all.join('\n')}`);
    const value = /** @type {string} */ (await sheet.locator('cd-part-row[data-role="surface-1"]').evaluate((x) => /** @type {any} */ (x).value));
    assert.deepEqual(state.appearance.parts, { dracula: { [ownKey('surface-1')]: `${value}ff` } });
    assert.equal(await inline(page, '--surface-1'), dracula({ [ownKey('surface-1')]: `${value}ff` }).roles['surface-1']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('with the keyboard: a part opens, the palette is worked with the arrow keys, Escape goes back step by step', async () => {
    const { page, problems, context, calls } = await open();
    const item = page.locator('cd-theme-parts cd-item[heading="Accent"] button');
    await item.focus();
    await page.keyboard.press('Enter');
    const sheet = page.getByRole('dialog', { name: 'Accent in “Dracula”' });
    await sheet.waitFor();
    const focused = () => page.evaluate(() => {
      const el = document.activeElement;
      return `${el?.getAttribute('role') || el?.tagName.toLowerCase()}: ${el?.getAttribute('aria-label') || el?.textContent?.trim().slice(0, 30)}`;
    });
    await until(page, () => document.activeElement?.matches('cd-part-row[data-role="accent"] [data-part="swatch"]'));
    await page.keyboard.press('Enter');
    await page.getByRole('dialog', { name: 'Accent', exact: true }).waitFor();
    await until(page, () => !!document.activeElement?.closest('.kit-colour-picker'));
    // The focus is on the palette; the arrow keys choose, and each choice is saved.
    assert.match(await focused(), /^radio: #/);
    await page.keyboard.press('ArrowRight');
    await until(page, () => !!document.querySelector('cd-part-row[data-role="accent"][changed]'));
    assert.equal(saves(calls).length, 1);
    await page.keyboard.press('Escape');
    await until(page, () => document.activeElement?.matches('cd-part-row[data-role="accent"] [data-part="swatch"]'));
    await page.keyboard.press('Escape');
    await sheet.waitFor({ state: 'hidden' });
    await until(page, () => document.activeElement?.matches('cd-theme-parts cd-item[heading="Accent"] button'));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Reset the parts gives the theme its own colours back, and Undo brings the changes back', async () => {
    const parts = { [ownKey('accent')]: '#ff5555ff', [ownKey('text')]: '#ffffffff' };
    const { page, problems, context, calls, state } = await open({ appearance: { parts: { dracula: parts } } });
    assert.equal(await inline(page, '--accent'), dracula(parts).roles.accent);
    assert.match(await page.locator('cd-theme-parts cd-item[heading="Accent"]').innerText(), /1 changed/);
    await page.locator('cd-theme-parts cd-button[label="Reset the parts"] button').click();
    await until(page, (c) => document.documentElement.style.getPropertyValue('--accent') === c, dracula().roles.accent);
    assert.deepEqual(state.appearance.parts, {});
    await page.waitForSelector('cd-toast[data-action]');
    assert.match(await page.locator('cd-toast[data-action] .toast-msg').innerText(), /^Dracula has its own colours again\./);
    assert.equal(await page.locator('cd-theme-parts cd-button[label="Reset the parts"]').count(), 0);
    await page.locator('cd-toast[data-action]').last().getByRole('button', { name: 'Undo' }).click();
    await until(page, (c) => document.documentElement.style.getPropertyValue('--accent') === c, dracula(parts).roles.accent);
    assert.deepEqual(saves(calls), [
      `PUT /api/appearance ${JSON.stringify({ parts: { dracula: null } })}`,
      `PUT /api/appearance ${JSON.stringify({ parts: { dracula: parts } })}`,
    ]);
    assert.deepEqual(state.appearance.parts, { dracula: parts });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Make my own: two colours make a theme, saved under a name no other theme has, and shown', async () => {
    // A theme of the user's already has the name's id: the new one takes the next.
    const taken = { id: 'dracula-mine', origin: 'user', css: false, name: 'Dracula, mine', type: 'dark', colors: { 'editor.background': '#101010' } };
    const { page, problems, context, calls, state, api } = await open();
    state.themes.push(taken);
    api['/api/themes/dracula-mine'] = taken;
    // As the service tells every screen when its themes change.
    await page.evaluate((gen) => /** @type {any} */ (window).t.emit('live-themes', { gen }), ++state.gen);
    await page.waitForSelector(card('dracula-mine'));
    api['PUT /api/themes/dracula-mine-2'] = (/** @type {{ body: any }} */ { body }) => {
      const saved = { id: 'dracula-mine-2', origin: 'user', css: false, ...body };
      state.themes.push(saved);
      api['/api/themes/dracula-mine-2'] = saved;
      state.gen++;
      return saved;
    };
    const r = dracula();
    await page.locator('cd-theme-parts cd-button[label="Make my own from these…"] button').click();
    const dialog = page.getByRole('dialog', { name: 'Make my own' });
    await dialog.waitFor();
    assert.equal(await dialog.getByRole('textbox', { name: 'Name' }).inputValue(), 'Dracula, mine');
    const pickers = await dialog.locator('cd-colour-picker').evaluateAll((all) => all.map((p) => [p.getAttribute('label'), /** @type {any} */ (p).value]));
    assert.deepEqual(pickers, [['Background', solid(r.roles.canvas)], ['Accent', solid(r.roles.accent)]]);
    const hexField = dialog.locator('cd-colour-picker[label="Accent"]').getByRole('textbox', { name: 'Hex' });
    await hexField.fill('#ff79c6');
    await hexField.press('Enter');
    const made = fromTwo('Dracula, mine', solid(r.roles.canvas), '#ff79c6');
    await until(page, (c) => /** @type {HTMLElement | null} */ (document.querySelector('cd-dialog cd-theme-card .kit-theme-mini'))?.style.getPropertyValue('--accent') === c, resolve(made).roles.accent);
    assert.match(await dialog.locator('cd-colour-picker[label="Accent"] .kit-colour-contrast').innerText(), /on the background: easy to read/);
    assert.deepEqual(await unnamedControls(page), []);
    await dialog.getByRole('button', { name: 'Save and show it' }).click();
    await dialog.waitFor({ state: 'detached' });
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, resolve(made).roles.canvas);
    const put = calls.find((c) => c.method === 'PUT' && c.path === '/api/themes/dracula-mine-2');
    assert.deepEqual(put?.body, made);
    assert.equal(state.appearance.dark, 'dracula-mine-2');
    await page.waitForSelector('cd-toast[data-action]');
    assert.match(await page.locator('cd-toast[data-action] .toast-msg').innerText(), /^Added Dracula, mine\. Now showing Dracula, mine\./);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Export for VS Code: the theme as a file VS Code opens, with the parts changed here', async () => {
    const parts = { [ownKey('accent')]: '#ff5555ff' };
    const { page, problems, context } = await open({ appearance: { parts: { dracula: parts } } });
    const [file] = await Promise.all([
      page.waitForEvent('download'),
      page.locator('cd-theme-parts cd-button[label="Export for VS Code"] button').click(),
    ]);
    assert.equal(file.suggestedFilename(), 'dracula.json');
    const got = JSON.parse(readFileSync(/** @type {string} */ (await file.path()), 'utf8'));
    assert.deepEqual(got, toVsCode({ ...DRACULA, colors: { ...DRACULA.colors, ...parts } }, { nudges: true, css: '' }));
    assert.equal(got.colors[ownKey('accent')], '#ff5555');
    assert.equal(got.type, 'dark');
    await page.waitForSelector('cd-toast');
    assert.match(await page.locator('cd-toast .toast-msg').last().innerText(), /^Saved dracula\.json, a colour theme VS Code opens\./);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
