// The step-by-step channel setup of "Detect connected devices" (lib/guided-setup.js):
// what it lights at each step and what the user's answers make of it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  answer, countAnswer, countFrom, countLeft, deviceColor, dimmed, endAnswer, entriesLeds, firstLeds, fits, foundText, goOn, lights,
  nothingMore, room, setLeds, setupEntries, startCount, startGuide, suggestions, tryKind, undo,
} from '../js/lib/guided-setup.js';

// Section 9.1's devices, as the channel setup's layouts list them.
const LL = { id: 'corsair.ll120', name: 'LL RGB fan', leds: 16 };
const QL = { id: 'corsair.ql120', name: 'QL RGB fan', leds: 34 };
const HD = { id: 'corsair.hd120', name: 'HD RGB fan', leds: 12 };
const STRIP = { id: 'corsair.strip', name: 'RGB LED strip', leds: 10 };
const EIGHT = { id: 'corsair.sp_elite', name: 'SP RGB ELITE', leds: 8 };
const ML = { id: 'corsair.ml_pro', name: 'ML PRO RGB fan', leds: 4 };
const KINDS = [QL, LL, HD, STRIP, EIGHT, ML];

/** The user's answer to a check, from the real chain: what lights is LEDs `at .. at + n` with the last one white. */
function look(chain, at, n) {
  // The device the check starts on, and its LEDs.
  let start = 0;
  for (const leds of chain) {
    if (start === at) return n === leds ? 'matches' : n > leds ? 'too_many' : 'too_few';
    start += leds;
  }
  return 'too_many';
}

test('a channel is found device by device from the controller outwards, then checked for more', () => {
  // Channel 2 of a Lighting Node Pro: its LEDs start at LED 40 of the device.
  const base = 40;
  let g = startGuide(204);
  assert.equal(g.step, 'pick');
  assert.deepEqual(lights(g, base), { ranges: [], fill: '#000000' }, 'nothing lit yet');

  g = tryKind(g, LL);
  assert.equal(g.step, 'check');
  // Exactly its 16 LEDs: 15 in the first device's colour, the 16th white.
  assert.deepEqual(lights(g, base).ranges, [
    { start: 40, count: 15, color: dimmed(deviceColor(0), 16) },
    { start: 55, count: 1, color: dimmed('#ffffff', 16) },
  ]);
  g = answer(g, 'matches');
  assert.equal(g.step, 'pick');
  assert.equal(g.at, 16);
  // Another of the same comes first.
  assert.deepEqual(suggestions(g, KINDS).likely, [LL]);
  // While picking, what was found shows in its colours.
  assert.deepEqual(lights(g, base).ranges, [{ start: 40, count: 16, color: dimmed(deviceColor(0), 16) }]);

  g = answer(tryKind(g, LL), 'matches');
  g = tryKind(g, STRIP);
  assert.deepEqual(lights(g, base).ranges, [
    { start: 72, count: 9, color: dimmed(deviceColor(2), 10) },
    { start: 81, count: 1, color: dimmed('#ffffff', 10) },
  ], 'the third device, after two fans of 16');
  g = answer(g, 'matches');
  assert.deepEqual(g.found, [
    { id: LL.id, name: LL.name, leds: 16, count: 2 },
    { id: STRIP.id, name: STRIP.name, leds: 10, count: 1 },
  ]);

  // Nothing more: everything after the strip lights white.
  g = nothingMore(g);
  assert.equal(g.step, 'end');
  assert.deepEqual(lights(g, base).ranges, [{ start: 82, count: 162, color: dimmed('#ffffff', 162) }]);
  // Something lit after all: back to naming it.
  const more = endAnswer(g, 'something');
  assert.equal(more.step, 'pick');
  assert.equal(more.more, true);
  g = endAnswer(g, 'nothing');
  assert.equal(g.step, 'done');
  // Done: each device in its colour, its first LED white, as Check devices shows them.
  assert.deepEqual(lights(g, base).ranges, [
    { start: 40, count: 16, color: dimmed(deviceColor(0), 42) }, { start: 40, count: 1, color: dimmed('#ffffff', 42) },
    { start: 56, count: 16, color: dimmed(deviceColor(1), 42) }, { start: 56, count: 1, color: dimmed('#ffffff', 42) },
    { start: 72, count: 10, color: dimmed(deviceColor(2), 42) }, { start: 72, count: 1, color: dimmed('#ffffff', 42) },
  ]);
  assert.deepEqual(setupEntries(g.found), [{ component: LL.id, count: 2 }, { component: STRIP.id, count: 1 }]);
  assert.equal(foundText(g.found), '2 × LL RGB fan (16 LEDs each), then RGB LED strip (10 LEDs): 42 LEDs');
});

