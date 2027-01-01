// @ts-check
// The sensor history and what happened (docs/develop/api/sensor-history.md, Sensor history), for the
// Monitor and Home pages (no DOM): readings over time from the service's files,
// the readings it logs and could log, its settings, the events, the CSV file's
// address, and the kit's graph series and timeline marks from the answers. The
// live values are in /api/live: this is what was.

import { api } from './api.js';
import { deviceError } from './devices.js';
import { gpuSaid } from './gpu-words.js';
import { messages, said } from './i18n.js';
import { Series } from './series.js';
import { enc } from './util.js';
import { keyed } from './page-key.js';

// The service's sentences on what happened (history/events.rs and who records them),
// each under its kind: word for word its texts.
messages('home.events', {
  'service.startedAfterCrash': 'Candela {version} started again after a crash',
  'service.started': 'Candela {version} started',
  'service.stopped': 'Candela stopped',
  'power.cancelled': 'The shutdown or sign-out was cancelled after Candela had handed the devices back: Candela took them back',
  'power.sleep': 'The PC went to sleep',
  'power.wake': 'The PC woke up',
  'profile.byHand': 'Profile {name}, chosen by hand',
  'profile.switched': 'Profile {name}: {why}',
  'profile.selected': 'back to the selected profile',
  'profile.alert': 'an alert is on',
  'profile.at': 'it\'s {time}',
  'profile.during': '{why} ({time})',
  'profile.both': '{why} and {why2}',
  'profile.fullscreen': 'a game fills the screen',
  'profile.microphone': 'the microphone is in use',
  'profile.program': '{program} is running',
  'profile.device': '{name} is plugged in',
  // (Another computer isn't told why.)
  'profile.rule': 'an automatic rule applies',
  'device.connected': '{name} connected',
  'device.failing': '{name} stopped working: {why}',
  'device.error': '{name} stopped working',
  'device.again': '{name} works again',
  'device.givenUpFor': 'Candela gave up on {name}: {why}',
  'device.givenUp': 'Candela gave up on {name}',
  'device.reconnected': '{name} reconnected',
  'device.gone': '{name} is gone',
  'game.started': '{name} started',
  'game.ended': '{name} ended',
  'game.running': '{name} is running',
  'fan_safety.started': '{part} temperature {value} °C reached its critical {limit} °C: every fan and pump Candela controls runs at full speed',
  'fan_safety.ended': '{part} temperature back below its critical level',
  'gpu.all': 'GPU to stock: every card back to its stock clocks',
  'gpu.startOff': 'Apply at start switched off: {why}',
  'gpu.atStart': 'Apply at start: {why}',
  'gpu.afterSleep': 'Apply again after sleep: {why}',
  'gpu.backAlso': '{name}: stock clocks put back after {why}. {why2}',
  'gpu.backTuning': '{name}: stock clocks put back after the automatic tuning',
  'gpu.back': '{name}: stock clocks put back after {why}',
  'gpu.backNot': '{name}: stock clocks couldn\'t be put back after {why}: {error}',
  'gpu.tuningNot': '{name}: the automatic tuning couldn\'t put stock clocks back: {error}',
  'gpu.notAgain': '{name}: values not applied again after sleep: {why}',
  'gpu.again': '{name}: saved values applied again after the PC woke from sleep',
  'gpu.otherPreset': '{name}: Preset {preset} was made with another driver or card ({diff}): not applied by itself',
  'gpu.otherYours': '{name}: Your values were made with another driver or card ({diff}): not applied by itself',
  'gpu.undoneTime': '{name}: the change wasn\'t kept in time, so it is undone',
  'gpu.undone': '{name}: the change on trial is undone',
  'gpu.undoneStop': '{name}: Candela stopped during a change on trial or a profile\'s preset: the values from before are back',
  'gpu.kept': '{name}: the change on trial is kept',
  'gpu.stockKept': '{name}: stock clocks kept',
  'gpu.accepted': '{name}: values accepted for {made}',
  'gpu.factory': '{name}: back to the factory settings',
  'gpu.presetDefault': '{name}: preset {preset}: back to the driver\'s defaults',
  'gpu.defaults': '{name}: back to the driver\'s defaults',
  'gpu.profileDefault': '{name}: profile {profile}: preset {preset}, the driver\'s defaults',
  'gpu.profile': '{name}: profile {profile}: preset {preset}: {why}',
  'gpu.presetTrial': '{name}: preset {preset} on trial for {n} s: {why}',
  'gpu.trial': '{name}: changed on trial for {n} s: {why}',
  'gpu.preset': '{name}: preset {preset}: {why}',
  'gpu.changed': '{name}: changed: {why}',
});

