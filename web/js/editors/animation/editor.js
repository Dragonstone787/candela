// @ts-check
// <cd-animation-editor>: an animation on the user's devices with its tracks on a
// timeline and the chosen track's fields beside them; presets to start from, and the
// user's own areas. It holds no history of its own: every change is told with `edit`
// and the page keeps it (and its undo), then hands the animation back.
//
//   <cd-animation-editor .animation=${a} label="Kill"
//     @edit=${(e) => change(e.detail.value, e.detail.merge, e.detail.done)}></cd-animation-editor>
//
// `edit` (bubbling) { value, merge, done }: `merge` names the change, so that a run of
// the same one (a slider moved, a bar dragged) is one step back; with `done` false the
// change is to be shown but not kept yet (a drag is going on).

import { CdElement } from '../../base/element.js';
import { html, effect, nothing } from '../../base/lit.js';
import { toast } from '../../core.js';
import { cleanAnimation, duplicateTrack, durationOf, LIMITS, moveTrack, motionOf, newTrack, removeTrack, withDuration } from '../../lib/animations.js';
import { clamp, num } from '../../lib/util.js';
import { formatNumber, messages } from '../../lib/i18n.js';
import { changeLibrary, freeId, library, loadEditorData, motions, pieces } from './data.js';
import { areaName, motionName } from './words.js';
import { choosePreset, saveAsPreset, withPresetAdded } from './presets.js';
import './preview.js';
import './timeline.js';
import './inspector.js';
import { patternKept, patternSwitch } from './pattern-editor.js';
import { shapeKept, shapeSwitch } from './shape-stage.js';
import { addOnBar, shapeMarks } from './shape-marks.js';
import { onKeys, pieceFor, placeOn } from './shape-place.js';
import { frameMs, framesOf, frameThere, phaseAt } from '../../lib/shape-frames.js';
import '../../kit/button.js';
import '../../kit/number.js';

const t = messages('lighting.animation.editor', {
  preview: 'Preview of {name}',
  play: 'Play',
  pause: 'Pause',
  loop: 'Repeat',
  time: '{at} / {all} s',
  round: 'Round',
  rest: 'Pause',
  presets: 'Presets',
  save: 'Save as preset',
  add: 'Track',
  addLabel: 'Add a track',
  full: 'An animation has at most {n} tracks.',
  kept: 'Area kept as {name}.',
  last: 'An animation keeps at least one track.',
});

/** Milliseconds as seconds with two places, written as the language on show writes numbers. @param {number} ms */
const twoPlaces = (ms) => formatNumber(ms / 1000, { minimumFractionDigits: 2, maximumFractionDigits: 2 });

export class CdAnimationEditor extends CdElement {
  static properties = {
    animation: { attribute: false },
    label: {},
    blends: { attribute: false },
    _selected: { state: true },
    _hidden: { state: true },
    _playing: { state: true },
    _loop: { state: true },
    _outline: { state: true },
    _mode: { state: true },
    _keyframe: { state: true },
    _clock: { state: true },
    _tool: { state: true },
    _snap: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.animation = { duration_ms: 1200, tracks: [{ motion: 'still', colors: ['#ffffff'] }] };
    this.label = '';
    /** @type {string[] | null} */
    this.blends = null;
    this._selected = 0;
    /** @type {Set<number>} */
    this._hidden = new Set();
    this._playing = true;
    this._loop = true;
    /** @type {any} */
    this._outline = null;
    /** A pattern track is drawn or played. @type {'draw' | 'preview'} */
    this._mode = 'draw';
    /** Patterns dropped by a switch to another motion, by track (pattern-editor.js). @type {Map<number, any>} */
    this.dropped = new Map();
    /** The same for shapes (shape-stage.js). @type {Map<number, any>} */
    this.droppedShapes = new Map();
    /** A shape track's chosen keyframe, the moment the shape is placed at (ms of the round), what the stage does, and snapping. */
    this._keyframe = 0;
    this._clock = 0;
    /** @type {'place' | 'keys' | 'drawing'} */
    this._tool = 'place';
    this._snap = true;
    /** The time shown last, also while it plays. */
    this.clock = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    loadEditorData();
    // The motions, the devices and the library arrive: drawn again.
    this.life.addEventListener('abort', effect(() => { void motions.value; void pieces.value; void library.value; this.requestUpdate(); }));
    // K adds a keyframe to a shape at the clock, wherever the focus is but in a field.
    this.addEventListener('keydown', (e) => {
      const at = /** @type {HTMLElement} */ (e.target);
      if (e.defaultPrevented || e.key.toLowerCase() !== 'k' || e.ctrlKey || e.metaKey || e.altKey) return;
      if (at.closest('input, textarea, select, [contenteditable], .shp-canvas-wrap')) return;
      if (this.animation.tracks[this.sel]?.motion !== 'shape') return;
      e.preventDefault();
      this.addKeyframe();
    }, { signal: this.life });
  }

