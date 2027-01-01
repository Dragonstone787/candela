// @ts-check
// The service of the demo: answers the API's requests in the browser, from what was
// recorded (data/, by tools/record.js), the moving values (readings.js) and the
// visitor's changes (state.js). It takes changes to the lighting, the profiles, the fan
// curves, the screens' dashboards, the sound effects, the on-screen display, the hotkeys, the alerts, the
// graphics cards' values, Home and the appearance, and captures what the pretend maker's
// app sends (capture.js), as the service would (docs/develop/api/README.md); everything else it refuses in one sentence: nothing here is
// connected to any hardware, and nothing pretends to be.

import { clamp, clone, isObj, num } from '../js/lib/util.js';
import { live, watch } from './alerts.js';
import { Capture } from './capture.js';
import { battle, frameRate } from './game.js';
import { makerEvents, matchEvents } from './match.js';
import { moveCard } from './graphics.js';
import { Lights } from './lights.js';
import { groupPicture, layerPicture, noteCard, onScreen } from './overlay.js';
import { round } from './pc.js';
import { Readings, inWords, movePower, soundAt } from './readings.js';
import { ROUTES } from './routes.js';
import { drawLayout, monitorLayout } from './screens.js';
import { demoLights, lightingNow } from '../js/lib/lcd-lighting.js';
import { Sessions } from './sessions.js';
import { Store, stampOf } from './state.js';
import { cardsOf, reset } from './tuning.js';

/** An answer: JSON unless it has a `type`; `refused`: the demo doesn't do that. @typedef {{ status: number, body: any, type?: string, headers?: Record<string, string>, refused?: boolean }} Answer */
/** @typedef {{ id: string[], q: URLSearchParams, body: any }} Request */

/** An answer that isn't 200. */
class Refused extends Error {
  /** @param {number} status @param {string} message */
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

const COOLING = ['quiet', 'balanced', 'performance'];
/** What a fan's setting is without one of its own, but for those that depend on it. */
const FAN = { label: null, preset: 'balanced', sensor: 'cpu.temp', combine: 'max', smooth: true, hysteresis: 2, response_s: 2, fallback_duty: 100, exit_duty: 100 };
/** The game in front. */
const GAME = 'aces.exe';
const SONG = { title: 'Night Drive', artist: 'The Test Signals', playing: true, art: null };
/** What its cover would light in. */
const SONG_COLOURS = ['#ff2690', '#2b5cff', '#ff9a26'];

/** A list's or object's fields changed by `with_`; objects in it too, lists as a whole. @param {any} old @param {any} with_ @returns {any} */
const merged = (old, with_) => (isObj(old) && isObj(with_) ? { ...old, ...Object.fromEntries(Object.entries(with_).map(([k, v]) => [k, merged(old[k], v)])) } : with_);

export class DemoService {
  /**
   * @param {{ api: string, load: (file: string) => Promise<any>, storage: Storage | null, language?: string | null, now?: () => number, notHere: () => string, saved?: () => void }} o
   *   `api`: the text of data/api.json; `load`: another file of data/; `language`: that of
   *   the page around the demo, which counts more than the one kept; `now`: seconds since
   *   1970; `notHere`: the sentence for what the demo doesn't do; `saved`: called when a
   *   change was kept.
   */
  constructor({ api, load, storage, language = null, now = () => Date.now() / 1000, notHere, saved }) {
    /** @type {Record<string, any>} */
    this.recorded = JSON.parse(api);
    this.load = load;
    this.now = now;
    this.notHere = notHere;
    this.saved = saved;
    this.opened = now();
    /** Called with what goes to the live connection: a message, or null when the status changed. @type {((message: any) => void) | null} */
    this.tell = null;
    /** "Show on screen": until when, over which program. @type {{ until: number, program: string | undefined } | null} */
    this.osdPreview = null;
    /** Its key put it away. */
    this.osdHidden = false;
    /** When the volume last changed. */
    this.volumeAt = -Infinity;
    /** The values on trial on a graphics card. @type {Map<string, { values: import('./tuning.js').Tuned, until: number }>} */
    this.trials = new Map();
    /** What each hotkey did last. @type {Map<string, { at: number, ok: boolean, text: string }>} */
    this.pressed = new Map();
    /** Hotkeys do nothing until then: the page asks for a key. */
    this.hotkeysRest = 0;
    /** What a hotkey did, on the screen for a moment. @type {{ text: string, until: number } | null} */
    this.said = null;
    /** @type {Map<string, import('./alerts.js').Doing>} */
    this.alerted = new Map();
    /** @type {{ at_ms: number, alert: string, name: string, what: string, text: string }[]} */
    this.alertLog = [];
    this.capture = new Capture(now);
    /** Every signal's name and unit. @type {any[]} */
    this.catalog = [];
    /** Requests nothing here knows, for the tests. @type {string[]} */
    this.unknown = [];
    /** The presets of animations, once loaded (animations.js). @type {any[] | null} */
    this.presets = null;
    const is = (/** @type {string} */ path) => clone(this.recorded[path].is);
    const fans = is('/api/fans');
    this.store = new Store(storage, stampOf(api), {
      profiles: Object.fromEntries(is('/api/profiles').profiles.map((/** @type {string} */ name) => {
        const { fans: f, gpu, displays = {}, devices = {} } = is(`/api/profiles/${encodeURIComponent(name)}/settings`);
        return [name, { scene: is(`/api/profiles/${encodeURIComponent(name)}`), fans: f, gpu, displays, devices }];
      })),
      selected: is('/api/profiles').selected, quick: null, library: is('/api/lighting/library'), brightness: 1, before: 1, settings: {},
      appearance: is('/api/appearance'), dashboards: is('/api/dashboards').dashboards,
      fans: Object.fromEntries(fans.channels.map((/** @type {any} */ c) => [`${c.device}/${c.channel}`, c.config])),
      curves: fans.curves.map(({ channels, ...c }) => c), safety: fans.safety,
      screens: Object.fromEntries(is('/api/lcds').map((/** @type {any} */ l) => [l.id, l.settings])),
      volume: { level: 0.4, muted: false }, sound: { effects: {}, programs: {} }, osd: is('/api/osd').settings,
      hotkeys: { list: is('/api/hotkeys').hotkeys.map((/** @type {any} */ h) => ({ id: h.id, key: h.key, do: h.do, on: h.on })), note: true },
      alerts: is('/api/alerts').alerts.map(({ state: _, title, error, text, since_s, signal_name, unit, value, value_text, ...rule }) => rule),
      gpu: { values: {}, presets: {}, at_start: false, after_sleep: false },
      monitors: { 'demo-display-1': 70, 'demo-display-2': 40 },
      animations: { own: [], areas: [] },
      themes: [],
    });
    if (language !== null && this.store.state.appearance.language !== language) {
      this.store.state.appearance.language = language;
      this.store.save();
    }
    if (!this.state.profiles[this.state.selected]) this.state.selected = Object.keys(this.state.profiles)[0];
    this.readings = new Readings(this.opened, () => this.fans());
    if (this.state.gpu.values['demo:gpu0']) this.readings.tune([{ from: -Infinity, values: this.state.gpu.values['demo:gpu0'] }]);
    this.sessions = new Sessions(this.readings);
    /** The last events, the newest last, as `recent_events` of `GET /api/games` has them. The battle was on before the page opened. @type {any[]} */
    this.happened = battle(this.opened - 300, this.opened).map((name, i, all) => ({ at_s: this.opened - this.readings.since - (all.length - i) * 21, event: { name, value: 1, text: null }, reactions: 0 }));
    this.ready = this.start();
  }

