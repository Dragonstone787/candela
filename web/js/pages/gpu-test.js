// @ts-check
// GPU stability test (`#/gpu-test`, `#/gpu-test/<card id>`), the page of the
// module `gpu_stability` (a tool; the Modules page's Open button leads here):
// runs game-like work on a graphics card and checks every result, and shows
// where the card was while it ran. The test writes nothing to the card; the "?"
// of Test a card says so, with what to close first and when it stops. The Performance page's Tune automatically
// (gpu-tune.js) starts tests and the automatic tuning on each card and links
// here: this page stays the full view, with every result (a search's runs too,
// their steps named with the values checked), the crash records and single steps.
//
// - Test a card: the card (the address names it), Quick, Thorough or one step
//   for some seconds, Start and Stop.
// - While a run goes: where it is, the wrong results so far, its readings over
//   time (<cd-run-charts>; from an older service a minute of clock and load), and
//   the steps.
// - Voltage and clock, the page's main picture: the clock the card held at each
//   voltage in the run going on, or in the result chosen under Results, with the
//   places where wrong results came (<cd-clock-chart>).
// - Results, newest first; Crashes, with what Candela watches for them, what
//   it can't read and how to allow it, and each crash's last seconds with
//   where it crashed.
//
// The status is asked every 3 s, the run going on every second, only while the
// page is open. The service's answers: docs/develop/api/gpu-stability-test.md, "GPU stability test".

import { PAGES, reportError } from '../core.js';
import { litPage } from '../base/page.js';
import { CdElement } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { api } from '../lib/api.js';
import { Series } from '../lib/series.js';
import { poll } from '../ui.js';
import { inSentence, messages } from '../lib/i18n.js';
import {
  cardHref, chosenCard, crashPoints, leftText, liveLine, progressOf, readingLine, runLength, runWhat,
  secondsOf, stateText, stateTone, stepItems, traceOf, whenText,
} from '../lib/gpu-test.js';
import { RunReadings } from '../lib/clock-chart.js';
import { gpuSaid, mhzText, secondsText } from '../lib/gpu-words.js';
import { confirmDialog } from '../kit/dialog.js';
import { toast } from '../kit/toast.js';
import '../kit/button.js';
import '../kit/card.js';
import '../kit/clock-chart.js';
import '../kit/display.js';
import '../kit/field.js';
import '../kit/graph.js';
import '../kit/help.js';
import '../kit/layout.js';
import '../kit/list.js';
import '../kit/progress.js';
import '../kit/run-charts.js';
import '../kit/segmented.js';
import '../kit/select.js';
import '../kit/stat.js';
import '../kit/steps.js';
import '../kit/table.js';

