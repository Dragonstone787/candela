// @ts-check
// The Audio page's programs, ChatMix, game profiles, linked devices and the
// noise removal's strength, health and test recording (pages/audio/programs.js,
// profiles.js, noise.js, from docs/develop/api/audio-programs.md "Programs, ChatMix and game
// profiles" and the micfx section): what they say in words and the choices they
// offer. Pure helpers, so the tests can check them without a page.

import { formatNumber, formatTime, messages } from './i18n.js';
import { strengthLabel } from './micfx.js';
import { isObj } from './util.js';

/** The words of the programs, ChatMix, game profiles, noise removal and the test recording, in one place for translations. */
const t = messages('audio.lib.apps', {
  'tag.none': 'No tag',
  'tag.game': 'Game',
  'tag.chat': 'Chat',
  'tag.music': 'Music',
  defaultOf: 'Default ({name})',
  defaultOutput: 'Default output',
  notConnected: '{name} (not connected)',
  turnedDown: 'ChatMix: at {percent}',
  musicDown: 'Quieter while someone talks: at {percent}',
  inMix: 'ChatMix leaves it alone: its Me fader is its level',
  shares: 'Game {game} · Chat {chat}',
  even: 'Even',
  allGame: 'All game',
  allChat: 'All chat',
  chatAt: 'Chat at {percent}',
  gameAt: 'Game at {percent}',
  leave: 'Leave as it is',
  // Where a dial has no name: after "the dial on".
  headset: 'the headset',
  fromDial: 'From the dial on {name}',
  setByProfile: 'Set by {name}’s game profile',
  setByAProfile: 'Set by a game profile',
  setHere: 'Set here',
  'program.empty': 'Type the program’s file, such as aces.exe.',
  'program.path': 'Only the program’s file name, without a folder.',
  'program.twice': 'It has a row already.',
  battery: '{percent} %',
  batteryCharging: '{percent} %, charging',
  charging: 'Charging',
  // Why the noise removal doesn't work: each a clause, said after a colon or as
  // a sentence of its own (with a capital then).
  'health.not_built': 'this build of Candela has no noise remover.',
  'health.wrong_rate': 'the microphone doesn’t record at 48 kHz, so the noise remover can’t run on it. Set it to 48 kHz in Windows’ sound settings.',
  'health.load_failed': 'the noise remover’s model didn’t load.',
  'health.not_loaded': 'the noise remover the settings ask for wasn’t made.',
  'health.not_called': 'the noise remover is ready but didn’t run on the sound.',
  'health.not_a_number': 'the noise remover put out broken sound, so it was taken out. The sound goes on without it.',
  'health.silent_output': 'the noise remover put out silence while the microphone had sound, so it was taken out. The sound goes on without it.',
  'health.no_audio': 'the effects got no sound for a few seconds while an app recorded, as after a wake or a format change.',
  'health.effects_failed': 'the effects failed, so the sound passed untouched.',
  'health.not_applied': 'the audio plugin runs noise removal off, though it is on here. Change a setting to send it again; if that doesn’t help, “Remove from this device”, then “Use on this device”.',
  'health.unknown': 'it is on, but it removes no noise.',
  notWorking: 'Noise removal isn’t working: {what}',
  notWorkingShort: 'Not working: {what}',
  keepsTrying: { one: 'Candela restarted it once and keeps trying.', other: 'Candela restarted it {n} times and keeps trying.' },
  restarted: {
    one: 'Noise removal restarted once since an app started recording.',
    other: 'Noise removal restarted {n} times since an app started recording.',
  },
  restartedAt: {
    one: 'Noise removal restarted once since an app started recording, last at {time}.',
    other: 'Noise removal restarted {n} times since an app started recording, last at {time}.',
  },
  worksAgain: 'It works again.',
  startsAgain: 'It is starting again.',
  'noise.off': 'Off.',
  'noise.offText': 'Noise removal is off.',
  'noise.waiting': 'Not running yet: it starts when an app records.',
  'noise.waitingText': 'Noise removal starts when an app records from this microphone.',
  'noise.offThere': 'Off where it runs: the effects are off.',
  'noise.offThereText': 'Noise removal is off in the settings the plugin runs (the effects are off on this microphone).',
  'noise.idle': 'Ready: it runs while an app records.',
  'noise.idleText': 'Noise removal is ready and runs while an app records from this microphone.',
  'noise.starting': 'Starting.',
  'noise.startingAgain': 'Starting again.',
  'noise.startingText': 'Noise removal is starting.',
  'noise.working': 'Working.',
  'noise.workingText': 'Noise removal works on what apps record.',
  'noise.workingAgain': 'Working again after a restart.',
  'noise.running': 'Running.',
  'noise.runningText': 'Noise removal runs (an older plugin says no more).',
  'take.effects': 'With effects',
  'take.effects_off': 'Effects off',
  'take.plain': 'Without Candela’s effects',
  'recording.effects': 'Recording with the effects… {s} s',
  'recording.effects_off': 'Recording with the effects off: say the same again… {s} s',
  'recording.plain': 'Recording without Candela’s effects… {s} s',
  'playing.effects': 'Playing with effects…',
  'playing.effects_off': 'Playing effects off…',
  'playing.plain': 'Playing without Candela’s effects…',
  playing: 'Playing the take…',
  recordingFailed: 'The recording failed.',
  recordingKept: 'Kept for 10 minutes, on this PC only.',
  silent: 'silent',
  peak: 'peak {db}',
});

