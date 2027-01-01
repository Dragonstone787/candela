// @ts-check
// Home's live data, while Home shows (docs/develop/website.md, "Home"): the readings
// once a second from `GET /api/quick` (with the lighting, the brightness, the
// profile and the cooling preset), their last two minutes for the sparklines
// (started from the sensor history, 1 s steps, then each new value), the fans
// from the live status, the devices and the scene, the running game, what
// happened (the history's events) and the graphics card's presets. Every
// change bumps `version`, a signal the page reads.

import { api, live, loadDevices, loadLayout, on, store } from '../../core.js';
import { loadFans, loadScene, whenScenesChange } from '../../data.js';
import { poll } from '../../ui.js';
import { signal } from '../../base/lit.js';
import { MAX_ASKED, getEvents, getHistory } from '../../lib/history.js';
import { Series } from '../../lib/series.js';
import { placeName } from '../../lib/reading-names.js';
import { isObj } from '../../lib/util.js';
import { LOGGED, MAX_QUICK, findHardware, quickNames, wholePcDraw } from './hardware.js';

/** How much of each reading the sparklines show, ms. */
export const SPAN = 120_000;
/** Values kept per reading: two minutes a second, and some room. */
const KEEP = 150;
/** What the whole PC draws besides its processor and graphics card (board, memory, drives, fans), W: the estimate's allowance. */
export const REST_W = 50;
/** The readings with a sparkline. */
const SPARK = new Set(['cpu.load', 'cpu.temp', 'gpu.temp', 'coolant', 'gpu.power', 'gpu.power_load', 'gpu.clock', 'gpu.fans']);

/** @typedef {import('./hardware.js').Found} Found */
/** @typedef {import('../../lib/history.js').HistoryEvent} HistoryEvent */

/**
 * `GET /api/quick` without its sensors (docs/develop/api/quick-control.md, Quick control).
 * @typedef {{ lighting: boolean, brightness: number, profile: string, profiles: string[],
 *   cooling: string | null, cooling_profiles: { id: string, name: string }[] }} Quick
 */

/** @param {unknown} v @returns {v is number} */
const isNum = (v) => typeof v === 'number' && Number.isFinite(v);

/** An average of the numbers among `list`, or null. @param {unknown[]} list */
const average = (list) => {
  const n = list.filter(isNum);
  return n.length ? n.reduce((a, b) => a + b, 0) / n.length : null;
};

export class HomeLive {
  /** @param {AbortSignal} life */
  constructor(life) {
    this.life = life;
    /** Bumped with every change: the page renders again. */
    this.version = signal(0);
    /** @type {Quick | null} */
    this.quick = null;
    /** The values now, by name (null: none for 5 s). @type {Map<string, number | null>} */
    this.values = new Map();
    /** The readings that had a value since Home opened: their cards stay, stale while they have none. */
    this.seen = new Set();
    /** @type {Map<string, Series>} */
    this.series = new Map();
    /** @type {Found | null} */
    this.found = null;
    /** What each `sensor:<id>` is (`GET /api/signals`), by name. @type {Map<string, import('./hardware.js').SensorInfo>} */
    this.sensors = new Map();
    /** The unit and label `GET /api/quick` gives each reading. @type {Map<string, { unit: string, label: string }>} */
    this.info = new Map();
    /** The readings the dashboard on show has besides Home's own (single sensor cards). @type {string[]} */
    this.extra = [];
    /** The extra readings whose history was asked for already. @type {Set<string>} */
    this.seeded = new Set();
    /** The CPU temperature's highest in the last hour. @type {number | null} */
    this.cpuMax = null;
    /** `GET /api/gpu`, once. @type {any} */
    this.gpu = null;
    /** The game running, '' for none. */
    this.game = '';
    /** What happened, newest first. @type {HistoryEvent[]} */
    this.events = [];
    /** The alerts on now (`alerts.active` of the status). @type {any[]} */
    this.alerts = [];
    /** Whether `GET /api/quick` answered (an older service doesn't have it). */
    this.answered = false;
    /** Why the readings can't be read, or ''. */
    this.error = '';
  }

