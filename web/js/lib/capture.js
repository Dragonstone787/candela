// @ts-check
// Device capture (no DOM): durations, sizes, dropped traffic in words, export
// links, how Windows' USB tracing went. The contract is `/api/capture/*`.

import { enc, isObj, num } from './util.js';
import { fmtFixed, listText } from './format.js';
import { formatDate, formatNumber, messages } from './i18n.js';

const tr = messages('shell.capture-lib', {
  kb: '{n} KB',
  mb: '{n} MB',
  noDevice: 'No device',
  unknownDevice: 'unknown device',
  'source.etw': 'Windows’ USB tracing',
  'source.candela': 'Candela’s own drivers',
  'source.import': 'Imported',
  unknownSystem: 'an unknown system',
  withDataOf: '{done} of {all} transfers that moved data came with it',
  noData: 'No transfer moved data',
  withData: '{n} with data',
  noneWithData: 'none with data',
  bytes: { one: '{n} byte', other: '{n} bytes' },
  unread: '{n} not readable',
  unknown: 'unknown',
  'dropped.other_devices': '{n} from other devices',
  'dropped.input_reports': '{n} keyboard and mouse input',
  'dropped.unknown_input': '{n} input from unidentified devices',
  'dropped.media': '{n} audio, video and storage data',
  'dropped.over_limit': '{n} past the size limit',
});

/**
 * A duration in microseconds: "12 s", "1 min 5 s", "1 h 2 min".
 * @param {unknown} us
 */
export function fmtDuration(us) {
  const s = typeof us === 'number' && Number.isFinite(us) ? Math.max(0, Math.floor(us / 1e6)) : 0;
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), sec = s % 60;
  if (h) return `${h} h ${m} min`;
  if (m) return `${m} min ${sec} s`;
  return `${sec} s`;
}

/**
 * A size in bytes: "830 bytes", "48 KB", "1.2 MB".
 * @param {unknown} n
 */
export function fmtBytes(n) {
  const b = typeof n === 'number' && Number.isFinite(n) ? Math.max(0, n) : 0;
  if (b < 1000) return tr('bytes', { n: b });
  if (b < 1e6) return tr('kb', { n: Math.round(b / 1000) });
  return tr('mb', { n: fmtFixed(b / 1e6, b < 1e7 ? 1 : 0) });
}

/** A count with thousands separators. @param {unknown} n */
export const fmtCount = (n) => (typeof n === 'number' && Number.isFinite(n) ? formatNumber(n) : '0');

/** What a capture leaves out, as the service names it. */
const DROPPED = /** @type {const} */ (['other_devices', 'input_reports', 'unknown_input', 'media', 'over_limit']);

/**
 * What the privacy filter and the limits left out, in words: "4,120 from other
 * devices and 12 keyboard and mouse input"; empty when nothing was.
 * @param {any} dropped  `dropped` of a capture.
 */
export function droppedText(dropped) {
  if (!isObj(dropped)) return '';
  const parts = DROPPED.filter((k) => typeof dropped[k] === 'number' && dropped[k] > 0).map((k) => tr(`dropped.${k}`, { n: fmtCount(dropped[k]) }));
  return listText(parts);
}

/**
 * The devices of a capture: "UNI HUB SL-INF (Lian Li)", "A and B".
 * @param {unknown} devices  `[{name, vendor, vid, pid}]`.
 */
export function devicesText(devices) {
  const list = Array.isArray(devices) ? devices.filter(isObj) : [];
  if (!list.length) return tr('noDevice');
  return listText(list.map((d) => (d.vendor && !String(d.name || '').startsWith(d.vendor) ? `${d.name || usbIds(d)} (${d.vendor})` : String(d.name || usbIds(d)))));
}

/** "0cf2:a102" @param {any} d */
export const usbIds = (d) => (d?.vid ? `${d.vid}:${d.pid || '????'}` : tr('unknownDevice'));

/** @type {Record<string, string>} */
const SOURCE = { get etw() { return tr('source.etw'); }, usbpcap: 'USBPcap', usbmon: 'usbmon', get candela() { return tr('source.candela'); }, get import() { return tr('source.import'); } };
/** Where a capture came from, in words. @param {unknown} s */
export const sourceText = (s) => SOURCE[String(s)] || String(s || tr('unknown'));

/** @type {Record<string, string>} */
const PLATFORM = { windows: 'Windows', linux: 'Linux', macos: 'macOS' };
/** An operating system's name, as people write it. @param {unknown} p */
export const platformName = (p) => PLATFORM[String(p)] || String(p || tr('unknownSystem'));

