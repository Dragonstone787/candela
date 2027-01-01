// The pretend service of the Game lighting tests (game-lighting.test.js): `GET
// /api/chroma` as a Windows PC answers it, with the six sources in states a test
// chooses, and `PATCH /api/settings`, the library and the test pattern changing
// what it answers next, as the real service does. What the page sent is kept.
import { reply } from './harness.js';
import { pretend } from './site-service.js';

const WIN = 'C:\\Windows';
const GHUB = 'C:\\Program Files\\LGHUB\\sdks\\sdk_legacy_led_x64.dll';

/** The files each library has in Windows' folders: 64-bit, 32-bit. @type {Record<string, [string, string]>} */
const NAMES = {
  razer: ['RzChromaSDK64.dll', 'RzChromaSDK.dll'],
  logitech: ['CandelaLogitechLed.dll', 'CandelaLogitechLed.dll'],
  lightfx: ['LightFX.dll', 'LightFX.dll'],
};
const BITS = /** @type {const} */ (['x64', 'x86']);
const path = (/** @type {'x64' | 'x86'} */ bits, /** @type {string} */ name) => `${WIN}\\${bits === 'x64' ? 'system32' : 'SysWOW64'}\\${name}`;

/** A source's two library files, in these states (one for both, or the 64-bit and the 32-bit one's). @param {string} source @param {string} x64 @param {string} [x86] */
export const files = (source, x64, x86 = x64) => BITS.map((bits, i) => ({
  name: NAMES[source][i], bits, path: path(bits, NAMES[source][i]), state: i ? x86 : x64, shipped: true, source: 'ok',
}));

/** Logitech's entries in the registry: `ours` (over G HUB's with `before`), `missing`, `foreign` or `unreadable`. @param {string} state @param {boolean} [before] */
export const registry = (state, before = false) => BITS.map((bits) => ({
  bits, state, path: state === 'ours' ? path(bits, NAMES.logitech[0]) : state === 'foreign' ? GHUB : null, before: before && bits === 'x64' ? GHUB : null,
}));

/** An app that sent lighting. @param {number} id @param {string} name @param {string | null} source @param {any} [more] */
export const app = (id, name, source, more = {}) => ({
  id, name, exe: `${name.toLowerCase().replace(/\W/g, '')}.exe`, kind: source ? 'library' : 'test', source, pid: 1000 + id,
  devices: ['keyboard'], active: false, blocked: false, frames: 10, last_frame_s: 0.1, last_event: null, ...more,
});

/** `GET /api/chroma` with nothing on and nothing installed. */
export const nothing = () => ({
  enabled: false, blocked: [], order: ['razer', 'corsair', 'logitech', 'steelseries', 'asus', 'lightfx'], active: null,
  rest: { port: 54235, listening: false, error: null, sessions: 0, session_ports: [] },
  library: { port: 47235, listening: false, error: null, datagrams: 0, invalid: 0, last_error: null },
  files: files('razer', 'missing'),
  sources: {
    razer: { enabled: false },
    logitech: { enabled: false, files: files('logitech', 'missing'), registry: registry('missing') },
    lightfx: { enabled: false, files: files('lightfx', 'missing') },
    corsair: { enabled: false, listening: false, error: null, reason: null, clients: 0 },
    steelseries: { enabled: false, listening: false, error: null, reason: null, clients: 0 },
    asus: { enabled: false, listening: false, error: null, reason: null, clients: 0 },
  },
  apps: [],
});

/** Everything on and in place: a Logitech game shows, others have sent lighting, Logitech's software was there before. */
export const busy = () => {
  const r = nothing();
  r.enabled = true;
  for (const s of Object.values(r.sources)) s.enabled = true;
  Object.assign(r.rest, { listening: true });
  Object.assign(r.library, { listening: true, datagrams: 1830 });
  Object.assign(r.sources.corsair, { listening: true, clients: 2 });
  Object.assign(r.sources.steelseries, { listening: true, clients: 1 });
  Object.assign(r.sources.asus, { listening: true });
  r.files = files('razer', 'installed', 'outdated');
  r.sources.logitech.files = files('logitech', 'installed');
  r.sources.logitech.registry = registry('ours', true);
  r.sources.lightfx.files = files('lightfx', 'installed');
  r.active = /** @type {any} */ ('Civilization VI');
  r.apps = /** @type {any} */ ([
    app(1, 'Civilization VI', 'logitech', { active: true, exe: 'CivilizationVI.exe' }),
    app(2, 'Diablo IV', 'corsair', { devices: ['keyboard', 'mouse', 'headset'] }),
    app(3, 'Wallpaper Engine', 'razer', { kind: 'rest', devices: ['keyboard', 'mouse', 'chroma_link'] }),
    app(4, 'Guild Wars 2', 'lightfx', { devices: ['chroma_link'] }),
  ]);
  return r;
};

