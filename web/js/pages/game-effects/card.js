// @ts-check
// <cd-game-effects>: the "Own effects" card on a game's page. A row per effect of the
// game in the running profile: a switch, its levels' colours, its name with what it
// follows and the value now, Try (on the user's lights for a few seconds), Edit and a
// menu (duplicate, move, delete with Undo). "New effect" offers starts that fit the
// game's values (lib/game-effect-starts.js) and an empty one; with no effect yet the
// starts show in the card.
//
// `game` ({ id, name }), `signals` and `events` (names in full, `GET /api/games`), and
// `values` (the values now) come from the page.

import { CdElement } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import { emit, on, reportError, store, toast } from '../../core.js';
import { enc } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { effectsOf, levelStrip, MOST_EFFECTS, moveEffect, newEffectId, withEffect } from '../../lib/game-effects.js';
import { emptyName, emptyStart, startsFor } from '../../lib/game-effect-starts.js';
import { openDialog } from '../../kit/dialog.js';
import { activeProfile, readScene, saveEffects, sceneEffects, tryEffect } from './scene.js';
import { exportPack, openPackFile } from '../../editors/pack.js';
import { effectLine } from './words.js';
import '../../editors/animation/tiles.js';
import '../../kit/button.js';
import '../../kit/menu.js';
import '../../kit/switch.js';
import '../../kit/help.js';

const t = messages('games.effects.card', {
  title: 'Own effects',
  help: 'Lights that follow the game’s values: a level for each part of a value, each with its own animation. They are kept in the running profile.',
  add: 'New effect',
  startWith: 'Start with',
  loading: 'Loading…',
  failed: 'Couldn’t load the profile: {why}',
  saveFailed: 'Couldn’t save the effects',
  on: '{name} on',
  try: 'Try',
  tryLabel: 'Try {name} on your lights',
  edit: 'Edit',
  editLabel: 'Edit {name}',
  more: 'More for {name}',
  duplicate: 'Duplicate',
  up: 'Move up',
  down: 'Move down',
  delete: 'Delete',
  deleted: '{name} deleted',
  copy: '{name} (copy)',
  full: 'A profile has at most {n} effects.',
  trying: 'On your lights for ten seconds',
  newTitle: 'New effect',
  cancel: 'Cancel',
  menu: 'More for the effects of {game}',
  export: 'Export…',
  import: 'Import…',
  inProfile: 'In {profile}',
});

/** The empty start: the keyboard with every light dark, as large as the other starts. */
const DARK = { duration_ms: 1200, pause_ms: 0, tracks: [] };

export class CdGameEffects extends CdElement {
  static properties = {
    game: { attribute: false },
    signals: { attribute: false },
    events: { attribute: false },
    values: { attribute: false },
    _profile: { state: true },
    _scene: { state: true },
    _error: { state: true },
  };

  constructor() {
    super();
    /** @type {{ id: string, name: string }} */
    this.game = { id: '', name: '' };
    /** @type {any[]} */
    this.signals = [];
    /** @type {any[]} */
    this.events = [];
    /** @type {Record<string, number> | null} */
    this.values = null;
    this._profile = '';
    /** @type {any} */
    this._scene = null;
    this._error = '';
    this.loads = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'game-effects';
    on('profile', () => this.load(), this.life);
    on('effects-changed', (/** @type {any} */ d) => { if (d?.from !== this) this.load(); }, this.life);
    on('reconnected', () => this.load(), this.life);
    this.load();
  }

  async load() {
    const n = ++this.loads;
    try {
      const profile = await activeProfile();
      const scene = await readScene(profile);
      if (n !== this.loads || !this.isConnected) return;
      this._profile = profile;
      this._scene = scene;
      this._error = '';
    } catch (e) {
      if (n === this.loads) this._error = String(/** @type {any} */ (e)?.message || e);
    }
  }

  get all() { return sceneEffects(this._scene); }

