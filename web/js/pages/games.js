// Games page: the library of the games on this PC is games-library.js; here is
// the page of each game Candela can follow (`#/games/<id>`: its state, live
// values, signals, events, reactions, settings and data source). The data sources
// are adapters.js, the "Game lighting" menu games-integrations.js.

import { clamp, enc, isObj, num } from '../lib/util.js';
import { fmtFixed, fmtNum, fmtValue, humanize } from '../lib/format.js';
import { valueName } from '../lib/reading-names.js';
import {
  api, apiMaybe, btn, busy, emit, fill, h, icon, iconBtn, LONG_TIMEOUT, on, PAGES, reportError, store, toast,
} from '../core.js';
import {
  badge, confirmDialog, copyBtn, emptyState, note, pageHead, panel, poll,
} from '../ui.js';
import { loadProfiles, onThisPc, refreshStatus } from '../shell.js';
import {
  dataSourcePanel, deleteDataSource, editDataSource, onlyHere, shareDataSource,
} from './adapters.js';
import { gameIcon, hasGameSettings, loadCatalog, openGameSettings } from './game-settings.js';
import './game-sessions.js';
import { addFromTemplate, installGameModule, libraryPage } from './games-library.js';
import { limitsFor } from '../lib/wt-overspeed.js';
import { overgPanel, overspeedPanel } from './wt-overspeed.js';
import { describeTemplate, WAITING_KINDS } from '../lib/adapters.js';
import {
  applyPack, countOn, eventText, gameLayers, initials, isHere, lookFor, lookOf, looksFor, orderEvents, PACKS, packOf, programKey, setLook, setOn, setTints,
  shownReaction, SHEET_PART, SOURCE_TEXT, STATE_TEXT, tileState, tintsOn, undoGame, undoTints,
} from '../lib/game-library.js';
import { isMakerId } from '../lib/maker-games.js';
import { colourName, reactionLine } from '../lib/effect-words.js';
import { eventDescription } from '../lib/event-words.js';
import { guideText } from '../lib/guide-words.js';
import { moduleAbout } from '../lib/module-words.js';
import { loadArea } from '../language.js';
import { messages } from '../lib/i18n.js';
import { byName, mergeList, saveMerged } from '../lib/list-change.js';
import { hidePrivate } from '../kit/secret.js';
import { CdElement, icon as litIcon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import '../kit/button.js';
import '../kit/help.js';
import '../kit/select.js';
import '../kit/swatches.js';
import '../kit/switch.js';
import './game-effects/card.js';
import './game-effects/effect-page.js';
import './game-effects/event-page.js';
import './game-effects/maker-page.js';

const tr = messages('games.page', {
  rangeOf: '{from} to {to}',
  onThisPc: 'On this PC',
  notFoundOnThisPc: 'Not found on this PC',
  askRemove: 'Remove {name}?',
  removeText: 'Candela stops following {name}: no more signals or events from it, and its settings are hidden (they are kept, should you add it again). Reactions to its events stay in your profiles.',
  remove: 'Remove',
  removed: '{name} is removed',
  removeFailed: 'Couldn’t remove {name}',
  removing: 'Removing…',
  settings: 'Settings',
  live: 'Live',
  startWithIntro: 'Signals and events start with ',
  liveValues: 'Live values',
  signalsN: 'Signals ({n})',
  signal: 'Signal',
  unit: 'Unit',
  typicalRange: 'Typical range',
  noSignals: 'No signals.',
  eventsN: 'Events ({n})',
  sendTest: 'Send {name} as a test',
  testText: 'Test from the website',
  sent: 'Sent {name}',
  sendFailed: 'Couldn’t send the event',
  noEvents: 'No events.',
  running: 'Running',
  waitingForData: 'Waiting for data',
  notRunning: 'Not running',
  inAMatch: 'In a match',
  inMenus: 'In menus',
  noValuesRightNow: 'No values right now.',
  valuesAppearWhileTheGame: 'Values appear while the game runs.',
  testFailed: 'Couldn’t send the test event',
  settingUp: 'Setting up {name}',
  whatItAsksFor: 'What it asks for:',
  copy: 'Copy',
  copiedTheTextForThe: 'Copied the text for the game',
  fileInEditor: 'The file shows here, with this PC’s push token in it, once the game is added.',
  games: 'Games',
  game: 'Game',
  loading: 'Loading…',
  loadFailed: 'Couldn’t load the games: {message}',
  noSuchGame: 'No such game',
  unknownGame: 'Candela knows no game “{id}”.',
  allGames: 'All games',
  tabTitle: '{name} – Games – Candela',
  addName: 'Add {name}',
  adding: 'Adding…',
  fromTemplate: 'Make a data source for {name} from its template',
  editDataSource: 'Edit data source',
  delete: 'Delete',
  addIntro: 'Add it and Candela follows {name} while it runs.',
  nothingOfItRunsUntil: 'Nothing of it runs until it is added.',
  addingItMakesAData: 'Adding it makes a data source of your own from Candela’s template.',
  badFile: 'Candela can’t use this data source’s file. ',
  mendIt: ' Edit it to mend it.',
  ownOff: 'Your own data sources are turned off, so Candela doesn’t follow this game. ',
  turnThemOnInSettings: 'Turn them on in Settings',
  noName: 'Your in-game name isn’t set. ',
  noNameText: 'Without it Candela can’t tell your kills and deaths from other players’. Enter it in Settings, or let Candela read it from the game’s log files.',
  sourceOff: 'This data source is switched off in its file ("enabled": false), so Candela doesn’t look for the game.',
  gameOff: '{name} is switched off: Candela doesn’t look for the game.',
  liveValuesShowHereOnce: 'Live values show here once it starts.',
  details: 'Details',
  installed: 'Installed',
  notFound: 'Not found',
  comesFrom: 'Comes from',
  program: 'Program',
  steamApp: 'Steam app',
  signalsAndEvents: 'Signals and events',
  startWith: 'Start with ',
  picturesFromSteamsOwnFiles: 'Pictures from Steam’s own files on this PC.',
});

/* ═════════════════════════════ Games ═════════════════════════════ */

/* ─── Art: the banner from Steam's cache on this PC, else drawn ─── */

/** Whether game `g` is on this PC (`isHere`), in words; null for one whose data source names no program to look for. @param {any} g @param {boolean} running */
const placeText = (g, running) => (!g.process && !g.installed ? null : isHere(g, running) ? tr('onThisPc') : tr('notFoundOnThisPc'));

/**
 * The top of a game's page: Steam's wide picture with the game's logo when Steam
 * keeps one on this PC, else just a small chip (its icon or initials) beside the
 * facts; the name is the page's title.
 */
function heroArt(g, running) {
  const drawn = () => h('div', { class: 'ghero-mini', 'data-part': 'game-chip' }, gameChip(g, 'lg'),
    h('span', { class: 'ghero-mini-text' }, [placeText(g, running), SOURCE_TEXT[g.source] || null].filter(Boolean).join(' · ')));
  if (typeof g.hero !== 'string' || !g.hero.startsWith('/api/games/art/')) return drawn();
  const img = h('img', { class: 'ghero-img', src: g.hero, alt: '', decoding: 'async', draggable: 'false' });
  const logo = typeof g.logo === 'string' && g.logo.startsWith('/api/games/art/')
    ? h('img', { class: 'ghero-logo', src: g.logo, alt: g.name || g.id, decoding: 'async', draggable: 'false' })
    : null;
  const box = h('div', { class: 'ghero' }, img, logo);
  img.addEventListener('error', () => box.replaceWith(drawn()), { once: true });
  logo?.addEventListener('error', () => logo.remove(), { once: true });
  return box;
}

/** A small chip for a game: its own icon from its program file, else its initials. @param {any} g @param {'sm' | 'lg'} [size] */
function gameChip(g, size = 'sm') {
  if (typeof g.icon === 'string' && g.icon.startsWith('/api/games/icons/')) return gameIcon(g.icon, { size });
  return h('span', { class: `game-ico ${size} ggame-chip`, 'aria-hidden': 'true' }, initials(g.name || g.id));
}

/* ─── Removing a game ─── */

/** Removes the optional module of game `g`, after asking. Resolves to whether it did. */
async function removeGameModule(g, button) {
  const yes = await confirmDialog({
    title: tr('askRemove', { name: g.name }),
    message: tr('removeText', { name: g.name }),
    confirm: tr('remove'),
  });
  if (!yes) return false;
  let ok = false;
  await busy(button, async () => {
    try {
      await api.put(`/api/modules/${enc(g.module)}`, { installed: false }, { timeout: LONG_TIMEOUT });
      toast(tr('removed', { name: g.name }), { kind: 'ok' });
      emit('modules-changed', { id: g.module, installed: false });
      refreshStatus().catch(() => {});
      ok = true;
    } catch (e) { reportError(e, tr('removeFailed', { name: g.name })); }
  }, tr('removing'));
  return ok;
}

/* ─── A running integration: live values, signals, events ─── */

/**
 * A game's integration as a card: its status, live values, signals and events.
 * Returns the element and `update(game)` for the next `/api/games` answer.
 */
function gameCard(g, { iconSrc, title = true, onSaved } = {}) {
  const status = h('div', { class: 'game-status' });
  const valuesBox = h('div', { class: 'values' });
  const signals = Array.isArray(g.signals) ? g.signals : [];
  const events = Array.isArray(g.events) ? g.events : [];
  const settingsBtn = title && hasGameSettings(g.id) ? btn(tr('settings'), () => openGameSettings(g.id, { name: g.name || g.id, onSaved }), { sm: true, icon: 'sliders' }) : null;
  const el = h('article', { class: 'card game-card' },
    h('header', { class: 'card-head' },
      title ? h('span', { class: 'game-card-ico' }, gameIcon(iconSrc)) : null,
      h('div', { class: 'card-title' }, title ? h('h2', { class: 'dev-name' }, g.name || g.id) : h('h2', { class: 'dev-name' }, tr('live')), h('div', { class: 'meta' }, h('span', {}, tr('startWithIntro'), h('code', {}, `${g.id}.`)))),
      h('div', { class: 'game-card-tools' }, status, settingsBtn)),
    h('section', { class: 'card-sec' }, h('h3', {}, tr('liveValues')), valuesBox),
    h('section', { class: 'card-sec' }, h('details', { class: 'more' }, h('summary', {}, icon('chev'), tr('signalsN', { n: signals.length })),
      h('div', { class: 'more-body' }, signals.length ? h('div', { class: 'table-wrap' }, h('table', { class: 'table' },
        h('thead', {}, h('tr', {}, h('th', {}, tr('signal')), h('th', {}, tr('unit')), h('th', { class: 'num' }, tr('typicalRange')))),
        h('tbody', {}, signals.map((s) => h('tr', {}, h('td', {}, h('div', { class: 'sig-name' }, s.name), s.description ? h('div', { class: 'sig-desc' }, valueName(s.description)) : null), h('td', {}, s.unit || ''), h('td', { class: 'num' }, Array.isArray(s.range) ? tr('rangeOf', { from: fmtNum(s.range[0]), to: fmtNum(s.range[1]) }) : '')))))) : h('p', { class: 'help' }, tr('noSignals'))))),
    h('section', { class: 'card-sec' }, h('details', { class: 'more' }, h('summary', {}, icon('chev'), tr('eventsN', { n: events.length })),
      h('div', { class: 'more-body' }, events.length ? h('ul', { class: 'ev-list' }, events.map((e) => {
        const full = String(e.name).includes('.') ? e.name : `${g.id}.${e.name}`;
        return h('li', {}, h('span', { class: 'sig-name' }, full), h('span', { class: 'sig-desc' }, eventDescription(e.description)),
          iconBtn('bolt', tr('sendTest', { name: full }), async () => {
            try { await api.post('/api/events', { name: full, value: 1, text: tr('testText') }); toast(tr('sent', { name: full }), { kind: 'ok', timeout: 1800 }); } catch (err) { reportError(err, tr('sendFailed')); }
          }));
      })) : h('p', { class: 'help' }, tr('noEvents'))))));
  const update = (game) => {
    const st = game.status || {};
    fill(status,
      badge(st.running ? tr('running') : WAITING_KINDS.has(game.kind) ? tr('waitingForData') : tr('notRunning'), st.running ? 'ok' : ''),
      st.running ? badge(st.in_match ? tr('inAMatch') : tr('inMenus'), st.in_match ? 'ok' : '', { plain: !st.in_match }) : null,
      st.detail ? h('span', { class: 'help' }, st.detail) : null);
    const values = isObj(game.values) ? game.values : {};
    const keys = Object.keys(values);
    if (!keys.length) { fill(valuesBox, h('p', { class: 'help' }, st.running ? tr('noValuesRightNow') : tr('valuesAppearWhileTheGame'))); return; }
    const sigs = new Map((game.signals || []).map((s) => [s.name, s]));
    fill(valuesBox, h('div', { class: 'table-wrap' }, h('table', { class: 'table' }, h('tbody', {}, keys.sort().map((k) => {
      const s = sigs.get(k);
      const v = values[k];
      const [lo, hi] = Array.isArray(s?.range) ? s.range : [0, 1];
      const p = clamp((num(v) - lo) / ((hi - lo) || 1), 0, 1);
      return h('tr', {},
        h('td', {}, h('div', { class: 'sig-name' }, k), s?.description ? h('div', { class: 'sig-desc' }, valueName(s.description)) : null),
        // "772 km/h", "2129 m": no decimals from 100 on, and the unit apart as on the other pages.
        h('td', { class: 'num' }, Math.abs(num(v)) >= 100 ? fmtFixed(num(v), 0) : fmtValue(num(v), s?.unit), s?.unit ? h('span', { class: 'unit' }, s.unit) : null),
        h('td', {}, h('div', { class: 'range-bar', 'aria-hidden': 'true' }, h('span', { style: { width: `${p * 100}%` } }))));
    })))));
  };
  update(g);
  return { el, update };
}

/* ─── Lights when things happen: the reactions to a game's events ───
   On a game's page, what the lights do when the game sends an event, in one
   profile. A pack for the whole game (Off, Subtle, Recommended, Intense: the
   presets in lib/game-library.js) as one choice, then each event the game sends
   as a row: on or off, its look as a small swatch that plays, a few looks to
   choose from, Try it, and a link to fine-tune it in Lighting › Effects. The
   layers that follow the game (Minecraft's Nether, water, fire) are one more row
   with a switch; the pack Off turns them off too, another one on again.

   The reactions are a profile's (`GET`/`PUT /api/profiles/{name}`, the running
   one unless another is chosen); only those whose event starts with the game's
   id are changed, in the profile as it is right then (lib/list-change.js). A
   pack offers Undo, which puts the game's reactions back as they were. */

const rx = messages('games.reactions', {
  heading: 'Lights when things happen',
  help: 'A reaction is a short animation over every other effect when the game sends an event: a ring when you score, a red flash when you are hit. Reactions belong to a profile, so a profile for playing can react while your everyday one stays calm. The packs make ordinary reactions: Lighting › Effects (“When something happens”) has a row for the game with the same packs, and changes each reaction’s colours, timing and devices.',
  profile: 'The profile whose reactions these are',
  inProfile: 'In the profile',
  runningNow: '{profile} (running now)',
  notRunning: '{profile} doesn’t run now ({active} does): these reactions play once it does. Try it plays the running profile’s.',
  packs: 'Reactions to {game}',
  own: 'Your own mix: some reactions differ from every pack. Choosing a pack replaces them, with Undo.',
  nothing: 'Nothing happens',
  off: 'Off',
  ownLook: 'Your own: {line}',
  tints: 'Colours while something lasts',
  holds: 'Stays lit as long as it lasts',
  repeats: 'Keeps going as long as it lasts',
  scale: 'Stronger when worse',
  try: 'Try it',
  tryLabel: 'Try it: {what}',
  fineTune: 'Fine-tune in Lighting',
  fineTuneOne: 'Fine-tune in Lighting: {what}',
  edit: 'Edit the lights',
  editOne: 'Edit the lights for {what}',
  look: 'Look for: {what}',
  use: 'React to: {what}',
  loading: 'Loading the reactions…',
  failed: 'Couldn’t load the reactions: {why}',
  noEvents: 'No events from {game} yet: they are known once its data source runs.',
  sent: 'Sent {name}',
  applied: '{game}: {pack} reactions in {profile}',
  turnedOff: '{game} no longer moves the lights in {profile}',
  undone: 'Put back as it was',
  saveFailed: 'Couldn’t change the reactions',
  footer: 'Reactions play over every device with lighting. Their colours, timing and devices are in ',
  lighting: 'Lighting › Effects',
  count: { one: '{lit} of {n} event lights up', other: '{lit} of {n} events light up' },
  reactionsOn: { one: '{n} reaction on', other: '{n} reactions on' },
  events: '{game} events',
  eventCount: { one: '{n} event', other: '{n} events' },
  about: 'About {heading}',
});

/** Whether a game's rows of events are open, as this browser remembers it. */
const FOLDS = 'candela.gameEvents';
/** @param {string} game @returns {boolean | undefined} */
function foldOpen(game) {
  try { const v = JSON.parse(localStorage.getItem(FOLDS) ?? '{}')?.[game]; return typeof v === 'boolean' ? v : undefined; } catch { return undefined; }
}
/** @param {string} game @param {boolean} open */
function rememberFold(game, open) {
  try { localStorage.setItem(FOLDS, JSON.stringify({ ...JSON.parse(localStorage.getItem(FOLDS) ?? '{}'), [game]: open })); } catch { /* private mode */ }
}

/** A pack's look as a dot in its card. @typedef {{ name: string, color: string | null }} Dot */

/** A reaction's key among the profile's: its event (one without, all of it). @param {any} r */
const byEvent = (r) => (typeof r?.event === 'string' ? r.event : JSON.stringify(r));

/**
 * `game` (`{ id, name }`) and `events` (`[{ name, description }]`, names in full,
 * from `GET /api/games`) say what to show. It sends `reactions-changed` on the
 * page's bus after a change (War Thunder's overspeed panel looks again), and
 * loads again on one from elsewhere.
 */
export class CdGameReactions extends CdElement {
  static properties = {
    game: { attribute: false },
    events: { attribute: false },
    _profile: { state: true },
    _scene: { state: true },
    _error: { state: true },
    _busy: { state: true },
  };

  constructor() {
    super();
    /** @type {{ id: string, name: string }} */
    this.game = { id: '', name: '' };
    /** Null until the game's events are known. @type {{ name: string, description?: string }[] | null} */
    this.events = null;
    /** The profile chosen here; null follows the running one. @type {string | null} */
    this.chosen = null;
    /** The profile shown. @type {string} */
    this._profile = '';
    /** Its scene as the service has it (null: not loaded yet). @type {any} */
    this._scene = null;
    /** @type {string} */
    this._error = '';
    this._busy = false;
    /** Changes wait for the one before: one at a time, in order. @type {Promise<unknown>} */
    this.queue = Promise.resolve();
    /** Which load is the latest. */
    this.loads = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'game-reactions';
    // Another profile runs: follow it unless one was chosen here.
    on('profile', () => { if (!this.chosen || !(store.profileNames || []).includes(this.chosen)) { this.chosen = null; this.load(); } else this.requestUpdate(); }, this.life);
    on('reactions-changed', (/** @type {any} */ d) => { if (d?.from !== this) this.load(); }, this.life);
    // Back from the background or a lost connection: what changed meanwhile.
    on('reconnected', () => this.load(), this.life);
    if (!store.profileNames?.length) loadProfiles().catch(() => {});
    this.load();
  }

  /** The running profile. */
  get active() {
    return store.profile?.active || store.status?.active_profile || '';
  }

  /** Loads the profile's scene (the chosen one, else the running one). */
  async load() {
    const n = ++this.loads;
    let name = this.chosen || this.active;
    try {
      if (!name) name = (await loadProfiles())?.active || '';
      const scene = await api.get(`/api/profiles/${enc(name)}`);
      if (n !== this.loads || !this.isConnected) return;
      this._profile = name;
      this._scene = isObj(scene) ? scene : {};
      this._error = '';
    } catch (e) {
      if (n !== this.loads) return;
      this._error = String(/** @type {any} */ (e)?.message || e);
    }
  }

  get reactions() {
    return Array.isArray(this._scene?.reactions) ? this._scene.reactions : [];
  }

  /** The profile's layers. */
  get layers() {
    return Array.isArray(this._scene?.layers) ? this._scene.layers : [];
  }

  /** The pack the game's lights are now ('' the user's own mix): Off only without its tints too. */
  get pack() {
    const pack = packOf(this.reactions, this.game.id, this.list);
    return pack === 'off' && tintsOn(this.layers, this.game.id) ? '' : pack;
  }

  /** The game's events, in the order reactions are added. */
  get list() {
    return orderEvents(this.game.id, this.events || []);
  }

  /**
   * Saves `next` as the profile's reactions, and `layers` as its layers when
   * given (after any change still on its way). Shows it at once; on failure it
   * says so and loads again. The profile is read again right before, and only
   * what changed here goes into it: lighting made meanwhile on the phone or in
   * another window stays.
   * @param {any[]} next @param {any[]} [layers]
   * @returns {Promise<boolean>}
   */
  save(next, layers) {
    const profile = this._profile;
    const was = this._scene;
    const scene = { ...was, reactions: next, ...(layers ? { layers } : {}) };
    this._scene = scene;
    const run = async () => {
      this._busy = true;
      try {
        const { next: saved } = await saveMerged({
          read: () => api.get(`/api/profiles/${enc(profile)}`),
          merge: (now) => ({
            ...now,
            reactions: mergeList(was?.reactions, next, now?.reactions, byEvent),
            ...(layers ? { layers: mergeList(was?.layers, layers, now?.layers, byName) } : {}),
          }),
          write: (body) => api.put(`/api/profiles/${enc(profile)}`, body),
        });
        // What the profile has now, unless a later change shows already.
        if (this._scene === scene && this._profile === profile) this._scene = saved;
        emit('reactions-changed', { from: this, profile });
        return true;
      } catch (e) {
        reportError(e, rx('saveFailed'));
        this.load();
        return false;
      } finally {
        this._busy = false;
      }
    };
    const p = this.queue.then(run, run);
    this.queue = p;
    return p;
  }

  /** @param {import('../lib/game-library.js').PackId} pack */
  async pick(pack) {
    const before = this.reactions;
    const next = applyPack(before, this.game.id, this.list, pack);
    // Off is every light of the game; coming back from it brings its tints back.
    const tints = this.layers;
    const nextTints = pack === 'off' ? setTints(tints, this.game.id, false) : this.pack === 'off' ? setTints(tints, this.game.id, true) : tints;
    if (JSON.stringify([next, nextTints]) === JSON.stringify([before, tints])) return;
    const profile = this._profile;
    const ok = await this.save(next, nextTints);
    if (!ok) return;
    this.playAll();
    const label = PACKS.find((p) => p.id === pack)?.label || pack;
    toast(pack === 'off' ? rx('turnedOff', { game: this.game.name, profile }) : rx('applied', { game: this.game.name, pack: label, profile }), {
      kind: 'ok',
      undo: async () => {
        // Back into the profile it was made in, whatever shows now.
        try {
          if (profile === this._profile) {
            const now = this._scene;
            await this.save(undoGame(Array.isArray(now?.reactions) ? now.reactions : [], before, this.game.id), undoTints(now?.layers, tints, this.game.id));
          } else {
            await saveMerged({
              read: () => api.get(`/api/profiles/${enc(profile)}`),
              merge: (now) => ({ ...now, reactions: undoGame(Array.isArray(now?.reactions) ? now.reactions : [], before, this.game.id), layers: undoTints(now?.layers, tints, this.game.id) }),
              write: (body) => api.put(`/api/profiles/${enc(profile)}`, body),
            });
            emit('reactions-changed', { profile });
          }
          toast(rx('undone'), { kind: 'ok', timeout: 1800 });
        } catch (e) { reportError(e, rx('saveFailed')); }
      },
    });
  }

  /** Plays every row's swatch that lights up (a pack was chosen). */
  playAll() {
    this.updateComplete.then(() => {
      for (const s of /** @type {NodeListOf<any>} */ (this.querySelectorAll('.grx-row:not(.is-none) cd-reaction-swatch'))) s.play();
    });
  }

  /** @param {Element} row */
  playRow(row) {
    this.updateComplete.then(() => /** @type {any} */ (row.querySelector('cd-reaction-swatch'))?.play());
  }

  /** @param {{ name: string, description?: string }} ev @param {Element} row */
  async tryIt(ev, row) {
    this.playRow(row);
    try {
      await this.queue;
      await api.post('/api/events', { name: ev.name, value: 1, text: tr('testText') });
      toast(rx('sent', { name: ev.name }), { kind: 'ok', timeout: 1800 });
    } catch (e) { reportError(e, tr('testFailed')); }
  }

  /** The look an event gets when it is switched on without one: Recommended's, else Intense's, else the first offered. @param {{ name: string, description?: string }} ev */
  defaultLook(ev) {
    return lookFor(this.game.id, ev, 'recommended') || lookFor(this.game.id, ev, 'intense') || looksFor(this.game.id, ev)[0];
  }

  /** @param {{ name: string, description?: string }} ev @param {boolean} v @param {Element} row */
  toggle(ev, v, row) {
    this.save(setOn(this.reactions, ev.name, v, this.defaultLook(ev)));
    if (v) this.playRow(row);
  }

  /** @param {{ name: string, description?: string }} ev @param {string} id @param {Element} row */
  choose(ev, id, row) {
    const l = looksFor(this.game.id, ev).find((x) => x.id === id);
    if (!l) return;
    this.save(setLook(this.reactions, ev.name, l));
    this.playRow(row);
  }

  /** @param {string} name */
  chooseProfile(name) {
    this.chosen = name === this.active ? null : name;
    this._scene = null;
    this.load();
  }

  /** The dots of a pack's card: one per event, lit in its look's colour. @param {import('../lib/game-library.js').PackId} pack */
  dots(pack) {
    return this.list.map((ev) => ({ name: ev.name, color: lookFor(this.game.id, ev, pack)?.effect.color || null }));
  }

  renderPacks() {
    const current = this.pack;
    const group = `grx-pack-${this.game.id}`;
    return html`<div class="grx-packs" role="radiogroup" aria-label=${rx('packs', { game: this.game.name })}>
      ${PACKS.map((p) => {
        const dots = this.dots(p.id);
        const lit = dots.filter((d) => d.color).length;
        return html`<label class=${current === p.id ? 'grx-pack on' : 'grx-pack'} data-pack=${p.id}>
          <input type="radio" name=${group} value=${p.id} .checked=${current === p.id} ?disabled=${!this._scene}
            @change=${(/** @type {Event} */ e) => { if (/** @type {HTMLInputElement} */ (e.target).checked) this.pick(p.id); }}>
          <span class="grx-pack-name">${p.label}</span>
          <span class="grx-pack-text">${p.text}</span>
          <span class="grx-dots" aria-hidden="true">${dots.map((d) => (d.color
            ? html`<i class="lit" .style=${`--rx-c: ${d.color}`}></i>` : html`<i></i>`))}</span>
          <span class="grx-pack-count">${rx('count', { lit, n: dots.length })}</span>
        </label>`;
      })}
    </div>
    ${current === '' && this._scene ? html`<p class="grx-mix">${rx('own')}</p>` : nothing}`;
  }

  /** @param {{ name: string, description?: string }} ev */
  renderRow(ev) {
    const id = this.game.id;
    const { title } = eventText(ev, id);
    const r = shownReaction(this.reactions, ev.name);
    const isOn = !!r && r.enabled !== false;
    const looks = looksFor(id, ev);
    const mine = r ? lookOf(r, looks) : null;
    const own = r && !mine;
    const shown = mine || this.defaultLook(ev);
    // The select names the look; the line says what it doesn't: nothing, off, the user's own, held.
    const line = !r ? rx('nothing')
      : [isOn ? '' : rx('off'), own ? rx('ownLook', { line: reactionLine(r, humanize(r.effect?.type || 'reaction')) }) : '',
        !own && r.hold ? (['flash', 'solid'].includes(r.effect?.type) ? rx('holds') : rx('repeats')) : ''].filter(Boolean).join(' · ');
    const options = [
      ...looks.map((l) => ({ value: l.id, label: l.label })),
      ...(own ? [{ value: 'own', label: rx('ownLook', { line: colourName(r.effect?.color || '') || humanize(r.effect?.type || '') }) }] : []),
    ];
    const here = this._profile === this.active;
    return html`<li class=${['grx-row', !r && 'is-none', r && !isOn && 'is-off'].filter(Boolean).join(' ')} data-event=${ev.name}>
      <cd-switch class="grx-switch" hide-label label=${rx('use', { what: title })} .checked=${isOn} ?disabled=${!this._scene}
        @change=${(/** @type {any} */ e) => this.toggle(ev, e.currentTarget.checked, e.currentTarget.closest('li'))}></cd-switch>
      <cd-reaction-swatch .effect=${r ? r.effect : null} ?off=${!!r && !isOn}></cd-reaction-swatch>
      <span class="grx-text">
        <span class="grx-title">${title}</span>
        ${line ? html`<span class="grx-line">${line}</span>` : nothing}
      </span>
      <span class="grx-tools">
        <cd-select class="grx-look" small hide-label label=${rx('look', { what: title })} .options=${options} .value=${own ? 'own' : shown?.id || ''}
          ?disabled=${!this._scene} @change=${(/** @type {any} */ e) => this.choose(ev, e.currentTarget.value, e.currentTarget.closest('li'))}></cd-select>
        <cd-button small icon="bolt" label=${rx('try')} full-label=${rx('tryLabel', { what: title })} ?disabled=${!here}
          @click=${(/** @type {any} */ e) => this.tryIt(ev, e.currentTarget.closest('li'))}></cd-button>
        <a class="icon-btn sm grx-edit" href=${`#/games/${enc(id)}/event/${enc(ev.name)}`} aria-label=${rx('editOne', { what: title })} title=${rx('edit')}>${litIcon('edit')}</a>
        ${r ? html`<a class="icon-btn sm grx-tune" href=${`#/lighting/reaction/${enc(ev.name)}`} aria-label=${rx('fineTuneOne', { what: title })} title=${rx('fineTune')}>${litIcon('sliders')}</a>`
          : html`<span class="grx-tune-gap" aria-hidden="true"></span>`}
      </span>
    </li>`;
  }

  /** The game's tints in this profile as one row: which, and on or off. Nothing without any. */
  renderTints() {
    const id = this.game.id;
    const mine = gameLayers(this.layers, id);
    if (!mine.length) return nothing;
    const isOn = tintsOn(mine, id) > 0;
    const color = mine.find((l) => l.enabled !== false && l.effect?.color)?.effect.color;
    const prefix = `${this.game.name}: `;
    const names = mine.map((l) => String(l.name || '')).map((n) => (n.startsWith(prefix) ? n.slice(prefix.length) : n)).filter(Boolean);
    return html`<li class=${isOn ? 'grx-row' : 'grx-row is-off'} data-part="tints">
      <cd-switch class="grx-switch" hide-label label=${rx('tints')} .checked=${isOn}
        @change=${(/** @type {any} */ e) => this.save(this.reactions, setTints(this.layers, id, e.currentTarget.checked))}></cd-switch>
      <cd-reaction-swatch .effect=${color ? { type: 'solid', color, duration_ms: 1000, fade_ms: 150 } : null} ?off=${!isOn}></cd-reaction-swatch>
      <span class="grx-text">
        <span class="grx-title">${rx('tints')}</span>
        <span class="grx-line">${names.join(' · ')}</span>
      </span>
      <span class="grx-tools"><a class="icon-btn sm grx-tune" href="#/lighting" aria-label=${rx('fineTuneOne', { what: rx('tints') })} title=${rx('fineTune')}>${litIcon('sliders')}</a></span>
    </li>`;
  }

  render() {
    const names = store.profileNames?.length ? store.profileNames : [this._profile].filter(Boolean);
    const active = this.active;
    const profileOptions = names.map((n) => ({ value: n, label: n === active ? rx('runningNow', { profile: n }) : n }));
    const list = this.list;
    const n = countOn(this.reactions, this.game.id, this.events);
    return html`<section class="grx" aria-labelledby="grx-h" aria-busy=${this._scene ? 'false' : 'true'}>
      <header class="grx-head">
        <div class="grx-heading">
          <h2 id="grx-h">${rx('heading')}</h2>
          <cd-help label=${rx('about', { heading: rx('heading') })} .text=${rx('help')}></cd-help>
          <span class="grx-state" role="status">${this._scene ? rx('reactionsOn', { n }) : ''}</span>
        </div>
        <div class="grx-profile">
          <span class="grx-profile-text" aria-hidden="true">${rx('inProfile')}</span>
          <cd-select small hide-label label=${rx('profile')} .options=${profileOptions} .value=${this._profile}
            @change=${(/** @type {any} */ e) => this.chooseProfile(e.currentTarget.value)}></cd-select>
        </div>
      </header>
      ${this._profile && active && this._profile !== active ? html`<p class="grx-note-line">${rx('notRunning', { profile: this._profile, active })}</p>` : nothing}
      ${this._error && !this._scene ? html`<p class="grx-error" role="alert">${rx('failed', { why: this._error })}</p>`
        : !this._scene || !this.events ? html`<p class="help">${rx('loading')}</p>`
          : !list.length ? html`<p class="help">${rx('noEvents', { game: this.game.name })}</p>`
            : html`${this.renderPacks()}
              <details class="more grx-fold" ?open=${foldOpen(this.game.id) ?? this.pack === ''}
                @toggle=${(/** @type {Event} */ e) => rememberFold(this.game.id, /** @type {HTMLDetailsElement} */ (e.currentTarget).open)}>
                <summary>${litIcon('chev')}${rx('eventCount', { n: list.length })}</summary>
                <ul class="grx-list" aria-label=${rx('events', { game: this.game.name })}>${repeat(list, (ev) => ev.name, (ev) => this.renderRow(ev))}${this.renderTints()}</ul>
              </details>
              <p class="grx-foot">${rx('footer')}<a href="#/lighting">${rx('lighting')}</a>.</p>`}
    </section>`;
  }
}
customElements.define('cd-game-reactions', CdGameReactions);

/* ─── One game's page ─── */

/**
 * How to set the game up, from its template's description: the steps, and the
 * file it asks for with a copy button. In a file for a push, `push` (the added
 * game's data source: its token and address) is filled in; before the game is
 * added there is no token yet, and the panel says the file comes then.
 * @param {string} text @param {string} name @param {{ token: string | null, url: string | null } | null} push
 */
function setupPanel(text, name, push) {
  const { intro, code } = describeTemplate(text, { token: push?.token, pushUrl: push?.url });
  if (!intro && !code) return null;
  const p = panel(tr('settingUp', { name }), { cls: 'ggame-setup' });
  if (intro) p.body.append(h('p', { class: 'ggame-steps' }, guideText(intro)));
  if (code && !/\bTOKEN\b/.test(code)) {
    p.body.append(h('div', { class: 'ad-code' },
      h('div', { class: 'ad-code-head' }, h('span', { class: 'help' }, tr('whatItAsksFor')), copyBtn(code, tr('copy'), tr('copiedTheTextForThe'))),
      hidePrivate(h('pre', { class: 'ad-code-text', tabindex: '0' }, code), [push?.token])));
  } else if (code) {
    p.body.append(h('p', { class: 'help' }, tr('fileInEditor')));
  }
  return p.el;
}

function gamePage(root, signal, id) {
  const crumbs = [{ label: tr('games'), href: '#/games' }];
  const head = pageHead(tr('game'), '', [], { crumbs });
  const heroBox = h('div');
  const body = h('div', { class: 'stack' }, h('p', { class: 'help' }, tr('loading')));
  const sideBox = h('div', { class: 'stack' });
  root.append(head.el, heroBox, h('div', { class: 'games-layout' }, body, sideBox));
  let g = null;
  let about = '';
  /** The setup steps of the game's template (`null` until looked up). @type {string | null} */
  let setup = null;
  let card = null;
  let cardKey = '';
  let lastLive = null;
  /** The game's data source: its entry of `GET /api/adapters`, and whether the user's own run at all. */
  let source = null;
  let ownOn = true;
  let sourceKey = '';
  /** What of the data source the setup panel shows: its token, address, and whether data came. */
  let pushKey = '';
  const sourcePanel = dataSourcePanel({ onChanged: () => refreshSource() });
  const hasSource = () => g?.source === 'builtin' || g?.source === 'adapter';
  /** Whether data from the game came since the service started. */
  const dataCame = () => typeof source?.diagnostics?.last_data_age_s === 'number';
  /** The added game's push token and address, for the file it asks for (null: none yet). */
  const push = () => (g?.source === 'adapter' && source?.push_url
    ? { token: typeof source.push_token === 'string' && source.push_token ? source.push_token : null, url: new URL(source.push_url, location.origin).href }
    : null);
  /** Why the data source's file can't be used: as the service says now, else as the catalog said. */
  const fileError = () => (source ? source.error : g?.error) || null;
  /** @type {{ now(): void } | null} */
  let sourcePoll = null;
  /** War Thunder's overspeed and over-G warnings, made once it is added and the user has a table of aircraft limits. @type {ReturnType<typeof overspeedPanel> | null} */
  let overspeed = null;
  /** @type {ReturnType<typeof overgPanel> | null} */
  let overg = null;
  /** What the lights do when the game sends an event (game-reactions.js), made once it is added. @type {any} */
  let reactions = null;
  let reactionsKey = '';
  /** Its last sessions (game-sessions.js), made once it is added. @type {any} */
  let sessions = null;
  /** Its own effects from its values (game-effects/card.js), made once it is added. @type {any} */
  let effects = null;
  /** Whether the program of a game that was neither found here nor added runs: the catalog and `GET /api/games` can't say. */
  let runsHere = false;

  async function load() {
    let list;
    try { list = await loadCatalog(); } catch (e) { fill(body, note(tr('loadFailed', { message: e.message }), 'bad')); return; }
    if (signal.aborted) return;
    g = list.find((x) => x.id === id) || null;
    // The old address of the Data sources tab, which is part of each game's page now.
    if (!g && id === 'sources') { location.replace('#/games'); return; }
    if (!g) {
      head.setTitle(tr('noSuchGame'));
      fill(heroBox);
      fill(body, emptyState(tr('noSuchGame'), tr('unknownGame', { id }), h('a', { class: 'btn', href: '#/games' }, tr('allGames'))));
      return;
    }
    if (g.module && !about) {
      try {
        const [r] = await Promise.all([apiMaybe('/api/modules'), loadArea('catalogue')]);
        const m = r?.modules?.find((/** @type {any} */ x) => x.id === g.module);
        about = m ? moduleAbout(m) : '';
      } catch { /* the page does without */ }
    }
    if (setup === null && (g.source === 'template' || g.source === 'adapter')) {
      try {
        const list = (await apiMaybe('/api/adapters/templates'))?.templates;
        setup = String((Array.isArray(list) ? list : []).find((x) => isObj(x) && x.id === g.id)?.description || '');
      } catch { setup = ''; }
    }
    if (g.process && !isHere(g)) {
      const list = (await apiMaybe('/api/programs').catch(() => null))?.running;
      runsHere = (Array.isArray(list) ? list : []).some((p) => programKey(p) === programKey(g.process));
    }
    if (signal.aborted) return;
    document.title = tr('tabTitle', { name: g.name });
    card = null;
    cardKey = '';
    render();
    if (lastLive) live(lastLive);
    sourcePoll?.now();
  }

  function actions() {
    const here = onThisPc();
    const notHere = here ? null : onlyHere();
    const out = [];
    if (g.source === 'module') {
      const b = btn(tr('addName', { name: g.name }), async () => { if (await installGameModule(g, (fn) => busy(b, fn, tr('adding')))) load(); }, { primary: true, icon: 'plus', disabled: !here, title: notHere });
      out.push(b);
    } else if (g.source === 'template') {
      const b = btn(tr('addName', { name: g.name }), () => addFromTemplate(g, (fn) => busy(b, fn, tr('adding')), (saved) => { if (saved && saved !== g.id) location.hash = `#/games/${enc(saved)}`; else load(); }), { primary: true, icon: 'plus', disabled: !here, title: here ? tr('fromTemplate', { name: g.name }) : notHere });
      out.push(b);
    } else if (g.source === 'adapter') {
      out.push(btn(tr('editDataSource'), () => editDataSource(source || { id }, { onSaved: () => { load(); refreshSource(); } }), { primary: !!fileError(), icon: 'edit' }));
      out.push(shareDataSource(id));
      const del = btn(tr('delete'), async () => { if (await deleteDataSource(source || { id, name: g.name })) location.hash = '#/games'; }, { ghost: true, icon: 'trash', disabled: !here, title: notHere });
      out.push(del);
    }
    if (g.source === 'builtin' && hasGameSettings(g.id)) out.push(btn(tr('settings'), () => openGameSettings(g.id, { name: g.name, onSaved: () => load() }), { primary: !!g.needs_setup, icon: 'sliders' }));
    if (g.source === 'builtin' && g.module) {
      const b = btn(tr('remove'), async () => { if (await removeGameModule(g, b)) load(); }, { ghost: true, icon: 'trash', disabled: !here, title: notHere });
      out.push(b);
    }
    return out;
  }

  /** What the page says first: how to add the game, or why it doesn't run. */
  function intro() {
    if (g.source === 'module') {
      return [
        h('p', { class: 'ggame-about' }, about || tr('addIntro', { name: g.name })),
        h('p', { class: 'help' }, tr('nothingOfItRunsUntil')),
      ];
    }
    if (g.source === 'template') {
      return [h('p', { class: 'ggame-about' }, tr('addingItMakesAData'))];
    }
    if (g.source === 'adapter' && fileError()) {
      return [note([h('strong', {}, tr('badFile')), h('span', {}, String(fileError())), h('span', {}, tr('mendIt'))], 'bad')];
    }
    if (g.source === 'adapter' && !ownOn) {
      return [note(h('span', {}, tr('ownOff'), h('a', { href: '#/settings/expert/adapters' }, tr('turnThemOnInSettings')), '.'), 'warn')];
    }
    if (g.needs_setup) {
      return [note([h('strong', {}, tr('noName')), h('span', {}, tr('noNameText'))], 'warn')];
    }
    if (g.enabled === false) {
      return [note(g.source === 'adapter' ? tr('sourceOff') : tr('gameOff', { name: g.name }), '')];
    }
    return [];
  }

  function render() {
    card = null;
    cardKey = '';
    const ph = pageHead(g.name, '', actions(), { crumbs });
    const running = !!lastLive?.status?.running;
    const state = tileState(g, running);
    // "Add" is the page's own button already.
    if (state && state !== 'add') ph.titleEl.append(' ', badge(STATE_TEXT[state][0], STATE_TEXT[state][1]));
    head.el.replaceWith(ph.el);
    head.el = ph.el;
    const hasArt = typeof g.hero === 'string' && g.hero.startsWith('/api/games/art/');
    const seen = running || runsHere;
    fill(heroBox, heroArt(g, seen));
    const first = intro();
    const cardBox = h('div', { class: 'stack ggame-live' });
    // The steps first for a game still to add or one no data came from yet, else below the live values.
    const steps = setup ? setupPanel(setup, g.name, push()) : null;
    const toAdd = g.source === 'template' || (g.source === 'adapter' && !dataCame());
    const warns = g.id === 'wt' && g.source === 'builtin' ? limitsFor(lastLive?.status?.info) : '';
    if (warns && !overspeed) { overspeed = overspeedPanel(signal); overg = overgPanel(signal); }
    const os = warns ? overspeed : null;
    const og = warns === 'both' ? overg : null;
    os?.update(lastLive);
    og?.update(lastLive);
    if (hasSource() && !reactions) {
      reactions = document.createElement('cd-game-reactions');
      reactions.game = { id: g.id, name: g.name || g.id };
    }
    const play = hasSource() ? reactions : null;
    if (hasSource() && g.process) {
      sessions ??= document.createElement('cd-game-sessions');
      sessions.game = g.process;
    }
    if (play) play.game = { id: g.id, name: g.name || g.id };
    if (hasSource() && !effects) effects = document.createElement('cd-game-effects');
    if (effects) effects.game = { id: g.id, name: g.name || g.id };
    fill(body, ...first, toAdd ? steps : null, play, hasSource() ? effects : null, os?.el, og?.el, hasSource() ? sessions : null, cardBox, toAdd ? null : steps);
    if (effects && lastLive) setLive(lastLive);
    if (play && lastLive) setEvents(lastLive);
    if (!first.length && !lastLive && hasSource()) {
      cardBox.append(h('p', { class: 'help' }, tr('liveValuesShowHereOnce')));
    }
    const details = panel(tr('details'));
    const rows = [
      // Without Steam's picture the chip at the top says these two already.
      [tr('onThisPc'), hasArt && placeText(g, seen) ? (isHere(g, seen) ? tr('installed') : tr('notFound')) : null],
      [tr('comesFrom'), hasArt ? SOURCE_TEXT[g.source] || g.source : null],
      [tr('program'), g.process || null],
      [tr('steamApp'), g.steam_app ? String(g.steam_app) : null],
      [tr('signalsAndEvents'), h('span', {}, tr('startWith'), h('code', {}, `${g.id}.`))],
    ].filter(([, v]) => v);
    details.body.append(h('dl', { class: 'ggame-facts' }, rows.flatMap(([k, v]) => [h('dt', {}, k), h('dd', {}, v)])));
    if (g.cover || g.hero) details.body.append(h('p', { class: 'help' }, tr('picturesFromSteamsOwnFiles')));
    fill(sideBox, details.el, hasSource() ? sourcePanel.el : null);
  }

  /** The game's values, signals and events for its own effects. @param {any} game */
  function setLive(game) {
    if (!effects) return;
    const signals = Array.isArray(game?.signals) ? game.signals : [];
    const events = Array.isArray(game?.events) ? game.events : [];
    if (JSON.stringify(signals) !== JSON.stringify(effects.signals)) effects.signals = signals;
    if (JSON.stringify(events) !== JSON.stringify(effects.events)) effects.events = events;
    effects.values = game?.values ?? null;
  }

  /** The game's events for its reactions, when they changed. @param {any} game */
  function setEvents(game) {
    if (!reactions) return;
    const events = Array.isArray(game?.events) ? game.events : [];
    const key = JSON.stringify(events);
    if (key === reactionsKey) return;
    reactionsKey = key;
    reactions.events = events;
  }

  function live(game) {
    if (!g) return;
    setEvents(game);
    setLive(game);
    const box = body.querySelector('.ggame-live');
    if (!box) return;
    const key = JSON.stringify([game.signals, game.events]);
    if (!card || key !== cardKey) {
      cardKey = key;
      card = gameCard(game, { title: false });
      fill(box, card.el);
    } else card.update(game);
  }

  async function refreshGames() {
    // Games to add have nothing running.
    if (g && !hasSource()) return;
    let d;
    try { d = await api.get('/api/games'); } catch { return; }
    if (signal.aborted) return;
    const game = (Array.isArray(d?.games) ? d.games : []).find((x) => x.id === id) || null;
    const was = lastLive;
    lastLive = game;
    if (!g) return;
    overspeed?.update(game);
    overg?.update(game);
    // Starting, stopping or going away changes the badge and the intro; a table of aircraft limits, the warnings.
    if (!!game?.status?.running !== !!was?.status?.running || !game !== !was || limitsFor(game?.status?.info) !== limitsFor(was?.status?.info)) render();
    if (game) live(game);
    else setEvents(null);
  }

  /** The data source: its file, push address and log; a file that can't be used, or the user's own turned off, change the intro. */
  async function refreshSource() {
    if (!hasSource()) return;
    let d;
    try { d = await apiMaybe('/api/adapters'); } catch { return; }
    if (signal.aborted || !g) return;
    source = (Array.isArray(d?.adapters) ? d.adapters : []).find((a) => isObj(a) && a.id === id) || null;
    ownOn = d?.enabled !== false;
    sourcePanel.update(source);
    const key = JSON.stringify([!!source, source?.error || null, ownOn]);
    const shown = JSON.stringify([push(), dataCame()]);
    if (key === sourceKey) {
      if (shown !== pushKey) { pushKey = shown; render(); if (lastLive) live(lastLive); }
      return;
    }
    pushKey = shown;
    const first = !sourceKey;
    sourceKey = key;
    if (first) {
      render();
      if (lastLive) live(lastLive);
    } else load(); // A file mended or broken meanwhile changes the catalog too.
  }

  load();
  on('modules-changed', () => load(), signal);
  poll(refreshGames, 2000, signal);
  sourcePoll = poll(refreshSource, 3000, signal);
}

