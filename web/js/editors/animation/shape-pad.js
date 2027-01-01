// @ts-check
// <cd-shape-pad>: the pattern's drawing pad (pattern-pad.js) for a shape's form drawing:
// its grid lies where the shape is, as large as the shape (`box`, in the device's
// millimetres), and the keys show what the shape lights (`shown`, a colour and cover for
// each light) instead of a pattern's frame. Everything else (the pen, the eraser, the
// fill, the keyboard, a stroke as one `cells` event) is the pattern pad's.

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

  /** @param {import('../../lib/anim-cells.js').Piece} p @returns {[number, number, number, number]} */
  gridBox(p) { return this.box ?? super.gridBox(p); }

  /** @param {Uint8Array} f */
  litFrame(f) { return this.shown ?? super.litFrame(f); }

  /** @param {Map<string, unknown>} changed */
  updated(changed) {
    if (changed.has('box') && !changed.has('piece') && !changed.has('track') && !changed.has('sheet')) this.layout();
    super.updated(changed);
  }
}
customElements.define('cd-shape-pad', CdShapePad);
