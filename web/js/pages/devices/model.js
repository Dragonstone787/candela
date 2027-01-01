// @ts-check
// What the Devices page says about a device, worked out from the API's fields
// without the DOM (docs/develop/website.md, "The pages"): its group in the list, its kind,
// connection and state in plain words, the one fact its row shows, the facts and
// live readings of its header, its tabs and their counts, how its lighting
// reaches it, what Candela does and never does with it, and its layer stack
// around the linked lighting. Node tests cover it (test/devices.test.js).

import { fmtNum, fmtRpm, fmtTemp, humanize, sentenceCase } from '../../lib/format.js';
import { deviceError, handBackOf, handBackText, healthOf, screenNeeds, screenTries, vidPidOf } from '../../lib/devices.js';
import { formatList, messages } from '../../lib/i18n.js';
import { isObj, num } from '../../lib/util.js';

// The shell imports this module (showsRate) before any translation loads, and
// Settings › Expert without the devices area: the words are looked up as they
// are used (the tables below are getters), never as the module loads.
const t = messages('devices.model', {
  'kind.motherboard': 'Motherboard',
  'kind.gpu': 'Graphics card',
  'kind.memory': 'Memory',
  'kind.fan': 'Fans',
  'kind.cooler': 'AIO cooler',
  'kind.led_strip': 'LED strip',
  'kind.keyboard': 'Keyboard',
  'kind.mouse': 'Mouse',
  'kind.mousepad': 'Mouse pad',
  'kind.headset': 'Headset',
  'kind.display': 'Display',
  'kind.controller': 'Controller',
  'kind.power_supply': 'Power supply',
  'kind.virtual': 'Virtual device',
  'kind.other': 'Device',
  fanHub: 'Fan hub',
  fan: 'Fan',
  'group.attention': 'Needs attention',
  'group.cooling': 'Cooling',
  'group.components': 'Components',
  'group.peripherals': 'Peripherals',
  'group.strips': 'Strips and controllers',
  'group.screens': 'Screens',
  'conn.wireless': 'Wireless',
  'conn.serial': 'USB (serial)',
  'conn.smbus': 'On the motherboard (SMBus)',
  'conn.network': 'Network',
  'conn.demo': 'Demo',
  turnedOff: 'Turned off',
  turnedOffWhy: 'Candela sends it nothing: it is left to its own lighting or another program.',
  handedBack: 'Handed back',
  pausedGame: 'Paused for a game',
  pausedGameWhy: 'An automatic profile rule hands it to its own lighting while a game runs.',
  holding: 'Held still: a game runs',
  holdingWhy: 'A game runs, so it keeps its last colours; it moves again when the game ends.',
  running: 'Running',
  starting: 'Starting',
  paused: 'Paused',
  notResponding: 'Not responding',
  needsALook: 'Needs a look',
  'needs.streaming_firmware': 'Needs the streaming firmware',
  'needs.not_offered': 'Not available on this screen now',
  'tries.armoury_crate': 'Armoury Crate is running',
  'tries.not_found': 'It isn’t found',
  'tries.not_opened': 'It can’t be opened',
  'tries.no_answer': 'It doesn’t answer',
  'tries.screen': 'Its screen stopped',
  stoppedAnswering: 'It stopped answering.',
  stopped: 'Stopped',
  coolant: 'Coolant',
  pump: 'Pump',
  fans: 'Fans',
  lighting: 'Lighting',
  'rate.own': 'its own',
  'rate.ownText': 'It runs its own lighting; Candela sends it no frames.',
  'rate.loop': 'a loop',
  'rate.loopText': 'Plays a loop of {frames} frames at {fps} a second by itself; Candela uploads it again when the effect changes.',
  'rate.builtin': 'its own effect',
  'rate.builtinText': 'Runs {what} by itself: smooth, but on its own clock, so not in step with your other devices. The rest goes out live.',
  'rate.still': 'still',
  'rate.stillText': 'Nothing is sent while the lighting stands still.',
  'rate.live': '{fps} updates a second, live.',
  'rate.liveMax': '{fps} updates a second, live, at most {max} on this device.',
  'count.fans': { one: '{n} fan', other: '{n} fans' },
  'count.still': { one: '{n} of {total} stands still', other: '{n} of {total} stand still' },
  'count.keys': { one: '{n} key', other: '{n} keys' },
  'count.leds': { one: '{n} LED', other: '{n} LEDs' },
  'count.zones': { one: '{n} zone', other: '{n} zones' },
  'mode.linked': 'Linked',
  'mode.own': 'This device only',
  'mode.builtin': 'Built-in',
  'mode.off': 'Lights off',
  'modeShort.linked': 'Linked',
  'modeShort.own': 'Own',
  'modeShort.builtin': 'Built-in',
  'modeShort.off': 'Off',
  ledsInZones: { one: '{leds} in {n} zone', other: '{leds} in {n} zones' },
  noLeds: 'No LEDs',
  'tab.overview': 'Overview',
  'tab.lighting': 'Lighting',
  'tab.fans': 'Fans',
  'tab.screen': 'Screen',
  'tab.mouse': 'Mouse',
  'tab.headset': 'Headset',
  'tab.audio': 'Microphone',
  'tab.keytest': 'Key test',
  'tab.layout': 'LED layout',
  'tab.settings': 'Settings',
  'tab.about': 'About',
  'does.zones': 'Sends one colour for each of its zones, up to {fps} times a second.',
  'does.radio': 'Sends its lighting over the radio, live or as a loop the fans play by themselves.',
  'does.live': { one: 'Sends the colour of each of its {n} LED live, up to {fps} times a second, while it is on.', other: 'Sends the colour of each of its {n} LEDs live, up to {fps} times a second, while it is on.' },
  'does.still': 'Sends it still colours only, as it may save every one.',
  'does.upload': 'Uploads animations it plays by itself.',
  'does.effects': 'Switches between the effects it has built in.',
  'does.fans': 'Reads its fan and pump speeds, and sets them only when you choose a mode on its Fans tab or on Cooling.',
  'does.coolant': 'Reads its coolant temperature.',
  'does.keepalive': 'Sends it a sign of life every {ms} ms, as it needs, so it doesn’t fall back to its own lighting.',
  'does.mouse': 'Changes the settings the mouse keeps only when you change them on its Mouse tab.',
  'never.flash': 'Never writes its lighting into the device’s memory: each colour it sends is gone when the device loses power.',
  'never.memory': 'Never writes to the device’s memory (its firmware or saved lighting): turn Candela off and it shows what it does by itself.',
  'never.firmware': 'Never updates its firmware.',
  'never.virtual': 'Talks to no hardware: this is a demo device.',
  'never.fans': 'Never sets a fan or pump speed on it.',
  'line.linked': 'Shows {what}{from}{own}.',
  'line.partOf': 'its part of {effect}',
  'line.partOfLinked': 'its part of the linked lighting',
  'line.from': ' from the {profile} profile',
  'line.ownLayers': ', with {layers} of its own',
  'line.above': { one: '{n} layer above', other: '{n} layers above' },
  'line.below': { one: '{n} layer below', other: '{n} layers below' },
  'line.own': 'Runs layers of its own; the linked lighting skips it.',
  'line.builtin': 'Runs an effect it has built in, also while Candela is closed.',
  'line.off': 'Its LEDs are off: Candela sends it black. Pick another mode to light it again.',
  linkedLighting: 'Linked lighting',
  'reading.gpu.temp': 'GPU temperature',
  'reading.cpu.temp': 'CPU temperature',
  'reading.aio.coolant_temp': 'Coolant',
  'reading.coolant': 'Coolant',
  'reading.gpu.load': 'GPU load',
  'reading.cpu.load': 'CPU load',
  'reading.mem.load': 'Memory in use',
  'readingIn.gpu.temp': 'gpu temperature',
  'readingIn.cpu.temp': 'cpu temperature',
  'readingIn.aio.coolant_temp': 'coolant',
  'readingIn.coolant': 'coolant',
  'readingIn.gpu.load': 'gpu load',
  'readingIn.cpu.load': 'cpu load',
  'readingIn.mem.load': 'memory in use',
  'stat.colourTitle': 'Colour by {reading}',
  'stat.colourText': 'One colour that warms up as the reading rises.',
  'stat.colourName': '{reading} colour',
  'stat.levelTitle': 'Level by {reading}',
  'stat.levelText': 'A bar that fills with the reading.',
  'stat.levelName': '{reading} level',
});