  get state() { return this.store.state; }
  get profile() { return this.state.profiles[this.state.selected]; }
  get scene() { return this.profile.scene; }

  async start() {
    const [layout, themes, signals] = await Promise.all([this.file('/api/layout'), this.file('/api/themes'), this.file('/api/signals')]);
    this.catalog = signals.catalog;
    this.lights = new Lights(layout, this.recorded['/api/groups'].is);
    // The keys' names, so that an area of keys finds them on the keyboard.
    const devices = await this.file('/api/devices');
    this.lights.setNames(Object.fromEntries((devices ?? []).map((/** @type {any} */ d) => [d.id, (d.zones ?? []).flatMap((/** @type {any} */ z) => z.led_names ?? Array.from({ length: z.led_count ?? 0 }, () => ''))])));
    this.themes = themes.themes;
    this.relight();
  }

  /** A recorded answer, a copy to change; undefined when there is none. @param {string} path */
  async file(path) {
    const k = this.recorded[path];
    if (!k) return undefined;
    if (k.file) this.recorded[path] = { is: await this.load(k.file) };
    return clone(this.recorded[path].is);
  }

  /** The visitor changed something: kept, and shown by the lights. @param {any} [message]  For the live connection. */
  changed(message = null) {
    this.store.save();
    this.saved?.();
    this.relight();
    this.tell?.(message);
  }

  relight() {
    if (!this.lights) return;
    this.lights.accent = this.ledAccent();
    this.lights.album = SONG_COLOURS;
    this.lights.setScene(this.scene, this.state.quick);
  }

  /* ─── What it answers ─── */

