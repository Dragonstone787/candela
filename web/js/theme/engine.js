// @ts-check
// Candela's theme engine (docs/develop/themes.md): a VS Code colour
// theme in, Candela's colour roles out. Pure functions without the DOM, so the
// page (js/theme/apply.js) and the Node tests (test/theme-engine.test.js) run the
// same code.
//
// A theme is a VS Code colour theme as the service stores it: { name, type,
// colors, palette }, where `palette` is the colours the service harvested from
// the theme's colors, tokenColors and semanticTokenColors ([{ hex, count,
// syntax }]). `resolve(theme)` gives every role's CSS value, where each came
// from, which colours were nudged to stay readable, and the contrast report.

import { ROLES, SHADOWS } from './roles.js';

/** @typedef {{ r: number, g: number, b: number, a: number }} Rgba sRGB 0..1 and alpha 0..1. */
/** @typedef {{ hex: string, count?: number, syntax?: boolean }} PaletteEntry */
/**
 * @typedef {object} Theme
 * @property {string} [name]
 * @property {string} [type] "dark", "light", "hc" or "hcLight" (VS Code's "vs", "vs-dark", "hc-black", "hc-light" too)
 * @property {Record<string, string>} [colors] VS Code workbench keys and Candela's own `candela.*` keys
 * @property {PaletteEntry[]} [palette] the harvested palette, when the service sent it
 * @property {{ settings?: { foreground?: string }, scope?: string | string[] }[]} [tokenColors]
 * @property {Record<string, string | { foreground?: string }>} [semanticTokenColors]
 */
/**
 * @typedef {object} Swatch A colour of the palette.
 * @property {Rgba} color
 * @property {string} hex
 * @property {number} count how often the theme uses it
 * @property {boolean} syntax whether it colours code (token, semantic, terminal or chart colours)
 * @property {number} l OKLCH lightness
 * @property {number} chroma OKLCH chroma
 * @property {number} h OKLCH hue, degrees
 * @property {boolean} neutral
 * @property {string} family "neutral", "red", "orange", "yellow", "green", "cyan", "blue", "purple" or "pink"
 */
/** @typedef {{ neutrals: Swatch[], chromatic: Swatch[], all: Swatch[] }} Palette */
/** @typedef {{ role: string, key: string, from: number, to: number, snapped?: string }} Nudge */
/** @typedef {{ fg: string, bg: string, ratio: number, target: number, was?: number, moved?: string }} Pair */
/**
 * @typedef {object} Resolved
 * @property {string} name
 * @property {boolean} dark
 * @property {boolean} hc
 * @property {Record<string, string>} roles every role's CSS value, the two shadows included
 * @property {Record<string, string>} from where each role came from, in words
 * @property {Nudge[]} nudges colours moved to stay readable
 * @property {Pair[]} pairs the contrast report: each pair that matters and its ratio
 * @property {Palette} palette
 * @property {string[]} lighting LED colours from the theme (most used hues, round the colour wheel)
 */

/* ───────────── Colour maths: sRGB, OKLab/OKLCH, WCAG contrast ───────────── */

const clamp = (/** @type {number} */ x, /** @type {number} */ a, /** @type {number} */ b) => Math.min(b, Math.max(a, x));

/**
 * '#rgb', '#rgba', '#rrggbb', '#rrggbbaa', 'rgb(…)' or 'rgba(…)' → a colour, or null.
 * @param {unknown} s @returns {Rgba | null}
 */
export function parse(s) {
  if (typeof s !== 'string') return null;
  const t = s.trim();
  let m = /^#([0-9a-f]{3,8})$/i.exec(t);
  if (m) {
    let h = m[1];
    if (h.length === 3 || h.length === 4) h = [...h].map((c) => c + c).join('');
    if (h.length !== 6 && h.length !== 8) return null;
    const n = (/** @type {number} */ i) => parseInt(h.slice(i, i + 2), 16) / 255;
    return { r: n(0), g: n(2), b: n(4), a: h.length === 8 ? n(6) : 1 };
  }
  m = /^rgba?\(([^)]+)\)$/i.exec(t);
  if (m) {
    const parts = m[1].split(/[\s,/]+/).filter(Boolean);
    const p = parts.map((x, i) => (x.endsWith('%') ? (i < 3 ? 2.55 : 0.01) * Number(x.slice(0, -1)) : Number(x)));
    if (p.length < 3 || p.length > 4 || p.some((x) => !Number.isFinite(x))) return null;
    return { r: clamp(p[0], 0, 255) / 255, g: clamp(p[1], 0, 255) / 255, b: clamp(p[2], 0, 255) / 255, a: p.length > 3 ? clamp(p[3], 0, 1) : 1 };
  }
  return null;
}
const hex2 = (/** @type {number} */ x) => Math.round(clamp(x, 0, 1) * 255).toString(16).padStart(2, '0');
/** '#rrggbb' (alpha left out). @param {Rgba} c */
export const hex = (c) => `#${hex2(c.r)}${hex2(c.g)}${hex2(c.b)}`;
/** '#rrggbbaa', the service's form. @param {Rgba} c */
export const hexa = (c) => `${hex(c)}${hex2(c.a)}`;
/** A colour at an alpha, as CSS: 'rgb(r g b / a)'. @param {Rgba} c @param {number} a */
export const rgba = (c, a) => `rgb(${Math.round(c.r * 255)} ${Math.round(c.g * 255)} ${Math.round(c.b * 255)} / ${+a.toFixed(3)})`;
/** A colour as CSS: hex when opaque. @param {Rgba} c */
export const css = (c) => (c.a >= 0.999 ? hex(c) : rgba(c, c.a));

const lin = (/** @type {number} */ x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4);
const delin = (/** @type {number} */ x) => (x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055);

