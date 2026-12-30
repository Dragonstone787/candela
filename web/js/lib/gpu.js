// @ts-check
// GPU tuning (no DOM): values in their units, what a change would write and
// raise, and the service's answers in words. The contract is `GET /api/gpu`.

import { gpuSaid } from './gpu-words.js';
import { formatNumber, messages } from './i18n.js';
import { isObj } from './util.js';

const t = messages('performance.values', {
  'label.power_limit': 'Power limit',
  'label.tdc_limit': 'Current limit (TDC)',
  'label.core_offset': 'Core clock offset',
  'label.core_clock_max': 'Core clock limit',
  'label.core_clock_min': 'Minimum core clock',
  'label.mem_offset': 'Memory clock offset',
  'label.voltage': 'Core voltage',
  'label.temp_target': 'Target temperature',
  'label.zero_rpm': 'Zero RPM',
  'label.fan_min': 'Minimum fan speed',
  'label.fan_target': 'Target fan speed',
  'label.acoustic_limit': 'Acoustic limit',
  'help.tdc_limit': 'How much current the core may draw, in percent of the card’s own: 0 % is stock. AMD Software doesn’t offer it yet.',
  'help.core_clock_max': 'The highest clock the core boosts to. A lower limit runs cooler and quieter for a little speed; the slider’s top is no limit, any other position a limit at that clock. On NVIDIA cards the range moves with the core clock offset on the card: the driver states it that way.',
  'help.core_clock_min': 'The lowest clock the core drops to. Raising it costs power while idle and rarely helps.',
  'help.voltage': 'Lower is an undervolt: the same clocks with less heat and noise, as long as the card stays stable. Go down in small steps and test each in a demanding game.',
  'help.temp_target': 'The temperature the card’s boost and fans aim for. Lower runs cooler, with louder fans or lower clocks.',
  'help.zero_rpm': 'The fans stop while the card is cool and start under load.',
  'help.fan_min': 'The slowest the fans turn while they turn.',
  'help.fan_target': 'The fan speed the card aims for under load.',
  'help.acoustic_limit': 'AMD’s minimum acoustic limit, as AMD Software shows it on cards that have it.',
  'group.power': 'Power',
  'group.clocks': 'Clocks',
  'group.voltage': 'Voltage',
  'group.cooling': 'Temperature and fans',
  on: 'On',
  off: 'Off',
  noLimit: 'no limit',
  notTaken: 'the driver didn’t take them',
  stockBack: 'Stock clocks are back; apply again?',
  stockNotBack: 'Stock clocks couldn’t be put back',
  value: 'Value',
  refused: 'the driver refused it',
  failedKept: '{label}: {why}. It still has {value}.',
  failed: '{label}: {why}.',
  tookOther: '{label}: the card took {value} (asked for {asked})',
  hasAlready: '{label}: the card has {value} already',
  limitRemoved: '{label} removed: no limit',
  setTo: '{label} set to {value}',
  amdReset: 'AMD’s own tuning was reset to the factory settings',
  amdResetFailed: 'AMD’s reset failed: {why}',
  noReason: 'no reason given',
  'saved.tdc_limit': '{value} current',
  'saved.core_offset': '{value} core',
  'saved.core_clock_max': '{value} core limit',
  'saved.core_clock_min': '{value} core minimum',
  'saved.mem_offset': '{value} memory',
  'saved.temp_target': '{value} target',
  'saved.fan_min': '{value} minimum fan',
  'saved.fan_target': '{value} target fan',
  'saved.acoustic_limit': '{value} acoustic limit',
  'saved.noLimit': 'no core limit',
  'saved.zeroOn': 'zero RPM on',
  'saved.zeroOff': 'zero RPM off',
});

/**
 * The settings in groups, as the page shows them. Every GPU has the power limit
 * and the two clock offsets (greyed out where the card lacks them); the others
 * are there when the vendor's interface has them: NVIDIA's core clock limit and
 * target temperature, AMD's current limit, voltage, minimum clock and fans.
 */
