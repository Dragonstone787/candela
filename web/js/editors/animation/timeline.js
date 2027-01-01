// @ts-check
// <cd-anim-timeline>: the tracks of an animation on a ruler of one round. A row per
// track: an eye (hide it while editing), its motion and area, a bar in its colours that
// moves and stretches with the mouse, a finger or the arrow keys and snaps to the other
// bars' ends and the grid, and a menu. Rows are dragged to reorder (or Alt+Up/Down);
// the end of the ruler is the round's length and can be dragged.
//
// Events (bubbling): `pick` { index }, `edit` { value, merge, done } (while a drag goes
// on `done` is false: show it, don't keep it yet), `hide` { index } (the tracks hidden are `off`), `seek` { ms },
// `action` { action: 'duplicate' | 'delete' | 'up' | 'down', index }. `marks` (tr, i) draws
// more on a track's lane: a shape's keyframes (shape-marks.js).

import { CdElement, icon } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import { barEnds, durationOf, gridOf, LIMITS, moveTrack, snap, spanOf, withDuration, withSpan } from '../../lib/animations.js';
import { formatNumber, messages } from '../../lib/i18n.js';
import { frameMarks } from '../../lib/pattern.js';
import { barColours } from '../../lib/shape-frames.js';
import { watchSize } from '../../kit/clock.js';
import '../../kit/menu.js';
import '../../kit/button.js';

const t = messages('lighting.animation.timeline', {
  tracks: 'Tracks',
  hide: 'Hide {name} while editing',
  show: 'Show {name}',
  bar: '{name}: from {from} s to {to} s',
  barHelp: 'Arrow keys move it, Shift with an arrow changes its end',
  more: 'More for {name}',
  duplicate: 'Duplicate',
  delete: 'Delete',
  up: 'Move up',
  down: 'Move down',
  round: 'Length of a round',
  ruler: 'Time',
  playHead: 'Play head',
  seconds: '{n} s',
  reorder: '{name}: Alt with Up or Down moves it',
});

/** How near a bar's end the pointer must be to stretch it, in pixels. */
const GRIP = 9;
/** How near another end a bar snaps, in pixels. */
const SNAP = 7;

/** Seconds, as short as they can be said. @param {number} ms */
export const sec = (ms) => String(Math.round(ms / 10) / 100);
/** Pixels between two marks on the ruler, and free before its end button ("1,4 s"). */
const TICK_GAP = 40, END_ROOM = 56;
/** The same for reading: written as numbers are in the language on show (0,25 in German). @param {number} ms */
const secShown = (ms) => formatNumber(Math.round(ms / 10) / 100, { maximumFractionDigits: 2 });

export class CdAnimTimeline extends CdElement {
  static properties = {
    animation: { attribute: false },
    selected: { type: Number },
    off: { attribute: false },
    names: { attribute: false },
    marks: { attribute: false },
    scaleWidth: { state: true },
  };

  /** The ruler being watched for its width, in this stay on the page. @type {Element | null} */
  #watched = null;
  /** Where the focus goes when the tracks change from `was`: after Alt+Up or Alt+Down. @type {{ index: number, cls: string, was: any } | null} */
  #focusNext = null;

  constructor() {
    super();
    /** @type {any} */
    this.animation = { duration_ms: 1200, tracks: [] };
    this.selected = 0;
    /** @type {Set<number>} */
    this.off = new Set();
    /** What a track is called: its motion and area in words. @type {(t: any, i: number) => { title: string, sub: string }} */
    this.names = (tr) => ({ title: String(tr?.motion ?? ''), sub: '' });
    /** What else a track's lane shows. @type {((t: any, i: number) => unknown) | null} */
    this.marks = null;
    /** Where the play head is, 0..1, set without drawing the rows again. */
    this.at = 0;
    /** @type {{ kind: string, index: number, x0: number, y0: number, span: number[], dur: number, lane: DOMRect, moved: boolean, pointer: string, to?: number } | null} */
    this.drag = null;
    /** The ruler's width in pixels, 0 before it was measured: its marks thin out on a narrow one. */
    this.scaleWidth = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    this.requestUpdate();
  }