test('a wrong guess narrows the next one: fewer or more LEDs, closest first', () => {
  const chain = [16, 10];
  let g = tryKind(startGuide(204), QL);
  g = answer(g, look(chain, g.at, 34));
  assert.equal(g.hint, 'fewer');
  assert.equal(g.last, 34);
  assert.deepEqual(suggestions(g, KINDS).likely.map((k) => k.leds), [16, 12, 10, 8, 4]);
  assert.deepEqual(suggestions(g, KINDS).others, [QL]);
  g = tryKind(g, EIGHT);
  g = answer(g, look(chain, g.at, 8));
  assert.equal(g.hint, 'more');
  assert.deepEqual(suggestions(g, KINDS).likely.map((k) => k.leds), [10, 12, 16, 34]);
  g = answer(tryKind(g, LL), look(chain, g.at, 16));
  assert.equal(g.step, 'pick');
  assert.equal(g.hint, null, 'a match forgets the hint');
  assert.equal(g.found.length, 1);
});

test('only what fits on the channel can be tried, and a full channel is done', () => {
  let g = startGuide(36);
  assert.ok(fits(g, QL) && fits(g, LL));
  g = answer(tryKind(g, LL), 'matches');
  assert.equal(room(g), 20);
  assert.ok(!fits(g, QL));
  assert.equal(tryKind(g, QL), g, 'refused: unchanged');
  g = answer(tryKind(g, LL), 'matches');
  assert.equal(room(g), 4);
  g = answer(tryKind(g, ML), 'matches');
  assert.equal(g.step, 'done', 'no room left: nothing more to check');
  assert.equal(nothingMore(g), g);
  assert.equal(goOn(g), g, 'a full channel takes nothing more');
});

test('a device can be added after the end check said nothing more lit', () => {
  let g = answer(tryKind(startGuide(204), LL), 'matches');
  g = endAnswer(nothingMore(g), 'nothing');
  assert.equal(g.step, 'done');
  g = goOn(g);
  assert.equal(g.step, 'pick');
  assert.equal(g.at, 16, 'the devices found stay');
  assert.deepEqual(suggestions(g, KINDS).likely, [LL], 'another of the same comes first');
  g = answer(tryKind(g, LL), 'matches');
  assert.equal(foundText(g.found), '2 × LL RGB fan (16 LEDs each): 32 LEDs');
  const checking = tryKind(g, LL);
  assert.equal(goOn(checking), checking, 'only from done');
});

test('a number of LEDs of the user’s can be changed while it is lit', () => {
  let g = tryKind(startGuide(60), { id: null, name: 'LEDs', leds: 30 });
  g = setLeds(g, 24);
  assert.equal(g.trying?.leds, 24);
  assert.equal(setLeds(g, 500).trying?.leds, 60, 'at most the room left');
  assert.equal(setLeds(g, 0).trying?.leds, 1);
  assert.equal(setLeds(tryKind(startGuide(60), LL), 20).trying?.leds, 16, 'a layout keeps its count');
  g = answer(g, 'matches');
  // Two of the user's strips stay two devices.
  g = answer(tryKind(g, { id: null, name: 'LEDs', leds: 24 }), 'matches');
  assert.deepEqual(g.found.map((f) => [f.leds, f.count]), [[24, 1], [24, 1]]);
  assert.deepEqual(setupEntries(g.found), [{ leds: 24 }, { leds: 24 }]);
});

test('counting finds where the LEDs end in a few questions', () => {
  for (const real of [0, 1, 50, 203, 204]) {
    let g = startCount(startGuide(204));
    assert.equal(g.step, 'count');
    const asked = [];
    while (g.step === 'count') {
      const from = countFrom(g);
      asked.push(from);
      // Lit from LED `from` on: white to the channel's end.
      assert.deepEqual(lights(g, 100).ranges, [{ start: 100 + from, count: 204 - from, color: dimmed('#ffffff', 204 - from) }]);
      g = countAnswer(g, from < real);
    }
    assert.ok(asked.length <= 8, `${real}: ${asked.length} questions`);
    assert.equal(g.step, 'done');
    assert.equal(g.at, real);
    assert.deepEqual(g.found, real ? [{ id: null, name: 'LEDs counted', leds: real, count: 1 }] : []);
  }
  // After a fan found: the count starts after it.
  let g = startCount(answer(tryKind(startGuide(204), LL), 'matches'));
  assert.equal(countLeft(g), 8);
  assert.deepEqual(lights(g, 0).ranges, [{ start: 16 + 94, count: 94, color: dimmed('#ffffff', 94) }]);
  while (g.step === 'count') g = countAnswer(g, countFrom(g) < 30);
  assert.deepEqual(g.found.map((f) => f.leds), [16, 30]);
  assert.equal(g.at, 46);
});

