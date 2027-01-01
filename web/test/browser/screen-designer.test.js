// The screen designer on a dashboard's Screen tab: the layout drawn at the
// screen's proportions; an element picked by a click, moved by a drag and changed
// in the side panel; a group shown only while a game runs; a theme applied; and
// other layouts while games run. Each change goes to the service as the layout.
// A change made outside the designer is a step of its own in Undo, the layout as
// JSON follows the designer until a draft there holds it, and the kept layouts
// are read again when it opens and before one is kept.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { raw, skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const LAYOUT = {
  name: 'Mine',
  background: '#0b0f17',
  groups: [{ name: 'Stats' }],
  elements: [
    { type: 'value', pos: [0.5, 0.3], signal: 'cpu.temp', label: 'CPU', unit: '°C', size: 0.12 },
    { type: 'bar', rect: [0.1, 0.7, 0.8, 0.06], signal: 'gpu.load', group: 'Stats' },
  ],
};

const THEMES = [
  { name: 'Candela', accent: '#2fd1ff', secondary: '#8a5cff', text: '#ffffff', label: '#8fa3c0', background: '#0b0f17', font: 'regular', corners: 'round' },
  { name: 'Ember', accent: '#ff7a1a', secondary: '#ffcc33', text: '#fff4e8', label: '#c79a7a', background: '#140b06', font: 'bold', corners: 'soft' },
];

/** A dashboard window whose settings follow what the website sends. @param {Record<string, unknown>} [more] answers besides the usual ones */
function service(more = {}) {
  const lcd = {
    id: 'window:1', name: 'Side panel', source: 'window', enabled: true, device: null, device_off: false, experimental: false,
    info: { name: 'Side panel', vendor: 'Candela', width: 480, height: 480 }, capabilities: { live: true }, status: { state: 'running' },
    settings: { mode: 'dashboard', layout: structuredClone(LAYOUT) }, modes: ['dashboard', 'clock'], default_mode: 'dashboard', suits: 'square',
  };
  const api = pretend({
    '/api/lcds': () => [lcd],
    '/api/lcd/presets': { presets: [{ id: 'pulse', name: 'Pulse', suits: 'square', layout: { name: 'Pulse', elements: [] } }] },
    '/api/lcd/themes': { themes: THEMES, yours: [] },
    '/api/signals': { catalog: [], sensors: [], signals: { 'cpu.temp': 51, 'gpu.load': 40 } },
    '/api/programs': { front: null, running: ['eldenring.exe'], games: [{ process: 'eldenring.exe', name: 'ELDEN RING', running: true }] },
    'PATCH /api/lcds/window%3A1': (/** @type {{ body: any }} */ { body }) => {
      Object.assign(lcd.settings, structuredClone(body));
      return structuredClone(lcd);
    },
    ...more,
  });
  return { api, lcd };
}

/** The layouts sent, last first. @param {{ method: string, body: any }[]} calls */
const sent = (calls) => calls.filter((c) => c.method === 'PATCH' && c.body?.layout).map((c) => c.body.layout).reverse();

