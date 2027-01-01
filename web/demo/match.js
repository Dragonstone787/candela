// @ts-check
// The other games of the demo's made-up PC: a round of Counter-Strike 2 that never
// ends (its health, armour, money and kills move, and it says when things happen),
// a game that lights through iCUE and one that lights through SteelSeries GG. Their
// values and names are what Candela's integrations would give.

import { round, wander } from './pc.js';

/** How long one round lasts, in seconds. */
const ROUND = 60;

/** Health over a round: full at the start, hits that take some, and a death near the end. @param {number} s  Seconds into the round. */
function healthAt(s) {
  if (s < 8) return 100;
  const hits = [[14, 27], [25, 18], [33, 21], [42, 16], [50, 18]];
  let h = 100;
  for (const [at, lost] of hits) if (s >= at) h -= lost;
  return Math.max(0, h);
}

/** CS2's values at a moment. @param {number} t @returns {Record<string, number>} */
export function matchAt(t) {
  const s = ((t % ROUND) + ROUND) % ROUND, n = Math.floor(t / ROUND);
  const health = healthAt(s);
  const kills = s >= 20 ? (s >= 37 ? (s >= 45 ? 3 : 2) : 1) : 0;
  return {
    'cs2.health': round(health / 100, 0.01),
    'cs2.armor': round(health > 0 ? Math.max(0, 1 - s / 70) : 0, 0.01),
    'cs2.flashed': s > 30 && s < 33 ? round(1 - (s - 30) / 3, 0.01) : 0,
    'cs2.burning': 0,
    'cs2.money': Math.min(16000, 2400 + (n % 6) * 1400 + kills * 300),
    'cs2.round_kills': health > 0 ? kills : kills,
    'cs2.kills': 6 + (n % 4) * 3 + kills,
    'cs2.ct_score': 3 + (n % 9),
    'cs2.t_score': 2 + (n % 7),
  };
}

/** When things happen in a round, in seconds. */
const MOMENTS = [[8, 'cs2.round_start'], [14, 'cs2.hurt'], [20, 'cs2.kill'], [25, 'cs2.hurt'], [30, 'cs2.flashed'], [33, 'cs2.hurt'], [37, 'cs2.headshot'],
  [42, 'cs2.hurt'], [44, 'cs2.low_health'], [45, 'cs2.kill'], [48, 'cs2.bomb_planted'], [50, 'cs2.died'], [56, 'cs2.round_lost']];

/** What CS2 said between two moments. @param {number} from @param {number} to @returns {string[]} */
export function matchEvents(from, to) {
  const out = [];
  for (let n = Math.floor(from / ROUND); n * ROUND <= to; n++) {
    for (const [at, name] of MOMENTS) { const when = n * ROUND + /** @type {number} */ (at); if (when > from && when <= to) out.push(String(name)); }
  }
  return out;
}

/** CS2 as `GET /api/games` lists it, from its template. @param {any} template @param {number} t */
export function cs2Entry(template, t) {
  const full = (/** @type {string} */ name) => `cs2.${name}`;
  return {
    id: 'cs2', name: 'Counter-Strike 2', kind: 'adapter', source: 'adapter',
    signals: template.signals.map((/** @type {any} */ s) => ({ name: full(s.name), description: s.description, unit: s.unit, range: s.range })),
    events: template.events.filter((/** @type {any} */ e, /** @type {number} */ i, /** @type {any[]} */ all) => all.findIndex((x) => x.name === e.name) === i)
      .map((/** @type {any} */ e) => ({ name: full(e.name), description: e.description ?? '' })),
    status: { running: true, in_match: true, detail: null },
    values: matchAt(t),
    diagnostics: { last_data_age_s: 0.2, last_error: null, log: [], restarts: 0 },
  };
}

/* ─── Games that light through a maker's program ─── */

/**
 * A name a maker's game says: its own name, the label Candela gives it, its kind,
 * how often it was heard here, Candela's own look of it, and whether it is a
 * surrounding. `every`: how often it is said, in seconds (states: on for `lasts`).
 * @typedef {{ name: string, label: string, kind: 'event' | 'state' | 'value', heard: number, under?: boolean, every?: number, lasts?: number, range?: [number, number], animation?: any }} Name
 */

/** @param {string} c @param {number} [ms] */
const flash = (c, ms = 450) => ({ duration_ms: ms, tracks: [{ motion: 'flash', colors: [c] }] });
/** @param {string} c */
const still = (c) => ({ duration_ms: 1000, tracks: [{ motion: 'still', colors: [c] }] });

