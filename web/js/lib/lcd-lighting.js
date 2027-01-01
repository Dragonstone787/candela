// @ts-check
// A dashboard in the colours of the lighting, as the service draws it
// (crates/candela-lcd/src/render/lighting.rs and Layout::resolved_lit): the
// designer draws a screen's layout in the colours its status says
// (`status.lighting`), and the demo makes them from its own lights the same way.
//
// The service is the one that counts: what is here follows it step by step, so the
// two look alike, but only the service glides from one colour to the next.

import { clamp, clone, isObj, num } from './util.js';
import { colorCss, parseHex, roleOf, themeOf, withAlpha } from './lcd-design.js';

/** @typedef {{ l: number, a: number, b: number }} Lab  Oklab: lightness 0 to 1, and the colour. */
/** @typedef {{ x: number, y: number, rgb: number[] }} Light  Where a light is (any space) and its colour in linear light. */
/** @typedef {{ accent: Lab, secondary: Lab, lit: number }} Picked */
/** @typedef {{ accent: string, secondary: string, amount: number }} LitColours  As drawn: `#rrggbb` each, and how much of them shows. */
/** @typedef {{ cols: number, rows: number, colors: string[] }} BackdropView  The lights as the background, cell by cell. */

/** sRGB (0 to 1) to linear light and back, as candela_core::color does it. @param {number} v */
export const toLinear = (v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
/** @param {number} v */
const toSrgb = (v) => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);

/** Linear-light sRGB in Oklab. @param {number[]} rgb @returns {Lab} */
export function fromLinear([r, g, b]) {
  [r, g, b] = [r, g, b].map((v) => Math.max(0, v));
  const l = Math.cbrt(0.41222147 * r + 0.53633255 * g + 0.051445995 * b);
  const m = Math.cbrt(0.2119035 * r + 0.6806995 * g + 0.10739696 * b);
  const s = Math.cbrt(0.08830246 * r + 0.28171885 * g + 0.6299787 * b);
  return {
    l: 0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
    a: 1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
    b: 0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
  };
}

/** Oklab back to linear-light sRGB (maybe outside 0 to 1). @param {Lab} c */
function linearOf({ l: L, a, b }) {
  const l = (L + 0.39633778 * a + 0.21580376 * b) ** 3;
  const m = (L - 0.105561346 * a - 0.06385417 * b) ** 3;
  const s = (L - 0.08948418 * a - 1.2914855 * b) ** 3;
  return [4.0767417 * l - 3.3077116 * m + 0.23096994 * s, -1.268438 * l + 2.6097574 * m - 0.34131938 * s, -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s];
}

const chroma = (/** @type {Lab} */ c) => Math.hypot(c.a, c.b);
/** The same hue and lightness, as colourful as `k`. @param {Lab} c @param {number} k @returns {Lab} */
function withChroma(c, k) {
  const now = chroma(c);
  return now < 1e-6 ? { ...c, a: 0, b: 0 } : { ...c, a: (c.a * k) / now, b: (c.b * k) / now };
}
const fits = (/** @type {Lab} */ c) => linearOf(c).every((v) => v >= -1e-4 && v <= 1 + 1e-4);
const distance = (/** @type {Lab} */ p, /** @type {Lab} */ q) => Math.hypot(p.l - q.l, p.a - q.a, p.b - q.b);

/** The colour as `#rrggbb`; one no screen shows loses colourfulness first. @param {Lab} c */
export function hexOf(c) {
  let me = { ...c, l: clamp(c.l, 0, 1) };
  if (!fits(me)) {
    let lo = 0, hi = chroma(me);
    for (let i = 0; i < 16; i++) {
      const mid = (lo + hi) / 2;
      if (fits(withChroma(me, mid))) lo = mid; else hi = mid;
    }
    me = withChroma(me, lo);
  }
  return `#${linearOf(me).map((v) => Math.round(toSrgb(clamp(v, 0, 1)) * 255).toString(16).padStart(2, '0')).join('')}`;
}

