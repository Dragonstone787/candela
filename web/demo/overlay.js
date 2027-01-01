// @ts-check
// The on-screen display's layers and groups as pictures, for its page and for "Show on
// screen" (docs/develop/api/on-screen-display.md). The service draws them with its own font
// (crates/candela-osd, layout.rs and scene.rs); here they are SVGs laid out by the same
// rules: rows of numbers or one line, the graph, the song, the volume and the cards.

import {
  BACKGROUNDS, backgroundOf, groupItems, groupKey, groupLook, layerRect, layerShowsFor, metricEntry, parentOf, placeables, resolvedStyle,
} from '../js/lib/osd.js';
import { clamp, isObj, num } from '../js/lib/util.js';
import { frameRate } from './game.js';
import { round } from './pc.js';
import { FONT_FACE } from './screens.js';
import { SCREEN_FONT } from './screen-font.js';

/** @typedef {Record<string, number | undefined>} Values */
/** What the picture shows besides the values. @typedef {{ song: { title: string, artist: string }, volume: { level: number, muted: boolean }, alerts?: { name: string, text: string }[] }} Now  `alerts`: those that are on; without it, made-up ones. */
/** A text's look. @typedef {{ color: string, size: number, bold: boolean }} Ink */
/** Something laid out, drawn at x and y in the size it gets. @typedef {{ w: number, h: number, draw: (x: number, y: number, w: number, h: number) => string, parts?: Part[] }} Piece */
/** @typedef {{ id: string, x: number, y: number, w: number, h: number }} Part */

const esc = (/** @type {unknown} */ v) => String(v).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
// The service draws the display in the screens' font, bold as a thin line of the text's colour around each letter.
const FONT = `"${SCREEN_FONT}", sans-serif`;
// Measured in it too, once the page has it: the file the screen designer loads as well (the page's rules allow no
// font from a data address; a picture's own one is no concern of theirs). Named from this file: the website's front
// page, which is not in the demo's folder, draws the display too.
if (typeof FontFace === 'function' && globalThis.document?.fonts) {
  const face = new FontFace(SCREEN_FONT, `url("${new URL('../fonts/barlow-semibold.ttf', import.meta.url)}")`, { weight: '400 700' });
  document.fonts.add(face);
  face.load().catch(() => {});
}

const pen = globalThis.OffscreenCanvas ? new OffscreenCanvas(1, 1).getContext('2d') : null;
/** How wide a text is; about, where nothing can measure it (the tests). @param {string} text @param {Ink} ink */
function wide(text, { size, bold }) {
  if (!pen) return [...text].reduce((w, c) => w + (/[ .,:ijl°|]/.test(c) ? 0.33 : /[A-Z%m]/.test(c) ? 0.72 : 0.6), 0) * size;
  pen.font = `${size}px ${FONT}`;
  return pen.measureText(text).width + (bold ? size * 0.045 : 0);
}

/* ─── Values ─── */

/** Frame time (ms) of the graph's point `i` steps ago: mostly even, now and then a stutter. @param {number} t @param {number} i */
function frameTime(t, i) {
  const n = Math.floor(t * 30) - i, x = Math.sin(n * 127.1) * 43758.5453, r = x - Math.floor(x);
  return (1000 / frameRate(n / 30)) * (0.92 + 0.16 * r + (n % 83 === 0 ? 0.75 : n % 83 === 1 ? 0.3 : 0));
}

