// @ts-check
// The Profiles page's logic (no DOM; pages/profiles.js, docs/develop/website.md, "The pages"): the
// page's addresses, the order of the tiles, what a tile's places say, which automatic rule is in
// effect and why the running profile runs, the rules as the page shows and saves them, and new
// names.
//
// The contracts: `GET /api/profiles` (`active`, `selected`, `auto`, `auto_index`,
// `summary`) as the shell keeps it in `store.profile` and `store.profileSummary`,
// and `games.auto_profiles` of `GET /api/settings` (docs/develop/api/profiles.md).

import { isObj, enc } from './util.js';
import { cleanRule, DAYS, dayId, deviceName, ruleIssue } from './schedule.js';

/** The address of the rules. A profile of that name is at `#/profiles/profile/automatic`. */
export const AUTO_TAB = 'automatic';

/** A profile's address (its side sheet). @param {string} name */
export const profileHref = (name) => (name === AUTO_TAB ? `#/profiles/profile/${enc(name)}` : `#/profiles/${enc(name)}`);

/**
 * What an address after `#/profiles/` shows: the profile whose sheet is open
 * ('' none) and whether it names the rules.
 * @param {string[]} rest
 * @returns {{ name: string, rules: boolean }}
 */
export function profilesRoute(rest) {
  if (rest[0] === AUTO_TAB && rest.length === 1) return { name: '', rules: true };
  if (rest[0] === 'profile' && rest.length >= 2) return { name: rest[1], rules: false };
  return { name: rest[0] || '', rules: false };
}

/** The tiles' order: the running profile first, the others as the service lists them. @param {string[]} names @param {string | null | undefined} active */
export function tileOrder(names, active) {
  return active && names.includes(active) ? [active, ...names.filter((n) => n !== active)] : [...names];
}

/** A program name as the rules compare it: lowercase, without `.exe`. @param {unknown} s */
export const normProc = (s) => String(s ?? '').trim().toLowerCase().replace(/\.exe$/, '');

/** A rule's days, as the service writes them and in the week's order. @param {any} time @returns {string[]} */
export function dayIds(time) {
  const order = DAYS.map((d) => d[0]);
  const ids = [...new Set((Array.isArray(time?.days) ? time.days : []).map(dayId).filter(Boolean))];
  return /** @type {string[]} */ (ids).sort((a, b) => order.indexOf(a) - order.indexOf(b));
}

/**
 * The days of a time window by kind: every day (none chosen, or all), weekdays,
 * weekends, or some (`days` then lists them).
 * @param {any} time
 * @returns {{ kind: 'every' | 'weekdays' | 'weekends' | 'some', days: string[] }}
 */
export function daysOf(time) {
  const days = dayIds(time);
  if (!days.length || days.length === 7) return { kind: 'every', days: [] };
  if (days.join() === 'mon,tue,wed,thu,fri') return { kind: 'weekdays', days };
  if (days.join() === 'sat,sun') return { kind: 'weekends', days };
  return { kind: 'some', days };
}

/** A time window's span: "22:00–07:00" ('' without one). @param {any} time */
export const spanOf = (time) => (isObj(time) ? `${time.from || '?'}–${time.to || '?'}` : '');

/** Whether rule `r` is the rule `auto` describes (`auto` of `GET /api/profiles`). @param {any} r @param {any} auto */
export function isRule(r, auto) {
  if (!isObj(r) || !isObj(auto) || r.enabled === false) return false;
  const time = (/** @type {any} */ t) => (isObj(t) ? `${t.from}-${t.to}-${dayIds(t).join()}` : '');
  const more = (/** @type {any} */ x) => [x.fullscreen_game === true, x.microphone === true, x.device?.usb || '', x.private === true].join();
  return normProc(r.process) === normProc(auto.process) && (r.profile || '') === (auto.profile || '') && time(r.time) === time(auto.time) && more(r) === more(auto);
}

/**
 * What a rule waits for besides its time, in the order the page shows it: its
 * program, a full-screen game, its device, the microphone, or that there is more
 * only the PC itself shows (`private`). `met`: whether that is so now (false when
 * not known).
 * @param {any} r
 * @param {{ running?: (process: string) => boolean, now?: any }} [state]  `now` of `GET /api/triggers`.
 * @returns {{ kind: 'process' | 'game' | 'device' | 'microphone' | 'private', text: string, met: boolean }[]}
 */
export function conditionsOf(r, { running, now } = {}) {
  /** @type {{ kind: 'process' | 'game' | 'device' | 'microphone' | 'private', text: string, met: boolean }[]} */
  const out = [];
  const process = String(r?.process || '').trim();
  if (process) out.push({ kind: 'process', text: process, met: !!running?.(process) });
  if (r?.fullscreen_game === true) out.push({ kind: 'game', text: '', met: now?.fullscreen_game === true });
  if (deviceName(r)) out.push({ kind: 'device', text: deviceName(r), met: Array.isArray(now?.devices) && now.devices.includes(r.device.usb) });
  if (r?.microphone === true) out.push({ kind: 'microphone', text: '', met: now?.microphone === true });
  if (r?.private === true) out.push({ kind: 'private', text: '', met: false });
  return out;
}

/** Whether a rule is saved: one that is complete (lib/schedule.js, ruleIssue). @param {any} r */
export const isSaved = (r) => !ruleIssue(r);

/** The rules as saved: the complete ones, tidy. @param {any[]} rules */
export const savedRules = (rules) => rules.filter(isSaved).map(cleanRule);

/**
 * The place on the page of the rule in effect, or -1: by `auto_index` (its place
 * among the saved rules) when the service says it and the rule there is that
 * rule, else the first that is. An alert's rule is none of them.
 * @param {any[]} rules  As on the page (an incomplete one isn't saved).
 * @param {{ auto?: any, autoIndex?: number | null }} profile  `store.profile`.
 */
