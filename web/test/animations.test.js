// The animation editor's helpers without a page: a track moved and stretched on the
// timeline and snapped to the other bars' ends and the grid (lib/animations.js), the
// round made longer or shorter, an animation kept without its defaults; every kind of
// reaction as an animation that looks the same (animationOf); the ready-made areas
// that fit the devices, and an area back to its chips (lib/areas.js); key names to
// their places and keycaps (lib/key-places.js); the area of lights drawn by hand.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  animationEffect, animationOf, cleanAnimation, KNOWN_MOTIONS, duplicateTrack, moveTrack, removeTrack, snap, spanOf, withDuration, withMotion, withSpan,
} from '../js/lib/animations.js';
import { areaOf, chipsOf, isEverything, readyFor, sameArea, toggleChip } from '../js/lib/areas.js';
import { capLabel, placeLabel, placeOf } from '../js/lib/key-places.js';
import { drawAnimation } from '../js/lib/animation.js';
import { plainPieces } from '../js/lib/anim-cells.js';

test('a track’s span reaches the round’s end unless it says, and is written back without what it doesn’t need', () => {
  assert.deepEqual(spanOf({ motion: 'wave' }, 1200), [0, 1200]);
  assert.deepEqual(spanOf({ start_ms: 400, length_ms: 300 }, 1200), [400, 700]);
  assert.deepEqual(withSpan({ motion: 'wave' }, 0, 1200, 1200), { motion: 'wave' }, 'whole round: no start, no length');
  assert.deepEqual(withSpan({ motion: 'wave' }, 400, 1200, 1200), { motion: 'wave', start_ms: 400 }, 'to the end: no length');
  assert.deepEqual(withSpan({ motion: 'wave' }, 400, 500, 1200), { motion: 'wave', start_ms: 400, length_ms: 100 });
  assert.deepEqual(withSpan({}, 1300, 1400, 1200), { start_ms: 1190 }, 'kept within the round, at least 10 ms');
});

test('a dragged end snaps to another bar’s end before the grid, and only within reach', () => {
  assert.equal(snap(395, [400, 900], 100, 10), 400);
  assert.equal(snap(352, [400], 100, 10), 352, 'out of reach of both');
  assert.equal(snap(305, [], 100, 10), 300, 'the grid');
  assert.equal(snap(305, [310], 100, 10), 310, 'another bar before the grid');
});

test('a longer round keeps bars that reached its end at the end; a shorter one cuts the others', () => {
  const a = { duration_ms: 1000, tracks: [{ motion: 'wave' }, { motion: 'ring', start_ms: 200, length_ms: 300 }] };
  const longer = withDuration(a, 2000);
  assert.deepEqual(spanOf(longer.tracks[0], 2000), [0, 2000]);
  assert.deepEqual(spanOf(longer.tracks[1], 2000), [200, 500]);
  const shorter = withDuration(a, 400);
  assert.deepEqual(spanOf(shorter.tracks[1], 400), [200, 400]);
  assert.equal(withDuration(a, 50).duration_ms, 100, 'not under 100 ms');
});

test('tracks move, are copied right above and deleted; the last one stays', () => {
  const a = { duration_ms: 1000, tracks: [{ motion: 'a' }, { motion: 'b' }, { motion: 'c' }] };
  assert.deepEqual(moveTrack(a, 0, 2).tracks.map((t) => t.motion), ['b', 'c', 'a']);
  assert.deepEqual(duplicateTrack(a, 1).tracks.map((t) => t.motion), ['a', 'b', 'b', 'c']);
  assert.deepEqual(removeTrack({ tracks: [{ motion: 'a' }] }, 0).tracks.length, 1);
  const full = { tracks: Array.from({ length: 8 }, () => ({ motion: 'a' })) };
  assert.equal(duplicateTrack(full, 0).tracks.length, 8, 'eight at most');
});

test('another motion keeps the colours as far as they go and drops the fields it doesn’t use', () => {
  const wave = KNOWN_MOTIONS.find((m) => m.id === 'wave'), still = KNOWN_MOTIONS.find((m) => m.id === 'still');
  assert.ok(wave && still);
  const t = withMotion({ motion: 'wave', colors: ['#ff0000', '#00ff00'], angle: 90, size: 0.5, area: [{ kinds: ['fan'] }] }, still);
  assert.deepEqual(t, { motion: 'still', colors: ['#ff0000', '#00ff00'], area: [{ kinds: ['fan'] }] });
  assert.equal(withMotion({ motion: 'still', colors: ['#ff0000'] }, wave).colors.length, 2, 'a second colour for a motion that takes two');
});

