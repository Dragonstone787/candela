// The Audio page's programs, ChatMix, game profiles, linked devices and noise
// removal helpers (lib/audio-apps.js): the programs as the page shows them,
// their outputs to choose from, ChatMix's shares and words, the game profiles'
// rows and the one that applies, a linked headset's battery and page, the
// noise removal's strengths and health in words, and the test recording.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  activeRow, appsSupported, batteryText, chatmixChoices, chatmixOf, chatmixSource, chatmixState, chatmixWords, healthLine, linkedDevice,
  linkedHref, looseProgramsOf, newRow, outputChoices, peakText, problemsOf, profilesOf, programKey, programOf, programProblem, programsOf,
  recordingLine, recordingOf, rowName, shares, sharesText, strengthName, strengthsOf, noiseState, profileUndo, wherePlays, outputsOf,
} from '../js/lib/audio-apps.js';
import { withChange } from '../js/lib/micfx.js';

/** `GET /api/audio/apps` as docs/develop/api/audio-programs.md shows it, with a headset Candela runs. */
const APPS = {
  supported: true, backend: 'windows', error: null,
  outputs: [
    { id: 'spk', name: 'Speakers (Realtek(R) Audio)', default: true, linked: null },
    { id: 'hs', name: 'Headset Earphone (Arctis Nova 7)', default: false,
      linked: { id: 'steelseries:2202:1', name: 'Arctis Nova 7', kind: 'headset', battery: { percent: 80, charging: false }, by: 'usb_id' } },
  ],
  inputs: [],
  programs: [
    { exe: 'Aces.exe', name: 'War Thunder', running: true, playing: true, volume: 1.0, heard: 0.5, muted: false, plays_on: ['hs'],
      output: 'hs', output_name: 'Headset Earphone (Arctis Nova 7)', output_connected: true, tag: 'game', chatmix: { state: 'turned_down', share: 0.5 },
      icon: '/api/audio/apps/aces.exe/icon?v=3f1c0a9b5d2e4c71' },
    { exe: 'discord.exe', name: 'discord.exe', running: false, playing: false, volume: null, heard: null, muted: null, plays_on: [],
      output: 'gone', output_name: 'USB Speakers', output_connected: false, tag: 'chat', chatmix: { state: 'own_level', share: 1.0 } },
    { exe: 'spotify.exe', name: 'Spotify', running: true, playing: true, volume: 2, muted: false, tag: 'loud', chatmix: { state: 'in_mix', share: 1 },
      icon: 'https://example.com/spotify.png' },
    null, { name: 'no file' },
  ],
};

test('the programs as the page shows them; what makes no sense is left out', () => {
  const ps = programsOf(APPS);
  assert.deepEqual(ps.map((p) => [p.exe, p.name, p.running, p.volume, p.output, p.tag, p.chatmix]), [
    ['aces.exe', 'War Thunder', true, 1, 'hs', 'game', 'turned_down'],
    ['discord.exe', 'discord.exe', false, null, 'gone', 'chat', 'own_level'],
    ['spotify.exe', 'Spotify', true, 1, '', '', 'in_mix'],
  ]);
  assert.equal(programOf(APPS, 'ACES.EXE')?.name, 'War Thunder', 'found by its file, any case');
  // Its own icon only from the service's address for it; none, or another address: ''.
  assert.deepEqual(ps.map((p) => p.icon), ['/api/audio/apps/aces.exe/icon?v=3f1c0a9b5d2e4c71', '', '']);
  assert.equal(programOf(APPS, 'nope.exe'), null);
  assert.ok(appsSupported(APPS));
  assert.ok(!appsSupported({ supported: false }) && !appsSupported(null));
});

test('Plays on: the default named first, then the outputs; one chosen that isn’t connected stays, marked', () => {
  const [aces, discord] = programsOf(APPS);
  assert.deepEqual(outputChoices(APPS, aces), [
    { value: '', label: 'Default (Speakers (Realtek(R) Audio))' },
    { value: 'spk', label: 'Speakers (Realtek(R) Audio)' },
    { value: 'hs', label: 'Headset Earphone (Arctis Nova 7)' },
  ]);
  assert.deepEqual(outputChoices(APPS, discord).at(-1), { value: 'gone', label: 'USB Speakers (not connected)' });
  assert.deepEqual(outputChoices({ outputs: [] }, null), [{ value: '', label: 'Default output' }]);
});

