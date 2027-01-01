// Shape tracks drawn in the browser (js/lib/shape-draw.js through js/lib/animation.js)
// against the service's own drawing, as crates/candela-core/src/animation/shape/tests.rs
// writes it: on a full-size keyboard, a 60 % one with a high Enter, a strip, a fan's ring
// and a mouse, at eight times. The very same lights go on, none more and none fewer.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { drawAnimation, placeLights, settlesAtOnce, shortestRunMs } from '../js/lib/animation.js';
import { easeAt, poseAt, readShape, shapeFlashes, stageMeasures, stageOf, turnOf } from '../js/lib/shape-draw.js';
import { FORMS, distanceAt, distanceOf } from '../js/lib/shape-forms.js';

/** @type {{ lights: any[], cases: { name: string, animation: any, held: boolean, ms: number[], lit: number[][][] }[] }} */
const fixture = JSON.parse(readFileSync(new URL('./fixtures/shape.json', import.meta.url), 'utf8'));

test('every shape lights the lights the service lights, in its colours', () => {
  assert.ok(fixture.cases.length >= 20);
  let worst = 0, lit = 0;
  for (const c of fixture.cases) {
    c.ms.forEach((ms, k) => {
      const drawn = drawAnimation(c.animation, fixture.lights, ms, { held: c.held });
      const want = new Map(c.lit[k].map((v) => [v[0], v.slice(1)]));
      drawn.forEach((got, i) => {
        const w = want.get(i);
        assert.equal(got[3] > 0, !!w, `${c.name} at ${ms} ms, light ${i} (${fixture.lights[i].key ?? fixture.lights[i].device}): ${JSON.stringify(got)} against ${JSON.stringify(w)}`);
        if (!w) return;
        lit++;
        const apart = Math.max(Math.abs(got[0] - w[0]), Math.abs(got[1] - w[1]), Math.abs(got[2] - w[2]), Math.abs(got[3] - w[3]) * 255);
        worst = Math.max(worst, apart);
        assert.ok(apart <= 2, `${c.name} at ${ms} ms, light ${i}: ${JSON.stringify(got)} against ${JSON.stringify(w)}`);
      });
    });
  }
  assert.ok(lit > 1000, `${lit}`);
  assert.ok(worst <= 2, `${worst}`);
});

test('a key measures as far as two letters lie apart', () => {
  const cells = placeLights(fixture.lights, 'device', [{ devices: ['kb'] }]);
  const stage = stageOf(fixture.lights, cells, 'device');
  const k = stageMeasures(stage)[0];
  const cell = (/** @type {string} */ key) => cells.find(([i]) => fixture.lights[i].key === key)?.[1];
  assert.ok(Math.abs(k[0] - (cell('KeyW').x - cell('KeyQ').x)) < 1e-6, String(k));
  assert.ok(Math.abs(k[1] - (cell('KeyA').y - cell('KeyQ').y)) < 1e-6, String(k));
});

test('a turn is whole at quarter turns and close to the sine between', () => {
  assert.deepEqual(turnOf(90), [1, -0]);
  assert.deepEqual(turnOf(-90), [-1, 0]);
  for (let d = -720; d <= 720; d += 7.3) {
    const [s, c] = turnOf(d), r = d * Math.PI / 180;
    assert.ok(Math.abs(s - Math.sin(r)) < 1e-13 && Math.abs(c - Math.cos(r)) < 1e-13, String(d));
  }
});

test('eases hold, bounce and follow their curve', () => {
  assert.equal(easeAt({ kind: 'hold' }, 0.99), 0);
  assert.equal(easeAt({ kind: 'hold' }, 1), 1);
  assert.ok(Math.abs(easeAt({ kind: 'bounce' }, 0.5) - 0.765625) < 1e-9);
  assert.ok(Math.abs(easeAt({ kind: 'curve', c: [0, 0, 1, 1] }, 0.3) - 0.3) < 1e-9);
});

test('every form fills its box and reaches no further', () => {
  for (const form of FORMS.filter((x) => x !== 'keys' && x !== 'drawing')) {
    const d = distanceOf(form, undefined, undefined);
    assert.ok(distanceAt(d, 0, 0, 2, 1) < 0, form);
    assert.ok(distanceAt(d, 2.01, 0, 2, 1) > 0 && distanceAt(d, 0, 1.01, 2, 1) > 0, form);
  }
  const keys = distanceOf('keys', ['KeyQ', 'KeyW'], undefined);
  assert.ok(distanceAt(keys, 0.99, 0.49, 1, 0.5) < 0 && distanceAt(keys, 1.01, 0, 1, 0.5) > 0);
  assert.equal(distanceOf('drawing', undefined, ['...']).kind, 'nothing');
});

test('a shape that flashes is held back, one that stands still settles', () => {
  const blink = fixture.cases.find((c) => c.name === 'flashing, held back');
  const track = blink.animation.tracks[0];
  const fig = readShape(track.shape);
  assert.equal(shapeFlashes(fig, [[255, 255, 255]], 0.5, 0), 3);
  assert.equal(shortestRunMs(track, blink.animation.duration_ms), 3 * 334);
  assert.ok(settlesAtOnce({ motion: 'shape', shape: { keyframes: [track.shape.keyframes[0]] } }));
  assert.ok(!settlesAtOnce(track));
  // The round has no jump where it goes on into the first keyframe.
  const round = fixture.cases.find((c) => c.name === 'a point, round').animation.tracks[0];
  const rf = readShape(round.shape);
  const at = (/** @type {number} */ r) => poseAt(rf, r, [[255, 0, 0]]);
  assert.ok(Math.abs(at(0.9999999).from[0] + (at(0.9999999).to[0] - at(0.9999999).from[0]) * at(0.9999999).m - at(0).from[0]) < 1e-5);
});

test('eight shapes on a thousand lights draw without a hitch', () => {
  const lights = Array.from({ length: 5 }, (_, d) => fixture.lights.filter((l) => l.device === 'kb').map((l) => ({ ...l, device: `kb${d}` }))).flat();
  while (lights.length < 1000) lights.push({ x: lights.length % 60, y: 0, few: true, device: `s${lights.length % 2}`, kind: 'led_strip', led: lights.length, seed: lights.length });
  const track = fixture.cases.find((c) => c.name === 'many keyframes').animation.tracks[0];
  const trail = { ...track, shape: { ...track.shape, trail_ms: 800 } };
  const animation = { duration_ms: 3000, tracks: [track, track, track, track, trail, trail, trail, trail] };
  drawAnimation(animation, lights, 0, { held: true });
  // About 5 ms a picture on a PC. GitHub's shared computers take two to four times as long,
  // and longer for a moment when others use them too: the quickest of a few rounds counts.
  const frames = 20;
  let each = Infinity;
  for (let round = 0; round < 6 && each >= 16; round++) {
    const started = performance.now();
    for (let i = 0; i < frames; i++) drawAnimation(animation, lights, i * 50, { held: true });
    each = Math.min(each, (performance.now() - started) / frames);
  }
  assert.ok(each < 40, `${each.toFixed(2)} ms a picture`);
});
