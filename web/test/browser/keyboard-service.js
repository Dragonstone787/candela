// A pretend service for the tests of the Keybinds page and of what leads to it: a PC with
// a German keyboard and a mouse, whose hotkeys are kept, checked and refused as the service does
// (crates/candela-daemon/src/hotkeys.rs; docs/develop/api/quick-control.md, "Hotkeys"), in short,
// and made-up games whose keys were read (`GET /api/games/keys`).

import { reply } from './harness.js';

/** The key at each place with the German layout, as hotkeys name it (`GET /api/keyboards`). @type {Record<string, { key: string, sign?: string }>} */
export const KEYS = {
  ...Object.fromEntries([...'ABCDEFGHIJKLMNOPQRSTUVWX'].map((c) => [`Key${c}`, { key: c }])),
  KeyY: { key: 'Z' },
  KeyZ: { key: 'Y' },
  ...Object.fromEntries([...'0123456789'].flatMap((d) => [[`Digit${d}`, { key: d }], [`Numpad${d}`, { key: `Numpad${d}` }]])),
  ...Object.fromEntries(Array.from({ length: 24 }, (_, i) => [`F${i + 1}`, { key: `F${i + 1}` }])),
  ...Object.fromEntries(['Up', 'Down', 'Left', 'Right'].map((d) => [`Arrow${d}`, { key: d }])),
  ...Object.fromEntries(['Space', 'Tab', 'Enter', 'Backspace', 'PageUp', 'PageDown', 'End', 'Home', 'Insert', 'Delete', 'PrintScreen', 'Pause', 'ScrollLock'].map((k) => [k, { key: k }])),
  Semicolon: { key: 'Oem3', sign: 'Ö' }, Quote: { key: 'Oem7', sign: 'Ä' }, BracketLeft: { key: 'Oem1', sign: 'Ü' }, BracketRight: { key: 'Plus', sign: '+' },
  Minus: { key: 'Oem4', sign: 'ß' }, Equal: { key: 'Oem6', sign: '´' }, Backquote: { key: 'Oem5', sign: '^' }, Backslash: { key: 'Oem2', sign: '#' },
  IntlBackslash: { key: 'Oem102', sign: '<' }, Comma: { key: 'Comma', sign: ',' }, Period: { key: 'Period', sign: '.' }, Slash: { key: 'Minus', sign: '-' },
  ContextMenu: { key: 'Menu' }, NumpadAdd: { key: 'NumpadPlus' }, NumpadSubtract: { key: 'NumpadMinus' }, NumpadMultiply: { key: 'NumpadMultiply' },
  NumpadDivide: { key: 'NumpadDivide' }, NumpadDecimal: { key: 'NumpadDecimal' },
  AudioVolumeMute: { key: 'VolumeMute' }, AudioVolumeUp: { key: 'VolumeUp' }, AudioVolumeDown: { key: 'VolumeDown' },
  MediaTrackNext: { key: 'MediaNext' }, MediaTrackPrevious: { key: 'MediaPrevious' }, MediaPlayPause: { key: 'MediaPlay' }, MediaStop: { key: 'MediaStop' },
};
/** What AltGr types on it. @type {Record<string, string>} */
const ALTGR = { Q: '@', E: '€', M: 'µ', 2: '²', 3: '³', 7: '{', 8: '[', 9: ']', 0: '}', Oem4: '\\', Plus: '~', Oem102: '|' };
/** Keys that type, so that they need Ctrl, Alt or Win. */
const TYPES = /^([A-Z0-9]|Oem\d+|Plus|Minus|Comma|Period|Space|Numpad.+)$/;
const signOf = (/** @type {string} */ key) => Object.values(KEYS).find((k) => k.key === key.split('+').pop())?.sign ?? null;