test('an animation is kept without its defaults and without what only the editor knows', () => {
  const wave = KNOWN_MOTIONS.find((m) => m.id === 'wave');
  const kept = cleanAnimation({
    duration_ms: 1200, pause_ms: 0,
    tracks: [{ motion: 'wave', colors: ['#ff0000'], fit: 'device', runs: 1, opacity: 1, blend: 'normal', angle: 0, size: wave?.size, softness: wave?.softness,
      hidden: true, area: [] }],
  });
  assert.deepEqual(kept, { duration_ms: 1200, tracks: [{ motion: 'wave', colors: ['#ff0000'] }] });
});

test('each of the six kinds of reaction becomes an animation that looks the same', () => {
  assert.deepEqual(animationOf({ effect: { type: 'flash', color: '#ff0000' } }), { duration_ms: 450, tracks: [{ motion: 'flash', colors: ['#ff0000'] }] });
  assert.deepEqual(animationOf({ type: 'ripple', color: '#00ff00', width: 0.1, origin: [0.2, 0.8] }),
    { duration_ms: 900, tracks: [{ motion: 'ring', colors: ['#00ff00'], size: 0.2, origin: [0.2, 0.8] }] });
  assert.deepEqual(animationOf({ type: 'pulse', color: '#0000ff', period_ms: 400, count: 3 }), { duration_ms: 1200, tracks: [{ motion: 'breathe', colors: ['#0000ff'], runs: 3 }] });
  assert.deepEqual(animationOf({ type: 'strobe', color: '#ffffff', hz: 3, duration_ms: 1000 }), { duration_ms: 1000, tracks: [{ motion: 'blink', colors: ['#ffffff'], runs: 3 }] });
  assert.deepEqual(animationOf({ type: 'sweep', color: '#ffaa00', width: 0.3, angle: 90 }), { duration_ms: 700, tracks: [{ motion: 'chase', colors: ['#ffaa00'], size: 0.3, angle: 90 }] });
  assert.deepEqual(animationOf({ type: 'solid', color: '#123456', duration_ms: 2000, fade_ms: 200 }),
    { duration_ms: 2000, tracks: [{ motion: 'still', colors: ['#123456'], fade_in_ms: 200, fade_out_ms: 200 }] });
  const own = { duration_ms: 800, pause_ms: 200, tracks: [{ motion: 'wave', colors: ['#ff0000'] }] };
  assert.deepEqual(animationOf(animationEffect(own)), own, 'an animation stays as it is');
  assert.deepEqual(animationOf({}), { duration_ms: 450, tracks: [{ motion: 'flash', colors: ['#ffffff'] }] }, 'nothing known: a white flash');
});

test('the six kinds as animations light the keyboard: none of them stays dark', () => {
  const cells = plainPieces()[0].cells;
  for (const type of ['flash', 'ripple', 'pulse', 'strobe', 'sweep', 'solid']) {
    const a = animationOf({ type, color: '#ff0000' });
    const lit = [0.1, 0.3, 0.5].some((f) => drawAnimation(a, cells, a.duration_ms * f).some((c) => c[3] > 0.05 && c[0] > 100));
    assert.ok(lit, type);
  }
});

test('the ready-made areas are those the devices have; key groups only with named keys', () => {
  const ids = (/** @type {any[]} */ d) => readyFor(d).map((r) => r.id);
  assert.deepEqual(ids([{ kind: 'fan' }]), ['fans']);
  assert.ok(!ids([{ kind: 'keyboard', keys: false }]).includes('wasd'), 'a keyboard without key names');
  assert.ok(ids([{ kind: 'keyboard', keys: true }]).includes('wasd'));
  assert.ok(ids([{ kind: 'cooler' }]).includes('fans'), 'a cooler’s fans count');
});

test('an area goes back to its chips, with what is none of them apart; chips go on and off', () => {
  const area = areaOf(['wasd', 'fans'], [{ devices: ['kb1'], leds: [[3, 5]] }]);
  assert.deepEqual(chipsOf(area), { ids: ['wasd', 'fans'], rest: [{ devices: ['kb1'], leds: [[3, 5]] }] });
  assert.deepEqual(chipsOf(toggleChip(area, 'wasd', false)).ids, ['fans']);
  assert.equal(toggleChip(areaOf(['wasd']), 'wasd', false), undefined, 'none left: everything');
  assert.ok(isEverything(undefined) && isEverything([]) && isEverything([{}]));
  assert.ok(sameArea(areaOf(['wasd', 'fans']), areaOf(['fans', 'wasd'])));
});

test('key names find their places as the service does, and keycaps say them short', () => {
  assert.equal(placeOf('Left Shift'), 'ShiftLeft');
  assert.equal(placeOf('W'), 'KeyW');
  assert.equal(placeOf('KP 7'), 'Numpad7');
  assert.equal(placeOf('F13'), 'F13');
  assert.equal(placeOf('Logo light'), null);
  assert.equal(placeLabel('ControlLeft'), 'Ctrl');
  assert.equal(placeLabel('BracketLeft'), '[');
  assert.equal(capLabel('Numpad7'), '7');
  assert.equal(capLabel('NumpadAdd'), '+');
});
