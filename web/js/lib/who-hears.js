// @ts-check
// A microphone's "Who hears this" and "Set up by measuring" as the Audio page
// shows them (pages/audio/who.js, pages/audio/measure.js): the service's
// answers (`GET /api/micfx/listeners`, `/api/micfx/measure`, docs/develop/api/microphone-tests.md) read
// into plain values, and their words. Pure, so the tests check them without a
// page.

import { messages } from './i18n.js';
import { isObj } from './util.js';
import { signedDb, strengthLabel } from './micfx.js';

/** The words of both, in one place for translations. */
const t = messages('audio.lib.who-hears', {
  // How a program's recording stands: a few words, and the longer reason.
  'through.effects': 'Gets the effects',
  'throughText.effects': 'It records through Candela’s effects.',
  'through.some': 'Maybe not all',
  'throughText.some': 'Candela’s plugin runs for fewer recordings than programs record: a program asking for “raw” sound skips it. Which one isn’t known.',
  'through.around': 'Goes around them',
  'throughText.around': 'It records while Candela’s plugin processes nothing: it takes the microphone past Windows’ sound effects (exclusive mode, for one). Turn off exclusive or “raw” input in that program.',
  'through.checking': 'Checking…',
  'throughText.checking': 'It just started recording.',
  'through.no_plugin': 'Without effects',
  'throughText.no_plugin': 'Candela’s plugin isn’t on this microphone.',
  'through.effects_off': 'Effects off',
  'throughText.effects_off': 'This microphone’s effects are off.',
  'through.paused': 'Paused',
  'throughText.paused': 'The effects are off for a moment while Candela measures or records a comparison.',
  'through.passthrough': 'Untouched',
  'throughText.passthrough': 'Candela’s plugin runs but passes the sound untouched: see the effects’ status.',
  // A program on another input: where, and what to do.
  on: 'on {input}',
  onWaveLink: 'on {input}, through Wave Link',
  waveEffects: 'Wave Link records {mic} with Candela’s effects and passes it on to {name}.',
  waveOther: 'Wave Link records {mic} and passes it on to {name}. {text}',
  choose: 'Choose {mic} in {name} to give it the effects.',
  chooseAdded: '{input} has Candela’s plugin with its own settings. Choose {mic} in {name} to give it the effects, or set up {input}’s effects too.',
  chooseCanAdd: 'Choose {mic} in {name} to give it the effects, or add Candela’s plugin to {input} on its own page.',
  chooseCannotAdd: 'Choose {mic} in {name} to give it the effects: Candela’s plugin can’t go on {input}.',
  chooseCannotAddWhy: 'Choose {mic} in {name} to give it the effects: Candela’s plugin can’t go on {input} ({why}).',
  otherEffects: 'Other effects',
  notThese: 'Not these effects',
  notKnown: 'Which programs record isn’t known.',
  nobody: 'No program records from this microphone now.',
  chatHint: '{name} gets Candela’s effects: turn off its own noise suppression, echo cancellation and automatic gain, and set its input volume back to its default.',
  // Set up by measuring: the microphone's own gain.
  right: 'Right as it is.',
  // Where a microphone has no name: "Turn … gain dial up".
  microphone: 'the microphone',
  up: 'Turn it up about {db} dB.',
  down: 'Turn it down about {db} dB.',
  windowsTo: 'Its level in Windows to {db}.',
  windowsToNow: 'Its level in Windows to {db} (now {now}).',
  deviceTo: '{name}’s gain to {db}.',
  deviceToNow: '{name}’s gain to {db} (now {now}).',
  highest: 'That is as high as it goes: the automatic volume makes up the last {db} dB.',
  lowest: 'That is as low as it goes: the automatic volume takes off the last {db} dB.',
  dialUp: 'Turn {name}’s gain dial up, about {db} dB: Candela doesn’t set it.',
  dialDown: 'Turn {name}’s gain dial down, about {db} dB: Candela doesn’t set it.',
  waveLinkUp: 'In Wave Link, turn this microphone’s gain up about {db} dB: while Wave Link runs it keeps the gain.',
  waveLinkDown: 'In Wave Link, turn this microphone’s gain down about {db} dB: while Wave Link runs it keeps the gain.',
  elsewhereUp: 'Turn the microphone’s gain up about {db} dB where it is set.',
  elsewhereDown: 'Turn the microphone’s gain down about {db} dB where it is set.',
  'row.gain': 'Microphone gain',
  'row.volume': 'Volume',
  'row.noise': 'Noise removal',
  'row.gate': 'Gate',
  volumeTo: 'Automatic, aiming at {db}',
  gateOff: 'Off: noise removal quiets the pauses',
  levels: 'Room {room} · voice peaks {peak} · {apart} dB apart (before any effect)',
  tooFar: 'Your voice is only {db} dB above the room: no setting fixes that. Bring the microphone closer to your mouth (about a hand’s width), then measure again.',
  quiet: 'Stay quiet… {s} s',
  voice: 'Talk normally, as in a call… {s} s',
  failed: 'Couldn’t measure.',
  failedWhy: 'Couldn’t measure: {why}',
});

