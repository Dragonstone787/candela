// @ts-check
// Words in place of numbers for the lighting editor (no DOM): a speed as Calm or
// Fast, a direction as an arrow, a colour by its name, an event as what happens
// ("War Thunder: hit", "GPU temperature over 80 °C"), a layer and a reaction in
// one line. The effects' settings say how they want to be shown (`show`, `unit`,
// `option_labels` from `GET /api/effects`, docs/develop/api/effects.md); these are the words.
// Also what the effect picker groups and says, and what picking an effect or a
// style of it does to a layer.

import { eventInLine } from './event-words.js';
import { humanize, fmtValue } from './format.js';
import { hexToRgb, normHex } from './color.js';
import { clamp, clone, isObj, num } from './util.js';
import { messages } from './i18n.js';

const t = messages('shell.effect-words', {
  'speed.still': 'Still',
  'speed.gentle': 'Gentle',
  'speed.calm': 'Calm',
  'speed.lively': 'Lively',
  'speed.fast': 'Fast',
  'speed.veryFast': 'Very fast',
  leftToRight: 'Left to right',
  rightToLeft: 'Right to left',
  topToBottom: 'Top to bottom',
  bottomToTop: 'Bottom to top',
  'colour.black': 'black',
  'colour.white': 'white',
  'colour.grey': 'grey',
  'colour.red': 'red',
  'colour.orange': 'orange',
  'colour.amber': 'amber',
  'colour.yellow': 'yellow',
  'colour.lime': 'lime',
  'colour.green': 'green',
  'colour.teal': 'teal',
  'colour.cyan': 'cyan',
  'colour.blue': 'blue',
  'colour.indigo': 'indigo',
  'colour.purple': 'purple',
  'colour.magenta': 'magenta',
  'colour.pink': 'pink',
  'colour.pale': 'pale {colour}',
  'rule.reading': 'A reading',
  'rule.crosses': '{what} crosses {value}',
  'rule.leaves': '{what} leaves {from} to {to}',
  'rule.over': '{what} over {value}',
  'rule.under': '{what} under {value}',
  'rule.beat': 'On the beat',
  'rule.music': 'When the music starts',
  'event.none': 'No event chosen',
  'event.any': 'Any event',
  'event.anyOf': 'Any {name} event',
  'event.anyStarting': 'Any event starting {start}',
  // War Thunder's warnings, which it lists only with a table of aircraft limits.
  'event.wt.overspeed': 'too fast for the aircraft',
  'event.wt.overg': 'too many G for the wings',
  blend: '{mode} blend',
  'blend.normal': 'Normal',
  'blend.add': 'Add',
  'blend.multiply': 'Multiply',
  'blend.screen': 'Screen',
  'blend.lighten': 'Lighten',
  'blend.darken': 'Darken',
  opacityBound: 'Opacity from a reading',
  devices: { one: '{n} device', other: '{n} devices' },
  sticks: { one: '{n} stick', other: '{n} sticks' },
  allDevices: 'All {n} devices',
  allSticks: 'All {n} sticks',
  whileItLasts: 'while it lasts',
  whileOn: 'while {signal} is on',
  stronger: 'stronger with the value',
  'category.colour': 'Colour',
  'category.motion': 'Motion',
  'category.texture': 'Texture',
  'category.data': 'Live data',
  'category.screen': 'Screen',
  'category.sound': 'Sound',
  'hint.sensor': 'Uses a sensor',
  'hint.audio': 'Light up with music',
  'hint.screen': 'Match the screen',
  'style.default': 'Default',
  'style.watercolour': 'Watercolour',
  'style.watercolourLayer': 'Watercolour wave',
  'style.watercolourText': 'Soft pastel colours flowing across the devices, their edges bleeding like wet paint.',
  'style.comet': 'Comet',
  'style.cometText': 'A comet crossing the whole setup, its tail glowing behind it.',
  'style.scanner': 'Scanner',
  'style.scannerText': 'A light going there and back across the whole setup.',
  inStyle: '{name} in {style}',
});

/* ─── Speed: a slider from Still to Fast ───
   The slider's position is the square root of the share of the top speed, so
   the slow speeds most effects use get most of its length. */

