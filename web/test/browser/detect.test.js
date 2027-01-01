// "Detect connected devices" (editors/detect.js) in the whole website: what a
// controller reports about what is plugged into it; a channel it can't tell about
// set up step by step, where Candela lights LEDs, the user says what lit, and what
// was found is saved as the channel setup saves it; the channel set back as it was
// when the user cancels or closes the dialog; an ARGB header's LEDs counted; and a
// controller without LEDs, which has the button on its About tab. Pictures of the
// dialog go to the folder CANDELA_SHOTS names, when it is set.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { skipReason, start } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';
import { dimmed } from '../../js/lib/guided-setup.js';

const skip = await skipReason();
const SHOTS = process.env.CANDELA_SHOTS || '';
const enc = encodeURIComponent;
const num = (/** @type {unknown} */ v) => Number(v) || 0;

/** A zone of `n` LEDs in a row. @param {string} name @param {number} n @param {any} [more] */
const zone = (name, n, more = {}) => ({ name, led_count: n, layout: { points: Array.from({ length: n }, (_, k) => [(k + 0.5) / n, 0.5]) }, ...more });

/** A device of `GET /api/devices`. @param {string} id @param {string} name @param {string} kind @param {any} [more] */
const device = (id, name, kind, more = {}) => ({
  id, name, linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
  info: { id, kind, name, driver: 'corsair_lighting_node', vendor: 'Corsair', product: name, location: 'usb', firmware: null, serial: null },
  calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
  capabilities: { output: { type: 'live', max_fps: 30 }, notes: [] }, options: [], parts: [], rows: [], fan_channels: [],
  status: { state: 'running', health: 'connected', error: null, fps_avg: 30 },
  zones: [], setup: null, ...more,
});

// The channel setup's layouts, best first, as the service lists them.
const LAYOUTS = [
  { id: 'corsair.ql', name: 'QL RGB fan', vendor: 'Corsair', kind: 'fan', leds: 34, size_mm: 120 },
  { id: 'corsair.ll', name: 'LL RGB fan', vendor: 'Corsair', kind: 'fan', leds: 16, size_mm: 120 },
  { id: 'corsair.hd', name: 'HD RGB fan', vendor: 'Corsair', kind: 'fan', leds: 12, size_mm: 120 },
  { id: 'corsair.strip', name: 'RGB LED strip', vendor: 'Corsair', kind: 'strip', leds: 10, size_mm: 450 },
];
const LIMITS = { channels: ['Channel 1', 'Channel 2'], channel_leds: 204, max_entries: 16, max_count: 12, layouts: LAYOUTS };
// White, the first device's colour (lib/color.js EDGE_COLORS) and the second's, as
// they are lit with `n` LEDs lit: dimmed as the count light is.
const WHITE = (/** @type {number} */ n) => dimmed('#ffffff', n);
const FIRST = (/** @type {number} */ n) => dimmed('#e5484d', n);
const SECOND = (/** @type {number} */ n) => dimmed('#3e9bff', n);

const NODE = 'corsair:lnp';
const PRO = 'corsair:cpro';
const BOARD = 'asus:board';
const GRID = 'nzxt:grid';

/** What a Commander Pro reports (`POST …/detect`): its LED channels can't tell. */
const PRO_REPORT = {
  channels: [{ name: 'Channel 1', devices: [], unknown: true }, { name: 'Channel 2', devices: [], unknown: true }],
  fans: [
    { name: 'Fan 1', found: 'four_pin' }, { name: 'Fan 2', found: 'four_pin' }, { name: 'Fan 3', found: 'three_pin' },
    { name: 'Fan 4', found: 'nothing' }, { name: 'Fan 5', found: 'nothing' }, { name: 'Fan 6', found: 'nothing' },
  ],
  probes: [
    { name: 'Temperature probe 1', connected: true }, { name: 'Temperature probe 2', connected: false },
    { name: 'Temperature probe 3', connected: false }, { name: 'Temperature probe 4', connected: false },
  ],
  notes: ['The LED channels can’t tell what is on them: set them up step by step, by lighting their LEDs.'],
};
/** What a board with two ARGB headers reports: its own LEDs, and headers that can't tell. */
const BOARD_REPORT = {
  channels: [
    { name: 'Onboard', devices: [], leds: 4 },
    { name: 'ARGB header 1', devices: [], unknown: true },
    { name: 'ARGB header 2', devices: [], unknown: true },
  ],
  fans: [], probes: [], notes: [],
};
/** A fan controller without LEDs. */
const GRID_REPORT = { channels: [], fans: [{ name: 'Fan 1', found: 'fan', count: 1 }, { name: 'Fan 2', found: 'three_pin' }, { name: 'Fan 3', found: 'nothing' }], probes: [], notes: [] };

