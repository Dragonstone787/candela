// @ts-check
// The lighting engine's work in the browser: the scene's layers, drawn over the LEDs
// (or over the points of a picture of the canvas). The effects have the names, the
// settings and the look of the service's (crates/candela-core/src/effects.rs,
// audio.rs, reactions.rs), so what a slider does here it does there.
//
// Every effect is a function of its own clock and its settings; only the clock and the
// smoothing of a bound setting are kept between frames. So the same layers can be drawn
// for the LEDs and for a picture, and a layer edited in place goes on where it was.

import { shownEffect } from '../js/lib/accent.js';
import { lightSeed } from '../js/lib/animation.js';
import { bindingInput, fallbackValue, holdInput, mapBinding, smoothingSeconds } from '../js/lib/bindings.js';
import { clamp01, cloud, colour, hash, hsv, mix, noise, palette, saturated, scale, toByte, toLinear, wrap } from './colour.js';
import { Effects, paint, takenOver } from './effects.js';
import { placeOf } from '../js/lib/key-places.js';

/** @typedef {import('./colour.js').Rgb} Rgb */
/** @typedef {Record<string, number>} Signals */

/**
 * A place to draw a colour for.
 * @typedef {object} Point
 * @property {number} x  0..1 across the canvas (or the device, for effects of its own).
 * @property {number} y
 * @property {number} zone  Which zone of its device.
 * @property {number} index  Its place in the zone.
 * @property {number} count  The zone's LEDs.
 * @property {number} led  Its place in the device.
 * @property {number} device  Which device; -1 in a picture.
 */

const TAU = 2 * Math.PI;
const isBound = (/** @type {any} */ v) => typeof v?.signal === 'string';
const number = (/** @type {unknown} */ v, /** @type {number} */ other) => (typeof v === 'number' && Number.isFinite(v) ? v : other);

/** Where a point is along a direction, 0..1 over the canvas. @param {number} degrees @returns {(p: Point) => number} */
function along(degrees) {
  const a = (degrees * Math.PI) / 180, c = Math.cos(a), s = Math.sin(a);
  const corners = [0, c, s, c + s], lo = Math.min(...corners), span = Math.max(1e-6, Math.max(...corners) - lo);
  return (p) => (p.x * c + p.y * s - lo) / span;
}

/** A place on a palette, in flat bands with edges `softness` wide; and how far into an edge it is. @param {number} pos @param {number} bands @param {number} softness @returns {[number, number]} */
function softBands(pos, bands, softness) {
  if (softness >= 1) return [pos, 0];
  const x = pos * bands, base = Math.floor(x), sharp = softness <= 1e-4;
  const lin = sharp ? 0 : clamp01((x - base - (1 - softness)) / softness);
  const eased = lin * lin * (3 - 2 * lin);
  return [(base + eased + (lin - eased) * softness) / bands, sharp ? 0 : 4 * lin * (1 - lin)];
}

/** Up a palette that doesn't come round, and down again. @param {number} pos @param {number} steps @param {number} softness */
const thereAndBack = (pos, steps, softness) => 1 - Math.abs(2 * softBands(wrap(pos), 2 * steps, softness)[0] - 1);

/** The steps of a bar across the points by where they sit: each point's, and how many. @param {Point[]} points @param {string} direction @param {(i: number) => boolean} lit */
function stepsAcross(points, direction, lit) {
  const at = (/** @type {Point} */ p) => (direction === 'right_to_left' ? 1 - p.x : direction === 'top_to_bottom' ? p.y : direction === 'bottom_to_top' ? 1 - p.y : p.x);
  const step = new Array(points.length).fill(0);
  let count = 0, last = -Infinity;
  for (const [pos, i] of points.map((p, n) => [at(p), n]).filter(([, n]) => lit(n)).sort((a, b) => a[0] - b[0])) {
    if (pos - last > 0.004) { count += 1; last = pos; }
    step[i] = Math.max(0, count - 1);
  }
  return { step, count: Math.max(1, count) };
}

/** The steps of a gauge's own order: `[from, to]` runs of a device's LEDs. @param {Point[]} points @param {[number, number][]} runs */
function stepsInOrder(points, runs) {
  /** @type {Map<number, number>} */
  const place = new Map();
  for (const [from, to] of runs) {
    for (let i = from; from <= to ? i <= to : i >= to; i += from <= to ? 1 : -1) if (!place.has(i) && place.size < 4096) place.set(i, place.size);
  }
  return { step: points.map((p) => place.get(p.led) ?? -1), count: Math.max(1, place.size) };
}