const say = messages('performance.test', {
  title: 'GPU stability test',
  sub: 'Runs game-like work on a graphics card and checks every result, to find clocks and voltages that aren’t stable before a game does.',
  loading: 'Loading…',
  failed: 'Couldn’t ask the service',
  older: 'This version of the Candela service has no GPU stability test.',
  moduleOff: 'The GPU stability test is off',
  modules: 'Open Modules',
  writesNothing: 'It writes nothing to your card',
  noVulkan: 'The test can’t run on this PC',
  noCards: 'No graphics card found',
  testCard: 'Test a card',
  card: 'Card',
  what: 'What to run',
  oneStep: 'One step',
  step: 'Step',
  seconds: 'Seconds',
  start: 'Start',
  starting: 'Starting…',
  stop: 'Stop',
  stopping: 'Stopping…',
  before: 'Close games and other heavy programs first: they would share the card with the test. The test stops by itself when the card gets too hot or isn’t the card it started on.',
  limits: 'It stops at {core} °C on the GPU, {hotspot} °C at its hot spot or {memory} °C on the memory.',
  presetHelp: '{n} steps: {names}.',
  matchedHow: 'Tested on the Vulkan device {device}, matched {how}.',
  cantTest: 'Can’t be tested',
  otherRun: 'A test is running on {name}.',
  running: '{what} on {card}',
  clock: 'Clock',
  voltage: 'Voltage',
  temperature: 'Temperature',
  power: 'Power',
  wrong: 'Wrong results',
  work: 'The test’s work',
  workSub: 'last second',
  graph: 'Clock and load',
  clockSeries: 'Clock',
  busySeries: 'The test’s work',
  loadSeries: 'Card load',
  steps: 'Steps',
  overTime: 'The run over time',
  chart: 'Voltage and clock',
  chartText: 'The clock the card held at each voltage under load. The larger a mark, the longer it was there; wrong results are marked where they came.',
  chartLive: 'This run so far',
  chartNone: 'Run a test, or choose a result under Results.',
  chartOf: '{what}, {when}',
  results: 'Results',
  resultsText: 'Each run, newest first. Choose one to see its voltages, clocks and steps. A run’s result is kept when it ends, and also when the PC crashed during it.',
  noResults: 'No results yet',
  onShow: 'On show',
  remove: 'Delete',
  removeRun: 'Delete this result?',
  removeRunText: 'Its steps and readings are deleted for good.',
  removeCrash: 'Delete this crash record?',
  removeCrashText: 'Its readings are deleted for good.',
  deleted: 'Deleted',
  crashes: 'Crashes',
  crashesText: 'While this module is on, Candela watches the system’s logs for the graphics driver failing, and keeps the card’s last seconds and the game that ran. It only reads them.',
  watching: 'What Candela watches',
  reading: 'Reading',
  cantRead: 'Can’t read',
  notWatching: 'Not watching',
  noCrashes: 'No crashes recorded',
  corrected: 'Corrected hardware errors',
  correctedLast: 'Last {when}',
  correctedText: 'Errors the PC corrected itself, often on a PCI Express port. They are counted, not kept as crashes.',
  repeats: '{n} times within a minute of each other, the last {when}',
  crashOf: 'Crash, {when}',
  where: 'Where it crashed',
  lastSeconds: 'The last seconds',
  fromLog: 'From the {source}:',
  duringTest: 'During the test: {step}',
  before0: 'at the crash',
  beforeS: '{s} s before',
  when: 'When',
  load: 'Load',
  matched: 'Vulkan: {device}',
  docTitle: 'GPU stability test – Candela',
  cantLoadResults: 'Couldn’t load the results',
  cantLoadResult: 'Couldn’t load the result',
  cantLoadCrashes: 'Couldn’t load the crash records',
  cantStart: 'Couldn’t start the test',
  cantStop: 'Couldn’t stop the test',
  cantDeleteResult: 'Couldn’t delete the result',
  cantDeleteCrash: 'Couldn’t delete the crash record',
  removeWhat: 'Delete {what}',
  span: '{from} to {to}',
  removeCrashOf: 'Delete the crash of {when}',
});


/** About how long a preset takes: whole minutes from one on. @param {number} s */
const aboutTime = (s) => secondsText(Math.round(s / 60) * 60 || s);
/** The temperatures it stops at. @param {Record<string, number>} l */
const limitsText = (l) => say('limits', { core: Math.round(l.core_c), hotspot: Math.round(l.hotspot_c), memory: Math.round(l.memory_c) });

/** The live view's state: on its way, running, cooling, done. */
const RUNNING = new Set(['starting', 'running', 'cooling']);
/** How much of the trace the graph shows: a minute. */
const SPAN = 60_000;

/** @typedef {Record<string, any>} Answer */

class GpuTestPage extends CdElement {
  static properties = {
    route: { attribute: false },
    status: { state: true },
    live: { state: true },
    runs: { state: true },
    run: { state: true },
    crashes: { state: true },
    read: { state: true },
    failed: { state: true },
    mode: { state: true },
    step: { state: true },
    seconds: { state: true },
    picked: { state: true },
  };

