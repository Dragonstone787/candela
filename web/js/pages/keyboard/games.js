// @ts-check
// Keybinds › Games (`#/keyboard/games`, one game at `#/keyboard/games/<id>`): what each key
// does in a game, as the service read it from the game's own file (lib/game-keys.js has the
// contract and what is worked out from it). The user's keyboard is drawn with the game's
// keys marked, in a colour for each group where there are few, and a mouse beside it with
// what the game has on its five buttons and the wheel's two turns, said in words in a
// short list at its side (its parts have no room for words); a key or button that also
// has one of Candela's hotkeys gets a corner. A switch at the drawing shows the free
// keys instead, where the file has all of the game's keys. Under it the actions, by group,
// to search and filter: a click on a key or on a part of the mouse shows what is on it, a
// click on an action shows all of its keys. It only shows; nothing is changed here, so a
// paired computer sees the same.
//
// The game's keys are read when the tab opens, when another game is picked and when the
// window gets the focus again (the player may have changed keys in the game meanwhile);
// never at intervals. A reload that fails keeps what shows and asks again at the next
// focus; only a tab with nothing to show yet says it failed. The mouse stands beside the
// keyboard while the keys keep room for their words, and below it otherwise; in a very
// wide window it all stays in a block at the left (css/pages/keyboard-games.css). A game
// has hundreds of actions: the list is dense, and a search waits for a pause in the typing.

import { api } from '../../core.js';
import { CdElement } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import '../../kit/button.js';
import '../../kit/display.js';
import '../../kit/help.js';
import '../../kit/hotkey.js';
import '../../kit/input.js';
import '../../kit/keymap.js';
import '../../kit/layout.js';
import '../../kit/legend.js';
import '../../kit/list.js';
import { MOUSE_PARTS } from '../../kit/mousemap.js';
import '../../kit/segmented.js';
import '../../kit/select.js';
import '../../kit/switch.js';
import { actionText } from '../../lib/actions.js';
import { onPlace } from '../../lib/board.js';
import { listText } from '../../lib/format.js';
import {
  bound, byGroup, freeKeys, gameToShow, groupColours, heldFirst, holds, inOrder, keysOf, marksChanges, modOf, modsOf, mouseButton, noFree, onKeys, shown, signOf,
} from '../../lib/game-keys.js';
import { bareKey, hotkeyParts, hotkeyText, keyWord } from '../../lib/hotkey.js';
import { formatDate, formatList, language, messages } from '../../lib/i18n.js';
import { enc } from '../../lib/util.js';
import { boardPicker, drawnBoard, onDevices } from './board-pick.js';

/** @typedef {import('../../lib/game-keys.js').Game} Game @typedef {import('../../lib/game-keys.js').GameKeys} GameKeys */
/** @typedef {import('../../lib/game-keys.js').Action} Action @typedef {import('../../lib/game-keys.js').Binding} Binding */
/** @typedef {import('./board-pick.js').Boards} Boards @typedef {import('./hotkey-dialog.js').Hotkey} Hotkey */
/** @typedef {import('../../lib/board.js').BoardKey} BoardKey @typedef {import('../../kit/keymap.js').Mark} Mark */
/** @typedef {import('../../kit/mousemap.js').MouseMark} MouseMark */
/** What a place shows, with the names of the actions there (for the mouse's list). @typedef {Mark & { names?: string[] }} Shown */

