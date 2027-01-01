// @ts-check
// Fan channels and the shared curves they follow (no DOM).

import { messages } from './i18n.js';

/** @typedef {{ device: string, channel: string }} ChannelRef */

/**
 * What the service accepts for a curve, the same for a channel's own curve and a
 * shared one (`fans/config.rs`, `fans/curve.rs`; a test there checks these).
 */
export const CURVE_LIMITS = Object.freeze({
  /** Seconds a new target takes to reach (0: at once). */
  response_s: 120,
  /** How far the input moves before the speed follows, in the sensor's unit. */
  hysteresis: 100,
  /** Points on a curve. */
  min_points: 2,
  max_points: 8,
  /** Sensors one curve combines, the first included. */
  sensors: 8,
  /** Curves one channel follows, the first included. */
  curves: 8,
  /** Ranges of speeds to skip on one channel, and the narrowest one, in percent. */
  skips: 4,
  skip_width: 1,
});

/**
 * A channel as a key: device and channel ids joined by a character neither
 * contains.
 * @param {ChannelRef} x
 */
export const followerKey = (x) => `${x.device}\u0000${x.channel}`;

/**
 * The channels to send as a shared curve's followers: every key, also those of
 * devices that aren't connected now (they follow the curve again when they come
 * back), each once.
 * @param {Iterable<string>} keys
 * @returns {ChannelRef[]}
 */
export function followersOf(keys) {
  return [...new Set(keys)].map((k) => {
    const at = k.indexOf('\u0000');
    return { device: k.slice(0, at), channel: k.slice(at + 1) };
  });
}

/**
 * Followers among `keys` that aren't among the connected channels `present`.
 * @param {Iterable<string>} keys
 * @param {ChannelRef[]} present
 * @returns {ChannelRef[]}
 */
export function absentFollowers(keys, present) {
  const here = new Set(present.map(followerKey));
  return followersOf(keys).filter((f) => !here.has(followerKey(f)));
}

/* ─── A fan's measured speeds (the fan test run) ─── */

/**
 * What a test run measured of a channel (`measured` in `GET /api/fans`): its
 * speed at each duty (rising), and for a fan that stopped the lowest duty it
 * kept turning at and the one it starts at from standstill.
 * @typedef {{ at: number, points: number[][], stops_below: number | null, starts_at: number | null, fits: boolean }} Measured
 */

/**
 * A channel's measurement, where it counts for its controller and its fans.
 * @param {any} c
 * @returns {Measured | null}
 */
export function measuredOf(c) {
  const m = c?.measured;
  return m && m.fits === true && Array.isArray(m.points) && m.points.length >= 2 ? m : null;
}

/** The speed measured at a duty, in rpm: 0 where the fan stands. @param {Measured} m @param {number} duty */
export function rpmAt(m, duty) {
  const p = m.points;
  if (typeof m.stops_below === 'number' && duty < m.stops_below) return 0;
  const i = p.findIndex((x) => x[0] >= duty);
  if (i === 0) return p[0][1];
  if (i < 0) return p[p.length - 1][1];
  const [[d0, r0], [d1, r1]] = [p[i - 1], p[i]];
  return r0 + ((r1 - r0) * (duty - d0)) / (d1 - d0);
}

/**
 * The duty a speed in rpm needs, to a tenth of a percent: the lowest one where
 * several give it. Under the slowest speed measured: 0 for a fan that stops (from
 * half of it down), else the slowest.
 * @param {Measured} m
 * @param {number} rpm
 */
export function dutyAt(m, rpm) {
  const p = m.points;
  const [low, slowest] = p[0];
  if (rpm <= slowest) return typeof m.stops_below === 'number' && rpm < slowest / 2 ? 0 : low;
  const i = p.findIndex((x) => x[1] >= rpm);
  if (i < 0) return p[p.length - 1][0];
  const [[d0, r0], [d1, r1]] = [p[i - 1], p[i]];
  return Math.round((d0 + ((d1 - d0) * (rpm - r0)) / (r1 - r0)) * 10) / 10;
}

