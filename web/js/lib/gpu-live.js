// @ts-check
// A graphics card's live readings in words (no DOM), counted so they compare with
// the card maker's tools: the memory clock at the effective rate GPU Tweak III and
// GPU-Z show, the power limit in percent of the default (GPU Tweak III's power
// target), every fan, and ASUS Power Detector+'s pin currents; the history of
// the main readings the page keeps while it is open, and how far a value is
// from stock. The contract is `GET /api/gpu`.

import { gpuSaid } from './gpu-words.js';
import { isObj } from './util.js';
import { Series } from './series.js';
import { formatNumber, messages } from './i18n.js';
import { fmtLive, fmtSetting, fmtValue, nowOf, sameSetting, SETTING_LABEL, settingsOf, takesNoLimit } from './gpu.js';

const t = messages('performance.live-lib', {
  'pcie.replay': 'replays',
  'pcie.replay_rollover': 'replay rollovers',
  'pcie.recovery': 'link recoveries',
  'pcie.correctable': 'correctable errors',
  'pcie.non_fatal': 'non-fatal errors',
  'pcie.fatal': 'fatal errors',
  'pcie.receiver': 'receiver errors',
  'pcie.lcrc': 'LCRC errors',
  'pcie.lane': 'lane errors',
  'pcie.unsupported_req': 'unsupported requests',
  'pcie.bad_tlp': 'bad TLPs',
  'pcie.bad_dllp': 'bad DLLPs',
  'pcie.nak_received': 'NAKs received',
  'pcie.nak_sent': 'NAKs sent',
  fanN: 'Fan {i}',
  fan: 'Fan',
  gen: 'gen {g}',
  encoder: 'encoder {value}',
  decoder: 'decoder {value}',
  'compare.power': 'GPU Tweak III (Power Target) and MSI Afterburner show the power limit in percent of the default, the percent here.',
  'compare.boost': 'The boost clock with this offset is {mhz} MHz, the number GPU Tweak III shows.',
  'compare.core': 'MSI Afterburner counts the offset as Candela does.',
  'compare.memory': 'At the effective rate, like the memory clock GPU Tweak III shows. MSI Afterburner counts half ({value} there).',
  'mode.boost': 'Boost {mhz} MHz',
  'mode.core': '{value} core',
  'mode.memory': '{value} memory',
  word: 'Word {n}',
  chips: { one: '{n} chip', other: '{n} chips' },
  bits: '{bits}-bit',
  bothSides: 'both sides',
});

/** @param {unknown} v @returns {v is number} */
const num = (v) => typeof v === 'number' && Number.isFinite(v);

/** Whole numbers with thousands separators: "28,002". */
const whole = (/** @type {number} */ v) => formatNumber(Math.round(v));

/**
 * The memory clock at its effective rate, the one GPU Tweak III, GPU-Z and the box
 * state: twice NVML's number (an RTX 5090: 14,001 MHz, 28,002 MHz effective).
 * AMD's counts as AMD Software does: null, nothing to convert.
 * @param {any} gpu  A GPU of `GET /api/gpu`.
 * @returns {number | null}
 */
export function effectiveMemMhz(gpu) {
  const v = gpu?.live?.mem_clock_mhz;
  return gpu?.vendor === 'nvidia' && num(v) ? v * 2 : null;
}

/**
 * The power limit in percent of the card's default, as GPU Tweak III and MSI
 * Afterburner show it ("Power Target 100 %"). Null without a default, and for
 * AMD's limits, which count in percent from stock already.
 * @param {unknown} w
 * @param {any} c  The `power_limit` control.
 * @returns {number | null}
 */
export function powerPct(w, c) {
  if (c?.unit !== 'W' || !num(w) || !num(c?.default) || c.default <= 0) return null;
  return Math.round((w / c.default) * 100);
}

/**
 * Every fan the driver reports, numbered in its order: "30 % · 1,100 rpm". An
 * older service reports only the first fan (`fan_percent`, `fan_rpm`).
 * @param {any} live
 * @returns {{ label: string, text: string }[]}
 */
export function fanTexts(live) {
  const fans = Array.isArray(live?.fans) && live.fans.length ? live.fans : [{ percent: live?.fan_percent, rpm: live?.fan_rpm }];
  return fans.map((/** @type {any} */ f, /** @type {number} */ i) => {
    const parts = [];
    if (num(f?.percent)) parts.push(fmtLive(f.percent, '%'));
    if (num(f?.rpm)) parts.push(fmtLive(f.rpm, 'rpm'));
    return { label: fans.length > 1 ? t('fanN', { i: i + 1 }) : t('fan'), text: parts.join(' · ') || '–' };
  });
}

/**
 * The boost clock with a core clock offset (NVIDIA on Windows, through NVAPI): GPU
 * Tweak III shows this number as "GPU Boost Clock". The card states it with the
 * offset it has now.
 * @param {any} gpu
 * @param {unknown} offset  The core offset to show it for.
 * @returns {number | null}
 */
export function boostWith(gpu, offset) {
  const boost = gpu?.live?.boost_clock_mhz;
  const now = gpu?.core_offset?.current;
  if (!num(boost) || !num(now) || !num(offset)) return null;
  return boost - now + offset;
}

/** PCI Express generations as the box names them. */
/** @type {Record<number, string>} */
const PCIE = { 1: '1.1', 2: '2.0', 3: '3.0', 4: '4.0', 5: '5.0', 6: '6.0' };

