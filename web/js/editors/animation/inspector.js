// @ts-check
// <cd-anim-inspector>: the fields of the chosen track. Only what its motion uses shows
// (a way, a size, an edge, a middle), besides what every track has: colours, area,
// how it fits, when it shows, how often it runs, fades, strength and mix. The motion is
// picked from moving tiles in groups.
//
// `track` and `duration` (the round, in ms); `pieces`, `own` (areas) and `blends` come
// from the editor. Events (bubbling): `track` { track, merge, done } with the whole new
// track (`done` false while a slider moves: show it, don't keep it yet), `outline`
// { area } from the area chips, `keep` { name, area } for a drawn area.

import { CdElement } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { LIMITS, motionOf, spanOf, withMotion, withSpan } from '../../lib/animations.js';
import { clamp, num } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { blendWord } from '../../lib/effect-words.js';
import { motions } from './data.js';
import { groupName, motionName } from './words.js';
import './areas.js';
import './tiles.js';
import './pattern-fields.js';
import './shape-fields.js';
import '../../kit/swatches.js';
import '../../kit/slider.js';
import '../../kit/segmented.js';
import '../../kit/select.js';
import '../../kit/number.js';
import '../../kit/popover.js';

const t = messages('lighting.animation.inspector', {
  motion: 'Motion',
  pickMotion: 'Motion: {name}. Choose another',
  colours: 'Colours',
  fit: 'Fit',
  fitDevice: 'Each device',
  fitArea: 'Over the area',
  fitCanvas: 'Whole desk',
  fitHelp: 'Each device shows the whole picture, or the picture is stretched over the area, or one picture lies over your whole desk.',
  angle: 'Way',
  size: 'Size',
  softness: 'Edge',
  origin: 'Middle',
  originAt: 'Middle: {x} % across, {y} % down',
  runs: 'Runs',
  start: 'From',
  length: 'Length',
  fadeIn: 'Fade in',
  fadeOut: 'Fade out',
  opacity: 'Strength',
  blend: 'Mix',
  times: 'Time',
  look: 'Look',
});

/** The blend modes when the service names none. */
const BLENDS = ['normal', 'add', 'multiply', 'screen', 'lighten', 'darken'];

/** Milliseconds as seconds for a number field. @param {number} ms */
const s = (ms) => Math.round(ms) / 1000;

/**
 * The fields for a new area. A track that showed everything and gets an area has its
 * picture fitted to the area (a ring on WASD rings round WASD, not round the middle of
 * the keyboard); back to everything, it fits each device again.
 * @param {any} tr @param {any[] | undefined} area
 */
export function areaFields(tr, area) {
  const all = !Array.isArray(area) || !area.length;
  const was = !Array.isArray(tr?.area) || !tr.area.length;
  if (all) return { area: null, ...(tr?.fit === 'area' ? { fit: null } : {}) };
  return { area, ...(was && !tr?.fit ? { fit: 'area' } : {}) };
}

export class CdAnimInspector extends CdElement {
  static properties = {
    track: { attribute: false },
    duration: { type: Number },
    pieces: { attribute: false },
    own: { attribute: false },
    blends: { attribute: false },
    keyframe: { type: Number },
    clock: { type: Number },
  };

  constructor() {
    super();
    /** @type {any} */
    this.track = null;
    this.duration = 1200;
    /** @type {import('../../lib/anim-cells.js').Piece[]} */
    this.pieces = [];
    /** @type {{ id: string, name: string, area: any[] }[]} */
    this.own = [];
    /** @type {string[] | null} */
    this.blends = null;
    /** A shape track's chosen keyframe and the clock, in ms (shape-fields.js). */
    this.keyframe = 0;
    this.clock = 0;
  }

  /** @param {any} track @param {string} merge @param {boolean} [done] */
  send(track, merge, done = true) {
    this.dispatchEvent(new CustomEvent('track', { bubbles: true, detail: { track, merge, done } }));
  }

