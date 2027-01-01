// Candela's own audio effects (the Audio page's Devices, and each device's
// page there): what they show from `GET /api/micfx`: whether
// the Audio effects module is on, the status line, each microphone's and
// output's effects, Candela's audio plugin on each (Windows: its state in plain
// words, its buttons and what to know), the chip a device's row shows, the
// stages of each chain in their order with their values, each value's limits,
// and the warning when a microphone's sound arrives clipped. Pure helpers, so
// the tests can check them without a page.

import { formatNumber, messages } from './i18n.js';
import { isObj } from './util.js';

/** The words of the effects, in one place for translations. */
const t = messages('audio.lib.micfx', {
  'stage.input_gain': 'Input gain',
  'stageText.input_gain': 'Louder or quieter before everything else, so the gate, the compressor and the limiter work on the level you set.',
  'stage.low_cut': 'Low cut',
  'stageText.low_cut': 'Takes out rumble and handling noise below the voice.',
  'stage.declick': 'Click removal',
  'stageText.declick': 'Takes out mouse and keyboard clicks, between words and while you speak; the voice’s own t, k, p and s stay.',
  'stage.noise': 'Noise removal',
  'stageText.noise': 'Takes out steady noise: fans, hum, the room. Light (RNNoise): little CPU. Strong: better, more CPU.',
  'stage.gate': 'Noise gate',
  'stageText.gate': 'Turns the background down while you don’t speak, and is open again before your first word. Voice: opens when your voice stands out from the background noise (and passes the threshold). Level: opens when the sound passes the threshold.',
  'stage.eq': 'Equaliser',
  'stageText.eq': 'Up to ten bands: peaks, shelves and cuts.',
  'stageText.eqOutput': 'Up to ten bands: peaks, shelves and cuts, the same on every channel.',
  'stage.compressor': 'Compressor',
  'stageText.compressor': 'Evens out loud and quiet words; its make-up gain brings them back up.',
  'stageText.compressorOutput': 'Evens out loud and quiet parts, all channels together: whispers up, explosions down.',
  'stage.limiter': 'Limiter',
  'stageText.limiter': 'The last stage: never lets the sound past its ceiling. Off, it still keeps it under full scale.',
  'stageText.limiterOutput': 'Never lets the sound past its ceiling.',
  'stage.gain': 'Output gain',
  'stageText.gain': 'Louder or quieter, after everything else.',
  'stage.pre_gain': 'Before the equaliser',
  'stageText.pre_gain': 'Quieter or louder before the equaliser, so its boosts don’t push the compressor and the limiter. An imported preamp goes here.',
  // Stages a newer service is likely to add.
  'stage.autoVolume': 'Auto volume',
  'stage.expander': 'Expander',
  'stage.deesser': 'De-esser',
  'stage.echo': 'Echo removal',
  'stage.voiceTune': 'Voice tune',
  'value.gain': 'Gain',
  'value.strength': 'Strength',
  'value.reduction': 'Reduction',
  'value.pause': 'More in pauses',
  'value.expand': 'Quieter between words',
  'value.threshold': 'Threshold',
  'value.ratio': 'Ratio',
  'value.attack': 'Attack',
  'value.hold': 'Hold',
  'value.release': 'Release',
  'value.range': 'Range',
  'value.knee': 'Knee',
  'value.makeup': 'Make-up gain',
  'value.ceiling': 'Ceiling',
  'gate.voice': 'Voice',
  'gate.voiceTitle': 'Opens when your voice stands out from the background noise',
  'gate.level': 'Level',
  'gate.levelTitle': 'Opens when the sound passes the threshold',
  'noise.off': 'Off',
  'noise.light': 'Light',
  'noise.lightTitle': 'RNNoise: little CPU',
  'noise.strong': 'Strong',
  'noise.strongTitle': 'DeepFilterNet: better, more CPU',
  'strength.off': 'Off',
  'strength.low': 'Low',
  'strength.medium': 'Medium',
  'strength.high': 'High',
  'preset.off': 'Off',
  'preset.clean_voice': 'Clean voice',
  'preset.broadcast': 'Broadcast',
  'preset.flat': 'Flat',
  'preset.bass_boost': 'Bass boost',
  'preset.clear_voices': 'Clear voices',
  'preset.night': 'Night',
  custom: 'Custom',
  on: 'On',
  off: 'Off',
  auto: 'Auto',
  autoAt: 'Auto {db}',
  bands: { one: '{n} band', other: '{n} bands' },
  // The compressor's button: its threshold and its ratio.
  both: '{threshold}, {ratio}',
  notConnected: '{name} (not connected)',
  hostDemo: 'Demo: the audio plugin is only pretended here.',
  hostOn: 'Runs in Candela’s audio plugin on each device you add it to. Experimental.',
  hostOff: 'The effects don’t run on this PC yet.',
  'action.add': 'Use on this device',
  'action.addBusy': 'Adding…',
  'action.addDone': 'Candela’s effects run on this device',
  'action.remove': 'Remove from this device',
  'action.removeBusy': 'Removing…',
  'action.removeDone': 'Candela’s audio plugin is off this device',
  'action.allow': 'Allow unsigned audio plugins',
  'action.allowBusy': 'Allowing…',
  'action.allowDone': 'Candela’s effects run on this device',
  passthrough: 'The plugin passes the sound through untouched: {why}',
  passthroughFailed: 'The plugin passes the sound through untouched: its effects failed.',
  bypassed: 'On this device, with its effects off: the plugin passes the sound on untouched.',
  'running.input': 'Running: apps that record from this device get the effects.',
  'running.output': 'Running: what apps play on this device gets the effects.',
  'ready.input': 'On this device. The effects start when an app records from it.',
  'ready.output': 'On this device. The effects start when an app plays on it.',
  notLoaded: 'On this device, but Windows doesn’t run it.',
  blocked: 'Windows’ protected audio kept Candela’s plugin from loading on this device.',
  refused: 'The last try didn’t work.',
  notAdded: 'Not on this device yet.',
  outdated: 'An older version of Candela’s plugin runs here: “Renew” puts this version’s on every device that has it.',
  format: { one: 'Takes the sound at {khz} kHz, {n} channel.', other: 'Takes the sound at {khz} kHz, {n} channels.' },
  delay: 'Adds {ms} ms of delay.',
  'fallbacks.input': {
    one: '{n} block of sound went out without the effects, which weren’t ready in time.',
    other: '{n} blocks of sound went out without the effects, which weren’t ready in time.',
  },
  'fallbacks.output': {
    one: '{n} block of sound went out without the effects, passed on untouched.',
    other: '{n} blocks of sound went out without the effects, passed on untouched.',
  },
  'noiseTrouble.wrong_rate': 'Noise removal is skipped: it needs the microphone at 48 kHz (Windows’ sound settings, the microphone’s format).',
  'noiseTrouble.not_built': 'This plugin has no noise removal built in.',
  'noiseTrouble.failed': 'Noise removal couldn’t start; the other effects run.',
  clipping: 'Your microphone is clipping before Candela: turn its level down in Windows (Sound settings, the microphone’s volume) or on the microphone. Candela’s input gain can’t undo clipping that happened before it.',
  arrives: 'Arrives peaking at {db}',
  unsigned: 'Windows normally loads only audio plugins that Microsoft has certified. This switch lets unsigned ones like Candela’s load too. Some copy-protected playback may behave differently while it is on. Candela puts it back as it was when you remove its effects from the last device.',
  'note.exclusive': 'Sound that bypasses Windows’ mixing never gets the effects: apps that take the output for themselves (exclusive mode, which some games and music players use, and ASIO), and Dolby or DTS sound sent on as it is to a receiver or sound bar.',
  'note.badSound': 'Bad sound, or none, on this output? Turn “Effects on this device” off first: the plugin then passes the sound on untouched. If that doesn’t help, turn the output’s “Audio enhancements” off in Windows’ sound settings: the sound comes back without Candela. Then remove Candela’s plugin here.',
  'note.offload': 'This output’s driver can hand some apps’ playback to the hardware (offload); that sound skips Candela’s effects.',
  'note.streamOutput': 'Candela’s plugin sits on each app’s sound here, not on the mix: the compressor and limiter work on each app on its own, so two loud apps together can pass the ceiling, and apps that ask for raw sound skip the effects.',
  'note.voiceClarity': 'Windows’ Voice Clarity is available on this microphone. While it is on, it most likely takes the place of audio plugins like Candela’s: turn Voice Clarity off for this microphone in Windows’ sound settings if the effects don’t come through.',
  'note.studioEffects': 'Where Voice Clarity or Windows Studio Effects are on for this microphone (Windows 11), they most likely take the place of audio plugins like Candela’s: turn them off in Windows’ sound settings if the effects don’t come through.',
  'note.streamInput': 'Apps that ask Windows for this microphone’s raw, unprocessed sound get it without the effects.',
  'chip.unavailable': 'Not available here',
  'chip.enhancements_off': 'Enhancements off',
  'chip.blocked': 'Blocked by Windows',
  'chip.off': 'Off',
  'chip.no_plugin': 'Plugin not installed',
  'chip.on': 'On',
  'chip.muted': 'Muted in Windows',
  'chip.held': 'Hold to talk',
  'chip.passthrough': 'Sound untouched',
  'chip.noise_failed': 'Noise removal not working',
  'chip.outdated': 'Older version',
  'action.renew': 'Renew',
  'action.renewBusy': 'Renewing…',
  'action.renewDone': 'This version’s effects run on your devices',
  'noiseTrouble.bluetooth': 'Noise removal can’t run on this Bluetooth microphone: Windows hands its sound over at a lower rate than the 48 kHz it needs.',
});

