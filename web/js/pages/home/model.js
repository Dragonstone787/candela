// @ts-check
// Home's dashboard without the DOM (docs/develop/website.md, "Home"): what a
// dashboard is (sections of cards, the shape `GET /api/dashboards` keeps), the
// automatic Overview built from what this PC has, and the overview grid's
// arithmetic: how many tracks a width holds, which
// sections share a row and where a section's cards sit. How tall a card is
// comes from the card alone, never from its neighbours (home.css): a tile is
// `h` rows of `--cell-h`, a list or a control as tall as what it shows.

import { messages } from '../../lib/i18n.js';

/** The names the automatic Overview gives itself and its sections (kept as they are once edited). */
const t = messages('home.model', {
  overview: 'Overview',
  now: 'Now',
  system: 'System',
  cooling: 'Cooling',
  gpu: 'Graphics card',
  lighting: 'Lighting',
});

/** The version of the dashboards' format (plan, 4.7). */
export const DASHBOARD_VERSION = 1;

/** The narrowest track of the overview grid, px (plan, 4.2 and 5.5). */
export const TRACK_MIN = 360;
/**
 * The page draws each column of a section's grid as this many narrower ones,
 * so cards that share the free columns of a row (placeCards) share them
 * evenly: four tiles in six columns are one and a half each.
 */
export const SUB = 6;

/**
 * A card: its type, its size in columns and rows of its section's grid (`w` may
 * be "full"), and what it shows (`reading`, a signal's name, for the cards of
 * one reading). Cards of a type the page doesn't know are left out.
 * @typedef {{ id: string, type: CardType, w: number | 'full', h: number, reading?: string }} Card
 */

/**
 * The card types (plan, 4.1, as far as Home has them now). The service also
 * knows "quick", the old Now card: its profile, lights and brightness are the
 * sidebar's Now block's, so the website keeps it as the Cooling preset card
 * (tidyBoards).
 * @typedef {'alerts' | 'gauge' | 'stat' | 'meter' | 'fans' | 'pump' | 'gpu-fans' | 'curve'
 *   | 'power' | 'pins' | 'gpu-preset' | 'effect' | 'device'} CardType
 */

/**
 * A section: its title, how many tracks it wants (2 or 4), when it shows
 * ("always"; "game" and "alert" come with edit mode) and its cards.
 * @typedef {{ id: string, title: string, span: 2 | 4, show: 'always' | 'game' | 'alert', cards: Card[] }} Section
 */

/**
 * A dashboard: a tab of Home. `auto`: built from the hardware (the Overview
 * until it is edited), without sections of its own.
 * @typedef {{ id: string, name: string, auto?: boolean, sections: Section[] }} Dashboard
 */
/** @typedef {{ version: number, dashboards: Dashboard[] }} Dashboards */

/**
 * What this PC has, as far as the Overview needs to know: which readings have
 * a value, the fans and pumps, the lighting devices, and the extras.
 * @typedef {{
 *   readings: Set<string>,
 *   memory: boolean,
 *   wholePc: boolean,
 *   fans: number,
 *   pumps: string[],
 *   gpuFans: boolean,
 *   cooling: boolean,
 *   pins: boolean,
 *   gpuPreset: boolean,
 *   lighting: { id: string, kind: string }[],
 * }} Hardware
 */

/**
 * Whether a card is as tall as what it shows (a list, a line of alerts, a
 * control, a one-row bar) rather than `h` rows.
 * @param {Pick<Card, 'type' | 'h'>} c
 */
export const contentHigh = (c) => c.type === 'alerts' || c.type === 'fans' || c.type === 'curve' || c.type === 'gpu-preset' || (c.type === 'meter' && c.h < 2);

/** Cards that keep their width on the automatic Overview too: the device tiles, one size side by side. @param {Pick<Card, 'type'>} c */
const keepsSize = (c) => c.type === 'device';

/** At most this many device cards in the automatic Lighting section (plan, 4.4). */
export const DEVICE_CARDS = 6;

