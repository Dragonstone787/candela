// @ts-check
// <cd-anim-preview>: an animation on the user's devices (or a plain keyboard, mouse and
// fan), drawn by js/lib/animation.js as Candela draws it. Sixty pictures a second only
// while it plays and is on screen; with "reduce motion" it stays still.
//
//   <cd-anim-preview .animation=${a} .playing=${true} loop .time=${ms}
//     .outline=${area} @time=${(e) => (head = e.detail.ms)}></cd-anim-preview>
//
// - `animation`: what to draw; `pieces`: the devices (data.js's by default).
// - `playing`, `loop`: it plays, and again after each round (with its pause).
// - `time`: where it starts, in ms; seek(ms) moves there while it plays.
// - `outline`: an area whose lights are outlined (the area being chosen).
// - Devices no track lights are left out, behind a button that shows them.
// - `time` (bubbling) tells where it is at each picture; `end` when a round that
//   doesn't repeat is over.

import { CdElement } from '../../base/element.js';
import { html, effect, nothing } from '../../base/lit.js';
import { drawAnimation } from '../../lib/animation.js';
import { roundOf } from '../../lib/animations.js';
import { inArea } from '../../lib/areas.js';
import { cellsOf } from '../../lib/anim-cells.js';
import { arrange, drawArranged, drawColours } from './draw.js';
import { pieces as sharedPieces } from './data.js';
import { reducedMotion } from '../../core.js';
import { messages } from '../../lib/i18n.js';
import { fullestMoment } from './tiles.js';
import '../../kit/button.js';

const t = messages('lighting.animation.preview', {
  more: { one: '{n} more device', other: '{n} more devices' },
  fewer: 'Only the lit devices',
});

export class CdAnimPreview extends CdElement {
  static properties = {
    animation: { attribute: false },
    pieces: { attribute: false },
    playing: { type: Boolean },
    loop: { type: Boolean },
    time: { type: Number },
    outline: { attribute: false },
    label: {},
    showAll: { state: true },
    left: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.animation = null;
    /** @type {import('../../lib/anim-cells.js').Piece[] | null} */
    this.pieces = null;
    this.playing = false;
    this.loop = true;
    this.time = 0;
    /** @type {any} */
    this.outline = null;
    this.label = '';
    /** Time since it began playing, for motions that go on across rounds. */
    this.elapsed = 0;
    this.visible = true;
    this.width = 0;
    this.frame = 0;
    this.last = 0;
    /** @type {import('./draw.js').Arranged | null} */
    this.arranged = null;
    /** @type {ReturnType<typeof drawColours> | null} */
    this.themed = null;
    this.themedAt = 0;
    /** Whether the devices no track lights show too, and how many those are. */
    this.showAll = false;
    this.left = 0;
    /** The devices drawn now, by id. */
    this.drawn = '';
  }

  connectedCallback() {
    super.connectedCallback();
    const sizes = new ResizeObserver(() => { const w = Math.round(this.getBoundingClientRect().width); if (w && w !== this.width) { this.width = w; this.layout(); } });
    sizes.observe(this);
    const seen = new IntersectionObserver((entries) => { this.visible = entries.some((e) => e.isIntersecting); this.run(); });
    seen.observe(this);
    this.life.addEventListener('abort', () => { sizes.disconnect(); seen.disconnect(); cancelAnimationFrame(this.frame); });
    // The shared devices arrive: drawn again.
    this.life.addEventListener('abort', effect(() => { void sharedPieces.value; if (!this.pieces) this.layout(); }));
  }

  get shown() { return this.pieces ?? sharedPieces.value; }

  /** The devices some shown track lights: a light of theirs in its area. @param {import('../../lib/anim-cells.js').Piece[]} all */
  litOf(all) {
    const tracks = (this.animation?.tracks ?? []).filter((/** @type {any} */ tr) => !tr?.hidden);
    return tracks.length ? all.filter((p) => p.cells.some((c) => tracks.some((/** @type {any} */ tr) => inArea(c, tr.area)))) : all;
  }

  /** The devices to draw: the lit ones, unless all are asked for or none is lit. */
  toDraw() {
    const all = this.shown, lit = this.litOf(all);
    const left = lit.length && lit.length < all.length ? all.length - lit.length : 0;
    return { left, show: this.showAll || !left ? all : lit };
  }

