// @ts-check
// Devices drawn on a canvas for the animation editor: where each piece goes (rows that
// fit the width), its body and its lights in the colours of a frame, an area outlined,
// and which light is under the pointer. The preview, the tiles and the area map draw
// with it.

import { shrinkOf } from '../../lib/anim-cells.js';

/** @typedef {import('../../lib/anim-cells.js').Piece} Piece */
/** @typedef {{ x: number, y: number, k: number, piece: Piece, dot: number }} Box */
/** @typedef {{ width: number, height: number, boxes: Box[] }} Arranged */

/** The usual distance between a piece's lights, for the size of its dots. @param {Piece} p */
function dotOf(p) {
  const ls = p.lights;
  if (ls.length < 2) return Math.min(p.w, p.h) * 0.12;
  let best = Infinity;
  const n = Math.min(ls.length, 160);
  for (let i = 0; i < n; i++) {
    for (let j = i + 1; j < n; j++) {
      const d = Math.hypot(ls[i].x - ls[j].x, ls[i].y - ls[j].y);
      if (d > 0.01 && d < best) best = d;
    }
  }
  return Math.min(best * 0.42, Math.min(p.w, p.h) * 0.1);
}

/**
 * Places the pieces in rows within `width` pixels: as large as fits up to `tall`
 * pixels for the tallest one, the first piece (the keyboard, when there is one)
 * as wide as possible when they don't fit in one row. With `most`, smaller until all
 * of it is no taller than that (many devices on a narrow window).
 * @param {Piece[]} pieces @param {number} width @param {{ gap?: number, tall?: number, pad?: number, most?: number }} [o]
 * @returns {Arranged}
 */
export function arrange(pieces, width, { gap = 20, tall = 230, pad = 16, most = Infinity } = {}) {
  const at = pieces.length > 1 && pieces[0].keys ? arrangeLead : arrangeAt;
  let got = at(pieces, width, gap, tall, pad);
  for (let k = 0.85; got.height > most && tall * k >= 24; k *= 0.85) got = at(pieces, width, Math.max(8, gap * k), tall * k, pad);
  return got;
}

/**
 * The keyboard first, as wide as the row (up to a quarter more than `tall` high): it is
 * what people look at. The other devices smaller, beside it when it leaves a third of
 * the width free, else beneath it.
 * @param {Piece[]} pieces @param {number} width @param {number} gap @param {number} tall @param {number} pad @returns {Arranged}
 */
function arrangeLead(pieces, width, gap, tall, pad) {
  const [lead, ...rest] = pieces;
  const inner = Math.max(40, width - 2 * pad);
  const s = shrinkOf(lead);
  const k = Math.min(2.4 * s, inner / lead.w, (tall * 1.25) / lead.h);
  const w = lead.w * k, h = lead.h * k;
  const room = inner - w - gap;
  const beside = room >= inner / 3;
  const others = arrangeAt(rest, beside ? room : inner, Math.max(8, gap * 0.8), tall * (beside ? 0.6 : 0.5), 0);
  // Beside it, the others stay next to the keyboard and the two are centred together: on a
  // very wide window they'd otherwise float in the middle of all the room that is left.
  const placed = others.boxes.filter(Boolean);
  const left = placed.length ? Math.min(...placed.map((b) => b.x)) : 0;
  const used = placed.length ? Math.max(...placed.map((b) => b.x + b.piece.w * b.k)) - left : 0;
  const start = beside ? pad + Math.max(0, (inner - w - gap - used) / 2) : 0;
  const first = { x: beside ? start : pad + (inner - w) / 2, y: pad + (beside ? Math.max(0, (others.height - h) / 2) : 0), k, piece: lead, dot: dotOf(lead) };
  const dx = beside ? start + w + gap - left : pad, dy = beside ? pad + Math.max(0, (h - others.height) / 2) : pad + h + gap;
  const boxes = [first, ...others.boxes.map((b) => b && { ...b, x: b.x + dx, y: b.y + dy })];
  const height = beside ? pad + Math.max(h, others.height) + pad : dy + others.height + pad;
  return { width, height, boxes };
}

