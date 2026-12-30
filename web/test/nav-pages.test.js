// The navigation's list of pages (js/shell/pages.js) and its optional page,
// Device capture: listed while its module is installed on the PC Candela runs
// on, at its mounted address, and then the item of that address.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { NAV, extraPages, mountCrumbs, navHref, navOf, navSections, navShows } from '../js/shell/pages.js';

const CAPTURE = '#/modules/extensions/capture';
const on = new Set(['capture']);

test('Device capture shows while its module is installed, on this PC only', () => {
  assert.deepEqual([...extraPages({ optional_modules: ['games', 'capture'] })], ['capture']);
  assert.deepEqual([...extraPages({ optional_modules: ['capture'], this_pc: true })], ['capture']);
  assert.deepEqual([...extraPages({ optional_modules: ['capture'], this_pc: false })], [], 'another computer');
  assert.deepEqual([...extraPages({ optional_modules: ['games'] })], []);
  assert.deepEqual([...extraPages(null)], []);
  assert.deepEqual([...extraPages({ optional_modules: 'capture' })], []);
});

test('it is last under System, without a G key and not in the tab bar; listed only while shown', () => {
  const capture = /** @type {import('../js/shell/pages.js').NavPage} */ (NAV.find((p) => p.name === 'capture'));
  assert.equal(capture.section, 'system');
  assert.equal(capture.key, '');
  assert.ok(!capture.tabBar && !capture.foot);
  const system = (/** @type {ReadonlySet<string>} */ extras) => navSections((p) => navShows(p, extras)).find((s) => s.section === 'system')?.pages.map((p) => p.name);
  assert.deepEqual(system(on), ['performance', 'monitor', 'osd', 'capture']);
  assert.deepEqual(system(new Set()), ['performance', 'monitor', 'osd']);
  assert.deepEqual(navSections().find((s) => s.section === 'system')?.pages.map((p) => p.name), ['performance', 'monitor', 'osd'], 'not by default');
  // No two pages share a G key.
  const keys = NAV.map((p) => p.key).filter(Boolean);
  assert.equal(new Set(keys).size, keys.length);
});

test('its address is its mount, and while it shows that address (and those under it) is its item, not Modules’; its page has no crumbs then', () => {
  assert.equal(navHref('capture'), CAPTURE);
  assert.equal(navHref('cooling'), '#/cooling');
  assert.equal(navOf(CAPTURE, on), 'capture');
  assert.equal(navOf(`${CAPTURE}/20261220-1`, on), 'capture');
  assert.equal(navOf(CAPTURE), 'modules');
  assert.equal(navOf(CAPTURE, new Set()), 'modules');
  assert.equal(navOf('#/modules/extensions', on), 'modules');
  assert.equal(navOf('#/modules/extensions/capturex', on), 'modules');
  assert.equal(navOf('#/capture', on), '', 'not a page of its own');
  assert.equal(navOf('', on), 'home');
  assert.deepEqual(mountCrumbs('capture', on), []);
  assert.deepEqual(mountCrumbs('capture').map((c) => c.href), ['#/modules']);
});
