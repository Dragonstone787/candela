// @ts-check
// Sounds for alerts and for messages on the on-screen display (docs/develop/api/sound.md,
// "Sounds"): the list to choose from, and a file of the user's, once the browser
// has decoded it, as the short WAV file the service keeps (no DOM).

import { isObj } from './util.js';

/** What a setting says for the sound Windows has for notifications, and for none. */
export const WINDOWS = 'windows';
export const NONE = 'none';
/** The volume of a new rule's sound, in percent. */
export const VOLUME = 80;
/** Samples a second of the WAV files made here. */
export const RATE = 48000;
/** The largest file taken, in bytes: the browser decodes it whole. */
export const FILE_MAX = 20e6;
/** What a file field takes. The endings too: not every system knows the type of each. */
export const ACCEPT = 'audio/*,.mp3,.m4a,.aac,.wav,.flac,.ogg,.oga,.opus,.weba';

/**
 * One of the user's sounds.
 * @typedef {{ id: string, name: string, seconds: number, bytes: number, used_by?: string[] }} OwnSound
 */
/**
 * `GET /api/sounds`.
 * @typedef {{ supported: boolean, built_in: { id: string, name: string, seconds: number }[], own: OwnSound[],
 *   limits: { max_seconds: number } }} Sounds
 */

/**
 * The answer of `GET /api/sounds`, whatever an older or newer service left out.
 * @param {unknown} d
 * @returns {Sounds}
 */
export function soundList(d) {
  const o = isObj(d) ? d : {};
  const list = (/** @type {unknown} */ x) => (Array.isArray(x) ? x.filter((s) => isObj(s) && typeof s.id === 'string') : []);
  return {
    supported: o.supported === true,
    built_in: list(o.built_in),
    own: list(o.own),
    limits: { max_seconds: Number(o.limits?.max_seconds) || 15 },
  };
}

/** Sound `id` of the user's. @param {Sounds} d @param {string} id */
export const ownSound = (d, id) => d.own.find((s) => s.id === id);

/** The user's sounds with `sound` among them, in the service's order. @param {OwnSound[]} own @param {OwnSound} sound */
export const withSound = (own, sound) => [...own.filter((s) => s.id !== sound.id), sound]
  .sort((a, b) => a.name.localeCompare(b.name) || (a.id < b.id ? -1 : 1));

/** Whether it is one of Candela's or the user's that is there. @param {Sounds} d @param {string} id */
export const plays = (d, id) => d.built_in.some((s) => s.id === id) || !!ownSound(d, id);

/** Silence: this far under the loudest sample, and in any case under the second (−50 dB, −70 dBFS). */
const QUIET = 10 ** (-50 / 20);
const SILENT = 10 ** (-70 / 20);
/** Seconds kept before the first sound and after the last, and of the fade where it is cut. */
const LEAD_S = 0.01;
const TAIL_S = 0.05;
const FADE_S = 0.5;

/**
 * The WAV file (16 bit) of a decoded sound: without the silence before and after
 * it, and of a longer one the first `maxSeconds`, fading out at the end (`cut`).
 * Null when there is nothing to hear.
 * @param {Float32Array[]} channels  One, or left and right.
 * @param {number} rate  Samples a second.
 * @param {number} maxSeconds
 * @returns {{ wav: Uint8Array<ArrayBuffer>, seconds: number, cut: boolean } | null}
 */
export function soundFile(channels, rate, maxSeconds) {
  const length = channels[0]?.length ?? 0;
  let peak = 0;
  for (const c of channels) for (let i = 0; i < length; i++) peak = Math.max(peak, Math.abs(c[i]));
  const quiet = Math.max(peak * QUIET, SILENT);
  // Written so that NaN is silence too.
  const heard = (/** @type {number} */ i) => channels.some((c) => Math.abs(c[i]) > quiet);
  let first = 0;
  while (first < length && !heard(first)) first++;
  if (first === length) return null;
  let last = length - 1;
  while (!heard(last)) last--;

  const start = Math.max(0, first - Math.round(LEAD_S * rate));
  const most = Math.floor(maxSeconds * rate);
  const whole = Math.min(length, last + 1 + Math.round(TAIL_S * rate)) - start;
  const cut = last + 1 - start > most;
  const frames = Math.min(whole, most);
  const fade = cut ? Math.min(frames, Math.round(FADE_S * rate)) : 0;
  // An MP3 may decode to a little more than full scale: quieter as a whole, not clipped.
  const scale = 32767 / Math.max(1, peak);

  const HEAD = 44;
  const bytes = frames * channels.length * 2;
  const wav = new Uint8Array(HEAD + bytes);
  const view = new DataView(wav.buffer);
  const text = (/** @type {number} */ at, /** @type {string} */ s) => { for (let i = 0; i < s.length; i++) view.setUint8(at + i, s.charCodeAt(i)); };
  text(0, 'RIFF');
  view.setUint32(4, HEAD - 8 + bytes, true);
  text(8, 'WAVEfmt ');
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, channels.length, true);
  view.setUint32(24, rate, true);
  view.setUint32(28, rate * channels.length * 2, true);
  view.setUint16(32, channels.length * 2, true);
  view.setUint16(34, 16, true);
  text(36, 'data');
  view.setUint32(40, bytes, true);
  let at = HEAD;
  for (let i = 0; i < frames; i++) {
    const gain = scale * Math.min(1, fade ? (frames - i) / fade : 1);
    for (const c of channels) {
      view.setInt16(at, Math.round((c[start + i] || 0) * gain), true);
      at += 2;
    }
  }
  return { wav, seconds: frames / rate, cut };
}
