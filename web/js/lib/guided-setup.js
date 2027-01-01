// @ts-check
// "Detect connected devices" step by step, for an LED channel whose controller
// can't tell what is plugged into it (no DOM; editors/detect.js shows it).
//
// The LEDs of a channel are numbered from the controller outwards, and each device
// starts where the one before it ends (attached-device-detection.md 7.4), so lighting
// exactly the LEDs one device should have shows whether it has them:
//
// 1. The user picks what comes next on the channel: a fan or strip from the
//    controller's list (with its LED count), or a number of LEDs of their own.
// 2. Candela lights exactly that many LEDs from where the device should start, the
//    last of them white. All of it lit, the white LED on it and nothing past it: it
//    matches. Light past it, or no white LED on it: it has fewer LEDs. Part of it
//    dark: it has more.
// 3. Then the next device, until the user says nothing more is on the channel:
//    Candela lights every LED after the last device, and when nothing lights the
//    channel is done.
//
// Not sure what a device is? Candela can count the LEDs instead: it lights every
// LED from one point on and asks whether anything lights, halving the range each
// time (8 questions for a channel of 204 LEDs).
//
// Nothing but ordinary colours is sent, dimmed as the count light is; the result is
// the channel's device list, saved as the manual setup saves it. Where the service
// can count a port, its first LEDs are lit instead (`firstLeds`): then nothing is
// saved before the end, and the answers are about where the light ends.

import { EDGE_COLORS } from './color.js';
import { messages } from './i18n.js';

const tr = messages('devices.guided', {
  leds: { one: '{n} LED', other: '{n} LEDs' },
  nothing: 'Nothing',
  eachLeds: { one: '{count} × {name} ({n} LED each)', other: '{count} × {name} ({n} LEDs each)' },
  then: ', then ',
  total: '{parts}: {leds}',
  counted: 'LEDs counted',
});

/**
 * What a device on the channel may be.
 * @typedef {object} Kind
 * @property {string | null} id  Its layout's id; null for a number of LEDs the user gives.
 * @property {string} name
 * @property {number} leds  LEDs in one.
 */

/**
 * Devices found on the channel: several of a layout in a row are counted together.
 * @typedef {object} Found
 * @property {string | null} id
 * @property {string} name
 * @property {number} leds  LEDs in each.
 * @property {number} count
 */

/**
 * Where the guide is.
 * @typedef {object} Guide
 * @property {'pick' | 'check' | 'count' | 'end' | 'done'} step  pick: what comes
 *   next; check: whether what lights is that device; count: whether anything lights
 *   from a point on; end: whether anything lights after the last device; done: the
 *   channel's devices are known.
 * @property {number} max  Most LEDs the channel takes.
 * @property {Found[]} found  From the controller outwards.
 * @property {number} at  LEDs found so far: where the next device starts.
 * @property {Kind | null} trying  The device being checked.
 * @property {'fewer' | 'more' | null} hint  After a wrong guess: the device has fewer or more LEDs than `last`.
 * @property {number | null} last  The LED count of that guess.
 * @property {boolean} more  The end check lit something after the last device.
 * @property {{ lo: number, hi: number } | null} count  While counting: the LEDs after
 *   the devices found are at least `lo` and at most `hi`.
 */

/**
 * A highlight as `POST /api/devices/{id}/highlight` takes it, without its time.
 * @typedef {{ ranges: { start: number, count: number, color: string }[], fill: string }} Lights
 */

/** A new guide for a channel of at most `max` LEDs. @param {number} max @returns {Guide} */
export function startGuide(max) {
  return { step: 'pick', max: Math.max(0, Math.floor(max) || 0), found: [], at: 0, trying: null, hint: null, last: null, more: false, count: null };
}

/** LEDs the channel has room for after the devices found. @param {Guide} g */
export const room = (g) => Math.max(0, g.max - g.at);

/** Whether a device of `kind` fits after the devices found. @param {Guide} g @param {Kind} kind */
export const fits = (g, kind) => Number.isInteger(kind.leds) && kind.leds >= 1 && kind.leds <= room(g);

/** How many devices the found entries are. @param {Found[]} found */
export const devicesIn = (found) => found.reduce((n, f) => n + f.count, 0);

