// @ts-check
// The Games page's library: the games on this PC and what is set for each, in
// what order, which a filter and a search show, what state a game Candela can
// follow is in, and the colours of a tile drawn for a game without art; and the
// ready-made reactions to a game's events (its packs and looks,
// below). Pure (no DOM), so it is tested on its own.

import { isObj } from './util.js';
import { describeEvent } from './event-words.js';
import { messages } from './i18n.js';

const tr = messages('shell.game-library', {
  running: 'Running',
  needsSetup: 'Needs setup',
  add: 'Add',
  problem: 'Problem',
  off: 'Off',
  builtIn: 'Built in',
  module: 'Module',
  yourDataSource: 'Your data source',
  template: 'Template',
  'pack.offText': 'The lights ignore this game.',
  'pack.subtle': 'Subtle',
  'pack.subtleText': 'Only the big moments, softly.',
  'pack.recommended': 'Recommended',
  'pack.recommendedText': 'The moments that matter.',
  'pack.intense': 'Intense',
  'pack.intenseText': 'More moments, bolder looks.',
  goldRing: 'Gold ring',
  faintGoldRing: 'Faint gold ring',
  wideGoldRing: 'Wide gold ring',
  goldSweep: 'Gold sweep',
  goldStrobe: 'Gold strobe',
  warmFlash: 'Warm flash',
  purpleRing: 'Purple ring',
  faintPurpleRing: 'Faint purple ring',
  purpleFlash: 'Purple flash',
  greenRing: 'Green ring',
  blueRing: 'Blue ring',
  cyanSweep: 'Cyan sweep',
  redFlashStrongerWhenWorse: 'Red flash, stronger when worse',
  redFlash: 'Red flash',
  shortRedFlash: 'Short red flash',
  orangePulses: 'Orange pulses',
  orangeFlash: 'Orange flash',
  orangeBlastRing: 'Orange blast ring',
  amberPulses: 'Amber pulses',
  yellowPulses: 'Yellow pulses',
  slowRedPulses: 'Slow red pulses',
  slowRedPulsesWhileIt: 'Slow red pulses while it lasts',
  redWhileItLasts: 'Red while it lasts',
  redWhileItLastsSteady: 'Red while it lasts, steady',
  amberWhileItLasts: 'Amber while it lasts',
  faintAmberWhileItLasts: 'Faint amber while it lasts',
  blueWhileItLasts: 'Blue while it lasts',
  greenWhileItLasts: 'Green while it lasts',
  amberPulsesWhileItLasts: 'Amber pulses while it lasts',
  threeRedPulses: 'Three red pulses',
  oneSlowRedPulse: 'One slow red pulse',
  redStrobe: 'Red strobe',
  greenSweep: 'Green sweep',
  slowGreenSweep: 'Slow green sweep',
  fourGreenPulses: 'Four green pulses',
  redSweep: 'Red sweep',
  slowRedSweep: 'Slow red sweep',
  blueSweep: 'Blue sweep',
  orangeSweep: 'Orange sweep',
  whiteSweep: 'White sweep',
  faintWhiteSweep: 'Faint white sweep',
  greenFlash: 'Green flash',
  whiteFlash: 'White flash',
  faintWhiteFlash: 'Faint white flash',
  blindingWhite: 'Blinding white',
  nightSweep: 'Night sweep',
  morningSweep: 'Morning sweep',
  sensors: 'Sensors',
  other: 'Other',
});

/**
 * A game of `GET /api/games/catalog`.
 * @typedef {{ id: string, name?: string, source?: string, enabled?: boolean,
 *   error?: string | null, installed?: boolean, needs_setup?: boolean,
 *   module?: string | null, maker?: string }} Game
 */

/** Whether game `g` can be added rather than opened: a module that is off, or a template. @param {Game} g */
export const canAdd = (g) => g.source === 'module' || g.source === 'template';

/**
 * The badge of a tile: `running`, `setup` (on, but something is left to set up),
 * `add` (a game one can add), `error` (its data source's file can't be used),
 * `off` (added but switched off) or `null`.
 * @param {Game} g
 * @param {boolean} running  its integration runs and sees the game now
 */
export function tileState(g, running) {
  if (running) return 'running';
  if (canAdd(g)) return 'add';
  if (g.error) return 'error';
  if (g.needs_setup) return 'setup';
  if (g.enabled === false) return 'off';
  return null;
}

/** What a tile's state says, and its badge kind. */
export const STATE_TEXT = {
  get running() { return [tr('running'), 'ok']; },
  get setup() { return [tr('needsSetup'), 'warn']; },
  get add() { return [tr('add'), 'add']; },
  get error() { return [tr('problem'), 'bad']; },
  get off() { return [tr('off'), '']; },
};

/** The source of a game in words. */
export const SOURCE_TEXT = { get builtin() { return tr('builtIn'); }, get module() { return tr('module'); }, get adapter() { return tr('yourDataSource'); }, get template() { return tr('template'); } };

/** Whether game `g` is added: it runs as part of Candela (built in, or a data source of the user's own). @param {Game} g */
export const isAdded = (g) => g.source === 'builtin' || g.source === 'adapter';

/**
 * The colours of a tile drawn for game `name`: two calm shades of one hue taken
 * from the name, the same every time.
 * @param {string} name
 * @returns {{ hue: number, top: string, bottom: string }}
 */
export function tileColors(name) {
  let hash = 2166136261;
  for (const ch of String(name)) {
    hash ^= ch.codePointAt(0) || 0;
    hash = Math.imul(hash, 16777619) >>> 0;
  }
  const hue = hash % 360;
  return { hue, top: `hsl(${hue} 26% 34%)`, bottom: `hsl(${(hue + 24) % 360} 30% 17%)` };
}

/** The letters of a tile without art or icon: the first letters of the first two words. @param {string} name */
export function initials(name) {
  const words = String(name).replace(/[^\p{L}\p{N} ]/gu, ' ').split(/\s+/).filter(Boolean);
  return words.slice(0, 2).map((w) => w[0].toUpperCase()).join('') || '?';
}

/* ═══ The library: the games on this PC and what is set for each ═══
   The Games page is the library of the games on this PC: the programs of `GET
   /api/programs` a store installed (Steam, Epic) or that are a game Candela can
   follow found here (`installed` in `GET /api/games/catalog`). A program listed
   only because an automatic profile names it (`sources: ["profiles"]`, such as
   obs64.exe) is no game and stays out. For each game the library says what is
   set for it elsewhere in Candela: game lighting (the catalogue), an automatic
   profile (`games.auto_profiles` of `GET /api/settings`), the on-screen display
   (groups and layers shown only or never over it, `allow` and `block` of `GET
   /api/osd`) and sound (a row of `GET /api/audio/game-profiles`). Programs are
   compared as the service compares them: without case and `.exe`.
   An added game whose data source names no program (Minecraft, which runs as
   `javaw.exe` like every Java program) can't be looked for on this PC: it is in
   the library while it is added, without a program, a store or a side sheet. */

/** The part of a Games address that opens a game of this PC in the side sheet: `#/games/this-pc/<program>`. A catalogue id has no `-`, so it never is one. */
export const SHEET_PART = 'this-pc';

/** A program's name as compared: lower case, without `.exe`. @param {unknown} p */
export const programKey = (p) => String(p ?? '').trim().toLowerCase().replace(/\.exe$/, '');

/**
 * A program of `GET /api/programs`.
 * @typedef {{ process: string, name?: string, sources?: string[], steam_app?: number | null,
 *   icon?: string | null, kind?: 'game' | 'app' | null, running?: boolean, front?: boolean, others?: string[] }} Program
 *   `kind` app: a store's program that is no game (Wallpaper Engine). `running`
 *   and `front`: the game itself runs, or is in front, as the service found.
 * An automatic profile's rule (`games.auto_profiles[]`); `game`: whether its program is a game.
 * @typedef {{ enabled?: boolean, process?: string, profile?: string, pause_devices?: string[],
 *   time?: any, game?: boolean }} Rule
 * What the on-screen display does over a game: a group or a layer shown only over
 * it or never over it, or the display itself always or never over it (`allow`, `block`).
 * @typedef {{ kind: 'group' | 'layer' | 'display', id: string, name: string, when: 'only' | 'except', enabled: boolean }} OsdRule
 * What is set for a game's lighting: whether Candela can follow it, has it
 * added, the tile's state (tileState) and its reactions on in the running profile.
 * @typedef {{ game: Game, added: boolean, canAdd: boolean, state: string | null, reactions: number }} Lighting
 * The automatic profile of a game: its rules (with their place in the list),
 * whether one choice can say them (none, or one without a time), and the profile
 * the first one on switches to ('' only pauses devices).
 * @typedef {{ rules: { rule: Rule, i: number }[], simple: boolean, profile: string | null }} AutoProfile
 * A game of the library.
 *   `ids`: its programs in `GET /api/programs`, more than one where two entries are one game.
 *   `process`: '' for an added game whose data source names no program; its key is `game:<id>`.
 * @typedef {{ key: string, process: string, ids: string[], programs: string[], name: string, store: string,
 *   steamApp: number | null, icon: string | null, app: boolean, game: Game | null, running: boolean, front: boolean,
 *   lighting: Lighting | null, profile: AutoProfile, osd: OsdRule[], sound: any, set: boolean }} LibraryGame
 */

/** Where a program comes from: `steam`, `epic`, or '' (Candela found it). @param {string[]} sources */
export const storeOf = (sources) => (sources.includes('steam') ? 'steam' : sources.includes('epic') ? 'epic' : '');

