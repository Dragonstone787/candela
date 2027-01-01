// @ts-check
// Signals (sensor values, game data) for pickers (no DOM).

import { isObj } from './util.js';
import { fmtValue } from './format.js';
import { clockName, partName, sensorNameOf, valueName } from './reading-names.js';

const SENSOR_KIND_LABEL = {
  temperature: 'temperature', fan: 'fan speed', voltage: 'voltage', current: 'current', power: 'power',
  clock: 'clock', load: 'load', data: 'data', throughput: 'throughput', energy: 'energy', other: '',
};

/**
 * Signals for a picker, from GET /api/signals (and /api/games for group names):
 * [{value, title?, label, detail, group, range, unit, kind?}]. The common values
 * (cpu.temp, …) come first, then every sensor under its hardware and by its own
 * name (`title`), then games and the rest. For lib/reading-devices.js each also has
 * its number (`now`; none without a value), its place in the catalog (`at`) and, for
 * a sensor, its part of the PC (`part`, docs/develop/api/sensors.md), `hardware` and highest value (`most`).
 * The names are the service's own, in English, to go by: signalName() and signalTitle() say them.
 */
export function signalOptions(signals, games) {
  const values = isObj(signals?.signals) ? signals.signals : {};
  const catalog = Array.isArray(signals?.catalog) ? signals.catalog : [];
  const sensors = Array.isArray(signals?.sensors) ? signals.sensors : [];
  // The sensors each friendly signal is read from now, as the service chose them.
  const from = isObj(signals?.from) ? signals.from : null;
  const gameNames = new Map((games?.games || []).map((g) => [g.id, g.name]));
  const groupOf = (name) => {
    const prefix = name.split('.')[0];
    if (name.startsWith('sensor:')) return 'Sensors';
    if (gameNames.has(prefix)) return gameNames.get(prefix);
    if (['cpu', 'gpu', 'ram', 'mem', 'memory', 'sys', 'system', 'net', 'disk', 'fan', 'psu', 'wireview', 'board', 'aio', 'battery'].includes(prefix)) return 'Hardware';
    return 'Other';
  };
  const shown = (v, unit) => (typeof v === 'number' ? `${fmtValue(v, unit)}${unit ? ` ${unit}` : ''}` : '');
  const number = (/** @type {unknown} */ v) => (typeof v === 'number' && Number.isFinite(v) ? v : undefined);
  const items = [];
  const seen = new Set();
  for (const c of catalog) {
    if (!c?.name || seen.has(c.name)) continue;
    seen.add(c.name);
    items.push({ value: c.name, label: c.description || '', detail: shown(values[c.name], c.unit), group: groupOf(c.name), range: c.range, unit: c.unit, now: number(values[c.name]), at: items.length,
      ...(from ? { from: Array.isArray(from[c.name]) ? from[c.name].map(String) : [] } : {}) });
  }
  // Sensors keep the service's order (hardware, then kind, then name), grouped by the part of the PC they belong to.
  const hardware = [];
  for (const s of sensors) {
    if (!s?.name || seen.has(s.name)) continue;
    seen.add(s.name);
    const group = s.part || s.hardware || 'Sensors';
    if (!hardware.includes(group)) hardware.push(group);
    items.push({ value: s.name, title: s.label || s.name, label: SENSOR_KIND_LABEL[s.kind] ?? '', detail: shown(values[s.name], s.unit), group, unit: s.unit, kind: s.kind, sensor: true, now: number(values[s.name]), part: s.part_key || '', hardware: s.hardware || '', most: number(s.max) });
  }
  for (const name of Object.keys(values).sort()) {
    // An audio layer's own source (`audio.src.<tag>.*`) is for that layer only: a binding can't start it.
    if (seen.has(name) || name.startsWith('audio.src.')) continue;
    seen.add(name);
    items.push({ value: name, detail: fmtValue(values[name]), group: groupOf(name), now: number(values[name]), at: items.length });
  }
  const order = ['Hardware', ...hardware, ...gameNames.values(), 'Other', 'Sensors'];
  items.sort((a, b) => (order.indexOf(a.group) - order.indexOf(b.group)) || (a.sensor && b.sensor ? 0 : a.value.localeCompare(b.value)));
  return items;
}

/** What an item of signalOptions() is called, in the language on show: "Hot spot", "CPU temperature". */
export const signalName = (it) => (it.title ? (it.sensor ? sensorNameOf(it.value, it.title) : it.title) : valueName(it.label || '') || it.value);

/** A signal's name for people: "Hot spot (NVIDIA GeForce RTX 5090)", "CPU temperature". */
export function signalTitle(items, name) {
  const it = items.find((x) => x.value === name);
  if (!it) return clockName(name);
  return it.title ? `${signalName(it)} (${partName(it.group)})` : signalName(it);
}

/* ─── The signal browser: recently used ─── */

/** How many signals the browser remembers as recently used. */
export const RECENT_MAX = 8;

/**
 * The recently used list with `name` put first (once), at most RECENT_MAX long.
 * @param {unknown} list  As stored (anything else counts as empty).
 * @param {string} name
 * @returns {string[]}
 */
export function rememberSignal(list, name) {
  const prev = Array.isArray(list) ? list.filter((x) => typeof x === 'string' && x && x !== name) : [];
  return name ? [name, ...prev].slice(0, RECENT_MAX) : prev.slice(0, RECENT_MAX);
}
