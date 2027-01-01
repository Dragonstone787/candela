// @ts-check
// <cd-pattern-fields>: what the inspector shows of a pattern track besides what every
// track has: how the picture moves (and which way, for sliding and swaying), whether it
// repeats round itself, how its frames follow each other and blend, and its grid of
// cells. Size, edge and middle stay with the other motions' fields.
//
//   <cd-pattern-fields .track=${track}></cd-pattern-fields>
//
// `track` (bubbling) { track, merge, done }, as the inspector's own.

import { CdElement } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { GRIDS, PATTERN_LIMITS, patternOf, resize, sheetOf } from '../../lib/pattern.js';
import { clamp, num } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import '../../kit/select.js';
import '../../kit/slider.js';
import '../../kit/segmented.js';
import '../../kit/switch.js';
import '../../kit/number.js';
import '../../kit/popover.js';
import '../../kit/button.js';

const t = messages('lighting.animation.pattern.fields', {
  pattern: 'Pattern',
  move: 'Movement',
  none: 'Stays',
  slide: 'Slides',
  sway: 'Sways',
  turn: 'Turns',
  grow: 'Grows',
  shrink: 'Shrinks',
  beat: 'Beats',
  breathe: 'Breathes',
  angle: 'Way',
  repeat: 'Repeats',
  repeatHelp: 'The picture lies round itself over and over, so that a sliding one never runs out.',
  order: 'Frames',
  round: 'In turn',
  back: 'And back',
  fade: 'Crossfade',
  grid: 'Grid',
  keyboard: 'Keyboard {w} × {h}',
  square: 'Square {w} × {h}',
  strip: 'Strip {w} × {h}',
  own: 'Own…',
  ownNow: 'Own {w} × {h}',
  columns: 'Columns',
  rows: 'Rows',
  apply: 'Use',
  gridHelp: 'The picture stays in the middle: cut where the grid gets smaller, with room round it where it gets larger.',
});

/** @type {string[]} */
const MOVES = ['none', 'slide', 'sway', 'turn', 'grow', 'shrink', 'beat', 'breathe'];

export class CdPatternFields extends CdElement {
  static properties = { track: { attribute: false }, _w: { state: true }, _h: { state: true } };

  constructor() {
    super();
    /** @type {any} */
    this.track = null;
    this._w = 24;
    this._h = 6;
  }

  /** @param {any} track @param {string} merge @param {boolean} [done] */
  send(track, merge, done = true) {
    this.dispatchEvent(new CustomEvent('track', { bubbles: true, detail: { track, merge, done } }));
  }

  /** The pattern with some fields changed (null: back to the default). @param {Record<string, any>} fields @param {string} merge @param {boolean} [done] */
  setPattern(fields, merge, done = true) {
    const next = { ...(this.track?.pattern ?? {}) };
    for (const [k, v] of Object.entries(fields)) { if (v === null || v === undefined) delete next[k]; else next[k] = v; }
    this.send({ ...this.track, pattern: next }, merge, done);
  }

  /** @param {number} w @param {number} h */
  grid(w, h) {
    const s = sheetOf(this.track?.pattern);
    if (s.w === w && s.h === h) return;
    this.send({ ...this.track, pattern: patternOf(resize(s, w, h), this.track?.pattern ?? {}) }, 'pattern-grid');
  }