  /**
   * Answers a request.
   * @param {string} method @param {string} address  The path with its query. @param {any} [body]
   * @returns {Promise<Answer>}
   */
  async answer(method, address, body) {
    await this.ready;
    const [path, query = ''] = address.split('?');
    try {
      for (const [m, pattern, run] of ROUTES) {
        const hit = m === method && pattern.exec(path);
        if (!hit) continue;
        const out = await run.call(this, { id: hit.slice(1).map(decodeURIComponent), q: new URLSearchParams(query), body: clone(body) ?? {} });
        // A file of another type has its text in `body`; an answer with a `type` field of its own (a theme) is JSON.
        return typeof out?.type === 'string' && typeof out.body === 'string' ? { status: 200, ...out } : { status: 200, body: out };
      }
      if (method !== 'GET') throw this.refuse();
      const known = this.recorded[path];
      if (known?.status) return { status: known.status, body: known.is };
      if (known) return { status: 200, body: await this.file(path) };
      this.unknown.push(address);
      return { status: 404, body: { error: this.notHere(), demo: true } };
    } catch (e) {
      // `demo`: the demo's own refusal, which a page says calmly, not as a fault.
      if (e instanceof Refused) {
        const own = e.message === this.notHere();
        return { status: e.status, body: { error: e.message, ...(own ? { demo: true } : {}) }, refused: method !== 'GET' && own };
      }
      throw e;
    }
  }

  refuse(status = 400, message = this.notHere()) { return new Refused(status, message); }

  /* ─── Lighting and profiles ─── */

  /** The profile of a name, or 404. @param {string} name */
  named(name) {
    const p = Object.hasOwn(this.state.profiles, name) ? this.state.profiles[name] : undefined;
    if (!p) throw this.refuse(404, `there is no profile named "${name}"`);
    return p;
  }

  /** A scene as the service gives it back: every layer's and reaction's fields filled in. @param {any} scene @param {any} [old]  Whose devices' and groups' effects stay when the new one doesn't say. */
  async whole(scene, old = {}) {
    const about = (await this.file('/api/effects')), usual = (/** @type {any[]} */ list, /** @type {any} */ e) => ({ ...(list.find((x) => x.kind === e?.type)?.example ?? {}), ...e });
    const layer = (/** @type {any} */ l) => ({ name: '', enabled: true, blend: 'normal', opacity: 1, devices: null, zones: null, ...l, effect: usual(about.effects, l.effect) });
    const stacks = (/** @type {any} */ of) => Object.fromEntries(Object.entries(of ?? {}).map(([id, s]) => [id, { over_linked: false, ...s, layers: (s.layers ?? []).map(layer), ...(s.below ? { below: s.below.map(layer) } : {}) }]));
    const groups = stacks(scene.groups ?? old.groups);
    return {
      layers: (scene.layers ?? []).map(layer),
      reactions: (scene.reactions ?? []).map((/** @type {any} */ r) => ({ enabled: true, devices: null, scale_by_value: false, ...r, effect: r.effect?.type === 'animation' ? r.effect : usual(about.reactions, r.effect) })),
      devices: stacks(scene.devices ?? old.devices),
      ...(Array.isArray(scene.game_effects) && scene.game_effects.length ? { game_effects: scene.game_effects.slice(0, 64) } : {}),
      ...(Object.keys(groups).length ? { groups } : {}),
    };
  }

  /** What a profile sets, by name (docs/develop/api/profiles.md, Profiles). @param {{ scene: any, fans: any, gpu: any }} p */
  summary({ scene, fans, gpu }) {
    const shown = (/** @type {any[]} */ list) => list.filter((l) => l.enabled !== false).map((l) => ({ name: l.name, effect: l.effect }));
    const own = [...Object.values(scene.devices ?? {}), ...Object.values(scene.groups ?? {})];
    return {
      layers: shown(scene.layers), own_layers: own.flatMap((s) => shown([...(s.below ?? []), ...s.layers])), own_devices: own.length, reactions: scene.reactions.length,
      fans: Object.values(fans).reduce((n, d) => n + Object.keys(d).length, 0), gpu: Object.keys(gpu).length,
    };
  }

  /** The profile that runs, for the live connection too. */
  running() {
    const name = this.state.selected;
    return { active: name, selected: name, auto: null, auto_index: null, paused: [], quick: this.state.quick };
  }

  profiles() {
    const all = Object.entries(this.state.profiles).sort(([a], [b]) => a.localeCompare(b, 'en', { sensitivity: 'base' }));
    return { ...this.running(), profiles: all.map(([name]) => name), summary: Object.fromEntries(all.map(([name, p]) => [name, this.summary(p)])) };
  }

  /** @param {string} name */
  activate(name) {
    this.named(name);
    this.state.selected = name;
    this.state.quick = null;
    this.changed();
  }

  /** @param {number} v */
  setBrightness(v) {
    if (v <= 0 && this.state.brightness > 0) this.state.before = this.state.brightness;
    this.state.brightness = Math.round(clamp(v, 0, 1) * 100) / 100;
    this.changed();
  }

  /** The effects of its own of a device or a group. @param {'devices' | 'groups'} kind @param {string} id */
  ownScene(kind, id) {
    const scene = this.scene[kind]?.[id];
    return { linked: !scene, scene: scene ?? null };
  }