/**
 * Whether game `g` Candela can follow counts as on this PC: it was found here, is
 * added, or runs now (a game no store lists).
 * @param {Game | null | undefined} g @param {boolean} [running]
 */
export const isHere = (g, running = false) => !!g && (!!g.installed || isAdded(g) || running);

/**
 * Whether program `p` is a game on this PC: a store installed it, or it is the
 * game Candela can follow `game` and that is here (see `isHere`).
 * @param {Program} p @param {Game | null | undefined} game @param {boolean} [running]  its data source says it runs
 */
export function isGameHere(p, game, running = false) {
  const sources = Array.isArray(p?.sources) ? p.sources : [];
  return sources.includes('steam') || sources.includes('epic') || isHere(game, !!p?.running || running);
}

/**
 * The game that `id` (a program, as `games` of a rule in `games.companions` names a
 * game) means among `games`, as the service finds it: the one whose `process` it is,
 * else the only one that has it among its other programs. Null: none.
 * @template {{ process: string, ids?: string[], programs?: string[], others?: string[] }} G
 * @param {string} id @param {G[]} games @returns {G | null}
 */
export function gameOf(id, games) {
  const key = programKey(id);
  const exact = games.find((g) => named(key, (g.ids || [g.process]).map(programKey)));
  if (exact) return exact;
  const having = games.filter((g) => named(key, (g.programs || g.others || []).map(programKey)));
  return having.length === 1 ? having[0] : null;
}

/** Whether `name` is one of `keys` (program keys). @param {unknown} name @param {string[]} keys */
const named = (name, keys) => keys.includes(programKey(name));

/**
 * The automatic profile of a game whose programs are `keys`.
 * @param {Rule[]} rules @param {string[]} keys
 * @returns {AutoProfile}
 */
export function autoProfileOf(rules, keys) {
  const mine = (rules || []).map((rule, i) => ({ rule, i })).filter(({ rule }) => isObj(rule) && rule.process && named(rule.process, keys));
  const on = mine.find(({ rule }) => rule.enabled !== false);
  return {
    rules: mine,
    simple: mine.length === 0 || (mine.length === 1 && !mine[0].rule.time),
    profile: on ? String(on.rule.profile ?? '') : null,
  };
}

/**
 * The rules with game `process`'s automatic profile set to `profile` ('' none).
 * Its one rule without a time takes the profile and goes on; none, and a rule is
 * added at the end. Either way the rule's program is marked as a game. None removes
 * that rule, unless it pauses devices: then it stays and only pauses them. Other
 * rules stay as they are, in their places.
 * @param {Rule[]} rules @param {string} process @param {string} profile @param {string[]} [others]  the game's other programs
 * @returns {Rule[]}  A new list; a rule it changes is a new object.
 */
export function setAutoProfile(rules, process, profile, others = []) {
  const keys = [process, ...others].map(programKey);
  const list = [...(rules || [])];
  const i = list.findIndex((r) => isObj(r) && r.process && !r.time && named(r.process, keys));
  if (i < 0) {
    if (profile) list.push({ enabled: true, process, profile, pause_devices: [], game: true });
    return list;
  }
  const r = list[i];
  if (profile) list[i] = { ...r, profile, enabled: true, game: true };
  else if (Array.isArray(r.pause_devices) && r.pause_devices.length) list[i] = { ...r, profile: '' };
  else list.splice(i, 1);
  return list;
}

/**
 * What the on-screen display does over a game whose programs are `keys`: its
 * groups and layers shown only or never over it, then the display's `allow` and
 * `block`. A sub-group or a layer that follows its group (`when: "group"`) is
 * said by that group.
 * @param {any} osd  `settings` of `GET /api/osd` @param {string[]} keys
 * @returns {OsdRule[]}
 */
export function osdRulesOf(osd, keys) {
  if (!isObj(osd)) return [];
  /** @type {OsdRule[]} */
  const out = [];
  for (const [kind, list] of /** @type {const} */ ([['group', osd.groups], ['layer', osd.layers]])) {
    for (const x of Array.isArray(list) ? list : []) {
      if (!isObj(x) || (x.when !== 'only' && x.when !== 'except')) continue;
      if (!(Array.isArray(x.programs) ? x.programs : []).some((p) => named(p, keys))) continue;
      out.push({ kind, id: String(x.id ?? ''), name: String(x.name || x.id || ''), when: x.when, enabled: x.enabled !== false && x.hidden !== true });
    }
  }
  if ((Array.isArray(osd.allow) ? osd.allow : []).some((p) => named(p, keys))) out.push({ kind: 'display', id: 'allow', name: '', when: 'only', enabled: true });
  if ((Array.isArray(osd.block) ? osd.block : []).some((p) => named(p, keys))) out.push({ kind: 'display', id: 'block', name: '', when: 'except', enabled: true });
  return out;
}

/** The row of the audio game profiles (`GET /api/audio/game-profiles`) for a game whose programs are `keys`, or null. @param {any} sound @param {string[]} keys */
export function soundRowOf(sound, keys) {
  const rows = Array.isArray(sound?.rows) ? sound.rows : [];
  return rows.find((r) => isObj(r) && named(r.program, keys)) || null;
}

/**
 * The library's order: the game in front, then the others running, then those
 * with something set, then the rest; by name within each.
 * @param {LibraryGame} a @param {LibraryGame} b
 */
export function libraryOrder(a, b) {
  const rank = (/** @type {LibraryGame} */ g) => (g.front ? 0 : g.running ? 1 : g.set ? 2 : 3);
  return rank(a) - rank(b) || a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }) || a.key.localeCompare(b.key);
}

/** Whether added game `g` names no program to look for (Minecraft): neither on this PC nor not, as far as Candela can say. @param {any} g */
export const withoutProgram = (g) => isAdded(g) && !g.process;

/**
 * The games on this PC, with what is set for each, in the library's order. A
 * store's game that is also a game Candela can follow under another program
 * (the store's best guess, with Candela's among its `others`, or the same
 * Steam app) is one game, named by Candela's program. A store's program that is
 * no game is there only with something set for it, and never runs or is in front.
 * An added game without a program is there too, and runs while its data source
 * says so.
 * @param {{ programs?: { front?: { process?: string } | null, running?: string[], games?: Program[] } | null,
 *   catalog?: Game[] | null, rules?: Rule[], osd?: any, sound?: any, companions?: { games?: string[], when: string[] }[], reactions?: any[] | null,
 *   live?: { id: string, name?: string, source?: string, maker?: string, status?: { running?: boolean }, events?: GameEvent[] }[] }} data
 *   `reactions`: the running profile's (null: not known); `live`: `GET /api/games`'s games.
 * @returns {LibraryGame[]}
 */
export function libraryGames({ programs = null, catalog = [], rules = [], osd = null, sound = null, companions = [], reactions = null, live = [] }) {
  const list = (Array.isArray(programs?.games) ? programs.games : []).filter((p) => isObj(p) && p.process);
  const games = (catalog || []).filter((g) => isObj(g) && g.id);
  const byProgram = new Map(games.filter((g) => /** @type {any} */ (g).process).map((g) => [programKey(/** @type {any} */ (g).process), g]));
  /** @type {Map<string, { p: Program, process: string, ids: string[], programs: string[], sources: string[], game: Game | null }>} */
  const found = new Map();
  for (const p of list) {
    const key = programKey(p.process);
    const others = (Array.isArray(p.others) ? p.others : []).map(String);
    const sources = (Array.isArray(p.sources) ? p.sources : []).map(String);
    const game = byProgram.get(key) || null;
    found.set(key, { p, process: p.process, ids: [p.process], programs: [p.process, ...others], sources, game });
  }
  // A store's entry for a game Candela follows under another program: one game.
  for (const [key, e] of [...found]) {
    if (e.game || !(e.sources.includes('steam') || e.sources.includes('epic'))) continue;
    const g = games.find((x) => {
      const proc = programKey(/** @type {any} */ (x).process);
      if (!proc || !found.has(proc) || proc === key) return false;
      return e.programs.some((o) => programKey(o) === proc) || (!!e.p.steam_app && /** @type {any} */ (x).steam_app === e.p.steam_app);
    });
    if (!g) continue;
    const mine = /** @type {NonNullable<ReturnType<typeof found.get>>} */ (found.get(programKey(/** @type {any} */ (g).process)));
    mine.ids = [...mine.ids, ...e.ids];
    mine.sources = [...new Set([...mine.sources, ...e.sources])];
    mine.programs = [...new Set([...mine.programs, ...e.programs].map(String))].filter((x, i, a) => a.findIndex((y) => programKey(y) === programKey(x)) === i);
    mine.p = { ...mine.p, steam_app: mine.p.steam_app ?? e.p.steam_app, icon: mine.p.icon ?? e.p.icon, running: !!(mine.p.running || e.p.running), front: !!(mine.p.front || e.p.front) };
    found.delete(key);
  }
  // A game that lights through a maker's program is the store's game of the same name, else a tile of its own.
  const makers = (live || []).filter((x) => isObj(x) && x.source === 'maker' && typeof x.id === 'string');
  const plain = (/** @type {unknown} */ name) => String(name ?? '').toLowerCase().replace(/[^a-z0-9]+/g, '');
  const placed = new Set();
  for (const e of found.values()) {
    if (e.game) continue;
    const m = makers.find((x) => !placed.has(x.id) && plain(x.name) && plain(x.name) === plain(e.p.name));
    if (m) { e.game = m; placed.add(m.id); }
  }
  const entries = [...found.values()];
  const withPrograms = new Set(companions.flatMap((c) => c.games || []).map((id) => gameOf(id, entries)));
  /** @type {LibraryGame[]} */
  const out = [];
  for (const [key, e] of found) {
    const { p, ids, programs: progs, sources, game } = e;
    const on = game ? (live || []).find((x) => x.id === game.id) : null;
    if (!isGameHere({ ...p, sources }, game, !!on?.status?.running)) continue;
    const keys = progs.map(programKey);
    const lighting = game ? {
      game,
      added: isAdded(game),
      canAdd: canAdd(game),
      state: tileState(game, !!on?.status?.running),
      reactions: (isAdded(game) || game.source === 'maker') && Array.isArray(reactions) ? countOn(reactions, game.id, on?.events) : 0,
    } : null;
    const profile = autoProfileOf(rules, keys);
    const osdRules = osdRulesOf(osd, keys);
    const soundRow = soundRowOf(sound, keys);
    const set = !!(profile.rules.length || osdRules.length || soundRow || lighting?.added || withPrograms.has(e) || companions.some((c) => c.when.some((w) => named(w, keys))));
    const app = p.kind === 'app' && !game;
    if (app && !set) continue;
    out.push({
      key,
      process: String(p.process),
      ids,
      programs: progs,
      name: String(game?.name || p.name || p.process),
      store: storeOf(sources),
      steamApp: p.steam_app ?? /** @type {any} */ (game)?.steam_app ?? null,
      icon: typeof p.icon === 'string' ? p.icon : typeof /** @type {any} */ (game)?.icon === 'string' ? /** @type {any} */ (game).icon : null,
      app,
      game,
      running: !app && !!p.running,
      front: !app && !!p.front,
      lighting,
      profile,
      osd: osdRules,
      sound: soundRow,
      set,
    });
  }
  const others = [...games.filter(withoutProgram), ...makers.filter((m) => !placed.has(m.id))];
  for (const game of others.filter((g, i, all) => all.findIndex((x) => x.id === g.id) === i)) {
    const on = (live || []).find((x) => x.id === game.id);
    const running = !!on?.status?.running;
    out.push({
      key: `game:${game.id}`,
      process: '',
      ids: [],
      programs: [],
      name: String(game.name || game.id),
      store: '',
      steamApp: null,
      icon: typeof /** @type {any} */ (game).icon === 'string' ? /** @type {any} */ (game).icon : null,
      app: false,
      game,
      running,
      front: false,
      lighting: { game, added: true, canAdd: false, state: tileState(game, running), reactions: Array.isArray(reactions) ? countOn(reactions, game.id, on?.events) : 0 },
      profile: autoProfileOf([], []),
      osd: [],
      sound: null,
      set: true,
    });
  }
  return out.sort(libraryOrder);
}

