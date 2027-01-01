// @ts-check
// <cd-shape-fields>: the inspector's fields of a shape track. For the keyframe the clock is
// on: its form (small pictures), width and height in keys (kept together by a toggle), turn,
// line, colour, strength and moment; then "To the next", the curve it goes on with; then the
// whole shape's: whole or soft keys, how much of a key counts, the trail, what it does at the
// end. With the clock between two keyframes the fields show the state the shape has there,
// and a change adds a keyframe there.
//
// `track`, `duration`, `clock` (ms), `keyframe` (the one chosen). Events (bubbling): `track`
// { track, merge, done }, `keyframe` { index, seek }, `tool` { tool } (pick keys, draw).
// setTime(ms) moves the curve's dot while the animation plays.

import { CdElement, icon } from '../../base/element.js';
import { html, nothing, svg } from '../../base/lit.js';
import { clamp, num } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { MOTIONS } from '../../lib/animation.js';
import { SHAPE_LIMITS, poseAt, poseDistance, readShape } from '../../lib/shape-draw.js';
import { FORMS } from '../../lib/shape-forms.js';
import {
  EASES, atOfMs, cellsLike, changeAt, frameAt, frameMs, frameThere, framesOf, moveFrame, phaseAt, removeFrame, sameEase, setFrame, stateAt,
} from '../../lib/shape-frames.js';
import { outlineOf, pathOf, stepFor } from '../../lib/shape-outline.js';
import { pieces } from './data.js';
import { pieceFor, placeOn } from './shape-place.js';
import { formName, keyframeWords } from './shape-words.js';
import './curve-box.js';
import '../../kit/slider.js';
import '../../kit/segmented.js';
import '../../kit/number.js';
import '../../kit/button.js';
import '../../kit/help.js';

const t = messages('lighting.animation.shape.fields', {
  between: 'Between keyframes {a} and {b}',
  betweenHelp: 'A change here adds a keyframe at this moment.',
  before: 'Keyframe before',
  after: 'Keyframe after',
  add: 'Keyframe',
  addLabel: 'Add a keyframe at the play head',
  remove: 'Take out this keyframe',
  form: 'Shape',
  pickKeys: 'Select keys',
  draw: 'Draw',
  width: 'Width',
  height: 'Height',
  keys: 'keys',
  lock: 'Width and height together',
  turn: 'Turn',
  line: 'Line',
  filled: 'Filled',
  outline: 'Outline',
  thickness: 'Thickness',
  colour: 'Colour',
  colourN: 'Colour {n}',
  addColour: 'Add a colour',
  opacity: 'Strength',
  time: 'Time',
  next: 'To the next',
  nextHelp: 'How the shape goes on from this keyframe to the next: drag the two handles, or pick a curve. Above the box and below it the shape swings over.',
  last: 'The last keyframe: the shape stays here until the run ends.',
  turnsBack: 'The last keyframe: the shape goes back the same way from here.',
  straight: 'Straight',
  soft: 'Soft',
  fast: 'Fast start',
  slow: 'Slow start',
  over: 'Overshoot',
  hold: 'Jump',
  bounce: 'Bounce',
  curves: 'Curves',
  whole: 'Whole shape',
  keysMode: 'Keys',
  wholeKeys: 'Whole',
  softKeys: 'Soft',
  keysHelp: 'Whole: a key is on or off, lit when the shape covers enough of it, and a shape of one key lights exactly one. Soft: keys at the edge glow as far as the shape reaches.',
  cover: 'Covered',
  coverHelp: 'How much of a key the shape must cover to light it.',
  edge: 'Edge',
  trail: 'Trail',
  trailHelp: 'Where the shape was goes dark over this time, in the colour it had there.',
  end: 'At the end',
  again: 'Again',
  round: 'Round',
  back: 'There and back',
  endHelp: 'Again: from the last keyframe it waits, then starts over. Round: from the last keyframe it goes on into the first. There and back: it goes back the same way.',
});