/** LEDs of the devices found. @param {Found[]} found */
export const ledsOf = (found) => found.reduce((n, f) => n + f.leds * f.count, 0);

/** The colour of the `k`-th device on a channel (as the channel setup's Check devices). @param {number} k */
export const deviceColor = (k) => EDGE_COLORS[k % EDGE_COLORS.length];

/**
 * Checks a device of `kind` next: its LEDs are lit. From any step but counting;
 * unchanged when it doesn't fit.
 * @param {Guide} g @param {Kind} kind @returns {Guide}
 */
export function tryKind(g, kind) {
  if (g.step === 'count' || !fits(g, kind)) return g;
  return { ...g, step: 'check', trying: { id: kind.id ?? null, name: kind.name, leds: kind.leds }, count: null };
}

/**
 * Another number of LEDs for the device being checked, when the user gave the
 * number (1 to the room left).
 * @param {Guide} g @param {number} leds @returns {Guide}
 */
export function setLeds(g, leds) {
  if (g.step !== 'check' || !g.trying || g.trying.id !== null || !Number.isFinite(leds)) return g;
  const n = Math.min(room(g), Math.max(1, Math.round(leds)));
  return { ...g, trying: { ...g.trying, leds: n } };
}

/**
 * Devices found plus one of `k`: after a device of the same layout it counts one
 * more of them; a number of LEDs of the user's is a device of its own.
 * @param {Found[]} found @param {Kind} k @returns {Found[]}
 */
function plusOne(found, k) {
  const last = found[found.length - 1];
  if (last && k.id !== null && last.id === k.id && last.leds === k.leds) {
    return [...found.slice(0, -1), { ...last, count: last.count + 1 }];
  }
  return [...found, { id: k.id, name: k.name, leds: k.leds, count: 1 }];
}

/**
 * What the user saw while a device was checked: exactly it lit (`matches`), light
 * past it or no white LED on it (`too_many`: it has fewer LEDs), part of it dark
 * (`too_few`: it has more).
 * @param {Guide} g @param {'matches' | 'too_many' | 'too_few'} said @returns {Guide}
 */
export function answer(g, said) {
  const t = g.trying;
  if (g.step !== 'check' || !t) return g;
  if (said === 'matches') {
    const at = g.at + t.leds;
    return { ...g, step: at >= g.max ? 'done' : 'pick', found: plusOne(g.found, t), at, trying: null, hint: null, last: null, more: false };
  }
  return { ...g, step: 'pick', trying: null, hint: said === 'too_many' ? 'fewer' : 'more', last: t.leds };
}

/**
 * "Nothing more on this channel": the end check lights every LED after the last
 * device (none left: done at once).
 * @param {Guide} g @returns {Guide}
 */
export function nothingMore(g) {
  if (g.step === 'done') return g;
  return { ...g, step: room(g) > 0 ? 'end' : 'done', trying: null, hint: null, last: null, count: null };
}

/**
 * What the end check showed: nothing lit (the channel is done) or something did
 * (there is more to find).
 * @param {Guide} g @param {'nothing' | 'something'} said @returns {Guide}
 */
export function endAnswer(g, said) {
  if (g.step !== 'end') return g;
  return said === 'nothing' ? { ...g, step: 'done', more: false } : { ...g, step: 'pick', more: true };
}

/**
 * Back to naming devices after the guide was done, for one more after them (when
 * there is room).
 * @param {Guide} g @returns {Guide}
 */
export function goOn(g) {
  if (g.step !== 'done' || room(g) === 0) return g;
  return { ...g, step: 'pick', hint: null, last: null, more: false };
}

/**
 * Counts the LEDs after the devices found instead of naming the next device.
 * @param {Guide} g @returns {Guide}
 */
export function startCount(g) {
  if (room(g) === 0 || g.step === 'done') return g;
  return { ...g, step: 'count', trying: null, hint: null, last: null, count: { lo: 0, hi: room(g) } };
}

/** While counting: the LED after the devices found that the next question lights from. @param {Guide} g */
export const countFrom = (g) => (g.count ? Math.floor((g.count.lo + g.count.hi) / 2) : 0);

