// Effect previews and thumbnails (small impressions of an effect from its
// settings). The effect picker that shows them is editors/effect-menu.js.

import { clamp, isObj, mod, TAU } from '../lib/util.js';
import { hexToRgb, normHex, paletteStops, PRESET_STOPS, sampleStops } from '../lib/color.js';
import { h, reducedMotion } from '../core.js';
import { frameIn } from '../kit/clock.js';

/* ─── Effect previews: small animated impressions, drawn only while shown ───
   These approximate what an effect looks like from its settings; the service
   renders the real thing. */

function hsvRgb(hh, s, v) {
  const i = Math.floor(mod(hh, 1) * 6), f = mod(hh, 1) * 6 - i;
  const p = v * (1 - s), q = v * (1 - f * s), t = v * (1 - (1 - f) * s);
  const [r, g, b] = [[v, t, p], [q, v, p], [p, v, t], [p, q, v], [t, p, v], [v, p, q]][i % 6];
  return [r * 255, g * 255, b * 255];
}

/** 64 colours along a palette, for quick lookups. */
function paletteLut(spec, fallback = 'rainbow') {
  const stops = paletteStops(spec) || PRESET_STOPS[fallback];
  const lut = new Uint8ClampedArray(64 * 3);
  for (let i = 0; i < 64; i++) {
    const [r, g, b] = hexToRgb(sampleStops(stops, i / 63));
    lut[3 * i] = r; lut[3 * i + 1] = g; lut[3 * i + 2] = b;
  }
  return lut;
}

/**
 * The palette lookup of an effect, how many bands its colours make, and whether
 * the palette comes round (its last colour is its first).
 */
function fxLut(effect) {
  const fallback = effect?.type === 'fire' ? 'fire' : effect?.type === 'watercolour' ? 'watercolour' : 'rainbow';
  const stops = paletteStops(effect?.palette) || PRESET_STOPS[fallback];
  const round = stops.length > 2 && normHex(stops[0][1]) === normHex(stops[stops.length - 1][1]);
  return { lut: paletteLut(effect?.palette, fallback), bands: Math.max(2, stops.length - (round ? 1 : 0)), round };
}

/** Flat colours with soft edges: `pos` cut into `n` bands per unit (the service's soft bands, without their easing). */
function fxBands(pos, n, soft) {
  if (soft >= 1) return pos;
  const xb = pos * n, base = Math.floor(xb), f = xb - base;
  return (base + (soft <= 0 ? 0 : clamp((f - (1 - soft)) / soft, 0, 1))) / n;
}

const fxNum = (v, d) => (typeof v === 'number' && Number.isFinite(v) ? v : d);
const fxRand = (i) => { const x = Math.sin(i * 127.1 + 311.7) * 43758.5453; return x - Math.floor(x); };

/** How far something that goes there and back (0 to 1 and back, a round every 2) is past `at`; `every`: how far apart several are. */
const fxPast = (way, at, every) => Math.min(mod(way - at, every), mod(way + at, every));

