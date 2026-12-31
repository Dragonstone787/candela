// @ts-check
// STAND-IN until the engine's own drawing is merged (contract section 8): the same
// call, `drawAnimation(animation, cells, ms, { held })`, with a smaller set of
// motions, so the editor and the demo have something to show meanwhile. It is
// replaced as a whole by the engine's file; nothing else should import from it
// but js/lib/anim-cells.js and the demo.

/**
 * A light to draw: where it is in its device (`x`, `y`, 0..1) and on the canvas
 * (`cx`, `cy`), which device and kind, its LED index and the key it is, if any.
 * @typedef {{ x: number, y: number, cx?: number, cy?: number, device?: string, kind?: string, led?: number, key?: string | null, keys?: boolean }} Cell
 */

const TAU = Math.PI * 2;
const clamp01 = (/** @type {number} */ v) => (v < 0 ? 0 : v > 1 ? 1 : v);
const num = (/** @type {unknown} */ v, /** @type {number} */ d) => (typeof v === 'number' && Number.isFinite(v) ? v : d);
const smooth = (/** @type {number} */ x) => { const c = clamp01(x); return c * c * (3 - 2 * c); };
const fract = (/** @type {number} */ v) => v - Math.floor(v);
/** A number from 0 to 1 that stays the same for the same inputs. @param {number} a @param {number} [b] */
const hash = (a, b = 0) => fract(Math.sin(a * 127.1 + b * 311.7) * 43758.5453);

/** The motions it knows, with the fields each uses (as `GET /api/effects` lists them). */
export const MOTIONS = [
  ['still', 'fill', [], 1, 0.3, 0.5, 1, true],
  ['gradient', 'fill', ['angle', 'softness'], 2, 0.3, 1, 1, true],
  ['rainbow', 'fill', ['angle', 'size'], 0, 1, 1, 3, true],
  ['breathe', 'fill', [], 1, 0.3, 0.5, 2.4, true],
  ['glow', 'fill', [], 2, 0.3, 0.5, 2, true],
  ['cycle', 'fill', [], 3, 0.3, 1, 3, true],
  ['fade_to', 'fill', [], 2, 0.3, 1, 1, false],
  ['wave', 'move', ['angle', 'size', 'softness'], 2, 0.4, 0.6, 1.2, true],
  ['chase', 'move', ['angle', 'size', 'softness'], 1, 0.15, 0.6, 1, true],
  ['scanner', 'move', ['angle', 'size', 'softness'], 1, 0.12, 0.5, 1.6, true],
  ['stripes', 'move', ['angle', 'size', 'softness'], 2, 0.25, 0.2, 2, true],
  ['wipe', 'move', ['angle', 'softness'], 1, 0.3, 0.1, 0.8, false],
  ['drain', 'move', ['angle', 'softness'], 1, 0.3, 0.1, 0.8, false],
  ['spin', 'move', ['origin', 'size', 'softness'], 1, 0.2, 0.5, 1.5, true],
  ['wheel', 'move', ['origin', 'softness'], 2, 0.3, 0.3, 2, true],
  ['slash', 'move', ['angle', 'size', 'softness'], 1, 0.15, 0.4, 0.5, false],
  ['flash', 'burst', [], 1, 0.3, 0.5, 0.45, false],
  ['blink', 'burst', [], 1, 0.3, 0, 0.5, true],
  ['heartbeat', 'burst', [], 2, 0.3, 0.5, 1.2, true],
  ['alarm', 'burst', [], 2, 0.3, 0.2, 0.67, true],
  ['ring', 'burst', ['origin', 'size', 'softness'], 1, 0.15, 0.5, 0.9, false],
  ['ring_in', 'burst', ['origin', 'size', 'softness'], 1, 0.15, 0.5, 0.9, false],
  ['pulse', 'burst', ['origin', 'softness'], 1, 0.3, 0.4, 0.8, false],
  ['burst', 'burst', ['origin'], 2, 0.3, 0.5, 1, false],
  ['lightning', 'burst', ['size'], 2, 0.1, 0.2, 0.8, false],
  ['flames', 'nature', ['size'], 3, 0.5, 0.5, 2, true],
  ['fall', 'nature', ['angle', 'size'], 2, 0.15, 0.5, 1.5, true],
  ['snow', 'nature', ['size'], 2, 0.1, 0.5, 3, true],
  ['water', 'nature', ['size', 'angle'], 3, 0.5, 0.8, 4, true],
  ['aurora', 'nature', ['size'], 3, 0.6, 1, 6, true],
  ['sparkle', 'nature', ['size'], 3, 0.1, 0.5, 1.5, true],
  ['confetti', 'nature', ['size'], 4, 0.1, 0.3, 1.5, true],
  ['matrix', 'nature', ['size'], 2, 0.1, 0.5, 2, true],
  ['noise', 'nature', [], 2, 0.1, 0.5, 1, true],
  ['border', 'shape', ['size'], 1, 0.15, 0.3, 1, true],
  ['beam', 'shape', ['origin', 'size', 'softness'], 1, 0.3, 0.6, 1, true],
  ['checker', 'shape', ['size'], 2, 0.2, 0, 1, true],
].map(([id, group, uses, colors, size, softness, seconds, goesOn]) => ({
  id: /** @type {string} */ (id), group: /** @type {string} */ (group), uses: /** @type {string[]} */ (uses),
  colors: /** @type {number} */ (colors), size: /** @type {number} */ (size), softness: /** @type {number} */ (softness),
  seconds: /** @type {number} */ (seconds), goes_on: /** @type {boolean} */ (goesOn),
}));

