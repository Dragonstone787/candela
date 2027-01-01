// @ts-check
// Which place on a keyboard a light is, from the name the keyboard's lighting gives
// it ("Left Shift", "KP 7", "Key: Number Pad 7"): the same as the service's
// `keys::place_of` (crates/candela-core/src/keys.rs), so an area of keys ("KeyW",
// "F1") picks the same lights in the editor's preview as on the PC. No DOM.

/** @type {[string[], string][]} */
const PLACES = [
  [['esc', 'escape'], 'Escape'],
  [['print', 'printscreen', 'prtsc', 'prtscn', 'prtscr'], 'PrintScreen'],
  [['scrolllock', 'scroll', 'scrlk'], 'ScrollLock'],
  [['pause', 'pause/break', 'break'], 'Pause'],
  [['`', '~', 'grave', 'backtick', 'tilde'], 'Backquote'],
  [['-', 'minus'], 'Minus'],
  [['=', 'equals', 'equal'], 'Equal'],
  [['backspace', 'bksp'], 'Backspace'],
  [['insert', 'ins'], 'Insert'],
  [['home'], 'Home'],
  [['pageup', 'pgup'], 'PageUp'],
  [['tab'], 'Tab'],
  [['[', 'leftbracket'], 'BracketLeft'],
  [[']', 'rightbracket'], 'BracketRight'],
  [['\\', '\\(ansi)', 'backslash', '#', '#(iso)', 'iso#'], 'Backslash'],
  [['delete', 'del'], 'Delete'],
  [['end'], 'End'],
  [['pagedown', 'pgdn'], 'PageDown'],
  [['capslock', 'caps'], 'CapsLock'],
  [[';', 'semicolon'], 'Semicolon'],
  [["'", 'quote', 'apostrophe'], 'Quote'],
  [['enter', 'return', 'enter(iso)'], 'Enter'],
  [['leftshift', 'lshift', 'shift'], 'ShiftLeft'],
  [['\\(iso)', 'iso\\'], 'IntlBackslash'],
  [[',', 'comma'], 'Comma'],
  [['.', 'period', 'dot'], 'Period'],
  [['/', 'slash'], 'Slash'],
  [['ro', '/(abnt2)'], 'IntlRo'],
  [['yen'], 'IntlYen'],
  [['muhenkan'], 'NonConvert'],
  [['henkan'], 'Convert'],
  [['kana'], 'KanaMode'],
  [['rightshift', 'rshift'], 'ShiftRight'],
  [['up', 'uparrow'], 'ArrowUp'],
  [['left', 'leftarrow'], 'ArrowLeft'],
  [['down', 'downarrow'], 'ArrowDown'],
  [['right', 'rightarrow'], 'ArrowRight'],
  [['leftctrl', 'lctrl', 'leftcontrol', 'ctrl', 'control'], 'ControlLeft'],
  [['leftwin', 'lwin', 'leftwindows', 'win', 'windows', 'leftsuper', 'super'], 'MetaLeft'],
  [['leftalt', 'lalt', 'alt'], 'AltLeft'],
  [['space', 'spacebar'], 'Space'],
  [['rightalt', 'ralt', 'altgr'], 'AltRight'],
  [['rightwin', 'rwin', 'rightwindows'], 'MetaRight'],
  [['menu', 'rightmenu', 'application', 'app'], 'ContextMenu'],
  [['rightctrl', 'rctrl', 'rightcontrol'], 'ControlRight'],
  [['numlock', 'numlk'], 'NumLock'],
  [['kp/', 'kpdivide', 'kpslash'], 'NumpadDivide'],
  [['kp*', 'kpmultiply', 'kpasterisk'], 'NumpadMultiply'],
  [['kp-', 'kpminus', 'kpsubtract'], 'NumpadSubtract'],
  [['kp+', 'kpplus', 'kpadd'], 'NumpadAdd'],
  [['kpenter'], 'NumpadEnter'],
  [['kp.', 'kpdecimal', 'kpdel', 'kpperiod'], 'NumpadDecimal'],
  [['mute'], 'AudioVolumeMute'],
  [['volumeup', 'vol+'], 'AudioVolumeUp'],
  [['volumedown', 'vol-'], 'AudioVolumeDown'],
  [['next', 'nexttrack'], 'MediaTrackNext'],
  [['previous', 'previoustrack'], 'MediaTrackPrevious'],
  [['stop'], 'MediaStop'],
  [['play', 'play/pause', 'playpause'], 'MediaPlayPause'],
];