/**
 * What an effect draws with, this frame.
 * @typedef {object} Frame
 * @property {any} e  Its settings.
 * @property {(key: string, other: number) => number} knob  A setting's number, bound or not.
 * @property {number} clock  Its own clock: the settings `speed` (or 1 / `period`) times the seconds.
 * @property {number} time  Seconds since the lights began.
 * @property {Point[]} points
 * @property {(i: number) => boolean} lit  Whether the layer covers a point.
 * @property {Signals} signals
 */

/** What is left of `v` in rounds of `every`. @param {number} v @param {number} every */
const around = (v, every) => v - Math.floor(v / every) * every;
/** How far something that goes there and back (0 to 1, then to 0 again) is past `pos`; the next one follows `every` later. @param {number} path @param {number} pos @param {number} every */
const past = (path, pos, every) => Math.min(around(path - pos, every), around(path + pos, every));

/** An effect: for a frame, the colour of each point (null: it leaves the point alone). @type {Record<string, (f: Frame) => (p: Point, i: number) => Rgb | null>} */
const EFFECTS = {
  solid: ({ e }) => { const c = colour(e.color); return () => c; },

  rainbow_wave: ({ e, clock }) => {
    const wheel = e.palette === undefined || e.palette === 'rainbow', pal = palette(e.palette ?? 'rainbow');
    const size = number(e.scale, 1), softness = clamp01(number(e.softness, 1)), saturation = clamp01(number(e.saturation, 1)), flow = clamp01(number(e.flow, 0));
    const cx = clamp01(number(e.center_x, 0.5)), cy = clamp01(number(e.center_y, 0.5));
    const reach = Math.hypot(Math.max(cx, 1 - cx), Math.max(cy, 1 - cy)), turn = number(e.angle, 0) / 360, straight = along(number(e.angle, 0));
    const phase = wrap(clock), wx = 0.3 * Math.cos(TAU * phase), wy = 0.3 * Math.sin(TAU * phase);
    return (p) => {
      let pos = -phase;
      if (e.shape === 'radial' || e.shape === 'spiral') {
        pos += (Math.hypot(p.x - cx, p.y - cy) / reach) * size;
        if (e.shape === 'spiral') pos += Math.atan2(p.y - cy, p.x - cx) / TAU - turn;
      } else pos += straight(p) * size;
      if (flow > 0) {
        const x = p.x * 2.2, y = p.y * 2.2;
        pos += flow * 0.3 * (noise(x + wx, y, wy + 3.7) * 0.75 + noise(x * 2 - 5.1, y * 2 + wy, wx + 11.3) * 0.4);
      }
      if (!pal.round) return saturated(pal.at(thereAndBack(pos, pal.bands - 1, softness)), saturation);
      const at = softBands(pos, pal.bands, softness)[0];
      return wheel ? hsv(at, saturation, 1) : saturated(pal.at(wrap(at)), saturation);
    };
  },

  watercolour: ({ e, clock }) => {
    const pal = palette(e.palette ?? 'watercolour'), k = 2 / Math.min(10, Math.max(0.1, number(e.size, 1)));
    const softness = clamp01(number(e.softness, 0.6)), saturation = clamp01(number(e.saturation, 1)), drift = wrap(clock * 0.025);
    return (p) => {
      const x = p.x * k, y = p.y * k;
      const wx = noise(x * 0.5 + 17.3, y * 0.5, clock * 0.21), wy = noise(x * 0.5, y * 0.5 - 41.7, clock * 0.21 + 9.1);
      const [pos, edge] = softBands(cloud(x + wx * 1.1, y + wy * 1.1, clock * 0.35) * 0.9 + 0.5 + drift, pal.bands, softness);
      return scale(saturated(pal.at(wrap(pos)), saturation), 1 - 0.35 * edge * (1 - softness));
    };
  },

  gradient: ({ e, clock }) => {
    const pal = palette(e.palette ?? 'sunset'), at = along(number(e.angle, 0)), size = number(e.scale, 1), phase = wrap(clock);
    return (p) => { const t = at(p) * size - phase; return pal.at(t > 0 && t % 1 === 0 ? 1 : wrap(t)); };
  },

  spectrum_cycle: ({ e, clock }) => { const c = hsv(clock, number(e.saturation, 1), 1); return () => c; },

  breathing: ({ e, clock }) => {
    const colours = e.colors?.length ? e.colors : ['#ffffff'], low = clamp01(number(e.min, 0));
    const level = toLinear(low + (1 - low) * (0.5 - 0.5 * Math.cos(TAU * wrap(clock))));
    const c = scale(colour(colours[Math.floor(clock) % colours.length]), level);
    return () => c;
  },

  plasma: ({ e, clock }) => {
    const pal = palette(e.palette ?? 'party'), k = 3 * number(e.scale, 1), drift = wrap(clock * 0.05);
    return (p) => pal.at(wrap(cloud(p.x * k, p.y * k, clock) * 0.75 + 0.5 + drift));
  },

  fire: ({ e, clock, knob }) => {
    const pal = palette(e.palette ?? 'fire'), hot = Math.max(0, knob('intensity', 1)) * 1.25;
    return (p) => pal.at((cloud(p.x * 5, p.y * 4 + clock * 1.6, clock * 0.35) * 0.5 + 0.5) * (0.25 + 0.95 * p.y) * hot);
  },

  // Each LED sparkles once in every slot of `1 / density` seconds, at a moment of its own.
  twinkle: ({ e, time }) => {
    const back = colour(e.background), density = Math.max(0, number(e.density, 0.15)), fade = Math.max(0.01, number(e.fade, 0.8)), colours = e.colors ?? [];
    return (p) => {
      let level = 0, dice = 0;
      const slot = Math.floor(time * density), who = p.device * 4099 + p.led;
      for (let k = density > 0 ? slot : -1; k >= Math.max(0, slot - 1); k--) {
        const h = hash(who, k, 7), since = time - (k + (h % 1000) / 1000) / density;
        if (since < 0) continue;
        level = Math.exp(-since / fade); dice = hash(k, who, 13);
        break;
      }
      return mix(back, colours.length ? colour(colours[dice % colours.length]) : hsv((dice % 360) / 360, 0.85, 1), level);
    };
  },

  chase: ({ e, clock, knob }) => {
    const colours = (e.colors?.length ? e.colors : ['#ffffff']).map((/** @type {string} */ c) => colour(c)), way = knob('speed', 0) < 0 ? -1 : 1;
    const every = 1 / Math.min(8, Math.max(1, Math.round(number(e.count, 1)))), tail = Math.min(1, Math.max(0.01, number(e.length, 0.35)));
    const length = e.bounce ? tail : Math.min(tail, every);
    return (p) => {
      const behind = e.bounce
        ? past(clock * way, p.count > 1 ? p.index / (p.count - 1) : 0, 2 * every)
        : around(way * (clock - p.index / Math.max(1, p.count)), every);
      return scale(colours[p.zone % colours.length], behind < length ? (1 - behind / length) ** 2 : 0);
    };
  },

  // The band fades over its width in front, over the tail too behind it.
  sweep: ({ e, clock, knob }) => {
    const c = colour(e.color), back = colour(e.background), width = Math.max(0.01, number(e.width, 0.15)), at = along(number(e.angle, 0));
    const glow = width + clamp01(number(e.tail, 0)), mirrored = knob('speed', 0) < 0, path = mirrored ? -clock : clock;
    const centre = wrap(path) * (1 + width + glow) - width;
    return (p) => {
      const pos = at(p), gone = centre - (mirrored ? 1 - pos : pos);
      const [behind, ahead] = e.bounce ? [past(path, pos, 2), past(-path, pos, 2)] : gone < 0 ? [Infinity, -gone] : [gone, Infinity];
      return mix(back, c, Math.max(0, 1 - Math.min(behind / glow, ahead / width)) ** 2);
    };
  },

  // Columns of drops, each with its own pace, cut into stretches with one drop or none.
  rain: ({ e, clock }) => {
    const colours = (e.colors?.length ? e.colors : ['#1e6eff', '#3caaff', '#aadcff']).map((/** @type {string} */ c) => colour(c)), back = colour(e.background);
    const amount = clamp01(number(e.amount, 0.5)), length = Math.min(1, Math.max(0.02, number(e.length, 0.15))), angle = number(e.angle, 90);
    const down = along(angle), side = along(angle + 90), gap = 0.15, front = 0.03, stretch = length + gap;
    const dice = (/** @type {number} */ x, /** @type {number} */ y, /** @type {number} */ z) => (hash(x, y, z) >>> 8) / 16777216;
    return (p) => {
      const column = Math.trunc(side(p) * 64), way = clock * (0.75 + 0.5 * dice(column, 0, 1)) + dice(column, 0, 2) * 8;
      const passed = (way - down(p)) / stretch, nth = Math.floor(passed);
      if (dice(column, nth, 3) >= amount) return back;
      const behind = (passed - nth) * stretch - front - dice(column, nth, 4) * (gap - front);
      const k = Math.max(0, behind < 0 ? 1 + behind / front : 1 - behind / length);
      return mix(back, colours[Math.min(colours.length - 1, Math.floor(dice(column, nth, 5) * colours.length))], k * k);
    };
  },

  gauge: ({ e, knob, points, lit }) => {
    const pal = palette(e.palette ?? 'heat'), back = colour(e.background), v = clamp01(knob('value', 0));
    if (e.mode === 'color') { const c = pal.at(v); return () => c; }
    if (!e.direction || e.direction === 'along') return (p) => mix(back, pal.at(p.count > 1 ? p.index / (p.count - 1) : 0), clamp01(v * p.count - p.index));
    const { step, count } = e.direction === 'custom' && e.order?.length ? stepsInOrder(points, e.order) : stepsAcross(points, e.direction, lit);
    return (p, i) => (step[i] < 0 ? null : mix(back, pal.at(step[i] / Math.max(1, count - 1)), clamp01(v * count - step[i])));
  },

  // The picture on the monitor, which nobody has here: a sunset over water.
  screen_ambience: ({ e, time }) => {
    const sky = palette([{ pos: 0, color: '#1b2a6b' }, { pos: 0.45, color: '#ff7a4a' }, { pos: 0.55, color: '#ffc46b' }, { pos: 0.62, color: '#1d5f8a' }, { pos: 1, color: '#062338' }]);
    const saturation = Math.max(0, number(e.saturation, 1));
    return (p) => saturated(scale(sky.at(p.y + 0.12 * noise(p.x * 2 + time * 0.06, p.y * 3, time * 0.1)), 0.7 + 0.5 * noise(p.x * 3 - time * 0.1, p.y * 2, 5 + time * 0.13)), Math.min(1, saturation));
  },

  audio: ({ e, points, lit, signals }) => {
    const pal = palette(e.palette ?? 'heat'), back = colour(e.background), loud = number(e.sensitivity, 1), read = (/** @type {string} */ n) => clamp01((signals[n] ?? 0) * loud);
    const bar = !e.direction || e.direction === 'along' ? null : stepsAcross(points, e.direction, lit);
    const level = read('audio.level'), pulse = toLinear(read(e.pulse === 'level' ? 'audio.level' : 'audio.beat')), bands = Array.from({ length: 16 }, (_, i) => read(`audio.band.${i}`));
    return (p, i) => {
      const n = bar ? bar.count : p.count, k = bar ? bar.step[i] : p.index, pos = n > 1 ? k / (n - 1) : 0, c = pal.at(pos);
      if (e.mode === 'level') return mix(back, c, clamp01(level * n - k));
      if (e.mode === 'pulse') return mix(back, c, pulse);
      const b = pos * 15, low = Math.floor(b), high = Math.min(15, low + 1);
      return mix(back, c, toLinear(bands[low] + (bands[high] - bands[low]) * (b - low)));
    };
  },
};

