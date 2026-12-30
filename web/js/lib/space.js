// @ts-check
// Device space: where LEDs sit in a device's own unit square, and LED ranges
// (no DOM).

import { clamp, isObj, num, TAU } from './util.js';

/* ─── Device space: where LEDs sit in a device's own square ─── */

/** LED positions of a zone in its own 0..1 square, as the service lays them out. */
function zonePoints(zone) {
  const n = Math.max(0, Math.floor(num(zone?.led_count)));
  const l = isObj(zone?.layout) ? zone.layout : {};
  const out = new Array(n).fill(null);
  if (l.type === 'single') out.fill([0.5, 0.5]);
  else if (l.type === 'ring') {
    for (let i = 0; i < n; i++) { const a = (TAU * i) / Math.max(1, n); out[i] = [0.5 + 0.45 * Math.sin(a), 0.5 - 0.45 * Math.cos(a)]; }
  } else if (l.type === 'matrix') {
    const w = Math.max(1, Math.floor(num(l.width, 1))), hh = Math.max(1, Math.floor(num(l.height, 1)));
    (Array.isArray(l.map) ? l.map : []).forEach((led, cell) => {
      if (Number.isInteger(led) && led >= 0 && led < n && !out[led]) out[led] = [((cell % w) + 0.5) / w, (Math.floor(cell / w) + 0.5) / hh];
    });
    let missing = 0, k = 0;
    for (const p of out) if (!p) missing++;
    for (let i = 0; i < n; i++) if (!out[i]) out[i] = [++k / (missing + 1), 1];
  } else if (l.type === 'points') {
    const pts = Array.isArray(l.points) ? l.points : [];
    for (let i = 0; i < n; i++) out[i] = Array.isArray(pts[i]) ? [clamp(num(pts[i][0], 0.5), 0, 1), clamp(num(pts[i][1], 0.5), 0, 1)] : [0.5, 0.5];
  } else {
    for (let i = 0; i < n; i++) out[i] = [n <= 1 ? 0.5 : (i + 0.5) / n, 0.5];
  }
  return out;
}

/** A zone's place in its device's unit square, [x, y, w, h], or null (it shares a band). */
export function zoneRect(zone) {
  const r = zone?.rect;
  return Array.isArray(r) && r.length === 4 ? r.map((v) => num(v)) : null;
}

/**
 * [lx, ly] pairs of every LED of a device in a unit square, as the service lays them
 * out: zones with a rect in it, the others stacked as bands. With something hanging
 * below the device (on a motherboard's headers), the square is the box round it all.
 */
export function deviceSpace(zones) {
  const list = Array.isArray(zones) ? zones : [];
  const rects = list.map(zoneRect);
  const bands = Math.max(1, rects.filter((r) => !r).length);
  const hangs = (/** @type {number[] | null} */ r) => !!r && r[1] >= 1;
  let ew = 1, eh = 1;
  list.forEach((z, zi) => {
    const r = rects[zi];
    if (r && hangs(r) && num(z?.led_count) > 0) { ew = Math.max(ew, r[0] + r[2]); eh = Math.max(eh, r[1] + r[3]); }
  });
  const out = [];
  let band = 0;
  list.forEach((z, zi) => {
    const r = rects[zi];
    for (const [x, y] of zonePoints(z)) {
      const [px, py] = r ? [r[0] + x * r[2], r[1] + y * r[3]] : [x, (band + y) / bands];
      out.push(clamp(px / ew, 0, 1), clamp(hangs(r) ? py / eh : clamp(py, 0, 1) / eh, 0, 1));
    }
    if (!r) band++;
  });
  return Float32Array.from(out);
}

const ledMetaCache = new WeakMap();
/**
 * Per-LED extras of a layout: the part an LED is placed with (-1: the device's own
 * rectangle) and its device-space position. Older services send only [x, y, device].
 */
