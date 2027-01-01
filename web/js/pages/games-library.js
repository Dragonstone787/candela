// The Games page (`#/games`): the library of the games on this PC, found by the
// look `GET /api/programs` takes at Steam and the Epic Games Launcher ("Look
// again" asks it to look anew), as a grid of equal tiles. The game in front and
// the others running come first, then the games with something set, then the
// rest by name (lib/game-library.js says the order, what is set, the filters and
// the search). A tile's marks say, in fixed places, what is set for the game:
// lighting (top: or Add, for a game Candela can follow and has not added), an
// automatic profile, the on-screen display and sound (below).
//
// A tile opens the game's side sheet, `#/games/this-pc/<program>` (so a reload,
// Back and a link come back to it): its lighting, automatic profile (chosen
// there, saved at once, with Undo), on-screen display and sound in words, each
// with a link to where it is set, the programs that start with it
// (games-companions.js), and the program's details. The games Candela
// can follow that are not on this PC are a folded list below (open when nothing
// is found); each links to the game's own page (`#/games/<id>`, pages/games.js),
// as the sheet does for a game Candela follows. Below them, the recent events.
// "Game lighting" (games-integrations.js) and the ⋯ menu (games of one's own,
// data source files, a test event) are in the page's head.

import { CdElement, icon } from '../base/element.js';
import { html, live, nothing, ref, repeat } from '../base/lit.js';
import {
  api, apiMaybe, emit, fill, h, iconBtn, LONG_TIMEOUT, on, reportError, serviceTime, store, toast,
} from '../core.js';
import { pageHead, poll } from '../ui.js';
import { openDialog } from '../kit/dialog.js';
import { loadProfiles, onThisPc, refreshStatus } from '../shell.js';
import { clone, enc, isObj, num, uid } from '../lib/util.js';
import { fmtClock, fmtFixed, fmtNum } from '../lib/format.js';
import { eventDescription } from '../lib/event-words.js';
import { messages } from '../lib/i18n.js';
import { saveMerged } from '../lib/list-change.js';
import { LOOKING_MS, loadPrograms } from '../editors/program-picker.js';
import { readCatalog } from './game-settings.js';
import { MAKER_MARK } from '../lib/maker-games.js';
import { dataSourcesMenu, newDataSource, onlyHere } from './adapters.js';
import { companionRules, companionsEntry, readCompanions } from './games-companions.js';
import { lightingButton } from './games-integrations.js';
import {
  filterCounts, filterLibrary, FILTERS, firstReactions, initials, libraryGames, librarySections, notHere, setAutoProfile, sheetHref, sheetOf, tileColors,
} from '../lib/game-library.js';
import { setActions } from '../kit/menu.js';
import '../kit/button.js';
import '../kit/form-row.js';
import '../kit/help.js';
import '../kit/input.js';
import '../kit/layout.js';
import '../kit/segmented.js';
import '../kit/select.js';
import '../kit/sheet.js';
import './game-sessions.js';
import '../kit/slider.js';

/** The words it shows, in one place for translations. */
const t = messages('games.library', {
  title: 'Games',
  loading: 'Loading…',
  lookAgain: 'Look again',
  lookAgainTitle: 'Look for installed games again',
  looking: 'Looking…',
  lookFailed: 'Couldn’t look for games',
  found: { none: 'No games on this PC', one: '{n} game on this PC', other: '{n} games on this PC' },
  more: 'More: games of your own, data source files, programs that start with games and a test event',
  testEvent: 'Send a test event…',
  testEventDetail: 'Any event, to try reactions',
  filter: 'Show',
  all: 'All',
  lighting: 'Game events',
  set: 'Has settings',
  filterCount: '{what} {n}',
  search: 'Search games',
  withEvents: 'With game events',
  others: 'Other games',
  programs: 'Other programs',
  marksAbout: 'About the marks',
  marksHelp: 'The marks on a tile say what is set for the game, each in its own place: lighting at the end of the name’s line (or Add, for a game Candela can follow and has not added), then an automatic profile, the on-screen display and sound. Open a game to see each in words.',
  none: 'No games found on this PC',
  noMatch: 'No game matches',
  notHere: 'Not found on this PC',
  running: 'Running',
  front: 'In front',
  steam: 'Steam',
  epic: 'Epic',
  thisPc: 'On this PC',
  // What a game Candela follows is in.
  needsSetup: 'Needs setup',
  problem: 'Problem',
  off: 'Off',
  notAdded: 'Not added',
  added: 'Added',
  builtIn: 'Built in',
  module: 'Module',
  template: 'Template',
  yourSource: 'Your data source',
  makerGame: '{mark} game',
  // The marks, in words.
  markLighting: 'Lighting',
  markLightingAdded: 'Lighting: added',
  markLightingOn: { one: 'Lighting: {n} reaction on', other: 'Lighting: {n} reactions on' },
  markLightingState: 'Lighting: {state}',
  markProfile: 'Automatic profile: {name}',
  markPauses: 'Automatic profile: pauses devices',
  markOsd: 'On-screen display: {what}',
  markSound: 'Sound: a game profile',
  add: 'Add',
  addName: 'Add {name}',
  addedToast: '{name} is added: Candela follows it while it runs',
  addFailed: 'Couldn’t add {name}',
  addedLit: '{name} is added, with the Recommended reactions in {profile}',
  litFailed: 'Couldn’t give {name} its reactions',
  templatesFailed: 'Couldn’t load the templates',
  templateGone: 'This template isn’t offered any more',
  // The menu of a tile and a row.
  open: 'Open',
  openPage: 'Open the game’s page',
  openWindow: 'Open in a new window',
  // The sheet.
  lightingHelp: 'Candela lights up to what happens in a game (kills, damage, laps) only for the games it has a data source for: built in, from a template, or one of your own from the ⋯ menu. Every game can still have an automatic profile, an on-screen display and sound of its own.',
  notAvailable: 'Not available',
  ownSource: 'Add a game of your own…',
  reactionsIn: { none: 'No reactions in {profile}', one: '{n} reaction in {profile}', other: '{n} reactions in {profile}' },
  gamePage: 'Game page',
  gamePageOf: 'The page of {name}',
  profile: 'Automatic profile',
  profileHelp: 'While the game runs, Candela switches to this profile: its lighting, fans and graphics card settings. When the game ends, the profile chosen before comes back. Rules with a time, and devices to pause, are set in Profiles › Automatic.',
  profileOf: 'Automatic profile of {name}',
  noProfile: 'None',
  pausesOnly: 'Pauses devices',
  severalRules: { one: '{n} rule', other: '{n} rules' },
  ruleOff: 'Off',
  profileSet: '{name}: {profile} while it runs',
  profileNone: '{name}: no automatic profile',
  profileFailed: 'Couldn’t change the automatic profile',
  undone: 'Put back as it was',
  osd: 'On-screen display',
  osdHelp: 'Groups and layers of the on-screen display can show only over some games, or never over them; the display itself can be set always or never to show over a game.',
  notSet: 'Not set',
  group: 'Group',
  layer: 'Layer',
  onlyOver: 'only over it',
  neverOver: 'never over it',
  itemOff: 'off',
  displayOnly: 'Always shows over it',
  displayNever: 'Never shows over it',
  osdItem: '{kind}, {when}',
  sound: 'Sound',
  soundHelp: 'While the game is in front, its row of the audio game profiles applies: the headphones’ and microphone’s effects, ChatMix and the output.',
  headphones: 'Headphones: {name}',
  microphone: 'Microphone: {name}',
  chatmix: 'ChatMix {n}',
  output: 'Its own output',
  soundOff: 'Game profiles are off',
  goTo: 'Open {what}',
  program: 'Program',
  also: 'Also',
  steamApp: 'Steam app',
  // Recent events and the test event.
  recent: 'Recent events',
  noneYet: 'None yet.',
  time: 'Time',
  event: 'Event',
  value: 'Value',
  started: 'Started',
  startedTitle: 'Reactions it started',
  reactions: { none: 'none', one: '{n} reaction', other: '{n} reactions' },
  afterStart: '{s} s after the service started',
  seconds: '{s} s',
  testTitle: 'Send a test event',
  eventName: 'Event name',
  valueHelp: '0 to 1, for reactions that scale with it',
  text: 'Text',
  optional: 'Optional',
  send: 'Send',
  close: 'Close',
  sent: 'Sent {name}',
  sendFailed: 'Couldn’t send the event',
});

