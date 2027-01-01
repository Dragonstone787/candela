// @ts-check
// Game sessions (docs/develop/api/game-sessions.md; no DOM): when a game was played,
// how hot the PC got, what it drew and how it ran, kept long after the history's own
// values are gone. Here: the questions to the service, a session's figures, and how
// they differ from the last time the same game ran.

import { api } from './api.js';
import { fmtUptime } from './format.js';
import { formatDate, formatNumber, formatTime, language, messages } from './i18n.js';
import { sensorName } from './reading-names.js';
import { enc } from './util.js';

const t = messages('sessions.lib', {
  dayTime: '{day}, {time}',
  // A recording by hand without a name.
  recording: 'Recording',
  // A game whose name stays with the PC it runs on.
  game: 'Game',
  'group.frames': 'Frame rate',
  'group.highest': 'Highest',
  'group.average': 'Average',
  fps: 'Frame rate',
  average: 'Average',
  low1: '1 % low',
  low01: '0.1 % low',
  under60: 'Time under 60 fps',
  gpuTemp: 'GPU temperature',
  hotspot: 'GPU hot spot',
  cpuTemp: 'CPU temperature',
  // The highest temperature of a session, as the headline gives it.
  gpuMax: 'GPU at most',
  cpuMax: 'CPU at most',
  coolant: 'Coolant',
  fan: 'Fastest fan',
  gpuPower: 'GPU power',
  cpuPower: 'CPU power',
  bothPower: 'CPU + GPU power',
  gpuLoad: 'GPU load',
  cpuLoad: 'CPU load',
  gpuClock: 'GPU clock',
  energy: 'Energy used',
  better: 'better',
  worse: 'worse',
  same: 'same',
  // A difference to the last time as a screen reader says it: "1 °C more".
  more: '{amount} more',
  less: '{amount} less',
  // What the graphics card ran with, in "Since then: driver 576.02 → 581.15, preset Default → Quiet".
  driver: 'driver {from} → {to}',
  preset: 'preset {from} → {to}',
  default: 'Default',
  own: 'own settings',
  powerLimit: 'power limit {change}',
  coreOffset: 'core {change}',
  memOffset: 'memory {change}',
  voltage: 'voltage {change}',
  clockLimit: 'clock limit {change}',
  change: '{from} → {to}',
  between: ', ',
});

/** A reading over a session: `of`, which fan was the fastest. @typedef {{ avg: number, max: number, of?: string }} Stat */

/**
 * How it ran: frames by the time they took, the slowest 1 % and 0.1 % of them (none
 * from RivaTuner), the part of the time (0 to 1) under 60 fps, how many were counted
 * and for how long.
 * @typedef {{ fps: number, low_1?: number, low_01?: number, under_60: number, frames: number, seconds: number }} Frames
 */

/**
 * The graphics card's driver and tuning over a session, as far as the service knew
 * them: a saved preset's name while the card had its values, and the numbers that
 * weren't the card's defaults.
 * @typedef {{ kind: 'default' | 'preset' | 'own', preset?: string, power_limit_w?: number, power_limit_pct?: number, core_offset_mhz?: number, mem_offset_mhz?: number, voltage_mv?: number, core_clock_max_mhz?: number }} Tuning
 * @typedef {{ driver?: string, tuning?: Tuning }} Card
 */

/**
 * A session as the service gives it. `game` tells the same game again (none for one
 * recorded by hand, and none on another computer), `readings` are by the history's names, and `fan`.
 * @typedef {{
 *   id: string, kind: 'game' | 'manual', name: string, game?: string, program?: string,
 *   begin: number, end: number, played_ms: number, profile?: string, gpu?: Card,
 *   readings: Record<string, Stat>, energy?: { cpu_wh?: number, gpu_wh?: number }, frames?: Frames,
 *   running: boolean, icon?: string,
 * }} Session
 */

/** Whether the frame rate can be measured here, is wanted for games, and why it can't be now. @typedef {{ supported: boolean, measured: boolean, problem: string | null }} FrameState */
/** @typedef {{ enabled: boolean, error: string | null, sessions: Session[], most: number, days: number, frames: FrameState }} SessionsAnswer */
/** @typedef {{ session: Session, previous: Session | null, frames: FrameState }} SessionAnswer */
/** @typedef {import('./api.js').ApiOptions} ApiOptions */

