// @ts-check
// A pretend service for the game sessions' browser tests: a Monitor page with little
// on it, a few sessions, and a history that goes back three days (sessions.test.js).
import { partsAnswer } from './fixtures.js';
import { reply } from './harness.js';

const MINUTE = 60_000, HOUR = 60 * MINUTE, DAY = 24 * HOUR;

/** @typedef {import('../../js/lib/sessions.js').Session} Session */

/** The evening `days` ago, at 20:15 here. @param {number} days */
function evening(days) {
  const d = new Date();
  d.setDate(d.getDate() - days);
  return d.setHours(20, 15, 0, 0);
}

/** @param {number} avg @param {number} max */
const stat = (avg, max) => ({ avg, max });

/**
 * A session `days` ago; `more` changes it.
 * @param {number} days @param {Partial<Session> & { minutes?: number }} [more] @returns {Session}
 */
export function session(days, { minutes = 112, ...more } = {}) {
  const begin = evening(days);
  return {
    id: String(begin), kind: 'game', name: 'War Thunder', game: 'aces', program: 'aces.exe', begin, end: begin + minutes * MINUTE, played_ms: minutes * MINUTE, profile: 'Gaming',
    readings: {
      'cpu.temp': stat(61.2, 72.4), 'cpu.load': stat(31, 78), 'cpu.power': stat(88, 131), 'gpu.temp': stat(63.8, 70.6), 'gpu.hotspot': stat(74, 82.1),
      'gpu.load': stat(86, 99), 'gpu.power': stat(241, 312), 'gpu.clock': stat(2610, 2745), coolant: stat(34.1, 36.4), fan: { avg: 1130, max: 1480, of: 'Front intake' },
    },
    energy: { cpu_wh: 164.3, gpu_wh: 449.9 },
    frames: { fps: 117.6, low_1: 83.9, low_01: 61.2, under_60: 0.004, frames: 790_000, seconds: minutes * 60 },
    running: false,
    ...more,
  };
}

/** The sessions there are, newest first: a better one after a worse (a new driver and a preset since), another game without a frame rate, a recording by hand, one older than the history. */
export const SESSIONS = () => [
  session(1, { gpu: { driver: '581.15', tuning: { kind: 'preset', preset: 'Quiet', power_limit_w: 450, core_offset_mhz: 120 } } }),
  session(2, { id: 'other', name: 'Kingdom Come: Deliverance II', game: 'kingdomcome', program: 'KingdomCome.exe', minutes: 47, frames: undefined, energy: { gpu_wh: 210 },
    readings: { 'gpu.temp': stat(66, 74), 'cpu.temp': stat(70, 81), 'gpu.power': stat(268, 318) } }),
  session(3, { id: 'before', minutes: 70, profile: 'Default', gpu: { driver: '576.02', tuning: { kind: 'default' } },
    readings: { ...session(3).readings, 'gpu.temp': stat(68, 75.2), 'gpu.hotspot': stat(80, 88), 'cpu.temp': stat(61.4, 72.3), 'gpu.power': stat(280, 341) },
    frames: { fps: 108.7, low_1: 71.2, low_01: 40.4, under_60: 0.031, frames: 456_000, seconds: 4200 } }),
  session(5, { id: 'hand', kind: 'manual', name: 'Cinebench', game: undefined, minutes: 12, frames: undefined }),
  session(400, { id: 'old', minutes: 185 }),
];

/**
 * The service. `sessions`, `enabled`, `frames` (what it says of the frame rate) and
 * `error` make other answers; `seen` is what was asked of it, `list` the sessions now.
 * @param {{ sessions?: Session[], enabled?: boolean, frames?: Partial<import('../../js/lib/sessions.js').FrameState>, error?: string | null, days?: number }} [opts]
 */
