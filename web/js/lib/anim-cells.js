// @ts-check
// The devices an animation is shown on in the editor: the user's own, as Candela
// draws them (their drawing's lights, the keys their keyboard names, where each
// light is on the canvas), or a plain keyboard, mouse and fan when there are none.
// Each is a "piece": its size in millimetres, its body, its lights and the cells
// js/lib/animation.js draws. No DOM.

import { lightSeed } from './animation.js';
import { isObj, num } from './util.js';
import { capLabel, placeOf } from './key-places.js';
import { boardOf } from './board.js';

/**
 * A light of a piece, in millimetres from its top left.
 * @typedef {{ x: number, y: number, w: number, h: number, shape: 'dot' | 'rect' | 'key', key: string | null, label?: string }} Light
 * A device drawn in the preview.
 * `body` is every body path of its drawing (a frame for each fan of a fan set), `details`
 * its throats and hubs: the Lighting page's drawing at its middle level of detail.
 * @typedef {{ id: string, kind: string, name: string, keys: boolean, w: number, h: number, body: string | null, details?: string | null,
 *   round?: boolean, lights: Light[], cells: import('./animation.js').Light[] }} Piece
 */

/** The order devices show in: what is in front of the user first. */
const ORDER = ['keyboard', 'mouse', 'mousepad', 'headset', 'fan', 'cooler', 'led_strip', 'memory', 'gpu', 'motherboard'];
const rank = (/** @type {string} */ kind) => { const i = ORDER.indexOf(kind); return i < 0 ? ORDER.length : i; };

/** At most this many devices show. */
export const MAX_PIECES = 8;

/**
 * The user's devices as pieces.
 * @param {{ devices: any[], layout: any, drawings: Map<string, any> }} o
 *   `devices`: `GET /api/devices`; `layout`: `GET /api/layout`; `drawings`: each
 *   device's drawing (lib/drawing.js, normalizeDrawing) by id.
 * @returns {Piece[]}
 */
export function piecesOf({ devices, layout, drawings }) {
  const placed = Array.isArray(layout?.devices) ? layout.devices.filter(isObj) : [];
  const leds = Array.isArray(layout?.leds) ? layout.leds : [];
  /** @type {Piece[]} */
  const out = [];
  for (const d of placed) {
    const count = num(d.led_count, 0);
    if (count <= 0) continue;
    const dev = (devices || []).find((x) => x?.id === d.id);
    if (dev && dev.enabled === false) continue;
    const kind = String(d.kind || dev?.info?.kind || 'other');
    const names = (Array.isArray(dev?.zones) ? dev.zones : []).flatMap((z) => Array.from({ length: num(z?.led_count, 0) }, (_, i) => (Array.isArray(z?.led_names) ? z.led_names[i] : undefined)));
    const dr = drawings.get(d.id);
    const [W, H] = Array.isArray(dr?.size_mm) ? dr.size_mm : [100, 100];
    /** @type {Light[]} */
    const lights = [];
    const cells = [];
    for (let i = 0; i < count; i++) {
      const l = dr?.leds?.[i];
      const at = leds[num(d.led_start, 0) + i] ?? [0.5, 0.5];
      const own = [num(at[4], NaN), num(at[5], NaN)];
      const x = l ? num(l.x) / W : Number.isFinite(own[0]) ? own[0] : (i + 0.5) / count;
      const y = l ? num(l.y) / H : Number.isFinite(own[1]) ? own[1] : 0.5;
      const keyName = typeof names[i] === 'string' ? names[i] : '';
      const key = kind === 'keyboard' && keyName ? placeOf(keyName) : null;
      lights.push({ x: l ? num(l.x) : x * W, y: l ? num(l.y) : y * H, w: l ? num(l.w) : 0, h: l ? num(l.h) : 0, shape: l?.shape === 'key' ? 'key' : l?.shape === 'rect' ? 'rect' : 'dot', key, label: kind === 'keyboard' ? (key ? capLabel(key) : keyName) : undefined });
      cells.push({ x, y, cx: num(at[0], x), cy: num(at[1], y), seed: lightSeed(String(d.id), i), device: d.id, kind, led: i, key, few: kind !== 'keyboard' });
    }
    const paths = Array.isArray(dr?.paths) ? dr.paths.filter(isObj) : [];
    const joined = (/** @type {(p: any) => boolean} */ which) => paths.filter(which).map((p) => String(p.d ?? '')).join(' ') || null;
    const body = joined((p) => p.role === 'body');
    const details = joined((p) => p.role === 'detail' && num(p.lod, 1) <= 2);
    out.push({ id: d.id, kind, name: String(d.name || dev?.name || d.id), keys: lights.some((l) => l.key), w: W, h: H, body, details, lights, cells });
  }
  return out.sort((a, b) => rank(a.kind) - rank(b.kind)).slice(0, MAX_PIECES);
}