/**
 * The games Candela can follow that are not in the library (not on this PC), by name.
 * @param {Game[] | null | undefined} catalog @param {LibraryGame[]} here
 * @returns {Game[]}
 */
export function notHere(catalog, here) {
  const taken = new Set(here.map((g) => g.game?.id).filter(Boolean));
  return (catalog || []).filter((g) => isObj(g) && g.id && !taken.has(g.id))
    .sort((a, b) => String(a.name || a.id).localeCompare(String(b.name || b.id), undefined, { sensitivity: 'base' }));
}

/**
 * The library's sections, each in the order given: the games Candela can follow
 * (it knows their events), the other games, and the programs that are no games.
 * Empty ones are left out.
 * @param {LibraryGame[]} games
 */
export function librarySections(games) {
  const of = (/** @type {LibraryGame} */ g) => (g.game ? 'events' : g.app ? 'programs' : 'others');
  return /** @type {const} */ (['events', 'others', 'programs'])
    .map((id) => ({ id, games: games.filter((g) => of(g) === id) }))
    .filter((s) => s.games.length);
}

/** The library's filters: everything, the games Candela can follow, those with something set. */
export const FILTERS = /** @type {const} */ (['all', 'lighting', 'set']);

/**
 * Whether a search matches: every word is in one of `fields`.
 * @param {string} query @param {unknown[]} fields
 */
export function matches(query, fields) {
  const words = String(query || '').trim().toLowerCase().split(/\s+/).filter(Boolean);
  const text = fields.filter(Boolean).map(String).join(' ').toLowerCase();
  return words.every((w) => text.includes(w));
}

/**
 * The games a filter and a search show, in the order given. A search matches
 * every word against the name, the programs, the store and the catalogue id.
 * @param {LibraryGame[]} games @param {string} filter  one of FILTERS @param {string} [query]
 */
export function filterLibrary(games, filter, query = '') {
  return games
    .filter((g) => (filter === 'lighting' ? !!g.game : filter === 'set' ? g.set : true))
    .filter((g) => matches(query, [g.name, ...g.programs, g.store, g.game?.id]));
}

/** How many games each filter shows. @param {LibraryGame[]} games @returns {Record<string, number>} */
export const filterCounts = (games) => ({
  all: games.length,
  lighting: games.filter((g) => g.game).length,
  set: games.filter((g) => g.set).length,
});

/** The address of the side sheet of game `g`; of its own page when it has no program. @param {{ process: string, game?: Game | null }} g */
export const sheetHref = (g) => (g.process || !g.game ? `#/games/${SHEET_PART}/${encodeURIComponent(g.process)}` : `#/games/${encodeURIComponent(g.game.id)}`);

/**
 * The program a Games address opens in the side sheet (its key), or '' (none).
 * @param {string[]} rest  the address's parts after `#/games/`, decoded
 */
export const sheetOf = (rest) => (rest?.[0] === SHEET_PART && rest[1] ? programKey(rest[1]) : '');

/* ═══ Reactions to a game's events: looks, packs, and what they change ═══
   Ready-made reactions to a game's events: looks with plain names ("Gold
   ring", "Three red pulses"), packs of them for a whole game (Off, Subtle,
   Recommended, Intense), and the changes they make to a profile's reactions.

   A preset makes ordinary reactions (docs/develop/api/scene.md, "Scene": `{ enabled, event,
   effect, devices, scale_by_value, hold }`): nothing in the scene says where one
   came from. Which pack a game's reactions are is worked out by comparing them
   with each pack. Only reactions whose event starts with `<game id>.` are ever
   changed, and a reaction's `devices` is kept when its look changes.

   The Recommended packs of War Thunder and Minecraft are exactly
   the service's defaults (crates/candela-core/src/scene.rs,
   `war_thunder_reactions()`, and
   scene/minecraft.rs, `reactions()`). Strobes stay at
   3 flashes a second at most (WCAG 2.3.1). */

/**
 * @typedef {{ type: 'flash' | 'ripple' | 'pulse' | 'strobe' | 'sweep' | 'solid', color: string,
 *   duration_ms?: number, width?: number, origin?: null, count?: number, period_ms?: number,
 *   hz?: number, angle?: number, fade_ms?: number }} ReactionEffect
 * @typedef {{ id: string, label: string, effect: ReactionEffect, scale?: boolean, hold?: boolean }} Look
 *   `scale`: stronger with the event's value; `hold`: lasts while the event's
 *   state does (War Thunder's overspeed and over-G), the signal of the event's
 *   own name: a game's events that have a state name it after themselves
 *   (`state` in `GET /api/games`).
 * @typedef {{ name: string, description?: string, state?: string, meaning?: string }} GameEvent  An event, its name in
 *   full (`wt.kill`); `state`: the signal that lasts while what it starts does (`wt.overg`); `meaning`:
 *   what it means for the lights, as its adapter says (a key of BY_MEANING).
 * @typedef {'off' | 'subtle' | 'recommended' | 'intense'} PackId
 * @typedef {{ enabled?: boolean, event?: string, effect?: any, devices?: string[] | null,
 *   scale_by_value?: boolean, hold?: string }} Reaction
 */

/** The most flashes a second a strobe may have (WCAG 2.3.1). */
export const MAX_HZ = 3;

/** The packs, in the order they are offered. */
export const PACKS = /** @type {const} */ ([
  { id: 'off', get label() { return tr('off'); }, get text() { return tr('pack.offText'); } },
  { id: 'subtle', get label() { return tr('pack.subtle'); }, get text() { return tr('pack.subtleText'); } },
  { id: 'recommended', get label() { return tr('pack.recommended'); }, get text() { return tr('pack.recommendedText'); } },
  { id: 'intense', get label() { return tr('pack.intense'); }, get text() { return tr('pack.intenseText'); } },
]);

/** @param {string} id @param {() => string} label @param {ReactionEffect} effect @param {{ scale?: boolean, hold?: boolean }} [o] @returns {Look} */
const look = (id, label, effect, o = {}) => ({ id, get label() { return label(); }, effect, ...o });
const ripple = (/** @type {string} */ color, /** @type {number} */ ms, /** @type {number} */ width) => /** @type {ReactionEffect} */ ({ type: 'ripple', color, duration_ms: ms, width, origin: null });
const flash = (/** @type {string} */ color, /** @type {number} */ ms) => /** @type {ReactionEffect} */ ({ type: 'flash', color, duration_ms: ms });
const pulse = (/** @type {string} */ color, /** @type {number} */ count, /** @type {number} */ ms) => /** @type {ReactionEffect} */ ({ type: 'pulse', color, count, period_ms: ms });
const strobe = (/** @type {string} */ color, /** @type {number} */ ms) => /** @type {ReactionEffect} */ ({ type: 'strobe', color, duration_ms: ms, hz: MAX_HZ });
const sweep = (/** @type {string} */ color, /** @type {number} */ ms, /** @type {number} */ angle, /** @type {number} */ width) => /** @type {ReactionEffect} */ ({ type: 'sweep', color, duration_ms: ms, angle, width });
const solid = (/** @type {string} */ color, /** @type {number} */ ms, /** @type {number} */ fade) => /** @type {ReactionEffect} */ ({ type: 'solid', color, duration_ms: ms, fade_ms: fade });

