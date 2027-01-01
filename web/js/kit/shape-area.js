// @ts-check
// <cd-shape-area>: a drawing made of simple shapes (rectangles, circles, arcs, lines,
// texts and pictures) that something else sends: the drawing area of a device's own page,
// which its manufacturer's module draws (docs/makers/module.md, "Drawing areas").
//
//   <cd-shape-area label="The current of both strips" width="320" height="86"
//     .load=${async () => shapes} fps="10"></cd-shape-area>
//
// API
// - `width`, `height`: its own units, which the shapes are in; it is as wide as its place
//   and as high as that makes it.
// - `label`: what it shows, for screen readers.
// - `load`: gives the shapes (`Shape` in crates/candela-core/src/page.rs); asked `fps`
//   times a second, only while it is in view, and never again before the last answer.
//   When it fails, the drawing stays, dimmed, and it asks again after a while.
// - `touch`: gets what the pointer does: ('down' | 'move' | 'up', x, y). Without it, it
//   takes none.
//
// Colours are the theme's by name (text, dim, line, panel, accent, good, warn, bad) or
// #rrggbb. Everything is drawn on a canvas: nothing in it can be a link, a script or a
// part of the page.

import { CdElement } from '../base/element.js';
import { html } from '../base/lit.js';
import { cancelFrame, entrySize, fitCanvas, frame, onColors, reducedMotion, themeColors, watchSize, watchView } from './clock.js';
import { clamp, num } from '../lib/util.js';
import { keyed } from '../lib/page-key.js';

/** @typedef {{ is: string, [key: string]: any }} Shape */

const COLOURS = { text: '--text', dim: '--text-2', line: '--line-strong', panel: '--surface-3', accent: '--accent', good: '--ok', warn: '--warn', bad: '--bad' };
/** How long it waits after a failed answer, in ms. */
const RETRY = 2000;
/** Moves are sent at most this often, in ms. */
const MOVE = 50;

export class CdShapeArea extends CdElement {
  static properties = {
    label: {},
    width: { type: Number },
    height: { type: Number },
    fps: { type: Number },
    load: { attribute: false },
    touch: { attribute: false },
    failed: { state: true },
  };

  #visible = false;
  /** @type {{ w: number, h: number, dpr: number } | null} */
  #size = null;
  /** @type {AbortSignal | null} */
  #wired = null;
  /** @type {Shape[]} */
  #shapes = [];
  /** The shapes as they came, to draw only what is new. */
  #drawn = '';
  #timer = 0;
  #asking = false;
  /** @type {{ version: number, values: Record<keyof typeof COLOURS, string> } | null} */
  #colors = null;
  /** The pictures its shapes name, by address. @type {Map<string, HTMLImageElement>} */
  #pictures = new Map();
  #font = '';
  #moved = 0;

