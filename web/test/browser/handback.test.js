// Hand back and Take back, on the Devices page and the capture page, against a
// pretend service that keeps what is handed back: a device's page hands it back
// after a dialog that says what goes with it and what its fans do, its row in the
// list then says "Handed back" and takes it back; the capture page hands back a device
// Candela drives, offers "Hand it back first" when one is picked, and asks before
// the capture stops whether to take back what it handed back (the service keeps
// that choice); a capture that ends by itself says so, then what Candela took back;
// a dashboard window offers no Hand back, and a screen's page follows a hand-back
// made elsewhere (the live status names the screens handed back). Handing back
// "Always" turns the device off, and Take back turns it on again; a memory kit's
// Settings choose what it does while another program runs, and each stick's
// "Lit by"; a device handed to a program says so; a stick left to another program
// keeps its slot and zone.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start, until } from './harness.js';
import { service } from './appearance-service.js';

const skip = await skipReason();

const SENTENCE = 'Candela lets go: the device’s own lighting, or its maker’s app, takes over until you take it back.';
const HUB = { id: 'virtual:hub', name: 'UNI HUB', kind: 'device' };
const SCREEN = { id: 'virtual_lcd:hub', name: 'Hub screen', kind: 'screen' };
const FAN = 'Fans on UNI HUB: goes back to its own control (the motherboard or the device).';
const ALONE = 'Fans on UNI HUB: stays at its last speed (40 %) until you take the device back. Nothing else sets its speed.';

/**
 * A pretend service with one hub, which it hands back and takes back. `alone`:
 * its fans can't go back to anything else, so handing back needs `confirm`.
 */
function pretend({ alone = false } = {}) {
  const { api } = service();
  const state = {
    handed: false,
    capture: /** @type {Record<string, any> | null} */ (null),
    takeBack: true,
    last: /** @type {Record<string, any> | null} */ (null),
    /** Screens: a dashboard window and one of its own, which may be handed back. */
    lcds: /** @type {Record<string, any>[]} */ ([]),
    screenHanded: false,
  };
  const handedBack = () => (state.handed ? { since: new Date().toISOString(), by: state.capture ? 'capture' : 'user', with: [SCREEN] } : null);
  const device = () => ({
    id: HUB.id, name: HUB.name, enabled: true, source: 'virtual', paused: false, held: false,
    info: { id: HUB.id, name: HUB.name, vendor: 'Candela', kind: 'fan', driver: 'virtual' },
    zones: [], capabilities: {}, fan_channels: [],
    status: state.handed ? { state: 'stopped', health: 'off' } : { state: 'running', health: 'connected' },
    handed_back: handedBack(),
  });
  const row = () => ({
    id: '0cf2:a102@001-4', vid: '0cf2', pid: 'a102', name: 'UNI HUB', vendor: 'Lian Li', location: '4', known: true,
    candela: [{ ...HUB, handed_back: state.handed, by: state.handed ? 'capture' : null, off: false }],
    candela_uses: !state.handed, handed_back: state.handed,
  });
  const path = `/api/devices/${encodeURIComponent(HUB.id)}`;
  const plan = () => ({
    id: HUB.id, kind: 'device', name: HUB.name, together: [HUB, SCREEN],
    fans: [alone ? { text: ALONE, can_hand_back: false } : { text: FAN, can_hand_back: true }], confirm: alone,
  });
  /** @type {Record<string, unknown>} */
  const known = {
    ...api,
    '/api/devices': () => [device()],
    '/api/layout': { devices: [] },
    '/api/effects': [],
    '/api/supported': { devices: [] },
    '/api/groups': [],
    '/api/profiles': { active: 'Default', selected: 'Default', profiles: ['Default'] },
    '/api/fans': { channels: [], sensors: [], presets: [] },
    '/api/lcds': () => state.lcds.map((l) => ({
      ...l, handed_back: l.source !== 'window' && state.screenHanded ? { since: new Date().toISOString(), by: 'user', with: [] } : null,
    })),
    [`GET ${path}/hand_back`]: () => ({ ...plan(), handed_back: handedBack() }),
    [`POST ${path}/hand_back`]: (/** @type {{ body: any }} */ { body }) => {
      if (alone && !body?.confirm) return reply(409, { ...plan(), error: 'confirm', needs_confirm: true });
      state.handed = true;
      return { handed_back: handedBack(), together: [HUB, SCREEN], fans: [], notes: [] };
    },
    [`POST ${path}/take_back`]: () => { state.handed = false; return { taken_back: [HUB, SCREEN], notes: [] }; },
    '/api/capture/status': () => ({
      installed: true, backend: { ready: true, method: 'usbmon', platform: 'linux' },
      running: state.capture
        ? { id: 'c0', devices: ['UNI HUB'], live: { steps: 0, packets: 0 }, handed_back: state.handed ? [HUB, SCREEN] : [], take_back: state.takeBack }
        : null,
      last: state.last,
    }),
    'POST /api/capture/take_back_after': (/** @type {{ body: any }} */ { body }) => {
      if (!state.capture) return reply(409, { error: 'no capture is running' });
      state.takeBack = body?.take_back === true;
      return { running: {} };
    },
    '/api/capture/devices': () => ({ devices: [row()] }),
    '/api/capture/sessions': { sessions: [], notes: [] },
    'POST /api/capture/hand_back': () => { state.handed = true; return { handed_back: [HUB, SCREEN], fans: [], notes: [] }; },
    'POST /api/capture/start': (/** @type {{ body: any }} */ { body }) => {
      if (body.hand_back && alone && !body.confirm) return reply(409, { ...plan(), error: 'confirm', needs_confirm: true });
      if (body.hand_back) state.handed = true;
      state.capture = body;
      state.takeBack = true;
      return {};
    },
    'POST /api/capture/stop': (/** @type {{ body: any }} */ { body }) => {
      state.capture = null;
      const taken = body?.take_back !== false && state.handed ? [HUB, SCREEN] : [];
      if (taken.length) state.handed = false;
      return { session: { id: 'c1' }, taken_back: taken, notes: [] };
    },
    '/api/capture/sessions/c1': { session: { id: 'c1', devices: [] }, capture: {}, changes: [] },
  };
  const answers = new Proxy(known, {
    get: (t, k) => (typeof k !== 'string' || Object.hasOwn(t, k) ? t[/** @type {string} */ (k)] : k.startsWith('/api/') ? reply(404, { error: 'not here' }) : undefined),
  });
  return { api: answers, state };
}

