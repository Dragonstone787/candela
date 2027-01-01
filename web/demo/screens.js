// @ts-check
// What the PC's small screens show: a dashboard layout (docs/develop/api/lcd-layouts.md, Dashboard
// layouts) or a screen's own hardware monitor, drawn as an SVG picture with the
// values of the moment. The service draws JPEGs; to the website both are pictures.

import { fillTemplate } from '../js/lib/lcd.js';
import { colorCss, themeOf, thresholdColor } from '../js/lib/lcd-design.js';
import { backdropSvg, litLayout } from '../js/lib/lcd-lighting.js';
import { clamp, isObj, num } from '../js/lib/util.js';
import { SCREEN_FONT, SCREEN_FONT_DATA } from './screen-font.js';

/** @typedef {Record<string, number | undefined>} Values */
/**
 * What a screen reads at a moment (Readings.drawn): `now` for the numbers, which change now and
 * then so one can read them; `eased` for the gauges, which glide after them; `past` for the graphs;
 * `turned` for how far something has gone round that turns at `speed` a second.
 * @typedef {{ now: Values, eased: (name: string) => number | undefined, past: (name: string, ago: number) => number | undefined, turned: (what: string, speed: number) => number }} Source
 */

const esc = (/** @type {unknown} */ v) => String(v).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
/** An element; attributes without a value are left out. @param {string} name @param {Record<string, unknown>} attrs @param {string} [inside] */
const tag = (name, attrs, inside = '') => `<${name}${Object.entries(attrs).map(([k, v]) => (v === null || v === undefined ? '' : ` ${k}="${esc(typeof v === 'number' ? Math.round(v * 100) / 100 : v)}"`)).join('')}>${inside}</${name}>`;
/** Where an angle, clockwise from 12 o'clock, lands on a circle. @param {number} x @param {number} y @param {number} r @param {number} deg */
const on = (x, y, r, deg) => [x + r * Math.sin((deg * Math.PI) / 180), y - r * Math.cos((deg * Math.PI) / 180)];

/** The screens' own font in each picture, which can't use the page's. */
export const FONT_FACE = `<style>@font-face{font-family:"${SCREEN_FONT}";src:url(${SCREEN_FONT_DATA}) format("woff2")}</style>`;

/** The colour at `t` (0 to 1) of a list of stops, mixed between the two around it, as the renderer does (`color_at`). @param {any[]} stops @param {number} t @param {(c: unknown) => string} col */
export function colorAt(stops, t, col) {
  const list = stops.map((st) => ({ pos: num(st.pos), hex: col(st.color) }));
  const mix = (/** @type {string} */ a, /** @type {string} */ b, /** @type {number} */ k) => {
    const of = (/** @type {string} */ h) => [1, 3, 5, 7].map((i) => (i < h.length ? parseInt(h.slice(i, i + 2), 16) : 255));
    const [x, y] = [of(a), of(b)];
    const hex = x.map((v, i) => Math.round(v + (y[i] - v) * k).toString(16).padStart(2, '0')).join('');
    return `#${hex.endsWith('ff') ? hex.slice(0, 6) : hex}`;
  };
  if (!list.length) return col('accent');
  if (t <= list[0].pos) return list[0].hex;
  for (let i = 1; i < list.length; i++) if (t <= list[i].pos) return mix(list[i - 1].hex, list[i].hex, (t - list[i - 1].pos) / Math.max(list[i].pos - list[i - 1].pos, 1e-6));
  return list[list.length - 1].hex;
}

const two = (/** @type {number} */ n) => String(n).padStart(2, '0');
const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

/** The date and time words a text can hold. @param {Date} d @returns {Record<string, string | number>} */
const clockWords = (d) => ({
  time: `${two(d.getHours())}:${two(d.getMinutes())}`, 'time.hour': d.getHours(), 'time.minute': two(d.getMinutes()), 'time.second': two(d.getSeconds()), 'time.ampm': '',
  date: `${DAYS[d.getDay()].slice(0, 3)} ${d.getDate()} ${MONTHS[d.getMonth()].slice(0, 3)}`, 'date.weekday': DAYS[d.getDay()], 'date.day': d.getDate(), 'date.month': MONTHS[d.getMonth()], 'date.year': d.getFullYear(),
});

