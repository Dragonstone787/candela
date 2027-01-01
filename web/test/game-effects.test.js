// Effects from a game's values (lib/game-effects.js) and their starts
// (lib/game-effect-starts.js): which level a value is in, borders kept between their
// neighbours, levels split, added and removed, an effect kept without its defaults,
// effects moved among a game's own; and the starts every game's template gets: at
// least two that fit, each a valid effect whose signals and events the game has.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  addLevel, barRange, cleanEffect, effectsOf, levelAt, levelStrip, moveEffect, removeLevel, splitLevel, valueNow, wholesOf, withBorder, withEffect,
} from '../js/lib/game-effects.js';
import { emptyStart, startsFor } from '../js/lib/game-effect-starts.js';
import { MOTIONS } from '../js/lib/animation.js';

const templates = JSON.parse(readFileSync(new URL('../demo/data/adapters-templates.json', import.meta.url), 'utf8')).templates;

test('a value is in the last level whose from it reached, and below the first in none', () => {
  const levels = [{ from: 0 }, { from: 25 }, { from: 60 }];
  assert.equal(levelAt(levels, -1), -1);
  assert.equal(levelAt(levels, 0), 0);
  assert.equal(levelAt(levels, 24.9), 0);
  assert.equal(levelAt(levels, 25), 1);
  assert.equal(levelAt(levels, 100), 2);
});

test('a border stays between its neighbours, on the grid of the range', () => {
  const levels = [{ from: 0 }, { from: 0.25 }, { from: 0.6 }];
  assert.equal(withBorder(levels, 1, 0.9, [0, 1])[1].from, 0.59, 'not past the next one');
  assert.equal(withBorder(levels, 1, -0.5, [0, 1])[1].from, 0.01, 'not below the one before');
  assert.equal(withBorder(levels, 1, 0.333333, [0, 1])[1].from, 0.33);
  assert.equal(withBorder([{ from: 0 }, { from: 5000 }], 1, 7100, [0, 16000])[1].from, 7040, 'money moves by 160 $');
});

test('a level splits at the middle of what it covers, with a copy of its look; the last one stays', () => {
  const look = { duration_ms: 500, tracks: [{ motion: 'flash', colors: ['#ff0000'] }] };
  const { levels, index } = splitLevel([{ from: 0, animation: look }, { from: 50 }], 0, [0, 100]);
  assert.deepEqual(levels.map((l) => l.from), [0, 25, 50]);
  assert.equal(index, 1);
  assert.deepEqual(levels[1].animation, look);
  assert.notEqual(levels[1].animation, look, 'a copy, not the same object');
  assert.deepEqual(splitLevel([{ from: 0 }, { from: 50 }], 1, [0, 100]).levels.map((l) => l.from), [0, 50, 75], 'the last one up to the top');
  assert.deepEqual(addLevel([{ from: 0 }, { from: 50 }], [0, 100]).levels.map((l) => l.from), [0, 50, 75]);
  assert.deepEqual(addLevel([], [10, 20]).levels, [{ from: 10 }]);
  assert.deepEqual(removeLevel([{ from: 0 }], 0), [{ from: 0 }]);
  assert.deepEqual(removeLevel([{ from: 0 }, { from: 5 }], 0), [{ from: 5 }]);
});

test('the level bar spans the signal, a change its span, a count of events ten', () => {
  const signals = [{ name: 'g.money', unit: '$', range: /** @type {[number, number]} */ ([0, 16000]) }];
  assert.deepEqual(barRange({ when: { type: 'value', signal: 'g.money' } }, signals), [0, 16000]);
  assert.deepEqual(barRange({ when: { type: 'value', signal: 'g.money', of: 'g.money_max' } }, signals), [0, 100]);
  assert.deepEqual(barRange({ when: { type: 'change', signal: 'g.money', way: 'up' } }, signals), [0, 16000]);
  assert.deepEqual(barRange({ when: { type: 'event', event: 'g.kill', count_ms: 10000 } }, signals), [0, 10]);
  assert.deepEqual(barRange({ when: { type: 'value', signal: 'g.unknown' } }, signals), [0, 1]);
  assert.equal(valueNow({ when: { type: 'value', signal: 'g.money' } }, {}), null);
});