/** The colours a new one is taken from. */
const MORE = ['#ff2a6d', '#2f7bff', '#ffae00', '#1fd18a', '#ffffff', '#a040ff', '#00c8ff', '#ff4614'];

/** The forms' small pictures as SVG paths, made once. @type {Map<string, string>} */
const pictures = new Map();
/** @param {string} form */
function pictureOf(form) {
  let d = pictures.get(form);
  if (d !== undefined) return d;
  // Keys as one outline would read as a blob: four keycaps apart show what the form is.
  if (form === 'keys') {
    const cap = (/** @type {number} */ x, /** @type {number} */ y) => `M${x + 1} ${y}h3a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-3a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1z`;
    d = cap(7.5, 4) + cap(1.5, 10.5) + cap(7.5, 10.5) + cap(13.5, 10.5);
    pictures.set(form, d);
    return d;
  }
  const fig = readShape(/** @type {any} */ ({ keyframes: [{ at: 0, x: 0.5, y: 0.5, form, w: 2, h: 2 }] }));
  if (!fig) return '';
  const pose = poseAt(fig, 0, [[0, 0, 0]]);
  const [a, b] = pose.half;
  d = pathOf(outlineOf(poseDistance(fig, pose), a, b, stepFor(a, b) / 2), a, b, 20);
  pictures.set(form, d);
  return d;
}

/** @param {number} ms */
const s = (ms) => Math.round(ms) / 1000;

export class CdShapeFields extends CdElement {
  static properties = {
    track: { attribute: false },
    duration: { type: Number },
    clock: { type: Number },
    keyframe: { type: Number },
    _lock: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.track = null;
    this.duration = 1200;
    this.clock = 0;
    this.keyframe = 0;
    this._lock = false;
  }

  get shape() { return this.track?.shape; }

  get keyIs() {
    const piece = pieceFor(pieces.value, this.track);
    return /** @type {[number, number]} */ ((piece && placeOn(pieces.value, this.track, piece.id)?.keyIs) ?? [1 / 22.5, 1 / 6.25]);
  }

  /**
   * Where the clock is, the keyframe it is on and the one the transition leaves.
   * @param {number} [clock]  The play head, when it moved before this has been drawn again.
   */
  view(clock = this.clock) {
    const shape = this.shape, kf = framesOf(shape);
    const k = phaseAt(this.track, this.duration, clock);
    const on = frameAt(shape, k, this.keyframe);
    const frame = on >= 0 ? kf[on] : stateAt(shape, k, this.keyIs).frame;
    // The transition: the one the keyframe leaves, or the one the clock is in.
    let from = on;
    if (from < 0) {
      from = kf.reduce((last, f, i) => (f.at <= k ? i : last), -1);
      if (from < 0) from = this.shape?.end === 'round' ? kf.length - 1 : 0;
    }
    return { k, on, kf, frame, from };
  }

  /** @param {string} type @param {any} detail */
  tell(type, detail) { this.dispatchEvent(new CustomEvent(type, { bubbles: true, detail })); }

  /** @param {any} shape @param {string} merge @param {boolean} [done] */
  send(shape, merge, done = true) { this.tell('track', { track: { ...this.track, shape }, merge, done }); }

  /** The keyframe at the clock changed: the one there, or a new one. @param {Record<string, any> | ((f: any) => Record<string, any>)} fields @param {string} merge @param {boolean} [done] */
  change(fields, merge, done = true) {
    const v = this.view();
    const got = changeAt(this.shape, v.k, fields, this.keyIs, this.keyframe);
    this.send(got.shape, `${merge}:${got.index}`, done);
    if (got.added) this.tell('keyframe', { index: got.index, seek: false });
  }

  /** A whole shape's field. @param {Record<string, any>} fields @param {string} merge @param {boolean} [done] */
  whole(fields, merge, done = true) {
    const next = { ...this.shape };
    for (const [k, v] of Object.entries(fields)) { if (v === null || v === undefined) delete next[k]; else next[k] = v; }
    this.send(next, merge, done);
  }