export function ledMeta(layout) {
  if (!isObj(layout)) return { part: new Int16Array(0), lx: new Float32Array(0), ly: new Float32Array(0), six: false };
  let m = ledMetaCache.get(layout);
  if (m) return m;
  const leds = Array.isArray(layout.leds) ? layout.leds : [];
  const n = leds.length;
  const part = new Int16Array(n).fill(-1), lx = new Float32Array(n), ly = new Float32Array(n);
  let six = n > 0;
  for (let i = 0; i < n; i++) {
    const l = leds[i];
    if (Array.isArray(l) && l.length >= 6) { part[i] = num(l[3], -1); lx[i] = num(l[4], 0.5); ly[i] = num(l[5], 0.5); } else six = false;
  }
  m = { part, lx, ly, six };
  ledMetaCache.set(layout, m);
  return m;
}

/* ─── Rows: a device placed as the rows it comes in (a hub's ports) ─── */

/** Whether a part is one of the rows a device comes in (a hub's port): it has the row's name. */
export const isRowPart = (pt) => typeof pt?.group === 'string' && pt.group !== '';

/**
 * Whether a part is what is on a motherboard's header (a strip, or a row of fans):
 * an item of its own on the layout, while the board keeps its box.
 */
export const isHeaderPart = (pt) => typeof pt?.header === 'string' && pt.header !== '';

/**
 * Whether a cooler is its pump head and nothing else (its fans hang on another
 * controller), and that is a part: once it sits on the CPU socket, nothing of the
 * cooler is left where it was, so the part stands for it.
 */
export function isOnePart(dev) {
  if (dev?.kind !== 'cooler' || !Array.isArray(dev.parts) || dev.parts.length !== 1 || !Array.isArray(dev.zones)) return false;
  const [pt] = dev.parts;
  return !num(pt?.zone) && !num(pt?.start) && pt?.count == null && Math.max(1, num(pt?.zones, 1)) === dev.zones.length;
}

/**
 * Whether a device is placed as its rows (a fan hub) or as its one part (see
 * isOnePart): every LED of it is in a part (`all`: see allInParts).
 * Such a device has no box of its own: each row is an item on the layout by itself.
 */
export const placedAsRows = (dev, all) => !!all && Array.isArray(dev?.parts) && (dev.parts.some(isRowPart) || isOnePart(dev));

/**
 * The devices of a layout (by index) whose every LED is in a part, as its LEDs
 * say (`[x, y, device, part, ...]`; an older service sends no parts: none).
 */
export function allInParts(layout) {
  const meta = ledMeta(layout);
  const devs = Array.isArray(layout?.devices) ? layout.devices : [];
  const out = new Set();
  devs.forEach((d, i) => {
    const start = num(d?.led_start), n = num(d?.led_count);
    if (!Array.isArray(d?.parts) || !d.parts.length || !n) return;
    for (let j = start; j < start + n && j < meta.part.length; j++) if (meta.part[j] < 0) return;
    out.add(i);
  });
  return out;
}

/**
 * The rectangles a device of a layout is shown as: its own, or its rows' for one
 * placed as its rows (`rows`), and what is on a motherboard's headers beside it.
 * @param {any} dev @param {boolean} rows
 */
export function shownRects(dev, rows) {
  const parts = (Array.isArray(dev?.parts) ? dev.parts : []).filter(isObj);
  if (rows) return parts;
  return [...(isObj(dev?.placement) ? [dev.placement] : []), ...parts.filter(isHeaderPart)];
}

/**
 * Which devices of a layout (by index) aren't on the canvas: those that don't
 * follow the linked lighting (their own effect, left alone or off). Of these, a
 * motherboard that something shown sits on (a pump head, memory, a graphics card)
 * is a `base`: only the board itself shows, quietly.
 * @param {any} layout
 * @param {(id: string) => string | null} modeOf  a device's lighting mode, null when it has none
 */