/** Whether an address after `#/games/` is a game's own page (not the library, nor a game's sheet in it). @param {string[]} rest */
const ownPage = (rest) => !!rest[0] && rest[0] !== SHEET_PART;

/** The pages within a game's: one of its own effects (`#/games/<id>/effect/<effect id>`) and the lights of one event (`…/event/<event>`). */
const SUB_PAGES = /** @type {Record<string, string>} */ ({ effect: 'cd-game-effect-page', event: 'cd-game-event-page', maker: 'cd-maker-game-page' });

/** A page within a game's, as one element (base/page.js, litPage). @param {HTMLElement} root @param {AbortSignal} signal @param {string[]} rest */
function subPage(root, signal, rest) {
  const el = /** @type {HTMLElement & { route: string[] }} */ (document.createElement(SUB_PAGES[rest[1]]));
  el.classList.add('boxless');
  root.classList.add('page-kit');
  el.route = rest;
  root.append(el);
  signal.addEventListener('abort', () => el.remove(), { once: true });
}

PAGES.games = {
  get title() { return tr('games'); },
  // The library and its sheets (`#/games/this-pc/<program>`) are one view; a game's
  // page and each page within it are views of their own.
  key: (rest) => (ownPage(rest) ? `games:${rest[0]}${SUB_PAGES[rest[1]] ? `:${rest[1]}:${rest[2] ?? ''}` : ''}` : 'games:'),
  mount(root, signal, rest = []) {
    if (ownPage(rest) && SUB_PAGES[rest[1]] && rest[2]) { subPage(root, signal, rest); return undefined; }
    if (ownPage(rest) && isMakerId(rest[0])) { subPage(root, signal, [rest[0], 'maker']); return undefined; }
    if (ownPage(rest)) { gamePage(root, signal, rest[0]); return undefined; }
    return libraryPage(root, signal, rest);
  },
};