test('where a program really plays: its outputs by name, and the one chosen with why when it plays elsewhere', () => {
  const outs = outputsOf(APPS);
  const [aces, discord, spotify] = programsOf(APPS);
  assert.deepEqual(wherePlays(aces, outs), { on: 'Headset Earphone (Arctis Nova 7)', chosen: '', why: '' });
  assert.equal(wherePlays(discord, outs), null, 'not running');
  assert.equal(wherePlays(spotify, outs), null, 'nowhere known and nothing chosen');
  // The default, chosen nothing: the real output all the same.
  assert.deepEqual(wherePlays({ ...spotify, playsOn: ['spk'] }, outs), { on: 'Speakers (Realtek(R) Audio)', chosen: '', why: '' });
  // Chosen the headset, playing on the speakers.
  const away = { ...aces, playsOn: ['spk'] };
  assert.deepEqual(wherePlays(away, outs), { on: 'Speakers (Realtek(R) Audio)', chosen: 'Headset Earphone (Arctis Nova 7)', why: '' });
  assert.equal(wherePlays({ ...away, outputSet: true }, outs)?.why, 'restart', 'Windows has it set: it must start again');
  assert.equal(wherePlays({ ...away, outputConnected: false, outputSet: true }, outs)?.why, 'notConnected');
  assert.equal(programsOf({ programs: [{ exe: 'a.exe', running: true, playing: true, plays_on: ['x', 3], output_set: true }] })[0].playsOn.length, 1);
});

test('what ChatMix does to a program, and the programs that play outside the stream mix', () => {
  const ps = programsOf(APPS);
  assert.deepEqual(ps.map(chatmixState), ['ChatMix: at 50 %', '', 'ChatMix leaves it alone: its Me fader is its level']);
  assert.deepEqual(looseProgramsOf(ps, ['Spotify.exe']).map((p) => p.exe), ['aces.exe', 'discord.exe'], 'a channel’s program is left out; running first');
});

test('ChatMix: each side’s share, in words, its choices for a game profile, and where the value comes from', () => {
  assert.deepEqual(shares(0), { game: 1, chat: 1 });
  assert.deepEqual(shares(-50), { game: 1, chat: 0.5 }, 'towards game, chat goes down');
  assert.deepEqual(shares(100), { game: 0, chat: 1 });
  assert.equal(sharesText(-20), 'Game 100 % · Chat 80 %');
  assert.deepEqual([-100, -40, 0, 25, 100].map(chatmixWords), ['All game', 'Chat at 60 %', 'Even', 'Game at 75 %', 'All chat']);
  const c = chatmixChoices(-40);
  assert.deepEqual(c[0], { value: '', label: 'Leave as it is' });
  assert.ok(c.some((x) => x.value === '-40'), 'a value between the steps stays');
  assert.equal(chatmixChoices(null).length, 10);

  const cm = chatmixOf({ enabled: true, value: -20, setting: 0, source: 'dial', dial: { use: true, found: { device: 'x', name: 'Arctis Nova 7', value: -20 } },
    programs: [{ exe: 'a', tag: 'game' }, { exe: 'b', tag: 'music' }], problems: [] });
  assert.ok(cm);
  assert.equal(cm.tagged, 1, 'music isn’t under ChatMix');
  assert.equal(chatmixSource(cm), 'From the dial on Arctis Nova 7');
  assert.equal(chatmixSource({ ...cm, source: 'game_profile' }, 'War Thunder'), 'Set by War Thunder’s game profile');
  assert.equal(chatmixSource({ ...cm, source: 'setting' }), 'Set here');
  assert.equal(chatmixOf({}), null, 'nothing that makes no sense');
});

test('the problems: ChatMix’s and the game profiles’ apart, as sentences', () => {
  const v = { problems: ['aces.exe can\'t be moved to its output: no such device', 'game profiles: the default output can\'t be put back: denied', 3] };
  assert.deepEqual(problemsOf(v, false), ['Aces.exe can\'t be moved to its output: no such device.']);
  assert.deepEqual(problemsOf(v, true), ['The default output can\'t be put back: denied.']);
});

