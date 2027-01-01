// @ts-check
// Device facts from the API's fields (no DOM).

import { clamp, isObj } from './util.js';
import { listText } from './format.js';
import { formatDate, formatTime, messages, said } from './i18n.js';

// How a device in trouble stands, and the service's own sentences on it (`said.`:
// word for word its texts, devices/worker.rs and candela-core's DeviceError). In the
// shell's area: Home, Devices and Cooling show them.
const t = messages('shell.device', {
  'label.not_answering': 'Not answering',
  'label.reconnecting': 'Reconnecting',
  'label.failed': 'Stopped',
  'short.not_answering': 'Stopped answering: needs a reset',
  'short.unplugged': 'Waiting to be plugged in again',
  'short.wait': 'Reconnecting in {n} s',
  'short.now': 'Reconnecting now',
  'short.failed': 'Stopped after repeated failures',
  'detail.looksNow': 'Candela closed it and sends it nothing; it looks again now.',
  'detail.looks': 'Candela closed it and sends it nothing; it looks again in {time}, and as soon as it is plugged in again.',
  'detail.unplugged': 'Reconnecting… waiting for it to be plugged in again.',
  'detail.wait': 'Reconnecting… next try in {n} s.',
  'detail.now': 'Reconnecting… trying now.',
  'detail.failed': 'Stopped after repeated failures.',
  'hint.not_answering': 'Unplug its USB cable, or switch the PC fully off, to reset it.',
  'hint.failed': 'Reconnect it to try again.',
  'said.start': 'start failed: {why}',
  'said.fans': 'fan control: {why}',
  'said.givenUp': 'it failed again each time it was opened ({n} times in a row): {why}',
  'said.crashes': 'its driver crashed {n} times in a row: {why}',
  'said.crash': 'its driver crashed: {why}',
  'said.busLost': 'Candela opened its bus afresh {n} times, and it is still lost: {why}. Look for devices again to retry.',
  'said.busAgain': '{why}; not found when its bus was opened afresh; Candela tries again in {time}',
  'said.bus': '{why}; Candela opens its bus afresh in {time}',
  'said.still': 'still failing after {n} restarts: {why}',
  'said.reopened': 'reconnecting: opened afresh',
  'said.corsair': 'timed out waiting for the device. The controller takes no commands. If iCUE or another program that drives Corsair devices runs, close it (Settings › This PC lists them). If none does, the controller may have hung: unplug its USB cable (or switch the PC off at the wall) and plug it in again',
  'said.icue': 'timed out waiting for the device. iCUE runs ({apps}) and sends this controller commands too, which can keep it from answering Candela: close iCUE and its services (Settings › This PC can stop them), then turn the device off and on in Candela. If it still takes no commands, unplug its USB cable (or switch the PC off at the wall) and plug it in again',
  'said.hubResetting': "It stopped answering at {at}; Candela resets its USB connection.",
  'said.hubReset': "It stopped answering at {at}; its USB connection was reset, and Candela opens it again.",
  'said.hubAsk': "{why} It stopped at {at}: Reset starts its USB connection again.",
  'said.hubFailed': "{why} It stopped at {at}, and Candela couldn't reset its USB connection: {whyNot}.",
  'said.hubLeft': "{why} It stopped at {at}. Candela reset it {n} times in the last hour and leaves it now.",
  'said.hubAgain': "stopped answering at {at}, {why}, works again",
  'said.portReset': "USB port reset",
  'said.deviceRestarted': "USB device restarted",
  'said.savingOn': "{why} Its USB power saving is on, which can cause this: turn it off on this page.",
  'said.savingLater': "{why} Its USB power settings changed after it last started: they apply once it is plugged in again or the PC restarts.",
  'said.nodeHung': "The {what} stopped answering. Unplug its USB cable or switch the PC fully off (it's powered over SATA) to reset it. Close iCUE if it runs.",
  'said.lt100Hung': "The {what} stopped answering. Unplug its USB cable and its power to reset it. Close iCUE if it runs.",
  'said.disconnected': 'device disconnected',
  'said.timeout': 'timed out waiting for the device',
  'said.notRunning': 'the device is not running',
  'said.notRunningWhy': 'the device is not running: {why}',
  'said.notFound': "the device isn't found",
  'said.handedBack': 'the device is handed back',
  'said.disabled': 'the device is disabled',
  'said.lightingHandedBack': "its lighting is handed back: the card's own control runs it",
  'said.notLeft': "it couldn't be left at its exit setting and may still run at the last speed Candela set",
  'said.leftTo': '{app} runs, so the fan is left to it',
  'said.gpuGone': "the graphics card isn't there any more",
  'said.lostCurve': 'it follows the curve {name}, which no longer exists',
  'said.lostCurves': 'it follows the curves {names}, which no longer exist',
  'said.noValueFrom': 'no value from {names}: it follows its other sensors meanwhile',
  'said.io': 'I/O error: {why}',
  'said.protocol': 'protocol error: {why}',
  'said.unsupported': 'not supported: {why}',
  'battery.at': 'Battery {percent} %',
  'battery.charging': 'Battery {percent} %, charging',
  'battery.chargingUnknown': 'Battery charging',
  'handed.back': 'Handed back',
  'handed.backAt': 'Handed back at {time}',
  'handed.capture': 'Handed back for a capture',
  'handed.captureAt': 'Handed back at {time} for a capture',
  'handed.app': 'Handed to {app} while it runs',
  'handed.appAt': 'Handed to {app} at {time} while it runs',
  'handed.with': '{text}, with {names}',
  'handed.untilTaken': '{text}. Candela opens it again when you take it back.',
  'handed.untilCloses': '{text}. Candela takes it back when {app} closes.',
});

