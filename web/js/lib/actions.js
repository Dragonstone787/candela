// @ts-check
// What quick control can do, in words (no DOM): for the hotkeys (pages/keyboard/), the
// display's key and what a key is already used for. The service names each action by its
// id with the fields that go with it (`GET /api/quick/actions`; docs/develop/api/quick-control.md, "Quick
// control"); its own names are English, for the command line.

import { isObj } from './util.js';
import { hotkeyParts, hotkeyText } from './hotkey.js';
import { messages } from './i18n.js';

const t = messages('shell.actions', {
  lighting_toggle: 'Lighting on or off',
  lighting_on: 'Lighting on',
  lighting_off: 'Lighting off',
  brightness_up: 'Brighter',
  brightness_down: 'Darker',
  brightness: 'Set the brightness',
  look: 'Show a look',
  profile: 'Switch to a profile',
  profile_next: 'Next profile',
  profile_previous: 'Previous profile',
  cooling: 'Set the cooling profile',
  cooling_cycle: 'Next cooling profile',
  gpu_preset: 'Set a graphics card preset',
  gpu_stock: 'Graphics cards to stock',
  microphone_toggle: 'Mute or unmute the microphone',
  microphone_talk: 'Hold to talk',
  volume: 'Set the volume',
  volume_up: 'Volume up',
  volume_down: 'Volume down',
  volume_mute: 'Mute or unmute this PC',
  mute: 'Set the sound on or off',
  media_play_pause: 'Play or pause',
  media_next: 'Next track',
  media_previous: 'Previous track',
  mixer_mute: 'Mute or unmute a sound',
  wavelink_rearm: 'Re-arm Wave Link’s effects',
  monitor_brightness_up: 'Monitors brighter',
  monitor_brightness_down: 'Monitors darker',
  monitor_brightness: 'Set the monitors’ brightness',
  display_toggle: 'On-screen display on or off',
  cancel_shutdown: 'Cancel a shutdown',
  key_press: 'Press a key',
  // With what goes with it.
  'with.brightness': 'Brightness {what}',
  'with.look': 'Look: {what}',
  'with.profile': 'Profile: {what}',
  'with.cooling': 'Cooling: {what}',
  'with.gpu_preset': 'Graphics card: {what}',
  'with.volume': 'Volume {what}',
  'with.mute': 'Sound: {what}',
  'with.mixer_mute': 'Mute or unmute {what}',
  'with.monitor_brightness': 'Monitor brightness {what}',
  'with.key_press': 'Press {what}',
  // What there is to choose.
  'choose.look': 'Look',
  'choose.profile': 'Profile',
  'choose.cooling': 'Cooling profile',
  'choose.gpu_preset': 'Preset',
  'choose.mixer_mute': 'Sound',
  'choose.brightness': 'Brightness',
  'choose.volume': 'Volume',
  'choose.mute': 'Sound',
  'choose.monitor_brightness': 'Brightness',
  'choose.key_press': 'Key to press',
  'cooling.quiet': 'Quiet',
  'cooling.balanced': 'Balanced',
  'cooling.performance': 'Performance',
  soundOn: 'On',
  soundOff: 'Off',
  gpuDefault: 'Default',
  inStream: '{what} (only in the stream)',
  forYou: '{what} (only for you)',
  onCard: '{what} ({card})',
  // The groups.
  'group.lighting': 'Lighting',
  'group.profiles': 'Profiles',
  'group.cooling': 'Cooling',
  'group.graphics': 'Graphics card',
  'group.sound': 'Sound',
  'group.pc': 'This PC',
  'group.keys': 'Keyboard',
});

/**
 * An action as the service has it: its id and the fields that go with it
 * (`{ action: 'profile', name: 'Gaming' }`).
 * @typedef {{ action: string, [field: string]: unknown }} Action
 * One to choose, of `GET /api/quick/actions`.
 * @typedef {{ id: string, group: string, name: string, repeats?: boolean, key_only?: boolean, needs?: string[],
 *   choices?: Choice[], number?: { field: string, min: number, max: number, step: number } }} Offered
 * @typedef {{ set: Record<string, unknown>, label: string, detail?: string }} Choice
 */

/** The icons (index.html's sprite) by an id, or by its first word. @type {Record<string, string>} */
const ICONS = {
  lighting: 'lighting', brightness: 'sun', look: 'palette', profile: 'profiles', cooling: 'fan', gpu: 'k-gpu', microphone: 'mic',
  mixer: 'volume', wavelink: 'audio', display: 'osd', cancel: 'power',
  monitor: 'k-display', key: 'k-keyboard', volume: 'volume', volume_down: 'volume-low', volume_mute: 'mute', mute: 'mute', media: 'play', media_next: 'step-fwd', media_previous: 'step-back',
};

/** @param {string} id */
export const actionIcon = (id) => ICONS[id] ?? ICONS[id.split('_')[0]] ?? 'bolt';