/** @typedef {'effects' | 'some' | 'around' | 'checking' | 'no_plugin' | 'effects_off' | 'paused' | 'passthrough'} Through */
/** @typedef {{ exe: string, name: string, icon: string, through: Through, chat: boolean }} Listener */
/** @typedef {{ exe: string, name: string, icon: string, chat: boolean, input: string, inputName: string,
 *   plugin: 'added' | 'can_add' | 'cannot_add' | 'unknown', pluginWhy: string, via: 'wavelink' | '' }} Elsewhere */
/** @typedef {{ microphone: string, listed: boolean, why: string, programs: Listener[], elsewhere: Elsewhere[],
 *   wavelink: { running: boolean, records: Through | null } }} Listeners */
/** @typedef {'' | 'ok' | 'warn' | 'muted'} Tone */

const THROUGH = /** @type {Through[]} */ (['effects', 'some', 'around', 'checking', 'no_plugin', 'effects_off', 'paused', 'passthrough']);
const PLUGIN = /** @type {Elsewhere['plugin'][]} */ (['added', 'can_add', 'cannot_add', 'unknown']);

const str = (/** @type {unknown} */ v) => (typeof v === 'string' ? v : '');
/** A program's icon: only the service's own addresses. @param {unknown} v */
const iconOf = (v) => (typeof v === 'string' && v.startsWith('/api/audio/apps/') ? v : '');

/**
 * `GET /api/micfx/listeners` read; null for anything else.
 * @param {unknown} v
 * @returns {Listeners | null}
 */
export function listenersOf(v) {
  if (!isObj(v) || typeof v.microphone !== 'string') return null;
  const rows = (/** @type {unknown} */ x) => (Array.isArray(x) ? x.filter((r) => isObj(r) && typeof r.exe === 'string' && r.exe) : []);
  const wl = isObj(v.wavelink) ? v.wavelink : {};
  return {
    microphone: v.microphone,
    listed: v.listed === true,
    why: str(v.why),
    programs: rows(v.programs).map((/** @type {any} */ p) => ({
      exe: p.exe, name: str(p.name) || p.exe, icon: iconOf(p.icon),
      through: THROUGH.includes(p.through) ? p.through : 'checking', chat: p.chat === true,
    })),
    elsewhere: rows(v.elsewhere).map((/** @type {any} */ p) => ({
      exe: p.exe, name: str(p.name) || p.exe, icon: iconOf(p.icon), chat: p.chat === true,
      input: str(p.input), inputName: str(p.input_name) || str(p.input),
      plugin: PLUGIN.includes(p.plugin) ? p.plugin : 'unknown', pluginWhy: str(p.plugin_why), via: p.via === 'wavelink' ? 'wavelink' : '',
    })),
    wavelink: { running: wl.running === true, records: THROUGH.includes(/** @type {any} */ (wl).records) ? /** @type {any} */ (wl).records : null },
  };
}

/** The tone of how a program's recording stands. @type {Record<Through, Tone>} */
const TONES = { effects: 'ok', some: 'warn', around: 'warn', checking: 'muted', no_plugin: 'muted', effects_off: 'muted', paused: 'muted', passthrough: 'warn' };

/**
 * How a program's recording stands: a few words, its tone, and the longer reason.
 * @param {Through} how
 * @returns {{ label: string, tone: Tone, text: string }}
 */
export function throughWords(how) {
  const known = Object.hasOwn(TONES, how) ? how : 'checking';
  return { label: t(`through.${known}`), tone: TONES[known], text: t(`throughText.${known}`) };
}

/**
 * What a program recording from another input should do, in one line.
 * @param {Elsewhere} e @param {string} mic  This microphone's name.
 * @param {Through | null} wave  How Wave Link records this microphone, when it does.
 * @returns {{ label: string, text: string, tone: Tone, chip: string }}
 */
