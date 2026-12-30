// Settings → Appearance: Look, in a browser, against the pretend service of the
// other Appearance tests: the density (compact sizes at once, saved, painted
// before anything loads on the next start, and never on a touch screen), the
// accent that follows the lighting's main colour (made readable, following the
// service's live updates), and "Lighting from the theme" with the `theme` signal
// the other pages read (js/theme/appearance.js). Then the theme's start with the
// files from the build's address: the look the browser kept stays without the
// engine while the settings, the theme and the build are the same. Every console
// error, uncaught error, policy violation or request the pretend service doesn't
// answer fails a test.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { resolve } from '../../js/theme/engine.js';
import { byId, card, changes, PAGE, READY, service } from './appearance-service.js';

const skip = await skipReason();

/** Sizes the density changes, as the page has them. @param {import('playwright-core').Page} page */
const sizes = (page) => page.evaluate(() => {
  const css = getComputedStyle(document.documentElement);
  const line = /** @type {HTMLElement} */ (document.querySelector('#setting-custom-css'));
  const grid = /** @type {HTMLElement} */ (document.querySelector('cd-appearance-settings cd-grid[pack]'));
  return {
    density: document.documentElement.dataset.density ?? null,
    text: getComputedStyle(document.body).fontSize,
    line: line.getBoundingClientRect().height,
    control: css.getPropertyValue('--ctl-h').trim(),
    row: css.getPropertyValue('--row-h').trim(),
    gap: getComputedStyle(grid).columnGap,
  };
});

/** What the "?" of a row says. @param {import('playwright-core').Page} page @param {string} label */
const statusOf = (page, label) => page.evaluate((l) => {
  const row = [...document.querySelectorAll('cd-appearance-settings cd-setting-row')].find((s) => s.getAttribute('heading') === l);
  return /** @type {any} */ (row?.querySelector('cd-help'))?.text ?? '';
}, label);

