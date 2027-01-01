// @ts-check
// The Audio page's Mixer (pages/audio/mixes.js), from `GET /api/mixes`
// (candela-daemon/src/mixes.rs): the microphone the stream mix goes out of, the
// channels with their stream and monitor levels and their state, and what can
// be added as a channel. Pure helpers, so the tests can check them without a
// page.

import { messages, said } from './i18n.js';
import { isObj } from './util.js';

/** The words of the channels and what can be added, in one place for translations. */
const t = messages('audio.lib.mixes', {
  'state.running': 'In the mix',
  'state.waiting': 'Waiting',
  'state.held_back': 'Held back',
  'state.failed': 'Failed',
  'state.unsupported': 'Not available here',
  'state.not_recordable': 'Can’t be recorded',
  'state.resting': 'Resting',
  'kind.app': 'Program',
  'kind.output': 'Output',
  'kind.input': 'Input',
  kindOf: '{kind} · {name}',
  unknown: 'The stream mix’s state isn’t known yet.',
  none: 'None',
  notConnected: '{name} (not connected)',
  cable: 'Virtual cable',
  toMicrophone: 'The microphone (Candela’s audio plugin adds it)',
  toCable: '{name} (virtual cable)',
  notFound: '{name} (not found)',
  default: 'Default',
  'why.channel': 'A channel already',
  'why.records': 'Records {name}: it would hear itself back',
  'why.recordsMicrophone': 'Records the microphone: it would hear itself back',
  'why.capture': 'One program’s sound can’t be captured here',
  'why.cable': 'The virtual cable the stream mix goes into',
  'why.voice': 'Your voice: in the mix already',
  'why.microphone': 'The microphone the stream mix goes out of',
  // What the service says (mixes.rs, candela-audio's mixes/), word for word: `said` finds a sentence by them.
  'said.choose': 'Choose the microphone the stream mix goes out of.',
  'said.noPlugin': 'The stream mix goes out through Candela\'s audio plugin: {why}.',
  'said.notOn': 'Candela\'s audio plugin isn\'t on {mic}: add it on {mic}\'s page (Audio › Devices), then the stream mix is added to it.',
  'said.notLoaded': 'Candela\'s audio plugin on {mic} hasn\'t started yet{why}.',
  'said.refused': 'Candela\'s audio plugin isn\'t working on {mic}: {why} (see its page under Audio › Devices).',
  'said.addChannel': 'Add a channel: its sound goes into the stream mix of {mic}.',
  'said.notRunning': 'The stream mix isn\'t running: {why}.',
  'said.added': 'Stream mix is added to {mic}.',
  'said.cantReach': 'Candela can\'t reach its audio plugin on {mic}: {why}.',
  'said.cantShare': 'Candela can\'t share the stream mix with its audio plugin on {mic}: {why}.',
  'said.idle': 'Stream mix is added to {mic} whenever a program records it (none does now).',
  'said.cableIdle': 'Stream mix goes into {name}.',
  'said.cableResting': 'Stream mix goes into {name} whenever a program records it from {out} (none does now).',
  'said.resting': 'No program records the stream mix now; it opens again as soon as one does',
  'said.cableFailed': 'The stream mix can\'t be played into {name}: {why}.',
  'said.noCable': '{name} isn\'t there: install it from VB-Audio\'s page (Modules › Virtual cable), or let the stream mix go out of the microphone.',
  'said.cableEmpty': 'Choose your microphone or add a channel: they go into {name}.',
  'said.cableNoVoice': 'Stream mix plays into {name}: programs record it from {out}. Your voice isn\'t in it: {why}.',
  'said.cableVoiceYet': 'Stream mix plays into {name}: programs record it from {out}. Your voice isn\'t in it yet.',
  'said.cable': 'Stream mix plays into {name}: programs record it from {out}.',
  'said.outputRecords': '{program} plays on {output} and records {mic}, so {output} stays out of the stream mix: everyone {program} sends your voice to would hear themselves back',
  'said.records': '{name} records {mic}, so it stays out of the stream mix: everyone it sends your voice to would hear themselves back',
  'said.isMicrophone': '{mic} is the microphone the stream mix goes out of; it can\'t be a channel too',
  'said.isCable': '{name} is the virtual cable the stream mix goes into; it can\'t be a channel too',
  'said.appOff': '{name} isn\'t running',
  'said.notConnected': '{name} isn\'t connected',
  'said.protected': 'Windows plays {name}\'s sound but doesn\'t let Candela record it (a call\'s audio, or protected content)',
  'said.oldWindows': 'one program\'s sound can be captured from Windows 10 version 2004 on (build {build}); this is build {now}',
});

/** A sentence of the service about the mixes, in the language on show. @param {string} text */
const saidOf = (text) => said('audio.lib.mixes', 'said.', text);