/** `#rrggbb` as linear light. @param {string} hex */
const linearHex = (hex) => [1, 3, 5].map((i) => toLinear(parseInt(hex.slice(i, i + 2), 16) / 255));
/** The relative luminance of `#rrggbb`, as contrast ratios use it. @param {string} hex */
export function luminance(hex) {
  const [r, g, b] = linearHex(hex);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
/** The contrast ratio of two luminances. @param {number} p @param {number} q */
export const contrast = (p, q) => (Math.max(p, q) + 0.05) / (Math.min(p, q) + 0.05);
export const MIN_CONTRAST = 3;

const NEUTRAL = 0.035, DARK = 0.12, LIT = 0.22, COHERENT = 0.35, BINS = 24;
const smoothstep = (/** @type {number} */ e0, /** @type {number} */ e1, /** @type {number} */ x) => { const t = clamp((x - e0) / (e1 - e0), 0, 1); return t * t * (3 - 2 * t); };

/** A group of lights' colour (`colour_of`): their mean lightness and colourfulness in the hue they share. @param {[Lab, number][]} lights @returns {Lab | null} */
function colourOf(lights) {
  const sum = (/** @type {[Lab, number][]} */ list) => list.reduce((n, [, w]) => n + w, 0);
  if (sum(lights) <= 1e-6) return null;
  const grey = lights.filter(([c]) => chroma(c) < NEUTRAL);
  if (sum(grey) >= 0.7 * sum(lights)) return { l: grey.reduce((n, [c, w]) => n + c.l * w, 0) / sum(grey), a: 0, b: 0 };
  const coloured = lights.filter(([c]) => chroma(c) >= NEUTRAL), total = sum(coloured);
  if (total <= 1e-6) return null;
  let l = 0, a = 0, b = 0, k = 0;
  for (const [c, w] of coloured) { l += c.l * w; a += c.a * w; b += c.b * w; k += chroma(c) * w; }
  [l, a, b, k] = [l / total, a / total, b / total, k / total];
  if (k < NEUTRAL) return { l, a: 0, b: 0 };
  const mean = { l, a, b };
  if (chroma(mean) >= COHERENT * k) return withChroma(mean, k);
  // Hues all round: the strongest of 24 (with its neighbours) stands for them.
  const bin = (/** @type {Lab} */ c) => Math.min(BINS - 1, Math.floor(((((Math.atan2(c.b, c.a) % (2 * Math.PI)) + 2 * Math.PI) % (2 * Math.PI)) / (2 * Math.PI)) * BINS));
  const bins = new Array(BINS).fill(0);
  for (const [c, w] of coloured) bins[bin(c)] += w * chroma(c);
  const around = (/** @type {number} */ i) => bins[(i + BINS - 1) % BINS] + bins[i] * 2 + bins[(i + 1) % BINS];
  let best = 0;
  for (let i = 1; i < BINS; i++) if (around(i) > around(best)) best = i;
  const own = coloured.filter(([c]) => { const d = (bin(c) + BINS - best) % BINS; return d <= 1 || d === BINS - 1; });
  const n = Math.max(1e-6, sum(own));
  return withChroma({ l, a: own.reduce((s, [c, w]) => s + c.a * w, 0) / n, b: own.reduce((s, [c, w]) => s + c.b * w, 0) / n }, k);
}

/**
 * The two colours of the lights (`pick`), or null when there are none: the lights in
 * two halves along their longer side, a colour each.
 * @param {Light[]} lights @returns {Picked | null}
 */
export function pick(lights) {
  if (!lights.length) return null;
  const labs = lights.map((x) => fromLinear(x.rgb));
  const ls = labs.map((c) => c.l).sort((p, q) => p - q);
  const lit = smoothstep(DARK, LIT, ls[Math.round((ls.length - 1) * 0.9)]);
  const xs = lights.map((x) => x.x), ys = lights.map((x) => x.y);
  const alongX = Math.max(...xs) - Math.min(...xs) >= Math.max(...ys) - Math.min(...ys);
  const key = (/** @type {number} */ i) => (alongX ? [lights[i].x, lights[i].y] : [lights[i].y, lights[i].x]);
  const order = lights.map((_, i) => i).sort((i, j) => key(i)[0] - key(j)[0] || key(i)[1] - key(j)[1] || i - j);
  const weighed = (/** @type {number[]} */ ids) => ids.map((i) => /** @type {[Lab, number]} */ ([labs[i], smoothstep(0.08, 0.35, labs[i].l)]));
  const half = Math.ceil(order.length / 2);
  const first = colourOf(weighed(order.slice(0, half))), second = order.length > half ? colourOf(weighed(order.slice(half))) : null;
  let accent = first ?? second, secondary = second ?? first;
  if (!accent || !secondary) accent = secondary = colourOf(labs.map((c) => [c, 1])) ?? { l: 0, a: 0, b: 0 };
  if (distance(accent, secondary) < 0.04) secondary = withChroma({ ...accent, l: Math.max(0.2, accent.l - 0.14) }, chroma(accent) * 1.1);
  return { accent, secondary, lit };
}

/**
 * `c` in its own hue, lighter (darker: `light` false) until it stands out from a
 * background of luminance `background` by 3 to 1 (`readable`).
 * @param {Lab} c @param {number} background @param {boolean} light @returns {string}
 */
export function readable(c, background, light) {
  const at = (/** @type {number} */ l) => hexOf({ ...c, l });
  const good = (/** @type {number} */ l) => contrast(luminance(at(l)), background) >= MIN_CONTRAST;
  const start = clamp(c.l, 0, 1);
  if (good(start) && (luminance(at(start)) > background) === light) return at(start);
  let [lo, hi] = light ? [start, 1] : [0, start];
  if (!good(light ? hi : lo)) return at(light ? 1 : 0);
  for (let i = 0; i < 18; i++) {
    const mid = (lo + hi) / 2;
    if (good(mid) === light) hi = mid; else lo = mid;
  }
  return at(light ? hi : lo);
}

const DIM = 0.1, GREY = 0.25;
export const BACKDROP_LUMINANCE = 0.02;

/** The lights spread over a picture of `cols` × `rows` cells, dimmed (`backdrop`): `#rrggbb` each, row by row. @param {Light[]} lights @param {number} cols @param {number} rows */
export function backdrop(lights, cols, rows) {
  cols = Math.max(1, cols); rows = Math.max(1, rows);
  const xs = lights.map((x) => x.x), ys = lights.map((x) => x.y);
  const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const norm = (/** @type {number} */ v, /** @type {number} */ lo, /** @type {number} */ hi) => (hi - lo > 1e-6 ? (v - lo) / (hi - lo) : 0.5);
  const placed = lights.map((x) => [norm(x.x, x0, x1), norm(x.y, y0, y1), x.rgb]);
  const spread = Math.max(0.2, 1 / Math.sqrt(Math.max(1, placed.length))), k = 1 / (2 * spread * spread);
  /** @type {string[]} */
  const out = [];
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols; c++) {
      const x = (c + 0.5) / cols, y = (r + 0.5) / rows, sum = [0, 0, 0];
      let total = 0;
      for (const [lx, ly, rgb] of placed) {
        const w = Math.exp(-((x - /** @type {number} */ (lx)) ** 2 + (y - /** @type {number} */ (ly)) ** 2) * k) + 1e-9;
        for (let i = 0; i < 3; i++) sum[i] += /** @type {number[]} */ (rgb)[i] * w;
        total += w;
      }
      const dim = total > 0 ? sum.map((v) => (v / total) * DIM) : [0, 0, 0];
      const lum = 0.2126 * dim[0] + 0.7152 * dim[1] + 0.0722 * dim[2], rgb = dim.map((v) => v + (lum - v) * GREY), cap = lum > BACKDROP_LUMINANCE ? BACKDROP_LUMINANCE / lum : 1;
      out.push(`#${rgb.map((v) => Math.round(toSrgb(clamp(v * cap, 0, 1)) * 255).toString(16).padStart(2, '0')).join('')}`);
    }
  }
  return out;
}