export function elsewhereWords(e, mic, wave) {
  const said = { mic, name: e.name, input: e.inputName, why: e.pluginWhy };
  if (e.via === 'wavelink' && wave) {
    const how = throughWords(wave);
    return {
      label: t('onWaveLink', said), tone: how.tone, chip: how.label,
      text: wave === 'effects' ? t('waveEffects', said) : t('waveOther', { ...said, text: how.text }),
    };
  }
  const text = e.plugin === 'added' ? t('chooseAdded', said)
    : e.plugin === 'can_add' ? t('chooseCanAdd', said)
      : e.plugin === 'cannot_add' ? t(e.pluginWhy ? 'chooseCannotAddWhy' : 'chooseCannotAdd', said) : t('choose', said);
  return { label: t('on', said), text, tone: 'warn', chip: t(e.plugin === 'added' ? 'otherEffects' : 'notThese') };
}

/** The line where no program is listed. @param {Listeners} l */
export function emptyWords(l) {
  if (!l.listed) return l.why ? `${l.why[0].toUpperCase()}${l.why.slice(1).replace(/\.$/, '')}.` : t('notKnown');
  return t('nobody');
}

/**
 * The chat programs whose hint shows: recording through the effects, not
 * dismissed in this browser.
 * @param {Listeners} l @param {string[]} dismissed  Program files.
 * @returns {Listener[]}
 */