  /** @param {'devices' | 'groups'} kind @param {string} id @param {any} stack  Null: linked again. */
  async setOwnScene(kind, id, stack) {
    const all = { ...(this.scene[kind] ?? {}) };
    if (stack) all[id] = stack; else delete all[id];
    this.profile.scene = await this.whole({ ...this.scene, [kind]: all });
    this.changed();
    return { ok: true };
  }

  /**
   * Lights off (`off`) or back on, as the service does: the effects stay, and with
   * nothing of its own left the device or group is linked again.
   * @param {'devices' | 'groups'} kind @param {string} id @param {boolean} off
   */
  lightsOwnScene(kind, id, off) {
    const now = this.scene[kind]?.[id];
    if (off) return this.setOwnScene(kind, id, { ...(now ?? { layers: [], over_linked: true }), off: true });
    if (!now) return { ok: true };
    const on = { ...now };
    delete on.off;
    const layers = [...(on.layers ?? []), ...(on.below ?? [])].length;
    const plain = on.over_linked && !layers && (on.linked_blend ?? 'normal') === 'normal' && num(on.linked_opacity, 1) >= 1;
    return this.setOwnScene(kind, id, plain || (!on.over_linked && !layers) ? null : on);
  }

  /** Something happened, in the game or because the visitor tries a reaction. @param {string} name @param {number} [value] @param {string | null} [text] */
  event(name, value = 1, text = null) {
    const entry = { at_s: Math.round((this.now() - this.readings.since) * 10) / 10, event: { name, value, text }, reactions: this.lights?.event(name, value) ?? 0 };
    this.happened = [...this.happened, entry].slice(-200);
    this.tell?.({ type: 'event', entry });
  }

  /* ─── Fans ─── */

  /** `GET /api/fans` with the settings now, without the values of the moment. */
  fans() {
    const d = this.recorded['/api/fans'].is, set = this.profile.fans;
    const channels = d.channels.map((/** @type {any} */ c) => {
      const config = this.state.fans[`${c.device}/${c.channel}`], own = set[c.device]?.[c.channel];
      const { profile, ...rest } = c;
      return { ...rest, config, label: config.label ?? null, ...(own ? { profile: { name: this.state.selected, set: own, config: { ...config, ...own } } } : {}) };
    });
    const curves = this.state.curves.map((c) => ({ ...c, channels: channels.filter((/** @type {any} */ x) => x.config.mode === 'curve' && x.config.curve === c.id).map((/** @type {any} */ x) => ({ device: x.device, channel: x.channel })) }));
    return { ...d, channels, curves, safety: this.state.safety };
  }

  /** The same with every speed and temperature. */
  fansNow() {
    const d = clone(this.fans()), t = this.now(), turning = this.readings.turn(t), signals = this.readings.signals(t);
    for (const [i, c] of d.channels.entries()) Object.assign(c, turning[i], c.gpu ? { gpu: { ...c.gpu, percent: Math.round(turning[i].duty ?? signals['gpu.fan'] ?? 30), auto: turning[i].duty === null } } : {});
    for (const s of d.sensors) s.value = signals[s.id] ?? null;
    return d;
  }

  /** @param {string} device @param {string} channel @param {any} fields */
  setFan(device, channel, fields) {
    const key = `${device}/${channel}`, c = this.recorded['/api/fans'].is.channels.find((/** @type {any} */ x) => x.device === device && x.channel === channel);
    if (!c) throw this.refuse(404, 'there is no such fan');
    const config = { ...this.state.fans[key] }, balanced = this.recorded['/api/fans'].is.presets.find((/** @type {any} */ p) => p.id === 'balanced' && p.kind === c.kind);
    const usual = /** @type {Record<string, any>} */ ({ ...FAN, duty: c.kind === 'pump' ? 70 : 50, points: balanced.points, mode: 'unmanaged', on_exit: c.kind === 'pump' ? 'duty' : 'hardware' });
    for (const [k, v] of Object.entries(fields)) {
      if (v !== null) config[k] = k === 'points' ? [...v].sort((/** @type {number[]} */ a, /** @type {number[]} */ b) => a[0] - b[0]) : v;
      else if (k in usual) config[k] = clone(usual[k]);
      else delete config[k];
    }
    if (config.label === '') config.label = null;
    this.state.fans[key] = config;
  }

  /** The channels that follow a curve: those listed, and no other. @param {string} id @param {{ device: string, channel: string }[] | undefined} channels */
  follow(id, channels) {
    if (!channels) return;
    for (const c of this.fans().channels) {
      const on = channels.some((x) => x.device === c.device && x.channel === c.channel), was = c.config.mode === 'curve' && c.config.curve === id;
      if (on) this.setFan(c.device, c.channel, { mode: 'curve', curve: id });
      else if (was) this.setFan(c.device, c.channel, { mode: 'unmanaged', curve: null });
    }
  }

