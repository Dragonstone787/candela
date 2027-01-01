// @ts-check
// <cd-pattern-pad>: one frame of a pattern drawn on a device, to paint with the mouse, a
// finger or the keyboard. The device lies on the grid of cells: a cell is a square in its
// colour, over it the keys with their labels, each in the colour it will have.
//
//   <cd-pattern-pad .sheet=${sheet} .frame=${0} .track=${track} .piece=${piece} tool="pen" .colour=${1}
//     @cells=${(e) => keep(e.detail.frame, e.detail.merge, e.detail.done)}></cd-pattern-pad>
//
// - Press and drag paints, a line between two places so that a fast pointer leaves no
//   gap. Over a key the cells that key covers are painted (the space bar whole), beside
//   keys the cell. The right button or the eraser clears; Shift and click draws a line
//   from the last place. One stroke is one `cells` event with `done`, a step back.
// - `stamp`: a shape that hangs on the pointer until it is put down; Escape drops it.
// - The keyboard: the cells are a grid with one focus. Arrows move, Space paints (or
//   fills, or puts the shape down), Delete clears, 1 to 8 choose a colour, Page Up and
//   Page Down change the frame. What is under the focus is said to screen readers.
// - Events (bubbling): `cells` { frame, merge, done }, `colour` { n }, `frame-step`
//   { by }, `stamp-drop`.
//
// It stands on its own too: a sheet, a piece and a track whose `colors` has one colour
// (or no track: white) are all it needs, and `cells` tells every change.

import { CdElement } from '../../base/element.js';
import { html } from '../../base/lit.js';
import { drawAnimation, pictureBox } from '../../lib/animation.js';
import { cellAt, fill, lineCells, paint, rowsOf, stampCells } from '../../lib/pattern.js';
import { clamp, num } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { drawColours, rgbOf } from './draw.js';

const t = messages('lighting.animation.pattern.pad', {
  pad: 'Frame {n} of {of}, {w} by {h} cells',
  padHelp: 'Arrow keys move, Space paints, Delete clears, 1 to 8 choose a colour, Page Up and Page Down change the frame.',
  at: 'Column {c}, row {r}: {what}',
  empty: 'empty',
  colour: 'colour {n}',
  onKey: '{cell}, key {key}',
});

/** @typedef {import('../../lib/pattern.js').Sheet} Sheet */
/** @typedef {import('../../lib/pattern.js').Shape} Shape */
/** @typedef {import('../../lib/anim-cells.js').Piece} Piece */

/** Room round the drawing, in CSS pixels. */
const PAD = 10;

export class CdPatternPad extends CdElement {
  static properties = {
    sheet: { attribute: false },
    frame: { type: Number },
    track: { attribute: false },
    piece: { attribute: false },
    tool: {},
    colour: { type: Number },
    stamp: { attribute: false },
    onion: { type: Boolean },
    _told: { state: true },
  };

  constructor() {
    super();
    /** @type {Sheet} */
    this.sheet = { w: 24, h: 6, frames: [new Uint8Array(144)] };
    this.frame = 0;
    /** @type {any} */
    this.track = null;
    /** @type {Piece | null} */
    this.piece = null;
    /** @type {'pen' | 'eraser' | 'fill'} */
    this.tool = 'pen';
    this.colour = 1;
    /** @type {Shape | null} */
    this.stamp = null;
    this.onion = false;
    this._told = '';
    this.width = 0;
    /** The keyboard's focus, as a column and a row. @type {[number, number]} */
    this.at = [-1, -1];
    /** Where the pointer is over the grid, for what it would change. @type {[number, number][] } */
    this.hover = [];
    /** The stroke going on: its frame so far, its name for the page's undo, the last cell. @type {{ frame: Uint8Array, merge: string, last: [number, number], value: number, pointer: number } | null} */
    this.stroke = null;
    /** The last cell painted, for Shift and click. @type {[number, number] | null} */
    this.last = null;
    this.strokes = 0;
    /** @type {{ k: number, x: number, y: number, box: [number, number, number, number], grid: [number, number, number, number], height: number } | null} */
    this.geo = null;
    /** The cells each light of the piece covers, worked out with the geometry. @type {[number, number][][]} */
    this.keyCells = [];
    /** The colours the lights will have, for the frame drawn last. @type {{ key: string, frame: [number, number, number, number][] } | null} */
    this.lit = null;
    /** How large a light without a shape of its own is drawn, in millimetres. */
    this.dot = 2;
  }

