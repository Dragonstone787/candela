// @ts-check
// The Performance page's Tune automatically tab on one graphics card
// (<cd-gpu-tune>), and the crash records of its Start and diagnostics tab
// (<cd-gpu-crashes>). Both need the module `gpu_stability` (the GPU stability
// test); without it Tune automatically says what turning it on brings and leads
// to Modules, and a card opens on Set by hand instead.
//
//   <cd-gpu-tune card=${id} .status=${tune} .ask=${() => poll.now()}
//     .apply=${(mode) => page.applyValues(id, mode)}></cd-gpu-tune>
//
// The page asks `GET /api/gpu-tune` (`tunePoll`, every 2 s; not at all while
// `GET /api/status` says the module is off) and hands the answer in: the chooser,
// the tabs and the live side's On the card use it too (a search running, a
// proposal after a crash, the result on the card). Top to bottom:
//
// - A note about a search a crash ended (Dismiss), and the saved values a
//   search left off the card ("Apply the saved values again").
// - A proposal after a crash (one step back): Apply or Dismiss.
// - The run going on on this card: where it is, the values tried, the
//   clock at each voltage and its readings so far, and Stop; the other Start buttons wait meanwhile.
// - The three goals (Efficient, Balanced, Faster) side by side, each its name
//   with a "?" (what it does), its latest result as figures ("core +90 MHz ·
//   limit 1950 MHz · −21 W") with a "?" (the sentence in full, when, what it
//   passed and what the search noted), Apply (values that held), Confirm again
//   and Start. A result that isn't confirmed says why in a line, with Confirm
//   as the main button and Apply second. Above them the search's
//   options: its length (Quick, Standard, Thorough; only when the service lists
//   lengths, and only then is `length` sent) and the game step (Quake II RTX).
//   The page explains nothing in its text: the "?"s do (docs/design/ui-plan.md,
//   "Minimum text").
// - "How Candela keeps it safe" in the section's head: a "?" with the paragraph
//   and the details (the voltage held at stock, the heat stops that can and
//   can't fire, other tools' curves, the rules every value passes).
// - The stability test: Quick and Thorough, and its own page with the results
//   and crash records (`#/gpu-test/<card id>`).
// - Values that failed on this card: never tried again, and Forget.
//
// Apply doesn't write anything itself: `apply` gets the result's values as a
// mode, and the Performance page applies them like any change, with its
// warnings and "Keep these values?". The service's answers: docs/develop/api/gpu-automatic-tuning.md.

