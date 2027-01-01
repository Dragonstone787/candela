// Settings → Appearance (js/pages/settings/appearance.js) and the theme on the
// page (js/theme/) in a browser, against a pretend service that keeps the
// appearance settings and serves Candela's own and the bundled themes as the
// real one does: the galleries in both modes, named for screen readers and
// worked with the keyboard; a pick that shows at once, is saved and can be
// undone; "Like the system" following the device; the look painted before
// anything loads on the next start; reset; another computer that may only look;
// and the layout from 390 to 5120 px; themes added from a file (opened or
// dropped) or from Open VSX, through the service only. Every console error,
// uncaught error, policy violation or request the pretend service doesn't
// answer fails a test.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { packProblems, skipReason, start, unnamedControls, until } from './harness.js';
import { fromTwo, resolve } from '../../js/theme/engine.js';
import {
  allDrawn, byId, canvasOf, card, changes, DEFAULTS, EXPECTED, fixture, inline, LONE_DARK, LONE_LIGHT, openSheet, PAGE, PAIRS, picked, READY, schemeOf, service, THEMES, tileMenu,
} from './appearance-service.js';

const skip = await skipReason();

/** The VS Code themes that come with Candela, pairs and themes alone, by name. */
const BY_NAME = ['catppuccin-latte+catppuccin-mocha', 'dracula', 'github-light+github-dark', 'gruvbox-light+gruvbox-dark', 'nord', 'one-dark-pro',
  'rose-pine-dawn+rose-pine', 'solarized-light+solarized-dark', 'tokyo-night'];
/** The light at an orb's top left: its theme's page colour, half way to white. @param {string} id */
const shineOf = (id) => shine(canvasOf(id));
/** @param {string} c a page colour, #rrggbb */
const shine = (c) => {
  return `#${[1, 3, 5].map((i) => Number.parseInt(c.slice(i, i + 2), 16)).map((x) => Math.round(x + (255 - x) * 0.55).toString(16).padStart(2, '0')).join('')}`;
};