/**
 * The automatic Overview (plan, 4.4): Now (the alerts) always; System with
 * the readings this PC has; Cooling with fans or pumps; Graphics card with a
 * GPU; Lighting with lighting devices (the effect and up to six devices). A
 * section without a card is left out, and so is a card without its reading:
 * nothing shows a number this PC doesn't have. Nothing shows twice: the
 * profile, the lights and the brightness are the sidebar's Now block's, and
 * the pump is a row of the Fans card.
 * @param {Hardware} hw
 * @returns {Dashboard}
 */
export function overview(hw) {
  const has = (/** @type {string} */ r) => hw.readings.has(r);
  /** @type {Section[]} */
  const sections = [];
  /** @param {string} id @param {string} title @param {2 | 4} span @param {(Card | false)[]} cards */
  const add = (id, title, span, cards) => {
    const kept = /** @type {Card[]} */ (cards.filter(Boolean));
    if (kept.length) sections.push({ id, title, span, show: 'always', cards: kept });
  };

  add('now', t('now'), 2, [
    { id: 'alerts', type: 'alerts', w: 2, h: 1 },
  ]);

  add('system', t('system'), 2, [
    has('cpu.temp') && { id: 'cpu-temp', type: 'gauge', w: 1, h: 2, reading: 'cpu.temp' },
    has('cpu.load') && { id: 'cpu-load', type: 'stat', w: 1, h: 2, reading: 'cpu.load' },
    has('gpu.temp') && { id: 'gpu-temp', type: 'gauge', w: 1, h: 2, reading: 'gpu.temp' },
    has('coolant') && { id: 'coolant', type: 'stat', w: 1, h: 2, reading: 'coolant' },
    hw.memory && { id: 'memory', type: 'meter', w: 1, h: 2, reading: 'memory' },
    hw.wholePc && { id: 'whole-pc', type: 'stat', w: 1, h: 2, reading: 'whole-pc' },
  ]);

  // The graphics card's fans are a group of the Fans list when there is one.
  const fans = hw.fans + hw.pumps.length > 0;
  add('cooling', t('cooling'), 2, [
    fans && { id: 'fans', type: 'fans', w: 'full', h: 1 },
    hw.gpuFans && !fans && { id: 'gpu-fans', type: 'gpu-fans', w: 1, h: 2 },
    hw.cooling && fans && { id: 'curve', type: 'curve', w: 'full', h: 1 },
  ]);

  const gpu = has('gpu.power') || has('gpu.power_load') || has('gpu.clock') || hw.pins;
  if (gpu) {
    add('gpu', t('gpu'), 2, [
      (has('gpu.power') || has('gpu.power_load')) && { id: 'gpu-power', type: 'power', w: 1, h: 2, reading: has('gpu.power') ? 'gpu.power' : 'gpu.power_load' },
      has('gpu.clock') && { id: 'gpu-clock', type: 'stat', w: 1, h: 2, reading: 'gpu.clock' },
      hw.pins && { id: 'pins', type: 'pins', w: 2, h: 2 },
      hw.gpuPreset && { id: 'gpu-preset', type: 'gpu-preset', w: 'full', h: 1 },
    ]);
  }

  if (hw.lighting.length) {
    const shown = hw.lighting.slice(0, DEVICE_CARDS);
    add('lighting', t('lighting'), 4, [
      { id: 'effect', type: 'effect', w: 2, h: 2 },
      ...shown.map((d) => /** @type {Card} */ ({ id: `device:${d.id}`, type: 'device', w: 2, h: 2, reading: d.id })),
    ]);
  }

  return { id: 'overview', name: t('overview'), sections };
}

/** The dashboards when there are only the automatic ones. @param {Hardware} hw @returns {Dashboards} */
export const automatic = (hw) => ({ version: DASHBOARD_VERSION, dashboards: [overview(hw)] });

/** How many tracks a width holds (plan, 4.2). @param {number} width @param {number} gap @param {number} [min] */
export const tracksFor = (width, gap, min = TRACK_MIN) => Math.max(1, Math.floor((width + gap) / (min + gap)));

