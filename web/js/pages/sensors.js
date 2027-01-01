// @ts-check
// Monitor (`#/monitor`, once Sensors): what the hardware reads. On top the
// overview (sensors-overview.js): a panel for each main part of the PC with its
// key figures and a graph, chosen with no setup, then the pinned readings as
// tiles of the same size; one time span for every graph, in the page's header.
// Below, all readings: a card for each part of the PC (docs/develop/api/sensors.md, Parts: a
// graphics card's driver, its power sensor and a WireView on its cable are one
// card), folded to its name and headline values until opened; the filter and
// the kinds' chips open what matches. A reading names its source when its part
// has several; a graphics card read by several sources shows its power from
// each, the most direct first, with their differences. A source group can be
// moved to another part, or kept on its own, from its menu ("Belongs to"); it
// offers the parts of the source's kind. Graphics cards are told apart by
// where they sit: with two or more, each card's title has its slot or PCI
// address in a quieter style; with one, only its menu says where. A card's
// menu renames it and puts it first. A source Candela can't place between two
// cards (a WireView) shows "Belongs to" in its card's head.
// Calculated is the last card: the calculated sensors as readings, made and
// changed there (`#/monitor/calculated` opens it). The alerts' state is one
// item in the page's header that opens the alerts and their log in a sheet
// (`#/monitor/alerts`); beside it the game sessions (`#/monitor/games`,
// sensors-games.js). With two or more graphics cards, the Panels menu opens their
// names and order in a side sheet (`#/monitor/cards`, sensors-cards.js). The count and the sources go to the foot.
// `#/monitor/reading/<id>` (what search opens for a reading) opens the reading's
// card, its group and its summary row, scrolls to its row and marks it.

import { PAGES, api, reportError, storage, toast } from '../core.js';
import { litPage } from '../base/page.js';
import { CdElement } from '../base/element.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { TREND_FLOOR, Trend } from '../kit/value-table.js';
import { actions } from '../kit/menu.js';
import '../kit/graph.js';
import '../kit/segmented.js';
import '../kit/button.js';
import '../kit/card.js';
import '../kit/display.js';
import '../kit/field.js';
import '../kit/layout.js';
import '../kit/menu.js';
import '../kit/sheet.js';
import { fmtValue } from '../lib/format.js';
import { getHistory, getHistoryReadings, MAX_ASKED } from '../lib/history.js';
import { messages } from '../lib/i18n.js';
import { missingText, originName, partName, sensorName, sensorNameOf } from '../lib/reading-names.js';
import { SET_MIN, belongsToItems, cardItems, diffText, givesNoTemperature, graphicsCards, loggedNames, marginText, measuresName, partsOf, partTitle, tightTitle, readingSets, titleText } from '../lib/sensor-parts.js';
import { isObj, num } from '../lib/util.js';
import { followSensors, sensors, sensorsError, status } from '../state.js';
import { onThisPc } from '../shell.js';
import { promptDialog } from '../ui.js';
import { withReading, withoutReading } from '../lib/chart-readings.js';
import { SHORT, SPANS, pinCard } from './sensors-overview.js';
import { CALC_HELP, calcText, editCalculated, loadCalculated, loadSignals } from './sensors-calculated.js';
import './sensors-alerts.js';
import { severalCards } from './sensors-cards.js';
import { gamesItem, gamesTitle } from './sensors-games.js';

/** @typedef {import('../state.js').Reading} Reading */
/** @typedef {import('../state.js').ReadingPart} ReadingPart */
/** @typedef {import('../state.js').SensorPart} SensorPart */
/** @typedef {import('../kit/value-table.js').ValueGroup} ValueGroup */
/** @typedef {import('../kit/value-table.js').ValueRow} ValueRow */

const t = messages('monitor', {
  title: 'Monitor',
  titleAlerts: 'Alerts',
  span: 'Time span',
  days: { one: '{n} day', other: '{n} days' },
  // Behind the "?" beside the spans, a paragraph each.
  aboutGraphs: 'About the graphs',
  helpLine: 'Over an hour or more, the line is the average of each step, and the light band behind it goes from the lowest to the highest.',
  helpEmpty: 'Shaded: nothing was recorded, because Candela or the PC was off.',
  helpZoom: 'Ctrl and the mouse wheel zoom in, on a touch screen two fingers.',
  helpAdd: 'The plus on a graph adds another reading to it.',
  panels: 'Panels',
  titleCards: 'Graphics cards',
  openCards: 'Graphics cards…',
  allReadings: 'All readings',
  filter: 'Filter by name, part, source or kind',
  filterShort: 'Filter',
  kinds: 'Kinds',
  reset: 'Reset min and max',
  resetDone: 'Min and max reset',
  resetFailed: 'Couldn’t reset min and max',
  loading: 'Loading…',
  loadFailed: 'Couldn’t load the sensors.',
  noSensors: 'No sensors yet',
  noSensorsFound: 'The sensor sources found nothing to read on this machine.',
  noSources: 'No sensor sources are running. Turn them on in Settings.',
  openSettings: 'Open settings',
  nothingMatches: 'Nothing matches',
  nothingMatchesText: 'No reading matches the filter.',
  clearFilter: 'Clear the filter',
  sensor: 'Sensor',
  unknownPart: 'Unknown hardware',
  partMenu: 'Menu for {name}',
  // A kind of reading: a group's heading and a chip.
  'kind.temperature': 'Temperatures',
  'kind.fan': 'Fans',
  'kind.voltage': 'Voltages',
  'kind.current': 'Currents',
  'kind.power': 'Power',
  'kind.clock': 'Clocks',
  'kind.load': 'Load',
  'kind.data': 'Data',
  'kind.throughput': 'Throughput',
  'kind.energy': 'Energy',
  'kind.other': 'Other',
  // A summary row of alike readings.
  setTitle: { one: '{label}: {n} reading', other: '{label}: {n} readings' },
  setNow: 'Now: their average ({range}); min, avg and max over all of them',
  setRange: '{lo} to {hi}',
  noValues: 'no values',
  signalTitle: '{label}\nSignal: sensor:{id}',
  readings: { one: '{n} reading', other: '{n} readings' },
  parts: { one: '{n} part', other: '{n} parts' },
  sources: 'Sources:',
  sourceCount: '{name} {n}',
  sourceFailed: '{name} not working',
  noSourcesRunning: 'No sources running',
  // A graphics card's power by its sources.
  power: 'Power',
  powerHelp: 'The same power read by each source, the most direct first: a WireView on the cable, then the card’s own connector sensor (ASUS Power Detector+), then the driver, which reads the whole card. Each difference is to the first. Cable and connector should agree; past 5 % and 10 W the difference is marked.',
  tooFar: 'Cable and connector differ by more than 5 % and 10 W.',
  // A drive that gives no temperature.
  temperature: 'Temperature',
  noTemperature: 'none',
  noTemperatureHelp: 'The drive gives Candela no temperature. USB drives aren’t asked, a resting hard disk isn’t woken for it, and virtual drives have none.',
  // Calculated.
  calculated: 'Calculated',
  aboutCalculated: 'About calculated sensors',
  newCalc: 'New calculated sensor',
  editCalc: 'Edit…',
  noCalc: 'No calculated sensors yet',
  calcHere: 'Calculated sensors can be made and changed on the PC Candela runs on.',
  // A WireView Pro II that is found but gives nothing.
  wireview: 'No WireView Pro II found.',
  wireviewText: 'Windows shows no serial port with its USB ids (0483:5740). Connect its USB cable to the PC (its display works without it). In Device Manager it shows under Ports (COM & LPT). The original WireView Pro has no USB data at all, and the WireView II (without “Pro”) answers in a format Candela can’t read yet.',
  moved: '{source} moved',
  notMoved: 'Couldn’t move {source}',
  // A source that waits for the user between two graphics cards.
  pick: 'Belongs to',
  pickOf: 'Belongs to: {name}',
  pickHelp: 'Candela can’t tell which graphics card this source measures. Choose its card here; until then it stays on its own.',
  // A graphics card's name and order.
  renameTitle: 'Rename {name}',
  name: 'Name',
  renameHelp: 'Empty: {auto}',
  renamed: 'Name saved',
  notRenamed: 'Couldn’t save the name',
  notOrdered: 'Couldn’t change the order',
});

