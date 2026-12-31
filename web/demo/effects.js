// @ts-check
// The demo's lights for what the contract of game effects adds: animation reactions,
// effects from a game's values with their levels (docs/develop/api/scene.md), the
// looks of the games that light through a maker's program, and the editor's trials.
// All drawn with js/lib/animation.js, as the website's previews are. A smaller copy of
// the service's rules: enough to show how it works, not every corner of it.

import { drawAnimation } from '../js/lib/animation.js';
import { inArea } from '../js/lib/areas.js';
import { MAKER_GAMES, fullName } from './match.js';

/** @typedef {import('../js/lib/animation.js').Light} Cell */
/** @typedef {Record<string, number>} Signals */

const clamp01 = (/** @type {number} */ v) => (v < 0 ? 0 : v > 1 ? 1 : v);
const num = (/** @type {unknown} */ v, /** @type {number} */ d) => (typeof v === 'number' && Number.isFinite(v) ? v : d);

/** Draws an animation onto `out` (0..1 colours, three a light). @param {Float32Array} out @param {any} a @param {Cell[]} cells @param {number} ms @param {boolean} held @param {number} [alpha] */
export function paint(out, a, cells, ms, held, alpha = 1) {
  if (!a || alpha <= 0) return;
  const got = drawAnimation(a, cells, ms, { held });
  for (let i = 0; i < cells.length; i++) {
    const [r, g, b, c] = got[i], k = clamp01(c * alpha);
    if (k <= 0) continue;
    out[i * 3] += (r / 255 - out[i * 3]) * k;
    out[i * 3 + 1] += (g / 255 - out[i * 3 + 1]) * k;
    out[i * 3 + 2] += (b / 255 - out[i * 3 + 2]) * k;
  }
}

/** The level a value is in: the last whose `from` it reached, -1 below the first. @param {any[]} levels @param {number} v */
export function levelAt(levels, v) {
  let at = -1;
  for (let i = 0; i < levels.length; i++) if (v >= num(levels[i]?.from, 0)) at = i;
  return at;
}

/** Whether an effect's "only while" holds. @param {any} only @param {Signals} s */
function holds(only, s) {
  if (!only || !Array.isArray(only.rules) || !only.rules.length) return true;
  const ok = only.rules.map((/** @type {any} */ r) => {
    const v = s[r.signal];
    if (typeof v !== 'number') return false;
    return (r.above === undefined || v >= r.above) && (r.below === undefined || v <= r.below);
  });
  return only.match === 'any' ? ok.some(Boolean) : ok.every(Boolean);
}

/** What one effect is doing. */
class Running {
  constructor() {
    /** The level now, -1 for none. */
    this.level = -1;
    /** When it got there, seconds. */
    this.since = 0;
    /** A level that plays once: which and since when. @type {{ level: number, at: number } | null} */
    this.once = null;
    /** Values with their times, for a change. @type {[number, number][]} */
    this.past = [];
    /** When the event came, for a count. @type {number[]} */
    this.times = [];
    this.seen = false;
    this.lastEvent = -Infinity;
  }
}

export class Effects {
  constructor() {
    /** @type {Cell[]} */
    this.cells = [];
    /** @type {Map<string, Running>} */
    this.running = new Map();
    /** A trial from the editor: an animation once, or an effect at a value until `until`. @type {{ animation?: any, effect?: any, value?: number, at: number, until: number } | null} */
    this.trial = null;
    /** Names of maker games said, playing their own look. @type {{ a: any, at: number }[]} */
    this.said = [];
    /** Their states, as signals. @type {Signals} */
    this.states = {};
  }

  /** @param {Cell[]} cells */
  setCells(cells) { this.cells = cells; }

  /** The value an effect looks at. @param {any} e @param {Signals} s */
  valueOf(e, s) {
    const w = e.when ?? {};
    const v = s[w.signal];
    if (typeof v !== 'number') return null;
    if (typeof w.of === 'number') return w.of ? (v / w.of) * 100 : null;
    return v;
  }

