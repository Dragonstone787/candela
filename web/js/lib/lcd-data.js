// @ts-check
// The screen designer's data (no DOM): every value a screen can show with its live
// value, and the defaults an element takes when it is bound to one: unit, decimals
// and the range of a gauge or bar. The data browser shows them by device
// (lib/reading-devices.js).

import { isObj } from './util.js';
import { clockName } from './reading-names.js';

/** The categories of hardware and values, in order (`gpu` is one per card). */
export const DATA_CATEGORIES = /** @type {const} */ (['cpu', 'gpu', 'board', 'memory', 'storage', 'network', 'cooling', 'aio', 'power', 'game', 'media', 'time', 'other']);

/** Clock values a gauge, bar or number can show (they are not signals). */
export const TIME_VALUES = [
  { name: 'time.hour', unit: '', range: [0, 23] },
  { name: 'time.minute', unit: '', range: [0, 59] },
  { name: 'time.second', unit: '', range: [0, 59] },
  { name: 'date.day', unit: '', range: [1, 31] },
  { name: 'date.month', unit: '', range: [1, 12] },
  { name: 'date.year', unit: '', range: [2000, 2100] },
];

/** Friendly signals by the start of their name. */
const PREFIX = [
  ['cpu.', 'cpu'], ['gpu.', 'gpu'], ['mem.', 'memory'], ['ram.', 'memory'], ['memory.', 'memory'],
  ['disk.', 'storage'], ['net.', 'network'], ['board.', 'board'], ['sys.', 'board'], ['system.', 'board'],
  ['fan.', 'cooling'], ['aio.', 'aio'], ['wireview.', 'power'], ['psu.', 'power'],
  ['game.', 'game'], ['audio.', 'media'], ['media.', 'media'], ['time.', 'time'], ['date.', 'time'],
];

/** A sensor's hardware by its name (and its source in the sensor's id). */
const HARDWARE = /** @type {[RegExp, string][]} */ ([
  [/geforce|radeon|\brtx\b|\bgtx\b|\barc a\d|nvidia|\bgpu\b|nvml|amdgpu/i, 'gpu'],
  [/ryzen|threadripper|epyc|xeon|core\s*(?:ultra|i\d)|intel.*cpu|\bcpu\b|k10temp|coretemp|zenpower/i, 'cpu'],
  [/kraken|\baio\b|pump|hydro|capellix|elite capellix|galahad|h1[05]0i|ryujin|ryuo|coreliquid|lcd cooler|coolant/i, 'aio'],
  [/wireview|\bpsu\b|power supply|hx\d{3,4}i|rm\d{3,4}|ax\d{3,4}i|thor|power detector/i, 'power'],
  [/nvme|\bssd\b|\bhdd\b|samsung \d{3}|\bwd[ _]|crucial|seagate|\bdisk\b|drive|sabrent|kingston/i, 'storage'],
  [/\bdimm\b|\bddr\d|\bmemory\b|\bram\b|spd/i, 'memory'],
  [/ethernet|wi-?fi|wireless lan|network|realtek|\bnic\b|i22\d-v|killer/i, 'network'],
  [/commander|lighting node|fan hub|edge hub|uni hub|controller|grid\+|smart device|\bfans?\b/i, 'cooling'],
  [/nct\d|it8\d|superio|super i\/o|motherboard|mainboard|\bx[5-8]\d0e?\b|\b[bz][4-8]\d0\b|acpi|chipset|asus|msi|gigabyte|asrock/i, 'board'],
]);

/**
 * Where a value goes in the browser: `{ cat, sub }`, `sub` naming the card or
 * device for sensors (one heading per graphics card) or the game.
 * @param {{ name: string, hardware?: string, sensor?: boolean, game?: string }} it
 */
export function dataCategory(it) {
  const name = String(it.name || '');
  if (it.game) return { cat: 'game', sub: it.game };
  if (it.sensor || name.startsWith('sensor:')) {
    const hw = String(it.hardware || '');
    const hit = HARDWARE.find(([re]) => re.test(hw) || re.test(name));
    return { cat: hit ? hit[1] : 'other', sub: hw };
  }
  const p = PREFIX.find(([pre]) => name.startsWith(pre));
  return { cat: p ? p[1] : 'other', sub: '' };
}

