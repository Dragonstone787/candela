// @ts-check
// Effects made from a game's values (contract section 4), as the website changes them:
// the range a level bar shows, which level a value is in, levels added, split, removed
// and their borders moved, the fields left out when they have their default, and the
// game's effects among a scene's. No DOM.

import { clamp, isObj, num } from './util.js';

export const MOST_EFFECTS = 64;
export const MOST_LEVELS = 16;
export const MOST_ONLY = 8;

/**
 * A signal of a game, as `GET /api/games` lists it (its name in full).
 * @typedef {{ name: string, description?: string, unit?: string | null, range?: [number, number] | null, state?: boolean }} Signal
 */

/** A signal's own name, without the game's id: `cs2.health` → `health`. @param {string} name */
export const shortName = (name) => String(name).replace(/^[^.]*\./, '');

/** The game's effects in a scene, in their order. @param {any} scene @param {string} game */
export function effectsOf(scene, game) {
  return (Array.isArray(scene?.game_effects) ? scene.game_effects : []).filter((e) => isObj(e) && e.game === game);
}

/** A signal's range, `[0, 1]` when it says none. @param {Signal | undefined | null} s @returns {[number, number]} */
export function rangeOf(s) {
  const r = Array.isArray(s?.range) ? s.range.map(Number) : null;
  return r && Number.isFinite(r[0]) && Number.isFinite(r[1]) && r[1] > r[0] ? [r[0], r[1]] : [0, 1];
}

/** Whether a signal is a share from 0 to 1 (shown in percent). @param {Signal | undefined | null} s */
export const isShare = (s) => { const [a, b] = rangeOf(s); return a === 0 && b === 1 && !s?.unit; };

/**
 * The signals the value of `s` can be shown as a share of: the game's highest values
 * in the same unit (`max_rpm` for `rpm`), and the one chosen already.
 * @param {Signal | undefined | null} s @param {Signal[]} signals @param {string} [chosen]
 */
export function wholesOf(s, signals, chosen = '') {
  const unit = s?.unit || '';
  return signals.filter((x) => x.name !== s?.name && (x.name === chosen
    || (!isShare(x) && (x.unit || '') === unit && /(^|_)(max|maximum|total|capacity)(_|$)/.test(shortName(x.name)))));
}

/**
 * The range the level bar of an effect shows: the signal's for a value (0 to 100 with
 * `of`), up to its span for a change, the count for an event counted, else 0 to 1.
 * @param {any} effect @param {Signal[]} signals @returns {[number, number]}
 */
export function barRange(effect, signals) {
  const w = effect?.when ?? {};
  const s = signals.find((x) => x.name === w.signal);
  if (w.type === 'value') return w.of ? [0, 100] : rangeOf(s);
  if (w.type === 'change') { const [a, b] = rangeOf(s); return [0, b - a]; }
  if (w.type === 'event') return w.count_ms ? [0, 10] : [0, 1];
  return [0, 1];
}

/** Which level a value is in (-1: below the first). @param {any[]} levels @param {number} v */
export function levelAt(levels, v) {
  let at = -1;
  for (let i = 0; i < levels.length; i++) if (v >= num(levels[i]?.from, 0)) at = i;
  return at;
}

/** A step of the bar's range for its borders: a hundredth of it, in whole numbers when the range is wide. @param {[number, number]} r */
export function stepOf(r) {
  const span = r[1] - r[0];
  if (span >= 200) return Math.max(1, Math.round(span / 100));
  if (span >= 20) return 1;
  if (span >= 2) return 0.1;
  return 0.01;
}

/** A number on the grid of `step`, without the float's crumbs. @param {number} v @param {number} step */
export const onStep = (v, step) => Math.round(Math.round(v / step) * step * 1e6) / 1e6;

/**
 * The levels with level `i`'s border at `from`, kept between its neighbours'.
 * @param {any[]} levels @param {number} i @param {number} from @param {[number, number]} range
 */
