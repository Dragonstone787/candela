// The words a page shows of another area load with the page (language.js,
// PAGE_AREAS), or they stay English until a page of that area was opened: here for
// the places where a page shows another area's words.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { PAGE_AREAS } from '../js/language.js';

/** The areas a module's own words are in: its messages(...) and served(...) scopes. @param {string} file */
const areasOf = (file) => {
  const src = readFileSync(new URL(`../js/${file}`, import.meta.url), 'utf8');
  return [...new Set([...src.matchAll(/\b(?:messages|served)\(\s*['"]([a-z-]+)[.'"]/g)].map((m) => m[1]))];
};

test('a page loads the areas of the words of other pages it shows', () => {
  for (const [page, file] of [
    // Settings › Updates: the manufacturers' packages.
    ['settings', 'pages/module-makers.js'],
    // A graphics card's Cooling tab on Devices: why its fans can't be set.
    ['devices', 'lib/gpu-words.js'],
    // Profiles: the right-click menu and the name of the running profile's picture.
    ['profiles', 'pages/lighting-stage.js'],
  ]) {
    const areas = areasOf(file);
    assert.ok(areas.length, file);
    for (const area of areas) assert.ok(PAGE_AREAS[/** @type {keyof typeof PAGE_AREAS} */ (page)].includes(area), `${page} shows words of ${area} (${file})`);
  }
});
