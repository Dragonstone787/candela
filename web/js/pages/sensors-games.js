// @ts-check
// Monitor › Game sessions (`#/monitor/games`): what the PC did each time a game was
// played (docs/develop/api/game-sessions.md). The list, newest first, with "Record
// now" for anything else; one session (`#/monitor/games/<id>`) is sensors-session.js.
// In a sheet over the Monitor, as the alerts are.

import { reportError, toast } from '../core.js';
import { CdElement } from '../base/element.js';
import { html, live, nothing } from '../base/lit.js';
import { confirmDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/layout.js';
import '../kit/menu.js';
import '../kit/sheet.js';
import { putHistorySettings } from '../lib/history.js';
import { messages } from '../lib/i18n.js';
import { missingText } from '../lib/reading-names.js';
import { deleteSessions, getSessions, nameOf, startSession, stopSession } from '../lib/sessions.js';
import { poll, promptDialog } from '../ui.js';
import { onThisPc } from '../shell.js';
import { sessionHref, sessionRows } from './game-sessions.js';
import { askDelete, offer, setMeasure } from './sensors-session.js';

/** @typedef {import('../lib/sessions.js').Session} Session */

const t = messages('sessions', {
  title: 'Game sessions',
  about: 'About game sessions',
  aboutWhat: 'Candela notes what the PC did while a game ran: how long, how hot, how much power. A game that is back within five minutes goes on in the same session; less than two minutes isn’t kept.',
  aboutLong: 'A session’s figures stay for up to two years, its graphs as long as the history has them.',
  aboutRecord: '“Record now” does the same for anything else, such as a benchmark.',
  record: 'Record now',
  recordName: 'Name',
  recordPlaceholder: 'Benchmark',
  start: 'Start',
  stop: 'Stop recording',
  more: 'More',
  measure: 'Measure the frame rate',
  measureFailed: 'Couldn’t change it',
  cantMeasure: 'The frame rate can’t be measured now.',
  deleteAll: 'Delete all…',
  deleteAllTitle: 'Delete all game sessions?',
  deleteAllText: 'Their figures can’t be worked out again.',
  delete: 'Delete…',
  deleted: 'Deleted',
  notDeleted: 'Couldn’t delete it',
  notStarted: 'Couldn’t start recording',
  notStopped: 'Couldn’t stop recording',
  open: 'Open',
  loading: 'Loading…',
  failed: 'Couldn’t load the game sessions.',
  newer: 'Game sessions need a newer version of the Candela service.',
  broken: 'Sessions can’t be kept now.',
  none: 'No game sessions yet',
  noneText: 'The next game you play for more than two minutes shows here.',
  off: 'The history is off, so nothing is recorded.',
  turnOn: 'Switch it on',
  showAll: { one: 'Show {n} more', other: 'Show {n} more' },
});

/** How often the list looks for what is new, at its first few rows only. */
const LOOK = 5000;
const HEAD = 3;
/** The rows shown at first. */
const ROWS = 50;

/** @param {Session} s */
const isRunning = (s) => s.running;

/** The sheet: the list or, with an id in the address, one session. `route`: the address after `#/monitor/`. */
class MonGames extends CdElement {
  static boxless = true;
  static properties = {
    route: { attribute: false },
    heading: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    this.heading = '';
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (changed.has('route')) this.heading = '';
  }

  render() {
    const open = this.route[0] === 'games', id = open ? this.route[1] ?? '' : '';
    return html`<cd-sheet heading=${this.heading || t('title')} size="full" modal .open=${live(open)}
      .body=${open ? html`<div class="mon-sheet-body">${id
        ? html`<cd-mon-session session=${id} @name=${(/** @type {CustomEvent<string>} */ e) => { this.heading = e.detail; }}></cd-mon-session>`
        : html`<cd-mon-sessions></cd-mon-sessions>`}</div>` : nothing}
      @close=${() => { if (/^#\/monitor\/games(\/|$)/.test(location.hash)) location.hash = '#/monitor'; }}></cd-sheet>`;
  }
}
customElements.define('cd-mon-games', MonGames);

/** The list. */
class MonSessions extends CdElement {
  static boxless = true;
  static properties = {
    data: { state: true },
    error: { state: true },
    all: { state: true },
  };

  constructor() {
    super();
    /** @type {import('../lib/sessions.js').SessionsAnswer | null} */
    this.data = null;
    /** @type {any} */
    this.error = null;
    /** Every row is shown, not only the first ROWS. */
    this.all = false;
  }

  connectedCallback() {
    super.connectedCallback();
    const life = this.life;
    poll(() => this.#look(life), LOOK, life);
  }

  /** What is new: all of them at first, then the first few, and all again when those aren't the same ones. @param {AbortSignal} life */
  async #look(life) {
    const have = this.data;
    if (!have) return this.#load(life);
    let d;
    try { d = await getSessions({ limit: HEAD }, { signal: life }); } catch { return; }
    if (life.aborted || !Array.isArray(d?.sessions) || this.data !== have) return;
    const head = have.sessions.slice(0, HEAD);
    if (d.sessions.map((s) => s.id).join() !== head.map((s) => s.id).join()) return this.#load(life);
    this.data = { ...d, sessions: [...d.sessions, ...have.sessions.slice(HEAD)] };
  }

  /** @param {AbortSignal} life */
  async #load(life) {
    try {
      const d = await getSessions({}, { signal: life });
      if (life.aborted || !Array.isArray(d?.sessions)) return;
      this.data = d;
      this.error = null;
    } catch (e) { if (!life.aborted && !this.data) this.error = e; }
  }

  async #record() {
    const name = await promptDialog({ title: t('record'), label: t('recordName'), placeholder: t('recordPlaceholder'), confirm: t('start') });
    if (name === null) return;
    try { await startSession(name); } catch (e) { reportError(e, t('notStarted')); }
    await this.#load(this.life);
  }

  /** @param {import('../kit/button.js').CdButton} button */
  #stop(button) {
    return button.run(async () => {
      try {
        const { session } = await stopSession();
        location.hash = sessionHref(session.id);
      } catch (e) {
        reportError(e, t('notStopped'));
        await this.#load(this.life);
      }
    });
  }

  async #deleteAll() {
    if (!await confirmDialog({ heading: t('deleteAllTitle'), message: t('deleteAllText') })) return;
    try {
      await deleteSessions();
      toast(t('deleted'), { kind: 'ok', timeout: 1800 });
    } catch (e) { reportError(e, t('notDeleted')); }
    await this.#load(this.life);
  }

  /** @param {import('../kit/button.js').CdButton} button */
  #turnOn(button) {
    return button.run(async () => {
      try { await putHistorySettings({ enabled: true }); } catch (e) { reportError(e, t('measureFailed')); }
      await this.#load(this.life);
    });
  }

  #tools() {
    const d = this.data;
    if (!d) return nothing;
    const here = onThisPc();
    const byHand = d.sessions.some((s) => s.running && s.kind === 'manual');
    const items = [
      ...(d.frames?.supported ? [{ label: t('measure'), checked: d.frames.measured, run: async () => { await setMeasure(!d.frames.measured); await this.#load(this.life); } }, { separator: /** @type {const} */ (true) }] : []),
      { label: t('deleteAll'), icon: 'trash', danger: true, disabled: d.sessions.every(isRunning), run: () => this.#deleteAll() },
    ];
    return html`<cd-help label=${t('about')} .text=${[t('aboutWhat'), t('aboutLong'), t('aboutRecord')]}></cd-help>
      ${!here ? nothing : html`${byHand
        ? html`<cd-button icon="stop" label=${t('stop')} @click=${(/** @type {Event} */ e) => this.#stop(/** @type {any} */ (e.currentTarget))}></cd-button>`
        : html`<cd-button icon="pulse" label=${t('record')} ?disabled=${!d.enabled} @click=${() => this.#record()}></cd-button>`}
        <cd-menu label=${t('more')} placement="bottom-end" .items=${items}><cd-button ghost icon-only icon="more" label=${t('more')}></cd-button></cd-menu>`}`;
  }

  /** @param {Session} s @returns {import('../kit/menu.js').Actions} */
  #menu(s) {
    return { name: nameOf(s), items: () => [
      { label: t('open'), icon: 'pulse', href: sessionHref(s.id) },
      ...(onThisPc() ? [{ separator: /** @type {const} */ (true) }, { label: t('delete'), icon: 'trash', danger: true, disabled: s.running, run: async () => { if (await askDelete(s)) this.#load(this.life); } }] : []),
    ] };
  }

  render() {
    const d = this.data;
    if (!d) {
      if (!this.error) return html`<cd-toolbar text=${t('loading')}></cd-toolbar>`;
      return this.error.missing ? html`<cd-note text=${t('newer')}></cd-note>` : html`<cd-note tone="bad" heading=${t('failed')} text=${this.error.message || String(this.error)}></cd-note>`;
    }
    const shown = this.all ? d.sessions : d.sessions.slice(0, ROWS), hidden = d.sessions.length - shown.length;
    const wanting = d.sessions.some((s) => !s.frames);
    return html`<cd-section .actions=${this.#tools()}>
      ${d.enabled ? nothing : html`<cd-note tone="warn" text=${t('off')}>${onThisPc()
        ? html`<cd-button small label=${t('turnOn')} @click=${(/** @type {Event} */ e) => this.#turnOn(/** @type {any} */ (e.currentTarget))}></cd-button>` : nothing}</cd-note>`}
      ${d.error ? html`<cd-note tone="warn" heading=${t('broken')} text=${d.error}></cd-note>` : nothing}
      ${d.frames?.supported && d.frames.measured && d.frames.problem ? html`<cd-note tone="warn" heading=${t('cantMeasure')} text=${missingText(d.frames.problem)}></cd-note>` : nothing}
      ${wanting ? offer(d.frames, () => { this.requestUpdate(); this.#load(this.life); }) : nothing}
      ${d.sessions.length ? sessionRows(shown, { label: t('title'), menu: (s) => this.#menu(s) })
        : d.enabled ? html`<cd-empty heading=${t('none')} text=${t('noneText')}></cd-empty>` : nothing}
      ${hidden ? html`<cd-button class="gs-more" ghost label=${t('showAll', { n: hidden })} @click=${() => { this.all = true; }}></cd-button>` : nothing}
    </cd-section>`;
  }
}
customElements.define('cd-mon-sessions', MonSessions);

/** The view's name, for the window's title. */
export const gamesTitle = () => t('title');
/** The link to the sessions in the page's header. */
export const gamesItem = () => html`<cd-button class="mon-games-named" ghost icon="games" label=${t('title')} href="#/monitor/games"></cd-button>
  <cd-button class="mon-games-icon" icon-only icon="games" label=${t('title')} href="#/monitor/games"></cd-button>`;