export const GPU_GROUPS = [
  { key: 'power', get label() { return t('group.power'); }, settings: ['power_limit', 'tdc_limit'] },
  { key: 'clocks', get label() { return t('group.clocks'); }, settings: ['core_offset', 'core_clock_max', 'core_clock_min', 'mem_offset'] },
  { key: 'voltage', get label() { return t('group.voltage'); }, settings: ['voltage'] },
  { key: 'cooling', get label() { return t('group.cooling'); }, settings: ['temp_target', 'zero_rpm', 'fan_min', 'fan_target', 'acoustic_limit'] },
];

/** Every value Candela can change, in the order of the page. */
export const GPU_SETTINGS = GPU_GROUPS.flatMap((g) => g.settings);

/** The settings every GPU lists, supported or not. */
export const BASE_SETTINGS = ['power_limit', 'core_offset', 'mem_offset'];

/**
 * The settings a GPU of `GET /api/gpu` lists.
 * @param {any} gpu
 */
export const settingsOf = (gpu) => GPU_SETTINGS.filter((k) => BASE_SETTINGS.includes(k) || isObj(gpu?.[k]));

/** @type {Record<string, string>} */
export const SETTING_LABEL = {
  get power_limit() { return t('label.power_limit'); },
  get tdc_limit() { return t('label.tdc_limit'); },
  get core_offset() { return t('label.core_offset'); },
  get core_clock_max() { return t('label.core_clock_max'); },
  get core_clock_min() { return t('label.core_clock_min'); },
  get mem_offset() { return t('label.mem_offset'); },
  get voltage() { return t('label.voltage'); },
  get temp_target() { return t('label.temp_target'); },
  get zero_rpm() { return t('label.zero_rpm'); },
  get fan_min() { return t('label.fan_min'); },
  get fan_target() { return t('label.fan_target'); },
  get acoustic_limit() { return t('label.acoustic_limit'); },
};

/** What each setting does, under its slider. */
/** @type {Record<string, string>} */
export const SETTING_HELP = {
  get tdc_limit() { return t('help.tdc_limit'); },
  get core_clock_max() { return t('help.core_clock_max'); },
  get core_clock_min() { return t('help.core_clock_min'); },
  get voltage() { return t('help.voltage'); },
  get temp_target() { return t('help.temp_target'); },
  get zero_rpm() { return t('help.zero_rpm'); },
  get fan_min() { return t('help.fan_min'); },
  get fan_target() { return t('help.fan_target'); },
  get acoustic_limit() { return t('help.acoustic_limit'); },
};

/** Settings that count from the card's own value (0 is stock). */
const OFFSETS = new Set(['core_offset', 'mem_offset']);

/**
 * Whether a value reads with its sign: clock offsets, percent of the card's own
 * (AMD's power and current limits), and voltages that are offsets (RDNA 4).
 * Without a key, MHz and percent are signed (the base settings).
 * @param {string} unit
 * @param {string} [key]
 * @param {any} [c]  The control, for its range.
 */
export const signed = (unit, key, c) => {
  if (unit === '%') return true;
  if (key === undefined) return unit === 'MHz';
  return OFFSETS.has(key) || (key === 'voltage' && typeof c?.min === 'number' && c.min < 0);
};

/**
 * A setting for people: "350 W", "+150 MHz", "−50 MHz", "0 MHz", "+10 %",
 * "2,400 MHz", "On". `sign` says whether it reads with its sign (default: by unit).
 * @param {unknown} v
 * @param {string} unit
 * @param {boolean} [sign]
 */
export function fmtSetting(v, unit, sign) {
  if (typeof v !== 'number' || !Number.isFinite(v)) return '–';
  if (unit === 'toggle') return v >= 0.5 ? t('on') : t('off');
  const n = Number(v.toFixed(unit === 'W' ? 1 : 0)) || 0;
  const digits = formatNumber(Math.abs(n), { maximumFractionDigits: 1 });
  const plus = sign ?? signed(unit);
  const s = n < 0 ? '−' : n > 0 && plus ? '+' : '';
  return `${s}${digits} ${unit}`;
}

