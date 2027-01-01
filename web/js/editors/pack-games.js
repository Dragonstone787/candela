// @ts-check
// What packs carry for games (contract section 7): a game's own effects and its
// reactions, one effect alone, and the user's own animations and areas. The rows the
// export and add dialogs of editors/pack.js show for them, with a moving picture
// each, and putting what is added into a profile and the library, with a way back.
// Device ids go out and come in through lib/portable.js.

import { api, apiMaybe, emit, store } from '../core.js';
import { loadProfiles } from '../shell.js';
import { html } from '../base/lit.js';
import { enc, isObj } from '../lib/util.js';
import { messages } from '../lib/i18n.js';
import { mergeList, saveMerged } from '../lib/list-change.js';
import { isAnimation } from '../lib/animations.js';
import { MOST_EFFECTS, newEffectId } from '../lib/game-effects.js';
import { gameSet, portableAnimation, portableArea, withGameSet } from '../lib/portable.js';
import { changeLibrary, freeId, loadEditorData, pieces } from './animation/data.js';
import './animation/tiles.js';

const t = messages('shell.pack.games', {
  games: 'Game effects',
  animations: 'Animations',
  areas: 'Areas',
  effects: { one: '{n} effect', other: '{n} effects' },
  reactions: { one: '{n} reaction', other: '{n} reactions' },
  notHere: 'Not on this PC yet',
  intoProfile: 'Into the profile',
  runningNow: '{profile} (running now)',
  fullEffects: '{profile} has room for {n} more effects.',
  fullLibrary: 'There is room for {n} own animations and {m} areas.',
});

/** The most games, animations and areas in one pack, and the most own ones kept. */
export const MOST = { games: 16, animations: 64, areas: 64, kept: 128 };

/** An effect's or reaction's key among the profile's. */
const byId = (/** @type {any} */ e) => String(e?.id ?? '');
const byEvent = (/** @type {any} */ r) => (typeof r?.event === 'string' ? r.event : JSON.stringify(r));

/** The animation a set shows as its picture: its first effect's highest level, else its first animation reaction. @param {any} set */
export function setLook(set) {
  for (const e of set?.effects ?? []) {
    const a = [...(Array.isArray(e?.levels) ? e.levels : [])].reverse().find((l) => isObj(l?.animation))?.animation;
    if (a) return a;
  }
  return (set?.reactions ?? []).map((/** @type {any} */ r) => r?.effect).find(isAnimation) ?? null;
}

/** What a set holds, in words. @param {any} set */
export const setWords = (set) => [set.effects?.length ? t('effects', { n: set.effects.length }) : '', set.reactions?.length ? t('reactions', { n: set.reactions.length }) : '']
  .filter(Boolean).join(' · ');

/** An area shown on the lights: blue where it is, which shows on dark and light keys alike. @param {any[]} area */
export const areaLook = (area) => ({ duration_ms: 1000, tracks: [{ motion: 'still', colors: ['#3d8bff'], area }] });

/** A row's picture. @param {any} a */
export const lookTile = (a) => (a ? html`<cd-anim-tile class="pack-anim" .animation=${a}></cd-anim-tile>` : html`<span class="pack-blank"></span>`);

/** @typedef {{ on: boolean, heading: string, sub: string, look: any, set: any }} GameRow */
/** @typedef {{ on: boolean, name: string, animation: any }} AnimRow */
/** @typedef {{ on: boolean, name: string, area: any[] }} AreaRow */

/**
 * The rows the export dialog offers: each game with effects or reactions in the running
 * profile (and `effect` alone first, when given), the own animations and areas.
 * @param {{ game?: { id: string, name: string } | null, effect?: string | null, animations?: boolean }} o  chosen at first
 * @returns {Promise<{ games: GameRow[], animations: AnimRow[], areas: AreaRow[] }>}
 */
