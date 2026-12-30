// @ts-check
// <cd-eq>: a parametric equaliser's editor. Its frequency response as a curve
// (20 Hz to 20 kHz by octaves across, dB up), drawn with the effects' own maths
// (lib/eq.js, checked against the engine's numbers), a handle on it for each
// band, and under it each band's fields: on or off, its type (peak, low or high
// shelf, low or high cut), its frequency, gain and Q.
//
//   <cd-eq label="Equaliser" .bands=${bands} .limits=${limits} max="10"
//     @change=${(e) => save(e.detail.bands, e.detail.what)}></cd-eq>
//
// API
// - `bands`: the bands, as the service keeps them (`{ type, on, hz, gain_db, q }`).
// - `limits`: `{ hz, gain, q }`, each `{ min, max, step }` (the service's
//   `eq.hz`, `eq.gain_db` and `eq.q`); the effects' own when left out.
// - `max`: the most bands (10). `label`: what the editor is, for screen readers.
// - `off`: the equaliser is switched off (drawn faint; its bands still change).
// - `disabled`: nothing changes (another computer).
//
// A handle is dragged (across: the frequency; up: the gain, or a cut's Q), or
// focused and moved with the arrow keys (← → the frequency by a twelfth of an
// octave, ↑ ↓ the gain by its step or a cut's Q, Page Up and Page Down the Q;
// Shift: an octave, 3 dB, half an octave of Q); Delete removes its band, and
// Escape during a drag puts it back. A double click on the curve adds a band
// there. A handle is a slider to screen readers: its value is the frequency,
// said with the rest of the band ("Peak, 1 kHz, +3 dB, Q 1"); every value also
// has its own field under the curve, and "Add band" adds one in the widest gap.
//
// Events (bubbling): `input` while a band moves (the curve follows), `change`
// once a change counts: at the end of a drag, half a second after the last key,
// and at once from a field or a button. `detail` is `{ bands, what }`: all the
// bands, and the change in words ("Band 2: Peak, 1.06 kHz, +3 dB, Q 1").

import { CdElement } from '../base/element.js';
import { html, live, nothing, svg } from '../base/lit.js';
import { uid } from '../lib/util.js';
import {
  BAND_TYPES, MAX_BANDS, bandText, curve, gainStep, handleDb, hasGain, hzAt, logPos, newBand, qAtDb, qFactor, roundGain, roundHz, roundQ,
  stepHz, typeName,
} from '../lib/eq.js';
import { watchSize } from './clock.js';
import './button.js';
import './select.js';
import './slider.js';
import './switch.js';
import { messages } from '../lib/i18n.js';

/** @typedef {import('../lib/eq.js').Band} Band */
/** @typedef {{ min: number, max: number, step: number }} Limit */
/** @typedef {{ hz: Limit, gain: Limit, q: Limit }} EqLimits */

/** The words it says, in one place for translations. */
const tr = messages('shell.kit.eq', {
  label: 'Equaliser',
  curve: '{label}: the curve',
  keys: 'Drag a band’s handle, or focus it: ← → move its frequency, ↑ ↓ its gain (a cut’s Q), Page Up and Page Down its Q; Shift moves further, Delete removes it. A double click on the curve adds a band.',
  band: 'Band {n}',
  bandOf: 'Band {n}: {type}',
  on: 'Band {n} on',
  type: 'Band {n} type',
  frequency: 'Frequency',
  gain: 'Gain',
  q: 'Q',
  remove: 'Remove band {n}',
  add: 'Add band',
  count: '{n} of {max} bands',
  none: 'No bands: the sound passes as it is. Add one to shape it.',
  added: 'Band {n} added',
  removed: 'Band {n} removed',
  off: 'off',
});

/** The effects' own limits, when the service gives none. @type {EqLimits} */
const LIMITS = {
  hz: { min: 20, max: 20000, step: 1 },
  gain: { min: -18, max: 18, step: 0.5 },
  q: { min: 0.1, max: 10, step: 0.01 },
};

