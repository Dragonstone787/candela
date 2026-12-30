import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  ACCENT, QUICK_LOOKS, colourBody, colourLabel, colourOf, followAccent, layerOf, lookBody, lookOf, offeredLooks,
} from '../js/lib/quick-lighting.js';

const look = (id) => /** @type {any} */ (QUICK_LOOKS.find((l) => l.id === id));

test('only the looks the service has are offered, all of them before its effects are known', () => {
  assert.deepEqual(offeredLooks(null).map((l) => l.id), ['rainbow', 'spectrum', 'watercolour', 'breathing']);
  assert.deepEqual(offeredLooks([]).map((l) => l.id), ['rainbow', 'spectrum', 'watercolour', 'breathing']);
  assert.deepEqual(offeredLooks([{ kind: 'breathing' }, { kind: 'rainbow_wave' }, { kind: 'fire' }]).map((l) => l.id),
    ['rainbow', 'breathing']);
});

test('a look is sent over the catalog example, and Breathing in the colour picked', () => {
  const catalog = [
    { kind: 'rainbow_wave', example: { type: 'rainbow_wave', speed: 0.25 } },
    { kind: 'breathing', example: { type: 'breathing', colors: ['#ffffff'], period: 4 } },
  ];
  assert.deepEqual(lookBody(look('rainbow'), '#ff2020', catalog),
    { name: 'Rainbow wave', effect: { type: 'rainbow_wave', speed: 0.25 } });
  assert.deepEqual(lookBody(look('breathing'), '#ff2020', catalog),
    { name: 'Breathing, red', effect: { type: 'breathing', colors: ['#ff2020'], period: 4 } });
  // No catalog: the effect alone.
  assert.deepEqual(lookBody(look('watercolour'), '#ff2020'), { name: 'Watercolour', effect: { type: 'watercolour' } });
});

test('one colour is a solid effect named for people', () => {
  assert.deepEqual(colourBody('#20E060'), { name: 'Green', effect: { type: 'solid', color: '#20e060' } });
  assert.equal(colourLabel('#2f5bff'), 'Blue');
  assert.equal(typeof colourLabel('#123456'), 'string');
  assert.ok(colourLabel('#123456').length > 0);
});

test('the look and colour of what the service says covers the profile', () => {
  assert.equal(lookOf(null), null);
  assert.equal(lookOf({ name: 'x' }), null);
  assert.equal(lookOf({ effect: { type: 'solid', color: '#FF2020' } }), 'colour:#ff2020');
  assert.equal(lookOf({ effect: { type: 'rainbow_wave' } }), 'rainbow');
  assert.equal(lookOf({ effect: { type: 'fire' } }), 'other');
  assert.equal(colourOf({ effect: { type: 'solid', color: '#20e060' } }), '#20e060');
  assert.equal(colourOf({ effect: { type: 'breathing', colors: ['#ff2020'] } }), '#ff2020');
  assert.equal(colourOf({ effect: { type: 'rainbow_wave' } }), null);
  assert.equal(colourOf(undefined), null);
});

test('Add to effects makes a plain linked layer of the look', () => {
  const quick = { name: 'Breathing, red', effect: { type: 'breathing', colors: ['#ff2020'] } };
  const layer = layerOf(quick);
  assert.deepEqual(layer, {
    name: 'Breathing, red', enabled: true, effect: { type: 'breathing', colors: ['#ff2020'] },
    blend: 'normal', opacity: 1, devices: null,
  });
  assert.notEqual(layer.effect, quick.effect);
  assert.equal(layerOf(/** @type {any} */ ({})).name, 'Quick lighting');
});

test('a look in the accent colour follows it, as quick lighting and as a layer', () => {
  const one = followAccent(colourBody('#2050FF'), 'Accent colour');
  assert.deepEqual(one, { name: 'Accent colour', effect: { type: 'solid', color: '#2050ff' }, accent: true });
  assert.equal(lookOf(one), 'colour:accent', 'not the swatch of its hex');
  assert.equal(colourOf(one), ACCENT);
  assert.equal(layerOf(one).accent, true);
  const breathing = followAccent(lookBody(look('breathing'), '#2050ff'), 'Breathing, accent colour');
  assert.equal(lookOf(breathing), 'breathing');
  assert.equal(colourOf(breathing), ACCENT, 'the colour Breathing keeps');
  // The service says `accent: false` for any other look.
  const plain = { ...colourBody('#2050ff'), accent: false };
  assert.equal(lookOf(plain), 'colour:#2050ff');
  assert.equal(colourOf(plain), '#2050ff');
  assert.ok(!('accent' in layerOf(plain)));
});
