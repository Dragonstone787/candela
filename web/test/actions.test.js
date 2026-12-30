import { test } from 'node:test';
import assert from 'node:assert/strict';
import { actionIcon, actionText, choiceAction, choiceText, chosen, commandOf, groupName, offeredName } from '../js/lib/actions.js';
import { ACTIONS } from './browser/keyboard-service.js';

const of = (/** @type {string} */ id) => {
  const found = ACTIONS.find((a) => a.id === id);
  assert.ok(found, `the service offers ${id}`);
  return found;
};
/** The sounds of a mixer, as the service offers them. */
const MUTE = { id: 'mixer_mute', group: 'sound', name: 'Mute or unmute a sound', needs: ['channel', 'mix'], choices: [
  { set: { channel: 'music', mix: 'both' }, label: 'Music' },
  { set: { channel: 'music', mix: 'monitor' }, label: 'Music' },
  { set: { channel: 'music', mix: 'stream' }, label: 'Music' },
] };
const PRESETS = { id: 'gpu_preset', group: 'graphics', name: 'Set a graphics card preset', needs: ['card', 'preset'], choices: [
  { set: { card: 'a', preset: 'default' }, label: 'Default', detail: 'RTX 4090' },
  { set: { card: 'b', preset: 'default' }, label: 'Default', detail: 'RX 7900' },
  { set: { card: 'b', preset: 'p1' }, label: 'Quiet games', detail: 'RX 7900' },
] };

test('an action in words, with what goes with it', () => {
  assert.equal(actionText({ action: 'lighting_toggle' }), 'Lighting on or off');
  assert.equal(actionText({ action: 'profile', name: 'Gaming' }, 'Gaming'), 'Profile: Gaming');
  assert.equal(actionText({ action: 'cooling', preset: 'quiet' }, 'Quiet'), 'Cooling: Quiet');
  assert.equal(actionText({ action: 'brightness', value: 30 }, '30 %'), 'Brightness 30 %');
  assert.equal(actionText({ action: 'mixer_mute', channel: 'music', mix: 'stream' }, 'Music'), 'Mute or unmute Music (only in the stream)');
  assert.equal(actionText({ action: 'volume', value: 0.3 }, '30 %'), 'Volume 30 %');
  assert.equal(actionText({ action: 'mute', on: true }, 'Off'), 'Sound: Off', 'muted');
});

test('an action this website doesn’t know has the service’s words', () => {
  assert.equal(actionText({ action: 'coffee' }, null, 'Make coffee'), 'Make coffee');
  assert.equal(actionText({ action: 'coffee', cup: 'big' }, 'big', 'Make coffee'), 'Make coffee');
  assert.equal(actionText({ action: 'coffee' }), 'coffee', 'or at least its id');
  assert.equal(actionText(null, null, 'Something gone'), 'Something gone');
  assert.equal(offeredName({ id: 'coffee', group: 'kitchen', name: 'Make coffee' }), 'Make coffee');
  assert.equal(groupName('kitchen'), 'kitchen');
  assert.equal(actionIcon('coffee'), 'bolt');
});

test('every action the service offers has words, a group and an icon here', () => {
  for (const a of ACTIONS) {
    assert.notEqual(actionText({ action: a.id }), a.id, a.id);
    assert.notEqual(groupName(a.group), a.group, a.group);
    assert.notEqual(actionIcon(a.id), 'bolt', a.id);
  }
});

test('a choice names its card only where there is more than one', () => {
  assert.equal(choiceText(PRESETS, PRESETS.choices[2]), 'Quiet games (RX 7900)');
  assert.equal(choiceText(PRESETS, PRESETS.choices[0]), 'Default (RTX 4090)');
  assert.equal(choiceText({ ...PRESETS, choices: [PRESETS.choices[0]] }, PRESETS.choices[0]), 'Default');
});

test('an action with a choice made says each thing once', () => {
  assert.equal(choiceAction(MUTE, MUTE.choices[2]), 'Mute or unmute Music (only in the stream)');
  assert.equal(choiceAction(PRESETS, PRESETS.choices[0]), 'Graphics card: Default (RTX 4090)');
  assert.equal(choiceAction(of('cooling'), { set: { preset: 'quiet' }, label: 'Quiet' }), 'Cooling: Quiet');
});

test('which choice an action has made; a sound muted for everyone may say so or not', () => {
  assert.equal(chosen(MUTE, { action: 'mixer_mute', channel: 'music' }), 0);
  assert.equal(chosen(MUTE, { action: 'mixer_mute', channel: 'music', mix: 'both' }), 0);
  assert.equal(chosen(MUTE, { action: 'mixer_mute', channel: 'music', mix: 'stream' }), 2);
  assert.equal(chosen(MUTE, { action: 'mixer_mute', channel: 'gone' }), -1);
});

test('the command that does the same, in quotes where a shell needs them', () => {
  assert.equal(commandOf(of('lighting_toggle')), 'candela do lighting_toggle');
  assert.equal(commandOf(of('brightness')), 'candela do brightness 50');
  assert.equal(commandOf(of('mute'), of('mute').choices?.[1]), 'candela do mute on');
  assert.equal(commandOf(MUTE, MUTE.choices[0]), 'candela do mixer_mute music');
  assert.equal(commandOf(MUTE, MUTE.choices[2]), 'candela do mixer_mute music stream');
  const profile = (/** @type {string} */ name) => commandOf({ id: 'profile', group: 'profiles', name: '', needs: ['name'] }, { set: { name }, label: name });
  assert.equal(profile('Gaming'), 'candela do profile Gaming');
  assert.equal(profile('Late "night" work'), `candela do profile 'Late "night" work'`);
});

test('a name in a command runs nothing', () => {
  const profile = (/** @type {string} */ name) => commandOf({ id: 'profile', group: 'profiles', name: '', needs: ['name'] }, { set: { name }, label: name });
  assert.equal(profile('$(reboot) `reboot` $HOME'), "candela do profile '$(reboot) `reboot` $HOME'");
  assert.equal(profile("it's; reboot"), "candela do profile 'it'\\''s; reboot'");
  assert.equal(profile('-- Quiet --'), "candela do profile -- '-- Quiet --'");
  assert.equal(profile('-h'), 'candela do profile -- -h');
  assert.equal(profile('two\nlines\u001b[2J'), 'candela do profile NAME', 'left to be typed');
});