/** The most readings one question may name (the service refuses more). */
export const MAX_ASKED = 32;
/** The most steps one answer has. */
export const MAX_POINTS = 4000;
/** The steps the service knows, in seconds. */
export const STEPS = Object.freeze([1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 21600, 43200, 86400]);
/** The kinds of events. */
export const EVENT_KINDS = Object.freeze(/** @type {const} */ (['service', 'power', 'profile', 'game', 'gpu', 'fan_safety', 'device', 'alert']));

/**
 * A time: ms since 1970, a Date, `now`, a time back from now (`-30s`, `-90m`,
 * `-24h`, `-7d`) or an ISO 8601 time with its offset (`2026-12-12T08:00:00Z`).
 * @typedef {number | Date | string} When
 */

/**
 * A history question: the readings' names (1 to 32), the stretch of time (the
 * last hour when left out) and about how many steps (`points`, 1 to 4000, 600
 * when left out), or the step itself in seconds (one of STEPS).
 * @typedef {{ readings: string[], from?: When, to?: When, points?: number, step?: number }} HistoryAsk
 */

/**
 * A reading of a history answer, a value per step (null: none then): each
 * second's value (`v`) for 1-second steps from the seconds, else each step's
 * lowest, average and highest.
 * @typedef {{
 *   name: string, label: string, unit: string,
 *   v?: (number | null)[], min?: (number | null)[], avg?: (number | null)[], max?: (number | null)[],
 * }} HistoryReading
 */

/**
 * `GET /api/history`: `t` is each step's start (ms, aligned in UTC), `step_s`
 * the step the service chose (it may differ from the one asked: a range that
 * starts before the seconds kept comes in minutes), `latest_ms` the last second
 * logged.
 * @typedef {{
 *   from: number, to: number, step_s: number, source: 'seconds' | 'minutes',
 *   t: number[], readings: HistoryReading[], latest_ms: number | null,
 * }} HistoryAnswer
 */

/**
 * A reading the service logs or could log (`GET /api/history/readings`).
 * @typedef {{
 *   name: string, label: string, unit: string, group: string,
 *   default: boolean, logged: boolean, available: boolean, stored: boolean,
 * }} HistoryEntry
 */

/** @typedef {{ readings: HistoryEntry[], max_logged: number, max_asked: number }} ReadingsAnswer */

/**
 * The history's settings: `readings` logged besides the defaults, `excluded`
 * defaults not logged, each second kept `raw_hours`, the minutes and events
 * `days`, the files at most `max_mb`; `game_frames` measures the frame rate while a
 * game runs, for its session (lib/sessions.js).
 * @typedef {{
 *   enabled: boolean, readings: string[], excluded: string[],
 *   raw_hours: number, days: number, max_mb: number, game_frames: boolean,
 * }} HistorySettings
 */

/**
 * `GET /api/history/settings`, and the answer to a change.
 * @typedef {{
 *   settings: HistorySettings,
 *   status: { logging: boolean, readings: number, error: string | null, bytes: number, files: number, oldest_ms: number | null },
 *   defaults: string[],
 *   limits: { raw_hours: [number, number], days: [number, number], max_mb: [number, number], readings: number },
 * }} SettingsAnswer
 */

/** @typedef {typeof EVENT_KINDS[number]} EventKind */

/**
 * Something that happened: `what` per kind as docs/develop/api/sensor-history.md lists them, `text`
 * for people, `subject` what it is about (a game, a device's id, an alert's id).
 * @typedef {{ t: number, kind: EventKind, what: string, text: string, subject?: string }} HistoryEvent
 */

/** `GET /api/history/events`: oldest first; `more` says older ones were left out. @typedef {{ from: number, to: number, more: boolean, events: HistoryEvent[] }} EventsAnswer */

/** An events question: a day before `to` (now) when `from` is left out. @typedef {{ from?: When, to?: When, kinds?: EventKind[], limit?: number }} EventsAsk */

/** A time as the service reads it. @param {When} t */
const when = (t) => enc(t instanceof Date ? String(t.getTime()) : typeof t === 'number' ? String(Math.round(t)) : t);

