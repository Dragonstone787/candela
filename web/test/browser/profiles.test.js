// The Profiles page (pages/profiles.js, lib/profiles.js, docs/develop/website.md, "The pages") in
// the whole website: one grid of equal tiles, the running one first, each with its four places
// (layers, fan channels, cards, the rule that chooses it) and Run; a tile's side sheet at its own
// address (back, reload, replace, close, a name that isn't there, a profile called "automatic");
// new, duplicate, rename and delete, held back for the profile that runs or is chosen; the rules
// under the grid, each saved at once (add, edit, on and off, reorder by drag and
// by keyboard, remove, Undo, a failed save); a full-screen game, a device and the
// microphone as what a rule waits for; nothing but Default; 390 px.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { keyboardService } from './keyboard-service.js';
import { reply, skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** @param {string} name @param {string} type @param {boolean} [enabled] */
const layer = (name, type, enabled = true) => ({ name, enabled, effect: { type }, opacity: 1 });

/** Waits (here, not in the page) until `fn` is true. @param {() => boolean} fn @param {string} what */
async function soon(fn, what, timeout = 6000) {
  const t0 = Date.now();
  while (!fn() && Date.now() - t0 < timeout) await new Promise((ok) => setTimeout(ok, 50));
  assert.ok(fn(), what);
}

/**
 * The service: Default, Night (runs; fans and a card preset), Race (chosen by
 * rule 1), Work and a profile called "automatic"; three rules. It keeps what the
 * page writes: `patches` (the rules saved), and the profiles made, renamed and
 * deleted; `settings`, each profile's. `failPatch` makes the next rule save fail.
 * @param {{ profiles?: string[], rules?: any[], active?: string }} [o]
 */
function service({ profiles = ['Default', 'Night', 'Race', 'Work', 'automatic'], rules, active = 'Night' } = {}) {
  /** @type {Record<string, any>} */
  const scenes = {
    Default: { layers: [layer('Rainbow', 'rainbow')], reactions: [], devices: {} },
    Night: { layers: [layer('Deep blue', 'breathing')], reactions: [], devices: {} },
    Race: { layers: [layer('Base', 'gradient'), layer('Flash', 'chase'), layer('Old', 'solid', false)], reactions: [{ event: 'kill' }], devices: {} },
    Work: { layers: [], reactions: [], devices: { kb: { layers: [layer('Keys', 'solid')] } } },
    automatic: { layers: [layer('Auto', 'solid')], reactions: [], devices: {} },
  };
  /** @type {Record<string, any>} */
  const settings = {
    Night: { fans: { hub: { p1: { mode: 'fixed', duty: 40 }, p2: { mode: 'fixed', duty: 40 } } }, gpu: { g1: 'quiet' } },
  };
  const state = {
    profiles: profiles.filter((n) => scenes[n]),
    active,
    selected: active,
    /** @type {any} */
    auto: null,
    /** @type {number | null} */
    autoIndex: null,
    rules: rules ?? [
      { enabled: true, process: 'race.exe', profile: 'Race', pause_devices: [] },
      { enabled: true, process: 'code.exe', profile: 'Work', pause_devices: ['kb'] },
      { enabled: false, process: '', profile: 'Night', pause_devices: [], time: { from: '22:00', to: '07:00' } },
    ],
    failPatch: false,
    /** @type {Record<string, any>} */
    displayStatus: {},
    /** @type {any} */
    displays: { supported: false, displays: [] },
    /** @type {any} */
    lights: { supported: false, monitors: [] },
    /** @type {any[]} */
    devices: [{ id: 'kb', name: 'Keyboard', leds: 10 }],
    /** @type {Record<string, any>} */
    deviceStatus: {},
  };
  /** @type {any[]} */
  const patches = [];
  const summary = (/** @type {string} */ n) => {
    const s = scenes[n] || {};
    const devs = Object.values(s.devices || {});
    return {
      layers: (s.layers || []).filter((/** @type {any} */ l) => l.enabled !== false).map((/** @type {any} */ l) => ({ name: l.name, effect: l.effect })),
      own_layers: devs.flatMap((/** @type {any} */ d) => d.layers),
      own_devices: devs.length,
      reactions: (s.reactions || []).length,
      fans: Object.values(settings[n]?.fans || {}).reduce((k, d) => k + Object.keys(/** @type {object} */ (d)).length, 0),
      gpu: Object.keys(settings[n]?.gpu || {}).length,
    };
  };
  const view = () => ({
    active: state.active, selected: state.selected, auto: state.auto, auto_index: state.autoIndex, paused: [], profiles: state.profiles,
    summary: Object.fromEntries(state.profiles.map((n) => [n, summary(n)])),
  });
  const shown = (/** @type {string} */ n) => ({ active: state.active === n, fans: {}, gpu: {}, displays: {}, devices: {}, ...settings[n], gpu_status: {}, display_status: state.displayStatus, device_status: state.deviceStatus });
  /** `/api/profiles/{name}[/what]`, by method. @param {{ method: string, path: string, body: any }} req */
  const profile = ({ method, path, body }) => {
    const [, seg, what = ''] = /** @type {RegExpMatchArray} */ (path.match(/^\/api\/profiles\/([^/]+)(?:\/(\w+))?$/));
    const name = decodeURIComponent(seg);
    const here = state.profiles.includes(name);
    if (method === 'PUT' && !what) {
      scenes[name] = body;
      if (!here) state.profiles = [...state.profiles, name];
      return { ok: true };
    }
    if (method === 'PUT' && what === 'settings') { settings[name] = { ...settings[name], ...body }; return shown(name); }
    if (!here) return reply(404, { error: `no profile ${name}` });
    if (method === 'GET' && !what) return scenes[name];
    if (method === 'GET' && what === 'settings') return shown(name);
    if (method === 'POST' && what === 'activate') { state.active = name; state.selected = name; return {}; }
    if (method === 'POST' && what === 'rename') {
      const to = String(body?.to || '').trim();
      if (state.profiles.includes(to)) return reply(409, { error: `a profile named "${to}" exists already` });
      state.profiles = state.profiles.map((n) => (n === name ? to : n));
      scenes[to] = scenes[name];
      if (settings[name]) settings[to] = settings[name];
      for (const r of state.rules) if (r.profile === name) r.profile = to;
      if (state.active === name) state.active = to;
      if (state.selected === name) state.selected = to;
      return { ok: true, name: to };
    }
    if (method === 'POST' && what === 'duplicate') {
      const to = String(body?.to || '').trim();
      if (state.profiles.includes(to)) return reply(409, { error: `a profile named "${to}" exists already` });
      state.profiles = [...state.profiles, to];
      scenes[to] = scenes[name];
      if (settings[name]) settings[to] = settings[name];
      return { ok: true, name: to };
    }
    if (method === 'DELETE' && !what) { state.profiles = state.profiles.filter((n) => n !== name); return { ok: true }; }
    return reply(404, { error: 'not here' });
  };
  const base = pretend({
    '/api/profiles': view,
    '/api/settings': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PATCH') {
        if (state.failPatch) { state.failPatch = false; return reply(500, { error: 'the disk is full' }); }
        patches.push(body);
        state.rules = body.games.auto_profiles;
        return { ok: true };
      }
      return { games: { auto_profiles: state.rules, war_thunder: { enabled: true } } };
    },
    '/api/displays': () => state.displays,
    '/api/displays/brightness': () => state.lights,
    '/api/processes': { running: ['race.exe', 'notepad.exe'] },
    '/api/gpu': { gpus: [{ id: 'g1', name: 'Card A' }, { id: 'g2', name: 'Card B' }], presets: { g1: [{ id: 'quiet', name: 'Quiet' }] } },
    '/api/devices': () => state.devices,
    '/api/alerts': () => ({ alerts: [{ id: 'a1', name: 'CPU too hot', title: 'CPU too hot', profile: 'Movie' }, { id: 'a2', name: 'Pump', title: 'Pump stalled', profile: null }] }),
  });
  const api = new Proxy(base, {
    get: (t, k) => (typeof k === 'string' && /^\/api\/profiles\/[^/]+(\/(settings|activate|rename|duplicate))?$/.test(k) && k !== '/api/profiles/import' ? profile : t[/** @type {any} */ (k)]),
  });
  return { api, state, patches, settings };
}

