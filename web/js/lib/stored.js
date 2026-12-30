// @ts-check
// The keys a keyboard keeps itself (no DOM): what each does in words, what stands on it
// and how the keyboard is drawn on one of its layers, and the changes the page
// (pages/keyboard/stored.js) sends. The contract is `GET /api/keyboards/{id}/keys`
// (docs/develop/api/keyboards.md, "Keyboards"); what the numbers mean, the service says
// (crates/candela-core/src/keymap/does.rs).

import { framed, onPlace } from './board.js';
import { MODIFIER_NAMES, keyWord } from './hotkey.js';
import { messages } from './i18n.js';

/** @typedef {import('./board.js').Keys} Keys @typedef {import('./board.js').BoardKey} BoardKey */
/**
 * What a number does. A `key` is named by its place as browsers name it: what it types is
 * up to the keyboard layout in use.
 * @typedef {'held' | 'toggle' | 'switch' | 'default' | 'default_kept' | 'next_key' | 'tap_toggle'} How
 * @typedef {{ is: 'nothing' } | { is: 'below' } | { is: 'unknown' } | { is: 'key', code: string, with?: string[] }
 *   | { is: 'tap_with', code: string, with: string[] } | { is: 'tap_layer', code: string, layer: number } | { is: 'next_with', with: string[] }
 *   | { is: 'layer', how: How, layer: number, with?: string[] } | { is: 'fn_pair', layer: number } | { is: 'macro', n: number }
 *   | { is: 'named', name: string }} Does
 *
 * What the keyboard keeps a number for: a key (by its cell), or one way a knob turns.
 * @typedef {{ layer: number, cell: string } | { layer: number, knob: number, turn: 'left' | 'right' }} Spot
 * @typedef {'mac' | 'mac_fn' | 'windows' | 'windows_fn' | 'base' | 'fn' | 'empty'} Role
 * @typedef {{ cell: string, x: number, y: number, w: number, h: number, step?: number, turn?: number }} Place
 *
 * The keyboard and its keys. `map`: for each cell the number on every layer; `turns`: for
 * each knob, on every layer, turned left and right; `numbers`: what they do; `offered`:
 * what there is to choose from; `changed`: what differs from before Candela's first
 * change; `elsewhere`: how many keys aren't as Candela left them.
 * @typedef {{ name: string, board: { width: number, height: number, keys: Place[], knobs: (Omit<Place, 'cell'> & { cell?: string })[] },
 *   layers: { role: Role | null }[], in_use: number | null, map: Record<string, number[]>, turns: [number, number][][],
 *   numbers: Record<string, Does>, offered: { group: string, numbers: number[] }[], copy: { at: number } | null,
 *   changed: { at: Spot, first: number }[], elsewhere: number,
 *   result?: { written: number, error: { code: string, text: string } | null } }} Stored
 *
 * What the service asks before a change.
 * @typedef {{ why: string, layer?: number }} Warning
 * One change as it is sent: `with`, modifiers that go along with a plain key.
 * @typedef {{ at: Spot, was: number, to: number, with?: string[] }} Change
 */

