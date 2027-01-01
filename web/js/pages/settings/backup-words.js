// @ts-check
// The words of Settings › General › Backup and of a profile file's import (no
// DOM): the parts of a setup file, what each holds and what applying it
// replaces, why a backup was made, what an import or a restore did, and what a
// profile file brought in. The answers are the service's (docs/develop/api/settings.md, "Whole
// setup" and "Profiles"); their reasons stay as the service words them.

import { formatDate, formatList, formatNumber, messages, said } from '../../lib/i18n.js';
import { isObj, num } from '../../lib/util.js';

const t = messages('settings.backup', {
  partProfiles: 'Profiles',
  partLighting: 'Lighting',
  partDevices: 'Devices and drivers',
  partFans: 'Fans',
  partSensors: 'Sensors, alerts and dashboards',
  partScreens: 'Screens',
  partAudio: 'Audio',
  partGames: 'Games',
  partGpu: 'Graphics cards',
  partAppearance: 'Appearance',
  partOsd: 'On-screen display',
  partConnections: 'OpenRGB, network lights and Home Assistant',
  partSettings: 'Start-up, updates, hotkeys, keyboard layouts and tray',
  kindProfile: { one: '1 profile', other: '{n} profiles' },
  kindAutoRule: { one: '1 auto-profile rule', other: '{n} auto-profile rules' },
  kindLook: { one: '1 saved look', other: '{n} saved looks' },
  kindPalette: { one: '1 palette', other: '{n} palettes' },
  kindThreshold: { one: '1 threshold', other: '{n} thresholds' },
  kindDevice: { one: '1 device', other: '{n} devices' },
  kindComponent: { one: '1 component', other: '{n} components' },
  kindDeviceRule: { one: '1 device rule', other: '{n} device rules' },
  kindFanChannel: { one: '1 fan channel', other: '{n} fan channels' },
  kindCurve: { one: '1 fan curve', other: '{n} fan curves' },
  kindCalculatedSensor: { one: '1 calculated sensor', other: '{n} calculated sensors' },
  kindAlert: { one: '1 alert', other: '{n} alerts' },
  kindSound: { one: '1 sound', other: '{n} sounds' },
  kindDashboard: { one: '1 dashboard', other: '{n} dashboards' },
  kindScreen: { one: '1 screen', other: '{n} screens' },
  kindScreenWindow: { one: '1 dashboard window', other: '{n} dashboard windows' },
  kindScreenLayout: { one: '1 screen layout', other: '{n} screen layouts' },
  kindScreenTheme: { one: '1 screen theme', other: '{n} screen themes' },
  kindPicture: { one: '1 picture', other: '{n} pictures' },
  kindMicrophone: { one: '1 microphone', other: '{n} microphones' },
  kindOutput: { one: '1 output', other: '{n} outputs' },
  kindSavedPreset: { one: '1 saved preset', other: '{n} saved presets' },
  kindAnimation: { one: '1 own animation', other: '{n} own animations' },
  kindArea: { one: '1 own area of lights', other: '{n} own areas of lights' },
  kindAdapter: { one: '1 game adapter', other: '{n} game adapters' },
  kindGpuCard: { one: '1 graphics card’s values', other: '{n} graphics cards’ values' },
  kindGpuPreset: { one: '1 GPU preset', other: '{n} GPU presets' },
  kindTheme: { one: '1 theme', other: '{n} themes' },
  kindOpenrgbServer: { one: '1 OpenRGB server', other: '{n} OpenRGB servers' },
  kindNetworkLight: { one: '1 network light', other: '{n} network lights' },
  kindHotkey: { one: '1 hotkey', other: '{n} hotkeys' },
  kindKeyboardLayout: { one: '1 keyboard layout', other: '{n} keyboard layouts' },
  kindOther: '{kind}: {n}',
  withNames: '{what} ({names})',
  settingsOnly: 'settings only',
  replacesSettings: 'Replaces this PC’s settings',
  nothingHere: 'nothing yet',
  holds: 'In the file: {what}',
  replaces: 'Replaces: {what}',
  same: 'The same as on this PC',
  refused: 'Can’t be applied: {why}',
  later: 'Part of it takes effect when Candela starts again.',
  unkeptFans: 'Fans run at least like Balanced until you press Keep on the Cooling page.',
  unkeptGpu: 'Graphics card values wait as presets: apply and keep them once on the Performance page.',
  absent: 'Not on this PC: {list}. Kept for when it’s there.',
  absentDevice: '{name}',
  absentScreen: 'screen {name}',
  absentGpu: 'graphics card {name}',
  absentFanChannel: '{name} fan {channel}',
  pairAgain: 'Pair again or enter the password again here: {list}',
  leftOut: 'Not in the file: {list}',
  leftOutOne: '{what} ({why})',
  leftOutMore: { one: '1 more', other: '{n} more' },
  skipped: 'Left out: {list}',
  made: 'Made {when} on {pc} with Candela {version}.',
  madeNoPc: 'Made {when} with Candela {version}.',
  withSecrets: 'It holds passwords and pairing.',
  withSecretsImport: 'It holds passwords and tokens; the pairing code comes back only when restoring a backup of this PC.',
  secretsLeftOut: 'Not in it: {list}. This PC keeps its own.',
  noSecrets: 'It holds no passwords or pairing.',
  migrated: 'Made by an older Candela: brought up to date as it was read.',
  whyByHand: 'By hand',
  whyBeforeImport: 'Before an import',
  whyBeforeRestore: 'Before a restore',
  whyBeforeUpdate: 'Before the update to {version}',
  whyBeforeUpdateAny: 'Before an update',
  whyExport: 'Exported',
  kb: '{n} kB',
  mb: '{n} MB',
  applied: 'Applied {parts}. The setup before is kept as a backup ({backup}).',
  appliedNoBackup: 'Applied {parts}.',
  appliedNothing: 'Nothing was applied.',
  notApplied: 'Not applied: {list}.',
  notAppliedOne: '{part} ({why})',
  laterParts: '{parts}: takes effect when Candela starts again.',
  startStaysOff: '“Apply at start” stays off: Candela switched it off after a crash. Turn it on again on the Performance page.',
  // A profile file's import (the Profiles page).
  importedWhat: 'Imported {name}: {what}.',
  replacedWhat: 'Replaced {name}: {what}.',
  tookLighting: 'lighting',
  tookFans: { one: 'fan settings for 1 channel', other: 'fan settings for {n} channels' },
  tookCurves: { one: '1 fan curve', other: '{n} fan curves' },
  tookGpu: { one: 'a GPU preset for 1 card', other: 'GPU presets for {n} cards' },
  tookRules: { one: '1 auto-profile rule', other: '{n} auto-profile rules' },
  notHere: 'Not on this PC, kept for when it’s there: {list}.',
  notHereDevice: '{name}',
  notHereFan: '{name} fan {channel}',
  presetsMissing: 'GPU presets this PC doesn’t have, not applied: {list}.',
  presetOne: '{preset} ({card})',
  profileSkipped: 'Left out: {list}.',
  profileSkippedOne: '{what}: {why}',
  fansElsewhere: 'Its fans, GPU presets and rules come in only on the PC Candela runs on.',
  // What a file from elsewhere doesn't decide here, and the addresses it reaches.
  heldHomeAssistant: 'Home Assistant stays as set on this PC.',
  heldMemoryLighting: 'Memory lighting stays as set on this PC.',
  heldMicrophones: 'Microphones for layers stay off.',
  reaches: 'Reaches: {list}',
  reachesHomeAssistant: 'Home Assistant {address}',
  reachesOpenrgb: 'OpenRGB {address}',
  reachesLight: '{name} ({address})',
  reachesAdapter: '{name}: {why}',
  // The service's notes (English), said in the language on show.
  'said.powerAlertsOff': 'these alerts come in switched off, as they act on the PC\'s power: {list}',
  'said.noProfile': 'the alert {name} switches to no profile: there is no profile {p}',
  'said.alertLeftOut': 'the alert {name} was left out: {why}',
  'said.sensorLeftOut': 'the calculated sensor {name} was left out: {why}',
  'said.notWritten': 'the settings couldn\'t be written to disk yet: Candela keeps trying by itself',
  'said.mayReachComputer': '`{key}` may reach another computer: Candela can\'t tell which one `{shown}` is',
  'said.onShare': '`path` is on a network share ({path})',
  'said.mayBeOnShare': '`path` may be on a network share: Candela can\'t tell where %{name}% is',
  'said.isLink': 'it is a link, which Candela doesn\'t follow',
  'said.unreadableWhy': 'it can\'t be read: {why}',
  'said.unreadable': 'it can\'t be read',
  'said.tooLarge': 'it is larger than {n} MB',
  'said.picturesTooLarge': 'the pictures in the file would take more than {n} MB',
  'said.onlyJson': 'a setup file holds only the .json files of this folder',
  'said.idNotName': 'its id can\'t be a file name in a setup file',
  'said.idTaken': 'another file has its id, {id}',
  'said.picture': 'the picture {name}',
  'said.pairingCode': 'the pairing code other computers use',
  // (Files of versions that kept a GitHub token for updates name it.)
  'said.githubToken': 'the GitHub token for updates',
  'said.packKey': 'the key this PC signs its packs with',
  'said.mqttPassword': 'the Home Assistant (MQTT) password',
  'said.lightPairing': 'the pairing of the network light {name}',
  'said.adapterToken': 'the push token of the game adapter {name}',
  'said.adapterTokens': 'the game adapters\' push tokens',
  'said.adapterKeys': 'the keys in the address of the game adapter {name}',
  'said.unreadKept': 'the settings this version couldn\'t read',
});