  bump() { this.version.value++; }

  /** Starts following everything until `life` ends. */
  start() {
    const { life } = this;
    const bump = () => this.bump();
    for (const type of ['fans-live', 'fans', 'devices', 'devstatus', 'layout', 'scene', 'profile', 'status', 'lcds']) on(type, bump, life);
    on('status', (/** @type {any} */ s) => this.#takeAlerts(s?.alerts), life);
    on('status-live', (/** @type {any} */ m) => this.#takeAlerts(m?.alerts), life);
    on('reconnected', () => { this.#meta().catch(() => {}); loadDevices(true).catch(() => {}); }, life);
    this.#takeAlerts(store.status?.alerts);

    loadFans().catch(() => {});
    loadDevices().catch(() => {});
    loadLayout().catch(() => {});
    loadScene().catch(() => {});
    // Another profile, or effects set elsewhere: the lights' switches show the scene that runs.
    whenScenesChange(() => loadScene(true).then(() => true), life);
    this.#meta().then(() => {
      poll(() => this.#tick(), 1000, life);
      this.#seed().catch(() => {});
    }, () => poll(() => this.#tick(), 1000, life));
    poll(() => this.#games(), 5000, life);
    poll(() => this.#events(), 20000, life);
    // The presets only, once: the graphics card's drivers open only for this.
    setTimeout(() => { if (!life.aborted) this.#gpu(); }, 400);
  }

  /** What the sensors are: the hardware Home shows. */
  async #meta() {
    const d = await api.get('/api/signals');
    const sensors = Array.isArray(d?.sensors) ? d.sensors : [];
    this.found = findHardware(sensors, isObj(d?.signals) ? d.signals : {});
    this.sensors = new Map(sensors.filter((/** @type {any} */ x) => x && typeof x.name === 'string').map((/** @type {any} */ x) => [x.name, x]));
    this.bump();
  }

  /** The names asked for each second. */
  get names() {
    const found = this.found ?? { cpuTemp: null, gpu: null, gpuMemClock: null, gpuPowerLimit: null, gpuFans: [], memUsed: null, memFree: null, pins: null };
    return quickNames(found, this.extra);
  }

  /** Asks for the readings again soon (the dashboard shows other readings now). */
  refresh() {
    if (this.answered) this.#tick().catch(() => {});
    // Their sparklines start from the history, for those it logs (others start now).
    const fresh = this.extra.filter((n) => !this.seeded.has(n)).slice(0, MAX_ASKED);
    for (const n of fresh) this.seeded.add(n);
    if (fresh.length) this.#seedSeries(fresh).then(() => this.bump(), () => {});
  }

  async #tick() {
    const names = this.names;
    /** @type {string[][]} */
    const parts = [];
    for (let i = 0; i < names.length; i += MAX_QUICK) parts.push(names.slice(i, i + MAX_QUICK));
    let answers;
    try {
      answers = await Promise.all(parts.map((p) => api.get(`/api/quick?sensors=${p.map(encodeURIComponent).join(',')}`)));
    } catch (e) {
      if (this.life.aborted) return;
      this.error = /** @type {any} */ (e)?.message || String(e);
      this.bump();
      return;
    }
    const d = answers[0];
    if (this.life.aborted || !isObj(d)) return;
    this.error = '';
    this.answered = true;
    const { sensors: _, ...rest } = /** @type {any} */ (d);
    this.quick = rest;
    const t = Math.floor(Date.now() / 1000) * 1000;
    const extra = new Set(this.extra);
    for (const s of answers.flatMap((a) => (Array.isArray(a?.sensors) ? a.sensors : []))) {
      if (!isObj(s) || typeof s.name !== 'string') continue;
      const v = isNum(s.value) ? s.value : null;
      this.values.set(s.name, v);
      if (typeof s.unit === 'string' || typeof s.label === 'string') this.info.set(s.name, { unit: String(s.unit ?? ''), label: String(s.label ?? '') });
      if (v !== null) this.seen.add(s.name);
      if (SPARK.has(s.name) || extra.has(s.name)) this.#push(s.name, v, t);
    }
    const fans = this.gpuFanRpm();
    if (fans !== null) this.seen.add('gpu.fans');
    this.#push('gpu.fans', fans, t);
    // The whole PC's draw, for its tile's line: the number beside it, second by second.
    this.#push('whole-pc', this.wholePc()?.total ?? null, t);
    // The memory in use, per cent, for the Memory tile's line.
    const mem = this.memory();
    this.#push('memory', mem ? (mem.used / mem.total) * 100 : this.value('mem.load'), t);
    const cpu = this.values.get('cpu.temp');
    if (isNum(cpu)) this.cpuMax = Math.max(this.cpuMax ?? -Infinity, cpu);
    this.bump();
  }

  /** @param {string} name @param {number | null} v @param {number} t */
  #push(name, v, t) {
    let s = this.series.get(name);
    if (!s) {
      if (v === null) return;
      this.series.set(name, (s = new Series(KEEP)));
    }
    s.push(v, t);
  }

  /** The sparklines' first two minutes, and the CPU's highest of the hour, from the history. */
  async #seed() {
    // The Memory tile's line is the memory in use, which the history logs as mem.load; Whole PC's
    // is the service's sum, with the rest added as on the tile while no power supply measures it.
    const rest = this.value('pc.power_measured') === 1 ? 0 : REST_W;
    await this.#seedSeries([...LOGGED, 'mem.load', 'pc.power'], { 'mem.load': 'memory', 'pc.power': 'whole-pc' }, { 'pc.power': rest });
    const hour = await getHistory({ readings: ['cpu.temp'], from: '-1h', points: 1 });
    const max = hour.readings[0]?.max ?? hour.readings[0]?.v ?? [];
    for (const v of max) if (isNum(v)) this.cpuMax = Math.max(this.cpuMax ?? -Infinity, v);
    this.bump();
  }

  /**
   * The last two minutes of `names` from the history, before the live values pushed meanwhile;
   * `as`: a line of another name than its reading's, `plus`: what is added to a reading's values.
   * @param {readonly string[]} names @param {Record<string, string>} [as] @param {Record<string, number>} [plus]
   */
  async #seedSeries(names, as = {}, plus = {}) {
    const a = await getHistory({ readings: [...names], from: '-2m', step: 1 });
    for (const r of a.readings) {
      const name = as[r.name] ?? r.name;
      const values = r.v ?? r.avg;
      if (!values || !values.some(isNum)) continue;
      const s = new Series(KEEP);
      const n = Math.min(a.t.length, values.length);
      const more = plus[r.name] ?? 0;
      for (let k = 0; k < n; k++) s.add(isNum(values[k]) ? values[k] + more : values[k], a.t[k]);
      // The live values pushed meanwhile come after.
      const had = this.series.get(name);
      if (had) for (let k = 0; k < had.count; k++) if (had.time(k) > (a.latest_ms ?? 0)) s.add(had.at(k), had.time(k));
      s.version++;
      this.series.set(name, s);
      this.seen.add(r.name);
    }
  }

  async #games() {
    try {
      const d = await api.get('/api/games');
      const running = (Array.isArray(d?.games) ? d.games : []).find((g) => g?.status?.running);
      const name = running ? String(running.name || running.id || '') : '';
      if (name !== this.game) { this.game = name; this.bump(); }
    } catch { /* an older service: no game */ }
  }

  async #events() {
    try {
      const d = await getEvents({ from: '-24h', limit: 40 });
      this.events = (Array.isArray(d?.events) ? d.events : []).slice().reverse();
      this.bump();
    } catch { /* no history: the alerts on now still show */ }
  }

  async #gpu() {
    try {
      this.gpu = await api.get('/api/gpu');
      this.bump();
    } catch { /* no tuning here */ }
  }

  /** @param {any} alerts */
  #takeAlerts(alerts) {
    if (!isObj(alerts)) return;
    const list = Array.isArray(alerts.active) ? alerts.active.filter(isObj) : [];
    const key = JSON.stringify(list.map((a) => [a.id, a.text]));
    if (key === JSON.stringify(this.alerts.map((a) => [a.id, a.text]))) return;
    this.alerts = list;
    this.bump();
    // A new alert is news: what happened is asked again.
    if (list.length) this.#events();
  }

