import { test } from 'node:test';
import assert from 'node:assert/strict';
import { brokerProblem, choiceGroups, choiceLabel, linkStatusText, mqttPatch, withName } from '../js/lib/quick.js';

test('values to show come in their groups and with names for people', () => {
  const choices = [
    { name: 'coolant', label: 'Coolant', group: 'Common', unit: '°C', text: '31.5 °C' },
    { name: 'cpu.temp', label: 'CPU', group: 'Common', unit: '°C', text: '54 °C' },
    { name: 'sensor:hwmon/k10temp/Tctl', label: 'Tctl', group: 'AMD Ryzen 9 7950X', unit: '°C', text: '54 °C' },
    { name: 'gpu.power', label: 'GPU power', group: 'Common', unit: 'W', text: '120 W' },
    null,
  ];
  const groups = choiceGroups(/** @type {any} */ (choices));
  assert.deepEqual(groups.map(([g, items]) => [g, items.length]), [['Common', 3], ['AMD Ryzen 9 7950X', 1]]);
  assert.equal(choiceLabel(choices, 'cpu.temp'), 'CPU temperature');
  assert.equal(choiceLabel(choices, 'gpu.power'), 'GPU power');
  assert.equal(choiceLabel(choices, 'sensor:hwmon/k10temp/Tctl'), 'Tctl (AMD Ryzen 9 7950X)');
  // Not there (yet): a known name, else the signal's own.
  assert.equal(choiceLabel([], 'gpu.load'), 'GPU load');
  assert.equal(choiceLabel([], 'game.fps'), 'game.fps');
  assert.deepEqual(withName(['cpu.temp', 'gpu.temp'], 'cpu.temp', 6), ['gpu.temp', 'cpu.temp']);
  assert.deepEqual(withName(['a', 'b'], 'c', 2), ['a', 'b']);
});

test('values of two cards of one model are in two numbered groups', () => {
  const choices = [
    { name: 'cpu.temp', label: 'CPU', group: 'Common', unit: '°C' },
    { name: 'sensor:nvml/pci-0-27-0/power', label: 'Board power', group: 'RTX 3090', unit: 'W' },
    { name: 'sensor:nvml/pci-0-28-0/power', label: 'Board power', group: 'RTX 3090', unit: 'W' },
  ];
  assert.deepEqual(choiceGroups(choices).map(([g, items]) => [g, items.length]), [['Common', 1], ['RTX 3090 #1', 1], ['RTX 3090 #2', 1]]);
  assert.equal(choiceLabel(choices, 'sensor:nvml/pci-0-28-0/power'), 'Board power (RTX 3090 #2)');
});

test('broker addresses are checked as the service checks them', () => {
  assert.equal(brokerProblem(''), null);
  assert.equal(brokerProblem('192.168.1.10'), null);
  assert.equal(brokerProblem('homeassistant.local'), null);
  assert.equal(brokerProblem('fe80::1'), null);
  assert.match(String(brokerProblem('mqtt://192.168.1.10')), /without mqtt/);
  assert.match(String(brokerProblem('user@broker')), /name or address/);
  assert.match(String(brokerProblem('broker.local:1883')), /port/);
});

test('the link’s state in words', () => {
  const on = { enabled: true, host: '192.168.1.10', port: 1883 };
  assert.deepEqual(linkStatusText({ state: 'connected' }, on), { badge: 'Connected', kind: 'ok', text: 'Connected' });
  assert.equal(linkStatusText({ state: 'connecting' }, on).kind, 'warn');
  const err = linkStatusText({ state: 'error', error: 'the broker refused the user name or password', retry_s: 8 }, on);
  assert.equal(err.text, 'The broker refused the user name or password. Trying again in 8 s.');
  assert.equal(linkStatusText({ state: 'off' }, { enabled: false }).text, 'Home Assistant doesn’t see this PC.');
  assert.equal(linkStatusText(null, { enabled: false }).badge, 'Off');
});

test('only what changed is sent, and the password only when typed', () => {
  const saved = { enabled: false, host: '', port: 1883, username: '', password_set: true, control: { lighting: true, cooling: false }, sensors: ['cpu.temp'], status: { state: 'off' } };
  const draft = structuredClone(saved);
  assert.deepEqual(mqttPatch(saved, draft), {});
  draft.host = 'broker.local';
  draft.control.cooling = true;
  assert.deepEqual(mqttPatch(saved, draft), { host: 'broker.local', control: { lighting: true, cooling: true } });
  draft.password = '';
  assert.deepEqual(mqttPatch(saved, draft).password, '');
});
