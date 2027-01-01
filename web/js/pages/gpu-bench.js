// @ts-check
// The Performance page's Benchmark tab (#/performance/<card>/bench): Candela's own
// benchmark and the installed ones it can record, the run going on, and a card's
// results held against one of them. Part of the module `gpu_stability`; only on the PC
// Candela runs on. The service’s answers: the API page “GPU benchmark”.
//
// - One button starts Candela's own, a button each the programs found on this PC
//   (three at most; "More" has the others, and those not found with their makers' pages).
// - While one runs: what it does, its time left, its live values and readings over time,
//   Stop. In a program that Candela only opens, one line says what to do there.
// - Results of one benchmark at a time (only the same one in the same version compares),
//   each with its difference from the reference: a stock result, or a chosen one. A
//   result's menu has every value beside the reference's, its name and Delete.

import { on, reportError } from '../core.js';
import { CdElement } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { api } from '../lib/api.js';
import { poll, promptDialog } from '../ui.js';
import { formatDate, formatNumber, formatTime, messages } from '../lib/i18n.js';
import { gpuSaid, mhzText, mvText, secondsText } from '../lib/gpu-words.js';
import { whenText } from '../lib/gpu-test.js';
import { RunReadings } from '../lib/clock-chart.js';
import { counts, detailOf, differs, figureOf, groupsOf, nameOf, num, percentText, perWatt, referenceOf, shown } from '../lib/gpu-bench.js';
import { confirmDialog, openDialog } from '../kit/dialog.js';
import { tuneInstalled } from './gpu-tune.js';
import '../kit/button.js';
import '../kit/card.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/layout.js';
import '../kit/menu.js';
import '../kit/progress.js';
import '../kit/run-charts.js';
import '../kit/select.js';
import '../kit/table.js';

/** The words it shows, in one place for translating. */
const say = messages('performance.bench', {
  loading: 'Loading…',
  absent: 'The benchmark comes with the GPU stability test, which is off.',
  modules: 'Open Modules',
  older: 'This version of the Candela service has no benchmark.',
  onlyHere: 'The benchmark runs only from the PC Candela is on.',
  heading: 'Benchmark',
  about: 'About the benchmark',
  aboutOwn: 'Candela’s own does the same work every time ({time}), so results compare. It writes nothing to the card. Close games and other heavy programs first.',
  aboutPrograms: 'Candela can also open an installed benchmark and record the card and the frames while it runs. In most of them you start the test yourself.',
  start: 'Start benchmark',
  startProgram: 'Start {name}',
  starting: 'Starting…',
  more: 'More',
  morePrograms: 'More programs',
  installed: 'On this PC',
  notFound: 'Not found on this PC',
  cant: 'Candela’s benchmark can’t run on this card',
  busy: 'A test or a search is running.',
  elsewhere: 'A benchmark runs on {name}.',
  own: 'Candela’s benchmark',
  'state.starting': 'Starting',
  'state.warming': 'Warming up',
  'state.running': 'Running',
  'state.recording': 'Recording {name}',
  'state.finishing': 'Finishing',
  now: 'Start the test in {name} now',
  nowText: 'Candela records it by itself.',
  // A test the user started; one that Candela started.
  recordingText: 'Ends by itself after the test, or with Finish.',
  recordingItself: 'Ends by itself after the test.',
  left: '{time} left',
  stop: 'Stop',
  finish: 'Finish',
  stopping: 'Stopping…',
  fps: 'FPS',
  power: 'Power',
  clock: 'Clock',
  temperature: 'Temperature',
  overTime: 'The run over time',
  results: 'Results',
  setAside: 'Earlier results couldn’t be read',
  setAsideText: 'Their file was damaged and is kept as results.json.bad. New results are kept again.',
  newer: 'Results from a newer version of Candela',
  newerText: 'They aren’t shown, and new results aren’t kept until that version is installed again.',
  unreadable: 'Results can’t be read',
  none: 'No results yet',
  noneText: 'Run it at stock first, then again with your values.',
  which: 'Benchmark',
  against: 'Compare with',
  nothing: 'Nothing',
  onCard: 'On the card',
  score: 'Score',
  low: '1 % low',
  perWatt: 'Per watt',
  scorePerWatt: 'Score per watt',
  fpsPerWatt: 'FPS per watt',
  gpu: 'GPU',
  hotspot: 'Hot spot',
  vram: 'VRAM',
  date: 'Date',
  reference: 'Reference',
  stopped: 'Stopped',
  failed: 'Failed',
  why: 'Why',
  moreFor: 'More for {name}',
  details: 'All values',
  compare: 'Compare with this',
  rename: 'Rename…',
  remove: 'Delete…',
  renameTitle: 'Name this result',
  name: 'Name',
  save: 'Save',
  tooLong: 'Use at most {max} characters.',
  removeTitle: 'Delete “{name}”?',
  removeText: 'The result from {when} is deleted for good.',
  value: 'Value',
  difference: 'Difference',
  averages: 'Averages; for the temperatures and the pin current, the highest value.',
  voltage: 'Voltage',
  energy: 'Energy',
  maxGpu: 'GPU, highest',
  maxHotspot: 'Hot spot, highest',
  maxVram: 'VRAM, highest',
  pin: 'Busiest pin, highest',
  limited: 'At its power limit',
  yes: 'Mostly',
  no: 'No',
  measured: 'Measured for',
  driver: 'Driver',
  cantStart: 'Couldn’t start the benchmark',
  cantStop: 'Couldn’t stop it',
  cantRename: 'Couldn’t rename the result',
  cantDelete: 'Couldn’t delete the result',
});

