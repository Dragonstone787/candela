// The Monitor page's graphs (js/pages/sensors-overview.js, js/kit/graph.js) over an hour
// up to 30 days, in a browser, against a pretend history that began 26 days ago, with two
// days and a night without records: the whole stretch asked for once, the
// gaps shaded and said, what happened in a panel of its own and under no graph,
// several readings on one graph with two scales, kept, the minimum, average and maximum of
// what is in view, finer steps when zoomed in, nothing asked for while the page is hidden,
// and the page on a phone.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, smallTargets, start, unnamedControls, until } from './harness.js';
import { partsAnswer } from './fixtures.js';
import { PC } from '../fixtures/readings-pc.js';

const skip = await skipReason();

const MINUTE = 60_000, HOUR = 60 * MINUTE, DAY = 24 * HOUR;
const CPU_TEMP = 'sensor:0/amd_ryzen_9_7950x/temperature/package';
const GPU_TEMP = 'sensor:0/nvidia_geforce_rtx_4090/temperature/gpu_core';
/** The processor's power: the service doesn't record it by itself. */
const CPU_POWER = 'sensor:0/amd_ryzen_9_7950x/power/package';
const CPU = '.mon-panel[data-panel="cpu"]';
const GPU = '.mon-panel[data-panel="gpu:pci-1-0-0"]';
const EVENTS = '.mon-panel[data-panel="events"]';
const PLOT = `${CPU} .kit-graph-plot`;
const ADD = 'cd-button[label="Add a reading to this graph"] button';
const STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 21600, 43200, 86400];

/** The readings the pretend history keeps: about what they are, and their unit. @type {Record<string, [number, string]>} */
const KEPT = { [CPU_TEMP]: [50, '°C'], [GPU_TEMP]: [60, '°C'], 'gpu.temp': [60, '°C'], 'gpu.power': [500, 'W'], 'wireview.power': [400, 'W'], coolant: [31, '°C'], 'aio.coolant_temp': [31, '°C'], 'aio.pump_rpm': [2400, 'RPM'], 'disk.temp': [40, '°C'] };

/**
 * A pretend service with 26 days of history ending now: `asked` is what was asked for of
 * it. Each step's average is a slow wave around the reading's usual value, its lowest and
 * highest 2 under and over; the processor was at 90 °C once, two days ago.
 */
