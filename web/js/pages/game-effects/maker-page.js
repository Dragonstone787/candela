// @ts-check
// <cd-maker-game-page>: a game that lights through iCUE, SteelSeries GG or ASUS' service
// (`#/games/icue_farcry6`, contract section 5). Each name the game says is a row: on or
// off, Candela's look moving, its kind, how often it was heard here and whether it is on
// now; Try plays it, Edit opens it in the animation editor (a value: its own effect), Reset
// takes the profile's rule away. The rules are the running profile's, as they are the
// only ones that take Candela's place. Values can have effects of their own below.

import { CdElement } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import { api, emit, on, reportError, toast } from '../../core.js';
import { poll } from '../../ui.js';
import { enc, isObj } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { mergeList, saveMerged } from '../../lib/list-change.js';
import { MOST_EFFECTS, newEffectId } from '../../lib/game-effects.js';
import { SOURCES } from '../../lib/game-lighting.js';
import { valueText } from './words.js';
import {
  makerMark, makerOfId, NAME_FILTERS, nameState, namesOf, resetName, rulesFor, shownNames, startAnimation, switchName, valueEffect,
} from '../../lib/maker-games.js';
import { activeProfile, byId, keptEffect, readScene, sceneEffects } from './scene.js';
import { exportPack, openPackFile } from '../../editors/pack.js';
import './card.js';
import '../../editors/animation/tiles.js';
import '../../kit/layout.js';
import '../../kit/button.js';
import '../../kit/display.js';
import '../../kit/help.js';
import '../../kit/input.js';
import '../../kit/segmented.js';
import '../../kit/switch.js';

const t = messages('games.makers', {
  games: 'Games',
  loading: 'Loading…',
  mark: '{mark} game',
  failed: 'Couldn’t load what {game} says: {why}',
  says: 'What it says',
  help: 'Candela lights each thing the game says in a look of its own. Edit one to change it: the change is kept in the running profile and shows instead of Candela’s look. Switched off, it stays dark; Reset brings Candela’s look back.',
  filter: 'Show',
  all: 'All {n}',
  heard: 'Heard {n}',
  changed: 'Changed {n}',
  search: 'Search',
  searchLabel: 'Search what {game} says',
  none: 'Nothing matches.',
  nothingHeard: 'Nothing heard yet: start {game} while Candela runs.',
  event: 'Event',
  state: 'State',
  value: 'Value',
  under: 'Surrounding',
  times: { none: 'not heard yet', one: '{n} time', other: '{n} times' },
  onNow: 'on now',
  yours: 'yours',
  off: 'off',
  nothingShown: 'shows nothing',
  ownColours: 'its own colours',
  on: '{name} on',
  try: 'Try',
  tryLabel: 'Try {name} on your lights',
  trying: '{name} on your lights',
  tryFailed: 'Couldn’t try {name}',
  edit: 'Edit',
  editLabel: 'Edit {name}',
  reset: 'Reset',
  resetLabel: 'Back to Candela’s look for {name}',
  resetDone: '{name}: Candela’s look again',
  saveFailed: 'Couldn’t save {name}',
  full: 'A profile has at most {n} effects.',
  makerOff: '{program} games are switched off in Game lighting, so Candela doesn’t answer {game}.',
  turnOn: 'Turn on',
  turnedOn: '{program} games are on',
  turnOnFailed: 'Couldn’t turn on {program} games',
  export: 'Export…',
  exportLabel: 'Export what you changed for {game}',
  import: 'Import…',
});

/** A name that shows nothing: the devices with every light dark. */
const DARK = { duration_ms: 1200, pause_ms: 0, tracks: [] };

/** A reaction's key among the profile's: its event. @param {any} r */
const byEvent = (r) => (typeof r?.event === 'string' ? r.event : JSON.stringify(r));

/** The program a maker's games talk to, as Game lighting names it. @param {string} maker */
const programOf = (maker) => SOURCES.find((s) => s.id === maker)?.program ?? maker;

