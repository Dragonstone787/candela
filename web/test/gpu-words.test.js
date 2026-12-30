// What the service says about graphics cards, in the language on show (lib/gpu-words.js):
// its sentences are the ones crates/candela-daemon and candela-gputest write.
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';

import performance from '../js/i18n/de/performance.js';
import service from '../js/i18n/de/service.js';
import { gpuSaid } from '../js/lib/gpu-words.js';
import { setLanguage } from '../js/lib/i18n.js';

const german = () => setLanguage('de', { ...performance, ...service });
afterEach(() => setLanguage('en'));

test('in English every text stays as the service wrote it, and nothing is an empty text', () => {
  assert.equal(gpuSaid('Stock clocks are back after a driver reset; apply again?'), 'Stock clocks are back after a driver reset; apply again?');
  assert.equal(gpuSaid(null), '');
  assert.equal(gpuSaid(undefined), '');
});

test('fixed texts, sentences with names and numbers, and the reason inside a sentence', () => {
  german();
  /** @type {[string, string][]} */
  const texts = [
    ['Loading screens', 'Ladepausen'],
    ['Stock clocks are back after a driver reset; apply again?', 'Die Standardtakte sind zurück (Treiber-Reset). Erneut anwenden?'],
    ['the PC went down (a crash, a freeze or a power cut) within 120 s after Candela applied your GPU values at start',
      'der PC ging aus (ein Absturz, ein Einfrieren oder ein Stromausfall), innerhalb von 120 s, nachdem Candela deine GPU-Werte beim Start angewendet hatte'],
    ['the start switch is on: Candela was started with --no-gpu-apply', 'der Startschalter ist an: Candela wurde mit --no-gpu-apply gestartet'],
    ["This card's power limit is fixed at 80 W", 'Bei dieser Karte fest auf 80 W: Leistungsgrenze'],
    ['Heat stops: the GPU at 87 °C, the hot spot at 100 °C, the memory at 100 °C.', 'Hitzestopps: GPU bei 87 °C, Hotspot bei 100 °C, Speicher bei 100 °C.'],
    ['Heavy load failed: the card stopped answering: the load wasn\'t set up within 60 s', 'Fehlgeschlagen: Schwere Last: die Karte antwortete nicht mehr: the load wasn\'t set up within 60 s'],
    ['3 of 10 steps passed, then: too hot: the GPU reached 88 °C (the test stops at 87 °C)', '3 von 10 Schritten bestanden, dann: zu heiß: die GPU erreichte 88 °C (der Test hält bei 87 °C an)'],
  ];
  for (const [english, words] of texts) assert.equal(gpuSaid(english), words);
});

test('a list by its parts, several sentences, and big numbers as the language groups them', () => {
  german();
  assert.equal(gpuSaid('core clock offset +90 MHz, core clock limit 1950 MHz'), 'Kerntaktversatz +90 MHz, Kerntaktgrenze 1950 MHz');
  assert.equal(gpuSaid('Full load: the same speed, 21 W less; a game at 60 fps: 21 W less.'), 'Volllast: dasselbe Tempo, 21 W weniger; ein Spiel mit 60 fps: 21 W weniger.');
  assert.equal(gpuSaid('Crashed at 1,783 MHz, 875 mV, 72 °C, 328 W while War Thunder ran: NVIDIA Xid 79 on 01:00: the GPU has fallen off the bus'),
    'Abgestürzt bei 1.783 MHz, 875 mV, 72 °C, 328 W, während War Thunder lief: NVIDIA Xid 79 an 01:00: die GPU ist vom Bus verschwunden');
  assert.equal(gpuSaid('Crashed at 1,783 MHz, 875 mV, 72 °C, 328 W: NVIDIA Xid 79 on 01:00: the GPU has fallen off the bus'),
    'Abgestürzt bei 1.783 MHz, 875 mV, 72 °C, 328 W: NVIDIA Xid 79 an 01:00: die GPU ist vom Bus verschwunden');
  assert.equal(gpuSaid('The card crashed at 1950 MHz, 893 mV while the "Efficient" values were applied (Crashed: NVIDIA Xid 79: the GPU has fallen off the bus). Lower the core clock offset from +90 MHz to +75 MHz?'),
    'Die Karte ist bei 1950 MHz, 893 mV abgestürzt, während die Werte von „Effizient“ angewendet waren (Abgestürzt: NVIDIA Xid 79: die GPU ist vom Bus verschwunden). Senken: Kerntaktversatz von +90 MHz auf +75 MHz?');
});