export async function exportRows({ game = null, effect = null, animations = false }) {
  const [scene, list, lib] = await Promise.all([api.get('/api/scene'), apiMaybe('/api/games').catch(() => null), apiMaybe('/api/lighting/animations').catch(() => null), loadEditorData()]);
  const named = new Map((Array.isArray(list?.games) ? list.games : []).filter(isObj).map((g) => [String(g.id), String(g.name || g.id)]));
  if (game) named.set(game.id, game.name);
  const effects = Array.isArray(scene?.game_effects) ? scene.game_effects.filter(isObj) : [];
  const reactions = Array.isArray(scene?.reactions) ? scene.reactions.filter(isObj) : [];
  const ids = [...new Set([...effects.map((e) => String(e.game)), ...reactions.map((r) => String(r.event ?? '').split('.')[0]).filter((id) => named.has(id))])];
  /** @type {GameRow[]} */
  const games = [];
  const own = pieces.value;
  const one = effect && game ? effects.find((e) => e.id === effect && e.game === game.id) : null;
  if (one && game) {
    const set = gameSet(scene, game, own, effect ?? undefined);
    games.push({ on: true, heading: String(one.name || one.id), sub: named.get(game.id) ?? game.id, look: setLook(set), set });
  }
  for (const id of ids) {
    const set = gameSet(scene, { id, name: named.get(id) ?? id }, own);
    if (!set.effects.length && !set.reactions.length) continue;
    games.push({ on: !one && game?.id === id, heading: set.name, sub: setWords(set), look: setLook(set), set });
  }
  const ownAnims = Array.isArray(lib?.own) ? lib.own.filter((x) => isObj(x) && isObj(x.animation)) : [];
  const ownAreas = Array.isArray(lib?.areas) ? lib.areas.filter((x) => isObj(x) && Array.isArray(x.area)) : [];
  return {
    games,
    animations: ownAnims.map((x) => ({ on: animations, name: String(x.name || x.id), animation: portableAnimation(x.animation, own) })),
    areas: ownAreas.map((x) => ({ on: animations, name: String(x.name || x.id), area: portableArea(x.area, own) })),
  };
}

/** What the export sends for the chosen rows. @param {GameRow[]} games @param {AnimRow[]} animations @param {AreaRow[]} areas */
export const exportBody = (games, animations, areas) => ({
  games: games.filter((g) => g.on).map((g) => g.set),
  animations: animations.filter((a) => a.on).map(({ name, animation }) => ({ name, animation })),
  areas: areas.filter((a) => a.on).map(({ name, area }) => ({ name, area })),
});

/** @typedef {{ on: boolean, set: any, here: boolean, problem?: string }} InRow */

/**
 * What a pack brings for games, as rows: whether each game is on this PC (in the games
 * Candela follows or can follow); and the profiles it can go into.
 * @param {any} pack  `/api/packs/read`'s answer @param {boolean} changed  the pack was changed after it was made
 */
export async function importRows(pack, changed) {
  const [list, catalog] = await Promise.all([apiMaybe('/api/games').catch(() => null), apiMaybe('/api/games/catalog').catch(() => null), loadEditorData(),
    store.profileNames?.length ? null : loadProfiles().catch(() => null)]);
  const known = new Set([...(list?.games ?? []), ...(catalog?.games ?? [])].filter(isObj).map((g) => g.id));
  const ok = (/** @type {any} */ x) => !x.problem && !changed;
  return {
    games: /** @type {InRow[]} */ ((pack.games || []).filter(isObj).map((/** @type {any} */ g) => ({ on: ok(g), set: g, here: known.has(g.game), problem: g.problem }))),
    animations: (pack.animations || []).filter(isObj).map((/** @type {any} */ a) => ({ on: ok(a), name: String(a.name || ''), animation: a.animation, problem: a.problem })),
    areas: (pack.areas || []).filter(isObj).map((/** @type {any} */ a) => ({ on: ok(a), name: String(a.name || ''), area: a.area, problem: a.problem })),
  };
}

/** The profiles to choose from, the running one first and said so. */
export function profileOptions() {
  const active = store.profile?.active || store.status?.active_profile || '';
  const names = store.profileNames?.length ? store.profileNames : [active].filter(Boolean);
  return { value: active, options: names.map((/** @type {string} */ n) => ({ value: n, label: n === active ? t('runningNow', { profile: n }) : n })) };
}

