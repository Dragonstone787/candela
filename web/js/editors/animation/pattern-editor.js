// @ts-check
// <cd-pattern-editor>: the drawing view of a pattern track, in the editor's stage while
// Draw is chosen: the Draw | Preview switch and a device to draw on, the chosen frame on
// that device (pattern-pad.js), the tools and colours under it (pattern-tools.js) and
// the frames (pattern-frames.js).
//
//   <cd-pattern-editor .track=${track} @mode=${(e) => show(e.detail.mode)}
//     @track=${(e) => keep(e.detail.track, e.detail.merge, e.detail.done)}></cd-pattern-editor>
//
// It keeps what is only for drawing (the frame, the tool, the colour, the shape on the
// pointer); every change of the pattern is told with `track` { track, merge, done }, as
// the inspector tells its own, and the page keeps it with its undo. `mode` { mode } asks
// for the preview.
//
// patternSwitch() is the Draw | Preview switch on its own, for the stage while Preview is
// chosen; patternKept() gives a track its pattern back when it is switched to another
// motion and back within one visit.

import { CdElement } from '../../base/element.js';
import { html, effect } from '../../base/lit.js';
import { mirror, patternOf, sheetOf, shift, withFrame, withoutColour } from '../../lib/pattern.js';
import { clamp } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { pieces } from './data.js';
import './pattern-pad.js';
import './pattern-tools.js';
import './pattern-frames.js';
import '../../kit/segmented.js';
import '../../kit/select.js';

const t = messages('lighting.animation.pattern.editor', {
  view: 'View',
  draw: 'Draw',
  preview: 'Preview',
  device: 'Draw on',
});

/** @typedef {import('../../lib/pattern.js').Sheet} Sheet */

/** The frames of each pattern as numbers, read once. @type {WeakMap<object, Sheet>} */
const sheets = new WeakMap();

/** @param {any} pattern @returns {Sheet} */
function sheetFor(pattern) {
  if (pattern && typeof pattern === 'object') {
    const known = sheets.get(pattern);
    if (known) return known;
    const s = sheetOf(pattern);
    sheets.set(pattern, s);
    return s;
  }
  return sheetOf(pattern);
}

/** The device drawn on, kept while the page is open. */
let chosenPiece = '';

/**
 * The Draw | Preview switch.
 * @param {'draw' | 'preview'} mode @param {(mode: 'draw' | 'preview') => void} pick
 */
export function patternSwitch(mode, pick) {
  return html`<cd-segmented small hide-label class="pat-switch" label=${t('view')} .value=${mode}
    .options=${[{ value: 'draw', label: t('draw') }, { value: 'preview', label: t('preview') }]}
    @change=${(/** @type {any} */ e) => { e.stopPropagation(); pick(e.target.value === 'preview' ? 'preview' : 'draw'); }}></cd-segmented>`;
}

/**
 * The track as it is to be kept: a pattern that a switch to another motion drops is
 * remembered under the track's number, and given back when it turns into a pattern again.
 * @param {Map<number, any>} memory @param {number} i @param {any} before @param {any} after
 */
export function patternKept(memory, i, before, after) {
  if (before?.motion === 'pattern' && after?.motion !== 'pattern' && before.pattern) memory.set(i, before.pattern);
  if (before?.motion !== 'pattern' && after?.motion === 'pattern' && memory.has(i)) return { ...after, pattern: memory.get(i) };
  return after;
}

export class CdPatternEditor extends CdElement {
  static properties = {
    track: { attribute: false },
    _piece: { state: true },
    _frame: { state: true },
    _tool: { state: true },
    _colour: { state: true },
    _stamp: { state: true },
    _onion: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.track = null;
    this._piece = chosenPiece;
    this._frame = 0;
    /** @type {'pen' | 'eraser' | 'fill'} */
    this._tool = 'pen';
    this._colour = 1;
    /** @type {{ shape: import('../../lib/pattern.js').Shape, name: string } | null} */
    this._stamp = null;
    this._onion = false;
    this.changes = 0;
  }

  get sheet() { return sheetFor(this.track?.pattern); }

  get colours() { return Array.isArray(this.track?.colors) && this.track.colors.length ? this.track.colors : ['#ffffff']; }

  /** The device to draw on: the one chosen, else the first keyboard, else the first. */
  piece() {
    const all = pieces.value;
    return all.find((p) => p.id === this._piece) ?? all.find((p) => p.kind === 'keyboard') ?? all[0] ?? null;
  }

  /** @param {any} track @param {string} merge @param {boolean} [done] */
  send(track, merge, done = true) {
    this.dispatchEvent(new CustomEvent('track', { bubbles: true, detail: { track, merge, done } }));
  }

  /** The track with new frames (and colours). @param {Sheet} sheet @param {string} merge @param {boolean} [done] @param {string[]} [colours] */
  keep(sheet, merge, done = true, colours) {
    const pattern = patternOf(sheet, this.track?.pattern ?? {});
    sheets.set(pattern, sheet);
    this.send({ ...this.track, ...(colours ? { colors: colours } : {}), pattern }, merge, done);
  }