/** A sentence of the service's, in the language on show. @param {unknown} text */
const saidText = (text) => said('settings.backup', 'said.', String(text ?? ''));

/** The parts of a setup, in the service's order. */
export const PARTS = /** @type {const} */ ([
  'profiles', 'lighting', 'devices', 'fans', 'sensors', 'screens', 'audio', 'games', 'gpu', 'appearance', 'osd', 'connections', 'settings',
]);

/** 'device_rule' → 'DeviceRule'. @param {string} id */
const camel = (id) => id.split('_').map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join('');

/** @param {string} key @param {Record<string, unknown>} [values] */
const tt = (key, values) => t(/** @type {any} */ (key), values);

/** A part's name. @param {string} id */
export function partTitle(id) {
  const key = `part${camel(id)}`;
  const text = tt(key);
  return text === key ? id : text;
}

/**
 * One thing a part holds: "3 profiles (Default, Night, Game)".
 * @param {{ kind?: string, count?: number, names?: string[] }} x
 */
export function thingText(x) {
  const n = num(x?.count, 0);
  const key = `kind${camel(String(x?.kind ?? ''))}`;
  let what = tt(key, { n });
  if (what === key) what = t('kindOther', { kind: String(x?.kind ?? ''), n: formatNumber(n) });
  const names = Array.isArray(x?.names) ? x.names.filter((s) => typeof s === 'string' && s) : [];
  if (!names.length) return what;
  const shown = names.length < n ? [...names, '…'] : names;
  return t('withNames', { what, names: shown.join(', ') });
}