/**
 * The USB vendor and product id in a device id ("lianli_aio:0416:7391:…"), lower
 * case, or null.
 * @param {string} id
 * @returns {[string, string] | null}
 */
export function vidPidOf(id) {
  const m = String(id).match(/(?:^|[:_\-/])([0-9a-f]{4})[:_\-/]([0-9a-f]{4})(?:$|[:_\-/])/i);
  return m ? [m[1].toLowerCase(), m[2].toLowerCase()] : null;
}

/**
 * A device's battery as text ("Battery 76 %, charging"), from its `battery` field
 * (`{percent, charging}`, `percent` null while it charges at a level that can't be told);
 * null for devices without one, or before it is read.
 * @param {Record<string, any> | null | undefined} d
 */
export function batteryText(d) {
  const b = d?.battery;
  if (isObj(b) && typeof b.percent === 'number') return t(b.charging ? 'battery.charging' : 'battery.at', { percent: Math.round(b.percent) });
  // Charging at a level the device can't tell now.
  if (isObj(b) && b.percent === null && b.charging === true) return t('battery.chargingUnknown');
  return null;
}

/**
 * @typedef {object} Health
 * @property {'reconnecting' | 'failed' | 'not_answering'} health
 * @property {string} label  A word or two for a badge ("Reconnecting").
 * @property {'warn' | 'bad'} kind
 * @property {string} short  The line a device card has room for.
 * @property {string} detail  A sentence for the device's page.
 * @property {string} [hint]  What the user can do about it, when there is something.
 */

/** A wait in seconds as words: "40 s", "2 min", "10 min". @param {number} s */
function waitText(s) {
  return s < 90 ? `${Math.max(1, Math.round(s))} s` : `${Math.round(s / 60)} min`;
}

/**
 * What a device's connection needs said, from `status.health` (`GET /api/devices`
 * and the live status): reconnecting (with the countdown to the next try, or
 * waiting to be plugged in again), given up, or not answering (it stopped taking
 * commands and needs a reset; its `error` says how). Null while it is connected or
 * turned off (and from older services), when the state says enough.
 * @param {Record<string, any> | null | undefined} status
 * @returns {Health | null}
 */
export function healthOf(status) {
  if (!isObj(status)) return null;
  const wait = typeof status.retry_in_s === 'number' && Number.isFinite(status.retry_in_s) ? Math.max(0, status.retry_in_s) : null;
  if (status.health === 'not_answering') {
    return {
      health: 'not_answering', label: t('label.not_answering'), kind: 'bad',
      short: t('short.not_answering'),
      detail: wait === null || wait < 1 ? t('detail.looksNow') : t('detail.looks', { time: waitText(wait) }),
      hint: t('hint.not_answering'),
    };
  }
  if (status.health === 'reconnecting') {
    const n = wait === null ? null : Math.ceil(wait);
    const [short, detail] = n === null ? [t('short.unplugged'), t('detail.unplugged')]
      : n ? [t('short.wait', { n }), t('detail.wait', { n })] : [t('short.now'), t('detail.now')];
    return { health: 'reconnecting', label: t('label.reconnecting'), kind: 'warn', short, detail };
  }
  if (status.health === 'failed') {
    // Its driver kept crashing, or it failed again each time it was opened.
    return { health: 'failed', label: t('label.failed'), kind: 'bad', short: t('short.failed'), detail: t('detail.failed'), hint: t('hint.failed') };
  }
  return null;
}