/** @param {Piece[]} pieces @param {number} width @param {number} gap @param {number} tall @param {number} pad @returns {Arranged} */
function arrangeAt(pieces, width, gap, tall, pad) {
  const sizes = pieces.map((p) => { const s = shrinkOf(p); return { w: p.w * s, h: p.h * s, s }; });
  if (!sizes.length) return { width, height: 0, boxes: [] };
  const inner = Math.max(40, width - 2 * pad);
  const maxH = Math.max(...sizes.map((s) => s.h)), maxW = Math.max(...sizes.map((s) => s.w));
  const sumW = sizes.reduce((a, s) => a + s.w, 0) + gap * (sizes.length - 1) / 1;
  const kMax = Math.min(2.4, tall / maxH);
  const kOne = (inner - gap * (sizes.length - 1)) / (sumW - gap * (sizes.length - 1));
  const k = Math.max(Math.min(kMax, kOne), Math.min(kMax, (inner * 0.98) / maxW, (inner * 0.62) / Math.max(1, sizes[0].w)));
  /** @type {{ items: number[], w: number, h: number }[]} */
  const rows = [];
  for (let i = 0; i < sizes.length; i++) {
    const w = sizes[i].w * k, h = sizes[i].h * k;
    const row = rows.at(-1);
    if (row && row.w + gap + w <= inner + 0.5) { row.items.push(i); row.w += gap + w; row.h = Math.max(row.h, h); } else rows.push({ items: [i], w, h });
  }
  /** @type {Box[]} */
  const boxes = [];
  let y = pad;
  for (const row of rows) {
    let x = pad + (inner - row.w) / 2;
    for (const i of row.items) {
      const kk = k * sizes[i].s, h = pieces[i].h * kk;
      boxes[i] = { x, y: y + (row.h - h) / 2, k: kk, piece: pieces[i], dot: dotOf(pieces[i]) };
      x += pieces[i].w * kk + gap;
    }
    y += row.h + gap;
  }
  return { width, height: y - gap + pad, boxes };
}

/** @type {WeakMap<Piece, { body: Path2D | null, details: Path2D | null }>} */
const paths = new WeakMap();

/** @param {string | null | undefined} d */
const pathOf = (d) => { try { return d ? new Path2D(d) : null; } catch { return null; } };

/** A piece's body and details as paths, made once. @param {Piece} p */
function pathsOf(p) {
  let got = paths.get(p);
  if (!got) { got = { body: pathOf(p.body), details: pathOf(p.details) }; paths.set(p, got); }
  return got;
}

/** `#rrggbb` or `rgb()` from the theme as numbers. @param {string} css @returns {[number, number, number]} */
export function rgbOf(css) {
  const m = /^#([0-9a-f]{6})$/i.exec(css.trim());
  if (m) { const n = parseInt(m[1], 16); return [(n >> 16) & 255, (n >> 8) & 255, n & 255]; }
  const r = /rgba?\(([^)]+)\)/.exec(css);
  if (r) { const [a, b, c] = r[1].split(/[ ,/]+/).map(Number); return [a || 0, b || 0, c || 0]; }
  return [24, 25, 28];
}

/**
 * Draws the pieces with their lights in the frame's colours.
 * @param {CanvasRenderingContext2D} ctx @param {Arranged} a
 * @param {[number, number, number, number][]} frame  Every light's colour and cover, the pieces' cells in order.
 * @param {{ body: string, stroke: string, off: [number, number, number], line: string, accent: string, labels?: boolean, outline?: (cell: any) => boolean, picked?: (cell: any) => boolean, dim?: number }} o
 */