/**
 * Where a speed sits on the slider, 0 to 1 (its size only: a negative speed runs
 * the other way, which the Reverse switch says).
 * @param {number} v @param {number} top The fastest speed either way.
 */
export function speedPos(v, top) {
  const t = Math.abs(top) || 1;
  return Math.sqrt(clamp(Math.abs(num(v)) / t, 0, 1));
}

/**
 * The speed at a slider position, with a sign (reverse) and rounded to
 * 3 decimals, as the service keeps it.
 * @param {number} pos 0 to 1 @param {number} top @param {boolean} [reverse]
 */
export function speedAt(pos, top, reverse = false) {
  const p = clamp(num(pos), 0, 1);
  const v = Math.round(p * p * Math.abs(top || 1) * 1000) / 1000;
  return reverse && v ? -v : v;
}

/** The word for a speed. @param {number} v @param {number} top */
export function speedWord(v, top) {
  const p = speedPos(v, top);
  if (p === 0) return t('speed.still');
  if (p < 0.25) return t('speed.gentle');
  if (p < 0.45) return t('speed.calm');
  if (p < 0.65) return t('speed.lively');
  if (p < 0.85) return t('speed.fast');
  return t('speed.veryFast');
}

/** The speed a setting gives at most, either way. @param {{ min?: number, max?: number }} p */
export const speedTop = (p) => Math.max(Math.abs(num(p.min)), Math.abs(num(p.max, 1))) || 1;

/* ─── Direction: arrows for an angle (0° runs left to right, 90° down) ─── */

/** The arrows, by angle. */
export const DIRECTIONS = /** @type {const} */ ([
  { angle: 0, arrow: '→', get label() { return t('leftToRight'); } },
  { angle: 180, arrow: '←', get label() { return t('rightToLeft'); } },
  { angle: 90, arrow: '↓', get label() { return t('topToBottom'); } },
  { angle: 270, arrow: '↑', get label() { return t('bottomToTop'); } },
]);

/** The arrow an angle is, or null for another angle. @param {number} a */
export function directionOf(a) {
  const d = ((num(a) % 360) + 360) % 360;
  return DIRECTIONS.find((x) => Math.abs(x.angle - d) < 0.5) || null;
}

/** An angle in words: "Left to right", or "45°". @param {number} a */
export function directionWords(a) {
  return directionOf(a)?.label || `${fmtValue(((num(a) % 360) + 360) % 360)}°`;
}

/* ─── Values shown other ways ─── */

/** Milliseconds in seconds, as a field shows them: 2000 → 2, 450 → 0.45. @param {number} ms */
export const secondsOf = (ms) => Math.round(num(ms) / 10) / 100;

/** A share as a percentage: 0.12 → "12 %". @param {number} v */
export const percentText = (v) => `${Math.round(num(v) * 100)} %`;

/**
 * The label of a choice: the service's words, or the option made readable.
 * @param {{ options?: string[], option_labels?: string[] }} p @param {string} option
 */
export function optionLabel(p, option) {
  const i = (p.options || []).indexOf(option);
  const given = i >= 0 ? p.option_labels?.[i] : '';
  return given || humanize(option);
}

/* ─── Colours by name ─── */

/** Names for hues, by where each starts on the colour wheel. @type {[number, 'red' | 'orange' | 'amber' | 'yellow' | 'lime' | 'green' | 'teal' | 'cyan' | 'blue' | 'indigo' | 'purple' | 'magenta' | 'pink'][]} */
const HUES = [[0, 'red'], [18, 'orange'], [38, 'amber'], [50, 'yellow'], [70, 'lime'], [90, 'green'], [150, 'teal'], [175, 'cyan'], [200, 'blue'], [245, 'indigo'], [265, 'purple'], [290, 'magenta'], [320, 'pink'], [345, 'red']];

