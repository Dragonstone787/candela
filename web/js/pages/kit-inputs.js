// @ts-check
// The kit page's inputs (kit.js shows them in each theme): text, numbers, keys,
// colours, palettes and files.

import { guard, html } from '../base/lit.js';
import { MOUSE_PARTS } from '../kit/mousemap.js';
import { boardOf } from '../lib/board.js';
import { MODIFIER_NAMES, bareKey, hotkeyParts } from '../lib/hotkey.js';

/** A theme's palette, in families, as the theme editor offers it. */
const PALETTE = [
  { hex: '#17181b', name: 'Canvas', group: 'Neutrals' },
  { hex: '#2a2c31', name: 'Card', group: 'Neutrals' },
  { hex: '#8b919c', name: 'Faint text', group: 'Neutrals' },
  { hex: '#eef0f3', name: 'Text', group: 'Neutrals' },
  { hex: '#5b9bff', name: 'Accent', group: 'Blue' },
  { hex: '#2f6fd6', name: 'Link', group: 'Blue' },
  { hex: '#3ccf8e', name: 'OK', group: 'Others' },
  { hex: '#f2b14a', name: 'Warning', group: 'Others' },
  { hex: '#ef5b5b', name: 'Problem', group: 'Others' },
];
const EFFECT = ['#ff3355', '#ffaa00', '#33cc66', '#3399ff', '#9b5cff'];
/** A reaction of each kind, for <cd-reaction-swatch>. */
const REACTIONS = [
  { type: 'flash', color: '#ffe18c', duration_ms: 700 },
  { type: 'ripple', color: '#ffbe00', duration_ms: 1600, width: 0.15 },
  { type: 'pulse', color: '#ff0000', count: 3, period_ms: 800 },
  { type: 'strobe', color: '#ffbe00', duration_ms: 1000, hz: 3 },
  { type: 'sweep', color: '#00ff50', duration_ms: 2000, angle: 0 },
  { type: 'sweep', color: '#ff0000', duration_ms: 2000, angle: 180 },
  { type: 'solid', color: '#ffb000', duration_ms: 1000, fade_ms: 150 },
];
/** What the service would say of a key: here a US keyboard, whose P with Ctrl and Alt is the next profile's. @type {typeof import('../lib/hotkey.js').hotkeyService} */
const KEY_SERVICE = {
  check: async ({ press, ...pressed }) => {
    const place = 'code' in pressed ? pressed.code : bareKey(pressed.key);
    const held = 'code' in pressed ? MODIFIER_NAMES.filter((m) => /** @type {any} */ (pressed)[m.toLowerCase()]) : hotkeyParts(pressed.key).slice(0, -1);
    const name = place.replace(/^(Key|Digit|Arrow)/, '');
    const key = [...held, name].join('+');
    const other = key === 'Ctrl+Alt+P' && { id: 'k1', do: { action: 'profile_next' }, name: 'Next profile', what: null };
    const typing = name.length === 1 || name === 'Space';
    const problem = press ? null : !typing && !/^F\d+$|^(Left|Right|Up|Down|Pause)$/.test(name) ? 'unknown' : typing && !held.some((m) => m !== 'Shift') ? 'types' : held.length || /^F1[3-9]$/.test(name) ? null : 'alone';
    return { key, sign: null, problem, used_by: other || null, types: [], common: false, taken: false };
  },
  pause: async () => {},
  heard: async () => ({ key: null }),
  pressed: async () => ({ count: 0, last: null, down: [] }),
};
/** A US keyboard with Y and Z changed over, as the service describes a layout's keys. */
const KEYS = [
  ['Backquote', '`~'], ['Digit1', '1!'], ['Digit2', '2@'], ['Digit3', '3#'], ['Digit4', '4$'], ['Digit5', '5%'], ['Digit6', '6^'], ['Digit7', '7&'],
  ['Digit8', '8*'], ['Digit9', '9('], ['Digit0', '0)'], ['Minus', '-_'], ['Equal', '=+'], ['KeyQ', 'qQ'], ['KeyW', 'wW'], ['KeyE', 'eE€'], ['KeyR', 'rR'],
  ['KeyT', 'tT'], ['KeyY', 'zZ', 'KeyZ'], ['KeyU', 'uU'], ['KeyI', 'iI'], ['KeyO', 'oO'], ['KeyP', 'pP'], ['BracketLeft', '[{'], ['BracketRight', ']}'],
  ['KeyA', 'aA'], ['KeyS', 'sS'], ['KeyD', 'dD'], ['KeyF', 'fF'], ['KeyG', 'gG'], ['KeyH', 'hH'], ['KeyJ', 'jJ'], ['KeyK', 'kK'], ['KeyL', 'lL'],
  ['Semicolon', ';:'], ['Quote', '\'"'], ['Backslash', '\\|'], ['IntlBackslash', '\\|'], ['KeyZ', 'yY', 'KeyY'], ['KeyX', 'xX'], ['KeyC', 'cC'],
  ['KeyV', 'vV'], ['KeyB', 'bB'], ['KeyN', 'nN'], ['KeyM', 'mM'], ['Comma', ',<'], ['Period', '.>'], ['Slash', '/?'],
].map(([code, on, from]) => {
  const [plain, shift, altgr] = [...on].map((text) => ({ text, accent: code === 'Backquote' }));
  return { code, changed: !!from, plain, shift, altgr: altgr ?? null, shift_altgr: null };
});
/** A keyboard without a number pad, with macro keys and a knob, and what some keys do. */
const BOARD = boardOf(
  { size: '80', iso: false, extras: [...['G1', 'G2', 'G3'].map((name) => /** @type {const} */ ({ name, side: 'left' })), { name: 'Knob', side: 'top_right' }] },
  Object.fromEntries([
    ...KEYS.map(({ code, plain }) => [code, { key: code.startsWith('Key') ? code.slice(3) : plain.text }]),
    ...'Insert Home PageUp Delete End PageDown PrintScreen ScrollLock Pause'.split(' ').map((key) => [key, { key }]),
    ...['Up', 'Down', 'Left', 'Right'].map((key) => [`Arrow${key}`, { key }]),
  ]),
);
const MARKS = {
  KeyL: { icon: 'lighting', text: 'Ctrl+Alt+L: Lighting on or off' },
  KeyG: { count: 2, text: 'Ctrl+Alt+G: Profile: Gaming\nAlt+Shift+G: Graphics cards to stock', items: [{ label: 'Profile: Gaming', icon: 'profiles', detail: 'Ctrl+Alt+G' }] },
  KeyZ: { tone: /** @type {const} */ ('changed'), label: 'Y', text: 'Types Y' },
  KeyX: { tone: /** @type {const} */ ('faint'), text: 'As on the layer below' },
  'extra:G1': { tone: /** @type {const} */ ('warn'), icon: 'mic', text: 'Another program has this key' },
};
/** What a game's file says the mouse does: every part, in three groups' colours; the back button also has one of Candela's hotkeys. @type {Record<string, import('../kit/mousemap.js').MouseMark>} */
const GAME_MOUSE = {
  MouseLeft: { color: 1, icon: 'target', text: 'Fire' },
  MouseRight: { color: 1, icon: 'zoomin', text: 'Aim down sights' },
  MouseMiddle: { color: 2, icon: 'pin', text: 'Ping' },
  WheelUp: { color: 3, icon: 'up', text: 'Next weapon' },
  WheelDown: { color: 3, icon: 'down', text: 'Previous weapon' },
  MouseForward: { color: 2, count: 2, text: 'Push to talk\nMark the map' },
  MouseBack: { color: 2, icon: 'mic', corner: true, text: 'Team voice\nCandela: Back button, Next profile' },
};
/** And what hotkeys a mouse has on the Keybinds page's Hotkeys tab. */
const HOTKEY_MOUSE = { MouseBack: { icon: 'profiles', text: 'Back button: Next profile' } };

