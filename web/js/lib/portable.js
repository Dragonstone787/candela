// @ts-check
// Game effects, reactions, animations and areas as they go to another PC in a pack
// (contract section 7). A device of this PC turns into the kind of device it is; lights
// picked on it into the keys they are where they have names, else into that kind with a
// box around them (in the device's own picture, as js/lib/animation.js fits it). A
// sensor and the devices a reaction was limited to stay here. The same is done to what
// comes in, against this PC's devices. Then what a pack brings for a game goes into a
// profile: its reactions take the place of those to the same events, its effects get
// ids of their own. No DOM.

import { isObj } from './util.js';
import { LIMITS, placeLights } from './animation.js';
import { isAnimation } from './animations.js';
import { ofGame } from './game-library.js';

/** @typedef {import('./anim-cells.js').Piece} Piece */

const unique = (/** @type {string[]} */ list) => [...new Set(list)];

/** Whether a light's place in its device is in a box. @param {{ x: number, y: number }} at @param {number[]} box */
const inBox = (at, box) => at.x >= box[0] && at.y >= box[1] && at.x <= box[2] && at.y <= box[3];

/** How far a box reaches past the lights it is drawn around, so the ones on its edge stay in. */
const MARGIN = 0.01;

/** The box around some of a device's lights, in its fitted picture. @param {Piece} piece @param {number[]} picked  indexes of its cells */
function boxAround(piece, picked) {
  const at = new Map(placeLights(piece.cells, 'device', undefined));
  const xs = [], ys = [];
  for (const i of picked) { const c = at.get(i); if (c) { xs.push(c.x); ys.push(c.y); } }
  const r = (/** @type {number} */ v) => Math.round(Math.min(1, Math.max(0, v)) * 1000) / 1000;
  return [r(Math.min(...xs) - MARGIN), r(Math.min(...ys) - MARGIN), r(Math.max(...xs) + MARGIN), r(Math.max(...ys) + MARGIN)];
}

/**
 * An area without this PC's device ids. Parts that name keys or kinds go as they are;
 * a device becomes its kind, its picked lights the keys they are, the rest its kind in
 * a box. A device that isn't here is left out; when nothing is left, the area names no
 * light at all (not every light).
 * @param {any} area @param {Piece[]} pieces
 */
export function portableArea(area, pieces) {
  if (!Array.isArray(area) || !area.length) return area;
  /** @type {any[]} */
  const out = [];
  const keys = [];
  for (const part of area) {
    if (!isObj(part)) continue;
    if (!Array.isArray(part.devices)) {
      if (Array.isArray(part.keys) && Object.keys(part).length === 1) keys.push(...part.keys);
      else out.push(part);
      continue;
    }
    for (const id of part.devices) {
      const piece = pieces.find((p) => p.id === id);
      if (!piece) continue;
      if (!Array.isArray(part.leds)) { out.push(Array.isArray(part.box) ? { kinds: [piece.kind], box: part.box } : { kinds: [piece.kind] }); continue; }
      const at = new Map(placeLights(piece.cells, 'device', undefined));
      const picked = piece.cells.map((c, i) => ({ c, i })).filter(({ c, i }) => part.leds.some((/** @type {any} */ r) => Array.isArray(r) && (c.led ?? -1) >= r[0] && (c.led ?? -1) <= r[1])
        && (!Array.isArray(part.box) || inBox(/** @type {any} */ (at.get(i)), part.box)));
      keys.push(...picked.filter(({ c }) => c.key).map(({ c }) => /** @type {string} */ (c.key)));
      const rest = picked.filter(({ c }) => !c.key).map(({ i }) => i);
      if (rest.length) out.push({ kinds: [piece.kind], box: boxAround(piece, rest) });
    }
  }
  if (keys.length) out.unshift({ keys: unique(keys) });
  const kept = out.filter((p, i) => out.findIndex((q) => JSON.stringify(q) === JSON.stringify(p)) === i).slice(0, LIMITS.maxAreaParts);
  return kept.length ? kept : [{ kinds: [] }];
}

/** An animation whose tracks' areas are portable. @param {any} a @param {Piece[]} pieces */
export function portableAnimation(a, pieces) {
  if (!isObj(a) || !Array.isArray(a.tracks)) return a;
  return { ...a, tracks: a.tracks.map((/** @type {any} */ t) => (isObj(t) && Array.isArray(t.area) && t.area.length ? { ...t, area: portableArea(t.area, pieces) } : t)) };
}