  /** The chosen track's number. */
  get sel() { return clamp(this._selected, 0, Math.max(0, (this.animation?.tracks?.length ?? 1) - 1)); }

  /** Moves the clock: the preview, the timeline and the shape's fields follow. @param {number} ms */
  seekTo(ms) {
    this._clock = ms;
    this.clock = ms;
    this.preview?.seek(ms);
    this.showTime(ms);
  }

  /** A shape track's keyframe chosen, the clock moved there with `seek`. @param {{ track?: number, index: number, seek?: boolean }} d */
  pickKeyframe(d) {
    if (d.track !== undefined && d.track !== this.sel) { this._selected = d.track; this._tool = 'place'; }
    this._keyframe = Math.max(0, d.index);
    const a = this.animation, tr = a.tracks[this.sel];
    const f = framesOf(tr?.shape)[d.index];
    if (d.seek && f) this.seekTo(frameMs(tr, durationOf(a), f.at));
  }

  /** How long a key is in the chosen shape track's picture. @returns {[number, number]} */
  keyIs() {
    const tr = this.animation.tracks[this.sel], piece = pieceFor(pieces.value, tr);
    return (piece && placeOn(pieces.value, tr, piece.id)?.keyIs) || [1 / 22.5, 1 / 6.25];
  }

  /** Adds a keyframe to the chosen shape track at the clock, with the state the shape has there. */
  addKeyframe() {
    if (this._playing && !this.working) { this._playing = false; this._clock = this.clock; }
    const a = this.animation, i = this.sel, tr = a.tracks[i];
    const got = frameThere(tr.shape, phaseAt(tr, durationOf(a), this._clock), this.keyIs(), this._keyframe);
    if (got.added) this.keepTrack(i, { track: { ...tr, shape: got.shape }, merge: 'shape-add', done: true });
    this._keyframe = got.index;
  }

  get preview() { return /** @type {import('./preview.js').CdAnimPreview | null} */ (this.querySelector('cd-anim-preview')); }
  get timeline() { return /** @type {import('./timeline.js').CdAnimTimeline | null} */ (this.querySelector('cd-anim-timeline')); }

  /** Tells the page of a change. @param {any} value @param {string} merge @param {boolean} [done] */
  edit(value, merge, done = true) {
    this.animation = value;
    this.dispatchEvent(new CustomEvent('edit', { bubbles: true, detail: { value: cleanAnimation(value, motions.value), merge, done } }));
  }

  /** A change that adds, removes or moves tracks: what was hidden shows again. @param {any} value @param {string} merge @param {number} select */
  reshape(value, merge, select) {
    this._hidden = new Set();
    this.dropped.clear();
    this.droppedShapes.clear();
    this._keyframe = 0;
    this._tool = 'place';
    this._selected = clamp(select, 0, value.tracks.length - 1);
    this.edit(value, merge);
  }