/** The cells of a backdrop for a screen of `width` × `height`: 24 along the longer side. @param {number} width @param {number} height */
export function backdropSize(width, height) {
  const w = Math.max(1, width), hh = Math.max(1, height), long = Math.max(w, hh);
  return [Math.max(2, Math.round((24 * w) / long)), Math.max(2, Math.round((24 * hh) / long))];
}

/** Whether a layout's texts are light, so its colours go lighter to stand out. @param {any} layout */
export const lightText = (layout) => luminance(themeOf(layout).text) > 0.35;

/** The luminance of a layout's background as colours must stand out from it (`background_luminance`). @param {any} layout */
export function backgroundLuminance(layout) {
  const theme = themeOf(layout), b = isObj(layout?.background) ? layout.background : { type: 'solid', color: 'background' };
  const overBlack = (/** @type {unknown} */ c) => { const x = parseHex(colorCss(c, theme, '#000000')); return x ? luminance(x.hex) * x.alpha : 0; };
  if (b.type === 'image') return luminance(theme.background) * (1 - clamp(num(b.dim), 0, 1));
  if (b.type === 'linear_gradient' || b.type === 'radial_gradient') {
    const stops = Array.isArray(b.stops) ? b.stops.filter(isObj) : [];
    return stops.length ? stops.reduce((n, s) => n + overBlack(s.color), 0) / stops.length : 0;
  }
  return overBlack(b.color ?? 'background');
}