/**
 * Whether setting `key` takes "no limit" as a value of its own (NVIDIA's core
 * clock limit, `takes_no_limit` of its control): `null` in drafts, presets and
 * `PUT /api/gpu/{id}`, the slider's top position on the page. Any number is a
 * limit at that clock, also one at the top.
 * @param {string} key
 * @param {any} c  The control of `GET /api/gpu`.
 */
export const takesNoLimit = (key, c) => key === 'core_clock_max' && !!c?.takes_no_limit;

/**
 * What control `c` has now, as drafts hold it: `null` for "no limit".
 * @param {any} c
 * @returns {number | null | undefined}
 */
export const nowOf = (c) => (c?.no_limit ? null : c?.current);

/**
 * A draft value from the slider of setting `key`: its top position is "no
 * limit" (`null`) where the setting takes one, any other position the number.
 * @param {string} key @param {any} c @param {number} v
 * @returns {number | null}
 */
export const fromSlider = (key, c, v) => (takesNoLimit(key, c) && typeof c.max === 'number' && v >= c.max ? null : v);

/**
 * Whether two values of a setting are the same for the card: both "no limit"
 * (`null`), or numbers within half its step.
 * @param {unknown} a @param {unknown} b @param {unknown} [step]
 */
export const sameSetting = (a, b, step) => (a === null || b === null ? a === b
  : typeof a === 'number' && typeof b === 'number' && sameValue(a, b, step));

/**
 * One setting's value for people, as `fmtSetting` with the setting's own sign;
 * "no limit" (`null`) for the clock limit. (An older service has no explicit
 * "no limit": there the card's maximum is it.)
 * @param {unknown} v
 * @param {string} key
 * @param {any} c  The control of `GET /api/gpu`.
 */
export function fmtValue(v, key, c) {
  if (key === 'core_clock_max' && v === null) return t('noLimit');
  if (key === 'core_clock_max' && !c?.takes_no_limit && typeof v === 'number' && typeof c?.max === 'number' && v >= c.max) return t('noLimit');
  return fmtSetting(v, c?.unit || '', signed(c?.unit || '', key, c));
}

/**
 * A card's name in the list: the model, without the maker's brand before it
 * ("NVIDIA GeForce RTX 3090 #1" → "RTX 3090 #1") and, on a demo card, without
 * "Simulated" or "Demo" (its line says "Demo"), so the model and its number
 * fit beside the readings. The whole name stays the row's tooltip and the
 * card's heading.
 * @param {string} name @param {boolean} [demo]
 */
export function shortName(name, demo = false) {
  let s = String(name || '').replace(/\b(?:NVIDIA\s+GeForce|AMD\s+Radeon)\s+(?=\S)/i, '');
  if (demo) s = s.replace(/^\s*(?:Simulated|Demo)\s+(?=\S)/i, '');
  return s.trim() || String(name || '');
}

/**
 * A live reading: "2,407 MHz", "96.5 W", "41 °C", "30 %", "1,100 rpm".
 * @param {unknown} v
 * @param {string} unit
 */
export function fmtLive(v, unit) {
  if (typeof v !== 'number' || !Number.isFinite(v)) return '–';
  const d = unit === 'W' && Math.abs(v) < 100 ? 1 : 0;
  return `${formatNumber(v, { minimumFractionDigits: d, maximumFractionDigits: d })} ${unit}`;
}

/**
 * Two values the card would treat as one: within half its step (whole numbers
 * when it states none).
 * @param {number} a
 * @param {number} b
 * @param {unknown} [step]
 */
export function sameValue(a, b, step) {
  const s = typeof step === 'number' && step > 0 ? step : 1;
  return Math.abs(a - b) < s / 2;
}

