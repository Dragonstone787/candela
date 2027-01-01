// The Modules page in a browser (pages/modules.js, module-custom.js;
// docs/develop/website-frame.md, "The Modules page"): "This PC" as equal cells (what waits for the
// user first, then in use, each once; what is on with nothing connected behind one line),
// the features with their switches, and one grid of equal brand tiles, all or one
// kind of hardware's; the sheets of a brand and a module at their own addresses,
// the old addresses, an editor's part of the address going with it; turning a
// module on and off, one in use asked first; the page's states; the keyboard, the
// context menus; another PC; a phone's width.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { firstWait, reply, skipReason, start, unnamedControls, until } from './harness.js';

const skip = await skipReason();

/** In place of js/main.js: the router, the shell's frame and the Modules page. */
const BOOT = '/test/browser/modules-boot.js';
const FILES = {
  [BOOT]: `import { api, emit, route, store } from '../../js/core.js';
import '../../js/shell/app.js';
import '../../js/pages/modules.js';
const s = await api.get('/api/status');
store.status = s;
emit('status', s);
window.addEventListener('hashchange', () => route());
route(false);
document.documentElement.dataset.booted = 'true';
`,
};

/** A module as `GET /api/modules` lists it (docs/develop/api/modules.md, Modules). @param {Record<string, any>} m */
const mod = (m) => ({
  vendor: 'Maker', about: `${m.name}: what it does.`, category: 'LED strips and controllers', adds: [], devices: [], connected: [], found: 0,
  installed: false, built_in: true, components: [], rules: [], switches: [], ...m,
});
/** Ten models, so their list has a search. */
const KEYBOARDS = Array.from({ length: 10 }, (_, i) => ({ name: `Q${i + 1}`, vendor: 'Keychron', vid: '3434', pid: `01${i}0`, tested: i === 5, found: false }));

/** Every kind the service knows, a brand with two modules, one of two brands, and a kind the page doesn't know. */
const MODULES = [
  mod({ id: 'lianli_wireless', name: 'Lian Li Wireless', vendor: 'Lian Li', kind: 'lighting', installed: true, adds: ['channels', 'components', 'rules'],
    devices: [{ name: 'SL-INF Wireless', vendor: 'Lian Li', vid: '0416', pid: '8040', tested: true, found: true, rule_like: true }, { name: 'TL Wireless', vendor: 'Lian Li', vid: '0416', pid: '8041', tested: false }],
    connected: [{ id: 'hid:hub', name: 'SL-INF Wireless', kind: 'controller' }] }),
  mod({ id: 'lianli_aio', name: 'Lian Li AIO', vendor: 'Lian Li', kind: 'lighting', installed: true, devices: [{ name: 'Galahad II', vendor: 'Lian Li', vid: '0416', pid: '7391', tested: false, found: true }], found: 1 }),
  mod({ id: 'corsair_lcd', name: 'Corsair LCD', vendor: 'Corsair', kind: 'screen', category: 'Screens', devices: [{ name: 'iCUE H150i LCD', vendor: 'Corsair', vid: '1b1c', pid: '0c39', tested: false, found: true }], found: 1 }),
  mod({ id: 'corsair_psu', name: 'Corsair power supplies', vendor: 'Corsair', kind: 'readings', category: 'Sensors' }),
  mod({ id: 'keychron_qmk', name: 'Keychron (QMK and VIA)', vendor: 'Keychron', kind: 'lighting', category: 'Keyboards and mice', devices: KEYBOARDS }),
  mod({ id: 'roccat', name: 'ROCCAT and Turtle Beach keyboards', vendor: 'ROCCAT', kind: 'lighting', category: 'Keyboards and mice', devices: [
    { name: 'Vulcan', vendor: 'ROCCAT', vid: '1e7d', pid: '0001', tested: false }, { name: 'Vulcan II', vendor: 'Turtle Beach', vid: '10f5', pid: '0001', tested: false }] }),
  mod({ id: 'asus_gpu', name: 'ASUS graphics cards', vendor: 'ASUS', kind: 'lighting', category: 'Graphics cards', installed: true }),
  mod({ id: 'superio', name: 'Motherboard fans', vendor: 'Nuvoton', kind: 'fans', category: 'Fans and coolers' }),
  mod({ id: 'wireview', name: 'WireView Pro II', kind: 'sensor', category: 'Sensors', vendor: 'Thermal Grizzly' }),
  mod({ id: 'capture', name: 'Device capture', kind: 'tool', category: 'Tools', vendor: 'Candela', installed: true }),
  mod({ id: 'hologram', name: 'Zyx Hologram projector', kind: 'hologram', category: 'Holograms', vendor: 'Zyx' }),
  mod({ id: 'war_thunder', name: 'War Thunder', kind: 'game', category: 'Games', vendor: 'Gaijin Entertainment', installed: true }),
  mod({ id: 'wavelink', name: 'Wave Link', kind: 'mic_effect', category: 'Audio', vendor: 'Elgato', found: 1 }),
];
/** The hardware found on this PC: one whose module is off, one that needs experimental drivers, one in use. */
const FOUND = [
  { name: 'SL-INF Wireless', vendor: 'Lian Li', module: 'lianli_wireless', module_name: 'Lian Li Wireless', state: 'in_use', vid: '0416', pid: '8040', tested: true, count: 1, device: { id: 'hid:hub', kind: 'controller' } },
  { name: 'iCUE H150i LCD', vendor: 'Corsair', module: 'corsair_lcd', module_name: 'Corsair LCD', state: 'not_installed', vid: '1b1c', pid: '0c39', tested: false, count: 1 },
  { name: 'Galahad II', vendor: 'Lian Li', module: 'lianli_aio', module_name: 'Lian Li AIO', state: 'experimental', vid: '0416', pid: '7391', tested: false, count: 1 },
];
const COMPONENTS = [
  { id: 'my-fan', name: 'My fan', vendor: 'Me', source: 'user', version: 2, led_count: 24, fits: ['lianli_wireless:41'], fits_text: 'SL-INF Wireless' },
  { id: 'got-fan', name: 'Shared fan', vendor: 'Someone', source: 'user', version: 1, led_count: 1, fits: ['lianli_wireless:42'], fits_text: 'TL Wireless' },
  { id: 'own-fan', name: 'UNI FAN SL-INF', vendor: 'Lian Li', source: 'built_in', version: 1, led_count: 44, fits: ['lianli_wireless:43'], fits_text: '' },
  { id: 'other', name: 'Corsair thing', vendor: 'Corsair', source: 'user', version: 1, led_count: 8, fits: ['corsair_rgb'], fits_text: '' },
];
const RULES = [{ id: 'rev3', name: 'Wireless (rev. 3)', vendor: 'Lian Li', usb: '0416:8055', like: '0416:8040', like_name: 'SL-INF Wireless', module: 'lianli_wireless', rule: {} }];
/** A rule file the service refuses (it names a device a rule may not name): listed with its note, to be deleted. */
const REFUSED_NOTE = 'device rule "old.json": like 0416:8041: its driver runs fans, a pump or power; a rule can\'t open another device with it';
const REFUSED = [{ id: 'old', name: 'Old wireless (rev. 1)', vendor: 'Lian Li', usb: '0416:8056', like: '0416:8041', like_name: 'TL Wireless', module: 'lianli_wireless', rule: {}, reason: REFUSED_NOTE.slice('device rule "old.json": '.length), note: REFUSED_NOTE }];