const t = messages('keyboard.does', {
  // The layers.
  'layer.mac': 'Mac',
  'layer.mac_fn': 'Mac with Fn',
  'layer.windows': 'Windows',
  'layer.windows_fn': 'Windows with Fn',
  'layer.base': 'Without Fn',
  'layer.fn': 'With Fn',
  'layer.fnMany': 'With Fn {n}',
  'layer.other': 'Layer {n}',
  // What a key does.
  nothing: 'Nothing',
  below: 'As on “{layer}”: {what}',
  belowNone: 'As on the layer below, and there is none',
  belowOption: 'Same as on the layer below',
  tapWith: '{key}; held: {keys}',
  nextWith: '{keys} for the next key',
  left: '{key} (left)',
  right: '{key} (right)',
  capsLock: 'Caps Lock',
  numLock: 'Num Lock',
  'how.held': '{layer}, while held',
  'how.heldWith': '{layer} and {keys}, while held',
  'how.toggle': '{layer}, on and off',
  'how.switch': 'Change to “{layer}”',
  'how.default': '“{layer}” from below, until the keyboard loses power',
  'how.default_kept': '“{layer}” from below, for good',
  'how.next_key': '{layer}, for the next key',
  'how.tap_toggle': '{layer}, while held, or on with several taps',
  fnPair: 'Fn {n}',
  macro: 'Macro {n}',
  unknown: 'Something Candela doesn’t know ({number})',
  // Something with a name.
  power: 'Switch the computer off',
  sleep: 'Sleep',
  wake: 'Wake up',
  eject: 'Eject the disc',
  fast_forward: 'Fast forward',
  rewind: 'Rewind',
  screen_brighter: 'Screen brighter',
  screen_darker: 'Screen darker',
  control_panel: 'Control Panel',
  assistant: 'Assistant',
  mission_control: 'Mission Control',
  launchpad: 'Launchpad',
  mouse_up: 'Mouse up',
  mouse_down: 'Mouse down',
  mouse_left: 'Mouse left',
  mouse_right: 'Mouse right',
  mouse_1: 'Left mouse button',
  mouse_2: 'Right mouse button',
  mouse_3: 'Middle mouse button',
  mouse_4: 'Mouse button back',
  mouse_5: 'Mouse button forward',
  mouseButton: 'Mouse button {n}',
  wheel_up: 'Scroll up',
  wheel_down: 'Scroll down',
  wheel_left: 'Scroll left',
  wheel_right: 'Scroll right',
  mouseSpeed: 'Mouse speed {n}',
  light_on: 'Lighting on',
  light_off: 'Lighting off',
  light_toggle: 'Lighting on or off',
  light_brighter: 'Lighting brighter',
  light_darker: 'Lighting darker',
  light_next: 'Next lighting effect',
  light_previous: 'Previous lighting effect',
  light_breathing: 'Lighting: breathing',
  light_faster: 'Lighting effect faster',
  light_slower: 'Lighting effect slower',
  light_hue_up: 'Next lighting colour',
  light_hue_down: 'Previous lighting colour',
  light_more_colour: 'Lighting colour stronger',
  light_less_colour: 'Lighting colour paler',
  side_light_next: 'Side light: next effect',
  side_light_colour: 'Side light: colour',
  side_light_brighter: 'Side light brighter',
  side_light_darker: 'Side light darker',
  side_light_faster: 'Side light faster',
  side_light_slower: 'Side light slower',
  rollover_on: 'All keys at once (NKRO) on',
  rollover_off: 'All keys at once (NKRO) off',
  rollover_toggle: 'All keys at once (NKRO) on or off',
  win_key_on: 'Win key on',
  win_key_off: 'Win key off',
  win_key_toggle: 'Win key on or off',
  bootloader: 'Update mode for the firmware',
  restart: 'Restart the keyboard',
  debug: 'Messages for firmware authors',
  wipe: 'Erase all keys, macros and settings',
  esc_or_backtick: 'Esc, or ` with Shift or Win',
  bracket: '{sign}; held: {key}',
  caps_word: 'Capitals for one word',
  repeat: 'The last key again',
  layer_lock: 'Keep the layer on',
  option_left: 'Option (left)',
  option_right: 'Option (right)',
  command_left: 'Command (left)',
  command_right: 'Command (right)',
  task_view: 'Task View',
  file_explorer: 'File Explorer',
  screenshot: 'Screenshot of an area',
  cortana: 'Cortana',
  siri: 'Siri',
  bluetooth: 'Bluetooth {n}',
  receiver: 'Wireless receiver',
  battery: 'Show the battery',
  profile: 'Profile {n}',
  mac_or_windows: 'Mac’s or Windows’ keys',
  to_windows: 'Windows’ keys',
  to_mac: 'The Mac’s keys',
  lock_windows: 'Lock Windows',
  lock_mac: 'Lock the Mac',
  globe: 'Globe key',
  focus: 'Focus',
  voice_input: 'Voice input',
  launcher_mac: 'Keychron Launcher (Mac)',
  launcher_windows: 'Keychron Launcher (Windows)',
  // What there is to choose from.
  'group.typing': 'Letters, digits and signs',
  'group.editing': 'Enter, Esc, arrows and the like',
  'group.modifiers': 'Ctrl, Shift, Alt and Win',
  'group.f_keys': 'F keys',
  'group.numpad': 'Number pad',
  'group.media': 'Sound, media and screen',
  'group.programs': 'Programs and browser',
  'group.mouse': 'Mouse',
  'group.lights': 'The keyboard’s lighting',
  'group.layers': 'Layers',
  'group.own': 'The keyboard’s own',
  'group.system': 'Computer',
  'group.none': 'Nothing',
  // A key's own name.
  knob: 'Knob',
  knobMany: 'Knob {n}',
  knobPressed: '{knob} pressed',
  knobLeft: '{knob} turned left',
  knobRight: '{knob} turned right',
});