describe('Settings → Appearance: Look', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/test/browser/appearance-boot.js' }); });
  after(() => h?.close());

  test('Compact shows at once, is saved, and paints first on the next start; Comfortable takes it back', async () => {
    const { api, state } = service({ appearance: { mode: 'dark' } });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    assert.deepEqual(await sizes(page), { density: null, text: '14px', line: 38, control: '32px', row: '36px', gap: '12px' });
    const compact = page.getByRole('radiogroup', { name: 'Density' }).getByRole('radio', { name: 'Compact' });
    await compact.check();
    await until(page, () => document.documentElement.dataset.density === 'compact');
    assert.deepEqual(await sizes(page), { density: 'compact', text: '13px', line: 32, control: '28px', row: '30px', gap: '12px' });
    assert.deepEqual(changes(calls), ['PUT /api/appearance {"density":"compact"}']);
    assert.equal(state.appearance.density, 'compact');
    assert.equal(await page.evaluate(() => localStorage.getItem('candela.density')), 'compact');
    assert.deepEqual(await unnamedControls(page), []);

    // The next start: compact before the service answers, and in safe mode too.
    let answer = () => {};
    const get = /** @type {(r: unknown) => unknown} */ (api['GET /api/appearance']);
    /** @type {Promise<unknown>} */
    const gate = new Promise((ok) => { answer = () => ok(undefined); });
    api['GET /api/appearance'] = async (/** @type {unknown} */ r) => { await gate; return get(r); };
    await page.reload({ waitUntil: 'domcontentloaded' });
    assert.equal(await page.evaluate(() => document.documentElement.dataset.density), 'compact', 'painted first');
    answer();
    await page.waitForSelector(READY);
    await page.goto(`${h.url}/?safe${PAGE}`);
    await page.waitForSelector(READY);
    assert.equal((await sizes(page)).density, 'compact', 'safe mode leaves the density');

    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    await page.getByRole('radiogroup', { name: 'Density' }).getByRole('radio', { name: 'Comfortable' }).check();
    await until(page, () => document.documentElement.dataset.density === undefined);
    assert.deepEqual(await sizes(page), { density: null, text: '14px', line: 38, control: '32px', row: '36px', gap: '12px' });
    assert.equal(await page.evaluate(() => localStorage.getItem('candela.density')), null);
    assert.deepEqual(changes(calls).at(-1), 'PUT /api/appearance {"density":"comfortable"}');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on a touch screen Compact keeps the comfortable sizes and 44 px targets', async () => {
    const { api } = service({ appearance: { density: 'compact' } });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api, touch: true });
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    await until(page, () => document.documentElement.dataset.density === 'compact');
    const s = await sizes(page);
    const small = await page.evaluate(() => [...document.querySelectorAll('cd-appearance-settings cd-button .btn')].map((b) => b.getBoundingClientRect().height).filter((x) => x < 44));
    assert.deepEqual(small, [], 'the buttons are 44 px');
    assert.deepEqual(s, { density: 'compact', text: '14px', line: 51, control: '44px', row: '44px', gap: '12px' });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('My lighting: the accent takes the lighting’s main colour, made readable, follows it, and is the theme’s when there is none', async () => {
    const { api, state } = service({ appearance: { mode: 'dark', dark: 'dracula' } });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    const accentOf = (/** @type {string | null} */ lighting, id = 'dracula') => resolve(byId(id), lighting ? { accent: lighting, accentFrom: 'your lighting' } : {}).roles.accent;
    await until(page, (c) => document.documentElement.style.getPropertyValue('--accent') === c, accentOf(null));
    // The service knows the lighting's colour; picking My lighting shows it.
    state.appearance.lighting = '#ff2a00';
    await page.getByRole('combobox', { name: 'Accent colour' }).selectOption({ label: 'My lighting' });
    await until(page, (c) => document.documentElement.style.getPropertyValue('--accent') === c, accentOf('#ff2a00'));
    assert.notEqual(accentOf('#ff2a00'), accentOf(null));
    assert.deepEqual(changes(calls), ['PUT /api/appearance {"accent":"lighting"}']);
    assert.match(await statusOf(page, 'Accent colour'), /Now from your lighting: #ff2a00\.$/);
    // Where each part came from says it.
    assert.equal(await page.evaluate(async () => (await import('/js/theme/appearance.js')).resolved.value?.from.accent), 'your lighting');
    // Another effect: the service's live update brings its colour.
    const live = (/** @type {Record<string, unknown>} */ change) => page.evaluate((a) => /** @type {any} */ (window).t.emit('live-appearance', { appearance: a }), { ...structuredClone(state.appearance), ...change });
    await live({ lighting: '#0044ff' });
    await until(page, (c) => document.documentElement.style.getPropertyValue('--accent') === c, accentOf('#0044ff'));
    // A rainbow has no main colour: the theme's own accent.
    await live({ lighting: null });
    await until(page, (c) => document.documentElement.style.getPropertyValue('--accent') === c, accentOf(null));
    assert.match(await statusOf(page, 'Accent colour'), /Your lighting has no main colour now, so the theme’s accent shows\.$/);
    // Candela Dark with no colour from the lighting is drawn by the sheet alone.
    await live({ dark: 'candela-dark', lighting: null });
    await until(page, () => document.documentElement.style.getPropertyValue('--accent') === '');
    await live({ dark: 'candela-dark', lighting: '#3bff00' });
    await until(page, (c) => document.documentElement.style.getPropertyValue('--accent') === c, accentOf('#3bff00', 'candela-dark'));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('back from the background or a lost connection: the look and a theme changed elsewhere meanwhile show at once', async () => {
    const { api, state } = service({ appearance: { light: 'github-light', dark: 'dracula' } });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    const canvas = (/** @type {string} */ c) => until(page, (x) => document.documentElement.style.getPropertyValue('--canvas') === x, c);
    await canvas(resolve(byId('github-light')).roles.canvas);
    // Elsewhere, while this page heard nothing: dark, and Dracula changed.
    state.appearance.mode = 'dark';
    const changed = { ...byId('dracula'), colors: { ...byId('dracula').colors, 'editor.background': '#102030' } };
    api['/api/themes/dracula'] = changed;
    state.themes = state.themes.map((x) => (x.id === 'dracula' ? changed : x));
    state.gen++;
    // The shell reads the profiles again then too.
    api['/api/profiles'] = { active: 'Default', selected: 'Default', profiles: ['Default'] };
    await page.evaluate(() => /** @type {any} */ (window).t.emit('reconnected'));
    await canvas(resolve(changed).roles.canvas);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Lighting from the theme is saved; the theme signal gives the chart colours, and the LED colours once asked for', async () => {
    const { api, state } = service({ appearance: { mode: 'dark' } });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    await page.getByRole('switch', { name: 'Colours for lighting' }).check();
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('cd-appearance-settings cd-switch[label="Colours for lighting"] input'))?.checked === true);
    assert.deepEqual(changes(calls), ['PUT /api/appearance {"lighting_from_theme":true}']);
    assert.equal(state.appearance.lighting_from_theme, true);

    const read = () => page.evaluate(async () => {
      const { theme } = await import('/js/theme/appearance.js');
      return theme.value;
    });
    const dark = resolve(byId('candela-dark'));
    const series = (/** @type {Record<string, string>} */ roles) => Array.from({ length: 8 }, (_, i) => roles[`series-${i + 1}`]);
    // Candela Dark, drawn by the sheet: its chart colours, no LED colours until asked for.
    assert.deepEqual(await read(), { id: 'candela-dark', kind: 'dark', dark: true, lighting: null, series: series(dark.roles) });
    await page.evaluate(async () => (await import('/js/theme/appearance.js')).wantThemeLighting());
    await until(page, () => /** @type {any} */ (window).t.look.theme.value?.lighting != null);
    assert.deepEqual((await read())?.lighting, dark.lighting);
    assert.ok(dark.lighting.length >= 3 && dark.lighting.every((c) => /^#[0-9a-f]{6}$/.test(c)), JSON.stringify(dark.lighting));
    // Another theme: its own, at once.
    await page.locator(`${card('dracula')} .ap-theme-pick`).click();
    const dracula = resolve(byId('dracula'));
    await until(page, (c) => /** @type {any} */ (window).t.look.theme.value?.series[0] === c, dracula.roles['series-1']);
    assert.deepEqual(await read(), { id: 'dracula', kind: 'dark', dark: true, lighting: dracula.lighting, series: series(dracula.roles) });
    assert.deepEqual(problems, []);
    await context.close();
  });
});

describe('The theme at start, with the files from the build’s address', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  // Only the theme's start, so nothing else loads the engine; its modules come from
  // the build's address, as the service serves its compiled-in files (docs/develop/api/README.md,
  // "Website files").
  const boot = `import { api, emit, store } from '../../js/core.js';
import * as look from '../../js/theme/appearance.js';
window.t = { emit, look };
look.startAppearance();
const s = await api.get('/api/status');
store.status = s;
emit('status', s);
`;
  before(async () => { h = await start({ boot: '/test/browser/theme-start.js', files: { '/test/browser/theme-start.js': boot }, build: '0123456789abcdef' }); });
  after(() => h?.close());

  test('the same settings, theme and build: the look the browser kept stays, without the engine; a changed theme is worked out again', async () => {
    const { api, state } = service({ appearance: { mode: 'dark', dark: 'dracula' } });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    /** The theme on show, and whether the engine loaded. */
    const now = () => page.evaluate(() => {
      const { look } = /** @type {any} */ (window).t;
      const t = look.theme.value;
      return {
        theme: t && { id: t.id, dark: t.dark, lighting: t.lighting },
        resolved: !!look.resolved.value,
        engine: performance.getEntriesByType('resource').some((e) => e.name.endsWith('/js/theme/engine.js')),
        canvas: document.documentElement.style.getPropertyValue('--canvas'),
      };
    });
    /** Until the theme on show is `id` and its CSS state is known: the start is done. @param {string} id */
    const shown = (id) => until(page, (i) => {
      const { look } = /** @type {any} */ (window).t ?? {};
      return look?.theme.value?.id === i && look.themeCss.value !== null;
    }, id);
    const dracula = resolve(byId('dracula'));

    // The first start works the look out with the engine, and the browser keeps it.
    await page.goto(`${h.url}/`);
    await shown('dracula');
    assert.deepEqual(await now(), { theme: { id: 'dracula', dark: true, lighting: dracula.lighting }, resolved: true, engine: true, canvas: dracula.roles.canvas });
    await until(page, () => !!JSON.parse(localStorage.getItem('candela.look') || 'null')?.dark?.stamp);

    // The next start: the same look, without the engine, until the LED colours are asked for.
    await page.reload();
    await shown('dracula');
    assert.deepEqual(await now(), { theme: { id: 'dracula', dark: true, lighting: null }, resolved: false, engine: false, canvas: dracula.roles.canvas });
    await page.evaluate(() => /** @type {any} */ (window).t.look.wantThemeLighting());
    await until(page, () => /** @type {any} */ (window).t.look.theme.value?.lighting != null);
    assert.deepEqual((await now()).theme, { id: 'dracula', dark: true, lighting: dracula.lighting });

    // The theme changes on the service: worked out again, and shown.
    const changed = { ...byId('dracula'), colors: { ...byId('dracula').colors, 'editor.background': '#102030' } };
    api['/api/themes/dracula'] = changed;
    state.themes = state.themes.map((x) => (x.id === 'dracula' ? changed : x));
    state.gen++;
    await page.evaluate((gen) => /** @type {any} */ (window).t.emit('live-themes', { gen }), state.gen);
    const canvas = resolve(changed).roles.canvas;
    assert.notEqual(canvas, dracula.roles.canvas);
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvas);
    // And the next start keeps that one.
    await until(page, (c) => JSON.parse(localStorage.getItem('candela.look') || 'null')?.dark?.roles?.canvas === c, canvas);
    await page.reload();
    await shown('dracula');
    assert.deepEqual(await now(), { theme: { id: 'dracula', dark: true, lighting: null }, resolved: false, engine: false, canvas });

    // Other settings: worked out again.
    state.appearance.accent = 'graphite';
    await page.reload();
    const graphite = resolve(changed, { accent: 'graphite' }).roles.accent;
    assert.notEqual(graphite, resolve(changed).roles.accent);
    await until(page, (c) => document.documentElement.style.getPropertyValue('--accent') === c, graphite);
    await shown('dracula');
    assert.equal((await now()).engine, true);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
