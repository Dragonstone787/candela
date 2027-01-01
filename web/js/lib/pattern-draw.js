// @ts-check
// Patterns the user draws, drawn as the service draws them
// (crates/candela-core/src/animation/pattern.rs): js/lib/animation.js draws a track of
// the motion `pattern` with these. The frames are read once into small numbers, kept for
// as long as the same pattern object is drawn; how often a pattern flashes and which
// part of the picture a light of a small device stands for are worked out once too.
//
// Numbers go through 32 bits step by step where a cell is chosen, as the service counts
// them, so that a light just on the border of two cells takes the same one.

/**
 * @typedef {{ frames: string[][], order?: 'round'|'back', fade?: number, move?: string, repeat?: boolean }} Pattern
 * @typedef {{ w: number, h: number, n: number, cells: Uint8Array, drawable: boolean }} Frames
 * @typedef {{ a: number, b: number, k: number, shift: [number, number], turn: [number, number] | null, scale: number, strength: number }} Moment
 * @typedef {{ angle: number, size: number, softness: number, origin: [number, number] }} Shape
 * @typedef {[number, number, number]} Rgb
 */

const f = Math.fround;
const TAU = f(Math.PI * 2);

/** The bounds of a pattern, as the service checks them. */
export const PATTERN_LIMITS = { frames: 32, columns: 48, rows: 24, cells: 12288 };

const clamp = (/** @type {number} */ v, /** @type {number} */ lo, /** @type {number} */ hi) => Math.min(Math.max(v, lo), hi);
/** Rust's `rem_euclid` of 32-bit floats. @param {number} a @param {number} b */
const remEuclid = (a, b) => { const r = f(a % b); return r < 0 ? f(r + Math.abs(b)) : r; };
const byte = (/** @type {number} */ v) => (v >= 255 ? 255 : v > 0 ? Math.round(v) : 0);

/** A cell's number from its letter: `.` nothing, `1` to `8` a colour; -1 for anything else. @param {string} ch */
export const cellOf = (ch) => (ch === '.' ? 0 : ch >= '1' && ch <= '8' && ch.length === 1 ? ch.charCodeAt(0) - 48 : -1);

/** @type {WeakMap<object, Frames>} */
const read = new WeakMap();
const NONE = /** @type {Frames} */ ({ w: 0, h: 0, n: 0, cells: new Uint8Array(0), drawable: false });

/** A pattern's frames as numbers, read once for the same pattern. @param {Pattern | null | undefined} pattern @returns {Frames} */
export function readFrames(pattern) {
  if (!pattern || typeof pattern !== 'object') return NONE;
  let got = read.get(pattern);
  if (got) return got;
  const frames = Array.isArray(pattern.frames) ? pattern.frames : [];
  const first = Array.isArray(frames[0]) ? frames[0] : [];
  const h = first.length, w = typeof first[0] === 'string' ? [...first[0]].length : 0;
  const n = frames.length;
  const fits = n >= 1 && n <= PATTERN_LIMITS.frames && w >= 1 && w <= PATTERN_LIMITS.columns && h >= 1 && h <= PATTERN_LIMITS.rows
    && w * h * n <= PATTERN_LIMITS.cells;
  const cells = new Uint8Array(fits ? w * h * n : 0);
  if (fits) {
    frames.forEach((frame, fi) => {
      (Array.isArray(frame) ? frame : []).slice(0, h).forEach((row, r) => {
        [...String(row)].slice(0, w).forEach((ch, c) => { cells[(fi * h + r) * w + c] = Math.max(0, cellOf(ch)); });
      });
    });
  }
  got = { w: fits ? w : 0, h: fits ? h : 0, n, cells, drawable: fits };
  read.set(pattern, got);
  return got;
}

/** Whether a movement begins anew with each run (a picture that grows starts from nothing). @param {unknown} move */
export const startsAgain = (move) => move === 'grow' || move === 'shrink';