/** About how many steps: whole, from 1 to MAX_POINTS. @param {number} points */
const clampPoints = (points) => Math.min(MAX_POINTS, Math.max(1, Math.round(points) || 1));

/**
 * The query of a history question (and of the CSV file), its names joined by
 * commas: `readings=cpu.temp,coolant&from=-24h&points=600`.
 * @param {HistoryAsk} ask
 */
export function historyQuery(ask) {
  const parts = [`readings=${ask.readings.map(enc).join(',')}`];
  if (ask.from !== undefined) parts.push(`from=${when(ask.from)}`);
  if (ask.to !== undefined) parts.push(`to=${when(ask.to)}`);
  if (ask.step !== undefined) parts.push(`step=${ask.step}`);
  else if (ask.points !== undefined) parts.push(`points=${clampPoints(ask.points)}`);
  return parts.join('&');
}

/**
 * Readings over time. The service refuses more than MAX_ASKED names, an
 * unknown step and a range over 400 days (ApiError, status 400, its reason).
 * @param {HistoryAsk} ask @param {import('./api.js').ApiOptions} [options]
 * @returns {Promise<HistoryAnswer>}
 */
export const getHistory = (ask, options) => api.get(`/api/history?${historyQuery(ask)}`, options);

/**
 * The address of the history as a CSV file (a link to download it). `session`: a game
 * session's id, whose driver and tuning get columns too.
 * @param {HistoryAsk & { session?: string }} ask
 */
export const exportUrl = ({ session, ...ask }) => keyed(`/api/history/export?${historyQuery(ask)}${session ? `&session=${enc(session)}` : ''}`);

/**
 * What is logged and what could be, by group.
 * @param {import('./api.js').ApiOptions} [options] @returns {Promise<ReadingsAnswer>}
 */
export const getHistoryReadings = (options) => api.get('/api/history/readings', options);

/** @param {import('./api.js').ApiOptions} [options] @returns {Promise<SettingsAnswer>} */
export const getHistorySettings = (options) => api.get('/api/history/settings', options);

/**
 * Changes some of the settings (the others stay as they are) and answers with
 * all of them. From this PC only: a paired browser gets 403.
 * @param {Partial<HistorySettings>} changes @param {import('./api.js').ApiOptions} [options]
 * @returns {Promise<SettingsAnswer>}
 */
export const putHistorySettings = (changes, options) => api.put('/api/history/settings', changes, options);

/** The query of an events question. @param {EventsAsk} ask */
export function eventsQuery(ask) {
  const parts = [];
  if (ask.from !== undefined) parts.push(`from=${when(ask.from)}`);
  if (ask.to !== undefined) parts.push(`to=${when(ask.to)}`);
  if (ask.kinds?.length) parts.push(`kinds=${ask.kinds.map(enc).join(',')}`);
  if (ask.limit !== undefined) parts.push(`limit=${Math.min(5000, Math.max(1, Math.round(ask.limit) || 1))}`);
  return parts.join('&');
}

/**
 * What happened, oldest first: the newest `limit` (1000 when left out, at most
 * 5000) of the kinds asked (all when left out).
 * @param {EventsAsk} [ask] @param {import('./api.js').ApiOptions} [options]
 * @returns {Promise<EventsAnswer>}
 */
export function getEvents(ask = {}, options) {
  const q = eventsQuery(ask);
  return api.get(q ? `/api/history/events?${q}` : '/api/history/events', options);
}

/**
 * What happened, in the language on show: an alert's text comes in the language it
 * was given in.
 * @param {HistoryEvent} e
 */
export function eventText(e) {
  const text = String(e.text ?? '');
  // Why a device stopped is a sentence of the devices'.
  const [, start, why] = (e.kind === 'device' && /^(.*? stopped working: |Candela gave up on .*?: )(.*)$/s.exec(text)) || ['', text, ''];
  // What a graphics card took, and why, are sentences and lists of theirs.
  if (e.kind === 'gpu') return said('home.events', 'gpu.', text, gpuSaid);
  return said('home.events', `${e.kind}.`, start + (why && deviceError(why)));
}