/** The value of each built-in metric, its decimals and the widest number it keeps room for. @type {Record<string, [(v: Values, t: number) => number | undefined, number, string]>} */
const METRICS = {
  fps: [(v, t) => frameRate(t), 0, '888'], frame_time: [(v, t) => 1000 / frameRate(t), 1, '88.8'],
  fps_low_1: [(v, t) => frameRate(t) * 0.72, 0, '888'], fps_low_01: [(v, t) => frameRate(t) * 0.58, 0, '888'],
  frame_graph: [(v, t) => Math.max(...Array.from({ length: 120 }, (_, i) => frameTime(t, i))), 0, ''],
  gpu_temp: [(v) => v['gpu.temp'], 0, '88'], gpu_hotspot: [(v) => plus(v['gpu.temp'], 10.7), 0, '88'], gpu_load: [(v) => v['gpu.load'], 0, '100'],
  gpu_clock: [(v) => v['gpu.clock'], 0, '8888'], gpu_memory_clock: [() => 14001, 0, '8888'], gpu_power: [(v) => v['gpu.power'], 0, '888'],
  gpu_vram: [(v) => v['sensor:nvml/pci-1-0-0/vram_used'], 1, '88.8'], gpu_fan: [(v) => v['gpu.fan'], 0, '100'],
  cpu_temp: [(v) => v['cpu.temp'], 0, '88'], cpu_load: [(v) => v['cpu.load'], 0, '100'], cpu_clock: [(v) => v['cpu.clock'], 0, '8888'], cpu_power: [(v) => v['cpu.power'], 0, '888'],
  ram_used: [(v) => (v['mem.load'] ?? 0) * 0.64, 1, '88.8'],
};
const plus = (/** @type {number | undefined} */ v, /** @type {number} */ by) => (v === undefined ? undefined : v + by);
const number = (/** @type {number | undefined} */ v, /** @type {number} */ decimals) => (v === undefined || !Number.isFinite(v) ? '–' : v.toFixed(decimals));
/** Decimals of a signal that says none: fewer the larger it is. @param {number | undefined} v */
const usual = (v) => (v === undefined || Number.isInteger(v) || Math.abs(v) >= 100 ? 0 : Math.abs(v) >= 10 ? 1 : 2);

/* ─── Rows ─── */

const PITCH = 1.32, SMALL_TO_ROW = 17 / 12, LINE_PITCH = 1.28;
const GAP = { label: 10, cell: 12, unit: 2.5, lineLabel: 6, line: 18, cover: 10, cards: 6 };
const GRAPH = { height: 24, row: 32, inLine: 96 }, BAR = { row: 12, thick: 4, least: 140 };

/**
 * @typedef {object} Row
 * @property {string} [label] @property {Ink} [labelInk]
 * @property {{ value: string, widest: string, unit: string, ink: Ink, unitInk: Ink }[]} [cells]
 * @property {{ text: string, ink: Ink }} [text]
 * @property {{ lines: string[], ink: Ink }} [paragraph]
 * @property {{ part: number, ink: Ink }} [bar]
 * @property {{ heights: number[], ink: Ink }} [graph]
 */

/** The inks of a text style. @param {any} s */
const inks = (s) => {
  const bold = s.bold === true;
  return {
    label: { color: s.label_color, size: num(s.label_size, 12), bold }, value: { color: s.value_color, size: num(s.value_size, 17), bold },
    unit: { color: s.unit_color, size: num(s.label_size, 12), bold },
  };
};

/** The rows of a layer of values. @param {any} layer @param {any} osd @param {Values} values @param {number} t @returns {Row[]} */
function metricRows(layer, osd, values, t) {
  /** @type {Row[]} */
  const rows = [];
  let group = '';
  for (const m of layer.metrics) {
    const e = metricEntry(m, osd.metrics);
    if (e.kind === 'other') continue;
    const [read, decimals, widest] = e.kind === 'builtin' ? METRICS[e.def.id] ?? [() => undefined, 0, ''] : [(/** @type {Values} */ v) => v[e.signal], 0, '8888'];
    const v = read(values, t), ink = inks(resolvedStyle(osd.settings.style, e.style, e.rules, v));
    if (e.kind === 'builtin' && e.def.id === 'frame_graph') {
      const mean = 1000 / frameRate(t);
      rows.push({ graph: { ink: ink.value, heights: Array.from({ length: 120 }, (_, i) => clamp(frameTime(t, 119 - i) / (2 * mean), 0, 1)) } });
      group = '';
      continue;
    }
    const row = e.kind === 'builtin' ? e.def.row : '';
    if (!row || group !== row || e.label) rows.push({ label: e.label || (e.kind === 'signal' ? e.signal : row), labelInk: ink.label, cells: [] });
    group = row;
    const known = e.kind === 'signal' ? osd.signals.find((/** @type {any} */ s) => s.name === e.signal) : null;
    rows.at(-1)?.cells?.push({ value: number(v, e.kind === 'signal' ? e.decimals ?? usual(v) : decimals), widest, unit: e.kind === 'signal' ? e.unit ?? known?.unit ?? '' : e.def.unit, ink: ink.value, unitInk: ink.unit });
  }
  return rows;
}