  connectedCallback() {
    super.connectedCallback();
    const sizes = new ResizeObserver(() => { const w = Math.round(this.getBoundingClientRect().width); if (w && w !== this.width) { this.width = w; this.layout(); } });
    sizes.observe(this);
    this.life.addEventListener('abort', () => sizes.disconnect());
  }

  /** @param {Map<string, unknown>} changed */
  updated(changed) {
    if (changed.has('piece') || changed.has('track') || changed.has('sheet')) this.layout();
    else this.paint();
    // What a key changed is said once the frame has it.
    if ((changed.has('sheet') || changed.has('frame')) && this.matches(':focus-within')) this.tell();
  }

  get canvas() { return /** @type {HTMLCanvasElement | null} */ (this.querySelector('canvas')); }

  /** The track's picture of the chosen frame: what the lights will show when it rests. */
  litFrame() {
    const piece = this.piece, tr = this.track ?? { colors: ['#ffffff'] };
    if (!piece) return [];
    const f = this.sheet.frames[this.frame] ?? this.sheet.frames[0];
    const rows = rowsOf(f, this.sheet.w, this.sheet.h);
    const key = JSON.stringify([rows, tr.colors, tr.size, tr.softness, tr.origin, tr.pattern?.repeat, piece.id]);
    if (this.lit?.key === key) return this.lit.frame;
    const still = { motion: 'pattern', colors: tr.colors, size: tr.size, softness: tr.softness, origin: tr.origin, pattern: { frames: [rows], repeat: tr.pattern?.repeat } };
    const frame = drawAnimation({ duration_ms: 1000, tracks: [still] }, piece.cells, 0);
    this.lit = { key, frame };
    return frame;
  }

  /** Where the pattern's grid lies over the piece, in its millimetres. @param {Piece} p */
  gridBox(p) {
    const box = pictureBox(p.cells);
    const xs = p.lights.map((l) => l.x), ys = p.lights.map((l) => l.y);
    const mid = (/** @type {number[]} */ v) => (v.length ? (Math.min(...v) + Math.max(...v)) / 2 : 0);
    const { w, h } = this.sheet;
    let x = box.x ? [box.x[0] * p.w, box.x[1] * p.w] : null;
    let y = box.y ? [box.y[0] * p.h, box.y[1] * p.h] : null;
    // A row or a column of lights: cells as high as they are wide, round the lights.
    if (x && !y) { const cell = (x[1] - x[0]) / w; y = [mid(ys) - (cell * h) / 2, mid(ys) + (cell * h) / 2]; }
    if (y && !x) { const cell = (y[1] - y[0]) / h; x = [mid(xs) - (cell * w) / 2, mid(xs) + (cell * w) / 2]; }
    if (!x || !y) { const side = Math.min(p.w, p.h) * 0.8; x = [mid(xs) - side / 2, mid(xs) + side / 2]; y = [mid(ys) - side / 2, mid(ys) + side / 2]; }
    // Its size round its middle, as the drawing has it.
    const s = clamp(num(this.track?.size, 1), 0.02, 2);
    const [ox, oy] = Array.isArray(this.track?.origin) ? this.track.origin : [0.5, 0.5];
    const along = (/** @type {number[]} */ v, /** @type {number} */ o) => [v[0] + (o - o * s) * (v[1] - v[0]), v[0] + (o + (1 - o) * s) * (v[1] - v[0])];
    const gx = along(x, ox), gy = along(y, oy);
    return /** @type {[number, number, number, number]} */ ([gx[0], gy[0], gx[1], gy[1]]);
  }

