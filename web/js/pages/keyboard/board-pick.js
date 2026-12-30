// @ts-check
// Which device the Keybinds page draws: the keyboard with the mouse beside it, or another
// with buttons. Which keyboard: a connected one that tells its size by
// its lights or its own keys, or the size the user picked, with the extra keys they said
// it has. The shape is theirs to say too where the keyboard doesn't tell. And which mouse
// is named beside it, where Candela knows more than one. The choices are kept in this
// browser; a mouse's by the name it has whichever way it is connected, on its cable or
// through its receiver. A keyboard's own page under Devices (its key test)
// draws that one, with the same controls and choices for what it doesn't tell (`id`).

import { on, storage } from '../../core.js';
import { html, nothing } from '../../base/lit.js';
import '../../kit/button.js';
import '../../kit/layout.js';
import '../../kit/menu.js';
import '../../kit/segmented.js';
import '../../kit/select.js';
import { SIZES, boardOf, sizeName } from '../../lib/board.js';
import { language, messages } from '../../lib/i18n.js';

/** @typedef {import('../../lib/buttons.js').Controller} Controller */
/** @typedef {import('../../lib/board.js').Kind} Kind @typedef {import('../../lib/board.js').Extra} Extra */
/**
 * `GET /api/keyboards`: the key at each place, and the keyboards connected; what one
 * doesn't tell of itself, its `size` or whether it is `iso`, is missing. The mice Candela
 * knows, the other devices with buttons, and the Stream Decks it shows nothing on, where
 * the service is new enough to say.
 * @typedef {{ keys: import('../../lib/board.js').Keys, keyboards: (Partial<Kind> & { id: string, name: string, keeps_keys?: boolean })[], mice?: Mouse[],
 *   controllers?: Controller[], stream_decks?: { id: string, name: string }[] }} Boards
 * A mouse: `itself` is the same whichever way it is connected; `settings`: it has settings
 * of its own, on its page.
 * @typedef {{ id: string, itself: string, name: string, connected: boolean, settings: boolean }} Mouse
 */

const t = messages('keyboard.board', {
  keyboard: 'Keyboard',
  connected: 'Connected',
  other: 'Another keyboard',
  shape: 'Shape',
  iso: 'European',
  ansi: 'American',
  extras: 'Extra keys',
  macro: 'Macro keys at the left',
  media: 'Media keys',
  knob: 'Knob',
  mouse: 'Mouse',
  device: 'Device',
  keyboardAndMouse: 'Keyboard and mouse',
});

/** What a keyboard may have besides, as a picked one is drawn with it. @type {Record<'macro' | 'media' | 'knob', Extra[]>} */
const EXTRAS = {
  macro: [1, 2, 3, 4, 5].map((n) => ({ name: `G${n}`, side: 'left' })),
  media: [{ name: 'Previous', code: 'MediaTrackPrevious', side: 'top_right' }, { name: 'Play', code: 'MediaPlayPause', side: 'top_right' },
    { name: 'Next', code: 'MediaTrackNext', side: 'top_right' }],
  knob: [{ name: 'Knob', side: 'top_right' }],
};
const EXTRA_IDS = /** @type {(keyof typeof EXTRAS)[]} */ (Object.keys(EXTRAS));

/** The extra keys the user said a picked keyboard has. @returns {(keyof typeof EXTRAS)[]} */
const pickedExtras = () => {
  const kept = storage.get('keyboard.extras');
  return EXTRA_IDS.filter((id) => Array.isArray(kept) && kept.includes(id));
};

/** The shape of a keyboard that doesn't tell: as the user said, else American in an English browser from there. */
const pickedShape = () => String(storage.get('keyboard.shape') || (/^en-(US|CA|AU|IN)$/i.test(navigator.language) ? 'ansi' : 'iso'));

/**
 * The keyboard that shows: its choice's value and what is drawn. `ask`: whether its shape
 * is the user's to say. `id`: that keyboard, drawn in the size the user picked when it
 * doesn't tell its own.
 * @param {Boards} boards @param {string} [id] @returns {{ value: string, kind: Kind, ask: boolean }}
 */
function chosen(boards, id = '') {
  const pick = String(storage.get('keyboard.board') || '');
  const known = boards.keyboards.filter((k) => k.size);
  const size = /^size:(\d+)$/.exec(pick)?.[1];
  const one = id ? known.find((k) => k.id === id) : known.find((k) => k.id === pick) ?? (size ? undefined : known[0]);
  const iso = pickedShape() === 'iso';
  if (one) return { value: one.id, kind: /** @type {Kind} */ ({ ...one, iso: one.iso ?? iso }), ask: one.iso == null };
  const kind = { size: size ?? SIZES[0], iso, extras: pickedExtras().flatMap((id) => EXTRAS[id]) };
  return { value: `size:${kind.size}`, kind, ask: true };
}

/**
 * Calls `changed` when a device comes, goes, or is turned on or off: it may be a keyboard.
 * @param {() => void} changed @param {AbortSignal} life
 */
