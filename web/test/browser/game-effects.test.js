// A game that lights through iCUE (pages/game-effects/maker-page.js) in the whole
// website, with a pretend service: its names with their kind, how often they were
// heard and whether they are on now; the filters and the search; a name switched off
// saved as a rule that keeps it dark, and back on without one; Reset with Undo; Try;
// Edit into the event's page; iCUE games switched off in Game lighting and turned on
// from here; nothing wider than the window at 390 px.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const GAME = 'icue_farcry6';
const wave = { duration_ms: 900, tracks: [{ motion: 'wave', colors: ['#ffae00'] }] };

/** What Far Cry 6 said to iCUE, as `GET /api/games/{id}/names` lists it. */
const NAMES = {
  maker: 'corsair', calls_itself: 'FarCry6', seen: '2026-12-30T21:10:00Z', sends: 'names',
  names: [
    { name: 'Night', event: `${GAME}.night`, label: 'Night', kind: 'state', heard: 3, on: true, under: true, animation: { duration_ms: 1000, tracks: [{ motion: 'still', colors: ['#0a1a5c'] }] } },
    { name: 'FC6_Spotted', event: `${GAME}.fc6_spotted`, label: 'Spotted', kind: 'event', heard: 14, on: false, under: false, animation: wave },
    { name: 'BloodSplatter', event: `${GAME}.bloodsplatter`, label: 'Blood splatter', kind: 'event', heard: 22, on: false, under: false, animation: wave },
    { name: 'Fire', event: `${GAME}.fire`, label: 'Fire', kind: 'state', heard: 0, on: false, under: false },
  ],
};

/** The service: the game, its names, the running profile; what the page sent. @param {{ makerOn?: boolean, seen?: boolean }} [o] */
function service({ makerOn = true, seen = true } = {}) {
  const state = { scene: /** @type {any} */ ({ layers: [], reactions: [] }), makerOn };
  /** @type {any[]} */ const puts = [];
  /** @type {any[]} */ const tries = [];
  /** @type {any[]} */ const patches = [];
  const entry = {
    id: GAME, name: 'Far Cry 6', kind: 'maker', source: 'maker', maker: 'corsair', status: { running: false },
    signals: [{ name: `${GAME}.night`, description: 'Night', unit: '', range: [0, 1] }, { name: `${GAME}.fire`, description: 'Fire', unit: '', range: [0, 1] }],
    events: NAMES.names.map((n) => ({ name: n.event, description: n.label, ...(n.kind === 'state' ? { state: n.event } : {}) })),
    values: {},
  };
  const api = pretend({
    '/api/games/catalog': { games: [] },
    '/api/games': () => ({ games: [entry], recent_events: [] }),
    [`/api/games/${GAME}/names`]: () => (seen ? NAMES : { ...NAMES, seen: null, names: NAMES.names.map((n) => ({ ...n, heard: 0, on: false })) }),
    [`/api/games/${GAME}/names/try`]: (/** @type {{ body: any }} */ { body }) => { tries.push(body); return { ok: true }; },
    '/api/profiles/Default': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PUT') { puts.push(body); state.scene = body; return { ok: true }; }
      return state.scene;
    },
    '/api/chroma': () => ({ sources: { corsair: { enabled: state.makerOn, listening: state.makerOn } } }),
    '/api/settings': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PATCH') { patches.push(body); state.makerOn = body.games?.corsair?.enabled ?? state.makerOn; return { ok: true }; }
      return { games: {} };
    },
    '/api/lighting/animations': { presets: [], own: [], areas: [] },
  });
  return { api, state, puts, tries, patches };
}

/** Waits (here, not in the page) until `fn` is true. @param {() => boolean} fn @param {string} what */
async function soon(fn, what, timeout = 6000) {
  const t0 = Date.now();
  while (!fn() && Date.now() - t0 < timeout) await new Promise((ok) => setTimeout(ok, 50));
  assert.ok(fn(), what);
}

