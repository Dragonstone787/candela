// @ts-check
// Layers and reactions (no DOM): parameters, bindings and test events.

import { humanize } from './format.js';
import { normHex } from './color.js';
import { messages } from './i18n.js';

const tr = messages('lighting.reaction-fields', {
  duration: 'Duration',
  durationHelp: 'How long the animation lasts',
  pulse: 'Pulse length',
  pulseHelp: 'Time for one pulse',
  pulses: 'Pulses',
  flashesPerSecond: 'Flashes per second',
  width: 'Width',
  widthHelp: 'Width of the band or ring, as a share of the canvas',
  direction: 'Direction',
  angleHelp: 'Degrees, 0 runs left to right',
  startsFrom: 'Starts from',
  originHelp: 'Where the ring starts',
  colour: 'Colour',
});

/** What each setting of a reaction is called, and what it does.
 * @type {Record<string, () => [string, string]>} */
const REACTION_LABELS = {
  duration_ms: () => [tr('duration'), tr('durationHelp')],
  period_ms: () => [tr('pulse'), tr('pulseHelp')],
  count: () => [tr('pulses'), ''],
  hz: () => [tr('flashesPerSecond'), ''],
  width: () => [tr('width'), tr('widthHelp')],
  angle: () => [tr('direction'), tr('angleHelp')],
  origin: () => [tr('startsFrom'), tr('originHelp')],
  color: () => [tr('colour'), ''],
};

/** Makes up parameter descriptions for a reaction type from its example. */
export function inferParam(key, sample) {
  const [label, help] = REACTION_LABELS[key]?.() ?? [humanize(key), ''];
  if (key === 'origin') return { key, label, help, kind: 'origin' };
  if (key === 'color' || (typeof sample === 'string' && normHex(sample, false))) return { key, label, help, kind: 'color' };
  if (key.endsWith('_ms')) return { key, label, help, kind: 'number', min: 0, max: key === 'period_ms' ? 3000 : 5000, step: 10, unit: 'ms', int: true };
  if (key === 'count') return { key, label, help, kind: 'number', min: 1, max: 20, step: 1, int: true };
  if (key === 'hz') return { key, label, help, kind: 'number', min: 0.5, max: 30, step: 0.5, unit: 'Hz' };
  if (key === 'width') return { key, label, help, kind: 'number', min: 0.01, max: 1, step: 0.01 };
  if (key === 'angle') return { key, label, help, kind: 'number', min: 0, max: 360, step: 1, unit: '°' };
  if (typeof sample === 'boolean') return { key, label, help, kind: 'bool' };
  if (typeof sample === 'number') return { key, label, help, kind: 'number', min: Math.min(0, sample), max: Math.max(1, sample * 4), step: Number.isInteger(sample) ? 1 : 0.01 };
  return { key, label, help, kind: 'json' };
}

// The binding maths (curves too) lives with the rest of it.
export { mapBinding } from './bindings.js';

/** More switches of the whole picture a second than this can set off seizures (WCAG 2.3.1). */
export const SAFE_FLASHES = 3;

/**
 * Whether reaction `r` can flash everything more than {@link SAFE_FLASHES} times
 * a second: a strobe above it, pulses faster than it (more than three of them, or
 * held while a state lasts), and a flash held while a state lasts, which repeats
 * as often as it is short. A ring, a band or a steady colour doesn't switch the
 * whole picture.
 * @param {{ effect?: any, hold?: unknown }} r
 */
export function flashesTooFast(r) {
  const e = r?.effect ?? {};
  const held = typeof r?.hold === 'string';
  const perSecond = (/** @type {unknown} */ ms, /** @type {number} */ fallback) => 1000 / Math.max(1, Number(ms ?? fallback) || fallback);
  switch (e.type) {
    case 'strobe': return Number(e.hz ?? 3) > SAFE_FLASHES;
    case 'pulse': return perSecond(e.period_ms, 300) > SAFE_FLASHES && (held || Number(e.count ?? 3) > SAFE_FLASHES);
    case 'flash': return held && perSecond(e.duration_ms, 450) > SAFE_FLASHES;
    default: return false;
  }
}

/**
 * Whether a layer's effect `e` can flash everything more than {@link SAFE_FLASHES}
 * times a second: an audio pulse on the beat with its flash limit switched off.
 * @param {any} e
 */
export function layerFlashesTooFast(e) {
  return e?.type === 'audio' && e.mode === 'pulse' && (e.pulse ?? 'beat') === 'beat' && e.flash_limit === false;
}

/**
 * Whether a screen-ambience layer (its `effect`) follows another monitor than
 * the one captured: only one monitor is captured at a time, the first such
 * layer's (`GET /api/screens`: its `capture` and `screens`).
 * @param {any} effect @param {any} capture @param {any[]} [screens]
 */
export function otherMonitor(effect, capture, screens = []) {
  if (!capture || !['ok', 'black', 'lost'].includes(capture.state) || typeof capture.screen !== 'number') return false;
  const id = typeof effect?.screen_id === 'string' && effect.screen_id ? effect.screen_id : null;
  const byId = id ? screens.find((sc) => sc?.id === id) : null;
  if (byId && typeof capture.screen_id === 'string' && capture.screen_id) return capture.screen_id !== id;
  const index = byId ? byId.index : effect?.screen;
  return (Number.isInteger(index) ? index : 0) !== capture.screen;
}