/** The background cells as drawn on `layout`: light for a layout with dark texts (`backdrop_for`). @param {any} layout @param {string[]} colors */
export function backdropFor(layout, colors) {
  if (lightText(layout)) return colors;
  return colors.map((c) => `#${[1, 3, 5].map((i) => 255 - Math.floor(((255 - parseInt(c.slice(i, i + 2), 16)) * 3) / 10)).map((v) => v.toString(16).padStart(2, '0')).join('')}`);
}

/**
 * The luminance of the layout's see-through boxes (rectangles filled at half opacity or
 * less, such as tiles) over a background of luminance `behind`, taken as grey
 * (`tiles_over`). Boxes in the accent or secondary colour don't count.
 * @param {any} layout @param {number} behind
 */
function tilesOver(layout, behind) {
  const theme = themeOf(layout), grey = toSrgb(clamp(behind, 0, 1));
  return (Array.isArray(layout?.elements) ? layout.elements : [])
    .filter((e) => isObj(e) && e.type === 'rect' && e.fill != null && !['accent', 'secondary'].includes(roleOf(e.fill)?.role ?? ''))
    .map((e) => parseHex(colorCss(e.fill, theme, '#00000000')))
    .filter((c) => c && Math.round(c.alpha * 255) <= 128)
    .map((c) => {
      const x = /** @type {{ hex: string, alpha: number }} */ (c), a = Math.round(x.alpha * 255) / 255;
      const [r, g, b] = [1, 3, 5].map((i) => toLinear(grey * (1 - a) + (parseInt(x.hex.slice(i, i + 2), 16) / 255) * a));
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    });
}

/**
 * The lighting's colours as `layout` is drawn in them (`lit_colours`): readable on its
 * background, or on the lights where they are the background (`behind`, as drawn), and
 * on its see-through tiles.
 * @param {any} layout @param {Picked} picked @param {number} amount @param {string[] | null} [behind]
 * @returns {LitColours}
 */
export function litColours(layout, picked, amount, behind = null) {
  const light = lightText(layout), own = backgroundLuminance(layout);
  const pickOf = (/** @type {number} */ n, /** @type {number} */ v) => (light ? Math.max(n, v) : Math.min(n, v));
  const lit = (behind ?? []).reduce((n, c) => pickOf(n, luminance(c)), own);
  const back = tilesOver(layout, lit).reduce(pickOf, lit);
  return { accent: readable(picked.accent, back, light), secondary: readable(picked.secondary, back, light), amount: clamp(amount, 0, 1) };
}

/** `#rrggbb` `k` of the way from `p` to `q`, as the service mixes. @param {string} p @param {string} q @param {number} k */
function mix(p, q, k) {
  const [x, y] = [parseHex(p)?.hex ?? '#000000', parseHex(q)?.hex ?? '#000000'];
  return `#${[1, 3, 5].map((i) => { const a = parseInt(x.slice(i, i + 2), 16), b = parseInt(y.slice(i, i + 2), 16); return Math.round(a + (b - a) * k).toString(16).padStart(2, '0'); }).join('')}`;
}

/**
 * The colour of a second line beside one in the accent (`second_line`): the secondary
 * one where it is clearly another, else a paler accent.
 * @param {string} accent @param {string} secondary @param {string} text @param {string} background
 */
