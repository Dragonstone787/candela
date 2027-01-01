// The demo's service (web/demo/): what it answers, what a visitor can change, and that it
// says no to the rest. Its recorded data and its build: demo-data.test.js.
import { describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { flightAt } from '../demo/game.js';
import { DRAWN, Lights } from '../demo/lights.js';
import { DemoSocket, frameMessage, gridOf, pictureMessage, viewOf } from '../demo/live.js';
import { COMMON } from '../demo/readings.js';
import { RECORDED_AT, readingsAt } from '../demo/pc.js';
import { press } from '../demo/hotkeys.js';
import { drawLayout } from '../demo/screens.js';
import { DemoService } from '../demo/service.js';
import { KEY, startOver } from '../demo/state.js';
import { WORDS } from '../demo/words.js';
import { parseCanvasFrame } from '../js/lib/frames.js';
import { LANGUAGES } from '../js/lib/i18n.js';

const read = (/** @type {string} */ name) => readFile(new URL(`../demo/data/${name}`, import.meta.url), 'utf8');
const api = await read('api.json');
const NOT_HERE = 'Not in the demo.';
const OPENED = 1_765_000_000;

/** This browser's storage. */
function storage() {
  /** @type {Map<string, string>} */
  const kept = new Map();
  return /** @type {any} */ ({ getItem: (/** @type {string} */ k) => kept.get(k) ?? null, setItem: (/** @type {string} */ k, /** @type {string} */ v) => kept.set(k, v), removeItem: (/** @type {string} */ k) => kept.delete(k), key: (/** @type {number} */ i) => [...kept.keys()][i] ?? null, get length() { return kept.size; } });
}

/** A demo, opened `later` seconds ago; `get` and `send` give the answer's body and expect it to be fine. */
async function open(store = storage(), language = /** @type {string | null} */ (null)) {
  const clock = { now: OPENED };
  const s = new DemoService({ api, load: async (f) => JSON.parse(await read(f)), storage: store, language, now: () => clock.now, notHere: () => NOT_HERE });
  await s.ready;
  const send = async (/** @type {string} */ method, /** @type {string} */ path, /** @type {any} */ body = undefined) => {
    const a = await s.answer(method, path, body);
    assert.equal(a.status, 200, `${method} ${path}: ${JSON.stringify(a.body)}`);
    return a.body;
  };
  return { s, clock, store, send, get: (/** @type {string} */ path) => send('GET', path) };
}

/** The colour of a device's LEDs now. @param {DemoService} s @param {string} id */
function ledsOf(s, id) {
  s.lights.step(0.1, s.readings.signals(s.now()));
  const d = s.lights.devices.find((/** @type {any} */ x) => x.id === id), n = d.zones.reduce((/** @type {number} */ a, /** @type {any} */ z) => a + z.led_count, 0);
  return [...s.lights.frame().subarray(d.led_start * 3, (d.led_start + n) * 3)];
}

describe('what a visitor can change', () => {
  test('a layer: kept in this browser, played by the lights, gone with Start over', async () => {
    const { s, send, get, store } = await open();
    await send('PUT', '/api/scene', { layers: [{ name: 'Red', effect: { type: 'solid', color: '#ff0000' } }], reactions: [] });
    const [layer] = (await get('/api/scene')).layers;
    assert.deepEqual([layer.name, layer.enabled, layer.blend, layer.opacity], ['Red', true, 'normal', 1], 'the fields left out are filled in');
    assert.deepEqual(ledsOf(s, 'virtual:mouse'), [255, 0, 0]);
    assert.deepEqual((await get('/api/profiles')).summary.Default.layers.map((/** @type {any} */ l) => l.name), ['Red']);

    const again = await open(store);
    assert.equal((await again.get('/api/scene')).layers[0].name, 'Red', 'still there the next time');
    store.setItem('candela.look', '1');
    store.setItem('other', '1');
    startOver(store);
    assert.deepEqual([store.getItem(KEY), store.getItem('candela.look'), store.getItem('other')], [null, null, '1']);
    assert.notEqual((await (await open(store)).get('/api/scene')).layers[0].name, 'Red');
  });

  test('a device’s own effect, and linked again', async () => {
    const { s, send, get } = await open();
    await send('PUT', '/api/devices/virtual%3Amouse/scene', { layers: [{ effect: { type: 'solid', color: '#00ff00' } }] });
    assert.deepEqual(ledsOf(s, 'virtual:mouse'), [0, 255, 0]);
    assert.equal((await get('/api/devices')).find((/** @type {any} */ d) => d.id === 'virtual:mouse').linked, false);
    await send('DELETE', '/api/devices/virtual%3Amouse/scene');
    assert.equal((await get('/api/devices')).find((/** @type {any} */ d) => d.id === 'virtual:mouse').linked, true);
  });

  test('a device’s lights off and on again: dark meanwhile, its effect kept; a linked one linked again', async () => {
    const { s, send, get } = await open();
    const mouse = '/api/devices/virtual%3Amouse/scene';
    await send('PUT', mouse, { layers: [{ effect: { type: 'solid', color: '#00ff00' } }] });
    await send('PATCH', mouse, { off: true });
    assert.deepEqual(ledsOf(s, 'virtual:mouse'), [0, 0, 0]);
    assert.equal((await get(mouse)).scene.layers.length, 1);
    await send('PATCH', mouse, { off: false });
    assert.deepEqual(ledsOf(s, 'virtual:mouse'), [0, 255, 0]);
    assert.equal((await get(mouse)).scene.off, undefined);
    await send('DELETE', mouse);
    await send('PATCH', mouse, { off: true });
    assert.deepEqual(ledsOf(s, 'virtual:mouse'), [0, 0, 0]);
    await send('PATCH', mouse, { off: false });
    assert.deepEqual(await get(mouse), { linked: true, scene: null });
  });

  test('brightness, by the setting and the quick control', async () => {
    const { send, get } = await open();
    await send('PATCH', '/api/settings', { brightness: 0.4 });
    assert.equal((await get('/api/status')).brightness, 0.4);
    assert.equal((await send('POST', '/api/quick', { action: 'lighting_toggle' })).lighting, false);
    assert.equal((await send('POST', '/api/quick', { action: 'lighting_toggle' })).brightness, 0.4, 'back to what it was');
  });

  test('quick lighting over the profile', async () => {
    const { s, send, get } = await open();
    await send('PUT', '/api/lighting/quick', { name: 'Blue', effect: { type: 'solid', color: '#0000ff' } });
    assert.deepEqual(ledsOf(s, 'virtual:mouse'), [0, 0, 255]);
    await send('DELETE', '/api/lighting/quick');
    assert.equal((await get('/api/lighting/quick')).quick, null);
  });

  test('profiles: made, run, renamed, deleted', async () => {
    const { send, get, s } = await open();
    await send('PUT', '/api/profiles/Mine', { layers: [], reactions: [] });
    await send('POST', '/api/profiles/Mine/activate');
    assert.equal((await get('/api/status')).active_profile, 'Mine');
    assert.equal((await s.answer('DELETE', '/api/profiles/Mine')).status, 400, 'not the one that runs');
    await send('POST', '/api/profiles/Mine/rename', { to: 'Ours' });
    assert.ok((await get('/api/profiles')).profiles.includes('Ours'));
    assert.equal((await s.answer('POST', '/api/profiles/Ours/rename', { to: 'Night' })).status, 409);
    await send('POST', '/api/profiles/Night/activate');
    await send('DELETE', '/api/profiles/Ours');
    assert.equal((await s.answer('GET', '/api/profiles/Ours')).status, 404);
  });

  test('fans: a fixed speed turns that fast after a while, a curve moves those that follow it', async () => {
    const { send, get, clock } = await open();
    const fan = async (/** @type {string} */ channel) => (await get('/api/fans')).channels.find((/** @type {any} */ c) => c.device === 'virtual:hub' && c.channel === channel);
    const before = await fan('port1');
    const set = await send('PUT', '/api/fans/virtual%3Ahub/port1', { mode: 'fixed', duty: 90 });
    assert.deepEqual([set.config.mode, set.config.duty], ['fixed', 90]);
    clock.now += 30;
    const [port1] = (await get('/api/fans')).channels;
    assert.equal(port1.duty, 90);
    assert.ok(before.rpm < 1700);
    const curve = (await get('/api/fans')).curves[0];
    await send('PUT', `/api/fans/curves/${curve.id}`, { points: [[80, 100], [20, 100]] });
    assert.deepEqual((await get('/api/fans')).curves[0].points, [[20, 100], [80, 100]], 'sorted');
    assert.equal((await fan('port2')).duty, 100);
    assert.equal((await fan('port1')).duty, 90, 'it no longer follows the curve');
  });

  test('Home, the appearance and the language', async () => {
    const { s, send, get } = await open();
    /** @type {any[]} */
    const told = [];
    s.tell = (m) => told.push(m?.type);
    await send('PUT', '/api/appearance', { mode: 'dark', language: 'de' });
    const a = await get('/api/appearance');
    assert.deepEqual([a.mode, a.language], ['dark', 'de']);
    const { dashboards } = await get('/api/dashboards');
    await send('PUT', '/api/dashboards', { version: 1, dashboards: dashboards.filter((/** @type {any} */ d) => d.id !== 'pc') });
    assert.ok(!(await get('/api/dashboards')).dashboards.some((/** @type {any} */ d) => d.id === 'pc'));
    assert.deepEqual(told, ['appearance', 'dashboards'], 'open pages hear of it');
  });

  test('opened from a page in another language: in that one, and kept', async () => {
    const store = storage();
    const language = async (/** @type {string | null} */ asked) => (await (await open(store, asked)).get('/api/appearance')).language;
    await (await open(store)).send('PUT', '/api/appearance', { language: 'fr' });
    assert.deepEqual([await language(null), await language('de'), await language(null)], ['fr', 'de', 'de']);
  });

  test('the screens move from picture to picture: gauges glide, dots turn evenly, graphs slide', async () => {
    const { s } = await open(), presets = JSON.parse(await read('lcd-presets.json')).presets, size = { width: 480, height: 480, round: false };
    /** The largest step of what `of` reads from the picture, in 10 seconds of 30 pictures each. @param {string} id @param {(svg: string) => number[]} of */
    const step = (id, of) => {
      const { layout } = presets.find((/** @type {any} */ p) => p.id === id);
      let most = 0, was = /** @type {number[]} */ ([]);
      for (let i = 0; i < 300; i++) {
        const t = OPENED + 5 + i / 30, now = of(drawLayout(layout, size, s.readings.drawn(t), new Date(t * 1000)));
        assert.ok(now.length > 0);
        for (const [k, v] of was.entries()) most = Math.max(most, Math.abs(now[k] - v));
        was = now;
      }
      return most;
    };
    const dots = step('square_orbit', (svg) => [...svg.matchAll(/<circle cx="([\d.]+)" cy="([\d.]+)"/g)].flatMap((m) => [Number(m[1]), Number(m[2])]));
    assert.ok(dots > 0.5 && dots < 8, `a dot moves ${dots} px`);
    const ends = step('square_coolant', (svg) => [...svg.matchAll(/ d="M[\d.]+ ([\d.]+)L[^"Z]*"/g)].map((m) => Number(m[1])));
    assert.ok(ends < 4, `a graph's end moves ${ends} px`);
    const rings = step('square_gauges', (svg) => [...svg.matchAll(/A[\d.]+ [\d.]+ 0 \d \d ([\d.]+) ([\d.]+)"/g)].flatMap((m) => [Number(m[1]), Number(m[2])]));
    assert.ok(rings > 0 && rings < 4, `a gauge moves ${rings} px`);
  });

  test('a screen’s picture is drawn as the service draws it: in its font, and a gauge’s colours along the whole gauge', () => {
    const source = { now: { v: 50 }, eased: () => 50, past: () => 50, turned: () => 0 };
    const colors = [{ pos: 0, color: '#ff0000' }, { pos: 1, color: '#0000ff' }];
    const svg = drawLayout({ elements: [
      { type: 'ring', value: 'v', center: [0.5, 0.5], radius: 0.4, gradient: true, colors },
      { type: 'bar', value: 'v', rect: [0.1, 0.9, 0.8, 0.05], gradient: true, colors },
      { type: 'text', text: 'CPU', pos: [0.5, 0.5], font: 'bold' },
    ] }, { width: 200, height: 200, round: false }, source, new Date(0));
    assert.match(svg, /<style>@font-face\{font-family:"Candela Screen";src:url\(data:font\/woff2;base64,/);
    assert.match(svg, /font-family="&#34;Candela Screen&#34;, sans-serif"/);
    // Half full: the ring's pieces run from red to blue over all of it, and the mask shows half of them.
    const strokes = [...svg.matchAll(/<g mask="url\(#m\d+\)">(.*?)<\/g>/g)][0][1].match(/stroke="(#[0-9a-f]{6,8})"/g) ?? [];
    assert.ok(strokes.length > 50);
    assert.match(strokes[0], /#f[0-9a-f]000[0-9a-f]"/);
    assert.match(String(strokes.at(-1)), /#0[0-9a-f]00f[0-9a-f]"/);
    // The bar's gradient spans its track, not only the filled half.
    assert.match(svg, /<linearGradient id="g\d+" gradientUnits="userSpaceOnUse" x1="20" y1="185" x2="180" y2="185">/);
    // Bold is a thin line of the text's own colour around each letter.
    assert.match(svg, /<text [^>]*stroke-width="[\d.]+" stroke-linejoin="round"[^>]*stroke="#/);
  });

  test('a screen’s dashboard: its picture changes', async () => {
    const { s, send } = await open();
    const picture = async () => (await s.answer('GET', '/api/lcds/virtual_lcd%3Aaio/preview')).body.replace(/>\d+</g, '');
    const before = await picture();
    const other = JSON.parse(await read('lcd-presets.json')).presets.at(-1).id;
    await send('PATCH', '/api/lcds/virtual_lcd%3Aaio', { mode: 'dashboard', layout: other });
    assert.match(await picture(), /^<svg/);
    assert.notEqual(await picture(), before);
  });
});

describe('the on-screen display', () => {
  const texts = (/** @type {string} */ svg) => [...svg.matchAll(/>([^<>]+)<\/text>/g)].map((m) => m[1]);
  const main = '/api/osd/layers/main/picture?scale=2';

  test('what a layer shows: its values, their order, labels, colours and rules', async () => {
    const { s, get, send } = await open(), settings = (await get('/api/osd')).settings;
    const layer = async (/** @type {any} */ change) => { await send('PUT', '/api/osd', { layers: settings.layers.map((/** @type {any} */ l) => (l.id === 'main' ? { ...l, ...change } : l)) }); return s.answer('GET', main); };
    assert.deepEqual(texts((await s.answer('GET', main)).body).filter((x) => /^[A-Z]{3}$/.test(x)), ['FPS', 'GPU', 'CPU', 'RAM']);
    const hot = { metric: 'gpu_temp', label: 'Card', style: { value_color: '#00ff00' }, rules: [{ op: '>', value: 1, style: { value_color: '#ff0000' } }] };
    let p = await layer({ metrics: [hot, { signal: 'wt.speed', label: 'Speed', unit: 'km/h', decimals: 0 }] });
    assert.deepEqual(texts(p.body).filter((x) => /^[A-Za-z/]+$/.test(x)), ['Card', 'Speed', 'km/h']);
    assert.match(p.body, /#ff0000/, 'the rule holds');
    assert.doesNotMatch(p.body, /#00ff00/);
    p = await layer({ metrics: [{ ...hot, rules: [{ ...hot.rules[0], value: 200 }] }] });
    assert.match(p.body, /#00ff00/, 'it doesn’t');
    const size = (/** @type {any} */ x) => x.headers['X-Candela-Size'].split('x').map(Number), rows = size(await layer({ metrics: ['fps', 'gpu_temp', 'cpu_temp'] })), line = size(await layer({ metrics: ['fps', 'gpu_temp', 'cpu_temp'], line: true }));
    assert.ok(line[0] > rows[0] && line[1] < rows[1], 'one line is wide and low');
    assert.match(p.body, /^<svg [^>]*width="\d/);
  });

  test('every kind of layer and every background is drawn', async () => {
    const { s, get, send } = await open(), { layers } = (await get('/api/osd')).settings;
    for (const edge of ['none', 'outline', 'shadow']) for (const plate of [true, false]) {
      await send('PUT', '/api/osd', { layers: layers.map((/** @type {any} */ l) => ({ ...l, windows: 'all', metrics: l.kind === 'metrics' ? ['frame_graph', 'fps_low_1', ...l.metrics] : [], background: { ...l.background, plate, edge, border_width: 1 } })) });
      for (const { id } of layers) {
        const p = await s.answer('GET', `/api/osd/layers/${id}/picture`);
        assert.doesNotMatch(p.body, /NaN|undefined|Infinity/, `${id} ${edge} ${plate}`);
        assert.equal(p.body.includes('url(#'), edge !== 'none');
      }
    }
  });

  test('a group: its layers one under the other, their places, and none that is off', async () => {
    const { s, get, send } = await open(), { layers } = (await get('/api/osd')).settings;
    const group = { id: 'left', name: 'Left', direction: 'down', gap: 8 }, inside = layers.map((/** @type {any} */ l) => ({ ...l, enabled: l.kind !== 'volume', group: 'left', background_from: 'group' }));
    await send('PUT', '/api/osd', { groups: [group, { id: 'sub', parent: 'left' }], layers: inside.map((/** @type {any} */ l) => (l.kind === 'now_playing' ? { ...l, group: 'sub' } : l)) });
    const parts = (await s.answer('GET', '/api/osd/groups/left/picture')).headers['X-Candela-Parts'].split(';').map((/** @type {string} */ p) => p.split(' '));
    assert.deepEqual(parts.map((/** @type {string[]} */ p) => p[0]), ['main', 'group:sub', 'now_playing', 'notifications']);
    assert.ok(Number(parts[1][2]) >= Number(parts[0][2]) + Number(parts[0][4]) + 8);
    assert.equal((await s.answer('PUT', '/api/osd', { layers: [{ id: 'x', group: 'gone' }] })).body.error, 'there is no group "gone"');
    assert.equal((await s.answer('PUT', '/api/osd', { colour: 1 })).body.error, 'unknown setting "colour"');
  });

  test('on the screen: for a few seconds, while it is on, and the volume as it changes', async () => {
    const { s, clock, send, store } = await open(), screen = { width: 1360, height: 720 }, keys = async () => (await s.overlays(screen)).map((l) => l.key);
    assert.deepEqual(await keys(), [], 'off');
    await send('POST', '/api/osd/preview', { seconds: 6 });
    assert.deepEqual(await keys(), ['main', 'notifications']);
    const [{ rect }, note] = await s.overlays(screen);
    assert.deepEqual([rect.x, rect.y], [16, 16]);
    assert.equal(note.rect.x + note.rect.width, 1360 - 16);
    clock.now += 7;
    assert.deepEqual(await keys(), []);
    const { layers } = (await s.osd()).settings;
    await send('PUT', '/api/osd', { enabled: true, layers: layers.map((/** @type {any} */ l) => ({ ...l, enabled: true })) });
    assert.deepEqual(await keys(), ['main'], 'the others have nothing to show');
    await send('POST', '/api/quick', { action: 'volume', value: 0.7 });
    assert.deepEqual(await keys(), ['main', 'volume']);
    s.osdHidden = true;
    assert.deepEqual(await keys(), []);
    assert.equal((await open(store)).s.state.osd.enabled, true, 'kept');
  });
});

describe('hotkeys', () => {
  const L = { code: 'KeyL', ctrl: true, alt: true, shift: false, win: false };

  test('one is added, does its action when it is pressed, and says so', async () => {
    const { s, clock, get, send } = await open(), had = (await get('/api/hotkeys')).hotkeys.length;
    const free = await send('POST', '/api/hotkeys/check', { code: 'F9', ctrl: true, alt: true, shift: false, win: false });
    assert.deepEqual([free.key, free.problem, free.used_by], ['Ctrl+Alt+F9', null, null]);
    assert.equal((await send('POST', '/api/hotkeys/check', { ...L, ctrl: false, alt: false })).problem, 'types');
    const added = await send('POST', '/api/hotkeys', { key: 'Ctrl+Alt+F9', do: { action: 'volume', value: 0.7 } });
    assert.equal(added.hotkeys.length, had + 1);
    assert.equal(added.hotkeys.at(-1).state, 'works');
    assert.equal(press(s, { ...L, code: 'F9' }), true);
    assert.equal(s.state.volume.level, 0.7);
    assert.equal((await get('/api/hotkeys')).hotkeys.at(-1).last.ok, true);
    assert.deepEqual((await s.overlays({ width: 1360, height: 720 })).map((l) => l.key), ['note'], 'the display is off');
    clock.now += 3;
    assert.deepEqual(await s.overlays({ width: 1360, height: 720 }), []);
    assert.equal((await s.answer('POST', '/api/hotkeys', { key: 'Ctrl+Alt+F9', do: { action: 'mute' } })).status, 409);
    assert.equal((await send('POST', '/api/hotkeys', { key: 'Ctrl+Alt+F9', do: { action: 'mute' }, replace: true })).hotkeys.length, had + 1);
  });

  test('off, or while the page asks for a key: nothing', async () => {
    const { s, clock, send } = await open();
    const { id } = (await send('POST', '/api/hotkeys', { key: 'Ctrl+Alt+F9', do: { action: 'volume', value: 0.7 } })).hotkeys.at(-1);
    await send('POST', '/api/hotkeys/pause', { seconds: 5 });
    assert.equal(press(s, { ...L, code: 'F9' }), false);
    clock.now += 6;
    await send('PATCH', `/api/hotkeys/${id}`, { on: false });
    assert.equal(press(s, { ...L, code: 'F9' }), false);
    await send('PATCH', `/api/hotkeys/${id}`, { on: true });
    assert.equal(press(s, { ...L, code: 'F9' }), true);
    assert.equal((await s.answer('DELETE', '/api/hotkeys/k99')).status, 404);
  });
});

test('an alert goes off by the moving values, shows everywhere and ends', async () => {
  const { s, clock, get, send } = await open(), rule = { name: 'Warm', when: 'above', signal: 'gpu.temp', limit: 20, for_s: 3, hysteresis: 2 };
  const { alert } = await send('POST', '/api/alerts', rule), state = async () => (await get('/api/alerts')).alerts.find((/** @type {any} */ a) => a.id === alert.id).state;
  assert.equal(await state(), 'waiting');
  clock.now += 4;
  assert.equal(await state(), 'on');
  const { active } = (await s.live(1)).alerts;
  assert.match(active[0].text, /^GPU temperature at \d+(\.\d)? °C, above 20 °C for 3 s$/);
  await send('PUT', '/api/osd', { enabled: true });
  assert.ok((await s.overlays({ width: 1360, height: 720 })).some((l) => l.key === 'notifications' && l.svg.includes('Warm')));
  await send('PUT', `/api/alerts/${alert.id}`, { ...rule, for_s: 5, power: 'shutdown', countdown_s: 30, profile: 'Night' });
  assert.equal(await state(), 'waiting', 'a changed rule starts over');
  clock.now += 6;
  assert.deepEqual([(await s.live(1)).alerts.countdown.left_s, s.state.selected], [30, 'Night']);
  assert.equal((await send('POST', '/api/alerts/cancel')).cancelled, true);
  assert.equal((await s.live(1)).alerts.countdown, null);
  await send('PUT', `/api/alerts/${alert.id}`, { ...rule, limit: 200 });
  assert.equal(s.state.selected, 'Default', 'and the profile before is back');
  assert.deepEqual((await get('/api/alerts')).log.slice(0, 4).map((/** @type {any} */ l) => l.what), ['ended', 'cancelled', 'countdown', 'started']);
  assert.equal(await state(), 'ok');
  assert.equal((await s.answer('POST', '/api/alerts', rule)).status, 400, 'the name is taken');
  await send('DELETE', `/api/alerts/${alert.id}`);
  assert.equal((await get('/api/alerts')).alerts.some((/** @type {any} */ a) => a.id === alert.id), false);
});

test('an alert’s reading is said in the visitor’s language, with the values that move here', async () => {
  const { s, get } = await open(), said = async () => Object.fromEntries((await get('/api/alerts')).alerts.map((/** @type {any} */ a) => [a.signal, a.value_text]));
  const before = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  try {
    Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { languages: ['en'], language: 'en' } });
    const en = await said(), amps = s.readings.signals(s.now())['gpu.pin_current_max'];
    assert.match(en['gpu.pin_current_max'], /^pin \d, [\d.]+ A$/);
    assert.equal(en['gpu.pin_current_max'].split(', ')[1], `${Number(amps.toFixed(1))} A`);
    assert.deepEqual([en['gpu.pins_idle'], en['disk.fault']], ['All 6 pins carry current', 'All drives fine']);
    assert.match(en['disk.temp_load'], /^Demo NVMe SSD 2TB, \d+ °C of 82 °C$/);
    assert.match(en['battery.lowest'], /^ROG Harpe II Extreme Edition 20, \d+ %$/);
    Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { languages: ['de'], language: 'de' } });
    const de = await said();
    assert.deepEqual([de['gpu.pins_idle'], de['disk.fault']], ['Alle 6 Pins führen Strom', 'Alle Laufwerke in Ordnung']);
    assert.match(de['disk.temp_load'], /^Demo NVMe SSD 2TB, \d+ °C von 82 °C$/);
  } finally {
    if (before) Object.defineProperty(globalThis, 'navigator', before);
  }
});

describe('the graphics card', () => {
  const CARD = '/api/gpu/demo%3Agpu0', power = (/** @type {any} */ d) => d.signals['gpu.power'];

  test('a change is on trial, moves the readings and comes back by itself', async () => {
    const { s, clock, get, send } = await open(), limit = async () => (await get('/api/gpu')).gpus[0].power_limit;
    const { default: usual } = await limit();
    while (power(await get('/api/signals')) < 440) clock.now += 5;
    const before = power(await get('/api/signals'));
    const a = await send('PUT', CARD, { power_limit_w: 400, confirm_s: 15 });
    assert.deepEqual([a.ok, a.trial.seconds_left, a.gpu.power_limit.current], [true, 15, 400]);
    const now = power(await get('/api/signals'));
    assert.ok(now <= 400, `${before} W, then ${now} W`);
    assert.ok((await get('/api/gpu')).trials['demo:gpu0'].seconds_left <= 15);
    assert.equal((await s.answer('PUT', CARD, { power_limit_w: 450 })).status, 409);
    clock.now += 16;
    assert.equal((await limit()).current, usual);
    assert.ok(power(await get('/api/signals')) > 320);
    assert.equal((await s.answer('POST', `${CARD}/keep`)).status, 409, 'too late');
  });

  test('one power limit and one memory temperature: the sensors say what the card says', async () => {
    const { clock, get, send } = await open(), LIMIT = 'sensor:nvml/pci-1-0-0/power_limit';
    const card = async () => (await get('/api/gpu')).gpus[0];
    for (let i = 0; i < 4; i++, clock.now += 47) {
      const { power_limit, live } = await card(), hottest = Math.max(...live.vram_sensors.map((/** @type {any} */ x) => x.c));
      assert.equal((await get('/api/signals')).signals[LIMIT], power_limit.current);
      assert.equal((await get('/api/sensors')).readings.find((/** @type {any} */ r) => r.id === 'nvml/pci-1-0-0/power_limit').value, power_limit.current);
      assert.equal(hottest, live.vram_temp_c, `the hottest of ${JSON.stringify(live.vram_sensors)}`);
      assert.equal(live.vram_sensors.length, 8);
    }
    await send('PUT', CARD, { power_limit_w: 450, confirm_s: 15 });
    assert.equal((await get('/api/signals')).signals[LIMIT], 450, 'a limit set on the card');
  });

  test('kept: still there the next time, and gone with a reset', async () => {
    const { store, send, s } = await open();
    await send('PUT', CARD, { core_offset_mhz: 120, confirm_s: 15 });
    await send('POST', `${CARD}/keep`);
    const again = await open(store);
    const { core_offset: offset } = (await again.get('/api/gpu')).gpus[0];
    assert.deepEqual([offset.current, offset.saved, offset.changed], [120, 120, true]);
    await again.send('POST', `${CARD}/reset`);
    assert.equal((await again.get('/api/gpu')).gpus[0].core_offset.changed, false);
    assert.equal((await s.answer('PUT', CARD, { core_offset_mhz: 99999 })).status, 400);
    assert.equal((await s.answer('PUT', CARD, { nonsense: 1 })).body.error, 'unknown setting "nonsense"');
  });

  test('presets: saved from what is set, applied, renamed, deleted', async () => {
    const { send, get } = await open();
    await send('PUT', CARD, { power_limit_w: 450 });
    const { preset } = await send('POST', `${CARD}/presets`, { name: 'Quiet evenings', current: true });
    assert.equal(preset.values.power_limit_w, 450);
    await send('POST', `${CARD}/presets/default/apply`, {});
    assert.notEqual((await get('/api/gpu')).gpus[0].power_limit.current, 450);
    await send('POST', `${CARD}/presets/${preset.id}/apply`, {});
    assert.equal((await get('/api/gpu')).gpus[0].power_limit.current, 450);
    assert.equal((await send('PUT', `${CARD}/presets/${preset.id}`, { name: 'Late' })).preset.name, 'Late');
    assert.equal((await send('DELETE', `${CARD}/presets/${preset.id}`)).presets.some((/** @type {any} */ p) => p.name === 'Late'), false);
  });
});

describe('device capture', () => {
  test('a recording: only what the maker’s app sends, and what each step changed', async () => {
    const { s, clock, get, send } = await open(), app = s.capture;
    const [hub] = (await get('/api/capture/devices')).devices;
    assert.equal(hub.known, false);
    app.colour('#00ff00'); // before the start: not in it
    await send('POST', '/api/capture/start', { devices: [hub.id], note: 'Hub app 1.0' });
    app.open(true);
    clock.now += 2;
    await send('POST', '/api/capture/step', { label: 'all lights red' });
    app.colour('#ff0000');
    clock.now += 2;
    await send('POST', '/api/capture/step', { label: 'fan 1 to 50 %' });
    for (const v of [35, 40, 50]) app.speed(v);
    clock.now += 2;
    const live = (await get('/api/capture/status')).running.live;
    assert.deepEqual([live.step, live.steps, live.elapsed_us], ['fan 1 to 50 %', 2, 6_000_000]);
    const { id } = (await send('POST', '/api/capture/stop')).session;
    assert.equal((await get('/api/capture/status')).running, null);
    const got = await get(`/api/capture/sessions/${id}?limit=100`);
    assert.deepEqual(got.changes.map((/** @type {any} */ c) => [c.label, ...c.changes.map((/** @type {any} */ x) => x.text)]), [
      ['all lights red', 'feature report 04, byte 2: 00 → FF (0 → 255; 0 % → 100 % of 255); byte 3: FF → 00 (255 → 0; 100 % → 0 % of 255)'],
      ['fan 1 to 50 %', 'feature report 03, byte 2: 1E → 32 (30 → 50, as in the label, 4 values)'],
    ]);
    assert.ok(got.changes.every((/** @type {any} */ c) => c.volatile.length === 1), 'the counter is named, but as no change');
    // The page's own check: all packets are given, and a step's belong to it.
    assert.equal(got.packets.length, got.packets_total);
    assert.deepEqual(got.packets.filter((/** @type {any} */ p) => p.step === 0 && p.report_id === 4).map((/** @type {any} */ p) => p.data), ['0400ff0000000000']);
  });

  test('sent in: an issue with the steps in it, for this project', async () => {
    const { s, clock, get, send } = await open();
    await send('POST', '/api/capture/start', { devices: ['ffff:0001@001-3'] });
    s.capture.open(true);
    clock.now += 1;
    await send('POST', '/api/capture/step', { label: 'nothing' });
    clock.now += 3;
    const { id } = (await send('POST', '/api/capture/stop')).session, { send: issue } = await get(`/api/capture/sessions/${id}`);
    const url = new URL(issue.url);
    assert.match(url.origin + url.pathname, /^https:\/\/github\.com\/[^/]+\/candela\/issues\/new$/);
    assert.equal(url.searchParams.get('body'), issue.body);
    assert.match(issue.body, /1\. nothing\n {3}nothing changed/);
    await send('DELETE', `/api/capture/sessions/${id}`);
    assert.deepEqual((await get('/api/capture/sessions')).sessions, []);
  });

  test('what can’t be done is refused as the service does it', async () => {
    const { s, send } = await open(), status = async (/** @type {string} */ path, /** @type {any} */ body = {}) => (await s.answer('POST', path, body)).status;
    assert.deepEqual([await status('/api/capture/start'), await status('/api/capture/step', { label: 'x' }), await status('/api/capture/stop')], [400, 409, 409]);
    await send('POST', '/api/capture/start', { devices: ['ffff:0001@001-3'] });
    assert.deepEqual([await status('/api/capture/start', { devices: ['ffff:0001@001-3'] }), await status('/api/capture/step', { label: ' ' })], [409, 400]);
  });
});

describe('sound', () => {
  const at = (/** @type {any} */ d, /** @type {string} */ id) => [...d.microphones, ...d.outputs].find((x) => x.id === id);

  test('the microphone’s effects run; a preset, a strength and a value of one’s own', async () => {
    const { s, send, get, store } = await open(), mic = 'demo-in-mic';
    const first = at(await get('/api/micfx'), mic);
    assert.deepEqual([first.enabled, first.preset, first.noise_strength, first.plugin.state], [true, 'clean_voice', 'medium', 'running']);
    let now = at(await send('PATCH', '/api/micfx', { microphone: mic, preset: 'broadcast' }), mic);
    assert.deepEqual([now.preset, now.settings.compressor.ratio, now.enabled], ['broadcast', 3, true]);
    now = at(await send('PATCH', '/api/micfx', { microphone: mic, noise_strength: 'high' }), mic);
    assert.deepEqual([now.preset, now.noise_strength, now.settings.noise.reduction_db], [null, 'high', 40]);
    now = at(await send('PATCH', '/api/micfx', { microphone: mic, settings: { noise: { reduction_db: 30 } } }), mic);
    assert.deepEqual([now.noise_strength, now.settings.noise.pause_db], ['custom', 40]);
    now = at(await send('PATCH', '/api/micfx', { microphone: mic, preset: 'clean_voice' }), mic);
    assert.deepEqual(now.settings, first.settings, 'a preset puts every value back');
    await send('PATCH', '/api/micfx', { microphone: mic, enabled: false });
    assert.equal((await get(`/api/micfx/listeners?microphone=${mic}`)).programs[0].through, 'effects_off');
    assert.equal(at(await (await open(store)).get('/api/micfx'), mic).enabled, false, 'still so the next time');
    assert.equal((await s.answer('PATCH', '/api/micfx', { microphone: 'none', enabled: true })).status, 400);
    assert.equal((await s.answer('PATCH', '/api/micfx', { microphone: mic, preset: 'night' })).status, 400, 'an output’s preset');
  });

  test('every preset the page offers has its values, on every device of its kind', async () => {
    const { send, get } = await open(), fx = await get('/api/micfx');
    for (const [key, list, presets] of /** @type {[string, any[], any[]][]} */ ([['microphone', fx.microphones, fx.presets], ['output', fx.outputs, fx.output_presets]])) {
      for (const { id } of presets) for (const d of list) assert.equal(at(await send('PATCH', '/api/micfx', { [key]: d.id, preset: id }), d.id).preset, id);
    }
  });

  test('the plugin goes on another device and off again', async () => {
    const { send } = await open(), out = 'demo-out-speakers';
    const on = await send('POST', '/api/micfx/plugin', { output: out, action: 'add' });
    assert.deepEqual([on.job.result, at(on, out).plugin.state, at(on, out).plugin.noise], ['done', 'running', null]);
    assert.equal(at(await send('POST', '/api/micfx/plugin', { output: out, action: 'remove' }), out).plugin.added, false);
    assert.equal(at(await send('POST', '/api/micfx/plugin', { microphone: 'demo-in-mic', action: 'remove' }), 'demo-in-mic').plugin.state, 'not_added');
  });

  test('a program’s volume; not where it plays', async () => {
    const { s, send, get } = await open();
    assert.deepEqual((await send('PATCH', '/api/audio/apps/spotify.exe', { volume: 0.3 })).program.volume, 0.3);
    const p = (await get('/api/audio/apps')).programs.find((/** @type {any} */ x) => x.exe === 'spotify.exe');
    assert.deepEqual([p.volume, p.heard, p.muted], [0.3, 0.3, false]);
    assert.equal((await s.answer('PATCH', '/api/audio/apps/spotify.exe', { output: 'demo-out-headset' })).status, 400);
    assert.equal((await s.answer('PATCH', '/api/audio/apps/none.exe', { volume: 1 })).status, 409);
  });
});

test('a profile keeps the monitors and mice it sets, also when its lighting is saved, and after a reload', async () => {
  const { send, get, store } = await open();
  const displays = { 'demo-display-1': { hdr: true, brightness: 60 } }, devices = { 'virtual:mouse': { dpi_1: 1600 } };
  const put = await send('PUT', '/api/profiles/Default/settings', { displays });
  assert.deepEqual(put.displays, displays);
  await send('PUT', '/api/profiles/Default/settings', { devices });
  await send('PUT', '/api/profiles/Default', await get('/api/profiles/Default'));
  const back = await get('/api/profiles/Default/settings');
  assert.deepEqual([back.displays, back.devices], [displays, devices]);
  const again = await open(store);
  assert.deepEqual((await again.get('/api/profiles/Default/settings')).devices, devices);
});

test('a screen’s layout and a theme of one’s own are saved and read back', async () => {
  const { s, send, get, store } = await open();
  const layout = { elements: [{ type: 'text', text: 'Hello', x: 10, y: 10 }] };
  await send('PATCH', '/api/lcds/virtual_lcd%3Aaio', { layout });
  assert.deepEqual((await get('/api/lcds/virtual_lcd%3Aaio')).settings.layout, layout);
  const theme = { name: 'Mine', type: 'light', colors: { 'editor.background': '#ffffff', foreground: '#111111' }, candela: { css: '.x { color: red; }' } };
  const saved = await send('PUT', '/api/themes/mine', theme);
  assert.deepEqual([saved.id, saved.origin, saved.css, saved.css_text], ['mine', 'user', true, undefined]);
  const again = await open(store);
  assert.ok((await again.get('/api/themes')).themes.some((/** @type {any} */ t) => t.id === 'mine'));
  assert.equal((await again.get('/api/themes/mine')).name, 'Mine');
  assert.equal((await again.s.answer('GET', '/api/themes/mine/css')).body, '.x { color: red; }');
  assert.equal((await s.answer('PUT', '/api/themes/candela-dark', theme)).status, 403);
  await send('DELETE', '/api/themes/mine');
  assert.equal((await s.answer('GET', '/api/themes/mine')).status, 404);
});

test('the rest is refused in one sentence, and nothing is kept', async () => {
  const { s, store } = await open();
  for (const [method, path, body] of /** @type {[string, string, any?][]} */ ([
    ['POST', '/api/update/check'], ['POST', '/api/update/install'], ['POST', '/api/shutdown'], ['POST', '/api/admin'], ['POST', '/api/rescan'],
    ['POST', '/api/setup/import', {}], ['POST', '/api/lighting/import', {}], ['POST', '/api/lcd/pictures?name=x'], ['PUT', '/api/modules/micfx', { installed: true }],
    ['POST', '/api/gpu-tune/start', {}], ['POST', '/api/gpu-test/start', {}],
    ['PUT', '/api/profiles/Default/settings', { gpu: { 'demo:gpu0': { preset: 'x' } } }], ['PATCH', '/api/settings', { hid: false }], ['PATCH', '/api/settings', { brightness: 0.1, bind: '0.0.0.0:7733' }],
    ['PATCH', '/api/audio/apps/spotify.exe', { tag: 'music' }], ['POST', '/api/micfx/measure', { microphone: 'demo-in-mic' }], ['POST', '/api/micfx/test-recording', { microphone: 'demo-in-mic' }],
  ])) {
    assert.deepEqual(await s.answer(method, path, body), { status: 400, body: { error: NOT_HERE, demo: true }, refused: true }, `${method} ${path}`);
  }
  assert.equal(store.getItem(KEY), null);
  // Marked as the demo's own, which a page says calmly.
  assert.deepEqual(await s.answer('GET', '/api/no/such'), { status: 404, body: { error: NOT_HERE, demo: true } });
  assert.deepEqual(s.unknown, ['/api/no/such']);
  // A made-up report and the version list are there to look at.
  assert.equal((await s.answer('GET', '/api/report')).body.sections[0].id, 'versions');
  assert.equal((await s.answer('GET', '/api/update/versions')).body.versions.length, 1);
});

describe('it moves', () => {
  test('the common names are the readings the service takes them from', async () => {
    const { readings } = JSON.parse(await read('history-readings.json'));
    for (const [name, id] of Object.entries(COMMON)) {
      const r = readings.find((/** @type {any} */ x) => x.name === name);
      if (r?.from) assert.ok(r.from.includes(id), `${name} is ${r.from}, not ${id}`);
    }
  });

  test('LibreHardwareMonitor’s readings are in the units the service gives them in', async () => {
    const { readings } = JSON.parse(await read('sensors.json')), made = readingsAt(RECORDED_AT);
    const lhm = readings.filter((/** @type {any} */ r) => r.id.startsWith('lhm/') && r.value !== null);
    assert.ok(lhm.some((/** @type {any} */ r) => r.unit === 'Mbit/s'));
    for (const r of lhm) assert.ok(Math.abs(made[r.id] - r.value) <= 0.06 + Math.abs(r.value) * 0.01, `${r.id}: ${made[r.id]}, recorded ${r.value} ${r.unit}`);
  });

  test('the live value, the reading and the graph say the same', async () => {
    const { get } = await open();
    const { signals } = await get('/api/signals'), { readings } = await get('/api/sensors');
    const h = await get('/api/history?readings=gpu.temp,fan:virtual:hub/port1&from=-10m&points=600');
    assert.equal(readings.find((/** @type {any} */ r) => r.id === COMMON['gpu.temp']).value, signals['gpu.temp']);
    assert.equal(h.readings[0].v.at(-1), signals['gpu.temp']);
    assert.ok(new Set(h.readings[0].v).size > 5, 'the graph moves');
    assert.ok(h.readings[1].v.every((/** @type {number} */ v) => v > 300 && v < 2200));
  });

  test('every signal the service has, the demo has', async () => {
    const { get } = await open();
    const recorded = JSON.parse(await read('signals.json')).signals, { signals } = await get('/api/signals');
    assert.deepEqual(Object.keys(recorded).filter((k) => typeof signals[k] !== 'number'), []);
  });

  test('the game’s values are those Candela reads from it', async () => {
    const { get } = await open();
    const [wt] = (await get('/api/games')).games;
    assert.deepEqual(Object.keys(wt.values).sort(), wt.signals.map((/** @type {any} */ s) => s.name).filter((/** @type {string} */ n) => n in flightAt(OPENED)).sort());
    assert.ok(Object.keys(wt.values).length > 15);
  });

  test('the game sessions: their figures are those of the history over the same time', async () => {
    const { s, get } = await open();
    const { sessions } = await get('/api/sessions');
    assert.ok(sessions.length >= 6);
    assert.ok(sessions.every((/** @type {any} */ x, /** @type {number} */ i) => !i || x.end <= sessions[i - 1].begin), 'newest first, one after the other');
    assert.ok(sessions.every((/** @type {any} */ x) => x.end <= OPENED * 1000));
    assert.equal((await get('/api/sessions?game=aces&limit=2')).sessions.length, 2);
    assert.equal((await get('/api/sessions?game=other')).sessions.length, 0);
    const { session, previous } = await get(`/api/sessions/${sessions[1].id}`);
    assert.deepEqual([session.id, previous.id], [sessions[1].id, sessions[2].id]);
    const h = await get(`/api/history?readings=gpu.temp,gpu.power,game.fps&from=${session.begin}&to=${session.end}&points=300`);
    const avg = (/** @type {number} */ i) => { const v = h.readings[i].avg.filter((/** @type {any} */ x) => x !== null); return v.reduce((/** @type {number} */ a, /** @type {number} */ b) => a + b, 0) / v.length; };
    for (const [i, value] of [session.readings['gpu.temp'].avg, session.readings['gpu.power'].avg, session.frames.fps].entries()) {
      assert.ok(Math.abs(avg(i) - value) < value * 0.05, `${h.readings[i].name}: ${value}, in the history ${avg(i)}`);
    }
    assert.equal((await s.answer('GET', '/api/sessions/nope')).status, 404);
    for (const [method, path] of [['POST', '/api/sessions/start'], ['DELETE', '/api/sessions'], ['DELETE', `/api/sessions/${session.id}`]]) {
      const a = await s.answer(method, path, method === 'POST' ? { name: 'x' } : undefined);
      assert.ok(a.status >= 400 && a.body.error === NOT_HERE, `${method} ${path}: ${a.status}`);
    }
  });

  test('the once-a-second message', async () => {
    const { s, get } = await open();
    const m = await s.live(1);
    assert.equal(m.type, 'status');
    assert.deepEqual(m.devices.map((/** @type {any} */ d) => d.id), (await get('/api/devices')).map((/** @type {any} */ d) => d.id));
    assert.equal(m.fans.length, (await get('/api/fans')).channels.length);
    assert.ok(m.fans.every((/** @type {any} */ f) => f.rpm === null || f.rpm >= 0));
  });
});

describe('the lights', () => {
  test('every effect and reaction of the service is drawn', async () => {
    const { get, s } = await open(), about = await get('/api/effects');
    assert.deepEqual(about.effects.map((/** @type {any} */ e) => e.kind).filter((/** @type {string} */ k) => !DRAWN.includes(k)), []);
    for (const e of about.effects) {
      s.lights.setScene({ layers: [{ effect: { ...e.example, type: e.kind } }], reactions: [] });
      let lit = 0;
      for (let i = 0; i < 20; i++) { s.lights.step(0.1, s.readings.signals(OPENED + i / 10)); lit += s.lights.frame().some((v) => v > 0) ? 1 : 0; }
      assert.ok(lit > 0, `${e.kind} shows something`);
    }
    for (const r of about.reactions) {
      s.lights.setScene({ layers: [], reactions: [{ event: 'x.*', effect: { ...r.example, type: r.kind, duration_ms: 900 } }] });
      assert.equal(s.lights.event('x.now'), 1);
      let lit = 0;
      for (let i = 0; i < 8; i++) { s.lights.step(0.05, {}); lit += s.lights.frame().some((v) => v > 0) ? 1 : 0; }
      assert.ok(lit > 0, `${r.kind} shows something`);
    }
  });

  test('find this device: plain colours for a while', async () => {
    const { s, send } = await open();
    await send('POST', '/api/devices/virtual%3Aram1/highlight', { fill: '#000000', ranges: [{ start: 1, color: '#ffffff' }], ms: 150 });
    assert.deepEqual(ledsOf(s, 'virtual:ram1').slice(0, 9), [0, 0, 0, 255, 255, 255, 0, 0, 0]);
    ledsOf(s, 'virtual:ram1');
    assert.notDeepEqual(ledsOf(s, 'virtual:ram1').slice(0, 9), [0, 0, 0, 255, 255, 255, 0, 0, 0]);
  });

  test('a device without LEDs, and no layer at all', () => {
    const lights = new Lights({ devices: [{ id: 'a', led_start: 0, zones: [] }], leds: [] }, []);
    lights.setScene({ layers: [{ effect: { type: 'solid', color: '#ffffff' } }], reactions: [] });
    lights.step(0.1, {});
    assert.equal(lights.frame().length, 0);
  });
});

describe('the live connection', () => {
  test('its messages are as the website reads them', () => {
    const frame = new Uint8Array(frameMessage(7, Uint8Array.of(1, 2, 3)));
    assert.deepEqual([...frame], [1, 7, 0, 0, 0, 1, 2, 3]);
    assert.deepEqual(gridOf([0, 0, 1, 0.5], [100, 100]), [96, 48]);
    const p = parseCanvasFrame(new Uint8Array(pictureMessage([0, 0, 1, 1], 2, 1, Uint8Array.of(1, 2, 3, 4, 5, 6))));
    assert.deepEqual([p?.cols, p?.rows, p?.view, [...p?.rgb ?? []]], [2, 1, [0, 0, 1, 1], [1, 2, 3, 4, 5, 6]]);
    assert.deepEqual([viewOf(null), viewOf([-1, 0, 2, 0.5]), viewOf([1, 1, 0, 0])], [[0, 0, 1, 1], [0, 0, 1, 0.5], [0, 0, 1, 1]]);
  });

  test('it opens, sends frames, the status and the picture asked for, and closes', async () => {
    const { s } = await open(), ws = new DemoSocket(Promise.resolve(s));
    /** @type {Record<string, number>} */
    const seen = {};
    ws.addEventListener('message', (e) => {
      const d = /** @type {MessageEvent} */ (e).data, what = typeof d === 'string' ? JSON.parse(d).type : new Uint8Array(d)[0];
      seen[what] = (seen[what] ?? 0) + 1;
    });
    await new Promise((ok) => ws.addEventListener('open', ok));
    ws.send(JSON.stringify({ type: 'canvas', on: true, view: [0, 0, 1, 1] }));
    await new Promise((ok) => setTimeout(ok, 400));
    assert.ok(seen[1] > 4 && seen[2] > 1 && seen.status === 1, JSON.stringify(seen));
    // A page without LEDs takes no colours.
    ws.send(JSON.stringify({ type: 'leds', on: false }));
    const { 1: frames, 2: pictures } = seen;
    await new Promise((ok) => setTimeout(ok, 200));
    assert.equal(seen[1], frames);
    assert.ok(seen[2] > pictures);
    ws.send(JSON.stringify({ type: 'leds', on: true }));
    await new Promise((ok) => setTimeout(ok, 100));
    assert.ok(seen[1] > frames);
    const closed = new Promise((ok) => ws.addEventListener('close', ok));
    ws.close();
    await closed;
    const before = seen[1];
    await new Promise((ok) => setTimeout(ok, 100));
    assert.equal(seen[1], before, 'nothing after it closed');
    assert.equal(s.tell, null);
  });
});

test('its words are there in every language of the website', () => {
  const names = (/** @type {any} */ w) => Object.entries(w).map(([k, v]) => (typeof v === 'string' ? k : [k, names(v)]));
  const texts = (/** @type {any} */ w) => Object.values(w).flatMap((v) => (typeof v === 'string' ? [v] : texts(v)));
  assert.deepEqual(Object.keys(WORDS).sort(), LANGUAGES.map((l) => l.id).sort());
  for (const w of Object.values(WORDS)) {
    assert.deepEqual(names(w), names(WORDS.en));
    assert.ok(texts(w).every((v) => v.trim()));
  }
});
