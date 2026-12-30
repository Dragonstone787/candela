// @ts-check
// Device drawings without the DOM: the path builders, a drawing checked from
// the service's answer, a generic drawing made from a device's zones (for
// services without drawings), the drawing of a screen, and the LED geometry a
// canvas draws from. drawings.js (today's pages) and <cd-device-art> (the kit)
// both draw from here.

import { clamp, isObj, num, r2, TAU } from './util.js';
import { deviceAspect, deviceSpace, zoneRect } from './space.js';

/** An LED whose brightest channel is under this is drawn as off. */
export const LED_ON_MIN = 8;

/**
 * The size of all of a drawing, in mm: the product's, or more where something hangs
 * below it (what is plugged into a motherboard's headers).
 * @param {{ size_mm: number[], full_mm?: number[] | null }} dr
 */
export const wholeMm = (dr) => dr.full_mm ?? dr.size_mm;

/**
 * Checks a drawing from the service (GET /api/devices/{id}/drawing) and adds
 * the LED count its driver reports (`driverLeds`), for the comparison.
 * @param {any} raw @param {number} [driverLeds]
 */
export function normalizeDrawing(raw, driverLeds = 0) {
  if (!isObj(raw) || !Array.isArray(raw.size_mm) || !Array.isArray(raw.leds)) return null;
  const W = num(raw.size_mm[0]), H = num(raw.size_mm[1]);
  if (!(W > 0 && H > 0)) return null;
  const d = {
    gen: raw.gen ?? null,
    size_mm: [W, H],
    /** @type {number[] | null} */
    full_mm: Array.isArray(raw.full_mm) ? [Math.max(W, num(raw.full_mm[0])), Math.max(H, num(raw.full_mm[1]))] : null,
    // What is on a motherboard's headers, each an item of its own on the layout.
    headers: (Array.isArray(raw.headers) ? raw.headers : []).filter(isObj),
    product: isObj(raw.product) ? raw.product : null,
    exact: raw.exact !== false,
    /** A photo of the product, as large as it (`size_mm`). @type {string | null} */
    picture: typeof raw.picture === 'string' && raw.picture.startsWith('/api/') ? raw.picture : null,
    paths: (Array.isArray(raw.paths) ? raw.paths : []).filter((p) => isObj(p) && typeof p.d === 'string'),
    leds: raw.leds.filter(isObj).map((l) => ({
      x: num(l.x), y: num(l.y), w: num(l.w, 0), h: num(l.h, 0), shape: l.shape || 'dot', zone: num(l.zone, 0),
      copies: Array.isArray(l.copies) ? l.copies.filter((c) => Array.isArray(c) && c.length >= 2).map((c) => [num(c[0]), num(c[1])]) : [],
    })),
    zones: (Array.isArray(raw.zones) ? raw.zones : []).filter(isObj),
    screen: isObj(raw.screen) ? raw.screen : null,
    slots: (Array.isArray(raw.slots) ? raw.slots : []).filter((x) => isObj(x) && typeof x.kind === 'string' && Array.isArray(x.rect_mm) && x.rect_mm.length === 4),
  };
  d.driverLeds = driverLeds;
  return d;
}

/* ─── Path builders (millimetres) ─── */

export const P = {
  rect(x, y, w, h, r = 0) {
    r = Math.max(0, Math.min(r, w / 2, h / 2));
    if (!r) return `M${r2(x)} ${r2(y)}h${r2(w)}v${r2(h)}h${r2(-w)}Z`;
    return `M${r2(x + r)} ${r2(y)}H${r2(x + w - r)}A${r2(r)} ${r2(r)} 0 0 1 ${r2(x + w)} ${r2(y + r)}V${r2(y + h - r)}A${r2(r)} ${r2(r)} 0 0 1 ${r2(x + w - r)} ${r2(y + h)}H${r2(x + r)}A${r2(r)} ${r2(r)} 0 0 1 ${r2(x)} ${r2(y + h - r)}V${r2(y + r)}A${r2(r)} ${r2(r)} 0 0 1 ${r2(x + r)} ${r2(y)}Z`;
  },
  circle(cx, cy, r) {
    return `M${r2(cx - r)} ${r2(cy)}a${r2(r)} ${r2(r)} 0 1 0 ${r2(2 * r)} 0a${r2(r)} ${r2(r)} 0 1 0 ${r2(-2 * r)} 0Z`;
  },
  line(x1, y1, x2, y2) { return `M${r2(x1)} ${r2(y1)}L${r2(x2)} ${r2(y2)}`; },
  /** Fan blades: curved strokes from the hub to the rim. */
  blades(cx, cy, r0, r1, n, sweep = 0.9) {
    let d = '';
    for (let i = 0; i < n; i++) {
      const a0 = (TAU * i) / n;
      const a1 = a0 + sweep;
      const am = a0 + sweep * 0.42;
      const rm = (r0 + r1) / 2;
      d += `M${r2(cx + r0 * Math.cos(a0))} ${r2(cy + r0 * Math.sin(a0))}Q${r2(cx + rm * 1.08 * Math.cos(am))} ${r2(cy + rm * 1.08 * Math.sin(am))} ${r2(cx + r1 * Math.cos(a1))} ${r2(cy + r1 * Math.sin(a1))}`;
    }
    return d;
  },
};