/** A message of a key made in code (`kind.${k}`). @param {string} key @param {Record<string, unknown>} [values] */
const tk = (key, values) => t(/** @type {any} */ (key), values);

/**
 * A table of words by key, each looked up as it is read (in the language on show).
 * @param {readonly string[]} keys @param {string} prefix
 * @returns {Record<string, string>}
 */
const wordsOf = (keys, prefix) => Object.defineProperties({}, Object.fromEntries(keys.map((k) => [k, { get: () => tk(`${prefix}.${k}`), enumerable: true }])));

/** @typedef {Record<string, any>} Device */

/** A device's kind in words (data.js has the same list for the older pages). */
export const KIND_WORDS = wordsOf(['motherboard', 'gpu', 'memory', 'fan', 'cooler', 'led_strip', 'keyboard', 'mouse', 'mousepad', 'headset',
  'display', 'controller', 'power_supply', 'virtual', 'other'], 'kind');

/** The list's groups, in order: [key, words], the words looked up as they are read. */
export const GROUPS = /** @type {readonly (readonly [string, string])[]} */ (['attention', 'cooling', 'components', 'peripherals', 'strips', 'screens']
  .map((k) => /** @type {unknown} */ (Object.defineProperty([k], 1, { get: () => tk(`group.${k}`), enumerable: true }))));

/** The number of LEDs a device has, over its zones. @param {Device | null | undefined} d */
export const ledCount = (d) => (Array.isArray(d?.zones) ? d.zones : []).reduce((m, z) => m + num(z?.led_count), 0);

/** Its fan and pump channels as the device lists them. @param {Device} d */
const channelsOf = (d) => (Array.isArray(d.fan_channels) ? d.fan_channels : []);

/**
 * Whether it only takes lighting that stands still, as it may save every colour
 * it gets: nothing blinks on it (no Identify, no walk through its LEDs), and
 * while an effect moves it plays one of its own or shows one colour.
 * @param {Device | null | undefined} d
 */
