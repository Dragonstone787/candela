// @ts-check
// The screen designer's sums (no DOM): where a dashboard element sits on the
// screen, moving and resizing it, new elements, theme colours, applying a theme
// to a layout and groups. The layout is the service's JSON (see
// crates/candela-lcd/src/render/layout.rs): positions are fractions of the width
// and height, sizes fractions of the shorter side.

import { clamp, clone, isObj, num } from './util.js';

/** The colours a theme names, in the order the designer shows them. */
export const ROLES = /** @type {const} */ (['accent', 'secondary', 'text', 'label', 'background', 'background_end', 'good', 'warn', 'critical']);

/** How a layout without a theme looks: the colours Candela always drew (the service's default theme). */
export const DEFAULT_THEME = Object.freeze({
  name: 'Candela', accent: '#2fd1ff', secondary: '#8a5cff', text: '#ffffff', label: '#8fa3c0', background: '#0b0f17',
  background_end: '#05070b', good: '#2ee6a6', warn: '#ffd23f', critical: '#ff3b6b', font: 'regular', corners: 'round',
});

export const FONTS = /** @type {const} */ (['regular', 'bold', 'condensed', 'italic']);
export const CORNERS = /** @type {const} */ (['round', 'soft', 'square']);

/** The kinds of element the designer adds, in the palette's order. */
export const KINDS = /** @type {const} */ (['ring', 'bar', 'value', 'text', 'sparkline', 'image', 'clock', 'circle', 'rect']);

/** Kinds bound to a sensor (`value`), and those drawn around a centre. */
export const BOUND = ['ring', 'bar', 'value', 'sparkline', 'particles'];
const ROUND = ['ring', 'circle', 'clock', 'particles'];
const BOXED = ['bar', 'sparkline', 'rect', 'image'];

/**
 * The shorter side as fractions of the width and the height.
 * @param {{ w: number, h: number }} scr
 */
export function units(scr) {
  const w = Math.max(1, num(scr.w, 1)), h = Math.max(1, num(scr.h, 1));
  const short = Math.min(w, h);
  return { ux: short / w, uy: short / h };
}

/**
 * Where a theme's gradients end when it doesn't say: its background at 47 % over
 * black, as the service draws it.
 * @param {unknown} background
 */
export function backgroundEnd(background) {
  const x = parseHex(background);
  if (!x) return DEFAULT_THEME.background_end;
  return `#${[1, 3, 5].map((i) => Math.round(parseInt(x.hex.slice(i, i + 2), 16) * 0.47).toString(16).padStart(2, '0')).join('')}`;
}

/**
 * The box a picture fills in its rectangle `[x, y, w, h]` (pixels): the largest of
 * its `aspect` (width over height) inside, at its `place` (top, middle or bottom),
 * in the middle across; all of it without an aspect. As the service draws it.
 * @param {any} e @param {number[]} box
 */
export function shapedBox(e, [x, y, w, h]) {
  const a = num(e?.aspect, 0);
  if (!(a > 0)) return [x, y, w, h];
  if (h <= 0 || w / h > a) return [x + (w - h * a) / 2, y, h * a, h];
  const free = h - w / a;
  return [x, y + (e.place === 'top' ? 0 : e.place === 'bottom' ? free : free / 2), w, w / a];
}

/** A theme with every field: the layout's, over the default's. @param {any} layout */
export function themeOf(layout) {
  const own = isObj(layout?.theme) ? layout.theme : {};
  const t = { ...DEFAULT_THEME, ...own };
  if (!own.background_end) t.background_end = backgroundEnd(t.background);
  return t;
}

const HEX = /^#?([0-9a-f]{6})([0-9a-f]{2})?$/i;

/**
 * A theme colour named in a layout: `{ role, alpha }` (alpha 0 to 1), or null for
 * a fixed colour. `"accent/20"` is the accent at 20 % opacity.
 * @param {unknown} c
 */
export function roleOf(c) {
  if (typeof c !== 'string') return null;
  const [name, pct] = c.trim().split('/');
  if (!ROLES.includes(/** @type {any} */ (name))) return null;
  const alpha = pct === undefined ? 1 : clamp(Number(pct) / 100, 0, 1);
  return Number.isFinite(alpha) ? { role: name, alpha } : null;
}

/** A theme colour at `alpha` (0 to 1) as a layout writes it. @param {string} role @param {number} [alpha] */
export function roleColor(role, alpha = 1) {
  const pct = Math.round(clamp(alpha, 0, 1) * 100);
  return pct >= 100 ? role : `${role}/${pct}`;
}

/** `#rrggbb` and an alpha 0 to 1 of a hex colour, or null. @param {unknown} c */
export function parseHex(c) {
  const m = typeof c === 'string' ? HEX.exec(c.trim()) : null;
  if (!m) return null;
  return { hex: `#${m[1].toLowerCase()}`, alpha: m[2] ? parseInt(m[2], 16) / 255 : 1 };
}

/** A colour with an alpha, as `#rrggbb` or `#rrggbbaa`. @param {string} hex @param {number} alpha */
export function withAlpha(hex, alpha) {
  const a = Math.round(clamp(alpha, 0, 1) * 255);
  return a >= 255 ? hex : `${hex}${a.toString(16).padStart(2, '0')}`;
}

