// @ts-check
// The GPU stability test's page in words (no DOM): what a run, a step and a
// crash record say, the steps for <cd-steps>, the live trace as series for a
// graph, and a crash's last readings for <cd-clock-chart>. The service's answers are in docs/develop/api/gpu-stability-test.md, "GPU stability test".

import { gpuSaid, mhzText, secondsText } from './gpu-words.js';
import { language, messages } from './i18n.js';

const t = messages('performance.test-lib', {
  'state.pass': 'Passed',
  'state.fail': 'Failed',
  'state.no_verdict': 'No verdict',
  'state.running': 'Running',
  'state.waiting': 'Waiting',
  stateWhy: '{state}: {why}',
  startingOnCard: 'Starting the test on the card…',
  coolingAfter: 'Cooling down after: {result}',
  cooling: 'Cooling down…',
  done: 'Done',
  stepOf: 'Step {i} of {n}: {name}, {time} of {of}',
  step: '{name}, {time} of {of}',
  left: 'About {time} left',
  load: '{value} load',
  tuning: 'Tuning: {goal}',
});

/** @param {unknown} v @returns {v is number} */
const num = (v) => typeof v === 'number' && Number.isFinite(v);

/** A step's or a run's state in words, and its tone. */
export const STATE_TEXT = /** @type {Record<string, string>} */ ({
  get pass() { return t('state.pass'); },
  get fail() { return t('state.fail'); },
  get no_verdict() { return t('state.no_verdict'); },
  get running() { return t('state.running'); },
  get waiting() { return t('state.waiting'); },
});
/** @param {string} state @returns {'' | 'ok' | 'warn' | 'bad'} */
export const stateTone = (state) => (state === 'pass' ? 'ok' : state === 'fail' ? 'bad' : state === 'no_verdict' ? 'warn' : '');
/** @param {string} state */
export const stateText = (state) => STATE_TEXT[state] ?? state;

/** How the Vulkan device was matched to the card, from the run's `matched`. */
const MATCHED = /** @type {Record<string, string>} */ ({
  uuid: 'by its UUID',
  pci_address: 'by its PCI address',
  luid: 'by its adapter LUID',
  only_of_vendor: 'as the only card of its maker',
  cpu_mode: 'the CPU device (test mode)',
});
/** @param {string | null | undefined} m */
export const matchedText = (m) => (m ? gpuSaid(MATCHED[m] ?? m) : '');

/**
 * A run's steps as <cd-steps> has them: passed is done, failed is failed, the
 * running one now, the others next; a step stopped before its end says so. A
 * search's step names the values it checked (`label`).
 * @param {{ kind: string, name?: string, label?: string | null, state: string, seconds?: number, reason?: string | null }[]} steps
 * @param {Record<string, string>} [names] step names by kind, where a step has none
 * @returns {import('../kit/steps.js').Step[]}
 */
export function stepItems(steps, names = {}) {
  return (Array.isArray(steps) ? steps : []).map((s, i) => {
    const state = s.state === 'pass' ? 'done' : s.state === 'fail' ? 'failed' : s.state === 'running' ? 'now' : 'next';
    const detail = s.state === 'fail' || s.state === 'no_verdict' ? s.reason ? t('stateWhy', { state: stateText(s.state), why: gpuSaid(s.reason) }) : stateText(s.state)
      : num(s.seconds) ? secondsText(s.seconds) : '';
    const name = gpuSaid(s.name || names[s.kind] || s.kind);
    return { key: `${i}-${s.kind}`, label: s.label ? `${name}, ${s.label}` : name, state, detail };
  });
}

/**
 * Where a live run stands, in words: the step, its time, the run's.
 * @param {Record<string, any>} live
 */
export function liveLine(live) {
  if (!live) return '';
  const steps = Array.isArray(live.steps) ? live.steps : [];
  if (live.state === 'starting') return t('startingOnCard');
  if (live.state === 'cooling') return live.result ? t('coolingAfter', { result: live.result }) : t('cooling');
  if (live.state === 'done') return live.result || t('done');
  const i = num(live.step) ? live.step : -1;
  const s = steps[i];
  if (!s) return t('state.running');
  const said = { name: gpuSaid(s.name), time: secondsText(Math.min(s.seconds, live.step_elapsed_s ?? 0)), of: secondsText(s.seconds) };
  return steps.length > 1 ? t('stepOf', { i: i + 1, n: steps.length, ...said }) : t('step', said);
}

/** How far a live run is, 0 to 1. @param {Record<string, any>} live */
export function progressOf(live) {
  if (!live) return 0;
  if (live.state === 'done') return 1;
  const total = num(live.total_s) && live.total_s > 0 ? live.total_s : 0;
  return total ? Math.max(0, Math.min(1, (live.run_elapsed_s ?? 0) / total)) : 0;
}

/** About how long is left, in words; '' when done. @param {Record<string, any>} live */
export function leftText(live) {
  if (!live || live.state === 'done' || !num(live.total_s)) return '';
  const left = Math.max(0, live.total_s - (live.run_elapsed_s ?? 0));
  return t('left', { time: secondsText(Math.ceil(left / 5) * 5) });
}

/**
 * The live trace as times (ms since 1970) and values for a graph: the clock,
 * the card's load and power twice a second, and the test's own work every
 * 100 ms (bursts show as steps). `now` is when the answer came: the run's
 * times count from its start.
 * @param {Record<string, any>} live @param {number} now
 */