  /** A slider's or number's field of the keyframe: `input` shows, `change` keeps. @param {string} key @param {(v: number, f: any) => Record<string, any>} to */
  live(key, to) {
    return {
      input: (/** @type {any} */ e) => this.change((f) => to(num(e.target.value), f), `shape-${key}`, false),
      change: (/** @type {any} */ e) => this.change((f) => to(num(e.target.value), f), `shape-${key}`, true),
    };
  }

  /** @param {string} form */
  pickForm(form) {
    const v = this.view();
    if (form === 'keys') { this.tell('tool', { tool: 'keys' }); return; }
    if (form === 'drawing') {
      if (v.frame.form !== 'drawing') {
        // A drawing that looks like the form it was, to draw on.
        const fig = readShape(/** @type {any} */ ({ keyframes: [{ ...v.frame, turn: 0, at: 0 }] }));
        const d = fig ? poseDistance(fig, poseAt(fig, 0, [[0, 0, 0]])) : () => -1;
        const cells = cellsLike(v.frame.w, v.frame.h, (u, w) => d(u, w) < 0);
        this.change({ form: 'drawing', cells, keys: null }, 'shape-form');
      }
      this.tell('tool', { tool: 'drawing' });
      return;
    }
    this.change({ form, keys: null, cells: null }, 'shape-form');
  }

  /** Goes to the keyframe before or after the clock. @param {number} by */
  step(by) {
    const v = this.view();
    if (!v.kf.length) return;
    const before = v.kf.filter((f) => f.at < v.k - 1e-9).length;
    const to = by < 0 ? (v.on >= 0 ? v.on - 1 : before - 1) : (v.on >= 0 ? v.on + 1 : before);
    this.tell('keyframe', { index: clamp(to, 0, v.kf.length - 1), seek: true });
  }

  addHere() {
    const v = this.view();
    const got = frameThere(this.shape, v.k, this.keyIs, this.keyframe);
    if (got.added) this.send(got.shape, 'shape-add');
    this.tell('keyframe', { index: got.index, seek: false });
  }

  removeHere() {
    const v = this.view();
    if (v.on < 0 || v.kf.length <= 1) return;
    this.send(removeFrame(this.shape, v.on), 'shape-remove');
    this.tell('keyframe', { index: Math.max(0, v.on - 1), seek: true });
  }

  /** The keyframe's moment, as seconds of the round. @param {number} sec */
  moveTo(sec) {
    const v = this.view();
    if (v.on < 0) return;
    const got = moveFrame(this.shape, v.on, atOfMs(this.track, this.duration, sec * 1000));
    this.send(got.shape, `shape-time:${v.on}`);
    this.tell('keyframe', { index: got.index, seek: true });
  }

  /** The transition's curve. @param {any} ease @param {boolean} done */
  ease(ease, done) {
    const v = this.view();
    const kept = sameEase(ease, EASES.soft) ? null : ease;
    this.send(setFrame(this.shape, v.from, { ease: kept }), `shape-ease:${v.from}`, done);
  }

  /** A colour added to the track's and given to the keyframe. */
  addColour() {
    const colours = this.colours;
    if (colours.length >= 8) return;
    const hex = MORE.find((c) => !colours.includes(c)) ?? '#ffffff';
    const next = [...colours, hex];
    const v = this.view();
    const got = changeAt(this.shape, v.k, { color: next.length }, this.keyIs, this.keyframe);
    this.tell('track', { track: { ...this.track, colors: next, shape: got.shape }, merge: 'shape-colour-add', done: true });
    if (got.added) this.tell('keyframe', { index: got.index, seek: false });
  }

  get colours() {
    const own = MOTIONS.shape.colors;
    return Array.isArray(this.track?.colors) && this.track.colors.length ? this.track.colors : own;
  }

