// @ts-check
// The game that runs on the made-up PC while the demo is open: War Thunder, in a jet.
// Its values and events have the names Candela's own integration gives them, so the
// lights, the Games page and the on-screen display follow a flight nobody flies.

import { round, wander } from './pc.js';

/** @typedef {Record<string, number>} Values */

/** The frame rate of the game. @param {number} t */
export const frameRate = (t) => 142 + 5 * wander(t, 77, 3);

/** The aeroplane's instruments at a moment. @param {number} t @returns {Values} */
export function flightAt(t) {
  const turn = wander(t, 60, 26), climb = wander(t, 61, 45), push = 0.5 + 0.5 * wander(t, 62, 33), speed = round(820 + 230 * wander(t, 63, 50), 1), pull = 1 + 5.4 * turn * turn;
  return {
    'wt.throttle': round(0.55 + 0.45 * push, 0.01), 'wt.rpm': round(8200 + 2900 * push, 10), 'wt.speed': speed, 'wt.mach': round(speed / 1190, 0.01),
    'wt.altitude': round(2600 + 1500 * wander(t, 64, 140), 1), 'wt.vertical_speed': round(45 * climb, 0.1), 'wt.fuel': round(0.72 - ((t / 3600) % 0.5), 0.001),
    'wt.g_load': round(pull, 0.1), 'wt.aoa': round(1.5 + pull * 1.4, 0.1), 'wt.gear': 0, 'wt.flaps': 0, 'wt.airbrake': turn > 0.75 ? 1 : 0,
    'wt.oil_temp': round(74 + 6 * push, 0.1), 'wt.water_temp': round(520 + 90 * push, 1), 'wt.in_vehicle': 1, 'wt.in_match': 1, 'wt.kills': killsAt(t),
    'game.fps': round(frameRate(t), 0.1), 'game.frame_time': round(1000 / frameRate(t), 0.01),
  };
}

/** What happens in the battle, one after the other, for ever. */
const BATTLE = ['wt.hit', 'wt.kill', 'wt.hit_taken', 'wt.hit', 'wt.hit', 'wt.kill'];
const EVERY = 21;

/** Enemies shot down in the last ten minutes. @param {number} t */
const killsAt = (t) => Math.floor((t % 600) / EVERY / 3);

/** What happened between two moments. @param {number} from @param {number} to @returns {string[]} */
export function battle(from, to) {
  const out = [];
  for (let n = Math.floor(from / EVERY) + 1; n * EVERY <= to; n++) out.push(BATTLE[n % BATTLE.length]);
  return out;
}

/** Puts the flight into War Thunder's entry of `GET /api/games` or `/api/adapters`. @param {any} g @param {number} t */
export function flying(g, t) {
  if (g.id !== 'wt') return;
  const now = flightAt(t);
  if (g.values) g.values = Object.fromEntries(Object.entries(now).filter(([k]) => k.startsWith('wt.')));
  if (g.diagnostics) Object.assign(g.diagnostics, { last_error: null, last_data_age_s: 0.1 });
}