/** @typedef {'app' | 'output' | 'input'} SourceKind */

/** A fader: a level 0..1 and a mute. @typedef {{ level: number, muted: boolean }} Fader */

/**
 * A channel as the tab shows it.
 * @typedef {object} MixChannel
 * @property {string} id
 * @property {string} name
 * @property {SourceKind} kind
 * @property {string} source  The program file or the device's id.
 * @property {string} detail  What it is, under its name ("Program · spotify.exe").
 * @property {Fader} stream
 * @property {Fader | null} monitor  A program's own Windows level; none for an output or an input.
 * @property {string} state
 * @property {{ text: string, tone: '' | 'ok' | 'warn' | 'bad' }} chip
 * @property {string} why
 */

/** A line of the tab: its text and the colour of its dot. @typedef {{ text: string, kind: '' | 'ok' | 'warn' | 'bad' }} MixLine */

/** The key of a channel's meter in the levels the page paints. @param {string} id */
export const channelKey = (id) => `channel:${id}`;

/** The key of the stream mix's meter. */
export const MIX_KEY = 'mix';

/** The colour of each channel state's chip. */
const STATES = /** @type {const} */ ({ running: 'ok', waiting: '', held_back: 'warn', failed: 'bad', unsupported: 'warn', not_recordable: 'warn', resting: '' });

/** What the stream mix's state colours its line. */
const LINE_KINDS = /** @type {Record<string, '' | 'ok' | 'warn' | 'bad'>} */ ({
  added: 'ok',
  idle: 'ok',
  no_microphone: '',
  no_channels: '',
  no_plugin: 'warn',
  plugin_not_loaded: 'warn',
  plugin_refused: 'bad',
  unreachable: 'bad',
  failed: 'bad',
  unavailable: 'warn',
  cable: 'ok',
  no_cable: 'warn',
});

/** Whether the mixes are there to use: the Audio effects module is on. @param {unknown} v */
export const mixesInstalled = (v) => isObj(v) && v.installed === true;

/** A fader from what the service sent; full and on when it makes no sense. @param {unknown} f @returns {Fader} */
export function faderOf(f) {
  const o = isObj(f) ? f : {};
  const level = typeof o.level === 'number' && Number.isFinite(o.level) ? Math.min(1, Math.max(0, o.level)) : 1;
  return { level, muted: o.muted === true };
}

/**
 * The channels of `GET /api/mixes`, as the tab shows them.
 * @param {unknown} v
 * @returns {MixChannel[]}
 */
export function channelsOf(v) {
  const list = isObj(v) && Array.isArray(v.channels) ? v.channels : [];
  /** @type {MixChannel[]} */
  const out = [];
  for (const c of list) {
    if (!isObj(c) || typeof c.id !== 'string' || !isObj(c.source)) continue;
    const kind = /** @type {SourceKind} */ (['app', 'output', 'input'].includes(c.source.kind) ? c.source.kind : 'input');
    const source = kind === 'app' ? String(c.source.exe ?? '') : String(c.source.id ?? '');
    const name = typeof c.name === 'string' && c.name ? c.name : source;
    const state = /** @type {keyof typeof STATES} */ (typeof c.state === 'string' && Object.hasOwn(STATES, c.state) ? c.state : 'waiting');
    const device = kind === 'app' ? source : deviceName(v, kind, source);
    out.push({
      id: c.id,
      name,
      kind,
      source,
      detail: device && device !== name ? t('kindOf', { kind: t(`kind.${kind}`), name: device }) : t(`kind.${kind}`),
      stream: faderOf(c.stream),
      monitor: kind === 'app' ? faderOf(c.monitor) : null,
      state,
      chip: { text: t(`state.${state}`), tone: STATES[state] },
      why: typeof c.why === 'string' ? saidOf(c.why) : '',
    });
  }
  return out;
}

/** A device's name in the lists of `GET /api/mixes`, or ''. @param {unknown} v @param {SourceKind} kind @param {string} id */
function deviceName(v, kind, id) {
  const list = isObj(v) && Array.isArray(v[kind === 'output' ? 'outputs' : 'inputs']) ? v[kind === 'output' ? 'outputs' : 'inputs'] : [];
  const d = list.find((/** @type {unknown} */ x) => isObj(x) && x.id === id);
  return d && typeof d.name === 'string' ? d.name : '';
}

/**
 * The line over the tab: the stream mix added to the microphone, or why not.
 * @param {unknown} v
 * @returns {MixLine}
 */
export function streamLine(v) {
  const s = isObj(v) && isObj(v.stream_mix) ? v.stream_mix : {};
  const text = typeof s.text === 'string' && s.text ? saidOf(s.text) : t('unknown');
  const state = typeof s.state === 'string' ? s.state : '';
  return { text, kind: LINE_KINDS[state] ?? '' };
}

