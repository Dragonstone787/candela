// @ts-check
// <cd-shape-stage>: a shape track placed on one device, in the editor's stage while Place
// is chosen. The shape as it is at the clock, outlined over the keys it lights, with
// handles: drag it to move it, a corner to size it (Shift keeps its proportions), the dot
// above to turn it (Shift: by 15°). The other keyframes show faint and dashed, and are
// clicked to go to them; the way between them is dashed, with a dot in the middle of each
// part that bends it. Snapping (on unless switched off, or while Alt is held) puts the
// shape on whole keys: odd sizes on a key's middle, even ones on a border.
//
//   <cd-shape-stage .track=${track} .duration=${1200} .clock=${ms} .keyframe=${i} tool="place" ?snap=${true}
//     @track=${(e) => keep(e.detail)} @keyframe=${(e) => pick(e.detail)}></cd-shape-stage>
//
// With the clock on a keyframe, a change changes it; between two, the first change adds
// a keyframe there with the state the shape has there: that is how a transition is made.
// One drag is one `track` { track, merge, done } with `done` true at its end.
//
// `tool`: "place", "keys" (the keys of the form keys are picked: clicked, dragged over,
// a row with a double click) or "drawing" (the form's cells are drawn on the keys).
// Events (bubbling): `track`, `keyframe` { index, seek } (seek: move the clock there),
// `mode` { mode } (the preview is asked for), `tool` { tool }, `snap` { on }.

import { CdElement } from '../../base/element.js';
import { html, nothing, effect } from '../../base/lit.js';
import { clamp } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { SHAPE_LIMITS, poseDistance, poseMiddle, turnOf } from '../../lib/shape-draw.js';
import {
  changeAt, frameAt, framesOf, frameThere, keysFrame, pasteFrame, phaseAt, removeFrame, setFrame, snapMiddle, snapSize, stateAt,
} from '../../lib/shape-frames.js';
import { outlineOf, stepFor } from '../../lib/shape-outline.js';
import { pieces } from './data.js';
import { arrange, drawArranged, drawColours } from './draw.js';
import { coloursOf, copiedFrame, copyFrame, figureOf, hasPlace, lightUnder, litOn, pieceFor, placeOn, poseOn } from './shape-place.js';
import { keyframeWords, stateWords } from './shape-words.js';
import './shape-pad.js';
import '../../kit/segmented.js';
import '../../kit/select.js';
import '../../kit/button.js';

const t = messages('lighting.animation.shape.stage', {
  view: 'View',
  place: 'Place',
  preview: 'Preview',
  device: 'Place on',
  snap: 'Snap to keys',
  stage: 'The shape on {device}',
  stageHelp: 'Drag the shape to move it, a corner to size it, the dot above it to turn it. Arrow keys move it by a key, with Shift by a quarter; + and − size it, [ and ] turn it; K adds a keyframe, Delete takes one out, Page Up and Page Down go to the one before or after.',
  pickHelp: 'Click keys or drag over them; with Shift they go out again, a double click takes a whole row.',
  pickMap: 'Keys of the shape: {n} picked',
  picked: { one: '{n} key', other: '{n} keys' },
  drawHelp: 'Draw in the box. The keys under it show what will light.',
  pen: 'Pen',
  eraser: 'Eraser',
  fill: 'Fill',
  tools: 'Drawing tool',
  clear: 'Clear',
  done: 'Done',
  cancel: 'Cancel',
  added: 'Keyframe added',
  removed: 'Keyframe taken out',
  pasted: 'Keyframe put in',
  copied: 'Keyframe copied',
  reached: '{keyframe}: {state}',
});

/** The device placed on, kept while the page is open. */
let chosenPiece = '';

/** Room round the device, in CSS pixels. */
const PAD = 12;
/** How near a handle a pointer must be, in CSS pixels: a mouse and a finger. */
const GRIP = 12, GRIP_TOUCH = 24;
/** How far a corner handle stands from the middle at least, in CSS pixels. */
const HANDLE_OFF = 16;

/**
 * The Place | Preview switch.
 * @param {'draw' | 'preview'} mode @param {(mode: 'draw' | 'preview') => void} pick
 */
export function shapeSwitch(mode, pick) {
  return html`<cd-segmented small hide-label class="pat-switch" label=${t('view')} .value=${mode}
    .options=${[{ value: 'draw', label: t('place') }, { value: 'preview', label: t('preview') }]}
    @change=${(/** @type {any} */ e) => { e.stopPropagation(); pick(e.target.value === 'preview' ? 'preview' : 'draw'); }}></cd-segmented>`;
}

/**
 * The track as it is to be kept: a shape that a switch to another motion drops is
 * remembered under the track's number, and given back when it turns into a shape again.
 * @param {Map<number, any>} memory @param {number} i @param {any} before @param {any} after
 */
export function shapeKept(memory, i, before, after) {
  if (before?.motion === 'shape' && after?.motion !== 'shape' && before.shape) memory.set(i, before.shape);
  if (before?.motion !== 'shape' && after?.motion === 'shape' && memory.has(i)) return { ...after, shape: memory.get(i) };
  return after;
}

/** The outlines of forms, in keys round their middle, not turned, for the same form and size. @type {Map<string, number[][]>} */
const outlines = new Map();

/** @param {any} frame */
const outlineKey = (frame) => JSON.stringify([frame.form, frame.keys ?? null, frame.cells ?? null, frame.w, frame.h, frame.line ?? 0]);

/** A keyframe alone, as a shape that stands still, kept for the same keyframe and edge. @type {WeakMap<object, any>} */
const alone = new WeakMap();
/** @param {any} frame @param {any} shape */
function aloneOf(frame, shape) {
  const known = alone.get(frame);
  if (known && known.edge === shape?.edge && known.cover === shape?.cover) return known;
  const s = { keyframes: [frame], edge: shape?.edge, cover: shape?.cover };
  alone.set(frame, s);
  return s;
}

