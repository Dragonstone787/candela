import { test } from 'node:test';
import assert from 'node:assert/strict';
import { allPlaced, groupsOf, isGuess, placeWord, placingText, risesOf, shownWords, verdictOf, wordAt } from '../js/lib/board-sensors.js';

/** The ROG Astral RTX 5090's eight sensor chips as the service sends them. */
const LAYOUT = {
  id: 'astral-5090',
  name: 'ROG Astral RTX 5090 (board CG14530BS)',
  spots: /** @type {const} */ ([
    ['SU317', 'top of the left VRM column, by the bracket', [0, 7]],
    ['SU310', 'bottom of the left VRM column', [0, 7]],
    ['SU316', 'above the top-left memory chips, by a memory phase', [1, 3]],
    ['SU315', 'beside the 12V-2x6 connector', [1, 3]],
    ['SU314', 'top of the right VRM column', [2, 5]],
    ['SU313', 'bottom of the right VRM column', [2, 5]],
    ['SU311', 'bottom edge, above the left of the PCI Express fingers', [4, 6]],
    ['SU312', 'below the bottom-right memory chip', [4, 6]],
  ]).map(([name, place, words]) => ({ name, place, words: /** @type {[number, number]} */ ([...words]), x: 0.5, y: 0.5 })),
};
const NAMES = ['Left VRM', 'Top', 'Right VRM', 'Top', 'Bottom', 'Right VRM', 'Not on GPU Tweak III’s map', 'Left VRM'];
/** The owner's idle words, w0 to w7. */
const IDLE = [40.5, 43.1, 42.3, 43.1, 44.1, 42.8, 36.3, 41.6];
const sensors = (/** @type {number[]} */ c = IDLE) => c.map((v, word) => ({ word, id: `w${word}`, name: NAMES[word], part: /** @type {'board'} */ ('board'), side: null, c: v, raw: null }));

test('one word at each chip: the service’s, the owner’s first, every word once', () => {
  const byDefault = { SU310: 0, SU317: 7, SU313: 2, SU314: 5, SU315: 1, SU316: 3, SU311: 6, SU312: 4 };
  assert.deepEqual(shownWords(LAYOUT, {}), byDefault, 'an older service says no word: Candela’s own order');
  const said = { ...LAYOUT, spots: LAYOUT.spots.map((x) => ({ ...x, word: { SU317: 0, SU310: 7 }[x.name] ?? byDefault[x.name] })) };
  assert.deepEqual(shownWords(said, {}), { ...byDefault, SU317: 0, SU310: 7 }, 'the service’s word');
  // The owner found w0 at SU317: w7 is the one left for SU310, whatever the service still says.
  assert.deepEqual(shownWords(LAYOUT, { w0: 'SU317' }), { ...byDefault, SU317: 0, SU310: 7 });
  // Found against the pairs: still every word at one chip.
  const odd = shownWords(LAYOUT, { w4: 'SU310', w1: 'SU312' });
  assert.equal(odd.SU310, 4);
  assert.equal(odd.SU312, 1);
  assert.deepEqual(Object.values(odd).sort(), [0, 1, 2, 3, 4, 5, 6, 7]);
  const all = Object.fromEntries(LAYOUT.spots.map((x, i) => [`w${[0, 7, 1, 3, 2, 5, 4, 6][i]}`, x.name]));
  assert.deepEqual(shownWords(LAYOUT, all), Object.fromEntries(Object.entries(all).map(([w, spot]) => [spot, Number(w.slice(1))])));
});

test('which chips’ words are a guess: those of a pair of which the owner found neither, but not w4 and w6', () => {
  const guesses = (/** @type {Record<string, string>} */ placed) => LAYOUT.spots.filter((x) => isGuess(x, placed)).map((x) => x.name);
  assert.deepEqual(guesses({}), ['SU317', 'SU310', 'SU316', 'SU315', 'SU314', 'SU313']);
  assert.deepEqual(guesses({ w5: 'SU313' }), ['SU317', 'SU310', 'SU316', 'SU315'], 'one found gives the other');
});

