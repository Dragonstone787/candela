// The Audio page (pages/audio.js): its addresses, and its device rows (the
// two facts on top, the other devices, the one open), from the sound devices
// (`GET /api/audio/devices`, with their levels) and Candela's audio effects on
// them (`GET /api/micfx`, lib/micfx.js). Pure helpers, so the tests can check
// them without a page.

import { deviceLists } from './audio-sources.js';
import { served } from './i18n.js';
import { devicesOf, effectsChip, presetsOf } from './micfx.js';

/** @typedef {import('./micfx.js').DeviceKind} DeviceKind */
/** @typedef {import('./micfx.js').FxDevice} FxDevice */
/** @typedef {import('./micfx.js').EffectsChip} EffectsChip */

/**
 * The side panels the page's header opens over the overview: the audio
 * profiles per game (listed only while the service has them), and what the
 * lights and screens listen to.
 */
export const AUDIO_PANELS = /** @type {const} */ (['profiles', 'lighting']);

/** A side panel of the Audio page. @typedef {typeof AUDIO_PANELS[number]} AudioPanel */

/**
 * The address of the overview (no panel), of a side panel, and of a row to
 * mark in Lighting and screens (`#/audio/lighting/sound-sources`); the part
 * encoded.
 * @param {AudioPanel | ''} [panel] @param {string} [part]
 */
export const audioHref = (panel = '', part = '') => (panel ? `#/audio/${panel}${part ? `/${encodeURIComponent(part)}` : ''}` : '#/audio');

/** The address of a device's settings, open in place on the overview. @param {string} id */
export const deviceHref = (id) => `#/audio/devices/${encodeURIComponent(id)}`;

/**
 * What an address of the Audio page shows, from its parts after `#/audio`
 * (decoded, as the router gives them): the overview, with the side panel it
 * names open over it, or the device whose settings are open (`devices/<id>`),
 * or the row to mark in Lighting and screens. `kind` is what an old address
 * said of the device (`#/audio/inputs/<id>` leads to `#/audio/devices/input/<id>`):
 * with no id, that kind's default device. A part it doesn't know (the old
 * Mixer's `mixer`, `devices` alone) is the overview.
 * @param {string[]} rest
 * @returns {{ panel: AudioPanel | null, device: string, kind: DeviceKind | null, row: string }}
 */
export function audioView(rest) {
  const [first = '', second = '', third = ''] = rest;
  const none = { panel: null, device: '', kind: null, row: '' };
  if (first === 'profiles') return { ...none, panel: 'profiles' };
  if (first === 'lighting') return { ...none, panel: 'lighting', row: second };
  if (first !== 'devices') return none;
  if (second === 'output' || second === 'input') return { ...none, device: third, kind: second };
  return { ...none, device: second };
}

/**
 * A device's row: its name, whether it is the default one, the key of its level
 * in `levels` (none while it isn't connected), its effects (`fx`, null without
 * the module) and the chip that says how they stand.
 * @typedef {object} DeviceRow
 * @property {string} id
 * @property {string} name
 * @property {boolean} default
 * @property {boolean} connected
 * @property {boolean} [bluetooth]  On Bluetooth: Show levels for all leaves it out, as opening it switches a headset to its call sound.
 * @property {string | null} level
 * @property {FxDevice | null} fx
 * @property {EffectsChip | null} chip
 */

/**
 * The rows of a kind: the devices the system lists (the default one first),
 * then those with effects remembered that aren't connected now.
 * @param {unknown} devices  `GET /api/audio/devices`
 * @param {unknown} fx  `GET /api/micfx`
 * @param {DeviceKind} kind
 * @returns {DeviceRow[]}
 */
export function deviceRows(devices, fx, kind) {
  const lists = deviceLists(devices);
  const listed = kind === 'output' ? lists.outputs : lists.inputs;
  const effects = devicesOf(fx, kind);
  const prefix = kind === 'output' ? 'output' : 'input';
  /** @type {DeviceRow[]} */
  const rows = [];
  const ordered = [...listed.filter((d) => d.default), ...listed.filter((d) => !d.default)];
  const raw = /** @type {any} */ (devices)?.[kind === 'output' ? 'outputs' : 'inputs'];
  const bluetooth = new Set((Array.isArray(raw) ? raw : []).filter((x) => x?.bluetooth === true).map((x) => x.id));
  for (const d of ordered) {
    const own = effects.find((e) => e.id === d.id) ?? null;
    rows.push({ id: d.id, name: d.name, default: d.default, connected: true, bluetooth: bluetooth.has(d.id) || own?.bluetooth === true, level: `${prefix}:${d.id}`, fx: own, chip: effectsChip(fx, kind, own) });
  }
  for (const e of effects) {
    if (rows.some((r) => r.id === e.id)) continue;
    // The effects know it from the system's list too: connected there, though
    // the sound devices' list came first.
    rows.push({ id: e.id, name: e.name, default: e.default, connected: e.connected, bluetooth: e.bluetooth === true, level: e.connected ? `${prefix}:${e.id}` : null, fx: e, chip: effectsChip(fx, kind, e) });
  }
  return rows;
}

