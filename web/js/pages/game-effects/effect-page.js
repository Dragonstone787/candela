// @ts-check
// <cd-game-effect-page>: one effect of a game's values (`#/games/<id>/effect/<effect id>`).
// When: the value it follows (its value now, how much it changed, or how often an event
// came), the level bar with its borders, the value now and a test value; Blend, As a bar,
// Only while and Beneath; then the picked level (from, strength, once or as long as) and
// the animation editor for its look. Undo and redo (Ctrl+Z, Ctrl+Y) for all of it; it
// saves by itself a moment after a change, and once more on leaving. "On my lights"
// plays it on the user's lights at the test value until switched off or left.

import { CdElement } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { api, emit, guardUnsaved, on, reportError, toast } from '../../core.js';
import { clamp, enc, isObj, num } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { editHistory } from '../../lib/edit-history.js';
import { newAnimation } from '../../lib/animations.js';
import {
  addLevel, barRange, isShare, levelAt, MOST_LEVELS, MOST_ONLY, newEffectId, onStep, rangeOf, removeLevel, splitLevel, stepOf, valueNow, wholesOf, withBorder, withEffect,
} from '../../lib/game-effects.js';
import { loadCatalog } from '../game-settings.js';
import { askName } from '../../editors/ask-name.js';
import { confirmDialog } from '../../kit/dialog.js';
import { loadEditorData, motions } from '../../editors/animation/data.js';
import { choosePreset } from '../../editors/animation/presets.js';
import { activeProfile, readScene, saveEffects, sceneEffects, tryEffect } from './scene.js';
import { exportPack } from '../../editors/pack.js';
import { isMakerId } from '../../lib/maker-games.js';
import { eventName, levelColours, levelName, signalName, valueText } from './words.js';
import './level-bar.js';
import '../../editors/animation/editor.js';
import '../../kit/layout.js';
import '../../kit/button.js';
import '../../kit/menu.js';
import '../../kit/number.js';
import '../../kit/segmented.js';
import '../../kit/select.js';
import '../../kit/slider.js';
import '../../kit/switch.js';
import '../../kit/help.js';

const t = messages('games.effects.page', {
  games: 'Games',
  loading: 'Loading…',
  missing: 'This effect isn’t in {profile}.',
  back: 'Back to {game}',
  when: 'When',
  value: 'Value',
  change: 'Change',
  often: 'How often',
  what: 'What it follows',
  of: 'Share of',
  ofNothing: 'As it is',
  ofWhat: '% of {name}',
  up: 'Up',
  down: 'Down',
  any: 'Any way',
  within: 'Within',
  each: 'Each time',
  counted: 'Counted',
  blend: 'Blend',
  blendHelp: 'Between two borders the two looks are mixed by where the value is.',
  asBar: 'As a bar',
  barHelp: 'Only the lights up to the value show, each in the level of the value it stands for.',
  only: 'Only while…',
  beneath: 'Under the game’s own lighting',
  addLevel: 'Level',
  addLevelLabel: 'Add a level',
  margin: 'Margin',
  marginHelp: 'How far the value must go back over a border before the level changes back.',
  test: 'Test value',
  barFrom: 'Bar from',
  barTo: 'to',
  barWay: 'Way',
  whole: 'All in the level now',
  match: 'Match',
  all: 'All of them',
  anyRule: 'Any of them',
  rule: 'Value',
  above: 'At or above',
  below: 'At or below',
  addRule: 'Rule',
  removeRule: 'Remove this rule',
  level: 'Level {n}',
  from: 'From',
  strength: 'Strength',
  play: 'Plays',
  while: 'As long as',
  once: 'Once',
  entered: 'Coming',
  either: 'Either way',
  rising: 'From below',
  falling: 'From above',
  split: 'Split',
  copy: 'Copy',
  paste: 'Paste',
  remove: 'Remove',
  nothing: 'Nothing shows in this level.',
  addLook: 'Add a look',
  presets: 'Presets',
  undo: 'Undo',
  redo: 'Redo',
  onLights: 'On my lights',
  onLightsHelp: 'Plays the effect on your lights at the test value.',
  more: 'More for {name}',
  rename: 'Rename',
  duplicate: 'Duplicate',
  export: 'Export…',
  delete: 'Delete',
  deleteHeading: 'Delete {name}?',
  deleteText: 'It goes from the profile {profile}.',
  saveFailed: 'Couldn’t save {name}',
  unsaved: 'the changes to {name}',
  copied: 'Look copied',
  enabled: 'On',
});