test('game profiles: the rows, Everything else, the one that applies, names and new rows', () => {
  const gp = profilesOf({
    enabled: true,
    rows: [{ program: 'aces.exe', name: 'War Thunder', headphones: 'bass_boost', microphone: null, chatmix: -40, output: 'hs', output_name: 'Headset Earphone' }, { program: 'firefox.exe' }, { name: 'no program' }],
    everything_else: { program: '', headphones: 'flat', microphone: null, chatmix: 0, output: null },
    active: 'aces', in_front: 'aces.exe', how: 'foreground', effects: true,
    presets: { headphones: [{ id: 'flat', name: 'Flat' }], microphone: [{ id: 'off', name: 'Off' }, 'bad'] },
  });
  assert.ok(gp);
  assert.deepEqual(gp.rows.map((r) => r.program), ['aces.exe', 'firefox.exe']);
  assert.deepEqual(gp.rows[1], { program: 'firefox.exe', headphones: null, microphone: null, chatmix: null, output: null });
  assert.equal(gp.rows[0].output_name, 'Headset Earphone', 'the output’s name goes back with the row');
  assert.equal(gp.everythingElse?.headphones, 'flat');
  assert.deepEqual(gp.microphone, [{ id: 'off', name: 'Off' }]);
  assert.equal(activeRow(gp), 0);
  assert.equal(activeRow({ ...gp, active: '*' }), -1);
  assert.equal(activeRow({ ...gp, active: null }), null);
  assert.equal(activeRow({ ...gp, active: 'gone' }), null);
  assert.equal(programKey('Aces.EXE'), 'aces');
  const ps = programsOf({ programs: [{ exe: 'firefox.exe', name: 'Firefox' }] });
  assert.equal(rowName(gp.rows[0], ps), 'War Thunder', 'its own name first');
  assert.equal(rowName(gp.rows[1], ps), 'Firefox', 'else the program’s');
  assert.deepEqual(newRow('vlc.exe', 'VLC'), { program: 'vlc.exe', name: 'VLC', headphones: null, microphone: null, chatmix: null, output: null });
  assert.equal(programProblem('', gp.rows), 'Type the program’s file, such as aces.exe.');
  assert.equal(programProblem('C:\\Games\\x.exe', gp.rows), 'Only the program’s file name, without a folder.');
  assert.equal(programProblem('ACES', gp.rows), 'It has a row already.');
  assert.equal(programProblem('vlc.exe', gp.rows), '');
  assert.equal(profilesOf({ rows: [] }), null);
});

test('a linked device: found by its sound device, its battery in words and its page', () => {
  const l = linkedDevice(APPS, 'output', 'hs');
  assert.deepEqual(l, { id: 'steelseries:2202:1', name: 'Arctis Nova 7', kind: 'headset', battery: { percent: 80, charging: false } });
  assert.equal(linkedDevice(APPS, 'output', 'spk'), null);
  assert.equal(linkedDevice(APPS, 'input', 'hs'), null, 'by its kind');
  assert.equal(batteryText({ percent: 80, charging: true }), '80 %, charging');
  assert.equal(batteryText(null), '');
  assert.equal(batteryText({ percent: null, charging: true }), 'Charging');
  if (!l) return;
  assert.equal(linkedHref(l), '#/devices/steelseries%3A2202%3A1');
  assert.equal(linkedHref(l, true), '#/devices/steelseries%3A2202%3A1/headset');
  assert.equal(linkedHref({ ...l, kind: 'microphone' }, true), '#/devices/steelseries%3A2202%3A1/audio');
  assert.equal(linkedHref({ ...l, kind: 'mouse' }, true), '#/devices/steelseries%3A2202%3A1');
});

