// @ts-check
// Keys that work from any program (no DOM): a key press, or a press of a mouse button, as
// the service asks for it (`POST /api/hotkeys/check`; docs/develop/api/quick-control.md, "Hotkeys"), a key's
// parts and what they are called in the language on show, and whether two keys are the
// same however they are written. The numbered buttons of sticks, gamepads and Stream Decks
// are keys too, written with their device ("Button5@3344-0194"). Which key was pressed, and whether it can be a hotkey, the service says: it
// alone knows the keyboard layout in use, and what Windows keeps for itself.

import { api } from './api.js';
import { messages } from './i18n.js';

/** What stands on keys, by the names the service writes ("PageUp"); short, as on a key. */
const t = messages('shell.keys', {
  Ctrl: 'Ctrl',
  Alt: 'Alt',
  Shift: 'Shift',
  Win: 'Win',
  Space: 'Space',
  Tab: 'Tab',
  Enter: 'Enter',
  Backspace: 'Backspace',
  PageUp: 'PgUp',
  PageDown: 'PgDn',
  End: 'End',
  Home: 'Home',
  Insert: 'Ins',
  Delete: 'Del',
  PrintScreen: 'PrtSc',
  Pause: 'Pause',
  ScrollLock: 'ScrLk',
  Menu: 'Menu',
  Left: '←',
  Up: '↑',
  Right: '→',
  Down: '↓',
  NumpadPlus: 'Num +',
  NumpadMinus: 'Num −',
  NumpadMultiply: 'Num ×',
  NumpadDivide: 'Num ÷',
  NumpadDecimal: 'Num .',
  VolumeMute: 'Mute',
  VolumeDown: 'Volume −',
  VolumeUp: 'Volume +',
  MediaNext: 'Next track',
  MediaPrevious: 'Previous track',
  MediaStop: 'Stop',
  MediaPlay: 'Play/Pause',
  LaunchMail: 'Mail',
  LaunchMedia: 'Media player',
  LaunchApp1: 'Computer',
  LaunchApp2: 'Calculator',
  BrowserBack: 'Browser back',
  BrowserForward: 'Browser forward',
  BrowserRefresh: 'Browser refresh',
  BrowserStop: 'Browser stop',
  BrowserSearch: 'Browser search',
  BrowserFavorites: 'Browser favourites',
  BrowserHome: 'Browser home',
  // Keys that only the keyboard itself tells of; its media keys are called as Windows' are.
  MacroRecord: 'Macro recording',
  Profile: 'Profile key',
  Brightness: 'Brightness key',
  WinLock: 'Win lock',
  GameMode: 'Game mode',
  StreamDeck: 'Stream Deck',
  Copilot: 'Copilot',
  Logo: 'Logo key',
  DialLeft: 'Knob left',
  DialPress: 'Knob pressed',
  DialRight: 'Knob right',
  // The mouse's buttons that can be hotkeys.
  MouseMiddle: 'Middle button',
  MouseBack: 'Back button',
  MouseForward: 'Forward button',
  // Keys that are no hotkeys, but that one can press.
  Escape: 'Esc',
  CapsLock: 'Caps Lock',
  NumLock: 'Num Lock',
  ShiftLeft: 'Shift',
  ShiftRight: 'Right Shift',
  ControlLeft: 'Ctrl',
  ControlRight: 'Right Ctrl',
  AltLeft: 'Alt',
  AltRight: 'Right Alt',
  MetaLeft: 'Win',
  MetaRight: 'Right Win',
  // Numbered buttons, with their device beside them.
  'numbered.button': 'Button {n}',
  'numbered.hat': 'Hat {n} {way}',
  'numbered.dialLeft': 'Knob {n} left',
  'numbered.dialPress': 'Knob {n} pressed',
  'numbered.dialRight': 'Knob {n} right',
});

/** A numbered button, a direction of a hat or a dial, and the device it is on. */
const NUMBERED = /^(?:Button(\d+)|Hat(\d+)(Up|Right|Down|Left)|Dial(\d+)(Left|Press|Right))(?:@([\da-f-]+))?$/;

/** What a numbered button is called; '' for any other key. @param {string} name */
function numberedWord(name) {
  const [, button, hat, way, dial, what] = NUMBERED.exec(name) ?? [];
  if (button) return t('numbered.button', { n: button });
  if (hat) return t('numbered.hat', { n: hat, way: t(/** @type {any} */ (way)) });
  return dial ? t(/** @type {any} */ (`numbered.dial${what}`), { n: dial }) : '';
}

/** The device a numbered button is on ("3344-0194"); '' for any other key. @param {string} text */
export const deviceOf = (text) => NUMBERED.exec(bareKey(text))?.[6] ?? '';