const BY_ID = new Map(MOTIONS.map((m) => [m.id, m]));
const FLASHING = new Set(['blink', 'alarm', 'heartbeat', 'flash', 'lightning']);

/** `#rrggbb` as 0..1 values. @param {unknown} hex @returns {[number, number, number]} */
function rgb(hex) {
  const s = typeof hex === 'string' ? hex.trim() : '';
  const m = /^#?([0-9a-f]{6})/i.exec(s);
  if (!m) return [1, 1, 1];
  const n = parseInt(m[1], 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

/** A place along a list of colours, 0..1, going round when `round`. @param {[number, number, number][]} cs @param {number} at @param {boolean} [round] */
function along(cs, at, round = false) {
  if (cs.length === 1) return cs[0];
  const n = round ? cs.length : cs.length - 1;
  const x = round ? fract(at) * n : clamp01(at) * n;
  const i = Math.min(Math.floor(x), n - 1), k = x - i;
  const a = cs[i % cs.length], b = cs[(i + 1) % cs.length];
  return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
}

/** HSV with full saturation and value. @param {number} h */
function hue(h) {
  const x = fract(h) * 6, c = (/** @type {number} */ n) => clamp01(Math.abs(fract((x + n) / 6) * 6 - 3) - 1);
  return /** @type {[number, number, number]} */ ([c(0), c(4), c(2)]);
}

/** How far a cell is along a direction, 0..1. @param {number} degrees */
function lineOf(degrees) {
  const a = (degrees * Math.PI) / 180, c = Math.cos(a), s = Math.sin(a);
  const corners = [0, c, s, c + s], lo = Math.min(...corners), span = Math.max(1e-6, Math.max(...corners) - lo);
  return (/** @type {number} */ x, /** @type {number} */ y) => (x * c + y * s - lo) / span;
}

/** A soft band of `width` round `centre`. @param {number} d @param {number} width @param {number} soft */
const band = (d, width, soft) => {
  const w = Math.max(0.005, width / 2), edge = Math.max(0.001, w * soft);
  return 1 - smooth((Math.abs(d) - (w - edge)) / edge);
};

/**
 * What one motion draws: for a cell (its place in the picture, `x`, `y`), the colour
 * and how much it covers, at `u` (0..1 of its run) and `s` (seconds into the track).
 * @type {Record<string, (o: any) => (x: number, y: number, i: number) => [number, number, number, number]>}
 */
const DRAW = {
  still: ({ cs }) => () => [...cs[0], 1],
  gradient: ({ cs, line, soft }) => (x, y) => { const p = line(x, y); return [...along(cs, soft >= 1 ? p : Math.round(p * (cs.length - 1) + (p - 0.5) * (1 - soft)) / Math.max(1, cs.length - 1)), 1]; },
  rainbow: ({ u, line, size }) => (x, y) => [...hue(line(x, y) * size - u), 1],
  breathe: ({ cs, u }) => () => [...cs[0], 0.15 + 0.85 * (0.5 - 0.5 * Math.cos(TAU * u))],
  glow: ({ cs, u }) => () => [...along(cs, 0.5 - 0.5 * Math.cos(TAU * u)), 1],
  cycle: ({ cs, u }) => () => [...along(cs, u, true), 1],
  fade_to: ({ cs, u }) => () => [...along(cs, smooth(u)), 1],
  wave: ({ cs, u, line, size, soft }) => (x, y) => { const p = fract(line(x, y) / Math.max(0.05, size) - u); return [...along(cs, soft > 0.5 ? 0.5 - 0.5 * Math.cos(TAU * p) : p, false), 1]; },
  chase: ({ cs, u, line, size, soft }) => (x, y) => { const d = fract(u * (1 + size) - line(x, y)) ; const tail = d < size ? 1 - d / size : 0; return [...cs[0], tail > 0 ? Math.pow(tail, 1 + soft * 2) : 0]; },
  scanner: ({ cs, u, line, size, soft }) => (x, y) => { const c = 0.5 - 0.5 * Math.cos(TAU * u); return [...cs[0], band(line(x, y) - c, size, soft)]; },
  stripes: ({ cs, u, line, size, soft }) => (x, y) => { const p = fract(line(x, y) / Math.max(0.04, size) - u); const k = Math.floor(p * cs.length); const e = soft * 0.5 * (1 - Math.abs(fract(p * cs.length) - 0.5) * 2); return [...cs[(k + (e > 0.25 ? 1 : 0)) % cs.length], 1]; },
  wipe: ({ cs, u, line, soft }) => (x, y) => [...cs[0], smooth((u * (1 + soft) - line(x, y)) / Math.max(0.01, soft) + 0.001)],
  drain: ({ cs, u, line, soft }) => (x, y) => [...cs[0], 1 - smooth((u * (1 + soft) - line(x, y)) / Math.max(0.01, soft) + 0.001)],
  spin: ({ cs, u, origin, size, soft }) => (x, y) => { const a = fract(Math.atan2(y - origin[1], x - origin[0]) / TAU - u); return [...cs[0], band(Math.min(a, 1 - a), size, soft)]; },
  wheel: ({ cs, u, origin, soft }) => (x, y) => { const a = fract(Math.atan2(y - origin[1], x - origin[0]) / TAU - u); return [...along(cs, soft > 0.5 ? 0.5 - 0.5 * Math.cos(TAU * a) : a, soft <= 0.5), 1]; },
  slash: ({ cs, u, line, size, soft }) => (x, y) => [...cs[0], band(line(x, y) - (u * 1.4 - 0.2), size, soft) * (1 - u)],
  flash: ({ cs, u }) => () => [...cs[0], u < 0.15 ? smooth(u / 0.15) : (1 - (u - 0.15) / 0.85) ** 2],
  blink: ({ cs, u }) => () => [...cs[0], u < 0.5 ? 1 : 0],
  heartbeat: ({ cs, u }) => () => { const beat = (/** @type {number} */ c) => Math.exp(-(((u - c) / 0.05) ** 2)); return [...along(cs, beat(0.3) > 0.5 ? 0 : 1), Math.max(beat(0.15), 0.7 * beat(0.32))]; },
  alarm: ({ cs, u }) => () => [...(u < 0.5 ? cs[0] : cs[cs.length - 1]), 1],
  ring: ({ cs, u, origin, size, soft }) => (x, y) => [...cs[0], band(Math.hypot(x - origin[0], y - origin[1]) - u * 1.2, size, soft) * (1 - u * 0.6)],
  ring_in: ({ cs, u, origin, size, soft }) => (x, y) => [...cs[0], band(Math.hypot(x - origin[0], y - origin[1]) - (1 - u) * 1.2, size, soft)],
  pulse: ({ cs, u, origin, soft }) => (x, y) => { const r = Math.hypot(x - origin[0], y - origin[1]) / 0.8, grow = Math.sin(Math.PI * u); return [...cs[0], 1 - smooth((r - grow) / Math.max(0.02, soft * 0.5) + 0.5)]; },
  burst: ({ cs, u, origin }) => (x, y) => { const r = Math.hypot(x - origin[0], y - origin[1]); const hot = clamp01(1 - u * 2.5 - r); return [...along([[1, 1, 1], ...cs], 1 - hot), clamp01(1 - u - r * 0.6)]; },
  lightning: ({ cs, u, size }) => (x, y, i) => { const bolt = Math.abs(x - (0.5 + 0.25 * Math.sin(y * 9 + Math.floor(u * 3)))) < size; const all = u > 0.55 && u < 0.7; return [...(all ? cs[cs.length - 1] : cs[0]), all ? 0.8 : bolt && u < 0.5 ? 1 - hash(i, Math.floor(u * 6)) * 0.3 : 0]; },
  flames: ({ cs, s, size }) => (x, y, i) => { const h = (1 - y) * (0.6 + 0.4 * Math.sin(s * 3.1 + x * 11 + hash(i) * 3)) / Math.max(0.2, size * 2); return [...along(cs, clamp01(1 - h)), clamp01(h * 1.6)]; },
  fall: ({ cs, s, size }) => (x, y, i) => { const col = Math.floor(x * 24); const p = fract(y - s * (0.6 + hash(col) * 0.6) - hash(col, 3)); return [...cs[col % cs.length], p < size * 2 ? 1 - p / (size * 2) : 0]; },
  snow: ({ cs, s, size }) => (x, y, i) => { const col = Math.floor(x * 30); const p = fract(y - s * 0.25 * (0.5 + hash(col)) - hash(col, 7)); return [...cs[col % cs.length], p < size ? 1 - p / size : 0]; },
  water: ({ cs, s, size, line }) => (x, y) => { const v = 0.5 + 0.25 * Math.sin(line(x, y) * 9 / Math.max(0.2, size) + s * 1.3) + 0.25 * Math.sin(x * 7 - y * 5 - s * 0.9); return [...along(cs, v), 1]; },
  aurora: ({ cs, s, size }) => (x, y) => { const v = 0.5 + 0.5 * Math.sin(x * 5 / Math.max(0.2, size) + s * 0.5 + Math.sin(y * 3 + s * 0.3)); return [...along(cs, v), clamp01(0.35 + 0.65 * Math.sin(Math.PI * clamp01(1 - y + 0.2 * Math.sin(x * 4 + s))))]; },
  sparkle: ({ cs, s }) => (_x, _y, i) => { const p = fract(s * (0.4 + hash(i) * 0.5) + hash(i, 1)); return [...cs[Math.floor(hash(i, 2) * cs.length) % cs.length], p < 0.25 ? Math.sin((p / 0.25) * Math.PI) : 0]; },
  confetti: ({ cs, s }) => (_x, _y, i) => { const n = Math.floor(s * 2 + hash(i) * 4); const p = fract(s * 2 + hash(i) * 4); return [...cs[Math.floor(hash(i, n) * cs.length) % cs.length], hash(i, n + 9) > 0.7 ? 1 - p : 0]; },
  matrix: ({ cs, s, size }) => (x, y) => { const col = Math.floor(x * 22); const head = fract(s * (0.4 + hash(col) * 0.5) + hash(col, 5)); const d = head - y; return [...(d >= 0 && d < 0.04 ? cs[cs.length - 1] : cs[0]), d >= 0 && d < size * 3 ? 1 - d / (size * 3) : 0]; },
  noise: ({ cs, s }) => (_x, _y, i) => [...along(cs, hash(i, Math.floor(s * 12))), 1],
  border: ({ cs, size }) => (x, y) => { const d = Math.min(x, y, 1 - x, 1 - y); return [...cs[0], d < size * 0.5 ? 1 : 0]; },
  beam: ({ cs, origin, size, soft }) => (x, y) => [...cs[0], band(Math.hypot(x - origin[0], y - origin[1]), size * 2, soft)],
  checker: ({ cs, u, size }) => (x, y) => { const n = Math.max(1, Math.round(1 / Math.max(0.05, size))); const k = (Math.floor(x * n) + Math.floor(y * n) + Math.floor(u * 2)) % 2; return [...cs[k % cs.length], 1]; },
};

/** The default colours of a motion. */
const COLOURS = ['#ff3b1f', '#ffb020', '#2b7bff', '#1fd18a'];

/** @param {any} t  A track. @param {number} round  Its round's length in ms. */
function trackTimes(t, round) {
  const start = Math.max(0, num(t.start_ms, 0));
  const length = Math.max(1, num(t.length_ms, round - start));
  return { start, length };
}

/** Whether a cell is in an area (contract section 2). @param {Cell} c @param {any} area */
export function inArea(c, area) {
  if (!Array.isArray(area) || !area.length) return true;
  return area.some((part) => {
    if (!part || typeof part !== 'object') return false;
    if (Array.isArray(part.keys) && !(c.key && part.keys.includes(c.key))) return false;
    if (Array.isArray(part.kinds) && !part.kinds.includes(c.kind)) return false;
    if (Array.isArray(part.devices) && !part.devices.includes(c.device)) return false;
    if (Array.isArray(part.leds) && !part.leds.some((/** @type {number[]} */ [a, b]) => (c.led ?? -1) >= a && (c.led ?? -1) <= b)) return false;
    if (Array.isArray(part.box)) { const [l, t, r, b] = part.box; if (c.x < l || c.x > r || c.y < t || c.y > b) return false; }
    return true;
  });
}

/** How long one round lasts and rests, in ms. @param {any} a */
export const roundOf = (a) => Math.max(100, num(a?.duration_ms, 1200)) + Math.max(0, num(a?.pause_ms, 0));

/**
 * The colours of `cells` at `ms` into the animation: `[r, g, b, cover]`, colours
 * 0..255 and cover 0..1. `held` repeats it (with its pause) for ever; without it,
 * after one round nothing shows.
 * @param {any} animation @param {Cell[]} cells @param {number} ms @param {{ held?: boolean }} [o]
 * @returns {[number, number, number, number][]}
 */
export function drawAnimation(animation, cells, ms, { held = false } = {}) {
  const out = cells.map(() => /** @type {[number, number, number, number]} */ ([0, 0, 0, 0]));
  const dur = Math.max(100, num(animation?.duration_ms, 1200)), whole = roundOf(animation);
  if (!held && ms > dur) return out;
  const inRound = held ? ms % whole : ms;
  const roundNo = held ? Math.floor(ms / whole) : 0;
  const acc = cells.map(() => [0, 0, 0, 0]);
  for (const t of Array.isArray(animation?.tracks) ? animation.tracks : []) {
    const info = BY_ID.get(t?.motion);
    const draw = DRAW[t?.motion];
    if (!info || !draw || t.hidden) continue;
    const { start, length } = trackTimes(t, dur);
    if (inRound < start || inRound > start + length) continue;
    let runs = Math.min(50, Math.max(0.1, num(t.runs, 1)));
    if (FLASHING.has(info.id)) runs = Math.min(runs, length / 334);
    const local = inRound - start;
    // Motions that go on keep their clock across rounds; those that happen once start again.
    const p = (local / length) * runs + (info.goes_on && held ? roundNo * runs : 0);
    const u = info.goes_on ? fract(p) : (runs <= 1 ? p : fract(p));
    const fadeIn = num(t.fade_in_ms, 0), fadeOut = num(t.fade_out_ms, 0);
    const fade = Math.min(fadeIn > 0 ? clamp01(local / fadeIn) : 1, fadeOut > 0 ? clamp01((length - local) / fadeOut) : 1);
    const cs = (Array.isArray(t.colors) && t.colors.length ? t.colors : COLOURS.slice(0, Math.max(1, info.colors))).map(rgb);
    const o = {
      cs, u, s: (local / 1000) * (runs / Math.max(0.1, length / 1000 / info.seconds)) + roundNo * 0.37,
      line: lineOf(num(t.angle, 0)), size: Math.min(2, Math.max(0.02, num(t.size, info.size))),
      soft: clamp01(num(t.softness, info.softness)), origin: Array.isArray(t.origin) ? t.origin : [0.5, 0.5],
    };
    const at = draw(o);
    const alpha = clamp01(num(t.opacity, 1)) * fade;
    const fit = t.fit || 'device';
    /** @type {Map<string, number[]>} */
    const boxes = new Map();
    if (fit === 'area') {
      for (const c of cells) {
        if (!inArea(c, t.area)) continue;
        const k = c.device ?? '';
        const b = boxes.get(k) ?? [1, 1, 0, 0];
        boxes.set(k, [Math.min(b[0], c.x), Math.min(b[1], c.y), Math.max(b[2], c.x), Math.max(b[3], c.y)]);
      }
    }
    for (let i = 0; i < cells.length; i++) {
      const c = cells[i];
      if (!inArea(c, t.area)) continue;
      let x = c.x, y = c.y;
      if (fit === 'canvas') { x = c.cx ?? c.x; y = c.cy ?? c.y; } else if (fit === 'area') {
        const b = boxes.get(c.device ?? '');
        if (b) { x = b[2] > b[0] ? (c.x - b[0]) / (b[2] - b[0]) : 0.5; y = b[3] > b[1] ? (c.y - b[1]) / (b[3] - b[1]) : 0.5; }
      }
      // A device without keys shows a keyboard's shapes as a whole.
      if (fit !== 'canvas' && c.keys === false) { x = 0.5; y = 0.5; }
      const [r, g, b, cover] = at(x, y, i);
      const a = clamp01(cover) * alpha;
      if (a <= 0) continue;
      const d = acc[i];
      const mode = t.blend || 'normal';
      const mixed = mode === 'add' ? [d[0] + r, d[1] + g, d[2] + b]
        : mode === 'multiply' ? [d[0] * r, d[1] * g, d[2] * b]
          : mode === 'screen' ? [1 - (1 - d[0]) * (1 - r), 1 - (1 - d[1]) * (1 - g), 1 - (1 - d[2]) * (1 - b)]
            : [r, g, b];
      // Colours stay unmultiplied: what is under a half-covering track keeps its colour.
      const cover2 = d[3] + a * (1 - d[3]);
      for (let k = 0; k < 3; k++) d[k] = clamp01((d[k] * d[3] * (1 - a) + mixed[k] * a) / cover2);
      d[3] = cover2;
    }
  }
  for (let i = 0; i < cells.length; i++) {
    const d = acc[i];
    out[i] = [Math.round(d[0] * 255), Math.round(d[1] * 255), Math.round(d[2] * 255), d[3]];
  }
  return out;
}