/** A store's name. @param {string} store */
const storeName = (store) => (store === 'steam' ? t('steam') : store === 'epic' ? t('epic') : t('thisPc'));

/** Where a game of the library comes from: its store, this PC, or the data source of one without a program. @param {LibraryGame} g */
const placeOf = (g) => {
  const mark = MAKER_MARK[/** @type {'corsair'} */ (g.game?.maker)];
  return [g.process ? storeName(g.store) : mark ? '' : sourceWords(g.game?.source), mark ? t('makerGame', { mark }) : ''].filter(Boolean).join(' · ');
};

/** What a game Candela follows is in, in words (tileState; `add` and none say nothing). @param {string | null | undefined} state */
const stateWords = (state) => ({ running: t('running'), setup: t('needsSetup'), error: t('problem'), off: t('off') })[/** @type {'off'} */ (state)] || '';

/** The kind of a tile's state, for its colour. @param {string | null | undefined} state */
const stateKind = (state) => ({ running: 'ok', setup: 'warn', error: 'bad' })[/** @type {'setup'} */ (state)] || '';

/** Where a game Candela can follow comes from, in words. @param {string | undefined} source */
const sourceWords = (source) => ({ builtin: t('builtIn'), module: t('module'), template: t('template'), adapter: t('yourSource') })[/** @type {'module'} */ (source)] || '';

/* ─── Adding a game Candela can follow ─── */

/**
 * Installs the optional module of game `g` (War Thunder).
 * `during(fn)` shows the button busy while `fn` runs. Resolves to whether it worked.
 * @param {any} g @param {(fn: () => Promise<void>) => Promise<unknown>} during
 */
export async function installGameModule(g, during) {
  let ok = false;
  await during(async () => {
    try {
      await api.put(`/api/modules/${enc(g.module)}`, { installed: true }, { timeout: LONG_TIMEOUT });
      toast(t('addedToast', { name: g.name }), { kind: 'ok' });
      emit('modules-changed', { id: g.module, installed: true });
      refreshStatus().catch(() => {});
      ok = true;
    } catch (e) { reportError(e, t('addFailed', { name: g.name })); }
  });
  return ok;
}

/**
 * Adds game `g` from its template: its file as it is, and the selected profile
 * gets the game's Recommended reactions (firstReactions). Only when a data source
 * of the user's own has the id already does the editor open, to choose another.
 * `onSaved(id)` runs once it is added.
 * @param {any} g @param {(fn: () => Promise<void>) => Promise<unknown>} during @param {(id?: string) => void} onSaved
 */
export async function addFromTemplate(g, during, onSaved) {
  await during(async () => {
    let list;
    try { list = await apiMaybe('/api/adapters/templates'); } catch (e) { reportError(e, t('templatesFailed')); return; }
    const def = (Array.isArray(list?.templates) ? list.templates : []).find((/** @type {any} */ x) => isObj(x) && x.id === g.id);
    if (!def) { toast(t('templateGone'), { kind: 'warn' }); return; }
    const taken = (await apiMaybe('/api/adapters').catch(() => null))?.adapters;
    if (Array.isArray(taken) && taken.some((a) => isObj(a) && a.id === def.id)) { await newDataSource({ definition: def, onSaved }); return; }
    try { await api.put(`/api/adapters/${enc(def.id)}`, clone(def), { timeout: LONG_TIMEOUT }); } catch (e) { reportError(e, t('addFailed', { name: g.name })); return; }
    const profile = await lightUp(def);
    toast(profile ? t('addedLit', { name: g.name, profile }) : t('addedToast', { name: g.name }), { kind: 'ok' });
    onSaved(def.id);
  });
}