/**
 * The PCI Express link: what it runs at now ("1.1 x16") and the most card and
 * board allow ("5.0 x16"). The card lowers the speed while idle.
 * @param {unknown} p  `live.pcie`.
 * @returns {{ now: string, max: string | null } | null}
 */
export function pcieText(p) {
  if (!isObj(p) || !num(p.generation) || !num(p.width)) return null;
  const v = (/** @type {number} */ g) => PCIE[g] || t('gen', { g });
  const max = num(p.max_generation) && num(p.max_width) ? `${v(p.max_generation)} x${p.max_width}` : null;
  return { now: `${v(p.generation)} x${p.width}`, max };
}

/**
 * Video memory in use: "2,150 / 32,607 MB" (MB of 1,048,576 bytes, as the card
 * makers' tools count).
 * @param {any} live
 * @returns {string | null}
 */
export function vramText(live) {
  const used = live?.vram_used_mb;
  const total = live?.vram_total_mb;
  if (!num(used)) return num(total) ? `${whole(total)} MB` : null;
  return num(total) ? `${whole(used)} / ${whole(total)} MB` : `${whole(used)} MB`;
}

/**
 * The video engines: "encoder 0 % · decoder 3 %".
 * @param {any} live
 * @returns {string | null}
 */
export function videoText(live) {
  const parts = [];
  if (num(live?.encoder_pct)) parts.push(t('encoder', { value: fmtLive(live.encoder_pct, '%') }));
  if (num(live?.decoder_pct)) parts.push(t('decoder', { value: fmtLive(live.decoder_pct, '%') }));
  return parts.length ? parts.join(' · ') : null;
}

/**
 * How a setting counts next to MSI Afterburner and GPU Tweak III, for an NVIDIA
 * card, with `to` the value on the slider: the power limit in percent of the
 * default; the core offset as both count it, with the boost clock it gives; the
 * memory offset at the effective rate, which Afterburner counts half of. Null
 * where the tools count alike (AMD).
 * @param {string} key
 * @param {any} gpu
 * @param {unknown} to
 * @returns {string | null}
 */
export function compareHint(key, gpu, to) {
  if (gpu?.vendor !== 'nvidia' || !num(to)) return null;
  const c = gpu?.[key];
  if (key === 'power_limit' && powerPct(to, c) !== null) {
    return t('compare.power');
  }
  if (key === 'core_offset') {
    const boost = boostWith(gpu, to);
    return [boost === null ? '' : t('compare.boost', { mhz: whole(boost) }), t('compare.core')].filter(Boolean).join(' ');
  }
  if (key === 'mem_offset') {
    return t('compare.memory', { value: fmtSetting(to / 2, 'MHz') });
  }
  return null;
}

/**
 * A card maker's mode (`card_modes` in `GET /api/gpu`) as a draft of the page:
 * its values by setting key, for the settings this card lists; "no limit" as
 * `null` where the setting takes one (`takesNoLimit`).
 * @param {any} gpu
 * @param {any} mode
 * @param {string[]} keys  The card's settings (`settingsOf`).
 * @returns {Record<string, number | null>}
 */
export function modeDraft(gpu, mode, keys) {
  /** @type {Record<string, number | null>} */
  const draft = {};
  const values = isObj(mode?.values) ? mode.values : {};
  for (const key of keys) {
    const field = gpu?.[key]?.field;
    if (typeof field !== 'string') continue;
    if (num(values[field])) draft[key] = values[field];
    else if (values[field] === null && takesNoLimit(key, gpu[key])) draft[key] = null;
  }
  return draft;
}

/**
 * Whether the card has a mode's values now.
 * @param {any} gpu
 * @param {any} mode
 * @param {string[]} keys
 */
export function modeIsOn(gpu, mode, keys) {
  const draft = modeDraft(gpu, mode, keys);
  const set = Object.entries(draft);
  return set.length > 0 && set.every(([key, v]) => sameSetting(v, nowOf(gpu?.[key]), gpu?.[key]?.step));
}

/**
 * What a mode sets, in this card's numbers: "Boost 2,610 MHz · 575 W (100 %)".
 * @param {any} gpu
 * @param {any} mode
 * @param {string[]} keys
 */
export function modeText(gpu, mode, keys) {
  const d = modeDraft(gpu, mode, keys);
  const parts = [];
  if (num(d.core_offset)) {
    const boost = boostWith(gpu, d.core_offset);
    parts.push(boost !== null ? t('mode.boost', { mhz: whole(boost) }) : t('mode.core', { value: fmtSetting(d.core_offset, 'MHz') }));
  }
  if (num(d.mem_offset) && d.mem_offset !== 0) parts.push(t('mode.memory', { value: fmtSetting(d.mem_offset, 'MHz') }));
  if (num(d.power_limit)) {
    const pct = powerPct(d.power_limit, gpu?.power_limit);
    parts.push(`${fmtSetting(d.power_limit, gpu?.power_limit?.unit || 'W')}${pct !== null ? ` (${pct} %)` : ''}`);
  }
  return parts.join(' · ');
}

/** The pin chart's scale in amperes: room for ASUS's warning (9.2 A) and alert (12.5 A) lines. */
export const PIN_SCALE_A = 13;

/** ASUS's levels per pin, as GPU Tweak III has them, for a service that doesn't send them. */
const LEVELS = { low_a: 0.01, warn_a: 9.2, alert_a: 12.5, critical_a: 17 };

/** @typedef {'normal' | 'warning' | 'alert' | 'critical'} PinLevel */
/** @type {PinLevel[]} */
const PIN_LEVELS = ['normal', 'warning', 'alert', 'critical'];