/** The effects drawn here. */
export const DRAWN = Object.keys(EFFECTS);

/** How strong a reaction is at a point, `t` seconds after it began and `u` (0..1) of its length. @type {Record<string, (e: any, t: number, u: number, p: Point) => number>} */
const REACTIONS = {
  flash: (_e, _t, u) => { const a = u / 0.15, f = 1 - (u - 0.15) / 0.85; return u < 0.15 ? a * a * (3 - 2 * a) : f * f; },
  ripple: (e, _t, u, p) => { const [x, y] = e.origin ?? [0.5, 0.5]; return Math.max(0, 1 - Math.abs(Math.hypot(p.x - x, p.y - y) - u * 1.2) / Math.max(0.01, number(e.width, 0.12))) * (1 - u); },
  pulse: (e, t) => 0.5 - 0.5 * Math.cos((TAU * t * 1000) / number(e.period_ms, 300)),
  strobe: (e, t) => (wrap(t * number(e.hz, 3)) < 0.5 ? 1 : 0),
  sweep: (e, _t, u, p) => { const w = Math.max(0.01, number(e.width, 0.2)); return Math.max(0, 1 - Math.abs(along(number(e.angle, 0))(p) - (u * (1 + 2 * w) - w)) / w); },
  solid: (e, t, u) => { const fade = Math.max(0.01, number(e.fade_ms, 150) / 1000), ease = (/** @type {number} */ x) => { const c = clamp01(x); return c * c * (3 - 2 * c); }; return ease(t / fade) * ease((t / Math.max(1e-6, u) - t) / fade); },
};
const LENGTHS = { flash: 450, ripple: 900, strobe: 600, sweep: 700, solid: 1000 };
/** @param {any} e  Seconds a reaction plays. */
const lengthOf = (e) => (e.type === 'animation' ? number(e.duration_ms, 1200) / 1000 : e.type === 'pulse' ? number(e.count, 3) * number(e.period_ms, 300) : number(e.duration_ms, LENGTHS[/** @type {keyof typeof LENGTHS} */ (e.type)] ?? 500)) / 1000;