  /** A value now. @param {string} name */
  value(name) {
    return this.values.get(name) ?? null;
  }

  /** The graphics card's fans, rpm on average: its fan sensors, else the GPU fan channels. */
  gpuFanRpm() {
    const names = this.found?.gpuFans ?? [];
    if (names.length) return average(names.map((n) => this.values.get(n)));
    return average(this.gpuFanChannels().map((c) => store.fanLive.get(`${c.device}/${c.channel}`)?.rpm));
  }

  /** How many fans the graphics card has. */
  gpuFanCount() {
    return this.found?.gpuFans.length || this.gpuFanChannels().length;
  }

  /** The GPU fan channels of the card `gpu.*` reads (by name), else of the first card. */
  gpuFanChannels() {
    const all = (store.fans?.channels || []).filter((/** @type {any} */ c) => isObj(c.gpu));
    const name = this.found?.gpu?.hardware;
    const mine = name ? all.filter((/** @type {any} */ c) => c.gpu?.name === name || c.device_name === name) : [];
    const pick = mine.length ? mine : all;
    const dev = pick[0]?.device;
    return pick.filter((/** @type {any} */ c) => c.device === dev);
  }

  /** The fan and pump channels that aren't a graphics card's, with their live speed and duty. */
  fanChannels() {
    return (store.fans?.channels || []).filter((/** @type {any} */ c) => !isObj(c.gpu)).map((/** @type {any} */ c) => {
      const l = store.fanLive.get(`${c.device}/${c.channel}`);
      return { ...c, rpm: l ? l.rpm : c.rpm, duty: l ? l.duty : c.duty, state: l?.state || c.state };
    });
  }