export function ruleInEffect(rules, profile) {
  const auto = profile?.auto;
  if (!isObj(auto) || typeof auto.alert === 'string') return -1;
  if (Number.isInteger(profile.autoIndex)) {
    let k = -1;
    const at = rules.findIndex((r) => isSaved(r) && ++k === profile.autoIndex);
    if (at >= 0 && isRule(rules[at], auto)) return at;
  }
  return rules.findIndex((r) => isRule(r, auto));
}

/**
 * A rule's mark: `now` while it chooses the profile that runs; `held` while it
 * applies but the profile chosen by hand runs (until it stops applying); `pauses`
 * while it applies with no profile to run (none, or one that is gone): it only
 * pauses its devices; '' otherwise.
 * @param {any[]} rules @param {number} i
 * @param {{ active?: string | null, auto?: any, autoIndex?: number | null }} profile
 * @param {string[]} names  The profiles there are.
 * @returns {'now' | 'held' | 'pauses' | ''}
 */
export function ruleMark(rules, i, profile, names) {
  if (i < 0 || ruleInEffect(rules, profile) !== i) return '';
  const want = profile.auto.profile || '';
  if (!want || !names.includes(want)) return 'pauses';
  return profile.active === want ? 'now' : 'held';
}

/**
 * What chooses profile `name`, for its tile: the rule in effect when it names
 * it, else its first rule that is on, else its first; null when no rule names
 * it. `count`: the rules that name it; `on`: whether one of them is on.
 * @param {any[]} rules @param {string} name @param {number} inEffect  ruleInEffect's answer
 */
export function chooserOf(rules, name, inEffect) {
  const mine = rules.map((r, i) => ({ r, i })).filter(({ r }) => isObj(r) && r.profile === name);
  if (!mine.length) return null;
  const pick = mine.find(({ i }) => i === inEffect) || mine.find(({ r }) => r.enabled !== false) || mine[0];
  return { index: pick.i, rule: pick.r, count: mine.length, on: mine.some(({ r }) => r.enabled !== false) };
}

/**
 * Why profile `name` runs, or what it is: one answer for its tile and its sheet.
 * - `running` by `rule` (`index` on the page; -1 when it isn't among them),
 *   `alert` (`alert`: its name), `choice` (chosen by hand while rule `index`
 *   applies for another profile) or '' (chosen by hand, no rule applies);
 * - `choice`: the profile chosen by hand, which comes back when the rule that
 *   runs another stops applying;
 * - '' anything else.
 * @param {string} name @param {any[]} rules
 * @param {{ active?: string | null, selected?: string | null, auto?: any, autoIndex?: number | null }} profile
 * @returns {{ kind: 'running' | 'choice' | '', by?: 'rule' | 'alert' | 'choice' | '', index?: number, alert?: string }}
 */
export function stateOf(name, rules, profile) {
  const { active, selected } = profile;
  const auto = isObj(profile.auto) ? profile.auto : null;
  const at = ruleInEffect(rules, profile);
  if (name === active) {
    if (auto && auto.profile === name) {
      return typeof auto.alert === 'string' ? { kind: 'running', by: 'alert', alert: auto.alert } : { kind: 'running', by: 'rule', index: at };
    }
    // A rule that only pauses devices chooses no profile: it isn't overridden.
    if (auto?.profile) return { kind: 'running', by: 'choice', index: at };
    return { kind: 'running', by: '' };
  }
  if (name === selected && auto && auto.profile === active) return { kind: 'choice' };
  return { kind: '' };
}

/**
 * What a profile sets, from its `summary` (`GET /api/profiles`): the layers that
 * are on (its own and its devices'), their names top first, the reactions, the
 * fan channels and the graphics cards it sets. Null while not known.
 * @param {any} s
 */
export function slotsOf(s) {
  if (!isObj(s)) return null;
  const list = (/** @type {unknown} */ v) => (Array.isArray(v) ? v.filter(isObj) : []);
  const count = (/** @type {unknown} */ v) => (Number.isFinite(Number(v)) ? Math.max(0, Math.round(Number(v))) : 0);
  const layers = list(s.layers);
  const own = list(s.own_layers);
  return {
    layers: layers.length + own.length,
    /** The linked layers, top first (as the Lighting page lists them). */
    top: layers.slice().reverse(),
    own: own.slice().reverse(),
    ownDevices: count(s.own_devices),
    reactions: count(s.reactions),
    fans: count(s.fans),
    gpu: count(s.gpu),
  };
}

/**
 * Moves the item at `from` to `to` (both places in `list`): a new list.
 * @template T @param {T[]} list @param {number} from @param {number} to
 */
export function moveRule(list, from, to) {
  if (from === to || from < 0 || to < 0 || from >= list.length || to >= list.length) return list;
  const out = [...list];
  const [it] = out.splice(from, 1);
  out.splice(to, 0, it);
  return out;
}

/**
 * What is wrong with a new profile name, or null: none, too long (as the
 * service takes them: 1 to 64 characters, trimmed), or another profile's.
 * @param {string} name @param {string[]} names @param {string} [own]  Its name now (a rename).
 * @returns {'empty' | 'long' | 'taken' | null}
 */
export function nameIssue(name, names, own = '') {
  const v = String(name ?? '').trim();
  if (!v) return 'empty';
  if ([...v].length > 64) return 'long';
  if (v !== own && names.includes(v)) return 'taken';
  return null;
}

/** `base`, or `base 2`, `base 3`… : the first no profile has. @param {string} base @param {string[]} names */
export function uniqueName(base, names) {
  let n = base;
  for (let i = 2; names.includes(n); i++) n = `${base} ${i}`;
  return n;
}