/** A colour's name, near enough: "#ffbe00" → "amber". @param {string} hex */
export function colourName(hex) {
  const h = normHex(hex || '');
  if (!h) return '';
  const [r, g, b] = hexToRgb(h).map((x) => x / 255);
  const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
  if (max < 0.08) return t('colour.black');
  if (d < 0.12) return max > 0.85 ? t('colour.white') : t('colour.grey');
  let hue = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  hue = (hue * 60 + 360) % 360;
  let name = HUES[0][1];
  for (const [at, n] of HUES) if (hue >= at) name = n;
  if (d / max < 0.45 && max > 0.8) return name === 'red' || name === 'pink' ? t('colour.pink') : t('colour.pale', { colour: t(`colour.${name}`) });
  return t(`colour.${name}`);
}

/* ─── Events in words ─── */

/**
 * @typedef {{ id: string, name: string, events?: { name: string, description?: string }[] }} EventSource
 *   A game or an adapter, with the events it sends.
 * @typedef {{ event: string, signal: string, above?: number, below?: number }} SignalRule
 *   A signal event (`/api/thresholds`).
 * @typedef {{ sources?: EventSource[], rules?: SignalRule[], signalName?: (name: string) => string, unitOf?: (name: string) => string }} EventContext
 */

/**
 * A signal event's rule in words: "GPU temperature over 80 °C", or "On the beat"
 * and "When the music starts" for the ready-made ones.
 * @param {SignalRule} r @param {EventContext} [ctx]
 */
export function ruleWords(r, ctx = {}) {
  const what = (r.signal && ctx.signalName?.(r.signal)) || r.signal || t('rule.reading');
  const unit = r.signal ? ctx.unitOf?.(r.signal) || '' : '';
  const at = (/** @type {number} */ v) => `${Number.isInteger(v) ? v : fmtValue(v, unit)}${unit ? ` ${unit}` : ''}`;
  const above = typeof r.above === 'number', below = typeof r.below === 'number';
  if (r.signal === 'audio.beat' && above && !below) return t('rule.beat');
  if (r.signal === 'audio.level' && r.event === 'music_starts' && above && !below) return t('rule.music');
  if (above && below && r.above === r.below) return t('rule.crosses', { what, value: at(r.above) });
  if (above && below) return t('rule.leaves', { what, from: at(Math.min(r.above, r.below)), to: at(Math.max(r.above, r.below)) });
  if (above) return t('rule.over', { what, value: at(r.above) });
  if (below) return t('rule.under', { what, value: at(r.below) });
  return what;
}

const UNLISTED = new Set(['wt.overspeed', 'wt.overg']);

/**
 * An event, or a pattern of events, in words, and what it is (`kind`): "game",
 * "sensor" (a signal event), "pattern" or "other".
 * @param {string} name @param {EventContext} [ctx]
 * @returns {{ text: string, kind: 'game' | 'sensor' | 'pattern' | 'other', source?: string }}
 */
export function eventWords(name, ctx = {}) {
  const n = String(name || '').trim();
  if (!n) return { text: t('event.none'), kind: 'other' };
  if (n === '*') return { text: t('event.any'), kind: 'pattern' };
  const rule = (ctx.rules || []).find((r) => r.event === n);
  if (rule) return { text: ruleWords(rule, ctx), kind: 'sensor' };
  const dot = n.indexOf('.');
  const prefix = dot > 0 ? n.slice(0, dot) : '';
  const rest = dot > 0 ? n.slice(dot + 1) : n;
  const src = (ctx.sources || []).find((s) => s.id === prefix);
  if (src) {
    if (rest === '*') return { text: t('event.anyOf', { name: src.name }), kind: 'pattern', source: src.name };
    const ev = (src.events || []).find((e) => e.name === rest || e.name === n);
    return { text: `${src.name}: ${ev?.description ? eventInLine(ev.description) : UNLISTED.has(n) ? t(/** @type {any} */ (`event.${n}`)) : humanize(rest).toLowerCase()}`, kind: 'game', source: src.name };
  }
  if (rest === '*' || n.endsWith('*')) return { text: t('event.anyStarting', { start: n.slice(0, -1) }), kind: 'pattern' };
  return { text: humanize(n.replace(/[._]/g, ' ')), kind: 'other' };
}

/* ─── A layer and a reaction in one line ─── */

/** The blend modes there are words for. */
const BLENDS = /** @type {const} */ (['add', 'multiply', 'screen', 'lighten', 'darken']);