/** The curve's height (px), its margins for the scales, and the dB it spans. */
const H = 220;
const M = { l: 38, r: 12, t: 10, b: 24 };
const DB = 24;
/** The frequencies with a line across, and those named under it (fewer when narrow). */
const GRID_HZ = [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000];
const NARROW_HZ = [100, 1000, 10000];
/** The gains with a line, every 6 dB. */
const GRID_DB = [-18, -12, -6, 0, 6, 12, 18];
/** How long after the last key a change counts (ms). */
const SETTLE = 450;

/** "1k" for 1000. @param {number} hz */
const hzLabel = (hz) => (hz >= 1000 ? `${hz / 1000}k` : String(hz));
/** "+6", "0", "−12". @param {number} db */
const dbLabel = (db) => (db > 0 ? `+${db}` : db < 0 ? `−${-db}` : '0');
/** A number for an SVG attribute. @param {number} v */
const r2 = (v) => Math.round(v * 100) / 100;

export class CdEq extends CdElement {
  static properties = {
    bands: { attribute: false },
    limits: { attribute: false },
    max: { type: Number },
    label: {},
    off: { type: Boolean },
    disabled: { type: Boolean, reflect: true },
  };

  /** The bands while they change here (a drag, keys, a field), until the new `bands` come. @type {Band[] | null} */
  #draft = null;
  /** The bands before a drag, for Escape. @type {Band[] | null} */
  #before = null;
  /** A drag on its way: a handle's, or a field's slider held (until it lets go). */
  #dragging = false;
  #held = false;
  /** A change from the keys that counts once they rest. */
  #settle = 0;
  /** What the change waiting for the keys to rest is, in words. */
  #pending = '';
  /** The band chosen: its handle is filled, its fields marked. */
  #sel = -1;
  /** The curve's width (px), as laid out. */
  #w = 560;
  #keysId = uid('eqk');

  constructor() {
    super();
    /** @type {Band[]} */
    this.bands = [];
    /** @type {Partial<EqLimits> | null} */
    this.limits = null;
    this.max = MAX_BANDS;
    this.label = tr('label');
    this.off = false;
    this.disabled = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.updateComplete.then(() => {
      const box = this.querySelector('.eq-graph');
      if (!box) return;
      watchSize(box, (e) => {
        const w = Math.round(e.contentRect.width);
        if (w > 0 && w !== this.#w) {
          this.#w = Math.max(240, w);
          this.requestUpdate();
        }
      }, this.life);
    });
  }

  disconnectedCallback() {
    // Keys that haven't rested yet still count.
    this.#flush();
    super.disconnectedCallback();
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    // New bands from outside: what changed here has come back (or another change
    // won); a drag or keys on their way keep theirs.
    if (changed.has('bands') && !this.#dragging && !this.#held && !this.#settle) this.#draft = null;
    if (this.#sel >= this.#list().length) this.#sel = -1;
  }

  /** The bands shown: the change on its way, else `bands`. @returns {Band[]} */
  #list() {
    return this.#draft ?? (Array.isArray(this.bands) ? this.bands : []);
  }

  /** @returns {EqLimits} */
  #limits() {
    const l = this.limits ?? {};
    const pick = (/** @type {Limit | undefined} */ x, /** @type {Limit} */ d) => (x && Number.isFinite(x.min) && Number.isFinite(x.max) ? { min: x.min, max: x.max, step: x.step || d.step } : d);
    return { hz: pick(l.hz, LIMITS.hz), gain: pick(l.gain, LIMITS.gain), q: pick(l.q, LIMITS.q) };
  }

  /* ─── Where things are ─── */

  get #plotW() { return this.#w - M.l - M.r; }
  /** @param {number} pos */
  #x(pos) { return M.l + pos * this.#plotW; }
  /** @param {number} db */
  #y(db) { return M.t + (1 - (Math.max(-DB, Math.min(DB, db)) + DB) / (2 * DB)) * (H - M.t - M.b); }
  /** @param {number} px */
  #pos(px) { return (px - M.l) / this.#plotW; }
  /** @param {number} py */
  #db(py) { return DB - ((py - M.t) / (H - M.t - M.b)) * 2 * DB; }

  /* ─── Changes ─── */