/** @type {Record<string, (d: number, s: number) => number>} */
const BLEND = {
  normal: (_d, s) => s,
  add: (d, s) => d + s,
  multiply: (d, s) => d * s,
  screen: (d, s) => 1 - (1 - d) * (1 - s),
  lighten: Math.max,
  darken: Math.min,
};

/** A layer running: its clock and the bound settings' smoothing. */
class Layer {
  /** @param {any} spec */
  constructor(spec) {
    this.spec = spec;
    this.clock = 0;
    /** @type {Map<string, { held: number | null, value: number | null }>} */
    this.bound = new Map();
  }

  /** A setting's number now. @param {any} v @param {string} key @param {number} other @param {Signals} signals @param {number} dt */
  value(v, key, other, signals, dt) {
    if (!isBound(v)) return number(v, other);
    const was = this.bound.get(key) ?? { held: null, value: null };
    const held = holdInput(was.held, bindingInput(v, signals), number(v.hysteresis, 0));
    const aim = held === null ? fallbackValue(v) : mapBinding(v, held), slow = smoothingSeconds(v);
    const value = was.value === null || slow <= 0 ? aim : was.value + (aim - was.value) * (1 - Math.exp(-dt / slow));
    this.bound.set(key, { held, value });
    return value;
  }

  /** Moves on by `dt` seconds of the animations' time. @param {number} dt @param {Signals} signals @param {string | null} accent @param {string[]} album */
  step(dt, signals, accent, album) {
    const e = this.effect = shownEffect(this.spec, accent, album) ?? {};
    /** @type {Record<string, number>} */
    this.knobs = { opacity: this.value(this.spec.opacity, 'opacity', 1, signals, dt) };
    for (const k of ['speed', 'period', 'value', 'intensity']) if (e[k] !== undefined) this.knobs[k] = this.value(e[k], k, 1, signals, dt);
    this.clock += e.type === 'breathing' ? dt / Math.max(0.05, this.knobs.period ?? 4) : dt * (this.knobs.speed ?? 0);
  }