  /** Moves the effects on. @param {any[]} effects @param {Signals} s @param {number} time */
  step(effects, s, time) {
    const keep = new Set();
    for (const e of effects) {
      if (!e?.id || e.enabled === false) continue;
      keep.add(e.id);
      const r = this.running.get(e.id) ?? new Running();
      this.running.set(e.id, r);
      const levels = Array.isArray(e.levels) ? e.levels : [];
      const w = e.when ?? {};
      if (w.type === 'value') {
        const v = this.valueOf(e, s);
        if (v === null) { r.level = -1; continue; }
        let at = levelAt(levels, v);
        // Back over a border only past the margin.
        const m = num(e.margin, 0);
        if (r.seen && at !== r.level && m > 0 && r.level >= 0) {
          const border = at < r.level ? num(levels[r.level]?.from, 0) : num(levels[at]?.from, 0);
          if (Math.abs(v - border) < m) at = r.level;
        }
        if (at !== r.level) {
          const rising = at > r.level;
          const lv = levels[at];
          if (r.seen && lv && lv.play === 'once' && (lv.entered === 'rising' ? rising : lv.entered === 'falling' ? !rising : true)) r.once = { level: at, at: time };
          r.level = at;
          r.since = time;
        }
        r.seen = true;
      } else if (w.type === 'change') {
        const v = s[w.signal];
        if (typeof v !== 'number') continue;
        r.past.push([time, v]);
        const within = num(w.within_ms, 1000) / 1000;
        while (r.past.length > 2 && time - r.past[0][0] > within) r.past.shift();
        const d = v - r.past[0][1];
        const amount = w.way === 'up' ? d : w.way === 'down' ? -d : Math.abs(d);
        const at = levelAt(levels, amount);
        if (at >= 0 && (!r.once || at > r.once.level || time - r.once.at > within)) { r.once = { level: at, at: time }; r.past = [[time, v]]; }
      }
    }
    for (const id of this.running.keys()) if (!keep.has(id)) this.running.delete(id);
    if (this.trial && time > this.trial.until) this.trial = null;
    this.said = this.said.filter((x) => time - x.at < 20);
  }

  /** An event came: effects counting it play. @param {any[]} effects @param {string} name @param {number} value @param {number} time */
  event(effects, name, value, time) {
    for (const e of effects) {
      if (e?.enabled === false || e?.when?.type !== 'event' || e.when.event !== name) continue;
      const r = this.running.get(e.id) ?? new Running();
      this.running.set(e.id, r);
      if (time - r.lastEvent < 0.334) continue;
      r.lastEvent = time;
      let amount = value;
      if (typeof e.when.count_ms === 'number') {
        r.times = [...r.times.filter((t) => time - t < e.when.count_ms / 1000), time];
        amount = r.times.length;
      }
      const at = levelAt(e.levels ?? [], amount);
      if (at >= 0) r.once = { level: at, at: time };
    }
  }

  /**
   * A maker game's name tried on the games page: with nothing of the profile taking
   * it over, the look Candela has for it plays (a state for 3 s). The demo's games
   * say their names all the time, but their own looks only show when tried, so that
   * what the visitor sets stays in view.
   * @param {string} full @param {number} time @param {boolean} taken
   */
  tryName(full, time, taken) {
    for (const g of MAKER_GAMES) {
      const n = g.names.find((x) => fullName(g.id, x.name) === full);
      if (!n) continue;
      if (n.kind === 'state') this.states[full] = time + 3;
      else if (n.animation && !taken) this.said.push({ a: n.animation, at: time });
    }
  }

  /** Draws one effect. @param {Float32Array} out @param {any} e @param {Running | null} r @param {Signals} s @param {number} time @param {number | null} [forced] */
  drawEffect(out, e, r, s, time, forced = null) {
    const levels = Array.isArray(e.levels) ? e.levels : [];
    if (!holds(e.only, s) && forced === null) return;
    const w = e.when ?? {};
    if (w.type !== 'value') {
      const once = forced !== null ? { level: levelAt(levels, forced), at: this.trial?.at ?? time } : r?.once;
      if (!once || once.level < 0) return;
      const lv = levels[once.level];
      if (!lv?.animation) return;
      paint(out, lv.animation, this.cells, (time - once.at) * 1000, false, num(lv.opacity, 1));
      return;
    }
    const v = forced ?? this.valueOf(e, s);
    if (v === null) return;
    const at = forced !== null ? levelAt(levels, v) : r?.level ?? -1;
    if (r?.once && forced === null) {
      const lv = levels[r.once.level];
      if (lv?.animation) paint(out, lv.animation, this.cells, (time - r.once.at) * 1000, false, num(lv.opacity, 1));
    }
    if (at < 0) return;
    const lv = levels[at];
    if (!lv?.animation || lv.play === 'once') return;
    const ms = (time - (r?.since ?? 0)) * 1000;
    if (e.bar) { this.drawBar(out, e, v, ms); return; }
    paint(out, lv.animation, this.cells, ms, true, num(lv.opacity, 1) * (e.blend && levels[at + 1] ? 1 - this.between(levels, at, v) : 1));
    if (e.blend && levels[at + 1]?.animation) paint(out, levels[at + 1].animation, this.cells, ms, true, num(levels[at + 1].opacity, 1) * this.between(levels, at, v));
  }

