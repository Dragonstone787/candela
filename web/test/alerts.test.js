import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  actionsText, calcFormula, calcKind, calcPreview, conditionText, CONDITIONS, countdownText, logWhat, nameToSave, noticeAlerts, orText,
  secondsText, titleOf, watchesChannels, watchesSignal,
} from '../js/lib/alerts.js';

const names = { 'aio.coolant_temp': 'Coolant', 'sensor:room': 'Room', 'cpu.temp': 'CPU', 'gpu.temp': 'GPU' };
const name = (s) => names[s] || s;

test('times in words and on a countdown', () => {
  assert.equal(secondsText(45), '45 s');
  assert.equal(secondsText(120), '2 min');
  assert.equal(secondsText(90), '1 min 30 s');
  assert.equal(secondsText(-3), '0 s');
  assert.equal(countdownText(45), '0:45');
  assert.equal(countdownText(600), '10:00');
  assert.equal(countdownText(59.2), '1:00');
  assert.equal(countdownText(null), '0:00');
  assert.equal(orText(['a', 'b', 'c']), 'a, b or c');
  assert.equal(orText(['a']), 'a');
});

test('calculated sensors in words', () => {
  assert.equal(calcFormula({ kind: 'difference', inputs: ['aio.coolant_temp', 'sensor:room'] }, name), 'Coolant − Room');
  assert.equal(calcFormula({ kind: 'offset', inputs: ['cpu.temp'], offset: -2.5 }, name), 'CPU − 2.5');
  assert.equal(calcFormula({ kind: 'offset', inputs: ['cpu.temp'], offset: 3 }, name), 'CPU + 3');
  assert.equal(calcFormula({ kind: 'moving_average', inputs: ['cpu.temp'], window_s: 30 }, name), 'CPU, average over 30 s');
  assert.equal(calcFormula({ kind: 'max', inputs: ['cpu.temp', 'gpu.temp'] }, name), 'Highest of CPU and GPU');
  assert.equal(calcFormula({ kind: 'average', inputs: ['cpu.temp', 'gpu.temp', 'aio.coolant_temp'] }, name), 'Average of CPU, GPU and Coolant');
  assert.equal(calcFormula({ kind: 'difference', inputs: [] }), '? − ?');
  assert.equal(calcKind('min').label, 'Lowest');
  assert.equal(calcKind('nope').value, 'difference');
});

test('a calculated sensor’s value before it is saved', () => {
  const values = { 'aio.coolant_temp': 34, 'sensor:room': 24, 'cpu.temp': 60, 'gpu.temp': 70 };
  const value = (s) => values[s];
  assert.equal(calcPreview({ kind: 'difference', inputs: ['aio.coolant_temp', 'sensor:room'] }, value), 10);
  assert.equal(calcPreview({ kind: 'offset', inputs: ['cpu.temp'], offset: -5 }, value), 55);
  assert.equal(calcPreview({ kind: 'max', inputs: ['cpu.temp', 'gpu.temp'] }, value), 70);
  assert.equal(calcPreview({ kind: 'min', inputs: ['cpu.temp', 'gpu.temp'] }, value), 60);
  assert.equal(calcPreview({ kind: 'average', inputs: ['cpu.temp', 'gpu.temp'] }, value), 65);
  assert.equal(calcPreview({ kind: 'moving_average', inputs: ['cpu.temp'], window_s: 30 }, value), 60);
  // A missing input makes no value, as in the service.
  assert.equal(calcPreview({ kind: 'max', inputs: ['cpu.temp', 'nope'] }, value), null);
  assert.equal(calcPreview({ kind: 'difference', inputs: ['cpu.temp'] }, value), null);
});

test('an alert Candela offers shows its name in the language, and keeps the saved one', () => {
  const r = { name: 'Drive too hot', title: 'Laufwerk zu heiß' };
  assert.equal(titleOf(r), 'Laufwerk zu heiß');
  assert.equal(titleOf({ name: 'Loop too warm' }), 'Loop too warm', 'from a service without titles');
  assert.equal(titleOf(null), '');
  assert.equal(nameToSave(r, 'Laufwerk zu heiß '), 'Drive too hot', 'unchanged');
  assert.equal(nameToSave(r, 'SSD heiß'), 'SSD heiß');
  assert.equal(nameToSave(null, ' Neu '), 'Neu');
});