/** Whether a pattern never changes: one frame that doesn't move. @param {Pattern | null | undefined} pattern */
export const isStill = (pattern) => (Array.isArray(pattern?.frames) ? pattern.frames.length : 0) <= 1 && (pattern?.move ?? 'none') === 'none';

const fadeOf = (/** @type {Pattern} */ p) => { const v = f(Number(p.fade ?? 0)); return Number.isFinite(v) ? clamp(v, 0, 1) : 0; };

/**
 * Where a pattern is `runs` runs after it began (a run shows all frames once).
 * @param {Frames} fr @param {Pattern} p @param {number} runs @param {Shape} shape @returns {Moment}
 */
export function patternMoment(fr, p, runs, shape) {
  const n = Math.max(1, fr.n);
  const w = fr.w, h = fr.h;
  const step = f(runs * n);
  const at = Math.floor(step);
  const within = f(step - at);
  let a, b;
  if (p.order === 'back' && n > 1) {
    const m = 2 * n - 2;
    const j = remEuclid(at, m) % m;
    const back = (/** @type {number} */ i) => (i < n ? i : m - i);
    a = back(j); b = back((j + 1) % m);
  } else {
    const j = remEuclid(at, n) % n;
    a = j; b = (j + 1) % n;
  }
  const fade = fadeOf(p);
  const k = fade <= 0 ? 0 : clamp(f(f(within - f(1 - fade)) / fade), 0, 1);
  const pr = remEuclid(f(runs), 1);
  const wave = f(Math.sin(f(TAU * pr)));
  /** @type {Moment} */
  const mo = { a, b, k, shift: [0, 0], turn: null, scale: 1, strength: 1 };
  const snap = (/** @type {number} */ v) => (Math.abs(v) < 1e-6 ? 0 : v);
  const rad = f(shape.angle * f(Math.PI / 180));
  const sin = snap(f(Math.sin(rad))), cos = snap(f(Math.cos(rad)));
  const along = f(f(w * Math.abs(cos)) + f(h * Math.abs(sin)));
  switch (p.move) {
    case 'slide':
      if (p.repeat) {
        const by = f(runs * along);
        mo.shift = [remEuclid(f(by * cos), w), remEuclid(f(by * sin), h)];
      } else {
        const [lo, hi] = windowOf(fr, shape);
        const over = (/** @type {number} */ x0, /** @type {number} */ x1, /** @type {number} */ y0, /** @type {number} */ y1) => {
          const v = [f(f(x0 * cos) + f(y0 * sin)), f(f(x1 * cos) + f(y0 * sin)), f(f(x0 * cos) + f(y1 * sin)), f(f(x1 * cos) + f(y1 * sin))];
          return [Math.min(...v), Math.max(...v)];
        };
        const [seen0, seen1] = over(lo[0], hi[0], lo[1], hi[1]);
        const [pic0, pic1] = over(0, w, 0, h);
        const from = f(seen0 - pic1);
        const by = f(from + f(f(f(seen1 - pic0) - from) * pr));
        mo.shift = [f(by * cos), f(by * sin)];
      }
      break;
    case 'sway': {
      const by = f(f(along / 8) * wave);
      mo.shift = [f(by * cos), f(by * sin)];
      break;
    }
    case 'turn': { const r = f(TAU * pr); mo.turn = [f(Math.sin(r)), f(Math.cos(r))]; break; }
    case 'grow': mo.scale = pr; break;
    case 'shrink': mo.scale = f(1 - pr); break;
    case 'beat': mo.scale = f(1 + f(f(0.15) * wave)); break;
    case 'breathe': {
      const kk = f(0.5 - f(0.5 * f(Math.cos(f(TAU * pr)))));
      mo.strength = f(f(kk * kk) * f(3 - f(2 * kk)));
      break;
    }
    default: break;
  }
  return mo;
}