export function withBorder(levels, i, from, range) {
  const step = stepOf(range);
  const lo = i > 0 ? num(levels[i - 1].from) + step : -Infinity;
  const hi = i < levels.length - 1 ? num(levels[i + 1].from) - step : Infinity;
  const v = onStep(clamp(from, Math.max(lo, range[0] - (range[1] - range[0])), Math.min(hi, range[1] + (range[1] - range[0]))), step);
  return levels.map((l, k) => (k === i ? { ...l, from: v } : l));
}

/**
 * Level `i` split in two at the middle of what it covers; the new one starts with a copy
 * of its look. Resolves to the levels and the new one's place.
 * @param {any[]} levels @param {number} i @param {[number, number]} range
 */
export function splitLevel(levels, i, range) {
  if (levels.length >= MOST_LEVELS) return { levels, index: i };
  const from = num(levels[i]?.from, range[0]);
  const to = i < levels.length - 1 ? num(levels[i + 1].from) : Math.max(range[1], from + stepOf(range) * 2);
  const at = onStep((from + to) / 2, stepOf(range));
  if (at <= from || at >= to) return { levels, index: i };
  const copy = structuredClone(levels[i]);
  copy.from = at;
  return { levels: [...levels.slice(0, i + 1), copy, ...levels.slice(i + 1)], index: i + 1 };
}

/** A level added above the last one, halfway to the top of the range (empty: it shows nothing). @param {any[]} levels @param {[number, number]} range */
export function addLevel(levels, range) {
  if (levels.length >= MOST_LEVELS) return { levels, index: levels.length - 1 };
  if (!levels.length) return { levels: [{ from: range[0] }], index: 0 };
  const last = num(levels.at(-1).from, range[0]);
  const step = stepOf(range);
  const at = onStep(last < range[1] ? (last + range[1]) / 2 : last + step * 10, step);
  return { levels: [...levels, { from: at > last ? at : last + step }], index: levels.length };
}

/** Without level `i`; the last one stays. @param {any[]} levels @param {number} i */
export function removeLevel(levels, i) {
  if (levels.length <= 1) return levels;
  return levels.filter((_, k) => k !== i);
}

/** The levels in ascending order of `from`, each `from` once. @param {any[]} levels */
export function sortLevels(levels) {
  return [...levels].sort((a, b) => num(a.from) - num(b.from)).filter((l, i, all) => i === 0 || num(l.from) !== num(all[i - 1].from));
}

/**
 * The effect as it is kept: fields with their default left out, the limits kept.
 * @param {any} e @param {(a: any) => any} [cleanAnim]  How an animation is kept (lib/animations.js, cleanAnimation).
 */
export function cleanEffect(e, cleanAnim = (a) => a) {
  const out = /** @type {any} */ ({ id: String(e.id), name: String(e.name ?? '').slice(0, 64), enabled: e.enabled !== false, game: e.game, when: cleanWhen(e.when) });
  out.levels = sortLevels((Array.isArray(e.levels) ? e.levels : []).filter(isObj)).slice(0, MOST_LEVELS).map((l) => {
    const lv = /** @type {any} */ ({ from: num(l.from, 0) });
    if (isObj(l.animation)) lv.animation = cleanAnim(l.animation);
    if (l.opacity !== undefined && num(l.opacity, 1) < 1) lv.opacity = clamp(num(l.opacity, 1), 0, 1);
    if (out.when.type === 'value' && l.play === 'once') {
      lv.play = 'once';
      if (l.entered === 'rising' || l.entered === 'falling') lv.entered = l.entered;
    }
    return lv;
  });
  if (!out.levels.length) out.levels = [{ from: 0 }];
  if (num(e.margin, 0) > 0) out.margin = num(e.margin, 0);
  const value = out.when.type === 'value';
  if (value && e.blend) out.blend = true;
  if (value && isObj(e.bar)) {
    const b = e.bar;
    out.bar = { from: num(b.from, 0), to: num(b.to, 100) };
    if (out.bar.to === out.bar.from) out.bar.to += 1;
    if (num(b.angle, 0)) out.bar.angle = num(b.angle, 0);
    if (b.fit && b.fit !== 'area') out.bar.fit = b.fit;
    if (b.whole) out.bar.whole = true;
  }
  if (isObj(e.only) && Array.isArray(e.only.rules) && e.only.rules.length) {
    const rules = e.only.rules.filter((r) => isObj(r) && typeof r.signal === 'string' && r.signal).slice(0, MOST_ONLY).map((r) => ({
      signal: r.signal, ...(Number.isFinite(Number(r.above)) && r.above !== null && r.above !== '' ? { above: Number(r.above) } : {}),
      ...(Number.isFinite(Number(r.below)) && r.below !== null && r.below !== '' ? { below: Number(r.below) } : {}),
    }));
    if (rules.length) out.only = { match: e.only.match === 'any' ? 'any' : 'all', rules };
  }
  if (e.under) out.under = true;
  return out;
}