const t = messages('keyboard.games', {
  loading: 'Loading…',
  older: 'A game’s keys need a newer version of the Candela service.',
  couldnt: 'Couldn’t read the games’ keys.',
  couldntGame: 'Couldn’t read the keys of {name}.',
  couldntKeyboard: 'Couldn’t read the keyboard.',
  tryAgain: 'Try again',
  // No game here.
  none: 'None of these games is on this PC',
  noneText: 'Candela can read the keys of {games}.',
  // The top row.
  game: 'Game',
  withState: '{name} ({state})',
  stateNoFile: 'no file found',
  stateCantRead: 'can’t read',
  stateNotHere: 'not on this PC',
  experimental: 'Experimental',
  experimentalText: 'Nobody has compared what Candela shows with the game yet.',
  group: 'Group',
  all: 'All',
  allGroups: 'All groups',
  search: 'Search',
  searchLabel: 'Search the actions',
  about: 'About a game’s keys',
  helpRules: 'What a key does depends on where you are in the game. Candela doesn’t know the game’s rules: it shows every action on its key and never says that two clash.',
  helpChanges: 'The game’s file holds only what you changed, and Candela doesn’t know the game’s own keys for the rest. A key that looks free may be taken, so none is offered as free.',
  helpPart: 'Candela couldn’t read all of the game’s keys from this file. A key that looks free may be taken, so none is offered as free.',
  helpPreset: 'The file builds on the game’s preset “{preset}”.',
  helpUnknown: { one: 'One key in the file has a name Candela doesn’t know: it is in the list as the file names it.', other: '{n} keys in the file have a name Candela doesn’t know: they are in the list as the file names them.' },
  helpMouse: 'Sticks and a mouse’s extra buttons are in the list only.',
  helpOnly: 'Candela only reads the file. Change a key in the game.',
  helpElsewhere: 'If the game keeps its keys elsewhere, Candela can’t read them yet.',
  // A game whose keys weren't read.
  noFile: 'No file with the keys of {name} found',
  noFileText: 'Start the game once and open its controls.',
  cantRead: 'Candela can’t read the keys of {name}',
  atLine: '{text} (line {line})',
  notHere: '{name} isn’t on this PC',
  // The drawing.
  yours: 'Your keyboard',
  mouse: 'Mouse',
  groups: 'Groups',
  several: 'Several groups',
  onKey: '{binding}: {action}',
  'sign.ctrl': 'Ctrl',
  'sign.shift': '⇧',
  'sign.alt': 'Alt',
  'sign.meta': 'Win',
  withHeld: 'With {keys}: only what works with it',
  stickButton: 'Joystick, button {n}',
  stickButtonOf: '{device}, button {n}',
  stickAxis: 'Joystick axis {n}',
  mouseAxis: 'Mouse axis {n}',
  keyCode: 'Key {n}',
  hotkey: 'Candela: {key}, {action}',
  free: 'Free',
  freeKeys: 'Free keys',
  freeCount: { one: '1 free', other: '{n} free' },
  freeNone: 'No key is free',
  onlyChanged: 'Only what you changed is shown.',
  notAll: 'Not all of the game’s keys are shown.',
  freeUnknown: { one: 'Free keys aren’t shown: one key name in the file is unknown.', other: 'Free keys aren’t shown: {n} key names in the file are unknown.' },
  // The list.
  actions: 'Actions',
  onThisKey: 'On {key}',
  showAll: 'Show all',
  unbound: 'Without a key',
  noGroup: 'Other',
  changed: 'Changed',
  noKey: 'No key',
  nothingOn: 'Nothing on {key}',
  nothingFound: 'Nothing found',
  noChanges: 'No keys changed in {name}',
  right: 'Right {key}',
  // Mouse buttons.
  'mouse.left': 'Left mouse button',
  'mouse.right': 'Right mouse button',
  'mouse.middle': 'Middle mouse button',
  'mouse.back': 'Mouse back',
  'mouse.forward': 'Mouse forward',
  'mouse.wheel_up': 'Wheel up',
  'mouse.wheel_down': 'Wheel down',
  'mouse.wheel_left': 'Wheel left',
  'mouse.wheel_right': 'Wheel right',
  'mouse.button': 'Mouse button {n}',
  // The mouse's parts under "Mouse", where that needn't be said again.
  'part.MouseLeft': 'Left',
  'part.MouseRight': 'Right',
  'part.MouseMiddle': 'Middle',
  'part.MouseForward': 'Forward',
  'part.MouseBack': 'Back',
});

const MOUSE = ['left', 'right', 'middle', 'back', 'forward', 'wheel_up', 'wheel_down', 'wheel_left', 'wheel_right'];
/** The drawn mouse's parts in the order its list names them: the buttons a hand rests on, the wheel, the thumb's. */
const MOUSE_LISTED = /** @type {const} */ (['MouseLeft', 'MouseRight', 'MouseMiddle', 'WheelUp', 'WheelDown', 'MouseForward', 'MouseBack']);
/** Up to this many groups side by side in the top row; more in a list to pick from. */
const GROUPS_SIDE_BY_SIDE = 4;
/**
 * The pause after the last letter typed before the list follows the search: with 1,200
 * actions a letter that narrows or widens the whole list costs up to about 150 ms
 * (test/browser/bench-game-keys.js), which then comes once, not with each letter.
 */
const SEARCH_WAIT_MS = 150;
/** The right-hand modifiers, which a game may give something else than the left ones. */
const RIGHT = new Set(['ControlRight', 'ShiftRight', 'AltRight', 'MetaRight']);

/** A mouse button in words. @param {string} button */
function mouseWord(button) {
  if (MOUSE.includes(button)) return t(/** @type {any} */ (`mouse.${button}`));
  const n = /^button(\d+)$/.exec(button)?.[1];
  return n ? t('mouse.button', { n }) : button;
}