/** What of the pattern's cells shows over the track's picture when it rests. @param {Frames} fr @param {Shape} shape */
function windowOf(fr, shape) {
  const at = (/** @type {number} */ v, /** @type {number} */ o, /** @type {number} */ n) => f(f(f(f(v - o) / shape.size) + o) * n);
  const [ox, oy] = shape.origin;
  return [[at(0, ox, fr.w), at(0, oy, fr.h)], [at(1, ox, fr.w), at(1, oy, fr.h)]];
}

/** A point of the track's picture (0 to 1) in the pattern's cells, as it rests. @param {Frames} fr @param {Shape} shape @param {number} x @param {number} y */
function cellsAt(fr, shape, x, y) {
  const [ox, oy] = shape.origin;
  return [f(f(f(f(x - ox) / shape.size) + ox) * fr.w), f(f(f(f(y - oy) / shape.size) + oy) * fr.h)];
}

/**
 * Frame `fi` at `q`, `r` (in cells), hard or mixed toward the neighbours' middles; the
 * colour comes times its cover, as [r, g, b, cover].
 * @param {Frames} fr @param {boolean} repeat @param {number} fi @param {Rgb[]} colors @param {number} softness @param {number} q @param {number} r
 */
function sample(fr, repeat, fi, colors, softness, q, r) {
  const c0 = Math.floor(q), r0 = Math.floor(r);
  const out = [0, 0, 0, 0];
  const one = (/** @type {number} */ c, /** @type {number} */ rr, /** @type {number} */ k) => {
    if (repeat) { c = remEuclid(c, fr.w); rr = remEuclid(rr, fr.h); }
    if (!(c >= 0 && c < fr.w && rr >= 0 && rr < fr.h)) return;
    const v = fr.cells[(fi * fr.h + Math.min(rr, fr.h - 1)) * fr.w + Math.min(c, fr.w - 1)];
    if (!v) return;
    const rgb = colors[Math.min(v - 1, colors.length - 1)] || [0, 0, 0];
    out[0] += rgb[0] * k; out[1] += rgb[1] * k; out[2] += rgb[2] * k; out[3] += k;
  };
  if (softness <= 0) { one(c0, r0, 1); return out; }
  const near = (/** @type {number} */ v, /** @type {number} */ at) => {
    const off = f(f(v - at) - 0.5);
    const w = clamp(f(f(f(Math.abs(off) - 0.5) + f(softness / 2)) / softness), 0, 0.5);
    return [off < 0 ? at - 1 : at + 1, w];
  };
  const [c1, wc] = near(q, c0), [r1, wr] = near(r, r0);
  for (const [c, rr, k] of [[c0, r0, f(f(1 - wc) * f(1 - wr))], [c1, r0, f(wc * f(1 - wr))], [c0, r1, f(f(1 - wc) * wr)], [c1, r1, f(wc * wr)]]) {
    if (k > 0) one(c, rr, k);
  }
  return out;
}

/**
 * The colour times its cover and the cover at a place given in the pattern's cells as
 * it rests, at moment `mo`: [r, g, b, cover].
 * @param {Frames} fr @param {Pattern} p @param {Moment} mo @param {Rgb[]} colors @param {Shape} shape @param {number} q0 @param {number} r0
 */
function atCells(fr, p, mo, colors, shape, q0, r0) {
  if (!fr.drawable || mo.strength <= 0 || mo.scale < 1e-3) return [0, 0, 0, 0];
  const cq = f(shape.origin[0] * fr.w), cr = f(shape.origin[1] * fr.h);
  let q = f(q0 - mo.shift[0]), r = f(r0 - mo.shift[1]);
  if (mo.turn) {
    const [sin, cos] = mo.turn;
    const dq = f(q - cq), dr = f(r - cr);
    q = f(f(cq + f(dq * cos)) + f(dr * sin));
    r = f(f(cr - f(dq * sin)) + f(dr * cos));
  }
  if (mo.scale !== 1) { q = f(cq + f(f(q - cq) / mo.scale)); r = f(cr + f(f(r - cr) / mo.scale)); }
  const soft = shape.softness;
  const out = sample(fr, !!p.repeat, mo.a, colors, soft, q, r);
  if (mo.k > 0) {
    const two = sample(fr, !!p.repeat, mo.b, colors, soft, q, r);
    for (let i = 0; i < 4; i++) out[i] = out[i] * (1 - mo.k) + two[i] * mo.k;
  }
  if (mo.strength !== 1) for (let i = 0; i < 4; i++) out[i] *= mo.strength;
  return out;
}

