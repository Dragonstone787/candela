// Two windows at the same effects (the app and a phone): each shows what the other
// saved, and an edit made for a state that is gone is refused and asks whose stays
// (editors/layers.js, data.js, whenScenesChange; the service's side: scene_tags.rs).
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start, tagged } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();
const KEYBOARD = 'virtual:keyboard';
const EFFECTS = {
  effects: [
    { kind: 'solid', name: 'Solid colour', description: 'One colour everywhere.', example: { type: 'solid', color: '#ff7800' }, params: [{ key: 'color', kind: 'color', label: 'Colour', help: '' }] },
    { kind: 'breathing', name: 'Breathing', description: 'Slow fade in and out.', example: { type: 'breathing', color: '#00aaff' }, params: [{ key: 'color', kind: 'color', label: 'Colour', help: '' }] },
  ],
  blend_modes: ['normal', 'add'], palettes: [], reactions: [],
};
const DEVICE = {
  id: KEYBOARD, name: 'Q6 HE 8K', linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
  info: { id: KEYBOARD, kind: 'keyboard', name: 'Q6 HE 8K', driver: 'virtual', vendor: 'Candela', product: 'virtual.keyboard', location: 'memory', firmware: null, serial: null },
  calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
  capabilities: { output: { type: 'live', max_fps: 60 }, notes: [] }, options: [], parts: [], rows: [], fan_channels: [],
  status: { state: 'running', health: 'connected', error: null, fps_avg: 60 },
  zones: [{ name: 'Keys', led_count: 4, layout: { points: [[0.1, 0.5], [0.3, 0.5], [0.6, 0.5], [0.9, 0.5]] } }],
};
/** A layer named `name`. @param {string} name */
const layer = (name) => ({ name, enabled: true, effect: { type: 'solid', color: '#ff7800' }, blend: 'normal', opacity: 1, devices: null });

/** One service for several windows: it keeps the scene, its tags and how often it was set. */
function service() {
  /** @type {{ linked: any, own: any, gen: number, down: boolean }} */
  const s = { linked: { layers: [layer('Base'), layer('Glow')], reactions: [], devices: {} }, own: null, gen: 1, down: false };
  const tag = (/** @type {unknown} */ v) => JSON.stringify(Buffer.from(JSON.stringify(v)).toString('base64'));
  /** @type {any[]} */
  const lives = [];
  const told = () => { s.gen++; for (const l of lives) l.send({ type: 'status', scene_gen: s.gen }); };
  /** @param {'linked' | 'own'} part @param {(v: any) => unknown} shown */
  const answer = (part, shown) => (/** @type {any} */ { method, body, request }) => {
    if (s.down) return reply(503, { error: 'Candela is busy' });
    if (method === 'GET') return tagged(tag(s[part]), shown(s[part]));
    const match = request.headers()['if-match'];
    if (match && match !== tag(s[part])) return reply(412, { error: 'these effects were changed somewhere else meanwhile' });
    s[part] = method === 'DELETE' ? null : body;
    told();
    return tagged(tag(s[part]), { ok: true });
  };
  const api = pretend({
    '/api/devices': () => [{ ...DEVICE, linked: !s.own }],
    '/api/effects': EFFECTS,
    '/api/signals': { catalog: [], sensors: [], signals: {} },
    '/api/thresholds': { thresholds: [], status: [] },
    '/api/scene/clock': { speed: 1, hold_s: 180 },
    '/api/lighting/library': { looks: [], palettes: [] },
    '/api/scene': answer('linked', (v) => v),
    [`/api/devices/${KEYBOARD}/scene`]: answer('own', (v) => ({ linked: !v, scene: v })),
    [`/api/devices/${encodeURIComponent(KEYBOARD)}/scene`]: answer('own', (v) => ({ linked: !v, scene: v })),
  });
  return { api, s, lives, told };
}

/** @param {() => unknown} fn @param {string} what */
async function soon(fn, what, timeout = 8000) {
  for (const end = Date.now() + timeout; Date.now() < end && !(await fn());) await new Promise((ok) => { setTimeout(ok, 50); });
  assert.ok(await fn(), what);
}

