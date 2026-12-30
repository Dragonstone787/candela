// @ts-check
// The automatic tuning in words (no DOM), for the Performance page's
// Tune automatically (pages/gpu-tune.js): a search's state and
// stage, the values it tried, the latest result of each goal, what Apply sends.
// The service's answers are in docs/develop/api/gpu-automatic-tuning.md.

import { gpuSaid } from './gpu-words.js';
import { formatNumber, messages } from './i18n.js';

const t = messages('performance.tune-lib', {
  'state.running': 'Running',
  'state.found': 'Found',
  'state.nothing': 'Nothing better',
  'state.unconfirmed': 'Not confirmed',
  'state.failed': 'Failed',
  'state.stopped': 'Stopped',
  'stage.starting': 'Starting',
  'stage.baseline': 'Measuring stock',
  'stage.measure': 'Measuring stock again',
  'stage.search': 'Searching',
  'stage.balance': 'Weighing speed against power',
  'stage.confirm': 'Confirming',
  'stage.game': 'Recording the game',
  'stage.restoring': 'Putting stock back',
  'stage.done': 'Done',
  held: 'Held',
  didntHoldWhy: 'Didn’t hold: {why}',
  didntHold: 'Didn’t hold',
  nothingBetter: 'Nothing better than stock held.',
  'figure.core': 'core {value}',
  'figure.memory': 'memory {value}',
  'figure.limit': 'limit {value}',
  'figure.powerLimit': 'power limit {value}',
  'figure.speed': 'speed {value}',
  'figure.memorySpeed': 'memory speed {value}',
  'figure.game': '{value} at 60 fps',
  ceiling: 'Every reading was held against {mv} mV, the most this card used at stock.',
  confirmUnfinished: 'The confirmation didn’t finish.',
  notConfirmed: 'Not confirmed: {why}',
  unconfirmedMore: 'These values held in the search’s short checks only. Confirm them before you rely on them.',
  madeDiffersMore: 'Values that passed the tests with one driver may not with another: confirm them again before you rely on them.',
  savedValues: 'Saved values',
  tuningResult: 'Tuning result',
  about: 'About {time}',
  failed: 'failed',
  notOffered: 'Not offered: {why}.',
  foundWith: 'Found with {made}; since then: {changed}.',
  foundThen: 'Found; since then: {changed}.',
});

/** @param {unknown} v @returns {v is number} */
const num = (v) => typeof v === 'number' && Number.isFinite(v);

/** A live run's states while it goes (as the stability test's page has them). */
export const GOING = new Set(['starting', 'running', 'cooling']);

/** How a search ended, in words. */
export const TUNE_STATE_TEXT = /** @type {Record<string, string>} */ ({
  get running() { return t('state.running'); },
  get found() { return t('state.found'); },
  get nothing() { return t('state.nothing'); },
  get unconfirmed() { return t('state.unconfirmed'); },
  get failed() { return t('state.failed'); },
  get stopped() { return t('state.stopped'); },
});

/** @param {string} state */
export const tuneStateText = (state) => TUNE_STATE_TEXT[state] ?? state;

/** @param {string} state @returns {'' | 'ok' | 'warn' | 'bad'} */
export const tuneStateTone = (state) => (state === 'found' ? 'ok' : state === 'failed' ? 'bad' : state === 'unconfirmed' || state === 'stopped' ? 'warn' : '');

/** Where a search is, in words. */
const STAGE_TEXT = /** @type {Record<string, string>} */ ({
  get starting() { return t('stage.starting'); },
  get baseline() { return t('stage.baseline'); },
  get measure() { return t('stage.measure'); },
  get search() { return t('stage.search'); },
  get balance() { return t('stage.balance'); },
  get confirm() { return t('stage.confirm'); },
  get game() { return t('stage.game'); },
  get restoring() { return t('stage.restoring'); },
  get done() { return t('stage.done'); },
});

/** @param {string} stage */
export const stageText = (stage) => STAGE_TEXT[stage] ?? stage ?? '';

/**
 * The run going on for this card: a search (its `tune`) or a test; null when
 * none goes or it runs on another card.
 * @param {Record<string, any> | null | undefined} live @param {string} card
 */
export function liveOn(live, card) {
  return live && live.card_id === card && GOING.has(live.state) ? live : null;
}