/**
 * @typedef {object} PinView
 * @property {number} pin     1 to 6, as ASUS numbers them.
 * @property {number} amps
 * @property {number | null} maxAmps  The most since Candela started reading it.
 * @property {number | null} volts
 * @property {number | null} watts
 * @property {PinLevel} level  ASUS's level (see `pinLevel`).
 * @property {number} fill    The bar's height, 0 to 1 of {@link PIN_SCALE_A}.
 * @property {number | null} peak  Where the most since start sits, 0 to 1.
 */

/**
 * ASUS's level for a pin's current, as GPU Tweak III colours it: a warning from
 * 9.2 A and for a pin that carries nothing (a bad contact), an alert from 12.5 A,
 * critical from 17 A (where GPU Tweak III shuts the PC down; Candela doesn't).
 * @param {number} amps
 * @param {{ low_a: number, warn_a: number, alert_a: number, critical_a: number }} [levels]
 * @returns {PinLevel}
 */
export function pinLevel(amps, levels = LEVELS) {
  if (amps >= levels.critical_a) return 'critical';
  if (amps >= levels.alert_a) return 'alert';
  return amps >= levels.warn_a || amps < levels.low_a ? 'warning' : 'normal';
}

/**
 * ASUS Power Detector+ (`power_detector` of a GPU) for the page: each pin with its
 * level, the totals, the lines to draw and the thermal map. Null without readings
 * (`state` other than `ok`).
 * @param {any} pd
 */
export function pinView(pd) {
  if (!isObj(pd) || pd.state !== 'ok' || !Array.isArray(pd.pins)) return null;
  const given = isObj(pd.levels) ? pd.levels : {};
  /** @type {typeof LEVELS} */
  const levels = { ...LEVELS };
  for (const k of /** @type {(keyof typeof LEVELS)[]} */ (Object.keys(LEVELS))) if (num(given[k])) levels[k] = given[k];
  const part = (/** @type {number} */ a) => Math.max(0, Math.min(1, a / PIN_SCALE_A));
  /** @type {PinView[]} */
  const pins = pd.pins.filter((/** @type {any} */ p) => isObj(p) && num(p.amps)).map((/** @type {any} */ p) => ({
    pin: num(p.pin) ? p.pin : 0,
    amps: p.amps,
    maxAmps: num(p.max_amps) ? p.max_amps : null,
    volts: num(p.volts) ? p.volts : null,
    watts: num(p.watts) ? p.watts : null,
    level: PIN_LEVELS.includes(p.level) ? p.level : pinLevel(p.amps, levels),
    fill: part(p.amps),
    peak: num(p.max_amps) ? part(p.max_amps) : null,
  }));
  if (!pins.length) return null;
  const highest = pins.reduce((a, b) => (b.amps > a.amps ? b : a));
  const sessionMax = pins.reduce((m, p) => Math.max(m, p.maxAmps ?? p.amps), 0);
  const worst = pins.reduce((w, p) => (PIN_LEVELS.indexOf(p.level) > PIN_LEVELS.indexOf(w) ? p.level : w), /** @type {PinLevel} */ ('normal'));
  const map = isObj(pd.thermal_map) ? pd.thermal_map : null;
  const t = (/** @type {unknown} */ v) => (num(v) ? v : null);
  return {
    board: boardOf(pd.board),
    pins,
    levels,
    ratingA: num(pd.rating_a) ? pd.rating_a : 9.5,
    /** ASUS's warning and alert lines, 0 to 1 of the scale. */
    marks: [
      { amps: levels.warn_a, at: part(levels.warn_a), level: /** @type {PinLevel} */ ('warning') },
      { amps: levels.alert_a, at: part(levels.alert_a), level: /** @type {PinLevel} */ ('alert') },
    ].filter((m) => m.amps < PIN_SCALE_A),
    /** GPU Tweak III's total power where the chip has it, else the pins together. */
    watts: num(pd.total_w) ? pd.total_w : num(pd.watts) ? pd.watts : null,
    pinWatts: num(pd.watts) ? pd.watts : null,
    amps: num(pd.amps) ? pd.amps : null,
    inputV: num(pd.input_v) ? pd.input_v : null,
    imbalancePct: num(pd.imbalance_pct) ? pd.imbalance_pct : null,
    highest,
    sessionMax,
    level: worst,
    /** The pins that carry nothing: a bad contact. */
    dead: pins.filter((p) => p.amps < levels.low_a).map((p) => p.pin),
    map: map ? { top: t(map.top), left: t(map.left), right: t(map.right), bottom: t(map.bottom), centre: t(map.centre), fanRpm: t(map.fan_rpm) } : null,
  };
}

/**
 * @typedef {object} PlugView  The current on each pin of the card's power plug.
 * @property {string} from     What measures it: "Power Detector+", "WireView Pro II".
 * @property {number[]} amps   Pin by pin.
 * @property {number | null} volts
 * @property {number} warnA    From here a pin wants a look (ASUS's line, or a pin's rating).
 * @property {number | null} alertA
 */

/** What a pin of a 12V-2x6 plug is rated for, A. */
const PIN_RATED_A = 9.5;
/** Where a pin is too hot for sure, A: ASUS's alert. */
const PIN_ALERT_A = 12.5;

/**
 * The pins of card `g`'s power plug: from ASUS's Power Detector+ on the card,
 * else from a WireView on its cable (`readings` of `GET /api/sensors`, those of
 * the card's own part). Null when neither measures them.
 * @param {any} g  A GPU of `GET /api/gpu`. @param {import('../state.js').Reading[]} [readings]
 * @returns {PlugView | null}
 */