export const stillOnly = (d) => d?.capabilities?.output?.type === 'still';

/**
 * Whether Candela lights it: its colours are drawn and sent (a live, zone-colour
 * or still output) and it has LEDs, or zones whose LED count is set here.
 * The one rule for its brightness (header and grid tile), its Lighting and LED
 * layout tabs and Settings › Light, the same whatever it does at the moment
 * (turned off, handed back, running its built-in effect).
 * @param {Device | null | undefined} d
 */
export function isLit(d) {
  if (!d) return false;
  const type = d.capabilities?.output?.type;
  if (type && !['live', 'zone_colors', 'still'].includes(type)) return false;
  return ledCount(d) > 0 || (Array.isArray(d.zones) ? d.zones : []).some((/** @type {any} */ z) => Array.isArray(z?.resizable));
}

/**
 * What the driver says the user should know now while the device runs (a
 * wireless fan cluster out of place, not heard), or '' (`status.warning`).
 * @param {Record<string, any> | null | undefined} st
 */
export const warningOf = (st) => (typeof st?.warning === 'string' ? st.warning.trim() : '');

/**
 * Whether a device needs the user: on, and not working (reconnecting, given up,
 * not responding), or running with a warning from its driver, or its screen
 * (`lcd`) can't show what was chosen for it or Candela stopped trying it.
 * @param {Device} d @param {any} [lcd]
 */
export function needsAttention(d, lcd = null) {
  if (!d.enabled) return false;
  if (screenTrouble(lcd) && !handBackOf(d)) return true;
  const st = d.status || {};
  return st.state === 'error' || st.health === 'reconnecting' || st.health === 'failed' || st.health === 'not_answering'
    || (st.state === 'running' && !!warningOf(st));
}

/** What a mode a screen can't show now needs, in a few words. @param {{ needs: string }} u */
export const needsText = (u) => (u.needs === 'streaming_firmware' ? t('needs.streaming_firmware') : t('needs.not_offered'));

/** Why the ASUS motherboard's panel has no picture, in a few words. @param {{ reason: string }} tries */
export const triesText = (tries) => (tries.reason === 'armoury_crate' ? t('tries.armoury_crate')
  : tries.reason === 'not_found' ? t('tries.not_found') : tries.reason === 'not_opened' ? t('tries.not_opened') : t('tries.no_answer'));

/**
 * The state of a screen that can't show what was chosen for it, or that Candela
 * stopped trying, else null. While it is still tried nothing is asked of the user.
 * @param {any} l
 */
export function screenTrouble(l) {
  const tries = screenTries(l);
  if (tries?.stopped) return { label: t('needsALook'), tone: 'warn', why: triesText(tries), hint: '' };
  const u = screenNeeds(l);
  return u ? { label: t('needsALook'), tone: 'warn', why: needsText(u), hint: '' } : null;
}

/** The group a device's row is in. @param {Device} d @param {any} [lcd] */
export function groupOf(d, lcd = null) {
  if (needsAttention(d, lcd)) return 'attention';
  const k = d.info?.kind;
  if (k === 'fan' || k === 'cooler' || channelsOf(d).length) return 'cooling';
  if (k === 'gpu' || k === 'memory' || k === 'motherboard' || k === 'power_supply') return 'components';
  if (['keyboard', 'mouse', 'mousepad', 'headset'].includes(k)) return 'peripherals';
  return 'strips';
}

/**
 * Its kind in words: "Fan hub" for a controller of several fan ports, "Fans"
 * for fans that are one device (wireless fans), else the kind.
 * @param {Device} d
 */
export function kindText(d) {
  const k = d.info?.kind;
  if (k === 'fan' && channelsOf(d).length > 1) return t('fanHub');
  if (k === 'fan' && Array.isArray(d.zones) && d.zones.length === 1) return t('fan');
  return (Object.hasOwn(KIND_WORDS, k) && KIND_WORDS[k]) || humanize(k || 'device');
}

/**
 * How a device that plays loops sends its lighting over the radio (a wireless
 * fan cluster's `status.playback`: a loop or live uploads), or null: also for a
 * wired hub's effects of its own (`builtin`), which aren't a radio's.
 * @param {any} st its status
 */
export function radioPlayback(st) {
  const pb = isObj(st?.playback) ? st.playback : null;
  return pb && pb.mode !== 'builtin' ? pb : null;
}

/**
 * Whether it talks over a radio: its driver says it hangs on its own receiver, or
 * wireless fans (their status has `playback`, the loop or live uploads over the
 * radio). A product's name says nothing of it: an "Aerox 3 Wireless" may be on
 * its cable.
 * @param {Device} d
 */
export function isWireless(d) {
  return d.facts?.link === 'receiver' || !!radioPlayback(d.status);
}

/** How it is connected, in a word or two ("USB", "Wireless", "Network"). @param {Device} d */
export function connectionText(d) {
  if (isWireless(d)) return t('conn.wireless');
  if (d.facts?.link === 'bluetooth') return 'Bluetooth';
  if (d.facts?.link === 'network') return t('conn.network');
  switch (d.source) {
    case 'hid': case 'usb': return 'USB';
    case 'serial': return t('conn.serial');
    case 'smbus': return t('conn.smbus');
    case 'openrgb': return 'OpenRGB';
    case 'network': return t('conn.network');
    case 'virtual': return t('conn.demo');
    default: return vidPidOf(String(d.id)) ? 'USB' : d.source ? humanize(d.source) : '';
  }
}

