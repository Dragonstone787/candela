import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { HEAT_AT, heatColour, heatPart, heatStyle } from '../js/lib/heat.js';

test('a temperature’s colour: one scale, its anchors at their degrees, mixed between them, held at both ends', () => {
  HEAT_AT.forEach((c, i) => assert.equal(heatColour(c), `var(--heat-${i + 1})`));
  assert.equal(heatColour(12), 'var(--heat-1)');
  assert.equal(heatColour(120), 'var(--heat-5)');
  assert.equal(heatColour(51), 'color-mix(in oklab, var(--heat-3) 40%, var(--heat-2))');
  assert.notEqual(heatColour(62), heatColour(70), 'no steps: 62 °C and 70 °C look different');
  assert.equal(heatColour(null), '');
  assert.equal(heatColour(NaN), '');
  assert.equal(heatStyle(60), '--heat: var(--heat-3)');
  assert.equal(heatStyle(undefined), '', 'no temperature: the part stays plain');
});

test('how far a temperature’s bar is filled', () => {
  assert.deepEqual([20, 60, 100, 5, 130].map(heatPart), [0, 0.5, 1, 0, 1]);
  assert.equal(heatPart(null), 0);
});

test('the scale’s colours are there for light and dark, however the look is chosen', () => {
  const css = readFileSync(new URL('../css/tokens.css', import.meta.url), 'utf8');
  for (let i = 1; i <= HEAT_AT.length; i++) assert.equal(css.match(new RegExp(`--heat-${i}: #[0-9a-f]{6}`, 'g'))?.length, 3, `--heat-${i}`);
});