/**
 * Gives the selected profile the Recommended reactions to the events of `def`, a
 * template just added, unless it has reactions to the game already. Resolves to
 * the profile's name when it did, else ''. A failure only loses the reactions.
 * @param {any} def
 */
async function lightUp(def) {
  try {
    const profile = (await loadProfiles())?.active || '';
    if (!profile) return '';
    const events = (Array.isArray(def.events) ? def.events : []).filter((/** @type {any} */ e) => isObj(e) && typeof e.name === 'string')
      .map((/** @type {any} */ e) => ({ name: e.name, description: typeof e.description === 'string' ? e.description : '' }));
    let lit = false;
    await saveMerged({
      read: () => api.get(`/api/profiles/${enc(profile)}`),
      merge: (now) => {
        const next = firstReactions(now?.reactions, def.id, events);
        lit = !!next;
        return next ? { ...now, reactions: next } : now;
      },
      write: (body) => (lit ? api.put(`/api/profiles/${enc(profile)}`, body) : Promise.resolve(null)),
    });
    if (lit) emit('reactions-changed', { profile });
    return lit ? profile : '';
  } catch (e) {
    reportError(e, t('litFailed', { name: def.name || def.id }));
    return '';
  }
}

/**
 * Adds game `g` from a tile or a row: a module at once, a template as its own
 * data source, then its page. `onDone` runs once a module is added.
 * @param {any} g @param {any} button  the <cd-button> @param {() => void} onDone
 */
async function addGame(g, button, onDone) {
  const during = (/** @type {() => Promise<void>} */ fn) => button.run(fn);
  if (g.source === 'module') { if (await installGameModule(g, during)) onDone(); }
  else if (g.source === 'template') await addFromTemplate(g, during, (id) => { onDone(); location.hash = `#/games/${enc(id || g.id)}`; });
}

/* ─── The library ─── */

/** @typedef {import('../lib/game-library.js').LibraryGame} LibraryGame */

/**
 * The library: the filters and search, the grid, the games not on this PC and
 * the side sheet. The page sets `openKey` (the program the address names, '' for
 * none) and `onClose` (the address goes back to `#/games`).
 */
export class CdGamesLibrary extends CdElement {
  static properties = {
    openKey: { attribute: false },
    _filter: { state: true },
    _query: { state: true },
    _moreOpen: { state: true },
  };

  constructor() {
    super();
    /** The program whose sheet is open (its key), '' none. */
    this.openKey = '';
    /** Closes the sheet by its address. */
    this.onClose = () => {};
    this._filter = 'all';
    this._query = '';
    /** The "Not found on this PC" list folded or open by the user (null: as the library says). @type {boolean | null} */
    this._moreOpen = null;
    /** `GET /api/programs` (undefined: not read yet; null: the service can't say). @type {any} */
    this.programs = undefined;
    /** @type {any[] | null} */ this.catalog = null;
    /** Whether the service looks for some of the catalog's games again. */
    this.catalogLooking = false;
    /** @type {any[]} */ this.rules = [];
    /** @type {any} */ this.osd = null;
    /** @type {any} */ this.sound = null;
    /** The running profile's reactions (null: not known). @type {any[] | null} */
    this.reactions = null;
    /** `GET /api/games`'s games. @type {any[]} */
    this.live = [];
    /** The timer of the next reading while the installed games are looked for (0: none). @type {any} */
    this.again = 0;
    /** What the last redraw was made from, so a poll that brings nothing new draws nothing. */
    this.drawn = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.loadAll();
    if (!store.profileNames?.length) loadProfiles().then(() => this.requestUpdate()).catch(() => {});
    // What runs and is in front.
    poll(() => this.refreshPrograms(), 4000, this.life);
    on('modules-changed', () => this.loadAll(), this.life);
    on('profile-switched', () => this.loadAll(), this.life);
    on('profile', () => this.requestUpdate(), this.life);
  }

  /** The games, and everything that says what is set for them; whether the service could say what is here. @param {boolean} [fresh] looks for installed games again */
  async loadAll(fresh = false) {
    const [programs, catalog, settings, osd, sound, scene] = await Promise.all([
      fresh ? loadPrograms(true) : apiMaybe('/api/programs').catch(() => null),
      readCatalog().catch(() => null),
      apiMaybe('/api/settings').catch(() => null),
      apiMaybe('/api/osd').catch(() => null),
      apiMaybe('/api/audio/game-profiles').catch(() => null),
      apiMaybe('/api/scene').catch(() => null),
    ]);
    if (this.life.aborted) return true;
    // A look that fails leaves the games as they are.
    this.programs = isObj(programs) ? programs : this.programs ?? null;
    this.catalog = catalog?.games ?? this.catalog ?? [];
    this.catalogLooking = !!catalog?.looking;
    this.rules = Array.isArray(settings?.games?.auto_profiles) ? settings.games.auto_profiles.filter(isObj) : [];
    readCompanions(settings);
    this.osd = isObj(osd?.settings) ? osd.settings : null;
    this.sound = isObj(sound) ? sound : null;
    this.reactions = Array.isArray(scene?.reactions) ? scene.reactions : null;
    this.drawn = '';
    this.requestUpdate();
    this.lookSoon();
    return isObj(programs);
  }

  /** What runs and is in front now: a change redraws. */
  async refreshPrograms() {
    if (this.programs === undefined) return;
    let p;
    try { p = await apiMaybe('/api/programs'); } catch { return; }
    if (this.life.aborted || !isObj(p)) return;
    this.programs = p;
    this.requestUpdate();
    this.lookSoon();
  }

  /** The games Candela can follow, as they are now. */
  async refreshCatalog() {
    let c;
    try { c = await readCatalog(); } catch { return; }
    if (this.life.aborted) return;
    this.catalog = c.games;
    this.catalogLooking = c.looking;
    this.requestUpdate();
    this.lookSoon();
  }