/**
 * What went wrong with a device or one of its fan channels (`error` in
 * `GET /api/devices` and `GET /api/fans`), in the language on show. A driver's own
 * sentence, or Windows' own, stays as it is.
 * @param {unknown} error
 */
export const deviceError = (error) => said('shell.device', 'said.', String(error ?? ''));

/**
 * The output curve a device's `output` (`{gamma, dither}`) chooses: `srgb` (the
 * default), `linear`, or `custom` with its gamma (1.0 to 3.0).
 * @param {unknown} output
 * @returns {{ kind: 'srgb' | 'linear' | 'custom', gamma: number, dither: boolean }}
 */
export function outputCurveOf(output) {
  const o = isObj(output) ? output : {};
  const dither = o.dither === true;
  if (typeof o.gamma === 'number' && Number.isFinite(o.gamma)) return { kind: 'custom', gamma: clamp(o.gamma, 1, 3), dither };
  return { kind: o.gamma === 'linear' ? 'linear' : 'srgb', gamma: 2.2, dither };
}

/**
 * The `output` to send for a choice (see {@link outputCurveOf}).
 * @param {{ kind: string, gamma: number, dither: boolean }} c
 */
export function outputCurveBody(c) {
  const gamma = c.kind === 'custom' ? Math.round(clamp(c.gamma, 1, 3) * 100) / 100 : c.kind === 'linear' ? 'linear' : 'srgb';
  return { gamma, dither: !!c.dither };
}

/**
 * How a device's setup takes a whole number (fans on a port, LEDs on a
 * plug): `count`, its few values as buttons (at most seven, 0 to 6); `stepper`,
 * a number with − and + (up to 17 values); `slider` for a longer range, as any
 * other number. '' for an option that isn't a whole number.
 * @param {{ type?: unknown, min?: unknown, max?: unknown, step?: unknown }} o
 * @returns {'count' | 'stepper' | 'slider' | ''}
 */
export function countControl(o) {
  if (o?.type !== 'number') return '';
  const min = Number(o.min ?? 0), max = Number(o.max ?? 1);
  const whole = Number.isInteger(min) && Number.isInteger(max) && (o.step == null || Number(o.step) === 1);
  if (!whole || max <= min) return 'slider';
  if (max - min <= 6) return 'count';
  if (max - min <= 16) return 'stepper';
  return 'slider';
}

/**
 * @typedef {object} Member  A device or a screen Candela lets go of with another.
 * @property {string} id
 * @property {string} name
 * @property {'device' | 'screen'} kind
 */

/**
 * @typedef {object} HandBack  How a device or screen was handed back.
 * @property {string} since  When (RFC 3339).
 * @property {'user' | 'capture' | 'app'} by  On the Devices page, for a capture, or
 *   to a lighting program while it runs (its choice in Settings).
 * @property {string} app  That program ("iCUE"), for `by` "app"; else ''.
 * @property {Member[]} with  What went with it, on the same hardware.
 */

/**
 * The devices and screens in a list from the service.
 * @param {unknown} list
 * @returns {Member[]}
 */
export function membersOf(list) {
  return (Array.isArray(list) ? list : [])
    .filter((m) => isObj(m) && typeof m.id === 'string' && m.id)
    .map((m) => ({ id: m.id, name: typeof m.name === 'string' && m.name ? m.name : m.id, kind: m.kind === 'screen' ? 'screen' : 'device' }));
}

/**
 * A device's or screen's hand-back, from its `handed_back` (`GET /api/devices`,
 * `GET /api/lcds`); null while Candela drives it or it is turned off, and from
 * older services.
 * @param {Record<string, any> | null | undefined} x
 * @returns {HandBack | null}
 */
export function handBackOf(x) {
  const hb = x?.handed_back;
  if (!isObj(hb)) return null;
  const app = hb.by === 'app' && typeof hb.app === 'string' ? hb.app : '';
  const by = hb.by === 'capture' ? 'capture' : app ? 'app' : 'user';
  return { since: typeof hb.since === 'string' ? hb.since : '', by, app, with: membersOf(hb.with) };
}

