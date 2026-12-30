import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isRoute, lightingView, MOUNTS, pageHref, parseHash, REDIRECTS } from '../js/lib/route.js';

const PAGES = ['home', 'devices', 'lighting', 'cooling', 'performance', 'osd', 'monitor', 'audio', 'keyboard', 'games', 'profiles', 'modules', 'capture', 'settings'];
const known = (name) => PAGES.includes(name);

test('addresses name a page and its parts', () => {
  assert.deepEqual(parseHash('#/devices/virtual%3Ahub/lighting', known), { name: 'devices', rest: ['virtual:hub', 'lighting'], canonical: null });
  assert.deepEqual(parseHash('#/settings', known), { name: 'settings', rest: [], canonical: null });
  assert.deepEqual(parseHash('#/devices/%E0%A4%A', known).rest, ['%E0%A4%A'], 'bad escapes stay as they are');
  assert.deepEqual(parseHash('#/cooling/', known), { name: 'cooling', rest: [], canonical: null }, 'a slash at the end changes nothing');
});

test('an address that names no page shows Home', () => {
  assert.deepEqual(parseHash('', known), { name: 'home', rest: [], canonical: null });
  assert.deepEqual(parseHash('#/', known), { name: 'home', rest: [], canonical: null });
  assert.deepEqual(parseHash('#/nowhere/x', known), { name: 'home', rest: [], canonical: null });
  assert.equal(parseHash('#/constructor', known).name, 'home', 'no inherited names');
  assert.equal(parseHash('#/toString', known).name, 'home');
});

test('pages under another page’s address', () => {
  assert.deepEqual(parseHash('#/modules/extensions/capture/c1', known), { name: 'capture', rest: ['c1'], canonical: null });
  assert.deepEqual(parseHash('#/modules/extensions', known), { name: 'modules', rest: ['extensions'], canonical: null });
  assert.deepEqual(parseHash('#/modules/sub-modules/installed', known), { name: 'modules', rest: ['sub-modules', 'installed'], canonical: null });
  assert.deepEqual(parseHash('#/modules/devices/installable', known), { name: 'modules', rest: ['devices', 'installable'], canonical: null });
  // The on-screen display is a page of its own, at its own address.
  assert.deepEqual(parseHash('#/osd/layers', known), { name: 'osd', rest: ['layers'], canonical: null });
  assert.equal(pageHref('osd'), '#/osd');
  assert.equal(pageHref('capture', 'a b'), '#/modules/extensions/capture/a%20b');
  assert.equal(pageHref('cooling'), '#/cooling');
  for (const [path, name] of Object.entries(MOUNTS)) assert.equal(pageHref(name), `#/${path}`);
});

