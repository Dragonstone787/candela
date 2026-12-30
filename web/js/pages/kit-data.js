// @ts-check
// The kit page's data components (#/kit): readings, gauges, meters, graphs,
// clock charts, tables, sensor cards, fans, power pins and device drawings,
// in each of their states, fed by a pretend PC that changes once a second while
// the page is open.
// The browser tests, the screenshots and `npm run bench:graphs` use them.

import { html } from '../base/lit.js';
import { genericDrawing } from '../lib/drawing.js';
import { Series } from '../lib/series.js';

/** A smooth, believable reading: the same every time for the same seed. @param {number} seed */
function wave(seed) {
  let a = seed >>> 0;
  const rnd = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  let w = 0;
  return (/** @type {number} */ k) => {
    w = w * 0.9 + (rnd() - 0.5) * 0.4;
    return 0.6 * Math.sin(k / 23 + seed) + 0.25 * Math.sin(k / 7 + seed * 2) + 0.5 * w;
  };
}

/**
 * One reading of the pretend PC: a series of its last `size` seconds, its value
 * now, and how it moves.
 */
class Pretend {
  /** @param {number} seed @param {number} base @param {number} swing @param {{ size?: number, at?: number, floor?: number }} [o] */
  constructor(seed, base, swing, { size = 600, at = Date.now(), floor = -Infinity } = {}) {
    this.next = wave(seed);
    this.base = base;
    this.swing = swing;
    this.floor = floor;
    this.k = 0;
    this.series = new Series(size);
    const start = Math.floor(at / 1000) * 1000 - (size - 1) * 1000;
    for (let i = 0; i < size; i++) this.series.add(this.make(), start + i * 1000);
    this.series.version++;
  }

  make() {
    return Math.max(this.floor, this.base + this.swing * this.next(this.k++));
  }

  /** Takes the next second's value. @param {number} t */
  step(t) {
    this.series.push(this.make(), t);
  }

  get value() {
    return this.series.last;
  }
}

const SECOND = 1000, MINUTE = 60 * SECOND, HOUR = 60 * MINUTE;

/**
 * A day of a reading, a value a minute, ending at `at`: for the history graph.
 * @param {number} seed @param {number} base @param {number} swing @param {number} at
 */
function day(seed, base, swing, at) {
  const next = wave(seed);
  const end = Math.floor(at / MINUTE) * MINUTE;
  const times = [], values = [];
  for (let k = 0; k < 1440; k++) {
    times.push(end - (1439 - k) * MINUTE);
    // Busy in the evening, quiet at night.
    const hour = new Date(times[k]).getHours();
    const busy = hour >= 18 || hour < 1 ? 1 : hour >= 9 ? 0.5 : 0;
    values.push(base + swing * (busy + 0.35 * next(k)));
  }
  return Series.from(times, values);
}

/** The steps of the week below, and what of it was recorded: not the first day, and not a night in the middle. */
const STEP = 30 * MINUTE, WEEK = 336, OFF = [150, 172];

/**
 * A week of a reading as the service keeps it: each half hour's average, lowest
 * and highest, ending at `at`, with a day before it was recorded and a night the
 * PC was off.
 * @param {number} seed @param {number} base @param {number} swing @param {number} at
 */
function week(seed, base, swing, at) {
  const next = wave(seed), spread = wave(seed + 1);
  const end = Math.floor(at / STEP) * STEP;
  const times = [], low = [], avg = [], high = [];
  for (let k = 48; k < WEEK; k++) {
    if (k >= OFF[0] && k < OFF[1]) continue;
    const v = base + swing * next(k), by = swing * (0.35 + 0.3 * Math.abs(spread(k)));
    times.push(end - (WEEK - 1 - k) * STEP);
    low.push(v - by);
    avg.push(v);
    high.push(v + by);
  }
  return { data: Series.from(times, avg), low: Series.from(times, low), high: Series.from(times, high) };
}

/**
 * Ten minutes of a reading with a stretch without values (the sensor said
 * nothing) and two minutes missing (the service was stopped), ending at `at`.
 * @param {number} at
 */
function gappy(at) {
  const next = wave(21);
  const end = Math.floor(at / SECOND) * SECOND;
  const s = new Series(600);
  for (let k = 0; k < 600; k++) {
    const t = end - (599 - k) * SECOND;
    if (k >= 300 && k < 420) continue;
    s.add(k >= 150 && k < 200 ? NaN : 1200 + 90 * next(k), t);
  }
  s.version++;
  return s;
}

/**
 * The pretend PC's devices for the drawings: drawn by lib/drawing.js from their
 * zones (as for a service without drawings), each with its place in the frames.
 */
