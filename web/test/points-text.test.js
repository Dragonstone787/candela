// An own component's points as typed (lib/points-text.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readPoints } from '../js/lib/points-text.js';

test('points with a decimal comma land where they were measured, and a line that can’t be read is told by its number', () => {
  // As Candela writes them, and with a decimal point.
  assert.deepEqual(readPoints('10, 20\n12.5, 40'), { points: [[10, 20], [12.5, 40]], bad: [] });
  // With a decimal comma: at a semicolon or a space between the two.
  assert.deepEqual(readPoints('12,5; 40\n12,5 40,25\n-3,5;0'), { points: [[12.5, 40], [12.5, 40.25], [-3.5, 0]], bad: [] });
  // Two numbers without a space at their comma.
  assert.deepEqual(readPoints('12,40'), { points: [[12, 40]], bad: [] });
  // Empty lines are none; a line of one number, three, or a word is told, the others kept.
  assert.deepEqual(readPoints('1, 2\n\n12,5,40\nabc, 3\n5\n7 8 9\n3; 4'), { points: [[1, 2], [3, 4]], bad: [3, 4, 5, 6] });
});