/** A text over at most `most` lines. @param {string} text @param {Ink} ink @param {number} width @param {number} most @returns {Row} */
function paragraph(text, ink, width, most) {
  /** @type {string[]} */
  const lines = [];
  for (const word of text.split(' ')) {
    const longer = lines.length ? `${lines.at(-1)} ${word}` : word;
    if (lines.length && wide(longer, ink) <= width) lines[lines.length - 1] = longer;
    else if (lines.length === most) { lines[most - 1] += ' …'; break; } else lines.push(word);
  }
  return { paragraph: { lines, ink } };
}

/** A block of rows without its plate. @param {Row[]} rows @param {{ line?: boolean, cover?: boolean }} [how] @returns {Piece} */
function block(rows, { line = false, cover = false } = {}) {
  const tall = (/** @type {Row} */ r) => {
    const label = r.label ? (r.labelInk?.size ?? 0) * SMALL_TO_ROW : 0;
    if (r.paragraph) return Math.round(r.paragraph.ink.size * LINE_PITCH) * r.paragraph.lines.length;
    if (r.bar) return BAR.row;
    if (r.graph) return GRAPH.row;
    return Math.round(Math.max(label, r.text?.ink.size ?? 0, ...(r.cells ?? []).map((c) => c.ink.size)) * PITCH);
  };
  /** @type {((x: number, y: number) => string)[]} */
  const art = [];
  const write = (/** @type {number} */ x, /** @type {number} */ base, /** @type {string} */ text, /** @type {Ink} */ ink, end = false) => art.push((dx, dy) => `<text x="${round(x + dx, 0.1)}" y="${round(base + dy, 0.1)}" font-size="${round(ink.size, 0.1)}" fill="${esc(ink.color)}"${ink.bold ? ` stroke="${esc(ink.color)}" stroke-width="${round(ink.size * 0.045, 0.01)}" stroke-linejoin="round"` : ''}${end ? ' text-anchor="end"' : ''}>${esc(text)}</text>`);
  const graph = (/** @type {NonNullable<Row['graph']>} */ { heights, ink }, /** @type {number} */ x, /** @type {number} */ y, /** @type {number} */ w, /** @type {number} */ h) => art.push((dx, dy) => {
    const at = heights.map((v, i) => `${round(x + dx + (i / (heights.length - 1)) * w, 0.1)} ${round(y + dy + h - v * h, 0.1)}`).join('L');
    return `<path d="M${at}L${round(x + dx + w, 0.1)} ${y + dy + h}L${round(x + dx, 0.1)} ${y + dy + h}Z" fill="${esc(ink.color)}" opacity=".16"/><path d="M${at}" fill="none" stroke="${esc(ink.color)}" stroke-width="1.5" stroke-linejoin="round"/>`;
  });
  const base = (/** @type {number} */ top, /** @type {number} */ pitch, /** @type {number} */ size) => top + (pitch + size * 0.7) / 2;
  let width = 0, height = 0;
  const pitches = rows.map(tall);
  if (line) {
    height = Math.max(0, ...pitches);
    const biggest = Math.max(0, ...rows.flatMap((r) => [...(r.cells ?? []).map((c) => c.ink.size), r.text?.ink.size ?? 0]));
    const y = base(0, height, biggest || 17);
    let x = 0;
    for (const r of rows) {
      if (r.label && r.labelInk) { write(x, y, r.label, r.labelInk); x += wide(r.label, r.labelInk) + GAP.lineLabel; }
      for (const [j, c] of (r.cells ?? []).entries()) {
        x += (j ? GAP.cell : 0) + Math.max(wide(c.widest, c.ink), wide(c.value, c.ink));
        write(x, y, c.value, c.ink, true);
        if (c.unit) { x += GAP.unit; write(x, y, c.unit, c.unitInk); x += wide(c.unit, c.unitInk); }
      }
      if (r.graph) { const h = Math.min(GRAPH.height, height); graph(r.graph, x, (height - h) / 2, GRAPH.inLine, h); x += GRAPH.inLine; }
      width = x;
      x += GAP.line;
    }
  } else {
    height = pitches.reduce((a, b) => a + b, 0);
    const left = cover ? height + GAP.cover : 0, labels = Math.max(0, ...rows.map((r) => (r.label && r.labelInk ? wide(r.label, r.labelInk) : 0))), x0 = left + (labels ? labels + GAP.label : 0);
    const columns = Math.max(0, ...rows.map((r) => r.cells?.length ?? 0));
    let x = x0;
    // Every column as wide as its widest number, so nothing moves as the values change.
    const at = Array.from({ length: columns }, (_, j) => {
      const all = rows.flatMap((r) => (r.cells?.[j] ? [r.cells[j]] : [])), n = Math.max(...all.map((c) => Math.max(wide(c.widest, c.ink), wide(c.value, c.ink)))), u = Math.max(0, ...all.map((c) => (c.unit ? wide(c.unit, c.unitInk) + GAP.unit : 0)));
      x += n;
      const end = x;
      x += u + GAP.cell;
      return end;
    });
    width = Math.max(columns ? x - GAP.cell : x0, ...rows.map((r) => (r.text ? x0 + wide(r.text.text, r.text.ink) : r.paragraph ? x0 + Math.max(...r.paragraph.lines.map((l) => wide(l, r.paragraph?.ink ?? inks({}).value))) : r.bar || r.graph ? left + BAR.least : 0)));
    let top = 0;
    for (const [i, r] of rows.entries()) {
      const pitch = pitches[i], y = base(top, pitch, Math.max(r.labelInk?.size ?? 0, r.text?.ink.size ?? 0, ...(r.cells ?? []).map((c) => c.ink.size))), from = top;
      if (r.label && r.labelInk) write(left, y, r.label, r.labelInk);
      if (r.text) write(x0, y, r.text.text, r.text.ink);
      for (const [j, c] of (r.cells ?? []).entries()) { write(at[j], y, c.value, c.ink, true); if (c.unit) write(at[j] + GAP.unit, y, c.unit, c.unitInk); }
      if (r.paragraph) { const { lines, ink } = r.paragraph, p = pitch / lines.length; for (const [k, l] of lines.entries()) write(x0, base(top + p * k, p, ink.size), l, ink); }
      if (r.graph) graph(r.graph, left, top + (pitch - GRAPH.height) / 2, width - left, GRAPH.height);
      if (r.bar) {
        const { part, ink } = r.bar, w = width - left;
        const strip = (/** @type {number} */ long, /** @type {string} */ more) => (/** @type {number} */ dx, /** @type {number} */ dy) => `<rect x="${round(left + dx, 0.1)}" y="${from + dy + (pitch - BAR.thick) / 2}" width="${round(long, 0.1)}" height="${BAR.thick}" rx="2" fill="${esc(ink.color)}"${more}/>`;
        art.push(strip(w, ' opacity=".24"'), strip(w * clamp(part, 0, 1), ''));
      }
      top += pitch;
    }
    // The song has no cover here: the grey square Candela shows then.
    if (cover) art.push((dx, dy) => `<rect x="${dx}" y="${dy}" width="${height}" height="${height}" rx="4" fill="#484c54"/><circle cx="${dx + height / 2}" cy="${dy + height / 2}" r="${height * 0.26}" fill="none" stroke="#70757e" stroke-width="2"/>`);
  }
  return { w: Math.ceil(width), h: Math.ceil(height), draw: (x, y) => art.map((a) => a(x, y)).join('') };
}