/** The page header's ⋯ (Identify, Hand back or Take back, Rename), its Take back of a device handed back, and the state beside the name. */
const MORE = 'cd-page-header [data-role="more"]';
const TAKE = 'cd-page-header cd-button[data-role="take-back"]';
const STATE = 'cd-page-header .dv-state-badge';
/** In the page: no state beside the name (it runs as usual). */
const noBadge = () => !document.querySelector('cd-page-header .dv-state-badge');
/**
 * Picks an item of the header's ⋯ menu.
 * @param {import('playwright-core').Page} page @param {string} label
 */
async function pick(page, label) {
  await page.locator(MORE).click();
  const item = page.locator('[role="menuitem"]', { hasText: label }).first();
  await item.waitFor();
  await item.click();
}
/** The items of the header's ⋯ menu, by their first line; it closes again. @param {import('playwright-core').Page} page */
async function moreItems(page) {
  await page.locator(MORE).click();
  await page.locator('[role="menuitem"]').first().waitFor();
  const items = (await page.locator('[role="menuitem"]').allInnerTexts()).map((t) => t.trim().split('\n')[0]);
  await page.keyboard.press('Escape');
  return items;
}
/** In the page: whether the state beside the name reads `want`. @param {string} want */
const stateIs = (want) => document.querySelector('cd-page-header .dv-state-badge')?.textContent?.trim() === want;
/** In the page: whether the state beside the name reads anything but `was`. @param {string} was */
const stateIsNot = (was) => document.querySelector('cd-page-header .dv-state-badge')?.textContent?.trim() !== was;