export function plugOf(g, readings = []) {
  const pd = pinView(g?.power_detector);
  if (pd) {
    // The volts that make the pins together the power the map shows at the plug.
    const sum = pd.pins.reduce((n, p) => n + p.amps, 0);
    const volts = pd.watts !== null && sum > 0 ? pd.watts / sum : pd.inputV;
    return { from: 'Power Detector+', amps: pd.pins.map((p) => p.amps), volts, warnA: pd.levels.warn_a, alertA: pd.levels.alert_a };
  }
  const mine = readings.filter((r) => r.part?.source === 'WireView' && !!g?.part && r.part.key === g.part);
  const pins = mine.map((r) => ({ n: Number(/\/pin(\d)_current$/.exec(r.id)?.[1] ?? 0), r })).filter((x) => x.n > 0 && num(x.r.value)).sort((a, b) => a.n - b.n);
  if (pins.length < 2) return null;
  const volts = mine.find((r) => /\/voltage$/.test(r.id))?.value;
  return { from: pins[0].r.hardware || 'WireView', amps: pins.map((x) => /** @type {number} */ (x.r.value)), volts: num(volts) ? volts : null, warnA: PIN_RATED_A, alertA: PIN_ALERT_A };
}

/** @typedef {'top' | 'left' | 'right' | 'bottom'} BoardSide */
/** @type {BoardSide[]} */
const SIDES = ['top', 'left', 'right', 'bottom'];
/** What a word measures as far as the evidence says; an older service's "core" and "memory" count as "board". */
const PARTS = ['vrm', 'board'];

/**
 * @typedef {object} BoardSensor  One of Power Detector+'s board temperatures.
 * @property {number} word   Its word of the chip's register, 0 to 7.
 * @property {string} id     "w0".
 * @property {string} name   "Left VRM": its side of GPU Tweak III's map.
 * @property {'vrm' | 'board'} part  What it measures, as far as the evidence says.
 * @property {BoardSide | null} side  The side of GPU Tweak III's thermal map it counts to; null: not on it.
 * @property {number} c
 * @property {string | null} raw  The chip's word, "0x0195" (0.1 °C).
 */

/**
 * @typedef {object} BoardSpot  A small sensor chip on the board.
 * @property {string} name   Its designator, "SU317".
 * @property {number} x      Where it is: 0 at the display bracket, 1 at the far end.
 * @property {number} y      0 at the top edge, 1 at the PCI Express edge.
 * @property {string} place  "top of the left VRM column, by the bracket".
 * @property {[number, number]} words  The two words that may be this sensor (assumed, by GPU Tweak III's sides).
 * @property {number | null} [word]  The one word the service shows here (`shownWords`, lib/board-sensors.js).
 */

/**
 * @typedef {object} BoardLayout  Where Candela knows a card's board sensors.
 * @property {string} id    The drawing: "astral-5090".
 * @property {string} name  "ROG Astral RTX 5090 (board CG14530BS)".
 * @property {BoardSpot[]} spots
 */

/**
 * @typedef {object} BoardTemps  Power Detector+'s board temperatures.
 * @property {boolean} confirmed  Whether it's known which sensor each word is.
 * @property {BoardSensor[]} sensors
 * @property {string | null} model    The card model, "1043:89E3".
 * @property {BoardLayout | null} layout  The board's sensor chips, where Candela knows them.
 * @property {Record<string, string>} placed  Where the owner found each word: "w0" → "SU317".
 */

/**
 * The board's sensor chips (`layout` of `power_detector.board`), or null.
 * @param {unknown} l
 * @returns {BoardLayout | null}
 */
function layoutOf(l) {
  if (!isObj(l) || typeof l.id !== 'string' || !Array.isArray(l.spots)) return null;
  const spots = l.spots.filter((/** @type {any} */ s) => isObj(s) && typeof s.name === 'string' && num(s.x) && num(s.y)).map((/** @type {any} */ s) => ({
    name: s.name,
    x: Math.min(1, Math.max(0, s.x)),
    y: Math.min(1, Math.max(0, s.y)),
    place: typeof s.place === 'string' ? gpuSaid(s.place) : '',
    words: /** @type {[number, number]} */ (Array.isArray(s.words) ? s.words.filter(num).slice(0, 2) : []),
    word: num(s.word) ? s.word : null,
  }));
  return spots.length ? { id: l.id, name: typeof l.name === 'string' ? l.name : '', spots } : null;
}

/**
 * The board temperatures by name (`board` of `power_detector`), or null.
 * `confirmed` is false while it isn't known which sensor on the board each
 * word is; `placed` is where the owner found them on their card.
 * @param {unknown} b
 * @returns {BoardTemps | null}
 */
export function boardOf(b) {
  if (!isObj(b) || !Array.isArray(b.words)) return null;
  const layout = layoutOf(b.layout);
  const names = new Set(layout?.spots.map((s) => s.name) ?? []);
  /** @type {Record<string, string>} */
  const placed = {};
  if (isObj(b.placed)) for (const [w, s] of Object.entries(b.placed)) if (/^w[0-7]$/.test(w) && typeof s === 'string' && names.has(s)) placed[w] = s;
  /** @type {BoardSensor[]} */
  const sensors = b.words.filter((/** @type {any} */ w) => isObj(w) && num(w.word) && num(w.c)).map((/** @type {any} */ w) => ({
    word: w.word,
    id: typeof w.id === 'string' ? w.id : `w${w.word}`,
    name: typeof w.name === 'string' && w.name ? gpuSaid(w.name) : t('word', { n: w.word }),
    part: PARTS.includes(w.part) ? w.part : 'board',
    side: SIDES.includes(w.side) ? w.side : null,
    c: w.c,
    raw: typeof w.raw === 'string' ? w.raw : null,
  }));
  return sensors.length ? { confirmed: b.confirmed === true, sensors, model: typeof b.model === 'string' ? b.model : null, layout, placed } : null;
}

