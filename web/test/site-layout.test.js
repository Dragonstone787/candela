// What search engines and link previews read of each page of the website
// (site/pages/layout.mjs): a description of its own, from its first paragraph.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { firstWords, layout } from '../../site/pages/layout.mjs';

const description = (/** @type {string} */ page) => /<meta name="description" content="([^"]*)"/.exec(page)?.[1];

test('a page is described by its first paragraph, cut at 155 characters on a word', () => {
  assert.equal(firstWords('<h1>X</h1><p>Lights &amp; <a href="#">fans</a>\n of <code>&lt;id&gt;</code>.</p><p>Not this.</p>'), 'Lights & fans of <id>.');
  const long = firstWords(`<p>${'word '.repeat(60)}</p>`);
  assert.ok(long.length <= 155 && long.endsWith('word…'), long);
  assert.equal(firstWords('<h1>Only a heading</h1>'), '');
  const one = layout({ url: 'docs/a/', title: 'A', section: 'docs', body: '<p>About A.</p>' });
  const other = layout({ url: 'docs/b/', title: 'B', section: 'docs', body: '<p>About B &amp; more.</p>' });
  assert.deepEqual([description(one), description(other)], ['About A.', 'About B &amp; more.']);
  assert.match(one, /<meta property="og:description" content="About A\.">/);
  // Given, it wins; with nothing to go by, it says what Candela is.
  assert.equal(description(layout({ url: 'x/', title: 'X', section: 'features', body: '<p>Body.</p>', description: 'Its lead.' })), 'Its lead.');
  assert.match(String(description(layout({ url: 'y/', title: 'Y', section: 'docs', body: '<h1>Y</h1>' }))), /^Candela controls the lights/);
});

test('the front page has a title of its own', () => {
  const page = layout({ url: '', title: '', whole: 'Candela: lights, fans and screens of your PC in one program', section: 'home', body: '' });
  assert.match(page, /<title>Candela: lights, fans and screens of your PC in one program<\/title>/);
});