/** The mouse's buttons that can be hotkeys, by `MouseEvent.button`: the wheel's press, back and forward. */
export const MOUSE_BUTTONS = /** @type {Readonly<Record<number, string>>} */ ({ 1: 'MouseMiddle', 3: 'MouseBack', 4: 'MouseForward' });
/** Other names the service reads for them. */
const MOUSE_ALIASES = /** @type {Record<string, string>} */ ({ Mouse3: 'MouseMiddle', Mouse4: 'MouseBack', Mouse5: 'MouseForward' });

/** The modifiers as the service writes them, in its order, by the names it also reads. */
const MODIFIERS = /** @type {const} */ ([['Ctrl', 'ctrl', 'control'], ['Alt', 'alt'], ['Shift', 'shift'], ['Win', 'win', 'windows', 'super', 'meta']]);
export const MODIFIER_NAMES = MODIFIERS.map(([name]) => name);

/** `KeyboardEvent.code` and `key` of the modifiers, AltGr among them. */
const MODIFIER = /^(Control|Alt|Shift|Meta|OS|AltGraph)(Left|Right)?$/;

/**
 * A key as the service checks it: its place on the keyboard (`code`) with the modifiers
 * held, or written out (`key`).
 * @typedef {{ code: string, ctrl: boolean, alt: boolean, shift: boolean, win: boolean } | { key: string }} Pressed
 * What `POST /api/hotkeys/check` says of it.
 * @typedef {{ key: string | null, sign?: string | null, problem: 'types' | 'alone' | 'debugger' | 'windows' | 'break' | 'unknown' | 'unpressable' | 'own' | null,
 *   used_by?: { id: string, do: { action: string }, name: string, what: string | null } | null,
 *   types?: { text: string, language: string }[], common?: boolean, taken?: boolean, heard?: boolean | null, device?: string | null, shared?: boolean,
 *   num_lock?: { key: string, name: string }, games?: { id: string, name: string, actions: string[], more?: number }[] }} Checked
 * `heard`: of a key that only the device itself tells of, whether one does now, and `device`
 * is what that one is called, for a numbered button. `num_lock`: a number pad's digit whose key with Num
 * Lock off (`key`) is another hotkey's (`name`), so it works with Num Lock on only. `shared`: a button of the mouse or of
 * a stick, which the program in front gets too. `games`: what exactly
 * this key, with these modifiers, does in the games whose keys Candela read (three games
 * at most, left out when in none; six actions of each at most, `more` says how many besides).
 */

/**
 * A key press: the modifiers held, in the service's order, and the key as the service
 * takes it, null while only modifiers are down.
 *
 * AltGr is Ctrl+Alt to Windows, which a browser doesn't say while AltGr types a
 * character. A key without a place (a macro program's F13, sent by its name alone) goes
 * by what the browser calls it.
 * @param {{ code?: string, key?: string, ctrlKey?: boolean, altKey?: boolean, shiftKey?: boolean, metaKey?: boolean, getModifierState?: (key: string) => boolean }} e
 * @returns {{ held: string[], key: Pressed | null }}
 */
export function pressed(e) {
  const altGr = e.getModifierState?.('AltGraph') ?? false;
  const mods = { ctrl: !!e.ctrlKey || altGr, alt: !!e.altKey || altGr, shift: !!e.shiftKey, win: !!e.metaKey };
  const held = MODIFIERS.filter(([, name]) => mods[/** @type {keyof typeof mods} */ (name)]).map(([name]) => name);
  const [code, name] = [String(e.code ?? ''), String(e.key ?? '')];
  if (MODIFIER.test(code) || MODIFIER.test(name)) return { held, key: null };
  if (code && code !== 'Unidentified') return { held, key: { code, ...mods } };
  return { held, key: name && name !== 'Unidentified' ? { key: [...held, name === ' ' ? 'Space' : name].join('+') } : null };
}

/**
 * The parts of a key as the service writes them, the modifiers first in its
 * order ("shift+ctrl+o" → ["Ctrl", "Shift", "O"]); none for no key. A key that
 * ends in "+" (only modifiers pressed yet) gives just its modifiers.
 * @param {string} text
 * @returns {string[]}
 */
export function hotkeyParts(text) {
  const parts = String(text || '').split('+').map((p) => p.trim()).filter(Boolean);
  const isMod = (/** @type {string} */ p) => MODIFIERS.find(([, ...names]) => /** @type {readonly string[]} */ (names).includes(p.toLowerCase()))?.[0];
  const mods = MODIFIER_NAMES.filter((name) => parts.some((p) => isMod(p) === name));
  return [...mods, ...parts.filter((p) => !isMod(p)).map((k) => (k.length === 1 ? k.toUpperCase() : k))];
}

/** A media key as the keyboard itself tells of it, by the name of the one Windows sees. @param {string} name */
const asWindows = (name) => name.replace(/^Keyboard(?=Volume)/, '').replace('KeyboardMute', 'VolumeMute').replace(/^Keyboard/, 'Media');