/** A card's width in columns of a grid `cols` wide. @param {Card} c @param {number} cols */
export const cardCols = (c, cols) => (c.w === 'full' ? cols : Math.max(1, Math.min(cols, c.w)));

/** Where a card sits in its section's grid: column and row (from 0), width and height. @typedef {{ col: number, row: number, w: number, h: number }} Place */

/**
 * Where cards sit in a grid `cols` wide: each at the first place it fits,
 * looking from the top left every time (as CSS grid does with
 * `grid-auto-flow: row dense`). `tall` says how high a card is: its rows, or
 * what the page measured, so a tile keeps its size beside a long list and the
 * cards after it move up under it. Nothing grows to end level with a
 * neighbour.
 *
 * With `grow` (the automatic Overview) cards take the free columns a PC
 * without some reading leaves: cards of one height side by side share the ones
 * after them, any other card takes those to its right. Device tiles keep their
 * width: a gallery of one size, which may end before its row does. Without it
 * (a dashboard of the user's) every card is as wide as it was set. With `sub`
 * (SUB) each column counts as that many: the places are in those, so the free
 * columns are shared evenly.
 * @param {Card[]} cards @param {number} cols @param {boolean} [grow] @param {number} [sub] @param {(c: Card) => number} [tall]
 * @returns {{ rows: number, places: Place[] }}
 */
export function placeCards(cards, cols, grow = true, sub = 1, tall = (c) => c.h) {
  const all = cols * sub;
  /** @type {Place[]} */
  const places = [];
  /** Whether no card but those of `own` is in the way. */
  const free = (/** @type {number} */ row, /** @type {number} */ col, /** @type {number} */ w, /** @type {number} */ h, /** @type {number[]} */ own = []) =>
    col + w <= all && !places.some((p, i) => p.col < col + w && col < p.col + p.w && p.row < row + h && row < p.row + p.h && !own.includes(i));
  for (const card of cards) {
    const w = cardCols(card, cols) * sub;
    const h = Math.max(1, tall(card));
    // The first row a card fits is the top, or right under another card.
    const tops = [...new Set([0, ...places.map((p) => p.row + p.h)])].sort((a, b) => a - b);
    for (const row of tops) {
      let col = 0;
      while (col + w <= all && !free(row, col, w, h)) col += sub;
      if (col + w > all) continue;
      places.push({ col, row, w, h });
      break;
    }
  }
  const rows = places.reduce((m, p) => Math.max(m, p.row + p.h), 0);
  if (!grow) return { rows, places };

  // Tiles all of one size in more than one row, the last not full: as many in every row (six in
  // four columns as three and three), so that none is stretched to twice the others' width.
  const h0 = cards.length ? Math.max(1, tall(cards[0])) : 1;
  const alike = cards.length > cols && cards.length % cols !== 0
    && cards.every((c) => !keepsSize(c) && !contentHigh(c) && cardCols(c, cols) === 1 && Math.max(1, tall(c)) === h0);
  const per = alike ? cards.length / Math.ceil(cards.length / cols) : 0;
  if (per && Number.isInteger(per) && all % per === 0) {
    const w = all / per;
    return { rows: (cards.length / per) * h0, places: cards.map((_, i) => ({ col: (i % per) * w, row: Math.floor(i / per) * h0, w, h: h0 })) };
  }

  // Cards side by side, of one height, share the columns free after them.
  /** @type {Map<string, number[]>} */
  const bands = new Map();
  places.forEach((p, i) => {
    if (keepsSize(cards[i])) return;
    const key = `${p.row}:${contentHigh(cards[i]) ? 'content' : cards[i].h}`;
    if (!bands.has(key)) bands.set(key, []);
    bands.get(key)?.push(i);
  });
  for (const group of bands.values()) {
    group.sort((a, b) => places[a].col - places[b].col);
    const first = places[group[0]];
    const high = Math.max(...group.map((i) => places[i].h));
    let end = first.col;
    let joined = true;
    for (const i of group) {
      if (places[i].col !== end) joined = false;
      end = places[i].col + places[i].w;
    }
    if (!joined) continue;
    let extra = 0;
    while (free(first.row, end + extra, 1, high, group)) extra++;
    let col = first.col;
    group.forEach((i, k) => {
      const p = places[i];
      p.w += Math.floor(extra / group.length) + (k < extra % group.length ? 1 : 0);
      p.col = col;
      col += p.w;
    });
  }
  // Any other hole: the card on its left grows into it.
  places.forEach((p, i) => {
    if (keepsSize(cards[i])) return;
    while (free(p.row, p.col + p.w, 1, p.h, [i])) p.w++;
  });
  return { rows, places };
}