/**
 * When something was handed back: the time today ("15:30"), else the day too
 * ("11 Dec, 15:30"); '' for a time that doesn't read.
 * @param {string} iso
 * @param {Date} [now]
 */
export function sinceText(iso, now = new Date()) {
  const d = new Date(iso);
  if (!iso || Number.isNaN(d.getTime())) return '';
  const time = formatTime(d);
  return d.toDateString() === now.toDateString() ? time : `${formatDate(d, { day: 'numeric', month: 'short' })}, ${time}`;
}

/**
 * The sentence for a handed-back device or screen: "Handed back at 15:30 for a
 * capture, with Galahad II LCD screen. Candela opens it again when you take it
 * back."
 * @param {HandBack} hb
 * @param {Date} [now]
 */
export function handBackText(hb, now) {
  const at = sinceText(hb.since, now);
  const how = hb.by === 'app' ? t(at ? 'handed.appAt' : 'handed.app', { app: hb.app, time: at })
    : hb.by === 'capture' ? t(at ? 'handed.captureAt' : 'handed.capture', { time: at }) : t(at ? 'handed.backAt' : 'handed.back', { time: at });
  const text = hb.with.length ? t('handed.with', { text: how, names: listText(hb.with.map((m) => m.name)) }) : how;
  return hb.by === 'app' ? t('handed.untilCloses', { text, app: hb.app }) : t('handed.untilTaken', { text });
}

/**
 * @typedef {object} HandTo  What a device does while another lighting program runs.
 * @property {string} app  The program it goes to (''; Candela keeps it).
 * @property {string[]} parts  Only these parts (a memory kit's sticks); none: all of it.
 * @property {string[]} apps  The programs it can go to.
 * @property {string[]} left  Its parts left to the program now, because it runs.
 */

/**
 * A device's choice for other lighting programs, from its `hand_to`,
 * `hand_to_apps` and `left_to_app` (`GET /api/devices`); older services offer none.
 * @param {Record<string, any> | null | undefined} d
 * @returns {HandTo}
 */
export function handToOf(d) {
  const h = isObj(d?.hand_to) ? d.hand_to : {};
  const strings = (/** @type {unknown} */ l) => (Array.isArray(l) ? l.filter((x) => typeof x === 'string' && x) : []);
  return {
    app: typeof h.app === 'string' ? h.app : '',
    parts: strings(h.parts),
    apps: strings(d?.hand_to_apps),
    left: strings(d?.left_to_app),
  };
}

/** The option key of a part's "Lit by" (`s19_lit_by`). @param {string} part */
export const litByKey = (part) => `${part}_lit_by`;

/**
 * A memory kit's sticks that can each be left to another program: their "Lit by"
 * options (`{part}_lit_by`, in the group "use"), with the stick's id and name.
 * @param {Record<string, any> | null | undefined} d
 * @returns {{ part: string, name: string, option: Record<string, any> }[]}
 */
export function litByParts(d) {
  return (Array.isArray(d?.options) ? d.options : [])
    .filter((o) => isObj(o) && o.group === 'use' && typeof o.key === 'string' && o.key.endsWith('_lit_by'))
    .map((o) => {
      const part = o.key.slice(0, -'_lit_by'.length);
      const label = typeof o.label === 'string' ? o.label : '';
      return { part, name: label.includes(': ') ? label.slice(0, label.lastIndexOf(': ')) : part, option: o };
    });
}

/** The texts of a list of `{text}` items (fans, followers), the empty ones left out. */
const textsOf = (list) => (Array.isArray(list) ? list : []).filter((f) => isObj(f) && typeof f.text === 'string' && f.text);

/**
 * What handing back does, from a plan (`GET /api/devices/{id}/hand_back`, `GET
 * /api/lcds/{id}/hand_back`, or the answer of a 409 that wants a confirmation):
 * what goes with it, what each fan does meanwhile (its own, and those elsewhere
 * that follow its sensors), what else to know (a graphics card's fans Candela
 * keeps), and whether the user confirms first (a fan that nothing else sets would
 * stay at a speed).
 * @param {Record<string, any> | null | undefined} plan
 * @returns {{ others: Member[], fans: { text: string, alone: boolean }[], following: string[], notes: string[], confirm: boolean }}
 */