/** What there is to do (`GET /api/quick/actions`), as the service lists it. */
export const ACTIONS = [
  { id: 'lighting_toggle', group: 'lighting', name: 'Lighting on/off', repeats: false, key_only: false, needs: [] },
  { id: 'brightness_up', group: 'lighting', name: 'Brightness up', repeats: true, key_only: false, needs: [] },
  { id: 'brightness', group: 'lighting', name: 'Brightness', repeats: false, key_only: false, needs: ['value'], number: { field: 'value', min: 0, max: 1, step: 0.05 } },
  { id: 'look', group: 'lighting', name: 'Look', repeats: false, key_only: false, needs: ['name'], choices: [] },
  { id: 'profile', group: 'profiles', name: 'Profile', repeats: false, key_only: false, needs: ['name'], choices: ['Default', 'Gaming', 'Night'].map((name) => ({ set: { name }, label: name })) },
  { id: 'profile_next', group: 'profiles', name: 'Next profile', repeats: false, key_only: false, needs: [] },
  { id: 'cooling', group: 'cooling', name: 'Cooling', repeats: false, key_only: false, needs: ['preset'],
    choices: [['quiet', 'Quiet'], ['balanced', 'Balanced'], ['performance', 'Performance']].map(([preset, label]) => ({ set: { preset }, label })) },
  { id: 'cooling_cycle', group: 'cooling', name: 'Next cooling profile', repeats: false, key_only: false, needs: [] },
  { id: 'gpu_stock', group: 'graphics', name: 'GPU to stock', repeats: false, key_only: false, needs: [] },
  { id: 'volume', group: 'sound', name: 'Volume', repeats: false, key_only: false, needs: ['value'], number: { field: 'value', min: 0, max: 1, step: 0.05 } },
  { id: 'mute', group: 'sound', name: 'Sound', repeats: false, key_only: false, needs: ['on'],
    choices: [{ set: { on: false }, label: 'On' }, { set: { on: true }, label: 'Off' }] },
  { id: 'volume_up', group: 'sound', name: 'Volume up', repeats: true, key_only: false, needs: [] },
  { id: 'volume_down', group: 'sound', name: 'Volume down', repeats: true, key_only: false, needs: [] },
  { id: 'volume_mute', group: 'sound', name: 'Sound on/off', repeats: false, key_only: false, needs: [] },
  { id: 'media_play_pause', group: 'sound', name: 'Play/Pause', repeats: false, key_only: false, needs: [] },
  { id: 'media_next', group: 'sound', name: 'Next track', repeats: false, key_only: false, needs: [] },
  { id: 'media_previous', group: 'sound', name: 'Previous track', repeats: false, key_only: false, needs: [] },
  { id: 'microphone_toggle', group: 'sound', name: 'Microphone on/off', repeats: false, key_only: false, needs: [] },
  { id: 'microphone_talk', group: 'sound', name: 'Hold to talk', repeats: false, key_only: true, needs: [] },
  { id: 'mixer_mute', group: 'sound', name: 'Mute', repeats: false, key_only: false, needs: ['channel', 'mix'],
    choices: ['both', 'stream', 'monitor'].map((mix) => ({ set: { channel: 'spotify', mix }, label: 'Spotify' })) },
  { id: 'display_toggle', group: 'pc', name: 'On-screen display on/off', repeats: false, key_only: false, needs: [] },
  { id: 'key_press', group: 'keys', name: 'Press a key', repeats: false, key_only: true, needs: ['keys'] },
];

/** The keyboards connected (`GET /api/keyboards`): one whose lights tell its size, one whose don't. */
export const KEYBOARDS = [
  { id: 'hid:k70', name: 'Corsair K70 MAX', size: '100', iso: true, has_fn: true, extras: ['G1', 'G2', 'G3'].map((name) => ({ name, side: 'left' })) },
  { id: 'hid:other', name: 'Another keyboard' },
];

