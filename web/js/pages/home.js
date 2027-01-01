// @ts-check
// Home (`#/home`, the start page): the dashboard (docs/develop/website.md, "Home"). Status chips
// on top (only for what no card shows), then sections of cards on the overview grid: Now (the
// alerts), System, Cooling, Graphics card and Lighting, each with only what this PC has. The
// profile, the lights and the master brightness are the sidebar's Now block's, not Home's. The
// Overview is built from the hardware (home/model.js) until it is edited; other dashboards are
// tabs (`#/home/<id>`), kept by the service (`GET/PUT /api/dashboards`, home/boards.js). A card whose reading or device
// this PC lacks is left out. Edit mode is home/editor.js, loaded when
// Edit or "+ New" is pressed. Live data: home/live.js. The Lighting cards load
// after the first frame.

import { PAGES, guardUnsaved, loadEffects, reportError, store } from '../core.js';
import { litPage } from '../base/page.js';
import { CdElement, icon } from '../base/element.js';
import { html, live as liveValue, nothing, repeat } from '../base/lit.js';
import '../kit/button.js';
import '../kit/fans.js';
import '../kit/gauge.js';
import '../kit/layout.js';
import '../kit/meter.js';
import '../kit/pins.js';
import '../kit/segmented.js';
import '../kit/stat.js';
import '../kit/status-chips.js';
import '../kit/tabs.js';
import { actions as withActions } from '../kit/menu.js';
import { deviceLedCount } from '../data.js';
import { shownName } from '../lib/effect-words.js';
import { presetWords } from '../lib/fans.js';
import { fmtAge, fmtFixed } from '../lib/format.js';
import { effectiveMemMhz } from '../lib/gpu-live.js';
import { eventText } from '../lib/history.js';
import { formatNumber, messages } from '../lib/i18n.js';
import { channelName, readingName, sensorNameOf } from '../lib/reading-names.js';
import { enc } from '../lib/util.js';
import { fmtReading } from '../kit/tile.js';
import { now } from '../shell/now-state.js';
import { SPAN, HomeLive } from './home/live.js';
import { OVERVIEW, SUB, autoOverview, available, cardCols, contentHigh, overview, sectionRows, tracksFor } from './home/model.js';
import { FRIENDLY } from './home/hardware.js';
import { boards, loadBoards } from './home/boards.js';

const t = messages('home', {
  title: 'Home',
  status: 'Status',
  'chip.alerts': { one: '1 alert', other: '{n} alerts' },
  'chip.cpu': 'CPU',
  'chip.gpu': 'GPU',
  'chip.cooling': 'Cooling',
  'chip.playing': 'Playing',
  'chip.source': 'Data source not usable',
  'sec.now': 'Now',
  'sec.system': 'System',
  'sec.cooling': 'Cooling',
  'sec.gpu': 'Graphics card',
  'sec.lighting': 'Lighting',
  dashboards: 'Dashboards',
  overview: 'Overview',
  edit: 'Edit',
  'edit.loading': 'Couldn’t open the editor',
  // A card's context menu.
  'card.open': 'Open',
  'card.openBeside': 'Open in a new window',
  'card.edit': 'Edit the dashboard',
  new: 'New',
  'new.label': 'New dashboard',
  empty: 'Nothing on this dashboard has data on this PC yet.',
  'empty.none': 'This dashboard has no cards yet. Press Edit to add some.',
  'empty.missing': 'This dashboard isn’t there any more.',
  noData: 'No data',
  'noData.sub': 'This PC has no value for it now: it shows when there is one.',
  sensor: 'Sensor',
  'unsaved': 'the changes to the dashboard “{name}”',
  'sub.thisPc': 'This PC',
  'sub.leftAlone': 'Left alone',
  'sub.custom': 'Custom',
  'sub.linked': { one: '1 lighting device', other: '{n} lighting devices' },
  'sub.shown': '{shown} of {n} lighting devices',
  'sub.noEffect': 'No effect',
  'q.cooling': 'Cooling',
  'q.onlyHere': 'Only on the PC Candela runs on',
  'q.coolingFailed': 'Couldn’t change the cooling',
  'alerts.title': 'Alerts',
  'alerts.all': 'All',
  'alerts.none': 'Nothing happened in the last day.',
  'alerts.clear': 'No alerts',
  'alerts.on': 'on now',
  'cpu.temp': 'CPU temperature',
  'cpu.max': 'max {v}',
  'cpu.load': 'CPU load',
  'cpu.clock': 'effective clock {v}',
  'gpu.temp': 'GPU temperature',
  'gpu.hotspot': 'hot spot {v}',
  coolant: 'Coolant',
  'coolant.safety': 'safety at {v}',
  memory: 'Memory',
  'memory.load': '{v} in use',
  'memory.of': '{used} of {total}',
  wholePc: 'Whole PC',
  'wholePc.about': 'Whole PC, about',
  'wholePc.sub': 'CPU {cpu} · GPU {gpu} · rest {rest} W',
  'wholePc.subMeasured': 'CPU {cpu} · GPU {gpu} W',
  fans: 'Fans',
  pump: 'Pump',
  'pump.of': 'Pump · {device}',
  'pump.duty': 'rpm · {v} duty',
  'pump.rpm': 'rpm',
  gpuFans: 'GPU fans',
  'gpuFans.sub': { one: '{pct} · 1 fan', other: '{pct} · {n} fans' },
  'gpuFans.row': 'Fans',
  'gpuFans.group': 'Graphics card',
  curve: 'Cooling profile',
  'curve.end': 'every fan and pump Candela runs',
  'curve.custom': 'Each fan and pump has its own setting.',
  power: 'Board power',
  'power.limit': 'limit {limit} · {pct}',
  'power.pct': 'of its power limit',
  clock: 'Core clock',
  'clock.mem': 'memory {v}',
  'clock.memEffective': 'memory {v} effective',
  pins: '12V-2x6 · {hardware}',
  preset: 'Preset',
  'preset.end': 'saved per profile',
  'preset.open': 'Presets',
  'preset.default': 'Default',
  'preset.now': '{name} now',
  effect: 'Effect',
  'effect.layers': { one: '1 layer', other: '{n} layers' },
  'effect.edit': 'Edit',
  'effect.none': 'No effect',
  unreadable: 'The readings can’t be read: {why}',
});