/** The run going on, on another card. @param {Record<string, any> | null | undefined} live @param {string} card */
export function busyElsewhere(live, card) {
  return !!live && live.card_id !== card && GOING.has(live.state);
}

/**
 * A search's values tried, newest first, as list rows: the values, held or why
 * not.
 * @param {{ values?: string, held?: boolean, why?: string | null }[]} tried
 * @returns {{ key: string, heading: string, status: string, tone: '' | 'ok' | 'bad' }[]}
 */
export function triedRows(tried) {
  const list = Array.isArray(tried) ? tried : [];
  return list.map((x, i) => ({
    key: String(i),
    heading: gpuSaid(x?.values),
    status: x?.held ? t('held') : x?.why ? t('didntHoldWhy', { why: gpuSaid(x.why) }) : t('didntHold'),
    tone: /** @type {'' | 'ok' | 'bad'} */ (x?.held ? 'ok' : 'bad'),
  })).reverse();
}

/**
 * Why values didn't hold, by the group of the readings they were tried in
 * (`groups` of `GET /api/gpu-test/samples`): the values tried that are through come
 * in the same order in both. Nothing when the two lists don't tell the same story.
 * @param {{ id: number, kind: string, state: string }[]} groups @param {any[] | null | undefined} tried
 * @returns {Record<number, string>}
 */
export function whyFailed(groups, tried) {
  const through = groups.filter((g) => g.kind === 'try' && (g.state === 'held' || g.state === 'failed'));
  const list = Array.isArray(tried) ? tried : [];
  if (through.length !== list.length || !through.every((g, i) => (g.state === 'held') === !!list[i]?.held)) return {};
  return Object.fromEntries(through.flatMap((g, i) => (g.state === 'failed' && list[i].why ? [[g.id, gpuSaid(list[i].why)]] : [])));
}

/**
 * The latest result of a goal on a card (`cards[].latest` of `GET /api/gpu-tune`).
 * @param {Record<string, any>} card @param {string} goal
 */
export function latestOf(card, goal) {
  return (Array.isArray(card?.latest) ? card.latest : []).find((r) => r?.goal === goal) ?? null;
}

/**
 * What a result says in one line: the values found and the gain, or why there
 * is none.
 * @param {Record<string, any>} rec
 */
export function resultLine(rec) {
  if (!rec) return '';
  const gain = typeof rec.gain?.text === 'string' ? gpuSaid(rec.gain.text) : '';
  if (rec.state === 'found' || rec.state === 'unconfirmed') return [gpuSaid(rec.result), gain].filter(Boolean).join(' · ');
  if (rec.state === 'nothing') return gain || gpuSaid(rec.reason) || t('nothingBetter');
  return gpuSaid(rec.reason) || tuneStateText(rec.state);
}

/** The values a result sets as short figures, by the field of `PUT /api/gpu/{id}`. */
const FIGURES = /** @type {[string, (value: string) => string][]} */ ([
  ['core_offset_mhz', (value) => t('figure.core', { value })],
  ['mem_offset_mhz', (value) => t('figure.memory', { value })],
  ['core_clock_max_mhz', (value) => t('figure.limit', { value })],
  ['power_limit_w', (value) => t('figure.powerLimit', { value })],
]);
/** The units of those fields. */
const FIGURE_UNITS = /** @type {Record<string, string>} */ ({ core_offset_mhz: 'MHz', mem_offset_mhz: 'MHz', core_clock_max_mhz: 'MHz', power_limit_w: 'W' });

/** A signed whole number, with a real minus: "+90", "−21". @param {number} v */
const signed = (v) => (v > 0 ? `+${v}` : v < 0 ? `−${-v}` : '0');

/**
 * A result as figures for the goal's card: the values it sets that aren't
 * zero and the gain against stock, "core +90 MHz · limit 1950 MHz · −21 W";
 * the service's own line when there are no figures to show (nothing better,
 * failed, stopped). The whole sentence goes behind the result's "?".
 * @param {Record<string, any> | null | undefined} rec
 */