  addTrack() {
    const a = this.animation;
    if (a.tracks.length >= LIMITS.tracks) { toast(t('full', { n: LIMITS.tracks }), { kind: 'warn' }); return; }
    const m = motionOf(motions.value, motions.value.some((x) => x.id === 'chase') ? 'chase' : motions.value[0]?.id ?? 'still');
    const taken = a.tracks.flatMap((/** @type {any} */ tr) => tr.colors ?? []);
    const colours = ['#2b7bff', '#ffae00', '#1fd18a', '#ff2a6d', '#ffffff', '#a040ff'].filter((c) => !taken.includes(c));
    this.reshape({ ...a, tracks: [...a.tracks, newTrack(m, colours)] }, 'add-track', a.tracks.length);
  }

  /** @param {string} action @param {number} i */
  act(action, i) {
    const a = this.animation;
    if (action === 'duplicate') {
      if (a.tracks.length >= LIMITS.tracks) { toast(t('full', { n: LIMITS.tracks }), { kind: 'warn' }); return; }
      this.reshape(duplicateTrack(a, i), 'duplicate', i + 1);
    } else if (action === 'delete') {
      if (a.tracks.length <= 1) { toast(t('last')); return; }
      this.reshape(removeTrack(a, i), 'delete', Math.min(i, a.tracks.length - 2));
    } else if (action === 'up' && i > 0) this.reshape(moveTrack(a, i, i - 1), 'move', i - 1);
    else if (action === 'down' && i < a.tracks.length - 1) this.reshape(moveTrack(a, i, i + 1), 'move', i + 1);
  }

  /** A new version of track `i`, from the inspector or the drawing. @param {number} i @param {{ track: any, merge: string, done: boolean }} d */
  keepTrack(i, d) {
    const a = this.animation;
    let track = shapeKept(this.droppedShapes, i, a.tracks[i], patternKept(this.dropped, i, a.tracks[i], d.track));
    // A new shape starts on whole keys of the keyboard it is placed on.
    if (track.motion === 'shape' && a.tracks[i]?.motion !== 'shape' && !this.droppedShapes.has(i)) {
      const piece = pieceFor(pieces.value, track), place = piece && placeOn(pieces.value, track, piece.id);
      if (place) track = { ...track, shape: onKeys(place, track.shape) };
    }
    if ((track.motion === 'pattern' || track.motion === 'shape') && a.tracks[i]?.motion !== track.motion) { this._mode = 'draw'; this._keyframe = 0; this._tool = 'place'; }
    this.edit({ ...a, tracks: a.tracks.map((/** @type {any} */ tr, /** @type {number} */ k) => (k === i ? track : tr)) }, `${d.merge}:${i}`, d.done);
  }

  /** A double click on a shape track's bar adds a keyframe there. @param {MouseEvent} e */
  addOnBar(e) {
    const got = addOnBar(e, this.animation, this.keyIs());
    if (!got) return;
    this._selected = got.index;
    this.keepTrack(got.index, { track: got.track, merge: 'shape-add', done: true });
    this._keyframe = got.frame;
    this.seekTo(got.ms);
  }

  async presets() {
    const got = await choosePreset();
    if (!got) return;
    const next = got.add ? withPresetAdded(this.animation, got.animation) : got.animation;
    this.reshape(next, 'preset', got.add ? this.animation.tracks.length : 0);
    // It plays from the start, also one with a pattern or a shape.
    this.clock = this._clock = 0;
    this.setMode('preview');
  }

  /** Keeps a drawn area among the user's own. @param {string} name @param {any[]} area */
  async keepArea(name, area) {
    await changeLibrary((now) => {
      const same = now.areas.find((x) => x.name === name);
      const entry = { id: same?.id ?? freeId(now.areas, 'area-'), name, area };
      return { areas: same ? now.areas.map((x) => (x.id === same.id ? entry : x)) : [entry, ...now.areas].slice(0, 128) };
    });
    toast(t('kept', { name }));
  }

  /** Whether the stage shows a pattern or a shape to work on, which stands still. */
  get working() {
    const motion = this.animation?.tracks?.[this.sel]?.motion;
    return this._mode === 'draw' && (motion === 'pattern' || motion === 'shape');
  }