const ART = (() => {
  // An AIO: three fans of 8 LEDs each in a row, the pump head below with a screen.
  const fanRing = [];
  for (let f = 0; f < 3; f++) {
    for (let i = 0; i < 8; i++) {
      const a = (Math.PI * 2 * i) / 8;
      fanRing.push([(f + 0.5) / 3 + 0.133 * Math.sin(a), 0.5 - 0.318 * Math.cos(a)]);
    }
  }
  // A keyboard: four full rows of 15 keys, and a bottom row with a space bar.
  const map = [];
  let led = 0;
  for (let cell = 0; cell < 75; cell++) {
    const bottom = cell >= 60, col = cell % 15;
    map.push(!bottom || col < 3 || col === 7 || col > 11 ? led++ : null);
  }
  const list = [
    { key: 'fan', label: 'SL-INF fan', kind: 'Fan', dev: { info: { kind: 'fan' }, zones: [{ name: 'Fan', led_count: 16, layout: { type: 'ring' } }] } },
    { key: 'aio', label: 'Galahad II LCD', kind: 'AIO cooler', lcd: { id: 'lcd' }, dev: { info: { kind: 'cooler' }, zones: [
      { name: 'Fans', led_count: 24, layout: { type: 'points', points: fanRing }, rect: [0, 0, 1, 0.42] },
      { name: 'Pump', led_count: 16, layout: { type: 'ring' }, rect: [0.3, 0.5, 0.4, 0.46] },
    ] } },
    { key: 'keyboard', label: 'Q6 HE keyboard', kind: 'Keyboard', dev: { info: { kind: 'keyboard' }, zones: [{ name: 'Keys', led_count: led, layout: { type: 'matrix', width: 15, height: 5, map } }] } },
    { key: 'memory', label: 'Memory, slot A2', kind: 'Memory', dev: { info: { kind: 'memory' }, zones: [{ name: 'Light bar', led_count: 10, layout: { type: 'linear' } }] } },
    { key: 'gpu', label: 'Graphics card', kind: 'Graphics card', dev: { info: { kind: 'gpu' }, zones: [{ name: 'Edge', led_count: 22, layout: { type: 'linear' } }] } },
    { key: 'strip', label: 'Desk strip', kind: 'LED strip', dev: { info: { kind: 'strip' }, zones: [{ name: 'Strip', led_count: 60, layout: { type: 'linear' } }] } },
    { key: 'own', label: 'Wireless fan 3', kind: 'Fan', dev: { info: { kind: 'fan' }, zones: [{ name: 'Fan', led_count: 16, layout: { type: 'ring' } }] } },
  ];
  let start = 0;
  const devices = list.map((d) => {
    const n = d.dev.zones.reduce((a, z) => a + z.led_count, 0);
    const out = { ...d, start, drawing: genericDrawing(d.dev, { lcd: d.lcd || null, kindLabel: d.kind, driverLeds: n }) };
    start += n;
    return out;
  });
  return { devices: Object.fromEntries(devices.map((d) => [d.key, d])), count: start };
})();

/** Red, green and blue (0–255) of a hue (degrees) at full brightness. @param {number} h @param {number} s */
function hue(h, s) {
  const f = (/** @type {number} */ n) => {
    const k = (n + h / 60) % 6;
    return Math.round(255 * (1 - s * Math.max(0, Math.min(k, 4 - k, 1))));
  };
  return [f(5), f(3), f(1)];
}

/**
 * A pretend live preview of every LED of the pretend PC (frames as the service
 * sends them: a type byte, a generation, then red, green and blue of each LED):
 * a slow rainbow that moves on once a second. The colours are the lighting's,
 * not the page's.
 */
class PretendLeds {
  /** @param {number} count */
  constructor(count) {
    this.count = count;
    this.k = 0;
    /** @type {Uint8Array | null} */
    this.frame = null;
    /** @type {Set<() => void>} */
    this.fns = new Set();
    this.paint();
  }

  /** @param {() => void} fn */
  watch(fn) {
    this.fns.add(fn);
    return () => { this.fns.delete(fn); };
  }

  step() {
    this.k++;
    this.paint();
    for (const fn of this.fns) fn();
  }

  paint() {
    const f = new Uint8Array(5 + 3 * this.count);
    f[0] = 1;
    new DataView(f.buffer).setUint32(1, 1, true);
    for (let i = 0; i < this.count; i++) f.set(hue((i * 9 + this.k * 24) % 360, 0.8), 5 + 3 * i);
    this.frame = f;
  }
}

/** The keyboard's own colours (no frames): rows in turn. */
const KEY_COLOURS = (() => {
  const n = ART.devices.keyboard.dev.zones[0].led_count;
  const out = new Uint8Array(3 * n);
  for (let i = 0; i < n; i++) out.set(hue(190 + Math.floor(i / 15) * 22, 0.75), 3 * i);
  return out;
})();

/** @type {string | null} */
let lcdPicture = null;
/**
 * What the pretend pump head's screen shows: the coolant temperature, as a
 * picture (its colours are the screen's, not the page's).
 */
function screenPicture() {
  if (lcdPicture) return lcdPicture;
  const c = document.createElement('canvas');
  c.width = c.height = 240;
  const g = /** @type {CanvasRenderingContext2D} */ (c.getContext('2d'));
  g.fillStyle = 'rgb(8,10,14)';
  g.fillRect(0, 0, 240, 240);
  g.lineWidth = 10;
  g.strokeStyle = 'rgb(64,160,255)';
  g.beginPath();
  g.arc(120, 120, 96, Math.PI * 0.75, Math.PI * 1.85);
  g.stroke();
  g.fillStyle = 'rgb(240,244,250)';
  g.textAlign = 'center';
  g.font = '600 54px system-ui, sans-serif';
  g.fillText('34°', 120, 138);
  g.font = '500 20px system-ui, sans-serif';
  g.fillStyle = 'rgb(150,160,175)';
  g.fillText('Coolant', 120, 172);
  lcdPicture = c.toDataURL('image/png');
  return lcdPicture;
}