test('every old address leads to its new place (ui-plan 3.4)', () => {
  const cases = {
    '#/fans': '#/cooling',
    '#/sensors': '#/monitor',
    '#/sensors/alerts': '#/monitor/alerts',
    '#/sensors/calculated': '#/monitor/calculated',
    // The on-screen display: a page of its own, no longer under Performance or Screens.
    '#/performance/osd': '#/osd',
    '#/screens/osd': '#/osd',
    '#/screens/osd/layers': '#/osd/layers',
    // Screens: in Devices, a screen's own address there (which takes one built
    // into a device to that device's Screen tab).
    '#/screens': '#/devices',
    '#/screens/hid%3A1': '#/devices/hid%3A1',
    '#/performance/gpu': '#/performance',
    '#/lighting/effects': '#/lighting',
    '#/capture': '#/modules/extensions/capture',
    '#/capture/c%201': '#/modules/extensions/capture/c%201',
    // Features, a tab of the Modules page once planned, was Extensions, with
    // Device capture under it (the tabs' own addresses are the page's to read:
    // test/module-places.test.js).
    '#/modules/features': '#/modules/extensions',
    '#/modules/features/found': '#/modules/extensions/found',
    '#/modules/features/capture': '#/modules/extensions/capture',
    '#/modules/features/capture/c1': '#/modules/extensions/capture/c1',
    '#/lcds': '#/devices',
    '#/canvas': '#/lighting/layout',
    '#/effects': '#/lighting',
    '#/adapters': '#/games',
    '#/adapters/x': '#/games/x',
    // The hotkeys: the Keybinds page's first tab.
    '#/settings/quick/hotkeys': '#/keyboard',
    // Settings › Sound: the Audio page's Lighting and screens, its rows with it.
    '#/settings/sound': '#/audio/lighting',
    '#/settings/sound/sound-sources': '#/audio/lighting/sound-sources',
    // Its Microphone effects card and its Wave Link card: the default microphone under the Audio page's Devices.
    '#/settings/sound/micfx': '#/audio/devices/input',
    '#/settings/sound/micfx-preset': '#/audio/devices/input',
    '#/settings/micfx-gain': '#/audio/devices/input',
    '#/settings/sound/wavelink-rearm': '#/audio/devices/input',
    // Modules › Effects, for a while: the Audio page's Devices, a device chosen by its id.
    '#/modules/effects': '#/audio/devices',
    '#/modules/effects/wave3': '#/audio/devices/wave3',
    '#/modules/effects/%7B0.0.1.00000000%7D.%7Babc%7D': '#/audio/devices/%7B0.0.1.00000000%7D.%7Babc%7D',
    '#/modules/devices/effects': '#/audio/devices',
    '#/modules/devices/effects/mic': '#/audio/devices/mic',
    '#/modules/features/effects': '#/audio/devices',
    // The Audio page's tabs before the Mixer (2026-12-18): Outputs and Inputs are Devices, Mixes the Mixer.
    '#/audio/outputs': '#/audio/devices/output',
    '#/audio/outputs/spk': '#/audio/devices/output/spk',
    '#/audio/inputs': '#/audio/devices/input',
    '#/audio/inputs/wave3': '#/audio/devices/input/wave3',
    '#/audio/mixes': '#/audio',
    '#/audio/mixer': '#/audio',
  };
  for (const [from, to] of Object.entries(cases)) {
    const got = parseHash(from, known);
    assert.equal(got.canonical, to, from);
    const again = parseHash(to, known);
    assert.equal(again.canonical, null, `${to} is not moved again`);
    assert.deepEqual({ name: got.name, rest: got.rest }, { name: again.name, rest: again.rest }, `${from} shows what ${to} shows`);
  }
  assert.equal(parseHash('#/sensors/alerts', known).name, 'monitor', 'a Windows notification’s link reaches Monitor › Alerts');
  assert.deepEqual(parseHash('#/sensors/alerts', known).rest, ['alerts']);
  assert.deepEqual(parseHash('#/capture/c%201', known), { name: 'capture', rest: ['c 1'], canonical: '#/modules/extensions/capture/c%201' });
  assert.equal(parseHash('#/lighting/layout', known).canonical, null, 'Arrange, Lighting’s second mode, keeps its address');
  assert.deepEqual(parseHash('#/modules/effects/%7B0.0.1.00000000%7D.%7Babc%7D', known).rest, ['devices', '{0.0.1.00000000}.{abc}'], 'a device’s id decoded');
  for (const stays of ['#/modules/library', '#/modules/brand/lian-li', '#/modules/installed', '#/modules/installable', '#/modules/found', '#/modules/devices', '#/modules/devices/installable', '#/modules/extensions', '#/modules/sub-modules', '#/modules/sub-modules/found', '#/modules/micfx', '#/modules/wavelink', '#/modules/corsair_dram', '#/modules/corsair_dram/new/ram',
    '#/audio', '#/audio/devices/wave3', '#/audio/profiles', '#/audio/lighting', '#/audio/lighting/sound-sources', '#/keyboard/keys', '#/keyboard/layouts', '#/keyboard/games', '#/keyboard/games/elite', '#/settings/quick', '#/settings/screen']) {
    assert.equal(parseHash(stays, known).canonical, null, `${stays} stays`);
  }
  // Settings' old addresses are its own to lead on (pages/settings.js, with their rows).
  for (const own of ['#/settings/screen', '#/settings/diagnostics', '#/settings/service', '#/settings/library']) {
    assert.deepEqual(parseHash(own, known), { name: 'settings', rest: own.split('/').slice(2), canonical: null }, `${own} is Settings' to lead on`);
  }
  for (const to of Object.values(REDIRECTS)) assert.equal(parseHash(`#/${to}`, known).canonical, null, `${to} is a new address`);
});

test('in-page anchors are not routes', () => {
  assert.ok(isRoute('#/devices'));
  assert.ok(isRoute(''));
  assert.ok(!isRoute('#main'));
});

test('Lighting: every address is one canvas, in Effects or Arrange, with what to select', () => {
  const view = (/** @type {string} */ hash) => lightingView(parseHash(hash, known).rest);
  assert.deepEqual(view('#/lighting'), { mode: 'effects', device: null, reaction: null });
  assert.deepEqual(view('#/lighting/effects'), { mode: 'effects', device: null, reaction: null }, 'the old Effects tab');
  assert.deepEqual(view('#/lighting/layout'), { mode: 'arrange', device: null, reaction: null });
  assert.deepEqual(view('#/lighting/layout/virtual%3Ahub'), { mode: 'arrange', device: 'virtual:hub', reaction: null });
  assert.deepEqual(view('#/lighting/reaction/wt.kill'), { mode: 'effects', device: null, reaction: 'wt.kill' });
  assert.deepEqual(view('#/canvas'), { mode: 'arrange', device: null, reaction: null }, 'the oldest address of the layout');
});