/** Fills `out` (RGB per cell of a cols×rows grid) with an impression of `effect` at time t. */
function renderFx(effect, ctx, t, cols, rows, out) {
  const e = isObj(effect) ? effect : {};
  const speed = fxNum(e.speed, 0.2);
  const ang = (fxNum(e.angle, 0) * Math.PI) / 180;
  const ca = Math.cos(ang), sa = Math.sin(ang);
  const colors = Array.isArray(e.colors) && e.colors.length ? e.colors.map((c) => hexToRgb(normHex(c) || '#ffffff')) : null;
  const bg = hexToRgb(normHex(e.background || '') || '#000000');
  const one = hexToRgb(normHex(e.color || '') || '#ffffff');
  const lut = ctx.lut;
  const pal = (pos) => { const i = clamp(Math.floor(mod(pos, 1.0001) * 63), 0, 63) * 3; return [lut[i], lut[i + 1], lut[i + 2]]; };
  for (let row = 0; row < rows; row++) {
    for (let col = 0; col < cols; col++) {
      const x = (col + 0.5) / cols, y = (row + 0.5) / rows;
      const u = x * ca + y * sa * (rows / cols);
      const cell = row * cols + col;
      let c;
      switch (e.type) {
        case 'solid': c = one; break;
        case 'rainbow_wave': {
          // Straight bands, a spiral or rings round the centre; bands with edges below softness 1.
          const dx = (x - fxNum(e.center_x, 0.5)) * (cols / rows), dy = y - fxNum(e.center_y, 0.5);
          const reach = Math.hypot(Math.max(fxNum(e.center_x, 0.5), 1 - fxNum(e.center_x, 0.5)) * (cols / rows), Math.max(fxNum(e.center_y, 0.5), 1 - fxNum(e.center_y, 0.5))) || 1;
          let pos = e.shape === 'radial' ? Math.hypot(dx, dy) / reach * fxNum(e.scale, 1)
            : e.shape === 'spiral' ? Math.hypot(dx, dy) / reach * fxNum(e.scale, 1) + (Math.atan2(dy, dx) - ang) / TAU
              : u * fxNum(e.scale, 1);
          pos -= t * speed;
          // Flow: band edges rippling like wet paint, going round once a lap as the service's noise does.
          const flow = clamp(fxNum(e.flow, 0), 0, 1);
          if (flow > 0) {
            const ph = TAU * t * speed;
            pos += flow * 0.3 * (0.75 * Math.sin(x * 5.3 + Math.cos(ph) * 1.7 + Math.sin(y * 4.1 + Math.sin(ph) * 1.3)) + 0.4 * Math.sin(y * 10.3 - Math.sin(ph) * 2.2 + x * 3.1));
          }
          const soft = clamp(fxNum(e.softness, 1), 0, 1);
          const classic = e.palette == null || (typeof e.palette === 'string' && e.palette.toLowerCase() === 'rainbow');
          // A palette that comes round goes round; the others go there and back, never jumping from the last colour to the first.
          if (classic || ctx.round) pos = fxBands(pos, classic ? 6 : ctx.bands || 5, soft);
          else { const steps = Math.max(1, (ctx.bands || 2) - 1); pos = 1 - Math.abs(2 * fxBands(mod(pos, 1), 2 * steps, soft) - 1); }
          const sat = clamp(fxNum(e.saturation, 1), 0, 1);
          if (classic) c = hsvRgb(pos, sat, 1);
          else { const p = pal(pos), v = Math.max(p[0], p[1], p[2]); c = p.map((ch) => v - (v - ch) * sat); }
          break;
        }
        case 'watercolour': {
          // Blotches from a few slow, warped waves: an impression of the service's noise.
          const s = 4 / Math.max(0.2, fxNum(e.size, 1)), ts = t * Math.max(0.05, Math.abs(speed)) * 1.5;
          const wx = Math.sin(y * s * 0.7 + ts * 0.6) * 0.6, wy = Math.sin(x * s * 0.6 - ts * 0.5) * 0.6;
          const v = Math.sin((x + wx) * s + ts) + Math.sin((y + wy) * s * 1.3 - ts * 0.7) + Math.sin((x + y) * s * 0.5 + ts * 0.4);
          let pos = v / 6 + 0.5 + ts * 0.02;
          const soft = clamp(fxNum(e.softness, 0.6), 0, 1);
          // As the service: a palette whose ends differ goes there and back.
          pos = ctx.round ? fxBands(pos, ctx.bands || 6, soft) : 1 - Math.abs(2 * fxBands(mod(pos * 0.5, 1), 2 * (ctx.bands || 6), soft) - 1);
          const p = pal(pos), sat = clamp(fxNum(e.saturation, 1), 0, 1), m = Math.max(p[0], p[1], p[2]);
          c = p.map((ch) => m - (m - ch) * sat);
          break;
        }
        case 'gradient': c = pal(u * fxNum(e.scale, 1) - t * speed); break;
        case 'spectrum_cycle': c = hsvRgb(t * speed, fxNum(e.saturation, 1), 1); break;
        case 'breathing': {
          const period = Math.max(0.4, fxNum(e.period, 4));
          const ph = t / period;
          const list = colors || [[255, 255, 255]];
          const n = list.length, at = Math.floor(ph) % n, frac = ph % 1;
          const min = fxNum(e.min, 0), lo = Math.max(0.15, min);
          const k = lo + (1 - lo) * (0.5 - 0.5 * Math.cos(TAU * frac));
          // As the service: a breath that never goes dark fades to the next colour over its darkest third.
          let base = list[at];
          if (min > 0 && n > 1 && (frac < 1 / 6 || frac >= 5 / 6)) {
            const [from, to, u] = frac < 1 / 6 ? [list[(at + n - 1) % n], base, 0.5 + frac * 3] : [base, list[(at + 1) % n], (frac - 5 / 6) * 3];
            const mix = u * u * (3 - 2 * u);
            base = from.map((v, i) => v + (to[i] - v) * mix);
          }
          c = [base[0] * k, base[1] * k, base[2] * k];
          break;
        }
        case 'plasma': {
          const s = fxNum(e.scale, 1) * 6, ts = t * Math.max(0.15, Math.abs(speed)) * 2;
          const v = Math.sin(x * s + ts) + Math.sin(y * s * 0.6 - ts * 0.8) + Math.sin((x + y * 0.4) * s * 0.7 + ts * 0.6);
          c = pal((v / 3 + 1) / 2);
          break;
        }
        case 'fire': {
          const inten = clamp(fxNum(e.intensity, 0.8), 0, 1.5);
          const flick = Math.sin(x * 23 + t * 6 * Math.max(0.3, speed + 0.5)) * Math.sin(x * 11 - t * 3.1 + y * 4);
          const heat = clamp((y * 1.25 - 0.3 + 0.32 * flick) * (0.6 + inten * 0.5), 0, 1);
          c = pal(heat);
          break;
        }
        case 'twinkle': {
          const ph = mod(t * (0.25 + fxNum(e.density, 0.3)) + fxRand(cell) * 7, 3);
          const k = ph < 1 ? 1 - ph : 0;
          const list = colors || [hsvRgb(fxRand(cell + 9), 0.8, 1)];
          const cc = list[Math.floor(fxRand(cell + 3) * list.length) % list.length];
          c = [bg[0] + (cc[0] - bg[0]) * k, bg[1] + (cc[1] - bg[1]) * k, bg[2] + (cc[2] - bg[2]) * k];
          break;
        }
        case 'chase': {
          const n = Math.max(1, Math.round(fxNum(e.count, 1)));
          const len = Math.min(clamp(fxNum(e.length, 0.2), 0.05, 1), e.bounce ? 1 : 1 / n);
          const head = t * Math.max(0.1, Math.abs(speed)) * 0.6;
          const d = e.bounce ? fxPast(head, x, 2 / n) : mod(speed < 0 ? head - 1 + x : head - x, 1 / n);
          const k = d < len ? 1 - d / len : 0;
          const list = colors || [[255, 255, 255]];
          const cc = list[Math.floor(t * 0.5) % list.length];
          c = [cc[0] * k, cc[1] * k, cc[2] * k];
          break;
        }
        case 'sweep': {
          const w = clamp(fxNum(e.width, 0.2), 0.03, 1), tail = clamp(fxNum(e.tail, 0), 0, 1);
          const at = speed < 0 ? 1 - u : u, way = t * Math.max(0.1, Math.abs(speed)) * 0.5;
          const past = e.bounce ? 0 : mod(way, 1 + 2 * w + tail) - w - at;
          const behind = e.bounce ? fxPast(way, at, 2) : past < 0 ? Infinity : past;
          const ahead = e.bounce ? fxPast(-way, at, 2) : past < 0 ? -past : Infinity;
          const k = clamp(1 - Math.min(behind / (w + tail), ahead / w), 0, 1);
          c = [bg[0] + (one[0] - bg[0]) * k, bg[1] + (one[1] - bg[1]) * k, bg[2] + (one[2] - bg[2]) * k];
          break;
        }
        case 'rain': {
          // Columns of drops, each with its own pace: an impression of the service's.
          const len = clamp(fxNum(e.length, 0.15), 0.02, 1), gap = 0.15, front = 0.03, amount = clamp(fxNum(e.amount, 0.5), 0, 1);
          const across = Math.floor((y * ca * (rows / cols) - x * sa + 1) * 32);
          const down = x * ca + y * sa;
          const passed = (t * Math.max(0.1, Math.abs(speed)) * (0.75 + fxRand(across) / 2) + fxRand(across + 50) * 8 - down) / (len + gap);
          const drop = Math.floor(passed) * 131 + across;
          const behind = fxRand(drop) < amount ? (passed - Math.floor(passed)) * (len + gap) - front - fxRand(drop + 0.3) * (gap - front) : Infinity;
          const k = clamp(behind < 0 ? 1 + behind / front : 1 - behind / len, 0, 1) ** 2;
          const list = colors || [[60, 170, 255]];
          const cc = list[Math.floor(fxRand(drop + 0.7) * list.length) % list.length];
          c = [bg[0] + (cc[0] - bg[0]) * k, bg[1] + (cc[1] - bg[1]) * k, bg[2] + (cc[2] - bg[2]) * k];
          break;
        }
        case 'gauge': {
          const v = 0.5 + 0.38 * Math.sin(t * 0.7);
          const d = e.direction;
          const at = d === 'right_to_left' ? 1 - x : d === 'bottom_to_top' ? 1 - y : d === 'top_to_bottom' ? y : x;
          c = e.mode === 'color' ? pal(v) : at <= v ? pal(at) : bg;
          break;
        }
        case 'audio': {
          // A made-up song at 120 BPM: bars by band (bass first), a level bar, or a pulse.
          const beat = Math.exp(-mod(t, 0.5) * 7);
          const d = e.direction;
          const at = d === 'right_to_left' ? 1 - x : d === 'bottom_to_top' ? 1 - y : d === 'top_to_bottom' ? y : x;
          const mode = e.mode || 'spectrum';
          if (mode === 'pulse') {
            const k = e.pulse === 'level' ? 0.45 + 0.3 * beat + 0.15 * Math.sin(t * 1.7) : beat;
            const cc = pal(at);
            c = [bg[0] + (cc[0] - bg[0]) * k, bg[1] + (cc[1] - bg[1]) * k, bg[2] + (cc[2] - bg[2]) * k];
          } else if (mode === 'level') {
            c = at <= clamp(0.35 + 0.4 * beat + 0.12 * Math.sin(t * 1.7), 0, 1) ? pal(at) : bg;
          } else {
            const bars = 12, b = Math.min(bars - 1, Math.floor(at * bars));
            const level = clamp(0.2 + 0.55 * Math.exp(-b / 4) * (0.55 + 0.45 * beat) + 0.18 * Math.sin(t * (2.3 + b * 0.61) + b * 1.7), 0.06, 1);
            c = mod(at * bars, 1) < 0.82 && 1 - y <= level ? pal(b / (bars - 1)) : bg;
          }
          break;
        }
        case 'screen_ambience': {
          const edge = Math.min(x, 1 - x, y, 1 - y) < 0.2;
          c = hsvRgb(0.58 + 0.12 * Math.sin(t * 0.4 + x * 3), 0.55, edge ? 0.9 : 0.25);
          break;
        }
        default: c = pal(u);
      }
      out[3 * cell] = c[0]; out[3 * cell + 1] = c[1]; out[3 * cell + 2] = c[2];
    }
  }
}