/** Waits (in the test) until `check` holds. @param {() => boolean} check */
async function settled(check) {
  const end = Date.now() + 5000;
  while (!check()) {
    if (Date.now() > end) throw new Error(`never settled: ${check}`);
    await new Promise((r) => setTimeout(r, 20));
  }
}

/** Problems less the 404s of what the pretend service doesn't answer, and its missing live connection. @param {string[]} problems */
const real = (problems) => problems.filter((p) => !/Failed to load resource: the server responded with a status of 404/.test(p)
  && !/WebSocket connection to '.*\/api\/live' failed/.test(p));

describe('hand back and take back', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('a device’s page hands it back after saying what goes with it, and takes it back', async () => {
    const fake = pretend();
    const { page, context, problems, calls } = await h.page({ width: 1440, height: 900, api: fake.api });
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(HUB.id)}`);
    await page.locator(MORE).waitFor();
    // Running as usual: no state beside the name (the list's dot says it).
    assert.equal(await page.locator(STATE).count(), 0);
    await pick(page, 'Hand back');
    const dlg = page.locator('dialog[open]');
    await dlg.waitFor();
    assert.equal(await dlg.locator('h2').textContent(), 'Hand back UNI HUB?');
    const text = await dlg.textContent();
    for (const want of [SENTENCE, 'Hub screen', FAN, 'Not saved: it lasts until you take it back or Candela restarts.']) assert.ok(text?.includes(want), `${want} in ${text}`);
    await dlg.locator('.dlg-foot button', { hasText: 'Hand back' }).click();
    // Handed back: the state says so (not an error, not turned off), with Take back.
    await until(page, stateIs, 'Handed back');
    assert.deepEqual(calls.filter((c) => c.method === 'POST' && /_back$/.test(c.path)).map((c) => [c.path, c.body]), [[`/api/devices/${encodeURIComponent(HUB.id)}/hand_back`, { confirm: false }]]);
    assert.match(await page.locator('cd-devices-page [data-part="handed"]').textContent() || '', /^Handed back at \d{1,2}:\d\d(?: [AP]M)?, with Hub screen\. Candela opens it again when you take it back\.$/);
    // Take back in the header, where its brightness was, and in the ⋯.
    assert.deepEqual(await moreItems(page), ['Identify', 'Take back', 'Rename']);
    await page.locator(TAKE).click();
    await until(page, noBadge);
    assert.equal(await page.locator(TAKE).count(), 0);
    // The button gone, the focus goes to the ⋯ beside it.
    await until(page, () => document.activeElement?.closest('[data-role]')?.getAttribute('data-role') === 'more');
    assert.deepEqual(await moreItems(page), ['Identify', 'Hand back', 'Reconnect', 'Rename']);
    assert.equal(fake.state.handed, false);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a fan that nothing else sets is said plainly, and handing back confirms it', async () => {
    const fake = pretend({ alone: true });
    const { page, context, problems, calls } = await h.page({ width: 1440, height: 900, api: fake.api });
    // On the device's page: the dialog warns, and handing back sends the confirmation.
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(HUB.id)}`);
    await pick(page, 'Hand back');
    const dlg = page.locator('dialog[open]');
    await dlg.waitFor();
    assert.ok((await dlg.textContent())?.includes(ALONE));
    assert.ok((await dlg.locator('.note.warn').textContent())?.includes('Some of these fans stay at one speed'));
    await dlg.locator('.dlg-foot button', { hasText: 'Hand back' }).click();
    await until(page, stateIs, 'Handed back');
    assert.deepEqual(calls.filter((c) => c.method === 'POST' && /_back$/.test(c.path)).map((c) => c.body), [{ confirm: true }]);
    // On the capture page: the start is refused until the user confirms in a dialog.
    fake.state.handed = false;
    await page.goto(`${h.url}/#/capture`);
    const row = page.locator('.cap-dev', { hasText: 'UNI HUB' });
    await row.locator('input[type=checkbox]').check();
    await page.locator('button', { hasText: 'Start capture' }).click();
    const ask = page.locator('dialog[open]');
    await ask.waitFor();
    assert.equal(await ask.locator('h2').textContent(), 'Hand back with these fans?');
    assert.ok((await ask.textContent())?.includes(ALONE));
    await ask.locator('.dlg-foot button', { hasText: 'Hand back' }).click();
    await page.locator('label', { hasText: 'Take it back after the capture' }).waitFor();
    assert.deepEqual(calls.filter((c) => c.path === '/api/capture/start').map((c) => [/** @type {any} */ (c.body).hand_back, /** @type {any} */ (c.body).confirm]), [[true, false], [true, true]]);
    assert.deepEqual(real(problems).filter((p) => !/status of 409/.test(p)), []);
    await context.close();
  });

  test('a handed-back device’s row in the list says so and takes it back', async () => {
    const fake = pretend();
    fake.state.handed = true;
    const { page, context, problems } = await h.page({ width: 1440, height: 900, api: fake.api });
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(HUB.id)}`);
    const row = page.locator(`cd-devices-page .dv-row[data-device="${HUB.id}"]`);
    await row.waitFor();
    assert.equal(await row.locator('.kit-item-desc').textContent(), 'Handed back');
    await row.locator('cd-button[data-role="take-back"]').click();
    await until(page, (id) => !document.querySelector(`cd-devices-page .dv-row[data-device="${id}"] .kit-item-desc`)?.textContent?.includes('Handed back'), HUB.id);
    // The button is gone: the focus is on the device's name.
    await until(page, () => !!document.activeElement?.classList.contains('kit-item-main'));
    assert.equal(fake.state.handed, false);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the capture page hands back first, and asks whether to take it back', async () => {
    const fake = pretend();
    const { page, context, problems, calls } = await h.page({ width: 1440, height: 900, api: fake.api });
    await page.goto(`${h.url}/#/capture`);
    const row = page.locator('.cap-dev', { hasText: 'UNI HUB' });
    await row.waitFor();
    assert.ok((await row.textContent())?.includes('Candela drives it'));
    await row.locator('button', { hasText: 'Hand back' }).waitFor();
    // Picked, it offers to hand it back first, ticked.
    const first = page.locator('label', { hasText: 'Hand it back first' });
    assert.equal(await first.isHidden(), true);
    await row.locator('input[type=checkbox]').check();
    await first.waitFor();
    assert.equal(await first.locator('input').isChecked(), true);
    await page.locator('button', { hasText: 'Start capture' }).click();
    await until(page, () => document.querySelector('.cap-step-input') && !document.querySelector('.cap-step-input')?.closest('[hidden]'));
    const start = /** @type {any} */ (calls.find((c) => c.path === '/api/capture/start')?.body);
    assert.equal(start?.hand_back, true);
    // Running: what was handed back for it, and whether to take it back after.
    const after = page.locator('label', { hasText: 'Take it back after the capture' });
    await after.waitFor();
    assert.ok((await page.locator('p', { hasText: 'Handed back for this capture' }).textContent())?.includes('UNI HUB and Hub screen'));
    await after.locator('input').uncheck();
    await page.locator('button', { hasText: 'Stop and save' }).click();
    // The capture's page, under Modules › Extensions (lib/route.js).
    await until(page, () => location.hash === '#/modules/extensions/capture/c1');
    assert.deepEqual(calls.find((c) => c.path === '/api/capture/stop')?.body, { take_back: false });
    assert.equal(fake.state.handed, true, 'left handed back');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
  test('on Linux without read access the capture page shows the one command, with Copy', async () => {
    const fake = pretend();
    const command = 'sudo setfacl -m u:1000:r /dev/usbmon*';
    fake.api['/api/capture/status'] = () => ({
      installed: true,
      backend: { ready: false, method: 'usbmon', platform: 'linux', installed: true, rights: false, command, problem: 'capturing needs read access to /dev/usbmonN' },
      running: null, last: null,
    });
    const { page, context, problems } = await h.page({ width: 1440, height: 900, api: fake.api });
    await page.goto(`${h.url}/#/capture`);
    const line = page.locator('[data-part="access-command"]');
    await line.waitFor();
    assert.equal(await line.locator('code').textContent(), command);
    assert.equal(await line.locator('button', { hasText: 'Copy' }).count(), 1);
    assert.equal(await page.locator('button', { hasText: 'Start capture' }).isDisabled(), true);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a capture that ends by itself says so, then what Candela took back for it', async () => {
    const fake = pretend();
    const { page, context, problems, calls } = await h.page({ width: 1440, height: 900, api: fake.api });
    await page.goto(`${h.url}/#/capture`);
    const row = page.locator('.cap-dev', { hasText: 'UNI HUB' });
    await row.locator('input[type=checkbox]').check();
    await page.locator('button', { hasText: 'Start capture' }).click();
    const after = page.locator('label', { hasText: 'Take it back after the capture' });
    await after.waitFor();
    // Unticked and ticked again while it runs: the service keeps the choice, for
    // a capture that ends by itself too.
    await after.locator('input').uncheck();
    await settled(() => fake.state.takeBack === false);
    await after.locator('input').check();
    await settled(() => fake.state.takeBack === true);
    assert.equal(await after.locator('input').isChecked(), true);
    assert.deepEqual(calls.filter((c) => c.path === '/api/capture/take_back_after').map((c) => c.body), [{ take_back: false }, { take_back: true }]);
    // The capture device goes away: it ends by itself, and what was handed back
    // for it is taken back a moment later.
    fake.state.capture = null;
    fake.state.last = { id: 'c0', by_itself: true, error: null, taking_back: true, taken_back: null, notes: null };
    await until(page, () => [...document.querySelectorAll('#toasts cd-toast .toast-msg')].some((t) => t.textContent === 'The capture ended by itself and was saved'));
    fake.state.handed = false;
    fake.state.last = { ...fake.state.last, taking_back: false, taken_back: [HUB, SCREEN], notes: ['L-Connect is still running: close it first, or both drive the device'] };
    await until(page, () => [...document.querySelectorAll('#toasts cd-toast .toast-msg')].some((t) => t.textContent === 'Candela took back UNI HUB and Hub screen'));
    await until(page, () => [...document.querySelectorAll('#toasts cd-toast .toast-msg')].some((t) => t.textContent === 'L-Connect is still running: close it first, or both drive the device.'));
    // The device list shows Candela driving it again; the Stop was never pressed.
    await until(page, () => !!document.querySelector('.cap-dev')?.textContent?.includes('Candela drives it'));
    assert.equal(calls.filter((c) => c.path === '/api/capture/stop').length, 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a dashboard window has nothing to hand back, and a screen’s page follows hand-backs made elsewhere', async () => {
    const fake = pretend();
    const screen = (/** @type {string} */ id, /** @type {string} */ name, /** @type {string} */ source) => ({
      id, name, source, enabled: true, device: null, device_off: false, experimental: false,
      info: { name, vendor: 'Lian Li', width: 480, height: 480 }, capabilities: {}, status: { state: 'running' },
      settings: { mode: 'clock' }, modes: ['clock'], default_mode: 'clock',
    });
    const LCD = 'lianli_hid_lcd:0416:7395:p';
    fake.state.lcds = [screen('window:1', 'Dashboard window', 'window'), screen(LCD, 'Pump screen', 'hid')];
    const { page, context, problems } = await h.page({ width: 1440, height: 900, api: fake.api });
    /** @type {import('playwright-core').WebSocketRoute | null} */
    let live = null;
    await page.routeWebSocket('**/api/live', (ws) => { live = ws; });
    const more = page.locator(MORE);
    const takeBtn = page.locator(TAKE);
    // A dashboard window: no Hand back, so no ⋯.
    await page.goto(`${h.url}/#/devices/${encodeURIComponent('window:1')}/about`);
    await page.locator('cd-page-header h1', { hasText: 'Dashboard window' }).waitFor();
    await page.locator('cd-devices-page cd-device-about').waitFor();
    assert.equal(await more.count(), 0);
    assert.equal(await takeBtn.count(), 0);
    // A screen of its own: Hand back, and when it is handed back elsewhere (the
    // capture page, another window), Take back, without reloading the page.
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(LCD)}/about`);
    await page.locator('cd-page-header h1', { hasText: 'Pump screen' }).waitFor();
    await more.waitFor();
    assert.deepEqual(await moreItems(page), ['Hand back']);
    await settled(() => live !== null);
    const status = (/** @type {string[]} */ ids) => JSON.stringify({ type: 'status', devices: [], screens_handed_back: ids });
    fake.state.screenHanded = true;
    /** @type {any} */ (live).send(status([LCD]));
    await until(page, stateIs, 'Handed back');
    assert.equal(await takeBtn.count(), 1);
    assert.equal(await more.count(), 0);
    fake.state.screenHanded = false;
    /** @type {any} */ (live).send(status([]));
    await until(page, stateIsNot, 'Handed back');
    assert.equal(await more.count(), 1);
    assert.equal(await takeBtn.count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

const KIT = { id: 'corsair_dram:piix4-0', name: 'DOMINATOR TITANIUM', kind: 'device' };

/**
 * A pretend service with a Corsair memory kit of two sticks: it hands it back
 * (always turns it off), takes it back (turns it on), and keeps what the kit does
 * while another program runs (`hand_to`) and each stick's "Lit by".
 */
function pretendKit() {
  const { api } = service();
  const state = {
    enabled: true,
    handed: /** @type {Record<string, any> | null} */ (null),
    handTo: /** @type {Record<string, any> | null} */ (null),
    lit: /** @type {Record<string, string>} */ ({ s19: 'Candela', s1b: 'Candela' }),
  };
  const stick = (/** @type {string} */ part, /** @type {string} */ slot) => ({
    key: `${part}_lit_by`, label: `${slot}: Lit by`, help: '', type: 'choice', options: ['Candela', 'Another program'],
    value: state.lit[part], default: 'Candela', group: 'use',
  });
  const device = () => ({
    id: KIT.id, name: KIT.name, enabled: state.enabled, source: 'smbus', paused: false, held: false,
    info: { id: KIT.id, name: KIT.name, vendor: 'Corsair', kind: 'memory', driver: 'corsair_dram' },
    zones: [], capabilities: {}, fan_channels: [],
    status: state.enabled && !state.handed ? { state: 'running', health: 'connected' } : { state: 'stopped', health: 'off' },
    handed_back: state.handed,
    options: [stick('s19', 'DIMM_A1'), stick('s1b', 'DIMM_A2')],
    hand_to: state.handTo, hand_to_apps: ['iCUE', 'SignalRGB'], left_to_app: [], setup: 'memory_slots',
  });
  const path = `/api/devices/${encodeURIComponent(KIT.id)}`;
  /** @type {Record<string, unknown>} */
  const known = {
    ...api,
    '/api/devices': () => [device()],
    '/api/layout': { devices: [] },
    '/api/effects': [],
    '/api/supported': { devices: [] },
    '/api/groups': [],
    '/api/profiles': { active: 'Default', selected: 'Default', profiles: ['Default'] },
    '/api/fans': { channels: [], sensors: [], presets: [] },
    '/api/lcds': [],
    [`GET ${path}/hand_back`]: { id: KIT.id, kind: 'device', name: KIT.name, together: [KIT], fans: [], notes: [], confirm: false, handed_back: null },
    [`POST ${path}/hand_back`]: (/** @type {{ body: any }} */ { body }) => {
      state.handed = { since: new Date().toISOString(), by: 'user', with: [] };
      if (body?.always) state.enabled = false;
      return { handed_back: state.handed, together: [KIT], fans: [], notes: [] };
    },
    [`POST ${path}/take_back`]: () => { state.handed = null; state.enabled = true; return { taken_back: [KIT], notes: [] }; },
    [`GET ${path}/setup`]: () => ({
      kind: 'memory_slots', value: { slots: 4, sticks: { s19: 1, s1b: 2 }, rotation: 0 },
      limits: {
        max_slots: 16, rotations: [0, 90, 180, 270],
        sticks: ['s19', 's1b'].map((id, i) => ({ id, name: `DIMM_A${i + 1}`, leds: state.lit[id] === 'Candela' ? 11 : 0, left: state.lit[id] !== 'Candela' })),
      },
    }),
    [`PUT ${path}/hand_to`]: (/** @type {{ body: any }} */ { body }) => {
      state.handTo = body?.app ? { app: body.app, ...(body.parts?.length ? { parts: body.parts } : {}) } : null;
      return device();
    },
    [`PATCH ${path}`]: (/** @type {{ body: any }} */ { body }) => {
      for (const [k, v] of Object.entries(body?.options || {})) state.lit[k.replace(/_lit_by$/, '')] = String(v);
      return device();
    },
  };
  const answers = new Proxy(known, {
    get: (t, k) => (typeof k !== 'string' || Object.hasOwn(t, k) ? t[/** @type {string} */ (k)] : k.startsWith('/api/') ? reply(404, { error: 'not here' }) : undefined),
  });
  return { api: answers, state };
}

describe('handing back always, and other lighting programs', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('handing back always turns it off, and Take back turns it on again', async () => {
    const fake = pretendKit();
    const { page, context, problems, calls } = await h.page({ width: 1440, height: 900, api: fake.api });
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(KIT.id)}`);
    await pick(page, 'Hand back');
    const dlg = page.locator('dialog[open]');
    await dlg.waitFor();
    const help = dlg.locator('[data-part="how-long-help"]');
    assert.equal(await help.textContent(), 'Not saved: it lasts until you take it back or Candela restarts.');
    await dlg.locator('label', { hasText: 'Always' }).click();
    assert.match(await help.textContent() || '', /^Saved: Candela turns it off, and what goes with it, so it stays with the other program after a restart\./);
    await dlg.locator('.dlg-foot button', { hasText: 'Hand back' }).click();
    await until(page, stateIs, 'Turned off');
    assert.deepEqual(calls.filter((c) => c.method === 'POST' && /_back$/.test(c.path)).map((c) => c.body), [{ confirm: false, always: true }]);
    assert.match(await page.locator('cd-devices-page [data-part="off"]').textContent() || '', /another program sends it\. Take it back to drive it again\.$/);
    // Turned off, its ⋯ offers Take back (beside the power switch), which turns it on again.
    await pick(page, 'Take back');
    await until(page, noBadge);
    assert.equal(fake.state.enabled, true);
    assert.deepEqual(await moreItems(page), ['Identify', 'Hand back', 'Reconnect', 'Rename']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a memory kit goes to iCUE while it runs, or only some of its sticks, or a stick always', async () => {
    const fake = pretendKit();
    const { page, context, problems, calls } = await h.page({ width: 1440, height: 900, api: fake.api });
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(KIT.id)}/settings`);
    // Its rows sit with the other light rows of the Settings tab.
    const card = page.locator('cd-device-settings .dv-group[data-part="light"]');
    await card.waitFor();
    const whole = card.locator('cd-setting-row[data-role="hand-to"]');
    // Kept by Candela: the select says so, no line under it.
    assert.equal(await whole.locator('select').inputValue(), 'keep');
    assert.doesNotMatch(await whole.textContent() || '', /While iCUE runs|keeps it/);
    const rows = card.locator('cd-setting-row[data-role="lit-by"]');
    assert.equal(await rows.count(), 2);
    assert.match(await rows.first().textContent() || '', /DIMM_A1/);
    // The whole kit to iCUE while it runs.
    await whole.locator('select').selectOption('app:iCUE');
    await until(page, () => /While iCUE runs, Candela hands it over/.test(document.querySelector('cd-setting-row[data-role="hand-to"]')?.textContent || ''));
    const puts = () => calls.filter((c) => c.method === 'PUT' && c.path.endsWith('/hand_to')).map((c) => c.body);
    assert.deepEqual(puts(), [{ app: 'iCUE', parts: [], confirm: false }]);
    // Then only the second stick, while iCUE runs: the kit itself stays.
    await whole.locator('select').selectOption('keep');
    await until(page, () => !/While iCUE runs/.test(document.querySelector('cd-setting-row[data-role="hand-to"]')?.textContent || ''));
    const second = card.locator('cd-setting-row[data-stick="s1b"]');
    await second.locator('select').selectOption('app:iCUE');
    await until(page, () => /Left to iCUE while it runs/.test(document.querySelector('cd-setting-row[data-stick="s1b"]')?.textContent || ''));
    assert.deepEqual(puts().at(-1), { app: 'iCUE', parts: ['s1b'], confirm: false });
    assert.match(await whole.textContent() || '', /While iCUE runs, the sticks set below go to it/);
    // The first stick left to another program always: its saved option.
    const first = card.locator('cd-setting-row[data-stick="s19"]');
    await first.locator('select').selectOption('Another program');
    await until(page, () => /Candela sends it nothing/.test(document.querySelector('cd-setting-row[data-stick="s19"]')?.textContent || ''));
    assert.deepEqual(calls.filter((c) => c.method === 'PATCH').map((c) => c.body), [{ options: { s19_lit_by: 'Another program' } }]);
    assert.deepEqual(fake.state.handTo, { app: 'iCUE', parts: ['s1b'] }, 'the other stick keeps its choice');
    // The second stick back to Candela: nothing is left to iCUE any more.
    await second.locator('select').selectOption('Candela');
    await until(page, () => !/Left to iCUE/.test(document.querySelector('cd-setting-row[data-stick="s1b"]')?.textContent || ''));
    assert.equal(await second.locator('select').inputValue(), 'Candela');
    assert.deepEqual(puts().at(-1), { app: null, parts: [], confirm: false });
    assert.equal(fake.state.handTo, null);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device handed to a program says so, and until when', async () => {
    const fake = pretendKit();
    fake.state.handed = { since: new Date().toISOString(), by: 'app', app: 'iCUE', with: [] };
    const { page, context, problems } = await h.page({ width: 1440, height: 900, api: fake.api });
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(KIT.id)}`);
    await until(page, stateIs, 'Handed back');
    assert.match(await page.locator('cd-devices-page [data-part="handed"]').textContent() || '', /^Handed to iCUE at \d{1,2}:\d\d(?: [AP]M)? while it runs\. Candela takes it back when iCUE closes\.$/);
    assert.equal(await page.locator(TAKE).count(), 1);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

describe('a stick left to another program', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('keeps its slot and zone in the memory slots, and says it is left', async () => {
    const fake = pretendKit();
    fake.state.lit.s1b = 'Another program';
    const { page, context, problems } = await h.page({ width: 1440, height: 900, api: fake.api });
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(KIT.id)}/layout`);
    const facts = page.locator('.mem-row [data-part="stick-facts"]');
    await facts.nth(1).waitFor();
    assert.deepEqual(await facts.allTextContents(), ['Zone 1 · 11 LEDs', 'Zone 2 · Left to another program']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('opened straight away, the slots have the board’s names once its drawing comes', async () => {
    const fake = pretendKit();
    const BOARD = 'asus:board';
    const devices = /** @type {() => any[]} */ (fake.api['/api/devices']);
    const board = { id: BOARD, name: 'Board', enabled: true, source: 'smbus', paused: false, held: false, info: { id: BOARD, name: 'Board', vendor: 'ASUS', kind: 'motherboard', driver: 'x' }, zones: [], capabilities: {}, fan_channels: [], options: [], status: { state: 'running', health: 'connected' } };
    fake.api['/api/devices'] = () => [...devices(), board];
    const slots = ['DIMM_A1', 'DIMM_A2', 'DIMM_B1', 'DIMM_B2'].map((name, i) => ({ kind: 'memory', name, rect_mm: [160 + i * 9.5, 14, 5.5, 134] }));
    fake.api[`/api/devices/${encodeURIComponent(BOARD)}/drawing`] = async () => {
      await new Promise((r) => setTimeout(r, 400));
      return { size_mm: [244, 305], exact: false, leds: [], zones: [], screen: null, slots, paths: [{ role: 'body', lod: 1, d: 'M0 0h244v305h-244Z' }] };
    };
    const { page, context, problems } = await h.page({ width: 1440, height: 900, api: fake.api });
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(KIT.id)}/layout`);
    const names = page.locator('.mem-slot-name');
    await names.nth(3).waitFor();
    await until(page, () => document.querySelector('.mem-slot-name')?.textContent === 'A1');
    assert.deepEqual(await names.allTextContents(), ['A1', 'A2', 'B1', 'B2']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