export function drawArranged(ctx, a, frame, o) {
  let at = 0;
  for (const b of a.boxes) {
    if (!b) continue;
    const p = b.piece;
    ctx.save();
    ctx.translate(b.x, b.y);
    ctx.scale(b.k, b.k);
    const { body, details } = pathsOf(p);
    ctx.lineWidth = 1 / b.k;
    if (body) { ctx.fillStyle = o.body; ctx.fill(body); ctx.strokeStyle = o.stroke; ctx.stroke(body); } else if (p.round) {
      ctx.fillStyle = o.body; ctx.beginPath(); ctx.arc(p.w / 2, p.h / 2, Math.min(p.w, p.h) / 2, 0, Math.PI * 2); ctx.fill();
    }
    if (details) { ctx.strokeStyle = o.line; ctx.stroke(details); } else if (p.kind === 'fan' || p.round) {
      ctx.strokeStyle = o.stroke; ctx.beginPath(); ctx.arc(p.w / 2, p.h / 2, Math.min(p.w, p.h) * 0.16, 0, Math.PI * 2); ctx.stroke();
    }
    const keySize = Math.min(...p.lights.filter((l) => l.shape === 'key').slice(0, 20).map((l) => l.h * b.k), 99);
    for (let i = 0; i < p.lights.length; i++, at++) {
      const l = p.lights[i];
      const f = frame[at] ?? [0, 0, 0, 0];
      const c = f[3];
      const r = Math.round(o.off[0] + (f[0] - o.off[0]) * c), g = Math.round(o.off[1] + (f[1] - o.off[1]) * c), bl = Math.round(o.off[2] + (f[2] - o.off[2]) * c);
      const dim = o.dim !== undefined && o.picked && !o.picked(p.cells[i]) ? o.dim : 1;
      ctx.fillStyle = `rgb(${Math.round(r * dim)} ${Math.round(g * dim)} ${Math.round(bl * dim)})`;
      ctx.beginPath();
      if (l.shape === 'dot' || !(l.w > 0 && l.h > 0)) ctx.arc(l.x, l.y, b.dot, 0, Math.PI * 2);
      else ctx.roundRect(l.x - l.w / 2, l.y - l.h / 2, l.w, l.h, Math.min(l.w, l.h) * 0.14);
      ctx.fill();
      if (o.outline?.(p.cells[i])) { ctx.strokeStyle = o.accent; ctx.lineWidth = 2 / b.k; ctx.stroke(); ctx.lineWidth = 1 / b.k; } else if (c < 0.5) { ctx.strokeStyle = o.line; ctx.stroke(); }
      if (o.labels && l.label && keySize >= 15 && l.shape === 'key') {
        const lum = 0.3 * r + 0.59 * g + 0.11 * bl;
        ctx.fillStyle = lum > 140 ? 'rgb(0 0 0 / 0.75)' : 'rgb(255 255 255 / 0.7)';
        const fs = Math.min(l.h * 0.36, l.label.length > 2 ? l.h * 0.26 : l.h * 0.4);
        ctx.font = `600 ${fs}px system-ui, sans-serif`;
        ctx.textAlign = 'center';
        ctx.textBaseline = 'middle';
        ctx.fillText(l.label.length > 6 ? l.label.slice(0, 5) : l.label, l.x, l.y + fs * 0.05, l.w * 0.9);
      }
    }
    ctx.restore();
  }
}

/**
 * The light under a point of the canvas (CSS pixels), or null.
 * @param {Arranged} a @param {number} x @param {number} y
 * @returns {{ box: number, light: number } | null}
 */
export function lightAt(a, x, y) {
  for (let bi = 0; bi < a.boxes.length; bi++) {
    const b = a.boxes[bi];
    if (!b) continue;
    const lx = (x - b.x) / b.k, ly = (y - b.y) / b.k;
    if (lx < -5 || ly < -5 || lx > b.piece.w + 5 || ly > b.piece.h + 5) continue;
    let best = -1, bd = Infinity;
    b.piece.lights.forEach((l, i) => {
      const half = l.shape === 'key' || l.shape === 'rect' ? Math.max(l.w, l.h) / 2 : b.dot * 1.6;
      const d = Math.hypot(l.x - lx, l.y - ly);
      if (d < Math.max(half, b.dot * 1.6) && d < bd) { bd = d; best = i; }
    });
    if (best >= 0) return { box: bi, light: best };
  }
  return null;
}

/**
 * The theme's colours for drawing. A light that is off is nearly the colour of the body
 * with a thin outline, so the dimmest colour an animation shows (a night blue, a dark
 * red) still reads as light, in the light theme too.
 */
export function drawColours() {
  const cs = getComputedStyle(document.documentElement);
  const v = (/** @type {string} */ n, /** @type {string} */ d) => cs.getPropertyValue(n).trim() || d;
  const body = v('--ill-body', '#1b1c1f'), stroke = v('--ill-stroke', '#33353a');
  const b = rgbOf(body), s = rgbOf(stroke);
  const toward = (/** @type {number} */ k) => /** @type {[number, number, number]} */ (b.map((x, i) => Math.round(x + (s[i] - x) * k)));
  return { body, stroke, off: toward(0.1), line: `rgb(${toward(0.45).join(' ')})`, accent: v('--accent', '#5b9bff') };
}