/* Effect thumbnails are smooth renders of the effect (no LED dots, no glow): the
   effect is rendered into a buffer of about one cell per two device pixels of
   the size shown (capped, so animating one stays cheap) and scaled up with
   smoothing. They are still posters (the frame at 1.5 s) and only animate while
   hovered or focused, never with reduced motion. */

const POSTER_T = 1.5;
/** Device pixels per rendered cell, and the most cells a thumbnail renders. */
const CELL_PX = 2;
const MAX_CELLS = 12000;
const fxAnimating = new Set();
/** The thumbnails that move, drawn on the kit's clock beside the live LEDs, about 30 times a second. */
const fxMoving = {
  /** The next drawing is asked for. */
  on: false,
  draw() {
    fxMoving.on = false;
    const t = performance.now() / 1000;
    for (const th of fxAnimating) {
      if (!th.canvas.isConnected) { fxAnimating.delete(th); continue; }
      th.draw(t);
    }
    if (!reducedMotion()) fxMoving.go(22);
  },
  /** @param {number} ms */
  go(ms) {
    if (fxMoving.on || !fxAnimating.size) return;
    fxMoving.on = true;
    frameIn(fxMoving, ms);
  },
};

/**
 * The cells to render for a thumbnail of `w` × `hh` device pixels: one per
 * CELL_PX pixels, at most MAX_CELLS in all (the shape kept), at least 8 × 5.
 */