/**
 * A line of the window: what it says, and how (`ok`, `warn` or plain).
 * @typedef {object} MicFxLine
 * @property {string} text
 * @property {'' | 'ok' | 'warn'} kind
 */

/**
 * A value of a stage: its key in the stage, its label, and the path its limits
 * have in `limits`.
 * @typedef {object} MicFxValue
 * @property {string} key
 * @property {string} label
 * @property {string} limit
 */

/**
 * A stage of a chain, in the order it runs.
 * @typedef {object} MicFxStage
 * @property {string} key    Its key in the settings.
 * @property {string} id     Its row's id in the window.
 * @property {string} title
 * @property {string} text   What it does.
 * @property {MicFxValue[]} values  Its sliders (the low cut, noise removal, the gate and the equaliser have more, or other, controls).
 */

/** A microphone (`input`) or an output. @typedef {'input' | 'output'} DeviceKind */

/** A key of the words. @typedef {Parameters<typeof t>[0]} Word */

/**
 * A value, its label in the language on show (read as it is shown: this module
 * may load before the language).
 * @param {string} key @param {Word} label @param {string} limit
 * @returns {MicFxValue}
 */
const value = (key, label, limit) => ({ key, get label() { return t(label); }, limit });

/**
 * A stage, its title and text in the language on show.
 * @param {string} key @param {string} id @param {Word} title @param {Word} text @param {MicFxValue[]} [values]
 * @returns {MicFxStage}
 */
const stage = (key, id, title, text, values = []) => ({ key, id, get title() { return t(title); }, get text() { return t(text); }, values });

/** The compressor's values, the same in both chains. */
const COMPRESSOR = [
  value('threshold_db', 'value.threshold', 'compressor.threshold_db'),
  value('ratio', 'value.ratio', 'compressor.ratio'),
  value('attack_ms', 'value.attack', 'compressor.attack_ms'),
  value('release_ms', 'value.release', 'compressor.release_ms'),
  value('knee_db', 'value.knee', 'compressor.knee_db'),
  value('makeup_db', 'value.makeup', 'compressor.makeup_db'),
];

