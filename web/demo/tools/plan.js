// @ts-check
// What the recorder (record.js) does with every GET route of the API. A route that
// isn't here stops the recording, and a test: whoever adds one says here what the
// demo makes of it.
//
// - `keep`: asked once, and the answer kept.
// - `each`: asked for every thing another answer lists.
// - `query`: asked as `keep`, with a query (the route needs one).
// - `live`: worked out in the browser as it runs (../service.js and the modules it
//   uses): nothing to record.
// - `made`: made up (made-up.js), from the answers recorded where it needs them.
// - `none`: not in the demo, and why; the pages do without.

import { REPORT, versions } from './made-up.js';

/** @typedef {{ keep: true } | { query: string } | { each: (get: (path: string) => any) => string[] } | { live: true } | { made: (get: (path: string) => any) => unknown } | { none: string }} Take */

const keep = /** @type {const} */ ({ keep: true });
const live = /** @type {const} */ ({ live: true });
/** @param {string} why @returns {Take} */
const none = (why) => ({ none: why });
/** @param {(get: (path: string) => any) => unknown} answer @returns {Take} */
const made = (answer) => ({ made: answer });
/** @param {(get: (path: string) => any) => string[]} list @returns {Take} */
const each = (list) => ({ each: list });

const devices = each((get) => get('/api/devices').map((/** @type {any} */ d) => d.id));
const groups = each((get) => get('/api/groups').map((/** @type {any} */ g) => g.id));
const lcds = each((get) => get('/api/lcds').map((/** @type {any} */ l) => l.id));
const profiles = each((get) => get('/api/profiles').profiles);

/**
 * Files of data/ the recorder leaves as they are: the animations' presets, a copy of the
 * service's own (crates/candela-core/src/animation/presets.json, a test keeps them the same).
 */
export const OWN_FILES = ['animations.json'];