export function chatHints(l, dismissed) {
  const gone = new Set(dismissed.map((d) => d.toLowerCase()));
  const seen = new Set();
  return l.programs.filter((p) => {
    const key = p.exe.toLowerCase();
    if (!p.chat || p.through !== 'effects' || gone.has(key) || seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

/** The hint for a chat program. @param {string} name */
export const chatHint = (name) => t('chatHint', { name });

/* ─── Set up by measuring ─── */

/** @typedef {'windows' | 'device' | 'dial' | 'wavelink' | 'unknown'} GainPlace */
/** @typedef {{ roomDb: number, voiceDb: number, peakDb: number, distanceDb: number, tooFar: boolean, changeDb: number,
 *   toDb: number | null, shortDb: number, noise: string, targetDb: number, gateOn: boolean, gateDb: number,
 *   place: GainPlace, gainName: string, nowDb: number | null, apply: Record<string, unknown> }} MeasureResult */
/** @typedef {{ available: boolean, why: string, state: 'idle' | 'quiet' | 'voice' | 'done' | 'failed', microphone: string,
 *   bypass: boolean, elapsed: number, phaseMs: number, quietMs: number, voiceMs: number, result: MeasureResult | null,
 *   problem: string, error: string }} Measure */

const num = (/** @type {unknown} */ v, /** @type {number} */ d = 0) => (typeof v === 'number' && Number.isFinite(v) ? v : d);

/**
 * `GET /api/micfx/measure` read; null for anything else.
 * @param {unknown} v
 * @returns {Measure | null}
 */
export function measureOf(v) {
  if (!isObj(v) || typeof v.available !== 'boolean') return null;
  const state = /** @type {Measure['state']} */ (['quiet', 'voice', 'done', 'failed'].includes(v.state) ? v.state : 'idle');
  return {
    available: v.available,
    why: str(v.why),
    state,
    microphone: str(v.microphone),
    bypass: v.bypass === true,
    elapsed: num(v.elapsed_ms),
    phaseMs: num(v.phase_ms),
    quietMs: num(v.quiet_ms, 4000),
    voiceMs: num(v.voice_ms, 6000),
    result: state === 'done' ? resultOf(v.result) : null,
    problem: str(v.problem),
    error: str(v.error),
  };
}

/** @param {unknown} r @returns {MeasureResult | null} */
function resultOf(r) {
  if (!isObj(r) || !isObj(r.levels) || !isObj(r.advice) || !isObj(r.gain) || !isObj(r.apply)) return null;
  const { levels: l, advice: a, gain: g } = /** @type {any} */ (r);
  const places = /** @type {GainPlace[]} */ (['windows', 'device', 'dial', 'wavelink', 'unknown']);
  return {
    roomDb: num(l.room_db), voiceDb: num(l.voice_db), peakDb: num(l.voice_peak_db),
    distanceDb: num(a.distance_db), tooFar: a.too_far === true, changeDb: num(a.gain_change_db),
    toDb: typeof a.gain_to_db === 'number' ? a.gain_to_db : null, shortDb: num(a.gain_short_db),
    noise: str(a.noise_strength) || 'medium', targetDb: num(a.target_db, -20), gateOn: a.gate_on === true, gateDb: num(a.gate_threshold_db),
    place: places.includes(g.place) ? g.place : 'unknown', gainName: str(g.name), nowDb: typeof g.now_db === 'number' ? g.now_db : null,
    apply: /** @type {Record<string, unknown>} */ (r.apply),
  };
}

/** Decibels, whole, without their sign: the text says up or down. @param {number} db */
const whole = (db) => Math.round(Math.abs(db));

/**
 * The microphone's own gain, as the result says to set it: the line, and
 * whether Apply sets it.
 * @param {MeasureResult} r
 * @returns {{ text: string, sets: boolean }}
 */
export function gainWords(r) {
  if (r.changeDb === 0) return { text: t('right'), sets: false };
  const up = r.changeDb > 0;
  const said = { db: whole(r.changeDb), name: r.gainName || t('microphone') };
  switch (r.place) {
    case 'windows':
    case 'device': {
      if (r.toDb === null) return { text: t(up ? 'up' : 'down', said), sets: false };
      const to = { name: r.gainName, db: signedDb(r.toDb), now: signedDb(r.nowDb ?? 0) };
      const text = r.place === 'device' && r.gainName
        ? t(r.nowDb === null ? 'deviceTo' : 'deviceToNow', to)
        : t(r.nowDb === null ? 'windowsTo' : 'windowsToNow', to);
      // What the gain's range leaves of the move: the automatic volume does the rest.
      const rest = r.shortDb > 0.5 ? t('highest', { db: whole(r.shortDb) }) : r.shortDb < -0.5 ? t('lowest', { db: whole(r.shortDb) }) : '';
      return { text: rest ? `${text} ${rest}` : text, sets: true };
    }
    case 'dial': return { text: t(up ? 'dialUp' : 'dialDown', said), sets: false };
    case 'wavelink': return { text: t(up ? 'waveLinkUp' : 'waveLinkDown', said), sets: false };
    default: return { text: t(up ? 'elsewhereUp' : 'elsewhereDown', said), sets: false };
  }
}

/** The rows of the advice, in their order. */
export const ADVICE = /** @type {const} */ (['gain', 'volume', 'noise', 'gate']);

/** What a row of the advice sets. @param {typeof ADVICE[number]} key */
export const adviceLabel = (key) => t(`row.${key}`);

/**
 * The result's rows: what each setting becomes.
 * @param {MeasureResult} r
 * @returns {{ key: string, label: string, value: string }[]}
 */
export function adviceRows(r) {
  const values = {
    gain: gainWords(r).text,
    volume: t('volumeTo', { db: signedDb(r.targetDb) }),
    noise: strengthLabel(r.noise),
    gate: t('gateOff'),
  };
  return ADVICE.map((key) => ({ key, label: adviceLabel(key), value: values[key] }));
}

/** The levels measured, in one line. @param {MeasureResult} r */
export const levelsLine = (r) => t('levels', { room: signedDb(r.roomDb), peak: signedDb(r.peakDb), apart: Math.round(r.distanceDb) });

/** Under ~10 dB apart: no setting fixes it. @param {MeasureResult} r */
export const tooFarWords = (r) => t('tooFar', { db: Math.round(r.distanceDb) });

/**
 * What the measurement is doing, in one line, and how far through it is (0…1).
 * @param {Measure} m
 * @returns {{ text: string, share: number }}
 */
export function measureLine(m) {
  if (m.state === 'quiet' || m.state === 'voice') {
    const total = Math.max(1, m.phaseMs || (m.state === 'quiet' ? m.quietMs : m.voiceMs));
    const s = Math.max(0, Math.ceil((total - m.elapsed) / 1000));
    const share = Math.min(1, Math.max(0, m.elapsed / total));
    return { text: t(m.state, { s }), share };
  }
  if (m.state === 'failed') return { text: m.error ? t('failedWhy', { why: m.error }) : t('failed'), share: 0 };
  return { text: '', share: 0 };
}

/**
 * The change Apply sends (`PATCH /api/micfx` besides the microphone), and
 * what its Undo adds to put the microphone's gain back.
 * @param {MeasureResult} r
 * @returns {{ change: Record<string, unknown>, undoAlso: Record<string, unknown> | null }}
 */
export function applyOf(r) {
  const a = r.apply;
  /** @type {Record<string, unknown>} */
  const change = {};
  if (isObj(a.settings)) change.settings = a.settings;
  if (typeof a.noise_strength === 'string') change.noise_strength = a.noise_strength;
  const sets = typeof a.microphone_gain_db === 'number';
  if (sets) change.microphone_gain_db = a.microphone_gain_db;
  return { change, undoAlso: sets && r.nowDb !== null ? { microphone_gain_db: r.nowDb } : null };
}
