// The animations drawn in the browser (js/lib/animation.js) against the service's own
// drawing: every motion as it comes and tracks with their fields set, on twelve lights
// at six times, and patterns on a keyboard, a strip, a ring and a mouse, as
// crates/candela-core/src/animation/tests.rs writes them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { MOTIONS, drawAnimation, isMotion, lightSeed, placeLights } from '../js/lib/animation.js';

/** @type {{ lights: any[], pattern_lights: any[], motions: any[], cases: { name: string, animation: any, held: boolean, ms: number[], out: number[][][], lights?: string }[] }} */
const fixture = JSON.parse(readFileSync(new URL('./fixtures/animation.json', import.meta.url), 'utf8'));
const f = Math.fround;

test('the motions are the service\'s, with what each is like', () => {
  assert.deepEqual(Object.keys(MOTIONS), fixture.motions.map((m) => m.id));
  for (const m of fixture.motions) {
    const own = MOTIONS[m.id];
    const same = { group: own.group, uses: own.uses, colors: own.colors, goes_on: own.goesOn, once: own.once, fills: own.fills };
    assert.deepEqual(same, { group: m.group, uses: m.uses, colors: m.colors, goes_on: m.goes_on, once: m.once, fills: m.fills }, m.id);
    for (const k of ['size', 'softness', 'seconds', 'flashes', 'settles']) {
      assert.equal(own[k], m[k] == null ? null : f(m[k]), `${m.id} ${k}`);
    }
  }
  assert.ok(isMotion('ring_in') && !isMotion('toString') && !isMotion(3));
});

test('every animation draws what the service draws, at most 2 of 255 apart', () => {
  assert.ok(fixture.cases.length > 100);
  let worst = 0;
  for (const c of fixture.cases) {
    c.ms.forEach((ms, k) => {
      const drawn = drawAnimation(c.animation, c.lights === 'patterns' ? fixture.pattern_lights : fixture.lights, ms, { held: c.held });
      c.out[k].forEach((want, i) => {
        const got = drawn[i];
        const lit = (/** @type {number[]} */ v) => [v[0] * v[3], v[1] * v[3], v[2] * v[3], v[3] * 255];
        const apart = Math.max(...lit(want).map((w, ch) => Math.abs(w - lit(got)[ch])));
        worst = Math.max(worst, apart);
        assert.ok(apart <= 2, `${c.name} at ${ms} ms, light ${i}: ${JSON.stringify(got)} against ${JSON.stringify(want)}`);
      });
    });
  }
  assert.ok(worst <= 2, `${worst}`);
});

test('a light\'s own number is the service\'s: FNV-1a of its device, and its place in it', () => {
  assert.equal(lightSeed('', 0), 0x811c9dc5);
  assert.equal(lightSeed('a', 0), 0xe40c292c);
  assert.equal(lightSeed('foobar', 0), 0xbf9cf968);
  assert.equal(lightSeed('foobar', 1), (0xbf9cf968 ^ 0x9e3779b9) >>> 0);
});

test('an area and a fit put the lights in their picture once', () => {
  const lights = fixture.lights;
  const two = placeLights(lights, 'area', [{ devices: ['kb'], leds: [[6, 7]] }]);
  assert.deepEqual(two.map(([i]) => i), [6, 7]);
  assert.ok(Math.abs(two[0][1].x - 0.25) < 1e-6 && Math.abs(two[1][1].x - 0.75) < 1e-6);
  assert.equal(placeLights(lights, 'area', [{ devices: ['kb'], leds: [[6, 7]] }]), two, 'kept');
  assert.deepEqual(placeLights(lights, 'device', [{ kinds: ['fan'] }]).map(([i]) => i), [8, 9, 10, 11]);
  assert.equal(placeLights(lights, 'canvas', undefined)[9][1].few, false);
});

test('what can\'t be drawn draws nothing', () => {
  const lights = fixture.lights;
  const dark = (/** @type {any} */ a, ms = 10) => drawAnimation(a, lights, ms).every((c) => c[3] === 0);
  assert.ok(dark({ duration_ms: 1000, tracks: [] }));
  assert.ok(dark(null));
  assert.ok(dark({ duration_ms: 1000, tracks: [{ motion: 'still' }] }, 1000), 'over');
  assert.ok(dark({ duration_ms: 1000, tracks: [{ motion: 'still' }] }, -5));
  assert.ok(!dark({ duration_ms: 1000, tracks: [{ motion: 'no such', colors: ['#ff0000'] }] }), 'an unknown motion is still');
});

test('four tracks on 300 lights draw fast enough for 60 pictures a second', () => {
  const lights = Array.from({ length: 300 }, (_, i) => ({
    x: i % 25, y: Math.floor(i / 25), cx: (i % 25) / 25, cy: Math.floor(i / 25) / 12, few: i >= 250, seed: i,
    device: i < 250 ? 'kb' : 'fan', kind: i < 250 ? 'keyboard' : 'fan', led: i,
  }));
  const animation = { duration_ms: 2000, tracks: [
    { motion: 'aurora' }, { motion: 'stripes', opacity: 0.4, blend: 'screen' }, { motion: 'ring', area: [{ kinds: ['keyboard'] }] },
    { motion: 'sparkle', blend: 'add', fit: 'canvas' }] };
  drawAnimation(animation, lights, 0, { held: true });
  const frames = 300;
  const started = performance.now();
  for (let i = 0; i < frames; i++) drawAnimation(animation, lights, i * 16.7, { held: true });
  const each = (performance.now() - started) / frames;
  assert.ok(each < 8, `${each.toFixed(2)} ms a picture`);
});