  /** While the service looks for games, what it says of them is read again soon. */
  lookSoon() {
    const programs = !!this.programs?.looking;
    if (!(programs || this.catalogLooking) || this.again) return;
    this.again = setTimeout(() => {
      this.again = 0;
      if (this.life.aborted) return;
      if (programs) this.refreshPrograms();
      this.refreshCatalog();
    }, LOOKING_MS);
  }

  /** `GET /api/games`'s answer, from the page's poll. @param {any[]} games */
  setLive(games) {
    const key = (/** @type {any[]} */ list) => list.map((g) => `${g.id}:${!!g.status?.running}`).join('|');
    if (key(games) === key(this.live)) return;
    this.live = games;
    this.requestUpdate();
  }

  /** Looks for installed games again. */
  async lookAgain() {
    if (!await this.loadAll(true)) { toast(t('lookFailed'), { kind: 'bad' }); return; }
    const n = this.games().filter((g) => g.process && !g.app).length;
    toast(t('found', { n }), { kind: 'ok', timeout: 1800 });
  }

  /** The games on this PC, in the library's order. @returns {LibraryGame[]} */
  games() {
    return libraryGames({
      programs: this.programs, catalog: this.catalog, rules: this.rules, osd: this.osd, companions: companionRules(),
      sound: this.sound, reactions: this.reactions, live: this.live,
    });
  }

  /* ─── The automatic profile, from the sheet ─── */

  /**
   * Sets game `g`'s automatic profile ('' none), at once, with Undo.
   * @param {LibraryGame} g @param {string} profile
   */
  async setProfile(g, profile) {
    const others = g.programs.slice(1);
    let before;
    try {
      const s = await api.get('/api/settings');
      const games = isObj(s?.games) ? clone(s.games) : {};
      before = (Array.isArray(games.auto_profiles) ? games.auto_profiles : []).filter(isObj);
      games.auto_profiles = setAutoProfile(before, g.process, profile, others);
      await api.patch('/api/settings', { games });
      this.rules = games.auto_profiles;
      this.requestUpdate();
    } catch (e) {
      reportError(e, t('profileFailed'));
      this.loadAll();
      return;
    }
    const kept = before;
    toast(profile ? t('profileSet', { name: g.name, profile }) : t('profileNone', { name: g.name }), {
      kind: 'ok',
      undo: async () => {
        try {
          const s = await api.get('/api/settings');
          const games = isObj(s?.games) ? clone(s.games) : {};
          games.auto_profiles = kept;
          await api.patch('/api/settings', { games });
          this.rules = kept;
          this.requestUpdate();
          toast(t('undone'), { kind: 'ok', timeout: 1800 });
        } catch (e) { reportError(e, t('profileFailed')); }
      },
    });
  }

  /* ─── Drawing ─── */

  /** A game's chip: its icon, else its initials on a calm colour of its own (a stand-in picture, the same in every theme, so set here like `tileColors`). @param {{ name: string, icon?: string | null }} g @param {'sm' | 'lg'} [size] */
  chip(g, size = 'sm') {
    const { hue } = tileColors(g.name);
    const img = typeof g.icon === 'string' && /^\/api\/(games|programs)\/icons\//.test(g.icon) ? g.icon : null;
    return html`<span class=${`glib-chip ${size}`} .style=${`--chip-bg: hsl(${hue} 18% 34%); --chip-fg: rgb(255 255 255 / 0.9)`} aria-hidden="true">${initials(g.name)}${img
      ? html`<img src=${img} alt="" loading="lazy" decoding="async" draggable="false" @error=${(/** @type {Event} */ e) => /** @type {HTMLElement} */ (e.target).remove()}>` : nothing}</span>`;
  }

  /** The words of a game's lighting mark ('' none). @param {LibraryGame} g */
  lightingText(g) {
    const l = g.lighting;
    if (!l || l.canAdd) return '';
    const st = stateWords(l.state);
    if (st) return t('markLightingState', { state: st });
    return l.reactions ? t('markLightingOn', { n: l.reactions }) : t('markLightingAdded');
  }

  /** The words of a game's automatic profile mark ('' none). @param {LibraryGame} g */
  profileText(g) {
    if (!g.profile.rules.length) return '';
    if (g.profile.profile === '') return t('markPauses');
    return t('markProfile', { name: g.profile.profile ?? t('ruleOff') });
  }

  /** The words of a game's on-screen display mark ('' none). @param {LibraryGame} g */
  osdText(g) {
    return g.osd.length ? t('markOsd', { what: g.osd.map((o) => this.osdWords(o)).join('; ') }) : '';
  }

  /** One thing the on-screen display does over a game, in words. @param {import('../lib/game-library.js').OsdRule} o */
  osdWords(o) {
    if (o.kind === 'display') return o.when === 'only' ? t('displayOnly') : t('displayNever');
    const when = `${o.when === 'only' ? t('onlyOver') : t('neverOver')}${o.enabled ? '' : `, ${t('itemOff')}`}`;
    return `${o.name} (${t('osdItem', { kind: o.kind === 'group' ? t('group') : t('layer'), when })})`;
  }

  /**
   * A mark: its icon in its fixed place, named in words (a tooltip and for
   * screen readers); an empty place when nothing is set.
   * @param {string} part @param {string} name @param {string} text @param {string} [tone]
   */
  mark(part, name, text, tone = '') {
    if (!text) return html`<span class="glib-mark is-none" data-mark=${part}></span>`;
    return html`<span class=${`glib-mark ${tone ? `is-${tone}` : ''}`} data-mark=${part} role="img" aria-label=${text} title=${text}>${icon(name)}</span>`;
  }

  /** The lighting's place: Add, or its mark. @param {LibraryGame} g */
  lightingPlace(g) {
    const l = g.lighting;
    if (l?.canAdd) {
      const here = onThisPc();
      return html`<cd-button class="glib-add" small icon="plus" label=${t('add')} full-label=${t('addName', { name: g.name })}
        ?disabled=${!here} title=${here ? nothing : onlyHere()}
        @click=${(/** @type {any} */ e) => addGame(l.game, e.currentTarget, () => this.loadAll())}></cd-button>`;
    }
    const text = this.lightingText(g);
    if (!l || !text) return nothing;
    return this.mark('lighting', 'lighting', text, stateKind(l.state) || (l.reactions ? 'on' : l.state === 'off' ? 'off' : ''));
  }

