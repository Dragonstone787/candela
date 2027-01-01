// @ts-check
// <cd-game-event-page>: what the lights do when one event of a game comes
// (`#/games/<id>/event/<event>`), in the animation editor. The event's reaction in the
// running profile shows as an animation that looks the same (lib/animations.js,
// animationOf); the first change makes it an animation reaction, keeping its devices and
// how long it lasts. Without a reaction the game's own look for the event is the start;
// for a name of a game that lights through a maker's program, Candela's look of it
// (lib/maker-games.js), which shows while the profile has no rule for it.
// Undo and redo; saved by itself, merged into what the profile has then.

import { CdElement } from '../../base/element.js';
import { html } from '../../base/lit.js';
import { api, emit, guardUnsaved, on, reportError, toast } from '../../core.js';
import { enc, isObj } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { editHistory } from '../../lib/edit-history.js';
import { animationEffect, animationOf, cleanAnimation, isAnimation } from '../../lib/animations.js';
import { eventText, lookFor, looksFor, reactionOf, reactionsTo, setLook } from '../../lib/game-library.js';
import { mergeList, saveMerged } from '../../lib/list-change.js';
import { isMakerId, nameReaction, namesOf, resetName, startAnimation } from '../../lib/maker-games.js';
import { loadEditorData, motions } from '../../editors/animation/data.js';
import { activeProfile, readScene } from './scene.js';
import '../../editors/animation/editor.js';
import '../../kit/layout.js';
import '../../kit/button.js';
import '../../kit/menu.js';
import '../../kit/switch.js';

const t = messages('games.effects.event', {
  games: 'Games',
  loading: 'Loading…',
  undo: 'Undo',
  redo: 'Redo',
  on: 'On',
  try: 'Try',
  tryLabel: 'Try it on your lights',
  more: 'More for {name}',
  reset: 'Back to the game’s look',
  resetDone: 'Back to the game’s look',
  saveFailed: 'Couldn’t save the lights for {name}',
  unsaved: 'the changes to {name}',
  game: 'The game’s own look',
  resetMaker: 'Back to Candela’s look',
});

/** A reaction's key among the profile's: its event. @param {any} r */
const byEvent = (r) => (typeof r?.event === 'string' ? r.event : JSON.stringify(r));