/** One that tells of keys itself, with a knob; its shape its lights don't tell. */
export const K100 = {
  id: 'hid:k100', name: 'Corsair K100 RGB', size: '100', has_fn: true, extras: [
    ...[1, 2, 3, 4, 5, 6].map((n) => ({ name: `G${n}`, side: 'left', key: `G${n}` })),
    { name: 'Profile', side: 'top_right', key: 'Profile' }, { name: 'WinLock', side: 'top_right', key: 'WinLock' },
    { name: 'Dial', side: 'top_right', key: 'DialPress', turns: ['DialLeft', 'DialRight'] },
    { name: 'KeyboardPlay', side: 'top_right', code: 'MediaPlayPause', key: 'KeyboardPlay' },
    { name: 'KeyboardMute', side: 'top_right', code: 'AudioVolumeMute', key: 'KeyboardMute' },
  ],
};
/** The mice Candela knows (`GET /api/keyboards`, `mice`): one with settings of its own on its page. */
export const MICE = [{ id: 'hid:harpe-receiver', itself: 'hid:harpe', name: 'ROG Harpe II Ace', connected: true, settings: true }];
/** A second one, away; Candela has nothing to set on it. */
export const OTHER_MOUSE = { id: 'hid:m75', itself: 'hid:m75', name: 'Corsair M75', connected: false, settings: false };
const hat = (/** @type {number} */ n) => ['Up', 'Right', 'Down', 'Left'].map((way) => `Hat${n}${way}`);
const buttons = (/** @type {number} */ n) => Array.from({ length: n }, (_, i) => `Button${i + 1}`);
/** A stick with 31 buttons and two hats, and a Stream Deck + Candela shows something on (`GET /api/keyboards`, `controllers`). */
export const STICK = { id: '3344-0194-1a2b3c4d', name: 'VPC Stick MT-50CM2', kind: 'stick', keys: [...buttons(31), ...hat(1), ...hat(2)] };
export const DECK = { id: '0fd9-0084-0a0b0c0d', name: 'Stream Deck +', kind: 'deck', columns: 4,
  keys: [...buttons(8), ...[1, 2, 3, 4].flatMap((n) => ['Left', 'Press', 'Right'].map((what) => `Dial${n}${what}`))] };
/** A numbered button with its device. */
const NUMBERED = /^((?:Button|Hat|Dial)\d+\w*)@([\da-f-]+)$/;
/** The three buttons of a mouse that can be hotkeys, by every name the service reads. */
const MOUSE = /^(Mouse(Middle|Back|Forward|[345]))$/;

/** A hotkey's mouse button as a game's binding names it. @type {Record<string, string>} */
const BUTTONS = { MouseMiddle: 'middle', MouseBack: 'back', MouseForward: 'forward', Mouse3: 'middle', Mouse4: 'back', Mouse5: 'forward' };
/** The places of the modifiers, as hotkeys name what is held. @type {Record<string, string>} */
const HELD = { ControlLeft: 'Ctrl', ControlRight: 'Ctrl', ShiftLeft: 'Shift', ShiftRight: 'Shift', AltLeft: 'Alt', AltRight: 'Alt', MetaLeft: 'Win', MetaRight: 'Win' };

/** The keys only a keyboard itself tells of. */
const OWN = /^([GM]\d+|MacroRecord|Profile|Brightness|WinLock|GameMode|StreamDeck|Copilot|Logo|Dial.+|Keyboard.+)$/;

/** A part of a binding: a key by its place, else a mouse button (`m:back`) or words (`o:…`). @param {string} p */
const part = (p) => (p.startsWith('m:') ? { mouse: p.slice(2) } : p.startsWith('o:') ? { other: p.slice(2) } : { key: p });
/**
 * A made-up game's actions: `[id, name, group, bindings, changed]`, each binding its parts
 * held together, "+" between them ("ControlLeft+KeyN", "ShiftLeft+m:wheel_up").
 * @param {[string, string, string | null, string[], boolean?][]} rows
 */
export const actionsOf = (rows) => rows.map(([id, name, group, bindings, changed = false]) => ({ id, name, group, changed, bindings: bindings.map((b) => b.split('+').map(part)) }));

