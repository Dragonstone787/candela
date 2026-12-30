// @ts-check
// The user's whole keyboard as it is drawn (no DOM; kit/keymap.js draws it): where each
// key sits, by the keyboard's size and shape and by what it has besides, and what stands
// on each with the keyboard layout in use. The contract is `GET /api/keyboards`
// (docs/develop/api/keyboards.md, "Keyboards"). Lengths are in keys: 1 is the width of a letter's key.

import { messages } from './i18n.js';
import { keyWord } from './hotkey.js';

const t = messages('shell.board', {
  escape: 'Esc',
  capsLock: 'Caps',
  numLock: 'Num',
  fn: 'Fn',
  knob: 'Knob',
  'size.100': 'Full size',
  'size.96': '96 %, number pad close by',
  'size.80': 'Without a number pad',
  'size.75': '75 %, compact',
  'size.65': '65 %, no F keys',
  'size.60': '60 %, no arrow keys',
});

/**
 * A key of the drawing. `code`: its place as browsers name it (`KeyY`), '' for one they
 * don't know. `label`: what stands on it; `icon`: a sign in its place; `name`: what it is
 * called. `step`: how much further left the upper half of a high Enter reaches. `turn`:
 * degrees it is turned about its middle. `own` and `turns`: as an {@link Extra} has them.
 * @typedef {{ id: string, code: string, label: string, icon?: string, name: string, x: number, y: number, w: number, h: number, step?: number,
 *   turn?: number, round?: boolean, own?: string, turns?: [string, string] }} BoardKey
 * @typedef {{ w: number, h: number, keys: BoardKey[] }} Board
 *
 * A keyboard as the service describes it, or as the user picked it.
 * @typedef {{ size: string, iso: boolean, has_fn?: boolean, extras?: Extra[] }} Kind
 * A key not every keyboard has. `key`: the name hotkeys have for it when the keyboard
 * itself tells of it (of a knob: that it is pressed); `turns`: a knob's, turned left and right.
 * @typedef {{ name: string, code?: string, side: 'left' | 'top_left' | 'top_right', key?: string, turns?: [string, string] }} Extra
 *
 * The key at each place, as hotkeys name it, with the sign on it where that doesn't say.
 * @typedef {Record<string, { key: string, sign?: string }>} Keys
 */

/** The sizes, the largest first, as the service names them. */
export const SIZES = ['100', '96', '80', '75', '65', '60'];

/** A size in words. @param {string} size */
export const sizeName = (size) => t(/** @type {any} */ (`size.${size}`));

/** @typedef {{ code: string, x: number, y: number, w: number, h: number, step?: number }} Place */

/**
 * Keys in a row from `x`: "Tab:1.5 KeyQ _:0.25 PrintScreen", each one wide unless it
 * says so; "_" is a gap.
 * @param {string} text @param {number} x @param {number} y @returns {Place[]}
 */
function row(text, x, y) {
  return text.split(' ').flatMap((word) => {
    const [code, w = '1'] = word.split(':');
    const place = { code, x, y, w: Number(w), h: 1 };
    x += place.w;
    return code === '_' ? [] : [place];
  });
}

/** The letters with what is round them, 15 wide. @param {number} y @param {{ iso: boolean, first: string, compact: boolean, fn: boolean }} how */
function letters(y, { iso, first, compact, fn }) {
  const last = compact ? 'ShiftRight:1.75 ArrowUp' : 'ShiftRight:2.75';
  const bottom = compact ? 'AltRight Fn ControlRight ArrowLeft ArrowDown ArrowRight'
    : `AltRight:1.25 ${fn ? 'Fn' : 'MetaRight'}:1.25 ContextMenu:1.25 ControlRight:1.25`;
  return [
    ...row(`${first} Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal Backspace:2`, 0, y),
    ...row(`Tab:1.5 KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight${iso ? '' : ' Backslash:1.5'}`, 0, y + 1),
    ...row(`CapsLock:1.75 KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote ${iso ? 'Backslash' : 'Enter:2.25'}`, 0, y + 2),
    ...(iso ? [{ code: 'Enter', x: 13.75, y: y + 1, w: 1.25, h: 2, step: 0.25 }] : []),
    ...row(`${iso ? 'ShiftLeft:1.25 IntlBackslash' : 'ShiftLeft:2.25'} KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash ${last}`, 0, y + 3),
    ...row(`ControlLeft:1.25 MetaLeft:1.25 AltLeft:1.25 Space:6.25 ${bottom}`, 0, y + 4),
  ];
}