/** What a part holds, in one line ('' for a part of settings alone). @param {unknown} things */
export const thingsText = (things) => (Array.isArray(things) ? things.map(thingText).join(' · ') : '');

/**
 * Megabytes with one decimal (none when whole), kilobytes under one; of 1024,
 * as the service counts its limits ("larger than 16 MB").
 * @param {number} bytes
 */
export function sizeText(bytes) {
  const n = Math.max(0, num(bytes, 0));
  if (n < 1 << 20) return t('kb', { n: formatNumber(Math.max(1, Math.round(n / 1024))) });
  return t('mb', { n: formatNumber(n / (1 << 20), { maximumFractionDigits: 1 }) });
}

/** When a file or backup was made, from its `made_s` (or `made`). @param {Record<string, any>} m */
export function madeWhen(m) {
  const s = num(m?.made_s, 0);
  if (s > 0) return formatDate(new Date(s * 1000), { dateStyle: 'medium', timeStyle: 'short' });
  return String(m?.made ?? '');
}

/** Why a backup was made. @param {Record<string, any>} b */
export function whyText(b) {
  switch (b?.why) {
    case 'by_hand': return t('whyByHand');
    case 'before_import': return t('whyBeforeImport');
    case 'before_restore': return t('whyBeforeRestore');
    case 'before_update': return b.update_to ? t('whyBeforeUpdate', { version: b.update_to }) : t('whyBeforeUpdateAny');
    default: return t('whyExport');
  }
}