/** What `GET /api/modules` says. @param {Record<string, any>} [o] */
const view = (o = {}) => ({ modules: MODULES, found: FOUND, search: true, decided: true, experimental_drivers: false, ...o });

/** The service the page asks. @param {Record<string, any>} [more] */
const api = (more = {}) => ({
  '/api/status': { this_pc: true, version: '0.1.19', platform: 'windows' },
  '/api/settings': { experimental_drivers: false },
  '/api/update': { state: 'idle', current: '0.1.19', repo: 'owner/candela' },
  'GET /api/modules': view(),
  '/api/components': { components: COMPONENTS, notes: ['broken.json: line 3: a comma is missing'] },
  // The component editor checks what it holds once it has been open a moment.
  'POST /api/components/check': { ok: true, preview: { led_count: 0, positions: [], names: [] } },
  '/api/makers': { makers: [], listed: [] },
  '/api/device-rules': { rules: RULES, refused: REFUSED, notes: [REFUSED_NOTE] },
  '/api/supported': [{ type: 'sensor', name: 'HWiNFO', vendor: 'REALiX' }],
  '/api/devices': [],
  '/api/profiles': { active: 'Default', selected: 'Default', profiles: ['Default'] },
  '/api/capture/status': { installed: true },
  ...more,
});

/** @typedef {import('playwright-core').Page} Page */
/** This PC's cells: name, state in words, what their button says. @param {Page} page */
const cells = (page) => page.locator('[data-part="this-pc"] .mb-here').evaluateAll((l) => l.map((c) => [
  c.querySelector('.mb-name')?.textContent?.trim(), c.querySelector('.mb-state')?.textContent?.trim(), c.querySelector('.mb-act')?.textContent?.trim(),
].join(' | ')));
/** The brand tiles, by name. @param {Page} page */
const brands = (page) => page.locator('.mb-tile .mb-brand').allInnerTexts();
const SHEET = 'cd-sheet.mb-sheet [role="dialog"], cd-sheet.mb-sheet aside, cd-sheet.mb-sheet .kit-sheet';
/** The sheet's heading, '' while it is closed. @param {Page} page */
const sheetName = (page) => page.evaluate((s) => {
  const el = document.querySelector(s);
  return el && el.getClientRects().length ? el.querySelector('h2')?.textContent?.trim() ?? '' : '';
}, SHEET);
/** @param {Page} page @param {string} name */
const sheetSays = (page, name) => until(page, ([s, n]) => {
  const el = document.querySelector(s);
  return (el && el.getClientRects().length ? el.querySelector('h2')?.textContent?.trim() ?? '' : '') === n;
}, [SHEET, name]);
/** Waits (here, not in the page) until `fn` is true. @param {() => boolean} fn @param {string} what */
async function soon(fn, what) {
  for (let i = 0; i < 100 && !fn(); i++) await new Promise((ok) => { setTimeout(ok, 50); });
  assert.ok(fn(), what);
}