/**
 * How much detail a drawing shows at `w` × `h` pixels, 1 to 3: by its area, so
 * that a wide, low product (a graphics card's edge, a row of fans) shows as much
 * as a square one of the same size.
 * @param {number} w @param {number} h @param {[number, number]} [at]  The sides of a square from which 2 and 3 show.
 */
export const detailAt = (w, h, at = [96, 240]) => {
  const side = Math.sqrt(Math.max(0, w * h));
  return side <= at[0] ? 1 : side <= at[1] ? 2 : 3;
};

/** Median distance between neighbouring points (x, y pairs), or `fallback`. */
export function medianPitch(xy, fallback) {
  const n = xy.length >> 1;
  if (n < 2) return fallback;
  const step = Math.max(1, Math.floor(n / 120));
  const d = [];
  for (let i = 0; i < n; i += step) {
    let best = Infinity;
    for (let j = 0; j < n; j++) {
      if (j === i) continue;
      const q = (xy[2 * i] - xy[2 * j]) ** 2 + (xy[2 * i + 1] - xy[2 * j + 1]) ** 2;
      if (q > 1e-9 && q < best) best = q;
    }
    if (best < Infinity) d.push(Math.sqrt(best));
  }
  if (!d.length) return fallback;
  d.sort((a, b) => a - b);
  return d[d.length >> 1];
}

/** A fan frame in a square box at (x, y) of size s: body, throat, hub and blades. */
function fanPaths(x, y, s, out, zone = null) {
  const c = s / 2, r = s * 0.465;
  out.push({ role: 'body', d: P.rect(x, y, s, s, s * 0.07), lod: 1, zone: null });
  out.push({ role: 'detail', d: P.circle(x + c, y + c, r), lod: 2, zone });
  out.push({ role: 'detail', d: P.circle(x + c, y + c, s * 0.15), lod: 2, zone });
  out.push({ role: 'detail', d: P.blades(x + c, y + c, s * 0.16, r * 0.95, 9), lod: 3, zone });
}

/**
 * A generic drawing made from a device's zones, for services without drawings.
 * LEDs keep the positions the service lays them out at (the device's unit
 * square), so the drawing agrees with the canvas and with device-space effects.
 * `lcd` is the device's screen (a pump head with one gets a screen), `kindLabel`
 * the name of its kind ("AIO cooler"), `driverLeds` its driver's LED count.
 * @param {any} dev @param {{ lcd?: any, kindLabel?: string, driverLeds?: number }} [opts]
 */
