// @ts-check
// Monitor's overview (`#/monitor`, on top): a panel for each main part of the
// PC (processor, each graphics card, cooling, fans, memory, power, drives, network) with
// no setup, each with its key figures large and one graph over the time span
// chosen; the user's pinned readings follow as tiles of the same size. The
// parts and their key figures are the service's (docs/develop/api/sensors.md, Parts): a
// graphics card's power is its most direct measurement, with the margin to the
// next source ("369.8 W ±3"). The graphs start from the history the service
// keeps (docs/develop/api/sensor-history.md, Sensor history) and go on with the live values; their
// cursors move together, so a temperature can be read against a fan speed at
// the same moment. From an hour up they show what happened as marks, and zoomed
// in they ask for finer steps (lib/history-range.js). Other readings can go on
// a card's graph beside its own (lib/chart-readings.js); the page keeps which.
// A panel can be hidden; the page keeps that too. With two or
// more graphics cards each panel says where its card sits ("RTX 3090 ·
// PCIEX16_1"), in the order the user chose; "as one" (#/monitor/cards,
// Graphics cards) makes them one panel: the hottest temperature and the total
// power, each card's figures beneath. Sources that wait for "Belongs to" (a
// WireView with two cards) get no panel of their own. Power: what the PC
// draws as far as Candela can tell (sensor-parts.js, powerDraw): a power
// supply's output when one reports it (its panel then, under that name, with
// its other figures), else the processor's and the graphics cards' power
// added up; a WireView on its own keeps a panel under its own name.
//
// Its live values: the readings the page follows, the friendly signals for an
// AIO's coolant and pump (`GET /api/quick`, once a second) and the fan
// channels' speeds (`store.fanLive`, from the live connection).

import { api, reportError, store, toast } from '../core.js';
import { CdElement } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { actions, copyName, copyValue } from '../kit/menu.js';
import '../kit/graph.js';
import '../kit/popover.js';
import { noteSignalUse } from '../kit/reading-picker.js';
import '../kit/button.js';
import '../kit/card.js';
import '../kit/display.js';
import '../kit/layout.js';
import { fmtValue, unitText } from '../lib/format.js';
import { MAX_ADDED, PLACES, addedTo, keptName, liveOrNone, readingChoices, readingNames, scalesOf } from '../lib/chart-readings.js';
import { bandOf, combineReadings, getHistory, getHistoryReadings, getHistorySettings, MAX_ASKED, putHistorySettings, stepTimes } from '../lib/history.js';
import { HistoryRange } from '../lib/history-range.js';
import { formatList, messages } from '../lib/i18n.js';
import { channelName, originName, partName, readingName, sensorNameOf } from '../lib/reading-names.js';
import {
  isWireView, kindName, loggedNames, marginText, PANEL_KINDS, partsOf, powerDraw, powerLine, roleName, tightTitle, titleText,
} from '../lib/sensor-parts.js';
import { slowestFirst } from '../lib/fans.js';
import { Series } from '../lib/series.js';
import { isObj } from '../lib/util.js';
import { loadFans } from '../data.js';
import { onThisPc } from '../shell.js';
import { poll } from '../ui.js';
import { eventsTitle } from './sensors-events.js';
import { followSensors, sensors, status } from '../state.js';

/** @typedef {import('../state.js').Reading} Reading */
/** @typedef {import('../state.js').SensorPart} SensorPart */

const t = messages('monitor.overview', {
  hide: 'Hide {name}',
  hideIt: 'Hide this panel',
  unpin: 'Unpin',
  unpinIt: 'Unpin {name}',
  now: 'Now',
  min: 'Min',
  max: 'Max',
  pump: 'Pump',
  // One of several pumps: "Pump · Port 2".
  pumpOf: 'Pump · {name}',
  coolant: 'Coolant',
  radiator: 'Radiator fans',
  fastest: 'Fastest',
  average: 'Average',
  turning: 'Turning',
  turningOf: '{n} of {of}',
  fastestFan: 'Fastest fan',
  fansOn: { one: '{n} fan on {channels} channels', other: '{n} fans on {channels} channels' },
  sinceReset: 'Since Candela started or the last reset',
  // Other readings on a card's graph.
  add: 'Add a reading to this graph',
  addTo: 'Add a reading to this graph: {name}',
  addTitle: 'Add a reading',
  addUnits: 'In {units}',
  addFull: 'This graph has {n} readings, the most there can be',
  // A reading's graph when the history doesn't keep it.
  sinceOpened: 'Since this page opened',
  sinceOpenedOf: '{names}: since this page opened',
  logIt: 'Log it',
  logged: 'Logged from now on',
  notLogged: 'Couldn’t log this reading',
  noHistory: 'The history isn’t being kept.',
  // The alerts' state in the page's header.
  alerts: 'Alerts',
  alertsOn: { one: '{n} alert on', other: '{n} alerts on' },
  alertsLook: { one: '{n} alert needs a look', other: '{n} alerts need a look' },
  countdown: 'Shutdown counting down',
  // The graphics cards as one panel.
  cards: 'Graphics cards',
  hottest: 'Hottest',
  totalPower: 'Total power',
  cardCount: { one: '{n} card', other: '{n} cards' },
  // The drives together.
  drives: 'Drives',
  driveCount: { one: '{n} drive', other: '{n} drives' },
  temperature: 'Temperature',
  fullest: 'Fullest volume',
  read: 'Read',
  write: 'Write',
  // The network adapters together.
  network: 'Network',
  adapterCount: { one: '{n} adapter', other: '{n} adapters' },
  download: 'Download',
  upload: 'Upload',
  // Power: what the PC draws, and what that counts.
  power: 'Power',
  total: 'Total',
  countedCards: { one: 'Graphics card', other: 'Graphics cards' },
  countedBoth: { one: 'Processor + graphics card', other: 'Processor + graphics cards' },
  aboutPsu: 'The power supply’s output: what the PC’s parts draw from it. The power supply’s own losses come on top at the wall.',
  aboutParts: 'The power the processor and the graphics cards report, added up; each card once. The motherboard, memory, drives, fans and the power supply’s losses aren’t counted: the PC draws more at the wall.',
});

const MINUTE = 60_000, HOUR = 60 * MINUTE, DAY = 24 * HOUR;
/** The time spans of the graphs, in ms. */
export const SPANS = Object.freeze([MINUTE, 10 * MINUTE, HOUR, DAY, 7 * DAY, 30 * DAY]);
/** Up to this span a graph shows each second, from the history and then live. */
export const SHORT = 10 * MINUTE;