/**
 * Made-up games, as `GET /api/games/keys/{id}` answers (bindings written by hand, nothing
 * of a real game's file): Elite Dangerous complete, with three groups and a few keys the
 * player changed; Star Citizen with the player's changes only, from its LIVE install; War
 * Thunder found but not understood; Factorio without its file; Minecraft not on this PC.
 */
export const GAMES = {
  elite: {
    id: 'elite', name: 'Elite Dangerous', state: 'read', experimental: true, complete: true, holds: 'all', preset: null, layout: 'de-DE',
    groups: [{ id: 'ship', name: 'Ship' }, { id: 'srv', name: 'SRV' }, { id: 'foot', name: 'On foot' }],
    actions: actionsOf([
      ['ThrottleUp', 'Throttle up', 'ship', ['KeyW']], ['ThrottleDown', 'Throttle down', 'ship', ['KeyS']],
      ['YawLeft', 'Yaw left', 'ship', ['KeyA']], ['YawRight', 'Yaw right', 'ship', ['KeyD']],
      ['LandingGear', 'Landing gear', 'ship', ['KeyY']], ['FlightAssist', 'Flight assist', 'ship', ['KeyZ']],
      ['Supercruise', 'Supercruise', 'ship', ['KeyJ'], true], ['Hardpoints', 'Hardpoints', 'ship', ['KeyU']],
      ['NightVision', 'Night vision', 'ship', ['ControlLeft+KeyN']], ['PrimaryFire', 'Primary fire', 'ship', ['m:left']],
      ['SecondaryFire', 'Secondary fire', 'ship', ['m:right', 'o:Joystick 1, button 5']], ['Boost', 'Boost', 'ship', ['Tab']],
      ['CommsPanel', 'Comms panel', 'ship', ['Digit2']], ['GalaxyMap', 'Galaxy map', 'ship', ['KeyM'], true],
      ['Drive', 'Drive forward', 'srv', ['KeyW']], ['Handbrake', 'Handbrake', 'srv', ['Space']], ['Turret', 'Turret mode', 'srv', ['KeyU']],
      ['Headlights', 'Headlights', 'srv', ['KeyL']],
      ['Sprint', 'Sprint', 'foot', ['ShiftLeft']], ['Jump', 'Jump', 'foot', ['Space']], ['Crouch', 'Crouch', 'foot', ['ControlLeft']],
      ['Interact', 'Interact', 'foot', ['KeyE']], ['Zoom', 'Zoom', 'foot', ['ShiftLeft+m:wheel_up']], ['Emote', 'Emote wheel', 'foot', [], true],
    ]),
    unknown: 0, file: { name: 'Custom.4.2.binds', changed: 1798000000 },
  },
  star_citizen: {
    id: 'star_citizen', name: 'Star Citizen', state: 'read', experimental: true, complete: false, holds: 'changes', preset: null, layout: null,
    groups: [{ id: 'spaceship', name: 'Spaceship' }, { id: 'on_foot', name: 'On foot' }],
    actions: actionsOf([
      ['v_qdrive', 'Quantum travel', 'spaceship', ['KeyB'], true], ['v_look_behind', 'Look behind', 'spaceship', ['AltLeft+KeyB'], true],
      ['v_eject', 'Eject', 'spaceship', ['KeyU+ShiftLeft'], true], ['v_mining_mode', 'Mining mode', 'spaceship', ['KeyM'], true],
      ['v_ping', 'Ping', 'spaceship', ['o:Joystick 1, button 12'], true], ['v_starmap', 'Star map', 'spaceship', [], true],
      ['ui_mobiglas', 'mobiGlas', 'on_foot', ['F1'], true],
    ]),
    unknown: 0, file: { name: 'actionmaps.xml', changed: 1798100000, from: 'LIVE' },
  },
  war_thunder: {
    id: 'war_thunder', name: 'War Thunder', state: 'cant_read', experimental: true, groups: [], actions: [],
    error: { text: 'The file ends in the middle of a binding.', line: 212 },
  },
  factorio: { id: 'factorio', name: 'Factorio', state: 'no_file', experimental: true, groups: [], actions: [] },
  minecraft: { id: 'minecraft', name: 'Minecraft', state: 'not_here', experimental: true, groups: [], actions: [] },
};