  /** What a tile's link says for screen readers. @param {LibraryGame} g */
  label(g) {
    const state = g.front ? t('front') : g.running ? t('running') : '';
    return [g.name, placeOf(g), state].filter(Boolean).join(', ');
  }

  /** A game's menu: open its sheet, its page; Add. One without a program has only its page. @param {LibraryGame} g */
  actions(g) {
    return {
      name: g.name,
      items: () => [
        { label: t('open'), icon: 'games', href: sheetHref(g) },
        ...(g.game && g.process ? [{ label: t('openPage'), icon: 'external', href: `#/games/${enc(g.game.id)}` }] : []),
        ...(g.lighting?.canAdd ? [{
          label: t('add'), icon: 'plus', disabled: !onThisPc(),
          run: () => /** @type {HTMLElement | null} */ (this.querySelector(`.glib-tile[data-game="${CSS.escape(g.key)}"] .glib-add`))?.click(),
        }] : []),
      ],
    };
  }

  /** @param {LibraryGame} g */
  tile(g) {
    const open = this.openKey === g.key;
    const st = g.front ? t('front') : g.running ? t('running') : stateWords(g.lighting?.state === 'running' ? null : g.lighting?.state);
    const kind = g.running ? 'run' : stateKind(g.lighting?.state);
    return html`<div class=${['glib-tile', open && 'is-open', g.running && 'is-running'].filter(Boolean).join(' ')} role="listitem" data-game=${g.key}
        ${ref((el) => { if (el) setActions(el, this.actions(g)); })}
        @click=${(/** @type {MouseEvent} */ e) => this.tileClick(e)}>
      <a class="glib-link" href=${sheetHref(g)} aria-label=${this.label(g)} aria-current=${open ? 'true' : nothing} title=${g.name}
        @click=${(/** @type {MouseEvent} */ e) => this.linkClick(e, g)}></a>
      ${this.chip(g)}
      <span class="glib-text">
        <span class="glib-line"><span class="glib-name" aria-hidden="true">${g.name}</span><span class="glib-top">${this.lightingPlace(g)}</span></span>
        <span class="glib-line">
          <span class="glib-sub" aria-hidden="true">${st ? html`<span class=${`glib-state ${kind}`}>${st}</span>` : nothing}<span class="glib-store">${placeOf(g)}</span></span>
          <span class="glib-marks">
            ${this.mark('profile', 'profiles', this.profileText(g), g.profile.profile === null ? 'off' : '')}
            ${this.mark('osd', 'osd', this.osdText(g))}
            ${this.mark('sound', 'audio', g.sound ? t('markSound') : '')}
          </span>
        </span>
      </span>
    </div>`;
  }

  /** A click on a tile but not on its controls opens it, as its link does. @param {MouseEvent} e */
  tileClick(e) {
    const target = /** @type {Element} */ (e.target);
    if (target.closest('a, button, cd-button')) return;
    /** @type {HTMLElement | null} */ (/** @type {Element} */ (e.currentTarget).querySelector('.glib-link'))?.click();
  }

  /**
   * A tile's link: its sheet's address. With a sheet open the address is
   * replaced, so Back closes the sheet rather than going through every game
   * looked at; the open game's tile closes it. A game without a program goes to
   * its page.
   * @param {MouseEvent} e @param {LibraryGame} g
   */
  linkClick(e, g) {
    if (!g.process || e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey || !this.openKey) return;
    e.preventDefault();
    if (this.openKey === g.key) this.onClose();
    else location.replace(sheetHref(g));
  }

  /** @param {any} g  a game Candela can follow, not on this PC */
  row(g) {
    const href = `#/games/${enc(g.id)}`;
    const here = onThisPc();
    return html`<li class="glib-row" data-game=${g.id} ${ref((el) => {
      if (el) setActions(el, { name: g.name || g.id, items: () => [
        { label: t('open'), icon: 'games', href },
        { label: t('openWindow'), icon: 'external', run: () => { window.open(new URL(href, location.href).href, '_blank', 'noopener'); } },
        ...(g.source === 'module' || g.source === 'template' ? [{ label: t('add'), icon: 'plus', disabled: !here, run: () => /** @type {HTMLElement | null} */ (el.querySelector('.glib-add'))?.click() }] : []),
      ] });
    })}>
      <a class="glib-row-name" href=${href}>${g.name || g.id}</a>
      <span class="glib-row-src">${g.source === 'builtin' || g.source === 'adapter' ? t('added') : sourceWords(g.source)}</span>
      ${g.source === 'module' || g.source === 'template'
        ? html`<cd-button class="glib-add" small icon="plus" label=${t('add')} full-label=${t('addName', { name: g.name || g.id })} ?disabled=${!here}
            title=${here ? nothing : onlyHere()} @click=${(/** @type {any} */ e) => addGame(g, e.currentTarget, () => this.loadAll())}></cd-button>`
        : nothing}
    </li>`;
  }

  /* The sheet */

  /**
   * A part of the sheet: its name and help, where it is set, its value and tools.
   * @param {string} part @param {string} name @param {string} help @param {unknown} value
   * @param {{ href?: string, tools?: unknown }} [o]
   */
  part(part, name, help, value, { href = '', tools = nothing } = {}) {
    return html`<section class="gls-part" data-part=${part}>
      <div class="gls-head">
        <h3>${name}</h3>
        ${help ? html`<cd-help label=${name} .text=${help}></cd-help>` : nothing}
        ${href ? html`<a class="icon-btn sm gls-go" href=${href} aria-label=${t('goTo', { what: name })} title=${t('goTo', { what: name })}>${icon('chev')}</a>` : nothing}
      </div>
      <div class="gls-body"><div class="gls-value">${value}</div>${tools}</div>
    </section>`;
  }