/** The most friendly signals one question asks for (the service takes no more). */
const MAX_QUICK = 32;
/** The friendly signals asked for each second: an AIO's, for Cooling without a cooling part, the drives' and the network's (docs/develop/api/signals.md, Signals). */
const QUICK = ['coolant', 'aio.pump_rpm', 'aio.fan_rpm', 'disk.temp', 'disk.read', 'disk.write', 'disk.used', 'net.down', 'net.up'];


/** The panels' order by kind. */
const ORDER = ['processor', 'graphics_card', 'cooling', 'fans', 'memory', 'power', 'storage', 'network', 'events'];

/**
 * A figure of a panel: its name, its value now and its unit; `extra` after the
 * unit (a power's margin, "±3"), `tone` a state that needs a look.
 * @typedef {{ key: string, label: string, value: number | null, unit: string, kind?: string, text?: string, extra?: string, tone?: string, title?: string }} Figure
 */

/** @typedef {import('../kit/graph.js').GraphSeries} GraphSeries */

/**
 * A line a graph draws: its values each second (from the history's last ten
 * minutes, then live), its longer stretch from the history with each step's
 * lowest and highest (`has`: it has values; `band`: and those), the finer steps
 * of a zoom, and the history names it is made of (several: their highest each
 * step, or their sum). `version` changes when a graph must take its series anew.
 * @typedef {{
 *   key: string, names: string[], combine: 'max' | 'sum', live: Series, version: number,
 *   long: { data: Series, low: Series, high: Series, has: boolean, band: boolean }, detail: GraphSeries['detail'],
 * }} Line
 */

/**
 * What a panel's graph follows: its history names (several: their highest each
 * step, or their sum with `combine: 'sum'`) and its value now; `short` is what
 * it is called beside other readings, where the card says whose it is.
 * @typedef {{ key: string, names: string[], combine?: 'max' | 'sum', label: string, short?: string, unit: string, kind: string, value: () => number | null }} LineSpec
 */

/** One reading of a card's graph: its line, what it is called and its place (lib/chart-readings.js, PLACES). @typedef {{ line: Line, name: string, label: string, unit: string, kind: string, place: number }} Drawn */

/**
 * A panel as it shows now: `kind` its part's kind (or `fans`), `key` what the
 * page keeps it hidden by (a part's key, `cooling`, `fans`, `storage`, `network`, `events` or `cards`); `rows`
 * the graphics cards' own figures in the panel of them all; `place` where a
 * graphics card sits, after `hint` in a quieter style (two or more cards);
 * `help` behind a "?" beside the title.
 * @typedef {{ key: string, kind: string, heading: string, hint: string, place?: string, help?: string, figures: Figure[], line: LineSpec | null,
 *   rows?: { key: string, name: string, place: string, figures: Figure[] }[] }} Panel
 */

/** The kind of a value from its unit, for its digits and its graph's scale. @param {string} unit */
const kindOf = (unit) => ({ '°C': 'temperature', '%': 'load', W: 'power', MHz: 'clock', RPM: 'fan', GB: 'data', V: 'voltage', A: 'current', 'MB/s': 'throughput', 'Mbit/s': 'throughput' })[unit] || 'other';

/** The lowest of a graph's scale by kind: a calm line, not every tenth of a degree. @param {string} kind */
const floorOf = (kind) => (kind === 'temperature' ? 20 : kind === 'voltage' || kind === 'other' ? NaN : 0);

const num = (/** @type {unknown} */ v) => (typeof v === 'number' && Number.isFinite(v) ? v : null);

/** A reading's value now, from the readings the page follows. @param {string} id */
const valueOf = (id) => num(sensors.value?.readings.find((r) => r.id === id)?.value);

/**
 * The panels of the parts the service found, in ORDER: each part of a kind the
 * overview shows with its key figures that have a value (at most three, the
 * first one's graph).
 * @param {SensorPart[]} parts @param {Map<string, Reading>} byId
 * @returns {Panel[]}
 */
function partPanels(parts, byId) {
  /** @type {Panel[]} */
  const out = [];
  for (const p of parts) {
    if (!(/** @type {readonly string[]} */ (PANEL_KINDS)).includes(p.kind) || p.integrated || p.unplaced) continue;
    /** @type {Figure[]} */
    const figures = [];
    /** @type {string[]} */
    const ids = [];
    for (const f of Array.isArray(p.figures) ? p.figures : []) {
      const r = byId.get(f.id);
      const value = num(r?.value);
      if (!r || value === null) continue;
      /** @type {Figure} */
      const fig = { key: f.history, label: roleName(f.role), value, unit: r.unit || '', kind: r.kind };
      if (f.role === 'power' && p.power && p.power.headline === f.id) {
        fig.extra = marginText(p.power);
        fig.tone = p.power.too_far ? 'warn' : '';
        fig.title = powerLine(p.power);
      }
      figures.push(fig);
      ids.push(f.id);
    }
    if (!figures.length) continue;
    const lead = figures[0];
    const id = ids[0];
    const own = tightTitle(p, parts);
    const title = titleText(own);
    // A WireView on its own: under its own name, not as a power supply.
    const wireView = isWireView(p);
    out.push({
      key: p.key, kind: p.kind, heading: wireView ? p.name : kindName(p.kind), hint: wireView || own.name === kindName(p.kind) ? '' : own.name, place: own.place, figures: figures.slice(0, 3),
      line: { key: `${p.key}|${lead.key}`, names: [lead.key], label: `${lead.label} (${title})`, short: lead.label, unit: lead.unit, kind: kindOf(lead.unit), value: () => valueOf(id) },
    });
  }
  return out;
}

/**
 * The graphics cards' panels as one: the hottest temperature and the total
 * power on top, each card's figures beneath, the hottest's graph (the highest
 * of the cards' temperatures each step). Fewer than two: as they are.
 * @param {Panel[]} panels @param {SensorPart[]} parts @param {Map<string, Reading>} byId
 * @returns {Panel[]}
 */