/**
 * What a part names that this PC doesn't have, in one line ('' for nothing).
 * @param {unknown} absent  `[{ kind, id, name }]`
 */
export function absentText(absent) {
  if (!Array.isArray(absent) || !absent.length) return '';
  const list = absent.map((a) => {
    const name = String(a?.name || a?.id || '');
    if (a?.kind === 'fan_channel') {
      const [dev, channel] = String(a.id ?? '').split('/');
      return t('absentFanChannel', { name: a?.name || dev, channel: channel ?? '' });
    }
    if (a?.kind === 'screen') return t('absentScreen', { name });
    if (a?.kind === 'gpu') return t('absentGpu', { name });
    return t('absentDevice', { name });
  });
  return t('absent', { list: formatList([...new Set(list)]) });
}

/**
 * The lines of a part of an import's read: what it holds, what it replaces or
 * that it is the same, why it can't be applied, and what to know.
 * @param {Record<string, any>} p  A part of `parts`.
 * @returns {{ holds: string, replaces: string, notes: string[], refused: string }}
 */
export function partLines(p) {
  const holds = thingsText(p?.holds) || t('settingsOnly');
  const here = thingsText(p?.here);
  const replaces = p?.same ? t('same')
    : here ? t('replaces', { what: here })
      : thingsText(p?.holds) ? t('replaces', { what: t('nothingHere') }) : t('replacesSettings');
  /** @type {string[]} */
  const notes = [];
  const absent = absentText(p?.absent);
  if (absent) notes.push(absent);
  if (Array.isArray(p?.pair_again) && p.pair_again.length) notes.push(t('pairAgain', { list: formatList(p.pair_again.map(String)) }));
  if (Array.isArray(p?.left_out) && p.left_out.length) {
    notes.push(t('leftOut', { list: p.left_out.map((/** @type {any} */ l) => t('leftOutOne', { what: saidText(l?.what ?? l?.file ?? ''), why: saidText(l?.why ?? '') })).join('; ') }));
  }
  if (Array.isArray(p?.skipped) && p.skipped.length) notes.push(t('skipped', { list: p.skipped.map(String).join('; ') }));
  if (Array.isArray(p?.notes)) notes.push(...p.notes.map(saidText));
  if (Array.isArray(p?.held)) notes.push(...p.held.map(heldText).filter(Boolean));
  const reaches = reachesText(p?.addresses);
  if (reaches) notes.push(reaches);
  if (p?.later) notes.push(t('later'));
  if (p?.unkept) notes.push(...unkeptLines([String(p.id)]));
  return { holds: t('holds', { what: holds }), replaces, notes, refused: p?.refused ? t('refused', { why: String(p.refused) }) : '' };
}

/** What of a part stays as it is here. @param {any} h */
function heldText(h) {
  switch (h?.what) {
    case 'home_assistant': return t('heldHomeAssistant');
    case 'memory_lighting': return t('heldMemoryLighting');
    case 'microphones': return t('heldMicrophones');
    default: return '';
  }
}