  /** Changes some fields (null: back to the default). @param {Record<string, any>} fields @param {string} merge @param {boolean} [done] */
  set(fields, merge, done = true) {
    const next = { ...this.track };
    for (const [k, v] of Object.entries(fields)) { if (v === null || v === undefined) delete next[k]; else next[k] = v; }
    this.send(next, merge, done);
  }

  /** A slider's or number's field: `input` shows, `change` keeps. @param {string} key @param {(v: number) => any} [to] */
  live(key, to = (v) => v) {
    return {
      input: (/** @type {any} */ e) => this.set({ [key]: to(num(e.target.value)) }, key, false),
      change: (/** @type {any} */ e) => this.set({ [key]: to(num(e.target.value)) }, key, true),
    };
  }

  /** @param {import('../../lib/animations.js').Motion} m */
  pickMotion(m) {
    this.send(withMotion(this.track, m), 'motion');
    /** @type {any} */ (this.querySelector('.anim-motion-pop'))?.hide?.();
  }

  motionTiles() {
    const all = motions.value;
    const groups = [...new Set(all.map((m) => m.group))];
    const look = (/** @type {any} */ m) => {
      const { area: _a, start_ms: _s, length_ms: _l, fade_in_ms: _fi, fade_out_ms: _fo, hidden: _h, ...rest } = withMotion(this.track, m);
      return { duration_ms: Math.round(clamp(m.seconds || 1, 0.4, 4) * 1000), tracks: [rest] };
    };
    return html`<div class="anim-motions">
      ${groups.map((g) => html`<section class="anim-motion-group">
        <h3 class="anim-motion-head">${groupName(g)}</h3>
        <div class="anim-motion-grid">
          ${all.filter((m) => m.group === g).map((m) => html`<button type="button" class=${`anim-motion${m.id === this.track?.motion ? ' is-on' : ''}`}
            aria-pressed=${String(m.id === this.track?.motion)} data-motion=${m.id} @click=${() => this.pickMotion(m)}>
            <cd-anim-tile .animation=${look(m)}></cd-anim-tile><span>${motionName(m.id)}</span></button>`)}
        </div>
      </section>`)}
    </div>`;
  }