/**
 * The colour to draw for a layout colour in `theme` (CSS: `#rrggbb` or
 * `#rrggbbaa`); `fallback` when there is none.
 * @param {unknown} c @param {Record<string, any>} theme @param {string} [fallback]
 */
export function colorCss(c, theme, fallback = 'transparent') {
  const r = roleOf(c);
  if (r?.role === 'background_end' && !theme.background_end) return withAlpha(backgroundEnd(theme.background), r.alpha);
  if (r) return withAlpha(String(theme[r.role] || DEFAULT_THEME[/** @type {'accent'} */ (r.role)]), r.alpha);
  const x = parseHex(c);
  return x ? withAlpha(x.hex, x.alpha) : fallback;
}

/** Hue-free lightness and saturation of `#rrggbb` (0 to 1). @param {string} hex */
function hsl(hex) {
  const v = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
  const max = Math.max(...v), min = Math.min(...v);
  const l = (max + min) / 2;
  const s = max === min ? 0 : (max - min) / (1 - Math.abs(2 * l - 1));
  return { l, s };
}

/**
 * The theme colour that best stands for a fixed one, keeping its opacity: greys
 * become text (light), labels (middle) or the background (dark); colours the
 * accent. A theme colour stays as it is.
 * @param {unknown} c
 */
export function roleFor(c) {
  if (roleOf(c)) return /** @type {string} */ (c);
  const x = parseHex(c);
  if (!x) return 'accent';
  const { l, s } = hsl(x.hex);
  const role = s >= 0.35 && l > 0.12 && l < 0.92 ? 'accent' : l >= 0.8 ? 'text' : l <= 0.15 ? 'background' : 'label';
  return roleColor(role, x.alpha);
}

/**
 * The layout in `theme`: the theme set, and the elements' colours turned into
 * theme colours (or left to the theme), so the whole layout takes it. A picture
 * behind stays; any other background becomes the theme's.
 * @param {any} layout @param {Record<string, any>} theme
 */
export function applyTheme(layout, theme) {
  const out = clone(layout);
  const t = { ...theme };
  for (const k of Object.keys(t)) if (![...ROLES, 'name', 'font', 'corners'].includes(k)) delete t[k];
  out.theme = t;
  if (!isObj(out.background) || out.background.type !== 'image') out.background = { type: 'solid', color: 'background' };
  const roles = (/** @type {any} */ e, /** @type {string[]} */ keys) => {
    for (const k of keys) if (e[k] != null) e[k] = roleFor(e[k]);
  };
  // Colours already the theme's (a built-in layout's) stay: they take the new theme as they are.
  const themed = (/** @type {unknown} */ list) => Array.isArray(list) && list.length > 0 && list.every((x) => isObj(x) && roleOf(x.color));
  const looks = (/** @type {any} */ e) => {
    if (isObj(e.plate)) roles(e.plate, ['color', 'border']);
    if (isObj(e.shadow) && e.shadow.color != null && !roleOf(e.shadow.color) && parseHex(e.shadow.color)?.hex !== '#000000') e.shadow.color = roleFor(e.shadow.color);
  };
  for (const e of Array.isArray(out.elements) ? out.elements : []) {
    if (!isObj(e)) continue;
    switch (e.type) {
      case 'ring': case 'bar': case 'particles':
        if (!themed(e.colors)) delete e.colors;
        if (e.track != null) e.track = roleColor('text', parseHex(e.track)?.alpha ?? roleOf(e.track)?.alpha ?? 0.1);
        break;
      case 'value':
        if (!roleOf(e.color)) delete e.color;
        if (!roleOf(e.label_color)) delete e.label_color;
        if (!themed(e.colors)) delete e.colors;
        looks(e);
        break;
      case 'text': {
        const r = roleFor(e.color ?? 'text');
        if (r === 'text') delete e.color; else e.color = r;
        looks(e);
        break;
      }
      case 'sparkline':
        if (!roleOf(e.color)) e.color = 'accent';
        if (e.fill != null) e.fill = roleColor('accent', parseHex(e.fill)?.alpha ?? roleOf(e.fill)?.alpha ?? 0.25);
        break;
      case 'circle': case 'rect':
        roles(e, ['fill', 'stroke']);
        if (Array.isArray(e.stops)) for (const s of e.stops) if (isObj(s)) s.color = roleFor(s.color);
        break;
      case 'clock':
        delete e.color;
        if (e.second_color != null) e.second_color = 'accent';
        if (e.ticks != null) e.ticks = roleColor('label', parseHex(e.ticks)?.alpha ?? 1);
        break;
      default: break;
    }
  }
  return out;
}

/* ─── Where elements are ─── */

/** Rough width of a text in short-side units at `size`, for its box. @param {string} s @param {number} size */
const textWidth = (s, size) => [...s].reduce((w, c) => w + (/[0-9]/.test(c) ? 0.55 : /[ .:,]/.test(c) ? 0.28 : /[A-Z]/.test(c) ? 0.6 : 0.5), 0) * size;

/** A template with every field shown as a wide number, for its width. @param {string} t */
const sampleText = (t) => String(t ?? '').replace(/\{\{|\}\}/g, '{').replace(/\{[^}]*\}/g, '888');

/**
 * How wide a value's or a text's words are as shown now, in short-side units, or
 * undefined for the rough guess (the page measures them with the screen's font).
 * @typedef {(e: any) => number | undefined} Measure
 */

