// @ts-check
// Changes to the made-up graphics cards (docs/develop/api/gpu.md, gpu-presets.md): a change goes
// on trial and comes back by itself unless it is kept, presets keep sets of values, and the
// readings follow: more clock, or a lower power limit with less heat.

import { clamp, clone, isObj, num } from '../js/lib/util.js';
import { POWER_LIMIT, round } from './pc.js';

/** @typedef {import('./service.js').DemoService} DemoService */
/** @typedef {Record<string, number | null>} Tuned  By field, `core_offset_mhz`; what isn't in it is the card's default. */

/** A card's settings: each control with the name it has in the card. @param {any} card @returns {[string, any][]} */
const controls = (card) => Object.entries(card).filter(([, c]) => isObj(c) && typeof c.field === 'string');
/** What a control stands at untouched. @param {any} c */
const usual = (c) => c.default ?? c.current;

/**
 * The first card's readings with what is set on it. @param {Record<string, number>} all  By id. @param {Tuned} v
 */
export function tuned(all, v) {
  const p = 'nvml/pci-1-0-0/', load = (all[`${p}load`] ?? 0) / 100, was = all[`${p}power`], asked = was * (1 + num(v.core_offset_mhz) / 9000 * load), limit = num(v.power_limit_w, POWER_LIMIT), watts = Math.min(asked, limit);
  if (was === undefined || !Object.keys(v).length) return all;
  // Less power than it would take costs clock, and heat.
  const held = (watts / asked) ** 0.35, cooler = (watts - was) * 0.045, out = { ...all };
  const put = (/** @type {string} */ id, /** @type {number} */ x, /** @type {number} */ step) => { if (all[p + id] !== undefined) out[p + id] = round(x, step); };
  put('power', watts, 0.1);
  put('power_limit', limit, 1);
  put('clock_graphics', clamp((all[`${p}clock_graphics`] + num(v.core_offset_mhz) * load) * held, 210, num(v.core_clock_max_mhz, 3090)), 15);
  put('clock_memory', all[`${p}clock_memory`] + num(v.mem_offset_mhz) * (load > 0.05 ? 1 : 0), 1);
  put('temp', all[`${p}temp`] + cooler, 1);
  for (const id of Object.keys(all)) if (/^(asus_power|wireview)\/.*(power|watts|current|current_max|_amps)$/.test(id)) out[id] = round(all[id] * (watts / was), 0.01);
  return out;
}

/** The values set on a card now, those on trial too. @param {DemoService} s @param {string} id @returns {Tuned} */
export function valuesOf(s, id) {
  const trial = s.trials.get(id);
  if (trial && trial.until <= s.now()) s.trials.delete(id);
  return s.trials.get(id)?.values ?? s.state.gpu.values[id] ?? {};
}

/** The cards of `GET /api/gpu` with what is set on them. @param {DemoService} s @param {any} d */
export function cardsOf(s, d) {
  const left = (/** @type {number} */ until) => ({ seconds_left: round(until - s.now(), 0.1) });
  for (const card of d.gpus) {
    const values = valuesOf(s, card.id), saved = s.state.gpu.values[card.id] ?? {};
    for (const [, c] of controls(card)) {
      const v = values[c.field];
      if (v !== undefined) Object.assign(c, { current: v ?? c.max, changed: v !== usual(c), ...(c.takes_no_limit ? { no_limit: v === null } : {}) });
      c.saved = saved[c.field] ?? null;
    }
    d.presets[card.id] = presets(s, card.id);
  }
  return { ...d, apply_at_start: s.state.gpu.at_start, apply_after_sleep: s.state.gpu.after_sleep, trials: Object.fromEntries([...s.trials].map(([id, t]) => [id, left(t.until)])) };
}

/** @param {DemoService} s @param {string} id */
async function cardOf(s, id) {
  const card = (await s.gpus()).gpus.find((/** @type {any} */ g) => g.id === id);
  if (!card) throw s.refuse(404, 'there is no such graphics card');
  return card;
}

/** Values checked against the card. @param {DemoService} s @param {any} card @param {any} values @returns {Tuned} */
function checked(s, card, values) {
  const all = controls(card).map(([, c]) => c);
  /** @type {Tuned} */
  const out = {};
  for (const [field, v] of Object.entries(values)) {
    const c = all.find((x) => x.field === field);
    if (!c) throw s.refuse(400, `unknown setting "${field}"`);
    if (v !== null && (typeof v !== 'number' || v < c.min || v > c.max)) throw s.refuse(400, `${field}: ${c.min} to ${c.max} ${c.unit}`);
    out[field] = /** @type {number | null} */ (v);
  }
  return out;
}

/** What the readings follow, from now on (and `back` after `until`). @param {DemoService} s @param {string} id @param {Tuned} values @param {{ until: number, back: Tuned }} [trial] */
function follow(s, id, values, trial) {
  if (id !== 'demo:gpu0') return;
  s.readings.tune([{ from: s.now(), values }, ...(trial ? [{ from: trial.until, values: trial.back }] : [])]);
}

