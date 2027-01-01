// Search's matching (js/lib/search.js): the words typed match in any order, each
// as the start of a word, accents and case ignored; the title counts most.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { find, fold, remember, score, wordsOf } from '../js/lib/search.js';
import { arrange, opensSearch } from '../js/shell/search.js';

const ITEMS = [
  { title: 'Cooling', keywords: ['fans', 'pumps', 'curves'] },
  { title: 'Fan 2 (4-pin)', sub: 'Corsair Commander Pro · 999 RPM' },
  { title: 'SL-INF Wireless · 3 fans', sub: 'Fan' },
  { title: 'Lighting', keywords: ['effects', 'layers'] },
  { title: 'Effects', sub: 'Lighting' },
  { title: 'Lüfter', sub: 'Deutsch' },
];
const titles = (/** @type {{ title: string }[]} */ list) => list.map((i) => i.title);

test('words are folded: no accents, lower case, split at anything not a letter or digit', () => {
  assert.equal(fold('Lüfter ÉCRAN'), 'lufter ecran');
  assert.deepEqual(wordsOf('SL-INF Wireless · 3 fans'), ['sl', 'inf', 'wireless', '3', 'fans']);
  assert.deepEqual(wordsOf('  '), []);
});

test('each word typed must start a word of the item, in any order', () => {
  assert.equal(score(ITEMS[1], wordsOf('pin fan')) !== null, true);
  assert.equal(score(ITEMS[1], wordsOf('in')), null, 'the middle of a word is no match');
  assert.equal(score(ITEMS[1], wordsOf('fan xyz')), null, 'every word must match');
  assert.equal(score(ITEMS[0], []), 0, 'nothing typed matches everything');
  assert.deepEqual(titles(find(ITEMS, 'lufter')), ['Lüfter'], 'accents are ignored');
  assert.deepEqual(titles(find(ITEMS, 'LÜF')), ['Lüfter']);
});

test('the title counts most, then the keywords, then the line under it', () => {
  // "fan": a whole word of a title, the start of one, a keyword, the line under it.
  assert.deepEqual(titles(find(ITEMS, 'fan')), ['Fan 2 (4-pin)', 'SL-INF Wireless · 3 fans', 'Cooling']);
  // "lighting": the page's own title first, then the item it is the line under.
  assert.deepEqual(titles(find(ITEMS, 'lighting')), ['Lighting', 'Effects']);
  // "effects": the item called so, then the page that has it as a keyword.
  assert.deepEqual(titles(find(ITEMS, 'effects')), ['Effects', 'Lighting']);
});

test('equals keep the order they came in; at most `max` come back', () => {
  const same = [{ title: 'Fan 1' }, { title: 'Fan 2' }, { title: 'Fan 3' }];
  assert.deepEqual(titles(find(same, 'fan')), ['Fan 1', 'Fan 2', 'Fan 3']);
  assert.deepEqual(titles(find(same, 'fan', 2)), ['Fan 1', 'Fan 2']);
  assert.deepEqual(titles(find(same, '')), ['Fan 1', 'Fan 2', 'Fan 3'], 'nothing typed: all, as they came');
});

test('recent picks: the newest first, each once, at most eight', () => {
  assert.deepEqual(remember(['a', 'b', 'c'], 'b'), ['b', 'a', 'c']);
  assert.deepEqual(remember([], 'x'), ['x']);
  const many = Array.from({ length: 8 }, (_, i) => `p${i}`);
  assert.deepEqual(remember(many, 'new'), ['new', ...many.slice(0, 7)]);
  assert.deepEqual(remember(many, 'p3', 3), ['p3', 'p0', 'p1']);
});

test('keys that open search: Ctrl+K always, Ctrl+F unless search is open or the focus is in a text area; Shift or Alt leaves both to the browser', () => {
  const key = (/** @type {string} */ k, more = {}) => ({ key: k, ctrlKey: true, metaKey: false, altKey: false, shiftKey: false, ...more });
  assert.equal(opensSearch(key('k')), 'k');
  assert.equal(opensSearch(key('f')), 'f');
  assert.equal(opensSearch(key('F')), 'f', 'Caps Lock on');
  assert.equal(opensSearch(key('f', { ctrlKey: false, metaKey: true })), 'f', 'Cmd+F');
  assert.equal(opensSearch(key('f'), { open: true }), null, 'pressed again: the browser’s find in the page');
  assert.equal(opensSearch(key('k'), { open: true }), 'k');
  assert.equal(opensSearch(key('f'), { inText: true }), null, 'in a text area the browser finds in the text');
  assert.equal(opensSearch(key('F', { shiftKey: true })), null);
  assert.equal(opensSearch(key('k', { shiftKey: true })), null);
  assert.equal(opensSearch(key('f', { altKey: true })), null);
  assert.equal(opensSearch(key('f', { ctrlKey: false })), null, 'F alone is typing');
  assert.equal(opensSearch(key('g')), null);
});

test('results: the best alone on top, then each group where its best hit ranks', () => {
  const hits = [
    { title: 'Updates', group: 'settings' }, { title: 'When it shows', group: 'pages' }, { title: 'Update rate', group: 'settings' }, { title: 'Check now', group: 'actions' },
  ];
  assert.deepEqual(arrange(hits, 8).map((g) => [g.group, titles(g.items)]), [
    ['best', ['Updates']], ['pages', ['When it shows']], ['settings', ['Update rate']], ['actions', ['Check now']],
  ]);
  assert.deepEqual(arrange([]), []);
  assert.equal(arrange([...Array(12)].map((_, i) => ({ title: `S${i}`, group: 'sensors' })), 8)[1].items.length, 8);
});