/**
 * The box `[x0, y0, x1, y1]` an element takes, in fractions of the width and
 * height; a value's and a text's width by `measure`, else roughly.
 * @param {any} e @param {{ w: number, h: number }} scr @param {Measure} [measure]
 * @returns {[number, number, number, number]}
 */
export function boxOf(e, scr, measure) {
  const { ux, uy } = units(scr);
  const around = (/** @type {number[]} */ c, /** @type {number} */ r) => /** @type {[number, number, number, number]} */ ([num(c?.[0], 0.5) - r * ux, num(c?.[1], 0.5) - r * uy, num(c?.[0], 0.5) + r * ux, num(c?.[1], 0.5) + r * uy]);
  const span = (/** @type {number} */ x, /** @type {number} */ w, /** @type {string} */ align) => (align === 'left' ? [x, x + w * ux] : align === 'right' ? [x - w * ux, x] : [x - (w * ux) / 2, x + (w * ux) / 2]);
  switch (e?.type) {
    case 'ring': return around(e.center, num(e.radius, 0.2) + num(e.thickness, 0.04) / 2);
    case 'circle': case 'clock': return around(e.center, num(e.radius, 0.2));
    case 'particles': return around(e.center, num(e.radius, 0.3) + num(e.spread, 0.04) + num(e.size, 0.008) * 2.6);
    case 'value': {
      const size = num(e.size, 0.1);
      const digits = 3 + (num(e.decimals) > 0 ? num(e.decimals) + 0.5 : 0);
      let w = measure?.(e);
      if (typeof w !== 'number' || !Number.isFinite(w)) {
        w = digits * 0.55 * size + textWidth(`${e.prefix || ''}${e.suffix || ''}`, size);
        if (e.unit) w += 0.05 * size + textWidth(String(e.unit), size * 0.5);
        w = Math.max(w, textWidth(String(e.label || ''), size * 0.3));
      }
      if (typeof e.max_width === 'number') w = Math.min(w, e.max_width / ux);
      const cap = 0.7 * size;
      const label = e.label ? size * 0.16 + 0.7 * size * 0.3 : 0;
      const [up, down] = e.label_pos === 'below' ? [cap / 2, cap / 2 + label] : [cap / 2 + label, cap / 2];
      const [x0, x1] = span(num(e.pos?.[0], 0.5), w, e.align);
      return padded([x0, num(e.pos?.[1], 0.5) - up * uy, x1, num(e.pos?.[1], 0.5) + down * uy], e.plate, ux, uy);
    }
    case 'text': {
      const size = num(e.size, 0.06);
      let w = measure?.(e);
      if (typeof w !== 'number' || !Number.isFinite(w)) w = textWidth(sampleText(e.text), size);
      if (typeof e.max_width === 'number') w = Math.min(w, e.max_width / ux);
      const h = 0.35 * size;
      const [x0, x1] = span(num(e.pos?.[0], 0.5), Math.max(w, size * 0.5), e.align);
      return padded([x0, num(e.pos?.[1], 0.5) - h * uy, x1, num(e.pos?.[1], 0.5) + h * uy], e.plate, ux, uy);
    }
    default: {
      const r = Array.isArray(e?.rect) ? e.rect : [0.4, 0.4, 0.2, 0.2];
      return [num(r[0]), num(r[1]), num(r[0]) + num(r[2], 0.1), num(r[1]) + num(r[3], 0.1)];
    }
  }
}

/**
 * A box grown by a plate's padding (and half its border), as the service draws it.
 * @param {[number, number, number, number]} b @param {any} plate @param {number} ux @param {number} uy
 * @returns {[number, number, number, number]}
 */
function padded(b, plate, ux, uy) {
  if (!isObj(plate)) return b;
  const pad = Math.max(0, num(plate.padding, 0.02)) + (plate.border ? num(plate.border_width, 0.008) / 2 : 0);
  return [b[0] - pad * ux, b[1] - pad * uy, b[2] + pad * ux, b[3] + pad * uy];
}

/** The box around several boxes. @param {[number, number, number, number][]} boxes */
export function unionBox(boxes) {
  if (!boxes.length) return null;
  return /** @type {[number, number, number, number]} */ ([
    Math.min(...boxes.map((b) => b[0])), Math.min(...boxes.map((b) => b[1])),
    Math.max(...boxes.map((b) => b[2])), Math.max(...boxes.map((b) => b[3])),
  ]);
}

const r4 = (/** @type {number} */ v) => Math.round(v * 10000) / 10000;

/** Moves an element by `dx`, `dy` (fractions of the width and height). @param {any} e @param {number} dx @param {number} dy */
export function moveBy(e, dx, dy) {
  if (!isObj(e)) return;
  if (ROUND.includes(e.type)) e.center = [r4(num(e.center?.[0], 0.5) + dx), r4(num(e.center?.[1], 0.5) + dy)];
  else if (e.type === 'value' || e.type === 'text') e.pos = [r4(num(e.pos?.[0], 0.5) + dx), r4(num(e.pos?.[1], 0.5) + dy)];
  else if (Array.isArray(e.rect)) e.rect = [r4(num(e.rect[0]) + dx), r4(num(e.rect[1]) + dy), e.rect[2], e.rect[3]];
}

/**
 * Fits an element to the box `[x0, y0, x1, y1]`: a box-shaped one takes it, a
 * round one the largest circle in it, text grows with its height.
 * @param {any} e @param {[number, number, number, number]} box @param {{ w: number, h: number }} scr @param {Measure} [measure]
 */
