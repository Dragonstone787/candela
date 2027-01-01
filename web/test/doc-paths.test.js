// Comments in the website's code say why something is as it is by naming a page
// of the developer guide or the user guide, often with a heading ("Search"). Those
// pages are published: each one named, and each heading named after it, exists.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync } from 'node:fs';

const ROOT = new URL('../../', import.meta.url);
const WEB = new URL('../', import.meta.url);

/** The website's own files that may name a page: code, sheets and tests. @param {URL} dir @returns {URL[]} */
function files(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    if (e.isDirectory()) return ['node_modules', 'vendor', 'fixtures'].includes(e.name) ? [] : files(new URL(`${e.name}/`, dir));
    return /\.(js|css|html)$/.test(e.name) ? [new URL(e.name, dir)] : [];
  });
}

/** The headings of a Markdown page, as written. @param {string} path */
const headings = (path) => new Set([...readFileSync(new URL(path, ROOT), 'utf8').matchAll(/^#{1,6}\s+(.+?)\s*$/gm)].map((m) => m[1]));

test('every page of docs/develop/ and docs/guide/ that the website’s code names exists, with the heading named after it', () => {
  const bad = [];
  let named = 0;
  for (const url of files(WEB)) {
    const text = readFileSync(url, 'utf8');
    const where = url.pathname.slice(WEB.pathname.length);
    for (const m of text.matchAll(/docs\/(?:develop|guide)\/[\w./-]+?\.md(?:,\s*(?:\/\/\s*|\*\s*)?"([^"]+)")?/g)) {
      named++;
      const [whole, said] = m;
      // A heading the comment wraps over two lines.
      const heading = said?.replace(/\s*\n\s*(?:\/\/|\*)?\s*/g, ' ');
      const path = whole.slice(0, whole.indexOf('.md') + 3);
      if (!existsSync(new URL(path, ROOT))) bad.push(`${where}: ${path}`);
      else if (heading && !headings(path).has(heading)) bad.push(`${where}: ${path}, "${heading}"`);
    }
  }
  assert.ok(named > 60, `only ${named} found`);
  assert.deepEqual(bad, []);
});