/** A measured speed as it is shown: to 10 rpm. @param {number} rpm */
export const roundRpm = (rpm) => Math.round(rpm / 10) * 10;

/**
 * A new range of speeds to skip, around the duty the fan runs at now (it is the
 * one that hums), else in the next free place; null when there is none.
 * @param {number[][]} ranges
 * @param {number | null} duty
 */
export function newSkip(ranges, duty) {
  if (ranges.length >= CURVE_LIMITS.skips) return null;
  const half = 3;
  const free = (/** @type {number} */ at) => at - half >= 0 && at + half <= 100 && !ranges.some(([a, b]) => at + half >= a && at - half <= b);
  const at = [Math.min(100 - half, Math.max(half, Math.round(duty ?? 50))), ...ranges.flatMap(([a, b]) => [Math.ceil(b) + half + 1, Math.floor(a) - half - 1])].find(free);
  return at === undefined ? null : [at - half, at + half];
}

/**
 * Pumps, the slowest against its own usual speed first: the share of what its test
 * run measured at the duty it runs at now, or its speed alone where nothing was
 * measured. One that stands comes first; one that reads nothing last.
 * @template T
 * @param {T[]} pumps @param {(c: T) => number | null} rpmOf @param {(c: T) => number | null} dutyOf
 * @returns {T[]}
 */
export function slowestFirst(pumps, rpmOf, dutyOf) {
  const order = (/** @type {T} */ c) => {
    const rpm = rpmOf(c);
    if (rpm === null) return [2, 0];
    const m = measuredOf(c), duty = dutyOf(c);
    const usual = m && duty !== null ? rpmAt(m, duty) : 0;
    if (rpm <= 0) return [0, 0];
    return usual > 0 ? [0, rpm / usual] : [1, rpm];
  };
  return pumps.map((c) => ({ c, o: order(c) })).sort((a, b) => a.o[0] - b.o[0] || a.o[1] - b.o[1]).map((x) => x.c);
}

/* ─── The Cooling page's sums (pages/fans.js) ─── */

/**
 * A preset the service offers: a ready-made curve for fans or for pumps.
 * @typedef {{ id: string, kind?: string, name: string, description?: string, points?: number[][] }} Preset
 */

/** The service's presets (candela-daemon/src/fans/presets.rs), in one place for translations: the names, and what each does to fans and to pumps. */
const PRESET_WORDS = {
  quiet: 'Quiet',
  balanced: 'Balanced',
  performance: 'Performance',
  full_speed: 'Full speed',
  'fan.quiet': 'Barely audible at idle (about 590 rpm on SL-INF 120); ramps up late.',
  'fan.balanced': 'Quiet at idle (about 730 rpm), steady under load.',
  'fan.performance': 'Cooling first: about 1100 rpm at idle, full speed by 80 °C.',
  'fan.full_speed': 'Always 100 %.',
  'pump.quiet': 'The pump\'s minimum (50 %) until the CPU gets warm.',
  'pump.balanced': '60 % at idle, rising with load.',
  'pump.performance': '75 % at idle, full speed from 75 °C.',
  'pump.full_speed': 'Always 100 %.',
};
const tPreset = messages('cooling.presets', PRESET_WORDS);

/** The cooling profiles, in their order: the presets of these names. */
export const PROFILE_NAMES = Object.freeze(['quiet', 'balanced', 'performance']);

/**
 * A preset's name and what it does, in the language on show for those the page knows,
 * else the service's.
 * @param {Preset} p
 * @returns {{ name: string, description: string }}
 */
export function presetWords(p) {
  const text = `${p.kind === 'pump' ? 'pump' : 'fan'}.${p.id}`;
  return {
    name: Object.hasOwn(PRESET_WORDS, p.id) ? tPreset(/** @type {keyof typeof PRESET_WORDS} */ (p.id)) : p.name,
    description: Object.hasOwn(PRESET_WORDS, text) ? tPreset(/** @type {keyof typeof PRESET_WORDS} */ (text)) : p.description || '',
  };
}