/**
 * The address of an export.
 * @param {string} id
 * @param {'json' | 'pcapng' | 'replay'} format
 * @param {number} [device]  For `replay`: which device's trace.
 */
export function exportUrl(id, format, device) {
  return `/api/capture/sessions/${enc(id)}/export?format=${format}${format === 'replay' ? `&device=${device ?? 0}` : ''}`;
}

/**
 * The file an export downloads as.
 * @param {string} id
 * @param {'json' | 'pcapng' | 'replay'} format
 * @param {number} [device]
 */
export function exportName(id, format, device) {
  if (format === 'json') return `${id}.candela-capture.json`;
  if (format === 'pcapng') return `${id}.pcapng`;
  return `${id}-device${device ?? 0}.jsonl`;
}

/**
 * A capture's date for people, in this browser's time zone: "10 Dec 2026, 15:30".
 * @param {unknown} iso
 */
export function fmtWhen(iso) {
  const d = new Date(String(iso || ''));
  if (Number.isNaN(d.getTime())) return String(iso || '');
  return formatDate(d, { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' });
}

/**
 * Whether a file looks like something the import takes: pcap, pcapng (by their
 * first bytes) or a capture document (JSON).
 * @param {Uint8Array} head  The file's first bytes.
 * @returns {'pcap' | 'pcapng' | 'json' | null}
 */
export function sniffCapture(head) {
  if (head.length >= 4) {
    const m = (head[0] << 24 | head[1] << 16 | head[2] << 8 | head[3]) >>> 0;
    if (m === 0x0a0d0d0a) return 'pcapng';
    if ([0xa1b2c3d4, 0xd4c3b2a1, 0xa1b23c4d, 0x4d3cb2a1].includes(m)) return 'pcap';
  }
  for (const b of head) {
    if (b === 0x20 || b === 0x09 || b === 0x0a || b === 0x0d || b === 0xef || b === 0xbb || b === 0xbf) continue;
    return b === 0x7b ? 'json' : null;
  }
  return null;
}

/** UCX's transfer completions (control, control EX, bulk or interrupt; with and without data). */
const COMPLETIONS = [21, 22, 24, 25, 27, 28, 29];

/**
 * How Windows' USB tracing went, from a capture's `etw` summary, for its Details:
 * the keywords the transfers were traced with ("0x8181") and their names, how
 * many transfers came with their data, and each kind of completion that came
 * ("21 control transfer done: 1,003, none with data"). Null for captures without
 * a summary.
 * @param {unknown} etw
 * @returns {{ keywords: string, names: string, data: string, events: string[] } | null}
 */
export function etwText(etw) {
  if (!isObj(etw)) return null;
  const providers = Array.isArray(etw.providers) ? etw.providers.filter(isObj) : [];
  const ucx = providers.find((p) => String(p.name || '').endsWith('-UCX'));
  const names = Array.isArray(ucx?.keyword_names) ? ucx.keyword_names.join(', ') : '';
  const keywords = ucx ? String(ucx.keywords || '?') : 'unknown';
  const withData = num(etw.with_data), moved = withData + num(etw.without_data);
  const data = moved ? tr('withDataOf', { done: fmtCount(withData), all: fmtCount(moved) }) : tr('noData');
  /** @type {Map<number, {what: string, count: number, withData: number, unread: number}>} */
  const byId = new Map();
  for (const e of Array.isArray(etw.events) ? etw.events.filter(isObj) : []) {
    const own = num(e.count) - num(e.other_devices);
    if (!String(e.provider || '').endsWith('-UCX') || !COMPLETIONS.includes(e.id) || own <= 0) continue;
    const row = byId.get(e.id) || { what: String(e.what || ''), count: 0, withData: 0, unread: 0 };
    row.count += own;
    row.withData += num(e.with_data);
    row.unread += num(e.data_unread);
    byId.set(e.id, row);
  }
  const events = [...byId].sort(([a], [b]) => a - b)
    .map(([id, r]) => `${id} ${r.what}: ${fmtCount(r.count)}, ${r.withData ? tr('withData', { n: fmtCount(r.withData) }) : tr('noneWithData')}${r.unread ? `, ${tr('unread', { n: fmtCount(r.unread) })}` : ''}`);
  return { keywords, names, data, events };
}

/**
 * Whether none of a capture's transfers came with their data (rather than some):
 * a capture's summary of Windows' USB tracing says; without one, the capture page
 * only warns when none did.
 * @param {unknown} etw
 */
export const noneWithData = (etw) => !isObj(etw) || num(etw.with_data) === 0;