export function service({ sessions = SESSIONS(), enabled = true, frames = {}, error = null, days = 4 } = {}) {
  const state = { list: sessions, enabled, frames: { supported: true, measured: false, problem: null, ...frames } };
  /** @type {Record<string, any>} */
  const api = {
    '/api/sensors': () => partsAnswer(20, 1),
    '/api/quick': { sensors: [] },
    '/api/fans': { channels: [] },
    '/api/sensors/calculated': { sensors: [], limits: { sensors: 32 } },
    '/api/alerts': { alerts: [], log: [], limits: { alerts: 32 } },
    '/api/signals': { signals: {} },
    '/api/games': { games: [] },
    '/api/history/readings': { readings: [], max_logged: 512, max_asked: 32 },
    '/api/history/events': (/** @type {{ query: URLSearchParams }} */ { query }) => {
      const from = Number(query.get('from')), to = Number(query.get('to'));
      return { from, to, more: false, events: [{ t: from + (to - from) / 3, kind: 'profile', what: 'changed', text: 'Profile Quiet, chosen by hand' }, { t: from, kind: 'game', what: 'started', text: 'War Thunder started', subject: 'War Thunder' }] };
    },
    '/api/history/settings': () => ({ settings: { enabled: state.enabled, readings: [], excluded: [], raw_hours: 24, days, max_mb: 256, game_frames: state.frames.measured }, status: { logging: true, readings: 9, error: null, bytes: 1, files: 1, oldest_ms: null }, defaults: [], limits: {} }),
    'PUT /api/history/settings': (/** @type {{ body: any }} */ { body }) => {
      if ('game_frames' in body) state.frames.measured = body.game_frames;
      if ('enabled' in body) state.enabled = body.enabled;
      return api['/api/history/settings']();
    },
    '/api/history': (/** @type {{ query: URLSearchParams }} */ { query }) => {
      const from = Number(query.get('from')), to = Number(query.get('to')), names = String(query.get('readings')).split(',');
      const step = Math.max(1, Math.ceil((to - from) / 1000 / (Number(query.get('points')) || 600)));
      const n = Math.max(1, Math.floor((to - from) / 1000 / step)), t = Array.from({ length: n }, (_, k) => from + k * step * 1000);
      const base = /** @type {Record<string, [string, string, number, number]>} */ ({
        'game.fps': ['Frame rate', 'fps', 117, 12], 'gpu.temp': ['GPU temperature', '°C', 64, 5], 'cpu.temp': ['CPU temperature', '°C', 61, 8], coolant: ['Coolant', '°C', 34, 1.5],
        'gpu.power': ['GPU power', 'W', 241, 60], 'gpu.load': ['GPU load', '%', 86, 12], 'cpu.load': ['CPU load', '%', 31, 18],
      });
      const there = to > Date.now() - days * DAY, counted = state.list.some((s) => s.begin === from && s.frames);
      const at = (/** @type {number} */ k, /** @type {number} */ i) => Math.sin(k / 9 + i) * 0.5 + Math.sin(k / 41 + i * 2) * 0.5;
      return {
        from, to, step_s: step, source: 'seconds', t, latest_ms: Date.now(),
        readings: names.map((name, i) => {
          const b = there && (counted || name !== 'game.fps') ? base[name] : undefined, of = (/** @type {number} */ d) => t.map((_, k) => (b ? Math.round((b[2] + b[3] * (at(k, i) + d)) * 10) / 10 : null));
          return { name, label: b?.[0] ?? name, unit: b?.[1] ?? '', min: of(-0.3), avg: of(0), max: of(0.3) };
        }),
      };
    },
    '/api/sessions': (/** @type {{ query: URLSearchParams }} */ { query }) => {
      const of = query.get('game'), list = state.list.filter((s) => !of || s.game === of).slice(0, Number(query.get('limit')) || 1000);
      return { enabled: state.enabled, error, sessions: list, most: 1000, days: 730, frames: state.frames };
    },
    'POST /api/sessions/start': (/** @type {{ body: any }} */ { body }) => {
      const now = Date.now(), s = session(0, { id: 'now', kind: 'manual', name: body.name, game: undefined, program: undefined, begin: now, end: now, played_ms: 0, readings: {}, energy: undefined, frames: undefined, profile: undefined, running: true });
      state.list = [s, ...state.list];
      put(s);
      return { session: s };
    },
    'POST /api/sessions/stop': () => {
      const s = state.list.find((x) => x.running && x.kind === 'manual');
      if (!s) return reply(409, { error: 'no recording runs' });
      s.running = false;
      return { session: s };
    },
    'DELETE /api/sessions': () => {
      const n = state.list.length;
      state.list = state.list.filter((s) => s.running);
      return { deleted: n - state.list.length };
    },
  };
  /** @param {Session} s */
  function put(s) {
    api[`/api/sessions/${s.id}`] = () => {
      const i = state.list.indexOf(s);
      if (i < 0) return reply(404, { error: 'no such record' });
      return { session: s, previous: state.list.slice(i + 1).find((x) => x.kind === s.kind && x.game === s.game && (x.game || x.name === s.name)) ?? null, frames: state.frames };
    };
    api[`DELETE /api/sessions/${s.id}`] = () => {
      state.list = state.list.filter((x) => x !== s);
      return { deleted: 1 };
    };
  }
  for (const s of sessions) put(s);
  return { api, state };
}