/** A name as the service compares it: small letters, no spaces, "key:" and long numpad words shortened. @param {string} name */
export function normalize(name) {
  let s = String(name ?? '').trim().toLowerCase();
  if (s.startsWith('key:')) s = s.slice(4);
  for (const long of ['number pad', 'numpad', 'keypad']) s = s.replaceAll(long, 'kp');
  return s.replace(/\s+/g, '');
}

/**
 * The place of a key from its name, as browsers name places (`KeyW`, `F1`,
 * `Numpad7`); null for a light that is no key.
 * @param {string} name @returns {string | null}
 */
export function placeOf(name) {
  const n = normalize(name);
  const hit = PLACES.find(([names]) => names.includes(n));
  if (hit) return hit[1];
  if (n.length === 1) {
    if (n >= 'a' && n <= 'z') return `Key${n.toUpperCase()}`;
    if (n >= '0' && n <= '9') return `Digit${n}`;
    return null;
  }
  if (n === 'kp0') return 'Numpad0';
  const numbered = (/** @type {string} */ prefix) => {
    if (!n.startsWith(prefix)) return null;
    const d = n.slice(prefix.length);
    return /^[1-9]\d*$/.test(d) ? Number(d) : null;
  };
  const kp = numbered('kp');
  if (kp !== null) return kp <= 9 ? `Numpad${kp}` : null;
  const f = numbered('f');
  return f !== null && f >= 1 && f <= 24 ? `F${f}` : null;
}

/** The places of the keys of each group a ready-made area offers. */
export const KEY_GROUPS = {
  wasd: ['KeyW', 'KeyA', 'KeyS', 'KeyD'],
  arrows: ['ArrowUp', 'ArrowLeft', 'ArrowDown', 'ArrowRight'],
  fkeys: Array.from({ length: 12 }, (_, i) => `F${i + 1}`),
  numbers: Array.from({ length: 10 }, (_, i) => `Digit${i}`),
  numpad: [...Array.from({ length: 10 }, (_, i) => `Numpad${i}`), 'NumLock', 'NumpadDivide', 'NumpadMultiply', 'NumpadSubtract', 'NumpadAdd', 'NumpadEnter', 'NumpadDecimal'],
  letters: Array.from({ length: 26 }, (_, i) => `Key${String.fromCharCode(65 + i)}`),
  space: ['ControlLeft', 'MetaLeft', 'AltLeft', 'Space', 'AltRight', 'MetaRight', 'ContextMenu', 'ControlRight'],
};

/** A key's place in short words for a chip or a tooltip ("W", "F5", "Num 7"). @param {string} place */
export function placeLabel(place) {
  const p = String(place);
  if (/^Key[A-Z]$/.test(p)) return p.slice(3);
  if (/^Digit\d$/.test(p)) return p.slice(5);
  if (/^Numpad\d$/.test(p)) return `Num ${p.slice(6)}`;
  if (/^Arrow/.test(p)) return { ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→' }[p] ?? p;
  const bare = p.replace(/(Left|Right)$/, '');
  return SHORT[p] ?? SHORT[bare] ?? bare.replace(/^Numpad/, 'Num ');
}

/** What a keycap says, as short as it goes: the number pad's keys without "Num". @param {string} place */
export function capLabel(place) {
  const p = String(place);
  if (/^Numpad\d$/.test(p)) return p.slice(6);
  return NUMPAD[p] ?? placeLabel(p);
}

const NUMPAD = /** @type {Record<string, string>} */ ({
  NumpadDivide: '/', NumpadMultiply: '*', NumpadSubtract: '-', NumpadAdd: '+', NumpadEnter: 'Ent', NumpadDecimal: '.', NumpadEqual: '=',
});

/** Short words for keys with long names, as keycaps say them. */
const SHORT = /** @type {Record<string, string>} */ ({
  Control: 'Ctrl', Escape: 'Esc', Backspace: 'Bksp', CapsLock: 'Caps', PrintScreen: 'Prt', ScrollLock: 'Scr', Insert: 'Ins', Delete: 'Del',
  PageUp: 'PgUp', PageDown: 'PgDn', NumLock: 'Num', ContextMenu: 'Menu', Backquote: '`', Minus: '-', Equal: '=', BracketLeft: '[',
  BracketRight: ']', Backslash: '\\', Semicolon: ';', Quote: "'", Comma: ',', Period: '.', Slash: '/', Space: 'Space', Meta: 'Win',
});
