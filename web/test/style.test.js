// The style sheets' blocks are all closed: one unclosed `@media` block swallows
// every rule after it, and the pages below it lose their layout without an error.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';

/** Every sheet of the website but app.css, by its path from web/. @param {string} [at] @returns {string[]} */
function sheets(at = '') {
  return readdirSync(new URL(`../${at}`, import.meta.url), { withFileTypes: true }).flatMap((e) => {
    if (e.isDirectory()) return ['node_modules', 'vendor', 'test'].includes(e.name) ? [] : sheets(`${at}${e.name}/`);
    return e.name.endsWith('.css') && `${at}${e.name}` !== 'app.css' ? [`${at}${e.name}`] : [];
  });
}

for (const sheet of sheets()) test(`every block in ${sheet} is closed where it should be`, () => {
  const css = readFileSync(new URL(`../${sheet}`, import.meta.url), 'utf8')
    // Comments and strings may hold braces.
    .replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, ' '))
    .replace(/"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'/g, (c) => c.replace(/[^\n]/g, ' '));
  const open = [];
  css.split('\n').forEach((line, i) => {
    for (const c of line) {
      if (c === '{') open.push(i + 1);
      else if (c === '}') assert.ok(open.pop(), `a } without its { on line ${i + 1}`);
    }
    // A rule of the whole sheet (`.x {` at the start of a line) never sits in an at-rule
    // (those indent theirs), so an at-rule still open there was left unclosed.
    if (/^[.#a-z*:[]/i.test(line) && line.includes('{') && open.length > 1) {
      assert.fail(`line ${i + 1} starts a top-level rule inside the block opened on line ${open[0]}`);
    }
  });
  assert.deepEqual(open, [], `blocks opened on these lines are never closed: ${open.join(', ')}`);
});

// Every sheet sits in a cascade layer (app.css, docs/develop/website-kit.md, "Layers"): a rule
// outside the layers would win over all of them, a theme's own CSS included, and the
// safety layer's !important rules must win over everything.
test('index.html links only app.css, which imports every other sheet into a layer of its order', () => {
  const web = new URL('../', import.meta.url);
  const html = readFileSync(new URL('index.html', web), 'utf8');
  assert.deepEqual([...html.matchAll(/<link rel="stylesheet" href="([^"]+)">/g)].map((m) => m[1]), ['/app.css']);

  const app = readFileSync(new URL('app.css', web), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  const order = app.match(/@layer ([\w\s,-]+);/)?.[1].split(',').map((s) => s.trim()) ?? [];
  assert.equal(order[0], 'safety', 'the safety layer comes first, so its !important rules win');
  assert.equal(order[1], 'legacy', 'the older pages’ sheet comes right after it, below every newer layer');
  assert.equal(order.at(-1), 'theme', 'a theme’s own CSS comes last, so it can restyle the rest');
  // Relative, so a sheet comes from the same build as app.css (docs/develop/api/README.md, "Website files").
  assert.doesNotMatch(app, /@import url\("\//, 'app.css imports its sheets by relative addresses');
  const imports = new Map([...app.matchAll(/@import url\("([^"/][^"]*)"\) layer\(([\w-]+)\);/g)].map((m) => [m[1], m[2]]));
  for (const [sheet, layer] of imports) assert.ok(order.includes(layer), `${sheet} goes in ${layer}, which isn’t in the order`);
  // Nothing but the order and the imports: a rule here would sit outside the layers.
  assert.equal(app.replace(/@layer [^;]+;|@import [^;]+;/g, '').trim(), '', 'app.css holds only the layer order and the imports');

  const found = sheets();
  assert.ok(found.includes('style.css') && found.includes('kit.css'), `the sheets were found: ${found.join(', ')}`);
  // The demo's sheet is linked by its own page only (web/demo/tools/build.js).
  for (const sheet of found.filter((f) => !f.startsWith('demo/'))) assert.ok(imports.has(sheet), `${sheet} isn’t imported into a layer by app.css`);
});
