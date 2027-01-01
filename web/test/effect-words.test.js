// The lighting editor's words (lib/effect-words.js) and its undo history
// (lib/edit-history.js): speeds as Calm or Fast, directions as arrows, colours
// and events by name, a layer and a reaction in one line; steps that merge
// while a slider is dragged.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  colourName, directionOf, directionWords, eventWords, layerLine, optionLabel, reactionLine, ruleWords, secondsOf,
  speedAt, speedPos, speedTop, speedWord,
} from '../js/lib/effect-words.js';
import { editHistory } from '../js/lib/edit-history.js';

test('a speed reads as a word, and the slider gives the slow speeds most of its length', () => {
  assert.equal(speedTop({ min: -2, max: 2 }), 2);
  assert.equal(speedWord(0, 2), 'Still');
  assert.equal(speedWord(0.15, 2), 'Calm', 'the demo rainbow');
  assert.equal(speedWord(-0.15, 2), 'Calm', 'reversed, as fast');
  assert.equal(speedWord(2, 2), 'Very fast');
  assert.ok(speedPos(0.15, 2) > 0.25 && speedPos(0.15, 2) < 0.3, 'a quarter of the way along, not 7 %');
  assert.equal(speedAt(speedPos(0.5, 2), 2), 0.5, 'and back');
  assert.equal(speedAt(0.5, 2, true), -0.5);
  assert.equal(speedAt(0, 2, true), 0, 'still is never -0');
});

test('directions are arrows; other angles stay a number', () => {
  assert.equal(directionOf(0)?.arrow, '→');
  assert.equal(directionOf(360)?.arrow, '→');
  assert.equal(directionOf(90)?.label, 'Top to bottom');
  assert.equal(directionOf(-90)?.arrow, '↑');
  assert.equal(directionOf(45), null);
  assert.equal(directionWords(45), '45°');
  assert.equal(secondsOf(2000), 2);
  assert.equal(secondsOf(450), 0.45);
  assert.equal(optionLabel({ options: ['fill', 'color'], option_labels: ['Fill', 'Colour'] }, 'color'), 'Colour');
  assert.equal(optionLabel({ options: ['left_to_right'] }, 'left_to_right'), 'Left to right');
});

test('colours have names', () => {
  assert.equal(colourName('#ffbe00'), 'amber');
  assert.equal(colourName('#ff0000'), 'red');
  assert.equal(colourName('#00c8ff'), 'cyan');
  assert.equal(colourName('#3d5afe'), 'blue');
  assert.equal(colourName('#ffffff'), 'white');
  assert.equal(colourName('#000000'), 'black');
  assert.equal(colourName('not a colour'), '');
});

test('events read as what happens, never as their ids', () => {
  const ctx = {
    sources: [{ id: 'wt', name: 'War Thunder', events: [{ name: 'hit', description: 'Hit' }, { name: 'kill', description: 'Kill' }] }],
    rules: [{ event: 'gpu_hot', signal: 'gpu.temp', above: 80 }],
    signalName: (/** @type {string} */ n) => (n === 'gpu.temp' ? 'GPU temperature' : n),
    unitOf: () => '°C',
  };
  assert.deepEqual(eventWords('wt.hit', ctx), { text: 'War Thunder: hit', kind: 'game', source: 'War Thunder' });
  assert.equal(eventWords('wt.*', ctx).text, 'Any War Thunder event');
  assert.equal(eventWords('wt.overspeed', { sources: [{ id: 'wt', name: 'War Thunder', events: [] }] }).text, 'War Thunder: too fast for the aircraft');
  assert.deepEqual(eventWords('gpu_hot', ctx), { text: 'GPU temperature over 80 °C', kind: 'sensor' });
  assert.equal(eventWords('*').text, 'Any event');
  assert.equal(eventWords('key_press').text, 'Key press');
  assert.equal(eventWords('').text, 'No event chosen');
  assert.equal(eventWords('on_beat', { rules: [{ event: 'on_beat', signal: 'audio.beat', above: 0.5 }] }).text, 'On the beat');
  assert.equal(ruleWords({ event: 'music_starts', signal: 'audio.level', above: 0.15 }), 'When the music starts');
  assert.equal(ruleWords({ event: 'x', signal: 'gpu.temp', below: 30 }, ctx), 'GPU temperature under 30 °C');
  assert.equal(ruleWords({ event: 'x', signal: 'gpu.temp', above: 50, below: 50 }, ctx), 'GPU temperature crosses 50 °C');
});