/**
 * The device an address names, by its id, and its kind: the rows of `kind`
 * looked through first, then the other kind's (Windows names an output and a
 * microphone apart, and an older link, `#/modules/effects/<id>`, said no kind);
 * null while neither lists it.
 * @param {unknown} devices @param {unknown} fx @param {string} id @param {DeviceKind} [kind]
 * @returns {{ kind: DeviceKind, row: DeviceRow } | null}
 */
export function findRow(devices, fx, id, kind = 'output') {
  const kinds = /** @type {DeviceKind[]} */ (kind === 'output' ? ['output', 'input'] : ['input', 'output']);
  for (const k of kinds) {
    const row = deviceRows(devices, fx, k).find((r) => r.id === id);
    if (row) return { kind: k, row };
  }
  return null;
}

/**
 * The question for `GET /api/audio/devices` that measures the microphones
 * asked for: all but those on Bluetooth (`all`), and one by its id.
 * @param {boolean} all @param {string} one  '' none
 */
export function levelsQuery(all, one) {
  const q = [all ? 'inputs=true' : '', one ? `input=${encodeURIComponent(one)}` : ''].filter(Boolean);
  return q.length ? `?${q.join('&')}` : '';
}

/** A device of the page: its row and its kind. @typedef {DeviceRow & { kind: DeviceKind }} ListedDevice */

/**
 * The devices in three groups: Playback (the outputs connected, the default
 * first), Recording (the inputs connected) and Not connected (either kind,
 * with effects remembered).
 * @param {unknown} devices @param {unknown} fx
 * @returns {{ playback: ListedDevice[], recording: ListedDevice[], gone: ListedDevice[] }}
 */
export function deviceGroups(devices, fx) {
  const of = (/** @type {DeviceKind} */ kind) => deviceRows(devices, fx, kind).map((r) => ({ ...r, kind }));
  const outs = of('output'), ins = of('input');
  return {
    playback: outs.filter((r) => r.connected),
    recording: ins.filter((r) => r.connected),
    gone: [...outs, ...ins].filter((r) => !r.connected),
  };
}

/**
 * The device an address opens: the one it names by its id, else the default
 * of the kind it says, else the default output (or the first device listed);
 * null while nothing is listed.
 * @param {unknown} devices @param {unknown} fx @param {string} id @param {DeviceKind | null} kind
 * @returns {ListedDevice | null}
 */
export function chosenDevice(devices, fx, id, kind) {
  if (id) {
    const found = findRow(devices, fx, id, kind ?? 'output');
    return found ? { ...found.row, kind: found.kind } : null;
  }
  const g = deviceGroups(devices, fx);
  const first = kind === 'input' ? g.recording[0] ?? g.playback[0] : g.playback[0] ?? g.recording[0];
  return first ?? g.gone[0] ?? null;
}

/**
 * Whether a microphone is an Elgato Wave one (or Wave Link's own), whose
 * device page shows Wave Link's card: "Microphone (Wave:3)", "Elgato Wave XLR".
 * @param {string} name
 */
export const isWaveMic = (name) => /\bwave\b/i.test(name);

/**
 * The overview's devices: the output you hear on (the default one, else the
 * first), the microphone that is your voice (the one the stream mix goes out
 * of, else the default one, else the first), and the other devices in their
 * groups, without those two.
 * @param {{ playback: ListedDevice[], recording: ListedDevice[], gone: ListedDevice[] }} g  deviceGroups()
 * @param {string} [voiceId]  The stream mix's microphone ('' none).
 */
export function overviewDevices(g, voiceId = '') {
  const heard = g.playback.find((r) => r.default) ?? g.playback[0] ?? null;
  const voice = (voiceId ? g.recording.find((r) => r.id === voiceId) : null) ?? g.recording.find((r) => r.default) ?? g.recording[0] ?? null;
  return {
    heard,
    voice,
    playback: g.playback.filter((r) => r !== heard),
    recording: g.recording.filter((r) => r !== voice),
    gone: g.gone,
  };
}

/**
 * How Candela's effects stand on a device, for its words ("Effects on · Clean
 * voice", "No effects"): the chip's state, the preset that runs while they are
 * on (a game profile's while one sets it, `byProfile`; '' for settings of the
 * device's own), and the tone; null without the module.
 * @param {any} fx  `GET /api/micfx` @param {DeviceKind} kind @param {DeviceRow} row
 * @returns {{ state: EffectsChip['state'], preset: string, byProfile: boolean, tone: EffectsChip['tone'] } | null}
 */
export function effectsState(fx, kind, row) {
  if (!row.chip || !row.fx) return null;
  const id = row.fx.profile || row.fx.preset;
  const preset = row.chip.state === 'on' && id ? presetsOf(fx, kind).find((p) => p.id === id)?.name ?? '' : '';
  return { state: row.chip.state, preset, byProfile: row.chip.state === 'on' && !!row.fx.profile && !!preset, tone: row.chip.tone };
}

/**
 * What the import of audio settings says about the other programs (`GET /api/audio/import`:
 * `note`, `unknown`, `after`), why a line is only close or left out, and why a file can't be
 * read, in the language on show. One with a value in it comes as it is. @param {unknown} text
 */
export const importText = (text) => served('service.audioImport', String(text));