  /** @param {any | null} old @param {any} fields */
  setCurve(old, { channels, ...fields }) {
    const taken = this.state.curves.map((c) => Number(c.id.slice(1)));
    const curve = { ...(old ?? { id: `c${Math.max(0, ...taken) + 1}`, name: `Curve ${this.state.curves.length + 1}`, sensors: ['cpu.temp'], combine: 'max', points: clone(this.recorded['/api/fans'].is.presets.find((/** @type {any} */ p) => p.id === 'balanced' && p.kind === 'fan').points), smooth: true, hysteresis: 2, response_s: 2 }), ...fields };
    curve.points = [...curve.points].sort((a, b) => a[0] - b[0]);
    this.state.curves = old ? this.state.curves.map((c) => (c === old ? curve : c)) : [...this.state.curves, curve];
    this.follow(curve.id, channels);
    this.changed();
    return this.fans().curves.find((/** @type {any} */ c) => c.id === curve.id);
  }

  /** The preset every fan Candela runs has. */
  cooling() {
    const run = this.fans().channels.filter((/** @type {any} */ c) => ['fixed', 'preset', 'curve'].includes(c.config.mode));
    const presets = new Set(run.map((/** @type {any} */ c) => (c.config.mode === 'preset' ? c.config.preset : 'custom')));
    return run.length ? (presets.size === 1 ? [...presets][0] : 'custom') : null;
  }

  /** @param {string} preset */
  setCooling(preset) {
    if (!COOLING.includes(preset)) throw this.refuse(422, 'unknown preset');
    for (const c of this.fans().channels) if (['fixed', 'preset', 'curve'].includes(c.config.mode)) this.setFan(c.device, c.channel, { mode: 'preset', preset });
    this.changed();
  }

  /* ─── Quick control ─── */

  /** `GET /api/quick`. @param {URLSearchParams} q */
  async quickControl(q) {
    const t = this.now(), signals = this.readings.signals(t), names = (q.get('sensors') ?? '').split(',').filter(Boolean);
    const known = names.length ? (await this.file('/api/quick/sensors')).sensors : [];
    return {
      lighting: this.state.brightness > 0, brightness: this.state.brightness, profile: this.state.selected, profiles: this.profiles().profiles, cooling: this.cooling(),
      cooling_profiles: this.recorded['/api/fans'].is.presets.filter((/** @type {any} */ p) => p.kind === 'fan' && COOLING.includes(p.id)).map(({ id, name }) => ({ id, name })),
      ...(names.length ? { sensors: names.map((name) => {
        const about = known.find((/** @type {any} */ s) => s.name === name);
        return { name, signal: name === 'coolant' ? 'aio.coolant_temp' : name, label: about?.label ?? name, value: signals[name] ?? null, unit: about?.unit ?? '', text: inWords(name, signals[name], about?.unit ?? '') };
      }) } : {}),
      ...(q.get('sound') === 'true' ? { sound: { volume: this.state.volume, song: SONG } } : {}),
    };
  }

  /** `GET /api/displays/brightness`. */
  async monitors() {
    const { displays } = await this.file('/api/displays');
    return { supported: true, monitors: displays.map((/** @type {any} */ d) => ({ id: d.id, name: d.name, hdr: d.hdr === true, level: this.state.monitors[d.id] ?? null, error: null })) };
  }

  /** `POST /api/quick`. @param {any} body */
  quickAction({ action, value, name, preset, on }) {
    const b = this.state.brightness, all = this.profiles().profiles, step = (/** @type {number} */ by) => all[(all.indexOf(this.state.selected) + by + all.length) % all.length];
    /** @type {Record<string, () => void>} */
    const run = {
      lighting_toggle: () => this.setBrightness(b > 0 ? 0 : this.state.before || 1),
      lighting_on: () => this.setBrightness(b > 0 ? b : this.state.before || 1),
      lighting_off: () => this.setBrightness(0),
      brightness_up: () => this.setBrightness((Math.floor(b * 10 + 1e-6) + 1) / 10),
      brightness_down: () => this.setBrightness(Math.max(0.05, (Math.ceil(b * 10 - 1e-6) - 1) / 10)),
      brightness: () => this.setBrightness(num(value, 1)),
      profile_next: () => this.activate(step(1)),
      profile_previous: () => this.activate(step(-1)),
      profile: () => this.activate(name),
      cooling: () => this.setCooling(preset),
      cooling_cycle: () => this.setCooling(COOLING[(COOLING.indexOf(this.cooling() ?? '') + 1) % COOLING.length]),
      volume: () => { this.state.volume = { ...this.state.volume, level: clamp(num(value), 0, 1) }; this.volumeAt = this.now(); this.changed(); },
      gpu_stock: () => { for (const { id } of this.recorded['/api/gpu'].is.gpus) reset(this, id); },
      mute: () => { this.state.volume = { ...this.state.volume, muted: on === true }; this.volumeAt = this.now(); this.changed(); },
    };
    if (!Object.hasOwn(run, action)) throw this.refuse();
    run[action]();
  }

