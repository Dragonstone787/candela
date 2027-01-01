// Settings › General › Backup and a profile file's import, their words
// (pages/settings/backup-words.js): what each part of a setup file holds and
// replaces, why a backup was made, what an import or a restore did, and what a
// profile file brought in and what it didn't.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  PARTS, absentText, appliedLines, exportLeftOut, factLines, firstTicks, partLines, partTitle, profileImportLines, sizeText, thingText, thingsText,
  whyText,
} from '../js/pages/settings/backup-words.js';

test('every part of a setup has a name; an unknown one shows its id', () => {
  for (const id of PARTS) assert.notEqual(partTitle(id), id, id);
  assert.equal(partTitle('gpu'), 'Graphics cards');
  assert.equal(partTitle('newer_part'), 'newer_part');
});

test('what a part holds, counted, with a few names', () => {
  assert.equal(thingText({ kind: 'profile', count: 3, names: ['Default', 'Night', 'Game'] }), '3 profiles (Default, Night, Game)');
  assert.equal(thingText({ kind: 'curve', count: 1, names: ['Quiet'] }), '1 fan curve (Quiet)');
  assert.equal(thingText({ kind: 'profile', count: 10, names: ['A', 'B'] }), '10 profiles (A, B, …)', 'more than it names');
  assert.equal(thingText({ kind: 'picture', count: 4 }), '4 pictures');
  assert.equal(thingText({ kind: 'from_a_newer_service', count: 2 }), 'from_a_newer_service: 2');
  assert.equal(thingsText([{ kind: 'profile', count: 1, names: ['Default'] }, { kind: 'auto_rule', count: 2 }]), '1 profile (Default) · 2 auto-profile rules');
  assert.equal(thingsText([]), '');
});

test('a part of a read: holds, replaces or the same, can’t be applied, what to know', () => {
  const p = {
    id: 'profiles', holds: [{ kind: 'profile', count: 2, names: ['Default', 'Night'] }], here: [{ kind: 'profile', count: 1, names: ['Default'] }],
    same: false, absent: [{ kind: 'device', id: 'corsair:1', name: 'Commander Pro' }, { kind: 'fan_channel', id: 'nzxt:2/fan1', name: 'Kraken' }],
    refused: null, later: false,
  };
  assert.deepEqual(partLines(p), {
    holds: 'In the file: 2 profiles (Default, Night)',
    replaces: 'Replaces: 1 profile (Default)',
    notes: ['Not on this PC: Commander Pro and Kraken fan fan1. Kept for when it’s there.'],
    refused: '',
  });
  const osd = partLines({ id: 'osd', holds: [], here: [], same: true, absent: [] });
  assert.deepEqual([osd.holds, osd.replaces], ['In the file: settings only', 'The same as on this PC']);
  assert.equal(partLines({ id: 'osd', holds: [], here: [], same: false }).replaces, 'Replaces this PC’s settings');
  const fans = partLines({ id: 'fans', holds: [{ kind: 'curve', count: 1 }], here: [], absent: [], refused: 'two fan curves have the id "c1"' });
  assert.equal(fans.replaces, 'Replaces: nothing yet');
  assert.equal(fans.refused, 'Can’t be applied: two fan curves have the id "c1"');
  const conn = partLines({ id: 'connections', holds: [], here: [], pair_again: ['Shapes', 'Home Assistant (MQTT)'], skipped: ['adapters/x.json: a script adapter'], later: true,
    left_out: [{ what: 'the picture Cat', why: 'it is larger than 16 MB', part: 'screens', file: 'pictures/p1.png' }] });
  assert.deepEqual(conn.notes, [
    'Pair again or enter the password again here: Shapes and Home Assistant (MQTT)',
    'Not in the file: the picture Cat (it is larger than 16 MB)',
    'Left out: adapters/x.json: a script adapter',
    'Part of it takes effect when Candela starts again.',
  ]);
  assert.equal(absentText([{ kind: 'gpu', id: 'nvidia:0', name: '' }, { kind: 'screen', id: 'lcd:1', name: 'Kraken' }]),
    'Not on this PC: graphics card nvidia:0 and screen Kraken. Kept for when it’s there.');
  assert.equal(absentText([]), '');
});

test('what a part changes besides, as the service says it', () => {
  const p = { id: 'sensors', holds: [], here: [], same: false, absent: [], notes: ['the alert CPU too hot switches to no profile: there is no profile Raid'] };
  assert.deepEqual(partLines(p).notes, ['the alert CPU too hot switches to no profile: there is no profile Raid']);
});

test('what an export left out, from its header, by name', () => {
  const header = (/** @type {unknown} */ v) => encodeURIComponent(JSON.stringify(v));
  assert.equal(exportLeftOut(null), '');
  assert.equal(exportLeftOut(header([])), '');
  assert.equal(exportLeftOut('%E0%A4%A'), '', 'not readable');
  assert.equal(
    exportLeftOut(header([{ what: 'the picture Größe', why: 'it is larger than 16 MB' }, { what: 'adapters/my_game.py', why: 'not .json' }])),
    'Not in the file: the picture Größe (it is larger than 16 MB); adapters/my_game.py (not .json)',
  );
  assert.equal(exportLeftOut(header([{ what: 'a', why: 'b' }, { more: 3 }])), 'Not in the file: a (b); 3 more');
});