/**
 * Why a control can't be changed now, as a kind the page offers a way out of:
 * `admin` (Run with administrator rights), `experimental` (turn on experimental
 * drivers), `unsupported` (the card doesn't offer it), `other` (fixed, or the
 * driver refused it earlier); null when it can be changed.
 * @param {any} c  A control of `GET /api/gpu`.
 * @param {any} gpu
 * @param {any} data  The whole answer (`experimental` there: experimental drivers on).
 * @returns {'admin' | 'experimental' | 'unsupported' | 'other' | null}
 */
export function blockedBy(c, gpu, data) {
  if (!isObj(c) || !c.supported) return 'unsupported';
  if (c.writable) return null;
  if (gpu?.experimental && data?.experimental === false) return 'experimental';
  if (c.needs_admin) return 'admin';
  return 'other';
}

/**
 * @typedef {object} Change
 * @property {string} key    `power_limit`, `core_offset` or `mem_offset`.
 * @property {string} field  The `PUT /api/gpu/{id}` field.
 * @property {string} label
 * @property {string} unit
 * @property {number | null} from   What the card has now (`null`: no limit).
 * @property {number | null} to     (`null`: no limit, see `takesNoLimit`.)
 * @property {boolean} raise  A change with a risk (see `riskOf`).
 * @property {Risk | null} risk
 */

/** @typedef {'power' | 'clocks' | 'voltage' | 'cooling'} Risk */

/**
 * What a change risks, or null when it is safe (lowering a power limit, a clock
 * limit, going back towards stock):
 * - `power`: a power or current limit raised past stock;
 * - `clocks`: a clock offset or the minimum clock raised past stock;
 * - `voltage`: the core voltage moved away from stock (up: heat; down: crashes);
 * - `cooling`: the target temperature raised, fan speeds lowered below stock, or
 *   the acoustic limit raised past it.
 * @param {string} key
 * @param {number} from
 * @param {number} to
 * @param {unknown} dflt  The driver default, if it states one.
 * @returns {Risk | null}
 */
export function riskOf(key, from, to, dflt) {
  const base = typeof dflt === 'number' ? dflt : from;
  const up = to > from && to > base;
  const down = to < from && to < base;
  switch (key) {
    case 'power_limit': case 'tdc_limit': return up ? 'power' : null;
    case 'core_offset': case 'mem_offset': case 'core_clock_min': return up ? 'clocks' : null;
    case 'voltage': return (typeof dflt === 'number' ? !sameValue(to, dflt) : to !== from) && (up || down) ? 'voltage' : null;
    case 'temp_target': return to > from ? 'cooling' : null;
    case 'fan_min': case 'fan_target': return down ? 'cooling' : null;
    case 'acoustic_limit': return up ? 'cooling' : null;
    default: return null;
  }
}

/**
 * The changes a draft makes: writable values set to something the card doesn't
 * have now. A raise goes up and ends above the default (more power or higher
 * clocks than stock); lowering, or going back towards stock, isn't one. "No
 * limit" (`null`) is a value where the setting takes one (`takesNoLimit`).
 * @param {any} gpu  A GPU of `GET /api/gpu`.
 * @param {Record<string, number | null>} draft  Wanted values by setting key.
 * @returns {Change[]}
 */
export function pendingChanges(gpu, draft) {
  /** @type {Change[]} */
  const out = [];
  for (const key of GPU_SETTINGS) {
    const c = gpu?.[key];
    const to = draft?.[key];
    if (!isObj(c) || !c.writable) continue;
    if (to === null ? !takesNoLimit(key, c) : typeof to !== 'number' || !Number.isFinite(to)) continue;
    const from = nowOf(c);
    if ((from !== null && typeof from !== 'number') || sameSetting(to, from, c.step)) continue;
    // Removing a limit, or a limit set, raises nothing (`riskOf`).
    const risk = to === null || from === null ? null : riskOf(key, from, to, c.default);
    out.push({ key, field: c.field, label: SETTING_LABEL[key] || key, unit: c.unit, from, to, raise: risk !== null, risk });
  }
  return out;
}