// The house colours: War Thunder's defaults, and dimmer ones for Subtle.
const GOLD = '#ffbe00', RED = '#ff0000', GREEN = '#00ff50', WHITE = '#ffffff', AMBER = '#ffb000';
const DIM_GOLD = '#b38600', DIM_RED = '#a60000', DIM_GREEN = '#00a634', DIM_WHITE = '#8c8c8c', DIM_AMBER = '#a67300';

/** Every look, by id. @type {Readonly<Record<string, Look>>} */
export const LOOKS = Object.freeze(Object.fromEntries([
  // Something good: gold.
  look('gold_ring', () => tr('goldRing'), ripple(GOLD, 1600, 0.15)),
  look('soft_gold_ring', () => tr('faintGoldRing'), ripple(DIM_GOLD, 2200, 0.1)),
  look('big_gold_ring', () => tr('wideGoldRing'), ripple(GOLD, 1400, 0.3)),
  look('gold_sweep', () => tr('goldSweep'), sweep(GOLD, 1600, 0, 0.3)),
  look('gold_strobe', () => tr('goldStrobe'), strobe(GOLD, 1000)),
  look('warm_flash', () => tr('warmFlash'), flash('#ffe18c', 700)),
  look('purple_ring', () => tr('purpleRing'), ripple('#a040ff', 1400, 0.15)),
  look('soft_purple_ring', () => tr('faintPurpleRing'), ripple('#7030b3', 2000, 0.1)),
  look('purple_flash', () => tr('purpleFlash'), flash('#a040ff', 700)),
  look('green_ring', () => tr('greenRing'), ripple('#8cff28', 1600, 0.15)),
  look('blue_ring', () => tr('blueRing'), ripple('#2f7bff', 1400, 0.15)),
  look('cyan_sweep', () => tr('cyanSweep'), sweep('#00d0ff', 1200, 0, 0.25)),
  // Something hurt: red, orange, amber.
  look('red_flash_scaled', () => tr('redFlashStrongerWhenWorse'), flash(RED, 900), { scale: true }),
  look('red_flash', () => tr('redFlash'), flash(RED, 600)),
  look('short_red_flash', () => tr('shortRedFlash'), flash(RED, 300)),
  look('orange_pulses', () => tr('orangePulses'), pulse('#ff4600', 2, 700)),
  look('orange_flash', () => tr('orangeFlash'), flash('#ff2800', 1000)),
  look('orange_ring', () => tr('orangeBlastRing'), ripple('#ff4600', 1400, 0.3)),
  look('amber_pulses', () => tr('amberPulses'), pulse('#ffb000', 2, 600)),
  look('yellow_pulses', () => tr('yellowPulses'), pulse('#ffd400', 3, 700)),
  look('slow_red_pulses', () => tr('slowRedPulses'), pulse(RED, 2, 1200)),
  look('slow_red_pulses_hold', () => tr('slowRedPulsesWhileIt'), pulse(RED, 2, 1200), { hold: true }),
  look('red_hold', () => tr('redWhileItLasts'), flash(RED, 600), { hold: true }),
  // A state (too fast, too many G): steady while it lasts, no flashing.
  look('red_steady', () => tr('redWhileItLastsSteady'), solid(RED, 1000, 150), { hold: true }),
  look('amber_steady', () => tr('amberWhileItLasts'), solid(AMBER, 1000, 150), { hold: true }),
  look('soft_amber_steady', () => tr('faintAmberWhileItLasts'), solid(DIM_AMBER, 1000, 300), { hold: true }),
  look('blue_steady', () => tr('blueWhileItLasts'), solid('#005aff', 1000, 150), { hold: true }),
  look('green_steady', () => tr('greenWhileItLasts'), solid(GREEN, 1000, 150), { hold: true }),
  look('amber_pulses_hold', () => tr('amberPulsesWhileItLasts'), pulse(AMBER, 2, 500), { hold: true }),
  // Gone: strong red.
  look('three_red_pulses', () => tr('threeRedPulses'), pulse(RED, 3, 800)),
  look('one_red_pulse', () => tr('oneSlowRedPulse'), pulse(DIM_RED, 1, 1400)),
  look('red_strobe', () => tr('redStrobe'), strobe(RED, 1500)),
  // The end of a match: a sweep, green for a win, red the other way for a loss.
  look('green_sweep', () => tr('greenSweep'), sweep(GREEN, 2000, 0, 0.25)),
  look('soft_green_sweep', () => tr('slowGreenSweep'), sweep(DIM_GREEN, 2800, 0, 0.35)),
  look('green_pulses', () => tr('fourGreenPulses'), pulse(GREEN, 4, 500)),
  look('red_sweep', () => tr('redSweep'), sweep(RED, 2000, 180, 0.25)),
  look('soft_red_sweep', () => tr('slowRedSweep'), sweep(DIM_RED, 2800, 180, 0.35)),
  look('blue_sweep', () => tr('blueSweep'), sweep('#2f7bff', 1500, 0, 0.3)),
  look('orange_sweep', () => tr('orangeSweep'), sweep('#ff7a00', 1500, 0, 0.3)),
  // A start, and anything else.
  look('start_sweep', () => tr('whiteSweep'), sweep(WHITE, 900, 0, 0.3)),
  look('soft_start_sweep', () => tr('faintWhiteSweep'), sweep(DIM_WHITE, 1200, 0, 0.3)),
  look('green_flash', () => tr('greenFlash'), flash(GREEN, 600)),
  look('white_flash', () => tr('whiteFlash'), flash(WHITE, 450)),
  look('soft_white_flash', () => tr('faintWhiteFlash'), flash(DIM_WHITE, 700)),
  look('blinding_flash', () => tr('blindingWhite'), flash(WHITE, 2500)),
  look('indigo_sweep', () => tr('nightSweep'), sweep('#3a2aff', 2500, 0, 0.5)),
  look('morning_sweep', () => tr('morningSweep'), sweep('#ffb000', 2500, 0, 0.5)),
].map((l) => [l.id, Object.freeze(l)])));

/** A pack's looks for one event: Subtle, Recommended, Intense (null: nothing). @typedef {[string | null, string | null, string | null]} Row */

/** What each kind of event gets, by meaning, for games without a table (or events a table lacks). @type {Record<string, Row>} */
const BY_MEANING = {
  win: ['soft_green_sweep', 'green_sweep', 'green_pulses'],
  good: ['soft_gold_ring', 'gold_ring', 'big_gold_ring'],
  level: [null, 'purple_ring', 'purple_ring'],
  hit: [null, 'warm_flash', 'warm_flash'],
  hurt: [null, 'red_flash', 'red_flash'],
  hurt_value: [null, 'red_flash_scaled', 'red_flash_scaled'],
  low_health: [null, 'slow_red_pulses', 'slow_red_pulses'],
  warn: [null, 'amber_pulses', 'amber_pulses'],
  fire: [null, 'orange_pulses', 'orange_pulses'],
  death: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
  loss: ['soft_red_sweep', 'red_sweep', 'red_sweep'],
  start: [null, 'soft_start_sweep', 'start_sweep'],
  end: [null, null, null],
  other: [null, null, 'white_flash'],
};

/** The flags, laps and knocks of circuit racing, the same in every racing simulator. @type {Readonly<Record<string, Row>>} */
const ON_THE_TRACK = {
  collision: [null, 'red_flash', 'red_flash'],
  yellow_flag: [null, 'yellow_pulses', 'yellow_pulses'],
  blue_flag: [null, 'blue_sweep', 'blue_sweep'],
  black_flag: ['soft_red_sweep', 'red_sweep', 'red_sweep'],
  chequered_flag: [null, 'start_sweep', 'start_sweep'],
  penalty: [null, 'amber_pulses', 'amber_pulses'],
  low_fuel: [null, null, 'amber_pulses'],
  pit_entry: [null, null, 'blue_ring'],
  lap: [null, null, 'soft_white_flash'],
  redline: [null, null, 'short_red_flash'],
  // Every place: too often for lights.
  position_gained: [null, null, null],
  position_lost: [null, null, null],
};

/** What Path of Exile's log says, the same in both games. @type {Readonly<Record<string, Row>>} */
const IN_EXILE = {
  died: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
  level_up: ['soft_gold_ring', 'gold_ring', 'big_gold_ring'],
  // Every door and waypoint: only in Intense.
  area: [null, null, 'soft_white_flash'],
};

/** What the two truck simulators' telemetry says. @type {Readonly<Record<string, Row>>} */
const TRUCKS = {
  engine_start: [null, 'soft_start_sweep', 'start_sweep'],
  fuel_warning: [null, 'amber_pulses', 'amber_pulses'],
  // Every stop at the lights and every pause: too often for lights.
  engine_stop: [null, null, null],
  parking_brake: [null, null, null],
  paused: [null, null, null],
};

/** Elite Dangerous's events, from the journal: good news in green and cyan, warnings in amber. @type {Readonly<Record<string, Row>>} */
const ELITE = {
  kill: ['soft_gold_ring', 'gold_ring', 'big_gold_ring'],
  died: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
  hull_damage: [null, 'red_flash', 'red_flash'],
  shields_down: [null, 'amber_pulses', 'amber_pulses'],
  shields_up: [null, null, 'cyan_sweep'],
  under_attack: [null, 'amber_pulses', 'amber_pulses'],
  interdicted: [null, 'amber_pulses', 'amber_pulses'],
  heat_warning: [null, 'orange_pulses', 'orange_pulses'],
  jump: [null, null, 'blue_ring'],
  docked: [null, null, 'soft_green_sweep'],
  undocked: [null, null, null],
};