  /** @param {any} d */
  frameChange(d) {
    const s = this.sheet, i = this.frame, f = s.frames[i];
    const next = d.op === 'shift' ? shift(f, s.w, s.h, d.dc, d.dr) : d.op === 'mirror' ? mirror(f, s.w, s.h, d.axis) : new Uint8Array(s.w * s.h);
    this.keep(withFrame(s, i, next), `pattern-frame-change:${++this.changes}`);
  }

  /** The chosen frame, within the pattern's. */
  get frame() { return clamp(this._frame, 0, this.sheet.frames.length - 1); }

  /** @param {number} n */
  chooseColour(n) {
    this._colour = clamp(n, 1, this.colours.length);
    if (this._tool === 'eraser') this._tool = 'pen';
  }

  get pad() { return /** @type {import('./pattern-pad.js').CdPatternPad | null} */ (this.querySelector('cd-pattern-pad')); }

  render() {
    const tr = this.track;
    if (!tr) return html``;
    const sheet = this.sheet, frame = this.frame, piece = this.piece();
    const all = pieces.value;
    return html`<div class="pat-editor">
      <div class="pat-head">
        ${patternSwitch('draw', (mode) => this.dispatchEvent(new CustomEvent('mode', { bubbles: true, detail: { mode } })))}
        ${all.length > 1 ? html`<cd-select small hide-label class="pat-device" label=${t('device')} .value=${piece?.id ?? ''}
          .options=${all.map((p) => ({ value: p.id, label: p.name }))}
          @change=${(/** @type {any} */ e) => { e.stopPropagation(); this._piece = chosenPiece = String(e.target.value); }}></cd-select>` : html``}
      </div>
      <cd-pattern-pad .sheet=${sheet} .frame=${frame} .track=${tr} .piece=${piece} .tool=${this._tool} .colour=${this._colour}
        .stamp=${this._stamp?.shape ?? null} ?onion=${this._onion}
        @cells=${(/** @type {any} */ e) => { e.stopPropagation(); this.keep(withFrame(sheet, frame, e.detail.frame), e.detail.merge, e.detail.done); }}
        @colour=${(/** @type {any} */ e) => { e.stopPropagation(); this.chooseColour(e.detail.n); }}
        @frame-step=${(/** @type {any} */ e) => { e.stopPropagation(); this._frame = clamp(frame + e.detail.by, 0, sheet.frames.length - 1); }}
        @stamp-drop=${(/** @type {Event} */ e) => { e.stopPropagation(); this._stamp = null; }}></cd-pattern-pad>
      <cd-pattern-tools .colours=${this.colours} .colour=${this._colour} .tool=${this._tool} .stamp=${this._stamp?.name ?? ''}
        @tool=${(/** @type {any} */ e) => { e.stopPropagation(); this._tool = e.detail.tool; this._stamp = null; }}
        @colour=${(/** @type {any} */ e) => { e.stopPropagation(); this.chooseColour(e.detail.n); }}
        @colours=${(/** @type {any} */ e) => {
          e.stopPropagation();
          const { colours, added, removed, done } = e.detail;
          if (added) { this._colour = added; if (this._tool === 'eraser') this._tool = 'pen'; }
          if (removed && this._colour >= removed) this._colour = Math.max(1, this._colour - 1);
          this.keep(removed ? withoutColour(sheet, removed) : sheet, removed ? 'pattern-colour-remove' : 'pattern-colours', done, colours);
        }}
        @stamp=${(/** @type {any} */ e) => { e.stopPropagation(); this._stamp = e.detail; if (this._tool === 'eraser') this._tool = 'pen'; this.pad?.focus(); }}
        @frame-change=${(/** @type {any} */ e) => { e.stopPropagation(); this.frameChange(e.detail); }}></cd-pattern-tools>
      <cd-pattern-frames .sheet=${sheet} .frame=${frame} .colours=${this.colours} ?onion=${this._onion}
        @frame=${(/** @type {any} */ e) => { e.stopPropagation(); this._frame = e.detail.i; }}
        @frames=${(/** @type {any} */ e) => { e.stopPropagation(); this._frame = e.detail.frame; this.keep(e.detail.sheet, e.detail.merge); }}
        @onion=${(/** @type {any} */ e) => { e.stopPropagation(); this._onion = e.detail.on; }}></cd-pattern-frames>
    </div>`;
  }

  connectedCallback() {
    super.connectedCallback();
    // The user's devices arrive after the first drawing.
    this.life.addEventListener('abort', effect(() => { void pieces.value; this.requestUpdate(); }));
    // A shape on the pointer is dropped with Escape, wherever the focus is.
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && this._stamp) this._stamp = null; }, { signal: this.life });
  }
}
customElements.define('cd-pattern-editor', CdPatternEditor);