/**
 * The addresses a part reaches beyond this PC, in one line ('' for none).
 * @param {unknown} addresses  `[{ kind, name, address }]`
 */
export function reachesText(addresses) {
  if (!Array.isArray(addresses) || !addresses.length) return '';
  const list = addresses.map((a) => {
    const address = String(a?.address ?? '');
    const name = String(a?.name || address);
    switch (a?.kind) {
      case 'home_assistant': return t('reachesHomeAssistant', { address });
      case 'openrgb': return t('reachesOpenrgb', { address });
      case 'light': return t('reachesLight', { name, address });
      default: {
        const game = a?.kind === 'war_thunder' ? 'War Thunder' : name;
        // Just the computer, where the service names one: "Reaches" is said already.
        const host = /^`\w+` reaches another computer \((.+)\)$/.exec(address)?.[1];
        return host ? t('reachesLight', { name: game, address: host }) : t('reachesAdapter', { name: game, why: saidText(address) });
      }
    }
  });
  return t('reaches', { list: list.join('; ') });
}

/**
 * What an export left out, in one line ('' for nothing), from the answer's header
 * `X-Candela-Left-Out`: `[{ what, why }, …, { more }]` as JSON, percent-encoded.
 * @param {string | null | undefined} header
 */
export function exportLeftOut(header) {
  if (!header) return '';
  let list;
  try { list = JSON.parse(decodeURIComponent(header)); } catch { return ''; }
  if (!Array.isArray(list)) return '';
  const named = list.filter((l) => isObj(l) && l.what).map((l) => t('leftOutOne', { what: saidText(l.what), why: saidText(l.why ?? '') }));
  const more = num(list.find((l) => isObj(l) && l.more)?.more, 0);
  if (more > 0) named.push(t('leftOutMore', { n: more }));
  return named.length ? t('leftOut', { list: named.join('; ') }) : '';
}

/** What of these parts counts in full once it is kept on this PC, a sentence each. @param {unknown} parts */
function unkeptLines(parts) {
  const ids = Array.isArray(parts) ? parts : [];
  return [ids.some((id) => id !== 'gpu') ? t('unkeptFans') : '', ids.includes('gpu') ? t('unkeptGpu') : ''].filter(Boolean);
}

/** The parts ticked at first: those that can be applied and differ from this PC's. @param {unknown} parts */
export function firstTicks(parts) {
  if (!Array.isArray(parts)) return [];
  return parts.filter((p) => isObj(p) && !p.refused && !p.same).map((p) => String(p.id));
}

/**
 * The file's facts, a line each: when, where and by which Candela it was made,
 * its secrets, and an older format brought up to date. An imported file never
 * replaces the pairing code (`restore`: a backup of this PC's does).
 * @param {Record<string, any>} read  The answer of a read.
 * @param {{ restore?: boolean }} [opts]
 */
export function factLines(read, { restore = false } = {}) {
  const when = madeWhen(read);
  const version = String(read?.candela || '?');
  const lines = [read?.pc ? t('made', { when, pc: read.pc, version }) : t('madeNoPc', { when, version })];
  if (read?.secrets) lines.push(t(restore ? 'withSecrets' : 'withSecretsImport'));
  else if (Array.isArray(read?.secrets_left_out) && read.secrets_left_out.length) lines.push(t('secretsLeftOut', { list: formatList(read.secrets_left_out.map(saidText)) }));
  else lines.push(t('noSecrets'));
  if (read?.migrated_from != null) lines.push(t('migrated'));
  return lines;
}

/**
 * What an import or a restore did, in one or two lines: what was applied and
 * the backup made first; what wasn't, with why; what waits for the next start or
 * to be kept on this PC.
 * @param {Record<string, any>} result  `result` of the answer.
 */
