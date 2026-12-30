// Two windows that save the same list: each puts only its own change into the
// list as it is now (js/lib/list-change.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { byName, mergeList, mergeMap, saveMerged } from '../js/lib/list-change.js';

const names = (/** @type {any[]} */ list) => list.map((x) => `${x.name}${x.on === false ? ' (off)' : ''}`);

test('an entry added elsewhere stays when the page adds its own', () => {
  const before = [{ name: 'Day' }];
  const after = [{ name: 'Day' }, { name: 'Night' }];
  const now = [{ name: 'Day' }, { name: 'Evening' }];
  assert.deepEqual(names(mergeList(before, after, now, byName)), ['Day', 'Evening', 'Night']);
});

test('a switch of one entry leaves the others as they are now, also those changed elsewhere', () => {
  const before = [{ name: 'A' }, { name: 'B', color: 'red' }];
  const after = [{ name: 'A', on: false }, { name: 'B', color: 'red' }];
  const now = [{ name: 'A' }, { name: 'B', color: 'blue' }, { name: 'C' }];
  assert.deepEqual(mergeList(before, after, now, byName), [{ name: 'A', on: false }, { name: 'B', color: 'blue' }, { name: 'C' }]);
});

test('an entry deleted elsewhere is not brought back by a change of another one', () => {
  const before = [{ name: 'A' }, { name: 'B' }];
  const after = [{ name: 'A', on: false }, { name: 'B' }];
  assert.deepEqual(names(mergeList(before, after, [{ name: 'A' }], byName)), ['A (off)']);
});

test('what the user does now wins over a change or a delete of that same entry elsewhere', () => {
  const before = [{ name: 'A', n: 1 }];
  const after = [{ name: 'A', n: 3 }];
  assert.deepEqual(mergeList(before, after, [{ name: 'A', n: 2 }], byName), [{ name: 'A', n: 3 }]);
  assert.deepEqual(mergeList(before, after, [], byName), [{ name: 'A', n: 3 }]);
});

test('an entry the page deleted goes, one deleted elsewhere too', () => {
  const before = [{ name: 'A' }, { name: 'B' }, { name: 'C' }];
  const after = [{ name: 'A' }, { name: 'C' }];
  assert.deepEqual(names(mergeList(before, after, [{ name: 'A' }, { name: 'B' }, { name: 'D' }], byName)), ['A', 'D']);
});

test('entries the page moved take the page’s order; one added elsewhere comes before the entry it came before there', () => {
  const before = [{ name: 'A' }, { name: 'B' }, { name: 'C' }];
  const after = [{ name: 'C' }, { name: 'A' }, { name: 'B' }];
  const now = [{ name: 'A' }, { name: 'X' }, { name: 'B' }, { name: 'C' }];
  assert.deepEqual(names(mergeList(before, after, now, byName)), ['C', 'A', 'X', 'B']);
});

test('without a move the order is the one there is now, and a new entry goes before the one after it on the page, or at the end', () => {
  const before = [{ name: 'A' }, { name: 'B' }];
  const after = [{ name: 'N' }, { name: 'A' }, { name: 'B' }, { name: 'Z' }];
  const now = [{ name: 'B' }, { name: 'A' }, { name: 'X' }];
  assert.deepEqual(names(mergeList(before, after, now, byName)), ['B', 'N', 'A', 'X', 'Z']);
});

test('two entries of one name are told apart by their order', () => {
  const key = (/** @type {any} */ r) => r.event;
  const before = [{ event: 'hit', on: true }, { event: 'hit', on: true }];
  const after = [{ event: 'hit', on: true }, { event: 'hit', on: false }];
  const now = [{ event: 'hit', on: true }, { event: 'hit', on: true }, { event: 'kill', on: true }];
  assert.deepEqual(mergeList(before, after, now, key), [{ event: 'hit', on: true }, { event: 'hit', on: false }, { event: 'kill', on: true }]);
});

test('a map takes only the keys the page changed', () => {
  const before = { a: { hdr: true }, b: { hdr: false } };
  const after = { a: { hdr: false }, b: { hdr: false } };
  const now = { a: { hdr: true }, b: { hdr: true }, c: { hdr: true } };
  assert.deepEqual(mergeMap(before, after, now), { a: { hdr: false }, b: { hdr: true }, c: { hdr: true } });
  assert.deepEqual(mergeMap({ a: 1, b: 2 }, { b: 2 }, { a: 1, b: 3 }), { b: 3 });
});

test('a window’s writes go one after the other, each reading what the one before wrote', async () => {
  let stored = [{ name: 'A' }];
  /** @type {string[]} */
  const seen = [];
  const read = async () => { await new Promise((r) => setTimeout(r, 5)); return stored; };
  const write = async (/** @type {any[]} */ next) => { await new Promise((r) => setTimeout(r, 5)); stored = next; seen.push(names(next).join()); };
  const page = [{ name: 'A' }];
  const one = saveMerged({ read, merge: (now) => mergeList(page, [...page, { name: 'B' }], now, byName), write });
  const two = saveMerged({ read, merge: (now) => mergeList(page, [...page, { name: 'C' }], now, byName), write });
  await Promise.all([one, two]);
  assert.deepEqual(seen, ['A,B', 'A,B,C']);
});

test('a write that failed doesn’t stop the next one', async () => {
  const failed = saveMerged({ read: async () => [], merge: (x) => x, write: async () => { throw new Error('refused'); } });
  await assert.rejects(failed, /refused/);
  const ok = await saveMerged({ read: async () => [1], merge: (x) => x, write: async (x) => x.length });
  assert.equal(ok.answer, 1);
});