/** What was copied from a level, to paste into another. @type {any} */
let copied = null;

/** Levels moved from one range to another, each border at the same share of the way. @param {any[]} levels @param {[number, number]} a @param {[number, number]} b */
function rescale(levels, a, b) {
  if (a[0] === b[0] && a[1] === b[1]) return levels;
  const step = stepOf(b);
  return levels.map((l) => ({ ...l, from: onStep(b[0] + ((num(l.from) - a[0]) / Math.max(1e-9, a[1] - a[0])) * (b[1] - b[0]), step) }))
    .map((l, i, all) => (i > 0 && l.from <= all[i - 1].from ? { ...l, from: onStep(all[i - 1].from + step, step) } : l));
}

export class CdGameEffectPage extends CdElement {
  static properties = {
    route: { attribute: false },
    _game: { state: true },
    _effect: { state: true },
    _profile: { state: true },
    _missing: { state: true },
    _level: { state: true },
    _test: { state: true },
    _trying: { state: true },
    _values: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} [game id, 'effect', effect id] */
    this.route = [];
    /** The game: its name, signals and events (names in full). @type {{ id: string, name: string, signals: any[], events: any[] } | null} */
    this._game = null;
    /** @type {any} */
    this._effect = null;
    this._profile = '';
    this._missing = false;
    this._level = 0;
    /** @type {number | null} */
    this._test = null;
    this._trying = false;
    /** @type {Record<string, number> | null} */
    this._values = null;
    /** The scene's effects as last read or written, to merge the next write into. @type {any[]} */
    this.savedAll = [];
    this.history = editHistory();
    this.saveTimer = 0;
    this.tryTimer = 0;
    /** Whether a change waits to be saved. */
    this.dirty = false;
  }

  get gameId() { return this.route[0] ?? ''; }

  get effectId() { return this.route[2] ?? ''; }

  connectedCallback() {
    super.connectedCallback();
    loadEditorData();
    this.load();
    const tick = window.setInterval(() => this.readValues(), 2000);
    const keys = (/** @type {KeyboardEvent} */ e) => this.onKey(e);
    document.addEventListener('keydown', keys);
    on('effects-changed', (/** @type {any} */ d) => { if (d?.from !== this && !this.dirty) this.load(); }, this.life);
    guardUnsaved(() => (this.dirty && this._effect ? t('unsaved', { name: this._effect.name }) : null), this.life);
    this.life.addEventListener('abort', () => {
      clearInterval(tick);
      document.removeEventListener('keydown', keys);
      clearInterval(this.tryTimer);
      if (this._trying) tryEffect(null).catch(() => {});
      if (this.dirty) this.saveNow();
    });
  }

  async load() {
    try {
      const [profile, catalog] = await Promise.all([activeProfile(), loadCatalog().catch(() => [])]);
      const [scene, games] = await Promise.all([readScene(profile), api.get('/api/games').catch(() => null)]);
      const entry = (Array.isArray(games?.games) ? games.games : []).find((/** @type {any} */ g) => g?.id === this.gameId) ?? null;
      const cat = catalog.find((/** @type {any} */ g) => g?.id === this.gameId) ?? null;
      this._game = {
        id: this.gameId, name: String(entry?.name || cat?.name || this.gameId),
        signals: Array.isArray(entry?.signals) ? entry.signals.filter(isObj) : [],
        events: Array.isArray(entry?.events) ? entry.events.filter(isObj) : [],
      };
      this._values = isObj(entry?.values) ? entry.values : null;
      this._profile = profile;
      this.savedAll = sceneEffects(scene);
      const effect = this.savedAll.find((e) => e.id === this.effectId) ?? null;
      this._missing = !effect;
      if (effect && !this.dirty) {
        this._effect = effect;
        this.history.reset(JSON.stringify(effect), this._level);
        if (this._test === null) this._test = this.startTest(effect);
      }
      document.title = `${effect?.name ?? ''} · ${this._game.name}`;
    } catch (e) {
      reportError(e, t('loading'));
    }
  }

  /** The values now, every two seconds (the effect being edited stays as it is). */
  async readValues() {
    if (document.hidden) return;
    const games = await api.get('/api/games').catch(() => null);
    const entry = (Array.isArray(games?.games) ? games.games : []).find((/** @type {any} */ g) => g?.id === this.gameId);
    this._values = isObj(entry?.values) ? entry.values : null;
  }

  /** @param {any} e */
  startTest(e) {
    const now = this.liveValue(e);
    if (now !== null) return now;
    const l = e.levels?.find((/** @type {any} */ x) => x.animation) ?? e.levels?.[0];
    return num(l?.from, 0);
  }

  /** The value now as the effect sees it (null: none). @param {any} [e] */
  liveValue(e = this._effect) {
    return valueNow(e, this._values);
  }

  get signals() { return this._game?.signals ?? []; }

  get range() { return barRange(this._effect, this.signals); }

  get signal() { return this.signals.find((s) => s.name === this._effect?.when?.signal) ?? null; }

  /** How a value shows in its fields: a share from 0 to 1 in percent. */
  get scale() { return this._effect?.when?.type !== 'event' && !this._effect?.when?.of && isShare(this.signal) ? 100 : 1; }

  /** The unit of the fields. */
  get unit() { return this.scale === 100 || this._effect?.when?.of ? '%' : this._effect?.when?.type === 'event' ? '' : this.signal?.unit ?? ''; }

  /** @param {number} v */
  fmt(v) { return valueText(v, this.signal, this._effect?.when); }

  /* ─── Changes, undo, saving ─── */

  /**
   * The effect changed: shown at once; kept (undo, save) once `done`.
   * @param {any} next @param {boolean} [done]
   */
  change(next, done = true) {
    this._effect = next;
    if (!done) { this.history.hold(true); return; }
    if (this.history.holding) this.history.hold(false);
    this.history.record(JSON.stringify(next), this._level);
    this.dirty = true;
    clearTimeout(this.saveTimer);
    this.saveTimer = window.setTimeout(() => this.saveNow(), 600);
    if (this._trying) this.tryNow();
    this.requestUpdate();
  }

  /** @param {Record<string, any>} fields */
  set(fields) { this.change({ ...this._effect, ...fields }); }

  /** @param {Record<string, any>} fields */
  setWhen(fields) {
    const was = this.range;
    const next = { ...this._effect, when: { ...this._effect.when, ...fields } };
    const now = barRange(next, this.signals);
    next.levels = rescale(next.levels, was, now);
    if (next.when.type !== 'value') { delete next.blend; delete next.bar; delete next.margin; } else if (was[0] !== now[0] || was[1] !== now[1]) {
      // The bar and the margin keep their share of the new range.
      const k = (now[1] - now[0]) / Math.max(1e-9, was[1] - was[0]), step = stepOf(now);
      const to = (/** @type {number} */ v) => onStep(now[0] + (v - was[0]) * k, step);
      if (next.bar) next.bar = { ...next.bar, from: to(num(next.bar.from, was[0])), to: to(num(next.bar.to, was[1])) };
      if (num(next.margin, 0) > 0) next.margin = onStep(num(next.margin) * k, step);
    }
    this._test = clamp(this._test ?? now[0], now[0], now[1]);
    this.change(next);
  }

  /** @param {number} i @param {Record<string, any>} fields */
  setLevel(i, fields) {
    const levels = this._effect.levels.map((/** @type {any} */ l, /** @type {number} */ k) => {
      if (k !== i) return l;
      const n = { ...l };
      for (const [key, v] of Object.entries(fields)) { if (v === null || v === undefined) delete n[key]; else n[key] = v; }
      return n;
    });
    this.change({ ...this._effect, levels });
  }

  async saveNow() {
    clearTimeout(this.saveTimer);
    if (!this._effect || !this.dirty) return;
    const effect = this._effect;
    this.dirty = false;
    const was = this.savedAll;
    try {
      const scene = await saveEffects(this._profile, was, withEffect(was, effect.id, effect), this);
      this.savedAll = sceneEffects(scene);
      emit('reactions-changed', { from: this, profile: this._profile });
    } catch (e) {
      this.dirty = true;
      reportError(e, t('saveFailed', { name: effect.name }));
    }
  }

  undo() {
    const step = this.history.undo();
    if (step) this.restore(step);
  }

  redo() {
    const step = this.history.redo();
    if (step) this.restore(step);
  }

  /** @param {{ state: string, extra: number }} step */
  restore(step) {
    this._effect = JSON.parse(step.state);
    this._level = clamp(step.extra ?? this._level, 0, this._effect.levels.length - 1);
    this.dirty = true;
    clearTimeout(this.saveTimer);
    this.saveTimer = window.setTimeout(() => this.saveNow(), 600);
    if (this._trying) this.tryNow();
  }

  /** @param {KeyboardEvent} e */
  onKey(e) {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    const target = /** @type {HTMLElement | null} */ (e.composedPath()[0] instanceof HTMLElement ? e.composedPath()[0] : null);
    if (target && (target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName))) return;
    if (document.querySelector('cd-dialog[open]')) return;
    const k = e.key.toLowerCase();
    if (k === 'z' && !e.shiftKey) { e.preventDefault(); this.undo(); } else if (k === 'y' || (k === 'z' && e.shiftKey)) { e.preventDefault(); this.redo(); }
  }

  /* ─── On my lights ─── */

  tryNow() {
    if (!this._effect) return;
    tryEffect(this._effect, this._test ?? this.range[0]).catch(() => {});
  }

  /** @param {boolean} on */
  setTrying(on) {
    this._trying = on;
    clearInterval(this.tryTimer);
    if (on) {
      this.tryNow();
      // The service ends a trial ten seconds after the last call: asked again before.
      this.tryTimer = window.setInterval(() => this.tryNow(), 4000);
    } else tryEffect(null).catch(() => {});
  }

  /* ─── Actions ─── */

  async rename() {
    const name = await askName({ title: t('rename'), value: this._effect.name });
    if (name) this.set({ name });
  }

  async duplicate() {
    await this.saveNow();
    const copy = { ...structuredClone(this._effect), id: newEffectId(this.savedAll), name: `${this._effect.name} 2` };
    const at = this.savedAll.findIndex((e) => e.id === this._effect.id);
    const next = [...this.savedAll];
    next.splice(at + 1, 0, copy);
    try {
      await saveEffects(this._profile, this.savedAll, next, this);
      location.hash = `#/games/${enc(this.gameId)}/effect/${enc(copy.id)}`;
    } catch (e) { reportError(e, t('saveFailed', { name: copy.name })); }
  }

  /** A pack of this effect alone, as saved (a change still waiting is saved first). */
  async exportIt() {
    const e = this._effect;
    if (!e || !this._game) return;
    if (this.dirty) await this.saveNow();
    exportPack({ game: { id: this._game.id, name: this._game.name }, effect: { id: e.id, name: e.name } });
  }

  async deleteEffect() {
    const e = this._effect;
    if (!(await confirmDialog({ heading: t('deleteHeading', { name: e.name }), message: t('deleteText', { profile: this._profile }) }))) return;
    clearTimeout(this.saveTimer);
    this.dirty = false;
    try {
      await saveEffects(this._profile, this.savedAll, withEffect(this.savedAll, e.id, null), this);
      location.hash = `#/games/${enc(this.gameId)}`;
    } catch (err) { reportError(err, t('saveFailed', { name: e.name })); }
  }

  /** @param {number} i */
  pick(i) {
    this._level = i;
    // The test value goes into the level picked, so that "On my lights" shows it.
    const levels = this._effect.levels;
    const [lo, hi] = this.range;
    const from = num(levels[i].from), to = i < levels.length - 1 ? num(levels[i + 1].from) : hi;
    if (this._test === null || levelAt(levels, this._test) !== i) this._test = onStep(clamp((from + Math.min(to, hi)) / 2, lo, hi), stepOf(this.range));
    if (this._trying) this.tryNow();
  }

  async presetInto() {
    const got = await choosePreset();
    if (got) this.setLevel(this._level, { animation: got.animation });
  }

  /* ─── Drawing ─── */

  whenRow() {
    const e = this._effect, w = e.when, g = /** @type {NonNullable<typeof this._game>} */ (this._game);
    const values = g.signals.map((s) => ({ value: s.name, label: signalName(s) }));
    const events = g.events.map((ev) => ({ value: ev.name, label: eventName(ev, g.id) }));
    const value = w.type === 'value';
    const wholes = value ? wholesOf(this.signal, g.signals, w.of) : [];
    const chip = (/** @type {string} */ label, /** @type {boolean} */ on, /** @type {() => void} */ run, /** @type {string} */ title, /** @type {string} */ role) => html`<button type="button"
      class=${`anim-chip${on ? ' is-on' : ''}`} aria-pressed=${String(on)} title=${title} data-role=${role} @click=${run}>${label}</button>`;
    return html`<div class="gfe-when-row">
      <span class="gfe-label">${t('when')}</span>
      <cd-select small hide-label label=${t('what')} class="gfe-what" .value=${w.type === 'event' ? w.event : w.signal}
        .options=${w.type === 'event' ? events : values}
        @change=${(/** @type {any} */ ev) => this.setWhen(w.type === 'event' ? { event: ev.currentTarget.value } : { signal: ev.currentTarget.value, of: undefined })}></cd-select>
      <cd-segmented small label=${t('when')} hide-label .value=${w.type}
        .options=${[{ value: 'value', label: t('value'), disabled: !values.length }, { value: 'change', label: t('change'), disabled: !values.length }, { value: 'event', label: t('often'), disabled: !events.length }]}
        @change=${(/** @type {any} */ ev) => this.setType(ev.currentTarget.value)}></cd-segmented>
      ${wholes.length ? html`<cd-select small hide-label class="gfe-of" label=${t('of')} .value=${w.of ?? ''} data-role="of"
          .options=${[{ value: '', label: t('ofNothing') }, ...wholes.map((s) => ({ value: s.name, label: t('ofWhat', { name: signalName(s) }) }))]}
          @change=${(/** @type {any} */ ev) => this.setWhen({ of: ev.currentTarget.value || undefined })}></cd-select>` : nothing}
      ${w.type === 'change' ? html`<cd-segmented small label=${t('change')} hide-label .value=${w.way ?? 'any'}
          .options=${[{ value: 'up', label: t('up') }, { value: 'down', label: t('down') }, { value: 'any', label: t('any') }]}
          @change=${(/** @type {any} */ ev) => this.setWhen({ way: ev.currentTarget.value })}></cd-segmented>
        <cd-number size="s" layout="row" label=${t('within')} unit="s" min="0.1" max="600" step="0.1" .value=${num(w.within_ms, 1000) / 1000}
          @change=${(/** @type {any} */ ev) => this.setWhen({ within_ms: Math.round(num(ev.currentTarget.value, 1) * 1000) })}></cd-number>` : nothing}
      ${w.type === 'event' ? html`<cd-segmented small label=${t('often')} hide-label .value=${w.count_ms ? 'count' : 'each'}
          .options=${[{ value: 'each', label: t('each') }, { value: 'count', label: t('counted') }]}
          @change=${(/** @type {any} */ ev) => this.setEventCount(ev.currentTarget.value === 'count')}></cd-segmented>
        ${w.count_ms ? html`<cd-number size="s" layout="row" label=${t('within')} unit="s" min="0.5" max="600" step="0.5" .value=${w.count_ms / 1000}
          @change=${(/** @type {any} */ ev) => this.setWhen({ count_ms: Math.round(num(ev.currentTarget.value, 10) * 1000) })}></cd-number>` : nothing}` : nothing}
      <span class="gfe-gap"></span>
      ${value ? chip(t('blend'), !!e.blend, () => this.set({ blend: !e.blend || undefined }), t('blendHelp'), 'blend') : nothing}
      ${value ? chip(t('asBar'), !!e.bar, () => this.set({ bar: e.bar ? undefined : { from: this.range[0], to: this.range[1] } }), t('barHelp'), 'bar') : nothing}
      ${chip(t('only'), !!e.only, () => this.set({ only: e.only ? undefined : { match: 'all', rules: [{ signal: g.signals[0]?.name ?? '', above: rangeOf(g.signals[0])[0] }] } }), t('only'), 'only')}
    </div>`;
  }

  /** @param {string} type */
  setType(type) {
    const g = /** @type {NonNullable<typeof this._game>} */ (this._game);
    const w = this._effect.when;
    const signal = w.signal || g.signals[0]?.name || '';
    if (type === 'event') this.setWhenWhole({ type, event: g.events[0]?.name ?? '' });
    else if (type === 'change') this.setWhenWhole({ type, signal, way: 'any', within_ms: 1000 });
    else this.setWhenWhole({ type: 'value', signal });
  }

  /** @param {any} when */
  setWhenWhole(when) {
    const was = this.range;
    const next = { ...this._effect, when };
    next.levels = rescale(next.levels, was, barRange(next, this.signals));
    if (when.type !== 'value') {
      delete next.blend; delete next.bar; delete next.margin;
      next.levels = next.levels.map((/** @type {any} */ l) => { const { play: _p, entered: _e, ...rest } = l; return rest; });
    }
    const r = barRange(next, this.signals);
    this._test = clamp(this._test ?? r[0], r[0], r[1]);
    this.change(next);
  }

  /** @param {boolean} counted */
  setEventCount(counted) {
    const { count_ms: _c, ...w } = this._effect.when;
    this.setWhenWhole(counted ? { ...w, count_ms: 10000 } : w);
  }

  barOptions() {
    const e = this._effect;
    if (!e.bar) return nothing;
    const b = e.bar, sc = this.scale, step = stepOf(this.range) * sc;
    return html`<div class="gfe-opts" data-part="bar-options">
      <cd-number size="s" layout="row" label=${t('barFrom')} unit=${this.unit} step=${step} .value=${num(b.from, 0) * sc} @change=${(/** @type {any} */ ev) => this.set({ bar: { ...b, from: num(ev.currentTarget.value) / sc } })}></cd-number>
      <cd-number size="s" layout="row" label=${t('barTo')} unit=${this.unit} step=${step} .value=${num(b.to, 100) * sc} @change=${(/** @type {any} */ ev) => this.set({ bar: { ...b, to: num(ev.currentTarget.value) / sc } })}></cd-number>
      <cd-number size="s" layout="row" label=${t('barWay')} unit="°" min="0" max="359" step="15" .value=${num(b.angle, 0)} @change=${(/** @type {any} */ ev) => this.set({ bar: { ...b, angle: num(ev.currentTarget.value) || undefined } })}></cd-number>
      <cd-switch .checked=${!!b.whole} text=${t('whole')} @change=${(/** @type {any} */ ev) => this.set({ bar: { ...b, whole: ev.currentTarget.checked || undefined } })}></cd-switch>
    </div>`;
  }

  onlyRules() {
    const e = this._effect, g = /** @type {NonNullable<typeof this._game>} */ (this._game);
    if (!e.only) return nothing;
    const rules = Array.isArray(e.only.rules) ? e.only.rules : [];
    const setRules = (/** @type {any[]} */ next) => this.set({ only: next.length ? { ...e.only, rules: next } : undefined });
    const setRule = (/** @type {number} */ i, /** @type {Record<string, any>} */ f) => setRules(rules.map((r, k) => (k === i ? Object.fromEntries(Object.entries({ ...r, ...f }).filter(([, v]) => v !== null && v !== undefined)) : r)));
    return html`<div class="gfe-only" data-part="only">
      ${rules.length > 1 ? html`<cd-segmented small label=${t('match')} .value=${e.only.match ?? 'all'} .options=${[{ value: 'all', label: t('all') }, { value: 'any', label: t('anyRule') }]}
        @change=${(/** @type {any} */ ev) => this.set({ only: { ...e.only, match: ev.currentTarget.value } })}></cd-segmented>` : nothing}
      ${rules.map((r, i) => {
        const s = g.signals.find((x) => x.name === r.signal);
        const sc = isShare(s) ? 100 : 1, step = stepOf(rangeOf(s)) * sc, unit = sc === 100 ? '%' : s?.unit ?? '';
        const put = (/** @type {any} */ v) => (v === null || v === undefined ? null : num(v) / sc);
        return html`<div class="gfe-rule">
          <cd-select small label=${t('rule')} hide-label .value=${r.signal} .options=${g.signals.map((x) => ({ value: x.name, label: signalName(x) }))}
            @change=${(/** @type {any} */ ev) => setRule(i, { signal: ev.currentTarget.value })}></cd-select>
          <cd-number size="s" layout="row" nullable label=${t('above')} unit=${unit} step=${step} .value=${typeof r.above === 'number' ? r.above * sc : null} @change=${(/** @type {any} */ ev) => setRule(i, { above: put(ev.currentTarget.value) })}></cd-number>
          <cd-number size="s" layout="row" nullable label=${t('below')} unit=${unit} step=${step} .value=${typeof r.below === 'number' ? r.below * sc : null} @change=${(/** @type {any} */ ev) => setRule(i, { below: put(ev.currentTarget.value) })}></cd-number>
          <cd-button small ghost icon-only icon="x" label=${t('removeRule')} @click=${() => setRules(rules.filter((_, k) => k !== i))}></cd-button>
        </div>`;
      })}
      ${rules.length < MOST_ONLY ? html`<cd-button small ghost icon="plus" label=${t('addRule')} @click=${() => setRules([...rules, { signal: g.signals[0]?.name ?? '' }])}></cd-button>` : nothing}
    </div>`;
  }

  levelRow() {
    const e = this._effect, i = clamp(this._level, 0, e.levels.length - 1), l = e.levels[i];
    const range = this.range, sc = this.scale, step = stepOf(range) * sc;
    const value = e.when.type === 'value';
    return html`<div class="gfe-level" data-part="level">
      <span class="gfe-level-name">${t('level', { n: i + 1 })} · ${levelName(l)}</span>
      <cd-number size="s" layout="row" label=${t('from')} unit=${this.unit} step=${step} .value=${onStep(num(l.from) * sc, step)} data-role="level-from"
        @change=${(/** @type {any} */ ev) => this.change({ ...e, levels: withBorder(e.levels, i, num(ev.currentTarget.value) / sc, range) })}></cd-number>
      <cd-slider class="gfe-strength" label=${t('strength')} percent min="0" max="1" step="0.01" .value=${num(l.opacity, 1)}
        @input=${(/** @type {any} */ ev) => { this._effect = { ...e, levels: e.levels.map((/** @type {any} */ x, /** @type {number} */ k) => (k === i ? { ...x, opacity: num(ev.currentTarget.value) } : x)) }; }}
        @change=${(/** @type {any} */ ev) => this.setLevel(i, { opacity: num(ev.currentTarget.value) >= 1 ? null : num(ev.currentTarget.value) })}></cd-slider>
      ${value ? html`<cd-segmented small label=${t('play')} .value=${l.play === 'once' ? 'once' : 'while'}
          .options=${[{ value: 'while', label: t('while') }, { value: 'once', label: t('once') }]}
          @change=${(/** @type {any} */ ev) => this.setLevel(i, ev.currentTarget.value === 'once' ? { play: 'once' } : { play: null, entered: null })}></cd-segmented>
        ${l.play === 'once' ? html`<cd-segmented small label=${t('entered')} .value=${l.entered ?? 'any'}
          .options=${[{ value: 'any', label: t('either') }, { value: 'rising', label: t('rising') }, { value: 'falling', label: t('falling') }]}
          @change=${(/** @type {any} */ ev) => this.setLevel(i, { entered: ev.currentTarget.value === 'any' ? null : ev.currentTarget.value })}></cd-segmented>` : nothing}` : nothing}
      <span class="gfe-gap"></span>
      <cd-button small ghost icon="split" label=${t('split')} ?disabled=${e.levels.length >= MOST_LEVELS} data-role="split"
        @click=${() => { const s = splitLevel(e.levels, i, range); this._level = s.index; this.change({ ...e, levels: s.levels }); }}></cd-button>
      <cd-button small ghost icon="copy" label=${t('copy')} ?disabled=${!l.animation}
        @click=${() => { copied = structuredClone(l.animation); toast(t('copied')); this.requestUpdate(); }}></cd-button>
      <cd-button small ghost icon="paste" label=${t('paste')} ?disabled=${!copied} @click=${() => this.setLevel(i, { animation: structuredClone(copied) })}></cd-button>
      <cd-button small ghost icon="trash" label=${t('remove')} ?disabled=${e.levels.length <= 1} data-role="remove-level"
        @click=${() => { this._level = Math.max(0, i - 1); this.change({ ...e, levels: removeLevel(e.levels, i) }); }}></cd-button>
    </div>`;
  }

  render() {
    if (!this._game || (!this._effect && !this._missing)) return html`<cd-page heading=${t('loading')}><p class="help">${t('loading')}</p></cd-page>`;
    const g = this._game;
    const crumbs = [{ label: t('games'), href: '#/games' }, { label: g.name, href: `#/games/${enc(g.id)}` }];
    if (this._missing || !this._effect) {
      return html`<cd-page heading=${g.name} .crumbs=${crumbs}><p class="help">${t('missing', { profile: this._profile })}</p>
        <p><a class="btn" href=${`#/games/${enc(g.id)}`}>${t('back', { game: g.name })}</a></p></cd-page>`;
    }
    const e = this._effect;
    const i = clamp(this._level, 0, e.levels.length - 1);
    const level = e.levels[i];
    const range = this.range;
    const live = this.liveValue();
    const actions = html`
      <cd-button ghost icon-only icon="undo" label=${t('undo')} data-role="undo" ?disabled=${!this.history.canUndo} @click=${() => this.undo()}></cd-button>
      <cd-button ghost icon-only icon="redo" label=${t('redo')} data-role="redo" ?disabled=${!this.history.canRedo} @click=${() => this.redo()}></cd-button>
      <cd-switch .checked=${e.enabled !== false} text=${t('enabled')} data-role="enabled" @change=${(/** @type {any} */ ev) => this.set({ enabled: ev.currentTarget.checked })}></cd-switch>
      <span class="gfe-head-last"><cd-switch .checked=${this._trying} text=${t('onLights')} title=${t('onLightsHelp')} data-role="on-lights" @change=${(/** @type {any} */ ev) => this.setTrying(ev.currentTarget.checked)}></cd-switch>
      <cd-menu placement="bottom-end" label=${t('more', { name: e.name })} .items=${[
        { label: t('rename'), icon: 'edit', run: () => this.rename() },
        { label: t('duplicate'), icon: 'dup', run: () => this.duplicate() },
        { label: t('export'), icon: 'upload', run: () => this.exportIt() },
        // Only a game that lights something itself (through its maker's program) has lighting to lie under.
        ...(isMakerId(this._game?.id ?? '') || e.under ? [{ separator: /** @type {const} */ (true) }, { label: t('beneath'), checked: !!e.under, run: () => this.set({ under: !e.under || undefined }) }] : []),
        { separator: true },
        { label: t('delete'), icon: 'trash', danger: true, run: () => this.deleteEffect() },
      ]}><cd-button ghost icon-only icon="more" label=${t('more', { name: e.name })}></cd-button></cd-menu></span>`;
    return html`<cd-page heading=${e.name} .crumbs=${crumbs} .actions=${actions}>
      <div class="gfe">
        <section class="gfe-when panel" aria-label=${t('when')}>
          ${this.whenRow()}
          <cd-level-bar .levels=${e.levels} .range=${range} .selected=${i} .live=${live} .test=${this._test}
            .format=${(/** @type {number} */ v) => this.fmt(v)} .names=${(/** @type {any} */ l) => levelName(l)} .colours=${(/** @type {any} */ l) => levelColours(l)}
            @pick=${(/** @type {any} */ ev) => this.pick(ev.detail.index)}
            @border=${(/** @type {any} */ ev) => this.change({ ...e, levels: withBorder(e.levels, ev.detail.index, ev.detail.from, range) }, ev.detail.done)}></cd-level-bar>
          <div class="gfe-bar-foot">
            <cd-button small ghost icon="plus" label=${t('addLevel')} full-label=${t('addLevelLabel')} data-role="add-level" ?disabled=${e.levels.length >= MOST_LEVELS}
              @click=${() => { const a = addLevel(e.levels, range); this._level = a.index; this.change({ ...e, levels: a.levels }); }}></cd-button>
            ${e.when.type === 'value' ? html`<cd-number size="s" layout="row" label=${t('margin')} help=${t('marginHelp')} unit=${this.unit} min="0" step=${stepOf(range) * this.scale} .value=${onStep(num(e.margin, 0) * this.scale, stepOf(range) * this.scale)}
              @change=${(/** @type {any} */ ev) => this.set({ margin: num(ev.currentTarget.value) > 0 ? num(ev.currentTarget.value) / this.scale : undefined })}></cd-number>` : nothing}
            <span class="gfe-gap"></span>
            <cd-slider class="gfe-test" label=${t('test')} ?percent=${this.scale === 100} unit=${this.scale === 100 ? '' : this.unit} min=${range[0]} max=${range[1]} step=${stepOf(range)} .value=${this._test ?? range[0]}
              @input=${(/** @type {any} */ ev) => { this._test = num(ev.currentTarget.value); }}
              @change=${(/** @type {any} */ ev) => { this._test = num(ev.currentTarget.value); const at = levelAt(e.levels, this._test); if (at >= 0) this._level = at; if (this._trying) this.tryNow(); }}></cd-slider>
          </div>
          ${this.barOptions()}
          ${this.onlyRules()}
        </section>
        ${this.levelRow()}
        ${level.animation ? html`<cd-animation-editor .animation=${level.animation} label=${levelName(level)}
            @edit=${(/** @type {any} */ ev) => { ev.stopPropagation(); this.changeLook(i, ev.detail.value, ev.detail.done); }}></cd-animation-editor>`
          : html`<div class="gfe-nothing panel"><p class="help">${t('nothing')}</p>
            <cd-button primary icon="plus" label=${t('addLook')} data-role="add-look" @click=${() => this.setLevel(i, { animation: newAnimation(motions.value, 'breathe') })}></cd-button>
            <cd-button icon="palette" label=${t('presets')} @click=${() => this.presetInto()}></cd-button></div>`}
      </div>
    </cd-page>`;
  }

  /** @param {number} i @param {any} animation @param {boolean} done */
  changeLook(i, animation, done) {
    const levels = this._effect.levels.map((/** @type {any} */ l, /** @type {number} */ k) => (k === i ? { ...l, animation } : l));
    this.change({ ...this._effect, levels }, done);
  }
}
customElements.define('cd-game-effect-page', CdGameEffectPage);