/** The sessions, newest first: all, or a game's (`game`: a program's name). @param {{ game?: string, limit?: number }} [ask] @param {ApiOptions} [options] @returns {Promise<SessionsAnswer>} */
export function getSessions({ game = '', limit = 0 } = {}, options) {
  const q = [game && `game=${enc(game)}`, limit && `limit=${limit}`].filter(Boolean).join('&');
  return api.get(q ? `/api/sessions?${q}` : '/api/sessions', options);
}
/** One, with the last time the same game ran. @param {string} id @param {ApiOptions} [options] @returns {Promise<SessionAnswer>} */
export const getSession = (id, options) => api.get(`/api/sessions/${enc(id)}`, options);
/** Records from now on, whatever runs. @param {string} name @returns {Promise<{ session: Session }>} */
export const startSession = (name) => api.post('/api/sessions/start', { name });
/** @returns {Promise<{ session: Session }>} */
export const stopSession = () => api.post('/api/sessions/stop', {});
/** @param {string} id */
export const deleteSession = (id) => api.del(`/api/sessions/${enc(id)}`);
export const deleteSessions = () => api.del('/api/sessions');

/** A program's name as a session's `game` has it: `aces.exe` is `aces`. @param {unknown} process */
export const gameOf = (process) => String(process ?? '').toLowerCase().replace(/\.exe$/, '');

/** @param {Session} s */
export const nameOf = (s) => s.name || t(s.kind === 'game' ? 'game' : 'recording');

/** How long it was played. @param {Session} s */
export const lengthOf = (s) => fmtUptime(s.played_ms / 1000);

/** @param {number} time */
const midnight = (time) => new Date(time).setHours(0, 0, 0, 0);

/**
 * A day: today and yesterday by name, the year only when it is another. `within`: for
 * the middle of a sentence ("Since yesterday"), where the word keeps the language's own case.
 * @param {number} time @param {number} [now] @param {{ within?: boolean }} [how]
 */
export function dayOf(time, now = Date.now(), how = {}) {
  const back = Math.round((midnight(now) - midnight(time)) / 86_400_000);
  if (back === 0 || back === 1) {
    const s = new Intl.RelativeTimeFormat(language(), { numeric: 'auto' }).format(-back, 'day');
    return how.within ? s : s.charAt(0).toUpperCase() + s.slice(1);
  }
  const year = new Date(time).getFullYear() === new Date(now).getFullYear() ? undefined : 'numeric';
  return formatDate(time, { day: 'numeric', month: 'short', year });
}

/** @param {number} time */
export const timeOf = (time) => formatTime(time);

/** When it began: "Yesterday, 20:14". @param {number} time @param {number} [now] @param {{ within?: boolean }} [how] */
export const whenOf = (time, now, how) => t('dayTime', { day: dayOf(time, now, how), time: timeOf(time) });

/** What the processor and the graphics card drew on average together, as far as both are known. @param {Session} s */
export function powerOf(s) {
  const cpu = s.readings['cpu.power']?.avg, gpu = s.readings['gpu.power']?.avg;
  if (cpu === undefined && gpu === undefined) return null;
  return { watts: (cpu ?? 0) + (gpu ?? 0), of: cpu === undefined ? 'gpu' : gpu === undefined ? 'cpu' : 'both' };
}

/**
 * A figure, now and the last time: `value` and `was` as they are shown (rounded),
 * `text`s with the unit, `diff` the difference of the two that are shown, `spoken` as
 * a screen reader says it ("1 °C more").
 * `verdict`: better or worse, where one is and it is more than chance.
 * @typedef {{ key: string, label: string, value: number, unit: string, text: string, note: string, was: string, diff: string, verdict: '' | 'better' | 'worse', word: string, spoken: string }} Figure
 */

/**
 * How a figure is read and judged. `good`: which way is better (0: neither, as with
 * power, which is less when less was played); from `least` on it is a difference that
 * says something, `share`: of the value.
 * @typedef {{ key: string, label: Parameters<typeof t>[0], unit: string, of: (s: Session) => number | null | undefined, digits?: (v: number) => number, good?: -1 | 0 | 1, least?: number, share?: number, note?: (s: Session) => string | undefined }} Spec
 */

/** @param {string} name @param {'avg' | 'max'} which */
const stat = (name, which) => (/** @type {Session} */ s) => s.readings[name]?.[which];
/** @param {(f: Frames) => number | undefined} of */
const frame = (of) => (/** @type {Session} */ s) => (s.frames ? of(s.frames) : null);
/** @param {Session} s */
const energy = (s) => (s.energy ? (s.energy.cpu_wh ?? 0) + (s.energy.gpu_wh ?? 0) : null);

/** Warmer by two degrees is warmer; one is the weather. */
const TEMP = /** @type {const} */ ({ unit: '°C', good: -1, least: 2 });
const FPS = /** @type {const} */ ({ unit: 'fps', good: 1, least: 1, share: 0.03 });

