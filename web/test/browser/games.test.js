// War Thunder's page (pages/games.js) in the whole website, with its overspeed
// warning (pages/wt-overspeed.js): the aircraft flown with its limits, how close
// it is and the Too fast badge; where the warning starts, saved as a setting;
// the red lights of the active profile, added to a profile from before the
// warning with one switch; an aircraft whose limits are unknown and the time
// between aircraft; nothing wider than the window at 390 px. The over-G
// warning beside it: the G the wings take, pulling and pushing, its amber lights
// and where it starts. And the page's "Lights when things happen": packs, rows,
// Undo, Try it, another profile, the steady looks of events with a state.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** War Thunder in `GET /api/games/catalog`, added. */
const CATALOG = {
  games: [{
    id: 'wt', name: 'War Thunder', source: 'builtin', module: 'war_thunder', module_installed: true, installed: true,
    enabled: true, needs_setup: false, process: 'aces.exe', steam_app: 236390, icon: null, cover: null, hero: null, logo: null,
  }],
};

const MIG21 = { type: 'mig-21_bis', name: 'MiG-21bis', ias_limit: 1360, mach_limit: 2.2 };

/**
 * War Thunder's entry of `GET /api/games` while `aircraft` is flown (null: none).
 * @param {any} aircraft @param {boolean} [on]  the overspeed state
 */
const entry = (aircraft, on = false) => ({
  id: 'wt', name: 'War Thunder', kind: 'builtin',
  status: {
    game: 'wt', running: true, in_match: true, detail: aircraft?.name ?? null,
    info: {
      aircraft,
      overspeed: { warning: 0.95, release: 0.92, on },
      limits: { aircraft: 1200, with_load: 1180, game_version: '2.63.0.5', date: '2026-12-15', file: '/home/u/.config/candela/war-thunder-limits.json' },
    },
  },
  signals: [
    { name: 'wt.overspeed_margin', description: 'How close your aircraft is to its nearer speed limit', unit: '', range: [0, 1] },
    { name: 'wt.overspeed', description: '1 while your aircraft flies too fast for its airframe', unit: '', range: [0, 1] },
  ],
  events: [{ name: 'wt.overspeed', description: 'Your aircraft is close to the speed that tears its wings off' }],
  values: { 'wt.overspeed': on ? 1 : 0, 'wt.overspeed_margin': aircraft?.margin ?? 0 },
  diagnostics: { log: [], last_error: null },
});

/**
 * The service: War Thunder's entry as `state.game` says, its settings, and the
 * active profile's overspeed reactions; what the page sent in `patches` and `puts`.
 * @param {any} game
 */
function service(game) {
  const state = { game, warning: 0.95, reaction: { profile: 'Default', event: 'wt.overspeed', reactions: 0, enabled: 0 } };
  /** @type {any[]} */
  const patches = [];
  /** @type {any[]} */
  const puts = [];
  const api = pretend({
    '/api/games/catalog': CATALOG,
    '/api/games': () => ({ games: [state.game], recent_events: [] }),
    '/api/settings': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PATCH') {
        patches.push(body);
        state.warning = body.games.war_thunder.overspeed_warning;
        return { ok: true };
      }
      return { games: { war_thunder: { enabled: true, url: 'http://127.0.0.1:8111', player_name: 'Kampfwurst', overspeed_warning: state.warning } } };
    },
    '/api/games/wt/overspeed-warning': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PUT') {
        puts.push(body);
        state.reaction = { ...state.reaction, reactions: Math.max(1, state.reaction.reactions), enabled: body.enabled ? 1 : 0 };
      }
      return state.reaction;
    },
  });
  return { api, state, patches, puts };
}

/** Opens War Thunder's page and waits for its overspeed warning. @param {import('playwright-core').Page} page @param {string} base */
async function open(page, base) {
  await page.goto(`${base}/#/games/wt`);
  await shows(page, 'games');
  await page.waitForSelector('.os-panel .os-aircraft', { timeout: 8000 });
}

/** Waits (here, not in the page) until `fn` is true. @param {() => boolean} fn @param {string} what */
async function soon(fn, what, timeout = 6000) {
  const t0 = Date.now();
  while (!fn() && Date.now() - t0 < timeout) await new Promise((ok) => setTimeout(ok, 50));
  assert.ok(fn(), what);
}

