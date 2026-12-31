// @ts-check
// Game adapters (no DOM): the source types and their fields, UDP addresses,
// binary layouts and push tokens. The contract is the adapter file format in
// docs/develop/api/adapters.md (`PUT /api/adapters/{id}`).

import { isObj } from './util.js';
import { messages } from './i18n.js';

const tr = messages('games.adapter-words', {
  'kind.builtin': 'Built into Candela',
  'kind.http_poll': 'Polls a local web server',
  'kind.http_push': 'Receives pushed data',
  'kind.udp_json': 'Listens for UDP datagrams',
  'kind.udp_binary': 'Decodes binary UDP datagrams',
  'kind.shared_memory': 'Reads memory the game shares',
  'kind.tcp_json': 'Reads the game’s TCP data stream',
  'kind.pipboy': 'Listens as a Pip-Boy app',
  'kind.file': 'Follows a log file',
  'kind.script': 'Runs your script',
  noValues: 'Add at least one value.',
  badName: 'Value {n}: give it a name of letters, digits, _, - and . (not at the start or end).',
  nameTwice: 'Value {n}: the name {name} is used twice.',
  noType: 'Value {n}: choose its type.',
  badOffset: 'Value {n}: its offset must be a whole number of bytes from 0.',
  pastEnd: 'Value {n} ({name}) ends at byte {end}, past the end of a {size}-byte datagram.',
});

/** Each source type in words, as the adapter list shows it. @type {Record<string, string>} */
export const ADAPTER_KINDS = {
  get builtin() { return tr('kind.builtin'); },
  get http_poll() { return tr('kind.http_poll'); },
  get http_push() { return tr('kind.http_push'); },
  get udp_json() { return tr('kind.udp_json'); },
  get udp_binary() { return tr('kind.udp_binary'); },
  get shared_memory() { return tr('kind.shared_memory'); },
  get tcp_json() { return tr('kind.tcp_json'); },
  get pipboy() { return tr('kind.pipboy'); },
  get file() { return tr('kind.file'); },
  get script() { return tr('kind.script'); },
};

/** Types whose adapter waits for the game to send (no polling, no process of its own). */
export const WAITING_KINDS = new Set(['http_push', 'udp_json', 'udp_binary', 'file']);

/** The fields only one source type reads; switching types drops the old type's. @type {Record<string, string[]>} */
const TYPE_FIELDS = {
  http_poll: ['url', 'urls', 'interval_ms', 'timeout_ms'],
  http_push: ['token'],
  udp_json: ['bind'],
  udp_binary: ['bind', 'layout', 'length', 'magic', 'packets'],
  shared_memory: ['map', 'layout', 'magic', 'maps', 'interval_ms'],
  tcp_json: ['connect'],
  pipboy: ['connect'],
  file: ['path', 'patterns', 'keep'],
  script: ['command', 'cwd', 'env'],
};

/** What a new definition of each type starts with. @type {Record<string, Record<string, unknown>>} */
const TYPE_START = {
  http_poll: { url: 'http://127.0.0.1:8080/' },
  http_push: {},
  udp_json: { bind: '127.0.0.1:4123' },
  udp_binary: { bind: '127.0.0.1:5300', layout: [{ name: 'value', offset: 0, type: 'f32le' }] },
  shared_memory: { map: '', layout: [{ name: 'value', offset: 0, type: 'f32le' }] },
  tcp_json: { connect: '127.0.0.1:49123' },
  pipboy: { process: 'Fallout4.exe' },
  file: { path: '' },
  script: { command: [] },
};

/** The source types in the order the editor offers them. */
export const SOURCE_TYPES = ['http_poll', 'http_push', 'udp_json', 'udp_binary', 'shared_memory', 'tcp_json', 'pipboy', 'file', 'script'];

/**
 * A definition with another source type: the old type's own fields go, the new
 * type's are added where missing; the rest (name, signals, events…) stays.
 * @param {Record<string, any>} def
 * @param {string} type
 */
export function switchType(def, type) {
  const out = { ...def };
  for (const [t, fields] of Object.entries(TYPE_FIELDS)) {
    if (t === type) continue;
    for (const f of fields) if (!(TYPE_FIELDS[type] || []).includes(f)) delete out[f];
  }
  out.type = type;
  for (const [k, v] of Object.entries(TYPE_START[type] || {})) if (!(k in out)) out[k] = JSON.parse(JSON.stringify(v));
  return out;
}

/* ─── UDP: where it listens ─── */

/**
 * `bind` read for the form: the port, and whether other computers may send
 * (`all`), or another address (`host`) only the JSON can show.
 * @param {unknown} bind  A port (4123, "4123") or "address:port".
 * @returns {{ port: number | null, all: boolean, host: string | null }}
 */
export function parseBind(bind) {
  if (typeof bind === 'number') return { port: Number.isInteger(bind) ? bind : null, all: false, host: null };
  const t = String(bind ?? '').trim();
  if (/^\d+$/.test(t)) return { port: Number(t), all: false, host: null };
  const m = /^\[?([^\]]*?)\]?:(\d+)$/.exec(t);
  if (!m) return { port: null, all: false, host: t || null };
  const host = m[1];
  const port = Number(m[2]);
  if (host === '127.0.0.1' || host === 'localhost' || host === '::1') return { port, all: false, host: null };
  if (host === '0.0.0.0' || host === '::') return { port, all: true, host: null };
  return { port, all: false, host };
}

/**
 * `bind` for a port: this PC only (127.0.0.1), or every network (0.0.0.0).
 * @param {number} port
 * @param {boolean} all
 */
