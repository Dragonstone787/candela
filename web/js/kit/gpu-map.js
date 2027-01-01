// @ts-check
// <cd-gpu-map>: a graphics card's thermal map, drawn as the board seen from
// above: the GPU's die in the middle with its temperature and hot spot, the
// memory chips around it where the card has them, the voltage regulators, the
// cache dies of a chiplet GPU, ASUS Power Detector+'s board temperatures (or
// GPU Tweak III's four sides, behind a switch) and the 12V-2x6 connector, each
// value written where it's measured. A board Candela knows (the ROG Astral RTX
// 5090, kit/gpu-board.js) is drawn as it is, with its eight sensor chips at
// their places, each a dot with its own temperature beside it. Which sensor of
// a pair is which is Candela's guess until the owner finds it with the sensor
// finder (kit/sensor-finder.js); the chip's tooltip and the map's "?" say so.
// Everything is tinted on one scale of temperature (lib/heat.js), the memory
// chips by the memory's temperature. A card with memory on both sides of its board (a
// clamshell board, like the RTX 3090) gets a Front / Back switch. What the card
// doesn't report isn't drawn.

import { CdElement } from '../base/element.js';
import { html, nothing, svg } from '../base/lit.js';
import { tileText, toneOf } from './tile.js';
import { messages } from '../lib/i18n.js';
import { memText } from '../lib/gpu-live.js';
import { HEAT_AT, heatColour, heatStyle } from '../lib/heat.js';
import { ANY_BOARD, BACK_ART, boardList, BOARDS, box, disc, drawBoard, onBoard, PCB } from './gpu-board.js';
import './segmented.js';
import './button.js';
import './help.js';

/** The map's words, in one place for translating. */
const t = messages('shell.kit.gpu-map', {
  label: 'Thermal map',
  gpu: 'GPU',
  hotspot: 'hot spot',
  hotShort: 'hot',
  // On the board, and in the read-out sentence: "VRAM 70 °C".
  vram: 'VRAM',
  // After it, where the card reports its memory's single sensors: "VRAM 72 °C (8 sensors, 62 to 72 °C)".
  vramSaid: { one: '{n} sensor, {lo} to {hi} °C', other: '{n} sensors, {lo} to {hi} °C' },
  vramTitle: { one: 'VRAM {c} °C, from {n} sensor', other: 'VRAM {c} °C: the hottest of {n} sensors, {lo} to {hi} °C. Which chip each sits in isn’t known.' },
  vramOne: 'VRAM {c} °C: one value for every chip',
  cache: 'Cache dies',
  cacheLong: 'cache dies',
  vrmLongCore: 'core VRM',
  vrmLongSoc: 'SoC VRM',
  vrmLongMemory: 'memory VRM',
  vrm: 'VRM',
  core: 'Core',
  soc: 'SoC',
  mem: 'Mem',
  connector: '12V-2x6',
  sideTop: 'Top',
  sideLeft: 'Left',
  sideRight: 'Right',
  sideBottom: 'Bottom',
  sideLongTop: 'top of the board',
  sideLongLeft: 'left of the board',
  sideLongRight: 'right of the board',
  sideLongBottom: 'bottom of the board',
  views: 'Board temperatures',
  each: 'Each sensor',
  tweak: 'GPU Tweak III',
  nowhere: 'where on the board isn’t known',
  unconfirmed: 'sensor places not yet confirmed',
  // {word}: the number of a word of Power Detector+; {raw}: its name there.
  sensorTitle: '{name}: word {word} of Power Detector+',
  sensorTitleRaw: '{name}: word {word} of Power Detector+ ({raw})',
  // A sensor chip of a board Candela knows. {name}: its place in a few words; {spot}: its designator, "SU317"; {place}: where that is.
  chipTitle: '{name} {c} °C ({spot}, {place})',
  chipGuess: 'Which of this pair’s two sensors sits here is a guess.',
  chipMine: 'Found by you.',
  spotTitle: '{name}: a sensor chip, {place}',
  about: 'About the thermal map',
  aboutDots: 'Each dot is a sensor chip with its own temperature. The colour says how warm a part is, on one scale for all of them.',
  aboutGuess: 'The board’s sensors come in pairs, and which of the two is which is mostly a guess. “Find which sensor is which” settles it.',
  aboutSome: 'You placed {n} of 8.',
  aboutAll: 'You placed all eight.',
  warmSpot: 'Warm {name} next: {place}',
  find: 'Find which sensor is which',
  front: 'Front',
  back: 'Back',
  sides: 'Side of the board',
  backNote: 'The back, as seen from behind: the second set of chips.',
  chips: { one: '{n} memory chip', other: '{n} memory chips' },
  chipsBoth: { one: '{n} memory chip on each side', other: '{n} memory chips on each side' },
  legend: 'Colour by temperature',
});

/** The message keys of the board's sides and the VRM parts. */
const SIDE = /** @type {const} */ ({ top: 'sideTop', left: 'sideLeft', right: 'sideRight', bottom: 'sideBottom' });
const SIDE_LONG = /** @type {const} */ ({ top: 'sideLongTop', left: 'sideLongLeft', right: 'sideLongRight', bottom: 'sideLongBottom' });
const VRM_LONG = /** @type {const} */ ({ core: 'vrmLongCore', soc: 'vrmLongSoc', memory: 'vrmLongMemory' });

