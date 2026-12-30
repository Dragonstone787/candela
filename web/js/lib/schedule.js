// @ts-check
// Automatic profile rules (no DOM): time-of-day windows in words, and why a rule
// applies. The contract is `games.auto_profiles[]` of `GET /api/settings`.

import { isObj } from './util.js';
import { formatList, language, messages } from './i18n.js';

const t = messages('shell.rule', {
  everyDay: 'every day',
  weekdays: 'on weekdays',
  weekends: 'at weekends',
  onDays: 'on {days}',
  between: 'between {from} and {to} {days}',
  overMidnight: 'between {from} and {to} {days} (over midnight)',
  wholeDay: 'for a whole day from {from} {days}',
  // A window whose times can't be read.
  unclear: 'at {from} to {to} {days}',
  // Why a rule applies, after "because".
  running: '{process} is running',
  game: 'a game fills the screen',
  device: '{name} is plugged in',
  microphone: 'the microphone is in use',
  whyTime: '{why} {time}',
  isTime: 'it is {time}',
  ruleTime: 'the rule {time} applies',
  alert: 'the alert “{name}” is on',
  anyRule: 'an automatic rule applies',
  // When it ends, after "until" and "when".
  exits: '{process} exits',
  isClock: 'it is {clock}',
  alertEnds: 'the alert ends',
  ends: 'the rule no longer applies',
  // In a few words.
  gameShort: 'full-screen game',
  microphoneShort: 'microphone',
  alertShort: 'alert “{name}”',
  ruleShort: 'a rule',
});

/** The days a window may start on, as the service writes them, with short and long names. */
export const DAYS = [
  ['mon', 'Mon', 'Monday'], ['tue', 'Tue', 'Tuesday'], ['wed', 'Wed', 'Wednesday'], ['thu', 'Thu', 'Thursday'],
  ['fri', 'Fri', 'Friday'], ['sat', 'Sat', 'Saturday'], ['sun', 'Sun', 'Sunday'],
];

/**
 * A day as the service writes it ("mon"), from any spelling it takes ("Monday",
 * "MON"); null for something else.
 * @param {unknown} d
 */
export function dayId(d) {
  const day = String(d ?? '').trim().toLowerCase();
  const hit = DAYS.find(([id, , long]) => day === id || day === long.toLowerCase());
  return hit ? hit[0] : null;
}

/** A day's short name in the language on show ("Fri"). @param {string} id */
function dayName(id) {
  const i = DAYS.findIndex((d) => d[0] === id);
  // 1 January 2024 was a Monday.
  try { return new Intl.DateTimeFormat(language(), { weekday: 'short', timeZone: 'UTC' }).format(new Date(Date.UTC(2024, 0, 1 + i))); } catch { return DAYS[i][1]; }
}

/**
 * "HH:MM" on the 24-hour clock ("7:05" too), as minutes since midnight; null otherwise.
 * @param {unknown} clock
 */
export function clockMinutes(clock) {
  const m = /^\s*(\d{1,2}):(\d{2})\s*$/.exec(String(clock ?? ''));
  if (!m) return null;
  const h = Number(m[1]), min = Number(m[2]);
  return h < 24 && min < 60 ? h * 60 + min : null;
}

/**
 * The days of a window in words: "every day", "on weekdays", "on Fri and Sat".
 * @param {unknown} days
 */
export function daysText(days) {
  const ids = [...new Set((Array.isArray(days) ? days : []).map(dayId).filter(Boolean))];
  if (!ids.length || ids.length === 7) return t('everyDay');
  const order = DAYS.map((d) => d[0]);
  ids.sort((a, b) => order.indexOf(a) - order.indexOf(b));
  if (ids.join() === 'mon,tue,wed,thu,fri') return t('weekdays');
  if (ids.join() === 'sat,sun') return t('weekends');
  return t('onDays', { days: formatList(ids.map(dayName)) });
}

/**
 * A window in words: "between 18:00 and 23:00 every day", "between 22:00 and
 * 07:00 on Fri and Sat (over midnight)", "for a whole day from 08:00 on Mon".
 * @param {any} time  `{from, to, days}`.
 */
export function windowText(time) {
  if (!isObj(time)) return '';
  const from = clockMinutes(time.from), to = clockMinutes(time.to);
  const days = daysText(time.days);
  if (from === null || to === null) return t('unclear', { from: time.from || '?', to: time.to || '?', days });
  if (from === to) return t('wholeDay', { from: time.from, days });
  return t(to < from ? 'overMidnight' : 'between', { from: time.from, to: time.to, days });
}

/**
 * The alert that chose the profile, if one did (an alert's rule switches the
 * profile while it lasts; see Sensors → Alerts).
 * @param {any} auto
 */
const alertOf = (auto) => (typeof auto?.alert === 'string' ? auto.alert : '');

/** What a rule's device is called: its name, else its ids ('' without one). @param {any} rule */
export const deviceName = (rule) => (isObj(rule?.device) ? String(rule.device.name || rule.device.usb || '').trim() : '');