/** The number pad. `narrow`: the arrow keys reach under it. @param {number} x @param {number} y @param {boolean} narrow @returns {Place[]} */
function numberPad(x, y, narrow) {
  return [
    ...row('NumLock NumpadDivide NumpadMultiply NumpadSubtract', x, y),
    ...row('Numpad7 Numpad8 Numpad9', x, y + 1), { code: 'NumpadAdd', x: x + 3, y: y + 1, w: 1, h: 2 },
    ...row('Numpad4 Numpad5 Numpad6', x, y + 2),
    ...row('Numpad1 Numpad2 Numpad3', x, y + 3), { code: 'NumpadEnter', x: x + 3, y: y + 3, w: 1, h: 2 },
    ...(narrow ? row('Numpad0 NumpadDecimal', x + 1, y + 4) : row('Numpad0:2 NumpadDecimal', x, y + 4)),
  ];
}

/** The keys every keyboard of a kind has. @param {Kind} kind @returns {Place[]} */
function standard({ size, iso, has_fn: fn = false }) {
  const compact = ['96', '75', '65'].includes(size);
  const main = (/** @type {number} */ y, first = 'Backquote') => letters(y, { iso, first, compact, fn: fn || size === '60' });
  const fKeys = 'F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12';
  const column = (/** @type {string} */ codes, /** @type {number} */ y) => codes.split(' ').map((code, i) => ({ code, x: 15, y: y + i, w: 1, h: 1 }));
  switch (size) {
    case '60': return main(0, 'Escape');
    case '65': return [...main(0, 'Escape'), ...column('Delete PageUp PageDown End', 0)];
    case '75': return [...row(`Escape ${fKeys} PrintScreen Insert Delete`, 0, 0), ...main(1), ...column('Home PageUp PageDown End', 1)];
    case '96': return [...row(`Escape ${fKeys} PrintScreen Delete Home End PageUp PageDown`, 0, 0), ...main(1), ...numberPad(15, 1, true)];
    default: return [
      ...row('Escape _ F1 F2 F3 F4 _:0.5 F5 F6 F7 F8 _:0.5 F9 F10 F11 F12 _:0.25 PrintScreen ScrollLock Pause', 0, 0),
      ...main(1.25),
      ...row('Insert Home PageUp', 15.25, 1.25), ...row('Delete End PageDown', 15.25, 2.25),
      ...row('ArrowUp', 16.25, 4.25), ...row('ArrowLeft ArrowDown ArrowRight', 15.25, 5.25),
      ...(size === '80' ? [] : numberPad(18.5, 1.25, false)),
    ];
  }
}

/** Keys one above the other left of the rest: as many as there are rows. */
const COLUMN = 5;

/**
 * Where the keys go that not every keyboard has: beside the others at the left, or above
 * them; four at the right of a full-size one fit over the number pad.
 * @param {Extra[]} extras @param {Kind} kind @param {number} width
 * @returns {{ extra: Extra, x: number, y: number }[]}
 */
function besides(extras, { size }, width) {
  const on = (/** @type {Extra['side']} */ side) => extras.filter((e) => e.side === side);
  const [left, topLeft, topRight] = [on('left'), on('top_left'), on('top_right')];
  const rows = left.length > COLUMN && ['100', '80'].includes(size) ? COLUMN + 1 : COLUMN;
  const columns = Math.ceil(left.length / rows);
  // One column of as many keys as there are rows of letters stands beside those.
  const from = rows === COLUMN && ['100', '80'].includes(size) ? 1.25 : 0;
  const overPad = size === '100' && topRight.length <= 4;
  return [
    ...left.map((extra, i) => ({ extra, x: Math.floor(i / rows) - columns - 0.25, y: from + (i % rows) })),
    ...topLeft.map((extra, i) => ({ extra, x: i, y: -1.25 })),
    ...topRight.map((extra, i) => ({ extra, x: overPad ? 18.5 + i : width - topRight.length + i, y: overPad ? 0 : -1.25 })),
  ];
}