/** A light's box in its device's millimetres: a key's own, a small square round a dot. @param {any} p @param {number} i */
const lightRect = (p, i) => { const l = p.lights[i]; return l.w > 0 && l.h > 0 ? [l.x - l.w / 2, l.y - l.h / 2, l.x + l.w / 2, l.y + l.h / 2] : [l.x - 2, l.y - 2, l.x + 2, l.y + 2]; };

export class CdShapeStage extends CdElement {
  static properties = {
    track: { attribute: false },
    duration: { type: Number },
    clock: { type: Number },
    keyframe: { type: Number },
    tool: {},
    snap: { type: Boolean },
    _piece: { state: true },
    _said: { state: true },
    _count: { state: true },
    _pen: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.track = null;
    this.duration = 1200;
    this.clock = 0;
    this.keyframe = 0;
    /** @type {'place' | 'keys' | 'drawing'} */
    this.tool = 'place';
    this.snap = true;
    this._piece = chosenPiece;
    this._said = '';
    this._count = 0;
    /** @type {'pen' | 'eraser' | 'fill'} */
    this._pen = 'pen';
    this.width = 0;
    /** @type {{ s: number, ox: number, oy: number, height: number, dot: number } | null} */
    this.geo = null;
    /** @type {any} */
    this.drag = null;
    this.changes = 0;
    /** The keys picked while the form keys is chosen, by light. @type {Set<number>} */
    this.picked = new Set();
    /** @type {any} */
    this.pick = null;
    this.cursor = 0;
    /** The stroke being drawn on the form drawing. @type {any} */
    this.drawing = null;
    this.themed = /** @type {ReturnType<typeof drawColours> | null} */ (null);
    this.themedAt = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    const sizes = new ResizeObserver(() => { const w = Math.round(this.getBoundingClientRect().width); if (w && w !== this.width) { this.width = w; this.layout(); } });
    sizes.observe(this);
    this.life.addEventListener('abort', () => sizes.disconnect());
    this.life.addEventListener('abort', effect(() => { void pieces.value; this.requestUpdate(); }));
  }

  /* ─── What is shown ─── */

  get piece() { return pieceFor(pieces.value, this.track, this._piece); }

  get place() { const p = this.piece; return p ? placeOn(pieces.value, this.track, p.id) : null; }

  get shape() { return this.track?.shape; }

  get keyIs() { return /** @type {[number, number]} */ (this.place?.keyIs ?? [1 / 22.5, 1 / 6.25]); }

  /** Where the clock is in a run, the keyframe it is on (-1 between), and the state shown. */
  view() {
    const shape = this.shape, kf = framesOf(shape);
    const k = phaseAt(this.track, this.duration, this.clock);
    const on = frameAt(shape, k, this.keyframe);
    const frame = on >= 0 ? kf[on] : stateAt(shape, k, this.keyIs).frame;
    // On a keyframe, the keyframe itself; between two, the shape as it is there.
    const shown = on >= 0 ? aloneOf(kf[on], shape) : shape;
    const at = on >= 0 ? 0 : k;
    return { k, on, kf, frame, shown, at };
  }

  /** @param {string} type @param {any} detail */
  tell(type, detail) { this.dispatchEvent(new CustomEvent(type, { bubbles: true, detail })); }

  /** @param {any} shape @param {string} merge @param {boolean} [done] */
  send(shape, merge, done = true) { this.tell('track', { track: { ...this.track, shape }, merge, done }); }

  /* ─── Layout and drawing ─── */

  layout() {
    const place = this.place, c = this.canvas;
    if (!place || !this.width) { this.geo = null; this.paint(); return; }
    const p = place.piece;
    const margin = 0.8 * place.mmPerKey;
    const box = [-margin, -margin, p.w + margin, p.h + margin];
    const most = clamp(globalThis.innerHeight * 0.45, 160, this.width > 1600 ? 440 : 340);
    const s = Math.min((this.width - 2 * PAD) / (box[2] - box[0]), most / (box[3] - box[1]), 6);
    const height = Math.round((box[3] - box[1]) * s + 2 * PAD);
    const ox = PAD + ((this.width - 2 * PAD) - (box[2] - box[0]) * s) / 2 - box[0] * s, oy = PAD - box[1] * s;
    this.geo = { s, ox, oy, height, dot: arrange([p], 400).boxes[0]?.dot ?? 2 };
    if (c) {
      const dpr = Math.min(2, globalThis.devicePixelRatio || 1);
      c.width = Math.round(this.width * dpr);
      c.height = Math.round(height * dpr);
      c.style.height = `${height}px`;
    }
    this.paint();
  }

  get canvas() { return /** @type {HTMLCanvasElement | null} */ (this.querySelector('.shp-canvas')); }

  /** A place in keys on the canvas, in CSS pixels. @param {number} x @param {number} y @returns {[number, number]} */
  px(x, y) {
    const g = /** @type {NonNullable<typeof this.geo>} */ (this.geo), place = /** @type {NonNullable<typeof this.place>} */ (this.place);
    const [mx, my] = place.toMm(x, y);
    return [g.ox + mx * g.s, g.oy + my * g.s];
  }

  /** A point of the canvas in keys. @param {number} x @param {number} y @returns {[number, number]} */
  keys(x, y) {
    const g = /** @type {NonNullable<typeof this.geo>} */ (this.geo), place = /** @type {NonNullable<typeof this.place>} */ (this.place);
    return place.toKeys((x - g.ox) / g.s, (y - g.oy) / g.s);
  }

  colours() {
    const now = performance.now();
    if (!this.themed || now - this.themedAt > 500) { this.themed = drawColours(); this.themedAt = now; }
    return this.themed;
  }

