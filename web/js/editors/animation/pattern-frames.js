// @ts-check
// <cd-pattern-frames>: the frames of a pattern in a row of small pictures with their
// numbers, the chosen one marked. A click chooses; a picture dragged sideways moves its
// frame. + Frame adds a copy of the chosen frame at the end, Duplicate puts one right
// after it, Remove takes it away (the last one stays). The onion skin shows the frame
// before faintly under the drawing.
//
// Keys on the row: Left and Right choose, Alt with them moves the frame, Delete removes
// it, Ctrl+C copies it and Ctrl+V puts the copy in after it (from another pattern too:
// in the middle of this one's grid).
//
// Events (bubbling): `frame` { i } (choose), `frames` { sheet, frame, merge } (a new
// list of frames and the one chosen after it), `onion` { on }.

import { CdElement } from '../../base/element.js';
import { html } from '../../base/lit.js';
import { PATTERN_LIMITS, addFrame, fitted, moveFrame, removeFrame, roomForFrame } from '../../lib/pattern.js';
import { formatNumber, messages } from '../../lib/i18n.js';
import { drawCells } from './pattern-shapes.js';
import '../../kit/button.js';

const t = messages('lighting.animation.pattern.frames', {
  frames: 'Frames',
  frame: 'Frame {n}',
  add: 'Frame',
  addLabel: 'Add a copy of this frame at the end',
  duplicate: 'Duplicate frame',
  remove: 'Remove frame',
  onion: 'Show the frame before',
  full: 'A pattern has at most {n} frames, and {cells} cells in all.',
  help: 'Left and Right choose a frame, Alt with them moves it, Delete removes it, Ctrl+C and Ctrl+V copy it.',
});

/** A frame copied with Ctrl+C, for this pattern or another. @type {{ w: number, h: number, cells: Uint8Array } | null} */
let copied = null;

export class CdPatternFrames extends CdElement {
  static properties = {
    sheet: { attribute: false },
    frame: { type: Number },
    colours: { attribute: false },
    onion: { type: Boolean },
    _drop: { state: true },
  };

  constructor() {
    super();
    /** @type {import('../../lib/pattern.js').Sheet} */
    this.sheet = { w: 24, h: 6, frames: [new Uint8Array(144)] };
    this.frame = 0;
    /** @type {string[]} */
    this.colours = ['#ffffff'];
    this.onion = false;
    /** Where a dragged frame would go, or -1. */
    this._drop = -1;
    /** @type {{ from: number, x: number, pointer: number, moved: boolean } | null} */
    this.drag = null;
  }

  /** @param {string} type @param {any} detail */
  tell(type, detail) { this.dispatchEvent(new CustomEvent(type, { bubbles: true, detail })); }

  /** @param {import('../../lib/pattern.js').Sheet} sheet @param {number} frame @param {string} merge */
  change(sheet, frame, merge) {
    if (sheet === this.sheet) return;
    this.tell('frames', { sheet, frame, merge });
    this.updateComplete.then(() => /** @type {HTMLElement | null} */ (this.querySelector(`[data-frame="${frame}"]`))?.focus({ preventScroll: true }));
  }

  /** @param {'add' | 'duplicate' | 'remove' | 'paste'} what */
  act(what) {
    const s = this.sheet, i = this.frame;
    if (what === 'remove') { this.change(removeFrame(s, i), Math.max(0, Math.min(i, s.frames.length - 2)), 'pattern-frame-remove'); return; }
    if (!roomForFrame(s)) return;
    if (what === 'add') this.change(addFrame(s, s.frames.length - 1, s.frames[i]), s.frames.length, 'pattern-frame-add');
    else if (what === 'duplicate') this.change(addFrame(s, i), i + 1, 'pattern-frame-add');
    else if (what === 'paste' && copied) this.change(addFrame(s, i, fitted(copied, s.w, s.h)), i + 1, 'pattern-frame-paste');
  }

  /** @param {KeyboardEvent} e @param {number} i */
  key(e, i) {
    const n = this.sheet.frames.length;
    const by = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
    const mod = e.ctrlKey || e.metaKey;
    if (by && e.altKey) {
      e.preventDefault();
      const to = i + by;
      if (to >= 0 && to < n) this.change(moveFrame(this.sheet, i, to), to, 'pattern-frame-move');
    } else if (by) {
      e.preventDefault();
      const to = Math.max(0, Math.min(n - 1, i + by));
      this.tell('frame', { i: to });
      this.updateComplete.then(() => /** @type {HTMLElement | null} */ (this.querySelector(`[data-frame="${to}"]`))?.focus());
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      const to = e.key === 'Home' ? 0 : n - 1;
      this.tell('frame', { i: to });
      this.updateComplete.then(() => /** @type {HTMLElement | null} */ (this.querySelector(`[data-frame="${to}"]`))?.focus());
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      this.act('remove');
    } else if (mod && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      copied = { w: this.sheet.w, h: this.sheet.h, cells: this.sheet.frames[i].slice() };
    } else if (mod && e.key.toLowerCase() === 'v') {
      e.preventDefault();
      this.act('paste');
    }
  }

