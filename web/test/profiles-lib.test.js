import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  AUTO_TAB, chooserOf, conditionsOf, daysOf, isRule, moveRule, nameIssue, profileHref, profilesRoute, ruleInEffect, ruleMark, savedRules,
  slotsOf, spanOf, stateOf, tileOrder, uniqueName,
} from '../js/lib/profiles.js';

// The fixture of the demo: four rules, the last one off.
const rules = [
  { enabled: true, process: 'cs2.exe', profile: 'Gaming', pause_devices: [] },
  { enabled: true, process: 'aces.exe', profile: 'War Thunder', pause_devices: [] },
  { enabled: true, process: 'obs64.exe', profile: 'Work', pause_devices: [] },
  { enabled: false, process: '', profile: 'Night', pause_devices: [], time: { from: '22:00', to: '07:00' } },
];
const names = ['Default', 'Gaming', 'Night', 'Quiet', 'War Thunder', 'Work'];

test('a profile has its own address, and one called "automatic" one that is not the rules’', () => {
  assert.equal(profileHref('Night'), '#/profiles/Night');
  assert.equal(profileHref('War Thunder'), '#/profiles/War%20Thunder');
  assert.equal(profileHref(AUTO_TAB), '#/profiles/profile/automatic');
  assert.deepEqual(profilesRoute([]), { name: '', rules: false });
  assert.deepEqual(profilesRoute(['automatic']), { name: '', rules: true });
  assert.deepEqual(profilesRoute(['profile', 'automatic']), { name: 'automatic', rules: false });
  assert.deepEqual(profilesRoute(['Night']), { name: 'Night', rules: false });
});

test('the running profile’s tile comes first, the others in the service’s order', () => {
  assert.deepEqual(tileOrder(names, 'Quiet'), ['Quiet', 'Default', 'Gaming', 'Night', 'War Thunder', 'Work']);
  assert.deepEqual(tileOrder(names, 'Gone'), names);
  assert.deepEqual(tileOrder(names, null), names);
});