describe('two windows at the same effects', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** A window at `hash`. @param {ReturnType<typeof service>} svc @param {string} hash @param {string} name @param {string} ready */
  async function open(svc, hash, name, ready) {
    const w = await h.page({ width: 1500, height: 950, scheme: 'dark', api: svc.api });
    w.page.setDefaultTimeout(8000);
    const live = await liveService(w.page);
    svc.lives.push(live);
    await w.page.goto(`${h.url}/${hash}`);
    await shows(w.page, name);
    await w.page.waitForSelector(ready, { timeout: 8000 });
    live.send({ type: 'status', scene_gen: svc.s.gen });
    return { ...w, live };
  }
  /** The switch that shows or hides layer `name`. @param {import('playwright-core').Page} page @param {string} name */
  const onOff = (page, name) => page.locator('.item', { hasText: name }).locator('[data-role="switch"]').first();
  /** Clicks it. @param {import('playwright-core').Page} page @param {string} name */
  const hide = (page, name) => onOff(page, name).click();
  /** Whether layer `name` is in the list and on (null: not there). @param {import('playwright-core').Page} page @param {string} name */
  const isOn = async (page, name) => (await onOff(page, name).count() ? onOff(page, name).isChecked() : null);

  test('one shows what the other saved, and Undo keeps working', async () => {
    const svc = service();
    const LIGHTING = ['#/lighting', 'lighting', '[data-part="layers"] .item'];
    const app = await open(svc, LIGHTING[0], LIGHTING[1], LIGHTING[2]);
    const phone = await open(svc, LIGHTING[0], LIGHTING[1], LIGHTING[2]);
    await hide(phone.page, 'Glow');
    await soon(() => svc.s.linked.layers[1].enabled === false, 'the phone saves');
    await soon(async () => await isOn(app.page, 'Glow') === false, 'the app shows it');
    // The app goes on from there: its save keeps the phone's change.
    await hide(app.page, 'Base');
    await soon(() => svc.s.linked.layers[0].enabled === false, 'the app saves');
    assert.equal(svc.s.linked.layers[1].enabled, false, 'the phone’s change stays');
    await soon(async () => await isOn(phone.page, 'Base') === false, 'the phone shows it');
    await app.page.keyboard.press('Control+z');
    await soon(() => svc.s.linked.layers[0].enabled === true, 'Undo takes back the app’s own change');
    assert.equal(svc.s.linked.layers[1].enabled, false, '… and only that');
    for (const w of [app, phone]) { assert.deepEqual(real(w.problems), []); await w.context.close(); }
  });

  test('an edit for a state that is gone asks whose stays', async () => {
    for (const [button, base, glow] of /** @type {[string, boolean, boolean][]} */ ([['Keep mine', false, true], ['Use the other', true, false]])) {
      const svc = service();
      const { page, problems, context } = await open(svc, '#/lighting', 'lighting', '[data-part="layers"] .item');
      // The edit doesn't arrive, and something else sets the effects meanwhile.
      svc.s.down = true;
      await hide(page, 'Base');
      await page.getByRole('button', { name: 'Try again' }).waitFor();
      svc.s.down = false;
      svc.s.linked = { ...svc.s.linked, layers: svc.s.linked.layers.map((/** @type {any} */ l) => (l.name === 'Glow' ? { ...l, enabled: false } : l)) };
      svc.told();
      await page.getByRole('button', { name: 'Try again' }).click();
      await page.getByText('Not saved: these effects were changed somewhere else meanwhile').waitFor();
      assert.equal(svc.s.linked.layers[0].enabled, true, 'nothing is overwritten');
      if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
      await page.getByRole('button', { name: button }).click();
      await soon(() => svc.s.linked.layers[0].enabled === base, button);
      assert.equal(svc.s.linked.layers[1].enabled, glow, button);
      await soon(async () => await isOn(page, 'Base') === base && await isOn(page, 'Glow') === glow, `${button}: shown`);
      await soon(async () => !(await page.getByText('Not saved: these effects').isVisible()), 'the notice goes');
      // It goes on from there.
      await hide(page, 'Glow');
      await soon(() => svc.s.linked.layers[1].enabled === !glow, 'the next edit saves');
      assert.deepEqual(real(problems).filter((p) => !/status of (503|412)/.test(p)), []);
      await context.close();
    }
  });

  test('a device’s tab follows its own effects, its mode too', async () => {
    const svc = service();
    const { page, problems, context } = await open(svc, `#/devices/${encodeURIComponent(KEYBOARD)}/lighting`, 'devices', '.dv-stack .item');
    const mode = (/** @type {string} */ name) => page.locator('[data-role="mode"]').getByRole('radio', { name }).isChecked();
    await soon(() => mode('Linked'), 'linked');
    svc.s.own = { layers: [layer('Keys')], over_linked: false };
    svc.told();
    await soon(() => mode('This device only'), 'its own');
    await soon(async () => await isOn(page, 'Keys') === true, 'with its layer');
    await hide(page, 'Keys');
    await soon(() => svc.s.own.layers[0].enabled === false, 'an edit there saves');
    await new Promise((ok) => { setTimeout(ok, 600); });
    assert.equal(await isOn(page, 'Keys'), false, 'its own save changes nothing on show');
    svc.s.own = null;
    svc.told();
    await soon(() => mode('Linked'), 'linked again');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