/* ─── Plates and groups ─── */

const draws = (/** @type {any} */ b) => b.plate || b.border_width > 0;
/** The text's edge as an SVG filter's name. @param {any} b */
const edged = (b, /** @type {string} */ art) => (b.edge === 'outline' || b.edge === 'shadow' ? `<g filter="url(#${b.edge})">${art}</g>` : art);

/** Something on its background. @param {Piece} piece @param {any} b @param {boolean} [bare]  A plate around it is behind it already. @returns {Piece} */
function plated(piece, b, bare = false) {
  const pad = bare ? 0 : Math.round(b.padding), line = b.border_width;
  return {
    w: piece.w + 2 * pad, h: piece.h + 2 * pad, parts: piece.parts?.map((p) => ({ ...p, x: p.x + pad, y: p.y + pad })),
    draw: (x, y, w, h) => (bare ? '' : (b.plate ? `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${b.radius}" fill="${esc(b.color)}" opacity="${b.opacity}"/>` : '')
      + (line ? `<rect x="${x + line / 2}" y="${y + line / 2}" width="${w - line}" height="${h - line}" rx="${Math.max(0, b.radius - line / 2)}" fill="none" stroke="${esc(b.border_color)}" stroke-opacity=".35" stroke-width="${line}"/>` : ''))
      + edged(b, piece.draw(x + pad, y + pad, w - 2 * pad, h - 2 * pad)),
  };
}