/** A microphone's chain, in the order it runs. */
export const INPUT_STAGES = [
  stage('input_gain', 'afx-input-gain', 'stage.input_gain', 'stageText.input_gain', [value('db', 'value.gain', 'input_gain.db')]),
  stage('low_cut', 'afx-low-cut', 'stage.low_cut', 'stageText.low_cut'),
  stage('declick', 'afx-declick', 'stage.declick', 'stageText.declick', [value('strength', 'value.strength', 'declick.strength')]),
  // `pause_db` only where the service has it (0.1.19-beta.23 on): the page shows a value the settings have.
  stage('noise', 'afx-noise', 'stage.noise', 'stageText.noise', [
    value('reduction_db', 'value.reduction', 'noise.reduction_db'),
    value('pause_db', 'value.pause', 'noise.pause_db'),
    value('expand_db', 'value.expand', 'noise.expand_db'),
  ]),
  stage('gate', 'afx-gate', 'stage.gate', 'stageText.gate', [
    value('threshold_db', 'value.threshold', 'gate.threshold_db'),
    value('attack_ms', 'value.attack', 'gate.attack_ms'),
    value('hold_ms', 'value.hold', 'gate.hold_ms'),
    value('release_ms', 'value.release', 'gate.release_ms'),
    value('range_db', 'value.range', 'gate.range_db'),
  ]),
  stage('eq', 'afx-eq', 'stage.eq', 'stageText.eq'),
  stage('compressor', 'afx-compressor', 'stage.compressor', 'stageText.compressor', COMPRESSOR),
  stage('limiter', 'afx-limiter', 'stage.limiter', 'stageText.limiter', [value('ceiling_db', 'value.ceiling', 'limiter.ceiling_db')]),
];

/** An output's chain, in the order it runs: every channel alike, and the loudness of all of them together. */
export const OUTPUT_STAGES = [
  stage('pre_gain', 'afx-pre-gain', 'stage.pre_gain', 'stageText.pre_gain', [value('db', 'value.gain', 'pre_gain.db')]),
  stage('eq', 'afx-eq', 'stage.eq', 'stageText.eqOutput'),
  stage('compressor', 'afx-compressor', 'stage.compressor', 'stageText.compressorOutput', COMPRESSOR),
  stage('limiter', 'afx-limiter', 'stage.limiter', 'stageText.limiterOutput', [value('ceiling_db', 'value.ceiling', 'limiter.ceiling_db')]),
  stage('gain', 'afx-gain', 'stage.gain', 'stageText.gain', [value('db', 'value.gain', 'gain.db')]),
];

/** What a stage the page doesn't know yet is called, where its key is one a newer service is likely to use. @type {Record<string, Word>} */
const NEW_STAGE_NAMES = {
  auto_gain: 'stage.autoVolume', agc: 'stage.autoVolume', auto_level: 'stage.autoVolume', leveler: 'stage.autoVolume', expander: 'stage.expander',
  deesser: 'stage.deesser', de_esser: 'stage.deesser', echo: 'stage.echo', voice_tune: 'stage.voiceTune',
};

/** A stage's name, or its key in words: `auto_gain` → "Auto volume", `odd_one` → "Odd one". @param {string} key */
const stageName = (key) => (NEW_STAGE_NAMES[key] ? t(NEW_STAGE_NAMES[key]) : `${key.charAt(0).toUpperCase()}${key.slice(1).replace(/_/g, ' ')}`);

/**
 * The stages a newer service has in a device's settings that the page doesn't
 * know: every object with an `on` switch, its numbers (those with limits) as
 * sliders. A volume of its own (`*gain*`, `agc`, `*level*`) runs early, after
 * the input gain; any other just before the limiter.
 * @param {DeviceKind} kind @param {any} settings @param {any} [v]  `GET /api/micfx`, for the limits.
 * @returns {MicFxStage[]}
 */
function newStages(kind, settings, v) {
  if (!isObj(settings)) return [];
  const known = new Set((kind === 'output' ? OUTPUT_STAGES : INPUT_STAGES).map((st) => st.key));
  const all = limitsOf(v, kind) ?? {};
  /** @type {MicFxStage[]} */
  const out = [];
  for (const [key, s] of Object.entries(settings)) {
    if (known.has(key) || !isObj(s) || typeof s.on !== 'boolean' || !/^[a-z][a-z0-9_]*$/.test(key)) continue;
    const values = Object.keys(s).filter((k) => typeof s[k] === 'number' && isObj(all[`${key}.${k}`]))
      .map((k) => ({ key: k, label: stageName(k), limit: `${key}.${k}` }));
    out.push({ key, id: `afx-${key.replace(/_/g, '-')}`, title: stageName(key), text: '', values });
  }
  return out;
}

/**
 * A kind's chain, in the order it runs; with a device's settings, the stages a
 * newer service added that the page doesn't know yet too (each a switch and its
 * values), so they can be set before the page learns their names.
 * @param {DeviceKind} kind @param {any} [settings] @param {any} [v]  `GET /api/micfx`
 * @returns {MicFxStage[]}
 */
export function stagesOf(kind, settings, v) {
  // An older service's outputs have no gain before the equaliser.
  const older = kind === 'output' && isObj(settings) && !isObj(settings.pre_gain);
  const base = kind === 'output' ? (older ? OUTPUT_STAGES.filter((st) => st.key !== 'pre_gain') : OUTPUT_STAGES) : INPUT_STAGES;
  const more = newStages(kind, settings, v);
  if (!more.length) return base;
  const early = more.filter((st) => /gain|agc|level/.test(st.key));
  const late = more.filter((st) => !early.includes(st));
  const out = [...base];
  if (kind === 'input') out.splice(1, 0, ...early);
  else out.splice(out.length - 1, 0, ...early);
  out.splice(out.findIndex((st) => st.key === 'limiter'), 0, ...late);
  return out;
}

/**
 * A device's volume as its one control shows it (`docs/develop/api/audio-effects.md`, "The Volume"):
 * a microphone with the automatic level (`input_gain.auto`) on shows how loud
 * the voice comes out (`target_db`); with it off, and an output, the gain set
 * (`db`). `auto` is null where the service has no automatic level (an output,
 * an older service). `now`: the gain the plugin runs now
 * (`plugin.input_gain_db`), null while no app records.
 * @param {any} v  `GET /api/micfx` @param {DeviceKind} kind @param {any} settings  The device's. @param {any} [plugin]  The device's plugin.
 * @returns {{ stage: string, key: 'db' | 'target_db', value: number, on: boolean, auto: boolean | null, now: number | null,
 *   limit: { min: number, max: number, step: number, unit: string } }}
 */
