// Elgato Wave Link (the Audio page): what the Wave Link card says and lists, from
// `GET /api/wavelink`, and whether it shows (the Wave Link module on) or
// points to the module: the effects by input and channel (a grid, or a list on
// narrow screens), each input's and channel's "Re-arm" choice and its all on / all
// off. Pure helpers, so the tests can check them without a page.

import { formatDate, messages } from './i18n.js';
import { isObj } from './util.js';

/** The words of the card's lines and its effects, in one place for translations. */
const t = messages('audio.lib.wavelink', {
  connected: 'Connected to Wave Link.',
  connectedTo: 'Connected to Wave Link {version}.',
  absent: 'Wave Link isn’t running.',
  absentText: 'Candela connects when it starts.',
  incompatible: 'This Wave Link isn’t supported.',
  incompatibleText: 'Candela leaves it alone and looks again in ten minutes; nothing is re-armed meanwhile.',
  off: 'Off: the service doesn’t look for Wave Link.',
  rearming: 'Re-arming…',
  retrying: 'Some effects came up off: switching them on again.',
  retryingIn: 'Some effects came up off: switching them on again in {s} s.',
  // When a re-arm ran or a window opened.
  'cause.start': 'after sign-in',
  'cause.wake': 'after waking',
  'cause.wave_link': 'after Wave Link started',
  'cause.request': 'on request',
  waiting: 'Waiting for Wave Link to be ready.',
  waitingLeft: 'Waiting for Wave Link to be ready ({s} s left).',
  waitingFor: 'Waiting for Wave Link to be ready, {cause}.',
  waitingForLeft: 'Waiting for Wave Link to be ready, {cause} ({s} s left).',
  justNow: 'just now',
  secondsAgo: '{n} s ago',
  minutesAgo: '{n} min ago',
  none: 'None since the service started.',
  whenWhy: '{when}, {cause}',
  last: '{when}: {message}',
  cantRun: 'Wave Link says it can’t run on this PC.',
  offThere: 'Off in Wave Link; a re-arm switches it on.',
  keepOff: 'Keep it off',
  onThere: 'On in Wave Link; a re-arm leaves it out.',
  keepOn: 'Re-arm it too',
  channel: 'Channel',
  channels: 'Channels',
  input: 'Input',
  inputOf: 'Input of {device}',
  inputLabel: '{name} ({device})',
});

/**
 * A line of the card: what it says, how (`ok`, `warn` or plain), and more.
 * @typedef {object} WaveLinkLine
 * @property {string} text
 * @property {'' | 'ok' | 'warn'} kind
 * @property {string} [detail]
 */

/**
 * One effect's switch.
 * @typedef {object} EffectRow
 * @property {Record<string, string>} key  What the service takes back: `{channel, effect}` or `{device, input, effect}`.
 * @property {string} id       What identifies it on the card.
 * @property {string} name
 * @property {boolean} on      Wave Link's switch now.
 * @property {boolean} wanted  What Candela keeps.
 * @property {boolean} supported
 * @property {string} [note]   When Wave Link's switch isn't what Candela keeps, or the effect can't run.
 * @property {string} [keep]   Then, the label of the button that keeps Wave Link's switch as it is.
 */

/**
 * A channel or an input, with its effects.
 * @typedef {object} EffectGroup
 * @property {string} id
 * @property {string} name
 * @property {string} kind  "Channel", or the input's device.
 * @property {'channel' | 'input'} type
 * @property {string} device  An input's device's id ('' for a channel).
 * @property {string} deviceName  An input's device's name ('' for a channel).
 * @property {string} label  What names it alone: a channel's name, an input's with its device's when they differ.
 * @property {Record<string, string>} owner  `{channel}` or `{device, input}`, as `excluded` lists it.
 * @property {boolean} rearm  Re-arms include it (its "Re-arm" choice).
 * @property {EffectRow[]} effects
 */

/**
 * A heading over columns of the grid: an input device's name over its inputs, or
 * "Channels".
 * @typedef {object} GridHead
 * @property {string} name
 * @property {number} span  How many columns it covers.
 * @property {boolean} merged  One input named as its device: one heading for both.
 */

/**
 * One row of the grid: the same effect (by Wave Link's name, else its id) on each
 * input and channel.
 * @typedef {object} GridRow
 * @property {string} id
 * @property {string} name
 * @property {(EffectRow | null)[]} cells  One per column: the effect there, or null where it isn't.
 */