/** A text with its `{names}` filled in; its fallback when none of them has a value. @param {string} text @param {Values} values @param {Date} date @param {string} [fallback] */
function fill(text, values, date, fallback) {
  const words = clockWords(date), all = { ...values, ...words };
  const names = [...text.matchAll(/\{([^{}:]+)/g)].map((m) => m[1].trim());
  if (names.length && fallback !== undefined && names.every((n) => all[n] === undefined)) return fallback;
  return fillTemplate(text.replace(/\{(date\.(?:weekday|month)):3\}/g, (_, w) => String(words[w]).slice(0, 3)), all);
}

/**
 * A layout as an SVG picture.
 * @param {any} layout @param {{ width: number, height: number, round: boolean }} screen
 * @param {Source} source @param {Date} date @param {any} [lit]  The lighting's colours, as a screen's status says them (lib/lcd-lighting.js).
 */
export function drawLayout(layout, { width, height, round }, { now: values, eased, past, turned }, date, lit = null) {
  layout = litLayout(layout, lit);
  const theme = themeOf(layout), short = Math.min(width, height);
  const px = (/** @type {unknown} */ v) => num(v) * width, py = (/** @type {unknown} */ v) => num(v) * height, u = (/** @type {unknown} */ v) => num(v) * short;
  const col = (/** @type {unknown} */ c, fallback = 'transparent') => colorCss(c, theme, fallback);
  /** @type {string[]} */
  const defs = [], art = [];
  /** A gradient over a box. @param {any[]} stops @param {number} [angle]  CSS's. @param {any} [radial] */
  /** `track`: over a bar's whole track, the box set with `trackBox` (the filled part is smaller). */
  let trackBox = [0, 0, 1, 1];
  const gradient = (/** @type {any[]} */ stops, angle = 180, /** @type {any} */ radial = null, track = false) => {
    const id = `g${defs.length}`, a = (angle * Math.PI) / 180, x = Math.sin(a) / 2, y = -Math.cos(a) / 2;
    const inside = stops.map((s) => tag('stop', { offset: num(s.pos), 'stop-color': col(s.color) })).join('');
    const [bx, by, bw, bh] = trackBox;
    defs.push(radial ? tag('radialGradient', { id, cx: num(radial.center?.[0], 0.5), cy: num(radial.center?.[1], 0.5), r: num(radial.radius, 0.7) }, inside)
      : track ? tag('linearGradient', { id, gradientUnits: 'userSpaceOnUse', x1: bx + bw * (0.5 - x), y1: by + bh * (0.5 - y), x2: bx + bw * (0.5 + x), y2: by + bh * (0.5 + y) }, inside)
        : tag('linearGradient', { id, x1: 0.5 - x, y1: 0.5 - y, x2: 0.5 + x, y2: 0.5 + y }, inside));
    return `url(#${id})`;
  };
  /** How far along its range a value is, and the paint it has there. @param {any} e @param {boolean} [upright] */
  const filled = (e, upright = false) => {
    const v = eased(e.value) ?? values[e.value], lo = num(e.min), hi = num(e.max, 100), f = v === undefined ? 0 : clamp((v - lo) / (hi - lo || 1), 0, 1);
    const colors = Array.isArray(e.colors) && e.colors.length ? e.colors : [{ pos: 0, color: 'accent' }, ...(e.gradient ? [{ pos: 1, color: 'secondary' }] : [])];
    const over = thresholdColor(e.thresholds, v);
    // As the renderer: a gradient runs along the whole track (the filled part shows as much of it as the value
    // reaches), else the colour at the value, mixed between the stops around it.
    const along = !over && e.gradient && colors.length > 1;
    const paint = over ? col(over) : along && e.type !== 'ring' ? gradient(colors, upright ? 0 : 90, null, true) : colorAt(colors, f, col);
    return { f, paint, along, colors };
  };
  const arc = (/** @type {number} */ x, /** @type {number} */ y, /** @type {number} */ r, /** @type {number} */ from, /** @type {number} */ sweep) => {
    const s = clamp(sweep, -359.99, 359.99), [x0, y0] = on(x, y, r, from), [x1, y1] = on(x, y, r, from + s);
    return `M${x0.toFixed(2)} ${y0.toFixed(2)}A${r} ${r} 0 ${Math.abs(s) > 180 ? 1 : 0} ${s > 0 ? 1 : 0} ${x1.toFixed(2)} ${y1.toFixed(2)}`;
  };
  const corner = (/** @type {number} */ r) => (theme.corners === 'square' ? 0 : theme.corners === 'soft' ? Math.min(r, 0.015 * short) : r);
  /** @param {any} e @param {string} text @param {number} size @param {string} color @param {number} [y] @param {string} [unit] */
  const words = (e, text, size, color, y = py(e.pos?.[1]), unit = '') => {
    const font = e.font ?? theme.font, long = (text.length + unit.length * 0.5) * size * 0.56, room = e.max_width ? px(e.max_width) : Infinity, k = Math.min(1, room / long);
    // One font, as the renderer has: bold traces each letter with a thin line of its colour, condensed is 86 % wide.
    const x0 = px(e.pos?.[0]);
    const look = { x: x0, 'font-size': size * k, 'text-anchor': e.align === 'left' ? 'start' : e.align === 'right' ? 'end' : 'middle', 'font-style': font === 'italic' ? 'italic' : null,
      'stroke-width': font === 'bold' ? size * k * 0.045 : null, 'stroke-linejoin': font === 'bold' ? 'round' : null, transform: font === 'condensed' ? `translate(${x0 * 0.14} 0) scale(0.86 1)` : null };
    const inside = esc(text) + (unit ? tag('tspan', { 'font-size': size * k * 0.5, dx: unit.startsWith('°') ? 0 : size * 0.12, dy: unit.startsWith('°') ? -size * k * 0.2 : 0 }, esc(unit)) : '');
    const shade = col(e.shadow?.color ?? '#000000a0');
    if (isObj(e.shadow)) art.push(tag('text', { ...look, x: look.x + u(e.shadow.offset?.[0] ?? 0.006), y: y + size * k * 0.35 + u(e.shadow.offset?.[1] ?? 0.006), fill: shade, stroke: font === 'bold' ? shade : null }, inside));
    art.push(tag('text', { ...look, y: y + size * k * 0.35, fill: color, stroke: font === 'bold' ? color : null }, inside));
  };
  /** @type {Record<string, (e: any) => void>} */
  const draw = {
    ring(e) {
      const { f, paint, along, colors } = filled(e), [x, y, r, w] = [px(e.center?.[0]), py(e.center?.[1]), u(e.radius), u(e.thickness ?? 0.04)], from = num(e.start_angle, -135), sweep = num(e.sweep, 270);
      const cap = e.round_caps === false || theme.corners !== 'round' ? 'butt' : 'round', line = { fill: 'none', 'stroke-width': w, 'stroke-linecap': cap };
      art.push(tag('path', { d: arc(x, y, r, from, sweep), stroke: col(e.track ?? '#ffffff18'), ...line }));
      if (f <= 0.002) return;
      if (!along) { art.push(tag('path', { d: arc(x, y, r, from, sweep * f), stroke: paint, ...line })); return; }
      // The colours spread along the whole arc, as the renderer's sweep gradient: short pieces, each in the colour
      // of its place, the first and the last with the round ends; the filled arc shows as much of them as it covers.
      const id = `m${defs.length}`, n = Math.max(2, Math.ceil(Math.abs(sweep) / 3)), step = sweep / n;
      defs.push(tag('mask', { id }, tag('path', { d: arc(x, y, r, from, sweep * f), stroke: '#fff', ...line })));
      const pieces = Array.from({ length: n }, (_, i) => tag('path', { d: arc(x, y, r, from + step * i, step * (i < n - 1 ? 1.2 : 1)), stroke: colorAt(colors, (i + 0.5) / n, col), ...line,
        'stroke-linecap': i === 0 || i === n - 1 ? cap : 'butt' }));
      art.push(tag('g', { mask: `url(#${id})` }, pieces.join('')));
    },
    bar(e) {
      const [x, y, w, h] = [px(e.rect?.[0]), py(e.rect?.[1]), px(e.rect?.[2]), py(e.rect?.[3])], rx = corner((num(e.rounding, 1) * Math.min(w, h)) / 2);
      trackBox = [x, y, w, h];
      const { f, paint } = filled(e, e.vertical);
      art.push(tag('rect', { x, y, width: w, height: h, rx, fill: col(e.track ?? '#ffffff18') }));
      art.push(tag('rect', e.vertical ? { x, y: y + h * (1 - f), width: w, height: h * f, rx, fill: paint } : { x, y, width: w * f, height: h, rx, fill: paint }));
    },
    value(e) {
      const raw = values[e.value], v = raw === undefined ? undefined : raw * num(e.scale, 1), size = u(e.size ?? 0.1), y = py(e.pos?.[1]);
      words(e, `${e.prefix ?? ''}${v === undefined ? '--' : v.toFixed(clamp(num(e.decimals), 0, 6))}${e.suffix ?? ''}`, size, col(thresholdColor(e.thresholds, v) ?? e.color ?? 'text'), y, e.unit ?? '');
      if (e.label) words({ ...e, shadow: null }, e.label, size * 0.3, col(e.label_color ?? 'label'), y + size * (e.label_pos === 'below' ? 0.75 : -0.7));
    },
    text(e) { words(e, fill(e.text, values, date, e.fallback), u(e.size ?? 0.06), col(e.color ?? 'text')); },
    sparkline(e) {
      const [x, y, w, h] = [px(e.rect?.[0]), py(e.rect?.[1]), px(e.rect?.[2]), py(e.rect?.[3])], n = Math.min(60, num(e.samples, 60)), every = (num(e.samples, 60) * num(e.interval_ms, 1000)) / 1000 / (n - 1);
      // Always the same moments, so the line slides along instead of changing its shape: its ends are cut between two of them.
      const late = ((date.getTime() / 1000) % every) / every, was = Array.from({ length: n + 1 }, (_, i) => num(past(e.value, (n - i + late) * every)));
      // Without a range of its own it takes that of the values in view, and glides to the next one as they change.
      const glide = (/** @type {(...v: number[]) => number} */ of) => { const from = of(...was.slice(0, -1)); return from + (of(...was.slice(1)) - from) * late; };
      const lo = typeof e.min === 'number' ? e.min : glide(Math.min), hi = Math.max(typeof e.max === 'number' ? e.max : glide(Math.max), lo + 1);
      const cut = (/** @type {number} */ i) => was[i] + (was[i + 1] - was[i]) * late;
      const line = [[0, cut(0)], ...was.slice(1, n).map((v, i) => [i + 1 - late, v]), [n - 1, cut(n - 1)]].map(([i, v]) => `${(x + (w * i) / (n - 1)).toFixed(1)} ${(y + h * (1 - clamp((v - lo) / (hi - lo || 1), 0, 1))).toFixed(1)}`);
      if (e.fill) art.push(tag('path', { d: `M${x} ${y + h}L${line.join('L')}L${x + w} ${y + h}Z`, fill: col(e.fill) }));
      art.push(tag('path', { d: `M${line.join('L')}`, fill: 'none', stroke: col(thresholdColor(e.thresholds, was.at(-1)) ?? e.color ?? 'text'), 'stroke-width': u(e.line_width ?? 0.008), 'stroke-linejoin': 'round', 'stroke-linecap': 'round' }));
    },
    circle(e) { art.push(tag('circle', { cx: px(e.center?.[0]), cy: py(e.center?.[1]), r: u(e.radius), fill: col(e.fill, 'none'), stroke: e.stroke ? col(e.stroke) : null, 'stroke-width': u(e.stroke_width ?? 0.008) })); },
    rect(e) { art.push(tag('rect', { x: px(e.rect?.[0]), y: py(e.rect?.[1]), width: px(e.rect?.[2]), height: py(e.rect?.[3]), rx: corner(u(e.corner)), fill: e.stops?.length ? gradient(e.stops, num(e.angle, 180)) : col(e.fill, 'none'), stroke: e.stroke ? col(e.stroke) : null, 'stroke-width': u(e.stroke_width ?? 0.008) })); },
    clock(e) {
      const [x, y, r, w] = [px(e.center?.[0]), py(e.center?.[1]), u(e.radius), u(e.width ?? 0.02)];
      const line = (/** @type {number} */ deg, /** @type {number} */ from, /** @type {number} */ to, /** @type {number} */ wide, /** @type {string} */ color) => { const [x1, y1] = on(x, y, r * from, deg), [x2, y2] = on(x, y, r * to, deg); art.push(tag('line', { x1, y1, x2, y2, stroke: color, 'stroke-width': wide, 'stroke-linecap': 'round' })); };
      if (e.ticks) for (let i = 0; i < 60; i++) line(i * 6, i % 5 ? 0.95 : 0.88, 1, w * (i % 5 ? 0.25 : 0.5), col(e.ticks));
      line(((date.getHours() % 12) + date.getMinutes() / 60) * 30, 0, 0.52, w * 1.5, col(e.color ?? 'text'));
      line((date.getMinutes() + date.getSeconds() / 60) * 6, 0, 0.8, w, col(e.color ?? 'text'));
      if (e.second_color) line(date.getSeconds() * 6, 0, 0.9, w * 0.4, col(e.second_color));
    },
    particles(e) {
      const { f, paint } = filled(e), t = date.getTime() / 1000, gone = turned(`${e.value}:${e.speed}`, num(e.speed, 24) * (e.value ? 0.2 + 0.8 * f : 1)), [x, y, r] = [px(e.center?.[0]), py(e.center?.[1]), u(e.radius)];
      for (let i = 0; i < Math.min(200, num(e.count, 48)); i++) {
        const [cx, cy] = on(x, y, r + u(e.spread ?? 0.04) * Math.sin(i * 7.3), i * 137.5 + gone * (0.7 + 0.6 * ((i * 0.618) % 1)));
        art.push(tag('circle', { cx, cy, r: u(e.size ?? 0.008) * (0.4 + 0.6 * ((i * 0.37) % 1)), fill: e.colors?.length && !e.value ? col(e.colors[i % e.colors.length].color) : paint, opacity: 0.5 + 0.5 * Math.sin(t * 1.5 + i) ** 2 }));
      }
    },
  };
  const b = layout.background ?? {};
  const back = b.type === 'linear_gradient' ? gradient(b.stops ?? [], num(b.angle, 180)) : b.type === 'radial_gradient' ? gradient(b.stops ?? [], 0, b) : col(b.color ?? 'background');
  const hidden = new Set((layout.groups ?? []).filter((/** @type {any} */ g) => g.hidden || g.when === 'only').map((/** @type {any} */ g) => g.name));
  for (const e of layout.elements ?? []) if (!hidden.has(e.group)) draw[e.type]?.(e);
  if (round && layout.mask_round !== false) defs.push(tag('clipPath', { id: 'round' }, tag('circle', { cx: width / 2, cy: height / 2, r: short / 2 })));
  return tag('svg', { xmlns: 'http://www.w3.org/2000/svg', width, height, viewBox: `0 0 ${width} ${height}`, 'font-family': `"${SCREEN_FONT}", sans-serif` },
    `<defs>${FONT_FACE}${defs.join('')}</defs>${tag('rect', { width, height, fill: '#000' })}${tag('g', { 'clip-path': round && layout.mask_round !== false ? 'url(#round)' : null }, tag('rect', { width, height, fill: back }) + backdropSvg(layout, lit?.backdrop, width, height, num(lit?.amount), 'lit') + art.join(''))}`);
}

/** A screen's own hardware monitor as a layout: its slots under each other, or side by side on a wide screen. @param {any} monitor @param {{ width: number, height: number }} screen */
export function monitorLayout(monitor, { width, height }) {
  const slots = monitor?.slots ?? [], wide = width > height * 1.3, n = Math.max(1, slots.length), size = Math.min(width, height);
  const step = 0.8 / n;
  return {
    background: { type: 'linear_gradient', angle: 160, stops: [{ pos: 0, color: '#10141d' }, { pos: 1, color: '#05070b' }] },
    elements: [
      ...(wide ? [] : [{ type: 'text', text: 'HARDWARE MONITOR', pos: [0.5, 0.06], size: 0.05, color: 'label' }]),
      ...slots.flatMap((/** @type {any} */ s, /** @type {number} */ i) => {
        const mid = (wide ? 0.1 : 0.13) + step * (i + 0.5), pos = (/** @type {number} */ off) => (wide ? [mid, 0.5 + off * (size / height)] : [0.5, mid + off * (size / height)]);
        return [
          { type: 'rect', rect: wide ? [mid - step * 0.46, 0.15, step * 0.92, 0.7] : [0.06, mid - step * 0.44, 0.88, step * 0.88], corner: 0.03, fill: '#ffffff0a' },
          { type: 'text', text: s.label, pos: pos(-0.075), size: 0.048, color: 'accent' },
          { type: 'text', text: s.value, pos: pos(0.035), size: 0.12, color: 'text', max_width: wide ? step * 0.85 : 0.8, font: 'bold' },
        ];
      }),
    ],
  };
}
