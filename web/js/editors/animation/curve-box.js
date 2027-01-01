// @ts-check
// <cd-curve-box>: the transition from one keyframe to the next as a curve: time goes to
// the right, the way up. Its two handles are dragged, or moved with the arrow keys (Shift:
// finer); above the box and below it the shape swings over. A jump and a bounce are drawn
// as they go, and a handle dragged there makes them a curve again. While the animation
// plays a dot runs along it (dot(), without drawing anything else again).
//
//   <cd-curve-box label="To the next" .value=${[0.4, 0, 0.2, 1]} @ease=${(e) => keep(e.detail.value, e.detail.done)}></cd-curve-box>

import { CdElement } from '../../base/element.js';
import { html, nothing, svg } from '../../base/lit.js';
import { clamp } from '../../lib/util.js';
import { formatNumber, messages } from '../../lib/i18n.js';
import { SOFT, easeAt } from '../../lib/shape-draw.js';

const t = messages('lighting.animation.shape.curve', {
  curve: '{name}: a curve from the start to the end of the time',
  handle: 'Handle {n}',
  handleAt: 'Handle {n}: {x} % of the time, {y} % of the way',
  handleHelp: 'Left and Right move it in time, Up and Down along the way; with Shift finer.',
});

/** The box in the picture's own units: the time from LEFT to RIGHT, the way from 0 at BOTTOM to 1 at TOP. */
const W = 200, H = 150, LEFT = 14, RIGHT = 186, TOP = 38, BOTTOM = 112;
/** @param {number} x */
const X = (x) => LEFT + x * (RIGHT - LEFT);
/** @param {number} y */
const Y = (y) => BOTTOM - y * (BOTTOM - TOP);
/** Where the picture's edges are in the way: what is further swings over out of sight. */
const LOWEST = (BOTTOM - H + 4) / (BOTTOM - TOP), HIGHEST = (BOTTOM - 4) / (BOTTOM - TOP);

/** @param {number} v */
const pc = (v) => formatNumber(Math.round(v * 100), { maximumFractionDigits: 0 });

export class CdCurveBox extends CdElement {
  static properties = {
    value: { attribute: false },
    label: {},
    disabled: { type: Boolean },
  };

  constructor() {
    super();
    /** @type {[number, number, number, number] | 'hold' | 'bounce'} */
    this.value = SOFT;
    this.label = '';
    this.disabled = false;
    /** @type {{ n: number, pointer: number } | null} */
    this.drag = null;
  }

  /** The curve's four numbers: a jump and a bounce as the soft curve, to start from. @returns {[number, number, number, number]} */
  get numbers() { return Array.isArray(this.value) && this.value.length === 4 ? this.value : SOFT; }

  /** @param {any} value @param {boolean} done */
  send(value, done) {
    this.value = value;
    this.dispatchEvent(new CustomEvent('ease', { bubbles: true, detail: { value, done } }));
  }

  /** Puts handle `n` (0 or 1) at a place of the box. @param {number} n @param {number} x @param {number} y @param {boolean} done */
  put(n, x, y, done) {
    const c = /** @type {[number, number, number, number]} */ ([...this.numbers]);
    c[n * 2] = Math.round(clamp(x, 0, 1) * 100) / 100;
    c[n * 2 + 1] = Math.round(clamp(y, -1, 2) * 100) / 100;
    this.send(c, done);
  }

  /** @param {PointerEvent} e */
  place(e) {
    const r = /** @type {SVGSVGElement} */ (this.querySelector('.crv-svg')).getBoundingClientRect();
    const k = r.width / W;
    const x = ((e.clientX - r.left) / k - LEFT) / (RIGHT - LEFT), y = (BOTTOM - (e.clientY - r.top) / k) / (BOTTOM - TOP);
    return [x, y];
  }

  /** @param {PointerEvent} e */
  down(e) {
    if (this.disabled || e.button !== 0) return;
    const [x, y] = this.place(e);
    const c = this.numbers;
    const d0 = Math.hypot(c[0] - x, c[1] - y), d1 = Math.hypot(c[2] - x, c[3] - y);
    const n = d0 <= d1 ? 0 : 1;
    this.drag = { n, pointer: e.pointerId };
    /** @type {SVGSVGElement} */ (e.currentTarget).setPointerCapture(e.pointerId);
    /** @type {SVGElement | null} */ (this.querySelectorAll('.crv-grip')[n])?.focus?.();
    this.put(n, x, y, false);
    e.preventDefault();
  }

  /** @param {PointerEvent} e */
  move(e) {
    const d = this.drag;
    if (!d || d.pointer !== e.pointerId) return;
    const [x, y] = this.place(e);
    this.put(d.n, x, y, false);
  }