/** The pretend PC's readings, made once and moved while the kit page is open. */
export function pretendPc(at = Date.now()) {
  const pc = {
    cpuTemp: new Pretend(1, 62, 7, { at }),
    cpuLoad: new Pretend(3, 38, 14, { at, floor: 0 }),
    gpuTemp: new Pretend(7, 60, 5, { at }),
    coolant: new Pretend(5, 34.2, 1, { at }),
    power: new Pretend(11, 410, 30, { at }),
    clock: new Pretend(13, 2800, 40, { at }),
    pump: new Pretend(15, 2840, 30, { at }),
    gpuFans: new Pretend(17, 1420, 60, { at }),
  };
  const sec = Math.floor(at / SECOND) * SECOND;
  /** @type {import('../kit/graph.js').GraphEvent[]} */
  const events = [
    { t: sec - 520 * SECOND, label: 'Profile: Quiet' },
    { t: sec - 380 * SECOND, label: 'Game started' },
    { t: sec - 250 * SECOND, label: 'Hot spot over 85 °C', tone: 'warn' },
    { t: sec - 95 * SECOND, label: 'Pump to 70 %' },
  ];
  const dayEnd = Math.floor(at / MINUTE) * MINUTE;
  /** @type {import('../kit/graph.js').GraphEvent[]} */
  const dayEvents = [
    { t: dayEnd - 20 * HOUR, label: 'Candela started' },
    { t: dayEnd - 6 * HOUR, label: 'Game started' },
    { t: dayEnd - 3 * HOUR - 20 * MINUTE, label: 'GPU fans stopped', tone: 'bad' },
    { t: dayEnd - 3 * HOUR, label: 'Game ended' },
  ];
  const weekEnd = Math.floor(at / STEP) * STEP, weekStart = weekEnd - WEEK * STEP;
  const inWeek = (/** @type {number} */ k) => weekStart + k * STEP;
  const weekGpu = week(43, 58, 14, at);
  return {
    ...pc,
    leds: new PretendLeds(ART.count),
    events,
    dayEvents,
    day: { from: dayEnd - 24 * HOUR, to: dayEnd },
    week: { from: weekStart, to: weekEnd, since: inWeek(48) },
    /** The graphs' readings, made once so the graphs keep them between renders. */
    graphs: {
      temps: [
        { key: 'cpu', label: 'CPU package', unit: '°C', data: pc.cpuTemp.series },
        { key: 'gpu', label: 'GPU core', unit: '°C', data: pc.gpuTemp.series },
        { key: 'coolant', label: 'Coolant', unit: '°C', data: pc.coolant.series },
      ],
      power: [
        { key: 'power', label: 'Package power', unit: 'W', data: pc.power.series },
        { key: 'pump', label: 'Pump', unit: 'rpm', data: pc.pump.series, axis: /** @type {const} */ ('right'), color: 3 },
      ],
      loading: [{ key: 'gpu', label: 'GPU core', unit: '°C', data: new Series(10) }],
      empty: [{ key: 'fan3', label: 'Hub fan 3', unit: 'rpm', data: new Series(10) }],
      gaps: [{ key: 'fan2', label: 'Wireless fan 2', unit: 'rpm', data: gappy(at), color: 2 }],
      day: [
        { key: 'cpu', label: 'CPU package', unit: '°C', data: day(31, 48, 22, at) },
        { key: 'gpu', label: 'GPU core', unit: '°C', data: day(33, 42, 28, at) },
        { key: 'coolant', label: 'Coolant', unit: '°C', data: day(35, 30, 6, at), hidden: true },
      ],
      weekOne: [{ key: 'gpu', label: 'GPU core', unit: '°C', ...weekGpu }],
      week: [
        { key: 'gpu', label: 'GPU core', unit: '°C', ...weekGpu },
        { key: 'cpu', label: 'CPU package', unit: '°C', ...week(41, 52, 12, at), color: 2, dash: 1, removable: true },
        { key: 'pump', label: 'Pump', unit: 'rpm', ...week(45, 2500, 260, at), color: 4, dash: 2, axis: /** @type {const} */ ('right'), range: /** @type {[number, number]} */ ([0, 3000]), removable: true },
        { key: 'coolant', label: 'Coolant', unit: '°C', ...week(47, 33, 3, at), color: 3, dash: 3, removable: true },
      ],
    },
  };
}

/** @typedef {ReturnType<typeof pretendPc>} Pc */

/**
 * Moves every reading on by a second, until `life` aborts.
 * @param {Pc} pc @param {() => void} changed @param {AbortSignal} life
 */
export function runPretend(pc, changed, life) {
  const timer = setInterval(() => {
    const t = Math.floor(Date.now() / 1000) * 1000;
    for (const r of Object.values(pc)) if (r instanceof Pretend || r instanceof PretendLeds) r.step(t);
    changed();
  }, 1000);
  life.addEventListener('abort', () => clearInterval(timer), { once: true });
}