/** What stands on keys whose place `onPlace` has no sign for: those of Japanese and Korean keyboards, and two of the number pad. @type {Record<string, string>} */
const SIGNS = {
  NumpadEqual: '=', NumpadComma: ',', IntlRo: 'ろ', IntlYen: '¥', KanaMode: 'かな', Convert: '変換', NonConvert: '無変換', Lang1: '한/영', Lang2: '한자',
};

/** The names hotkeys have for the same thing (lib/hotkey.js). @type {Record<string, string>} */
const AS_HOTKEY = {
  media_player: 'LaunchMedia', mail: 'LaunchMail', computer: 'LaunchApp1', calculator: 'LaunchApp2', browser_search: 'BrowserSearch', browser_home: 'BrowserHome',
  browser_back: 'BrowserBack', browser_forward: 'BrowserForward', browser_stop: 'BrowserStop', browser_refresh: 'BrowserRefresh', browser_favourites: 'BrowserFavorites',
};

/** Icons that say what a key does, by its name or how that begins; the others show a short text (FACES) or their name. @type {[RegExp, string][]} */
const ICONS = [
  [/^power$/, 'power'], [/^(sleep|focus)$/, 'moon'], [/^wake$/, 'sun'], [/^media_player$/, 'music'], [/^computer$/, 'k-display'], [/^(browser_search|launchpad)$/, 'search'],
  [/^browser_home$/, 'home'], [/^browser_back$/, 'back'], [/^(browser_refresh|restart)$/, 'refresh'], [/^control_panel$/, 'sliders'], [/^(assistant|cortana|siri|voice_input)$/, 'mic'],
  [/^(mission_control|task_view)$/, 'layout'], [/^(mouse|wheel)/, 'k-mouse'], [/^light_(hue|more|less)/, 'palette'], [/^light_(next|previous|breathing)$/, 'effects'],
  [/^(side_)?light/, 'lighting'], [/^wipe$/, 'reset'], [/^repeat$/, 'redo'], [/^layer_lock$/, 'layers'], [/^file_explorer$/, 'folder'], [/^screenshot$/, 'capture'],
  [/^battery$/, 's-energy'], [/^launcher/, 'external'], [/^globe$/, 'browse'],
];
/** Short texts for keys. @type {Record<string, string>} */
const FACES = {
  eject: '⏏', mail: '✉', browser_forward: '→', browser_stop: '✕', browser_favourites: '★', fast_forward: '»', rewind: '«', screen_brighter: '☀\ufe0e+', screen_darker: '☀\ufe0e−',
  option_left: '⌥', option_right: '⌥', command_left: '⌘', command_right: '⌘', receiver: '2.4G', esc_or_backtick: 'Esc `', caps_word: 'Aa',
  rollover_on: 'NKRO', rollover_off: 'NKRO', rollover_toggle: 'NKRO', bootloader: 'DFU', mac_or_windows: 'Mac/Win', to_windows: 'Win', to_mac: 'Mac',
};

/** Brackets that are modifiers while they are held: the name's parts. */
const BRACKET = /^bracket_(ctrl|shift|alt)_(left|right)$/;

/** Something with a name, in words. @param {string} name */
function named(name) {
  if (AS_HOTKEY[name]) return keyWord(AS_HOTKEY[name]);
  const bracket = BRACKET.exec(name);
  if (bracket) return t('bracket', { sign: bracket[2] === 'left' ? '(' : ')', key: keyWord(`${bracket[1][0].toUpperCase()}${bracket[1].slice(1)}`) });
  if (name === 'enter_shift') return t('bracket', { sign: keyWord('Enter'), key: keyWord('Shift') });
  const [, what, n] = /^(bluetooth|profile|mouse|mouse_speed)_(\d)$/.exec(name) ?? [];
  if (what === 'mouse' && Number(n) > 5) return t('mouseButton', { n });
  if (what === 'mouse_speed') return t('mouseSpeed', { n });
  if (what === 'bluetooth' || what === 'profile') return t(what, { n });
  return t(/** @type {any} */ (name));
}