export function asOne(panels, parts, byId) {
  const cards = panels.filter((p) => p.kind === 'graphics_card');
  if (cards.length < 2) return panels;
  const byKey = new Map(parts.map((p) => [p.key, p]));
  const temps = [];
  let hottest = null;
  let power = null;
  for (const c of cards) {
    const part = byKey.get(c.key);
    for (const f of part?.figures ?? []) {
      const v = num(byId.get(f.id)?.value);
      if (f.role === 'temperature') {
        temps.push({ name: f.history, id: f.id });
        if (v !== null && (hottest === null || v > hottest)) hottest = v;
      }
      if (f.role === 'power' && v !== null) power = (power ?? 0) + v;
    }
  }
  /** @type {Figure[]} */
  const figures = [];
  if (hottest !== null) figures.push({ key: 'cards.hottest', label: t('hottest'), value: hottest, unit: '°C', kind: 'temperature' });
  if (power !== null) figures.push({ key: 'cards.power', label: t('totalPower'), value: power, unit: 'W', kind: 'power' });
  const rows = cards.map((c) => {
    const { name, place } = tightTitle(byKey.get(c.key), parts);
    return { key: c.key, name, place, figures: c.figures };
  });
  /** @type {Panel} */
  const one = {
    key: 'cards', kind: 'graphics_card', heading: t('cards'), hint: t('cardCount', { n: cards.length }), figures, rows,
    line: temps.length ? {
      key: `cards|${temps.map((x) => x.name).join(',')}`, names: temps.map((x) => x.name), label: t('hottest'), unit: '°C', kind: 'temperature',
      value: () => {
        let m = null;
        for (const x of temps) { const v = valueOf(x.id); if (v !== null && (m === null || v > m)) m = v; }
        return m;
      },
    } : null,
  };
  const at = panels.indexOf(cards[0]);
  return [...panels.slice(0, at).filter((p) => p.kind !== 'graphics_card'), one, ...panels.slice(at).filter((p) => p.kind !== 'graphics_card')];
}

/**
 * The Power panel: what the PC draws (sensor-parts.js, powerDraw), its total,
 * the graphics cards' and the processor's power (a power supply's other
 * figures after them while there is room), the total's graph (the sum of its
 * readings each step); null when nothing reports power.
 * @param {SensorPart[]} parts @param {Map<string, Reading>} byId
 * @returns {Panel | null}
 */
export function powerPanel(parts, byId) {
  const draw = powerDraw(parts, byId);
  if (!draw) return null;
  /** @param {import('../lib/sensor-parts.js').PowerTerm[]} list */
  const sum = (list) => list.reduce((/** @type {number | null} */ a, x) => (x.value === null ? a : (a ?? 0) + x.value), null);
  const w = (/** @type {string} */ key, /** @type {string} */ label, /** @type {number | null} */ value) => (value === null ? null : { key, label, value, unit: 'W', kind: 'power' });
  // What is counted now: the cards and the processor with a value.
  const n = draw.cards.filter((x) => x.value !== null).length;
  const cpu = draw.cpu.some((x) => x.value !== null);
  const figures = /** @type {Figure[]} */ ([
    w('power.total', t('total'), draw.total),
    // Counted from the parts, one kind alone is the total: not said twice.
    n && (draw.by === 'psu' || cpu) ? w('power.cards', t('countedCards', { n }), sum(draw.cards)) : null,
    draw.by === 'psu' || n ? w('power.cpu', kindName('processor'), sum(draw.cpu)) : null,
    ...draw.others.map((o) => {
      const r = byId.get(o.id);
      return { key: o.history, label: roleName(o.role), value: o.value, unit: r?.unit || '', kind: r?.kind };
    }),
  ].filter((f) => !!f)).slice(0, 3);
  const hint = draw.by === 'psu' ? draw.psus.map((p) => p.name).join(' + ')
    : n && cpu ? t('countedBoth', { n }) : n ? t('countedCards', { n }) : kindName('processor');
  const terms = draw.by === 'psu' ? draw.psu : [...draw.cards, ...draw.cpu];
  return {
    key: 'power', kind: 'power', heading: t('power'), hint, help: draw.by === 'psu' ? t('aboutPsu') : t('aboutParts'), figures,
    line: {
      key: `power|${terms.map((x) => x.history).join(',')}`, names: terms.map((x) => x.history), combine: 'sum', label: t('total'), unit: 'W', kind: 'power',
      value: () => {
        let total = null;
        for (const x of terms) { const v = valueOf(x.id); if (v !== null) total = (total ?? 0) + v; }
        return total;
      },
    },
  };
}

/** A pinned reading's card among the `charts`. @param {string} id */
export const pinCard = (id) => `pin:${id}`;

/**
 * The overview. Properties: `pins` (the pinned readings' ids), `span` (ms),
 * `hiddenPanels` (the panels' keys hidden) and `charts` (the readings added to a
 * card's graph, by its key or pinCard()). Events: `unpin` ({ key }), `hide`
 * ({ key }), `add` and `remove` ({ key, name }: a reading of a card's graph) and
 * `panels` (detail: `{ key, label }` of the panels there are, for the page's
 * chooser).
 */
export class MonOverview extends CdElement {
  static boxless = true;
  static properties = {
    pins: { attribute: false },
    span: { type: Number },
    hiddenPanels: { attribute: false },
    charts: { attribute: false },
    logged: { state: true },
    names: { state: true },
    signals: { state: true },
  };

  /** The friendly signals now. @type {Map<string, { value: number | null, unit: string }>} */
  #quick = new Map();
  /** @type {Map<string, Line>} */
  #lines = new Map();
  /** Lines whose last ten minutes are being asked for. @type {Set<string>} */
  #asking = new Set();
  /** The longer stretch, for every line. */
  #range = new HistoryRange({ changed: () => this.#took() });
  /** Each card's series, made anew only when one of its lines or names changed. @type {Map<string, { key: string, series: GraphSeries[] }>} */
  #series = new Map();
  /** What the history keeps and could keep, by name. @type {Map<string, import('../lib/chart-readings.js').CatalogueEntry>} */
  #catalogue = new Map();
  /** When the values came last (a page that was hidden has missed some). */
  #ticked = 0;
  /** Steps went without a value as the service didn't answer: the history fills them once it does. */
  #gap = false;
  /** The panels as they showed last (their lines' values are read each second). @type {Panel[]} */
  #panels = [];
  /** The panels' keys sent last with `panels`. */
  #told = '';
  #readingLogged = false;
  /** The added readings' names were asked for. */
  #naming = false;

  constructor() {
    super();
    /** @type {string[]} */
    this.pins = [];
    this.span = SHORT;
    /** @type {Set<string>} */
    this.hiddenPanels = new Set();
    /** The readings added to the cards' graphs. @type {Record<string, unknown>} */
    this.charts = {};
    /** The history name that keeps each logged reading (null: not known yet). @type {Map<string, string> | null} */
    this.logged = null;
    /** The readings' names with their device, once a graph has several (null: not asked yet). @type {Map<string, string> | null} */
    this.names = null;
    /** The readings there are, for the chooser. @type {any} */
    this.signals = null;
  }