export const formatBind = (port, all) => `${all ? '0.0.0.0' : '127.0.0.1'}:${port}`;

/* ─── Binary datagrams ─── */

/** The value types of a layout field, with their sizes in bytes. @type {[string, number][]} */
export const FIELD_TYPES = [
  ['u8', 1], ['i8', 1], ['u16le', 2], ['i16le', 2], ['u32le', 4], ['i32le', 4], ['u64le', 8], ['i64le', 8],
  ['f32le', 4], ['f64le', 8], ['u16be', 2], ['i16be', 2], ['u32be', 4], ['i32be', 4], ['u64be', 8], ['i64be', 8],
  ['f32be', 4], ['f64be', 8],
];
/** @param {unknown} type */
export const fieldSize = (type) => FIELD_TYPES.find(([t]) => t === String(type).trim().toLowerCase())?.[1] ?? 0;

/**
 * `length` as a list of accepted datagram sizes (empty: any size).
 * @param {unknown} length  A number or a list of numbers.
 * @returns {number[]}
 */
export function lengthList(length) {
  if (typeof length === 'number') return [length];
  return Array.isArray(length) ? length.filter((n) => typeof n === 'number') : [];
}

/**
 * Sizes typed as "324" or "311, 331": `length` as the file writes it (a number, a
 * list, or undefined for any size); null when the text isn't that.
 * @param {string} text
 * @returns {number | number[] | undefined | null}
 */
export function lengthFromText(text) {
  const parts = String(text).split(/[\s,;]+/).filter(Boolean);
  if (!parts.length) return undefined;
  const nums = parts.map(Number);
  if (nums.some((n) => !Number.isInteger(n) || n < 1 || n > 65507) || nums.length > 16) return null;
  return nums.length === 1 ? nums[0] : nums;
}

/**
 * `magic` for the form: its offset and its bytes as hexadecimal.
 * @param {unknown} magic  "e807" or `{offset, hex}`.
 */
export function parseMagic(magic) {
  if (typeof magic === 'string') return { offset: 0, hex: magic };
  if (isObj(magic)) return { offset: typeof magic.offset === 'number' ? magic.offset : 0, hex: String(magic.hex ?? '') };
  return { offset: 0, hex: '' };
}

/** Hexadecimal bytes, spaces allowed ("CE FA"): normalised, or null. @param {string} text */
export function hexBytes(text) {
  const t = String(text).replace(/\s+/g, '').toLowerCase();
  return /^([0-9a-f]{2})+$/.test(t) ? t : null;
}

/**
 * Problems with a layout the service would refuse, or values that can't fit in
 * the datagrams it accepts; one text per problem.
 * @param {unknown} layout
 * @param {number[]} lengths  Accepted datagram sizes (empty: any).
 * @returns {string[]}
 */
export function layoutProblems(layout, lengths = []) {
  const list = Array.isArray(layout) ? layout : [];
  const out = [];
  if (!list.length) out.push(tr('noValues'));
  const seen = new Set();
  const shortest = lengths.length ? Math.min(...lengths) : null;
  list.forEach((f, i) => {
    const n = i + 1;
    const name = String(f?.name ?? '');
    if (!/^[A-Za-z0-9_\-.]{1,64}$/.test(name) || name.startsWith('.') || name.endsWith('.') || name.includes('..')) {
      out.push(tr('badName', { n }));
    } else if (seen.has(name)) out.push(tr('nameTwice', { n, name }));
    seen.add(name);
    const size = fieldSize(f?.type);
    if (!size) out.push(tr('noType', { n }));
    const off = f?.offset;
    if (typeof off !== 'number' || !Number.isInteger(off) || off < 0) out.push(tr('badOffset', { n }));
    else if (size && shortest !== null && off + size > shortest) out.push(tr('pastEnd', { n, name, end: off + size, size: shortest }));
  });
  return out;
}

/* ─── Push tokens ─── */

/**
 * The push address with the token in it, ready for a game's configuration.
 * @param {string} url
 * @param {string | null | undefined} token
 */
export function pushUrlWithToken(url, token) {
  if (!token) return url;
  return `${url}${url.includes('?') ? '&' : '?'}token=${encodeURIComponent(token)}`;
}

/** A new random push token: 32 hexadecimal digits, as the service makes them. */
export function newToken() {
  const bytes = new Uint8Array(16);
  globalThis.crypto.getRandomValues(bytes);
  return [...bytes].map((b) => b.toString(16).padStart(2, '0')).join('');
}

/**
 * A template's description split into its text and the file it asks for (a
 * game's configuration or a script, after the first blank line). In the file,
 * TOKEN becomes this adapter's push token and Candela's default push address
 * the one this adapter has, so it can be copied as it is.
 * @param {unknown} text
 * @param {{ token?: string | null, pushUrl?: string | null }} [fill]
 * @returns {{ intro: string, code: string }}
 */
export function describeTemplate(text, { token, pushUrl } = {}) {
  const t = String(text ?? '');
  const at = t.search(/\n[ \t]*\n/);
  const intro = (at < 0 ? t : t.slice(0, at)).trim();
  let code = at < 0 ? '' : t.slice(at).replace(/^\n[ \t]*\n/, '').replace(/\s+$/, '');
  if (token) code = code.replace(/\bTOKEN\b/g, token);
  if (pushUrl) code = code.replace(/https?:\/\/127\.0\.0\.1:7733\/api\/adapters\/[A-Za-z0-9_]+\/push/g, pushUrl);
  return { intro, code };
}
