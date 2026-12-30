// What the Audio page says in another language: the sentences its lib/ modules
// make, with the German words the website loads (js/i18n/de), and that the
// words are read when they are shown, not once as a module loads.
import { afterEach, beforeEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { addMessages, setLanguage } from '../js/lib/i18n.js';
import { clippingText, GATE_MODES, noiseChoices, signedDb, stagesOf } from '../js/lib/micfx.js';
import { noiseState } from '../js/lib/audio-apps.js';
import { bandText } from '../js/lib/eq.js';
import { soundStatus } from '../js/lib/service.js';
import audio from '../js/i18n/de/audio.js';
import shell from '../js/i18n/de/shell.js';

const german = () => { setLanguage('de', audio); addMessages(shell); };

beforeEach(german);
afterEach(() => setLanguage('en'));

const titles = () => stagesOf('input', { gate: {}, low_cut: {}, compressor: {} }, {}).map((s) => s.title);

test('the stages of a microphone’s effects and their choices follow the language', () => {
  assert.deepEqual(titles().filter((t) => ['Low-Cut', 'Noise-Gate', 'Kompressor'].includes(t)), ['Low-Cut', 'Noise-Gate', 'Kompressor']);
  assert.deepEqual(GATE_MODES.map((m) => m.label), ['Stimme', 'Pegel']);
  setLanguage('en');
  assert.deepEqual(titles().filter((t) => ['Low cut', 'Noise gate', 'Compressor'].includes(t)), ['Low cut', 'Noise gate', 'Compressor']);
  assert.deepEqual(GATE_MODES.map((m) => m.label), ['Voice', 'Level']);
});

test('the strengths the service names are said in the language, one it adds as it names it', () => {
  const v = {
    noise_strengths: [{ id: 'off', name: 'Off' }, { id: 'high', name: 'High' }, { id: 'extreme', name: 'Extreme' }],
    microphones: [{ id: 'm', noise_strength: 'high', settings: {} }],
  };
  assert.deepEqual(noiseChoices(v, 'm').options.map((o) => o.label), ['Aus', 'Hoch', 'Extreme']);
});

test('numbers and sentences are the language’s', () => {
  assert.equal(signedDb(-2.5), '−2,5 dB');
  assert.match(bandText({ type: 'peak', hz: 1000, gain_db: 2.5, q: 1 }), /2,5 dB/);
  assert.match(clippingText(), /^Dein Mikrofon übersteuert/);
  assert.equal(noiseState(undefined, false).short, 'Aus.');
  const off = { settings: { enabled: false } };
  const de = soundStatus(off);
  setLanguage('en');
  assert.equal(de.capture.text, 'Aus.');
  assert.equal(soundStatus(off).capture.text, 'Off.');
});