export function resultFigures(rec) {
  if (!rec) return '';
  if (rec.state !== 'found' && rec.state !== 'unconfirmed') return resultLine(rec);
  /** @type {string[]} */
  const parts = [];
  for (const [field, figure] of FIGURES) {
    const v = rec.apply?.[field];
    if (!num(v) || (v === 0 && field.endsWith('_offset_mhz'))) continue;
    const r = Math.round(v);
    parts.push(figure(`${field.endsWith('_offset_mhz') ? signed(r) : String(r)} ${FIGURE_UNITS[field]}`));
  }
  const g = rec.gain ?? {};
  if (num(g.speed_pct) && Math.round(g.speed_pct) !== 0) parts.push(t('figure.speed', { value: `${signed(Math.round(g.speed_pct))} %` }));
  if (num(g.memory_pct) && Math.round(g.memory_pct) !== 0) parts.push(t('figure.memorySpeed', { value: `${signed(Math.round(g.memory_pct))} %` }));
  // At the power limit both draw the same: the watts saved are the game's, under it.
  const w = g.at_limit ? g.game_power_w : g.power_w;
  if (num(w) && Math.round(w) !== 0) {
    const value = `${signed(Math.round(w))} W`;
    parts.push(g.at_limit ? t('figure.game', { value }) : value);
  }
  return parts.length ? parts.join(' · ') : resultLine(rec);
}

/**
 * What a result says about the voltage, or null: where the voltage stopped the
 * search (`volt_stop`, a warning), else the ceiling it held every reading
 * under (`ceiling_mv`, the most the card used at stock).
 * @param {Record<string, any>} rec
 * @returns {{ text: string, tone: '' | 'warn' } | null}
 */
export function voltageLine(rec) {
  if (!rec) return null;
  if (typeof rec.volt_stop === 'string' && rec.volt_stop) return { text: gpuSaid(rec.volt_stop), tone: 'warn' };
  if (num(rec.ceiling_mv)) {
    return { text: t('ceiling', { mv: formatNumber(Math.round(rec.ceiling_mv)) }), tone: '' };
  }
  return null;
}

/**
 * How the card's voltage is held at stock, for the section (`cards[].voltage`
 * of `GET /api/gpu-tune`), in words; empty from an older service.
 * @param {Record<string, any>} card
 */
export function voltageNote(card) {
  const note = card?.voltage?.note;
  return typeof note === 'string' ? note : '';
}

/**
 * Which heat stops a search on the card can use (`cards[].heat` of
 * `GET /api/gpu-tune`), or a result's (`heat_note`): a stop whose temperature
 * the card doesn't report can't fire. Empty from an older service.
 * @param {Record<string, any> | null | undefined} cardOrRec
 */
export function heatNote(cardOrRec) {
  const note = cardOrRec?.heat_note ?? cardOrRec?.heat;
  return typeof note === 'string' ? note : '';
}

/** Whether a result can be applied: values that held, and a field to send. @param {Record<string, any>} rec */
export function canApply(rec) {
  return !!rec && (rec.state === 'found' || rec.state === 'unconfirmed') && Object.values(rec.apply ?? {}).some(num);
}

/**
 * Why a result isn't confirmed, for the goal's card: the search's own reason,
 * or that the confirmation didn't run. '' for any other result. Values that
 * didn't pass the confirmation are offered second, after "Confirm".
 * @param {Record<string, any> | null | undefined} rec
 */
export function unconfirmedWhy(rec) {
  if (!rec || rec.state !== 'unconfirmed') return '';
  const why = typeof rec.reason === 'string' ? gpuSaid(rec.reason.trim()) : '';
  const said = why ? `${why.charAt(0).toUpperCase()}${why.slice(1)}${/[.!?]$/.test(why) ? '' : '.'}` : t('confirmUnfinished');
  return t('notConfirmed', { why: said });
}

/** What a result that isn't confirmed means, for its "?". */
export const unconfirmedMore = () => t('unconfirmedMore');

/**
 * What a search noted about its result (`notes`): that it stopped at its own
 * bound with nothing failed, that saved values were on the card when it
 * started, and the like. Empty from an older service.
 * @param {Record<string, any> | null | undefined} rec
 * @returns {string[]}
 */
export function resultNotes(rec) {
  return (Array.isArray(rec?.notes) ? rec.notes : []).filter((n) => typeof n === 'string' && n).map((n) => gpuSaid(n));
}

/**
 * What a confirmed result passed ("Passed 6 minutes of tests"), or '': a
 * result is never called stable, only what it was tested with.
 * @param {Record<string, any> | null | undefined} rec
 */