  connectedCallback() {
    super.connectedCallback();
    const life = this.life;
    followSensors(life);
    loadFans().then(() => this.requestUpdate(), () => {});
    poll(() => this.#tick(), 1000, life);
    life.addEventListener('abort', () => this.#range.stop(), { once: true });
  }

  /** The friendly signals now, then a value for each line. */
  async #tick() {
    try {
      const more = [...this.#lines.values()].flatMap((l) => (l.key.startsWith('add:') && !l.key.includes(':', 4) ? [l.key.slice(4)] : []));
      const names = [...new Set([...QUICK, ...more])].slice(0, MAX_QUICK);
      const d = await api.get(`/api/quick?sensors=${names.map(encodeURIComponent).join(',')}`);
      for (const s of Array.isArray(d?.sensors) ? d.sensors : []) {
        if (isObj(s) && typeof s.name === 'string') this.#quick.set(s.name, { value: num(s.value), unit: String(s.unit ?? '') });
      }
    } catch { /* the parts' figures still come */ }
    if (this.life.aborted) return;
    const now = Date.now();
    // The last answers are old (the service stopped): no value, not the last one again.
    const answered = sensors.value?.at ?? 0;
    const fresh = liveOrNone(1, answered, performance.now()) !== null;
    const values = new Map();
    for (const p of this.#panels) if (p.line) values.set(p.line.key, p.line.value());
    for (const id of this.pins) values.set(`pin:${id}`, valueOf(id));
    // Hidden, the page asked for nothing; or the service didn't answer for a while: the history has what it missed.
    if (this.#lines.size && ((this.#ticked && now - this.#ticked > 5000) || (fresh && this.#gap))) this.#askShort([...this.#lines.values()]);
    this.#ticked = now;
    // Before the first answer there is no gap: the history is asked for anyway.
    this.#gap = !fresh && answered > 0;
    for (const [key, line] of this.#lines) {
      const value = (key.startsWith('add:') ? this.#valueNow(key.slice(4)) : values.get(key)) ?? null;
      line.live.push(fresh ? value : null, now);
    }
    this.#range.follow();
    this.requestUpdate();
  }

  /** A reading's value now, by its history name. @param {string} name @returns {number | null} */
  #valueNow(name) {
    if (name.startsWith('sensor:')) return valueOf(name.slice(7));
    if (name.startsWith('fan:')) return this.#fans().find((f) => f.name === name)?.rpm ?? null;
    return this.#quick.get(name)?.value ?? null;
  }

  /** The fan channels with their speed now. @returns {import('../lib/chart-readings.js').Fan[]} */
  #fans() {
    return (store.fans?.channels || []).filter((/** @type {any} */ c) => isObj(c) && c.device && c.channel).map((/** @type {any} */ c) => ({
      name: `fan:${c.device}/${c.channel}`, title: channelName(c), device: c.device_name || c.device,
      rpm: num(store.fanLive.get(`${c.device}/${c.channel}`)?.rpm ?? c.rpm),
    }));
  }

  /** A friendly signal as a figure, or null without a value. @param {string} name @param {string} label */
  #fig(name, label) {
    const q = this.#quick.get(name);
    return q && q.value !== null ? { key: name, label, value: q.value, unit: q.unit, kind: kindOf(q.unit) } : null;
  }

  /**
   * Adds a panel of what all parts of a kind do together, from the friendly
   * signals: the first three there are, the first one's graph.
   * @param {Panel[]} out @param {string} kind @param {string} heading @param {string | undefined} hint @param {(Figure | null)[]} all
   */
  #together(out, kind, heading, hint, all) {
    const figures = /** @type {Figure[]} */ (all.filter((f) => !!f)).slice(0, 3);
    const lead = figures[0];
    if (!lead) return;
    const { key, label, unit } = lead;
    out.push({
      key: kind, kind, heading, hint: hint || '', figures,
      line: { key, names: [key], label, unit, kind: kindOf(unit), value: () => this.#quick.get(key)?.value ?? null },
    });
  }

  /**
   * The panels this PC has: its parts', then Cooling from an AIO's signals or
   * the pump channel when no part is a cooler, and Fans from the fan channels.
   * @returns {Panel[]}
   */
  #findPanels() {
    const data = sensors.value;
    const readings = data?.readings || [];
    const byId = new Map(readings.map((r) => [r.id, r]));
    const parts = data?.parts || [];
    const power = powerPanel(parts, byId);
    // The Power panel takes a power supply's place (and its figures); a WireView on its own keeps its panel.
    const supplies = new Set(parts.filter((p) => p.kind === 'power' && !isWireView(p)).map((p) => p.key));
    const own = partPanels(parts, byId).filter((p) => !power || !supplies.has(p.key));
    const out = data?.cards?.as_one ? asOne(own, parts, byId) : own;
    // First of its kind: before a WireView's panel.
    if (power) out.unshift(power);
    const take = (/** @type {(Figure | null | undefined)[]} */ list) => /** @type {Figure[]} */ (list.filter((x) => !!x)).slice(0, 3);

    // The fan channels (not a graphics card's own), with their speed now.
    const channels = (store.fans?.channels || []).filter((/** @type {any} */ c) => isObj(c) && c.device && c.channel);
    const rpmOf = (/** @type {any} */ c) => num(store.fanLive.get(`${c.device}/${c.channel}`)?.rpm ?? c.rpm);
    const dutyOf = (/** @type {any} */ c) => num(store.fanLive.get(`${c.device}/${c.channel}`)?.duty ?? c.duty);
    // Every pump, the slowest against its usual speed first: one that fails isn't hidden behind another.
    const pumps = slowestFirst(channels.filter((/** @type {any} */ c) => c.kind === 'pump'), rpmOf, dutyOf);
    const pump = pumps[0];

    // Cooling: the coolant, the pumps and the radiator's fans.
    if (!out.some((p) => p.kind === 'cooling')) {
      /** @param {any} c @returns {Figure} */
      const pumpOf = (c) => {
        const name = channelName(c);
        // "Pump 2" says it already; "Port 3" becomes "Pump · Port 3".
        const label = name.toLowerCase().startsWith(t('pump').toLowerCase()) ? name : t('pumpOf', { name });
        return { key: `pump:${c.device}/${c.channel}`, label, value: rpmOf(c), unit: 'RPM', kind: 'fan' };
      };
      const several = pumps.length > 1 ? pumps.map(pumpOf) : null;
      const pumpFig = several ? several[0] : this.#fig('aio.pump_rpm', t('pump')) || (pump && rpmOf(pump) !== null ? { key: 'pump', label: t('pump'), value: rpmOf(pump), unit: 'RPM', kind: 'fan' } : null);
      const coolant = this.#fig('coolant', t('coolant'));
      const figures = several ? [...(coolant ? [coolant] : []), ...several] : take([coolant, pumpFig, this.#fig('aio.fan_rpm', t('radiator'))]);
      if (coolant || pumpFig) {
        const line = coolant
          ? { key: 'coolant', names: ['coolant'], label: t('coolant'), unit: coolant.unit, kind: 'temperature', value: () => this.#quick.get('coolant')?.value ?? null }
          : pump ? { key: 'pump', names: [`fan:${pump.device}/${pump.channel}`], label: t('pump'), unit: 'RPM', kind: 'fan', value: () => rpmOf(pump) } : null;
        out.push({ key: 'cooling', kind: 'cooling', heading: kindName('cooling'), hint: pump?.device_name || '', figures, line });
      }
    }

    // Fans: the fastest, their average and how many turn.
    // Not a graphics card's own: the service marks those with `gpu`.
    const fans = channels.filter((/** @type {any} */ c) => c.kind !== 'pump' && !isObj(c.gpu));
    if (fans.length) {
      const known = fans.map((/** @type {any} */ c) => rpmOf(c)).filter((/** @type {number | null} */ v) => v !== null);
      const fast = known.length ? Math.max(...known) : null;
      const avg = known.length ? known.reduce((/** @type {number} */ a, /** @type {number} */ b) => a + b, 0) / known.length : null;
      const turning = known.filter((/** @type {number} */ v) => v > 0).length;
      const count = fans.reduce((/** @type {number} */ a, /** @type {any} */ c) => a + (Number(c.fans) || 1), 0);
      out.push({
        key: 'fans', kind: 'fans', heading: kindName('fans'), hint: t('fansOn', { n: count, channels: fans.length }),
        figures: [
          { key: 'fans.max', label: t('fastest'), value: fast, unit: 'RPM', kind: 'fan' },
          { key: 'fans.avg', label: t('average'), value: avg, unit: 'RPM', kind: 'fan' },
          { key: 'fans.on', label: t('turning'), value: null, unit: '', text: t('turningOf', { n: turning, of: fans.length }) },
        ],
        line: {
          key: 'fans.max', names: fans.map((/** @type {any} */ c) => `fan:${c.device}/${c.channel}`), label: t('fastestFan'), unit: 'RPM', kind: 'fan',
          value: () => {
            let m = null;
            for (const c of fans) { const v = rpmOf(c); if (v !== null && (m === null || v > m)) m = v; }
            return m;
          },
        },
      });
    }

    // The drives together: the hottest one, what they read and write, else the fullest volume.
    const drives = parts.filter((p) => p.kind === 'storage' && p.key !== 'volumes');
    this.#together(out, 'storage', t('drives'), drives.length > 1 ? t('driveCount', { n: drives.length }) : drives[0]?.name, [
      this.#fig('disk.temp', drives.length > 1 ? t('hottest') : t('temperature')), this.#fig('disk.read', t('read')), this.#fig('disk.write', t('write')),
      this.#fig('disk.used', t('fullest')),
    ]);
    const adapters = parts.filter((p) => p.kind === 'network');
    this.#together(out, 'network', t('network'), adapters.length > 1 ? t('adapterCount', { n: adapters.length }) : adapters[0]?.name, [
      this.#fig('net.down', t('download')), this.#fig('net.up', t('upload')),
    ]);
    // What happened, on its own: no graph has it.
    if (data) out.push({ key: 'events', kind: 'events', heading: eventsTitle(), hint: '', figures: [], line: null });
    return out.sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
  }

