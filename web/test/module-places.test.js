// What each kind of module is and where its Open leads (js/lib/hardware.js,
// MODULE_KINDS): every kind the service knows has its row; the page's
// addresses, the tabs' until 2026-12-22 among them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { MODULE_KINDS, drivesHardware, modulesHref, openOf, parseModulesRoute } from '../js/lib/hardware.js';
import { NAV } from '../js/shell/pages.js';

/**
 * Every kind of module the service lists (crates/candela-daemon/src/modules.rs,
 * `Protocol::kind`, and virtual_cable.rs's external module).
 */
const KINDS = ['lighting', 'screen', 'fans', 'settings', 'readings', 'sensor', 'game', 'mic_effect', 'tool', 'external'];

/**
 * The kinds modules.rs gives: the optional modules' own (`kind: "game"`) and
 * what `kind_of` says of a driver's module.
 */
function kindsInTheService() {
  const rs = readFileSync(new URL('../../crates/candela-daemon/src/modules.rs', import.meta.url), 'utf8');
  const own = [...rs.matchAll(/\bkind:\s*"(\w+)"/g)].map((m) => m[1]);
  const body = /fn kind_of\([^)]*\)[^{]*\{([\s\S]*?)\n\}/.exec(rs)?.[1] ?? '';
  const ofDrivers = [...body.matchAll(/"(\w+)"/g)].map((m) => m[1]);
  assert.ok(ofDrivers.length >= 5, 'kind_of found in modules.rs');
  const cable = readFileSync(new URL('../../crates/candela-daemon/src/virtual_cable.rs', import.meta.url), 'utf8');
  const external = [...cable.matchAll(/"kind":\s*"(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual(external, ['external'], 'the Virtual cable\'s kind found in virtual_cable.rs');
  return new Set([...own, ...ofDrivers, ...external]);
}

test('the kinds listed here are the service’s, and each has its row in the table', () => {
  assert.deepEqual([...kindsInTheService()].sort(), [...KINDS].sort(), 'a kind came or went in modules.rs: give it its row in MODULE_KINDS and list it here');
  assert.deepEqual(Object.keys(MODULE_KINDS).sort(), [...KINDS].sort(), 'a row for each kind the service has, and no other');
});

test('which modules drive hardware', () => {
  for (const kind of ['lighting', 'screen', 'fans', 'settings', 'readings', 'sensor']) assert.equal(drivesHardware({ id: 'x', kind }), true, kind);
  for (const kind of ['tool', 'game', 'mic_effect', 'external']) assert.equal(drivesHardware({ id: 'x', kind }), false, kind);
  // A kind the table lacks: by its devices. Names of the object's own prototype are no kinds.
  assert.equal(drivesHardware({ id: 'new_thing', kind: 'hologram', devices: [{ name: 'D' }] }), true);
  assert.equal(drivesHardware({ id: 'new_thing', kind: 'constructor' }), false);
  assert.equal(drivesHardware(null), false);
});

test('where Open leads', () => {
  const open = (/** @type {string} */ id, /** @type {string} */ kind) => openOf({ id, kind });
  assert.equal(open('war_thunder', 'game'), '#/games/wt');
  assert.equal(open('another_game', 'game'), '#/games');
  assert.equal(open('micfx', 'mic_effect'), '#/audio');
  assert.equal(open('wavelink', 'mic_effect'), '#/audio/devices/input');
  assert.equal(open('virtual_cable', 'external'), '#/audio');
  assert.equal(open('capture', 'tool'), '#/modules/extensions/capture');
  assert.equal(open('gpu_stability', 'tool'), '#/gpu-test');
  assert.equal(open('wireview', 'sensor'), '#/monitor');
  assert.equal(open('corsair_dram', 'lighting'), null, 'a device’s page is opened from the device');
  assert.equal(open('new_thing', 'hologram'), null);
  assert.equal(openOf(null), null);
  // Every page they lead to is in the navigation, or under Modules or Performance.
  for (const { open: to } of Object.values(MODULE_KINDS)) if (to) assert.ok(NAV.some((p) => `#/${p.name}` === to), to);
});

test('the page’s addresses', () => {
  assert.equal(modulesHref(null), '#/modules');
  assert.equal(modulesHref({ brand: 'lian-li' }), '#/modules/brand/lian-li');
  assert.equal(modulesHref({ module: 'lianli_wireless', more: ['new', '41'] }), '#/modules/lianli_wireless/new/41');
  assert.equal(modulesHref({ module: 'x', more: ['rule', '0cf2:a1f3'] }), '#/modules/x/rule/0cf2%3Aa1f3');
  for (const parts of [[], ['brand', 'lian-li'], ['micfx'], ['lianli_wireless', 'new', '41'], ['corsair_dram', 'custom']]) {
    const { sheet, old } = parseModulesRoute(parts);
    assert.equal(old, false);
    assert.equal(modulesHref(sheet), ['#/modules', ...parts].join('/'), 'there and back');
  }
  assert.equal(parseModulesRoute(['brand']).sheet, null);
});

test('the addresses of the tabs and of the library open the page, a module’s under a tab the module', () => {
  for (const parts of [['library'], ['library', 'x'], ['devices', 'library']]) assert.deepEqual(parseModulesRoute(parts), { sheet: null, old: true }, parts.join('/'));
  for (const tab of ['devices', 'extensions', 'sub-modules', 'installed', 'installable', 'found']) {
    assert.deepEqual(parseModulesRoute([tab]), { sheet: null, old: true }, tab);
    for (const filter of ['all', 'installed', 'installable', 'found']) assert.deepEqual(parseModulesRoute([tab, filter]), { sheet: null, old: true }, `${tab}/${filter}`);
  }
  assert.deepEqual(parseModulesRoute(['devices', 'corsair_dram', 'custom']), { sheet: { module: 'corsair_dram', more: ['custom'] }, old: true });
  assert.deepEqual(parseModulesRoute(['devices', 'installed', 'corsair_dram']), { sheet: { module: 'corsair_dram', more: [] }, old: true });
});
