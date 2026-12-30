// @ts-check
// Quick lighting (the Now block, shell/quick-lighting.js): a few looks and
// colours that cover the running profile's lighting for a while, on every
// device (unlinked ones too), without changing the profile (`/api/lighting/quick`,
// docs/develop/api/effects.md). Pure: what the looks are, what is sent for one, and the layer
// "Add to effects" makes of it.

import { normHex } from './color.js';
import { colourName } from './effect-words.js';
import { inSentence, messages } from './i18n.js';
import { isObj } from './util.js';

const tr = messages('shell.quick-looks', {
  rainbow: 'Rainbow wave',
  spectrum: 'Spectrum cycle',
  watercolour: 'Watercolour',
  breathing: 'Breathing',
  white: 'White',
  red: 'Red',
  orange: 'Orange',
  yellow: 'Yellow',
  green: 'Green',
  cyan: 'Cyan',
  blue: 'Blue',
  purple: 'Purple',
  quick: 'Quick lighting',
});

/** @type {Record<string, () => string>} */
const COLOUR_NAMES = {
  '#ffffff': () => tr('white'), '#ff2020': () => tr('red'), '#ff7a00': () => tr('orange'), '#ffd000': () => tr('yellow'),
  '#20e060': () => tr('green'), '#00d8ff': () => tr('cyan'), '#2f5bff': () => tr('blue'), '#b040ff': () => tr('purple'),
};
/** The colours offered: one click lights everything in one of them (Lighting › Effects' One colour too); colourLabel names them. */
export const ONE_COLOURS = Object.keys(COLOUR_NAMES);

/** The colour Breathing starts in, until another is picked. */
export const DEFAULT_COLOUR = '#2f5bff';

/** The accent colour, in a colour's place: a look in it follows the accent as it changes. */
export const ACCENT = 'accent';

/**
 * A look: its id, its name (`en`: in English), the effect it sends (`colour`: in the colour
 * picked), and whether the colour picked is its own.
 * @typedef {{ id: string, name: string, en: string, kind: string, effect: (colour: string) => Record<string, unknown>, coloured?: boolean }} QuickLook
 */

/** What `PUT /api/lighting/quick` gets. @typedef {{ name: string, effect: Record<string, unknown>, accent?: boolean }} QuickBody */

/** @type {readonly QuickLook[]} */
export const QUICK_LOOKS = Object.freeze([
  { id: 'rainbow', en: 'Rainbow wave', get name() { return tr('rainbow'); }, kind: 'rainbow_wave', effect: () => ({ type: 'rainbow_wave' }) },
  { id: 'spectrum', en: 'Spectrum cycle', get name() { return tr('spectrum'); }, kind: 'spectrum_cycle', effect: () => ({ type: 'spectrum_cycle' }) },
  { id: 'watercolour', en: 'Watercolour', get name() { return tr('watercolour'); }, kind: 'watercolour', effect: () => ({ type: 'watercolour' }) },
  { id: 'breathing', en: 'Breathing', get name() { return tr('breathing'); }, kind: 'breathing', coloured: true, effect: (c) => ({ type: 'breathing', colors: [c] }) },
]);

/**
 * The looks the service offers (all of them while its effects aren't known).
 * @param {{ kind: string }[] | null | undefined} catalog
 */
export const offeredLooks = (catalog) => (Array.isArray(catalog) && catalog.length
  ? QUICK_LOOKS.filter((l) => catalog.some((e) => e?.kind === l.kind)) : [...QUICK_LOOKS]);

/** A colour's name for people: the offered colour's, else its own ("pale blue"), else the hex. @param {string} hex */
export function colourLabel(hex) {
  const h = normHex(hex) || hex;
  if (COLOUR_NAMES[h]) return COLOUR_NAMES[h]();
  const n = colourName(h);
  return n ? n.charAt(0).toUpperCase() + n.slice(1) : h;
}

/**
 * What `PUT /api/lighting/quick` gets for a look in `colour` (the catalog's
 * example for the effect under it, so the service and the thumbnails agree).
 * @param {QuickLook} look @param {string} colour @param {{ kind: string, example?: any }[] | null} [catalog]
 * @returns {QuickBody}
 */
export function lookBody(look, colour, catalog = null) {
  const example = (Array.isArray(catalog) ? catalog.find((e) => e?.kind === look.kind)?.example : null) || {};
  const name = look.coloured ? `${look.name}, ${inSentence(colourLabel(colour))}` : look.name;
  return { name, effect: { ...(isObj(example) ? example : {}), ...look.effect(colour) } };
}

/** What `PUT /api/lighting/quick` gets for everything in one colour. @param {string} colour @returns {QuickBody} */
export function colourBody(colour) {
  const hex = normHex(colour) || '#ffffff';
  return { name: colourLabel(hex), effect: { type: 'solid', color: hex } };
}

/**
 * A look or one colour (`body`, made in the accent as it is now) that follows the
 * accent from here on. `name`: what the page calls it.
 * @param {QuickBody} body @param {string} name @returns {QuickBody}
 */
export const followAccent = (body, name) => ({ ...body, name, accent: true });

/**
 * Which look (its id, `colour:<hex>` or `colour:accent`) the quick lighting the
 * service says is: null when none covers the profile.
 * @param {{ name?: string, effect?: any, accent?: boolean } | null | undefined} quick
 */
export function lookOf(quick) {
  const e = quick?.effect;
  if (!isObj(e)) return null;
  if (e.type === 'solid') return `colour:${quick?.accent ? ACCENT : normHex(String(e.color || '')) || ''}`;
  return QUICK_LOOKS.find((l) => l.kind === e.type)?.id ?? 'other';
}

/** The colour of a quick look that has one (Breathing's, a colour's): a hex, or ACCENT. @param {{ effect?: any, accent?: boolean } | null | undefined} quick */
export function colourOf(quick) {
  const e = quick?.effect;
  if (!isObj(e)) return null;
  const c = e.type === 'solid' ? e.color : Array.isArray(e.colors) ? e.colors[0] : null;
  if (typeof c !== 'string') return null;
  return quick?.accent ? ACCENT : normHex(c) || null;
}

/**
 * The layer "Add to effects" puts on top of the profile's layers. A look's name is
 * saved in English, as every layer's that names its effect is (shownName, lib/effect-words.js).
 * @param {{ name?: string, effect?: any, accent?: boolean }} quick
 */
export function layerOf(quick) {
  const look = QUICK_LOOKS.find((l) => l.kind === quick?.effect?.type && l.name === quick?.name);
  return {
    name: String(look?.en ?? (quick?.name || tr('quick'))),
    enabled: true,
    effect: { ...(isObj(quick?.effect) ? quick.effect : {}) },
    ...(quick?.accent && { accent: true }),
    blend: 'normal',
    opacity: 1,
    devices: null,
  };
}