  /** @param {Map<string, unknown>} changed */
  updated(changed) {
    super.updated(changed);
    const next = this.#focusNext;
    if (next && this.animation !== next.was) {
      this.#focusNext = null;
      /** @type {HTMLElement | undefined} */ (this.querySelectorAll(next.cls)[next.index])?.focus();
    }
    const scale = this.querySelector('.atl-scale');
    if (!scale || scale === this.#watched || this.life.aborted) return;
    this.#watched = scale;
    this.life.addEventListener('abort', () => { this.#watched = null; }, { once: true });
    watchSize(scale, (e) => {
      const w = Math.round(e.contentRect.width);
      if (Math.abs(w - this.scaleWidth) >= 8) this.scaleWidth = w;
    }, this.life);
  }

  /** Puts the play head at `ms` of the round. @param {number} ms */
  setTime(ms) {
    this.at = Math.max(0, Math.min(1, ms / durationOf(this.animation)));
    this.style.setProperty('--at', String(this.at));
  }

  /** @param {string} type @param {any} detail */
  tell(type, detail) { this.dispatchEvent(new CustomEvent(type, { bubbles: true, detail })); }

  /** The lane's box, to turn pixels into time. */
  lane() { return /** @type {HTMLElement} */ (this.querySelector('.atl-scale')).getBoundingClientRect(); }

  /* ─── Bars ─── */

  /** @param {PointerEvent} e @param {number} i */
  barDown(e, i) {
    if (e.button !== 0) return;
    const bar = /** @type {HTMLElement} */ (e.currentTarget);
    const r = bar.getBoundingClientRect();
    const grip = e.pointerType === 'touch' ? GRIP * 2 : GRIP;
    const kind = e.clientX - r.left < grip ? 'start' : r.right - e.clientX < grip ? 'end' : 'move';
    const dur = durationOf(this.animation);
    this.drag = { kind, index: i, x0: e.clientX, y0: e.clientY, span: spanOf(this.animation.tracks[i], dur), dur, lane: this.lane(), moved: false, pointer: e.pointerType };
    bar.setPointerCapture(e.pointerId);
    bar.focus({ preventScroll: true });
    if (this.selected !== i) this.tell('pick', { index: i });
    e.preventDefault();
  }

  /** @param {PointerEvent} e */
  barMove(e) {
    const d = this.drag;
    if (!d || !['start', 'end', 'move'].includes(d.kind)) return;
    const px = e.clientX - d.x0;
    if (!d.moved && Math.abs(px) < 3) return;
    d.moved = true;
    const perPx = d.dur / Math.max(1, d.lane.width), dms = px * perPx, reach = SNAP * perPx, grid = gridOf(d.dur) / 2;
    const ends = barEnds(this.animation, d.index);
    let [s, en] = d.span;
    if (d.kind === 'start') s = snap(Math.min(en - 10, d.span[0] + dms), ends, grid, reach);
    else if (d.kind === 'end') en = snap(Math.max(s + 10, d.span[1] + dms), ends, grid, reach);
    else {
      const len = en - s;
      let ns = Math.max(0, Math.min(d.dur - len, d.span[0] + dms));
      const a = snap(ns, ends, grid, reach), b = snap(ns + len, ends, grid, reach);
      ns = Math.abs(a - ns) <= Math.abs(b - (ns + len)) ? a : b - len;
      s = Math.max(0, Math.min(d.dur - len, ns));
      en = s + len;
    }
    this.editSpan(d.index, s, en, false);
  }

  /** @param {PointerEvent} e */
  barUp(e) {
    const d = this.drag;
    this.drag = null;
    if (!d || !d.moved) return;
    /** @type {HTMLElement} */ (e.currentTarget).releasePointerCapture?.(e.pointerId);
    this.tell('edit', { value: this.animation, merge: `bar${d.index}`, done: true });
  }

  /** @param {number} i @param {number} s @param {number} e @param {boolean} done */
  editSpan(i, s, e, done) {
    const dur = durationOf(this.animation);
    const tracks = this.animation.tracks.map((/** @type {any} */ tr, /** @type {number} */ k) => (k === i ? withSpan(tr, s, e, dur) : tr));
    this.animation = { ...this.animation, tracks };
    this.tell('edit', { value: this.animation, merge: `bar${i}`, done });
  }

  /** @param {KeyboardEvent} e @param {number} i */
  barKey(e, i) {
    const dur = durationOf(this.animation), step = gridOf(dur) / (e.ctrlKey ? 5 : 1);
    const [s, en] = spanOf(this.animation.tracks[i], dur);
    const way = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
    if (way && e.shiftKey) { this.editSpan(i, s, Math.max(s + 10, Math.min(dur, en + way * step)), true); e.preventDefault(); return; }
    if (way) { const len = en - s, ns = Math.max(0, Math.min(dur - len, s + way * step)); this.editSpan(i, ns, ns + len, true); e.preventDefault(); return; }
    if (e.key === 'Home') { this.editSpan(i, 0, en - s, true); e.preventDefault(); return; }
    if (e.key === 'End') { this.editSpan(i, dur - (en - s), dur, true); e.preventDefault(); return; }
    this.rowKey(e, i);
  }

  /** Keys of a row: Delete, Ctrl+D, Alt+Up/Down. @param {KeyboardEvent} e @param {number} i */
  rowKey(e, i) {
    const n = this.animation.tracks.length;
    if (e.key === 'Delete' && n > 1) { this.tell('action', { action: 'delete', index: i }); e.preventDefault(); return; }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'd') { this.tell('action', { action: 'duplicate', index: i }); e.preventDefault(); return; }
    if (e.altKey && e.key === 'ArrowUp' && i > 0) { this.tell('action', { action: 'up', index: i }); e.preventDefault(); this.focusAfter(i - 1, e); return; }
    if (e.altKey && e.key === 'ArrowDown' && i < n - 1) { this.tell('action', { action: 'down', index: i }); e.preventDefault(); this.focusAfter(i + 1, e); }
  }

  /**
   * Puts the focus on the same part of the row a track moved to, once the moved tracks
   * come back from the page: rows are kept by place, so the focused one now shows the
   * other track.
   * @param {number} i @param {KeyboardEvent} e
   */
  focusAfter(i, e) {
    const cls = /** @type {HTMLElement} */ (e.target).classList.contains('atl-bar') ? '.atl-bar' : '.atl-name';
    this.#focusNext = { index: i, cls, was: this.animation };
  }

  /* ─── Reordering by the name ─── */

  /** @param {PointerEvent} e @param {number} i */
  nameDown(e, i) {
    if (e.button !== 0) return;
    this.drag = { kind: 'row', index: i, x0: e.clientX, y0: e.clientY, span: [0, 0], dur: 0, lane: this.lane(), moved: false, pointer: e.pointerType };
    /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId);
  }

  /** @param {PointerEvent} e */
  nameMove(e) {
    const d = this.drag;
    if (!d || d.kind !== 'row') return;
    if (!d.moved && Math.abs(e.clientY - d.y0) < 6) return;
    d.moved = true;
    const rows = [...this.querySelectorAll('.atl-row')];
    let to = rows.findIndex((r) => { const b = r.getBoundingClientRect(); return e.clientY < b.top + b.height / 2; });
    if (to < 0) to = rows.length;
    if (to > d.index) to -= 1;
    d.to = to;
    rows.forEach((r, k) => r.classList.toggle('is-drop', k === to && to !== d.index));
  }

  /** @param {PointerEvent} e @param {number} i */
  nameUp(e, i) {
    const d = this.drag;
    this.drag = null;
    for (const r of this.querySelectorAll('.atl-row.is-drop')) r.classList.remove('is-drop');
    if (d?.kind === 'row' && d.moved && d.to !== undefined && d.to !== d.index) {
      this.tell('edit', { value: moveTrack(this.animation, d.index, d.to), merge: '', done: true });
      this.tell('pick', { index: d.to });
      return;
    }
    if (!d?.moved) this.tell('pick', { index: i });
    void e;
  }

  /* ─── The ruler: seeking and the round's length ─── */

  /** @param {PointerEvent} e */
  rulerDown(e) {
    if (e.button !== 0 || /** @type {HTMLElement} */ (e.target).closest('.atl-end')) return;
    const dur = durationOf(this.animation);
    this.drag = { kind: 'seek', index: -1, x0: e.clientX, y0: e.clientY, span: [0, 0], dur, lane: this.lane(), moved: true, pointer: e.pointerType };
    /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId);
    this.seekAt(e.clientX);
  }