/** While counting: questions left at most. @param {Guide} g */
export const countLeft = (g) => (g.count ? Math.ceil(Math.log2(g.count.hi - g.count.lo + 1)) : 0);

/**
 * The answer to a count question: whether anything lit. When the count is known
 * the LEDs counted are a device of their own and the channel is done (lit from
 * every point on means the LEDs end there).
 * @param {Guide} g @param {boolean} lit @returns {Guide}
 */
export function countAnswer(g, lit) {
  if (g.step !== 'count' || !g.count) return g;
  const from = countFrom(g);
  const c = lit ? { lo: from + 1, hi: g.count.hi } : { lo: g.count.lo, hi: from };
  if (c.lo < c.hi) return { ...g, count: c };
  const n = c.lo;
  const found = n > 0 ? [...g.found, { id: null, name: tr('counted'), leds: n, count: 1 }] : g.found;
  return { ...g, step: 'done', found, at: g.at + n, count: null, more: false };
}

/**
 * Takes back the device being checked, the count under way, or else the last
 * device found.
 * @param {Guide} g @returns {Guide}
 */
export function undo(g) {
  if (g.step === 'check' || g.step === 'count') return { ...g, step: 'pick', trying: null, count: null };
  const last = g.found[g.found.length - 1];
  const reset = { step: /** @type {const} */ ('pick'), trying: null, hint: null, last: null, more: false, count: null };
  if (!last) return { ...g, ...reset };
  const found = last.count > 1 ? [...g.found.slice(0, -1), { ...last, count: last.count - 1 }] : g.found.slice(0, -1);
  return { ...g, ...reset, found, at: g.at - last.leds };
}

/**
 * The kinds to offer next, most likely first: after a guess with too many LEDs the
 * kinds with fewer (closest first), after one with too few those with more;
 * otherwise another of the last device's layout (fans often come in a row). The
 * others follow as given.
 * @param {Guide} g @param {Kind[]} kinds
 * @returns {{ likely: Kind[], others: Kind[] }}
 */
export function suggestions(g, kinds) {
  const list = kinds.filter((k) => Number.isInteger(k.leds) && k.leds >= 1);
  let likely = [];
  if (g.hint === 'fewer' && g.last != null) {
    const last = g.last;
    likely = list.filter((k) => k.leds < last).sort((a, b) => b.leds - a.leds);
  } else if (g.hint === 'more' && g.last != null) {
    const last = g.last;
    likely = list.filter((k) => k.leds > last).sort((a, b) => a.leds - b.leds);
  } else {
    const prev = g.found[g.found.length - 1];
    if (prev && prev.id !== null) likely = list.filter((k) => k.id === prev.id);
  }
  return { likely, others: list.filter((k) => !likely.includes(k)) };
}

/**
 * The share of full white a lit LED gets when `n` LEDs are lit: as the service's
 * count light (count_white), bright enough to see and together no more than about
 * 2 A at 50 mA an LED.
 * @param {number} n
 */
export const litShare = (n) => Math.min(0.4, 40 / Math.max(1, n));

/** `hex` as it is lit with `n` LEDs lit in all. @param {string} hex @param {number} n */
export const dimmed = (hex, n) => dim(hex, litShare(n));

/** `hex` dimmed to `share` of it (a lit channel keeps at least 8). @param {string} hex @param {number} share */
function dim(hex, share) {
  const v = parseInt(hex.slice(1), 16);
  const ch = (/** @type {number} */ c) => (c ? Math.max(8, Math.floor(c * share)) : 0);
  return `#${[v >> 16, (v >> 8) & 255, v & 255].map((c) => ch(c).toString(16).padStart(2, '0')).join('')}`;
}

/**
 * What to light at the guide's step, with the channel starting at LED `base` of the
 * device; every other LED of the device is dark. Every colour is dimmed by the
 * number of LEDs lit (`litShare`), so no step asks a header for more than the
 * count light does.
 * - check: exactly the LEDs of the device being checked, its last LED white;
 * - count and end: every LED from the point asked about (the end check: after the
 *   last device) to the end of the channel, white;
 * - pick: each device found in its own colour;
 * - done: each device found in its own colour, its first LED white.
 * @param {Guide} g @param {number} base @returns {Lights}
 */