test('a layer and a reaction in one line, in words', () => {
  const music = { effect: { type: 'audio' }, blend: 'screen', opacity: 0.8, devices: ['virtual:keyboard'] };
  assert.equal(layerLine(music, { effectName: 'Audio', deviceName: () => 'Q6 HE 8K' }), 'Audio · Screen blend · 80 % · Q6 HE 8K');
  assert.equal(layerLine({ effect: { type: 'rainbow_wave' }, devices: null }, { effectName: 'Rainbow wave', total: 8 }), 'Rainbow wave · All 8 devices');
  assert.equal(layerLine({ effect: { type: 'solid' }, devices: ['a', 'b'] }, { effectName: 'Solid colour' }), 'Solid colour · 2 devices');
  assert.equal(reactionLine({ effect: { type: 'ripple', color: '#ffbe00' } }, 'Ripple'), 'Ripple, amber');
  assert.equal(reactionLine({ effect: { type: 'flash', color: '#ff0000' }, hold: 'wt.flag' }, 'Flash'), 'Flash, red · while wt.flag is on');
  // Its own event's state: in words.
  assert.equal(reactionLine({ event: 'wt.overspeed', effect: { type: 'flash', color: '#ff0000' }, hold: 'wt.overspeed' }, 'Flash'), 'Flash, red · while it lasts');
  assert.equal(reactionLine({ event: 'gpu_hot', effect: { type: 'solid', color: '#ffb000' }, hold: 'gpu_hot' }, 'Steady colour', 'gpu_hot'), 'Steady colour, amber · while it lasts');
  assert.equal(reactionLine({ event: 'x.a', effect: { type: 'solid', color: '#ffb000' }, hold: 'x.a' }, 'Steady colour', 'x.b'), 'Steady colour, amber · while x.a is on');
  assert.equal(reactionLine({ effect: { type: 'flash', color: '#ff0000' }, hold: '' }, 'Flash'), 'Flash, red', 'no signal named yet');
});

test('undo and redo: quick changes and a held pointer make one step', () => {
  let t = 0;
  const hist = /** @type {ReturnType<typeof editHistory<number>>} */ (editHistory({ mergeMs: 500, now: () => t }));
  hist.reset('a', 0);
  assert.equal(hist.canUndo, false);
  t = 1000; hist.record('b', 1);
  t = 1100; hist.record('c', 1);
  t = 1200; hist.record('d', 1);
  assert.equal(hist.depth, 1, 'three quick changes: one step');
  t = 3000; hist.record('e', 2);
  assert.equal(hist.depth, 2);
  // A slider held for longer than the merge window: still one step.
  hist.hold(true);
  t = 5000; hist.record('f', 3);
  t = 9000; hist.record('g', 3);
  hist.hold(false);
  assert.equal(hist.depth, 3);
  assert.equal(hist.undo()?.state, 'e');
  assert.equal(hist.undo()?.state, 'd');
  assert.equal(hist.canRedo, true);
  assert.equal(hist.redo()?.state, 'e');
  // A change after an undo drops what could be redone, and starts a step of its own.
  t = 9100; hist.record('x', 4);
  assert.equal(hist.canRedo, false);
  assert.equal(hist.undo()?.state, 'e');
  assert.equal(hist.undo()?.state, 'd');
  assert.equal(hist.undo()?.state, 'a');
  assert.equal(hist.undo(), null);
  // The same state again is no step.
  hist.reset('s', 0);
  hist.record('s', 1);
  assert.equal(hist.canUndo, false);
});

test('a change made elsewhere is a step of its own: Undo after the next one takes back only that one', () => {
  let t = 0;
  const hist = /** @type {ReturnType<typeof editHistory<number>>} */ (editHistory({ mergeMs: 500, now: () => t }));
  hist.reset('a', 0);
  t = 100; hist.record('a moved', 0);
  t = 150; assert.equal(hist.outside('b', 0), true, 'another layout applied, at once');
  t = 200; hist.record('b nudged', 0);
  assert.equal(hist.undo()?.state, 'b', 'the layout as it was applied, not the one before it');
  assert.equal(hist.undo()?.state, 'a moved');
  // Nothing new from elsewhere: no step, and quick changes still join.
  hist.reset('c', 0);
  assert.equal(hist.outside('c', 0), false);
  t = 1000; hist.record('d', 0);
  t = 1100; hist.record('e', 0);
  assert.equal(hist.depth, 1);
});
