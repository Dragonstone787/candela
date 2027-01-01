// A gradient's colour at a point (lib/color.js sampleStops) is the engine's: the
// samples in fixtures/palette-samples.json come from crates/candela-core/src/palette.rs.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { sampleStops } from '../js/lib/color.js';

const CASES = JSON.parse(readFileSync(new URL('./fixtures/palette-samples.json', import.meta.url), 'utf8'));

test('twenty samples of four gradients are the colours the LEDs get', () => {
  assert.equal(CASES.length, 20);
  for (const c of CASES) assert.equal(sampleStops(c.stops, c.at), c.color, `${JSON.stringify(c.stops)} at ${c.at}`);
});

test('a stop added under the pointer has the colour shown there: red to blue mixes through violet, not a dark purple', () => {
  const mid = sampleStops([[0, '#ff0000'], [1, '#0000ff']], 0.5);
  assert.notEqual(mid, '#800080', 'not the sRGB mix');
});