/** The PCI Express counters' names (`pcie_errors` of a GPU's live values). */
export const PCIE_NAMES = {
  get replay() { return t('pcie.replay'); },
  get replay_rollover() { return t('pcie.replay_rollover'); },
  get recovery() { return t('pcie.recovery'); },
  get correctable() { return t('pcie.correctable'); },
  get non_fatal() { return t('pcie.non_fatal'); },
  get fatal() { return t('pcie.fatal'); },
  get receiver() { return t('pcie.receiver'); },
  get lcrc() { return t('pcie.lcrc'); },
  get lane() { return t('pcie.lane'); },
  get unsupported_req() { return t('pcie.unsupported_req'); },
  get bad_tlp() { return t('pcie.bad_tlp'); },
  get bad_dllp() { return t('pcie.bad_dllp'); },
  get nak_received() { return t('pcie.nak_received'); },
  get nak_sent() { return t('pcie.nak_sent'); },
};

/** Counters that aren't errors: the link retrains whenever it changes speed to save power. */
const NOT_ERRORS = ['recovery'];
/** Errors the link didn't correct by itself. */
const SERIOUS = ['fatal', 'non_fatal'];

/**
 * @typedef {object} PcieHealth
 * @property {'clean' | 'steady' | 'rising'} state  No errors; errors that stay where they were; errors that rise.
 * @property {'warn' | 'bad' | null} tone
 * @property {{ id: string, name: string, count: number, rose: number, error: boolean }[]} counters
 * @property {number} errors   Errors counted since the driver loaded.
 * @property {number} rose     New errors since `since`.
 * @property {number | null} recoveries  How often the link retrained.
 */

/**
 * The PCI Express link's health from its counters, against the counts first seen
 * (`since`, by id; a counter that went down means the driver restarted, and
 * counts from 0). Null without counters (AMD, older drivers).
 * @param {unknown} counts  `live.pcie_errors`: [{ id, count }].
 * @param {Record<string, number>} [since]
 * @returns {PcieHealth | null}
 */
export function pcieHealth(counts, since = {}) {
  if (!Array.isArray(counts)) return null;
  const counters = counts.filter((c) => isObj(c) && typeof c.id === 'string' && num(c.count)).map((c) => {
    const first = num(since[c.id]) && since[c.id] <= c.count ? since[c.id] : c.count;
    return {
      id: c.id,
      name: /** @type {Record<string, string>} */ (PCIE_NAMES)[c.id] || c.id,
      count: c.count,
      rose: c.count - first,
      error: !NOT_ERRORS.includes(c.id),
    };
  });
  if (!counters.length) return null;
  const errs = counters.filter((c) => c.error);
  const errors = errs.reduce((n, c) => n + c.count, 0);
  const rose = errs.reduce((n, c) => n + c.rose, 0);
  const rec = counters.find((c) => c.id === 'recovery');
  const state = rose > 0 ? 'rising' : errors > 0 ? 'steady' : 'clean';
  return {
    state,
    tone: state !== 'rising' ? null : errs.some((c) => c.rose > 0 && SERIOUS.includes(c.id)) ? 'bad' : 'warn',
    counters,
    errors,
    rose,
    recoveries: rec ? rec.count : null,
  };
}

/**
 * A current: "8.1 A".
 * @param {unknown} a
 */
export const fmtAmps = (a) => (num(a) ? `${formatNumber(a, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} A` : '–');

/**
 * A pin's voltage: "12.05 V".
 * @param {unknown} v
 */
export const fmtVolts = (v) => (num(v) ? `${formatNumber(v, { minimumFractionDigits: 2, maximumFractionDigits: 2 })} V` : '–');

/**
 * @typedef {object} MemLayout  The memory chips (`memory` of a GPU, crates/candela-gpu memory.rs).
 * @property {{ top: number, left: number, right: number, bottom: number }} front
 *   The chips at each side of the GPU on the front, the PCI Express edge at the
 *   bottom; the back of a clamshell board has the same, mirrored.
 * @property {number} perSide  Chips on the front (the bus width over 32).
 * @property {boolean | null} clamshell  A second chip behind each, on the back.
 * @property {number | null} chips     Chips in all.
 * @property {number | null} chipGb    Each chip's size.
 * @property {string | null} type      "GDDR6X".
 * @property {number | null} bus       The bus width in bits.
 * @property {string | null} chip      The GPU chip, "GA102".
 * @property {boolean} reference       The placement is the chip's reference board's, not an even spread.
 */

/**
 * The memory chips as the service counts them, or null when it can't (no bus
 * width, no table entry, HBM).
 * @param {unknown} mem  `memory` of a GPU of `GET /api/gpu`.
 * @returns {MemLayout | null}
 */