/**
 * The effects by input and channel: the effects as rows, the inputs (under their
 * devices) and then the channels as columns.
 * @typedef {object} EffectGrid
 * @property {GridHead[]} heads
 * @property {EffectGroup[]} columns
 * @property {GridRow[]} rows
 * @property {boolean} choice  The service takes the "Re-arm" choice (`excluded`).
 */

/** When a re-arm ran or a window opened, and the words for it. */
const CAUSES = /** @type {const} */ ({
  start: 'cause.start',
  sign_in: 'cause.start',
  wake: 'cause.wake',
  wave_link: 'cause.wave_link',
  request: 'cause.request',
});

/** @param {unknown} v */
const str = (v) => (typeof v === 'string' ? v : '');
/** @param {unknown} v */
const list = (v) => (Array.isArray(v) ? v.filter(isObj) : []);
/** A cause in words; '' for none, or one the page doesn't know. @param {unknown} c */
const causeText = (c) => (Object.hasOwn(CAUSES, str(c)) ? t(CAUSES[/** @type {keyof typeof CAUSES} */ (c)]) : '');

/**
 * Whether the card shows: where Wave Link can run, while the Wave Link module is
 * on (Modules).
 * @param {any} v  `GET /api/wavelink`
 */
export function wavelinkShown(v) {
  return isObj(v) && v.supported === true && v.installed === true;
}

/**
 * Whether the Audio page points to the Wave Link module instead: where Wave Link
 * can run, while the module is off.
 * @param {any} v  `GET /api/wavelink`
 */
export function wavelinkOffered(v) {
  return isObj(v) && v.supported === true && v.installed === false;
}

/**
 * Whether Candela talks to Wave Link now (the button and the switches work).
 * @param {any} v
 */
export function wavelinkConnected(v) {
  return isObj(v) && v.state === 'connected';
}

/**
 * Where Wave Link stands.
 * @param {any} v
 * @returns {WaveLinkLine}
 */
export function stateLine(v) {
  const w = isObj(v) ? v : {};
  switch (w.state) {
    case 'connected':
      return { text: str(w.version) ? t('connectedTo', { version: w.version }) : t('connected'), kind: 'ok' };
    case 'absent':
      return { text: t('absent'), kind: '', detail: t('absentText') };
    case 'incompatible':
      return { text: str(w.message) || t('incompatible'), kind: 'warn', detail: t('incompatibleText') };
    default:
      return { text: t('off'), kind: '' };
  }
}

/**
 * What the re-arm is doing now, or null.
 * @param {any} v
 * @returns {WaveLinkLine|null}
 */
export function activityLine(v) {
  const w = isObj(v) ? v : {};
  if (w.busy === 'rearming') return { text: t('rearming'), kind: '' };
  if (w.busy === 'retrying') {
    return { text: typeof w.retry_in_s === 'number' ? t('retryingIn', { s: w.retry_in_s }) : t('retrying'), kind: 'warn' };
  }
  if (w.busy === 'waiting' && isObj(w.window)) {
    const cause = causeText(w.window.cause);
    const s = w.window.left_s;
    const left = typeof s === 'number';
    return { text: cause ? t(left ? 'waitingForLeft' : 'waitingFor', { cause, s }) : t(left ? 'waitingLeft' : 'waiting', { s }), kind: '' };
  }
  return null;
}

/**
 * When something happened: "2 min ago" within the hour, else the date and time.
 * @param {number} atMs
 * @param {number} nowMs
 */