describe('the screen designer', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('an element picked, dragged and changed; a group shown only in a game; a theme applied; a layout for a game', async () => {
    const { api, lcd } = service();
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent('window:1')}/screen`);
    await shows(page, 'devices');
    const dz = page.locator('.lcd-designer');
    const stage = dz.locator('[data-role="dz-stage"]');
    await stage.waitFor({ timeout: 8000 });

    // At the screen's proportions, a box for each element.
    const box = await stage.boundingBox();
    assert.ok(box && Math.abs(box.width - box.height) < 2, `square: ${JSON.stringify(box)}`);
    assert.equal(await dz.locator('.dz-box').count(), 2);

    // Picked by a click: the selection with its handles, and its fields.
    await dz.locator('[data-role="dz-el-0"]').click();
    await dz.locator('[data-role="dz-selection"]').waitFor();
    assert.equal(await dz.locator('.dz-handle').count(), 4);
    const label = dz.locator('[data-role="dz-label"]');
    assert.equal(await label.inputValue(), 'CPU');

    // Changed in the side panel: the layout goes to the screen.
    await label.fill('Processor');
    await label.press('Tab');
    await until(page, () => true);
    const waitSent = async (/** @type {(l: any) => boolean} */ ok, /** @type {string} */ what) => {
      for (let i = 0; i < 80 && !sent(calls).some(ok); i++) await page.waitForTimeout(50);
      assert.ok(sent(calls).some(ok), what);
    };
    await waitSent((l) => l.elements?.[0]?.label === 'Processor', 'the new label is sent');

    // Dragged: it moves by as much of the screen as the pointer did.
    const el = await dz.locator('[data-role="dz-el-0"]').boundingBox();
    assert.ok(el && box);
    const from = { x: el.x + el.width / 2, y: el.y + el.height / 2 };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + box.width * 0.1, from.y, { steps: 6 });
    await page.mouse.move(from.x + box.width * 0.2, from.y, { steps: 6 });
    await page.mouse.up();
    await waitSent((l) => Math.abs(l.elements[0].pos[0] - 0.7) < 0.03 && Math.abs(l.elements[0].pos[1] - 0.3) < 0.03, 'moved right by a fifth');
    assert.equal(lcd.settings.layout.elements[0].label, 'Processor');

    // Undone: back where it was.
    await page.keyboard.press('Control+z');
    await waitSent((l) => Math.abs(l.elements[0].pos[0] - 0.5) < 0.001, 'the move is undone');

    // A group shown only while ELDEN RING runs.
    await dz.getByRole('radio', { name: 'Groups' }).check();
    const group = dz.locator('[data-role="dz-group"][data-group="Stats"]');
    await group.waitFor();
    assert.match(await group.innerText(), /1 element/);
    await group.locator('[data-role="dz-group-when"]').selectOption('only');
    await waitSent((l) => l.groups?.[0]?.when === 'only', 'shown only in…');
    await dz.locator('[data-role="dz-group"][data-group="Stats"] [data-role="dz-group-games"]').click();
    const pick = page.getByRole('dialog', { name: 'Games for Stats' });
    await pick.waitFor();
    await pick.locator('label.kit-pick', { hasText: 'ELDEN RING' }).locator('input').check();
    await pick.getByRole('button', { name: 'Done' }).click();
    await waitSent((l) => l.groups?.[0]?.when === 'only' && l.groups[0].programs?.[0] === 'eldenring.exe', 'the group shows only in the game');
    assert.equal(await dz.locator('[data-role="dz-group-when"]').inputValue(), 'only');

    // A theme: the layout's colours from Ember.
    await dz.getByRole('radio', { name: 'Theme' }).check();
    await dz.locator('[data-role="dz-theme-Ember"]').click();
    await waitSent((l) => l.theme?.name === 'Ember' && l.theme.accent === '#ff7a1a' && l.background?.color === 'background', 'Ember is applied, with its background');
    await until(page, () => document.querySelector('[data-role="dz-theme-Ember"]')?.classList.contains('on'));

    // Another layout while a game runs.
    const rules = page.locator('[data-role="layout-rules"]');
    await rules.locator('[data-role="rule-add"]').click();
    const pick2 = page.getByRole('dialog', { name: 'Games for rule 1' });
    await pick2.waitFor();
    await pick2.locator('label.kit-pick', { hasText: 'ELDEN RING' }).locator('input').check();
    await pick2.getByRole('button', { name: 'Done' }).click();
    for (let i = 0; i < 80 && !calls.some((c) => c.method === 'PATCH' && c.body?.rules); i++) await page.waitForTimeout(50);
    assert.deepEqual(calls.find((c) => c.method === 'PATCH' && c.body?.rules)?.body, { rules: [{ programs: ['eldenring.exe'], layout: 'pulse' }] });
    await page.locator('[data-role="rule-layout-0"]').waitFor();

    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('layouts in turn: added, one of the kept ones chosen, a picture, how long each shows, and removed', async () => {
    const { api, lcd } = service();
    api['/api/lcd/layouts'] = { yours: [{ name: 'Holiday', suits: 'square', layout: { name: 'Holiday', elements: [] } }, { name: 'Tall', suits: 'portrait', layout: { name: 'Tall', elements: [] } }] };
    api['/api/lcd/pictures'] = { pictures: [{ id: '0123456789abcdef', name: 'Cat', format: 'png', width: 10, height: 10, frames: 1, bytes: 200, created: 1, used_by: [] }], max_pictures: 100, max_bytes: 1e6 };
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent('window:1')}/screen`);
    const sec = page.locator('[data-role="layout-turn"]');
    await sec.waitFor();
    assert.equal(await sec.locator('.form').count(), 0, 'nothing but the buttons while there are none');
    const now = () => /** @type {any} */ (lcd.settings).turn;
    /** @param {() => boolean} fn @param {string} what */
    const soon = async (fn, what) => { for (let i = 0; i < 80 && !fn(); i++) await page.waitForTimeout(50); assert.ok(fn(), `${what}: ${JSON.stringify(now())}`); };

    await sec.locator('[data-role="turn-add"]').click();
    await soon(() => now()?.layouts.length === 1, 'the first is added');
    assert.deepEqual(now(), { every_s: 15, layouts: ['pulse'] });
    const first = sec.locator('[data-role="turn-layout-0"]');
    await first.locator('option', { hasText: 'Holiday' }).waitFor({ state: 'attached' });
    assert.deepEqual(await first.locator('option').allInnerTexts(), ['Pulse', 'A copy of Mine', 'Holiday'], 'those for this kind of screen');
    await first.selectOption({ label: 'Holiday' });
    await soon(() => now().layouts[0]?.name === 'Holiday', 'a kept one');
    await sec.getByRole('spinbutton', { name: 'Seconds each layout shows' }).fill('40');
    await page.keyboard.press('Enter');
    await soon(() => now().every_s === 40, 'forty seconds');

    await sec.locator('[data-role="turn-picture"]').click();
    await page.getByRole('dialog').getByRole('button', { name: 'Cat' }).first().click();
    await soon(() => now().layouts.length === 2, 'the picture is added');
    assert.deepEqual(now(), { every_s: 40, layouts: [{ name: 'Holiday', elements: [] }, { name: 'Cat', background: { type: 'image', image: '0123456789abcdef', fit: 'cover' }, elements: [] }] });
    await sec.getByRole('button', { name: 'Remove layout 1' }).click();
    await soon(() => now().layouts.length === 1 && now().layouts[0].name === 'Cat', 'the first is gone');
    await sec.getByRole('button', { name: 'Remove layout 1' }).click();
    await soon(() => now() === null, 'the last one gone: no turns');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('values from the data browser, several elements lined up, a hidden element reached, a missing sensor shown, and a layout kept', async () => {
    const layout = {
      name: 'Stack',
      elements: [
        { type: 'value', pos: [0.3, 0.3], value: 'cpu.temp', size: 0.1 },
        { type: 'value', pos: [0.7, 0.45], value: 'sensor:/gone/temperature/0', size: 0.1 },
        { type: 'rect', rect: [0, 0, 1, 1], color: 'accent/10' },
      ],
    };
    const lcd = {
      id: 'window:1', name: 'Side panel', source: 'window', enabled: true, device: null, device_off: false, experimental: false,
      info: { name: 'Side panel', vendor: 'Candela', width: 480, height: 480 }, capabilities: { live: true }, status: { state: 'running' },
      settings: { mode: 'dashboard', layout }, modes: ['dashboard'], default_mode: 'dashboard', suits: 'square',
    };
    /** @type {any[]} */
    let kept = [];
    const api = pretend({
      '/api/lcds': () => [lcd],
      '/api/lcd/presets': { presets: [] },
      '/api/lcd/themes': { themes: THEMES, yours: [] },
      '/api/lcd/layouts': () => ({ yours: kept }),
      'PUT /api/lcd/layouts': (/** @type {{ body: any }} */ { body }) => { kept = body.yours; return { yours: kept }; },
      '/api/signals': {
        catalog: [{ name: 'cpu.temp', unit: '°C', description: 'CPU temperature' }, { name: 'gpu.load', unit: '%', description: 'GPU load' }],
        sensors: [{ name: 'sensor:/nvidia/0/power/0', label: 'Board power', hardware: 'RTX 5090', kind: 'power', unit: 'W', min: 30, max: 410 }],
        signals: { 'cpu.temp': 51, 'gpu.load': 40, 'sensor:/nvidia/0/power/0': 120 },
      },
      '/api/programs': { front: null, running: [], games: [] },
      'PATCH /api/lcds/window%3A1': (/** @type {{ body: any }} */ { body }) => {
        Object.assign(lcd.settings, structuredClone(body));
        return structuredClone(lcd);
      },
    });
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent('window:1')}/screen`);
    await shows(page, 'devices');
    const dz = page.locator('.lcd-designer');
    const stage = dz.locator('[data-role="dz-stage"]');
    await stage.waitFor({ timeout: 8000 });
    const waitSent = async (/** @type {(l: any) => boolean} */ ok, /** @type {string} */ what) => {
      for (let i = 0; i < 80 && !sent(calls).some(ok); i++) await page.waitForTimeout(50);
      assert.ok(sent(calls).some(ok), what);
    };
    const centre = async (/** @type {number} */ i) => {
      const b = await dz.locator(`[data-role="dz-el-${i}"]`).boundingBox();
      assert.ok(b);
      return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
    };

    // The sensor this PC lacks is marked on the screen.
    await until(page, () => document.querySelector('[data-role="dz-el-1"]')?.classList.contains('missing'));
    assert.equal(await dz.locator('[data-role="dz-el-0"]').evaluate((n) => n.classList.contains('missing')), false);

    // The rectangle covers the number: a click picks the rectangle, the same spot again the number under it, Alt-click the next.
    await stage.scrollIntoViewIfNeeded();
    const at = await centre(0);
    await page.mouse.click(at.x, at.y);
    await until(page, () => document.querySelector('[data-role="dz-el-2"]')?.classList.contains('on'));
    await page.waitForTimeout(450);
    await page.mouse.click(at.x, at.y);
    await until(page, () => document.querySelector('[data-role="dz-el-0"]')?.classList.contains('on'));
    await page.keyboard.down('Alt');
    await page.mouse.click(at.x, at.y);
    await page.keyboard.up('Alt');
    await until(page, () => document.querySelector('[data-role="dz-el-2"]')?.classList.contains('on'));

    // The missing one picked: a note says so.
    await dz.getByRole('radio', { name: 'Layers' }).check({ force: true });
    await dz.locator('[data-role="dz-layer-1"]').click();
    await dz.getByRole('radio', { name: 'Element' }).check({ force: true });
    await dz.locator('[data-role="dz-missing-note"]').waitFor();

    // The data browser: grouped by hardware, searched, and a value put into the picked element with its unit.
    await dz.getByRole('radio', { name: 'Data' }).check({ force: true });
    const browser = dz.locator('[data-role="dzd-list"]');
    await browser.waitFor();
    // By device: closed, its main readings first.
    const card = dz.locator('[data-role="dzd-dev"]', { hasText: 'RTX 5090' });
    assert.equal(await card.locator('[data-role="dzd-item"]').count(), 0, 'closed');
    await card.locator('summary').click();
    await card.locator('[data-role="dzd-item"]').first().waitFor();
    assert.deepEqual(await card.locator('.dzd-name').allTextContents(), ['Load', 'Power']);
    await dz.locator('[data-role="dzd-search"]').fill('board power');
    const power = dz.locator('[data-role="dzd-item"]', { hasText: 'Power' }).first();
    await power.waitFor();
    assert.equal(await dz.locator('[data-role="dzd-item"]').count(), 1);
    await power.click();
    await waitSent((l) => l.elements[1].value === 'sensor:/nvidia/0/power/0' && l.elements[1].unit === 'W', 'the picked element shows the board power, in W');

    // Dragged onto the screen: a gauge up to the most the card was seen to draw (410 W), rounded up.
    const box = await stage.boundingBox();
    assert.ok(box);
    const from = await power.boundingBox();
    assert.ok(from);
    await page.mouse.move(from.x + 20, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.5, box.y + box.height * 0.75, { steps: 10 });
    await page.mouse.up();
    await page.getByRole('menuitem', { name: 'Gauge' }).click();
    await waitSent((l) => l.elements.length === 4 && l.elements[3].type === 'ring' && l.elements[3].value === 'sensor:/nvidia/0/power/0' && l.elements[3].max === 500, 'a gauge up to the most seen, rounded up');

    // Two numbers picked with shift-click, lined up by their centres, copied and pasted.
    await dz.getByRole('radio', { name: 'Layers' }).check({ force: true });
    await dz.locator('[data-role="dz-layer-0"]').click();
    await dz.getByRole('radio', { name: 'Layers' }).check({ force: true });
    await dz.locator('[data-role="dz-layer-1"]').click({ modifiers: ['Shift'] });
    await until(page, () => document.querySelectorAll('.dz-box.on').length === 2);
    await dz.locator('[data-role="dz-align"]').click();
    await page.getByRole('menuitem', { name: 'Centres across' }).click();
    await waitSent((l) => Math.abs(l.elements[0].pos[0] - l.elements[1].pos[0]) < 0.001 && Math.abs(l.elements[0].pos[1] - 0.3) < 0.001, 'their centres line up');
    await dz.locator('[data-role="dz-copy"]').click();
    await dz.locator('[data-role="dz-paste"]').click();
    await waitSent((l) => l.elements.length === 6, 'two copies pasted');

    // Kept in My layouts.
    await dz.getByRole('radio', { name: 'Layouts' }).check({ force: true });
    await dz.locator('[data-role="dz-save-layout"]').click();
    const ask = page.getByRole('dialog');
    await ask.locator('input').fill('Bench');
    await ask.getByRole('button', { name: 'Save' }).click();
    for (let i = 0; i < 80 && !kept.length; i++) await page.waitForTimeout(50);
    assert.equal(kept[0]?.name, 'Bench');
    assert.equal(kept[0]?.suits, 'square');
    assert.equal(kept[0]?.layout.elements.length, 6);
    await dz.locator('[data-role="dz-kept"]', { hasText: 'Bench' }).waitFor();

    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a pack: exported with its name, the screens and the looks chosen, and one opened, with who signed it, and added', async () => {
    const { api, lcd } = service();
    const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
    /** @type {any[]} */
    let kept = [{ name: 'Holiday', suits: 'square', layout: { name: 'Holiday', elements: [] } }, { name: 'Dial', suits: 'round', layout: { name: 'Dial', elements: [] } }];
    /** @type {any} */
    let library = { looks: [{ name: 'Evening', scene: { layers: [{ name: 'Fans', effect: { type: 'solid', color: '#ff0000' }, devices: ['corsair:SERIAL123'] }], reactions: [] } }], palettes: [] };
    let signature = { is: 'changed' };
    /** @type {any} */
    let made = null;
    /** @type {string[]} */
    const added = [];
    Object.assign(api, {
      '/api/lcd/layouts': () => ({ yours: kept }),
      '/api/scene': { layers: [{ name: 'Base', effect: { type: 'rainbow_wave' }, devices: null }], reactions: [] },
      '/api/lighting/library': (/** @type {any} */ { method, body }) => { if (method === 'PUT') library = body; return library; },
      'POST /api/lcd/layout/picture': () => raw('image/png', PNG),
      'POST /api/packs/export': (/** @type {any} */ { body }) => { made = body; return raw('application/zip', Buffer.from('PK pack'), { 'x-candela-signature': '7F3A-91C2-04BE-11D0' }); },
      'POST /api/packs/read': () => ({
        name: 'Neon', author: 'Joe', candela: '0.2.0', bytes: 7, pictures: 1, signature,
        screens: [{ name: 'Neon', suits: 'square', picture: `data:image/png;base64,${PNG.toString('base64')}`, missing: 2 }, { name: 'Later', problem: 'unknown element' }],
        looks: [{ name: 'Night', scene: { layers: [{ name: 'Blue', effect: { type: 'solid', color: '#0044ff' } }], reactions: [] } }],
      }),
      'POST /api/packs/add': (/** @type {any} */ { query }) => {
        added.push(query.get('screens') ?? '');
        const neon = { name: 'Neon', suits: 'square', layout: { name: 'Neon', elements: [] } };
        kept = [...kept, neon];
        return { screens: [neon] };
      },
    });
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent('window:1')}/screen`);
    await shows(page, 'devices');
    const dz = page.locator('.lcd-designer');
    await dz.locator('[data-role="dz-stage"]').waitFor({ timeout: 8000 });
    await dz.getByRole('radio', { name: 'Layouts' }).check({ force: true });

    // Its screen is chosen at first; what else there is, is offered with its picture.
    await dz.locator('[data-role="dz-export"]').click();
    const dlg = page.locator('cd-dialog dialog[open]');
    await dlg.locator('[data-part="pack-lighting"]').waitFor();
    assert.deepEqual(await dlg.locator('.kit-pick-name').allInnerTexts(), ['Mine', 'Holiday', 'Dial', 'The lighting now', 'Evening']);
    assert.deepEqual(await dlg.locator('.kit-pick input').evaluateAll((all) => all.map((i) => /** @type {HTMLInputElement} */ (i).checked)), [true, false, false, false, false]);
    await until(page, () => document.querySelectorAll('[data-part="pack-screens"] img').length === 3);
    const name = dlg.locator('[data-role="pack-name"] input'), go = dlg.locator('[data-role="pack-export"] button');
    assert.equal(await name.inputValue(), 'Mine');
    await name.fill('');
    assert.equal(await go.isDisabled(), true, 'not without a name');
    await name.fill('For Joe / 2');
    // Without a name it says the signature still ties the packs together.
    const same = dlg.locator('[data-part="pack-same-signature"]');
    await same.waitFor();
    assert.match(await same.innerText(), /same signature, also without a name/);
    await dlg.locator('[data-role="pack-author"] input').fill('Robin');
    await same.waitFor({ state: 'detached' });
    await dlg.locator('label.kit-pick', { hasText: 'Evening' }).locator('input').check();
    await dlg.getByText('Whoever opens it chooses the devices and sensors for Evening.').waitFor();
    const [file] = await Promise.all([page.waitForEvent('download'), go.click()]);
    assert.equal(file.suggestedFilename(), 'For-Joe-2.candela-pack');
    await page.getByText('Signature 7F3A-91C2-04BE-11D0').waitFor();
    assert.deepEqual([made.name, made.author, made.screens.map((/** @type {any} */ s) => [s.name, s.suits, s.size, s.layout.elements.length]), made.looks.map((/** @type {any} */ l) => l.name)],
      ['For Joe / 2', 'Robin', [['Mine', 'square', [lcd.info.width, lcd.info.height], 2]], ['Evening']]);
    assert.equal(JSON.stringify(made).includes('SERIAL123'), false, 'no device id in it');

    // A pack changed after its export can't be added.
    const open = () => page.locator('[data-role="dz-import-file"]').setInputFiles({ name: 'neon.candela-pack', mimeType: 'application/zip', buffer: Buffer.from('PK pack') });
    await open();
    await dlg.getByText('This pack was changed after it was exported').waitFor();
    assert.equal(await dlg.locator('[data-role="pack-add"] button').isDisabled(), true);
    await dlg.getByRole('button', { name: 'Cancel' }).click();

    // A signature that is known, but under another name.
    signature = /** @type {any} */ ({ is: 'renamed', author: 'Joe', code: '1111-2222-3333-4444' });
    await open();
    await dlg.getByText('but it has the signature of Joe').waitFor();
    await dlg.getByRole('button', { name: 'Cancel' }).click();

    // One signed by somebody else: said, and what can be used of it chosen.
    signature = /** @type {any} */ ({ is: 'other', author: 'Joe', code: '1111-2222-3333-4444' });
    await open();
    await dlg.getByText('You added a pack from Joe with another signature.').waitFor();
    await dlg.getByText('Signature 1111-2222-3333-4444').waitFor();
    await dlg.getByText('For square screens · 2 values aren’t on this PC').waitFor();
    assert.equal(await dlg.locator('label.kit-pick', { hasText: 'Later' }).locator('input').isDisabled(), true);
    await dlg.getByText('Can’t be used: unknown element').waitFor();
    // Meanwhile a look of the same name is kept on the phone: it stays, and the pack's gets a name of its own.
    library = { ...library, looks: [...library.looks, { name: 'Night', scene: { layers: [{ name: 'Red', effect: { type: 'solid', color: '#ff0000' } }], reactions: [] } }] };
    await dlg.locator('[data-role="pack-add"] button').click();
    await dz.locator('[data-role="dz-kept"]', { hasText: 'Neon' }).waitFor();
    assert.deepEqual(added, ['0']);
    await page.getByText('Neon and Night 2 added.').waitFor();
    assert.deepEqual(library.looks.map((/** @type {any} */ l) => [l.name, l.scene.layers[0].name]), [['Evening', 'Fans'], ['Night', 'Red'], ['Night 2', 'Blue']]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a change made outside the designer is a step of its own; the JSON follows the designer until a draft holds it; a layout kept elsewhere meanwhile stays and shows', async () => {
    const lcd = {
      id: 'window:1', name: 'Side panel', source: 'window', enabled: true, device: null, device_off: false, experimental: false,
      info: { name: 'Side panel', vendor: 'Candela', width: 480, height: 480 }, capabilities: { live: true }, status: { state: 'running' },
      settings: {
        mode: 'dashboard',
        layout: { name: 'Two texts', elements: [{ type: 'text', text: 'ONE', pos: [0.5, 0.3], size: 0.1 }, { type: 'text', text: 'TWO', pos: [0.5, 0.6], size: 0.1 }] },
      },
      modes: ['dashboard'], default_mode: 'dashboard', suits: 'square',
    };
    const lay = (/** @type {string} */ name) => ({ name, suits: 'square', layout: { name, elements: [] } });
    /** @type {any[]} */
    let kept = [lay('Water loop')];
    const api = pretend({
      '/api/lcds': () => [lcd],
      '/api/lcd/presets': { presets: [] },
      '/api/lcd/themes': { themes: THEMES, yours: [] },
      '/api/lcd/layouts': () => ({ yours: kept }),
      'PUT /api/lcd/layouts': (/** @type {{ body: any }} */ { body }) => { kept = body.yours; return { yours: kept }; },
      '/api/signals': { catalog: [], sensors: [], signals: {} },
      '/api/programs': { front: null, running: [], games: [] },
      'PATCH /api/lcds/window%3A1': (/** @type {{ body: any }} */ { body }) => {
        Object.assign(lcd.settings, structuredClone(body));
        return structuredClone(lcd);
      },
    });
    const { page, problems, context } = await h.page({ width: 1440, height: 1400, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent('window:1')}/screen`);
    await shows(page, 'devices');
    const dz = page.locator('.lcd-designer');
    await dz.locator('[data-role="dz-stage"]').waitFor({ timeout: 8000 });
    const texts = () => lcd.settings.layout.elements.map((/** @type {any} */ e) => `${e.text}@${e.pos[0].toFixed(3)}`).join(' ');
    const settles = async (/** @type {string} */ want, /** @type {string} */ what) => {
      for (let i = 0; i < 80 && texts() !== want; i++) await page.waitForTimeout(50);
      assert.equal(texts(), want, what);
    };
    const nudge = async (/** @type {number} */ i) => {
      await dz.locator(`[data-role="dz-el-${i}"]`).click({ force: true });
      await dz.locator('[data-role="dz-stage"]').focus();
      await page.keyboard.press('ArrowRight');
    };

    // A nudge here, a text changed under the values, a nudge of the other one: Undo takes back only the last.
    await nudge(0);
    await settles('ONE@0.502 TWO@0.500', 'the first nudge');
    const found = await page.evaluate(() => {
      const n = [...document.querySelectorAll('input')].find((x) => x.value === 'ONE' && !x.closest('.lcd-designer'));
      n?.setAttribute('data-try', 'one');
      return !!n;
    });
    assert.ok(found, 'the text is among the values');
    await page.locator('[data-try="one"]').fill('MINE');
    await page.locator('[data-try="one"]').press('Enter');
    await settles('MINE@0.502 TWO@0.500', 'the text changed outside the designer');
    await page.waitForTimeout(300);
    await nudge(1);
    await settles('MINE@0.502 TWO@0.502', 'the second nudge');
    await dz.locator('[data-role="dz-undo"]').click();
    await settles('MINE@0.502 TWO@0.500', 'Undo takes back the second nudge only');
    await dz.locator('[data-role="dz-undo"]').click();
    await settles('ONE@0.502 TWO@0.500', 'then the text, as a step of its own');
    await dz.locator('[data-role="dz-redo"]').click();
    await settles('MINE@0.502 TWO@0.500', 'and Redo brings it back');

    // The layout as JSON follows the designer while it has no draft.
    await page.locator('[data-role="edit-layout"]').click();
    const ta = page.locator('[data-role="layout-json"]');
    await nudge(1);
    await settles('MINE@0.502 TWO@0.502', 'a nudge with the JSON open');
    await until(page, () => /0\.502/.test(/** @type {HTMLTextAreaElement} */ (document.querySelector('[data-role="layout-json"]'))?.value.split('TWO')[1] ?? ''));

    // From the first letter of a draft the designer is held; Revert frees it.
    await ta.focus();
    await page.keyboard.press('End');
    await page.keyboard.type(' ');
    await until(page, () => /** @type {HTMLElement | null} */ (document.querySelector('.lcd-designer .dz-body'))?.inert === true);
    await page.getByRole('button', { name: 'Revert', exact: true }).click();
    await until(page, () => /** @type {HTMLElement | null} */ (document.querySelector('.lcd-designer .dz-body'))?.inert === false);

    // Kept in My layouts: the layouts are read again first, so one kept meanwhile in another window stays.
    await dz.getByRole('radio', { name: 'Layouts' }).check({ force: true });
    await dz.locator('[data-role="dz-kept"]', { hasText: 'Water loop' }).waitFor();
    kept = [...kept, lay('Made on the phone')];
    await dz.locator('[data-role="dz-save-layout"]').click();
    const ask = page.getByRole('dialog');
    await ask.locator('input').fill('Bench');
    await ask.getByRole('button', { name: 'Save' }).click();
    for (let i = 0; i < 80 && kept.length < 3; i++) await page.waitForTimeout(50);
    assert.deepEqual(kept.map((x) => x.name).sort(), ['Bench', 'Made on the phone', 'Water loop']);

    // Opened again in the same window: the layouts as they are now, one brought in meanwhile included.
    kept = [...kept, lay('Brought in')];
    await page.evaluate(() => { location.hash = '#/devices'; });
    await dz.waitFor({ state: 'detached' });
    await page.evaluate((id) => { location.hash = `#/devices/${encodeURIComponent(id)}/screen`; }, 'window:1');
    await dz.getByRole('radio', { name: 'Layouts' }).check({ force: true });
    await dz.locator('[data-role="dz-kept"]', { hasText: 'Brought in' }).waitFor();

    assert.deepEqual(real(problems), []);
    await context.close();
  });
  test('it draws what the screen shows: the time, colours by value, gradients over the whole scale, the screen’s font, its zoom', async () => {
    const title = 'The Less I Know the Better (Live in Paris, Remastered 2024 Edition) [Extended Club Mix of the Year]';
    const { api, lcd } = service({ '/api/audio': { texts: { 'media.title': title }, text_catalog: [{ name: 'media.title', description: 'Media: title' }] } });
    lcd.settings.zoom = 150;
    lcd.settings.layout = {
      name: 'Look', background: '#000000',
      elements: [
        { type: 'text', pos: [0.5, 0.1], text: '{time:24}', size: 0.08 },
        { type: 'value', pos: [0.4, 0.5], value: 'cpu.temp', unit: '°C', size: 0.1, min: 0, max: 100, colors: [{ pos: 0, color: '#00ff00' }, { pos: 1, color: '#ff0000' }] },
        { type: 'ring', center: [0.5, 0.5], radius: 0.3, thickness: 0.04, value: 'gpu.load', gradient: true, colors: [{ pos: 0, color: '#0000ff' }, { pos: 1, color: '#ff0000' }] },
        { type: 'text', pos: [0.5, 0.9], text: '{media.title}', size: 0.07, max_width: 0.6 },
        { type: 'text', pos: [0.5, 0.8], text: 'My own words, all of them, however small they get here', size: 0.07, max_width: 0.2 },
      ],
    };
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, api });
    const fonts = [];
    page.on('request', (r) => { if (r.url().includes('/fonts/')) fonts.push(new URL(r.url()).pathname); });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent('window:1')}/screen`);
    await shows(page, 'devices');
    const dz = page.locator('.lcd-designer');
    const stage = dz.locator('[data-role="dz-stage"]');
    await stage.waitFor({ timeout: 8000 });
    const art = await page.evaluate(() => {
      const svg = document.querySelector('.lcd-designer svg.dz-art');
      const texts = [...(svg?.querySelectorAll('text') || [])].map((t) => ({ text: t.textContent, fill: t.getAttribute('fill'), family: t.getAttribute('font-family') }));
      const strokes = new Set([...(svg?.querySelectorAll('path') || [])].map((p) => p.getAttribute('stroke')).filter((c) => c && c !== 'none'));
      return { texts, strokes: [...strokes] };
    });
    // The clock as the screen writes it, not dashes or the field's name.
    const now = new Date();
    assert.ok(art.texts.some((t) => /^\d\d:\d\d$/.test(t.text) && Math.abs(Number(t.text.slice(0, 2)) * 60 + Number(t.text.slice(3)) - (now.getHours() * 60 + now.getMinutes())) <= 1),
      `the time: ${JSON.stringify(art.texts)}`);
    // A title too long for two lines at half its size: the first is full, the second cut short.
    const lines = art.texts.filter((t) => /Less|Paris|…/.test(t.text ?? '')).map((t) => t.text ?? '');
    assert.equal(lines.length, 2, JSON.stringify(lines));
    assert.ok(lines[1].endsWith('…') && title.startsWith(lines.join(' ').slice(0, -1)), JSON.stringify(lines));
    // The user's own words shrink whole.
    assert.ok(art.texts.some((t) => t.text === 'My own words, all of them, however small they get here'), JSON.stringify(art.texts));
    // 51 of 0 to 100: the colour half way from green to red.
    assert.ok(art.texts.some((t) => t.text === '51' && t.fill === '#827d00'), `51 in its colour by value: ${JSON.stringify(art.texts)}`);
    assert.ok(art.texts.every((t) => t.family?.startsWith('"Candela Screen"')), 'in the screen’s font');
    // 40 % of the ring: from blue to 40 % of the way to red, not blue to red.
    assert.ok(art.strokes.length > 20, `the ring in many colours: ${art.strokes.length}`);
    assert.ok(art.strokes.every((c) => !/^#(ff0000|f[0-9a-f]00[0-9a-f]{2})$/.test(c)), 'the ring’s red end is past where it reaches');
    // Zoom 150 %: the value sits at 0.35 of the width, its box with it.
    const box = await stage.boundingBox();
    const el = await dz.locator('[data-role="dz-el-1"]').boundingBox();
    assert.ok(box && el);
    const mid = (el.x + el.width / 2 - box.x) / box.width;
    assert.ok(Math.abs(mid - 0.35) < 0.03, `the value's box at ${mid.toFixed(3)} of the width`);
    assert.ok(fonts.includes('/fonts/barlow-semibold.ttf'), `the screen's font is asked for: ${fonts}`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