/**
 * The packs of the games Candela knows, by game id, then by event (without the
 * game's prefix), in the order reactions are added.
 * @type {Readonly<Record<string, Readonly<Record<string, Row>>>>}
 */
export const GAME_PACKS = Object.freeze({
  // Recommended: the service's defaults, in their order.
  wt: {
    kill: ['soft_gold_ring', 'gold_ring', 'big_gold_ring'],
    hit: [null, 'warm_flash', 'warm_flash'],
    hit_taken: [null, 'red_flash_scaled', 'red_flash_scaled'],
    fire: [null, 'orange_pulses', 'orange_pulses'],
    crew_lost: [null, 'orange_flash', 'orange_flash'],
    destroyed: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
    mission_success: ['soft_green_sweep', 'green_sweep', 'green_pulses'],
    mission_fail: ['soft_red_sweep', 'red_sweep', 'red_sweep'],
    overspeed: ['red_hold', 'red_hold', 'red_hold'],
    overg: ['soft_amber_steady', 'amber_steady', 'amber_pulses_hold'],
    achievement: [null, null, 'purple_ring'],
    low_fuel: [null, null, 'amber_pulses'],
    match_start: [null, null, 'soft_start_sweep'],
    match_end: [null, null, null],
  },
  // Recommended: the service's defaults (scene/minecraft.rs, `reactions()`), in
  // their order. What lasts (the Nether, water, fire) is a tint: gameLayers().
  minecraft: {
    damage: [null, 'red_flash_scaled', 'red_flash_scaled'],
    low_health: ['one_red_pulse', 'slow_red_pulses_hold', 'slow_red_pulses_hold'],
    death: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
    level_up: [null, 'green_ring', 'green_ring'],
    totem: ['soft_gold_ring', 'gold_ring', 'big_gold_ring'],
    respawn: [null, null, 'soft_start_sweep'],
    fire: [null, null, 'orange_pulses'],
    lava: [null, null, 'orange_flash'],
    out_of_air: [null, null, 'blue_ring'],
    hungry: [null, null, 'amber_pulses'],
    poisoned: [null, null, 'green_flash'],
    withered: [null, null, 'purple_flash'],
    entered_nether: [null, null, 'orange_sweep'],
    entered_end: [null, null, 'purple_ring'],
    thunderstorm: [null, null, 'white_flash'],
    nightfall: [null, null, 'indigo_sweep'],
    sunrise: [null, null, 'morning_sweep'],
    // Every dive, shower and visit to the menus: too often for lights.
    entered_overworld: [null, null, null],
    underwater: [null, null, null],
    surfaced: [null, null, null],
    rain: [null, null, null],
    rain_stop: [null, null, null],
    joined_world: [null, null, null],
    left_world: [null, null, null],
  },
  // Coding agents (lib/agents.js), no game: the lights their module adds.
  agents: {
    waiting: ['amber_steady', 'amber_steady', 'amber_steady'],
    working: [null, 'blue_steady', 'blue_steady'],
    done: [null, 'green_steady', 'green_steady'],
  },
  cs2: {
    kill: ['soft_gold_ring', 'gold_ring', 'big_gold_ring'],
    headshot: [null, 'warm_flash', 'gold_strobe'],
    hurt: [null, 'red_flash_scaled', 'red_flash_scaled'],
    low_health: [null, 'slow_red_pulses', 'slow_red_pulses'],
    died: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
    flashed: [null, 'blinding_flash', 'blinding_flash'],
    mvp: [null, 'gold_sweep', 'gold_strobe'],
    round_start: [null, null, 'soft_start_sweep'],
    round_won: ['soft_green_sweep', 'green_sweep', 'green_pulses'],
    round_lost: ['soft_red_sweep', 'red_sweep', 'red_sweep'],
    bomb_planted: [null, 'amber_pulses', 'amber_pulses'],
    bomb_exploded: [null, 'orange_ring', 'orange_ring'],
    bomb_defused: [null, 'cyan_sweep', 'cyan_sweep'],
  },
  dota2: {
    kill: ['soft_gold_ring', 'gold_ring', 'big_gold_ring'],
    assist: [null, null, 'warm_flash'],
    died: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
    respawned: [null, 'soft_start_sweep', 'start_sweep'],
    level_up: [null, 'purple_ring', 'purple_ring'],
    hurt: [null, null, 'red_flash_scaled'],
    low_health: [null, 'slow_red_pulses', 'slow_red_pulses'],
    stunned: [null, null, 'soft_white_flash'],
    silenced: [null, null, 'soft_white_flash'],
    hexed: [null, null, 'soft_white_flash'],
    smoked: [null, null, null],
    night: [null, null, 'indigo_sweep'],
    day: [null, null, 'morning_sweep'],
    horn: [null, 'start_sweep', 'start_sweep'],
    won: ['soft_green_sweep', 'green_sweep', 'green_pulses'],
    lost: ['soft_red_sweep', 'red_sweep', 'red_sweep'],
  },
  rocket_league: {
    goal_for: ['soft_gold_ring', 'gold_sweep', 'gold_strobe'],
    goal_against: [null, 'red_flash', 'red_sweep'],
    kickoff: [null, 'soft_start_sweep', 'start_sweep'],
    overtime: [null, 'amber_pulses', 'amber_pulses'],
    demolition: [null, 'orange_flash', 'orange_ring'],
    save: [null, null, 'cyan_sweep'],
    crossbar: [null, null, 'white_flash'],
    blue_won: [null, 'blue_sweep', 'blue_sweep'],
    orange_won: [null, 'orange_sweep', 'orange_sweep'],
    // Either team's goal, every touch and the replays: the events above say it better, or too often.
    goal: [null, null, null],
    blue_goal: [null, null, null],
    orange_goal: [null, null, null],
    match_start: [null, null, null],
    match_end: [null, null, null],
    ball_hit: [null, null, null],
    replay_start: [null, null, null],
    replay_end: [null, null, null],
  },
  f1_25: {
    start_light: [null, 'short_red_flash', 'short_red_flash'],
    lights_out: [null, 'green_flash', 'green_flash'],
    race_won: ['soft_gold_ring', 'gold_sweep', 'gold_strobe'],
    my_fastest_lap: ['soft_purple_ring', 'purple_ring', 'purple_ring'],
    fastest_lap: [null, null, 'purple_flash'],
    overtake: [null, 'warm_flash', 'gold_ring'],
    overtaken: [null, null, 'red_flash'],
    collision: [null, 'red_flash', 'red_flash'],
    penalty: [null, 'amber_pulses', 'amber_pulses'],
    safety_car: [null, 'yellow_pulses', 'yellow_pulses'],
    yellow_flag: [null, 'yellow_pulses', 'yellow_pulses'],
    red_flag: [null, 'red_sweep', 'red_sweep'],
    chequered_flag: [null, 'start_sweep', 'start_sweep'],
    drs_open: [null, null, 'cyan_sweep'],
    pit_entry: [null, null, 'blue_ring'],
    lap: [null, null, 'soft_white_flash'],
    // Every shift and every place: too often for lights.
    gear_up: [null, null, null],
    position_gained: [null, null, null],
    position_lost: [null, null, null],
    session_start: [null, null, null],
    session_end: [null, null, null],
  },
  forza: {
    race_start: ['soft_start_sweep', 'start_sweep', 'start_sweep'],
    lap: [null, 'soft_white_flash', 'white_flash'],
    hard_braking: [null, null, 'red_flash'],
    race_end: [null, null, null],
  },
  forza_motorsport: {
    race_start: ['soft_start_sweep', 'start_sweep', 'start_sweep'],
    lap: [null, 'soft_white_flash', 'white_flash'],
    hard_braking: [null, null, 'red_flash'],
    redline: [null, null, 'short_red_flash'],
    race_end: [null, null, null],
  },
  ets2: TRUCKS,
  ats: TRUCKS,
  dcs: {
    high_g: [null, 'amber_pulses', 'amber_pulses'],
    gear_down: [null, null, 'soft_white_flash'],
    gear_up: [null, null, 'soft_white_flash'],
    airbrake_out: [null, null, null],
  },
  // The journal and the Python script give the same events.
  elite_journal: ELITE,
  elite: { ...ELITE, hull_damage: [null, 'red_flash_scaled', 'red_flash_scaled'] },
  votv: {
    damage: [null, 'red_flash_scaled', 'red_flash_scaled'],
    fire: [null, 'orange_pulses', 'orange_pulses'],
    death: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
    alarm: [null, 'amber_pulses', 'amber_pulses'],
    radiation: [null, 'amber_pulses', 'amber_pulses'],
    red_sky: [null, null, 'red_sweep'],
    lightning: [null, null, 'white_flash'],
    hungry: [null, null, 'amber_pulses'],
    tired: [null, null, 'amber_pulses'],
    exhausted: [null, null, 'amber_pulses'],
    fell_asleep: [null, null, 'indigo_sweep'],
    woke_up: [null, null, 'morning_sweep'],
    // What ends or comes and goes with the weather: the events above say it.
    fire_out: [null, null, null],
    alarm_off: [null, null, null],
    rain: [null, null, null],
    rain_stop: [null, null, null],
  },
  beamng: {
    crash: [null, 'red_flash_scaled', 'red_flash_scaled'],
    overheating: [null, 'orange_pulses', 'orange_pulses'],
    oil_warning: [null, 'amber_pulses', 'amber_pulses'],
    low_fuel: [null, null, 'amber_pulses'],
    battery_warning: [null, null, 'amber_pulses'],
    shift_light: [null, null, 'short_red_flash'],
    // Every parking place: too often for lights.
    handbrake: [null, null, null],
  },
  wreckfest2: {
    kill: ['soft_gold_ring', 'gold_ring', 'big_gold_ring'],
    hurt: [null, 'red_flash_scaled', 'red_flash_scaled'],
    low_health: [null, 'slow_red_pulses', 'slow_red_pulses'],
    wrecked: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
    race_start: ['soft_start_sweep', 'start_sweep', 'start_sweep'],
    last_lap: [null, 'amber_pulses', 'amber_pulses'],
    finished: ['soft_green_sweep', 'green_sweep', 'green_pulses'],
    lap: [null, null, 'soft_white_flash'],
    redline: [null, null, 'short_red_flash'],
    // Places change all the time in a derby race: too often for lights.
    position_gained: [null, null, null],
    position_lost: [null, null, null],
  },
  forza_horizon6: {
    race_start: ['soft_start_sweep', 'start_sweep', 'start_sweep'],
    lap: [null, 'soft_white_flash', 'white_flash'],
    hard_braking: [null, null, 'red_flash'],
    redline: [null, null, 'short_red_flash'],
    race_end: [null, null, null],
  },
  ea_wrc: {
    crash: [null, 'red_flash_scaled', 'red_flash_scaled'],
    stage_start: ['soft_start_sweep', 'start_sweep', 'start_sweep'],
    finished: ['soft_green_sweep', 'green_sweep', 'green_pulses'],
    shift_light: [null, null, 'short_red_flash'],
    // Every hairpin: too often for lights.
    handbrake: [null, null, null],
  },
  dirt_rally2: {
    crash: [null, 'red_flash_scaled', 'red_flash_scaled'],
    finished: ['soft_green_sweep', 'green_sweep', 'green_pulses'],
    redline: [null, null, 'short_red_flash'],
  },
  live_for_speed: {
    oil_warning: [null, 'amber_pulses', 'amber_pulses'],
    low_fuel: [null, null, 'amber_pulses'],
    battery_warning: [null, null, 'amber_pulses'],
    shift_light: [null, null, 'short_red_flash'],
    handbrake: [null, null, null],
  },
  raceroom: {
    start_light: [null, 'short_red_flash', 'short_red_flash'],
    lights_out: [null, 'green_flash', 'green_flash'],
    ...ON_THE_TRACK,
    drs_open: [null, null, 'cyan_sweep'],
  },
  automobilista2: {
    race_start: [null, 'green_flash', 'green_flash'],
    ...ON_THE_TRACK,
    red_flag: [null, 'red_sweep', 'red_sweep'],
    spin: [null, null, 'white_flash'],
    engine_warning: [null, 'amber_pulses', 'amber_pulses'],
  },
  assetto_corsa: { ...ON_THE_TRACK },
  assetto_corsa_competizione: { ...ON_THE_TRACK },
  fallout4: {
    hurt: [null, 'red_flash_scaled', 'red_flash_scaled'],
    low_health: [null, 'slow_red_pulses', 'slow_red_pulses'],
    died: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
    level_up: ['soft_gold_ring', 'gold_ring', 'big_gold_ring'],
    crippled: [null, 'amber_pulses', 'amber_pulses'],
    // The Pip-Boy's own green.
    vats: [null, 'green_flash', 'green_flash'],
    overweight: [null, null, 'amber_pulses'],
  },
  guild_wars2: {
    combat_start: [null, 'orange_flash', 'orange_flash'],
    mounted: [null, null, 'cyan_sweep'],
    map_change: [null, null, 'soft_start_sweep'],
    combat_end: [null, null, null],
    dismounted: [null, null, null],
  },
  eve_online: {
    hurt: [null, 'red_flash_scaled', 'red_flash_scaled'],
    // Every shot of every gun: only in Intense.
    hit: [null, null, 'warm_flash'],
  },
  swtor: {
    kill: ['soft_gold_ring', 'gold_ring', 'big_gold_ring'],
    hurt: [null, 'red_flash_scaled', 'red_flash_scaled'],
    low_health: [null, 'slow_red_pulses', 'slow_red_pulses'],
    died: ['one_red_pulse', 'three_red_pulses', 'red_strobe'],
    healed: [null, null, 'green_flash'],
    combat_start: [null, null, 'orange_flash'],
    // Every blow: too often for lights.
    hit: [null, null, null],
    combat_end: [null, null, null],
  },
  path_of_exile: { ...IN_EXILE },
  path_of_exile2: { ...IN_EXILE },
});