  /** @param {PointerEvent} e */
  rulerMove(e) {
    const d = this.drag;
    if (d?.kind === 'seek') this.seekAt(e.clientX);
  }

  /** @param {number} x */
  seekAt(x) {
    const d = this.drag;
    if (!d) return;
    const ms = Math.max(0, Math.min(d.dur, ((x - d.lane.left) / Math.max(1, d.lane.width)) * d.dur));
    this.setTime(ms);
    this.tell('seek', { ms });
  }

  /** @param {PointerEvent} e */
  endDown(e) {
    if (e.button !== 0) return;
    this.drag = { kind: 'length', index: -1, x0: e.clientX, y0: e.clientY, span: [0, 0], dur: durationOf(this.animation), lane: this.lane(), moved: false, pointer: e.pointerType };
    /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId);
    e.stopPropagation();
  }

  /** @param {PointerEvent} e */
  endMove(e) {
    const d = this.drag;
    if (d?.kind !== 'length') return;
    d.moved = true;
    const raw = d.dur * ((e.clientX - d.lane.left) / Math.max(1, d.lane.width));
    const g = gridOf(d.dur) / 2;
    const ms = Math.max(LIMITS.duration[0], Math.min(LIMITS.duration[1], Math.round(raw / g) * g));
    this.animation = withDuration(this.animation, ms);
    this.tell('edit', { value: this.animation, merge: 'length', done: false });
  }

  /** @param {PointerEvent} e */
  endUp(e) {
    const d = this.drag;
    this.drag = null;
    if (d?.kind === 'length' && d.moved) this.tell('edit', { value: this.animation, merge: 'length', done: true });
    void e;
  }

  /** @param {KeyboardEvent} e */
  endKey(e) {
    const dur = durationOf(this.animation), step = gridOf(dur);
    const way = e.key === 'ArrowRight' || e.key === 'ArrowUp' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowDown' ? -1 : 0;
    if (!way) return;
    e.preventDefault();
    this.animation = withDuration(this.animation, dur + way * step);
    this.tell('edit', { value: this.animation, merge: 'length', done: true });
  }

  /** @param {KeyboardEvent} e */
  headKey(e) {
    const dur = durationOf(this.animation), step = gridOf(dur) / 2;
    const way = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
    if (!way) return;
    e.preventDefault();
    const ms = Math.max(0, Math.min(dur, this.at * dur + way * step));
    this.setTime(ms);
    this.tell('seek', { ms });
  }

  /* ─── Drawing ─── */

  ruler() {
    const dur = durationOf(this.animation), px = this.scaleWidth ? this.scaleWidth / dur : Infinity;
    // Marks at least TICK_GAP pixels apart, and none under the round's end button.
    let step = gridOf(dur) * (dur / gridOf(dur) > 8 ? 2 : 1);
    while (step * px < TICK_GAP) step *= 2;
    const ticks = [];
    for (let ms = 0; ms < dur - step * 0.4 && (dur - ms) * px >= END_ROOM; ms += step) ticks.push(ms);
    return html`<div class="atl-ruler">
      <div class="atl-label-gap"></div>
      <div class="atl-scale" @pointerdown=${(/** @type {PointerEvent} */ e) => this.rulerDown(e)} @pointermove=${(/** @type {PointerEvent} */ e) => this.rulerMove(e)}
        @pointerup=${() => { this.drag = null; }}>
        ${ticks.map((ms) => html`<span class="atl-tick" aria-hidden="true" .style=${`--x: ${ms / dur}`}>${secShown(ms)}</span>`)}
        <button type="button" class="atl-end" aria-label=${`${t('round')}: ${t('seconds', { n: secShown(dur) })}`} title=${t('round')}
          @pointerdown=${(/** @type {PointerEvent} */ e) => this.endDown(e)} @pointermove=${(/** @type {PointerEvent} */ e) => this.endMove(e)}
          @pointerup=${(/** @type {PointerEvent} */ e) => this.endUp(e)} @keydown=${(/** @type {KeyboardEvent} */ e) => this.endKey(e)}>${t('seconds', { n: secShown(dur) })}</button>
      </div>
      <div class="atl-tail"></div>
    </div>`;
  }

  /** @param {any} tr @param {number} i */
  row(tr, i) {
    const dur = durationOf(this.animation);
    const [s, e] = spanOf(tr, dur);
    const { title, sub } = this.names(tr, i);
    const hidden = this.off.has(i);
    const colours = Array.isArray(tr.colors) && tr.colors.length ? tr.colors : ['#808080'];
    const across = tr.motion === 'shape' ? barColours(tr, dur, colours) : null;
    const n = this.animation.tracks.length;
    const items = [
      { label: t('duplicate'), icon: 'dup', disabled: n >= LIMITS.tracks, run: () => this.tell('action', { action: 'duplicate', index: i }) },
      { label: t('up'), icon: 'up', disabled: i === 0, run: () => this.tell('action', { action: 'up', index: i }) },
      { label: t('down'), icon: 'down', disabled: i === n - 1, run: () => this.tell('action', { action: 'down', index: i }) },
      { separator: true },
      { label: t('delete'), icon: 'trash', danger: true, disabled: n <= 1, run: () => this.tell('action', { action: 'delete', index: i }) },
    ];
    return html`<div class=${['atl-row', i === this.selected && 'is-on', hidden && 'is-hidden'].filter(Boolean).join(' ')} role="listitem" data-index=${i}>
      <button type="button" class="atl-eye" aria-pressed=${String(!hidden)} aria-label=${hidden ? t('show', { name: title }) : t('hide', { name: title })}
        title=${hidden ? t('show', { name: title }) : t('hide', { name: title })} @click=${() => this.tell('hide', { index: i })}>${icon(hidden ? 'eye-off' : 'eye')}</button>
      <button type="button" class="atl-name" aria-current=${i === this.selected ? 'true' : 'false'} title=${t('reorder', { name: title })}
        @pointerdown=${(/** @type {PointerEvent} */ ev) => this.nameDown(ev, i)} @pointermove=${(/** @type {PointerEvent} */ ev) => this.nameMove(ev)}
        @pointerup=${(/** @type {PointerEvent} */ ev) => this.nameUp(ev, i)} @keydown=${(/** @type {KeyboardEvent} */ ev) => this.rowKey(ev, i)}
        @click=${(/** @type {MouseEvent} */ ev) => { if (ev.detail === 0) this.tell('pick', { index: i }); }}>
        <span class="atl-title">${title}</span>${sub ? html`<span class="atl-sub">${sub}</span>` : nothing}
      </button>
      <div class="atl-lane">
        <div class="atl-bar" tabindex="0" role="slider" aria-label=${t('bar', { name: title, from: secShown(s), to: secShown(e) })} aria-valuemin="0" aria-valuemax=${sec(dur)}
          aria-valuenow=${sec(s)} aria-valuetext=${t('bar', { name: title, from: secShown(s), to: secShown(e) })} aria-description=${t('barHelp')}
          .style=${`--s: ${s / dur}; --e: ${e / dur}`}
          @pointerdown=${(/** @type {PointerEvent} */ ev) => this.barDown(ev, i)} @pointermove=${(/** @type {PointerEvent} */ ev) => this.barMove(ev)}
          @pointerup=${(/** @type {PointerEvent} */ ev) => this.barUp(ev)} @pointercancel=${(/** @type {PointerEvent} */ ev) => this.barUp(ev)}
          @keydown=${(/** @type {KeyboardEvent} */ ev) => this.barKey(ev, i)} @focus=${() => { if (this.selected !== i) this.tell('pick', { index: i }); }}>
          ${across ? html`<i .style=${`background-image: ${across}`}></i>` : colours.map((c) => html`<i .style=${`background-color: ${c}`}></i>`)}
          ${frameMarks(tr, e - s, 8 / Math.max(1, ((this.querySelector('.atl-lane')?.clientWidth ?? 600) * (e - s)) / dur)).map((x) => html`<b class="atl-frame" .style=${`--f: ${x}`}></b>`)}
        </div>
        ${this.marks ? this.marks(tr, i) : nothing}
      </div>
      <cd-menu class="atl-more" placement="bottom-end" label=${t('more', { name: title })} .items=${items}>
        <cd-button small ghost icon-only icon="more" label=${t('more', { name: title })}></cd-button>
      </cd-menu>
    </div>`;
  }

  render() {
    const tracks = Array.isArray(this.animation?.tracks) ? this.animation.tracks : [];
    const dur = durationOf(this.animation);
    return html`<div class="atl">
      ${this.ruler()}
      <div class="atl-rows" role="list" aria-label=${t('tracks')}>${repeat(tracks, (_tr, i) => i, (tr, i) => this.row(tr, i))}</div>
      <div class="atl-head" tabindex="0" role="slider" aria-label=${t('playHead')} aria-valuemin="0" aria-valuemax=${sec(dur)} aria-valuenow=${sec(this.at * dur)}
        @keydown=${(/** @type {KeyboardEvent} */ e) => this.headKey(e)}
        @pointerdown=${(/** @type {PointerEvent} */ e) => this.rulerDown(e)} @pointermove=${(/** @type {PointerEvent} */ e) => this.rulerMove(e)} @pointerup=${() => { this.drag = null; }}></div>
    </div>`;
  }
}
customElements.define('cd-anim-timeline', CdAnimTimeline);