test('a value as a share of another signal: shown in per cent, kept by its name, offered where the game has one', () => {
  const signals = [
    { name: 'forza.rpm', unit: 'rpm' }, { name: 'forza.max_rpm', unit: 'rpm' }, { name: 'forza.idle_rpm', unit: 'rpm' },
    { name: 'forza.speed', unit: 'km/h' }, { name: 'forza.power', unit: '' },
  ];
  const when = { type: 'value', signal: 'forza.rpm', of: 'forza.max_rpm' };
  assert.equal(valueNow({ when }, { 'forza.rpm': 4000, 'forza.max_rpm': 8000 }), 50);
  assert.equal(valueNow({ when }, { 'forza.rpm': 4000 }), null, 'nothing without the whole, as in the service');
  assert.equal(valueNow({ when }, { 'forza.rpm': 4000, 'forza.max_rpm': 0 }), null);
  assert.deepEqual(cleanEffect({ id: 'a', name: 'Revs', game: 'forza', when, levels: [{ from: 0 }] }).when, when);
  assert.deepEqual(wholesOf(signals[0], signals).map((s) => s.name), ['forza.max_rpm']);
  assert.deepEqual(wholesOf(signals[3], signals), []);
  assert.deepEqual(wholesOf(signals[3], signals, 'forza.power').map((s) => s.name), ['forza.power'], 'the one chosen already stays');
});

test('rev lights go by the car\'s own highest revs where the game sends them', () => {
  const rpm = { name: 'forza.rpm', unit: 'rpm', range: /** @type {[number, number]} */ ([0, 10000]) };
  const max = { name: 'forza.max_rpm', unit: 'rpm', range: /** @type {[number, number]} */ ([0, 10000]) };
  const rev = (/** @type {any[]} */ signals) => startsFor('forza', signals).find((s) => s.id === 'rev')?.effect;
  assert.deepEqual(rev([max, rpm]).when, { type: 'value', signal: 'forza.rpm', of: 'forza.max_rpm' });
  assert.deepEqual(rev([max, rpm]).levels.map((/** @type {any} */ l) => l.from), [0, 60, 85, 95]);
  assert.deepEqual(rev([max, rpm]).bar, { from: 0, to: 100 });
  assert.equal(rev([rpm]).when.of, undefined);
  assert.deepEqual(rev([rpm]).levels.map((/** @type {any} */ l) => l.from), [0, 6000, 8500, 9500]);
});

test('a bar that starts where it ends gets a width', () => {
  const { bar } = cleanEffect({ id: 'a', name: 'B', game: 'cs2', when: { type: 'value', signal: 'cs2.health' }, levels: [{ from: 0 }], bar: { from: 40, to: 40 } });
  assert.deepEqual(bar, { from: 40, to: 41 });
});

test('an effect is kept without its defaults, its levels in order and each from once', () => {
  const kept = cleanEffect({
    id: 'k3f9', name: 'Low health', enabled: true, game: 'cs2', when: { type: 'value', signal: 'cs2.health' },
    levels: [{ from: 60, opacity: 1, play: 'while' }, { from: 0, play: 'once', entered: 'any' }, { from: 60 }],
    margin: 0, blend: false, bar: null, only: { match: 'all', rules: [] }, under: false,
  });
  assert.deepEqual(kept, {
    id: 'k3f9', name: 'Low health', enabled: true, game: 'cs2', when: { type: 'value', signal: 'cs2.health' },
    levels: [{ from: 0, play: 'once' }, { from: 60 }],
  });
  const event = cleanEffect({ id: 'a', name: 'Streak', game: 'cs2', when: { type: 'event', event: 'cs2.kill', count_ms: 10000 }, levels: [{ from: 1, play: 'once' }], blend: true, bar: { from: 0, to: 1 } });
  assert.deepEqual(event.levels, [{ from: 1 }], 'events always play once: no play field');
  assert.equal(event.blend, undefined, 'blend and bar are for values only');
  assert.equal(event.bar, undefined);
});

test('effects move among their game’s own, other games’ stay in place; changes keep the others', () => {
  const all = [{ id: 'a', game: 'cs2' }, { id: 'x', game: 'wt' }, { id: 'b', game: 'cs2' }];
  assert.deepEqual(moveEffect(all, 'a', 1).map((e) => e.id), ['b', 'x', 'a']);
  assert.deepEqual(moveEffect(all, 'a', -1).map((e) => e.id), ['a', 'x', 'b'], 'already first');
  assert.deepEqual(effectsOf({ game_effects: all }, 'cs2').map((e) => e.id), ['a', 'b']);
  assert.deepEqual(withEffect(all, 'x', null).map((e) => e.id), ['a', 'b']);
  assert.deepEqual(withEffect(all, 'n', { id: 'n', game: 'cs2' }).map((e) => e.id), ['a', 'x', 'b', 'n']);
  assert.deepEqual(levelStrip({ levels: [{ from: 0, animation: { tracks: [{ motion: 'still', colors: ['#ff0000'] }] } }, { from: 1 }] }), ['#ff0000', null]);
});