export function genericDrawing(dev, { lcd = null, kindLabel = '', driverLeds = 0 } = {}) {
  const kind = dev?.info?.kind || 'other';
  const zones = Array.isArray(dev?.zones) ? dev.zones : [];
  const unit = deviceSpace(zones);
  const n = unit.length >> 1;
  const z0 = zones[0]?.layout?.type;
  const single = zones.length === 1;
  const paths = [];
  let W = 160, H = 160;
  let place = (k) => [unit[2 * k] * W, unit[2 * k + 1] * H];
  let ledW = 0;
  let shape = 'dot';
  const linear = single && (z0 === 'linear' || z0 === 'single');

  if (single && z0 === 'matrix') {
    const l = zones[0].layout;
    const cols = Math.max(1, num(l.width, 1)), rows = Math.max(1, num(l.height, 1));
    const u = 19.05, pad = 8;
    W = cols * u + pad * 2;
    H = rows * u + pad * 2;
    paths.push({ role: 'body', d: P.rect(0, 0, W, H, 6), lod: 1, zone: null });
    let keys = '';
    const map = Array.isArray(l.map) ? l.map : [];
    map.forEach((led, cell) => {
      if (!Number.isInteger(led)) return;
      const cx = pad + (cell % cols) * u, cy = pad + Math.floor(cell / cols) * u;
      keys += P.rect(cx + 1, cy + 1, u - 2, u - 2, 2);
    });
    if (keys) paths.push({ role: 'detail', d: keys, lod: 2, zone: 0 });
    place = (k) => [pad + unit[2 * k] * cols * u, pad + unit[2 * k + 1] * rows * u];
    ledW = 13;
    shape = 'key';
  } else if (linear && kind === 'memory') {
    W = 133.35; H = 42;
    paths.push({ role: 'body', d: P.rect(0, 0, W, H, 2.5), lod: 1, zone: null });
    paths.push({ role: 'diffuser', d: P.rect(5, 3, W - 10, 9, 2), lod: 1, zone: 0 });
    paths.push({ role: 'detail', d: P.line(4, 30, W - 4, 30), lod: 2, zone: null });
    place = (k) => [7 + unit[2 * k] * (W - 14), 7.5];
    ledW = 4;
  } else if (linear && kind === 'gpu') {
    W = 304; H = 120;
    paths.push({ role: 'body', d: P.rect(0, 0, W, H, 7), lod: 1, zone: null });
    for (const cx of [56, 152, 248]) {
      paths.push({ role: 'detail', d: P.circle(cx, 66, 44), lod: 2, zone: null });
      paths.push({ role: 'detail', d: P.circle(cx, 66, 13), lod: 3, zone: null });
      paths.push({ role: 'detail', d: P.blades(cx, 66, 14, 42, 11, 0.7), lod: 3, zone: null });
    }
    paths.push({ role: 'diffuser', d: P.rect(10, 6, W - 20, 9, 3), lod: 1, zone: 0 });
    place = (k) => [14 + unit[2 * k] * (W - 28), 10.5];
    ledW = 5;
  } else if (linear) {
    const pitch = 1000 / 60;
    W = Math.max(40, n * pitch);
    H = 12;
    paths.push({ role: 'diffuser', d: P.rect(0, 0, W, H, 6), lod: 1, zone: 0 });
    place = (k) => [unit[2 * k] * W, H / 2];
    ledW = 5;
    shape = 'rect';
  } else if (zones.some((z) => zoneRect(z)) && (kind === 'cooler' || kind === 'fan' || zones.length > 1)) {
    // An AIO laid out like the product: fans in a row, the pump head below.
    W = 360; H = 360;
    zones.forEach((z, zi) => {
      const r = zoneRect(z);
      if (!r) return;
      const [x, y, w, hh] = [r[0] * W, r[1] * H, r[2] * W, r[3] * H];
      if (/fan/i.test(z.name || '')) {
        const fans = Math.max(1, Math.ceil(num(z.led_count) / 8));
        const s = Math.min(hh, w / Math.max(3, fans));
        const span = s * fans;
        paths.push({ role: 'outline', d: P.rect(x + (w - Math.max(span, w)) / 2, y, Math.max(span, w), hh, 4), lod: 2, zone: zi });
        for (let f = 0; f < fans; f++) fanPaths(x + (w - span) / 2 + f * s, y + (hh - s) / 2, s, paths, zi);
      } else {
        paths.push({ role: 'body', d: P.rect(x, y, w, hh, Math.min(w, hh) * 0.1), lod: 1, zone: zi });
        if (dev && lcd) paths.push({ role: 'screen', d: P.rect(x + w * 0.16, y + hh * 0.12, w * 0.68, hh * 0.76, 2), lod: 1, zone: null });
        else paths.push({ role: 'detail', d: P.rect(x + w * 0.16, y + hh * 0.12, w * 0.68, hh * 0.76, 2), lod: 2, zone: null });
      }
    });
    ledW = 7;
  } else if (kind === 'fan' || (single && z0 === 'ring')) {
    W = 120; H = 120;
    fanPaths(0, 0, 120, paths, 0);
    ledW = 4.5;
  } else {
    const a = deviceAspect(dev?.placement, zones);
    W = 160 * Math.sqrt(a);
    H = 160 / Math.sqrt(a);
    paths.push({ role: 'body', d: P.rect(0, 0, W, H, 8), lod: 1, zone: null });
  }

  const xy = new Float32Array(n * 2);
  for (let k = 0; k < n; k++) { const [x, y] = place(k); xy[2 * k] = x; xy[2 * k + 1] = y; }
  if (!ledW) ledW = clamp(medianPitch(xy, 8) * 0.55, 2.5, 9);
  const out = [];
  const dz = [];
  let start = 0;
  zones.forEach((z, zi) => {
    const cnt = Math.max(0, Math.floor(num(z.led_count)));
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (let k = start; k < start + cnt && k < n; k++) {
      const x = xy[2 * k], y = xy[2 * k + 1];
      out.push({ x, y, w: ledW, h: shape === 'rect' ? ledW * 0.7 : ledW, shape, zone: zi, copies: [] });
      x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y);
    }
    const m = ledW;
    dz.push({ name: z.name || `Zone ${zi + 1}`, start, count: cnt, product: null, rect_mm: Number.isFinite(x0) ? [x0 - m, y0 - m, x1 - x0 + 2 * m, y1 - y0 + 2 * m] : null });
    start += cnt;
  });
  const scr = paths.find((p) => p.role === 'screen');
  let screen = null;
  if (lcd && scr) {
    const r = zones.map(zoneRect).find((rr, zi) => rr && !/fan/i.test(zones[zi].name || ''));
    if (r) screen = { lcd: lcd.id, rect_mm: [r[0] * W + r[2] * W * 0.16, r[1] * H + r[3] * H * 0.12, r[2] * W * 0.68, r[3] * H * 0.76] };
  }
  return {
    gen: null, size_mm: [W, H], exact: false, client: true,
    product: { id: null, name: `Generic ${(kindLabel || 'device').toLowerCase()}`, vendor: dev?.info?.vendor || null, variant: null },
    paths, leds: out, zones: dz, screen, driverLeds,
  };
}

