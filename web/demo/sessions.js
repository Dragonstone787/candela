// @ts-check
// The made-up PC's game sessions (docs/develop/api/game-sessions.md): the games of its
// days (pc.js), with the figures its history gives for the same stretch, so a
// session's numbers and its graphs say the same.

import { DAY, round } from './pc.js';

/** @typedef {import('../js/lib/sessions.js').Session} Session */

/** The days that have sessions, and how often one is looked at to work its figures out. */
const DAYS = 6, LOOKS = 48;
/** The readings a session keeps, but the fastest fan. */
const READINGS = ['cpu.temp', 'cpu.load', 'cpu.power', 'gpu.temp', 'gpu.load', 'gpu.power', 'gpu.clock', 'coolant'];

export class Sessions {
  /** @param {import('./readings.js').Readings} readings  Its `opened` says when the days were. */
  constructor(readings) {
    this.readings = readings;
    /** Those that are over, which stay as they are. @type {Map<number, Session>} */
    this.over = new Map();
  }

  /** Every session, newest first. @param {number} now  In seconds, as everywhere in the demo. */
  all(now) {
    const out = [];
    for (let day = 0; day < DAYS; day++) {
      for (const part of DAY) {
        if (part.what !== 'game') continue;
        const at = (/** @type {number} */ hours) => this.readings.opened - (hours + day * 24) * 3600;
        // The last one still runs.
        const running = !day && !part.to, begin = at(part.from);
        const kept = this.over.get(begin) ?? this.#session(begin, running ? now : at(part.to), running);
        if (!running) this.over.set(begin, kept);
        out.push(kept);
      }
    }
    return out;
  }

  /** @param {number} begin @param {number} end @param {boolean} running @returns {Session} */
  #session(begin, end, running) {
    const times = Array.from({ length: LOOKS }, (_, i) => begin + ((i + 0.5) * (end - begin)) / LOOKS);
    const fans = this.readings.fans().channels.filter((/** @type {any} */ c) => c.kind !== 'pump');
    const seen = (/** @type {string} */ name) => times.map((t) => this.readings.value(name, t)).filter((v) => v !== null);
    const mean = (/** @type {number[]} */ v) => v.reduce((a, b) => a + b, 0) / v.length;
    /** @type {Session['readings']} */
    const readings = {};
    for (const name of READINGS) {
      const v = seen(name);
      if (v.length) readings[name] = { avg: round(mean(v), 0.1), max: round(Math.max(...v), 0.1) };
    }
    const speeds = times.map((t) => Math.max(...fans.map((/** @type {any} */ c) => this.readings.fan(c, t).rpm)));
    const top = times[speeds.indexOf(Math.max(...speeds))];
    const fastest = fans.toSorted((/** @type {any} */ a, /** @type {any} */ b) => this.readings.fan(b, top).rpm - this.readings.fan(a, top).rpm)[0];
    if (fastest) readings.fan = { avg: round(mean(speeds), 1), max: Math.max(...speeds), of: fastest.label || fastest.name };
    const rates = seen('game.fps'), fps = mean(rates), hours = (end - begin) / 3600;
    return {
      id: String(Math.round(begin * 1000)), kind: 'game', name: 'War Thunder', game: 'aces', program: 'aces.exe',
      begin: Math.round(begin * 1000), end: Math.round(end * 1000), played_ms: Math.round((end - begin) * 1000), profile: 'Default', readings,
      // A new driver and a preset since the last time.
      gpu: running ? { driver: '581.15', tuning: { kind: 'preset', preset: 'Quiet', core_offset_mhz: 120, core_clock_max_mhz: 2610 } } : { driver: '576.02', tuning: { kind: 'default' } },
      energy: { cpu_wh: round(readings['cpu.power'].avg * hours, 0.1), gpu_wh: round(readings['gpu.power'].avg * hours, 0.1) },
      // The lows as the on-screen display shows them (overlay.js).
      frames: { fps: round(fps, 0.1), low_1: round(Math.min(...rates) * 0.74, 0.1), low_01: round(Math.min(...rates) * 0.6, 0.1), under_60: 0.0015, frames: Math.round(fps * hours * 3600), seconds: Math.round(hours * 3600) },
      running,
    };
  }
}
