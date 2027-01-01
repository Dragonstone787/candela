// @ts-check
// The made-up PC's values under the names the website asks for: the signals, the fans
// and pumps that follow their curves, the history and what happened. All worked out
// from pc.js for any moment, so a graph of the last hours, the live value beside it
// and the light that follows it say the same.

import { curveFn } from '../js/lib/curve.js';
import { clamp, num } from '../js/lib/util.js';
import { flightAt, frameRate } from './game.js';
import { makerStates, makerValues, matchAt } from './match.js';
import { DAY, coolantAt, doing, readingsAt, round, wander } from './pc.js';
import { tuned } from './tuning.js';

/** The common names and the readings each comes from (test/demo-service.test.js holds them to the recorded ones). @type {Record<string, string>} */
export const COMMON = {
  'cpu.temp': 'lhm/amdcpu/0/temperature/2',
  'cpu.load': 'lhm/amdcpu/0/load/0',
  'cpu.power': 'lhm/amdcpu/0/power/0',
  'cpu.clock': 'lhm/amdcpu/0/clock/1',
  'gpu.temp': 'nvml/pci-1-0-0/temp',
  'gpu.load': 'nvml/pci-1-0-0/load',
  'gpu.power': 'nvml/pci-1-0-0/power',
  'gpu.clock': 'nvml/pci-1-0-0/clock_graphics',
  'gpu.fan': 'nvml/pci-1-0-0/fan1',
  'mem.load': 'lhm/ram/load/0',
  'gpu.connector_power': 'asus_power/pci-1-0-0/power',
  'gpu.pin_current_max': 'asus_power/pci-1-0-0/current_max',
  'wireview.power': 'wireview/DEMO0WV2/power',
  'wireview.current': 'wireview/DEMO0WV2/current',
  'wireview.current_max': 'wireview/DEMO0WV2/pin3_current',
  'wireview.voltage': 'wireview/DEMO0WV2/voltage',
  'wireview.temp': 'wireview/DEMO0WV2/temp_out',
};

/** @typedef {Record<string, number>} Values */

/** The song nobody hears: a beat, and 16 bands from bass to treble that follow it. @param {number} t @returns {Values} */
export function soundAt(t) {
  const beat = Math.exp(-5 * ((t * 118) / 60 % 1)), half = Math.exp(-4 * ((t * 59) / 60 % 1));
  /** @type {Values} */
  const out = {};
  let sum = 0;
  for (let i = 0; i < 16; i++) {
    const own = 0.5 + 0.5 * wander(t, 200 + i, 1.1 + (i % 5) * 0.3), kick = i < 4 ? beat : i < 9 ? half : 0.4 * beat;
    sum += out[`audio.band.${i}`] = clamp((0.95 - i * 0.03) * (0.25 + 0.4 * own + 0.45 * kick) - 0.08, 0, 1);
  }
  const mean = (/** @type {number} */ from, /** @type {number} */ to) => { let s = 0; for (let i = from; i < to; i++) s += out[`audio.band.${i}`]; return s / (to - from); };
  return { ...out, 'audio.level': clamp((sum / 16) * 1.3, 0, 1), 'audio.peak': clamp((sum / 16) * 1.5, 0, 1), 'audio.beat': beat, 'audio.bass': mean(0, 4), 'audio.mid': mean(4, 10), 'audio.treble': mean(10, 16) };
}

/**
 * The fans and pumps: how fast each should run at a moment, from its settings.
 * @typedef {{ duty: number | null, rpm: number, temp: number | null, state: string }} Turning
 */

/** What a fan or pump does at `duty` %. @param {any} c  A channel of `/api/fans`. @param {number} duty @param {number} t */
const speedOf = (c, duty, t) => {
  const shake = 1 + 0.004 * wander(t, c.channel.length + c.device.length, 7);
  return Math.round((c.kind === 'pump' ? 1000 + 26 * duty : c.gpu ? 36 * duty : 21 * duty) * shake);
};

