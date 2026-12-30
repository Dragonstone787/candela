// @ts-check
// Screen (LCD) text helpers, as the service does them (no DOM).

import { clamp, isObj } from './util.js';

/**
 * A field's name and what follows its `:`. An exact sensor's name has colons of its
 * own: there only a number after the last `/` is an option.
 * @param {string} field @returns {[string, string]}
 */
export function splitField(field) {
  const f = field.trim();
  if (f.startsWith('sensor:')) {
    const m = /^(sensor:(?:.*\/)?[^/]+):\s*(\d{1,2})$/.exec(f);
    return m ? [m[1], m[2]] : [f, ''];
  }
  const k = f.indexOf(':');
  return k < 0 ? [f, ''] : [f.slice(0, k).trim(), f.slice(k + 1).trim()];
}

/** The names of the fields in a text. @param {unknown} text @returns {string[]} */
export const fieldNames = (text) => [...String(text ?? '').matchAll(/\{([^}{]+)\}/g)].map((m) => splitField(m[1])[0]);

/**
 * Fills a template as the service does: {signal} or {signal:decimals}; {{ and }}
 * are braces. Text values ({media.title}, the song playing) show as they are.
 */
export function fillTemplate(t, values) {
  const text = String(t ?? '');
  let out = '';
  for (let i = 0; i < text.length;) {
    const c = text[i];
    if ((c === '{' || c === '}') && text[i + 1] === c) { out += c; i += 2; continue; }
    if (c !== '{') { out += c; i++; continue; }
    const j = text.indexOf('}', i + 1);
    if (j < 0) { out += text.slice(i); break; }
    const [name, option] = splitField(text.slice(i + 1, j));
    const d = clamp(parseInt(option, 10) || 0, 0, 6);
    const v = values?.[name];
    if (typeof v === 'number' && Number.isFinite(v)) {
      const s = v.toFixed(d);
      out += /^-[0.]+$/.test(s) ? s.slice(1) : s;
    } else if (typeof v === 'string') out += v;
    else out += '--';
    i = j + 1;
  }
  return out;
}

const utf8 = new TextEncoder();
/** Cuts text to `max` UTF-8 bytes without splitting a character, like the panel does. */
export function cutBytes(s, max) {
  if (utf8.encode(s).length <= max) return s;
  let out = '';
  for (const ch of s) {
    if (utf8.encode(out + ch).length > max) break;
    out += ch;
  }
  return out;
}
/** Decimals worth showing for a signal's unit when inserting it into a template. */
export const unitDecimals = (unit) => (unit === '°C' || unit === 'A' ? 1 : unit === 'V' ? 2 : 0);

/** A copy with `type` and `name` first in every object, so layout JSON reads naturally. */
export function typeFirst(v) {
  if (Array.isArray(v)) return v.map(typeFirst);
  if (!isObj(v)) return v;
  const out = {};
  for (const k of ['type', 'name']) if (k in v) out[k] = typeFirst(v[k]);
  for (const [k, x] of Object.entries(v)) if (!(k in out)) out[k] = typeFirst(x);
  return out;
}

/** Pixels as base64, in chunks (a 720×1280 picture is 3.7 MB). */
export function bytesToBase64(bytes) {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
  return btoa(s);
}