export function traceOf(live, now) {
  const start = now - 1000 * (num(live?.run_elapsed_s) ? live.run_elapsed_s : 0);
  const trace = Array.isArray(live?.trace) ? live.trace : [];
  const busy = Array.isArray(live?.busy) ? live.busy : [];
  const busyFrom = num(live?.busy_t) ? live.busy_t : 0;
  return {
    t: trace.map((p) => start + 1000 * p.t),
    clock: trace.map((p) => (num(p.clock_mhz) ? p.clock_mhz : NaN)),
    load: trace.map((p) => (num(p.load_pct) ? p.load_pct : NaN)),
    power: trace.map((p) => (num(p.power_w) ? p.power_w : NaN)),
    busyT: busy.map((_, i) => start + 1000 * busyFrom + 100 * i),
    busy: busy.map((b) => (num(b) ? b : NaN)),
  };
}

/**
 * A card's last readings before a crash as <cd-clock-chart> takes them. Without
 * their load: every second counts here, a card can crash at rest too.
 * @param {{ at_ms: number, clock_mhz?: number | null, voltage_mv?: number | null, temp_c?: number | null }[]} readings
 * @returns {import('./clock-chart.js').Point[]}
 */
export function crashPoints(readings) {
  return (Array.isArray(readings) ? readings : []).filter((r) => r && num(r.clock_mhz) && num(r.at_ms))
    .map((r) => ({ at: r.at_ms, clock_mhz: r.clock_mhz, volt_mv: num(r.voltage_mv) ? r.voltage_mv : null, temp_c: num(r.temp_c) ? r.temp_c : null }));
}

/** A time as the page writes it: "17 Dec, 15:23", in English always with 24 hours. @param {number | null | undefined} ms */
export function whenText(ms) {
  if (!num(ms)) return '';
  return new Date(ms).toLocaleString(language() === 'en' ? 'en-GB' : language(), { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
}

/** A reading's values in a line: "1,941 MHz · 920 mV · 57 °C · 354 W · 100 %". @param {Record<string, any> | null | undefined} r */
export function readingLine(r) {
  if (!r) return '';
  return [
    num(r.clock_mhz) ? mhzText(r.clock_mhz) : '',
    num(r.voltage_mv) ? `${Math.round(r.voltage_mv)} mV` : '',
    num(r.temp_c) ? `${Math.round(r.temp_c)} °C` : '',
    num(r.power_w) ? `${Math.round(r.power_w)} W` : '',
    num(r.load_pct) ? t('load', { value: `${Math.round(r.load_pct)} %` }) : '',
  ].filter(Boolean).join(' · ');
}

/** A run's length: from its start to its end (or now). @param {Record<string, any>} run @param {number} [now] */
export function runLength(run, now = Date.now()) {
  if (!num(run?.started_ms)) return '';
  return secondsText(((num(run.ended_ms) ? run.ended_ms : now) - run.started_ms) / 1000);
}

/** The automatic tuning's goals by id, for a search's run. */
const GOAL_NAMES = /** @type {Record<string, string>} */ ({
  // (The service's own names, put in the language on show by gpuSaid.)
  efficient: 'Efficient',
  balanced: 'Balanced',
  faster: 'Faster',
});

/**
 * What a run was asked to do: its preset, its one step, or a search of the
 * automatic tuning (its goal: `tuning` of a result, `tune` of a live run).
 * @param {Record<string, any>} run @param {{ id: string, name: string }[]} presets @param {Record<string, string>} names
 */
export function runWhat(run, presets = [], names = {}) {
  if (run?.preset) return gpuSaid(presets.find((p) => p.id === run.preset)?.name ?? run.preset);
  const goal = run?.tune?.goal ?? run?.tuning;
  if (goal) return t('tuning', { goal: gpuSaid(run?.tune?.goal_name ?? GOAL_NAMES[goal] ?? goal) });
  if (run?.step) return gpuSaid(names[run.step] ?? run.step);
  const one = Array.isArray(run?.steps) && run.steps.length === 1 ? run.steps[0] : null;
  return one ? gpuSaid(names[one.kind] ?? one.kind) : '';
}

/**
 * Seconds for one step, as the service takes them: whole, between its least
 * and most; null when the field doesn't hold a number.
 * @param {string} text @param {{ min_seconds?: number, max_seconds?: number }} step
 */
export function secondsOf(text, step) {
  const n = Number(String(text).trim());
  if (!String(text).trim() || !Number.isFinite(n)) return null;
  const lo = num(step?.min_seconds) ? step.min_seconds : 5;
  const hi = num(step?.max_seconds) ? step.max_seconds : 900;
  return Math.max(lo, Math.min(hi, Math.round(n)));
}

/**
 * The card the address names (`#/gpu-test/<card id>`, its part after the page
 * as the router gives it), or the first one that
 * can be tested, or the first.
 * @param {string[]} route @param {{ id: string, testable?: boolean }[]} cards
 */
export function chosenCard(route, cards) {
  const list = Array.isArray(cards) ? cards : [];
  // The router has decoded the address already.
  const want = route?.[0] ?? '';
  return list.find((c) => c.id === want) ?? list.find((c) => c.testable) ?? list[0] ?? null;
}

/** The address of a card's view. @param {string} id */
export const cardHref = (id) => `#/gpu-test/${encodeURIComponent(id)}`;
