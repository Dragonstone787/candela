// @ts-check
// <cd-device-art>: a device drawn as itself, with its LEDs in the colours they
// show; off, identifying (blinking white, as the device does) or disconnected.
//
// The drawing (a front view in millimetres, lib/drawing.js) is SVG; the LEDs
// are a canvas with the same transform, drawn on the kit's clock when their
// colours change, never while out of view, and without reading the layout.

import { CdElement } from '../base/element.js';
import { html, nothing, svg } from '../base/lit.js';
import { detailAt, LED_ON_MIN, ledGeometry, wholeMm } from '../lib/drawing.js';
import { Pace } from '../lib/frames.js';
import { cancelFrame, entrySize, fitCanvas, frame, frameIn, onColors, reducedMotion, themeColors, watchSize, watchView } from './clock.js';
import { messages } from '../lib/i18n.js';

/** The drawing's words, in one place for translating. */
const tr = messages('shell.kit.device-art', {
  label: 'Device',
  off: 'lighting off',
  identify: 'identifying',
  disconnected: 'Disconnected',
});

/**
 * Where the colours of LEDs come from: frames of every LED of the PC (the
 * service's preview: a type byte, a 4-byte generation, then red, green and blue
 * of each LED), and a way to hear of each new frame (`watch` returns the way
 * to stop). drawings.js has the live one (`liveLeds`).
 * @typedef {{ readonly frame: Uint8Array | null, watch(fn: () => void): () => void }} LedFeed
 */

/**
 * A drawing, as lib/drawing.js makes it (or as the service sends it, checked by
 * normalizeDrawing): its size in millimetres, its paths, its LEDs, and where its
 * screen is, if it has one. `picture`: a photo of the product under it all.
 * @typedef {{ size_mm: number[], full_mm?: number[] | null, picture?: string | null, paths: { d: string, role?: string, lod?: number }[], leds: any[], screen?: { rect_mm?: number[], round?: boolean } | null }} Drawing
 */

/** The custom properties the LED canvas takes its colours from (device-art.css). */
const COLOURS = { rim: '--kit-art-rim', off: '--kit-art-off' };

/** Counts the screens' clip paths, for their ids. */
let clips = 0;

/** The longest side of a drawing that counts as a thumbnail (a list's rows), in px. */
const THUMB = 96;

/** How identify blinks: as the service blinks the device (drawings.js, blinkLeds), white then dark. */
const BLINK = { on: 450, off: 250 };

/**
 * A device's `drawing` with its LEDs: their colours come from `feed` (the live
 * preview; `start` is where the device's LEDs begin in its frames, -1 when
 * effects don't drive it), or from `colors` (red, green, blue of each LED) when
 * there is no feed. `state`:
 *
 * - "off": its lighting is off: the LEDs are drawn dark;
 * - "identify": it is blinking white to be found in the PC, and its drawing
 *   blinks with it (steady white when the system asks for less motion);
 * - "disconnected": greyed out, no LEDs, and it says so.
 *
 * `note` is a line on the drawing ("Runs its own lighting"). For screen readers
 * it is an image named `label` and its state. Its height comes from the page
 * (it fills it, `fill`), or from the drawing's proportions.
 */
export class CdDeviceArt extends CdElement {
  static properties = {
    drawing: { attribute: false },
    label: {},
    feed: { attribute: false },
    start: { type: Number },
    colors: { attribute: false },
    state: { reflect: true },
    note: {},
    picture: {},
    pad: { type: Number },
    fill: { type: Boolean, reflect: true },
  };

  #visible = false;
  /** @type {{ w: number, h: number, dpr: number } | null} */
  #size = null;
  /** @type {ReturnType<typeof ledGeometry> | null} */
  #geo = null;
  /** @type {{ version: number, values: Record<keyof typeof COLOURS, string> } | null} */
  #colors = null;
  #drawnColors = -1;
  /** The LED bytes it drew last, to skip frames that change nothing. */
  #last = new Uint8Array(0);
  #dirty = true;
  #pace = new Pace();
  /** @type {(() => void) | null} */
  #unfeed = null;
  /** @type {AbortSignal | null} */
  #wired = null;
  /** @type {HTMLCanvasElement | null} */
  #canvas = null;
  /** @type {SVGSVGElement | null} */
  #svg = null;
  #blinkFrom = 0;
  /** Whether the last drawing was the white of identify. */
  #white = false;
  #timer = 0;
  #wakeAt = 0;
  #clip = `kit-art-clip-${++clips}`;