export function resizeTo(e, box, scr, measure) {
  if (!isObj(e)) return;
  const { ux, uy } = units(scr);
  const [x0, y0, x1, y1] = box;
  const w = Math.max(0.005, x1 - x0), h = Math.max(0.005, y1 - y0);
  const mid = [r4(x0 + w / 2), r4(y0 + h / 2)];
  if (BOXED.includes(e.type) || (!ROUND.includes(e.type) && e.type !== 'value' && e.type !== 'text')) {
    e.rect = [r4(x0), r4(y0), r4(w), r4(h)];
    return;
  }
  if (ROUND.includes(e.type)) {
    const half = Math.min(w / ux, h / uy) / 2;
    e.center = mid;
    if (e.type === 'ring') e.radius = r4(Math.max(0.01, half - num(e.thickness, 0.04) / 2));
    else if (e.type === 'particles') e.radius = r4(Math.max(0.01, half - num(e.spread, 0.04) - num(e.size, 0.008) * 2.6));
    else e.radius = r4(Math.max(0.01, half));
    return;
  }
  const old = boxOf(e, scr, measure);
  const scale = h / Math.max(0.001, old[3] - old[1]);
  e.size = r4(clamp(num(e.size, 0.1) * scale, 0.01, 2));
  if (typeof e.max_width === 'number') e.max_width = r4(clamp(e.max_width * scale, 0.01, 2));
  const x = e.align === 'left' ? x0 : e.align === 'right' ? x1 : mid[0];
  const now = boxOf({ ...e, pos: [x, 0.5] }, scr, measure);
  // The middle of its box where the box's middle is (a label above shifts it).
  e.pos = [r4(x), r4(mid[1] - ((now[1] + now[3]) / 2 - 0.5))];
}

/** `v` on a grid of `step`. @param {number} v @param {number} step */
export const snap = (v, step) => (step > 0 ? Math.round(v / step) * step : v);

/**
 * A new element of `kind`, in the middle of the screen, in the theme's colours.
 * @param {string} kind
 */
export function newElement(kind) {
  switch (kind) {
    case 'ring': return { type: 'ring', value: 'cpu.temp', min: 25, max: 95, center: [0.5, 0.5], radius: 0.2, thickness: 0.04, gradient: true };
    case 'bar': return { type: 'bar', value: 'cpu.load', min: 0, max: 100, rect: [0.2, 0.48, 0.6, 0.04] };
    case 'value': return { type: 'value', value: 'cpu.temp', pos: [0.5, 0.5], size: 0.14, unit: '°', label: 'CPU' };
    case 'text': return { type: 'text', text: 'Text', pos: [0.5, 0.5], size: 0.07 };
    case 'sparkline': return { type: 'sparkline', value: 'cpu.load', min: 0, max: 100, rect: [0.15, 0.4, 0.7, 0.2], color: 'accent', fill: 'accent/25' };
    case 'image': return { type: 'image', image: '', rect: [0.3, 0.3, 0.4, 0.4], fit: 'cover' };
    case 'clock': return { type: 'clock', center: [0.5, 0.5], radius: 0.3, ticks: 'label', second_color: 'accent' };
    case 'circle': return { type: 'circle', center: [0.5, 0.5], radius: 0.15, fill: 'accent/15', stroke: 'accent' };
    case 'rect': return { type: 'rect', rect: [0.25, 0.35, 0.5, 0.3], fill: 'text/6', corner: 0.03 };
    default: return { type: 'text', text: kind, pos: [0.5, 0.5], size: 0.07 };
  }
}

/* ─── Order and groups ─── */

/**
 * Moves element `i` in the drawing order (later draws on top): `up`/`down` one
 * place, `top`/`bottom` to the end. Returns its new index.
 * @param {any[]} list @param {number} i @param {'up' | 'down' | 'top' | 'bottom'} where
 */
export function reorder(list, i, where) {
  if (i < 0 || i >= list.length) return i;
  const to = where === 'up' ? Math.min(list.length - 1, i + 1) : where === 'down' ? Math.max(0, i - 1) : where === 'top' ? list.length - 1 : 0;
  const [e] = list.splice(i, 1);
  list.splice(to, 0, e);
  return to;
}

/** The layout's groups (a list, made if missing). @param {any} layout @returns {any[]} */
export function groupsOf(layout) {
  if (!Array.isArray(layout.groups)) layout.groups = [];
  return layout.groups;
}

/** The indices of the elements in group `name`. @param {any} layout @param {string} name */
export function membersOf(layout, name) {
  const els = Array.isArray(layout?.elements) ? layout.elements : [];
  return els.map((e, i) => (isObj(e) && e.group === name ? i : -1)).filter((i) => i >= 0);
}

/** A group name not used yet: "Group 1", "Group 2", … @param {any} layout @param {string} [base] */
export function freeGroupName(layout, base = 'Group') {
  const taken = new Set(groupsOf(layout).map((g) => String(g?.name)));
  for (let n = 1; ; n++) if (!taken.has(`${base} ${n}`)) return `${base} ${n}`;
}

/** Renames group `from`, its elements with it. Returns whether it could (the new name free and not blank). @param {any} layout @param {string} from @param {string} to */
export function renameGroup(layout, from, to) {
  const name = String(to).trim();
  const groups = groupsOf(layout);
  if (!name || groups.some((g) => g.name === name && g.name !== from)) return false;
  const g = groups.find((x) => x.name === from);
  if (!g) return false;
  g.name = name;
  for (const e of layout.elements || []) if (isObj(e) && e.group === from) e.group = name;
  return true;
}

