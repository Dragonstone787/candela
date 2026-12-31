import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  fieldSize, formatBind, hexBytes, layoutProblems, lengthFromText, lengthList, newToken, parseBind, parseMagic,
  describeTemplate, pushUrlWithToken, switchType,
} from '../js/lib/adapters.js';

test('switching the source type keeps the rules and swaps the source fields', () => {
  const poll = { id: 'g', name: 'G', type: 'http_poll', url: 'http://127.0.0.1:8080/', interval_ms: 100, signals: [{ name: 'a', path: '/a' }] };
  const bin = switchType(poll, 'udp_binary');
  assert.deepEqual(bin, { id: 'g', name: 'G', type: 'udp_binary', signals: poll.signals, bind: '127.0.0.1:5300', layout: [{ name: 'value', offset: 0, type: 'f32le' }] });
  const json = switchType({ ...bin, bind: '0.0.0.0:6000', length: 324 }, 'udp_json');
  assert.equal(json.bind, '0.0.0.0:6000', 'both UDP types listen the same way');
  assert.equal('layout' in json || 'length' in json, false);
  assert.deepEqual(switchType(json, 'file'), { id: 'g', name: 'G', type: 'file', signals: poll.signals, path: '' });
  assert.equal(poll.type, 'http_poll', 'the original stays as it was');
  // A game's TCP stream: where to connect instead of where to listen.
  const tcp = switchType({ ...json, decode: ['/Data'] }, 'tcp_json');
  assert.deepEqual(tcp, { id: 'g', name: 'G', type: 'tcp_json', signals: poll.signals, decode: ['/Data'], connect: '127.0.0.1:49123' });
  assert.equal('packets' in switchType({ ...bin, packets: [] }, 'udp_json'), false);
  // Memory a game shares: a name instead of an address, the same table of values.
  const memory = switchType({ ...bin, interval_ms: 100 }, 'shared_memory');
  assert.deepEqual(memory, { id: 'g', name: 'G', type: 'shared_memory', signals: poll.signals, interval_ms: 100, layout: bin.layout, map: '' });
  assert.equal('map' in switchType(memory, 'udp_binary'), false);
  assert.deepEqual(switchType({ id: 'l', type: 'file', path: 'a.log', patterns: [], keep: ['me'] }, 'pipboy'), { id: 'l', type: 'pipboy', process: 'Fallout4.exe' });
});

test('where a UDP adapter listens', () => {
  assert.deepEqual(parseBind(5300), { port: 5300, all: false, host: null });
  assert.deepEqual(parseBind('5300'), { port: 5300, all: false, host: null });
  assert.deepEqual(parseBind('127.0.0.1:5300'), { port: 5300, all: false, host: null });
  assert.deepEqual(parseBind('0.0.0.0:4123'), { port: 4123, all: true, host: null });
  assert.deepEqual(parseBind('[::]:4123'), { port: 4123, all: true, host: null });
  assert.deepEqual(parseBind('192.168.1.5:4123'), { port: 4123, all: false, host: '192.168.1.5' });
  assert.deepEqual(parseBind(undefined), { port: null, all: false, host: null });
  assert.equal(formatBind(5300, false), '127.0.0.1:5300');
  assert.equal(formatBind(5300, true), '0.0.0.0:5300');
});

test('binary datagrams: sizes, magic bytes and the layout', () => {
  assert.equal(fieldSize('f32le'), 4);
  assert.equal(fieldSize('U16BE'), 2);
  assert.equal(fieldSize('f32'), 0);
  assert.deepEqual(lengthList(324), [324]);
  assert.deepEqual(lengthList([311, 331]), [311, 331]);
  assert.deepEqual(lengthList(undefined), []);
  assert.equal(lengthFromText('324'), 324);
  assert.deepEqual(lengthFromText('311, 331'), [311, 331]);
  assert.equal(lengthFromText('  '), undefined);
  assert.equal(lengthFromText('0'), null);
  assert.equal(lengthFromText('12 abc'), null);
  assert.deepEqual(parseMagic('e807'), { offset: 0, hex: 'e807' });
  assert.deepEqual(parseMagic({ offset: 6, hex: '06' }), { offset: 6, hex: '06' });
  assert.deepEqual(parseMagic(undefined), { offset: 0, hex: '' });
  assert.equal(hexBytes('CE FA'), 'cefa');
  assert.equal(hexBytes('abc'), null);
  assert.deepEqual(layoutProblems([{ name: 'rpm', offset: 16, type: 'f32le' }], [324]), []);
  assert.deepEqual(layoutProblems([
    { name: 'rpm', offset: 16, type: 'f32le' }, { name: 'rpm', offset: 20, type: 'f32le' },
    { name: '.x', offset: 0, type: 'u8' }, { name: 'gear', offset: 322, type: 'u32le' }, { name: 'y', offset: -1, type: 'nope' },
  ], [324, 311]), [
    'Value 2: the name rpm is used twice.',
    'Value 3: give it a name of letters, digits, _, - and . (not at the start or end).',
    'Value 4 (gear) ends at byte 326, past the end of a 311-byte datagram.',
    'Value 5: choose its type.',
    'Value 5: its offset must be a whole number of bytes from 0.',
  ]);
  assert.deepEqual(layoutProblems([]), ['Add at least one value.']);
});

test('push tokens', () => {
  const t = newToken();
  assert.match(t, /^[0-9a-f]{32}$/);
  assert.notEqual(newToken(), t);
  assert.equal(pushUrlWithToken('http://127.0.0.1:7733/api/adapters/cs2/push', 'ab12'), 'http://127.0.0.1:7733/api/adapters/cs2/push?token=ab12');
  assert.equal(pushUrlWithToken('http://x/push?a=1', 'ab'), 'http://x/push?a=1&token=ab');
  assert.equal(pushUrlWithToken('http://x/push', null), 'http://x/push');
});

test('a template’s text and the file it asks for, with the token and address filled in', () => {
  const desc = 'Counter-Strike 2 through its game state integration. Save the text below.\n\n"Candela"\n{\n  "uri" "http://127.0.0.1:7733/api/adapters/cs2/push"\n  "auth" { "token" "TOKEN" }\n}\n\n// more\n';
  const d = describeTemplate(desc, { token: 'ab12', pushUrl: 'http://127.0.0.1:7734/api/adapters/my_cs2/push' });
  assert.equal(d.intro, 'Counter-Strike 2 through its game state integration. Save the text below.');
  assert.equal(d.code, '"Candela"\n{\n  "uri" "http://127.0.0.1:7734/api/adapters/my_cs2/push"\n  "auth" { "token" "ab12" }\n}\n\n// more', 'the whole file, not only its first paragraph');
  assert.match(describeTemplate(desc).code, /"token" "TOKEN"/, 'unknown until the adapter is saved');
  assert.deepEqual(describeTemplate('Forza Horizon 5 through its Data Out telemetry.'), { intro: 'Forza Horizon 5 through its Data Out telemetry.', code: '' });
  assert.deepEqual(describeTemplate(undefined), { intro: '', code: '' });
});