/**
 * Its state in words, with a tone and, when it isn't running, why.
 * @param {Device} d
 * @returns {{ label: string, tone: '' | 'ok' | 'warn' | 'bad', why: string, hint: string }}
 */
export function stateOf(d) {
  if (!d.enabled) return { label: t('turnedOff'), tone: '', why: t('turnedOffWhy'), hint: '' };
  // Not an error and not turned off: the device's own lighting or its maker's app has it.
  const handed = handBackOf(d);
  if (handed) return { label: t('handedBack'), tone: '', why: handBackText(handed), hint: '' };
  const st = d.status || {};
  const health = healthOf(st);
  const err = st.error ? sentenceCase(deviceError(st.error)) : '';
  if (health) return { label: health.label, tone: health.kind, why: [health.detail, err].filter(Boolean).join(' '), hint: isObj(d.usb_reset) ? '' : health.hint || '' };
  if (d.paused) return { label: t('pausedGame'), tone: 'warn', why: t('pausedGameWhy'), hint: '' };
  if (d.held) return { label: t('holding'), tone: '', why: t('holdingWhy'), hint: '' };
  switch (st.state) {
    case 'running': return warningOf(st) ? { label: t('needsALook'), tone: 'warn', why: warningOf(st), hint: '' } : { label: t('running'), tone: 'ok', why: '', hint: '' };
    case 'starting': return { label: t('starting'), tone: '', why: '', hint: '' };
    case 'paused': return { label: t('paused'), tone: 'warn', why: err, hint: '' };
    case 'error': return { label: t('notResponding'), tone: 'bad', why: err || t('stoppedAnswering'), hint: '' };
    case 'stopped': return { label: t('stopped'), tone: '', why: err, hint: '' };
    default: return { label: humanize(st.state || 'unknown'), tone: '', why: err, hint: '' };
  }
}

/**
 * Whether its page offers "Reconnect" (`POST /api/devices/{id}/reconnect`): it is
 * on and Candela's, and reconnecting, given up, failing, or its driver refuses
 * what it is sent. Not one that stopped answering: opening it again at once only
 * queues more commands it doesn't take (it needs a reset).
 * @param {Device} d
 */
export function canReconnect(d) {
  if (!d.enabled || handBackOf(d) || d.held) return false;
  const st = d.status || {};
  if (st.health === 'not_answering') return false;
  return st.health === 'reconnecting' || st.health === 'failed' || st.state === 'error' || !!st.error;
}

/**
 * Whether its page offers "Reset" (`POST /api/devices/{id}/usb-reset`): a Corsair
 * hub that stopped answering, on a PC where Candela can start its USB connection
 * again (`usb_reset` is null for every other device and elsewhere than Windows).
 * @param {Device} d
 */
export function canUsbReset(d) {
  return d.enabled && !handBackOf(d) && isObj(d.usb_reset) && d.usb_reset.running !== true && d.status?.health === 'not_answering';
}

/**
 * Whether its page offers to turn off its USB power saving (`POST
 * /api/devices/{id}/usb-power-saving`): a Corsair hub that stops taking lighting
 * with it on, on Windows (`usb_power_saving` is null for every other device and
 * elsewhere).
 * @param {Device} d
 */
export function usbPowerSavingOn(d) {
  return isObj(d.usb_power_saving) && d.usb_power_saving.on === true;
}

/**
 * Whether a state is the usual one (running, nothing wrong): the page header
 * says nothing of it (the list's dot does), and shows a badge for any other.
 * @param {{ tone: string }} st
 */
export const usualState = (st) => st.tone === 'ok';

/**
 * How many fans it drives: over its fan channels (`GET /api/fans`), each with
 * the fans on it, and wireless fans that are one device count by their zones.
 * @param {Device} d @param {any[]} chans
 */
export function fanTotal(d, chans) {
  const fans = chans.filter((c) => c.kind !== 'pump');
  if (!fans.length) return 0;
  const total = fans.reduce((m, c) => m + Math.max(1, num(c.fans, 1)), 0);
  if (fans.length > 1) return total;
  const zones = Array.isArray(d.zones) ? d.zones.length : 0;
  return Math.max(total, d.info?.kind === 'fan' ? zones : 0, 1);
}

/**
 * The live readings a device has, in the order its header shows them: coolant,
 * pump, fans (the average of the spinning ones), its lighting's update rate.
 * @param {Device} d
 * @param {{ chans?: any[], live?: (key: string) => any, readings?: Record<string, unknown> }} ctx
 *   its channels (`GET /api/fans`), their live values by `device/channel`, and its screen's readings
 * @returns {{ key: string, label: string, value: string }[]}
 */