/** @type {Record<string, Take>} */
export const PLAN = {
  '/api/adapters': keep,
  '/api/adapters/templates': keep,
  '/api/adapters/{id}': each((get) => get('/api/adapters').adapters.filter((/** @type {any} */ a) => a.kind !== 'maker').map((/** @type {any} */ a) => a.id)),
  '/api/agents': none('the module is off'),
  '/api/alerts': keep,
  '/api/appearance': keep,
  '/api/audio': keep,
  '/api/audio/apps': keep,
  '/api/audio/apps/{exe}/icon': none('the made-up programs have no icons'),
  '/api/audio/chatmix': keep,
  '/api/audio/devices': keep,
  '/api/audio/game-profiles': keep,
  '/api/audio/import': keep,
  '/api/capture/devices': live,
  '/api/capture/sessions': live,
  '/api/capture/sessions/{id}': live,
  '/api/capture/sessions/{id}/export': none('nothing is downloaded: the guide shows the file (../maker.js)'),
  '/api/capture/status': live,
  '/api/chroma': keep,
  '/api/components': keep,
  '/api/components/{id}': none('the parts’ files are only for changing them'),
  '/api/conflicts/autostart': none('no other lighting program runs'),
  '/api/dashboards': keep,
  '/api/device-rules': keep,
  '/api/devices': keep,
  '/api/devices/unopened': keep,
  '/api/devices/{id}/drawing': devices,
  '/api/devices/{id}/edge_map': devices,
  '/api/devices/{id}/hand_back': devices,
  '/api/devices/{id}/page': none('no device of the demo comes with a manufacturer’s package'),
  '/api/devices/{id}/page/areas/{area}': none('no device of the demo comes with a manufacturer’s package'),
  '/api/devices/{id}/ports': devices,
  '/api/devices/{id}/scene': devices,
  '/api/devices/{id}/setup': devices,
  '/api/diagnostics/threads': live,
  '/api/effects': keep,
  '/api/fans': keep,
  '/api/fans/import': keep,
  '/api/fans/safety': keep,
  '/api/fans/test': keep,
  '/api/games': keep,
  '/api/games/art/{id}/{kind}': none('covers come from a PC’s own game library'),
  '/api/games/catalog': keep,
  '/api/games/companions': keep,
  '/api/games/icons/{id}': none('icons come from a PC’s own games'),
  '/api/games/keys': keep,
  '/api/games/keys/{id}': each((get) => get('/api/games/keys').games.map((/** @type {any} */ g) => g.id)),
  '/api/games/{id}/names': live,
  '/api/games/wt/overg-warning': keep,
  '/api/games/wt/overspeed-warning': keep,
  '/api/gpu': keep,
  '/api/displays': keep,
  '/api/displays/brightness': live,
  '/api/gpu-bench': keep,
  '/api/gpu-test': keep,
  '/api/gpu-test/crashes': keep,
  '/api/gpu-test/live': keep,
  '/api/gpu-test/runs': keep,
  '/api/gpu-test/runs/{id}': none('no test ran'),
  '/api/gpu-test/samples': keep,
  '/api/gpu-tune': keep,
  '/api/gpu-tune/results': keep,
  '/api/gpu-tune/results/{id}': none('nothing was tuned'),
  '/api/gpu/import': keep,
  '/api/groups': keep,
  '/api/groups/{id}/scene': groups,
  '/api/history': live,
  '/api/history/events': live,
  '/api/history/export': none('the demo keeps no history to export'),
  '/api/history/readings': keep,
  '/api/history/settings': keep,
  '/api/hotkeys': keep,
  '/api/idle': keep,
  '/api/keyboard': keep,
  '/api/keyboards': keep,
  '/api/keyboards/{id}/keys': each((get) => get('/api/keyboards').keyboards.filter((/** @type {any} */ k) => k.keeps_keys).map((/** @type {any} */ k) => k.id)),
  '/api/layout': keep,
  '/api/lcd/firmware': keep,
  '/api/lcd/firmware/downloads': keep,
  '/api/lcd/layouts': keep,
  '/api/lcd/pictures': keep,
  '/api/lcd/pictures/{id}': none('no pictures are kept'),
  '/api/lcd/presets': keep,
  '/api/lcd/themes': keep,
  '/api/lcd/windows': keep,
  '/api/lcds': keep,
  '/api/lcds/{id}': lcds,
  '/api/lcds/{id}/hand_back': lcds,
  '/api/lcds/{id}/preview': live,
  '/api/licences/{which}': live,
  '/api/lighting/import': keep,
  '/api/lighting/animations': live,
  '/api/lighting/library': keep,
  '/api/lighting/quick': live,
  '/api/live': live,
  '/api/local': keep,
  '/api/log': live,
  '/api/makers': keep,
  '/api/makers/texts/{language}': none('no package is added'),
  '/api/makers/{id}/files/{*name}': none('no package is added'),
  '/api/makers/{id}/versions': none('the demo asks no other server'),
  '/api/firmware': keep,
  '/api/media/art': none('the made-up song has no cover'),
  '/api/micfx': keep,
  '/api/micfx/listeners': { query: 'microphone=demo-in-mic' },
  '/api/micfx/measure': keep,
  '/api/micfx/test-recording': keep,
  '/api/micfx/test-recording/{file}': none('nothing is recorded'),
  '/api/mixes': keep,
  '/api/mixes/levels': keep,
  '/api/mixes/programs': keep,
  '/api/modules': keep,
  '/api/mqtt': keep,
  '/api/netlights': keep,
  '/api/osd': keep,
  '/api/osd/groups/{id}/picture': none('the display is drawn by the service'),
  '/api/osd/layers/{id}/picture': live,
  '/api/packs/common_names': none('the demo’s sensors are made up: a look goes out without them'),
  '/api/pairing': keep,
  '/api/parts': keep,
  '/api/processes': keep,
  '/api/profiles': keep,
  '/api/profiles/{name}': profiles,
  '/api/profiles/{name}/export': none('exporting isn’t in the demo'),
  '/api/profiles/{name}/settings': profiles,
  '/api/programs': keep,
  '/api/programs/icons/steam/{app}': none('icons come from a PC’s own games'),
  '/api/programs/start-menu': keep,
  '/api/quick': live,
  '/api/quick/actions': keep,
  '/api/quick/sensors': keep,
  '/api/report': made(() => REPORT),
  '/api/scene': keep,
  '/api/scene/clock': keep,
  '/api/screens': keep,
  '/api/sensors': keep,
  '/api/sensors/calculated': keep,
  '/api/sessions': live,
  '/api/sessions/{id}': live,
  '/api/settings': keep,
  '/api/setup/backups': keep,
  '/api/setup/backups/{name}': none('there are no backups'),
  '/api/setup/backups/{name}/read': none('there are no backups'),
  '/api/setup/export': none('exporting isn’t in the demo'),
  '/api/signals': keep,
  '/api/sounds': keep,
  '/api/status': keep,
  '/api/supported': keep,
  '/api/system': keep,
  '/api/system/appearance': keep,
  '/api/system/pawnio': keep,
  '/api/themes': keep,
  '/api/themes/openvsx/search': none('the demo asks no other server'),
  '/api/themes/{id}': live,
  '/api/themes/{id}/css': none('no theme here has CSS of its own'),
  '/api/thresholds': keep,
  '/api/tray': keep,
  '/api/triggers': keep,
  '/api/update': keep,
  '/api/update/notes': none('the demo asks no other server'),
  '/api/update/versions': made((get) => versions(get('/api/status').version)),
  '/api/wavelink': keep,
};