  layout() {
    const p = this.piece;
    if (!p || !this.width) { this.geo = null; this.paint(); return; }
    const grid = this.gridBox(p);
    const box = /** @type {[number, number, number, number]} */ ([Math.min(0, grid[0]), Math.min(0, grid[1]), Math.max(p.w, grid[2]), Math.max(p.h, grid[3])]);
    const most = clamp(globalThis.innerHeight * 0.45, 160, this.width > 1600 ? 420 : 330);
    const k = Math.min((this.width - 2 * PAD) / (box[2] - box[0]), most / (box[3] - box[1]), 4);
    const height = Math.round((box[3] - box[1]) * k + 2 * PAD);
    const x = PAD + ((this.width - 2 * PAD) - (box[2] - box[0]) * k) / 2 - box[0] * k, y = PAD - box[1] * k;
    this.geo = { k, x, y, box, grid, height };
    this.keyCells = p.lights.map((l) => this.cellsUnder(l));
    this.dot = dotSize(p);
    const c = this.canvas;
    if (c) {
      const dpr = Math.min(2, globalThis.devicePixelRatio || 1);
      c.width = Math.round(this.width * dpr);
      c.height = Math.round(height * dpr);
      c.style.height = `${height}px`;
    }
    if (this.at[0] < 0) this.at = [Math.floor(this.sheet.w / 2), Math.floor(this.sheet.h / 2)];
    this.paint();
  }

  /** The cell at a point in the piece's millimetres, or null outside the grid. @param {number} mx @param {number} my @returns {[number, number] | null} */
  cellAtMm(mx, my) {
    const g = this.geo?.grid;
    if (!g) return null;
    const c = Math.floor(((mx - g[0]) / (g[2] - g[0])) * this.sheet.w), r = Math.floor(((my - g[1]) / (g[3] - g[1])) * this.sheet.h);
    return c >= 0 && c < this.sheet.w && r >= 0 && r < this.sheet.h ? [c, r] : null;
  }

  /** A cell's rectangle in the piece's millimetres. @param {number} c @param {number} r */
  cellRect(c, r) {
    const g = /** @type {NonNullable<typeof this.geo>} */ (this.geo).grid;
    const cw = (g[2] - g[0]) / this.sheet.w, ch = (g[3] - g[1]) / this.sheet.h;
    return [g[0] + c * cw, g[1] + r * ch, cw, ch];
  }

  /** The cells a light covers: those whose middles lie on it, at least the one under its middle. @param {import('../../lib/anim-cells.js').Light} l @returns {[number, number][]} */
  cellsUnder(l) {
    /** @type {[number, number][]} */
    const out = [];
    if (l.w > 0 && l.h > 0 && l.shape !== 'dot') {
      for (let r = 0; r < this.sheet.h; r++) {
        for (let c = 0; c < this.sheet.w; c++) {
          const [x, y, cw, ch] = this.cellRect(c, r);
          if (Math.abs(x + cw / 2 - l.x) <= l.w / 2 && Math.abs(y + ch / 2 - l.y) <= l.h / 2) out.push([c, r]);
        }
      }
    }
    if (!out.length) { const at = this.cellAtMm(l.x, l.y); if (at) out.push(at); }
    return out;
  }

  /** The light under a point in millimetres, or -1. @param {number} mx @param {number} my */
  lightAtMm(mx, my) {
    const p = this.piece;
    if (!p) return -1;
    const dot = Math.max(this.dot * 1.4, 2);
    let best = -1, bd = Infinity;
    p.lights.forEach((l, i) => {
      const inside = l.w > 0 && l.h > 0 && l.shape !== 'dot' ? Math.abs(mx - l.x) <= l.w / 2 && Math.abs(my - l.y) <= l.h / 2 : Math.hypot(mx - l.x, my - l.y) <= dot;
      const d = Math.hypot(mx - l.x, my - l.y);
      if (inside && d < bd) { bd = d; best = i; }
    });
    return best;
  }

