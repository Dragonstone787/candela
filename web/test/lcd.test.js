import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bytesToBase64, cutBytes, fieldNames, fillTemplate, splitField, typeFirst, unitDecimals } from '../js/lib/lcd.js';
import { inferParam, mapBinding, testEventName } from '../js/lib/layers.js';

test('templates fill like the service fills them', () => {
  const v = { 'cpu.temp': 52.26, neg: -0.04 };
  assert.equal(fillTemplate('{cpu.temp:1} °C', v), '52.3 °C');
  assert.equal(fillTemplate('{cpu.temp}', v), '52');
  assert.equal(fillTemplate('{neg:1}', v), '0.0', 'no minus zero');
  assert.equal(fillTemplate('{{x}} {missing}', v), '{x} --');
  assert.equal(fillTemplate('open {', v), 'open {');
  assert.equal(fillTemplate(null, v), '');
  // Text values (the song playing) show as they are, decimals or not.
  const t = { 'media.title': 'Candlelight', 'media.artist': '' };
  assert.equal(fillTemplate('{media.title} – {media.artist:1}', t), 'Candlelight – ');
});

test('text is cut to bytes without splitting a character', () => {
  assert.equal(cutBytes('abc', 5), 'abc');
  assert.equal(cutBytes('°C°C', 5), '°C°');
  assert.equal(cutBytes('😀x', 3), '');
  assert.equal(unitDecimals('°C'), 1);
  assert.equal(unitDecimals('V'), 2);
  assert.equal(unitDecimals('rpm'), 0);
});

test('layout JSON reads with type and name first', () => {
  assert.deepEqual(Object.keys(typeFirst({ x: 1, name: 'n', type: 't' })), ['type', 'name', 'x']);
  assert.deepEqual(typeFirst([{ b: 1, type: 'ring' }]).map((e) => Object.keys(e)), [['type', 'b']]);
  assert.equal(bytesToBase64(new Uint8Array([104, 105])), 'aGk=');
});

test('reaction parameters, bindings and test events', () => {
  assert.equal(inferParam('duration_ms', 300).kind, 'number');
  assert.equal(inferParam('duration_ms', 300).unit, 'ms');
  assert.equal(inferParam('tint', '#ff0000').kind, 'color');
  assert.equal(inferParam('flag', true).kind, 'bool');
  assert.equal(inferParam('weird', { a: 1 }).kind, 'json');
  assert.equal(mapBinding({ input: [0, 100], output: [0, 1] }, 50), 0.5);
  assert.equal(mapBinding({ input: [0, 100], output: [0, 1] }, 150), 1);
  assert.equal(mapBinding({ input: [5, 5], output: [0, 1] }, 6), 1);
  assert.equal(testEventName('game.*'), 'game.test');
  assert.equal(testEventName('*'), 'test.event');
  assert.equal(testEventName('game.kill'), 'game.kill');
});

test('an exact sensor in a text: its name has colons of its own, only a number after the last / is its decimals', () => {
  const [pin, coolant] = ['sensor:wireview/20A1B2C3D4E5/pin1_current', 'sensor:nzxt_kraken:1e71:200e:ABC123/coolant'];
  assert.deepEqual([`${pin}:1`, pin, coolant, 'sensor:loose:2', 'sensor:loose', 'gpu.temp:1', 'time:24', 'x'].map(splitField),
    [[pin, '1'], [pin, ''], [coolant, ''], ['sensor:loose', '2'], ['sensor:loose', ''], ['gpu.temp', '1'], ['time', '24'], ['x', '']]);
  assert.equal(fillTemplate(`{${pin}:1} A · {${coolant}}`, { [pin]: 8.25, [coolant]: 31.4 }), '8.3 A · 31');
  assert.deepEqual(fieldNames(`{${pin}:1} A · {gpu.temp}`), [pin, 'gpu.temp']);
});