test('the parts ticked at first: those that can be applied and differ', () => {
  assert.deepEqual(firstTicks([{ id: 'profiles', same: false }, { id: 'fans', refused: 'no' }, { id: 'osd', same: true }, { id: 'gpu' }]), ['profiles', 'gpu']);
  assert.deepEqual(firstTicks(undefined), []);
});

test('a file’s facts: when, where, which Candela, its secrets, an older format', () => {
  const lines = factLines({ made_s: 0, made: '2026-12-20 14:03:01', pc: 'GAMING-PC', candela: '0.1.19', secrets: false,
    secrets_left_out: ['the pairing code other computers use', 'the GitHub token for updates'], migrated_from: 1 });
  assert.deepEqual(lines, [
    'Made 2026-12-20 14:03:01 on GAMING-PC with Candela 0.1.19.',
    'Not in it: the pairing code other computers use and the GitHub token for updates. This PC keeps its own.',
    'Made by an older Candela: brought up to date as it was read.',
  ]);
  assert.equal(factLines({ made: 'x', candela: '0.1.19', secrets: true }, { restore: true })[1], 'It holds passwords and pairing.');
  // An imported file never replaces the pairing code; a restore of this PC's backup does.
  assert.equal(factLines({ made: 'x', candela: '0.1.19', secrets: true })[1],
    'It holds passwords and tokens; the pairing code comes back only when restoring a backup of this PC.');
  assert.equal(factLines({ made: 'x', candela: '0.1.19', secrets: false, secrets_left_out: [] })[1], 'It holds no passwords or pairing.');
  assert.equal(factLines({ made: 'x', candela: '0.1.19' })[0], 'Made x with Candela 0.1.19.');
});

test('why a backup was made, and its size', () => {
  assert.equal(whyText({ why: 'before_update', update_to: '0.1.20' }), 'Before the update to 0.1.20');
  assert.equal(whyText({ why: 'before_update' }), 'Before an update');
  assert.equal(whyText({ why: 'before_import' }), 'Before an import');
  assert.equal(whyText({ why: 'before_restore' }), 'Before a restore');
  assert.equal(whyText({ why: 'by_hand' }), 'By hand');
  assert.equal(sizeText(512_000), '500 kB');
  assert.equal(sizeText(40), '1 kB');
  assert.equal(sizeText(2_400_000), '2.3 MB');
  assert.equal(sizeText(268_435_456), '256 MB', 'as the service counts its limit');
});

test('what an import or a restore did, in a line or two', () => {
  assert.deepEqual(appliedLines({
    backup: { name: 'Candela-setup-2026-12-20-140301-before-import.candela-setup' }, applied: ['profiles', 'lighting'], refused: {}, skipped: [], later: [], notes: [],
  }), ['Applied Profiles and Lighting. The setup before is kept as a backup (Candela-setup-2026-12-20-140301-before-import.candela-setup).']);
  assert.deepEqual(appliedLines({
    backup: { name: 'b.candela-setup' }, applied: ['settings'], refused: { fans: 'two fan curves have the id "c1"' }, skipped: ['adapters/x.json: a script adapter'],
    later: ['settings'], notes: [],
  }), [
    'Applied Start-up, updates, hotkeys, keyboard layouts and tray. The setup before is kept as a backup (b.candela-setup).',
    'Not applied: Fans (two fan curves have the id "c1"); adapters/x.json: a script adapter. Start-up, updates, hotkeys, keyboard layouts and tray: takes effect when Candela starts again.',
  ]);
  assert.deepEqual(appliedLines({ backup: null, applied: [], refused: { fans: 'no' } }), ['Nothing was applied.', 'Not applied: Fans (no).']);
  // What counts in full once it is kept on this PC: a sentence each, however many parts brought it.
  assert.deepEqual(appliedLines({ backup: null, applied: ['profiles', 'fans', 'gpu'], unkept: ['profiles', 'fans', 'gpu'], start_stays_off: true }), [
    'Applied Profiles, Fans, and Graphics cards.',
    'Fans run at least like Balanced until you press Keep on the Cooling page. Graphics card values wait as presets: apply and keep them once on the Performance page. '
      + '“Apply at start” stays off: Candela switched it off after a crash. Turn it on again on the Performance page.',
  ]);
  assert.deepEqual(partLines({ id: 'gpu', holds: [], here: [], unkept: true }).notes, ['Graphics card values wait as presets: apply and keep them once on the Performance page.']);
  assert.deepEqual(partLines({ id: 'profiles', holds: [], here: [], unkept: true }).notes, ['Fans run at least like Balanced until you press Keep on the Cooling page.']);
  assert.deepEqual(partLines({ id: 'fans', holds: [], here: [], unkept: false }).notes, []);
});