export function handBackPlan(plan) {
  const p = isObj(plan) ? plan : {};
  const kind = p.kind === 'screen' ? 'screen' : 'device';
  const others = membersOf(p.together).filter((m) => !(m.id === p.id && m.kind === kind));
  const fans = textsOf(p.fans).map((f) => ({ text: f.text, alone: f.can_hand_back === false }));
  const following = textsOf(p.following).map((f) => f.text);
  const notes = (Array.isArray(p.notes) ? p.notes : []).filter((n) => typeof n === 'string' && n);
  return { others, fans, following, notes, confirm: p.confirm === true || p.needs_confirm === true };
}

/**
 * Whether a screen is hardware that can be handed back: a dashboard window
 * (`source: "window"`) is a window on this PC, with nothing to hand back.
 * @param {Record<string, any> | null | undefined} lcd
 */
export function screenCanHandBack(lcd) {
  return isObj(lcd) && lcd.source !== 'window';
}

/**
 * Whether the screens' hand-backs in a live status (`screens_handed_back`: the ids
 * of those handed back now) differ from the screen list loaded (each with its
 * `handed_back`), so it is fetched again. False when either is missing.
 * @param {unknown} handedIds
 * @param {unknown} lcds
 */
export function screenHandBacksChanged(handedIds, lcds) {
  if (!Array.isArray(handedIds) || !Array.isArray(lcds)) return false;
  const ids = new Set(handedIds);
  const listed = lcds.filter(isObj);
  return listed.some((l) => isObj(l.handed_back) !== ids.has(l.id))
    || handedIds.some((id) => !listed.some((l) => l.id === id));
}

/**
 * The tries at the ASUS motherboard panel's picture while it has none
 * (`status.tries` of `GET /api/lcds`), or null: also while it is turned off,
 * handed back or being flashed.
 * @param {any} l
 * @returns {{ count: number, limit: number, stopped: boolean, reason: string } | null}
 */
export function screenTries(l) {
  if (!l?.enabled || l.device_off || l.status?.flashing || handBackOf(l)) return null;
  return isObj(l.status?.tries) ? l.status.tries : null;
}

/**
 * What a screen can't show now though the user chose it: its entry of
 * `unavailable_modes` (`GET /api/lcds`), or null when all is well or nothing is
 * shown anyway (turned off, handed back).
 * @param {any} l
 * @returns {{ mode: string, needs: string, text?: string | null, max_fps?: number | null, default_fps?: number | null } | null}
 */
export function screenNeeds(l) {
  if (!l?.enabled || l.device_off || handBackOf(l)) return null;
  return (Array.isArray(l.unavailable_modes) ? l.unavailable_modes : []).find((/** @type {any} */ u) => u?.mode === l.settings?.mode) || null;
}

/**
 * The devices the Devices page's "Found …" notes no longer name, as this browser
 * keeps them: a short string each, `off:` for one whose module is off (its module's
 * id, maker and name) and `exp:` for one whose drivers are experimental (its name).
 */
export const foundKey = {
  /** @param {{ module?: string, vendor?: string | null, name?: string }} f */
  off: (f) => `off:${f.module ?? ''}|${f.vendor ?? ''}|${f.name ?? ''}`,
  /** @param {string} name */
  exp: (name) => `exp:${name}`,
};

/** At most this many are kept; the oldest go first. */
export const FOUND_KEPT = 300;

/**
 * The list kept after `keys` are put away too: each once, the newest last, at most
 * `max`.
 * @param {unknown} kept  What was kept (anything: it comes from the browser's storage).
 * @param {string[]} keys @param {number} [max]
 * @returns {string[]}
 */
export function putAway(kept, keys, max = FOUND_KEPT) {
  const old = Array.isArray(kept) ? kept.filter((k) => typeof k === 'string' && !keys.includes(k)) : [];
  return [...old, ...new Set(keys)].slice(-max);
}

/**
 * What a note still names: those of `found` whose key isn't kept.
 * @template T @param {T[]} found @param {unknown} kept @param {(f: T) => string} keyOf
 * @returns {T[]}
 */
export function stillNamed(found, kept, keyOf) {
  const away = new Set(Array.isArray(kept) ? kept : []);
  return found.filter((f) => !away.has(keyOf(f)));
}
