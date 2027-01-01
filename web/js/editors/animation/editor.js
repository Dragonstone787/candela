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
  }

  connectedCallback() {
    super.connectedCallback();
    loadEditorData();
    // The motions, the devices and the library arrive: drawn again.
    this.life.addEventListener('abort', effect(() => { void motions.value; void pieces.value; void library.value; this.requestUpdate(); }));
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
    const track = patternKept(this.dropped, i, a.tracks[i], d.track);
    if (track.motion === 'pattern' && a.tracks[i]?.motion !== 'pattern') this._mode = 'draw';
    this.edit({ ...a, tracks: a.tracks.map((/** @type {any} */ tr, /** @type {number} */ k) => (k === i ? track : tr)) }, `${d.merge}:${i}`, d.done);
  }

  async presets() {
    const got = await choosePreset();
    if (!got) return;
    const next = got.add ? withPresetAdded(this.animation, got.animation) : got.animation;
    this.reshape(next, 'preset', got.add ? this.animation.tracks.length : 0);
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

  /** Plays or stops; from the start when a round that doesn't repeat is over. */
  togglePlay() {
    if (!this._playing && !this._loop && (this.preview?.elapsed ?? 0) >= durationOf(this.animation)) this.preview?.seek(0);
    this._playing = !this._playing;
  }

  /** The clock is written by showTime() alone (Lit leaves the span empty): after a render too, for a new round's length. */
  updated() {
    this.showTime(this.preview?.elapsed ?? 0);
  }

  /** @param {number} ms */
  showTime(ms) {
    this.timeline?.setTime(ms);
    const out = this.querySelector('.anim-time');
    if (out) out.textContent = t('time', { at: twoPlaces(Math.max(0, ms)), all: twoPlaces(durationOf(this.animation)) });
  }

  render() {
    const a = this.animation;
    const own = library.value.areas;
    const sel = clamp(this._selected, 0, Math.max(0, (a?.tracks?.length ?? 1) - 1));
    const shown = { ...a, tracks: a.tracks.map((/** @type {any} */ tr, /** @type {number} */ i) => (this._hidden.has(i) ? { ...tr, hidden: true } : tr)) };
    const d = durationOf(a);
    return html`<div class="anim-editor">
      <div class="anim-main">
      <div class="anim-stage">
        ${a.tracks[sel]?.motion === 'pattern' && this._mode === 'draw'
          ? html`<cd-pattern-editor .track=${a.tracks[sel]} @mode=${(/** @type {any} */ e) => { this._mode = e.detail.mode; }}
            @track=${(/** @type {any} */ e) => { e.stopPropagation(); this.keepTrack(sel, e.detail); }}></cd-pattern-editor>`
          : html`${a.tracks[sel]?.motion === 'pattern' ? html`<div class="pat-head">${patternSwitch('preview', (m) => { this._mode = m; })}</div>` : nothing}
        <cd-anim-preview .animation=${shown} ?playing=${this._playing} ?loop=${this._loop} .outline=${this._outline}
          label=${t('preview', { name: this.label || motionName(a.tracks[0]?.motion ?? '') })}
          @time=${(/** @type {any} */ e) => this.showTime(e.detail.ms)} @end=${() => { this._playing = false; }}></cd-anim-preview>`}
      </div>
      <div class="anim-bar">
        <cd-button icon-only icon=${this._playing ? 'pause' : 'play'} label=${this._playing ? t('pause') : t('play')} data-role="play"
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
          .names=${(/** @type {any} */ tr) => ({ title: motionName(tr.motion), sub: areaName(tr.area, own) })}
          @pick=${(/** @type {any} */ e) => { this._selected = e.detail.index; }}
          @edit=${(/** @type {any} */ e) => { e.stopPropagation(); this.edit(e.detail.value, e.detail.merge, e.detail.done); }}
          @hide=${(/** @type {any} */ e) => { const h = new Set(this._hidden); if (h.has(e.detail.index)) h.delete(e.detail.index); else h.add(e.detail.index); this._hidden = h; }}
          @seek=${(/** @type {any} */ e) => { this.preview?.seek(e.detail.ms); this.showTime(e.detail.ms); }}
          @action=${(/** @type {any} */ e) => this.act(e.detail.action, e.detail.index)}></cd-anim-timeline>
      </div>
      <cd-anim-inspector .track=${a.tracks[sel]} .duration=${d} .pieces=${pieces.value} .own=${own} .blends=${this.blends}
          @track=${(/** @type {any} */ e) => { e.stopPropagation(); this.keepTrack(sel, e.detail); }}
          @outline=${(/** @type {any} */ e) => { this._outline = e.detail.area; }}
          @keep=${(/** @type {any} */ e) => this.keepArea(e.detail.name, e.detail.area)}></cd-anim-inspector>
    </div>`;
  }
}
customElements.define('cd-animation-editor', CdAnimationEditor);
