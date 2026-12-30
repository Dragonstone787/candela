// @ts-check
// A microphone's "Who hears this" and "Set up by measuring" as the Audio page
// reads and words them (js/lib/who-hears.js).

import test from 'node:test';
import assert from 'node:assert/strict';
import {
  adviceRows, applyOf, chatHints, elsewhereWords, emptyWords, gainWords, levelsLine, listenersOf, measureLine, measureOf, throughWords, tooFarWords,
} from '../js/lib/who-hears.js';

const listeners = {
  microphone: 'mic',
  listed: true,
  why: null,
  programs: [
    { exe: 'Discord.exe', name: 'Discord', icon: '/api/audio/apps/discord.exe/icon?v=1', through: 'effects', chat: true },
    { exe: 'obs64.exe', name: 'OBS Studio', icon: 'https://example.invalid/x.png', through: 'around', chat: false },
    { exe: 'odd.exe', through: 'sideways' },
    { name: 'no exe' },
  ],
  elsewhere: [{ exe: 'zoom.exe', name: 'Zoom', chat: true, input: 'cable', input_name: 'Cable Output', plugin: 'can_add', plugin_why: null, via: null }],
  wavelink: { running: true, records: 'effects' },
};

test('who records is read, and only the service’s own icons kept', () => {
  const l = listenersOf(listeners);
  assert.ok(l);
  assert.deepEqual(l.programs.map((p) => [p.exe, p.through, p.icon !== '']), [['Discord.exe', 'effects', true], ['obs64.exe', 'around', false], ['odd.exe', 'checking', false]]);
  assert.equal(l.programs[2].name, 'odd.exe', 'a program without a name is called by its file');
  assert.deepEqual([l.elsewhere[0].inputName, l.elsewhere[0].plugin, l.elsewhere[0].via], ['Cable Output', 'can_add', '']);
  assert.deepEqual(l.wavelink, { running: true, records: 'effects' });
  assert.equal(listenersOf({ listed: true }), null);
  assert.equal(listenersOf(null), null);
});

test('each way a program records has its words and its tone', () => {
  for (const t of /** @type {const} */ (['effects', 'some', 'around', 'checking', 'no_plugin', 'effects_off', 'paused', 'passthrough'])) {
    const w = throughWords(t);
    assert.ok(w.label && w.text, t);
  }
  assert.equal(throughWords('effects').tone, 'ok');
  assert.equal(throughWords('around').tone, 'warn');
  assert.match(throughWords('around').text, /exclusive/);
});

test('a program on another input is told to choose this microphone, or where the plugin could go', () => {
  const l = /** @type {NonNullable<ReturnType<typeof listenersOf>>} */ (listenersOf(listeners));
  const e = l.elsewhere[0];
  assert.match(elsewhereWords(e, 'Wave:3', null).text, /^Choose Wave:3 in Zoom to give it the effects, or add Candela’s plugin to Cable Output/);
  assert.match(elsewhereWords({ ...e, plugin: 'cannot_add', pluginWhy: 'its driver has no place for audio effects' }, 'Wave:3', null).text,
    /can’t go on Cable Output \(its driver has no place for audio effects\)\.$/);
  assert.equal(elsewhereWords({ ...e, plugin: 'added' }, 'Wave:3', null).chip, 'Other effects');
  // Through Wave Link: as Wave Link records this microphone.
  const via = { ...e, via: /** @type {const} */ ('wavelink'), inputName: 'Wave Link Stream' };
  assert.deepEqual([elsewhereWords(via, 'Wave:3', 'effects').tone, elsewhereWords(via, 'Wave:3', 'effects').chip], ['ok', 'Gets the effects']);
  assert.equal(elsewhereWords(via, 'Wave:3', 'around').tone, 'warn');
});

test('nothing recording says so; not knowing says why', () => {
  const none = /** @type {NonNullable<ReturnType<typeof listenersOf>>} */ (listenersOf({ microphone: 'mic', listed: true, programs: [] }));
  assert.equal(emptyWords(none), 'No program records from this microphone now.');
  const unknown = /** @type {NonNullable<ReturnType<typeof listenersOf>>} */ (listenersOf({ microphone: 'mic', listed: false, why: 'which programs record isn’t known on linux yet' }));
  assert.equal(emptyWords(unknown), 'Which programs record isn’t known on linux yet.');
});

test('a chat program through the effects gets its hint once, until dismissed', () => {
  const l = /** @type {NonNullable<ReturnType<typeof listenersOf>>} */ (listenersOf({ ...listeners, programs: [...listeners.programs, listeners.programs[0]] }));
  assert.deepEqual(chatHints(l, []).map((p) => p.exe), ['Discord.exe']);
  assert.deepEqual(chatHints(l, ['discord.exe']), []);
  const around = /** @type {NonNullable<ReturnType<typeof listenersOf>>} */ (listenersOf({ ...listeners, programs: [{ ...listeners.programs[0], through: 'around' }] }));
  assert.deepEqual(chatHints(around, []), [], 'not while it goes around the effects');
});