/** A device page for a screen that belongs to no lighting device: the panel itself. */
export function screenDrawing(l) {
  // A display without pixels (0×0, such as a cooler's digit display) is drawn as a strip.
  const pixels = num(l.info?.width, 480) > 0 && num(l.info?.height, 480) > 0;
  const w = pixels ? num(l.info?.width, 480) : 3, hh = pixels ? num(l.info?.height, 480) : 1;
  const round = l.info?.shape === 'round';
  // Physical size unknown: draw the panel about 120 mm on its long side.
  const k = 120 / Math.max(w, hh);
  const W = w * k + 12, H = hh * k + 12;
  return {
    gen: null, size_mm: [W, H], exact: false, client: true,
    product: { id: null, name: l.name, vendor: l.info?.vendor || null, variant: pixels ? `${w}×${hh} screen` : 'digit display' },
    paths: [
      { role: 'body', d: P.rect(0, 0, W, H, round ? W / 2 : 5), lod: 1, zone: null },
      { role: 'screen', d: round ? P.circle(W / 2, H / 2, (W - 12) / 2) : P.rect(6, 6, W - 12, H - 12, 1.5), lod: 1, zone: null },
    ],
    leds: [], zones: [], screen: { lcd: l.id, rect_mm: [6, 6, W - 12, H - 12], round }, driverLeds: 0,
  };
}


/**
 * A drawing's LEDs flattened for a frame loop: positions and sizes (mm), the
 * shape of each (0 dot, 1 rect, 2 key), the copies (LED, x, y), and the usual
 * distance between neighbours.
 * @param {{ leds: { x: number, y: number, w: number, h: number, shape?: string, copies?: number[][] }[], size_mm: number[] }} dr
 */
export function ledGeometry(dr) {
  const L = dr.leds;
  const n = L.length;
  const lx = new Float32Array(n), ly = new Float32Array(n), lw = new Float32Array(n), lh = new Float32Array(n);
  const shape = new Uint8Array(n);
  /** @type {number[]} */
  const copies = [];
  const xy = new Float32Array(n * 2);
  for (let i = 0; i < n; i++) {
    const l = L[i];
    lx[i] = l.x; ly[i] = l.y; lw[i] = l.w; lh[i] = l.h;
    shape[i] = l.shape === 'rect' ? 1 : l.shape === 'key' ? 2 : 0;
    for (const c of l.copies || []) copies.push(i, c[0], c[1]);
    xy[2 * i] = l.x;
    xy[2 * i + 1] = l.y;
  }
  return { n, lx, ly, lw, lh, shape, copies, pitchMm: medianPitch(xy, Math.max(...dr.size_mm) / 10) };
}

/**
 * The LED nearest to the point (x, y) of a drawing (mm), no farther than
 * `reach` mm, or -1: the one under the pointer on the LED layout tab.
 * @param {ArrayLike<number>} lx @param {ArrayLike<number>} ly  the LEDs' centres (mm)
 * @param {number} n @param {number} x @param {number} y @param {number} reach
 */
export function nearestLed(lx, ly, n, x, y, reach) {
  let best = -1, bd = reach * reach;
  for (let i = 0; i < n; i++) {
    const dx = lx[i] - x, dy = ly[i] - y;
    const dd = dx * dx + dy * dy;
    if (dd <= bd) { bd = dd; best = i; }
  }
  return best;
}

/**
 * The LEDs of zone `zi` of a drawing, from and up to (not with) `to`, cut to
 * its LEDs; null for a zone it hasn't or one without LEDs.
 * @param {{ zones?: { start?: unknown, count?: unknown }[], leds?: unknown[] } | null | undefined} dr
 * @param {number | null | undefined} zi
 * @returns {[number, number] | null}
 */
export function zoneLeds(dr, zi) {
  const z = zi == null ? null : dr?.zones?.[zi];
  if (!z) return null;
  const n = Array.isArray(dr?.leds) ? dr.leds.length : Infinity;
  const from = clamp(num(z.start), 0, n), to = clamp(from + num(z.count), from, n);
  return to > from ? [from, to] : null;
}