import { CdElement } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { api } from '../lib/api.js';
import { on, reportError, store } from '../core.js';
import { poll } from '../ui.js';
import { inSentence, messages } from '../lib/i18n.js';
import { cardHref, liveLine, progressOf, leftText, whenText } from '../lib/gpu-test.js';
import {
  aboutMinutes, applyMode, busyElsewhere, canApply, failedRows, gameMinutesOf, goalTimeText, heatNote, latestOf, liveOn, madeDiffersMore, madeLine, minutesText, passedText, resultFigures, resultLine, resultNotes, savedLeft, stageText, triedRows, tuneStateText, tuneStateTone, unconfirmedMore, unconfirmedWhy, voltageLine, voltageNote, whyFailed,
} from '../lib/gpu-tune.js';
import { RunReadings } from '../lib/clock-chart.js';
import { gpuSaid } from '../lib/gpu-words.js';
import { toast } from '../kit/toast.js';
import { confirmDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/card.js';
import '../kit/help.js';
import '../kit/clock-chart.js';
import '../kit/display.js';
import '../kit/field.js';
import '../kit/layout.js';
import '../kit/list.js';
import '../kit/progress.js';
import '../kit/run-charts.js';
import '../kit/segmented.js';
import '../kit/select.js';
import '../kit/switch.js';

const say = messages('performance.tune', {
  heading: 'Automatic tuning',
  tuneHelp: 'About automatic tuning',
  tuneText: 'Pick a goal. Candela tries one value at a time, checks each with the stability test and keeps the last good one less a margin (two steps; three in a Thorough search). The card has its stock values again at the end; a result goes on only when you apply it.',
  absent: 'Turn on the GPU stability test to tune this card',
  modules: 'Open Modules',
  loading: 'Asking the stability test…',
  safe: 'How Candela keeps it safe',
  safeText: 'Every value is checked by the stability test before the next one; the voltage is never raised above stock, a search stops when the card gets too hot, and stock goes back on the card at the end.',
  rules: 'The rules every value passes',
  test: 'Stability test',
  testText: 'Game-like work on the card with every result checked. It writes nothing to the card. Its page has every result and the crash records.',
  quick: 'Quick test',
  thorough: 'Thorough test',
  starting: 'Starting…',
  openTest: 'Results and crashes',
  cantTest: 'This card can’t be tested',
  cantTune: 'Automatic tuning can’t change this card',
  start: 'Start',
  startGoal: 'Start “{goal}”',
  apply: 'Apply',
  applyGoal: 'Apply the “{goal}” result',
  confirm: 'Confirm again',
  confirmFirst: 'Confirm',
  applyAnyway: 'Apply unconfirmed',
  savedLeft: 'Your saved values are off the card since the last search.',
  applySaved: 'Apply the saved values again',
  confirmGoal: 'Confirm the “{goal}” result again',
  noResult: 'Not searched yet.',
  onCard: 'On the card now',
  benchmark: 'Benchmark',
  benchmarkFull: 'Benchmark this card',
  aboutResult: 'About this result',
  length: 'Search length',
  game: 'End with {name}',
  gameText: 'After the search, start {name} yourself when asked and play: Candela records the card meanwhile and checks that it holds. Candela doesn’t start the game.',
  endWith: 'End with',
  endNothing: 'Nothing',
  endText: 'After the search Candela opens {name} and records the card while it runs, to check that it holds. In most programs you start the test, or play, yourself.',
  endMore: 'After the search, Candela can open a benchmark or a game you have installed, record the card while it runs and check that the result holds.',
  minutes: 'Minutes',
  tuning: 'Tuning: {goal}',
  testing: 'Stability test',
  tried: 'Values tried',
  chart: 'Voltage and clock under load',
  overTime: 'The run over time',
  stop: 'Stop',
  stopping: 'Stopping…',
  elsewhere: 'A test or a search runs on another card.',
  saveFirst: 'Save your work first: the screen can go black or the PC restart during a search.',
  gameRuns: '{game} is running',
  fullscreenRuns: 'A program fills the screen',
  gameRunsText: 'A value that fails can crash it. Close it first, or start anyway.',
  startAnyway: 'Start anyway',
  proposal: 'After the crash',
  applyProposal: 'Apply the proposal',
  dismiss: 'Dismiss',
  dismissed: 'Dismissed',
  started: 'Started',
  voltage: 'Voltage',
  foreign: 'Another program’s values are on this card',
  resetFirst: 'Put stock on the card first, then search',
  resetFirstText: 'The search writes the card’s stock values before it measures it. The other program may put its values back later (at its next start, say): switch its own “apply at start” off.',
  failed: 'Values that failed on this card',
  failedText: 'With the driver it has now. Candela never tries these, or anything beyond them, again, nor values close to ones that hung the card; results that hold them aren’t offered.',
  aboutFailed: 'About values that failed',
  forget: 'Forget them',
  forgotten: 'Forgotten',
  'crashes.heading': 'Crashes of this card',
  'crashes.watching': 'Watching for driver crashes',
  'crashes.watchingText': 'Candela watches for the graphics driver failing and keeps the card’s last seconds.',
  'crashes.notWatching': 'Not watching',
  'crashes.notWatchingText': 'Watched while the stability test is on or tuned values are on a card.',
  'crashes.about': 'About crash records',
  'crashes.none': 'No crash of this card recorded.',
  'crashes.absent': 'Crash records come with the GPU stability test (Modules).',
  'crashes.all': 'All results and crashes',
  cantStartTest: 'Couldn’t start the test',
  cantStartSearch: 'Couldn’t start the search',
  cantForget: 'Couldn’t forget the failed values',
  cantStop: 'Couldn’t stop it',
  cantDismissNote: 'Couldn’t dismiss the note',
  cantDismissProposal: 'Couldn’t dismiss the proposal',
  notListed: 'The stability test doesn’t list this card.',
  heatStops: 'Heat stops',
  otherCurves: 'Other tools’ curves',
  aboutTest: 'About the stability test',
  whileGame: 'While {game} ran',
  duringTest: 'During the test: {test}',
  lengthSearch: '{name} search',
  lengthQuick: 'Shorter checks: done sooner, but less certain.',
  lengthStandard: 'The usual checks for each value.',
  lengthThorough: 'Longer heat-soak and more margin: takes longer, and holds more surely.',
});


/**
 * What a search length means, by the service's id: quicker is less certain,
 * thorough soaks the card in heat longer and leaves more margin.
 * @param {string} id
 */
const lengthMeans = (id) => (id === 'quick' ? say('lengthQuick') : id === 'standard' ? say('lengthStandard') : id === 'thorough' ? say('lengthThorough') : '');

/** The stability test module's id (`optional_modules` of `GET /api/status`). */
const TUNE_MODULE = 'gpu_stability';

/** How often the status is asked: while the module is on, and after a 404. */
const EVERY_MS = 2000;
const IDLE_MS = 20000;

/** @typedef {Record<string, any>} Answer */

/** The steps' names by their kind, from a run's steps. @param {Answer} live @returns {Record<string, string>} */
const stepNames = (live) => Object.fromEntries((Array.isArray(live?.steps) ? live.steps : []).map((/** @type {Answer} */ x) => [x.kind, x.name]));

/**
 * Whether the stability test module is on, from `optional_modules` of
 * `GET /api/status` (which the shell keeps fresh): null while unknown (no
 * status yet, or a service that doesn't list them).
 * @returns {boolean | null}
 */
export function tuneInstalled() {
  const mods = store.status?.optional_modules;
  return Array.isArray(mods) ? mods.includes(TUNE_MODULE) : null;
}

/**
 * Asks `GET /api/gpu-tune` every 2 s while `life` lasts: `take` gets the
 * answer, or null when the module is off. While the service's status
 * says it isn't, nothing is asked (no 404 every time), and it is asked at once
 * when the status says it is; without that word, a 404 waits 20 s before the
 * next ask. `now()` asks at once.
 * @param {(s: Answer | null) => void} take @param {AbortSignal} life
 */
export function tunePoll(take, life) {
  let absentAt = -Infinity;
  let was = tuneInstalled();
  const p = poll(async () => {
    if (tuneInstalled() === false) {
      take(null);
      return;
    }
    if (performance.now() - absentAt < IDLE_MS) return;
    try {
      take(await api.get('/api/gpu-tune'));
      absentAt = -Infinity;
    } catch (e) {
      // Off (or a service without it): asked again now and then.
      if (/** @type {any} */ (e)?.status === 404 || /** @type {any} */ (e)?.missing) {
        absentAt = performance.now();
        take(null);
      }
    }
  }, EVERY_MS, life);
  const now = () => { absentAt = -Infinity; p.now(); };
  // Turned on or off on the Modules page, or by another window: asked at once.
  on('status', () => {
    const is = tuneInstalled();
    if (is !== was && is !== null) { was = is; now(); }
  }, life);
  return { now };
}

/** Card `id` in `GET /api/gpu-tune`, or null. @param {Answer | null | undefined} s @param {string} id */
export function tuneCardOf(s, id) {
  const cards = Array.isArray(s?.cards) ? s.cards : [];
  return cards.find((c) => c?.id === id) ?? null;
}

/**
 * The search lengths the service offers for a card (`lengths` of the card, or of
 * the answer): `[{ id, name, seconds }]`; empty from a service without them.
 * @param {Answer | null | undefined} s @param {Answer | null | undefined} card
 * @returns {{ id: string, name: string, time: string, text: string, preferred: boolean }[]}
 */
export function lengthsOf(s, card) {
  const list = Array.isArray(card?.lengths) ? card.lengths : Array.isArray(s?.lengths) ? s.lengths : [];
  return list.filter((l) => typeof l?.id === 'string' && l.id).map((l) => ({
    id: l.id,
    name: gpuSaid(typeof l.name === 'string' && l.name ? l.name : `${l.id.charAt(0).toUpperCase()}${l.id.slice(1)}`),
    time: minutesText(typeof l.seconds === 'number' ? l.seconds : typeof l.minutes === 'number' ? l.minutes * 60 : NaN),
    text: typeof l.about === 'string' && l.about ? gpuSaid(l.about) : lengthMeans(l.id),
    preferred: !!l.default,
  }));
}

/**
 * The programs a search can end with that are on this PC (`end_with`); none from
 * a service without the choice.
 * @param {Answer | null | undefined} s @returns {{ id: string, name: string }[]}
 */
export function endsOf(s) {
  return (Array.isArray(s?.end_with) ? s.end_with : []).filter((/** @type {Answer} */ x) => x?.found && typeof x.id === 'string' && x.name);
}

/** A result's search length in words ("Thorough search"), or ''. @param {Answer | null | undefined} rec */
export function lengthText(rec) {
  const l = rec?.length;
  if (typeof l !== 'string' || !l) return '';
  const name = typeof rec?.length_name === 'string' && rec.length_name ? rec.length_name : `${l.charAt(0).toUpperCase()}${l.slice(1)}`;
  return say('lengthSearch', { name: gpuSaid(name) });
}

export class CdGpuTune extends CdElement {
  static properties = {
    card: {},
    status: { attribute: false },
    apply: { attribute: false },
    ask: { attribute: false },
    onCard: { attribute: false },
    game: { state: true },
    endWith: { state: true },
    minutes: { state: true },
    resetFirst: { state: true },
    length: { state: true },
    read: { state: true },
  };

  /** The run's readings, while one goes on. */
  #readings = new RunReadings();
  /** @type {{ now(): void }} */
  #ask = { now() {} };
  /** The run seen last on this card. */
  #run = '';

  constructor() {
    super();
    /** The card's id (as in `GET /api/gpu`). */
    this.card = '';
    /** `GET /api/gpu-tune`: undefined until it answered, null while the module is off. @type {Answer | null | undefined} */
    this.status = undefined;
    /** Applies a result's values on the Performance page. @type {(mode: { name: string, values: Record<string, number | null> }) => Promise<void> | void} */
    this.apply = () => {};
    /** Asks the status again at once. */
    this.ask = () => {};
    /** The goal whose result the card has now, or ''. */
    this.onCard = '';
    /** End with the game (a service without a choice of programs). */
    this.game = false;
    /** The program to end with (an id of `end_with`), '' for none. */
    this.endWith = '';
    /** @type {number | null} */
    this.minutes = null;
    /** Another program's values are on the card: the user agreed to stock first. */
    this.resetFirst = false;
    /** The search length chosen, '' for the service's default. */
    this.length = '';
    /** Changes with every new reading of the run. */
    this.read = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    this.#ask = poll(() => this.#follow(), 1000, this.life);
  }

  /** @param {Map<string, unknown>} changed */
  updated(changed) {
    super.updated?.(changed);
    // A run that has just started: its readings at once, not with the next second.
    const run = liveOn(this.status?.live, this.card) ? this.status?.live?.run_id ?? '' : '';
    if (run && run !== this.#run) this.#ask.now();
    this.#run = run;
  }

  /** Asks for the readings of the run going on on this card. */
  async #follow() {
    if (liveOn(this.status?.live, this.card) && await this.#readings.ask((path) => api.get(path))) this.read++;
  }

  /** This card in the status. */
  #mine() {
    return tuneCardOf(this.status, this.card);
  }

  /** @param {import('../kit/button.js').CdButton} button @param {string} preset */
  async #test(button, preset) {
    await button.run(async () => {
      try {
        await api.post('/api/gpu-test/start', { card: this.card, preset });
        toast(say('started'), { kind: 'ok', timeout: 1600 });
      } catch (e) { reportError(e, say('cantStartTest')); }
      this.ask();
    });
  }

  /** @param {import('../kit/button.js').CdButton} button @param {string} goal @param {string} [confirm] a result to confirm again */
  async #tune(button, goal, confirm) {
    /** @type {Record<string, unknown>} */
    const body = { card: this.card, goal };
    if (confirm) body.confirm = confirm;
    if (this.resetFirst && this.#mine()?.foreign) body.reset_first = true;
    const end = endsOf(this.status).find((x) => x.id === this.endWith);
    if (end) Object.assign(body, { game_minutes: this.minutes ?? 5, end_with: end.id });
    else if (!Array.isArray(this.status?.end_with) && this.game && this.status?.game?.found) body.game_minutes = this.minutes ?? 5;
    // Only a service that lists lengths takes one.
    const lengths = lengthsOf(this.status, this.#mine());
    if (lengths.length) body.length = this.#lengthNow(lengths);
    // A game runs: it would go on under values nobody checked yet.
    const game = this.status?.game_running;
    if (typeof game === 'string' && !(await confirmDialog({
      heading: game ? say('gameRuns', { game }) : say('fullscreenRuns'),
      message: say('gameRunsText'),
      confirm: say('startAnyway'),
    }))) return;
    await button.run(async () => {
      try {
        await api.post('/api/gpu-tune/start', body);
      } catch (e) { reportError(e, say('cantStartSearch')); }
      this.ask();
    });
  }

  /** The length chosen, else the service's default, else Standard. @param {ReturnType<typeof lengthsOf>} lengths */
  #lengthNow(lengths) {
    if (lengths.some((l) => l.id === this.length)) return this.length;
    return (lengths.find((l) => l.preferred) ?? lengths.find((l) => l.id === 'standard') ?? lengths[0]).id;
  }

  /** The card's failed values are forgotten: searches may try them again. @param {import('../kit/button.js').CdButton} button */
  async #forget(button) {
    await button.run(async () => {
      try {
        await api.del(`/api/gpu-tune/failed/${encodeURIComponent(this.card)}`);
        toast(say('forgotten'), { kind: 'ok', timeout: 1600 });
      } catch (e) { reportError(e, say('cantForget')); }
      this.ask();
    });
  }

  /** @param {import('../kit/button.js').CdButton} button @param {Answer} live */
  async #stop(button, live) {
    await button.run(async () => {
      try {
        await api.post(live.tune ? '/api/gpu-tune/stop' : '/api/gpu-test/stop', {});
      } catch (e) { reportError(e, say('cantStop')); }
      this.ask();
    });
  }

  /** @param {import('../kit/button.js').CdButton} button @param {Answer} rec @param {string} name */
  async #apply(button, rec, name) {
    await button.run(async () => { await this.apply(applyMode(rec, name)); });
  }

  /** The note about a search a crash ended is read: it goes. @param {import('../kit/button.js').CdButton} button */
  async #dismissStart(button) {
    await button.run(async () => {
      try {
        await api.post('/api/gpu-tune/start-note/dismiss', {});
      } catch (e) { reportError(e, say('cantDismissNote')); }
      this.ask();
    });
  }

  /** @param {import('../kit/button.js').CdButton} button @param {Answer} p */
  async #dismiss(button, p) {
    await button.run(async () => {
      try {
        await api.post(`/api/gpu-tune/results/${encodeURIComponent(p.record_id)}/dismiss`, { crash: p.crash_id });
        toast(say('dismissed'), { kind: 'ok', timeout: 1600 });
      } catch (e) { reportError(e, say('cantDismissProposal')); }
      this.ask();
    });
  }

  render() {
    if (this.status === undefined) return html`<p class="help" role="status">${say('loading')}</p>`;
    if (this.status === null) {
      return html`<cd-empty data-role="tune-absent" heading=${say('absent')}
        .actions=${html`<cd-button primary href="#/modules/gpu_stability" label=${say('modules')}></cd-button>`}></cd-empty>`;
    }
    const card = this.#mine();
    if (!card) return html`<cd-empty heading=${say('cantTune')} text=${say('notListed')}></cd-empty>`;
    const s = /** @type {Answer} */ (this.status);
    const live = liveOn(s.live, this.card);
    const elsewhere = busyElsewhere(s.live, this.card);
    const going = !!live || elsewhere;
    const goals = Array.isArray(card.goals) ? card.goals : [];
    const saved = savedLeft(card);
    return html`<div class="gpu-tab gpu-tune">
      ${s.start_note ? html`<cd-note tone="warn" data-role="start-note" text=${gpuSaid(s.start_note)}>
        <cd-button small ghost data-role="dismiss-start-note" label=${say('dismiss')}
          @click=${(/** @type {Event} */ e) => this.#dismissStart(/** @type {any} */ (e.currentTarget))}></cd-button>
      </cd-note>` : nothing}
      ${saved && !going ? html`<cd-note data-role="saved-left" text=${say('savedLeft')}>
        <cd-button small icon="check" data-role="apply-saved" label=${say('applySaved')}
          @click=${(/** @type {Event} */ e) => /** @type {any} */ (e.currentTarget).run(async () => { await this.apply(saved); this.ask(); })}></cd-button>
      </cd-note>` : nothing}
      ${card.proposal ? this.#proposal(card.proposal, going) : nothing}
      ${live ? this.#live(live) : elsewhere ? html`<cd-note data-role="tune-elsewhere" text=${say('elsewhere')}></cd-note>` : nothing}
      <section class="gpu-block gpu-goals-block" aria-labelledby=${`tune-h-${this.#key()}`}>
        <div class="gpu-block-head gpu-block-head-row">
          <div class="gpu-block-title"><h3 id=${`tune-h-${this.#key()}`}>${say('heading')}</h3><cd-help label=${say('tuneHelp')} .text=${say('tuneText')}></cd-help></div>
          ${this.#safety(card, s)}
        </div>
        ${card.supported ? nothing : html`<cd-note tone="warn" heading=${say('cantTune')} text=${gpuSaid(card.why_not)}></cd-note>`}
        ${card.supported && card.foreign && !live ? this.#foreign(card) : nothing}
        ${this.#options(card, s, going)}
        ${card.supported && !going ? html`<cd-note tone="warn" data-role="save-first" text=${say('saveFirst')}></cd-note>` : nothing}
        <div class="gpu-goals">${repeat(goals, (g) => g.id, (g) => this.#goal(card, g, going))}</div>
      </section>
      ${this.#tests(card, going)}
      ${this.#failed(card, going)}
    </div>`;
  }

  /** An id-safe form of the card's id. */
  #key() {
    return this.card.replace(/[^\w-]/g, '_');
  }

  /** The search's options: its length (when the service has lengths) and what it ends with. @param {Answer} card @param {Answer} s @param {boolean} going */
  #options(card, s, going) {
    if (!card.supported) return nothing;
    const lengths = lengthsOf(s, card);
    const ends = endsOf(s);
    // A service without the choice has the game only.
    const game = Array.isArray(s.end_with) ? null : s.game?.found ? s.game : null;
    if (!lengths.length && !ends.length && !game) return nothing;
    const now = lengths.length ? this.#lengthNow(lengths) : '';
    const chosen = lengths.find((l) => l.id === now);
    const end = ends.find((x) => x.id === this.endWith);
    return html`<div class="gpu-tune-options">
      ${lengths.length ? html`<cd-segmented data-role="tune-length" label=${say('length')} .value=${now} ?disabled=${going}
          .options=${lengths.map((l) => ({ value: l.id, label: l.time ? `${l.name} · ${l.time}` : l.name, title: l.text }))}
          help=${chosen?.text ?? ''}
          @change=${(/** @type {Event} */ e) => { this.length = /** @type {any} */ (e.currentTarget).value; }}></cd-segmented>` : nothing}
      ${ends.length || game ? html`<div class="gpu-tune-game">
        ${ends.length ? html`<cd-select data-role="end-with" label=${say('endWith')} .value=${end?.id ?? ''} ?disabled=${going}
            .options=${[{ value: '', label: say('endNothing') }, ...ends.map((x) => ({ value: x.id, label: x.name }))]}
            help=${end ? say('endText', { name: end.name }) : say('endMore')}
            @change=${(/** @type {Event} */ e) => { this.endWith = String(/** @type {any} */ (e.currentTarget).value ?? ''); }}></cd-select>`
          : html`<cd-switch label=${say('game', { name: game.name })} .checked=${this.game} help=${say('gameText', { name: game.name })}
            @change=${(/** @type {Event} */ e) => { this.game = /** @type {any} */ (e.currentTarget).checked; }}></cd-switch>`}
        ${end || (game && this.game) ? html`<cd-field type="number" integer label=${say('minutes')} unit="min" size="s" .min=${1} .max=${s.max_game_minutes ?? 30}
          .value=${this.minutes ?? 5}
          @change=${(/** @type {Event} */ e) => { this.minutes = gameMinutesOf(String(/** @type {any} */ (e.currentTarget).value ?? ''), s.max_game_minutes); }}></cd-field>` : nothing}
      </div>` : nothing}
    </div>`;
  }

  /** "How Candela keeps it safe": a link-like "?" in the head, its paragraph and the details in the popover. @param {Answer} card @param {Answer} s */
  #safety(card, s) {
    const rules = Array.isArray(s.rules) ? s.rules.filter((r) => typeof r === 'string') : [];
    const volts = card.supported ? voltageNote(card) : '';
    const heat = card.supported ? heatNote(card) : '';
    const curve = card.supported && typeof s.curve_note === 'string' ? s.curve_note : '';
    return html`<span class="gpu-safe" data-role="safety">${say('safe')}<cd-help label=${say('safe')} .content=${html`<p>${say('safeText')}</p>
      <dl class="gpu-facts gpu-facts-tip">
        ${volts ? html`<div><dt>${say('voltage')}</dt><dd data-role="voltage-note">${gpuSaid(volts)}</dd></div>` : nothing}
        ${heat ? html`<div><dt>${say('heatStops')}</dt><dd data-role="heat-note">${gpuSaid(heat)}</dd></div>` : nothing}
        ${curve ? html`<div><dt>${say('otherCurves')}</dt><dd data-role="curve-note">${gpuSaid(curve)}</dd></div>` : nothing}
        ${rules.length ? html`<div><dt>${say('rules')}</dt><dd><ul data-role="tune-rules">${rules.map((r) => html`<li>${gpuSaid(r)}</li>`)}</ul></dd></div>` : nothing}
      </dl>`}></cd-help></span>`;
  }

  /** The stability test of this card: Quick, Thorough, and its page. @param {Answer} card @param {boolean} going */
  #tests(card, going) {
    const tests = Array.isArray(this.status?.tests) ? this.status.tests : [];
    const label = (/** @type {Answer} */ t) => (t.id === 'quick' ? say('quick') : t.id === 'thorough' ? say('thorough') : gpuSaid(t.name));
    return html`<section class="gpu-block" data-role="tests" aria-label=${say('test')}>
      <div class="gpu-block-head"><div class="gpu-block-title"><h3>${say('test')}</h3><cd-help label=${say('aboutTest')} .text=${say('testText')}></cd-help></div></div>
      ${card.testable ? nothing : html`<cd-note tone="warn" heading=${say('cantTest')} text=${gpuSaid(card.test_why_not)}></cd-note>`}
      <cd-toolbar>
        ${tests.map((t) => html`<cd-button small icon="play" data-test=${t.id} label=${label(t)} full-label=${`${label(t)}, ${inSentence(aboutMinutes(t.seconds))}`}
          busy-label=${say('starting')} ?disabled=${!card.testable || going}
          @click=${(/** @type {Event} */ e) => this.#test(/** @type {any} */ (e.currentTarget), t.id)}></cd-button>`)}
        <cd-button small ghost href=${cardHref(this.card)} label=${say('openTest')}></cd-button>
      </cd-toolbar>
    </section>`;
  }

  /**
   * One goal: its name with a "?" (what it does), the latest result as figures
   * with a "?" (the whole sentence, when, what it passed and noted), warnings
   * that need an answer, Start and Apply.
   * @param {Answer} card @param {Answer} g @param {boolean} going
   */
  #goal(card, g, going) {
    const rec = latestOf(card, g.id);
    const ok = card.supported && g.available;
    const why = card.supported && !g.available ? gpuSaid(g.why_not) : '';
    const volts = voltageLine(rec);
    const made = madeLine(rec);
    const unconfirmed = unconfirmedWhy(rec);
    // A result to confirm (not confirmed, or found with another driver).
    const toConfirm = !!rec && (rec.state === 'unconfirmed' || (!!made && made.tone === 'warn')) && ok;
    const on = this.onCard === g.id;
    const lengths = lengthsOf(this.status, card);
    const time = ok && lengths.length ? goalTimeText(g, this.#lengthNow(lengths)) : '';
    // Another program's values: the search would measure them as stock.
    const blocked = !!card.foreign && !this.resetFirst;
    const name = gpuSaid(g.name);
    const held = rec?.state === 'found' || rec?.state === 'unconfirmed';
    const figures = held ? resultFigures(rec) : '';
    // Why a search ended without a result; that nothing is better the badge says.
    const ended = rec && !held && rec.state !== 'nothing' ? resultLine(rec) : '';
    const about = [gpuSaid(g.about), ok && g.note ? gpuSaid(g.note) : ''].filter(Boolean);
    return html`<cd-card data-goal=${g.id} heading=${name} .help=${about} ?data-on=${on}>
      <cd-stack gap="s">
        ${why ? html`<cd-note tone="warn" text=${why}></cd-note>` : nothing}
        ${rec ? html`<p class="gpu-goal-result"><cd-badge tone=${tuneStateTone(rec.state) || nothing}>${tuneStateText(rec.state)}</cd-badge>${on
            ? html` <cd-badge tone="ok" data-role="goal-on-card">${say('onCard')}</cd-badge>` : nothing}
          ${figures ? html`<span class="gpu-goal-figures" data-role="goal-figures">${figures.split(' · ').map((x, i) => html`${i ? ' · ' : ''}<span>${x}</span>`)}</span>` : nothing}
          <cd-help label=${say('aboutResult')}
            .content=${this.#resultMore(rec, volts?.tone ? null : volts, unconfirmed ? unconfirmedMore() : made?.tone === 'warn' ? madeDiffersMore() : '')}></cd-help></p>
          ${ended ? html`<p class="help" data-role="goal-why">${ended}</p>` : nothing}`
          : ok ? html`<p class="help">${say('noResult')}</p>` : nothing}
        ${unconfirmed ? html`<cd-note tone="warn" data-role="unconfirmed-why" text=${unconfirmed}></cd-note>` : nothing}
        ${made ? html`<cd-note tone=${made.tone} data-role="made-line" text=${made.text}></cd-note>` : nothing}
        ${volts?.tone ? html`<cd-note tone="warn" data-role="voltage-line" text=${volts.text}></cd-note>` : nothing}
        ${time ? html`<p class="help" data-role="goal-time">${time}</p>` : nothing}
        <cd-toolbar class="gpu-goal-actions">
          ${toConfirm ? html`<cd-button small ?primary=${rec.state === 'unconfirmed'} ?ghost=${rec.state !== 'unconfirmed'} data-role="confirm-tune"
            label=${rec.state === 'unconfirmed' ? say('confirmFirst') : say('confirm')} full-label=${say('confirmGoal', { goal: name })}
            busy-label=${say('starting')} ?disabled=${going || blocked}
            @click=${(/** @type {Event} */ e) => this.#tune(/** @type {any} */ (e.currentTarget), g.id, rec.id)}></cd-button>` : nothing}
          ${canApply(rec) ? html`<cd-button small ?primary=${rec.state !== 'unconfirmed'} ?ghost=${rec.state === 'unconfirmed'} icon="check" data-role="apply-tune"
            label=${rec.state === 'unconfirmed' ? say('applyAnyway') : say('apply')} full-label=${say('applyGoal', { goal: name })}
            ?disabled=${going} @click=${(/** @type {Event} */ e) => this.#apply(/** @type {any} */ (e.currentTarget), rec, name)}></cd-button>` : nothing}
          ${canApply(rec) && Array.isArray(this.status?.end_with) ? html`<cd-button small ghost data-role="to-bench" label=${say('benchmark')} full-label=${say('benchmarkFull')}
            href=${`#/performance/${encodeURIComponent(this.card)}/bench`}></cd-button>` : nothing}
          <cd-button small icon="play" label=${say('start')} full-label=${say('startGoal', { goal: name })}
            busy-label=${say('starting')} ?disabled=${!ok || going || blocked}
            @click=${(/** @type {Event} */ e) => this.#tune(/** @type {any} */ (e.currentTarget), g.id)}></cd-button>
        </cd-toolbar>
      </cd-stack>
    </cd-card>`;
  }

  /**
   * Behind a result's "?": the values and the gain in full, when and how long
   * it searched, what it passed, its voltage, the search's notes and what an
   * unconfirmed or older result means.
   * @param {Answer} rec @param {{ text: string } | null} volts @param {string} warn
   */
  #resultMore(rec, volts, warn) {
    const when = [lengthText(rec), passedText(rec), typeof rec.ended_ms === 'number' ? whenText(rec.ended_ms) : ''].filter(Boolean).join(' · ');
    return html`<p data-role="result-line">${resultLine(rec)}</p>
      ${when ? html`<p data-role="result-when">${when}</p>` : nothing}
      ${volts ? html`<p data-role="voltage-line">${volts.text}</p>` : nothing}
      ${resultNotes(rec).map((n) => html`<p data-role="result-note">${n}</p>`)}
      ${warn ? html`<p>${warn}</p>` : nothing}`;
  }

  /** Another program's lasting values on the card: why no search starts, and stock first. @param {Answer} card */
  #foreign(card) {
    return html`<cd-note tone="warn" data-role="foreign" heading=${say('foreign')} text=${gpuSaid(card.foreign)}>
      <cd-switch label=${say('resetFirst')} .checked=${this.resetFirst} help=${say('resetFirstText')}
        @change=${(/** @type {Event} */ e) => { this.resetFirst = /** @type {any} */ (e.currentTarget).checked; }}></cd-switch>
    </cd-note>`;
  }

  /** Values that failed on the card with its driver now, and Forget. @param {Answer} card @param {boolean} going */
  #failed(card, going) {
    const rows = failedRows(card);
    if (!rows.length) return nothing;
    return html`<section class="gpu-block" data-role="failed-values" aria-label=${say('failed')}>
      <div class="gpu-block-head gpu-block-head-row">
        <div class="gpu-block-title"><h3>${say('failed')}</h3><cd-help label=${say('aboutFailed')} .text=${say('failedText')}></cd-help></div>
        <cd-button small ghost data-role="forget-failed" label=${say('forget')} ?disabled=${going}
          @click=${(/** @type {Event} */ e) => this.#forget(/** @type {any} */ (e.currentTarget))}></cd-button>
      </div>
      <cd-list label=${say('failed')}>${repeat(rows, (r) => r.key, (r) => html`<cd-item heading=${r.heading} status=${r.status} tone="bad"></cd-item>`)}</cd-list>
    </section>`;
  }

  /** The run going on on this card: where it is, its clock at each voltage with the values tried, its readings over time, Stop. @param {Answer} live */
  #live(live) {
    const t = live.tune;
    const what = t ? say('tuning', { goal: gpuSaid(t.goal_name ?? t.goal ?? '') }) : say('testing');
    const rows = t ? triedRows(t.tried).slice(0, 8) : [];
    // The readings are of this run once the first answer came; without them (an older service) the coverage and the list say it.
    const r = this.#readings.of(live.run_id) ? this.#readings : null;
    const failed = (live.steps ?? []).some((/** @type {Answer} */ x) => x.state === 'fail');
    const stop = html`<cd-button small danger icon="pause" data-role="stop-tune" label=${live.stopping ? say('stopping') : say('stop')} ?disabled=${!!live.stopping}
      @click=${(/** @type {Event} */ e) => this.#stop(/** @type {any} */ (e.currentTarget), live)}></cd-button>`;
    return html`<cd-card class="gpu-tune-live" data-role="tune-live" heading=${what} .actions=${stop}>
      <cd-stack>
        ${t
          ? html`<cd-progress label=${t.doing || stageText(t.stage)} .value=${null} detail=${t.doing ? stageText(t.stage) : ''}></cd-progress>`
          : html`<cd-progress label=${liveLine(live)} .value=${progressOf(live)} detail=${leftText(live)} tone=${failed || live.errors > 0 ? 'bad' : nothing}></cd-progress>`}
        <cd-clock-chart label=${say('chart')} run=${live.run_id ?? ''} .points=${r?.points ?? []} .groups=${r?.groups ?? []} .cells=${live.coverage ?? []}
          .notes=${r && t ? whyFailed(r.groups, t.tried) : {}}></cd-clock-chart>
        ${r ? html`<cd-run-charts label=${say('overTime')} .points=${r.points} .groups=${r.groups} .powerLimit=${r.powerLimit} .pinRating=${r.pinRating} .names=${stepNames(live)}></cd-run-charts>`
          : rows.length ? html`<cd-list class="gpu-tried" label=${say('tried')}>${repeat(rows, (x) => x.key, (x) => html`<cd-item heading=${x.heading} status=${x.status} tone=${x.tone || nothing}></cd-item>`)}</cd-list>` : nothing}
      </cd-stack>
    </cd-card>`;
  }

  /** A proposal after a crash: one step back, Apply or Dismiss. @param {Answer} p @param {boolean} going */
  #proposal(p, going) {
    return html`<cd-card heading=${say('proposal')} data-role="proposal">
      <cd-stack>
        <cd-note tone="warn" text=${gpuSaid(p.text)}></cd-note>
        <cd-toolbar>
          <cd-button primary icon="check" data-role="apply-proposal" label=${say('applyProposal')} ?disabled=${going}
            @click=${(/** @type {Event} */ e) => this.#apply(/** @type {any} */ (e.currentTarget), p, say('proposal'))}></cd-button>
          <cd-button ghost label=${say('dismiss')}
            @click=${(/** @type {Event} */ e) => this.#dismiss(/** @type {any} */ (e.currentTarget), p)}></cd-button>
        </cd-toolbar>
      </cd-stack>
    </cd-card>`;
  }
}
customElements.define('cd-gpu-tune', CdGpuTune);


/**
 * The crash records of one card, newest first (`GET /api/gpu-test/crashes`,
 * asked when shown and every 30 s), each with what it says and when, and the
 * stability test's page for their last seconds.
 */
export class CdGpuCrashes extends CdElement {
  static properties = {
    card: {},
    watching: { type: Boolean },
    list: { state: true },
  };

  constructor() {
    super();
    this.card = '';
    /** The crash watcher runs (`watching` of `GET /api/gpu`). */
    this.watching = false;
    /** The records: undefined while asking, null without the module. @type {Answer[] | null | undefined} */
    this.list = undefined;
  }

  connectedCallback() {
    super.connectedCallback();
    const p = poll(async () => {
      // Without the module there are none: not asked (no 404 every time).
      if (tuneInstalled() === false) { this.list = null; return; }
      try {
        const r = await api.get('/api/gpu-test/crashes');
        this.list = Array.isArray(r?.crashes) ? r.crashes : [];
      } catch (e) {
        if (/** @type {any} */ (e)?.status === 404 || /** @type {any} */ (e)?.missing) this.list = null;
      }
    }, 30000, this.life);
    let was = tuneInstalled();
    on('status', () => { const is = tuneInstalled(); if (is !== was) { was = is; p.now(); } }, this.life);
  }

  render() {
    const mine = (this.list ?? []).filter((c) => c?.card_id === this.card)
      .sort((a, b) => (Number(b.at_ms) || 0) - (Number(a.at_ms) || 0));
    return html`<section class="gpu-block" data-sec="crashes" aria-label=${say('crashes.heading')}>
      <div class="gpu-block-head gpu-block-head-row">
        <div><h3>${say('crashes.heading')}</h3>${this.list === null && !this.watching ? nothing
          : html`<p class="gpu-block-sub gpu-block-title" data-role="watcher">${this.watching ? say('crashes.watching') : say('crashes.notWatching')}<cd-help
            label=${say('crashes.about')} .text=${this.watching ? say('crashes.watchingText') : say('crashes.notWatchingText')}></cd-help></p>`}</div>
        ${this.list === null ? nothing : html`<cd-button small ghost href=${cardHref(this.card)} label=${say('crashes.all')}></cd-button>`}
      </div>
      ${this.list === undefined ? nothing
        : this.list === null ? html`<p class="help">${say('crashes.absent')}</p>`
          : mine.length ? html`<cd-list label=${say('crashes.heading')}>${repeat(mine.slice(0, 5), (c) => c.id, (c) => html`<cd-item heading=${whenText(c.at_ms)}
              description=${gpuSaid(c.summary)} status=${c.game ? say('whileGame', { game: c.game }) : c.test ? say('duringTest', { test: gpuSaid(c.test) }) : ''} tone="bad"></cd-item>`)}</cd-list>`
            : html`<p class="help" data-role="no-crashes">${say('crashes.none')}</p>`}
    </section>`;
  }
}
customElements.define('cd-gpu-crashes', CdGpuCrashes);