function service() {
  const now = Date.now();
  const began = now - 26 * DAY, spike = now - 2 * DAY;
  const gaps = [[now - 20 * DAY, now - 18 * DAY], [now - 10 * HOUR, now - 4 * HOUR]];
  const off = (/** @type {number} */ t) => t < began || t > Date.now() || gaps.some(([a, b]) => t >= a && t < b);
  const at = (/** @type {number} */ hoursAgo, /** @type {string} */ kind, /** @type {string} */ what, /** @type {string} */ text) => ({ t: now - hoursAgo * HOUR, kind, what, text });
  const events = [
    at(26 * 24, 'candela', 'started', 'Candela started'),
    at(20, 'game', 'started', 'War Thunder started'),
    at(16.1, 'profile', 'on', 'Profile “Quiet” on'),
    at(16, 'alert', 'raised', 'Hot spot over 95 °C'),
    at(15.9, 'game', 'ended', 'War Thunder ended'),
    at(4, 'candela', 'started', 'Candela started'),
    ...[3.5, 3.4, 3.3].map((h) => ({ ...at(h, 'device', 'error', `Commander PRO stopped working: no answer on its bus, which other programs may hold right now; Candela tries again in ${h} min`), subject: 'hub' })),
  ];
  /** @type {{ what: 'values' | 'events', query: Record<string, string> }[]} */
  const asked = [];
  /** A time as the API takes it. @param {string | null} v @param {number} other */
  const moment = (v, other) => (!v ? other : /^-\d+m$/.test(v) ? Date.now() - Number(v.slice(1, -1)) * MINUTE : Number(v));
  let tick = 0;
  const api = {
    '/api/sensors': () => partsAnswer(87, tick++),
    '/api/quick': { sensors: [] },
    '/api/fans': { channels: [] },
    '/api/sensors/calculated': { sensors: [], limits: { sensors: 32 } },
    '/api/alerts': { alerts: [], log: [], limits: { alerts: 32 } },
    '/api/signals': PC,
    '/api/games': { games: [] },
    '/api/history/readings': {
      readings: [...Object.entries(KEPT).map(([name, [, unit]]) => ({ name, label: name, unit, group: 'x', default: true, logged: true, available: true, stored: true })),
        ...[['net.down', 'Mbit/s'], [CPU_POWER, 'W']].map(([name, unit]) => ({ name, label: name, unit, group: 'x', default: false, logged: false, available: true, stored: false }))],
      max_logged: 512, max_asked: 32,
    },
    '/api/history/settings': { settings: { readings: ['wireview.power'], excluded: [CPU_POWER, 'x'] } },
    '/api/history/events': (/** @type {{ query: URLSearchParams }} */ { query }) => {
      asked.push({ what: 'events', query: Object.fromEntries(query) });
      const from = moment(query.get('from'), now - DAY), to = moment(query.get('to'), Date.now());
      return { from, to, more: false, events: events.filter((e) => e.t >= from && e.t <= to) };
    },
    '/api/history': (/** @type {{ query: URLSearchParams }} */ { query }) => {
      asked.push({ what: 'values', query: Object.fromEntries(query) });
      const from = moment(query.get('from'), now - HOUR), to = moment(query.get('to'), Date.now());
      const points = Number(query.get('points') || 600);
      const step = (Number(query.get('step')) || (STEPS.find((s) => (to - from) / 1000 / s <= points) ?? 86400)) * 1000;
      const t = [];
      for (let x = Math.floor(from / step) * step; x <= to; x += step) t.push(x);
      const readings = String(query.get('readings')).split(',').map((name) => {
        const [base, unit] = KEPT[name] ?? [0, ''];
        const avg = t.map((x) => (KEPT[name] && !off(x + Math.min(step / 2, to - x)) ? base * (1 + 0.05 * Math.sin(x / (7 * HOUR))) : null));
        const by = (/** @type {number} */ d) => avg.map((v, k) => (v === null ? null : d > 0 && name === CPU_TEMP && spike >= t[k] && spike < t[k] + step ? 90 : v + d));
        return step === 1000 ? { name, label: name, unit, v: avg } : { name, label: name, unit, min: by(-2), avg, max: by(2) };
      });
      return { from, to, step_s: step / 1000, source: step < MINUTE ? 'seconds' : 'minutes', t, readings, latest_ms: Math.floor(to / 1000) * 1000 };
    },
  };
  return { api, asked, now, began };
}

/** What a graph says it shows, for screen readers. @param {import('playwright-core').Page} page @param {string} [panel] */
const shows = (page, panel = CPU) => page.evaluate((s) => {
  const plot = document.querySelector(`${s} .kit-graph-plot`);
  const id = plot?.getAttribute('aria-describedby')?.split(' ').find((x) => x.endsWith('-shows'));
  return document.getElementById(id ?? '')?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
}, panel);
/** What the cursor reads. @param {import('playwright-core').Page} page */
const reads = (page) => page.getAttribute(PLOT, 'aria-valuetext').then(String);
/** The rows of a graph's table: name, min, avg, max, unit. @param {import('playwright-core').Page} page @param {string} [panel] */
const table = (page, panel = CPU) => page.evaluate((s) => [...document.querySelectorAll(`${s} .kit-legend-table tbody tr`)]
  .map((r) => [...r.children].slice(0, 5).map((c) => c.textContent?.trim())), panel);
/** The line of a graph with one reading. @param {import('playwright-core').Page} page */
const line = (page) => page.evaluate((s) => document.querySelector(`${s} .kit-legend-line`)?.textContent?.replace(/\s+/g, ' ').trim() ?? '', CPU);
/** Every graph has its stretch, and drew it. @param {import('playwright-core').Page} page @param {number} span */
const ready = (page, span) => until(page, (ms) => {
  const all = /** @type {any[]} */ ([...document.querySelectorAll('.mon-panel cd-graph')]);
  return all.length > 1 && all.every((g) => Number(g.span) === ms && !g.loading) && all[0].series[0].data.count > 5
    && /min \d/.test(document.querySelector('.mon-panel .kit-legend-line, .mon-panel .kit-legend-table')?.textContent?.replace('minavg', 'min 1') ?? '');
}, span);

