// Home's dashboard (docs/develop/website.md, "Home") in the whole website: with a
// pretend PC that has everything (processor and graphics card sensors, a
// WireView, memory, fans and a pump Candela runs, two lighting devices, a game,
// an alert) every section shows at 390, 1280, 1920 and 3840 px, with no page
// wider than the window and no card wider than its section; with nothing but
// the service, only Now shows (no empty grids, no made-up numbers).
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const GPU = 'NVIDIA GeForce RTX 4090';
/** The sensors, as `GET /api/signals` lists them. */
const SENSORS = [
  { name: 'sensor:hwmon/k10temp/temp1', hardware: 'AMD Ryzen 9 7950X3D', kind: 'temperature', label: 'Tctl', unit: '°C' },
  { name: 'sensor:nvml/gpu0/temp', hardware: GPU, kind: 'temperature', label: 'GPU core', unit: '°C' },
  { name: 'sensor:nvml/gpu0/clock_memory', hardware: GPU, kind: 'clock', label: 'Memory', unit: 'MHz' },
  { name: 'sensor:nvml/gpu0/power_limit', hardware: GPU, kind: 'power', label: 'Power limit', unit: 'W' },
  { name: 'sensor:nvml/gpu0/fan1_rpm', hardware: GPU, kind: 'fan', label: 'Fan 1', unit: 'RPM' },
  { name: 'sensor:nvml/gpu0/fan2_rpm', hardware: GPU, kind: 'fan', label: 'Fan 2', unit: 'RPM' },
  { name: 'sensor:system/mem/used', hardware: 'System memory', kind: 'data', label: 'Physical memory used', unit: 'GB' },
  { name: 'sensor:system/mem/available', hardware: 'System memory', kind: 'data', label: 'Physical memory available', unit: 'GB' },
  ...[1, 2, 3, 4, 5, 6].map((n) => ({ name: `sensor:wireview/A1/pin${n}_current`, hardware: 'WireView Pro II', kind: 'current', label: `12V pin ${n} current`, unit: 'A' })),
  { name: 'sensor:wireview/A1/pin1_voltage', hardware: 'WireView Pro II', kind: 'voltage', label: '12V pin 1 voltage', unit: 'V' },
];

/** The values now, by name. */
const VALUES = /** @type {Record<string, number>} */ ({
  'cpu.temp': 63, 'sensor:hwmon/k10temp/temp1': 63, 'cpu.load': 38, 'cpu.clock': 5400, 'cpu.power': 120,
  'gpu.temp': 62, 'sensor:nvml/gpu0/temp': 62, 'gpu.hotspot': 74, 'gpu.load': 69, 'gpu.power': 412, 'gpu.power_load': 69,
  'gpu.clock': 2805, 'gpu.fan': 42, 'mem.load': 33, coolant: 34.2, 'pc.power': 532, 'pc.power_measured': 0,
  'sensor:nvml/gpu0/clock_memory': 14001, 'sensor:nvml/gpu0/power_limit': 600,
  'sensor:nvml/gpu0/fan1_rpm': 1420, 'sensor:nvml/gpu0/fan2_rpm': 1410,
  'sensor:system/mem/used': 21.4, 'sensor:system/mem/available': 42.6,
  'sensor:wireview/A1/pin1_current': 5.6, 'sensor:wireview/A1/pin2_current': 5.9, 'sensor:wireview/A1/pin3_current': 6.1,
  'sensor:wireview/A1/pin4_current': 9.8, 'sensor:wireview/A1/pin5_current': 5.4, 'sensor:wireview/A1/pin6_current': 5.7,
  'sensor:wireview/A1/pin1_voltage': 12.08,
});

/** A fan or pump channel of `GET /api/fans`. @param {string} device @param {string} channel @param {string} kind @param {number} rpm */
const channel = (device, channel, kind, rpm) => ({
  device, channel, kind, rpm, duty: 45, state: 'running', has_rpm: true, name: channel, device_name: device,
  config: { mode: 'curve', preset: 'balanced' }, limits: { min_duty: 20, max_duty: 100 },
});

/** A lighting device of `GET /api/devices`. @param {string} id @param {string} kind @param {number} leds */
const device = (id, kind, leds) => ({
  id, name: id, linked: true, enabled: true, in_engine: true,
  info: { id, kind, name: id, driver: 'virtual' }, zones: [{ name: 'All', led_count: leds }],
});

/** The answers of a PC with everything Home shows, with `more` on top. @param {Record<string, unknown>} [more] */
function everything(more = {}) {
  const quick = (/** @type {{ query: URLSearchParams }} */ { query }) => ({
    lighting: true, brightness: 0.8, profile: 'Evening', profiles: ['Default', 'Evening'],
    cooling: 'balanced', cooling_profiles: [{ id: 'quiet', name: 'Quiet' }, { id: 'balanced', name: 'Balanced' }, { id: 'performance', name: 'Performance' }],
    sensors: (query.get('sensors') || '').split(',').filter(Boolean).map((name) => {
      const value = VALUES[name] ?? null;
      return { name, value, unit: '', text: value === null ? '—' : String(value) };
    }),
  });
  const history = (/** @type {{ query: URLSearchParams }} */ { query }) => {
    const names = (query.get('readings') || '').split(',').filter(Boolean);
    const now = Date.now();
    const t = Array.from({ length: 60 }, (_, k) => now - (59 - k) * 1000);
    return {
      from: t[0], to: now, step_s: 1, t,
      readings: names.filter((n) => n in VALUES).map((name) => ({ name, unit: '', v: t.map((_, k) => VALUES[name] * (1 + 0.05 * Math.sin(k / 4))) })),
    };
  };
  return pretend({
    '/api/status': { this_pc: true, version: '0.1.19', platform: 'test', alerts: { active: [{ id: 'a1', name: 'Wireless fan 3 stopped', text: '0 rpm at 38 % duty' }] } },
    '/api/signals': { catalog: [], sensors: SENSORS, signals: VALUES },
    '/api/quick': quick,
    '/api/history': history,
    '/api/history/events': { events: [{ kind: 'profile', t: Date.now() - 3600e3, text: 'Profile “Gaming” on', what: 'on' }] },
    '/api/fans': {
      channels: [
        channel('virtual:hub', 'port1', 'fan', 1240), channel('virtual:hub', 'port2', 'fan', 1236), channel('virtual:hub', 'port3', 'fan', 1251),
        channel('virtual:aio', 'pump', 'pump', 2840),
      ],
      sensors: [], presets: [],
      safety: { cpu_critical: 95, gpu_critical: 88, coolant_critical: 60 },
    },
    '/api/gpu': { gpus: [{ id: 'gpu0', name: GPU, vendor: 'nvidia' }], presets: { gpu0: [{ name: 'Default', builtin: true }, { name: 'Quiet' }] }, profile_presets: {} },
    '/api/games': { games: [{ id: 'cyberpunk', name: 'Cyberpunk 2077', status: { running: true } }] },
    '/api/devices': [device('virtual:keyboard', 'keyboard', 108), device('virtual:hub', 'fan', 140)],
    '/api/layout': { canvas: [100, 100], devices: [{ id: 'virtual:keyboard', led_start: 0 }, { id: 'virtual:hub', led_start: 108 }] },
    '/api/scene': { layers: [{ name: 'Aurora', enabled: true, effect: { type: 'rainbow_wave' } }], reactions: [], devices: {} },
    ...more,
  });
}

