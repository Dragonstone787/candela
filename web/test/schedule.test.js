import { afterEach, test } from 'node:test';
import assert from 'node:assert/strict';
import {
  autoReason, autoShort, autoUntil, cleanRule, clockMinutes, dayId, daysText, ruleIssue, windowText,
} from '../js/lib/schedule.js';
import { setLanguage } from '../js/lib/i18n.js';

afterEach(() => setLanguage('en'));

test('times and days as the service takes them', () => {
  assert.equal(clockMinutes('18:30'), 1110);
  assert.equal(clockMinutes('7:05'), 425);
  assert.equal(clockMinutes('24:00'), null);
  assert.equal(clockMinutes('18.30'), null);
  assert.equal(dayId('Friday'), 'fri');
  assert.equal(dayId('SAT'), 'sat');
  assert.equal(dayId('someday'), null);
});

test('windows in words', () => {
  assert.equal(daysText([]), 'every day');
  assert.equal(daysText(['sat', 'sun']), 'at weekends');
  assert.equal(daysText(['fri', 'mon', 'tue', 'wed', 'thu']), 'on weekdays');
  assert.equal(daysText(['sat', 'fri']), 'on Fri and Sat');
  assert.equal(windowText({ from: '18:00', to: '23:00' }), 'between 18:00 and 23:00 every day');
  assert.equal(windowText({ from: '22:00', to: '07:00', days: ['fri', 'sat'] }), 'between 22:00 and 07:00 on Fri and Sat (over midnight)');
  assert.equal(windowText({ from: '08:00', to: '08:00', days: ['mon'] }), 'for a whole day from 08:00 on Mon');
});

test('why a rule applies, also without a program', () => {
  assert.equal(autoReason({ process: 'aces.exe', profile: 'War Thunder' }), 'aces.exe is running');
  assert.equal(autoReason({ process: '', profile: 'Night', time: { from: '22:00', to: '07:00' } }), 'it is between 22:00 and 07:00 every day (over midnight)');
  assert.equal(autoReason({ process: 'aces.exe', time: { from: '18:00', to: '23:00', days: ['sat'] } }), 'aces.exe is running between 18:00 and 23:00 on Sat');
  assert.equal(autoShort({ process: '', time: { from: '22:00', to: '07:00' } }), '22:00–07:00');
  assert.equal(autoShort({ process: 'aces.exe' }), 'aces.exe');
  assert.equal(autoUntil({ process: 'aces.exe' }), 'aces.exe exits');
  assert.equal(autoUntil({ process: '', time: { from: '22:00', to: '07:00' } }), 'it is 07:00');
  assert.equal(autoUntil({ process: 'aces.exe', time: { from: '22:00', to: '07:00' } }), 'the rule no longer applies');
  assert.equal(autoReason({ process: '', time: { from: '00:00', to: '00:00' } }), 'the rule for a whole day from 00:00 every day applies');
  // An alert that switches the profile while it lasts.
  const alert = { process: '', time: null, profile: 'Silent', alert: 'Coolant too warm' };
  assert.equal(autoReason(alert), 'the alert “Coolant too warm” is on');
  assert.equal(autoShort(alert), 'alert “Coolant too warm”');
  assert.equal(autoUntil(alert), 'the alert ends');
  assert.equal(autoUntil({ process: '', time: { from: '00:00', to: '00:00' } }), 'the rule no longer applies', 'a whole day has no end of its own');
});

test('why a rule applies: a full-screen game, a device, the microphone, joined', () => {
  const stick = { usb: '044f:0402', name: 'Joystick' };
  assert.equal(autoReason({ process: '', fullscreen_game: true, profile: 'Gaming' }), 'a game fills the screen');
  assert.equal(autoReason({ process: '', device: stick }), 'Joystick is plugged in');
  assert.equal(autoReason({ process: '', device: { usb: '044f:0402' } }), '044f:0402 is plugged in');
  assert.equal(autoReason({ process: 'dcs.exe', device: stick, microphone: true }), 'dcs.exe is running, Joystick is plugged in, and the microphone is in use');
  assert.equal(autoReason({ process: '', microphone: true, time: { from: '18:00', to: '23:00' } }), 'the microphone is in use between 18:00 and 23:00 every day');
  assert.equal(autoShort({ process: '', fullscreen_game: true, microphone: true }), 'full-screen game, microphone');
  assert.equal(autoShort({ process: 'dcs.exe', device: stick, time: { from: '18:00', to: '23:00' } }), 'dcs.exe, Joystick, 18:00–23:00');
  assert.equal(autoUntil({ process: '', fullscreen_game: true }), 'the rule no longer applies');
  assert.equal(autoUntil({ process: 'dcs.exe', device: stick }), 'the rule no longer applies', 'the device going ends it too');
});