describe('A game that lights through iCUE', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('its names with kind, times heard and on now; filters; off keeps it dark, on brings Candela’s look back; Reset with Undo; Try; Edit', async () => {
    const { api, puts, tries } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await page.goto(`${h.url}/#/games/${GAME}`);
    await shows(page, 'games');
    await page.waitForSelector('.mk-row', { timeout: 8000 });
    assert.match(await page.locator('.shell-title').innerText(), /Far Cry 6\s*iCUE game/);
    assert.equal(await page.locator('.mk-row').count(), 4);
    const line = (/** @type {string} */ name) => page.locator(`.mk-row[data-name="${name}"] .mk-line`).innerText();
    assert.equal(await line('Night'), 'Surrounding · 3 times · on now');
    assert.equal(await line('FC6_Spotted'), 'Event · 14 times');
    assert.equal(await line('Fire'), 'State · not heard yet · shows nothing');
    assert.equal(await page.locator('[data-part="nothing-heard"]').count(), 0);

    // Off: a rule that keeps it dark, in Candela's look so On can tell it apart.
    await page.getByRole('switch', { name: 'Spotted on' }).click();
    await soon(() => puts.length === 1, 'switching it off saves');
    assert.deepEqual(puts[0].reactions, [{ enabled: false, event: `${GAME}.fc6_spotted`, effect: { type: 'animation', ...wave }, devices: null, scale_by_value: false }]);
    await until(page, () => /off$/.test(document.querySelector('.mk-row[data-name="FC6_Spotted"] .mk-line')?.textContent || ''));
    assert.equal(await page.getByRole('radio', { name: 'Changed 1' }).count(), 1);
    await page.getByRole('switch', { name: 'Spotted on' }).click();
    await soon(() => puts.length === 2, 'switching it on saves');
    assert.deepEqual(puts[1].reactions, [], 'no rule: Candela’s look');

    // Reset takes the user's rule away; Undo puts it back.
    await page.getByRole('switch', { name: 'Blood splatter on' }).click();
    await soon(() => puts.length === 3, 'off again');
    await page.getByRole('button', { name: 'Back to Candela’s look for Blood splatter' }).click();
    await soon(() => puts.length === 4, 'Reset saves');
    assert.deepEqual(puts[3].reactions, []);
    await page.getByRole('button', { name: 'Undo' }).click();
    await soon(() => puts.length === 5, 'Undo saves');
    assert.equal(puts[4].reactions.length, 1);

    // The filters and Try.
    await page.getByRole('radio', { name: 'Changed 1' }).check({ force: true });
    await until(page, () => document.querySelectorAll('.mk-row').length === 1);
    await page.getByRole('radio', { name: 'Heard 3' }).check({ force: true });
    await until(page, () => document.querySelectorAll('.mk-row').length === 3);
    await page.getByRole('button', { name: 'Try Night on your lights' }).click();
    await soon(() => tries.length === 1, 'Try asks the service');
    assert.deepEqual(tries[0], { name: 'Night' });

    // Edit: the event's page, starting from Candela's look, its switch on.
    await page.getByRole('link', { name: 'Edit Spotted' }).click();
    await page.waitForSelector('cd-animation-editor', { timeout: 8000 });
    assert.equal(await page.evaluate(() => location.hash), `#/games/${GAME}/event/${GAME}.fc6_spotted`);
    assert.equal(await page.getByRole('switch', { name: 'On' }).isChecked(), true);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('switched off in Game lighting: one line and a button that turns iCUE games on; nothing heard yet says what to do; 390 px', async () => {
    const { api, patches } = service({ makerOn: false, seen: false });
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'light', api });
    await liveService(page);
    await page.goto(`${h.url}/#/games/${GAME}`);
    await shows(page, 'games');
    await page.waitForSelector('[data-part="maker-off"]', { timeout: 8000 });
    assert.match(await page.locator('[data-part="maker-off"]').innerText(), /iCUE games are switched off in Game lighting/);
    assert.equal(await page.locator('[data-part="nothing-heard"]').innerText(), 'Nothing heard yet: start Far Cry 6 while Candela runs.');
    const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    assert.ok(wide <= 0, `nothing wider than the window (${wide} px more)`);
    await page.locator('[data-part="maker-off"]').getByRole('button', { name: 'Turn on' }).click();
    await soon(() => patches.length === 1, 'it turns them on');
    assert.deepEqual(patches[0], { games: { corsair: { enabled: true } } });
    await until(page, () => !document.querySelector('[data-part="maker-off"]'));
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