/* ─── Events: names and meanings ─── */

/** An event's name in full: `kill` of `wt` is `wt.kill`. @param {string} gameId @param {string} name */
export const fullName = (gameId, name) => (String(name).startsWith(`${gameId}.`) ? String(name) : `${gameId}.${name}`);

/** An event's name without its game's prefix. @param {string} gameId @param {string} name */
export const shortName = (gameId, name) => (String(name).startsWith(`${gameId}.`) ? String(name).slice(gameId.length + 1) : String(name));

/** Whether reaction event `event` is one of game `gameId`'s (its name or a pattern starting `<id>.`). @param {string} gameId @param {unknown} event */
export const ofGame = (gameId, event) => typeof event === 'string' && event.startsWith(`${gameId}.`);

/**
 * What an event means for the lights, from its name and description: a win, a
 * loss, something good (a kill, a goal), a hit dealt, getting hurt, a warning, a
 * death, a start, an end, or something else.
 * @param {string} name  Without the game's prefix.
 * @param {string} [description]
 */
export function meaning(name, description = '') {
  const words = new Set(String(name).toLowerCase().split(/[^a-z0-9]+/).filter(Boolean));
  const has = (/** @type {string[]} */ list) => list.some((w) => words.has(w));
  const valued = /\bvalue is\b/i.test(description);
  if (has(['died', 'death', 'dead', 'destroyed', 'killed', 'eliminated', 'wasted', 'wrecked'])) return 'death';
  if (has(['defeat', 'lost', 'lose', 'loss', 'fail', 'failed', 'against']) || (words.has('game') && words.has('over'))) return 'loss';
  if (has(['won', 'win', 'wins', 'victory', 'mvp', 'success', 'champion', 'chequered', 'podium'])) return 'win';
  if (has(['start', 'started', 'kickoff', 'horn', 'respawn', 'respawned', 'spawn', 'spawned', 'begin', 'go', 'countdown']) || (words.has('lights') && words.has('out'))) return 'start';
  if (has(['end', 'ended', 'stop', 'stopped', 'off', 'out', 'over', 'paused', 'menu'])) return 'end';
  if (has(['level', 'levelup', 'rank', 'promoted'])) return 'level';
  if (has(['low', 'health']) && words.has('health')) return 'low_health';
  if (has(['fire', 'burning', 'burn'])) return 'fire';
  if (has(['taken', 'hurt', 'damage', 'damaged', 'hull', 'attack', 'attacked', 'collision', 'crash', 'crashed', 'shot', 'injured', 'stunned', 'demolished'])) return valued ? 'hurt_value' : 'hurt';
  if (has(['low', 'fuel', 'heat', 'warning', 'alarm', 'danger', 'penalty', 'radiation', 'shields', 'overtime', 'planted'])) return 'warn';
  if (has(['kill', 'kills', 'headshot', 'assist', 'goal', 'score', 'scored', 'achievement', 'award', 'fastest', 'overtake', 'save', 'defused', 'streak', 'combo', 'bonus', 'gained', 'record'])) return 'good';
  if (has(['hit', 'hits'])) return 'hit';
  return 'other';
}

/** The row of looks of one event. @param {string} gameId @param {GameEvent} ev @returns {Row} */
function rowOf(gameId, ev) {
  const short = shortName(gameId, ev.name);
  const said = typeof ev.meaning === 'string' && Object.hasOwn(BY_MEANING, ev.meaning) ? ev.meaning : null;
  return GAME_PACKS[gameId]?.[short] || BY_MEANING[said ?? meaning(short, ev.description)] || BY_MEANING.other;
}

/** Where a pack is in a row (off: none). @param {PackId} pack */
const packIndex = (pack) => ({ subtle: 0, recommended: 1, intense: 2 })[/** @type {'subtle'} */ (pack)] ?? -1;

/**
 * The look pack `pack` gives event `ev` of game `gameId`, or null (nothing happens).
 * @param {string} gameId @param {GameEvent} ev @param {PackId} pack
 * @returns {Look | null}
 */
export function lookFor(gameId, ev, pack) {
  const i = packIndex(pack);
  const id = i < 0 ? null : rowOf(gameId, ev)[i];
  return id ? LOOKS[id] || null : null;
}

/** The looks that stay on while a state lasts, offered for every event that has one. */
const STEADY_LOOKS = ['red_steady', 'amber_steady'];

/** Whether event `ev` starts a state a reaction can last for (`state` in `GET /api/games`). @param {GameEvent} ev */
export const hasState = (ev) => typeof ev?.state === 'string' && ev.state !== '';

/**
 * The few looks offered for an event: the packs' (Recommended's first), the
 * steady ones for an event with a state, then one neutral flash (first when no
 * pack lights the event), at most `max`
 * (six for an event with a state). Looks that last while a state does are only
 * offered for an event that has one (or whose pack has them).
 * @param {string} gameId @param {GameEvent} ev @param {number} [max]
 * @returns {Look[]}
 */