/** How a channel runs: a profile's settings go before its own. @param {any} c @param {any} doc  The answer of `/api/fans`. @param {(name: string) => number | null} read @param {number} t @returns {Turning} */
export function turning(c, doc, read, t) {
  const g = { ...c.config, ...(c.profile?.set ?? {}) };
  const board = { duty: null, rpm: speedOf(c, clamp(24 + (read('cpu.temp') ?? 45) * 0.35, 0, 100), t), temp: null, state: g.mode === 'unmanaged' ? 'unmanaged' : 'ok' };
  // A channel nobody runs isn't asked for its speed either, but a graphics card's fan is read.
  if (g.mode === 'unmanaged' && !c.gpu) return { ...board, rpm: board.rpm };
  if (g.mode === 'unmanaged' || g.mode === 'hardware') return c.gpu ? { ...board, rpm: Math.round((read('gpu.fan') ?? 30) * 36) } : board;
  const lim = c.limits, limit = (/** @type {number} */ d) => clamp(d, Math.max(num(lim.min_duty), num(lim.floor)), num(lim.max_duty, 100));
  if (g.mode === 'fixed') { const duty = limit(num(g.duty, 50)); return { duty, rpm: speedOf(c, duty, t), temp: null, state: 'ok' }; }
  const shared = g.mode === 'curve' && g.curve ? doc.curves.find((/** @type {any} */ x) => x.id === g.curve) : null;
  const preset = g.mode === 'preset' ? doc.presets.find((/** @type {any} */ p) => p.id === g.preset && p.kind === c.kind) : null;
  const names = shared?.sensors ?? [g.sensor, ...(g.mode === 'preset' ? [] : (g.sensors ?? []))].filter((n, i, all) => n && all.indexOf(n) === i);
  const seen = names.map(read).filter((/** @type {number | null} */ v) => v !== null);
  if (!seen.length || (g.curve && g.mode === 'curve' && !shared)) { const duty = limit(num(g.fallback_duty, 100)); return { duty, rpm: speedOf(c, duty, t), temp: null, state: 'fallback' }; }
  const temp = (shared ?? g).combine === 'average' ? seen.reduce((/** @type {number} */ a, /** @type {number} */ b) => a + b, 0) / seen.length : Math.max(...seen);
  const duty = round(limit(curveFn((preset ?? shared ?? g).points, preset ? true : (shared ?? g).smooth !== false)(temp)), 0.1);
  return { duty, rpm: speedOf(c, duty, t), temp: round(temp, 0.1), state: seen.length < names.length ? 'degraded' : 'ok' };
}

/** A value as people read it (docs/develop/api/quick-control.md, Quick control). @param {string} name @param {number | undefined} v @param {string} unit */
export function inWords(name, v, unit) {
  if (v === undefined) return '–';
  const digits = unit === 'V' ? 2 : unit === 'A' || name.includes('coolant') ? 1 : 0;
  return `${v.toFixed(digits)}${unit ? ` ${unit}` : ''}`;
}

/** A card's power as its sources measure it (`power` of a part of `/api/sensors`): each against the headline. @param {any} power @param {Record<string, number>} readings  By id. */
export function movePower(power, readings) {
  const head = readings[power.headline] ?? power.value;
  power.value = head;
  for (const s of power.sources) {
    s.value = readings[s.id] ?? s.value;
    if (s.delta_w === undefined) continue;
    s.delta_w = round(s.value - head, 0.1);
    s.delta_pct = head ? round(((s.value - head) / head) * 100, 0.1) : 0;
  }
}

/** The PC's values over time. */
export class Readings {
  /** @param {number} opened  When the page was opened, in seconds since 1970. @param {() => any} fans  The answer of `/api/fans` with the settings now. */
  constructor(opened, fans) {
    this.opened = opened;
    this.fans = fans;
    /** The smallest and largest values are counted from here. */
    this.since = opened - 45 * 60;
    /** @type {Map<number, Values>} */
    this.cache = new Map();
    /** What was set on the first graphics card, and from when. @type {{ from: number, values: import('./tuning.js').Tuned }[]} */
    this.tunes = [];
    /** What the fans really turn at: they take a while to follow. @type {Map<string, number>} */
    this.rolling = new Map();
    /** How far what turns on a screen has gone, and when. @type {Map<string, [number, number]>} */
    this.turns = new Map();
  }

  /** From `from` on the card has other values. @param {{ from: number, values: import('./tuning.js').Tuned }[]} next */
  tune(next) {
    this.tunes = [...this.tunes.filter((x) => x.from < next[0].from), ...next];
    this.cache.clear();
  }

  /** Every reading by the service's id for it, with what is set on the card. @param {number} t */
  all(t) {
    const all = readingsAt(t, this.opened), now = this.tunes.findLast((x) => x.from <= t);
    return now ? tuned(all, now.values) : all;
  }