export function appliedLines(result) {
  const applied = Array.isArray(result?.applied) ? result.applied.map((/** @type {string} */ id) => partTitle(id)) : [];
  const backup = String(result?.backup?.name ?? '');
  /** @type {string[]} */
  const lines = [];
  if (!applied.length) lines.push(t('appliedNothing'));
  else lines.push(backup ? t('applied', { parts: formatList(applied), backup }) : t('appliedNoBackup', { parts: formatList(applied) }));
  /** @type {string[]} */
  const more = [];
  const refused = isObj(result?.refused) ? Object.entries(result.refused) : [];
  const not = [
    ...refused.map(([id, why]) => t('notAppliedOne', { part: partTitle(id), why: String(why) })),
    ...(Array.isArray(result?.skipped) ? result.skipped.map(String) : []),
  ];
  if (not.length) more.push(t('notApplied', { list: not.join('; ') }));
  const later = Array.isArray(result?.later) ? result.later.map((/** @type {string} */ id) => partTitle(id)) : [];
  if (later.length) more.push(t('laterParts', { parts: formatList(later) }));
  more.push(...unkeptLines(result?.unkept));
  if (result?.start_stays_off) more.push(t('startStaysOff'));
  if (Array.isArray(result?.notes)) more.push(...result.notes.map(saidText));
  if (more.length) lines.push(more.join(' '));
  return lines;
}

/**
 * What a profile file's import brought in, and what didn't apply, in one or two
 * lines (POST /api/profiles/import). An older service answers without `took`.
 * @param {Record<string, any>} r  The answer. @param {string} name
 */
export function profileImportLines(r, name) {
  const took = isObj(r?.took) ? r.took : { lighting: true };
  /** @type {string[]} */
  const what = [];
  if (took.lighting !== false) what.push(t('tookLighting'));
  const n = (/** @type {string} */ k) => num(took[k], 0);
  if (n('fan_channels')) what.push(t('tookFans', { n: n('fan_channels') }));
  if (n('fan_curves')) what.push(t('tookCurves', { n: n('fan_curves') }));
  if (n('gpu')) what.push(t('tookGpu', { n: n('gpu') }));
  if (n('auto_rules')) what.push(t('tookRules', { n: n('auto_rules') }));
  const lines = [t(r?.replaced ? 'replacedWhat' : 'importedWhat', { name, what: formatList(what) })];
  /** @type {string[]} */
  const more = took.fans_unkept ? [t('unkeptFans')] : [];
  const absent = Array.isArray(r?.absent) ? r.absent : [];
  const kept = absent.filter((/** @type {any} */ a) => a?.kind !== 'gpu_preset').map((/** @type {any} */ a) => {
    if (a?.kind === 'fan_channel') {
      const [dev, channel] = String(a.id ?? '').split('/');
      return t('notHereFan', { name: a?.name || dev, channel: channel ?? '' });
    }
    return t('notHereDevice', { name: String(a?.name || a?.id || '') });
  });
  if (kept.length) more.push(t('notHere', { list: formatList([...new Set(kept)]) }));
  const presets = absent.filter((/** @type {any} */ a) => a?.kind === 'gpu_preset')
    .map((/** @type {any} */ a) => t('presetOne', { preset: String(a?.name || '?'), card: String(a?.id ?? '') }));
  if (presets.length) more.push(t('presetsMissing', { list: formatList(presets) }));
  const skipped = Array.isArray(r?.skipped) ? r.skipped : [];
  if (skipped.some((/** @type {any} */ s) => s?.what === 'fans')) more.push(t('fansElsewhere'));
  const others = skipped.filter((/** @type {any} */ s) => s?.what !== 'fans');
  if (others.length) {
    more.push(t('profileSkipped', {
      list: others.map((/** @type {any} */ s) => t('profileSkippedOne', { what: String(s?.id || s?.what || ''), why: String(s?.why ?? '') })).join('; '),
    }));
  }
  if (more.length) lines.push(more.join(' '));
  return lines;
}
