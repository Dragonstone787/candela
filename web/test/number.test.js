import { test } from 'node:test';
import assert from 'node:assert/strict';
import { keepNumber, outOfRange, rangeText, readNumber, stepNumber, twoWays } from '../js/lib/number.js';

test('typed numbers: a point or a comma for decimals, groups, signs and units', () => {
  assert.equal(readNumber('21.5'), 21.5);
  assert.equal(readNumber('21,5'), 21.5);
  assert.equal(readNumber(' 40 °C ', { unit: '°C' }), 40);
  assert.equal(readNumber('40°C', { unit: '°C' }), 40);
  assert.equal(readNumber('50 %', { unit: '%' }), 50);
  assert.equal(readNumber('1,180 rpm', { unit: 'rpm' }), 1180, 'as the pages write rpm');
  assert.equal(readNumber('1,234.5'), 1234.5);
  assert.equal(readNumber('1.234,5'), 1234.5);
  assert.equal(readNumber('1,234,567'), 1234567);
  assert.equal(readNumber('1.234.567'), 1234567);
  assert.equal(readNumber('1 234'), 1234);
  assert.equal(readNumber('0,125', { decimal: ',' }), 0.125, 'a reader whose decimal mark is a comma');
  assert.equal(readNumber('1,500'), 1500, 'three digits after one comma group thousands');
  assert.equal(readNumber('1,500', { decimal: ',' }), 1.5);
  assert.equal(readNumber('−5'), -5, 'a minus sign');
  assert.equal(readNumber('-0.5'), -0.5);
  assert.equal(readNumber('.5'), 0.5);
  assert.equal(readNumber('5.'), 5);
  assert.equal(readNumber(''), null);
  assert.equal(readNumber('  '), null);
  assert.ok(Number.isNaN(readNumber('abc')));
  assert.ok(Number.isNaN(readNumber('-')));
  assert.ok(Number.isNaN(readNumber('4 2 °F', { unit: '°C' })));
});

test('a step goes to the grid of the step first, and stays in the range', () => {
  assert.equal(stepNumber(40, 1), 41);
  assert.equal(stepNumber(40, -1), 39);
  assert.equal(stepNumber(41.3, 1), 42, 'between two steps: the next one up');
  assert.equal(stepNumber(41.3, -1), 41, 'and the next one down');
  assert.equal(stepNumber(20, 1, { step: 5, min: 2 }), 22, 'the grid counts from the least');
  assert.equal(stepNumber(0.3, 1, { step: 0.1 }), 0.4, 'no 0.30000000000000004');
  assert.equal(stepNumber(0.7, -3, { step: 0.1 }), 0.4);
  assert.equal(stepNumber(119, 10, { max: 120 }), 120, 'a big step stops at the most');
  assert.equal(stepNumber(150, -1, { min: 0, max: 120 }), 120, 'from out of range: into the range');
  assert.equal(stepNumber(-5, 1, { min: 0, max: 120 }), 0);
});

test('a value kept in the range, rounded; out of range; the range in words', () => {
  assert.equal(keepNumber(150, { min: 0, max: 120 }), 120);
  assert.equal(keepNumber(-3, { min: 0 }), 0);
  assert.equal(keepNumber(21.55, { decimals: 1 }), 21.6);
  assert.equal(keepNumber(21.55), 21.55);
  assert.ok(outOfRange(121, 0, 120));
  assert.ok(outOfRange(-1, 0));
  assert.ok(!outOfRange(120, 0, 120));
  assert.ok(!outOfRange(5));
  assert.equal(rangeText(0, 120, '°C'), 'from 0 to 120 °C');
  assert.equal(rangeText(0, undefined, '%'), 'at least 0 %');
  assert.equal(rangeText(undefined, 2.5, 'V'), 'at most 2.5 V');
  assert.equal(rangeText(500, 3000), 'from 500 to 3000');
  assert.equal(rangeText(undefined, undefined), '');
});

test('text that reads two ways: one mark that is not the reader’s decimal mark, before three digits', () => {
  assert.ok(twoWays('1,500'), 'an English reader: 1500 or 1.5');
  assert.ok(twoWays('1.500', { decimal: ',' }), 'a German reader: 1.5 or 1500');
  assert.ok(twoWays('−1,250 °C', { unit: '°C' }));
  for (const [text, decimal] of [['1,500', ','], ['1.500', '.'], ['62,5', '.'], ['62.5', ','], ['1.234,5', ','], ['1,234.5', '.'], ['1234,567', '.'], ['15', '.'], ['', '.']]) {
    assert.ok(!twoWays(text, { decimal }), `${text} with ${decimal}`);
  }
});