/** A key of the words. @typedef {Parameters<typeof t>[0]} Word */

/** A program's tag under ChatMix. @typedef {'game' | 'chat' | 'music'} AppTag */

/**
 * A program as the page shows it (`programs` of `GET /api/audio/apps`).
 * @typedef {object} AppProgram
 * @property {string} exe  Its program file, lower case.
 * @property {string} name
 * @property {boolean} running
 * @property {boolean} playing
 * @property {number | null} volume  Its own level 0..1; null while it isn't running.
 * @property {number | null} heard  The level it plays at now.
 * @property {boolean} muted
 * @property {string} output  The output chosen for it, '' for the default.
 * @property {string} outputName
 * @property {boolean} outputConnected
 * @property {string[]} playsOn  The outputs it plays on now, by id.
 * @property {boolean} outputSet  Windows has the output chosen set for it.
 * @property {AppTag | ''} tag
 * @property {string} chatmix  `off`, `own_level`, `turned_down` or `in_mix`.
 * @property {number} share  What its tag gets at the ChatMix value now.
 * @property {string} icon  Its own icon's address (`/api/audio/apps/{exe}/icon?v=…`), '' while the service has none.
 */

/** A choice of a list. @typedef {{ value: string, label: string, disabled?: boolean }} Choice */

/** `text` as a sentence: a capital first and a full stop at its end. @param {string} text */
export const sentence = (text) => {
  const s = text.charAt(0).toUpperCase() + text.slice(1);
  return !s || /[.!?]$/.test(s) ? s : `${s}.`;
};

/** A share 0..1 as a whole percent: "80 %". @param {number} n */
export const percent = (n) => `${Math.round(Math.min(1, Math.max(0, n)) * 100)} %`;

/** Whether `GET /api/audio/apps` answered and can set the programs here. @param {unknown} v */
export const appsSupported = (v) => isObj(v) && v.supported === true;

/** The tags, as the lists offer them, named in the language on show. @type {readonly Choice[]} */
export const TAGS = [
  { value: '', get label() { return t('tag.none'); } },
  { value: 'game', get label() { return t('tag.game'); } },
  { value: 'chat', get label() { return t('tag.chat'); } },
  { value: 'music', get label() { return t('tag.music'); } },
];

/** A tag in words, '' for none. @param {string} tag */
export const tagName = (tag) => (tag ? TAGS.find((x) => x.value === tag)?.label ?? '' : '');

/** A number from 0..1, or null. @param {unknown} v */
const level = (v) => (typeof v === 'number' && Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : null);

/**
 * The programs of `GET /api/audio/apps`, as the page shows them.
 * @param {unknown} v
 * @returns {AppProgram[]}
 */