/** Events that stand out in a list; the others are plain. */
const TONES = /** @type {Record<string, Record<string, 'warn' | 'bad'>>} */ ({
  alert: { raised: 'bad', shutdown: 'bad', suspend: 'bad' },
  fan_safety: { started: 'bad' },
  device: { error: 'warn', disconnected: 'warn', failed: 'bad' },
});

/**
 * Events as a list shows them: when it happened last and `first`, how often, and
 * what in words. @typedef {{ t: number, first: number, count: number, text: string, tone: '' | 'warn' | 'bad' }} EventRow
 */

/**
 * Events as rows, newest first: alerts and the fan safety stand out, a device's
 * trouble warns. The same again right after is one row with the newest one's
 * words (a device that keeps failing says each time when Candela tries again).
 * @param {HistoryEvent[]} events  Oldest first.
 * @returns {EventRow[]}
 */
export function eventRows(events) {
  /** @type {EventRow[]} */
  const out = [];
  let before = '';
  for (const e of events.toReversed()) {
    const same = `${e.kind} ${e.what} ${e.kind === 'device' && e.subject ? e.subject : e.text}`;
    const row = out.at(-1);
    if (row && same === before) {
      row.count++;
      row.first = e.t;
    } else out.push({ t: e.t, first: e.t, count: 1, text: eventText(e), tone: TONES[e.kind]?.[e.what] ?? '' });
    before = same;
  }
  return out;
}

/**
 * Puts a reading of a history answer into `series` with `push`, oldest first
 * (a graph that shows it draws again): each second's value at its second, else
 * each step's average (`pick`: or its lowest or highest) in the middle of its
 * step, so it lines up with the events, but never past the last second logged.
 * A step without a value is a gap. Returns how many values it put in (0 for a
 * reading the answer doesn't have).
 *
 * A graph breaks its line where two values are more than three times their
 * usual distance apart, so values pushed after these should come at the same
 * pace: ask for `step: 1` to go on with the live values each second.
 * @param {Series} series @param {HistoryAnswer} answer @param {string} name
 * @param {{ pick?: 'avg' | 'min' | 'max' }} [opts]
 */
export function fillSeries(series, answer, name, { pick = 'avg' } = {}) {
  const r = answer.readings.find((x) => x.name === name);
  const values = r?.v ?? r?.[pick];
  if (!values) return 0;
  const half = r.v ? 0 : (answer.step_s * 1000) / 2;
  const end = answer.latest_ms ?? answer.to;
  const n = Math.min(answer.t.length, values.length);
  for (let k = 0; k < n; k++) {
    const t = answer.t[k];
    series.push(values[k], Math.min(t + half, Math.max(t, end)));
  }
  return n;
}

/**
 * Several readings of a history answer as one line, a value per step (null: a
 * gap); null when the answer has none of them. One reading: its own (each
 * second's value, else each step's average). `how`: `max`, the highest of them
 * each step (each step's highest); `sum`, their sum (each step's averages):
 * a reading the answer doesn't keep is left out, and a step where one that it
 * keeps has no value is a gap rather than a dip.
 * @param {HistoryAnswer} answer @param {string[]} names @param {'max' | 'sum'} [how]
 * @returns {(number | null)[] | null}
 */
export function combineReadings(answer, names, how = 'max') {
  /** @type {(number | null)[]} */
  const out = new Array(answer.t.length).fill(null);
  const sum = how === 'sum';
  const lists = [];
  for (const name of names) {
    const r = answer.readings.find((x) => x.name === name);
    const values = names.length > 1 && !sum ? (r?.v ?? r?.max) : (r?.v ?? r?.avg);
    if (values) lists.push(values);
  }
  if (!lists.length) return null;
  let any = false;
  for (let i = 0; i < out.length; i++) {
    /** @type {number | null} */
    let acc = null;
    for (const values of lists) {
      const v = values[i];
      if (typeof v !== 'number') {
        if (sum) { acc = null; break; }
        continue;
      }
      acc = acc === null ? v : sum ? acc + v : Math.max(acc, v);
    }
    out[i] = acc;
    if (acc !== null) any = true;
  }
  return any ? out : null;
}

/**
 * Several readings of a history answer as one line with its band, a value per
 * step (null: a gap): the average, and the lowest and the highest within each
 * step (null for the seconds, which are single values). One reading: its own.
 * `how`: `max`, the highest reading at a time (the highest of each); `sum`,
 * their sum: a reading the answer doesn't keep is left out, a step where one it
 * keeps has no value is a gap, and there is no band, as the readings needn't
 * have been at their highest together. null when the answer has no value of them.
 * @param {HistoryAnswer} answer @param {string[]} names @param {'max' | 'sum'} [how]
 * @returns {{ avg: (number | null)[], low: (number | null)[] | null, high: (number | null)[] | null } | null}
 */