/** `PUT /api/gpu/{id}`: the values of `body`, for `confirm_s` seconds or for good. @param {DemoService} s @param {string} id @param {any} body */
export async function change(s, id, { confirm_s: confirm, ...body }) {
  const card = await cardOf(s, id), wanted = checked(s, card, body), waits = s.trials.get(id);
  if (waits && confirm === undefined) throw s.refuse(409, 'a change on this card waits to be kept');
  const all = controls(card), values = { ...valuesOf(s, id), ...wanted };
  for (const [, c] of all) if (values[c.field] === usual(c) || (values[c.field] === null && !c.takes_no_limit)) delete values[c.field];
  const back = s.state.gpu.values[id] ?? {};
  if (confirm === undefined) { s.state.gpu.values[id] = values; follow(s, id, values); s.changed(); } else {
    const until = s.now() + clamp(num(confirm, 15), 1, 60);
    s.trials.set(id, { values, until });
    follow(s, id, values, { until, back });
  }
  return {
    ok: true, skipped: [], factory: null, trial: confirm === undefined ? null : { seconds_left: num(confirm, 15) },
    results: Object.entries(wanted).map(([field, v]) => ({ setting: all.find(([, c]) => c.field === field)?.[0], field, requested: v, applied: v, written: true, ok: true, error: null })), gpu: await cardOf(s, id),
  };
}

/** Keeps the change on trial, or puts back what was there. @param {DemoService} s @param {string} id @param {boolean} keep */
export async function settle(s, id, keep) {
  valuesOf(s, id);
  const trial = s.trials.get(id);
  if (!trial) throw s.refuse(409, 'no change on this card waits: it was undone when the time ran out');
  s.trials.delete(id);
  if (keep) s.state.gpu.values[id] = trial.values;
  follow(s, id, s.state.gpu.values[id] ?? {});
  s.changed();
  return keep ? s.gpus() : { ok: true, results: [], skipped: [], factory: null, trial: null, gpu: await cardOf(s, id) };
}

/** `POST /api/gpu/{id}/reset`. @param {DemoService} s @param {string} id */
export async function reset(s, id) {
  await cardOf(s, id);
  s.trials.delete(id);
  delete s.state.gpu.values[id];
  follow(s, id, {});
  s.changed();
  return { ok: true, results: [], skipped: [], factory: null, trial: null, gpu: await cardOf(s, id) };
}

/* ─── Presets ─── */

/** A card's presets, its defaults first. @param {DemoService} s @param {string} id */
const presets = (s, id) => [...clone(s.recorded['/api/gpu'].is.presets[id] ?? []), ...clone(s.state.gpu.presets[id] ?? [])];

/** @param {DemoService} s @param {string} id @param {string} name @param {string} [except] */
function named(s, id, name, except) {
  const n = String(name ?? '').trim();
  if (!n || n.length > 40) throw s.refuse(400, 'a preset’s name has 1 to 40 characters');
  if (presets(s, id).some((p) => p.id !== except && p.name.toLowerCase() === n.toLowerCase())) throw s.refuse(400, `there is a preset named "${n}" already`);
  return n;
}

/** Adds, changes or deletes a preset. @param {DemoService} s @param {string} id @param {string | null} preset  Null: a new one. @param {any} body  Null: away with it. */
export async function setPreset(s, id, preset, body) {
  const card = await cardOf(s, id), list = s.state.gpu.presets[id] ??= [], old = list.find((/** @type {any} */ p) => p.id === preset);
  if (preset !== null && !old) throw s.refuse(preset === 'default' ? 400 : 404, preset === 'default' ? 'the default can’t be changed' : 'there is no such preset');
  if (body === null) s.state.gpu.presets[id] = list.filter((/** @type {any} */ p) => p !== old);
  else {
    const now = () => Object.fromEntries(controls(card).map(([, c]) => [c.field, c.no_limit ? null : c.current]));
    const name = body.name === undefined ? old.name : named(s, id, body.name, old?.id), values = body.values ? checked(s, card, body.values) : old && !body.current ? old.values : now();
    let key = name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'preset';
    while (!old && presets(s, id).some((p) => p.id === key)) key += '-2';
    const p = { id: key, builtin: false, used_by: [], problem: null, made_with: null, made_differs: null, kept: !body.values, ...old, name, values };
    if (old) Object.assign(old, p); else list.push(p);
    s.changed();
    return { presets: presets(s, id), preset: p };
  }
  s.changed();
  return { presets: presets(s, id), preset: old, unlinked: [] };
}

/** @param {DemoService} s @param {string} id @param {string} preset @param {any} body */
export async function applyPreset(s, id, preset, body) {
  if (preset === 'default') return { ...await reset(s, id), preset };
  const p = (s.state.gpu.presets[id] ?? []).find((/** @type {any} */ x) => x.id === preset);
  if (!p) throw s.refuse(404, 'there is no such preset');
  return { ...await change(s, id, { ...p.values, ...body }), preset };
}