  /** How far a value is from one level's `from` to the next's. @param {any[]} levels @param {number} at @param {number} v */
  between(levels, at, v) {
    const a = num(levels[at]?.from, 0), b = num(levels[at + 1]?.from, a + 1);
    return clamp01((v - a) / ((b - a) || 1));
  }

  /** An effect as a bar: the lights up to the value, each in the level its own value is in. @param {Float32Array} out @param {any} e @param {number} v @param {number} ms */
  drawBar(out, e, v, ms) {
    const bar = e.bar, levels = e.levels, from = num(bar.from, 0), to = num(bar.to, 100), angle = (num(bar.angle, 0) * Math.PI) / 180;
    const c = Math.cos(angle), s = Math.sin(angle), lo = Math.min(0, c, s, c + s), span = Math.max(1e-6, Math.max(0, c, s, c + s) - lo);
    const k = clamp01((v - from) / ((to - from) || 1));
    for (let li = 0; li < levels.length; li++) {
      const a = levels[li]?.animation;
      if (!a) continue;
      const own = new Float32Array(this.cells.length * 3);
      paint(own, a, this.cells, ms, true, 1);
      for (let i = 0; i < this.cells.length; i++) {
        const cell = this.cells[i];
        if (a.tracks?.length && !a.tracks.some((/** @type {any} */ t) => inArea(cell, t.area))) continue;
        const p = ((bar.fit === 'canvas' ? (cell.cx ?? cell.x) : cell.x) * c + (bar.fit === 'canvas' ? (cell.cy ?? cell.y) : cell.y) * s - lo) / span;
        const cellValue = from + p * (to - from);
        const level = bar.whole ? levelAt(levels, v) : levelAt(levels, cellValue);
        if (level !== li) continue;
        const show = clamp01((k - p) * 12 + 1);
        if (show <= 0) continue;
        for (let q = 0; q < 3; q++) out[i * 3 + q] += (own[i * 3 + q] - out[i * 3 + q]) * show * num(levels[li].opacity, 1);
      }
    }
  }

  /**
   * Draws the effects of the profile: `under` ones (beneath the game's own lighting)
   * or the others.
   * @param {Float32Array} out @param {any[]} effects @param {Signals} s @param {number} time @param {boolean} under
   */
  draw(out, effects, s, time, under) {
    for (const e of effects) {
      if (!e || e.enabled === false || !!e.under !== under) continue;
      if (this.trial?.effect && this.trial.effect.id === e.id) continue;
      this.drawEffect(out, e, this.running.get(e.id) ?? null, s, time);
    }
    if (!under && this.trial?.effect) this.drawEffect(out, this.trial.effect, null, s, time, num(this.trial.value, 0));
  }

  /** The maker games' own lighting: states that are on, names just said. @param {Float32Array} out @param {Set<string>} taken  Names the profile takes over. @param {Signals} s @param {number} time */
  drawOwn(out, taken, s, time) {
    for (const g of MAKER_GAMES) {
      for (const n of g.names) {
        const full = fullName(g.id, n.name);
        if (n.kind !== 'state' || !n.animation || taken.has(full) || !((this.states[full] ?? 0) > time)) continue;
        paint(out, n.animation, this.cells, time * 1000, true, n.under ? 0.8 : 1);
      }
    }
    for (const x of this.said) paint(out, x.a, this.cells, (time - x.at) * 1000, false);
  }

  /** The editor's trial of an animation, over everything. @param {Float32Array} out @param {number} time */
  drawTrial(out, time) {
    if (this.trial?.animation) paint(out, this.trial.animation, this.cells, (time - this.trial.at) * 1000, false);
  }
}

/** The full names a profile's rules take over: the events of its reactions, the signals and events of its game effects. @param {any} scene */
export function takenOver(scene) {
  const out = new Set();
  for (const r of scene?.reactions ?? []) if (typeof r?.event === 'string') out.add(r.event);
  for (const e of scene?.game_effects ?? []) { if (e?.when?.signal) out.add(e.when.signal); if (e?.when?.event) out.add(e.when.event); }
  return out;
}
