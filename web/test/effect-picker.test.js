// What picking an effect or a style of it does to a layer (lib/effect-words.js):
// the effect picker's choices are an effect and a style; picking the ones in use
// changes nothing, another effect starts as the picker shows it, another style
// changes only what styles set. And the picker's words and search.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  DEFAULT_STYLE, effectHint, effectWords, fxCategory, layerNameAfter, matchEffect, pickedEffect, styledEffect, styleOf, stylesOf,
} from '../js/lib/effect-words.js';

const WAVE = {
  kind: 'rainbow_wave', name: 'Rainbow wave',
  example: { type: 'rainbow_wave', angle: 0, flow: 0, palette: 'rainbow', scale: 1, shape: 'straight', softness: 1, speed: 0.25 },
  params: [{ key: 'palette', kind: 'palette' }, { key: 'speed', kind: 'number' }, { key: 'shape', kind: 'choice', options: ['straight', 'spiral', 'radial'] }],
};
const FIRE = { kind: 'fire', name: 'Fire', example: { type: 'fire', intensity: 1, palette: 'fire', speed: 1 }, params: [{ key: 'palette', kind: 'palette' }, { key: 'speed', kind: 'number' }] };
const AMBIENCE = {
  kind: 'screen_ambience', name: 'Screen ambience', example: { type: 'screen_ambience', screen: 0, depth: 0.12 },
  params: [{ key: 'screen', kind: 'monitor' }, { key: 'depth', kind: 'number' }],
};
const AUDIO = { kind: 'audio', name: 'Audio', example: { type: 'audio', mode: 'spectrum' }, params: [{ key: 'source', kind: 'audio_source' }] };
const GAUGE = { kind: 'gauge', name: 'Gauge', example: { type: 'gauge' }, params: [{ key: 'value', kind: 'bindable', label: 'Value' }] };

test('an effect has its styles inside it, the default first; most have only the default', () => {
  assert.deepEqual(stylesOf('rainbow_wave').map((s) => s.name), ['Default', 'Watercolour']);
  assert.deepEqual(stylesOf('fire'), []);
  assert.equal(styleOf(WAVE.example), DEFAULT_STYLE);
  const water = styledEffect(WAVE, 'watercolour');
  assert.equal(styleOf(water), 'watercolour');
  assert.equal(water.palette, 'pastel');
  assert.equal(water.shape, 'straight', 'the rest from the example');
  assert.equal(styleOf({ ...water, speed: 0.3 }), 'watercolour', 'a changed speed keeps it in the style');
  assert.equal(styleOf({ ...water, palette: 'ocean' }), DEFAULT_STYLE, 'another palette takes it out');
  assert.equal(effectWords(water, WAVE), 'Rainbow wave in Watercolour');
  assert.equal(effectWords(WAVE.example, WAVE), 'Rainbow wave');
});

test('a sweep with a tail is a Comet, one that goes there and back a Scanner, each by its own name', () => {
  const sweep = { kind: 'sweep', name: 'Sweep', example: { type: 'sweep', color: '#00c8ff', speed: 0.3, width: 0.15, tail: 0, bounce: false, angle: 0 }, params: [{ key: 'color', kind: 'color' }] };
  assert.deepEqual(stylesOf('sweep').map((s) => s.name), ['Default', 'Comet', 'Scanner']);
  const comet = styledEffect(sweep, 'comet'), scanner = styledEffect(sweep, 'scanner');
  assert.deepEqual([styleOf(sweep.example), styleOf(comet), styleOf(scanner)], [DEFAULT_STYLE, 'comet', 'scanner']);
  assert.equal(comet.tail, 0.5);
  assert.deepEqual([sweep.example, comet, scanner].map((e) => effectWords(e, sweep)), ['Sweep', 'Comet', 'Scanner']);
  // Back to the default: the tail and the way back go, the colour stays.
  const plain = pickedEffect({ ...scanner, color: '#ff0000' }, sweep, sweep, DEFAULT_STYLE);
  assert.deepEqual(plain, { ...sweep.example, color: '#ff0000' });
  assert.equal(layerNameAfter('Sweep', sweep, sweep, 'comet'), 'Comet');
});

test('picking the effect and style in use changes nothing', () => {
  assert.equal(pickedEffect(WAVE.example, WAVE, WAVE, DEFAULT_STYLE), null);
  const water = { ...styledEffect(WAVE, 'watercolour'), shape: 'spiral' };
  assert.equal(pickedEffect(water, WAVE, WAVE, 'watercolour'), null, 'the style in use: its settings stay as they are');
  // A Rainbow wave in Ocean is in the default style: picking Default keeps the ocean.
  assert.equal(pickedEffect({ ...WAVE.example, palette: 'ocean' }, WAVE, WAVE, DEFAULT_STYLE), null);
});