describe('War Thunder’s overspeed warning', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('a MiG-21 diving too fast: its limits, how close, Too fast; the margin and the red lights are set here', async () => {
    const { api, patches, puts } = service(entry({ ...MIG21, ias: 1310, mach: 1.15, margin: 1310 / 1360 }, true));
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    const panel = page.locator('.os-panel');
    await until(page, () => document.querySelector('.os-panel .os-aircraft')?.textContent === 'MiG-21bis: 1,360 km/h IAS, Mach 2.2');
    assert.equal(await panel.locator('.os-state').innerText(), 'Too fast');
    const meter = panel.getByRole('meter', { name: 'How close to the speed limit' });
    assert.equal(await meter.getAttribute('aria-valuenow'), '96');
    assert.ok(await meter.evaluate((el) => el.classList.contains('on')), 'the bar is red');
    assert.equal(await panel.locator('.os-speeds').innerText(), '1,310 km/h IAS: 96 % of its airspeed limit (Mach 1.15: 52 %)');
    assert.equal(await panel.locator('.os-source').innerText(), 'Limits of 1,200 aircraft from /home/u/.config/candela/war-thunder-limits.json (War Thunder 2.63.0.5, 2026-12-15).');

    // The profile has no red lights yet: one switch adds them.
    const lights = panel.getByRole('switch', { name: 'Red lights while it lasts' });
    await until(page, () => /Not set up in the profile “Default”/.test(document.querySelector('.os-panel')?.textContent || ''));
    assert.equal(await lights.isChecked(), false);
    await lights.click();
    await soon(() => puts.length === 1, 'the switch asks the service');
    assert.deepEqual(puts[0], { enabled: true });
    await until(page, () => /On in the profile “Default”/.test(document.querySelector('.os-panel')?.textContent || ''));
    assert.equal(await lights.isChecked(), true);

    // Where it starts: 90 %.
    const field = panel.getByRole('spinbutton', { name: 'Warn from in percent' });
    assert.equal(await field.inputValue(), '95');
    await field.fill('90');
    await field.press('Enter');
    await soon(() => patches.length === 1, 'the setting is saved');
    assert.deepEqual(patches[0], { games: { war_thunder: { overspeed_warning: 0.9 } } });
    assert.match(await panel.innerText(), /Starts at 90 % of the nearer limit, ends below 87 %\./);
    const mark = await panel.locator('.os-mark').evaluate((el) => /** @type {HTMLElement} */ (el).style.left);
    assert.equal(mark, '90%', 'the mark on the bar moves with it');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('high up the Mach limit is the nearer; limits unknown: no warning; between aircraft: nothing', async () => {
    const { api, state } = service(entry({ ...MIG21, ias: 1090, mach: 2.12, margin: 2.12 / 2.2 }, true));
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    await liveService(page);
    await open(page, h.url);
    await until(page, () => document.querySelector('.os-panel .os-speeds')?.textContent === 'Mach 2.12: 96 % of its Mach limit (1,090 km/h IAS: 80 %)');

    state.game = entry({ type: 'xp-99_prototype', ias: 900, mach: 0.8 });
    await until(page, () => document.querySelector('.os-panel .os-aircraft')?.textContent === 'xp-99_prototype', undefined, 6000);
    const panel = page.locator('.os-panel');
    assert.match(await panel.innerText(), /Limits unknown for this aircraft: no warning\./);
    assert.equal(await panel.locator('.os-live').isHidden(), true, 'no bar without limits');
    assert.equal(await panel.locator('.os-state').innerText(), '');

    state.game = entry({ type: 'f_14b', name: 'F-14B', sweep: [[1000, 0.96], [1350, 2], [1500, 2.4]] });
    await until(page, () => document.querySelector('.os-panel .os-aircraft')?.textContent === 'F-14B: 1,000 to 1,500 km/h IAS, Mach 0.96 to 2.4 by wing sweep', undefined, 6000);
    assert.match(await panel.innerText(), /Swing wings: the game doesn’t tell how they are swept/);

    state.game = entry(null);
    await until(page, () => document.querySelector('.os-panel .os-aircraft')?.textContent === 'Not flying an aircraft right now.', undefined, 6000);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('without a table of aircraft limits there are no warnings; one put there later brings them', async () => {
    const none = entry({ type: 'mig-21_bis', ias: 1310, mach: 1.15 });
    none.status.info.limits = { ...none.status.info.limits, aircraft: 0, game_version: '', date: '' };
    none.signals = [];
    none.events = [{ name: 'wt.kill', description: 'You destroyed an enemy (needs player_name)' }];
    const { api, state } = service(none);
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    await liveService(page);
    await page.goto(`${h.url}/#/games/wt`);
    await shows(page, 'games');
    await page.waitForSelector('cd-game-reactions', { timeout: 8000 });
    assert.equal(await page.locator('.os-panel, .og-panel').count(), 0);
    state.game = entry({ ...MIG21, ias: 900, mach: 0.8, margin: 900 / 1360 });
    await page.waitForSelector('.os-panel .os-aircraft', { timeout: 8000 });
    assert.equal(await page.locator('.og-panel').count(), 1);
    // One without wing loads is enough for the speed warning only.
    const speed = entry({ ...MIG21, ias: 900, mach: 0.8, margin: 900 / 1360 });
    speed.status.info.limits = { ...speed.status.info.limits, with_load: 0 };
    state.game = speed;
    await page.waitForSelector('.og-panel', { state: 'detached', timeout: 8000 });
    assert.equal(await page.locator('.os-panel').count(), 1);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('390 px: the warning fits the window', async () => {
    const { api } = service(entry({ ...MIG21, ias: 1310, mach: 1.15, margin: 1310 / 1360 }, true));
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'light', api, touch: true });
    await liveService(page);
    await open(page, h.url);
    await until(page, () => document.querySelector('.os-panel .os-state')?.textContent === 'Too fast');
    const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    assert.equal(over, 0, 'no page wider than the window');
    const outside = await page.evaluate(() => [...document.querySelectorAll('.os-panel *')].filter((el) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.right > innerWidth + 1;
    }).map((el) => el.tagName.toLowerCase() + (typeof el.className === 'string' && el.className ? `.${el.className.split(' ')[0]}` : '')).slice(0, 5));
    assert.deepEqual(outside, []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

/* ─── The over-G warning: the G the wings take, by aircraft and fuel ─── */

/**
 * War Thunder's entry while a MiG-21bis pulls `g` with its limits `[push, pull]`
 * (the service's `g`, `g_limit` and `g_margin`), over-G `on` or not.
 * @param {number} g @param {boolean} on
 */
function pulling(g, on) {
  const limit = [-7.4, 13.1];
  const margin = g >= 0 ? g / limit[1] : g / limit[0];
  const e = entry({ ...MIG21, ias: 880, mach: 0.96, margin: 880 / 1360, g, g_limit: limit, g_margin: margin });
  e.status.info = { ...e.status.info, overg: { warning: 0.9, release: 0.87, on }, limits: { ...e.status.info.limits, with_load: 1180 } };
  e.signals.push({ name: 'wt.overg', description: '1 while your aircraft pulls too many G for its wings', unit: '', range: [0, 1] });
  e.events.push({ name: 'wt.overg', description: 'Your aircraft pulls too many G for its wings' });
  return e;
}

/**
 * The service for the over-G warning: War Thunder's entry as `state.game` says,
 * its setting `overg_warning`, the active profile's over-G reactions.
 * @param {any} game
 */
function overgService(game) {
  const state = { game, warning: 0.9, reaction: { profile: 'Default', event: 'wt.overg', reactions: 0, enabled: 0 } };
  /** @type {any[]} */
  const patches = [];
  /** @type {any[]} */
  const puts = [];
  const api = pretend({
    '/api/games/catalog': CATALOG,
    '/api/games': () => ({ games: [state.game], recent_events: [] }),
    '/api/settings': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PATCH') {
        patches.push(body);
        state.warning = body.games.war_thunder.overg_warning ?? state.warning;
        return { ok: true };
      }
      return { games: { war_thunder: { enabled: true, url: 'http://127.0.0.1:8111', player_name: 'Kampfwurst', overspeed_warning: 0.95, overg_warning: state.warning } } };
    },
    '/api/games/wt/overspeed-warning': { profile: 'Default', event: 'wt.overspeed', reactions: 1, enabled: 1 },
    '/api/games/wt/overg-warning': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PUT') {
        puts.push(body);
        state.reaction = { ...state.reaction, reactions: Math.max(1, state.reaction.reactions), enabled: body.enabled ? 1 : 0 };
      }
      return state.reaction;
    },
  });
  return { api, state, patches, puts };
}

describe('War Thunder’s over-G warning', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('a MiG-21 pulling 11.9 G: what its wings take, how close, Too many G; the amber lights and the margin are set here', async () => {
    const { api, state, patches, puts } = overgService(pulling(11.9, true));
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await page.goto(`${h.url}/#/games/wt`);
    await shows(page, 'games');
    await page.waitForSelector('.og-panel .os-aircraft', { timeout: 8000 });
    const panel = page.locator('.og-panel');
    await until(page, () => document.querySelector('.og-panel .os-aircraft')?.textContent === 'MiG-21bis: -7.4 G to 13.1 G with the fuel left');
    assert.equal(await panel.locator('.os-state').innerText(), 'Too many G');
    const meter = panel.getByRole('meter', { name: 'How close to what the wings take' });
    assert.equal(await meter.getAttribute('aria-valuenow'), '91');
    assert.ok(await meter.evaluate((el) => el.classList.contains('on')), 'the bar is on');
    assert.equal(await panel.locator('.os-speeds').innerText(), '11.9 G: 91 % of the 13.1 G its wings take pulling');
    assert.equal(await panel.locator('.os-source').innerText(), 'G limits of 1,180 aircraft from /home/u/.config/candela/war-thunder-limits.json (War Thunder 2.63.0.5, 2026-12-15).');
    // The overspeed warning is its own panel: within its limits.
    assert.equal(await page.locator('.os-panel .os-state').innerText(), 'Within its limits');

    // Pushing: the negative limit.
    state.game = pulling(-6.8, true);
    await until(page, () => document.querySelector('.og-panel .os-speeds')?.textContent === '-6.8 G: 92 % of the -7.4 G its wings take pushing', undefined, 6000);

    // The amber lights: one switch adds them to the profile.
    const lights = panel.getByRole('switch', { name: 'Amber lights while it lasts' });
    await until(page, () => /Not set up in the profile “Default”/.test(document.querySelector('.og-panel')?.textContent || ''));
    await lights.click();
    await soon(() => puts.length === 1, 'the switch asks the service');
    assert.deepEqual(puts[0], { enabled: true });
    await until(page, () => /On in the profile “Default”/.test(document.querySelector('.og-panel')?.textContent || ''));

    // Where it starts: 80 %, saved as its own setting.
    const field = panel.getByRole('spinbutton', { name: 'Warn from in percent' });
    assert.equal(await field.inputValue(), '90');
    await field.fill('80');
    await field.press('Enter');
    await soon(() => patches.length === 1, 'the setting is saved');
    assert.deepEqual(patches[0], { games: { war_thunder: { overg_warning: 0.8 } } });
    assert.match(await panel.innerText(), /Starts at 80 % of what the wings take, ends below 77 %\./);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

/* ─── Lights when things happen: the reactions to a game's events ─── */

/** War Thunder's events, as the service lists them. */
const WT_EVENTS = [
  ['kill', 'You destroyed an enemy (needs player_name)'], ['hit', 'You damaged or set fire to an enemy (needs player_name)'],
  ['hit_taken', 'You were hit; the value is 0.5, or 1 for severe damage (needs player_name)'], ['fire', 'You were set on fire (needs player_name)'],
  ['destroyed', 'You were destroyed, shot down or crashed (needs player_name)'], ['achievement', 'You earned an award; the text is its name (needs player_name)'],
  ['crew_lost', 'Tank crew members were knocked out; the value is how many'], ['low_fuel', 'Fuel dropped below 10%'],
  ['mission_success', 'The mission was won'], ['mission_fail', 'The mission was lost'], ['match_start', 'A battle was loaded'],
  ['match_end', 'Back in the hangar'], ['overspeed', 'Your aircraft flies too fast for its airframe (near its airspeed or Mach limit)'],
].map(([n, description]) => ({ name: `wt.${n}`, description }));

/** The service's War Thunder reactions (crates/candela-core/src/scene.rs), as a profile has them once War Thunder is added. */
const WT_DEFAULTS = [
  { enabled: true, event: 'wt.kill', effect: { type: 'ripple', color: '#ffbe00', duration_ms: 1600, width: 0.15, origin: null }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.hit', effect: { type: 'flash', color: '#ffe18c', duration_ms: 700 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.hit_taken', effect: { type: 'flash', color: '#ff0000', duration_ms: 900 }, devices: null, scale_by_value: true },
  { enabled: true, event: 'wt.fire', effect: { type: 'pulse', color: '#ff4600', count: 2, period_ms: 700 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.crew_lost', effect: { type: 'flash', color: '#ff2800', duration_ms: 1000 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.destroyed', effect: { type: 'pulse', color: '#ff0000', count: 3, period_ms: 800 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.mission_success', effect: { type: 'sweep', color: '#00ff50', duration_ms: 2000, angle: 0, width: 0.25 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.mission_fail', effect: { type: 'sweep', color: '#ff0000', duration_ms: 2000, angle: 180, width: 0.25 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.overspeed', effect: { type: 'flash', color: '#ff0000', duration_ms: 600 }, devices: null, scale_by_value: false, hold: 'wt.overspeed' },
];
/** A reaction of the user's own, which no pack touches. */
const MINE = { enabled: true, event: 'gpu.hot', effect: { type: 'flash', color: '#ff00ff', duration_ms: 500 }, devices: null, scale_by_value: false };

/**
 * War Thunder added, not running, with its events; two profiles, Default running
 * with the service's reactions and one of the user's own, Gaming with none.
 * What the page saved is in `puts` (by profile) and the events it sent in `sent`.
 */
function reactionsService() {
  /** @type {Record<string, any>} */
  const scenes = { Default: { layers: [], reactions: [MINE, ...WT_DEFAULTS], devices: {} }, Gaming: { layers: [], reactions: [], devices: {} } };
  /** @type {{ profile: string, body: any }[]} */
  const puts = [];
  /** @type {any[]} */
  const sent = [];
  const game = { ...entry(null), status: { game: 'wt', running: false, in_match: false, detail: null, info: null }, events: WT_EVENTS, values: {} };
  const profile = (/** @type {string} */ name) => (/** @type {{ method: string, body: any }} */ { method, body }) => {
    if (method === 'PUT') { puts.push({ profile: name, body }); scenes[name] = body; return { ok: true }; }
    return scenes[name];
  };
  const api = pretend({
    '/api/games/catalog': CATALOG,
    '/api/games': () => ({ games: [game], recent_events: [] }),
    '/api/profiles': { active: 'Default', selected: 'Default', profiles: ['Default', 'Gaming'] },
    '/api/profiles/Default': profile('Default'),
    '/api/profiles/Gaming': profile('Gaming'),
    '/api/events': (/** @type {{ body: any }} */ { body }) => { sent.push(body); return { queued: true }; },
    '/api/settings': { games: { war_thunder: { enabled: true, player_name: 'Kampfwurst', overspeed_warning: 0.95 } } },
    '/api/games/wt/overspeed-warning': { profile: 'Default', event: 'wt.overspeed', reactions: 1, enabled: 1 },
  });
  return { api, scenes, puts, sent };
}

/** The pack whose card is chosen, or '' for none. @param {import('playwright-core').Page} page */
const chosenPack = (page) => page.evaluate(() => /** @type {HTMLElement | null} */ (document.querySelector('.grx-pack.on'))?.dataset.pack || '');

/**
 * Opens a game's rows of events: they start folded while a pack is chosen.
 * @param {import('playwright-core').Page} page
 */
async function unfold(page) {
  const fold = page.locator('details.grx-fold');
  await fold.waitFor({ state: 'attached', timeout: 8000 });
  if (!await fold.evaluate((d) => /** @type {HTMLDetailsElement} */ (d).open)) await fold.locator('summary').click();
}

describe('Lights when things happen, on a game’s page', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('the profile’s reactions as a pack and a row per event; a pack with Undo; a row’s switch, look, Try it and link', async () => {
    const { api, puts, sent } = reactionsService();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await page.goto(`${h.url}/#/games/wt`);
    await shows(page, 'games');
    // With a pack on, the rows wait folded under their count; opened, they stay open.
    const fold = page.locator('details.grx-fold');
    await fold.waitFor({ state: 'attached', timeout: 8000 });
    assert.equal(await fold.evaluate((d) => /** @type {HTMLDetailsElement} */ (d).open), false);
    assert.equal(await fold.locator('summary').innerText(), '13 events');
    await unfold(page);
    await page.waitForFunction(() => localStorage.getItem('candela.gameEvents') === '{"wt":true}', null, { timeout: 4000 });
    await page.waitForSelector('.grx-row[data-event="wt.kill"]', { timeout: 8000 });
    const section = page.getByRole('region', { name: 'Lights when things happen' });
    assert.equal(await chosenPack(page), 'recommended', 'the service’s defaults are Recommended');
    assert.equal(await section.getByRole('radio', { name: /^Recommended/ }).isChecked(), true);
    assert.equal(await section.getByRole('combobox', { name: 'The profile whose reactions these are' }).inputValue(), 'Default');
    // Every event as a row: in plain words, those without a reaction saying so.
    assert.equal(await page.locator('.grx-row').count(), 13);
    const award = page.locator('.grx-row[data-event="wt.achievement"]');
    assert.match(await award.innerText(), /You earned an award\s+Nothing happens/);
    assert.equal(await award.getByRole('switch').isChecked(), false);
    assert.equal(await page.locator('.grx-row[data-event="wt.overspeed"] .grx-title').innerText(), 'Your aircraft flies too fast for its airframe');
    assert.equal(await page.getByRole('combobox', { name: 'Look for: You destroyed an enemy' }).inputValue(), 'gold_ring');

    // Intense: one change to the running profile, the user's own reaction left alone, and Undo.
    await section.getByText('Intense', { exact: true }).click();
    await soon(() => puts.length === 1, 'the pack is saved');
    assert.equal(puts[0].profile, 'Default');
    assert.deepEqual(puts[0].body.reactions[0], MINE);
    assert.equal(puts[0].body.reactions.filter((/** @type {any} */ r) => r.event.startsWith('wt.') && r.enabled !== false).length, 12);
    assert.equal(await chosenPack(page), 'intense');
    await page.getByRole('button', { name: 'Undo' }).click();
    await soon(() => puts.length === 2, 'Undo saves');
    assert.deepEqual(puts[1].body.reactions, [MINE, ...WT_DEFAULTS]);
    await until(page, () => document.querySelector('.grx-pack.on')?.getAttribute('data-pack') === 'recommended');

    // A row: off, then another look; the game's reactions are then the user's own mix.
    await page.getByRole('switch', { name: 'React to: You were hit' }).click();
    await soon(() => puts.length === 3, 'the switch saves');
    assert.equal(puts[2].body.reactions.find((/** @type {any} */ r) => r.event === 'wt.hit_taken').enabled, false);
    await until(page, () => !document.querySelector('.grx-pack.on') && !!document.querySelector('.grx-mix'));
    await page.getByRole('combobox', { name: 'Look for: You destroyed an enemy' }).selectOption('big_gold_ring');
    await soon(() => puts.length === 4, 'the look saves');
    assert.deepEqual(puts[3].body.reactions.find((/** @type {any} */ r) => r.event === 'wt.kill').effect, { type: 'ripple', color: '#ffbe00', duration_ms: 1400, width: 0.3, origin: null });

    // Try it sends the event; the link opens it in Lighting.
    await page.getByRole('button', { name: 'Try it: You destroyed an enemy' }).click();
    await soon(() => sent.length === 1, 'the test event is sent');
    assert.deepEqual(sent[0], { name: 'wt.kill', value: 1, text: 'Test from the website' });
    assert.equal(await page.getByRole('link', { name: 'Fine-tune in Lighting: You destroyed an enemy' }).getAttribute('href'), '#/lighting/reaction/wt.kill');
    assert.equal(await award.getByRole('link', { name: /^Fine-tune/ }).count(), 0, 'nothing to fine-tune without a reaction');
    // Its lights can still be made in the animation editor, from the game's look.
    assert.equal(await award.getByRole('link', { name: /^Edit the lights for/ }).getAttribute('href'), '#/games/wt/event/wt.achievement');

    // Another profile: its reactions, saved there; Try it waits for it to run.
    await section.getByRole('combobox', { name: 'The profile whose reactions these are' }).selectOption('Gaming');
    await until(page, () => /Gaming doesn’t run now/.test(document.querySelector('.grx')?.textContent || ''));
    assert.equal(await chosenPack(page), 'off');
    assert.equal(await page.getByRole('button', { name: 'Try it: You destroyed an enemy' }).isDisabled(), true);
    await section.getByText('Subtle', { exact: true }).click();
    await soon(() => puts.length === 5, 'the pack is saved into Gaming');
    assert.equal(puts[4].profile, 'Gaming');
    assert.deepEqual(puts[4].body.reactions.map((/** @type {any} */ r) => r.event), ['wt.kill', 'wt.destroyed', 'wt.mission_success', 'wt.mission_fail', 'wt.overspeed']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('events with a state: over-G steady amber in Recommended, the steady looks offered, a look that lasts saved held', async () => {
    const states = new Set(['low_fuel', 'mission_success', 'mission_fail', 'match_start', 'match_end', 'overspeed', 'overg']);
    const events = [...WT_EVENTS, { name: 'wt.overg', description: 'Your aircraft pulls too many G for its wings (near what they take, pulling or pushing)' }]
      .map((e) => (states.has(e.name.slice(3)) ? { ...e, state: e.name } : e));
    const overg = { enabled: true, event: 'wt.overg', effect: { type: 'solid', color: '#ffb000', duration_ms: 1000, fade_ms: 150 }, devices: null, scale_by_value: false, hold: 'wt.overg' };
    const { api, scenes, puts } = reactionsService();
    scenes.Default = { ...scenes.Default, reactions: [MINE, ...WT_DEFAULTS, overg] };
    const withStates = pretend({
      ...api,
      '/api/games': () => ({ games: [{ ...entry(null), status: { game: 'wt', running: false, in_match: false, detail: null, info: null }, events, values: {} }], recent_events: [] }),
      '/api/games/wt/overg-warning': { profile: 'Default', event: 'wt.overg', reactions: 1, enabled: 1 },
    });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api: withStates });
    await liveService(page);
    await page.goto(`${h.url}/#/games/wt`);
    await shows(page, 'games');
    await unfold(page);
    await page.waitForSelector('.grx-row[data-event="wt.overg"]', { timeout: 8000 });
    assert.equal(await chosenPack(page), 'recommended', 'the service’s defaults, over-G included, are Recommended');
    const row = page.locator('.grx-row[data-event="wt.overg"]');
    assert.match(await row.innerText(), /Your aircraft pulls too many G for its wings\s+Stays lit as long as it lasts/);
    const look = page.getByRole('combobox', { name: 'Look for: Your aircraft pulls too many G for its wings' });
    assert.equal(await look.inputValue(), 'amber_steady');
    const offered = await look.evaluate((el) => [.../** @type {any} */ (el).options].map((o) => o.label));
    assert.deepEqual(offered, ['Amber while it lasts', 'Amber pulses while it lasts', 'Faint amber while it lasts', 'Red while it lasts, steady', 'White flash']);
    // A moment is never offered a look that lasts; an event with a state is.
    const kill = await page.getByRole('combobox', { name: 'Look for: You destroyed an enemy' }).evaluate((el) => [.../** @type {any} */ (el).options].map((o) => o.label));
    assert.ok(kill.every((/** @type {string} */ l) => !/while it lasts/.test(l)), kill.join(', '));
    const end = await page.getByRole('combobox', { name: 'Look for: Back in the hangar' }).evaluate((el) => [.../** @type {any} */ (el).options].map((o) => o.label));
    assert.equal(end[0], 'White flash', 'an event no pack lights starts with the plain flash');
    assert.ok(end.includes('Amber while it lasts'));

    await look.selectOption('soft_amber_steady');
    await soon(() => puts.length === 1, 'the look saves');
    assert.deepEqual(puts[0].body.reactions.find((/** @type {any} */ r) => r.event === 'wt.overg'),
      { ...overg, effect: { type: 'solid', color: '#a67300', duration_ms: 1000, fade_ms: 300 } });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a game with tints (Minecraft): one row switches them; Off turns them off too, a pack brings them back, Undo as they were', async () => {
    const { api, scenes, puts } = reactionsService();
    const tint = (/** @type {string} */ name, /** @type {string} */ signal, enabled = true) => ({ name: `Minecraft: ${name}`, enabled, effect: { type: 'solid', color: '#b41e00' }, blend: 'normal', opacity: { signal: `minecraft.${signal}`, output: [0, 0.6] } });
    const flash = { enabled: true, event: 'minecraft.damage', effect: { type: 'flash', color: '#ff0000', duration_ms: 900 }, devices: null, scale_by_value: true };
    const rainbow = { name: 'Rainbow', enabled: true, effect: { type: 'rainbow_wave' }, blend: 'normal', opacity: 1 };
    scenes.Default = { ...scenes.Default, layers: [rainbow, tint('Nether', 'nether'), tint('The End', 'end', false)], reactions: [MINE, flash] };
    const mc = pretend({
      ...api,
      '/api/games/catalog': { games: [{ id: 'minecraft', name: 'Minecraft', source: 'adapter', installed: false, enabled: true, process: null, icon: null, cover: null }] },
      '/api/games': { games: [{ id: 'minecraft', name: 'Minecraft', kind: 'http_push', status: { running: false }, signals: [], events: [{ name: 'minecraft.damage', description: 'You were hurt; the value is the hearts lost' }], values: {}, diagnostics: { log: [], last_error: null } }], recent_events: [] },
      '/api/adapters': { enabled: true, adapters: [] },
      '/api/adapters/templates': { templates: [] },
    });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api: mc });
    await liveService(page);
    await page.goto(`${h.url}/#/games/minecraft`);
    await shows(page, 'games');
    await unfold(page);
    const row = page.locator('.grx-row[data-part="tints"]');
    await row.waitFor({ timeout: 8000 });
    assert.match(await row.innerText(), /^Colours while something lasts\s+Nether · The End$/);
    assert.equal(await chosenPack(page), 'recommended');
    const enabled = (/** @type {number} */ n) => puts[n].body.layers.map((/** @type {any} */ l) => l.enabled);
    const section = page.getByRole('region', { name: 'Lights when things happen' });
    await section.getByText('Off', { exact: true }).click();
    await soon(() => puts.length === 1, 'Off is saved');
    assert.deepEqual(enabled(0), [true, false, false], 'the game’s tints go, the profile’s own layer stays');
    assert.equal(puts[0].body.reactions[1].enabled, false);
    assert.equal(await chosenPack(page), 'off');
    await page.getByRole('button', { name: 'Undo' }).click();
    await soon(() => puts.length === 2, 'Undo saves');
    assert.deepEqual(enabled(1), [true, true, false], 'the one that was off stays off');
    // The switch alone: the reactions stay.
    await row.getByRole('switch', { name: 'Colours while something lasts' }).click();
    await soon(() => puts.length === 3, 'the switch saves');
    assert.deepEqual(enabled(2), [true, false, false]);
    assert.equal(await chosenPack(page), 'recommended');
    // From Off, a pack brings the tints back.
    await section.getByText('Off', { exact: true }).click();
    await soon(() => puts.length === 4, 'Off is saved');
    await section.getByText('Recommended', { exact: true }).click();
    await soon(() => puts.length === 5, 'the pack is saved');
    assert.deepEqual(enabled(4), [true, true, true]);
    assert.equal(puts[4].body.reactions[1].enabled, true);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the page of a game no store lists, not added: on this PC while its program runs, else not found', async () => {
    const wt = { id: 'wt', name: 'War Thunder', source: 'module', module: 'war_thunder', installed: false, enabled: false, process: 'aces.exe', icon: null, cover: null };
    for (const [running, says] of /** @type {const} */ ([[['explorer.exe', 'aces.exe'], 'On this PC · Module'], [['explorer.exe'], 'Not found on this PC · Module']])) {
      const api = pretend({
        '/api/games/catalog': { games: [wt] },
        '/api/games': { games: [], recent_events: [] },
        '/api/modules': { modules: [{ id: 'war_thunder', about: 'What happens in War Thunder.' }] },
        '/api/programs': { front: null, running, games: [] },
      });
      const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
      await liveService(page);
      await page.goto(`${h.url}/#/games/wt`);
      await shows(page, 'games');
      const chip = page.locator('[data-part="game-chip"]');
      await chip.waitFor({ timeout: 8000 });
      assert.equal(await chip.locator('.ghero-mini-text').innerText(), says);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('a switch changes only its reaction: a layer, a device’s own effects and a reaction made meanwhile on the phone stay', async () => {
    const { api, scenes, puts } = reactionsService();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/games/wt`);
    await shows(page, 'games');
    await unfold(page);
    await page.waitForSelector('.grx-row[data-event="wt.kill"]', { timeout: 8000 });
    // On the phone, while this page is open.
    const phone = { enabled: true, event: 'wt.achievement', effect: { type: 'flash', color: '#00aaff', duration_ms: 500 }, devices: null, scale_by_value: false };
    scenes.Default = {
      layers: [{ name: 'Made on the phone', effect: { type: 'solid', color: '#00aaff' } }],
      reactions: [...scenes.Default.reactions, phone],
      devices: { 'virtual:hub': { layers: [{ name: 'Hub', effect: { type: 'solid', color: '#ff2200' } }] } },
    };
    await page.getByRole('switch', { name: 'React to: You were hit' }).click();
    await soon(() => puts.length === 1, 'the switch saves');
    const saved = puts[0].body;
    assert.deepEqual(saved.layers.map((/** @type {any} */ l) => l.name), ['Made on the phone']);
    assert.deepEqual(Object.keys(saved.devices), ['virtual:hub']);
    assert.deepEqual(saved.reactions.at(-1), phone);
    assert.equal(saved.reactions.find((/** @type {any} */ r) => r.event === 'wt.hit_taken').enabled, false);
    assert.equal(saved.reactions.filter((/** @type {any} */ r) => r.enabled !== false).length, WT_DEFAULTS.length + 1);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a data source whose id Candela has taken since: its page says why, and Edit saves it under another', async () => {
    const definition = { id: 'battery', name: 'Wheel', type: 'http_push', enabled: true, signals: [], events: [] };
    /** @type {any[]} */
    const sent = [];
    const error = '`id`: `battery` is reserved: battery levels use names that start with `battery.`; change `id` in the file to another name, such as `my_battery`';
    const wheel = (/** @type {string} */ id) => ({ id, name: 'Wheel', source: 'adapter', installed: false, enabled: true, process: null, icon: null, cover: null });
    const api = pretend({
      '/api/games/catalog': () => ({ games: [wheel(sent.some((s) => s.method === 'PUT') ? 'my_battery' : 'battery')] }),
      '/api/games': { games: [], recent_events: [] },
      '/api/adapters': { enabled: true, adapters: [{ id: 'battery', name: 'Wheel', kind: 'http_push', builtin: false, enabled: true, file: '/home/u/adapters/battery.json', error }] },
      '/api/adapters/templates': { templates: [] },
      '/api/adapters/battery': (/** @type {{ method: string }} */ { method }) => {
        if (method !== 'GET') sent.push({ method, id: 'battery' });
        return { id: 'battery', file: '/home/u/adapters/battery.json', definition, error };
      },
      '/api/adapters/my_battery': (/** @type {{ method: string, body: any }} */ { method, body }) => { sent.push({ method, id: 'my_battery', body }); return { ok: true }; },
    });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    await liveService(page);
    await page.goto(`${h.url}/#/games/battery`);
    await shows(page, 'games');
    await page.getByText('`battery` is reserved').waitFor({ timeout: 8000 });
    await page.getByRole('button', { name: 'Edit data source' }).click();
    const id = page.getByRole('textbox', { name: 'Id' });
    await id.waitFor({ timeout: 8000 });
    assert.equal(await id.inputValue(), 'my_battery');
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    await page.waitForURL(/#\/games\/my_battery$/, { timeout: 8000 });
    assert.deepEqual(sent.map((s) => `${s.method} ${s.id}`), ['PUT my_battery', 'DELETE battery'], 'the old file goes once the new one is there');
    assert.deepEqual(sent[0].body, { ...definition, id: 'my_battery' });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('390 px: the packs and rows fit the window', async () => {
    const { api } = reactionsService();
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'light', api, touch: true });
    await liveService(page);
    await page.goto(`${h.url}/#/games/wt`);
    await shows(page, 'games');
    await unfold(page);
    await page.waitForSelector('.grx-row[data-event="wt.kill"]', { timeout: 8000 });
    const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    assert.equal(over, 0, 'no page wider than the window');
    const outside = await page.evaluate(() => [...document.querySelectorAll('.grx *')].filter((el) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.right > innerWidth + 1;
    }).map((el) => el.tagName.toLowerCase() + (typeof el.className === 'string' && el.className ? `.${el.className.split(' ')[0]}` : '')).slice(0, 5));
    assert.deepEqual(outside, []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

/* ─── The library: the games on this PC, a side sheet each, the games not here ─── */

const LIBRARY = {
  games: [
    { id: 'my', name: 'Barotrauma', source: 'adapter', installed: false, enabled: true, icon: null, cover: null },
    { id: 'cs2', name: 'Counter-Strike 2', source: 'template', installed: true, process: 'cs2.exe', steam_app: 730, icon: null, cover: null },
    { id: 'ed_journal', name: 'Elite Dangerous (journal)', source: 'template', installed: false, icon: null, cover: null },
    { id: 'ed_py', name: 'Elite Dangerous (Python script)', source: 'template', installed: false, icon: null, cover: null },
    { id: 'wt', name: 'War Thunder', source: 'module', module: 'war_thunder', installed: true, process: 'aces.exe', icon: null, cover: null },
  ],
};

/** A program of `GET /api/programs`. */
const prog = (process, name, sources, extra = {}) => ({ process, name, sources, steam_app: null, icon: null, running: false, others: [], ...extra });

/** `GET /api/programs` on a PC with five games, one in front, and OBS named by a rule. */
const PROGRAMS = {
  front: { process: 'eldenring.exe', fullscreen: true },
  running: ['eldenring.exe', 'discord.exe'],
  games: [
    prog('eldenring.exe', 'ELDEN RING', ['steam'], { running: true, front: true, steam_app: 1245620 }),
    prog('cs2.exe', 'Counter-Strike 2', ['candela', 'steam'], { steam_app: 730 }),
    prog('aces.exe', 'War Thunder', ['candela', 'steam'], { steam_app: 236390 }),
    prog('Cyberpunk2077.exe', 'Cyberpunk 2077', ['profiles', 'steam'], { steam_app: 1091500 }),
    prog('Fortnite.exe', 'Fortnite', ['epic']),
    prog('obs64.exe', 'obs64.exe', ['profiles']),
    prog('wallpaper64.exe', 'Wallpaper Engine', ['steam'], { running: true, kind: 'app', steam_app: 431960 }),
  ],
};

/**
 * The service of the library: the settings with their automatic profiles as
 * `state.rules` (PATCH keeps them), the display's settings and the sound rows.
 * @param {{ programs?: any, rules?: any[], catalog?: any, games?: any[] }} [o]
 */
function libraryService({ programs = PROGRAMS, catalog = LIBRARY, games = [], rules = [{ enabled: true, process: 'Cyberpunk2077.exe', profile: 'Night', pause_devices: [] }, { enabled: true, process: 'obs64.exe', profile: 'Default', pause_devices: [] }] } = {}) {
  const state = { rules };
  /** @type {any[]} */
  const patches = [];
  const api = pretend({
    '/api/games/catalog': catalog,
    '/api/games': { games, recent_events: [] },
    '/api/programs': programs,
    '/api/profiles': { active: 'Default', selected: 'Default', profiles: ['Default', 'Night'] },
    '/api/scene': { layers: [], reactions: [] },
    '/api/osd': { settings: { allow: [], block: [], groups: [{ id: 'g1', name: 'Frame rate', when: 'only', programs: ['eldenring.exe'] }], layers: [] } },
    '/api/audio/game-profiles': { enabled: true, rows: [{ program: 'Cyberpunk2077.exe', headphones: 'flat', chatmix: -40 }], presets: { headphones: [{ id: 'flat', name: 'Flat' }] } },
    '/api/settings': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PATCH') {
        patches.push(body);
        state.rules = body.games.auto_profiles;
        return { ok: true };
      }
      return { games: { war_thunder: { enabled: true, player_name: 'Kampfwurst' }, auto_profiles: state.rules } };
    },
    'PUT /api/modules/war_thunder': { ok: true },
    'POST /api/events': { ok: true },
  });
  return { api, state, patches };
}

/** Opens the library and waits for its tiles. @param {import('playwright-core').Page} page @param {string} base @param {string} [hash] */
async function openLibrary(page, base, hash = '#/games') {
  await page.goto(`${base}/${hash}`);
  await shows(page, 'games');
  await page.waitForSelector('cd-games-library [data-part="games"], cd-games-library [data-part="empty"]', { timeout: 8000 });
}

/** The tiles' games, in order. @param {import('playwright-core').Page} page */
const tiles = (page) => page.locator('.glib-tile').evaluateAll((l) => l.map((e) => e.getAttribute('data-game')));

describe('The Games library', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('the games on this PC: the one in front first, then those with something set, then by name, in two sections; no program that is no game', async () => {
    const { api } = libraryService();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await openLibrary(page, h.url);
    assert.deepEqual(await tiles(page), ['game:my', 'cs2', 'aces', 'eldenring', 'cyberpunk2077', 'fortnite']);
    assert.deepEqual(await page.locator('.glib-section h2').evaluateAll((l) => l.map((e) => [...e.childNodes].filter((n) => n.nodeType !== Node.COMMENT_NODE).map((n) => n.textContent?.trim()).filter(Boolean))), [['With game events', '3'], ['Other games', '3']]);
    // Every tile the same size.
    const sizes = await page.locator('.glib-tile').evaluateAll((l) => [...new Set(l.map((e) => `${Math.round(e.getBoundingClientRect().width)}x${Math.round(e.getBoundingClientRect().height)}`))]);
    assert.equal(sizes.length, 1, `one size (${sizes})`);
    // In front: said in words, the store whole beside it.
    const elden = page.locator('.glib-tile[data-game="eldenring"]');
    assert.equal(await elden.locator('.glib-state').innerText(), 'In front');
    assert.equal(await elden.locator('.glib-store').innerText(), 'Steam');
    assert.ok(await elden.locator('.glib-store').evaluate((el) => el.scrollWidth <= el.clientWidth), 'the store is not cut');
    assert.equal(await elden.getByRole('link').getAttribute('aria-label'), 'ELDEN RING, Steam, In front');
    // The marks: each in its place, named.
    const marks = (/** @type {string} */ game) => page.locator(`.glib-tile[data-game="${game}"] [data-mark][role="img"]`).evaluateAll((l) => l.map((e) => [e.getAttribute('data-mark'), e.getAttribute('aria-label'), e.getAttribute('title')]));
    assert.deepEqual(await marks('eldenring'), [['osd', 'On-screen display: Frame rate (Group, only over it)', 'On-screen display: Frame rate (Group, only over it)']]);
    assert.deepEqual((await marks('cyberpunk2077')).map(([m, l]) => [m, l]), [['profile', 'Automatic profile: Night'], ['sound', 'Sound: a game profile']]);
    assert.deepEqual(await marks('fortnite'), []);
    assert.equal(await page.locator('.glib-tile[data-game="fortnite"] [data-mark]').count(), 3, 'empty places too');
    // The filters count, and filter.
    assert.deepEqual(await page.locator('cd-segmented label').allInnerTexts(), ['All 6', 'Game events 3', 'Has settings 3']);
    await page.locator('cd-segmented label:has(input[value="lighting"])').click();
    await until(page, () => document.querySelectorAll('.glib-tile').length === 3);
    assert.deepEqual(await tiles(page), ['game:my', 'cs2', 'aces']);
    assert.equal(await page.locator('.glib-section').count(), 1, 'no empty section');
    await page.locator('cd-segmented label:has(input[value="set"])').click();
    await until(page, () => document.querySelectorAll('.glib-tile').length === 3 && !!document.querySelector('.glib-tile[data-game="eldenring"]'));
    await page.locator('cd-segmented label:has(input[value="all"])').click();
    // The search: names, programs, stores; the games not here too.
    await page.getByRole('searchbox', { name: 'Search games' }).fill('epic');
    await until(page, () => document.querySelectorAll('.glib-tile').length === 1);
    assert.deepEqual(await tiles(page), ['fortnite']);
    await page.getByRole('searchbox', { name: 'Search games' }).fill('elite');
    await until(page, () => !!document.querySelector('[data-part="empty"]'));
    assert.equal(await page.locator('[data-part="empty"]').innerText(), 'No game matches');
    assert.deepEqual(await page.locator('.glib-row-name').allTextContents(), ['Elite Dangerous (journal)', 'Elite Dangerous (Python script)']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('while the service looks for the installed games the page says so and fills by itself; a look that fails leaves the games there', async () => {
    const LOOKS = 2;
    let asked = 0;
    let broken = false;
    let failed = 0;
    const { api } = libraryService({
      rules: [],
      programs: () => {
        if (broken) { failed += 1; return reply(500, { error: 'the disk is gone' }); }
        asked += 1;
        return asked <= LOOKS ? { front: null, running: [], games: [], looking: true } : { ...PROGRAMS, looking: false };
      },
      catalog: { games: LIBRARY.games.map((/** @type {any} */ g) => ({ ...g, installed: false })).filter((/** @type {any} */ g) => g.source !== 'adapter') },
    });
    const { page, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await openLibrary(page, h.url);
    assert.equal(await page.locator('[data-part="empty"]').innerText(), 'Looking…');
    assert.equal(await page.locator('[data-part="not-here"]').evaluate((el) => /** @type {HTMLDetailsElement} */ (el).open), false, 'nothing unfolds meanwhile');
    await until(page, () => document.querySelectorAll('.glib-tile').length === 5);
    broken = true;
    await page.getByRole('button', { name: 'Look again' }).click();
    await page.getByText('Couldn’t look for games').waitFor();
    assert.ok(failed > 0);
    assert.equal((await tiles(page)).length, 5, 'the games stay');
    await context.close();
  });

  test('Add on a tile adds a game Candela can follow; the games not here are a folded list; a test event from ⋯', async () => {
    const { api } = libraryService();
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await openLibrary(page, h.url);
    const wt = page.locator('.glib-tile[data-game="aces"]');
    const before = await wt.boundingBox();
    assert.equal(await page.locator('.glib-tile[data-game="cs2"]').getByRole('button', { name: 'Add Counter-Strike 2' }).count(), 1);
    await wt.getByRole('button', { name: 'Add War Thunder' }).click();
    await soon(() => calls.some((c) => c.method === 'PUT' && c.path === '/api/modules/war_thunder'), 'the module is added');
    assert.equal(await page.evaluate(() => location.hash), '#/games', 'the library stays');
    assert.deepEqual(await wt.boundingBox(), before, 'the tile keeps its size');
    // Not found on this PC: folded, with a count; each row the game's page and Add.
    const more = page.locator('[data-part="not-here"]');
    assert.equal(await more.evaluate((el) => /** @type {HTMLDetailsElement} */ (el).open), false);
    assert.match(await more.locator('summary').innerText(), /^Not found on this PC\s*2$/);
    await more.locator('summary').click();
    assert.deepEqual(await more.locator('.glib-row-src').allInnerTexts(), ['Template', 'Template']);
    for (const name of ['Elite Dangerous (journal)', 'Elite Dangerous (Python script)']) {
      const link = page.getByRole('link', { name });
      assert.equal(await link.getAttribute('href'), `#/games/${name.includes('journal') ? 'ed_journal' : 'ed_py'}`);
      assert.ok(await link.evaluate((el) => el.scrollWidth <= el.clientWidth + 1), `${name} shows whole`);
    }
    assert.match(await page.locator('[data-part="recent-events"]').innerText(), /^Recent events\s+None yet\.$/);
    // The test event: ⋯ › Send a test event…, a dialog.
    await page.getByRole('button', { name: /^More:/ }).click();
    await page.getByRole('menuitem', { name: /Send a test event…/ }).click();
    const dlg = page.getByRole('dialog', { name: 'Send a test event' });
    await dlg.getByRole('combobox', { name: 'Event name' }).fill('my.test');
    await dlg.getByRole('button', { name: 'Send' }).click();
    await soon(() => calls.some((c) => c.method === 'POST' && c.path === '/api/events' && c.body?.name === 'my.test'), 'the event is sent');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a tile opens its sheet at its own address: Back closes it, a reload keeps it, another tile takes its place', async () => {
    const { api } = libraryService();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await openLibrary(page, h.url);
    const sheet = page.locator('cd-sheet.glib-sheet');
    await page.locator('.glib-tile[data-game="cs2"]').click({ position: { x: 20, y: 20 } });
    await until(page, () => location.hash === '#/games/this-pc/cs2.exe');
    await until(page, () => document.querySelector('cd-sheet.glib-sheet')?.hasAttribute('open') ?? false);
    assert.equal(await sheet.getAttribute('heading'), 'Counter-Strike 2');
    assert.equal(await sheet.locator('[data-part="lighting"] .glib-add').count(), 1, 'Add in the sheet');
    assert.match(await sheet.locator('[data-part="lighting"]').innerText(), /Not added/);
    assert.match(await sheet.locator('[data-part="osd"]').innerText(), /Not set/);
    assert.match(await sheet.locator('[data-part="details"]').innerText(), /cs2\.exe/);
    // Another tile: the address is replaced, so Back goes to the library.
    await page.locator('.glib-tile[data-game="cyberpunk2077"]').click({ position: { x: 20, y: 20 } });
    await until(page, () => location.hash === '#/games/this-pc/Cyberpunk2077.exe');
    await until(page, () => document.querySelector('cd-sheet.glib-sheet')?.getAttribute('heading') === 'Cyberpunk 2077');
    assert.match(await sheet.locator('[data-part="sound"]').innerText(), /Headphones: Flat\s+ChatMix -40/);
    await page.goBack();
    await until(page, () => location.hash === '#/games');
    await until(page, () => !document.querySelector('cd-sheet.glib-sheet')?.hasAttribute('open'));
    // A reload at the sheet's address opens it again; × goes back to the library's address.
    await page.goto(`${h.url}/#/games/this-pc/Fortnite.exe`);
    await page.reload();
    await shows(page, 'games');
    await until(page, () => document.querySelector('cd-sheet.glib-sheet')?.getAttribute('heading') === 'Fortnite', undefined, 8000);
    await page.getByRole('button', { name: 'Close' }).click();
    await until(page, () => location.hash === '#/games');
    // An address of a game not here goes back to the library.
    await page.goto(`${h.url}/#/games/this-pc/nothing.exe`);
    await until(page, () => location.hash === '#/games', undefined, 8000);
    // A tile's menu: open it, the game's page, Add.
    await page.click('.glib-tile[data-game="cs2"]', { button: 'right', position: { x: 20, y: 20 } });
    await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('cd-context-menu [role="menu"]:popover-open .kit-menu-item')].map((el) => el.textContent?.trim())),
      ['Open', 'Open the game’s page', 'Add']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the automatic profile is chosen in the sheet and saved at once, other rules and settings kept; Undo puts it back', async () => {
    const { api, state, patches } = libraryService();
    const rules = state.rules;
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await openLibrary(page, h.url, '#/games/this-pc/Fortnite.exe');
    const sheet = page.locator('cd-sheet.glib-sheet');
    const select = sheet.getByRole('combobox', { name: 'Automatic profile of Fortnite' });
    await until(page, () => !!document.querySelector('cd-sheet.glib-sheet [data-part="profile"] select'), undefined, 8000);
    assert.equal(await select.inputValue(), '');
    await select.selectOption('Night');
    await soon(() => patches.length === 1, 'saved');
    assert.deepEqual(patches[0].games.war_thunder, { enabled: true, player_name: 'Kampfwurst' }, 'the other game settings stay');
    assert.deepEqual(patches[0].games.auto_profiles, [...rules, { enabled: true, process: 'Fortnite.exe', profile: 'Night', pause_devices: [], game: true }]);
    // The tile says it at once.
    await until(page, () => !!document.querySelector('.glib-tile[data-game="fortnite"] [data-mark="profile"][role="img"]'));
    assert.equal(await page.locator('.glib-tile[data-game="fortnite"] [data-mark="profile"]').getAttribute('aria-label'), 'Automatic profile: Night');
    await page.getByRole('button', { name: 'Undo' }).click();
    await soon(() => patches.length === 2, 'Undo saves');
    assert.deepEqual(patches[1].games.auto_profiles, rules);
    await until(page, () => !document.querySelector('.glib-tile[data-game="fortnite"] [data-mark="profile"][role="img"]'));
    // None removes the rule of a game.
    await page.goto(`${h.url}/#/games/this-pc/Cyberpunk2077.exe`);
    await until(page, () => /** @type {HTMLSelectElement | null} */ (document.querySelector('cd-sheet.glib-sheet [data-part="profile"] select'))?.value === 'Night', undefined, 8000);
    await sheet.getByRole('combobox', { name: 'Automatic profile of Cyberpunk 2077' }).selectOption('');
    await soon(() => patches.length === 3, 'saved');
    assert.deepEqual(patches[2].games.auto_profiles, [rules[1]]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('nothing found on this PC: one line, the games not here open; 390 px fits', async () => {
    // The data source of one's own names a program that isn't here either.
    const catalog = { games: LIBRARY.games.map((g) => (g.id === 'my' ? { ...g, process: 'Barotrauma.exe' } : g)) };
    const { api } = libraryService({ catalog, programs: { front: null, running: [], games: [prog('obs64.exe', 'obs64.exe', ['profiles'])] } });
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'light', api, touch: true });
    await liveService(page);
    await openLibrary(page, h.url);
    assert.equal(await page.locator('[data-part="empty"]').innerText(), 'No games found on this PC');
    assert.equal(await page.locator('.glib-tile').count(), 0);
    assert.equal(await page.locator('cd-games-library cd-segmented').count(), 0, 'no filters for nothing');
    assert.equal(await page.locator('[data-part="not-here"]').evaluate((el) => /** @type {HTMLDetailsElement} */ (el).open), true);
    assert.equal(await page.locator('.glib-row').count(), 5);
    const add = await page.getByRole('button', { name: 'Add War Thunder' }).boundingBox();
    assert.ok(add && add.height >= 44, `a 44 px target (${add?.height})`);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Add on a template game adds it at once with the Recommended reactions, then its page shows the file it asks for, filled in, above the reactions', async () => {
    const cfg = '"Candela"\n{\n  "uri" "http://127.0.0.1:7733/api/adapters/cs2/push"\n  "auth" { "token" "TOKEN" }\n}';
    const template = {
      id: 'cs2', name: 'Counter-Strike 2', type: 'http_push', enabled: true, process: 'cs2.exe',
      description: `Counter-Strike 2 through its game state integration. Save the text below and restart the game.\n\n${cfg}`,
      signals: [], events: [{ name: 'kill', path: '/k', on: 'increase', description: 'You got a kill' }, { name: 'died', path: '/h', on: 'below', threshold: 1, description: 'You died' }],
    };
    const state = { added: false, reactions: [{ enabled: true, event: 'other.thing', effect: { type: 'flash', color: '#ffffff' }, devices: null, scale_by_value: false }] };
    /** @type {any[]} */
    const profilePuts = [];
    const { api: base } = libraryService();
    const api = pretend({
      ...Object.fromEntries(Object.keys(base).map((k) => [k, base[k]])),
      '/api/games/catalog': () => ({ games: LIBRARY.games.map((g) => (g.id === 'cs2' && state.added ? { ...g, source: 'adapter' } : g)) }),
      '/api/adapters/templates': { templates: [template] },
      '/api/adapters': () => ({ enabled: true, adapters: state.added ? [{ id: 'cs2', name: 'Counter-Strike 2', kind: 'http_push', builtin: false, push_url: '/api/adapters/cs2/push', push_token: 'a1b2c3d4e5f60718293a4b5c6d7e8f90', diagnostics: { log: [] } }] : [] }),
      'PUT /api/adapters/cs2': () => { state.added = true; return { ok: true }; },
      '/api/profiles/Default': (/** @type {{ method: string, body: any }} */ { method, body }) => {
        if (method === 'PUT') { profilePuts.push(body); state.reactions = body.reactions; return { ok: true }; }
        return { layers: [], reactions: state.reactions };
      },
    });
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await openLibrary(page, h.url);
    await page.locator('.glib-tile[data-game="cs2"]').getByRole('button', { name: 'Add Counter-Strike 2' }).click();
    await until(page, () => location.hash === '#/games/cs2', undefined, 8000);
    assert.equal(await page.getByRole('dialog').count(), 0, 'no editor');
    assert.ok(calls.some((c) => c.method === 'PUT' && c.path === '/api/adapters/cs2' && c.body?.id === 'cs2'), 'the template as it is');
    await soon(() => profilePuts.length === 1, 'the profile gets reactions');
    assert.deepEqual(profilePuts[0].reactions.map((/** @type {any} */ r) => r.event), ['other.thing', 'cs2.kill', 'cs2.died'], 'the Recommended pack, the others kept');
    // Its page: the file filled in with the token and this address, with Copy, above the reactions while no data came.
    const setup = page.locator('.ggame-setup');
    await setup.locator('pre.ad-code-text').waitFor({ timeout: 8000 });
    await until(page, () => !!document.querySelector('.ggame-setup pre cd-secret'), undefined, 8000);
    const text = await setup.locator('pre.ad-code-text').evaluate((el) => [...el.childNodes].map((n) => (/** @type {any} */ (n).value ?? n.textContent)).join(''));
    assert.ok(!text.includes('TOKEN') && text.includes('a1b2c3d4e5f60718293a4b5c6d7e8f90'), 'the token in it');
    assert.ok(text.includes(`${new URL(h.url).origin}/api/adapters/cs2/push`), `this address in it: ${text}`);
    assert.equal(await setup.getByRole('button', { name: 'Copy' }).count(), 1);
    assert.ok(await page.evaluate(() => {
      const s = document.querySelector('.ggame-setup');
      const r = document.querySelector('cd-game-reactions');
      return !!s && !!r && !!(s.compareDocumentPosition(r) & Node.DOCUMENT_POSITION_FOLLOWING);
    }), 'the panel above the reactions');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Minecraft, which names no program: with the others not found until it is added, then a tile that runs and opens its page', async () => {
    const minecraft = { id: 'minecraft', name: 'Minecraft', source: 'adapter', installed: false, enabled: true, process: null, icon: null, cover: null };
    const withIt = (/** @type {string} */ source) => ({ games: [...LIBRARY.games, { ...minecraft, source }] });
    const live = { id: 'minecraft', name: 'Minecraft', kind: 'http_push', status: { game: 'minecraft', running: true, in_match: true, detail: 'The Nether', info: null }, signals: [], events: [], values: {}, diagnostics: { log: [], last_error: null } };
    {
      const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api: libraryService({ catalog: withIt('template') }).api });
      await liveService(page);
      await openLibrary(page, h.url);
      await page.locator('[data-part="not-here"] summary').click();
      assert.equal(await page.locator('.glib-row[data-game="minecraft"]').getByRole('button', { name: 'Add Minecraft' }).count(), 1);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api: libraryService({ catalog: withIt('adapter'), games: [live] }).api });
    await liveService(page);
    await openLibrary(page, h.url);
    const tile = page.locator('.glib-tile[data-game="game:minecraft"]');
    await until(page, () => document.querySelector('.glib-tile[data-game="game:minecraft"] .glib-state')?.textContent === 'Running');
    assert.equal(await tile.getByRole('link').getAttribute('aria-label'), 'Minecraft, Your data source, Running');
    assert.deepEqual((await tiles(page)).slice(0, 2), ['game:minecraft', 'game:my'], 'the running one first');
    assert.equal(await page.locator('.glib-row[data-game="minecraft"]').count(), 0);
    await page.click('.glib-tile[data-game="game:minecraft"]', { button: 'right', position: { x: 20, y: 20 } });
    await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('cd-context-menu [role="menu"]:popover-open .kit-menu-item')].map((el) => el.textContent?.trim())), ['Open']);
    await page.keyboard.press('Escape');
    // Its page, not a sheet, also from another game's open sheet; Back returns to the library.
    await page.locator('.glib-tile[data-game="cs2"]').click({ position: { x: 20, y: 20 } });
    await until(page, () => location.hash === '#/games/this-pc/cs2.exe');
    await tile.click({ position: { x: 20, y: 20 } });
    await until(page, () => location.hash === '#/games/minecraft');
    await page.waitForSelector('[data-part="game-chip"]', { timeout: 8000 });
    assert.equal(await page.locator('[data-part="game-chip"] .ghero-mini-text').innerText(), 'Your data source', 'nothing about this PC: it can’t be looked for');
    await page.goto(`${h.url}/#/games/this-pc/game:minecraft`);
    await until(page, () => location.hash === '#/games', undefined, 8000);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('390 px: a game’s long status goes under the title of its Live card, not over it', async () => {
    const live = { id: 'minecraft', name: 'Minecraft', kind: 'http_push', status: { game: 'minecraft', running: true, in_match: true, detail: 'The Nether, Nether Wastes', info: null }, signals: [], events: [], values: {}, diagnostics: { log: [], last_error: null } };
    const catalog = { games: [{ id: 'minecraft', name: 'Minecraft', source: 'adapter', installed: false, enabled: true, process: null, icon: null, cover: null }] };
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'light', api: libraryService({ catalog, games: [live] }).api, touch: true });
    await liveService(page);
    await page.goto(`${h.url}/#/games/minecraft`);
    await page.waitForSelector('.game-card .game-status > *', { timeout: 8000 });
    const box = await page.evaluate(() => {
      const title = /** @type {HTMLElement} */ (document.querySelector('.game-card .card-title'));
      const status = /** @type {HTMLElement} */ (document.querySelector('.game-card .game-status'));
      return { under: status.getBoundingClientRect().top >= title.getBoundingClientRect().bottom, cut: title.scrollWidth - title.clientWidth, wide: document.documentElement.scrollWidth - innerWidth };
    });
    assert.deepEqual(box, { under: true, cut: 0, wide: 0 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a game without Steam’s pictures: a small chip, no banner', async () => {
    const api = pretend({ '/api/games/catalog': LIBRARY, '/api/games': { games: [], recent_events: [] }, '/api/modules': { modules: [] } });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await page.goto(`${h.url}/#/games/wt`);
    await shows(page, 'games');
    await page.waitForSelector('[data-part="game-chip"]', { timeout: 8000 });
    assert.equal(await page.locator('.ghero').count(), 0);
    const box = await page.locator('[data-part="game-chip"]').boundingBox();
    assert.ok(box && box.height <= 60, `small (${box?.height} px)`);
    assert.equal(await page.locator('[data-part="game-chip"]').innerText(), 'WT\nOn this PC · Module');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