export function programsOf(v) {
  const list = isObj(v) && Array.isArray(v.programs) ? v.programs : [];
  /** @type {AppProgram[]} */
  const out = [];
  for (const p of list) {
    if (!isObj(p) || typeof p.exe !== 'string' || !p.exe) continue;
    const exe = p.exe.toLowerCase();
    const cm = isObj(p.chatmix) ? p.chatmix : {};
    out.push({
      exe,
      name: typeof p.name === 'string' && p.name ? p.name : exe,
      running: p.running === true,
      playing: p.playing === true,
      volume: level(p.volume),
      heard: level(p.heard),
      muted: p.muted === true,
      output: typeof p.output === 'string' ? p.output : '',
      outputName: typeof p.output_name === 'string' ? p.output_name : '',
      outputConnected: p.output_connected !== false,
      playsOn: Array.isArray(p.plays_on) ? p.plays_on.filter((x) => typeof x === 'string' && x) : [],
      outputSet: p.output_set === true,
      tag: /** @type {AppTag | ''} */ (['game', 'chat', 'music'].includes(p.tag) ? p.tag : ''),
      chatmix: typeof cm.state === 'string' ? cm.state : 'off',
      share: typeof cm.share === 'number' ? Math.min(1, Math.max(0, cm.share)) : 1,
      // Only the service's own address of it.
      icon: typeof p.icon === 'string' && p.icon.startsWith('/api/audio/apps/') ? p.icon : '',
    });
  }
  return out;
}

/**
 * Where a program really plays: the outputs' names, and when an output is
 * chosen and it plays elsewhere, the one chosen and why if it is known
 * (`notConnected`, or `restart`: Windows has it set, the program must start
 * again). Null while it doesn't play or it can't be told.
 * @param {AppProgram} p
 * @param {{ id: string, name: string }[]} outputs
 * @returns {{ on: string, chosen: string, why: '' | 'notConnected' | 'restart' } | null}
 */
export function wherePlays(p, outputs) {
  if (!p.running || !p.playing) return null;
  const name = (/** @type {string} */ id) => outputs.find((d) => d.id === id)?.name ?? id;
  if (!p.playsOn.length) return p.output ? { on: p.outputName || name(p.output), chosen: '', why: '' } : null;
  const on = p.playsOn.map(name).join(', ');
  if (!p.output || p.playsOn.includes(p.output)) return { on, chosen: '', why: '' };
  const why = !p.outputConnected ? 'notConnected' : p.outputSet ? 'restart' : '';
  return { on, chosen: p.outputName || name(p.output), why };
}

/** One program, by its program file (any case). @param {unknown} v @param {string} exe */
export const programOf = (v, exe) => programsOf(v).find((p) => p.exe === exe.toLowerCase()) ?? null;

/**
 * The outputs of `GET /api/audio/apps` (or `/api/audio/devices`), each with its
 * id, name, whether it is the default and the device it belongs to.
 * @param {unknown} v
 * @returns {{ id: string, name: string, default: boolean, linked: Linked | null }[]}
 */
export function outputsOf(v) {
  const list = isObj(v) && Array.isArray(v.outputs) ? v.outputs : [];
  return list.filter((d) => isObj(d) && typeof d.id === 'string')
    .map((d) => ({ id: d.id, name: typeof d.name === 'string' && d.name ? d.name : d.id, default: d.default === true, linked: linkedOf(d) }));
}

/**
 * The choices of a program's "Plays on": the default output (named), then the
 * outputs; an output chosen that isn't connected stays in the list, marked.
 * @param {unknown} v  `GET /api/audio/apps` @param {AppProgram | null} p
 * @returns {Choice[]}
 */
export function outputChoices(v, p) {
  const outs = outputsOf(v);
  const def = outs.find((d) => d.default);
  /** @type {Choice[]} */
  const out = [{ value: '', label: def ? t('defaultOf', { name: def.name }) : t('defaultOutput') }];
  for (const d of outs) out.push({ value: d.id, label: d.name });
  if (p?.output && !outs.some((d) => d.id === p.output)) {
    out.push({ value: p.output, label: t('notConnected', { name: p.outputName || p.output }) });
  }
  return out;
}

/**
 * What ChatMix does to a program now, in words; '' when nothing.
 * @param {AppProgram} p
 */
export function chatmixState(p) {
  if (p.chatmix === 'turned_down') return t(p.tag === 'music' ? 'musicDown' : 'turnedDown', { percent: percent(p.share) });
  if (p.chatmix === 'in_mix') return t('inMix');
  return '';
}

/**
 * The programs that play but are no channel of the stream mix (`channels`:
 * the program files of the channels), then those remembered that aren't
 * running.
 * @param {AppProgram[]} programs @param {string[]} channels
 */
export function looseProgramsOf(programs, channels) {
  const inMix = new Set(channels.map((c) => c.toLowerCase()));
  const loose = programs.filter((p) => !inMix.has(p.exe));
  return [...loose.filter((p) => p.running), ...loose.filter((p) => !p.running)];
}

