import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ACCEPT, ownSound, plays, soundFile, soundList, withSound } from '../js/lib/sounds.js';
import { acceptText, fileFits, parseAccept, typeFits } from '../js/lib/accept.js';

const RATE = 1000;
/** `seconds` of a tone. */
const tone = (seconds, level = 0.5) => Float32Array.from({ length: seconds * RATE }, (_, i) => level * Math.sin(i));
/** Sounds one after the other. */
const join = (...parts) => Float32Array.from(parts.flatMap((p) => [...p]));
const silence = (seconds) => new Float32Array(seconds * RATE);

/** The WAV file's facts and samples. */
function read(wav) {
  const v = new DataView(wav.buffer);
  const text = (at) => String.fromCharCode(...wav.slice(at, at + 4));
  assert.deepEqual([text(0), text(8), text(12), text(36)], ['RIFF', 'WAVE', 'fmt ', 'data']);
  assert.equal(v.getUint32(4, true), wav.length - 8);
  assert.equal(v.getUint32(16, true), 16);
  assert.equal(v.getUint16(20, true), 1, 'PCM');
  const channels = v.getUint16(22, true);
  const rate = v.getUint32(24, true);
  assert.equal(v.getUint16(34, true), 16, 'bits');
  assert.equal(v.getUint16(32, true), channels * 2, 'bytes a frame');
  assert.equal(v.getUint32(28, true), rate * channels * 2, 'bytes a second');
  assert.equal(v.getUint32(40, true), wav.length - 44);
  return { channels, rate, samples: new Int16Array(wav.buffer, 44) };
}

test('a decoded sound becomes a 16-bit WAV file, left and right in turn', () => {
  const left = tone(0.2);
  const right = tone(0.2, -0.25);
  const made = soundFile([left, right], RATE, 15);
  const { channels, rate, samples } = read(made.wav);
  assert.deepEqual([channels, rate, samples.length], [2, RATE, 400]);
  assert.equal(made.cut, false);
  assert.equal(made.seconds, 0.2);
  assert.equal(samples[2], Math.round(left[1] * 32767));
  assert.equal(samples[3], Math.round(right[1] * 32767));
});

test('the silence around it goes, whatever it is by: none, hiss or a gap in one channel', () => {
  const hiss = Float32Array.from({ length: 2 * RATE }, (_, i) => (i % 2 ? 1 : -1) * 0.001);
  const made = soundFile([join(silence(1), hiss, tone(0.5), silence(3))], RATE, 15);
  // 10 ms are kept before it and 50 ms after.
  assert.ok(Math.abs(made.seconds - 0.56) < 0.005, String(made.seconds));
  // What one channel has counts.
  const both = soundFile([join(tone(1), silence(1)), join(silence(1), tone(1))], RATE, 15);
  assert.equal(both.seconds, 2);
  // Of a quiet sound its quiet parts stay.
  const quiet = soundFile([join(tone(0.5, 0.01), tone(0.5, 0.001))], RATE, 15);
  assert.equal(quiet.seconds, 1);
});

test('nothing to hear gives no file', () => {
  assert.equal(soundFile([silence(2)], RATE, 15), null);
  assert.equal(soundFile([tone(2, 0.0001)], RATE, 15), null);
  assert.equal(soundFile([new Float32Array(0)], RATE, 15), null);
  assert.equal(soundFile([], RATE, 15), null);
  assert.equal(soundFile([Float32Array.of(NaN, NaN)], RATE, 15), null);
});

test('of a long one the first seconds are used, fading out at the end', () => {
  const made = soundFile([Float32Array.from({ length: 20 * RATE }, () => 0.5)], RATE, 15);
  const { samples } = read(made.wav);
  assert.equal(made.cut, true);
  assert.equal(made.seconds, 15);
  assert.equal(samples.length, 15 * RATE);
  assert.equal(samples[14.4 * RATE], 16384, 'as it was until the fade');
  assert.ok(Math.abs(samples[14.75 * RATE] - 8192) <= 1, 'half way down');
  assert.ok(samples.at(-1) < 40, 'silent at the end');
  // Silence after the end isn't cut off sound.
  const short = soundFile([join(tone(14.99), silence(10))], RATE, 15);
  assert.equal(short.cut, false);
  assert.equal(short.seconds, 15);
});

test('one louder than full scale gets quieter as a whole', () => {
  const { samples } = read(soundFile([Float32Array.of(0.5, 2, -2, 1)], RATE, 15).wav);
  assert.deepEqual([...samples], [8192, 32767, -32767, 16384]);
});

test('the list, also from a service that says less', () => {
  const none = soundList(null);
  assert.deepEqual([none.supported, none.built_in, none.own, none.limits.max_seconds], [false, [], [], 15]);
  const list = soundList({
    supported: true, built_in: [{ id: 'ariel', name: 'Ariel', seconds: 1 }, 'x'], limits: { max_seconds: 10 },
    own: [{ id: '00aa', name: 'Horn', seconds: 1, bytes: 2 }],
  });
  assert.equal(list.built_in.length, 1);
  assert.equal(list.limits.max_seconds, 10);
  assert.equal(ownSound(list, '00aa').name, 'Horn');
  assert.deepEqual(['ariel', '00aa', 'windows', 'none', 'ffff'].map((id) => plays(list, id)), [true, true, false, false, false]);
  const more = withSound(withSound(list.own, { id: '01', name: 'Bell' }), { id: '02', name: 'zap' });
  assert.deepEqual(more.map((s) => s.name), ['Bell', 'Horn', 'zap']);
  assert.deepEqual(withSound(more, { id: '01', name: 'Whistle' }).map((s) => s.name), ['Horn', 'Whistle', 'zap']);
});

test('a file field takes sound files by type or by name', () => {
  const accept = parseAccept(ACCEPT);
  assert.ok(fileFits({ name: 'a.bin', type: 'audio/x-something' }, accept));
  assert.ok(fileFits({ name: 'Voice.OPUS', type: '' }, accept));
  assert.ok(!fileFits({ name: 'a.png', type: 'image/png' }, accept));
  assert.equal(typeFits('audio/mpeg', accept), true);
  assert.equal(typeFits('image/png', accept), false);
  assert.equal(acceptText(accept), 'audio');
});