/** @param {any} w */
function cleanWhen(w) {
  if (w?.type === 'change') return { type: 'change', signal: String(w.signal ?? ''), way: ['up', 'down'].includes(w.way) ? w.way : 'any', within_ms: Math.round(clamp(num(w.within_ms, 1000), 100, 600000)) };
  if (w?.type === 'event') return { type: 'event', event: String(w.event ?? ''), ...(num(w.count_ms, 0) > 0 ? { count_ms: Math.round(clamp(num(w.count_ms), 100, 600000)) } : {}) };
  return { type: 'value', signal: String(w?.signal ?? ''), ...(typeof w?.of === 'string' && w.of ? { of: w.of } : {}) };
}

/** A new effect's id, not taken in the scene. @param {any[]} all */
export function newEffectId(all) {
  const taken = new Set(all.map((e) => e?.id));
  for (;;) { const id = Math.random().toString(36).slice(2, 6); if (!taken.has(id)) return id; }
}

/** The scene's effects with one changed (null: removed), others as they are. @param {any[]} all @param {string} id @param {any} next */
export function withEffect(all, id, next) {
  const i = all.findIndex((e) => e?.id === id);
  if (next === null) return all.filter((e) => e?.id !== id);
  if (i < 0) return [...all, next].slice(-MOST_EFFECTS);
  return all.map((e, k) => (k === i ? next : e));
}

/**
 * The effect moved among the game's own by `by` places (later ones are drawn over
 * earlier ones); other games' effects keep their places.
 * @param {any[]} all @param {string} id @param {number} by
 */
export function moveEffect(all, id, by) {
  const i = all.findIndex((e) => e?.id === id);
  if (i < 0) return all;
  const game = all[i].game;
  const mine = all.map((e, k) => (e?.game === game ? k : -1)).filter((k) => k >= 0);
  const at = mine.indexOf(i), to = mine[clamp(at + by, 0, mine.length - 1)];
  if (to === i) return all;
  const out = [...all];
  [out[i], out[to]] = [out[to], out[i]];
  return out;
}

/** The colours an effect's levels show, for its strip in a row: each level's first colour (none: dark). @param {any} e */
export function levelStrip(e) {
  return (Array.isArray(e?.levels) ? e.levels : []).map((l) => {
    const t = l?.animation?.tracks?.find((/** @type {any} */ x) => Array.isArray(x?.colors) && x.colors.length);
    return t ? String(t.colors[0]) : null;
  });
}

/** The value an effect looks at, from the game's values now (null: not there). @param {any} e @param {Record<string, number> | null | undefined} values */
export function valueNow(e, values) {
  const w = e?.when;
  if (!values || w?.type !== 'value') return null;
  const v = values[w.signal];
  if (typeof v !== 'number' || !Number.isFinite(v)) return null;
  if (!w.of) return v;
  const whole = values[w.of];
  return typeof whole === 'number' && Number.isFinite(whole) && whole !== 0 ? (v / whole) * 100 : null;
}
