// @ts-check
// Files with saved looks and own palettes, to send to someone else (no DOM):
//
//   { "format": "candela.lighting/1",
//     "looks": [{ "name": "Evening", "scene": { "layers": […], "reactions": […] } }],
//     "palettes": [{ "name": "Sunrise", "stops": [{ "pos": 0, "color": "#ff4400" }, …] }] }
//
// What belongs to one PC stays out, on the way out and again on the way in: the ids
// of devices (some hold a serial number), monitors and microphones, and the names of
// its sensors. A sensor that has a common name (`gpu.temp`, `GET /api/packs/common_names`)
// goes out under it, as a screen in a pack does. See {@link sceneForOthers}.

import { isObj } from './util.js';
import { normHex } from './color.js';
import { uniqueName } from './profiles.js';

export const FORMAT = 'candela.lighting/1';
/** The largest file read, in bytes. */
export const MAX_FILE = 1 << 20;
/** Most looks and palettes the service keeps, each (MAX_LIBRARY in web/lighting.rs). */
export const MAX_KEPT = 64;
/** Longest name, in characters. */
const MAX_NAME = 64;

/**
 * @typedef {{ name: string, scene: { layers: any[], reactions: any[] } }} Look
 * @typedef {{ name: string, stops: { pos: number, color: string }[] }} Palette
 * @typedef {{ looks: Look[], palettes: Palette[] }} Library
 */

/** Whether a signal is of this PC only: one sensor of it, or a sound source of its own. @param {unknown} s */
const isOwnSignal = (s) => typeof s === 'string' && (s.startsWith('sensor:') || s.startsWith('audio.src.'));

/**
 * The common sensor names by sensor id (`GET /api/packs/common_names`).
 * @typedef {Record<string, string>} CommonNames
 */

/** What a signal is called on another PC: its common name, or null when it is of this PC only. @param {unknown} s @param {CommonNames} common */
function travels(s, common) {
  if (!isOwnSignal(s)) return s;
  const id = String(s).startsWith('sensor:') ? String(s).slice('sensor:'.length) : '';
  return id && Object.hasOwn(common, id) && typeof common[id] === 'string' && common[id] ? common[id] : null;
}

/**
 * A copy of an effect's settings without what names this PC's parts. A binding to
 * one of its sensors goes out under the sensor's common name; one without keeps its
 * mapping and has no signal (one to be chosen).
 * @param {any} v @param {{ sensors: boolean }} found @param {CommonNames} common
 * @returns {any}
 */
function withoutOwn(v, found, common) {
  if (Array.isArray(v)) return v.map((x) => withoutOwn(x, found, common));
  if (!isObj(v)) return v;
  /** @type {Record<string, any>} */
  const out = {};
  for (const [k, x] of Object.entries(v)) out[k] = withoutOwn(x, found, common);
  if (isOwnSignal(out.signal)) {
    const to = travels(out.signal, common);
    if (to) out.signal = to;
    else { out.signal = ''; found.sensors = true; }
  }
  if (isObj(out.combine) && isOwnSignal(out.combine.with)) {
    const to = travels(out.combine.with, common);
    if (to) out.combine = { ...out.combine, with: to };
    else { delete out.combine; found.sensors = true; }
  }
  return out;
}

/** The fields of an effect that name a monitor, a device's LEDs or a sound source. @type {Record<string, string[]>} */
const OWN_FIELDS = { screen_ambience: ['screen', 'screen_id', 'map'], audio: ['source'] };

/**
 * A look's layers and reactions for another PC. A layer on certain devices comes
 * without them and switched off, so it doesn't cover the rest until devices are
 * chosen for it; when no other layer shows, it stays on, for every device. A
 * reaction on certain devices is switched off the same way. A value that follows
 * one of this PC's sensors follows its common name in `common`, or none.
 * @param {any} scene @param {CommonNames} [common]
 * @returns {{ scene: { layers: any[], reactions: any[] }, devices: number, sensors: number }}
 *   `devices`: how many layers and reactions were on certain devices; `sensors`: how
 *   many layers followed a sensor.
 */
