// What hangs on a controller's LED ports (lib/led-parts.js): the list a picker
// shows, the places of a universal part's LEDs (as the service lays them,
// crates/candela-core/src/products/channels.rs), what fits a port, the edits, and
// counting LEDs by lighting them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as P from '../js/lib/led-parts.js';
import { PARTS_LIST } from './browser/ports-service.js';

const cat = P.catalogue(PARTS_LIST);
const uni = (more = {}, leds = 9) => ({ component: P.UNIVERSAL, count: 1, leds, universal: { kind: 'fan', ...more } });
/** @param {number[]} got @param {number[]} want */
const near = (got, want) => {
  assert.equal(got.length, want.length);
  got.forEach((v, i) => assert.ok(Math.abs(v - want[i]) < 0.06, `${got} is not ${want}`));
};

test('the sizes of a product are one family, big brands first, generic rings last, the user’s own at the front', () => {
  const ql = cat.families.find((f) => f.id === 'corsair.rgb.ql');
  assert.deepEqual(ql.parts.map((p) => p.size_mm), [120, 140]);
  assert.equal(cat.brands[0], 'Corsair');
  assert.equal(cat.brands.at(-1), 'Generic');
  const mine = P.catalogue({ ...PARTS_LIST, parts: [...PARTS_LIST.parts, { ...PARTS_LIST.parts[0], id: 'me.x', family: 'me.x', brand: 'Me', own: true }] });
  assert.equal(P.byBrand(mine.families)[0][0], 'own');
  assert.ok(!mine.brands.includes('Me'));
});

test('a search looks in every kind; what a plain port can’t light comes with a search only', () => {
  assert.deepEqual(P.findParts(cat, { q: 'lian inf' }).found.map((f) => f.id), ['lianli.sl_inf']);
  assert.deepEqual(P.findParts(cat, { q: 'bequiet' }).found.map((f) => f.brand), ['be quiet!']);
  assert.ok(P.findParts(cat, { q: 'ls100' }).found.some((f) => f.kind === 'strip'));
  assert.deepEqual(P.findParts(cat, { q: 'qx120' }).cant.map((u) => u.name), ['iCUE LINK QX RGB']);
  const fans = P.findParts(cat, { kind: 'fan', brand: 'Corsair' });
  assert.ok(fans.found.length > 3 && fans.found.every((f) => f.kind === 'fan' && f.brand === 'Corsair'));
  assert.deepEqual(fans.cant, []);
});

test('a universal fan’s LEDs sit where the service puts them', () => {
  near(P.universalLook({ shape: 'centre', start_deg: 270, clockwise: false }, 4).at, [39.6, 60, 60, 80.4, 80.4, 60, 60, 39.6]);
  near(P.universalLook({ shape: 'sides' }, 5).at, [114, 14.4, 114, 60, 114, 105.6, 6, 105.6, 6, 14.4]);
  near(P.universalLook({ shape: 'sides', start_deg: 225, clockwise: false }, 5).at, [6, 105.6, 114, 105.6, 114, 60, 114, 14.4, 6, 14.4]);
  // Both: a third on the hub, the rest on the frame.
  const both = P.universalLook({ shape: 'both' }, 9).at;
  near(both.slice(0, 2), [60, 39.6]);
  near(both.slice(6, 8), [60, 6]);
});

test('a strip runs in one row up to a metre, 60 LEDs a metre when nobody says its length', () => {
  const s = P.stripLook(3, 300);
  assert.deepEqual(s.box, [300, 14]);
  near(s.at.filter((_, i) => i % 2 === 0), [50, 150, 250]);
  assert.equal(P.usualLength(60), 1000);
  assert.equal(new Set(P.stripLook(120).at.filter((_, i) => i % 2)).size, 2);
});

test('an entry’s LEDs: a part’s, one of its other counts, a universal’s, a plain run’s, and a part that is gone', () => {
  assert.equal(P.entryLeds({ component: 'corsair.rgb.ql_120', count: 3 }, cat), 102);
  const al = P.describe({ component: 'lianli.al_120', count: 2, leds: 12 }, cat);
  assert.deepEqual([al.leds, al.count, al.look.copies.length, al.counts], [12, 2, 8, [20, 12]]);
  assert.equal(P.describe({ component: 'lianli.al_120', leds: 13 }, cat).leds, 20);
  assert.equal(P.entryLeds({ ...uni(), count: 2 }, cat), 18);
  assert.equal(P.entryLeds({ leds: 30 }, cat), 30);
  const gone = P.describe({ component: 'me.gone', count: 2, leds: 7 }, cat);
  assert.deepEqual([gone.what, gone.leds, gone.name], ['gone', 7, 'me.gone']);
  assert.equal(P.describe({ component: 'corsair.rgb.h150_pump', leds: 16 }, cat, [{ id: 'corsair.rgb.h150_pump', name: 'H150 pump', leds: 16, size_mm: [60, 60] }]).name, 'H150 pump');
});

test('why something doesn’t fit', () => {
  const port = { port: 0, name: 'A', min_leds: 10, max_leds: 120, fixed: false };
  assert.equal(P.wrong(port, { used: 0 }), null);
  assert.equal(P.wrong(port, { used: 120, all: 200, total: 200 }), null);
  assert.deepEqual(P.wrong(port, { used: 128 }), { why: 'leds', n: 8 });
  assert.deepEqual(P.wrong(port, { used: 5 }), { why: 'few', n: 10 });
  assert.deepEqual(P.wrong(port, { used: 100, all: 216, total: 200 }), { why: 'total', n: 16 });
  assert.deepEqual(P.wrong(port, { used: 100, entries: 17, maxEntries: 16 }), { why: 'entries', n: 16 });
});