/* ─── ChatMix ─── */

/**
 * Each side's share of its own level at a ChatMix value, as the service has it:
 * towards −100 (all game) Chat goes down, towards +100 Game does.
 * @param {number} value
 */
export function shares(value) {
  const v = Math.min(100, Math.max(-100, Math.round(value)));
  return { game: v > 0 ? 1 - v / 100 : 1, chat: v < 0 ? 1 + v / 100 : 1 };
}

/** The shares in words: "Game 100 % · Chat 80 %". @param {number} value */
export function sharesText(value) {
  const s = shares(value);
  return t('shares', { game: percent(s.game), chat: percent(s.chat) });
}

/** A ChatMix value in a few words, for a list: "Even", "All game", "Chat at 50 %". @param {number} value */
export function chatmixWords(value) {
  const v = Math.round(value);
  if (v === 0) return t('even');
  if (v <= -100) return t('allGame');
  if (v >= 100) return t('allChat');
  const s = shares(v);
  return v < 0 ? t('chatAt', { percent: percent(s.chat) }) : t('gameAt', { percent: percent(s.game) });
}

/** The values a game profile's ChatMix offers. */
const CHATMIX_STEPS = [-100, -75, -50, -25, 0, 25, 50, 75, 100];

/**
 * A game profile's ChatMix choices: as it is, then the steps from all game to
 * all chat; a value between them stays in the list.
 * @param {number | null} now
 * @returns {Choice[]}
 */
export function chatmixChoices(now) {
  const steps = typeof now === 'number' && !CHATMIX_STEPS.includes(now) ? [...CHATMIX_STEPS, now].sort((a, b) => a - b) : CHATMIX_STEPS;
  return [{ value: '', label: t('leave') }, ...steps.map((s) => ({ value: String(s), label: chatmixWords(s) }))];
}

/** The problems that are game profiles' (`game profiles: …`). @param {string} p */
const isProfiles = (p) => /^game profiles:/i.test(p);

/**
 * The problems an answer lists, as sentences: `profiles` those of the game
 * profiles (without their "game profiles:"), else the others.
 * @param {unknown} v @param {boolean} profiles
 * @returns {string[]}
 */
export function problemsOf(v, profiles) {
  const list = isObj(v) && Array.isArray(v.problems) ? v.problems.filter((p) => typeof p === 'string' && p) : [];
  return list.filter((p) => isProfiles(p) === profiles).map((p) => sentence(profiles ? p.replace(/^game profiles:\s*/i, '') : p));
}

/**
 * ChatMix as `GET /api/audio/chatmix` has it: whether it is there to show, on,
 * the value now and the slider's, where the value comes from, the dial found,
 * and how many programs it works on.
 * @param {unknown} v
 */
export function chatmixOf(v) {
  if (!isObj(v) || typeof v.enabled !== 'boolean') return null;
  const num = (/** @type {unknown} */ x) => (typeof x === 'number' && Number.isFinite(x) ? Math.round(x) : 0);
  const dial = isObj(v.dial) ? v.dial : {};
  const found = isObj(dial.found) ? dial.found : null;
  const programs = Array.isArray(v.programs) ? v.programs.filter(isObj) : [];
  return {
    enabled: v.enabled,
    value: num(v.value),
    setting: num(v.setting),
    source: /** @type {'setting' | 'dial' | 'game_profile'} */ (['dial', 'game_profile'].includes(v.source) ? v.source : 'setting'),
    dialUse: dial.use !== false,
    dial: found ? { device: typeof found.device === 'string' ? found.device : '', name: typeof found.name === 'string' && found.name ? found.name : t('headset'), value: num(found.value) } : null,
    tagged: programs.filter((p) => p.tag === 'game' || p.tag === 'chat').length,
  };
}

/**
 * Quieter music while someone talks (`quiet_music` of `GET /api/audio/chatmix`), or
 * null where the service can't do it: on, the music's level in percent, whether a call
 * and music play (`active`) and someone talks, and whether there is a program of each tag.
 * @param {unknown} v
 */
