// @ts-check
// Game sessions as rows (lib/sessions.js): the list Monitor shows (sensors-games.js),
// and <cd-game-sessions>, a game's last few on its own page and in its sheet in the
// library. A row is a link to the session, `#/monitor/games/<id>`.

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { actions } from '../kit/menu.js';
import '../kit/button.js';
import '../kit/card.js';
import { formatNumber, messages } from '../lib/i18n.js';
import { gameOf, getSessions, lengthOf, nameOf, powerOf, whenOf } from '../lib/sessions.js';
import { enc } from '../lib/util.js';

/** @typedef {import('../lib/sessions.js').Session} Session */

const t = messages('sessions.rows', {
  last: 'Last sessions',
  all: 'All sessions',
  whenFor: '{when} · {length}',
  running: 'Running · {length}',
  fps: 'fps',
  low1: '1 % low',
  gpu: 'GPU',
  cpu: 'CPU',
  power: 'Power',
});

/** How many a game's page shows. */
const FEW = 3;

/** @param {string} id */
export const sessionHref = (id) => `#/monitor/games/${enc(id)}`;

/** Icons that couldn't be loaded, so they aren't asked for at every update. @type {Set<string>} */
const broken = new Set();

/** The game's icon, else a plain glyph (a recording by hand: a graph's). @param {Session} s @param {'sm' | 'md'} [size] */
export function sessionIcon(s, size = 'sm') {
  const src = typeof s.icon === 'string' && s.icon.startsWith('/api/') && !broken.has(s.icon) ? s.icon : '';
  return html`<span class=${`game-ico ${size}${src ? ' has-img' : ''}`} aria-hidden="true">${src
    ? html`<img src=${src} alt="" decoding="async" loading="lazy" draggable="false" @error=${(/** @type {Event} */ e) => {
      broken.add(src);
      /** @type {HTMLElement} */ (e.currentTarget).hidden = true;
    }}>` : icon(s.kind === 'manual' ? 'pulse' : 'games')}</span>`;
}

/**
 * The values of a row, each with its column; a column no session has a value for
 * isn't there.
 * @type {{ key: 'fps' | 'low1' | 'gpu' | 'cpu' | 'power', unit: string, of: (s: Session) => number | null | undefined }[]}
 */
const COLUMNS = [
  { key: 'fps', unit: '', of: (s) => s.frames?.fps },
  { key: 'low1', unit: '', of: (s) => s.frames?.low_1 },
  { key: 'gpu', unit: '°C', of: (s) => s.readings['gpu.temp']?.max },
  { key: 'cpu', unit: '°C', of: (s) => s.readings['cpu.temp']?.max },
  { key: 'power', unit: 'W', of: (s) => powerOf(s)?.watts },
];

/**
 * The sessions as rows under their columns; narrow, each row names its values
 * itself. `named`: with the game's icon and name. `menu` gives a row its actions.
 * @param {Session[]} sessions @param {{ label: string, named?: boolean, menu?: ((s: Session) => import('../kit/menu.js').Actions) | null }} o
 */
export function sessionRows(sessions, { label, named = true, menu = null }) {
  const columns = COLUMNS.filter((c) => sessions.some((s) => typeof c.of(s) === 'number'));
  const row = (/** @type {Session} */ s) => {
    const when = s.running ? t('running', { length: lengthOf(s) }) : named ? t('whenFor', { when: whenOf(s.begin), length: lengthOf(s) }) : lengthOf(s);
    return html`<li ${menu ? actions(menu(s)) : nothing}><a class="gs-row" href=${sessionHref(s.id)}>
      ${named ? sessionIcon(s) : nothing}
      <span class="gs-what"><b>${named ? nameOf(s) : whenOf(s.begin)}</b><small ?data-on=${s.running}>${when}</small></span>
      <span class="gs-vs">${columns.map((c) => {
        const v = c.of(s);
        // No value: an empty place on a wide row, left out on a narrow one.
        return typeof v === 'number' ? html`<span class="gs-v" data-k=${c.key}><small>${t(c.key)}</small> ${formatNumber(v, { maximumFractionDigits: 0 })}${c.unit ? html` <i>${c.unit}</i>` : nothing}</span>` : html`<span class="gs-v" data-none></span>`;
      })}</span></a></li>`;
  };
  return html`<div class="gs">
    ${columns.length ? html`<div class="gs-cols" aria-hidden="true"><span></span><span class="gs-vs">${columns.map((c) => html`<span class="gs-v">${t(c.key)}</span>`)}</span></div>` : nothing}
    <ul class="gs-list" aria-label=${label}>${repeat(sessions, (s) => s.id, row)}</ul>
  </div>`;
}

/**
 * A game's last few sessions, and the way to all of them; nothing when it has none
 * (or the service doesn't know them). `game` is its program (`aces.exe`). In a card,
 * or with `in-sheet` as a part of the library's sheet.
 */
export class CdGameSessions extends CdElement {
  static boxless = true;
  static properties = {
    game: {},
    inSheet: { type: Boolean, attribute: 'in-sheet' },
    sessions: { state: true },
  };

  constructor() {
    super();
    this.game = '';
    this.inSheet = false;
    /** @type {Session[]} */
    this.sessions = [];
  }

  connectedCallback() {
    super.connectedCallback();
    // Put back by a page that draws itself anew: what was asked then was given up.
    if (this.hasUpdated) this.#load(gameOf(this.game));
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    if (changed.has('game')) this.#load(gameOf(this.game));
  }

  /** @param {string} game */
  async #load(game) {
    const { life } = this;
    /** @type {Session[]} */
    let sessions = [];
    if (game) {
      try {
        const d = await getSessions({ game, limit: FEW }, { signal: life });
        if (Array.isArray(d?.sessions)) sessions = d.sessions;
      } catch { /* the page does without */ }
    }
    if (!life.aborted && gameOf(this.game) === game) this.sessions = sessions;
  }

  render() {
    if (!this.sessions.length) return nothing;
    const rows = sessionRows(this.sessions, { label: t('last'), named: false });
    const all = html`<cd-button small ghost label=${t('all')} href="#/monitor/games"></cd-button>`;
    if (this.inSheet) return html`<section class="gls-part" data-part="sessions"><div class="gls-head"><h3>${t('last')}</h3><span class="gls-go">${all}</span></div>${rows}</section>`;
    return html`<cd-card class="gs-card" heading=${t('last')} .actions=${all}>${rows}</cd-card>`;
  }
}
customElements.define('cd-game-sessions', CdGameSessions);
