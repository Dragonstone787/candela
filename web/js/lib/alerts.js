// @ts-check
// Calculated sensors and alerts in words, for the Sensors page and the alert
// notices (no DOM).

import { isObj, num } from './util.js';
import { fmtNum, listText } from './format.js';
import { messages } from './i18n.js';

const t = messages('monitor.alert-words', {
  difference: 'Difference',
  differenceHelp: 'One sensor minus another. Coolant minus room temperature is the usual target for a water loop: it holds whatever the weather.',
  offset: 'Offset',
  offsetHelp: 'A sensor plus a number, for one that reads too high or too low.',
  overTime: 'Average over time',
  overTimeHelp: 'A sensor’s average over the last seconds, so short spikes don’t make the fans jump.',
  max: 'Highest',
  maxHelp: 'The highest of several sensors.',
  min: 'Lowest',
  minHelp: 'The lowest of several sensors.',
  average: 'Average',
  averageHelp: 'The average of several sensors.',
  averageOver: '{a}, average over {time}',
  highestOf: 'Highest of {list}',
  lowestOf: 'Lowest of {list}',
  averageOf: 'Average of {list}',
  'when.above': 'A sensor goes above a limit',
  'when.below': 'A sensor goes below a limit',
  'when.lost': 'A sensor has no value',
  'when.stalled': 'A fan or pump stops',
  'when.no_control': 'A fan or pump can’t be controlled',
  'when.slower': 'A fan runs slower than measured',
  'when.critical': 'A part gets critically hot',
  'when.danger': 'A device warns of danger',
  wireviewFault: 'The WireView reports a fault',
  pinAbove: 'A 12V pin of the graphics card above {limit}',
  pinIdle: 'A 12V pin of the graphics card without current while the others carry much',
  driveAbove: 'A drive above {limit} of its temperature limit',
  driveHealth: 'A drive reports bad health',
  volumeFull: 'A volume more than {limit} full',
  batteryBelow: 'The battery of a wireless device below {limit}',
  held: '{text} for {time}',
  aSensor: 'a sensor',
  above: '{sig} above {limit}',
  below: '{sig} below {limit}',
  noValue: '{sig} has no value',
  fanOrPump: 'A fan or pump',
  stops: '{fan} stops',
  slower: '{fan} runs slower than measured',
  noControl: '{fan} can’t be controlled',
  notifies: 'Notifies',
  switchesTo: 'Switches to “{profile}”',
  shutsDown: 'Shuts down after {time}',
  sleeps: 'Sleeps after {time}',
  'what.started': 'Started',
  'what.ended': 'Ended',
  'what.countdown': 'Countdown',
  'what.stopped': 'Countdown stopped',
  'what.cancelled': 'Cancelled',
  'what.shutdown': 'Shut down',
  'what.suspend': 'Sleep',
  'what.failed': 'Failed',
  'what.waiting': 'Waiting for a screen',
  'what.still_on': 'Still on',
});

/**
 * The kinds of calculated sensors: how many sensors each takes and what it does.
 * @type {ReadonlyArray<{ value: string, label: string, help: string, min: number, max: number }>}
 */
export const CALC_KINDS = Object.freeze([
  { value: 'difference', get label() { return t('difference'); }, min: 2, max: 2,
    get help() { return t('differenceHelp'); } },
  { value: 'offset', get label() { return t('offset'); }, min: 1, max: 1, get help() { return t('offsetHelp'); } },
  { value: 'moving_average', get label() { return t('overTime'); }, min: 1, max: 1,
    get help() { return t('overTimeHelp'); } },
  { value: 'max', get label() { return t('max'); }, min: 2, max: 8, get help() { return t('maxHelp'); } },
  { value: 'min', get label() { return t('min'); }, min: 2, max: 8, get help() { return t('minHelp'); } },
  { value: 'average', get label() { return t('average'); }, min: 2, max: 8, get help() { return t('averageHelp'); } },
]);

/** A kind of calculated sensor by its value (a difference if unknown). @param {unknown} kind */
export const calcKind = (kind) => CALC_KINDS.find((k) => k.value === kind) || CALC_KINDS[0];

/** "45 s", "2 min", "1 min 30 s" @param {unknown} seconds */
export function secondsText(seconds) {
  const s = Math.max(0, Math.round(num(seconds)));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  return s % 60 ? `${m} min ${s % 60} s` : `${m} min`;
}