describe('Modules page', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT, files: FILES }); });
  after(async () => { await h?.close(); });

  /** The page at an address, its modules read. @param {string} hash @param {{ width?: number, height?: number, touch?: boolean, api?: Record<string, any>, wait?: string }} [o] */
  async function open(hash, { width = 1440, height = 900, touch, api: more, wait = '.mb-tile' } = {}) {
    const p = await h.page({ width, height, touch, api: api(more) });
    await firstWait(p.page, async () => {
      await p.page.goto(`${h.url}/${hash}`);
      await p.page.locator(wait).first().waitFor({ timeout: 8000 });
    });
    return { ...p, asked: (/** @type {string} */ path) => p.calls.filter((c) => c.path === path).length };
  }

  test('This PC: what waits first, then in use, each once, and what is on with nothing connected behind one line; the features; the brands with something here first; equal sizes', async () => {
    const { page, problems, context } = await open('#/modules');
    assert.deepEqual(await cells(page), [
      'iCUE H150i LCD | Off | Turn on', 'Galahad II | Not tested | Set up', 'SL-INF Wireless | In use | Open',
    ]);
    const more = page.getByRole('button', { name: '1 more module is on, with nothing connected' });
    assert.equal(await more.getAttribute('aria-expanded'), 'false');
    await more.click();
    assert.equal((await cells(page)).at(-1), 'ASUS graphics cards | On, nothing connected | Turn off');
    assert.equal(await more.getAttribute('aria-expanded'), 'true');
    // The features: by kind, then by name; a switch each, Open while they are on.
    const features = page.locator('[data-part="features"] .mb-here');
    assert.deepEqual(await features.evaluateAll((l) => l.map((c) => [c.querySelector('.mb-name')?.textContent?.trim(), c.querySelector('.mb-state, .mb-sub')?.textContent?.trim(),
      /** @type {HTMLInputElement | null} */ (c.querySelector('input'))?.checked, !!c.querySelector('.mb-act a')].join(' | '))),
    ['War Thunder | Games | true | true', 'Wave Link | Found, off | false | false', 'Device capture | Tools | true | true', 'Zyx Hologram projector | Holograms | false | false']);
    assert.deepEqual(await brands(page), ['Corsair', 'Elgato', 'Lian Li', 'ASUS', 'Govee', 'Keychron', 'LIFX', 'Nanoleaf', 'Philips Hue', 'ROCCAT', 'Thermal Grizzly', 'Turtle Beach', 'Twinkly', 'WiZ', 'WLED', 'Yeelight', 'Zyx', 'Any brand']);
    const tile = page.locator('.mb-tile[data-brand="lian-li"]');
    assert.equal(await tile.locator('.mb-on').innerText(), '2 on');
    assert.equal(await page.locator('.mb-tile[data-brand="corsair"] .mb-on').innerText(), 'Found, off');
    assert.equal(await page.locator('.mb-tile[data-brand="keychron"] .mb-on').count(), 0, 'nothing to say of a brand that is off');
    assert.equal(await tile.locator('.mb-num').innerText(), '3 devices');
    assert.match(String(await page.locator('.mb-tile[data-brand="corsair"]').getAttribute('aria-label')), /^Corsair, 0 of 2 on, 1 device, .*Something found is off$/);
    // One size for the cells, one for the tiles.
    for (const what of ['.mb-here', '.mb-tile']) {
      const sizes = await page.locator(what).evaluateAll((l) => [...new Set(l.map((e) => { const r = e.getBoundingClientRect(); return `${Math.round(r.width)}x${Math.round(r.height)}`; }))]);
      assert.equal(sizes.length, 1, `${what}: ${sizes}`);
    }
    // No name is cut to make room for its button.
    assert.deepEqual(await page.locator('.mb-here .mb-name').evaluateAll((l) => l.filter((e) => e.scrollWidth > e.clientWidth).map((e) => e.textContent)), []);
    // Where each action leads.
    const href = (/** @type {string} */ id) => page.locator(`.mb-here[data-module="${id}"] .mb-act a`).getAttribute('href');
    assert.equal(await href('lianli_wireless'), '#/devices/hid%3Ahub');
    assert.equal(await href('lianli_aio'), '#/modules/experimental');
    assert.equal(await href('capture'), '#/modules/extensions/capture');
    assert.equal(await href('war_thunder'), '#/games/wt');
    assert.equal(await page.locator('.btn.primary, .kit-btn.primary').count(), 0, 'nothing here is the one thing to do');
    // The brands of one kind of hardware, and all again.
    const kind = page.getByLabel('Kind of hardware');
    assert.deepEqual(await kind.locator('option').allInnerTexts(), ['All kinds', 'Fans and coolers', 'LED strips and controllers', 'Graphics cards', 'Screens', 'Keyboards and mice', 'Sensors']);
    await kind.selectOption('Keyboards and mice');
    await until(page, () => document.querySelectorAll('.mb-tile').length === 3);
    assert.deepEqual(await brands(page), ['Keychron', 'ROCCAT', 'Turtle Beach']);
    await kind.selectOption('');
    await until(page, () => document.querySelectorAll('.mb-tile').length > 3);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a brand’s sheet with its modules and switches, a module’s from it and back; closing gives the focus back; Back and reload', async () => {
    const { page, problems, context } = await open('#/modules');
    const tile = page.locator('.mb-tile[data-brand="lian-li"]');
    await tile.focus();
    await page.keyboard.press('Enter');
    await sheetSays(page, 'Lian Li');
    assert.equal(await page.evaluate(() => location.hash), '#/modules/brand/lian-li');
    const rows = page.locator('.mb-mod');
    assert.deepEqual(await rows.locator('.mb-name').allInnerTexts(), ['AIO', 'Wireless']);
    assert.deepEqual(await rows.locator('.mb-sub').allInnerTexts(), ['Not tested', 'In use']);
    assert.equal(await rows.getByRole('switch', { checked: true }).count(), 2);
    // The tile that is open stays in view.
    const inView = () => tile.evaluate((e) => { const r = e.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight && e.classList.contains('is-open'); });
    assert.equal(await inView(), true);

    await rows.nth(1).locator('.mb-name').click();
    await sheetSays(page, 'Lian Li Wireless');
    assert.equal(await page.evaluate(() => location.hash), '#/modules/lianli_wireless');
    assert.equal(await page.locator('.mbs-back').innerText(), 'Lian Li');
    await page.locator('.mbs-back').click();
    await sheetSays(page, 'Lian Li');
    await rows.nth(1).locator('.mb-name').click();
    await sheetSays(page, 'Lian Li Wireless');
    await page.reload();
    await sheetSays(page, 'Lian Li Wireless');
    // One Back closes it, however many sheets it showed.
    await page.goBack();
    await until(page, () => location.hash === '#/modules');
    await sheetSays(page, '');

    await tile.focus();
    await page.keyboard.press('Enter');
    await sheetSays(page, 'Lian Li');
    await page.locator('.mb-sheet').getByRole('button', { name: 'Close' }).click();
    await until(page, () => location.hash === '#/modules' && document.activeElement?.getAttribute('data-brand') === 'lian-li');
    // A brand with one module opens that at once, without a way back to the brand.
    assert.equal(await page.locator('.mb-tile[data-brand="keychron"]').getAttribute('href'), '#/modules/keychron_qmk');
    // A module of two brands: under each, by that brand's devices.
    for (const b of ['roccat', 'turtle-beach']) assert.equal(await page.locator(`.mb-tile[data-brand="${b}"] .mb-num`).innerText(), '1 device');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('each kind of hardware has its own picture: a game controller a gamepad, not the mouse mat', async () => {
    const pad = mod({ id: 'pads', name: 'Zyx controllers', vendor: 'Zyx', kind: 'input', category: 'Game controllers' });
    const { page, problems, context } = await open('#/modules/brand/zyx', { api: { 'GET /api/modules': view({ modules: [...MODULES, pad] }) } });
    await sheetSays(page, 'Zyx');
    const glyphs = await page.locator('.mb-mod').evaluateAll((l) => Object.fromEntries(l.map((r) => [r.querySelector('.mb-name')?.textContent?.trim(), r.querySelector('.mb-glyph use')?.getAttribute('href')])));
    assert.equal(glyphs.Controllers ?? glyphs['Zyx controllers'], '#i-k-gamepad', JSON.stringify(glyphs));
    assert.equal(await page.evaluate(() => !!document.querySelector('symbol#i-k-gamepad')), true);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a tile low on the page stays in view when its sheet narrows the grid', async () => {
    const { page, problems, context } = await open('#/modules', { width: 1100, height: 620 });
    const tile = page.locator('.mb-tile[data-brand="any-brand"]');
    await tile.scrollIntoViewIfNeeded();
    await tile.click();
    await sheetSays(page, 'Motherboard fans');
    await until(page, () => {
      const r = document.querySelector('.mb-tile[data-brand="any-brand"]')?.getBoundingClientRect();
      return r && r.top >= 0 && r.bottom <= innerHeight;
    });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a module’s sheet: its devices here, custom hardware with the notes, supported devices tested and not tested; what Add offers', async () => {
    const { page, problems, context } = await open('#/modules/lianli_wireless', { wait: '[data-part="custom"]' });
    const here = page.locator('.mb-sheet [data-part="here"]');
    assert.match(await here.innerText(), /SL-INF Wireless\s+In use/);
    assert.equal(await here.getByRole('link', { name: /Fans and strips/ }).getAttribute('href'), '#/devices/hid%3Ahub/layout');
    const custom = page.locator('[data-part="custom"]');
    const text = await custom.innerText();
    assert.match(text, /broken\.json: line 3: a comma is missing/, 'what the service says of a broken file');
    assert.match(text, /My fan\s+Yours · 24 LEDs · version 2 · SL-INF Wireless/);
    assert.match(text, /Shared fan\s+Yours · 1 LED · TL Wireless/);
    assert.match(text, /Wireless \(rev\. 3\)\s+Yours · 0416:8055 · like SL-INF Wireless/);
    // A refused rule file: its note, and a row that can only be deleted.
    assert.match(text, /old\.json": like 0416:8041: its driver runs fans/);
    assert.match(text, /Old wireless \(rev\. 1\)\s+Yours · not used · 0416:8056 · like TL Wireless/);
    assert.doesNotMatch(text, /Corsair thing/);
    assert.doesNotMatch(text, /UNI FAN SL-INF/);
    await custom.locator('summary').click();
    await custom.getByText('UNI FAN SL-INF').waitFor();
    // Edit for yours; Candela's own are copied or shared from their menu.
    assert.deepEqual(await custom.getByRole('button', { name: /^Edit / }).evaluateAll((l) => l.map((b) => b.getAttribute('aria-label'))), ['Edit My fan', 'Edit Shared fan', 'Edit Wireless (rev. 3)']);
    const devices = page.locator('.mb-sheet [data-part="devices"]');
    assert.deepEqual(await devices.locator('[data-group] h4').allInnerTexts(), ['Tested', 'Not tested', 'Through device rules']);
    assert.match(await devices.innerText(), /TL Wireless\s+0416:8041/);
    assert.equal(await devices.getByRole('link', { name: 'Experimental drivers' }).getAttribute('href'), '#/modules/experimental');
    assert.equal(await devices.getByRole('searchbox').count(), 0, 'three devices need no search');

    await custom.getByRole('button', { name: 'Add custom hardware' }).click();
    const menu = page.locator('[role="menu"]:popover-open');
    assert.deepEqual((await menu.locator('[role="menuitem"]').allInnerTexts()).map((s) => s.trim()),
      ['New fan type', 'New one-ring fan', 'New strip', 'New device rule', 'Import a file…']);
    await page.keyboard.press('Escape');
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a rule file like no device Candela knows: listed once on the page with its note, Delete in its menu', async () => {
    const note = 'device rule "gone.json": like 1b1c:ffff: not a device Candela supports';
    const gone = { id: 'gone', name: 'Gone hub', vendor: 'Corsair', usb: '1b1c:fff0', like: '1b1c:ffff', like_name: null, module: null, rule: {}, reason: note.slice('device rule "gone.json": '.length), note };
    const rules = { rules: RULES, refused: [...REFUSED, gone], notes: [REFUSED_NOTE, note] };
    const { page, problems, context } = await open('#/modules', { api: { '/api/device-rules': rules } });
    const part = page.locator('[data-part="lost-rules"]');
    await part.waitFor();
    assert.equal(await part.count(), 1);
    const text = await part.innerText();
    assert.match(text, /^Device rules/);
    assert.match(text, /gone\.json": like 1b1c:ffff: not a device Candela supports/);
    assert.match(text, /Gone hub\s+Yours · not used · 1b1c:fff0 · like 1b1c:ffff/);
    assert.doesNotMatch(text, /Old wireless/, 'a file of a module stays in that module');
    await part.getByRole('button', { name: 'More for Gone hub' }).click();
    const menu = page.locator('[role="menu"]:popover-open');
    assert.deepEqual((await menu.locator('[role="menuitem"]').allInnerTexts()).map((x) => x.trim()), ['Delete']);
    await page.keyboard.press('Escape');
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a long list of devices has a search', async () => {
    const { page, problems, context } = await open('#/modules/keychron_qmk', { wait: '[data-part="devices"]' });
    const devices = page.locator('.mb-sheet [data-part="devices"]');
    assert.equal(await devices.locator('.mbs-dev').count(), 10);
    await devices.getByRole('searchbox', { name: 'Find a device of Keychron (QMK and VIA)' }).fill('q6');
    await until(page, () => document.querySelectorAll('.mbs-dev').length === 1);
    assert.deepEqual(await devices.locator('h4').allInnerTexts(), ['Tested']);
    await devices.getByRole('searchbox').fill('0190');
    await until(page, () => document.querySelector('.mbs-dev')?.textContent === 'Q10');
    await devices.getByRole('searchbox').fill('nothing');
    await devices.getByText('None matches').waitFor();
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the search: brands, modules and hardware with a verdict; what nothing here knows', async () => {
    const { page, problems, context } = await open('#/modules');
    const box = page.getByRole('searchbox', { name: 'Find a device, brand, module or USB id' });
    const results = page.locator('[data-part="results"]');
    const rows = () => results.locator('.mb-result').evaluateAll((l) => l.map((r) => [r.querySelector('.mb-name')?.textContent?.trim(), r.querySelector('.mb-r-kind')?.textContent?.trim(), ...[...r.querySelectorAll('.mb-state')].map((s) => s.textContent?.trim())].join(' | ')));
    await box.fill('lian li');
    await results.waitFor();
    assert.deepEqual(await rows(), [
      'Lian Li | Brand', 'Lian Li Wireless | Module | In use', 'Lian Li AIO | Module | On',
      'Lian Li SL-INF Wireless | Device | On this PC | Supported', 'Lian Li Galahad II | Device | On this PC | Possibly supported',
      'Lian Li TL Wireless | Device | Possibly supported', 'Lian Li Wireless (rev. 3) | Device | Possibly supported',
    ]);
    await box.fill('hwinfo');
    await until(page, () => /REALiX HWiNFO/.test(document.querySelector('[data-part="results"]')?.textContent || ''));
    // An unknown model of a maker a module speaks to: a device rule may open it.
    await box.fill('0416:9999');
    await until(page, () => /Possibly supported/.test(document.querySelector('[data-part="results"]')?.textContent || ''));
    assert.equal(await results.getByRole('link', { name: 'Make a device rule' }).first().getAttribute('href'), '#/modules/lianli_wireless/rule/0416%3A9999');
    await box.fill('1234:abcd');
    await until(page, () => /1234:abcd/.test(document.querySelector('[data-part="results"]')?.textContent || ''));
    assert.deepEqual(await rows(), ['1234:abcd | USB id | Unknown']);
    // A device found opens its module; the page comes back with the search cleared.
    await box.fill('Q6');
    await results.getByRole('link', { name: 'Keychron Q6' }).click();
    await sheetSays(page, 'Keychron (QMK and VIA)');
    assert.equal(await page.locator('.mb-sheet [data-part="devices"] input').inputValue(), 'Q6', 'the list starts at it');
    await box.fill('');
    await page.locator('[data-part="this-pc"]').waitFor();
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('turning on: from the cell, said with what it found; turning off: at once with nothing in use, asked first with a device', async () => {
    let state = view();
    const set = (/** @type {string} */ id) => (/** @type {{ body: any }} */ { body }) => {
      state = view({
        modules: state.modules.map((m) => (m.id === id ? { ...m, installed: body.installed, connected: id === 'corsair_lcd' && body.installed ? [{ id: 'lcd:1', name: 'iCUE H150i LCD', kind: 'lcd' }] : [] } : m)),
        found: state.found.map((f) => (f.module === id ? { ...f, state: body.installed ? 'in_use' : 'not_installed', device: body.installed ? { id: 'lcd:1', kind: 'lcd' } : undefined } : f)),
      });
      return { module: state.modules.find((m) => m.id === id), notes: [] };
    };
    const { page, problems, context, calls } = await open('#/modules', { api: {
      'GET /api/modules': () => state, 'PUT /api/modules/corsair_lcd': set('corsair_lcd'), 'PUT /api/modules/asus_gpu': set('asus_gpu'), 'PUT /api/modules/lianli_wireless': set('lianli_wireless'),
    } });
    const puts = () => calls.filter((c) => c.method === 'PUT').map((c) => `${c.path.split('/').at(-1)} ${c.body.installed}`);
    await page.getByRole('button', { name: 'Turn on iCUE H150i LCD' }).or(page.getByRole('button', { name: 'Turn on Corsair LCD' })).click();
    await page.locator('cd-toast', { hasText: 'Corsair LCD is on: iCUE H150i LCD found' }).waitFor();
    await until(page, () => document.querySelector('.mb-here[data-module="corsair_lcd"]')?.getAttribute('data-state') === 'in_use');
    assert.equal(await page.locator('.mb-here[data-module="corsair_lcd"] .mb-act a').getAttribute('href'), '#/devices/lcd%3A1/screen');
    assert.equal(await page.evaluate(() => document.activeElement?.closest('.mb-here')?.getAttribute('data-module')), 'corsair_lcd', 'the focus stays with the cell');
    // On with nothing connected: off at once.
    await page.locator('.mb-more').click();
    await page.getByRole('button', { name: 'Turn off ASUS graphics cards' }).click();
    await until(page, () => !document.querySelector('.mb-here[data-module="asus_gpu"]'));
    assert.deepEqual(puts(), ['corsair_lcd true', 'asus_gpu false']);
    // In use: asked first, with what its devices go back to. Escape keeps it on.
    await page.goto(`${h.url}/#/modules/lianli_wireless`);
    await sheetSays(page, 'Lian Li Wireless');
    const sw = page.locator('.mbs-top').getByRole('switch', { name: 'Lian Li Wireless' });
    await sw.click();
    const dialog = page.locator('dialog[open]');
    await dialog.waitFor();
    assert.match(await dialog.innerText(), /Turn off Lian Li Wireless\?/);
    assert.match(await dialog.innerText(), /SL-INF Wireless goes back to its own lighting/);
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog[open]'));
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('.mbs-top [role="switch"]'))?.checked === true);
    assert.equal(puts().length, 2);
    await sw.click();
    await dialog.getByRole('button', { name: 'Turn off' }).click();
    await page.locator('cd-toast', { hasText: 'Lian Li Wireless is off' }).waitFor();
    assert.equal(puts().at(-1), 'lianli_wireless false');
    await until(page, () => /Off/.test(document.querySelector('.mbs-top')?.textContent || ''));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the memory sticks’ families: drawn while the module is on, each asked first with its warning, Cancel first, one that needs another waits', async () => {
    const family = (/** @type {string} */ key, /** @type {string} */ label, needs = '') => ({ key, label, devices: `${label} kits`, warning: `${label}: a wrong write can stop the PC from booting.`, ...(needs ? { needs } : {}), on: false });
    const switches = [family('ene_ddr4', 'ENE DDR4 sticks'), family('ene_ddr4_move', 'Give ENE DDR4 sticks their own addresses', 'ene_ddr4'), family('future', 'Future sticks')];
    let on = /** @type {Record<string, boolean>} */ ({});
    const memory = (/** @type {boolean} */ installed) => mod({ id: 'dram_lighting', name: 'RGB memory sticks', vendor: 'G.Skill', category: 'Memory', installed, switches: switches.map((x) => ({ ...x, on: !!on[x.key] })) });
    let installed = false;
    const state = () => view({ modules: [...MODULES, memory(installed)] });
    const { page, problems, context, calls } = await open('#/modules/dram_lighting', { wait: '.mbs-top', api: {
      'GET /api/modules': state,
      'PATCH /api/settings': (/** @type {{ body: any }} */ { body }) => { on = { ...on, ...body.smbus.dram_lighting }; return {}; },
    } });
    assert.equal(await page.locator('[data-part="switches"]').count(), 0, 'nothing while the module is off');
    installed = true;
    await page.reload();
    const part = page.locator('[data-part="switches"]');
    await part.waitFor();
    assert.equal(await part.locator('[data-role="none-on"]').innerText(), 'No family is turned on yet');
    const sw = (/** @type {string} */ key) => part.locator(`[data-switch="${key}"] [role="switch"]`);
    assert.equal(await sw('ene_ddr4_move').isDisabled(), true, 'waits for the switch it needs');
    assert.equal(await part.locator('[data-switch="ene_ddr4_move"] .mb-item-sub').innerText(), 'Needs ENE DDR4 sticks');
    assert.equal(await part.locator('[data-switch="future"] .mb-item-name').innerText(), 'Future sticks', 'a family the page doesn’t know: the service’s words');
    const patches = () => calls.filter((c) => c.method === 'PATCH').map((c) => JSON.stringify(c.body));
    // Asked first, the warning in full; Cancel has the focus, and keeps it off.
    await sw('ene_ddr4').click();
    const dialog = page.locator('dialog[open]');
    await dialog.waitFor();
    assert.match(await dialog.innerText(), /Turn on ENE DDR4 sticks\?/);
    assert.match(await dialog.innerText(), /share their wires .* can stop the PC from booting/);
    await until(page, () => document.activeElement?.closest('cd-button')?.textContent?.trim() === 'Cancel' || /** @type {any} */ (document.activeElement)?.label === 'Cancel');
    await page.keyboard.press('Enter');
    await until(page, () => !document.querySelector('dialog[open]'));
    assert.equal(await sw('ene_ddr4').isChecked(), false);
    assert.deepEqual(patches(), []);
    // Turned on: saved, and the one that needed it can be turned on now.
    await sw('ene_ddr4').click();
    await dialog.getByRole('button', { name: 'Turn on' }).click();
    await page.locator('cd-toast', { hasText: 'ENE DDR4 sticks: on' }).waitFor();
    assert.deepEqual(patches(), ['{"smbus":{"dram_lighting":{"ene_ddr4":true}}}']);
    await until(page, () => !document.querySelector('[data-part="switches"] [data-role="none-on"]'));
    assert.equal(await sw('ene_ddr4').isChecked(), true);
    assert.equal(await sw('ene_ddr4_move').isDisabled(), false);
    // Off: at once, nothing asked.
    await sw('ene_ddr4').click();
    await page.locator('cd-toast', { hasText: 'ENE DDR4 sticks: off' }).waitFor();
    assert.equal(patches().at(-1), '{"smbus":{"dram_lighting":{"ene_ddr4":false}}}');
    assert.equal(await page.locator('dialog[open]').count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
    // From another PC: to see only.
    const other = await open('#/modules/dram_lighting', { wait: '[data-part="switches"]', api: { 'GET /api/modules': state, '/api/status': { this_pc: false, version: '0.1.19', platform: 'windows' } } });
    for (const x of await other.page.locator('[data-part="switches"]').getByRole('switch').all()) assert.equal(await x.isDisabled(), true);
    await other.context.close();
  });

  test('lights on the network: a tile and a search hit each, which open the dialog with their kind chosen', async () => {
    const { page, problems, context } = await open('#/modules');
    const tile = page.locator('.mb-tile[data-netlight="hue"]');
    assert.equal(await tile.getAttribute('aria-label'), 'Philips Hue: a light on the network');
    assert.equal(await page.locator('.mb-tile[data-netlight="elgato"]').count(), 0, 'a brand with a tile of its own has no second one');
    await tile.click();
    const dialog = page.locator('dialog[open]');
    await dialog.waitFor();
    assert.equal(await dialog.locator('cd-select').evaluate((e) => /** @type {any} */ (e).value), 'hue');
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog[open]'));
    await page.getByRole('searchbox', { name: 'Find a device, brand, module or USB id' }).fill('hue');
    const hit = page.locator('.mb-result', { has: page.locator('[data-netlight="govee"]') });
    assert.equal(await hit.count(), 0, 'only the kinds that match');
    const row = page.locator('.mb-result', { has: page.locator('[data-netlight="hue"]') });
    assert.match(await row.innerText(), /Philips Hue\s+Network light\s+Philips Hue: a light on the network/);
    await row.getByRole('button', { name: 'Add a light: Philips Hue' }).click();
    await dialog.waitFor();
    assert.equal(await dialog.locator('cd-select').evaluate((e) => /** @type {any} */ (e).value), 'hue');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a device a driver leaves out: one row with why, and no device rule to make', async () => {
    const leftOut = [{ vid: '1e7d', pid: '9999', module: 'roccat', name: 'Vulcan Cloth',
      why: 'nobody knows whether the mat saves every colour, or whether it works like the others, so it needs a test on a real one before Candela can light it' }];
    const { page, problems, context } = await open('#/modules', { api: { 'GET /api/modules': view({ left_out: leftOut }) } });
    const box = page.getByRole('searchbox', { name: 'Find a device, brand, module or USB id' });
    await box.fill('1e7d:9999');
    await until(page, () => /Left out/.test(document.querySelector('[data-part="results"]')?.textContent || ''));
    const rows = page.locator('[data-part="results"] .mb-result');
    assert.equal(await rows.count(), 1);
    const said = await rows.first().innerText();
    assert.ok(/^\s*ROCCAT Vulcan Cloth/.test(said) && /Left out/.test(said) && /Nobody knows whether the mat saves every colour, [\s\S]*can light it\./.test(said), said);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 844 });
      const cut = await rows.first().locator('.mb-r-info').evaluate((e) => [e.scrollWidth - e.clientWidth, e.scrollHeight - e.clientHeight, getComputedStyle(e).whiteSpace]);
      assert.deepEqual(cut, [0, 0, 'normal'], `the reason is whole at ${width} px`);
    }
    assert.equal(await page.getByRole('button', { name: 'Make a device rule' }).count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a switch the service refuses goes back, and says why', async () => {
    const { page, context } = await open('#/modules/keychron_qmk', { wait: '.mbs-top', api: { 'PUT /api/modules/keychron_qmk': () => reply(500, { error: 'the disk is full' }) } });
    const sw = page.locator('.mbs-top').getByRole('switch');
    await sw.click();
    await page.locator('cd-toast', { hasText: 'the disk is full' }).waitFor();
    assert.equal(await sw.isChecked(), false);
    await context.close();
  });

  test('the context menus: a cell’s with its device and Turn off last, a brand’s its modules', async () => {
    const { page, problems, context } = await open('#/modules');
    const menu = async (/** @type {string} */ on) => {
      await page.click(on, { button: 'right' });
      await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
      const said = await page.evaluate(() => {
        const panel = document.querySelector('cd-context-menu [role="menu"]:popover-open');
        return [panel?.getAttribute('aria-label'), ...[...(panel?.querySelectorAll('.kit-menu-item') ?? [])].map((el) => el.textContent?.trim())];
      });
      await page.keyboard.press('Escape');
      return said;
    };
    assert.deepEqual(await menu('.mb-here[data-module="lianli_wireless"] .mb-name'), ['Menu for SL-INF Wireless', 'Open SL-INF Wireless', 'About Lian Li Wireless', 'Turn off…']);
    assert.deepEqual(await menu('.mb-here[data-module="war_thunder"] .mb-name'), ['Menu for War Thunder', 'About War Thunder', 'Open War Thunder', 'Turn off']);
    assert.deepEqual(await menu('.mb-here[data-module="corsair_lcd"] .mb-name'), ['Menu for iCUE H150i LCD', 'About Corsair LCD', 'Turn on']);
    assert.deepEqual(await menu('.mb-tile[data-brand="lian-li"]'), ['Menu for Lian Li', 'AIO', 'Wireless']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the addresses that were: the tabs open the page, a module’s under one the module; an unknown one goes back to the page', async () => {
    const { page, problems, context } = await open('#/modules');
    for (const old of ['devices', 'extensions', 'sub-modules', 'installed', 'installable', 'found', 'devices/found', 'sub-modules/installed', 'extensions/all', 'library', 'library/lianli_wireless']) {
      await page.goto(`${h.url}/#/modules/${old}`);
      await until(page, () => location.hash === '#/modules');
      await page.locator('[data-part="brands"]').waitFor();
      assert.equal(await sheetName(page), '', old);
    }
    await page.goto(`${h.url}/#/modules/devices/corsair_psu`);
    await sheetSays(page, 'Corsair power supplies');
    assert.equal(await page.evaluate(() => location.hash), '#/modules/corsair_psu');
    for (const wrong of ['no_such_module', 'brand/no-such-brand']) {
      await page.goto(`${h.url}/#/modules/${wrong}`);
      await until(page, () => location.hash === '#/modules');
      await sheetSays(page, '');
    }
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('/new/<fit> and /rule/<usb id> open the editor on the module, closing it drops that part; /custom shows the custom hardware', async () => {
    const { page, problems, context } = await open('#/modules/lianli_wireless/rule/0416:8077', { wait: 'dialog[open]' });
    const dialog = page.locator('dialog[open]');
    assert.ok((await dialog.locator('input').evaluateAll((l) => l.map((i) => /** @type {HTMLInputElement} */ (i).value))).join(' ').includes('0416:8077'), 'the USB id is filled in');
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog[open]') && location.hash === '#/modules/lianli_wireless');
    assert.equal(await sheetName(page), 'Lian Li Wireless');
    await page.goto(`${h.url}/#/modules/lianli_wireless/new/41`);
    await dialog.waitFor();
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog[open]') && location.hash === '#/modules/lianli_wireless');
    // The same address opens it again.
    await page.goto(`${h.url}/#/modules/lianli_wireless/new/41`);
    await dialog.waitFor();
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/modules/lianli_wireless');
    await page.goto(`${h.url}/#/modules/lianli_wireless/custom`);
    await until(page, () => { const r = document.querySelector('[data-part="custom"]')?.getBoundingClientRect(); return r && r.top >= 0 && r.top < innerHeight; });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the component editor closed within its first moment checks nothing afterwards', async () => {
    // The page's clock stands still, so the editor is closed inside the 350 ms before it checks.
    const p = await h.page({ width: 1440, height: 900, api: api() });
    const { page, problems, context, calls } = p;
    const at = new Date('2026-12-26T12:00:00');
    await page.clock.install({ time: at });
    await page.clock.pauseAt(new Date(at.getTime() + 1000));
    await firstWait(page, async () => {
      await page.goto(`${h.url}/#/modules/lianli_wireless/new/41`);
      await page.locator('dialog[open]').waitFor({ timeout: 8000 });
    });
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog[open]') && location.hash === '#/modules/lianli_wireless');
    // Long past its moment: still nothing asked.
    await page.clock.runFor(2000);
    await page.waitForTimeout(300);
    assert.deepEqual(calls.filter((c) => c.path === '/api/components/check'), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('another maker’s software: no switch, its maker’s page, looked at again on focus; found, incomplete, and other cables', async () => {
    const cable = (/** @type {'not_installed' | 'found' | 'incomplete'} */ state) => mod({
      id: 'virtual_cable', name: 'Virtual cable (VB-CABLE)', kind: 'external', category: 'Audio', vendor: 'VB-Audio', built_in: false, installed: state !== 'not_installed', found: state === 'not_installed' ? 0 : 1,
      external: {
        state, url: 'https://vb-audio.com/Cable/', from: 'VB-Audio', gives: '', updates: '', error: null,
        cable: state === 'not_installed' ? null : { name: 'VB-CABLE', playback: { id: 'in', name: 'CABLE Input (VB-Audio Virtual Cable)' }, recording: state === 'found' ? { id: 'out', name: 'CABLE Output (VB-Audio Virtual Cable)' } : null, complete: state === 'found' },
        others: state === 'not_installed' ? [] : [{ name: 'VoiceMeeter VAIO', playback: null, recording: null, complete: false }],
      },
    });
    const sheet = '.mb-sheet .mbs';
    const none = await open('#/modules/virtual_cable', { wait: sheet, api: { 'GET /api/modules': view({ modules: [...MODULES, cable('not_installed')] }) } });
    const at = none.page.locator(sheet);
    assert.match(await at.innerText(), /Not found/);
    assert.equal(await at.getByRole('switch').count(), 0, 'Candela never installs it');
    const get = at.getByRole('link', { name: 'Get it from VB-Audio' });
    assert.deepEqual([await get.getAttribute('href'), await get.getAttribute('target'), await get.getAttribute('rel')], ['https://vb-audio.com/Cable/', '_blank', 'noopener noreferrer']);
    assert.match(await none.page.locator('.mb-here[data-module="virtual_cable"]').innerText(), /Not found/);
    const before = none.asked('/api/modules');
    await none.page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await soon(() => none.asked('/api/modules') > before, 'looked at again on focus');
    assert.deepEqual(await unnamedControls(none.page), []);
    assert.deepEqual(none.problems, []);
    await none.context.close();

    const found = await open('#/modules/virtual_cable', { wait: sheet, api: { 'GET /api/modules': view({ modules: [...MODULES, cable('found')] }) } });
    assert.match(await found.page.locator('[data-role="module-external-found"]').innerText(), /VB-CABLE\s+CABLE Input \(VB-Audio Virtual Cable\) · CABLE Output \(VB-Audio Virtual Cable\)/);
    assert.match(await found.page.locator('[data-role="module-external-others"]').innerText(), /Other virtual cables\s+VoiceMeeter VAIO/);
    assert.equal(await found.page.locator('[data-role="module-maker"]').innerText(), 'VB-Audio’s page');
    assert.equal(await found.page.locator(sheet).getByRole('link', { name: 'Open Virtual cable (VB-CABLE)' }).getAttribute('href'), '#/audio');
    const cell = found.page.locator('[data-part="features"] .mb-here[data-module="virtual_cable"]');
    assert.match(await cell.innerText(), /Virtual cable \(VB-CABLE\)\s+Found\s+Open/);
    assert.equal(await cell.getByRole('switch').count(), 0);
    assert.deepEqual(found.problems, []);
    await found.context.close();

    const half = await open('#/modules', { api: { 'GET /api/modules': view({ modules: [...MODULES, cable('incomplete')] }) } });
    assert.match(await half.page.locator('.mb-here[data-module="virtual_cable"]').innerText(), /One end missing/);
    await half.context.close();
  });

  test('its states: nothing found or on, native drivers off, a service too old, one that fails', async () => {
    const bare = await open('#/modules', { api: { 'GET /api/modules': view({ modules: MODULES.map((m) => ({ ...m, installed: false, found: 0, connected: [] })), found: [], search: false }) } });
    assert.equal(await bare.page.locator('.mb-empty').innerText(), 'Nothing found');
    assert.equal(await bare.page.getByRole('link', { name: 'Native drivers are off' }).getAttribute('href'), '#/settings/pc/hid');
    assert.ok((await brands(bare.page)).length > 5);
    await bare.context.close();

    const old = await open('#/modules', { wait: 'cd-empty', api: { 'GET /api/modules': () => reply(404, { error: 'not found' }) } });
    assert.match(await old.page.locator('cd-empty').innerText(), /This version of the Candela service has no modules/);
    assert.equal(await old.page.locator('cd-empty button').count(), 0);
    await old.context.close();

    let fail = true;
    const broken = await open('#/modules', { wait: 'cd-empty', api: { 'GET /api/modules': () => (fail ? reply(500, { error: 'the list is locked' }) : view()) } });
    assert.match(await broken.page.locator('cd-empty').innerText(), /Couldn’t load the modules: the list is locked/);
    fail = false;
    await broken.page.getByRole('button', { name: 'Try again' }).click();
    await broken.page.locator('.mb-tile').first().waitFor();
    await broken.context.close();
  });

  test('from another PC: everything to see, nothing to switch, with the reason', async () => {
    const { page, problems, context, calls } = await open('#/modules/brand/lian-li', { wait: '.mb-mod', api: { '/api/status': { this_pc: false, version: '0.1.19', platform: 'windows' } } });
    for (const sw of await page.locator('.mb-mod').getByRole('switch').all()) assert.equal(await sw.isDisabled(), true);
    assert.equal(await page.locator('.mb-mod cd-switch').first().getAttribute('title'), 'Only on the PC Candela runs on');
    assert.equal(await page.getByRole('button', { name: /^Turn on/ }).first().isDisabled(), true);
    assert.equal(await page.locator('.mb-here[data-module="lianli_wireless"] .mb-act a').getAttribute('href'), '#/devices/hid%3Ahub', 'opening a device is only looking');
    await page.goto(`${h.url}/#/modules/lianli_wireless/rule/0416:8077`);
    await until(page, () => location.hash === '#/modules/lianli_wireless');
    assert.equal(await page.locator('dialog[open]').count(), 0, 'no editor that could not save');
    assert.equal(await page.getByRole('button', { name: 'Add custom hardware' }).isDisabled(), true);
    assert.equal(calls.filter((c) => c.method !== 'GET').length, 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('at a phone’s width nothing is wider than the screen and nothing in a cell or tile is cut off or covered', async () => {
    const { page, problems, context } = await open('#/modules', { width: 390, height: 844, touch: true });
    const fits = () => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);
    assert.equal(await fits(), true);
    const clash = await page.locator('.mb-here, .mb-tile').evaluateAll((l) => l.flatMap((e) => {
      const box = e.getBoundingClientRect();
      const kids = [...e.querySelectorAll('.mb-text, .mb-act, .mb-brand, .mb-on, .mb-kinds, .mb-num')].map((k) => k.getBoundingClientRect()).filter((r) => r.width && r.height);
      const out = kids.some((r) => r.right > box.right + 1 || r.left < box.left - 1);
      const over = kids.some((a, i) => kids.slice(i + 1).some((b) => a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1));
      return out || over ? [e.textContent?.replace(/\s+/g, ' ').trim()] : [];
    }));
    assert.deepEqual(clash, []);
    await page.locator('.mb-tile[data-brand="lian-li"]').click();
    await sheetSays(page, 'Lian Li');
    assert.equal(await fits(), true);
    await page.locator('.mb-mod .mb-name').nth(1).click();
    await sheetSays(page, 'Lian Li Wireless');
    assert.equal(await fits(), true);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the experimental drivers’ switch: its own address marks it; on at once with its risk beside it, Undo turns it off; locked on another PC', async () => {
    const state = { on: false };
    /** @type {any[]} */
    const saved = [];
    const more = {
      '/api/settings': (/** @type {{ method: string, body: any }} */ { method, body }) => {
        if (method === 'PATCH') { saved.push(body); state.on = body.experimental_drivers; return { ok: true }; }
        return { experimental_drivers: state.on };
      },
      'GET /api/modules': () => view({ experimental_drivers: state.on }),
      '/api/layout': { devices: [] },
    };
    const { page, problems, context } = await open('#/modules/experimental', { api: more });
    await page.waitForSelector('#setting-experimental[highlight]');
    const box = page.locator('#setting-experimental');
    const sw = box.getByRole('switch');
    await until(page, () => !!document.activeElement?.closest('#setting-experimental'));
    assert.match(await box.innerText(), /Untested: a device may misbehave until its power is cut/);
    assert.equal(await sw.isChecked(), false);
    await box.locator('cd-switch label, cd-switch button, cd-switch input').first().click();
    await soon(() => saved.length === 1, 'saved');
    assert.deepEqual(saved[0], { experimental_drivers: true });
    const toast = page.locator('cd-toast:not(.out)', { hasText: 'Experimental drivers: on' });
    await toast.getByRole('button', { name: 'Undo' }).click();
    await soon(() => saved.length === 2, 'undone');
    assert.deepEqual(saved[1], { experimental_drivers: false });
    await until(page, () => !(/** @type {HTMLInputElement | null} */ (document.querySelector('#setting-experimental input'))?.checked));
    assert.deepEqual(problems, []);
    await context.close();

    const far = await open('#/modules', { api: { ...more, '/api/status': { this_pc: false, version: '0.1.19', platform: 'windows' } } });
    const locked = far.page.locator('#setting-experimental cd-switch');
    await locked.waitFor();
    assert.equal(await locked.getByRole('switch').isDisabled(), true);
    assert.equal(await locked.getAttribute('title'), 'Only on the PC Candela runs on');
    await far.context.close();
  });

  test('Coding agents: a light for each state, its devices, who runs, and the lines for each agent with a Copy button', async () => {
    const agents = mod({ id: 'coding_agents', name: 'Coding agents', kind: 'tool', category: 'Tools', vendor: 'Candela', installed: true });
    const lights = {
      profile: 'Default', devices: ['hid:kb'], waiting: { enabled: true, color: '#ffb000' }, working: { enabled: true, color: '#005aff' }, done: { enabled: false, color: '#00ff50' },
    };
    const saved = /** @type {any[]} */ ([]);
    const fired = /** @type {any[]} */ ([]);
    const light = (/** @type {string} */ id, /** @type {string} */ name) => ({ id, name, zones: [{ name: 'Keys', led_count: 10 }] });
    const more = {
      'GET /api/modules': view({ modules: [...MODULES, agents] }),
      '/api/devices': [light('hid:kb', 'Keyboard'), light('hid:hub', 'Hub'), { id: 'hid:psu', name: 'Power supply', zones: [] }],
      'GET /api/agents': { state: 'waiting', agents: [{ name: 'Claude', state: 'waiting', for_s: 185 }, { name: 'Codex', state: 'working', for_s: 5 }], lights,
        command: { program: 'C:\\Program Files\\Candela\\candelaw.exe', windows: true } },
      'PUT /api/agents/lights': ({ body }) => {
        saved.push(body);
        for (const [k, v] of Object.entries(body)) /** @type {any} */ (lights)[k] = k === 'devices' ? v : { .../** @type {any} */ (lights)[k], ...v };
        return lights;
      },
      'POST /api/events': ({ body }) => { fired.push(body); return { queued: true }; },
    };
    const { page, problems, context } = await open('#/modules/coding_agents', { api: more, wait: 'cd-agents .ag-light' });
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const panel = page.locator('cd-agents');
    assert.deepEqual(await panel.locator('.ag-light').evaluateAll((l) => l.map((e) => `${e.querySelector('cd-switch')?.textContent?.trim()} ${/** @type {HTMLInputElement} */ (e.querySelector('input[role="switch"]')).checked}`)), ['Waiting for an answer true', 'Working true', 'Done false']);
    assert.deepEqual(await panel.locator('[data-part="running"] li').allInnerTexts().then((l) => l.map((x) => x.replace(/\s+/g, ' '))), ['Claude Waiting for an answer · 3 min', 'Codex Working']);

    // A switch, a light shown for a moment (not one that is off), the devices.
    await panel.getByRole('switch', { name: 'Working' }).click();
    await soon(() => saved.length === 1, 'saved');
    assert.deepEqual(saved[0], { working: { enabled: false } });
    await panel.getByRole('button', { name: 'Show: Waiting for an answer' }).click();
    await soon(() => fired.length === 1, 'shown');
    assert.deepEqual(fired[0], { name: 'agents.waiting' });
    assert.equal(await panel.getByRole('button', { name: 'Show: Done' }).isDisabled(), true);
    const chips = panel.getByRole('group', { name: 'Devices' });
    assert.deepEqual(await chips.locator('label').allInnerTexts(), ['All', 'Keyboard', 'Hub']);
    await chips.getByRole('checkbox', { name: 'Hub' }).check();
    await soon(() => saved.length === 2, 'saved');
    assert.deepEqual(saved[1], { devices: ['hid:kb', 'hid:hub'] });
    await chips.getByRole('checkbox', { name: 'All' }).check();
    await soon(() => saved.length === 3, 'saved');
    assert.deepEqual(saved[2], { devices: null });
    assert.deepEqual(await chips.getByRole('checkbox', { checked: true }).evaluateAll((l) => l.length), 1);

    // The lines, as they are shown and copied.
    const lines = panel.locator('.ag-lines');
    assert.equal(await panel.locator('.ag-file').innerText(), '%USERPROFILE%\\.claude\\settings.json');
    assert.deepEqual(JSON.parse(await lines.innerText()).hooks.Stop[0].hooks[0].args, ['agent', 'done', '--name', 'Claude']);
    assert.deepEqual(JSON.parse(await lines.innerText()).hooks.SubagentStop[0].hooks[0].args, ['agent', 'off', '--name', 'Claude']);
    // They changed: to be pasted again.
    assert.match(await panel.locator('[data-role="ag-paste-again"]').getAttribute('text') ?? '', /^These lines changed on December 31, 2026: .* Paste them again; older lines keep working\.$/);
    await panel.locator('.seg label', { hasText: 'Codex' }).click();
    await until(page, () => /hooks\.json$/.test(document.querySelector('.ag-file')?.textContent ?? ''));
    assert.equal(await panel.locator('[data-role="ag-paste-again"]').count(), 0, 'Codex’s lines are as they were');
    assert.equal(JSON.parse(await lines.innerText()).hooks.Stop[0].hooks[0].command, '"C:\\Program Files\\Candela\\candelaw.exe" agent done --name Codex');
    assert.match(await panel.locator('[data-part="setup"]').innerText(), /allow them once in Codex: \/hooks/);
    await panel.getByRole('button', { name: 'Copy' }).click();
    await page.locator('cd-toast', { hasText: 'Copied' }).waitFor();
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), await lines.evaluate((e) => e.textContent));
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