  constructor() {
    super();
    /** @type {Drawing | null} */
    this.drawing = null;
    this.label = '';
    /** @type {LedFeed | null} */
    this.feed = null;
    this.start = -1;
    /** @type {ArrayLike<number> | null} */
    this.colors = null;
    /** @type {'' | 'off' | 'identify' | 'disconnected'} */
    this.state = '';
    this.note = '';
    /** An image (address) for the device's screen, when the drawing has one. */
    this.picture = '';
    this.pad = 8;
    this.fill = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'device-art';
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#unwatchFeed();
    clearTimeout(this.#timer);
    this.#timer = 0;
    cancelFrame(this);
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (changed.has('drawing')) {
      const d = this.drawing;
      this.#geo = d ? ledGeometry(d) : null;
      this.#last = new Uint8Array(0);
      if (d) this.style.setProperty('--kit-art-aspect', `${Math.max(1, wholeMm(d)[0])} / ${Math.max(1, wholeMm(d)[1])}`);
    }
    if (changed.has('pad')) this.style.setProperty('--kit-art-pad', `${this.#pad()}px`);
    if (changed.has('state')) this.#blinkFrom = performance.now();
    if (changed.has('feed') && this.#visible) this.#watchFeed();
    this.#dirty = true;
  }

  updated() {
    this.#wire();
    frame(this);
  }

  #wire() {
    if (this.#wired === this.life) return;
    this.#wired = this.life;
    this.#canvas = this.querySelector('.kit-art-leds');
    this.#svg = this.querySelector('.kit-art-svg');
    const box = this.querySelector('.kit-art');
    if (!box) return;
    watchSize(box, (e) => {
      this.#size = entrySize(e);
      this.#dirty = true;
      this.#lod();
      frame(this);
    }, this.life, { devicePixels: true });
    watchView(this, (v) => {
      this.#visible = v;
      // Frames are listened to only while it shows.
      if (v) {
        this.#watchFeed();
        this.#dirty = true;
        frame(this);
      } else this.#unwatchFeed();
    }, this.life);
    onColors(this, this.life);
  }

  #watchFeed() {
    this.#unwatchFeed();
    const f = this.feed;
    if (f && this.isConnected) this.#unfeed = f.watch(() => frame(this));
  }

  #unwatchFeed() {
    this.#unfeed?.();
    this.#unfeed = null;
  }