  /** Draws onto `out` where `lit` says so. @param {Point[]} points @param {Float32Array} out @param {(i: number) => boolean} lit @param {number} time @param {Signals} signals */
  draw(points, out, lit, time, signals) {
    const e = this.effect, make = EFFECTS[e?.type], blend = BLEND[this.spec.blend ?? 'normal'] ?? BLEND.normal, a = clamp01(this.knobs?.opacity ?? 1);
    if (!make || this.spec.enabled === false || a <= 0) return;
    const at = make({ e, knob: (key, other) => this.knobs?.[key] ?? other, clock: this.clock, time, points, lit, signals });
    for (let i = 0; i < points.length; i++) {
      const c = lit(i) ? at(points[i], i) : null;
      if (!c) continue;
      for (let k = 0; k < 3; k++) { const d = out[i * 3 + k]; out[i * 3 + k] = clamp01(d + (blend(d, c[k]) - d) * a); }
    }
  }
}

/** The layers of one list, those that were there going on where they were. @param {Layer[]} before @param {any[]} specs */
function relayer(before, specs) {
  const left = [...before];
  return specs.map((spec, i) => {
    const fits = (/** @type {Layer | undefined} */ l) => l !== undefined && left.includes(l) && l.spec.effect?.type === spec.effect?.type;
    const old = [before[i], ...before.filter((l) => l.spec.name && l.spec.name === spec.name)].find(fits);
    if (!old) return new Layer(spec);
    left.splice(left.indexOf(old), 1);
    old.spec = spec;
    return old;
  });
}