/**
 * On, and each with something in its way: Synapse has Razer's port, iCUE and
 * SteelSeries' software run, something else has ASUS' port,
 * another program is Logitech's library, Alienware's own library is there.
 */
export const troubled = () => {
  const r = nothing();
  r.enabled = true;
  for (const s of Object.values(r.sources)) s.enabled = true;
  Object.assign(r.rest, { error: 'port 54235 is in use (is Razer Synapse running?)' });
  Object.assign(r.library, { listening: true });
  Object.assign(r.sources.corsair, { error: 'Corsair iCUE is running: games talk to it, not to Candela', reason: 'icue' });
  Object.assign(r.sources.steelseries, { error: 'SteelSeries GG is running: games talk to it, not to Candela', reason: 'maker' });
  Object.assign(r.sources.asus, { error: 'another program already answers on port 27339', reason: 'taken' });
  r.files = files('razer', 'foreign');
  r.sources.logitech.registry = registry('foreign');
  r.sources.lightfx.files = files('lightfx', 'foreign');
  r.blocked = /** @type {any} */ (['Wallpaper Engine']);
  return r;
};

/** RFC 7386, as the service merges a patch. @param {any} target @param {any} patch @returns {any} */
const merge = (target, patch) => (!patch || typeof patch !== 'object' || Array.isArray(patch) ? patch
  : Object.fromEntries(Object.entries({ ...target, ...patch }).map(([k, v]) => [k, Object.hasOwn(patch, k) ? merge(target?.[k], patch[k]) : v])));

/**
 * The website's service with `state` as its game lighting.
 * @param {ReturnType<typeof nothing>} state
 * @param {{ admin?: boolean, canElevate?: boolean, thisPc?: boolean, failPatch?: boolean }} [opts]
 */
export function gameLighting(state, { admin = true, canElevate = true, thisPc = true, failPatch = false } = {}) {
  /** @type {any[]} */
  const patches = [];
  /** @type {any[]} */
  const posts = [];
  const first = /** @type {any} */ (pretend());
  const s = { state, failPatch };
  const setOn = (/** @type {string} */ id, /** @type {any} */ games, /** @type {string} */ key) => {
    if (typeof games[key]?.enabled !== 'boolean') return;
    /** @type {any} */ (s.state.sources)[id].enabled = games[key].enabled;
    if (id === 'razer') s.state.enabled = games[key].enabled;
  };
  const status = (/** @type {any} */ req) => {
    const base = typeof first['/api/status'] === 'function' ? first['/api/status'](req) : first['/api/status'];
    return { ...base, admin, can_elevate: canElevate, this_pc: thisPc, platform: 'windows' };
  };
  const api = pretend({
    '/api/status': status,
    '/api/games/catalog': { games: [] },
    '/api/programs': { programs: [], installed: [] },
    '/api/chroma': () => s.state,
    '/api/settings': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method !== 'PATCH') return { games: { chroma: { enabled: s.state.enabled, blocked: s.state.blocked }, lighting: { order: s.state.order } } };
      patches.push(body);
      if (s.failPatch) return reply(500, { error: 'the disk is full' });
      const games = merge({}, body.games);
      setOn('razer', games, 'chroma');
      for (const id of ['corsair', 'logitech', 'steelseries', 'asus', 'lightfx']) setOn(id, games, id);
      if (games.chroma?.blocked) s.state.blocked = games.chroma.blocked;
      if (games.lighting?.order) s.state.order = games.lighting.order;
      return { ok: true };
    },
    '/api/chroma/library': (/** @type {{ body: any }} */ { body }) => {
      posts.push(body);
      const installed = body.action === 'install' ? 'installed' : 'missing';
      if (body.source === 'razer') s.state.files = files('razer', installed);
      else /** @type {any} */ (s.state.sources)[body.source].files = files(body.source, installed);
      if (body.source === 'logitech') s.state.sources.logitech.registry = registry(body.action === 'install' ? 'ours' : 'missing');
      return { ok: true, notes: [`${body.source}: ${body.action}`], status: s.state };
    },
    '/api/chroma/test': () => { posts.push('test'); return { ok: true, seconds: 8 }; },
    '/api/admin': () => { posts.push('admin'); return { ok: true }; },
  });
  return { api, patches, posts, s };
}
