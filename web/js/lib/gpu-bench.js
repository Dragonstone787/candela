// @ts-check
// The benchmark of the Performance page (js/pages/gpu-bench.js): which results may be
// compared, what each had on the card, and how it differs from the one it is held
// against. The answers are `GET /api/gpu-bench`'s (the API page “GPU benchmark”).

import { formatNumber, messages } from './i18n.js';
import { gpuSaid } from './gpu-words.js';

/** The words of a result, in one place for translating. */
const t = messages('performance.bench.words', {
  own: 'Candela',
  version: '{name}, version {n}',
  manual: 'Set by hand',
  other: 'Other values',
});

/** @param {unknown} v @returns {v is number} */
export const num = (v) => typeof v === 'number' && Number.isFinite(v);

/** @typedef {{ kind: string, name: string | null, text: string }} OnCard */
/** @typedef {{ id: string, name: string, value: number, unit: string, power_w: number | null }} Part */
/**
 * A result of `GET /api/gpu-bench`.
 * @typedef {{ id: string, at: number, card: string, card_name: string, kind: 'candela' | 'program', program: { id: string, name: string, version?: string } | null,
 *   version: number | string, driver: string | null, name: string, values: OnCard, state: 'done' | 'stopped' | 'failed', why: string | null,
 *   score: number | null, parts: Part[], fps: number | null, low_1: number | null, seconds: number, power_w: number | null, score_per_w: number | null,
 *   clock_mhz: number | null, volt_mv: number | null, temp_c: number | null, hotspot_c: number | null, vram_c: number | null, pin_a: number | null,
 *   limited: boolean, energy_wh: number | null }} Result
 */

/** What a result has to share with another to be compared: the same benchmark in the same version. @param {Result} r */
export const benchOf = (r) => `${r.kind}/${r.program?.id ?? ''}/${r.version ?? ''}`;

/**
 * A card's results by benchmark, each group newest first; the benchmark measured
 * last comes first. A benchmark with results of two versions is there twice, the
 * older one with its version in the name.
 * @param {Result[] | null | undefined} results @param {string} card
 * @returns {{ key: string, name: string, results: Result[] }[]}
 */
export function groupsOf(results, card) {
  /** @type {Map<string, { key: string, name: string, results: Result[] }>} */
  const groups = new Map();
  const mine = (Array.isArray(results) ? results : []).filter((r) => r?.card === card).sort((a, b) => (b.at ?? 0) - (a.at ?? 0));
  const names = new Set();
  for (const r of mine) {
    const key = benchOf(r);
    let g = groups.get(key);
    if (!g) {
      const plain = r.kind === 'candela' ? t('own') : r.program?.name ?? '';
      g = { key, name: names.has(plain) ? t('version', { name: plain, n: r.version }) : plain, results: [] };
      names.add(plain);
      groups.set(key, g);
    }
    g.results.push(r);
  }
  return [...groups.values()];
}

/** What was on the card, by its name: "Stock", a tuning's goal, a preset. @param {OnCard | null | undefined} v */
export function valuesName(v) {
  if (v?.kind === 'stock') return gpuSaid('Stock');
  if (v?.kind === 'tuning' && v.name) return gpuSaid(v.name);
  if (v?.kind === 'preset' && v.name) return v.name;
  return v?.kind === 'other' ? t('other') : t('manual');
}

/** A result's name: the one the user gave it, else what was on the card. @param {Result} r */
export const nameOf = (r) => r.name || valuesName(r.values);

/** The line under it: the values themselves, and what they were when it has a name of its own. @param {Result} r */
export const detailOf = (r) => [r.name ? valuesName(r.values) : '', gpuSaid(r.values?.text ?? '')].filter(Boolean).join(' · ');

/** What it got: a score, or a program's frames per second; null when it has none. @param {Result} r */
export const figureOf = (r) => (r.state === 'failed' ? null : num(r.score) ? r.score : r.kind === 'program' && num(r.fps) ? r.fps : null);

/** What it got for each watt; null when one of the two isn't known. @param {Result} r */
export function perWatt(r) {
  if (num(r.score_per_w)) return r.score_per_w;
  const f = figureOf(r);
  return f !== null && num(r.power_w) && r.power_w > 0 ? f / r.power_w : null;
}

/**
 * The result the others are held against: the chosen one, or else the newest with
 * stock values that ran to its end; null when there is none.
 * @param {Result[]} results @param {string} [chosen]  '' for the usual one, 'none' for none
 */
export function referenceOf(results, chosen = '') {
  if (chosen === 'none') return null;
  const done = results.filter((r) => r.state === 'done');
  return done.find((r) => r.id === chosen) ?? done.find((r) => r.values?.kind === 'stock') ?? null;
}

/** How far a value is from another, as a fraction: 0.05 is 5 % more. @param {number | null | undefined} v @param {number | null | undefined} of */
export const differs = (v, of) => (num(v) && num(of) && of > 0 ? v / of - 1 : null);

/** Two runs with the same values differ this much; less says nothing. */
const SAME = 0.01;
/** Whether a difference says something. @param {number | null} d */
export const counts = (d) => d !== null && Math.abs(d) >= SAME;

/** A difference in percent: "+4.2 %", "−35 %". @param {number | null} d */
export function percentText(d) {
  if (d === null) return '';
  const p = Math.abs(d * 100);
  const digits = p < 9.95 ? 1 : 0;
  return Number(p.toFixed(1)) === 0 ? '0 %' : `${d < 0 ? '−' : '+'}${formatNumber(p, { minimumFractionDigits: digits, maximumFractionDigits: digits })} %`;
}

/** A value as it is shown: whole from 100 on, one place below, two below 10. @param {number | null | undefined} v */
export function shown(v) {
  if (!num(v)) return '–';
  const d = Math.abs(v) >= 100 ? 0 : Math.abs(v) >= 10 ? 1 : 2;
  return formatNumber(v, { minimumFractionDigits: d, maximumFractionDigits: d });
}