/** The presets of a kind of channel ("pump", else fans'). @param {Preset[]} presets @param {string} [kind] */
export const presetsOf = (presets, kind) => presets.filter((p) => (p.kind || 'fan') === (kind === 'pump' ? 'pump' : 'fan'));

/**
 * What a channel needs sent to run `mode`: the mode, plus what that mode needs
 * and its saved config lacks (a preset, a sensor, a speed, a curve's points).
 * `presets` are the channel's kind's; `sensor` is the one to follow by
 * default; `duty` its duty now, `floor` and `max` the speeds it may run at.
 * @param {Record<string, any>} config
 * @param {string} mode
 * @param {{ presets: Preset[], sensor: string | null, duty?: number | null, floor?: number, max?: number }} o
 */
export function modePatch(config, mode, { presets, sensor, duty = null, floor = 0, max = 100 }) {
  /** @type {Record<string, any>} */
  const next = { mode };
  const balanced = presets.find((p) => /balanced/i.test(p.name)) || presets[0];
  if (mode === 'preset') {
    if (!(config.preset && presets.some((p) => p.id === config.preset))) next.preset = balanced?.id;
    if (!config.sensor) next.sensor = sensor;
  } else if (mode === 'fixed') {
    if (config.duty == null) next.duty = Math.min(max, Math.max(floor, typeof duty === 'number' ? duty : 60));
  } else if (mode === 'curve') {
    if (!config.sensor) next.sensor = sensor;
    if (!Array.isArray(config.points) || config.points.length < CURVE_LIMITS.min_points) {
      const from = presets.find((p) => p.id === config.preset) || balanced;
      next.points = structuredClone(from?.points || [[30, 30], [60, 55], [80, 100]]);
    }
    if (typeof config.smooth !== 'boolean') next.smooth = true;
  }
  return next;
}

/**
 * What a channel does when Candela stops: hand it back (`hardware`), keep the
 * speed, or set `duty`. Where nothing takes the channel back (`can_hand_back:
 * false`) a saved `hardware` becomes 100 %. Where its driver always leaves it at
 * full speed (`left_at_full`) that is `fixed`: nothing to choose, whatever is saved.
 * @param {{ kind?: string, limits?: Record<string, any> }} c
 * @param {Record<string, any>} config
 * @returns {{ on: 'hardware' | 'keep' | 'duty', duty: number, fixed: boolean }}
 */
export function exitOf(c, config) {
  const lim = c.limits || {};
  if (lim.left_at_full === true) return { on: 'duty', duty: 100, fixed: true };
  const handBack = lim.can_hand_back !== false;
  const on = config.on_exit === 'hardware' && !handBack ? 'duty' : config.on_exit || (c.kind === 'pump' || !handBack ? 'duty' : 'hardware');
  const duty = typeof config.exit_duty === 'number' && Number.isFinite(config.exit_duty) ? config.exit_duty : 100;
  return { on, duty, fixed: false };
}

/**
 * The curves a channel's settings follow in curve mode, the first included: the
 * ids of shared ones, `null` for the channel's own. The highest speed counts.
 * @param {Record<string, any>} config
 * @returns {(string | null)[]}
 */
export function followedCurves(config) {
  if (config.mode !== 'curve') return [];
  const more = Array.isArray(config.curves) ? config.curves.filter((x) => typeof x === 'string' && x !== config.curve) : [];
  return [config.curve || null, ...new Set(more)];
}

/**
 * Which of a channel's curves sets its speed now: the place of the one that asks
 * for most (of two alike, the first that has its input), as the service picks it.
 * @param {unknown} now  the channel's `curves` as the service lists them (empty with one curve)
 */