export function liveReadings(d, { chans = [], live = () => null, readings = {} } = {}) {
  /** @type {{ key: string, label: string, value: string }[]} */
  const out = [];
  if (!d.enabled || handBackOf(d)) return out;
  const rpmOf = (/** @type {any} */ c) => {
    const lv = live(`${c.device}/${c.channel}`);
    const r = lv?.rpm ?? c.rpm;
    return typeof r === 'number' && Number.isFinite(r) ? r : null;
  };
  const coolant = readings['aio.coolant_temp'];
  if (typeof coolant === 'number') out.push({ key: 'coolant', label: t('coolant'), value: `${fmtNum(coolant, 1)} °C` });
  const pump = chans.find((c) => c.kind === 'pump');
  const pumpRpm = pump ? rpmOf(pump) : (typeof readings['aio.pump_rpm'] === 'number' ? /** @type {number} */ (readings['aio.pump_rpm']) : null);
  if (pumpRpm !== null) out.push({ key: 'pump', label: t('pump'), value: fmtRpm(pumpRpm) });
  const fans = /** @type {number[]} */ (chans.filter((c) => c.kind !== 'pump').map(rpmOf).filter((r) => r !== null && r > 0));
  // Speeds far apart show as their range, so one slow fan isn't hidden in an average.
  const [low, high] = [Math.min(...fans), Math.max(...fans)];
  const speeds = fans.length > 1 && high > low * 1.25 ? `${fmtNum(low, 0)}–${fmtRpm(high)}` : fmtRpm(fans.reduce((a, b) => a + b, 0) / fans.length);
  if (fans.length) out.push({ key: 'fans', label: fanTotal(d, chans) > 1 ? t('fans') : t('fan'), value: speeds });
  // Without fan channels, the fans its screen reads (an AIO's).
  else if (!chans.some((c) => c.kind !== 'pump') && typeof readings['aio.fan_rpm'] === 'number' && readings['aio.fan_rpm'] > 0) {
    out.push({ key: 'fans', label: t('fans'), value: fmtRpm(/** @type {number} */ (readings['aio.fan_rpm'])) });
  }
  const rate = showsRate() ? updateRate(d) : null;
  if (rate) out.push({ key: 'rate', label: t('lighting'), value: rate.short });
  return out;
}

/** Where this browser keeps whether a device's page shows how often its lighting is sent. */
export const SHOW_RATE_KEY = 'candela.devices.show_rate';

/** Whether a device's page shows its update rate over its tabs: off unless turned on in Settings › Expert. */
export function showsRate() {
  try { return localStorage.getItem(SHOW_RATE_KEY) === 'true'; } catch { return false; }
}

/**
 * How often its lighting is sent, and how: live, a loop the device plays by
 * itself (wireless fans), or nothing because it runs its own lighting. None for
 * a device that only takes lighting that stands still.
 * @param {Device} d
 * @returns {{ short: string, text: string, method: 'live' | 'loop' | 'builtin' | 'still' } | null}
 */
export function updateRate(d) {
  if (!d.enabled || handBackOf(d) || stillOnly(d)) return null;
  const st = d.status || {};
  if (d.in_engine === false) return { short: t('rate.own'), text: t('rate.ownText'), method: 'builtin' };
  if (st.state !== 'running') return null;
  const pb = isObj(st.playback) ? st.playback : null;
  if (pb?.mode === 'builtin') return { short: t('rate.builtin'), text: t('rate.builtinText', { what: String(pb.what || '') }), method: 'builtin' };
  if (pb?.mode === 'loop') {
    return { short: t('rate.loop'), text: t('rate.loopText', { frames: num(pb.frames), fps: fmtNum(num(pb.fps), 1) }), method: 'loop' };
  }
  const fps = typeof (pb ? pb.fps : st.fps) === 'number' ? num(pb ? pb.fps : st.fps) : null;
  if (fps === null) return null;
  if (fps < 0.5) return { short: t('rate.still'), text: t('rate.stillText'), method: 'still' };
  const max = num(d.capabilities?.output?.max_fps, 0);
  return {
    short: `${Math.round(fps)}/s`,
    text: max ? t('rate.liveMax', { fps: Math.round(fps), max: fmtNum(max, 0) }) : t('rate.live', { fps: Math.round(fps) }),
    method: 'live',
  };
}

/**
 * The one fact a row shows under the name, by one rule for every device: what
 * is wrong or that a game holds it still, else how many of what it drives (fans, else keys, else LEDs), and
 * its lighting mode when it isn't Linked; its kind when it drives none of them.
 * @param {Device} d
 * @param {{ mode?: string | null, chans?: any[], lcd?: any }} ctx
 */
export function rowFact(d, { mode = null, chans = [], lcd = null } = {}) {
  const s = stateOf(d);
  if (!d.enabled) return t('turnedOff');
  if (handBackOf(d)) return t('handedBack');
  if (s.tone === 'bad' || s.tone === 'warn') return healthOf(d.status)?.health === 'reconnecting' ? (healthOf(d.status)?.short || s.label) : s.label;
  if (screenTries(lcd)?.stopped) return t('tries.screen');
  const need = screenNeeds(lcd);
  if (need) return needsText(need);
  if (d.held) return s.label;
  const fans = fanTotal(d, chans);
  const n = ledCount(d);
  const parts = [fans ? t('count.fans', { n: fans }) : d.info?.kind === 'keyboard' && n ? keyboardCount(d, n) : n ? t('count.leds', { n }) : ''];
  // Fan control's own check: 0 rpm for some seconds while it should turn (one that
  // may stop on purpose doesn't count). The stall alert stays the alarm.
  const still = chans.filter((c) => c.kind !== 'pump' && c.state === 'stalled').reduce((m, c) => m + Math.max(1, num(c.fans, 1)), 0);
  if (fans && still) parts.push(t('count.still', { n: still, total: fans }));
  if (mode && mode !== 'linked') parts.push(MODE_WORDS[mode] || humanize(mode));
  return parts.filter(Boolean).join(' · ') || kindText(d);
}