  /* ─── Appearance ─── */

  /** The accent colour as the LEDs show it: the theme's, at full brightness and strongly coloured. */
  ledAccent() {
    const a = this.state.appearance, dark = a.mode === 'dark' || (a.mode !== 'light' && globalThis.matchMedia?.('(prefers-color-scheme: dark)').matches);
    const id = dark ? a.dark : a.light, theme = this.allThemes().find((/** @type {any} */ t) => t.id === id);
    if (a.accent === 'graphite') return '#ffffff';
    const hex = (a.accent === 'lighting' ? this.mainColour() : null) ?? a.parts?.[id]?.['candela.accent'] ?? theme?.colors['button.background'] ?? '#5b9bff';
    const v = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255), max = Math.max(...v), min = Math.min(...v);
    if (max - min < 0.08) return '#ffffff';
    return `#${v.map((x) => Math.round((((x - min) / (max - min)) * 0.85 + 0.15) * 255).toString(16).padStart(2, '0')).join('')}`;
  }

  /** The main colour of the lighting: that of the lowest layer that has one. @returns {string | null} */
  mainColour() {
    for (const { enabled, devices, accent, effect } of this.scene.layers) {
      if (enabled === false || devices || accent) continue;
      const c = effect.color ?? effect.colors?.[0];
      if (typeof c === 'string') return c;
    }
    return null;
  }

  appearance() { return { ...this.state.appearance, lighting: this.mainColour(), led_accent: this.ledAccent() }; }

  /** @param {any} fields */
  setAppearance({ parts, ...fields }) {
    const a = this.state.appearance;
    a.parts = Object.fromEntries(Object.entries({ ...a.parts, ...(parts ?? {}) }).filter(([, v]) => v !== null));
    Object.assign(a, fields);
    this.changed({ type: 'appearance', appearance: this.appearance() });
    return this.appearance();
  }

  /** Candela's own and the bundled themes, then the visitor's. @returns {any[]} */
  allThemes() { return [...(this.themes ?? []), ...(this.state.themes ?? []).map(({ css_text: _, ...t }) => t)]; }

  /**
   * `PUT /api/themes/{id}`: a theme of the visitor's, kept in this browser as the
   * service keeps it in a file.
   * @param {string} id @param {any} body
   */
  saveTheme(id, body) {
    if (!/^[a-z0-9-]{1,48}$/.test(id)) throw this.refuse(400, 'a theme’s id has lowercase letters, digits and -, at most 48');
    if ((this.themes ?? []).some((/** @type {any} */ t) => t.id === id)) throw this.refuse(403, 'Candela’s own and the bundled themes can’t be changed');
    const name = String(body?.name ?? '').trim();
    if (!name || name.length > 48) throw this.refuse(400, 'name: 1 to 48 characters');
    if (!body.colors || typeof body.colors !== 'object' || !Object.keys(body.colors).length) throw this.refuse(400, 'colors: 1 to 1000');
    const mine = (this.state.themes ??= []), theme = {
      id, origin: 'user', name, type: ['light', 'hc', 'hcLight'].includes(body.type) ? body.type : 'dark',
      ...(body.family ? { family: String(body.family) } : {}), ...(body.pair ? { pair: String(body.pair) } : {}),
      ...(Array.isArray(body.palette) ? { palette: body.palette } : {}), css: !!body.candela?.css, colors: { ...body.colors }, ...(body.candela?.css ? { css_text: String(body.candela.css) } : {}),
    };
    const at = mine.findIndex((/** @type {any} */ t) => t.id === id);
    if (at < 0 && mine.length >= 32) throw this.refuse(409, 'Candela keeps at most 32 themes of yours: delete one first');
    if (at < 0) mine.push(theme); else mine[at] = theme;
    this.changed({ type: 'themes' });
    const { css_text: _, ...listed } = theme;
    return listed;
  }

  /** `DELETE /api/themes/{id}`. @param {string} id */
  deleteTheme(id) {
    if ((this.themes ?? []).some((/** @type {any} */ t) => t.id === id)) throw this.refuse(403, 'Candela’s own and the bundled themes can’t be deleted');
    const mine = this.state.themes ?? [];
    if (!mine.some((/** @type {any} */ t) => t.id === id)) throw this.refuse(404, 'there is no such theme');
    this.state.themes = mine.filter((/** @type {any} */ t) => t.id !== id);
    const a = this.state.appearance;
    if (a.light === id) a.light = 'candela-light';
    if (a.dark === id) a.dark = 'candela-dark';
    if (a.parts) delete a.parts[id];
    this.changed({ type: 'themes' });
    return { deleted: id };
  }

  /** `GET /api/settings`. */
  async settings() { return { ...merged(await this.file('/api/settings'), this.state.settings), brightness: this.state.brightness }; }

  /** @param {any} fields */
  setSettings(fields) {
    this.state.settings = merged(this.state.settings, fields);
    this.changed();
  }

