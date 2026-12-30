// @ts-check
// ASUS Power Detector+'s eight board temperatures on a board whose sensor
// chips Candela knows (the ROG Astral RTX 5090, `power_detector.board.layout`):
// which words may be at which spots (by GPU Tweak III's sides, assumed), where
// the owner found them, the one word shown at each chip, and the sensor finder's
// arithmetic (which word rose most since a starting point). Nothing here talks
// to the service or the card.

/**
 * @typedef {import('./gpu-live.js').BoardSensor} BoardSensor
 * @typedef {import('./gpu-live.js').BoardSpot} BoardSpot
 * @typedef {import('./gpu-live.js').BoardLayout} BoardLayout
 */

/** A rise smaller than this (°C) isn't a sign: the words move by tenths at idle. */
export const CLEAR_RISE = 1;

/**
 * The word's key, "w0".
 * @param {number} word
 */
export const wordKey = (word) => `w${word}`;

/**
 * The spot the owner put this word at, or null.
 * @param {Record<string, string>} placed @param {number} word
 */
export const spotOf = (placed, word) => placed[wordKey(word)] ?? null;

/**
 * The word the owner put at this spot, or null.
 * @param {Record<string, string>} placed @param {string} spot
 * @returns {number | null}
 */
export function wordAt(placed, spot) {
  const hit = Object.entries(placed).find(([, s]) => s === spot);
  return hit ? Number(hit[0].slice(1)) : null;
}

/**
 * Whether the owner has placed all eight words.
 * @param {Record<string, string>} placed
 */
export const allPlaced = (placed) => Object.keys(placed).length >= 8;

/**
 * The placing with `word` at `spot`: the word leaves its old spot, and a word
 * that was at the spot loses its place.
 * @param {Record<string, string>} placed @param {number} word @param {string} spot
 * @returns {Record<string, string>}
 */
export function placeWord(placed, word, spot) {
  /** @type {Record<string, string>} */
  const out = {};
  for (const [w, s] of Object.entries(placed)) if (s !== spot && w !== wordKey(word)) out[w] = s;
  out[wordKey(word)] = spot;
  return out;
}

/**
 * @typedef {object} SpotGroup  Spots that share a pair of words (GPU Tweak III's side, assumed).
 * @property {string} pair     The pair's words, "0+7".
 * @property {number[]} words  The pair's words, by number.
 * @property {BoardSpot[]} spots   The group's spots, in the layout's order.
 * @property {{ word: number, spot: BoardSpot }[]} placed  The words the owner placed at these spots.
 * @property {BoardSpot[]} free    The spots no word is placed at.
 * @property {number[]} open       The pair's words not placed anywhere: at one of `free`, which not known.
 */

/**
 * The board's spots by the pair of words each may be (assumed: GPU Tweak III's
 * side groups), in the layout's order, each with what the owner placed there
 * and what's still open.
 * @param {BoardLayout} layout @param {Record<string, string>} placed
 * @returns {SpotGroup[]}
 */
export function groupsOf(layout, placed) {
  /** @type {Map<string, SpotGroup>} */
  const groups = new Map();
  for (const s of layout.spots) {
    const words = [...s.words].sort((a, b) => a - b);
    const pair = words.join('+');
    const g = groups.get(pair) ?? { pair, words, spots: [], placed: [], free: [], open: [] };
    g.spots.push(s);
    const w = wordAt(placed, s.name);
    if (w === null) g.free.push(s);
    else g.placed.push({ word: w, spot: s });
    groups.set(pair, g);
  }
  for (const g of groups.values()) g.open = g.words.filter((w) => !spotOf(placed, w));
  return [...groups.values()];
}

/**
 * The word shown at each chip of the ROG Astral RTX 5090 while nobody has found
 * them, for a service that doesn't say (`spots[].word`). The sides are GPU Tweak
 * III's; the order inside a pair is a guess, but for w6, the coolest word, at
 * the one chip away from every heat source.
 * @type {Record<string, number>}
 */
const SHOWN = { SU310: 0, SU317: 7, SU313: 2, SU314: 5, SU315: 1, SU316: 3, SU311: 6, SU312: 4 };