  /**
   * A shape's outline at a pose, as lines in CSS pixels: worked out round its middle once
   * for the same form and size, then turned and put in place.
   * @param {any} shown @param {number} at @param {any} frame  The keyframe, when it is one (its outline is kept).
   */
  outline(shown, at, frame) {
    const got = poseOn(shown, at, this.track);
    if (!got) return { lines: [], middle: /** @type {[number, number]} */ ([0, 0]), pose: null };
    const { fig, pose } = got;
    const [a, b] = pose.half;
    const id = frame ? outlineKey(frame) : '';
    let local = id ? outlines.get(id) : undefined;
    if (!local) {
      local = outlineOf(poseDistance(fig, pose), a, b, stepFor(a, b));
      if (id) { if (outlines.size > 96) outlines.clear(); outlines.set(id, local); }
    }
    const middle = poseMiddle(pose, this.keyIs);
    const [s, c] = pose.turn;
    const lines = local.map((l) => {
      const out = new Array(l.length);
      for (let i = 0; i < l.length; i += 2) {
        const [x, y] = this.px(middle[0] + l[i] * c - l[i + 1] * s, middle[1] + l[i] * s + l[i + 1] * c);
        out[i] = x; out[i + 1] = y;
      }
      return out;
    });
    return { lines, middle, pose };
  }