  /** The readings of the run going on, or of the last one. */
  #readings = new RunReadings();

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    /** GET /api/gpu-test. @type {Answer | null} */
    this.status = null;
    /** The run going on, or the last one (`GET /api/gpu-test/live`). @type {Answer | null} */
    this.live = null;
    /** @type {Answer[] | null} */
    this.runs = null;
    /** The result on show. @type {Answer | null} */
    this.run = null;
    /** @type {Answer | null} */
    this.crashes = null;
    /** Changes with every new reading of a run. */
    this.read = 0;
    /** '' or why the service gave no status; 'older' when it has no such page. */
    this.failed = '';
    /** `quick`, `thorough` or `step`. */
    this.mode = 'quick';
    this.step = '';
    /** @type {number | null} */
    this.seconds = null;
    /** The result chosen under Results ('' for the newest). */
    this.picked = '';
    /** When the last live answer came. */
    this.liveAt = 0;
    /** @type {{ clock: Series, busy: Series, load: Series } | null} */
    this.series = null;
    this.asked = '';
    /** @type {{ now(): void }} */
    this.livePoll = { now() {} };
  }

  connectedCallback() {
    super.connectedCallback();
    poll(() => this.#status(), 3000, this.life);
    this.livePoll = poll(() => this.#follow(), 1000, this.life);
  }

  /** @param {Map<string, unknown>} changed */
  willUpdate(changed) {
    if (!this.isConnected) return;
    const title = say('docTitle');
    if (document.title !== title) document.title = title;
    // Another card: its newest result, unless one was chosen.
    if (changed.has('route') && this.runs) this.#loadRun();
  }

  async #status() {
    try {
      const s = await api.get('/api/gpu-test');
      const first = !this.status;
      this.status = s;
      this.failed = '';
      if (!s?.installed) return;
      if (s.live) this.#takeLive(s.live);
      if (first) {
        this.#loadRuns();
        this.#loadCrashes();
        // No run since the service started: no readings to ask for.
        if (s.live) this.#ask();
      }
    } catch (e) {
      this.failed = e?.missing ? 'older' : String(e?.message ?? e);
    }
  }

  /** Its readings: the service keeps the last run's until the next one starts. */
  async #ask() {
    if (await this.#readings.ask((path) => api.get(path))) this.read++;
  }

  /** Follows the run going on, once a second. */
  async #follow() {
    if (!this.status?.installed || !this.live || !RUNNING.has(this.live.state)) return;
    this.#ask();
    try {
      const r = await api.get('/api/gpu-test/live');
      if (r?.live) this.#takeLive(r.live);
    } catch { /* the next poll asks again */ }
  }

  /** @param {Answer} live */
  #takeLive(live) {
    const was = this.live;
    this.live = live;
    this.liveAt = Date.now();
    const tr = traceOf(live, this.liveAt);
    this.series = {
      clock: Series.from(tr.t, tr.clock),
      busy: Series.from(tr.busyT, tr.busy),
      load: Series.from(tr.t, tr.load),
    };
    // A run that just ended is a result now: the list and the crashes again.
    if (was && RUNNING.has(was.state) && !RUNNING.has(live.state)) {
      this.picked = live.run_id;
      this.#loadRuns();
      this.#loadCrashes();
    }
  }

  async #loadRuns() {
    try {
      const r = await api.get('/api/gpu-test/runs');
      this.runs = Array.isArray(r?.runs) ? r.runs : [];
      this.#loadRun();
    } catch (e) { reportError(e, say('cantLoadResults')); }
  }

  /** The result on show: the one chosen, else the newest of the card on show. */
  async #loadRun() {
    const id = this.#shownId();
    if (!id) { this.run = null; return; }
    if (this.run?.id === id || this.asked === id) return;
    this.asked = id;
    try {
      const r = await api.get(`/api/gpu-test/runs/${encodeURIComponent(id)}`);
      if (this.#shownId() === id) this.run = r;
    } catch (e) { reportError(e, say('cantLoadResult')); } finally { this.asked = ''; }
  }

  #shownId() {
    const runs = this.runs ?? [];
    if (this.picked && runs.some((r) => r.id === this.picked)) return this.picked;
    const card = this.#card()?.id;
    return (runs.find((r) => r.card_id === card) ?? runs[0])?.id ?? '';
  }

  async #loadCrashes() {
    try { this.crashes = await api.get('/api/gpu-test/crashes'); } catch (e) { reportError(e, say('cantLoadCrashes')); }
  }

  #card() {
    return chosenCard(this.route, this.status?.cards ?? []);
  }

  /** @param {Event} e */
  #pickCard(e) {
    const id = /** @type {any} */ (e.currentTarget).value;
    this.picked = '';
    if (id) location.hash = cardHref(id);
  }

  /** @param {import('../kit/button.js').CdButton} button */
  async #start(button) {
    const card = this.#card();
    if (!card) return;
    /** @type {Record<string, unknown>} */
    const body = { card: card.id };
    if (this.mode === 'step') {
      const step = this.#stepOf();
      body.step = step?.kind;
      body.seconds = this.seconds ?? step?.seconds;
    } else body.preset = this.mode;
    await button.run(async () => {
      try {
        const r = await api.post('/api/gpu-test/start', body);
        if (r?.live) this.#takeLive(r.live);
        this.livePoll.now();
      } catch (e) { reportError(e, say('cantStart')); }
    });
  }

  /** @param {import('../kit/button.js').CdButton} button */
  async #stop(button) {
    await button.run(async () => {
      try {
        await api.post('/api/gpu-test/stop', {});
        if (this.live) this.live = { ...this.live, stopping: true };
        this.livePoll.now();
      } catch (e) { reportError(e, say('cantStop')); }
    });
  }

  /** @param {Answer} run */
  async #removeRun(run) {
    if (!await confirmDialog({ heading: say('removeRun'), message: say('removeRunText') })) return;
    try {
      await api.del(`/api/gpu-test/runs/${encodeURIComponent(run.id)}`);
      toast(say('deleted'), { kind: 'ok', timeout: 1800 });
      this.picked = '';
      this.run = null;
      await this.#loadRuns();
    } catch (e) { reportError(e, say('cantDeleteResult')); }
  }

  /** @param {Answer} crash */
  async #removeCrash(crash) {
    if (!await confirmDialog({ heading: say('removeCrash'), message: say('removeCrashText') })) return;
    try {
      await api.del(`/api/gpu-test/crashes/${encodeURIComponent(crash.id)}`);
      toast(say('deleted'), { kind: 'ok', timeout: 1800 });
      await this.#loadCrashes();
    } catch (e) { reportError(e, say('cantDeleteCrash')); }
  }

  /** The steps by kind, for their names. */
  get #names() {
    /** @type {Record<string, string>} */
    const out = {};
    for (const s of this.status?.steps ?? []) out[s.kind] = s.name;
    return out;
  }

  /** What a run was asked to do, and on which card. @param {Record<string, any>} run @param {Record<string, any>} s */
  #onCard(run, s) {
    return say('running', { what: runWhat(run, s.presets, this.#names), card: run.card_name });
  }

  #stepOf() {
    const steps = this.status?.steps ?? [];
    return steps.find((s) => s.kind === this.step) ?? steps[0] ?? null;
  }

  render() {
    return html`<cd-page heading=${say('title')}>${this.#body()}</cd-page>`;
  }

  #body() {
    const s = this.status;
    if (this.failed === 'older') return html`<cd-empty heading=${say('title')} text=${say('older')}></cd-empty>`;
    if (!s && this.failed) return html`<cd-note tone="bad" heading=${say('failed')} text=${this.failed}></cd-note>`;
    if (!s) return html`<cd-empty heading=${say('loading')}></cd-empty>`;
    if (!s.installed) {
      return html`<cd-empty heading=${say('moduleOff')}
        .actions=${html`<cd-button primary href="#/modules/gpu_stability" label=${say('modules')}></cd-button>`}></cd-empty>`;
    }
    return html`<cd-stack>
      ${s.vulkan?.available === false ? html`<cd-note tone="warn" heading=${say('noVulkan')} text=${gpuSaid(s.vulkan.problem)}></cd-note>` : nothing}
      ${this.#controls()}
      ${this.#liveCard()}
      ${this.#chart()}
      ${this.#results()}
      ${this.#crashes()}
    </cd-stack>`;
  }

  /** Test a card: which, what, Start and Stop. */
  #controls() {
    const s = /** @type {Answer} */ (this.status);
    const cards = Array.isArray(s.cards) ? s.cards : [];
    if (!cards.length) return html`<cd-card heading=${say('testCard')}><cd-empty heading=${say('noCards')}></cd-empty></cd-card>`;
    const card = /** @type {Answer} */ (this.#card());
    const presets = Array.isArray(s.presets) ? s.presets : [];
    const live = this.live;
    const going = !!live && RUNNING.has(live.state);
    const here = going && live?.card_id === card.id;
    const other = going && !here ? cards.find((c) => c.id === live?.card_id) : null;
    const preset = presets.find((p) => p.id === this.mode);
    const step = this.#stepOf();
    const options = [
      ...presets.map((p) => ({ value: p.id, label: `${gpuSaid(p.name)} · ${aboutTime(p.seconds)}` })),
      { value: 'step', label: say('oneStep') },
    ];
    // What the test is, that it writes nothing, what to close first and when it stops: behind the card's "?".
    const help = [say('sub'), s.writes_nothing ? `${say('writesNothing')}: ${gpuSaid(s.writes_nothing)}` : '', `${say('before')}${card.limits ? ` ${limitsText(card.limits)}` : ''}`,
      card.testable && card.device ? say('matchedHow', { device: card.device, how: gpuSaid(card.matched) }) : ''].filter(Boolean);
    return html`<cd-card heading=${say('testCard')} .help=${help}>
      <cd-split list="300px" detail="340px">
        <cd-stack>
          ${cards.length > 1 ? html`<cd-select label=${say('card')} .value=${card.id} @change=${(/** @type {Event} */ e) => this.#pickCard(e)}
            .options=${cards.map((c) => ({ value: c.id, label: c.testable ? c.name : `${c.name} (${inSentence(say('cantTest'))})` }))}></cd-select>` : nothing}
          <cd-list label=${say('card')}>
            <cd-item icon="k-gpu" heading=${card.name} description=${readingLine(card.reading)}
              status=${card.testable ? (card.device ? say('matched', { device: card.device }) : '') : gpuSaid(card.why_not)} tone=${card.testable ? nothing : 'warn'}></cd-item>
          </cd-list>
        </cd-stack>
        <cd-stack>
          <cd-segmented label=${say('what')} .value=${this.mode} .options=${options}
            help=${preset ? say('presetHelp', { n: preset.steps.length, names: preset.steps.map((x) => gpuSaid(x.name)).join(', ') }) : gpuSaid(step?.about)}
            @change=${(/** @type {Event} */ e) => { this.mode = /** @type {any} */ (e.currentTarget).value; }}></cd-segmented>
          ${this.mode === 'step' && step ? html`<cd-grid min="160px" gap="s">
            <cd-select label=${say('step')} .value=${step.kind} .options=${(s.steps ?? []).map((x) => ({ value: x.kind, label: gpuSaid(x.name) }))}
              @change=${(/** @type {Event} */ e) => { this.step = /** @type {any} */ (e.currentTarget).value; this.seconds = null; }}></cd-select>
            <cd-field type="number" integer label=${say('seconds')} unit="s" .min=${step.min_seconds} .max=${step.max_seconds} .value=${this.seconds ?? step.seconds}
              @change=${(/** @type {Event} */ e) => { this.seconds = secondsOf(String(/** @type {any} */ (e.currentTarget).value ?? ''), step); }}></cd-field>
          </cd-grid>` : nothing}
          ${other ? html`<cd-note tone="warn" text=${say('otherRun', { name: other.name })}></cd-note>` : nothing}
          <cd-toolbar>
            ${here
              ? html`<cd-button danger icon="stop" label=${live?.stopping ? say('stopping') : say('stop')} ?disabled=${!!live?.stopping}
                  @click=${(/** @type {Event} */ e) => this.#stop(/** @type {any} */ (e.currentTarget))}></cd-button>`
              : html`<cd-button primary icon="play" label=${say('start')} busy-label=${say('starting')} ?disabled=${!card.testable || going || s.vulkan?.available === false}
                  @click=${(/** @type {Event} */ e) => this.#start(/** @type {any} */ (e.currentTarget))}></cd-button>`}
          </cd-toolbar>
        </cd-stack>
      </cd-split>
    </cd-card>`;
  }

  /** The run going on: where it is, the readings, the trace, the steps. */
  #liveCard() {
    const live = this.live;
    // A run that ended is a result: the section below shows it, with its steps and why it ended.
    if (!live || !RUNNING.has(live.state)) return nothing;
    const s = /** @type {Answer} */ (this.status);
    const r = live.reading ?? {};
    const lim = live.limits ?? {};
    const busy = Array.isArray(live.busy) ? live.busy.slice(-10) : [];
    const work = busy.length ? busy.reduce((a, b) => a + b, 0) / busy.length : null;
    const failed = (live.steps ?? []).some((x) => x.state === 'fail');
    const tone = live.errors > 0 || failed ? 'bad' : '';
    // Its readings over time; an older service has none, only the last minute.
    const over = this.#readings.of(live.run_id) ? this.#readings : null;
    const graph = !over && this.series ? [
      { key: 'clock', label: say('clockSeries'), unit: 'MHz', digits: 0, data: this.series.clock, color: 1 },
      { key: 'busy', label: say('busySeries'), unit: '%', digits: 0, data: this.series.busy, color: 2, axis: 'right' },
      { key: 'load', label: say('loadSeries'), unit: '%', digits: 0, data: this.series.load, color: 3, axis: 'right' },
    ] : [];
    return html`<cd-card heading=${this.#onCard(live, s)}>
      <cd-stack>
        <cd-progress label=${liveLine(live)} .value=${progressOf(live)} detail=${leftText(live)} tone=${tone || nothing}></cd-progress>
        ${live.errors_text ? html`<cd-note tone="bad" icon="warn" heading=${say('wrong')} text=${gpuSaid(live.errors_text)}></cd-note>` : nothing}
        <cd-grid min="128px" gap="s">
          ${over ? nothing : html`<cd-stat rows="1" label=${say('clock')} kind="clock" unit="MHz" .digits=${0} .value=${r.clock_mhz ?? NaN} ?loading=${r.clock_mhz == null}></cd-stat>`}
          ${live.voltage ? html`<cd-stat rows="1" label=${say('voltage')} kind="voltage" unit="mV" .digits=${0} .value=${r.voltage_mv ?? NaN} ?loading=${r.voltage_mv == null}></cd-stat>` : nothing}
          <cd-stat rows="1" label=${say('temperature')} kind="temperature" unit="°C" .digits=${0} .value=${r.temp_c ?? NaN} ?loading=${r.temp_c == null}
            .warn=${typeof lim.core_c === 'number' ? lim.core_c - 5 : NaN} .limit=${lim.core_c ?? NaN}></cd-stat>
          ${over ? nothing : html`<cd-stat rows="1" label=${say('power')} kind="power" unit="W" .digits=${0} .value=${r.power_w ?? NaN} ?loading=${r.power_w == null}></cd-stat>`}
          <cd-stat rows="1" label=${say('wrong')} .digits=${0} .value=${live.errors ?? 0} tone=${live.errors > 0 ? 'bad' : nothing}></cd-stat>
          <cd-stat rows="1" label=${say('work')} kind="load" unit="%" .digits=${0} sub=${say('workSub')} .value=${work ?? NaN} ?loading=${work == null}></cd-stat>
        </cd-grid>
        ${over ? html`<cd-run-charts label=${say('overTime')} .points=${over.points} .groups=${over.groups} .powerLimit=${over.powerLimit} .pinRating=${over.pinRating} .names=${this.#names}></cd-run-charts>`
          : html`<cd-graph label=${say('graph')} rows="2" .span=${SPAN} .series=${graph}></cd-graph>`}
        <cd-steps label=${say('steps')} .steps=${stepItems(live.steps, this.#names)}></cd-steps>
      </cd-stack>
    </cd-card>`;
  }

  /** A run's clock at each voltage: from its readings while the service has them, else from its coverage. @param {string} label @param {Answer} run @param {string} id */
  #clocks(label, run, id) {
    const r = this.#readings.of(id) ? this.#readings : null;
    return html`<cd-clock-chart label=${label} run=${id} .points=${r?.points ?? []} .groups=${r?.groups ?? []} .cells=${run.coverage ?? []}></cd-clock-chart>`;
  }

  /** The page's main picture: the voltages and clocks of the run going on, or of the result on show. */
  #chart() {
    const live = this.live;
    const card = this.#card();
    const going = !!live && RUNNING.has(live.state) && (!card || live.card_id === card.id);
    const run = this.run;
    const s = /** @type {Answer} */ (this.status);
    const hint = going ? say('chartLive') : run ? say('chartOf', { what: this.#onCard(run, s), when: whenText(run.started_ms) }) : '';
    const actions = !going && run ? html`<cd-button small ghost icon="trash" label=${say('remove')} full-label=${say('removeWhat', { what: hint })}
      @click=${() => this.#removeRun(run)}></cd-button>` : nothing;
    return html`<cd-section heading=${say('chart')} help=${say('chartText')} .actions=${actions}>
      ${going ? html`<cd-stack>
            <cd-toolbar text=${say('chartOf', { what: this.#onCard(live, s), when: inSentence(say('chartLive')) })}></cd-toolbar>
            ${this.#clocks(`${say('chart')}, ${inSentence(say('chartLive'))}`, live, live.run_id ?? '')}
          </cd-stack>`
        : run ? html`<cd-stack>
            <cd-toolbar text=${hint}>
              <cd-badge tone=${stateTone(run.state) || nothing}>${stateText(run.state)}</cd-badge>
            </cd-toolbar>
            ${run.reason ? html`<cd-note tone=${stateTone(run.state) || nothing} text=${gpuSaid(run.reason)}></cd-note>` : nothing}
            ${this.#clocks(`${say('chart')}, ${hint}`, run, run.id)}
            <cd-steps label=${say('steps')} .steps=${stepItems(run.steps, this.#names)}></cd-steps>
            ${Array.isArray(run.notes) && run.notes.length ? html`<cd-prose><p>${run.notes.map((/** @type {string} */ n) => gpuSaid(n)).join(' ')}</p></cd-prose>` : nothing}
          </cd-stack>`
          : html`<cd-empty heading=${say('noResults')} text=${say('chartNone')}></cd-empty>`}
    </cd-section>`;
  }

  /** Each run, newest first; choosing one shows it. */
  #results() {
    const runs = this.runs;
    const s = /** @type {Answer} */ (this.status);
    const shown = this.run?.id;
    return html`<cd-section heading=${say('results')} help=${say('resultsText')}>
      ${!runs ? html`<cd-empty heading=${say('loading')}></cd-empty>`
        : !runs.length ? html`<cd-empty heading=${say('noResults')}></cd-empty>`
          : html`<cd-list label=${say('results')}>${repeat(runs, (r) => r.id, (r) => html`<cd-item open
              heading=${this.#onCard(r, s)}
              description=${[whenText(r.started_ms), runLength(r), Array.isArray(r.clock_span) ? say('span', { from: mhzText(r.clock_span[0]), to: mhzText(r.clock_span[1]) }) : ''].filter(Boolean).join(' · ')}
              status=${gpuSaid(r.reason)} tone=${r.state === 'fail' ? 'bad' : r.state === 'no_verdict' ? 'warn' : nothing}
              value=${r.id === shown ? say('onShow') : ''}
              .end=${html`<cd-badge tone=${stateTone(r.state) || nothing}>${stateText(r.state)}</cd-badge>`}
              @open=${() => { this.picked = r.id; this.run = null; this.#loadRun(); }}></cd-item>`)}</cd-list>`}
    </cd-section>`;
  }

  /** What the watcher reads, and each crash with where it happened. */
  #crashes() {
    const c = this.crashes;
    const watcher = c?.watcher ?? this.status?.watcher;
    const list = Array.isArray(c?.crashes) ? c.crashes : null;
    const sources = Array.isArray(watcher?.sources) ? watcher.sources : [];
    return html`<cd-section heading=${say('crashes')} help=${say('crashesText')}>
      <cd-stack>
        <cd-list label=${say('watching')}>
          ${sources.length ? sources.map((x) => html`<cd-item heading=${gpuSaid(x.name)} status=${x.reading ? '' : gpuSaid(x.problem)} description=${x.reading ? '' : gpuSaid(x.how_to_allow)}
            tone=${x.reading ? nothing : 'warn'} .end=${html`<cd-badge tone=${x.reading ? 'ok' : 'warn'}>${x.reading ? say('reading') : say('cantRead')}</cd-badge>`}></cd-item>`)
            : html`<cd-item heading=${say('notWatching')}></cd-item>`}
        </cd-list>
        ${c?.corrected?.count ? html`<cd-list label=${say('corrected')}><cd-item data-role="corrected" heading=${say('corrected')} description=${say('correctedLast', { when: whenText(c.corrected.last_ms) })}
          value=${Number(c.corrected.count).toLocaleString()} .end=${html`<cd-help label=${say('corrected')} .text=${say('correctedText')}></cd-help>`}></cd-item></cd-list>` : nothing}
        ${!list ? html`<cd-empty heading=${say('loading')}></cd-empty>`
          : !list.length ? html`<cd-empty heading=${say('noCrashes')}></cd-empty>`
            : repeat(list, (x) => x.id, (x) => this.#crash(x))}
      </cd-stack>
    </cd-section>`;
  }

  /** @param {Answer} x */
  #crash(x) {
    const readings = Array.isArray(x.readings) ? x.readings : [];
    const last = x.last ?? readings[readings.length - 1] ?? null;
    const at = typeof x.at_ms === 'number' ? x.at_ms : last?.at_ms;
    /** @type {import('../kit/table.js').TableColumn<Answer>[]} */
    const columns = [
      { key: 'before', label: say('when'), value: (r) => r.before, cell: (r) => (r.before ? say('beforeS', { s: r.before }) : say('before0')) },
      { key: 'clock_mhz', label: say('clock'), align: 'end', cell: (r) => (r.clock_mhz == null ? '–' : mhzText(r.clock_mhz)) },
      { key: 'voltage_mv', label: say('voltage'), align: 'end', cell: (r) => (r.voltage_mv == null ? '–' : `${Math.round(r.voltage_mv)} mV`) },
      { key: 'temp_c', label: say('temperature'), align: 'end', cell: (r) => (r.temp_c == null ? '–' : `${Math.round(r.temp_c)} °C`) },
      { key: 'power_w', label: say('power'), align: 'end', cell: (r) => (r.power_w == null ? '–' : `${Math.round(r.power_w)} W`) },
      { key: 'load_pct', label: say('load'), align: 'end', cell: (r) => (r.load_pct == null ? '–' : `${Math.round(r.load_pct)} %`) },
    ];
    const rows = readings.map((r, i) => ({ ...r, key: `r${i}`, before: typeof at === 'number' ? Math.max(0, Math.round((at - r.at_ms) / 1000)) : 0 })).reverse();
    return html`<cd-card heading=${say('crashOf', { when: whenText(at) })} hint=${x.card_name ?? ''}
      .actions=${html`<cd-button small ghost icon-only icon="trash" label=${say('removeCrashOf', { when: whenText(at) })} @click=${() => this.#removeCrash(x)}></cd-button>`}>
      <cd-split list="300px" detail="340px">
        <cd-stack>
          <cd-prose><p>${gpuSaid(x.summary)}</p>${x.repeats > 0 ? html`<p data-role="repeats">${say('repeats', { n: x.repeats + 1, when: whenText(x.last_ms) })}</p>` : nothing}${x.test ? html`<p>${say('duringTest', { step: gpuSaid(String(x.test)) })}</p>` : nothing}<p>${say('fromLog', { source: gpuSaid(x.source) })} <code>${x.text}</code></p></cd-prose>
          ${readings.length ? html`<cd-clock-chart small label=${say('where')} .points=${crashPoints(readings)} .mark=${last ? { clock_mhz: last.clock_mhz, volt_mv: last.voltage_mv } : null}></cd-clock-chart>` : nothing}
        </cd-stack>
        ${readings.length ? html`<cd-table label=${say('lastSeconds')} .columns=${columns} .rows=${rows} .height=${260}></cd-table>` : nothing}
      </cd-split>
    </cd-card>`;
  }
}
customElements.define('cd-gpu-test-page', GpuTestPage);

PAGES['gpu-test'] = litPage('cd-gpu-test-page', { title: say('title'), key: () => 'gpu-test' });