/**
 * The one word shown at each chip, by the chip's designator, every word once:
 * the owner's placing first, then the service's word, then what is left of the
 * chip's pair (the partner of a word placed at the other chip).
 * @param {BoardLayout} layout @param {Record<string, string>} placed
 * @returns {Record<string, number>}
 */
export function shownWords(layout, placed) {
  /** @type {Record<string, number>} */
  const out = {};
  for (const [w, s] of Object.entries(placed)) out[s] = Number(w.slice(1));
  const taken = new Set(Object.values(out));
  const give = (/** @type {string} */ spot, /** @type {number | null | undefined} */ word) => {
    if (typeof word !== 'number' || taken.has(word) || spot in out) return;
    out[spot] = word;
    taken.add(word);
  };
  for (const s of layout.spots) give(s.name, s.word ?? SHOWN[s.name]);
  for (const s of layout.spots) for (const w of s.words) give(s.name, w);
  for (const s of layout.spots) for (let w = 0; w < 8; w++) give(s.name, w);
  return out;
}

/** The pair whose order isn't a guess (see `SHOWN`). */
const SETTLED = [4, 6];

/**
 * Whether the word shown at `spot` is a guess: nobody has found either word of
 * its pair on this card (one found gives the other), and nothing else tells them apart.
 * @param {BoardSpot} spot @param {Record<string, string>} placed
 */
export const isGuess = (spot, placed) => !spot.words.some((w) => spotOf(placed, w)) && wordAt(placed, spot.name) === null
  && !(spot.words.length === 2 && SETTLED.every((w) => spot.words.includes(w)));

/**
 * @typedef {object} Rise  How far one word moved since the start.
 * @property {number} word
 * @property {string} name
 * @property {number} from
 * @property {number} now
 * @property {number} rise
 */

/**
 * Each word's rise since `start` (°C by word), the largest first.
 * @param {Record<number, number>} start @param {BoardSensor[]} sensors
 * @returns {Rise[]}
 */
export function risesOf(start, sensors) {
  return sensors
    .filter((x) => typeof start[x.word] === 'number')
    .map((x) => ({ word: x.word, name: x.name, from: start[x.word], now: x.c, rise: Math.round((x.c - start[x.word]) * 10) / 10 }))
    .sort((a, b) => b.rise - a.rise || a.word - b.word);
}

/**
 * What the rises say: the word that rose most, whether that's clear (at
 * least [CLEAR_RISE] and well ahead of the next), and the next one.
 * @param {Rise[]} rises
 * @returns {{ top: Rise | null, next: Rise | null, clear: boolean, close: boolean }}
 */
export function verdictOf(rises) {
  const top = rises[0] ?? null;
  const next = rises[1] ?? null;
  if (!top || top.rise < CLEAR_RISE) return { top, next, clear: false, close: false };
  const close = !!next && next.rise >= CLEAR_RISE && next.rise > top.rise * 0.6;
  return { top, next, clear: !close, close };
}

/**
 * The placing as text to share, so others can confirm Candela's assumed one.
 * @param {{ card: string, model: string | null, layout: BoardLayout, sensors: BoardSensor[], placed: Record<string, string> }} p
 */
export function placingText({ card, model, layout, sensors, placed }) {
  const words = [...sensors].sort((a, b) => a.word - b.word);
  const lines = [
    `Candela: where the board temperatures are on a ${card}${model ? ` (card model ${model})` : ''}, ${layout.name}`,
    `Placed by the owner, warming one spot at a time (${Object.keys(placed).length} of ${words.length}):`,
  ];
  for (const x of words) {
    const s = spotOf(placed, x.word);
    const spot = s ? layout.spots.find((p) => p.name === s) : null;
    lines.push(`w${x.word} (${x.name}) = ${spot ? `${spot.name}, ${spot.place}` : 'not placed'}`);
  }
  /** @type {Map<string, string[]>} */
  const assumed = new Map();
  for (const s of layout.spots) {
    const key = s.words.map((w) => `w${w}`).join('/');
    assumed.set(key, [...(assumed.get(key) ?? []), s.name]);
  }
  lines.push(`Candela's assumed pairs: ${[...assumed].map(([w, s]) => `${w} = ${s.join('/')}`).join(', ')}.`);
  return lines.join('\n');
}
