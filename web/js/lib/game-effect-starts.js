// @ts-check
// Starts for a new effect from a game's values: the ones that fit the signals and events
// this game has, found by name, unit and range (a health bar, low health, a kill streak,
// ammunition, money, rev lights on the F keys, speed, fuel low, damage taken, shield,
// mana, boost, cooldown, flags, a win …), and an empty one. Each is a whole effect
// (contract section 4) with its levels and their animations. No DOM.

import { areaOf } from './areas.js';
import { humanize } from './format.js';
import { messages } from './i18n.js';
import { isShare, rangeOf, shortName, stepOf, onStep, wholesOf } from './game-effects.js';

const t = messages('games.effects.starts', {
  empty: 'Empty',
  health_bar: 'Health bar',
  low_health: 'Low health',
  damage: 'Damage taken',
  kill_streak: 'Kill streak',
  hit: 'Hit',
  ammo: 'Low ammunition',
  money: 'Money',
  rev: 'Rev lights',
  shift: 'Shift light',
  speed: 'Speed',
  fuel: 'Fuel low',
  shield: 'Shield',
  mana: 'Mana',
  boost: 'Boost',
  cooldown: 'Cooldown',
  flag: 'Flags',
  state: 'While {what}',
  win: 'Win',
  died: 'Died',
  start: 'Start',
  combat: 'In combat',
  lap: 'Lap',
  place: 'New place',
  warning: 'Warning',
  brakes: 'Brakes',
  day: 'Day and night',
  progress: 'Progress',
  low: 'Low {what}',
});

/** @typedef {import('./game-effects.js').Signal} Signal */
/** @typedef {{ name: string, description?: string }} GameEvent */
/** @typedef {{ id: string, name: string, effect: any }} Start */

/* ─── Looks ─── */

/** @param {any[]} tracks @param {number} [ms] @param {number} [pause] */
const anim = (tracks, ms = 1200, pause = 0) => ({ duration_ms: ms, ...(pause ? { pause_ms: pause } : {}), tracks });
/** @param {string} motion @param {string[]} colors @param {Record<string, any>} [more] */
const track = (motion, colors, more = {}) => ({ motion, colors, ...more });

const FKEYS = areaOf(['fkeys']);
const NUMBERS = areaOf(['numbers']);
const RED = '#ff1e1e', AMBER = '#ffa000', GREEN = '#1fd15a', BLUE = '#2b7bff', WHITE = '#ffffff', PURPLE = '#8a3dff', CYAN = '#00c8ff';

const still = (/** @type {string} */ c) => anim([track('still', [c])], 1000);
const breathe = (/** @type {string} */ c) => anim([track('breathe', [c])], 1600);
const blink = (/** @type {string} */ c, area = /** @type {any} */ (undefined)) => anim([track('blink', [c], area ? { area } : {})], 700);
const flash = (/** @type {string} */ c) => anim([track('flash', [c])], 450);
const burst = (/** @type {string[]} */ cs) => anim([track('burst', cs)], 900);
const party = () => anim([track('confetti', ['#ff2a6d', '#ffae00', '#1fd18a', '#2b7bff'], { fade_out_ms: 800 }), track('rainbow', [], { opacity: 0.4 })], 3000);

/* ─── Finding what the game has ─── */

/**
 * What a game has, to find starts by.
 * @param {string} game @param {Signal[]} signals @param {GameEvent[]} events
 */
function finder(game, signals, events) {
  return {
    /** The first signal whose own name matches. @param {RegExp} re @param {(s: Signal) => boolean} [ok] */
    sig: (re, ok = () => true) => signals.find((s) => re.test(shortName(s.name)) && ok(s)) ?? null,
    /** The first event whose own name matches. @param {RegExp} re */
    ev: (re) => events.find((e) => re.test(shortName(e.name))) ?? null,
    game,
  };
}

/** Where `share` of the way up a signal's range is, on its grid. @param {Signal} s @param {number} share */
function at(s, share) {
  const r = rangeOf(s);
  return onStep(r[0] + (r[1] - r[0]) * share, stepOf(r));
}

/** Whether a signal is on or off (0 or 1, a state). @param {Signal} s */
const isFlag = (s) => { const [a, b] = rangeOf(s); return !!s.state || (a === 0 && b <= 2 && !s.unit); };

/** A value effect. @param {string} game @param {Signal} s @param {any[]} levels @param {Record<string, any>} [more] */
const onValue = (game, s, levels, more = {}) => ({ game, when: { type: 'value', signal: s.name }, levels, ...more });
/** An effect of an event. @param {string} game @param {GameEvent} e @param {any[]} levels @param {Record<string, any>} [when] */
const onEvent = (game, e, levels, when = {}) => ({ game, when: { type: 'event', event: e.name, ...when }, levels });
/** A bar from the bottom to the top of a signal's range: only the lights up to the value show. @param {Signal} s */
const barOf = (s) => ({ bar: { from: rangeOf(s)[0], to: rangeOf(s)[1] } });