/** @typedef {import('../lib/gpu-bench.js').Result} Result */
/** @typedef {{ id: string, name: string, found: boolean, mode: 'itself' | 'you', website: string }} Program */
/** @typedef {import('../kit/button.js').CdButton} Button */

/** How often the service is asked while nothing runs, every how many seconds. */
const IDLE_S = 4;
/** Programs with a button of their own; the others are under "More". */
const BUTTONS = 3;
/** The longest name the service takes. */
const MAX_NAME = 60;

/** The day and the time of a result, a line each: "24 Dec", "18:40". */
const dayText = (/** @type {number} */ ms) => formatDate(ms, { day: 'numeric', month: 'short' });
const timeText = (/** @type {number} */ ms) => formatTime(ms);

/** A maker's page in a browser window of its own. @param {string} url */
const openPage = (url) => { window.open(url, '_blank', 'noopener,noreferrer'); };

export class CdGpuBench extends CdElement {
  static properties = {
    card: {},
    busy: { type: Boolean },
    answer: { state: true },
    bench: { state: true },
    against: { state: true },
    read: { state: true },
  };

  #readings = new RunReadings();
  /** @type {{ now(): void }} */
  #ask = { now() {} };
  #tick = 0;

  constructor() {
    super();
    /** The card's id (as in `GET /api/gpu`). */
    this.card = '';
    /** A test or a search runs: a benchmark can't start. */
    this.busy = false;
    /** `GET /api/gpu-bench`; a word while there is no answer to show. @type {any | 'loading' | 'absent' | 'older' | 'remote'} */
    this.answer = 'loading';
    /** The benchmark on show (a group's key), '' for the one measured last. */
    this.bench = '';
    /** The result the others are held against, '' for the usual one, 'none' for none. */
    this.against = '';
    /** Changes with every new reading of the run. */
    this.read = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    this.#ask = poll(() => this.#look(), 1000, this.life);
    // Turned on or off on the Modules page, or by another window: asked at once.
    let was = tuneInstalled();
    on('status', () => {
      const is = tuneInstalled();
      if (is !== was && is !== null) { was = is; this.#now(); }
    }, this.life);
  }

  /** Asks the service: every second while a benchmark runs, now and then otherwise. */
  async #look() {
    const run = typeof this.answer === 'object' ? this.answer.running : null;
    if (!run && this.#tick++ % IDLE_S) return;
    if (tuneInstalled() === false) { this.answer = 'absent'; return; }
    try {
      const now = await api.get('/api/gpu-bench');
      this.answer = now && typeof now === 'object' ? now : 'older';
    } catch (e) {
      const why = /** @type {any} */ (e);
      if (why?.status === 404 || why?.missing) this.answer = 'older';
      else if (why?.status === 403) this.answer = 'remote';
      return; // Any other failure: what was there stays, the next look asks again.
    }
    if (this.answer.running?.card === this.card && await this.#readings.ask((path) => api.get(path))) this.read++;
  }

  /** Asks again at once. */
  #now() {
    this.#tick = 0;
    this.#ask.now();
  }

  /** @param {Button | null} button @param {string | null} program */
  async #start(button, program) {
    const send = async () => {
      try {
        const begun = await api.post('/api/gpu-bench/start', { card: this.card, program });
        if (begun?.running && typeof this.answer === 'object') this.answer = { ...this.answer, running: begun.running };
      } catch (e) { reportError(e, say('cantStart')); }
      this.#now();
    };
    if (button) await button.run(send); else await send();
  }