  /** Where a pointer is, in millimetres. @param {PointerEvent} e */
  mmOf(e) {
    const g = this.geo, c = this.canvas;
    if (!g || !c) return [NaN, NaN];
    const r = c.getBoundingClientRect();
    return [(e.clientX - r.left - g.x) / g.k, (e.clientY - r.top - g.y) / g.k];
  }

  /**
   * What a pointer at a place takes: the cells of the key there, else the cell; and the
   * cell a line to it ends at.
   * @param {PointerEvent} e @returns {{ cells: [number, number][], end: [number, number] } | null}
   */
  takenAt(e) {
    const [mx, my] = this.mmOf(e);
    const light = this.lightAtMm(mx, my);
    if (light >= 0 && this.keyCells[light]?.length) {
      const l = /** @type {Piece} */ (this.piece).lights[light];
      return { cells: this.keyCells[light], end: this.cellAtMm(l.x, l.y) ?? this.keyCells[light][0] };
    }
    const cell = this.cellAtMm(mx, my);
    return cell ? { cells: [cell], end: cell } : null;
  }

  get current() { return this.sheet.frames[this.frame] ?? this.sheet.frames[0]; }

  /** @param {Uint8Array} frame @param {string} merge @param {boolean} done */
  send(frame, merge, done) {
    this.dispatchEvent(new CustomEvent('cells', { bubbles: true, detail: { frame, merge, done } }));
  }

  /** The value a stroke paints: nothing for the eraser and the right button. @param {boolean} clear */
  valueOf(clear) { return clear || this.tool === 'eraser' ? 0 : clamp(Math.round(this.colour || 1), 1, 8); }