test('another style of the same effect sets what styles set, the rest stays', () => {
  const spiral = { ...WAVE.example, shape: 'spiral', angle: 90 };
  const water = pickedEffect(spiral, WAVE, WAVE, 'watercolour');
  assert.ok(water);
  assert.equal(water.palette, 'pastel');
  assert.equal(water.flow, 0.5);
  assert.equal(water.shape, 'spiral', 'the shape stays');
  assert.equal(water.angle, 90, 'the direction stays');
  // The owner's case: a Watercolour wave back to Rainbow wave's default.
  const back = pickedEffect(water, WAVE, WAVE, DEFAULT_STYLE);
  assert.ok(back);
  assert.equal(back.palette, 'rainbow');
  assert.equal(back.flow, 0);
  assert.equal(back.speed, 0.25);
  assert.equal(back.shape, 'spiral');
});

test('another effect starts as the picker shows it; only where it takes its picture or sound from stays', () => {
  const water = styledEffect(WAVE, 'watercolour');
  const fire = pickedEffect(water, WAVE, FIRE);
  assert.deepEqual(fire, FIRE.example, 'no pastel fire: the palette is the effect’s own');
  const wave = pickedEffect(fire, FIRE, WAVE);
  assert.deepEqual(wave, WAVE.example, 'Rainbow wave as it comes, not with the fire palette');
  assert.equal(styleOf(/** @type {any} */ (wave)), DEFAULT_STYLE);
  const again = pickedEffect(fire, FIRE, WAVE, 'watercolour');
  assert.equal(again?.palette, 'pastel', 'picked in a style');
  // The monitor a screen effect reads stays with it.
  const amb = { type: 'screen_ambience', screen: 2, screen_id: 'DEL-1', depth: 0.3 };
  const other = { ...AMBIENCE, kind: 'screen_glow', example: { type: 'screen_glow', screen: 0 } };
  const moved = pickedEffect(amb, AMBIENCE, other);
  assert.equal(moved?.screen, 2);
  assert.equal(moved?.screen_id, 'DEL-1');
  assert.equal(moved?.depth, undefined, 'how it looks does not come along');
  // The sound source of an Audio layer does too, to an effect with one.
  const mic = pickedEffect({ type: 'audio', source: { kind: 'mic' } }, AUDIO, { ...AUDIO, kind: 'audio2', example: { type: 'audio2' } });
  assert.deepEqual(mic?.source, { kind: 'mic' });
  assert.equal(pickedEffect(WAVE.example, WAVE, null), null, 'an effect the catalogue lacks changes nothing');
});

test('a layer named after its effect or a style follows the new one; its own name stays', () => {
  assert.equal(layerNameAfter('Rainbow wave', WAVE, WAVE, 'watercolour'), 'Watercolour wave');
  assert.equal(layerNameAfter('Watercolour wave', WAVE, FIRE), 'Fire');
  assert.equal(layerNameAfter('Watercolour wave', WAVE, WAVE, DEFAULT_STYLE), 'Rainbow wave');
  assert.equal(layerNameAfter('', null, WAVE), 'Rainbow wave');
  assert.equal(layerNameAfter(undefined, null, WAVE, 'watercolour'), 'Watercolour wave');
  assert.equal(layerNameAfter('Desk glow', WAVE, FIRE), 'Desk glow');
});

test('the picker’s words: categories and what an effect needs', () => {
  assert.equal(fxCategory('rainbow_wave'), 'motion');
  assert.equal(fxCategory('audio'), 'sound');
  assert.equal(fxCategory('new_thing'), 'other');
  assert.equal(effectHint(GAUGE), 'Uses a sensor');
  assert.equal(effectHint(AUDIO), 'Light up with music');
  assert.equal(effectHint(AMBIENCE), 'Match the screen');
  assert.equal(effectHint(FIRE), '');
});

test('search finds a name first, then a style, then the other words', () => {
  const wave = { name: 'Rainbow wave', words: 'colours flowing', styles: stylesOf('rainbow_wave') };
  assert.deepEqual(matchEffect('rain', wave), { rank: 0, style: null });
  assert.deepEqual(matchEffect('wave', wave), { rank: 1, style: null });
  assert.deepEqual(matchEffect('watercol', wave), { rank: 2, style: 'watercolour' });
  assert.deepEqual(matchEffect('flowing', wave), { rank: 3, style: null });
  assert.deepEqual(matchEffect('default', wave), { rank: -1, style: null }, 'the default style is no search word');
  assert.deepEqual(matchEffect('fire', wave), { rank: -1, style: null });
  // "watercolour" finds the Watercolour effect before Rainbow wave's style.
  assert.ok(matchEffect('watercolour', { name: 'Watercolour' }).rank < matchEffect('watercolour', wave).rank);
});