const VERBS = ['Toggle', 'Open', 'Cycle', 'Select', 'Raise', 'Lower', 'Fire', 'Focus', 'Next', 'Previous'];
const THINGS = ['shields', 'engines', 'weapons', 'scanner', 'map', 'target', 'lights', 'gear', 'cargo', 'radar', 'flaps', 'throttle'];
const GROUP_NAMES = ['Flight', 'Combat', 'Mining', 'Salvage', 'Scanning', 'Turrets', 'Vehicles', 'On foot', 'Social', 'Camera', 'Interface', 'Quantum'];
const BIG_KEYS = ['KeyQ', 'KeyW', 'KeyE', 'KeyR', 'KeyT', 'KeyA', 'KeyS', 'KeyD', 'KeyF', 'KeyG', 'KeyZ', 'KeyX', 'KeyC', 'KeyV', 'KeyB', 'Digit1', 'Digit2', 'Digit3', 'F1', 'F2', 'Numpad4'];

/**
 * A made-up game the size of a real one (Star Citizen has about 1,200 actions in dozens of
 * groups): every seventh action without a key, every fifth held with Ctrl, the one after it
 * with Shift, every ninth changed. Names such as "Toggle shields 3", so a search can narrow
 * them down.
 * @param {{ id?: string, name?: string, actions?: number, groups?: number, complete?: boolean }} [o]
 */
export function bigGame({ id = 'big', name = 'Big Game', actions = 1200, groups = 30, complete = true } = {}) {
  const all = Array.from({ length: groups }, (_, i) => ({ id: `g${i + 1}`, name: GROUP_NAMES[i] ?? `Group ${i + 1}` }));
  const rows = Array.from({ length: actions }, (_, i) => {
    const key = BIG_KEYS[i % BIG_KEYS.length];
    const binding = i % 7 === 6 ? [] : [i % 5 === 0 ? `ControlLeft+${key}` : i % 5 === 1 ? `ShiftLeft+${key}` : key];
    return /** @type {[string, string, string, string[], boolean]} */ ([`a${i}`, `${VERBS[i % 10]} ${THINGS[Math.floor(i / 10) % 12]} ${Math.floor(i / 120) + 1}`,
      all[i % groups].id, binding, i % 9 === 0]);
  });
  return {
    id, name, state: 'read', experimental: true, complete, holds: complete ? 'all' : 'changes', preset: null, layout: null, groups: all, actions: actionsOf(rows),
    unknown: 0, file: { name: 'keys.cfg', changed: 1798000000 },
  };
}

/** A game as `GET /api/games/keys` lists it. @param {any} g */
export function listed(g) {
  const read = g.state === 'read' ? {
    complete: g.complete, holds: g.holds, actions: g.actions.length, bound: g.actions.filter((/** @type {any} */ a) => a.bindings.length).length, file: g.file,
  } : {};
  return { id: g.id, name: g.name, state: g.state, experimental: g.experimental, ...read, ...(g.error ? { error: g.error } : {}) };
}

/**
 * @param {{ hotkeys?: any[], supported?: boolean, display?: string, taken?: string[], keyboards?: any[], mice?: any[], controllers?: any[], decks?: any[], actions?: any[], games?: Record<string, any>,
 *   talkMuted?: boolean, admin?: boolean | null }} [o]
 *   `hotkeys`: those there are, each with `key` and `do`; `taken`: keys another program has; `controllers`: the other devices with buttons; `decks`: the Stream Decks listed;
 *   `games`: the games whose keys can be read, by id; `talkMuted`: hold to talk keeps the microphone muted while its key isn't connected;
 *   `admin`: whether the service has administrator rights.
 * @returns {{ api: Record<string, unknown>, press: (key: string) => void, hold: (keys: string[], last?: string) => void, state: { hotkeys: any[], note: boolean, display: string, paused: number[], taken: string[] } }}
 *   `press`: a key that only the keyboard itself tells of is pressed ("Ctrl+G1"). `hold`: those are held on the devices now, `last` was pressed last.
 */
