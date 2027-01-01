// @ts-check
// Games that light through a maker's program: iCUE, SteelSeries GG or ASUS' service
// (contract section 5, docs/develop/api/game-lighting.md). Candela shows each name such a
// game says in a look of its own, unless the running profile has a rule for it: a
// reaction to it (or held for it), or a game effect on it. A rule that is switched off
// leaves the name dark; no rule at all brings Candela's look back. These are the
// rules' changes as plain functions, for the game's page and its tests.

import { isObj } from './util.js';
import { animationEffect } from './animations.js';

/** The plain mark of each maker's games, as their programs call themselves. */
export const MAKER_MARK = /** @type {const} */ ({ corsair: 'iCUE', steelseries: 'SteelSeries', asus: 'ASUS Aura' });

/** Whether `id` is a game of a maker's program, by its id. @param {unknown} id */
export const isMakerId = (id) => typeof id === 'string' && /^(icue|steelseries|aura)_[a-z0-9]/.test(id);

/** The maker of a game by its id, when its entry doesn't say. @param {string} id @returns {'corsair' | 'steelseries' | 'asus' | ''} */
export const makerOfId = (id) => (id.startsWith('icue_') ? 'corsair' : id.startsWith('steelseries_') ? 'steelseries' : id.startsWith('aura_') ? 'asus' : '');

/** A game's mark ('' for one of no maker). @param {any} g  An entry of `GET /api/games`, or an id. */
export function makerMark(g) {
  const maker = typeof g === 'string' ? makerOfId(g) : g?.maker || makerOfId(String(g?.id ?? ''));
  return MAKER_MARK[/** @type {'corsair'} */ (maker)] ?? '';
}

/**
 * A name a game says, as `GET /api/games/{id}/names` lists it.
 * @typedef {{ name: string, event: string, label: string, kind: 'event' | 'state' | 'value', heard: number, on: boolean, under: boolean,
 *   animation?: any, range?: [number, number] }} MakerName
 */

/** The names of the answer that can be used; two with one label are told apart by what the game says. @param {any} view @returns {MakerName[]} */
export function namesOf(view) {
  const names = readNames(Array.isArray(view?.names) ? view.names : []);
  const twice = new Set(names.map((n) => n.label).filter((l, i, all) => all.indexOf(l) !== i));
  return names.map((n) => (twice.has(n.label) && n.label !== n.name ? { ...n, label: `${n.label} (${n.name})` } : n));
}

/** @param {any[]} list @returns {MakerName[]} */
function readNames(list) {
  return list.filter((n) => isObj(n) && typeof n.name === 'string' && typeof n.event === 'string' && n.event).map((n) => ({
    name: n.name,
    event: n.event,
    label: typeof n.label === 'string' && n.label ? n.label : n.name,
    kind: n.kind === 'state' || n.kind === 'value' ? n.kind : 'event',
    heard: Number.isFinite(n.heard) ? Math.max(0, Math.round(n.heard)) : 0,
    on: n.on === true,
    under: n.under === true,
    ...(isObj(n.animation) && Array.isArray(n.animation.tracks) ? { animation: n.animation } : {}),
    ...(Array.isArray(n.range) && n.range.length === 2 && n.range.every(Number.isFinite) ? { range: /** @type {[number, number]} */ ([n.range[0], n.range[1]]) } : {}),
  }));
}

/** What a name starts from in the editor: Candela's look, else white that stays. @param {MakerName} n */
export const startAnimation = (n) => n.animation ?? { duration_ms: 1000, tracks: [{ motion: 'still', colors: ['#ffffff'] }] };

/** Whether a reaction is a rule for name `n`: it reacts to it or is held for it. @param {any} r @param {MakerName} n */
const reactsTo = (r, n) => isObj(r) && (r.event === n.event || r.hold === n.event);

/** Whether a game effect is a rule for name `n`: it follows it. @param {any} e @param {MakerName} n */
const follows = (e, n) => isObj(e) && isObj(e.when) && (e.when.signal === n.event || e.when.event === n.event);

const reactionsOf = (/** @type {any} */ scene) => (Array.isArray(scene?.reactions) ? scene.reactions : []);
const effectsOf = (/** @type {any} */ scene) => (Array.isArray(scene?.game_effects) ? scene.game_effects : []);

/** The scene's rules for name `n`. @param {any} scene @param {MakerName} n */
export function rulesFor(scene, n) {
  return { reactions: reactionsOf(scene).filter((r) => reactsTo(r, n)), effects: effectsOf(scene).filter((e) => follows(e, n)) };
}

