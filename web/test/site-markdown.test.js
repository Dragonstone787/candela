// The website's Markdown reader (site/markdown.mjs) reads the docs as GitHub does:
// a `<br>` at the end of a line breaks it and is never shown as text.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { markdown } from '../../site/markdown.mjs';

const read = (/** @type {string} */ src) => markdown(src, { href: (u) => u, picture: (u) => u, code: (_, t) => `<pre>${t}</pre>` });

test('a br at the end of a line is a line break, not text', () => {
  const html = read('**Corsair**<br>\n*Lights:* one, two.<br>\n*Fans:* three.');
  assert.equal(html, '<p><b>Corsair</b><br><i>Lights:</i> one, two.<br><i>Fans:</i> three.</p>');
  assert.ok(!html.includes('&lt;br'));
});

test('other HTML in a line stays text', () => {
  assert.match(read('a <b> b'), /a &lt;b&gt; b/);
});