/** A part that isn't a key, in words: a mouse button, a stick's button or axis, a key by its number. @param {import('../../lib/game-keys.js').Part} p */
function partText(p) {
  if ('mouse' in p) return mouseWord(p.mouse);
  if ('stick' in p) {
    const { device, button } = p.stick ?? {};
    return device ? t('stickButtonOf', { device, n: button }) : t('stickButton', { n: button });
  }
  if ('stick_axis' in p) return t('stickAxis', { n: p.stick_axis });
  if ('mouse_axis' in p) return t('mouseAxis', { n: p.mouse_axis });
  if ('code' in p) return t('keyCode', { n: p.code });
  return 'other' in p ? String(p.other ?? '') : '';
}

/** A part of the drawn mouse in a word or two, for its list under "Mouse". @param {string} place */
const partWord = (place) => (place === 'WheelUp' || place === 'WheelDown' ? mouseWord(mouseButton(place)) : t(/** @type {any} */ (`part.${place}`)));

/** A game's state in words, for the list of games. @param {Game['state']} state */
const stateWord = (state) => ({ no_file: t('stateNoFile'), cant_read: t('stateCantRead'), not_here: t('stateNotHere') }[/** @type {string} */ (state)] ?? '');

class CdKeyboardGames extends CdElement {
  static properties = {
    game: {},
    games: { state: true },
    keys: { state: true },
    boards: { state: true },
    hotkeys: { state: true },
    error: { state: true },
    gameError: { state: true },
    boardsError: { state: true },
    group: { state: true },
    query: { state: true },
    place: { state: true },
    action: { state: true },
    unbound: { state: true },
    free: { state: true },
    held: { state: true },
  };

  constructor() {
    super();
    /** The game the address names; '' for the first one read. */
    this.game = '';
    /** @type {Game[] | null} */
    this.games = null;
    /** The keys of the game that shows. @type {GameKeys | null} */
    this.keys = null;
    /** @type {Boards | null} */
    this.boards = null;
    /** Candela's own hotkeys, for the corners. @type {Hotkey[]} */
    this.hotkeys = [];
    /** Why the list of games couldn't be read. @type {any} */
    this.error = null;
    /** Why the game's keys couldn't. @type {any} */
    this.gameError = null;
    /** @type {any} */
    this.boardsError = null;
    /** The group the list and the drawing show; '' for all. */
    this.group = '';
    this.query = '';
    /** The key picked on the drawing: the list shows what is on it. */
    this.place = '';
    /** The action picked in the list: the drawing shows all of its keys. */
    this.action = '';
    /** Whether actions without a key are in the list. */
    this.unbound = true;
    /** Whether the drawing shows the free keys instead of the game's. */
    this.free = false;
    /** The modifiers held on the keyboard now (not while typing). @type {import('../../lib/game-keys.js').Mod[]} */
    this.held = [];
  }

  /** Answers of an older load don't count once a newer one is under way. */
  #turn = 0;
  /** The pause after the last letter typed, before the list follows the search. */
  #typing = 0;

  connectedCallback() {
    super.connectedCallback();
    const life = this.life;
    this.#load();
    window.addEventListener('focus', () => this.#load(), { signal: life });
    onDevices(() => this.#loadBoards(), life);
    // A modifier held on the keyboard narrows the drawing to what works with it.
    const follow = (/** @type {KeyboardEvent} */ e) => {
      const at = /** @type {HTMLElement | undefined} */ (e.composedPath()[0]);
      const typing = !!at && (at.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(at.tagName));
      const held = typing ? [] : /** @type {const} */ ([['alt', e.altKey], ['ctrl', e.ctrlKey], ['meta', e.metaKey], ['shift', e.shiftKey]])
        .filter(([, on]) => on).map(([m]) => m);
      if (held.join() !== this.held.join()) this.held = held;
    };
    window.addEventListener('keydown', follow, { signal: life });
    window.addEventListener('keyup', follow, { signal: life });
    window.addEventListener('blur', () => { if (this.held.length) this.held = []; }, { signal: life });
  }

  /** The modifiers the drawing and the list are narrowed to: those held, or the one picked on the drawing. */
  get #mods() {
    const picked = modOf(this.place);
    return this.held.length ? this.held : picked ? [picked] : [];
  }

  /** Modifiers in their signs: "Ctrl ⇧". @param {import('../../lib/game-keys.js').Mod[]} mods */
  #signs(mods) {
    return mods.map((m) => t(`sign.${m}`)).join(' ');
  }

