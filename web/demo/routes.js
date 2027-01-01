// @ts-check
// The requests the demo's service answers with more than what was recorded
// (service.js runs them): the moving values, and the changes a visitor can make.

import { clamp, num } from '../js/lib/util.js';
import { flying } from './game.js';
import { alerts, cancel, setAlert } from './alerts.js';
import { testReading } from './graphics.js';
import { check, hotkeys, setHotkey } from './hotkeys.js';
import { changedSettings } from './overlay.js';
import { inWords } from './readings.js';
import { effects, listeners, programs, setEffects, setPlugin, setProgram } from './sound.js';
import { applyPreset, change, reset, setPreset, settle } from './tuning.js';
import { GAME_EFFECT_ROUTES } from './animations.js';

/** @typedef {import('./service.js').DemoService} DemoService */
/** @typedef {import('./service.js').Request} Request */

/** The settings a visitor can change; the others are the PC's (start, network, updates, sensors). */
const SETTINGS = ['brightness', 'fps', 'profile_fade_ms', 'hold_in_games', 'games'];
const GAMES = ['auto_profiles', 'corsair', 'steelseries', 'asus'];

/** The names of a device's, a profile's or a fan's own address. */
const at = (/** @type {string} */ path) => new RegExp(`^${path.replaceAll('{}', '([^/]+)')}$`);

