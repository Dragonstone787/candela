// @ts-check
// A shape track's keyframes on the timeline: diamonds in their colours on the track's lane,
// where the keyframe first comes in the round (where it comes again, fainter). A click goes
// to it and moves the clock there; a drag moves it in time, snapping to the other keyframes
// and to the grid; with the keyboard Left and Right move it, Delete takes it out, Ctrl+C
// and Ctrl+V copy it to the clock. A double click on the bar adds one there.
//
// shapeMarks() draws them for <cd-anim-timeline>'s `marks`; events (bubbling): `keyframe`
// { track, index, seek } and `shape-track` { index, track, merge, done }.

import { html, nothing } from '../../base/lit.js';
import { durationOf, gridOf, snap, spanOf } from '../../lib/animations.js';
import { formatNumber, messages } from '../../lib/i18n.js';
import { atOfMs, frameThere, framesMs, framesOf, moveFrame, pasteFrame, phaseAt, removeFrame } from '../../lib/shape-frames.js';
import { copiedFrame, copyFrame } from './shape-place.js';
import { formName } from './shape-words.js';

const t = messages('lighting.animation.shape.marks', {
  mark: 'Keyframe {n} of {of}, {form}, at {at} s',
  markHelp: 'Left and Right move it in time, Delete takes it out, Ctrl+C copies it, Ctrl+V puts a copy in at the play head.',
});

/** How near another keyframe or the grid a dragged one snaps, in pixels. */
const SNAP = 7;

/** @param {number} ms */
const secShown = (ms) => formatNumber(Math.round(ms / 10) / 100, { maximumFractionDigits: 2 });

/** @type {{ track: number, index: number, pointer: number, lane: DOMRect, moved: boolean, x0: number, merge: string, shape0: any } | null} */
let drag = null;
let changes = 0;

/** @param {Element} from @param {string} type @param {any} detail */
const tell = (from, type, detail) => from.dispatchEvent(new CustomEvent(type, { bubbles: true, detail }));

/**
 * The keyframes of track `i` as diamonds on its lane.
 * @param {any} animation @param {number} i
 * @param {{ chosen: boolean, keyframe: number, clock: number }} o  Whether the track is the chosen one, its chosen keyframe, the clock.
 */
