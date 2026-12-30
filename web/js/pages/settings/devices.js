// @ts-check
// Settings: the drivers Candela uses (native USB, demo devices) and holding the
// graphics card's and RAM's lighting during games (This PC), OpenRGB servers to
// take more devices from (Connections), and the update rate on device pages, kept
// in this browser (Expert). The experimental drivers' switch is on the Modules page
// (pages/modules.js).

import { html, nothing, repeat, signal } from '../../base/lit.js';
import { num } from '../../lib/util.js';
import { holdText } from '../../lib/game-hold.js';
import { loadDevices, store } from '../../core.js';
import '../../kit/input.js';
import '../../kit/number.js';
import '../../kit/switch.js';
import '../../kit/button.js';
import { status } from '../../state.js';
import { SHOW_RATE_KEY, showsRate } from '../devices/model.js';
import { row, switchRow, val } from './board.js';
import { Source } from './source.js';
import { effectiveText, here, stage, value } from './store.js';
import { messages } from '../../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('settings.devices', {
  demo: 'Demo devices',
  demoText: 'Virtual fans, memory, a strip, a graphics card and a keyboard to try effects on.',
  hid: 'Native USB drivers',
  hidText: 'Talk to supported USB lighting controllers directly. Turn off to leave them to other software.',
  hold: 'Hold lighting in games',
  holdText: 'Keeps the last colours of the graphics card and the RAM while a game runs. Only for a PC where games stutter while these lights move.',
  holdHelp: 'The graphics card, the RAM and other devices on the SMBus animate again once the game ends; reactions to the game wait too. A game runs when one on the Games page shows Running, when the program of a game in the library or of an automatic profile rule runs, or, on Windows, when the window in front fills its screen, as games do (browsers, video players and the like don’t count).',
  openrgb: 'OpenRGB servers',
  openrgbText: 'Take devices from an OpenRGB SDK server, for hardware without a native driver.',
  none: 'No servers yet.',
  server: 'Server {i}',
  add: 'Add server',
  address: 'Server {i} address',
  port: 'Server {i} port',
  use: 'Use server {i}',
  remove: 'Remove server {i}',
  rate: 'Rates on device pages',
  rateWhere: 'The update rate above each device’s tabs (“Lighting 30/s”). Kept in this browser.',
});

/** @typedef {{ host?: string, port?: number, enabled?: boolean }} Server */

/** The devices, for the names of those the game hold is for. */
export const deviceList = new Source(async () => {
  if (!Array.isArray(store.devices)) await loadDevices();
  return Array.isArray(store.devices) ? store.devices : [];
});

/** Whether the service knows a setting. @param {string} key */
const has = (key) => value([key]) !== undefined;

/** The drivers' switches. */
export const driverRows = () => html`
  ${has('hid') ? switchRow({ id: 'hid', path: ['hid'], heading: t('hid'), help: t('hidText') }) : nothing}
  ${has('demo') ? switchRow({ id: 'demo', path: ['demo'], heading: t('demo'), help: t('demoText') }) : nothing}`;

/** Holding the lighting of what is on the SMBus while a game runs, and whether it does now. */
export function holdRow() {
  if (!has('hold_in_games')) return nothing;
  return switchRow({
    id: 'hold-in-games', path: ['hold_in_games'], heading: t('hold'), help: `${t('holdText')} ${t('holdHelp')}`, fallback: false,
    aside: holdText(status.value?.game_hold, deviceList.value ?? [], value(['hold_in_games']) === true),
  });
}

/* ─── OpenRGB servers ─── */

/** The servers, with the changes waiting. @returns {Server[]} */
const servers = () => { const v = value(['openrgb']); return Array.isArray(v) ? v : []; };
/** @param {Server[]} list */
const stageServers = (list) => stage('openrgb', 'openrgb', ['openrgb'], list);
/** @param {number} i @param {Partial<Server>} change */
const editServer = (i, change) => stageServers(servers().map((s, j) => (j === i ? { ...s, ...change } : s)));
/** The row of server `i`. @param {number} i */
const serverRowId = (i) => (i ? `openrgb-${i + 1}` : 'openrgb');

function addServer() {
  const list = servers();
  // A server can be listed once: when this PC's is, the new one starts without an address.
  const local = list.some((s) => String(s.host || '').trim() === '127.0.0.1' && (s.port ?? 6742) === 6742);
  stageServers([...list, { host: local ? '' : '127.0.0.1', port: 6742, enabled: true }]);
  // Its row is drawn before the next frame: the cursor goes to its address.
  requestAnimationFrame(() => /** @type {HTMLElement | null} */ (document.querySelector(`#setting-${serverRowId(list.length)} cd-input`))?.focus());
}

/** The OpenRGB card's button. */
export const addServerButton = () => html`<cd-button small ghost icon="plus" label=${t('add')} ?disabled=${!here()} @click=${addServer}></cd-button>`;

/** A row for each OpenRGB server; one that says so without any. */
export function openrgbRows() {
  const off = !here();
  const list = servers();
  const eff = effectiveText('openrgb');
  const help = [t('openrgbText'), eff].filter(Boolean).join(' ');
  if (!list.length) return row({ id: 'openrgb', heading: t('openrgb'), help, content: val(t('none'), { dim: true }) });
  return repeat(list, (_s, i) => i, (s, i) => row({
    id: serverRowId(i), heading: i ? t('server', { i: i + 1 }) : t('openrgb'), help: i ? '' : help,
    content: html`<cd-input class="grow" label=${t('address', { i: i + 1 })} hide-label private placeholder="127.0.0.1" .value=${s.host ?? ''} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => editServer(i, { host: String(/** @type {any} */ (e.currentTarget).value ?? '').trim() })}></cd-input>
      <cd-number class="st-port" label=${t('port', { i: i + 1 })} hide-label min="1" max="65535" step="1" .value=${num(s.port, 6742)} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => editServer(i, { port: /** @type {any} */ (e.currentTarget).value })}></cd-number>
      <cd-switch label=${t('use', { i: i + 1 })} hide-label .checked=${s.enabled !== false} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => editServer(i, { enabled: /** @type {any} */ (e.currentTarget).checked })}></cd-switch>
      <cd-button small ghost icon-only icon="trash" label=${t('remove', { i: i + 1 })} ?disabled=${off}
        @click=${() => stageServers(servers().filter((_x, j) => j !== i))}></cd-button>`,
  }));
}

/* ─── Device pages ─── */

/** Whether device pages show their update rate: this browser's choice. */
const rate = signal(showsRate());

/** A choice of this browser's, not the service's: saved at once. */
export const showRateRow = () => row({
  id: 'show-rate', heading: t('rate'), help: t('rateWhere'), anywhere: true,
  content: html`<cd-switch label=${t('rate')} hide-label .checked=${rate.value}
    @change=${(/** @type {Event} */ e) => {
      const on = /** @type {HTMLInputElement} */ (e.currentTarget).checked;
      try { localStorage.setItem(SHOW_RATE_KEY, String(on)); } catch { /* private mode */ }
      rate.value = on;
    }}></cd-switch>`,
});