test('a rule’s days and span', () => {
  assert.deepEqual(daysOf(null), { kind: 'every', days: [] });
  assert.deepEqual(daysOf({ days: ['fri', 'mon', 'tue', 'wed', 'thu'] }), { kind: 'weekdays', days: ['mon', 'tue', 'wed', 'thu', 'fri'] });
  assert.deepEqual(daysOf({ days: ['sun', 'sat'] }), { kind: 'weekends', days: ['sat', 'sun'] });
  assert.deepEqual(daysOf({ days: ['sat', 'fri', 'nope'] }), { kind: 'some', days: ['fri', 'sat'] });
  assert.deepEqual(daysOf({ days: ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'] }).kind, 'every');
  assert.equal(spanOf({ from: '22:00', to: '07:00' }), '22:00–07:00');
  assert.equal(spanOf(null), '');
});

test('the rule in effect: by auto_index when it is that rule, else the first that is, never for an alert', () => {
  const auto = { process: 'CS2', profile: 'Gaming', pause_devices: [], time: null };
  assert.ok(isRule(rules[0], auto), 'programs compare without case and .exe');
  assert.ok(!isRule({ ...rules[0], enabled: false }, auto), 'a rule that is off is in effect never');
  assert.equal(ruleInEffect(rules, { auto, autoIndex: 0 }), 0);
  assert.equal(ruleInEffect(rules, { auto, autoIndex: null }), 0);
  // Two rules the same: auto_index tells which.
  const twice = [rules[0], rules[1], rules[0]];
  assert.equal(ruleInEffect(twice, { auto, autoIndex: 2 }), 2);
  // An incomplete rule on the page isn't saved: auto_index counts the saved ones.
  const withNew = [{ enabled: true, process: '', profile: '' }, ...twice];
  assert.equal(ruleInEffect(withNew, { auto, autoIndex: 2 }), 3);
  // auto_index from before an edit, pointing at another rule: the first that is.
  assert.equal(ruleInEffect(twice, { auto, autoIndex: 1 }), 0);
  assert.equal(ruleInEffect(rules, { auto: { alert: 'Coolant', profile: 'Quiet' }, autoIndex: null }), -1);
  assert.equal(ruleInEffect(rules, { auto: null }), -1);
});

test('two rules that differ only in what else they wait for are two rules', () => {
  const stick = { usb: '044f:0402', name: 'Joystick' };
  const like = [
    { enabled: true, process: '', profile: 'Gaming', fullscreen_game: true },
    { enabled: true, process: '', profile: 'Gaming', microphone: true },
    { enabled: true, process: '', profile: 'Gaming', device: stick },
  ];
  assert.equal(ruleInEffect(like, { auto: { process: '', profile: 'Gaming', microphone: true }, autoIndex: null }), 1);
  assert.equal(ruleInEffect(like, { auto: { process: '', profile: 'Gaming', device: { usb: '044f:0402' } }, autoIndex: null }), 2, 'a device is its ids, whatever its name');
  assert.equal(ruleInEffect(like, { auto: { process: '', profile: 'Gaming' }, autoIndex: null }), -1);
});

test('what a rule waits for, and what of it is so now', () => {
  const rule = { process: 'dcs.exe', profile: 'A', fullscreen_game: true, microphone: true, device: { usb: '044f:0402', name: 'Joystick' } };
  assert.deepEqual(conditionsOf(rule, { running: (p) => p === 'dcs.exe', now: { fullscreen_game: false, microphone: null, devices: ['044f:0402'] } }), [
    { kind: 'process', text: 'dcs.exe', met: true },
    { kind: 'game', text: '', met: false },
    { kind: 'device', text: 'Joystick', met: true },
    { kind: 'microphone', text: '', met: false },
  ]);
  assert.deepEqual(conditionsOf(rule).map((c) => c.met), [false, false, false, false], 'not known is not so');
  assert.deepEqual(conditionsOf({ process: ' ', device: { usb: '' } }), []);
});

test('on another computer a rule says only that it waits for more, and is still found as the one in effect', () => {
  const rule = { process: 'dcs.exe', profile: 'A', enabled: true, private: true };
  assert.deepEqual(conditionsOf(rule, { running: () => true }), [
    { kind: 'process', text: 'dcs.exe', met: true },
    { kind: 'private', text: '', met: false },
  ]);
  assert.ok(isRule(rule, { process: 'dcs', profile: 'A', time: null, private: true }));
  assert.ok(!isRule({ ...rule, private: undefined }, { process: 'dcs', profile: 'A', time: null, private: true }), 'one that waits for the program alone is another');
});

test('a rule’s mark: now, waiting behind your choice, only pausing', () => {
  const auto = { process: 'cs2.exe', profile: 'Gaming', pause_devices: [], time: null };
  assert.equal(ruleMark(rules, 0, { active: 'Gaming', auto, autoIndex: 0 }, names), 'now');
  assert.equal(ruleMark(rules, 1, { active: 'Gaming', auto, autoIndex: 0 }, names), '');
  assert.equal(ruleMark(rules, 0, { active: 'Default', auto, autoIndex: 0 }, names), 'held');
  const pausing = [{ enabled: true, process: 'eac.exe', profile: '', pause_devices: ['hub'] }];
  assert.equal(ruleMark(pausing, 0, { active: 'Default', auto: { process: 'eac.exe', profile: '', pause_devices: ['hub'] }, autoIndex: 0 }, names), 'pauses');
});

test('what chooses a profile: the rule in effect, else its first that is on', () => {
  assert.equal(chooserOf(rules, 'Default', -1), null);
  assert.deepEqual(chooserOf(rules, 'Night', -1), { index: 3, rule: rules[3], count: 1, on: false });
  const two = [...rules, { enabled: true, process: 'bf.exe', profile: 'Gaming' }];
  assert.equal(chooserOf(two, 'Gaming', -1)?.index, 0);
  assert.equal(chooserOf(two, 'Gaming', 4)?.index, 4);
  assert.equal(chooserOf(two, 'Gaming', 4)?.count, 2);
});

test('why a profile runs, said once and the same everywhere', () => {
  const auto = { process: 'cs2.exe', profile: 'Gaming', pause_devices: [], time: null };
  assert.deepEqual(stateOf('Gaming', rules, { active: 'Gaming', selected: 'Default', auto, autoIndex: 0 }), { kind: 'running', by: 'rule', index: 0 });
  assert.deepEqual(stateOf('Default', rules, { active: 'Gaming', selected: 'Default', auto, autoIndex: 0 }), { kind: 'choice' });
  assert.deepEqual(stateOf('Quiet', rules, { active: 'Gaming', selected: 'Default', auto, autoIndex: 0 }), { kind: '' });
  // Run by hand while the rule applies: your choice over it.
  assert.deepEqual(stateOf('Quiet', rules, { active: 'Quiet', selected: 'Quiet', auto, autoIndex: 0 }), { kind: 'running', by: 'choice', index: 0 });
  assert.deepEqual(stateOf('Default', rules, { active: 'Default', selected: 'Default', auto: null }), { kind: 'running', by: '' });
  assert.deepEqual(stateOf('Quiet', rules, { active: 'Quiet', selected: 'Default', auto: { alert: 'Coolant', profile: 'Quiet' } }), { kind: 'running', by: 'alert', alert: 'Coolant' });
  // A rule that only pauses devices overrides no choice.
  assert.deepEqual(stateOf('Default', rules, { active: 'Default', selected: 'Default', auto: { process: 'eac.exe', profile: '', pause_devices: ['hub'] } }), { kind: 'running', by: '' });
});

test('a tile’s places come from the summary, layers top first', () => {
  assert.equal(slotsOf(undefined), null);
  const s = slotsOf({ layers: [{ name: 'Base' }, { name: 'Top' }], own_layers: [{ name: 'Mine' }], own_devices: 1, reactions: 2, fans: 3, gpu: '1', junk: true });
  assert.equal(s?.layers, 3);
  assert.deepEqual(s?.top.map((l) => l.name), ['Top', 'Base']);
  assert.deepEqual([s?.ownDevices, s?.reactions, s?.fans, s?.gpu], [1, 2, 3, 1]);
  assert.deepEqual(slotsOf({ fans: -2, gpu: 'x' }), { layers: 0, top: [], own: [], ownDevices: 0, reactions: 0, fans: 0, gpu: 0 });
});

test('only complete rules are saved, tidy', () => {
  const page = [{ process: ' cs2.exe ', profile: 'Gaming' }, { process: '', profile: '' }, { process: '', profile: 'Night', time: { from: '22:00', to: '' } }, { process: 'eac.exe', profile: '', pause_devices: ['hub'] }];
  assert.deepEqual(savedRules(page), [
    { process: 'cs2.exe', profile: 'Gaming', pause_devices: [], enabled: true },
    { process: 'eac.exe', profile: '', pause_devices: ['hub'], enabled: true },
  ]);
});

test('rules move to a place', () => {
  assert.deepEqual(moveRule(['a', 'b', 'c'], 2, 0), ['c', 'a', 'b']);
  assert.deepEqual(moveRule(['a', 'b', 'c'], 0, 1), ['b', 'a', 'c']);
  const same = ['a'];
  assert.equal(moveRule(same, 0, 3), same);
});

test('new names: none, too long or taken are refused; a rename may keep its own', () => {
  assert.equal(nameIssue('  ', names), 'empty');
  assert.equal(nameIssue('x'.repeat(65), names), 'long');
  assert.equal(nameIssue('é'.repeat(64), names), null, 'characters, not bytes');
  assert.equal(nameIssue('Night', names), 'taken');
  assert.equal(nameIssue(' Night ', names, 'Night'), null);
  assert.equal(nameIssue('night', names, 'Night'), null, 'a change of case is a rename');
  assert.equal(uniqueName('Night', names), 'Night 2');
  assert.equal(uniqueName('Fresh', names), 'Fresh');
});