  /**
   * Band `i` changed here: the curve follows at once (`input`); it counts now,
   * or when the keys rest (`settle`), or at the drag's end (`drag`; `hold`: a
   * field's slider, until its `change`).
   * @param {number} i @param {Partial<Band>} patch @param {'now' | 'settle' | 'drag' | 'hold'} when
   */
  #move(i, patch, when) {
    if (when === 'hold') this.#held = true;
    const list = this.#list().map((b) => ({ ...b }));
    if (!list[i]) return;
    Object.assign(list[i], patch);
    this.#draft = list;
    this.#sel = i;
    this.requestUpdate();
    this.dispatchEvent(new CustomEvent('input', { detail: { bands: list }, bubbles: true }));
    const what = `${tr('band', { n: i + 1 })}: ${bandText(list[i])}${list[i].on ? '' : `, ${tr('off')}`}`;
    if (when === 'now') this.#commit(what);
    else if (when === 'settle') {
      clearTimeout(this.#settle);
      this.#pending = what;
      this.#settle = window.setTimeout(() => this.#flush(), SETTLE);
    }
  }

  /** The change counts: `change` with all the bands. @param {string} what */
  #commit(what) {
    clearTimeout(this.#settle);
    this.#settle = 0;
    this.#held = false;
    this.#pending = '';
    const bands = this.#list().map((b) => ({ ...b }));
    this.dispatchEvent(new CustomEvent('change', { detail: { bands, what }, bubbles: true }));
  }

  /** Keys that rested: their change counts. */
  #flush() {
    if (this.#settle) this.#commit(this.#pending);
  }

  #add() {
    const list = this.#list();
    if (list.length >= this.max || this.disabled) return;
    this.#draft = [...list.map((b) => ({ ...b })), newBand(list)];
    this.#sel = list.length;
    this.requestUpdate();
    this.#commit(tr('added', { n: list.length + 1 }));
    this.updateComplete.then(() => this.#focusHandle(this.#sel));
  }

