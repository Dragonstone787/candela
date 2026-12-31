// @ts-check
// Game effects in words: a signal's short name, a value with its unit (a share from 0 to
// 1 in percent), a level's name from its look, and an effect's line under its name in
// the card ("Health 18 % · 3 levels, bar").

import { messages } from '../../lib/i18n.js';
import { fmtNum, humanize } from '../../lib/format.js';
import { valueName } from '../../lib/reading-names.js';
import { eventText } from '../../lib/game-library.js';
import { isShare, shortName } from '../../lib/game-effects.js';
import { motionName } from '../../editors/animation/words.js';
import { colourName } from '../../lib/effect-words.js';

const t = messages('games.effects.words', {
  nothing: 'Nothing',
  levels: { one: '{n} level', other: '{n} levels' },
  bar: 'bar',
  only: 'only while {what}',
  change: '{name} changes',
  within: '{name} within {s} s',
  event: '{name}',
  percent: '{n} %',
  and: '{a}, {b}',
  level: 'Level {n}',
});

/**
 * A signal's name in a few words: its description when short, else its own name.
 * @param {import('../../lib/game-effects.js').Signal | undefined | null} s @param {string} [name]
 */
export function signalName(s, name = s?.name ?? '') {
  const d = s?.description ? valueName(s.description) : '';
  return d && d.length <= 28 ? d : humanize(shortName(name).replaceAll('_', ' '));
}

/** An event's name in a few words. @param {{ name: string, description?: string }} e @param {string} game */
export function eventName(e, game) {
  const { title } = eventText(/** @type {any} */ (e), game);
  return title.length <= 32 ? title : humanize(shortName(e.name).replaceAll('_', ' '));
}

/**
 * A value as the signal says it: a share in percent, else with its unit.
 * @param {number} v @param {import('../../lib/game-effects.js').Signal | undefined | null} s @param {any} [when]
 */
export function valueText(v, s, when) {
  if (!Number.isFinite(v)) return '–';
  if (when?.type === 'value' && when.of) return t('percent', { n: fmtNum(Math.round(v)) });
  if (when?.type === 'event' || when?.type === 'change' && !s) return fmtNum(Math.round(v * 100) / 100);
  if (isShare(s)) return t('percent', { n: fmtNum(Math.round(v * 100)) });
  const n = Math.abs(v) >= 100 ? Math.round(v) : Math.round(v * 100) / 100;
  return s?.unit ? `${fmtNum(n)} ${s.unit}` : fmtNum(n);
}

/** A level's name: its look's colour when it is one colour standing still, else its first motion, or Nothing. @param {any} level */
export function levelName(level) {
  const tracks = Array.isArray(level?.animation?.tracks) ? level.animation.tracks : [];
  const m = tracks[0]?.motion;
  if (!m) return t('nothing');
  if (tracks.length === 1 && m === 'still' && tracks[0].colors?.length === 1) return colourName(tracks[0].colors[0]) || motionName(m);
  return motionName(m);
}

/** The colours a level shows on the bar: its tracks' first ones, at most four. @param {any} level */
export function levelColours(level) {
  const tracks = Array.isArray(level?.animation?.tracks) ? level.animation.tracks : [];
  return [...new Set(tracks.flatMap((/** @type {any} */ tr) => (Array.isArray(tr.colors) ? tr.colors.slice(0, 3) : [])))].slice(0, 4);
}

/**
 * The line under an effect's name: what it follows with the value now, how many
 * levels, and a bar or a condition when it has one.
 * @param {any} e @param {{ signals: any[], events: any[], game: string, values?: Record<string, number> | null }} o
 */
export function effectLine(e, { signals, events, game, values }) {
  const w = e?.when ?? {};
  let what;
  if (w.type === 'event') {
    const ev = events.find((x) => x.name === w.event);
    const name = ev ? eventName(ev, game) : humanize(shortName(String(w.event)));
    what = w.count_ms ? t('within', { name, s: fmtNum(w.count_ms / 1000) }) : t('event', { name });
  } else {
    const s = signals.find((x) => x.name === w.signal);
    const name = signalName(s, w.signal);
    const v = values?.[w.signal];
    what = w.type === 'change' ? t('change', { name }) : typeof v === 'number' ? `${name} ${valueText(w.of ? (v / w.of) * 100 : v, s, w)}` : name;
  }
  const parts = [t('levels', { n: e?.levels?.length ?? 0 })];
  if (e?.bar) parts.push(t('bar'));
  if (e?.only?.rules?.length) {
    const r = e.only.rules[0];
    parts.push(t('only', { what: signalName(signals.find((x) => x.name === r.signal), r.signal).toLowerCase() }));
  }
  return `${what} · ${parts.join(', ')}`;
}

/** "Level 2", for a level without a look. @param {number} i */
export const levelNumber = (i) => t('level', { n: i + 1 });
