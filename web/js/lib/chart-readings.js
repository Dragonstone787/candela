// @ts-check
// Several readings on one graph of the Monitor (pages/sensors-overview.js; no DOM): how
// they are told apart, which ones can be added, and what they are called. A
// card's own reading is always the first; up to three more go beside it, each
// in a place of its own that it keeps when another one goes. A graph has two
// scales, so two units at most.

import { fmtValue } from './format.js';
import { messages } from './i18n.js';
import { readingIndex } from './reading-devices.js';
import { signalOptions } from './signals.js';

/** An answer older than this (ms) is no value now: a graph doesn't draw what wasn't measured. */
export const STALE_MS = 3000;

/**
 * The value for a graph's step now: `value` while the answer it came with
 * (`answered`, ms on the same clock as `now`) is at most STALE_MS old, else none.
 * @param {number | null} value @param {number | null | undefined} answered @param {number} now
 */
export const liveOrNone = (value, answered, now) => (typeof answered === 'number' && now - answered <= STALE_MS ? value : null);

/** @typedef {import('./history.js').HistoryEntry & { from?: string[], part?: string }} CatalogueEntry */
/** A fan channel: its history name, its own, its device's and its speed now. @typedef {{ name: string, title: string, device: string, rpm: number | null }} Fan */

const t = messages('monitor.chart', {
  named: '{reading} ({device})',
  fanSpeed: 'fan speed',
});

/**
 * How the readings of a graph look, the card's own first: a series colour and a
 * line style each. The first three colours differ for colour-blind eyes in the
 * light and the dark theme whichever two are side by side; the fourth comes
 * close to one of them there, so the style tells them apart too (and in every
 * other theme).
 */
export const PLACES = [{ color: 1, dash: 0 }, { color: 2, dash: 1 }, { color: 4, dash: 2 }, { color: 3, dash: 3 }];
/** The most readings a card's graph takes besides its own. */
export const MAX_ADDED = PLACES.length - 1;

/** The readings added to a card, by place (null: a free place), as stored; anything else counts as none. @param {unknown} list @returns {(string | null)[]} */
export const addedTo = (list) => (Array.isArray(list) ? list.slice(0, MAX_ADDED).map((x) => (typeof x === 'string' && x ? x : null)) : []);

/** `list` with `name` in its first free place (as it is when it is there already or none is free). @param {unknown} list @param {string} name */
export function withReading(list, name) {
  const out = addedTo(list);
  if (out.includes(name)) return out;
  const free = out.indexOf(null);
  if (free >= 0) out[free] = name; else if (out.length < MAX_ADDED) out.push(name);
  return out;
}

/** `list` without `name`; the others keep their places. @param {unknown} list @param {string} name */
export function withoutReading(list, name) {
  const out = addedTo(list).map((x) => (x === name ? null : x));
  while (out.length && out.at(-1) === null) out.pop();
  return out;
}

/**
 * The units a graph has a scale for, of its readings' units in their order: the
 * card's own, and the first other one. A third can come from what was kept, when
 * the card's own reading changed (its temperature is gone, so its load leads).
 * @param {string[]} units
 */
export const scalesOf = (units) => [...new Set(units)].slice(0, 2);

/** The fan channels as a picker's items, each on its device. @param {Fan[]} fans @param {Map<string, CatalogueEntry>} catalogue */
const fanItems = (fans, catalogue) => fans.filter((f) => catalogue.has(f.name)).map((f) => ({
  value: f.name, title: f.title, label: t('fanSpeed'), group: f.device, unit: 'RPM', kind: 'fan', sensor: true,
  part: catalogue.get(f.name)?.part || '', hardware: f.device,
  now: f.rpm ?? undefined, most: f.rpm ?? undefined, detail: f.rpm === null ? '' : `${fmtValue(f.rpm, 'RPM')} rpm`,
}));

/**
 * Every reading the history can keep, as a picker's items.
 * @param {any} signals  `GET /api/signals`. @param {Map<string, CatalogueEntry>} catalogue  `GET /api/history/readings`, by name. @param {Fan[]} fans
 */
const allItems = (signals, catalogue, fans) => [...signalOptions(signals, null).filter((it) => catalogue.has(it.value)), ...fanItems(fans, catalogue)];

/**
 * What can be added to a graph that shows `taken` (history names) in `units`:
 * what the history can keep, not what is on it already (nor the same reading
 * under its other name), and in one of its units once it has two.
 * @param {any} signals @param {Map<string, CatalogueEntry>} catalogue @param {Fan[]} fans @param {string[]} taken @param {string[]} units
 */
export function readingChoices(signals, catalogue, fans, taken, units) {
  /** The sensor a name stands for alone. @param {string} name */
  const sensorOf = (name) => { const from = catalogue.get(name)?.from; return from?.length === 1 ? from[0] : ''; };
  const names = new Set(taken);
  const sensors = new Set(taken.map(sensorOf).filter(Boolean));
  return allItems(signals, catalogue, fans).filter((it) => !names.has(it.value) && !(sensorOf(it.value) && sensors.has(sensorOf(it.value)))
    && (units.length < 2 || units.includes(it.unit || '')));
}

/** A device's name without its maker's words ("GeForce RTX 3090" as "RTX 3090"). @param {string} name */
const short = (name) => name.replace(/^(nvidia|amd|intel)(\(r\))?\s+(?=\S)/i, '').replace(/^(geforce|radeon)(\(tm\))?\s+(?=\S)/i, '');

/**
 * The readings' names with their device ("Temperature (RTX 5090)"), by
 * history name: what a graph with several of them calls each.
 * @param {any} signals @param {Map<string, CatalogueEntry>} catalogue @param {Fan[]} fans
 * @returns {Map<string, string>}
 */
export function readingNames(signals, catalogue, fans) {
  /** @type {Map<string, string>} */
  const out = new Map();
  const { devices, all } = readingIndex(allItems(signals, catalogue, fans));
  // Where a graphics card sits only tells cards of one model apart.
  const model = (/** @type {string} */ name) => short(name).split(' · ')[0];
  const models = devices.map((d) => model(d.name));
  for (const it of all) {
    const own = model(it.deviceName ?? '');
    const device = models.filter((m) => m === own).length > 1 ? short(it.deviceName ?? '') : own;
    const name = device ? t('named', { reading: it.name, device }) : it.name;
    if (!out.has(it.value)) out.set(it.value, name);
  }
  return out;
}

/**
 * The name the history keeps a reading by: its own if that is logged, else the
 * other one of the same sensor (`gpu.temp` for `sensor:nvml/…/temp`) if that is.
 * @param {string} name @param {Map<string, CatalogueEntry>} catalogue @param {Map<string, string>} logged  loggedNames().
 */
export function keptName(name, catalogue, logged) {
  if (catalogue.get(name)?.logged) return name;
  const id = name.startsWith('sensor:') ? name.slice(7) : catalogue.get(name)?.from?.length === 1 ? catalogue.get(name)?.from?.[0] ?? '' : '';
  return (id && logged.get(id)) || name;
}