  /* ─── LCD screens ─── */

  /** A screen as it is now. @param {any} lcd  As recorded. */
  screen(lcd) {
    const settings = this.state.screens[lcd.id], signals = this.readings.signals(this.now());
    const slots = settings.mode === 'hardware_monitor' ? (settings.hw_monitor?.slots ?? []) : [];
    return {
      ...lcd, settings, mode_now: settings.mode,
      status: { ...lcd.status, mode: settings.mode, lighting: this.litNow(lcd, settings), readings: lcd.device?.id === 'virtual:aio' ? Object.fromEntries(['aio.coolant_temp', 'aio.fan_rpm', 'aio.pump_rpm'].map((n) => [n, signals[n]])) : {},
        slots: slots.map((/** @type {any} */ s) => ({ ...s, value: s.value.replace(/\{([^{}:]+)(?::(\d))?\}/g, (/** @type {string} */ _, /** @type {string} */ n, /** @type {string} */ d) => signals[n]?.toFixed(Number(d ?? 0)) ?? '--') })) },
    };
  }

  /** What a dashboard shows of the lighting now (lib/lcd-lighting.js), or null. @param {any} lcd @param {any} settings @param {any} [layout] */
  litNow(lcd, settings, layout) {
    const set = settings.mode === 'dashboard' && isObj(settings.lighting) ? settings.lighting : null;
    if (!set) return null;
    layout ??= typeof settings.layout === 'string' ? this.recorded['/api/lcd/presets']?.is?.presets?.find((/** @type {any} */ p) => p.id === settings.layout)?.layout : settings.layout;
    return lightingNow(layout ?? {}, demoLights(this.lights, String(set.from ?? 'own'), lcd.device?.id), set, { width: lcd.info.width, height: lcd.info.height });
  }

  /** @param {string} id */
  lcd(id) {
    const lcd = this.recorded['/api/lcds'].is.find((/** @type {any} */ l) => l.id === id);
    if (!lcd) throw this.refuse(404, 'there is no such screen');
    return this.screen(lcd);
  }

  /** The picture on a screen. @param {string} id @returns {Promise<Answer>} */
  async picture(id) {
    const { info, settings, device } = this.lcd(id), t = this.now(), size = { width: info.width, height: info.height, round: info.shape === 'round' };
    let layout = settings.layout;
    if (settings.mode === 'hardware_monitor') layout = monitorLayout(settings.hw_monitor, size);
    else if (typeof layout === 'string') layout = (await this.file('/api/lcd/presets')).presets.find((/** @type {any} */ p) => p.id === layout)?.layout;
    if (settings.mode === 'off' || settings.mode === 'idle') layout = { background: { type: 'solid', color: '#000000' }, elements: [] };
    if (!layout) throw this.refuse(404);
    return { status: 200, type: 'image/svg+xml', headers: { ETag: `"${Math.floor(t * 30)}-${JSON.stringify(settings).length}"` }, body: drawLayout(layout, size, this.readings.drawn(t), new Date(t * 1000), this.litNow({ info, device }, settings, layout)) };
  }

  /* ─── On-screen display ─── */

  /** `GET /api/osd`: War Thunder is in front. */
  async osd() {
    const d = await this.file('/api/osd'), t = this.now(), fps = frameRate(t), { enabled, hotkey } = this.state.osd, preview = this.osdPreview && this.osdPreview.until > t ? Math.ceil(this.osdPreview.until - t) : null;
    Object.assign(d.frame_rate, { source: 'etw', etw: 'running', measuring: true, process: GAME, fps: Math.round(fps * 10) / 10, frame_time_ms: Math.round(10000 / fps) / 10, lows: { low_1: round(fps * 0.72, 0.1), low_01: round(fps * 0.58, 0.1), frames: Math.round(fps * 10) } });
    const layers = enabled && !this.osdHidden || preview ? this.state.osd.layers.filter((/** @type {any} */ l) => l.enabled).map((/** @type {any} */ l) => l.id) : [];
    Object.assign(d.status, { running: enabled || preview !== null, shown: layers.length > 0, layers, hidden_by_hotkey: enabled && this.osdHidden, preview_s: preview, hotkey: enabled && hotkey ? hotkey : null });
    return { ...d, settings: this.state.osd, foreground: { process: GAME, fullscreen: true }, signals: this.catalog.filter((/** @type {any} */ x) => x.name.startsWith('game.')) };
  }

  /** The same with every signal, whose units the pictures need. */
  async osdToDraw() { return { ...await this.osd(), signals: this.catalog }; }

