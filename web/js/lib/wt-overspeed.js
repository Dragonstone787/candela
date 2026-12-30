// @ts-check
// War Thunder's overspeed warning in words (no DOM): the aircraft flown with its
// speed limits, how close it is to them, and where the limits come from, from the
// `info` War Thunder's status carries (`GET /api/games`, see docs/develop/api/games.md).

import { fmtNum } from './format.js';
import { language, messages } from './i18n.js';
import { isObj } from './util.js';

const tr = messages('games.limits', {
  range: '{from} to {to}',
  limits: '{ias} IAS, Mach {mach}',
  sweepLimits: '{ias} km/h IAS, Mach {mach} by wing sweep',
  nearIas: '{ias} IAS: {share} of its airspeed limit (Mach {mach}: {machShare})',
  nearMach: 'Mach {mach}: {share} of its Mach limit ({ias} IAS: {iasShare})',
  speedFrom: 'Limits of {n} aircraft from {file}',
  gFrom: 'G limits of {n} aircraft from {file}',
  speedStarts: 'Starts at {on} % of the nearer limit, ends below {off} %.',
  gStarts: 'Starts at {on} % of what the wings take, ends below {off} %.',
  gLimits: '{from} to {to} with the fuel left',
  pulling: '{g}: {share} of the {limit} its wings take pulling',
  pushing: '{g}: {share} of the {limit} its wings take pushing',
  swingWings: 'Swing wings: the game doesn’t tell how they are swept, so there is no warning.',
  noLimits: 'Limits unknown for this aircraft: no warning.',
  noG: 'The game doesn’t give its G-load right now.',
  noWingLoad: 'What its wings take is unknown for this aircraft: no warning.',
});

/** "1,360" @param {number} v */
const whole = (v) => Math.round(v).toLocaleString(language() === 'en' ? 'en-US' : language());

/** "1,360 km/h" @param {number} v */
export const kmh = (v) => `${whole(v)} km/h`;

/** A Mach number with up to three decimals: "2.205", "2.21", "2". @param {number} m */
export const machText = (m) => fmtNum(m, 3);

/** @param {number} v @param {number} digits */
const fixed = (v, digits) => v.toLocaleString(language() === 'en' ? 'en-US' : language(), { minimumFractionDigits: digits, maximumFractionDigits: digits });

/** A finite number or null. @param {unknown} v */
const finite = (v) => (typeof v === 'number' && Number.isFinite(v) ? v : null);

/** "a to b", or "a" when they are the same. @param {string} a @param {string} b */
const span = (a, b) => (a === b ? a : tr('range', { from: a, to: b }));

/**
 * The aircraft flown and what the warning makes of it:
 * - `limits`: "1,360 km/h IAS, Mach 2.2"; swing wings "1,000 to 1,500 km/h IAS,
 *   Mach 0.96 to 2.4 by wing sweep"; null when they're unknown;
 * - `warns`: whether the warning watches it (known limits of a fixed wing);
 * - `why`: why not, when it doesn't.
 * Null when no aircraft is flown (the hangar, a tank, the game not running).
 * @param {any} info  War Thunder's `status.info`
 * @returns {{ name: string, limits: string | null, warns: boolean, why: string | null } | null}
 */
export function aircraftLimits(info) {
  const a = isObj(info) ? info.aircraft : null;
  if (!isObj(a) || typeof a.type !== 'string') return null;
  const name = typeof a.name === 'string' && a.name ? a.name : a.type;
  const ias = finite(a.ias_limit);
  const mach = finite(a.mach_limit);
  if (ias !== null && mach !== null) return { name, limits: tr('limits', { ias: kmh(ias), mach: machText(mach) }), warns: true, why: null };
  const sweep = Array.isArray(a.sweep) ? a.sweep.filter((p) => Array.isArray(p) && finite(p[0]) !== null && finite(p[1]) !== null) : [];
  if (sweep.length) {
    const i = sweep.map((p) => p[0]);
    const m = sweep.map((p) => p[1]);
    return {
      name,
      limits: tr('sweepLimits', { ias: span(whole(Math.min(...i)), whole(Math.max(...i))), mach: span(machText(Math.min(...m)), machText(Math.max(...m))) }),
      warns: false,
      why: tr('swingWings'),
    };
  }
  return { name, limits: null, warns: false, why: tr('noLimits') };
}

/**
 * Where the aircraft is against its limits: the speeds, the margin (1 at the
 * limit) and which limit is nearer. Null without speeds or limits.
 * @param {any} info  War Thunder's `status.info`
 * @returns {{ margin: number, nearer: 'ias' | 'mach', text: string } | null}
 */