export function onDevices(changed, life) {
  /** @type {string | null} */
  let was = null;
  on('status-live', (/** @type {{ devices?: { id: string, status?: { health?: string } }[] }} */ { devices }) => {
    if (!Array.isArray(devices)) return;
    const now = devices.map((d) => `${d.id} ${d.status?.health}`).join('\n');
    if (was !== null && now !== was) changed();
    was = now;
  }, life);
}

/** The drawing of the keyboard that shows, or of keyboard `id`. @param {Boards} boards @param {string} [id] */
export const drawnBoard = (boards, id = '') => boardOf(chosen(boards, id).kind, boards.keys);

/**
 * The controls that choose it. For keyboard `id`, only what it doesn't tell: its size
 * and the extra keys it has, its shape.
 * @param {Boards} boards @param {() => void} changed @param {string} [id]
 */
export function boardPicker(boards, changed, id = '') {
  const { value, ask } = chosen(boards, id);
  const known = id ? [] : boards.keyboards.filter((k) => k.size);
  const sized = value.startsWith('size:');
  const set = (/** @type {string} */ key, /** @type {unknown} */ v) => { storage.set(key, v); changed(); };
  const picked = (/** @type {string} */ key) => (/** @type {Event} */ e) => set(key, /** @type {any} */ (e.currentTarget).value);
  const extras = pickedExtras();
  return html`<cd-toolbar>
    ${sized ? html`<cd-menu label=${t('extras')} .items=${EXTRA_IDS.map((id) => ({
        label: t(id), checked: extras.includes(id), run: () => set('keyboard.extras', extras.includes(id) ? extras.filter((x) => x !== id) : [...extras, id]),
      }))}><cd-button small ghost icon="plus" label=${t('extras')}></cd-button></cd-menu>` : nothing}
    ${ask ? html`<cd-segmented small hide-label label=${t('shape')} .value=${pickedShape()} .options=${[{ value: 'iso', label: t('iso') }, { value: 'ansi', label: t('ansi') }]}
      @change=${picked('keyboard.shape')}></cd-segmented>` : nothing}
    ${!id || sized ? html`<cd-select small hide-label label=${t('keyboard')} settle="-1" lang=${language()} .value=${value} @change=${picked('keyboard.board')}
      .options=${[...known.map((k) => ({ value: k.id, label: k.name, group: t('connected') })),
        ...SIZES.map((s) => ({ value: `size:${s}`, label: sizeName(s), group: id ? undefined : t('other') }))]}></cd-select>` : nothing}
  </cd-toolbar>`;
}

/** The other devices with buttons. @param {Boards} boards @returns {Controller[]} */
const controllers = (boards) => (Array.isArray(boards.controllers) ? boards.controllers.filter((c) => c.keys?.length) : []);

/** The one that shows instead of the keyboard and the mouse; null for those. @param {Boards} boards @returns {Controller | null} */
export const chosenDevice = (boards) => controllers(boards).find((c) => c.id === storage.get('keyboard.device')) ?? null;

/**
 * The choice of what shows, where there is more than the keyboard and the mouse.
 * @param {Boards} boards @param {() => void} changed
 */
export function devicePicker(boards, changed) {
  const all = controllers(boards);
  if (!all.length) return nothing;
  // Two of a kind are told apart by their number.
  const label = (/** @type {Controller} */ c, /** @type {number} */ i) => {
    const before = all.slice(0, i).filter((x) => x.name === c.name).length;
    return before ? `${c.name} (${before + 1})` : c.name;
  };
  return html`<cd-segmented class="kb-device" hide-label label=${t('device')} .value=${chosenDevice(boards)?.id ?? ''}
    .options=${[{ value: '', label: t('keyboardAndMouse') }, ...all.map((c, i) => ({ value: c.id, label: label(c, i) }))]}
    @change=${(/** @type {Event} */ e) => { storage.set('keyboard.device', /** @type {any} */ (e.currentTarget).value); changed(); }}></cd-segmented>`;
}

/**
 * The mouse named beside the keyboard: the one chosen in this browser, else the first
 * connected, else the first; null while Candela knows none.
 * @param {Boards} boards @returns {Mouse | null}
 */
export function chosenMouse(boards) {
  const mice = Array.isArray(boards.mice) ? boards.mice : [];
  const pick = String(storage.get('keyboard.mouse') || '');
  return mice.find((m) => m.itself === pick) ?? mice.find((m) => m.connected) ?? mice[0] ?? null;
}

/**
 * The choice of mouse, where Candela knows more than one.
 * @param {Boards} boards @param {() => void} changed
 */
export function mousePicker(boards, changed) {
  const mice = Array.isArray(boards.mice) ? boards.mice : [];
  if (mice.length < 2) return nothing;
  return html`<cd-select small hide-label label=${t('mouse')} settle="-1" .value=${chosenMouse(boards)?.itself ?? ''}
    .options=${mice.map((m) => ({ value: m.itself, label: m.name }))}
    @change=${(/** @type {Event} */ e) => { storage.set('keyboard.mouse', /** @type {any} */ (e.currentTarget).value); changed(); }}></cd-select>`;
}