/**
 * How many a keyboard lights: its keys, the LEDs that have a key's name; else its
 * zones when each is one light (a keyboard lit in four zones); else its LEDs.
 * @param {Device} d @param {number} n  Its LEDs.
 */
function keyboardCount(d, n) {
  const zones = Array.isArray(d.zones) ? d.zones : [];
  const keys = zones.reduce((m, z) => m + (Array.isArray(z?.led_names) ? z.led_names.slice(0, num(z.led_count)).filter((x) => typeof x === 'string' && x.trim()).length : 0), 0);
  if (keys) return t('count.keys', { n: keys });
  return zones.length > 1 && n === zones.length ? t('count.zones', { n }) : t('count.leds', { n });
}

/** The value at the end of a row: a fan's speed, else the coolant. @param {Device} d @param {{ chans?: any[], live?: (k: string) => any, readings?: Record<string, unknown> }} ctx */
export function rowValue(d, ctx = {}) {
  if (!d.enabled) return '';
  const r = liveReadings(d, ctx);
  return (r.find((x) => x.key === 'pump') || r.find((x) => x.key === 'fans'))?.value || '';
}

/**
 * The Lighting tab's mode control, the same for every device and the memory
 * sticks as one: long words, and short ones a phone shows (devices.css).
 */
export const MODE_TEXT = /** @type {Record<string, [string, string]>} */ (Object.fromEntries(['linked', 'own', 'builtin', 'off']
  .map((k) => [k, /** @type {unknown} */ (Object.defineProperties([], { 0: { get: () => tk(`mode.${k}`), enumerable: true }, 1: { get: () => tk(`modeShort.${k}`), enumerable: true } }))])));

/** The lighting modes in words (data.js's MODE_LABEL). */
export const MODE_WORDS = wordsOf(['linked', 'own', 'builtin', 'off'], 'mode');

/**
 * The battery's level, when the device reports one; `percent` null while it charges
 * at a level that can't be told.
 * @param {Device} d @returns {{ percent: number | null, charging: boolean } | null}
 */
export function batteryOf(d) {
  const b = d.battery;
  if (isObj(b) && b.percent === null && b.charging === true) return { percent: null, charging: true };
  return isObj(b) && typeof b.percent === 'number' ? { percent: b.percent, charging: !!b.charging } : null;
}

/**
 * The facts its header shows under the name, the same for every device:
 * maker · kind, connection, LEDs and zones. The product, its firmware and
 * update rate are in About › Facts; the battery is a live chip.
 * @param {Device} d
 * @returns {string[]}
 */
export function headFacts(d) {
  const info = d.info || {};
  const n = ledCount(d);
  const zones = Array.isArray(d.zones) ? d.zones.length : 0;
  return [
    [info.vendor, kindText(d)].filter(Boolean).join(' · '),
    connectionText(d),
    n ? (zones > 1 ? t('ledsInZones', { leds: t('count.leds', { n }), n: zones }) : t('count.leds', { n })) : (channelsOf(d).length ? '' : t('noLeds')),
  ].filter(Boolean);
}

/**
 * The tabs a device page can have, in order, with their names (short: the tab
 * bar fits a phone). What the device does comes first (Lighting, Fans, Screen,
 * Mouse, Headset or Microphone, a keyboard's Key test), then how it is set up (LED layout, Settings,
 * About), after a thin line. A device whose manufacturer's package describes a page of its
 * own has that first (Overview).
 */
export const TABS = /** @type {Record<'overview' | 'lighting' | 'fans' | 'screen' | 'mouse' | 'headset' | 'audio' | 'keytest' | 'layout' | 'settings' | 'about', string>} */ (
  wordsOf(['overview', 'lighting', 'fans', 'screen', 'mouse', 'headset', 'audio', 'keytest', 'layout', 'settings', 'about'], 'tab'));
/** The tabs of how a device is set up: the first of them a device has starts a group. */
export const SETUP_TABS = /** @type {readonly string[]} */ (['layout', 'settings', 'about']);
/** The tabs of earlier versions keep working as addresses. */
export const TAB_ALIAS = /** @type {Record<string, string>} */ ({ zones: 'layout', options: 'settings', calibration: 'settings' });

/**
 * The tabs a device has: only those with something in them, in the order of
 * TABS.
 * @param {Device | null} d
 * @param {{ screen?: boolean, fans?: boolean, detect?: boolean, here?: boolean, groups?: (d: Device, g: string) => boolean }} ctx
 *   whether it has a screen Candela drives, whether fan control is on and it has channels,
 *   whether it can look for what is connected to it (LED layout › Zones has
 *   that, for every device), whether the page runs on the PC Candela runs on (a
 *   keyboard's key test is there only: elsewhere the keys would be another computer's),
 *   and which option groups it has (lighting, layout, mouse, audio)
 * @returns {(keyof typeof TABS)[]}
 */