  /* A frame dragged sideways: where it would go shows as a line between two pictures. */

  /** @param {PointerEvent} e @param {number} i */
  down(e, i) {
    if (e.button !== 0) return;
    this.drag = { from: i, x: e.clientX, pointer: e.pointerId, moved: false };
  }

  /** @param {PointerEvent} e */
  move(e) {
    const d = this.drag;
    if (!d || e.pointerId !== d.pointer) return;
    if (!d.moved && Math.abs(e.clientX - d.x) < 6) return;
    if (!d.moved) { d.moved = true; /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId); }
    // The pictures wrap onto more lines: the place is among those of the pointer's line.
    const line = [...this.querySelectorAll('.pat-thumb')].map((el, k) => ({ k, r: el.getBoundingClientRect() }))
      .filter(({ r }) => e.clientY >= r.top - 4 && e.clientY <= r.bottom + 4);
    if (!line.length) return;
    this._drop = line.find(({ r }) => e.clientX < r.left + r.width / 2)?.k ?? line[line.length - 1].k + 1;
  }

  /** @param {PointerEvent} e */
  up(e) {
    const d = this.drag;
    if (!d || e.pointerId !== d.pointer) return;
    this.drag = null;
    const to = this._drop;
    this._drop = -1;
    if (!d.moved || to < 0) return;
    const at = to > d.from ? to - 1 : to;
    if (at !== d.from) this.change(moveFrame(this.sheet, d.from, at), at, 'pattern-frame-move');
  }

  updated() {
    const { w, h, frames } = this.sheet;
    const empty = getComputedStyle(this).getPropertyValue('--pat-thumb-off').trim() || 'rgb(128 128 128 / 0.16)';
    this.querySelectorAll('canvas.pat-thumb-art').forEach((c, i) => {
      if (frames[i]) drawCells(/** @type {HTMLCanvasElement} */ (c), w, h, frames[i], (v) => (v ? this.colours[Math.min(v, this.colours.length) - 1] ?? '#fff' : null), empty);
    });
  }

  render() {
    const { frames } = this.sheet;
    const room = roomForFrame(this.sheet);
    const many = frames.length > 1;
    return html`<div class="pat-frames">
      <div class="pat-thumbs" role="listbox" aria-orientation="horizontal" aria-label=${t('frames')} aria-description=${t('help')}
        @pointermove=${(/** @type {PointerEvent} */ e) => this.move(e)} @pointerup=${(/** @type {PointerEvent} */ e) => this.up(e)}
        @pointercancel=${() => { this.drag = null; this._drop = -1; }}>
        ${frames.map((_, i) => html`<div role="option" tabindex=${i === this.frame ? '0' : '-1'} aria-selected=${String(i === this.frame)}
            class=${`pat-thumb${i === this.frame ? ' is-on' : ''}${this._drop === i ? ' drop-before' : ''}${this._drop === frames.length && i === frames.length - 1 ? ' drop-after' : ''}`}
            data-frame=${i} aria-label=${t('frame', { n: i + 1 })}
            @pointerdown=${(/** @type {PointerEvent} */ e) => this.down(e, i)}
            @click=${() => { if (!this.drag?.moved) this.tell('frame', { i }); }}
            @keydown=${(/** @type {KeyboardEvent} */ e) => this.key(e, i)}>
            <canvas class="pat-thumb-art" aria-hidden="true" .style=${`--ar: ${this.sheet.w / this.sheet.h}`}></canvas>
            <span class="pat-thumb-n" aria-hidden="true">${formatNumber(i + 1)}</span>
          </div>`)}
      </div>
      <div class="pat-frame-acts">
        <cd-button small icon="plus" label=${t('add')} full-label=${t('addLabel')} data-role="add-frame" ?disabled=${!room}
          title=${room ? '' : t('full', { n: PATTERN_LIMITS.frames, cells: formatNumber(PATTERN_LIMITS.cells) })} @click=${() => this.act('add')}></cd-button>
        <cd-button small icon-only icon="dup" label=${t('duplicate')} data-role="duplicate-frame" ?disabled=${!room} @click=${() => this.act('duplicate')}></cd-button>
        <cd-button small icon-only icon="trash" label=${t('remove')} data-role="remove-frame" ?disabled=${!many} @click=${() => this.act('remove')}></cd-button>
        <cd-button small icon-only icon="layers" label=${t('onion')} data-role="onion" .pressed=${this.onion} ?disabled=${!many}
          @click=${() => this.tell('onion', { on: !this.onion })}></cd-button>
      </div>
    </div>`;
  }
}
customElements.define('cd-pattern-frames', CdPatternFrames);