export function looksFor(gameId, ev, max = hasState(ev) ? 6 : 4) {
  const [subtle, rec, intense] = rowOf(gameId, ev);
  const steady = hasState(ev) ? STEADY_LOOKS : [];
  const own = [rec, intense, subtle].filter(Boolean);
  // An event no pack lights (Back in the hangar) still starts with the plain flash.
  const ids = [...new Set([...own, ...(own.length ? [] : ['white_flash']), ...steady, 'white_flash'])];
  return ids.slice(0, max).map((id) => LOOKS[/** @type {string} */ (id)]);
}

/**
 * The game's events in the order their reactions are added: those of its table
 * first, in the table's order (War Thunder's as the service adds them), then
 * the others as the game lists them. Names in full; no event twice.
 * @param {string} gameId @param {GameEvent[]} events
 * @returns {GameEvent[]}
 */
export function orderEvents(gameId, events) {
  const seen = new Set();
  const list = [];
  for (const e of events || []) {
    if (!isObj(e) || typeof e.name !== 'string' || !e.name) continue;
    const name = fullName(gameId, e.name);
    if (seen.has(name)) continue;
    seen.add(name);
    list.push({ ...e, name });
  }
  const order = Object.keys(GAME_PACKS[gameId] || {});
  const at = (/** @type {GameEvent} */ e) => { const i = order.indexOf(shortName(gameId, e.name)); return i < 0 ? order.length : i; };
  return list.map((e, i) => ({ e, i })).sort((a, b) => at(a.e) - at(b.e) || a.i - b.i).map(({ e }) => e);
}

/* ─── Reactions and looks ─── */

/** The defaults the service fills in for each animation (crates/candela-core/src/reactions.rs). */
const DEFAULTS = {
  flash: { duration_ms: 450 },
  ripple: { duration_ms: 900, width: 0.12, origin: null },
  pulse: { count: 3, period_ms: 300 },
  strobe: { duration_ms: 600, hz: 3 },
  sweep: { duration_ms: 700, angle: 0, width: 0.2 },
  solid: { duration_ms: 1000, fade_ms: 150 },
};

/** A copy of a look's effect. @param {Look} l @returns {ReactionEffect} */
const effectOf = (l) => ({ ...l.effect });

/**
 * The reaction look `l` makes for event `event`.
 * @param {Look} l @param {string} event
 * @returns {Reaction}
 */
export function reactionOf(l, event) {
  /** @type {Reaction} */
  const r = { enabled: true, event, effect: effectOf(l), devices: null, scale_by_value: !!l.scale };
  if (l.hold) r.hold = event;
  return r;
}

/** Two numbers the same as the service keeps them (32-bit floats). @param {unknown} a @param {unknown} b */
const near = (a, b) => (typeof a === 'number' && typeof b === 'number' ? Math.abs(a - b) < 1e-4 : a === b);

/**
 * Whether reaction `r` plays look `l` (its devices aside; whether it is on aside).
 * @param {Reaction} r @param {Look} l
 */
export function isLook(r, l) {
  const e = r?.effect;
  if (!isObj(e) || e.type !== l.effect.type) return false;
  if (String(e.color || '').toLowerCase() !== l.effect.color.toLowerCase()) return false;
  const d = /** @type {Record<string, unknown>} */ (DEFAULTS[l.effect.type] || {});
  for (const k of Object.keys(d)) {
    const want = /** @type {Record<string, unknown>} */ (l.effect)[k] ?? d[k];
    const have = e[k] ?? d[k];
    if (k === 'origin' ? (have ?? null) !== (want ?? null) : !near(have, want)) return false;
  }
  if (!!r.scale_by_value !== !!l.scale) return false;
  const hold = typeof r.hold === 'string' && r.hold ? r.hold : null;
  return l.hold ? hold === r.event : hold === null;
}

/** The look among `looks` reaction `r` plays, or null (one of the user's own). @param {Reaction} r @param {Look[]} [looks] */
export function lookOf(r, looks = Object.values(LOOKS)) {
  return looks.find((l) => isLook(r, l)) || null;
}

/** The reactions to exactly event `event` (not patterns), with where they are. @param {Reaction[]} reactions @param {string} event */
export function reactionsTo(reactions, event) {
  return (reactions || []).map((r, i) => ({ r, i })).filter(({ r }) => isObj(r) && r.event === event);
}

/**
 * The reaction to `event` the page shows: the first one on, else the first one.
 * @param {Reaction[]} reactions @param {string} event
 * @returns {Reaction | null}
 */
export function shownReaction(reactions, event) {
  const all = reactionsTo(reactions, event);
  return (all.find(({ r }) => r.enabled !== false) || all[0])?.r || null;
}

/**
 * The reactions with event `event` set to look `l` (null: nothing happens). The
 * first reaction to it takes the look and is on, keeping its devices, and any
 * others to it go off; without one, a new one is added at the end. With null,
 * every reaction to it goes off and stays, so its look can come back.
 * @param {Reaction[]} reactions @param {string} event @param {Look | null} l
 * @returns {Reaction[]}  A new list; reactions it changes are new objects.
 */
export function setLook(reactions, event, l) {
  const list = [...(reactions || [])];
  const mine = reactionsTo(list, event);
  if (!l) {
    for (const { r, i } of mine) if (r.enabled !== false) list[i] = { ...r, enabled: false };
    return list;
  }
  if (!mine.length) { list.push(reactionOf(l, event)); return list; }
  const keep = mine.find(({ r }) => r.enabled !== false && isLook(r, l)) || mine.find(({ r }) => r.enabled !== false) || mine[0];
  for (const { r, i } of mine) {
    if (i === keep.i) {
      // One that plays it already stays as it is.
      if (r.enabled === false || !isLook(r, l)) list[i] = { ...reactionOf(l, event), devices: r.devices ?? null };
    } else if (r.enabled !== false) list[i] = { ...r, enabled: false };
  }
  return list;
}

/**
 * Turns event `event`'s reaction on or off. On: the reaction to it there was
 * goes on as it was (the user's own look too), else look `l` is added. Off: every
 * reaction to it goes off.
 * @param {Reaction[]} reactions @param {string} event @param {boolean} on @param {Look} l
 * @returns {Reaction[]}
 */
export function setOn(reactions, event, on, l) {
  if (!on) return setLook(reactions, event, null);
  const list = [...(reactions || [])];
  const mine = reactionsTo(list, event);
  if (!mine.length) { list.push(reactionOf(l, event)); return list; }
  if (mine.some(({ r }) => r.enabled !== false)) return list;
  list[mine[0].i] = { ...mine[0].r, enabled: true };
  return list;
}

/**
 * The reactions with pack `pack` for game `gameId`: each of its events gets the
 * pack's look (or nothing), as setLook() does; Off also turns off the game's
 * other reactions (patterns such as `wt.*`, events it no longer lists). Other
 * games' and the user's other reactions are left alone, in their places.
 * @param {Reaction[]} reactions @param {string} gameId @param {GameEvent[]} events @param {PackId} pack
 * @returns {Reaction[]}
 */
export function applyPack(reactions, gameId, events, pack) {
  let list = [...(reactions || [])];
  for (const ev of orderEvents(gameId, events)) list = setLook(list, ev.name, lookFor(gameId, ev, pack));
  if (pack === 'off') list = list.map((r) => (isObj(r) && ofGame(gameId, r.event) && r.enabled !== false ? { ...r, enabled: false } : r));
  return list;
}

/**
 * The reactions a profile gets when game `gameId` is added from its template:
 * the Recommended pack, unless the profile already has a reaction to the game
 * (on or off) or the pack lights nothing. Null: leave the profile as it is.
 * @param {Reaction[]} reactions @param {string} gameId @param {GameEvent[]} events
 * @returns {Reaction[] | null}
 */
export function firstReactions(reactions, gameId, events) {
  const list = Array.isArray(reactions) ? reactions : [];
  if (list.some((r) => isObj(r) && ofGame(gameId, r.event))) return null;
  const next = applyPack(list, gameId, events, 'recommended');
  return next.length > list.length ? next : null;
}

/**
 * Which pack game `gameId`'s reactions are now: each of its events plays the
 * pack's look and nothing else, or nothing where the pack has nothing (Off: none
 * of the game's reactions is on). '' when none fits: the user's own mix.
 * @param {Reaction[]} reactions @param {string} gameId @param {GameEvent[]} events
 * @returns {PackId | ''}
 */
export function packOf(reactions, gameId, events) {
  const evs = orderEvents(gameId, events);
  const on = (reactions || []).filter((r) => isObj(r) && r.enabled !== false);
  if (!on.some((r) => ofGame(gameId, r.event))) return 'off';
  for (const { id } of PACKS) {
    if (id === 'off') continue;
    const fits = evs.every((ev) => {
      const l = lookFor(gameId, ev, id);
      const mine = on.filter((r) => r.event === ev.name);
      return l ? mine.length === 1 && isLook(mine[0], l) : mine.length === 0;
    });
    if (fits) return id;
  }
  return '';
}

/** War Thunder's warnings: it offers them only with a table of aircraft limits, which the user brings. */
const WITH_A_TABLE = Object.freeze(['wt.overspeed', 'wt.overg']);

/**
 * Whether something can start a reaction to `event`: a warning of War Thunder's
 * can't without the table, so a reaction kept in a profile isn't shown nor counted
 * then (it stays in the profile). `events`: the game's, as far as they are known.
 * @param {unknown} event @param {GameEvent[] | null} [events]
 */
