// @ts-check
// <cd-anim-tile>: an animation playing on a small keyboard, for the tiles of presets
// and motions. One clock drives every tile on screen, at 30 pictures a second; a tile
// out of sight isn't drawn, and with "reduce motion" they stand still.

import { CdElement } from '../../base/element.js';
import { html } from '../../base/lit.js';
import { drawAnimation } from '../../lib/animation.js';
import { tilePiece } from '../../lib/anim-cells.js';
import { arrange, drawArranged, drawColours } from './draw.js';
import { reducedMotion } from '../../core.js';

/** @type {Set<CdAnimTile>} */
const shown = new Set();
let frame = 0, start = 0, last = 0;
/** @type {ReturnType<typeof drawColours> | null} */
let colours = null;

function tick(/** @type {number} */ now) {
  frame = 0;
  if (!shown.size) return;
  if (now - last >= 32) {
    last = now;
    colours = drawColours();
    for (const t of shown) t.paint(now - start);
  }
  if (!reducedMotion()) frame = requestAnimationFrame(tick);
}

function wake() {
  if (frame || !shown.size) return;
  if (!start) start = performance.now();
  frame = requestAnimationFrame(tick);
}

const piece = tilePiece();
/** The tile's keyboard, arranged once for each width. @type {Map<number, import('./draw.js').Arranged>} */
const sized = new Map();

export class CdAnimTile extends CdElement {
  static properties = { animation: { attribute: false } };

  constructor() {
    super();
    /** @type {any} */
    this.animation = null;
    this.width = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    const seen = new IntersectionObserver((es) => { if (es.some((e) => e.isIntersecting)) { shown.add(this); wake(); this.paint(performance.now() - start); } else shown.delete(this); });
    seen.observe(this);
    const sizes = new ResizeObserver(() => { this.width = Math.round(this.getBoundingClientRect().width); this.fit(); });
    sizes.observe(this);
    this.life.addEventListener('abort', () => { seen.disconnect(); sizes.disconnect(); shown.delete(this); });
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
    this.paint(performance.now() - start);
  }

  /** @param {number} ms */
  paint(ms) {
    const canvas = this.querySelector('canvas');
    const a = sized.get(Math.max(60, this.width));
    if (!canvas || !a || !this.animation) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const dpr = canvas.width / a.width;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, a.width, a.height);
    const still = reducedMotion() ? (this.animation.duration_ms ?? 1200) * 0.4 : ms;
    const got = drawAnimation(this.animation, piece.cells, still, { held: true });
    drawArranged(ctx, a, got, { ...(colours ?? drawColours()) });
  }

  updated() { this.paint(performance.now() - start); }

  render() { return html`<canvas class="anim-tile-canvas" aria-hidden="true"></canvas>`; }

  firstUpdated() { this.fit(); }
}
customElements.define('cd-anim-tile', CdAnimTile);