/** Takes group `name` away; its elements stay, in no group. @param {any} layout @param {string} name */
export function removeGroup(layout, name) {
  layout.groups = groupsOf(layout).filter((g) => g.name !== name);
  for (const e of layout.elements || []) if (isObj(e) && e.group === name) delete e.group;
  if (!layout.groups.length) delete layout.groups;
}

/** Whether a group shows while `running` (program names) run, as the service decides. @param {any} g @param {string[]} running */
export function groupShows(g, running) {
  if (!isObj(g) || g.hidden) return false;
  const bare = (/** @type {unknown} */ s) => String(s || '').trim().toLowerCase().replace(/\.exe$/, '');
  const named = (Array.isArray(g.programs) ? g.programs : []).some((p) => running.some((r) => bare(r) === bare(p)));
  return g.when === 'only' ? named : g.when === 'except' ? !named : true;
}

/* ─── Several elements: lined up, spread out, stacked ─── */

/**
 * Lines up the elements `idx` by their boxes: `left`, `center`, `right` (across)
 * or `top`, `middle`, `bottom` (down), on the box around them all.
 * @param {any[]} list @param {number[]} idx @param {'left' | 'center' | 'right' | 'top' | 'middle' | 'bottom'} how @param {{ w: number, h: number }} scr
 * @param {Measure} [measure]
 */
export function align(list, idx, how, scr, measure) {
  const boxes = idx.map((i) => boxOf(list[i], scr, measure));
  const all = unionBox(boxes);
  if (!all || idx.length < 2) return;
  idx.forEach((i, k) => {
    const b = boxes[k];
    const dx = how === 'left' ? all[0] - b[0] : how === 'right' ? all[2] - b[2] : how === 'center' ? (all[0] + all[2]) / 2 - (b[0] + b[2]) / 2 : 0;
    const dy = how === 'top' ? all[1] - b[1] : how === 'bottom' ? all[3] - b[3] : how === 'middle' ? (all[1] + all[3]) / 2 - (b[1] + b[3]) / 2 : 0;
    moveBy(list[i], dx, dy);
  });
}

/**
 * Spreads the elements `idx` evenly `across` or `down`: the first and last
 * (by place) stay, the gaps between the boxes become equal.
 * @param {any[]} list @param {number[]} idx @param {'across' | 'down'} axis @param {{ w: number, h: number }} scr
 * @param {Measure} [measure]
 */
export function distribute(list, idx, axis, scr, measure) {
  if (idx.length < 3) return;
  const [lo, hi] = axis === 'across' ? [0, 2] : [1, 3];
  const items = idx.map((i) => ({ i, b: boxOf(list[i], scr, measure) })).sort((a, b) => a.b[lo] - b.b[lo]);
  const span = items.at(-1).b[hi] - items[0].b[lo];
  const used = items.reduce((n, x) => n + (x.b[hi] - x.b[lo]), 0);
  const gap = (span - used) / (items.length - 1);
  let at = items[0].b[lo];
  for (const x of items) {
    const d = at - x.b[lo];
    if (axis === 'across') moveBy(list[x.i], d, 0); else moveBy(list[x.i], 0, d);
    at += x.b[hi] - x.b[lo] + gap;
  }
}

/**
 * The elements whose box holds the point `x`, `y` (fractions), topmost first:
 * what a click there could mean, for clicking through to the ones beneath.
 * @param {any[]} list @param {number} x @param {number} y @param {{ w: number, h: number }} scr
 * @param {Measure} [measure]
 */
export function stackAt(list, x, y, scr, measure) {
  const out = [];
  for (let i = list.length - 1; i >= 0; i--) {
    if (!isObj(list[i])) continue;
    const [x0, y0, x1, y1] = boxOf(list[i], scr, measure);
    if (x >= x0 && x <= x1 && y >= y0 && y <= y1) out.push(i);
  }
  return out;
}

/**
 * The elements whose boxes meet the box `[x0, y0, x1, y1]` (a selection drawn
 * by dragging), in drawing order.
 * @param {any[]} list @param {[number, number, number, number]} box @param {{ w: number, h: number }} scr
 * @param {Measure} [measure]
 */
export function within(list, box, scr, measure) {
  const [a0, b0, a1, b1] = box;
  return list.map((e, i) => {
    if (!isObj(e)) return -1;
    const [x0, y0, x1, y1] = boxOf(e, scr, measure);
    return x0 <= a1 && x1 >= a0 && y0 <= b1 && y1 >= b0 ? i : -1;
  }).filter((i) => i >= 0);
}

/** The kind of screen a layout made for this one suits, as the service says it. @param {{ w: number, h: number, round?: boolean }} scr */
export function suitsOf(scr) {
  const w = num(scr.w, 480), h = num(scr.h, 480);
  return scr.round ? 'round' : h > w * 1.25 ? 'tall' : w > h * 1.6 ? 'wide' : 'square';
}

/**
 * A new element of `kind` (`value`, `ring`, `bar`, `sparkline`, `text`) bound to
 * `name`, centred at `x`, `y` (fractions), with the `defaults` of the value
 * (lib/lcd-data.js bindDefaults) and `title` as its label.
 * @param {string} kind @param {string} name @param {{ unit?: string, decimals?: number, min?: number, max?: number }} d
 * @param {number} x @param {number} y @param {{ w: number, h: number }} scr @param {string} [title]
 */