  get mine() { return effectsOf(this._scene, this.game.id); }

  /** Shows `next` at once and saves it; on failure says so and loads again. @param {any[]} next */
  async save(next) {
    const was = this.all;
    this._scene = { ...this._scene, game_effects: next };
    try {
      this._scene = await saveEffects(this._profile, was, next, this);
      emit('reactions-changed', { from: this, profile: this._profile });
      return true;
    } catch (e) {
      reportError(e, t('saveFailed'));
      this.load();
      return false;
    }
  }

  /** @param {any} e @param {boolean} on */
  setOn(e, on) { this.save(withEffect(this.all, e.id, { ...e, enabled: on })); }

  /** @param {any} e */
  async deleteEffect(e) {
    const at = this.all.findIndex((x) => x.id === e.id);
    if (!(await this.save(withEffect(this.all, e.id, null)))) return;
    toast(t('deleted', { name: e.name }), {
      undo: () => { const next = [...this.all]; next.splice(Math.min(at, next.length), 0, e); this.save(next); },
    });
  }

  /** @param {any} e */
  duplicate(e) {
    if (this.all.length >= MOST_EFFECTS) { toast(t('full', { n: MOST_EFFECTS }), { kind: 'warn' }); return; }
    const copy = { ...structuredClone(e), id: newEffectId(this.all), name: t('copy', { name: e.name }) };
    const at = this.all.findIndex((x) => x.id === e.id);
    const next = [...this.all];
    next.splice(at + 1, 0, copy);
    this.save(next);
  }

  /** A value to try an effect at: the top of its highest level that shows something. @param {any} e */
  tryValue(e) {
    const shown = (e.levels ?? []).filter((/** @type {any} */ l) => l.animation);
    const top = shown.at(-1) ?? e.levels?.[0];
    return typeof top?.from === 'number' ? top.from : 0;
  }

  /** @param {any} e */
  async tryIt(e) {
    try { await tryEffect(e, this.tryValue(e)); toast(t('trying')); } catch (err) { reportError(err, t('tryLabel', { name: e.name })); }
  }

  /** Adds an effect from a start and opens it. @param {{ name: string, effect: any }} start */
  async addFrom(start) {
    if (this.all.length >= MOST_EFFECTS) { toast(t('full', { n: MOST_EFFECTS }), { kind: 'warn' }); return; }
    const effect = { ...structuredClone(start.effect), id: newEffectId(this.all), name: start.name, enabled: true, game: this.game.id };
    if (await this.save([...this.all, effect])) location.hash = `#/games/${enc(this.game.id)}/effect/${enc(effect.id)}`;
  }

  get starts() {
    const starts = startsFor(this.game.id, this.signals ?? [], this.events ?? []);
    return [...starts, { id: 'empty', name: emptyName(), effect: emptyStart(this.game.id, this.signals ?? [], this.events ?? []) }];
  }

  /** @param {{ id: string, name: string, effect: any }[]} starts @param {(s: any) => void} pick */
  startTiles(starts, pick) {
    const look = (/** @type {any} */ s) => [...(s.effect.levels ?? [])].reverse().find((/** @type {any} */ l) => l.animation)?.animation ?? null;
    return html`<div class="gfx-starts">${starts.map((s) => html`<button type="button" class="gfx-start" data-start=${s.id} @click=${() => pick(s)}>
      <cd-anim-tile .animation=${look(s) ?? DARK}></cd-anim-tile>
      <span class="gfx-start-name">${s.name}</span></button>`)}</div>`;
  }

  openStarts() {
    let done = false;
    const dlg = openDialog({
      heading: t('newTitle'), wide: true,
      body: () => this.startTiles(this.starts, (s) => { done = true; dlg.close(); this.addFrom(s); }),
      footer: () => html`<cd-button label=${t('cancel')} @click=${() => dlg.close()}></cd-button>`,
      onClose: () => { void done; },
    });
  }