test('the spots by the pair of words each may be, less what the owner placed', () => {
  const names = (/** @type {{ name: string }[]} */ l) => l.map((x) => x.name);
  const g = groupsOf(LAYOUT, {});
  assert.deepEqual(g.map((x) => [x.pair, x.words, names(x.spots), x.open]), [
    ['0+7', [0, 7], ['SU317', 'SU310'], [0, 7]], ['1+3', [1, 3], ['SU316', 'SU315'], [1, 3]],
    ['2+5', [2, 5], ['SU314', 'SU313'], [2, 5]], ['4+6', [4, 6], ['SU311', 'SU312'], [4, 6]],
  ]);
  assert.ok(g.every((x) => x.placed.length === 0 && x.free.length === 2));
  // w0 placed at SU317: w7 is left with SU310 alone.
  const one = groupsOf(LAYOUT, { w0: 'SU317' })[0];
  assert.deepEqual(one.placed.map((x) => [x.word, x.spot.name]), [[0, 'SU317']]);
  assert.deepEqual(names(one.free), ['SU310']);
  assert.deepEqual(one.open, [7]);
  // Against the assumed pairs (w4 at a left spot): the left pair keeps its other spot and both its words, w6 is the bottom pair's only open word.
  const odd = groupsOf(LAYOUT, { w4: 'SU310' });
  assert.deepEqual(names(odd[0].free), ['SU317']);
  assert.deepEqual(odd[0].open, [0, 7]);
  assert.deepEqual([odd[3].open, names(odd[3].free)], [[6], ['SU311', 'SU312']]);
  // All placed: nothing open, nothing free.
  const all = Object.fromEntries(LAYOUT.spots.map((x, i) => [`w${[0, 7, 1, 3, 2, 5, 4, 6][i]}`, x.name]));
  assert.ok(allPlaced(all));
  assert.ok(groupsOf(LAYOUT, all).every((x) => x.open.length === 0 && x.free.length === 0 && x.placed.length === 2));
});

test('placing a word moves it, and takes the spot from the word that had it', () => {
  let p = placeWord({}, 0, 'SU317');
  assert.deepEqual(p, { w0: 'SU317' });
  p = placeWord(p, 7, 'SU310');
  p = placeWord(p, 0, 'SU310');
  assert.deepEqual(p, { w0: 'SU310' }, 'w7 lost SU310, w0 left SU317');
  assert.equal(wordAt(p, 'SU310'), 0);
  assert.equal(wordAt(p, 'SU317'), null);
});

test('which word rose most since the start, and whether that is clear', () => {
  const start = Object.fromEntries(IDLE.map((c, w) => [w, c]));
  // Warming SU313: w5 rises 6.2 °C, w2 next to it a little.
  const warm = [...IDLE];
  warm[5] += 6.2;
  warm[2] += 1.1;
  warm[6] -= 0.2;
  const r = risesOf(start, sensors(warm));
  assert.deepEqual(r.slice(0, 2).map((x) => [x.word, x.rise]), [[5, 6.2], [2, 1.1]]);
  assert.equal(r.at(-1)?.rise, -0.2);
  const v = verdictOf(r);
  assert.equal(v.top?.word, 5);
  assert.equal(v.clear, true);
  // Nothing moved past the noise yet.
  assert.equal(verdictOf(risesOf(start, sensors(IDLE.map((c) => c + 0.3)))).clear, false);
  // Two words rose about the same: not clear.
  const both = [...IDLE];
  both[0] += 4;
  both[7] += 3.6;
  const b = verdictOf(risesOf(start, sensors(both)));
  assert.deepEqual([b.clear, b.close, b.top?.word, b.next?.word], [false, true, 0, 7]);
  // A word without a start isn't counted.
  assert.equal(risesOf({ 0: 40 }, sensors()).length, 1);
});

test('the placing as text to share', () => {
  const t = placingText({ card: 'ROG Astral RTX 5090 OC', model: '1043:89E3', layout: LAYOUT, sensors: sensors(), placed: { w5: 'SU313' } });
  const lines = t.split('\n');
  assert.match(lines[0], /ROG Astral RTX 5090 OC \(card model 1043:89E3\), ROG Astral RTX 5090 \(board CG14530BS\)/);
  assert.match(lines[1], /\(1 of 8\)/);
  assert.ok(lines.includes('w5 (Right VRM) = SU313, bottom of the right VRM column'));
  assert.ok(lines.includes('w0 (Left VRM) = not placed'));
  assert.equal(lines.at(-1), "Candela's assumed pairs: w0/w7 = SU317/SU310, w1/w3 = SU316/SU315, w2/w5 = SU314/SU313, w4/w6 = SU311/SU312.");
});