/** A track over an area, for the bars' levels. @param {string} c @param {any} area */
const lit = (c, area) => anim([track('still', [c], area ? { area, fit: 'area' } : {})], 1000);

/** What a state looks like, by what it is. @param {string} name */
function stateLook(name) {
  if (/fire|burn|lava/.test(name)) return anim([track('flames', ['#ff2a00', '#ff8c00', '#ffd000'])], 2000);
  if (/freez|snow/.test(name)) return anim([track('snow', ['#bfe8ff', WHITE])], 3000);
  if (/poison|wither|nausea/.test(name)) return breathe('#5ad100');
  if (/flash/.test(name)) return still(WHITE);
  if (/stun|silenc/.test(name)) return anim([track('stripes', ['#ffe600', '#202020'])], 1400);
  if (/rain|water/.test(name)) return anim([track('water', ['#00205a', '#0060c0', '#80d8ff'])], 4000);
  return blink(RED);
}

/**
 * The starts there are for a new effect of a game, the ones that fit first; the empty
 * one last. Each has an effect without id and name (newEffect gives them).
 * @param {string} game @param {Signal[]} signals @param {GameEvent[]} [events]
 * @returns {Start[]}
 */
export function startsFor(game, signals, events = []) {
  const f = finder(game, signals.filter((s) => s && typeof s.name === 'string'), events.filter((e) => e && typeof e.name === 'string'));
  /** @type {Start[]} */
  const out = [];
  const add = (/** @type {string} */ id, /** @type {any} */ effect, /** @type {string} */ name = t(/** @type {any} */ (id))) => { if (effect && !out.some((s) => s.id === id)) out.push({ id, name, effect }); };

  const health = f.sig(/^(health|hp|hull|life|hitpoints)$/);
  if (health) {
    add('health_bar', onValue(game, health, [{ from: rangeOf(health)[0], animation: lit(RED, FKEYS) }, { from: at(health, 0.3), animation: lit(AMBER, FKEYS) }, { from: at(health, 0.6), animation: lit(GREEN, FKEYS) }], barOf(health)));
    add('low_health', onValue(game, health, [{ from: rangeOf(health)[0], animation: anim([track('heartbeat', [RED, '#600000'])], 1200) }, { from: at(health, 0.25) }], { margin: at(health, 0.03) - rangeOf(health)[0] || undefined }));
  } else {
    const low = f.ev(/^low_health$/);
    if (low) add('low_health', onEvent(game, low, [{ from: 0, animation: anim([track('heartbeat', [RED, '#600000'])], 1200, 300) }]));
  }
  const hurt = f.ev(/^(hurt|damage|hull_damage|collision|crash|damage_taken|wrecked)$/);
  if (hurt) add('damage', onEvent(game, hurt, [{ from: 0, animation: anim([track('flash', [RED], { opacity: 0.85 })], 500) }]));
  else if (health) add('damage', { game, when: { type: 'change', signal: health.name, way: 'down', within_ms: 1000 }, levels: [{ from: at(health, 0.02) - rangeOf(health)[0], animation: flash(RED) }, { from: at(health, 0.15) - rangeOf(health)[0], animation: burst([RED, '#600000']) }] });
  else {
    const taken = f.sig(/^damage_taken$/);
    if (taken) add('damage', { game, when: { type: 'change', signal: taken.name, way: 'up', within_ms: 1000 }, levels: [{ from: stepOf(rangeOf(taken)), animation: flash(RED) }] });
  }
  const kill = f.ev(/^(kill|kills|demolition|kill_confirmed|frag)$/);
  const streakLevels = [
    { from: 1, animation: flash(WHITE) }, { from: 2, animation: burst([AMBER, RED]) },
    { from: 3, animation: anim([track('flames', ['#ff2a00', '#ff8c00', '#ffd000'])], 1500) }, { from: 5, animation: party() },
  ];
  if (kill) add('kill_streak', onEvent(game, kill, streakLevels, { count_ms: 10000 }));
  else {
    const streak = f.sig(/^(kill_streak|round_kills|streak)$/);
    if (streak) add('kill_streak', onValue(game, streak, [{ from: 0 }, ...streakLevels.map((l) => ({ ...l, play: 'once', entered: 'rising' }))]));
  }
  const hit = f.ev(/^(hit|headshot|hit_marker)$/);
  if (hit) add('hit', onEvent(game, hit, [{ from: 0, animation: flash(WHITE) }]));
  const ammo = f.sig(/(ammo|ammunition|magazine|clip)/);
  if (ammo) add('ammo', onValue(game, ammo, [{ from: rangeOf(ammo)[0], animation: blink(AMBER, NUMBERS) }, { from: at(ammo, 0.2) }]));
  const money = f.sig(/^(money|gold|caps|credits|cash|coins)$/);
  if (money) add('money', onValue(game, money, [{ from: rangeOf(money)[0], animation: lit('#0a7a2a', NUMBERS) }, { from: at(money, 0.5), animation: lit(GREEN, NUMBERS) }, { from: at(money, 0.9), animation: lit('#ffd700', NUMBERS) }], barOf(money)));
  const rpm = f.sig(/^(rpm_ratio|rpm|revs)$/);
  if (rpm) {
    // In per cent of the car's highest revs where the game sends them: they differ from car to car.
    const top = wholesOf(rpm, signals)[0];
    /** @type {Signal} */
    const seen = top ? { name: rpm.name, unit: '%', range: [0, 100] } : rpm;
    const revs = onValue(game, rpm, [
      { from: rangeOf(seen)[0], animation: lit(GREEN, FKEYS) }, { from: at(seen, 0.6), animation: lit(AMBER, FKEYS) },
      { from: at(seen, 0.85), animation: lit(RED, FKEYS) }, { from: at(seen, 0.95), animation: blink(RED, FKEYS) },
    ], barOf(seen));
    add('rev', top ? { ...revs, when: { ...revs.when, of: top.name } } : revs);
  } else {
    const shift = f.ev(/^(redline|shift_light|shift)$/);
    if (shift) add('shift', onEvent(game, shift, [{ from: 0, animation: blink(RED, FKEYS) }]));
  }
  const speed = f.sig(/^(speed|velocity|airspeed)$/, (s) => !!s.unit || rangeOf(s)[1] >= 50);
  if (speed) add('speed', onValue(game, speed, [{ from: rangeOf(speed)[0], animation: lit(BLUE, NUMBERS) }, { from: at(speed, 0.4), animation: lit(CYAN, NUMBERS) }, { from: at(speed, 0.8), animation: lit(PURPLE, NUMBERS) }], { ...barOf(speed), blend: true }));
  const fuel = f.sig(/^(fuel|fuel_left|fuel_level)$/);
  const lowFuel = f.sig(/^low_fuel$/, isFlag);
  const fuelEvent = f.ev(/^(low_fuel|fuel_warning)$/);
  if (fuel) add('fuel', onValue(game, fuel, [{ from: rangeOf(fuel)[0], animation: breathe(AMBER) }, { from: at(fuel, 0.12) }]));
  else if (lowFuel) add('fuel', onValue(game, lowFuel, [{ from: 0 }, { from: 0.5, animation: breathe(AMBER) }]));
  else if (fuelEvent) add('fuel', onEvent(game, fuelEvent, [{ from: 0, animation: anim([track('blink', [AMBER], { runs: 3 })], 2100) }]));
  const shield = f.sig(/^(shields?|armou?r|absorption)$/);
  if (shield) add('shield', onValue(game, shield, [{ from: rangeOf(shield)[0] }, { from: rangeOf(shield)[0] + stepOf(rangeOf(shield)), animation: lit(BLUE, NUMBERS) }], barOf(shield)));
  const mana = f.sig(/^(mana|action_points|energy|stamina|ap|focus)$/);
  if (mana) add('mana', onValue(game, mana, [{ from: rangeOf(mana)[0], animation: lit(PURPLE, NUMBERS) }, { from: at(mana, 0.5), animation: lit(BLUE, NUMBERS) }], { ...barOf(mana), blend: true }));
  const boost = f.sig(/^(boost|nitro|nos)$/);
  if (boost) add('boost', onValue(game, boost, [{ from: rangeOf(boost)[0], animation: lit('#ff5a00', FKEYS) }, { from: at(boost, 0.5), animation: lit(AMBER, FKEYS) }], barOf(boost)));
  const cool = f.sig(/^(cooldown|respawn|respawn_time|ability_cooldown)$/);
  if (cool) add('cooldown', onValue(game, cool, [{ from: rangeOf(cool)[0] }, { from: rangeOf(cool)[0] + stepOf(rangeOf(cool)), animation: anim([track('breathe', [WHITE], { opacity: 0.5 })], 2000) }]));
  const flag = f.ev(/^(yellow_flag|blue_flag|black_flag|red_flag|safety_car|chequered_flag)$/);
  if (flag) {
    const n = shortName(flag.name);
    const c = n.startsWith('yellow') || n === 'safety_car' ? '#ffd400' : n.startsWith('blue') ? BLUE : n.startsWith('red') ? RED : n.startsWith('black') ? '#303030' : WHITE;
    add('flag', onEvent(game, flag, [{ from: 0, animation: n.startsWith('chequered') ? anim([track('checker', [WHITE, '#101010'])], 3000) : anim([track('blink', [c], { runs: 4 })], 2800) }]));
  }
  const state = f.sig(/^(burning|on_fire|in_lava|overheating|in_danger|stunned|alarm|freezing|poison|wither|interdicted|silenced|flashed|scooping|red_sky)$/, isFlag);
  if (state) add('state', onValue(game, state, [{ from: 0 }, { from: rangeOf(state)[1] > 1 ? 1 : 0.5, animation: stateLook(shortName(state.name)) }]), t('state', { what: (state.description && state.description.length < 24 ? state.description : humanize(shortName(state.name).replaceAll('_', ' '))).toLowerCase() }));
  const win = f.ev(/^(level_up|won|race_won|round_won|mvp|goal_for|goal|finished|fastest_lap|my_fastest_lap|victory|match_won|blue_won|orange_won|bomb_defused)$/);
  if (win) add('win', onEvent(game, win, [{ from: 0, animation: party() }]));
  const died = f.ev(/^(died|death|dead|destroyed)$/);
  if (died) add('died', onEvent(game, died, [{ from: 0, animation: anim([track('fade_to', [RED, '#000000'])], 2500) }]));
  const combat = f.ev(/^(combat_start|under_attack|spotted|interdicted|in_danger)$/);
  if (combat) add('combat', onEvent(game, combat, [{ from: 0, animation: anim([track('pulse', [RED])], 900) }]));
  const go = f.ev(/^(race_start|lights_out|kickoff|match_start|round_start|stage_start|session_start)$/);
  if (go) add('start', onEvent(game, go, [{ from: 0, animation: anim([track('wipe', [GREEN], { fade_out_ms: 300 })], 900) }]));
  const lap = f.ev(/^(lap|last_lap|checkpoint|sector)$/);
  if (lap) add('lap', onEvent(game, lap, [{ from: 0, animation: anim([track('wave', [WHITE, CYAN])], 900) }]));
  const place = f.ev(/^(map_change|area|jump|entered_nether|entered_end|entered_overworld|docked|joined_world|zone)$/);
  if (place) add('place', onEvent(game, place, [{ from: 0, animation: anim([track('wave', [CYAN, BLUE])], 1200) }]));
  const warn = f.ev(/^(overheating|oil_warning|battery_warning|engine_warning|heat_warning|penalty|overweight|high_g)$/);
  if (warn) add('warning', onEvent(game, warn, [{ from: 0, animation: anim([track('blink', [AMBER], { runs: 3 })], 2100) }]));
  const brakes = f.ev(/^(hard_braking|handbrake|parking_brake)$/);
  if (brakes) add('brakes', onEvent(game, brakes, [{ from: 0, animation: flash(RED) }]));
  const hour = f.sig(/^(hour|time|time_of_day)$/, (s) => rangeOf(s)[0] === 0 && rangeOf(s)[1] === 24);
  if (hour) {
    add('day', onValue(game, hour, [
      { from: 0, animation: still('#06103a') }, { from: 5, animation: still('#ff7a30') }, { from: 8, animation: still('#7ec8ff') },
      { from: 18, animation: still('#ff5a40') }, { from: 21, animation: still('#06103a') },
    ], { blend: true, under: true }));
  }
  const progress = f.sig(/^(xp_progress|progress|level_progress|lap_progress)$/, isShare);
  if (progress) add('progress', onValue(game, progress, [{ from: 0, animation: lit(GREEN, FKEYS) }], barOf(progress)));
  for (const s of signals.filter((x) => /^(food|air|oxygen|sleep|saturation|hunger|water|thirst)$/.test(shortName(x.name)) && isShare(x)).slice(0, 2)) {
    add(`low_${shortName(s.name)}`, onValue(game, s, [{ from: 0, animation: breathe(AMBER) }, { from: 0.2 }]), t('low', { what: (s.description && s.description.length < 20 ? s.description : humanize(shortName(s.name))).toLowerCase() }));
  }
  return out;
}

/**
 * The empty start: the game's first value with one level that shows nothing, or its
 * first event when it sends no values.
 * @param {string} game @param {Signal[]} signals @param {GameEvent[]} [events]
 */
export function emptyStart(game, signals, events = []) {
  const s = signals.find((x) => x && typeof x.name === 'string');
  if (s) return { game, when: { type: 'value', signal: s.name }, levels: [{ from: rangeOf(s)[0] }] };
  const e = events.find((x) => x && typeof x.name === 'string');
  return { game, when: { type: 'event', event: e?.name ?? '' }, levels: [{ from: 0 }] };
}

/** The empty start's name. */
export const emptyName = () => t('empty');