test('noise removal: its strengths, a strength shown at once, and its health only when it isn’t working or restarted', () => {
  const fx = {
    noise_strengths: [{ id: 'off', name: 'Off', mode: 'off', reduction_db: null }, { id: 'high', name: 'High', mode: 'strong', reduction_db: 30 }, { name: 'x' }],
    microphones: [{ id: 'm', settings: { noise: { mode: 'light', reduction_db: 12 } }, noise_strength: 'low' }],
  };
  assert.deepEqual(strengthsOf(fx).map((s) => s.id), ['off', 'high']);
  // The chain names the strength set; none for one the service doesn't list, a reduction of its own, or another microphone.
  assert.equal(strengthName(fx, 'm'), '', 'low isn’t listed here');
  assert.equal(strengthName({ ...fx, microphones: [{ id: 'm', noise_strength: 'high' }] }, 'm'), 'High');
  assert.equal(strengthName({ ...fx, microphones: [{ id: 'm', noise_strength: 'custom' }] }, 'm'), '');
  assert.equal(strengthName(fx, 'other'), '');
  const next = withChange(fx, 'input', 'm', { noise_strength: 'high' });
  assert.equal(next.microphones[0].noise_strength, 'high');
  assert.deepEqual(next.microphones[0].settings.noise, { mode: 'strong', reduction_db: 30 });
  assert.deepEqual(withChange(fx, 'input', 'm', { noise_strength: 'off' }).microphones[0].settings.noise, { mode: 'off', reduction_db: 12 }, 'off keeps the reduction');

  assert.equal(healthLine({ state: 'working', restarts: 0 }), null);
  assert.equal(healthLine({ state: 'idle', restarts: 2 }), null, 'nothing runs: nothing to say');
  assert.equal(healthLine(null), null);
  assert.deepEqual(healthLine({ state: 'not_working', problem: 'wrong_rate', message: null, restarts: 0 }), {
    tone: 'bad', text: 'Noise removal isn’t working: the microphone doesn’t record at 48 kHz, so the noise remover can’t run on it. Set it to 48 kHz in Windows’ sound settings.',
  });
  // The page's words (translated) for a problem it knows; the service's for one it doesn't.
  assert.equal(healthLine({ state: 'not_working', problem: 'load_failed', message: "The noise remover's model didn't load", restarts: 3 })?.text,
    'Noise removal isn’t working: the noise remover’s model didn’t load. Candela restarted it 3 times and keeps trying.');
  assert.equal(healthLine({ state: 'not_working', problem: 'a_new_one', message: "Candela's plugin found something new", restarts: 0 })?.text,
    'Noise removal isn’t working: Candela\'s plugin found something new.');
  const at = new Date(2026, 11, 18, 14, 5).getTime();
  const l = healthLine({ state: 'working', restarts: 1, last_restart: { at_ms: at, problem: 'silent_output', reason: 'The noise remover put out silence, so it was taken out' } });
  assert.equal(l?.tone, 'warn');
  assert.match(l?.text ?? '', /^Noise removal restarted once since an app started recording, last at .+\. The noise remover put out silence while the microphone had sound, so it was taken out\. It works again\.$/);
});

test('the test recording: there only where the service can make one; what it is doing, in words', () => {
  assert.equal(recordingOf({ available: false, why: 'Not on Linux yet' }), null);
  const r = recordingOf({
    available: true, state: 'recording', microphone: 'm', phase: 'effects_off', seconds: 5, compare: true, elapsed_ms: 1200,
    takes: [{ id: 'effects', name: 'With effects', peak_db: -11.8, url: '/api/micfx/test-recording/effects.wav' }, { id: 'other', url: 'x' }],
  });
  assert.ok(r);
  assert.equal(r.takes.length, 1, 'only the two takes there are');
  assert.equal(recordingLine(r), 'Recording with the effects off: say the same again… 4 s');
  assert.equal(recordingLine({ ...r, phase: 'effects', elapsed: 0 }), 'Recording with the effects… 5 s');
  assert.equal(recordingLine({ ...r, state: 'playing', playing: 'effects' }), 'Playing with effects…');
  assert.equal(recordingLine({ ...r, state: 'failed', error: 'the microphone sent no sound' }), 'The microphone sent no sound.');
  assert.equal(recordingLine({ ...r, state: 'ready' }), 'Kept for 10 minutes, on this PC only.');
  assert.equal(recordingLine({ ...r, state: 'idle' }), '');
  // A microphone without the plugin: one take, plainly without Candela's effects.
  const plain = recordingOf({
    available: true, state: 'recording', microphone: 'm', phase: 'plain', seconds: 5, plain: true, elapsed_ms: 0,
    takes: [{ id: 'plain', peak_db: -20, url: '/api/micfx/test-recording/plain.wav' }],
  });
  assert.ok(plain);
  assert.equal(plain.plain, true);
  assert.deepEqual(plain.takes.map((t) => [t.id, t.name]), [['plain', 'Without Candela’s effects']]);
  assert.equal(recordingLine(plain), 'Recording without Candela’s effects… 5 s');
  assert.equal(recordingLine({ ...plain, state: 'playing', playing: 'plain' }), 'Playing without Candela’s effects…');
  assert.equal(peakText(-11.84), 'peak −11.8 dB');
  assert.equal(peakText(null), 'silent');
});

