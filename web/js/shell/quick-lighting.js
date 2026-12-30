// @ts-check
// Quick lighting's actions (the Now block, shell/now.js; Lighting › Effects'
// notice): a look covers the running profile's lighting on every device
// for a while (`PUT /api/lighting/quick`), Back ends it (`DELETE`), and "Add to
// effects" makes it a layer on top of the profile's layers (an edit to undo,
// as Add layer is) and ends it. Nothing of the profile changes otherwise; a
// profile switch ends it too (the service). What covers now is `now.value.quick`
// (shell/now-state.js), from the profile view the service sends.

import { api, reportError, store, toast } from '../core.js';
import { changeScene } from '../data.js';
import { layerOf } from '../lib/quick-lighting.js';
import { now, patch } from './now-state.js';
import { t } from './words.js';

/**
 * While Lighting › Effects is open, it adds the layer itself, so the layer
 * lands in its editor and its Undo (`setQuickKeeper`). Returns whether it did.
 * @type {((layer: ReturnType<typeof layerOf>) => boolean) | null}
 */
let keeper = null;

/** Lighting › Effects takes "Add to effects" while it is open (null: no more). @param {typeof keeper} fn */
export function setQuickKeeper(fn) { keeper = fn; }

/** The service's answer: what covers now. @param {any} r */
function took(r) {
  const quick = r && typeof r === 'object' && r.quick && typeof r.quick === 'object' ? r.quick : null;
  store.profile = { ...store.profile, quick };
  patch({ quick });
}

/**
 * Covers the profile's lighting with a look (`{ name, effect, accent }`, lib/quick-lighting.js).
 * @param {import('../lib/quick-lighting.js').QuickBody} body
 */
export async function pickQuick(body) {
  const was = now.value.quick;
  patch({ quick: body });
  try {
    took(await api.put('/api/lighting/quick', body));
  } catch (e) {
    patch({ quick: was });
    reportError(e, t('quick.showFailed', { name: body.name }));
  }
}

/** The profile's own lighting again. */
export async function endQuick() {
  const was = now.value.quick;
  if (!was) return;
  patch({ quick: null });
  try {
    took(await api.del('/api/lighting/quick'));
  } catch (e) {
    patch({ quick: was });
    reportError(e, t('quick.backFailed'));
  }
}

/**
 * "Add to effects": the quick look becomes a layer on top of the running
 * profile's layers, and the cover ends (what shows stays the same, now as the
 * profile's). Undo takes the layer away again.
 */
export async function keepQuick() {
  const quick = now.value.quick;
  if (!quick) return;
  const layer = layerOf(quick);
  const profile = now.value.active;
  if (keeper?.(layer)) {
    // The editor saves the layer and offers Undo itself; the cover ends at once.
    await endQuick();
    return;
  }
  try {
    const parts = (/** @type {any} */ scene) => ({ layers: Array.isArray(scene?.layers) ? scene.layers : [], reactions: Array.isArray(scene?.reactions) ? scene.reactions : [] });
    const { scene } = await changeScene((now) => ({ ...parts(now), layers: [...parts(now).layers, layer] }));
    await endQuick();
    toast(profile ? t('quick.kept', { layer: layer.name, profile }) : t('quick.keptProfile', { layer: layer.name }), {
      kind: 'ok', timeout: 6000,
      action: {
        label: t('quick.undo'),
        run: () => api.put('/api/scene', parts(scene)).then(() => { store.scene = null; }, (e) => reportError(e, t('quick.undoFailed'))),
      },
    });
  } catch (e) {
    reportError(e, t('quick.keepFailed', { layer: layer.name }));
  }
}