/** The PC's lights. */
export class Lights {
  /** @param {any} layout  The answer of `/api/layout`. @param {any[]} groups  Of `/api/groups`. */
  constructor(layout, groups) {
    this.time = 0;
    this.speed = 1;
    /** @type {string | null} */
    this.accent = null;
    /** The colours of the song's cover. @type {string[]} */
    this.album = [];
    /** @type {Set<string>} */
    this.dark = new Set();
    /** @type {Map<string, Layer[]>} */
    this.stacks = new Map();
    /** @type {any} */
    this.scene = { layers: [], reactions: [], devices: {} };
    /** @type {any} */
    this.quick = null;
    /** @type {{ rule: any, start: number }[]} */
    this.playing = [];
    /** Devices shown in plain colours for a while. @type {Map<string, { fill: number[], ranges: { from: number, to: number, color: number[] }[], until: number }>} */
    this.shown = new Map();
    this.groups = groups;
    /** Game effects, animation reactions, the maker games' own looks and the editor's trials (effects.js). */
    this.effects = new Effects();
    /** The keys' names of each keyboard's lights, by device id. @type {Record<string, string[]>} */
    this.names = {};
    this.setLayout(layout);
  }

  /** The lights' names of the devices (`GET /api/devices`), so that areas of keys find them. @param {Record<string, string[]>} names */
  setNames(names) {
    this.names = names;
    this.setLayout({ devices: this.devices, leds: this.leds });
  }

  /** @param {any} layout */
  setLayout(layout) {
    this.devices = layout.devices;
    this.leds = layout.leds;
    /** @type {Point[]} */
    this.points = [];
    /** The same LEDs where they are in their own device. @type {Point[]} */
    this.own = [];
    for (const [d, device] of layout.devices.entries()) {
      let led = device.led_start;
      for (const [z, zone] of device.zones.entries()) {
        for (let i = 0; i < zone.led_count; i++, led++) {
          const [x, y, , , lx, ly] = layout.leds[led];
          const point = { x, y, zone: z, index: i, count: zone.led_count, led: led - device.led_start, device: d };
          this.points.push(point);
          this.own.push({ ...point, x: lx ?? x, y: ly ?? y });
        }
      }
    }
    // The same lights as the animations' drawing takes them (js/lib/animation.js).
    this.effects?.setCells(this.own.map((p, i) => {
      const device = this.devices[p.device], kind = String(device.kind ?? 'other'), name = this.names?.[device.id]?.[p.led];
      return { x: p.x, y: p.y, cx: this.points[i].x, cy: this.points[i].y, seed: lightSeed(device.id, p.led), device: device.id, kind, led: p.led, key: kind === 'keyboard' && name ? placeOf(name) : null, few: kind !== 'keyboard' };
    }));
  }

  /** @param {any} scene @param {any} [quick]  The quick lighting over the linked layers. */
  setScene(scene, quick = null) {
    // Lights off draw without layers, as the service draws them.
    const lit = (/** @type {any} */ all) => all && Object.fromEntries(Object.entries(all).map(([id, own]) => [id, own?.off ? { layers: [], over_linked: false } : own]));
    scene = { ...scene, devices: lit(scene.devices), groups: lit(scene.groups) };
    this.scene = scene;
    this.quick = quick;
    /** @type {[string, any[]][]} */
    const lists = [['', quick ? [{ name: quick.name, effect: quick.effect, accent: quick.accent }] : scene.layers ?? []]];
    for (const kind of ['devices', 'groups']) {
      for (const [id, own] of Object.entries(scene[kind] ?? {})) lists.push([`${kind}/${id}/below`, own.below ?? []], [`${kind}/${id}`, own.layers ?? []]);
    }
    this.stacks = new Map(lists.map(([key, specs]) => [key, relayer(this.stacks.get(key) ?? [], specs)]));
  }

  /** An event happened: its reactions play, and the game effects that count it. @param {string} name @param {number} [value] */
  event(name, value = 1) {
    const hit = (/** @type {string} */ p) => p === '*' || p === name || (p.endsWith('*') && name.startsWith(p.slice(0, -1)));
    const rules = (this.scene.reactions ?? []).filter((/** @type {any} */ r) => r.enabled !== false && hit(r.event));
    this.playing.push(...rules.map((/** @type {any} */ rule) => ({ rule, start: this.time })));
    this.effects.event(this.scene.game_effects ?? [], name, value, this.time);
    return rules.length;
  }