/** What stands on a key that does something with a name. @param {string} name @returns {{ label: string, icon?: string }} */
function namedFace(name) {
  const icon = ICONS.find(([is]) => is.test(name))?.[1];
  const n = /^(?:bluetooth|profile)_(\d)$/.exec(name)?.[1];
  if (n) return { label: `${name[0] === 'b' ? 'BT' : 'P'}${n}` };
  return { label: FACES[name] ?? named(name), ...(icon ? { icon } : {}) };
}

/** The sides of the modifiers. */
const SIDE = /^(?:Control|Shift|Alt|Meta)(Left|Right)$/;

/** A plain key: what stands on it, and its name, with its side where there are two. @param {string} code @param {Keys} keys */
function plain(code, keys) {
  const sign = SIGNS[code];
  if (sign && !keys[code]) return { label: sign, name: code.startsWith('Numpad') ? `Num ${sign}` : sign };
  const on = onPlace(code, keys);
  const side = SIDE.exec(code)?.[1];
  if (side) return { ...on, name: side === 'Left' ? t('left', { key: on.name }) : t('right', { key: on.name }) };
  // Their names on the key are short.
  return code === 'CapsLock' ? { ...on, name: t('capsLock') } : code === 'NumLock' ? { ...on, name: t('numLock') } : on;
}

/** Modifiers as they are written: "Ctrl+Shift". @param {string[]} names */
const plus = (names) => MODIFIER_NAMES.filter((m) => names.includes(m)).map(keyWord).join('+');

/** The layers for a role. @param {Stored} view @param {Role} role */
const layersFor = (view, role) => view.layers.flatMap((l, i) => (l.role === role ? [i] : []));

/** What a layer is called. @param {Stored} view @param {number} layer */
export function layerName(view, layer) {
  const role = view.layers[layer]?.role;
  if (!role || role === 'empty') return t('layer.other', { n: layer });
  const same = layersFor(view, role);
  return role === 'fn' && same.length > 1 ? t('layer.fnMany', { n: same.indexOf(layer) + 1 }) : t(/** @type {any} */ (`layer.${role}`));
}

/** The base layer the keyboard uses now; without its word, the one people on Windows use. @param {Stored} view */
export const baseLayer = (view) => view.in_use ?? layersFor(view, 'windows')[0] ?? layersFor(view, 'base')[0] ?? 0;

/** The system a layer is for: "mac", "windows" or ''. @param {Stored} view @param {number} layer */
const systemOf = (view, layer) => /^(mac|windows)/.exec(view.layers[layer]?.role ?? '')?.[0] ?? '';

/** Whether a layer is for the system the keyboard's switch isn't at. @param {Stored} view @param {number} layer */
export function forOtherSystem(view, layer) {
  const [here, now] = [systemOf(view, layer), systemOf(view, view.in_use ?? -1)];
  return !!here && !!now && here !== now;
}

/** The layers in the order they matter: the one in use, those for the same system, the rest, empty ones last. @param {Stored} view */
export function layerOrder(view) {
  const base = baseLayer(view);
  const rank = (/** @type {number} */ l) => (l === base ? 0 : view.layers[l].role === 'empty' ? 3 : systemOf(view, l) && systemOf(view, l) === systemOf(view, base) ? 1 : 2);
  return view.layers.map((_, l) => l).sort((a, b) => rank(a) - rank(b) || a - b);
}

/** The layer that counts where a layer says "as on the one below"; null for a base layer. @param {Stored} view @param {number} layer */
function below(view, layer) {
  const role = view.layers[layer]?.role;
  if (role === 'mac_fn') return layersFor(view, 'mac')[0] ?? null;
  if (role === 'windows_fn') return layersFor(view, 'windows')[0] ?? null;
  if (role === 'mac' || role === 'windows' || role === 'base') return null;
  const base = baseLayer(view);
  return base === layer ? null : base;
}

/** The number at a spot. @param {Stored} view @param {Spot} at @returns {number} */
export const numberAt = (view, at) => ('cell' in at ? view.map[at.cell]?.[at.layer] : view.turns[at.knob]?.[at.layer]?.[at.turn === 'left' ? 0 : 1]) ?? 0;

/** The same spot on another layer. @param {Spot} at @param {number} layer @returns {Spot} */
const onLayer = (at, layer) => ({ ...at, layer });

/** Whether two spots are the same. @param {Spot} a @param {Spot} b */
export const sameSpot = (a, b) => a.layer === b.layer && ('cell' in a ? 'cell' in b && a.cell === b.cell : 'knob' in b && a.knob === b.knob && a.turn === b.turn);