export function quietMusicOf(v) {
  const q = isObj(v) && isObj(v.quiet_music) ? v.quiet_music : null;
  if (!q || q.supported !== true) return null;
  const tags = isObj(v) && Array.isArray(v.programs) ? v.programs.filter(isObj).map((p) => p.tag) : [];
  return {
    enabled: q.enabled === true,
    level: typeof q.level === 'number' && Number.isFinite(q.level) ? Math.min(100, Math.max(0, Math.round(q.level))) : 30,
    active: q.active === true,
    talking: q.talking === true,
    tagged: tags.includes('music') && tags.includes('chat'),
  };
}

/**
 * Where ChatMix's value comes from now, in words.
 * @param {NonNullable<ReturnType<typeof chatmixOf>>} cm @param {string} [profile]  The game profile's program, when one sets it.
 */
export function chatmixSource(cm, profile = '') {
  if (cm.source === 'dial') return t('fromDial', { name: cm.dial?.name ?? t('headset') });
  if (cm.source === 'game_profile') return profile ? t('setByProfile', { name: profile }) : t('setByAProfile');
  return t('setHere');
}

/* ─── Game profiles ─── */

/**
 * A row of the table, as `PATCH` takes it back.
 * @typedef {{ program: string, name?: string, headphones: string | null, microphone: string | null, chatmix: number | null, output: string | null, output_name?: string }} ProfileRow
 */

/** A row from what the service sent. @param {unknown} r @returns {ProfileRow | null} */
function rowOf(r) {
  if (!isObj(r)) return null;
  /** @type {ProfileRow} */
  const out = {
    program: typeof r.program === 'string' ? r.program : '',
    headphones: typeof r.headphones === 'string' ? r.headphones : null,
    microphone: typeof r.microphone === 'string' ? r.microphone : null,
    chatmix: typeof r.chatmix === 'number' ? Math.round(r.chatmix) : null,
    output: typeof r.output === 'string' ? r.output : null,
  };
  if (typeof r.name === 'string' && r.name) out.name = r.name;
  if (typeof r.output_name === 'string' && r.output_name) out.output_name = r.output_name;
  return out;
}

/**
 * `GET /api/audio/game-profiles` as the tab shows it; null when it makes no sense.
 * @param {unknown} v
 */
export function profilesOf(v) {
  if (!isObj(v) || typeof v.enabled !== 'boolean') return null;
  const presets = isObj(v.presets) ? v.presets : {};
  const list = (/** @type {unknown} */ l) => (Array.isArray(l) ? l : []).filter((p) => isObj(p) && typeof p.id === 'string')
    .map((p) => ({ id: String(p.id), name: typeof p.name === 'string' && p.name ? p.name : String(p.id) }));
  return {
    enabled: v.enabled,
    rows: /** @type {ProfileRow[]} */ ((Array.isArray(v.rows) ? v.rows : []).map(rowOf).filter((r) => r && r.program)),
    everythingElse: v.everything_else == null ? null : rowOf(v.everything_else),
    active: typeof v.active === 'string' ? v.active : null,
    inFront: typeof v.in_front === 'string' ? v.in_front : null,
    how: v.how === 'running' ? 'running' : 'foreground',
    effects: v.effects === true,
    headphones: list(presets.headphones),
    microphone: list(presets.microphone),
  };
}

/**
 * What a game profiles' Undo sends (`PATCH /api/audio/game-profiles`), worked
 * out from the table as it is now, so it puts back only what the change did:
 * - `cell`: one field of a program's row (`program` '' for Everything else),
 *   back to `before` if it is still `after`;
 * - `removed`: the row taken out, put back where it was if no row has its
 *   program now;
 * - `added`: the program's row taken out again, if it is still there.
 * Null when nothing is left to put back (it was changed again since).
 * @param {unknown} now  `GET /api/audio/game-profiles` as the page has it now.
 * @param {{ cell: { program: string, key: string, before: unknown, after: unknown } }
 *   | { removed: { row: ProfileRow, index: number } } | { added: string }} what
 * @returns {Record<string, unknown> | null}
 */