  /** @param {Button} button */
  async #stop(button) {
    await button.run(async () => {
      try { await api.post('/api/gpu-bench/stop', {}); } catch (e) { reportError(e, say('cantStop')); }
      this.#now();
    });
  }

  /** @param {Result} r */
  async #rename(r) {
    const name = await promptDialog({
      title: say('renameTitle'), label: say('name'), value: r.name, placeholder: detailOf({ ...r, name: 'x' }), confirm: say('save'),
      validate: (v) => (v.length > MAX_NAME ? say('tooLong', { max: MAX_NAME }) : ''),
    });
    if (name === null || name === r.name) return;
    try { await api.put(`/api/gpu-bench/results/${encodeURIComponent(r.id)}`, { name }); } catch (e) { reportError(e, say('cantRename')); }
    this.#now();
  }

  /** @param {Result} r */
  async #remove(r) {
    if (!await confirmDialog({ heading: say('removeTitle', { name: nameOf(r) }), message: say('removeText', { when: whenText(r.at) }) })) return;
    try {
      await api.del(`/api/gpu-bench/results/${encodeURIComponent(r.id)}`);
      if (this.against === r.id) this.against = '';
    } catch (e) { reportError(e, say('cantDelete')); }
    this.#now();
  }

  render() {
    const s = this.answer;
    if (s === 'loading') return html`<p class="help" role="status">${say('loading')}</p>`;
    if (s === 'absent') return html`<cd-empty data-role="bench-absent" heading=${say('absent')}
      .actions=${html`<cd-button primary href="#/modules/gpu_stability" label=${say('modules')}></cd-button>`}></cd-empty>`;
    if (typeof s === 'string') return html`<cd-empty data-role="bench-none" heading=${say(s === 'remote' ? 'onlyHere' : 'older')}></cd-empty>`;
    const run = s.running ?? null;
    return html`<div class="gpu-tab gpu-bench">
      ${run?.card === this.card ? this.#running(run, s.programs) : this.#choose(s, run)}
      ${this.#unread(s.results_unread)}
      ${this.#results(groupsOf(s.results, this.card))}
    </div>`;
  }

  /** What can be started: Candela's own, the programs found, and the others behind "More". @param {any} s @param {any} run */
  #choose(s, run) {
    const card = (Array.isArray(s.cards) ? s.cards : []).find((/** @type {any} */ c) => c?.id === this.card);
    /** @type {Program[]} */
    const programs = Array.isArray(s.programs) ? s.programs.filter((/** @type {any} */ p) => p && typeof p.id === 'string') : [];
    const found = programs.filter((p) => p.found);
    const others = programs.filter((p) => !p.found);
    const off = !!run || this.busy;
    const why = run ? say('elsewhere', { name: (s.cards ?? []).find((/** @type {any} */ c) => c.id === run.card)?.name ?? run.card }) : this.busy ? say('busy') : '';
    /** @type {import('../kit/menu.js').MenuItem[]} */
    const more = [
      ...(found.length > BUTTONS ? [{ group: say('installed') }, ...found.slice(BUTTONS).map((p) => ({ label: p.name, icon: 'play', disabled: off, run: () => { this.#start(null, p.id); } }))] : []),
      ...(others.length ? [{ group: say('notFound') }, ...others.map((p) => ({ label: p.name, icon: 'external', disabled: !p.website, run: () => openPage(p.website) }))] : []),
    ];
    return html`<section class="gpu-block gpu-bench-start" aria-label=${say('heading')}>
      ${card?.can ? nothing : html`<cd-note tone="warn" data-role="bench-cant" heading=${say('cant')} text=${gpuSaid(card?.why)}></cd-note>`}
      <cd-toolbar>
        <cd-button primary icon="play" data-role="start-bench" label=${say('start')} busy-label=${say('starting')} ?disabled=${off || !card?.can}
          @click=${(/** @type {Event} */ e) => this.#start(/** @type {any} */ (e.currentTarget), null)}></cd-button>
        ${repeat(found.slice(0, BUTTONS), (p) => p.id, (p) => html`<cd-button data-program=${p.id} label=${p.name} full-label=${say('startProgram', { name: p.name })}
          busy-label=${say('starting')} ?disabled=${off} @click=${(/** @type {Event} */ e) => this.#start(/** @type {any} */ (e.currentTarget), p.id)}></cd-button>`)}
        ${more.length ? html`<cd-menu label=${say('morePrograms')} .items=${more}><cd-button ghost icon="down" data-role="more-programs" label=${say('more')}
          full-label=${say('morePrograms')}></cd-button></cd-menu>` : nothing}
        <cd-help label=${say('about')} .text=${[say('aboutOwn', { time: secondsText(num(s.seconds) ? s.seconds : 96) }), say('aboutPrograms')]}></cd-help>
      </cd-toolbar>
      ${why ? html`<p class="help" data-role="bench-busy">${why}</p>` : nothing}
    </section>`;
  }

  /** The run going on on this card. @param {any} run @param {Program[] | undefined} programs */
  #running(run, programs) {
    // The service names the program by its id; its name and who starts its test are in the list.
    const known = typeof run.program === 'string' ? programs?.find((p) => p?.id === run.program) : undefined;
    const name = known?.name ?? (typeof run.program === 'string' ? run.program : '');
    const waits = run.state === 'waiting';
    const recording = run.state === 'recording';
    // A test the user started is theirs to end: what is recorded stays a result. One that Candela started is stopped.
    const finish = recording && known?.mode !== 'itself';
    const total = num(run.total_s) && run.total_s > 0 ? run.total_s : 0;
    const part = run.part_name ? gpuSaid(run.part_name) : run.state === 'recording' ? say('state.recording', { name })
      : ['starting', 'warming', 'running', 'finishing'].includes(run.state) ? say(/** @type {any} */ (`state.${run.state}`)) : '';
    const left = total ? say('left', { time: secondsText(Math.max(0, Math.ceil((total - (run.elapsed_s ?? 0)) / 5) * 5)) }) : recording ? say(finish ? 'recordingText' : 'recordingItself') : '';
    const live = run.live ?? {};
    const r = this.#readings.of(run.id) ? this.#readings : null;
    // With the run's charts, which head each line with its value now, only the frames are said here.
    /** @type {[string, string, string][]} */
    const values = [
      [say('fps'), shown(live.fps), ''],
      ...(r ? [] : /** @type {[string, string, string][]} */ ([[say('power'), num(live.power_w) ? formatNumber(Math.round(live.power_w)) : '–', 'W'],
        [say('clock'), num(live.clock_mhz) ? formatNumber(Math.round(live.clock_mhz)) : '–', 'MHz'],
        [say('temperature'), num(live.temp_c) ? formatNumber(Math.round(live.temp_c)) : '–', '°C']])),
    ];
    const stop = html`<cd-button small ?danger=${!finish} ?primary=${finish} icon=${finish ? 'check' : 'stop'} data-role="stop-bench"
      label=${run.stopping ? say('stopping') : finish ? say('finish') : say('stop')} busy-label=${say('stopping')} ?disabled=${!!run.stopping || run.state === 'finishing'}
      @click=${(/** @type {Event} */ e) => this.#stop(/** @type {any} */ (e.currentTarget))}></cd-button>`;
    return html`<cd-card class="gpu-bench-live" data-role="bench-live" heading=${name || say('own')} .actions=${stop}>
      <cd-stack>
        ${waits ? html`<cd-note tone="info" data-role="bench-now" heading=${say('now', { name })} text=${say('nowText')}></cd-note>`
          : html`<cd-progress label=${part} .value=${total ? Math.min(1, (run.elapsed_s ?? 0) / total) : null} detail=${left}></cd-progress>
            <dl class="gpu-bench-values" ?data-one=${values.length === 1}>${values.map(([label, v, unit]) => html`<div><dt>${label}</dt><dd>${v}${unit ? html` <span>${unit}</span>` : nothing}</dd></div>`)}</dl>
            ${r ? html`<cd-run-charts label=${say('overTime')} .points=${r.points} .groups=${r.groups} .powerLimit=${r.powerLimit} .pinRating=${r.pinRating}></cd-run-charts>` : nothing}`}
      </cd-stack>
    </cd-card>`;
  }

  /** Why the saved results aren't shown, if they aren't. @param {{ kind?: string, detail?: string } | null | undefined} u */
  #unread(u) {
    if (!u?.kind) return nothing;
    const [heading, text] = u.kind === 'set_aside' ? [say('setAside'), say('setAsideText')]
      : u.kind === 'newer' ? [say('newer'), say('newerText')]
      : [say('unreadable'), String(u.detail ?? '')];
    return html`<cd-note tone="warn" data-role="bench-unread" heading=${heading} text=${text}></cd-note>`;
  }

  /** The results of one benchmark, held against one of them. @param {ReturnType<typeof groupsOf>} groups */
  #results(groups) {
    const g = groups.find((x) => x.key === this.bench) ?? groups[0];
    if (!g) {
      return html`<section class="gpu-block" aria-label=${say('results')}><h3>${say('results')}</h3>
        <cd-empty data-role="no-bench-results" heading=${say('none')} text=${say('noneText')}></cd-empty></section>`;
    }
    const ref = referenceOf(g.results, this.against);
    const done = g.results.filter((r) => r.state === 'done');
    return html`<section class="gpu-block" data-role="bench-results" aria-label=${say('results')}>
      <div class="gpu-block-head-row">
        <h3>${say('results')}</h3>
        <div class="gpu-bench-pick">
          ${groups.length > 1 ? html`<cd-select small inline data-role="which" label=${say('which')} .value=${g.key} .options=${groups.map((x) => ({ value: x.key, label: x.name }))}
            @change=${(/** @type {Event} */ e) => { this.bench = String(/** @type {any} */ (e.currentTarget).value); this.against = ''; }}></cd-select>` : nothing}
          ${done.length ? html`<cd-select small inline data-role="against" label=${say('against')} .value=${ref?.id ?? 'none'}
            .options=${[{ value: 'none', label: say('nothing') }, ...done.map((r) => ({ value: r.id, label: `${nameOf(r)}, ${whenText(r.at)}` }))]}
            @change=${(/** @type {Event} */ e) => { this.against = String(/** @type {any} */ (e.currentTarget).value); }}></cd-select>` : nothing}
        </div>
      </div>
      <cd-table class="gpu-bench-table" pin-first label=${`${say('results')}, ${g.name}`} .columns=${this.#columns(g.results, ref)} .rows=${g.results} .rowKey=${(/** @type {Result} */ r) => r.id}></cd-table>
    </section>`;
  }

  /**
   * The table's columns; one that no result has a value for isn't there.
   * @param {Result[]} rows @param {Result | null} ref
   */
  #columns(rows, ref) {
    const own = rows[0].kind === 'candela';
    /** A value with its difference from the reference's under it. @param {Result} r @param {(r: Result) => number | null} of @param {string} [unit] @param {boolean} [less] less is better */
    const held = (r, of, unit = '', less = false) => {
      const v = of(r);
      if (!num(v)) return html`<span class="gpu-bench-no">–</span>`;
      const d = ref && ref.id !== r.id && r.state === 'done' ? differs(v, of(ref)) : null;
      return html`<span class="gpu-bench-v">${shown(v)}${unit ? ` ${unit}` : ''}</span>${d === null ? nothing
        : html`<span class="gpu-bench-d" data-is=${!counts(d) ? 'same' : (d > 0) !== less ? 'better' : 'other'}>${percentText(d)}</span>`}`;
    };
    /** @param {(r: Result) => number | null} of */
    const has = (of) => rows.some((r) => num(of(r)));
    const done = (/** @type {(r: Result) => number | null} */ of) => (/** @type {Result} */ r) => (r.state === 'failed' ? null : of(r));
    const watts = done((r) => r.power_w);
    /** @param {string} key @param {string} label @param {(r: Result) => number | null} of */
    const heat = (key, label, of) => (has(of) ? [{ key, label, align: 'end', value: of, cell: (/** @type {Result} */ r) => (num(of(r)) ? `${Math.round(/** @type {number} */ (of(r)))} °C` : '–') }] : []);
    return /** @type {import('../kit/table.js').TableColumn<Result>[]} */ ([
      { key: 'name', label: say('onCard'), value: nameOf, cell: (r) => this.#name(r, ref) },
      ...(has(figureOf) ? [{ key: 'figure', label: own ? say('score') : say('fps'), align: 'end', value: figureOf, cell: (/** @type {Result} */ r) => held(r, figureOf) }] : []),
      ...(!own && has((r) => r.low_1) ? [{ key: 'low', label: say('low'), align: 'end', value: (/** @type {Result} */ r) => r.low_1, cell: (/** @type {Result} */ r) => held(r, (x) => x.low_1) }] : []),
      ...(has(watts) ? [{ key: 'watts', label: say('power'), align: 'end', value: watts, cell: (/** @type {Result} */ r) => held(r, watts, 'W', true) }] : []),
      ...(has(perWatt) ? [{ key: 'per', label: say('perWatt'), align: 'end', value: perWatt, cell: (/** @type {Result} */ r) => held(r, perWatt) }] : []),
      ...heat('gpu', say('gpu'), (r) => r.temp_c),
      ...heat('hotspot', say('hotspot'), (r) => r.hotspot_c),
      ...heat('vram', say('vram'), (r) => r.vram_c),
      { key: 'at', label: say('date'), align: 'end', value: (r) => r.at, cell: (r) => html`<span class="gpu-bench-date">${dayText(r.at)}</span><span class="gpu-bench-date">${timeText(r.at)}</span>` },
      { key: 'more', label: '', sortable: false, align: 'end', cell: (r) => this.#menu(r, ref) },
    ]);
  }

  /** What was on the card, with what the result is when it isn't a plain one. @param {Result} r @param {Result | null} ref */
  #name(r, ref) {
    const detail = detailOf(r);
    const is = r.state === 'done' ? ref?.id === r.id ? html`<cd-badge data-role="reference">${say('reference')}</cd-badge>` : nothing
      : html`<cd-badge tone=${r.state === 'failed' ? 'bad' : nothing}>${say(r.state === 'failed' ? 'failed' : 'stopped')}</cd-badge>`;
    const why = r.why ? html`<cd-help label=${say('why')} .text=${gpuSaid(r.why)}></cd-help>` : nothing;
    return html`<span class="gpu-bench-name"><span class="gpu-bench-title">${nameOf(r)}</span>${is === nothing && why === nothing && !detail ? nothing
      : html`<span class="gpu-bench-detail">${is}${why}${detail ? html`<span>${detail}</span>` : nothing}</span>`}</span>`;
  }

  /** A result's actions. @param {Result} r @param {Result | null} ref */
  #menu(r, ref) {
    const label = say('moreFor', { name: nameOf(r) });
    return html`<cd-menu label=${label} placement="bottom-end" .items=${[
      ...(r.state === 'failed' ? [] : [{ label: say('details'), icon: 'info', run: () => this.#details(r, ref) }]),
      ...(r.state === 'done' && ref?.id !== r.id ? [{ label: say('compare'), icon: 'balance', run: () => { this.against = r.id; } }] : []),
      { label: say('rename'), icon: 'edit', run: () => { this.#rename(r); } },
      { separator: true },
      { label: say('remove'), icon: 'trash', danger: true, run: () => { this.#remove(r); } },
    ]}><cd-button small ghost icon-only icon="more" label=${label}></cd-button></cd-menu>`;
  }

  /** Every value of a result, beside the reference's. @param {Result} r @param {Result | null} other */
  #details(r, other) {
    const ref = other && other.id !== r.id ? other : null;
    /** @typedef {{ key: string, name: string, v: number | null, of: number | null, text: (v: number) => string, degrees?: boolean }} Row */
    /** @param {string} key @param {string} name @param {(r: Result) => number | null} of @param {(v: number) => string} text @returns {Row} */
    const row = (key, name, of, text) => ({ key, name, v: of(r), of: ref ? of(ref) : null, text });
    const unit = (/** @type {string} */ u) => (/** @type {number} */ v) => `${shown(v)} ${u}`;
    /** @param {string} key @param {string} name @param {(r: Result) => number | null} of @returns {Row} */
    const heat = (key, name, of) => ({ ...row(key, name, of, (v) => `${Math.round(v)} °C`), degrees: true });
    const rows = [
      row('score', say('score'), (x) => x.score, (v) => shown(v)),
      ...(r.parts?.length ? r.parts.map((p) => row(`part-${p.id}`, gpuSaid(p.name), (x) => x.parts?.find((y) => y.id === p.id)?.value ?? null, unit(p.unit)))
        : [row('fps', say('fps'), (x) => x.fps, (v) => shown(v)), row('low', say('low'), (x) => x.low_1, (v) => shown(v))]),
      row('per', r.kind === 'candela' ? say('scorePerWatt') : say('fpsPerWatt'), perWatt, (v) => shown(v)),
      row('power', say('power'), (x) => x.power_w, unit('W')),
      row('clock', say('clock'), (x) => x.clock_mhz, mhzText),
      row('volt', say('voltage'), (x) => x.volt_mv, mvText),
      row('energy', say('energy'), (x) => x.energy_wh, unit('Wh')),
      heat('gpu', say('maxGpu'), (x) => x.temp_c),
      heat('hotspot', say('maxHotspot'), (x) => x.hotspot_c),
      heat('vram', say('maxVram'), (x) => x.vram_c),
      row('pin', say('pin'), (x) => x.pin_a, (v) => `${formatNumber(v, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} A`),
    ].filter((x) => num(x.v));
    const degrees = (/** @type {number} */ d) => `${d > 0 ? '+' : d < 0 ? '−' : ''}${Math.abs(d)} °C`;
    const facts = [
      [say('limited'), r.limited ? say('yes') : say('no')],
      [say('measured'), secondsText(r.seconds)],
      [say('driver'), r.driver ?? ''],
      [r.program?.name ?? '', r.program?.version ?? ''],
      [say('date'), whenText(r.at)],
    ].filter(([k, v]) => k && v);
    openDialog({
      heading: [nameOf(r), detailOf(r)].filter(Boolean).join(' · '),
      size: 'm',
      body: html`<div class="gpu-bench-details">
        <cd-table label=${say('details')} .rows=${rows} .columns=${/** @type {import('../kit/table.js').TableColumn<Row>[]} */ ([
          { key: 'name', label: say('value'), sortable: false },
          { key: 'v', label: nameOf(r), align: 'end', sortable: false, cell: (x) => x.text(/** @type {number} */ (x.v)) },
          ...(ref ? [
            { key: 'of', label: nameOf(ref), align: 'end', sortable: false, cell: (/** @type {Row} */ x) => (num(x.of) ? x.text(x.of) : '–') },
            { key: 'd', label: say('difference'), align: 'end', sortable: false, cell: (/** @type {Row} */ x) => (!num(x.of) ? '' : x.degrees ? degrees(Math.round(/** @type {number} */ (x.v)) - Math.round(x.of)) : percentText(differs(x.v, x.of))) },
          ] : []),
        ])}></cd-table>
        <p class="help">${say('averages')}</p>
        <dl class="gpu-facts">${facts.map(([k, v]) => html`<div><dt>${k}</dt><dd>${v}</dd></div>`)}</dl>
      </div>`,
    });
  }
}
customElements.define('cd-gpu-bench', CdGpuBench);
