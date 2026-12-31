// The credits of Settings › About and the notices in the repository name the same projects.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { CREDITS, partsOf } from '../js/lib/credits.js';

const root = new URL('../../', import.meta.url);
const notices = readFileSync(new URL('THIRD-PARTY-NOTICES.md', root), 'utf8');
const lcd = readFileSync(new URL('crates/candela-lcd/NOTICE', root), 'utf8');
const list = Object.values(CREDITS).flat();

/** Sections about no project whose work is in the packages, and those of several (their projects are looked for by address). */
const NOT_ONE = /^(Logitech LED Illumination SDK|SteelSeries GameSense|Howard Hinnant|ArduinoHidForWindows|Gradle Wrapper|Read for facts only|Bundled colour themes|Android, Firefox OS)/;

test('every project in the notices is in the credits', () => {
  const sections = notices.split(/^## /m).slice(1);
  assert.ok(sections.length > 30);
  for (const s of sections) {
    const title = s.slice(0, s.indexOf('\n'));
    if (NOT_ONE.test(title)) continue;
    const pages = [...s.matchAll(/<(https:\/\/[^>]+)>/g)].map((m) => m[1]);
    assert.ok(list.some((c) => pages.includes(c.url)), `“${title}” is missing from js/lib/credits.js`);
  }
  for (const url of [...lcd.matchAll(/\((https:\/\/github\.com\/[^)]+)\)/g)].map((m) => m[1])) {
    assert.ok(list.some((c) => c.url === url), `${url} is missing from js/lib/credits.js`);
  }
});

test('each credit once, with a licence and a page', () => {
  assert.equal(new Set(list.map((c) => c.name)).size, list.length);
  for (const c of list) {
    assert.match(c.url, /^https:\/\//, c.name);
    assert.ok(c.licence, c.name);
  }
});

test('the licence file’s parts, by their first lines', () => {
  const rule = '-'.repeat(79), group = '='.repeat(79);
  const all = ['Third-party software in Candela', '='.repeat(31), '', 'What this is.', '', rule, 'From NOTICE:', '', 'a', '---', 'b', group, 'Rust crates', group, '', rule, 'adler2 2.0.1 (MIT)', '', 'MIT License', ''].join('\n');
  assert.deepEqual(partsOf(all).map((p) => p.title), ['Third-party software in Candela', 'From NOTICE', 'adler2 2.0.1 (MIT)']);
  assert.match(partsOf(all)[1].text, /a\n---\nb$/);
  // A rule inside a licence text is set in by the script, so it doesn't end the part.
  const inside = partsOf(`${rule}\nring 0.17 (ISC)\n\nfirst\n ${rule}\nsecond`);
  assert.equal(inside.length, 1);
  assert.match(inside[0].text, /second$/);
});
