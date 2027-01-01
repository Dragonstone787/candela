// @ts-check
// The Now block's state (docs/develop/website-frame.md, "The frame"): the profile running and
// the quick lighting over it, the master brightness, the lights on or off, and
// the connection to the service,
// followed from the start; and what changes them. The block itself
// (<cd-now>, shell/now.js) loads once the first page shows, with the kit's
// controls it is made of.

import { signal } from '../base/lit.js';
import { clamp, debounce, isObj, num } from '../lib/util.js';
import { api, live, on, reportError, requestDraw, storage, store } from '../core.js';
import { t } from './words.js';

/**
 * What the Now block shows: the profiles and the one running (and the automatic
 * rule that runs it), the master brightness (0…1), whether this page runs on the
 * PC Candela runs on (only there may it change the brightness), and the live
 * connection's state ('connecting', 'live', 'offline' or 'paused').
 */
export const now = signal({
  profiles: /** @type {string[]} */ ([]),
  active: '',
  selected: '',
  auto: /** @type {any} */ (null),
  /** Quick lighting covering the profile's lighting: `{ name, effect, accent }`, or null (shell/quick-lighting.js). */
  quick: /** @type {{ name: string, effect: any, accent?: boolean } | null} */ (null),
  brightness: 1,
  /** With the lights off, the devices that stay lit (`lit_anyway` of `GET /api/status`). */
  litAnyway: /** @type {string[]} */ ([]),
  here: true,
  conn: live.state,
});

/** @param {Partial<typeof now.value>} patch */
export const patch = (patch) => { now.value = { ...now.value, ...patch }; };

on('ws', (/** @type {string} */ state) => patch({ conn: state }));
on('profile', () => {
  const { active, selected, auto, quick } = store.profile;
  patch({
    profiles: store.profileNames.length ? [...store.profileNames] : active ? [active] : [],
    active: active || '', selected: selected || '', auto: isObj(auto) ? auto : null, quick: isObj(quick) ? /** @type {any} */ (quick) : null,
  });
});
on('status', (/** @type {any} */ s) => patch({
  here: s?.this_pc !== false,
  litAnyway: Array.isArray(s?.lit_anyway) ? s.lit_anyway.filter((/** @type {unknown} */ n) => typeof n === 'string') : [],
}));

/** Until when the brightness the user set wins over what the status says (it may be older). */
let setUntil = 0;
/** Whether the user just set the brightness (the status keeps it meanwhile; shell.js). */
export const settingBrightness = () => Date.now() < setUntil;

const save = debounce((/** @type {number} */ v) => {
  api.patch('/api/settings', { brightness: v }).catch((e) => reportError(e, t('now.brightnessFailed')));
}, 150);

/** The brightness the service says, unless the user is setting it. @param {number} v */
export function showBrightness(v) {
  if (!settingBrightness()) patch({ brightness: clamp(num(v, 1), 0, 1) });
}

/** The user sets the brightness. @param {number} v @param {boolean} [atOnce] */
export function setBrightness(v, atOnce = false) {
  setUntil = Date.now() + 1500;
  if (store.status) store.status.brightness = v;
  patch({ brightness: v });
  save(v);
  if (atOnce) save.flush();
  requestDraw();
}

/**
 * Lights off, or back on at the brightness they had. The service keeps that
 * brightness (`POST /api/quick`), so a hotkey, the tray icon and every page
 * bring back the same one.
 */
export async function toggleLights() {
  const on = num(store.status?.brightness, now.value.brightness) <= 0.001;
  // What this browser kept before the service did.
  storage.remove('lights.restore');
  // A brightness still on its way would come after.
  save.cancel();
  try {
    const r = await api.post('/api/quick', { action: on ? 'lighting_on' : 'lighting_off' });
    const b = clamp(num(r?.brightness, on ? 1 : 0), 0, 1);
    setUntil = 0;
    if (store.status) store.status.brightness = b;
    patch({ brightness: b });
    requestDraw();
  } catch (e) { reportError(e, t('now.brightnessFailed')); }
}