export function overspeedNow(info) {
  const a = isObj(info) ? info.aircraft : null;
  if (!isObj(a)) return null;
  const [ias, mach, iasLimit, machLimit] = [a.ias, a.mach, a.ias_limit, a.mach_limit].map(finite);
  if (ias === null || mach === null || iasLimit === null || machLimit === null) return null;
  const byIas = ias / iasLimit;
  const byMach = mach / machLimit;
  const nearer = byIas >= byMach ? 'ias' : 'mach';
  const margin = finite(a.margin) ?? Math.max(byIas, byMach);
  const pct = (/** @type {number} */ v) => `${Math.round(v * 100)} %`;
  const text = nearer === 'ias'
    ? tr('nearIas', { ias: kmh(ias), share: pct(byIas), mach: machText(mach), machShare: pct(byMach) })
    : tr('nearMach', { mach: machText(mach), share: pct(byMach), ias: kmh(ias), iasShare: pct(byIas) });
  return { margin, nearer, text };
}

/**
 * Which warnings the user's table of aircraft limits is enough for: 'both',
 * 'speed' (no wing load in it, which the over-G warning needs) or '' (none:
 * Candela comes without a table).
 * @param {any} info  War Thunder's `status.info`
 * @returns {'both' | 'speed' | ''}
 */
export function limitsFor(info) {
  const has = (/** @type {'aircraft' | 'with_load'} */ key) => (isObj(info) && isObj(info.limits) ? finite(info.limits[key]) ?? 0 : 0) > 0;
  return !has('aircraft') ? '' : has('with_load') ? 'both' : 'speed';
}

/**
 * Where the limits come from: "Limits of 1,200 aircraft from C:\…\war-thunder-limits.json
 * (War Thunder 2.63.0.5, 2026-12-15)", the user's own table. With `load`, the G
 * limits: only the aircraft whose wings' load is known count.
 * @param {any} info  War Thunder's `status.info`
 * @param {boolean} [load]
 */
export function limitsSource(info, load = false) {
  if (!limitsFor(info)) return '';
  const l = info.limits;
  const n = (load ? finite(l.with_load) : null) ?? l.aircraft;
  const of = [l.game_version && `War Thunder ${l.game_version}`, l.date].filter((x) => typeof x === 'string' && x).join(', ');
  return `${tr(load ? 'gFrom' : 'speedFrom', { n: whole(n), file: typeof l.file === 'string' ? l.file : '' })}${of ? ` (${of})` : ''}.`;
}

/**
 * The warning's thresholds in words: "Starts at 95 % of the nearer limit, ends
 * below 92 %".
 * @param {number} warning  `overspeed_warning` (0.5 to 1)
 */
export function warningText(warning) {
  const on = Math.round(warning * 100);
  return tr('speedStarts', { on, off: on - 3 });
}

/* ─── Over-G: the load the wings take ─── */

/** "11.9 G", "-6.8 G" @param {number} g */
export const gText = (g) => `${fixed(g, 1)} G`;

/**
 * The aircraft flown and its G limits for the over-G warning, as
 * aircraftLimits() says them for speed: `limits` "-7.4 G to 13.1 G with the
 * fuel left"; `warns` whether the warning watches it; `why` why not. Null when
 * no aircraft is flown.
 * @param {any} info  War Thunder's `status.info`
 * @returns {{ name: string, limits: string | null, warns: boolean, why: string | null } | null}
 */
export function aircraftGLimits(info) {
  const a = isObj(info) ? info.aircraft : null;
  if (!isObj(a) || typeof a.type !== 'string') return null;
  const name = typeof a.name === 'string' && a.name ? a.name : a.type;
  const lim = Array.isArray(a.g_limit) ? a.g_limit.map(finite) : [];
  if (lim.length === 2 && lim[0] !== null && lim[1] !== null) {
    return { name, limits: tr('gLimits', { from: gText(lim[0]), to: gText(lim[1]) }), warns: true, why: null };
  }
  if (finite(a.g) === null && (finite(a.ias_limit) !== null || Array.isArray(a.sweep))) {
    return { name, limits: null, warns: false, why: tr('noG') };
  }
  return { name, limits: null, warns: false, why: tr('noWingLoad') };
}

/**
 * Where the aircraft's G-load is against its wings' limit the way it goes: the
 * margin (1 at the limit) and the words. Null without a G-load or a limit.
 * @param {any} info  War Thunder's `status.info`
 * @returns {{ margin: number, text: string } | null}
 */
export function overgNow(info) {
  const a = isObj(info) ? info.aircraft : null;
  if (!isObj(a)) return null;
  const g = finite(a.g);
  const lim = Array.isArray(a.g_limit) ? a.g_limit.map(finite) : [];
  const [push, pull] = lim;
  if (g === null || lim.length !== 2 || push === null || pull === null || push >= 0 || pull <= 0) return null;
  const limit = g >= 0 ? pull : push;
  const margin = finite(a.g_margin) ?? g / limit;
  return { margin, text: tr(g >= 0 ? 'pulling' : 'pushing', { g: gText(g), share: `${Math.round(margin * 100)} %`, limit: gText(limit) }) };
}

/**
 * The over-G warning's thresholds in words: "Starts at 90 % of what the wings
 * take, ends below 87 %".
 * @param {number} warning  `overg_warning` (0.5 to 1)
 */
export function overgWarningText(warning) {
  const on = Math.round(warning * 100);
  return tr('gStarts', { on, off: on - 3 });
}
