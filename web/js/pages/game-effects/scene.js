// @ts-check
// The game effects of a profile's scene (contract section 4), read and written for the
// card on a game's page, its editor page and the Lighting page: the profile is read
// again right before each write and only what changed here goes into it, so lighting
// changed meanwhile in another window stays (lib/list-change.js). Writes go one after
// the other; `effects-changed` on the page's bus tells the others.

import { api, emit, store } from '../../core.js';
import { loadProfiles } from '../../shell.js';
import { enc, isObj } from '../../lib/util.js';
import { mergeList, saveMerged } from '../../lib/list-change.js';
import { cleanAnimation } from '../../lib/animations.js';
import { cleanEffect } from '../../lib/game-effects.js';
import { motions } from '../../editors/animation/data.js';

/** An effect's key among the scene's. @param {any} e */
export const byId = (e) => String(e?.id ?? '');

/** The running profile's name. */
export async function activeProfile() {
  return store.profile?.active || store.status?.active_profile || (await loadProfiles().catch(() => null))?.active || '';
}

/** A profile's scene ({} when it has none). @param {string} profile */
export async function readScene(profile) {
  const scene = await api.get(`/api/profiles/${enc(profile)}`);
  return isObj(scene) ? scene : {};
}

/** The scene's game effects. @param {any} scene @returns {any[]} */
export const sceneEffects = (scene) => (Array.isArray(scene?.game_effects) ? scene.game_effects.filter(isObj) : []);

/** An effect as it is kept. @param {any} e */
export const keptEffect = (e) => cleanEffect(e, (a) => cleanAnimation(a, motions.value));

let queue = /** @type {Promise<unknown>} */ (Promise.resolve());

/**
 * Writes the scene's effects as `next`, the page's change from `was` merged into what
 * the profile has now. Resolves to the scene written.
 * @param {string} profile @param {any[]} was @param {any[]} next @param {any} [from]  Who changed it (not told again).
 */
export function saveEffects(profile, was, next, from = null) {
  const run = async () => {
    const { next: saved } = await saveMerged({
      read: () => readScene(profile),
      merge: (now) => ({ ...now, game_effects: mergeList(was, next.map(keptEffect), sceneEffects(now), byId) }),
      write: (body) => api.put(`/api/profiles/${enc(profile)}`, body),
    });
    emit('effects-changed', { from, profile });
    return saved;
  };
  const p = queue.then(run, run);
  queue = p.catch(() => {});
  return p;
}

/**
 * Plays an effect on the user's lights at a value, for ten seconds after the last call
 * (contract section 6); `null` stops it.
 * @param {any} effect @param {number} [value]
 */
export function tryEffect(effect, value = 0) {
  const body = effect ? { game_effect: keptEffect(effect), value } : { stop: true };
  return api.post('/api/lighting/animations/try', body);
}
