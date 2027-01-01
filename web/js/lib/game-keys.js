// @ts-check
// A game's keys as the Keybinds page's Games tab shows them (no DOM; pages/keyboard/games.js
// draws them): which keys of the drawn keyboard and which parts of the drawn mouse a
// binding marks, which actions the list shows for a group, a search and a key, the keys
// nothing in the game has, and the order of the games. The contract is `GET
// /api/games/keys` and `GET /api/games/keys/{id}` (in docs/develop/api/, with the games'
// routes). Keys are places, as browsers name them (`KeyJ`), the same names `GET
// /api/keyboards` gives the drawn keyboard's keys; a mouse button that is drawn is a place
// too, by its part of the drawn mouse (`MouseBack`, kit/mousemap.js).

/**
 * One part of a binding: a key by its place, a mouse button, a stick's button (by its
 * device's name, '' where the file names none, and its number from 1), a stick's or the
 * mouse's axis, a key by the game's number that Candela can't place, or anything else in
 * words (a key name Candela doesn't know).
 * @typedef {{ key: string } | { mouse: string } | { other: string } | { stick: { device: string, button: number } } | { stick_axis: number }
 *   | { mouse_axis: number } | { code: number }} Part
 * Parts held together.
 * @typedef {Part[]} Binding
 * `short`: a shorter name for a drawn key, where the name doesn't fit ("Gas +").
 * @typedef {{ id: string, name: string, group: string | null, changed: boolean, bindings: Binding[], short?: string }} Action
 * @typedef {{ id: string, name: string }} Group
 * `from`: which of several installs of the game the file is from (`LIVE`), where it has several.
 * @typedef {{ name: string, changed: number, from?: string | null }} GameFile
 * @typedef {'read' | 'no_file' | 'cant_read' | 'not_here'} State
 * A game of `GET /api/games/keys`. `holds`: what the game's file holds by its kind, all of
 * the game's keys or only what the player changed; a service older than 2026-12-25 doesn't say.
 * @typedef {{ id: string, name: string, state: State, experimental?: boolean, complete?: boolean, holds?: 'all' | 'changes',
 *   actions?: number, bound?: number, file?: GameFile | null, error?: { text: string, line?: number | null } | null }} Game
 * `GET /api/games/keys/{id}`.
 * @typedef {Game & { complete: boolean, preset?: string | null, layout?: string | null, groups: Group[], actions: Action[], unknown?: number }} GameKeys
 */

/** The places of the modifiers: held with another key, they aren't what a binding is about. */
export const MODIFIERS = new Set(['ControlLeft', 'ControlRight', 'ShiftLeft', 'ShiftRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight']);

/** Keys never offered as free: Windows' own (the Start menu), and Fn, which no program hears. */
const NEVER_FREE = new Set(['MetaLeft', 'MetaRight', 'Fn']);

/**
 * The parts of the drawn mouse (kit/mousemap.js) by what a binding calls the button: the
 * five buttons and the wheel's two turns. A tilted wheel and further buttons aren't drawn:
 * those are in the list only.
 */
export const MOUSE_PLACES = /** @type {Readonly<Record<string, string>>} */ (Object.freeze({
  left: 'MouseLeft', right: 'MouseRight', middle: 'MouseMiddle', back: 'MouseBack', forward: 'MouseForward', wheel_up: 'WheelUp', wheel_down: 'WheelDown',
}));
const MOUSE_BUTTONS = new Map(Object.entries(MOUSE_PLACES).map(([button, place]) => [place, button]));

/** The mouse button at a place, as a binding calls it (`back`); '' for a key's place. @param {string} place */
export const mouseButton = (place) => MOUSE_BUTTONS.get(place) ?? '';

/** The place of a binding's part: a key's, or a drawn mouse button's; '' for what isn't drawn. @param {Part} part */
function placeOf(part) {
  if ('key' in part) return typeof part.key === 'string' ? part.key : '';
  return 'mouse' in part && typeof part.mouse === 'string' && Object.hasOwn(MOUSE_PLACES, part.mouse) ? MOUSE_PLACES[part.mouse] : '';
}

/** The places a binding holds, in its order: its keys and its drawn mouse buttons. @param {Binding} binding @returns {string[]} */
export const placesOf = (binding) => binding.map(placeOf).filter(Boolean);

