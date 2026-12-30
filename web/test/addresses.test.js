// The website's files load each other by relative addresses, so the modules and
// sheets of a page all come from the same build. The service serves its
// compiled-in files under an address of their build, which the browser keeps
// without asking again, and index.html (asked for every time) names that address
// (docs/develop/api/README.md, "Website files"). A file loaded by an absolute address would come
// from outside the build: asked for every time, and after an update from another
// version.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB = fileURLToPath(new URL('../', import.meta.url));

test('every module imports the others by relative addresses', () => {
  const absolute = [];
  let count = 0;
  for (const file of readdirSync(join(WEB, 'js'), { recursive: true, encoding: 'utf8' })) {
    if (!file.endsWith('.js')) continue;
    const text = readFileSync(join(WEB, 'js', file), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
    const specs = [
      ...[...text.matchAll(/^\s*(?:import|export)\b[^'"`;]*?\bfrom\s*['"]([^'"]+)['"]/gm)].map((m) => m[1]),
      ...[...text.matchAll(/^\s*import\s*['"]([^'"]+)['"]/gm)].map((m) => m[1]),
      ...[...text.matchAll(/\bimport\(\s*['"]([^'"]+)['"]\s*\)/g)].map((m) => m[1]),
    ];
    count += specs.length;
    for (const s of specs) if (!s.startsWith('./') && !s.startsWith('../')) absolute.push(`js/${file}: ${s}`);
  }
  assert.ok(count > 500, `only ${count} imports found`);
  assert.deepEqual(absolute, []);
});