  /** @param {number} i */
  #remove(i) {
    const list = this.#list();
    if (!list[i] || this.disabled) return;
    this.#draft = list.filter((_, k) => k !== i).map((b) => ({ ...b }));
    this.#sel = Math.min(i, this.#draft.length - 1);
    this.requestUpdate();
    this.#commit(tr('removed', { n: i + 1 }));
  }

  /** @param {number} i */
  #focusHandle(i) {
    /** @type {SVGElement | null} */ (this.querySelector(`.eq-handle[data-i="${i}"]`))?.focus();
  }

  /* ─── Keys and the pointer ─── */

  /** @param {KeyboardEvent} e */
  #key(e) {
    const g = /** @type {Element} */ (e.target).closest('.eq-handle');
    if (!g || this.disabled) return;
    const i = Number(/** @type {HTMLElement} */ (g).dataset.i);
    const b = this.#list()[i];
    if (!b) return;
    const l = this.#limits();
    const big = e.shiftKey;
    /** @type {Partial<Band>} */
    let patch;
    const qBy = (/** @type {number} */ dir) => roundQ(b.q * qFactor(big) ** dir, l.q.min, l.q.max);
    switch (e.key) {
      case 'ArrowLeft': patch = { hz: stepHz(b.hz, -1, big, l.hz.min, l.hz.max) }; break;
      case 'ArrowRight': patch = { hz: stepHz(b.hz, 1, big, l.hz.min, l.hz.max) }; break;
      case 'ArrowUp':
      case 'ArrowDown': {
        const dir = e.key === 'ArrowUp' ? 1 : -1;
        patch = hasGain(b.type) ? { gain_db: roundGain(b.gain_db + dir * gainStep(l.gain.step, big), l.gain.step, l.gain.min, l.gain.max) } : { q: qBy(dir) };
        break;
      }
      case 'PageUp': patch = { q: qBy(1) }; break;
      case 'PageDown': patch = { q: qBy(-1) }; break;
      case 'Delete':
        e.preventDefault();
        this.#remove(i);
        this.updateComplete.then(() => this.#focusHandle(this.#sel));
        return;
      default: return;
    }
    e.preventDefault();
    this.#move(i, patch, 'settle');
  }

  /** @param {PointerEvent} e */
  #down(e) {
    const g = /** @type {Element} */ (e.target).closest('.eq-handle');
    if (!g || e.button !== 0 || this.disabled) return;
    e.preventDefault();
    const i = Number(/** @type {HTMLElement} */ (g).dataset.i);
    const svgEl = /** @type {SVGSVGElement} */ (e.currentTarget);
    this.#flush();
    this.#before = this.#list().map((b) => ({ ...b }));
    this.#dragging = true;
    this.#sel = i;
    /** @type {SVGElement} */ (g).focus({ preventScroll: true });
    const rect = svgEl.getBoundingClientRect();
    const sx = this.#w / rect.width, sy = H / rect.height;
    const l = this.#limits();
    let moved = false;
    const move = (/** @type {PointerEvent} */ ev) => {
      const b = this.#list()[i];
      if (!b) return;
      const hz = roundHz(hzAt(this.#pos((ev.clientX - rect.left) * sx)), l.hz.min, l.hz.max);
      const db = this.#db((ev.clientY - rect.top) * sy);
      moved = true;
      this.#move(i, hasGain(b.type) ? { hz, gain_db: roundGain(db, l.gain.step, l.gain.min, l.gain.max) } : { hz, q: roundQ(qAtDb(db), l.q.min, l.q.max) }, 'drag');
    };
    const end = (/** @type {boolean} */ keep) => {
      svgEl.removeEventListener('pointermove', move);
      svgEl.removeEventListener('pointerup', onUp);
      svgEl.removeEventListener('pointercancel', onCancel);
      window.removeEventListener('keydown', onKey, true);
      this.#dragging = false;
      if (!keep) {
        this.#draft = this.#before;
        this.requestUpdate();
        this.dispatchEvent(new CustomEvent('input', { detail: { bands: this.#before }, bubbles: true }));
      } else if (moved) {
        const b = this.#list()[i];
        if (b) this.#commit(`${tr('band', { n: i + 1 })}: ${bandText(b)}${b.on ? '' : `, ${tr('off')}`}`);
      }
      this.#before = null;
    };
    const onUp = () => end(true);
    const onCancel = () => end(false);
    const onKey = (/** @type {KeyboardEvent} */ ev) => {
      if (ev.key !== 'Escape') return;
      ev.preventDefault();
      ev.stopPropagation();
      if (svgEl.hasPointerCapture(e.pointerId)) svgEl.releasePointerCapture(e.pointerId);
      end(false);
    };
    svgEl.setPointerCapture(e.pointerId);
    svgEl.addEventListener('pointermove', move);
    svgEl.addEventListener('pointerup', onUp);
    svgEl.addEventListener('pointercancel', onCancel);
    window.addEventListener('keydown', onKey, true);
    this.requestUpdate();
  }

  /** A double click on the curve: a band there. @param {MouseEvent} e */
  #dblclick(e) {
    if (this.disabled || /** @type {Element} */ (e.target).closest('.eq-handle')) return;
    const list = this.#list();
    if (list.length >= this.max) return;
    const svgEl = /** @type {SVGSVGElement} */ (e.currentTarget);
    const rect = svgEl.getBoundingClientRect();
    const px = (e.clientX - rect.left) * (this.#w / rect.width), py = (e.clientY - rect.top) * (H / rect.height);
    if (px < M.l || px > this.#w - M.r || py < M.t || py > H - M.b) return;
    const l = this.#limits();
    /** @type {Band} */
    const band = { type: 'peak', on: true, hz: roundHz(hzAt(this.#pos(px)), l.hz.min, l.hz.max), gain_db: roundGain(this.#db(py), l.gain.step, l.gain.min, l.gain.max), q: 1 };
    this.#draft = [...list.map((b) => ({ ...b })), band];
    this.#sel = list.length;
    this.requestUpdate();
    this.#commit(tr('added', { n: list.length + 1 }));
    this.updateComplete.then(() => this.#focusHandle(this.#sel));
  }

  /* ─── Drawing ─── */

  /** The path through `points` (`[pos, dB]`). @param {[number, number][]} points */
  #path(points) {
    return points.map(([p, db], k) => `${k ? 'L' : 'M'}${r2(this.#x(p))} ${r2(this.#y(db))}`).join('');
  }

  #graph() {
    const list = this.#list();
    const w = this.#w;
    const n = Math.max(48, Math.min(320, Math.round(this.#plotW / 2)));
    const points = curve(list, n);
    const line = this.#path(points);
    const zero = r2(this.#y(0));
    const area = `${line}L${r2(this.#x(1))} ${zero}L${r2(this.#x(0))} ${zero}Z`;
    const sel = list[this.#sel];
    const own = sel && sel.on && list.length > 1 ? this.#path(curve([sel], n)) : '';
    const named = w < 440 ? NARROW_HZ : GRID_HZ;
    const hzLimits = this.#limits().hz;
    return html`<svg class="eq-svg" viewBox=${`0 0 ${w} ${H}`} role="group" aria-label=${tr('curve', { label: this.label })} aria-describedby=${this.#keysId}
      @pointerdown=${(/** @type {PointerEvent} */ e) => this.#down(e)} @keydown=${(/** @type {KeyboardEvent} */ e) => this.#key(e)}
      @dblclick=${(/** @type {MouseEvent} */ e) => this.#dblclick(e)}
      @focusout=${(/** @type {FocusEvent} */ e) => { if (/** @type {Element} */ (e.target).closest('.eq-handle')) this.#flush(); }}>
      <g class="eq-grid" aria-hidden="true">
        ${GRID_HZ.map((hz) => svg`<line x1=${r2(this.#x(logPos(hz)))} x2=${r2(this.#x(logPos(hz)))} y1=${M.t} y2=${H - M.b}></line>`)}
        ${GRID_DB.map((db) => svg`<line class=${db === 0 ? 'eq-zero' : ''} x1=${M.l} x2=${w - M.r} y1=${r2(this.#y(db))} y2=${r2(this.#y(db))}></line>`)}
        ${named.map((hz) => svg`<text class="eq-axis" x=${r2(this.#x(logPos(hz)))} y=${H - M.b + 16} text-anchor=${hz === 20 ? 'start' : hz === 20000 ? 'end' : 'middle'}>${hzLabel(hz)}</text>`)}
        ${GRID_DB.filter((db) => db % 12 === 0).map((db) => svg`<text class="eq-axis" x=${M.l - 6} y=${r2(this.#y(db) + 4)} text-anchor="end">${dbLabel(db)}</text>`)}
      </g>
      <path class="eq-area" d=${area} aria-hidden="true"></path>
      ${own ? svg`<path class="eq-own" d=${own} aria-hidden="true"></path>` : nothing}
      <path class="eq-line" d=${line} aria-hidden="true"></path>
      <g class="eq-handles">
        ${list.map((b, i) => {
          const x = r2(this.#x(logPos(b.hz)));
          const y = r2(this.#y(handleDb(b)));
          const cls = ['eq-handle', i === this.#sel && 'sel', !b.on && 'off', this.#dragging && i === this.#sel && 'dragging'].filter(Boolean).join(' ');
          return svg`<g class=${cls} data-i=${i} tabindex=${this.disabled ? '-1' : '0'} role="slider" aria-label=${tr('band', { n: i + 1 })}
            aria-valuemin=${hzLimits.min} aria-valuemax=${hzLimits.max} aria-valuenow=${Math.round(b.hz)}
            aria-valuetext=${`${bandText(b)}${b.on ? '' : `, ${tr('off')}`}`} aria-disabled=${this.disabled ? 'true' : nothing}
            @focus=${() => { if (this.#sel !== i) { this.#sel = i; this.requestUpdate(); } }}>
            <circle class="eq-hit" cx=${x} cy=${y} r="16"></circle>
            <circle class="eq-dot" cx=${x} cy=${y} r="9"></circle>
            <text class="eq-num" x=${x} y=${r2(y + 4)} text-anchor="middle" aria-hidden="true">${i + 1}</text>
          </g>`;
        })}
      </g>
    </svg>`;
  }

  /** Band `i`'s fields. @param {Band} b @param {number} i @param {EqLimits} l */
  #band(b, i, l) {
    const n = i + 1;
    const stop = (/** @type {Event} */ e) => e.stopPropagation();
    const value = (/** @type {Event} */ e) => /** @type {any} */ (e.currentTarget).value;
    return html`<section class=${`eq-band${i === this.#sel ? ' sel' : ''}${b.on ? '' : ' off'}`} role="group" aria-label=${tr('bandOf', { n, type: typeName(b.type) })}
      data-band=${i} @focusin=${() => { if (this.#sel !== i) { this.#sel = i; this.requestUpdate(); } }}>
      <div class="eq-band-head">
        <span class="eq-band-num" aria-hidden="true">${n}</span>
        <cd-switch label=${tr('on', { n })} hide-label .checked=${live(b.on)} ?disabled=${this.disabled} data-role=${`eq-on-${i}`}
          @change=${(/** @type {Event} */ e) => { stop(e); this.#move(i, { on: /** @type {any} */ (e.currentTarget).checked }, 'now'); }}></cd-switch>
        <cd-select class="eq-type" label=${tr('type', { n })} hide-label small .options=${BAND_TYPES} .value=${b.type} ?disabled=${this.disabled} data-role=${`eq-type-${i}`}
          @change=${(/** @type {Event} */ e) => { stop(e); this.#move(i, { type: value(e) }, 'now'); }}></cd-select>
        <cd-button class="eq-remove" icon="trash" icon-only ghost small label=${tr('remove', { n })} ?disabled=${this.disabled} data-role=${`eq-remove-${i}`}
          @click=${() => this.#remove(i)}></cd-button>
      </div>
      <div class="eq-band-values">
        <cd-slider log label=${tr('frequency')} unit="Hz" min=${l.hz.min} max=${l.hz.max} step=${l.hz.step} .value=${live(b.hz)} ?disabled=${this.disabled}
          data-role=${`eq-hz-${i}`} @input=${(/** @type {Event} */ e) => { stop(e); this.#move(i, { hz: value(e) }, 'hold'); }}
          @change=${(/** @type {Event} */ e) => { stop(e); this.#move(i, { hz: value(e) }, 'now'); }}></cd-slider>
        ${hasGain(b.type) ? html`<cd-slider label=${tr('gain')} unit="dB" min=${l.gain.min} max=${l.gain.max} step=${l.gain.step} .value=${live(b.gain_db)}
          ?disabled=${this.disabled} data-role=${`eq-gain-${i}`} @input=${(/** @type {Event} */ e) => { stop(e); this.#move(i, { gain_db: value(e) }, 'hold'); }}
          @change=${(/** @type {Event} */ e) => { stop(e); this.#move(i, { gain_db: value(e) }, 'now'); }}></cd-slider>` : nothing}
        <cd-slider log label=${tr('q')} min=${l.q.min} max=${l.q.max} step=${l.q.step} .value=${live(b.q)} ?disabled=${this.disabled} data-role=${`eq-q-${i}`}
          @input=${(/** @type {Event} */ e) => { stop(e); this.#move(i, { q: value(e) }, 'hold'); }}
          @change=${(/** @type {Event} */ e) => { stop(e); this.#move(i, { q: value(e) }, 'now'); }}></cd-slider>
      </div>
    </section>`;
  }

  render() {
    const list = this.#list();
    const l = this.#limits();
    return html`<div class=${`eq${this.off ? ' eq-off' : ''}`}>
      <div class="eq-graph">${this.#graph()}</div>
      <p class="eq-keys" id=${this.#keysId}>${tr('keys')}</p>
      ${list.length ? html`<div class="eq-bands">${list.map((b, i) => this.#band(b, i, l))}</div>` : html`<p class="eq-none">${tr('none')}</p>`}
      <div class="eq-foot">
        <cd-button icon="plus" small label=${tr('add')} ?disabled=${this.disabled || list.length >= this.max} data-role="eq-add" @click=${() => this.#add()}></cd-button>
        <span class="eq-count">${tr('count', { n: list.length, max: this.max })}</span>
      </div>
    </div>`;
  }
}
customElements.define('cd-eq', CdEq);
