import { test } from 'node:test';
import assert from 'node:assert/strict';
import { parseInline, parseMarkdown, plainText, safeHref } from '../js/lib/markdown.js';

const text = (v) => ({ t: 'text', v });

test('headings, paragraphs, rules and code blocks', () => {
  const md = '## What’s new\n\nFirst line\nsecond line.\n\n---\n\n```\n<b>raw</b>\n```\n### Fixes ###';
  assert.deepEqual(parseMarkdown(md), [
    { t: 'h', level: 2, c: [text('What’s new')] },
    { t: 'p', c: [text('First line second line.')] },
    { t: 'hr' },
    { t: 'pre', v: '<b>raw</b>' },
    { t: 'h', level: 3, c: [text('Fixes')] },
  ]);
});

test('lists: wrapped items, nesting, ordered', () => {
  const md = '**Read first**\n\n- **One:** a long\n  line that wraps.\n- Two\n  - inner a\n  - inner b\n- Three\n\n1. first\n2. second';
  const blocks = parseMarkdown(md);
  assert.equal(blocks.length, 3);
  assert.deepEqual(blocks[0], { t: 'p', c: [{ t: 'strong', c: [text('Read first')] }] });
  const list = blocks[1];
  assert.equal(list.t, 'list');
  assert.equal(list.ordered, false);
  assert.equal(list.items.length, 3);
  assert.deepEqual(list.items[0].c, [{ t: 'strong', c: [text('One:')] }, text(' a long line that wraps.')]);
  assert.deepEqual(list.items[1].sub, { t: 'list', ordered: false, items: [{ c: [text('inner a')], sub: null }, { c: [text('inner b')], sub: null }] });
  assert.equal(blocks[2].ordered, true);
  assert.equal(blocks[2].items.length, 2);
});

test('inline code, emphasis and links; unsafe links stay text', () => {
  assert.deepEqual(parseInline('Use `candela --demo` *now*'), [text('Use '), { t: 'code', v: 'candela --demo' }, text(' '), { t: 'em', c: [text('now')] }]);
  assert.deepEqual(parseInline('[the docs](https://example.com/a_(b))'), [{ t: 'link', href: 'https://example.com/a_(b)', c: [text('the docs')] }]);
  assert.deepEqual(parseInline('[click](javascript:alert(1))'), [text('click')]);
  assert.deepEqual(parseInline('see https://github.com/x/y.'), [text('see '), { t: 'link', href: 'https://github.com/x/y', c: [text('https://github.com/x/y')] }, text('.')]);
  assert.deepEqual(parseInline('snake_case_name stays'), [text('snake_case_name stays')]);
  assert.deepEqual(parseInline('<img src=x onerror=alert(1)>'), [text('<img src=x onerror=alert(1)>')], 'HTML is only text');
  assert.equal(safeHref('mailto:a@b.c'), 'mailto:a@b.c');
  assert.equal(safeHref('data:text/html,x'), null);
});

test('a plain preview', () => {
  assert.equal(plainText('## New\n\n- **GPU tuning**: clocks', 100), 'New GPU tuning: clocks');
  assert.equal(plainText('word '.repeat(100), 20).length, 20);
});