/** Signs for keys whose name is too long for them, or says less. @type {Record<string, { label?: string, icon?: string }>} */
const SIGNS = {
  Space: { label: '' }, Tab: { label: '⇥' }, Enter: { label: '⏎' }, NumpadEnter: { label: '⏎' }, Backspace: { label: '⌫' }, ContextMenu: { label: '☰' },
  ShiftLeft: { label: '⇧' }, ShiftRight: { label: '⇧' },
  NumpadAdd: { label: '+' }, NumpadSubtract: { label: '−' }, NumpadMultiply: { label: '×' }, NumpadDivide: { label: '÷' }, NumpadDecimal: { label: '.' },
  AudioVolumeMute: { icon: 'mute' }, AudioVolumeUp: { icon: 'volume' }, AudioVolumeDown: { icon: 'volume-low' },
  MediaPlayPause: { icon: 'play' }, MediaTrackNext: { icon: 'step-fwd' }, MediaTrackPrevious: { icon: 'step-back' }, MediaStop: { label: '■' },
  // Keys the keyboard itself tells of.
  MacroRecord: { label: 'MR' }, Profile: { icon: 'profiles' }, Brightness: { icon: 'sun' }, WinLock: { icon: 'lock' }, GameMode: { icon: 'games' },
  StreamDeck: { label: 'SD' }, Logo: { label: 'Logo' },
};

/** What the keys are called that can't be a hotkey. @param {string} code */
function fixedName(code) {
  switch (code) {
    case 'Escape': return t('escape');
    case 'CapsLock': return t('capsLock');
    case 'NumLock': return t('numLock');
    case 'Fn': return t('fn');
    case 'ControlLeft': case 'ControlRight': return keyWord('Ctrl');
    case 'ShiftLeft': case 'ShiftRight': return keyWord('Shift');
    case 'AltLeft': case 'AltRight': return keyWord('Alt');
    case 'MetaLeft': case 'MetaRight': return keyWord('Win');
    default: return code;
  }
}

/**
 * What stands on the key at a place, and what it is called.
 * @param {string} code @param {Keys} keys @returns {{ label: string, icon?: string, name: string }}
 */
export function onPlace(code, keys) {
  const key = keys[code];
  const name = key ? key.sign ?? keyWord(key.key) : fixedName(code);
  const digit = /^Numpad(\d)$/.exec(code)?.[1];
  return { label: digit ?? name, name, ...SIGNS[code] };
}

/** Whether a key without a place is one to turn. @param {string} name */
const isRound = (name) => /^(knob|dial|scroll wheel)$/i.test(name);

/** What stands on a key not every keyboard has, and what it is to hotkeys. @param {Extra} extra @param {Keys} keys */
function onExtra({ name, code, key, turns }, keys) {
  const own = { ...(key ? { own: key } : {}), ...(turns ? { turns } : {}) };
  if (code) return { ...onPlace(code, keys), ...own };
  if (isRound(name)) return { label: '', name: /wheel/i.test(name) ? name : t('knob'), round: true, ...own };
  return key ? { label: keyWord(key), name: keyWord(key), ...SIGNS[key], ...own } : { label: name, name };
}

/**
 * The drawing of a keyboard.
 * @param {Kind} kind @param {Keys} keys  Of `GET /api/keyboards`.
 * @returns {Board}
 */
export function boardOf(kind, keys) {
  const places = standard(kind);
  const width = Math.max(...places.map((p) => p.x + p.w));
  const drawn = [
    ...places.map((p) => ({ ...p, id: p.code, ...onPlace(p.code, keys) })),
    ...besides(kind.extras ?? [], kind, width).map(({ extra, x, y }) => ({
      id: extra.code ?? `extra:${extra.name}`, code: extra.code ?? '', x, y, w: 1, h: 1, ...onExtra(extra, keys),
    })),
  ];
  return framed(drawn);
}