  /** The handles of the shape shown: its corners and the dot above it, in CSS pixels. @param {[number, number]} middle @param {any} pose */
  handles(middle, pose) {
    const [a, b] = pose.half, [s, c] = pose.turn;
    const at = (/** @type {number} */ u, /** @type {number} */ v) => this.px(middle[0] + u * c - v * s, middle[1] + u * s + v * c);
    // On a small shape (a key on a phone) the corners stand off it, so that it can still be taken in the middle.
    const m = this.px(...middle);
    const off = (/** @type {[number, number]} */ p) => {
      const dx = p[0] - m[0], dy = p[1] - m[1], d = Math.hypot(dx, dy);
      return d >= HANDLE_OFF || d === 0 ? p : /** @type {[number, number]} */ ([m[0] + dx / d * HANDLE_OFF, m[1] + dy / d * HANDLE_OFF]);
    };
    const corners = [[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([sx, sy]) => ({ sx, sy, at: off(at(sx * a, sy * b)) }));
    const top = at(0, -b), further = at(0, -b - 1);
    const len = Math.hypot(further[0] - top[0], further[1] - top[1]) || 1;
    const turn = /** @type {[number, number]} */ ([top[0] + (further[0] - top[0]) / len * 28, top[1] + (further[1] - top[1]) / len * 28]);
    return { corners, top, turn };
  }

  /** Each part of the way between keyframes: where it starts and ends, its bend's control and dot, in keys. */
  ways() {
    const kf = framesOf(this.shape), k = this.keyIs;
    const mid = (/** @type {any} */ f) => /** @type {[number, number]} */ ([f.x / k[0], f.y / k[1]]);
    const out = [];
    const n = kf.length;
    const parts = this.shape?.end === 'round' && n > 1 ? n : n - 1;
    for (let i = 0; i < parts; i++) {
      const A = mid(kf[i]), B = mid(kf[(i + 1) % n]);
      const bend = Array.isArray(kf[i].bend) ? kf[i].bend : [0, 0];
      const straight = [(A[0] + B[0]) / 2, (A[1] + B[1]) / 2];
      out.push({ i, A, B, control: [straight[0] + 2 * bend[0], straight[1] + 2 * bend[1]], dot: /** @type {[number, number]} */ ([straight[0] + bend[0], straight[1] + bend[1]]), straight });
    }
    return out;
  }

  paint() {
    const canvas = this.canvas, g = this.geo, place = this.place;
    if (!canvas || !g || !place || !this.shape) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const dpr = canvas.width / Math.max(1, this.width);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, this.width, g.height);
    const theme = this.colours();
    const v = this.view();
    const picking = this.tool === 'keys';
    const frame = picking
      ? place.piece.lights.map((_, i) => /** @type {[number, number, number, number]} */ (this.picked.has(i) ? [255, 255, 255, 0.85] : [0, 0, 0, 0]))
      : litOn(place, this.track, v.shown, v.at);
    const arranged = { width: this.width, height: g.height, boxes: [{ x: g.ox, y: g.oy, k: g.s, piece: place.piece, dot: g.dot }] };
    const focused = this.matches(':focus-within') && this.querySelector('.shp-canvas-wrap')?.matches(':focus-visible');
    drawArranged(ctx, arranged, frame, { ...theme, labels: true, outline: picking && focused ? (cell) => cell === place.piece.cells[this.cursor] : undefined });
    if (picking) { this.paintBox(ctx, theme); return; }
    const line = (/** @type {number[][]} */ lines, /** @type {string} */ colour, /** @type {number} */ width, /** @type {number[]} */ dash) => {
      ctx.setLineDash(dash);
      ctx.lineWidth = width;
      ctx.strokeStyle = colour;
      for (const l of lines) {
        ctx.beginPath();
        for (let i = 0; i < l.length; i += 2) { if (i) ctx.lineTo(l[i], l[i + 1]); else ctx.moveTo(l[i], l[i + 1]); }
        ctx.closePath();
        ctx.stroke();
      }
      ctx.setLineDash([]);
    };
    const halo = 'rgb(0 0 0 / 0.55)', faint = 'rgb(255 255 255 / 0.55)';
    // The way, dashed, with the dots that bend it.
    const ways = this.ways();
    for (const w of ways) {
      const a = this.px(...w.A), b = this.px(...w.B), c = this.px(w.control[0], w.control[1]);
      for (const [colour, width] of /** @type {[string, number][]} */ ([[halo, 3], [faint, 1.25]])) {
        ctx.setLineDash([5, 5]); ctx.lineWidth = width; ctx.strokeStyle = colour;
        ctx.beginPath(); ctx.moveTo(a[0], a[1]); ctx.quadraticCurveTo(c[0], c[1], b[0], b[1]); ctx.stroke();
      }
      ctx.setLineDash([]);
    }
    // The other keyframes, faint.
    v.kf.forEach((f, i) => {
      if (i === v.on) return;
      const { lines } = this.outline(aloneOf(f, this.shape), 0, f);
      line(lines, halo, 3, [4, 4]);
      line(lines, faint, 1.25, [4, 4]);
    });
    for (const w of ways) {
      const d = this.px(...w.dot);
      ctx.beginPath(); ctx.arc(d[0], d[1], 5, 0, Math.PI * 2);
      ctx.fillStyle = theme.accent; ctx.fill(); ctx.lineWidth = 2; ctx.strokeStyle = 'rgb(255 255 255 / 0.9)'; ctx.stroke();
    }
    // The shape as it is now, with its handles; between keyframes dashed.
    const now = this.outline(v.shown, v.at, v.on >= 0 ? v.kf[v.on] : null);
    if (!now.pose) return;
    line(now.lines, halo, 4, []);
    line(now.lines, theme.accent, 2, v.on >= 0 ? [] : [7, 4]);
    const h = this.handles(now.middle, now.pose);
    ctx.setLineDash([]);
    ctx.lineWidth = 1.5; ctx.strokeStyle = theme.accent;
    ctx.beginPath(); ctx.moveTo(h.top[0], h.top[1]); ctx.lineTo(h.turn[0], h.turn[1]); ctx.stroke();
    ctx.fillStyle = '#ffffff';
    ctx.beginPath(); ctx.arc(h.turn[0], h.turn[1], 6, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
    for (const c of h.corners) { ctx.beginPath(); ctx.rect(c.at[0] - 5, c.at[1] - 5, 10, 10); ctx.fill(); ctx.stroke(); }
    const [mx, my] = this.px(...now.middle);
    ctx.beginPath(); ctx.arc(mx, my, 3, 0, Math.PI * 2); ctx.fillStyle = theme.accent; ctx.fill();
  }

  /** The box dragged while keys are picked. @param {CanvasRenderingContext2D} ctx @param {any} theme */
  paintBox(ctx, theme) {
    const d = this.pick;
    if (!d || d.paint !== null) return;
    ctx.strokeStyle = theme.accent;
    ctx.lineWidth = 1.5;
    ctx.setLineDash([4, 3]);
    ctx.strokeRect(Math.min(d.x0, d.x), Math.min(d.y0, d.y), Math.abs(d.x - d.x0), Math.abs(d.y - d.y0));
    ctx.setLineDash([]);
  }

  /* ─── The pointer ─── */

  /** @param {PointerEvent} e @returns {[number, number]} */
  at(e) { const r = /** @type {HTMLCanvasElement} */ (this.canvas).getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; }

  /** Whether snapping goes on: switched on, and Alt not held. @param {{ altKey: boolean }} e */
  snapping(e) { return this.snap && !e.altKey; }

  /** @param {PointerEvent} e */
  down(e) {
    if (e.button !== 0 || !this.geo || !this.place) return;
    if (this.tool === 'keys') { this.keysDown(e); return; }
    const [x, y] = this.at(e);
    const grip = e.pointerType === 'touch' ? GRIP_TOUCH : GRIP;
    const v = this.view();
    const now = this.outline(v.shown, v.at, v.on >= 0 ? v.kf[v.on] : null);
    if (!now.pose) return;
    const h = this.handles(now.middle, now.pose);
    const far = (/** @type {[number, number]} */ p) => Math.hypot(p[0] - x, p[1] - y);
    const near = (/** @type {[number, number]} */ p) => far(p) <= grip;
    const p = this.keys(x, y);
    const base = { pointer: e.pointerId, p0: p, shape0: this.shape, k: v.k, index: v.on, frame0: { ...v.frame }, middle0: now.middle, moved: false, merge: `shape-drag:${++this.changes}` };
    // On the shape itself it is moved, unless a handle is right there: a finger on a small shape takes the shape.
    const d = poseDistance(/** @type {any} */ (figureOf(v.shown)), now.pose);
    const [ts, tc] = now.pose.turn;
    const dx = p[0] - now.middle[0], dy = p[1] - now.middle[1];
    const inside = d(dx * tc + dy * ts, dy * tc - dx * ts) <= 0.15 || far(this.px(...now.middle)) <= 10;
    const handle = (/** @type {[number, number]} */ at) => near(at) && (!inside || far(at) <= 8);
    /** @type {any} */
    let drag = null;
    const corner = h.corners.find((c) => handle(c.at));
    if (handle(h.turn)) drag = { ...base, kind: 'turn', angle0: Math.atan2(p[1] - now.middle[1], p[0] - now.middle[0]) };
    else if (corner) drag = { ...base, kind: 'corner', sx: corner.sx, sy: corner.sy };
    else if (inside) drag = { ...base, kind: 'move' };
    else {
      const way = this.ways().find((w) => near(this.px(...w.dot)));
      if (way) drag = { ...base, kind: 'bend', way, index: way.i };
    }
    if (!drag) {
      // Another keyframe: it is gone to, and moved if dragged.
      const other = v.kf.findIndex((f, i) => i !== v.on && this.hitsFrame(f, p, grip));
      if (other >= 0) {
        const f = v.kf[other];
        drag = { ...base, kind: 'move', index: other, k: f.at, frame0: { ...f }, middle0: [f.x / this.keyIs[0], f.y / this.keyIs[1]] };
        this.tell('keyframe', { index: other, seek: true });
      }
    }
    if (!drag) return;
    e.preventDefault();
    /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId);
    /** @type {HTMLElement | null} */ (this.querySelector('.shp-canvas-wrap'))?.focus({ preventScroll: true });
    this.drag = drag;
  }

  /** Whether a point (in keys) is on keyframe `f` or within a grip of it. @param {any} f @param {[number, number]} p @param {number} grip */
  hitsFrame(f, p, grip) {
    const got = poseOn(aloneOf(f, this.shape), 0, this.track);
    if (!got) return false;
    const middle = poseMiddle(got.pose, this.keyIs);
    const d = poseDistance(got.fig, got.pose);
    const [s, c] = got.pose.turn;
    const dx = p[0] - middle[0], dy = p[1] - middle[1];
    const reach = grip / Math.max(1, /** @type {NonNullable<typeof this.geo>} */ (this.geo).s * /** @type {NonNullable<typeof this.place>} */ (this.place).mmPerKey);
    return d(dx * c + dy * s, dy * c - dx * s) <= reach;
  }