/** The time spans to choose from: the units are the same in every language, the days aren't. */
const spans = () => SPANS.map((ms) => ({
  value: String(ms),
  label: ms > 86_400_000 ? t('days', { n: ms / 86_400_000 }) : ms >= 3_600_000 ? `${ms / 3_600_000} h` : `${ms / 60_000} min`, // i18n-ignore
}));

/** The kinds of reading in their usual order. */
const KINDS = ['temperature', 'fan', 'voltage', 'current', 'power', 'clock', 'load', 'data', 'throughput', 'energy', 'other'];
/** A kind's name. @param {string} kind */
const kindLabel = (kind) => t(/** @type {any} */ (`kind.${KINDS.includes(kind) ? kind : 'other'}`));
/** How much of a reading's history its line shows: a minute, at one answer a second. */
const HISTORY = 60;
/** The kinds a folded card's headline values come from when its part has no key figures, in order. */
const HEADLINE = ['temperature', 'load', 'power', 'fan', 'clock', 'data', 'other'];
/** Calculated sensors' readings (`calc/<id>`): shown in the Calculated card. */
const isCalc = (/** @type {Reading} */ r) => r.id.startsWith('calc/');

/** How long a reading to reveal is looked for while the readings come, and how long its row stays marked, in ms. */
const REVEAL_MS = 5000;
const MARK_MS = 2400;
/** @param {string[]} rest */
const viewOf = (rest) => (['calculated', 'alerts', 'cards', 'games'].includes(rest[0]) ? rest[0] : 'readings');
const collator = new Intl.Collator(undefined, { numeric: true });

/**
 * The page: its header (the time span, the panels shown, the alerts' state),
 * the overview, all readings, and the alerts' sheet. It keeps the pins, the
 * span and the hidden panels.
 */
class SensorsPage extends CdElement {
  static properties = {
    route: { attribute: false },
    pins: { state: true },
    span: { state: true },
    hiddenPanels: { state: true },
    charts: { state: true },
    panels: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    /** The pinned readings' ids, in the order they were pinned, kept. @type {string[]} */
    this.pins = /** @type {unknown[]} */ (storage.get('sensors.pinned', [])).filter((x) => typeof x === 'string');
    const span = Number(storage.get('sensors.pinSpan', SHORT));
    this.span = SPANS.includes(span) ? span : SHORT;
    /** The overview's panels hidden by hand, kept. */
    this.hiddenPanels = new Set(/** @type {string[]} */ (storage.get('sensors.hiddenPanels', [])));
    /** The readings added to the cards' graphs, by card, kept. @type {Record<string, unknown>} */
    this.charts = {};
    const charts = storage.get('sensors.charts', {});
    if (isObj(charts)) this.charts = charts;
    /** The panels this PC has. @type {{ key: string, label: string }[]} */
    this.panels = [];
    /** The cards' sheet was opened from the page (closing it goes Back). */
    this.pushed = false;
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    const view = viewOf(this.route);
    if (changed.has('route')) this.pushed = view === 'cards' && changed.get('route') !== undefined;
    const sub = view === 'alerts' ? t('titleAlerts') : view === 'games' ? gamesTitle() : view === 'cards' ? t('titleCards') : view === 'calculated' ? t('calculated') : '';
    document.title = sub ? `${sub} – ${t('title')} – Candela` : `${t('title')} – Candela`;
  }