export function secondLine(accent, secondary, text, background) {
  const apart = (/** @type {string} */ c) => distance(fromLinear(linearHex(accent)), fromLinear(linearHex(c)));
  const paler = mix(accent, text, 0.5);
  return apart(secondary) >= 0.2 ? secondary : apart(paler) >= 0.1 ? paler : mix(accent, background, 0.45);
}

/**
 * Whether something is drawn in the accent, or a line in the warn colour, beside which a
 * line in the good colour is a second one (`has_first_line`).
 * @param {any} layout
 */
function hasFirstLine(layout) {
  const role = (/** @type {unknown} */ c) => roleOf(c)?.role ?? '', first = (/** @type {unknown} */ c) => ['accent', 'warn'].includes(role(c));
  return (Array.isArray(layout.elements) ? layout.elements : []).filter(isObj).some((/** @type {any} */ e) => {
    if (e.type === 'sparkline' || e.type === 'text') return first(e.color ?? (e.type === 'text' ? 'text' : 'accent'));
    if (e.type === 'circle') return first(e.fill);
    if (!['ring', 'bar', 'particles'].includes(e.type)) return false;
    const stops = Array.isArray(e.colors) ? e.colors.filter(isObj) : [];
    return stops.length === 0 || (stops.length === 1 ? first(stops[0].color) : stops.some((/** @type {any} */ s) => role(s.color) === 'accent'));
  });
}

/**
 * `layout` in the lighting's colours (`resolved_lit`): the theme's accent and secondary
 * colour, and the good, warn and critical colours where rings, bars and dots run through
 * them. Where good or warn stands for a line of its own (a graph, its dot, its title), warn
 * is the accent and good the second line's colour, or the accent when it is the only one. Thresholds, numbers and fixed `#rrggbb`
 * colours keep theirs. Without `lit` (or none of it showing) the layout as it is.
 * @param {any} layout @param {LitColours | null | undefined} lit
 */
export function litLayout(layout, lit) {
  const k = clamp(num(lit?.amount), 0, 1);
  if (!isObj(layout) || !lit || k <= 0 || !parseHex(lit.accent) || !parseHex(lit.secondary)) return layout;
  const own = themeOf(layout), out = clone(layout), themed = isObj(layout.theme);
  const mid = mix(lit.accent, lit.secondary, 0.5);
  /** @type {Record<string, string>} */
  const deco = { good: mix(own.good, lit.accent, k), warn: mix(own.warn, mid, k), critical: mix(own.critical, lit.secondary, k) };
  /** @type {Record<string, string>} */
  const line = { good: mix(own.good, hasFirstLine(layout) ? secondLine(lit.accent, lit.secondary, own.text, own.background) : lit.accent, k), warn: mix(own.warn, lit.accent, k) };
  const follow = (/** @type {unknown} */ c, to = deco) => { const r = roleOf(c); return r && to[r.role] ? withAlpha(to[r.role], r.alpha) : c; };
  for (const e of Array.isArray(out.elements) ? out.elements : []) {
    if (!isObj(e)) continue;
    if (e.type === 'sparkline') {
      if (e.color != null) e.color = follow(e.color, line);
      if (e.fill != null) e.fill = follow(e.fill, line);
    } else if (e.type === 'circle') {
      if (e.fill != null) e.fill = follow(e.fill, line);
    } else if (e.type === 'text') {
      if (e.color != null) e.color = follow(e.color, line);
    } else if (['ring', 'bar', 'particles'].includes(e.type)) {
      if (!Array.isArray(e.colors) || !e.colors.length) { if (!themed) e.colors = [{ pos: 0, color: 'accent' }]; } else e.colors = e.colors.map((s, _, all) => (isObj(s) ? { ...s, color: follow(s.color, all.length === 1 ? line : deco) } : s));
    }
  }
  out.theme = { ...own, ...(themed ? layout.theme : {}), accent: mix(own.accent, lit.accent, k), secondary: mix(own.secondary, lit.secondary, k) };
  return out;
}

/**
 * The lights as the background, to draw: a grid of the cells to blur by `blur`
 * pixels, the edge cells reaching past the edge so the blur doesn't fade there, at
 * `opacity`. Null for a layout with a picture as its background, which stays.
 * @param {any} layout @param {BackdropView | null | undefined} b @param {number} width @param {number} height @param {number} amount
 * @returns {{ blur: number, opacity: number, rects: { x: number, y: number, width: number, height: number, fill: string }[] } | null}
 */