/**
 * What a binding marks on the drawings: its keys and mouse buttons besides the modifiers
 * (Ctrl+R marks R, W+S both, Shift with the back button that button); modifiers alone mark
 * themselves. Modifiers held with something that isn't drawn (a stick's button, a tilted
 * wheel) mark nothing: the drawings aren't what that binding is about.
 * @param {Binding} binding @returns {string[]}
 */
export function marked(binding) {
  const places = placesOf(binding);
  const main = places.filter((p) => !MODIFIERS.has(p));
  if (main.length) return main;
  return places.length === binding.length ? places : [];
}

/**
 * A binding's parts to show: the modifiers first, as keyboards and most games write them
 * ("Shift+U" where the file has U, then Shift); the rest in the file's order.
 * @param {Binding} binding @returns {Binding}
 */
export const heldFirst = (binding) => [
  ...binding.filter((p) => 'key' in p && MODIFIERS.has(p.key)), ...binding.filter((p) => !('key' in p && MODIFIERS.has(p.key))),
];

/** Every place an action's bindings hold, on the keyboard and on the mouse: what picking it shows, all of a combination. @param {Action} action @returns {string[]} */
export const keysOf = (action) => [...new Set(action.bindings.flatMap(placesOf))];

/** Whether one of an action's bindings holds the key or mouse button at a place, alone or with others. @param {Action} action @param {string} place */
export const holds = (action, place) => action.bindings.some((b) => placesOf(b).includes(place));

/** Whether an action has a binding at all. @param {Action} action */
export const bound = (action) => action.bindings.some((b) => b.length > 0);

/** A kind of modifier, whichever side: `ctrl`, `shift`, `alt` or `meta`. @typedef {'alt' | 'ctrl' | 'meta' | 'shift'} Mod */

/** The kind of modifier at a place, '' for another key. @param {string} place @returns {Mod | ''} */
export const modOf = (place) => (MODIFIERS.has(place) ? /** @type {Mod} */ (place.replace(/(Left|Right)$/, '').replace('Control', 'ctrl').toLowerCase()) : '');

/** The kinds of modifier a binding holds, sorted: Ctrl+Shift+R gives `['ctrl', 'shift']`. @param {Binding} binding @returns {Mod[]} */
export const modsOf = (binding) => /** @type {Mod[]} */ ([...new Set(placesOf(binding).map(modOf).filter(Boolean))].sort());

/**
 * The modifiers that go with what is on a place, for the small sign in its corner: those of
 * its bindings that hold one besides the place itself (R with Ctrl+R gives `['ctrl']`).
 * @param {{ binding: Binding }[]} here @param {string} place @returns {Mod[]}
 */
export function signOf(here, place) {
  if (MODIFIERS.has(place)) return [];
  return /** @type {Mod[]} */ ([...new Set(here.flatMap((h) => modsOf(h.binding)))].sort());
}

/**
 * What the drawings mark: for each place, the actions there and the binding that puts each
 * there, in the order of `actions`. With modifiers `held`, only the bindings with just these.
 * @param {Action[]} actions @param {Mod[]} [held] @returns {Map<string, { action: Action, binding: Binding }[]>}
 */
export function onKeys(actions, held = /** @type {Mod[]} */ ([])) {
  /** @type {Map<string, { action: Action, binding: Binding }[]>} */
  const out = new Map();
  const want = [...new Set(held)].sort().join('+');
  for (const action of actions) {
    for (const binding of action.bindings) {
      // A modifier held: only what works with it (with just these held).
      if (want && modsOf(binding).join('+') !== want) continue;
      for (const place of marked(binding)) {
        const here = out.get(place) ?? [];
        if (!here.some((h) => h.action === action && h.binding === binding)) here.push({ action, binding });
        out.set(place, here);
      }
    }
  }
  return out;
}

/** A text as a search compares it: small letters, no accents, single spaces. @param {string} text */
export const folded = (text) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().replace(/\s+/g, ' ').trim();

/**
 * The actions the list shows: of the group (`''` for all), every word of `query` in the
 * action's name or in the words of its keys, holding the key at `place` if there is one,
 * and without those that have no key unless `unbound`.
 * @param {Action[]} actions
 * @param {{ group?: string, query?: string, place?: string, unbound?: boolean, words?: (action: Action) => string[] }} how
 *   `words`: what stands on an action's keys, as the page shows them, so "ctrl" finds Ctrl+R.
 * @returns {Action[]}
 */