  render() {
    const tr = this.track;
    if (!tr) return nothing;
    const p = tr.pattern ?? {};
    const s = sheetOf(p);
    const move = MOVES.includes(p.move) ? p.move : 'none';
    const many = s.frames.length > 1;
    const known = Object.entries(GRIDS).find(([, [w, h]]) => w === s.w && h === s.h)?.[0];
    const options = [
      ...Object.entries(GRIDS).map(([id, [w, h]]) => ({ value: id, label: t(/** @type {any} */ (id), { w, h }) })),
      ...(known ? [] : [{ value: 'now', label: t('ownNow', { w: s.w, h: s.h }) }]),
      { value: 'own', label: t('own') },
    ];
    const fade = {
      input: (/** @type {any} */ e) => this.setPattern({ fade: clamp(num(e.target.value), 0, 1) || null }, 'pattern-fade', false),
      change: (/** @type {any} */ e) => this.setPattern({ fade: clamp(num(e.target.value), 0, 1) || null }, 'pattern-fade', true),
    };
    const angle = (/** @type {any} */ e, /** @type {boolean} */ done) => {
      const v = Math.round(num(e.target.value)) % 360;
      const next = { ...tr };
      if (v) next.angle = v; else delete next.angle;
      this.send(next, 'angle', done);
    };
    return html`<fieldset class="anim-insp-group pat-fields"><legend>${t('pattern')}</legend>
      <cd-select small label=${t('move')} data-role="pattern-move" .value=${move} .options=${MOVES.map((m) => ({ value: m, label: t(/** @type {any} */ (m)) }))}
        @change=${(/** @type {any} */ e) => { e.stopPropagation(); this.setPattern({ move: e.target.value === 'none' ? null : e.target.value }, 'pattern-move'); }}></cd-select>
      ${move === 'slide' || move === 'sway' ? html`<cd-slider label=${t('angle')} min="0" max="359" step="1" unit="°" .value=${num(tr.angle, 0)}
        @input=${(/** @type {any} */ e) => angle(e, false)} @change=${(/** @type {any} */ e) => angle(e, true)}></cd-slider>` : nothing}
      <cd-switch label=${t('repeat')} help=${t('repeatHelp')} data-role="pattern-repeat" .checked=${!!p.repeat}
        @change=${(/** @type {any} */ e) => { e.stopPropagation(); this.setPattern({ repeat: e.target.checked || null }, 'pattern-repeat'); }}></cd-switch>
      ${many ? html`<cd-segmented small label=${t('order')} data-role="pattern-order" .value=${p.order === 'back' ? 'back' : 'round'}
          .options=${[{ value: 'round', label: t('round') }, { value: 'back', label: t('back') }]}
          @change=${(/** @type {any} */ e) => { e.stopPropagation(); this.setPattern({ order: e.target.value === 'back' ? 'back' : null }, 'pattern-order'); }}></cd-segmented>
        <cd-slider label=${t('fade')} percent min="0" max="1" step="0.01" data-role="pattern-fade" .value=${num(p.fade, 0)}
          @input=${fade.input} @change=${fade.change}></cd-slider>` : nothing}
      <cd-popover class="pat-grid-pop" label=${t('grid')} placement="bottom-end" .content=${() => html`<div class="pat-grid-own">
          <cd-number label=${t('columns')} min="1" max=${PATTERN_LIMITS.columns} .value=${this._w} @change=${(/** @type {any} */ e) => { this._w = num(e.target.value, 24); }}></cd-number>
          <cd-number label=${t('rows')} min="1" max=${PATTERN_LIMITS.rows} .value=${this._h} @change=${(/** @type {any} */ e) => { this._h = num(e.target.value, 6); }}></cd-number>
          <cd-button small primary label=${t('apply')} data-role="grid-apply"
            @click=${() => { this.grid(clamp(Math.round(this._w), 1, PATTERN_LIMITS.columns), clamp(Math.round(this._h), 1, PATTERN_LIMITS.rows)); /** @type {any} */ (this.querySelector('.pat-grid-pop'))?.hide(); }}></cd-button>
        </div>`}></cd-popover>
      <cd-select small label=${t('grid')} help=${t('gridHelp')} data-role="pattern-grid" .value=${known ?? 'now'} .options=${options}
        @change=${(/** @type {any} */ e) => {
          e.stopPropagation();
          const v = e.target.value;
          if (v === 'own') {
            this._w = s.w; this._h = s.h;
            e.target.value = known ?? 'now';
            /** @type {any} */ (this.querySelector('.pat-grid-pop'))?.show(e.target);
          } else if (v in GRIDS) this.grid(.../** @type {[number, number]} */ (/** @type {any} */ (GRIDS)[v]));
        }}></cd-select>
    </fieldset>`;
  }
}
customElements.define('cd-pattern-fields', CdPatternFields);