export function memLayoutOf(mem) {
  if (!isObj(mem) || !isObj(mem.front) || !num(mem.per_side) || mem.per_side < 1) return null;
  const f = /** @type {Record<string, unknown>} */ (mem.front);
  const side = (/** @type {string} */ k) => (num(f[k]) && f[k] >= 0 ? Math.min(Math.round(f[k]), 12) : 0);
  const front = { top: side('top'), left: side('left'), right: side('right'), bottom: side('bottom') };
  if (front.top + front.left + front.right + front.bottom < 1) return null;
  return {
    front,
    perSide: mem.per_side,
    clamshell: typeof mem.clamshell === 'boolean' ? mem.clamshell : null,
    chips: num(mem.chips) ? mem.chips : null,
    chipGb: num(mem.chip_gb) ? mem.chip_gb : null,
    type: typeof mem.type === 'string' && mem.type ? mem.type : null,
    bus: num(mem.bus_width_bits) ? mem.bus_width_bits : null,
    chip: typeof mem.chip === 'string' && mem.chip ? mem.chip : null,
    reference: mem.front_from === 'table',
  };
}

/**
 * The memory in a few words: "24 × 1 GB GDDR6X · 384-bit · both sides".
 * @param {MemLayout | null} l
 * @returns {string}
 */
export function memText(l) {
  if (!l) return '';
  const gb = (/** @type {number} */ v) => `${formatNumber(v, { maximumFractionDigits: 1 })} GB`;
  const parts = [];
  const chips = l.chips ?? l.perSide;
  parts.push(l.chipGb !== null && l.chips !== null ? `${chips} × ${gb(l.chipGb)}${l.type ? ` ${l.type}` : ''}` : [t('chips', { n: chips }), l.type].filter(Boolean).join(' '));
  if (l.bus !== null) parts.push(t('bits', { bits: l.bus }));
  if (l.clamshell) parts.push(t('bothSides'));
  return parts.join(' · ');
}

/**
 * @typedef {object} VramSensors  The memory's single sensors (`live.vram_sensors`). Which chip each sits in isn't known.
 * @property {{ id: number, c: number }[]} each  By the slot number the card gives them.
 * @property {number} lo  The coolest, °C.
 * @property {number} hi  The hottest.
 */

/**
 * The memory's single temperature sensors, or null without any.
 * @param {any} live  `live` of a GPU of `GET /api/gpu`.
 * @returns {VramSensors | null}
 */
export function vramSensorsOf(live) {
  const each = (Array.isArray(live?.vram_sensors) ? live.vram_sensors : []).filter((/** @type {any} */ x) => isObj(x) && num(x.id) && num(x.c)).map((/** @type {any} */ x) => ({ id: x.id, c: x.c }));
  if (!each.length) return null;
  const cs = each.map((/** @type {{ c: number }} */ x) => x.c);
  return { each, lo: Math.min(...cs), hi: Math.max(...cs) };
}

/**
 * @typedef {object} GpuMap  What `<cd-gpu-map>` draws (kit/gpu-map.js), each
 * temperature in °C, null where the card doesn't report it.
 * @property {number | null} core     The GPU's temperature (AMD: the die's edge).
 * @property {number | null} hotspot  The hottest point of the die.
 * @property {number | null} memory   The memory: one value for every chip, its hottest sensor's.
 * @property {VramSensors | null} [vram]  The memory's single sensors, where the card reports them.
 * @property {number | null} cache    The hottest memory cache die (AMD Navi 31 and 32).
 * @property {{ core: number | null, soc: number | null, memory: number | null } | null} vrm  The voltage regulators.
 * @property {{ top: number | null, left: number | null, right: number | null, bottom: number | null } | null} board
 *   Spots on the board (ASUS Power Detector+'s thermal map).
 * @property {{ watts: number | null, level: PinLevel } | null} connector  The 12V-2x6 connector (Power Detector+).
 * @property {number | null} fanRpm   The fastest fan.
 * @property {MemLayout | null} [layout]  The memory chips, where the service counts them.
 * @property {BoardSensor[] | null} [sensors]  Every board temperature by name (Power Detector+).
 * @property {boolean} [namesConfirmed]  Whether it's known which sensor on the board each word is.
 * @property {BoardLayout | null} [boardLayout]  The board's sensor chips, where Candela knows them (the ROG Astral RTX 5090).
 * @property {Record<string, string>} [placed]  Where the owner found each word on their card: "w0" → "SU317".
 * @property {string | null} [model]  The card model, "1043:89E3".
 */

/**
 * The temperatures of parts beside the GPU that a card reports by itself: a
 * Radeon's voltage regulators and cache dies, and the four sides of an ASUS
 * card's board from a service that doesn't give each sensor. In a list's order.
 * @param {any} gpu  A GPU of `GET /api/gpu`.
 * @returns {{ key: 'core' | 'soc' | 'memory' | 'cache' | 'top' | 'left' | 'right' | 'bottom', c: number }[]}
 */
export function partTemps(gpu) {
  const l = isObj(gpu?.live) ? gpu.live : {};
  const pd = pinView(gpu?.power_detector);
  const b = pd?.board?.sensors?.length ? null : pd?.map;
  /** @type {[any, unknown][]} */
  const all = [['core', l.vr_core_c], ['soc', l.vr_soc_c], ['memory', l.vr_mem_c], ['cache', l.mcd_hotspot_c],
    ['top', b?.top], ['left', b?.left], ['right', b?.right], ['bottom', b?.bottom]];
  return all.flatMap(([key, c]) => (num(c) ? [{ key, c }] : []));
}