/** Readings: big numbers, gauges and meters in each of their states. @param {Pc} pc */
export function readingsCard(pc) {
  return html`<cd-card heading="Readings">
    <cd-grid min="150px" gap="s">
      <cd-card><cd-stat label="CPU load" icon="s-load" kind="load" .value=${pc.cpuLoad.value} unit="%" sub="effective clock 5.4 GHz" .trend=${pc.cpuLoad.series} .span=${120000}></cd-stat></cd-card>
      <cd-card><cd-stat label="Coolant" icon="pump" kind="temperature" .value=${pc.coolant.value} unit="°C" sub="9.1 °C over the room" .trend=${pc.coolant.series} .span=${120000} href="#/kit"></cd-stat></cd-card>
      <cd-card><cd-stat label="Hot spot" icon="s-temperature" kind="temperature" .value=${88.4} unit="°C" warn="85" limit="95" sub="max 91 °C this session"></cd-stat></cd-card>
      <cd-card><cd-stat label="GPU fans" icon="fan" kind="fan" .value=${0} unit="rpm" tone="bad" sub="3 fans, all stopped"></cd-stat></cd-card>
      <cd-card><cd-stat label="Room" icon="s-temperature" kind="temperature" .value=${25.1} unit="°C" stale .seen=${Date.now() - 125000}></cd-stat></cd-card>
      <cd-card><cd-stat label="Board power" icon="s-power" kind="power" loading unit="W"></cd-stat></cd-card>
      <cd-card><cd-stat label="Whole PC (estimate)" icon="s-power" kind="power" .value=${612} unit="W" rows="1"></cd-stat></cd-card>
      <cd-card><cd-stat label="No value" icon="s-other" unit="V" rows="1"></cd-stat></cd-card>
      <cd-card><cd-gauge label="CPU temperature" icon="s-temperature" kind="temperature" .value=${pc.cpuTemp.value} unit="°C" min="20" max="100" warn="85" limit="95" sub="max 71 °C · Tctl"></cd-gauge></cd-card>
      <cd-card><cd-gauge label="GPU temperature" icon="k-gpu" kind="temperature" .value=${87} unit="°C" min="20" max="100" warn="83" limit="90" sub="hot spot 96 °C"></cd-gauge></cd-card>
      <cd-card><cd-gauge label="Pump" icon="pump" kind="fan" .value=${pc.pump.value} unit="rpm" min="0" max="4000" sub="70 % duty"></cd-gauge></cd-card>
      <cd-card><cd-gauge label="GPU load" icon="s-load" kind="load" loading min="0" max="100" unit="%"></cd-gauge></cd-card>
      <cd-card><cd-meter label="Memory" icon="k-memory" kind="clock" .value=${21.4} .total=${64} unit="GB"></cd-meter></cd-card>
      <cd-card><cd-meter label="Graphics memory" icon="k-gpu" kind="clock" .value=${22.9} .total=${24} unit="GB" warn="21.6"></cd-meter></cd-card>
      <cd-card><cd-meter label="System disk" icon="s-data" kind="clock" .value=${1.96} .total=${2} unit="TB" digits="2" limit="1.9"></cd-meter></cd-card>
      <cd-card><cd-meter label="Swap" icon="s-data" kind="clock" stale .seen=${Date.now() - 40000} .value=${3.1} .total=${16} unit="GB"></cd-meter></cd-card>
    </cd-grid>
  </cd-card>`;
}

/**
 * Graphs: several readings with events and a shared cursor, a second scale,
 * the timeline under them, and a graph loading, one without values, one with
 * gaps, a day of history to zoom into, and a week of it: a reading with its band
 * and four together, with what wasn't recorded.
 * @param {Pc} pc
 */
export function graphsCard(pc) {
  const g = pc.graphs;
  const legend = g.temps.map((s, i) => ({ ...s, color: i + 1, stats: s.data.stats() }));
  return html`<cd-card heading="Graphs">
    <cd-stack>
      <cd-graph label="Temperatures" sync="kit" stats .series=${g.temps} .events=${pc.events}></cd-graph>
      <cd-graph label="Power and pump" sync="kit" rows="2" .series=${g.power} .events=${pc.events}></cd-graph>
      <cd-timeline label="What happened" sync="kit" .events=${pc.events}></cd-timeline>
      <cd-graph label="GPU core, loading" rows="2" loading .series=${g.loading}></cd-graph>
      <cd-graph label="Hub fan 3, no values" rows="2" .series=${g.empty}></cd-graph>
      <cd-graph label="Wireless fan 2, with gaps" rows="2" .series=${g.gaps}></cd-graph>
      <cd-graph label="The last 24 hours" sync="day" stats .from=${pc.day.from} .to=${pc.day.to} .series=${g.day} .events=${pc.dayEvents}></cd-graph>
      <cd-timeline label="What happened today" sync="day" .from=${pc.day.from} .to=${pc.day.to} .events=${pc.dayEvents}></cd-timeline>
      <cd-graph label="GPU core, 7 days" sync="week" legend="table" stats empty .from=${pc.week.from} .to=${pc.week.to} .since=${pc.week.since} .series=${g.weekOne}></cd-graph>
      <cd-graph label="Four readings, 7 days" sync="week" legend="table" stats empty .from=${pc.week.from} .to=${pc.week.to} .since=${pc.week.since} .series=${g.week}></cd-graph>
      <cd-legend label="A legend on its own" stats .items=${legend}></cd-legend>
    </cd-stack>
  </cd-card>`;
}

/**
 * Sensors: a device's readings in a card (high, stopped and stale ones among
 * them), and single readings on a line of their own.
 * @param {Pc} pc
 */