  /** Plays or stops; from the start when a round that doesn't repeat is over. */
  togglePlay() {
    // What is worked on plays in the preview; where it stops is where a shape is placed next.
    if (this.working) { this.setMode('preview'); return; }
    if (this._playing) this._clock = this.clock;
    if (!this._playing && !this._loop && (this.preview?.elapsed ?? 0) >= durationOf(this.animation)) this.preview?.seek(0);
    this._playing = !this._playing;
  }

  /** Draw or Place, which stand still, or Preview, which plays. @param {'draw' | 'preview'} mode */
  setMode(mode) {
    if (mode === 'draw') this._clock = this.clock;
    else { this._tool = 'place'; this._playing = true; }
    this._mode = mode;
  }

  /** The clock is written by showTime() alone (Lit leaves the span empty): after a render too, for a new round's length. */
  updated() {
    this.showTime(this.preview ? this.preview.elapsed : this._clock);
  }

  /** @param {number} ms */
  showTime(ms) {
    this.clock = ms;
    this.timeline?.setTime(ms);
    /** @type {any} */ (this.querySelector('cd-shape-fields'))?.setTime?.(ms);
    const out = this.querySelector('.anim-time');
    if (out) out.textContent = t('time', { at: twoPlaces(Math.max(0, ms)), all: twoPlaces(durationOf(this.animation)) });
  }