  /** The editor tries an animation, or an effect at a value (`POST /api/lighting/animations/try`). @param {any} body */
  tryOut(body) {
    if (body?.stop) { this.effects.trial = null; return; }
    if (body?.animation) this.effects.trial = { animation: body.animation, at: this.time, until: this.time + number(body.animation.duration_ms, 1200) / 1000 + 0.5 };
    else if (body?.game_effect) {
      const was = this.effects.trial;
      const same = was?.effect?.id === body.game_effect.id && was?.value === body.value;
      this.effects.trial = { effect: body.game_effect, value: number(body.value, 0), at: same ? was.at : this.time, until: this.time + 10 };
    }
  }

  /** Shows a device in plain colours for a while (docs/develop/api/devices.md, `POST /api/devices/{id}/highlight`). @param {string} id @param {{ ranges?: { start: number, count?: number, color?: string }[], fill?: string, ms?: number }} what */
  highlight(id, { ranges = [], fill = '#000000', ms = 1500 }) {
    this.shown.set(id, {
      fill: colour(fill, '#000000'), until: this.time + Math.min(ms, 10000) / 1000,
      ranges: ranges.map((r) => ({ from: r.start, to: r.start + (r.count ?? 1), color: colour(r.color, '#ffffff') })),
    });
  }

  /** The device ids of a group. @param {string} id @returns {string[]} */
  members(id) { return (this.groups.find((g) => g.id === id)?.members ?? []).map((/** @type {any} */ m) => m.id); }

  /** Moves on by `dt` seconds. @param {number} dt @param {Signals} signals */
  step(dt, signals) {
    this.time += dt;
    this.signals = signals;
    for (const stack of this.stacks.values()) for (const l of stack) l.step(dt * this.speed, signals, this.accent, this.album);
    this.effects.step(this.scene.game_effects ?? [], signals, this.time);
    // A reaction held while its state lasts goes on until the state ends.
    const lasts = (/** @type {any} */ r) => typeof r.hold === 'string' && (signals[r.hold] ?? 0) > 0;
    this.playing = this.playing.filter((p) => this.time - p.start < lengthOf(p.rule.effect) || lasts(p.rule));
  }

  /** The linked layers over some points; `limit` leaves out those only for some devices. @param {Point[]} points @param {Float32Array} out @param {(i: number) => boolean} lit */
  linked(points, out, lit) {
    for (const l of this.stacks.get('') ?? []) {
      const only = l.spec.devices ? new Set(l.spec.devices) : null;
      if (only && points[0]?.device === -1) continue;
      l.draw(points, out, only ? (i) => lit(i) && only.has(this.devices[points[i].device].id) : lit, this.time, this.signals ?? {});
    }
  }

  /** @param {Point[]} points @param {Float32Array} out */
  react(points, out) {
    for (const { rule, start } of this.playing) {
      if (rule.effect?.type === 'animation') {
        if (points !== this.points) continue;
        const held = typeof rule.hold === 'string' && (this.signals?.[rule.hold] ?? 0) > 0, keep = rule.devices ? out.slice() : null;
        paint(out, rule.effect, this.effects.cells, (this.time - start) * 1000, held);
        if (keep) for (let i = 0; i < points.length; i++) if (!rule.devices.includes(this.devices[points[i].device].id)) out.set(keep.subarray(i * 3, i * 3 + 3), i * 3);
        continue;
      }
      const e = rule.effect, t = this.time - start, u = clamp01(t / lengthOf(e)), c = colour(e.color, '#ffbe00'), at = REACTIONS[e.type];
      if (!at || (rule.devices && points[0]?.device === -1)) continue;
      for (let i = 0; i < points.length; i++) {
        if (rule.devices && !rule.devices.includes(this.devices[points[i].device].id)) continue;
        const a = clamp01(at(e, t, u, points[i]));
        for (let k = 0; k < 3; k++) out[i * 3 + k] += (c[k] - out[i * 3 + k]) * a;
      }
    }
  }