/** How many rows cards take in a grid `cols` wide (placeCards). @param {Card[]} cards @param {number} cols */
export const packRows = (cards, cols) => placeCards(cards, cols).rows;

/** A section in its row: its index, its span, its columns, its rows and its cards' places. @typedef {{ index: number, span: number, cols: number, rows: number, places: Place[] }} SectionPlace */

/**
 * The sections in rows of tracks (plan, 4.2): each wants its span (at most the
 * tracks there are), sections fill a row in order, and the last one in a row
 * stretches over what is left of it. Each gets two columns per track (two on a
 * phone, with one track), the rows its cards take and where they sit (in
 * columns of `sub`, placeCards; `cols` stays in whole columns).
 * @param {Pick<Section, 'span' | 'cards'>[]} sections @param {number} tracks @param {boolean} [grow] (placeCards) @param {number} [sub]
 * @param {(c: Card) => number} [tall]
 * @returns {SectionPlace[][]}
 */
export function sectionRows(sections, tracks, grow = true, sub = 1, tall = undefined) {
  /** @type {SectionPlace[][]} */
  const out = [];
  /** @type {SectionPlace[]} */
  let row = [];
  let used = 0;
  const flush = () => {
    if (!row.length) return;
    row[row.length - 1].span += tracks - used;
    for (const s of row) {
      s.cols = tracks === 1 ? 2 : s.span * 2;
      const placed = placeCards(sections[s.index].cards, s.cols, grow, sub, tall);
      s.rows = placed.rows;
      s.places = placed.places;
    }
    out.push(row);
    row = [];
    used = 0;
  };
  sections.forEach((s, index) => {
    const want = Math.min(s.span, tracks);
    if (used + want > tracks) flush();
    row.push({ index, span: want, cols: 0, rows: 0, places: [] });
    used += want;
  });
  flush();
  return out;
}

/* ─── Saved dashboards and edit mode (plan, 4.3 and 4.7) ─── */

/** The id of the automatic dashboard. */
export const OVERVIEW = 'overview';

/** The most dashboards, sections, cards and characters the service keeps (dashboards.rs). */
export const LIMITS = Object.freeze({ dashboards: 16, sections: 16, cards: 48, cardsTotal: 160, name: 40, id: 40, ref: 160, w: 8, h: 6 });

/** @typedef {[number | 'full', number]} Size */

const STAT = /** @type {Size[]} */ ([[1, 2], [1, 1], [2, 1], [2, 2], [1, 3], [2, 3]]);
const GAUGE = /** @type {Size[]} */ ([[1, 2], [2, 2], [1, 3], [2, 3]]);
const LINE = /** @type {Size[]} */ ([[2, 1], [4, 1], ['full', 1]]);
const PRESET = /** @type {Size[]} */ ([[2, 1], [4, 1], ['full', 1]]);

/**
 * The sizes each card type may take, the one a new card gets first (plan, 4.1:
 * columns × rows of its section's grid).
 * @type {Readonly<Record<CardType, Size[]>>}
 */
