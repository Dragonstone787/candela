// @ts-check
// "Test fans…" on the Cooling page: a dialog that has the service measure fans
// and pumps, one after the other (`/api/fans/test`, docs/develop/api/fan-test.md "The fan test
// run"). It asks which, shows the run while it goes (the duty and speed now,
// the temperatures with the level at which it ends, Cancel always in the
// foot), and what came out.
//
// The run belongs to this dialog: while it is open it tells the service every
// two seconds that it is still there, on the live readings the page gets
// anyway. Closing it, leaving the page or losing the service ends the run, and
// the service gives the fan back to its settings. A run another window started
// is only shown here.

import { html, nothing } from '../base/lit.js';
import { api, on, store } from '../core.js';
import { loadFans } from '../data.js';
import { formatNumber, messages } from '../lib/i18n.js';
import { sensorName } from '../lib/reading-names.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/checkbox.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/progress.js';

const t = messages('cooling.test', {
  title: 'Test fans',
  about: 'About the test',
  help: 'Measures how fast a fan turns at each duty, where it stops and where it starts again. The others run on by their settings meanwhile, and a pump never goes below its minimum.',
  helpEnds: 'It ends by itself, and the fan goes back to its settings, when the CPU, the graphics card or the coolant gets close to its limit, a reading or the device is lost, a game starts, the PC sleeps, or this window closes.',
  minutes: { one: 'About {n} minute', other: 'About {n} minutes' },
  start: 'Start',
  starting: 'Starting…',
  cancel: 'Cancel',
  cancelling: 'Cancelling…',
  close: 'Close',
  progress: '{name} ({i} of {n})',
  now: '{duty} %: {rpm} rpm',
  nowStart: 'Starting it from standstill, {duty} %: {rpm} rpm',
  temp: '{part} {temp} °C (ends at {limit} °C)',
  waiting: 'Waiting',
  running: 'Measuring',
  left: 'Not measured',
  range: '{low}–{high} rpm',
  rangeStops: '{low}–{high} rpm, stops below {stops} %, starts at {starts} %',
  gpu: 'Graphics card',
  coolant: 'Coolant',
  // Why a channel can't be measured now.
  'not.no_rpm': 'Reports no speed',
  'not.no_fans': 'No fan on it',
  'not.mode': 'Choose a mode first',
  'not.device': 'Its device isn’t running',
  'not.program': 'Its maker’s program sets it',
  'not.admin': 'Needs administrator rights',
  'not.no_cpu': 'No CPU temperature: see Settings › This PC',
  'not.sensor': 'A temperature is missing',
  'not.trouble': 'Doesn’t turn or doesn’t answer',
  // Why one couldn't be.
  'why.not_turning': '0 rpm at full speed',
  'why.no_reading': 'No speed reported',
  'why.same_speed': 'Same speed at every duty',
  'why.no_start': 'Didn’t start again',
  // How a run ended.
  'ended.stopped': 'Cancelled.',
  'ended.hot': 'Ended: too warm.',
  'ended.hotPart': 'Ended: {part} at {temp} °C.',
  'ended.sensor': 'Ended: a temperature is missing.',
  'ended.frozen': 'Ended: the CPU temperature stopped changing.',
  'ended.device': 'Ended: the device doesn’t answer.',
  'ended.stalled': 'Ended: the pump stood still.',
  'ended.sleep': 'Ended: the PC goes to sleep.',
  'ended.game': 'Ended: {game} started.',
  'ended.gpu_test': 'Ended: a graphics card test started.',
  'ended.changed': 'Ended: the fan’s settings changed.',
  'ended.page': 'Ended: the window lost touch with Candela.',
  'ended.time': 'Ended: it took too long.',
  'ended.crashed': 'Ended by an error in Candela.',
  back: 'The fans run on their settings again.',
});

/** The minutes one channel takes, about. */
const MINUTES = 2;

/** @typedef {{ device: string, channel: string, name: string, device_name: string, no_test: string | null }} Testable */

/** A whole number as the language writes it. @param {unknown} v */
const whole = (v) => formatNumber(Math.round(Number(v) || 0));

/**
 * What a measurement says in one line: "480–2100 rpm, stops below 24 %, starts at 30 %".
 * @param {import('../lib/fans.js').Measured} m
 */