/** The drawing with its top left key at the corner. @param {BoardKey[]} keys @returns {Board} */
export function framed(keys) {
  if (!keys.length) return { w: 0, h: 0, keys };
  const [x0, y0] = [Math.min(...keys.map((k) => k.x - (k.step ?? 0))), Math.min(...keys.map((k) => k.y))];
  return {
    w: Math.max(...keys.map((k) => k.x + k.w)) - x0,
    h: Math.max(...keys.map((k) => k.y + k.h)) - y0,
    keys: keys.map((k) => ({ ...k, x: k.x - x0, y: k.y - y0 })),
  };
}

/**
 * The key next to `id` in a direction, as the arrow keys go: the nearest one whose middle
 * is further that way, those in line with it first; `id` itself at the edge.
 * @param {BoardKey[]} keys @param {string} id
 * @param {'left' | 'right' | 'up' | 'down' | 'first' | 'last'} way
 */
export function nextOn(keys, id, way) {
  const mid = (/** @type {BoardKey} */ k) => [k.x + k.w / 2, k.y + k.h / 2];
  const from = keys.find((k) => k.id === id);
  if (!from) return id;
  const [x, y] = mid(from);
  const inRow = keys.filter((k) => Math.abs(mid(k)[1] - y) < 0.6);
  if (way === 'first' || way === 'last') {
    return inRow.reduce((best, k) => ((way === 'first') === (k.x < best.x) ? k : best)).id;
  }
  const sideways = way === 'left' || way === 'right';
  const forward = way === 'right' || way === 'down' ? 1 : -1;
  /** How far a key is along the way, and how far beside it. @param {BoardKey} k */
  const off = (k) => {
    const [dx, dy] = [mid(k)[0] - x, mid(k)[1] - y];
    return sideways ? [dx * forward, Math.abs(dy)] : [dy * forward, Math.abs(dx)];
  };
  const found = (sideways ? inRow : keys).filter((k) => k.id !== id && off(k)[0] > 0.4);
  const cost = (/** @type {BoardKey} */ k) => { const [along, beside] = off(k); return sideways ? along + beside : along * 4 + beside; };
  return found.reduce((/** @type {BoardKey | null} */ best, k) => (!best || cost(k) < cost(best) ? k : best), null)?.id ?? id;
}

/**
 * A short text as it fits on a drawn key: at most `lines` lines no wider than `width`,
 * broken at spaces; a word too long for its line is cut with "…", and so is the last line
 * when words are left over. A stub of three letters or fewer ("Thr…") says nothing: that
 * line goes, and with it the whole text if it was the first. Empty when nothing fits.
 * @param {string} text @param {number} width @param {(text: string) => number} measure  The width of a text.
 * @param {number} [lines] @returns {string[]}
 */
export function keyLines(text, width, measure, lines = 2) {
  const words = text.split(/\s+/).filter(Boolean);
  const fits = (/** @type {string} */ x) => measure(x) <= width;
  /** The longest start of `x` that fits with "…" after it. @param {string} x */
  const cut = (x) => {
    let n = x.length - 1;
    while (n > 0 && !fits(`${x.slice(0, n).trimEnd()}…`)) n--;
    return n > 0 ? `${x.slice(0, n).trimEnd()}…` : '';
  };
  /** @type {string[]} */
  const out = [];
  let i = 0, short = false;
  while (out.length < lines && i < words.length) {
    if (!fits(words[i])) {
      out.push(cut(words[i]));
      short = true;
      break;
    }
    let line = words[i++];
    while (i < words.length && fits(`${line} ${words[i]}`)) line += ` ${words[i++]}`;
    out.push(line);
  }
  if (!short && i < words.length && out.length) out[out.length - 1] = fits(`${out[out.length - 1]}…`) ? `${out[out.length - 1]}…` : cut(out[out.length - 1]);
  // A stub of three letters or fewer goes, and a line before it says that something was left.
  const stub = (/** @type {string} */ x) => x.endsWith('…') && x.slice(0, -1).replace(/[^\p{L}\p{N}]/gu, '').length <= 3;
  while (out.length && (stub(out[out.length - 1]) || !out[out.length - 1])) {
    out.pop();
    if (out.length) out[out.length - 1] = fits(`${out[out.length - 1]}…`) ? `${out[out.length - 1]}…` : cut(out[out.length - 1]);
  }
  return out;
}
