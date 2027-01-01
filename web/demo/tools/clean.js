// @ts-check
// Puts invented values into the recorded answers where the real ones say something
// about the PC or the moment they were recorded on. privacy.js checks the outcome:
// what is forgotten here stops the recording.

import { moveCard } from '../graphics.js';
import { RECORDED_AT, readingsAt } from '../pc.js';
import { Readings, movePower } from '../readings.js';
import { ON_WINDOWS } from './windows.js';

/** What runs on the made-up PC. */
export const RUNNING = ['aces.exe', 'discord.exe', 'explorer.exe', 'firefox.exe', 'obs64.exe', 'spotify.exe', 'steam.exe'];

/** Where Candela would keep its files; no real folder. @param {string} name */
const folder = (name) => `%APPDATA%\\candela\\${name}`;

const readings = readingsAt(RECORDED_AT);
/** The same by the signals' names. */
const signals = new Readings(RECORDED_AT, () => ({ channels: [] })).at(RECORDED_AT);

/** A signal's value at the recorded moment. @param {string} name @param {unknown} before */
const still = (name, before) => (name.endsWith('/update_rate') ? 60 : signals[name] ?? before);

/** Sets the fields of `data` that `with` has. @param {any} data @param {Record<string, unknown>} fields */
const put = (data, fields) => {
  for (const [k, v] of Object.entries(fields)) {
    if (!Object.hasOwn(data, k)) throw new Error(`clean.js changes the field ${k}, which isn't in the answer any more`);
    data[k] = v;
  }
  return data;
};

/** The demo service's second NVIDIA card, there for its own tests: the made-up PC has one. */
const SECOND = /pci-2-0-0|^demo:gpu3$|PCIEX16_2$/;
/** Whether something says it is about the second card: in one of its own texts or its part's. @param {any} v @returns {boolean} */
const ofSecond = (v) => (typeof v === 'string' ? SECOND.test(v) : !!v && typeof v === 'object' && !Array.isArray(v) && (Object.values(v).some((x) => typeof x === 'string' && SECOND.test(x)) || ofSecond(v.part)));
/** An answer without the second card. @param {any} v @returns {any} */
const oneCard = (v) => (Array.isArray(v) ? v.filter((x) => !ofSecond(x)).map(oneCard)
  : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).filter(([k]) => !SECOND.test(k)).map(([k, x]) => [k, oneCard(x)])) : v);

/** How a device that runs well does; the browser makes it move (../live.js). @param {any} status */
const running = (status) => put(status, { fps: 60, fps_avg: 60, fps_min: 60, fps_max: 60, frames: 0, unchanged: 0, write_ms: 0, write_ms_max: 0, ...('fed_fps' in status ? { fed_fps: 20 } : {}) });

/** @param {any} lcd */
const screen = (lcd) => {
  put(lcd.status, { fps: lcd.settings.fps ?? 30, frames: 0, readings: {} });
  for (const s of lcd.status.slots) put(s, { value: '' });
  return lcd;
};

/** Without the games that light through a maker's program: the website's demo has no pages for them. @param {any[]} games */
const ownGames = (games) => games.filter((g) => g.kind !== 'maker' && g.status?.info?.source !== 'maker');

/** A value of such a game, which the catalogue of signals names by it. @param {{ name: string }} s */
const ownSignal = (s) => !/^(icue|steelseries)_/.test(s.name);

/** The game that runs on the made-up PC; the browser puts its values in (../game.js). @param {any} g */
const played = (g) => {
  if (g.id !== 'wt') return;
  put(g.status, { running: true, in_match: true });
  put(g.status.info.limits, { file: folder('war-thunder-limits.json') });
};

/** Every number of an answer to two places. @param {any} d @returns {any} */
const levels = (d) => JSON.parse(JSON.stringify(d, (_, v) => (typeof v === 'number' ? Math.round(v * 100) / 100 : v)));