export function sceneForOthers(scene, common = {}) {
  const layers = (Array.isArray(scene?.layers) ? scene.layers : []).filter((/** @type {any} */ l) => isObj(l) && isObj(l.effect));
  const reactions = (Array.isArray(scene?.reactions) ? scene.reactions : []).filter((/** @type {any} */ r) => isObj(r) && isObj(r.effect));
  const limited = (/** @type {any} */ x) => Array.isArray(x.devices);
  const others = layers.some((/** @type {any} */ l) => l.enabled !== false && !limited(l));
  let devices = 0, sensors = 0;
  return {
    scene: {
      layers: layers.map((/** @type {any} */ l) => {
        const { id, devices: on, zones, leds, ...rest } = l;
        const found = { sensors: false };
        const out = withoutOwn(rest, found, common);
        for (const k of OWN_FIELDS[out.effect.type] ?? []) delete out.effect[k];
        if (found.sensors) sensors++;
        if (limited(l)) { devices++; if (others) out.enabled = false; }
        return out;
      }),
      reactions: reactions.map((/** @type {any} */ r) => {
        const { id, devices: on, ...rest } = r;
        const out = withoutOwn(rest, { sensors: false }, common);
        if (isOwnSignal(out.hold)) {
          const to = travels(out.hold, common);
          if (to) out.hold = to;
          else delete out.hold;
        }
        if (limited(r)) { devices++; out.enabled = false; }
        return out;
      }),
    },
    devices,
    sensors,
  };
}

/** A file's text. @param {Partial<Library>} lib @param {CommonNames} [common] */
export function fileText(lib, common = {}) {
  return `${JSON.stringify({
    format: FORMAT,
    ...(lib.looks?.length ? { looks: lib.looks.map((l) => ({ name: l.name, scene: sceneForOthers(l.scene, common).scene })) } : {}),
    ...(lib.palettes?.length ? { palettes: lib.palettes.map((p) => ({ name: p.name, stops: p.stops })) } : {}),
  }, null, 2)}\n`;
}

/** The name of the file a look or a palette is saved as. @param {string} name */
export const fileName = (name) => `${name.normalize('NFKD').replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-+|-+$/g, '').slice(0, 50) || 'lighting'}.candela-lighting.json`;

/** A name a file gave, tidied, or null. @param {unknown} v */
const nameOf = (v) => (typeof v === 'string' && [...v.trim()].slice(0, MAX_NAME).join('').trim()) || null;

/**
 * The looks and palettes in a file's text; null when it isn't such a file. One that
 * can't be used is passed over.
 * @param {string} text
 * @returns {Library | null}
 */
export function readFile(text) {
  let v;
  try { v = JSON.parse(text.replace(/^\uFEFF/, '')); } catch { return null; }
  if (!isObj(v) || typeof v.format !== 'string' || !v.format.startsWith('candela.lighting/')) return null;
  /** @type {Library} */
  const out = { looks: [], palettes: [] };
  for (const l of Array.isArray(v.looks) ? v.looks : []) {
    const name = nameOf(l?.name);
    const { scene } = sceneForOthers(l?.scene);
    if (name && (scene.layers.length || scene.reactions.length)) out.looks.push({ name, scene });
  }
  for (const p of Array.isArray(v.palettes) ? v.palettes : []) {
    const name = nameOf(p?.name);
    const stops = (Array.isArray(p?.stops) ? p.stops : [])
      .map((/** @type {any} */ s) => ({ pos: Number(s?.pos), color: normHex(s?.color) }))
      .filter((/** @type {any} */ s) => s.color && Number.isFinite(s.pos) && s.pos >= 0 && s.pos <= 1);
    if (name && stops.length >= 2) out.palettes.push({ name, stops });
  }
  return out.looks.length || out.palettes.length ? out : null;
}

/** Whether two values are the same as JSON, whatever the order of their fields. @param {any} a @param {any} b @returns {boolean} */
export function same(a, b) {
  if (Array.isArray(a)) return Array.isArray(b) && a.length === b.length && a.every((x, i) => same(x, b[i]));
  if (!isObj(a)) return a === b;
  if (!isObj(b)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((k) => k in b && same(a[k], b[k]));
}

/**
 * `lib` with what a file brought: under a name of its own ("Evening 2") where the
 * name is taken. What is there already, the same under the same name, isn't added
 * again.
 * @param {Library} lib @param {Library} file
 * @returns {{ library: Library, looks: string[], palettes: string[] }} the library, and the names added
 */
export function added(lib, file) {
  /** @template {{ name: string }} T @param {T[]} list @param {T[]} more @param {(x: T) => any} what */
  const join = (list, more, what) => {
    const out = [...list];
    /** @type {string[]} */
    const names = [];
    for (const x of more) {
      if (out.some((o) => o.name === x.name && same(what(o), what(x)))) continue;
      const taken = out.map((o) => o.name);
      // Room for the number of a second one.
      const name = uniqueName(taken.includes(x.name) ? [...x.name].slice(0, MAX_NAME - 3).join('') : x.name, taken);
      out.push({ ...x, name });
      names.push(name);
    }
    return { out, names };
  };
  const looks = join(lib.looks, file.looks, (l) => sceneForOthers(l.scene).scene);
  const palettes = join(lib.palettes, file.palettes, (p) => p.stops);
  return { library: { ...lib, looks: looks.out, palettes: palettes.out }, looks: looks.names, palettes: palettes.names };
}