/** The same at another size and opacity. @param {Piece} p @param {number} scale @param {number} opacity @returns {Piece} */
const sized = (p, scale, opacity) => (scale === 1 && opacity === 1 ? p : {
  w: Math.round(p.w * scale), h: Math.round(p.h * scale), parts: p.parts?.map((q) => ({ id: q.id, x: q.x * scale, y: q.y * scale, w: q.w * scale, h: q.h * scale })),
  draw: (x, y, w, h) => `<g transform="translate(${x} ${y}) scale(${scale})" opacity="${opacity}">${p.draw(0, 0, w / scale, h / scale)}</g>`,
});

/** Pieces one after the other. @param {{ key: string, piece: Piece }[]} items @param {{ direction: string, gap: number, align: string, fill: boolean }} look @returns {Piece} */
function stacked(items, { direction, gap, align, fill }) {
  const down = direction === 'down' || direction === 'up', order = direction === 'up' || direction === 'left' ? [...items].reverse() : items;
  const across = Math.max(0, ...items.map(({ piece: p }) => (down ? p.w : p.h)));
  let at = 0;
  const placed = order.map(({ key, piece: p }) => {
    const own = down ? p.w : p.h, side = fill || align === 'start' ? 0 : align === 'end' ? across - own : (across - own) / 2, w = down && fill ? across : p.w, h = !down && fill ? across : p.h;
    const box = down ? { x: Math.round(side), y: at, w, h } : { x: at, y: Math.round(side), w, h };
    at += (down ? p.h : p.w) + gap;
    return { key, piece: p, box };
  });
  const along = Math.max(0, at - gap);
  return {
    w: down ? across : along, h: down ? along : across,
    parts: placed.flatMap(({ key, piece, box }) => (key ? [{ id: key, ...box }, ...(piece.parts ?? []).map((q) => ({ ...q, x: q.x + box.x, y: q.y + box.y }))] : [])),
    draw: (x, y) => placed.map(({ piece, box }) => piece.draw(x + box.x, y + box.y, box.w, box.h)).join(''),
  };
}

/* ─── Layers ─── */

/** A layer on its background. @param {any} layer @param {any} b  Its background. @param {boolean} bare @param {any} osd @param {Values} values @param {number} t @param {Now} now @param {boolean} up  Its cards grow upwards. @returns {Piece} */
function layerPiece(layer, b, bare, osd, values, t, { song, volume, alerts }, up) {
  const { label, value, unit } = inks(osd.settings.style);
  if (layer.kind === 'metrics') return plated(block(metricRows(layer, osd, values, t), { line: layer.line === true }), b, bare);
  if (layer.kind === 'now_playing') {
    return plated(block([{ text: { text: song.title, ink: { ...value, size: Math.max(value.size * 0.85, label.size) } } }, { text: { text: song.artist, ink: label } }], { cover: layer.cover !== false }), b, bare);
  }
  if (layer.kind === 'volume') {
    const percent = Math.round(volume.level * 100);
    return plated(block([{ label: volume.muted ? 'Muted' : 'Volume', labelInk: label, cells: [{ value: String(percent), widest: '100', unit: '%', ink: value, unitInk: unit }] }, { bar: { part: percent / 100, ink: volume.muted ? label : value } }]), b, bare);
  }
  const warn = (/** @type {{ name: string, text: string }} */ a) => [paragraph(a.name, { ...title, color: '#f5b53d' }, width, 2), paragraph(a.text, text, width, 4)];
  const title = { ...value, size: Math.max(value.size * 0.85, label.size), bold: true }, text = { ...value, size: Math.max(value.size * 0.8, label.size) }, width = 17 * text.size;
  const cards = [
    // Made-up ones in a preview, as Candela's own has.
    ...(layer.alerts !== false ? (alerts ?? [{ name: 'A pump or fan has stopped', text: 'Rear exhaust stands still' }]).slice(0, 4).map(warn) : []),
    ...(!alerts && layer.windows && layer.windows !== 'none' ? [[paragraph('Chat', label, width, 1), paragraph('Alex', title, width, 2), paragraph('Are you up for another round?', text, width, 3)]] : []),
  ];
  if (!cards.length) cards.push([{ text: { text: 'Nothing is chosen', ink: label } }]);
  return stacked(cards.map((rows) => ({ key: '', piece: plated(block(rows), b, bare) })), { direction: up ? 'up' : 'down', gap: GAP.cards, align: 'start', fill: true });
}

