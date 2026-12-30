// Controls that show an effect's numbers in words (lib/effect-words.js), picked
// by the setting's `show` from `GET /api/effects` (docs/develop/api/effects.md): a speed from
// Still to Fast with a Reverse switch, a direction as arrows, a share as a
// percentage, milliseconds in seconds. Settings without `show` keep the plain
// fader; every control here takes the value and gives it back as the service
// keeps it.

import { clamp, num } from '../lib/util.js';
import { fmtNum } from '../lib/format.js';
import { DIRECTIONS, directionOf, directionWords, secondsOf, speedAt, speedPos, speedTop, speedWord } from '../lib/effect-words.js';
import { h } from '../core.js';
import { holdFingerInput } from '../lib/finger-slider.js';
import { fader, segmented, switchInput } from '../ui.js';
import { inSentence, messages } from '../lib/i18n.js';

const tr = messages('lighting.param-controls', {
  speed: 'Speed',
  reversed: '{speed}, reversed',
  reverseThe: 'Reverse the {label}',
  reverse: 'Reverse',
  fast: 'Fast',
  direction: 'Direction',
  customAngle: '{label}, custom angle',
  custom: 'Custom',
  customTitle: 'Any other angle',
});

/**
 * A speed: a slider from Still to Fast with its word, and Reverse for a setting
 * that runs both ways (a range below zero).
 * @param {{ p: any, value: number, onInput: (v: number) => void, label?: string }} o
 */
export function speedControl({ p, value, onInput, label = tr('speed') }) {
  const top = speedTop(p);
  const both = num(p.min) < 0;
  let reverse = num(value) < 0;
  let pos = speedPos(value, top);
  const word = h('b', { class: 'pc-word', 'aria-hidden': 'true' }, speedWord(value, top));
  const range = /** @type {HTMLInputElement} */ (h('input', { type: 'range', min: 0, max: 1, step: 0.01, value: pos, 'aria-label': label }));
  holdFingerInput(range);
  const say = () => {
    const v = speedAt(pos, top, reverse);
    word.textContent = speedWord(v, top);
    range.setAttribute('aria-valuetext', reverse && v ? tr('reversed', { speed: speedWord(v, top) }) : speedWord(v, top));
    range.style.setProperty('--a', '0%');
    range.style.setProperty('--b', `${pos * 100}%`);
    return v;
  };
  range.addEventListener('input', () => { pos = Number(range.value); onInput(say()); });
  say();
  const rev = both ? h('label', { class: 'switch-row pc-reverse' }, switchInput({ checked: reverse, label: tr('reverseThe', { label: inSentence(label) }), onChange: (v) => { reverse = v; onInput(say()); } }), h('span', {}, tr('reverse'))) : null;
  return h('div', { class: 'pc pc-speed', 'data-show': 'speed' },
    h('div', { class: 'pc-top' }, range, word),
    h('div', { class: 'pc-scale', 'aria-hidden': 'true' }, h('span', {}, speedWord(0, 1)), h('span', {}, tr('fast'))),
    rev);
}

/**
 * A direction: arrows for left to right, right to left, down and up, and a
 * custom angle (under "Custom") for any other.
 * @param {{ value: number, onInput: (v: number) => void, label?: string }} o
 */
export function directionControl({ value, onInput, label = tr('direction') }) {
  let angle = num(value);
  const custom = h('div', { class: 'pc-custom' });
  const f = fader({ value: ((angle % 360) + 360) % 360, min: 0, max: 360, step: 1, unit: '°', label: tr('customAngle', { label }), onInput: (v) => { angle = v; onInput(v); sync(); } });
  custom.append(f.el);
  const seg = segmented({
    label, cls: 'sm fill pc-arrows', value: directionOf(angle)?.angle ?? 'custom',
    options: [...DIRECTIONS.map((d) => ({ value: d.angle, label: d.arrow, title: d.label })), { value: 'custom', label: tr('custom'), title: tr('customTitle') }],
    onChange: (v) => {
      if (v === 'custom') { custom.hidden = false; f.range.focus(); return; }
      angle = Number(v);
      f.set(angle);
      onInput(angle);
      sync();
    },
  });
  // The arrows' names for screen readers: the segment shows only the arrow.
  for (const input of seg.querySelectorAll('input')) {
    const d = DIRECTIONS.find((x) => String(x.angle) === input.value);
    if (d) input.setAttribute('aria-label', d.label);
  }
  const words = h('span', { class: 'pc-words help' });
  function sync() {
    const d = directionOf(angle);
    custom.hidden = !!d;
    words.textContent = d ? '' : directionWords(angle);
    for (const input of /** @type {NodeListOf<HTMLInputElement>} */ (seg.querySelectorAll('input'))) input.checked = input.value === String(d ? d.angle : 'custom');
  }
  sync();
  return h('div', { class: 'pc pc-direction', 'data-show': 'direction' }, seg, custom);
}

/**
 * A number shown another way (`p.show`), or null when it has none: speed,
 * direction, percent or seconds.
 * @param {any} p @param {number} value @param {(v: number) => void} onInput @param {string} [label]
 * @returns {HTMLElement | null}
 */
export function wordControl(p, value, onInput, label = p.label || '') {
  switch (p.show) {
    case 'speed': return speedControl({ p, value, onInput, label });
    case 'direction': return directionControl({ value, onInput, label });
    case 'percent': {
      const min = num(p.min, 0), max = num(p.max, 1);
      return fader({ value: clamp(num(value, min), min, max), min, max, percent: true, label, onInput }).el;
    }
    case 'seconds': {
      const min = secondsOf(num(p.min, 0)), max = secondsOf(num(p.max, 10000));
      const step = max > 20 ? 0.5 : max > 4 ? 0.1 : 0.05;
      const f = fader({ value: clamp(secondsOf(value), min, max), min, max, step, unit: 's', label, onInput: (s) => onInput(Math.round(s * 1000)) });
      return f.el;
    }
    default: return Array.isArray(p.marks) && p.marks.length ? markedControl(p, value, onInput, label) : null;
  }
}

/** The mark nearest to `v` (`[value, "words"]` pairs), or ''. @param {[number, string][]} marks @param {number} v */
export function markWords(marks, v) {
  let best = '', gap = Infinity;
  for (const m of marks) if (Array.isArray(m) && Math.abs(num(m[0], 0) - v) < gap) { gap = Math.abs(num(m[0], 0) - v); best = String(m[1] ?? ''); }
  return best;
}

/** A fader whose value also reads in words, from the setting's marks ("Soft bands"). */
function markedControl(p, value, onInput, label) {
  const min = num(p.min, 0), max = num(p.max, 1);
  const words = h('span', { class: 'help fader-words', 'aria-hidden': 'true' });
  const show = (v) => { const w = markWords(p.marks, v); words.textContent = w; f.range.setAttribute('aria-valuetext', w ? `${fmtNum(v, 2)}, ${w}` : fmtNum(v, 2)); };
  const f = fader({ value: clamp(num(value, min), min, max), min, max, label, onInput: (v) => { show(v); onInput(v); } });
  show(f.value);
  return h('div', { class: 'stack fader-marked' }, f.el, words);
}