/**
 * The body of `PUT /api/gpu/{id}` for these changes: "no limit" as `null`.
 * @param {Change[]} changes
 * @returns {Record<string, number | null>}
 */
export function changeBody(changes) {
  /** @type {Record<string, number | null>} */
  const body = {};
  for (const ch of changes) body[ch.field] = ch.to === null ? null : ch.unit === 'W' ? Math.round(ch.to * 10) / 10 : Math.round(ch.to);
  return body;
}

/**
 * How long an applied change waits to be kept, in seconds: unless it is kept in
 * time, the service writes back the values from before by itself, like a display
 * resolution change nobody confirms.
 */
export const CONFIRM_S = 15;

/**
 * The body of `PUT /api/gpu/{id}` for these changes, on trial for {@link CONFIRM_S}
 * seconds when the service offers trials (`trials` in `GET /api/gpu`; an older
 * service refuses the field).
 * @param {Change[]} changes
 * @param {any} data  `GET /api/gpu`.
 * @returns {Record<string, number | null>}
 */
export function trialBody(changes, data) {
  const body = changeBody(changes);
  if (isObj(data?.trials)) body.confirm_s = CONFIRM_S;
  return body;
}

/**
 * The seconds left to keep a change on trial: `trial` of a change's answer, or an
 * entry of `trials` in `GET /api/gpu`. Null when none waits.
 * @param {unknown} trial
 * @returns {number | null}
 */
export function secondsLeft(trial) {
  const s = isObj(trial) ? trial.seconds_left : null;
  return typeof s === 'number' && Number.isFinite(s) ? Math.max(0, s) : null;
}

/**
 * A write-back of GPU `id`'s change on trial that the driver didn't take
 * (`revert_failed` in `GET /api/gpu`): why, the tries so far and the seconds until
 * the service tries again by itself (null: it doesn't any more). Null when none.
 * @param {any} data  `GET /api/gpu`.
 * @param {string} id
 * @returns {{ error: string, tries: number, retryIn: number | null } | null}
 */
export function revertFailure(data, id) {
  const f = isObj(data?.revert_failed) ? data.revert_failed[id] : null;
  if (!isObj(f)) return null;
  const retry = typeof f.retry_in_s === 'number' && Number.isFinite(f.retry_in_s) ? Math.max(0, f.retry_in_s) : null;
  return {
    error: typeof f.error === 'string' && f.error ? gpuSaid(f.error) : t('notTaken'),
    tries: typeof f.tries === 'number' ? f.tries : 1,
    retryIn: retry,
  };
}

/**
 * Stock clocks the service put back on card `id` by itself (after a driver
 * reset, a wake from sleep, a lost card, a start after an unclean end, or a
 * voltage above what the card uses at stock): `stock_back` of `GET /api/gpu`,
 * or null. `cause` is the service's word for why (`voltage_above`, …; empty
 * from an older service). `values` are what "Apply again" applies (empty when
 * nothing was kept; `null` is "no limit"). `driver_changed`: values made with
 * another driver or card, not applied by themselves (`preset`: a profile's
 * preset; `confirm`: the tuning result to confirm again).
 * @param {any} data @param {string} id
 * @returns {{ heading: string, detail: string, cause: string, restored: boolean, error: string, values: Record<string, number | null>,
 *   preset: string, confirm: { record_id: string, goal: string } | null } | null}

 */