test('alert rules in words', () => {
  const unit = '°C';
  assert.equal(conditionText({ when: 'above', signal: 'aio.coolant_temp', limit: 45, for_s: 10 }, { name, unit }), 'Coolant above 45 °C for 10 s');
  assert.equal(conditionText({ when: 'below', signal: 'loop.flow', limit: 0.5, for_s: 0 }), 'loop.flow below 0.5');
  assert.equal(conditionText({ when: 'above', signal: 'wireview.fault', limit: 0.5, for_s: 0 }), 'The WireView reports a fault');
  assert.equal(conditionText({ when: 'below', signal: 'battery.lowest', limit: 15, for_s: 60 }, { unit: '%' }), 'The battery of a wireless device below 15 % for 1 min');
  assert.equal(conditionText({ when: 'above', signal: 'gpu.pin_current_max', limit: 9.2, for_s: 5 }, { unit: 'A' }), 'A 12V pin of the graphics card above 9.2 A for 5 s');
  assert.equal(conditionText({ when: 'above', signal: 'gpu.pins_idle', limit: 0.5, for_s: 10 }), 'A 12V pin of the graphics card without current while the others carry much for 10 s');
  assert.equal(conditionText({ when: 'above', signal: 'disk.temp_load', limit: 100, for_s: 30 }, { unit: '%' }), 'A drive above 100 % of its temperature limit for 30 s');
  assert.equal(conditionText({ when: 'above', signal: 'disk.fault', limit: 0.5 }), 'A drive reports bad health');
  assert.equal(conditionText({ when: 'above', signal: 'disk.used', limit: 90 }, { unit: '%' }), 'A volume more than 90 % full');
  assert.equal(conditionText({ when: 'below', signal: 'gpu.pin_current_max', limit: 1 }, { name, unit: 'A' }), 'gpu.pin_current_max below 1 A');
  assert.equal(conditionText({ when: 'lost', signal: 'cpu.temp', for_s: 60 }, { name }), 'CPU has no value for 1 min');
  assert.equal(conditionText({ when: 'stalled', channels: [], for_s: 5 }), 'A fan or pump stops for 5 s');
  assert.equal(conditionText({ when: 'stalled', channels: [{ device: 'd', channel: 'pump' }, { device: 'd', channel: 'fan1' }], for_s: 5 }), 'pump or fan1 stops for 5 s');
  assert.equal(conditionText({ when: 'no_control', channels: [], for_s: 45 }), 'A fan or pump can’t be controlled for 45 s');
  assert.equal(conditionText({ when: 'no_control', channels: [{ device: 'd', channel: 'pump' }], for_s: 0 }), 'pump can’t be controlled');
  assert.equal(conditionText({ when: 'slower', channels: [], for_s: 0 }), 'A fan or pump runs slower than measured');
  assert.equal(conditionText({ when: 'slower', channels: [{ device: 'd', channel: 'fan1' }], for_s: 0 }), 'fan1 runs slower than measured');
  assert.equal(conditionText({ when: 'critical', for_s: 0 }), 'A part gets critically hot');
  assert.ok(watchesSignal('lost') && !watchesSignal('stalled') && !watchesSignal('no_control'));
  assert.ok(watchesChannels('stalled') && watchesChannels('no_control') && watchesChannels('slower') && !watchesChannels('critical'));
  // Every condition the editor offers has words of its own.
  for (const { value } of CONDITIONS) assert.notEqual(conditionText({ when: value, signal: 'x', limit: 1 }), value);
  assert.deepEqual(actionsText({ notify: true, profile: 'Silent', power: 'shutdown', countdown_s: 60 }), ['Notifies', 'Switches to “Silent”', 'Shuts down after 1 min']);
  assert.deepEqual(actionsText({ notify: false, power: 'suspend', countdown_s: 30 }), ['Sleeps after 30 s']);
  assert.deepEqual(actionsText({ notify: false, power: 'none' }), []);
  assert.equal(logWhat('cancelled'), 'Cancelled');
});

test('the alerts a notice shows', () => {
  const live = {
    active: [
      { id: 'a1', name: 'Pump', when: 'stalled', notify: true },
      { id: 'a2', name: 'Too hot', when: 'critical', notify: true, full_speed: true },
      { id: 'a3', name: 'Quiet', when: 'above', notify: false },
      { id: 'a4', name: 'Coolant', when: 'above', notify: true },
      { id: 'a5', name: 'Too hot without fans', when: 'critical', notify: true, full_speed: false },
    ],
    countdown: null,
  };
  // A critical temperature only while the overheating notice doesn't say it.
  assert.deepEqual(noticeAlerts(live).map((a) => a.id), ['a1', 'a4', 'a5']);
  assert.deepEqual(noticeAlerts(live, new Set(['a1'])).map((a) => a.id), ['a4', 'a5']);
  assert.deepEqual(noticeAlerts(null), []);
  assert.deepEqual(noticeAlerts({ active: 'x' }), []);
});