/**
 * The columns of the processor's graph with its line in them: from the first to the last,
 * the stretches without any, as shares of that width.
 * @param {import('playwright-core').Page} page
 */
const breaks = (page) => page.evaluate((s) => {
  const canvas = /** @type {HTMLCanvasElement} */ (document.querySelector(`${s} .kit-graph-base`));
  const probe = document.createElement('i');
  probe.className = 'kit-legend-swatch';
  document.querySelector(`${s} cd-legend`)?.append(probe);
  const want = getComputedStyle(probe).backgroundColor.match(/[\d.]+/g)?.slice(0, 3).map(Number) ?? [];
  probe.remove();
  const { width, height } = canvas;
  const px = /** @type {CanvasRenderingContext2D} */ (canvas.getContext('2d')).getImageData(0, 0, width, height).data;
  const has = Array.from({ length: width }, (_, x) => {
    for (let y = 0; y < height * 0.8; y++) {
      const k = (y * width + x) * 4;
      if (px[k + 3] > 200 && want.every((c, i) => Math.abs(px[k + i] - c) < 24)) return true;
    }
    return false;
  });
  const first = has.indexOf(true), last = has.lastIndexOf(true), all = last - first + 1;
  const runs = [];
  for (let x = first, open = 0; x <= last; x++) {
    if (!has[x]) open++;
    else if (open) { runs.push(open / all); open = 0; }
  }
  return runs.filter((r) => r > 0.01);
}, CPU);