export function whenText(atMs, nowMs) {
  const ago = (nowMs - atMs) / 1000;
  if (ago >= 0 && ago < 1.5) return t('justNow');
  if (ago >= 0 && ago < 60) return t('secondsAgo', { n: Math.round(ago) });
  if (ago >= 0 && ago < 3600) return t('minutesAgo', { n: Math.round(ago / 60) });
  return formatDate(atMs, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
}

/**
 * The last re-arm: when, why and how it ended.
 * @param {any} v
 * @param {number} [nowMs]
 * @returns {WaveLinkLine}
 */
export function lastLine(v, nowMs = Date.now()) {
  const last = isObj(v) && isObj(v.last) ? v.last : null;
  if (!last) return { text: t('none'), kind: '' };
  const when = typeof last.at_ms === 'number' ? whenText(last.at_ms, nowMs) : '';
  const cause = causeText(last.cause);
  const head = when && cause ? t('whenWhy', { when, cause }) : when || cause;
  const kind = last.outcome === 'done' ? 'ok' : ['partly', 'failed', 'not_ready'].includes(last.outcome) ? 'warn' : '';
  const message = str(last.message);
  return { text: head ? t('last', { when: `${head.charAt(0).toUpperCase()}${head.slice(1)}`, message }) : message, kind };
}

/**
 * One effect's row. Switched in Wave Link itself right after a wake or sign-in, an
 * effect keeps what Candela remembers until it is switched here (or kept as it
 * is); at other times the service remembers the switch. On a channel or input
 * re-arms leave out, a re-arm doesn't touch it: no note then.
 * @param {string} group  The id of its channel or input on the card.
 * @param {Record<string, string>} key
 * @param {any} e
 * @param {boolean} rearm  Re-arms include its channel or input.
 * @returns {EffectRow}
 */
function effectRow(group, key, e, rearm) {
  const on = e.on === true;
  const wanted = typeof e.wanted === 'boolean' ? e.wanted : on;
  const supported = e.supported !== false;
  /** @type {EffectRow} */
  const row = { key, id: `${group}/${key.effect}`, name: str(e.name) || key.effect, on, wanted, supported };
  if (!supported) row.note = t('cantRun');
  else if (rearm && wanted && !on) Object.assign(row, { note: t('offThere'), keep: t('keepOff') });
  else if (rearm && !wanted && on) Object.assign(row, { note: t('onThere'), keep: t('keepOn') });
  return row;
}

/**
 * The channels and inputs that have effects, channels first, as Wave Link lists them.
 * @param {any} v
 * @returns {EffectGroup[]}
 */
export function effectGroups(v) {
  const w = isObj(v) ? v : {};
  /** @type {EffectGroup[]} */
  const out = [];
  for (const c of list(w.channels)) {
    const id = str(c.id), group = `channel/${id}`, rearm = c.rearm !== false;
    const effects = list(c.effects).filter((e) => str(e.effect)).map((e) => effectRow(group, { channel: id, effect: str(e.effect) }, e, rearm));
    if (!id || !effects.length) continue;
    const name = str(c.name) || id;
    out.push({ id: group, name, kind: t('channel'), type: 'channel', device: '', deviceName: '', label: name, owner: { channel: id }, rearm, effects });
  }
  for (const i of list(w.inputs)) {
    const device = str(i.device), input = str(i.id), group = `input/${device}/${input}`, rearm = i.rearm !== false;
    const effects = list(i.effects).filter((e) => str(e.effect)).map((e) => effectRow(group, { device, input, effect: str(e.effect) }, e, rearm));
    if (!device || !input || !effects.length) continue;
    const name = str(i.name) || input;
    const deviceName = str(i.device_name);
    const other = deviceName && deviceName !== name;
    out.push({
      id: group, name, kind: other ? t('inputOf', { device: deviceName }) : t('input'), type: 'input', device, deviceName: deviceName || device,
      label: other ? t('inputLabel', { name, device: deviceName }) : name, owner: { device, input }, rearm, effects,
    });
  }
  return out;
}

/** @param {string} name */
const sameName = (name) => name.trim().toLowerCase();

/**
 * The effects by input and channel. Columns: the inputs first, under their
 * device's name, then the channels, with Wave Link's names. Rows: an effect on
 * several inputs and channels shares one when Wave Link gives it the same name (any
 * case), else the same id; two of the same name on one input or channel get a row
 * each ("EQ", "EQ (2)").
 * @param {any} v  `GET /api/wavelink`
 * @returns {EffectGrid}
 */
export function effectGrid(v) {
  const groups = effectGroups(v);
  const columns = [...groups.filter((g) => g.type === 'input'), ...groups.filter((g) => g.type === 'channel')];
  /** @type {GridHead[]} */
  const heads = [];
  let under = '';
  for (const c of columns) {
    const at = c.type === 'input' ? `input/${c.device}` : 'channels';
    if (at === under) heads[heads.length - 1].span += 1;
    else heads.push({ name: c.type === 'input' ? c.deviceName : t('channels'), span: 1, merged: false });
    under = at;
  }
  let first = 0;
  for (const head of heads) {
    const c = columns[first];
    head.merged = head.span === 1 && c.type === 'input' && sameName(c.name) === sameName(head.name);
    first += head.span;
  }
  /** @type {GridRow[]} */
  const rows = [];
  /** @type {{ names: Set<string>, ids: Set<string> }[]} What each row's effects are called and their ids. */
  const seen = [];
  columns.forEach((c, col) => {
    for (const e of c.effects) {
      const name = sameName(e.name);
      const free = (/** @type {number} */ r) => rows[r].cells[col] === null;
      let r = seen.findIndex((s, i) => free(i) && s.names.has(name));
      if (r < 0) r = seen.findIndex((s, i) => free(i) && s.ids.has(e.key.effect));
      if (r < 0) {
        r = rows.length;
        rows.push({ id: `row/${r}`, name: e.name, cells: columns.map(() => null) });
        seen.push({ names: new Set(), ids: new Set() });
      }
      rows[r].cells[col] = e;
      seen[r].names.add(name);
      seen[r].ids.add(e.key.effect);
    }
  });
  /** @type {Map<string, number>} */
  const named = new Map();
  for (const row of rows) {
    const n = (named.get(sameName(row.name)) || 0) + 1;
    named.set(sameName(row.name), n);
    if (n > 1) row.name = `${row.name} (${n})`;
  }
  return { heads, columns, rows, choice: isObj(v) && Array.isArray(v.excluded) };
}

/**
 * The effect's own name where it isn't its row's (a row shared by id): shown in
 * its cell so a row never names another effect. Empty otherwise.
 * @param {GridRow} row
 * @param {EffectRow} cell
 */
export function cellName(row, cell) {
  const first = row.cells.find(Boolean);
  return !first || sameName(first.name) === sameName(cell.name) ? '' : cell.name;
}

/**
 * Where an input's or channel's effects stand, for its all on / all off control:
 * `on` when every effect that can run is on in Wave Link, `off` when none is,
 * `mixed` between, `none` when none can run.
 * @param {EffectGroup} g
 * @returns {'on' | 'off' | 'mixed' | 'none'}
 */
export function allState(g) {
  const live = g.effects.filter((e) => e.supported);
  if (!live.length) return 'none';
  const on = live.filter((e) => e.on).length;
  return on === live.length ? 'on' : on ? 'mixed' : 'off';
}

/**
 * What all on (or all off) switches, one request each: the effects that can run
 * and aren't so already, in Wave Link or in what Candela keeps.
 * @param {EffectGroup} g
 * @param {boolean} on
 * @returns {EffectRow[]}
 */
export function allSwitches(g, on) {
  return g.effects.filter((e) => e.supported && (e.on !== on || e.wanted !== on));
}

/**
 * A channel or input as `excluded` lists it, or null.
 * @param {any} o
 * @returns {Record<string, string> | null}
 */
function ownerOf(o) {
  if (!isObj(o)) return null;
  if (str(o.channel)) return { channel: o.channel };
  return str(o.device) && str(o.input) ? { device: o.device, input: o.input } : null;
}

/**
 * @param {Record<string, string>} a
 * @param {Record<string, string>} b
 */
const sameOwner = (a, b) => (a.channel ? a.channel === b.channel : !b.channel && a.device === b.device && a.input === b.input);

/**
 * `excluded` for `PATCH /api/wavelink` once an input's or channel's "Re-arm" is
 * switched: the list `GET` gave (channels and inputs Wave Link doesn't list now
 * included), without it or with it.
 * @param {any} v  `GET /api/wavelink`
 * @param {Record<string, string>} owner  `{channel}` or `{device, input}`
 * @param {boolean} rearm  Re-arms include it.
 * @returns {Record<string, string>[]}
 */
export function excludedAfter(v, owner, rearm) {
  const all = /** @type {Record<string, string>[]} */ ((isObj(v) && Array.isArray(v.excluded) ? v.excluded : []).map(ownerOf).filter(Boolean));
  const rest = all.filter((o, i) => !sameOwner(o, owner) && all.findIndex((x) => sameOwner(x, o)) === i);
  return rearm ? rest : [...rest, owner];
}