export function tabsOf(d, { screen = false, fans = false, detect = false, here = false, groups = () => false } = {}) {
  if (!d) return screen ? ['screen', 'about'] : [];
  /** @type {(keyof typeof TABS)[]} */
  const t = [];
  if (/** @type {any} */ (d).page) t.push('overview');
  const lit = isLit(d);
  // A device that runs only its built-in effects has them on its Lighting tab.
  if (lit || groups(d, 'lighting') || groups(d, 'mode')) t.push('lighting');
  if (fans) t.push('fans');
  if (screen) t.push('screen');
  if (groups(d, 'mouse')) t.push('mouse');
  // A headset's own settings, or (the Elgato Wave devices) a microphone's.
  if (groups(d, 'audio')) t.push(d.info?.driver === 'elgato_wave' ? 'audio' : 'headset');
  if (here && d.info?.kind === 'keyboard') t.push('keytest');
  // A board Candela draws in the shape picked for it has that to set, LEDs or not.
  const shaped = !!(/** @type {any} */ (d).board && typeof (/** @type {any} */ (d).board) === 'object');
  if (lit || d.setup || shaped || detect || groups(d, 'layout')) t.push('layout');
  t.push('settings', 'about');
  return t;
}

/**
 * The tab that starts the group of how it is set up, after what it does; none
 * when it has only those.
 * @param {string[]} tabs
 */
export function setupStart(tabs) {
  const at = tabs.findIndex((k) => SETUP_TABS.includes(k));
  return at > 0 ? tabs[at] : '';
}

/** The tab an address asks for, or the first the device has. @param {string | undefined} asked @param {string[]} tabs */
export function tabFor(asked, tabs) {
  const k = TAB_ALIAS[asked || ''] || asked || '';
  return tabs.includes(k) ? k : tabs[0] || 'about';
}

/**
 * The tab a device opens on when its address names none: the one open on it
 * last (in this browser), if it still has it, else its first.
 * @param {string | undefined} asked  the address's tab
 * @param {string | undefined} last  the one open on it last
 * @param {string[]} tabs
 */
export function openingTab(asked, last, tabs) {
  if (asked) return tabFor(asked, tabs);
  return tabFor(last && tabs.includes(TAB_ALIAS[last] || last) ? last : undefined, tabs);
}

/**
 * How the devices match a filter: by name, maker, kind or product, each word.
 * @param {Device} d @param {string} query
 */
export function matches(d, query) {
  const words = String(query || '').toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return true;
  const hay = [d.name, d.info?.name, d.info?.vendor, kindText(d), d.info?.product, connectionText(d)].filter(Boolean).join(' ').toLowerCase();
  return words.every((w) => hay.includes(w));
}

/**
 * What Candela does with a device and what it never does, for About: plain
 * sentences from its output, its options and its kind.
 * @param {Device} d
 * @returns {{ does: string[], never: string[] }}
 */
export function promises(d) {
  const does = [];
  const never = [];
  const out = d.capabilities?.output || {};
  const n = ledCount(d);
  if (n && d.in_engine !== false) {
    if (stillOnly(d)) does.push(t('does.still'), ...(d.still?.effects?.length ? [t('does.effects')] : []));
    else if (out.type === 'zone_colors') does.push(t('does.zones', { fps: fmtNum(num(out.max_fps), 0) }));
    else if (radioPlayback(d.status)) does.push(t('does.radio'));
    else does.push(t('does.live', { n, fps: fmtNum(num(out.max_fps, 60), 0) }));
  } else if (out.type === 'loop_upload') does.push(t('does.upload'));
  else if (out.type === 'effects_only') does.push(t('does.effects'));
  if (channelsOf(d).length) does.push(t('does.fans'));
  // Only what its driver states (`facts`): where it states nothing, nothing is said.
  const facts = d.facts || {};
  if (facts.coolant) does.push(t('does.coolant'));
  // (One that keeps its lighting by itself is only asked whether it is still there.)
  if (typeof d.capabilities?.keepalive_ms === 'number' && !stillOnly(d)) does.push(t('does.keepalive', { ms: d.capabilities.keepalive_ms }));
  if (Array.isArray(d.options) && d.options.some((/** @type {any} */ o) => o.group === 'mouse')) does.push(t('does.mouse'));
  // What it never does.
  if (facts.memory === 'never' && !stillOnly(d)) never.push(t('never.memory'));
  if (facts.firmware === 'never') never.push(t('never.firmware'));
  if (d.source === 'virtual') never.push(t('never.virtual'));
  if (!channelsOf(d).length && d.info?.kind !== 'cooler') never.push(t('never.fans'));
  return { does, never };
}

/**
 * The words for a device's lighting in the Lighting tab's first line.
 * @param {string} mode  linked, own, builtin or off
 * @param {{ effect?: string, profile?: string, above?: number, below?: number }} ctx
 */
