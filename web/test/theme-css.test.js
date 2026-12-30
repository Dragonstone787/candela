// The text checks of a theme's custom CSS (js/theme/css.js): the cases the
// service's port (crates/candela-daemon/src/themes/css.rs) reads too (it checks
// whole sheets, not values), and T3 Code's own cases for the checks it ported. What the browser keeps after parsing
// is checked in test/browser/appearance-css.test.js.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { loadsRemoteFiles, valueFetches, withoutDeclarations } from '../js/theme/css.js';

const cases = JSON.parse(readFileSync(new URL('./fixtures/theme-css/cases.json', import.meta.url), 'utf8'));

test('a declaration value that can load a file is found', () => {
  assert.ok(cases.values.length >= 10);
  for (const [value, fetches] of cases.values) assert.equal(valueFetches(value), fetches, value);
});

test('css that loads files is found as the service finds it', () => {
  assert.ok(cases.sheets.length >= 10);
  for (const [css, loads] of cases.sheets) assert.equal(loadsRemoteFiles(css), loads, css);
});

test('declarations that may load a file are offered for dropping, whole, and only those', () => {
  // T3 Code's cases (packages/shared/src/themeCss.test.ts).
  const offered = (/** @type {string} */ css) => {
    /** @type {string[]} */
    const asked = [];
    assert.equal(withoutDeclarations(css, (c) => asked.push(c) < 0), css);
    return asked;
  };
  assert.deepEqual(offered('a { mask: var(--none, url(https://e.com/k)); mask-size: auto; }'), [' mask: var(--none, url(https://e.com/k))']);
  assert.deepEqual(offered('a { background: var(--none, url(data:image/png;base64,AA)); color: red }'), []);
  // Brackets, strings, comments and url() addresses do not end a declaration.
  assert.deepEqual(
    offered('a { background: var(--none, { ; } "}" /* } */ [;] url(https://e.com/;}) url(x)); b: c }'),
    [' background: var(--none, { ; } "}" /* } */ [;] url(https://e.com/;}) url(x))'],
  );
  assert.equal(
    withoutDeclarations('a { mask: var(--none, url(https://e.com/k)); mask-size: auto } b { cursor: url(x) }', (c) => c.includes('mask')),
    'a {; mask-size: auto } b { cursor: url(x) }',
  );
});

test('long texts of lone quotes and comments are read quickly', () => {
  for (const unit of ['"', "'", '/*', 'url("', '\\', 'url(', '{']) {
    const css = unit.repeat(Math.floor(100_000 / unit.length));
    const started = performance.now();
    loadsRemoteFiles(css);
    valueFetches(css);
    withoutDeclarations(css, () => false);
    assert.ok(performance.now() - started < 2000, `${unit}: ${Math.round(performance.now() - started)} ms`);
  }
});
