// @ts-check
// Lighting in the accent colour, or in the colours of the album cover of the song
// playing (no DOM): a layer with its Accent colour or Album cover switch on (`accent`,
// `album`, docs/develop/api/scene.md) is drawn in those, its own colours kept for when
// the switch goes off. The engine does that for the LEDs (accent.rs and album.rs in
// crates/candela-core/src) and this for the pictures of an effect;
// test/fixtures/accent-effects.json and album-effects.json hold both to the same colours.

import { hexToRgb, normHex, rgbToHex } from './color.js';

const DARK = 0.3;
const MIDDLE = 0.65;
/** Palettes of the accent's shades: where on the palette, and how bright. @typedef {[number, number][]} Shades */
/** Dark to full: along a bar, or by a value. @type {Shades} */
const RISING = [[0, DARK], [0.5, MIDDLE], [1, 1]];
/** Dark to full and back, for effects that go round their palette. @type {Shades} */
const ROUND = [[0, DARK], [0.25, MIDDLE], [0.5, 1], [0.75, MIDDLE], [1, DARK]];
/** Fire's: black where nothing burns. @type {Shades} */
const FLAMES = [[0, 0], [0.3, DARK], [0.55, MIDDLE], [0.8, 1]];

/** The effects that take it as it is, for their colour or their colours. @type {Map<unknown, 'color' | 'colors'>} */
const PLAIN = new Map([['solid', 'color'], ['sweep', 'color'], ['breathing', 'colors'], ['chase', 'colors'], ['rain', 'colors'], ['twinkle', 'colors']]);
/** The effects that take a palette of its shades. @type {Map<unknown, Shades>} */
const SHADED = new Map([
  ['gradient', ROUND], ['rainbow_wave', ROUND], ['watercolour', ROUND], ['plasma', ROUND],
  ['fire', FLAMES], ['gauge', RISING], ['audio', RISING],
]);

/**
 * The setting of an effect the accent stands in for: null for one that has no
 * colours of its own (Spectrum cycle, the screen's).
 * @param {any} effect @returns {'color' | 'colors' | 'palette' | null}
 */
export const accentKey = (effect) => PLAIN.get(effect?.type) ?? (SHADED.has(effect?.type) ? 'palette' : null);

/**
 * An effect in the accent: a copy with its colours replaced, or the effect
 * itself when it takes none or there is no accent.
 * @param {any} effect @param {string | null | undefined} accent `#rrggbb`
 */
export function inAccent(effect, accent) {
  const hex = normHex(accent);
  const key = accentKey(effect);
  if (!hex || !key) return effect;
  if (key === 'color') return { ...effect, color: hex };
  if (key === 'colors') return { ...effect, colors: [hex] };
  const [r, g, b] = hexToRgb(hex);
  const shades = SHADED.get(effect.type) || RISING;
  return { ...effect, palette: shades.map(([pos, k]) => ({ pos, color: rgbToHex(r * k, g * k, b * k) })) };
}

/**
 * An effect in the colours of a cover: a copy with its colours replaced, or the
 * effect itself when it takes none or there are none. One colour is as the accent.
 * @param {any} effect @param {string[] | null | undefined} colours `#rrggbb` each, the main one first
 */
export function inAlbum(effect, colours) {
  const all = colours ?? [];
  const key = accentKey(effect);
  if (!all.length || !key) return effect;
  if (all.length === 1 || key === 'color' || effect.type === 'fire') return inAccent(effect, all[0]);
  if (key === 'colors') return { ...effect, colors: [...all] };
  const n = all.length;
  if (SHADED.get(effect.type) === ROUND) return { ...effect, palette: [...all, all[0]].map((color, i) => ({ pos: i / n, color })) };
  const [r, g, b] = hexToRgb(all[n - 1]);
  const dark = { pos: 0, color: rgbToHex(r * DARK, g * DARK, b * DARK) };
  return { ...effect, palette: [dark, ...[...all].reverse().map((color, i) => ({ pos: (i + 1) / n, color }))] };
}

/**
 * A layer's effect as it shows: in the song's colours when its switch is on and there
 * are some, else in the accent when that switch is on.
 * @param {any} layer @param {string | null | undefined} accent @param {string[] | null} [album]
 */
export const shownEffect = (layer, accent, album = null) => (layer?.album === true && album?.length ? inAlbum(layer.effect, album)
  : layer?.accent === true ? inAccent(layer.effect, accent) : layer?.effect);