export function volumeOf(v, kind, settings, plugin) {
  const stage = kind === 'output' ? 'gain' : 'input_gain';
  const g = isObj(settings?.[stage]) ? settings[stage] : {};
  const auto = kind === 'input' && typeof g.auto === 'boolean' ? g.auto : null;
  const key = auto ? 'target_db' : 'db';
  const has = (/** @type {string} */ path) => isObj(limitsOf(v, kind)?.[path]);
  const limit = has(`${stage}.${key}`) ? limitOf(v, `${stage}.${key}`, kind)
    : key === 'target_db' ? { min: -36, max: -10, step: 1, unit: 'dB' } : { min: -24, max: 24, step: 0.5, unit: 'dB' };
  const value = typeof g[key] === 'number' ? g[key] : key === 'target_db' ? -20 : 0;
  const now = kind === 'input' && typeof plugin?.input_gain_db === 'number' && Number.isFinite(plugin.input_gain_db) ? plugin.input_gain_db : null;
  return { stage, key, value, on: g.on === true, auto, now, limit };
}

/** The words of the strengths the service has so far. @type {Record<string, Word>} */
const STRENGTHS = { off: 'strength.off', low: 'strength.low', medium: 'strength.medium', high: 'strength.high' };

/**
 * A noise removal strength's name: in the language on show for those the page
 * knows, else the service's, else its id.
 * @param {string} id @param {unknown} [name]  The service's.
 */
export const strengthLabel = (id, name) => (Object.hasOwn(STRENGTHS, id) ? t(STRENGTHS[id]) : typeof name === 'string' && name ? name : String(id));

/**
 * The noise removal's choices for the simple view: the service's strengths
 * (Off, Low, Medium, High and any it adds), with the one now (`custom` for a
 * reduction of its own); a service without strengths: the models (Off, Light,
 * Strong) and the mode now. `strengths` says which.
 * @param {any} v  `GET /api/micfx` @param {string} id  The microphone's.
 * @returns {{ strengths: boolean, options: { value: string, label: string, disabled?: boolean }[], value: string }}
 */
export function noiseChoices(v, id) {
  const list = (Array.isArray(v?.noise_strengths) ? v.noise_strengths : []).filter((s) => isObj(s) && typeof s.id === 'string');
  const mic = (Array.isArray(v?.microphones) ? v.microphones : []).find((m) => isObj(m) && m.id === id);
  if (list.length && typeof mic?.noise_strength === 'string') {
    const options = list.map((s) => ({ value: String(s.id), label: strengthLabel(s.id, s.name) }));
    if (!options.some((o) => o.value === mic.noise_strength)) options.push({ value: mic.noise_strength, label: t('custom'), disabled: true });
    return { strengths: true, options, value: mic.noise_strength };
  }
  return { strengths: false, options: NOISE_MODES.map((m) => ({ value: m.value, label: m.label })), value: String(mic?.settings?.noise?.mode ?? 'off') };
}

/** A choice, its label and title in the language on show. @param {string} id @param {Word} label @param {Word} [title] */
const choice = (id, label, title) => ({ value: id, get label() { return t(label); }, get title() { return title && t(title); } });

/** What opens the noise gate. */
export const GATE_MODES = [choice('voice', 'gate.voice', 'gate.voiceTitle'), choice('level', 'gate.level', 'gate.levelTitle')];

/** The noise removal's choices. */
export const NOISE_MODES = [
  choice('off', 'noise.off'), choice('light', 'noise.light', 'noise.lightTitle'), choice('strong', 'noise.strong', 'noise.strongTitle'),
];

/**
 * Whether the Audio effects module is on: a device's page shows the
 * effects, else what the module is and its Turn on button.
 * @param {any} v  `GET /api/micfx`
 */
export function isInstalled(v) {
  return isObj(v) && v.installed === true;
}

/**
 * Whether the page offers to turn the module on: not where its effects can't run
 * at all (Linux, a Mac), unless it is on already and can be turned off.
 * @param {any} v  `GET /api/micfx`
 * @param {string} [platform]  `GET /api/status`'s
 */
export function moduleOffered(v, platform) {
  return isInstalled(v) || platform === 'windows' || !isObj(v) || v.host?.available !== false;
}

/** `text` as a sentence: a capital first and a full stop at its end. @param {string} text */
const sentence = (text) => {
  const s = text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?]$/.test(s) ? s : `${s}.`;
};

/**
 * The status line: where the effects run, or why they don't yet; in the demo,
 * that the plugin is only pretended.
 * @param {any} v
 * @returns {MicFxLine}
 */
export function hostLine(v) {
  const host = isObj(v?.host) ? v.host : {};
  if (host.demo === true) return { text: t('hostDemo'), kind: 'ok' };
  if (host.available === true) return { text: t('hostOn'), kind: 'ok' };
  return { text: typeof host.why === 'string' && host.why ? sentence(host.why) : t('hostOff'), kind: 'warn' };
}

/**
 * A device the effects know: what the window shows of it, its effects and
 * Candela's audio plugin on it (`null` where there is none).
 * `profile`: the preset a game profile runs on it now in place of its settings
 * (`profile_preset`), until it stops applying or the user changes one.
 * `muted`: a microphone muted with Windows' own switch (read when the page
 * asks; null where that isn't known). `held`: the hotkey Hold to talk mutes it
 * while its key is up, on purpose. `bluetooth`: connected by Bluetooth.
 * @typedef {{ id: string, name: string, label: string, connected: boolean, default: boolean, enabled: boolean, settings: any, preset: string | null,
 *   profile: string | null, plugin: any, muted: boolean | null, held: boolean, bluetooth: boolean }} FxDevice
 */

/**
 * The microphones (`input`) or the outputs `GET` lists, each with what the
 * window shows.
 * @param {any} v @param {DeviceKind} kind
 * @returns {FxDevice[]}
 */
export function devicesOf(v, kind) {
  const list = Array.isArray(v?.[kind === 'output' ? 'outputs' : 'microphones']) ? v[kind === 'output' ? 'outputs' : 'microphones'] : [];
  return list.filter((m) => isObj(m) && typeof m.id === 'string' && isObj(m.settings)).map((m) => {
    const name = typeof m.name === 'string' && m.name ? m.name : m.id;
    return {
      id: m.id,
      name,
      label: m.connected === false ? t('notConnected', { name }) : name,
      connected: m.connected !== false,
      default: m.default === true,
      enabled: m.enabled === true,
      settings: m.settings,
      preset: typeof m.preset === 'string' ? m.preset : null,
      profile: typeof m.profile_preset === 'string' && m.profile_preset ? m.profile_preset : null,
      plugin: isObj(m.plugin) ? m.plugin : null,
      muted: typeof m.muted === 'boolean' ? m.muted : null,
      held: m.hold_to_talk === true,
      bluetooth: m.bluetooth === true,
    };
  });
}