export function stockBack(data, id) {
  const n = isObj(data?.stock_back) ? data.stock_back[id] : null;
  if (!isObj(n)) return null;
  /** @type {Record<string, number | null>} */
  const values = {};
  if (isObj(n.values)) {
    for (const [k, v] of Object.entries(n.values)) if ((typeof v === 'number' && Number.isFinite(v)) || v === null) values[k] = v;
  }
  const restored = n.restored !== false;
  const c = isObj(n.confirm) ? n.confirm : null;
  return {
    heading: typeof n.heading === 'string' && n.heading ? gpuSaid(n.heading)
      : restored ? t('stockBack') : t('stockNotBack'),
    detail: typeof n.detail === 'string' ? gpuSaid(n.detail) : '',
    cause: typeof n.cause === 'string' ? n.cause : '',
    restored,
    error: typeof n.error === 'string' ? gpuSaid(n.error) : '',
    values,
    /** The preset the note is about (values made with another driver), '' for the saved values. */
    preset: typeof n.preset === 'string' ? n.preset : '',
    /** The tuning result whose confirmation can run again ("Re-run the confirmation"). */
    confirm: c && typeof c.record_id === 'string' && typeof c.goal === 'string' ? { record_id: c.record_id, goal: c.goal } : null,
  };
}

/**
 * The start guard of "Apply at start" in `GET /api/gpu`: why it was switched
 * off (`start_off`), the unclean ends counted, the start switch (`start_switch`:
 * why no values go on at this start) and its file, the wait and the watch
 * window in seconds. Empty from an older service.
 * @param {Record<string, any> | null | undefined} data
 */
export function startGuard(data) {
  const off = isObj(data?.start_off) && typeof data.start_off.reason === 'string' ? data.start_off : null;
  const counts = isObj(data?.start_unclean) ? Object.values(data.start_unclean).filter((v) => typeof v === 'number') : [];
  const secs = (/** @type {unknown} */ v) => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : null);
  return {
    off: off ? { reason: gpuSaid(String(off.reason)), cards: Array.isArray(off.cards) ? off.cards.filter((x) => typeof x === 'string') : [] } : null,
    unclean: counts.length ? Math.max(...counts) : 0,
    switchOn: typeof data?.start_switch === 'string' ? gpuSaid(data.start_switch) : '',
    switchFile: typeof data?.start_switch_file === 'string' ? data.start_switch_file : '',
    delayS: secs(data?.start_delay_s),
    windowS: secs(data?.start_window_s),
  };
}

/**
 * Which warnings a set of changes needs, in a fixed order (see `riskOf`).
 * @param {Change[]} changes
 * @returns {Risk[]}
 */
export function raiseKinds(changes) {
  /** @type {Risk[]} */
  const order = ['power', 'clocks', 'voltage', 'cooling'];
  return order.filter((k) => changes.some((c) => c.risk === k));
}

/**
 * The unit of an API field, from its name (`power_limit_w`: W).
 * @param {string} field
 */
function unitOfField(field) {
  if (field.endsWith('_w')) return 'W';
  if (field.endsWith('_pct')) return '%';
  if (field.endsWith('_mv')) return 'mV';
  if (field.endsWith('_c')) return '°C';
  if (field.endsWith('_rpm')) return 'rpm';
  if (field === 'zero_rpm') return 'toggle';
  return 'MHz';
}

/**
 * What the card took, one line per value of a `PUT /api/gpu/{id}` or reset answer:
 * "Power limit set to 400 W", "Core clock offset: the card took +90 MHz (asked for
 * +100 MHz)", or the driver's error.
 * @param {any} answer
 * @returns {{ kind: 'ok' | 'warn' | 'bad', text: string }[]}
 */