export function passedText(rec) {
  return rec?.state === 'found' && typeof rec.passed === 'string' ? gpuSaid(rec.passed) : '';
}

/**
 * The saved values a search left off the card (`cards[].saved_left`), as a
 * mode to apply again; null when there are none.
 * @param {Record<string, any> | null | undefined} card
 * @returns {{ name: string, values: Record<string, number | null> } | null}
 */
export function savedLeft(card) {
  const mode = applyMode({ apply: card?.saved_left }, t('savedValues'));
  return Object.keys(mode.values).length ? mode : null;
}

/**
 * A result's or a proposal's values as a mode the Performance page applies
 * (`modeDraft`): the fields of `PUT /api/gpu/{id}` and their values, with the
 * clock limit's "no limit" as `null`.
 * @param {Record<string, any>} rec
 * @returns {{ name: string, values: Record<string, number | null> }}
 */
export function applyMode(rec, name = t('tuningResult')) {
  /** @type {Record<string, number | null>} */
  const values = {};
  for (const [field, v] of Object.entries(rec?.apply ?? {})) {
    if (num(v)) values[field] = v;
    else if (v === null && field === 'core_clock_max_mhz') values[field] = null;
  }
  return { name, values };
}

/**
 * Minutes of the game step as the service takes them: whole, 1 to `max`; null
 * when the field doesn't hold a number.
 * @param {string} text @param {number} max
 */
export function gameMinutesOf(text, max) {
  const t = String(text).trim();
  const n = Number(t);
  if (!t || !Number.isFinite(n)) return null;
  return Math.max(1, Math.min(num(max) && max > 0 ? max : 30, Math.round(n)));
}

/**
 * About how long a preset takes, in words ("About 6 min").
 * @param {number} s
 */
export function aboutMinutes(s) {
  const time = minutesText(s);
  return time && t('about', { time });
}

/** The same without the "About": "50 s", "6 min", '' for none. @param {number} s */
export function minutesText(s) {
  if (!num(s) || s <= 0) return '';
  return s < 90 ? `${Math.round(s)} s` : `${Math.round(s / 60)} min`;
}

/**
 * How long a goal's search takes at length `id` (`goals[].lengths` of
 * `GET /api/gpu-tune`: `[{ id, seconds, minutes }]`), as "About 13 min", or ''.
 * @param {Record<string, any> | null | undefined} goal @param {string} id
 */
export function goalTimeText(goal, id) {
  const list = Array.isArray(goal?.lengths) ? goal.lengths : [];
  const l = list.find((x) => x?.id === id);
  if (!l) return '';
  if (typeof l.minutes === 'number' && l.minutes > 0) return t('about', { time: `${Math.ceil(l.minutes)} min` });
  return aboutMinutes(typeof l.seconds === 'number' ? l.seconds : NaN);
}

/**
 * Values that failed on the card with its driver now (`cards[].failed_values`
 * of `GET /api/gpu-tune`), newest first, as list rows: never tried again.
 * @param {Record<string, any>} card
 * @returns {{ key: string, heading: string, status: string }[]}
 */
export function failedRows(card) {
  const list = Array.isArray(card?.failed_values) ? card.failed_values : [];
  return list
    .filter((f) => typeof f?.text === 'string')
    .map((f, i) => ({ key: String(i), heading: gpuSaid(f.text), status: typeof f.why === 'string' && f.why ? gpuSaid(f.why) : t('failed') }));
}

/** What a driver or card changed since a result means, for its "?". */
export const madeDiffersMore = () => t('madeDiffersMore');

/**
 * What a result warns about, or null: values that failed since it was found
 * (`failed_before`: not offered), or a driver or card that changed since
 * (`made_differs`: confirm it again first).
 * @param {Record<string, any> | null | undefined} rec
 * @returns {{ text: string, tone: 'warn' | 'bad' } | null}
 */
export function madeLine(rec) {
  if (!rec) return null;
  if (typeof rec.failed_before === 'string' && rec.failed_before) return { text: t('notOffered', { why: rec.failed_before }), tone: 'bad' };
  if (typeof rec.made_differs === 'string' && rec.made_differs) {
    const changed = rec.made_differs;
    const text = typeof rec.made_with === 'string' && rec.made_with ? t('foundWith', { made: rec.made_with, changed }) : t('foundThen', { changed });
    return { text, tone: 'warn' };
  }
  return null;
}