/** Temperatures as the map writes them (no words). */
const deg = (/** @type {number} */ c) => `${Math.round(c)}°`;
const big = (/** @type {number} */ c) => `${Math.round(c)} °C`;
const said = (/** @type {string} */ name, /** @type {number} */ c) => `${name} ${Math.round(c)} °C`;

/** @param {unknown} v @returns {v is number} */
const num = (v) => typeof v === 'number' && Number.isFinite(v);

/* The drawing's coordinates, in the viewBox's units (640 × 374). The connector's
   power is written above the board; a card that doesn't report it has no use for that strip. */
const W = 640;
const H = 374;
const STRIP = 22;
/** A memory chip on a board Candela doesn't know, and the gap between chips and to the package. */
const CHIP_W = 28;
const CHIP_H = 24;
const GAP = 4;
const RING = 8;
/** A plate with a name and a value: its height, and how wide a board sensor's, one of the four sides' and the cache dies' may be (at least, at most). */
const PLATE_H = 46;
/** @type {[number, number]} */
const SENSOR_W = [106, 112];
/** @type {[number, number]} */
const SIDE_W = [66, 98];
/** @type {[number, number]} */
const CACHE_W = [118, 160];
/** The memory chips drawn when the service doesn't count them: a picture, not a count. */
const PICTURE = { top: 2, left: 2, right: 2, bottom: 2 };
/** The cache dies beside the graphics die (Navi 31 has three at each side). */
const CACHE_DIES = 3;

/**
 * Where a board sensor is written on a board Candela doesn't know, by GPU
 * Tweak III's side: left and right beside the memory columns, top above the
 * chips, bottom above the PCI Express edge; a sensor that's on no side of GPU
 * Tweak III's map goes to a corner. The middle of each box.
 * @type {Record<string, [number, number][]>}
 */
const SENSOR_SLOTS = {
  left: [[161, 174], [161, 226]],
  right: [[474, 174], [474, 226]],
  top: [[320, 61], [161, 61]],
  bottom: [[320, 298], [474, 278]],
  none: [[161, 278], [474, 122]],
};

/** The map's width (px) up to which its words are written larger (css/kit/gpu-map.css). */
const NARROW = 480;

/** A temperature's width ("71°") in the drawing's units, near enough to size a box around it. @param {string} s @param {number} size */
const textWidth = (s, size) => [...s].reduce((w, c) => w + (c === '°' ? 0.4 : 0.6), 0) * size;

let ids = 0;

/**
 * The map of `map` (a `GpuMap`, lib/gpu-live.js `gpuMapOf`): the GPU's
 * temperature and hot spot on the die; the memory chips with the memory's one
 * hottest temperature, written once beside them; the cache dies of a chiplet GPU; the voltage
 * regulators' core, SoC and memory values; the board's sensors; the 12V-2x6
 * connector with the power through it. Each part is tinted by its temperature
 * from cool to hot (lib/heat.js, a small legend says so); the values are text,
 * the colour only adds to them. A temperature from `warn` (°C, 95) is written in the
 * warning's colour, from `limit` (105) in trouble's.
 *
 * The chips are placed as `map.layout` says (the chip's reference board, or the
 * count spread around the GPU); without a layout and with a memory value, eight
 * stand for the memory. With chips on both sides, Front / Back shows the other
 * side, mirrored as seen from behind.
 *
 * On a board Candela knows (`map.boardLayout`), the die carries the GPU's own
 * readings (its temperature and hot spot, never a board sensor's), and with `savePlacing` (a function given the new placing, `w0` →
 * `SU317`, that saves it) a button opens the sensor finder: beside the board
 * where the map is wide, else under it with the board held in view (sticky);
 * while it's open the chips are buttons that choose the spot to warm, and that
 * spot pulses.
 *
 * For screen readers the board is one image whose name lists every value.
 */
export class CdGpuMap extends CdElement {
  static properties = {
    map: { attribute: false },
    label: {},
    warn: { type: Number },
    limit: { type: Number },
    side: {},
    view: {},
    savePlacing: { attribute: false },
    card: {},
    finding: { type: Boolean, reflect: true },
    focusSpot: { state: true },
    narrow: { state: true },
  };

  constructor() {
    super();
    /** @type {import('../lib/gpu-live.js').GpuMap | null} */
    this.map = null;
    this.label = t('label');
    this.warn = 95;
    this.limit = 105;
    /** Which side of the board is on show: `front` or `back`. @type {string} */
    this.side = 'front';
    /** The board temperatures: `each` sensor, or `sides` as GPU Tweak III has them. @type {string} */
    this.view = 'each';
    /** Saves the owner's placing of the board sensors; without it there's no finder. @type {((placed: Record<string, string>) => Promise<unknown>) | null} */
    this.savePlacing = null;
    /** The card's name, for the placing shared as text. */
    this.card = '';
    /** The sensor finder is open (reflected, so the page can give the map room). */
    this.finding = false;
    /** The spot the finder asks to warm, ringed on the board. @type {string | null} */
    this.focusSpot = null;
    /** The board is drawn as narrow as a phone's (css/kit/gpu-map.css writes larger there). */
    this.narrow = false;
    this.uid = `gmap${++ids}`;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'gpu-map';
  }