test('the noise removal’s state is one short line whatever happens, its whole as the title; red only when it doesn’t work', () => {
  assert.deepEqual(noiseState(null), { short: 'Not running yet: it starts when an app records.', text: 'Noise removal starts when an app records from this microphone.', tone: '' });
  assert.equal(noiseState({ state: 'working', restarts: 0 }).short, 'Working.');
  assert.equal(noiseState({ state: 'working', restarts: 0 }).tone, 'ok');
  assert.equal(noiseState({ state: 'idle' }).short, 'Ready: it runs while an app records.');
  assert.deepEqual(noiseState({ state: 'working' }, false), { short: 'Off.', text: 'Noise removal is off.', tone: '' });
  const again = noiseState({ state: 'working', restarts: 2, last_restart: { at_ms: 0, problem: 'silent_output' } });
  assert.equal(again.short, 'Working again after a restart.');
  assert.equal(again.tone, 'warn');
  assert.match(again.text, /^Noise removal restarted 2 times since an app started recording/);
  const bad = noiseState({ state: 'not_working', problem: 'wrong_rate', restarts: 0 });
  assert.equal(bad.tone, 'bad');
  assert.match(bad.short, /^Not working: the microphone doesn’t record at 48 kHz/);
  assert.match(bad.text, /^Noise removal isn’t working: the microphone doesn’t record at 48 kHz/);
  assert.equal(noiseState({ state: 'unknown' }).short, 'Running.');
});

test('game profiles’ Undo sends back only what the change did, from the table as it is now', () => {
  const row = (/** @type {string} */ program, /** @type {Record<string, unknown>} */ more = {}) => ({ program, headphones: null, microphone: null, chatmix: null, output: null, ...more });
  const now = { enabled: true, rows: [row('aces.exe', { microphone: 'broadcast', chatmix: 20 }), row('discord.exe')], everything_else: row('', { chatmix: 0 }) };
  // The microphone's preset of War Thunder's row back; its ChatMix, changed since, stays.
  assert.deepEqual(profileUndo(now, { cell: { program: 'aces.exe', key: 'microphone', before: null, after: 'broadcast' } })?.rows,
    [row('aces.exe', { microphone: null, chatmix: 20 }), row('discord.exe')]);
  assert.equal(profileUndo(now, { cell: { program: 'aces.exe', key: 'microphone', before: null, after: 'clean_voice' } }), null, 'changed again since');
  assert.equal(profileUndo(now, { cell: { program: 'gone.exe', key: 'microphone', before: null, after: 'x' } }), null, 'its row was removed since');
  assert.deepEqual(profileUndo(now, { cell: { program: '', key: 'chatmix', before: 50, after: 0 } }), { everything_else: { ...row('', { chatmix: 50 }) } });
  // A removed row comes back where it was, unless one for the program was added since.
  assert.deepEqual(profileUndo(now, { removed: { row: row('obs64.exe'), index: 1 } })?.rows.map((/** @type {any} */ r) => r.program), ['aces.exe', 'obs64.exe', 'discord.exe']);
  assert.equal(profileUndo(now, { removed: { row: row('ACES'), index: 0 } }), null);
  // An added row goes again, the others as they are now.
  assert.deepEqual(profileUndo(now, { added: 'discord.exe' })?.rows.map((/** @type {any} */ r) => r.program), ['aces.exe']);
  assert.equal(profileUndo(now, { added: 'obs64.exe' }), null);
});