  /** The LEDs' colours now, three bytes each, in the layout's order. */
  frame() {
    const n = this.points.length, out = new Float32Array(n * 3), linked = new Float32Array(n * 3), signals = /** @type {Signals} */ (this.signals ?? {});
    const own = this.scene.devices ?? {}, shared = this.scene.groups ?? {};
    /** Which effects of its own a device has, if any. @param {string} id */
    const ownOf = (id) => own[id] ?? Object.entries(shared).find(([g]) => this.members(g).includes(id))?.[1];
    const has = this.devices.map((/** @type {any} */ d) => ownOf(d.id)), dark = this.devices.map((/** @type {any} */ d) => this.dark.has(d.id));
    this.linked(this.points, linked, (i) => { const o = has[this.points[i].device]; return !o || !!o.over_linked; });
    /** Draws one device's or group's own stack. @param {any} stack @param {string} key @param {Point[]} points @param {(i: number) => boolean} mine */
    const draw = (stack, key, points, mine) => {
      const limit = (/** @type {any} */ spec) => (/** @type {number} */ i) => mine(i)
        && (!spec.zones || spec.zones.includes(points[i].zone))
        && (!spec.leds || spec.leds.some((/** @type {[number, number]} */ [a, b]) => points[i].led >= a && points[i].led <= b))
        && (!key.startsWith('groups/') || !spec.devices || spec.devices.includes(this.devices[points[i].device].id));
      for (const l of this.stacks.get(`${key}/below`) ?? []) l.draw(points, out, limit(l.spec), this.time, signals);
      if (stack.over_linked) {
        const blend = BLEND[stack.linked_blend ?? 'normal'] ?? BLEND.normal, a = clamp01(number(stack.linked_opacity, 1));
        for (let i = 0; i < n; i++) if (mine(i)) for (let k = i * 3; k < i * 3 + 3; k++) out[k] = clamp01(out[k] + (blend(out[k], linked[k]) - out[k]) * a);
      }
      for (const l of this.stacks.get(key) ?? []) l.draw(points, out, limit(l.spec), this.time, signals);
    };
    for (let i = 0; i < n; i++) if (!has[this.points[i].device]) for (let k = i * 3; k < i * 3 + 3; k++) out[k] = linked[k];
    for (const [id, stack] of Object.entries(shared)) {
      const members = this.members(id), mine = this.devices.map((/** @type {any} */ d) => members.includes(d.id) && !own[d.id]);
      draw(stack, `groups/${id}`, this.across(members), (i) => mine[this.points[i].device]);
    }
    for (const [id, stack] of Object.entries(own)) {
      const d = this.devices.findIndex((/** @type {any} */ x) => x.id === id);
      if (d >= 0) draw(stack, `devices/${id}`, this.own, (i) => this.own[i].device === d);
    }
    // What lies over the layers: `under` game effects, the game's own lighting, game effects, reactions, a trial.
    const effects = this.scene.game_effects ?? [], signals2 = this.signals ?? {};
    this.effects.draw(out, effects, signals2, this.time, true);
    this.effects.drawOwn(out, takenOver(this.scene), signals2, this.time);
    this.effects.draw(out, effects, signals2, this.time, false);
    this.react(this.points, out);
    this.effects.drawTrial(out, this.time);
    for (const [id, { fill, ranges, until }] of this.shown) {
      if (until <= this.time) { this.shown.delete(id); continue; }
      for (const [i, p] of this.points.entries()) if (this.devices[p.device].id === id) out.set(ranges.findLast((r) => p.led >= r.from && p.led < r.to)?.color ?? fill, i * 3);
    }
    return Uint8Array.from(out, (v, i) => (dark[this.points[Math.floor(i / 3)].device] ? 0 : toByte(v)));
  }

  /** The points stretched over the box round some devices, half a step in from each side. @param {string[]} ids */
  across(ids) {
    const mine = this.points.filter((p) => ids.includes(this.devices[p.device].id));
    const span = (/** @type {number[]} */ v) => {
      const lo = Math.min(...v), size = Math.max(...v) - lo, half = 0.5 / Math.max(1, new Set(v.map((x) => x.toFixed(3))).size);
      return (/** @type {number} */ x) => (size > 1e-6 ? half + ((x - lo) / size) * (1 - 2 * half) : 0.5);
    };
    const fx = span(mine.map((p) => p.x)), fy = span(mine.map((p) => p.y));
    return this.points.map((p) => (ids.includes(this.devices[p.device].id) ? { ...p, x: fx(p.x), y: fy(p.y) } : p));
  }

  /** A picture of the canvas behind the devices. @param {[number, number, number, number]} view  Left, top, right, bottom. @param {number} cols @param {number} rows */
  picture([l, t, r, b], cols, rows) {
    /** @type {Point[]} */
    const points = [];
    for (let y = 0; y < rows; y++) {
      for (let x = 0; x < cols; x++) points.push({ x: l + ((x + 0.5) / cols) * (r - l), y: t + ((y + 0.5) / rows) * (b - t), zone: 0, index: 0, count: 1, led: y * cols + x, device: -1 });
    }
    const out = new Float32Array(points.length * 3);
    this.linked(points, out, () => true);
    this.react(points, out);
    return Uint8Array.from(out, toByte);
  }
}