export function thumbCells(w, hh) {
  let cols = Math.max(1, w / CELL_PX), rows = Math.max(1, hh / CELL_PX);
  const k = Math.min(1, Math.sqrt(MAX_CELLS / (cols * rows)));
  cols = Math.max(8, Math.round(cols * k));
  rows = Math.max(5, Math.round(rows * k));
  return { cols, rows };
}

/**
 * A thumbnail of an effect: a canvas plus set(effect), play(), stop() and fit()
 * (renders for the size the canvas is shown at now, for canvases CSS stretches).
 */
export function effectThumb(effect, { w = 220, h: hh = 138, live = true } = {}) {
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const canvas = h('canvas', { class: 'fx-thumb', width: Math.round(w * dpr), height: Math.round(hh * dpr), style: { width: `${w}px`, height: `${hh}px` }, 'aria-hidden': 'true' });
  const ctx = canvas.getContext('2d');
  const small = document.createElement('canvas');
  const sctx = small.getContext('2d');
  let cols = 0, rows = 0, img = null, rgb = null, shown = null;
  /** Sizes the render buffer for a canvas of `pw` × `ph` device pixels. */
  const size = (pw, ph) => {
    canvas.width = pw;
    canvas.height = ph;
    ({ cols, rows } = thumbCells(pw, ph));
    small.width = cols;
    small.height = rows;
    img = sctx.createImageData(cols, rows);
    rgb = new Float32Array(cols * rows * 3);
    // What the canvas shows: a still effect (a solid colour) renders the same picture
    // at every tick of a hovered thumbnail, and that needn't be drawn again.
    shown = new Float32Array(cols * rows * 3).fill(-1);
  };
  size(canvas.width, canvas.height);
  let t0 = POSTER_T;
  const th = {
    canvas, effect, lut: null,
    get cells() { return { cols, rows }; },
    set(eff) { th.effect = eff; Object.assign(th, fxLut(eff)); th.draw(fxAnimating.has(th) ? t0 : POSTER_T); },
    draw(t) {
      t0 = t;
      renderFx(th.effect, th, t, cols, rows, rgb);
      let same = true;
      for (let i = 0; i < rgb.length; i++) if (rgb[i] !== shown[i]) { same = false; break; }
      if (same) return;
      shown.set(rgb);
      const d = img.data;
      for (let i = 0; i < cols * rows; i++) {
        d[4 * i] = rgb[3 * i]; d[4 * i + 1] = rgb[3 * i + 1]; d[4 * i + 2] = rgb[3 * i + 2]; d[4 * i + 3] = 255;
      }
      sctx.putImageData(img, 0, 0);
      ctx.imageSmoothingEnabled = true;
      ctx.imageSmoothingQuality = 'high';
      ctx.drawImage(small, 0, 0, canvas.width, canvas.height);
    },
    fit() {
      const r = canvas.getBoundingClientRect();
      if (!r.width || !r.height) return;
      const d = Math.min(2, window.devicePixelRatio || 1);
      const pw = Math.round(r.width * d), ph = Math.round(r.height * d);
      if (pw === canvas.width && ph === canvas.height) return;
      size(pw, ph);
      th.draw(t0);
    },
    play() {
      if (!live || reducedMotion()) return;
      fxAnimating.add(th);
      fxMoving.go(0);
    },
    stop() { fxAnimating.delete(th); th.draw(POSTER_T); },
  };
  Object.assign(th, fxLut(effect));
  th.draw(POSTER_T);
  return th;
}

/** A small still thumbnail (layer rows, linked lighting summaries). */
export function staticThumb(effect, w = 40, hh = 24) {
  return effectThumb(effect, { w, h: hh, live: false }).canvas;
}

/**
 * The effects a menu offers: not those the service has retired (kept for layers
 * saved with them), unless the layer has one now.
 * @param {any[]} effects @param {string} [current]
 */
export const offered = (effects, current) => effects.filter((e) => !e.retired || e.kind === current);