/** @typedef {import('./home/model.js').Section} Section */
/** @typedef {import('./home/model.js').Card} Card */

/** The most lines of the Alerts card: what is on now first, then what happened. */
const ALERT_LINES = 4;

/** @param {unknown} v @returns {v is number} */
const isNum = (v) => typeof v === 'number' && Number.isFinite(v);
/** A reading as text, "63 °C", "–" without one. @param {number | null} v @param {string} unit */
const read = (v, unit) => (isNum(v) ? fmtReading(v, unit, { digits: unit === '°C' && Math.abs(v) >= 10 ? 0 : null }) : '–');
/** "1 day", "3 h", "2 min" ago, without "ago". @param {number} ms */
const ago = (ms) => fmtAge((Date.now() - ms) / 1000);

/** The icon of an event in the alerts card, and its tone. @param {{ kind: string, what: string }} e */
function eventLook(e) {
  if (e.kind === 'alert' && e.what !== 'cleared' && e.what !== 'ended') return { icon: 'warn', tone: 'warn' };
  if (e.kind === 'fan_safety' && e.what === 'started') return { icon: 'warn', tone: 'bad' };
  if (e.kind === 'device' && /error|disconnected|failed/.test(e.what)) return { icon: 'warn', tone: 'warn' };
  return { icon: 'check', tone: 'ok' };
}

class HomePage extends CdElement {
  static properties = {
    route: { attribute: false },
    width: { state: true },
    lighting: { state: true },
    editor: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    /** The dashboard's width, px (0 until measured). */
    this.width = 0;
    /** The Lighting cards' module has loaded. */
    this.lighting = false;
    /** How high each card is, px, by its id: the grid places the cards by it. @type {Map<string, number>} */
    this.tall = new Map();
    /** The space between cards, px (the density's). */
    this.gap = 16;
    /** @type {HomeLive | null} */
    this.data = null;
    /** Edit mode (home/editor.js), while it is on. @type {import('./home/editor.js').HomeEditor | null} */
    this.editor = null;
    /** The readings the dashboard on show asks for, as a key. */
    this.extraKey = '';
    /** Whether the dashboard on show has a GPU fans card. */
    this.gpuFansCard = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.data = new HomeLive(this.life);
    this.data.start();
    const resize = () => this.#measure();
    addEventListener('resize', resize, { signal: this.life });
    loadBoards();
    guardUnsaved((to) => (to !== 'home' && this.editor?.changed() ? t('unsaved', { name: this.editor.board.name }) : null), this.life);
  }