/**
 * A game effect for another PC: its levels' animations portable, and only the rules
 * on the game's own values (a sensor of this PC means nothing there).
 * @param {any} e @param {Piece[]} pieces
 */
export function portableEffect(e, pieces) {
  if (!isObj(e)) return e;
  /** @type {any} */
  const out = { ...e, levels: (Array.isArray(e.levels) ? e.levels : []).map((/** @type {any} */ l) => (isObj(l) && l.animation ? { ...l, animation: portableAnimation(l.animation, pieces) } : l)) };
  if (isObj(e.only)) {
    const rules = (Array.isArray(e.only.rules) ? e.only.rules : []).filter((/** @type {any} */ r) => isObj(r) && ofGame(String(e.game), r.signal));
    if (rules.length) out.only = { ...e.only, rules }; else delete out.only;
  }
  return out;
}

/**
 * A reaction for another PC. Limited to some devices: an animation lights their kinds
 * instead; another look plays on every device, switched off as looks are
 * (lib/look-files.js). Held for a signal that isn't the game's: no longer held.
 * @param {any} r @param {Piece[]} pieces @param {string} game
 */
export function portableReaction(r, pieces, game) {
  if (!isObj(r)) return r;
  const { id: _id, devices, ...rest } = r;
  /** @type {any} */
  const out = { ...rest, devices: null };
  if (typeof out.hold === 'string' && !ofGame(game, out.hold)) delete out.hold;
  const limited = Array.isArray(devices) && devices.length;
  if (isAnimation(out.effect)) {
    let effect = portableAnimation(out.effect, pieces);
    if (limited) {
      const kinds = unique(devices.map((/** @type {string} */ id) => pieces.find((p) => p.id === id)?.kind).filter((k) => typeof k === 'string'));
      if (kinds.length) effect = { ...effect, tracks: effect.tracks.map((/** @type {any} */ t) => (Array.isArray(t.area) && t.area.length ? t : { ...t, area: [{ kinds }] })) };
    }
    out.effect = effect;
  } else if (limited) out.enabled = false;
  return out;
}

/**
 * What of a profile belongs to a game, ready for a pack: its own effects and its
 * reactions to the game's events. `effect`: that one effect only.
 * @param {any} scene @param {{ id: string, name: string }} game @param {Piece[]} pieces @param {string} [effect]
 */
export function gameSet(scene, game, pieces, effect) {
  const effects = (Array.isArray(scene?.game_effects) ? scene.game_effects : []).filter((e) => isObj(e) && e.game === game.id && (!effect || e.id === effect));
  const reactions = effect ? [] : (Array.isArray(scene?.reactions) ? scene.reactions : []).filter((r) => isObj(r) && ofGame(game.id, r.event));
  return {
    name: game.name, game: game.id,
    effects: effects.map((e) => portableEffect(e, pieces)),
    reactions: reactions.map((r) => portableReaction(r, pieces, game.id)),
  };
}

/**
 * A profile's reactions and effects with what a pack brings for a game: its reactions
 * take the place of those to the same events; its effects come after the profile's,
 * under ids of their own where theirs are taken. Device ids are made this PC's first.
 * @param {any} scene @param {{ game: string, effects?: any[], reactions?: any[] }} set @param {Piece[]} pieces
 * @param {(taken: any[]) => string} newId
 * @returns {{ reactions: any[], game_effects: any[] }}
 */
export function withGameSet(scene, set, pieces, newId) {
  const coming = (Array.isArray(set.reactions) ? set.reactions : []).filter(isObj).map((r) => portableReaction(r, pieces, set.game));
  const events = new Set(coming.map((r) => r.event));
  const reactions = [...(Array.isArray(scene?.reactions) ? scene.reactions : []).filter((r) => !(isObj(r) && events.has(r.event))), ...coming];
  const effects = [...(Array.isArray(scene?.game_effects) ? scene.game_effects : [])];
  for (const e of (Array.isArray(set.effects) ? set.effects : []).filter(isObj)) {
    const id = typeof e.id === 'string' && e.id && !effects.some((x) => x?.id === e.id) ? e.id : newId(effects);
    effects.push({ ...portableEffect(e, pieces), id, game: set.game });
  }
  return { reactions, game_effects: effects };
}