  /** @param {PointerEvent} e */
  move(e) {
    if (this.tool === 'keys') { this.keysMove(e); return; }
    const d = this.drag;
    if (!d || e.pointerId !== d.pointer) return;
    const [x, y] = this.at(e);
    const p = this.keys(x, y);
    if (!d.moved && Math.hypot(p[0] - d.p0[0], p[1] - d.p0[1]) * /** @type {NonNullable<typeof this.geo>} */ (this.geo).s * /** @type {NonNullable<typeof this.place>} */ (this.place).mmPerKey < 3) return;
    d.moved = true;
    const fields = this.dragged(d, p, e);
    this.apply(d, fields, false);
  }

  /** @param {PointerEvent} e */
  up(e) {
    if (this.tool === 'keys') { this.keysUp(); return; }
    const d = this.drag;
    if (!d || e.pointerId !== d.pointer) return;
    this.drag = null;
    if (d.moved && d.last) this.send(d.last, d.merge, true);
  }

  /**
   * The fields a drag changes, for the pointer at `p` (in keys).
   * @param {any} d @param {[number, number]} p @param {PointerEvent} e @returns {Record<string, any>}
   */
  dragged(d, p, e) {
    const f = d.frame0, k = this.keyIs, snap = this.snapping(e);
    const L = SHAPE_LIMITS;
    const picture = (/** @type {number[]} */ m) => ({ x: clamp(m[0] * k[0], -0.5, 1.5), y: clamp(m[1] * k[1], -0.5, 1.5) });
    if (d.kind === 'move') {
      let m = [d.middle0[0] + p[0] - d.p0[0], d.middle0[1] + p[1] - d.p0[1]];
      if (snap) m = snapMiddle(/** @type {[number, number]} */ (m), f.w, f.h, f.turn ?? 0, /** @type {NonNullable<typeof this.place>} */ (this.place).rows);
      return picture(m);
    }
    if (d.kind === 'turn') {
      const angle = Math.atan2(p[1] - d.middle0[1], p[0] - d.middle0[0]);
      let by = (angle - d.angle0) * 180 / Math.PI;
      by -= Math.round(by / 360) * 360;
      d.angle0 = angle;
      d.turn = (d.turn ?? (f.turn ?? 0)) + by;
      const turn = e.shiftKey ? Math.round(d.turn / 15) * 15 : Math.round(d.turn);
      return { turn: clamp(turn, -3600, 3600) || null };
    }
    if (d.kind === 'bend') {
      const w = d.way;
      let bend = [p[0] - w.straight[0], p[1] - w.straight[1]];
      if (snap) bend = bend.map((b) => Math.round(b * 4) / 4);
      bend = bend.map((b) => clamp(b, -L.maxBend, L.maxBend));
      return { bend: bend[0] || bend[1] ? bend : null };
    }
    // A corner: the one across stays where it is.
    const [s, c] = turnOf(f.turn ?? 0);
    const rot = (/** @type {number} */ u, /** @type {number} */ v) => [u * c - v * s, u * s + v * c];
    const a0 = f.w / 2, b0 = f.h / 2;
    const across = rot(-d.sx * a0, -d.sy * b0);
    const O = [d.middle0[0] + across[0], d.middle0[1] + across[1]];
    const dx = p[0] - O[0], dy = p[1] - O[1];
    let w = Math.max(L.minKeys, (dx * c + dy * s) * d.sx), h = Math.max(L.minKeys, (dy * c - dx * s) * d.sy);
    if (e.shiftKey) { const by = Math.max(w / f.w, h / f.h); w = f.w * by; h = f.h * by; }
    if (snap) {
      if (e.shiftKey && f.w && f.h) { const by = Math.max(1, Math.round(Math.max(w, h))) / Math.max(f.w, f.h); w = Math.max(1, Math.round(f.w * by * 2) / 2); h = Math.max(1, Math.round(f.h * by * 2) / 2); } else { w = snapSize(w); h = snapSize(h); }
    } else { w = Math.round(w * 20) / 20; h = Math.round(h * 20) / 20; }
    w = clamp(w, L.minKeys, L.maxKeys); h = clamp(h, L.minKeys, L.maxKeys);
    const half = rot(d.sx * w / 2, d.sy * h / 2);
    let m = [O[0] + half[0], O[1] + half[1]];
    if (snap) m = snapMiddle(/** @type {[number, number]} */ (m), w, h, f.turn ?? 0, /** @type {NonNullable<typeof this.place>} */ (this.place).rows);
    return { w, h, ...picture(m) };
  }

  /**
   * Changes the keyframe a drag or key is on: the one it began on, or a new one at the
   * moment it began (added by the first change), from the shape as it was then.
   * @param {any} d @param {Record<string, any>} fields @param {boolean} done
   */
  apply(d, fields, done) {
    let next, index;
    if (d.index >= 0) { next = setFrame(d.shape0, d.index, fields); index = d.index; } else {
      const got = changeAt(d.shape0, d.k, fields, this.keyIs);
      next = got.shape; index = got.index;
      if (got.added && !d.told) { d.told = true; this.tell('keyframe', { index, seek: false }); }
    }
    d.last = next;
    this.send(next, d.merge, done);
    return { next, index };
  }

  /* ─── The keyboard ─── */