  /** Every signal at a moment, to a fifth of a second; none while the PC sleeps. @param {number} t @returns {Values} */
  at(t) {
    const slot = Math.round(t * 5) / 5;
    let v = this.cache.get(slot);
    if (v) return v;
    v = {};
    if (doing(slot, this.opened) !== 'asleep') {
      const all = this.all(slot);
      for (const [id, x] of Object.entries(all)) v[`sensor:${id}`] = x;
      for (const [name, id] of Object.entries(COMMON)) v[name] = all[id];
      v['gpu.power_load'] = round((v['gpu.power'] / 600) * 100, 0.1);
      // As the Performance page has them (graphics.js).
      Object.assign(v, { 'gpu.hotspot': round(v['gpu.temp'] + 10.7, 0.1), 'gpu.vram_temp': round(v['gpu.temp'] + 3 + v['gpu.load'] * 0.12, 0.1), 'gpu.vram_load': round((all['nvml/pci-1-0-0/vram_used'] / 32) * 100, 1) });
      v['wireview.imbalance'] = round(2.5 + 0.4 * wander(slot, 15, 12), 0.1);
      v.coolant = v['aio.coolant_temp'] = coolantAt(slot, this.opened);
    }
    if (this.cache.size > 4000) this.cache.clear();
    this.cache.set(slot, v);
    return v;
  }

  /** A fan channel at a moment. @param {any} c @param {number} t */
  fan(c, t) {
    // The curve follows the temperature of the last few seconds.
    const last = [0, 2, 4].map((ago) => this.at(t - ago));
    return turning(c, this.fans(), (name) => { const v = last.map((x) => x[name]).filter((x) => x !== undefined); return v.length ? v.reduce((a, b) => a + b, 0) / v.length : null; }, t);
  }

  /** Every fan channel now; the speeds follow their settings within some seconds. @param {number} t @param {number} [dt]  Seconds since the last time. */
  turn(t, dt = 0) {
    return this.fans().channels.map((/** @type {any} */ c) => {
      const aim = this.fan(c, t), key = `${c.device}/${c.channel}`, was = this.rolling.get(key) ?? aim.rpm;
      const rpm = was + (aim.rpm - was) * (1 - Math.exp(-dt / 1.6));
      this.rolling.set(key, rpm);
      return { device: c.device, channel: c.channel, ...aim, rpm: Math.round(rpm) };
    });
  }

  /** One signal at a moment. @param {string} name @param {number} t @returns {number | undefined} */
  one(name, t) { return this.at(t)[name] ?? soundAt(t)[name] ?? flightAt(t)[name]; }

  /** What a screen draws (screens.js): the numbers of the last half second, the rest moving from picture to picture. @param {number} t @returns {import('./screens.js').Source} */
  drawn(t) {
    return {
      now: this.signals(Math.floor(t * 2) / 2),
      // The mean of the last second; `at` has five values a second.
      eased: (name) => {
        const slot = Math.floor(t * 5), part = t * 5 - slot, last = [0, 1, 2, 3, 4, 5].map((i) => this.at((slot - i) / 5)[name]);
        return last.every((v) => v !== undefined) ? last.reduce((/** @type {number} */ sum, v, i) => sum + /** @type {number} */ (v) * (i === 0 ? part : i === 5 ? 1 - part : 1), 0) / 5 : this.one(name, t);
      },
      past: (name, ago) => this.one(name, t - ago),
      turned: (what, speed) => {
        const [at, far] = this.turns.get(what) ?? [t, 0], now = far + speed * clamp(t - at, 0, 1);
        this.turns.set(what, [t, now]);
        return now;
      },
    };
  }

  /** Every signal with a value, the pump's and the radiator's speeds, the sound and the game too. @param {number} t @returns {Values} */
  signals(t) {
    const v = { ...this.at(t), ...soundAt(t), ...flightAt(t), ...matchAt(t), ...makerValues(t), ...makerStates(t) };
    for (const c of this.fans().channels) {
      const rpm = this.rolling.get(`${c.device}/${c.channel}`) ?? this.fan(c, t).rpm;
      if (c.device === 'virtual:aio') v[c.kind === 'pump' ? 'aio.pump_rpm' : 'aio.fan_rpm'] = Math.round(rpm);
    }
    return v;
  }

  /** A logged reading's value at a moment. @param {string} name @param {number} t @returns {number | null} */
  value(name, t) {
    const now = this.at(t);
    if (now['cpu.temp'] === undefined) return null;
    // Some evenings run better than others.
    if (name === 'game.fps') return doing(t, this.opened) === 'game' ? round(frameRate(t) + 7 * wander(t, 78, 9000), 0.1) : null;
    const fan = name.startsWith('fan:') ? name.slice(4) : { 'aio.pump_rpm': 'virtual:aio/pump', 'aio.fan_rpm': 'virtual:aio/fans' }[name];
    if (!fan) return now[name] ?? null;
    const c = this.fans().channels.find((/** @type {any} */ x) => `${x.device}/${x.channel}` === fan);
    return c ? this.fan(c, t).rpm : null;
  }