  render() {
    const a = this.animation;
    const own = library.value.areas;
    const sel = this.sel;
    const chosen = a.tracks[sel];
    const shown = { ...a, tracks: a.tracks.map((/** @type {any} */ tr, /** @type {number} */ i) => (this._hidden.has(i) ? { ...tr, hidden: true } : tr)) };
    const d = durationOf(a);
    const playing = this._playing && !this.working;
    return html`<div class="anim-editor">
      <div class="anim-main">
      <div class="anim-stage">
        ${chosen?.motion === 'pattern' && this._mode === 'draw'
          ? html`<cd-pattern-editor .track=${chosen} @mode=${(/** @type {any} */ e) => this.setMode(e.detail.mode)}
            @track=${(/** @type {any} */ e) => { e.stopPropagation(); this.keepTrack(sel, e.detail); }}></cd-pattern-editor>`
          : chosen?.motion === 'shape' && this._mode === 'draw'
          ? html`<cd-shape-stage .track=${chosen} .duration=${d} .clock=${this._clock} .keyframe=${this._keyframe} .tool=${this._tool} ?snap=${this._snap}
            @mode=${(/** @type {any} */ e) => this.setMode(e.detail.mode)} @tool=${(/** @type {any} */ e) => { this._tool = e.detail.tool; }}
            @snap=${(/** @type {any} */ e) => { this._snap = e.detail.on; }} @keyframe=${(/** @type {any} */ e) => this.pickKeyframe(e.detail)}
            @track=${(/** @type {any} */ e) => { e.stopPropagation(); this.keepTrack(sel, e.detail); }}></cd-shape-stage>`
          : html`${chosen?.motion === 'pattern' ? html`<div class="pat-head">${patternSwitch('preview', (m) => this.setMode(m))}</div>` : nothing}
        ${chosen?.motion === 'shape' ? html`<div class="pat-head">${shapeSwitch('preview', (m) => this.setMode(m))}</div>` : nothing}
        <cd-anim-preview .animation=${shown} ?playing=${this._playing} ?loop=${this._loop} .outline=${this._outline} .time=${this._clock}
          label=${t('preview', { name: this.label || motionName(a.tracks[0]?.motion ?? '') })}
          @time=${(/** @type {any} */ e) => this.showTime(e.detail.ms)} @end=${() => { this._playing = false; }}></cd-anim-preview>`}
      </div>
      <div class="anim-bar">
        <cd-button icon-only icon=${playing ? 'pause' : 'play'} label=${playing ? t('pause') : t('play')} data-role="play"
          @click=${() => this.togglePlay()}></cd-button>
        <cd-button icon-only icon="loop" label=${t('loop')} .pressed=${this._loop} data-role="loop"
          @click=${() => { this._loop = !this._loop; }}></cd-button>
        <span class="anim-time" aria-hidden="true"></span>
        <cd-number class="anim-round" label=${t('round')} layout="row" size="xs" plain unit="s" min=${LIMITS.duration[0] / 1000} max=${LIMITS.duration[1] / 1000}
          step="0.1" decimals="2" .value=${d / 1000}
          @change=${(/** @type {any} */ e) => this.edit(withDuration(a, Math.round(num(e.target.value) * 1000)), 'duration')}></cd-number>
        <cd-number class="anim-rest" label=${t('rest')} layout="row" size="xs" plain unit="s" min="0" max=${LIMITS.pause[1] / 1000} step="0.1" decimals="2"
          .value=${num(a.pause_ms, 0) / 1000}
          @change=${(/** @type {any} */ e) => { const ms = Math.round(num(e.target.value) * 1000); const next = { ...a }; if (ms > 0) next.pause_ms = ms; else delete next.pause_ms; this.edit(next, 'pause'); }}></cd-number>
        <span class="anim-bar-gap"></span>
        <cd-button icon="palette" label=${t('presets')} data-role="presets" @click=${() => this.presets()}></cd-button>
        <cd-button icon-only icon="pin" label=${t('save')} data-role="save-preset" @click=${() => saveAsPreset(cleanAnimation(this.animation, motions.value))}></cd-button>
        <cd-button icon="plus" label=${t('add')} full-label=${t('addLabel')} data-role="add-track" ?disabled=${a.tracks.length >= LIMITS.tracks}
          @click=${() => this.addTrack()}></cd-button>
      </div>
      <cd-anim-timeline .animation=${a} .selected=${sel} .off=${this._hidden}
          .marks=${(/** @type {any} */ _tr, /** @type {number} */ i) => shapeMarks(a, i, { chosen: i === sel, keyframe: this._keyframe, clock: this._clock })}
          @keyframe=${(/** @type {any} */ e) => { e.stopPropagation(); this.pickKeyframe(e.detail); }}
          @shape-track=${(/** @type {any} */ e) => { e.stopPropagation(); this.keepTrack(e.detail.index, e.detail); }}
          @dblclick=${(/** @type {MouseEvent} */ e) => this.addOnBar(e)}
          .names=${(/** @type {any} */ tr) => ({ title: motionName(tr.motion), sub: areaName(tr.area, own) })}
          @pick=${(/** @type {any} */ e) => { if (e.detail.index !== this._selected) { this._selected = e.detail.index; this._keyframe = 0; this._tool = 'place'; } }}
          @edit=${(/** @type {any} */ e) => { e.stopPropagation(); this.edit(e.detail.value, e.detail.merge, e.detail.done); }}
          @hide=${(/** @type {any} */ e) => { const h = new Set(this._hidden); if (h.has(e.detail.index)) h.delete(e.detail.index); else h.add(e.detail.index); this._hidden = h; }}
          @seek=${(/** @type {any} */ e) => this.seekTo(e.detail.ms)}
          @action=${(/** @type {any} */ e) => this.act(e.detail.action, e.detail.index)}></cd-anim-timeline>
      </div>
      <cd-anim-inspector .track=${chosen} .duration=${d} .pieces=${pieces.value} .own=${own} .blends=${this.blends}
          .keyframe=${this._keyframe} .clock=${this._clock}
          @keyframe=${(/** @type {any} */ e) => { e.stopPropagation(); this.pickKeyframe(e.detail); }}
          @tool=${(/** @type {any} */ e) => { e.stopPropagation(); this._tool = e.detail.tool; this.setMode('draw'); }}
          @track=${(/** @type {any} */ e) => { e.stopPropagation(); this.keepTrack(sel, e.detail); }}
          @outline=${(/** @type {any} */ e) => { this._outline = e.detail.area; }}
          @keep=${(/** @type {any} */ e) => this.keepArea(e.detail.name, e.detail.area)}></cd-anim-inspector>
    </div>`;
  }
}
customElements.define('cd-animation-editor', CdAnimationEditor);