/** A template's signals and events with their names in full, as `GET /api/games` gives them. @param {any} tpl */
function gameOf(tpl) {
  const signals = (tpl.signals ?? []).map((/** @type {any} */ s) => ({ ...s, name: `${tpl.id}.${s.name}` }));
  const events = (tpl.events ?? []).map((/** @type {any} */ e) => ({ name: `${tpl.id}.${typeof e === 'string' ? e : e.name}` }));
  return { signals, events };
}

const MOTION_IDS = new Set(Object.keys(MOTIONS));

test('every template’s game gets at least two starts that fit it, besides the empty one', () => {
  assert.ok(templates.length >= 25, `only ${templates.length} templates`);
  const thin = [];
  for (const tpl of templates) {
    const { signals, events } = gameOf(tpl);
    const starts = startsFor(tpl.id, signals, events);
    if (starts.length < 2) thin.push(`${tpl.id}: ${starts.map((s) => s.id).join(', ') || 'none'}`);
  }
  assert.deepEqual(thin, []);
});

test('each start is an effect of the game that the service takes: its signal or event is the game’s, levels ascending, motions known', () => {
  for (const tpl of templates) {
    const { signals, events } = gameOf(tpl);
    for (const s of startsFor(tpl.id, signals, events)) {
      const e = cleanEffect({ ...s.effect, id: 'test', name: s.name });
      const where = `${tpl.id} ${s.id}`;
      assert.equal(e.game, tpl.id, where);
      if (e.when.type === 'event') assert.ok(events.some((x) => x.name === e.when.event), `${where}: event ${e.when.event}`);
      else assert.ok(signals.some((x) => x.name === e.when.signal), `${where}: signal ${e.when.signal}`);
      assert.deepEqual(e.levels.map((l) => l.from), [...e.levels.map((l) => l.from)].sort((a, b) => a - b), where);
      assert.ok(e.levels.length >= 1 && e.levels.length <= 16, where);
      assert.ok(e.levels.some((l) => l.animation), `${where}: shows something`);
      for (const l of e.levels) {
        for (const tr of l.animation?.tracks ?? []) assert.ok(MOTION_IDS.has(tr.motion), `${where}: motion ${tr.motion}`);
      }
      assert.ok(typeof s.name === 'string' && s.name.length > 1 && !s.name.includes('{'), `${where}: name ${s.name}`);
    }
  }
});

test('the starts are found by name, unit and range: CS2 gets a health bar, a kill streak and money; a counter isn’t speed', () => {
  const cs2 = gameOf(templates.find((/** @type {any} */ t) => t.id === 'cs2'));
  const ids = startsFor('cs2', cs2.signals, cs2.events).map((s) => s.id);
  for (const id of ['health_bar', 'low_health', 'damage', 'kill_streak', 'money', 'shield', 'state', 'win']) assert.ok(ids.includes(id), `${id} in ${ids}`);
  const mc = gameOf(templates.find((/** @type {any} */ t) => t.id === 'minecraft'));
  assert.ok(!startsFor('minecraft', mc.signals, mc.events).some((s) => s.id === 'speed'), 'Minecraft’s speed is a potion’s level, 0 to 2');
  const ets = gameOf(templates.find((/** @type {any} */ t) => t.id === 'ets2'));
  const truck = startsFor('ets2', ets.signals, ets.events);
  assert.ok(truck.some((s) => s.id === 'speed') && truck.some((s) => s.id === 'rev') && truck.some((s) => s.id === 'fuel'));
  const rev = truck.find((s) => s.id === 'rev');
  assert.deepEqual(rev?.effect.bar, { from: 0, to: 2500 }, 'rev lights fill up to the revs');
});

test('the empty start is the first value with a level that shows nothing, or the first event', () => {
  assert.deepEqual(emptyStart('g', [{ name: 'g.a', range: [5, 9] }]), { game: 'g', when: { type: 'value', signal: 'g.a' }, levels: [{ from: 5 }] });
  assert.deepEqual(emptyStart('g', [], [{ name: 'g.lap' }]), { game: 'g', when: { type: 'event', event: 'g.lap' }, levels: [{ from: 0 }] });
});
