// The on-screen display page (#/osd) in the whole website, as on Windows (the
// service faked): one frame that fits the window (the rail, the preview, the
// inspector), from 390 to 5120 px; selecting a layer zooms to it ("Layer"), Fit
// shows all, and the zoom holds when the data changes underneath; the preview
// zooms with the buttons, the wheel and the keys, the map only zoomed in, the
// zoom kept per screen; a layer dragged lands where it was dropped; groups (a
// bracket in the rail, made, filled, reordered, ungrouped; groups in a group,
// their layout and background the main group's by default, moved in and out);
// items one line each, reordered by drag and keys, edited; Display settings in a sheet that leaves
// the preview in view, with its own address; nothing selected lists what can be
// added; the not-supported chip; 44 px targets on touch; context menus.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { keyboardService } from './keyboard-service.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** A 1 × 1 PNG: the layers' pictures (their size comes in X-Candela-Size). */
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==', 'base64');
const SCREEN = { width: 2560, height: 1440 };

/** `GET /api/osd`'s answer, with `settings` changed by `patch`; the PC has a German keyboard. @param {Record<string, unknown>} [patch] */
function osd(patch = {}) {
  return {
    supported: true, note: null,
    settings: {
      enabled: true, hotkey: 'Ctrl+Shift+O', show_on: 'all', allow: [], block: [], fps_signals: false,
      style: { label_color: '#a3a6ad', value_color: '#ececee', unit_color: '#8b8e95', label_size: 12, value_size: 17, bold: false },
      layers: [
        { id: 'main', name: 'Performance', enabled: true, kind: 'metrics', anchor: 'top_left', offset: [16, 16], monitor: 'foreground', scale: 1, opacity: 1, plate: true, metrics: ['fps'], show: 'always', seconds: 6, cover: true },
        { id: 'now_playing', name: 'Now playing', enabled: true, kind: 'now_playing', anchor: 'bottom_left', offset: [16, 64], monitor: 'foreground', scale: 1, opacity: 1, plate: true, metrics: [], show: 'on_change', seconds: 6, cover: true },
      ],
      ...patch,
    },
    status: { running: false, shown: false, layers: [], hidden_by_hotkey: false, waiting: false, preview_s: null,
      hotkey: null, hotkey_sign: String(patch.hotkey ?? '').endsWith('Oem3') ? 'Ö' : null, hotkey_error: null, error: null },
    foreground: null,
    frame_rate: { measuring: false, fps: null, etw: 'off', rtss: false },
    metrics: [{ id: 'fps', group: 'FPS', row: 'FPS', name: 'Frame rate', unit: '', description: 'Frames per second' }],
    signals: [],
    monitors: [{ id: '\\\\.\\DISPLAY1', name: 'Display 1', x: 0, y: 0, ...SCREEN, primary: true, scale: 1 }],
    known_programs: [],
    volume_supported: true, media_supported: true,
    limits: { layers: 8, metrics: 32, offset: 4000 },
  };
}