test('why a rule applies, in the language on show', () => {
  const words = {
    everyDay: 'jeden Tag', onDays: 'am {days}', between: '{days} zwischen {from} und {to}', running: '{process} läuft', microphone: 'das Mikrofon benutzt wird', whyTime: '{why}, {time}',
  };
  setLanguage('de', { 'shell.rule': words });
  assert.equal(autoReason({ process: 'a.exe', microphone: true, time: { from: '18:00', to: '23:00' } }), 'a.exe läuft und das Mikrofon benutzt wird, jeden Tag zwischen 18:00 und 23:00');
  assert.equal(windowText({ from: '18:00', to: '23:00', days: ['fri', 'sat'] }), 'am Fr und Sa zwischen 18:00 und 23:00');
});

test('a rule needs something to wait for, and a profile or devices to pause', () => {
  assert.equal(ruleIssue({ process: 'aces.exe', profile: 'A' }), null);
  assert.equal(ruleIssue({ process: '', profile: 'A', time: { from: '22:00', to: '07:00' } }), null);
  assert.equal(ruleIssue({ process: ' .exe ', profile: 'A' }), 'empty');
  assert.equal(ruleIssue({ process: '', profile: 'A', time: { from: '22:00', to: '' } }), 'time');
  assert.equal(ruleIssue({ process: 'x.exe', profile: '' }), 'profile');
  assert.equal(ruleIssue({ process: 'x.exe', profile: '', pause_devices: ['hub'] }), null, 'a rule may only pause devices');
  assert.equal(ruleIssue({ process: '', fullscreen_game: true, profile: 'A' }), null);
  assert.equal(ruleIssue({ process: '', device: { usb: '044f:0402' }, profile: 'A' }), null);
  assert.equal(ruleIssue({ process: '', microphone: true, profile: '' }), 'profile');
  assert.equal(ruleIssue({ process: '', fullscreen_game: false, device: { usb: '' }, profile: 'A' }), 'empty');
});

test('rules are saved tidy', () => {
  assert.deepEqual(cleanRule({ process: ' aces.exe ', profile: 'A', pause_devices: ['x'] }), { process: 'aces.exe', profile: 'A', pause_devices: ['x'], enabled: true });
  assert.deepEqual(cleanRule({ enabled: false, process: '', profile: 'N', time: { from: '22:00', to: '07:00', days: ['Saturday', 'fri', 'nope', 'fri'] } }).time, { from: '22:00', to: '07:00', days: ['fri', 'sat'] });
  assert.deepEqual(cleanRule({ profile: 'N', time: { from: '1:00', to: '2:00', days: ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'] } }).time, { from: '1:00', to: '2:00' }, 'every day needs no days');
  assert.equal('time' in cleanRule({ process: 'a', profile: 'b', time: null }), false);
  // Whether the program is a game: kept with a program only.
  assert.equal(cleanRule({ process: 'a', profile: 'b', game: false }).game, false);
  assert.equal('game' in cleanRule({ process: '', profile: 'b', time: { from: '1:00', to: '2:00' }, game: true }), false);
  assert.equal('game' in cleanRule({ process: 'a', profile: 'b', game: null }), false);
  // The other conditions only when set, so a rule without them stays as it always was.
  assert.deepEqual(cleanRule({ process: 'a', profile: 'b', fullscreen_game: false, microphone: false, device: null }), { process: 'a', profile: 'b', pause_devices: [], enabled: true });
  assert.deepEqual(
    cleanRule({ process: '', profile: 'b', fullscreen_game: true, microphone: true, device: { usb: '044f:0402', name: 'Joystick', candela: false } }),
    { process: '', profile: 'b', pause_devices: [], enabled: true, fullscreen_game: true, microphone: true, device: { usb: '044f:0402', name: 'Joystick' } },
  );
});