/**
 * Home's sections and their cards, whether the page is wider than the window,
 * and any card wider than its section or past the window's right edge.
 * @param {import('playwright-core').Page} page
 */
const measure = (page) => page.evaluate(() => {
  const sections = [...document.querySelectorAll('cd-home-page .home-sec')].map((s) => ({
    id: /** @type {HTMLElement} */ (s).dataset.id,
    cards: [...s.querySelectorAll('.home-card')].map((c) => /** @type {HTMLElement} */ (c).dataset.type),
  }));
  /** @type {string[]} */
  const outside = [];
  for (const s of document.querySelectorAll('cd-home-page .home-sec')) {
    const sb = s.getBoundingClientRect();
    for (const c of s.querySelectorAll('.home-card')) {
      const cb = c.getBoundingClientRect();
      if (cb.left < sb.left - 1 || cb.right > sb.right + 1 || cb.right > innerWidth) outside.push(`${/** @type {HTMLElement} */ (s).dataset.id}/${/** @type {HTMLElement} */ (c).dataset.type}`);
    }
  }
  return { over: document.documentElement.scrollWidth - innerWidth, sections, outside, chips: document.querySelector('cd-home-page .home-chips')?.textContent?.replace(/\s+/g, ' ').trim() || '' };
});

/** Waits until the hub's light switch on Home is on or off. @param {import('playwright-core').Page} page @param {boolean} on */
const hubIs = (page, on) => page.waitForFunction((want) => [...document.querySelectorAll('cd-home-device')]
  .some((d) => d.textContent?.includes('virtual:hub') && !!(/** @type {any} */ (d.querySelector('cd-switch'))?.checked) === want), on, { timeout: 5000 });