describe('the Monitor’s graphs over time', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  /** The page with a span chosen. @param {{ span: number, charts?: Record<string, string[]>, width?: number, scheme?: 'light' | 'dark', touch?: boolean, channels?: object[] }} o */
  async function monitor({ span, charts, width = 1300, scheme = 'light', touch = false, channels }) {
    const s = service();
    if (channels) /** @type {any} */ (s.api)['/api/fans'] = { channels };
    const made = await h.page({ width, scheme, touch, api: s.api, stored: { 'sensors.pinSpan': span, ...(charts ? { 'sensors.charts': charts } : {}) } });
    made.page.setDefaultTimeout(4000);
    await made.page.goto(`${h.url}/#/monitor`);
    await made.page.waitForSelector('.mon-panel cd-graph');
    await made.page.evaluate(async (oldest_ms) => {
      const { status } = await import(/** @type {any} */ ('/js/state.js'));
      status.value = { ...status.value, history: { logging: true, readings: 7, bytes: 1, files: 1, oldest_ms, error: null } };
    }, s.began);
    await ready(made.page, span);
    return { ...made, ...s };
  }

  test('30 days: chosen beside the others and kept; asked for once, then left alone; the gaps say so and no line crosses them', async () => {
    const { page, problems, asked, context } = await monitor({ span: HOUR });
    assert.deepEqual(await page.locator('.mon-head cd-segmented label').allInnerTexts(), ['1 min', '10 min', '1 h', '24 h', '7 days', '30 days']);
    asked.length = 0;
    await page.click('.mon-head cd-segmented label:has-text("30 days")');
    await ready(page, 30 * DAY);
    assert.equal(await page.evaluate(() => localStorage.getItem('candela.sensors.pinSpan')), String(30 * DAY));
    const whole = asked.filter((a) => a.what === 'values');
    assert.equal(whole.length, 1, JSON.stringify(whole));
    assert.ok(Math.abs(Number(whole[0].query.to) - Number(whole[0].query.from) - 30 * DAY) < 1000);
    const events = asked.filter((a) => a.what === 'events');
    assert.equal(events.length, 1, 'the Events panel, for the same stretch');
    assert.ok(Math.abs(Date.now() - Number(events[0].query.from) - 30 * DAY) < 10_000);
    // 26 days of line with one break of two days in it; the six hours are two steps here.
    const runs = await breaks(page);
    assert.ok(runs.length >= 1 && Math.abs(runs[0] - 2 / 26) < 0.02, `breaks: ${runs}`);
    const text = await shows(page);
    assert.match(text, /^Recorded since \w{3} \d+, not recorded for 2 stretches$/);
    // Some seconds on, the page has new values each second, and the month isn't asked for again.
    await page.waitForTimeout(2500);
    assert.equal(asked.length, 2, JSON.stringify(asked));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('7 days in the dark: dates under the graph, the minimum, average and maximum of the week, with its peak', async () => {
    const { page, problems, context } = await monitor({ span: 7 * DAY, scheme: 'dark' });
    const [, min, avg, max] = /** @type {RegExpMatchArray} */ ((await line(page)).match(/^min ([\d.]+) · avg ([\d.]+) · max ([\d.]+) °C$/)) ?? [];
    assert.ok(Math.abs(Number(min) - 45.5) < 0.3, min);
    assert.ok(Math.abs(Number(avg) - 50) < 1, avg);
    assert.equal(Number(max), 90, 'the peak of a moment counts, though the averages never show it');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('zoomed in, the numbers are those of what is in view, and finer steps are asked for once; 0 brings all back', async () => {
    const { page, problems, asked, context } = await monitor({ span: 7 * DAY });
    const all = await line(page);
    await page.focus(PLOT);
    await page.keyboard.press('End');
    asked.length = 0;
    for (let i = 0; i < 4; i++) await page.keyboard.press('+');
    await until(page, (s) => !/max 90/.test(document.querySelector(`${s} .kit-legend-line`)?.textContent ?? 'max 90'), CPU);
    await until(page, (s) => { const g = /** @type {any} */ (document.querySelector(`${s} cd-graph`)); return g.series[0].detail; }, CPU);
    await page.waitForTimeout(400);
    const finer = asked.filter((a) => a.what === 'values');
    assert.equal(finer.length, 1, JSON.stringify(finer));
    assert.ok(Number(finer[0].query.to) - Number(finer[0].query.from) < 2 * DAY);
    // Every graph shows the same stretch, and says which, with the days: a clock alone could be any of the week's.
    assert.match(await shows(page), /^\w{3} \d+ \d+:\d+.* to \w{3} \d+ \d+:\d+/);
    assert.match(await reads(page), /^\w{3} \d+ \d+:\d+/);
    assert.equal(await shows(page), await shows(page, GPU));
    await page.keyboard.press('0');
    await until(page, ({ s, was }) => document.querySelector(`${s} .kit-legend-line`)?.textContent?.replace(/\s+/g, ' ').trim() === was, { s: CPU, was: all });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('what happened is in a panel of its own, newest first, and under no graph; the same again is one row; a row opens its whole text; it hides like the others', async () => {
    const { page, problems, asked, context } = await monitor({ span: DAY });
    await page.waitForSelector(`${EVENTS} .mon-ev li`);
    const rows = () => page.locator(`${EVENTS} .mon-ev li`).evaluateAll((all) => all.map((li) => [li.getAttribute('data-tone') ?? '', li.querySelector('.mon-ev-text')?.textContent?.slice(0, 27), li.querySelector('.mon-ev-n')?.textContent ?? '']));
    assert.deepEqual(await rows(), [
      ['warn', 'Commander PRO stopped worki', '3×'], ['', 'Candela started', ''], ['', 'War Thunder ended', ''], ['bad', 'Hot spot over 95 °C', ''], ['', 'Profile “Quiet” on', ''], ['', 'War Thunder started', ''],
    ]);
    // The graphs: no marks, no events at the cursor or in words.
    const box = /** @type {{ x: number, y: number, width: number, height: number }} */ (await page.locator(PLOT).boundingBox());
    for (let x = box.x + 40; x < box.x + box.width; x += 24) {
      await page.mouse.move(x, box.y + box.height - 10);
      assert.doesNotMatch(await reads(page), /started|ended|stopped|Hot spot|Quiet/);
    }
    assert.doesNotMatch(await shows(page), /event/);
    // Over the gap (ten to four hours ago) the cursor says so.
    await page.mouse.move(box.x + box.width * 0.75, box.y + 30);
    assert.match(await reads(page), /: Not recorded$/);
    assert.equal(await page.locator(`${CPU} .kit-graph-tip-none`).textContent(), 'Not recorded');
    // As wide as the page and no higher than the panels above it, whatever happened.
    const heights = await page.evaluate(() => [...document.querySelectorAll('.mon-panel')].map((p) => Math.round(p.getBoundingClientRect().height)));
    assert.ok(/** @type {number} */ (heights.at(-1)) <= heights[0], heights.join(' '));
    // A long text where it is narrow: two lines, all of it when pressed.
    await page.setViewportSize({ width: 390, height: 800 });
    const text = page.locator(`${EVENTS} .mon-ev-text`).first();
    const lines = () => text.evaluate((el) => [el.clientHeight, el.scrollHeight > el.clientHeight + 1]);
    const [short, cutOff] = await lines();
    assert.equal(cutOff, true);
    await page.locator(`${EVENTS} .mon-ev button`).first().click();
    await until(page, (s) => document.querySelector(`${s} .mon-ev button`)?.getAttribute('aria-expanded') === 'true', EVENTS);
    const [whole, still] = await lines();
    assert.ok(whole > short && !still);
    await page.setViewportSize({ width: 1300, height: 800 });
    // The last minute: still the last day's events.
    asked.length = 0;
    await page.click('.mon-head cd-segmented label:has-text("1 min")');
    await until(page, () => /** @type {any} */ (document.querySelector('cd-mon-events'))?.span === 60_000);
    await page.waitForTimeout(200);
    const from = Number(asked.find((a) => a.what === 'events')?.query.from);
    assert.ok(Math.abs(Date.now() - from - DAY) < 10_000, String(from));
    assert.equal((await rows()).length, 6);
    assert.deepEqual(await unnamedControls(page), []);
    await page.click(`${EVENTS} cd-button[label="Hide Events"] button`);
    await page.waitForSelector(EVENTS, { state: 'detached' });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('another reading on a graph: ＋, a device, a reading; a second scale for its unit, a third unit isn’t offered; kept after a reload; ✕ takes it off', async () => {
    const { page, problems, asked, context } = await monitor({ span: DAY });
    const pop = page.locator(`${CPU} .mon-add .mon-add-box`);
    /** Opens a device in the chooser and gives its readings. @param {string} device */
    const open = async (device) => {
      await page.click(`${CPU} ${ADD}`);
      await pop.locator('.kit-rp-tile', { hasText: device }).click();
      return pop.locator('.kit-rp-row .kit-rp-name').allInnerTexts();
    };
    assert.deepEqual(await open('Graphics card'), ['Temperature', 'Power']);
    asked.length = 0;
    await pop.locator('.kit-rp-row', { hasText: 'Temperature' }).click();
    await pop.waitFor({ state: 'hidden' });
    await until(page, (s) => /\d/.test(document.querySelector(`${s} .kit-legend-table tbody tr:nth-child(2) td`)?.textContent ?? ''), CPU);
    // Only the new one was asked for (its day and its last ten minutes); of the others just the step still running.
    const long = asked.filter((a) => a.what === 'values' && !a.query.from.startsWith('-') && Number(a.query.to) - Number(a.query.from) > HOUR);
    assert.deepEqual(long.map((a) => a.query.readings), ['gpu.temp']);
    // Its own name, now that it isn't alone, and the other's with its device.
    assert.deepEqual((await table(page)).map((r) => [r[0], r[4]]), [['Temperature', '°C'], ['Temperature (Graphics card)', '°C']]);
    assert.deepEqual(await open('Cooler'), ['Coolant temperature', 'Pump speed']);
    await pop.locator('.kit-rp-row', { hasText: 'Pump speed' }).click();
    await until(page, (s) => document.querySelectorAll(`${s} .kit-legend-table tbody tr`).length === 3, CPU);
    const kept = () => page.evaluate(() => JSON.parse(localStorage.getItem('candela.sensors.charts') ?? '{}'));
    assert.deepEqual(await kept(), { cpu: ['gpu.temp', 'aio.pump_rpm'] });
    const lines = () => page.evaluate((s) => /** @type {any} */ (document.querySelector(`${s} cd-graph`)).series
      .map((/** @type {any} */ x) => [x.unit, x.axis ?? 'left', x.color, x.dash ?? 0]), CPU);
    const three = [['°C', 'left', 1, 0], ['°C', 'left', 2, 1], ['RPM', 'right', 4, 2]];
    assert.deepEqual(await lines(), three);
    // A graph has two scales: power is a third unit, so the graphics card has nothing more for it.
    await page.click(`${CPU} ${ADD}`);
    await pop.locator('.kit-rp-tile').first().waitFor();
    assert.deepEqual((await pop.locator('.kit-rp-tile').allInnerTexts()).map((x) => x.split('\n')[0]), ['Cooler', 'Storage']);
    await page.keyboard.press('Escape');
    await pop.waitFor({ state: 'hidden' });

    await page.reload();
    await ready(page, DAY);
    await until(page, (s) => document.querySelectorAll(`${s} .kit-legend-table tbody tr`).length === 3, CPU);
    assert.deepEqual(await lines(), three);
    // Taken off: the others keep their colours, and the focus is on the next one's ✕.
    await page.click(`${CPU} button[aria-label="Remove Temperature (Graphics card)"]`);
    await until(page, (s) => document.querySelectorAll(`${s} .kit-legend-table tbody tr`).length === 2, CPU);
    assert.deepEqual(await lines(), [three[0], three[2]]);
    await until(page, () => /^Remove .*[Pp]ump/.test(document.activeElement?.getAttribute('aria-label') ?? ''));
    await page.keyboard.press('Enter');
    await until(page, (s) => !document.querySelector(`${s} .kit-legend-table`), CPU);
    assert.match(await line(page), /^min [\d.]+ · avg [\d.]+ · max [\d.]+ °C$/);
    assert.deepEqual(await kept(), {});
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a third unit, kept from when the card’s own reading was another one, isn’t drawn on a wrong scale; its row stays, to take it off', async () => {
    const { page, problems, context } = await monitor({ span: DAY, charts: { cpu: ['gpu.power', 'aio.pump_rpm'] } });
    await until(page, (s) => document.querySelectorAll(`${s} .kit-legend-table tbody tr`).length === 3, CPU);
    await until(page, (s) => /\d/.test(document.querySelector(`${s} .kit-legend-table tbody tr:nth-child(2) td`)?.textContent ?? ''), CPU);
    assert.deepEqual((await table(page))[2].slice(1), ['–', '–', '–', 'rpm']);
    await page.focus(PLOT);
    await page.keyboard.press('End');
    assert.match(await reads(page), / W$/);
    await page.click(`${CPU} button[aria-label^="Remove"][aria-label*="ump"]`);
    await until(page, (s) => document.querySelectorAll(`${s} .kit-legend-table tbody tr`).length === 2, CPU);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the PC’s power, one part of it not recorded: “Log it” records just that part', async () => {
    const { page, problems, calls, context } = await monitor({ span: DAY });
    const note = page.locator('.mon-panel[data-panel="power"] .mon-pin-note');
    assert.match(String(await note.textContent()), /^\s*Since this page opened\s*Log it/);
    await note.locator('button').click();
    await until(page, () => /Logged from now on/.test(document.body.textContent ?? ''));
    assert.deepEqual(calls.find((c) => c.method === 'PUT' && c.path === '/api/history/settings')?.body, { readings: ['wireview.power', CPU_POWER], excluded: ['x'] });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('two pumps: the Cooling panel shows each, the one slow against its usual speed first', async () => {
    const measured = { fits: true, points: [[20, 1000], [50, 2500], [100, 4000]], stops_below: null, starts_at: null };
    const pump = (/** @type {string} */ channel, /** @type {number} */ rpm) => ({ device: 'hub', device_name: 'Hub', channel, name: channel, kind: 'pump', rpm, duty: 50, measured });
    const { page, problems, context } = await monitor({ span: DAY, channels: [pump('Pump 1', 2450), pump('Port 3', 900)] });
    await page.waitForSelector('.mon-panel[data-panel="cooling"]');
    const labels = await page.locator('.mon-panel[data-panel="cooling"] .mon-fig-k').allTextContents();
    assert.deepEqual(labels.filter((x) => x.startsWith('Pump')), ['Pump · Port 3', 'Pump 1']);
    // A speed is "rpm" here as on every page.
    assert.deepEqual(await page.locator('.mon-panel[data-panel="cooling"] .mon-fig-v .unit').allTextContents(), ['rpm', 'rpm']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Fans: a graphics card’s own fans are left out by the service’s mark, not by a word in a device’s name', async () => {
    const fan = (/** @type {string} */ device, /** @type {string} */ name, /** @type {object | null} */ gpu) => ({ device, device_name: name, channel: 'fan1', name: 'Fan 1', kind: 'fan', rpm: 900, duty: 40, gpu });
    const { page, problems, context } = await monitor({ span: DAY, channels: [
      fan('hub', 'Graphics workstation hub', null), fan('board', 'RTX case fan controller', null), fan('card', 'Some card', { name: 'Some card', vendor: 'nvidia', fan: 1 }),
    ] });
    await page.waitForSelector('.mon-panel[data-panel="fans"]');
    assert.match(String(await page.locator('.mon-panel[data-panel="fans"] .kit-card-head').textContent()), /2 fans/);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('from another computer the note stays, without “Log it”, which only the PC Candela runs on may do', async () => {
    const { page, problems, context } = await monitor({ span: DAY });
    await page.evaluate(async () => {
      const { store } = await import(/** @type {any} */ ('/js/core.js'));
      const { status } = await import(/** @type {any} */ ('/js/state.js'));
      store.status = { ...store.status, this_pc: false };
      status.value = { ...status.value, this_pc: false };
    });
    const note = page.locator('.mon-panel[data-panel="power"] .mon-pin-note');
    await until(page, () => !document.querySelector('.mon-panel[data-panel="power"] .mon-pin-note cd-button'));
    assert.match(String(await note.textContent()), /^\s*Since this page opened\s*$/);
    assert.equal(await note.locator('cd-button').count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('four readings are the most; a card’s own menu opens the chooser too; one that isn’t logged says so with “Log it”', async () => {
    const { page, problems, context } = await monitor({ span: DAY, charts: { cpu: ['gpu.temp', 'aio.pump_rpm', 'aio.coolant_temp'], 'gpu:pci-1-0-0': ['net.down'] } });
    await until(page, (s) => document.querySelectorAll(`${s} .kit-legend-table tbody tr`).length === 4, CPU);
    const full = page.locator(`${CPU} .mon-add button`).first();
    assert.equal(await full.isDisabled(), true);
    assert.equal(await full.getAttribute('aria-label'), 'This graph has 4 readings, the most there can be');
    await page.locator(GPU).click({ button: 'right', position: { x: 60, y: 20 } });
    const item = page.locator('[role="menu"]:popover-open .kit-menu-item', { hasText: 'Add a reading to this graph' });
    await item.click();
    await page.locator(`${GPU} .mon-add .mon-add-box`).waitFor();
    await page.keyboard.press('Escape');
    assert.match(String(await page.textContent(`${GPU} .mon-pin-note`)), /: since this page opened\s*Log it/);
    assert.equal(await page.locator(`${CPU} .mon-pin-note`).count(), 0);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  for (const scheme of /** @type {const} */ (['light', 'dark'])) {
    test(`390 px, ${scheme}, with a finger: nothing wider than the screen, targets of 44 px, a tap reads the graph and one elsewhere puts it away`, async () => {
      const { page, problems, context } = await monitor({ span: DAY, width: 390, scheme, touch: true, charts: { cpu: ['gpu.temp', 'aio.pump_rpm'] } });
      await until(page, (s) => document.querySelectorAll(`${s} .kit-legend-table tbody tr`).length === 3, CPU);
      assert.deepEqual(await page.evaluate(() => {
        const right = document.documentElement.clientWidth;
        return [document.scrollingElement?.scrollWidth, ...[...document.querySelectorAll('.mon-head *, .mon-panel *')].filter((el) => el.checkVisibility() && !el.closest('.vh') && el.getBoundingClientRect().right > right + 0.5).map((el) => el.className)];
      }), [390]);
      const { small } = await smallTargets(page, { within: `${CPU}, ${EVENTS}, .mon-head` });
      assert.deepEqual(small, []);
      // The chooser stays within its box.
      await page.locator(`${CPU} ${ADD}`).tap();
      await page.locator(`${CPU} .mon-add-box .kit-rp-tile`).first().waitFor();
      assert.equal(await page.evaluate((s) => {
        const right = (/** @type {string} */ q) => document.querySelector(`${s} ${q}`)?.getBoundingClientRect().right ?? NaN;
        return right('.kit-rp-tile') <= right('.mon-add-box') + 0.5 && right('.mon-add-box') <= 390;
      }, CPU), true);
      await page.keyboard.press('Escape');
      await page.locator(`${CPU} .mon-add-box`).waitFor({ state: 'hidden' });
      await page.locator(PLOT).scrollIntoViewIfNeeded();
      const box = /** @type {{ x: number, y: number, width: number, height: number }} */ (await page.locator(PLOT).boundingBox());
      const tip = page.locator(`${CPU} .kit-graph-tip`);
      await page.touchscreen.tap(box.x + box.width * 0.4, box.y + box.height / 2);
      await tip.waitFor({ state: 'visible' });
      const t = /** @type {{ x: number, width: number }} */ (await tip.boundingBox());
      assert.ok(t.x >= 0 && t.x + t.width <= 390, JSON.stringify(t));
      await page.locator(`${GPU} .mon-figs`).tap();
      await tip.waitFor({ state: 'hidden' });
      assert.deepEqual(problems, []);
      await context.close();
    });
  }

  test('on a phone all six spans are in view in every language, each wide enough for a finger', async () => {
    const { page, context } = await monitor({ span: HOUR, width: 390, touch: true });
    const said = new Set();
    for (const lang of ['de', 'fr', 'es', 'pt-BR', 'en']) {
      const r = await page.evaluate(async (l) => {
        const words = l === 'en' ? {} : Object.assign({}, ...(await Promise.all(['shell', 'monitor'].map((f) => import(`/js/i18n/${l}/${f}.js`)))).map((m) => m.default));
        (await import(/** @type {any} */ ('/js/lib/i18n.js'))).setLanguage(l, words);
        for (const el of document.querySelectorAll('*')) /** @type {any} */ (el).requestUpdate?.();
        await new Promise((ok) => { setTimeout(ok, 100); });
        const seg = /** @type {HTMLElement} */ (document.querySelector('.mon-head .seg'));
        const labels = [...seg.querySelectorAll('label')];
        return { words: labels.map((l) => l.textContent?.trim()), over: seg.scrollWidth - seg.clientWidth, least: Math.min(...labels.map((x) => x.getBoundingClientRect().width)), page: document.scrollingElement?.scrollWidth };
      }, lang);
      said.add(r.words[4]);
      assert.ok(r.over <= 0 && r.least >= 43.9 && r.page === 390, `${lang}: ${JSON.stringify(r)}`);
    }
    assert.deepEqual([...said], ['7 Tage', '7 jours', '7 días', '7 dias', '7 days']);
    await context.close();
  });

  test('nothing is asked for while the page is hidden; back, it takes up again', async () => {
    const { page, asked, calls, context } = await monitor({ span: HOUR });
    const hide = (/** @type {boolean} */ v) => page.evaluate((hidden) => {
      Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
      Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => (hidden ? 'hidden' : 'visible') });
      document.dispatchEvent(new Event('visibilitychange'));
    }, v);
    await hide(true);
    await page.waitForTimeout(300);
    asked.length = calls.length = 0;
    await page.waitForTimeout(2500);
    assert.deepEqual([asked, calls], [[], []]);
    await hide(false);
    await page.waitForTimeout(1500);
    assert.ok(calls.some((c) => c.path === '/api/sensors'), 'the readings come again');
    await context.close();
  });
});