export function offCanvas(layout, modeOf) {
  /** @type {any[]} */
  const devs = Array.isArray(layout?.devices) ? layout.devices : [];
  const skips = devs.map((d) => { const m = modeOf(d.id); return !!m && m !== 'linked'; });
  const link = (/** @type {any} */ x) => (typeof x?.link === 'string' ? x.link : '');
  /** @type {Set<number>} */
  const hidden = new Set();
  /** @type {Set<number>} */
  const bases = new Set();
  devs.forEach((b, i) => {
    if (!skips[i]) return;
    const seated = b.kind === 'motherboard' && devs.some((d, j) => !skips[j] && j !== i && (d.mount?.board === b.id
      || (link(b) && ((d.kind === 'memory' && link(d) === link(b)) || (Array.isArray(d.parts) && d.parts.some((/** @type {any} */ pt) => link(pt) === link(b)))))));
    (seated ? bases : hidden).add(i);
  });
  return { hidden, bases };
}

/** The devices of a layout (by index) placed as their rows (see placedAsRows). */
export function rowDevices(layout) {
  const devs = Array.isArray(layout?.devices) ? layout.devices : [];
  return new Set([...allInParts(layout)].filter((i) => placedAsRows(devs[i], true)));
}

/**
 * The proportions of a device's own space in a preview. Device space doesn't depend
 * on the canvas, so it comes from the zones: a strip is wide, a matrix has its
 * grid's shape, rings and several stacked zones are square. Without zone
 * information, the device's rectangle on the canvas stands in.
 */
export function deviceAspect(p, zones) {
  if (Array.isArray(zones) && zones.length > 1) return 1;
  if (Array.isArray(zones) && zones.length === 1) {
    const l = zones[0]?.layout || {};
    if (l.type === 'linear') return 6;
    if (l.type === 'matrix') return clamp(num(l.width, 1) / Math.max(1, num(l.height, 1)), 0.35, 6);
    if (l.type === 'ring' || l.type === 'points' || l.type === 'single') return 1;
  }
  if (!isObj(p) || !num(p.w) || !num(p.h)) return 1;
  return clamp(p.w / p.h, 0.35, 6);
}

/** LED ranges (`[[first, last], …]`, both ends included) as a set of indices below n. */
export function rangesToSet(ranges, n) {
  const out = new Set();
  for (const r of Array.isArray(ranges) ? ranges : []) {
    if (!Array.isArray(r)) continue;
    for (let i = Math.max(0, num(r[0])); i <= Math.min(n - 1, num(r[1])); i++) out.add(i);
  }
  return out;
}
/** A set of LED indices as sorted `[first, last]` ranges. */
export function setToRanges(set) {
  const sorted = [...set].sort((a, b) => a - b);
  const out = [];
  for (const i of sorted) {
    const last = out[out.length - 1];
    if (last && last[1] === i - 1) last[1] = i; else out.push([i, i]);
  }
  return out;
}

/**
 * A gauge's fill order, `[from, to]` runs (backwards when from > to), as LED
 * indices below n, each once, in order. Only the part of a run below n is walked,
 * so a run far past the end costs nothing.
 * @param {unknown} runs
 * @param {number} n
 * @returns {number[]}
 */
export function runsToSeq(runs, n) {
  /** @type {number[]} */
  const out = [];
  const seen = new Set();
  for (const r of Array.isArray(runs) ? runs : []) {
    if (!Array.isArray(r)) continue;
    const [a, b] = [Math.round(num(r[0])), Math.round(num(r[1]))];
    const step = a <= b ? 1 : -1;
    const [from, to] = step > 0 ? [Math.max(a, 0), Math.min(b, n - 1)] : [Math.min(a, n - 1), Math.max(b, 0)];
    for (let i = from; step > 0 ? i <= to : i >= to; i += step) {
      if (!seen.has(i)) { seen.add(i); out.push(i); }
    }
  }
  return out;
}
/**
 * LED indices in order as `[from, to]` runs, each going up or down by one.
 * @param {number[]} seq
 * @returns {[number, number][]}
 */
export function seqToRuns(seq) {
  /** @type {[number, number][]} */
  const out = [];
  for (const i of seq) {
    const r = out[out.length - 1];
    if (r) {
      const d = Math.sign(r[1] - r[0]);
      if ((d >= 0 && i === r[1] + 1) || (d <= 0 && i === r[1] - 1)) { r[1] = i; continue; }
    }
    out.push([i, i]);
  }
  return out;
}