/** A blend mode in words: "Screen". @param {string} mode */
export function blendWord(mode) {
  const known = BLENDS.find((b) => b === mode);
  return known ? t(`blend.${known}`) : mode === 'normal' ? t('blend.normal') : humanize(mode);
}

/**
 * A layer's line under its name: "Sound · Screen blend · 80 % · Q6 HE 8K".
 * @param {any} layer @param {{ effectName?: string, deviceName?: (id: string) => string, total?: number, what?: string }} [o]
 *   `total`: devices with LEDs, to say "All 8 devices"; `what`: 'stick' for a memory kit's sticks.
 */
export function layerLine(layer, o = {}) {
  const parts = [o.effectName || humanize(layer?.effect?.type || 'effect')];
  const blend = layer?.blend && layer.blend !== 'normal' ? t('blend', { mode: blendWord(layer.blend) }) : '';
  if (blend) parts.push(blend);
  if (typeof layer?.opacity === 'number' && layer.opacity < 1) parts.push(percentText(layer.opacity));
  else if (isObj(layer?.opacity)) parts.push(t('opacityBound'));
  const devs = layer?.devices;
  const count = (/** @type {number} */ n) => (o.what === 'stick' ? t('sticks', { n }) : t('devices', { n }));
  if (Array.isArray(devs)) {
    if (devs.length === 1 && o.deviceName) parts.push(o.deviceName(devs[0]));
    else parts.push(count(devs.length));
  } else if (devs === null && o.total) parts.push(o.total === 1 ? count(1) : o.what === 'stick' ? t('allSticks', { n: o.total }) : t('allDevices', { n: o.total }));
  return parts.join(' · ');
}

/**
 * A reaction's line: "Ripple, amber"; "Steady colour, amber · while it lasts"
 * for one that lasts while its event's state does (`state`, the signal of the
 * event's state; a game's states are named after their events), "Flash, red ·
 * while game.flag is on" for one that lasts while another signal is on.
 * @param {any} r @param {string} [animation] Its animation's name.
 * @param {string | null} [state] The signal of its event's state, when known.
 */
export function reactionLine(r, animation, state) {
  const name = animation || humanize(r?.effect?.type || 'animation');
  const colour = colourName(r?.effect?.color || (r?.effect?.type === 'animation' ? r.effect.tracks?.[0]?.colors?.[0] : '') || '');
  const held = typeof r?.hold === 'string' ? r.hold.trim() : '';
  const hold = !held ? '' : held === (state || r?.event) ? t('whileItLasts') : t('whileOn', { signal: held });
  return [colour ? `${name}, ${colour}` : name, r?.scale_by_value ? t('stronger') : '', hold].filter(Boolean).join(' · ');
}

/* ─── Choosing an effect: categories, styles, and what a pick does ───
   One picker chooses an effect everywhere (editors/effect-menu.js): a row per
   effect, its styles inside it. A style is a starting point of an effect with a
   name of its own (Rainbow wave in Watercolour), not an effect of its own. */

/** Effect categories for the picker: id, the kinds in it. */
export const FX_CATEGORIES = /** @type {const} */ ([
  ['colour', ['solid', 'gradient', 'spectrum_cycle']],
  ['motion', ['rainbow_wave', 'chase', 'sweep', 'rain', 'breathing']],
  ['texture', ['plasma', 'watercolour', 'fire', 'twinkle']],
  ['data', ['gauge']],
  ['screen', ['screen_ambience']],
  ['sound', ['audio']],
]);
/** The categories with their names: `[id, name]`. @returns {[string, string][]} */
export const fxCategories = () => FX_CATEGORIES.map(([id]) => [id, t(`category.${id}`)]);
/** The category of effect `kind` ('other' for one the picker doesn't know). @param {string} kind */
export const fxCategory = (kind) => (FX_CATEGORIES.find(([, kinds]) => /** @type {readonly string[]} */ (kinds).includes(kind)) || ['other'])[0];

/** Whether an effect of the catalogue reads a sensor (or a game value). @param {any} e */
export const usesSignal = (e) => (Array.isArray(e?.params) ? e.params : [])
  .some((/** @type {any} */ p) => p.kind === 'bindable' && /signal|value|sensor/i.test(`${p.key} ${p.en ?? p.label}`)) || e?.kind === 'gauge';