/** Rounds `v` up to a "nice" scale end: 1, 2 or 5 times a power of ten (at least `v`). @param {number} v */
export function niceMax(v) {
  if (!(v > 0) || !Number.isFinite(v)) return 1;
  const p = 10 ** Math.floor(Math.log10(v));
  for (const m of [1, 1.2, 1.5, 1.6, 2, 2.5, 3, 4, 5, 6, 8, 10]) if (m * p >= v - 1e-9) return m * p;
  return 10 * p;
}

/**
 * Every value to browse, from `GET /api/signals` (and `/api/games` for the
 * games' names): `{ name, title, desc, unit, kind, value, max, range, cat, sub }`.
 * @param {any} signals @param {any} [games]
 */
export function dataItems(signals, games) {
  const values = isObj(signals?.signals) ? signals.signals : {};
  const catalog = Array.isArray(signals?.catalog) ? signals.catalog : [];
  const sensors = Array.isArray(signals?.sensors) ? signals.sensors : [];
  const gameNames = new Map((Array.isArray(games?.games) ? games.games : []).map((g) => [g.id, g.name]));
  /** @type {any[]} */
  const out = [];
  const seen = new Set();
  const push = (/** @type {any} */ it) => {
    if (!it.name || seen.has(it.name)) return;
    seen.add(it.name);
    const v = values[it.name];
    const game = gameNames.get(String(it.name).split('.')[0]);
    out.push({ ...it, ...dataCategory({ ...it, game }), value: typeof v === 'number' && Number.isFinite(v) ? v : null });
  };
  for (const c of catalog) if (isObj(c)) push({ name: c.name, title: c.description || c.name, desc: '', unit: c.unit || '', range: Array.isArray(c.range) ? c.range : null });
  for (const s of sensors) if (isObj(s)) push({ name: s.name, title: s.label || s.name, desc: s.hardware || '', unit: s.unit || '', kind: s.kind, hardware: s.hardware, sensor: true, max: typeof s.max === 'number' ? s.max : null });
  for (const t of TIME_VALUES) push({ name: t.name, title: clockName(t.name), desc: '', unit: t.unit, range: t.range });
  for (const name of Object.keys(values).sort()) {
    if (name.startsWith('audio.src.') || name.startsWith('audio.band.')) continue;
    push({ name, title: name, desc: '', unit: '' });
  }
  const rank = (/** @type {string} */ c) => DATA_CATEGORIES.indexOf(/** @type {any} */ (c));
  return out
    .map((it, i) => ({ it, i }))
    .sort((a, b) => rank(a.it.cat) - rank(b.it.cat) || String(a.it.sub).localeCompare(String(b.it.sub)) || a.i - b.i)
    .map((x) => x.it);
}

/** What a unit (or a sensor's kind) measures. @param {string} unit @param {string} [kind] */
export function measureOf(unit, kind = '') {
  const u = String(unit || '').trim();
  if (kind === 'temperature' || /^°[CF]?$/.test(u)) return 'temperature';
  if (kind === 'load' || u === '%') return 'load';
  if (kind === 'fan' || /^rpm$/i.test(u)) return 'fan';
  if (kind === 'power' || u === 'W') return 'power';
  if (kind === 'clock' || /^[MG]Hz$/.test(u)) return 'clock';
  if (kind === 'voltage' || u === 'V') return 'voltage';
  if (kind === 'current' || u === 'A') return 'current';
  if (kind === 'throughput' || /\/s$/.test(u)) return 'throughput';
  if (kind === 'data' || /^[KMGT]?B$/.test(u)) return 'data';
  return kind || '';
}

/**
 * The defaults for an element bound to `it`: `{ unit, decimals, min, max }`.
 * Temperatures 0–100 °C, loads 0–100 %, a graphics card's power up to its
 * limit when the service knows it, fans up to the fastest seen, other values
 * from their typical range or the highest seen.
 * @param {any} it  From dataItems.
 * @param {Record<string, number>} [values]  The live values (for a card's power limit).
 */