test('the values on a card, short, and a pin of the plug that ended a run', () => {
  german();
  assert.equal(gpuSaid('Stock'), 'Standard');
  assert.equal(gpuSaid('+90 MHz · 2820 MHz · memory +500 MHz'), '+90 MHz · 2820 MHz · VRAM +500 MHz');
  assert.equal(gpuSaid('+90 MHz · 2820 MHz'), '+90 MHz · 2820 MHz');
  const todo = 'Fahre den PC herunter und prüfe dann, ob der Stecker ganz in der Karte steckt und das Kabel nicht direkt dahinter geknickt ist';
  const check = "Shut the PC down, then check that the plug sits all the way in at the card and that the cable isn't bent right behind it";
  assert.equal(gpuSaid(`pin 3 of the power plug carried up to 10.2 A for 5 s (it is rated for 9.5 A). ${check}`),
    `Pin 3 des Stromsteckers führte 5 s lang bis zu 10.2 A (ausgelegt für 9.5 A). ${todo}`);
  assert.equal(gpuSaid(`Not started: pin 2 of the power plug carried no current while the others carried 8.1 A. ${check}.`),
    `Nicht gestartet: Pin 2 des Stromsteckers führte keinen Strom, während die anderen 8.1 A führten. ${todo}.`);
});

test('what a search found on a card at its power limit, that it found no edge, and that a reading was missing', () => {
  german();
  /** @type {[string, string][]} */
  const texts = [
    ['At the power limit: +5 % faster; below it: +1 % faster, 65 W less; a game at 60 fps: 71 W less.',
      'An der Leistungsgrenze: +5 % schneller; darunter: +1 % schneller, 65 W weniger; ein Spiel mit 60 fps: 71 W weniger.'],
    ['"Efficient" gains nothing measurable on this card (at the power limit: the same speed; below it: the same speed, the same power).',
      '„Effizient“ bringt auf dieser Karte nichts Messbares (an der Leistungsgrenze: dasselbe Tempo; darunter: dasselbe Tempo, dieselbe Leistungsaufnahme).'],
    ["The search stopped at core clock offset +570 MHz, where its voltage was 15 % below stock's, with nothing failed: this card's edge wasn't found, so the result stays well short of that value.",
      'Die Suche hielt bei Kerntaktversatz +570 MHz an, wo die Spannung 15 % unter Standard lag, ohne dass etwas fehlschlug: Die Grenze dieser Karte wurde nicht gefunden, deshalb bleibt das Ergebnis deutlich unter diesem Wert.'],
    ['The short checks passed up to core clock offset +540 MHz, but a game runs for hours: the result uses at most 10 % less voltage than stock.',
      'Die kurzen Prüfungen bestand die Karte bis Kerntaktversatz +540 MHz, ein Spiel läuft aber stundenlang: Das Ergebnis nutzt höchstens 10 % weniger Spannung als Standard.'],
    ["the card's power plug's currents couldn't be read for 10 s, and a search needs it",
      '10 s lang fehlte ein Messwert der Karte, den eine Suche braucht: Ströme des Stromsteckers'],
    ["Not started: the card's power and temperature can't be read now, and a search needs its power, clock and temperature",
      'Nicht gestartet, weil Messwerte der Karte fehlen: Leistung und Temperatur. Eine Suche braucht Leistung, Takt und Temperatur'],
  ];
  for (const [english, words] of texts) assert.equal(gpuSaid(english), words);
});

test('a text no message knows stays in English, numbers and all', () => {
  german();
  assert.equal(gpuSaid('A newer service says 1,234 things, in its own words.'), 'A newer service says 1,234 things, in its own words.');
});