  /** Another game in the address: what was picked for the last one doesn't fit it. @param {Map<string, unknown>} changed */
  willUpdate(changed) {
    if (changed.has('game') && changed.get('game') !== undefined) {
      // A failure of the last game's keys isn't this one's.
      Object.assign(this, { group: '', query: '', place: '', action: '', free: false, gameError: null });
      clearTimeout(this.#typing);
      if (this.games) this.#loadGame();
    }
  }

  /** The id of the game that shows. */
  get #shown() {
    return gameToShow(this.games ?? [], this.game);
  }

  /** Asks for everything the tab shows. */
  async #load() {
    const life = this.life;
    const turn = ++this.#turn;
    const [list, boards, hotkeys] = await Promise.allSettled([
      api.get('/api/games/keys'), api.get('/api/keyboards'), api.get(`/api/hotkeys?language=${enc(language())}`),
    ]);
    if (life.aborted || turn !== this.#turn) return;
    this.#boardsFrom(boards);
    // Without them there are no corners; the rest shows as it is.
    if (hotkeys.status === 'fulfilled' && Array.isArray(hotkeys.value?.hotkeys)) this.hotkeys = hotkeys.value.hotkeys;
    if (list.status === 'rejected') {
      // A reload that fails keeps what shows: a moment old, and nothing here writes. The
      // next focus asks again.
      if (!this.games) this.error = list.reason;
      return;
    }
    this.error = null;
    this.games = Array.isArray(list.value?.games) ? list.value.games : [];
    await this.#loadGame();
  }