  /** The picture of a layer or a group. @param {'layers' | 'groups'} kind @param {string} id @param {URLSearchParams} q @returns {Promise<Answer>} */
  async overlay(kind, id, q) {
    const osd = await this.osdToDraw(), of = osd.settings[kind].find((/** @type {any} */ x) => x.id === id), t = this.now(), scale = clamp(num(Number(q.get('scale') ?? 1), 1), 0.25, 4), program = q.get('program');
    if (!of) throw this.refuse(404, `there is no ${kind === 'layers' ? 'layer' : 'group'} "${id}"`);
    const now = { song: SONG, volume: this.state.volume }, values = this.readings.signals(t);
    const p = kind === 'layers' ? layerPicture(of, osd, values, t, now, scale) : groupPicture(of, osd, values, t, now, scale, program === null ? undefined : program === '-' ? '' : program);
    return { status: 200, type: 'image/svg+xml', headers: { 'X-Candela-Size': p.size, 'X-Candela-Parts': p.parts }, body: p.svg };
  }

  /**
   * What the display shows at the moment over everything: every layer that is on for a few
   * seconds after "Show on screen", and while it is on those that have something to show.
   * @param {{ width: number, height: number }} screen
   */
  async overlays(screen) {
    const t = this.now(), preview = this.osdPreview && this.osdPreview.until > t ? this.osdPreview : null;
    const osd = await this.osdToDraw(), said = this.said && this.said.until > t ? this.said.text : null, now = { song: SONG, volume: this.state.volume }, on = this.state.osd.enabled && !this.osdHidden;
    const values = this.readings.signals(t), cards = said ? [noteCard(osd, said, screen)] : [];
    if (!preview && !on) return cards;
    const alerts = live(this).active.filter((/** @type {any} */ a) => a.notify);
    const has = (/** @type {any} */ l) => (l.kind === 'metrics' || (l.kind === 'notifications' ? l.alerts !== false && alerts.length > 0 : l.show === 'always' || (l.kind === 'volume' && t - this.volumeAt < l.seconds)));
    return [...onScreen(osd, values, t, preview ? now : { ...now, alerts }, screen, preview ? { program: preview.program } : { program: GAME, only: has }), ...cards];
  }

  /* ─── Readings ─── */

  /** Loudness meters, moving with the song the lights hear. @param {number} level  As recorded. @param {number} which */
  meter(level, which) { return level ? Math.round(clamp(level * (0.55 + 0.6 * soundAt(this.now() + which * 0.31)['audio.level']), 0, 1) * 100) / 100 : level; }

  /** The range since the count began of a signal. @param {any} s @param {Record<string, any>} ranges @param {string} name */
  ranged(s, ranges, name) { return ranges[name] ? { ...s, min: ranges[name].min, max: ranges[name].max } : s; }

  async signals() {
    const d = await this.file('/api/signals'), t = this.now(), ranges = this.readings.ranges(t);
    return { ...d, signals: { ...d.signals, ...this.readings.signals(t) }, sensors: d.sensors.map((/** @type {any} */ s) => this.ranged(s, ranges, s.name)) };
  }

  async sensors() {
    const d = await this.file('/api/sensors'), t = this.now(), now = this.readings.all(t), ranges = this.readings.ranges(t);
    for (const r of d.readings) Object.assign(r, { value: now[r.id] ?? r.value }, ranges[`sensor:${r.id}`]);
    for (const p of d.parts) if (p.power) movePower(p.power, now);
    return d;
  }

  /** `GET /api/gpu`: the graphics cards, moving, with what is set on them. */
  async gpus() {
    const d = await this.file('/api/gpu'), t = this.now(), now = this.readings.all(t);
    for (const g of d.gpus) moveCard(g, now, t);
    return cardsOf(this, d);
  }

  /** The status line of every page. */
  async status() {
    const d = await this.file('/api/status');
    watch(this);
    return { ...d, optional_modules: [...d.optional_modules, 'capture'], alerts: live(this), active_profile: this.state.selected, brightness: this.state.brightness, uptime_s: Math.round(this.now() - this.readings.since) };
  }

  /** The once-a-second message of the live connection. @param {number} dt  Seconds since the last one. */
  async live(dt) {
    const t = this.now(), devices = await this.file('/api/devices');
    for (const name of [...battle(t - dt, t), ...matchEvents(t - dt, t), ...makerEvents(t - dt, t)]) this.event(name);
    watch(this);
    const fps = (/** @type {number} */ i) => 60 + 0.4 * Math.sin(t / 3 + i);
    return {
      type: 'status', fps: Math.round(fps(0) * 10) / 10, render_ms: 0.1, idle: false,
      devices: devices.map((/** @type {any} */ d, /** @type {number} */ i) => ({ id: d.id, status: { ...d.status, fps: d.status.fps ? Math.round(fps(i) * 10) / 10 : d.status.fps }, held: d.held, handed_back: false, plays: d.still?.plays ?? null })),
      album: SONG_COLOURS, screens_handed_back: [], profile: this.running(), alerts: live(this),
      fans: this.readings.turn(t, dt).map(({ device, channel, rpm, duty, state }) => ({ device, channel, rpm, duty, state })),
    };
  }
}