/**
 * The service's answers. The channel setups are kept as the service keeps them
 * (`puts` lists what was sent), as are the board's zones (`zonePosts`); `lit`
 * lists every highlight and `detects` every detection asked for.
 */
function service({ countable = false } = {}) {
  /** @type {Record<string, any>} */
  const setups = {
    [NODE]: { channels: [{ devices: [{ leds: 40 }] }, { devices: [] }] },
    [PRO]: { channels: [{ devices: [{ component: 'corsair.ql', count: 2 }] }, { devices: [] }] },
  };
  const boardZones = [zone('Onboard', 4), zone('ARGB header 1', 0, { resizable: [0, 120] }), zone('ARGB header 2', 30, { resizable: [0, 120] })];
  /** @type {{ id: string, body: any }[]} */
  const puts = [];
  /** @type {{ id: string, body: any }[]} */
  const lit = [];
  /** @type {string[]} */
  const detects = [];
  /** @type {{ zone: number, body: any }[]} */
  const zonePosts = [];
  /** Every call of the count light of the Lighting Node's ports: `[port, leds]`, 0 to end it. @type {[number, number][]} */
  const counts = [];
  const devices = () => [
    device(NODE, 'Lighting Node Pro', 'strip', { zones: [zone('Channel 1 · 1 · LED strip (40 LEDs)', 40)], setup: 'corsair_channels', detection: { reads: false, guided: true } }),
    device(PRO, 'Commander Pro', 'fan', { zones: [zone('Channel 1 · 1 · QL RGB fan', 34), zone('Channel 1 · 2 · QL RGB fan', 34)], setup: 'corsair_channels', detection: { reads: true, guided: true } }),
    device(BOARD, 'ROG board', 'board', { zones: boardZones, detection: { reads: true, guided: true }, info: { id: BOARD, kind: 'board', name: 'ROG board', driver: 'asus_aura_usb', vendor: 'ASUS', product: 'ROG board', location: 'usb', firmware: null, serial: null } }),
    device(GRID, 'Grid+ V3', 'fan', { detection: { reads: true, guided: false }, info: { id: GRID, kind: 'fan', name: 'Grid+ V3', driver: 'nzxt', vendor: 'NZXT', product: 'Grid+ V3', location: 'usb', firmware: null, serial: null } }),
  ];
  /** @type {Record<string, unknown>} */
  const more = {
    '/api/devices': devices,
    '/api/layout': { canvas: [100, 100], devices: [] },
    '/api/signals': { catalog: [], sensors: [], signals: {} },
  };
  for (const id of [NODE, PRO]) {
    more[`/api/devices/${enc(id)}/setup`] = (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method === 'PUT') { setups[id] = body; puts.push({ id, body }); }
      return { kind: 'corsair_channels', value: setups[id], limits: LIMITS };
    };
  }
  for (const id of [NODE, PRO, BOARD, GRID]) {
    more[`/api/devices/${enc(id)}/highlight`] = (/** @type {{ body: any }} */ { body }) => { lit.push({ id, body }); return { ok: true }; };
  }
  const reports = { [PRO]: PRO_REPORT, [BOARD]: BOARD_REPORT, [GRID]: GRID_REPORT };
  for (const [id, report] of Object.entries(reports)) {
    more[`/api/devices/${enc(id)}/detect`] = () => { detects.push(id); return report; };
  }
  boardZones.forEach((_, zi) => {
    more[`/api/devices/${enc(BOARD)}/zones/${zi}`] = (/** @type {{ body: any }} */ { body }) => {
      zonePosts.push({ zone: zi, body });
      boardZones[zi] = { ...boardZones[zi], led_count: body.led_count };
      return { zones: boardZones };
    };
  });
  if (countable) {
    more[`/api/devices/${enc(NODE)}/ports`] = { ports: [0, 1].map((port) => ({ port, name: `Channel ${port + 1}`, count: { can: true, max: 204, reason: null } })) };
    for (const port of [0, 1]) {
      more[`/api/devices/${enc(NODE)}/ports/${port}/count`] = (/** @type {{ method: string, body: any }} */ { method, body }) => {
        const leds = method === 'DELETE' ? 0 : num(body?.leds);
        counts.push([port, leds]);
        return { port, leds, max: 204, ends_in_s: 120 };
      };
    }
  }
  return { api: pretend(more), setups, puts, lit, detects, zonePosts, counts };
}

