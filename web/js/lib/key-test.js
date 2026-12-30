// @ts-check
// A keyboard's key test (no DOM; pages/devices/key-test.js shows it): which keys of the
// drawing are down now, which were pressed since the test began, the key pressed last,
// how many were down at once at most, and the keys that arrived without a place on the
// drawing. Keys go by their place (`KeyboardEvent.code`), as the drawing's keys are
// named (lib/board.js), not by what the layout types with them.
//
// What a browser on Windows makes of some keys, and what is done with it:
// - AltGr comes as a made-up left Ctrl going down and at once the right Alt: that left
//   Ctrl is taken back, and so is its letting go.
// - Print Screen comes only as it is let go: a key let go that was never down was
//   pressed.
// - A held key repeats: one press.
// - A key held while the page loses the keyboard is never let go for it: release()
//   lets go of all.

import { onPlace } from './board.js';
import { bareKey, keyWord } from './hotkey.js';

/** @typedef {import('./board.js').Board} Board @typedef {import('./board.js').Keys} Keys */
/**
 * A key as a keyboard event tells of it.
 * @typedef {{ code?: string, key?: string, repeat?: boolean, timeStamp?: number }} KeyEvent
 * A key that arrived and has no place on the drawing: its place as the browser names it
 * ('' for one it doesn't name), what it is called, and for a key only the keyboard
 * tells of, that name (`own`).
 * @typedef {{ id: string, code: string, name: string, own?: string }} Loose
 * The key pressed last: what it is called, and its place ('' for one without).
 * @typedef {{ id: string, name: string, code: string }} Last
 */

/** The made-up left Ctrl of AltGr comes this close before the right Alt, in ms (the same message on Windows). */
export const ALTGR_MS = 25;

/**
 * Whether a key of the drawing can arrive at all: Fn is the keyboard's own and never
 * does, and a key without a place only when the keyboard itself tells of it.
 * @param {import('./board.js').BoardKey} k
 */
export const arrives = (k) => (k.code ? k.code !== 'Fn' : !!(k.own || k.turns));

/** What the test held before a left Ctrl went down, to be taken back if it was AltGr's. @typedef {{ down: string[], pressed: string[], loose: Loose[], last: Last | null, most: number }} Before */

export class KeyTest {
  /** @param {Board} board @param {Keys} [keys]  Of `GET /api/keyboards`, for the names of keys without a place. */
  constructor(board, keys = {}) {
    this.board = board;
    this.keys = keys;
    /** The keys of the drawing by their place. @type {Map<string, string>} */
    this.byCode = new Map(board.keys.filter((k) => k.code).map((k) => [k.code, k.id]));
    /** Down now: ids of the drawing's keys and of keys without a place. @type {Set<string>} */
    this.down = new Set();
    /** Pressed since the test began, the same ids. @type {Set<string>} */
    this.pressed = new Set();
    /** Keys that arrived without a place, in the order they came. @type {Loose[]} */
    this.loose = [];
    /** @type {Last | null} */
    this.last = null;
    /** The most keys down at once. */
    this.most = 0;
    /** The left Ctrl down is AltGr's: its letting go is no key. */
    this.altGr = false;
    /** @type {{ at: number, before: Before } | null} */
    this.ctrl = null;
  }

  /** How many of the drawing's keys were pressed, of those that can arrive. */
  get count() {
    const keys = this.board.keys.filter(arrives);
    return { pressed: keys.filter((k) => this.pressed.has(k.id)).length, of: keys.length };
  }

  /** Whether there is anything to start over from. */
  get any() {
    return this.pressed.size > 0 || this.loose.length > 0 || !!this.last;
  }