export function sensorsCard(pc) {
  const st = (/** @type {Pretend} */ r) => r.series.stats();
  const cpu = [
    { key: 'cpu.temp', label: 'CPU package', kind: 'temperature', unit: '°C', value: pc.cpuTemp.value, ...pick(st(pc.cpuTemp)), warn: 85, limit: 95, trend: pc.cpuTemp.series },
    { key: 'cpu.hot', label: 'Hot spot', kind: 'temperature', unit: '°C', value: 88.4, min: 61.2, max: 91.0, warn: 85, limit: 95, trend: pc.gpuTemp.series },
    { key: 'cpu.load', label: 'Total load', kind: 'load', unit: '%', value: pc.cpuLoad.value, ...pick(st(pc.cpuLoad)), trend: pc.cpuLoad.series },
    { key: 'cpu.clock', label: 'Effective clock', kind: 'clock', unit: 'MHz', value: pc.clock.value, ...pick(st(pc.clock)), trend: pc.clock.series },
    { key: 'cpu.power', label: 'Package power', kind: 'power', unit: 'W', value: pc.power.value / 3, min: 61, max: 162, trend: pc.power.series },
    { key: 'cpu.fan', label: 'CPU fan', kind: 'fan', unit: 'rpm', value: 0, min: 0, max: 1240, stopped: true, title: 'Driven at 38 %, turning at 0 rpm' },
    { key: 'cpu.vcore', label: 'Core voltage', kind: 'voltage', unit: 'V', value: 1.184, min: 0.912, max: 1.312, stale: true },
  ];
  const cooler = [
    { key: 'aio.coolant', label: 'Coolant', kind: 'temperature', unit: '°C', value: pc.coolant.value, ...pick(st(pc.coolant)), trend: pc.coolant.series },
    { key: 'aio.pump', label: 'Pump', kind: 'pump', unit: 'rpm', value: pc.pump.value, ...pick(st(pc.pump)), trend: pc.pump.series },
    { key: 'aio.fan1', label: 'Fan 1', kind: 'fan', unit: 'rpm', value: pc.gpuFans.value, ...pick(st(pc.gpuFans)), trend: pc.gpuFans.series },
  ];
  return html`<cd-card heading="Sensors">
    <cd-stack>
      <cd-sensor-card heading="Processor" hint="7 readings" .readings=${cpu}></cd-sensor-card>
      <cd-sensor-card heading="Galahad II LCD" hint="3 readings" .readings=${cooler}></cd-sensor-card>
      <div>
        <cd-sensor-row .reading=${cooler[0]} href="#/kit"></cd-sensor-row>
        <cd-sensor-row .reading=${cpu[1]}></cd-sensor-row>
        <cd-sensor-row .reading=${{ ...cpu[5], label: 'Wireless fan 3' }}></cd-sensor-row>
        <cd-sensor-row .reading=${cpu[6]}></cd-sensor-row>
      </div>
    </cd-stack>
  </cd-card>`;
}

/** The minimum and maximum of a reading's stats. @param {{ min: number, max: number }} s */
const pick = (s) => ({ min: s.min, max: s.max });

/**
 * The memory chips of a card, as lib/gpu-live.js `memLayoutOf` gives them.
 * @param {{ top: number, left: number, right: number, bottom: number }} front
 * @param {object} more
 * @returns {import('../lib/gpu-live.js').MemLayout}
 */
const chips = (front, more) => ({
  front, perSide: front.top + front.left + front.right + front.bottom, clamshell: false, chips: null, chipGb: null, type: null, bus: null, chip: null, reference: true, ...more,
});

/**
 * Graphics cards' thermal maps (<cd-gpu-map>): an RX 7900 XTX with its memory,
 * cache dies and voltage regulators; an RTX 3090 with chips on both sides; an
 * RTX 4090 with its memory over the warning; a ROG Astral with Power Detector+'s
 * board spots and connector.
 * @type {{ label: string, map: import('../lib/gpu-live.js').GpuMap }[]}
 */
const GPU_MAPS = [
  { label: 'Thermal map, RX 7900 XTX', map: { core: 63, hotspot: 86, memory: 74, cache: 71, vrm: { core: 68, soc: 55, memory: 64 }, board: null, connector: null, fanRpm: 1712,
    layout: chips({ top: 4, left: 0, right: 4, bottom: 4 }, { chips: 12, chipGb: 2, type: 'GDDR6', bus: 384, chip: 'Navi 31' }) } },
  { label: 'Thermal map, RTX 3090', map: { core: 62, hotspot: 74, memory: 78, cache: null, vrm: null, board: null, connector: null, fanRpm: 1380,
    layout: chips({ top: 3, left: 4, right: 4, bottom: 1 }, { clamshell: true, chips: 24, chipGb: 1, type: 'GDDR6X', bus: 384, chip: 'GA102' }) } },
  { label: 'Thermal map, RTX 4090, memory hot', map: { core: 71, hotspot: 84, memory: 98, cache: null, vrm: null, board: null, connector: null, fanRpm: null,
    layout: chips({ top: 3, left: 4, right: 4, bottom: 1 }, { chips: 12, chipGb: 2, type: 'GDDR6X', bus: 384, chip: 'AD102' }) } },
  { label: 'Thermal map, ROG Astral', map: { core: 38, hotspot: null, memory: null, cache: null, vrm: null, board: { top: 40.2, left: 39.4, right: 40, bottom: 41 }, connector: { watts: 583, level: 'normal' }, fanRpm: 1240,
    layout: chips({ top: 4, left: 5, right: 5, bottom: 2 }, { chips: 16, chipGb: 2, type: 'GDDR7', bus: 512, chip: 'GB202' }) } },
];

/**
 * Fans and pumps (one stopped, one off), the current on a 12V-2x6 connector's
 * pins (normal, a pin over the warning, one over the limit, stale and loading),
 * and graphics cards' thermal maps.
 * @param {Pc} pc
 */