/** @param {Rgba} c */
function oklab(c) {
  const r = lin(c.r), g = lin(c.g), b = lin(c.b);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return {
    L: 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    a: 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    b: 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  };
}
/** @param {{ L: number, a: number, b: number }} lab @returns {Rgba} */
function fromLab({ L, a, b }) {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return {
    r: delin(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
    g: delin(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
    b: delin(-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s),
    a: 1,
  };
}
/** OKLCH of a colour: lightness 0..1, chroma, hue in degrees. @param {Rgba} c */
export function lch(c) {
  const { L, a, b } = oklab(c);
  let h = (Math.atan2(b, a) * 180) / Math.PI;
  if (h < 0) h += 360;
  return { l: L, c: Math.hypot(a, b), h };
}
/** A colour rounded to 8 bits a channel, as hex() writes it: every colour the engine
    makes is measured as it will be written, so rounding can't take a pair below its target. @param {Rgba} c @returns {Rgba} */
const quantize = (c) => ({ r: Math.round(clamp(c.r, 0, 1) * 255) / 255, g: Math.round(clamp(c.g, 0, 1) * 255) / 255, b: Math.round(clamp(c.b, 0, 1) * 255) / 255, a: c.a });
const inGamut = (/** @type {Rgba} */ c) => [c.r, c.g, c.b].every((x) => x >= -0.0005 && x <= 1.0005);
const clip = (/** @type {Rgba} */ c) => ({ r: clamp(c.r, 0, 1), g: clamp(c.g, 0, 1), b: clamp(c.b, 0, 1), a: 1 });
/**
 * OKLCH → sRGB, the chroma reduced until it fits the gamut.
 * @param {number} l @param {number} C @param {number} h @returns {Rgba}
 */
export function fromLch(l, C, h) {
  const L = clamp(l, 0, 1);
  const at = (/** @type {number} */ cc) => fromLab({ L, a: cc * Math.cos((h * Math.PI) / 180), b: cc * Math.sin((h * Math.PI) / 180) });
  const c = at(C);
  if (inGamut(c)) return quantize(clip(c));
  let lo = 0, hi = C;
  for (let i = 0; i < 24; i++) {
    const mid = (lo + hi) / 2;
    if (inGamut(at(mid))) lo = mid; else hi = mid;
  }
  return quantize(clip(at(lo)));
}
const lum = (/** @type {Rgba} */ c) => 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
/** WCAG contrast ratio of two opaque colours, 1..21. @param {Rgba} x @param {Rgba} y */
export function contrast(x, y) {
  const a = lum(x), b = lum(y);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}
/** A colour with alpha laid over an opaque one. @param {Rgba} fg @param {Rgba} bg @returns {Rgba} */
export const over = (fg, bg) => quantize({ r: fg.r * fg.a + bg.r * (1 - fg.a), g: fg.g * fg.a + bg.g * (1 - fg.a), b: fg.b * fg.a + bg.b * (1 - fg.a), a: 1 });
/** Mixed in OKLab: t = 0 gives x, 1 gives y. @param {Rgba} x @param {Rgba} y @param {number} t */
export function mix(x, y, t) {
  const p = oklab(x), q = oklab(y);
  return quantize(clip(fromLab({ L: p.L + (q.L - p.L) * t, a: p.a + (q.a - p.a) * t, b: p.b + (q.b - p.b) * t })));
}
/** ΔE in OKLab. @param {Rgba} x @param {Rgba} y */
export const dist = (x, y) => { const p = oklab(x), q = oklab(y); return Math.hypot(p.L - q.L, p.a - q.a, p.b - q.b); };
const hueGap = (/** @type {number} */ a, /** @type {number} */ b) => { const d = Math.abs(a - b) % 360; return d > 180 ? 360 - d : d; };
/** The same hue and chroma at another lightness (chroma trimmed to fit). @param {Rgba} c @param {number} l */
const withL = (c, l) => { const p = lch(c); return fromLch(l, p.c, p.h); };
const WHITE = { r: 1, g: 1, b: 1, a: 1 };
const BLACK = { r: 0, g: 0, b: 0, a: 1 };

/**
 * Moves `c`'s lightness away from the backgrounds until it reaches `target`
 * against all of them, keeping its hue: up on dark backgrounds, down on light.
 * @param {Rgba} c @param {Rgba[]} bgs @param {number} target
 */
export function nudge(c, bgs, target) {
  const worst = (/** @type {Rgba} */ x) => Math.min(...bgs.map((b) => contrast(x, b)));
  const from = worst(c);
  if (from >= target) return { color: c, from, to: from, steps: 0 };
  const p = lch(c);
  const ls = bgs.map((b) => lch(b).l);
  const up = (Math.max(...ls) + Math.min(...ls)) / 2 < 0.6;
  let best = c, steps = 0;
  for (let l = p.l; up ? l <= 1 : l >= 0; l += up ? 0.005 : -0.005) {
    steps++;
    best = fromLch(l, p.c, p.h);
    if (worst(best) >= target) break;
  }
  return { color: best, from, to: worst(best), steps };
}

/* ───────────── 1. Harvest the palette ───────────── */

/** Under this OKLCH chroma a colour is a neutral (Catppuccin's tinted greys included). */
const NEUTRAL_CHROMA = 0.05;

/** The hue family of an OKLCH hue. @param {number} h */
export function family(h) {
  if (h < 40 || h >= 350) return 'red';
  if (h < 70) return 'orange';
  if (h < 115) return 'yellow';
  if (h < 165) return 'green';
  if (h < 215) return 'cyan';
  if (h < 275) return 'blue';
  if (h < 320) return 'purple';
  return 'pink';
}
export const FAMILIES = ['neutral', 'red', 'orange', 'yellow', 'green', 'cyan', 'blue', 'purple', 'pink'];

/**
 * The theme's palette: its harvested `palette` when it has one, else every opaque
 * colour (alpha ≥ 0.85) of its colors, tokenColors and semanticTokenColors, those
 * within ΔE 0.02 merged and counted. Neutrals sorted dark to light, the others by hue.
 * @param {Theme} theme @returns {Palette}
 */
export function harvest(theme) {
  /** @type {{ color: Rgba, count: number, syntax: boolean, sources: string[] }[]} */
  const groups = [];
  if (Array.isArray(theme.palette)) {
    for (const p of theme.palette) {
      const c = parse(p && p.hex);
      if (c) groups.push({ color: { ...c, a: 1 }, count: Math.max(1, Number(p.count) || 1), syntax: !!p.syntax, sources: [] });
    }
  } else {
    /** @type {{ c: Rgba, source: string }[]} */
    const found = [];
    const add = (/** @type {unknown} */ value, /** @type {string} */ source) => {
      const c = parse(value);
      if (c && c.a >= 0.85) found.push({ c: { ...c, a: 1 }, source });
    };
    for (const [k, v] of Object.entries(theme.colors || {})) add(v, k);
    for (const t of theme.tokenColors || []) {
      const fg = t && t.settings && t.settings.foreground;
      if (fg) add(fg, `token:${[].concat(t.scope || 'default')[0]}`);
    }
    for (const [k, v] of Object.entries(theme.semanticTokenColors || {})) add(typeof v === 'string' ? v : v && v.foreground, `semantic:${k}`);
    for (const f of found) {
      const g = groups.find((x) => dist(x.color, f.c) < 0.02);
      if (g) { g.count++; if (g.sources.length < 6) g.sources.push(f.source); } else groups.push({ color: f.c, count: 1, syntax: false, sources: [f.source] });
    }
    for (const g of groups) g.syntax = g.sources.some((s) => /^(token:|semantic:|terminal\.|charts\.)/.test(s));
  }
  /** @type {Swatch[]} */
  const all = groups.map((g) => {
    const p = lch(g.color);
    const neutral = p.c < NEUTRAL_CHROMA;
    return { color: g.color, hex: hex(g.color), count: g.count, syntax: g.syntax, l: p.l, chroma: p.c, h: p.h, neutral, family: neutral ? 'neutral' : family(p.h) };
  });
  return {
    neutrals: all.filter((g) => g.neutral).sort((a, b) => a.l - b.l),
    chromatic: all.filter((g) => !g.neutral).sort((a, b) => a.h - b.h),
    all,
  };
}

/* ───────────── 2. Roles ───────────── */

// ROLES and SHADOWS (roles.js): every colour role in a fixed order, and the
// two shadows a theme sets with them.
export { ROLES, SHADOWS };
/** Roles that are layers over others, so their colours may be translucent. */
export const LAYERS = new Set(['scrim', 'hover', 'press', 'accent-soft', 'accent-line', 'ok-soft', 'ok-line', 'warn-soft', 'warn-line', 'bad-soft', 'bad-line', 'grid', 'stage-hover', 'led-rim']);
/** Roles an accent from outside the theme sets, whatever the theme says of them. */
const ACCENT_ROLES = new Set(['accent', 'on-accent', 'accent-text', 'accent-soft', 'accent-line', 'focus', 'stage-selection', 'stage-hover']);
/** Roles always derived from others: a theme's own key for them is not offered in the parts editor. */
export const DERIVED = new Set(['scrim', 'press', 'accent-soft', 'accent-line', 'ok-soft', 'ok-line', 'warn-soft', 'warn-line', 'bad-soft', 'bad-line', 'on-ok', 'on-warn', 'on-bad']);

/** Candela role ← VS Code keys, the first one present that fits wins (plan section 6.3). */
export const MAP = {
  canvas: ['editor.background'],
  nav: ['sideBar.background', 'activityBar.background'],
  'surface-1': ['editorWidget.background', 'panel.background', 'sideBar.background'],
  'surface-2': ['input.background', 'dropdown.background'],
  'surface-3': ['list.inactiveSelectionBackground', 'list.activeSelectionBackground'],
  popover: ['menu.background', 'editorWidget.background', 'quickInput.background'],
  hover: ['list.hoverBackground', 'toolbar.hoverBackground'],
  text: ['foreground', 'editor.foreground'],
  'text-2': ['descriptionForeground'],
  'text-3': ['input.placeholderForeground', 'disabledForeground'],
  line: ['panel.border', 'sideBar.border', 'editorGroup.border', 'widget.border'],
  'line-strong': ['input.border', 'dropdown.border', 'contrastBorder'],
  focus: ['focusBorder'],
  accent: ['button.background', 'activityBarBadge.background', 'progressBar.background', 'focusBorder', 'textLink.foreground', 'list.highlightForeground'],
  'on-accent': ['button.foreground', 'activityBarBadge.foreground'],
  'accent-text': ['textLink.foreground', 'list.highlightForeground', 'focusBorder'],
  ok: ['testing.iconPassed', 'terminal.ansiGreen', 'gitDecoration.addedResourceForeground', 'charts.green'],
  warn: ['editorWarning.foreground', 'list.warningForeground', 'terminal.ansiYellow', 'charts.yellow'],
  bad: ['errorForeground', 'editorError.foreground', 'list.errorForeground', 'terminal.ansiRed', 'charts.red'],
  grid: ['charts.lines'],
};
/** Chart series: charts.* first, then the terminal's ANSI colours, then the palette. */
export const SERIES_KEYS = ['charts.blue', 'charts.orange', 'charts.green', 'charts.purple', 'charts.yellow', 'charts.red',
  'terminal.ansiBlue', 'terminal.ansiCyan', 'terminal.ansiGreen', 'terminal.ansiYellow', 'terminal.ansiMagenta', 'terminal.ansiRed'];
const STATUS_HUE = { ok: 145, warn: 75, bad: 25 };
/** The lightness a colour needs to read as itself: [dark themes], [light themes]. */
const BAND = { status: [[0.68, 0.9], [0.42, 0.62]], series: [[0.62, 0.92], [0.4, 0.66]] };
/** Kinds of reading on dashboard cards and the hue families they prefer, in order. */
const TILE_FAMILIES = {
  temperature: ['orange', 'red', 'yellow'], load: ['accent'], fan: ['cyan', 'blue', 'green'],
  power: ['yellow', 'orange'], clock: ['blue', 'purple', 'cyan'], game: ['purple', 'pink', 'red'],
};
/** The hue a kind of reading goes towards: when the theme has none for it that fits, and when its colour turns away from a state's (power: a yellow-green). */
const TILE_HUE = { temperature: 50, load: 255, fan: 205, power: 122, clock: 290, game: 345 };
/** Closer than this (OKLab) to OK, warning or bad, a card's colour reads as that state. */
const LIKE_STATE = 0.04;
/** How strong the tints are: Candela Light and Dark's own (css/tokens.css). */
const TINT = {
  dark: { 'accent-soft': 0.14, 'accent-line': 0.5, 'ok-soft': 0.1, 'warn-soft': 0.1, 'bad-soft': 0.1, hover: 0.05, press: 0.09 },
  light: { 'accent-soft': 0.1, 'accent-line': 0.45, 'ok-soft': 0.09, 'warn-soft': 0.09, 'bad-soft': 0.08, hover: 0.045, press: 0.08 },
};
const SHADOW = {
  dark: { 'shadow-pop': '0 8px 32px rgb(0 0 0 / 0.45), 0 0 0 1px var(--line)', 'shadow-drag': '0 6px 16px rgb(0 0 0 / 0.4)' },
  light: { 'shadow-pop': '0 8px 24px rgb(17 18 20 / 0.12), 0 0 0 1px var(--line)', 'shadow-drag': '0 4px 12px rgb(17 18 20 / 0.14)' },
};

/**
 * Candela's own keys in a theme's `colors`, one per role. VS Code ignores them, so
 * a Candela theme still loads there. Any other role is `candela.<role>`.
 * @type {Record<string, string>}
 */
export const OWN = {
  canvas: 'candela.canvas', nav: 'candela.nav.background',
  'surface-1': 'candela.surface1', 'surface-2': 'candela.surface2', 'surface-3': 'candela.surface3', popover: 'candela.popover.background',
  text: 'candela.text', 'text-2': 'candela.text2', 'text-3': 'candela.text3', line: 'candela.line', 'line-strong': 'candela.lineStrong', focus: 'candela.focus',
  accent: 'candela.accent', 'on-accent': 'candela.accent.foreground', 'accent-text': 'candela.accent.text',
  ok: 'candela.status.ok', warn: 'candela.status.warn', bad: 'candela.status.bad',
  stage: 'candela.stage.background', 'stage-grid': 'candela.stage.grid', 'stage-selection': 'candela.stage.selection',
  'ill-plate': 'candela.drawing.plate', 'ill-body': 'candela.drawing.body', 'ill-detail': 'candela.drawing.detail', 'ill-stroke': 'candela.drawing.stroke',
  'ill-screen': 'candela.drawing.screen', 'ill-diffuser': 'candela.drawing.diffuser',
  'led-off': 'candela.led.off', 'led-backdrop': 'candela.led.backdrop',
};
for (let i = 1; i <= 8; i++) OWN[`series-${i}`] = `candela.chart.series${i}`;
for (let i = 1; i <= 6; i++) OWN[`tag-${i}`] = `candela.stage.tag${i}`;
for (const k of Object.keys(TILE_FAMILIES)) OWN[`tile-${k}`] = `candela.tile.${k}`;
/** The `candela.*` key of a role. @param {string} role */
export const ownKey = (role) => OWN[role] || `candela.${role}`;

/** @param {Record<string, string>} colors @param {string[]} keys */
function pick(colors, keys) {
  for (const k of keys) {
    const c = parse(colors[k]);
    if (c && c.a > 0.02) return { c, key: k };
  }
  return null;
}

/**
 * Resolves a theme to Candela's roles.
 * @param {Theme} theme
 * @param {object} [opts]
 * @param {'standard'|'high'} [opts.contrast] high: 7 : 1 for text, as a high-contrast theme
 * @param {boolean} [opts.nudges] false: keep the theme's own colours where they don't read,
 *   except status colours and text on the accent, which carry warnings
 * @param {string} [opts.accent] an accent from outside the theme: a colour (Windows' accent,
 *   the lighting's) or "graphite" (ink)
 * @param {string} [opts.accentFrom] where that accent came from, in words
 * @returns {Resolved}
 */
export function resolve(theme, opts = {}) {
  let r = resolveAt(theme, opts, 0);
  // On a background of medium lightness there's no room to make OK, warning and
  // bad readable and keep their hues: they end as nearly the same white or black.
  // Then the background and the cards move away from the middle, as far as needed.
  if (opts.nudges === false || statesApart(r) >= STATES_APART) return r;
  const first = r;
  for (let shift = SHIFT_STEP; shift <= SHIFT_MAX + 1e-9; shift += SHIFT_STEP) {
    r = resolveAt(theme, opts, shift);
    if (statesApart(r) >= STATES_APART) break;
  }
  const C = (/** @type {Resolved} */ x, /** @type {string} */ role) => /** @type {Rgba} */ (parse(x.roles[role]));
  const was = contrast(C(first, 'text'), C(first, 'canvas'));
  r.nudges.push({ role: 'canvas', key: first.from.canvas, from: was, to: contrast(C(r, 'text'), C(r, 'canvas')) });
  const moved = 'moved so that the status colours differ';
  const own = first.from.canvas;
  r.from.canvas = own.endsWith(')') ? `${own.slice(0, -1)}, ${moved})` : `${own} (${moved})`;
  r.pairs.push({ fg: 'text', bg: 'canvas', ratio: contrast(C(r, 'text'), C(r, 'canvas')), target: r.hc ? 7 : 4.5, was, moved: 'canvas' });
  return r;
}

/** How far apart OK, warning and bad must be (OKLab), so that they don't look the same. */
export const STATES_APART = 0.06;
/** How far the background moves at a time (OKLCH lightness), and at most. */
const SHIFT_STEP = 0.02;
const SHIFT_MAX = 0.4;

/** The smallest distance between OK, warning and bad. @param {Resolved} r */
export function statesApart(r) {
  const [ok, warn, bad] = ['ok', 'warn', 'bad'].map((s) => /** @type {Rgba} */ (parse(r.roles[s])));
  return Math.min(dist(ok, warn), dist(ok, bad), dist(warn, bad));
}

/**
 * resolve() with the canvas `shift` further from the middle of the lightness
 * scale: darker for a dark theme, lighter for a light one.
 * @param {Theme} theme @param {Parameters<typeof resolve>[1]} opts @param {number} shift @returns {Resolved}
 */
function resolveAt(theme, opts = {}, shift) {
  const colors = theme.colors || {};
  const type = String(theme.type || '').toLowerCase();
  const hc = type.startsWith('hc') || opts.contrast === 'high';
  const keepOwn = opts.nudges === false;
  const pal = harvest(theme);
  /** @type {Record<string, { c?: Rgba, css?: string, from: string }>} */
  const out = {};
  /** @type {Nudge[]} */
  const report = [];
  /** @type {Pair[]} */
  const pairs = [];
  const worstOf = (/** @type {Rgba} */ x, /** @type {Rgba[]} */ bgs) => Math.min(...bgs.map((b) => contrast(x, b)));
  /**
   * A contrast nudge, then a snap to the theme's own colour when one is that close
   * and passes (Catppuccin's placeholder grey lands on its own "overlay 2").
   * With nudges off it only measures, unless the role must stay readable. The
   * accent isn't snapped: the theme's own accent, moved, reads as itself.
   * @param {Rgba} c @param {Rgba[]} bgs @param {number} target @param {boolean} [always] @param {boolean} [snap]
   */
  const readable = (c, bgs, target, always = false, snap = true) => {
    if (keepOwn && !always) { const r = worstOf(c, bgs); return { color: c, from: r, to: r, steps: 0, snapped: undefined }; }
    const n = nudge(c, bgs, target);
    if (!n.steps || !snap) return { ...n, snapped: undefined };
    const near = pal.all.filter((g) => dist(g.color, n.color) < 0.045 && worstOf(g.color, bgs) >= target)
      .sort((a, b) => dist(a.color, n.color) - dist(b.color, n.color))[0];
    return near ? { ...n, color: near.color, to: worstOf(near.color, bgs), snapped: near.hex } : { ...n, snapped: undefined };
  };
  const set = (/** @type {string} */ role, /** @type {Rgba} */ c, /** @type {string} */ from) => { out[role] = { c, from }; };
  const T = { text: hc ? 7 : 4.5, ui: 3 };
  // An accent from outside takes the place of the theme's own, Candela's keys for it
  // included (T3 Code's themes have them all).
  const outside = opts.accent && opts.accent !== 'graphite' ? parse(opts.accent) : null;
  // Candela's own key for a role: opaque, except for the roles that are layers.
  const own = (/** @type {string} */ role) => { const c = outside && ACCENT_ROLES.has(role) ? null : parse(colors[ownKey(role)]); return c ? (LAYERS.has(role) ? c : { ...c, a: 1 }) : null; };
  const solid = (/** @type {Rgba} */ c, /** @type {Rgba} */ bg) => (c.a < 1 ? over(c, bg) : c);

  // Canvas.
  const base = pick(colors, MAP.canvas);
  const lightType = type === 'vs' || type === 'light' || type.includes('light');
  let canvas = base ? (base.c.a < 1 ? over(base.c, lightType ? WHITE : BLACK) : base.c) : (lightType ? WHITE : { r: 0x1e / 255, g: 0x1e / 255, b: 0x1e / 255, a: 1 });
  let canvasFrom = base ? base.key : 'derived';
  let dark = lch(canvas).l < 0.6;
  // Light themes: a white editor would give white cards on white. When a slightly
  // darker colour is mapped elsewhere (side bar, panel), it becomes the canvas and
  // the white the cards.
  /** @type {{ c: Rgba, key: string } | null} */
  let cards = null;
  if (!dark && base && lch(canvas).l > 0.98) {
    const alt = pick(colors, ['sideBar.background', 'panel.background', 'editorGroupHeader.tabsBackground']);
    if (alt && alt.c.a >= 0.99 && lch(alt.c).l < lch(canvas).l - 0.008 && lch(alt.c).l > lch(canvas).l - 0.06) {
      cards = { c: canvas, key: base.key };
      canvas = alt.c; canvasFrom = `${alt.key} (the cards take ${base.key})`;
    }
  }
  const ownCanvas = own('canvas');
  if (ownCanvas) { canvas = ownCanvas; canvasFrom = ownKey('canvas'); dark = lch(canvas).l < 0.6; cards = null; }
  if (shift) { canvas = withL(canvas, clamp(lch(canvas).l + (dark ? -shift : shift), 0, 1)); cards = null; }
  set('canvas', canvas, canvasFrom);
  const cL = lch(canvas).l;
  /** Further from the canvas's end of the scale: lighter in dark themes, darker in light ones. */
  const raise = (/** @type {Rgba} */ c, /** @type {number} */ d) => withL(c, clamp(lch(c).l + (dark ? d : -d), 0, 1));

  // Surfaces. Each level: Candela's key, then the mapped VS Code key, then a palette
  // neutral in the level's window, then derived. Dark themes get lighter as the
  // surfaces rise; light themes have white cards (surface-1) with wells and
  // selections (surface-2, -3) a little darker.
  //   [role, measured from, lowest ΔL, highest ΔL, derived ΔL]  (+ = lighter)
  const LEVELS = dark
    ? [['surface-1', 'canvas', 0.012, 0.075, 0.03], ['surface-2', 'surface-1', 0.012, 0.05, 0.03],
      ['surface-3', 'surface-2', 0.012, 0.09, 0.035], ['popover', 'surface-1', 0, 0.09, 0.04]]
    : [['surface-1', 'canvas', 0.005, 0.06, 0.03], ['surface-2', 'surface-1', -0.025, 0, -0.008],
      ['surface-3', 'surface-1', -0.08, -0.02, -0.045], ['popover', 'surface-1', -0.005, 0.02, 0]];
  for (const [role, ref, lo, hi, d] of /** @type {[string, string, number, number, number][]} */ (LEVELS)) {
    const rL = lch(out[ref].c).l;
    const fits = (/** @type {Rgba} */ c) => { const dl = lch(c).l - rL; return dl >= lo - 0.002 && dl <= hi + 0.002; };
    const mine = own(role);
    if (mine) { set(role, mine, ownKey(role)); continue; }
    if (role === 'surface-1' && cards) { set(role, cards.c, cards.key); continue; }
    const m = pick(colors, MAP[role]);
    if (m && fits(solid(m.c, canvas))) { set(role, solid(m.c, canvas), m.key); continue; }
    const why = m ? ` (${m.key} doesn't fit this level)` : '';
    const mid = rL + d;
    const n = pal.neutrals.filter((x) => fits(x.color)).sort((a, b) => Math.abs(a.l - mid) - Math.abs(b.l - mid))[0];
    if (n) { set(role, n.color, `palette ${n.hex}${why}`); continue; }
    set(role, withL(out[ref].c, clamp(rL + d, 0, 1)), `derived from ${ref}${why}`);
  }
  const s1 = out['surface-1'].c, s2 = out['surface-2'].c, s3 = out['surface-3'].c, pop = out.popover.c;

  // Navigation: the side bar's own colour, whichever way it goes.
  const nav = pick(colors, MAP.nav);
  const ownNav = own('nav');
  set('nav', ownNav || (nav ? solid(nav.c, canvas) : canvas), ownNav ? ownKey('nav') : nav ? nav.key : 'canvas');

  // Text levels: the mapped keys, nudged when they don't read.
  const textM = MAP.text.map((k) => ({ k, v: parse(colors[k]) })).filter((x) => x.v && x.v.a > 0.2)
    .map((x) => ({ key: x.k, c: solid(x.v, s1) })).sort((a, b) => contrast(b.c, s1) - contrast(a.c, s1))[0];
  const text0 = own('text') || (textM ? textM.c : withL(canvas, dark ? 0.93 : 0.2));
  const textFrom = own('text') ? ownKey('text') : textM ? textM.key : 'derived';
  const tn = readable(text0, [canvas, s1, s2, s3, pop], T.text);
  if (tn.steps) report.push({ role: 'text', key: textFrom, from: tn.from, to: tn.to, snapped: tn.snapped });
  set('text', tn.color, textFrom);
  for (const [role, t, bgs] of /** @type {[string, number, Rgba[]][]} */ ([['text-2', 0.3, [s1, s2, s3]], ['text-3', 0.42, [s1, s2]]])) {
    const m = pick(colors, MAP[role]);
    let c = own(role) || (m ? solid(m.c, s1) : null);
    let from = own(role) ? ownKey(role) : m ? m.key : '';
    // A "description" colour equal to the main text isn't a second level.
    if (c && !own(role) && dist(c, out.text.c) < 0.03) { c = null; from = `${m ? m.key : role} equals the text; `; }
    if (!c) {
      // A palette neutral between the text and the cards that reads.
      const target = lch(mix(out.text.c, s1, t)).l;
      const n = pal.neutrals.filter((x) => worstOf(x.color, bgs) >= T.text && dist(x.color, out.text.c) > 0.05 && (role !== 'text-3' || !out['text-2'] || dist(x.color, out['text-2'].c) > 0.03))
        .sort((a, b) => Math.abs(a.l - target) - Math.abs(b.l - target))[0];
      if (n && Math.abs(n.l - target) < 0.12) { c = n.color; from += `palette ${n.hex}`; } else { c = mix(out.text.c, s1, t); from += 'derived between text and cards'; }
    }
    const n = readable(c, bgs, T.text);
    if (n.steps) report.push({ role, key: from, from: n.from, to: n.to, snapped: n.snapped });
    set(role, n.color, from);
  }

  // Lines. Hairlines are quiet greys, 1.15–1.9 : 1 on the cards; a coloured border
  // (Dracula's purple panel border) is decoration, not a hairline. Control borders
  // are at least as visible as the hairlines. High-contrast themes keep their
  // borders, at 3 : 1.
  const greyIn = (/** @type {Rgba} */ bg, /** @type {number} */ lo, /** @type {number} */ hi, /** @type {number} */ near) => pal.neutrals
    .filter((x) => x.chroma < 0.04 && contrast(x.color, bg) >= lo && contrast(x.color, bg) <= hi)
    .sort((a, b) => Math.abs(a.l - near) - Math.abs(b.l - near))[0];
  const border = (/** @type {string} */ role, /** @type {string[]} */ keys, /** @type {Rgba} */ bg, /** @type {number} */ lo, /** @type {number} */ hi, /** @type {number} */ d) => {
    const mine = own(role);
    if (mine) return set(role, mine, ownKey(role));
    const m = pick(colors, keys);
    const c = m ? solid(m.c, bg) : null;
    if (hc) {
      const n = readable(c || out.text.c, [bg], 3);
      if (n.steps) report.push({ role, key: m ? m.key : 'text', from: n.from, to: n.to, snapped: n.snapped });
      return set(role, n.color, m ? m.key : 'text');
    }
    if (c && m && lch(c).c <= 0.06 && contrast(c, bg) >= lo && contrast(c, bg) <= hi) return set(role, c, m.key);
    const why = !c || !m ? '' : lch(c).c > 0.06 ? ` (${m.key} is a coloured border)` : contrast(c, bg) < lo ? ` (${m.key} is too faint)` : ` (${m.key} is too strong)`;
    const g = greyIn(bg, lo, hi, c && lch(c).c <= 0.06 ? lch(c).l : lch(raise(bg, d)).l);
    return g ? set(role, g.color, `palette ${g.hex}${why}`) : set(role, raise(bg, d), `derived${why}`);
  };
  border('line', MAP.line, s1, 1.15, 1.9, 0.075);
  border('line-strong', MAP['line-strong'], s2, Math.max(1.35, contrast(out.line.c, s1)), 3.5, dark ? 0.13 : 0.16);

  // Accent: the first mapped key that is coloured and isn't a status colour
  // (GitHub's green primary button is its "ok"; its accent is the blue of focus
  // and links).
  const isStatusHue = (/** @type {Rgba} */ c) => Object.values(STATUS_HUE).some((h) => hueGap(lch(c).h, h) < 18) && lch(c).c > 0.08;
  let acc = outside ? { ...outside, a: 1 } : own('accent');
  let accFrom = outside ? (opts.accentFrom || 'chosen in Appearance') : acc ? ownKey('accent') : '';
  /** @type {string[]} */
  const skipped = [];
  if (!acc) {
    /** @type {{ c: Rgba, k: string, status: boolean }[]} */
    const cands = [];
    for (const k of MAP.accent) {
      const v = parse(colors[k]);
      if (!v || v.a < 0.3) continue;
      const c = solid(v, s1);
      if (lch(c).c < 0.05) { skipped.push(`${k} is grey`); continue; }
      cands.push({ c, k, status: isStatusHue(c) });
    }
    // The first coloured key that isn't a status colour; a theme that is all green keeps green.
    const first = cands.find((x) => !x.status) || cands[0];
    if (first) {
      for (const x of cands) { if (x === first) break; skipped.push(`${x.k} is a status colour`); }
      acc = first.c; accFrom = first.k;
    }
  }
  if (!acc) {
    const top = pal.chromatic.filter((g) => g.chroma > 0.08 && !isStatusHue(g.color)).sort((a, b) => b.count - a.count)[0];
    if (top) { acc = top.color; accFrom = `palette ${top.hex} (most used)`; }
  }
  if (!acc) { acc = fromLch(dark ? 0.72 : 0.52, 0.15, 255); accFrom = 'derived'; }
  if (skipped.length) accFrom += ` (${skipped.join(', ')})`;
  const accN = readable(acc, [s1], T.ui, false, false);
  if (accN.steps) report.push({ role: 'accent', key: accFrom, from: accN.from, to: accN.to });
  acc = accN.color;
  set('accent', acc, accFrom);
  // Text on the accent: the theme's own when it reads, else white or the theme's
  // dark ink (its own dark button text, or the canvas made near-black).
  const onM = outside ? null : pick(colors, MAP['on-accent']);
  const ownOn = own('on-accent');
  const onTheme = ownOn || (onM ? solid(onM.c, acc) : null);
  const ink = onTheme && lch(onTheme).l < 0.4 ? onTheme : withL(canvas, 0.16);
  const blackOrWhite = (/** @type {Rgba} */ bg) => {
    const best = contrast(WHITE, bg) >= contrast(ink, bg) ? WHITE : ink;
    return contrast(best, bg) >= 4.5 ? best : contrast(WHITE, bg) >= contrast(BLACK, bg) ? WHITE : BLACK;
  };
  const onOk = onTheme && contrast(onTheme, acc) >= 4.5;
  const on = onOk && onTheme ? onTheme : blackOrWhite(acc);
  if (onTheme && !onOk) report.push({ role: 'on-accent', key: ownOn ? ownKey('on-accent') : onM ? onM.key : '', from: contrast(onTheme, acc), to: contrast(on, acc) });
  set('on-accent', on, onOk ? (ownOn ? ownKey('on-accent') : onM ? onM.key : '') : 'derived (black or white)');
  const atM = outside || own('accent-text') ? null : pick(colors, MAP['accent-text']);
  let at = own('accent-text') || (atM ? solid(atM.c, s1) : acc);
  let atFrom = own('accent-text') ? ownKey('accent-text') : atM ? atM.key : 'accent';
  if (lch(at).c < 0.05 && !own('accent-text')) { at = acc; atFrom = 'accent'; }
  const atN = readable(at, [s1, s2], T.text);
  if (atN.steps) report.push({ role: 'accent-text', key: atFrom, from: atN.from, to: atN.to, snapped: atN.snapped });
  set('accent-text', atN.color, atFrom);
  const fM = outside || own('focus') ? null : pick(colors, MAP.focus);
  const fColoured = fM && lch(solid(fM.c, s1)).c >= 0.05;
  const focus = own('focus') || (fM && fColoured ? solid(fM.c, s1) : out['accent-text'].c);
  const focusFrom = own('focus') ? ownKey('focus') : fM && fColoured ? fM.key : `accent-text${fM ? ` (${fM.key} is grey)` : ''}`;
  const fN = readable(focus, [canvas, s1, s2], 3);
  if (fN.steps) report.push({ role: 'focus', key: focusFrom, from: fN.from, to: fN.to, snapped: fN.snapped });
  set('focus', fN.color, focusFrom);

  // Status: the palette's nearest green, yellow/orange and red, in a lightness band
  // where the hue still reads as itself, so the meaning stays. Always readable.
  const band = (/** @type {'status'|'series'} */ kind) => BAND[kind][dark ? 0 : 1];
  const outBand = (/** @type {number} */ l, /** @type {number[]} */ [lo, hi]) => (l < lo ? lo - l : l > hi ? l - hi : 0);
  /** @type {Rgba[]} */
  const used = [];
  for (const role of /** @type {('bad'|'warn'|'ok')[]} */ (['bad', 'warn', 'ok'])) {
    const target = STATUS_HUE[role];
    const mine = own(role);
    /** @type {Rgba | null} */
    let best = null;
    let from = '';
    if (mine) { best = mine; from = ownKey(role); } else {
      /** @type {{ c: Rgba, from: string, bonus: number }[]} */
      const cands = [];
      MAP[role].forEach((key, i) => { const v = parse(colors[key]); if (v && v.a > 0.85) cands.push({ c: solid(v, s1), from: key, bonus: i === 0 ? 25 : 10 }); });
      for (const g of pal.chromatic) cands.push({ c: g.color, from: `palette ${g.hex}`, bonus: (g.syntax ? 2 : 0) + Math.min(4, Math.log2(g.count + 1)) });
      let bestScore = Infinity;
      for (const cand of cands) {
        const p = lch(cand.c);
        if (p.c < 0.06) continue;
        const gap = hueGap(p.h, target);
        if (gap > (role === 'warn' ? 40 : 30)) continue;
        if (used.some((u) => hueGap(lch(u).h, p.h) < 22)) continue;
        const nearAccent = lch(acc).c > 0.08 && hueGap(lch(acc).h, p.h) < 15 ? 15 : 0;
        const score = gap - cand.bonus - p.c * 30 + outBand(p.l, band('status')) * 120 + nearAccent;
        if (score < bestScore) { bestScore = score; best = cand.c; from = cand.from; }
      }
    }
    if (!best) { best = fromLch(dark ? 0.76 : 0.52, 0.14, target); from = 'derived (no fitting palette colour)'; }
    const n = readable(best, [canvas, s1], T.text, true);
    if (n.steps) report.push({ role, key: from, from: n.from, to: n.to, snapped: n.snapped });
    used.push(n.color);
    set(role, n.color, from);
  }

  // Chart series: distinct hues, the accent first. Each next colour is the one
  // farthest in hue from those taken, weighted towards the theme's main colours
  // (charts.* keys, colours it uses often); red comes late, it reads as "bad".
  /** @type {{ c: Rgba, from: string }[]} */
  const series = [{ c: readable(acc, [s1], 3, false, false).color, from: 'accent' }];
  /** @type {{ c: Rgba, from: string, w: number }[]} */
  const pool = [];
  for (const key of SERIES_KEYS) { const v = parse(colors[key]); if (v && v.a > 0.85) pool.push({ c: { ...v, a: 1 }, from: key, w: key.startsWith('charts.') ? 14 : 6 }); }
  for (const g of pal.chromatic) pool.push({ c: g.color, from: `palette ${g.hex}`, w: Math.min(10, 3 * Math.log2(g.count + 1)) });
  const usable = pool.filter((p) => lch(p.c).c >= 0.05 && outBand(lch(p.c).l, band('series')) < 0.06);
  while (series.length < 8) {
    let best = null, bestScore = -Infinity;
    for (const p of usable) {
      const ph = lch(p.c).h;
      const gapMin = Math.min(...series.map((s) => hueGap(lch(s.c).h, ph)));
      if (gapMin < (series.length < 6 ? 22 : 16) || series.some((s) => dist(s.c, p.c) < 0.07)) continue;
      const red = family(ph) === 'red' && series.length < 5 ? 40 : 0;
      const score = Math.min(gapMin, 60) + p.w - red - outBand(lch(p.c).l, band('series')) * 200;
      if (score > bestScore) { bestScore = score; best = p; }
    }
    if (!best) break;
    series.push({ c: readable(best.c, [s1], 3).color, from: best.from });
  }
  for (let i = series.length; i < 8; i++) {
    series.push({ c: readable(fromLch(dark ? 0.74 : 0.55, 0.13, (lch(series[0].c).h + i * 47) % 360), [s1], 3).color, from: 'derived' });
  }
  series.forEach((s, i) => set(`series-${i + 1}`, s.c, s.from));

  // Tints, overlays and tracks, from the roles above.
  const tint = TINT[dark ? 'dark' : 'light'];
  const tr = (/** @type {Rgba} */ c, /** @type {number} */ a, /** @type {string} */ from) => ({ css: rgba(c, a), from });
  out['accent-soft'] = tr(acc, tint['accent-soft'], 'accent');
  out['accent-line'] = tr(acc, tint['accent-line'], 'accent');
  for (const s of ['ok', 'warn', 'bad']) {
    const c = /** @type {Rgba} */ (out[s].c);
    out[`${s}-soft`] = tr(c, tint[`${s}-soft`], s);
    out[`${s}-line`] = tr(c, 0.35, s);
    out[`on-${s}`] = { c: blackOrWhite(c), from: 'derived (black or white)' };
  }
  const hov = own('hover') ? null : pick(colors, MAP.hover);
  out.hover = own('hover') ? { c: /** @type {Rgba} */ (own('hover')), from: ownKey('hover') }
    : hov && hov.c.a < 1 ? tr(hov.c, Math.min(hov.c.a, 0.5), hov.key) : tr(out.text.c, tint.hover, 'text');
  out.press = tr(out.text.c, tint.press, 'text');
  out.scrim = tr(BLACK, 0.35, 'derived');
  out.track = { c: s3, from: 'surface-3' };
  const gridM = pick(colors, MAP.grid);
  out.grid = gridM && gridM.c.a > 0.2 ? tr(gridM.c, Math.min(gridM.c.a, 0.35), gridM.key) : { c: out.line.c, from: 'line' };

  // Candela's parts. Scene editor: stage and grid from the neutrals (in dark themes
  // the darkest one near the canvas, in light ones a light one just under it).
  const neutralIn = (/** @type {Rgba} */ ref, /** @type {number} */ lo, /** @type {number} */ hi, /** @type {number} */ prefer) => {
    const rl = lch(ref).l;
    const inWin = (/** @type {Swatch} */ x) => x.l - rl >= lo && x.l - rl <= hi;
    const byPref = (/** @type {Swatch} */ a, /** @type {Swatch} */ b) => Math.abs(a.l - rl - prefer) - Math.abs(b.l - rl - prefer);
    return pal.neutrals.filter((x) => inWin(x) && x.chroma < 0.02).sort(byPref)[0] || pal.neutrals.filter(inWin).sort(byPref)[0];
  };
  const ownStage = own('stage');
  const st = ownStage ? null : (dark ? neutralIn(canvas, -0.12, -0.006, -0.04) : neutralIn(canvas, -0.06, -0.006, -0.02));
  const stage = ownStage || (st ? st.color : withL(canvas, clamp(cL - (dark ? 0.035 : 0.02), 0, 1)));
  out.stage = { c: stage, from: ownStage ? ownKey('stage') : st ? `palette ${st.hex}` : 'derived from the canvas' };
  const sL = lch(stage).l;
  const gr = neutralIn(stage, dark ? 0.04 : -0.12, dark ? 0.12 : -0.04, dark ? 0.07 : -0.07);
  out['stage-grid'] = { c: gr ? gr.color : withL(stage, clamp(sL + (dark ? 0.07 : -0.07), 0, 1)), from: gr ? `palette ${gr.hex}` : 'derived' };
  out['led-backdrop'] = { c: stage, from: 'stage' };
  out['stage-selection'] = { c: out.focus.c, from: 'focus' };
  out['stage-hover'] = tr(/** @type {Rgba} */ (out.focus.c), 0.35, 'focus');
  // Layer and zone tags: the accent hues, as the series.
  for (let i = 1; i <= 6; i++) out[`tag-${i}`] = { c: out[`series-${i}`].c, from: `series-${i}` };
  // Device drawings: body and stroke from the neutrals, details a soft accent.
  const plate = s1;
  const pL = lch(plate).l;
  const nb = dark ? neutralIn(plate, 0.02, 0.08, 0.045) : neutralIn(plate, -0.09, -0.025, -0.05);
  out['ill-plate'] = { c: withL(plate, clamp(pL + (dark ? 0.012 : -0.01), 0, 1)), from: 'surface-1' };
  out['ill-body'] = nb ? { c: nb.color, from: `palette ${nb.hex}` } : { c: withL(plate, clamp(pL + (dark ? 0.045 : -0.045), 0, 1)), from: 'derived' };
  const ns = dark ? neutralIn(plate, 0.16, 0.34, 0.24) : neutralIn(plate, -0.45, -0.22, -0.33);
  out['ill-stroke'] = ns ? { c: ns.color, from: `palette ${ns.hex}` } : { c: withL(plate, clamp(pL + (dark ? 0.24 : -0.33), 0, 1)), from: 'derived' };
  out['ill-detail'] = { c: mix(/** @type {Rgba} */ (out['ill-stroke'].c), acc, 0.3), from: 'stroke with 30 % accent' };
  out['ill-screen'] = { c: withL(canvas, dark ? Math.max(0.08, cL - 0.07) : 0.24), from: 'derived' };
  out['ill-diffuser'] = { c: withL(plate, clamp(pL + (dark ? 0.09 : -0.02), 0, 1)), from: 'derived' };
  const lo = dark ? neutralIn(plate, 0.14, 0.27, 0.2) : neutralIn(plate, -0.32, -0.16, -0.24);
  out['led-off'] = lo ? { c: lo.color, from: `palette ${lo.hex}` } : { c: withL(plate, clamp(pL + (dark ? 0.2 : -0.24), 0, 1)), from: 'derived' };
  out['led-rim'] = tr(dark ? WHITE : BLACK, dark ? 0.16 : 0.3, 'derived');
  // Dashboard cards: one palette hue per kind of reading, each kind its own hue,
  // and none that looks like OK, warning or bad ("Whole PC 595 W" is no warning):
  // such a colour turns its hue away from that state.
  const taken = [series[0].c];
  const states = /** @type {const} */ (['ok', 'warn', 'bad']).map((r) => ({ r, c: /** @type {Rgba} */ (out[r].c) }));
  const nearest = (/** @type {Rgba} */ c) => Math.min(...states.map((st) => dist(st.c, c)));
  /**
   * A colour that looks like a state turns its hue: the turn farthest from all
   * three, a small one and one towards the kind's own hue preferred.
   * @param {{ c: Rgba, from: string }} x @param {number} towards
   */
  const awayFromStates = (x, towards) => {
    if (nearest(x.c) >= LIKE_STATE) return x;
    const like = states.reduce((m, st) => (dist(st.c, x.c) < dist(m.c, x.c) ? st : m));
    const p = lch(x.c);
    const side = ((towards - lch(like.c).h + 540) % 360) - 180 >= 0 ? 1 : -1;
    let best = x, bestScore = -Infinity;
    for (const turn of [20, 30, 45, 60]) {
      for (const way of [side, -side]) {
        const c = readable(fromLch(p.l, Math.max(p.c, 0.1), (p.h + way * turn + 360) % 360), [s1], 3).color;
        const score = Math.min(nearest(c), 0.1) + (way === side ? 0.02 : 0) - turn / 3000;
        if (score > bestScore) { bestScore = score; best = { c, from: `${x.from}, turned from ${like.r}` }; }
      }
    }
    return best;
  };
  for (const [kind, fams] of Object.entries(TILE_FAMILIES)) {
    /** @type {{ c: Rgba, from: string } | null} */
    let got = null;
    for (const fam of fams) {
      if (fam === 'accent') { got = { c: series[0].c, from: 'accent' }; break; }
      const g = pal.chromatic.filter((x) => x.family === fam && x.chroma > 0.05 && outBand(x.l, band('series')) < 0.1 && !taken.some((t) => hueGap(lch(t).h, x.h) < 30))
        .sort((a, b) => b.count - a.count)[0];
      if (g) { got = { c: readable(g.color, [s1], 3).color, from: `palette ${g.hex} (${fam})` }; break; }
    }
    if (!got) {
      const s = series.find((x) => !taken.some((t) => hueGap(lch(t).h, lch(x.c).h) < 30));
      got = s ? { c: s.c, from: `series (${s.from})` }
        : { c: readable(fromLch(dark ? 0.76 : 0.54, 0.13, TILE_HUE[/** @type {keyof typeof TILE_HUE} */ (kind)]), [s1], 3).color, from: 'derived (no fitting palette colour)' };
    }
    if (kind !== 'load') got = awayFromStates(got, TILE_HUE[/** @type {keyof typeof TILE_HUE} */ (kind)]);
    taken.push(got.c);
    out[`tile-${kind}`] = got;
  }

  // Candela's own keys win over everything derived (series, parts, tiles included).
  // Text on the accent has had its own key above: where that doesn't read on the
  // accent, black or white took its place, and stays.
  for (const role of ROLES) {
    const mine = own(role);
    if (mine && role !== 'on-accent' && out[role].from !== ownKey(role)) out[role] = { c: mine, from: ownKey(role) };
  }

  // An accent of ink: graphite, as Candela has had it (css/tokens.css).
  if (opts.accent === 'graphite') {
    const ink = /** @type {Rgba} */ (out.text.c);
    out.accent = { c: ink, from: 'graphite (the text colour)' };
    out['on-accent'] = { c: canvas, from: 'graphite (the canvas)' };
    out['accent-text'] = { c: ink, from: 'graphite (the text colour)' };
    out['accent-soft'] = { css: out.hover.css || css(/** @type {Rgba} */ (out.hover.c)), from: 'graphite (hover)' };
    out['accent-line'] = { c: out['line-strong'].c, from: 'graphite (line-strong)' };
    out.focus = { c: ink, from: 'graphite (the text colour)' };
  }

  // "Lighting from the theme": the theme's colours as LED colours. An LED's
  // brightness is its strongest channel, so each colour is scaled in linear light
  // until that channel is full: dark colours from a light theme become bright,
  // pastels stay pastel, and hue and saturation stay the theme's. Hues closer than
  // 14° merge; the list runs round the colour wheel, so a gradient through it flows.
  const ledOf = (/** @type {Rgba} */ c) => {
    const m = Math.max(lin(c.r), lin(c.g), lin(c.b)) || 1;
    return { r: delin(lin(c.r) / m), g: delin(lin(c.g) / m), b: delin(lin(c.b) / m), a: 1 };
  };
  /** @type {Swatch[]} */
  const picked = [];
  for (const g of pal.chromatic.filter((x) => x.chroma > 0.06 && (x.syntax || x.count > 2)).sort((a, b) => b.count - a.count)) {
    if (picked.every((p) => hueGap(p.h, g.h) >= 14)) picked.push(g);
    if (picked.length === 8) break;
  }
  const lighting = picked.sort((a, b) => a.h - b.h).map((g) => hex(ledOf(g.color)));

  /** @type {Record<string, string>} */
  const roles = {};
  /** @type {Record<string, string>} */
  const from = {};
  for (const role of ROLES) {
    const v = out[role];
    roles[role] = v.css || css(/** @type {Rgba} */ (v.c));
    from[role] = v.from;
  }
  Object.assign(roles, SHADOW[dark ? 'dark' : 'light']);
  from['shadow-pop'] = from['shadow-drag'] = dark ? 'dark theme' : 'light theme';

  // The contrast report: every pair that matters, as the nudges above measured it.
  const was = new Map(report.map((r) => [r.role, r.from]));
  const C = (/** @type {string} */ role) => /** @type {Rgba} */ (parse(roles[role]));
  const check = (/** @type {string} */ fg, /** @type {string[]} */ bgs, /** @type {number} */ target) => {
    for (const bg of bgs) pairs.push({ fg, bg, ratio: contrast(C(fg), C(bg)), target, ...(was.has(fg) ? { was: was.get(fg) } : {}) });
  };
  check('text', ['canvas', 'surface-1', 'surface-2', 'surface-3', 'popover'], T.text);
  check('text-2', ['surface-1', 'surface-2', 'surface-3'], T.text);
  check('text-3', ['surface-1', 'surface-2'], T.text);
  check('accent-text', ['surface-1', 'surface-2'], T.text);
  for (const s of ['ok', 'warn', 'bad']) check(s, ['canvas', 'surface-1'], T.text);
  check('on-accent', ['accent'], 4.5);
  for (const s of ['ok', 'warn', 'bad']) check(`on-${s}`, [s], 4.5);
  check('accent', ['surface-1'], T.ui);
  check('focus', ['canvas', 'surface-1', 'surface-2'], T.ui);
  if (hc) { check('line', ['surface-1'], T.ui); check('line-strong', ['surface-2'], T.ui); }
  for (let i = 1; i <= 8; i++) check(`series-${i}`, ['surface-1'], T.ui);
  for (const k of Object.keys(TILE_FAMILIES)) check(`tile-${k}`, ['surface-1'], T.ui);

  return { name: theme.name || 'Theme', dark, hc, roles, from, nudges: report, pairs, palette: pal, lighting };
}

/* ───────────── 3. Themes the engine writes ───────────── */

/**
 * The VS Code workbench keys a theme should have so that it looks right in VS Code
 * and comes back to the same roles in Candela: the roles written back.
 * @param {Resolved} r @returns {Record<string, string>}
 */
export function workbench(r) {
  const R = (/** @type {string} */ role) => /** @type {Rgba} */ (parse(r.roles[role]));
  const h = (/** @type {string} */ role) => hexa(R(role)).replace(/ff$/, '');
  // A light theme whose canvas came from its side bar keeps its editor as the cards.
  const cards = /the cards take/.test(r.from.canvas || '');
  /** @type {Record<string, string>} */
  const k = {
    'editor.background': cards ? h('surface-1') : h('canvas'),
    'editor.foreground': h('text'),
    foreground: h('text'),
    descriptionForeground: h('text-2'),
    disabledForeground: h('text-3'),
    'input.placeholderForeground': h('text-3'),
    'sideBar.background': cards ? h('canvas') : h('nav'),
    'activityBar.background': h('nav'),
    'titleBar.activeBackground': h('nav'),
    'statusBar.background': h('nav'),
    'editorGroupHeader.tabsBackground': h('nav'),
    'tab.inactiveBackground': h('nav'),
    'tab.activeBackground': cards ? h('surface-1') : h('canvas'),
    'panel.background': cards ? h('surface-1') : h('canvas'),
    'terminal.background': cards ? h('surface-1') : h('canvas'),
    'editorWidget.background': h('surface-1'),
    'input.background': h('surface-2'),
    'dropdown.background': h('surface-2'),
    'list.inactiveSelectionBackground': h('surface-3'),
    'list.activeSelectionBackground': h('surface-3'),
    'list.activeSelectionForeground': h('text'),
    'menu.background': h('popover'),
    'quickInput.background': h('popover'),
    'list.hoverBackground': hexa(R('hover')),
    'panel.border': h('line'),
    'sideBar.border': h('line'),
    'editorGroup.border': h('line'),
    'widget.border': h('line'),
    'input.border': h('line-strong'),
    'dropdown.border': h('line-strong'),
    focusBorder: h('focus'),
    'button.background': h('accent'),
    'button.foreground': h('on-accent'),
    'activityBarBadge.background': h('accent'),
    'activityBarBadge.foreground': h('on-accent'),
    'progressBar.background': h('accent'),
    'textLink.foreground': h('accent-text'),
    'textLink.activeForeground': h('accent-text'),
    'list.highlightForeground': h('accent-text'),
    'testing.iconPassed': h('ok'),
    'gitDecoration.addedResourceForeground': h('ok'),
    'editorWarning.foreground': h('warn'),
    'list.warningForeground': h('warn'),
    errorForeground: h('bad'),
    'editorError.foreground': h('bad'),
    'list.errorForeground': h('bad'),
    'charts.foreground': h('text'),
  };
  // charts.lines gives a translucent grid; an opaque one is the line colour.
  if (R('grid').a < 0.999) k['charts.lines'] = hexa(R('grid'));
  if (r.hc) k.contrastBorder = h('line-strong');
  return k;
}

/** Roles the parts editor offers, by part, in the order Settings shows them; their names are pages/settings/theme-words.js's. */
export const PARTS = [
  { id: 'page', roles: ['canvas', 'nav', 'surface-1', 'surface-2', 'surface-3', 'popover', 'hover'] },
  { id: 'text', roles: ['text', 'text-2', 'text-3'] },
  { id: 'lines', roles: ['line', 'line-strong', 'focus'] },
  { id: 'accent', roles: ['accent', 'on-accent', 'accent-text'] },
  { id: 'status', roles: ['ok', 'warn', 'bad'] },
  { id: 'charts', roles: ['series-1', 'series-2', 'series-3', 'series-4', 'series-5', 'series-6', 'series-7', 'series-8', 'grid', 'track'] },
  { id: 'stage', roles: ['stage', 'stage-grid', 'stage-selection', 'tag-1', 'tag-2', 'tag-3', 'tag-4', 'tag-5', 'tag-6'] },
  { id: 'drawings', roles: ['ill-plate', 'ill-body', 'ill-detail', 'ill-stroke', 'ill-screen', 'ill-diffuser', 'led-off', 'led-backdrop'] },
  { id: 'tiles', roles: ['tile-temperature', 'tile-load', 'tile-fan', 'tile-power', 'tile-clock', 'tile-game'] },
];

/**
 * A theme from two colours, the background and the accent (Settings → Appearance,
 * "Make my own"): everything else derived, written as a VS Code theme with the
 * workbench keys, so it looks the same in VS Code.
 * @param {string} name @param {string} background @param {string} accent @returns {Theme}
 */
export function fromTwo(name, background, accent) {
  const bg = parse(background), ac = parse(accent);
  if (!bg || !ac) throw new Error('Two colours are needed.');
  const dark = lch(bg).l < 0.6;
  /** @type {Theme} */
  const seed = { name, type: dark ? 'dark' : 'light', colors: { 'editor.background': hex(bg), 'button.background': hex(ac), focusBorder: hex(ac) } };
  const r = resolve(seed);
  return { name, type: seed.type, colors: { ...workbench(r), ...syntaxColours(r) } };
}

/** Terminal and chart colours from the series, so code and charts in VS Code look like the theme. @param {Resolved} r */
function syntaxColours(r) {
  const byHue = (/** @type {string} */ fam) => {
    const c = [1, 2, 3, 4, 5, 6, 7, 8].map((i) => /** @type {Rgba} */ (parse(r.roles[`series-${i}`]))).find((x) => family(lch(x).h) === fam);
    return c ? hex(c) : null;
  };
  /** @type {Record<string, string>} */
  const k = {};
  const set = (/** @type {string} */ key, /** @type {string | null} */ v) => { if (v) k[key] = v; };
  set('charts.blue', byHue('blue')); set('charts.orange', byHue('orange')); set('charts.green', r.roles.ok);
  set('charts.purple', byHue('purple')); set('charts.yellow', r.roles.warn); set('charts.red', r.roles.bad);
  set('terminal.ansiGreen', r.roles.ok); set('terminal.ansiYellow', r.roles.warn); set('terminal.ansiRed', r.roles.bad);
  set('terminal.ansiBlue', byHue('blue')); set('terminal.ansiCyan', byHue('cyan')); set('terminal.ansiMagenta', byHue('pink') || byHue('purple'));
  return k;
}

/**
 * Syntax colours for VS Code from the roles, so code in an exported theme looks
 * like it. The theme's own token colours aren't kept when Candela imports a theme.
 * @param {Resolved} r
 */
function tokenColors(r) {
  const c = (/** @type {string} */ role) => hex(/** @type {Rgba} */ (parse(r.roles[role])));
  return [
    { scope: ['comment', 'punctuation.definition.comment'], settings: { foreground: c('text-3'), fontStyle: 'italic' } },
    { scope: ['keyword', 'storage', 'keyword.control'], settings: { foreground: c('series-5') } },
    { scope: ['string', 'string.quoted'], settings: { foreground: c('series-3') } },
    { scope: ['constant.numeric', 'constant.language', 'constant.character'], settings: { foreground: c('series-2') } },
    { scope: ['entity.name.function', 'support.function', 'meta.function-call'], settings: { foreground: c('series-1') } },
    { scope: ['entity.name.type', 'entity.name.class', 'support.type', 'support.class'], settings: { foreground: c('series-6') } },
    { scope: ['variable', 'meta.definition.variable'], settings: { foreground: c('text') } },
    { scope: ['punctuation', 'meta.brace'], settings: { foreground: c('text-2') } },
    { scope: ['invalid', 'invalid.illegal'], settings: { foreground: c('bad') } },
  ];
}

/**
 * A theme as a file for VS Code: its own colours, the workbench keys for roles it
 * lacks, Candela's own keys for the parts changed in Settings, and syntax colours.
 * The `candela` object (VS Code ignores it) keeps the palette and any custom CSS,
 * so the file comes back to Candela as it was.
 * @param {Theme} theme @param {object} [opts] @param {boolean} [opts.nudges] @param {string} [opts.css]
 */
export function toVsCode(theme, opts = {}) {
  const r = resolve(theme, { nudges: opts.nudges });
  const type = String(theme.type || '').toLowerCase();
  const vsType = type.startsWith('hc') ? (type.includes('light') ? 'hcLight' : 'hc') : r.dark ? 'dark' : 'light';
  /** @type {Record<string, string>} */
  const colors = { ...workbench(r) };
  for (const [k, v] of Object.entries(theme.colors || {})) {
    const c = parse(v);
    if (c) colors[k] = c.a >= 0.999 ? hex(c) : hexa(c);
  }
  const palette = r.palette.all.map((g) => ({ hex: g.hex, count: g.count, syntax: g.syntax }));
  /** @type {{ palette: PaletteEntry[], css?: string }} */
  const candela = { palette };
  if (opts.css) candela.css = opts.css;
  return {
    $schema: 'vscode://schemas/color-theme', name: theme.name || 'Candela theme', type: vsType, semanticHighlighting: true,
    colors, tokenColors: tokenColors(r), candela,
  };
}