/** One device of a kind, by its id. @param {any} v @param {DeviceKind} kind @param {string} id */
export const deviceOf = (v, kind, id) => devicesOf(v, kind).find((d) => d.id === id) ?? null;

/**
 * What the plugin's buttons do, as `POST /api/micfx/plugin` names it; `renew`
 * is `add` under its own words, for an older plugin (it puts this version's on
 * every device that has it).
 * @typedef {'add' | 'remove' | 'allow_unsigned' | 'renew'} MicFxAction
 */

/** A button of the plugin's and its toasts, in the language on show. @param {Word} label @param {Word} busy @param {Word} done */
const action = (label, busy, done) => ({ get label() { return t(label); }, get busy() { return t(busy); }, get done() { return t(done); } });

/** The plugin's buttons and their toasts. @type {Record<MicFxAction, { readonly label: string, readonly busy: string, readonly done: string }>} */
export const PLUGIN_ACTIONS = {
  add: action('action.add', 'action.addBusy', 'action.addDone'),
  remove: action('action.remove', 'action.removeBusy', 'action.removeDone'),
  allow_unsigned: action('action.allow', 'action.allowBusy', 'action.allowDone'),
  renew: action('action.renew', 'action.renewBusy', 'action.renewDone'),
};

/** The action the service takes for a button (`renew` is its `add`). @param {MicFxAction} a */
export const serviceAction = (a) => (a === 'renew' ? 'add' : a);

/**
 * Whether the plugin waits for its first report since Windows started (added,
 * nothing from it yet): so after every start until a program records, and no
 * fault. Not "Blocked".
 * @param {any} plugin
 */
export const waitingForReport = (plugin) => isObj(plugin) && plugin.added === true && plugin.state === 'not_loaded' && plugin.cause === 'not_reported';

/**
 * Whether the plugin is on a device and running there: what the device's
 * settings say runs now (not while it passes the sound through untouched).
 * @param {any} v @param {any} plugin
 */
export const pluginRuns = (v, plugin) => pluginShown(v, plugin) && plugin.added === true && plugin.state === 'running' && plugin.passthrough !== true;

/**
 * Whether the window has Candela's audio plugin to show for a device: the
 * service can run it here and says how it stands on that device.
 * @param {any} v @param {any} plugin  The device's `plugin`.
 */
export function pluginShown(v, plugin) {
  return v?.host?.available === true && isObj(plugin) && typeof plugin.state === 'string';
}

/** A number to a tenth, as the language on show writes it: "44.1", "1000". @param {number} n */
const tenth = (n) => formatNumber(n, { maximumFractionDigits: 1, useGrouping: false });

/**
 * What the window says about Candela's audio plugin on a device, in plain
 * words: how it stands, then what it reports (on an output the format it takes,
 * the delay it adds, blocks that went out without effects, the noise removal's
 * trouble: on a Bluetooth microphone, `bluetooth`, without the advice to set
 * 48 kHz, which Windows doesn't offer there).
 * @param {any} v @param {any} plugin  The device's `plugin`. @param {DeviceKind} [kind] @param {boolean} [bluetooth]
 * @returns {MicFxLine[]}
 */
export function pluginLines(v, plugin, kind = 'input', bluetooth = false) {
  if (!pluginShown(v, plugin)) return [];
  /** @type {MicFxLine[]} */
  const out = [];
  const say = (/** @type {string} */ text, /** @type {'' | 'ok' | 'warn'} */ how = '') => out.push({ text, kind: how });
  const message = typeof plugin.message === 'string' && plugin.message ? sentence(plugin.message) : '';
  const problem = typeof plugin.problem === 'string' && plugin.problem ? sentence(plugin.problem) : '';
  const output = kind === 'output';
  switch (plugin.state) {
    case 'running':
      if (plugin.passthrough === true) say(plugin.problem ? sentence(t('passthrough', { why: plugin.problem })) : t('passthroughFailed'), 'warn');
      else if (output && plugin.bypassed === true) say(t('bypassed'), 'ok');
      else if (plugin.processing === true) say(t(output ? 'running.output' : 'running.input'), 'ok');
      else say(t(output ? 'ready.output' : 'ready.input'), 'ok');
      break;
    case 'not_loaded':
      // Nothing since Windows started: ready, as while no app records.
      if (waitingForReport(plugin)) say(t(output ? 'ready.output' : 'ready.input'), 'ok');
      else say(typeof plugin.why === 'string' && plugin.why ? sentence(plugin.why) : t('notLoaded'), 'warn');
      break;
    case 'blocked':
      say(t('blocked'), 'warn');
      break;
    case 'refused':
      say(message || t('refused'), 'warn');
      break;
    default:
      say(t('notAdded'));
  }
  // The last job's trouble on a device the plugin is on (a removal that didn't
  // finish, say).
  if (message && plugin.added === true) say(message, 'warn');
  if (plugin.added === true && plugin.outdated === true) say(t('outdated'), 'warn');
  if (plugin.state === 'running') {
    if (plugin.passthrough !== true && problem) say(problem, 'warn');
    if (output && typeof plugin.rate === 'number' && plugin.rate > 0 && typeof plugin.channels === 'number' && plugin.channels > 0) {
      say(t('format', { khz: tenth(plugin.rate / 1000), n: plugin.channels }));
    }
    if (typeof plugin.latency_ms === 'number' && plugin.latency_ms > 0) say(t('delay', { ms: tenth(plugin.latency_ms) }));
    const n = typeof plugin.fallbacks === 'number' ? plugin.fallbacks : 0;
    if (n > 0) say(t(output ? 'fallbacks.output' : 'fallbacks.input', { n }), 'warn');
    if (!output && bluetooth && plugin.noise === 'wrong_rate') say(bluetoothText(), 'warn');
    else if (!output && ['wrong_rate', 'not_built', 'failed'].includes(plugin.noise)) say(t(/** @type {Word} */ (`noiseTrouble.${plugin.noise}`)), 'warn');
  }
  return out;
}

/** What the window says when a microphone's sound arrives clipped. */
export const clippingText = () => t('clipping');