  /** @param {PromiseSettledResult<any>} boards */
  #boardsFrom(boards) {
    if (boards.status === 'fulfilled' && Array.isArray(boards.value?.keyboards)) {
      this.boards = boards.value;
      this.boardsError = null;
    } else if (boards.status === 'rejected') {
      this.boardsError = boards.reason;
    }
  }

  /** Another keyboard may be connected, or its layout changed. */
  async #loadBoards() {
    const life = this.life;
    const [boards] = await Promise.allSettled([api.get('/api/keyboards')]);
    if (!life.aborted) this.#boardsFrom(boards);
  }

  /** Asks for the keys of the game that shows, if they were read. */
  async #loadGame() {
    const life = this.life;
    const id = this.#shown;
    const game = this.games?.find((g) => g.id === id);
    if (!game || game.state !== 'read') {
      this.gameError = null;
      if (this.keys?.id === id) this.keys = null;
      return;
    }
    try {
      const keys = await api.get(`/api/games/keys/${enc(id)}`);
      if (life.aborted || id !== this.#shown) return;
      this.gameError = null;
      this.keys = keys;
      // What was picked may be gone from the file now.
      if (this.action && !keys.actions?.some((/** @type {Action} */ a) => a.id === this.action)) this.action = '';
    } catch (e) {
      // As with the list: the keys that show stay until the next focus.
      if (!life.aborted && id === this.#shown && this.keys?.id !== id) this.gameError = e;
    }
  }

  /* ─── Names ─── */

  /**
   * What stands on the key at a place, in the layout in use; the right Ctrl and the number
   * pad's Enter as such, and a part of the mouse by its name.
   * @param {string} place
   */
  #keyName(place) {
    const button = mouseButton(place);
    if (button) return mouseWord(button);
    if (place === 'NumpadEnter') return `Num ${keyWord('Enter')}`;
    const name = onPlace(place, this.boards?.keys ?? {}).name;
    return RIGHT.has(place) ? t('right', { key: name }) : name;
  }

  /** A binding's parts, as `cd-keys` shows them, the modifiers first. @param {Binding} binding */
  #parts(binding) {
    return heldFirst(binding).map((p) => ('key' in p ? { text: this.#keyName(p.key) } : { text: partText(p), word: true }));
  }

  /** A binding in words: "Ctrl+R". @param {Binding} binding */
  #bindingText(binding) {
    return this.#parts(binding).map((p) => p.text).join('+');
  }

  /** What an action's keys are called, so a search finds them too. @param {Action} a */
  #words = (a) => a.bindings.flatMap((b) => this.#parts(b).map((p) => p.text));

  /* ─── The top row ─── */

  /** @param {string} id */
  #pickGame(id) {
    location.hash = `#/keyboard/games/${enc(id)}`;
  }

  /** What the page can't know, behind the "?". @param {Game} game @param {GameKeys | null} keys */
  #help(game, keys) {
    return [
      t('helpRules'),
      ...(keys && !keys.complete ? [t(noFree(keys) === 'part' ? 'helpPart' : 'helpChanges')] : []),
      ...(keys?.preset ? [t('helpPreset', { preset: keys.preset })] : []),
      ...(keys?.unknown ? [t('helpUnknown', { n: keys.unknown })] : []),
      t('helpMouse'),
      ...(game.experimental ? [t('experimentalText')] : []),
      ...(game.state === 'no_file' ? [t('helpElsewhere')] : []),
      t('helpOnly'),
    ];
  }

  /** @param {Game} game @param {GameKeys | null} keys */
  #top(game, keys) {
    const games = inOrder(this.games ?? []);
    const groups = keys?.groups.filter((g) => keys.actions.some((a) => a.group === g.id)) ?? [];
    const pickGroup = (/** @type {Event} */ e) => { this.group = /** @type {any} */ (e.currentTarget).value; this.action = ''; };
    return html`<cd-toolbar>
      <cd-select small hide-label label=${t('game')} settle="-1" .value=${game.id} lang=${language()}
        .options=${games.map((g) => ({ value: g.id, label: g.state === 'read' ? g.name : t('withState', { name: g.name, state: stateWord(g.state) }) }))}
        @change=${(/** @type {Event} */ e) => this.#pickGame(/** @type {any} */ (e.currentTarget).value)}></cd-select>
      ${game.experimental ? html`<cd-badge title=${t('experimentalText')}>${t('experimental')}</cd-badge>` : nothing}
      ${groups.length > GROUPS_SIDE_BY_SIDE ? html`<cd-select small hide-label label=${t('group')} settle="-1" .value=${this.group}
        .options=${[{ value: '', label: t('allGroups') }, ...groups.map((g) => ({ value: g.id, label: g.name }))]} @change=${pickGroup}></cd-select>`
      : groups.length > 1 ? html`<cd-segmented small hide-label label=${t('group')} .value=${this.group}
        .options=${[{ value: '', label: t('all') }, ...groups.map((g) => ({ value: g.id, label: g.name }))]} @change=${pickGroup}></cd-segmented>` : nothing}
      ${keys ? html`<cd-input grow type="search" hide-label label=${t('searchLabel')} placeholder=${t('search')} .value=${this.query}
        @input=${(/** @type {Event} */ e) => this.#search(/** @type {any} */ (e.currentTarget).value ?? '')}></cd-input>` : nothing}
      <cd-help label=${t('about')} .text=${this.#help(game, keys)}></cd-help>
    </cd-toolbar>`;
  }

  /** The list follows the search once the typing pauses (a game has hundreds of actions), an emptied one too. @param {string} text */
  #search(text) {
    clearTimeout(this.#typing);
    this.#typing = window.setTimeout(() => { this.query = text; }, SEARCH_WAIT_MS);
  }

  /* ─── The drawing ─── */

  /**
   * Candela's hotkeys on the key at a place, by what Windows calls it; on a button of the
   * mouse, whose place is the name hotkeys have for it.
   * @param {string} place
   */
  #hotkeysOn(place) {
    const name = mouseButton(place) ? place : this.boards?.keys[place]?.key;
    return name ? this.hotkeys.filter((h) => h.on !== false && bareKey(h.key) === name) : [];
  }

  /** Candela's hotkeys at a place, a line each. @param {string} place */
  #hotkeyLines(place) {
    return this.#hotkeysOn(place).map((h) => t('hotkey', { key: hotkeyText(h.key, h.sign), action: actionText(h.do, h.what, h.name) }));
  }

  /** The places Candela's hotkeys have without a modifier: those aren't free. */
  #hotkeyPlaces() {
    const keys = this.boards?.keys ?? {};
    return Object.keys(keys).filter((place) => this.#hotkeysOn(place).some((h) => hotkeyParts(h.key).length === 1));
  }

  /**
   * What the drawings show, by place (a key's, or a part of the mouse): the actions on
   * each, in the colour of their group where colours are used; all of the picked action's
   * keys and buttons instead, if one is picked.
   * @param {GameKeys} keys @param {ReturnType<typeof onKeys>} on  The actions the group and the search leave, by place.
   * @param {Map<string, number>} colours
   * @returns {Record<string, Shown>}
   */
  #gameMarks(keys, on, colours) {
    /** @type {Record<string, Shown>} */
    const marks = {};
    const picked = keys.actions.find((a) => a.id === this.action);
    if (picked) {
      for (const place of keysOf(picked)) marks[place] = { tone: '', word: picked.name, short: picked.short ?? '', text: picked.name, names: [picked.name] };
      return marks;
    }
    for (const [place, here] of on) {
      const these = [...new Set(here.map((h) => h.action))];
      const groups = new Set(these.map((a) => a.group));
      marks[place] = {
        tone: '',
        // A key alone needn't be said again.
        text: here.map((h) => (h.binding.length === 1 ? h.action.name : t('onKey', { binding: this.#bindingText(h.binding), action: h.action.name }))).join('\n'),
        count: these.length,
        word: these.length === 1 ? these[0].name : '',
        short: these.length === 1 ? these[0].short ?? '' : '',
        sign: this.#signs(signOf(here, place)),
        color: groups.size === 1 ? colours.get(/** @type {string} */ ([...groups][0])) : undefined,
        names: these.map((a) => a.name),
      };
    }
    return marks;
  }

  /**
   * A place's mark with the corner of Candela's hotkeys there, if it has any: they are said
   * after what the game has on it.
   * @template {Mark | MouseMark} M
   * @param {M | undefined} mark @param {string} place @returns {M | undefined}
   */
  #withHotkeys(mark, place) {
    const lines = this.#hotkeyLines(place);
    if (!lines.length) return mark;
    return /** @type {M} */ ({ ...(mark ?? { tone: 'plain' }), corner: true, text: [mark?.text, ...lines].filter(Boolean).join('\n') });
  }

  /**
   * What the drawn keys show. @param {Record<string, Shown>} game  {@link #gameMarks}
   * @param {import('../../lib/board.js').Board} board
   */
  #marks(game, board) {
    /** @type {Record<string, Mark>} */
    const marks = {};
    for (const key of board.keys) {
      // A key without a place (Fn, a knob) is neither in a game's file nor a hotkey here.
      const mark = key.code ? this.#withHotkeys(game[key.code], key.code) : undefined;
      if (mark) marks[key.id] = mark;
    }
    return marks;
  }

  /**
   * What the drawn mouse shows: no words (no room), the number of actions where a part
   * has several. With the free keys showing it only stands there, faint, with nothing to
   * pick: a mouse's buttons aren't offered as free (a file may name one in a way Candela
   * doesn't place on the drawing).
   * @param {Record<string, Shown>} game @param {boolean} free
   */
  #mouseMarks(game, free) {
    /** @type {Record<string, MouseMark>} */
    const marks = {};
    for (const id of MOUSE_PARTS) {
      if (free) {
        marks[id] = { tone: 'faint' };
        continue;
      }
      const { word: _, short: ___, names: __, ...on } = game[id] ?? {};
      const mark = this.#withHotkeys(game[id] ? /** @type {MouseMark} */ (on) : undefined, id);
      if (mark) marks[id] = mark;
    }
    return marks;
  }

  /**
   * What the mouse's parts do, in words: a row for each part the game has something on,
   * as the rows of the actions are (what it does, then where), which picks the part as a
   * click on the drawing does. A name cut short shows in full as its tooltip.
   * @param {Record<string, Shown>} game
   */
  #mouseList(game) {
    const parts = MOUSE_LISTED.filter((id) => game[id]);
    if (!parts.length) return nothing;
    return html`<cd-list dense label=${t('mouse')}>${parts.map((id) => html`<cd-item heading=${formatList(game[id].names ?? [], 'unit')}
      open toggle ?selected=${this.place === id} .end=${html`<cd-keys .parts=${[{ text: partWord(id), word: true }]}></cd-keys>`}
      @open=${() => this.#pickKey(id)}></cd-item>`)}</cd-list>`;
  }

  /** Why the free keys aren't offered, in words; '' where they are. @param {GameKeys} keys */
  #noFreeText(keys) {
    const why = noFree(keys);
    return why === 'changes' ? t('onlyChanged') : why === 'part' ? t('notAll') : why === 'unknown' ? t('freeUnknown', { n: keys.unknown ?? 0 }) : '';
  }

  /**
   * The free keys, in one calm look that reads without colour: drawn as keys are, the others
   * faint around them (for orientation); the game's marks and the hotkeys' corners give way.
   * @param {BoardKey[]} free @returns {Record<string, Mark>}
   */
  #freeMarks(free) {
    return Object.fromEntries(free.map((k) => [k.id, /** @type {Mark} */ ({ tone: 'plain', text: t('free') })]));
  }

  /** @param {boolean} on */
  #showFree(on) {
    this.free = on;
    Object.assign(this, { place: '', action: '' });
  }

  /** @param {GameKeys} keys @param {Action[]} actions */
  #drawing(keys, actions) {
    const boards = this.boards;
    if (!boards) {
      return this.boardsError ? html`<cd-note tone="bad" heading=${t('couldntKeyboard')} text=${this.boardsError.message}><cd-button small
        label=${t('tryAgain')} @click=${() => this.#loadBoards()}></cd-button></cd-note>` : nothing;
    }
    const board = drawnBoard(boards);
    const why = this.#noFreeText(keys);
    // All of the game's keys count, whatever the list is narrowed to.
    const free = !why && this.free ? freeKeys(board.keys, keys.actions, this.#hotkeyPlaces()) : null;
    const freeIds = new Set(free?.map((k) => k.id));
    const mods = this.#mods;
    const on = onKeys(actions, mods);
    const colours = this.action || free ? new Map() : groupColours(keys.groups, actions);
    const legend = [...colours].map(([id, color]) => ({ key: id, label: keys.groups.find((g) => g.id === id)?.name ?? id, color }));
    // Keys of actions in several groups have the accent.
    const mixed = colours.size > 0 && [...on.values()].some((here) => new Set(here.map((h) => h.action.group)).size > 1);
    const game = free ? {} : this.#gameMarks(keys, on, colours);
    const pick = (/** @type {CustomEvent} */ e) => this.#pickKey(e.detail.id);
    // The mouse beside the keyboard while there is room for both (css/pages/keyboard-games.css).
    return html`<div class=${free ? 'kg-boards kg-free' : 'kg-boards'} .style=${`--kb-cols: ${board.w}`}>
      <cd-section class="kg-keyboard" heading=${t('yours')} .actions=${boardPicker(boards, () => this.requestUpdate())}>
        <cd-keymap label=${t('yours')} .board=${board} .marks=${free ? this.#freeMarks(free) : this.#marks(game, board)}
          .pickable=${free ? (/** @type {BoardKey} */ k) => freeIds.has(k.id) : null} ?disabled=${!!free} .picked=${free ? '' : this.place}
          @key=${pick}></cd-keymap>
        <cd-toolbar class="kg-under" note=${why || (mods.length && !free && !this.action ? t('withHeld', { keys: this.#signs(mods) }) : '')}>
          ${free ? html`<p class="kg-count">${free.length ? t('freeCount', { n: free.length }) : t('freeNone')}${free.length
            ? html`<span class="kg-sr">: ${listText(free.map((k) => this.#keyName(k.code)))}</span>` : nothing}</p>`
          : legend.length ? html`<cd-legend label=${t('groups')} .items=${[...legend, ...(mixed ? [{ key: '', label: t('several'), color: 0 }] : [])]}></cd-legend>` : nothing}
          ${why ? nothing : html`<cd-switch end label=${t('freeKeys')} .checked=${this.free}
            @change=${(/** @type {Event} */ e) => this.#showFree(/** @type {any} */ (e.currentTarget).checked)}></cd-switch>`}
        </cd-toolbar>
      </cd-section>
      <cd-section class="kg-mouse" heading=${t('mouse')}>
        <div class="kg-mouse-parts">
          <cd-mousemap label=${t('mouse')} .marks=${this.#mouseMarks(game, !!free)} .pickable=${free ? [] : MOUSE_PARTS}
            .picked=${free ? '' : this.place} @button=${pick}></cd-mousemap>
          ${this.#mouseList(game)}
        </div>
      </cd-section>
    </div>`;
  }

  /** @param {string} id */
  #pickKey(id) {
    this.place = this.place === id ? '' : id;
    this.action = '';
  }

  /** @param {Action} a */
  async #pickAction(a) {
    this.action = this.action === a.id ? '' : a.id;
    if (!this.action) return;
    // Its keys show on the game's drawing, not the free keys'.
    this.free = false;
    // On a small screen the drawing may be far above: it comes into view, as far as needed;
    // the mouse's, for an action that is only on the mouse.
    await this.updateComplete;
    const places = keysOf(a);
    const map = this.querySelector(places.length && places.every((p) => mouseButton(p)) ? 'cd-mousemap' : 'cd-keymap');
    const box = map?.getBoundingClientRect();
    if (map && box && (box.bottom < 0 || box.top > window.innerHeight)) map.scrollIntoView({ block: 'nearest' });
  }

  /* ─── The list ─── */

  /** @param {Action} a @param {boolean} changes  Whether the list marks what the player changed. */
  #row(a, changes) {
    const keys = a.bindings.filter((b) => b.length);
    // What the player changed: a badge on the row's one line.
    const badge = changes && a.changed ? html`<cd-badge class="kg-changed">${t('changed')}</cd-badge>` : null;
    // Its keys, or that it has none, after the badge either way.
    const caps = keys.length ? keys.map((b) => html`<cd-keys .parts=${this.#parts(b)}></cd-keys>`) : html`<span class="kg-no-key">${t('noKey')}</span>`;
    return html`<cd-item heading=${a.name} ?open=${bound(a)} toggle ?selected=${this.action === a.id} .end=${html`${badge}${caps}`}
      @open=${() => this.#pickAction(a)}></cd-item>`;
  }

  /** @param {GameKeys} keys */
  #fileLine(keys) {
    const file = keys.file;
    if (!file?.name) return '';
    const name = file.from ? `${file.name} · ${file.from}` : file.name;
    return Number.isFinite(file.changed) ? `${name} · ${formatDate(new Date(file.changed * 1000), { dateStyle: 'medium', timeStyle: 'short' })}` : name;
  }

  /** @param {GameKeys} keys @param {Action[]} actions  Those the group and the search leave. */
  #list(keys, actions) {
    // Held on the keyboard: what works with those modifiers.
    const want = this.held.join('+');
    const rows = actions.filter((a) => (!this.place || holds(a, this.place)) && (this.unbound || bound(a))
      && (!want || a.bindings.some((b) => modsOf(b).join('+') === want)));
    const parts = byGroup(keys.groups, rows);
    const changes = marksChanges(keys.actions);
    const key = this.place ? this.#keyName(this.place) : '';
    const one = parts.length === 1 && !!this.group;
    // A file of changes only, with none in it: that is what there is to say, not that a search found nothing.
    const nothingChanged = !keys.actions.length && keys.holds !== 'all';
    return html`<cd-section heading=${key ? t('onThisKey', { key }) : t('actions')} description=${this.#fileLine(keys)} .actions=${html`
      ${key ? html`<cd-button small ghost icon="x" label=${t('showAll')} @click=${() => { this.place = ''; }}></cd-button>` : nothing}
      <cd-switch label=${t('unbound')} .checked=${this.unbound} @change=${(/** @type {Event} */ e) => { this.unbound = /** @type {any} */ (e.currentTarget).checked; }}></cd-switch>`}>
      ${parts.length ? parts.map(({ group, actions: these }) => html`<cd-section level="3" heading=${one ? '' : group?.name ?? t('noGroup')}
          .style=${`--kg-rows: ${these.length}`}>
          <cd-list dense label=${group?.name ?? t('noGroup')}>${repeat(these, (a) => a.id, (a) => this.#row(a, changes))}</cd-list>
        </cd-section>`)
        : html`<cd-empty heading=${key ? t('nothingOn', { key }) : nothingChanged ? t('noChanges', { name: keys.name }) : t('nothingFound')}></cd-empty>`}
    </cd-section>`;
  }

  /* ─── The states ─── */

  /** A load that failed, with a way to ask again. @param {string} heading @param {any} e @param {() => void} again */
  #failed(heading, e, again) {
    return html`<cd-note tone="bad" heading=${heading} text=${e?.message ?? ''}><cd-button small label=${t('tryAgain')} @click=${again}></cd-button></cd-note>`;
  }

  /** None of the games Candela can read is on this PC. */
  #noneHere() {
    const names = (this.games ?? []).map((g) => g.name);
    return html`<cd-empty heading=${t('none')} text=${names.length ? t('noneText', { games: listText(names) }) : ''}></cd-empty>`;
  }

  /** @param {Game} game @param {GameKeys | null} keys */
  #body(game, keys) {
    const state = keys?.state ?? game.state;
    if (state === 'no_file') return html`<cd-empty heading=${t('noFile', { name: game.name })} text=${t('noFileText')}></cd-empty>`;
    if (state === 'not_here') return html`<cd-empty heading=${t('notHere', { name: game.name })}></cd-empty>`;
    if (state === 'cant_read') {
      const error = keys?.error ?? game.error;
      const text = error?.line ? t('atLine', { text: error.text, line: error.line }) : error?.text ?? '';
      return html`<cd-note tone="warn" heading=${t('cantRead', { name: game.name })} text=${text}></cd-note>`;
    }
    if (this.gameError) return this.#failed(t('couldntGame', { name: game.name }), this.gameError, () => this.#loadGame());
    if (!keys) return html`<cd-toolbar text=${t('loading')}></cd-toolbar>`;
    const actions = shown(keys.actions, { group: this.group, query: this.query, words: this.#words });
    return html`${this.#drawing(keys, actions)}${this.#list(keys, actions)}`;
  }

  render() {
    const e = this.error;
    if (e?.missing) return html`<cd-note text=${t('older')}></cd-note>`;
    if (e) return this.#failed(t('couldnt'), e, () => this.#load());
    if (!this.games) return html`<cd-toolbar text=${t('loading')}></cd-toolbar>`;
    const id = this.#shown;
    const game = this.games.find((g) => g.id === id);
    if (!game) return this.#noneHere();
    const keys = this.keys?.id === id ? this.keys : null;
    return html`${this.#top(game, keys?.state === 'read' ? keys : null)}${this.#body(game, keys)}`;
  }
}
customElements.define('cd-keyboard-games', CdKeyboardGames);