/** @type {{ id: string, maker: 'corsair' | 'steelseries' | 'asus', calls: string, name: string, sends: 'names' | 'values' | 'colours', names: Name[] }[]} */
export const MAKER_GAMES = [
  {
    id: 'icue_farcry6', maker: 'corsair', calls: 'FarCry6', name: 'Far Cry 6', sends: 'names',
    names: [
      { name: 'Night', label: 'Night', kind: 'state', heard: 3, under: true, every: 120, lasts: 70, animation: still('#0a1a5c') },
      { name: 'Day', label: 'Day', kind: 'state', heard: 4, under: true, every: 120, lasts: 50, animation: still('#ffd9a0') },
      { name: 'Rain', label: 'Rain', kind: 'state', heard: 0, under: true, animation: { duration_ms: 2000, tracks: [{ motion: 'fall', colors: ['#2b6bff', '#6aa0ff'], size: 0.12 }] } },
      { name: 'Spotted', label: 'Spotted', kind: 'event', heard: 14, every: 17, animation: { duration_ms: 900, tracks: [{ motion: 'wave', colors: ['#3a2600', '#ffae00'] }] } },
      { name: 'Explosion', label: 'Explosion', kind: 'event', heard: 9, every: 23, animation: { duration_ms: 1000, tracks: [{ motion: 'burst', colors: ['#ffb020', '#ff3b00'] }] } },
      { name: 'BloodSplatter', label: 'Blood splatter', kind: 'event', heard: 22, every: 13, animation: { duration_ms: 900, tracks: [{ motion: 'splatter', colors: ['#e60000', '#780000'] }] } },
      { name: 'Injured', label: 'Injured', kind: 'state', heard: 6, every: 41, lasts: 6, animation: { duration_ms: 1200, tracks: [{ motion: 'heartbeat', colors: ['#ff1a1a', '#600000'] }] } },
      { name: 'Reload', label: 'Reload', kind: 'event', heard: 31, every: 11, animation: { duration_ms: 600, tracks: [{ motion: 'wipe', colors: ['#ffffff'], area: [{ keys: ['KeyR'] }] }] } },
      { name: 'LowAmmo', label: 'Low ammunition', kind: 'state', heard: 2, animation: { duration_ms: 1000, tracks: [{ motion: 'breathe', colors: ['#ff8a00'], area: [{ keys: ['KeyR'] }] }] } },
      { name: 'Heal', label: 'Heal', kind: 'event', heard: 5, animation: { duration_ms: 1200, tracks: [{ motion: 'pulse', colors: ['#20e070'] }] } },
      { name: 'MissionWon', label: 'Mission won', kind: 'event', heard: 1, animation: { duration_ms: 2000, tracks: [{ motion: 'wipe', colors: ['#18c060'], angle: 270 }] } },
      { name: 'Fire', label: 'Fire', kind: 'state', heard: 0, animation: { duration_ms: 2000, tracks: [{ motion: 'flames', colors: ['#ffe080', '#ff7a00', '#9a1000'] }] } },
    ],
  },
  {
    id: 'steelseries_minecraft', maker: 'steelseries', calls: 'MINECRAFT', name: 'Minecraft', sends: 'values',
    names: [
      { name: 'HEALTH', label: 'Health', kind: 'value', heard: 412, range: [0, 100], animation: { duration_ms: 1000, tracks: [{ motion: 'wipe', colors: ['#ff2020'], area: [{ keys: ['F1', 'F2', 'F3', 'F4', 'F5', 'F6', 'F7', 'F8', 'F9', 'F10', 'F11', 'F12'] }] }] } },
      { name: 'HUNGER', label: 'Hunger', kind: 'value', heard: 380, range: [0, 100], animation: { duration_ms: 1000, tracks: [{ motion: 'wipe', colors: ['#ff9a00'], area: [{ keys: ['Digit1', 'Digit2', 'Digit3', 'Digit4', 'Digit5', 'Digit6', 'Digit7', 'Digit8', 'Digit9', 'Digit0'] }] }] } },
      { name: 'AIR', label: 'Air', kind: 'value', heard: 37, range: [0, 100] },
      { name: 'DAMAGE', label: 'Damage', kind: 'event', heard: 58, every: 19, animation: flash('#ff0000') },
      { name: 'XP', label: 'Experience', kind: 'value', heard: 96, range: [0, 100] },
    ],
  },
];

/** Full names as Candela's events and signals have them: the game's id and the name in small letters and digits. @param {string} game @param {string} name */
export const fullName = (game, name) => `${game}.${name.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_|_$/g, '')}`;

/** The values a SteelSeries game sends now. @param {number} t @returns {Record<string, number>} */
export function makerValues(t) {
  return {
    [fullName('steelseries_minecraft', 'HEALTH')]: round(70 + 30 * wander(t, 81, 20), 1),
    [fullName('steelseries_minecraft', 'HUNGER')]: round(55 + 40 * wander(t, 82, 60), 1),
    [fullName('steelseries_minecraft', 'AIR')]: 100,
    [fullName('steelseries_minecraft', 'XP')]: round(((t / 4) % 100), 1),
  };
}

/** Which states of the iCUE game are on now. @param {number} t @returns {Record<string, number>} */
export function makerStates(t) {
  /** @type {Record<string, number>} */
  const out = {};
  for (const g of MAKER_GAMES) {
    for (const n of g.names) {
      if (n.kind !== 'state' || !n.every) continue;
      const offset = n.name === 'Day' ? 70 : 0;
      out[fullName(g.id, n.name)] = ((t + offset) % n.every) < (n.lasts ?? 5) ? 1 : 0;
    }
  }
  return out;
}

/** What the maker games said between two moments: events, and states as they start. @param {number} from @param {number} to @returns {string[]} */
export function makerEvents(from, to) {
  const out = [];
  for (const g of MAKER_GAMES) {
    for (const n of g.names) {
      if (!n.every) continue;
      const offset = n.name === 'Day' ? 70 : 0;
      for (let k = Math.floor((from + offset) / n.every) + 1; k * n.every <= to + offset; k++) out.push(fullName(g.id, n.name));
    }
  }
  return out;
}