  /** @param {LibraryGame} g */
  lightingPart(g) {
    const here = onThisPc();
    const l = g.lighting;
    if (!l) {
      return this.part('lighting', t('markLighting'), t('lightingHelp'), html`<span class="gls-faint">${t('notAvailable')}</span>`, {
        tools: html`<cd-button small ghost icon="plus" label=${t('ownSource')} ?disabled=${!here} title=${here ? nothing : onlyHere()}
          @click=${() => newDataSource({ onSaved: (id) => { location.hash = `#/games/${enc(id || '')}`; } })}></cd-button>`,
      });
    }
    const page = `#/games/${enc(l.game.id)}`;
    if (l.canAdd) {
      return this.part('lighting', t('markLighting'), t('lightingHelp'),
        html`<span>${t('notAdded')}</span><span class="gls-sub">${sourceWords(l.game.source)}</span>`, {
          href: page,
          tools: html`<cd-button class="glib-add" small primary icon="plus" label=${t('add')} full-label=${t('addName', { name: g.name })} ?disabled=${!here}
            title=${here ? nothing : onlyHere()} @click=${(/** @type {any} */ e) => addGame(l.game, e.currentTarget, () => this.loadAll())}></cd-button>`,
        });
    }
    const st = stateWords(l.state);
    const profile = store.profile?.active || '';
    return this.part('lighting', t('markLighting'), t('lightingHelp'),
      html`<span class=${`gls-state ${stateKind(l.state)}`}>${st || t('added')}</span>
        ${this.reactions && profile ? html`<span class="gls-sub">${t('reactionsIn', { n: l.reactions, profile })}</span>` : nothing}`, {
        href: page,
        tools: html`<cd-button small icon="games" label=${t('gamePage')} full-label=${t('gamePageOf', { name: g.name })} href=${page}></cd-button>`,
      });
  }

  /** @param {LibraryGame} g */
  profilePart(g) {
    const names = store.profileNames?.length ? store.profileNames : [];
    const p = g.profile;
    let value;
    if (p.simple && onThisPc()) {
      const current = p.profile ?? '';
      const options = [{ value: '', label: t('noProfile') }, ...names.map((/** @type {string} */ n) => ({ value: n, label: n }))];
      if (current && !names.includes(current)) options.push({ value: current, label: current });
      value = html`<cd-select class="gls-profile" small hide-label label=${t('profileOf', { name: g.name })} .options=${options} .value=${live(current)}
        @change=${(/** @type {any} */ e) => this.setProfile(g, e.currentTarget.value)}></cd-select>`;
    } else if (p.rules.length) {
      value = html`<span>${p.profile === null ? t('ruleOff') : p.profile || t('pausesOnly')}</span>
        ${p.rules.length > 1 ? html`<span class="gls-sub">${t('severalRules', { n: p.rules.length })}</span>` : nothing}`;
    } else value = html`<span class="gls-faint">${t('noProfile')}</span>`;
    return this.part('profile', t('profile'), t('profileHelp'), value, { href: '#/profiles/automatic' });
  }

  /** @param {LibraryGame} g */
  osdPart(g) {
    const value = g.osd.length
      ? html`<ul class="gls-list">${g.osd.map((o) => html`<li>${o.kind === 'display'
        ? (o.when === 'only' ? t('displayOnly') : t('displayNever'))
        : html`<span>${o.name}</span><span class="gls-sub">${t('osdItem', { kind: o.kind === 'group' ? t('group') : t('layer'), when: o.when === 'only' ? t('onlyOver') : t('neverOver') })}${o.enabled ? '' : `, ${t('itemOff')}`}</span>`}</li>`)}</ul>`
      : html`<span class="gls-faint">${t('notSet')}</span>`;
    return this.part('osd', t('osd'), t('osdHelp'), value, { href: '#/osd' });
  }

  /** @param {LibraryGame} g */
  soundPart(g) {
    const r = g.sound;
    const preset = (/** @type {string} */ kind, /** @type {unknown} */ id) => (this.sound?.presets?.[kind] || []).find((/** @type {any} */ x) => x?.id === id)?.name || String(id);
    const lines = r ? [
      r.headphones ? t('headphones', { name: preset('headphones', r.headphones) }) : '',
      r.microphone ? t('microphone', { name: preset('microphone', r.microphone) }) : '',
      typeof r.chatmix === 'number' ? t('chatmix', { n: `${r.chatmix > 0 ? '+' : ''}${r.chatmix}` }) : '',
      r.output ? t('output') : '',
    ].filter(Boolean) : [];
    const value = r
      ? html`<ul class="gls-list">${lines.map((x) => html`<li>${x}</li>`)}</ul>${this.sound?.enabled === false ? html`<span class="gls-sub">${t('soundOff')}</span>` : nothing}`
      : html`<span class="gls-faint">${t('notSet')}</span>`;
    return this.part('sound', t('sound'), t('soundHelp'), value, { href: '#/audio/profiles' });
  }

  /** @param {LibraryGame | null} g @param {LibraryGame[]} all */
  sheetBody(g, all) {
    if (!g) return nothing;
    const state = g.front ? t('front') : g.running ? t('running') : '';
    /** @type {[string, unknown][]} */
    const facts = [[t('program'), html`<code>${g.process}</code>`]];
    if (g.programs.length > 1) facts.push([t('also'), g.programs.slice(1).join(', ')]);
    if (g.steamApp) facts.push([t('steamApp'), String(g.steamApp)]);
    return html`<div class="gls">
      <div class="gls-top" data-part="state">
        ${this.chip(g, 'lg')}
        <div class="gls-top-text">
          <span>${storeName(g.store)}</span>
          ${state ? html`<span class="glib-state run">${state}</span>` : nothing}
        </div>
      </div>
      ${this.lightingPart(g)}
      ${this.profilePart(g)}
      ${this.osdPart(g)}
      ${this.soundPart(g)}
      <cd-game-companions .game=${g} .games=${all}></cd-game-companions>
      <cd-game-sessions in-sheet .game=${g.process || ''}></cd-game-sessions>
      <dl class="gls-facts" data-part="details">${facts.map(([k, v]) => html`<dt>${k}</dt><dd>${v}</dd>`)}</dl>
    </div>`;
  }