export function coolingCard(pc) {
  /** @type {import('../kit/fans.js').Fan[]} */
  const fans = [
    { key: 'pump', label: 'Pump · Galahad II', kind: 'pump', rpm: pc.pump.value, duty: 70 },
    { key: 'hub1', label: 'Hub fan 1 · front', rpm: pc.gpuFans.value, duty: 45 },
    { key: 'hub2', label: 'Hub fans 2 and 3', rpm: pc.gpuFans.value - 12, duty: 45 },
    { key: 'w3', label: 'Wireless 3 · top', rpm: 0, duty: 45 },
    { key: 'gpu', label: 'GPU fans', rpm: 0, duty: 0 },
    { key: 'cpu', label: 'CPU fan', rpm: 920, duty: 38 },
  ];
  const ok = [8.1, 8.4, 8.6, 8.0, 7.9, 8.2];
  const hot = [8.8, 9.9, 8.6, 8.1, 7.4, 8.2];
  const melting = [6.2, 11.2, 7.1, 6.0, 5.8, 6.4];
  return html`<cd-card heading="Cooling and power">
    <cd-stack>
      <cd-fans href="#/kit" .fans=${fans}></cd-fans>
      <cd-fans label="Fans, loading" loading></cd-fans>
      <cd-grid min="160px" gap="s">
        <cd-card><cd-pins label="12V-2x6" .pins=${ok} .volts=${12.1}></cd-pins></cd-card>
        <cd-card><cd-pins label="12V-2x6, a pin high" .pins=${hot} .volts=${12.08}></cd-pins></cd-card>
        <cd-card><cd-pins label="12V-2x6, over the limit" .pins=${melting} .volts=${12.02} limit="10.5" rows="3"></cd-pins></cd-card>
        <cd-card><cd-pins label="12V-2x6, not updating" .pins=${ok} .volts=${12.1} stale .seen=${Date.now() - 65000}></cd-pins></cd-card>
        <cd-card><cd-pins label="12V-2x6, loading" loading></cd-pins></cd-card>
      </cd-grid>
      <cd-grid min="240px" gap="s">
        ${GPU_MAPS.map((g) => html`<cd-card><cd-gpu-map label=${g.label} .map=${g.map}></cd-gpu-map></cd-card>`)}
      </cd-grid>
    </cd-stack>
  </cd-card>`;
}

/** Every reading in one table: sortable, with a header that stays and a column picker. */
const TABLE_ROWS = (() => {
  const devices = ['Processor', 'RTX 5090', 'Galahad II LCD', 'UNI HUB SL-INF', 'Motherboard'];
  const kinds = [['temperature', '°C', 30, 60], ['fan', 'rpm', 600, 1400], ['power', 'W', 5, 300], ['load', '%', 0, 100], ['clock', 'MHz', 800, 2800]];
  const next = wave(41);
  const rows = [];
  for (let i = 0; i < 36; i++) {
    const [kind, unit, lo, span] = /** @type {[string, string, number, number]} */ (kinds[i % kinds.length]);
    const v = lo + span * (0.5 + 0.4 * next(i * 3));
    rows.push({
      key: `r${i}`, name: `${kind === 'fan' ? 'Fan' : kind === 'temperature' ? 'Sensor' : kind[0].toUpperCase() + kind.slice(1)} ${Math.floor(i / kinds.length) + 1}`,
      device: devices[i % devices.length], kind, unit,
      now: v, min: v * 0.82, max: v * 1.17, avg: v * 0.97,
    });
  }
  rows.push({ key: 'r-none', name: 'Sensor without a value', device: 'Motherboard', kind: 'temperature', unit: '°C', now: null, min: null, max: null, avg: null });
  return rows;
})();

/** @typedef {typeof TABLE_ROWS[number]} TableRow */

/** @param {number | null} v @param {TableRow} r */
const cellOf = (v, r) => (v === null ? '–' : `${new Intl.NumberFormat('en-US', { maximumFractionDigits: r.unit === '°C' ? 1 : 0 }).format(v)} ${r.unit}`);

/** @type {import('../kit/table.js').TableColumn<TableRow>[]} */
const TABLE_COLUMNS = [
  { key: 'name', label: 'Reading', fixed: true },
  { key: 'device', label: 'Device' },
  { key: 'kind', label: 'Kind', hidden: true },
  { key: 'now', label: 'Now', align: 'end', cell: (r) => cellOf(r.now, r) },
  { key: 'min', label: 'Min', align: 'end', cell: (r) => cellOf(r.min, r) },
  { key: 'avg', label: 'Avg', align: 'end', cell: (r) => cellOf(r.avg, r) },
  { key: 'max', label: 'Max', align: 'end', cell: (r) => cellOf(r.max, r) },
];

/**
 * A run's coverage as the GPU stability test counts it (15 MHz × 12.5 mV
 * cells): idle at 210 MHz, then the load between 1,875 and 1,995 MHz, one wrong
 * result at 1,905 MHz and 900 mV.
 * @type {import('../lib/clock-chart.js').CoverageCell[]}
 */