export const SIZES = Object.freeze({
  alerts: LINE,
  gauge: GAUGE,
  stat: STAT,
  meter: [[1, 2], [2, 2], [2, 1], [1, 1], [3, 1], [4, 1]],
  fans: [['full', 1], [2, 1], [4, 1]],
  pump: GAUGE,
  'gpu-fans': STAT,
  curve: PRESET,
  power: STAT,
  pins: [[2, 2], [4, 2]],
  'gpu-preset': PRESET,
  effect: [[2, 2], [4, 2]],
  device: [[2, 2], [1, 2], [2, 3], [3, 2], [4, 2], [4, 3]],
});

/** The card types, in the order the service lists them. */
export const TYPES = /** @type {CardType[]} */ (Object.keys(SIZES));

/** Whether two sizes are the same. @param {Size} a @param {Size} b */
export const sameSize = (a, b) => a[0] === b[0] && a[1] === b[1];

/** The sizes a card may take, its own first when it isn't one of them. @param {Pick<Card, 'type' | 'w' | 'h'>} c @returns {Size[]} */
export function sizesFor(c) {
  const list = SIZES[c.type] ?? STAT;
  return list.some((s) => sameSize(s, [c.w, c.h])) ? list : [[c.w, c.h], ...list];
}

/**
 * Whether this PC has what a card shows: its reading, its fans, its device. A
 * card without it is left out of the dashboard, and shows "No data" in edit mode.
 * @param {Card} c @param {Hardware} hw
 */
export function available(c, hw) {
  const r = c.reading ?? '';
  const fans = hw.fans + hw.pumps.length > 0;
  switch (c.type) {
    case 'alerts': return true;
    case 'meter': return hw.memory;
    case 'fans': return fans;
    case 'pump': return hw.pumps.includes(r);
    case 'gpu-fans': return hw.gpuFans;
    case 'curve': return hw.cooling && fans;
    case 'pins': return hw.pins;
    case 'gpu-preset': return hw.gpuPreset;
    case 'effect': return hw.lighting.length > 0;
    case 'device': return hw.lighting.some((d) => d.id === r);
    case 'power': return hw.readings.has(r) || (r === 'gpu.power' && hw.readings.has('gpu.power_load'));
    case 'stat': if (r === 'whole-pc') return hw.wholePc; // falls through
    default: return !!r && hw.readings.has(r);
  }
}

/** A card's or section's id that isn't among `taken`: `base`, else `base-2`, `base-3`… @param {string} base @param {Set<string>} taken */
export function freeId(base, taken) {
  const b = base || 'card';
  if (!taken.has(b)) return b;
  for (let n = 2; ; n++) if (!taken.has(`${b}-${n}`)) return `${b}-${n}`;
}

/** A dashboard's or section's id made from its name: letters, digits and `-`. @param {string} name */
export const slug = (name) => name.toLowerCase().normalize('NFKD').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 32) || 'dashboard';

/** The ids of every card on a dashboard. @param {Dashboard} d */
export const cardIds = (d) => new Set(d.sections.flatMap((s) => s.cards.map((c) => c.id)));

/** A deep copy (dashboards are plain JSON). @template T @param {T} v @returns {T} */
export const copy = (v) => JSON.parse(JSON.stringify(v));

/** The automatic Overview, as it is kept before it is edited. @returns {Dashboard} */
export const autoOverview = () => ({ id: OVERVIEW, name: t('overview'), auto: true, sections: [] });

/**
 * Dashboards as the website can show them: the Overview first (the automatic
 * one when it is missing), sizes the grid can hold, card types this website
 * draws (others are left out), ids unique.
 * @param {any[]} list @returns {Dashboard[]}
 */