  /** The sheet closed (×, Escape): its address goes; closed by the address, nothing more. */
  sheetClosed() {
    this.closest('.page')?.classList.remove('glib-sheet-open');
    if (this.openKey) this.onClose();
  }

  /**
   * A section of the library: its heading with how many, and its tiles.
   * @param {{ id: 'events' | 'others' | 'programs', games: LibraryGame[] }} s
   */
  section({ id, games }) {
    const name = { events: t('withEvents'), others: t('others'), programs: t('programs') }[id];
    return html`<section class="glib-section" data-section=${id}>
      <div class="glib-head">
        <h2 id=${`glib-${id}`}>${name}<span class="glib-count">${games.length}</span></h2>
        ${id === 'events' ? html`<cd-help label=${name} .text=${t('lightingHelp')}></cd-help>` : nothing}
      </div>
      <div class="glib-grid" role="list" aria-labelledby=${`glib-${id}`}>${repeat(games, (g) => g.key, (g) => this.tile(g))}</div>
    </section>`;
  }

  render() {
    if (this.programs === undefined || !this.catalog) return html`<p class="help">${t('loading')}</p>`;
    const all = this.games();
    const counts = filterCounts(all);
    const shown = filterLibrary(all, this._filter, this._query);
    const more = filterLibrary(/** @type {any} */ (notHere(this.catalog, all).map((g) => ({ ...g, programs: [g.process], game: g }))), 'all', this._query);
    const open = all.find((g) => g.process && g.key === this.openKey) || null;
    const looking = !!this.programs?.looking;
    const moreOpen = this._moreOpen ?? (!all.length && !looking);
    const label = { all: t('all'), lighting: t('lighting'), set: t('set') };
    const filters = FILTERS.map((f) => ({ value: f, label: t('filterCount', { what: label[f], n: counts[f] }) }));
    return html`
      <div class="glib-bar">
        ${all.length ? html`<cd-segmented small hide-label label=${t('filter')} .options=${filters} .value=${this._filter}
          @change=${(/** @type {any} */ e) => { this._filter = e.currentTarget.value; }}></cd-segmented>
        <cd-help label=${t('marksAbout')} .text=${t('marksHelp')}></cd-help>` : nothing}
        <label class="mod-search-box glib-search">${icon('search')}<input type="search" class="mod-search" placeholder=${t('search')} aria-label=${t('search')}
          autocomplete="off" .value=${live(this._query)} @input=${(/** @type {any} */ e) => { this._query = e.currentTarget.value; }}></label>
      </div>
      ${shown.length
        ? html`<div class="glib-sections" data-part="games">${repeat(librarySections(shown), (s) => s.id, (s) => this.section(s))}</div>`
        : html`<div class="glib-empty" data-part="empty">
            <span role="status">${all.length ? t('noMatch') : looking ? t('looking') : t('none')}</span>
          </div>`}
      ${more.length ? html`<details class="glib-more" data-part="not-here" .open=${live(moreOpen)}
          @toggle=${(/** @type {any} */ e) => { if (e.currentTarget.open !== moreOpen) this._moreOpen = e.currentTarget.open; }}>
          <summary>${icon('chev')}<span>${t('notHere')}</span><span class="glib-count">${more.length}</span></summary>
          <ul class="glib-rows">${repeat(more, (g) => /** @type {any} */ (g).game.id, (g) => this.row(/** @type {any} */ (g).game))}</ul>
        </details>` : nothing}
      <cd-sheet class="glib-sheet" heading=${open?.name || ''} .open=${live(!!open)}
        .body=${() => this.sheetBody(open, all)}
        @open=${() => this.closest('.page')?.classList.add('glib-sheet-open')}
        @close=${() => this.sheetClosed()}></cd-sheet>`;
  }

  updated() {
    // The address names a game that isn't here (gone, or a wrong link): back to the library.
    if (this.openKey && this.programs !== undefined && !this.programs?.looking && this.catalog && !this.games().some((g) => g.process && g.key === this.openKey)) {
      this.openKey = '';
      location.replace('#/games');
    }
  }
}
customElements.define('cd-games-library', CdGamesLibrary);

/* ─── The events: the recent ones, and a test event from the ⋯ menu ─── */

/** @param {any} entry @param {boolean} [fresh] */
function eventLogRow(entry, fresh = false) {
  const ev = entry.event || {};
  const at = num(entry.at_s);
  const time = serviceTime(at);
  const reactions = num(entry.reactions);
  return h('tr', { class: fresh ? 'fresh' : null },
    h('td', { class: 't', title: t('afterStart', { s: fmtFixed(at, 1) }) }, time ? fmtClock(time) : t('seconds', { s: fmtFixed(at, 1) })),
    h('td', {}, h('div', { class: 'ev' }, ev.name || '?'), ev.text ? h('div', { class: 'sig-desc' }, ev.text) : null),
    h('td', { class: 'num' }, typeof ev.value === 'number' ? fmtNum(ev.value, 3) : ''),
    h('td', { class: 'num', title: t('startedTitle') }, reactions ? t('reactions', { n: reactions }) : h('span', { class: 'faint' }, t('reactions', { n: 0 }))));
}

/** The recent events: a table, the newest first. @param {AbortSignal} signal */
function recentEvents(signal) {
  const logBody = h('tbody');
  const logEmpty = h('p', { class: 'help glib-events-empty' }, t('noneYet'));
  const logTable = h('table', { class: 'table log-table' },
    h('thead', {}, h('tr', {}, h('th', {}, t('time')), h('th', {}, t('event')), h('th', { class: 'num' }, t('value')), h('th', { class: 'num' }, t('started')))),
    logBody);
  const el = h('section', { class: 'panel glib-events', 'data-part': 'recent-events' },
    h('div', { class: 'panel-head' }, h('h2', {}, t('recent')), logEmpty),
    h('div', { class: 'log-scroll' }, logTable));
  const shown = (/** @type {boolean} */ any) => {
    logEmpty.hidden = any;
    logTable.hidden = !any;
    el.classList.toggle('is-empty', !any);
  };
  const renderLog = () => {
    fill(logBody, ...store.events.slice(0, 200).map((/** @type {any} */ e) => eventLogRow(e)));
    shown(store.events.length > 0);
  };
  on('event', (/** @type {any} */ entry) => {
    logBody.prepend(eventLogRow(entry, true));
    while (logBody.children.length > 200) logBody.lastElementChild?.remove();
    shown(true);
  }, signal);
  renderLog();
  return { el, renderLog };
}