/** @type {{ key: string, title: Parameters<typeof t>[0], figures: Spec[] }[]} */
const GROUPS = [
  { key: 'frames', title: 'group.frames', figures: [
    { key: 'fps', label: 'average', ...FPS, of: frame((f) => f.fps) },
    { key: 'low1', label: 'low1', ...FPS, of: frame((f) => f.low_1) },
    { key: 'low01', label: 'low01', ...FPS, of: frame((f) => f.low_01) },
    // A little of it isn't none of it.
    { key: 'under60', label: 'under60', unit: '%', good: -1, least: 1, of: frame((f) => f.under_60 * 100), digits: (v) => (v > 0 && v < 1 ? 1 : 0) },
  ] },
  { key: 'highest', title: 'group.highest', figures: [
    { key: 'gpu', label: 'gpuTemp', ...TEMP, of: stat('gpu.temp', 'max') },
    { key: 'hotspot', label: 'hotspot', ...TEMP, of: stat('gpu.hotspot', 'max') },
    { key: 'cpu', label: 'cpuTemp', ...TEMP, of: stat('cpu.temp', 'max') },
    { key: 'coolant', label: 'coolant', ...TEMP, of: stat('coolant', 'max') },
    { key: 'gpuPowerMax', label: 'gpuPower', unit: 'W', of: stat('gpu.power', 'max') },
    { key: 'cpuPowerMax', label: 'cpuPower', unit: 'W', of: stat('cpu.power', 'max') },
    { key: 'fan', label: 'fan', unit: 'rpm', of: stat('fan', 'max'), note: (s) => sensorName(s.readings.fan?.of ?? '') },
  ] },
  { key: 'average', title: 'group.average', figures: [
    { key: 'gpuAvg', label: 'gpuTemp', ...TEMP, of: stat('gpu.temp', 'avg') },
    { key: 'hotspotAvg', label: 'hotspot', ...TEMP, of: stat('gpu.hotspot', 'avg') },
    { key: 'cpuAvg', label: 'cpuTemp', ...TEMP, of: stat('cpu.temp', 'avg') },
    { key: 'coolantAvg', label: 'coolant', ...TEMP, of: stat('coolant', 'avg') },
    { key: 'gpuPower', label: 'gpuPower', unit: 'W', of: stat('gpu.power', 'avg') },
    { key: 'cpuPower', label: 'cpuPower', unit: 'W', of: stat('cpu.power', 'avg') },
    { key: 'gpuLoad', label: 'gpuLoad', unit: '%', of: stat('gpu.load', 'avg') },
    { key: 'cpuLoad', label: 'cpuLoad', unit: '%', of: stat('cpu.load', 'avg') },
    { key: 'gpuClock', label: 'gpuClock', unit: 'MHz', of: stat('gpu.clock', 'avg') },
    { key: 'fanAvg', label: 'fan', unit: 'rpm', of: stat('fan', 'avg') },
  ] },
];
/** @type {Spec} */
const ENERGY = { key: 'energy', label: 'energy', unit: 'Wh', of: energy };

/** @param {number} v @param {number} digits */
const written = (v, digits) => formatNumber(v, { minimumFractionDigits: digits, maximumFractionDigits: digits });

/** @param {Spec} spec @param {Session} s @param {Session | null} previous @returns {Figure | null} */
function figure(spec, s, previous) {
  const v = spec.of(s);
  if (typeof v !== 'number' || !Number.isFinite(v)) return null;
  const digits = spec.digits?.(v) ?? 0;
  /** As it is shown, so that the difference is that of the two one sees. @param {number} x @param {number} d */
  const round = (x, d) => Number(x.toFixed(d));
  const value = round(v, digits);
  const out = /** @type {Figure} */ ({ key: spec.key, label: t(spec.label), value, unit: spec.unit, text: `${written(value, digits)} ${spec.unit}`, note: spec.note?.(s) ?? '', was: '', diff: '', verdict: '', word: '', spoken: '' });
  const old = previous ? spec.of(previous) : null;
  if (typeof old !== 'number' || !Number.isFinite(old)) return out;
  const oldDigits = spec.digits?.(old) ?? 0, before = round(old, oldDigits);
  out.was = `${written(before, oldDigits)} ${spec.unit}`;
  const most = Math.max(digits, oldDigits), diff = round(value - before, most);
  if (!diff) {
    out.diff = out.spoken = t('same');
    return out;
  }
  out.diff = `${diff > 0 ? '+' : '−'}${written(Math.abs(diff), most)}`;
  out.spoken = t(diff > 0 ? 'more' : 'less', { amount: `${written(Math.abs(diff), most)} ${spec.unit}` });
  if (spec.good && Math.abs(diff) >= Math.max(spec.least ?? 0, (spec.share ?? 0) * before)) {
    out.verdict = Math.sign(diff) === spec.good ? 'better' : 'worse';
    out.word = t(out.verdict);
  }
  return out;
}