export function modeLine(mode, { effect = '', profile = '', above = 0, below = 0 } = {}) {
  switch (mode) {
    case 'linked': {
      const what = effect ? t('line.partOf', { effect }) : t('line.partOfLinked');
      const from = profile ? t('line.from', { profile }) : '';
      const layers = [above ? t('line.above', { n: above }) : '', below ? t('line.below', { n: below }) : ''].filter(Boolean);
      const own = layers.length ? t('line.ownLayers', { layers: formatList(layers) }) : '';
      return t('line.linked', { what, from, own });
    }
    case 'own': return t('line.own');
    case 'builtin': return t('line.builtin');
    case 'off': return t('line.off');
    default: return '';
  }
}

/* ─── A device's layer stack around the linked lighting ─── */

/** The marker of the linked lighting in a flat stack. */
export const LINKED = 'linked';

/**
 * A device's scene (`GET /api/devices/{id}/scene`'s `scene`, or null while it
 * is linked) as one flat list, bottom first: the layers below the linked
 * lighting, a marker for it (`{ [LINKED]: true, blend, opacity }`), and the
 * layers above. Only for a device over the linked lighting (or linked).
 * @param {any} scene
 * @returns {any[]}
 */
export function flatStack(scene) {
  const s = isObj(scene) ? scene : {};
  const below = Array.isArray(s.below) ? s.below.filter(isObj) : [];
  const above = Array.isArray(s.layers) ? s.layers.filter(isObj) : [];
  const marker = { [LINKED]: true, name: t('linkedLighting'), blend: typeof s.linked_blend === 'string' ? s.linked_blend : 'normal', opacity: typeof s.linked_opacity === 'number' ? s.linked_opacity : 1 };
  return [...below, marker, ...above];
}

/**
 * A flat stack back as a device scene over the linked lighting, the way the
 * service stores it; null when nothing is left to keep (no layer of its own,
 * the linked lighting at full strength and blended normally): the device is
 * linked again.
 * @param {any[]} flat
 * @returns {{ layers: any[], below?: any[], over_linked: true, linked_blend?: string, linked_opacity?: number } | null}
 */
export function sceneOfStack(flat) {
  const at = flat.findIndex((l) => isObj(l) && l[LINKED]);
  const marker = at >= 0 ? flat[at] : { blend: 'normal', opacity: 1 };
  const below = at >= 0 ? flat.slice(0, at) : [];
  const above = at >= 0 ? flat.slice(at + 1) : flat.slice();
  const blend = typeof marker.blend === 'string' ? marker.blend : 'normal';
  const opacity = typeof marker.opacity === 'number' ? Math.min(1, Math.max(0, marker.opacity)) : 1;
  if (!below.length && !above.length && blend === 'normal' && opacity >= 1) return null;
  /** @type {any} */
  const out = { layers: above, over_linked: true };
  if (below.length) out.below = below;
  if (blend !== 'normal') out.linked_blend = blend;
  if (opacity < 1) out.linked_opacity = opacity;
  return out;
}

/**
 * Layers driven by a reading ("stats"): a colour from a temperature, a bar
 * that fills with a load. Each is a gauge layer, bound to the reading that
 * fits the device best among those the service has.
 * @param {Device} d @param {Set<string>} have  the signals the service knows
 */
export function statLayers(d, have) {
  const k = d.info?.kind;
  const pick = (/** @type {string[]} */ names) => names.find((n) => have.has(n)) || names.find((n) => !have.size) || null;
  const temp = pick(k === 'gpu' ? ['gpu.temp', 'cpu.temp'] : k === 'cooler' ? ['aio.coolant_temp', 'coolant', 'cpu.temp'] : ['cpu.temp', 'gpu.temp']);
  const load = pick(k === 'gpu' ? ['gpu.load', 'cpu.load'] : ['cpu.load', 'gpu.load', 'mem.load']);
  const known = ['gpu.temp', 'cpu.temp', 'aio.coolant_temp', 'coolant', 'gpu.load', 'cpu.load', 'mem.load'];
  const label = (/** @type {string} */ n) => (known.includes(n) ? tk(`reading.${n}`) : n);
  /** The reading's name inside a sentence. @param {string} n */
  const inText = (n) => (known.includes(n) ? tk(`readingIn.${n}`) : n.toLowerCase());
  const range = (/** @type {string} */ n) => (/coolant/.test(n) ? [25, 45] : /temp/.test(n) ? [30, 90] : [0, 100]);
  const out = [];
  if (temp) {
    out.push({
      id: 'stat-colour', title: t('stat.colourTitle', { reading: inText(temp) }), text: t('stat.colourText'),
      layer: { name: t('stat.colourName', { reading: label(temp) }), enabled: true, blend: 'normal', opacity: 1, zones: null,
        effect: { type: 'gauge', mode: 'color', direction: 'along', palette: 'heat', background: '#000000',
          value: { signal: temp, input: range(temp), output: [0, 1], smoothing: 1 } } },
    });
  }
  if (load) {
    out.push({
      id: 'stat-level', title: t('stat.levelTitle', { reading: inText(load) }), text: t('stat.levelText'),
      layer: { name: t('stat.levelName', { reading: label(load) }), enabled: true, blend: 'normal', opacity: 1, zones: null,
        effect: { type: 'gauge', mode: 'fill', direction: 'along', palette: 'heat', background: '#000000',
          value: { signal: load, input: range(load), output: [0, 1], smoothing: 0.5 } } },
    });
  }
  return out;
}

/** fmtTemp, again for the page's modules. */
export { fmtTemp };