  /** @param {string} key @param {string[]} names @param {'max' | 'sum'} [combine] */
  #line(key, names, combine = 'max') {
    /** @type {Line} */
    const l = {
      key, names, combine, live: new Series(1200), version: 0,
      long: { data: new Series(2), low: new Series(2), high: new Series(2), has: false, band: false }, detail: null,
    };
    this.#lines.set(key, l);
    this.#fill(l);
    return l;
  }

  /** The last ten minutes of these lines, each second, put before what came live meanwhile. @param {Line[]} lines */
  #askShort(lines) {
    const names = [...new Set(lines.flatMap((l) => l.names))].filter((n) => !n.startsWith('sensor:') || this.logged?.has(n.slice(7))).slice(0, MAX_ASKED);
    if (!names.length) return;
    for (const l of lines) this.#asking.add(l.key);
    getHistory({ readings: names, from: '-10m', step: 1 }).then((a) => {
      if (!Array.isArray(a?.t)) return;
      for (const l of lines) {
        const values = combineReadings(a, l.names, l.combine);
        if (!values) continue;
        const old = l.live;
        const s = new Series(old.size);
        for (let i = 0; i < a.t.length; i++) s.add(values[i], a.t[i]);
        for (let i = 0; i < old.count; i++) if (old.time(i) > (a.latest_ms ?? 0)) s.add(old.at(i), old.time(i));
        s.version++;
        l.live = s;
        l.version++;
      }
      this.requestUpdate();
    }, () => { /* no history: the live values only */ }).finally(() => { for (const l of lines) this.#asking.delete(l.key); this.requestUpdate(); });
  }

  /** The longer stretch has something new: every line takes it. */
  #took() {
    for (const l of this.#lines.values()) this.#fill(l);
    this.requestUpdate();
  }

  /** Puts what the longer stretch has of a line into it. @param {Line} l */
  #fill(l) {
    const { answer, detail } = this.#range;
    const band = answer && bandOf(answer, l.names, l.combine);
    const has = !!band, banded = !!band?.low;
    if (answer && band) {
      const at = stepTimes(answer);
      l.long.low.replace(at, band.low ?? []);
      l.long.high.replace(at, band.high ?? []);
      l.long.data.replace(at, band.avg);
    }
    const near = detail && bandOf(detail, l.names, l.combine);
    if (has !== l.long.has || banded !== l.long.band || near || l.detail) l.version++;
    l.long.has = has;
    l.long.band = banded;
    l.detail = null;
    if (detail && near) {
      const at = stepTimes(detail);
      const of = (/** @type {(number | null)[] | null} */ values) => { const x = new Series(2); x.replace(at, values ?? []); return x; };
      l.detail = { data: of(near.avg), low: near.low && of(near.low), high: near.high && of(near.high), from: detail.from, to: detail.to };
    }
  }

  /** Follows the longer stretch for the lines there are, in about a step per pixel of a graph. */
  #follow() {
    const span = this.span > SHORT ? this.span : 0;
    const width = span && span !== this.#range.span ? Math.round(this.querySelector('cd-graph')?.clientWidth || 320) : 0;
    this.#range.show(span, [...new Set([...this.#lines.values()].flatMap((l) => l.names))], width);
  }

  #readLogged() {
    this.#readingLogged = true;
    getHistoryReadings().finally(() => { this.#readingLogged = false; }).then((a) => {
      const list = Array.isArray(a?.readings) ? a.readings : [];
      this.#catalogue = new Map(list.map((r) => [r.name, r]));
      this.logged = loggedNames(list);
    }, () => { this.logged = new Map(); });
  }

  /** The readings there are, for the chooser and the added ones' names. */
  async #readSignals() {
    try {
      this.signals = await api.get('/api/signals');
      this.names = readingNames(this.signals, this.#catalogue, this.#fans());
    } catch { this.names ??= new Map(); }
  }

  /** Logs readings from now on (this PC only). @param {string[]} names @param {import('../kit/button.js').CdButton} button */
  async #log(names, button) {
    await button.run(async () => {
      try {
        const now = await getHistorySettings();
        await putHistorySettings({ readings: [...new Set([...now.settings.readings, ...names])], excluded: now.settings.excluded.filter((x) => !names.includes(x)) });
        toast(t('logged'), { kind: 'ok', timeout: 1800 });
        this.#readLogged();
      } catch (e) { reportError(e, t('notLogged')); }
    });
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (!this.logged && !this.#readingLogged) this.#readLogged();
    this.#panels = this.#findPanels();
    const told = this.#panels.map((p) => p.key).join(',');
    if (told !== this.#told) {
      this.#told = told;
      const counts = new Map();
      for (const p of this.#panels) counts.set(p.heading, (counts.get(p.heading) ?? 0) + 1);
      const detail = this.#panels.map((p) => ({ key: p.key, label: counts.get(p.heading) > 1 && p.hint ? `${p.heading} · ${p.hint}` : p.heading }));
      queueMicrotask(() => this.dispatchEvent(new CustomEvent('panels', { detail })));
    }
    // The lines wanted now: the shown panels' and the pins' (by the history name that keeps a pin, once known).
    if (!this.logged) return;
    /** @type {Map<string, { names: string[], combine?: 'max' | 'sum' }>} */
    const want = new Map();
    for (const p of this.#panels) if (p.line && !this.hiddenPanels.has(p.key)) want.set(p.line.key, p.line);
    for (const id of this.pins) want.set(`pin:${id}`, { names: [this.logged.get(id) ?? `sensor:${id}`] });
    const cards = [...this.#panels.filter((p) => p.line && !this.hiddenPanels.has(p.key)).map((p) => p.key), ...this.pins.map(pinCard)];
    const added = new Set(cards.flatMap((key) => addedTo(this.charts[key]).filter((n) => n !== null)));
    for (const name of added) want.set(`add:${name}`, { names: [keptName(name, this.#catalogue, this.logged)] });
    if (added.size && !this.names && !this.#naming) {
      this.#naming = true;
      this.#readSignals();
    }
    for (const [key, l] of [...this.#lines]) if (want.get(key)?.names.join('\n') !== l.names.join('\n')) this.#lines.delete(key);
    const fresh = [];
    for (const [key, w] of want) if (!this.#lines.has(key)) fresh.push(this.#line(key, w.names, w.combine));
    if (fresh.length) this.#askShort(fresh);
    this.#follow();
  }

  /**
   * The readings a card's graph draws: its own, then the added ones.
   * @param {string} key  The card's. @param {Line} own @param {{ name: string, label: string, short?: string, unit: string, kind: string }} spec
   * @returns {Drawn[]}
   */
  #drawn(key, own, spec) {
    /** @type {Drawn[]} */
    const more = [];
    for (const [i, name] of addedTo(this.charts[key]).entries()) {
      const line = name === null ? null : this.#lines.get(`add:${name}`);
      if (!line || name === null) continue;
      const entry = this.#catalogue.get(name) ?? this.#range.answer?.readings.find((r) => r.name === line.names[0]);
      const unit = entry?.unit ?? '';
      more.push({ line, name, label: this.names?.get(name) ?? (entry?.label ? readingName(name, entry.label) : name), unit, kind: kindOf(unit), place: i + 1 });
    }
    return [{ line: own, name: spec.name, label: more.length ? spec.short ?? spec.label : spec.label, unit: spec.unit, kind: spec.kind, place: 0 }, ...more];
  }

  /** The graph's series of these readings: the second unit's on the right. @param {string} key @param {Drawn[]} drawn */
  #seriesOf(key, drawn) {
    const long = this.span > SHORT;
    const now = drawn.map((d) => [d.line.key, d.line.version, d.label, d.unit, d.place].join('\t')).join('\n') + long;
    const had = this.#series.get(key);
    if (had?.key === now) return had.series;
    const scales = scalesOf(drawn.map((d) => d.unit));
    const series = drawn.map(({ line, label, unit, kind, place }) => {
      const { data, low, high, has, band } = line.long;
      const right = unit !== scales[0];
      const floor = floorOf(kind);
      return /** @type {GraphSeries} */ ({
        key: line.key, label, unit, kind, ...PLACES[place], removable: place > 0,
        // Without a scale of its own it isn't drawn: its row stays, to take it off.
        ...(!scales.includes(unit) ? { data: null } : long && has ? { data, low: band ? low : null, high: band ? high : null, detail: line.detail } : { data: line.live }),
        ...(right ? { axis: 'right', range: kind === 'load' ? [0, 100] : Number.isFinite(floor) ? [floor, floor] : undefined } : {}),
      });
    });
    this.#series.set(key, { key: now, series });
    return series;
  }

  /**
   * A card's graph, what it can't show, and its button for another reading.
   * @param {string} key  The card's. @param {Line} own
   * @param {{ name: string, label: string, short?: string, unit: string, kind: string }} spec
   * @param {{ min?: number, max?: number }} [scale]
   */
  #graph(key, own, spec, { min = NaN, max = NaN } = {}) {
    const drawn = this.#drawn(key, own, spec);
    const long = this.span > SHORT;
    const { loading, answer, end } = this.#range;
    const series = this.#seriesOf(key, drawn);
    const waits = long ? loading && !answer : drawn.some((d) => this.#asking.has(d.line.key) && !d.line.live.count);
    const kept = long && drawn.some((d) => d.line.long.has);
    // Up to a minute every graph has the values since the page opened, and a panel's own up to ten.
    const unlogged = (/** @type {string} */ n) => { const e = this.#catalogue.get(n); return e ? !e.logged : n.startsWith('sensor:'); };
    // A sum has no value without each of its readings.
    const missing = this.span <= MINUTE || !this.logged ? [] : drawn.filter((d) => (d.place || long || key.startsWith('pin:')) && !(long && d.line.long.has)
      && (d.line.combine === 'sum' ? d.line.names.some(unlogged) : d.line.names.every(unlogged)));
    const graph = html`<cd-graph label=${spec.label} legend="table" stats empty rows="2" sync="monitor" span=${this.span}
      min=${Number.isFinite(min) ? min : nothing} max=${Number.isFinite(max) ? max : nothing}
      .end=${kept ? end : NaN} .since=${kept ? status.value?.history?.oldest_ms ?? NaN : NaN}
      .least=${this.span > HOUR ? 10 * MINUTE : NaN} .series=${series} ?loading=${waits}
      @view=${(/** @type {CustomEvent} */ e) => { if (long) this.#range.zoom(e.detail.view, Math.round(e.detail.width) || 320); }}
      @remove=${(/** @type {CustomEvent<{ key: string }>} */ e) => this.#remove(key, e.detail.key.slice(4), /** @type {HTMLElement} */ (e.currentTarget))}></cd-graph>`;
    const note = missing.length ? html`<p class="mon-pin-note">${missing.length === 1 && !missing[0].place ? t('sinceOpened') : t('sinceOpenedOf', { names: formatList(missing.map((d) => d.label)) })}
      ${onThisPc() ? html`<cd-button small ghost label=${t('logIt')} @click=${(/** @type {Event} */ e) => this.#log(missing.flatMap((d) => (d.place ? [d.name] : d.line.names.filter(unlogged))), /** @type {any} */ (e.currentTarget))}></cd-button>` : nothing}</p>` : nothing;
    return { graph, note, add: this.#adder(key, drawn, spec.label) };
  }

  /** The button that puts another reading on a card's graph, with the chooser. @param {string} key @param {Drawn[]} drawn @param {string} name  The graph's. */
  #adder(key, drawn, name) {
    const full = drawn.length > MAX_ADDED;
    const units = scalesOf(drawn.map((d) => d.unit));
    /** Its values are new each second while it is open, its readings every few. @type {AbortController | null} */
    const opened = this.#choosing.get(key) ?? null;
    return html`<cd-popover class="mon-add" label=${t('addTitle')} placement="bottom-end"
      @open=${() => {
        const ctl = new AbortController();
        this.#choosing.set(key, ctl);
        poll(() => this.#readSignals(), 2000, AbortSignal.any([ctl.signal, this.life]));
        this.requestUpdate();
      }}
      @close=${() => { opened?.abort(); this.#choosing.delete(key); }}
      .content=${() => html`<div class="mon-add-box">
        <h2>${t('addTitle')}${units.length > 1 ? html` <small>${t('addUnits', { units: formatList(units, 'disjunction') })}</small>` : nothing}</h2>
        <cd-reading-picker .items=${readingChoices(this.signals, this.#catalogue, this.#fans(), drawn.flatMap((d) => [d.name, ...d.line.names]), units)}
          @pick=${(/** @type {CustomEvent} */ e) => this.#add(key, e.detail.value)}></cd-reading-picker>
      </div>`}>
      <cd-button ghost small icon-only icon="plus" ?disabled=${full} label=${full ? t('addFull', { n: drawn.length }) : t('add')}
        full-label=${full ? nothing : t('addTo', { name })}></cd-button>
    </cd-popover>`;
  }

  /** The choosers that are open, by their card. @type {Map<string, AbortController>} */
  #choosing = new Map();

  /** @param {string} key @returns {import('../kit/popover.js').CdPopover | null} */
  #adderOf(key) {
    return this.querySelector(`.mon-panel[data-card="${CSS.escape(key)}"] .mon-add`);
  }

  /** @param {string} key @param {string} name */
  #add(key, name) {
    noteSignalUse(name);
    this.#adderOf(key)?.hide();
    this.dispatchEvent(new CustomEvent('add', { detail: { key, name } }));
  }

  /** Takes a reading off a card's graph; the focus goes to the next one's button, else to the graph. @param {string} key @param {string} name @param {HTMLElement} graph */
  #remove(key, name, graph) {
    this.dispatchEvent(new CustomEvent('remove', { detail: { key, name } }));
    setTimeout(() => /** @type {HTMLElement | null} */ (graph.querySelector('.kit-legend-remove') ?? graph.querySelector('.kit-graph-plot'))?.focus({ preventScroll: true }), 50);
  }

  /** The item of a card's menu for another reading. @param {string} key @returns {import('../kit/menu.js').MenuItem[]} */
  #addItem(key) {
    const full = addedTo(this.charts[key]).filter((x) => x !== null).length >= MAX_ADDED;
    return [{ label: t('add'), icon: 'plus', disabled: full, run: () => { setTimeout(() => this.#adderOf(key)?.show()); } }];
  }

  /** A figure. @param {Figure} f @param {boolean} lead */
  #figure(f, lead) {
    const text = f.text ?? fmtValue(f.value, f.unit, f.kind);
    return html`<div class="mon-fig" ?data-lead=${lead} data-tone=${f.tone || nothing} title=${f.title || nothing}>
      <span class="mon-fig-k"><span>${f.label}</span></span>
      <span class="mon-fig-v"><b>${text}</b>${f.unit && f.value !== null ? html`<span class="unit">${unitText(f.unit)}</span>` : nothing}${f.extra ? html`<span class="mon-fig-x">${f.extra}</span>` : nothing}</span>
    </div>`;
  }

  /** @param {Panel} p */
  #panel(p) {
    const l = p.line ? this.#lines.get(p.line.key) : null;
    const hide = () => this.dispatchEvent(new CustomEvent('hide', { detail: { key: p.key } }));
    const values = p.figures.map((f) => `${f.label} ${f.text ?? `${fmtValue(f.value, f.unit, f.kind)} ${unitText(f.unit)}`}${f.extra ? ` ${f.extra}` : ''}`.trim()).join(', ');
    const menu = { name: p.heading, items: () => [...(l ? this.#addItem(p.key) : []), { label: t('hideIt'), icon: 'x', run: hide }, ...(values ? [copyValue(values)] : [])] };
    // The cards as one: the hottest and the total beside the title, each card on a line, in the room the figures and the graph take elsewhere.
    const hint = p.rows ? [p.hint, ...p.figures.map((f) => `${f.text ?? fmtValue(f.value, f.unit, f.kind)} ${unitText(f.unit)}`.trim())].join(' · ') : p.hint;
    const list = p.rows ? html`<ul class="mon-cards">${p.rows.map((r) => html`<li data-card=${r.key}>
        <span class="mon-cards-n"><span class="kit-card-main">${r.name}</span>${r.place ? html`<span class="kit-card-sub">${' · '}${r.place}</span>` : nothing}</span>
        ${r.figures.map((f) => html`<span class="mon-cards-v" data-tone=${f.tone || nothing} title=${f.title || f.label}>${f.text ?? fmtValue(f.value, f.unit, f.kind)}<small>${unitText(f.unit)}</small>${f.extra
          ? html`<small>${f.extra}</small>` : nothing}</span>`)}
      </li>`)}</ul>` : nothing;
    const g = l && p.line ? this.#graph(p.key, l, { name: p.line.names.length === 1 ? p.line.names[0] : '', ...p.line }, { min: floorOf(p.line.kind), max: p.line.kind === 'load' ? 100 : NaN }) : null;
    return html`<cd-card class="mon-panel" data-panel=${p.key} data-card=${p.key} heading=${p.heading} hint=${hint} hint-sub=${p.place || nothing} .help=${p.help || ''} ${actions(menu)}
      .actions=${html`${g?.add ?? nothing}<cd-button ghost small icon-only icon="x" label=${t('hide', { name: p.heading })} @click=${hide}></cd-button>`}>
      ${p.kind === 'events' ? html`<cd-mon-events span=${this.span}></cd-mon-events>` : list === nothing
        ? html`<div class="mon-figs">${p.figures.map((f, i) => this.#figure(f, i === 0 && !!p.line))}</div>${g?.graph ?? nothing}`
        : html`<div class="mon-body">${list}${g?.graph ?? nothing}</div>`}
      ${g?.note ?? nothing}
    </cd-card>`;
  }

  /** A pinned reading's tile: now, min and max, and its graph. @param {string} id @param {Reading | undefined} r */
  #pin(id, r) {
    const l = this.#lines.get(`pin:${id}`);
    const label = r?.label ? sensorNameOf(id, r.label) : id;
    const unit = r?.unit || '';
    const kind = r?.kind || '';
    const unpin = () => this.dispatchEvent(new CustomEvent('unpin', { detail: { key: id } }));
    const menu = {
      name: label,
      items: () => [
        ...(l ? this.#addItem(pinCard(id)) : []),
        { label: t('unpin'), icon: 'pin', run: unpin },
        copyName(label),
        ...(r ? [copyValue(`${fmtValue(r.value, unit, kind)}${unit ? ` ${unit}` : ''}`)] : []),
      ],
    };
    const g = l ? this.#graph(pinCard(id), l, { name: `sensor:${id}`, label, unit, kind }) : null;
    const part = r ? partsOf([r])[0] : null;
    const hint = [partName(part?.name ?? ''), originName(part?.source ?? '')].filter(Boolean).join(' · ');
    /** @type {Figure[]} */
    const figs = [
      { key: 'now', label: t('now'), value: num(r?.value), unit, kind },
      { key: 'min', label: t('min'), value: num(r?.min), unit, kind, title: t('sinceReset') },
      { key: 'max', label: t('max'), value: num(r?.max), unit, kind, title: t('sinceReset') },
    ];
    return html`<cd-card class="mon-panel mon-pin" data-pin=${id} data-card=${pinCard(id)} heading=${label} hint=${hint} ${actions(menu)}
      .actions=${html`${g?.add ?? nothing}<cd-button ghost small icon-only icon="x" label=${t('unpinIt', { name: label })} @click=${unpin}></cd-button>`}>
      <div class="mon-figs">${figs.map((f, i) => this.#figure(f, i === 0))}</div>
      ${g?.graph ?? nothing}
      ${g?.note ?? nothing}
    </cd-card>`;
  }

  render() {
    const byId = new Map((sensors.value?.readings || []).map((r) => [r.id, r]));
    const shown = this.#panels.filter((p) => !this.hiddenPanels.has(p.key));
    const error = status.value?.history?.error;
    if (!shown.length && !this.pins.length) return nothing;
    // The events' texts are long: a row of their own after the pinned readings.
    const events = shown.find((p) => p.kind === 'events'), panels = shown.filter((p) => p !== events);
    return html`${error ? html`<cd-note tone="warn" heading=${t('noHistory')} text=${error}></cd-note>` : nothing}
      <cd-grid class="mon-overview">
        ${repeat(panels, (p) => p.key, (p) => this.#panel(p))}
        ${repeat(this.pins, (id) => id, (id) => this.#pin(id, byId.get(id)))}
        ${events ? this.#panel(events) : nothing}
      </cd-grid>`;
  }
}
customElements.define('cd-mon-overview', MonOverview);

/**
 * The alerts' state as one item for the page's header: calm while every alert
 * is fine, red while one is on (or a shutdown counts down), amber while one
 * waits or needs a fix. `open` asks the page to show the alerts.
 */
export class MonAlertsItem extends CdElement {
  static boxless = true;
  static properties = { data: { state: true } };

  constructor() {
    super();
    /** @type {any} */
    this.data = null;
  }

  connectedCallback() {
    super.connectedCallback();
    const life = this.life;
    poll(async () => {
      try { const d = await api.get('/api/alerts'); if (!life.aborted) this.data = d; } catch { /* the item stays calm */ }
    }, 3000, life);
  }

  render() {
    const rules = Array.isArray(this.data?.alerts) ? this.data.alerts.filter(isObj) : [];
    const on = rules.filter((r) => r.state === 'on').length;
    const wait = rules.filter((r) => r.state === 'waiting' || r.state === 'invalid').length;
    const countdown = this.data?.live?.countdown;
    const tone = on || countdown ? 'bad' : wait ? 'warn' : '';
    const label = countdown ? t('countdown') : on ? t('alertsOn', { n: on }) : wait ? t('alertsLook', { n: wait }) : t('alerts');
    return html`<span class="mon-alerts-item" data-tone=${tone || nothing}><cd-button ghost icon=${tone ? 'warn' : 'check'} label=${label}
      @click=${() => this.dispatchEvent(new CustomEvent('open'))}></cd-button></span>`;
  }
}
customElements.define('cd-mon-alerts-item', MonAlertsItem);