/** @param {any} osd @param {Values} values @param {number} t @param {Now} now @param {string | undefined} program  Only what shows over it. */
function painter(osd, values, t, now, program) {
  const { settings } = osd, up = (/** @type {any} */ x) => String(x.anchor).startsWith('bottom');
  const layer = (/** @type {any} */ l) => layerPiece(l, { ...BACKGROUNDS.none, ...backgroundOf(l) }, false, osd, values, t, now, up(l));
  /** @param {any} g @param {boolean} inside  A plate of the group around it is behind it. @returns {Piece} */
  const group = (g, inside) => {
    const look = groupLook(settings, g), parent = parentOf(settings, g), shared = look.shared && draws(look.background), bare = inside || shared;
    const items = groupItems(settings, g).flatMap((/** @type {any} */ item) => {
      if (item.kind === 'group') { const p = item.item.enabled === false ? null : group(item.item, bare); return p?.w ? [{ key: groupKey(item.item.id), piece: sized(p, num(item.item.scale, 1), num(item.item.opacity, 1)) }] : []; }
      const l = item.item;
      if (!l.enabled || !layerShowsFor(settings, l, program)) return [];
      const own = l.background_from !== 'group' ? { ...BACKGROUNDS.none, ...backgroundOf(l) } : look.shared ? { ...look.background, plate: false, border_width: 0, padding: draws(look.background) ? 0 : look.background.padding } : look.background;
      return [{ key: l.id, piece: sized(layerPiece(l, own, bare, osd, values, t, now, up(parent ?? g)), num(l.scale, 1), num(l.opacity, 1)) }];
    });
    const all = stacked(items, look);
    return shared && !inside && items.length ? plated(all, look.background) : all;
  };
  return { layer, group };
}

const FILTERS = '<filter id="outline" x="-5%" y="-20%" width="110%" height="140%"><feMorphology in="SourceAlpha" operator="dilate" radius=".9"/><feComponentTransfer><feFuncA type="linear" slope=".65"/></feComponentTransfer><feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge></filter>'
  + '<filter id="shadow" x="-5%" y="-20%" width="110%" height="140%"><feDropShadow dx="1" dy="1" stdDeviation=".3" flood-opacity=".75"/></filter>';

/** A piece as a picture, `scale` times as many pixels. @param {Piece} p @param {number} scale */
function pictureOf(p, scale) {
  const w = Math.max(1, Math.ceil(p.w)), h = Math.max(1, Math.ceil(p.h));
  return {
    size: `${w}x${h}`, parts: (p.parts ?? []).map((q) => [q.id, ...[q.x, q.y, q.w, q.h].map(Math.round)].join(' ')).join(';'),
    svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${round(w * scale, 0.01)}" height="${round(h * scale, 0.01)}" viewBox="0 0 ${w} ${h}" font-family="${esc(FONT)}"><defs>${FONT_FACE}${FILTERS}</defs>${p.draw(0, 0, w, h)}</svg>`,
  };
}

/** A layer's picture, its size at 100 %. @param {any} layer @param {any} osd  The answer of `GET /api/osd`. @param {Values} values @param {number} t @param {Now} now @param {number} [scale] */
export const layerPicture = (layer, osd, values, t, now, scale = 1) => pictureOf(painter(osd, values, t, now, undefined).layer(layer), scale);

/** A group's picture, with each layer's place in it. @param {any} group @param {any} osd @param {Values} values @param {number} t @param {Now} now @param {number} [scale] @param {string} [program] */
export function groupPicture(group, osd, values, t, now, scale = 1, program = undefined) {
  const p = painter(osd, values, t, now, program).group(group, false);
  if (p.w) return pictureOf(p, scale);
  const note = plated(block([{ text: { text: 'No layer in it yet', ink: inks(osd.settings.style).label } }]), BACKGROUNDS.plate);
  return { ...pictureOf(note, scale), parts: '' };
}

/** A picture put into the page itself: without its own font, which the page's rules refuse; the page has it already. @param {string} svg */
const inline = (svg) => svg.replace(FONT_FACE, '');

