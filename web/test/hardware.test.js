import { test } from 'node:test';
import assert from 'node:assert/strict';
import { hardwareSearch, parseUsbId } from '../js/lib/hardware.js';

// The UNI HUB's driver runs fans, so its module takes no device rules (it did once);
// the Aura controller's does.
const modules = [
  { id: 'lianli_uni_hub_slinf', name: 'Lian Li UNI HUB (SL-INF)', vendor: 'Lian Li', adds: ['channels'], devices: [
    { name: 'UNI HUB SL-INF', vendor: 'Lian Li', vid: '0cf2', pid: 'a102', tested: true, found: false, rule_like: false },
  ] },
  { id: 'asus_aura_usb', name: 'ASUS Aura (USB)', vendor: 'ASUS', adds: ['components', 'rules'], devices: [
    { name: 'Aura LED controller (motherboard)', vendor: 'ASUS', vid: '0b05', pid: '19af', tested: false, found: false, rule_like: true },
  ] },
  { id: 'lianli_aio', name: 'Lian Li AIO lighting', vendor: 'Lian Li', adds: [], devices: [
    { name: 'Galahad II LCD lighting', vendor: 'Lian Li', vid: '0416', pid: '7391', tested: false, found: true },
  ] },
  { id: 'capture', name: 'Device capture', kind: 'tool', devices: [] },
];

test('USB ids are read in the usual spellings', () => {
  assert.deepEqual(parseUsbId('0CF2:A102'), { vid: '0cf2', pid: 'a102' });
  assert.deepEqual(parseUsbId('0x0cf2 0xa102'), { vid: '0cf2', pid: 'a102' });
  assert.equal(parseUsbId('lian li'), null);
});

test('the search says supported, possibly supported or unknown, and the module', () => {
  const [hub] = hardwareSearch('uni hub', { modules });
  assert.equal(hub.verdict, 'supported');
  assert.equal(hub.reason, 'tested');
  assert.equal(hub.module.id, 'lianli_uni_hub_slinf');
  // Found on this PC first; untested devices are possibly supported.
  const lianli = hardwareSearch('lian li', { modules });
  assert.deepEqual(lianli.map((x) => [x.name, x.verdict]), [['Galahad II LCD lighting', 'possible'], ['UNI HUB SL-INF', 'supported']]);
  assert.equal(hardwareSearch('0cf2:a102', { modules })[0].name, 'UNI HUB SL-INF');
  // An unknown model of a maker whose module takes device rules.
  const [rev] = hardwareSearch('0b05:19f9', { modules });
  assert.equal(rev.verdict, 'possible');
  assert.ok(rev.family && rev.rule);
  assert.equal(rev.reason, 'version');
  // A module without rules only says it knows the maker: the fan hub's too.
  assert.equal(hardwareSearch('0416:9999', { modules })[0].verdict, 'unknown');
  const [hubRev] = hardwareSearch('0cf2:a1f9', { modules });
  assert.equal(hubRev.verdict, 'unknown');
  assert.ok(hubRev.family && !hubRev.rule);
  assert.deepEqual(hardwareSearch('1234:5678', { modules }), []);
  // Device rules here, and sensor sources.
  const rules = [{ id: 'r', name: 'Aura LED controller (rev. 3)', vendor: 'ASUS', usb: '0b05:19f3', like: '0b05:19af', module: 'asus_aura_usb' }];
  assert.equal(hardwareSearch('0b05:19f3', { modules, rules })[0].reason, 'rule');
  assert.equal(hardwareSearch('hwinfo', { sensors: [{ name: 'HWiNFO', vendor: 'REALiX' }] })[0].sensor, true);
  assert.deepEqual(hardwareSearch('x', { modules }), [], 'one letter finds nothing');
});

test('a device a driver leaves out is one row with why, by its id or its name, and no device rule', () => {
  const leftOut = [
    { vid: '0b05', pid: '1aaa', module: 'asus_aura_usb', name: 'Aura Mat', why: 'nobody knows whether the mat saves every colour' },
    { vid: '0b05', pid: '1aab', module: 'asus_aura_usb', name: null, why: 'an ASUS device updating its firmware' },
  ];
  const byId = hardwareSearch('0b05:1aaa', { modules, leftOut });
  assert.deepEqual(byId.map((x) => [x.name, x.verdict, x.why, !!x.family]), [['Aura Mat', 'left_out', 'nobody knows whether the mat saves every colour', false]]);
  assert.equal(byId[0].module.id, 'asus_aura_usb');
  assert.deepEqual(hardwareSearch('aura mat', { modules, leftOut }).map((x) => x.usb), ['0b05:1aaa']);
  assert.deepEqual(hardwareSearch('0b05:1aab', { modules, leftOut }).map((x) => [x.name, x.verdict]), [['0b05:1aab', 'left_out']]);
  assert.equal(hardwareSearch('0b05', { modules, leftOut }).some((x) => x.verdict === 'left_out'), false, 'a maker’s id alone lists none of them');
});
