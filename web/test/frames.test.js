import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Pace, parseCanvasFrame, roundView } from '../js/lib/frames.js';

/** A canvas picture as the service sends it. */
function message(cols, rows, view, fill = 7) {
  const bytes = new Uint8Array(21 + cols * rows * 3).fill(fill);
  const dv = new DataView(bytes.buffer);
  bytes[0] = 2;
  dv.setUint16(1, cols, true);
  dv.setUint16(3, rows, true);
  view.forEach((v, i) => dv.setFloat32(5 + 4 * i, v, true));
  return bytes;
}

test('a picture of the effect over the canvas is read with its size and place', () => {
  const p = parseCanvasFrame(message(3, 2, [0.25, 0, 0.75, 0.5]));
  assert.ok(p);
  assert.equal(p.cols, 3);
  assert.equal(p.rows, 2);
  assert.deepEqual(p.view, [0.25, 0, 0.75, 0.5]);
  assert.equal(p.rgb.length, 18);
  assert.equal(p.rgb[0], 7);
});

test('LED frames, short messages and empty views are not canvas pictures', () => {
  const frame = message(3, 2, [0, 0, 1, 1]);
  frame[0] = 1;
  assert.equal(parseCanvasFrame(frame), null);
  assert.equal(parseCanvasFrame(message(3, 2, [0, 0, 1, 1]).subarray(0, 30)), null);
  assert.equal(parseCanvasFrame(message(3, 2, [0.5, 0, 0.5, 1])), null);
  assert.equal(parseCanvasFrame(message(0, 2, [0, 0, 1, 1])), null);
});

test('the view asked for is kept to the canvas and rounded', () => {
  assert.deepEqual(roundView([-0.2, 0.12345, 0.98765, 1.4]), [0, 0.123, 0.988, 1]);
});

/**
 * Live frames that come at `times`, drawn as a page draws them: with the next
 * frame of a 60 Hz screen, or once the pace says so. Gives when each was drawn,
 * and how many of the screen's frames that took.
 */
function drawAll(times, ms) {
  const next = (t) => Math.ceil(t / (1000 / 60)) * (1000 / 60);
  const pace = new Pace();
  const drawn = [];
  let frames = 0;
  for (const [i, came] of times.entries()) {
    let at = next(came);
    for (;;) {
      frames++;
      const wait = pace.wait(at, ms);
      if (!wait) { pace.drew(at, ms); drawn.push(at); break; }
      at = next(at + wait);
      // A newer frame came meanwhile: it is the one drawn.
      if (times[i + 1] <= at) break;
    }
  }
  return { drawn, frames };
}

test('frames 30 times a second are each drawn, in one frame of the screen each', () => {
  // Evenly but for a few ms, and with one late in the middle.
  const times = Array.from({ length: 300 }, (_, i) => 1000 + i * 33.4 + (i % 3) * 4 + (i === 100 ? 12 : 0));
  const { drawn, frames } = drawAll(times, 30);
  assert.equal(drawn.length, 300);
  assert.ok(frames <= 303, `${frames} frames for 300 drawings`);
  const late = Math.max(...drawn.map((t, i) => t - times[i]));
  assert.ok(late < 35, `drawn up to ${late} ms late`);
});

test('more of them are held to the pace', () => {
  const { drawn } = drawAll(Array.from({ length: 600 }, (_, i) => 1000 + i * 10), 30);
  const s = 6;
  assert.ok(drawn.length / s <= 34.5, `${drawn.length / s} a second`);
  assert.ok(drawn.length / s > 25, `${drawn.length / s} a second`);
});

test('after a rest the next frame is drawn at once, and a drawing out of turn doesn’t hold up later ones', () => {
  const pace = new Pace();
  for (let i = 0; i < 100; i++) pace.drew(1000 + i, 30);
  assert.ok(pace.wait(1100, 30) <= 30);
  assert.equal(pace.wait(5000, 30), 0);
});

test('a slow pace is kept too, for people who asked for less motion', () => {
  const { drawn } = drawAll(Array.from({ length: 300 }, (_, i) => 1000 + i * 33.4), 2000);
  assert.ok(drawn.length <= 6, String(drawn.length));
});