describe('Profiles', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** @param {string} hash @param {{ width?: number, height?: number, service?: Parameters<typeof service>[0], more?: Record<string, unknown> }} [o]  `more`: other answers of the service. */
  async function site(hash, { width = 1440, height = 900, service: o, more = {} } = {}) {
    const s = service(o);
    const p = await h.page({ width, height, api: new Proxy(s.api, { get: (t, k) => more[/** @type {string} */ (k)] ?? /** @type {any} */ (t)[k] }), scheme: 'dark' });
    await liveService(p.page);
    await p.page.goto(`${h.url}/${hash}`);
    await shows(p.page, 'profiles');
    await until(p.page, () => document.querySelectorAll('.pf-tile').length > 0 && !document.querySelector('.pf-rules-sec [role="status"]'));
    return { ...p, ...s };
  }

  /**
   * Undo in the toast that says `text` (it comes once the save is answered; an
   * older one fades out). @param {import('playwright-core').Page} page @param {string} text
   */
  const undo = (page, text) => page.locator('cd-toast:not(.out)', { hasText: text }).getByRole('button', { name: 'Undo' }).click();

  /** Where a click on a tile lands: on its name, which the tile's link covers. */
  const AT = { x: 90, y: 24 };
  /** A tile's link (all of it but Run and its places). @param {import('playwright-core').Page} page @param {string} n */
  const tileAt = (page, n) => page.locator(`.pf-tile[data-profile="${n}"] .pf-tile-link`);

  /** The names in a tile's places. @param {import('playwright-core').Page} page @param {string} n */
  const slots = (page, n) => page.locator(`.pf-tile[data-profile="${n}"] .pf-slot`).evaluateAll((els) => els.map((el) => (
    el.getAttribute('title') === el.getAttribute('aria-label') ? el.getAttribute('aria-label') : 'the tooltip says something else')));

  test('one grid, the running profile first; each tile’s places say what it sets; Run runs another', async () => {
    const { page, problems, context, calls } = await site('#/profiles');
    await until(page, () => document.querySelectorAll('.pf-tile').length === 5);
    assert.deepEqual(await page.locator('.pf-tile .pf-tile-name').allInnerTexts(), ['Night', 'Default', 'Race', 'Work', 'automatic']);
    // Every tile is the same size.
    const sizes = new Set(await page.locator('.pf-tile').evaluateAll((els) => els.map((el) => `${Math.round(el.getBoundingClientRect().width)}x${Math.round(el.getBoundingClientRect().height)}`)));
    assert.equal(sizes.size, 1, `one size: ${[...sizes]}`);
    // Night runs, with its fans and card; Running stands where Run would.
    assert.equal(await page.locator('.pf-tile[data-profile="Night"] .pf-running').innerText(), 'Running');
    assert.equal(await page.locator('.pf-tile[data-profile="Night"] .pf-run').count(), 0);
    assert.deepEqual(await slots(page, 'Night'), ['Lighting: 1 layer', 'Fans: sets 2 channels', 'Graphics cards: a preset for 1 card', 'Chosen by rule 3: 22:00–07:00, off']);
    assert.equal(await page.locator('.pf-tile[data-profile="Night"] [data-slot="rule"]').evaluate((el) => el.classList.contains('is-off')), true, 'struck through while off');
    // Race: its layers top first (the one that is off left out), chosen by rule 1.
    assert.equal(await page.locator('.pf-tile[data-profile="Race"] .pf-tile-sub').innerText(), 'Flash, Base');
    assert.deepEqual(await slots(page, 'Race'), ['Lighting: 2 layers', 'Fans: not set', 'Graphics cards: not set', 'Chosen by rule 1: race.exe']);
    // Work's layers are its keyboard's own; Default is chosen only by hand.
    assert.equal(await page.locator('.pf-tile[data-profile="Work"] .pf-tile-sub').innerText(), '1 device with its own layers');
    assert.deepEqual(await slots(page, 'Default'), ['Lighting: 1 layer', 'Fans: not set', 'Graphics cards: not set', 'Chosen by: only you']);
    assert.equal(await page.locator('.pf-tile[data-profile="Night"] .pf-tile-link').getAttribute('aria-label'), 'Night, Running');

    await page.getByRole('button', { name: 'Run Race' }).click();
    await soon(() => calls.some((c) => c.method === 'POST' && c.path === '/api/profiles/Race/activate'), 'Race runs');
    await until(page, () => document.querySelector('.pf-tile')?.getAttribute('data-profile') === 'Race');
    assert.equal(await page.locator('.pf-tile[data-profile="Race"] .pf-running').innerText(), 'Running');
    assert.ok(await page.getByRole('button', { name: 'Run Night' }).isVisible());
    assert.equal(calls.filter((c) => c.method !== 'GET').length, 1, 'nothing else written');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('on a wide window the tiles and the rules, with Add rule, stop at 1280 px', async () => {
    const { page, problems, context } = await site('#/profiles', { width: 2560, height: 1440 });
    const box = (/** @type {string} */ sel) => page.locator(sel).first().evaluate((el) => { const r = el.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right)]; });
    const [left, right] = await box('.pf-rules-sec');
    assert.equal(right - left, 1280);
    assert.ok((await box('.pf-grid-sec'))[1] === right, 'the tiles end there too');
    assert.ok((await box('.pf-rules-sec .pf-sec-head cd-button, .pf-rules-sec .pf-sec-head button'))[1] <= right, 'Add rule beside the rules');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the sheet at its address: back, reload, replace, close, a name not there, a profile called “automatic”', async () => {
    const { page, problems, context } = await site('#/profiles');
    const sheet = page.locator('cd-sheet.pf-sheet');
    const depth = () => page.evaluate(() => history.length);
    const start0 = await depth();
    // A tile opens its sheet: a new address, Back closes it.
    await tileAt(page, 'Race').click({ position: AT });
    await until(page, () => location.hash === '#/profiles/Race');
    await until(page, () => !!document.querySelector('cd-sheet.pf-sheet[open]'));
    assert.equal(await depth(), start0 + 1);
    assert.equal(await page.locator('.pf-tile[data-profile="Race"] .pf-tile-link').getAttribute('aria-current'), 'true');
    // Another tile while it is open replaces the address.
    await tileAt(page, 'Work').click({ position: AT });
    await until(page, () => location.hash === '#/profiles/Work');
    assert.equal(await depth(), start0 + 1, 'replaced, not added');
    await until(page, () => /Work/.test(document.querySelector('cd-sheet.pf-sheet')?.shadowRoot?.textContent || document.querySelector('cd-sheet.pf-sheet')?.textContent || ''));
    await page.goBack();
    await until(page, () => location.hash === '#/profiles');
    await until(page, () => !document.querySelector('cd-sheet.pf-sheet[open]'));

    // Reloaded at the address, the sheet opens; × closes it in place (no Back out of Candela).
    await page.goto(`${h.url}/#/profiles/Race`);
    await page.reload();
    await shows(page, 'profiles');
    await until(page, () => !!document.querySelector('cd-sheet.pf-sheet[open]'));
    assert.match(await sheet.locator('[data-part="state"]').innerText(), /Running · rule 1|Not running/);
    await sheet.getByRole('button', { name: 'Close' }).click();
    await until(page, () => location.hash === '#/profiles');
    // Escape closes it too.
    await tileAt(page, 'Race').click({ position: AT });
    await until(page, () => !!document.querySelector('cd-sheet.pf-sheet[open]'));
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/profiles' && !document.querySelector('cd-sheet.pf-sheet[open]'));

    // A name that isn't there: back to the grid.
    await page.goto(`${h.url}/#/profiles/Nope`);
    await until(page, () => location.hash === '#/profiles');
    // The rules' address scrolls to them; a profile called "automatic" has another.
    assert.equal(await page.locator('.pf-tile[data-profile="automatic"] .pf-tile-link').getAttribute('href'), '#/profiles/profile/automatic');
    await page.goto(`${h.url}/#/profiles/automatic`);
    await until(page, () => { const r = document.querySelector('.pf-rules-sec')?.getBoundingClientRect(); return !!r && r.top < innerHeight / 2 && r.top >= -1; });
    assert.equal(await page.locator('cd-sheet.pf-sheet[open]').count(), 0);
    await tileAt(page, 'automatic').click({ position: AT });
    await until(page, () => location.hash === '#/profiles/profile/automatic' && !!document.querySelector('cd-sheet.pf-sheet[open]'));
    assert.equal(await page.title(), 'automatic – Profiles – Candela');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a profile sets HDR, the refresh rate and the brightness of a monitor, where monitors can be set', async () => {
    const { page, problems, context, state } = await site('#/profiles/Night');
    const part = page.locator('cd-sheet.pf-sheet [data-part="displays"]');
    await until(page, () => !!document.querySelector('cd-sheet.pf-sheet [data-part="gpu"] dl'));
    assert.equal(await part.count(), 0, 'not on a system that can’t');

    state.displays = { supported: true, displays: [
      { id: 'one', name: 'Ultrawide', width: 3440, height: 1440, hdr: false, refresh: 165, refresh_rates: [165, 60] },
      { id: 'two', name: 'Side', width: 1920, height: 1080, hdr: null, refresh: 60, refresh_rates: [60, 50] },
    ] };
    state.lights = { supported: true, monitors: [
      { id: 'one', name: 'Ultrawide', hdr: false, level: 70, error: null }, { id: 'two', name: 'Side', hdr: false, level: null, error: 'the monitor doesn\'t answer' },
    ] };
    await page.reload();
    await part.waitFor();
    const row = (/** @type {string} */ id) => part.locator(`[data-display="${id}"]`);
    assert.equal(await row('two').locator('[data-role="hdr"]').count(), 0, 'no HDR on this one');
    const choose = async (/** @type {string} */ id, /** @type {string} */ role, /** @type {string} */ value) => {
      const saved = page.waitForResponse((r) => r.request().method() === 'PUT' && r.url().endsWith('/settings'));
      await row(id).locator(`[data-role="${role}"]`).evaluate((el, v) => { /** @type {any} */ (el).value = v; el.dispatchEvent(new Event('change', { bubbles: true })); }, value);
      return (await saved).request().postDataJSON();
    };
    assert.deepEqual(await choose('one', 'hdr', 'on'), { displays: { one: { hdr: true, name: 'Ultrawide' } } });
    assert.deepEqual(await choose('one', 'refresh', '60'), { displays: { one: { hdr: true, refresh: 60, name: 'Ultrawide' } } });
    assert.deepEqual(await choose('two', 'refresh', '50'), { displays: { one: { hdr: true, refresh: 60, name: 'Ultrawide' }, two: { refresh: 50, name: 'Side' } } });
    // As it is again: the monitor isn't in the profile any more.
    assert.deepEqual(await choose('two', 'refresh', ''), { displays: { one: { hdr: true, refresh: 60, name: 'Ultrawide' } } });
    // The brightness, of the one that answers.
    assert.equal(await row('two').locator('[data-role="brightness"]').count(), 0);
    assert.deepEqual(await part.locator('dt').evaluateAll((els) => els.filter((e) => e.clientWidth < e.scrollWidth || e.clientWidth < 60).map((e) => e.textContent)), [], 'the names have their room beside the choices');
    assert.deepEqual(await choose('one', 'brightness', '35'), { displays: { one: { hdr: true, refresh: 60, brightness: 35, name: 'Ultrawide' } } });
    assert.deepEqual(await choose('one', 'brightness', ''), { displays: { one: { hdr: true, refresh: 60, name: 'Ultrawide' } } });

    // One it sets that isn't connected shows by its name; what went wrong is said.
    state.displays.displays.shift();
    state.displayStatus = { one: { state: 'not_connected', error: null } };
    await page.reload();
    await part.waitFor();
    await until(page, () => document.querySelectorAll('cd-sheet.pf-sheet [data-display]').length === 2);
    assert.match(await row('one').innerText(), /Ultrawide \(not connected\)/);
    state.displays.displays.unshift({ id: 'one', name: 'Ultrawide', width: 3440, height: 1440, hdr: null, refresh: 165, refresh_rates: [165] });
    state.displayStatus = { one: { state: 'failed', error: 'the monitor has no HDR' } };
    await page.reload();
    await part.waitFor();
    assert.equal(await row('one').locator('cd-badge').getAttribute('title'), 'the monitor has no HDR');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a profile sets DPI and polling rate of a mouse, once for its two connections', async () => {
    const { page, problems, context, state } = await site('#/profiles/Night');
    const part = page.locator('cd-sheet.pf-sheet [data-part="devices"]');
    await until(page, () => !!document.querySelector('cd-sheet.pf-sheet [data-part="gpu"] dl'));
    assert.equal(await part.count(), 0, 'nothing here that can be set');

    const options = [
      { key: 'dpi_1', label: 'DPI stage 1', type: 'number', min: 100, max: 65000, step: 1, unit: 'DPI', value: null, default: 400, on_device: true, for_now: true },
      { key: 'polling_rate', label: 'Polling rate', type: 'choice', options: ['1000 Hz', '8000 Hz'], value: null, default: '1000 Hz', on_device: true, for_now: true },
      { key: 'motion_sync', label: 'Motion sync', type: 'bool', value: null, default: false, on_device: true, for_now: true },
      { key: 'lift_off', label: 'Lift-off distance', type: 'choice', options: ['Low', 'High'], value: null, default: 'Low', on_device: true },
    ];
    const mouse = (/** @type {string} */ id, /** @type {string} */ is) => ({ id, name: 'ROG mouse', leds: 1, itself: 'rog', status: { state: is }, options });
    state.devices = [mouse('cable', 'error'), mouse('radio', 'running'), { id: 'kb', name: 'Keyboard', leds: 10, options: [{ key: 'turn', type: 'number' }] }];
    await page.reload();
    await part.waitFor();
    assert.deepEqual(await part.locator('[data-device]').evaluateAll((els) => els.map((e) => /** @type {HTMLElement} */ (e).dataset.device)), ['radio']);
    assert.deepEqual(await part.locator('dt').allInnerTexts(), ['DPI stage 1', 'Polling rate', 'Motion sync'], 'not what the mouse would have to save');
    const choose = async (/** @type {string} */ role, /** @type {any} */ value) => {
      const saved = page.waitForResponse((r) => r.request().method() === 'PUT' && r.url().endsWith('/settings'));
      await part.locator(`[data-role="${role}"]`).evaluate((el, v) => { /** @type {any} */ (el).value = v; el.dispatchEvent(new Event('change', { bubbles: true })); }, value);
      return (await saved).request().postDataJSON();
    };
    const saved = page.waitForResponse((r) => r.request().method() === 'PUT' && r.url().endsWith('/settings'));
    const field = part.locator('[data-role="dpi_1"] input');
    assert.equal(await field.getAttribute('placeholder'), 'As it is');
    await field.fill('1600');
    await field.press('Enter');
    assert.deepEqual((await saved).request().postDataJSON(), { devices: { radio: { dpi_1: 1600 } } });
    assert.deepEqual(await choose('polling_rate', '1'), { devices: { radio: { dpi_1: 1600, polling_rate: '8000 Hz' } } });
    assert.deepEqual(await choose('motion_sync', '1'), { devices: { radio: { dpi_1: 1600, polling_rate: '8000 Hz', motion_sync: false } } });
    // As it is again, one after the other: in the end the mouse isn't in it any more.
    assert.deepEqual(await choose('dpi_1', null), { devices: { radio: { polling_rate: '8000 Hz', motion_sync: false } } });
    assert.deepEqual(await choose('motion_sync', ''), { devices: { radio: { polling_rate: '8000 Hz' } } });

    // What became of it, by its state; one that isn't there can still be taken out.
    state.deviceStatus = { radio: { state: 'failed', error: 'motion sync doesn’t work at 8000 Hz' } };
    await page.reload();
    await part.waitFor();
    assert.equal(await part.locator('cd-badge').getAttribute('title'), 'motion sync doesn’t work at 8000 Hz');
    state.devices = [];
    state.deviceStatus = { radio: { state: 'not_connected' } };
    await page.reload();
    await part.waitFor();
    assert.match(await part.innerText(), /radio \(not connected\)/);
    assert.deepEqual(await choose('polling_rate', ''), { devices: {} });
    await until(page, () => !document.querySelector('cd-sheet.pf-sheet [data-part="devices"]'));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a monitor or a mouse set here leaves the ones set meanwhile in another window as they are', async () => {
    const { page, problems, context, state, settings } = await site('#/profiles/Night');
    state.displays = { supported: true, displays: [
      { id: 'one', name: 'Ultrawide', width: 3440, height: 1440, hdr: false, refresh: 165, refresh_rates: [165, 60] },
      { id: 'two', name: 'Side', width: 1920, height: 1080, hdr: null, refresh: 60, refresh_rates: [60, 50] },
    ] };
    const options = [{ key: 'polling_rate', label: 'Polling rate', type: 'choice', options: ['1000 Hz', '8000 Hz'], value: null, default: '1000 Hz', on_device: true, for_now: true }];
    state.devices = [{ id: 'mouse', name: 'Mouse', leds: 1, status: { state: 'running' }, options }, { id: 'pad', name: 'Pad', leds: 1, status: { state: 'running' }, options }];
    await page.reload();
    await page.locator('cd-sheet.pf-sheet [data-part="devices"]').waitFor();
    const choose = async (/** @type {string} */ part, /** @type {string} */ role, /** @type {string} */ value) => {
      const saved = page.waitForResponse((r) => r.request().method() === 'PUT' && r.url().endsWith('/settings'));
      await page.locator(`cd-sheet.pf-sheet [data-part="${part}"] [data-role="${role}"]`).first().evaluate((el, v) => { /** @type {any} */ (el).value = v; el.dispatchEvent(new Event('change', { bubbles: true })); }, value);
      return (await saved).request().postDataJSON();
    };
    // Each time, the other window sets another one first.
    settings.Night = { ...settings.Night, displays: { two: { refresh: 50, name: 'Side' } } };
    assert.deepEqual(await choose('displays', 'hdr', 'on'), { displays: { two: { refresh: 50, name: 'Side' }, one: { hdr: true, name: 'Ultrawide' } } });
    settings.Night = { ...settings.Night, devices: { pad: { polling_rate: '8000 Hz' } } };
    assert.deepEqual(await choose('devices', 'polling_rate', '1'), { devices: { pad: { polling_rate: '8000 Hz' }, mouse: { polling_rate: '8000 Hz' } } });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a sheet waits for the effects’ names, and shows its layers without them when they can’t be had', async () => {
    /** @type {(value: unknown) => void} */
    let answer = () => {};
    const names = new Promise((ok) => { answer = ok; });
    const { page, context } = await site('#/profiles/Night', { more: { '/api/effects': () => names } });
    const lighting = page.locator('cd-sheet.pf-sheet [data-part="lighting"]');
    await until(page, () => !!document.querySelector('cd-sheet.pf-sheet [data-part="gpu"] dl'));
    assert.match(await lighting.innerText(), /Reading…/);
    assert.doesNotMatch(await lighting.innerText(), /Breathing/);
    answer(reply(500, { error: 'no names' }));
    await until(page, () => /Breathing/.test(document.querySelector('cd-sheet.pf-sheet [data-part="lighting"]')?.textContent || ''));
    await context.close();
  });

  test('the sheet says it in words: the layers top first, fans, only the cards with a preset, the rules that choose it', async () => {
    const { page, problems, context } = await site('#/profiles/Night');
    const sheet = page.locator('cd-sheet.pf-sheet');
    await until(page, () => !!document.querySelector('cd-sheet.pf-sheet [data-part="gpu"] dl'));
    assert.match(await sheet.locator('[data-part="state"]').innerText(), /Running/);
    assert.equal(await sheet.locator('[data-role="run-now"]').count(), 0, 'no Run for the profile that runs');
    assert.match(await sheet.locator('[data-part="lighting"]').innerText(), /Deep blue/);
    assert.equal(await sheet.locator('[data-part="fans"] dl > div').count(), 2);
    // Only Card A has a preset: Card B isn't counted or listed.
    assert.deepEqual(await sheet.locator('[data-part="gpu"] dt').allInnerTexts(), ['Card A']);
    assert.match(await sheet.locator('[data-part="gpu"]').innerText(), /Quiet/);
    assert.doesNotMatch(await sheet.locator('[data-part="gpu"]').innerText(), /keep their own|Card B/);
    assert.match(await sheet.locator('[data-part="chosen"]').innerText(), /3\s+22:00–07:00\s+Off/);
    // Delete is held back, its reason behind a "?".
    assert.ok(await sheet.locator('[data-role="delete"] button').isDisabled());
    assert.equal(await sheet.locator('[data-role="delete-why"]').evaluate((el) => /** @type {any} */ (el).text), 'The profile that runs can’t be deleted: run another one first.');

    // Race: not running, its layers top first, Run.
    await tileAt(page, 'Race').click({ position: AT });
    await until(page, () => /Flash[\s\S]*Base/.test(document.querySelector('cd-sheet.pf-sheet [data-part="lighting"]')?.textContent || ''));
    assert.match(await sheet.locator('[data-part="state"]').innerText(), /Not running/);
    assert.match(await sheet.locator('[data-part="gpu"]').innerText(), /Not set/);
    assert.match(await sheet.locator('[data-part="chosen"]').innerText(), /1\s+race\.exe/);
    assert.ok(await sheet.locator('[data-role="delete"] button').isEnabled());
    assert.equal(await sheet.locator('[data-role="delete-why"]').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('new, duplicate, rename (in the sheet and the tile’s menu) and delete, each written; a taken name is refused', async () => {
    const { page, problems, context, calls, state } = await site('#/profiles');
    const written = () => calls.filter((c) => c.method !== 'GET').map((c) => `${c.method} ${decodeURIComponent(c.path)}`);

    // New profile: a name, then its sheet.
    await page.locator('[data-role="new-profile"]').click();
    let dlg = page.getByRole('dialog', { name: 'New profile' });
    assert.equal(await dlg.getByRole('textbox', { name: 'Name' }).inputValue(), 'New profile');
    await dlg.getByRole('textbox', { name: 'Name' }).fill('Night');
    await dlg.getByRole('button', { name: 'Create' }).click();
    await dlg.getByText('A profile with this name exists already.').waitFor();
    await dlg.getByRole('textbox', { name: 'Name' }).fill('Movie');
    await dlg.getByRole('button', { name: 'Create' }).click();
    await until(page, () => location.hash === '#/profiles/Movie');
    await until(page, () => !!document.querySelector('.pf-tile[data-profile="Movie"]'));
    assert.deepEqual(written(), ['PUT /api/profiles/Movie']);

    // Duplicate Night from the tile's menu: the lighting, the fans and the card preset.
    await tileAt(page, 'Night').click({ button: 'right', position: AT });
    await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
    const items = await page.locator('cd-context-menu .kit-menu-item').evaluateAll((els) => els.map((el) => `${el.textContent?.trim()}${el.getAttribute('aria-disabled') === 'true' ? ' (off)' : ''}`));
    assert.deepEqual(items.map((s) => s.replace(/\s+/g, ' ')), ['Open', 'Rename…', 'Duplicate…', 'Export', 'Delete…Runs now (off)']);
    await page.locator('cd-context-menu .kit-menu-item', { hasText: 'Duplicate…' }).click();
    dlg = page.getByRole('dialog', { name: 'Duplicate “Night”' });
    assert.equal(await dlg.getByRole('textbox', { name: 'Name of the copy' }).inputValue(), 'Night copy');
    await dlg.getByRole('button', { name: 'Duplicate' }).click();
    await until(page, () => location.hash === '#/profiles/Night%20copy');
    // Copied on the service in one step, so a device that isn't plugged in doesn't stop it.
    assert.deepEqual(written().slice(1), ['POST /api/profiles/Night/duplicate']);
    assert.deepEqual(calls.find((c) => c.path.endsWith('/duplicate'))?.body, { to: 'Night copy' });

    // Rename in the sheet: a taken name is refused, then Race is "Racing", its rule too.
    await page.goto(`${h.url}/#/profiles/Race`);
    await until(page, () => !!document.querySelector('cd-sheet.pf-sheet [data-role="rename"]'));
    await page.locator('cd-sheet.pf-sheet [data-role="rename"]').click();
    dlg = page.getByRole('dialog', { name: 'Rename “Race”' });
    await dlg.getByRole('textbox', { name: 'Name' }).fill('Work');
    await dlg.getByRole('button', { name: 'Rename' }).click();
    await dlg.getByText('A profile with this name exists already.').waitFor();
    await dlg.getByRole('textbox', { name: 'Name' }).fill('Racing');
    await dlg.getByRole('button', { name: 'Rename' }).click();
    await until(page, () => location.hash === '#/profiles/Racing');
    const rename = calls.find((c) => c.method === 'POST' && c.path === '/api/profiles/Race/rename');
    assert.deepEqual(rename?.body, { to: 'Racing' });
    await until(page, () => /Racing/.test(document.querySelector('.pfr-item .pfr-prof')?.textContent || ''));
    assert.deepEqual(await page.locator('.pf-tile[data-profile="Racing"] [data-slot="rule"]').getAttribute('aria-label'), 'Chosen by rule 1: race.exe');
    assert.equal(written().filter((w) => w.startsWith('PATCH')).length, 0, 'the service renames the rules itself');

    // Rename from the tile's menu.
    await tileAt(page, 'Work').click({ button: 'right', position: AT });
    await page.locator('cd-context-menu .kit-menu-item', { hasText: 'Rename…' }).click();
    dlg = page.getByRole('dialog', { name: 'Rename “Work”' });
    await dlg.getByRole('textbox', { name: 'Name' }).fill('Office');
    await dlg.getByRole('button', { name: 'Rename' }).click();
    await until(page, () => !!document.querySelector('.pf-tile[data-profile="Office"]'));
    assert.equal(await page.evaluate(() => location.hash), '#/profiles/Racing', 'the open sheet stays');

    // Delete Movie: asked, then gone, its sheet closed.
    await page.goto(`${h.url}/#/profiles/Movie`);
    await until(page, () => !!document.querySelector('cd-sheet.pf-sheet[open] [data-role="delete"]'));
    await page.locator('cd-sheet.pf-sheet [data-role="delete"]').click();
    dlg = page.getByRole('dialog', { name: 'Delete “Movie”?' });
    await dlg.getByText('These alerts no longer switch to it: CPU too hot.').waitFor();
    await dlg.getByRole('button', { name: 'Delete profile' }).click();
    await until(page, () => location.hash === '#/profiles' && !document.querySelector('.pf-tile[data-profile="Movie"]'));
    assert.ok(written().includes('DELETE /api/profiles/Movie'));
    assert.deepEqual(state.profiles, ['Default', 'Night', 'Racing', 'Office', 'automatic', 'Night copy']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('rules: added, checked, edited, turned off and on, reordered by keyboard, menu and drag, removed; each saved at once, with Undo', async () => {
    const { page, problems, context, patches, state } = await site('#/profiles');
    const procs = () => patches.at(-1)?.games.auto_profiles.map((/** @type {any} */ r) => r.process || r.time?.from);
    await until(page, () => document.querySelectorAll('.pfr-item').length === 3);
    assert.equal(await page.locator('.pf-rules-sec .pf-count').innerText(), '3');
    // A rule's places say it all: program, time, profile, paused devices.
    assert.equal(await page.locator('.pfr-main').nth(1).getAttribute('aria-label'), 'Rule 2: code.exe, Any time, Work');
    assert.equal(await page.locator('.pfr-item').nth(1).locator('.pfr-pause').getAttribute('aria-label'), 'Pauses 1 device: Keyboard');

    // Added: incomplete, marked, not saved.
    await page.locator('[data-role="add-rule"]').click();
    await until(page, () => document.querySelectorAll('.pfr-item').length === 4 && !!document.querySelector('[data-part="rule-editor"]'));
    assert.equal(await page.locator('.pfr-item').nth(3).locator('.pfr-bad').getAttribute('aria-label'), 'Needs something to wait for: not saved');
    await new Promise((ok) => setTimeout(ok, 1000));
    assert.equal(patches.length, 0);
    // A program: saved once the typing pauses, the others kept as they were.
    await page.locator('[data-part="rule-editor"] cd-input.pf-proc input').fill('notepad.exe');
    await soon(() => patches.length === 1, 'the new rule is saved');
    assert.deepEqual(patches[0].games.auto_profiles.at(-1), { enabled: true, process: 'notepad.exe', profile: 'Night', pause_devices: [], game: false }, 'typed, and known as no game');
    assert.deepEqual(patches[0].games.war_thunder, { enabled: true }, 'other game settings stay');
    // Its profile: saved at once.
    await page.locator('[data-part="rule-editor"]').getByRole('combobox', { name: 'Rule 4: profile' }).selectOption('Work');
    await soon(() => patches.length === 2, 'the profile is saved');
    assert.equal(patches[1].games.auto_profiles[3].profile, 'Work');
    // It is a game after all.
    const game = page.locator('[data-part="rule-editor"]').getByRole('checkbox', { name: 'Rule 4: the program is a game' });
    assert.equal(await game.isChecked(), false);
    await game.check();
    await soon(() => patches.length === 3, 'the mark is saved');
    assert.equal(patches[2].games.auto_profiles[3].game, true);
    patches.splice(2, 1);
    await page.locator('[data-part="rule-editor"]').getByRole('button', { name: 'Done' }).click();
    await until(page, () => !document.querySelector('[data-part="rule-editor"]'));

    // Off, then Undo.
    await page.getByRole('switch', { name: 'Use rule 1' }).click();
    await soon(() => patches.length === 3, 'off is saved');
    assert.equal(patches[2].games.auto_profiles[0].enabled, false);
    await undo(page, 'Rule 1 off');
    await soon(() => patches.length === 4, 'Undo saves');
    assert.equal(patches[3].games.auto_profiles[0].enabled, true);
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('.pfr-item [role="switch"]'))?.checked === true);

    // The keyboard: ArrowDown on rule 1's grip; the grip keeps the focus.
    await page.getByRole('button', { name: 'Move rule 1' }).focus();
    await page.keyboard.press('ArrowDown');
    await soon(() => patches.length === 5, 'the move is saved');
    assert.deepEqual(procs(), ['code.exe', 'race.exe', '22:00', 'notepad.exe']);
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('aria-label')), 'Move rule 2');
    // The menu: Move up.
    await page.getByRole('button', { name: 'More for rule 4' }).click();
    await page.getByRole('menuitem', { name: 'Move up' }).click();
    await soon(() => patches.length === 6, 'Move up is saved');
    assert.deepEqual(procs(), ['code.exe', 'race.exe', 'notepad.exe', '22:00']);
    // A drag: rule 3 above rule 1.
    const grip = await page.getByRole('button', { name: 'Move rule 3' }).boundingBox();
    const first = await page.locator('.pfr-item').first().boundingBox();
    assert.ok(grip && first);
    await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
    await page.mouse.down();
    await page.mouse.move(grip.x + grip.width / 2, grip.y - 20, { steps: 4 });
    await page.mouse.move(first.x + 40, first.y + 4, { steps: 6 });
    await until(page, () => !!document.querySelector('.pfr-item.drop-before'));
    await page.mouse.up();
    await soon(() => patches.length === 7, 'the drag is saved');
    assert.deepEqual(procs(), ['notepad.exe', 'code.exe', 'race.exe', '22:00']);

    // Removed, then Undo.
    await page.getByRole('button', { name: 'More for rule 1' }).click();
    await page.getByRole('menuitem', { name: 'Remove' }).click();
    await soon(() => patches.length === 8, 'the removal is saved');
    assert.deepEqual(procs(), ['code.exe', 'race.exe', '22:00']);
    await undo(page, 'Rule 1 removed');
    await soon(() => patches.length === 9, 'Undo saves');
    assert.deepEqual(procs(), ['notepad.exe', 'code.exe', 'race.exe', '22:00']);

    // A save that fails is said, and the rows show what the service has.
    state.failPatch = true;
    await page.getByRole('switch', { name: 'Use rule 2' }).click();
    await page.getByText('Couldn’t save the rules').first().waitFor();
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelectorAll('.pfr-item [role="switch"]')[1])?.checked === true);
    assert.equal(patches.length, 9);
    assert.deepEqual(real(problems).filter((p) => !/status of 500/.test(p)), []);
    await context.close();
  });

  test('rules made in another window meanwhile stay: a switch, a move and a remove here change only their own rule, and the new one shows', async () => {
    const { page, problems, context, patches, state } = await site('#/profiles');
    const procs = () => patches.at(-1)?.games.auto_profiles.map((/** @type {any} */ r) => `${r.process || r.time?.from}${r.enabled === false ? ' (off)' : ''}`);
    await until(page, () => document.querySelectorAll('.pfr-item').length === 3);
    // The other window: a rule added, and rule 2 given another profile.
    state.rules = [...state.rules.map((r) => (r.process === 'code.exe' ? { ...r, profile: 'Night' } : r)), { enabled: true, process: 'cs2.exe', profile: 'Race', pause_devices: [] }];
    await page.getByRole('switch', { name: 'Use rule 1' }).click();
    await soon(() => patches.length === 1, 'off is saved');
    assert.deepEqual(procs(), ['race.exe (off)', 'code.exe', '22:00 (off)', 'cs2.exe']);
    assert.equal(patches[0].games.auto_profiles[1].profile, 'Night', 'the other window’s change stays');
    await until(page, () => document.querySelectorAll('.pfr-item').length === 4);
    // A move and a remove, of rules this page shows now.
    await page.getByRole('button', { name: 'Move rule 4' }).focus();
    await page.keyboard.press('ArrowUp');
    await soon(() => patches.length === 2, 'the move is saved');
    assert.deepEqual(procs(), ['race.exe (off)', 'code.exe', 'cs2.exe', '22:00 (off)']);
    state.rules = state.rules.filter((r) => r.process !== 'code.exe');
    await page.getByRole('button', { name: 'More for rule 3' }).click();
    await page.getByRole('menuitem', { name: 'Remove' }).click();
    await soon(() => patches.length === 3, 'the remove is saved');
    assert.deepEqual(procs(), ['race.exe (off)', '22:00 (off)'], 'the rule removed elsewhere doesn’t come back');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a rule waits for a full-screen game, a device or the microphone: chosen, saved, and marked while so', async () => {
    const s = service({ rules: [
      { enabled: true, process: 'race.exe', profile: 'Race', pause_devices: [], microphone: true },
      { enabled: true, process: '', profile: 'Work', pause_devices: [], device: { usb: '044f:0402', name: 'Joystick' } },
    ] });
    /** @type {any} */
    let now = { fullscreen_game: false, microphone: true, devices: [] };
    let available = { fullscreen_game: true, microphone: true, device: true };
    /** @type {boolean[]} */
    const asked = [];
    /** @type {any} */ (s.api)['/api/triggers'] = (/** @type {{ query: URLSearchParams }} */ { query }) => {
      const all = query.get('devices') === 'true';
      asked.push(all);
      return { available, now, ...(all ? { devices: [
        { usb: '1b1c:0c10', name: 'Case fans', candela: true },
        { usb: '3344:8193', name: 'Throttle', candela: false },
        { usb: '0001:0002', name: 'Pad', candela: false }, { usb: '0001:0003', name: 'Pad', candela: false }, { usb: '0009:0009', name: '', candela: false },
      ] } : {}) };
    };
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api: s.api });
    await liveService(page);
    await page.goto(`${h.url}/#/profiles`);
    await shows(page, 'profiles');
    // Both say what they wait for; a dot on what is so now (the program and the microphone, not the stick).
    await until(page, () => document.querySelectorAll('.pfr-item .pf-dot').length === 2);
    const waits = (/** @type {number} */ i) => page.locator('.pfr-item').nth(i).locator('[data-waits]').evaluateAll((els) => els.map((el) => `${el.textContent?.trim()}${el.querySelector('.pf-dot') ? ' •' : ''}`));
    assert.deepEqual(await waits(0), ['race.exe •', 'Microphone in use •']);
    assert.deepEqual(await waits(1), ['Joystick']);
    assert.equal(await page.locator('.pfr-main').first().getAttribute('aria-label'), 'Rule 1: race.exe + Microphone in use, Any time, Race');
    assert.ok(!asked.includes(true), 'the devices are asked for only while a rule is edited');

    // The stick's rule: it is not plugged in, and stays chosen.
    await page.locator('.pfr-main').nth(1).click();
    const editor = page.locator('[data-part="rule-editor"]');
    const device = editor.getByRole('combobox', { name: 'Rule 2: only while plugged in' });
    await until(page, () => (document.querySelector('.pfr-device select')?.querySelectorAll('option').length ?? 0) === 7);
    assert.deepEqual(await device.locator('option').allInnerTexts(), ['Any', 'Joystick (not plugged in)', 'Case fans', 'Throttle', 'Pad (0001:0002)', 'Pad (0001:0003)', '0009:0009']);
    assert.deepEqual(await device.locator('optgroup').evaluateAll((els) => els.map((el) => el.getAttribute('label'))), ['In Candela', 'Others']);
    assert.equal(await device.inputValue(), '044f:0402');
    await device.selectOption('3344:8193');
    await soon(() => s.patches.length === 1, 'the device is saved');
    assert.deepEqual(s.patches[0].games.auto_profiles[1], { enabled: true, process: '', profile: 'Work', pause_devices: [], device: { usb: '3344:8193', name: 'Throttle' } });
    // A full-screen game too; then the device goes.
    await editor.locator('label', { hasText: 'Full-screen game' }).click();
    await soon(() => s.patches.length === 2, 'the game is saved');
    assert.equal(s.patches[1].games.auto_profiles[1].fullscreen_game, true);
    await device.selectOption('');
    await soon(() => s.patches.length === 3, 'no device is saved');
    assert.deepEqual(s.patches[2].games.auto_profiles[1], { enabled: true, process: '', profile: 'Work', pause_devices: [], fullscreen_game: true });
    // The last thing it waits for goes: not saved, and says why.
    await editor.locator('label', { hasText: 'Full-screen game' }).click();
    await until(page, () => document.querySelectorAll('.pfr-item')[1]?.querySelector('.pfr-bad')?.getAttribute('aria-label') === 'Needs something to wait for: not saved');

    // A system that can't tell when the microphone is in use: held back, but a rule that has it can lose it.
    available = { ...available, microphone: false };
    now = { ...now, microphone: null };
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('[data-while="microphone"]'))?.disabled === true, undefined, 8000);
    assert.equal(await page.locator('[data-while="fullscreen_game"]').isDisabled(), false);
    await page.locator('.pfr-main').first().click();
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('[data-while="microphone"]'))?.checked === true);
    assert.equal(await page.locator('[data-while="microphone"]').isDisabled(), false);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a rule that applies now is marked, once, and the tile it chooses says so', async () => {
    const s = service();
    s.state.active = 'Race';
    s.state.auto = { process: 'race.exe', profile: 'Race', pause_devices: [], time: null };
    s.state.autoIndex = 0;
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api: s.api });
    await liveService(page);
    await page.goto(`${h.url}/#/profiles/Race`);
    await shows(page, 'profiles');
    await until(page, () => !!document.querySelector('.pfr-item .pf-now'));
    assert.equal(await page.locator('.pfr .pf-now').count(), 1);
    assert.equal(await page.locator('.pf-tile[data-profile="Race"] [data-slot="rule"]').getAttribute('aria-label'), 'Chosen by rule 1: race.exe, applies now');
    assert.equal(await page.locator('.pf-tile[data-profile="Race"] .pf-tile-link').getAttribute('aria-label'), 'Race, Running · rule 1');
    // Night, the choice it went back to, says so on its tile.
    assert.match(await page.locator('.pf-tile[data-profile="Night"] .pf-tile-sub').innerText(), /^Your choice/);
    await until(page, () => /Running · rule 1/.test(document.querySelector('cd-sheet.pf-sheet [data-part="state"]')?.textContent || ''));
    assert.ok(await page.locator('cd-sheet.pf-sheet [data-role="delete"] button').isDisabled());
    // The profile chosen by hand can't go either while a rule runs another.
    await tileAt(page, 'Night').click({ button: 'right', position: AT });
    await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
    const del = page.locator('cd-context-menu .kit-menu-item', { hasText: 'Delete…' });
    assert.equal(await del.getAttribute('aria-disabled'), 'true');
    assert.match(await del.innerText(), /Your choice/);
    await page.keyboard.press('Escape');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('on a phone: a rule for the microphone says it is shown on the PC only, and its editor doesn’t offer it', async () => {
    const rule = { enabled: true, process: '', profile: 'Race', pause_devices: [], private: true };
    const s = service({ active: 'Race', rules: [rule, { enabled: true, process: 'code.exe', profile: 'Work', pause_devices: [] }] });
    s.state.auto = { ...rule, time: null };
    s.state.autoIndex = 0;
    const status = /** @type {any} */ (pretend({}))['/api/status'];
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'light', touch: true, api: pretend({ ...s.api, '/api/status': { ...status, this_pc: false } }) });
    await liveService(page);
    await page.goto(`${h.url}/#/profiles`);
    await shows(page, 'profiles');
    const row = page.locator('.pfr-item').first();
    await row.waitFor({ timeout: 8000 });
    assert.equal(await row.locator('.pfr-waits').innerText(), 'Shown on PC only');
    assert.match(await row.locator('.pfr-mark').innerText(), /now/i, 'that it applies shows');
    await row.locator('.pfr-main').click();
    const editor = page.locator('.pfr-editor');
    await editor.waitFor({ timeout: 8000 });
    assert.match(await editor.innerText(), /Shown on PC only/);
    assert.equal(await editor.locator('.pfr-while, .pfr-device').count(), 0);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, 'no page wider than the window');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('nothing but Default: one tile, Delete held back, “No rules”, Add rule', async () => {
    const { page, problems, context } = await site('#/profiles', { service: { profiles: ['Default'], rules: [], active: 'Default' } });
    await until(page, () => document.querySelectorAll('.pf-tile').length === 1);
    assert.equal(await page.locator('[data-part="no-rules"]').innerText(), 'No rules');
    assert.ok(await page.locator('[data-role="add-rule"]').isVisible());
    assert.equal(await page.locator('.pf-rules-sec .pf-count').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a hotkey for a profile: set in its sheet with the profile chosen, then changed; another computer has none to set', async () => {
    const svc = keyboardService();
    // The profiles here are the page's own.
    const actions = [{ id: 'profile', group: 'profiles', name: 'Profile', repeats: false, key_only: false, needs: ['name'], choices: ['Night', 'Race'].map((name) => ({ set: { name }, label: name })) }];
    const more = new Proxy(svc.api, { get: (t, k) => (k === '/api/quick/actions' ? { actions } : t[/** @type {string} */ (k)]) });
    const { page, problems, context } = await site('#/profiles/Race', { more });
    const part = page.locator('.pfs-part[data-part="hotkey"]');
    const has = (/** @type {string} */ keys) => until(page, (want) => [...document.querySelectorAll('.pfs-part[data-part="hotkey"] kbd')].map((k) => k.textContent).join('+') === want, keys);
    await part.getByRole('button', { name: 'Set a hotkey…' }).click();
    const dialog = page.getByRole('dialog', { name: 'New hotkey' });
    await until(page, () => document.querySelector('dialog[open] .kit-hotkey-key')?.getAttribute('aria-pressed') === 'true');
    assert.deepEqual(await dialog.getByRole('combobox').evaluateAll((all) => all.map((s) => /** @type {HTMLSelectElement} */ (s).selectedOptions[0].label)), ['Switch to a profile', 'Race']);
    await page.keyboard.press('Control+Alt+KeyR');
    await until(page, () => /Ctrl\s*\+\s*Alt\s*\+\s*R/.test(document.querySelector('dialog[open] .kit-hotkey-key')?.textContent ?? ''));
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await has('Ctrl+Alt+R');
    assert.deepEqual(svc.state.hotkeys.map((k) => [k.key, k.do]), [['Ctrl+Alt+R', { action: 'profile', name: 'Race' }]]);
    assert.equal(await page.locator('cd-sheet.pf-sheet').getByRole('heading', { name: 'Race' }).isVisible(), true, 'the sheet is still open');
    // The one there is is changed, not a second one made.
    await part.getByRole('button', { name: 'Change the hotkey' }).click();
    await page.locator('dialog[open] .kit-hotkey-key').click();
    await page.keyboard.press('Control+Shift+F9');
    await until(page, () => /F9/.test(document.querySelector('dialog[open] .kit-hotkey-key')?.textContent ?? ''));
    await page.getByRole('dialog', { name: 'Change the hotkey' }).getByRole('button', { name: 'Save', exact: true }).click();
    await has('Ctrl+Shift+F9');
    assert.equal(svc.state.hotkeys.length, 1);
    assert.deepEqual(real(problems), []);
    await context.close();

    const status = /** @type {Record<string, unknown>} */ (pretend()['/api/status']);
    const other = await site('#/profiles/Race', { more: { ...svc.api, '/api/status': { ...status, this_pc: false } } });
    await other.page.locator('.pfs [data-role="duplicate"]').waitFor();
    assert.equal(await other.page.locator('.pfs-part[data-part="hotkey"]').count(), 0);
    assert.deepEqual(real(other.problems), []);
    await other.context.close();
  });

  test('at 390 px: tiles in one column, the sheet over them, the rules in two lines, nothing wider than the window', async () => {
    const { page, problems, context } = await site('#/profiles', { width: 390, height: 844 });
    await until(page, () => document.querySelectorAll('.pf-tile').length === 5);
    const lefts = new Set(await page.locator('.pf-tile').evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().left))));
    assert.equal(lefts.size, 1, 'one column');
    const wide = await page.evaluate(() => document.documentElement.scrollWidth);
    assert.ok(wide <= 390, `nothing wider than the window (${wide} px)`);
    assert.ok(await page.locator('.pfr-item').first().locator('.pfr-prof').isVisible(), 'a rule shows its profile');
    await tileAt(page, 'Race').click({ position: AT });
    await until(page, () => !!document.querySelector('cd-sheet.pf-sheet[open] [data-role="run-now"]'));
    assert.ok(await page.locator('cd-sheet.pf-sheet [data-role="run-now"]').isVisible());
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/profiles');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a profile file: it says what came in and what stayed out; a name in use asks to replace that profile or import beside it', async () => {
    const { page, problems, context, api, state } = await site('#/profiles');
    /** @type {any[]} */
    const sent = [];
    const answer = { took: { lighting: true, fan_channels: 2, auto_rules: 1 }, absent: [{ kind: 'gpu_preset', id: 'Card C', name: 'Silent' }], skipped: [] };
    /** @type {any} */ (api)['/api/profiles/import'] = (/** @type {{ body: any }} */ { body }) => {
      sent.push(body);
      const replaced = state.profiles.includes(body.name);
      if (replaced && !body.replace) return reply(409, { error: 'taken' });
      if (!replaced) state.profiles = [...state.profiles, body.name];
      return { ok: true, name: body.name, replaced, ...answer };
    };
    const pick = async (/** @type {string} */ file, /** @type {string} */ content) => {
      await page.locator('[data-role="import"]').click();
      const chooser = page.waitForEvent('filechooser');
      await page.getByRole('menuitem', { name: 'A profile file…' }).click();
      await (await chooser).setFiles({ name: file, mimeType: 'application/json', buffer: Buffer.from(content) });
    };
    const toast = (/** @type {string} */ text) => page.locator('cd-toast:not(.out)', { hasText: text });
    const dialog = page.locator('dialog[open]');

    // A free name: imported at once, with what came in and what doesn't fit, and Run.
    await pick('Desk.candela-profile.json', JSON.stringify({ name: 'Desk', scene: {} }));
    await toast('Imported Desk: lighting, fan settings for 2 channels, and 1 auto-profile rule.').waitFor();
    await toast('GPU presets this PC doesn’t have, not applied: Silent (Card C).').waitFor();
    assert.deepEqual(sent.map((b) => [b.name, b.replace]), [['Desk', false]]);
    assert.equal(await toast('Imported Desk').getByRole('button', { name: 'Run' }).count(), 1);

    // A name in use, even where the file itself says "replace": it asks; Cancel sends nothing.
    const race = JSON.stringify({ name: 'Race', scene: {}, replace: true });
    await pick('Race.json', race);
    await dialog.getByText('Replace “Race”?').waitFor();
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'detached' });
    assert.equal(sent.length, 1, 'nothing sent');
    // Beside it: another name, one that is free already filled in.
    await pick('Race.json', race);
    await dialog.getByRole('button', { name: 'Import as…' }).click();
    const name = dialog.getByLabel('Name', { exact: true });
    await name.waitFor();
    assert.notEqual(await name.inputValue(), 'Race');
    await name.fill('Race of a friend');
    await dialog.getByRole('button', { name: 'Import', exact: true }).click();
    await toast('Imported Race of a friend').waitFor();
    assert.deepEqual([sent[1].name, sent[1].replace], ['Race of a friend', false]);
    // Replaced, once told to.
    await pick('Race.json', race);
    await dialog.getByRole('button', { name: 'Replace', exact: true }).click();
    await toast('Replaced Race: lighting').waitFor();
    assert.deepEqual([sent[2].name, sent[2].replace], ['Race', true]);

    // Not a profile file: said, nothing sent.
    await pick('notes.json', 'not JSON');
    await toast('notes.json').waitFor();
    assert.equal(sent.length, 3);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