export function backdropRects(layout, b, width, height, amount) {
  if (!b || !Array.isArray(b.colors) || b.colors.length !== b.cols * b.rows || amount <= 0 || layout?.background?.type === 'image') return null;
  const colors = backdropFor(layout, b.colors), cw = width / b.cols, ch = height / b.rows;
  const rects = [];
  for (let r = 0; r < b.rows; r++) {
    for (let c = 0; c < b.cols; c++) {
      rects.push({
        x: c === 0 ? -cw : c * cw, y: r === 0 ? -ch : r * ch,
        width: (c === 0 || c === b.cols - 1 ? 2 : 1) * cw + 1, height: (r === 0 || r === b.rows - 1 ? 2 : 1) * ch + 1,
        fill: colors[r * b.cols + c],
      });
    }
  }
  return { blur: Math.max(cw, ch) * 0.6, opacity: clamp(amount, 0, 1), rects };
}

/** [`backdropRects`] as SVG, its blur's filter named `id`; empty when there is none. @param {any} layout @param {BackdropView | null | undefined} b @param {number} width @param {number} height @param {number} amount @param {string} id */
export function backdropSvg(layout, b, width, height, amount, id) {
  const d = backdropRects(layout, b, width, height, amount);
  if (!d) return '';
  const cells = d.rects.map((r) => `<rect x="${r.x.toFixed(1)}" y="${r.y.toFixed(1)}" width="${r.width.toFixed(1)}" height="${r.height.toFixed(1)}" fill="${r.fill}"/>`);
  return `<filter id="${id}" x="-10%" y="-10%" width="120%" height="120%"><feGaussianBlur stdDeviation="${d.blur.toFixed(1)}"/></filter>`
    + `<g filter="url(#${id})" opacity="${d.opacity.toFixed(3)}">${cells.join('')}</g>`;
}

/**
 * What a screen shows of the lighting now, as the service's status says it
 * (`status.lighting`), made from `lights`; null when they are off or there are none.
 * For the demo, which has no service to ask.
 * @param {any} layout @param {{ from: string, lights: Light[] }} source @param {{ background?: boolean }} setting @param {{ width: number, height: number }} size
 */
export function lightingNow(layout, source, setting, size) {
  const picked = pick(source.lights);
  if (!picked || picked.lit <= 0) return null;
  const [cols, rows] = backdropSize(size.width, size.height);
  const cells = setting.background && layout?.background?.type !== 'image' ? backdrop(source.lights, cols, rows) : null;
  const lit = litColours(layout, picked, picked.lit, cells && backdropFor(layout, cells));
  return { from: source.from, ...lit, amount: Math.round(lit.amount * 100) / 100, ...(cells ? { backdrop: { cols, rows, colors: cells } } : {}) };
}

/**
 * The demo's lights as a screen takes them (lcd/lighting.rs `lights_of`): a device's
 * where they are on it, all of them where they are on the desk. `from` as the
 * setting says it; an id the demo doesn't have counts as the screen's own device
 * (`own`), and a screen without one takes all.
 * @param {{ devices: { id: string }[], points: { x: number, y: number, device: number }[], own: { x: number, y: number }[], frame: () => Uint8Array }} engine
 * @param {string} from @param {string | null | undefined} own
 * @returns {{ from: string, lights: Light[] }}
 */
export function demoLights(engine, from, own) {
  const here = (/** @type {unknown} */ id) => typeof id === 'string' && engine.devices.some((d) => d.id === id);
  const one = from === 'all' ? null : here(from) && from !== 'own' ? from : here(own) ? /** @type {string} */ (own) : null;
  const frame = engine.frame(), lights = [];
  for (const [i, p] of engine.points.entries()) {
    if (one && engine.devices[p.device].id !== one) continue;
    const at = one ? engine.own[i] : p;
    lights.push({ x: at.x, y: at.y, rgb: [0, 1, 2].map((k) => toLinear(frame[i * 3 + k] / 255)) });
  }
  return { from: one ?? 'all', lights };
}