const CELLS = (() => {
  const out = [{ clock_mhz: 210, volt_mv: 675, seconds: 21, busy_seconds: 0, samples: 42, errors: 0, max_temp_c: 44 }];
  const at = [[1875, 887.5, 6], [1875, 900, 9], [1890, 900, 48], [1905, 900, 61], [1905, 912.5, 12], [1920, 912.5, 37], [1935, 912.5, 22],
    [1950, 925, 14], [1965, 925, 5], [1995, 937.5, 1.5]];
  for (const [clock, volt, s] of at) {
    out.push({ clock_mhz: clock, volt_mv: volt, seconds: s, busy_seconds: s * 0.9, samples: Math.round(s * 2), errors: clock === 1905 && volt === 900 ? 1 : 0, max_temp_c: 60 + s / 10 });
  }
  return out;
})();

/** A card's last seconds before a crash, a reading each second, the last where it crashed. */
const CRASH = [1888, 1888, 1873, 1888, 1858, 1843, 1783].map((clock, i) => ({ at: 1000 * i, clock_mhz: clock, volt_mv: i === 6 ? 875 : 893.75 - (i % 3) * 6.25 }));

/**
 * A search for less voltage, a reading a second: stock, two values that held, one
 * that didn't, and one being tried; each needs less voltage for the same clock.
 */
const SEARCH = (() => {
  const tried = /** @type {const} */ ([['stock', 'Stock', 'held', 0], ['try', '+60 MHz', 'held', 60], ['try', '+120 MHz', 'held', 120], ['try', '+240 MHz', 'failed', 240], ['try', '+180 MHz', 'now', 180]]);
  const from = Date.now() - 1000 * tried.length * 64;
  /** @type {import('../lib/clock-chart.js').Point[]} */
  const points = [];
  tried.forEach(([, , , offset], group) => {
    for (let i = 0; i < 64; i++) {
      const w = Math.sin(points.length * 1.7) * 0.6 + Math.sin(points.length * 0.37) * 0.4;
      const idle = i < 4;
      const down = Math.max(0, (i > 40 ? 210 : 90) - offset * 0.5 + w * 24);
      const mhz = idle ? 585 : Math.min(2820, Math.round((2820 - down) / 15) * 15);
      const power = idle ? 62 : i > 40 ? 594 - offset * 0.12 + w * 4 : 520 - offset * 0.4 + w * 9;
      points.push({
        at: from + points.length * 1000, clock_mhz: mhz, volt_mv: idle ? 815 : Math.round((800 + (mhz - offset - 2200) / 2.53) / 5) * 5, power_w: power,
        temp_c: 48 + power / 34 - 6 * Math.exp(-i / 12), hotspot_c: 58 + power / 30, vram_c: 60 + power / 60, pin_a: power / 11.9 / 6 + 0.3, load_pct: idle ? 2 : 99, step: i > 40 ? 'power' : 'heavy', group,
      });
    }
  });
  return { run: 'kit', points, power_limit_w: 600, pin_rating_a: 9.5, groups: tried.map(([kind, text, state], id) => ({ id, kind, text, state })) };
})();

/** The same search on a card whose voltage isn't read. */
const NO_VOLTS = SEARCH.points.map((p) => ({ ...p, volt_mv: null, pin_a: null }));

/**
 * Voltage and clock under load: a search with what it tried and its readings over time, the same on a card
 * whose voltage isn't read (over time), a saved run with a wrong result, one
 * without voltages, a crash's last seconds with where it crashed, and nothing yet.
 */
export function clockChartCard() {
  return html`<cd-card heading="Voltage and clock">
    <cd-stack>
      <cd-clock-chart label="A search" run="kit" .points=${SEARCH.points} .groups=${SEARCH.groups} .notes=${{ 3: '1 wrong result' }}></cd-clock-chart>
      <cd-run-charts label="A search over time" .points=${SEARCH.points} .groups=${SEARCH.groups} .powerLimit=${SEARCH.power_limit_w} .pinRating=${SEARCH.pin_rating_a}
        .names=${{ heavy: 'Heavy load', power: 'Full power' }}></cd-run-charts>
      <cd-clock-chart small label="A search, voltage not read" run="kit-time" .points=${NO_VOLTS} .groups=${SEARCH.groups}></cd-clock-chart>
      <cd-grid min="360px">
        <cd-clock-chart small label="A saved run" .cells=${CELLS}></cd-clock-chart>
        <cd-clock-chart small label="A saved run, voltage not read" .cells=${CELLS.map((c) => ({ ...c, volt_mv: null }))}></cd-clock-chart>
        <cd-clock-chart small label="Where it crashed" .points=${CRASH} .mark=${{ clock_mhz: 1783, volt_mv: 875 }}></cd-clock-chart>
        <cd-clock-chart small label="Nothing yet" .cells=${[]}></cd-clock-chart>
      </cd-grid>
    </cd-stack>
  </cd-card>`;
}

/** A table of every reading, and one with nothing in it. */
export function tableCard() {
  return html`<cd-card heading="Table">
    <cd-stack>
      <cd-table label="Every reading" picker pin-first .height=${260} sort="now" dir="desc" .columns=${TABLE_COLUMNS} .rows=${TABLE_ROWS}></cd-table>
      <cd-table label="No readings" .columns=${TABLE_COLUMNS.slice(0, 4)} .rows=${[]} empty="No readings match the filter"></cd-table>
    </cd-stack>
  </cd-card>`;
}

/**
 * Device drawings with live LEDs (from the pretend preview), in each state:
 * live, colours of its own, lighting off, identifying, disconnected, and one
 * that effects don't drive.
 * @param {Pc} pc
 */