  /** Moves the curve's dot to where the animation is at `ms` of the round. @param {number} ms */
  setTime(ms) {
    const box = /** @type {import('./curve-box.js').CdCurveBox | null} */ (this.querySelector('cd-curve-box'));
    if (!box || !this.track) return;
    const v = this.view(ms), kf = v.kf, n = kf.length;
    const a = kf[v.from], b = kf[(v.from + 1) % n];
    if (!a || !b || n < 2) { box.dot(null); return; }
    const k = v.k;
    const span = v.from + 1 < n ? b.at - a.at : 1 - a.at + b.at;
    const gone = k >= a.at ? k - a.at : k + 1 - a.at;
    box.dot(span > 0 && gone <= span + 1e-9 && (v.from + 1 < n || this.shape?.end === 'round') ? gone / span : null);
  }

  render() {
    const tr = this.track, shape = this.shape;
    if (!tr || !shape) return nothing;
    const v = this.view(), f = v.frame, kf = v.kf, n = kf.length;
    const L = SHAPE_LIMITS;
    const colours = this.colours;
    const colour = clamp(num(f.color, 1), 1, colours.length);
    const w = this.live('w', (x, g) => (this._lock && g.w && g.h ? { w: clamp(x, L.minKeys, L.maxKeys), h: clamp(g.h * x / g.w, L.minKeys, L.maxKeys) } : { w: clamp(x, L.minKeys, L.maxKeys) }));
    const h = this.live('h', (x, g) => (this._lock && g.w && g.h ? { h: clamp(x, L.minKeys, L.maxKeys), w: clamp(g.w * x / g.h, L.minKeys, L.maxKeys) } : { h: clamp(x, L.minKeys, L.maxKeys) }));
    const turn = this.live('turn', (x) => ({ turn: clamp(x, -3600, 3600) || null }));
    const thick = this.live('line', (x) => ({ line: clamp(x, 0.25, L.maxLine) }));
    const opacity = this.live('opacity', (x) => ({ opacity: x >= 1 ? null : clamp(x, 0, 1) }));
    const a = kf[v.from], hasNext = n > 1 && (v.from < n - 1 || shape.end === 'round');
    const ease = a?.ease ?? EASES.soft;
    const edge = shape.edge === 'soft' ? 'soft' : 'whole';
    const cover = { input: (/** @type {any} */ e) => this.whole({ cover: this.coverOf(e) }, 'shape-cover', false), change: (/** @type {any} */ e) => this.whole({ cover: this.coverOf(e) }, 'shape-cover') };
    const softness = { input: (/** @type {any} */ e) => this.tell('track', { track: { ...tr, softness: clamp(num(e.target.value), 0, 1) }, merge: 'softness', done: false }),
      change: (/** @type {any} */ e) => this.tell('track', { track: { ...tr, softness: clamp(num(e.target.value), 0, 1) }, merge: 'softness', done: true }) };
    const title = v.on >= 0 ? keyframeWords(v.on, n) : t('between', { a: v.from + 1, b: ((v.from + 1) % n) + 1 });
    return html`<fieldset class="anim-insp-group shp-fields">
        <legend>${title}</legend>
        <div class="shp-frame-bar">
          <cd-button small ghost icon-only icon="step-back" label=${t('before')} @click=${() => this.step(-1)}></cd-button>
          <cd-button small ghost icon-only icon="step-fwd" label=${t('after')} @click=${() => this.step(1)}></cd-button>
          <span class="shp-tool-gap"></span>
          <cd-button small icon="plus" label=${t('add')} full-label=${t('addLabel')} data-role="shape-add" ?disabled=${v.on >= 0 || n >= L.keyframes}
            @click=${() => this.addHere()}></cd-button>
          <cd-button small ghost icon-only icon="trash" label=${t('remove')} data-role="shape-remove" ?disabled=${v.on < 0 || n <= 1}
            @click=${() => this.removeHere()}></cd-button>
        </div>
        ${v.on < 0 ? html`<p class="help shp-between">${t('betweenHelp')}</p>` : nothing}
        <div class="shp-forms" role="radiogroup" aria-label=${t('form')}>
          ${FORMS.map((form) => html`<button type="button" role="radio" class=${form === f.form ? 'shp-form is-on' : 'shp-form'} aria-checked=${String(form === f.form)}
            title=${formName(form)} aria-label=${formName(form)} data-form=${form} @click=${() => this.pickForm(form)}>
            ${form === 'drawing' ? icon('edit') : html`<svg viewBox="0 0 20 20" aria-hidden="true">${svg`<path d=${pictureOf(form)} fill-rule="evenodd"></path>`}</svg>`}
          </button>`)}
        </div>
        ${f.form === 'keys' ? html`<cd-button small icon="k-keyboard" label=${t('pickKeys')} data-role="shape-pick-keys" @click=${() => this.tell('tool', { tool: 'keys' })}></cd-button>` : nothing}
        ${f.form === 'drawing' ? html`<cd-button small icon="edit" label=${t('draw')} data-role="shape-draw" @click=${() => this.tell('tool', { tool: 'drawing' })}></cd-button>` : nothing}
        <div class="shp-size">
          <cd-number label=${t('width')} unit=${t('keys')} min=${L.minKeys} max=${L.maxKeys} step="0.5" decimals="2" .value=${f.w} data-role="shape-w"
            @input=${w.input} @change=${w.change}></cd-number>
          <cd-button small ghost icon-only icon=${this._lock ? 'link' : 'unlink'} label=${t('lock')} .pressed=${this._lock}
            @click=${() => { this._lock = !this._lock; }}></cd-button>
          <cd-number label=${t('height')} unit=${t('keys')} min=${L.minKeys} max=${L.maxKeys} step="0.5" decimals="2" .value=${f.h} data-role="shape-h"
            @input=${h.input} @change=${h.change}></cd-number>
        </div>
        <div class="anim-insp-pair">
          <cd-number label=${t('turn')} unit="°" min="-3600" max="3600" step="5" decimals="1" .value=${num(f.turn, 0)} data-role="shape-turn"
            @input=${turn.input} @change=${turn.change}></cd-number>
          <cd-number label=${t('time')} unit="s" min="0" max=${s(this.duration)} step="0.05" decimals="2" ?disabled=${v.on < 0}
            .value=${s(v.on >= 0 ? frameMs(tr, this.duration, f.at) : this.clock)} data-role="shape-time"
            @change=${(/** @type {any} */ e) => this.moveTo(num(e.target.value))}></cd-number>
        </div>
        <cd-segmented small label=${t('line')} .value=${num(f.line, 0) > 0 ? 'outline' : 'filled'}
          .options=${[{ value: 'filled', label: t('filled') }, { value: 'outline', label: t('outline') }]}
          @change=${(/** @type {any} */ e) => { e.stopPropagation(); this.change({ line: e.target.value === 'outline' ? Math.max(1, Math.min(f.w, f.h) / 4) : null }, 'shape-line'); }}></cd-segmented>
        ${num(f.line, 0) > 0 ? html`<cd-number label=${t('thickness')} unit=${t('keys')} min="0.25" max=${L.maxLine} step="0.25" decimals="2" .value=${f.line}
          @input=${thick.input} @change=${thick.change}></cd-number>` : nothing}
        <div class="shp-colours" role="radiogroup" aria-label=${t('colour')}>
          <span class="anim-insp-label">${t('colour')}</span>
          <div class="pat-colours">
            ${colours.map((/** @type {string} */ c, /** @type {number} */ i) => html`<button type="button" role="radio" class=${i + 1 === colour ? 'pat-colour is-on' : 'pat-colour'}
              aria-checked=${String(i + 1 === colour)} aria-label=${t('colourN', { n: i + 1 })} title=${t('colourN', { n: i + 1 })} .style=${`--swatch: ${c}`}
              @click=${() => this.change({ color: i === 0 ? null : i + 1 }, 'shape-colour')}></button>`)}
            ${colours.length < 8 ? html`<cd-button small ghost icon-only icon="plus" label=${t('addColour')} @click=${() => this.addColour()}></cd-button>` : nothing}
          </div>
        </div>
        <cd-slider label=${t('opacity')} percent min="0" max="1" step="0.01" .value=${num(f.opacity, 1)} @input=${opacity.input} @change=${opacity.change}></cd-slider>
      </fieldset>
      <fieldset class="anim-insp-group shp-next">
        <legend>${t('next')}<cd-help label=${t('next')} .text=${t('nextHelp')}></cd-help></legend>
        ${hasNext ? html`<cd-curve-box label=${t('next')} .value=${ease} @ease=${(/** @type {any} */ e) => { e.stopPropagation(); this.ease(e.detail.value, e.detail.done); }}></cd-curve-box>
          <div class="anim-chips shp-eases" role="group" aria-label=${t('curves')}>
            ${/** @type {(keyof typeof EASES)[]} */ (['straight', 'soft', 'fast', 'slow', 'over', 'hold', 'bounce']).map((id) => html`<button type="button"
              class=${sameEase(ease, EASES[id]) ? 'anim-chip is-on' : 'anim-chip'} aria-pressed=${String(sameEase(ease, EASES[id]))} data-ease=${id}
              @click=${() => this.ease(EASES[id], true)}>${t(id)}</button>`)}
          </div>`
        : html`<p class="help">${shape.end === 'back' ? t('turnsBack') : t('last')}</p>`}
      </fieldset>
      <fieldset class="anim-insp-group shp-whole">
        <legend>${t('whole')}</legend>
        <cd-segmented small label=${t('keysMode')} help=${t('keysHelp')} .value=${edge}
          .options=${[{ value: 'whole', label: t('wholeKeys') }, { value: 'soft', label: t('softKeys') }]}
          @change=${(/** @type {any} */ e) => { e.stopPropagation(); this.whole({ edge: e.target.value === 'soft' ? 'soft' : null }, 'shape-edge'); }}></cd-segmented>
        ${edge === 'whole'
          ? html`<cd-slider label=${t('cover')} help=${t('coverHelp')} percent min=${L.minCover} max=${L.maxCover} step="0.05" .value=${num(shape.cover, 0.5)}
            @input=${cover.input} @change=${cover.change}></cd-slider>`
          : html`<cd-slider label=${t('edge')} unit=${t('keys')} min="0" max="1" step="0.05" .value=${num(tr.softness, MOTIONS.shape.softness)}
            @input=${softness.input} @change=${softness.change}></cd-slider>`}
        <cd-number label=${t('trail')} help=${t('trailHelp')} unit="s" min="0" max=${L.maxTrailMs / 1000} step="0.05" decimals="2" .value=${num(shape.trail_ms, 0) / 1000}
          data-role="shape-trail" @change=${(/** @type {any} */ e) => this.whole({ trail_ms: Math.round(clamp(num(e.target.value), 0, L.maxTrailMs / 1000) * 1000) || null }, 'shape-trail')}></cd-number>
        <cd-segmented small label=${t('end')} help=${t('endHelp')} .value=${shape.end ?? 'again'}
          .options=${[{ value: 'again', label: t('again') }, { value: 'round', label: t('round') }, { value: 'back', label: t('back') }]}
          @change=${(/** @type {any} */ e) => { e.stopPropagation(); this.whole({ end: e.target.value === 'again' ? null : e.target.value }, 'shape-end'); }}></cd-segmented>
      </fieldset>`;
  }

  /** @param {any} e */
  coverOf(e) { const c = clamp(num(e.target.value), SHAPE_LIMITS.minCover, SHAPE_LIMITS.maxCover); return Math.abs(c - 0.5) < 1e-9 ? null : Math.round(c * 100) / 100; }
}
customElements.define('cd-shape-fields', CdShapeFields);

