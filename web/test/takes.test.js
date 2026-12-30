// The test recording's takes as the Audio page keeps and draws them (lib/takes.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { parseWav, peaksOf, recordingId, sameRecording, settingsWords, wavePath } from '../js/lib/takes.js';

/**
 * A WAV file as the service writes a take: 16-bit PCM, one channel.
 * @param {number[]} samples @param {number} [rate] @param {{ bits?: number, format?: number, extra?: boolean }} [o]
 */
function wav(samples, rate = 48000, { bits = 16, format = 1, extra = false } = {}) {
  const width = bits / 8;
  const data = samples.length * width;
  const extraLen = extra ? 12 : 0;
  const buf = new ArrayBuffer(44 + extraLen + data);
  const d = new DataView(buf);
  const put = (/** @type {number} */ at, /** @type {string} */ s) => { for (let i = 0; i < 4; i++) d.setUint8(at + i, s.charCodeAt(i)); };
  put(0, 'RIFF'); d.setUint32(4, 36 + extraLen + data, true); put(8, 'WAVE');
  let at = 12;
  if (extra) { put(at, 'LIST'); d.setUint32(at + 4, 4, true); put(at + 8, 'INFO'); at += 12; }
  put(at, 'fmt '); d.setUint32(at + 4, 16, true); d.setUint16(at + 8, format, true); d.setUint16(at + 10, 1, true);
  d.setUint32(at + 12, rate, true); d.setUint32(at + 16, rate * width, true); d.setUint16(at + 20, width, true); d.setUint16(at + 22, bits, true);
  put(at + 24, 'data'); d.setUint32(at + 28, data, true);
  samples.forEach((x, i) => {
    if (bits === 16) d.setInt16(at + 32 + i * 2, Math.round(x * 32767), true);
    else if (bits === 32) d.setFloat32(at + 32 + i * 4, x, true);
    else d.setUint8(at + 32 + i, Math.round((x + 1) * 127.5));
  });
  return buf;
}

test('a take’s WAV file is read into samples: 16-bit or float, other chunks skipped; anything else is not read', () => {
  const pcm = parseWav(wav([0, 0.5, -0.5, 1]));
  assert.equal(pcm?.rate, 48000);
  assert.deepEqual([...(pcm?.samples ?? [])].map((x) => Math.round(x * 1000) / 1000), [0, 0.5, -0.5, 1]);
  assert.equal(parseWav(wav([0.25], 44100, { extra: true }))?.rate, 44100, 'a chunk before fmt is skipped');
  assert.deepEqual([...(parseWav(wav([0.25, -1], 48000, { bits: 32, format: 3 }))?.samples ?? [])], [0.25, -1]);
  assert.equal(parseWav(wav([0.25], 48000, { bits: 8 })), null, '8-bit is not what the service writes');
  assert.equal(parseWav(new ArrayBuffer(10)), null);
  assert.equal(parseWav(new TextEncoder().encode('{"error":"no such take"}…………………………………………').buffer), null);
});

test('the waveform: the loudest sample of each stretch, drawn on a decibel scale with a hairline for silence', () => {
  const samples = new Float32Array(1000);
  samples[10] = 0.5;
  samples[990] = -1;
  const peaks = peaksOf(samples, 10);
  assert.deepEqual(peaks, [0.5, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
  assert.deepEqual(peaksOf(new Float32Array(0), 4), [0, 0, 0, 0]);
  const path = wavePath([1, 0]);
  assert.equal(path, 'M0.15 0.000h0.7v2.000h-0.7zM1.15 0.980h0.7v0.040h-0.7z', 'full scale fills the height; silence a hairline');
});

test('a recording is known by its number in its takes’ address; from an older service by when it expires, give or take two seconds; one without takes is none', () => {
  const numbered = (/** @type {number} */ n) => ({ takes: [{ id: 'effects', url: `/api/micfx/test-recording/effects.wav?recording=${n}` }], expires_in_ms: 598000 });
  assert.equal(recordingId(numbered(3), 0), 'r3');
  assert.equal(sameRecording(recordingId(numbered(3), 0), recordingId(numbered(3), 5000)), true);
  assert.equal(sameRecording('r3', 'r4'), false, 'the next one, however soon');
  const v = { takes: [{ id: 'effects', url: '/api/micfx/test-recording/effects.wav' }], expires_in_ms: 598000 };
  const a = recordingId(v, 1_000_000);
  const b = recordingId({ ...v, expires_in_ms: 596800 }, 1_001_300);
  assert.equal(sameRecording(a, b), true);
  assert.equal(sameRecording(a, recordingId({ ...v, expires_in_ms: 600000 }, 1_010_000)), false, 'a new recording expires later');
  assert.equal(recordingId({ takes: [], expires_in_ms: 1 }, 0), '');
  assert.equal(sameRecording('', ''), false);
});

test('what the effects were set to, in a few words, for a take', () => {
  const v = {
    presets: [{ id: 'clean_voice', name: 'Clean voice' }],
    noise_strengths: [{ id: 'off', name: 'Off' }, { id: 'medium', name: 'Medium' }],
    microphones: [
      { id: 'a', enabled: true, preset: 'clean_voice', noise_strength: 'medium', settings: { input_gain: { on: true, db: 0 }, noise: { mode: 'strong' } } },
      { id: 'b', enabled: true, preset: null, noise_strength: 'off', settings: { input_gain: { on: true, db: 6 }, noise: { mode: 'off' } } },
      { id: 'c', enabled: false, preset: null, settings: {} },
      { id: 'd', enabled: true, preset: null, noise_strength: 'off', settings: { input_gain: { on: true, db: 0, auto: true, target_db: -18 } } },
    ],
  };
  assert.equal(settingsWords(v, 'a'), 'Clean voice · Noise Medium');
  assert.equal(settingsWords(v, 'b'), 'Own settings · Noise Off · Volume +6 dB');
  assert.equal(settingsWords(v, 'c'), 'Effects off');
  assert.equal(settingsWords(v, 'd'), 'Own settings · Noise Off · Auto volume −18 dB');
  assert.equal(settingsWords(v, 'x'), '');
});