describe('Settings → Appearance', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/test/browser/appearance-boot.js' }); });
  after(() => h?.close());

  for (const scheme of /** @type {const} */ (['light', 'dark'])) {
    test(`${scheme}: four colour schemes, a card for each pair and each theme alone, the theme in use picked, every control named, no errors`, async () => {
      const { api } = service();
      const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme, api });
      await page.goto(`${h.url}/${PAGE}`);
      await page.waitForSelector(READY);
      await allDrawn(page);
      const r = await page.evaluate(() => {
        const s = /** @type {HTMLElement} */ (document.querySelector('cd-appearance-settings'));
        return {
          schemes: [...s.querySelectorAll('#setting-scheme input[type="radio"]')].map((i) => [/** @type {HTMLInputElement} */ (i).value,
            i.closest('label')?.textContent?.trim(), /** @type {HTMLInputElement} */ (i).checked]),
          gallery: s.querySelector('cd-theme-gallery')?.getAttribute('aria-label'),
          cards: [...s.querySelectorAll('.ap-theme')].map((c) => /** @type {HTMLElement} */ (c).dataset.key),
          // The orbs of each card, light first: a button for each half of a pair, a picture for a theme alone.
          orbs: Object.fromEntries([...s.querySelectorAll('.ap-theme')].map((c) => [/** @type {HTMLElement} */ (c).dataset.key,
            [...c.querySelectorAll('.ap-orb')].map((o) => `${o.localName} ${/** @type {HTMLElement} */ (o).dataset.kind}`)])),
          // Each orb lit from the top left in its own theme's page colour.
          shine: Object.fromEntries([...s.querySelectorAll('.ap-theme')].map((c) => [/** @type {HTMLElement} */ (c).dataset.key,
            [...c.querySelectorAll('.ap-orb stop:first-child')].filter((_, i) => i % 4 === 0).map((x) => x.getAttribute('stop-color'))])),
          // The tab marked in the page's head.
          menu: document.querySelector('.st-head [aria-current="page"]')?.textContent?.trim(),
        };
      });
      assert.deepEqual(r.schemes, [['system', 'System', true], ['light', 'Light', false], ['dark', 'Dark', false], ['time', 'By time', false]]);
      assert.equal(r.gallery, 'Themes');
      // Candela's own first (its pair, then High contrast alone), T3 Code's, then the others by name.
      assert.deepEqual(r.cards, [PAIRS[0], LONE_DARK[0], ...PAIRS.slice(1, 7), ...BY_NAME]);
      assert.equal(THEMES.length, PAIRS.length * 2 + LONE_DARK.length);
      assert.deepEqual(r.orbs[PAIRS[0]], ['button light', 'button dark']);
      assert.deepEqual(r.orbs.dracula, ['span dark']);
      assert.deepEqual(r.shine.dracula, [shineOf('dracula')]);
      assert.deepEqual(r.shine['github-light+github-dark'], [shineOf('github-light'), shineOf('github-dark')]);
      assert.deepEqual(r.shine['t3-ocean-light+t3-ocean-dark'], [shineOf('t3-ocean-light'), shineOf('t3-ocean-dark')]);
      assert.deepEqual(await picked(page), ['candela-light+candela-dark']);
      assert.equal(r.menu, 'Appearance');
      // Candela's own: drawn by css/tokens.css, nothing on <html>.
      assert.equal(await inline(page), '');
      assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), undefined);
      assert.match(await page.locator('#setting-contrast .st-open').innerText(), /Everyone can read it/);
      assert.deepEqual(await unnamedControls(page), []);
      // The schemes are radio buttons; the cards' buttons say what they are, where they come from and whether they're in use.
      assert.equal(await page.getByRole('radiogroup', { name: 'Colour scheme' }).count(), 1);
      assert.equal(await page.getByRole('radio', { name: 'By time', exact: true }).count(), 1);
      assert.equal(await page.getByRole('button', { name: 'Dracula, VS Code', exact: true }).count(), 1);
      assert.equal(await page.getByRole('button', { name: 'Ocean, T3 Code', exact: true }).count(), 1);
      assert.equal(await page.getByRole('button', { name: 'T3 Code', exact: true }).count(), 1);
      assert.equal(await page.getByRole('button', { name: 'Candela, in use, shows now', exact: true }).getAttribute('aria-pressed'), 'true');
      assert.equal(await page.getByRole('button', { name: 'Candela Dark, for dark', exact: true }).getAttribute('aria-pressed'), 'true');
      // Only the user's own can be edited, exported or deleted.
      assert.deepEqual(await tileMenu(page, 'Dracula'), ['Duplicate']);
      // The contrast, in its sheet.
      await openSheet(page, 'contrast', '.kit-cr-row');
      const report = await page.evaluate(() => [...document.querySelectorAll('cd-contrast-report .kit-cr-row')].map((row) => [row.querySelector('.kit-cr-label')?.textContent, row.querySelector('cd-badge')?.textContent?.trim()]));
      assert.ok(report.length >= 10, `the report: ${JSON.stringify(report)}`);
      assert.deepEqual(report.filter(([, v]) => v !== 'AA'), [], 'Candela’s own themes read well everywhere');
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(problems, []);
      await context.close();
    });
  }

  test('settings that change while the orbs are drawn: every orb is drawn, in the new settings', async () => {
    const { api, state } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    // The moment the first orb shows, Tokyo Night's background changes, as
    // a live message from the service would bring it.
    const parts = { 'candela.canvas': '#203040ff' };
    await page.addInitScript((change) => {
      new MutationObserver((_, seen) => {
        if (!document.querySelector('cd-appearance-settings svg.ap-orb-art')) return;
        seen.disconnect();
        /** @type {any} */ (window).t.emit('live-appearance', { appearance: change });
      }).observe(document, { subtree: true, childList: true, attributes: true });
    }, { ...structuredClone(state.appearance), parts: { 'tokyo-night': parts } });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    const tokyo = /** @type {any} */ (byId('tokyo-night'));
    await until(page, (c) => document.querySelector('.ap-theme[data-key="tokyo-night"] .ap-orb stop')?.getAttribute('stop-color') === c,
      shine(resolve({ ...tokyo, colors: { ...tokyo.colors, ...parts } }, { nudges: true }).roles.canvas));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a theme picked shows at once, is saved, and Undo takes it back', async () => {
    const { api, state } = service({ appearance: { mode: 'dark' }, mine: [LONE_LIGHT] });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), 'dark', 'Dark: Candela Dark from the sheet');
    assert.equal(await inline(page), '');
    await page.locator(`${card('dracula')} .ap-theme-pick`).click();
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf('dracula'));
    assert.equal(await page.evaluate(() => getComputedStyle(document.body).backgroundColor), 'rgb(40, 42, 54)');
    assert.deepEqual(changes(calls), ['PUT /api/appearance {"dark":"dracula"}']);
    assert.equal(state.appearance.dark, 'dracula');
    await page.waitForSelector('cd-toast[data-action]');
    assert.match(await page.locator('cd-toast[data-action] .toast-msg').innerText(), /Now showing Dracula\./);
    // Candela's pair now has only its light half in use.
    assert.deepEqual(await picked(page), ['candela-light+candela-dark/light', 'dracula']);
    assert.equal(await page.locator(`${card('candela-light+candela-dark')} .ap-theme-pick`).getAttribute('aria-pressed'), 'mixed');
    // A light theme while the scheme is Dark switches to Light, so it shows.
    await page.locator(`${card('twins-light')} .ap-theme-pick`).click();
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf('twins-light'));
    assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), 'light');
    assert.equal(changes(calls).at(-1), 'PUT /api/appearance {"light":"twins-light","mode":"light"}');
    // Undo: back to Dark with Dracula.
    await page.locator('cd-toast[data-action]').last().getByRole('button', { name: 'Undo' }).click();
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf('dracula'));
    assert.equal(changes(calls).at(-1), 'PUT /api/appearance {"mode":"dark","light":"candela-light","dark":"dracula"}');
    assert.equal(state.appearance.mode, 'dark');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('with the keyboard: the arrow keys pick a scheme; Tab reaches the theme in use, the arrow keys move between themes, Enter picks one', async () => {
    const { api } = service();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    const focused = () => page.evaluate(() => {
      const el = /** @type {HTMLElement} */ (document.activeElement);
      return el.getAttribute('aria-label') || /** @type {HTMLInputElement} */ (el).value || el.textContent?.trim();
    });
    await page.locator('#setting-scheme input:checked').focus();
    assert.equal(await focused(), 'system');
    await page.keyboard.press('ArrowRight');
    await until(page, () => document.documentElement.dataset.theme === 'light');
    assert.deepEqual(changes(calls), ['PUT /api/appearance {"mode":"light"}']);
    await page.keyboard.press('ArrowLeft');
    await until(page, () => document.documentElement.dataset.theme === undefined);
    // Tab: past the card's help, Reset, Create theme and Add theme to the theme in use.
    await page.locator('#setting-custom-css input').focus();
    const stops = [];
    while (stops.length < 8 && !(await page.evaluate(() => !!document.activeElement?.closest('cd-theme-gallery')))) {
      await page.keyboard.press('Tab');
      stops.push(await focused());
    }
    assert.deepEqual(stops, ['About Themes', 'Reset appearance', 'Create theme', 'Add theme', 'Candela, in use, shows now']);
    assert.equal(await page.evaluate(() => getComputedStyle(/** @type {Element} */ (document.activeElement?.closest('.ap-theme'))).outlineStyle), 'solid', 'the card shows the focus');
    await page.keyboard.press('Tab');
    assert.equal(await focused(), 'Candela Light, for light');
    await page.keyboard.press('Shift+Tab');
    // The arrow keys move along the cards and pick nothing.
    await page.keyboard.press('ArrowRight');
    assert.equal(await focused(), 'High contrast, Candela');
    await page.keyboard.press('ArrowRight');
    assert.equal(await focused(), 'T3 Code');
    await page.keyboard.press('End');
    assert.equal(await focused(), 'Tokyo Night, VS Code');
    await page.keyboard.press('Home');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    assert.equal(changes(calls).length, 2, 'moving picks nothing');
    await page.keyboard.press('Enter');
    const [light, dark] = PAIRS[1].split('+');
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf(light));
    assert.equal(changes(calls).at(-1), `PUT /api/appearance {"light":"${light}","dark":"${dark}"}`);
    // Tab goes through the card's own buttons, then out of the gallery: one stop for all its cards.
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    assert.equal(await focused(), `${byId(dark)?.name}, for dark`);
    await page.keyboard.press('Tab');
    assert.equal(await focused(), 'More for T3 Code');
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => !!document.activeElement?.closest('cd-theme-gallery')), false);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Like the system follows the device, and a pick for the other mode says when it shows', async () => {
    const { api } = service({ appearance: { light: 'github-light', dark: 'dracula' } });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf('github-light'));
    // The same words on every device: the PC, another computer or a phone.
    const scheme = page.locator('#setting-scheme');
    assert.equal((await scheme.locator('label:has(input:checked)').innerText()).trim(), 'System');
    assert.match(await scheme.locator('cd-help').evaluate((x) => /** @type {any} */ (x).text), /Follows this device’s light or dark mode \(light now\)\./);
    await page.emulateMedia({ colorScheme: 'dark' });
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf('dracula'));
    assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), 'dark');
    await page.emulateMedia({ colorScheme: 'light' });
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf('github-light'));
    await allDrawn(page);
    await page.locator(`${card('nord')} .ap-theme-pick`).click();
    await page.waitForSelector('cd-toast[data-action]');
    assert.match(await page.locator('cd-toast[data-action] .toast-msg').innerText(), /Nord shows when the system is dark\./);
    assert.equal(await inline(page), canvasOf('github-light'), 'the light theme still shows');
    assert.deepEqual(changes(calls), ['PUT /api/appearance {"dark":"nord"}']);
    // A change from elsewhere (another window, the tray) arrives live.
    await page.evaluate(() => /** @type {any} */ (window).t.emit('live-appearance', { appearance: { mode: 'dark', light: 'github-light', dark: 'nord', accent: 'theme', exact: [], custom_css: true, lighting_from_theme: false, density: 'comfortable', parts: {}, system: null } }));
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf('nord'));
    assert.equal(await schemeOf(page), 'dark');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the next start paints the look before the service answers', async () => {
    let answer = () => {};
    /** @type {Promise<unknown>} */
    let gate = Promise.resolve();
    const { api } = service({ appearance: { mode: 'dark', dark: 'dracula', accent: 'graphite' } });
    const get = /** @type {(r: unknown) => unknown} */ (api['GET /api/appearance']);
    api['GET /api/appearance'] = async (/** @type {unknown} */ r) => { await gate; return get(r); };
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    await page.goto(`${h.url}/#/kit`);
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, resolve(byId('dracula'), { accent: 'graphite' }).roles.canvas);
    // Now the service is slow: the look this browser remembers paints first.
    gate = new Promise((ok) => { answer = () => ok(undefined); });
    await page.reload({ waitUntil: 'domcontentloaded' });
    const first = await page.evaluate(() => ({
      canvas: document.documentElement.style.getPropertyValue('--canvas'),
      accent: document.documentElement.style.getPropertyValue('--accent'),
      theme: document.documentElement.dataset.theme,
      frame: /** @type {HTMLMetaElement} */ (document.querySelector('meta[name="theme-color"]')).content,
    }));
    const dracula = resolve(byId('dracula'), { accent: 'graphite' }).roles;
    assert.deepEqual(first, { canvas: dracula.canvas, accent: dracula.accent, theme: 'dark', frame: dracula.nav });
    answer();
    await page.waitForSelector('cd-graph .kit-graph-plot');
    assert.equal(await inline(page), dracula.canvas);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Reset appearance goes back to Candela’s own look, and Undo brings the theme back', async () => {
    const { api, state } = service({ appearance: { mode: 'dark', dark: 'dracula', accent: 'graphite', parts: { 'candela-dark': { 'candela.accent': '#ff0000ff' } } } });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await until(page, () => document.documentElement.style.getPropertyValue('--canvas') !== '');
    await page.getByRole('button', { name: 'Reset appearance' }).click();
    await until(page, () => document.documentElement.style.getPropertyValue('--canvas') === '');
    assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), undefined, 'like the system again');
    assert.equal(await page.evaluate(() => document.documentElement.dataset.accent), undefined);
    assert.equal(await page.evaluate(() => localStorage.getItem('candela.look')?.includes('roles')), false, 'nothing of the theme is remembered');
    assert.deepEqual(changes(calls), ['POST /api/appearance/reset null']);
    await page.locator('cd-toast[data-action]').getByRole('button', { name: 'Undo' }).click();
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, resolve(byId('dracula'), { accent: 'graphite' }).roles.canvas);
    assert.deepEqual(JSON.parse(changes(calls).at(-1)?.replace(/^PUT \/api\/appearance /, '') || 'null'), {
      mode: 'dark', light: 'candela-light', dark: 'dracula', accent: 'graphite', custom_css: true, exact: [],
      parts: { 'candela-light': null, 'candela-dark': { 'candela.accent': '#ff0000ff' } },
    });
    assert.equal(state.appearance.dark, 'dracula');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the kit’s focus ring takes the theme’s focus colour, and a pairing code stays dark on light whatever the theme', async () => {
    const { api } = service({ appearance: { mode: 'dark', dark: 'dracula' } });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await page.goto(`${h.url}/${PAGE}`);
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf('dracula'));
    await openSheet(page, 'theme-import', 'cd-input input');
    const r = await page.evaluate(async () => {
      await customElements.whenDefined('cd-qr');
      const qr = document.createElement('cd-qr');
      qr.setAttribute('label', 'Pairing link');
      qr.setAttribute('value', 'http://192.168.1.20:7777/pair?code=7KQM-4XRT-9WPC-H2NB-6DFA');
      document.body.append(qr);
      await /** @type {any} */ (qr).updateComplete;
      const svg = /** @type {SVGSVGElement} */ (qr.querySelector('svg'));
      const input = /** @type {HTMLInputElement} */ (document.querySelector('cd-theme-import cd-input input'));
      input.focus();
      return {
        plate: getComputedStyle(svg).backgroundColor, modules: getComputedStyle(/** @type {Element} */ (svg.querySelector('path'))).fill,
        ring: getComputedStyle(/** @type {Element} */ (input.closest('.kit-box'))).outlineColor,
      };
    });
    // css/tokens.css's own light roles, not Dracula's.
    const tokens = readFileSync(new URL('../../css/tokens.css', import.meta.url), 'utf8');
    const light = tokens.slice(tokens.indexOf(':root, [data-theme="light"] {'));
    const rgb = (/** @type {string} */ role) => {
      const h = /** @type {RegExpExecArray} */ (new RegExp(`${role}:\\s*#([0-9a-f]{6})`, 'i').exec(light))[1];
      return `rgb(${[0, 2, 4].map((i) => Number.parseInt(h.slice(i, i + 2), 16)).join(', ')})`;
    };
    const focus = resolve(byId('dracula')).roles.focus;
    assert.match(focus, /^#[0-9a-f]{6}$/);
    const ring = `rgb(${[1, 3, 5].map((i) => Number.parseInt(focus.slice(i, i + 2), 16)).join(', ')})`;
    assert.deepEqual(r, { plate: rgb('--canvas'), modules: rgb('--text'), ring });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on another computer everything shows and nothing can be changed', async () => {
    const { api } = service({ here: false, appearance: { dark: 'dracula', system: { dark: true, accent: '#0078d4', high_contrast: false } } });
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    await openSheet(page, 'theme-parts', 'cd-part-row');
    const r = await page.evaluate(() => {
      const s = document.querySelector('cd-appearance-settings');
      // What only looks may be used: a part's colours, the export, and the sheet they open in.
      const looks = (/** @type {Element} */ el) => !!el.closest('cd-help, cd-theme-parts cd-item, .kit-sheet-head, .kit-sheet-handle, .ap-theme-more') || el.closest('cd-button')?.getAttribute('label') === 'Export for VS Code';
      return {
        note: document.querySelector('.st-page > cd-note')?.textContent?.trim(),
        enabled: [...(s?.querySelectorAll('input, button') || [])].filter((el) => !(/** @type {HTMLInputElement} */ (el).disabled) && !looks(el)).map((el) => el.outerHTML.slice(0, 60)),
      };
    });
    assert.match(r.note || '', /these settings change on the PC Candela runs on/);
    // Windows' accent is the PC's.
    assert.deepEqual(await page.locator('cd-appearance-settings cd-select[label="Accent colour"] option').allInnerTexts(),
      ['The theme’s', 'This PC’s (Windows)', 'Graphite', 'My lighting']);
    assert.deepEqual(r.enabled, []);
    // A part's colours show, and can't be changed.
    await page.locator('cd-theme-parts cd-item[heading="Text"] button').click();
    const sheet = page.getByRole('dialog', { name: 'Text in “Dracula”' });
    await sheet.waitFor();
    assert.deepEqual(await sheet.locator('cd-part-row [data-part="swatch"]').evaluateAll((b) => b.map((x) => /** @type {HTMLButtonElement} */ (x).disabled)), [true, true, true]);
    assert.equal(await inline(page), canvasOf('dracula'), 'it still shows the theme');
    assert.deepEqual(changes(calls), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('from 390 to 5120 px: the theme tiles are one size and fill their card in rows, nothing sticks out', async () => {
    for (const [width, dark] of /** @type {const} */ ([[390, 'candela-dark'], [1280, 'dracula'], [1920, 'candela-dark'], [2560, 'dracula'], [5120, 'candela-dark']])) {
      const { api } = service({ appearance: { mode: 'dark', dark } });
      const { page, problems, context } = await h.page({ width, height: 1000, scheme: 'dark', api });
      await page.goto(`${h.url}/${PAGE}`);
      await allDrawn(page);
      const r = await page.evaluate(() => {
        const s = /** @type {HTMLElement} */ (document.querySelector('cd-appearance-settings'));
        const box = (/** @type {Element} */ e) => e.getBoundingClientRect();
        const tiles = [...s.querySelectorAll('.ap-theme')];
        // Anything wider than the card it is in.
        const out = [...s.querySelectorAll('.ap-theme, cd-input, cd-select, cd-segmented, cd-button')].filter((e) => {
          const c = e.closest('cd-card');
          return c && (box(e).left < box(c).left - 0.5 || box(e).right > box(c).right + 0.5);
        }).map((e) => e.outerHTML.slice(0, 60));
        return {
          over: document.documentElement.scrollWidth - window.innerWidth,
          sizes: new Set(tiles.map((e) => `${Math.round(box(e).width)}x${Math.round(box(e).height)}`)).size,
          themes: tiles.filter((e) => Math.round(box(e).top) === Math.round(box(tiles[0]).top)).length,
          // The orbs clear of the names.
          overlap: tiles.filter((e) => { const n = e.querySelector('.ap-theme-name'); const o = e.querySelector('.ap-orbs'); return n && o && box(n).right > box(o).left && box(n).left < box(o).right && box(n).bottom > box(o).top && box(n).top < box(o).bottom; }).length,
          out,
        };
      });
      assert.ok(r.over <= 0, `${width} px: ${r.over} px too wide`);
      assert.deepEqual(r.out, [], `${width} px`);
      assert.equal(r.sizes, 1, `${width} px: tiles of ${r.sizes} sizes`);
      assert.equal(r.overlap, 0, `${width} px`);
      assert.ok(r.themes >= (width < 600 ? 1 : 3), `${width} px: ${r.themes} theme tiles in a row`);
      assert.deepEqual(await packProblems(page), [], `${width} px`);
      assert.deepEqual(problems, [], `${width} px`);
      await context.close();
    }
  });

  test('a theme file opened is read by the service, added and shown at once; Undo goes back', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    await openSheet(page, 'theme-import', 'cd-file-drop');
    await page.locator('cd-theme-import input[type="file"]').setInputFiles(fixture('ember.json'));
    const ember = resolve(EXPECTED['ember.json'].themes[0]).roles.canvas;
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, ember);
    // The file went to the service as it is (the pretend one answers only for the fixture's bytes), then the pick.
    assert.deepEqual(calls.filter((c) => c.method !== 'GET').map((c) => c.path), ['/api/themes/import', '/api/themes/import/t-ember', '/api/appearance']);
    assert.deepEqual(changes(calls).slice(1), ['POST /api/themes/import/t-ember {"pick":[0]}', 'PUT /api/appearance {"dark":"ember"}']);
    assert.equal(state.appearance.dark, 'ember');
    await page.waitForSelector('cd-toast[data-action]');
    assert.match(await page.locator('cd-toast[data-action] .toast-msg').innerText(), /^Added Ember\. Now showing Ember\./);
    await page.waitForSelector(`${card('ember')} .ap-theme-pick[aria-pressed="true"]`);
    assert.equal(await page.getByRole('button', { name: 'Ember, Yours, in use, shows now', exact: true }).count(), 1);
    // The user's own: it can be edited, exported and deleted.
    await page.keyboard.press('Escape');
    assert.deepEqual(await tileMenu(page, page.locator(card('ember'))), ['Duplicate', 'Edit colours', 'Export', 'Delete']);
    // Undo: the theme before shows again; Ember stays in the gallery.
    await page.locator('cd-toast[data-action]').last().getByRole('button', { name: 'Undo' }).click();
    await until(page, () => document.documentElement.style.getPropertyValue('--canvas') === '');
    assert.equal(changes(calls).at(-1), 'PUT /api/appearance {"mode":"system","light":"candela-light","dark":"candela-dark"}');
    assert.equal(await page.locator(card('ember')).count(), 1);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('an extension package dropped on the zone: the user picks its themes, a light and dark pair together, and they show', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    await openSheet(page, 'theme-import', 'cd-file-drop');
    const drop = page.locator('cd-theme-import cd-file-drop');
    const zone = drop.locator('[data-part="file-drop"]');
    const files = await page.evaluateHandle((b64) => {
      const d = new DataTransfer();
      d.items.add(new File([Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))], 'twins.vsix'));
      return d;
    }, readFileSync(fixture('twins.vsix')).toString('base64'));
    await zone.dispatchEvent('dragenter', { dataTransfer: files });
    await zone.dispatchEvent('dragover', { dataTransfer: files });
    assert.equal(await drop.getAttribute('drag'), 'over', 'the zone shows it takes the file');
    await zone.dispatchEvent('drop', { dataTransfer: files });
    const dialog = page.getByRole('dialog', { name: 'Themes in “twins.vsix”' });
    await dialog.waitFor();
    assert.equal(await drop.getAttribute('drag'), null);
    assert.match(await drop.locator('.kit-drop-files').innerText(), /twins\.vsix/, 'the zone lists the file while the user picks');
    await until(page, () => document.querySelectorAll('cd-dialog cd-theme-card .kit-theme-mini:not(.kit-theme-empty)').length === 3);
    const boxes = () => page.evaluate(() => [...document.querySelectorAll('cd-dialog cd-theme-card input')].map((i) => /** @type {HTMLInputElement} */ (i).checked));
    const add = dialog.locator('cd-button[primary] button');
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('cd-dialog cd-theme-card input')].map((i) => `${i.getAttribute('type')}: ${i.getAttribute('aria-label')}`)), [
      'checkbox: Twins Light, Light, Goes with Twins Dark',
      'checkbox: Twins Dark, Dark, Goes with Twins Light',
      'checkbox: Twins Dusk, Dark',
    ]);
    assert.deepEqual(await boxes(), [false, false, false], 'more than two: none ticked yet');
    assert.equal(await add.isDisabled(), true);
    assert.match(await dialog.locator('cd-note[tone="warn"]').innerText(), /Twins Broken: it has no editor background colour/);
    // Each miniature in its own theme's colours.
    const minis = await page.evaluate(() => [...document.querySelectorAll('cd-dialog .kit-theme-mini')].map((m) => /** @type {HTMLElement} */ (m).style.getPropertyValue('--canvas')));
    assert.deepEqual(minis, EXPECTED['twins.vsix'].themes.map((/** @type {any} */ t) => resolve(t).roles.canvas));
    assert.deepEqual(await unnamedControls(page), []);
    // Ticking the light one ticks its dark half; Space ticks and unticks with the keyboard.
    await dialog.locator('cd-theme-card[value="0"] label').click();
    assert.deepEqual(await boxes(), [true, true, false]);
    assert.equal(await add.innerText(), 'Add 2 themes');
    await dialog.locator('cd-theme-card[value="2"] input').focus();
    await page.keyboard.press('Space');
    assert.deepEqual(await boxes(), [true, true, true]);
    assert.equal(await add.innerText(), 'Add 3 themes');
    await page.keyboard.press('Space');
    assert.deepEqual(await boxes(), [true, true, false]);
    await add.click();
    const light = resolve(EXPECTED['twins.vsix'].themes[0]).roles.canvas;
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, light);
    assert.deepEqual(changes(calls).slice(1), ['POST /api/themes/import/t-twins {"pick":[0,1]}', 'PUT /api/appearance {"light":"twins-light","dark":"twins-dark"}']);
    assert.deepEqual([state.appearance.light, state.appearance.dark], ['twins-light', 'twins-dark']);
    await page.waitForSelector('cd-toast[data-action]');
    assert.match(await page.locator('cd-toast[data-action] .toast-msg').innerText(), /^Added Twins Light and Twins Dark\. Now showing Twins Light\./);
    // Saved as a pair: one card among the pairs, the user's, and in use.
    await page.waitForSelector(`${card('twins-light+twins-dark')} .ap-theme-pick[aria-pressed="true"]`);
    assert.equal(await page.getByRole('button', { name: 'Twins, Yours, in use, shows now', exact: true }).count(), 1);
    assert.equal(await drop.locator('.kit-drop-files').count(), 0, 'done: the zone no longer lists it');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Open VSX: nothing is sent before a search; an install goes through the service to the pick, and Cancel keeps nothing', async () => {
    const { api } = service();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    await openSheet(page, 'theme-import', 'cd-input');
    const vsx = page.locator('cd-theme-import cd-section[heading="From Open VSX"]');
    assert.match(await vsx.innerText(), /Searching sends the words you type to open-vsx\.org, and only when you search\./);
    const field = page.getByRole('searchbox', { name: 'Search Open VSX' });
    await field.fill('twins');
    const sent = () => calls.filter((c) => c.path.startsWith('/api/themes/openvsx/')).map((c) => `${c.method} ${c.path}`);
    assert.deepEqual(sent(), [], 'typing sends nothing');
    await field.press('Enter');
    await page.waitForSelector('cd-theme-import cd-item');
    assert.deepEqual(sent(), ['GET /api/themes/openvsx/search']);
    const items = await page.evaluate(() => [...document.querySelectorAll('cd-theme-import cd-item')].map((i) => [
      i.getAttribute('heading'), i.querySelector('.kit-item-status')?.textContent, i.querySelector('cd-badge')?.textContent?.trim() ?? null]));
    assert.deepEqual(items, [
      ['Twins', 'candela-tests · MIT · 1,234 downloads', null],
      ['Dracula Theme Official', 'dracula-theme · MIT · 483,792 downloads', 'Comes with Candela'],
    ]);
    // Those left out for their licence are said under the list.
    assert.equal(await page.locator('cd-theme-import .theme-closed').innerText(), '3 more have no open licence, so Candela can’t install them.');
    assert.deepEqual(await unnamedControls(page), []);
    await page.locator('cd-theme-import cd-item[heading="Twins"] cd-button button').click();
    const dialog = page.getByRole('dialog', { name: 'Themes in “Twins”' });
    await dialog.waitFor();
    assert.deepEqual(changes(calls), ['POST /api/themes/openvsx/install {"namespace":"candela-tests","name":"twins-theme","version":"1.0.0"}']);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'detached' });
    assert.equal(changes(calls).length, 1, 'nothing was kept');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a file that isn’t a theme, one of another type, one too large, a search and an install that fail: each says why, and nothing changes', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    await openSheet(page, 'theme-import', 'cd-file-drop');
    const input = page.locator('cd-theme-import input[type="file"]');
    const said = async (/** @type {RegExp} */ re) => {
      await until(page, (src) => [...document.querySelectorAll('cd-toast')].some((t) => new RegExp(src).test(t.textContent || '')), re.source);
    };
    // The service reads it and says why it isn't a theme.
    await input.setInputFiles({ name: 'broken.json', mimeType: 'application/json', buffer: Buffer.from('not a theme') });
    await said(/Can’t read broken\.json: the file is neither a theme \(JSON\) nor an extension \(\.vsix\)/);
    // The zone turns these away itself, and says why where the user looks.
    const told = page.locator('cd-theme-import cd-file-drop .kit-drop-told');
    await input.setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('not a theme') });
    assert.equal(await told.innerText(), 'notes.txt isn’t a .json, .jsonc or .vsix file.');
    assert.equal(await told.getAttribute('role'), 'alert');
    await input.setInputFiles({ name: 'huge.vsix', mimeType: 'application/octet-stream', buffer: Buffer.alloc(25_000_000) });
    assert.equal(await told.innerText(), 'huge.vsix is 25 MB; the most is 20 MB.');
    assert.equal(calls.filter((c) => c.path === '/api/themes/import').length, 1, 'only broken.json was sent');
    const field = page.getByRole('searchbox', { name: 'Search Open VSX' });
    await field.fill('fail');
    await field.press('Enter');
    await page.waitForSelector('cd-theme-import cd-note[tone="bad"]');
    assert.match(await page.locator('cd-theme-import cd-note[tone="bad"]').innerText(), /The search didn’t work\.[\s\S]*open-vsx\.org didn’t answer within 10 s/);
    await field.fill('twins');
    await field.press('Enter');
    await page.waitForSelector('cd-theme-import cd-item');
    await page.locator('cd-theme-import cd-item[heading="Dracula Theme Official"] cd-button button').click();
    await said(/Can’t install Dracula Theme Official: the package’s checksum isn’t the one Open VSX publishes/);
    assert.deepEqual(state.appearance, { ...DEFAULTS }, 'nothing changed');
    assert.equal(state.themes.length, THEMES.length);
    // The browser reports each refused request; nothing else may go wrong.
    assert.deepEqual(problems.filter((p) => !/Failed to load resource: the server responded with a status of (400|502)/.test(p)), []);
    await context.close();
  });

  test('the kit page: theme cards in each state and in their own colours, a pair, each pane a choice of its own, and the contrast report', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/#/kit`);
    const L = 'cd-section[data-theme="light"]';
    await page.waitForSelector(`${L} cd-theme-card[value="ember"] .kit-theme-mini:not(.kit-theme-empty)`);
    const cards = await page.evaluate((sel) => [...document.querySelectorAll(`${sel} cd-theme-card`)].map((c) => {
      const i = /** @type {HTMLInputElement} */ (c.querySelector('input'));
      const mini = /** @type {HTMLElement} */ (c.querySelector('.kit-theme-mini'));
      return { value: c.getAttribute('value'), name: i.getAttribute('aria-label'), checked: i.checked, disabled: i.disabled,
        empty: mini.classList.contains('kit-theme-empty'), canvas: mini.style.getPropertyValue('--canvas') };
    }), L);
    const canvas = (/** @type {string} */ n, /** @type {string} */ bg, /** @type {string} */ ac) => resolve(fromTwo(n, bg, ac)).roles.canvas;
    assert.deepEqual(cards, [
      { value: 'ember', name: 'Ember, Yours, Shows now', checked: true, disabled: false, empty: false, canvas: canvas('Ember', '#1c1815', '#ff7a1a') },
      { value: 'fjord', name: 'Fjord, Yours', checked: false, disabled: false, empty: false, canvas: canvas('Fjord', '#eef3f6', '#1f6f9a') },
      { value: 'moss', name: 'Moss, Yours', checked: false, disabled: true, empty: false, canvas: canvas('Moss', '#151b16', '#7ccf6a') },
      { value: 'coming', name: 'Still loading, VS Code', checked: false, disabled: false, empty: true, canvas: '' },
      { value: 'pair', name: 'Fjord and Moss, Yours', checked: false, disabled: false, empty: false, canvas: canvas('Fjord', '#eef3f6', '#1f6f9a') },
    ]);
    // A pair: the light theme above the cut from corner to corner, the dark one below it.
    assert.deepEqual(await page.evaluate((sel) => [...document.querySelectorAll(`${sel} cd-theme-card[pair] .kit-theme-mini`)]
      .map((m) => [/** @type {HTMLElement} */ (m).style.getPropertyValue('--canvas'), getComputedStyle(m).clipPath.split('(')[0]]), L), [
      [canvas('Fjord', '#eef3f6', '#1f6f9a'), 'none'],
      [canvas('Moss', '#151b16', '#7ccf6a'), 'polygon'],
    ]);
    const report = await page.evaluate((sel) => [...document.querySelectorAll(`${sel} cd-contrast-report .kit-cr-row`)]
      .map((row) => [row.querySelector('.kit-cr-label')?.textContent, row.querySelector('.kit-cr-ratio')?.textContent, row.querySelector('cd-badge')?.textContent?.trim()]), L);
    assert.deepEqual(report, [
      ['Text', '16.5 : 1, needs 4.50 : 1', 'AA'],
      ['Text, high contrast', '21.0 : 1, needs 7.00 : 1', 'AAA'],
      ['Warnings', '4.73 : 1, needs 4.50 : 1', 'was 2.19'],
      ['Field borders', '1.60 : 1, needs 3.00 : 1', 'Low'],
    ]);
    // The arrow keys pick the next card that can be picked; the dark pane keeps its own choice.
    await page.evaluate(() => {
      const w = /** @type {any} */ (window);
      w.told = [];
      document.addEventListener('change', (e) => {
        const t = /** @type {HTMLElement} */ (e.target);
        if (t.localName === 'cd-theme-card') w.told.push(t.getAttribute('value'));
      }, true);
    });
    await page.locator(`${L} cd-theme-card[value="ember"] input`).focus();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    assert.equal(await page.evaluate(() => /** @type {HTMLInputElement} */ (document.activeElement).value), 'coming');
    assert.deepEqual(await page.evaluate(() => /** @type {any} */ (window).told), ['fjord', 'coming']);
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('cd-section[data-theme="dark"] cd-theme-card input:checked')]
      .map((i) => /** @type {HTMLInputElement} */ (i).value)), ['ember']);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