  /**
   * The graphics card `gpu.*` reads, as `GET /api/gpu` has it: by its PCI
   * address (its part, `gpu:pci-1-0-0`; two cards of one model share a name),
   * else by the driver's name.
   */
  gpuCard() {
    const gpus = Array.isArray(this.gpu?.gpus) ? this.gpu.gpus : [];
    const at = /^(?:nvml|d3dkmt|adl)\/(pci-\d+-\d+-\d+)$/.exec(this.found?.gpu?.prefix ?? '');
    const byPart = at ? gpus.find((/** @type {any} */ g) => g.part === `gpu:${at[1]}`) : null;
    const name = this.found?.gpu?.hardware;
    return byPart || gpus.find((/** @type {any} */ g) => name && (g.auto_name ?? g.name) === name) || null;
  }

  /** The name of the card `gpu.*` reads: the user's, with where it sits when there are several ("RTX 3090 · PCIEX16_1"). */
  gpuName() {
    const card = this.gpuCard();
    if (!card) return this.found?.gpu?.hardware || '';
    const several = Array.isArray(this.gpu?.gpus) && this.gpu.gpus.length > 1;
    return several && typeof card.place === 'string' && card.place ? `${card.name} · ${placeName(card.place)}` : String(card.name ?? '');
  }

  /** The whole PC's draw (hardware.js, wholePcDraw); null without a value. */
  wholePc() {
    return wholePcDraw((n) => this.value(n), REST_W);
  }

  /** The memory in use and in all, GB, from the sensors; null without them. */
  memory() {
    const f = this.found;
    const used = f?.memUsed ? this.value(f.memUsed) : null;
    const free = f?.memFree ? this.value(f.memFree) : null;
    return isNum(used) && isNum(free) ? { used, total: used + free } : null;
  }

  /** Sets the cooling preset of every fan and pump Candela runs (Quick control). @param {string} preset */
  async setCooling(preset) {
    const d = await api.post('/api/quick', { action: 'cooling', preset });
    if (isObj(d)) {
      const { sensors: _, ...rest } = /** @type {any} */ (d);
      this.quick = rest;
      this.bump();
    }
    loadFans(true).catch(() => {});
  }

  /** Whether the live connection runs (for the readings' stale state). */
  get connected() { return live.state === 'live'; }
}