  /** @param {PointerEvent} e */
  down(e) {
    if (e.button !== 0 && e.button !== 2) return;
    e.preventDefault();
    const got = this.takenAt(e);
    if (!got) return;
    this.focus?.();
    /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId);
    const { w, h } = this.sheet;
    const merge = `pattern-stroke:${++this.strokes}`;
    if (this.stamp && e.button === 0) {
      this.send(paint(this.current, w, h, stampCells(this.stamp, got.end[0], got.end[1]), this.valueOf(false)), merge, true);
      this.last = got.end;
      return;
    }
    if (this.tool === 'fill' && e.button === 0) {
      this.send(fill(this.current, w, h, got.end[0], got.end[1], this.valueOf(false)), merge, true);
      this.last = got.end;
      return;
    }
    const value = this.valueOf(e.button === 2);
    // The keyboard goes on from where the pointer painted.
    this.at = [got.end[0], got.end[1]];
    const line = e.shiftKey && this.last ? lineCells(this.last[0], this.last[1], got.end[0], got.end[1]) : [];
    const frame = paint(this.current, w, h, [...line, ...got.cells], value);
    this.stroke = { frame, merge, last: got.end, value, pointer: e.pointerId };
    this.last = got.end;
    this.send(frame.slice(), merge, false);
  }

  /** @param {PointerEvent} e */
  move(e) {
    const s = this.stroke;
    const got = this.takenAt(e);
    if (!s || e.pointerId !== s.pointer) {
      this.hover = !got ? [] : this.stamp ? stampCells(this.stamp, got.end[0], got.end[1]) : this.tool === 'fill' ? [got.end] : got.cells;
      this.paint();
      return;
    }
    if (!got) return;
    const { w, h } = this.sheet;
    // Every cell between the last place and this one: a fast pointer leaves no gap.
    const cells = [...lineCells(s.last[0], s.last[1], got.end[0], got.end[1]), ...got.cells];
    s.frame = paint(s.frame, w, h, cells, s.value);
    s.last = got.end;
    this.last = got.end;
    this.hover = got.cells;
    this.send(s.frame.slice(), s.merge, false);
  }

  /** @param {PointerEvent} e */
  up(e) {
    const s = this.stroke;
    if (!s || e.pointerId !== s.pointer) return;
    this.stroke = null;
    this.send(s.frame, s.merge, true);
  }

  /* ─── The keyboard ─── */

  /** What is under the focus, in words. */
  tell() {
    const [c, r] = this.at;
    const v = cellAt(this.current, this.sheet.w, this.sheet.h, c, r);
    const what = v > 0 ? t('colour', { n: v }) : t('empty');
    const cell = t('at', { c: c + 1, r: r + 1, what });
    const light = this.keyCells.findIndex((cells) => cells.some(([x, y]) => x === c && y === r));
    const label = light >= 0 ? this.piece?.lights[light]?.label : '';
    this._told = label ? t('onKey', { cell, key: label }) : cell;
  }

  /** @param {KeyboardEvent} e */
  key(e) {
    const { w, h } = this.sheet;
    const [c, r] = this.at;
    const moves = /** @type {Record<string, [number, number]>} */ ({ ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] });
    const merge = () => `pattern-key:${++this.strokes}`;
    if (moves[e.key] && !e.altKey && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      this.at = [clamp(c + moves[e.key][0], 0, w - 1), clamp(r + moves[e.key][1], 0, h - 1)];
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      this.at = [e.key === 'Home' ? 0 : w - 1, r];
    } else if (e.key === ' ' || e.key === 'Enter') {
      e.preventDefault();
      if (this.stamp) this.send(paint(this.current, w, h, stampCells(this.stamp, c, r), this.valueOf(false)), merge(), true);
      else if (this.tool === 'fill') this.send(fill(this.current, w, h, c, r, this.valueOf(false)), merge(), true);
      else this.send(paint(this.current, w, h, [[c, r]], this.valueOf(false)), merge(), true);
      this.last = [c, r];
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      this.send(paint(this.current, w, h, [[c, r]], 0), merge(), true);
    } else if (/^[1-8]$/.test(e.key) && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      this.dispatchEvent(new CustomEvent('colour', { bubbles: true, detail: { n: Number(e.key) } }));
    } else if (e.key === 'PageUp' || e.key === 'PageDown') {
      e.preventDefault();
      this.dispatchEvent(new CustomEvent('frame-step', { bubbles: true, detail: { by: e.key === 'PageUp' ? -1 : 1 } }));
    } else if (e.key === 'Escape' && this.stamp) {
      e.preventDefault();
      e.stopPropagation();
      this.dispatchEvent(new CustomEvent('stamp-drop', { bubbles: true }));
    } else return;
    this.hover = this.stamp ? stampCells(this.stamp, this.at[0], this.at[1]) : [];
    this.tell();
    this.paint();
  }

  /* ─── Drawing ─── */

  /** The theme's colours, read again twice a second at most. */
  colours() {
    const now = performance.now();
    if (!this.themed || now - this.themedAt > 500) {
      const cs = getComputedStyle(document.documentElement);
      this.themed = { ...drawColours(), focus: cs.getPropertyValue('--text').trim() || '#ffffff' };
      this.themedAt = now;
    }
    return this.themed;
  }

  paint() {
    const canvas = this.canvas, g = this.geo, p = this.piece;
    if (!canvas || !g || !p) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const dpr = canvas.width / Math.max(1, this.width);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, this.width, g.height);
    const theme = this.colours();
    ctx.save();
    ctx.translate(g.x, g.y);
    ctx.scale(g.k, g.k);
    const px = 1 / g.k;
    // The body.
    const body = p.body ? pathOf(p.body) : null;
    if (body) { ctx.fillStyle = theme.body; ctx.fill(body); ctx.lineWidth = px; ctx.strokeStyle = theme.stroke; ctx.stroke(body); }
    // The cells, the frame before faintly beneath the empty ones.
    const { w, h } = this.sheet;
    const colours = (Array.isArray(this.track?.colors) && this.track.colors.length ? this.track.colors : ['#ffffff']).map(rgbOf);
    const before = this.onion && this.sheet.frames.length > 1 ? this.sheet.frames[(this.frame - 1 + this.sheet.frames.length) % this.sheet.frames.length] : null;
    const f = this.current;
    // Empty cells a little lighter than the body, drawn ones a deeper tone of their colour
    // so that the keys over them, in the colour they will have, stand out.
    const body3 = rgbOf(theme.body), line3 = rgbOf(theme.stroke);
    const off = `rgb(${body3.map((v, k) => Math.round(v + (line3[k] - v) * 0.3)).join(' ')})`;
    const deep = (/** @type {number[]} */ rgb) => `rgb(${rgb.map((v, k) => Math.round(body3[k] + (v - body3[k]) * 0.62)).join(' ')})`;
    for (let r = 0; r < h; r++) {
      for (let c = 0; c < w; c++) {
        const [x, y, cw, ch] = this.cellRect(c, r);
        const v = f[r * w + c];
        const gap = Math.min(cw, ch) * 0.07;
        ctx.beginPath();
        ctx.roundRect(x + gap, y + gap, cw - 2 * gap, ch - 2 * gap, Math.min(cw, ch) * 0.14);
        if (v) { ctx.fillStyle = deep(colours[Math.min(v, colours.length) - 1]); ctx.fill(); } else {
          ctx.fillStyle = off; ctx.fill();
          const b = before ? before[r * w + c] : 0;
          if (b) { const [cr, cg, cb] = colours[Math.min(b, colours.length) - 1]; ctx.fillStyle = `rgb(${cr} ${cg} ${cb} / 0.3)`; ctx.fill(); }
          ctx.lineWidth = px; ctx.strokeStyle = theme.line; ctx.stroke();
        }
      }
    }
    // The lights over them, each in the colour it will have.
    const lit = this.litFrame();
    const keySize = Math.min(...p.lights.filter((l) => l.shape === 'key').slice(0, 20).map((l) => Math.min(l.w, l.h) * g.k), 99);
    const dot = this.dot;
    p.lights.forEach((l, i) => {
      const fr = lit[i] ?? [0, 0, 0, 0];
      const a = fr[3];
      const rr = Math.round(theme.off[0] + (fr[0] - theme.off[0]) * a), gg = Math.round(theme.off[1] + (fr[1] - theme.off[1]) * a), bb = Math.round(theme.off[2] + (fr[2] - theme.off[2]) * a);
      ctx.fillStyle = `rgb(${rr} ${gg} ${bb})`;
      ctx.beginPath();
      // Keys a little smaller than they are, so that the cells show round them.
      const inset = Math.min(l.w, l.h) * 0.12;
      if (l.shape === 'dot' || !(l.w > 0 && l.h > 0)) ctx.arc(l.x, l.y, dot, 0, Math.PI * 2);
      else ctx.roundRect(l.x - l.w / 2 + inset, l.y - l.h / 2 + inset, l.w - 2 * inset, l.h - 2 * inset, Math.min(l.w, l.h) * 0.14);
      ctx.fill();
      ctx.lineWidth = px;
      ctx.strokeStyle = theme.line;
      ctx.stroke();
      if (l.label && keySize >= 15 && l.shape === 'key') {
        const lum = 0.3 * rr + 0.59 * gg + 0.11 * bb;
        ctx.fillStyle = lum > 140 ? 'rgb(0 0 0 / 0.75)' : 'rgb(255 255 255 / 0.75)';
        const side = Math.min(l.w, l.h);
        const fs = l.label.length > 2 ? side * 0.24 : side * 0.34;
        ctx.font = `600 ${fs}px system-ui, sans-serif`;
        ctx.textAlign = 'center';
        ctx.textBaseline = 'middle';
        ctx.fillText(l.label.length > 6 ? l.label.slice(0, 5) : l.label, l.x, l.y + fs * 0.05, l.w * 0.76);
      }
    });
    // What the pointer would change, and the keyboard's focus.
    const outline = (/** @type {[number, number][]} */ cells, /** @type {string} */ colour, /** @type {number} */ width) => {
      ctx.lineWidth = width * px;
      ctx.strokeStyle = colour;
      for (const [c, r] of cells) {
        if (c < 0 || c >= w || r < 0 || r >= h) continue;
        const [x, y, cw, ch] = this.cellRect(c, r);
        ctx.strokeRect(x + width * px / 2, y + width * px / 2, cw - width * px, ch - width * px);
      }
    };
    if (this.stamp && this.hover.length) {
      const [cr, cg, cb] = colours[Math.min(this.colour || 1, colours.length) - 1];
      ctx.fillStyle = `rgb(${cr} ${cg} ${cb} / 0.6)`;
      for (const [c, r] of this.hover) { if (c < 0 || c >= w || r < 0 || r >= h) continue; const [x, y, cw, ch] = this.cellRect(c, r); ctx.fillRect(x, y, cw, ch); }
    }
    outline(this.hover, theme.accent, 2);
    // The keyboard's cell, while the keyboard is used.
    if (this.querySelector('.pat-pad')?.matches(':focus-visible') && this.at[0] >= 0) outline([this.at], theme.focus, 3);
    ctx.restore();
  }

  render() {
    const { w, h, frames } = this.sheet;
    return html`<div class="pat-pad" tabindex="0" role="application"
        aria-label=${t('pad', { n: this.frame + 1, of: frames.length, w, h })} aria-description=${t('padHelp')}
        @keydown=${(/** @type {KeyboardEvent} */ e) => this.key(e)} @focus=${() => { this.tell(); this.paint(); }} @blur=${() => this.paint()}>
        <canvas class="pat-canvas" @pointerdown=${(/** @type {PointerEvent} */ e) => this.down(e)} @pointermove=${(/** @type {PointerEvent} */ e) => this.move(e)}
          @pointerup=${(/** @type {PointerEvent} */ e) => this.up(e)} @pointercancel=${(/** @type {PointerEvent} */ e) => this.up(e)}
          @pointerleave=${() => { if (!this.stroke) { this.hover = []; this.paint(); } }}
          @contextmenu=${(/** @type {Event} */ e) => e.preventDefault()}></canvas>
      </div>
      <span class="pat-said" aria-live="polite">${this._told}</span>`;
  }

  focus() { /** @type {HTMLElement | null} */ (this.querySelector('.pat-pad'))?.focus({ preventScroll: true }); }

  firstUpdated() { this.layout(); }
}