  /** @param {string} id @param {boolean} pinned */
  #pin(id, pinned) {
    const next = this.pins.filter((x) => x !== id);
    if (pinned) next.push(id);
    this.pins = next;
    storage.set('sensors.pinned', next);
    if (!pinned) this.#chart(pinCard(id), []);
  }

  /** Keeps which readings are on a card's graph besides its own. @param {string} key @param {(string | null)[]} names */
  #chart(key, names) {
    const { [key]: _, ...others } = this.charts;
    this.charts = names.length ? { ...others, [key]: names } : others;
    storage.set('sensors.charts', this.charts);
  }

  /** @param {string} key @param {boolean} hide */
  #hide(key, hide) {
    const next = new Set(this.hiddenPanels);
    if (hide) next.add(key); else next.delete(key);
    this.hiddenPanels = next;
    storage.set('sensors.hiddenPanels', [...next]);
  }

  #head() {
    const items = this.panels.map((p) => ({ label: p.label, checked: !this.hiddenPanels.has(p.key), run: () => this.#hide(p.key, !this.hiddenPanels.has(p.key)) }));
    const cards = severalCards.value ? [...(items.length ? [{ separator: /** @type {const} */ (true) }] : []), { label: t('openCards'), icon: 'k-gpu', href: '#/monitor/cards' }] : [];
    const menu = [...items, ...cards];
    return html`<div class="mon-head">
      <cd-segmented label=${t('span')} hide-label .options=${spans()} .value=${live(String(this.span))}
        @change=${(/** @type {Event} */ e) => { this.span = Number(/** @type {any} */ (e.currentTarget).value); storage.set('sensors.pinSpan', this.span); }}></cd-segmented>
      <cd-help label=${t('aboutGraphs')} .text=${[t('helpLine'), t('helpEmpty'), t('helpZoom'), t('helpAdd')]}></cd-help>
      ${menu.length ? html`<cd-menu label=${t('panels')} placement="bottom-end" .items=${menu}><cd-button icon-only icon="layout" label=${t('panels')}></cd-button></cd-menu>` : nothing}
      ${gamesItem()}
      <cd-mon-alerts-item @open=${() => { location.hash = '#/monitor/alerts'; }}></cd-mon-alerts-item>
    </div>`;
  }

  render() {
    const view = viewOf(this.route);
    return html`<cd-page heading=${t('title')} .actions=${this.#head()}>
      <cd-mon-overview .pins=${this.pins} span=${this.span} .hiddenPanels=${this.hiddenPanels} .charts=${this.charts}
        @unpin=${(/** @type {CustomEvent} */ e) => this.#pin(e.detail.key, false)}
        @hide=${(/** @type {CustomEvent} */ e) => this.#hide(e.detail.key, true)}
        @add=${(/** @type {CustomEvent} */ e) => this.#chart(e.detail.key, withReading(this.charts[e.detail.key], e.detail.name))}
        @remove=${(/** @type {CustomEvent} */ e) => this.#chart(e.detail.key, withoutReading(this.charts[e.detail.key], e.detail.name))}
        @panels=${(/** @type {CustomEvent} */ e) => { this.panels = e.detail; }}></cd-mon-overview>
      <cd-sensor-readings .pins=${this.pins} ?calculated=${view === 'calculated'} .reveal=${this.route[0] === 'reading' ? this.route[1] ?? '' : ''}
        @pin=${(/** @type {CustomEvent} */ e) => this.#pin(e.detail.key, e.detail.pinned)}></cd-sensor-readings>
      <cd-sheet heading=${t('titleAlerts')} size="full" modal ?open=${view === 'alerts'}
        .body=${view === 'alerts' ? html`<div class="mon-sheet-body"><cd-sensor-alerts></cd-sensor-alerts></div>` : nothing}
        @close=${() => { if (location.hash === '#/monitor/alerts') location.hash = '#/monitor'; }}></cd-sheet>
      <cd-mon-games .route=${this.route}></cd-mon-games>
      <cd-sheet class="st-sheet" heading=${t('titleCards')} .open=${live(view === 'cards')}
        .body=${view === 'cards' ? html`<div class="st-sheet-body"><cd-sensor-cards mark=${this.route[1] ?? ''}></cd-sensor-cards></div>` : nothing}
        @close=${() => {
          if (viewOf(this.route) !== 'cards') return;
          if (this.pushed) history.back(); else location.replace('#/monitor');
        }}></cd-sheet>
    </cd-page>`;
  }
}
customElements.define('cd-sensors-page', SensorsPage);

/**
 * @typedef {object} PartCard
 * @property {string} key `part:<part key>`, what the page keeps it open by.
 * @property {string} part The part's key.
 * @property {string} name
 * @property {SensorPart | null} info The service's part (null from an older service).
 * @property {number} count The readings that match the filter.
 * @property {boolean} collapsed
 * @property {string[]} head Its headline readings' ids, when its part has no key figures.
 * @property {ValueGroup[]} groups
 */

/** @typedef {import('../lib/sensor-parts.js').ReadingSet} ReadingSet */

/**
 * All readings: a filter and the kinds' chips, a card for each part (folded to
 * its headline values until opened), the Calculated card and, at the foot, the
 * sources. `pins` are the pinned readings' ids; `pin` ({ key, pinned }) asks the
 * page to pin or unpin one; `calculated` opens the Calculated card.
 */
class SensorReadings extends CdElement {
  static boxless = true;
  static properties = {
    query: { state: true },
    kinds: { state: true },
    collapsed: { state: true },
    opened: { state: true },
    pins: { attribute: false },
    calculated: { type: Boolean },
    calcOpen: { state: true },
    calc: { state: true },
    reveal: { attribute: false },
    marked: { state: true },
  };

  constructor() {
    super();
    this.query = '';
    /** The kinds whose chips are pressed: only their readings show. @type {Set<string>} */
    this.kinds = new Set();
    /** Groups closed by hand (`kind:<part>/<kind>`), kept. */
    this.collapsed = new Set(/** @type {string[]} */ (storage.get('sensors.collapsed', [])));
    /** Cards, summary rows and big groups opened by hand (`part:<part>`, `set:…`, `kind:…`), kept; the others stay folded. */
    this.opened = new Set(/** @type {string[]} */ (storage.get('sensors.opened', [])));
    /** @type {string[]} */
    this.pins = [];
    this.calculated = false;
    /** Whether the Calculated card is open. */
    this.calcOpen = false;
    /** The calculated sensors (their formulas and ids), loaded while their card is open. @type {any[] | null} */
    this.calc = null;
    /** @type {import('./sensors-calculated.js').Signals} */
    this.signals = { values: {}, items: [] };
    /** @type {Map<string, Trend>} Each reading's last minute, and each summary row's (its average). */
    this.trends = new Map();
    /** The answer the trends took last. */
    this.took = -1;
    /** The history name that keeps each logged reading (null: not asked yet); lines already filled from it. */
    this.history = { names: /** @type {Map<string, string> | null} */ (null), asked: false, filled: new Set() };
    /**
     * The readings in their order, kept while the same readings come in the same
     * parts, with each one's part, the summary rows and the row each reading folds
     * into. `big`: the groups that would still show more than SET_MIN rows, which
     * start closed. `head`: each part's headline readings when it has no key figures.
     * `cold`: the drives that give no temperature.
     * @type {{ ids: string, order: string[], part: Map<string, ReadingPart>, sets: Map<string, ReadingSet>, setOf: Map<string, string>, big: Set<string>, head: Map<string, string[]>, multi: Set<string>, cold: Set<string> }}
     */
    this.sorted = { ids: '', order: [], part: new Map(), sets: new Map(), setOf: new Map(), big: new Set(), head: new Map(), multi: new Set(), cold: new Set() };
    /** @type {{ now(): void }} */
    this.poller = { now() {} };
    /** A reading to bring into view (`#/monitor/reading/<id>`), and the one marked now. */
    this.reveal = '';
    this.marked = '';
    /** Until when it looks for the reading to reveal. */
    this.revealUntil = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    this.poller = followSensors(this.life);
  }

  /**
   * The reading to reveal, once the readings are there: its card, group and
   * summary row open, as a click would open them, a filter that hides it gone;
   * then its row comes into view, marked for a moment. After each update.
   */
  #revealing() {
    const id = this.reveal;
    if (!id || Date.now() > this.revealUntil) return;
    const p = this.sorted.part.get(id);
    if (!p) return;
    if (this.marked !== id) {
      const group = `kind:${p.key}/${sensors.value?.readings.find((r) => r.id === id)?.kind ?? ''}`;
      const set = this.sorted.setOf.get(id);
      const opened = new Set([...this.opened, `part:${p.key}`, ...(set ? [set] : []), ...(this.sorted.big.has(group) ? [group] : [])]);
      if (opened.size !== this.opened.size) {
        this.opened = opened;
        storage.set('sensors.opened', [...opened]);
      }
      if (this.collapsed.has(group)) {
        this.collapsed = new Set([...this.collapsed].filter((k) => k !== group));
        storage.set('sensors.collapsed', [...this.collapsed]);
      }
      this.query = '';
      this.kinds = new Set();
      this.marked = id;
      return;
    }
    this.revealUntil = 0;
    const until = Date.now() + 2000;
    const look = () => {
      const row = /** @type {HTMLElement | null} */ (this.querySelector('tr.kit-vt-mark'));
      if (!row) { if (Date.now() < until) requestAnimationFrame(look); return; }
      row.scrollIntoView({ block: 'center', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
      window.setTimeout(() => { if (this.marked === id) this.marked = ''; }, MARK_MS);
    };
    look();
  }

  /** @param {string} key */
  #toggle(key) {
    const next = new Set(this.collapsed);
    if (next.has(key)) next.delete(key); else next.add(key);
    this.collapsed = next;
    storage.set('sensors.collapsed', [...next]);
  }

  /** @param {string} key @param {boolean} open */
  #openSet(key, open) {
    const next = new Set(this.opened);
    if (open) next.add(key); else next.delete(key);
    this.opened = next;
    storage.set('sensors.opened', [...next]);
  }

  /** @param {string} kind */
  #kind(kind) {
    const next = new Set(this.kinds);
    if (next.has(kind)) next.delete(kind); else next.add(kind);
    this.kinds = next;
  }

  /** @param {string} id @param {boolean} pinned */
  #pin(id, pinned) {
    this.dispatchEvent(new CustomEvent('pin', { detail: { key: id, pinned } }));
  }

  /** @param {import('../kit/button.js').CdButton} button */
  async #reset(button) {
    await button.run(async () => {
      try {
        await api.post('/api/sensors/reset');
        toast(t('resetDone'), { kind: 'ok', timeout: 1800 });
        this.poller.now();
      } catch (e) { reportError(e, t('resetFailed')); }
    });
  }

  /**
   * Puts a source group in a part (`null`: where Candela puts it; `own`: on its own).
   * @param {import('../state.js').PartGroup} group @param {string | null} part
   */
  async #move(group, part) {
    try {
      await api.put('/api/sensors/parts', { group: group.key, part });
      toast(t('moved', { source: originName(group.source) }), { kind: 'ok', timeout: 1800 });
      this.poller.now();
    } catch (e) { reportError(e, t('notMoved', { source: originName(group.source) })); }
  }

  /** The "Belongs to" items of a part's source groups. @param {SensorPart | null} info @param {string} [only] One group's key. @param {boolean} [picks] Only those waiting for a choice. */
  #belongs(info, only, picks = false) {
    const parts = sensors.value?.parts ?? [];
    if (!info || !onThisPc()) return [];
    const groups = info.groups.filter((g) => (!only || g.key === only) && (!picks || g.pick));
    return groups.flatMap((g) => belongsToItems(g, parts, (p) => this.#move(g, p), groups.length > 1));
  }

  /**
   * A part's menu: a graphics card's place, Rename… and First (this PC only for
   * those two), then "Belongs to".
   * @param {SensorPart | null} info
   */
  #menuItems(info) {
    if (!info) return [];
    const parts = sensors.value?.parts ?? [];
    const own = cardItems(info, parts, { rename: () => this.#rename(info), first: () => this.#first(info.key) });
    const here = onThisPc();
    return [...own.filter((x) => here || 'group' in x), ...this.#belongs(info)];
  }

  /** Names a graphics card (empty: Candela's name). @param {SensorPart} info */
  async #rename(info) {
    const auto = info.auto_name || info.name;
    const name = await promptDialog({
      title: t('renameTitle', { name: titleText(partTitle(info, sensors.value?.parts ?? [])) }), label: t('name'),
      value: info.auto_name ? info.name : '', help: t('renameHelp', { auto }), validate: undefined,
    });
    if (name === null) return;
    try {
      await api.put('/api/sensors/cards', { card: info.key, name: name || null });
      toast(t('renamed'), { kind: 'ok', timeout: 1800 });
      this.poller.now();
    } catch (e) { reportError(e, t('notRenamed')); }
  }

  /** Puts a graphics card first, the others after it as they are. @param {string} key */
  async #first(key) {
    const rest = graphicsCards(sensors.value?.parts ?? []).map((p) => p.key).filter((k) => k !== key);
    try {
      await api.put('/api/sensors/cards', { order: [key, ...rest] });
      this.poller.now();
    } catch (e) { reportError(e, t('notOrdered')); }
  }

  /**
   * Takes an answer once: each reading's value into its trend.
   * @param {import('../state.js').Sensors} data
   */
  #take(data) {
    if (data.at === this.took) return;
    this.took = data.at;
    this.#order(data.readings);
    /** @type {Map<string, { sum: number, n: number }>} */
    const sums = new Map();
    for (const r of data.readings) {
      if (typeof r.value !== 'number') continue;
      let tr = this.trends.get(r.id);
      if (!tr) this.trends.set(r.id, (tr = new Trend(HISTORY, TREND_FLOOR[r.unit ?? ''] ?? 0)));
      tr.push(r.value);
      const set = this.sorted.setOf.get(r.id);
      if (set) {
        const a = sums.get(set) ?? { sum: 0, n: 0 };
        a.sum += r.value;
        a.n++;
        sums.set(set, a);
      }
    }
    for (const [key, a] of sums) {
      let tr = this.trends.get(key);
      if (!tr) {
        const unit = data.readings.find((r) => this.sorted.setOf.get(r.id) === key)?.unit ?? '';
        this.trends.set(key, (tr = new Trend(HISTORY, TREND_FLOOR[unit] ?? 0)));
      }
      tr.push(a.sum / a.n);
    }
  }

  /**
   * The last minute of the logged readings in open cards, from the history, so
   * their lines show at once: asked once for each reading.
   * @param {Reading[]} shown
   */
  #fill(shown) {
    const h = this.history;
    if (!h.names) {
      if (!h.asked) {
        h.asked = true;
        getHistoryReadings().then((a) => { h.names = loggedNames(a?.readings || []); this.requestUpdate(); }, () => { h.names = new Map(); });
      }
      return;
    }
    const names = h.names;
    const ask = shown.filter((r) => names.has(r.id) && !h.filled.has(r.id)).slice(0, MAX_ASKED);
    if (!ask.length) return;
    for (const r of ask) h.filled.add(r.id);
    const byName = new Map(ask.map((r) => [/** @type {string} */ (names.get(r.id)), r]));
    getHistory({ readings: [...byName.keys()], from: '-60s', step: 1 }).then((a) => {
      for (const hr of a?.readings || []) {
        const r = byName.get(hr.name);
        const v = hr.v ?? hr.avg;
        if (!r || !Array.isArray(v)) continue;
        const old = this.trends.get(r.id);
        const tr = new Trend(HISTORY, TREND_FLOOR[r.unit ?? ''] ?? 0);
        // The history's last minute, then what came live since (at most the newest values of it).
        const past = v.filter((x) => typeof x === 'number');
        const recent = old ? Array.from({ length: old.count }, (_x, k) => old.at(k)) : [];
        for (const x of [...past.slice(0, Math.max(0, HISTORY - recent.length)), ...recent]) tr.push(/** @type {number} */ (x));
        this.trends.set(r.id, tr);
      }
      this.requestUpdate();
    }, () => { /* no history: the lines fill as the values come */ });
  }

  /**
   * The readings in order: by part in the service's order of the parts, then by
   * kind in the order the readings come, by source group and by label within a
   * kind. Sorted again only when other readings come, or a part changes.
   * @param {Reading[]} readings
   * @returns {Reading[]}
   */
  #order(readings) {
    const partList = partsOf(readings);
    const ids = readings.map((r, i) => `${r.id}\u0000${partList[i].key}`).join('\n');
    if (ids !== this.sorted.ids) {
      const part = new Map(readings.map((r, i) => [r.id, partList[i]]));
      const partOf = (/** @type {Reading} */ r) => /** @type {ReadingPart} */ (part.get(r.id));
      const info = sensors.value?.parts ?? [];
      /** @type {Map<string, number>} */
      const pieces = new Map(info.map((p, i) => [p.key, i]));
      /** @type {Map<string, number>} */
      const kinds = new Map();
      /** @type {Map<string, number>} */
      const groups = new Map();
      for (const r of readings) {
        const p = partOf(r);
        if (!pieces.has(p.key)) pieces.set(p.key, pieces.size);
        if (!kinds.has(`${p.key}\u0000${r.kind}`)) kinds.set(`${p.key}\u0000${r.kind}`, kinds.size);
        if (!groups.has(`${p.key}\u0000${p.group}`)) groups.set(`${p.key}\u0000${p.group}`, groups.size);
      }
      const rank = (/** @type {Reading} */ r) => {
        const p = partOf(r);
        return [pieces.get(p.key) ?? 0, kinds.get(`${p.key}\u0000${r.kind}`) ?? 0, groups.get(`${p.key}\u0000${p.group}`) ?? 0];
      };
      const order = [...readings].sort((a, b) => {
        const [pa, ka, ga] = rank(a);
        const [pb, kb, gb] = rank(b);
        return (pa - pb) || (ka - kb) || (ga - gb) || collator.compare(String(a.label), String(b.label));
      });
      const { sets, setOf } = readingSets(order, partOf);
      /** @type {Map<string, Set<string>>} Each group's rows: a reading's id or its summary row's key. */
      const rows = new Map();
      /** @type {Map<string, Set<string>>} Each part's sources. */
      const sources = new Map();
      for (const r of order) {
        const p = partOf(r);
        const g = `kind:${p.key}/${r.kind}`;
        let set = rows.get(g);
        if (!set) rows.set(g, (set = new Set()));
        set.add(setOf.get(r.id) ?? r.id);
        let s = sources.get(p.key);
        if (!s) sources.set(p.key, (s = new Set()));
        s.add(p.source);
      }
      const big = new Set([...rows].filter(([, x]) => x.size > SET_MIN).map(([g]) => g));
      const multi = new Set([...sources].filter(([, s]) => s.size > 1).map(([k]) => k));
      this.sorted = { ids, order: order.map((r) => r.id), part, sets, setOf, big, head: this.#headlines(order, partOf, setOf), multi, cold: givesNoTemperature(order, partOf) };
    }
    const byId = new Map(readings.map((r) => [r.id, r]));
    return /** @type {Reading[]} */ (this.sorted.order.map((id) => byId.get(id)).filter((r) => !!r));
  }

  /**
   * Each part's headline readings when it has no key figures: one or two of
   * different kinds, in HEADLINE's order; a load that is no fan's duty, no
   * single one of many alike readings, and "used" before "available".
   * @param {Reading[]} order @param {(r: Reading) => ReadingPart} partOf @param {Map<string, string>} setOf
   */
  #headlines(order, partOf, setOf) {
    /** @type {Map<string, Reading[]>} */
    const by = new Map();
    for (const r of order) {
      const k = partOf(r).key;
      if (!by.has(k)) by.set(k, []);
      by.get(k)?.push(r);
    }
    /** @type {Map<string, string[]>} */
    const out = new Map();
    for (const [k, list] of by) {
      const ok = list.filter((r) => !setOf.has(r.id) && !(r.kind === 'load' && /fan|duty/i.test(r.label)) && !/limit|error|nak|replay|swap/i.test(r.label));
      const ids = [];
      for (const kind of HEADLINE) {
        const of = ok.filter((r) => r.kind === kind);
        const pick = of.find((r) => /total|package|tctl|used|board/i.test(r.label)) ?? of[0];
        if (pick) ids.push(pick.id);
        if (ids.length === 2) break;
      }
      out.set(k, ids);
    }
    return out;
  }

  /**
   * A reading's row; its source when its part has several.
   * @param {Reading} r
   * @returns {ValueRow}
   */
  #row(r) {
    const p = this.sorted.part.get(r.id);
    const name = sensorNameOf(r.id, r.label);
    return {
      key: r.id,
      label: name,
      title: t('signalTitle', { label: name, id: r.id }),
      source: p && this.sorted.multi.has(p.key) ? originName(p.source) : '',
      value: fmtValue(r.value, r.unit, r.kind),
      unit: r.unit,
      min: fmtValue(r.min, r.unit, r.kind),
      avg: typeof r.avg === 'number' ? fmtValue(r.avg, r.unit, r.kind) : '–',
      max: fmtValue(r.max, r.unit, r.kind),
      trend: this.trends.get(r.id) ?? null,
      pinned: this.pins.includes(r.id),
      mark: r.id === this.marked,
    };
  }

  /**
   * The summary row of alike readings: their average now, the lowest minimum,
   * the average of their averages and the highest maximum; its line is the
   * average's.
   * @param {ReadingSet} set @param {Reading[]} members @param {boolean} open
   * @returns {ValueRow}
   */
  #summary(set, members, open) {
    const { unit = '', kind = '' } = members[0] ?? {};
    let sum = 0, n = 0, lo = Infinity, hi = -Infinity, min = Infinity, max = -Infinity, avgSum = 0, avgN = 0;
    for (const m of members) {
      if (typeof m.value === 'number') { sum += m.value; n++; lo = Math.min(lo, m.value); hi = Math.max(hi, m.value); }
      if (typeof m.min === 'number') min = Math.min(min, m.min);
      if (typeof m.max === 'number') max = Math.max(max, m.max);
      if (typeof m.avg === 'number') { avgSum += m.avg; avgN++; }
    }
    const f = (/** @type {number} */ v) => (Number.isFinite(v) ? fmtValue(v, unit, kind) : '–');
    const range = n ? `${t('setRange', { lo: f(lo), hi: f(hi) })} ${unit}`.trim() : t('noValues');
    const p = members[0] ? this.sorted.part.get(members[0].id) : undefined;
    const name = sensorName(set.label);
    return {
      key: set.key,
      label: name,
      title: `${t('setTitle', { label: name, n: members.length })}\n${t('setNow', { range })}`,
      source: p && this.sorted.multi.has(p.key) ? originName(p.source) : '',
      value: n ? f(sum / n) : '–',
      unit,
      min: f(min),
      avg: avgN ? f(avgSum / avgN) : '–',
      max: f(max),
      trend: this.trends.get(set.key) ?? null,
      set: { open, count: members.length },
    };
  }

  /** Whether a reading matches the filter and the chips. @param {Reading} r @param {string} q */
  #matches(r, q) {
    if (this.kinds.size && !this.kinds.has(KINDS.includes(r.kind) ? r.kind : 'other')) return false;
    if (!q) return true;
    const p = this.sorted.part.get(r.id);
    return `${r.label} ${sensorNameOf(r.id, r.label)} ${partName(p?.name ?? '')} ${p?.name ?? r.hardware} ${p?.source ?? ''} ${r.hardware} ${r.kind} ${kindLabel(r.kind)} ${r.id}`.toLowerCase().includes(q);
  }

  /**
   * The cards, with what the filter and the chips leave of them.
   * @param {Reading[]} readings
   * @returns {PartCard[]}
   */
  #cards(readings) {
    const q = this.query.trim().toLowerCase();
    const filtering = !!q || this.kinds.size > 0;
    const info = new Map((sensors.value?.parts ?? []).map((p) => [p.key, p]));
    /** @type {PartCard[]} */
    const cards = [];
    /** @type {PartCard | null} */
    let card = null;
    /** @type {(ValueGroup & { count: number, kind: string }) | null} */
    let group = null;
    const byId = new Map(readings.map((r) => [r.id, r]));
    /** @type {Set<string>} */
    const shownSets = new Set();
    for (const r of this.#order(readings)) {
      const p = this.sorted.part.get(r.id) ?? { key: r.hardware, name: r.hardware, kind: 'other', source: '', group: '' };
      if (!card || card.part !== p.key) {
        const key = `part:${p.key}`;
        card = { key, part: p.key, name: p.name, info: info.get(p.key) ?? null, count: 0, collapsed: !filtering && !this.opened.has(key), head: this.sorted.head.get(p.key) ?? [], groups: [] };
        cards.push(card);
        group = null;
      }
      if (!group || group.kind !== r.kind) {
        const key = `kind:${p.key}/${r.kind}`;
        const closed = this.sorted.big.has(key) ? !this.opened.has(key) : this.collapsed.has(key);
        const known = KINDS.includes(r.kind);
        group = { key, kind: r.kind, heading: kindLabel(r.kind), icon: r.kind === 'fan' ? 'devices' : `s-${known ? r.kind : 'other'}`, count: 0, collapsed: !filtering && closed, rows: [] };
        card.groups.push(group);
      }
      if (!this.#matches(r, q)) continue;
      group.count++;
      card.count++;
      if (card.collapsed || group.collapsed) continue;
      // A summary row in place of many alike readings, the first time one of them comes (not while filtering).
      const setKey = filtering ? undefined : this.sorted.setOf.get(r.id);
      if (setKey) {
        if (shownSets.has(setKey)) continue;
        shownSets.add(setKey);
        const set = /** @type {ReadingSet} */ (this.sorted.sets.get(setKey));
        const members = /** @type {Reading[]} */ (set.ids.map((id) => byId.get(id)).filter((x) => !!x));
        const open = this.opened.has(setKey);
        group.rows.push(this.#summary(set, members, open));
        if (open) for (const m of members) group.rows.push({ ...this.#row(m), member: true });
        continue;
      }
      group.rows.push(this.#row(r));
    }
    for (const c of cards) c.groups = c.groups.filter((g) => g.count);
    return cards.filter((c) => c.count);
  }

  /** The sources that don't work, and a WireView that gives nothing: notes above the cards. @param {import('../state.js').SensorSource[]} sources */
  #problems(sources) {
    const wireview = sources.find((s) => /wireview/i.test(s.name) && s.ok && !num(s.readings));
    return html`${repeat(sources.filter((s) => !s.ok && s.error), (s) => s.name, (s) => html`<cd-note tone="warn" heading=${originName(s.name)} text=${missingText(s.error || '')}></cd-note>`)}
      ${wireview ? html`<cd-note heading=${t('wireview')} text=${t('wireviewText')}></cd-note>` : nothing}`;
  }

  /** The foot: how many readings from how many parts, and each source's share. @param {Reading[]} readings @param {import('../state.js').SensorSource[]} sources */
  #foot(readings, sources) {
    const parts = new Set(readings.map((r) => this.sorted.part.get(r.id)?.key ?? r.hardware)).size;
    const list = sources.map((s, i) => html`${i ? ', ' : ''}<span class=${s.ok ? (num(s.readings) ? '' : 'none') : 'bad'} title=${s.error ? missingText(s.error) : nothing}>${s.ok
      ? t('sourceCount', { name: originName(s.name), n: num(s.readings) }) : t('sourceFailed', { name: originName(s.name) })}</span>`);
    return html`<p class="mon-foot">
      <span>${t('readings', { n: readings.length })} · ${t('parts', { n: parts })}</span>
      ${sources.length ? html`<span>${t('sources')} ${list}</span>` : html`<span>${t('noSourcesRunning')}</span>`}
    </p>`;
  }

  /**
   * A folded card's headline: its part's first key figures now (a graphics
   * card's power with its margin), else its headline readings.
   * @param {PartCard} c @param {Map<string, Reading>} byId
   */
  #hint(c, byId) {
    /** @type {{ value: string, unit: string, extra: string, tone: string }[]} */
    const vals = [];
    const figures = c.info?.figures ?? [];
    for (const f of figures) {
      const r = byId.get(f.id);
      if (!r || typeof r.value !== 'number') continue;
      const power = f.role === 'power' && c.info?.power?.headline === f.id ? c.info.power : null;
      vals.push({ value: fmtValue(r.value, r.unit, r.kind), unit: r.unit || '', extra: power ? marginText(power) : '', tone: power?.too_far ? 'warn' : '' });
      if (vals.length === 2) break;
    }
    if (!figures.length) {
      for (const id of c.head) {
        const r = byId.get(id);
        if (r) vals.push({ value: fmtValue(r.value, r.unit, r.kind), unit: r.unit || '', extra: '', tone: '' });
      }
    }
    return html`<span class="mon-hvs">${vals.map((v) => html`<span class="mon-hv" data-tone=${v.tone || nothing}>${v.value}${v.unit ? html`<small>${v.unit}</small>` : nothing}${v.extra ? html`<small>${v.extra}</small>` : nothing}</span>`)}</span><span class="mon-hn">${t('readings', { n: c.count })}</span>`;
  }

  /**
   * A graphics card's power from each of its sources, the most direct first,
   * with each one's difference to it; marked while cable and connector differ
   * too far. Only for a card read by more than one.
   * @param {SensorPart | null} info
   */
  #power(info) {
    const p = info?.power;
    if (!p || !Array.isArray(p.sources) || p.sources.length < 2) return nothing;
    return html`<div class="mon-power" ?data-too-far=${p.too_far}>
      <span class="mon-power-k">${t('power')}<cd-help label=${t('power')} .text=${t('powerHelp')}></cd-help></span>
      ${p.sources.map((s, i) => html`<span class="mon-power-s" data-source=${s.source} data-tone=${s.too_far ? 'warn' : nothing}>
        <span class="mon-power-src">${s.source}</span>
        <b>${fmtValue(s.value, 'W')}</b><span class="unit">W</span>
        <span class="mon-power-m">${measuresName(s.measures)}</span>
        ${i && typeof s.delta_w === 'number' ? html`<span class="mon-power-d">${diffText(s.delta_w, s.delta_pct)}</span>` : nothing}
      </span>`)}
      ${p.too_far ? html`<span class="mon-power-warn">${t('tooFar')}</span>` : nothing}
    </div>`;
  }

  /**
   * Why a drive has no temperature, where Candela reads the drives' own (Linux has
   * them from hwmon). @param {PartCard} c
   */
  #noTemperature(c) {
    if (status.value?.platform !== 'windows' || !this.sorted.cold.has(c.part)) return nothing;
    return html`<div class="mon-power" data-role="no-temperature"><span class="mon-power-k">${t('temperature')}<cd-help label=${t('temperature')} .text=${t('noTemperatureHelp')}></cd-help></span>
      <span class="mon-power-src">${t('noTemperature')}</span></div>`;
  }

  /** A part's card. @param {PartCard} c @param {Map<string, Reading>} byId */
  #card(c, byId) {
    const title = c.info ? tightTitle(c.info, sensors.value?.parts ?? []) : { name: partName(c.name), place: '' };
    const name = title.name || t('unknownPart');
    const full = titleText({ name, place: title.place });
    const items = this.#menuItems(c.info);
    const more = items.length
      ? html`<cd-menu label=${t('partMenu', { name: full })} placement="bottom-end" .items=${items}><cd-button ghost small icon-only icon="more" label=${t('partMenu', { name: full })}></cd-button></cd-menu>`
      : nothing;
    // Waiting for the user between graphics cards: "Belongs to" in the head.
    const picks = c.info?.unplaced ? this.#belongs(c.info, undefined, true) : [];
    const menu = picks.length
      ? html`<span class="mon-pick"><cd-menu label=${t('pickOf', { name: full })} placement="bottom-end" .items=${picks}><cd-button small icon="link" label=${t('pick')}
          full-label=${t('pickOf', { name: full })}></cd-button></cd-menu><cd-help
          label=${t('pick')} .text=${t('pickHelp')}></cd-help></span>${more}`
      : more;
    // An open card of a part read by several sources takes the whole width: its names, sources and values side by side.
    const wide = !c.collapsed && this.sorted.multi.has(c.part);
    return html`<cd-card class="mon-hw" data-part=${c.part} data-kind=${c.info?.kind || nothing} ?data-wide=${wide} flush collapsible heading=${name} sub=${title.place}
      .hint=${this.#hint(c, byId)} .collapsed=${live(c.collapsed)} .actions=${menu} ${actions({ name: full, items: () => this.#menuItems(c.info) })}
      @toggle=${() => this.#openSet(c.key, !this.opened.has(c.key))}>
      ${c.collapsed ? nothing : html`${this.#power(c.info)}${this.#noTemperature(c)}<cd-value-table caption=${full} name-label=${t('sensor')} collapsible pinnable .groups=${c.groups}
        .more=${(/** @type {string} */ key) => this.#rowMore(key)}
        @group-toggle=${(/** @type {CustomEvent} */ e) => (this.sorted.big.has(e.detail.key) ? this.#openSet(e.detail.key, !e.detail.collapsed) : this.#toggle(e.detail.key))}
        @set-toggle=${(/** @type {CustomEvent} */ e) => this.#openSet(e.detail.key, e.detail.open)}
        @pin=${(/** @type {CustomEvent} */ e) => this.#pin(e.detail.key, e.detail.pinned)}></cd-value-table>`}
    </cd-card>`;
  }

  /** A row's "Belongs to": its source group's (a summary row's by its first reading). @param {string} key */
  #rowMore(key) {
    const id = key.startsWith('set:') ? this.sorted.sets.get(key)?.ids[0] : key;
    const p = id ? this.sorted.part.get(id) : undefined;
    if (!p) return [];
    const info = (sensors.value?.parts ?? []).find((x) => x.key === p.key) ?? null;
    return this.#belongs(info, p.group);
  }

  /** The calculated sensors' formulas and ids, and the signals' names for them. */
  async #loadCalc() {
    const life = this.life;
    try {
      const [d, s] = await Promise.all([loadCalculated(), loadSignals().catch(() => this.signals)]);
      if (life.aborted) return;
      this.signals = s;
      this.calc = d.sensors;
    } catch { if (!life.aborted) this.calc = []; }
  }

  /**
   * The Calculated card: the calculated sensors as readings (pinnable, with
   * their min, avg, max and line), a new one and the editor of each.
   * @param {Reading[]} readings
   */
  #calcCard(readings) {
    const here = onThisPc();
    const list = readings.filter((r) => this.#matches(r, this.query.trim().toLowerCase()));
    const byId = new Map((this.calc ?? []).map((c) => [`calc/${c.id}`, c]));
    const edit = (/** @type {string | null} */ id) => editCalculated(id, () => { this.poller.now(); this.#loadCalc(); });
    const rows = list.map((r) => {
      const c = byId.get(r.id);
      return { ...this.#row(r), title: c ? `${calcText(c, this.signals)}\n${t('signalTitle', { label: r.label, id: r.id })}` : t('signalTitle', { label: r.label, id: r.id }) };
    });
    const add = html`<cd-button small icon="plus" label=${t('newCalc')} ?disabled=${!here} @click=${() => edit(null)}></cd-button>`;
    // While the list is open and empty, its own "New calculated sensor" is the one.
    const tools = html`<cd-help label=${t('aboutCalculated')} .text=${CALC_HELP}></cd-help>${here && !(this.calcOpen && !rows.length) ? add : nothing}`;
    return html`<cd-card class="mon-calc" flush collapsible heading=${t('calculated')} .hint=${html`<span class="mon-hn">${t('readings', { n: readings.length })}</span>`}
      .collapsed=${live(!this.calcOpen)} .actions=${tools}
      @toggle=${(/** @type {Event} */ e) => {
        this.calcOpen = !(/** @type {any} */ (e.currentTarget).collapsed);
        if (this.calcOpen) this.#loadCalc();
        if (!this.calcOpen && this.calculated) location.hash = '#/monitor';
      }}>${this.calcOpen ? html`<div class="mon-calc-body">
        ${here ? nothing : html`<cd-note text=${t('calcHere')}></cd-note>`}
        ${rows.length ? html`<cd-value-table caption=${t('calculated')} name-label=${t('sensor')} pinnable
          .groups=${[{ key: 'calc', heading: '', rows }]}
          .more=${(/** @type {string} */ key) => (here && byId.has(key) ? [{ label: t('editCalc'), icon: 'edit', run: () => edit(String(byId.get(key)?.id)) }] : [])}
          @pin=${(/** @type {CustomEvent} */ e) => this.#pin(e.detail.key, e.detail.pinned)}></cd-value-table>`
          : html`<cd-empty heading=${t('noCalc')} .actions=${here ? add : nothing}></cd-empty>`}
      </div>` : nothing}</cd-card>`;
  }

  /** The kinds' chips: one for each kind there is; pressed ones filter. @param {Reading[]} readings */
  #chips(readings) {
    const have = new Set(readings.map((r) => (KINDS.includes(r.kind) ? r.kind : 'other')));
    const kinds = KINDS.filter((k) => have.has(k));
    if (kinds.length < 2) return nothing;
    return html`<div class="mon-kinds" role="group" aria-label=${t('kinds')}>${kinds.map((k) => html`<button type="button" class="mon-kind" data-kind=${k}
      aria-pressed=${this.kinds.has(k) ? 'true' : 'false'} @click=${() => this.#kind(k)}>${kindLabel(k)}</button>`)}</div>`;
  }

  willUpdate(/** @type {Map<string, unknown>} */ changed) {
    if (changed.has('reveal') && this.reveal) {
      this.revealUntil = Date.now() + REVEAL_MS;
      this.marked = '';
    }
    const data = sensors.value;
    if (data) {
      this.#take(data);
      // The open cards' lines from the history (all cards while filtering opens them).
      const all = !!this.query.trim() || this.kinds.size > 0;
      this.#fill(data.readings.filter((r) => all || this.opened.has(`part:${this.sorted.part.get(r.id)?.key}`)));
    }
    if (changed.has('calculated') && this.calculated && !this.calcOpen) {
      this.calcOpen = true;
      this.#loadCalc();
    }
  }

  updated(/** @type {Map<string, unknown>} */ changed) {
    if (changed.has('calculated') && this.calculated) {
      requestAnimationFrame(() => this.querySelector('.mon-calc')?.scrollIntoView({ block: 'start', behavior: 'smooth' }));
    }
    this.#revealing();
  }

  render() {
    const data = sensors.value;
    const error = sensorsError.value;
    const heading = (/** @type {unknown} */ tools) => html`<div class="mon-all-head"><h2>${t('allReadings')}</h2>${tools}</div>`;
    if (!data) {
      return heading(error ? html`<cd-note tone="bad" heading=${t('loadFailed')} text=${error}></cd-note>` : html`<cd-toolbar text=${t('loading')}></cd-toolbar>`);
    }
    const { sources } = data;
    const readings = data.readings.filter((r) => !isCalc(r));
    const calc = this.#calcCard(data.readings.filter(isCalc));
    const tools = html`<cd-toolbar class="mon-all-tools">
      <cd-field type="search" hide-label label=${t('filter')} placeholder=${t('filterShort')} .value=${this.query}
        @input=${(/** @type {Event} */ e) => { this.query = String(/** @type {import('../kit/field.js').CdField} */ (e.currentTarget).value ?? ''); }}></cd-field>
      <cd-button icon="reset" label=${t('reset')} @click=${(/** @type {Event} */ e) => this.#reset(/** @type {any} */ (e.currentTarget))}></cd-button>
    </cd-toolbar>`;
    if (!readings.length) {
      return html`${heading(tools)}${this.#problems(sources)}<cd-empty heading=${t('noSensors')}
        text=${sources.length ? t('noSensorsFound') : t('noSources')}
        .actions=${html`<cd-button href="#/settings/pc/sensor-sources" label=${t('openSettings')}></cd-button>`}></cd-empty>${calc}${this.#foot(readings, sources)}`;
    }
    const cards = this.#cards(readings);
    const byId = new Map(readings.map((r) => [r.id, r]));
    return html`${heading(tools)}${this.#chips(readings)}${this.#problems(sources)}
      ${cards.length ? html`<cd-grid class="mon-all" pack min="480px">${repeat(cards, (c) => c.key, (c) => this.#card(c, byId))}${calc}</cd-grid>`
        : html`<cd-empty heading=${t('nothingMatches')} text=${t('nothingMatchesText')}
          .actions=${html`<cd-button label=${t('clearFilter')} @click=${() => { this.query = ''; this.kinds = new Set(); }}></cd-button>`}></cd-empty>${calc}`}
      ${this.#foot(readings, sources)}`;
  }
}
customElements.define('cd-sensor-readings', SensorReadings);

PAGES.monitor = litPage('cd-sensors-page', { title: 'Monitor', key: () => 'monitor' });