/** A key test's looks: down now, and pressed before. */
const TESTED = {
  KeyW: { tone: /** @type {const} */ ('down') }, ShiftLeft: { tone: /** @type {const} */ ('down') },
  ...Object.fromEntries(['KeyA', 'KeyS', 'KeyD', 'Space', 'Escape'].map((id) => [id, { tone: /** @type {const} */ ('was'), icon: 'check' }])),
};
const THEME_HELP = 'From VS Code, the Marketplace or Open VSX. Only the colours are used; nothing in the file is run.';

export function inputCards() {
  // The page updates each second (its pretend readings), and Lit sets a list again
  // at each update: guard() gives the palette to edit its colours once, so what is
  // done to it stays.
  const file = new File(['{ "name": "Nord", "colors": {} }'], 'nord-color-theme.json', { type: 'application/json' });
  return html`<cd-card heading="Text">
      <cd-input label="Name" value="Coolant" help="Shown in lists and alerts."></cd-input>
      <cd-input type="search" label="Find a sensor" hide-label placeholder="Filter sensors" value="cpu"></cd-input>
      <cd-input label="Address" icon="link" clearable size="m" placeholder="192.168.1.20" value="192.168.1.20"></cd-input>
      <cd-input type="password" label="Token" autocomplete="new-password" value="kit-sample-token" help="Saved; type a new one to replace it."></cd-input>
      <cd-input label="Server" private icon="link" size="m" value="192.168.1.20" help="Blurred until a click in it or typing."></cd-input>
      <cd-input label="Folder" private="parts" value="C:\\Users\\joe\\Documents" help="Blurred only when something in it is private."></cd-input>
      <cd-input label="Private and disabled" private disabled value="192.168.1.20"></cd-input>
      <cd-input label="Program" required placeholder="game.exe" error="A program is needed."></cd-input>
      <cd-input label="Read only" readonly value="/usr/share/candela"></cd-input>
      <cd-input label="Disabled" disabled icon="link" value="192.168.1.20"></cd-input>
    </cd-card>
    <cd-card heading="Numbers">
      <cd-number label="Limit" unit="°C" min="0" max="120" value="40" help="The alert shows above it."></cd-number>
      <cd-number label="Fan speed" unit="%" min="20" max="100" step="5" value="100"></cd-number>
      <cd-number label="Brightness" unit="%" min="0" max="100" value="135" help="Set by an older version: out of range until it is changed."></cd-number>
      <cd-number label="Delay" unit="s" min="0" max="10" step="0.1" value="1.5"></cd-number>
      <cd-number label="Offset" unit="°C" min="-20" max="20" step="0.5" value="-2.5" size="m"></cd-number>
      <cd-number label="Pump speed" unit="rpm" min="500" max="3600" step="100" nullable placeholder="Auto"></cd-number>
      <cd-number label="Fans stop below" unit="%" min="0" max="100" value="10" error="These fans don’t start again below 20 %."></cd-number>
      <cd-number label="Read only" readonly unit="rpm" value="1200"></cd-number>
      <cd-number label="Disabled" disabled unit="W" value="250"></cd-number>
    </cd-card>
    <cd-card heading="Keys">
      <cd-hotkey label="Show and hide" value="Ctrl+Shift+O" help="From any program, the game included." .service=${KEY_SERVICE}></cd-hotkey>
      <cd-hotkey label="Lighting on and off" .service=${KEY_SERVICE}></cd-hotkey>
      <cd-hotkey label="Brightness up" value="Ctrl+Alt+Oem3" sign="Ö" modifiers takeover .service=${KEY_SERVICE}></cd-hotkey>
      <cd-hotkey label="Next profile" value="Ctrl+Alt+Right" error="Another program has this key; Candela can’t use it." .service=${KEY_SERVICE}></cd-hotkey>
      <cd-hotkey label="Overlay key" required value="Shift+F12" .service=${KEY_SERVICE}></cd-hotkey>
      <cd-hotkey label="Disabled" disabled value="Ctrl+Shift+L"></cd-hotkey>
      <p>Shown only: <cd-keys value="Ctrl+Alt+Oem3" sign="Ö"></cd-keys></p>
    </cd-card>
    <cd-card heading="What each key does">
      <cd-keymap label="Your keyboard" .board=${BOARD} .marks=${MARKS} picked="KeyA"></cd-keymap>
      <cd-keymap label="Only to look at" disabled .board=${BOARD} .marks=${MARKS}></cd-keymap>
      <p>A key test’s, only shown: down now, and pressed before</p>
      <cd-keymap shows .board=${BOARD} .marks=${TESTED}></cd-keymap>
    </cd-card>
    <cd-card heading="What each mouse button does">
      <cd-toolbar>
        <cd-mousemap label="A game's mouse" .marks=${GAME_MOUSE} .pickable=${MOUSE_PARTS} picked="MouseRight"></cd-mousemap>
        <cd-mousemap label="Hotkeys" .marks=${HOTKEY_MOUSE}></cd-mousemap>
        <cd-mousemap label="Only to look at" disabled .marks=${HOTKEY_MOUSE}></cd-mousemap>
      </cd-toolbar>
    </cd-card>
    <cd-card heading="A keyboard">
      <cd-keyboard label="European keys" .keys=${KEYS}></cd-keyboard>
      <cd-keyboard label="American keys" shape="ansi" disabled .keys=${KEYS}></cd-keyboard>
    </cd-card>
    <cd-card heading="Colours">
      <cd-colour label="Accent" value="#3b82f6" original="#5b9bff" .palette=${PALETTE} contrast-with="--surface-1" contrast-need="3" contrast-label="on cards"></cd-colour>
      <cd-colour label="Faint text" value="#a3a9b3" contrast-with="#ffffff" contrast-label="on white" help="Too faint on white: the control says so, and nothing is refused."></cd-colour>
      <cd-colour label="Glow" alpha value="#ff335580"></cd-colour>
      <cd-colour label="Not set yet"></cd-colour>
      <cd-toolbar>
        <cd-colour compact hide-label label="Key colour" value="#3ccf8e"></cd-colour>
        <cd-colour compact hide-label label="Key colour, disabled" disabled value="#f2b14a"></cd-colour>
      </cd-toolbar>
      <cd-colour label="Disabled" disabled value="#8b919c"></cd-colour>
    </cd-card>
    <cd-card heading="A colour picker in the page">
      <cd-colour-picker label="Button colour" value="#2f6fd6" .palette=${PALETTE} contrast-with="#ffffff" contrast-as="background" contrast-label="with white text"></cd-colour-picker>
    </cd-card>
    <cd-card heading="Palettes">
      <cd-swatches label="Effect colours" .colours=${guard([], () => EFFECT)} min="1" max="8"></cd-swatches>
      <cd-swatches mode="pick" label="Theme palette" .colours=${PALETTE} value="#5b9bff"></cd-swatches>
      <cd-swatches label="Read only" readonly .colours=${EFFECT.slice(0, 3)}></cd-swatches>
      <cd-swatches label="Disabled" disabled .colours=${EFFECT.slice(2)}></cd-swatches>
    </cd-card>
    <cd-card heading="Reaction looks">
      <cd-toolbar>
        ${REACTIONS.map((e) => html`<cd-reaction-swatch .effect=${e}></cd-reaction-swatch>`)}
        <cd-reaction-swatch .effect=${REACTIONS[1]} off></cd-reaction-swatch>
        <cd-reaction-swatch></cd-reaction-swatch>
        <cd-button small icon="play" label="Play them"
          @click=${(/** @type {Event} */ e) => { for (const s of /** @type {HTMLElement} */ (e.currentTarget).parentElement?.querySelectorAll('cd-reaction-swatch') || []) /** @type {any} */ (s).play(); }}></cd-button>
      </cd-toolbar>
    </cd-card>
    <cd-card heading="Files">
      <cd-file-drop label="Open a .json or .vsix file" accept=".json,.vsix" max-size="20000000" help=${THEME_HELP}></cd-file-drop>
      <cd-file-drop label="Dragging a file over" accept=".json,.vsix" drag="over" help=${THEME_HELP}></cd-file-drop>
      <cd-file-drop label="Dragging a wrong file over" accept=".json,.vsix" drag="wrong" help=${THEME_HELP}></cd-file-drop>
      <cd-file-drop label="Open a theme" accept=".json,.vsix" .files=${[file]} error="This file has no colours: it isn’t a VS Code colour theme."></cd-file-drop>
      <cd-file-drop label="Disabled" disabled accept="image/*" help="Pictures for the LCD."></cd-file-drop>
    </cd-card>`;
}
