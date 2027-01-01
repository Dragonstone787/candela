// @ts-check
// Monitor › Game sessions › one session (`#/monitor/games/<id>`): how it ran, how hot
// the PC got and what it drew beside the last time the same game ran, its graphs as
// long as the history has them, and every figure. Where the frame rate wasn't
// measured, measuring it is offered here (and in the list, sensors-games.js).

import { reportError, storage, toast } from '../core.js';
import { CdElement } from '../base/element.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { confirmDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/graph.js';
import '../kit/help.js';
import '../kit/layout.js';
import '../kit/switch.js';
import { PLACES } from '../lib/chart-readings.js';
import { fmtUptime } from '../lib/format.js';
import { bandOf, exportUrl, getHistorySettings, putHistorySettings, stepTimes } from '../lib/history.js';
import { HistoryRange } from '../lib/history-range.js';
import { messages } from '../lib/i18n.js';
import { readingName } from '../lib/reading-names.js';
import { Series } from '../lib/series.js';
import { changedSince, dayOf, deleteSession, figuresOf, getSession, GRAPHS, headlineOf, lengthOf, nameOf, partlyMeasured, timeOf, whenOf } from '../lib/sessions.js';
import { poll } from '../ui.js';
import { onThisPc } from '../shell.js';
import { sessionHref, sessionIcon } from './game-sessions.js';
import './sensors-events.js';

/** @typedef {import('../lib/sessions.js').Session} Session */
/** @typedef {import('../lib/sessions.js').Figure} Figure */
/** @typedef {import('../kit/graph.js').GraphSeries} GraphSeries */

const t = messages('sessions.one', {
  measure: 'Measure the frame rate',
  measureHelp: 'Counted from Candela’s start, for a little processor time: a game’s anti-cheat may refuse it once the game runs. Windows allows it with administrator rights; without them, RivaTuner Statistics Server has to run.',
  measureOn: 'The frame rate is measured from the next game on',
  measureOff: 'The frame rate is no longer measured for sessions',
  measureFailed: 'Couldn’t change it',
  notNow: 'Not now',
  delete: 'Delete…',
  deleteTitle: 'Delete this session?',
  deleteText: '{name}, {when}',
  deleted: 'Deleted',
  notDeleted: 'Couldn’t delete it',
  loading: 'Loading…',
  failed: 'Couldn’t load the game sessions.',
  back: 'All sessions',
  gone: 'This session is no longer there',
  span: '{day}, {from} to {to}',
  spanDays: '{from} to {to}',
  since: 'Since {when}',
  played: '{length} played',
  profile: 'Profile {name}',
  running: 'Running',
  comparedWith: 'Compared with',
  sinceThen: 'Since then: {what}',
  first: 'No earlier session to compare with',
  noFrames: 'No frame rate was measured.',
  partFrames: 'The frame rate was measured for {length} of it.',
  csv: 'Save as CSV',
  'graph.frames': 'Frame rate',
  'graph.temps': 'Temperatures',
  'graph.power': 'Power',
  'graph.load': 'Load',
  tooOld: { one: 'No graphs: the history goes back {n} day.', other: 'No graphs: the history goes back {n} days.' },
  noGraphs: 'No graphs: the history has nothing of this time.',
  figures: 'All figures',
  figure: 'Figure',
  thisTime: 'This time',
  lastTime: 'Last time',
  difference: 'Difference',
  // The title of a difference to the last time: "against yesterday", "against 22 Dec".
  against: 'against {day}',
});

const SECOND = 1000, MINUTE = 60 * SECOND, DAY = 86_400 * SECOND;
/** How often a session that still runs is asked for. */
const LOOK = 5 * SECOND;
/** Whether the offer to measure the frame rate was turned down. */
const NOT_NOW = 'sessions.noFrames';

/** Puts the frame rate's measuring on or off; whether it did. @param {boolean} on */
export async function setMeasure(on) {
  try {
    await putHistorySettings({ game_frames: on });
    toast(on ? t('measureOn') : t('measureOff'), { kind: 'ok', timeout: 2500 });
    return true;
  } catch (e) {
    reportError(e, t('measureFailed'));
    return false;
  }
}