  /**
   * The id a key goes by: its place on the drawing, else one of its own, listed as loose.
   * @param {KeyEvent} e @returns {string}
   */
  #idOf(e) {
    const code = e.code && e.code !== 'Unidentified' ? e.code : '';
    const placed = code && this.byCode.get(code);
    if (placed) return placed;
    const name = code ? onPlace(code, this.keys).name : String(e.key || '?');
    const id = code || `key:${name}`;
    if (!this.loose.some((l) => l.id === id)) this.loose = [...this.loose, { id, code, name }];
    return id;
  }

  /** What a key is called, by its id. @param {string} id */
  #nameOf(id) {
    return this.board.keys.find((k) => k.id === id)?.name ?? this.loose.find((l) => l.id === id)?.name ?? id;
  }

  /** @param {string} id */
  #press(id) {
    this.pressed.add(id);
    const code = this.board.keys.find((k) => k.id === id)?.code ?? this.loose.find((l) => l.id === id)?.code ?? '';
    this.last = { id, name: this.#nameOf(id), code };
  }

  /** @returns {Before} */
  #state() {
    return { down: [...this.down], pressed: [...this.pressed], loose: this.loose, last: this.last, most: this.most };
  }

  /**
   * A key went down. Returns whether anything changed.
   * @param {KeyEvent} e
   */
  keyDown(e) {
    const ctrl = this.ctrl;
    this.ctrl = null;
    if (e.code === 'ControlLeft' && this.altGr) return false;
    // AltGr: the left Ctrl that came just before is taken back.
    if (e.code === 'AltRight' && ctrl && this.down.has(this.byCode.get('ControlLeft') ?? 'ControlLeft') && (e.timeStamp ?? 0) - ctrl.at <= ALTGR_MS) {
      this.down = new Set(ctrl.before.down);
      this.pressed = new Set(ctrl.before.pressed);
      this.loose = ctrl.before.loose;
      this.last = ctrl.before.last;
      this.most = ctrl.before.most;
      this.altGr = true;
    }
    const before = e.code === 'ControlLeft' && !e.repeat ? this.#state() : null;
    const id = this.#idOf(e);
    // A held key repeats: one press. One held as the test began counts once it repeats.
    if (e.repeat && this.down.has(id)) return false;
    this.down.add(id);
    this.#press(id);
    this.most = Math.max(this.most, this.down.size);
    if (before) this.ctrl = { at: e.timeStamp ?? 0, before };
    return true;
  }

  /**
   * A key was let go. Returns the id of a key that was never down (Print Screen), to be
   * shown down for a moment, or '' .
   * @param {KeyEvent} e
   */
  keyUp(e) {
    this.ctrl = null;
    if (e.code === 'ControlLeft' && this.altGr) {
      this.altGr = false;
      return '';
    }
    const id = this.#idOf(e);
    if (this.down.delete(id)) return '';
    this.#press(id);
    return id;
  }

  /**
   * A key only the keyboard itself tells of was pressed (`POST /api/hotkeys/heard`): the
   * key of the drawing that has it, else a loose one. Returns its id, to be shown down
   * for a moment: there is no letting go of it.
   * @param {string} heard  As the service names it ("G1", "DialLeft", "Ctrl+G1").
   */
  heard(heard) {
    const own = bareKey(heard);
    const key = this.board.keys.find((k) => k.own === own || k.turns?.includes(own));
    let id = key?.id;
    if (!id) {
      id = `own:${own}`;
      if (!this.loose.some((l) => l.id === id)) this.loose = [...this.loose, { id, code: '', name: keyWord(own), own }];
    }
    this.pressed.add(id);
    this.last = { id, name: key && key.own !== own ? keyWord(own) : this.#nameOf(id), code: '' };
    return id;
  }

  /** Whether the drawing has a key only the keyboard tells of, so that the service is asked for them. */
  get hasOwn() {
    return this.board.keys.some((k) => k.own || k.turns);
  }

  /** The page lost the keyboard: what was down is let go, unseen. */
  release() {
    this.down.clear();
    this.altGr = false;
    this.ctrl = null;
  }

  /** Starts over: nothing pressed, nothing loose, no last key. */
  clear() {
    this.pressed.clear();
    this.loose = [];
    this.last = null;
    this.most = this.down.size;
  }
}