export function keyboardService({ hotkeys = [], supported = true, display = 'Ctrl+Shift+O', taken = [], keyboards = KEYBOARDS, mice = MICE, controllers = [], decks = [], actions = ACTIONS, games = GAMES,
  talkMuted = false, admin = null } = {}) {
  let next = 1;
  /** What goes with an action, by its name. @param {any} action */
  const what = (action) => {
    if (['brightness', 'volume'].includes(action.action)) return `${Math.round(action.value * 100)} %`;
    if (action.action === 'key_press') return signOf(action.keys) ? [...action.keys.split('+').slice(0, -1), signOf(action.keys)].join('+') : action.keys;
    return actions.find((a) => a.id === action.action)?.choices?.find((/** @type {any} */ c) => Object.entries(c.set).every(([k, v]) => action[k] === v))?.label ?? action.name ?? null;
  };
  const nameOf = (/** @type {any} */ action) => [actions.find((a) => a.id === action.action)?.name ?? action.action, what(action)].filter(Boolean).join(': ');
  const altgr = (/** @type {string} */ key) => {
    const sign = key.startsWith('Ctrl+Alt+') && ALTGR[key.slice(9)];
    return sign ? [{ text: sign, language: 'de-DE' }] : [];
  };
  /**
   * What a key does in the games whose keys were read: only bindings that are exactly this
   * key with these modifiers (Ctrl+Alt+J isn't a game's plain J), three games at most.
   * @param {string} key
   */
  const inGames = (key) => {
    const held = key.split('+');
    const last = held.pop() ?? '';
    const button = BUTTONS[last];
    const place = Object.keys(KEYS).find((p) => KEYS[p].key === last);
    const same = (/** @type {any[]} */ binding) => {
      const mods = binding.filter((p) => HELD[p.key]).map((p) => HELD[p.key]);
      const rest = binding.filter((p) => !HELD[p.key]);
      return rest.length === 1 && mods.length === held.length && mods.every((m) => held.includes(m))
        && (button ? rest[0].mouse === button : !!place && rest[0].key === place);
    };
    return Object.values(games).filter((g) => g.state === 'read')
      .map((g) => ({ id: g.id, name: g.name, actions: [...new Set(g.actions.filter((/** @type {any} */ a) => a.bindings.some(same)).map((/** @type {any} */ a) => a.name))] }))
      .filter((g) => g.actions.length).slice(0, 3)
      // Six actions of a game at most, and how many it has besides.
      .map((g) => ({ ...g, actions: g.actions.slice(0, 6), ...(g.actions.length > 6 ? { more: g.actions.length - 6 } : {}) }));
  };
  /** Whether a keyboard tells of such a key now; null for any other. @param {string} key */
  const heard = (key) => {
    const bare = key.split('+').pop() ?? '';
    const [, button, on] = NUMBERED.exec(bare) ?? [];
    if (button) return controllers.some((c) => c.id === on && c.keys.includes(button));
    return OWN.test(bare) ? keyboards.some((k) => k.extras?.some((/** @type {any} */ e) => e.key === bare || e.turns?.includes(bare))) : null;
  };
  /** What the device of a numbered button is called; null for any other key. @param {string} key */
  const deviceName = (key) => controllers.find((c) => c.id === NUMBERED.exec(key.split('+').pop() ?? '')?.[2])?.name ?? null;
  const full = (/** @type {any} */ h) => ({
    id: h.id ?? `k${next++}`, key: h.key, sign: signOf(h.key), device: deviceName(h.key) ?? h.device ?? null, do: h.do, name: nameOf(h.do), what: what(h.do), on: h.on !== false,
    state: h.on === false ? 'off' : h.state ?? (state.taken.includes(h.key) ? 'taken' : heard(h.key) === false ? (h.key.includes('@') ? 'no_device' : 'no_keyboard') : 'works'), types: altgr(h.key), last: h.last ?? null,
  });
  const state = { hotkeys: /** @type {any[]} */ ([]), note: true, display, paused: /** @type {number[]} */ ([]), taken, talkMuted };
  state.hotkeys = hotkeys.map(full);
  const view = () => ({
    supported, note: state.note, talk_muted: state.talkMuted, admin, hotkeys: state.hotkeys, display: { key: state.display, sign: signOf(state.display), on: true, state: state.display ? 'works' : null },
  });
  const holder = (/** @type {string} */ key, /** @type {string | undefined} */ except) => (except !== 'osd' && state.display === key
    ? { id: 'osd', do: { action: 'display_toggle' }, name: 'On-screen display on/off', what: null }
    : state.hotkeys.find((h) => h.id !== except && h.on && h.key === key) ?? null);
  /** @param {any} sent */
  const written = ({ code, key, ctrl, alt, shift, win, press }) => (code && press && /^(Escape|CapsLock|NumLock|(Shift|Control|Alt|Meta)(Left|Right))$/.test(code)
    ? [ctrl && 'Ctrl', alt && 'Alt', shift && 'Shift', win && 'Win', code].filter(Boolean).join('+') : code ? KEYS[code] && [ctrl && 'Ctrl', alt && 'Alt', shift && 'Shift', win && 'Win', KEYS[code].key].filter(Boolean).join('+') : key);
  const problemOf = (/** @type {string} */ key) => {
    const [bare, held] = [key.split('+').pop() ?? '', key.split('+').slice(0, -1)];
    if (bare === 'F12') return 'debugger';
    if (held.includes('Ctrl') && (bare === 'Pause' || bare === 'ScrollLock')) return 'break';
    if (key === 'Ctrl+Alt+Delete' || key === 'Win+L') return 'windows';
    if (TYPES.test(bare) && !held.some((m) => m !== 'Shift')) return 'types';
    return !held.length && !OWN.test(bare) && !NUMBERED.test(bare) && !MOUSE.test(bare) && !/^(F(1[3-9]|2[0-4])|Pause|ScrollLock|Volume.*|Media.*)$/.test(bare) ? 'alone' : null;
  };
  /** Who waits for such a key. @type {((key: string) => void)[]} */
  const waiting = [];
  /** What is held on the devices, and who waits for that to change. */
  const shown = { count: 0, last: /** @type {string | null} */ (null), down: /** @type {string[]} */ ([]) };
  /** @type {(() => void)[]} */
  const looking = [];
  /** Puts a hotkey in, as the service does. @param {any} body @param {any} [old] */
  const put = (body, old) => {
    const key = body.key ?? old?.key;
    const other = holder(key, old?.id);
    if (other && !body.replace) return reply(409, { error: `${key} is already the key for ${other.name}` });
    if (other?.id === 'osd') state.display = '';
    else if (other) state.hotkeys = state.hotkeys.filter((h) => h !== other);
    const now = full({ id: old?.id, key, do: body.do ?? old?.do, on: body.on ?? old?.on });
    state.hotkeys = old ? state.hotkeys.map((h) => (h.id === old.id ? now : h)) : [...state.hotkeys, now];
    return view();
  };
  /** The hotkey a path names. @param {string} path */
  const at = (path) => state.hotkeys.find((h) => h.id === path.split('/').pop());
  /** @type {Record<string, unknown>} */
  const api = {
    'GET /api/hotkeys': view,
    'PATCH /api/hotkeys': (/** @type {any} */ { body }) => { state.note = body.note; return view(); },
    'POST /api/hotkeys': (/** @type {any} */ { body }) => put(body),
    'POST /api/hotkeys/pause': (/** @type {any} */ { body }) => { state.paused.push(body.seconds); return { seconds: body.seconds }; },
    'POST /api/hotkeys/check': (/** @type {any} */ { body }) => {
      const key = written(body);
      if (!key) return { key: null, problem: 'unknown' };
      // The left and right buttons are refused as the settings file refuses them.
      if (/^Mouse(Left|Right|[12])$/.test(key.split('+').pop() ?? '')) return reply(400, { error: `${key}: the left and right mouse buttons can't be hotkeys` });
      const other = holder(key, body.except);
      if (body.press) return { key, sign: signOf(key), problem: OWN.test(key.split('+').pop() ?? '') ? 'unpressable' : other ? 'own' : null };
      const on = NUMBERED.exec(key.split('+').pop() ?? '')?.[2];
      const shared = MOUSE.test(key.split('+').pop() ?? '') || (!!on && !on.startsWith('0fd9'));
      const played = inGames(key);
      // A number pad's digit whose key with Num Lock off is another hotkey's.
      const twinOf = { Numpad1: 'End', Numpad3: 'PageDown', Numpad7: 'Home', Numpad9: 'PageUp' }[key.split('+').pop() ?? ''];
      const twin = twinOf && holder([...key.split('+').slice(0, -1), twinOf].join('+'), body.except);
      return {
        ...(twin ? { num_lock: { key: [...key.split('+').slice(0, -1), twinOf].join('+'), name: twin.name } } : {}),
        key, sign: signOf(key), problem: problemOf(key), types: altgr(key), common: /^Ctrl\+(Shift\+)?[A-Z]$/.test(key), taken: !shared && state.taken.includes(key),
        used_by: other && { id: other.id, do: other.do, name: other.name, what: other.what }, heard: heard(key), device: deviceName(key), shared,
        ...(played.length ? { games: played } : {}),
      };
    },
    'POST /api/hotkeys/heard': () => new Promise((tell) => { waiting.push((key) => tell({ key })); }),
    'POST /api/hotkeys/pressed': async (/** @type {any} */ { body }) => {
      if (body.after == null || body.after === shown.count) await new Promise((tell) => { looking.push(() => tell(null)); });
      return { ...shown };
    },
    '/api/quick/actions': { actions },
    'POST /api/quick': (/** @type {any} */ { body }) => { if (body.action === 'microphone_toggle') state.talkMuted = false; return { done: 'Microphone on' }; },
    '/api/keyboards': { keys: KEYS, keyboards, mice, controllers, stream_decks: decks },
    // On this PC first, as the service lists them.
    '/api/games/keys': () => ({ games: [...Object.values(games).filter((g) => g.state !== 'not_here'), ...Object.values(games).filter((g) => g.state === 'not_here')].map(listed) }),
  };
  /** One game's keys, or 404 for an id without a description. @param {any} req */
  const game = ({ path }) => games[decodeURIComponent(path.split('/').pop())] ?? reply(404, { error: 'no such game' });
  // A hotkey's own address, whichever it is.
  const own = {
    PATCH: (/** @type {any} */ { path, body }) => (at(path) ? put(body, at(path)) : reply(404, { error: 'no hotkey' })),
    DELETE: (/** @type {any} */ { path }) => {
      if (!at(path)) return reply(404, { error: 'no hotkey' });
      state.hotkeys = state.hotkeys.filter((h) => h !== at(path));
      return view();
    },
  };
  return {
    state,
    press: (key) => { for (const tell of waiting.splice(0)) tell(key); },
    hold: (keys, last = keys.at(-1)) => {
      Object.assign(shown, { count: shown.count + 1, down: keys, last: last ?? shown.last });
      for (const tell of looking.splice(0)) tell();
    },
    api: new Proxy(api, {
      get: (t, k) => {
        if (typeof k === 'string' && /^\/api\/games\/keys\/[^/]+$/.test(k)) return game;
        const m = typeof k === 'string' ? /^(PATCH|DELETE) \/api\/hotkeys\/(k\d+)$/.exec(k) : null;
        return m ? own[/** @type {'PATCH' | 'DELETE'} */ (m[1])] : t[/** @type {string} */ (k)];
      },
    }),
  };
}