/** A colour times its cover back to the colour. @param {number[]} v @returns {[Rgb, number]} */
function unmix(v) {
  const cover = v[3];
  if (!(cover > 0)) return [[0, 0, 0], 0];
  return [[byte(clamp(v[0] / cover, 0, 255)), byte(clamp(v[1] / cover, 0, 255)), byte(clamp(v[2] / cover, 0, 255))], Math.min(cover, 1)];
}

/**
 * The colour and cover at a point of the track's picture (0 to 1 each way).
 * @param {Frames} fr @param {Pattern} p @param {Moment} mo @param {Rgb[]} colors @param {Shape} shape @param {number} x @param {number} y
 * @returns {[Rgb, number]}
 */
export function patternAt(fr, p, mo, colors, shape, x, y) {
  const [q, r] = cellsAt(fr, shape, x, y);
  return unmix(atCells(fr, p, mo, colors, shape, q, r));
}

/**
 * What a light standing for several points shows: their lit cells mixed, the cover of the fullest.
 * @param {Frames} fr @param {Pattern} p @param {Moment} mo @param {Rgb[]} colors @param {Shape} shape
 * @param {Float32Array} points @param {number} from @param {number} to  The points' x and y, pairs from..to.
 * @returns {[Rgb, number]}
 */
export function patternOver(fr, p, mo, colors, shape, points, from, to) {
  let s0 = 0, s1 = 0, s2 = 0, weight = 0, most = 0;
  for (let i = from; i < to; i++) {
    const [q, r] = cellsAt(fr, shape, points[2 * i], points[2 * i + 1]);
    const v = atCells(fr, p, mo, colors, shape, q, r);
    s0 += v[0]; s1 += v[1]; s2 += v[2]; weight += v[3]; most = Math.max(most, v[3]);
  }
  if (!(weight > 0)) return [[0, 0, 0], 0];
  return [[byte(clamp(s0 / weight, 0, 255)), byte(clamp(s1 / weight, 0, 255)), byte(clamp(s2 / weight, 0, 255))], Math.min(most, 1)];
}

/** Light as the eye takes it, 0 to 1. @param {Rgb} c */
function luminance(c) {
  const lin = (/** @type {number} */ v) => { const x = v / 255; return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4; };
  return 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
}

/**
 * How often at least a quarter of the pattern's cells go from dark to bright (a tenth
 * of full luminance or more) in one run: each time, a run lasts another 334 ms.
 * @param {Frames} fr @param {Pattern} p @param {Rgb[]} colors @param {Shape} shape
 */
export function patternFlashes(fr, p, colors, shape) {
  if (!fr.drawable || isStill(p)) return 0;
  const { w, h, n } = fr;
  const travel = p.move === 'slide' ? 2 * (w + h) : p.move === 'turn' ? f(f(TAU * f(Math.sqrt(f(w * w + h * h)))) / 2) : p.move === 'sway' ? (w + h) / 4 : 0;
  const steps = Math.floor(clamp(Math.max(4 * n, f(2 * travel)), 32, 256));
  const cells = w * h;
  /** @type {Uint8Array[]} */
  const lit = [];
  for (let j = 0; j < steps; j++) {
    const mo = patternMoment(fr, p, f(j / steps), shape);
    const row = new Uint8Array(cells);
    for (let i = 0; i < cells; i++) {
      const [rgb, cover] = unmix(atCells(fr, p, mo, colors, shape, (i % w) + 0.5, Math.floor(i / w) + 0.5));
      row[i] = luminance(rgb) * Math.min(cover, 1) >= 0.1 ? 1 : 0;
    }
    lit.push(row);
  }
  const window = 1 + Math.ceil(f(f(fadeOf(p) * steps) / n));
  const rose = lit.map((row, j) => row.map((v, i) => (v && !lit[(j + steps - 1) % steps][i] ? 1 : 0)));
  const flash = lit.map((_, j) => {
    let up = 0;
    for (let i = 0; i < cells; i++) {
      for (let b = 0; b < Math.min(window, steps); b++) if (rose[(j + steps - b) % steps][i]) { up++; break; }
    }
    return up * 4 >= cells;
  });
  const begins = flash.filter((v, j) => v && !flash[(j + steps - 1) % steps]).length;
  return begins === 0 && flash[0] ? Math.floor(steps / window) : begins;
}