/** What an effect needs besides its settings, in the picker's words ('' for nothing). @param {any} e */
export function effectHint(e) {
  if (usesSignal(e)) return t('hint.sensor');
  if (e?.kind === 'audio') return t('hint.audio');
  if (e?.kind === 'screen_ambience') return t('hint.screen');
  return '';
}

/**
 * @typedef {{ id: string, kind: string, name: string, layerName: string, description: string,
 *   effect: Record<string, unknown>, is: (effect: any) => boolean, alone?: boolean }} EffectStyle
 */

/** The style every effect has: as the catalogue's example sets it. */
export const DEFAULT_STYLE = 'default';

/**
 * The styles of effects besides their default, shown inside the effect's row.
 * `effect`: what picking it sets; `is`: whether an effect is in it (what makes
 * it that style, so a changed speed doesn't take it out); `layerName`: what a
 * new layer in it is called, saved in English; `alone`: its name says it without the effect's.
 * @type {EffectStyle[]}
 */
export const EFFECT_STYLES = [
  {
    id: 'watercolour', kind: 'rainbow_wave', get name() { return t('style.watercolour'); }, layerName: 'Watercolour wave',
    get description() { return t('style.watercolourText'); },
    effect: { palette: 'pastel', flow: 0.5, scale: 0.7, speed: 0.08, softness: 1 },
    is: (e) => e?.palette === 'pastel' && num(e?.flow) > 0,
  },
  {
    id: 'comet', kind: 'sweep', get name() { return t('style.comet'); }, layerName: 'Comet',
    get description() { return t('style.cometText'); },
    effect: { width: 0.05, tail: 0.5 },
    is: (e) => num(e?.tail) > 0 && !e?.bounce, alone: true,
  },
  {
    id: 'scanner', kind: 'sweep', get name() { return t('style.scanner'); }, layerName: 'Scanner',
    get description() { return t('style.scannerText'); },
    effect: { width: 0.08, tail: 0.3, bounce: true },
    is: (e) => !!e?.bounce, alone: true,
  },
];

/**
 * The styles of effect `kind`, its default first; none for an effect with only
 * its default.
 * @param {string} kind @returns {{ id: string, name: string, description: string }[]}
 */
export function stylesOf(kind) {
  const own = EFFECT_STYLES.filter((s) => s.kind === kind);
  return own.length ? [{ id: DEFAULT_STYLE, name: t('style.default'), description: '' }, ...own] : [];
}

/** The style `effect` is in: the first whose mark it has, else the default. @param {any} effect */
export function styleOf(effect) {
  return EFFECT_STYLES.find((s) => s.kind === effect?.type && s.is(effect))?.id || DEFAULT_STYLE;
}

/**
 * The settings of an effect of the catalogue in a style: its example, the
 * style's settings on top.
 * @param {any} info @param {string} [style]
 * @returns {Record<string, any>}
 */
export function styledEffect(info, style = DEFAULT_STYLE) {
  /** @type {Record<string, any>} */
  const next = isObj(info?.example) ? clone(info.example) : {};
  next.type = info?.kind;
  const st = EFFECT_STYLES.find((s) => s.kind === info?.kind && s.id === style);
  if (st) Object.assign(next, clone(st.effect));
  return next;
}

/** Kinds of settings that say where an effect takes its picture or sound from, not how it looks. */
const SOURCE_KINDS = ['monitor', 'edge_map', 'audio_source', 'led_order'];

/**
 * A layer's effect after picking effect `info` in `style`, or null when nothing
 * changes (the effect and style it has). Another effect starts as the picker
 * shows it, in the style picked; only where it takes its picture or sound from
 * (a monitor, a sound source) stays. Another style of the same effect sets only
 * what styles set, so the shape or the direction stays.
 * @param {any} old The layer's effect now.
 * @param {any} oldInfo Its effect in the catalogue (null: unknown).
 * @param {any} info The effect picked.
 * @param {string} [style]
 * @returns {Record<string, any> | null}
 */
