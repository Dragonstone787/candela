// @ts-check
// A microphone's test recording as the Audio page plays it (pages/audio/test.js):
// the takes the service made (`GET /api/micfx/test-recording`, docs/develop/api/microphone-tests.md)
// read from their WAV files into the page, so they play there at once and stay
// after the service drops them: the take now and the one before it, each with
// what the effects were set to when it was made, for "record, change a
// setting, record again, compare". Pure helpers, so the tests can check them
// without a page.

import { formatDate, messages } from './i18n.js';
import { isObj } from './util.js';
import { noiseChoices, presetName, signedDb, volumeOf } from './micfx.js';

/** The words of a take's line, in one place for translations. */
const t = messages('audio.lib.takes', {
  off: 'Effects off',
  own: 'Own settings',
  noise: 'Noise {strength}',
  autoVolume: 'Auto volume {db}',
  volume: 'Volume {db}',
});

/** A WAV file read: its rate and its first channel's samples (−1…1). @typedef {{ rate: number, samples: Float32Array<ArrayBuffer> }} Pcm */

/**
 * Reads a WAV file of 16-bit or 32-bit float samples (what the service writes:
 * 16-bit, one channel), keeping the first channel; null for anything else.
 * @param {ArrayBuffer} buf
 * @returns {Pcm | null}
 */
export function parseWav(buf) {
  if (!(buf instanceof ArrayBuffer) || buf.byteLength < 44) return null;
  const d = new DataView(buf);
  const tag = (/** @type {number} */ at) => String.fromCharCode(d.getUint8(at), d.getUint8(at + 1), d.getUint8(at + 2), d.getUint8(at + 3));
  if (tag(0) !== 'RIFF' || tag(8) !== 'WAVE') return null;
  let at = 12;
  /** @type {{ format: number, channels: number, rate: number, bits: number } | null} */
  let fmt = null;
  while (at + 8 <= buf.byteLength) {
    const id = tag(at);
    const size = d.getUint32(at + 4, true);
    const body = at + 8;
    if (id === 'fmt ' && size >= 16) {
      fmt = { format: d.getUint16(body, true), channels: d.getUint16(body + 2, true), rate: d.getUint32(body + 4, true), bits: d.getUint16(body + 14, true) };
    } else if (id === 'data' && fmt) {
      const { format, channels, rate, bits } = fmt;
      const width = bits / 8;
      const ok = channels > 0 && rate > 0 && ((format === 1 && bits === 16) || (format === 3 && bits === 32));
      if (!ok) return null;
      const end = Math.min(buf.byteLength, body + size);
      const frames = Math.floor((end - body) / (width * channels));
      const samples = new Float32Array(frames);
      for (let i = 0; i < frames; i += 1) {
        const p = body + i * width * channels;
        samples[i] = format === 1 ? d.getInt16(p, true) / 32768 : d.getFloat32(p, true);
      }
      return { rate, samples };
    }
    at = body + size + (size % 2);
  }
  return null;
}

/**
 * The loudest sample of each of `bins` stretches of the take (0…1), for its
 * waveform.
 * @param {Float32Array} samples @param {number} [bins]
 * @returns {number[]}
 */
export function peaksOf(samples, bins = 120) {
  const out = new Array(bins).fill(0);
  if (!samples.length) return out;
  const per = samples.length / bins;
  for (let b = 0; b < bins; b += 1) {
    let max = 0;
    const end = Math.min(samples.length, Math.floor((b + 1) * per));
    for (let i = Math.floor(b * per); i < end; i += 1) {
      const a = Math.abs(samples[i]);
      if (a > max) max = a;
    }
    out[b] = Math.min(1, max);
  }
  return out;
}

/**
 * The waveform as an SVG path in a box `bins` wide and 2 high (−1…1 around
 * the middle line): a bar for each stretch, at least a hairline so silence
 * still draws the line. Peaks are shown on a decibel scale (−48 dB to full),
 * so a quiet voice is still seen.
 * @param {number[]} peaks
 */
export function wavePath(peaks) {
  return peaks.map((p, i) => {
    const db = p > 0 ? 20 * Math.log10(p) : -96;
    const h = Math.max(0.02, Math.min(1, (db + 48) / 48));
    return `M${i + 0.15} ${(1 - h).toFixed(3)}h0.7v${(2 * h).toFixed(3)}h-0.7z`;
  }).join('');
}

/**
 * Which recording the service's takes are: its number (`?recording=N` at the
 * end of each take's address, 0.1.19-beta.23 on), `rN`; from an older service,
 * when they expire to the second, `tS` (a new recording expires at least its
 * length later); '' when there are none.
 * @param {unknown} v  `GET /api/micfx/test-recording` @param {number} now  ms since 1970
 */
export function recordingId(v, now) {
  if (!isObj(v) || !Array.isArray(v.takes) || !v.takes.length) return '';
  const n = /[?&]recording=(\d+)/.exec(String(isObj(v.takes[0]) ? v.takes[0].url : ''))?.[1];
  if (n) return `r${n}`;
  return typeof v.expires_in_ms === 'number' ? `t${Math.round((now + v.expires_in_ms) / 1000)}` : '';
}

/**
 * Whether two recording ids are the same recording: the same number, or
 * (an older service's) expiring within two seconds of each other.
 * @param {string} a @param {string} b
 */
export const sameRecording = (a, b) => !!a && !!b && (a === b
  || (a[0] === 't' && b[0] === 't' && Math.abs(Number(a.slice(1)) - Number(b.slice(1))) <= 2));

/**
 * What a microphone's effects are set to, in a few words, for a take's line:
 * "Clean voice · Noise Medium · Volume +3 dB", or "Effects off".
 * @param {any} v  `GET /api/micfx` @param {string} id
 */
export function settingsWords(v, id) {
  const mic = (Array.isArray(v?.microphones) ? v.microphones : []).find((/** @type {any} */ m) => isObj(m) && m.id === id);
  if (!isObj(mic) || !isObj(mic.settings)) return '';
  if (mic.enabled !== true) return t('off');
  const noise = noiseChoices(v, id);
  const vol = volumeOf(v, 'input', mic.settings);
  const parts = [typeof mic.preset === 'string' ? presetName(v, 'input', mic.preset) : t('own')];
  parts.push(t('noise', { strength: noise.options.find((o) => o.value === noise.value)?.label ?? noise.value }));
  if (vol.auto) parts.push(t('autoVolume', { db: signedDb(vol.value) }));
  else if (vol.on && vol.value !== 0) parts.push(t('volume', { db: signedDb(vol.value) }));
  return parts.join(' · ');
}

/** A time of day, as the language on show says it. @param {number} ms */
export const clockOf = (ms) => formatDate(ms, { hour: '2-digit', minute: '2-digit' });