/** @type {Record<string, (data: any) => any>} */
const BY_PATH = {
  '/api/devices': (d) => {
    for (const x of d) running(x.status);
    return d;
  },
  '/api/lcds': (d) => d.map(screen),
  '/api/signals': (d) => {
    for (const [k, v] of Object.entries(d.signals)) d.signals[k] = still(k, v);
    d.catalog = d.catalog.filter(ownSignal);
    for (const s of d.sensors) put(s, { min: d.signals[s.name] ?? null, max: d.signals[s.name] ?? null });
    return d;
  },
  // Written out again as they move.
  '/api/quick/sensors': (d) => {
    for (const s of d.sensors) put(s, { text: '–' });
    return d;
  },
  '/api/status': (d) => {
    put(d, { config_path: folder('config.json'), instance: 'demo', uptime_s: 0, fps: 60, render_ms: 0.1 });
    put(d.history, { bytes: 0, oldest_ms: 0, readings: 14 });
    return d;
  },
  '/api/settings': (d) => {
    put(d, { config_path: folder('config.json'), hid: true });
    put(d.effective, { bind: d.bind, hid: true });
    // Every source as a new PC has it: the recorder had turned them off.
    for (const [k, v] of Object.entries(d.sensors)) if (v === false) d.sensors[k] = true;
    put(d.sensors, { lhm_url: 'http://127.0.0.1:8085' });
    // As they are at first; the recorder had turned the updates off too.
    put(d.updates, { check: true, auto_install: true });
    return d;
  },
  '/api/processes': (d) => put(d, { running: RUNNING }),
  '/api/programs': (d) => put(d, { running: RUNNING }),
  '/api/pairing': (d) => put(d, {
    bind: '127.0.0.1:7733', code: 'DEMO', link: '/pair?code=DEMO',
    tailscale: { ...d.tailscale, address: null, bind: null, connected: false, error: null, installed: false, on: false, state: 'off' },
  }),
  // Loudness meters, read a moment earlier or later.
  '/api/audio/apps': levels, '/api/audio/devices': levels, '/api/mixes/levels': levels,
  '/api/local': (d) => put(d, { file: null, open: false }),
  '/api/micfx': (d) => {
    // Counted while the recorder waited.
    for (const m of d.microphones) if (m.plugin?.added) put(m.plugin, { last_block_ms: null, blocks: 0 });
    return d;
  },
  '/api/mqtt': (d) => put(d, { default_name: 'Demo PC', node_id: 'demo_pc' }),
  '/api/adapters': (d) => {
    d.adapters = ownGames(d.adapters);
    d.adapters.forEach(played);
    return put(d, { dir: folder('adapters') });
  },
  '/api/games': (d) => {
    d.games = ownGames(d.games);
    d.games.forEach(played);
    return put(d, { recent_events: [] });
  },
  '/api/setup/backups': (d) => put(d, { folder: folder('backups'), backups: [] }),
  '/api/capture/status': (d) => put(d, { folder: folder('captures') }),
  '/api/lcd/firmware/downloads': (d) => put(d, { folder: folder('downloads') }),
  '/api/audio/import': (d) => put(d, { searched: [] }),
  '/api/lighting/import': (d) => put(d, { searched: [] }),
  '/api/fans/import': (d) => put(d, { searched: [] }),
  '/api/gpu/import': (d) => put(d, { searched: [] }),
  '/api/history/settings': (d) => {
    put(d.status, { bytes: 0, oldest_ms: 0, readings: 14 });
    return d;
  },
  '/api/history/readings': (d) => {
    for (const r of d.readings) put(r, { stored: r.logged });
    return d;
  },
  '/api/tray': (d) => put(d, { lines: [] }),
  '/api/gpu': (d) => {
    for (const card of d.gpus) moveCard(card, readings, RECORDED_AT);
    // The recording runs with --no-gpu-apply and finds no driver: neither is the demo's.
    return put(d, { notes: [], start_switch: null, start_switch_file: folder('no-gpu-apply') });
  },
  '/api/gpu-test': (d) => {
    // The browser puts the card's values there (../graphics.js).
    for (const c of d.cards) if (c.reading) for (const k of Object.keys(c.reading)) c.reading[k] = 0;
    return put(d, { folder: folder('gpu-test') });
  },
  // Its made-up results say when they were, as below.
  '/api/gpu-bench': (d) => put(d, { results: [] }),
  // The demo cards' made-up test and crash say when they were, which is "yesterday" always.
  '/api/gpu-test/runs': (d) => put(d, { runs: [] }),
  '/api/gpu-test/crashes': (d) => put(d, { crashes: [] }),
  '/api/sensors': (d) => {
    for (const r of d.readings) {
      const v = readings[r.id] ?? r.value;
      put(r, { value: v, min: v, max: v, avg: v });
    }
    for (const p of d.parts) if (p.power) movePower(p.power, readings);
    return d;
  },
  '/api/fans': (d) => {
    put(d, { tick_age_s: 0 });
    for (const c of d.channels) put(c, { rpm: null, duty: null, temp: null, state: c.config.mode === 'unmanaged' ? 'unmanaged' : 'ok' });
    for (const s of d.sensors) put(s, { value: still(s.id, 40) });
    return d;
  },
};

/**
 * An answer without anything of the PC it was recorded on.
 * @param {string} path @param {any} data @param {number} status
 */
export function clean(path, data, status) {
  if (status !== 200) return data;
  // The name of the pump's link to its cooler holds the service's process number.
  if (JSON.stringify(data).includes('"socket-')) data = JSON.parse(JSON.stringify(data).replace(/"socket-(\d+)-\d+"/g, '"socket-$1"'));
  if (/^\/api\/lcds\/[^/]+$/.test(path)) return screen(data);
  // The motherboard's drawing keeps its second slot.
  if (!path.endsWith('/drawing')) data = oneCard(data);
  data = BY_PATH[path]?.(data) ?? data;
  const windows = ON_WINDOWS[path];
  return windows ? put(data, windows(data)) : data;
}