  render() {
    const tr = this.track;
    if (!tr) return nothing;
    const m = motionOf(motions.value, tr.motion);
    const uses = new Set(m.uses);
    const d = this.duration;
    const [from, to] = spanOf(tr, d);
    const span = to - from;
    const blends = this.blends?.length ? this.blends : BLENDS;
    const colours = Array.isArray(tr.colors) && tr.colors.length ? tr.colors : ['#ffffff'];
    const origin = Array.isArray(tr.origin) ? tr.origin : [0.5, 0.5];
    const runs = this.live('runs', (v) => (v === 1 ? null : clamp(v, LIMITS.runs[0], LIMITS.runs[1])));
    const angle = this.live('angle', (v) => (v % 360 === 0 ? null : Math.round(v) % 360));
    const size = this.live('size', (v) => clamp(v, LIMITS.size[0], LIMITS.size[1]));
    const soft = this.live('softness', (v) => clamp(v, 0, 1));
    const opacity = this.live('opacity', (v) => (v >= 1 ? null : clamp(v, 0, 1)));
    /** @param {'start' | 'length'} which @param {number} sec */
    const time = (which, sec) => {
      const ms = Math.round(sec * 1000);
      const next = which === 'start' ? withSpan(tr, ms, ms + span, d) : withSpan(tr, from, from + ms, d);
      this.send(next, which);
    };
    /** @param {'fade_in_ms' | 'fade_out_ms'} key @param {number} sec */
    const fade = (key, sec) => this.set({ [key]: sec > 0 ? Math.round(clamp(sec * 1000, 0, span)) : null }, key);
    return html`<div class="anim-insp">
      <div class="anim-insp-motion">
        <span class="anim-insp-label">${t('motion')}</span>
        <cd-popover class="anim-motion-pop" label=${t('motion')} placement="bottom-start" .content=${() => this.motionTiles()}>
          <button type="button" class="anim-motion-now" data-role="motion" aria-label=${t('pickMotion', { name: motionName(m.id) })}>
            <cd-anim-tile .animation=${{ duration_ms: Math.round(clamp(m.seconds || 1, 0.4, 4) * 1000), tracks: [{ motion: m.id, colors: colours, ...(tr.angle ? { angle: tr.angle } : {}), ...(tr.pattern ? { pattern: tr.pattern } : {}), ...(tr.shape ? { shape: tr.shape } : {}) }] }}></cd-anim-tile>
            <span>${motionName(m.id)}</span>
          </button>
        </cd-popover>
      </div>
      ${m.id === 'pattern' || m.id === 'shape' ? nothing : html`<cd-swatches label=${t('colours')} min="1" max=${LIMITS.colors} .colours=${colours}
        @change=${(/** @type {any} */ e) => this.set({ colors: e.target.colours }, 'colors')}></cd-swatches>`}
      <div class="anim-insp-area">
        <cd-anim-areas .area=${tr.area} .pieces=${this.pieces} .own=${this.own}
          @change=${(/** @type {any} */ e) => { e.stopPropagation(); if (e.detail) this.set(areaFields(tr, e.detail.area), 'area'); }}></cd-anim-areas>
        <cd-segmented small label=${t('fit')} help=${t('fitHelp')} .value=${tr.fit ?? 'device'}
          .options=${[{ value: 'device', label: t('fitDevice') }, { value: 'area', label: t('fitArea') }, { value: 'canvas', label: t('fitCanvas') }]}
          @change=${(/** @type {any} */ e) => { e.stopPropagation(); this.set({ fit: e.target.value === 'device' ? null : e.target.value }, 'fit'); }}></cd-segmented>
      </div>
      ${m.id === 'pattern' ? html`<cd-pattern-fields .track=${tr}></cd-pattern-fields>` : nothing}
      ${m.id === 'shape' ? html`<cd-shape-fields .track=${tr} .duration=${d} .clock=${this.clock} .keyframe=${this.keyframe}></cd-shape-fields>` : nothing}
      ${uses.size && m.id !== 'shape' ? html`<fieldset class="anim-insp-group"><legend>${t('look')}</legend>
        ${uses.has('angle') && m.id !== 'pattern' ? html`<cd-slider label=${t('angle')} min="0" max="359" step="1" unit="°" .value=${num(tr.angle, 0)}
          @input=${angle.input} @change=${angle.change}></cd-slider>` : nothing}
        ${uses.has('size') ? html`<cd-slider label=${t('size')} percent min=${LIMITS.size[0]} max=${LIMITS.size[1]} step="0.01" .value=${num(tr.size, m.size)}
          @input=${size.input} @change=${size.change}></cd-slider>` : nothing}
        ${uses.has('softness') ? html`<cd-slider label=${t('softness')} percent min="0" max="1" step="0.01" .value=${num(tr.softness, m.softness)}
          @input=${soft.input} @change=${soft.change}></cd-slider>` : nothing}
        ${uses.has('origin') ? html`<cd-anim-origin .value=${origin} @origin=${(/** @type {any} */ e) => this.set({ origin: e.detail.value[0] === 0.5 && e.detail.value[1] === 0.5 ? null : e.detail.value }, 'origin', e.detail.done)}></cd-anim-origin>` : nothing}
      </fieldset>` : nothing}
      <fieldset class="anim-insp-group"><legend>${t('times')}</legend>
        <div class="anim-insp-pair">
          <cd-number label=${t('start')} unit="s" min="0" max=${s(d - 10)} step="0.05" decimals="2" .value=${s(from)} @change=${(/** @type {any} */ e) => time('start', num(e.target.value))}></cd-number>
          <cd-number label=${t('length')} unit="s" min="0.01" max=${s(d - from)} step="0.05" decimals="2" .value=${s(span)} @change=${(/** @type {any} */ e) => time('length', num(e.target.value))}></cd-number>
        </div>
        <cd-slider label=${t('runs')} log min=${LIMITS.runs[0]} max=${LIMITS.runs[1]} step="0.1" unit="×" .value=${num(tr.runs, 1)} @input=${runs.input} @change=${runs.change}></cd-slider>
        <div class="anim-insp-pair">
          <cd-number label=${t('fadeIn')} unit="s" min="0" max=${s(span)} step="0.05" decimals="2" .value=${s(num(tr.fade_in_ms, 0))} @change=${(/** @type {any} */ e) => fade('fade_in_ms', num(e.target.value))}></cd-number>
          <cd-number label=${t('fadeOut')} unit="s" min="0" max=${s(span)} step="0.05" decimals="2" .value=${s(num(tr.fade_out_ms, 0))} @change=${(/** @type {any} */ e) => fade('fade_out_ms', num(e.target.value))}></cd-number>
        </div>
      </fieldset>
      <cd-slider label=${t('opacity')} percent min="0" max="1" step="0.01" .value=${num(tr.opacity, 1)} @input=${opacity.input} @change=${opacity.change}></cd-slider>
      <cd-select small class="anim-insp-blend" label=${t('blend')} .value=${tr.blend ?? 'normal'} .options=${blends.map((b) => ({ value: b, label: blendWord(b) }))}
        @change=${(/** @type {any} */ e) => { e.stopPropagation(); this.set({ blend: e.target.value === 'normal' ? null : e.target.value }, 'blend'); }}></cd-select>
    </div>`;
  }
}
customElements.define('cd-anim-inspector', CdAnimInspector);