/**
 * What is on a screen now: each layer's and group's picture and its place.
 * @param {any} osd @param {Values} values @param {number} t @param {Now} now @param {{ width: number, height: number }} screen
 * @param {{ program?: string, only?: (layer: any) => boolean }} [which]  Over a program; `only`: the layers that show at the moment.
 */
export function onScreen(osd, values, t, now, screen, { program, only = () => true } = {}) {
  const here = { ...osd, settings: { ...osd.settings, layers: osd.settings.layers.map((/** @type {any} */ l) => ({ ...l, enabled: l.enabled && only(l) })) } };
  return placeables(here.settings, program).flatMap(({ key, kind, item, members }) => {
    if (kind === 'group' ? item.enabled === false || !members.some((m) => m.enabled) : !item.enabled) return [];
    const { svg, size } = kind === 'group' ? groupPicture(item, here, values, t, now, 1, program) : layerPicture(item, here, values, t, now), [width, height] = size.split('x').map(Number);
    return [{ key, svg: inline(svg), opacity: num(item.opacity, 1), rect: layerRect(item, { width, height }, screen) }];
  });
}

/** What a hotkey did, where the notifications are. @param {any} osd @param {string} text @param {{ width: number, height: number }} screen */
export function noteCard(osd, text, screen) {
  const l = osd.settings.layers.find((/** @type {any} */ x) => x.kind === 'notifications') ?? LAYER, { value, label } = inks(osd.settings.style), ink = { ...value, size: Math.max(value.size * 0.85, label.size), bold: true };
  const { svg, size } = pictureOf(plated(block([paragraph(text, ink, 17 * value.size, 4)]), backgroundOf(l)), 1), [width, height] = size.split('x').map(Number);
  return { key: 'note', svg: inline(svg), opacity: 1, rect: layerRect(l, { width, height }, screen) };
}

/* ─── Its settings ─── */

const LOOKS = { ...BACKGROUNDS.plate };
const LAYER = {
  name: '', enabled: true, kind: 'metrics', anchor: 'top_left', offset: [16, 16], monitor: 'foreground', scale: 1, opacity: 1, background: LOOKS, background_from: 'own', cover: true,
  metrics: [], line: false, show: 'always', seconds: 6, group: '', when: 'group', programs: [], alerts: true, windows: 'none', sound: 'none', sound_volume: 80,
};
const GROUP = {
  name: '', enabled: true, parent: '', anchor: 'top_left', offset: [16, 16], monitor: 'foreground', scale: 1, opacity: 1, arrange_from: 'group', direction: 'down', gap: 6, align: 'start', fill: false,
  background_from: 'group', background: LOOKS, plates: 'shared', when: 'always', programs: [],
};
const FIELDS = ['enabled', 'hotkey', 'show_on', 'allow', 'block', 'style', 'groups', 'layers', 'fps_signals', 'refresh_ms'];

/** Changes as the service takes them: missing fields filled in, numbers kept to what they may be. @param {any} now @param {any} recorded @param {any} patch @param {(message: string) => Error} no */
export function changedSettings(now, recorded, patch, no) {
  const out = { ...now };
  for (const [k, v] of Object.entries(patch)) {
    if (!FIELDS.includes(k)) throw no(`unknown setting "${k}"`);
    out[k] = v ?? recorded[k];
  }
  out.style = { ...recorded.style, ...out.style };
  const tidy = (/** @type {any} */ x, /** @type {any} */ like) => ({
    ...like, ...x, background: { ...LOOKS, ...(isObj(x.background) ? x.background : {}) },
    scale: clamp(num(x.scale, 1), 0.5, 3), opacity: clamp(num(x.opacity, 1), 0.2, 1), offset: (x.offset ?? like.offset).map((/** @type {unknown} */ n) => Math.round(clamp(num(n), -4000, 4000))),
  });
  out.groups = out.groups.map((/** @type {any} */ g) => tidy(g, GROUP));
  out.layers = out.layers.map((/** @type {any} */ l) => ({ ...tidy(l, LAYER), seconds: clamp(num(l.seconds, 6), 1, 30) }));
  for (const l of out.layers) if (l.group && !out.groups.some((/** @type {any} */ g) => g.id === l.group)) throw no(`there is no group "${l.group}"`);
  return out;
}
