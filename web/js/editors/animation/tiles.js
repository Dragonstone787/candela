// @ts-check
// <cd-anim-tile>: an animation on a small keyboard, for the tiles of presets and motions
// and the rows of a maker's game. Standing still it shows its fullest moment (the time of
// the round with the most light, found once for each animation), so a flash or a hit
// doesn't look empty. It plays while the pointer is over it or over what it sits in
// (a button, a row), while that has the focus, and for a while after a tap. One clock
// drives the playing tiles at 30 pictures a second; with "reduce motion" none plays.

import { CdElement } from '../../base/element.js';
import { html } from '../../base/lit.js';
import { drawAnimation, periodMs } from '../../lib/animation.js';
import { tilePiece } from '../../lib/anim-cells.js';
import { arrange, drawArranged, drawColours } from './draw.js';
import { reducedMotion } from '../../core.js';

/** The tiles playing now. @type {Set<CdAnimTile>} */
const playing = new Set();
let frame = 0, last = 0;
/** @type {ReturnType<typeof drawColours> | null} */
let colours = null;

function tick(/** @type {number} */ now) {
  frame = 0;
  if (!playing.size) return;
  if (now - last >= 32) {
    last = now;
    colours = drawColours();
    for (const t of playing) t.paint(now - t.since);
  }
  frame = requestAnimationFrame(tick);
}

const piece = tilePiece();
/** The tile's keyboard, arranged once for each width. @type {Map<number, import('./draw.js').Arranged>} */
const sized = new Map();

/** How many moments of a round are looked at for its fullest. */
const SAMPLES = 24;
/** The fullest moment of each animation, by its JSON. @type {Map<string, number>} */
const fullest = new Map();

/**
 * The time of the round (ms) with the most light on the tile's keyboard: what a tile
 * shows while it stands still.
 * @param {any} a
 */
export function fullestMoment(a) {
  const key = JSON.stringify(a);
  let at = fullest.get(key);
  if (at === undefined) {
    const round = Math.max(1, Number(a?.duration_ms) || 1200);
    let best = -1;
    at = 0;
    for (let i = 0; i < SAMPLES; i++) {
      const ms = ((i + 0.5) / SAMPLES) * round;
      let sum = 0;
      for (const [r, g, b, c] of drawAnimation(a, piece.cells, ms, { held: true })) sum += c * (0.3 * r + 0.59 * g + 0.11 * b);
      if (sum > best + 1e-6) { best = sum; at = ms; }
    }
    if (fullest.size > 500) fullest.clear();
    fullest.set(key, at);
  }
  return at;
}

export class CdAnimTile extends CdElement {
  static properties = { animation: { attribute: false } };

  /** Whether the pointer is over it or what it sits in, and whether that has the focus. */
  #hover = false;
  #focus = false;
  /** The timer of a tap's play, 0 when none plays. */
  #tap = 0;

  constructor() {
    super();
    /** @type {any} */
    this.animation = null;
    this.width = 0;
    /** When it began playing (performance.now()). */
    this.since = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    const sizes = new ResizeObserver(() => { this.width = Math.round(this.getBoundingClientRect().width); this.fit(); });
    sizes.observe(this);
    const host = this.closest('button, a[href], li, [tabindex]') ?? this;
    const on = { signal: this.life };
    host.addEventListener('pointerenter', (e) => { if (/** @type {PointerEvent} */ (e).pointerType !== 'touch') { this.#hover = true; this.#play(); } }, on);
    host.addEventListener('pointerleave', () => { this.#hover = false; this.#play(); }, on);
    host.addEventListener('focusin', () => { this.#focus = true; this.#play(); }, on);
    host.addEventListener('focusout', (e) => { if (!host.contains(/** @type {Node | null} */ (/** @type {FocusEvent} */ (e).relatedTarget))) { this.#focus = false; this.#play(); } }, on);
    host.addEventListener('pointerdown', (e) => { if (/** @type {PointerEvent} */ (e).pointerType === 'touch') this.#tapped(); }, on);
    this.life.addEventListener('abort', () => { sizes.disconnect(); clearTimeout(this.#tap); this.#tap = 0; playing.delete(this); });
  }

  /** A tap plays it for two periods, at least 2.5 s. */
  #tapped() {
    clearTimeout(this.#tap);
    const long = this.animation ? Math.max(2500, 2 * periodMs(this.animation)) : 2500;
    this.#tap = window.setTimeout(() => { this.#tap = 0; this.#play(); }, long);
    this.#play();
  }

  /** Starts or stops it as the pointer, the focus and a tap want. */
  #play() {
    const on = !reducedMotion() && !!this.animation && (this.#hover || this.#focus || this.#tap !== 0);
    if (on && !playing.has(this)) {
      this.since = performance.now();
      playing.add(this);
      if (!frame) frame = requestAnimationFrame(tick);
    } else if (!on && playing.has(this)) {
      playing.delete(this);
      this.paint();
    }
  }

  fit() {
    const canvas = this.querySelector('canvas');
    if (!canvas || !this.width) return;
    const w = Math.max(60, this.width);
    if (!sized.has(w)) sized.set(w, arrange([piece], w, { pad: 4, gap: 0, tall: w }));
    const a = /** @type {import('./draw.js').Arranged} */ (sized.get(w));
    const dpr = Math.min(2, globalThis.devicePixelRatio || 1);
    canvas.width = Math.round(a.width * dpr);
    canvas.height = Math.round(a.height * dpr);
    this.paint();
  }

  /** Draws `ms` into its play, or its fullest moment when it stands still. @param {number} [ms] */
  paint(ms) {
    const canvas = this.querySelector('canvas');
    const a = sized.get(Math.max(60, this.width));
    if (!canvas || !a || !this.animation) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const dpr = canvas.width / a.width;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, a.width, a.height);
    const at = playing.has(this) && ms !== undefined ? ms : fullestMoment(this.animation);
    const got = drawAnimation(this.animation, piece.cells, at, { held: true });
    drawArranged(ctx, a, got, { ...(colours ?? drawColours()) });
  }

  updated() {
    if (!playing.has(this)) this.paint();
  }

  render() { return html`<canvas class="anim-tile-canvas" aria-hidden="true"></canvas>`; }

  firstUpdated() { this.fit(); }
}
customElements.define('cd-anim-tile', CdAnimTile);