export function bandOf(answer, names, how = 'max') {
  const kept = names.flatMap((name) => answer.readings.find((r) => r.name === name && (r.v || r.avg)) ?? []);
  /** @param {'avg' | 'min' | 'max'} which */
  const line = (which) => answer.t.map((_, i) => {
    /** @type {number | null} */
    let acc = null;
    for (const r of kept) {
      const v = (r[which] ?? r.v)?.[i];
      if (typeof v !== 'number') {
        if (how === 'sum') return null;
        continue;
      }
      acc = acc === null ? v : how === 'sum' ? acc + v : Math.max(acc, v);
    }
    return acc;
  });
  const avg = line('avg');
  if (!avg.some((v) => v !== null)) return null;
  const single = kept.every((r) => !r.min || !r.max) || (how === 'sum' && kept.length > 1);
  return { avg, low: single ? null : line('min'), high: single ? null : line('max') };
}

/**
 * Two history answers of the same step as one: every step of both from `from` on
 * (ms), every reading of both; where both have a reading's step, `more` counts
 * (it was asked later). For following a long stretch by its end only, and for
 * readings asked in parts.
 * @param {HistoryAnswer} have @param {HistoryAnswer} more @param {number} [from]
 * @returns {HistoryAnswer}
 */
export function joinAnswers(have, more, from = -Infinity) {
  const t = [...new Set([...have.t, ...more.t])].filter((x) => x >= from).sort((a, b) => a - b);
  const place = new Map(t.map((x, i) => [x, i]));
  /** @type {Map<string, any>} */
  const readings = new Map();
  for (const answer of [have, more]) {
    for (const r of answer.readings) {
      const out = { ...readings.get(r.name), name: r.name, label: r.label, unit: r.unit };
      for (const k of /** @type {const} */ (['v', 'min', 'avg', 'max'])) {
        const values = r[k];
        if (!values) continue;
        out[k] ??= new Array(t.length).fill(null);
        for (let i = 0; i < answer.t.length; i++) {
          const at = place.get(answer.t[i]);
          if (at !== undefined) out[k][at] = values[i] ?? null;
        }
      }
      readings.set(r.name, out);
    }
  }
  const latest = [have.latest_ms, more.latest_ms].filter((x) => typeof x === 'number');
  return {
    ...have, from: Math.max(from, Math.min(have.from, more.from)), to: Math.max(have.to, more.to), t,
    readings: [...readings.values()], latest_ms: latest.length ? Math.max(.../** @type {number[]} */ (latest)) : null,
  };
}

/**
 * The time each step of an answer counts at (ms): its middle, but never past the
 * last second logged; the seconds at themselves (as fillSeries).
 * @param {HistoryAnswer} answer
 */
export function stepTimes(answer) {
  const half = answer.step_s > 1 ? (answer.step_s * 1000) / 2 : 0;
  const end = answer.latest_ms ?? answer.to;
  return answer.t.map((t) => Math.min(t + half, Math.max(t, end)));
}

/**
 * A reading of a history answer as a series of its own, with room for `size`
 * values (at least the answer's steps): see fillSeries.
 * @param {HistoryAnswer} answer @param {string} name
 * @param {{ pick?: 'avg' | 'min' | 'max', size?: number }} [opts]
 */
export function historySeries(answer, name, { pick = 'avg', size = 0 } = {}) {
  const s = new Series(Math.max(size, answer.t.length));
  fillSeries(s, answer, name, { pick });
  return s;
}

/**
 * Every reading of a history answer as the kit graph's series (`<cd-graph
 * .series=…>`), in the answer's order: its name as the key, its label and unit.
 * @param {HistoryAnswer} answer @param {{ pick?: 'avg' | 'min' | 'max', size?: number }} [opts]
 * @returns {{ key: string, label: string, unit: string, data: Series }[]}
 */
export const graphSeries = (answer, opts = {}) =>
  answer.readings.map((r) => ({ key: r.name, label: r.label, unit: r.unit, data: historySeries(answer, r.name, opts) }));
