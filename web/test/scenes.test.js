// The Undo of a change to a layer editor's scene stays with the scene and the
// profile the change was made in.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { putBack, takeOut, undoTarget } from '../js/lib/scenes.js';

test('an undo acts on the scene shown while the editor edits the same profile', () => {
  const scene = { layers: [] };
  assert.deepEqual(undoTarget({ scene, profile: 'Default' }, { scene, profile: 'Default' }), { scene, into: null });
  // The same profile loaded again ("Go back to what is running", or switched away and back).
  const again = { layers: [] };
  assert.deepEqual(undoTarget({ scene, profile: 'Default' }, { scene: again, profile: 'Default' }), { scene: again, into: null });
});

test('after a profile switch, an undo goes into the profile of the change, not the one shown', () => {
  const night = { layers: [{ name: 'Night' }] };
  const game = { layers: [{ name: 'Game' }] };
  const t = undoTarget({ scene: night, profile: 'Night' }, { scene: game, profile: 'War Thunder' });
  assert.equal(t.scene, night);
  assert.equal(t.into, 'Night');
});

test('without a known profile, an undo acts on what is shown, as before', () => {
  const a = { layers: [] };
  const b = { layers: [] };
  assert.deepEqual(undoTarget({ scene: a, profile: null }, { scene: b, profile: 'Default' }), { scene: b, into: null });
});

test('a deleted layer goes back where it was, or as near as the list now allows', () => {
  const list = ['a', 'b', 'c'];
  assert.equal(putBack(list, 1, 'x'), 1);
  assert.deepEqual(list, ['a', 'x', 'b', 'c']);
  // The list was loaded again and is shorter now.
  const shorter = ['a'];
  assert.equal(putBack(shorter, 3, 'x'), 1);
  assert.deepEqual(shorter, ['a', 'x']);
  assert.equal(putBack(shorter, -2, 'y'), 0);
  assert.deepEqual(shorter, ['y', 'a', 'x']);
});

test('pasted layers come out again by identity, never a look-alike', () => {
  const p1 = { name: 'Wave' };
  const p2 = { name: 'Fire' };
  const same = { name: 'Wave' };
  const list = [{ name: 'Base' }, p1, p2, same];
  assert.equal(takeOut(list, [p1, p2]), 1);
  assert.deepEqual(list, [{ name: 'Base' }, { name: 'Wave' }]);
  assert.equal(list[1], same, 'the look-alike stays');
  assert.equal(takeOut(list, [p1, p2]), -1, 'gone already: nothing to undo');
  assert.equal(list.length, 2);
});