/** Every figure of a session beside the last time's, in groups; those it doesn't have are left out. @param {Session} s @param {Session | null} [previous] */
export function figuresOf(s, previous = null) {
  const groups = GROUPS.map((g) => ({ key: g.key, title: t(g.title), figures: g.figures.map((f) => figure(f, s, previous)).filter((f) => f !== null) }));
  const used = figure(ENERGY, s, previous);
  if (used) groups[2].figures.push(used);
  return groups.filter((g) => g.figures.length);
}

/** The few that say how it went: frame rate, 1 % low, the highest temperatures, power. @param {Session} s @param {Session | null} [previous] */
export function headlineOf(s, previous = null) {
  const power = powerOf(s);
  /** @type {Spec[]} */
  const specs = [
    { ...GROUPS[0].figures[0], label: 'fps' }, GROUPS[0].figures[1], { ...GROUPS[1].figures[0], label: 'gpuMax' }, { ...GROUPS[1].figures[2], label: 'cpuMax' },
    // Beside a session that knew less of it the sum says nothing.
    ...(power ? [/** @type {Spec} */ ({ key: 'power', label: power.of === 'both' ? 'bothPower' : power.of === 'gpu' ? 'gpuPower' : 'cpuPower', unit: 'W', of: (x) => { const p = powerOf(x); return p?.of === power.of ? p.watts : null; } })] : []),
  ];
  return specs.map((f) => figure(f, s, previous)).filter((f) => f !== null);
}

/** The numbers of a tuning, each with its unit; `signed`: from the card's own. @type {{ key: Exclude<keyof Tuning, 'kind' | 'preset'>, label: Parameters<typeof t>[0], unit: string, signed?: boolean }[]} */
const NUMBERS = [
  { key: 'power_limit_w', label: 'powerLimit', unit: 'W' },
  { key: 'power_limit_pct', label: 'powerLimit', unit: '%', signed: true },
  { key: 'core_offset_mhz', label: 'coreOffset', unit: 'MHz', signed: true },
  { key: 'mem_offset_mhz', label: 'memOffset', unit: 'MHz', signed: true },
  { key: 'voltage_mv', label: 'voltage', unit: 'mV' },
  { key: 'core_clock_max_mhz', label: 'clockLimit', unit: 'MHz' },
];

/** @param {Tuning} x */
const tuningName = (x) => (x.kind === 'preset' && x.preset ? x.preset : t(x.kind === 'default' ? 'default' : 'own'));

/**
 * What the graphics card runs with that it didn't the last time: "driver 576.02 →
 * 581.15, preset Default → Quiet"; '' where nothing changed or it isn't known of both.
 * The numbers only where no name says them.
 * @param {Session} s @param {Session | null} [previous]
 */
export function changedSince(s, previous = null) {
  const now = s.gpu, was = previous?.gpu;
  const out = [];
  if (now?.driver && was?.driver && now.driver !== was.driver) out.push(t('driver', { from: was.driver, to: now.driver }));
  const to = now?.tuning, from = was?.tuning;
  if (to && from) {
    const other = to.kind !== from.kind || to.preset !== from.preset;
    if (other) out.push(t('preset', { from: tuningName(from), to: tuningName(to) }));
    for (const { key, label, unit, signed } of !other || to.kind === 'own' ? NUMBERS : []) {
      const [a, b] = [from[key], to[key]].map((v) => (v === undefined ? t('default') : `${v < 0 ? '−' : signed && v > 0 ? '+' : ''}${formatNumber(Math.abs(v), { maximumFractionDigits: 0 })}`));
      if (a === b) continue;
      const change = from.kind === 'default' ? b : t('change', { from: a, to: b });
      // From the defaults, what is set now says it all. The unit goes with the last number.
      out.push(t(label, { change: to[key] === undefined ? t('change', { from: `${a} ${unit}`, to: b }) : `${change} ${unit}` }));
    }
  }
  return out.join(t('between'));
}

/** Whether the frame rate was measured for clearly less than it was played (in the background, or switched on in the middle). @param {Session} s */
export const partlyMeasured = (s) => !!s.frames && s.frames.seconds * 1000 < s.played_ms * 0.9;

/** The graphs of a session, each with the readings of one unit. @type {readonly { key: 'frames' | 'temps' | 'power' | 'load', readings: readonly string[] }[]} */
export const GRAPHS = Object.freeze([
  { key: 'frames', readings: ['game.fps'] },
  { key: 'temps', readings: ['gpu.temp', 'cpu.temp', 'gpu.hotspot', 'coolant'] },
  { key: 'power', readings: ['gpu.power', 'cpu.power'] },
  { key: 'load', readings: ['gpu.load', 'cpu.load'] },
]);