/**
 * What a number does at a spot: `text` in words, `label` and `icon` on the key; `faint`
 * when that is what another layer says, or nothing.
 * @param {Stored} view @param {number} n @param {Spot} at @param {Keys} keys  Of `GET /api/keyboards`.
 * @returns {{ text: string, label: string, icon?: string, faint?: boolean }}
 */
export function doing(view, n, at, keys) {
  const does = view.numbers[n] ?? { is: 'unknown' };
  switch (does.is) {
    case 'nothing': return { text: t('nothing'), label: '', faint: true };
    case 'below': {
      const layer = below(view, at.layer);
      if (layer === null) return { text: t('belowNone'), label: '', faint: true };
      const there = onLayer(at, layer);
      const what = doing(view, numberAt(view, there), there, keys);
      return { ...what, text: t('below', { layer: layerName(view, layer), what: what.text }), faint: true };
    }
    case 'key': {
      const { name, ...on } = plain(does.code, keys);
      if (!does.with?.length) return { ...on, text: name };
      const text = `${plus(does.with)}+${on.label || name}`;
      return { text, label: text };
    }
    case 'tap_with': {
      const { name, label } = plain(does.code, keys);
      return { text: t('tapWith', { key: name, keys: plus(does.with) }), label: `${label || name}/${plus(does.with)}` };
    }
    case 'tap_layer': {
      const { name, label } = plain(does.code, keys);
      return { text: t('tapWith', { key: name, keys: layerName(view, does.layer) }), label: `${label || name}/Fn` };
    }
    case 'next_with': return { text: t('nextWith', { keys: plus(does.with) }), label: plus(does.with) };
    case 'layer': {
      const layer = layerName(view, does.layer);
      const text = does.how === 'held' && does.with?.length ? t('how.heldWith', { layer, keys: plus(does.with) }) : t(/** @type {any} */ (`how.${does.how}`), { layer });
      return { text, label: /fn$/.test(view.layers[does.layer]?.role ?? '') ? 'Fn' : `L${does.layer}` };
    }
    case 'fn_pair': return { text: t('fnPair', { n: does.layer }), label: `Fn ${does.layer}` };
    case 'macro': return { text: t('macro', { n: does.n + 1 }), label: `M${does.n + 1}` };
    case 'named': return { text: named(does.name), ...namedFace(does.name) };
    default: return { text: t('unknown', { number: n.toString(16).toUpperCase().padStart(4, '0') }), label: '?' };
  }
}

/** The first number a spot had, before Candela changed it; what it has now if it didn't. @param {Stored} view @param {Spot} at */
const firstNumber = (view, at) => view.changed.find((c) => sameSpot(c.at, at))?.first ?? numberAt(view, at);

/**
 * What a key is called: what it did at first on the base layer in use, which is what is
 * printed on it.
 * @param {Stored} view @param {string} cell @param {Keys} keys
 */
export function keyName(view, cell, keys) {
  const knob = view.board.knobs.findIndex((k) => k.cell === cell);
  if (knob >= 0) return knobName(view, knob);
  const base = view.layers[baseLayer(view)] ? baseLayer(view) : 0;
  const windows = layersFor(view, 'windows')[0] ?? base;
  const at = { layer: windows, cell };
  const { text, label } = doing(view, firstNumber(view, at), at, keys);
  return label === 'Fn' ? label : text;
}

/** What a knob is called. @param {Stored} view @param {number} knob */
const knobName = (view, knob) => (view.board.knobs.length > 1 ? t('knobMany', { n: knob + 1 }) : t('knob'));

/** What a spot is called: a key, or "Knob turned left". @param {Stored} view @param {Spot} at @param {Keys} keys */
export function spotName(view, at, keys) {
  if ('turn' in at) {
    const knob = knobName(view, at.knob);
    return at.turn === 'left' ? t('knobLeft', { knob }) : t('knobRight', { knob });
  }
  const name = keyName(view, at.cell, keys);
  return view.board.knobs.some((k) => k.cell === at.cell) ? t('knobPressed', { knob: name }) : name;
}

/** Every spot of a key or knob of the drawing on a layer: a key's one; a knob's press and both turns. @param {Stored} view @param {string} id @param {number} layer @returns {Spot[]} */
export function spotsOf(view, id, layer) {
  const knob = view.board.knobs.findIndex((k, i) => knobId(k, i) === id);
  if (knob < 0) return [{ layer, cell: id }];
  const cell = view.board.knobs[knob].cell;
  const turned = view.turns[knob] ? /** @type {const} */ (['left', 'right']).map((turn) => ({ layer, knob, turn })) : [];
  return [...turned, ...(cell ? [{ layer, cell }] : [])];
}