export function tidyBoards(list) {
  /** @type {Dashboard[]} */
  const out = [];
  const ids = new Set();
  for (const d of Array.isArray(list) ? list : []) {
    if (!d || typeof d.id !== 'string' || !d.id || ids.has(d.id)) continue;
    ids.add(d.id);
    const name = typeof d.name === 'string' && d.name.trim() ? d.name.trim() : d.id;
    if (d.auto && d.id === OVERVIEW) { out.push({ id: d.id, name, auto: true, sections: [] }); continue; }
    const taken = new Set();
    /** @type {Section[]} */
    const sections = [];
    for (const s of Array.isArray(d.sections) ? d.sections : []) {
      if (!s || typeof s.id !== 'string') continue;
      /** @type {Card[]} */
      const cards = [];
      for (const card of Array.isArray(s.cards) ? s.cards : []) {
        const c = oldQuick(card, d);
        if (!c || typeof c.id !== 'string' || taken.has(c.id) || !TYPES.includes(c.type)) continue;
        taken.add(c.id);
        const w = c.w === 'full' ? 'full' : Math.max(1, Math.min(LIMITS.w, Math.round(Number(c.w) || 2)));
        // The alerts and the fans are as tall as what they show: an older dashboard's rows for them go.
        const h = c.type === 'alerts' || c.type === 'fans' ? 1 : Math.max(1, Math.min(LIMITS.h, Math.round(Number(c.h) || 2)));
        cards.push({ id: c.id, type: c.type, w, h, ...(typeof c.reading === 'string' ? { reading: c.reading } : {}) });
      }
      sections.push({ id: s.id, title: typeof s.title === 'string' ? s.title : '', span: s.span === 4 ? 4 : 2, show: s.show === 'game' || s.show === 'alert' ? s.show : 'always', cards });
    }
    // Saved in one of 0.2.0-beta.2's layouts, with nothing this page draws: the automatic one, not an empty page.
    if (d.id === OVERVIEW && d.layout && !sections.some((x) => x.cards.length)) { out.push({ ...autoOverview(), name }); continue; }
    out.push({ id: d.id, name, sections });
  }
  const at = out.findIndex((d) => d.id === OVERVIEW);
  if (at < 0) out.unshift(autoOverview());
  else if (at > 0) out.unshift(...out.splice(at, 1));
  return out;
}

/**
 * The old Now card ("quick") as what is left of it: the Cooling preset card,
 * one row high, unless its dashboard has one already (then it is left out).
 * Other cards as they are.
 * @param {any} c @param {any} board
 */
function oldQuick(c, board) {
  if (!c || c.type !== 'quick') return c;
  const sections = Array.isArray(board.sections) ? board.sections : [];
  if (sections.some((/** @type {any} */ s) => Array.isArray(s?.cards) && s.cards.some((/** @type {any} */ x) => x?.type === 'curve'))) return null;
  return { ...c, type: 'curve', w: 2, h: 1 };
}

/** Where a card is: its section's and its own index. @typedef {{ s: number, c: number }} At */

/** Where the card `id` is on `d`, or null. @param {Dashboard} d @param {string} id @returns {At | null} */
export function findCard(d, id) {
  for (let s = 0; s < d.sections.length; s++) {
    const c = d.sections[s].cards.findIndex((x) => x.id === id);
    if (c >= 0) return { s, c };
  }
  return null;
}

/**
 * Moves the card at `from` to `to` (the index it gets in its new section,
 * counted without it). Changes `d`.
 * @param {Dashboard} d @param {At} from @param {At} to
 */
export function moveCard(d, from, to) {
  const [card] = d.sections[from.s].cards.splice(from.c, 1);
  if (!card) return;
  const cards = d.sections[to.s].cards;
  cards.splice(Math.max(0, Math.min(cards.length, to.c)), 0, card);
}

/**
 * Where a card goes one step earlier (`-1`) or later (`1`) in reading order: in
 * its section, else to the end of the section before or the start of the next.
 * Null at either end of the dashboard.
 * @param {Dashboard} d @param {At} at @param {-1 | 1} step @returns {At | null}
 */
export function stepCard(d, at, step) {
  const n = d.sections[at.s].cards.length;
  if (step < 0 && at.c > 0) return { s: at.s, c: at.c - 1 };
  if (step > 0 && at.c < n - 1) return { s: at.s, c: at.c + 1 };
  const s = at.s + step;
  if (s < 0 || s >= d.sections.length) return null;
  return { s, c: step < 0 ? d.sections[s].cards.length : 0 };
}