/** What isn't answered from the recording alone. @type {[string, RegExp, (this: DemoService, r: Request) => any][]} */
export const ROUTES = [
  ...GAME_EFFECT_ROUTES,
  ['GET', at('/api/status'), function () { return this.status(); }],
  ['GET', at('/api/scene'), function () { return this.scene; }],
  ['PUT', at('/api/scene'), async function ({ body }) { this.profile.scene = await this.whole(body, this.scene); this.changed(); return { ok: true }; }],
  ['GET', at('/api/scene/clock'), function () { return { speed: this.lights?.speed ?? 1 }; }],
  ['PUT', at('/api/scene/clock'), function ({ body }) { if (this.lights) this.lights.speed = clamp(num(body.speed, 1), 0, 1); return { speed: this.lights?.speed, hold_s: 180 }; }],
  ['GET', at('/api/devices/{}/scene'), function ({ id }) { return this.ownScene('devices', id[0]); }],
  ['PUT', at('/api/devices/{}/scene'), function ({ id, body }) { return this.setOwnScene('devices', id[0], body); }],
  ['PATCH', at('/api/devices/{}/scene'), function ({ id, body }) { return this.lightsOwnScene('devices', id[0], !!body?.off); }],
  ['DELETE', at('/api/devices/{}/scene'), function ({ id }) { return this.setOwnScene('devices', id[0], null); }],
  ['GET', at('/api/groups/{}/scene'), function ({ id }) { return this.ownScene('groups', id[0]); }],
  ['PUT', at('/api/groups/{}/scene'), function ({ id, body }) { return this.setOwnScene('groups', id[0], body); }],
  ['PATCH', at('/api/groups/{}/scene'), function ({ id, body }) { return this.lightsOwnScene('groups', id[0], !!body?.off); }],
  ['DELETE', at('/api/groups/{}/scene'), function ({ id }) { return this.setOwnScene('groups', id[0], null); }],
  ['GET', at('/api/groups'), async function () {
    return (await this.file('/api/groups')).map((/** @type {any} */ g) => ({ ...g, linked: !this.scene.groups?.[g.id], members: g.members.map((/** @type {any} */ m) => ({ ...m, own: !!this.scene.devices?.[m.id] })) }));
  }],
  ['GET', at('/api/devices'), async function () { return (await this.file('/api/devices')).map((/** @type {any} */ d) => ({ ...d, linked: !this.scene.devices?.[d.id] })); }],
  ['POST', at('/api/devices/{}/highlight'), function ({ id, body }) { this.lights?.highlight(id[0], body); return { ok: true }; }],
  ['GET', at('/api/lighting/quick'), function () { return { quick: this.state.quick, profile: this.state.selected }; }],
  ['PUT', at('/api/lighting/quick'), async function ({ body }) {
    const [layer] = (await this.whole({ layers: [{ effect: body.effect }] })).layers;
    this.state.quick = { name: body.name ?? '', effect: layer.effect, accent: body.accent === true };
    this.changed();
    return { quick: this.state.quick, profile: this.state.selected };
  }],
  ['DELETE', at('/api/lighting/quick'), function () { this.state.quick = null; this.changed(); return { quick: null, profile: this.state.selected }; }],
  ['GET', at('/api/lighting/library'), function () { return this.state.library; }],
  ['PUT', at('/api/lighting/library'), function ({ body }) { this.state.library = { looks: body.looks ?? [], palettes: body.palettes ?? [] }; this.changed(); return this.state.library; }],
  ['POST', at('/api/events'), function ({ body }) { this.event(String(body.name), num(body.value, 1), body.text ?? null); return { queued: true }; }],
  // What a measurement of the service on a PC like this one says (docs/develop/api/status.md).
  ['GET', at('/api/diagnostics/threads'), function ({ q }) {
    const now = this.now(), used = (/** @type {string} */ name, /** @type {number} */ pct, threads = 1) => ({ name, threads, cpu_pct: Math.round(pct * (1 + 0.2 * Math.sin(now + pct * 40)) * 100) / 100 });
    const threads = [used('render', 1.4), used('lcd-Virtual AIO', 0.9), used('sensors', 0.6), used('tokio-rt-worker', 0.4, 4)];
    return { window_s: num(Number(q.get('ms')), 1000) / 1000, cores: 16, cpu_pct: Math.round(threads.reduce((a, t) => a + t.cpu_pct, 0) * 100) / 100, memory_bytes: 74_400_000, threads };
  }],
  ['GET', at('/api/games'), async function () {
    const d = await this.file('/api/games');
    for (const g of d.games) flying(g, this.now());
    return { ...d, recent_events: this.happened };
  }],
  ['GET', at('/api/adapters'), async function () {
    const d = await this.file('/api/adapters');
    for (const g of d.adapters) flying(g, this.now());
    return d;
  }],

  ['GET', at('/api/profiles'), function () { return this.profiles(); }],
  ['GET', at('/api/profiles/{}'), function ({ id }) { return this.named(id[0]).scene; }],
  ['PUT', at('/api/profiles/{}'), async function ({ id, body }) {
    const old = this.state.profiles[id[0]], scene = await this.whole(body);
    // Its fans, presets, monitors and mice stay as they were.
    this.state.profiles[id[0]] = { ...old, scene, fans: old?.fans ?? {}, gpu: old?.gpu ?? {} };
    this.changed();
    return { ok: true };
  }],
  ['DELETE', at('/api/profiles/{}'), function ({ id }) {
    this.named(id[0]);
    if (id[0] === this.state.selected) throw this.refuse(400, 'the active profile can’t be deleted: switch to another one first');
    delete this.state.profiles[id[0]];
    this.changed();
    return { ok: true };
  }],
  ['POST', at('/api/profiles/{}/activate'), function ({ id }) { this.activate(id[0]); return { ok: true, active: id[0] }; }],
  ['POST', at('/api/profiles/{}/rename'), function ({ id, body }) {
    const to = String(body.to ?? '').trim(), p = this.named(id[0]);
    if (!to || to.length > 64) throw this.refuse(400, 'a profile’s name has 1 to 64 characters');
    if (to !== id[0] && Object.hasOwn(this.state.profiles, to)) throw this.refuse(409, `a profile named "${to}" exists`);
    delete this.state.profiles[id[0]];
    this.state.profiles[to] = p;
    if (this.state.selected === id[0]) this.state.selected = to;
    this.changed();
    return { ok: true, name: to };
  }],
  ['POST', at('/api/profiles/{}/duplicate'), function ({ id, body }) {
    const to = String(body.to ?? '').trim(), p = this.named(id[0]);
    if (!to || to.length > 64) throw this.refuse(400, 'a profile’s name has 1 to 64 characters');
    if (Object.hasOwn(this.state.profiles, to)) throw this.refuse(409, `a profile named "${to}" exists`);
    this.state.profiles[to] = structuredClone(p);
    this.changed();
    return { ok: true, name: to };
  }],
  ['GET', at('/api/profiles/{}/settings'), function ({ id }) { return profileSettings(this, id[0]); }],
  ['PUT', at('/api/profiles/{}/settings'), function ({ id, body }) {
    const p = this.named(id[0]);
    // Which preset a graphics card gets is GPU tuning.
    if (body.gpu && JSON.stringify(body.gpu) !== JSON.stringify(p.gpu)) throw this.refuse();
    if (body.fans) p.fans = body.fans;
    // The monitors and mice it sets are kept, as the service keeps them.
    if (body.displays) p.displays = body.displays;
    if (body.devices) p.devices = body.devices;
    this.changed();
    return profileSettings(this, id[0]);
  }],

  ['GET', at('/api/fans'), function () { return this.fansNow(); }],
  ['GET', at('/api/fans/safety'), function () { return this.state.safety; }],
  ['PUT', at('/api/fans/safety'), async function ({ body }) {
    const usual = await this.file('/api/fans/safety');
    for (const [k, v] of Object.entries(body)) this.state.safety[k] = v ?? usual[k];
    this.changed();
    return this.state.safety;
  }],
  ['POST', at('/api/fans/curves'), function ({ body }) { return this.setCurve(null, body); }],
  ['PUT', at('/api/fans/curves/{}'), function ({ id, body }) {
    const curve = this.state.curves.find((c) => c.id === id[0]);
    if (!curve) throw this.refuse(404, 'there is no such curve');
    return this.setCurve(curve, body);
  }],
  ['DELETE', at('/api/fans/curves/{}'), function ({ id, q }) {
    const follows = this.fans().curves.find((/** @type {any} */ c) => c.id === id[0])?.channels ?? [];
    if (follows.length && q.get('release') !== 'true') throw this.refuse(400, 'fans still follow this curve');
    this.follow(id[0], []);
    this.state.curves = this.state.curves.filter((c) => c.id !== id[0]);
    this.changed();
    return { ok: true, released: follows.length };
  }],
  ['PUT', at('/api/fans/{}/{}'), function ({ id, body }) {
    this.setFan(id[0], id[1], body);
    this.changed();
    return this.fansNow().channels.find((/** @type {any} */ c) => c.device === id[0] && c.channel === id[1]);
  }],

  ['GET', at('/api/displays/brightness'), function () { return this.monitors(); }],
  ['PUT', at('/api/displays/brightness'), function ({ body }) {
    const level = clamp(num(body.level, 50), 0, 100), all = this.state.monitors;
    for (const id of Object.keys(all)) if (body.id === undefined || body.id === id) all[id] = level;
    this.changed();
    return this.monitors();
  }],

  ['GET', at('/api/quick'), function ({ q }) { return this.quickControl(q); }],
  ['POST', at('/api/quick'), function ({ body }) { this.quickAction(body); return this.quickControl(new URLSearchParams()); }],
  ['GET', at('/api/quick/sensors'), async function () {
    const d = await this.file('/api/quick/sensors'), signals = this.readings.signals(this.now());
    for (const s of d.sensors) s.text = inWords(s.name, signals[s.name], s.unit);
    return d;
  }],

  ['GET', at('/api/appearance'), function () { return this.appearance(); }],
  ['PUT', at('/api/appearance'), function ({ body }) { return this.setAppearance(body); }],
  ['POST', at('/api/appearance/reset'), async function () {
    const a = await this.file('/api/appearance'), { parts, ...keep } = this.state.appearance;
    delete parts[a.light];
    delete parts[a.dark];
    return this.setAppearance({ ...keep, mode: a.mode, light: a.light, dark: a.dark, accent: a.accent, custom_css: false, parts });
  }],
  ['GET', at('/api/themes'), async function () { return { ...(await this.file('/api/themes')), themes: this.allThemes() }; }],
  ['GET', at('/api/themes/{}'), function ({ id }) {
    const theme = this.allThemes().find((/** @type {any} */ t) => t.id === id[0]);
    if (!theme) throw this.refuse(404, 'there is no such theme');
    return theme;
  }],
  ['GET', at('/api/themes/{}/css'), function ({ id }) {
    const mine = (this.state.themes ?? []).find((/** @type {any} */ t) => t.id === id[0]);
    if (!mine?.css_text) throw this.refuse(404, 'this theme has no custom CSS');
    return { type: 'text/css; charset=utf-8', body: mine.css_text };
  }],
  ['PUT', at('/api/themes/{}'), function ({ id, body }) { return this.saveTheme(id[0], body); }],
  ['DELETE', at('/api/themes/{}'), function ({ id }) { return this.deleteTheme(id[0]); }],
  ['GET', at('/api/dashboards'), async function () { return { ...(await this.file('/api/dashboards')), dashboards: this.state.dashboards }; }],
  ['PUT', at('/api/dashboards'), async function ({ body }) {
    const kept = this.state.dashboards, list = (body.dashboards ?? []).map((/** @type {any} */ d) => ({ ...(d.layout ? {} : (({ layout, pc, columns }) => ({ ...(layout && { layout }), ...(pc && { pc }), ...(columns && { columns }) }))(kept.find((k) => k.id === d.id) ?? {})), sections: [], ...d }));
    const overview = list.find((/** @type {any} */ d) => d.id === 'overview') ?? { id: 'overview', name: 'Overview', auto: true, sections: [] };
    this.state.dashboards = [overview, ...list.filter((/** @type {any} */ d) => d !== overview)];
    this.changed({ type: 'dashboards' });
    return { ...(await this.file('/api/dashboards')), dashboards: this.state.dashboards };
  }],

  ['GET', at('/api/settings'), function () { return this.settings(); }],
  ['PATCH', at('/api/settings'), async function ({ body }) {
    if (Object.keys(body).some((k) => !SETTINGS.includes(k)) || Object.keys(body.games ?? {}).some((k) => !GAMES.includes(k))) throw this.refuse();
    const { brightness, ...rest } = body;
    this.setSettings(rest);
    if (brightness !== undefined) this.setBrightness(num(brightness, 1));
    return this.settings();
  }],

  ['GET', at('/api/lcds'), function () { return this.recorded['/api/lcds'].is.map((/** @type {any} */ l) => this.screen(l)); }],
  ['GET', at('/api/lcds/{}'), function ({ id }) { return this.lcd(id[0]); }],
  ['PATCH', at('/api/lcds/{}'), function ({ id, body }) {
    const lcd = this.lcd(id[0]), first = this.recorded['/api/lcds'].is.find((/** @type {any} */ l) => l.id === id[0]).settings;
    if (Object.keys(body).some((k) => !(k in first))) throw this.refuse();
    this.state.screens[id[0]] = { ...lcd.settings, ...Object.fromEntries(Object.entries(body).map(([k, v]) => [k, v ?? first[k]])) };
    this.changed();
    return this.lcd(id[0]);
  }],
  ['GET', at('/api/lcds/{}/preview'), function ({ id }) { return this.picture(id[0]); }],
  ['POST', at('/api/lcd/layout/check'), function ({ body }) { return { ok: true, error: null, warnings: [], bindings: [], missing_signals: [], missing_pictures: [], elements: body.layout?.elements?.length ?? 0, preset: typeof body.layout === 'string' ? body.layout : null }; }],

  ['GET', at('/api/osd/layers/{}/picture'), function ({ id, q }) { return this.overlay('layers', id[0], q); }],
  ['GET', at('/api/osd/groups/{}/picture'), function ({ id, q }) { return this.overlay('groups', id[0], q); }],
  ['GET', at('/api/osd'), function () { return this.osd(); }],
  ['PUT', at('/api/osd'), function ({ body }) {
    this.state.osd = changedSettings(this.state.osd, this.recorded['/api/osd'].is.settings, body, (message) => this.refuse(400, message));
    if ('enabled' in body) this.osdHidden = false;
    this.changed();
    return this.osd();
  }],
  ['POST', at('/api/osd/preview'), function ({ body }) {
    const seconds = clamp(num(body.seconds, 6), 1, 30), program = body.program ?? null;
    this.osdPreview = { until: this.now() + seconds, program: program === '-' ? '' : program ?? undefined };
    return { ok: true, seconds, program };
  }],
  ['GET', at('/api/licences/{}'), function () { return { text: 'Candela’s packages have the licence texts here.' }; }],
  ['GET', at('/api/log'), function () { return { lines: [], status: null }; }],
  ['GET', at('/api/audio/devices'), async function () {
    const d = await this.file('/api/audio/devices');
    for (const [i, k] of Object.keys(d.levels).entries()) d.levels[k] = this.meter(d.levels[k], i);
    return d;
  }],
  ['GET', at('/api/audio/apps'), function () { return programs(this); }],
  ['PATCH', at('/api/audio/apps/{}'), function ({ id, body }) { return setProgram(this, id[0], body); }],
  ['GET', at('/api/micfx'), function () { return effects(this); }],
  ['PATCH', at('/api/micfx'), function ({ body }) { return setEffects(this, body); }],
  ['POST', at('/api/micfx/plugin'), function ({ body }) { return setPlugin(this, body); }],
  ['GET', at('/api/micfx/listeners'), function ({ q }) { return listeners(this, q.get('microphone')); }],

  ['GET', at('/api/signals'), function () { return this.signals(); }],
  ['GET', at('/api/sensors'), function () { return this.sensors(); }],
  ['POST', at('/api/sensors/reset'), function () { this.readings.since = this.now(); return { ok: true }; }],
  ['GET', at('/api/history'), async function ({ q }) {
    const known = (await this.file('/api/history/readings')).readings;
    return this.readings.history(q, this.now(), (name) => { const r = known.find((/** @type {any} */ x) => x.name === name); return name === 'game.fps' ? { label: 'Frame rate', unit: 'fps' } : { label: r?.label ?? name, unit: r?.unit ?? '' }; });
  }],
  ['GET', at('/api/sessions'), function ({ q }) {
    const of = q.get('game'), sessions = this.sessions.all(this.now()).filter((s) => !of || s.game === of).slice(0, Number(q.get('limit')) || 1000);
    return { enabled: true, error: null, sessions, most: 1000, days: 730, frames: { supported: true, measured: true, problem: null } };
  }],
  ['GET', at('/api/sessions/{}'), function ({ id }) {
    const all = this.sessions.all(this.now()), i = all.findIndex((s) => s.id === id[0]);
    if (i < 0) throw this.refuse(404, 'no such record');
    return { session: all[i], previous: all[i + 1] ?? null, frames: { supported: true, measured: true, problem: null } };
  }],
  ['GET', at('/api/history/events'), function ({ q }) { return this.readings.events(q, this.now()); }],
  ['GET', at('/api/gpu'), function () { return this.gpus(); }],
  ['PUT', at('/api/gpu'), function ({ body }) {
    if ('apply_at_start' in body) this.state.gpu.at_start = body.apply_at_start === true;
    if ('apply_after_sleep' in body) this.state.gpu.after_sleep = body.apply_after_sleep === true;
    this.changed();
    return this.gpus();
  }],
  ['POST', at('/api/gpu/stock'), async function () {
    for (const { id } of this.recorded['/api/gpu'].is.gpus) await reset(this, id);
    return { ok: true, cards: [] };
  }],
  ['PUT', at('/api/gpu/{}'), function ({ id, body }) { return change(this, id[0], body); }],
  ['POST', at('/api/gpu/{}/keep'), function ({ id }) { return settle(this, id[0], true); }],
  ['POST', at('/api/gpu/{}/revert'), function ({ id }) { return settle(this, id[0], false); }],
  ['POST', at('/api/gpu/{}/reset'), function ({ id }) { return reset(this, id[0]); }],
  ['POST', at('/api/gpu/{}/presets'), function ({ id, body }) { return setPreset(this, id[0], null, body); }],
  ['PUT', at('/api/gpu/{}/presets/{}'), function ({ id, body }) { return setPreset(this, id[0], id[1], body); }],
  ['DELETE', at('/api/gpu/{}/presets/{}'), function ({ id }) { return setPreset(this, id[0], id[1], null); }],
  ['POST', at('/api/gpu/{}/presets/{}/apply'), function ({ id, body }) { return applyPreset(this, id[0], id[1], body); }],

  ['GET', at('/api/hotkeys'), function () { return hotkeys(this); }],
  ['POST', at('/api/hotkeys'), function ({ body }) { return setHotkey(this, null, body); }],
  ['PATCH', at('/api/hotkeys'), function ({ body }) { this.state.hotkeys.note = body.note !== false; this.changed(); return hotkeys(this); }],
  ['POST', at('/api/hotkeys/check'), function ({ body }) { return check(this, body); }],
  ['POST', at('/api/hotkeys/pause'), function ({ body }) { this.hotkeysRest = this.now() + num(body.seconds); return { ok: true }; }],
  // No keyboard here has keys of its own to tell of.
  ['POST', at('/api/hotkeys/heard'), async function ({ body }) { await new Promise((r) => setTimeout(r, Math.min(60, num(body.seconds)) * 1000)); return { key: null }; }],
  ['PATCH', at('/api/hotkeys/{}'), function ({ id, body }) { return setHotkey(this, id[0], body); }],
  ['DELETE', at('/api/hotkeys/{}'), function ({ id }) { return setHotkey(this, id[0], null); }],

  ['GET', at('/api/modules'), async function () {
    const d = await this.file('/api/modules');
    for (const m of d.modules) if (m.id === 'capture') m.installed = true;
    return d;
  }],
  ['GET', at('/api/capture/status'), function () { return this.capture.status(); }],
  ['GET', at('/api/capture/devices'), function () { return this.capture.devices(); }],
  ['POST', at('/api/capture/start'), function ({ body }) { return this.capture.start(this, body); }],
  ['POST', at('/api/capture/step'), function ({ body }) { return this.capture.step(this, body); }],
  ['POST', at('/api/capture/stop'), function () { return this.capture.stop(this); }],
  ['GET', at('/api/capture/sessions'), function () { return this.capture.sessions(); }],
  ['GET', at('/api/capture/sessions/{}'), function ({ id, q }) { return this.capture.session(this, id[0], q); }],
  ['DELETE', at('/api/capture/sessions/{}'), function ({ id }) { return this.capture.remove(this, id[0]); }],

  ['GET', at('/api/alerts'), async function () { return alerts(this, await this.file('/api/alerts')); }],
  ['POST', at('/api/alerts'), function ({ body }) { return setAlert(this, null, body); }],
  ['POST', at('/api/alerts/cancel'), function () { return cancel(this); }],
  ['PUT', at('/api/alerts/{}'), function ({ id, body }) { return setAlert(this, id[0], body); }],
  ['DELETE', at('/api/alerts/{}'), function ({ id }) { return setAlert(this, id[0], null); }],
  ['GET', at('/api/gpu-test'), async function () {
    const d = await this.file('/api/gpu-test'), { gpus } = await this.gpus();
    for (const c of d.cards) if (c.reading) c.reading = testReading(gpus.find((/** @type {any} */ g) => g.id === c.id));
    return d;
  }],
];

/** `GET /api/profiles/{name}/settings` in the demo. @param {any} s @param {string} name */
function profileSettings(s, name) {
  const { fans, gpu, displays = {}, devices = {} } = s.named(name);
  return { fans, gpu, displays, devices, active: name === s.state.selected, gpu_status: {}, display_status: {}, device_status: {} };
}