  /** @param {KeyboardEvent} e */
  key(e) {
    if (this.tool === 'keys') { this.keysKey(e); return; }
    const v = this.view();
    const f = v.frame, k = this.keyIs;
    const by = e.shiftKey ? 0.25 : 1;
    const ways = /** @type {Record<string, [number, number]>} */ ({ ArrowLeft: [-by, 0], ArrowRight: [by, 0], ArrowUp: [0, -by], ArrowDown: [0, by] });
    /** @type {Record<string, any> | null} */
    let fields = null;
    const ctrl = e.ctrlKey || e.metaKey;
    if (ways[e.key] && !e.altKey && !ctrl) {
      let m = [f.x / k[0] + ways[e.key][0], f.y / k[1] + ways[e.key][1]];
      if (this.snap && !e.shiftKey) m = snapMiddle(/** @type {[number, number]} */ (m), f.w, f.h, f.turn ?? 0, /** @type {NonNullable<typeof this.place>} */ (this.place).rows);
      fields = { x: clamp(m[0] * k[0], -0.5, 1.5), y: clamp(m[1] * k[1], -0.5, 1.5) };
    } else if ((e.key === '+' || e.key === '=' || e.key === '-' || e.key === '−' || e.key === '_') && !ctrl) {
      const grow = e.key === '+' || e.key === '=' ? 1 : -1, step = e.shiftKey ? 0.5 : 1;
      const w = clamp(f.w + grow * step, SHAPE_LIMITS.minKeys, SHAPE_LIMITS.maxKeys), h = clamp(f.h + grow * step, SHAPE_LIMITS.minKeys, SHAPE_LIMITS.maxKeys);
      let m = [f.x / k[0], f.y / k[1]];
      if (this.snap) m = snapMiddle(/** @type {[number, number]} */ (m), w, h, f.turn ?? 0, /** @type {NonNullable<typeof this.place>} */ (this.place).rows);
      fields = { w, h, x: clamp(m[0] * k[0], -0.5, 1.5), y: clamp(m[1] * k[1], -0.5, 1.5) };
    } else if ((e.key === '[' || e.key === ']') && !ctrl) {
      const turn = (f.turn ?? 0) + (e.key === ']' ? 1 : -1) * (e.shiftKey ? 1 : 15);
      fields = { turn: clamp(turn, -3600, 3600) || null };
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && v.on >= 0 && v.kf.length > 1) {
      e.preventDefault();
      this.send(removeFrame(this.shape, v.on), `shape-remove:${++this.changes}`);
      this.tell('keyframe', { index: Math.max(0, v.on - 1), seek: true });
      this._said = t('removed');
      return;
    } else if (e.key.toLowerCase() === 'k' && !ctrl && !e.altKey) {
      e.preventDefault();
      e.stopPropagation();
      this.addHere();
      return;
    } else if (ctrl && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      copyFrame(f);
      this._said = t('copied');
      return;
    } else if (ctrl && e.key.toLowerCase() === 'v' && copiedFrame()) {
      e.preventDefault();
      const got = pasteFrame(this.shape, copiedFrame(), v.k);
      if (got.index >= 0) { this.send(got.shape, `shape-paste:${++this.changes}`); this.tell('keyframe', { index: got.index, seek: false }); this._said = t('pasted'); }
      return;
    } else if ((e.key === 'PageUp' || e.key === 'PageDown') && v.kf.length) {
      e.preventDefault();
      const before = v.kf.filter((x) => x.at < v.k - 1e-9).length;
      const to = e.key === 'PageUp' ? (v.on >= 0 ? v.on - 1 : before - 1) : (v.on >= 0 ? v.on + 1 : before);
      const i = clamp(to, 0, v.kf.length - 1);
      this.tell('keyframe', { index: i, seek: true });
      this.say(v.kf[i], keyframeWords(i, v.kf.length));
      return;
    }
    if (!fields) return;
    e.preventDefault();
    const d = { index: v.on, k: v.k, shape0: this.shape, merge: `shape-key:${++this.changes}` };
    const { next, index } = this.apply(d, fields, true);
    this.say(framesOf(next)[index]);
  }

  /** Adds a keyframe at the clock with the state the shape has there. */
  addHere() {
    const v = this.view();
    const got = frameThere(this.shape, v.k, this.keyIs, this.keyframe);
    if (got.added) { this.send(got.shape, `shape-add:${++this.changes}`); this._said = t('added'); }
    this.tell('keyframe', { index: got.index, seek: false });
  }

  /** Says where the shape is, for screen readers, after which keyframe it is when given. @param {any} frame @param {string} [which] */
  say(frame, which = '') {
    const place = this.place;
    if (!frame || !place) return;
    const i = lightUnder(place, [frame.x / this.keyIs[0], frame.y / this.keyIs[1]]);
    const state = stateWords(frame, i >= 0 ? place.piece.lights[i].label ?? '' : '');
    this._said = which ? t('reached', { keyframe: which, state }) : state;
  }

  /* ─── Keys of the form keys ─── */

  /** The keys the form keys starts with: its own keys, else the keys the shape lights now. */
  startPicking() {
    const place = this.place;
    this.picked = new Set();
    if (!place) return;
    const v = this.view();
    const lights = place.piece.lights;
    if (v.frame.form === 'keys' && Array.isArray(v.frame.keys)) {
      lights.forEach((l, i) => { if (l.key && v.frame.keys.includes(l.key)) this.picked.add(i); });
    } else {
      litOn(place, this.track, v.shown, v.at).forEach((c, i) => { if (c[3] > 0.5 && hasPlace(lights[i].key)) this.picked.add(i); });
    }
    this._count = this.picked.size;
    this.cursor = [...this.picked][0] ?? lights.findIndex((l) => hasPlace(l.key));
    if (this.cursor < 0) this.cursor = 0;
  }

  /** The light of the device at a point of the canvas, or -1. @param {number} x @param {number} y */
  lightAt(x, y) {
    const g = this.geo, place = this.place;
    if (!g || !place) return -1;
    const mx = (x - g.ox) / g.s, my = (y - g.oy) / g.s;
    let best = -1, bd = Infinity;
    place.piece.lights.forEach((l, i) => {
      const r = lightRect(place.piece, i);
      if (mx < r[0] - 1 || mx > r[2] + 1 || my < r[1] - 1 || my > r[3] + 1) return;
      const d = Math.hypot(mx - l.x, my - l.y);
      if (d < bd) { bd = d; best = i; }
    });
    return best;
  }

  /** @param {number} i @param {boolean} on */
  setPicked(i, on) {
    const l = this.place?.piece.lights[i];
    if (!l || !hasPlace(l.key)) return;
    if (on) this.picked.add(i); else this.picked.delete(i);
    this._count = this.picked.size;
  }