  /** The drawing's scale and offset in the box (CSS px): as the SVG, inset by the padding, places it. */
  #place() {
    const d = this.drawing, z = this.#size;
    if (!d || !z) return null;
    const [W, H] = wholeMm(d);
    const pad = this.#pad();
    const s = Math.max(0.001, Math.min((z.w - 2 * pad) / W, (z.h - 2 * pad) / H));
    return { s, ox: (z.w - W * s) / 2, oy: (z.h - H * s) / 2 };
  }

  #pad() {
    return Math.max(0, Number.isFinite(this.pad) ? this.pad : 8);
  }

  /** How much detail shows: more as the drawing gets bigger. */
  #lod() {
    const p = this.#place();
    if (!p || !this.#svg || !this.drawing) return;
    const [w, h] = wholeMm(this.drawing);
    this.#svg.dataset.lod = String(detailAt(w * p.s, h * p.s));
  }

  /** Draws again in `ms`, unless a drawing sooner is already due. @param {number} ms */
  #wake(ms) {
    const at = performance.now() + ms;
    if (this.#timer && this.#wakeAt <= at) return;
    clearTimeout(this.#timer);
    this.#wakeAt = at;
    this.#timer = window.setTimeout(() => {
      this.#timer = 0;
      frame(this);
    }, ms);
  }

  /** The colour of LED i now, or null when it is dark. @param {number} i */
  #colourOf(i) {
    if (this.state === 'identify') return this.#white ? 'rgb(255,255,255)' : null;
    if (this.state === 'off') return null;
    const f = this.feed?.frame;
    let o = -1;
    /** @type {ArrayLike<number> | null} */
    let bytes = null;
    if (f && this.start >= 0) {
      o = 5 + 3 * (this.start + i);
      bytes = f;
    } else if (this.colors) {
      o = 3 * i;
      bytes = this.colors;
    }
    if (!bytes || o < 0 || o + 2 >= bytes.length) return null;
    const R = bytes[o], G = bytes[o + 1], B = bytes[o + 2];
    if (Math.max(R, G, B) < LED_ON_MIN) return null;
    return `rgb(${R},${G},${B})`;
  }

  /** Whether the device's LED bytes changed since the last drawing. */
  #changed() {
    const g = this.#geo;
    if (!g) return false;
    const f = this.feed?.frame;
    const src = f && this.start >= 0 ? f.subarray(5 + 3 * this.start, 5 + 3 * (this.start + g.n)) : this.colors;
    if (!src) return this.#last.length !== 0;
    const n = Math.min(src.length, 3 * g.n);
    if (this.#last.length !== n) {
      this.#last = new Uint8Array(n);
      for (let k = 0; k < n; k++) this.#last[k] = src[k];
      return true;
    }
    let diff = false;
    for (let k = 0; k < n; k++) {
      if (this.#last[k] !== src[k]) {
        this.#last[k] = src[k];
        diff = true;
      }
    }
    return diff;
  }

  /** Draws the LEDs, when it is in view and something changed. Called by the clock. */
  draw() {
    if (!this.#visible || !this.#size || !this.#canvas || !this.#geo) return;
    this.#colors = themeColors(this, COLOURS, this.#colors);
    if (this.#colors.version !== this.#drawnColors) {
      this.#drawnColors = this.#colors.version;
      this.#dirty = true;
    }
    const now = performance.now();
    // A busy effect draws every 30 ms at most, a thumbnail every other time (every 2 s
    // when the system asks for less motion).
    const every = reducedMotion() ? 2000 : Math.max(this.#size.w, this.#size.h) <= THUMB ? 60 : 30;
    if (this.state === 'identify') {
      // White and dark in turn, as the device; the frames don't count meanwhile.
      let white = true;
      if (!reducedMotion()) {
        const t = (now - this.#blinkFrom) % (BLINK.on + BLINK.off);
        white = t < BLINK.on;
        this.#wake((white ? BLINK.on : BLINK.on + BLINK.off) - t + 5);
      }
      if (white !== this.#white) this.#dirty = true;
      this.#white = white;
      this.#last = new Uint8Array(0);
    } else {
      if (this.#white) this.#dirty = true;
      this.#white = false;
      if (this.#changed()) {
        const wait = this.#dirty ? 0 : this.#pace.wait(now, every);
        if (wait) {
          this.#last = new Uint8Array(0);
          frameIn(this, wait);
          return;
        }
        this.#dirty = true;
      }
    }
    if (!this.#dirty) return;
    this.#dirty = false;
    this.#pace.drew(now, every);
    this.#paint();
  }

  #paint() {
    const { w, h, dpr } = /** @type {{ w: number, h: number, dpr: number }} */ (this.#size);
    const ctx = fitCanvas(/** @type {HTMLCanvasElement} */ (this.#canvas), w, h, dpr);
    ctx.clearRect(0, 0, w, h);
    const g = /** @type {ReturnType<typeof ledGeometry>} */ (this.#geo);
    const p = this.#place();
    if (!p || !g.n || this.state === 'disconnected') return;
    const c = /** @type {Record<keyof typeof COLOURS, string>} */ (this.#colors?.values);
    const { s, ox, oy } = p;
    const pitch = g.pitchMm * s;
    const dense = pitch < 3;
    const seg = Math.max(1.5, pitch);
    const radius = (/** @type {number} */ i) => {
      const mm = Math.min(g.lw[i] || g.pitchMm * 0.55, g.lh[i] || g.pitchMm * 0.55) / 2;
      return Math.min(7, Math.max(2, mm * s));
    };
    ctx.lineWidth = 1;
    const one = (/** @type {number} */ i, /** @type {number} */ x, /** @type {number} */ y, /** @type {string | null} */ col) => {
      if (col) {
        ctx.fillStyle = col;
        ctx.strokeStyle = c.rim;
      } else {
        // Dark keys aren't drawn: the drawing has them.
        if (g.shape[i] === 2) return;
        ctx.strokeStyle = c.off;
        if (dense) ctx.fillStyle = c.off;
      }
      if (dense) {
        ctx.fillRect(x - seg / 2, y - seg / 2, seg, seg);
        return;
      }
      ctx.beginPath();
      if (g.shape[i] === 2) {
        const kw = Math.max(3, g.lw[i] * s - 2), kh = Math.max(3, g.lh[i] * s - 2);
        ctx.roundRect(x - kw / 2, y - kh / 2, kw, kh, 2);
      } else if (g.shape[i] === 1) {
        const rw = Math.max(3, (g.lw[i] || g.pitchMm * 0.6) * s), rh = Math.max(2.5, (g.lh[i] || g.pitchMm * 0.4) * s);
        ctx.roundRect(x - rw / 2, y - rh / 2, rw, rh, 1);
      } else ctx.arc(x, y, radius(i), 0, Math.PI * 2);
      if (col) ctx.fill();
      ctx.stroke();
    };
    /** @type {(string | null)[]} */
    const cols = new Array(g.n);
    for (let i = 0; i < g.n; i++) {
      cols[i] = this.#colourOf(i);
      one(i, ox + g.lx[i] * s, oy + g.ly[i] * s, cols[i]);
    }
    // Copies show an LED's colour at another spot too (a fan's second ring).
    for (let k = 0; k < g.copies.length; k += 3) {
      const i = g.copies[k];
      one(i, ox + g.copies[k + 1] * s, oy + g.copies[k + 2] * s, cols[i]);
    }
  }

  render() {
    const d = this.drawing;
    const words = this.state === 'off' ? tr('off') : this.state === 'identify' ? tr('identify') : this.state === 'disconnected' ? tr('disconnected') : '';
    // An image's content isn't read out, so its name says everything it shows.
    const name = [this.label || tr('label'), words, this.note].filter(Boolean).join(', ');
    const box = d ? `0 0 ${wholeMm(d).join(' ')}` : '0 0 10 10';
    return html`<div class="kit-art" role="img" aria-label=${name}>
      <svg class="kit-art-svg" viewBox=${box} preserveAspectRatio="xMidYMid meet" aria-hidden="true">${d?.picture ? svg`<image class="kit-art-photo" href=${d.picture} width=${d.size_mm[0]} height=${d.size_mm[1]} preserveAspectRatio="none"></image>` : nothing}${d ? d.paths.map((p) => svg`<path
        class=${`p-${p.role || 'detail'} lod${p.lod ?? 1}`} d=${p.d} vector-effect="non-scaling-stroke"></path>`) : nothing}${this.#screen()}</svg>
      <canvas class="kit-art-leds" aria-hidden="true"></canvas>
      ${this.state === 'disconnected' ? html`<span class="kit-art-badge" aria-hidden="true">${tr('disconnected')}</span>` : nothing}
      ${this.note ? html`<span class="kit-art-note" aria-hidden="true">${this.note}</span>` : nothing}
    </div>`;
  }

  /** The picture on the device's screen, clipped to it, while it is connected. */
  #screen() {
    const r = this.drawing?.screen?.rect_mm;
    if (!this.picture || !Array.isArray(r) || r.length !== 4 || this.state === 'disconnected') return nothing;
    const [x, y, w, h] = r.map(Number);
    const round = !!this.drawing?.screen?.round;
    return svg`<clipPath id=${this.#clip}>${round
      ? svg`<circle cx=${x + w / 2} cy=${y + h / 2} r=${Math.min(w, h) / 2}></circle>`
      : svg`<rect x=${x} y=${y} width=${w} height=${h} rx=${Math.min(w, h) * 0.02}></rect>`}</clipPath>
      <image class="kit-art-picture" href=${this.picture} x=${x} y=${y} width=${w} height=${h}
        preserveAspectRatio="xMidYMid slice" clip-path=${`url(#${this.#clip})`}></image>`;
  }
}
customElements.define('cd-device-art', CdDeviceArt);