describe('the on-screen display’s preview', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * The page with its two layers drawn, `width` px wide. The service keeps what
   * `PUT /api/osd` saves; `puts` has every body. `more`: other answers of the service.
   * @param {{ width?: number, init?: () => void, settings?: Record<string, unknown>, layersDrawn?: number, more?: Record<string, unknown> }} [o]
   */
  async function site({ width = 1280, height = 900, init, settings = {}, layersDrawn = 2, mode = 'fit', hash = '#/osd', more = {}, api = {}, touch = false, scheme = 'light' } = {}) {
    let current = { ...osd(settings), ...more };
    /** @type {any[]} */
    const puts = [];
    const p = await h.page({
      width, height, touch, scheme,
      // "Layer" zooms to the selected layer on open; the zoom's own tests start from Fit.
      stored: mode ? { 'osd.zoom-mode': mode } : {},
      api: pretend({
        '/api/osd': (/** @type {{ method: string, body: any }} */ { method, body }) => {
          if (method === 'PUT') { puts.push(body); current = { ...osd({ ...current.settings, ...body }), ...more }; }
          return current;
        },
        '/api/signals': { catalog: [], sensors: [], signals: {} },
        'POST /api/osd/preview': { seconds: 6 },
        '/api/processes': { running: [] },
        '/api/programs': {
          front: { process: 'acc.exe', fullscreen: true }, running: ['discord'],
          games: [
            { process: 'acc.exe', name: 'Assetto Corsa Competizione', sources: ['steam'], steam_app: 805550, icon: null, running: true, others: [] },
            { process: 'cs2.exe', name: 'Counter-Strike 2', sources: ['candela', 'steam'], steam_app: 730, icon: null, running: false, others: [] },
          ],
        },
        ...api,
      }),
    });
    // A group's picture: its layers' places in a header (for "Preview as", only those that show there).
    await p.page.route('**/api/osd/groups/*/picture**', (route) => {
      const program = new URL(route.request().url()).searchParams.get('program');
      const parts = program === 'cs2.exe' ? 'main 0 0 220 96' : 'main 0 0 220 96;now_playing 0 102 260 64';
      route.fulfill({ status: 200, contentType: 'image/png', headers: { 'x-candela-size': program === 'cs2.exe' ? '220x96' : '260x166', 'x-candela-parts': parts }, body: PNG });
    });
    // The pictures: PNGs, the size of each layer at 100 % in a header.
    await p.page.route('**/api/osd/layers/*/picture**', (route) => {
      const id = decodeURIComponent(new URL(route.request().url()).pathname.split('/')[4]);
      route.fulfill({ status: 200, contentType: 'image/png', headers: { 'x-candela-size': id === 'main' ? '220x96' : '260x64' }, body: PNG });
    });
    if (init) await p.page.addInitScript(init);
    await liveService(p.page);
    await p.page.goto(`${h.url}/${hash}`);
    await shows(p.page, 'osd');
    await ready(p.page, layersDrawn);
    return { ...p, puts, set: (/** @type {any} */ next) => { current = { ...osd({ ...current.settings, ...next }), ...more }; } };
  }
  /** Waits until `n` layers or groups are drawn. @param {import('playwright-core').Page} page */
  const ready = (page, n = 2) => until(page, (k) => document.querySelectorAll('.osdp-layer:not([hidden])').length === k, n, 8000);
  /**
   * The view now: CSS pixels per screen pixel, the screen's point at the stage's
   * corner, what the zoom says, and whether the map shows.
   * @param {import('playwright-core').Page} page
   */
  const view = (page) => page.evaluate((w) => {
    const stage = /** @type {HTMLElement} */ (document.querySelector('.osdp-stage'));
    const scr = /** @type {HTMLElement} */ (document.querySelector('.osdp-screen'));
    const k = parseFloat(scr.style.width) / w;
    const m = /translate\((-?[\d.e-]+)px, (-?[\d.e-]+)px\)/.exec(scr.style.transform) || ['', '0', '0'];
    const box = stage.getBoundingClientRect();
    return {
      k, x: -Number(m[1]) / k, y: -Number(m[2]) / k,
      left: box.left + stage.clientLeft, top: box.top + stage.clientTop, width: stage.clientWidth, height: stage.clientHeight,
      level: document.querySelector('.osdp-zoom-level')?.textContent,
      map: !/** @type {HTMLElement} */ (document.querySelector('.osdp-map')).hidden,
      zoomed: stage.dataset.zoomed,
    };
  }, SCREEN.width);
  /** Waits until the zoom says `level`. @param {import('playwright-core').Page} page @param {string} level */
  const says = (page, level) => until(page, (l) => document.querySelector('.osdp-zoom-level')?.textContent === l, level);

  test('the buttons zoom from the whole screen to real size and back; the map shows only zoomed in; the zoom is kept per screen', async () => {
    const { page, problems, context } = await site({
      init: () => { localStorage.setItem('candela.osd.preview-view', '"close"'); localStorage.setItem('candela.osd.preview-map', 'false'); },
    });
    assert.equal(await page.evaluate(() => [localStorage.getItem('candela.osd.preview-view'), localStorage.getItem('candela.osd.preview-map')].join()), ',', 'the two views’ keys are gone');
    // The two views are gone; the zoom is in the panel's head.
    assert.equal(await page.getByRole('radiogroup', { name: 'View' }).count(), 0);
    const zoom = page.getByRole('group', { name: 'Zoom' });
    const fitV = await view(page);
    const size = { width: fitV.width, height: fitV.height };
    assert.ok(Math.abs(fitV.k - Math.min(fitV.width / 2560, fitV.height / 1440)) < 1e-3, `fit: ${JSON.stringify(fitV)}`);
    assert.equal(fitV.level, `${Math.round(fitV.k * 100)} %`);
    assert.equal(fitV.map, false, 'no map at fit');
    assert.equal(await zoom.getByRole('button', { name: 'Zoom out' }).isDisabled(), true, 'nothing to zoom out to');
    assert.equal(await zoom.getByRole('button', { name: 'Fit the whole screen' }).getAttribute('aria-pressed'), 'true');

    await zoom.getByRole('button', { name: 'Zoom in' }).click();
    await until(page, (k) => parseFloat(/** @type {HTMLElement} */ (document.querySelector('.osdp-screen')).style.width) / 2560 > k * 1.01, fitV.k);
    const inV = await view(page);
    assert.equal(inV.level, `${[10, 12.5, 25, 100 / 3, 50].map((p) => Math.round(p)).find((p) => p > Math.round(fitV.k * 100))} %`, 'the next stop after fit');
    assert.equal(inV.map, true, 'zoomed in: the map');
    assert.equal(inV.zoomed, 'true');
    assert.deepEqual({ width: inV.width, height: inV.height }, size, 'the stage keeps its size');

    await zoom.getByRole('button', { name: 'Real size' }).click();
    await says(page, '100 %');
    assert.equal(await zoom.getByRole('button', { name: 'Real size' }).getAttribute('aria-pressed'), 'true');
    // Real size goes to the selected layer (Performance, top left).
    const realV = await view(page);
    assert.ok(realV.x <= 16 && realV.y <= 16, `the selected layer in view: ${JSON.stringify(realV)}`);
    assert.deepEqual({ width: realV.width, height: realV.height }, size);

    // Kept for this screen: the page opened again comes back at real size.
    await until(page, () => /"zoom":1\b/.test(localStorage.getItem('candela.osd.preview-zoom') || ''));
    await page.reload();
    await shows(page, 'osd');
    await ready(page);
    await says(page, '100 %');
    assert.equal((await view(page)).map, true);

    await page.getByRole('group', { name: 'Zoom' }).getByRole('button', { name: 'Fit the whole screen' }).click();
    await says(page, fitV.level || '');
    assert.equal((await view(page)).map, false);
    await until(page, () => /"fit":true/.test(localStorage.getItem('candela.osd.preview-zoom') || ''));
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the wheel zooms around the pointer, and the point under it stays put', async () => {
    // A stage about the screen's proportions, so the whole screen fills it at fit.
    const { page, problems, context } = await site({ width: 1920, height: 712 });
    const v0 = await view(page);
    // Over the backdrop, right of the middle and low: no layer there.
    // Whole pixels, as a wheel event has them.
    const at = { x: Math.round(v0.left + v0.width * 0.7), y: Math.round(v0.top + v0.height * 0.4) };
    const under = (/** @type {Awaited<ReturnType<typeof view>>} */ v) => ({ x: v.x + (at.x - v.left) / v.k, y: v.y + (at.y - v.top) / v.k });
    const before = under(v0);
    await page.mouse.move(at.x, at.y);
    const scrollY = await page.evaluate(() => scrollY);
    for (let i = 0; i < 4; i++) await page.mouse.wheel(0, -120);
    await until(page, (k) => parseFloat(/** @type {HTMLElement} */ (document.querySelector('.osdp-screen')).style.width) / 2560 > k * 1.5, v0.k);
    const v1 = await view(page);
    const after = under(v1);
    assert.ok(Math.abs(after.x - before.x) < 1.5 && Math.abs(after.y - before.y) < 1.5, `the same point: ${JSON.stringify([before, after])}`);
    assert.equal(await page.evaluate(() => scrollY), scrollY, 'the page didn’t scroll');
    assert.equal(v1.map, true);
    // Back down past fit: the whole screen, centred.
    for (let i = 0; i < 12; i++) await page.mouse.wheel(0, 120);
    await says(page, v0.level || '');
    const v2 = await view(page);
    assert.ok(Math.abs(v2.k - v0.k) < 1e-6 && Math.abs(v2.x - v0.x) < 0.5 && Math.abs(v2.y - v0.y) < 0.5, JSON.stringify([v0, v2]));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the keys: + and − step, 1 is real size, 0 the whole screen; zoomed in, the arrows look around', async () => {
    const { page, problems, context } = await site();
    const fitLevel = (await view(page)).level;
    await page.locator('.osdp-stage').focus();
    await page.keyboard.press('1');
    await says(page, '100 %');
    await page.keyboard.press('+');
    await says(page, '150 %');
    await page.keyboard.press('+');
    await says(page, '200 %');
    await page.keyboard.press('-');
    await says(page, '150 %');
    await page.keyboard.press('-');
    await says(page, '100 %');
    const a = await view(page);
    await page.keyboard.press('ArrowRight');
    await until(page, (x) => {
      const scr = /** @type {HTMLElement} */ (document.querySelector('.osdp-screen'));
      return -parseFloat(/translate\((-?[\d.e-]+)px/.exec(scr.style.transform)?.[1] || '0') > x + 10;
    }, a.x);
    await page.keyboard.press('0');
    await says(page, fitLevel || '');
    await page.keyboard.press('-');
    await page.waitForTimeout(100);
    assert.equal((await view(page)).level, fitLevel, 'no further out than the whole screen');
    // Keys with Ctrl are the browser's.
    await page.keyboard.press('Control+=');
    await page.waitForTimeout(100);
    assert.equal((await view(page)).level, fitLevel);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a layer dragged while zoomed in lands where it was dropped, in the screen’s pixels', async () => {
    const { page, problems, context, puts } = await site({ width: 1920 });
    await page.locator('.osdp-stage').focus();
    await page.keyboard.press('1');
    await says(page, '100 %');
    await page.keyboard.press('+');
    await says(page, '150 %');
    await page.keyboard.press('+');
    await says(page, '200 %');
    // Focused, the layer comes into the view.
    await page.locator('.osdp-layer[data-id="main"]').focus();
    await until(page, () => {
      const r = document.querySelector('.osdp-layer[data-id="main"]')?.getBoundingClientRect();
      const s = document.querySelector('.osdp-stage')?.getBoundingClientRect();
      return !!r && !!s && r.left >= s.left && r.top >= s.top && r.right <= s.right && r.bottom <= s.bottom;
    });
    const layerBox = /** @type {{ x: number, y: number, width: number, height: number }} */ (await page.locator('.osdp-layer[data-id="main"]').boundingBox());
    assert.ok(Math.abs(layerBox.width - 440) < 1, `220 px drawn at twice its size: ${layerBox.width}`);
    const from = { x: layerBox.x + 40, y: layerBox.y + 30 };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    for (let i = 1; i <= 5; i++) await page.mouse.move(from.x + i * 20, from.y + i * 12);
    await page.mouse.up();
    for (let i = 0; i < 80 && !puts.some((b) => Array.isArray(b?.layers)); i++) await page.waitForTimeout(50);
    const put = puts.find((b) => Array.isArray(b?.layers));
    assert.ok(put, `a PUT with the layers: ${JSON.stringify(puts)}`);
    const main = put.layers.find((/** @type {any} */ l) => l.id === 'main');
    // 100 by 60 CSS pixels at 200 %: 50 by 30 of the screen's.
    assert.deepEqual({ anchor: main.anchor, offset: main.offset }, { anchor: 'top_left', offset: [66, 46] });
    // Still zoomed in after the save.
    assert.equal((await view(page)).level, '200 %');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a name typed for one layer is saved for it when another layer is pressed in the preview', async () => {
    const { page, problems, context, puts } = await site();
    await page.locator('.osdp-layer-row[data-id="main"] .osdp-layer-pick').click();
    await page.getByLabel('Name of the layer').fill('Frames');
    const box = /** @type {{ x: number, y: number, width: number, height: number }} */ (await page.locator('.osdp-layer[data-id="now_playing"]').boundingBox());
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.up();
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('input[aria-label="Name of the layer"]'))?.placeholder === 'Now playing');
    for (let i = 0; i < 80 && !puts.some((b) => Array.isArray(b?.layers)); i++) await page.waitForTimeout(50);
    const put = puts.find((b) => Array.isArray(b?.layers));
    assert.ok(put, `a PUT with the layers: ${JSON.stringify(puts)}`);
    assert.deepEqual(put.layers.map((/** @type {any} */ l) => [l.id, l.name, l.metrics]), [['main', 'Frames', ['fps']], ['now_playing', 'Now playing', []]]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the Now playing layer has “Show the cover”, on by default; switched off it is saved', async () => {
    const { page, problems, context, puts } = await site();
    await page.locator('.osdp-layer-row[data-id="now_playing"] .osdp-layer-pick').click();
    const cover = page.getByRole('switch', { name: 'Show the cover' });
    await cover.waitFor();
    assert.equal(await cover.isChecked(), true);
    await cover.click();
    for (let i = 0; i < 80 && !puts.some((b) => Array.isArray(b?.layers)); i++) await page.waitForTimeout(50);
    const put = puts.find((b) => Array.isArray(b?.layers));
    assert.ok(put, `a PUT with the layers: ${JSON.stringify(puts)}`);
    assert.equal(put.layers.find((/** @type {any} */ l) => l.id === 'now_playing').cover, false);
    assert.equal(put.layers.find((/** @type {any} */ l) => l.id === 'main').cover, true, 'other layers untouched');
    await until(page, () => !/** @type {HTMLInputElement} */ (document.querySelector('input[aria-label="Show the cover"]'))?.checked);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a section link takes the keyboard along: the next Tab is in that section', async () => {
    const { page, problems, context } = await site();
    await page.locator('.osdp-layer-row[data-id="main"] .osdp-layer-pick').click();
    const link = page.locator('.osds-insp-nav button[data-to="place"]');
    await link.focus();
    await page.keyboard.press('Enter');
    await until(page, () => document.activeElement?.closest('.osdp-sec')?.getAttribute('data-sec'), 'place');
    assert.equal(await page.evaluate(() => document.activeElement?.tagName), 'H3');
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement?.closest('.osdp-sec')?.getAttribute('data-sec')), 'place');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a new point under Place puts the layer in the middle along a middle axis and keeps its gap at an edge', async () => {
    const { page, problems, context, puts } = await site();
    await page.locator('.osdp-layer-row[data-id="main"] .osdp-layer-pick').click();
    const saved = async (n) => {
      for (let i = 0; i < 80 && puts.filter((b) => Array.isArray(b?.layers)).length < n; i++) await page.waitForTimeout(50);
      const main = puts.filter((b) => Array.isArray(b?.layers))[n - 1]?.layers.find((/** @type {any} */ l) => l.id === 'main');
      return main && { anchor: main.anchor, offset: main.offset };
    };
    await page.locator('.osdp-anchor.a-top input').check();
    assert.deepEqual(await saved(1), { anchor: 'top', offset: [0, 16] });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  /** A Notifications layer as the service makes it. */
  const NOTIFICATIONS = { id: 'notifications', name: 'Notifications', enabled: true, kind: 'notifications', anchor: 'top_right', offset: [16, 16], monitor: 'foreground', scale: 1, opacity: 1, metrics: [], show: 'always', seconds: 8, cover: true, alerts: true, windows: 'none' };

  test('the Notifications layer: Candela’s alerts, Windows’ notifications and what stays are saved; Windows’ refusal is said only when they are asked for', async () => {
    const { page, problems, context, puts } = await site({
      layersDrawn: 3, settings: { layers: [...osd().settings.layers, NOTIFICATIONS] },
      more: { windows_notifications: { supported: true, denied: true, problem: null } },
    });
    await page.locator('.osdp-layer-row[data-id="notifications"] .osdp-layer-pick').click();
    const layer = (/** @type {any} */ b) => b?.layers?.find((/** @type {any} */ l) => l.id === 'notifications');
    const windows = page.getByRole('combobox', { name: 'Notifications from Windows' });
    await windows.waitFor();
    assert.equal(await windows.inputValue(), 'none', 'off until the user asks for them');
    assert.equal(await page.locator('.osds-insp .note').count(), 0);
    await windows.selectOption('held_back');
    assert.equal(layer(await saved(puts, (b) => layer(b)?.windows === 'held_back')).alerts, true);
    await page.locator('.osds-insp .note', { hasText: 'Windows' }).waitFor();
    await page.getByRole('combobox', { name: 'After these seconds' }).selectOption('on_change');
    await saved(puts, (b) => layer(b)?.show === 'on_change');
    // Without the alerts there is nothing whose name could stay.
    await page.getByRole('switch', { name: 'Show Candela’s alerts' }).click();
    const last = await saved(puts, (b) => layer(b)?.alerts === false);
    assert.equal(layer(last).windows, 'held_back');
    assert.deepEqual(last.layers.slice(0, 2).map((/** @type {any} */ l) => l.id), ['main', 'now_playing'], 'other layers untouched');
    await until(page, () => !document.querySelector('select[aria-label="After these seconds"]'));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the Notifications layer says when notifications are turned off in Windows, once they are asked for', async () => {
    const { page, problems, context, puts } = await site({
      layersDrawn: 3, settings: { layers: [...osd().settings.layers, NOTIFICATIONS] },
      more: { windows_notifications: { supported: true, denied: false, off: true, problem: 'Notifications are turned off in Windows' } },
    });
    await page.locator('.osdp-layer-row[data-id="notifications"] .osdp-layer-pick').click();
    const windows = page.getByRole('combobox', { name: 'Notifications from Windows' });
    await windows.waitFor();
    assert.equal(await page.locator('.osds-insp .note').count(), 0);
    await windows.selectOption('all');
    await saved(puts, (b) => b?.layers?.some((/** @type {any} */ l) => l.windows === 'all'));
    await page.locator('.osds-insp .note', { hasText: 'Do Not Disturb' }).waitFor();
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the sound for messages Windows hides: chosen once they are asked for, saved with its volume; one deleted goes from every layer', async () => {
    const id = '00000000000000aa';
    let own = [{ id, name: 'Horn', seconds: 1, bytes: 9, used_by: ['Notifications', 'Performance'] }];
    const layers = [{ ...osd().settings.layers[0], sound: id, sound_volume: 80 }, osd().settings.layers[1], { ...NOTIFICATIONS, sound: 'none', sound_volume: 80 }];
    const { page, problems, context, puts } = await site({
      layersDrawn: 3, settings: { layers },
      api: {
        'GET /api/sounds': () => ({ supported: true, built_in: [{ id: 'ariel', name: 'Ariel', seconds: 1 }], own, stored: 9, limits: { max_seconds: 15 } }),
        [`DELETE /api/sounds/${id}`]: () => { own = []; return { ok: true, changed: ['Notifications', 'Performance'] }; },
      },
    });
    await page.locator('.osdp-layer-row[data-id="notifications"] .osdp-layer-pick').click();
    const layer = (/** @type {any} */ b) => b?.layers?.find((/** @type {any} */ l) => l.id === 'notifications');
    const windows = page.getByRole('combobox', { name: 'Notifications from Windows' });
    await windows.waitFor();
    const sound = page.locator('.osds-insp').getByRole('combobox', { name: 'Sound' });
    assert.equal(await sound.count(), 0);
    await windows.selectOption('held_back');
    await sound.waitFor();
    assert.deepEqual(await sound.locator('option').allTextContents(), ['Windows default', 'None', 'Ariel', 'Horn', 'Your own file…']);
    // Its labels and controls line up with the rows around it.
    const lefts = await page.evaluate(() => ['.form > .lab', 'cd-form .lab', '.form > .ctl', 'cd-form .ctl']
      .map((s) => Math.round(/** @type {Element} */ (document.querySelector(`.osds-insp [data-sec="notifications"] ${s}`)).getBoundingClientRect().left)));
    assert.deepEqual([lefts[1], lefts[3]], [lefts[0], lefts[2]]);

    // Windows is silent for these: its own sound too is Candela's to play, as loud as the user wants.
    await sound.dispatchEvent('pointerdown');
    await sound.selectOption({ label: 'Windows default' });
    await saved(puts, (b) => layer(b)?.sound === 'windows');
    await page.locator('.osds-insp').getByRole('slider', { name: 'Volume' }).waitFor();

    await sound.dispatchEvent('pointerdown');
    await sound.selectOption('ariel');
    await saved(puts, (b) => layer(b)?.sound === 'ariel');
    const volume = page.locator('.osds-insp').getByRole('spinbutton', { name: 'Volume in %' });
    await volume.fill('50');
    await volume.press('Enter');
    assert.equal(layer(await saved(puts, (b) => layer(b)?.sound_volume === 50)).sound, 'ariel');

    await sound.dispatchEvent('pointerdown');
    await sound.selectOption({ label: 'Horn' });
    await saved(puts, (b) => layer(b)?.sound === id);
    await page.getByRole('button', { name: 'Delete “Horn”' }).click();
    await page.getByRole('dialog', { name: 'Delete “Horn”?' }).getByRole('button', { name: 'Delete' }).click();
    // The other layer that had it, too.
    await saved(puts, (b) => layer(b)?.sound === 'none' && b.layers[0].sound === 'none');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a layer picked at the end of a list that scrolls stays in view', async () => {
    const many = Array.from({ length: 6 }, (_, i) => ({ ...osd().settings.layers[1], id: `song-${i}`, name: `Song ${i}`, offset: [16, 80 * i] }));
    const { page, problems, context } = await site({ width: 1024, height: 700, layersDrawn: 8, settings: { layers: [...osd().settings.layers, ...many] } });
    await page.locator('.osdp-layer-row[data-id="song-5"] .osdp-layer-pick').click();
    await until(page, () => document.querySelector('.osdp-layer-row.selected')?.getAttribute('data-id') === 'song-5');
    const seen = await page.evaluate(() => {
      const list = /** @type {HTMLElement} */ (document.querySelector('.osds-list')).getBoundingClientRect();
      const row = /** @type {HTMLElement} */ (document.querySelector('.osdp-layer-row.selected')).getBoundingClientRect();
      return { scrolls: document.querySelector('.osds-list')?.scrollTop ?? 0, inView: row.top >= list.top - 1 && row.bottom <= list.bottom + 1 };
    });
    assert.ok(seen.scrolls > 0 && seen.inView, JSON.stringify(seen));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  /** Settings with both layers in the group "HUD", the song layer only in ACC. */
  const grouped = () => {
    const base = osd().settings;
    return {
      groups: [{ id: 'hud', name: 'HUD', enabled: true, anchor: 'top_right', offset: [20, 20], monitor: 'foreground', scale: 1, opacity: 1, direction: 'down', gap: 6, align: 'end', background: { plate: false, color: '#111214', opacity: 0.784, radius: 6, padding: 8, border_color: '#ffffff', border_width: 0, edge: 'none' }, when: 'always', programs: [] }],
      layers: base.layers.map((l) => ({ ...l, group: 'hud', when: l.id === 'now_playing' ? 'only' : 'group', programs: l.id === 'now_playing' ? ['acc.exe'] : [] })),
    };
  };

  test('a group is one picture; a click selects the layer under it, a drag moves the group', async () => {
    const { page, problems, context, puts } = await site({ settings: grouped(), layersDrawn: 1 });
    const g = page.locator('.osdp-layer[data-id="group:hud"]');
    await g.waitFor();
    // The list: the group, its two layers under it.
    const rows = await page.locator('.osdp-layer-row').evaluateAll((els) => els.map((e) => `${e.classList.contains('nested') ? '  ' : ''}${e.getAttribute('data-id')}`));
    assert.deepEqual(rows, ['group:hud', '  main', '  now_playing']);
    // Top right, 20 px in: the picture's right edge 20 screen pixels from the screen's.
    const box = /** @type {{ x: number, y: number, width: number, height: number }} */ (await g.boundingBox());
    const k = (await view(page)).k;
    assert.ok(Math.abs(box.width - 260 * k) < 1.5, `260 px wide at ${k}: ${box.width}`);
    // A click low in the picture selects the song layer, outlined inside the group.
    await page.mouse.click(box.x + box.width / 2, box.y + box.height * 0.9);
    await until(page, () => document.querySelector('.osdp-layer-row[data-id="now_playing"]')?.classList.contains('selected'));
    await until(page, () => !/** @type {HTMLElement} */ (document.querySelector('.osdp-layer[data-id="group:hud"] .osdp-part')).hidden);
    // Its inspector: in the group, no place of its own (only the group's choice), "Only in" ACC by name.
    await page.locator('.osds-insp .osds-name').waitFor();
    assert.equal(await page.locator('.osds-insp .osdp-anchors').count(), 0, 'placed by its group');
    await page.locator('.osdp-inspector .pp-chip', { hasText: 'Assetto Corsa Competizione' }).waitFor();
    // A drag moves the whole group.
    const from = { x: box.x + 20, y: box.y + 10 };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    for (let i = 1; i <= 5; i++) await page.mouse.move(from.x - i * 10, from.y + i * 8);
    await page.mouse.up();
    for (let i = 0; i < 80 && !puts.some((b) => Array.isArray(b?.groups)); i++) await page.waitForTimeout(50);
    const put = puts.find((b) => Array.isArray(b?.groups));
    assert.ok(put, `a PUT with the groups: ${JSON.stringify(puts)}`);
    assert.equal(put.groups[0].anchor, 'top_right');
    assert.ok(put.groups[0].offset[0] > 20 && put.groups[0].offset[1] > 20, JSON.stringify(put.groups[0].offset));
    assert.ok(!puts.some((b) => Array.isArray(b?.layers)), 'the layers keep their places');
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('“Preview as” draws what one game gets, and “Show on screen” shows it as over that game', async () => {
    const { page, problems, context } = await site({ settings: grouped(), layersDrawn: 1 });
    const as = page.getByRole('combobox', { name: 'Preview as' });
    await until(page, () => [...document.querySelectorAll('select.osdp-as option')].some((o) => /acc\.exe|Assetto/.test(o.textContent || '')));
    const requests = [];
    page.on('request', (r) => { if (r.url().includes('/api/osd/')) requests.push([r.method(), r.url(), r.postData()]); });
    await as.selectOption({ label: 'As in any other program' });
    await until(page, () => /** @type {HTMLElement} */ (document.querySelector('.osdp-layer[data-id="group:hud"]')).style.width !== '');
    await page.waitForTimeout(200);
    assert.ok(requests.some(([m, u]) => m === 'GET' && /groups\/hud\/picture.*program=-/.test(u)), JSON.stringify(requests));
    await page.getByRole('button', { name: 'Show on screen' }).click();
    await until(page, () => true);
    for (let i = 0; i < 40 && !requests.some(([m]) => m === 'POST'); i++) await page.waitForTimeout(50);
    const post = requests.find(([m]) => m === 'POST');
    assert.ok(post && JSON.parse(post[2]).program === '-', JSON.stringify(post));
    assert.deepEqual(real(problems).filter((x) => !/preview/.test(String(x))), []);
    await context.close();
  });

  test('games are chosen in the picker: search, tick, Done; the layer then shows only in them', async () => {
    const { page, problems, context, puts } = await site();
    await page.locator('.osdp-layer-row[data-id="main"] .osdp-layer-pick').click();
    await page.locator('.osds-insp').getByRole('combobox', { name: 'Over' }).selectOption('only');
    for (let i = 0; i < 80 && !puts.some((b) => b?.layers?.[0]?.when === 'only'); i++) await page.waitForTimeout(50);
    await page.getByRole('button', { name: 'Choose games' }).click();
    const dlg = page.getByRole('dialog');
    await dlg.getByText('Counter-Strike 2').waitFor();
    // Running first, installed after.
    const heads = await dlg.locator('.pp-head').evaluateAll((els) => els.map((e) => e.textContent?.replace(/\s*\d+$/, '')));
    assert.deepEqual(heads.slice(0, 2), ['Running now', 'Installed games']);
    await dlg.getByRole('searchbox').fill('counter');
    await dlg.getByRole('checkbox', { name: /Counter-Strike 2/ }).check();
    // A program typed by name.
    await dlg.getByRole('searchbox').fill('mygame');
    await dlg.getByRole('button', { name: /Add mygame\.exe/ }).click();
    await dlg.getByRole('button', { name: 'Done' }).click();
    for (let i = 0; i < 80 && !puts.some((b) => (b?.layers?.[0]?.programs || []).length === 2); i++) await page.waitForTimeout(50);
    const put = [...puts].reverse().find((b) => Array.isArray(b?.layers));
    assert.deepEqual(put.layers[0].programs, ['cs2.exe', 'mygame.exe']);
    assert.equal(put.layers[0].when, 'only');
    await page.locator('.pp-chip', { hasText: 'Counter-Strike 2' }).waitFor();
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a layer and a group show only in fullscreen and games: one pick in “Over”, marked in the rail', async () => {
    const start0 = grouped();
    const { page, problems, context, puts } = await site({ settings: { ...start0, layers: start0.layers.map((l) => (l.id === 'main' ? { ...l, group: '' } : l)) } });
    const over = page.locator('.osds-insp').getByRole('combobox', { name: 'Over' });
    /** @param {(b: any) => boolean} ok */
    const saved = async (ok) => { for (let i = 0; i < 80 && !puts.some(ok); i++) await page.waitForTimeout(50); assert.ok(puts.some(ok), JSON.stringify(puts)); };
    await page.locator('.osdp-layer-row[data-id="main"] .osdp-layer-pick').click();
    await until(page, () => document.querySelectorAll('.osds-insp [data-sec="shows"] option').length === 4);
    assert.deepEqual(await over.locator('option').allTextContents(), ['Always', 'Fullscreen and games', 'Only in…', 'All but…']);
    await over.selectOption('games');
    await saved((b) => b?.layers?.find((/** @type {any} */ l) => l.id === 'main')?.when === 'games');
    await page.locator('.osdp-layer-row[data-id="main"]').getByRole('img', { name: 'Shows in: Fullscreen and games' }).waitFor();
    assert.equal(await over.inputValue(), 'games');
    assert.equal(await page.locator('.osds-insp').getByRole('button', { name: 'Choose games' }).count(), 0, 'nothing more to choose');
    // The group, and the song layer in it, whose own programs stay kept but aren’t shown.
    await page.locator('.osdp-layer-row[data-id="group:hud"] .osdp-layer-pick').click();
    await page.getByRole('textbox', { name: 'Name of the group' }).waitFor();
    await over.selectOption('games');
    await saved((b) => b?.groups?.[0]?.when === 'games');
    await page.locator('.osdp-layer-row[data-id="group:hud"]').getByRole('img', { name: 'Shows in: Fullscreen and games' }).waitFor();
    await page.locator('.osdp-layer-row[data-id="now_playing"] .osdp-layer-pick').click();
    await page.getByRole('textbox', { name: 'Name of the layer' }).waitFor();
    assert.deepEqual(await over.locator('option').allTextContents(), ['Like its group', 'Always', 'Fullscreen and games', 'Only in…', 'All but…']);
    await over.selectOption('games');
    await until(page, () => !document.querySelector('.osds-insp .pp-chip'));
    // As in any other program: neither.
    await page.getByRole('combobox', { name: 'Preview as' }).selectOption('-');
    await until(page, () => !document.querySelector('.osdp-layer[data-id="main"]:not([hidden])'));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a background preset is saved as the layer’s background', async () => {
    const { page, problems, context, puts } = await site();
    await page.locator('.osdp-layer-row[data-id="main"] .osdp-layer-pick').click();
    await page.getByRole('group', { name: 'Start from' }).getByRole('button', { name: 'Glass' }).click();
    for (let i = 0; i < 80 && !puts.some((b) => b?.layers?.[0]?.background); i++) await page.waitForTimeout(50);
    const put = puts.find((b) => b?.layers?.[0]?.background);
    assert.equal(put.layers[0].background.border_width, 1);
    assert.equal(put.layers[0].background.edge, 'shadow');
    assert.equal(put.layers[0].plate, undefined, 'the old switch goes');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  /** What the service says to a key while one is pressed for the display. @param {ReturnType<typeof keyboardService>} svc */
  const keysAsked = (svc) => Object.fromEntries(['check', 'pause', 'heard'].map((k) => [`POST /api/hotkeys/${k}`, svc.api[`POST /api/hotkeys/${k}`]]));

  test('its key: pressed on a German keyboard it shows as it stands there; one that is a hotkey already is refused', async () => {
    const svc = keyboardService({ hotkeys: [{ key: 'Ctrl+Alt+P', do: { action: 'profile_next' } }] });
    const { page, problems, context, puts } = await site({
      hash: '#/osd/settings/when',
      api: keysAsked(svc),
    });
    const field = page.getByRole('button', { name: /^Show and hide: / });
    const says = (/** @type {string} */ name) => until(page, (want) => document.querySelector('cd-hotkey .kit-hotkey-key')?.getAttribute('aria-label') === want, `Show and hide: ${name}`);
    await says('Ctrl+Shift+O');
    await field.click();
    await page.keyboard.press('Control+Alt+KeyP');
    await until(page, () => /Ctrl\+Alt\+P is already the key for “Next profile”/.test(document.querySelector('cd-hotkey [role="alert"]')?.textContent ?? ''));
    assert.deepEqual(puts, []);
    await page.keyboard.press('Control+Alt+Semicolon');
    await says('Ctrl+Alt+Ö');
    assert.deepEqual(puts, [{ hotkey: 'Ctrl+Alt+Oem3' }]);
    assert.deepEqual(svc.state.paused, [60, 0], 'Candela’s hotkeys stay still while it records');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('fewer words: the state said once, the preview’s and the layers’ help behind "?"', async () => {
    const { page, problems, context } = await site();
    const master = page.locator('.osds-master');
    const words = (await master.innerText()).split(/\s+/).filter((w) => /^(On|Off)$/.test(w));
    assert.ok(words.length <= 1, `the state once: ${await master.innerText()}`);
    // No paragraph in the preview or the rail: their help opens from "?" beside their names.
    assert.equal(await page.locator('.osds-centre p.help, .osds-rail p.help').count(), 0);
    await page.locator('.osds-bar').getByRole('button', { name: 'About the preview' }).click();
    assert.match(await page.locator('.tip-body').first().innerText(), /Drag a layer to move it/);
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.osds-rail-head').getByRole('button', { name: 'About layers' }).count(), 1);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the state at the top is whole at every width, the longest hint too', async () => {
    const status = { running: true, shown: false, layers: [], hidden_by_hotkey: false, waiting: true, preview_s: null };
    const { page, problems, context } = await site({ settings: { enabled: true, show_on: 'fullscreen' }, more: { status } });
    await until(page, () => document.querySelector('.osds-state-text')?.textContent === 'Waiting for a fullscreen window', undefined, 8000);
    for (const width of [390, 900, 1100, 1279, 1280, 1680, 2560, 5120]) {
      await page.setViewportSize({ width, height: width < 900 ? 844 : 900 });
      await page.waitForTimeout(100);
      const s = await page.evaluate(() => {
        const el = /** @type {HTMLElement} */ (document.querySelector('.osds-state-text'));
        const r = el.getBoundingClientRect();
        return { shown: r.width > 0 && getComputedStyle(el).display !== 'none', cut: el.scrollWidth - el.clientWidth, inside: r.right <= innerWidth };
      });
      assert.deepEqual(s, { shown: true, cut: 0, inside: true }, `${width} px`);
    }
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a right click on a layer shows its menu: edit, show or hide, remove (asked first)', async () => {
    const { page, problems, context, puts } = await site();
    const row = '.osdp-layer-row[data-id="now_playing"]';
    await page.click(`${row} .osdp-layer-name`, { button: 'right' });
    await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
    const menu = await page.evaluate(() => {
      const panel = document.querySelector('cd-context-menu [role="menu"]:popover-open');
      return [panel?.getAttribute('aria-label'), ...[...(panel?.querySelectorAll('.kit-menu-item') ?? [])].map((el) => `${el.textContent?.trim()}${el.matches('.danger') ? ' (danger)' : ''}`)];
    });
    assert.deepEqual(menu, ['Menu for Now playing', 'Edit', 'Hide', 'Rename', 'Copy name', 'Remove… (danger)']);
    await page.click('cd-context-menu .kit-menu-item:has-text("Hide")');
    for (let i = 0; i < 80 && !puts.some((b) => Array.isArray(b?.layers)); i++) await page.waitForTimeout(50);
    assert.deepEqual(puts.at(-1).layers.map((/** @type {any} */ l) => [l.id, l.enabled]), [['main', true], ['now_playing', false]]);
    // Remove asks first; Cancel keeps it.
    await page.click(`${row} .osdp-layer-name`, { button: 'right' });
    await page.click('cd-context-menu .kit-menu-item:has-text("Remove")');
    await page.waitForSelector('dialog[open]');
    const n = puts.length;
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog[open]'));
    assert.equal(puts.length, n);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
  /** Waits until the page has saved a body that `ok` takes. @param {any[]} puts @param {(b: any) => boolean} ok */
  const saved = async (puts, ok) => {
    for (let i = 0; i < 100 && !puts.some(ok); i++) await new Promise((r) => setTimeout(r, 50));
    const b = [...puts].reverse().find(ok);
    assert.ok(b, `a PUT as wanted: ${JSON.stringify(puts)}`);
    return b;
  };
  /** The page's own scroll and the frame's bottom. @param {import('playwright-core').Page} page */
  const fits = (page) => page.evaluate(() => {
    const f = /** @type {HTMLElement} */ (document.querySelector('.osds')).getBoundingClientRect();
    const s = document.scrollingElement;
    return { scrollH: s?.scrollHeight ?? 0, scrollW: s?.scrollWidth ?? 0, innerH: innerHeight, innerW: innerWidth, bottom: Math.round(f.bottom), right: Math.round(f.right) };
  });

  for (const [width, height] of [[1440, 900], [1920, 1080]]) {
    test(`at ${width} × ${height} the page fits the window: no page scroll, the three columns side by side`, async () => {
      const { page, problems, context } = await site({ width, height, mode: 'layer' });
      const f = await fits(page);
      assert.ok(f.scrollH <= f.innerH && f.scrollW <= f.innerW, JSON.stringify(f));
      assert.ok(f.bottom <= f.innerH, `the frame ends in the window: ${JSON.stringify(f)}`);
      const boxes = await page.evaluate(() => ['.osds-rail', '.osds-centre', '.osds-insp'].map((sel) => {
        const r = /** @type {HTMLElement} */ (document.querySelector(sel)).getBoundingClientRect();
        return { left: r.left, right: r.right, top: r.top, width: r.width };
      }));
      assert.ok(boxes[0].right <= boxes[1].left + 1 && boxes[1].right <= boxes[2].left + 1, JSON.stringify(boxes));
      assert.ok(boxes[1].width > boxes[0].width + boxes[2].width - 200, `the preview takes most of the room: ${JSON.stringify(boxes)}`);
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }

  test('from 390 to 5120 px: nothing wider than the window; side by side from 900 px without a page scroll, stacked (rail, preview, inspector) below', async () => {
    const { page, problems, context } = await site({ width: 1280, height: 900, mode: 'layer' });
    for (const width of [390, 600, 899, 900, 1100, 1279, 1280, 1680, 2560, 3840, 5120]) {
      await page.setViewportSize({ width, height: width < 900 ? 844 : Math.min(1440, Math.max(720, Math.round(width * 0.5625))) });
      await page.waitForTimeout(150);
      const f = await fits(page);
      assert.ok(f.scrollW <= f.innerW, `${width}: no sideways scroll ${JSON.stringify(f)}`);
      const order = await page.evaluate(() => ['.osds-rail', '.osds-centre', '.osds-insp'].map((sel) => {
        const r = /** @type {HTMLElement} */ (document.querySelector(sel)).getBoundingClientRect();
        return { top: Math.round(r.top), left: Math.round(r.left), width: Math.round(r.width), height: Math.round(r.height) };
      }));
      if (width >= 900) {
        assert.ok(f.scrollH <= f.innerH, `${width}: no page scroll ${JSON.stringify(f)}`);
        assert.ok(order[1].height > 300, `${width}: the preview has height ${JSON.stringify(order)}`);
      } else {
        assert.ok(order[0].top < order[1].top && order[1].top < order[2].top, `${width}: stacked ${JSON.stringify(order)}`);
        assert.ok(order.every((o) => o.width === order[0].width && o.width > 300), `${width}: the frame's width each ${JSON.stringify(order)}`);
        assert.ok(order[1].height >= 180, `${width}: the preview keeps a height ${JSON.stringify(order)}`);
      }
      if (width >= 2560) assert.ok(order[2].width >= 440, `${width}: a wider inspector ${JSON.stringify(order)}`);
    }
    // At 1100 "Preview as" has room and the jump links wrap rather than scroll sideways.
    await page.setViewportSize({ width: 1100, height: 800 });
    await page.waitForTimeout(150);
    const narrow = await page.evaluate(() => {
      const nav = /** @type {HTMLElement} */ (document.querySelector('.osds-insp-nav'));
      return { as: document.querySelector('.osdp-as')?.getBoundingClientRect().width ?? 0, navScroll: nav.scrollWidth - nav.clientWidth };
    });
    assert.ok(narrow.as >= 140 && narrow.navScroll <= 0, JSON.stringify(narrow));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('“Layer” (the default) zooms to the selected layer and holds when the data changes underneath; Fit shows all; another layer chosen is zoomed to', async () => {
    const { page, problems, context, set } = await site({ width: 1440, height: 900, mode: null });
    // The first layer is selected on open and zoomed to.
    await until(page, () => document.querySelector('.osdp-zoom-level')?.textContent !== '' && document.querySelector('.osdp-stage')?.getAttribute('data-zoomed') === 'true', undefined, 6000);
    const layer = page.getByRole('button', { name: 'Zoom to the selected layer' });
    assert.equal(await layer.getAttribute('aria-pressed'), 'true');
    const zoomedLevel = (await view(page)).level;
    const inView = () => page.evaluate(() => {
      const r = document.querySelector('.osdp-layer[data-id="main"]')?.getBoundingClientRect();
      const st = document.querySelector('.osdp-stage')?.getBoundingClientRect();
      return !!r && !!st && r.left >= st.left - 1 && r.right <= st.right + 1 && r.top >= st.top - 1 && r.bottom <= st.bottom + 1;
    });
    assert.ok(await inView(), 'the layer in view');
    // Another window saves meanwhile (a name, the other layer's place): the polls bring it; the zoom holds.
    set({ layers: osd().settings.layers.map((l) => (l.id === 'now_playing' ? { ...l, name: 'Song', offset: [40, 80] } : l)) });
    await until(page, () => [...document.querySelectorAll('.osdp-layer-name')].some((e) => e.textContent === 'Song'), undefined, 4000);
    await page.waitForTimeout(1300);
    assert.equal((await view(page)).level, zoomedLevel, 'the zoom holds through the polls');
    assert.ok(await inView());
    // Fit: the whole screen, and kept.
    await page.getByRole('button', { name: 'Fit the whole screen' }).click();
    await until(page, () => document.querySelector('.osdp-stage')?.getAttribute('data-zoomed') === 'false');
    assert.equal(await page.evaluate(() => localStorage.getItem('candela.osd.zoom-mode')), '"fit"');
    // Layer again; another layer chosen is zoomed to.
    await layer.click();
    await until(page, () => document.querySelector('.osdp-stage')?.getAttribute('data-zoomed') === 'true');
    await page.locator('.osdp-layer-row[data-id="now_playing"] .osdp-layer-pick').click();
    await until(page, () => {
      const r = document.querySelector('.osdp-layer[data-id="now_playing"]')?.getBoundingClientRect();
      const st = document.querySelector('.osdp-stage')?.getBoundingClientRect();
      return !!r && !!st && r.width > 0 && r.left >= st.left - 1 && r.right <= st.right + 1 && r.top >= st.top - 1 && r.bottom <= st.bottom + 1;
    });
    // The selected layer removed by another window: nothing is selected, the whole screen shows.
    set({ layers: osd().settings.layers.filter((l) => l.id !== 'now_playing') });
    await page.locator('.osds-addlist').waitFor({ timeout: 4000 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('editing the place and the background keeps the preview in view and follows it', async () => {
    const { page, problems, context, puts } = await site({ width: 1440, height: 900, mode: 'layer' });
    await page.locator('.osds-insp-nav button', { hasText: 'Place' }).click();
    await page.getByRole('radio', { name: 'Bottom right' }).check();
    const b = await saved(puts, (x) => x?.layers?.[0]?.anchor === 'bottom_right');
    assert.deepEqual(b.layers[0].offset, [16, 16]);
    // The layer, now bottom right, is followed into the view; the page didn't scroll.
    await until(page, () => {
      const r = document.querySelector('.osdp-layer[data-id="main"]')?.getBoundingClientRect();
      const st = document.querySelector('.osdp-stage')?.getBoundingClientRect();
      return !!r && !!st && r.right <= st.right + 1 && r.bottom <= st.bottom + 1 && r.left >= st.left - 1;
    }, undefined, 4000);
    await page.locator('.osds-insp-nav button', { hasText: 'Background' }).click();
    await page.getByRole('group', { name: 'Start from' }).getByRole('button', { name: 'Solid' }).click();
    await saved(puts, (x) => x?.layers?.[0]?.background?.opacity === 1);
    const f = await fits(page);
    assert.ok(f.scrollH <= f.innerH, JSON.stringify(f));
    const stage = await page.locator('.osdp-stage').boundingBox();
    assert.ok(stage && stage.y >= 0 && stage.y + stage.height <= 900 && stage.width > 400, JSON.stringify(stage));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Display settings: a sheet that leaves the preview in view, with its own address; the frame-rate chip and a link open it at the frame rate', async () => {
    const more = { frame_rate: { measuring: true, fps: 141.7, etw: 'off', rtss: true, source: 'rtss', process: 'game.exe', lows: null }, foreground: { process: 'game.exe', fullscreen: true } };
    const { page, problems, context, puts } = await site({ width: 1440, height: 900, more, api: keysAsked(keyboardService()) });
    await page.getByRole('button', { name: 'Display settings' }).click();
    const sheet = page.locator('dialog.kit-sheet:popover-open');
    await sheet.waitFor();
    assert.match(page.url(), /#\/osd\/settings$/);
    // The preview stays whole, left of the sheet; the inspector steps aside.
    await page.waitForTimeout(400);
    const [st, sh] = await Promise.all([page.locator('.osdp-stage').boundingBox(), sheet.boundingBox()]);
    assert.ok(st && sh && st.x + st.width <= sh.x + 1 && st.width > 300, JSON.stringify([st, sh]));
    assert.equal(await page.locator('.osds-insp').evaluate((e) => getComputedStyle(e).visibility), 'hidden');
    // The display's switch stays in reach above it.
    assert.ok(await page.getByRole('switch', { name: 'Show the on-screen display' }).isVisible());
    // Everything set once: the text style, the key, the windows, the updates, the frame rate.
    const text = await sheet.innerText();
    for (const name of ['Text style', 'Labels', 'Bold', 'Show and hide', 'Over', 'Always over', 'Never over', 'In front now', 'Updates', 'Frame rate', 'Source', 'For lighting']) assert.ok(text.includes(name), name);
    await sheet.getByRole('combobox', { name: 'Updates' }).selectOption('500');
    await saved(puts, (x) => x?.refresh_ms === 500);
    await sheet.getByRole('button', { name: 'Always show over it' }).click();
    const allow = await saved(puts, (x) => Array.isArray(x?.allow));
    assert.deepEqual(allow.allow, ['game.exe']);
    await sheet.getByRole('switch', { name: 'For lighting' }).click();
    await saved(puts, (x) => x?.fps_signals === true);
    // The hotkey: press it, then the keys.
    await sheet.locator('cd-hotkey [data-part="input"]').click();
    await page.keyboard.press('Control+Alt+K');
    const key = await saved(puts, (x) => typeof x?.hotkey === 'string');
    assert.equal(key.hotkey, 'Ctrl+Alt+K');
    // Closed: the address goes back.
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog.kit-sheet:popover-open'));
    await until(page, () => location.hash === '#/osd');
    // The frame-rate chip opens it at the frame rate.
    await page.getByRole('button', { name: /^Frame rate: 142 fps/ }).click();
    await sheet.waitFor();
    assert.match(page.url(), /#\/osd\/settings\/frame-rate$/);
    await until(page, () => {
      const sec = document.querySelector('.osds-set[data-set="frame-rate"]')?.getBoundingClientRect();
      const body = document.querySelector('dialog.kit-sheet .kit-sheet-body')?.getBoundingClientRect();
      return !!sec && !!body && sec.top >= body.top - 1 && sec.top < body.bottom - 40;
    });
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
    // A link straight to it.
    const again = await site({ width: 1440, height: 900, hash: '#/osd/settings/frame-rate', more });
    await again.page.locator('dialog.kit-sheet:popover-open .osds-set[data-set="frame-rate"]').waitFor();
    assert.deepEqual(real(again.problems), []);
    await again.context.close();
  });

  test('items: one line each, all as high; reordered by keys and by drag; the editor opens and saves a rule', async () => {
    const settings = { layers: [{ ...osd().settings.layers[0], metrics: ['fps', { metric: 'gpu_temp', label: 'GPU' }, { signal: 'wt.speed', label: 'A long name that does not wrap at all in the row' }] }, osd().settings.layers[1]] };
    const { page, problems, context, puts } = await site({ width: 1440, height: 900, settings, mode: 'layer' });
    const rows = page.locator('.osds-insp .osdp-item');
    await until(page, () => document.querySelectorAll('.osds-insp .osdp-item').length === 3);
    const heights = await rows.evaluateAll((els) => els.map((e) => [Math.round(e.getBoundingClientRect().height), Math.round(/** @type {HTMLElement} */ (e.querySelector('.osd-m-name')).getBoundingClientRect().height)]));
    assert.ok(heights.every(([hh]) => hh === heights[0][0]), `equal rows: ${JSON.stringify(heights)}`);
    assert.ok(heights.every(([, n]) => n <= 22), `one line: ${JSON.stringify(heights)}`);
    // The description in the tooltip.
    assert.ok(await rows.first().getAttribute('title'));
    // The arrow keys on the grip.
    await rows.nth(0).locator('.osd-grip').focus();
    await page.keyboard.press('ArrowDown');
    const k = await saved(puts, (x) => Array.isArray(x?.layers) && x.layers[0].metrics[1] === 'fps');
    assert.equal(k.layers[0].metrics.length, 3);
    // A drag by the grip: the last to the top.
    await until(page, () => document.querySelectorAll('.osds-insp .osdp-item')[1]?.textContent?.includes('Frame rate'));
    const last = await rows.nth(2).locator('.osd-grip').boundingBox();
    const first = await rows.nth(0).boundingBox();
    assert.ok(last && first);
    await page.mouse.move(last.x + last.width / 2, last.y + last.height / 2);
    await page.mouse.down();
    for (let i = 1; i <= 8; i++) await page.mouse.move(last.x + last.width / 2, last.y + last.height / 2 - ((last.y - first.y + 8) * i) / 8);
    await page.mouse.up();
    await saved(puts, (x) => Array.isArray(x?.layers) && x.layers[0].metrics[0]?.signal === 'wt.speed');
    // The editor: a rule added is saved with the item.
    await rows.nth(0).getByRole('button', { name: /^Style and rules of/ }).click();
    await page.getByRole('button', { name: 'Add rule' }).click();
    const r = await saved(puts, (x) => Array.isArray(x?.layers) && Array.isArray(x.layers[0].metrics[0]?.rules));
    assert.equal(r.layers[0].metrics[0].rules.length, 1);
    // The item's context menu (Frame rate, now last).
    await rows.nth(2).locator('.osd-m-name').click({ button: 'right' });
    await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
    const menu = await page.evaluate(() => [...document.querySelectorAll('cd-context-menu [role="menu"]:popover-open .kit-menu-item')].map((e) => e.textContent?.trim()));
    assert.deepEqual(menu, ['Style and rules', 'Move up', 'Move down', 'Copy name', 'Remove']);
    await page.keyboard.press('Escape');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('presets fill a layer’s items and one line; undo and redo, by button, key and the message, bring back what was, and select it', async () => {
    const more = { metrics: ['fps', 'gpu_temp', 'gpu_load', 'cpu_temp', 'cpu_load', 'ram_used'].map((id) => ({ id, group: id.slice(0, 3).toUpperCase(), row: id.slice(0, 3).toUpperCase(), name: id, unit: '', description: id })) };
    const { page, problems, context, puts, set } = await site({ width: 1440, height: 900, more });
    const undo = page.getByRole('button', { name: 'Undo', exact: true }).and(page.locator('.osds-undo button'));
    const redo = page.getByRole('button', { name: 'Redo', exact: true });
    assert.deepEqual([await undo.isDisabled(), await redo.isDisabled()], [true, true], 'nothing to undo at first');
    const now = (/** @type {any} */ b) => [b.layers[0].metrics.length, !!b.layers[0].line];
    const last = async (/** @type {(b: any) => boolean} */ is) => { for (let i = 0; i < 80 && !is(puts.at(-1)); i++) await page.waitForTimeout(25); return puts.at(-1); };
    const pick = async (/** @type {string} */ name) => {
      await page.locator('.osds-insp [data-role="presets"] button').click();
      await page.getByRole('menuitemradio', { name }).click();
    };
    await pick('One line');
    assert.deepEqual(now(await last((b) => b?.layers?.[0]?.line === true)), [6, true]);
    // The one shown is marked; the layout below follows.
    await page.locator('.osds-insp [data-role="presets"] button').click();
    assert.equal(await page.getByRole('menuitemradio', { name: 'One line' }).getAttribute('aria-checked'), 'true');
    await page.keyboard.press('Escape');
    assert.equal(await page.getByRole('radiogroup', { name: 'Layout' }).getByRole('radio', { name: 'One line' }).isChecked(), true);
    // The message's Undo, then the keys.
    await page.locator('cd-toast button', { hasText: 'Undo' }).click();
    assert.deepEqual(now(await last((b) => b?.layers?.[0]?.metrics.length === 1)), [1, false]);
    await until(page, () => document.querySelectorAll('.osds-insp .osdp-item').length === 1);
    await page.locator('.osds-list').click({ position: { x: 20, y: 300 } }).catch(() => {});
    await page.keyboard.press('Control+y');
    assert.deepEqual(now(await last((b) => b?.layers?.[0]?.metrics.length === 6)), [6, true]);
    // Two changes in quick succession are two steps; what an undo changes is selected.
    await pick('Compact');
    await last((b) => b?.layers?.[0]?.metrics.length === 3);
    await page.locator('.osdp-layer-row[data-id="now_playing"] .osdp-layer-pick').click();
    await page.keyboard.press('Control+z');
    assert.deepEqual(now(await last((b) => b?.layers?.[0]?.metrics.length === 6)), [6, true]);
    await until(page, () => document.querySelector('.osdp-layer-row.selected')?.getAttribute('data-id') === 'main');
    // A name typed while the Undo is on its way: the Undo's answer, held until then, leaves it as typed and saves none of it.
    /** @type {() => void} */
    let caught = () => {};
    /** @type {() => void} */
    let letGo = () => {};
    const atGate = new Promise((ok) => { caught = () => ok(undefined); });
    const gate = new Promise((ok) => { letGo = () => ok(undefined); });
    await page.route('**/api/osd', async (route) => {
      if (route.request().method() === 'PUT') { caught(); await gate; }
      await route.fallback();
    });
    await undo.click();
    await atGate;
    const name = page.locator('.osds-name');
    await name.fill('Mine');
    letGo();
    assert.deepEqual(now(await last((b) => b?.layers?.[0]?.metrics.length === 1)), [1, false]);
    await page.unroute('**/api/osd');
    // The answer is in once the head says it is saved (it said "Saving" while held); what the Undo changed is selected by then.
    await until(page, () => !!document.querySelector('.save-state.ok'));
    assert.deepEqual([await name.inputValue(), await name.evaluate((e) => e === document.activeElement)], ['Mine', true], 'the name as typed, still being typed');
    await until(page, () => /** @type {HTMLButtonElement | null} */ (document.querySelector('.osds-undo button'))?.disabled === true);
    // In a name being typed the keys are the field's own.
    const n = puts.length;
    await page.keyboard.press('Control+z');
    await page.waitForTimeout(100);
    assert.equal(puts.length, n);
    await page.keyboard.press('Escape');
    assert.deepEqual(puts.filter((b) => JSON.stringify(b).includes('"Mine"')), [], 'nothing of the name was saved');
    // Changed in another window: nothing of it is taken back here.
    await redo.click();
    await last((b) => b?.layers?.[0]?.metrics.length === 6);
    set({ layers: [{ ...osd().settings.layers[0], metrics: ['cpu_temp', 'fps'] }, osd().settings.layers[1]] });
    await until(page, () => [...document.querySelectorAll('.osds-undo button')].every((b) => /** @type {HTMLButtonElement} */ (b).disabled));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('groups: made around a layer, another put in, reordered, the group’s menu ungroups it; the rail shows it as a bracket', async () => {
    const { page, problems, context, puts } = await site({ width: 1440, height: 900 });
    // "New group…" under the selected layer's Group.
    await page.locator('.osds-insp-nav button', { hasText: 'Place' }).click();
    await page.locator('.osds-insp').getByRole('combobox', { name: 'Group' }).selectOption({ label: 'New group…' });
    const made = await saved(puts, (x) => Array.isArray(x?.groups) && x.groups.length === 1);
    assert.equal(made.layers.find((/** @type {any} */ l) => l.id === 'main').group, made.groups[0].id);
    assert.equal(made.groups[0].anchor, 'top_left', 'the group takes the layer’s place');
    const gid = made.groups[0].id;
    await page.locator(`.osds-group[data-group="${gid}"] .osds-group-body .osdp-layer-row[data-id="main"]`).waitFor();
    // The group: its Layers; put Now playing in, then move it up.
    await page.locator(`.osdp-layer-row[data-id="group:${gid}"] .osdp-layer-pick`).click();
    await page.locator('.osds-insp').getByRole('combobox', { name: 'Put a layer into the group' }).selectOption('now_playing');
    await saved(puts, (x) => Array.isArray(x?.layers) && x.layers.filter((/** @type {any} */ l) => l.group === gid).length === 2);
    await page.getByRole('button', { name: 'Move Now playing up' }).click();
    const moved = await saved(puts, (x) => Array.isArray(x?.layers) && x.layers[0].id === 'now_playing');
    assert.deepEqual(moved.layers.map((/** @type {any} */ l) => l.id), ['now_playing', 'main']);
    const rail = await page.locator('.osds-list').evaluate((e) => [...e.querySelectorAll('.osdp-layer-row')].map((r) => `${r.closest('.osds-group-body') ? '  ' : ''}${r.getAttribute('data-id')}`));
    assert.deepEqual(rail, [`group:${gid}`, '  now_playing', '  main']);
    // The group's menu: Ungroup; its layers stay, on their own where it was.
    await page.locator(`.osdp-layer-row[data-id="group:${gid}"] .osdp-layer-name`).click({ button: 'right' });
    await page.click('cd-context-menu .kit-menu-item:has-text("Ungroup")');
    const un = await saved(puts, (x) => Array.isArray(x?.groups) && x.groups.length === 0);
    assert.ok(un.layers.every((/** @type {any} */ l) => !l.group), JSON.stringify(un.layers));
    await until(page, () => !document.querySelector('.osds-group'));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('groups in a group: brackets in brackets, the group’s spacing and background by default, moved in and out, the innermost part picked in the picture', async () => {
    const base = osd().settings;
    const plate = { plate: true, color: '#111214', opacity: 0.784, radius: 6, padding: 8, border_color: '#ffffff', border_width: 0, edge: 'none' };
    const main = { id: 'left', name: 'Left', enabled: true, parent: '', anchor: 'top_left', offset: [24, 24], monitor: 'foreground', scale: 1, opacity: 1, arrange_from: 'group', direction: 'down', gap: 8, align: 'start', background_from: 'group', background: plate, plates: 'each', when: 'always', programs: [] };
    const settings = {
      groups: [
        main,
        { ...main, id: 'perf', name: 'Performance', parent: 'left', gap: 30, when: 'group' },
        { ...main, id: 'race', name: 'Race', parent: '', anchor: 'top_right' },
      ],
      layers: [
        { ...base.layers[0], group: 'perf', when: 'group', background_from: 'group' },
        { ...base.layers[1], group: 'left', when: 'group', background_from: 'own' },
      ],
    };
    const { page, problems, context, puts } = await site({ width: 1440, height: 900, settings, layersDrawn: 2 });
    // The main group's picture: the sub-group's part, then its layer's, then the main group's own layer.
    await page.route('**/api/osd/groups/left/picture**', (route) => route.fulfill({
      status: 200, contentType: 'image/png', body: PNG,
      headers: { 'x-candela-size': '260x200', 'x-candela-parts': 'group:perf 0 0 236 112;main 8 8 220 96;now_playing 0 120 260 64' },
    }));
    // The rail: the sub-group a bracket inside the main group's, in its place among the layers.
    const rail = () => page.locator('.osds-list').evaluate((e) => [...e.querySelectorAll('.osdp-layer-row')].map((r) => {
      let depth = 0;
      for (let x = r.parentElement; x && x !== e; x = x.parentElement) if (x.classList.contains('osds-group-body')) depth++;
      return `${'  '.repeat(depth)}${r.getAttribute('data-id')}`;
    }));
    assert.deepEqual(await rail(), ['group:left', '  group:perf', '    main', '  now_playing', 'group:race']);
    // The sub-group: its kind, the main group as its group, and the main group's layout and background.
    await page.locator('.osdp-layer-row[data-id="group:perf"] .osdp-layer-pick').click();
    await page.locator('.osds-insp-head .chip-sm', { hasText: 'Sub-group' }).waitFor();
    const insp = page.locator('.osds-insp');
    assert.equal(await insp.getByRole('combobox', { name: 'Group', exact: true }).inputValue(), 'left');
    assert.equal(await insp.getByRole('radiogroup', { name: 'Layout' }).locator('input:checked').inputValue(), 'group');
    assert.equal(await insp.getByRole('radiogroup', { name: 'Stacks' }).count(), 0, 'its own rows only with Own');
    assert.equal(await insp.getByRole('radiogroup', { name: 'Uses' }).locator('input:checked').inputValue(), 'group');
    assert.equal(await insp.getByRole('radiogroup', { name: 'Plates' }).count(), 0);
    // Selected, it is outlined inside the main group's picture.
    await until(page, () => !/** @type {HTMLElement} */ (document.querySelector('.osdp-layer[data-id="group:left"] .osdp-part')).hidden);
    // Own layout: it starts from the main group's.
    await insp.getByRole('radiogroup', { name: 'Layout' }).locator('label', { hasText: 'Own' }).click();
    const own = await saved(puts, (x) => x?.groups?.find((/** @type {any} */ g) => g.id === 'perf')?.arrange_from === 'own');
    assert.equal(own.groups.find((/** @type {any} */ g) => g.id === 'perf').gap, 8);
    await insp.getByRole('radiogroup', { name: 'Stacks' }).waitFor();
    // A layer in a group: Group's background, or its own.
    await page.locator('.osdp-layer-row[data-id="now_playing"] .osdp-layer-pick').click();
    await page.locator('.osds-insp-nav button', { hasText: 'Background' }).click();
    assert.equal(await insp.getByRole('radiogroup', { name: 'Uses' }).locator('input:checked').inputValue(), 'own');
    await insp.getByRole('radiogroup', { name: 'Uses' }).locator('label', { hasText: 'Group’s' }).click();
    await saved(puts, (x) => x?.layers?.find((/** @type {any} */ l) => l.id === 'now_playing')?.background_from === 'group');
    await until(page, () => !document.querySelector('.osds-insp [role="radiogroup"][aria-label="Text edge"]'));
    // The main group: plates around all or each item; a new group in it follows it.
    await page.locator('.osdp-layer-row[data-id="group:left"] .osdp-layer-pick').click();
    assert.equal(await insp.getByRole('radiogroup', { name: 'Plates' }).locator('input:checked').inputValue(), 'each');
    // Same width: a switch with a plate per item, none with one plate around all.
    const same = insp.getByRole('switch', { name: 'Same width' });
    assert.equal(await same.isChecked(), false, 'missing in the file: off');
    await same.click();
    await saved(puts, (x) => x?.groups?.find((/** @type {any} */ g) => g.id === 'left')?.fill === true);
    await insp.getByRole('radiogroup', { name: 'Plates' }).locator('label', { hasText: 'Around all' }).click();
    await saved(puts, (x) => x?.groups?.find((/** @type {any} */ g) => g.id === 'left')?.plates === 'shared');
    await until(page, () => !document.querySelector('.osds-insp [role="switch"][aria-label="Same width"]'));
    await insp.getByRole('radiogroup', { name: 'Plates' }).locator('label', { hasText: 'Each item' }).click();
    await saved(puts, (x) => x?.groups?.find((/** @type {any} */ g) => g.id === 'left')?.plates === 'each');
    const items = await insp.locator('.osdp-member').evaluateAll((els) => els.map((e) => e.getAttribute('data-id')));
    assert.deepEqual(items, ['group:perf', 'now_playing']);
    await insp.locator('.osdp-sec[data-sec="layers"] .osdp-sec-tools button').click();
    await page.getByRole('menuitem', { name: /Group in Left/ }).click();
    const added = await saved(puts, (x) => Array.isArray(x?.groups) && x.groups.length === 4);
    const made = added.groups[3];
    assert.deepEqual([made.parent, made.when, made.arrange_from, made.background_from], ['left', 'group', 'group', 'group']);
    // Race goes into Left from its menu, Performance out of it.
    await page.locator('.osdp-layer-row[data-id="group:race"] .osdp-layer-name').click({ button: 'right' });
    await page.click('cd-context-menu .kit-menu-item:has-text("Move into Left")');
    const into = await saved(puts, (x) => x?.groups?.find((/** @type {any} */ g) => g.id === 'race')?.parent === 'left');
    assert.equal(into.groups.find((/** @type {any} */ g) => g.id === 'race').when, 'group');
    await page.locator('.osdp-layer-row[data-id="group:perf"] .osdp-layer-name').click({ button: 'right' });
    await page.click('cd-context-menu .kit-menu-item:has-text("Take out of Left")');
    const out = await saved(puts, (x) => x?.groups?.find((/** @type {any} */ g) => g.id === 'perf')?.parent === '');
    const perf = out.groups.find((/** @type {any} */ g) => g.id === 'perf');
    assert.deepEqual([perf.anchor, perf.offset], ['top_left', [24, 24]], 'on its own where its main group is');
    await until(page, () => !document.querySelector('.osds-group.sub[data-group="perf"]'));
    // Left ungrouped: its groups stay, each a main group where it was.
    await page.locator('.osdp-layer-row[data-id="group:left"] .osdp-layer-name').click({ button: 'right' });
    await page.click('cd-context-menu .kit-menu-item:has-text("Ungroup")');
    const un = await saved(puts, (x) => Array.isArray(x?.groups) && !x.groups.some((/** @type {any} */ g) => g.id === 'left'));
    const race = un.groups.find((/** @type {any} */ g) => g.id === 'race');
    assert.deepEqual([race.parent, race.anchor, race.offset, race.gap, race.when], ['', 'top_left', [24, 24], 8, 'always']);
    assert.equal(un.layers.find((/** @type {any} */ l) => l.id === 'now_playing').group, '');
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a group without a background takes the background of what is put into it; one that has a background keeps its own', async () => {
    const base = osd().settings;
    const none = { plate: false, color: '#111214', opacity: 0.784, radius: 6, padding: 8, border_color: '#ffffff', border_width: 0, edge: 'none' };
    const glass = { ...none, plate: true, color: '#0b0d12', opacity: 0.45, border_width: 1 };
    const solid = { ...none, plate: true, color: '#000000', opacity: 1 };
    const g = { id: 'left', name: 'Left', enabled: true, parent: '', anchor: 'top_left', offset: [24, 24], monitor: 'foreground', scale: 1, opacity: 1, arrange_from: 'group', direction: 'down', gap: 8, align: 'start', background_from: 'group', background: none, plates: 'shared', when: 'always', programs: [] };
    const settings = {
      groups: [g, { ...g, id: 'right', name: 'Right', anchor: 'top_right', background: solid, plates: 'each' }],
      layers: [{ ...base.layers[0], group: '', background: glass, background_from: 'own' }, { ...base.layers[1], group: '', background: glass, background_from: 'own' }],
    };
    const { page, problems, context, puts } = await site({ width: 1440, height: 900, settings, layersDrawn: 4 });
    const into = async (/** @type {string} */ id, /** @type {string} */ gid) => {
      await page.locator(`.osdp-layer-row[data-id="${id}"] .osdp-layer-pick`).click();
      await page.locator('.osds-insp-nav button', { hasText: 'Place' }).click();
      await page.locator('.osds-insp').getByRole('combobox', { name: 'Group', exact: true }).selectOption(gid);
      return saved(puts, (x) => Array.isArray(x?.layers) && x.layers.find((/** @type {any} */ l) => l.id === id)?.group === gid);
    };
    const a = await into(base.layers[0].id, 'left');
    const left = a.groups.find((/** @type {any} */ x) => x.id === 'left');
    assert.deepEqual([left.background, left.plates], [glass, 'each'], 'the group takes the layer’s background, a plate per item');
    assert.equal(a.layers.find((/** @type {any} */ l) => l.id === base.layers[0].id).background_from, 'group');
    const b = await into(base.layers[1].id, 'right');
    assert.deepEqual((b.groups || settings.groups).find((/** @type {any} */ x) => x.id === 'right').background, solid, 'a group with a background keeps it');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a click in a main group’s picture picks the innermost part: a sub-group’s layer', async () => {
    const base = osd().settings;
    const main = { id: 'left', name: 'Left', enabled: true, parent: '', anchor: 'top_left', offset: [24, 24], monitor: 'foreground', scale: 1, opacity: 1, direction: 'down', gap: 8, align: 'start', background: { plate: false }, plates: 'shared', when: 'always', programs: [] };
    const settings = {
      groups: [main, { ...main, id: 'perf', name: 'Performance', parent: 'left', when: 'group' }],
      layers: [{ ...base.layers[0], group: 'perf', when: 'group' }, { ...base.layers[1], group: 'left', when: 'group' }],
    };
    const { page, problems, context } = await site({ settings, layersDrawn: 1, mode: 'layer' });
    await page.route('**/api/osd/groups/left/picture**', (route) => route.fulfill({
      status: 200, contentType: 'image/png', body: PNG,
      headers: { 'x-candela-size': '260x200', 'x-candela-parts': 'group:perf 0 0 236 112;main 8 8 220 96;now_playing 0 120 260 64' },
    }));
    const g = page.locator('.osdp-layer[data-id="group:left"]');
    const ratio = () => page.evaluate(() => { const r = document.querySelector('.osdp-layer[data-id="group:left"]')?.getBoundingClientRect(); return r && r.height ? r.width / r.height : 0; });
    for (let i = 0; i < 100 && Math.abs((await ratio()) - 1.3) > 0.05; i++) await page.waitForTimeout(50);
    assert.ok(Math.abs((await ratio()) - 1.3) < 0.05, `the picture's own size: ${await ratio()}`);
    // Zoomed to the group, so its parts are big enough to click.
    await page.locator('.osdp-layer-row[data-id="group:left"] .osdp-layer-pick').click();
    for (let i = 0; i < 100 && ((await g.boundingBox())?.width || 0) < 200; i++) await page.waitForTimeout(50);
    await page.waitForTimeout(400);
    const box = /** @type {{ x: number, y: number, width: number, height: number }} */ (await g.boundingBox());
    const at = (x, y) => page.mouse.click(box.x + (box.width * x) / 260, box.y + (box.height * y) / 200);
    // Inside the sub-group, on its layer: the layer.
    await at(100, 50);
    await until(page, () => document.querySelector('.osdp-layer-row[data-id="main"]')?.classList.contains('selected'));
    // In the sub-group's padding: the sub-group.
    await at(3, 3);
    await until(page, () => document.querySelector('.osdp-layer-row[data-id="group:perf"]')?.classList.contains('selected'));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('nothing selected: the inspector lists what can be added; a layer added is selected; the not-supported state is one quiet chip', async () => {
    const { page, problems, context, puts } = await site({ width: 1440, height: 900, more: { supported: false } });
    // The chip, no banner; "Show on screen" is off.
    assert.equal(await page.locator('.osds-only').isVisible(), true);
    assert.equal(await page.locator('.osds-only').innerText(), 'Preview only');
    assert.equal(await page.locator('#main .note').count(), 0);
    assert.equal(await page.getByRole('button', { name: 'Show on screen' }).isDisabled(), true);
    // Escape on the backdrop lets go of the selection.
    await page.locator('.osdp-stage').focus();
    await page.keyboard.press('Escape');
    const list = page.getByRole('list', { name: 'What can be added' });
    await list.waitFor();
    assert.deepEqual(await list.locator('.osds-addrow-name').allInnerTexts(), ['Metrics', 'Now playing', 'Volume', 'Notifications', 'Group']);
    await list.getByRole('button', { name: 'Volume' }).click();
    const added = await saved(puts, (x) => Array.isArray(x?.layers) && x.layers.length === 3);
    assert.equal(added.layers[2].kind, 'volume');
    await until(page, (id) => document.querySelector('.osdp-layer-row.selected')?.getAttribute('data-id') === id, added.layers[2].id);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a new layer and a new group each go to a corner where nothing is yet', async () => {
    const { page, problems, context, puts } = await site();
    const list = page.getByRole('list', { name: 'What can be added' });
    const add = async (/** @type {string} */ name) => {
      await page.locator('.osdp-stage').focus();
      await page.keyboard.press('Escape');
      await list.getByRole('button', { name }).click();
    };
    // The page has one layer top left, and one bottom left.
    await add('Metrics');
    const layer = (await saved(puts, (x) => x?.layers?.length === 3)).layers[2];
    assert.deepEqual([layer.anchor, layer.offset], ['top_right', [16, 16]]);
    await add('Group');
    const group = (await saved(puts, (x) => x?.groups?.length === 1)).groups[0];
    assert.deepEqual([group.anchor, group.offset], ['bottom_right', [16, 64]]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('on a touch screen the rows, the item tools and the jump links are 44 px targets', async () => {
    const { page, problems, context } = await site({ width: 1280, height: 900, touch: true });
    const sizes = await page.evaluate(() => ({
      rows: [...document.querySelectorAll('.osds-row')].map((e) => Math.round(e.getBoundingClientRect().height)),
      tools: [...document.querySelectorAll('.osds-insp .osdp-item-tools .icon-btn, .osds-insp .osd-grip')].map((e) => Math.round(Math.min(e.getBoundingClientRect().width, e.getBoundingClientRect().height))),
      nav: [...document.querySelectorAll('.osds-insp-nav button')].map((e) => Math.round(e.getBoundingClientRect().height)),
      add: Math.round(document.querySelector('.osds-add')?.getBoundingClientRect().height ?? 0),
    }));
    assert.ok([...sizes.rows, ...sizes.tools, ...sizes.nav, sizes.add].every((x) => x >= 44), JSON.stringify(sizes));
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