/** An action's name in the list to choose from: "Switch to a profile". @param {Offered} offered */
export const offeredName = (offered) => {
  const word = t(/** @type {any} */ (offered.id));
  // One this website doesn't know yet has the service's name.
  return word === offered.id ? offered.name : word;
};

/** @param {string} group  Of an {@link Offered}. */
export const groupName = (group) => {
  const word = t(/** @type {any} */ (`group.${group}`));
  return word === `group.${group}` ? group : word;
};

/** What is chosen for an action: "Profile". @param {string} id */
export const choiceName = (id) => t(/** @type {any} */ (`choose.${id}`));

/**
 * What an action does, in words: "Profile: Gaming".
 * @param {Action | null | undefined} action
 * @param {string | null} [what]  The name of what goes with it, as the service gives it.
 * @param {string} [name]  The service's own words, for an action this website doesn't know.
 */
export function actionText(action, what, name = '') {
  const id = String(action?.action ?? '');
  if (!isObj(action)) return name;
  if (what == null) return t(/** @type {any} */ (id)) === id ? name || id : t(/** @type {any} */ (id));
  return withWhat(id, whatText(action, what), name);
}

/** "Profile: Gaming". @param {string} id @param {string} what  In words already. @param {string} name */
function withWhat(id, what, name) {
  const line = t(/** @type {any} */ (`with.${id}`), { what });
  return line === `with.${id}` ? name || id : line;
}

/** What goes with an action, in words. @param {Action} action @param {string} what */
function whatText(action, what) {
  switch (action.action) {
    case 'cooling': {
      const word = t(/** @type {any} */ (`cooling.${action.preset}`));
      return word === `cooling.${action.preset}` ? what : word;
    }
    // `on` is the mute, not the sound.
    case 'mute': return t(action.on ? 'soundOff' : 'soundOn');
    case 'gpu_preset': return action.preset === 'default' ? t('gpuDefault') : what;
    case 'mixer_mute': return action.mix === 'stream' ? t('inStream', { what }) : action.mix === 'monitor' ? t('forYou', { what }) : what;
    case 'key_press': return hotkeyText(String(action.keys), pressSign(action, what));
    default: return what;
  }
}

/**
 * What stands on the key a hotkey presses, where its name doesn't say: the service gives
 * the keys with it ("Ctrl+Ö"), and as they are called ("Ctrl+Oem3").
 * @param {Action} action @param {string | null | undefined} what
 */
export function pressSign(action, what) {
  const keys = String(action.keys ?? '');
  const held = hotkeyParts(keys).slice(0, -1).map((m) => `${m}+`).join('');
  return what && what !== keys && what.startsWith(held) ? what.slice(held.length) : null;
}

/**
 * A choice in the list: "Quiet", "Spotify (only in the stream)", with the card where
 * there is more than one.
 * @param {Offered} offered @param {Choice} choice
 */
export function choiceText(offered, choice) {
  const what = whatText({ action: offered.id, ...choice.set }, choice.label);
  const several = new Set(offered.choices?.map((c) => c.detail ?? '')).size > 1;
  return several && choice.detail ? t('onCard', { what, card: choice.detail }) : what;
}

/** What an action does with one of its choices: "Graphics card: Quiet (RTX 4090)". @param {Offered} offered @param {Choice} choice */
export const choiceAction = (offered, choice) => withWhat(offered.id, choiceText(offered, choice), offered.name);

/** Which choice an action has made; -1: none there is now. @param {Offered} offered @param {Action} action */
export const chosen = (offered, action) => (offered.choices ?? []).findIndex((c) => Object.entries(c.set).every(([k, v]) => (action[k] ?? 'both') === v));

/**
 * A word as a shell takes it literally, in quotes where it needs them: a name from an
 * imported file must not run anything. Null for one with a control character, which no
 * quotes make safe to paste.
 * @param {unknown} word
 */
function quoted(word) {
  const text = String(word);
  if (/\p{Cc}/u.test(text)) return null;
  return /^[\p{L}\p{N}\-_.:%]+$/u.test(text) ? text : `'${text.replaceAll("'", "'\\''")}'`;
}

/**
 * The command that does the same, for a desktop's own shortcuts: `candela do profile
 * Gaming`. It is written as `candela do --list` writes it (quick/command.rs).
 * @param {Offered} offered @param {Choice} [choice]
 */
export function commandOf(offered, choice) {
  const words = (offered.needs ?? []).flatMap((field) => {
    if (offered.number?.field === field) return ['50'];
    const value = choice?.set[field];
    if (typeof value === 'boolean') return [value ? 'on' : 'off'];
    return value == null || value === 'both' ? [] : [quoted(value) ?? field.toUpperCase()];
  });
  // A name that starts with a dash is no option.
  const dashes = words.some((w) => /^'?-/.test(w)) ? ['--'] : [];
  return ['candela', 'do', offered.id, ...dashes, ...words].join(' ');
}