test('edits change only what they are about', () => {
  const list = [{ component: 'corsair.rgb.ql_120', count: 2, leds: 34, fan: 'a/1', turn: 90, mirror: true, later: 'kept' }, { leds: 30 }];
  assert.deepEqual(P.changed(list, 0, { count: 3 })[0], { ...list[0], count: 3 });
  assert.deepEqual(P.changed(list, 0, P.mirroredOn(list[0]))[0], { component: 'corsair.rgb.ql_120', count: 2, leds: 34, fan: 'a/1', turn: 90, later: 'kept' });
  assert.deepEqual([90, 180, 270, undefined], [0, 90, 180, 270].map((turn) => P.turnedOn({ turn }).turn));
  assert.deepEqual(P.moved(['a', 'b', 'c'], 0, 2), ['b', 'c', 'a']);
  assert.deepEqual(P.moved(['a', 'b', 'c'], 2, 0), ['c', 'a', 'b']);
});

test('the same part again counts up; one mounted another way, or past the most, is an entry of its own', () => {
  const ql = { component: 'corsair.rgb.ql_120', count: 2, leds: 34 };
  assert.deepEqual(P.withEntry([ql], { ...ql, count: 1 }, 12), [{ ...ql, count: 3 }]);
  assert.equal(P.withEntry([{ ...ql, turn: 90 }], ql, 12).length, 2);
  assert.equal(P.withEntry([{ ...ql, count: 11 }], ql, 12).length, 2);
  assert.equal(P.withEntry([{ leds: 5 }], { leds: 5 }, 12).length, 2);
});

test('a setup saved by beta.1 is read as it is, one channel for each port', () => {
  const two = [{ port: 0, name: 'A', min_leds: 0, max_leds: 200, fixed: false }, { port: 1, name: 'B', min_leds: 0, max_leds: 40, fixed: false }];
  const saved = { channels: [{ devices: [{ component: 'corsair.rgb.ql_120', count: 3, leds: 34, fan: 'x/1' }, { leds: 12 }] }] };
  const list = P.channelsOf(saved, two);
  assert.deepEqual(list, [saved.channels[0], { devices: [] }]);
  assert.ok(P.sameChannels(list, P.channelsOf(structuredClone(saved), two)));
  assert.ok(P.sameChannels([{ devices: [{ component: 'a', leds: 3 }] }], [{ devices: [{ component: 'a', count: 1, leds: 3, turn: 0, mirror: false }] }]));
  assert.ok(!P.sameChannels([{ devices: [{ component: 'a', leds: 3 }] }], [{ devices: [{ component: 'a', leds: 3, turn: 90 }] }]));
});

test('a port of a set size: its run of all LEDs is nothing named yet; anything else is kept', () => {
  const port = { port: 0, name: 'A', min_leds: 0, max_leds: 40, fixed: true };
  const read = (/** @type {any[]} */ devices, p = port) => P.channelsOf({ channels: [{ devices }] }, [p])[0].devices;
  assert.deepEqual(read([{ leds: 40 }]), []);
  assert.deepEqual(read([{ leds: 40 }], { ...port, fixed: false }), [{ leds: 40 }]);
  for (const kept of [[{ leds: 30 }], [{ leds: 40, turn: 90 }], [{ component: 'corsair.rs_120', count: 2, leds: 8 }, { leds: 24 }]]) assert.deepEqual(read(kept), kept);
});

test('Check: each part from where its port starts, its first LED white', () => {
  const zones = [{ name: 'Onboard', led_count: 4 }, { name: 'H1', led_count: 0 }, { name: 'H2 · A 1', led_count: 8 }, { name: 'H2 · A 2', led_count: 8 }];
  const out = P.checkRanges({ names: ['H1', 'H2'], channels: [{ devices: [] }, { devices: [{}] }], zones, colors: ['#111111', '#222222'], leds: () => ({ leds: 8, count: 2 }) });
  assert.deepEqual(out, [
    { start: 4, count: 8, color: '#111111' }, { start: 4, count: 1, color: '#ffffff' },
    { start: 12, count: 8, color: '#222222' }, { start: 12, count: 1, color: '#ffffff' },
  ]);
});

test('counting: one request at a time, the last number wins, and a stop is the last word', async () => {
  /** @type {any[]} */
  const seen = [];
  /** @type {(() => void)[]} */
  const wait = [];
  const c = P.ledCounter({
    light: (n) => new Promise((ok) => { seen.push(n); wait.push(() => ok(null)); }),
    dark: async () => { seen.push('off'); },
  });
  c.set(1);
  c.set(2);
  c.set(3);
  assert.deepEqual(seen, [1]);
  wait.shift()();
  await new Promise((ok) => setTimeout(ok));
  assert.deepEqual(seen, [1, 3]);
  const done = c.stop();
  assert.ok(c.on, 'the light is still on its way');
  wait.shift()();
  await done;
  assert.deepEqual(seen, [1, 3, 'off']);
  assert.ok(!c.on);
  await c.stop();
  assert.equal(seen.length, 3, 'a second stop asks for nothing');
});

test('counting: a refusal is told, and another number tries again', async () => {
  /** @type {any[]} */
  const told = [];
  let ok = false;
  const c = P.ledCounter({ light: async () => { if (!ok) throw new Error('no'); }, dark: async () => {}, told: (e) => told.push(e?.message ?? null) });
  await c.set(1);
  ok = true;
  await c.set(2);
  assert.deepEqual(told, ['no', null]);
});