/** Seeds the event log from `/api/games` once per visit of the website. @param {any} d @param {() => void} renderLog */
function seedEvents(d, renderLog) {
  if (store.eventsSeeded || !Array.isArray(d?.recent_events)) return;
  const key = (/** @type {any} */ e) => `${e.at_s}|${e.event?.name}`;
  const seen = new Set(store.events.map(key));
  const older = d.recent_events.filter((/** @type {any} */ e) => isObj(e) && !seen.has(key(e))).reverse();
  store.events = store.events.concat(older).sort((/** @type {any} */ a, /** @type {any} */ b) => num(b.at_s) - num(a.at_s)).slice(0, 200);
  store.eventsSeeded = true;
  renderLog();
}

/** The test event form, for people writing reactions or data sources: any name, a value and a text. @param {() => any[]} gamesRef */
function openTestEvent(gamesRef) {
  const listId = uid('ev-names');
  const nameId = uid('ev-name');
  const names = gamesRef().flatMap((g) => (g.events || []).map((/** @type {any} */ e) => ({ value: String(e.name).includes('.') ? e.name : `${g.id}.${e.name}`, about: eventDescription(e.description) })));
  let name = '';
  let value = 1;
  let text = '';
  const send = async () => {
    const event = name.trim();
    if (!event) { document.getElementById(nameId)?.focus(); return; }
    await /** @type {any} */ (dlg.querySelector('[data-role="send"]')).run(async () => {
      try {
        /** @type {any} */
        const body = { name: event, value };
        if (text.trim()) body.text = text.trim();
        await api.post('/api/events', body);
        toast(t('sent', { name: event }), { kind: 'ok', timeout: 1800 });
      } catch (err) { reportError(err, t('sendFailed')); }
    });
  };
  const dlg = openDialog({
    heading: t('testTitle'),
    size: 'm',
    submit: send,
    body: html`<cd-form>
      <cd-form-row label=${t('eventName')} control-id=${nameId} .content=${html`<input autofocus id=${nameId} type="text" placeholder=${'game.event'} list=${listId} required autocomplete="off" spellcheck="false"
        @input=${(/** @type {any} */ e) => { name = e.target.value; }}><datalist id=${listId}>${names.map((n) => html`<option value=${n.value}>${n.about}</option>`)}</datalist>`}></cd-form-row>
      <cd-slider layout="row" label=${t('value')} help=${t('valueHelp')} min="0" max="1" step="0.01" .value=${value} @change=${(/** @type {any} */ e) => { value = e.target.value; }}></cd-slider>
      <cd-input layout="row" label=${t('text')} placeholder=${t('optional')} maxlength="200" @input=${(/** @type {any} */ e) => { text = e.target.value ?? ''; }}></cd-input>
    </cd-form>`,
    footer: html`<cd-button label=${t('close')} @click=${() => dlg.tryClose()}></cd-button>
      <cd-button data-role="send" type="submit" primary icon="bolt" label=${t('send')}></cd-button>`,
  });
  return dlg;
}

/* ─── The page ─── */

/**
 * The library page: its head (Look again, Game lighting, ⋯), the library and the
 * recent events. `rest` is the address after `#/games/`: `this-pc/<program>`
 * opens that game's sheet. Returns `update(rest)` for the next address of the
 * same view.
 * @param {HTMLElement} root @param {AbortSignal} signal @param {string[]} rest
 */
export function libraryPage(root, signal, rest = []) {
  /** `GET /api/games`'s games, for the test event's names. @type {any[]} */
  let games = [];
  const lib = /** @type {CdGamesLibrary} */ (document.createElement('cd-games-library'));
  const moreBtn = iconBtn('more', t('more'), () => dataSourcesMenu(moreBtn, {
    onAdded: (id) => {
      if (id) { location.hash = `#/games/${enc(id)}`; return; }
      lib.loadAll();
    },
    more: [...companionsEntry(), { label: t('testEvent'), detail: t('testEventDetail'), icon: 'bolt', onSelect: () => openTestEvent(() => games) }],
  }), { size: 'md' });
  moreBtn.setAttribute('aria-haspopup', 'menu');
  moreBtn.setAttribute('aria-expanded', 'false');
  const look = /** @type {any} */ (document.createElement('cd-button'));
  look.label = t('lookAgain');
  look.icon = 'refresh';
  look.title = t('lookAgainTitle');
  look.busyLabel = t('looking');
  look.addEventListener('click', () => look.run(() => lib.lookAgain()));
  const head = pageHead(t('title'), '', [look, lightingButton(), moreBtn]);
  const events = recentEvents(signal);
  root.append(head.el, lib, events.el);

  /** Whether the open sheet's address was added to the history here, so closing it goes Back. */
  let pushed = false;
  lib.onClose = () => {
    if (pushed) { pushed = false; history.back(); } else location.replace('#/games');
  };
  /** @param {string[]} r */
  const show = (r, navigated) => {
    const key = sheetOf(r);
    if (!key) pushed = false;
    else if (!lib.openKey) pushed = navigated;
    lib.openKey = key;
  };
  show(rest, false);

  async function refreshGames() {
    let d;
    try { d = await api.get('/api/games'); } catch { return; }
    if (signal.aborted) return;
    games = Array.isArray(d?.games) ? d.games : [];
    seedEvents(d, events.renderLog);
    lib.setLive(games);
  }
  poll(refreshGames, 3000, signal);
  signal.addEventListener('abort', () => lib.remove(), { once: true });
  return { update: (/** @type {string[]} */ r) => show(r || [], true) };
}
