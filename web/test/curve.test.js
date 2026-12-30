import { test } from 'node:test';
import assert from 'node:assert/strict';
import { curveFn } from '../js/lib/curve.js';

test('straight curves interpolate and stay flat outside', () => {
  const f = curveFn([[60, 50], [30, 20]], false);
  assert.equal(f(10), 20);
  assert.equal(f(45), 35);
  assert.equal(f(90), 50);
  assert.equal(curveFn([], true)(50), 0);
  assert.equal(curveFn([[40, 33]], true)(80), 33);
});

test('smooth curves pass through every point and never overshoot', () => {
  const pts = [[30, 30], [50, 35], [60, 80], [80, 100]];
  const f = curveFn(pts, true);
  for (const [x, y] of pts) assert.ok(Math.abs(f(x) - y) < 1e-9);
  let last = -Infinity;
  for (let x = 30; x <= 80; x += 0.5) {
    const y = f(x);
    assert.ok(y >= last - 1e-9, `monotone at ${x}`);
    assert.ok(y >= 30 - 1e-9 && y <= 100 + 1e-9);
    last = y;
  }
});
