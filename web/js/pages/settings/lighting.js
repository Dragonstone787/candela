// @ts-check
// Settings › This PC › Light output: how profile switches fade, and the lighting
// while the screen is off or the PC is locked, the LCD screens too (`/api/idle`).

import { html, nothing } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { isObj, num } from '../../lib/util.js';
import { idleNow } from '../../lib/service.js';
import '../../kit/segmented.js';
import '../../kit/slider.js';
import '../../kit/number.js';
import { row, val } from './board.js';
import { Source } from './source.js';
import { t as words, here, save, setSetting, value } from './store.js';
import { formatNumber, messages } from '../../lib/i18n.js';

const t = messages('settings.lighting', {
  fade: 'Profile crossfade',
  fadeBetween: 'Fade between profiles; 0 switches at once.',
  fadeSaid: 'Profile crossfade: {s} s',
  fadeSaidNone: 'Profile crossfade: none',
  screenOff: 'Screen off',
  locked: 'PC locked',
  dimTo: '{what}: dim to',
  idleText: 'What the lights do then. Dimming acts on what goes to the devices: the brightness in the sidebar and the previews stay as they are.',
  older: 'The profile crossfade',
  actionKeep: 'Keep',
  actionDim: 'Dim',
  actionOff: 'Turn off',
  ruleSaid: '{what}: {rule}',
  ruleDim: 'dim to {level} %',
  ruleOff: 'lights off',
  ruleKeep: 'lights stay as they are',
  idleOlder: 'Dimming when idle needs a newer version of the Candela service.',
  idleCouldnt: 'Couldn’t read the idle settings: {why}',
  loading: 'Loading…',
  screens: 'LCD screens too',
  screensText: 'The LCD screens of coolers, cases and motherboards do the same: their pictures are dimmed, or they turn off. Their own brightness stays as it is.',
  screensOn: 'LCD screens too: on',
  screensOff: 'LCD screens too: off',
});
const ACTIONS = [
  { value: 'keep', label: t('actionKeep') },
  { value: 'dim', label: t('actionDim') },
  { value: 'off', label: t('actionOff') },
];

/** @typedef {{ action: string, level: number }} IdleRule */

/** What a rule does, for the toast. @param {string} what @param {IdleRule} r */
const ruleSaid = (what, r) => t('ruleSaid', { what, rule: r.action === 'dim' ? t('ruleDim', { level: r.level }) : r.action === 'off' ? t('ruleOff') : t('ruleKeep') });

/** The idle rules and whether they dim now (`GET /api/idle`). */
export const idle = new Source(() => api.get('/api/idle').then((v) => (isObj(v) ? v : {})));

/**
 * Changes one idle rule at once, with Undo.
 * @param {'screen_off' | 'locked'} key @param {string} id @param {string} what @param {IdleRule} rule @param {boolean} [undo]
 */
async function setRule(key, id, what, rule, undo = true) {
  const now = idle.peek() ?? {};
  const before = { action: 'keep', level: 30, ...(isObj(now[key]) ? now[key] : {}) };
  idle.set({ ...now, [key]: rule });
  const ok = await save(id, async () => { idle.set(await api.patch('/api/idle', { [key]: rule })); }, {
    done: ruleSaid(what, rule),
    undo: undo ? () => setRule(key, id, what, before, false) : undefined,
  });
  if (!ok) idle.set({ ...idle.peek(), [key]: before });
}

/** @param {'screen_off' | 'locked'} key @param {string} id @param {string} what */
function ruleRow(key, id, what) {
  const all = idle.value ?? {};
  const rule = /** @type {IdleRule} */ ({ action: 'keep', level: 30, ...(isObj(all[key]) ? all[key] : {}) });
  // The level keeps its place while it doesn't count, so the choice doesn't move.
  const level = num(rule.level, 30);
  return row({
    id, heading: what, anywhere: true, help: t('idleText'),
    aside: key === 'screen_off' && num(all.dim, 1) < 0.999 ? idleNow(all) : '',
    content: html`<cd-segmented small label=${what} hide-label data-role=${`idle-${key}`} .options=${ACTIONS} .value=${rule.action}
        @change=${(/** @type {Event} */ e) => setRule(key, id, what, { action: /** @type {any} */ (e.currentTarget).value, level })}></cd-segmented>
      <cd-number class=${rule.action === 'dim' ? 'st-level' : 'st-level st-hidden'} label=${t('dimTo', { what })} hide-label unit="%" min="0" max="100" step="5" .value=${level} ?disabled=${rule.action !== 'dim'}
        @change=${(/** @type {Event} */ e) => setRule(key, id, what, { action: 'dim', level: Math.round(/** @type {any} */ (e.currentTarget).value) })}></cd-number>`,
  });
}

/** Whether the LCD screens follow both rules, at once, with Undo. @param {boolean} on @param {boolean} [undo] */
async function setScreens(on, undo = true) {
  const before = idle.peek()?.screens !== false;
  idle.set({ ...idle.peek(), screens: on });
  const ok = await save('idle-screens', async () => { idle.set(await api.patch('/api/idle', { screens: on })); }, {
    done: t(on ? 'screensOn' : 'screensOff'),
    undo: undo ? () => setScreens(before, false) : undefined,
  });
  if (!ok) idle.set({ ...idle.peek(), screens: before });
}

/** Whether the LCD screens follow (none from an older service). */
function screensRow() {
  const all = idle.value ?? {};
  if (typeof all.screens !== 'boolean') return nothing;
  return row({
    id: 'idle-screens', heading: t('screens'), anywhere: true, help: t('screensText'),
    content: html`<cd-switch label=${t('screens')} hide-label data-role="idle-screens" .checked=${all.screens}
      @change=${(/** @type {Event} */ e) => setScreens(/** @type {HTMLInputElement} */ (e.currentTarget).checked)}></cd-switch>`,
  });
}

/**
 * What the lights do while the screen is off and while the PC is locked, and
 * whether the LCD screens follow; nothing where the system doesn't tell Candela.
 */
export function idleRows() {
  if (idle.value?.supported === false) return nothing;
  if (idle.value) return html`${ruleRow('screen_off', 'idle', t('screenOff'))}${ruleRow('locked', 'idle-locked', t('locked'))}${screensRow()}`;
  const failed = idle.failed.value;
  const text = failed === 'missing' ? t('idleOlder') : failed ? t('idleCouldnt', { why: failed }) : t('loading');
  return row({ id: 'idle', heading: t('screenOff'), anywhere: true, content: val(text, { tone: failed ? 'bad' : '', dim: !failed }) });
}

/** How long one profile fades into the next. */
export function fadeRow() {
  const ms = value(['profile_fade_ms']);
  if (typeof ms !== 'number') return row({ id: 'profile-fade', heading: t('fade'), content: val(words('older', { what: t('older') }), { dim: true }) });
  const s = ms / 1000;
  return row({
    id: 'profile-fade', heading: t('fade'), help: t('fadeBetween'),
    content: html`<cd-slider label=${t('fade')} hide-label unit="s" min="0" max=${Math.max(2, s)} step="0.05" .value=${s} ?disabled=${!here()}
      @change=${(/** @type {Event} */ e) => setSetting('profile-fade', ['profile_fade_ms'], Math.round(/** @type {any} */ (e.currentTarget).value * 1000), { said: (/** @type {number} */ v) => (v ? t('fadeSaid', { s: formatNumber(v / 1000) }) : t('fadeSaidNone')) })}></cd-slider>`,
  });
}