export function profileUndo(now, what) {
  const gp = profilesOf(now);
  if (!gp) return null;
  const same = (/** @type {unknown} */ a, /** @type {unknown} */ b) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
  if ('cell' in what) {
    const { program, key, before, after } = what.cell;
    if (!program) {
      const row = gp.everythingElse;
      if (!row || !same(/** @type {any} */ (row)[key], after)) return null;
      return { everything_else: { ...row, program: '', [key]: before } };
    }
    const i = gp.rows.findIndex((r) => sameProgram(r, program));
    if (i < 0 || !same(/** @type {any} */ (gp.rows[i])[key], after)) return null;
    return { rows: gp.rows.map((r, j) => (j === i ? { ...r, [key]: before } : r)) };
  }
  if ('removed' in what) {
    const { row, index } = what.removed;
    if (gp.rows.some((r) => sameProgram(r, row.program))) return null;
    const rows = [...gp.rows];
    rows.splice(Math.min(index, rows.length), 0, row);
    return { rows };
  }
  const i = gp.rows.findIndex((r) => sameProgram(r, what.added));
  return i < 0 ? null : { rows: gp.rows.filter((_, j) => j !== i) };
}

/** A program's key as `active` names it: lower case, without `.exe`. @param {string} program */
export const programKey = (program) => program.toLowerCase().replace(/\.exe$/, '');

/** Whether a row's program is `exe` (any case, with or without `.exe`). @param {ProfileRow} row @param {string} exe */
export const sameProgram = (row, exe) => programKey(row.program) === programKey(exe);

/** The row that applies now, by its index; -1 for Everything else; null for none. @param {NonNullable<ReturnType<typeof profilesOf>>} gp */
export function activeRow(gp) {
  if (gp.active === null) return null;
  if (gp.active === '*') return -1;
  const i = gp.rows.findIndex((r) => programKey(r.program) === gp.active);
  return i < 0 ? null : i;
}

/** A row's name: its own, the program's as the programs list it, else its file. @param {ProfileRow} row @param {AppProgram[]} programs */
export function rowName(row, programs) {
  if (row.name) return row.name;
  const p = programs.find((x) => programKey(x.exe) === programKey(row.program));
  return p && p.name !== p.exe ? p.name : row.program;
}

/** A row for a new program: everything left as it is. @param {string} program @param {string} [name] @returns {ProfileRow} */
export function newRow(program, name = '') {
  /** @type {ProfileRow} */
  const r = { program, headphones: null, microphone: null, chatmix: null, output: null };
  if (name && name !== program) r.name = name.slice(0, 64);
  return r;
}

/**
 * Whether `text` can be a row's program: a file name, not yet in the table.
 * @param {string} text @param {ProfileRow[]} rows
 * @returns {string}  Why not, or '' when it can.
 */
