// @ts-check
// Live state the pages share, as signals (docs/develop/website-kit.md, "Elements"): an
// element that reads one renders again when it changes (base/element.js). The
// connection and the status follow core.js and shell.js, which still keep them in
// `live` and `store` for the pages built with h(); sensors are polled only while
// a page follows them.

import { api, live, on, store } from './core.js';
import { poll } from './ui.js';
import { isObj } from './lib/util.js';
import { batch, signal } from './base/lit.js';

/** The live connection to the service: 'connecting', 'live', 'offline' or 'paused'. */
export const connection = signal(live.state);
on('ws', (/** @type {string} */ s) => { connection.value = s; });

/** The service's status (GET /api/status), null until it first answers. */
export const status = signal(/** @type {Record<string, any> | null} */ (store.status));
on('status', (/** @type {Record<string, any>} */ s) => { status.value = s; });

/**
 * The part of the PC a reading belongs to (docs/develop/api/sensors.md, Parts): its key, name
 * and kind, the source that read it and its source group.
 * @typedef {{ key: string, name: string, kind: string, source: string, group: string }} ReadingPart
 */
/**
 * One sensor reading (docs/develop/api/sensors.md, GET /api/sensors).
 * @typedef {{ id: string, label: string, hardware: string, kind: string, unit?: string,
 *   value?: number | null, min?: number | null, max?: number | null, avg?: number | null, part?: ReadingPart }} Reading
 */
/**
 * A part's source group: readings of one source on one piece of hardware, with
 * the part the rules gave it (`auto`), the one chosen by hand (`chosen`) and
 * the one it is in; `targets` the parts it may go to (of its kind), `pick`
 * when it waits for the user because two or more graphics cards would fit.
 * @typedef {{ key: string, source: string, hardware: string, auto: string, chosen: string | null, part: string, movable: boolean,
 *   targets?: string[], pick?: boolean }} PartGroup
 */
/**
 * A graphics card's power by its sources, the most direct first (docs/develop/api/sensors.md, Parts).
 * @typedef {{ id: string, source: string, measures: string, value: number, same: boolean, too_far: boolean,
 *   delta_w?: number, delta_pct?: number, allowed_w?: number }} PowerSource
 * @typedef {{ headline: string, value: number, sources: PowerSource[], margin_w: number | null, too_far: boolean }} PartPower
 */
/**
 * A part of the PC with its readings' sources and key figures; a graphics
 * card with its PCI address (`pci`), its slot where the system names it, the
 * name with where it sits (`title`) and Candela's name when the user named it
 * (`auto_name`); `unplaced`: only sources that wait for "Belongs to".
 * @typedef {{ key: string, name: string, kind: string, integrated?: boolean, readings: number, sources: string[],
 *   groups: PartGroup[], figures: { role: string, id: string, history: string }[], power?: PartPower,
 *   pci?: string, slot?: string, place?: string, title?: string, auto_name?: string, unplaced?: boolean }} SensorPart
 */
/**
 * A sensor source: a hardware monitor Candela reads (its readings, or why not).
 * @typedef {{ name: string, ok: boolean, readings?: number, error?: string }} SensorSource
 */

/**
 * The sensors, while a page follows them: what the service sent last (readings
 * without an id left out), and when. null before the first answer, and again
 * once no page follows them.
 * `parts`: the parts of the PC (empty from an older service); `rates`: whether
 * the devices' update rates are among the readings; `cards`: the graphics
 * cards' settings (one panel for all, the order).
 * @typedef {{ as_one: boolean, order: string[] }} CardSettings
 * @typedef {{ readings: Reading[], sources: SensorSource[], parts: SensorPart[], rates: boolean, cards: CardSettings, at: number }} Sensors
 */
export const sensors = signal(/** @type {Sensors | null} */ (null));
/** Why the last request for the sensors failed; null once one works. */
export const sensorsError = signal(/** @type {string | null} */ (null));

let followers = 0;
/** @type {AbortController | null} */
let sensorPoll = null;
/** @type {{ now(): void } | null} */
let sensorPoller = null;

/** @param {AbortSignal} stop  The poll's: an answer that comes after it ended is dropped. */
async function fetchSensors(stop) {
  let d;
  try {
    d = await api.get('/api/sensors');
  } catch (e) {
    if (!stop.aborted) sensorsError.value = e?.message || String(e);
    return;
  }
  if (stop.aborted) return;
  const readings = Array.isArray(d?.readings) ? d.readings.filter((r) => isObj(r) && r.id) : [];
  const sources = Array.isArray(d?.sources) ? d.sources.filter(isObj) : [];
  const parts = Array.isArray(d?.parts) ? d.parts.filter((p) => isObj(p) && typeof p.key === 'string') : [];
  const gc = isObj(d?.graphics_cards) ? d.graphics_cards : {};
  const cards = { as_one: gc.as_one === true, order: Array.isArray(gc.order) ? gc.order.filter((k) => typeof k === 'string') : [] };
  batch(() => {
    sensorsError.value = null;
    sensors.value = { readings, sources, parts, rates: d?.update_rates === true, cards, at: performance.now() };
  });
}

/**
 * Keeps `sensors` up to date, every second while the tab is visible, until `life`
 * aborts. Pages that follow at the same time share one poll; it stops when the
 * last one leaves.
 * @param {AbortSignal} life
 * @returns {{ now(): void }} now() asks again at once (after a reset).
 */
export function followSensors(life) {
  const now = { now() { sensorPoller?.now(); } };
  if (life.aborted) return now;
  followers++;
  if (!sensorPoll) {
    const stop = (sensorPoll = new AbortController()).signal;
    sensorPoller = poll(() => fetchSensors(stop), 1000, stop);
  }
  life.addEventListener('abort', () => {
    if (--followers > 0) return;
    sensorPoll?.abort();
    sensorPoll = null;
    sensorPoller = null;
    sensors.value = null;
    sensorsError.value = null;
  }, { once: true });
  return now;
}