/** Asks, and deletes a session; whether it did. @param {Session} s */
export async function askDelete(s) {
  if (!await confirmDialog({ heading: t('deleteTitle'), message: t('deleteText', { name: nameOf(s), when: whenOf(s.begin) }) })) return false;
  try {
    await deleteSession(s.id);
    toast(t('deleted'), { kind: 'ok', timeout: 1800 });
    return true;
  } catch (e) {
    reportError(e, t('notDeleted'));
    return false;
  }
}

/**
 * The offer to measure the frame rate, once: until it is taken or turned down
 * (the list's menu has it too).
 * @param {import('../lib/sessions.js').FrameState | undefined} frames @param {() => void} done
 */
export function offer(frames, done) {
  if (!frames?.supported || frames.measured || !onThisPc() || storage.get(NOT_NOW, false)) return nothing;
  return html`<div class="gs-offer" data-part="offer">
    <cd-switch label=${t('measure')} .checked=${live(false)} @change=${async (/** @type {Event} */ e) => {
      const sw = /** @type {any} */ (e.currentTarget);
      if (!await setMeasure(true)) sw.checked = false;
      done();
    }}></cd-switch>
    <cd-help label=${t('measure')} .text=${t('measureHelp')}></cd-help>
    <cd-button ghost small icon-only icon="x" label=${t('notNow')} @click=${() => { storage.set(NOT_NOW, true); done(); }}></cd-button>
  </div>`;
}

/** A graph of the session: a reading each, filled again as the history answers. @typedef {{ key: typeof GRAPHS[number]['key'], series: GraphSeries[] }} Graph */

/** One session, `session` its id. `name` (CustomEvent) says what it is of, for the sheet's heading. */
class MonSession extends CdElement {
  static boxless = true;
  static properties = {
    session: {},
    data: { state: true },
    error: { state: true },
    graphs: { state: true },
    days: { state: true },
  };

  /** Its stretch of the history: "now" is its end. */
  #range = new HistoryRange({ changed: () => this.#took(), now: () => this.#end });
  #end = NaN;

  constructor() {
    super();
    this.session = '';
    /** @type {import('../lib/sessions.js').SessionAnswer | null} */
    this.data = null;
    /** @type {any} */
    this.error = null;
    /** Its graphs (null: still on their way). @type {Graph[] | null} */
    this.graphs = null;
    /** How far the history goes back, once it has nothing of it. @type {number | null} */
    this.days = null;
  }

  connectedCallback() {
    super.connectedCallback();
    const life = this.life;
    // One that runs goes on; one that is over stays as it is.
    poll(() => (!this.data || this.data.session.running ? this.#load(life) : undefined), LOOK, life);
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#range.stop();
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    if (!changed.has('session') || changed.get('session') === undefined) return;
    this.data = null;
    this.error = null;
    this.graphs = null;
    this.days = null;
    this.#range.stop();
    this.#load(this.life);
  }

  /** @param {AbortSignal} life */
  async #load(life) {
    const id = this.session;
    let d;
    try { d = await getSession(id, { signal: life }); } catch (e) {
      if (!life.aborted && id === this.session && !this.data) this.error = e;
      return;
    }
    if (life.aborted || id !== this.session || !d?.session) return;
    this.data = d;
    this.error = null;
    this.dispatchEvent(new CustomEvent('name', { detail: nameOf(d.session) }));
    this.#show(d.session);
  }

  /** Asks for the readings it has over its stretch; again each minute while it runs. @param {Session} s */
  #show(s) {
    if (this.#range.span && s.end - this.#end < MINUTE) return;
    this.#end = s.end;
    const names = GRAPHS.flatMap((g) => g.readings).filter((n) => n in s.readings || n === 'game.fps');
    this.#range.show(Math.max(SECOND, s.end - s.begin), names, Math.round(this.clientWidth || this.parentElement?.clientWidth || 640));
  }

  /** The history answered: the graphs take what it has. */
  #took() {
    const { answer, detail } = this.#range;
    if (!answer) {
      if (!this.graphs) this.#without();
      return;
    }
    const of = (/** @type {number[]} */ at, /** @type {(number | null)[]} */ values) => { const x = new Series(2); x.replace(at, values); return x; };
    /** @param {typeof answer} a @param {string} name */
    const values = (a, name) => {
      const band = bandOf(a, [name]);
      if (!band) return null;
      const at = stepTimes(a);
      return { data: of(at, band.avg), low: band.low && of(at, band.low), high: band.high && of(at, band.high) };
    };
    const graphs = GRAPHS.map(({ key, readings }) => ({ key, series: readings.flatMap((name, i) => {
      const v = values(answer, name), r = answer.readings.find((x) => x.name === name);
      const near = v && detail && values(detail, name);
      return v && r ? [/** @type {GraphSeries} */ ({ key: name, label: readingName(name, r.label), unit: r.unit, ...PLACES[i], ...v, detail: near && detail ? { ...near, from: detail.from, to: detail.to } : null })] : [];
    }) })).filter((g) => g.series.length);
    this.graphs = graphs;
    if (!graphs.length) this.#without();
  }