describe('Home', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  for (const width of [390, 1280, 1920, 3840]) {
    test(`${width} px: every section of a PC with everything, inside the window`, async () => {
      const { page, problems, context } = await h.page({ width, height: width > 2000 ? 2160 : 1000, scheme: 'dark', api: everything() });
      await liveService(page);
      await page.goto(`${h.url}/#/home`);
      await shows(page, 'home');
      // Every section, once the sensors, the fans and the devices are in (the
      // lighting module loads after the first frame, the graphics card's presets
      // 400 ms after the page).
      await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-sec').length === 5
        && !!document.querySelector('cd-home-page cd-home-device')
        && !!document.querySelector('cd-home-page .home-card[data-type="pins"]')
        && !!document.querySelector('cd-home-page .home-card[data-type="gpu-preset"]'), undefined, { timeout: 8000 });
      const m = await measure(page);
      assert.deepEqual(m.sections.map((s) => s.id), ['now', 'system', 'cooling', 'gpu', 'lighting']);
      const cards = Object.fromEntries(m.sections.map((s) => [s.id, s.cards.join(',')]));
      assert.equal(cards.now, 'alerts', 'the profile, the lights and the brightness are the sidebar’s');
      assert.equal(cards.system, 'gauge,stat,gauge,stat,meter,stat', 'CPU temperature and load, GPU temperature, coolant, memory, whole PC');
      assert.equal(cards.cooling, 'fans,curve', 'the pump and the graphics card’s fans are rows of Fans');
      assert.equal(await page.locator('cd-home-page .home-card[data-type="curve"] .kit-tile-label').textContent(), 'Cooling profile', 'named as the sidebar and Cooling name it');
      // Tiles side by side are one width; device tiles one size; no tile far taller than its rows.
      const look = await page.evaluate(() => {
        const box = (/** @type {Element} */ e) => e.getBoundingClientRect();
        const sys = [...document.querySelectorAll('cd-home-page .home-sec[data-id="system"] .home-card')].map(box);
        const first = sys.filter((r) => Math.abs(r.top - sys[0].top) < 1).map((r) => Math.round(r.width));
        const devs = [...document.querySelectorAll('cd-home-page .home-card[data-type="device"]')].map((e) => `${Math.round(box(e).width)}×${Math.round(box(e).height)}`);
        const groups = [...document.querySelectorAll('cd-home-page .home-card[data-type="fans"] .kit-fan-group-name')].map((e) => e.textContent);
        return { first, all: sys.map((r) => Math.round(r.width)), devs, groups, dash: [...document.querySelectorAll('cd-home-page .kit-fan-duty')].map((e) => e.textContent?.trim()) };
      });
      // Six tiles of one size: none stretched to twice the others' width (at 1280 px three and three).
      assert.ok(Math.max(...look.all) - Math.min(...look.all) <= 1, `${width} px: System’s tiles are one width: ${look.all}`);
      assert.ok(Math.max(...look.first) - Math.min(...look.first) <= 1, `System’s first row of tiles is one width: ${look.first}`);
      assert.equal(new Set(look.devs).size, 1, `device tiles are one size: ${look.devs}`);
      assert.ok(look.groups.length >= 2, `the fans are listed under their devices: ${look.groups}`);
      assert.ok(!look.dash.includes('–'), 'no dash where no duty is known');
      assert.equal(cards.gpu, 'power,stat,pins,gpu-preset');
      assert.equal(cards.lighting, 'effect,device,device');
      assert.equal(m.over, 0, 'no page wider than the window');
      assert.deepEqual(m.outside, [], 'every card inside its section and the window');
      // Chips only for what no card shows: the game being played.
      for (const word of ['Playing', 'Cyberpunk 2077']) assert.ok(m.chips.includes(word), `the chips say “${word}”: ${m.chips}`);
      for (const word of ['alert', 'CPU', 'GPU', 'Cooling', 'Lighting']) assert.ok(!m.chips.includes(word), `no chip for “${word}”, a card shows it: ${m.chips}`);
      // Nothing of the sidebar's Now block twice: no profile or brightness control on Home (a device card's switch is its own).
      assert.equal(await page.locator('cd-home-page :is(cd-select, cd-slider)').count(), 0);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }

  test('a tile’s second line is never cut in half: Whole PC’s may take two lines, the CPU gauge’s says the highest without the sensor’s name', async () => {
    for (const width of [1440, 360]) {
      const { page, problems, context } = await h.page({ width, height: 1000, api: everything() });
      await liveService(page);
      await page.goto(`${h.url}/#/home`);
      await shows(page, 'home');
      await page.waitForFunction(() => !!document.querySelector('cd-home-page cd-gauge[label="CPU temperature"] .kit-gauge-sub')
        && /rest/.test(document.querySelector('cd-home-page cd-stat[icon="s-power"] .kit-stat-sub')?.textContent ?? ''), undefined, { timeout: 8000 });
      const r = await page.evaluate(() => {
        const sub = /** @type {HTMLElement} */ (document.querySelector('cd-home-page cd-stat[icon="s-power"] .kit-stat-sub'));
        return { whole: sub.scrollHeight <= sub.clientHeight + 1, gauge: document.querySelector('cd-home-page cd-gauge[label="CPU temperature"] .kit-gauge-sub')?.textContent?.trim() };
      });
      assert.ok(r.whole, `${width} px: Whole PC’s line whole`);
      assert.match(String(r.gauge), /^max \d+ °C$/, `${width} px`);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('the core clock’s line gives the memory clock at its effective rate, as Performance does', async () => {
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, api: everything() });
    await liveService(page);
    await page.goto(`${h.url}/#/home`);
    await shows(page, 'home');
    await until(page, () => /effective/.test(document.querySelector('cd-home-page cd-stat[icon="s-clock"] .kit-stat-sub')?.textContent ?? ''), undefined, 8000);
    assert.equal(await page.locator('cd-home-page cd-stat[icon="s-clock"] .kit-stat-sub').textContent(), 'memory 28,002 MHz effective');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Whole PC has its line too, and its number stands as high as the other tiles’', async () => {
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, api: everything() });
    await liveService(page);
    await page.goto(`${h.url}/#/home`);
    await shows(page, 'home');
    // A minute of it at once, from the history.
    await page.waitForFunction(() => (/** @type {any} */ (document.querySelector('cd-home-page cd-stat[icon="s-power"]'))?.trend?.count ?? 0) >= 50, undefined, { timeout: 5000 });
    const tops = await page.evaluate(() => [...document.querySelectorAll('cd-home-page .home-sec[data-id="system"] cd-stat .kit-stat-value')]
      .map((v) => Math.round(v.getBoundingClientRect().top)));
    assert.ok(tops.length >= 3 && Math.max(...tops) - Math.min(...tops) <= 2, `the numbers at one height: ${tops}`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the Memory tile’s line begins with the minutes before, from the history', async () => {
    const { page, problems, context } = await h.page({ width: 1280, height: 1000, api: everything() });
    await liveService(page);
    await page.goto(`${h.url}/#/home`);
    await shows(page, 'home');
    // A minute logged at once, not a point a second from now on.
    await page.waitForFunction(() => (/** @type {any} */ (document.querySelector('cd-home-page .home-card[data-type="meter"] cd-stat'))?.trend?.count ?? 0) >= 50, undefined, { timeout: 5000 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device’s light switch shows and switches the profile that runs, also after a switch elsewhere; off is a mark, its effects stay', async () => {
    const HUB = 'virtual:hub';
    const url = `/api/devices/${encodeURIComponent(HUB)}/scene`;
    const coolant = { name: 'Coolant', enabled: true, effect: { type: 'solid', color: '#00ffff' } };
    // The scene that runs: the hub has its own effects; `gen` goes up whenever another is set.
    let scene = { layers: [], reactions: [], devices: /** @type {Record<string, any>} */ ({ [HUB]: { layers: [coolant], over_linked: false } }) };
    let gen = 1;
    /** @type {any[]} */
    const patches = [];
    const own = () => ({ linked: !scene.devices[HUB], scene: scene.devices[HUB] ?? null });
    const api = everything({
      '/api/scene': () => scene,
      [url]: (/** @type {{ method: string, body: any }} */ { method, body }) => {
        if (method === 'PATCH') {
          patches.push(body);
          scene = { ...scene, devices: { ...scene.devices, [HUB]: { ...scene.devices[HUB], off: body.off } } };
          gen++;
          return { ok: true };
        }
        return own();
      },
    });
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 1000, scheme: 'dark', api });
    const live = await liveService(page);
    await page.goto(`${h.url}/#/home`);
    await shows(page, 'home');
    const hub = page.locator('cd-home-device', { hasText: HUB }).getByRole('switch');
    await hub.waitFor({ timeout: 8000 });
    assert.equal(await hub.isChecked(), true);
    // Elsewhere another profile runs, in which the hub's lights are off.
    scene = { ...scene, devices: { [HUB]: { layers: [coolant], over_linked: false, off: true } } };
    live.send({ type: 'status', scene_gen: ++gen });
    await hubIs(page, false);
    await hub.click();
    await hubIs(page, true);
    await hub.click();
    await hubIs(page, false);
    assert.deepEqual(patches, [{ off: false }, { off: true }]);
    assert.deepEqual(calls.filter((c) => c.path.startsWith(url) && ['PUT', 'DELETE'].includes(c.method)), [], 'nothing of its effects is sent');
    assert.deepEqual(scene.devices[HUB].layers, [coolant]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a memory stick dark with its group shows Lights off, and its switch turns the group’s lights on', async () => {
    const RAM = 'virtual:ram1';
    let scene = { layers: [], reactions: [], devices: {}, groups: /** @type {Record<string, any>} */ ({ memory: { layers: [{ name: 'My sparks', enabled: true, effect: { type: 'rainbow_wave' } }], over_linked: false, off: true } }) };
    /** @type {any[]} */
    const patches = [];
    const api = everything({
      '/api/devices': [device(RAM, 'memory', 22)],
      '/api/layout': { canvas: [100, 100], devices: [{ id: RAM, led_start: 0 }] },
      '/api/scene': () => scene,
      [`/api/devices/${encodeURIComponent(RAM)}/scene`]: { linked: true, scene: null },
      '/api/groups/memory/scene': (/** @type {{ method: string, body: any }} */ { method, body }) => {
        if (method === 'PATCH') { patches.push(body); scene = { ...scene, groups: { memory: { ...scene.groups.memory, off: false } } }; }
        return { linked: false, scene: scene.groups.memory };
      },
    });
    const { page, problems, context } = await h.page({ width: 1280, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await page.goto(`${h.url}/#/home`);
    await shows(page, 'home');
    const stick = page.locator('cd-home-device', { hasText: RAM });
    await stick.getByRole('switch').waitFor({ timeout: 8000 });
    assert.equal(await stick.getByRole('switch').isChecked(), false);
    assert.match(await stick.innerText(), /Lights off/);
    await stick.getByRole('switch').click();
    await page.waitForFunction(() => /** @type {any} */ (document.querySelector('cd-home-device cd-switch'))?.checked === true, undefined, { timeout: 5000 });
    assert.deepEqual(patches, [{ off: false }]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device dark the old way gets back once what an older website kept of it', async () => {
    const HUB = 'virtual:hub';
    const url = `/api/devices/${encodeURIComponent(HUB)}/scene`;
    const kept = { layers: [{ name: 'Sparks', enabled: true, effect: { type: 'solid', color: '#ff0000' } }], over_linked: false };
    let scene = { layers: [], reactions: [], devices: /** @type {Record<string, any>} */ ({ [HUB]: { layers: [], over_linked: false } }) };
    /** @type {any[]} */
    const puts = [];
    const api = everything({
      '/api/scene': () => scene,
      [url]: (/** @type {{ method: string, body: any }} */ { method, body }) => {
        if (method === 'PUT') { puts.push(body); scene = { ...scene, devices: { [HUB]: body } }; return { ok: true }; }
        return { linked: false, scene: scene.devices[HUB] };
      },
    });
    const { page, problems, context } = await h.page({ width: 1280, height: 1000, scheme: 'dark', api });
    await page.addInitScript((k) => localStorage.setItem(k.key, JSON.stringify(k.value)), { key: `candela.devscene.Default.${HUB}`, value: kept });
    await liveService(page);
    await page.goto(`${h.url}/#/home`);
    await shows(page, 'home');
    const hub = page.locator('cd-home-device', { hasText: HUB }).getByRole('switch');
    await hub.waitFor({ timeout: 8000 });
    assert.equal(await hub.isChecked(), false);
    await hub.click();
    await hubIs(page, true);
    assert.deepEqual(puts, [kept]);
    assert.equal(await page.evaluate((k) => localStorage.getItem(k), `candela.devscene.Default.${HUB}`), null, 'used once');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a device that is back no longer shows as gone or stopped', async () => {
    const now = Date.now();
    const events = [
      { kind: 'device', t: now - 600e3, what: 'disconnected', text: 'Commander Pro is gone', subject: 'cpro' },
      { kind: 'device', t: now - 590e3, what: 'error', text: 'Lighting Node Pro stopped working', subject: 'lnp' },
      { kind: 'device', t: now - 300e3, what: 'connected', text: 'Commander Pro connected', subject: 'cpro' },
      { kind: 'device', t: now - 200e3, what: 'reconnected', text: 'Lighting Node Pro works again', subject: 'lnp' },
      { kind: 'device', t: now - 100e3, what: 'disconnected', text: 'Keyboard is gone', subject: 'kb' },
    ];
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api: pretend({
      '/api/quick': { lighting: false, brightness: 1, profile: 'Default', profiles: ['Default'], cooling: null, cooling_profiles: [], sensors: [] },
      '/api/history/events': { events },
    }) });
    await liveService(page);
    await page.goto(`${h.url}/#/home`);
    await shows(page, 'home');
    await page.locator('cd-home-page .home-alerts li').first().waitFor({ timeout: 8000 });
    const shown = await page.locator('cd-home-page .home-alerts li b').allInnerTexts();
    assert.deepEqual(shown, ['Keyboard is gone'], 'only what is still gone');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('an alert that is on is listed once, not again as what happened', async () => {
    const now = Date.now();
    const events = [
      { kind: 'alert', t: now - 300e3, what: 'raised', text: 'Wireless fan 3 stopped', subject: 'a1' },
      { kind: 'alert', t: now - 200e3, what: 'raised', text: 'Coolant over 45 °C', subject: 'a2' },
    ];
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api: pretend({
      '/api/status': { this_pc: true, version: '0.1.19', platform: 'test', alerts: { active: [{ id: 'a1', name: 'Wireless fan 3 stopped', text: '0 rpm at 38 % duty' }] } },
      '/api/quick': { lighting: false, brightness: 1, profile: 'Default', profiles: ['Default'], cooling: null, cooling_profiles: [], sensors: [] },
      '/api/history/events': { events },
    }) });
    await liveService(page);
    await page.goto(`${h.url}/#/home`);
    await shows(page, 'home');
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-alerts li').length >= 2, undefined, { timeout: 8000 });
    const shown = await page.locator('cd-home-page .home-alerts li b').allInnerTexts();
    assert.deepEqual(shown, ['Wireless fan 3 stopped', 'Coolant over 45 °C'], 'the one on above, the one that is over below');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a PC with nothing: only Now, no empty grids', async () => {
    const { page, problems, context } = await h.page({ width: 1920, height: 1080, scheme: 'dark', api: pretend({ '/api/quick': { lighting: false, brightness: 1, profile: 'Default', profiles: ['Default'], cooling: null, cooling_profiles: [], sensors: [] } }) });
    await liveService(page);
    await page.goto(`${h.url}/#/home`);
    await shows(page, 'home');
    await page.waitForFunction(() => !!document.querySelector('cd-home-page .home-sec[data-id="now"]'), undefined, { timeout: 8000 });
    // Two ticks of the readings: nothing comes that would show a section.
    await page.waitForTimeout(2200);
    const m = await measure(page);
    assert.deepEqual(m.sections.map((s) => s.id), ['now']);
    assert.deepEqual(m.sections[0].cards, ['alerts']);
    // No alert: one line, not a tall empty card.
    const alerts = await page.locator('cd-home-page .home-card[data-type="alerts"]').boundingBox();
    assert.ok(alerts && alerts.height < 80, `the alerts are one line: ${alerts?.height} px`);
    assert.equal(await page.locator('cd-home-page [data-part="alerts-line"]').count(), 1);
    assert.equal(m.over, 0);
    assert.ok(!/CPU|GPU|Cooling|Playing/.test(m.chips), `no chip without its reading: ${m.chips}`);
    assert.equal(await page.locator('cd-home-page .kit-skeleton').count(), 0, 'nothing waits for a value that will never come');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

/* ─── Customising: dashboards as tabs, edit mode, saved by the service ─── */

/**
 * `GET` and `PUT /api/dashboards` as the service keeps them (the Overview put
 * first, back when left out), from `first`; `puts` lists what was sent.
 * @param {any[]} [first]
 */
function keeper(first = [{ id: 'overview', name: 'Overview', auto: true, sections: [] }]) {
  let list = first;
  /** @type {any[]} */
  const puts = [];
  const answer = () => ({ version: 1, dashboards: list, limits: {}, types: [] });
  return {
    puts,
    get list() { return list; },
    /** Saved elsewhere (the phone). @param {any[]} v */
    set list(v) { list = v; },
    /** Waits until `n` saves came (a save reads the dashboards first, after the page shows it). @param {number} n */
    async saves(n) {
      const t0 = Date.now();
      while (puts.length < n && Date.now() - t0 < 4000) await new Promise((ok) => setTimeout(ok, 25));
      assert.equal(puts.length, n);
    },
    api: {
      '/api/dashboards': (/** @type {{ method: string, body: any }} */ { method, body }) => {
        if (method === 'PUT') {
          puts.push(body);
          const all = body.dashboards;
          list = all.some((/** @type {any} */ d) => d.id === 'overview') ? all : [{ id: 'overview', name: 'Overview', auto: true, sections: [] }, ...all];
        }
        return answer();
      },
    },
  };
}

/** The cards of the dashboard on show: section, type and reading, in order. @param {import('playwright-core').Page} page */
const cardsOf = (page) => page.evaluate(() => [...document.querySelectorAll('cd-home-page .home-card')].map((c) => {
  const el = /** @type {HTMLElement} */ (c);
  return `${/** @type {HTMLElement} */ (el.closest('.home-sec')).dataset.id}/${el.dataset.key ?? el.dataset.type}`;
}));

/** Opens Home at `hash` and waits for the readings; resolves with its live connection. @param {import('playwright-core').Page} page @param {string} url @param {string} [hash] */
async function openHome(page, url, hash = '#/home') {
  const live = await liveService(page);
  await page.goto(`${url}/${hash}`);
  await shows(page, 'home');
  await page.waitForFunction(() => !!document.querySelector('cd-home-page .home-card[data-type="pins"]') || !!document.querySelector('.home-tabs'), undefined, { timeout: 8000 });
  await page.waitForFunction(() => !!document.querySelector('.home-tabs cd-tabs'), undefined, { timeout: 8000 });
  return live;
}

/** Adds a card from the catalogue to section `i` (the first by default). @param {import('playwright-core').Page} page @param {string} pick @param {number} [i] */
async function addCard(page, pick, i = 0) {
  await page.locator(`cd-home-page .home-add-slot[data-section="${i}"]`).click();
  await page.locator(`cd-home-page .home-sheet .home-pick${pick}`).first().click();
  await page.waitForFunction(() => !document.querySelector('cd-home-page .home-sheet[open]'));
}

describe('Home: customising', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('a right click on a card shows Open, Open in a new window and Edit the dashboard; Edit opens edit mode', async () => {
    const k = keeper();
    const { page, problems, context } = await h.page({ width: 1920, height: 1080, scheme: 'dark', api: everything(k.api) });
    await openHome(page, h.url);
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-sec').length === 5, undefined, { timeout: 8000 });
    const card = 'cd-home-page .home-sec[data-id="system"] .home-card[data-type="gauge"]';
    const href = await page.locator(`${card} a[href^="#/"]`).first().getAttribute('href');
    assert.ok(href);
    await page.locator(card).first().click({ button: 'right', position: { x: 20, y: 60 } });
    await page.waitForSelector('cd-context-menu [role="menu"]:popover-open');
    const menu = await page.evaluate(() => {
      const panel = document.querySelector('cd-context-menu [role="menu"]:popover-open');
      return { name: panel?.getAttribute('aria-label'), items: [...(panel?.querySelectorAll('.kit-menu-item') ?? [])].map((el) => el.textContent?.trim()),
        open: panel?.querySelector('a.kit-menu-item')?.getAttribute('href') };
    });
    assert.deepEqual(menu, { name: 'Menu for CPU temperature', items: ['Open', 'Open in a new window', 'Edit the dashboard'], open: href });
    await page.click('cd-context-menu .kit-menu-item:has-text("Edit the dashboard")');
    await page.waitForSelector('cd-home-page .home-editbar');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a new dashboard: add, move, resize and remove cards; saved and there after a reload; Cancel; Undo', async () => {
    const k = keeper();
    const { page, problems, context } = await h.page({ width: 1920, height: 1080, scheme: 'dark', api: everything(k.api) });
    await openHome(page, h.url);
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-sec').length === 5, undefined, { timeout: 8000 });

    // "+ New": a name, empty.
    await page.locator('.home-tabs .home-new button').click();
    const name = page.locator('cd-dialog cd-input input');
    await name.fill('Desk');
    await page.locator('cd-dialog cd-button[primary] button').click();
    await page.waitForSelector('cd-home-page .home-editbar');
    assert.equal(await page.locator('.home-tabs a[aria-current="page"]').textContent(), 'Desk', 'the new tab is on show while it is edited');

    // Three cards from the catalogue: a gauge, a stat and any sensor (found by its words).
    await addCard(page, '[data-type="gauge"][data-reading="cpu.temp"]');
    await addCard(page, '[data-type="stat"][data-reading="cpu.load"]');
    await page.locator('cd-home-page .home-add-slot').click();
    await page.locator('cd-home-page .home-sheet cd-input[type="search"] input').fill('memory geforce');
    await page.locator('cd-home-page .home-sheet .home-pick[data-reading="sensor:nvml/gpu0/clock_memory"]').click();
    assert.deepEqual(await cardsOf(page), ['cards/gauge:cpu.temp', 'cards/stat:cpu.load', 'cards/stat:sensor:nvml/gpu0/clock_memory']);
    assert.ok(await page.locator('cd-home-page .home-card[data-key="stat:sensor:nvml/gpu0/clock_memory"] cd-stat').count(), 'a sensor card shows its value');

    // Dragged by its handle to before the first card.
    const grip = page.locator('cd-home-page .home-card[data-key="stat:sensor:nvml/gpu0/clock_memory"] .home-grip');
    const target = await page.locator('cd-home-page .home-card[data-key="gauge:cpu.temp"]').boundingBox();
    const g = await grip.boundingBox();
    assert.ok(g && target);
    await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
    await page.mouse.down();
    for (let n = 1; n <= 8; n++) await page.mouse.move(g.x + (target.x + 10 - g.x) * n / 8, g.y + (target.y + target.height / 2 - g.y) * n / 8);
    await page.mouse.up();
    assert.deepEqual(await cardsOf(page), ['cards/stat:sensor:nvml/gpu0/clock_memory', 'cards/gauge:cpu.temp', 'cards/stat:cpu.load']);

    // Resized: the gauge to 2 × 2.
    await page.locator('cd-home-page .home-card[data-key="gauge:cpu.temp"] [data-act="size"] button').click();
    await page.getByRole('menuitemradio', { name: /2 × 2/ }).click();
    const span = await page.locator('cd-home-page .home-card[data-key="gauge:cpu.temp"]').evaluate((el) => [/** @type {HTMLElement} */ (el).style.gridColumnEnd, /** @type {HTMLElement} */ (el).style.getPropertyValue('--h').trim()]);
    assert.deepEqual(span, ['span 12', '2'], 'two columns of six narrower ones, two rows');

    // Removed: the CPU load.
    await page.locator('cd-home-page .home-card[data-key="stat:cpu.load"] [data-act="remove"] button').click();
    assert.deepEqual(await cardsOf(page), ['cards/stat:sensor:nvml/gpu0/clock_memory', 'cards/gauge:cpu.temp']);
    assert.equal(k.puts.length, 0, 'nothing is saved before Done');

    // Done: saved, and on show in its tab.
    await page.locator('cd-home-page .home-editbar cd-button[primary] button').click();
    await page.waitForFunction(() => !document.querySelector('cd-home-page .home-editbar'));
    assert.equal(k.puts.length, 1);
    const desk = k.puts[0].dashboards.find((/** @type {any} */ d) => d.id === 'desk');
    assert.deepEqual(desk.sections[0].cards.map((/** @type {any} */ c) => [c.type, c.reading, c.w, c.h]), [['stat', 'sensor:nvml/gpu0/clock_memory', 1, 2], ['gauge', 'cpu.temp', 2, 2]]);
    await page.waitForFunction(() => location.hash === '#/home/desk');

    // A reload: still there.
    await page.reload();
    await shows(page, 'home');
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-card').length === 2, undefined, { timeout: 8000 });
    assert.deepEqual(await page.locator('.home-tabs a').allTextContents(), ['Overview', 'Desk']);
    assert.deepEqual(await page.locator('cd-home-page .home-card').evaluateAll((l) => l.map((c) => /** @type {HTMLElement} */ (c).dataset.type)), ['stat', 'gauge']);

    // Cancel drops what changed.
    await page.locator('.shell-actions cd-button[icon="edit"] button, cd-button[icon="edit"] button').first().click();
    await page.waitForSelector('cd-home-page .home-editbar');
    await page.locator('cd-home-page .home-card[data-key="gauge:cpu.temp"] [data-act="remove"] button').click();
    await page.locator('cd-home-page .home-editbar cd-button:not([primary]):not([ghost]):not([icon]) button').click();
    await page.waitForFunction(() => !document.querySelector('cd-home-page .home-editbar'));
    assert.equal(await page.locator('cd-home-page .home-card').count(), 2);
    assert.equal(k.puts.length, 1, 'Cancel saves nothing');

    // Undo after Done: what was saved before comes back.
    await page.locator('cd-button[icon="edit"] button').first().click();
    await page.locator('cd-home-page .home-card[data-key="gauge:cpu.temp"] [data-act="remove"] button').click();
    await page.locator('cd-home-page .home-editbar cd-button[primary] button').click();
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-card').length === 1);
    await k.saves(2);
    await page.locator('#toasts cd-toast').filter({ hasText: 'Desk' }).getByRole('button', { name: 'Undo' }).click();
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-card').length === 2);
    await k.saves(3);
    assert.equal(k.puts[2].dashboards.find((/** @type {any} */ d) => d.id === 'desk').sections[0].cards.length, 2);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('cards move with the keyboard: Enter picks up, the arrows move, Enter drops, Escape puts back', async () => {
    const k = keeper([
      { id: 'overview', name: 'Overview', auto: true, sections: [] },
      { id: 'desk', name: 'Desk', sections: [{ id: 'main', title: 'Main', span: 2, show: 'always', cards: [
        { id: 'a', type: 'gauge', w: 1, h: 2, reading: 'cpu.temp' },
        { id: 'b', type: 'stat', w: 1, h: 2, reading: 'cpu.load' },
        { id: 'c', type: 'gauge', w: 1, h: 2, reading: 'gpu.temp' },
      ] }, { id: 'more', title: 'More', span: 2, show: 'always', cards: [{ id: 'd', type: 'stat', w: 1, h: 2, reading: 'coolant' }] }] },
    ]);
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api: everything(k.api) });
    await openHome(page, h.url, '#/home/desk');
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-card').length === 4, undefined, { timeout: 8000 });
    await page.locator('cd-button[icon="edit"] button').first().click();
    await page.waitForSelector('cd-home-page .home-editbar');

    const said = () => page.locator('cd-home-page .home-editbar [aria-live]').textContent();
    await page.locator('cd-home-page .home-card[data-key="a"] .home-grip').focus();
    await page.keyboard.press('Enter');
    assert.match(String(await said()), /Picked up CPU temperature: card 1 of 3 in Main/);
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowDown');
    assert.match(String(await said()), /card 3 of 3 in Main/);
    // Past the end of its section: into the next one.
    await page.keyboard.press('ArrowRight');
    assert.match(String(await said()), /card 1 of 2 in More/);
    await page.keyboard.press('Enter');
    assert.match(String(await said()), /Dropped CPU temperature/);
    assert.deepEqual(await cardsOf(page), ['main/b', 'main/c', 'more/a', 'more/d']);
    assert.equal(await page.evaluate(() => /** @type {HTMLElement} */ (document.activeElement).closest('.home-card')?.getAttribute('data-key')), 'a', 'the focus stays on the card');

    // Escape puts it back; Ctrl+Z undoes the drop.
    await page.keyboard.press('Enter');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('Escape');
    assert.deepEqual(await cardsOf(page), ['main/b', 'main/c', 'more/a', 'more/d']);
    await page.keyboard.press('Control+z');
    assert.deepEqual(await cardsOf(page), ['main/a', 'main/b', 'main/c', 'more/d']);

    // The buttons do the same, a step at a time.
    await page.locator('cd-home-page .home-card[data-key="b"] [data-act="later"] button').click();
    assert.deepEqual(await cardsOf(page), ['main/a', 'main/c', 'main/b', 'more/d']);
    assert.equal(await page.evaluate(() => /** @type {HTMLElement} */ (document.activeElement).closest('.home-card')?.getAttribute('data-key')), 'b');

    await page.locator('cd-home-page .home-editbar cd-button[primary] button').click();
    await page.waitForFunction(() => !document.querySelector('cd-home-page .home-editbar'));
    assert.deepEqual(k.puts[0].dashboards[1].sections.map((/** @type {any} */ s) => s.cards.map((/** @type {any} */ c) => c.id).join('')), ['acb', 'd']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('390 px: one column; a card without data is left out, and says “No data” in edit mode; move, remove and add', async () => {
    const k = keeper([
      { id: 'overview', name: 'Overview', auto: true, sections: [] },
      { id: 'desk', name: 'Desk', sections: [{ id: 'main', title: 'Main', span: 4, show: 'always', cards: [
        { id: 'a', type: 'gauge', w: 1, h: 2, reading: 'cpu.temp' },
        { id: 'gone', type: 'device', w: 4, h: 2, reading: 'virtual:unplugged' },
        { id: 'b', type: 'stat', w: 2, h: 2, reading: 'cpu.load' },
      ] }] },
    ]);
    const { page, problems, context } = await h.page({ width: 390, height: 844, scheme: 'dark', touch: true, api: everything(k.api) });
    await openHome(page, h.url, '#/home/desk');
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-card').length === 2, undefined, { timeout: 8000 });
    assert.deepEqual(await cardsOf(page), ['main/gauge', 'main/stat'], 'the unplugged device is left out');
    assert.match(String(await page.locator('cd-home-page .home-dash').getAttribute('style')), /--tracks: 1;/);

    await page.locator('cd-button[icon="edit"] button').first().click();
    await page.waitForSelector('cd-home-page .home-editbar');
    assert.deepEqual(await cardsOf(page), ['main/a', 'main/gone', 'main/b']);
    assert.match(String(await page.locator('cd-home-page .home-card[data-key="gone"]').textContent()), /No data/);
    // Every card inside the window, one column of them.
    const boxes = await page.locator('cd-home-page .home-card').evaluateAll((l) => l.map((c) => { const r = c.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right)]; }));
    for (const [l, r] of boxes) assert.ok(l >= 0 && r <= 390, `inside the window: ${l}–${r}`);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);

    // Down a place, the missing one removed, a card added from the sheet.
    await page.locator('cd-home-page .home-card[data-key="gone"] [data-act="remove"] button').click();
    await page.locator('cd-home-page .home-card[data-key="a"] [data-act="later"] button').click();
    assert.deepEqual(await cardsOf(page), ['main/b', 'main/a']);
    await addCard(page, '[data-type="alerts"]');
    assert.deepEqual(await cardsOf(page), ['main/b', 'main/a', 'main/alerts']);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
    await page.locator('cd-home-page .home-editbar cd-button[primary] button').click();
    await page.waitForFunction(() => !document.querySelector('cd-home-page .home-editbar'));
    assert.deepEqual(k.puts[0].dashboards[1].sections[0].cards.map((/** @type {any} */ c) => c.id), ['b', 'a', 'alerts']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

describe('Home: sizes', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** Every card's box and what is on show of it, by its id. @param {import('playwright-core').Page} page */
  const boxes = async (page) => {
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-card').length > 5);
    // Two frames: the cards are measured and placed.
    return page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => {
      done(Object.fromEntries([...document.querySelectorAll('cd-home-page .home-card')].map((c) => {
        const r = c.getBoundingClientRect();
        return [/** @type {HTMLElement} */ (c).dataset.card, { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) }];
      })));
    }))));
  };
  const card = (/** @type {string} */ id, /** @type {string} */ type, /** @type {number} */ h, /** @type {string} */ reading = '') => ({ id, type, w: 2, h, ...(reading ? { reading } : {}) });
  const mine = [
    { id: 'overview', name: 'Overview', auto: true, sections: [] },
    { id: 'mine', name: 'Mine', sections: [{ id: 'cards', title: '', span: 2, show: 'always', cards: [
      card('cpu', 'gauge', 2, 'cpu.temp'), card('pins', 'pins', 2), card('memory', 'meter', 2, 'memory'),
      card('fans', 'fans', 1), card('alerts', 'alerts', 1), card('power', 'power', 2, 'gpu.power'), card('load', 'stat', 2, 'cpu.load'),
    ] }] },
  ];
  /** More fans than any tile is high, and six alerts on. */
  const long = {
    '/api/fans': { channels: ['a', 'b', 'c'].flatMap((d) => [1, 2, 3, 4].map((n) => channel(`virtual:${d}`, `port${n}`, 'fan', 1200))), sensors: [], presets: [], safety: {} },
  };

  test('two tiles of one size are one size in any row, in edit mode and after it; the alerts are never stretched', async () => {
    const k = keeper(mine);
    const { page, problems, context } = await h.page({ width: 1560, height: 1300, scheme: 'dark', api: everything({ ...k.api, ...long }) });
    await openHome(page, h.url, '#/home/mine');
    const check = (/** @type {Record<string, { x: number, y: number, w: number, h: number }>} */ b, /** @type {string} */ when) => {
      for (const id of ['cpu', 'pins', 'power', 'load']) assert.deepEqual([b[id].w, b[id].h], [b.memory.w, b.memory.h], `${id} is as large as memory ${when}: ${JSON.stringify(b)}`);
      assert.ok(b.fans.h > b.memory.h + 100, `the fans are a long list ${when}`);
      assert.ok(b.alerts.h <= b.memory.h, `the alerts are no higher than a tile ${when}: ${b.alerts.h}`);
      const list = Object.values(b);
      list.forEach((p, i) => list.slice(i + 1).forEach((q) => assert.ok(p.x + p.w <= q.x || q.x + q.w <= p.x || p.y + p.h <= q.y || q.y + q.h <= p.y, `no card over another ${when}`)));
      // Under the alerts there is room beside the fans: a card is there, one gap below.
      const under = list.find((p) => p.x === b.alerts.x && p.y > b.alerts.y);
      assert.ok(under && Math.abs(under.y - (b.alerts.y + b.alerts.h) - 16) <= 1, `the next card moves up under the alerts ${when}`);
    };
    const view = await boxes(page);
    check(view, 'on the dashboard');
    await page.locator('cd-button[icon="edit"] button').first().click();
    await page.waitForSelector('cd-home-page .home-editbar');
    const edit = await boxes(page);
    check(edit, 'in edit mode');
    for (const id of Object.keys(view)) assert.deepEqual([edit[id].x, edit[id].w], [view[id].x, view[id].w], `${id} is where and as wide as it is after Done`);
    // The “Add a card” slot is under the cards.
    const slot = await page.locator('cd-home-page .home-add-slot').boundingBox();
    const end = Math.max(...Object.values(edit).map((p) => p.y + p.h));
    assert.ok(slot && Math.abs(slot.y - end - 16) <= 1.5, `the slot is one gap under the last card: ${slot?.y} after ${end}`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('at most four alerts on the card; “All” says how many are on', async () => {
    const active = Array.from({ length: 7 }, (_, i) => ({ id: `a${i}`, name: `Alert ${i + 1}`, text: 'Something is far too warm, and has been for a while. '.repeat(6) }));
    const k = keeper(mine);
    const { page, problems, context } = await h.page({ width: 1560, height: 1000, scheme: 'dark', api: everything({ ...k.api, '/api/status': { this_pc: true, version: '0.1.19', platform: 'test', alerts: { active } } }) });
    await openHome(page, h.url, '#/home/mine');
    await page.locator('cd-home-page .home-alerts li').first().waitFor({ timeout: 8000 });
    assert.equal(await page.locator('cd-home-page .home-alerts li').count(), 4);
    assert.equal(await page.locator('cd-home-page .home-alerts-all').textContent(), 'All · 7');
    const b = await boxes(page);
    assert.ok(b.alerts.h < 330, `long texts are cut after two lines: ${b.alerts.h} px`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('“Load default” puts the default cards on a dashboard of one’s own; Undo brings the others back', async () => {
    const k = keeper(mine);
    const { page, problems, context } = await h.page({ width: 1920, height: 1080, scheme: 'dark', api: everything(k.api) });
    await openHome(page, h.url, '#/home/mine');
    await boxes(page);
    // (The default cards are made from what Home has heard of the PC so far, the presets of the graphics card last.)
    await page.waitForFunction(() => {
      const pc = /** @type {any} */ (document.querySelector('cd-home-page')).hardware;
      return pc.gpuPreset && pc.pins && pc.cooling && pc.memory && pc.wholePc && pc.fans && pc.pumps.length && pc.lighting.length;
    });
    await page.locator('cd-button[icon="edit"] button').first().click();
    await page.waitForSelector('cd-home-page .home-editbar');
    const own = await cardsOf(page);
    await page.getByRole('button', { name: 'Load default' }).click();
    const sections = () => page.locator('cd-home-page .home-sec').evaluateAll((l) => l.map((s) => /** @type {HTMLElement} */ (s).dataset.id));
    assert.deepEqual(await sections(), ['now', 'system', 'cooling', 'gpu', 'lighting']);
    await page.locator('.home-load-default button[disabled]').waitFor(); // (Nothing more to load.)
    await page.keyboard.press('Control+z');
    assert.deepEqual(await cardsOf(page), own);
    await page.getByRole('button', { name: 'Load default' }).click();
    await page.locator('cd-home-page .home-editbar cd-button[primary] button').click();
    await page.waitForFunction(() => !document.querySelector('cd-home-page .home-editbar'));
    const saved = k.puts[0].dashboards;
    assert.deepEqual([saved[0].auto, saved[1].id, saved[1].name, saved[1].sections.length], [true, 'mine', 'Mine', 5], 'the tab keeps its name');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});

describe('Home: the tabs', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('a tab is renamed, moved and deleted; “+ New” copies; the Overview is edited and loads the default again', async () => {
    const one = (/** @type {string} */ id) => ({ id: 'main', title: 'Main', span: 2, show: 'always', cards: [{ id, type: 'gauge', w: 1, h: 2, reading: 'cpu.temp' }] });
    const k = keeper([
      { id: 'overview', name: 'Overview', auto: true, sections: [] },
      { id: 'desk', name: 'Desk', sections: [one('a')] },
      { id: 'gaming', name: 'Gaming', sections: [one('b')] },
    ]);
    const { page, problems, context } = await h.page({ width: 1920, height: 1080, scheme: 'dark', api: everything(k.api) });
    const tabs = () => page.locator('.home-tabs a').allTextContents();
    const edit = async () => {
      await page.locator('cd-button[icon="edit"] button').first().click();
      await page.waitForSelector('cd-home-page .home-editbar');
    };
    const done = async () => {
      await page.locator('cd-home-page .home-editbar cd-button[primary] button').click();
      await page.waitForFunction(() => !document.querySelector('cd-home-page .home-editbar'));
    };
    const more = async (/** @type {string} */ item) => {
      await page.locator('cd-home-page .home-editbar cd-menu cd-button button').click();
      await page.getByRole('menuitem', { name: item }).click();
    };
    await openHome(page, h.url, '#/home/desk');
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-card').length === 1, undefined, { timeout: 8000 });

    // Renamed and moved a place to the right: the tabs show it at once, the service once Done.
    await edit();
    await page.locator('cd-home-page .home-edit-name input').fill('Office');
    await page.keyboard.press('Enter');
    await more('Move the tab right');
    assert.deepEqual(await tabs(), ['Overview', 'Gaming', 'Office']);
    await done();
    assert.equal(k.puts.length, 1);
    assert.deepEqual(k.puts[0].dashboards.map((/** @type {any} */ d) => `${d.id}:${d.name}`), ['overview:Overview', 'gaming:Gaming', 'desk:Office']);
    assert.deepEqual(await tabs(), ['Overview', 'Gaming', 'Office']);

    // Deleted, after asking; Undo brings it back.
    await page.locator('.home-tabs a', { hasText: 'Gaming' }).click();
    await page.waitForFunction(() => location.hash === '#/home/gaming');
    await edit();
    await more('Delete the dashboard');
    await page.locator('cd-dialog cd-button[danger] button').click();
    await page.waitForFunction(() => !document.querySelector('cd-home-page .home-editbar'));
    assert.deepEqual(k.puts[1].dashboards.map((/** @type {any} */ d) => d.id), ['overview', 'desk']);
    await page.waitForFunction(() => location.hash === '#/home');
    assert.deepEqual(await tabs(), ['Overview', 'Office']);
    await page.locator('#toasts cd-toast').filter({ hasText: 'Gaming' }).getByRole('button', { name: 'Undo' }).click();
    await page.waitForFunction(() => document.querySelectorAll('.home-tabs a').length === 3);
    await k.saves(3);
    assert.deepEqual(k.puts[2].dashboards.map((/** @type {any} */ d) => d.id), ['overview', 'gaming', 'desk']);

    // “+ New”, from the default: the Overview's sections to edit; Cancel leaves no tab and saves nothing.
    const sections = await page.locator('cd-home-page .home-sec').count();
    await page.locator('.home-tabs .home-new button').click();
    await page.locator('cd-dialog cd-input input').fill('Copy');
    assert.equal(await page.getByRole('radio', { name: /A copy of/ }).count(), 0, 'a copy of the automatic Overview is the default');
    await page.getByRole('radio', { name: 'The default' }).check();
    await page.locator('cd-dialog cd-button[primary] button').click();
    await page.waitForSelector('cd-home-page .home-editbar');
    assert.equal(await page.locator('cd-home-page .home-sec').count(), sections, 'it has the Overview’s sections');
    assert.deepEqual(await tabs(), ['Overview', 'Gaming', 'Office', 'Copy']);
    await page.locator('cd-home-page .home-editbar cd-button:not([primary]):not([ghost]):not([icon]) button').click();
    await page.waitForFunction(() => !document.querySelector('cd-home-page .home-editbar'));
    assert.deepEqual(await tabs(), ['Overview', 'Gaming', 'Office']);
    assert.equal(k.puts.length, 3);

    // The Overview edited: kept with its sections; with the default loaded it is the automatic one again.
    await edit();
    await page.locator('cd-home-page .home-card[data-type="pins"] [data-act="remove"] button').click();
    await done();
    const edited = k.puts[3].dashboards[0];
    assert.equal(edited.auto, undefined);
    assert.ok(edited.sections.length > 0 && !edited.sections.some((/** @type {any} */ s) => s.cards.some((/** @type {any} */ c) => c.type === 'pins')));
    assert.equal(await page.locator('cd-home-page .home-card[data-type="pins"]').count(), 0);
    await edit();
    await page.getByRole('button', { name: 'Load default' }).click();
    await done();
    assert.deepEqual(k.puts[4].dashboards[0], { id: 'overview', name: 'Overview', auto: true, sections: [] });
    await page.waitForFunction(() => !!document.querySelector('cd-home-page .home-card[data-type="pins"]'), undefined, { timeout: 8000 });

    // Only renamed, it has the default cards but doesn't follow the hardware: they can still be loaded.
    await edit();
    assert.ok(await page.locator('.home-load-default button').isDisabled(), 'the automatic one has nothing to load');
    await page.locator('cd-home-page .home-edit-name input').fill('Mine');
    await page.keyboard.press('Enter');
    await done();
    assert.deepEqual([k.puts[5].dashboards[0].name, k.puts[5].dashboards[0].auto], ['Mine', undefined]);
    await edit();
    await page.getByRole('button', { name: 'Load default' }).click();
    await done();
    assert.deepEqual(k.puts[6].dashboards[0], { id: 'overview', name: 'Overview', auto: true, sections: [] });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Done puts only this dashboard into those there are now: one saved on the phone meanwhile stays, and Undo takes back only this change', async () => {
    const one = (/** @type {string} */ id) => ({ id: 'main', title: 'Main', span: 2, show: 'always', cards: [{ id, type: 'gauge', w: 1, h: 2, reading: 'cpu.temp' }] });
    const k = keeper([{ id: 'overview', name: 'Overview', auto: true, sections: [] }, { id: 'desk', name: 'Desk', sections: [one('a')] }]);
    const { page, problems, context } = await h.page({ width: 1920, height: 1080, scheme: 'dark', api: everything(k.api) });
    const names = (/** @type {number} */ n) => k.puts[n].dashboards.map((/** @type {any} */ d) => `${d.id}:${d.name}`);
    await openHome(page, h.url, '#/home/desk');
    await page.waitForFunction(() => document.querySelectorAll('cd-home-page .home-card').length === 1, undefined, { timeout: 8000 });
    await page.locator('cd-button[icon="edit"] button').first().click();
    await page.waitForSelector('cd-home-page .home-editbar');
    await page.locator('cd-home-page .home-edit-name input').fill('Office');
    await page.keyboard.press('Enter');
    // The phone, while this one is being edited.
    k.list = [...k.list, { id: 'phone', name: 'Phone', sections: [one('p')] }];
    await page.locator('cd-home-page .home-editbar cd-button[primary] button').click();
    await k.saves(1);
    assert.deepEqual(names(0), ['overview:Overview', 'desk:Office', 'phone:Phone']);
    await page.locator('#toasts cd-toast').filter({ hasText: 'Office' }).getByRole('button', { name: 'Undo' }).click();
    await k.saves(2);
    assert.deepEqual(names(1), ['overview:Overview', 'desk:Desk', 'phone:Phone']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('back from the background, where the live connection paused: the dashboards are read again', async () => {
    const k = keeper();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, scheme: 'dark', api: everything(k.api) });
    const service = await openHome(page, h.url);
    await page.evaluate(async () => { /** @type {any} */ (window).live = (await import('/js/core.js')).live; });
    await page.waitForFunction(() => /** @type {any} */ (window).live.state === 'live');
    // Hidden for long enough, the page closes its live connection (core.js, after 15 s);
    // here the service closes it, as the pretend one doesn't answer a close from the page.
    await page.evaluate(() => {
      Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
      document.dispatchEvent(new Event('visibilitychange'));
      /** @type {any} */ (window).live.pausedByHide = true;
    });
    service.refuse(true);
    await page.waitForFunction(() => /** @type {any} */ (window).live.state === 'paused');
    service.refuse(false);
    // Meanwhile, on the phone.
    k.list = [...k.list, { id: 'phone', name: 'Phone', sections: [] }];
    await page.evaluate(() => {
      Object.defineProperty(document, 'hidden', { configurable: true, get: () => false });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await page.waitForFunction(() => [...document.querySelectorAll('.home-tabs a')].some((a) => a.textContent === 'Phone'), undefined, { timeout: 4000 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