  /** @param {any} e @param {number} i @param {number} n */
  row(e, i, n) {
    const strip = levelStrip(e);
    const href = `#/games/${enc(this.game.id)}/effect/${enc(e.id)}`;
    const line = effectLine(e, { signals: this.signals ?? [], events: this.events ?? [], game: this.game.id, values: this.values });
    return html`<li class=${`gfx-row${e.enabled === false ? ' is-off' : ''}`} data-effect=${e.id}>
      <cd-switch .checked=${e.enabled !== false} hide-label label=${t('on', { name: e.name })} @change=${(/** @type {any} */ ev) => this.setOn(e, ev.currentTarget.checked)}></cd-switch>
      <span class="gfx-strip" aria-hidden="true">${strip.map((c) => (c ? html`<i .style=${`background-color: ${c}`}></i>` : html`<i class="is-dark"></i>`))}</span>
      <a class="gfx-name" href=${href}><span class="gfx-title">${e.name}</span><span class="gfx-line">${line}</span></a>
      <span class="gfx-acts">
        <cd-button small label=${t('try')} full-label=${t('tryLabel', { name: e.name })} @click=${() => this.tryIt(e)}></cd-button>
        <cd-button small label=${t('edit')} full-label=${t('editLabel', { name: e.name })} href=${href}></cd-button>
        <cd-menu placement="bottom-end" label=${t('more', { name: e.name })} .items=${[
          { label: t('duplicate'), icon: 'dup', run: () => this.duplicate(e) },
          { label: t('up'), icon: 'up', disabled: i === 0, run: () => this.save(moveEffect(this.all, e.id, -1)) },
          { label: t('down'), icon: 'down', disabled: i === n - 1, run: () => this.save(moveEffect(this.all, e.id, 1)) },
          { separator: true },
          { label: t('delete'), icon: 'trash', danger: true, run: () => this.deleteEffect(e) },
        ]}><cd-button small ghost icon-only icon="more" label=${t('more', { name: e.name })}></cd-button></cd-menu>
      </span>
    </li>`;
  }

  render() {
    const mine = this.mine;
    const active = store.profile?.active || '';
    return html`<section class="panel gfx-card" aria-labelledby="gfx-head">
      <header class="gfx-head">
        <h2 id="gfx-head" class="panel-title">${t('title')}</h2>
        <cd-help label=${t('title')} text=${t('help')}></cd-help>
        ${this._profile && active && this._profile !== active ? html`<span class="gfx-profile">${t('inProfile', { profile: this._profile })}</span>` : nothing}
        <span class="gfx-gap"></span>
        <span class="gfx-head-acts"><cd-button small icon="plus" label=${t('add')} data-role="new-effect" ?disabled=${!this._scene} @click=${() => this.openStarts()}></cd-button>
        <cd-menu placement="bottom-end" label=${t('menu', { game: this.game.name })} .items=${[
          { label: t('export'), icon: 'upload', run: () => exportPack({ game: this.game }) },
          { label: t('import'), icon: 'download', run: () => openPackFile({ onAdded: () => this.load() }) },
        ]}><cd-button small ghost icon-only icon="more" label=${t('menu', { game: this.game.name })} data-role="effects-menu"></cd-button></cd-menu></span>
      </header>
      ${this._error && !this._scene ? html`<p class="grx-error" role="alert">${t('failed', { why: this._error })}</p>`
        : !this._scene ? html`<p class="help">${t('loading')}</p>`
          : mine.length ? html`<ul class="gfx-list">${repeat(mine, (e) => e.id, (e, i) => this.row(e, i, mine.length))}</ul>`
            : html`<h3 class="gfx-sub">${t('startWith')}</h3>${this.startTiles(this.starts, (s) => this.addFrom(s))}`}
    </section>`;
  }
}
customElements.define('cd-game-effects', CdGameEffects);