export function artCard(pc) {
  const d = ART.devices;
  const tile = (/** @type {typeof d.fan} */ x, /** @type {string} */ hint, /** @type {unknown} */ art) => html`<cd-card heading=${x.label} hint=${hint}>${art}</cd-card>`;
  return html`<cd-card heading="Device art">
    <cd-grid min="220px" gap="s">
      ${tile(d.fan, 'Live', html`<cd-device-art label=${d.fan.label} .drawing=${d.fan.drawing} .feed=${pc.leds} .start=${d.fan.start}></cd-device-art>`)}
      ${tile(d.aio, 'Live, with its screen', html`<cd-device-art label=${d.aio.label} .drawing=${d.aio.drawing} .feed=${pc.leds} .start=${d.aio.start} picture=${screenPicture()}></cd-device-art>`)}
      ${tile(d.keyboard, 'Colours of its own', html`<cd-device-art label=${d.keyboard.label} .drawing=${d.keyboard.drawing} .colors=${KEY_COLOURS}></cd-device-art>`)}
      ${tile(d.memory, 'Lighting off', html`<cd-device-art label=${d.memory.label} state="off" .drawing=${d.memory.drawing} .feed=${pc.leds} .start=${d.memory.start}></cd-device-art>`)}
      ${tile(d.gpu, 'Identifying', html`<cd-device-art label=${d.gpu.label} state="identify" .drawing=${d.gpu.drawing} .feed=${pc.leds} .start=${d.gpu.start}></cd-device-art>`)}
      ${tile(d.strip, 'Disconnected', html`<cd-device-art label=${d.strip.label} state="disconnected" .drawing=${d.strip.drawing} .feed=${pc.leds} .start=${d.strip.start}></cd-device-art>`)}
      ${tile(d.own, 'Not driven by effects', html`<cd-device-art label=${d.own.label} note="Runs its own lighting" .drawing=${d.own.drawing} .feed=${pc.leds} .start=${-1}></cd-device-art>`)}
      ${tile(d.fan, 'No drawing yet', html`<cd-device-art label="Waiting for its drawing"></cd-device-art>`)}
    </cd-grid>
  </cd-card>`;
}

/**
 * The components together as a dashboard places them: a grid of 84 px rows,
 * two columns for every 360 px of width, the components filling their cards.
 * @param {Pc} pc
 */
export function dashboard(pc) {
  const d = ART.devices;
  const fans = [
    { key: 'pump', label: 'Pump', kind: /** @type {const} */ ('pump'), rpm: pc.pump.value, duty: 70 },
    { key: 'f1', label: 'Front fans', rpm: pc.gpuFans.value, duty: 45 },
    { key: 'f2', label: 'Top fans', rpm: pc.gpuFans.value - 30, duty: 45 },
    { key: 'f3', label: 'Rear fan', rpm: 0, duty: 40 },
  ];
  return html`<div class="kit-composed"><div class="kit-dash">
    <cd-card data-w="1" data-h="2"><cd-stat fill label="CPU" icon="s-temperature" kind="temperature" .value=${pc.cpuTemp.value} unit="°C" warn="85" limit="95" sub="Tctl" .trend=${pc.cpuTemp.series} .span=${120000}></cd-stat></cd-card>
    <cd-card data-w="1" data-h="2"><cd-stat fill label="GPU load" icon="s-load" kind="load" .value=${pc.cpuLoad.value} unit="%" sub="RTX 5090" .trend=${pc.cpuLoad.series} .span=${120000}></cd-stat></cd-card>
    <cd-card data-w="1" data-h="2"><cd-gauge fill label="GPU" icon="k-gpu" kind="temperature" .value=${pc.gpuTemp.value} unit="°C" min="20" max="100" warn="83" limit="90"></cd-gauge></cd-card>
    <cd-card data-w="1" data-h="2"><cd-stat fill label="Whole PC" icon="s-power" kind="power" .value=${pc.power.value + 180} unit="W" sub="estimate"></cd-stat></cd-card>
    <cd-card data-w="2" data-h="1"><cd-meter fill label="Memory" icon="k-memory" .value=${21.4} .total=${64} unit="GB"></cd-meter></cd-card>
    <cd-card data-w="2" data-h="1"><cd-meter fill label="Graphics memory" icon="k-gpu" .value=${22.9} .total=${24} unit="GB" warn="21.6"></cd-meter></cd-card>
    <cd-card data-w="full" data-h="3"><cd-graph fill label="Temperatures" sync="dash" stats .series=${pc.graphs.temps} .events=${pc.events}></cd-graph></cd-card>
    <cd-card data-w="2" data-h="3"><cd-fans fill label="Fans" .fans=${fans}></cd-fans></cd-card>
    <cd-card data-w="2" data-h="2"><cd-pins fill label="12V-2x6" .pins=${[8.8, 9.9, 8.6, 8.1, 7.4, 8.2]} .volts=${12.08}></cd-pins></cd-card>
    <cd-card data-w="2" data-h="2"><cd-device-art fill label=${d.aio.label} .drawing=${d.aio.drawing} .feed=${pc.leds} .start=${d.aio.start} picture=${screenPicture()}></cd-device-art></cd-card>
    <cd-card data-w="4" data-h="2"><cd-device-art fill label=${d.keyboard.label} .drawing=${d.keyboard.drawing} .feed=${pc.leds} .start=${d.keyboard.start}></cd-device-art></cd-card>
  </div></div>`;
}