  /** The smallest, the largest and the average of every reading since the count began. @param {number} t */
  ranges(t) {
    const steps = 60, all = Array.from({ length: steps + 1 }, (_, i) => this.at(Math.round(this.since + ((t - this.since) * i) / steps)));
    all[steps] = this.at(t);
    /** @type {Record<string, { min: number, max: number, avg: number }>} */
    const out = {};
    for (const name of Object.keys(all[steps])) {
      const v = all.map((x) => x[name]).filter((x) => x !== undefined);
      out[name] = { min: Math.min(...v), max: Math.max(...v), avg: Number((v.reduce((a, b) => a + b, 0) / v.length).toPrecision(6)) };
    }
    return out;
  }

  /** `GET /api/history`. @param {URLSearchParams} q @param {number} t @param {(name: string) => { label: string, unit: string }} about */
  history(q, t, about) {
    const { from, to } = span(q, t, 3600);
    const points = clamp(num(Number(q.get('points')), 600) || 600, 1, 4000);
    const step = Number(q.get('step')) || (STEPS.find((s) => (to - from) / s <= points) ?? 86400);
    const first = Math.floor(from / step) * step, count = Math.min(4000, Math.floor((to - first) / step) + 1);
    const times = Array.from({ length: count }, (_, i) => first + i * step);
    const looks = step === 1 ? [0] : [0, 0.25, 0.5, 0.75];
    const readings = (q.get('readings') ?? '').split(',').filter(Boolean).slice(0, 32).map((name) => {
      const seen = times.map((at) => looks.map((l) => at + l * step).filter((x) => x <= t).map((x) => this.value(name, x)).filter((v) => v !== null));
      const each = (/** @type {(v: number[]) => number} */ f) => seen.map((v) => (v.length ? Number(f(v).toFixed(3)) : null));
      const values = step === 1 ? { v: each((v) => v[0]) } : { min: each((v) => Math.min(...v)), avg: each((v) => v.reduce((a, b) => a + b, 0) / v.length), max: each((v) => Math.max(...v)) };
      return { name, ...about(name), ...values };
    });
    return { from: Math.round(from * 1000), to: Math.round(to * 1000), step_s: step, source: step < 60 ? 'seconds' : 'minutes', t: times.map((x) => x * 1000), readings, latest_ms: Math.floor(t) * 1000 };
  }

  /** `GET /api/history/events`: what the PC's day looked like. @param {URLSearchParams} q @param {number} t */
  events(q, t) {
    const { from, to } = span(q, t, 86400), kinds = q.get('kinds')?.split(',');
    /** @type {{ t: number, kind: string, what: string, text: string, subject?: string }[]} */
    const all = [];
    for (let day = 0; day * 86400 < t - from + 86400 && day < 40; day++) {
      const at = (/** @type {number} */ hours) => (this.opened - (hours + day * 24) * 3600) * 1000;
      for (const part of DAY) {
        if (part.what === 'asleep') {
          all.push({ t: at(part.from), kind: 'power', what: 'sleep', text: 'The PC went to sleep' }, { t: at(part.to), kind: 'power', what: 'wake', text: 'The PC woke up' });
          continue;
        }
        all.push({ t: at(part.from), kind: 'game', what: 'started', text: 'War Thunder started', subject: 'War Thunder' });
        if (part.to > 0 || day > 0) all.push({ t: at(part.to), kind: 'game', what: 'ended', text: 'War Thunder ended', subject: 'War Thunder' });
      }
    }
    const events = all.filter((e) => e.t >= from * 1000 && e.t <= to * 1000 && (!kinds || kinds.includes(e.kind))).sort((a, b) => a.t - b.t);
    const limit = Number(q.get('limit')) || 1000;
    return { from: Math.round(from * 1000), to: Math.round(to * 1000), more: events.length > limit, events: events.slice(-limit) };
  }
}

const STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 21600, 43200, 86400];

/** A time as the API takes it (`now`, `-90m`, milliseconds, ISO 8601), in seconds. @param {string | null} v @param {number} now @param {number} other */
function moment(v, now, other) {
  if (!v) return other;
  if (v === 'now') return now;
  const back = /^-(\d+)([smhd])$/.exec(v);
  if (back) return now - Number(back[1]) * { s: 1, m: 60, h: 3600, d: 86400 }[/** @type {'s'} */ (back[2])];
  const ms = /^\d+$/.test(v) ? Number(v) : Date.parse(v);
  return Number.isFinite(ms) ? ms / 1000 : other;
}

/** @param {URLSearchParams} q @param {number} now @param {number} usual  Seconds a request without `from` goes back. */
function span(q, now, usual) {
  const to = moment(q.get('to'), now, now);
  return { from: Math.min(moment(q.get('from'), now, to - usual), to), to };
}