/**
 * The radius of a piece's dots: under half the way to the nearest other light, so that
 * a fan's ring of close lights stays a ring, and never more than a twentieth of the piece.
 * @param {Piece} p
 */
function dotSize(p) {
  const dots = p.lights.filter((l) => l.shape === 'dot' || !(l.w > 0 && l.h > 0));
  const most = Math.min(p.w, p.h) * 0.045;
  if (dots.length < 2) return most;
  const near = dots.slice(0, 400).map((a) => Math.min(...dots.map((b) => (a === b ? Infinity : Math.hypot(a.x - b.x, a.y - b.y) || Infinity))));
  near.sort((a, b) => a - b);
  const middle = near[Math.floor(near.length / 2)];
  return Number.isFinite(middle) ? Math.max(0.8, Math.min(most, middle * 0.42)) : most;
}

/** @type {Map<string, Path2D | null>} */
const paths = new Map();
/** A path made once. @param {string} d */
function pathOf(d) {
  if (!paths.has(d)) { try { paths.set(d, new Path2D(d)); } catch { paths.set(d, null); } if (paths.size > 64) paths.delete(/** @type {string} */ (paths.keys().next().value)); }
  return paths.get(d) ?? null;
}

customElements.define('cd-pattern-pad', CdPatternPad);