export class CdMakerGamePage extends CdElement {
  static properties = {
    route: { attribute: false },
    _game: { state: true },
    _view: { state: true },
    _scene: { state: true },
    _filter: { state: true },
    _query: { state: true },
    _makerOn: { state: true },
    _error: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} [game id] */
    this.route = [];
    /** The game's entry of `GET /api/games` (null: not read yet). @type {any} */
    this._game = null;
    /** `GET /api/games/{id}/names` (null: not read yet). @type {any} */
    this._view = null;
    /** The running profile's scene. @type {any} */
    this._scene = {};
    this._profile = '';
    /** @type {typeof NAME_FILTERS[number]} */
    this._filter = 'all';
    this._query = '';
    /** Whether the maker's games are switched on in Game lighting (null: not known). @type {boolean | null} */
    this._makerOn = null;
    this._error = '';
    /** The rules as last read or written, to merge the next write into. */
    this.saved = { reactions: /** @type {any[]} */ ([]), effects: /** @type {any[]} */ ([]) };
    this.writing = 0;
  }

  get gameId() { return this.route[0] ?? ''; }

  get maker() { return String(this._game?.maker || this._view?.maker || makerOfId(this.gameId)); }

  get name() { return String(this._game?.name || this._view?.calls_itself || this.gameId); }

  connectedCallback() {
    super.connectedCallback();
    this.load();
    this.loadMaker();
    poll(() => this.refresh(), 2500, this.life);
    const again = (/** @type {any} */ d) => { if (d?.from !== this && !this.writing) this.loadScene(); };
    on('reactions-changed', again, this.life);
    on('effects-changed', again, this.life);
    on('profile', () => this.loadScene(), this.life);
  }

  async load() {
    try {
      await Promise.all([this.refresh(true), this.loadScene()]);
      document.title = this.name;
    } catch (e) { this._error = String(/** @type {any} */ (e)?.message || e); }
  }

  /** The game's entry and its names; a game that went away says so. @param {boolean} [first] */
  async refresh(first = false) {
    const [games, view] = await Promise.all([api.get('/api/games').catch(() => null), api.get(`/api/games/${enc(this.gameId)}/names`)
      .catch((/** @type {any} */ e) => { if (first) throw e; return this._view; })]);
    const entry = (Array.isArray(games?.games) ? games.games : []).find((/** @type {any} */ g) => isObj(g) && g.id === this.gameId) ?? null;
    if (entry || !this._game) this._game = entry;
    if (JSON.stringify(view) !== JSON.stringify(this._view)) this._view = view;
    this._error = '';
  }

  async loadScene() {
    const profile = await activeProfile();
    const scene = await readScene(profile);
    this._profile = profile;
    this.saved = { reactions: Array.isArray(scene.reactions) ? scene.reactions : [], effects: sceneEffects(scene) };
    this._scene = scene;
  }

  /** Whether the maker's games are on in Game lighting (`GET /api/chroma`). */
  async loadMaker() {
    try {
      const r = await api.get('/api/chroma');
      const s = r?.sources?.[this.maker];
      this._makerOn = isObj(s) ? s.enabled !== false : null;
    } catch { this._makerOn = null; }
  }

  async turnMakerOn() {
    const program = programOf(this.maker);
    try {
      await api.patch('/api/settings', { games: { [this.maker]: { enabled: true } } });
      this._makerOn = true;
      toast(t('turnedOn', { program }), { kind: 'ok' });
      this.loadMaker();
    } catch (e) { reportError(e, t('turnOnFailed', { program })); }
  }

  get names() { return namesOf(this._view); }

  /**
   * Shows `next` (the scene's reactions and effects) at once and saves it into what the
   * profile has then; on failure says so and reads it again.
   * @param {{ reactions: any[], game_effects: any[] }} next @param {string} label
   */
  async save(next, label) {
    const was = this.saved, profile = this._profile;
    this._scene = { ...this._scene, ...next };
    this.writing++;
    try {
      const { next: scene } = await saveMerged({
        read: () => readScene(profile),
        merge: (now) => ({
          ...now,
          reactions: mergeList(was.reactions, next.reactions, Array.isArray(now.reactions) ? now.reactions : [], byEvent),
          game_effects: mergeList(was.effects, next.game_effects.map(keptEffect), sceneEffects(now), byId),
        }),
        write: (body) => api.put(`/api/profiles/${enc(profile)}`, body),
      });
      this.saved = { reactions: Array.isArray(scene.reactions) ? scene.reactions : [], effects: sceneEffects(scene) };
      this._scene = scene;
      emit('reactions-changed', { from: this, profile });
      emit('effects-changed', { from: this, profile });
      return true;
    } catch (e) {
      reportError(e, t('saveFailed', { name: label }));
      this.loadScene().catch(() => {});
      return false;
    } finally { this.writing--; }
  }

  /** @param {import('../../lib/maker-games.js').MakerName} n @param {boolean} on */
  setOn(n, on) {
    if (!on && n.kind === 'value' && sceneEffects(this._scene).length >= MOST_EFFECTS && !rulesFor(this._scene, n).effects.length) {
      toast(t('full', { n: MOST_EFFECTS }), { kind: 'warn' });
      this.requestUpdate();
      return;
    }
    this.save(switchName(this._scene, n, on, this.gameId, newEffectId(sceneEffects(this._scene))), n.label);
  }

  /** @param {import('../../lib/maker-games.js').MakerName} n */
  async reset(n) {
    const before = { reactions: this._scene.reactions ?? [], game_effects: sceneEffects(this._scene) };
    if (!(await this.save(resetName(this._scene, n), n.label))) return;
    toast(t('resetDone', { name: n.label }), { undo: () => this.save(before, n.label) });
  }

  /** @param {import('../../lib/maker-games.js').MakerName} n */
  async tryIt(n) {
    try {
      await api.post(`/api/games/${enc(this.gameId)}/names/try`, { name: n.name });
      toast(t('trying', { name: n.label }), { timeout: 2000 });
    } catch (e) { reportError(e, t('tryFailed', { name: n.label })); }
  }

  /** Where Edit leads: the event's page, or the value's own effect. @param {import('../../lib/maker-games.js').MakerName} n */
  editHref(n) {
    if (n.kind !== 'value') return `#/games/${enc(this.gameId)}/event/${enc(n.event)}`;
    const mine = rulesFor(this._scene, n).effects;
    const e = mine.find((x) => x.enabled !== false) ?? mine[0];
    return e ? `#/games/${enc(this.gameId)}/effect/${enc(e.id)}` : '';
  }

  /** A value without an effect of its own gets one with Candela's look, then opens. @param {import('../../lib/maker-games.js').MakerName} n */
  async editValue(n) {
    const all = sceneEffects(this._scene);
    if (all.length >= MOST_EFFECTS) { toast(t('full', { n: MOST_EFFECTS }), { kind: 'warn' }); return; }
    const effect = valueEffect(n, this.gameId, newEffectId(all));
    if (await this.save({ reactions: this._scene.reactions ?? [], game_effects: [...all, effect] }, n.label)) {
      location.hash = `#/games/${enc(this.gameId)}/effect/${enc(effect.id)}`;
    }
  }

  /** What a row says under the label. @param {import('../../lib/maker-games.js').MakerName} n @param {null | 'yours' | 'off'} state */
  line(n, state) {
    const value = n.kind === 'value' ? this._game?.values?.[n.event] : undefined;
    const sends = this._view?.sends;
    return [
      n.under ? t('under') : t(n.kind),
      t('times', { n: n.heard }),
      n.on && n.kind !== 'value' ? t('onNow') : '',
      typeof value === 'number' ? valueText(value, { name: n.event, range: n.range }) : '',
      state ? t(state) : !n.animation ? (sends === 'colours' ? t('ownColours') : t('nothingShown')) : '',
    ].filter(Boolean).join(' · ');
  }

  /** @param {import('../../lib/maker-games.js').MakerName} n */
  row(n) {
    const state = nameState(this._scene, n);
    const look = state === 'yours' ? this.ownLook(n) : startAnimation(n);
    const shows = state !== 'off' && (state === 'yours' || !!n.animation);
    const href = this.editHref(n);
    return html`<li class=${`mk-row${state === 'off' ? ' is-off' : ''}`} data-name=${n.name}>
      <cd-switch .checked=${state !== 'off'} hide-label label=${t('on', { name: n.label })} @change=${(/** @type {any} */ e) => this.setOn(n, e.currentTarget.checked)}></cd-switch>
      ${shows && look ? html`<cd-anim-tile class="mk-look" .animation=${look}></cd-anim-tile>` : html`<cd-anim-tile class="mk-look" .animation=${DARK}></cd-anim-tile>`}
      <span class="mk-text"><span class="mk-label">${n.label}</span><span class="mk-line">${this.line(n, state)}</span></span>
      <span class="mk-acts">
        ${state ? html`<cd-button small ghost label=${t('reset')} full-label=${t('resetLabel', { name: n.label })} data-role="reset" @click=${() => this.reset(n)}></cd-button>` : nothing}
        <cd-button small label=${t('try')} full-label=${t('tryLabel', { name: n.label })} data-role="try" @click=${() => this.tryIt(n)}></cd-button>
        ${href ? html`<cd-button small label=${t('edit')} full-label=${t('editLabel', { name: n.label })} data-role="edit" href=${href}></cd-button>`
          : html`<cd-button small label=${t('edit')} full-label=${t('editLabel', { name: n.label })} data-role="edit" @click=${() => this.editValue(n)}></cd-button>`}
      </span>
    </li>`;
  }

  /** The look of the user's rule that is on, for the row's picture. @param {import('../../lib/maker-games.js').MakerName} n */
  ownLook(n) {
    const { reactions, effects } = rulesFor(this._scene, n);
    const r = reactions.find((x) => x.enabled !== false);
    if (r) return r.effect?.type === 'animation' ? r.effect : null;
    const e = effects.find((x) => x.enabled !== false);
    return [...(e?.levels ?? [])].reverse().find((/** @type {any} */ l) => l.animation)?.animation ?? null;
  }

  makerNote() {
    if (this._makerOn !== false) return nothing;
    const program = programOf(this.maker);
    return html`<div class="mk-off" data-part="maker-off">
      <cd-note tone="warn" text=${t('makerOff', { program, game: this.name })}></cd-note>
      <cd-button small primary label=${t('turnOn')} @click=${() => this.turnMakerOn()}></cd-button>
    </div>`;
  }

  render() {
    const crumbs = [{ label: t('games'), href: '#/games' }];
    const mark = makerMark(this._game ?? this.gameId);
    const status = mark ? html`<span class="badge plain mk-mark">${t('mark', { mark })}</span>` : nothing;
    if (this._error && !this._view) {
      return html`<cd-page heading=${this.name} .crumbs=${crumbs} .status=${status}>
        <cd-note tone="bad" text=${t('failed', { game: this.name, why: this._error })}></cd-note></cd-page>`;
    }
    if (!this._view) return html`<cd-page heading=${t('loading')} .crumbs=${crumbs}><p class="help">${t('loading')}</p></cd-page>`;
    const names = this.names;
    const { counts, list } = shownNames(names, this._scene, this._filter, this._query);
    const heardNone = !this._view.seen && names.every((n) => n.heard === 0);
    const values = (Array.isArray(this._game?.signals) ? this._game.signals : []).filter((/** @type {any} */ s) => isObj(s) && names.some((n) => n.kind === 'value' && n.event === s.name));
    const actions = html`<cd-button ghost icon="upload" label=${t('export')} full-label=${t('exportLabel', { game: this.name })} data-role="export"
        @click=${() => exportPack({ game: { id: this.gameId, name: this.name } })}></cd-button>
      <cd-button ghost icon="download" label=${t('import')} data-role="import" @click=${() => openPackFile({ onAdded: () => this.loadScene() })}></cd-button>`;
    return html`<cd-page heading=${this.name} .crumbs=${crumbs} .status=${status} .actions=${actions}>
      ${this.makerNote()}
      <section class="panel mk-card" aria-labelledby="mk-head">
        <div class="mk-head">
          <h2 id="mk-head">${t('says')}</h2>
          <cd-help label=${t('says')} .text=${t('help')}></cd-help>
          <cd-segmented class="mk-filter" small hide-label label=${t('filter')} .value=${this._filter}
            .options=${NAME_FILTERS.map((f) => ({ value: f, label: t(f, { n: counts[f] }) }))}
            @change=${(/** @type {any} */ e) => { this._filter = e.currentTarget.value; }}></cd-segmented>
          ${names.length > 8 ? html`<cd-input class="mk-search" type="search" hide-label label=${t('searchLabel', { game: this.name })} placeholder=${t('search')}
            .value=${this._query} @input=${(/** @type {any} */ e) => { this._query = e.currentTarget.value; }}></cd-input>` : nothing}
        </div>
        ${heardNone ? html`<p class="mk-wait" data-part="nothing-heard">${t('nothingHeard', { game: this.name })}</p>` : nothing}
        ${list.length ? html`<ul class="mk-rows">${repeat(list, (n) => n.event, (n) => this.row(n))}</ul>` : html`<p class="help mk-none">${t('none')}</p>`}
      </section>
      ${values.length ? html`<cd-game-effects .game=${{ id: this.gameId, name: this.name }} .signals=${values}
        .events=${Array.isArray(this._game?.events) ? this._game.events : []} .values=${this._game?.values ?? null}></cd-game-effects>` : nothing}
    </cd-page>`;
  }
}
customElements.define('cd-maker-game-page', CdMakerGamePage);