/** A ring of `n` lights round the middle of a square of `size` mm. @param {number} n @param {number} size */
function ring(n, size) {
  return Array.from({ length: n }, (_, i) => {
    const a = (i / n) * Math.PI * 2 - Math.PI / 2;
    return { x: size / 2 + Math.cos(a) * size * 0.36, y: size / 2 + Math.sin(a) * size * 0.36 };
  });
}

/** A plain keyboard, mouse and fan, for a PC without devices (and the website's demo before it loads). @returns {Piece[]} */
export function plainPieces() {
  const board = boardOf({ size: '100', iso: false }, {});
  const U = 19;
  /** @type {Light[]} */
  const keys = board.keys.map((k) => ({ x: (k.x + k.w / 2) * U + 8, y: (k.y + k.h / 2) * U + 8, w: k.w * U - 3, h: k.h * U - 3, shape: /** @type {const} */ ('key'), key: k.code || null, label: k.label }));
  const kw = board.w * U + 16, kh = board.h * U + 16;
  const fanSize = 120;
  const fan = ring(12, fanSize).map((p) => ({ ...p, w: 0, h: 0, shape: /** @type {const} */ ('dot'), key: null }));
  /** @type {Light[]} */
  const mouse = [{ x: 32, y: 34, w: 8, h: 18, shape: 'rect', key: null }, { x: 32, y: 88, w: 0, h: 0, shape: 'dot', key: null }];
  /** @param {string} id @param {string} kind @param {number} w @param {number} h @param {Light[]} lights @param {string | null} body */
  const piece = (id, kind, w, h, lights, body, round = false) => ({
    id, kind, name: id, keys: kind === 'keyboard', w, h, body, round, lights,
    cells: lights.map((l, i) => ({ x: l.x / w, y: l.y / h, cx: l.x / w, cy: l.y / h, seed: lightSeed(id, i), device: id, kind, led: i, key: l.key, few: kind !== 'keyboard' })),
  });
  return [
    piece('plain:keyboard', 'keyboard', kw, kh, keys, `M6 0H${kw - 6}A6 6 0 0 1 ${kw} 6V${kh - 6}A6 6 0 0 1 ${kw - 6} ${kh}H6A6 6 0 0 1 0 ${kh - 6}V6A6 6 0 0 1 6 0Z`),
    piece('plain:mouse', 'mouse', 64, 120, mouse, 'M32 2C52 2 62 16 62 40V82C62 106 50 118 32 118S2 106 2 82V40C2 16 12 2 32 2Z'),
    piece('plain:fan', 'fan', fanSize, fanSize, fan, `M8 0H${fanSize - 8}A8 8 0 0 1 ${fanSize} 8V${fanSize - 8}A8 8 0 0 1 ${fanSize - 8} ${fanSize}H8A8 8 0 0 1 0 ${fanSize - 8}V8A8 8 0 0 1 8 0Z`, true),
  ];
}

/** A small keyboard for tiles: its keys only, from the plain keyboard. @returns {Piece} */
export function tilePiece() {
  return plainPieces()[0];
}

/** Every cell of some pieces, in order, and where each piece's cells start. @param {Piece[]} pieces */
export function cellsOf(pieces) {
  const starts = [];
  const cells = [];
  for (const p of pieces) { starts.push(cells.length); cells.push(...p.cells); }
  return { cells, starts };
}

/**
 * How many millimetres a piece takes in the preview: a long strip or a big board is
 * drawn smaller so that it doesn't push everything else away.
 * @param {Piece} p @returns {number}  The factor its millimetres are drawn with, 1 or less.
 */
export function shrinkOf(p) {
  return Math.min(1, 460 / Math.max(1, p.w), 170 / Math.max(1, p.h));
}