/** Waits (here, not in the page) until `fn` is true. @param {() => boolean} fn @param {string} what */
async function soon(fn, what, timeout = 6000) {
  const t0 = Date.now();
  while (!fn() && Date.now() - t0 < timeout) await new Promise((ok) => setTimeout(ok, 50));
  assert.ok(fn(), what);
}

/** The last highlight sent for `id`. @param {{ id: string, body: any }[]} lit @param {string} id */
const lastLit = (lit, id) => [...lit].reverse().find((l) => l.id === id)?.body;

/** A picture of the dialog, when CANDELA_SHOTS names a folder. @param {import('playwright-core').Page} page @param {string} name */
async function shot(page, name) {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
  await page.locator('dialog.detect-dlg').screenshot({ path: join(SHOTS, `detect-${name}.png`), animations: 'disabled' });
}

/** Opens a device's tab and its "Detect connected devices". @param {import('playwright-core').Page} page @param {string} base @param {string} id @param {string} tab */
async function openDetect(page, base, id, tab = 'layout') {
  await page.goto(`${base}/#/devices/${enc(id)}/${tab}`);
  await shows(page, 'devices');
  const b = page.locator('cd-devices-page [data-role="detect"]');
  await b.waitFor({ timeout: 8000 });
  await b.click();
  await page.locator('dialog.detect-dlg[open]').waitFor({ timeout: 4000 });
  return page.locator('dialog.detect-dlg');
}