export function shapeMarks(animation, i, o) {
  const tr = animation?.tracks?.[i];
  if (tr?.motion !== 'shape') return nothing;
  const d = durationOf(animation), kf = framesOf(tr.shape);
  const colours = Array.isArray(tr.colors) && tr.colors.length ? tr.colors : ['#2f7bff', '#ff2a6d'];
  /** Where the others come, to snap to. @param {number} skip */
  const targets = (skip) => kf.flatMap((f, n) => (n === skip ? [] : framesMs(tr, d, f.at)));
  /** @param {PointerEvent} e @param {number} n */
  const down = (e, n) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    const el = /** @type {HTMLElement} */ (e.currentTarget);
    const lane = /** @type {HTMLElement} */ (el.closest('.atl-lane')).getBoundingClientRect();
    el.setPointerCapture(e.pointerId);
    el.focus({ preventScroll: true });
    drag = { track: i, index: n, pointer: e.pointerId, lane, moved: false, x0: e.clientX, merge: `shape-time:${++changes}`, shape0: tr.shape };
    tell(el, 'keyframe', { track: i, index: n, seek: true });
  };
  /** @param {PointerEvent} e */
  const move = (e) => {
    const g = drag;
    if (!g || g.pointer !== e.pointerId) return;
    if (!g.moved && Math.abs(e.clientX - g.x0) < 3) return;
    g.moved = true;
    const perPx = d / Math.max(1, g.lane.width);
    const ms = snap((e.clientX - g.lane.left) * perPx, targets(g.index), gridOf(d) / 2, SNAP * perPx);
    const got = moveFrame(g.shape0, g.index, atOfMs(tr, d, ms));
    g.index = got.index;
    g.shape0 = got.shape;
    const el = /** @type {Element} */ (e.currentTarget);
    tell(el, 'shape-track', { index: i, track: { ...tr, shape: got.shape }, merge: g.merge, done: false });
    tell(el, 'keyframe', { track: i, index: got.index, seek: true });
  };
  /** @param {PointerEvent} e */
  const up = (e) => {
    const g = drag;
    if (!g || g.pointer !== e.pointerId) return;
    drag = null;
    if (g.moved) tell(/** @type {Element} */ (e.currentTarget), 'shape-track', { index: i, track: { ...tr, shape: g.shape0 }, merge: g.merge, done: true });
  };
  /** @param {KeyboardEvent} e @param {number} n */
  const key = (e, n) => {
    const el = /** @type {Element} */ (e.currentTarget);
    const ctrl = e.ctrlKey || e.metaKey;
    const way = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
    /** @param {any} shape @param {number} index @param {string} merge */
    const keep = (shape, index, merge) => {
      tell(el, 'shape-track', { index: i, track: { ...tr, shape }, merge, done: true });
      tell(el, 'keyframe', { track: i, index, seek: true });
      // The diamond of the same keyframe keeps the focus once it is drawn again.
      requestAnimationFrame(() => /** @type {HTMLElement | null} */ (el.closest('.atl-lane')?.querySelector(`.atl-key[data-n="${index}"]`) ?? null)?.focus());
    };
    if (way && !ctrl && !e.altKey) {
      e.preventDefault();
      e.stopPropagation();
      const step = e.shiftKey ? 10 : gridOf(d) / 4;
      const got = moveFrame(tr.shape, n, atOfMs(tr, d, framesMs(tr, d, kf[n].at)[0] + way * step));
      keep(got.shape, got.index, `shape-time-key:${++changes}`);
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && kf.length > 1) {
      e.preventDefault();
      e.stopPropagation();
      keep(removeFrame(tr.shape, n), Math.max(0, n - 1), `shape-remove:${++changes}`);
    } else if (ctrl && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      e.stopPropagation();
      copyFrame(kf[n]);
    } else if (ctrl && e.key.toLowerCase() === 'v' && copiedFrame()) {
      e.preventDefault();
      e.stopPropagation();
      const got = pasteFrame(tr.shape, copiedFrame(), phaseAt(tr, d, o.clock));
      if (got.index >= 0) keep(got.shape, got.index, `shape-paste:${++changes}`);
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      e.stopPropagation();
      tell(el, 'keyframe', { track: i, index: n, seek: true });
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      e.stopPropagation();
      const to = e.key === 'Home' ? 0 : kf.length - 1;
      tell(el, 'keyframe', { track: i, index: to, seek: true });
      /** @type {HTMLElement | null} */ (el.closest('.atl-lane')?.querySelector(`.atl-key[data-n="${to}"]`) ?? null)?.focus();
    }
  };
  return kf.map((f, n) => {
    const all = framesMs(tr, d, f.at);
    const colour = colours[Math.min(Math.max((f.color ?? 1) - 1, 0), colours.length - 1)];
    const on = o.chosen && n === o.keyframe;
    const label = t('mark', { n: n + 1, of: kf.length, form: formName(String(f.form)), at: secShown(all[0]) });
    return html`${all.slice(1).map((ms) => html`<b class="atl-key-echo" aria-hidden="true" .style=${`--k: ${ms / d}; --c: ${colour}`}></b>`)}
      <button type="button" class=${on ? 'atl-key is-on' : 'atl-key'} data-n=${n} tabindex=${on || (!o.chosen && n === 0) ? '0' : '-1'}
        aria-label=${label} aria-description=${t('markHelp')} aria-pressed=${String(on)} .style=${`--k: ${all[0] / d}; --c: ${colour}`}
        @pointerdown=${(/** @type {PointerEvent} */ e) => down(e, n)} @pointermove=${move} @pointerup=${up} @pointercancel=${up}
        @keydown=${(/** @type {KeyboardEvent} */ e) => key(e, n)}></button>`;
  });
}

/**
 * A double click on a shape track's bar: a keyframe where it was clicked, with the state the
 * shape has there. Returns what to keep, or null.
 * @param {MouseEvent} e @param {any} animation @param {[number, number]} keyIs
 * @returns {{ index: number, track: any, frame: number, ms: number } | null}
 */
export function addOnBar(e, animation, keyIs) {
  const target = /** @type {HTMLElement} */ (e.target);
  const bar = target.closest?.('.atl-bar');
  const row = target.closest?.('.atl-row');
  if (!bar || !row || target.closest('.atl-key')) return null;
  const i = Number(/** @type {HTMLElement} */ (row).dataset.index);
  const tr = animation?.tracks?.[i];
  if (tr?.motion !== 'shape') return null;
  const d = durationOf(animation);
  const lane = /** @type {HTMLElement} */ (row.querySelector('.atl-lane')).getBoundingClientRect();
  const [s, en] = spanOf(tr, d);
  const ms = Math.min(en, Math.max(s, ((e.clientX - lane.left) / Math.max(1, lane.width)) * d));
  const got = frameThere(tr.shape, phaseAt(tr, d, ms), keyIs);
  return { index: i, track: { ...tr, shape: got.shape }, frame: got.index, ms };
}