/**
 * How the profile shows name `n`: `null` as Candela does, `yours` by a rule of the
 * user's that is on, `off` dark (every rule for it is switched off).
 * @param {any} scene @param {MakerName} n @returns {null | 'yours' | 'off'}
 */
export function nameState(scene, n) {
  const { reactions, effects } = rulesFor(scene, n);
  const all = [...reactions, ...effects];
  if (!all.length) return null;
  return all.some((x) => x.enabled !== false) ? 'yours' : 'off';
}

/** The reaction that plays Candela's look for name `n`: held while a state lasts; a surrounding beneath the game's lighting. @param {MakerName} n @param {boolean} [enabled] */
export function nameReaction(n, enabled = true) {
  return {
    enabled, event: n.event, effect: animationEffect(startAnimation(n)), devices: null, scale_by_value: false,
    ...(n.kind === 'state' ? { hold: n.event } : {}), ...(n.under ? { under: true } : {}),
  };
}

/**
 * A game effect on value `n` that shows Candela's look from the bottom of its range up.
 * @param {MakerName} n @param {string} game @param {string} id @param {boolean} [enabled]
 */
export function valueEffect(n, game, id, enabled = true) {
  const from = n.range?.[0] ?? 0;
  return { id, name: n.label, enabled, game, when: { type: 'value', signal: n.event }, levels: [{ from, animation: startAnimation(n) }] };
}

/**
 * The scene with name `n` switched on or off. Off: every rule for it off, or one that
 * keeps it dark when there is none. On: a rule that only kept it dark goes (Candela's
 * look again), else the first of the user's rules is on again.
 * @param {any} scene @param {MakerName} n @param {boolean} on @param {string} game @param {string} newId  The id of an effect made for a value.
 * @returns {{ reactions: any[], game_effects: any[] }}
 */
export function switchName(scene, n, on, game, newId) {
  let reactions = reactionsOf(scene), effects = effectsOf(scene);
  const { reactions: rs, effects: es } = rulesFor(scene, n);
  if (!on) {
    if (!rs.length && !es.length) {
      if (n.kind === 'value') effects = [...effects, valueEffect(n, game, newId, false)];
      else reactions = [...reactions, nameReaction(n, false)];
    } else {
      reactions = reactions.map((r) => (rs.includes(r) && r.enabled !== false ? { ...r, enabled: false } : r));
      effects = effects.map((e) => (es.includes(e) && e.enabled !== false ? { ...e, enabled: false } : e));
    }
    return { reactions, game_effects: effects };
  }
  if ([...rs, ...es].some((x) => x.enabled !== false)) return { reactions, game_effects: effects };
  // One made by switching it off plays Candela's look; the service may have filled in what it leaves out.
  const start = looks(startAnimation(n));
  const darkOnly = rs.every((r) => looks(r.effect) === start) && es.every((e) => e.levels?.length === 1 && looks(e.levels[0].animation) === start);
  if (darkOnly) return resetName(scene, n);
  const first = rs[0] ?? es[0];
  if (rs.includes(first)) reactions = reactions.map((r) => (r === first ? { ...r, enabled: true } : r));
  else effects = effects.map((e) => (e === first ? { ...e, enabled: true } : e));
  return { reactions, game_effects: effects };
}

/** The scene without any rule for name `n`: Candela's look again. @param {any} scene @param {MakerName} n */
export function resetName(scene, n) {
  return { reactions: reactionsOf(scene).filter((r) => !reactsTo(r, n)), game_effects: effectsOf(scene).filter((e) => !follows(e, n)) };
}

/** What an animation looks like in short: its tracks' motions and colours. @param {any} a */
const looks = (a) => JSON.stringify((Array.isArray(a?.tracks) ? a.tracks : []).map((/** @type {any} */ t) => [t?.motion, (t?.colors ?? []).map((/** @type {string} */ c) => String(c).toLowerCase())]));

/** The page's filters: every name, those heard on this PC, those the profile changes. */
export const NAME_FILTERS = /** @type {const} */ (['all', 'heard', 'changed']);

/**
 * How many names each filter shows, and the names `filter` and the search show.
 * @param {MakerName[]} names @param {any} scene @param {typeof NAME_FILTERS[number]} filter @param {string} query
 */
export function shownNames(names, scene, filter, query) {
  const changed = (/** @type {MakerName} */ n) => nameState(scene, n) !== null;
  const counts = { all: names.length, heard: names.filter((n) => n.heard > 0).length, changed: names.filter(changed).length };
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const list = names.filter((n) => (filter === 'heard' ? n.heard > 0 : filter === 'changed' ? changed(n) : true)
    && words.every((w) => n.label.toLowerCase().includes(w) || n.name.toLowerCase().includes(w)));
  return { counts, list };
}
