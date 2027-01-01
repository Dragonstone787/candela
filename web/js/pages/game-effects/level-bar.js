// @ts-check
// <cd-level-bar>: an effect's levels side by side over the range of its value, each in
// its look's colours and named, with the borders between them to drag (or to move with
// the arrow keys: Shift goes ten steps), the value now as a marker above and the test
// value as a line. Below the first level nothing shows: the bar says so.
//
// `levels`, `range` ([low, high]), `selected`, `live` and `test` (numbers or null),
// `format` (a value in words) and `names` (a level's name), `colours` (a level's).
// Events (bubbling): `pick` { index }, `border` { index, from, done } (done false while
// a border is dragged).

import { CdElement } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { clamp, num } from '../../lib/util.js';
import { onStep, stepOf } from '../../lib/game-effects.js';
import { messages } from '../../lib/i18n.js';

const t = messages('games.effects.bar', {
  levels: 'Levels',
  nothing: 'Nothing',
  border: 'Where level {n} ({name}) starts',
  now: 'Now {value}',
  level: 'Level {n}, {name}, from {from}',
});

export class CdLevelBar extends CdElement {
  static properties = {
    levels: { attribute: false },
    range: { attribute: false },
    selected: { type: Number },
    live: { attribute: false },
    test: { attribute: false },
    format: { attribute: false },
    names: { attribute: false },
    colours: { attribute: false },
  };

  constructor() {
    super();
    /** @type {any[]} */
    this.levels = [];
    /** @type {[number, number]} */
    this.range = [0, 1];
    this.selected = 0;
    /** @type {number | null} */
    this.live = null;
    /** @type {number | null} */
    this.test = null;
    this.format = (/** @type {number} */ v) => String(v);
    this.names = (/** @type {any} */ _l, /** @type {number} */ i) => String(i + 1);
    this.colours = (/** @type {any} */ _l) => /** @type {string[]} */ ([]);
    /** @type {{ index: number, box: DOMRect } | null} */
    this.drag = null;
  }

  /** Where a value is along the bar, 0..1. @param {number} v */
  at(v) {
    const [lo, hi] = this.range;
    return clamp((v - lo) / Math.max(1e-9, hi - lo), 0, 1);
  }

  /** The value at a point of the window. @param {number} x */
  valueAt(x) {
    const box = this.drag?.box ?? /** @type {HTMLElement} */ (this.querySelector('.lvb-track')).getBoundingClientRect();
    const [lo, hi] = this.range;
    return onStep(lo + clamp((x - box.left) / Math.max(1, box.width), 0, 1) * (hi - lo), stepOf(this.range));
  }

  /** @param {string} type @param {any} detail */
  tell(type, detail) { this.dispatchEvent(new CustomEvent(type, { bubbles: true, detail })); }

  /** @param {PointerEvent} e @param {number} i */
  down(e, i) {
    if (e.button !== 0) return;
    const handle = /** @type {HTMLElement} */ (e.currentTarget);
    handle.setPointerCapture(e.pointerId);
    handle.focus({ preventScroll: true });
    this.drag = { index: i, box: /** @type {HTMLElement} */ (this.querySelector('.lvb-track')).getBoundingClientRect() };
    if (this.selected !== i) this.tell('pick', { index: i });
    e.preventDefault();
  }

  /** @param {PointerEvent} e */
  move(e) {
    if (!this.drag) return;
    this.tell('border', { index: this.drag.index, from: this.valueAt(e.clientX), done: false });
  }

  /** @param {PointerEvent} e */
  up(e) {
    if (!this.drag) return;
    const i = this.drag.index;
    this.tell('border', { index: i, from: this.valueAt(e.clientX), done: true });
    this.drag = null;
  }

  /** @param {KeyboardEvent} e @param {number} i */
  key(e, i) {
    const step = stepOf(this.range) * (e.shiftKey ? 10 : 1);
    const way = e.key === 'ArrowRight' || e.key === 'ArrowUp' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowDown' ? -1 : 0;
    if (!way) return;
    e.preventDefault();
    this.tell('border', { index: i, from: onStep(num(this.levels[i].from) + way * step, stepOf(this.range)), done: true });
  }

  render() {
    const levels = this.levels;
    const [lo, hi] = this.range;
    const first = levels.length ? num(levels[0].from) : hi;
    const live = typeof this.live === 'number' && Number.isFinite(this.live) ? this.live : null;
    const test = typeof this.test === 'number' && Number.isFinite(this.test) ? this.test : null;
    // The numbers under the bar: its ends and each border, those too close to another left out.
    const marks = [lo, ...levels.map((l) => num(l.from)).filter((v) => v > lo && v < hi), hi];
    // (A number takes about 44 pixels; the last one stands left of its end.)
    const room = Math.max(0.05, 44 / (this.clientWidth || 880));
    let last = 0;
    const shown = marks.filter((v, i) => {
      if (i === 0 || i === marks.length - 1) return true;
      if (this.at(v) - last <= room || 1 - this.at(v) <= room * 1.4) return false;
      last = this.at(v);
      return true;
    });
    return html`<div class="lvb">
      <div class="lvb-track" role="group" aria-label=${t('levels')}>
        ${first > lo ? html`<span class="lvb-none" .style=${`--l: 0; --r: ${this.at(first)}`}><span class="lvb-name">${t('nothing')}</span></span>` : nothing}
        ${levels.map((l, i) => {
          const from = num(l.from), to = i < levels.length - 1 ? num(levels[i + 1].from) : hi;
          const colours = this.colours(l);
          const name = this.names(l, i);
          return html`<button type="button" class=${`lvb-seg${i === this.selected ? ' is-on' : ''}${colours.length ? '' : ' is-empty'}`} data-level=${i}
            aria-pressed=${String(i === this.selected)} aria-label=${t('level', { n: i + 1, name, from: this.format(from) })}
            .style=${`--l: ${this.at(from)}; --r: ${this.at(Math.max(from, to))}`} @click=${() => this.tell('pick', { index: i })}>
            ${colours.map((c) => html`<i .style=${`background-color: ${c}`}></i>`)}
            <span class="lvb-name">${name}</span>
          </button>`;
        })}
        ${levels.map((l, i) => html`<span class="lvb-handle" tabindex="0" role="slider" data-border=${i}
          aria-label=${t('border', { n: i + 1, name: this.names(l, i) })} aria-valuemin=${lo} aria-valuemax=${hi} aria-valuenow=${num(l.from)} aria-valuetext=${this.format(num(l.from))}
          .style=${`--x: ${this.at(num(l.from))}`}
          @pointerdown=${(/** @type {PointerEvent} */ e) => this.down(e, i)} @pointermove=${(/** @type {PointerEvent} */ e) => this.move(e)}
          @pointerup=${(/** @type {PointerEvent} */ e) => this.up(e)} @pointercancel=${(/** @type {PointerEvent} */ e) => this.up(e)}
          @keydown=${(/** @type {KeyboardEvent} */ e) => this.key(e, i)}></span>`)}
        ${test !== null ? html`<span class="lvb-test" aria-hidden="true" .style=${`--x: ${this.at(test)}`}></span>` : nothing}
        ${live !== null ? html`<span class="lvb-live" role="img" aria-label=${t('now', { value: this.format(live) })} .style=${`--x: ${this.at(live)}`}><b>${this.format(live)}</b></span>` : nothing}
      </div>
      <div class="lvb-scale" aria-hidden="true">${shown.map((v) => html`<span .style=${`--x: ${this.at(v)}`}>${this.format(v)}</span>`)}</div>
    </div>`;
  }
}
customElements.define('cd-level-bar', CdLevelBar);