const result = {
  levels: { room_db: -56.2, voice_db: -33.1, voice_peak_db: -27, max_peak_db: -24, voice_seconds: 3.6, clipped: 0 },
  advice: { distance_db: 23.1, too_far: false, gain_change_db: 15, gain_to_db: 15, gain_short_db: 0, noise_strength: 'medium', target_db: -20, gate_on: true, gate_threshold_db: -34 },
  gain: { place: 'windows', name: null, now_db: 0, min_db: -10, max_db: 30 },
  apply: { settings: { input_gain: { on: true, auto: true, target_db: -20 }, gate: { on: false } }, noise_strength: 'medium', microphone_gain_db: 15 },
};

test('a measurement is read: its phase, how far through, and its result once done', () => {
  const quiet = measureOf({ available: true, state: 'quiet', microphone: 'mic', bypass: true, elapsed_ms: 1000, phase_ms: 4000, quiet_ms: 4000, voice_ms: 6000, result: null });
  assert.ok(quiet);
  assert.deepEqual(measureLine(quiet), { text: 'Stay quiet… 3 s', share: 0.25 });
  const voice = /** @type {NonNullable<ReturnType<typeof measureOf>>} */ (measureOf({ available: true, state: 'voice', elapsed_ms: 6500, phase_ms: 6000 }));
  assert.deepEqual(measureLine(voice), { text: 'Talk normally, as in a call… 0 s', share: 1 });
  const failed = /** @type {NonNullable<ReturnType<typeof measureOf>>} */ (measureOf({ available: true, state: 'failed', error: 'The microphone sent only silence' }));
  assert.equal(measureLine(failed).text, 'Couldn’t measure: The microphone sent only silence');
  const done = /** @type {NonNullable<ReturnType<typeof measureOf>>} */ (measureOf({ available: true, state: 'done', microphone: 'mic', result }));
  assert.ok(done.result);
  assert.equal(levelsLine(done.result), 'Room −56.2 dB · voice peaks −27 dB · 23 dB apart (before any effect)');
  assert.equal(measureOf({ state: 'done' }), null);
});

test('the advice in rows; Apply sends it as one change and its Undo puts the gain back', () => {
  const r = /** @type {any} */ (measureOf({ available: true, state: 'done', result })).result;
  assert.deepEqual(adviceRows(r).map((x) => x.value), [
    'Its level in Windows to +15 dB (now 0 dB).',
    'Automatic, aiming at −20 dB',
    'Medium',
    'Off: noise removal quiets the pauses',
  ]);
  const { change, undoAlso } = applyOf(r);
  assert.deepEqual(change, { settings: result.apply.settings, noise_strength: 'medium', microphone_gain_db: 15 });
  assert.deepEqual(undoAlso, { microphone_gain_db: 0 });
});

test('where Candela doesn’t set the gain, the advice says which way to turn it', () => {
  const of = (/** @type {any} */ gain, /** @type {any} */ advice = {}) => /** @type {any} */ (measureOf({
    available: true, state: 'done',
    result: { ...result, advice: { ...result.advice, gain_to_db: null, ...advice }, gain, apply: { ...result.apply, microphone_gain_db: null } },
  })).result;
  const dial = of({ place: 'dial', name: 'Wave:3' });
  assert.deepEqual(gainWords(dial), { text: 'Turn Wave:3’s gain dial up, about 15 dB: Candela doesn’t set it.', sets: false });
  assert.deepEqual(applyOf(dial).undoAlso, null);
  assert.equal(applyOf(dial).change.microphone_gain_db, undefined);
  assert.match(gainWords(of({ place: 'wavelink', name: 'Wave:3' }, { gain_change_db: -6 })).text, /^In Wave Link, turn this microphone’s gain down about 6 dB/);
  assert.deepEqual(gainWords(of({ place: 'windows', now_db: 0 }, { gain_change_db: 0 })), { text: 'Right as it is.', sets: false });
  const short = /** @type {any} */ (measureOf({ available: true, state: 'done', result: { ...result, advice: { ...result.advice, gain_change_db: 40, gain_to_db: 30, gain_short_db: 10 } } })).result;
  assert.match(gainWords(short).text, /as high as it goes: the automatic volume makes up the last 10 dB/);
  const far = /** @type {any} */ (measureOf({ available: true, state: 'done', result: { ...result, advice: { ...result.advice, too_far: true, distance_db: 6.4 } } })).result;
  assert.match(tooFarWords(far), /^Your voice is only 6 dB above the room: no setting fixes that/);
});