  /** The history has nothing of it: is it past what is kept? */
  async #without() {
    this.graphs = [];
    try {
      const { settings } = await getHistorySettings({ signal: this.life });
      this.days = settings.days;
    } catch { /* it says only that there is none */ }
  }

  async #delete() {
    if (this.data && await askDelete(this.data.session)) location.hash = '#/monitor/games';
  }

  /** @param {Session} s */
  #when(s) {
    const one = dayOf(s.begin) === dayOf(s.end);
    const parts = [
      s.running ? t('since', { when: whenOf(s.begin, undefined, { within: true }) }) : one ? t('span', { day: dayOf(s.begin), from: timeOf(s.begin), to: timeOf(s.end) }) : t('spanDays', { from: whenOf(s.begin), to: whenOf(s.end) }),
      t('played', { length: lengthOf(s) }),
      ...(s.profile ? [t('profile', { name: s.profile })] : []),
    ];
    return html`<p class="gs-when">${parts.map((p) => html`<span>${p}</span>`)}</p>`;
  }

  /** A difference to the last time, better or worse in words too; a screen reader says "1 °C more". @param {Figure} f @param {Session | null} [previous] */
  #difference(f, previous) {
    if (!f.diff) return nothing;
    const title = previous ? t('against', { day: dayOf(previous.begin, undefined, { within: true }) }) : nothing;
    return html`<span class="gs-diff" data-verdict=${f.verdict || nothing} title=${title}><span aria-hidden="true">${f.diff}</span><span class="vh">${f.spoken}</span>${f.word ? html` <em>${f.word}</em>` : nothing}</span>`;
  }

  /** @param {Session} s */
  #graphPart(s) {
    const { graphs } = this;
    if (graphs && !graphs.length) {
      const old = this.days !== null && Date.now() - s.end > this.days * DAY;
      return html`<p class="gs-quiet">${old ? t('tooOld', { n: this.days }) : t('noGraphs')}</p>`;
    }
    return html`<div class="gs-graphs">${repeat(graphs ?? [], (g) => g.key, (g) => html`<section class="gs-graph">
      <h3>${t(/** @type {any} */ (`graph.${g.key}`))}</h3>
      <cd-graph label=${t(/** @type {any} */ (`graph.${g.key}`))} rows="2" sync="session" empty legend=${g.key === 'frames' ? 'none' : nothing}
        .from=${s.begin} .to=${this.#end} min=${g.key === 'temps' ? nothing : 0} max=${g.key === 'load' ? 100 : nothing}
        .series=${g.series}
        @view=${(/** @type {CustomEvent} */ e) => this.#range.zoom(e.detail.view, Math.round(e.detail.width) || 640)}></cd-graph>
    </section>`)}</div>
      <cd-mon-events .from=${s.begin} .to=${this.#end}></cd-mon-events>`;
  }

  /** @param {Session} s @param {Session | null} previous */
  #table(s, previous) {
    const groups = figuresOf(s, previous);
    if (!groups.length) return nothing;
    return html`<table class="gs-table">
      <caption>${t('figures')}</caption>
      <thead><tr><th scope="col"><span class="vh">${t('figure')}</span></th><th scope="col">${t('thisTime')}</th>
        ${previous ? html`<th scope="col">${t('lastTime')}</th><th scope="col">${t('difference')}</th>` : nothing}</tr></thead>
      ${groups.map((g) => html`<tbody>
        <tr class="gs-group"><th scope="rowgroup" colspan=${previous ? 4 : 2}>${g.title}</th></tr>
        ${g.figures.map((f) => html`<tr data-figure=${f.key}><th scope="row">${f.label}${f.note ? html` <small>${f.note}</small>` : nothing}</th><td>${f.text}</td>
          ${previous ? html`<td class="gs-was">${f.was || '–'}</td><td>${this.#difference(f, previous)}</td>` : nothing}</tr>`)}
      </tbody>`)}
    </table>`;
  }

  render() {
    const back = html`<cd-button ghost small icon="back" label=${t('back')} href="#/monitor/games"></cd-button>`;
    if (!this.data) {
      if (!this.error) return html`<div class="gs-bar">${back}</div><cd-toolbar text=${t('loading')}></cd-toolbar>`;
      return html`<div class="gs-bar">${back}</div>${this.error.status === 404 ? html`<cd-empty heading=${t('gone')}></cd-empty>`
        : html`<cd-note tone="bad" heading=${t('failed')} text=${this.error.message || String(this.error)}></cd-note>`}`;
    }
    const { session: s, previous, frames } = this.data;
    const asks = s.frames || s.running ? nothing : offer(frames, () => { this.requestUpdate(); this.#load(this.life); });
    const changed = changedSince(s, previous);
    const logged = (this.graphs ?? []).flatMap((g) => g.series.map((x) => x.key));
    return html`<div class="gs-bar">${back}<span class="gs-tools">
        ${logged.length ? html`<cd-button ghost small icon="download" label=${t('csv')} href=${exportUrl({ readings: logged, from: s.begin, to: s.end, session: s.gpu && s.id })}></cd-button>` : nothing}
        ${onThisPc() && !s.running ? html`<cd-button ghost small icon="trash" label=${t('delete')} @click=${() => this.#delete()}></cd-button>` : nothing}</span></div>
      <header class="gs-head">${sessionIcon(s, 'md')}<div>${s.running ? html`<cd-badge tone="ok">${t('running')}</cd-badge>` : nothing}${this.#when(s)}
        <p class="gs-quiet">${previous ? html`${t('comparedWith')} <a href=${sessionHref(previous.id)}>${whenOf(previous.begin, undefined, { within: true })}</a>` : t('first')}</p>
        ${changed ? html`<p class="gs-quiet" data-part="changed">${t('sinceThen', { what: changed })}</p>` : nothing}</div></header>
      <dl class="gs-heads">${headlineOf(s, previous).map((f) => html`<div data-figure=${f.key}><dt>${f.label}</dt>
        <dd><b>${f.text.slice(0, -f.unit.length - 1)}</b> <span class="unit">${f.unit}</span></dd>${previous ? html`<dd>${this.#difference(f, previous)}</dd>` : nothing}</div>`)}</dl>
      ${s.frames ? (partlyMeasured(s) ? html`<p class="gs-quiet">${t('partFrames', { length: fmtUptime(s.frames.seconds) })}</p>` : nothing)
        : asks !== nothing ? asks
          : frames?.supported && !s.running ? html`<p class="gs-quiet">${t('noFrames')} <cd-help label=${t('measure')} .text=${t('measureHelp')}></cd-help></p>` : nothing}
      ${this.#graphPart(s)}
      ${this.#table(s, previous)}`;
  }
}
customElements.define('cd-mon-session', MonSession);