export function boundElement(kind, name, d, x, y, scr, title = '') {
  const { ux, uy } = units(scr);
  const range = { min: num(d.min), max: num(d.max, 100) };
  const unit = d.unit === '°C' ? '°' : String(d.unit || '');
  const label = String(title || '').slice(0, 24);
  /** @type {any} */
  let e;
  switch (kind) {
    case 'ring': e = { type: 'ring', value: name, ...range, center: [x, y], radius: 0.16, thickness: 0.03, gradient: true }; break;
    case 'bar': e = { type: 'bar', value: name, ...range, rect: [x - 0.2 * ux, y - 0.015 * uy, 0.4 * ux, 0.03 * uy] }; break;
    case 'sparkline': e = { type: 'sparkline', value: name, rect: [x - 0.25 * ux, y - 0.08 * uy, 0.5 * ux, 0.16 * uy], color: 'accent', fill: 'accent/25' }; break;
    case 'text': e = { type: 'text', text: `{${name}${d.decimals ? `:${d.decimals}` : ''}}${unit ? ` ${unit}` : ''}`, pos: [x, y], size: 0.06 }; break;
    default: e = { type: 'value', value: name, pos: [x, y], size: 0.12, ...range, ...(d.decimals ? { decimals: d.decimals } : {}), ...(unit ? { unit } : {}), ...(label ? { label } : {}) };
  }
  const r4b = (/** @type {number} */ v) => Math.round(v * 10000) / 10000;
  if (Array.isArray(e.rect)) e.rect = e.rect.map(r4b);
  return e;
}

/**
 * Binds element `e` to `name`, suiting its range, unit and decimals to the
 * value (`d`, from bindDefaults); a graph keeps an automatic range.
 * @param {any} e @param {string} name @param {{ unit?: string, decimals?: number, min?: number, max?: number }} d
 */
export function bindTo(e, name, d) {
  if (!isObj(e)) return;
  if (e.type === 'text') { e.text = `{${name}${d.decimals ? `:${d.decimals}` : ''}}${d.unit ? ` ${d.unit === '°C' ? '°' : d.unit}` : ''}`; return; }
  e.value = name;
  if (e.type !== 'sparkline' && typeof d.min === 'number' && typeof d.max === 'number') { e.min = d.min; e.max = d.max; }
  if (e.type === 'value') {
    const unit = String(d.unit || '');
    if (unit) e.unit = unit === '°C' && String(e.unit || '').startsWith('°') ? e.unit : unit === '°C' ? '°' : unit;
    else delete e.unit;
    if (d.decimals) e.decimals = d.decimals; else delete e.decimals;
  }
}

/**
 * Copies of elements to paste: moved by `step` (fractions) when pasted where
 * they came from, so they don't hide the originals; their groups only if this
 * layout has them.
 * @param {any[]} copies @param {any} layout @param {boolean} same  Pasted into the layout they came from.
 */
export function pasteCopies(copies, layout, same, step = 0.03) {
  const groups = new Set((Array.isArray(layout?.groups) ? layout.groups : []).map((g) => g?.name));
  return copies.filter(isObj).map((c) => {
    const e = clone(c);
    if (same) moveBy(e, step, step);
    if (e.group && !groups.has(e.group)) delete e.group;
    return e;
  });
}

/**
 * The colour of the highest threshold `v` is above (strictly), as the service
 * picks it, or null.
 * @param {unknown} rules @param {unknown} v
 */
export function thresholdColor(rules, v) {
  if (!Array.isArray(rules) || typeof v !== 'number' || !Number.isFinite(v)) return null;
  let best = null;
  for (const r of rules) if (isObj(r) && typeof r.above === 'number' && v > r.above && (!best || r.above > best.above)) best = r;
  return best ? best.color : null;
}

/* ─── What the service draws, for the designer's drawing (crates/candela-lcd/src/render) ─── */

/** `[r, g, b, a]` (0 to 255) of a CSS colour `#rrggbb` or `#rrggbbaa`; black for anything else. @param {string} css */
export function rgbaOf(css) {
  const x = parseHex(css);
  if (!x) return [0, 0, 0, 0];
  return [1, 3, 5].map((i) => parseInt(x.hex.slice(i, i + 2), 16)).concat(Math.round(x.alpha * 255));
}

/** `[r, g, b, a]` as CSS. @param {number[]} c */
export const cssOf = (c) => withAlpha(`#${c.slice(0, 3).map((v) => v.toString(16).padStart(2, '0')).join('')}`, c[3] / 255);

/**
 * The colour at `t` (0 to 1) of colour stops `stops` (`[{ pos, color }]`, CSS
 * colours, in order), mixed between the two around it as the service mixes them
 * (`color_at`); `fallback` without stops.
 * @param {{ pos: number, color: string }[]} stops @param {number} t @param {string} fallback
 */
export function colorAt(stops, t, fallback) {
  if (!stops.length) return fallback;
  if (t <= num(stops[0].pos)) return stops[0].color;
  for (let i = 1; i < stops.length; i++) {
    const [a, b] = [stops[i - 1], stops[i]];
    if (t <= num(b.pos)) {
      const k = clamp((t - num(a.pos)) / Math.max(1e-6, num(b.pos) - num(a.pos)), 0, 1);
      const [ca, cb] = [rgbaOf(a.color), rgbaOf(b.color)];
      return cssOf(ca.map((v, j) => Math.round(v + (cb[j] - v) * k)));
    }
  }
  return stops[stops.length - 1].color;
}