/** A countdown's time left: "0:45", "10:00". @param {unknown} seconds */
export function countdownText(seconds) {
  const s = Math.max(0, Math.ceil(num(seconds)));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

/** "a", "a or b", "a, b or c" @param {string[]} items */
export const orText = (items) => listText(items, 'disjunction');

/**
 * A calculated sensor's formula in words: "Coolant − Room", "CPU + 2.5",
 * "CPU, average over 30 s", "Highest of CPU and GPU".
 * @param {any} c  A calculated sensor (`GET /api/sensors/calculated`).
 * @param {(signal: string) => string} [name]  A signal's name for people.
 */
export function calcFormula(c, name = (s) => s) {
  const inputs = Array.isArray(c?.inputs) ? c.inputs.map((s) => name(String(s))) : [];
  const [a = '?', b = '?'] = inputs;
  switch (c?.kind) {
    case 'difference': return `${a} − ${b}`;
    case 'offset': {
      const o = num(c.offset);
      return `${a} ${o < 0 ? '−' : '+'} ${fmtNum(Math.abs(o), 2)}`;
    }
    case 'moving_average': return t('averageOver', { a, time: secondsText(num(c.window_s, 30)) });
    case 'max': return t('highestOf', { list: listText(inputs) });
    case 'min': return t('lowestOf', { list: listText(inputs) });
    case 'average': return t('averageOf', { list: listText(inputs) });
    default: return listText(inputs);
  }
}

/**
 * The value a calculated sensor would have from the values now, or null when an
 * input has none (as in the service). An average over time shows its sensor's
 * value now: the service averages it once saved.
 * @param {any} c
 * @param {(signal: string) => number | null | undefined} value
 */
export function calcPreview(c, value) {
  const inputs = Array.isArray(c?.inputs) ? c.inputs.filter(Boolean) : [];
  if (inputs.length < calcKind(c?.kind).min) return null;
  const vals = inputs.map((s) => value(s));
  if (vals.some((v) => typeof v !== 'number' || !Number.isFinite(v))) return null;
  const v = /** @type {number[]} */ (vals);
  switch (c.kind) {
    case 'difference': return v[0] - v[1];
    case 'offset': return v[0] + num(c.offset);
    case 'moving_average': return v[0];
    case 'max': return Math.max(...v);
    case 'min': return Math.min(...v);
    case 'average': return v.reduce((x, y) => x + y, 0) / v.length;
    default: return null;
  }
}

/** The conditions an alert can watch, as the editor lists them. */
export const CONDITIONS = Object.freeze([
  { value: 'above', get label() { return t('when.above'); } },
  { value: 'below', get label() { return t('when.below'); } },
  { value: 'lost', get label() { return t('when.lost'); } },
  { value: 'stalled', get label() { return t('when.stalled'); } },
  { value: 'no_control', get label() { return t('when.no_control'); } },
  { value: 'slower', get label() { return t('when.slower'); } },
  { value: 'critical', get label() { return t('when.critical'); } },
  { value: 'danger', get label() { return t('when.danger'); } },
]);

/** Whether a condition watches a sensor. @param {unknown} when */
export const watchesSignal = (when) => when === 'above' || when === 'below' || when === 'lost';

/** Whether a condition watches fans and pumps. @param {unknown} when */
export const watchesChannels = (when) => when === 'stalled' || when === 'no_control' || when === 'slower';

/**
 * An alert's name as it is shown: one Candela offers has its name in the language on
 * the screen, until the user gives it another (`title`; `name` is the one saved).
 * @param {any} r  A rule (`GET /api/alerts`).
 */
export const titleOf = (r) => String(r?.title || r?.name || '');

/**
 * The name to save for one typed as `typed`: the saved one while nobody changed what
 * was shown. @param {any} r  The rule, none for a new one. @param {string} typed
 */
export const nameToSave = (r, typed) => (r && typed.trim() === titleOf(r) ? String(r.name) : typed.trim());

/**
 * Conditions of Candela's own alerts whose signal is a count or a 1, or is named at
 * length: what they mean. @type {Record<string, (limit: string) => string>}
 */
const ABOVE = {
  'wireview.fault': () => t('wireviewFault'),
  'gpu.pin_current_max': (limit) => t('pinAbove', { limit }),
  'gpu.pins_idle': () => t('pinIdle'),
  'disk.temp_load': (limit) => t('driveAbove', { limit }),
  'disk.fault': () => t('driveHealth'),
  'disk.used': (limit) => t('volumeFull', { limit }),
};

/** The same for one below its limit. @type {Record<string, (limit: string) => string>} */
const BELOW = {
  'battery.lowest': (limit) => t('batteryBelow', { limit }),
};

/**
 * An alert's condition in words: "Coolant above 45 °C for 10 s", "Coolant has no
 * value for 1 min", "Pump or Rear fan stops for 5 s", "A fan or pump can’t be
 * controlled for 45 s", "A part gets critically hot".
 * @param {any} r  A rule (`GET /api/alerts`).
 * @param {{ name?: (signal: string) => string, unit?: string, channel?: (ref: any) => string }} [opts]
 */
export function conditionText(r, { name = (s) => s, unit = '', channel = (c) => String(c?.channel || '') } = {}) {
  const text = conditionOnly(r, name, unit, channel);
  return num(r?.for_s) > 0 && text ? t('held', { text, time: secondsText(r.for_s) }) : text;
}

/**
 * The condition without how long it must hold.
 * @param {any} r @param {(signal: string) => string} name @param {string} unit @param {(ref: any) => string} channel
 */
function conditionOnly(r, name, unit, channel) {
  const sig = name(String(r?.signal || '')) || t('aSensor');
  const limit = `${fmtNum(num(r?.limit), 2)}${unit ? ` ${unit}` : ''}`;
  switch (r?.when) {
    case 'above': {
      const own = ABOVE[r.signal];
      return own ? own(limit) : t('above', { sig, limit });
    }
    case 'below': return BELOW[r.signal]?.(limit) ?? t('below', { sig, limit });
    case 'lost': return t('noValue', { sig });
    case 'stalled':
    case 'no_control':
    case 'slower': {
      const list = Array.isArray(r.channels) ? r.channels.map(channel).filter(Boolean) : [];
      const fan = list.length ? orText(list) : t('fanOrPump');
      return r.when === 'stalled' ? t('stops', { fan }) : r.when === 'slower' ? t('slower', { fan }) : t('noControl', { fan });
    }
    case 'critical': return t('when.critical');
    case 'danger': return t('when.danger');
    default: return String(r?.when || '');
  }
}

/**
 * What an alert does, in short phrases: "Notifies", "Switches to “Silent”",
 * "Shuts down after 1 min". None: it only shows on the Alerts tab.
 * @param {any} r
 */
export function actionsText(r) {
  const out = [];
  if (r?.notify) out.push(t('notifies'));
  if (r?.profile) out.push(t('switchesTo', { profile: r.profile }));
  if (r?.power === 'shutdown') out.push(t('shutsDown', { time: secondsText(num(r.countdown_s, 60)) }));
  if (r?.power === 'suspend') out.push(t('sleeps', { time: secondsText(num(r.countdown_s, 60)) }));
  return out;
}

/**
 * A log line's verb: "Started", "Ended", "Countdown", "Cancelled", "Shut down", …
 * @param {unknown} what  `what` of a log entry.
 */
export function logWhat(what) {
  return {
    started: t('what.started'), ended: t('what.ended'), countdown: t('what.countdown'), stopped: t('what.stopped'), cancelled: t('what.cancelled'),
    shutdown: t('what.shutdown'), suspend: t('what.suspend'), failed: t('what.failed'),
    waiting: t('what.waiting'), still_on: t('what.still_on'),
  }[String(what)] || String(what || '');
}

/**
 * The alerts a notice shows: those on now that notify, but not "critically hot"
 * ones while the fans run at full speed (the overheating notice says that
 * already), nor those dismissed.
 * @param {any} live  `alerts` of `GET /api/status` or the live status message.
 * @param {Set<string>} [dismissed]  Ids of alerts dismissed while on.
 */
export function noticeAlerts(live, dismissed = new Set()) {
  const active = isObj(live) && Array.isArray(live.active) ? live.active : [];
  return active.filter((a) => isObj(a) && a.notify && !(a.when === 'critical' && a.full_speed) && !dismissed.has(a.id));
}