/**
 * Whether a gauge filled in `direction` has only one step on device `deviceId`:
 * its LEDs lie in a row across that direction (a flat strip filled bottom to
 * top), going by their places in the device's own space (`lx`, `ly` of
 * `GET /api/layout`). The service then shows the colour at the value.
 * @param {any} layout @param {string} deviceId @param {unknown} direction
 */
export function oneGaugeStep(layout, deviceId, direction) {
  const across = direction === 'bottom_to_top' || direction === 'top_to_bottom' ? 5
    : direction === 'left_to_right' || direction === 'right_to_left' ? 4 : -1;
  const devices = Array.isArray(layout?.devices) ? layout.devices : [];
  const i = devices.findIndex((/** @type {any} */ d) => d?.id === deviceId);
  if (across < 0 || i < 0 || !Array.isArray(layout?.leds)) return false;
  const at = layout.leds.filter((/** @type {any} */ l) => Array.isArray(l) && l[2] === i).map((/** @type {any[]} */ l) => Number(l[across]));
  if (at.length < 2 || at.some((v) => !Number.isFinite(v))) return false;
  // Closer than this they count as level, as the service has it.
  return Math.max(...at) - Math.min(...at) <= 0.004;
}

export function testEventName(pattern) {
  const p = String(pattern || '').trim();
  if (!p || p === '*') return 'test.event';
  if (p.endsWith('*')) return `${p.slice(0, -1)}test`;
  return p;
}

/* ─── Copied layers ───
   A place of layers is where an editor's layers live, named as profileWithPart
   (lib/scenes.js) names them: `{}` for the linked layers, `{ device: id }` for a
   device's own effects and `{ group: id }` for a device group's. */

/**
 * @typedef {{ device?: string, group?: string }} LayerPlace
 * @typedef {{ layers: Record<string, any>[], from: LayerPlace | null }} LayerClip
 */

/** @param {unknown} v @returns {LayerPlace | null} */
function asPlace(v) {
  if (v === null || typeof v !== 'object' || Array.isArray(v)) return null;
  const p = /** @type {Record<string, unknown>} */ (v);
  if (typeof p.device === 'string' && p.device) return { device: p.device };
  if (typeof p.group === 'string' && p.group) return { group: p.group };
  return p.device === undefined && p.group === undefined ? {} : null;
}

/** @param {LayerPlace} a @param {LayerPlace} b */
const samePlace = (a, b) => (a.device ?? null) === (b.device ?? null) && (a.group ?? null) === (b.group ?? null);

/** A layer as scenes hold it: an object with an effect of some type. @param {any} l */
const isLayer = (l) => l !== null && typeof l === 'object' && !Array.isArray(l)
  && l.effect !== null && typeof l.effect === 'object' && typeof l.effect.type === 'string' && l.effect.type !== '';

/**
 * Layers as text for the clipboard, saying where they were copied from.
 * @param {Record<string, any>[]} layers
 * @param {LayerPlace} from
 */
export function layerClipText(layers, from) {
  return JSON.stringify({ kind: 'candela-layers', format: 1, from: asPlace(from) ?? {}, layers });
}

/**
 * The layers in clipboard text: Candela's own (see layerClipText), or one layer
 * or a list of them as a profile file has them (copied from nowhere known).
 * Null for anything else.
 * @param {unknown} text
 * @returns {LayerClip | null}
 */
export function parseLayerClip(text) {
  if (typeof text !== 'string' || text.length > 1 << 20) return null;
  let v;
  try { v = JSON.parse(text); } catch { return null; }
  let layers = v;
  /** @type {LayerPlace | null} */
  let from = null;
  if (v !== null && typeof v === 'object' && !Array.isArray(v) && v.kind === 'candela-layers') {
    if (v.format !== 1) return null;
    layers = v.layers;
    from = asPlace(v.from);
  } else if (!Array.isArray(v)) layers = [v];
  if (!Array.isArray(layers) || !layers.length || !layers.every(isLayer)) return null;
  return { layers, from };
}

/**
 * Copied layers made fit for the place they are pasted into (`to`), from the
 * place they were copied from (`from`; null when not known). The effect and its
 * settings, the name, blend, opacity and whether it shows are kept. Where a layer
 * shows (devices, zones, LEDs) is kept only in the same place (another profile's
 * copy of it): those mean other things anywhere else, so there it shows on
 * everything (every device, every zone and LED, every member of the group), as
 * devices.js does when a device starts from the linked layers. The copies are new
 * objects; an `id` one carries is left out, so a pasted layer is one of its own.
 * @param {Record<string, any>[]} layers
 * @param {LayerPlace | null} from
 * @param {LayerPlace} to
 * @returns {Record<string, any>[]}
 */
export function layersFor(layers, from, to) {
  const same = !!from && samePlace(from, to);
  return layers.map((layer) => {
    const { id, devices, zones, leds, ...rest } = JSON.parse(JSON.stringify(layer));
    if (same) return { ...rest, ...(devices !== undefined && { devices }), ...(zones !== undefined && { zones }), ...(leds !== undefined && { leds }) };
    return to.device ? { ...rest, zones: null } : { ...rest, devices: null };
  });
}