/**
 * The size of a value's unit and the gap before it, as fractions of the digits'
 * size: a degree sign rides high and a little closer (`unit_size`).
 * @param {string} unit @param {unknown} gap  The element's own gap, if it has one.
 */
export function unitSize(unit, gap) {
  const [u, g] = String(unit).startsWith('°') ? [0.5, 0.03] : [0.42, 0.05];
  return { size: u, gap: typeof gap === 'number' && Number.isFinite(gap) ? gap : g };
}

/** A number with `decimals` places, `--` without one, never `-0` (`format_number`). @param {unknown} v @param {number} decimals */
export function formatNumber(v, decimals) {
  if (typeof v !== 'number' || !Number.isFinite(v)) return '--';
  const s = v.toFixed(clamp(Math.trunc(num(decimals)), 0, 20));
  return /^-[0.]+$/.test(s) ? s.slice(1) : s;
}

const WEEKDAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

/**
 * The date and time fields of text (`{time}`, `{date.month:3}`, see
 * crates/candela-lcd/src/render/time.rs) at `now`, written as this browser
 * writes them (a 12-hour clock, the month first), for fillTemplate().
 * @param {Date} now @param {{ twelve?: boolean, monthFirst?: boolean }} [how]
 * @returns {Record<string, string>}
 */
export function timeFields(now, how = {}) {
  const twelve = how.twelve ?? new Intl.DateTimeFormat(undefined, { hour: 'numeric' }).resolvedOptions().hourCycle?.startsWith('h1') ?? false;
  const monthFirst = how.monthFirst ?? /^\D*1\D+2/.test(new Date(2000, 0, 2).toLocaleDateString());
  const h = now.getHours(), m = String(now.getMinutes()).padStart(2, '0');
  const hour = (t12) => (t12 ? String(h % 12 || 12) : String(h).padStart(2, '0'));
  const weekday = WEEKDAYS[(now.getDay() + 6) % 7], month = MONTHS[now.getMonth()];
  const day = String(now.getDate());
  /** @type {Record<string, string>} */
  const out = {};
  for (const [opt, t12] of [['', twelve], ['12', true], ['24', false]]) {
    const k = opt ? `:${opt}` : '';
    out[`time${k}`] = `${hour(t12)}:${m}`;
    out[`time.hour${k}`] = hour(t12);
    out[`time.ampm${k}`] = t12 ? (h < 12 ? 'AM' : 'PM') : '';
  }
  out['time.minute'] = m;
  out['time.second'] = String(now.getSeconds()).padStart(2, '0');
  out.date = monthFirst ? `${weekday.slice(0, 3)}, ${month.slice(0, 3)} ${day}` : `${weekday.slice(0, 3)} ${day} ${month.slice(0, 3)}`;
  out['date.day'] = day;
  out['date.year'] = String(now.getFullYear());
  out['date.weekday'] = weekday;
  out['date.month'] = month;
  for (let n = 1; n <= 9; n++) { out[`date.weekday:${n}`] = weekday.slice(0, n); out[`date.month:${n}`] = month.slice(0, n); }
  return out;
}

/** The numbers of the clock values rings, bars and values can show (`field_value`). @param {Date} now */
export const timeValues = (now) => ({
  'time.hour': now.getHours(), 'time.minute': now.getMinutes(), 'time.second': now.getSeconds(),
  'date.day': now.getDate(), 'date.month': now.getMonth() + 1, 'date.year': now.getFullYear(),
});

/** Zoom and text size a screen accepts (`ZOOM_RANGE`, `TEXT_SCALE_RANGE`). */
export const ZOOM_RANGE = [0.5, 2], TEXT_RANGE = [0.5, 2.5];

/**
 * Element `e` as a screen with zoom `z` and text size `t` (1 = as designed)
 * shows it: zoomed around the middle, text grown by `t` on top (`Layout::scaled`).
 * @param {any} e @param {number} z @param {number} t
 */