export function shown(actions, { group = '', query = '', place = '', unbound = true, words = () => [] }) {
  const wanted = folded(query).split(' ').filter(Boolean);
  return actions.filter((a) => {
    if (group && a.group !== group) return false;
    if (place && !holds(a, place)) return false;
    if (!unbound && !bound(a)) return false;
    if (!wanted.length) return true;
    const text = folded([a.name, ...words(a)].join(' '));
    return wanted.every((w) => text.includes(w));
  });
}

/**
 * The actions by group, in the order of the groups, those of no group (or of one the
 * answer doesn't list) last, under `null`. Groups with nothing to show are left out.
 * @param {Group[]} groups @param {Action[]} actions @returns {{ group: Group | null, actions: Action[] }[]}
 */
export function byGroup(groups, actions) {
  const known = new Set(groups.map((g) => g.id));
  const rest = actions.filter((a) => !a.group || !known.has(a.group));
  return [
    ...groups.map((group) => ({ group, actions: actions.filter((a) => a.group === group.id) })),
    { group: null, actions: rest },
  ].filter((g) => g.actions.length);
}

/**
 * The colours of the theme's set the groups take (its series colours): four, none of them
 * the first, which is the accent's blue that a key of several groups has. More groups
 * than these get none.
 */
export const GROUP_COLOURS = [2, 3, 5, 6];

/**
 * A colour for each group that has a key or mouse button on the drawings (of
 * GROUP_COLOURS), in the order of the groups. None for one group alone, and none at all
 * for more groups than there are colours: then the group filter tells them apart.
 * @param {Group[]} groups @param {Action[]} actions @returns {Map<string, number>}
 */
export function groupColours(groups, actions) {
  const used = groups.filter((g) => actions.some((a) => a.group === g.id && a.bindings.some((b) => marked(b).length)));
  if (used.length < 2 || used.length > GROUP_COLOURS.length) return new Map();
  return new Map(used.map((g, i) => [g.id, GROUP_COLOURS[i]]));
}

/**
 * Why a game's keys offer no free keys, or '' when they do. Not `complete`: `changes`, the
 * file holds only what the player changed; `part`, a file that holds all of the game's
 * keys wasn't read whole, or isn't the only one the game uses. `unknown`: it names keys
 * Candela doesn't know, and one of those may be a key that looks free.
 * @param {{ complete?: boolean, holds?: 'all' | 'changes', unknown?: number }} keys @returns {'' | 'changes' | 'part' | 'unknown'}
 */
export const noFree = (keys) => (!keys.complete ? (keys.holds === 'all' ? 'part' : 'changes') : (keys.unknown ?? 0) > 0 ? 'unknown' : '');

/**
 * The keys of the drawn keyboard that nothing in the game has: no binding holds them,
 * alone or with others, and none of Candela's hotkeys is that key alone. Only for a game
 * whose keys offer them ({@link noFree}); a key without a place (Fn, a knob) and Windows'
 * keys are never offered. In the drawing's order, row by row.
 * @template {{ id: string, code: string, x: number, y: number }} K
 * @param {K[]} keys  Of the drawing (lib/board.js). @param {Action[]} actions  All of the game's, whatever is filtered.
 * @param {Iterable<string>} [taken]  Places Candela's hotkeys have without a modifier.
 * @returns {K[]}
 */
export function freeKeys(keys, actions, taken = []) {
  const used = new Set([...actions.flatMap(keysOf), ...taken]);
  return keys.filter((k) => k.code && k.code === k.id && !NEVER_FREE.has(k.code) && !used.has(k.code))
    .sort((a, b) => (Math.round(a.y * 4) - Math.round(b.y * 4)) || a.x - b.x);
}

/**
 * The games as the page offers them: those whose keys were read first, then the others,
 * each in the service's order.
 * @param {Game[]} games @returns {Game[]}
 */
export const inOrder = (games) => [...games.filter((g) => g.state === 'read'), ...games.filter((g) => g.state !== 'read')];

/**
 * The game that shows: the one the address names if there is such a game, else the first
 * whose keys were read, else the first that is on this PC; '' when none is.
 * @param {Game[]} games @param {string} [wanted]
 */
export function gameToShow(games, wanted = '') {
  if (wanted && games.some((g) => g.id === wanted)) return wanted;
  return (games.find((g) => g.state === 'read') ?? games.find((g) => g.state !== 'not_here'))?.id ?? '';
}

/** Whether the list marks what the player changed: only where it tells something, some changed and some not. @param {Action[]} actions */
export const marksChanges = (actions) => actions.some((a) => a.changed) && actions.some((a) => !a.changed);