describe('Detect connected devices', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('a Lighting Node Pro’s channel, device by device: lit, answered, then saved as its setup', async () => {
    const { api, puts, lit, detects } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    await liveService(page);
    const dlg = await openDetect(page, h.url, NODE);
    const steps = dlg.locator('[data-part="step-by-step"]');
    await steps.waitFor({ timeout: 4000 });
    assert.deepEqual(detects, [], 'a Lighting Node can’t tell: it isn’t asked');
    assert.match(await dlg.locator('.dlg-body').innerText(), /can’t tell what is plugged into it/);
    assert.deepEqual(await steps.locator('.dt-row .dt-what').allInnerTexts(), ['40 LEDs set up now', 'Nothing set up']);
    await shot(page, 'node-start');

    // Channel 1 is made as long as it can be while it runs: one strip of 204 LEDs.
    await steps.locator('.dt-row').first().locator('.dt-go').click();
    await dlg.locator('[data-kind="corsair.ll"]').waitFor({ timeout: 4000 });
    assert.deepEqual(puts.map((p) => p.body), [{ channels: [{ devices: [{ leds: 204 }] }, { devices: [] }] }]);
    assert.match(await dlg.locator('.dt-q').innerText(), /What is first on Channel 1, next to the controller\?/);
    await shot(page, 'node-pick');

    // A QL fan's 34 LEDs: too many lit, so the next guess has fewer.
    await dlg.locator('[data-kind="corsair.ql"]').click();
    await dlg.locator('[data-answer="too_many"]').waitFor({ timeout: 4000 });
    await soon(() => lastLit(lit, NODE)?.ranges?.length === 2, 'the QL fan’s LEDs are lit');
    assert.deepEqual(lastLit(lit, NODE), { ranges: [{ start: 0, count: 33, color: FIRST(34) }, { start: 33, count: 1, color: WHITE(34) }], fill: '#000000', ms: 10000 });
    await dlg.locator('[data-answer="too_many"]').click();
    await dlg.locator('[data-kind="corsair.ll"]').waitFor({ timeout: 4000 });
    assert.match(await dlg.innerText(), /Fewer LEDs than 34: one of these\?/);

    // An LL fan: it all lights, its last LED white.
    await dlg.locator('[data-kind="corsair.ll"]').first().click();
    await dlg.locator('[data-answer="matches"]').waitFor({ timeout: 4000 });
    await soon(() => lastLit(lit, NODE)?.ranges?.[0]?.count === 15, 'the LL fan’s LEDs are lit');
    assert.deepEqual(lastLit(lit, NODE).ranges, [{ start: 0, count: 15, color: FIRST(16) }, { start: 15, count: 1, color: WHITE(16) }]);
    await shot(page, 'node-check');
    await dlg.locator('[data-answer="matches"]').click();

    // Another of the same comes first; the second starts where the first ends.
    await dlg.locator('.dt-kinds [data-kind="corsair.ll"]').first().waitFor({ timeout: 4000 });
    assert.match(await dlg.innerText(), /Another of the same\?/);
    await dlg.locator('.dt-kinds [data-kind="corsair.ll"]').first().click();
    await soon(() => lastLit(lit, NODE)?.ranges?.[0]?.start === 16, 'the second fan’s LEDs are lit');
    assert.deepEqual(lastLit(lit, NODE).ranges, [{ start: 16, count: 15, color: SECOND(16) }, { start: 31, count: 1, color: WHITE(16) }]);
    await dlg.locator('[data-answer="matches"]').click();

    // Nothing more: everything after the second fan is lit white, to be sure.
    await dlg.getByRole('button', { name: 'Nothing more on it' }).click();
    await dlg.locator('[data-answer="nothing"]').waitFor({ timeout: 4000 });
    await soon(() => lastLit(lit, NODE)?.ranges?.[0]?.start === 32, 'the rest of the channel is lit');
    assert.deepEqual(lastLit(lit, NODE).ranges, [{ start: 32, count: 172, color: WHITE(172) }]);
    await dlg.locator('[data-answer="nothing"]').click();
    await dlg.getByRole('button', { name: 'Save' }).waitFor({ timeout: 4000 });
    assert.match(await dlg.locator('.dt-q').innerText(), /^Channel 1: 2 × LL RGB fan \(16 LEDs each\): 32 LEDs\.$/);
    // Each device in its colour, its first LED white.
    await soon(() => lastLit(lit, NODE)?.ranges?.length === 4, 'the devices found are lit');
    assert.deepEqual(lastLit(lit, NODE).ranges, [
      { start: 0, count: 16, color: FIRST(32) }, { start: 0, count: 1, color: WHITE(32) },
      { start: 16, count: 16, color: SECOND(32) }, { start: 16, count: 1, color: WHITE(32) },
    ]);
    await shot(page, 'node-done');

    // Saved as the channel setup saves it; channel 2 as it was. The lights go out.
    await dlg.getByRole('button', { name: 'Save' }).click();
    await soon(() => puts.length === 2, 'the setup is saved');
    assert.deepEqual(puts[1].body, { channels: [{ devices: [{ component: 'corsair.ll', count: 2 }] }, { devices: [] }] });
    await soon(() => lastLit(lit, NODE)?.ms === 0, 'the highlight ends');
    await steps.waitFor({ timeout: 4000 });
    assert.equal(await steps.locator('.dt-row .dt-what').first().innerText(), '32 LEDs set up now');
    assert.ok(lit.every((l) => l.body.ms <= 10000 && l.body.ranges.every((/** @type {any} */ r) => r.start >= 0 && r.start + r.count <= 204)), 'every highlight within the channel');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a port the service counts: its first LEDs lit, nothing saved until Save, the light ended', async () => {
    const { api, puts, lit, counts } = service({ countable: true });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    await liveService(page);
    const dlg = await openDetect(page, h.url, NODE);
    const steps = dlg.locator('[data-part="step-by-step"]');
    await steps.locator('.dt-row').first().locator('.dt-go').click();
    await dlg.locator('[data-kind="corsair.ll"]').waitFor({ timeout: 4000 });
    assert.deepEqual(puts, [], 'the channel isn’t made longer');

    // An LL fan: its 16 LEDs, the first of the port.
    await dlg.locator('[data-kind="corsair.ll"]').click();
    await dlg.locator('[data-answer="matches"]').waitFor({ timeout: 4000 });
    await soon(() => counts.at(-1)?.[1] === 16, 'the first 16 LEDs are lit');
    assert.match(await dlg.locator('.dt-answers').innerText(), /It lights up to its last LED/);
    await shot(page, 'count-check');
    await dlg.locator('[data-answer="matches"]').click();
    // A strip next: everything up to its end.
    await dlg.locator('[data-kind="corsair.strip"]').first().click();
    await soon(() => counts.at(-1)?.[1] === 26, 'the first 26 LEDs are lit');
    await dlg.locator('[data-answer="matches"]').click();
    // Nothing more: all of the port.
    await dlg.getByRole('button', { name: 'Nothing more on it' }).click();
    await soon(() => counts.at(-1)?.[1] === 204, 'every LED of the port is lit');
    assert.match(await dlg.locator('.dt-q').innerText(), /Does anything light past the last device\?/);
    await dlg.locator('[data-answer="nothing"]').click();
    await dlg.getByRole('button', { name: 'Save' }).click();
    await soon(() => puts.length === 1, 'saved once, at the end');
    assert.deepEqual(puts[0].body, { channels: [{ devices: [{ component: 'corsair.ll', count: 1 }, { component: 'corsair.strip', count: 1 }] }, { devices: [] }] });
    await soon(() => counts.at(-1)?.[1] === 0, 'the count light ends');
    assert.deepEqual(lit.filter((l) => l.body.ranges?.length), [], 'no highlight');
    assert.ok(counts.every(([port]) => port === 0));

    // Counting: lit up to a point, the answer is whether all of it lights.
    await steps.locator('.dt-row').nth(1).locator('.dt-go').click();
    await dlg.getByRole('button', { name: 'Count the LEDs' }).click();
    const STRIP = 45;
    for (let asked = 0; asked < 10 && await dlg.locator('[data-answer="lit"]').count(); asked++) {
      const upTo = Number(/up to LED (\d+)/.exec(await dlg.locator('.dlg-body').innerText())?.[1]);
      await soon(() => counts.at(-1)?.[0] === 1 && counts.at(-1)?.[1] === upTo, `lit up to LED ${upTo}`);
      await dlg.locator(`[data-answer="${upTo < STRIP ? 'lit' : 'dark'}"]`).click();
      await page.waitForFunction((n) => {
        const d = document.querySelector('dialog.detect-dlg');
        return !d?.querySelector('[data-answer="lit"]') || !(d.querySelector('.dlg-body')?.textContent || '').includes(`up to LED ${n} `);
      }, upTo, { timeout: 4000 });
    }
    await dlg.getByRole('button', { name: 'Save' }).waitFor({ timeout: 4000 });
    assert.match(await dlg.locator('.dt-q').innerText(), /^Channel 2: 45 LEDs\.$/);
    // Closed without saving: nothing to set back, the light ends.
    await page.keyboard.press('Escape');
    await page.locator('dialog[open]', { hasText: 'Discard your changes?' }).getByRole('button', { name: 'Discard' }).click();
    await soon(() => counts.at(-1)?.[1] === 0, 'the count light ends');
    assert.equal(puts.length, 1, 'nothing more saved');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Cancel, closing and discarding set the channel back as it was', async () => {
    const { api, puts, lit } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    const dlg = await openDetect(page, h.url, NODE);
    const steps = dlg.locator('[data-part="step-by-step"]');
    const before = { channels: [{ devices: [{ leds: 40 }] }, { devices: [] }] };
    const startChannel2 = async () => {
      await steps.locator('.dt-row').nth(1).locator('.dt-go').click();
      await dlg.locator('[data-kind="corsair.ll"]').waitFor({ timeout: 4000 });
    };

    // Channel 2 starts after channel 1's 40 LEDs.
    await startChannel2();
    assert.deepEqual(puts.at(-1)?.body, { channels: [{ devices: [{ leds: 40 }] }, { devices: [{ leds: 204 }] }] });
    await dlg.locator('[data-kind="corsair.ll"]').click();
    await soon(() => lastLit(lit, NODE)?.ranges?.[0]?.start === 40, 'channel 2’s first LEDs are lit');
    assert.deepEqual(lastLit(lit, NODE).ranges, [{ start: 40, count: 15, color: FIRST(16) }, { start: 55, count: 1, color: WHITE(16) }]);
    await dlg.getByRole('button', { name: 'Cancel' }).click();
    await soon(() => puts.length === 2, 'Cancel sets it back');
    assert.deepEqual(puts[1].body, before);
    await soon(() => lastLit(lit, NODE)?.ms === 0, 'the highlight ends');
    await steps.waitFor({ timeout: 4000 });

    // Closed with nothing found: set back without a question.
    await startChannel2();
    await page.keyboard.press('Escape');
    await soon(() => puts.length === 4, 'closing sets it back');
    assert.deepEqual(puts[3].body, before);
    assert.equal(await page.locator('dialog.detect-dlg').count(), 0, 'the dialog is closed');

    // Closed with a device found: asked first, then set back.
    const again = await openDetect(page, h.url, NODE);
    await again.locator('[data-part="step-by-step"] .dt-row').nth(1).locator('.dt-go').click();
    await again.locator('[data-kind="corsair.strip"]').click();
    await again.locator('[data-answer="matches"]').click();
    await again.locator('[data-kind="corsair.strip"]').first().waitFor({ timeout: 4000 });
    await page.keyboard.press('Escape');
    const ask = page.locator('dialog[open]', { hasText: 'Discard your changes?' });
    await ask.waitFor({ timeout: 4000 });
    assert.match(await ask.innerText(), /what was found on Channel 2/);
    assert.equal(puts.length, 5, 'nothing set back while it asks');
    await ask.getByRole('button', { name: 'Discard' }).click();
    await soon(() => puts.length === 6, 'discarding sets it back');
    assert.deepEqual(puts[5].body, before);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a Commander Pro says what is on its fan headers and probes; its LED channels are set up step by step', async () => {
    const { api, detects } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    const dlg = await openDetect(page, h.url, PRO);
    await dlg.locator('[data-part="fans"]').waitFor({ timeout: 4000 });
    assert.deepEqual(detects, [PRO]);
    const rows = async (/** @type {string} */ part) => (await dlg.locator(`[data-part="${part}"] .dt-row`).allInnerTexts()).map((t) => t.replace(/\s+/g, ' ').trim());
    assert.deepEqual(await rows('channels'), ['Channel 1 It can’t tell: set it up step by step below', 'Channel 2 It can’t tell: set it up step by step below']);
    assert.deepEqual(await rows('fans'), [
      'Fan 1 4-pin fan (PWM)', 'Fan 2 4-pin fan (PWM)', 'Fan 3 3-pin fan (DC)', 'Fan 4 Nothing found', 'Fan 5 Nothing found', 'Fan 6 Nothing found',
    ]);
    assert.deepEqual(await rows('probes'), ['Temperature probe 1 Connected', 'Temperature probe 2 Not connected', 'Temperature probe 3 Not connected', 'Temperature probe 4 Not connected']);
    // Two QL fans on channel 1 now.
    assert.deepEqual(await dlg.locator('[data-part="step-by-step"] .dt-row .dt-what').allInnerTexts(), ['68 LEDs set up now', 'Nothing set up']);
    await shot(page, 'commander-pro');
    await dlg.getByRole('button', { name: 'Detect again' }).click();
    await soon(() => detects.length === 2, 'Detect again asks again');
    await dlg.locator('[data-part="fans"]').waitFor({ timeout: 4000 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('an ARGB header’s LEDs counted: lit from a point on, a few questions, then saved as its LED count', async () => {
    const { api, zonePosts, lit } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    await liveService(page);
    const dlg = await openDetect(page, h.url, BOARD);
    await dlg.locator('[data-part="channels"]').waitFor({ timeout: 4000 });
    const steps = dlg.locator('[data-part="step-by-step"]');
    await steps.waitFor({ timeout: 4000 });
    assert.deepEqual((await dlg.locator('[data-part="channels"] .dt-row').allInnerTexts()).map((t) => t.replace(/\s+/g, ' ').trim()), [
      'Onboard 4 LEDs', 'ARGB header 1 It can’t tell: set it up step by step below', 'ARGB header 2 It can’t tell: set it up step by step below',
    ]);
    assert.deepEqual(await steps.locator('.dt-row .dt-name').allInnerTexts(), ['ARGB header 1', 'ARGB header 2']);
    await shot(page, 'board-report');

    // ARGB header 1 is made as long as it can be; its LEDs start after the board's 4.
    await steps.locator('.dt-row').first().locator('.dt-go').click();
    const count = dlg.getByRole('button', { name: 'Count the LEDs' });
    await count.waitFor({ timeout: 4000 });
    assert.deepEqual(zonePosts, [{ zone: 1, body: { led_count: 120 } }]);
    assert.equal(await dlg.locator('[data-kind]').count(), 0, 'no fans to pick on a header: an LED count');
    await count.click();
    // A strip of 45 LEDs: something lights while the lit part starts before its end.
    const STRIP = 45;
    let asked = 0;
    for (; asked < 10; asked++) {
      const q = dlg.locator('[data-answer="lit"]');
      if (!(await q.count())) break;
      const from = Number(/from LED (\d+) of/.exec(await dlg.locator('.dlg-body').innerText())?.[1]) - 1;
      await soon(() => lastLit(lit, BOARD)?.ranges?.[0]?.start === 4 + from, `LEDs from ${from + 1} on are lit`);
      assert.deepEqual(lastLit(lit, BOARD).ranges, [{ start: 4 + from, count: 120 - from, color: WHITE(120 - from) }]);
      if (asked === 0) await shot(page, 'board-count');
      await dlg.locator(`[data-answer="${from < STRIP ? 'lit' : 'dark'}"]`).click();
      // The next question lights from elsewhere, or the count is done.
      await page.waitForFunction((n) => {
        const d = document.querySelector('dialog.detect-dlg');
        return !d?.querySelector('[data-answer="lit"]') || !(d.querySelector('.dlg-body')?.textContent || '').includes(`from LED ${n} of`);
      }, from + 1, { timeout: 4000 });
    }
    assert.ok(asked <= 7, `${asked} questions for 120 LEDs`);
    await dlg.getByRole('button', { name: 'Save' }).waitFor({ timeout: 4000 });
    assert.match(await dlg.locator('.dt-q').innerText(), /^ARGB header 1: 45 LEDs\.$/);
    await dlg.getByRole('button', { name: 'Save' }).click();
    await soon(() => zonePosts.length === 2, 'the count is saved');
    assert.deepEqual(zonePosts[1], { zone: 1, body: { led_count: 45 } });
    await steps.waitFor({ timeout: 4000 });
    assert.equal(await steps.locator('.dt-row .dt-what').first().innerText(), '45 LEDs set up now');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('390 px: the report and the steps fit the window', async () => {
    const { api, puts } = service();
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'light', api, touch: true });
    await liveService(page);
    const dlg = await openDetect(page, h.url, PRO);
    await dlg.locator('[data-part="step-by-step"]').waitFor({ timeout: 4000 });
    /** Whatever in the dialog reaches past its right edge. */
    const outside = () => page.evaluate(() => {
      const d = document.querySelector('dialog.detect-dlg');
      if (!d) return ['no dialog'];
      const right = d.getBoundingClientRect().right;
      return [...d.querySelectorAll('*')].filter((el) => {
        const r = el.getBoundingClientRect();
        return r.width > 0 && r.right > right + 1;
      }).map((el) => el.tagName.toLowerCase() + (typeof el.className === 'string' && el.className ? `.${el.className.split(' ')[0]}` : ''));
    });
    assert.deepEqual(await outside(), []);
    await dlg.locator('[data-part="step-by-step"] .dt-row').first().locator('.dt-go').click();
    await dlg.locator('[data-kind="corsair.ll"]').waitFor({ timeout: 4000 });
    assert.deepEqual(await outside(), []);
    await dlg.locator('[data-kind="corsair.ll"]').click();
    await dlg.locator('[data-answer="matches"]').waitFor({ timeout: 4000 });
    assert.deepEqual(await outside(), []);
    await shot(page, 'narrow-check');
    await dlg.getByRole('button', { name: 'Cancel' }).click();
    await soon(() => puts.length === 2, 'set back');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a fan controller without LEDs has the button where every device has it: LED layout › Setup', async () => {
    const { api, detects } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    await liveService(page);
    const dlg = await openDetect(page, h.url, GRID, 'layout');
    assert.equal(await page.locator('cd-devices-page cd-card[data-part="setup"] [data-role="detect"]').count(), 1);
    assert.equal(await page.locator('cd-devices-page cd-card[data-part="zones"] [data-role="detect"]').count(), 0, 'not on the zones');
    await dlg.locator('[data-part="fans"]').waitFor({ timeout: 4000 });
    assert.deepEqual(detects, [GRID]);
    assert.deepEqual((await dlg.locator('[data-part="fans"] .dt-row').allInnerTexts()).map((t) => t.replace(/\s+/g, ' ').trim()), [
      'Fan 1 1 fan', 'Fan 2 3-pin fan (DC)', 'Fan 3 Nothing found',
    ]);
    assert.equal(await dlg.locator('[data-part="step-by-step"]').count(), 0, 'nothing to set up step by step');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
