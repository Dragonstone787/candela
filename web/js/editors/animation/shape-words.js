// @ts-check
// The shape editor's words shared by its parts: the forms' names and a keyframe's state
// in a sentence for screen readers ("Heart, 5 by 5 keys, on G").

import { formatNumber, messages } from '../../lib/i18n.js';

const forms = messages('lighting.animation.shape.forms', {
  circle: 'Circle', square: 'Square', triangle: 'Triangle', diamond: 'Diamond', star: 'Star', heart: 'Heart', cross: 'Cross', arrow: 'Arrow',
  keys: 'Keys', drawing: 'Drawing',
});

const t = messages('lighting.animation.shape.words', {
  state: '{form}, {w} by {h} keys, {place}',
  turned: '{form}, {w} by {h} keys, {place}, turned {turn}°',
  on: 'on {key}',
  outside: 'beside the keys',
  keyframe: 'Keyframe {n} of {of}',
});

/** A form's name. @param {string} id */
export const formName = (id) => { const said = forms(/** @type {any} */ (id)); return said && said !== id ? said : id; };

/** A number of keys as the language on show writes it. @param {number} v */
export const keysText = (v) => formatNumber(Math.round(v * 100) / 100, { maximumFractionDigits: 2 });

/**
 * A keyframe's state in words: its form, its size and the key its middle is on.
 * @param {any} frame @param {string} key  The key's label, or '' beside the keys.
 */
export function stateWords(frame, key) {
  const turn = Math.round(Number(frame?.turn) || 0);
  const at = { form: formName(String(frame?.form ?? '')), w: keysText(Number(frame?.w) || 1), h: keysText(Number(frame?.h) || 1), place: key ? t('on', { key }) : t('outside') };
  return turn ? t('turned', { ...at, turn }) : t('state', at);
}

/** "Keyframe 2 of 3". @param {number} i @param {number} n */
export const keyframeWords = (i, n) => t('keyframe', { n: i + 1, of: n });