const canStart = (event, events) => !WITH_A_TABLE.includes(/** @type {string} */ (event)) || !events?.length || events.some((ev) => ev.name === event);

/** How many of game `gameId`'s reactions are on. @param {Reaction[]} reactions @param {string} gameId @param {GameEvent[] | null} [events] */
export const countOn = (reactions, gameId, events) => (reactions || [])
  .filter((r) => isObj(r) && r.enabled !== false && ofGame(gameId, r.event) && canStart(r.event, events)).length;

/**
 * Takes a change to game `gameId`'s reactions back: its reactions as they were
 * in `before`, everything else as it is now. When nothing else changed meanwhile
 * that is `before` itself.
 * @param {Reaction[]} now @param {Reaction[]} before @param {string} gameId
 * @returns {Reaction[]}
 */
export function undoGame(now, before, gameId) {
  const others = (/** @type {Reaction[]} */ list) => JSON.stringify((list || []).filter((r) => !(isObj(r) && ofGame(gameId, r.event))));
  if (others(now) === others(before)) return [...before];
  return [...(now || []).filter((r) => !(isObj(r) && ofGame(gameId, r.event))), ...(before || []).filter((r) => isObj(r) && ofGame(gameId, r.event))];
}

/* ─── Tints: layers that show while a game's state lasts ─── */

/**
 * The layers among a profile's `layers` that follow game `gameId`: their opacity
 * is bound to one of its signals, so they show only while it is on (Minecraft's
 * Nether, water and fire; crates/candela-core/src/scene/minecraft.rs).
 * @param {any[] | undefined} layers @param {string} gameId @returns {any[]}
 */
export const gameLayers = (layers, gameId) => (Array.isArray(layers) ? layers : []).filter((l) => isObj(l) && isObj(l.opacity) && ofGame(gameId, l.opacity.signal));

/** How many of game `gameId`'s tints are on. @param {any[] | undefined} layers @param {string} gameId */
export const tintsOn = (layers, gameId) => gameLayers(layers, gameId).filter((l) => l.enabled !== false).length;

/** The layers with game `gameId`'s tints on or off, the others as they are. @param {any[] | undefined} layers @param {string} gameId @param {boolean} on @returns {any[]} */
export function setTints(layers, gameId, on) {
  const mine = new Set(gameLayers(layers, gameId));
  return (Array.isArray(layers) ? layers : []).map((l) => (mine.has(l) && (l.enabled !== false) !== on ? { ...l, enabled: on } : l));
}

/** The layers `now` with game `gameId`'s tints on or off as they were in `before` (by name; one not there then stays). @param {any[] | undefined} now @param {any[] | undefined} before @param {string} gameId @returns {any[]} */
export function undoTints(now, before, gameId) {
  const was = new Map(gameLayers(before, gameId).map((l) => [l.name, l.enabled !== false]));
  const mine = new Set(gameLayers(now, gameId));
  return (Array.isArray(now) ? now : []).map((l) => {
    const on = mine.has(l) ? was.get(l.name) : undefined;
    return on === undefined || on === (l.enabled !== false) ? l : { ...l, enabled: on };
  });
}

/**
 * An event's description as a heading and a note: "You were hit; the value is
 * 0.5, or 1 for severe damage (needs player_name)" → "You were hit", "The value
 * is 0.5, or 1 for severe damage. Needs your in-game name."
 * @param {GameEvent} ev @param {string} gameId
 * @returns {{ title: string, note: string }}
 */
export function eventText(ev, gameId) {
  const { title, notes } = describeEvent(ev.description);
  return { title: title || shortName(gameId, ev.name).replace(/_/g, ' ').replace(/^./, (c) => c.toUpperCase()), note: notes.join(' ') };
}

/* ─── The reactions in groups (Lighting › Effects, "When something happens") ───
   The page lists one row per game instead of every reaction: how many it has,
   how many are on, the pack they are, and one switch for all of them. Reactions
   to a signal event (a reading crossing a value) are the sensors', the rest
   (custom and test events, `*`, games Candela doesn't know) are other. Only a
   way of showing them: the profile keeps one flat list of reactions. */

/**
 * A source of events: a game or a data source (`GET /api/games`, `/api/adapters`).
 * @typedef {{ id: string, name: string, events?: GameEvent[] }} EventSource
 * @typedef {{ key: string, kind: 'game' | 'sensors' | 'other', id: string, name: string,
 *   events: GameEvent[], items: { r: Reaction, i: number }[] }} ReactionGroup
 *   `events`: a game's events, names in full (none for the sensors and other).
 */

/** Sensors and other with fewer rows than this stay single rows: a group of one or two only costs a click. */
export const FOLD_AT = 3;

/**
 * The group of reaction event `event`: `sensors` (a signal event's), `game:<id>`
 * (a known game's event or pattern) or `other`.
 * @param {unknown} event @param {EventSource[]} sources @param {string[]} ruleEvents
 */
export function groupKeyOf(event, sources, ruleEvents) {
  if (typeof event === 'string' && ruleEvents.includes(event)) return 'sensors';
  const src = sources.find((s) => ofGame(s.id, event));
  return src ? `game:${src.id}` : 'other';
}

/**
 * The reactions in groups: one per game with events or reactions (by name),
 * then the sensors' and the other ones (when there are any). Each item keeps
 * its place in the flat list (`i`).
 * @param {Reaction[]} reactions
 * @param {{ sources?: EventSource[], ruleEvents?: string[] }} [ctx]
 * @returns {ReactionGroup[]}
 */
export function groupReactions(reactions, { sources = [], ruleEvents = [] } = {}) {
  /** @type {Map<string, ReactionGroup>} */
  const groups = new Map();
  const byName = [...sources].filter((s) => s && s.id)
    .sort((a, b) => String(a.name || a.id).localeCompare(String(b.name || b.id), undefined, { sensitivity: 'base' }));
  for (const s of byName) {
    groups.set(`game:${s.id}`, { key: `game:${s.id}`, kind: 'game', id: s.id, name: s.name || s.id, events: orderEvents(s.id, s.events || []), items: [] });
  }
  groups.set('sensors', { key: 'sensors', kind: 'sensors', id: 'sensors', name: tr('sensors'), events: [], items: [] });
  groups.set('other', { key: 'other', kind: 'other', id: 'other', name: tr('other'), events: [], items: [] });
  (reactions || []).forEach((r, i) => {
    if (!isObj(r)) return;
    const group = groups.get(groupKeyOf(r.event, byName, ruleEvents));
    if (group && canStart(r.event, group.events)) group.items.push({ r, i });
  });
  return [...groups.values()].filter((g) => g.items.length || (g.kind === 'game' && g.events.length));
}

/**
 * What a game's row says: how many reactions it has, how many are on, and the
 * pack they are ('' for the user's own mix; 'off' when none is on). A game
 * whose events aren't known has no pack but Off.
 * @param {Reaction[]} reactions @param {string} gameId @param {GameEvent[]} events
 * @returns {{ total: number, on: number, pack: PackId | '' }}
 */
export function gameSummary(reactions, gameId, events) {
  const mine = (reactions || []).filter((r) => isObj(r) && ofGame(gameId, r.event) && canStart(r.event, events));
  const on = mine.filter((r) => r.enabled !== false).length;
  const pack = !on ? 'off' : events?.length ? packOf(reactions, gameId, events) : '';
  return { total: mine.length, on, pack };
}

/**
 * The rows of a game's reactions: its events in the order reactions are added,
 * a row for each reaction to one (none: a row without, "nothing happens"),
 * then its reactions to patterns and to events it doesn't list.
 * @param {Reaction[]} reactions @param {string} gameId @param {GameEvent[]} events
 * @returns {{ event: string, ev: GameEvent | null, r: Reaction | null, i: number }[]}
 */
export function gameRows(reactions, gameId, events) {
  const rows = [];
  const listed = new Set();
  for (const ev of orderEvents(gameId, events || [])) {
    listed.add(ev.name);
    const mine = reactionsTo(reactions, ev.name);
    if (!mine.length) rows.push({ event: ev.name, ev, r: null, i: -1 });
    for (const { r, i } of mine) rows.push({ event: ev.name, ev, r, i });
  }
  (reactions || []).forEach((r, i) => {
    if (isObj(r) && ofGame(gameId, r.event) && !listed.has(r.event) && canStart(r.event, events)) rows.push({ event: String(r.event), ev: null, r, i });
  });
  return rows;
}

/**
 * The reactions with game `gameId` switched off or on as a whole. Off turns
 * every reaction of it off (as the Off pack). On puts back `kept` (the list
 * from before it went off) when given; else the first reaction to each of its
 * events goes on as it was, and a game without any gets the Recommended pack.
 * @param {Reaction[]} reactions @param {string} gameId @param {GameEvent[]} events @param {boolean} on
 * @param {Reaction[] | null} [kept]
 * @returns {Reaction[]}
 */
export function switchGame(reactions, gameId, events, on, kept = null) {
  if (!on) return applyPack(reactions, gameId, events, 'off');
  if (kept && kept.some((r) => isObj(r) && r.enabled !== false && ofGame(gameId, r.event))) return undoGame(reactions, kept, gameId);
  const list = [...(reactions || [])];
  if (!list.some((r) => isObj(r) && ofGame(gameId, r.event))) return applyPack(list, gameId, events, 'recommended');
  const seen = new Set();
  list.forEach((r, i) => {
    if (!isObj(r) || !ofGame(gameId, r.event) || seen.has(r.event)) return;
    seen.add(r.event);
    if (r.enabled === false) list[i] = { ...r, enabled: true };
  });
  return list;
}