  /** @param {PointerEvent} e */
  up(e) {
    const d = this.drag;
    if (!d || d.pointer !== e.pointerId) return;
    this.drag = null;
    this.send(this.numbers, true);
  }

  /** @param {KeyboardEvent} e @param {number} n */
  key(e, n) {
    if (this.disabled) return;
    const by = e.shiftKey ? 0.01 : 0.05;
    const ways = /** @type {Record<string, [number, number]>} */ ({ ArrowLeft: [-by, 0], ArrowRight: [by, 0], ArrowUp: [0, by], ArrowDown: [0, -by] });
    const w = ways[e.key];
    if (!w) return;
    e.preventDefault();
    const c = this.numbers;
    this.put(n, c[n * 2] + w[0], c[n * 2 + 1] + w[1], true);
  }

  /**
   * Puts the dot at `s` of the time (0 to 1), or hides it (null): while the animation plays.
   * @param {number | null} s
   */
  dot(s) {
    const dot = /** @type {SVGCircleElement | null} */ (this.querySelector('.crv-dot'));
    if (!dot) return;
    if (s == null || !(s >= 0 && s <= 1)) { dot.setAttribute('visibility', 'hidden'); return; }
    const v = this.value;
    const e = v === 'hold' ? { kind: 'hold' } : v === 'bounce' ? { kind: 'bounce' } : { kind: 'curve', c: this.numbers };
    const y = clamp(easeAt(/** @type {any} */ (e), s), LOWEST, HIGHEST);
    dot.setAttribute('cx', String(X(s)));
    dot.setAttribute('cy', String(Y(y)));
    dot.setAttribute('visibility', 'visible');
  }

  /** The curve as a path. */
  path() {
    const v = this.value;
    if (v === 'hold') return `M${X(0)} ${Y(0)}H${X(1)}V${Y(1)}`;
    if (v === 'bounce') {
      let d = '';
      for (let i = 0; i <= 64; i++) { const s = i / 64; d += `${i ? 'L' : 'M'}${X(s).toFixed(1)} ${Y(easeAt({ kind: 'bounce' }, s)).toFixed(1)}`; }
      return d;
    }
    const [x1, y1, x2, y2] = this.numbers;
    return `M${X(0)} ${Y(0)}C${X(x1)} ${Y(y1)} ${X(x2)} ${Y(y2)} ${X(1)} ${Y(1)}`;
  }

  render() {
    const curve = Array.isArray(this.value);
    const c = this.numbers;
    const shown = (/** @type {number} */ y) => Y(clamp(y, LOWEST, HIGHEST));
    return html`<svg class="crv-svg" viewBox=${`0 0 ${W} ${H}`} role="group" aria-label=${t('curve', { name: this.label })}
        @pointerdown=${(/** @type {PointerEvent} */ e) => this.down(e)} @pointermove=${(/** @type {PointerEvent} */ e) => this.move(e)}
        @pointerup=${(/** @type {PointerEvent} */ e) => this.up(e)} @pointercancel=${(/** @type {PointerEvent} */ e) => this.up(e)}>
      ${svg`<rect class="crv-box" x=${X(0)} y=${Y(1)} width=${RIGHT - LEFT} height=${BOTTOM - TOP}></rect>
        <line class="crv-over" x1=${X(0)} x2=${X(1)} y1=${Y(1)} y2=${Y(1)}></line>
        ${curve ? svg`<line class="crv-arm" x1=${X(0)} y1=${Y(0)} x2=${X(c[0])} y2=${shown(c[1])}></line>
          <line class="crv-arm" x1=${X(1)} y1=${Y(1)} x2=${X(c[2])} y2=${shown(c[3])}></line>` : nothing}
        <path class="crv-path" d=${this.path()}></path>
        <circle class="crv-dot" r="5" cx=${X(0)} cy=${Y(0)} visibility="hidden"></circle>
        ${[0, 1].map((n) => svg`<g class=${curve ? 'crv-grip' : 'crv-grip is-off'}
          tabindex=${this.disabled ? '-1' : '0'} role="slider" aria-label=${t('handle', { n: n + 1 })}
          aria-valuetext=${t('handleAt', { n: n + 1, x: pc(c[n * 2]), y: pc(c[n * 2 + 1]) })} aria-valuenow=${Math.round(c[n * 2] * 100)}
          aria-valuemin="0" aria-valuemax="100" aria-description=${t('handleHelp')}
          @keydown=${(/** @type {KeyboardEvent} */ e) => this.key(e, n)}>
          <circle class="crv-hit" r="10" cx=${X(c[n * 2])} cy=${shown(c[n * 2 + 1])}></circle>
          <circle class="crv-handle" r="7" cx=${X(c[n * 2])} cy=${shown(c[n * 2 + 1])}></circle></g>`)}`}
    </svg>`;
  }
}
customElements.define('cd-curve-box', CdCurveBox);