test('a step can be taken back', () => {
  let g = answer(tryKind(startGuide(204), LL), 'matches');
  g = answer(tryKind(g, LL), 'matches');
  const checking = tryKind(g, STRIP);
  assert.equal(undo(checking).step, 'pick');
  assert.equal(undo(checking).at, 32, 'the strip wasn’t found yet');
  g = undo(nothingMore(g));
  assert.deepEqual(g.found.map((f) => f.count), [1], 'one fan less');
  assert.equal(g.at, 16);
  g = undo(undo(g));
  assert.deepEqual(g.found, []);
  assert.equal(g.at, 0);
  assert.equal(undo(startCount(g)).step, 'pick');
});

test('the found devices become the setup’s entries, a long run split', () => {
  const found = [{ id: LL.id, name: LL.name, leds: 16, count: 14 }, { id: null, name: 'LEDs', leds: 7, count: 1 }];
  assert.deepEqual(setupEntries(found, 12), [{ component: LL.id, count: 12 }, { component: LL.id, count: 2 }, { leds: 7 }]);
  const layouts = new Map([[LL.id, { leds: 16 }]]);
  assert.equal(entriesLeds([{ component: LL.id, count: 3 }, { leds: 10 }, { component: 'gone', count: 2, leds: 5 }, { component: 'unknown' }], layouts), 48 + 10 + 10);
  // A part wired with fewer LEDs than its layout says (Lian Li's AL with 12 of 20).
  assert.equal(entriesLeds([{ component: LL.id, count: 2, leds: 12 }], layouts), 24);
  assert.equal(entriesLeds(null, layouts), 0);
  assert.equal(foundText([]), 'Nothing');
  assert.equal(foundText([{ id: null, name: 'LEDs counted', leds: 1, count: 1 }]), '1 LED', 'a count is just that');
  assert.equal(foundText([{ ...LL, count: 1 }]), 'LL RGB fan (16 LEDs)', 'one device: no total');
  assert.equal(foundText([{ ...LL, count: 1 }, { id: null, name: 'Other device', leds: 30, count: 1 }]), 'LL RGB fan (16 LEDs), then 30 LEDs: 46 LEDs');
});

/** The current that lighting `ranges` asks for, at 50 mA an LED at full white (LEDs lit twice counted once, the last colour). @param {{ start: number, count: number, color: string }[]} ranges */
function amps(ranges) {
  /** @type {Map<number, string>} */
  const led = new Map();
  for (const r of ranges) for (let i = r.start; i < r.start + r.count; i++) led.set(i, r.color);
  let a = 0;
  for (const c of led.values()) {
    const v = parseInt(c.slice(1), 16);
    a += 0.05 * ((v >> 16) + ((v >> 8) & 255) + (v & 255)) / 765;
  }
  return a;
}

test('no step lights more than the count light: at most 2 A on a long chain', () => {
  const STRIP144 = { id: null, name: 'LEDs', leds: 144 };
  /** @type {any[]} */
  const steps = [];
  let g = startGuide(240);
  steps.push(tryKind(g, STRIP144));
  g = answer(tryKind(g, STRIP144), 'matches');
  steps.push(g, nothingMore(g), startCount(g), endAnswer(nothingMore(g), 'nothing'));
  steps.push(startCount(startGuide(240)), nothingMore(startGuide(240)));
  for (const s of steps) {
    const lit = lights(s, 0).ranges;
    assert.ok(lit.length, `${s.step} lights something`);
    assert.ok(amps(lit) <= 2, `${s.step}: ${amps(lit).toFixed(2)} A`);
  }
  // A short device is lit as brightly as the count light lights it.
  assert.equal(dimmed('#ffffff', 16), '#666666');
});

test('a port the service counts lights its first LEDs: up to the end of what is asked about', () => {
  let g = startGuide(204);
  assert.equal(firstLeds(g), 0, 'nothing found: nothing lit');
  assert.equal(firstLeds(tryKind(g, LL)), 16);
  g = answer(tryKind(g, LL), 'matches');
  assert.equal(firstLeds(g), 16, 'picking: what was found');
  assert.equal(firstLeds(tryKind(g, STRIP)), 26, 'the second device: everything up to its end');
  assert.equal(firstLeds(nothingMore(g)), 204, 'the end check: all of it');
  const c = startCount(g);
  assert.equal(firstLeds(c), 16 + countFrom(c));
});