  constructor() {
    super();
    this.label = '';
    this.width = 320;
    this.height = 100;
    this.fps = 10;
    /** @type {(() => Promise<Shape[]>) | null} */
    this.load = null;
    /** @type {((what: 'down' | 'move' | 'up', x: number, y: number) => void) | null} */
    this.touch = null;
    this.failed = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'shape-area';
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    clearTimeout(this.#timer);
    this.#timer = 0;
    cancelFrame(this);
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (changed.has('width') || changed.has('height')) this.style.setProperty('--kit-shape-aspect', `${Math.max(1, this.width)} / ${Math.max(1, this.height)}`);
  }

  updated() {
    if (this.#wired === this.life) return;
    this.#wired = this.life;
    watchSize(this, (e) => { this.#size = entrySize(e); this.#again(); }, this.life, { devicePixels: true });
    watchView(this, (v) => {
      this.#visible = v;
      if (v) this.#ask();
    }, this.life);
    onColors(this, this.life);
    document.addEventListener('visibilitychange', () => { if (!document.hidden) this.#ask(); }, { signal: this.life });
  }

  /** Asks for the shapes now, then again as often as it may. */
  async #ask() {
    clearTimeout(this.#timer);
    this.#timer = 0;
    if (this.#asking || !this.#visible || document.hidden || !this.load || !this.isConnected) return;
    this.#asking = true;
    const from = performance.now();
    let wait = RETRY;
    try {
      const shapes = await this.load();
      this.#shapes = Array.isArray(shapes) ? shapes : [];
      this.failed = false;
      // With less motion asked for, twice a second.
      wait = Math.max(0, 1000 / clamp(num(this.fps, 10), 0.1, reducedMotion() ? 2 : 30) - (performance.now() - from));
      const now = JSON.stringify(this.#shapes);
      if (now !== this.#drawn) {
        this.#drawn = now;
        frame(this);
      }
    } catch {
      this.failed = true;
    }
    this.#asking = false;
    if (this.isConnected) this.#timer = window.setTimeout(() => this.#ask(), wait);
  }

  #again() { frame(this); }

  /** The colour of a paint. @param {unknown} p */
  #paint(p) {
    const name = String(p ?? '');
    const own = /** @type {Record<string, string>} */ (this.#colors?.values ?? {});
    return Object.hasOwn(COLOURS, name) ? own[name] : /^#[0-9a-f]{6}$/i.test(name) ? name : 'transparent';
  }

  /** A picture, drawn once it is there. Only this service's own. @param {string} address */
  #picture(address) {
    let img = this.#pictures.get(address);
    if (!img && address.startsWith('/api/')) {
      img = new Image();
      img.onload = () => this.#again();
      img.src = keyed(address);
      this.#pictures.set(address, img);
    }
    return img?.complete && img.naturalWidth ? img : null;
  }

  /** Draws the shapes. Called by the kit's clock. */
  draw() {
    const canvas = this.querySelector('canvas');
    const z = this.#size;
    if (!canvas || !z || !z.w || !z.h) return;
    const before = this.#colors;
    this.#colors = themeColors(this, COLOURS, before);
    if (this.#colors !== before || !this.#font) this.#font = getComputedStyle(this).fontFamily;
    const ctx = fitCanvas(canvas, z.w, z.h, z.dpr);
    ctx.clearRect(0, 0, z.w, z.h);
    ctx.save();
    ctx.scale(z.w / Math.max(1, this.width), z.h / Math.max(1, this.height));
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    for (const s of this.#shapes) this.#shape(ctx, s);
    ctx.restore();
  }

  /** @param {CanvasRenderingContext2D} ctx @param {Shape} s */
  #shape(ctx, s) {
    const at = (Array.isArray(s.at) ? s.at : []).map((v) => num(v));
    ctx.lineWidth = Math.max(0, num(s.width, 1));
    ctx.beginPath();
    if (s.is === 'rect') {
      const [x, y, w, h] = at;
      ctx.roundRect(x, y, Math.max(0, w), Math.max(0, h), clamp(num(s.round), 0, Math.max(0, Math.min(w, h) / 2)));
    } else if (s.is === 'circle') ctx.arc(at[0], at[1], Math.max(0, at[2]), 0, Math.PI * 2);
    else if (s.is === 'arc') {
      const of = (/** @type {unknown} */ deg) => ((num(deg) - 90) * Math.PI) / 180;
      ctx.arc(at[0], at[1], Math.max(0, at[2]), of(s.from), of(s.to));
    } else if (s.is === 'path') {
      const points = Array.isArray(s.points) ? s.points : [];
      points.forEach((p, i) => (i ? ctx.lineTo(num(p[0]), num(p[1])) : ctx.moveTo(num(p[0]), num(p[1]))));
      if (s.fill) ctx.closePath();
    } else if (s.is === 'text') {
      ctx.font = `600 ${Math.max(1, num(s.size, 12))}px ${this.#font}`;
      ctx.textAlign = s.align === 'center' ? 'center' : s.align === 'right' ? 'right' : 'left';
      ctx.fillStyle = this.#paint(s.fill);
      ctx.fillText(this.say(String(s.text ?? '')), at[0], at[1]);
      return;
    } else if (s.is === 'picture') {
      const img = this.#picture(String(s.file ?? ''));
      if (img) ctx.drawImage(img, at[0], at[1], at[2], at[3]);
      return;
    } else return;
    if (s.fill) { ctx.fillStyle = this.#paint(s.fill); ctx.fill(); }
    if (s.line) { ctx.strokeStyle = this.#paint(s.line); ctx.stroke(); }
  }

  /** A text of the drawing in the language on show: its owner may set another way to say it. @param {string} text */
  say(text) { return text; }

  /** @param {PointerEvent} e @param {'down' | 'move' | 'up'} what */
  #pointer(e, what) {
    if (!this.touch || (what === 'down' ? e.button !== 0 : !this.hasAttribute('data-held'))) return;
    const box = /** @type {HTMLElement} */ (e.currentTarget);
    if (what === 'down') {
      box.setPointerCapture(e.pointerId);
      this.setAttribute('data-held', '');
    } else if (what === 'up') this.removeAttribute('data-held');
    const now = performance.now();
    if (what === 'move' && now - this.#moved < MOVE) return;
    this.#moved = now;
    const r = box.getBoundingClientRect();
    const x = clamp(((e.clientX - r.left) / Math.max(1, r.width)) * this.width, 0, this.width);
    const y = clamp(((e.clientY - r.top) / Math.max(1, r.height)) * this.height, 0, this.height);
    this.touch(what, x, y);
  }

  render() {
    this.toggleAttribute('data-touch', !!this.touch);
    this.toggleAttribute('data-failed', this.failed);
    return html`<canvas role="img" aria-label=${this.label}
      @pointerdown=${(/** @type {PointerEvent} */ e) => this.#pointer(e, 'down')}
      @pointermove=${(/** @type {PointerEvent} */ e) => this.#pointer(e, 'move')}
      @pointerup=${(/** @type {PointerEvent} */ e) => this.#pointer(e, 'up')}
      @pointercancel=${(/** @type {PointerEvent} */ e) => this.#pointer(e, 'up')}></canvas>`;
  }
}
customElements.define('cd-shape-area', CdShapeArea);