/** Lights of a device at most this many, in no line, each stand for a share. */
const FEW = 4;

/**
 * What the lights of devices without keys stand for in a pattern: for each light, a
 * range of points of the track's picture (none: its own place). A line of lights shows
 * along it what each column has, four lights or fewer each their share, a ring its places.
 * @param {Frames} fr @param {Shape} shape @param {{ device: string, x: number, y: number, few: boolean }[]} lights
 * @returns {{ of: Int32Array, points: Float32Array } | null}
 */
export function sharesOf(fr, shape, lights) {
  if (!lights.some((l) => l.few)) return null;
  const grid = (/** @type {number} */ n, /** @type {number} */ most) => clamp(Math.ceil(f(Math.max(n, 1) / shape.size)), 1, most);
  const gw = grid(fr.w, 2 * PATTERN_LIMITS.columns), gh = grid(fr.h, 2 * PATTERN_LIMITS.rows);
  const at = (/** @type {number} */ i, /** @type {number} */ n) => f(f(i + 0.5) / n);
  const of = new Int32Array(lights.length * 2);
  /** @type {number[]} */
  const points = [];
  const devices = [...new Set(lights.filter((l) => l.few).map((l) => l.device))];
  for (const d of devices) {
    const members = lights.map((l, i) => i).filter((i) => lights[i].device === d && lights[i].few);
    const line = members.every((i) => lights[i].x === lights[i].y);
    if (!line && members.length > FEW) continue;
    members.forEach((i, k) => {
      const start = points.length / 2;
      if (line) {
        const x = lights[i].x;
        let lo = 0, hi = 1;
        for (const j of members) {
          const o = lights[j].x;
          if (o < x || (o === x && j < i)) lo = Math.max(lo, f(f(o + x) / 2));
          else if (o > x || (o === x && j > i)) hi = Math.min(hi, f(f(o + x) / 2));
        }
        const columns = [];
        for (let c = 0; c < gw; c++) { const v = at(c, gw); if (lo <= v && v < hi) columns.push(c); }
        if (!columns.length) columns.push(Math.min(Math.floor(f(x * gw)), gw - 1));
        for (const c of columns) for (let r = 0; r < gh; r++) points.push(at(c, gw), at(r, gh));
      } else {
        const { x, y } = lights[i];
        const away = (/** @type {number} */ lx, /** @type {number} */ ly, /** @type {number} */ px, /** @type {number} */ py) => {
          const dx = f(lx - px), dy = f(ly - py);
          return f(f(dx * dx) + f(dy * dy));
        };
        for (let r = 0; r < gh; r++) {
          for (let c = 0; c < gw; c++) {
            const px = at(c, gw), py = at(r, gh);
            const mine = away(x, y, px, py);
            const nearest = members.every((j, kk) => { const o = away(lights[j].x, lights[j].y, px, py); return mine < o || (mine === o && k <= kk); });
            if (nearest) points.push(px, py);
          }
        }
        if (points.length / 2 === start) points.push(x, y);
      }
      of[2 * i] = start; of[2 * i + 1] = points.length / 2;
    });
  }
  return { of, points: Float32Array.from(points) };
}