/**
 * The microphones to choose from: none, those listed, and the chosen one when it
 * isn't connected (by the name it had).
 * @param {unknown} v
 * @returns {{ id: string, name: string }[]}
 */
export function microphoneChoices(v) {
  const inputs = isObj(v) && Array.isArray(v.inputs) ? v.inputs.filter((/** @type {unknown} */ d) => isObj(d) && typeof d.id === 'string') : [];
  /** @type {{ id: string, name: string }[]} */
  const out = [{ id: '', name: t('none') }];
  for (const d of inputs) out.push({ id: d.id, name: typeof d.name === 'string' && d.name ? d.name : d.id });
  const mic = isObj(v) && isObj(v.microphone) ? v.microphone : null;
  if (mic && typeof mic.id === 'string' && mic.id && !out.some((d) => d.id === mic.id)) {
    out.push({ id: mic.id, name: t('notConnected', { name: typeof mic.name === 'string' && mic.name ? mic.name : mic.id }) });
  }
  return out;
}

/**
 * Where the stream mix goes out of: `microphone` (added to it by Candela's
 * audio plugin) or `cable` (played into a virtual cable, VB-CABLE).
 * @param {unknown} v
 * @returns {'microphone' | 'cable'}
 */
export const outputOf = (v) => (isObj(v) && v.output === 'cable' ? 'cable' : 'microphone');

/**
 * A virtual cable as `GET /api/mixes` gives it: what to call it, the id of the
 * end it is played into, and the names of both ends.
 * @typedef {{ id: string, name: string, playback: string, recording: string, connected: boolean }} MixCable
 */

/** @param {unknown} c @returns {MixCable | null} */
function cableFrom(c) {
  if (!isObj(c) || typeof c.id !== 'string' || !c.id) return null;
  const end = (/** @type {unknown} */ e) => (isObj(e) && typeof e.name === 'string' ? e.name : '');
  return { id: c.id, name: typeof c.name === 'string' && c.name ? c.name : t('cable'), playback: end(c.playback), recording: end(c.recording), connected: c.connected !== false };
}

/** The virtual cable chosen (kept while the mix goes out of the microphone too), or null. @param {unknown} v */
export const cableOf = (v) => (isObj(v) ? cableFrom(v.cable) : null);

/** The virtual cables found that the stream mix can go into, VB-CABLE first. @param {unknown} v @returns {MixCable[]} */
export function cablesOf(v) {
  const list = isObj(v) && Array.isArray(v.cables) ? v.cables : [];
  return list.map(cableFrom).filter((c) => c !== null);
}

/**
 * The choices of where the stream mix goes out of: the microphone, then each
 * virtual cable found (and the chosen one while it isn't there); empty when no
 * cable is found and none is chosen, so there is nothing to choose.
 * @param {unknown} v
 * @returns {{ value: string, label: string }[]}
 */
export function outputChoices(v) {
  const found = cablesOf(v);
  const chosen = outputOf(v) === 'cable' ? cableOf(v) : null;
  if (!found.length && !chosen) return [];
  const out = [{ value: 'microphone', label: t('toMicrophone') }];
  for (const c of found) out.push({ value: `cable:${c.id}`, label: t('toCable', { name: c.name }) });
  if (chosen && !found.some((c) => c.id === chosen.id)) out.push({ value: `cable:${chosen.id}`, label: t('notFound', { name: chosen.name }) });
  return out;
}

/** The name of the virtual cable a choice of `outputChoices` is; '' for the microphone. @param {unknown} v @param {string} value */
export const cableName = (v, value) => [...cablesOf(v), cableOf(v)].find((c) => c && `cable:${c.id}` === value)?.name ?? '';

/** The choice now, as `outputChoices` names it. @param {unknown} v */
export function outputChoice(v) {
  const c = cableOf(v);
  return outputOf(v) === 'cable' && c ? `cable:${c.id}` : 'microphone';
}

/** The body of `PATCH /api/mixes` for a choice of `outputChoices`. @param {string} value */
export const outputBody = (value) => (value.startsWith('cable:') ? { output: 'cable', cable: value.slice('cable:'.length) } : { output: 'microphone' });

/**
 * What programs record the stream mix from: the cable's recording end ("CABLE
 * Output"), or the microphone; '' when neither is known.
 * @param {unknown} v
 */
export function recordedName(v) {
  const c = outputOf(v) === 'cable' ? cableOf(v) : null;
  if (c) return c.recording || c.name;
  return isObj(v) && isObj(v.microphone) && typeof v.microphone.name === 'string' ? v.microphone.name : '';
}

/** The chosen microphone's id, or ''. @param {unknown} v */
export const microphoneOf = (v) => (isObj(v) && isObj(v.microphone) && typeof v.microphone.id === 'string' ? v.microphone.id : '');