/** What a row of the add dialog says. @param {InRow} r */
export const inWords = (r) => [setWords(r.set), r.here ? '' : t('notHere')].filter(Boolean).join(' · ');

/** Whether the profile has room for the effects coming. @param {any} scene @param {InRow[]} rows */
export function effectsRoom(scene, rows) {
  const have = Array.isArray(scene?.game_effects) ? scene.game_effects.length : 0;
  const coming = rows.filter((r) => r.on).reduce((n, r) => n + (r.set.effects?.length ?? 0), 0);
  return { fits: have + coming <= MOST_EFFECTS, left: Math.max(0, MOST_EFFECTS - have) };
}

/**
 * Puts the chosen games' sets into `profile`, read again right before. Resolves to a
 * function that takes them out again (as far as nothing changed them meanwhile).
 * @param {string} profile @param {InRow[]} rows
 */
export async function addGames(profile, rows) {
  const sets = rows.filter((r) => r.on).map((r) => r.set);
  if (!sets.length) return null;
  const read = () => api.get(`/api/profiles/${enc(profile)}`);
  const write = (/** @type {any} */ body) => api.put(`/api/profiles/${enc(profile)}`, body);
  // The pages that show them read them again.
  const tell = () => { emit('effects-changed', { profile }); emit('reactions-changed', { profile }); };
  let before = { reactions: [], game_effects: [] }, after = before;
  await saveMerged({
    read,
    merge: (now) => {
      before = { reactions: now.reactions ?? [], game_effects: now.game_effects ?? [] };
      after = sets.reduce((s, set) => withGameSet(s, set, pieces.value, newEffectId), before);
      return { ...now, ...after };
    },
    write,
  });
  tell();
  return async () => {
    await saveMerged({
      read,
      merge: (now) => ({
        ...now,
        reactions: mergeList(after.reactions, before.reactions, now.reactions ?? [], byEvent),
        game_effects: mergeList(after.game_effects, before.game_effects, now.game_effects ?? [], byId),
      }),
      write,
    });
    tell();
  };
}

/** Whether the library has room for what is chosen. @param {{ own: any[], areas: any[] }} lib @param {any[]} anims @param {any[]} areas */
export const libraryRoom = (lib, anims, areas) => lib.own.length + anims.filter((a) => a.on).length <= MOST.kept && lib.areas.length + areas.filter((a) => a.on).length <= MOST.kept;

/** The library's words for a full library. */
export const fullLibrary = () => t('fullLibrary', { n: MOST.kept, m: MOST.kept });

/** The words of the add dialog's parts and the profile choice. @param {'games' | 'animations' | 'areas' | 'intoProfile' | 'fullEffects'} key @param {any} [v] */
export const words = (key, v) => t(key, v);

/**
 * Adds the chosen animations and areas to the library under ids of their own. Resolves
 * to the names added and a function that takes them out again.
 * @param {{ on: boolean, name: string, animation: any }[]} anims @param {{ on: boolean, name: string, area: any[] }[]} areas
 */
export async function addToLibrary(anims, areas) {
  const a = anims.filter((x) => x.on), b = areas.filter((x) => x.on);
  if (!a.length && !b.length) return { names: [], undo: null };
  /** @type {Set<string>} */
  const ids = new Set();
  await changeLibrary((now) => {
    const own = [...now.own], kept = [...now.areas];
    for (const x of a) { const id = freeId(own, 'own-'); ids.add(id); own.push({ id, name: x.name, animation: portableAnimation(x.animation, pieces.value) }); }
    for (const x of b) { const id = freeId(kept, 'area-'); ids.add(id); kept.push({ id, name: x.name, area: portableArea(x.area, pieces.value) }); }
    return { own, areas: kept };
  });
  return {
    names: [...a, ...b].map((x) => x.name),
    undo: () => changeLibrary((now) => ({ own: now.own.filter((x) => !ids.has(x.id)), areas: now.areas.filter((x) => !ids.has(x.id)) })),
  };
}