export function bindDefaults(it, values = {}) {
  const unit = String(it?.unit || '');
  const what = measureOf(unit, it?.kind);
  const seen = Math.max(num0(it?.max), num0(it?.value));
  const range = Array.isArray(it?.range) && it.range.length === 2 && it.range.every(Number.isFinite) ? it.range : null;
  const ofSeen = (/** @type {number} */ floor) => niceMax(Math.max(floor, seen * 1.1));
  switch (what) {
    case 'temperature': return { unit: unit || '°C', decimals: 0, min: 0, max: Math.max(100, range ? range[1] : 0) };
    case 'load': return { unit: '%', decimals: 0, min: 0, max: 100 };
    case 'fan': return { unit: unit || 'RPM', decimals: 0, min: 0, max: ofSeen(1000) };
    case 'power': {
      const limit = gpuPowerLimit(it, values);
      return { unit: unit || 'W', decimals: 0, min: 0, max: limit ?? (range && !it.sensor ? range[1] : ofSeen(50)) };
    }
    case 'clock': return { unit: unit || 'MHz', decimals: 0, min: 0, max: range ? range[1] : ofSeen(1000) };
    case 'voltage': return { unit: 'V', decimals: 2, min: 0, max: range ? range[1] : ofSeen(1) };
    case 'current': return { unit: 'A', decimals: 1, min: 0, max: range ? range[1] : ofSeen(1) };
    case 'throughput': return { unit, decimals: 1, min: 0, max: ofSeen(10) };
    case 'data': return { unit, decimals: 1, min: 0, max: ofSeen(1) };
    default: {
      if (range) return { unit, decimals: range[1] - range[0] <= 2 ? 2 : 0, min: range[0], max: range[1] };
      return { unit, decimals: 0, min: 0, max: ofSeen(1) };
    }
  }
}

const num0 = (/** @type {unknown} */ v) => (typeof v === 'number' && Number.isFinite(v) ? v : 0);

/**
 * A graphics card's power limit, from its power draw and the draw in percent
 * of the limit (`gpu.power`, `gpu.power_load`), for its power values; null when
 * it is not known (or the value is not the card's).
 * @param {any} it @param {Record<string, number>} values
 */
export function gpuPowerLimit(it, values) {
  if (it?.cat !== 'gpu') return null;
  const w = values['gpu.power'], pct = values['gpu.power_load'];
  if (!(typeof w === 'number' && typeof pct === 'number' && pct > 1 && w > 1)) return null;
  return Math.round((w * 100) / pct / 10) * 10;
}

/**
 * Whether a bound value can be shown here: `ok` (it has a value), `waiting`
 * (it comes while a game runs or a song plays, or is a clock value) or
 * `missing` (not available on this PC).
 * @param {string} name @param {any} signals  `GET /api/signals`.
 * @param {any} [games]
 */
export function availability(name, signals, games) {
  if (!name) return 'ok';
  const values = isObj(signals?.signals) ? signals.signals : {};
  if (typeof values[name] === 'number') return 'ok';
  if (/^(time|date)(\.|$)/.test(name)) return 'ok';
  const prefix = name.split('.')[0];
  const gameIds = new Set((Array.isArray(games?.games) ? games.games : []).map((g) => g.id));
  if (/^(audio|media|game)\./.test(name) || gameIds.has(prefix)) return 'waiting';
  const sensors = Array.isArray(signals?.sensors) ? signals.sensors : [];
  if (name.startsWith('sensor:') && sensors.some((s) => s?.name === name)) return 'waiting';
  return 'missing';
}

/** How many favourites and recent picks the browser keeps. */
export const KEEP = 12;

/** `list` with `name` first (once), at most KEEP long. @param {unknown} list @param {string} name */
export function remember(list, name) {
  const prev = Array.isArray(list) ? list.filter((x) => typeof x === 'string' && x && x !== name) : [];
  return [name, ...prev].slice(0, KEEP);
}

/** `list` with `name` added or taken away. @param {unknown} list @param {string} name */
export function toggleIn(list, name) {
  const prev = Array.isArray(list) ? list.filter((x) => typeof x === 'string' && x) : [];
  return prev.includes(name) ? prev.filter((x) => x !== name) : [...prev, name].slice(-64);
}