/**
 * Whether a microphone's sound reaches Candela's plugin clipped (at full scale,
 * in the last seconds): the window warns.
 * @param {any} v @param {any} plugin  The device's `plugin`. @param {DeviceKind} [kind]
 */
export function clipping(v, plugin, kind = 'input') {
  return kind === 'input' && pluginShown(v, plugin) && plugin.state === 'running' && plugin.clipping === true;
}

/**
 * How loud the microphone's sound arrives, before the effects, in words: `Arrives
 * peaking at −14.0 dB` (below full scale); '' where the plugin doesn't say (no app
 * records, an older plugin).
 * @param {any} v @param {any} plugin @param {DeviceKind} [kind]
 */
export function inputPeak(v, plugin, kind = 'input') {
  if (kind !== 'input' || !pluginShown(v, plugin) || plugin.processing !== true) return '';
  const db = plugin.input_peak_db;
  if (typeof db !== 'number' || !Number.isFinite(db)) return '';
  const said = formatNumber(Math.abs(Math.round(db * 10) / 10), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  return t('arrives', { db: `${Math.round(db * 10) < 0 ? '−' : ''}${said} dB` });
}

/**
 * How loud the microphone's sound arrives, before the effects (dB below full
 * scale), while an app records through the plugin; null otherwise (the page
 * keeps its place, a dash in it).
 * @param {any} v @param {any} plugin @param {DeviceKind} [kind]
 */
export function inputPeakDb(v, plugin, kind = 'input') {
  if (kind !== 'input' || !pluginShown(v, plugin) || plugin.processing !== true) return null;
  const db = plugin.input_peak_db;
  return typeof db === 'number' && Number.isFinite(db) ? db : null;
}

/**
 * The plugin's buttons for a device: on it, Remove (and Use again when Windows
 * doesn't run it, Renew when an older version of it runs); kept out by Windows'
 * protected audio, the button that allows unsigned plugins, and Use to try
 * again without; else Use.
 * @param {any} v @param {any} plugin
 * @returns {MicFxAction[]}
 */
export function pluginActions(v, plugin) {
  if (!pluginShown(v, plugin)) return [];
  if (plugin.added === true) {
    if (plugin.state === 'not_loaded' && !waitingForReport(plugin)) return ['add', 'remove'];
    return plugin.outdated === true ? ['renew', 'remove'] : ['remove'];
  }
  if (plugin.state === 'blocked') return ['allow_unsigned', 'add'];
  return ['add'];
}

/** What "Allow unsigned audio plugins" means, shown with the button. */
export const unsignedText = () => t('unsigned');

/** Why noise removal can't run on a Bluetooth microphone, without advice that can't be followed there. */
export const bluetoothText = () => t('noiseTrouble.bluetooth');

/** What always holds for the plugin on an output: what skips its effects, and the way back to the sound without Candela. */
export const outputNotes = () => [t('note.exclusive'), t('note.badSound')];

/**
 * What to know about the plugin on a device. On a microphone: Windows' own
 * effect packs likely take its place where they are on, and in the stream slot
 * apps that ask for the raw sound get it without the effects. On an output:
 * what skips the effects (exclusive mode and coded passthrough, offloaded
 * playback where the driver offers it, raw playback in the stream slot, where
 * the compressor and limiter also work on each app on its own), and the way back
 * to the sound without Candela.
 * @param {any} v @param {any} plugin @param {DeviceKind} [kind]
 * @returns {string[]}
 */
export function pluginNotes(v, plugin, kind = 'input') {
  if (!pluginShown(v, plugin)) return [];
  if (kind === 'output') {
    const out = outputNotes();
    if (plugin.offload === true) out.push(t('note.offload'));
    if (plugin.added === true && plugin.slot === 'stream') out.push(t('note.streamOutput'));
    return out;
  }
  const out = [t(plugin.effect_pack === true ? 'note.voiceClarity' : 'note.studioEffects')];
  if (plugin.slot === 'stream') out.push(t('note.streamInput'));
  return out;
}

/** Noise removal on a microphone that doesn't work (the plugin's watch, or the remover it couldn't run). @param {any} p */
const noiseFails = (p) => (isObj(p.noise_health) && p.noise_health.state === 'not_working') || ['wrong_rate', 'not_built', 'failed'].includes(p.noise);

/**
 * The chip a device's row shows, one state at a time, the worst first (amber
 * for each that needs a look, never red): a microphone muted in Windows (Muted
 * in Windows; by the hotkey Hold to talk while its key is up: said calmly, as it
 * is meant so); with its effects on, Windows keeping the plugin out (Blocked by
 * Windows: protected audio refused it), its "Audio enhancements" off
 * (Enhancements off), the plugin not on it (Plugin not installed: never added,
 * or Windows took it off), the plugin passing the sound through untouched
 * (Sound untouched), noise removal not working (Noise removal not working), an
 * older plugin (Older version); else On, or Off with the effects off; or the
 * effects can't run on this PC (Not available here: not Windows, a development
 * build). Nothing since Windows started counts as On: so it is after every
 * start until a program records. None without the module. `state` says which,
 * for words of the page's own (pages/audio.js).
 * @param {any} v @param {DeviceKind} kind @param {FxDevice | null} dev
 * @returns {EffectsChip | null}
 */
export function effectsChip(v, kind, dev) {
  if (!isInstalled(v) || !dev) return null;
  const host = isObj(v.host) ? v.host : {};
  if (host.available !== true) return { state: 'unavailable', text: t('chip.unavailable'), tone: '' };
  /** @param {EffectsChip['state']} state */
  const warn = (state) => ({ state, text: t(/** @type {Word} */ (`chip.${state}`)), tone: /** @type {const} */ ('warn') });
  if (kind === 'input' && dev.muted === true) return dev.held ? { state: 'held', text: t('chip.held'), tone: '' } : warn('muted');
  const p = isObj(dev.plugin) ? dev.plugin : null;
  if (!dev.enabled) return { state: 'off', text: t('chip.off'), tone: '' };
  if (p && p.state === 'blocked') return warn('blocked');
  if (p && p.added === true && p.switched_off === true) return warn('enhancements_off');
  if (!p || p.added !== true) return warn('no_plugin');
  if (p.state === 'not_loaded' && !waitingForReport(p)) return warn(p.cause === 'removed' || p.cause === 'moved' ? 'no_plugin' : 'blocked');
  if (p.state === 'running' && p.passthrough === true) return warn('passthrough');
  if (kind === 'input' && p.state === 'running' && noiseFails(p)) return warn('noise_failed');
  if (p.outdated === true) return warn('outdated');
  return { state: 'on', text: t('chip.on'), tone: 'ok' };
}

/**
 * How the effects stand on a device: its state, the chip's words and tone.
 * @typedef {object} EffectsChip
 * @property {'unavailable' | 'muted' | 'held' | 'enhancements_off' | 'blocked' | 'off' | 'no_plugin' | 'passthrough' | 'noise_failed' | 'outdated' | 'on'} state
 * @property {string} text
 * @property {'' | 'ok' | 'warn'} tone
 */

/** A kind's limits: an output's (`output_limits`) where the service gives them, else a microphone's. @param {any} v @param {DeviceKind} kind */
const limitsOf = (v, kind) => (kind === 'output' && isObj(v?.output_limits) ? v.output_limits : isObj(v?.limits) ? v.limits : null);

/**
 * A value's limits for a kind of device (an output's gain and equaliser bands
 * have narrower ones); the slider's when the service didn't say.
 * @param {any} v @param {string} path @param {DeviceKind} [kind]
 * @returns {{ min: number, max: number, step: number, unit: string }}
 */
export function limitOf(v, path, kind = 'input') {
  const all = limitsOf(v, kind);
  const l = all ? all[path] : null;
  if (isObj(l) && typeof l.min === 'number' && typeof l.max === 'number') {
    return { min: l.min, max: l.max, step: typeof l.step === 'number' ? l.step : 0, unit: typeof l.unit === 'string' ? l.unit : '' };
  }
  return { min: 0, max: 1, step: 0, unit: '' };
}

/**
 * The equaliser's limits for its editor (kit/eq.js): a band's frequency, gain
 * and Q, from the kind's limits where the service gives them.
 * @param {any} v @param {DeviceKind} [kind]
 */
export function eqLimits(v, kind = 'input') {
  const all = limitsOf(v, kind);
  const has = (/** @type {string} */ p) => isObj(all?.[p]);
  /** @type {Record<string, { min: number, max: number, step: number }>} */
  const out = {};
  for (const [key, path] of [['hz', 'eq.hz'], ['gain', 'eq.gain_db'], ['q', 'eq.q']]) {
    if (has(path)) {
      const l = limitOf(v, path, kind);
      out[key] = { min: l.min, max: l.max, step: l.step };
    }
  }
  return out;
}

/** The most bands an equaliser has (`max_bands`). @param {any} v */
export const maxBands = (v) => (typeof v?.max_bands === 'number' && v.max_bands > 0 ? v.max_bands : 10);

/**
 * The change one value makes, as `PATCH /api/micfx` takes it: `settings` with
 * only that value, at its place.
 * @param {string[]} path  `['gate', 'threshold_db']`, `['eq', 'bands']`.
 * @param {unknown} value
 * @returns {Record<string, any>}
 */
export function settingsAt(path, value) {
  /** @type {any} */
  let out = value;
  for (let i = path.length - 1; i >= 0; i -= 1) out = { [path[i]]: out };
  return out;
}

/** `patch` merged into `target`, key by key; a list replaces the one there, as the service does. @param {any} target @param {any} patch @returns {any} */
function merged(target, patch) {
  if (!isObj(patch)) return patch;
  const out = isObj(target) ? { ...target } : {};
  for (const [k, v] of Object.entries(patch)) out[k] = merged(out[k], v);
  return out;
}

/**
 * `GET /api/micfx` as it will be once a change is saved, to show meanwhile: the
 * device's switch, its preset (its values come with the answer), a
 * microphone's noise removal's strength, or the values changed (its own values
 * now, until the answer says a preset is them).
 * @param {any} v @param {DeviceKind} kind @param {string} id @param {Record<string, any>} change  What `PATCH` gets besides the device.
 * @returns {any}
 */
export function withChange(v, kind, id, change) {
  const key = kind === 'output' ? 'outputs' : 'microphones';
  if (!isObj(v) || !Array.isArray(v[key])) return v;
  return {
    ...v,
    [key]: v[key].map((/** @type {any} */ m) => {
      if (!isObj(m) || m.id !== id) return m;
      // A change ends a game profile's preset on the device (the service's PATCH does).
      const out = { ...m, profile_preset: null };
      if (typeof change.enabled === 'boolean') out.enabled = change.enabled;
      if (isObj(change.settings)) {
        out.settings = merged(out.settings, change.settings);
        out.preset = null;
      }
      if (typeof change.preset === 'string') out.preset = change.preset;
      // A microphone's noise removal's strength: its mode and reduction, over the rest.
      if (typeof change.noise_strength === 'string') {
        const st = (Array.isArray(v.noise_strengths) ? v.noise_strengths : []).find((/** @type {any} */ x) => isObj(x) && x.id === change.noise_strength);
        out.noise_strength = change.noise_strength;
        if (st) {
          out.settings = merged(out.settings, { noise: { mode: st.mode, ...(typeof st.reduction_db === 'number' ? { reduction_db: st.reduction_db } : {}),
            ...(typeof st.pause_db === 'number' ? { pause_db: st.pause_db } : {}),
            ...(typeof st.expand_db === 'number' ? { expand_db: st.expand_db } : {}) } });
        }
        out.preset = null;
      }
      return out;
    }),
  };
}

/** Whether a stage is on in `settings`. @param {any} settings @param {string} key */
export function stageOn(settings, key) {
  if (key === 'noise') return isObj(settings?.noise) && settings.noise.mode !== 'off';
  return isObj(settings?.[key]) && settings[key].on === true;
}

const PRESETS = /** @type {const} */ ({
  off: 'preset.off', clean_voice: 'preset.clean_voice', broadcast: 'preset.broadcast',
  flat: 'preset.flat', bass_boost: 'preset.bass_boost', clear_voices: 'preset.clear_voices', night: 'preset.night',
});

/**
 * A preset's name: in the language on show for those the page knows, else the service's.
 * @param {string} id @param {string} name  The service's.
 */
export const presetLabel = (id, name) => (Object.hasOwn(PRESETS, id) ? t(PRESETS[/** @type {keyof typeof PRESETS} */ (id)]) : name);

/** A kind's presets, `{ id, name }` each, named as the page says them. @param {any} v @param {DeviceKind} kind @returns {{ id: string, name: string }[]} */
export function presetsOf(v, kind) {
  const list = v?.[kind === 'output' ? 'output_presets' : 'presets'];
  return (Array.isArray(list) ? list : []).filter((p) => isObj(p) && typeof p.id === 'string' && typeof p.name === 'string')
    .map((p) => ({ ...p, name: presetLabel(p.id, p.name) }));
}

/**
 * The saved presets (imported from other programs, `GET /api/micfx`'s `saved`)
 * a device can use: its kind's, for any device of it or for this one.
 * @param {any} v @param {DeviceKind} kind @param {string} id
 * @returns {{ name: string, from: string, device: string | null, settings: Record<string, unknown>, enabled: boolean | null }[]}
 */
export function savedOf(v, kind, id) {
  const list = Array.isArray(v?.saved) ? v.saved : [];
  return list
    .filter((p) => isObj(p) && typeof p.name === 'string' && isObj(p.settings) && p.output === (kind === 'output')
      && (typeof p.device !== 'string' || p.device === id))
    .map((p) => ({
      name: p.name, from: typeof p.from === 'string' ? p.from : '', device: typeof p.device === 'string' ? p.device : null,
      settings: p.settings, enabled: typeof p.enabled === 'boolean' ? p.enabled : null,
    }));
}

/**
 * The preset the settings are, or "Custom".
 * @param {any} v @param {DeviceKind} kind @param {string | null} preset
 */
export function presetName(v, kind, preset) {
  return presetsOf(v, kind).find((p) => p.id === preset)?.name ?? t('custom');
}

/** A number in its unit, signed where the unit is decibels: "+6 dB", "80 Hz", "4:1". @param {number} n @param {string} unit */
function amount(n, unit) {
  const r = Math.round(n * 10) / 10;
  const said = tenth(Math.abs(r));
  if (unit === 'dB') return `${r > 0 ? '+' : r < 0 ? '−' : ''}${said} dB`;
  if (unit === ':1' || unit === 'ratio') return `${said}:1`;
  return unit ? `${r < 0 ? '−' : ''}${said} ${unit}` : `${r < 0 ? '−' : ''}${said}`;
}

/**
 * What a stage of the chain says on its button: Off, or its main values in a
 * few words ("Light", "5 bands", "−18 dB, 3:1").
 * @param {any} v  `GET /api/micfx` @param {DeviceKind} kind @param {any} settings  The device's. @param {MicFxStage} st
 */
export function stageSummary(v, kind, settings, st) {
  if (!stageOn(settings, st.key)) return t('off');
  const s = isObj(settings?.[st.key]) ? settings[st.key] : {};
  const val = (/** @type {MicFxValue} */ x) => (typeof s[x.key] === 'number' ? amount(s[x.key], limitOf(v, x.limit, kind).unit) : '');
  if (st.key === 'input_gain' && s.auto === true) return typeof s.target_db === 'number' ? t('autoAt', { db: amount(s.target_db, 'dB') }) : t('auto');
  if (st.key === 'noise') return NOISE_MODES.find((m) => m.value === s.mode)?.label ?? t('on');
  if (st.key === 'gate') return GATE_MODES.find((m) => m.value === (s.mode ?? 'voice'))?.label ?? t('on');
  if (st.key === 'low_cut') return `${tenth(typeof s.hz === 'number' ? s.hz : 80)} Hz`;
  if (st.key === 'eq') return t('bands', { n: Array.isArray(s.bands) ? s.bands.length : 0 });
  if (st.key === 'compressor') {
    const threshold = val(st.values[0]);
    const ratio = typeof s.ratio === 'number' ? amount(s.ratio, ':1') : '';
    return threshold && ratio ? t('both', { threshold, ratio }) : threshold || ratio || t('on');
  }
  return (st.values[0] && val(st.values[0])) || t('on');
}

/**
 * What Undo sends back for a change of a device's settings: each value the
 * change touched (`before` and `after` differ) that is still as the change
 * left it (`now`), as it was before; nothing for the values changed since, so
 * Undo never overwrites a newer change. A list (the equaliser's bands) is one
 * value. Null when nothing is left to put back.
 * @param {any} before @param {any} after @param {any} now  Settings (or any part of them).
 * @returns {Record<string, unknown> | null}
 */
export function undoOf(before, after, now) {
  /** @type {Record<string, unknown>} */
  const out = {};
  const keys = new Set([...Object.keys(isObj(before) ? before : {}), ...Object.keys(isObj(after) ? after : {})]);
  for (const k of keys) {
    const b = isObj(before) ? before[k] : undefined;
    const a = isObj(after) ? after[k] : undefined;
    const n = isObj(now) ? now[k] : undefined;
    if (b === undefined) continue;
    if (isObj(b) && isObj(a)) {
      const inner = undoOf(b, a, isObj(n) ? n : {});
      if (inner) out[k] = inner;
    } else if (JSON.stringify(a) !== JSON.stringify(b) && JSON.stringify(n) === JSON.stringify(a)) out[k] = b;
  }
  return Object.keys(out).length ? out : null;
}

/**
 * Whether a device's effects are kept but Candela's plugin is no longer on it:
 * its effects are on, yet the plugin isn't added. This is what a device
 * Windows lists under a new id looks like (another USB port, a driver
 * reinstalled, paired again): its settings follow it, its plugin doesn't
 * (`docs/develop/api/audio-effects.md`, `GET /api/micfx`). Not in the demo, nor where the plugin
 * can't run.
 * @param {any} v  `GET /api/micfx` @param {any} dev  The device.
 */
export const needsPluginAgain = (v, dev) => v?.host?.available === true && v?.host?.demo !== true && dev?.enabled === true
  && dev?.connected !== false && isObj(dev?.plugin) && dev.plugin.added !== true && dev.plugin.state === 'not_added';

/** A number of decibels, signed, to a tenth: "+3 dB", "−6.5 dB", "0 dB". @param {number} db */
export const signedDb = (db) => {
  const r = Math.round(db * 10) / 10;
  return `${r > 0 ? '+' : r < 0 ? '−' : ''}${tenth(Math.abs(r))} dB`;
};