export function scaledElement(e, z, t) {
  if (!isObj(e) || (z === 1 && t === 1)) return e;
  const out = clone(e);
  const at = (/** @type {any} */ p) => (Array.isArray(p) ? [0.5 + (num(p[0]) - 0.5) * z, 0.5 + (num(p[1]) - 0.5) * z] : p);
  const rect = (/** @type {any} */ r) => (Array.isArray(r) ? [0.5 + (num(r[0]) - 0.5) * z, 0.5 + (num(r[1]) - 0.5) * z, num(r[2]) * z, num(r[3]) * z] : r);
  const size = (/** @type {any} */ v) => (typeof v === 'number' ? Math.min(v * z, 2) : v);
  const textSize = (/** @type {any} */ v) => (typeof v === 'number' ? Math.min(v * z * t, 2) : v);
  const looks = () => {
    if (isObj(out.plate)) {
      if (typeof out.plate.padding === 'number') out.plate.padding = Math.min(out.plate.padding * z * t, 1);
      if (typeof out.plate.corner === 'number') out.plate.corner = Math.min(out.plate.corner * z * t, 1);
      if (typeof out.plate.border_width === 'number') out.plate.border_width = Math.min(out.plate.border_width * z, 1);
    }
    if (isObj(out.shadow) && Array.isArray(out.shadow.offset)) out.shadow.offset = out.shadow.offset.map((/** @type {number} */ o) => clamp(num(o) * z * t, -0.2, 0.2));
  };
  switch (out.type) {
    case 'ring': out.center = at(out.center); out.radius = size(out.radius); out.thickness = size(out.thickness); break;
    case 'bar': case 'image': out.rect = rect(out.rect); break;
    case 'value': case 'text': out.pos = at(out.pos); out.size = textSize(out.size); out.max_width = size(out.max_width); looks(); break;
    case 'sparkline': out.rect = rect(out.rect); out.line_width = size(out.line_width); break;
    case 'circle': out.center = at(out.center); out.radius = size(out.radius); out.stroke_width = size(out.stroke_width); break;
    case 'rect': out.rect = rect(out.rect); out.stroke_width = size(out.stroke_width); if (typeof out.corner === 'number') out.corner *= z; break;
    case 'clock': out.center = at(out.center); out.radius = size(out.radius); out.width = size(out.width); break;
    case 'particles': out.center = at(out.center); out.radius = size(out.radius); if (typeof out.spread === 'number') out.spread = Math.min(out.spread * z, 2); out.size = size(out.size); break;
    default: break;
  }
  return out;
}

const TIME_NAMES = ['time', 'time.ampm', 'time.hour', 'time.minute', 'time.second', 'date', 'date.weekday', 'date.day', 'date.month', 'date.year'];
/** Whether `name` is a date or time field rather than a signal. @param {string} name */
export const isTimeName = (name) => TIME_NAMES.includes(name);

/**
 * `text` with its date and time fields filled in from `fields` (timeFields()),
 * the others left for fillTemplate().
 * @param {string} text @param {Record<string, string>} fields
 */
export function fillTime(text, fields) {
  return String(text ?? '').replace(/(\{\{)|\{\s*([a-z.]+)\s*(?::\s*([^}]*?)\s*)?\}/g, (all, esc, name, opt) => {
    if (esc || !isTimeName(name)) return all;
    const v = opt ? fields[`${name}:${opt}`] ?? fields[name] : fields[name];
    return (v ?? '').replace(/[{}]/g, (c) => c + c);
  });
}

/**
 * The least span of a graph's own range, as the service draws it (render/mod.rs, least_span): its `min_span`, else 5
 * for a temperature, 10 for a percentage and a tenth of the value otherwise.
 * @param {any} e @param {number} latest
 */
function leastSpan(e, latest) {
  if (typeof e.min_span === 'number' && Number.isFinite(e.min_span)) return Math.max(0, e.min_span);
  const name = String(e.value ?? '');
  if (/(temp|hotspot)$/.test(name)) return 5;
  if (/(load|\.fan)$/.test(name)) return 10;
  return Math.abs(latest) / 10;
}

/**
 * A sparkline's points in pixels, as the screen draws them: the newest at the
 * right edge, one step per sample of `samples`, the range `min`..`max` or that of
 * the values shown. Fewer than two values: none.
 * @param {number[]} values  Oldest first.
 * @param {{ x: number, y: number, w: number, h: number, line: number }} r  Its rectangle and line width, in pixels.
 * @param {{ samples?: number, min?: number | null, max?: number | null }} e
 * @returns {number[][]}
 */
export function sparkPoints(values, r, e) {
  const n0 = Math.max(2, Math.round(Number(e.samples) || 60));
  const pts = values.filter((v) => typeof v === 'number' && Number.isFinite(v)).slice(-n0);
  if (pts.length < 2) return [];
  let lo = typeof e.min === 'number' ? e.min : Math.min(...pts);
  let hi = typeof e.max === 'number' ? e.max : Math.max(...pts);
  const span = leastSpan(e, pts[pts.length - 1]);
  if (hi - lo < span) {
    const low = typeof e.min === 'number', high = typeof e.max === 'number';
    if (!low && !high) { const mid = (lo + hi) / 2; lo = mid - span / 2; hi = mid + span / 2; } else if (!high) hi = lo + span;
    else if (!low) lo = hi - span;
  }
  if (Math.abs(hi - lo) < 1e-6) { lo -= 1; hi += 1; }
  const step = r.w / (n0 - 1), inner = Math.max(1, r.h - r.line), n = pts.length;
  return pts.map((v, i) => [r.x + r.w - (n - 1 - i) * step, r.y + r.line / 2 + inner * (1 - clampUnit((v - lo) / (hi - lo)))]);
}

const clampUnit = (/** @type {number} */ f) => Math.min(1, Math.max(0, f));

/**
 * The two ends of a linear gradient across `(x, y, w, h)` along `angle` (as in CSS:
 * 0 towards the top, 90 towards the right), from corner to corner as the screen draws it.
 * @returns {number[]}  x1, y1, x2, y2
 */
export function gradientEnds(x, y, w, h, angle) {
  const a = (angle * Math.PI) / 180;
  const [dx, dy] = [Math.sin(a), -Math.cos(a)];
  const len = Math.abs(w * dx) + Math.abs(h * dy);
  const [cx, cy] = [x + w / 2, y + h / 2];
  return [cx - (dx * len) / 2, cy - (dy * len) / 2, cx + (dx * len) / 2, cy + (dy * len) / 2];
}
