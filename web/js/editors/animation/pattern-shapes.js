// @ts-check
// <cd-pattern-shapes>: the shapes to put down on a pattern, and a field for a few letters
// drawn in cells of 3 × 5. A chosen one is told with `pick` { shape, name }; the pad then
// carries it on the pointer until it is put down or Escape drops it.
//
// drawCells() draws a small picture of cells on a canvas: the shapes here, the frames'
// thumbnails in pattern-frames.js.

import { CdElement } from '../../base/element.js';
import { html } from '../../base/lit.js';
import { SHAPES, shapeOf, textShape } from '../../lib/pattern.js';
import { messages } from '../../lib/i18n.js';
import '../../kit/input.js';
import '../../kit/button.js';

const t = messages('lighting.animation.pattern.shapes', {
  shapes: 'Shapes',
  text: 'Text',
  textHelp: 'Up to 6 letters or digits',
  put: 'Put down',
  heart: 'Heart',
  star: 'Star',
  arrow: 'Arrow',
  up: 'Arrow up',
  chevron: 'Chevron',
  cross: 'Cross',
  tick: 'Tick',
  skull: 'Skull',
  bolt: 'Lightning',
  crosshair: 'Crosshair',
  flag: 'Flag',
  circle: 'Ring',
  diamond: 'Diamond',
  drop: 'Drop',
  note: 'Note',
  crown: 'Crown',
  smile: 'Smile',
});

/** A shape's name in the language on show. @param {string} id */
export const shapeName = (id) => t(/** @type {any} */ (id));

/**
 * Draws `w` × `h` cells on a canvas as big as it shows: each cell a small square in its
 * colour (`colourOf(value)`, null: an empty one in `empty`), with a gap between.
 * @param {HTMLCanvasElement | null} canvas @param {number} w @param {number} h @param {ArrayLike<number>} cells
 * @param {(v: number) => string | null} colourOf @param {string} [empty]
 */
export function drawCells(canvas, w, h, cells, colourOf, empty = '') {
  if (!canvas) return;
  const box = canvas.getBoundingClientRect();
  if (!box.width || !box.height) return;
  const dpr = Math.min(2, globalThis.devicePixelRatio || 1);
  const cw = Math.round(box.width * dpr), ch = Math.round(box.height * dpr);
  if (canvas.width !== cw || canvas.height !== ch) { canvas.width = cw; canvas.height = ch; }
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  ctx.clearRect(0, 0, cw, ch);
  const k = Math.min(cw / w, ch / h);
  const x0 = (cw - k * w) / 2, y0 = (ch - k * h) / 2;
  const gap = k >= 4 ? Math.max(0.5, k * 0.1) : 0;
  for (let r = 0; r < h; r++) {
    for (let c = 0; c < w; c++) {
      const colour = colourOf(cells[r * w + c]) || empty;
      if (!colour) continue;
      ctx.fillStyle = colour;
      ctx.fillRect(x0 + c * k + gap / 2, y0 + r * k + gap / 2, k - gap, k - gap);
    }
  }
}

export class CdPatternShapes extends CdElement {
  static properties = { _text: { state: true } };

  constructor() {
    super();
    this._text = '';
  }

  /** @param {import('../../lib/pattern.js').Shape | null} shape @param {string} name */
  pick(shape, name) {
    if (!shape) return;
    this.dispatchEvent(new CustomEvent('pick', { bubbles: true, detail: { shape, name } }));
  }

  updated() {
    const ink = getComputedStyle(this).color || '#fff';
    for (const c of this.querySelectorAll('canvas[data-shape]')) {
      const id = /** @type {HTMLElement} */ (c).dataset.shape ?? '';
      const s = id === '@text' ? textShape(this._text) : shapeOf(/** @type {any} */ (SHAPES)[id]);
      if (s) drawCells(/** @type {HTMLCanvasElement} */ (c), s.w, s.h, s.cells, (v) => (v ? ink : null));
      else /** @type {HTMLCanvasElement} */ (c).getContext('2d')?.clearRect(0, 0, /** @type {HTMLCanvasElement} */ (c).width, /** @type {HTMLCanvasElement} */ (c).height);
    }
  }

  render() {
    const typed = textShape(this._text);
    return html`<div class="pat-shapes" role="group" aria-label=${t('shapes')}>
        ${Object.keys(SHAPES).map((id) => html`<button type="button" class="pat-shape" data-shape-id=${id} title=${shapeName(id)} aria-label=${shapeName(id)}
          @click=${() => this.pick(shapeOf(/** @type {any} */ (SHAPES)[id]), id)}><canvas data-shape=${id} aria-hidden="true"></canvas></button>`)}
      </div>
      <div class="pat-text">
        <cd-input label=${t('text')} help=${t('textHelp')} maxlength="6" size="s" .value=${this._text}
          @input=${(/** @type {any} */ e) => { this._text = String(e.target.value ?? '').toUpperCase().slice(0, 6); }}
          @keydown=${(/** @type {KeyboardEvent} */ e) => { if (e.key === 'Enter' && typed) { e.preventDefault(); this.pick(typed, 'text'); } }}></cd-input>
        <canvas class="pat-text-look" data-shape="@text" aria-hidden="true"></canvas>
        <cd-button small label=${t('put')} data-role="put-text" ?disabled=${!typed} @click=${() => this.pick(typed, 'text')}></cd-button>
      </div>`;
  }
}
customElements.define('cd-pattern-shapes', CdPatternShapes);