export function lights(g, base) {
  /** @type {Lights['ranges']} */
  const ranges = [];
  const white = '#ffffff';
  let n;
  if (g.step === 'check' && g.trying) {
    n = g.trying.leds;
    const start = base + g.at;
    if (n > 1) ranges.push({ start, count: n - 1, color: deviceColor(devicesIn(g.found)) });
    ranges.push({ start: start + n - 1, count: 1, color: white });
  } else if (g.step === 'count' || g.step === 'end') {
    const from = g.step === 'count' ? countFrom(g) : 0;
    n = room(g) - from;
    if (n > 0) ranges.push({ start: base + g.at + from, count: n, color: white });
  } else {
    let at = base;
    let k = 0;
    n = g.at;
    for (const f of g.found) {
      for (let i = 0; i < f.count; i++) {
        ranges.push({ start: at, count: f.leds, color: deviceColor(k) });
        if (g.step === 'done') ranges.push({ start: at, count: 1, color: white });
        at += f.leds;
        k++;
      }
    }
  }
  const share = litShare(n);
  return { ranges: ranges.map((r) => ({ ...r, color: dim(r.color, share) })), fill: '#000000' };
}

/**
 * How many of the channel's first LEDs to light at the guide's step, for a port the
 * service counts (`POST /api/devices/{id}/ports/{port}/count`: the first LEDs white,
 * dimmed, nothing saved):
 * - check: everything up to the end of the device being checked;
 * - count: everything up to the point asked about;
 * - end: every LED the channel takes;
 * - pick and done: the devices found.
 * @param {Guide} g
 */
export function firstLeds(g) {
  if (g.step === 'check' && g.trying) return g.at + g.trying.leds;
  if (g.step === 'count') return g.at + countFrom(g);
  if (g.step === 'end') return g.max;
  return g.at;
}

/**
 * The devices found as a channel setup's entries (`led_channels`, as the manual
 * setup saves them): a layout's devices with their count (a run longer than
 * `maxCount` split in two), a number of LEDs as a strip of its own.
 * @param {Found[]} found @param {number} [maxCount]
 * @returns {({ component: string, count: number } | { leds: number })[]}
 */
export function setupEntries(found, maxCount = 12) {
  /** @type {({ component: string, count: number } | { leds: number })[]} */
  const out = [];
  const most = Math.max(1, Math.floor(maxCount) || 1);
  for (const f of found) {
    if (f.id === null) {
      for (let i = 0; i < f.count; i++) out.push({ leds: f.leds });
      continue;
    }
    for (let left = f.count; left > 0; left -= most) out.push({ component: f.id, count: Math.min(left, most) });
  }
  return out;
}

/**
 * LEDs of a channel setup's entries: what the service filled in for each (a part may
 * have one of several counts), else its layout's, times its count; a plain strip's own.
 * @param {any[]} devices @param {Map<string, { leds?: number }>} layouts
 */
export function entriesLeds(devices, layouts) {
  let n = 0;
  for (const e of Array.isArray(devices) ? devices : []) {
    if (!e || typeof e !== 'object') continue;
    if (e.component == null) { n += Math.max(0, Number(e.leds) || 0); continue; }
    const each = Number(e.leds ?? layouts.get(e.component)?.leds) || 0;
    n += Math.max(0, each) * Math.max(1, Number(e.count) || 1);
  }
  return n;
}

/**
 * The devices found in words: "2 × LL RGB fan (16 LEDs each), then RGB LED strip
 * (10 LEDs): 42 LEDs", or "Nothing".
 * @param {Found[]} found
 */
export function foundText(found) {
  if (!found.length) return tr('nothing');
  const leds = (/** @type {number} */ n) => tr('leds', { n });
  // A number of LEDs the user gave or counted is just that.
  const parts = found.map((f) => (f.id === null ? leds(f.leds)
    : f.count > 1 ? tr('eachLeds', { count: f.count, name: f.name, n: f.leds }) : `${f.name} (${leds(f.leds)})`));
  // One device needs no total.
  return found.length === 1 && found[0].count === 1 ? parts[0] : tr('total', { parts: parts.join(tr('then')), leds: leds(ledsOf(found)) });
}