/**
 * A card's thermal map: what it reports of the die, memory, voltage regulators,
 * board and connector, with its memory chips where the service counts them.
 * Null when it reports no more than its own temperature and its chips aren't
 * known, which the readings show already. Nothing is made up: a part the card
 * doesn't report is null, and the memory is one value, never one per chip.
 * @param {any} gpu  A GPU of `GET /api/gpu`.
 * @returns {GpuMap | null}
 */
export function gpuMapOf(gpu) {
  const l = isObj(gpu?.live) ? gpu.live : {};
  const t = (/** @type {unknown} */ v) => (num(v) ? v : null);
  const pd = pinView(gpu?.power_detector);
  const b = pd?.map;
  const board = b && [b.top, b.left, b.right, b.bottom].some((v) => v !== null)
    ? { top: b.top, left: b.left, right: b.right, bottom: b.bottom } : null;
  const vrm = { core: t(l.vr_core_c), soc: t(l.vr_soc_c), memory: t(l.vr_mem_c) };
  const hasVrm = vrm.core !== null || vrm.soc !== null || vrm.memory !== null;
  const rpms = (Array.isArray(l.fans) ? l.fans : []).map((/** @type {any} */ f) => f?.rpm).filter(num);
  const fanRpm = b?.fanRpm ?? (rpms.length ? Math.max(...rpms) : t(l.fan_rpm));
  const layout = memLayoutOf(gpu?.memory);
  const vram = vramSensorsOf(l);
  /** @type {GpuMap} */
  const map = {
    core: t(l.temp_c),
    hotspot: t(l.hotspot_c),
    memory: t(l.vram_temp_c) ?? vram?.hi ?? null,
    vram,
    cache: t(l.mcd_hotspot_c),
    vrm: hasVrm ? vrm : null,
    board,
    connector: pd && pd.watts !== null ? { watts: pd.watts, level: pd.level } : null,
    fanRpm: fanRpm !== null && fanRpm > 0 ? fanRpm : null,
    layout,
    sensors: pd?.board?.sensors ?? null,
    namesConfirmed: pd?.board?.confirmed ?? false,
    boardLayout: pd?.board?.layout ?? null,
    placed: pd?.board?.placed ?? {},
    model: pd?.board?.model ?? null,
  };
  const more = map.hotspot !== null || map.memory !== null || map.cache !== null || hasVrm || board !== null || layout !== null || map.sensors !== null;
  return more ? map : null;
}

/* ─── History of the main readings ─── */

/** How much of each reading's history the page shows at most: five minutes. */
export const HISTORY_MS = 5 * 60 * 1000;
/** How little it shows at least: the line fills its place from the first few readings on. */
const HISTORY_LEAST_MS = 10_000;

/** @typedef {'temp' | 'hotspot' | 'vram' | 'power' | 'clock'} TrendKey */
/** @typedef {{ key: TrendKey, field: string, unit: string, kind: string, digits: number, least: number }} TrendOf */

/**
 * The readings the page keeps a history of: their key, field of `live`, unit,
 * the sparkline's kind, digits, and the least range of their line (so the
 * wobble of a steady reading stays small; for power a quarter of its limit).
 * The three main ones (the strip of a narrow window shows them), and the two
 * other temperatures of the GPU.
 * @type {readonly TrendOf[]}
 */
export const TRENDS = Object.freeze(/** @type {TrendOf[]} */ ([
  { key: 'temp', field: 'temp_c', unit: '°C', kind: 'temperature', digits: 0, least: 15 },
  { key: 'power', field: 'power_w', unit: 'W', kind: 'power', digits: 1, least: 40 },
  { key: 'clock', field: 'core_clock_mhz', unit: 'MHz', kind: 'clock', digits: 0, least: 400 },
]));
/** The GPU's own temperatures: the core's, the hot spot's and the memory's. @type {readonly TrendOf[]} */
export const HEATS = Object.freeze([
  TRENDS[0],
  /** @type {TrendOf} */ ({ key: 'hotspot', field: 'hotspot_c', unit: '°C', kind: 'temperature', digits: 0, least: 15 }),
  /** @type {TrendOf} */ ({ key: 'vram', field: 'vram_temp_c', unit: '°C', kind: 'temperature', digits: 0, least: 15 }),
]);
const KEPT = [...new Set([...TRENDS, ...HEATS])];

/**
 * A card's temperatures, power and core clock over the last minutes, one value
 * per reading of the page (every 1.5 s: 240 values are six minutes), and the
 * highest of every temperature since the page opened, the board's sensors
 * (`w0` to `w7`) included.
 */
export class CardHistory {
  /** @param {number} [size] */
  constructor(size = 240) {
    /** @type {Record<string, Series>} */
    this.series = Object.fromEntries(KEPT.map((tr) => [tr.key, new Series(size)]));
    /** The highest seen, °C, by `TrendKey`, a board sensor's `w0` or a part's `part.core`. @type {Record<string, number>} */
    this.highest = {};
  }

  /** @param {string} key @param {unknown} c */
  #high(key, c) {
    if (num(c) && !(this.highest[key] >= c)) this.highest[key] = c;
  }

  /**
   * Takes the card's readings at time `t`; a reading it lacks is a gap.
   * @param {any} live  `live` of a GPU of `GET /api/gpu`. @param {number} t
   * @param {readonly BoardSensor[]} [board]  Its board's sensors. @param {readonly { key: string, c: number }[]} [parts]  Its other parts (`partTemps`).
   */
  push(live, t, board = [], parts = []) {
    for (const tr of KEPT) this.series[tr.key].push(num(live?.[tr.field]) ? live[tr.field] : NaN, t);
    for (const tr of HEATS) this.#high(tr.key, live?.[tr.field]);
    for (const x of board) this.#high(`w${x.word}`, x.c);
    for (const x of parts) this.#high(`part.${x.key}`, x.c);
  }

  /**
   * How much of the history to show at `now`: all it holds, at least ten
   * seconds and at most HISTORY_MS.
   * @param {number} now
   */
  span(now) {
    const s = this.series.temp;
    const held = s.count ? now - s.time(0) : 0;
    return Math.min(HISTORY_MS, Math.max(HISTORY_LEAST_MS, held));
  }
}