/**
 * Whether a rule waits for more than a program and a time. For another computer
 * the service says only that it does (`private`), not for what.
 * @param {any} rule
 */
export const hasMore = (rule) => rule?.private === true || rule?.fullscreen_game === true || rule?.microphone === true || !!deviceName(rule);

/**
 * Why an automatic rule applies, for a sentence: "aces.exe is running", "it is
 * between 22:00 and 07:00 every day", "a game fills the screen", or several.
 * @param {any} auto  `auto` of `GET /api/profiles`: the rule that chose the profile.
 */
export function autoReason(auto) {
  if (alertOf(auto)) return t('alert', { name: alertOf(auto) });
  const process = String(auto?.process || '').trim();
  const time = isObj(auto?.time) ? windowText(auto.time) : '';
  const why = formatList([
    process && t('running', { process }),
    auto?.fullscreen_game === true && t('game'),
    deviceName(auto) && t('device', { name: deviceName(auto) }),
    auto?.microphone === true && t('microphone'),
  ].filter((s) => typeof s === 'string' && s !== ''));
  if (why) return time ? t('whyTime', { why, time }) : why;
  if (time) return t(wholeDay(auto.time) ? 'ruleTime' : 'isTime', { time });
  return t('anyRule');
}

/** A window that lasts a whole day (from and to the same). @param {any} time */
const wholeDay = (time) => clockMinutes(time?.from) !== null && clockMinutes(time?.from) === clockMinutes(time?.to);

/**
 * The rule in a few words for a chip: "aces.exe", "22:00–07:00", "aces.exe, 18:00–23:00",
 * "full-screen game".
 * @param {any} auto
 */
export function autoShort(auto) {
  if (alertOf(auto)) return t('alertShort', { name: alertOf(auto) });
  const proc = String(auto?.process || '').trim();
  const span = isObj(auto?.time) ? `${auto.time.from}–${auto.time.to}` : '';
  const more = [auto?.fullscreen_game === true && t('gameShort'), deviceName(auto), auto?.microphone === true && t('microphoneShort')];
  return [proc, ...more, span].filter(Boolean).join(', ') || t('ruleShort');
}

/**
 * When a rule stops applying, for "until …" and "when …": "aces.exe exits", "it
 * is 07:00", or "the rule no longer applies".
 * @param {any} auto
 */
export function autoUntil(auto) {
  if (alertOf(auto)) return t('alertEnds');
  const proc = String(auto?.process || '').trim();
  const time = isObj(auto?.time) ? auto.time : null;
  if (hasMore(auto)) return t('ends');
  if (proc && !time) return t('exits', { process: proc });
  if (time && !proc && clockMinutes(time.to) !== null && !wholeDay(time)) return t('isClock', { clock: time.to });
  return t('ends');
}

/**
 * What keeps a rule from being saved, or null: it needs a process, a time or
 * another condition (`empty`), a readable time (`time`), and a profile to run or devices to
 * pause (`profile`: else it does nothing).
 * @param {any} rule
 * @returns {'empty' | 'time' | 'profile' | null}
 */
export function ruleIssue(rule) {
  const proc = String(rule?.process || '').trim().replace(/\.exe$/i, '');
  const time = isObj(rule?.time) ? rule.time : null;
  if (!proc && !time && !hasMore(rule)) return 'empty';
  if (time && (clockMinutes(time.from) === null || clockMinutes(time.to) === null)) return 'time';
  if (!rule?.profile && !(Array.isArray(rule?.pause_devices) && rule.pause_devices.length)) return 'profile';
  return null;
}

/**
 * A rule as saved: the process trimmed, a time only when set, with known days only,
 * and the other conditions only when set.
 * @param {any} rule
 */
export function cleanRule(rule) {
  const out = { ...rule, enabled: rule?.enabled !== false, process: String(rule?.process || '').trim(), pause_devices: Array.isArray(rule?.pause_devices) ? rule.pause_devices : [] };
  if (isObj(rule?.time)) {
    const order = DAYS.map((d) => d[0]);
    const days = [...new Set((Array.isArray(rule.time.days) ? rule.time.days : []).map(dayId).filter(Boolean))]
      .sort((a, b) => order.indexOf(a) - order.indexOf(b));
    out.time = { from: String(rule.time.from).trim(), to: String(rule.time.to).trim(), ...(days.length && days.length < 7 ? { days } : {}) };
  } else delete out.time;
  for (const k of ['fullscreen_game', 'microphone']) if (out[k] !== true) delete out[k];
  // Whether the program is a game: only with a program.
  if (!out.process || typeof out.game !== 'boolean') delete out.game;
  if (isObj(rule?.device) && rule.device.usb) out.device = { usb: rule.device.usb, ...(rule.device.name ? { name: rule.device.name } : {}) };
  else delete out.device;
  return out;
}