  /** @param {number | null | undefined} c */
  #tone(c) {
    return toneOf('', c ?? null, this.warn, this.limit) || nothing;
  }

  /** A tint in a part's shape, over it: nothing without a temperature. @param {number | null | undefined} c @param {(heat: string, deg: number) => unknown} draw */
  #tint(c, draw) {
    return num(c) ? draw(heatStyle(c), Math.round(c)) : nothing;
  }

  /** The sensor chips of a board Candela knows, each with the one word shown there; none in GPU Tweak III's view. */
  get #chips() {
    const m = this.map;
    return this.#board && this.#sensors && m ? boardList(this.#sensors, m.boardLayout ?? null, m.placed ?? {}) : [];
  }

  /** Whether the board has memory on both sides. */
  get #both() {
    return this.map?.layout?.clamshell === true;
  }

  get #back() {
    return this.#both && this.side === 'back';
  }

  /** The board's drawing where Candela knows it (front only). */
  get #board() {
    const l = this.map?.boardLayout;
    return l && !this.#back ? BOARDS[l.id] ?? null : null;
  }

  /** The board drawn: the card's own, or the picture of any. */
  get #drawn() {
    return this.#board ?? ANY_BOARD;
  }

  /** Where the drawing begins: without the strip above the board where nothing is written there. */
  get #y0() {
    return num(this.map?.connector?.watts) && !this.#back ? 0 : STRIP;
  }

  /** The board sensors to draw one by one, or null for GPU Tweak III's sides. */
  get #sensors() {
    const s = this.map?.sensors;
    if (!s?.length) return null;
    return this.view === 'sides' && this.map?.board ? null : s;
  }

  /** What a screen reader hears: every value, in the drawing's order. */
  get #words() {
    const m = this.map;
    if (!m) return this.label;
    const parts = [];
    if (this.#back) parts.push(t('back'));
    if (num(m.core)) parts.push(said(t('gpu'), m.core));
    if (num(m.hotspot)) parts.push(said(t('hotspot'), m.hotspot));
    if (num(m.cache)) parts.push(said(t('cacheLong'), m.cache));
    if (num(m.memory)) parts.push(`${said(t('vram'), m.memory)}${m.vram && m.vram.each.length > 1 ? ` (${t('vramSaid', { n: m.vram.each.length, lo: Math.round(m.vram.lo), hi: Math.round(m.vram.hi) })})` : ''}`);
    if (m.vrm) {
      for (const k of /** @type {const} */ (['core', 'soc', 'memory'])) {
        const c = m.vrm[k];
        if (num(c)) parts.push(said(t(VRM_LONG[k]), c));
      }
    }
    const each = this.#sensors;
    if (each && this.#board) {
      for (const x of this.#chips) parts.push(said(x.name, x.c));
    } else if (each && !this.#back) {
      for (const x of each) parts.push(said(x.name, x.c));
    } else if (m.board && !each) {
      for (const side of /** @type {const} */ (['top', 'left', 'right', 'bottom'])) {
        const c = m.board[side];
        if (num(c)) parts.push(said(t(SIDE_LONG[side]), c));
      }
    }
    if (m.connector && num(m.connector.watts)) parts.push(`${t('connector')} ${Math.round(m.connector.watts)} W`);
    if (m.layout) parts.push(t(this.#both ? 'chipsBoth' : 'chips', { n: m.layout.perSide }));
    return `${this.label}: ${parts.join(', ') || tileText('noValue')}`;
  }

  /**
   * Where the chips sit: [x, y, w, h] each, the back's mirrored (left is right).
   * @returns {[number, number, number, number][]}
   */
  #chipBoxes() {
    const m = this.map;
    const p = m?.layout?.front ?? (num(m?.memory) ? PICTURE : null);
    if (!p) return [];
    // The card's own board: its chips where they are.
    const own = this.#drawn.chips;
    if (own && /** @type {const} */ (['top', 'left', 'right', 'bottom']).every((k) => own[k].length === p[k])) return [...own.top, ...own.left, ...own.right, ...own.bottom];
    const back = this.#back;
    const left = back ? p.right : p.left;
    const right = back ? p.left : p.right;
    const [px, py, pw, ph] = this.#drawn.pkg;
    const [cx, cy] = [px + pw / 2, py + ph / 2];
    /** @type {[number, number, number, number][]} */
    const out = [];
    /** A row of `n` chips centred on the GPU, its top at `y`. @param {number} n @param {number} y */
    const row = (n, y) => {
      const k = n > 5 ? 5 / n : 1;
      const w = CHIP_W * k;
      const g = GAP * k;
      const x0 = cx - (n * w + (n - 1) * g) / 2;
      for (let i = 0; i < n; i++) out.push([x0 + i * (w + g), y, w, CHIP_H]);
    };
    /** A column of `n` chips, its left at `x`. @param {number} n @param {number} x */
    const col = (n, x) => {
      const k = n > 6 ? 6 / n : 1;
      const h = CHIP_H * k;
      const g = GAP * k;
      const y0 = cy - (n * h + (n - 1) * g) / 2;
      for (let i = 0; i < n; i++) out.push([x, y0 + i * (h + g), CHIP_W, h]);
    };
    row(p.top, py - RING - CHIP_H);
    col(left, px - RING - CHIP_W);
    col(right, px + pw + RING);
    row(p.bottom, py + ph + RING);
    return out;
  }

  /** The lines from the GPU's package to each memory chip beside it. @param {[number, number, number, number][]} chips */
  #links(chips) {
    const [px, py, pw, ph] = this.#drawn.pkg;
    return chips.map(([x, y, w, h]) => Array.from({ length: 5 }, (_, i) => {
      const [ax, ay] = [x + (w * (i + 1)) / 6, y + (h * (i + 1)) / 6];
      if (y + h <= py) return `M${ax} ${y + h}V${py}`;
      if (y >= py + ph) return `M${ax} ${py + ph}V${y}`;
      return x < px ? `M${x + w} ${ay}H${px}` : `M${px + pw} ${ay}H${x}`;
    }).join('')).join('');
  }

  /**
   * The GPU: its package, the substrate in its window with the die on it, the
   * whole window tinted by the core's temperature with the value written on it
   * and the hot spot's below; on the back the package's outline and the capacitors behind it.
   */
  #die() {
    const m = /** @type {import('../lib/gpu-live.js').GpuMap} */ (this.map);
    const d = this.#drawn;
    const [px, py, pw, ph] = d.pkg;
    if (this.#back) {
      return svg`<rect class="kit-gmap-pkg-back" x=${px} y=${py} width=${pw} height=${ph} rx="6"></rect>
        <path class="kit-gmap-cap" d=${Array.from({ length: 42 }, (_, i) => box(px + 18 + (i % 7) * 14.6, py + 18 + Math.floor(i / 7) * 15.6, 8, 5.4, 1)).join('')}></path>`;
    }
    const [x, y, w, h] = d.window;
    const cx = x + w / 2;
    const chiplet = num(m.cache);
    // A chiplet GPU's die is narrower, its cache dies in a column at each side.
    const [sx, sy, sw, sh] = chiplet ? [x + 17, y + 7, w - 34, h - 14] : d.die;
    const mh = (sh - (CACHE_DIES - 1) * 4) / CACHE_DIES;
    const mcd = chiplet ? Array.from({ length: CACHE_DIES * 2 }, (_, i) => {
      const [mx, my] = [i < CACHE_DIES ? sx - 13 : sx + sw + 2, sy + (i % CACHE_DIES) * (mh + 4)];
      return svg`<rect class="kit-gmap-mcd" x=${mx} y=${my} width="11" height=${mh} rx="1.5"></rect>
        ${this.#tint(m.cache, (heat, c) => svg`<rect class="kit-gmap-heat" data-heat=${c} .style=${heat} x=${mx} y=${my} width="11" height=${mh} rx="1.5"></rect>`)}`;
    }) : nothing;
    const y0 = y + h / 2;
    // The hot spot on the package's edge below the die, its name shorter where that is too narrow for it.
    const f = this.narrow ? 20 : 16;
    const hot = num(m.hotspot) ? [t('hotspot'), t('hotShort')].map((w) => `${w} ${deg(/** @type {number} */ (m.hotspot))}`) : null;
    const said = hot && (textWidth(hot[0], f) < pw - 12 ? hot[0] : hot[1]);
    return svg`<rect class="kit-gmap-pkg" x=${px} y=${py} width=${pw} height=${ph} rx="4"></rect>
      <path class="kit-gmap-corner" d=${`M${px + 4} ${py + 4}h7l-7 7z`}></path>
      <rect class="kit-gmap-die" x=${x} y=${y} width=${w} height=${h} rx="2"></rect>
      ${this.#tint(m.core, (heat, c) => svg`<rect class="kit-gmap-heat kit-gmap-die-heat" data-heat=${c} .style=${heat} x=${x} y=${y} width=${w} height=${h} rx="2"></rect>`)}
      <rect class="kit-gmap-silicon" x=${sx} y=${sy} width=${sw} height=${sh} rx="1.5"></rect>
      ${mcd}
      <text class="kit-gmap-name kit-gmap-on-die" x=${cx} y=${y0 - 20}>${t('gpu')}</text>
      <text class="kit-gmap-v kit-gmap-on-die ${chiplet || (m.core ?? 0) >= 99.5 ? 'kit-gmap-tight' : ''}" x=${cx + 3} y=${y0 + 20} data-tone=${this.#tone(m.core)}>${num(m.core) ? deg(m.core) : tileText('noValue')}</text>
      ${said ? svg`<text class="kit-gmap-small kit-gmap-on-die" x=${cx} y=${(y + h + py + ph) / 2 + f * 0.36} data-tone=${this.#tone(m.hotspot)}>${said}</text>` : nothing}`;
  }

  /**
   * A name and a value on a plate with an edge in the value's colour, its
   * middle at (cx, cy). As wide as its name needs; one too long even for the
   * widest is written smaller.
   * @param {number} cx @param {number} cy @param {[number, number]} width @param {string} name @param {number} c @param {string} text @param {string} cls
   */
  #plate(cx, cy, [least, most], name, c, text, cls) {
    const f = this.narrow ? 18 : 15;
    const long = textWidth(name, f) * 0.93 + 8;
    const w = Math.min(most, Math.max(least, long));
    const [x, y] = [cx - w / 2, cy - PLATE_H / 2];
    return svg`<rect class="kit-gmap-plate" x=${x} y=${y} width=${w} height=${PLATE_H} rx="7"></rect>
      <rect class="kit-gmap-heat kit-gmap-sbox" data-heat=${Math.round(c)} .style=${heatStyle(c)} x=${x} y=${y} width=${w} height=${PLATE_H} rx="7"></rect>
      <text class="kit-gmap-name kit-gmap-sname" .style=${long > w ? `font-size: ${((f * (w - 8)) / (long - 8)).toFixed(1)}px` : ''} x=${cx} y=${cy - 7}>${name}</text>
      <text class="kit-gmap-v ${cls}" x=${cx} y=${cy + 18} data-tone=${this.#tone(c)}>${text}</text>`;
  }

  /**
   * The board's sensors (Power Detector+) one by one on a board Candela
   * doesn't know, each at its side of GPU Tweak III's map.
   */
  #boardSensors() {
    const each = this.#sensors;
    if (!each || this.#back || this.#board) return nothing;
    /** @type {Record<string, number>} */
    const used = {};
    const rank = (/** @type {string} */ part) => (part === 'board' ? 1 : 0);
    const placed = [...each].sort((a, b) => rank(a.part) - rank(b.part) || a.word - b.word);
    return placed.map((x) => {
      const key = x.side ?? 'none';
      const slots = SENSOR_SLOTS[key];
      const i = used[key] ?? 0;
      used[key] = i + 1;
      if (i >= slots.length) return nothing;
      const [cx, cy] = slots[i];
      return svg`<g class="kit-gmap-sensor" data-word=${x.word} data-part=${x.part} data-side=${key}>
        <title>${(x.raw ? t('sensorTitleRaw', { name: x.name, word: x.word, raw: x.raw }) : t('sensorTitle', { name: x.name, word: x.word }))}${x.side ? '' : `, ${t('nowhere')}`}</title>
        ${this.#plate(cx, cy, SENSOR_W, x.name.length > 14 ? `w${x.word}` : x.name, x.c, big(x.c), 'kit-gmap-sv')}</g>`;
    });
  }

  /**
   * The board's warmth around each sensor chip, as a thermal camera would see
   * it: a soft glow in the colour of its temperature.
   */
  #glows() {
    return this.#chips.map((x) => {
      if (!x.spot) return nothing;
      const [cx, cy] = onBoard(x.spot.x, x.spot.y);
      return svg`<circle class="kit-gmap-glow" cx=${cx} cy=${cy} r="70" fill=${`url(#${this.uid}-glow-${x.word})`}></circle>`;
    });
  }

  /** What a sensor chip's tooltip says: its place and temperature, and how sure Candela is. @param {ReturnType<typeof boardList>[number]} x */
  #chipTitle(x) {
    const s = /** @type {import('../lib/gpu-live.js').BoardSpot} */ (x.spot);
    return [t('chipTitle', { name: x.name, c: Math.round(x.c), spot: s.name, place: s.place }), x.mine ? t('chipMine') : x.guess ? t('chipGuess') : ''].filter(Boolean).join(' ');
  }

  /**
   * The sensor chips of a board Candela knows, each at its place as a dot in
   * the colour of its temperature, with the number beside it. While the finder
   * is open, a chip whose sensor the owner has found has a solid ring, the
   * others a dashed one. With the GPU Tweak III view, the chips alone.
   */
  #spotSensors() {
    const d = this.#board;
    const layout = this.map?.boardLayout;
    if (!d || !layout) return nothing;
    const chips = new Map(this.#chips.map((x) => [x.spot?.name, x]));
    const f = this.narrow ? 27 : 22;
    return svg`<g class="kit-gmap-spots">${layout.spots.map((s) => {
      const [x, y] = onBoard(s.x, s.y);
      const chip = chips.get(s.name);
      const dot = svg`${this.focusSpot === s.name ? svg`<circle class="kit-gmap-pulse" cx=${x} cy=${y} r="13"></circle>` : nothing}
        <circle class="kit-gmap-ring" cx=${x} cy=${y} r="9"></circle>
        ${chip ? svg`<circle class="kit-gmap-heat-dot" data-heat=${Math.round(chip.c)} .style=${heatStyle(chip.c)} cx=${x} cy=${y} r="7"></circle>`
          : svg`<rect class="kit-gmap-su" x=${x - 3.5} y=${y - 3.5} width="7" height="7" rx="1"></rect>`}`;
      if (!chip) return svg`<g class="kit-gmap-chipspot" data-spot=${s.name} data-focus=${this.focusSpot === s.name ? '' : nothing}><title>${t('spotTitle', { name: s.name, place: s.place })}</title>${dot}</g>`;
      const side = d.tags[s.name] ?? 'right';
      const text = deg(chip.c);
      // The number on a small plate right beside its chip.
      const [pw, ph] = [textWidth(text, f) + f * 0.55, f * 1.1];
      // The ring has a radius of 9: the plate stays clear of it by more than 4 px at the size the map is shown.
      const gap = 18;
      const bx = side === 'right' ? x + gap : side === 'left' ? x - gap - pw : x - pw / 2;
      const by = side === 'above' ? y - gap - ph : side === 'below' ? y + gap : Math.min(y - ph / 2, PCB.y + PCB.h - 3 - ph);
      return svg`<g class="kit-gmap-chipspot" data-spot=${s.name} data-word=${chip.word} data-placed=${chip.mine ? `w${chip.word}` : nothing} data-guess=${chip.guess ? '' : nothing} data-focus=${this.focusSpot === s.name ? '' : nothing}>
        <title>${this.#chipTitle(chip)}</title>${dot}
        <rect class="kit-gmap-tagback" x=${bx} y=${by} width=${pw} height=${ph} rx=${ph / 2}></rect>
        <text class="kit-gmap-tag" x=${bx + pw / 2 + f * 0.06} y=${by + ph / 2 + f * 0.35} data-tone=${this.#tone(chip.c)}>${text}</text></g>`;
    })}</g>`;
  }

  /** The board's spots (Power Detector+), at the sides of the die as GPU Tweak III has them. */
  #spots() {
    const b = this.map?.board;
    if (!b || this.#back || this.#sensors) return nothing;
    const at = this.#drawn.sides;
    return /** @type {const} */ (['top', 'left', 'right', 'bottom']).map((side) => {
      const c = b[side];
      if (!num(c)) return nothing;
      const [x, y] = at[side];
      return svg`<g class="kit-gmap-spot" data-side=${side}><title>${t(SIDE_LONG[side])}</title>
        ${this.#plate(x, y, SIDE_W, t(SIDE[side]), c, deg(c), 'kit-gmap-spot-v')}</g>`;
    });
  }

  /**
   * The memory's temperature, on a plate above the chips over the GPU; beside
   * them where a board temperature is written there.
   */
  #memoryValue() {
    const c = this.map?.memory;
    if (!num(c) || !this.#chipBoxes().length) return nothing;
    const each = this.#board ? null : this.#sensors;
    const taken = !this.#back && (each ? each.some((x) => x.side === 'top') : !this.#sensors && num(this.map?.board?.top));
    const [cx, cy] = this.#drawn.vram[taken ? 1 : 0];
    const f = this.narrow ? 27 : 22;
    // Capitals are wider than figures.
    const [name, value] = [textWidth(t('vram'), f * 0.75) * 1.22, textWidth(deg(c), f)];
    const [w, h] = [name + value + f * 0.95, f * 1.15];
    const [x, y] = [cx - w / 2, cy - h / 2];
    return svg`<g class="kit-gmap-mem-value"><title>${this.#memoryTitle()}</title>
      <rect class="kit-gmap-plate" x=${x} y=${y} width=${w} height=${h} rx="7"></rect>
      <rect class="kit-gmap-heat kit-gmap-sbox" data-heat=${Math.round(c)} .style=${heatStyle(c)} x=${x} y=${y} width=${w} height=${h} rx="7"></rect>
      <text class="kit-gmap-name" x=${x + f * 0.4 + name / 2} y=${cy + f * 0.35}>${t('vram')}</text>
      <text class="kit-gmap-v" x=${x + w - f * 0.3 - value / 2} y=${cy + f * 0.35} data-tone=${this.#tone(c)}>${deg(c)}</text></g>`;
  }

  /** What the memory's tooltip says: one value for all, or the hottest of its sensors. */
  #memoryTitle() {
    const m = this.map;
    if (!num(m?.memory)) return '';
    const v = m.vram;
    return v ? t('vramTitle', { n: v.each.length, c: Math.round(m.memory), lo: Math.round(v.lo), hi: Math.round(v.hi) }) : t('vramOne', { c: Math.round(m.memory) });
  }

  /** The voltage regulators' values, at the bottom right. */
  #vrm() {
    const v = this.map?.vrm;
    if (!v || this.#back) return nothing;
    const lines = /** @type {const} */ ([['core', t('core')], ['soc', t('soc')], ['memory', t('mem')]]).filter(([k]) => num(v[k]));
    if (!lines.length) return nothing;
    const step = 25;
    const wide = Math.max(...lines.map(([k, name]) => textWidth(`${name} ${deg(/** @type {number} */ (v[k]))}`, this.narrow ? 23 : 22)));
    const [w, h] = [wide + 14, 28 + lines.length * step];
    const [x, y] = [PCB.x + PCB.w - 6 - w, PCB.y + 285 - 4 - h];
    return svg`<g class="kit-gmap-vrm">
      <rect class="kit-gmap-plate" x=${x} y=${y} width=${w} height=${h} rx="7"></rect>
      <text class="kit-gmap-name kit-gmap-sname" x=${x + w / 2} y=${y + 20}>${t('vrm')}</text>
      ${lines.map(([k, name], i) => {
        const c = /** @type {number} */ (v[k]);
        return svg`<text class="kit-gmap-line" x=${x + w / 2} y=${y + 43 + i * step} data-tone=${this.#tone(c)}>${name} ${deg(c)}</text>`;
      })}
    </g>`;
  }

  /** The cache dies' value, at the bottom left. */
  #cache() {
    const c = this.map?.cache;
    if (!num(c) || this.#back) return nothing;
    return svg`<g class="kit-gmap-cache">${this.#plate(161, 290, CACHE_W, t('cache'), c, big(c), 'kit-gmap-sv')}</g>`;
  }

  /** The 12V-2x6 connector at the top right, the power through it above it, where the cable comes in. */
  #connector() {
    const k = this.map?.connector;
    if (!k || !num(k.watts) || this.#back) return nothing;
    const [x0, y0] = this.#drawn.plug;
    return svg`<g class="kit-gmap-conn" data-level=${k.level || nothing}><title>${t('connector')}</title>
      <rect class="kit-gmap-plug" x=${x0} y=${y0} width="50" height="25" rx="2"></rect>
      <path class="kit-gmap-pin" d=${Array.from({ length: 12 }, (_, i) => box(x0 + 4 + (i % 6) * 7.3, y0 + 4.5 + Math.floor(i / 6) * 9, 5, 6, 1)).join('')}></path>
      <text class="kit-gmap-line kit-gmap-watts" x=${x0 + 25} y="26">${Math.round(k.watts)} W</text>
    </g>`;
  }

  /** The legend of the colours: the scale as a bar, its ends and middle in °C. */
  #legend() {
    const lo = HEAT_AT[0];
    const hi = HEAT_AT[HEAT_AT.length - 1];
    const id = `${this.uid}-scale`;
    const stops = Array.from({ length: 13 }, (_, i) => i / 12);
    return html`<div class="kit-gmap-legend" aria-hidden="true" title=${t('legend')}>
      <svg viewBox="0 0 120 8" preserveAspectRatio="none"><defs><linearGradient id=${id}>${stops.map((s) => svg`<stop class="kit-gmap-stop" offset=${s} .style=${`--heat: ${heatColour(lo + s * (hi - lo))}`}></stop>`)}</linearGradient></defs>
        <rect width="120" height="8" rx="2" fill=${`url(#${id})`}></rect></svg>
      <span>${lo}°</span><span>${(lo + hi) / 2}°</span><span>${hi}°</span>
    </div>`;
  }

  /** What the caption says of the board's sensors: assumed, partly or all placed by the owner. */
  #sensorNote() {
    const m = this.map;
    if (!m || !this.#sensors || this.#back) return '';
    if (!this.#board) return m.namesConfirmed === false ? t('unconfirmed') : '';
    return '';
  }

  /** What the map's "?" says: what a dot and its colour are, and on a board Candela knows, how sure the places are. */
  #about() {
    const placed = this.#board && this.#sensors ? this.map?.placed ?? {} : null;
    const n = placed ? Object.keys(placed).length : 0;
    return [t('aboutDots'), ...(placed ? [n >= 8 ? t('aboutAll') : [t('aboutGuess'), n ? t('aboutSome', { n }) : ''].filter(Boolean).join(' ')] : [])];
  }

  /** Opens or closes the sensor finder. @param {boolean} on */
  async #find(on) {
    if (on) await import('./sensor-finder.js');
    this.finding = on;
    if (!on) this.focusSpot = null;
  }

  /**
   * While the finder is open, each sensor chip on the board is a button that
   * makes it the spot to warm.
   */
  #spotButtons() {
    const layout = this.map?.boardLayout;
    if (!this.finding || !layout || !this.#board) return nothing;
    return html`<div class="kit-gmap-picks">${layout.spots.map((s) => {
      const [x, y] = onBoard(s.x, s.y);
      return html`<button type="button" class="kit-gmap-pick" data-spot=${s.name} aria-pressed=${this.focusSpot === s.name ? 'true' : 'false'}
        aria-label=${t('warmSpot', { name: s.name, place: s.place })} title=${t('warmSpot', { name: s.name, place: s.place })}
        .style=${`left: ${(x / W) * 100}%; top: ${((y - this.#y0) / (H - this.#y0)) * 100}%`}
        @click=${() => /** @type {any} */ (this.querySelector('cd-sensor-finder'))?.choose(s.name)}></button>`;
    })}</div>`;
  }

  /** @param {Map<string, unknown>} changed */
  updated(changed) {
    super.updated(changed);
    // The board's words are sized for the board's own width (it narrows beside the finder).
    const stage = this.querySelector('.kit-gmap-stage');
    if (stage && stage !== this.#watched) {
      this.#watch?.disconnect();
      this.#watched = stage;
      this.#watch = new ResizeObserver(([e]) => { this.narrow = e.contentRect.width > 0 && e.contentRect.width <= NARROW; });
      this.#watch.observe(stage);
    }
  }

  /** @type {ResizeObserver | null} */
  #watch = null;
  /** @type {Element | null} */
  #watched = null;

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#watch?.disconnect();
    this.#watch = null;
    this.#watched = null;
  }

  render() {
    const m = this.map;
    if (!m) return nothing;
    const back = this.#back;
    const board = this.#board;
    const clip = `${this.uid}-edge`;
    const art = back ? BACK_ART : this.#drawn.art;
    const chips = this.#chipBoxes();
    const [px, py, pw, ph] = this.#drawn.pkg;
    const switcher = this.#both ? html`<cd-segmented small hide-label label=${t('sides')} .value=${back ? 'back' : 'front'}
      .options=${[{ value: 'front', label: t('front') }, { value: 'back', label: t('back') }]}
      @change=${(/** @type {Event} */ e) => { this.side = /** @type {any} */ (e.currentTarget).value; }}></cd-segmented>` : nothing;
    // Each sensor, or GPU Tweak III's four sides made from them.
    const views = m.sensors?.length && m.board && !back ? html`<cd-segmented small hide-label class="kit-gmap-views" label=${t('views')} .value=${this.view === 'sides' ? 'sides' : 'each'}
      .options=${[{ value: 'each', label: t('each') }, { value: 'sides', label: t('tweak') }]}
      @change=${(/** @type {Event} */ e) => { this.view = /** @type {any} */ (e.currentTarget).value; }}></cd-segmented>` : nothing;
    const canFind = !!board && !!m.sensors?.length && typeof this.savePlacing === 'function';
    const finding = this.finding && canFind;
    const finder = canFind ? html`<cd-button small ghost icon="target" label=${t('find')} data-role="find-sensors" ?pressed=${this.finding}
      @click=${() => this.#find(!this.finding)}></cd-button>` : nothing;
    const heated = num(m.core) || num(m.hotspot) || num(m.memory) || !!this.#sensors;
    const names = this.#sensorNote();
    const facts = back ? t('backNote') : [board ? m.boardLayout?.name : this.label, memText(m.layout ?? null)].filter(Boolean).join(' · ');
    return html`<figure class="kit-gmap" data-board=${board ? m.boardLayout?.id : nothing} data-finding=${finding ? '' : nothing}>
      <div class="kit-gmap-head">${heated ? html`<cd-help class="kit-gmap-about" label=${t('about')} .text=${this.#about()}></cd-help>` : nothing}${views}${switcher}</div>
      <div class="kit-gmap-stage">
      <svg class="kit-gmap-board" viewBox="0 ${this.#y0} ${W} ${H - this.#y0}" role="img" aria-label=${this.#words}
        data-side=${back ? 'back' : 'front'} data-view=${this.#sensors ? 'each' : 'sides'} data-memory=${num(m.memory) ? 'yes' : nothing} data-chips=${chips.length}>
        <defs>
          <clipPath id=${clip}><path d=${art.edge} clip-rule="evenodd"></path></clipPath>
          ${num(m.core) && !back ? svg`<radialGradient id=${`${this.uid}-glow-gpu`} .style=${heatStyle(m.core)}>
            <stop offset="0.3" class="kit-gmap-glow-in"></stop><stop offset="0.6" class="kit-gmap-glow-mid"></stop><stop offset="1" class="kit-gmap-glow-out"></stop></radialGradient>` : nothing}
          ${this.#chips.map((x) => svg`<radialGradient id=${`${this.uid}-glow-${x.word}`} .style=${heatStyle(x.c)}>
            <stop offset="0" class="kit-gmap-glow-in"></stop><stop offset="0.45" class="kit-gmap-glow-mid"></stop><stop offset="1" class="kit-gmap-glow-out"></stop></radialGradient>`)}
        </defs>
        <g transform=${back ? `translate(${W} 0) scale(-1 1)` : nothing}>${drawBoard(art)}</g>
        <g class="kit-gmap-glows" clip-path=${`url(#${clip})`}>
          ${num(m.core) && !back ? svg`<circle class="kit-gmap-glow" cx=${px + pw / 2} cy=${py + ph / 2} r="145" fill=${`url(#${this.uid}-glow-gpu)`}></circle>` : nothing}
          ${board ? this.#glows() : nothing}
        </g>
        <path class="kit-gboard-traces kit-gmap-links" d=${this.#links(chips)}></path>
        ${this.#die()}
        <g class="kit-gmap-chips" data-tone=${this.#tone(m.memory)}>${num(m.memory) ? svg`<title>${this.#memoryTitle()}</title>` : nothing}
          ${chips.map(([x, y, w, h]) => svg`<rect class="kit-gmap-chip" x=${x} y=${y} width=${w} height=${h} rx="2"></rect>
            ${this.#tint(m.memory, (heat, c) => svg`<rect class="kit-gmap-heat" data-heat=${c} .style=${heat} x=${x} y=${y} width=${w} height=${h} rx="2"></rect>`)}`)}
          <path class="kit-gmap-marks" d=${chips.map(([x, y, w, h]) => disc(x + 5, y + 5, 1.4) + box(x + w * 0.3, y + h * 0.42, w * 0.5, 1.6) + box(x + w * 0.3, y + h * 0.6, w * 0.32, 1.6)).join('')}></path>
        </g>
        ${this.#memoryValue()}
        ${this.#connector()}
        ${this.#spotSensors()}
        ${this.#spots()}
        ${this.#boardSensors()}
        ${this.#cache()}
        ${this.#vrm()}
      </svg>
      ${finding ? this.#spotButtons() : nothing}
      </div>
      ${finding ? html`<cd-sensor-finder .map=${m} .save=${this.savePlacing} card=${this.card}
        @spot=${(/** @type {CustomEvent} */ e) => { this.focusSpot = e.detail; }}
        @close=${() => this.#find(false)}></cd-sensor-finder>` : nothing}
      <figcaption>
        <span class="kit-gmap-facts" title=${board ? this.label : nothing}>${facts}</span>
        ${names ? html`<span class="kit-gmap-names">${names}</span>` : nothing}
        ${heated ? this.#legend() : nothing}
        ${finder}
      </figcaption>
    </figure>`;
  }
}
customElements.define('cd-gpu-map', CdGpuMap);