/**
 * <cd-anim-origin>: where a motion's middle is, on a small square; dragged, clicked or
 * moved with the arrow keys (Shift: further). `origin` { value: [x, y], done }.
 */
export class CdAnimOrigin extends CdElement {
  static properties = { value: { attribute: false } };

  constructor() {
    super();
    /** @type {[number, number]} */
    this.value = [0.5, 0.5];
    this.dragging = false;
  }

  /** @param {number} x @param {number} y @param {boolean} done */
  put(x, y, done) {
    const v = /** @type {[number, number]} */ ([Math.round(clamp(x, 0, 1) * 100) / 100, Math.round(clamp(y, 0, 1) * 100) / 100]);
    this.value = v;
    this.dispatchEvent(new CustomEvent('origin', { bubbles: true, detail: { value: v, done } }));
  }

  /** @param {PointerEvent} e @param {boolean} done */
  at(e, done) {
    const r = /** @type {HTMLElement} */ (e.currentTarget).getBoundingClientRect();
    this.put((e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height, done);
  }

  /** @param {KeyboardEvent} e */
  key(e) {
    const by = e.shiftKey ? 0.1 : 0.02;
    const ways = /** @type {Record<string, [number, number]>} */ ({ ArrowLeft: [-by, 0], ArrowRight: [by, 0], ArrowUp: [0, -by], ArrowDown: [0, by] });
    if (ways[e.key]) { e.preventDefault(); this.put(this.value[0] + ways[e.key][0], this.value[1] + ways[e.key][1], true); }
    if (e.key === 'Home') { e.preventDefault(); this.put(0.5, 0.5, true); }
  }

  render() {
    const [x, y] = this.value;
    return html`<span class="anim-insp-label">${t('origin')}</span>
      <div class="anim-origin" tabindex="0" role="group" aria-label=${t('originAt', { x: Math.round(x * 100), y: Math.round(y * 100) })}
        @pointerdown=${(/** @type {PointerEvent} */ e) => { /** @type {HTMLElement} */ (e.currentTarget).setPointerCapture(e.pointerId); this.dragging = true; this.at(e, false); }}
        @pointermove=${(/** @type {PointerEvent} */ e) => { if (this.dragging) this.at(e, false); }}
        @pointerup=${(/** @type {PointerEvent} */ e) => { if (this.dragging) { this.dragging = false; this.at(e, true); } }}
        @pointercancel=${() => { this.dragging = false; }}
        @keydown=${(/** @type {KeyboardEvent} */ e) => this.key(e)}>
        <span class="anim-origin-dot" .style=${`left:${x * 100}%;top:${y * 100}%`}></span>
      </div>`;
  }
}
customElements.define('cd-anim-origin', CdAnimOrigin);