export function resultLines(answer) {
  const results = Array.isArray(answer?.results) ? answer.results : [];
  /** @type {Record<string, any>} */
  const controls = isObj(answer?.gpu) ? answer.gpu : {};
  /** @type {{ kind: 'ok' | 'warn' | 'bad', text: string }[]} */
  const lines = [];
  for (const r of results) {
    if (!isObj(r)) continue;
    const label = SETTING_LABEL[r.setting] || String(r.setting || r.field || t('value'));
    const unit = controls[r.setting]?.unit || unitOfField(String(r.field));
    const c = { ...controls[r.setting], unit };
    const step = c.step;
    const fmt = (/** @type {unknown} */ v) => fmtValue(v, String(r.setting), c);
    // "No limit" asked for or read back comes as `null` (the clock limit only).
    const noLimit = String(r.setting) === 'core_clock_max';
    if (!r.ok) {
      const why = gpuSaid(r.error) || t('refused');
      const kept = typeof r.applied === 'number' || (noLimit && r.applied === null);
      lines.push({ kind: 'bad', text: kept ? t('failedKept', { label, why, value: fmt(r.applied) }) : t('failed', { label, why }) });
    } else if (typeof r.applied === 'number' && typeof r.requested === 'number' && !sameValue(r.applied, r.requested, step)) {
      lines.push({ kind: 'warn', text: t('tookOther', { label, value: fmt(r.applied), asked: fmt(r.requested) }) });
    } else if (!r.written) {
      lines.push({ kind: 'ok', text: t('hasAlready', { label, value: fmt(r.requested) }) });
    } else if (noLimit && r.requested === null) {
      lines.push({ kind: 'ok', text: t('limitRemoved', { label }) });
    } else {
      lines.push({ kind: 'ok', text: t('setTo', { label, value: fmt(typeof r.applied === 'number' ? r.applied : r.requested) }) });
    }
  }
  for (const s of Array.isArray(answer?.skipped) ? answer.skipped : []) lines.push({ kind: 'warn', text: gpuSaid(String(s)) });
  if (isObj(answer?.factory)) {
    lines.push(answer.factory.ok
      ? { kind: 'ok', text: t('amdReset') }
      : { kind: 'bad', text: t('amdResetFailed', { why: gpuSaid(answer.factory.error) || t('noReason') }) });
  }
  return lines;
}

/**
 * GPUs whose saved values "Apply at start" can't write, because changing them
 * needs administrator rights Candela doesn't have.
 * @param {any} data  `GET /api/gpu`.
 * @returns {string[]}  Their names.
 */
export function startBlocked(data) {
  if (!data?.apply_at_start || data.admin !== false) return [];
  const gpus = Array.isArray(data.gpus) ? data.gpus : [];
  return gpus.filter((g) => GPU_SETTINGS.some((k) => (typeof g?.[k]?.saved === 'number' || g?.[k]?.saved_no_limit) && g[k].needs_admin)).map((g) => String(g.name || g.id));
}

/** A saved value with what it is ("+100 MHz core"); a power limit and a voltage say so by their unit. */
/** @type {Record<string, (value: string) => string>} */
const SAVED = {
  tdc_limit: (value) => t('saved.tdc_limit', { value }),
  core_offset: (value) => t('saved.core_offset', { value }),
  core_clock_max: (value) => t('saved.core_clock_max', { value }),
  core_clock_min: (value) => t('saved.core_clock_min', { value }),
  mem_offset: (value) => t('saved.mem_offset', { value }),
  temp_target: (value) => t('saved.temp_target', { value }),
  fan_min: (value) => t('saved.fan_min', { value }),
  fan_target: (value) => t('saved.fan_target', { value }),
  acoustic_limit: (value) => t('saved.acoustic_limit', { value }),
};

/**
 * The values saved for "Apply at start", for people: "350 W, +100 MHz core".
 * @param {any} gpu
 */
export function savedText(gpu) {
  const parts = [];
  for (const key of GPU_SETTINGS) {
    const c = gpu?.[key];
    if (typeof c?.saved !== 'number' && !c?.saved_no_limit) continue;
    // (Only the core clock limit takes "no limit".)
    if (c.saved_no_limit) { parts.push(t('saved.noLimit')); continue; }
    if (key === 'zero_rpm') { parts.push(c.saved >= 0.5 ? t('saved.zeroOn') : t('saved.zeroOff')); continue; }
    const value = fmtValue(c.saved, key, c);
    parts.push(SAVED[key]?.(value) ?? value);
  }
  return parts.join(', ');
}