/** What a key is called in the language on show: "PgUp", "Num 7"; the names of letters, digits and F keys stay. @param {string} name */
export function keyWord(name) {
  const digit = /^Numpad(\d)$/.exec(name)?.[1];
  const numbered = numberedWord(name);
  if (numbered) return numbered;
  return digit ? `Num ${digit}` : t(/** @type {any} */ (asWindows(MOUSE_ALIASES[name] ?? name)));
}

/** Whether a key is a button of the mouse: the program in front gets its click too. @param {string} text */
export const isMouse = (text) => /^mouse(middle|back|forward|[345])$/i.test(bareKey(text));

/**
 * A press of a mouse button as the service checks it, with the modifiers held; null for
 * the left and right buttons, which are never hotkeys.
 * @param {{ button: number, ctrlKey?: boolean, altKey?: boolean, shiftKey?: boolean, metaKey?: boolean }} e
 * @returns {{ key: string } | null}
 */
export function clicked(e) {
  const name = MOUSE_BUTTONS[e.button];
  if (!name) return null;
  const mods = { ctrl: !!e.ctrlKey, alt: !!e.altKey, shift: !!e.shiftKey, win: !!e.metaKey };
  const held = MODIFIERS.filter(([, flag]) => mods[/** @type {keyof typeof mods} */ (flag)]).map(([m]) => m);
  return { key: [...held, name].join('+') };
}

/** Whether a key is a turn of a knob, which has no way of being held. @param {string} text */
export const isTurn = (text) => /^Dial\d*(Left|Right)(@|$)/.test(bareKey(text));

/** Whether a key is a media key as the keyboard itself tells of it: Windows may see the same press. @param {string} text */
export const mayComeTwice = (text) => bareKey(text).startsWith('Keyboard');

/**
 * What a key's parts are called, one by one ("Ctrl", "Alt", "Ö"). `sign`: what stands on
 * the key, where its name doesn't say ("Oem3").
 * @param {string} text @param {string | null} [sign]
 */
export function hotkeyWords(text, sign) {
  const parts = hotkeyParts(text);
  const last = parts.length - 1;
  return parts.map((p, i) => (sign && i === last && !MODIFIER_NAMES.includes(/** @type {any} */ (p)) ? sign : keyWord(p)));
}

/** A key in words: "Ctrl+Alt+Ö". @param {string} text @param {string | null} [sign] */
export const hotkeyText = (text, sign) => hotkeyWords(text, sign).join('+');

/** The key of a hotkey without its modifiers, as the service names it: "O"; '' for none. @param {string} text */
export const bareKey = (text) => hotkeyParts(text).filter((p) => !MODIFIER_NAMES.includes(/** @type {any} */ (p))).at(-1) ?? '';

/**
 * `text` with one modifier more, or one less if it has it: "Alt+L" with "Ctrl" is
 * "Ctrl+Alt+L".
 * @param {string} text @param {string} modifier
 */
export function toggled(text, modifier) {
  const parts = hotkeyParts(text);
  return hotkeyParts((parts.includes(modifier) ? parts.filter((p) => p !== modifier) : [modifier, ...parts]).join('+')).join('+');
}

/**
 * Whether two keys are the same, however they are written ("ctrl+shift+o" and
 * "Shift+Ctrl+O" are). No key is the same as no key only.
 * @param {string} a
 * @param {string} b
 */
export function sameHotkey(a, b) {
  const norm = (/** @type {string} */ text) => hotkeyParts(text).join('+').toLowerCase();
  return norm(a) === norm(b);
}

/**
 * The service's part in setting a key (<cd-hotkey>): what it says of a key, letting go of
 * the hotkeys there are for `seconds`, so that one of them can be pressed too, and the
 * keys no browser sees, which only the keyboard itself tells of.
 */
export const hotkeyService = {
  /** `press`: it is a key for Candela to press, which may be any but its own hotkeys. @param {Pressed & { except?: string, press?: boolean }} key @returns {Promise<Checked>} */
  check: (key) => api.post('/api/hotkeys/check', key),
  /** @param {number} seconds  0 ends it. @returns {Promise<unknown>} */
  pause: (seconds) => api.post('/api/hotkeys/pause', { seconds }),
  /**
   * Waits for such a key to be pressed; `key` is null when none was.
   * @param {number} seconds @param {AbortSignal} signal  Ends the wait. @returns {Promise<{ key: string | null }>}
   */
  heard: (seconds, signal) => api.post('/api/hotkeys/heard', { seconds }, { timeout: (seconds + 10) * 1000, signal }),
  /**
   * Waits for one to be pressed or let go, for a page that shows it: what it is for happens
   * all the same. `after`: the `count` of the last answer.
   * @param {number} seconds @param {number | undefined} after @param {AbortSignal} signal
   * @returns {Promise<{ count: number, last: string | null, down: string[] }>}
   */
  pressed: (seconds, after, signal) => api.post('/api/hotkeys/pressed', { seconds, ...(after == null ? {} : { after }) }, { timeout: (seconds + 10) * 1000, signal }),
};
