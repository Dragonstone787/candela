import { afterEach, test } from 'node:test';
import assert from 'node:assert/strict';
import {
  decimalsFor, fieldNum, fmtAgo, fmtFixed, fmtNum, fmtPct, fmtRpm, fmtTemp, fmtUptime, fmtValue, humanize, jsonErrorText,
  ledsText, listText, numberSame, plural, sensorHardware, sentenceCase, servedValue,
} from '../js/lib/format.js';
import { setLanguage } from '../js/lib/i18n.js';
import { decimalMark, numberText, readNumber } from '../js/lib/number.js';

afterEach(() => setLanguage('en', {}));

test('numbers have the decimal mark of the language on show; the value of a number field keeps its point', () => {
  assert.deepEqual([fmtNum(1.5), fmtFixed(1.5, 2), fmtValue(1.2345, 'V'), fieldNum(1.5)], ['1.5', '1.50', '1.234', '1.5']);
  for (const lang of ['de', 'fr', 'es', 'pt-BR']) {
    setLanguage(lang, {});
    assert.deepEqual([fmtNum(1.5), fmtFixed(1.5, 2), fmtValue(1.2345, 'V'), fieldNum(1.5)], ['1,5', '1,50', '1,234', '1.5'], lang);
    assert.equal(numberText(0.5, 'V'), '0,5 V');
    assert.deepEqual([servedValue('29.6 °C'), servedValue('60 °C'), servedValue('v1.2')], ['29,6 °C', '60 °C', 'v1.2']);
    assert.equal(decimalMark(), ',');
    assert.equal(readNumber('1,500', { decimal: decimalMark() }), 1.5);
    assert.equal(readNumber(fmtNum(1.5), { decimal: decimalMark() }), 1.5);
  }
});

test('numbers for inputs and readings', () => {
  assert.equal(decimalsFor(0.01), 2);
  assert.equal(decimalsFor(1), 0);
  assert.equal(fmtNum(1.5000001), '1.5');
  assert.equal(fmtNum(NaN), '');
  assert.equal(fmtValue(1180.4, 'RPM'), '1180');
  assert.equal(fmtValue(1.2345, 'V'), '1.234');
  assert.equal(fmtValue(52.26, '°C'), '52.3');
  assert.equal(fmtValue(3), '3');
  assert.equal(fmtValue(0, '', 'other'), '0', 'a drive’s health warning');
  assert.equal(fmtValue(0.97, '', 'other'), '0.97');
  assert.equal(fmtValue(null), '–');
  assert.equal(fmtRpm(1180.4), '1,180 rpm');
  assert.equal(fmtPct(45.6), '46 %');
  assert.equal(fmtTemp(undefined), '– °C');
  assert.equal(ledsText(1), '1 LED');
  assert.equal(ledsText(1200), '1,200 LEDs');
});

test('words', () => {
  assert.equal(humanize('fan_speed'), 'Fan speed');
  assert.equal(plural(1, 'fan'), '1 fan');
  assert.equal(plural(2, 'fan'), '2 fans');
  assert.equal(listText([]), '');
  assert.equal(listText(['a']), 'a');
  assert.equal(listText(['a', 'b']), 'a and b');
  assert.equal(listText(['a', 'b', 'c']), 'a, b and c');
  assert.equal(sentenceCase('the curve'), 'The curve');
  assert.equal(sentenceCase(''), '');
});

test('times', () => {
  assert.equal(fmtAgo(1), 'just now');
  assert.equal(fmtAgo(12), '12 s ago');
  assert.equal(fmtAgo(180), '3 min ago');
  assert.equal(fmtUptime(3 * 86400 + 4 * 3600), '3 d 4 h');
  assert.equal(fmtUptime(125), '2 min');
  assert.equal(fmtUptime(-5), '0 s');
});

test('JSON errors say where', () => {
  const text = '{\n  "a": 1,\n  oops\n}';
  let err;
  try { JSON.parse(text); } catch (e) { err = e; }
  const info = jsonErrorText(err, text);
  assert.equal(info.line, 3);
  assert.match(info.text, /^Line 3, column \d+: /);
  // The text the browser quotes stays out: it may be part of a token.
  for (const bad of ['{"token": SECRETabcdef}', 'SECRET']) {
    try { JSON.parse(bad); } catch (e) { err = e; }
    assert.equal(jsonErrorText(err, bad).text, "Unexpected token 'S'");
  }
  assert.equal(jsonErrorText(new Error('JSON Parse error: Unexpected identifier "SECRETabcdef"'), '').text, 'Unexpected identifier');
  assert.deepEqual(jsonErrorText(new Error('plain'), ''), { text: 'plain', line: undefined });
});

test('two of one model are numbered, in the list’s order', () => {
  assert.deepEqual(numberSame(['RTX 3090', 'Demo', 'RTX 3090', 'RTX 3090']), ['RTX 3090 #1', 'Demo', 'RTX 3090 #2', 'RTX 3090 #3']);
  assert.deepEqual(numberSame(['A', 'B']), ['A', 'B']);
});

test('sensor readings of two cards of one model are two pieces of hardware', () => {
  const r = (/** @type {string} */ hardware, /** @type {string} */ id, /** @type {string} */ label, kind = 'temperature') => ({ hardware, id, label, kind });
  const readings = [
    r('RTX 3090', 'nvml/pci-0-27-0/temp', 'GPU core'), r('RTX 3090', 'nvml/pci-0-28-0/temp', 'GPU core'),
    r('RTX 3090', 'nvml/pci-0-27-0/load', 'GPU core', 'load'),
    // One piece from two places with different readings stays one.
    r('System memory', 'system/mem/used', 'Used', 'data'), r('System memory', 'system/swap/used', 'Swap used', 'data'),
  ];
  assert.deepEqual(sensorHardware(readings).map((x) => x.name), ['RTX 3090 #1', 'RTX 3090 #2', 'RTX 3090 #1', 'System memory', 'System memory']);
  const keys = sensorHardware(readings).map((x) => x.key);
  assert.equal(keys[0], keys[2]);
  assert.notEqual(keys[0], keys[1]);
  assert.equal(keys[3], keys[4]);
});

test('a reading that carries its part is in that part (docs/develop/api/sensors.md, Parts)', () => {
  const part = { key: 'gpu:pci-1-0-0', name: 'ROG Astral RTX 5090 OC', kind: 'graphics_card', source: 'WireView', group: 'wireview/X' };
  assert.deepEqual(sensorHardware([
    { id: 'wireview/X/power', hardware: 'WireView Pro II', label: 'Power', part },
    { id: 'nvml/pci-1-0-0/temp', hardware: 'NVIDIA GeForce RTX 5090', label: 'GPU core', part: { ...part, source: 'NVML', group: 'nvml/pci-1-0-0' } },
    { id: 'system/mem/used', hardware: 'System memory', label: 'Used' },
  ]), [{ key: 'gpu:pci-1-0-0', name: 'ROG Astral RTX 5090 OC' }, { key: 'gpu:pci-1-0-0', name: 'ROG Astral RTX 5090 OC' }, { key: 'System memory', name: 'System memory' }]);
});