export function programProblem(text, rows) {
  const file = text.trim();
  if (!file) return t('program.empty');
  if (/[\\/:*?"<>|]/.test(file)) return t('program.path');
  if (rows.some((r) => sameProgram(r, file))) return t('program.twice');
  return '';
}

/* ─── Linked devices ─── */

/**
 * The Candela device a sound device belongs to.
 * @typedef {{ id: string, name: string, kind: string, battery: { percent: number | null, charging: boolean } | null }} Linked
 */

/** A sound device's `linked`, or null. @param {unknown} d @returns {Linked | null} */
export function linkedOf(d) {
  const l = isObj(d) && isObj(d.linked) ? d.linked : null;
  if (!l || typeof l.id !== 'string' || !l.id) return null;
  const b = isObj(l.battery) ? l.battery : null;
  return {
    id: l.id,
    name: typeof l.name === 'string' && l.name ? l.name : l.id,
    kind: typeof l.kind === 'string' ? l.kind : '',
    battery: b ? { percent: typeof b.percent === 'number' ? Math.round(b.percent) : null, charging: b.charging === true } : null,
  };
}

/**
 * The linked device of a sound device of `GET /api/audio/devices`, by its kind and id.
 * @param {unknown} devices @param {'output' | 'input'} kind @param {string} id
 */
export function linkedDevice(devices, kind, id) {
  const list = isObj(devices) && Array.isArray(devices[kind === 'output' ? 'outputs' : 'inputs']) ? devices[kind === 'output' ? 'outputs' : 'inputs'] : [];
  return linkedOf(list.find((d) => isObj(d) && d.id === id));
}

/** A battery in words: "80 %", "80 %, charging"; '' without one. @param {Linked['battery']} b */
export function batteryText(b) {
  if (!b || b.percent === null) return b?.charging ? t('charging') : '';
  return t(b.charging ? 'batteryCharging' : 'battery', { percent: b.percent });
}

/**
 * The linked device's page on the Devices page: its Headset tab for a headset,
 * its Microphone tab for a microphone, else its page.
 * @param {Linked} l @param {boolean} [settings]  To its settings' tab.
 */
export function linkedHref(l, settings = false) {
  const tab = !settings ? '' : l.kind === 'headset' ? '/headset' : l.kind === 'microphone' ? '/audio' : '';
  return `#/devices/${encodeURIComponent(l.id)}${tab}`;
}

/* ─── Noise removal ─── */

/** The strengths of `GET /api/micfx` (`noise_strengths`), those the page knows named in the language on show. @param {unknown} fx */
export function strengthsOf(fx) {
  const list = isObj(fx) && Array.isArray(fx.noise_strengths) ? fx.noise_strengths : [];
  return list.filter((s) => isObj(s) && typeof s.id === 'string')
    .map((s) => ({
      id: String(s.id),
      name: strengthLabel(String(s.id), s.name),
      mode: typeof s.mode === 'string' ? s.mode : 'off',
      reduction_db: typeof s.reduction_db === 'number' ? s.reduction_db : null,
    }));
}

/** A microphone of `GET /api/micfx` as the service sent it, by its id. @param {unknown} fx @param {string} id @returns {Record<string, any> | null} */
export function rawMicrophone(fx, id) {
  const list = isObj(fx) && Array.isArray(fx.microphones) ? fx.microphones : [];
  return list.find((m) => isObj(m) && m.id === id) ?? null;
}

/**
 * The name of a microphone's noise removal strength now ("Medium"); '' where
 * the service has none, and for a reduction of its own (Custom: its model then
 * says more).
 * @param {unknown} fx  `GET /api/micfx` @param {string} id
 */
export function strengthName(fx, id) {
  const now = rawMicrophone(fx, id)?.noise_strength;
  if (typeof now !== 'string' || !now || now === 'custom') return '';
  return strengthsOf(fx).find((s) => s.id === now)?.name ?? '';
}

/** The noise removal's problems the page has words for, where the service sent none. */
const HEALTH_PROBLEMS = ['not_built', 'wrong_rate', 'load_failed', 'not_loaded', 'not_called', 'not_a_number', 'silent_output', 'no_audio', 'effects_failed', 'not_applied'];

/** A problem as a clause; '' for one the page doesn't know. @param {unknown} problem */
const healthWords = (problem) => (HEALTH_PROBLEMS.includes(String(problem)) ? t(/** @type {Word} */ (`health.${problem}`)) : '');

/** A time of day from ms since 1970, as the language on show says it. @param {number} ms */
const timeOf = (ms) => formatTime(ms);

/**
 * What is wrong with a microphone's noise removal: `text` for the page, `short`
 * for its one line; null while nothing is.
 * @param {unknown} health  `plugin.noise_health`
 * @returns {{ tone: 'bad' | 'warn', text: string, short: string } | null}
 */
function trouble(health) {
  if (!isObj(health)) return null;
  const n = typeof health.restarts === 'number' ? health.restarts : 0;
  const last = isObj(health.last_restart) ? health.last_restart : null;
  if (health.state === 'not_working') {
    // The page's words for the problem, in its language; the service's (English) for one the page doesn't know.
    const said = typeof health.message === 'string' && health.message ? sentence(health.message) : '';
    const clause = healthWords(health.problem) || said || t('health.unknown');
    const what = n > 0 ? `${clause} ${t('keepsTrying', { n })}` : clause;
    return { tone: 'bad', text: t('notWorking', { what }), short: t('notWorkingShort', { what }) };
  }
  if (n > 0 && (health.state === 'working' || health.state === 'starting')) {
    const restarted = last && typeof last.at_ms === 'number' ? t('restartedAt', { n, time: timeOf(last.at_ms) }) : t('restarted', { n });
    // The first sentence is what happened; the rest is how things stand without it, and it runs again.
    const why = sentence(healthWords(last?.problem).split(/(?<=\.)\s/)[0] || (last && typeof last.reason === 'string' ? last.reason : ''));
    const again = health.state === 'working';
    return {
      tone: 'warn',
      text: [restarted, why, t(again ? 'worksAgain' : 'startsAgain')].filter(Boolean).join(' '),
      short: t(again ? 'noise.workingAgain' : 'noise.startingAgain'),
    };
  }
  return null;
}

/**
 * What the page says of a microphone's noise removal: only when something is
 * wrong (`bad`) or it restarted (`warn`); null otherwise.
 * @param {unknown} health  `plugin.noise_health`
 * @returns {{ tone: 'bad' | 'warn', text: string } | null}
 */
export function healthLine(health) {
  const told = trouble(health);
  return told && { tone: told.tone, text: told.text };
}

/**
 * How a microphone's noise removal stands, always in one short line (the page
 * keeps a line for it, so nothing moves when it changes): `short` the line,
 * `text` the whole of it (its title and what screen readers hear), `tone` ok,
 * warn, bad or plain. Before the plugin reported (`null`): that it says once an
 * app records.
 * @param {unknown} health  `plugin.noise_health` @param {boolean} [on]  Whether noise removal is on in the settings.
 * @returns {{ short: string, text: string, tone: '' | 'ok' | 'warn' | 'bad' }}
 */
export function noiseState(health, on = true) {
  if (!on) return { short: t('noise.off'), text: t('noise.offText'), tone: '' };
  if (!isObj(health)) return { short: t('noise.waiting'), text: t('noise.waitingText'), tone: '' };
  const told = trouble(health);
  if (told) return { short: told.short, text: told.text, tone: told.tone };
  switch (health.state) {
    case 'off': return { short: t('noise.offThere'), text: t('noise.offThereText'), tone: '' };
    case 'idle': return { short: t('noise.idle'), text: t('noise.idleText'), tone: '' };
    case 'starting': return { short: t('noise.starting'), text: t('noise.startingText'), tone: '' };
    case 'working': return { short: t('noise.working'), text: t('noise.workingText'), tone: 'ok' };
    default: return { short: t('noise.running'), text: t('noise.runningText'), tone: '' };
  }
}

/* ─── Test recording ─── */

/** What a take is: with the effects, with them off, or without the plugin. @typedef {'effects' | 'effects_off' | 'plain'} TakeId */

/** The takes there can be. */
const TAKES = ['effects', 'effects_off', 'plain'];

/** A take's name. @param {TakeId} id */
export const takeName = (id) => t(`take.${id}`);

/**
 * `GET /api/micfx/test-recording` as the page shows it; null when there is none
 * to make here.
 * @param {unknown} v
 */
export function recordingOf(v) {
  if (!isObj(v) || v.available !== true) return null;
  const takes = (Array.isArray(v.takes) ? v.takes : []).filter((x) => isObj(x) && TAKES.includes(x.id) && typeof x.url === 'string')
    .map((x) => ({
      id: /** @type {TakeId} */ (x.id),
      name: takeName(x.id),
      url: String(x.url),
      peak: typeof x.peak_db === 'number' ? x.peak_db : null,
    }));
  return {
    state: /** @type {'idle' | 'recording' | 'playing' | 'ready' | 'failed'} */ (['recording', 'playing', 'ready', 'failed'].includes(v.state) ? v.state : 'idle'),
    microphone: typeof v.microphone === 'string' ? v.microphone : '',
    phase: v.phase === 'effects_off' || v.phase === 'plain' ? v.phase : 'effects',
    playing: typeof v.playing === 'string' ? v.playing : '',
    seconds: typeof v.seconds === 'number' ? v.seconds : 5,
    compare: v.compare === true,
    plain: v.plain === true,
    elapsed: typeof v.elapsed_ms === 'number' ? v.elapsed_ms : 0,
    takes,
    error: typeof v.error === 'string' ? v.error : '',
  };
}

/**
 * What the test recording is doing, in words ('' when there's nothing to say).
 * @param {NonNullable<ReturnType<typeof recordingOf>>} r
 */
export function recordingLine(r) {
  if (r.state === 'recording') {
    const s = Math.max(0, Math.ceil(r.seconds - r.elapsed / 1000));
    return t(`recording.${/** @type {TakeId} */ (r.phase)}`, { s });
  }
  if (r.state === 'playing') {
    const take = r.takes.find((x) => x.id === r.playing);
    return take ? t(`playing.${take.id}`) : t('playing');
  }
  if (r.state === 'failed') return r.error ? sentence(r.error) : t('recordingFailed');
  if (r.state === 'ready') return t('recordingKept');
  return '';
}

/** A take's loudest moment in words. @param {number | null} peak */
export const peakText = (peak) => (peak === null ? t('silent')
  : t('peak', { db: `${peak > 0 ? '+' : peak < 0 ? '−' : ''}${formatNumber(Math.abs(peak), { maximumFractionDigits: 1 })} dB` }));