  layout() {
    const { left, show: all } = this.toDraw();
    this.left = left;
    this.drawn = all.map((p) => p.id).join();
    const tall = this.width < 500 ? 150 : this.width > 1600 ? 300 : 230;
    const most = Math.max(200, Math.min(globalThis.innerHeight * 0.42, 560));
    this.arranged = arrange(all, this.width || 600, { tall, gap: this.width < 500 ? 12 : 22, most });
    this.cells = cellsOf(all).cells;
    const canvas = this.querySelector('canvas');
    if (canvas) {
      const dpr = Math.min(2, globalThis.devicePixelRatio || 1);
      canvas.width = Math.round(this.arranged.width * dpr);
      canvas.height = Math.round(this.arranged.height * dpr);
      canvas.style.height = `${this.arranged.height}px`;
    }
    this.paint();
  }

  /** @param {Map<string, unknown>} changed */
  updated(changed) {
    if (changed.has('pieces')) this.layout();
    else if ((changed.has('animation') || changed.has('showAll')) && this.toDraw().show.map((p) => p.id).join() !== this.drawn) this.layout();
    if (changed.has('time')) this.elapsed = Math.max(0, this.time || 0);
    if (changed.has('playing') || changed.has('time') || changed.has('animation') || changed.has('outline') || changed.has('loop')) { this.paint(); this.run(); }
  }

  get ticking() { return this.playing && this.visible && !reducedMotion(); }

  /** Goes to `ms` of the round, playing on from there if it plays. @param {number} ms */
  seek(ms) {
    this.elapsed = Math.max(0, ms);
    this.paint();
  }

  run() {
    cancelAnimationFrame(this.frame);
    if (!this.ticking) return;
    this.last = performance.now();
    const step = (/** @type {number} */ now) => {
      if (!this.ticking) return;
      // A frame's time can be a little before the moment run() noted: never a step back.
      const dt = Math.max(0, Math.min(100, now - this.last));
      this.last = now;
      const a = this.animation, whole = roundOf(a), dur = Math.max(100, a?.duration_ms ?? 1200);
      this.elapsed += dt;
      let t = this.loop ? this.elapsed % whole : this.elapsed;
      if (!this.loop && t >= dur) { t = dur; this.elapsed = dur; this.playing = false; this.dispatchEvent(new CustomEvent('end', { bubbles: true })); }
      this.paint();
      this.dispatchEvent(new CustomEvent('time', { bubbles: true, detail: { ms: t } }));
      if (this.playing) this.frame = requestAnimationFrame(step);
    };
    this.frame = requestAnimationFrame(step);
  }

  /** The theme's colours, read again twice a second at most (reading them costs). */
  colours() {
    const now = performance.now();
    if (!this.themed || now - this.themedAt > 500) { this.themed = drawColours(); this.themedAt = now; }
    return this.themed;
  }

  paint() {
    const canvas = this.querySelector('canvas');
    const a = this.arranged;
    if (!canvas || !a || !this.cells) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const dpr = canvas.width / Math.max(1, a.width);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, a.width, a.height);
    const anim = this.animation;
    // Still with "reduce motion": a moment where something shows.
    const ms = !this.playing && reducedMotion() && !this.elapsed && anim ? fullestMoment(anim) : this.elapsed;
    const frame = anim ? drawAnimation(anim, this.cells, ms, { held: this.loop }) : [];
    const outline = this.outline;
    drawArranged(ctx, a, frame, { ...this.colours(), labels: true, outline: outline ? (c) => inArea(c, outline) : undefined });
  }

  render() {
    return html`<canvas class="anim-preview-canvas" role="img" aria-label=${this.label}></canvas>
      ${this.left ? html`<div class="anim-preview-more">
        <cd-button small ghost icon=${this.showAll ? 'up' : 'down'} data-role="more-devices"
          label=${this.showAll ? t('fewer') : t('more', { n: this.left })} @click=${() => { this.showAll = !this.showAll; }}></cd-button>
      </div>` : nothing}`;
  }

  firstUpdated() { this.layout(); }
}
customElements.define('cd-anim-preview', CdAnimPreview);