export function leadingCurve(now) {
  if (!Array.isArray(now)) return 0;
  let lead = 0;
  now.forEach((c, i) => {
    const d = Number(c?.duty) || 0;
    const best = Number(now[lead]?.duty) || 0;
    if (d > best || (d === best && now[lead]?.lost && !c?.lost)) lead = i;
  });
  return lead;
}

/**
 * The cooling profile the fans and pumps show: the name ("quiet", "balanced",
 * "performance") when every one runs the preset of that name, else "custom";
 * and the profiles offered, the presets of those names. Graphics cards' fans
 * are left out by the caller.
 * @param {{ kind?: string, config?: Record<string, any> }[]} channels
 * @param {Preset[]} presets
 * @returns {{ value: string, offered: Preset[] }}
 */
export function coolingProfile(channels, presets) {
  const fans = presetsOf(presets, 'fan');
  const offered = /** @type {Preset[]} */ (PROFILE_NAMES.map((n) => fans.find((p) => p.id === n || p.name.toLowerCase() === n)).filter(Boolean));
  if (!channels.length || !offered.length) return { value: 'custom', offered };
  /** The name of the preset a channel runs, in lower case ('' for none). */
  const ran = channels.map((c) => {
    if (c.config?.mode !== 'preset') return '';
    return (presetsOf(presets, c.kind).find((p) => p.id === c.config?.preset)?.name || '').toLowerCase();
  });
  const one = ran[0];
  const same = !!one && ran.every((n) => n === one) && offered.some((p) => p.name.toLowerCase() === one);
  return { value: same ? one : 'custom', offered };
}

/**
 * How many channels run each mode: `preset`, `curve`, `fixed`, `hardware` and
 * `unmanaged` (left alone, also for a mode it doesn't know).
 * @param {(string | undefined)[]} modes
 */
export function modeCounts(modes) {
  const n = { preset: 0, curve: 0, fixed: 0, hardware: 0, unmanaged: 0 };
  for (const m of modes) n[m && m in n ? /** @type {keyof typeof n} */ (m) : 'unmanaged']++;
  return n;
}

/**
 * The temperatures cooling answers to, from the sensors the service offers:
 * the CPU's, the graphics card's and the coolant's (null where there is none).
 * @template {{ id: string, name?: string, unit?: string }} S
 * @param {S[]} sensors
 * @returns {{ cpu: S | null, gpu: S | null, coolant: S | null }}
 */
export function keySensors(sensors) {
  const temps = sensors.filter((s) => s.unit === '°C');
  const text = (/** @type {S} */ s) => `${s.id} ${s.name || ''}`;
  return {
    cpu: temps.find((s) => /cpu/i.test(s.id) && /temp|tctl|package/i.test(text(s))) || temps.find((s) => /cpu/i.test(text(s))) || null,
    gpu: temps.find((s) => s.id === 'gpu.temp') || temps.find((s) => /gpu/i.test(s.id)) || null,
    coolant: temps.find((s) => /coolant|liquid|water/i.test(text(s))) || null,
  };
}

/**
 * The channels that follow a shared curve, each with the name to show: its
 * own, with its device's where another channel has the same name ("Fans
 * (Galahad II LCD)"); a follower on a device that isn't connected now by its
 * device and channel ids, with `here` false.
 * @param {ChannelRef[]} followers
 * @param {(ChannelRef & { name: string })[]} channels  the channels connected now, with the names they show
 * @param {(device: string) => string} deviceName
 * @returns {(ChannelRef & { name: string, here: boolean })[]}
 */
export function followerNames(followers, channels, deviceName) {
  const count = new Map();
  for (const c of channels) count.set(c.name, (count.get(c.name) || 0) + 1);
  return followers.map((f) => {
    const c = channels.find((x) => x.device === f.device && x.channel === f.channel);
    if (!c) return { device: f.device, channel: f.channel, name: `${deviceName(f.device)}, ${f.channel}`, here: false };
    return { device: f.device, channel: f.channel, name: count.get(c.name) > 1 ? `${c.name} (${deviceName(c.device)})` : c.name, here: true };
  });
}