export class CdGameEventPage extends CdElement {
  static properties = {
    route: { attribute: false },
    _gameName: { state: true },
    _ev: { state: true },
    _reactions: { state: true },
    _profile: { state: true },
    _ready: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} [game id, 'event', event name] */
    this.route = [];
    this._gameName = '';
    /** @type {{ name: string, description?: string, state?: string }} */
    this._ev = { name: '' };
    /** @type {any[]} */
    this._reactions = [];
    this._profile = '';
    this._ready = false;
    /** The name as a maker's game says it (null: a game of Candela's own). @type {import('../../lib/maker-games.js').MakerName | null} */
    this._name = null;
    /** The reactions as last read or written, to merge the next write into. @type {any[]} */
    this.saved = [];
    this.history = editHistory();
    this.saveTimer = 0;
    this.dirty = false;
  }

  get gameId() { return this.route[0] ?? ''; }

  get eventName() { return this.route[2] ?? ''; }

  connectedCallback() {
    super.connectedCallback();
    loadEditorData();
    this.load();
    const keys = (/** @type {KeyboardEvent} */ e) => this.onKey(e);
    document.addEventListener('keydown', keys);
    on('reactions-changed', (/** @type {any} */ d) => { if (d?.from !== this && !this.dirty) this.load(); }, this.life);
    guardUnsaved(() => (this.dirty ? t('unsaved', { name: this.title_ }) : null), this.life);
    this.life.addEventListener('abort', () => {
      document.removeEventListener('keydown', keys);
      if (this.dirty) this.saveNow();
    });
  }

  async load() {
    try {
      const profile = await activeProfile();
      const [scene, games, view] = await Promise.all([readScene(profile), api.get('/api/games').catch(() => null),
        isMakerId(this.gameId) ? api.get(`/api/games/${enc(this.gameId)}/names`).catch(() => null) : null]);
      this._name = namesOf(view).find((n) => n.event === this.eventName) ?? null;
      const entry = (Array.isArray(games?.games) ? games.games : []).find((/** @type {any} */ g) => g?.id === this.gameId) ?? null;
      this._gameName = String(entry?.name || this.gameId);
      this._ev = (Array.isArray(entry?.events) ? entry.events : []).find((/** @type {any} */ e) => isObj(e) && e.name === this.eventName) ?? { name: this.eventName };
      this._profile = profile;
      this.saved = Array.isArray(scene.reactions) ? scene.reactions : [];
      if (!this.dirty) {
        this._reactions = this.saved;
        this.history.reset(JSON.stringify(this.animation), null);
      }
      this._ready = true;
      document.title = `${this.title_} · ${this._gameName}`;
    } catch (e) { reportError(e, t('loading')); }
  }

  get title_() { return eventText(/** @type {any} */ (this._ev), this.gameId).title; }

  /** The game's own look for the event (as its card switches it on). */
  get gameLook() {
    const n = this._name;
    if (n) return { id: 'maker', label: n.label, effect: animationEffect(startAnimation(n)), hold: n.kind === 'state' };
    return lookFor(this.gameId, this._ev, 'recommended') || lookFor(this.gameId, this._ev, 'intense') || looksFor(this.gameId, this._ev)[0];
  }

  /** The reaction shown: the first one on, else the first. */
  get reaction() {
    const all = reactionsTo(this._reactions, this.eventName);
    return (all.find(({ r }) => r.enabled !== false) || all[0]) ?? null;
  }

  get animation() {
    const r = this.reaction?.r ?? reactionOf(this.gameLook, this.eventName);
    return isAnimation(r.effect) ? animationOf(r.effect) : animationOf(r);
  }

  /**
   * The reactions with the event's look set to `animation` (and on, unless `on` says).
   * @param {any} animation @param {boolean} [on]
   */
  withLook(animation, on = true) {
    const list = [...this._reactions];
    const found = this.reaction;
    const effect = animationEffect(cleanAnimation(animation, motions.value));
    if (found) list[found.i] = { ...found.r, effect, enabled: on };
    else list.push({ ...(this._name ? nameReaction(this._name) : reactionOf(this.gameLook, this.eventName)), effect, enabled: on });
    return list;
  }

  /** @param {any[]} next @param {boolean} [done] */
  change(next, done = true) {
    this._reactions = next;
    if (!done) { this.history.hold(true); return; }
    if (this.history.holding) this.history.hold(false);
    this.history.record(JSON.stringify(this.animation), null);
    this.dirty = true;
    clearTimeout(this.saveTimer);
    this.saveTimer = window.setTimeout(() => this.saveNow(), 600);
    this.requestUpdate();
  }

  async saveNow() {
    clearTimeout(this.saveTimer);
    if (!this.dirty) return;
    this.dirty = false;
    const was = this.saved, next = this._reactions, profile = this._profile;
    try {
      const { next: scene } = await saveMerged({
        read: () => readScene(profile),
        merge: (now) => ({ ...now, reactions: mergeList(was, next, Array.isArray(now.reactions) ? now.reactions : [], byEvent) }),
        write: (body) => api.put(`/api/profiles/${enc(profile)}`, body),
      });
      this.saved = Array.isArray(scene.reactions) ? scene.reactions : [];
      emit('reactions-changed', { from: this, profile });
    } catch (e) {
      this.dirty = true;
      reportError(e, t('saveFailed', { name: this.title_ }));
    }
  }

  /** @param {{ state: string } | null} step */
  restore(step) {
    if (!step) return;
    this._reactions = this.withLook(JSON.parse(step.state), this.reaction?.r.enabled !== false);
    this.dirty = true;
    clearTimeout(this.saveTimer);
    this.saveTimer = window.setTimeout(() => this.saveNow(), 600);
  }

  /** @param {KeyboardEvent} e */
  onKey(e) {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    const target = e.composedPath()[0];
    if (target instanceof HTMLElement && (target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName))) return;
    if (document.querySelector('cd-dialog[open]')) return;
    const k = e.key.toLowerCase();
    if (k === 'z' && !e.shiftKey) { e.preventDefault(); this.restore(this.history.undo()); } else if (k === 'y' || (k === 'z' && e.shiftKey)) { e.preventDefault(); this.restore(this.history.redo()); }
  }

  async tryIt() {
    try { await api.post('/api/lighting/animations/try', { animation: cleanAnimation(this.animation, motions.value) }); } catch (e) { reportError(e, t('tryLabel')); }
  }

  reset() {
    if (this._name) {
      // No rule at all: Candela's look shows again.
      this.change(resetName({ reactions: this._reactions }, this._name).reactions);
      toast(t('resetMaker'));
      return;
    }
    const look = this.gameLook;
    if (!look) return;
    this.change(setLook(this._reactions, this.eventName, look));
    toast(t('resetDone'));
  }

  render() {
    const crumbs = [{ label: t('games'), href: '#/games' }, { label: this._gameName || this.gameId, href: `#/games/${enc(this.gameId)}` }];
    if (!this._ready) return html`<cd-page heading=${t('loading')} .crumbs=${crumbs}><p class="help">${t('loading')}</p></cd-page>`;
    const name = this.title_;
    // A maker's name without a rule shows Candela's look: on.
    const on = this.reaction ? this.reaction.r.enabled !== false : !!this._name;
    const actions = html`
      <cd-button ghost icon-only icon="undo" label=${t('undo')} data-role="undo" ?disabled=${!this.history.canUndo} @click=${() => this.restore(this.history.undo())}></cd-button>
      <cd-button ghost icon-only icon="redo" label=${t('redo')} data-role="redo" ?disabled=${!this.history.canRedo} @click=${() => this.restore(this.history.redo())}></cd-button>
      <cd-switch .checked=${on} text=${t('on')} data-role="enabled" @change=${(/** @type {any} */ e) => this.change(this.withLook(this.animation, e.currentTarget.checked))}></cd-switch>
      <cd-button icon="bolt" label=${t('try')} full-label=${t('tryLabel')} data-role="try" @click=${() => this.tryIt()}></cd-button>
      <cd-menu placement="bottom-end" label=${t('more', { name })} .items=${[
        this._name ? { label: t('resetMaker'), icon: 'reset', disabled: !this.reaction, run: () => this.reset() }
          : { label: t('reset'), icon: 'reset', disabled: !this.gameLook, run: () => this.reset() },
      ]}><cd-button ghost icon-only icon="more" label=${t('more', { name })}></cd-button></cd-menu>`;
    return html`<cd-page heading=${name} .crumbs=${crumbs} .actions=${actions}>
      <cd-animation-editor .animation=${this.animation} label=${name}
        @edit=${(/** @type {any} */ e) => { e.stopPropagation(); this.change(this.withLook(e.detail.value, true), e.detail.done); }}></cd-animation-editor>
    </cd-page>`;
  }
}
customElements.define('cd-game-event-page', CdGameEventPage);
