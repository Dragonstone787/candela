// @ts-check
// <cd-shape-pad>: the pattern's drawing pad (pattern-pad.js) for a shape's form drawing:
// its grid lies where the shape is, as large as the shape (`box`, in the device's
// millimetres), its cells small over the keys and painted one by one, and the keys show
// what the shape lights (`shown`, a colour and cover for each light) instead of a
// pattern's frame. The view is close up: the grid with the keys round it. Everything else
// (the pen, the eraser, the fill, the keyboard, a stroke as one `cells` event) is the
// pattern pad's.

import { CdPatternPad } from './pattern-pad.js';

export class CdShapePad extends CdPatternPad {
  static properties = { ...CdPatternPad.properties, box: { attribute: false }, shown: { attribute: false } };

  constructor() {
    super();
    /** @type {[number, number, number, number] | null} */
    this.box = null;
    /** @type {[number, number, number, number][] | null} */
    this.shown = null;
  }

  get fine() { return true; }

  /** @param {import('../../lib/anim-cells.js').Piece} p @returns {[number, number, number, number]} */
  gridBox(p) { return this.box ?? super.gridBox(p); }

  /** The grid and about two keys round it, within the device. @param {import('../../lib/anim-cells.js').Piece} p @param {[number, number, number, number]} grid @returns {[number, number, number, number]} */
  viewBox(p, grid) {
    const all = super.viewBox(p, grid), [x0, y0, x1, y1] = grid;
    const round = Math.max(36, 0.3 * (x1 - x0), 0.3 * (y1 - y0));
    return [Math.max(all[0], x0 - round), Math.max(all[1], y0 - round), Math.min(all[2], x1 + round), Math.min(all[3], y1 + round)];
  }

  /** @param {Uint8Array} f */
  litFrame(f) { return this.shown ?? super.litFrame(f); }

  /** @param {Map<string, unknown>} changed */
  updated(changed) {
    if (changed.has('box') && !changed.has('piece') && !changed.has('track') && !changed.has('sheet')) this.layout();
    super.updated(changed);
  }
}
customElements.define('cd-shape-pad', CdShapePad);
