import test from 'node:test';
import assert from 'node:assert/strict';
import { hasPrivate, maskPrivate, splitPrivate, standIn } from '../js/lib/private.js';

test('a stand-in: as long, the separators kept, the same each time, nothing of the value', () => {
  const link = 'http://192.168.1.20:7733/pair?code=482913';
  const s = standIn(link);
  assert.equal(s.length, link.length);
  assert.match(s, /^\w{4}:\/\/\w{3}\.\w{3}\.\w\.\w\w:\w{4}\/\w+$/);
  assert.equal(standIn(link), s);
  assert.notEqual(s, link);
  assert.equal(standIn(''), '');
  // Random, not worked out from the value: two codes alike have nothing in common.
  assert.notEqual(standIn('aaaaaaaaaaaaaaaaaaaaaaaa'), standIn('aaaaaaaaaaaaaaaaaaaaaaab').slice(0, 24));
  assert.equal(standIn('x'.repeat(70000)).length, 70000);
});

/** @param {string} text @param {unknown[]} [secrets] */
const hidden = (text, secrets) => splitPrivate(text, secrets).filter((p) => p.kind).map((p) => `${p.kind}:${p.text}`);

test('addresses on the network are private, this PC’s own are not', () => {
  assert.deepEqual(hidden('Connected to 192.168.1.10:1883.'), ['address:192.168.1.10']);
  assert.deepEqual(hidden('http://10.0.0.7/json, then 172.16.4.9.'), ['address:10.0.0.7', 'address:172.16.4.9']);
  assert.deepEqual(hidden('[fe80::1a2b:3c4d]:7733 and 2001:db8:0:0:1:2:3:4'), ['address:fe80::1a2b:3c4d', 'address:2001:db8:0:0:1:2:3:4']);
  assert.deepEqual(hidden('::ffff:192.168.1.10'), ['address:192.168.1.10']);
  assert.deepEqual(hidden('WLED at a4:cf:12:de:ad:01'), ['address:a4:cf:12:de:ad:01']);
  for (const t of ['127.0.0.1:7733', '127.8.9.1', '0.0.0.0:7733', '[::1]:7733', '[::]:7733', 'http://localhost:8080/', 'gaming-pc.local:1883',
    'version 1.2.3.4', 'v1.2.3.4', 'driver 31.0.15.3623', 'Windows 10.0.26100.1', '1.2.3.4.5', '12:34:56', 'usb-0000:00:14.0-4.2:1.1', 'candela_daemon::devices', '0416:8040']) {
    assert.equal(hasPrivate(t), false, t);
  }
});

test('the user name in a path is private, the rest of the path is not', () => {
  assert.equal(maskPrivate('C:\\Users\\Joe Smith\\AppData\\Local\\Candela\\candela.log'), 'C:\\Users\\•••\\AppData\\Local\\Candela\\candela.log');
  assert.equal(maskPrivate('{"path": "C:\\\\Users\\\\joe\\\\x.log"}'), '{"path": "C:\\\\Users\\\\•••\\\\x.log"}');
  assert.equal(maskPrivate('/home/joe/.config/candela and /Users/joe'), '/home/•••/.config/candela and /Users/•••');
  assert.equal(maskPrivate('couldn’t read C:\\Users\\joe: denied'), 'couldn’t read C:\\Users\\•••: denied');
  for (const t of ['C:\\Users\\Public\\Documents', 'C:\\ProgramData\\Candela', '#/home/edit', '%USERPROFILE%\\Saved Games', '/usr/share/candela']) assert.equal(hasPrivate(t), false, t);
});

test('a device’s id: its serial number, not where it is plugged in', () => {
  assert.equal(maskPrivate('lianli_hub:0cf2:a102:6243168001'), 'lianli_hub:0cf2:a102:•••');
  assert.equal(maskPrivate('wled:a4cf12dead01'), 'wled:•••');
  assert.equal(maskPrivate('wiz:a8bb50112233'), 'wiz:•••');
  assert.equal(maskPrivate('openrgb:192.168.1.30:6742:serial-AB12'), 'openrgb:•••:6742:serial-•••');
  for (const t of ['nct:0416:8040:usb-0000:00:14.0-4.2:1.1', 'x:0416:8040:__hid_vid_0416_pid_8040', 'turing:1a86:5722:COM3', 'virtual:fans', 'ene:0:71']) assert.equal(hasPrivate(t), false, t);
});

test('what the caller names is private too, whatever its case; parts never overlap', () => {
  assert.deepEqual(hidden('http://192.168.1.20/push/x?token=AbC', ['abc', null, '']), ['address:192.168.1.20', 'secret:AbC']);
  const text = 'at 192.168.1.20 and 192.168.1.20';
  assert.equal(maskPrivate(text, ['192.168']), 'at ••• and •••');
  assert.equal(splitPrivate(text, ['192.168']).map((p) => p.text).join(''), text);
  assert.deepEqual(splitPrivate(''), []);
});