test('what a profile file brought in, and what didn’t apply here', () => {
  assert.deepEqual(profileImportLines({ ok: true, name: 'Night', replaced: false, took: { lighting: true, fan_channels: 0, fan_curves: 0, gpu: 0, auto_rules: 0 }, absent: [], skipped: [] }, 'Night'),
    ['Imported Night: lighting.']);
  assert.deepEqual(profileImportLines({
    ok: true, name: 'Night', replaced: true, took: { lighting: true, fan_channels: 2, fan_curves: 1, gpu: 1, auto_rules: 1 },
    absent: [
      { kind: 'fan_channel', id: 'corsair:gone/fan1', name: 'Commander Pro' },
      { kind: 'device', id: 'razer:1', name: '' },
      { kind: 'gpu_preset', id: 'demo:gpu9', name: 'OC' },
    ],
    skipped: [{ what: 'fan_channel', id: 'virtual:hub/port2', why: 'no preset "nope"' }],
  }, 'Night'), [
    'Replaced Night: lighting, fan settings for 2 channels, 1 fan curve, a GPU preset for 1 card, and 1 auto-profile rule.',
    'Not on this PC, kept for when it’s there: Commander Pro fan fan1 and razer:1. GPU presets this PC doesn’t have, not applied: OC (demo:gpu9). Left out: virtual:hub/port2: no preset "nope".',
  ]);
  assert.equal(profileImportLines({ took: { lighting: true, fan_channels: 1, fans_unkept: true }, absent: [], skipped: [] }, 'Night')[1],
    'Fans run at least like Balanced until you press Keep on the Cooling page.');
  // From a paired computer only the lighting comes in.
  assert.deepEqual(profileImportLines({ took: { lighting: true }, absent: [], skipped: [{ what: 'fans', id: '', why: 'only from the PC' }] }, 'Lan'),
    ['Imported Lan: lighting.', 'Its fans, GPU presets and rules come in only on the PC Candela runs on.']);
  // An older service answers without `took`.
  assert.deepEqual(profileImportLines({ ok: true, name: 'Old', replaced: false }, 'Old'), ['Imported Old: lighting.']);
});

test('a file from elsewhere: what stays as on this PC, and every address it reaches', () => {
  const { notes } = partLines({
    id: 'connections', holds: [], here: [], same: false, absent: [],
    held: [{ what: 'home_assistant' }],
    addresses: [{ kind: 'home_assistant', address: '192.0.2.10:1883' }, { kind: 'light', name: 'Shapes', address: '192.0.2.5' }],
  });
  assert.deepEqual(notes, ['Home Assistant stays as set on this PC.', 'Reaches: Home Assistant 192.0.2.10:1883; Shapes (192.0.2.5)']);
  assert.deepEqual(partLines({ id: 'devices', held: [{ what: 'memory_lighting' }, { what: 'newer' }] }).notes, ['Memory lighting stays as set on this PC.']);
});

test('the notes of an import or a restore in the language on show, the reasons as the service says them', async () => {
  const { setLanguage } = await import('../js/lib/i18n.js');
  const { default: de } = await import('../js/i18n/de/settings.js');
  // What every import warns of is in the shell's table, which the website always has.
  const { default: shell } = await import('../js/i18n/de/shell.js');
  try {
    setLanguage('de', { ...de, 'shell.serviceNotes': shell['shell.serviceNotes'] });
    const lines = appliedLines({
      applied: ['sensors'], backup: { name: 'b.candela-setup' },
      notes: ['the alert Hot switches to no profile: there is no profile Raid', 'these alerts come in switched off, as they act on the PC\'s power: Hot, Hotter', 'a newer note'],
    });
    assert.match(lines[1], /Der Alarm Hot wechselt zu keinem Profil: Es gibt kein Profil Raid/);
    assert.match(lines[1], /Diese Alarme kommen ausgeschaltet an, .*: Hot, Hotter/);
    assert.match(lines[1], /a newer note/, 'one it doesn’t know stays as it is');
    const games = partLines({ id: 'games', addresses: [{ kind: 'adapter', name: 'Sim', address: '`url` reaches another computer (192.0.2.10)' }] });
    assert.deepEqual(games.notes, ['Erreicht: Sim (192.0.2.10)']);
    const share = partLines({ id: 'games', addresses: [{ kind: 'war_thunder', address: '`path` is on a network share (\\\\pc\\wt)' }] });
    assert.deepEqual(share.notes, ['Erreicht: War Thunder: `path` liegt auf einer Netzwerkfreigabe (\\\\pc\\wt)']);
    // What a file leaves out, and why, too.
    const pictures = partLines({ id: 'appearance', left_out: [{ what: 'the picture Sky', why: 'it is larger than 16 MB' }, { what: 'adapters/x.json', why: 'another file has its id, x' }] });
    assert.match(pictures.notes[0], /das Bild Sky \(es ist größer als 16 MB\).*adapters\/x\.json \(eine andere Datei hat seine ID, x\)/);
    const facts = factLines({ made: '2026-12-29 12:00', candela: '0.2.0', secrets_left_out: ['the GitHub token for updates', 'the push token of the game adapter Sim'] });
    assert.match(facts[1], /das GitHub-Token für Updates.*das Push-Token des Spieladapters Sim/);
  } finally {
    setLanguage('en', {});
  }
});
