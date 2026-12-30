// The Benchmark tab's comparing (lib/gpu-bench.js): which results belong together,
// what each is held against, and the differences as the table says them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { counts, detailOf, differs, figureOf, groupsOf, nameOf, percentText, perWatt, referenceOf, shown, valuesName } from '../js/lib/gpu-bench.js';
import { results } from './browser/gpu-bench-service.js';

const CARD = 'astral8';
/** @type {import('../js/lib/gpu-bench.js').Result[]} */
const ALL = /** @type {any} */ (results(CARD));

test('only results of the same benchmark in the same version stand together, newest first', () => {
  const g = groupsOf([...ALL].reverse(), CARD);
  assert.deepEqual(g.map((x) => [x.name, x.results.map((r) => r.id)]), [
    ['Candela', ['own-1', 'own-5', 'own-27', 'own-29', 'own-30']], ['FurMark 2', ['fur-2', 'fur-28']]]);
  // Another version isn't compared with this one, and says which it is.
  const older = /** @type {any} */ ({ ...ALL[0], id: 'old', version: 0, at: 1 });
  assert.deepEqual(groupsOf([...ALL, older], CARD).map((x) => [x.name, x.results.length]), [['Candela', 5], ['FurMark 2', 2], ['Candela, version 0', 1]]);
  // Another card's results aren't this one's; an answer without results has none.
  assert.deepEqual(groupsOf(ALL, 'another'), []);
  assert.deepEqual(groupsOf(null, CARD), []);
});

test('held against the newest stock result that ran to its end, the chosen one, or none', () => {
  const own = groupsOf(ALL, CARD)[0].results;
  assert.equal(referenceOf(own)?.id, 'own-27', 'not the stopped one');
  assert.equal(referenceOf(own, 'own-5')?.id, 'own-5');
  assert.equal(referenceOf(own, 'none'), null);
  assert.equal(referenceOf(own, 'gone')?.id, 'own-27', 'a deleted one: the usual one again');
  assert.equal(referenceOf(own, 'own-29')?.id, 'own-27', 'a failed one compares with nothing');
  assert.equal(referenceOf(own.filter((r) => r.values.kind !== 'stock')), null, 'no stock result: nothing chosen for the user');
});

test('a result by what was on the card, or by the name it was given', () => {
  assert.deepEqual(groupsOf(ALL, CARD)[0].results.map((r) => [nameOf(r), detailOf(r)]), [
    ['Efficient', '+180 MHz · 2820 MHz'], ['Quiet evening', '450 W · −50 mV'], ['Before the undervolt', 'Stock'], ['Set by hand', '+345 MHz'], ['Stock', '']]);
  assert.equal(valuesName({ kind: 'other', name: null, text: '+100 MHz' }), 'Other values');
});

test('what it got, for each watt too: a score, or a program’s frames; nothing for a failed one', () => {
  const by = (/** @type {string} */ id) => /** @type {any} */ (ALL.find((r) => r.id === id));
  assert.equal(figureOf(by('own-27')), 21840);
  assert.equal(perWatt(by('own-27')), 38);
  assert.equal(figureOf(by('fur-2')), 412.6);
  assert.equal(shown(perWatt(by('fur-2'))), '0.85');
  assert.equal(figureOf(by('own-29')), null);
  assert.equal(perWatt(by('own-29')), null);
  assert.equal(figureOf({ ...by('own-30') }), null, 'a stopped one of Candela’s own has no score, and its frames are not one');
  assert.equal(perWatt({ ...by('fur-2'), power_w: 0 }), null);
});

test('differences in percent, and which of them say something', () => {
  assert.deepEqual([[431.2, 574.8], [22081, 21840], [1000, 1000], [1000.3, 1000], [109.96, 100], [109.9, 100], [50, null], [null, 50], [5, 0]].map(([a, b]) => percentText(differs(a, b))),
    ['−25 %', '+1.1 %', '0 %', '0 %', '+10 %', '+9.9 %', '', '', '']);
  // Two runs with the same values differ by a little: under 1 % is none.
  assert.deepEqual([0.004, -0.0099, 0.01, -0.25, null].map(counts), [false, false, true, true, false]);
  assert.deepEqual([22081, 431.2, 51.21, 0.855, 9.5, null, NaN].map(shown), ['22,081', '431', '51.2', '0.86', '9.50', '–', '–']);
});
