import { test } from 'node:test';
import assert from 'node:assert/strict';
import { selectCommit } from '../js/lib/select-commit.js';

test('a choice made with the mouse counts at once', () => {
  const c = selectCommit();
  c.pointer();
  assert.equal(c.change(), 'commit');
  assert.equal(c.pending, false);
});

test('arrow steps on the closed list wait for Enter', () => {
  const c = selectCommit();
  assert.equal(c.key('ArrowDown', {}, 'p1'), null);
  assert.equal(c.change(), 'wait');
  assert.equal(c.key('ArrowDown', {}, 'p2'), null);
  assert.equal(c.change(), 'wait');
  assert.equal(c.pending, true);
  assert.equal(c.before, 'p1', 'the choice before the first step, not the steps in between');
  assert.equal(c.key('Enter'), 'commit');
  assert.equal(c.pending, false);
});

test('leaving the list or the pause makes a waiting step count, once', () => {
  const c = selectCommit();
  c.key('ArrowUp', {}, 'a');
  c.change();
  assert.equal(c.blur(), 'commit');
  assert.equal(c.blur(), null);
  assert.equal(c.settled(), null);
  c.key('End', {}, 'b');
  c.change();
  assert.equal(c.settled(), 'commit');
  assert.equal(c.key('Enter'), null, 'nothing waits any more');
});

test('Escape puts back the choice that counted last', () => {
  const c = selectCommit();
  c.key('ArrowDown', {}, 'quiet');
  c.change();
  c.key('ArrowDown', {}, 'balanced');
  c.change();
  assert.equal(c.key('Escape'), 'revert');
  assert.equal(c.before, 'quiet');
  assert.equal(c.pending, false);
  assert.equal(c.key('Escape'), null, 'Escape with nothing waiting is left to others');
});

test('keys that open the list make the pick in it count at once', () => {
  for (const [key, mods] of [['ArrowDown', { alt: true }], ['F4', {}], [' ', {}], ['Enter', {}]]) {
    const c = selectCommit();
    c.key('ArrowDown', {}, 'x');
    c.key(key, mods, 'x');
    assert.equal(c.change(), 'commit', `${mods.alt ? 'Alt+' : ''}${key}`);
  }
});

test('typing a letter jumps like an arrow; other keys change nothing', () => {
  const c = selectCommit();
  c.key('q', {}, 'balanced');
  assert.equal(c.change(), 'wait');
  c.key('Enter');
  for (const key of ['Shift', 'Tab', 'Control', 'F5']) c.key(key, {}, 'x');
  c.key('c', { ctrl: true }, 'x');
  assert.equal(c.change(), 'commit');
});