  /** @param {PointerEvent} e */
  keysDown(e) {
    const [x, y] = this.at(e);
    const i = this.lightAt(x, y);
    /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId);
    if (i >= 0) {
      const on = e.shiftKey ? false : !this.picked.has(i);
      this.setPicked(i, on);
      this.cursor = i;
      this.pick = { x0: x, y0: y, x, y, remove: e.shiftKey, paint: on };
    } else this.pick = { x0: x, y0: y, x, y, remove: e.shiftKey, paint: null };
    this.paint();
  }

  /** @param {PointerEvent} e */
  keysMove(e) {
    const d = this.pick;
    if (!d) return;
    const [x, y] = this.at(e);
    d.x = x; d.y = y;
    if (d.paint !== null) { const i = this.lightAt(x, y); if (i >= 0) this.setPicked(i, d.paint); }
    this.paint();
  }

  keysUp() {
    const d = this.pick, g = this.geo, place = this.place;
    this.pick = null;
    if (d && d.paint === null && g && place) {
      const [l, r] = [Math.min(d.x0, d.x), Math.max(d.x0, d.x)], [top, bottom] = [Math.min(d.y0, d.y), Math.max(d.y0, d.y)];
      place.piece.lights.forEach((li, i) => {
        const px = g.ox + li.x * g.s, py = g.oy + li.y * g.s;
        if (px >= l && px <= r && py >= top && py <= bottom) this.setPicked(i, !d.remove);
      });
    }
    this.paint();
  }

  /** A whole row of keys, with a double click. @param {MouseEvent} e */
  keysRow(e) {
    const place = this.place;
    if (this.tool !== 'keys' || !place) return;
    const r = /** @type {HTMLCanvasElement} */ (this.canvas).getBoundingClientRect();
    const i = this.lightAt(e.clientX - r.left, e.clientY - r.top);
    if (i < 0) return;
    const here = place.piece.lights[i];
    const row = place.piece.lights.flatMap((l, n) => (Math.abs(l.y - here.y) < Math.max(here.h, 1) / 2 && hasPlace(l.key) ? [n] : []));
    const on = !row.every((n) => this.picked.has(n));
    for (const n of row) this.setPicked(n, on);
    this.paint();
  }

  /** @param {KeyboardEvent} e */
  keysKey(e) {
    const place = this.place;
    if (!place) return;
    const ways = /** @type {Record<string, [number, number]>} */ ({ ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] });
    if (ways[e.key]) {
      e.preventDefault();
      const [dx, dy] = ways[e.key], here = place.piece.lights[this.cursor];
      let best = -1, bd = Infinity;
      place.piece.lights.forEach((l, i) => {
        if (!hasPlace(l.key)) return;
        const x = l.x - here.x, y = l.y - here.y, along = x * dx + y * dy, side = Math.abs(x * dy - y * dx);
        if (along <= 0.5) return;
        const d = along + side * 3;
        if (d < bd) { bd = d; best = i; }
      });
      if (best >= 0) this.cursor = best;
      this._said = place.piece.lights[this.cursor]?.label ?? '';
      this.paint();
    } else if (e.key === ' ') {
      e.preventDefault();
      this.setPicked(this.cursor, !this.picked.has(this.cursor));
      this.paint();
    } else if (e.key === 'Enter') { e.preventDefault(); this.keysDone(); } else if (e.key === 'Escape') { e.preventDefault(); this.tell('tool', { tool: 'place' }); }
  }

  /** The picked keys become the keyframe's form. */
  keysDone() {
    const place = this.place;
    const codes = [...this.picked].sort((a, b) => a - b).map((i) => place?.piece.lights[i]?.key).filter((c) => hasPlace(c));
    if (place && codes.length) {
      const v = this.view();
      const got = changeAt(this.shape, v.k, (f) => keysFrame(f, /** @type {string[]} */ (codes), place.toPicture), this.keyIs, this.keyframe);
      this.send(got.shape, `shape-keys:${++this.changes}`);
      if (got.index !== v.on) this.tell('keyframe', { index: got.index, seek: false });
    }
    this.tell('tool', { tool: 'place' });
  }

  /* ─── Drawing the form drawing ─── */

  /** The drawing's cells as the pad has them. @param {string[]} rows */
  sheetOf(rows) {
    const h = Math.max(1, rows.length), w = Math.max(1, ...rows.map((r) => r.length));
    const f = new Uint8Array(w * h);
    rows.forEach((r, y) => [...r].forEach((c, x) => { if (c === '1') f[y * w + x] = 1; }));
    return { w, h, frames: [f] };
  }

  /** @param {any} detail */
  drawn(detail) {
    const v = this.view();
    const cells = v.frame.cells ?? ['1'];
    const { w, h } = this.sheetOf(cells);
    const f = /** @type {Uint8Array} */ (detail.frame);
    const rows = Array.from({ length: h }, (_, y) => Array.from({ length: w }, (_, x) => (f[y * w + x] ? '1' : '.')).join(''));
    const d = this.drawing && this.drawing.merge === detail.merge ? this.drawing : { index: v.on, k: v.k, shape0: this.shape, merge: detail.merge };
    this.drawing = d;
    const { index } = this.apply(d, { form: 'drawing', cells: rows }, detail.done);
    d.index = index;
    d.shape0 = d.last;
    if (detail.done) this.drawing = null;
  }

  /** @param {'clear'} what */
  drawAll(what) {
    const v = this.view();
    const rows = (v.frame.cells ?? ['1']).map((/** @type {string} */ r) => (what === 'clear' ? '.'.repeat(r.length) : r));
    this.apply({ index: v.on, k: v.k, shape0: this.shape, merge: `shape-clear:${++this.changes}` }, { form: 'drawing', cells: rows }, true);
  }

  padFor() {
    const place = this.place, v = this.view();
    if (!place) return nothing;
    const f = v.frame, k = this.keyIs;
    const m = [f.x / k[0], f.y / k[1]];
    const a = place.toMm(m[0] - f.w / 2, m[1] - f.h / 2), b = place.toMm(m[0] + f.w / 2, m[1] + f.h / 2);
    const box = [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[0], b[0]), Math.max(a[1], b[1])];
    const colours = coloursOf(this.track);
    const c = colours[Math.min(Math.max((f.color ?? 1) - 1, 0), colours.length - 1)];
    const hex = `#${c.map((x) => x.toString(16).padStart(2, '0')).join('')}`;
    // Drawn as it stands, not turned: the cells lie over the keys they light.
    const upright = { ...f };
    delete upright.turn;
    return html`<cd-shape-pad .sheet=${this.sheetOf(f.cells ?? ['1'])} .frame=${0} .track=${{ colors: [hex] }} .piece=${place.piece} .tool=${this._pen} .colour=${1}
      .box=${box} .shown=${litOn(place, this.track, aloneOf(upright, this.shape), 0)}
      @cells=${(/** @type {any} */ e) => { e.stopPropagation(); this.drawn(e.detail); }}
      @colour=${(/** @type {Event} */ e) => e.stopPropagation()} @frame-step=${(/** @type {Event} */ e) => e.stopPropagation()}></cd-shape-pad>`;
  }

  /* ─── Lit ─── */

  /** @param {Map<string, unknown>} changed */
  updated(changed) {
    if (changed.has('tool') && this.tool === 'keys') this.startPicking();
    // Picked in the fields, which stand under the stage on a phone: the stage comes into view.
    if (changed.has('tool') && (this.tool === 'keys' || this.tool === 'drawing')) this.scrollIntoView({ block: 'nearest' });
    if (changed.has('tool') || changed.has('_piece')) { this.width = Math.round(this.getBoundingClientRect().width); this.layout(); } else this.paint();
  }

  render() {
    const tr = this.track;
    if (!tr) return nothing;
    const all = pieces.value, piece = this.piece;
    const picking = this.tool === 'keys', drawing = this.tool === 'drawing';
    return html`<div class="shp-stage">
      <div class="pat-head">
        ${shapeSwitch('draw', (mode) => this.tell('mode', { mode }))}
        <div class="shp-head-end">
          <cd-button small icon="target" label=${t('snap')} .pressed=${this.snap} data-role="snap"
            @click=${() => this.tell('snap', { on: !this.snap })}></cd-button>
          ${all.length > 1 ? html`<cd-select small hide-label class="pat-device" label=${t('device')} .value=${piece?.id ?? ''}
            .options=${all.map((p) => ({ value: p.id, label: p.name }))}
            @change=${(/** @type {any} */ e) => { e.stopPropagation(); this._piece = chosenPiece = String(e.target.value); }}></cd-select>` : nothing}
        </div>
      </div>
      ${drawing ? html`<p class="help shp-help">${t('drawHelp')}</p>${this.padFor()}
        <div class="shp-tool-bar">
          <cd-segmented small label=${t('tools')} hide-label .value=${this._pen}
            .options=${[{ value: 'pen', label: t('pen'), icon: 'edit' }, { value: 'eraser', label: t('eraser'), icon: 'eraser' }, { value: 'fill', label: t('fill'), icon: 'fill' }]}
            @change=${(/** @type {any} */ e) => { e.stopPropagation(); this._pen = e.target.value; }}></cd-segmented>
          <cd-button small ghost icon="trash" label=${t('clear')} @click=${() => this.drawAll('clear')}></cd-button>
          <span class="shp-tool-gap"></span>
          <cd-button small primary label=${t('done')} data-role="shape-drawn" @click=${() => this.tell('tool', { tool: 'place' })}></cd-button>
        </div>`
        : html`<div class="shp-canvas-wrap" tabindex="0" role="application"
          aria-label=${picking ? t('pickMap', { n: this._count }) : t('stage', { device: piece?.name ?? '' })}
          aria-description=${picking ? t('pickHelp') : t('stageHelp')}
          @keydown=${(/** @type {KeyboardEvent} */ e) => this.key(e)} @focus=${() => this.paint()} @blur=${() => this.paint()}>
          <canvas class=${picking ? 'shp-canvas is-picking' : 'shp-canvas'}
            @pointerdown=${(/** @type {PointerEvent} */ e) => this.down(e)} @pointermove=${(/** @type {PointerEvent} */ e) => this.move(e)}
            @pointerup=${(/** @type {PointerEvent} */ e) => this.up(e)} @pointercancel=${(/** @type {PointerEvent} */ e) => this.up(e)}
            @dblclick=${(/** @type {MouseEvent} */ e) => this.dbl(e)}></canvas>
        </div>
        ${picking ? html`<div class="shp-tool-bar">
          <p class="help">${t('pickHelp')}</p>
          <span class="shp-tool-gap"></span>
          <span class="anim-draw-count" role="status">${t('picked', { n: this._count })}</span>
          <cd-button small label=${t('cancel')} @click=${() => this.tell('tool', { tool: 'place' })}></cd-button>
          <cd-button small primary label=${t('done')} data-role="shape-keys-done" ?disabled=${!this._count} @click=${() => this.keysDone()}></cd-button>
        </div>` : nothing}`}
      <span class="pat-said" aria-live="polite">${this._said}</span>
    </div>`;
  }

  /** A double click: a whole row of keys, or a bend taken out. @param {MouseEvent} e */
  dbl(e) {
    if (this.tool === 'keys') { this.keysRow(e); return; }
    const r = /** @type {HTMLCanvasElement} */ (this.canvas).getBoundingClientRect();
    const x = e.clientX - r.left, y = e.clientY - r.top;
    const way = this.ways().find((w) => { const d = this.px(...w.dot); return Math.hypot(d[0] - x, d[1] - y) <= GRIP; });
    if (way) this.send(setFrame(this.shape, way.i, { bend: null }), `shape-bend:${++this.changes}`);
  }

  firstUpdated() { this.width = Math.round(this.getBoundingClientRect().width); this.layout(); }
}
customElements.define('cd-shape-stage', CdShapeStage);