/** A knob's id in the drawing. @param {{ cell?: string }} knob @param {number} i */
const knobId = (knob, i) => knob.cell ?? `knob:${i}`;

/**
 * The keyboard drawn with what its keys do on a layer.
 * @param {Stored} view @param {number} layer @param {Keys} keys
 * @returns {import('./board.js').Board & { keys: (BoardKey & { faint?: boolean })[] }}
 */
export function drawnLayer(view, layer, keys) {
  const face = (/** @type {string} */ id) => {
    // A knob shows what turning it does, the last way: right.
    const spots = spotsOf(view, id, layer);
    const at = spots.find((s) => 'turn' in s && s.turn === 'right') ?? spots[0];
    const { label, icon, faint } = at ? doing(view, numberAt(view, at), at, keys) : { label: '', icon: undefined, faint: true };
    return { label, ...(icon ? { icon } : {}), ...(faint ? { faint } : {}) };
  };
  const drawn = [
    ...view.board.keys.map(({ cell, ...place }) => ({ ...place, id: cell, code: '', name: keyName(view, cell, keys), ...face(cell) })),
    ...view.board.knobs.map(({ cell, ...place }, i) => {
      const id = knobId({ cell }, i);
      return { ...place, id, code: '', name: knobName(view, i), round: true, ...face(id) };
    }),
  ];
  return framed(drawn);
}

/** The changes that have two keys change places on a layer. @param {Stored} view @param {number} layer @param {string} a @param {string} b @returns {Change[]} */
export function swapped(view, layer, a, b) {
  const [one, other] = [a, b].map((cell) => ({ layer, cell }));
  const [first, second] = [numberAt(view, one), numberAt(view, other)];
  return first === second ? [] : [{ at: one, was: first, to: second }, { at: other, was: second, to: first }];
}

/** The number a plain key has. @param {Stored} view @param {string} code @returns {number | null} */
export function plainNumber(view, code) {
  const found = Object.entries(view.numbers).find(([, does]) => does.is === 'key' && does.code === code && !does.with?.length);
  return found ? Number(found[0]) : null;
}

/** Keys no keyboard has and no program uses by itself: a key that types one is a hotkey of its own. */
export const SPARE = Array.from({ length: 12 }, (_, i) => `F${13 + i}`);

/**
 * The spare key that a spot sends, as a hotkey is written ("Ctrl+F13"); '' when it sends
 * anything else. @param {Stored} view @param {Spot} at
 */
export const spareAt = (view, at) => spareOf(view.numbers[numberAt(view, at)]);

/** @param {Does | undefined} does */
const spareOf = (does) => (does?.is === 'key' && SPARE.includes(does.code) ? [...MODIFIER_NAMES.filter((m) => does.with?.includes(m)), does.code].join('+') : '');

/** The spare keys that some key or knob sends, on any layer. @param {Stored} view */
export const sparesSent = (view) => [...new Set([...Object.values(view.map), ...view.turns.flat()].flat())].map((n) => spareOf(view.numbers[n])).filter(Boolean);

/** The cell that sends a plain key on a layer; '' when none does. @param {Stored} view @param {number} layer @param {string} code */
export function cellOf(view, layer, code) {
  const n = plainNumber(view, code);
  return Object.keys(view.map).find((cell) => view.map[cell][layer] === n) ?? '';
}

/** The changes that undo `changes`. @param {Stored} view  The keys as they were before. @param {Stored} after @param {Spot[]} spots @returns {Change[]} */
export const undone = (view, after, spots) => spots.map((at) => ({ at, was: numberAt(after, at), to: numberAt(view, at) })).filter((c) => c.was !== c.to);

/** What there is to choose from, for a list: numbers in words, in groups. @param {Stored} view @param {Spot} at @param {Keys} keys */
export function choices(view, at, keys) {
  return view.offered.flatMap(({ group, numbers }) => numbers.map((n) => ({
    value: String(n), group: t(/** @type {any} */ (`group.${group}`)),
    label: view.numbers[n]?.is === 'below' ? t('belowOption') : doing(view, n, at, keys).text,
  })));
}