export function measuredText(m) {
  const values = { low: whole(m.points[0]?.[1]), high: whole(m.points[m.points.length - 1]?.[1]), stops: whole(m.stops_below), starts: whole(m.starts_at) };
  return t(typeof m.stops_below === 'number' ? 'rangeStops' : 'range', values);
}

/** @param {unknown} part */
const partName = (part) => (part === 'gpu' ? t('gpu') : part === 'coolant' ? t('coolant') : 'CPU');

/** How a run ended, for everything but one that went through. @param {any} e */
function endedText(e) {
  if (e.how === 'hot' && Array.isArray(e.what)) return t('ended.hotPart', { part: partName(e.what[0]), temp: whole(e.what[1]) });
  if (e.how === 'game') return t('ended.game', { game: String(e.what || '') });
  return t(/** @type {any} */ (`ended.${e.how}`));
}

/** @param {{ device: string, channel: string }} c */
const keyOf = (c) => `${c.device}/${c.channel}`;

/**
 * Opens the dialog for `channels`, with `only` ticked, or every one that can be
 * measured now.
 * @param {Testable[]} channels
 * @param {{ device: string, channel: string } | null} [only]
 */
export function openFanTest(channels, only = null) {
  const life = new AbortController();
  const ready = channels.filter((c) => !c.no_test);
  const picked = new Set((only ? ready.filter((c) => keyOf(c) === keyOf(only)) : ready).map(keyOf));
  /** The run going on, or the one that was. @type {any} */
  let run = store.fans?.test?.running ? store.fans.test : null;
  /** It was started here: this dialog keeps it going. */
  let mine = false;
  let error = '';
  let starting = false;
  let ending = false;
  let told = 0;
  let telling = false;

  /** Takes the run as the service says it is. @param {any} next */
  function show(next) {
    const was = !!run?.running;
    if (next) run = next;
    if (was && !run.running) {
      ending = false;
      loadFans(true).catch(() => {});
    }
    d.requestUpdate();
  }

  async function begin() {
    if (starting || !picked.size) return;
    starting = true;
    error = '';
    d.requestUpdate();
    try {
      const list = channels.filter((c) => picked.has(keyOf(c))).map((c) => ({ device: c.device, channel: c.channel }));
      const first = await api.post('/api/fans/test', { channels: list });
      mine = true;
      told = performance.now();
      if (life.signal.aborted) { stop(); return; }
      show(first);
    } catch (e) {
      error = /** @type {any} */ (e)?.message || String(e);
    } finally {
      starting = false;
      d.requestUpdate();
    }
    await d.updateComplete;
    /** @type {any} */ (d.querySelector('[data-role="test-cancel"]'))?.focus();
  }

  /** Tells the service that the page is still there, every two seconds, and takes the run's state. */
  async function keep() {
    if (!mine || !run?.running || telling || performance.now() - told < 1800) return;
    telling = true;
    told = performance.now();
    try {
      show(await api.post('/api/fans/test/keep', { id: run.id }));
    } catch { /* no answer: the service ends the run by itself */ }
    telling = false;
  }

  /** Ends the run. @param {import('../lib/api.js').ApiOptions} [options] */
  const stop = (options) => api.post('/api/fans/test/stop', undefined, options);

  async function cancel() {
    if (!run?.running) { d.close(); return; }
    ending = true;
    d.requestUpdate();
    try {
      show(await stop());
    } catch (e) {
      error = /** @type {any} */ (e)?.message || String(e);
      ending = false;
      d.requestUpdate();
    }
  }

  const byDevice = () => {
    /** @type {Map<string, Testable[]>} */
    const groups = new Map();
    for (const c of channels) groups.set(c.device, [...(groups.get(c.device) || []), c]);
    return [...groups.values()];
  };

  const choose = () => html`<div class="fan-test">
    <p class="fan-test-lead"><span>${picked.size ? t('minutes', { n: picked.size * MINUTES }) : ''}</span><cd-help label=${t('about')} .text=${[t('help'), t('helpEnds')]}></cd-help></p>
    ${byDevice().map((list) => html`<section class="fan-test-group" aria-label=${list[0].device_name}>
      <h3>${list[0].device_name}</h3>
      <ul>${list.map((c) => html`<li data-key=${keyOf(c)}><cd-checkbox label=${sensorName(c.name)} ?disabled=${!!c.no_test || starting} .checked=${picked.has(keyOf(c))}
          @change=${(/** @type {Event} */ e) => { if (/** @type {any} */ (e.currentTarget).checked) picked.add(keyOf(c)); else picked.delete(keyOf(c)); d.requestUpdate(); }}></cd-checkbox>
        ${c.no_test ? html`<span class="fan-test-state">${t(/** @type {any} */ (`not.${c.no_test}`))}</span>` : nothing}</li>`)}</ul>
    </section>`)}
    ${error ? html`<cd-note tone="bad" text=${error}></cd-note>` : nothing}
  </div>`;

  /** What a channel of the run shows. @param {any} c */
  const stateOf = (c) => (c.state === 'done' ? measuredText(c.measured) : c.state === 'failed' ? t(/** @type {any} */ (`why.${c.why}`))
    : t(c.state === 'running' ? 'running' : c.state === 'waiting' ? 'waiting' : 'left'));

  const going = () => {
    /** @type {any[]} */
    const list = run.channels || [];
    const i = list.findIndex((c) => c.state === 'running' || c.state === 'waiting');
    const c = list[i];
    const several = new Set(list.map((x) => x.device)).size > 1;
    const values = c && { duty: whole(c.duty), rpm: typeof c.rpm === 'number' ? whole(c.rpm) : '–' };
    return html`<div class="fan-test">
      ${run.running && c ? html`<cd-progress label=${t('progress', { name: sensorName(c.name), i: i + 1, n: list.length })} .value=${(i + (Number(c.progress) || 0) / 100) / list.length}
          detail=${c.state !== 'running' ? '' : t(c.step === 'start' ? 'nowStart' : 'now', values)}></cd-progress>
        <ul class="fan-test-temps">${(run.temps || []).map((/** @type {any} */ x) => html`<li>${t('temp', { part: partName(x.part), temp: whole(x.temp), limit: whole(x.limit) })}</li>`)}</ul>` : nothing}
      <div class="fan-test-end" aria-live="polite">${!run.running && run.ended && run.ended.how !== 'done'
        ? html`<cd-note tone=${run.ended.how === 'stopped' ? nothing : 'warn'} text=${`${endedText(run.ended)} ${t('back')}`}></cd-note>` : nothing}${error
        ? html`<cd-note tone="bad" text=${error}></cd-note>` : nothing}</div>
      <ul class="fan-test-list">${list.map((x) => html`<li data-key=${keyOf(x)} data-state=${x.state}><span class="fan-test-name">${x.name}${several ? html` <span class="fan-test-device">${x.device_name}</span>` : nothing}</span>
        <span class="fan-test-state">${stateOf(x)}</span></li>`)}</ul>
    </div>`;
  };

  const foot = () => {
    const over = !!run && !run.running;
    return html`<cd-button data-role="test-cancel" label=${over ? t('close') : t('cancel')} ?primary=${over} ?busy=${ending} busy-label=${t('cancelling')} @click=${cancel}></cd-button>
      ${run ? nothing : html`<cd-button data-role="test-start" primary label=${t('start')} ?busy=${starting} busy-label=${t('starting')} ?disabled=${!picked.size} @click=${begin}></cd-button>`}`;
  };

  const d = openDialog({
    heading: t('title'), size: 'm', cls: 'fan-test-dialog',
    body: () => (run ? going() : choose()),
    footer: foot,
    onClose: () => {
      life.abort();
      if (mine && run?.running) stop().catch(() => {}).then(() => loadFans(true)).catch(() => {});
    },
  });
  on('fans-live', keep, life.signal);
  on('fans', () => { if (run && !mine) show(store.fans?.test); }, life.signal);
  // Another page of Candela, or none: the dialog goes, and the run with it.
  addEventListener('hashchange', () => d.close(), { signal: life.signal });
  addEventListener('pagehide', () => { if (mine && run?.running) stop({ keepalive: true }).catch(() => {}); }, { signal: life.signal });
  return d;
}
