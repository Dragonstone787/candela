// @ts-check
// Live frames (no DOM): a 5-byte header (type 1, then the layout generation), then
// red, green and blue for every LED of the layout. Pictures of the effect over the
// canvas (type 2, only while asked for) are described at `parseCanvasFrame`.

/**
 * Whether LEDs `start` to `start + count - 1` have the same colours in frames `a`
 * and `b`. A static effect sends the same colours in every frame, and a preview
 * that shows nothing new needn't be drawn again.
 * @param {Uint8Array | null | undefined} a
 * @param {Uint8Array | null | undefined} b
 * @param {number} [start]
 * @param {number} [count]
 */
export function sameLeds(a, b, start = 0, count = Infinity) {
  if (a === b) return true;
  if (!a || !b) return false;
  const from = 5 + 3 * Math.max(0, start);
  const to = 5 + 3 * (Math.max(0, start) + count);
  const endA = Math.min(a.length, to), endB = Math.min(b.length, to);
  if (endA !== endB) return false;
  for (let i = from; i < endA; i++) if (a[i] !== b[i]) return false;
  return true;
}

/**
 * A picture of the linked lighting over (part of) the canvas: byte 0 is 2, then
 * the columns and rows (u16, little-endian), the part of the canvas it covers
 * (left, top, right, bottom as f32, 0..1), then red, green and blue for every
 * cell, row by row from the top left. Null for anything else or a short message.
 * @param {Uint8Array} bytes
 * @returns {{ cols: number, rows: number, view: number[], rgb: Uint8Array } | null}
 */
export function parseCanvasFrame(bytes) {
  if (!bytes || bytes.length < 21 || bytes[0] !== 2) return null;
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const cols = dv.getUint16(1, true), rows = dv.getUint16(3, true);
  if (!cols || !rows || bytes.length < 21 + cols * rows * 3) return null;
  const view = [0, 1, 2, 3].map((i) => dv.getFloat32(5 + 4 * i, true));
  if (!view.every(Number.isFinite) || view[2] <= view[0] || view[3] <= view[1]) return null;
  return { cols, rows, view, rgb: bytes.subarray(21, 21 + cols * rows * 3) };
}

/** Rounded to thousandths: a view to ask for, steady while the camera barely moves. */
export function roundView(view) {
  return view.map((v) => Math.round(Math.min(1, Math.max(0, v)) * 1000) / 1000);
}

/** The most a drawing may come early, in ms: under one frame of a 60 Hz screen. */
const EARLY = 15;

/**
 * Keeps a drawing of live frames `ms` apart: on average, not between any two. The
 * frames come 30 times a second, never quite evenly, and each is drawn with the
 * screen's next frame, 17 ms later at most. Held to `ms` since the drawing before,
 * a frame that came a little early would wait, be drawn late, and make the next
 * one early too: every frame late, and with a frame of the screen of its own.
 */
export class Pace {
  /** When the next drawing is due. */
  #due = 0;

  /** How long to wait before drawing at time `t` (ms); 0: draw now, and say so (`drew`). @param {number} t @param {number} ms */
  wait(t, ms) {
    return Math.max(0, this.#due - t - Math.min(EARLY, ms / 2));
  }

  /** It was drawn at `t`, due or not (it may have been resized). @param {number} t @param {number} ms */
  drew(t, ms) {
    this.#due = Math.min(Math.max(this.#due, t) + ms, t + ms + EARLY);
  }
}