/**
 * The scale of a reading's line: its range over the span shown, widened to the
 * reading's least range around its middle (and a tenth more, so the line
 * doesn't touch the edges), never below 0. [NaN, NaN] without values (the line
 * then fits what it has).
 * @param {TrendKey} key
 * @param {{ min: number, max: number, n: number } | null} stats
 * @param {number | null} [limitW]  The power limit, for power's least range.
 * @returns {[number, number]}
 */
export function trendScale(key, stats, limitW = null) {
  if (!stats || !stats.n || !num(stats.min) || !num(stats.max)) return [NaN, NaN];
  const tr = KEPT.find((x) => x.key === key);
  const least = key === 'power' && num(limitW) ? Math.max(tr?.least ?? 0, limitW * 0.25) : tr?.least ?? 0;
  const half = (Math.max(least, stats.max - stats.min) / 2) * 1.1;
  const lo = Math.max(0, (stats.min + stats.max) / 2 - half);
  return [lo, lo + 2 * half];
}

/**
 * A reading's lowest and highest over the span shown, whole numbers: "61–63",
 * one number when they are the same, '' with fewer than two values.
 * @param {{ min: number, max: number, n: number } | null} stats
 */
export function trendRange(stats) {
  if (!stats || stats.n < 2 || !num(stats.min) || !num(stats.max)) return '';
  const [lo, hi] = [Math.round(stats.min), Math.round(stats.max)];
  return lo === hi ? whole(lo) : `${whole(lo)}–${whole(hi)}`;
}

/**
 * The span shown, for its label: whole minutes from a minute on, else seconds
 * in tens. `{ n, unit }`: the page says it in words.
 * @param {number} span  ms
 * @returns {{ n: number, unit: 'min' | 's' }}
 */
export function spanUnits(span) {
  return span >= 60_000 ? { n: Math.floor(span / 60_000), unit: 'min' } : { n: Math.max(10, Math.round(span / 10_000) * 10), unit: 's' };
}

/* ─── Values against stock ─── */

/**
 * How far value `v` of setting `key` is from the card's stock value (its
 * driver default): "−50 W (−14 %)" for the power limit in watts, "+60 MHz" for
 * an offset. Null when it is stock, when the driver states no default, and for
 * the clock limit and switches (a limit or "on" has no difference to speak of).
 * @param {string} key @param {any} c  The control of `GET /api/gpu`. @param {unknown} v
 * @returns {{ text: string, pct: number | null } | null}
 */
export function stockDiff(key, c, v) {
  if (key === 'core_clock_max' || c?.unit === 'toggle' || !num(v) || !num(c?.default)) return null;
  if (sameSetting(v, c.default, c.step)) return null;
  const d = v - c.default;
  const text = fmtSetting(d, c.unit || '', true);
  const pct = key === 'power_limit' && c.unit === 'W' && c.default > 0 ? Math.round((d / c.default) * 100) : null;
  return { text: pct === null || pct === 0 ? text : `${text} (${pct < 0 ? '−' : '+'}${Math.abs(pct)} %)`, pct };
}

/**
 * Whether value `v` of setting `key` is the card's stock value; null when the
 * driver states no default.
 * @param {string} key @param {any} c @param {number | null | undefined} v
 */
export function isStock(key, c, v) {
  if (takesNoLimit(key, c)) {
    if (v === null) return true;
    return num(c?.default) ? sameSetting(v, c.default, c.step) : null;
  }
  if (key === 'core_clock_max' && num(v) && num(c?.max) && v >= c.max) return true;
  return num(c?.default) && num(v) ? sameSetting(v, c.default, c.step) : null;
}

/**
 * The values on card `g` that aren't stock: each with its label, what the card
 * has, its stock value ('' without a default) and how far it is from it.
 * @param {any} g  A GPU of `GET /api/gpu`.
 * @returns {{ key: string, label: string, now: string, stock: string, diff: string }[]}
 */
export function onCardRows(g) {
  return settingsOf(g).filter((k) => g?.[k]?.supported && g[k].changed).map((k) => {
    const c = g[k];
    return {
      key: k,
      label: SETTING_LABEL[k] || k,
      now: fmtValue(nowOf(c), k, c),
      stock: num(c.default) ? fmtValue(c.default, k, c) : '',
      diff: stockDiff(k, c, nowOf(c))?.text ?? '',
    };
  });
}

/**
 * What Apply would change on card `g`, for people: each value from what the
 * card has to what Apply sets, and whether that is a raise (the page asks
 * before a raise).
 * @param {any} g @param {import('./gpu.js').Change[]} changes  `pendingChanges`.
 * @returns {{ key: string, label: string, from: string, to: string, raise: boolean }[]}
 */
export function changeRows(g, changes) {
  return changes.map((ch) => ({
    key: ch.key,
    label: ch.label,
    from: fmtValue(ch.from, ch.key, g?.[ch.key]),
    to: fmtValue(ch.to, ch.key, g?.[ch.key]),
    raise: ch.raise,
  }));
}