export function pickedEffect(old, oldInfo, info, style = DEFAULT_STYLE) {
  if (!info?.kind) return null;
  if (old?.type === info.kind) {
    if (styleOf(old) === style) return null;
    const next = clone(old);
    const keys = new Set(EFFECT_STYLES.filter((s) => s.kind === info.kind).flatMap((s) => Object.keys(s.effect)));
    for (const k of keys) {
      if (isObj(info.example) && info.example[k] !== undefined) next[k] = clone(info.example[k]);
      else delete next[k];
    }
    const st = EFFECT_STYLES.find((s) => s.kind === info.kind && s.id === style);
    if (st) Object.assign(next, clone(st.effect));
    return next;
  }
  const next = styledEffect(info, style);
  for (const p of Array.isArray(info.params) ? info.params : []) {
    if (!SOURCE_KINDS.includes(p.kind) || old?.[p.key] === undefined) continue;
    if (!oldInfo?.params?.some((/** @type {any} */ q) => q.key === p.key && q.kind === p.kind)) continue;
    next[p.key] = clone(old[p.key]);
    if (p.kind === 'monitor' && old[`${p.key}_id`]) next[`${p.key}_id`] = old[`${p.key}_id`];
  }
  return next;
}

/**
 * An effect and its style in words: "Rainbow wave", "Rainbow wave in Watercolour", "Comet".
 * @param {any} effect @param {any} [info] Its effect in the catalogue.
 */
export function effectWords(effect, info = null) {
  const name = info?.name || humanize(effect?.type || 'effect');
  const st = EFFECT_STYLES.find((s) => s.kind === effect?.type && s.id === styleOf(effect));
  return st ? (st.alone ? st.name : t('inStyle', { name, style: st.name })) : name;
}

/** Whether a layer's name only names its effect: the first profile's says "Rainbow" for the rainbow wave (candela-core, scene.rs). @param {string} name @param {any} info */
const namesEffect = (name, info) => !!info && (name === info.name || name === info.en || (info.kind === 'rainbow_wave' && name === 'Rainbow'));

/**
 * The name of a layer whose effect becomes `info` in `style`: a name of its own
 * stays; one that only named its effect or a style follows the new one. It is saved
 * in English, so that it follows the language as it shows (shownName).
 * @param {string | undefined} name @param {any} oldInfo @param {any} info @param {string} [style]
 */
export function layerNameAfter(name, oldInfo, info, style = DEFAULT_STYLE) {
  const own = !!name && !namesEffect(name, oldInfo) && !namesEffect(name, info) && !EFFECT_STYLES.some((s) => s.layerName === name);
  if (own) return /** @type {string} */ (name);
  return EFFECT_STYLES.find((s) => s.kind === info?.kind && s.id === style)?.layerName || info?.en || info?.name || humanize(info?.kind || 'layer');
}

/**
 * The name of a layer as it shows: one that only names its effect or a style is
 * saved in English and shows in the language, a name of the user's own as it is.
 * @param {string | undefined} name @param {{ kind?: string, en?: string, name?: string } | null | undefined} info  Its effect in the catalogue.
 */
export function shownName(name, info) {
  if (!name) return '';
  if (info?.en && namesEffect(name, info)) return info.name || name;
  const style = EFFECT_STYLES.find((s) => s.layerName === name);
  return style ? (style.id === 'watercolour' ? t('style.watercolourLayer') : style.name) : name;
}

/**
 * How well a search (`q`, lower case) finds an effect: rank 0 its name starts
 * with it, 1 its name has it, 2 a style's name has it (`style` says which), 3 its
 * other words do; -1 not at all.
 * @param {string} q @param {{ name: string, words?: string, styles?: { id: string, name: string }[] }} e
 * @returns {{ rank: number, style: string | null }}
 */
export function matchEffect(q, { name, words = '', styles = [] }) {
  const n = name.toLowerCase();
  if (!q) return { rank: 3, style: null };
  if (n.startsWith(q)) return { rank: 0, style: null };
  if (n.includes(q)) return { rank: 1, style: null };
  const st = styles.find((s) => s.id !== DEFAULT_STYLE && s.name.toLowerCase().includes(q));
  if (st) return { rank: 2, style: st.id };
  return words.toLowerCase().includes(q) ? { rank: 3, style: null } : { rank: -1, style: null };
}