  /** The id of the dashboard the address asks for, else the Overview. @param {import('./home/model.js').Dashboard[]} list */
  #current(list) {
    const want = this.route[0] || OVERVIEW;
    return list.some((d) => d.id === want) ? want : OVERVIEW;
  }

  /** The dashboards: the saved ones, else the automatic Overview alone. */
  get boardList() {
    const list = boards.value.list;
    return list.length ? list : [autoOverview()];
  }

  /** The dashboard on show (outside edit mode). */
  get board() {
    const list = this.boardList;
    const id = this.#current(list);
    return list.find((d) => d.id === id) ?? list[0];
  }

  /** The hardware cards are shown for (edit mode marks the others). */
  get hardware() { return this.#hardware(); }

  /**
   * Turns edit mode on, for the dashboard on show or for a new one (`create`:
   * the "+ New" dialog first). The editor's code loads now.
   * @param {boolean} [create]
   */
  async edit(create = false) {
    if (this.editor) return;
    try {
      const { HomeEditor, newBoard } = await import('./home/editor.js');
      if (!this.isConnected) return;
      if (create) {
        const made = await newBoard(this);
        if (!made || !this.isConnected) return;
        this.editor = new HomeEditor(this, made.list, made.id, true);
      } else {
        this.editor = new HomeEditor(this, this.boardList, this.board.id, false);
      }
    } catch (e) {
      reportError(e, t('edit.loading'));
    }
  }

  /** Edit mode ends (Done or Cancel); `id`: the dashboard to show. @param {string} [id] */
  endEdit(id) {
    this.editor = null;
    // By the address, not the dashboard on show: a deleted one's address falls back to the Overview.
    if (id && id !== (this.route[0] || OVERVIEW)) location.hash = id === OVERVIEW ? '#/home' : `#/home/${id}`;
  }

  /**
   * A card's context menu, in view mode (kit/menu.js): what its head opens,
   * here or in a new window, and Edit. Edit mode keeps its own tools.
   * @param {Card} c @param {boolean} editable
   * @returns {import('../kit/menu.js').Actions}
   */
  #cardActions(c, editable) {
    return { name: () => this.cardName(c), items: (target) => {
      const link = /** @type {HTMLAnchorElement | null | undefined} */ (target?.closest('.home-card')?.querySelector('a[href^="#/"]'));
      const href = link?.getAttribute('href') ?? '';
      return [
        ...(href ? [
          { label: t('card.open'), icon: 'chev', href },
          { label: t('card.openBeside'), icon: 'external', run: () => { window.open(new URL(href, location.href).href, '_blank', 'noopener'); } },
        ] : []),
        ...(editable ? [{ label: t('card.edit'), icon: 'edit', run: () => { this.edit(); } }] : []),
      ];
    } };
  }

  /** A card's name, as its head says it ("CPU temperature"). @param {Card} c */
  cardName(c) {
    const d = /** @type {HomeLive} */ (this.data);
    const r = c.reading ?? '';
    switch (c.type) {
      case 'alerts': return t('alerts.title');
      case 'gauge': return r === 'gpu.temp' ? t('gpu.temp') : r === 'cpu.temp' ? t('cpu.temp') : this.#sensorName(r);
      case 'meter': return t('memory');
      case 'fans': return t('fans');
      case 'pump': return t('pump.of', { device: d.fanChannels().find((/** @type {any} */ f) => `${f.device}/${f.channel}` === r)?.device_name ?? r });
      case 'gpu-fans': return t('gpuFans');
      case 'curve': return t('curve');
      case 'power': return t('power');
      case 'pins': return t('pins', { hardware: d.found?.pins?.hardware || '' }).replace(/ · $/, '');
      case 'gpu-preset': return t('preset');
      case 'effect': return t('effect');
      case 'device': return (Array.isArray(store.devices) ? store.devices : []).find((x) => x.id === r)?.name || r;
      default: {
        const named = { 'cpu.load': t('cpu.load'), coolant: t('coolant'), 'gpu.clock': t('clock'), 'whole-pc': t('wholePc') }[r];
        return named ?? this.#sensorName(r);
      }
    }
  }

  /** A reading's name: the sensor's label and hardware, else what the readings say. @param {string} name */
  #sensorName(name) {
    const d = /** @type {HomeLive} */ (this.data);
    const s = d.sensors.get(name);
    if (s) return [sensorNameOf(s.name, s.label) || s.name.replace(/^sensor:/, ''), s.hardware].filter(Boolean).join(' · ');
    // (A reading’s name comes with its first value: no id shows until then.)
    return readingName(name, d.info.get(name)?.label ?? '') || (d.info.has(name) ? name.replace(/^sensor:/, '') : '') || t('sensor');
  }

  /** @type {ResizeObserver | null} Watches the cards' heights. */
  #sizes = null;
  /** @type {Set<Element>} The cards watched. */
  #watched = new Set();

  /** Watches the cards on show: a card's height places the ones after it. */
  updated() {
    this.#sizes ??= new ResizeObserver((entries) => this.#heights(entries));
    const cards = new Set(this.querySelectorAll('.home-card'));
    for (const el of this.#watched) if (!cards.has(el)) { this.#sizes.unobserve(el); this.#watched.delete(el); }
    for (const el of cards) if (!this.#watched.has(el)) { this.#sizes.observe(el); this.#watched.add(el); }
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#sizes?.disconnect();
    this.#sizes = null;
    this.#watched.clear();
  }

  /**
   * Cards got another height: places them again before they are painted. (Their
   * places don't change their heights, so this settles at once.)
   * @param {ResizeObserverEntry[]} entries
   */
  #heights(entries) {
    let changed = false;
    for (const e of entries) {
      const el = /** @type {HTMLElement} */ (e.target);
      const high = Math.ceil(e.borderBoxSize?.[0]?.blockSize ?? el.offsetHeight);
      const id = el.dataset.card ?? '';
      if (!high || !el.isConnected || this.tall.get(id) === high) continue;
      this.tall.set(id, high);
      changed = true;
    }
    if (!changed) return;
    const grid = this.querySelector('.home-grid');
    if (grid) this.gap = parseFloat(getComputedStyle(grid).columnGap) || 0;
    this.requestUpdate();
  }

  firstUpdated() {
    // A line across it with no height: the dashboard's own changes with every card's.
    const line = this.querySelector('.home-width');
    if (line) {
      const ro = new ResizeObserver(() => this.#measure());
      ro.observe(line);
      this.life.addEventListener('abort', () => ro.disconnect(), { once: true });
    }
    // The running effect's name in the language on show.
    if (!store.effects) loadEffects().then(() => this.requestUpdate(), () => {});
    // The Lighting cards: after the first frame, so the start doesn't wait for drawings.
    requestAnimationFrame(() => import('./home/lighting.js').then(() => { this.lighting = true; }, () => {}));
  }

  #measure() {
    const dash = /** @type {HTMLElement | null} */ (this.querySelector('.home-dash'));
    if (!dash) return;
    const w = Math.round(dash.clientWidth);
    if (w !== this.width) this.width = w;
  }

  /** The hardware the Overview is built from. */
  #hardware() {
    const d = /** @type {HomeLive} */ (this.data);
    const readings = new Set(d.seen);
    const fans = d.fanChannels();
    const devices = (Array.isArray(store.devices) ? store.devices : []).filter((x) => deviceLedCount(x) > 0);
    const card = d.gpuCard();
    const presets = card ? d.gpu?.presets?.[card.id] : null;
    return {
      readings,
      memory: !!d.memory() || readings.has('mem.load'),
      wholePc: !!d.wholePc(),
      fans: fans.filter((c) => c.kind !== 'pump').length,
      pumps: fans.filter((c) => c.kind === 'pump' && c.has_rpm !== false).map((c) => `${c.device}/${c.channel}`),
      gpuFans: readings.has('gpu.fans'),
      cooling: !!d.quick && d.quick.cooling !== null && d.quick.cooling !== undefined,
      pins: !!d.found?.pins && d.found.pins.currents.some((n) => isNum(d.value(n))),
      gpuPreset: Array.isArray(presets) && presets.length > 0,
      lighting: devices.map((x) => ({ id: String(x.id), kind: String(x.info?.kind || '') })),
    };
  }

  /**
   * The layout of the sections at this width: their spans and columns, and
   * where their cards sit (in columns of SUB and rows of a pixel, model.js):
   * each takes its own height and the space under it.
   * @param {Section[]} sections @param {boolean} [grow]
   */
  #layout(sections, grow = true) {
    const tracks = tracksFor(this.width || 1200, 16);
    /** @type {Map<number, { span: number, cols: number, places: import('./home/model.js').Place[] }>} */
    const out = new Map();
    // Before a card is measured: its rows, or one line.
    const tall = (/** @type {Card} */ c) => (this.tall.get(c.id) ?? (contentHigh(c) ? 52 : c.h * 84 + (c.h - 1) * this.gap)) + this.gap;
    for (const r of sectionRows(sections, tracks, grow, SUB, tall)) for (const s of r) out.set(s.index, { span: s.span, cols: s.cols, places: s.places });
    return { tracks, of: out };
  }

  /** The sections to show: the editor's, the Overview built from the hardware, or the saved ones with what this PC has. */
  #sections() {
    const d = /** @type {HomeLive} */ (this.data);
    if (this.editor) return { board: this.editor.board, sections: this.editor.board.sections };
    const board = this.board;
    const hw = this.#hardware();
    if (board.auto) return { board, sections: overview(hw).sections };
    const sections = board.sections
      .filter((s) => s.show === 'always' || (s.show === 'game' && !!d.game) || (s.show === 'alert' && d.alerts.length > 0))
      .map((s) => ({ ...s, cards: s.cards.filter((c) => available(c, hw)) }))
      .filter((s) => s.cards.length);
    return { board, sections };
  }

  /** Asks for the readings the dashboard's single sensor cards show. @param {import('./home/model.js').Dashboard} board */
  #follow(board) {
    const d = /** @type {HomeLive} */ (this.data);
    const own = new Set([...FRIENDLY, 'whole-pc', 'memory']);
    const extra = [...new Set(board.sections.flatMap((s) => s.cards)
      .filter((c) => (c.type === 'stat' || c.type === 'gauge') && c.reading && !own.has(c.reading))
      .map((c) => /** @type {string} */ (c.reading)))];
    const key = extra.join(',');
    if (key === this.extraKey) return;
    this.extraKey = key;
    d.extra = extra;
    queueMicrotask(() => d.refresh());
  }

  /** The tabs of the dashboards, "+ New" and Edit, in the page's head. @param {import('./home/model.js').Dashboard} board */
  #nav(board) {
    const b = boards.value;
    if (!b.supported) return null;
    const list = this.editor ? this.editor.list : this.boardList;
    const items = list.map((x) => ({ value: x.id, label: x.auto ? t('overview') : x.name, href: x.id === OVERVIEW ? '#/home' : `#/home/${x.id}`, disabled: !!this.editor && x.id !== board.id }));
    return html`<div class="home-tabs">
      <cd-tabs label=${t('dashboards')} .items=${items} .value=${board.id}></cd-tabs>
      <cd-button class="home-new" small ghost icon="plus" label=${t('new')} title=${t('new.label')} aria-label=${t('new.label')}
        ?disabled=${!!this.editor || list.length >= 16} @click=${() => this.edit(true)}></cd-button>
    </div>`;
  }

  render() {
    const d = /** @type {HomeLive} */ (this.data);
    void d.version.value;
    const b = boards.value;
    const nv = now.value;
    const ed = this.editor;
    const { board, sections } = this.#sections();
    /** Whether a GPU fans card shows them (else they are a group of the Fans card). */
    this.gpuFansCard = sections.some((s) => s.cards.some((c) => c.type === 'gpu-fans'));
    this.#follow(board);
    const hw = ed ? this.#hardware() : null;
    // Only the automatic Overview fills its rows; a dashboard of the user's looks as it did in edit mode.
    const lay = this.#layout(sections, !ed && !!board.auto);
    const actions = b.supported && !ed ? html`<cd-button icon="edit" label=${t('edit')} @click=${() => this.edit()}></cd-button>` : null;
    const empty = !sections.length && !ed && !board.auto;
    // No empty row of chips: when every reading is on a card, the dashboard starts under the tabs.
    const chips = this.#chips(sections);
    return html`<cd-page heading=${t('title')} .actions=${actions} .nav=${this.#nav(board)}></cd-page>
      ${chips.length ? html`<cd-status-chips class="home-chips" label=${t('status')} .chips=${chips}></cd-status-chips>` : nothing}
      ${d.error && !d.answered ? html`<p class="home-note" role="status">${t('unreadable', { why: d.error })}</p>` : nothing}
      ${ed ? ed.bar() : nothing}
      ${empty ? html`<p class="home-empty-board">${board.sections.some((s) => s.cards.length) ? t('empty') : t('empty.none')}</p>` : nothing}
      <div class="home-dash" data-part="dashboard" ?data-editing=${!!ed} .style=${`--tracks: ${lay.tracks}`}>
        <div class="home-width"></div>
        ${repeat(sections, (s) => s.id, (s, i) => {
          const l = lay.of.get(i) ?? { span: 2, cols: 4, places: [] };
          const title = board.auto && !ed ? t(/** @type {any} */ (`sec.${s.id}`)) : s.title;
          const head = ed ? ed.sectionHead(s, i) : title || this.#sub(s)
            ? html`<div class="home-sec-head"><h2 id=${`home-sec-${s.id}`}>${title}</h2><span class="home-sec-sub">${this.#sub(s)}</span></div>` : nothing;
          return html`<section class="home-sec" data-part="section" data-id=${s.id} aria-labelledby=${`home-sec-${s.id}`}
            .style=${`grid-column: span ${l.span}; --cols: ${l.cols * SUB}`}>
            ${head}
            <div class="home-grid">${repeat(s.cards, (c) => c.id, (c, k) => {
              const p = l.places[k] ?? { col: 0, row: k, w: cardCols(c, l.cols) * SUB, h: c.h };
              // A tile is its rows high (home.css); a list or a control as high as what it shows.
              const style = `grid-column: ${p.col + 1} / span ${p.w}; grid-row: ${p.row + 1} / span ${p.h}${contentHigh(c) ? '' : `; --h: ${c.h}`}`;
              if (!ed) {
                return html`<div class="home-card" data-part="dash-card" data-type=${c.type} data-card=${c.id} .style=${style} ${withActions(this.#cardActions(c, !!b.supported))}>${this.#card(c, nv)}</div>`;
              }
              const has = available(c, /** @type {any} */ (hw));
              return html`<div class="home-card" data-part="dash-card" data-type=${c.type} data-card=${c.id} data-key=${c.id} ?data-missing=${!has} .style=${style}>
                <div class="home-card-body" inert>${has ? this.#card(c, nv) : this.#noData(c)}</div>
                ${ed.cardTools(c, i, k)}
              </div>`;
            })}</div>
            ${ed ? ed.addSlot(i) : nothing}
          </section>`;
        })}
      </div>
      ${ed ? ed.extras() : nothing}`;
  }

  /** A card whose reading or device this PC lacks, in edit mode. @param {Card} c */
  #noData(c) {
    return html`<div class="home-nodata" title=${t('noData.sub')}><b>${this.cardName(c)}</b><span>${t('noData')}</span></div>`;
  }

  /**
   * The status chips: only for what no card on the dashboard shows (the
   * alerts, the temperatures, the cooling preset), the user's data sources whose
   * files can't be used, and the game being played.
   * The profile and the lights are the sidebar's Now block's.
   * @param {Section[]} sections
   */
  #chips(sections) {
    const d = /** @type {HomeLive} */ (this.data);
    const cards = sections.flatMap((s) => s.cards);
    const shows = (/** @type {(c: Card) => boolean} */ f) => cards.some(f);
    /** @type {import('../kit/status-chips.js').Chip[]} */
    const chips = [];
    if (d.alerts.length && !shows((c) => c.type === 'alerts')) {
      const a = d.alerts[0];
      chips.push({ key: 'alert', icon: 'warn', label: t('chip.alerts', { n: d.alerts.length }), value: String(a.name || a.text || ''), tone: 'warn', href: '#/monitor/alerts' });
    }
    const cpu = d.value('cpu.temp'), gpu = d.value('gpu.temp');
    if (d.seen.has('cpu.temp') && !shows((c) => c.reading === 'cpu.temp')) chips.push({ key: 'cpu', icon: 's-temperature', label: t('chip.cpu'), value: read(cpu, '°C'), href: '#/monitor' });
    if (d.seen.has('gpu.temp') && !shows((c) => c.reading === 'gpu.temp')) chips.push({ key: 'gpu', icon: 'k-gpu', label: t('chip.gpu'), value: read(gpu, '°C'), href: '#/monitor' });
    const cooling = this.#coolingName();
    if (cooling && !sections.some((s) => s.id === 'cooling') && !shows((c) => c.type === 'curve')) chips.push({ key: 'cooling', icon: 'fan', label: t('chip.cooling'), value: cooling, href: '#/cooling' });
    for (const x of store.status?.data_sources_failed ?? []) chips.push({ key: `source:${x.id}`, icon: 'warn', label: t('chip.source'), value: String(x.name || x.id), tone: 'warn', href: `#/games/${enc(x.id)}` });
    if (d.game) chips.push({ key: 'game', icon: 'games', label: t('chip.playing'), value: d.game, href: '#/games' });
    return chips;
  }

  /** The cooling preset's name, "Custom" (as Cooling's selector says), or '' when Candela runs no fan. */
  #coolingName() {
    const q = this.data?.quick;
    if (!q || !q.cooling) return '';
    if (q.cooling === 'custom') return t('sub.custom');
    return presetWords(q.cooling_profiles?.find((p) => p.id === q.cooling) ?? { id: q.cooling, name: q.cooling }).name;
  }

  /** A section's line beside its title (the profile is the sidebar's, the effect the Effect card's). @param {Section} s */
  #sub(s) {
    const d = /** @type {HomeLive} */ (this.data);
    switch (s.id) {
      case 'system': return t('sub.thisPc');
      case 'cooling': return this.#coolingName() || t('sub.leftAlone');
      case 'gpu': return d.gpuName() || '';
      case 'lighting': {
        const n = (Array.isArray(store.devices) ? store.devices : []).filter((x) => deviceLedCount(x) > 0).length;
        const shown = s.cards.filter((c) => c.type === 'device').length;
        return shown < n ? t('sub.shown', { shown, n }) : t('sub.linked', { n });
      }
      default: return '';
    }
  }

  /** The running effect: its first layer's name and how many layers run. */
  #effect() {
    const layers = (Array.isArray(store.scene?.layers) ? store.scene.layers : []).filter((/** @type {any} */ l) => l && l.enabled !== false);
    const info = store.effects?.effects?.find((/** @type {any} */ e) => e.kind === layers[0]?.effect?.type);
    return { name: shownName(layers[0]?.name, info) || t('sub.noEffect'), count: layers.length };
  }

  /** @param {Card} c @param {typeof now.value} nv */
  #card(c, nv) {
    const d = /** @type {HomeLive} */ (this.data);
    const v = (/** @type {string} */ n) => d.value(n);
    const stale = (/** @type {string} */ n) => !isNum(v(n));
    const safety = store.fans?.safety;
    switch (c.type) {
      case 'alerts': return this.#alerts();
      case 'gauge': {
        if (c.reading === 'cpu.temp') {
          const limit = isNum(safety?.cpu_critical) ? safety.cpu_critical : 95;
          // The sensor's name is in the menu and on the page behind it: the line has the highest of the hour only.
          const sub = isNum(d.cpuMax) ? t('cpu.max', { v: read(d.cpuMax, '°C') }) : '';
          return html`<cd-gauge fill label=${t('cpu.temp')} icon="s-temperature" kind="temperature" href="#/monitor" .value=${v('cpu.temp')} ?stale=${stale('cpu.temp')}
            unit="°C" min="20" max="100" .warn=${limit - 10} .limit=${limit} sub=${sub}></cd-gauge>`;
        }
        if (c.reading !== 'gpu.temp') return this.#sensorStat(c);
        const limit = isNum(safety?.gpu_critical) ? safety.gpu_critical : 90;
        const hot = v('gpu.hotspot');
        return html`<cd-gauge fill label=${t('gpu.temp')} icon="k-gpu" kind="temperature" href="#/monitor" .value=${v('gpu.temp')} ?stale=${stale('gpu.temp')}
          unit="°C" min="20" max="100" .warn=${limit - 7} .limit=${limit} sub=${isNum(hot) ? t('gpu.hotspot', { v: read(hot, '°C') }) : ''}></cd-gauge>`;
      }
      case 'stat': return this.#stat(c);
      case 'meter': {
        const m = d.memory();
        // As a tile (two rows or more): the share in use big, with its line.
        if (c.h >= 2) {
          const load = m ? (m.used / m.total) * 100 : v('mem.load');
          return html`<cd-stat fill label=${t('memory')} icon="k-memory" kind="clock" href="#/monitor" .value=${load} ?stale=${!isNum(load)} unit="%"
            sub=${m ? t('memory.of', { used: read(m.used, 'GB'), total: read(m.total, 'GB') }) : ''}
            .trend=${d.series.get('memory') ?? null} .span=${SPAN}></cd-stat>`;
        }
        if (m) return html`<cd-meter fill label=${t('memory')} icon="k-memory" kind="clock" href="#/monitor" .value=${m.used} .total=${m.total} unit="GB"></cd-meter>`;
        const load = v('mem.load');
        return html`<cd-meter fill label=${t('memory')} icon="k-memory" kind="clock" href="#/monitor" .value=${load} .total=${100} unit="%" ?stale=${!isNum(load)}
          text=${t('memory.load', { v: read(load, '%') })}></cd-meter>`;
      }
      case 'fans': {
        /** @type {import('../kit/fans.js').Fan[]} */
        const list = d.fanChannels().map((/** @type {any} */ f) => ({
          key: `${f.device}/${f.channel}`, label: String(channelName(f)), group: String(f.device_name || f.device || ''),
          kind: f.kind === 'pump' ? 'pump' : 'fan', rpm: f.rpm, duty: f.duty, stopped: f.state === 'stalled' ? true : undefined,
        }));
        // The graphics card's fans, where no GPU fans card shows them.
        if (!this.gpuFansCard && d.seen.has('gpu.fans')) {
          const pct = v('gpu.fan');
          list.push({ key: 'gpu', label: t('gpuFans.row'), group: d.gpuName() || t('gpuFans.group'), kind: 'fan', rpm: d.gpuFanRpm(), duty: isNum(pct) ? pct : null });
        }
        return html`<cd-fans fill label=${t('fans')} href="#/cooling" .fans=${list}></cd-fans>`;
      }
      case 'pump': {
        const ch = d.fanChannels().find((/** @type {any} */ f) => `${f.device}/${f.channel}` === c.reading);
        const rpm = isNum(ch?.rpm) ? ch.rpm : null;
        return html`<cd-gauge fill label=${t('pump')} icon="pump" kind="fan" href="#/cooling" .value=${rpm} ?stale=${rpm === null}
          min="0" .max=${rpm !== null && rpm > 4000 ? 6000 : 4000} sub=${isNum(ch?.duty) ? t('pump.duty', { v: read(ch.duty, '%') }) : t('pump.rpm')}></cd-gauge>`;
      }
      case 'gpu-fans': {
        const rpm = d.gpuFanRpm();
        const n = d.gpuFanCount();
        const pct = v('gpu.fan');
        const sub = isNum(pct) ? t('gpuFans.sub', { pct: read(pct, '%'), n }) : '';
        return html`<cd-stat fill label=${t('gpuFans')} icon="fan" kind="fan" href="#/cooling" .value=${rpm} ?stale=${rpm === null} unit="rpm" sub=${sub}
          .trend=${d.series.get('gpu.fans') ?? null} .span=${SPAN}></cd-stat>`;
      }
      case 'curve': return this.#curve();
      case 'power': {
        if (c.reading === 'gpu.power_load') {
          return html`<cd-stat fill label=${t('power')} icon="s-power" kind="power" href="#/performance" .value=${v('gpu.power_load')} ?stale=${stale('gpu.power_load')} unit="%"
            sub=${t('power.pct')} .trend=${d.series.get('gpu.power_load') ?? null} .span=${SPAN}></cd-stat>`;
        }
        const limit = d.found?.gpuPowerLimit ? v(d.found.gpuPowerLimit) : null;
        const w = v('gpu.power');
        const sub = isNum(limit) && limit > 0 ? t('power.limit', { limit: read(limit, 'W'), pct: isNum(w) ? `${Math.round((w / limit) * 100)} %` : '–' }) : '';
        return html`<cd-stat fill label=${t('power')} icon="s-power" kind="power" href="#/performance" .value=${w} ?stale=${!isNum(w)} unit="W" sub=${sub}
          .trend=${d.series.get('gpu.power') ?? null} .span=${SPAN}></cd-stat>`;
      }
      case 'pins': {
        const p = d.found?.pins;
        if (!p) return nothing;
        const volts = p.voltage ? v(p.voltage) : null;
        return html`<cd-pins fill label=${t('pins', { hardware: p.hardware })} href="#/monitor" .pins=${p.currents.map((n) => v(n))} .volts=${volts}></cd-pins>`;
      }
      case 'gpu-preset': return this.#gpuPreset();
      case 'effect': return this.#effectCard();
      case 'device': {
        const dev = (Array.isArray(store.devices) ? store.devices : []).find((x) => x.id === c.reading);
        if (!dev) return nothing;
        return this.lighting
          ? html`<cd-home-device class="home-device" .device=${dev} ?dark=${nv.brightness <= 0.001}></cd-home-device>`
          : html`<div class="home-device home-wait"><b>${dev.name}</b></div>`;
      }
      default: return nothing;
    }
  }

  /** @param {Card} c */
  #stat(c) {
    const d = /** @type {HomeLive} */ (this.data);
    const v = (/** @type {string} */ n) => d.value(n);
    if (c.reading === 'cpu.load') {
      const clock = v('cpu.clock');
      return html`<cd-stat fill label=${t('cpu.load')} icon="s-load" kind="load" href="#/monitor" .value=${v('cpu.load')} ?stale=${!isNum(v('cpu.load'))} unit="%"
        sub=${isNum(clock) ? t('cpu.clock', { v: clock >= 1000 ? `${fmtFixed(clock / 1000)} GHz` : read(clock, 'MHz') }) : ''}
        .trend=${d.series.get('cpu.load') ?? null} .span=${SPAN}></cd-stat>`;
    }
    if (c.reading === 'coolant') {
      const limit = store.fans?.safety?.coolant_critical;
      return html`<cd-stat fill label=${t('coolant')} icon="pump" kind="temperature" href="#/monitor" .value=${v('coolant')} ?stale=${!isNum(v('coolant'))} unit="°C"
        .limit=${isNum(limit) ? limit : null} sub=${isNum(limit) ? t('coolant.safety', { v: read(limit, '°C') }) : ''}
        .trend=${d.series.get('coolant') ?? null} .span=${SPAN}></cd-stat>`;
    }
    if (c.reading === 'gpu.clock') {
      const mem = d.found?.gpuMemClock ? v(d.found.gpuMemClock) : null;
      // At its effective rate, as Performance writes it (an NVIDIA card's is twice the driver's number).
      const eff = effectiveMemMhz({ vendor: d.gpuCard()?.vendor, live: { mem_clock_mhz: mem } });
      const memText = eff !== null ? t('clock.memEffective', { v: read(eff, 'MHz') }) : isNum(mem) ? t('clock.mem', { v: read(mem, 'MHz') }) : '';
      return html`<cd-stat fill label=${t('clock')} icon="s-clock" kind="clock" href="#/performance" .value=${v('gpu.clock')} ?stale=${!isNum(v('gpu.clock'))} unit="MHz"
        sub=${memText} .trend=${d.series.get('gpu.clock') ?? null} .span=${SPAN}></cd-stat>`;
    }
    if (c.reading === 'whole-pc') {
      const w = d.wholePc();
      const watts = (/** @type {number | null} */ x) => (isNum(x) ? formatNumber(Math.round(x)) : '–');
      const sub = !w ? '' : w.measured ? (isNum(w.cpu) && isNum(w.gpu) ? t('wholePc.subMeasured', { cpu: watts(w.cpu), gpu: watts(w.gpu) }) : '')
        : t('wholePc.sub', { cpu: watts(w.cpu), gpu: watts(w.gpu), rest: watts(w.rest) });
      return html`<cd-stat fill label=${w && !w.measured ? t('wholePc.about') : t('wholePc')} icon="s-power" kind="power" .value=${w?.total ?? null} ?stale=${!w} unit="W"
        sub=${sub} .trend=${d.series.get('whole-pc') ?? null} .span=${SPAN}></cd-stat>`;
    }
    return this.#sensorStat(c);
  }

  /** A single sensor's value, with its sparkline: any reading. @param {Card} c */
  #sensorStat(c) {
    const d = /** @type {HomeLive} */ (this.data);
    const r = c.reading ?? '';
    if (!r) return nothing;
    const info = d.sensors.get(r);
    const unit = info?.unit || d.info.get(r)?.unit || '';
    const kind = { temperature: 'temperature', load: 'load', fan: 'fan', power: 'power', clock: 'clock' }[info?.kind || ''] || '';
    const icons = { temperature: 's-temperature', load: 's-load', fan: 'fan', power: 's-power', clock: 's-clock' };
    const value = d.value(r);
    return html`<cd-stat fill label=${this.#sensorName(r)} icon=${icons[/** @type {keyof typeof icons} */ (kind)] || 's-other'} kind=${kind || nothing} href="#/monitor"
      .value=${value} ?stale=${!isNum(value)} unit=${unit} .trend=${d.series.get(r) ?? null} .span=${SPAN}></cd-stat>`;
  }

  /** The cooling presets as one control. @param {boolean} here */
  #coolingControl(here) {
    const d = /** @type {HomeLive} */ (this.data);
    const q = d.quick;
    // Custom brings back what each fan ran before a profile; an older service doesn't offer it.
    const options = (q?.cooling_profiles || []).map((p) => ({ value: p.id, label: p.id === 'custom' ? t('sub.custom') : presetWords(p).name }));
    const now = q?.cooling === 'custom' && !options.some((o) => o.value === 'custom') ? '' : q?.cooling || '';
    return html`<cd-segmented label=${t('q.cooling')} hide-label small .options=${options} .value=${liveValue(now)}
      ?disabled=${!here} title=${here ? nothing : t('q.onlyHere')}
      @change=${(/** @type {Event} */ e) => {
        const v = String(/** @type {any} */ (e.currentTarget).value);
        d.setCooling(v).catch((err) => reportError(err, t('q.coolingFailed')));
      }}></cd-segmented>`;
  }

  /** The Curve card: the cooling presets for every fan and pump Candela runs. */
  #curve() {
    const here = now.value.here;
    const custom = this.data?.quick?.cooling === 'custom';
    return html`<div class="home-box">
      <div class="kit-tile-head">${icon('sliders', 'kit-tile-icon')}<a class="kit-tile-label" href="#/cooling">${t('curve')}</a><span class="kit-tile-end">${t('curve.end')}</span></div>
      <div class="home-box-end">${this.#coolingControl(here)}${custom ? html`<small class="home-faint">${t('curve.custom')}</small>` : nothing}</div>
    </div>`;
  }

  /** The graphics card's preset now ("Default"), or '' without presets. */
  #gpuPresetNow() {
    const d = /** @type {HomeLive} */ (this.data);
    const card = d.gpuCard();
    if (!card) return '';
    const list = d.gpu?.presets?.[card.id];
    if (!Array.isArray(list) || !list.length) return '';
    const p = d.gpu?.profile_presets?.[card.id];
    return String(p?.name || list.find((x) => x.builtin)?.name || list[0].name || '');
  }

  /** The Preset card: the graphics card's presets, the one in use marked. */
  #gpuPreset() {
    const d = /** @type {HomeLive} */ (this.data);
    const card = d.gpuCard();
    const list = card ? d.gpu?.presets?.[card.id] : null;
    if (!Array.isArray(list)) return nothing;
    const current = this.#gpuPresetNow();
    return html`<div class="home-box">
      <div class="kit-tile-head">${icon('sliders', 'kit-tile-icon')}<a class="kit-tile-label" href="#/performance">${t('preset')}</a><span class="kit-tile-end">${t('preset.end')}</span></div>
      <div class="home-box-end"><ul class="home-presets">${list.map((p) => html`<li ?data-on=${p.name === current}>${p.builtin ? t('preset.default') : p.name}</li>`)}</ul>
        <cd-button small href="#/performance" label=${t('preset.open')}></cd-button></div>
    </div>`;
  }

  /**
   * The alerts on now, then what happened that is worth a look (the history's
   * events), newest first, up to four in all: "All" says how many are on when
   * there are more. With neither, one line: no alerts, and the last thing that
   * happened.
   */
  #alerts() {
    const d = /** @type {HomeLive} */ (this.data);
    const more = d.alerts.length > ALERT_LINES ? ` · ${d.alerts.length}` : '';
    const all = html`<a class="home-link home-alerts-all" href="#/monitor/alerts">${t('alerts.all')}${more}</a>`;
    /** @type {{ key: string, icon: string, tone: string, title: string, sub: string, when: string }[]} */
    const items = d.alerts.slice(0, ALERT_LINES).map((a) => ({ key: `on:${a.id}`, icon: 'warn', tone: 'warn', title: String(a.name || ''), sub: String(a.text || ''), when: t('alerts.on') }));
    // Devices that came back or work again since (newest first): their "is gone"
    // and "stopped working" are over.
    const back = new Set();
    // An alert that is on is listed above already; its "raised" and "still on" not again.
    const on = new Set(d.alerts.map((a) => String(a.id ?? '')));
    for (const e of d.events) {
      if (items.length >= ALERT_LINES) break;
      if (e.kind === 'alert' && e.subject && on.has(e.subject)) continue;
      const look = eventLook(e);
      if (e.kind === 'device' && e.subject) {
        if (look.tone === 'ok') back.add(e.subject);
        else if (back.has(e.subject)) continue;
      }
      if (look.tone === 'ok') continue;
      items.push({ key: `${e.t}:${e.kind}:${e.what}`, icon: look.icon, tone: look.tone, title: eventText(e), sub: '', when: ago(e.t) });
    }
    if (!items.length) {
      const last = d.events[0];
      return html`<div class="home-alerts-line" data-part="alerts-line">${icon('check', 'home-alert-icon')}<b>${t('alerts.clear')}</b>
        <span class="home-alerts-last">${last ? eventText(last) : t('alerts.none')}</span>${last ? html`<time>${ago(last.t)}</time>` : nothing}${all}</div>`;
    }
    return html`<div class="home-box">
      <div class="kit-tile-head">${icon('warn', 'kit-tile-icon')}<span class="kit-tile-label">${t('alerts.title')}</span><span class="kit-tile-end">${all}</span></div>
      <ul class="home-alerts">${repeat(items, (x) => x.key, (x) => html`<li data-tone=${x.tone}>${icon(x.icon, 'home-alert-icon')}<b>${x.title}</b><time>${x.when}</time>${x.sub
        ? html`<small title=${x.sub}>${x.sub}</small>` : nothing}</li>`)}</ul>
    </div>`;
  }

  /** The Effect card: the running effect, its layers, and its colours now. */
  #effectCard() {
    const { name, count } = this.#effect();
    return html`<div class="home-box">
      <div class="kit-tile-head">${icon('effects', 'kit-tile-icon')}<a class="kit-tile-label" href="#/lighting">${t('effect')}</a></div>
      <div class="home-effect"><b>${count ? name : t('effect.none')}</b>${count ? html`<span class="home-badge">${t('effect.layers', { n: count })}</span>` : nothing}</div>
      ${this.lighting ? html`<cd-home-strip></cd-home-strip>` : html`<div class="home-strip-wait"></div>`}
      <div class="home-box-end"><cd-button small icon="edit" href="#/lighting" label=${t('effect.edit')}></cd-button></div>
    </div>`;
  }
}
customElements.define('cd-home-page', HomePage);

PAGES.home = litPage('cd-home-page', { title: t('title') });