/**
 * Something that can be added as a channel: its source, what to call it, and
 * why it can't be added (then `why` is set).
 * @typedef {{ kind: SourceKind, id: string, name: string, detail: string, why: string, playing: boolean }} Addable
 */

/**
 * What can be added as a channel, by kind: the programs with sound open (the
 * playing ones first), the outputs, and the inputs but the microphone; each
 * with why it can't be when it can't (it records the microphone, it is a
 * channel already, it is the microphone, Windows can't capture one program).
 * @param {unknown} v  `GET /api/mixes`
 * @param {unknown} programs  `GET /api/mixes/programs`
 * @returns {{ apps: Addable[], outputs: Addable[], inputs: Addable[] }}
 */
export function addables(v, programs) {
  const channels = channelsOf(v);
  const taken = (/** @type {SourceKind} */ kind, /** @type {string} */ id) => channels.some((c) => c.kind === kind && c.source.toLowerCase() === id.toLowerCase());
  const mic = microphoneOf(v);
  const micName = recordedName(v);
  const cable = outputOf(v) === 'cable' ? cableOf(v) : null;
  /** @type {string[]} */
  const cableIds = cable ? [cable.id.toLowerCase()] : [];
  const recordingId = cable && isObj(v) && isObj(v.cable) && isObj(v.cable.recording) && typeof v.cable.recording.id === 'string' ? v.cable.recording.id.toLowerCase() : '';
  if (recordingId) cableIds.push(recordingId);
  const appCapture = !(isObj(v) && v.app_capture === false);
  const appWhy = captureProblem(v) || t('why.capture');
  const list = isObj(programs) && Array.isArray(programs.programs) ? programs.programs : [];
  /** @type {Addable[]} */
  const apps = list
    .filter((/** @type {unknown} */ p) => isObj(p) && typeof p.exe === 'string' && p.exe)
    .map((/** @type {any} */ p) => ({
      kind: /** @type {SourceKind} */ ('app'),
      id: p.exe,
      name: typeof p.name === 'string' && p.name ? p.name : p.exe,
      detail: p.exe,
      playing: p.playing === true,
      why: taken('app', p.exe) ? t('why.channel')
        : p.records_microphone === true ? (micName ? t('why.records', { name: micName }) : t('why.recordsMicrophone'))
          : !appCapture ? appWhy : '',
    }))
    .sort((/** @type {Addable} */ a, /** @type {Addable} */ b) => Number(b.playing) - Number(a.playing) || a.name.localeCompare(b.name));
  const devices = (/** @type {'output' | 'input'} */ kind) => {
    const key = kind === 'output' ? 'outputs' : 'inputs';
    const all = isObj(v) && Array.isArray(v[key]) ? v[key] : [];
    return all
      .filter((/** @type {unknown} */ d) => isObj(d) && typeof d.id === 'string')
      .map((/** @type {any} */ d) => ({
        kind,
        id: d.id,
        name: typeof d.name === 'string' && d.name ? d.name : d.id,
        detail: d.default === true ? t('default') : '',
        playing: false,
        why: taken(kind, d.id) ? t('why.channel')
          : cableIds.includes(d.id.toLowerCase()) ? t('why.cable')
            : kind === 'input' && mic && d.id.toLowerCase() === mic.toLowerCase() ? t(cable ? 'why.voice' : 'why.microphone') : '',
      }));
  };
  return { apps, outputs: devices('output'), inputs: devices('input') };
}

/** Why one program's sound can't be captured here, or ''. @param {unknown} v */
export const captureProblem = (v) => (isObj(v) && v.app_capture === false && typeof v.app_capture_why === 'string' ? sentenceStart(saidOf(v.app_capture_why)) : '');

/** `text` with a capital first. @param {string} text */
const sentenceStart = (text) => text.charAt(0).toUpperCase() + text.slice(1);

/**
 * The body of `POST /api/mixes/channels` for something to add.
 * @param {Addable} a
 */
export const addBody = (a) => ({ source: a.kind === 'app' ? { kind: 'app', exe: a.id } : { kind: a.kind, id: a.id } });

/**
 * A level for the page's meters from `GET /api/mixes/levels`: a channel's by its
 * key (`channel:<id>`), the mix's by `mix`; 0 when there is none.
 * @param {unknown} levels @param {string} key
 */
export function mixLevelOf(levels, key) {
  if (!isObj(levels)) return 0;
  const v = key === MIX_KEY ? levels.mix : isObj(levels.channels) ? levels.channels[key.slice('channel:'.length)] : undefined;
  return typeof v === 'number' && Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0;
}

/**
 * What a fader shows as a share: muted shows 0 % greyed, but keeps its level.
 * @param {Fader} f
 */
export const percentOf = (f) => `${Math.round(f.level * 100)} %`;
