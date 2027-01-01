import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  applyTheme, boxOf, colorCss, DEFAULT_THEME, freeGroupName, groupShows, KINDS, membersOf, moveBy, newElement, removeGroup,
  renameGroup, reorder, resizeTo, roleColor, roleFor, roleOf, shapedBox, snap, themeOf, unionBox,
  colorAt, fillTime, formatNumber, gradientEnds, sparkPoints, align as alignAll, scaledElement, timeFields, timeValues, unitSize,
} from '../js/lib/lcd-design.js';

const SQUARE = { w: 480, h: 480 };
const WIDE = { w: 1920, h: 480 };
const near = (a, b, eps = 1e-3) => assert.ok(Math.abs(a - b) < eps, `${a} ≈ ${b}`);

test('theme colours are named, faded and drawn in the theme', () => {
  assert.deepEqual(roleOf('accent'), { role: 'accent', alpha: 1 });
  assert.deepEqual(roleOf('label/25'), { role: 'label', alpha: 0.25 });
  assert.equal(roleOf('#ff0000'), null);
  assert.equal(roleOf('purple'), null);
  assert.equal(roleColor('text', 1), 'text');
  assert.equal(roleColor('text', 0.06), 'text/6');
  const theme = { ...DEFAULT_THEME, accent: '#ff0000' };
  assert.equal(colorCss('accent', theme), '#ff0000');
  assert.equal(colorCss('accent/50', theme), '#ff000080');
  assert.equal(colorCss('#00ff0080', theme), '#00ff0080');
  assert.equal(colorCss(undefined, theme, '#fff'), '#fff');
  assert.deepEqual(themeOf({}), DEFAULT_THEME);
  assert.equal(themeOf({ theme: { accent: '#123456' } }).text, '#ffffff', 'unset theme colours are the default’s');
  // Where gradients end: the theme's own, or its background at 47 % over black.
  assert.equal(colorCss('background_end', { background: '#eef3f8', background_end: '#e2e9f1' }), '#e2e9f1');
  assert.equal(colorCss('background_end', { background: '#203040' }), '#0f171e');
  assert.equal(themeOf({ theme: { background: '#203040' } }).background_end, '#0f171e');
});

test('fixed colours turn into the theme colour that stands for them', () => {
  assert.equal(roleFor('#ffffff'), 'text');
  assert.equal(roleFor('#ffffff09'), 'text/4');
  assert.equal(roleFor('#8fa3c0'), 'label', 'the presets’ blue-grey labels');
  assert.equal(roleFor('#9a9a9a'), 'label');
  assert.equal(roleFor('#07090d'), 'background');
  assert.equal(roleFor('#ff3b6b'), 'accent');
  assert.equal(roleFor('label/40'), 'label/40', 'a theme colour stays');
});

test('applying a theme makes the whole layout take it, a picture behind it kept', () => {
  const preset = {
    name: 'Two gauges',
    background: { type: 'linear_gradient', angle: 160, stops: [{ pos: 0, color: '#141a24' }, { pos: 1, color: '#07090d' }] },
    elements: [
      { type: 'rect', rect: [0, 0, 1, 0.5], fill: '#ffffff09', corner: 0.04 },
      { type: 'ring', value: 'cpu.temp', center: [0.5, 0.3], radius: 0.2, thickness: 0.04, gradient: true, colors: [{ pos: 0, color: '#2fd1ff' }, { pos: 1, color: '#ff3b6b' }] },
      { type: 'value', value: 'cpu.temp', pos: [0.5, 0.3], size: 0.14, color: '#ffffff', label_color: '#8fa3c0' },
      { type: 'text', text: 'CPU', pos: [0.5, 0.5], size: 0.06, color: '#9a9a9a' },
      { type: 'text', text: '{cpu.load}%', pos: [0.5, 0.6], size: 0.06 },
      { type: 'sparkline', value: 'gpu.power', rect: [0.1, 0.8, 0.8, 0.1], color: '#ff6a3d', fill: '#ff6a3d40' },
      { type: 'clock', center: [0.5, 0.5], radius: 0.3, color: '#ffffff', second_color: '#ff3b6b', ticks: '#ffffff80' },
    ],
  };
  const theme = { name: 'Ember', accent: '#ff6a3d', secondary: '#ffd23f', text: '#fff4e8', label: '#c9a48a', background: '#140b08', font: 'bold', corners: 'soft', extra: 1 };
  const out = applyTheme(preset, theme);
  assert.notEqual(out, preset, 'a copy');
  assert.equal(preset.elements[1].colors.length, 2, 'the preset itself is untouched');
  assert.deepEqual(out.theme, { name: 'Ember', accent: '#ff6a3d', secondary: '#ffd23f', text: '#fff4e8', label: '#c9a48a', background: '#140b08', font: 'bold', corners: 'soft' });
  assert.deepEqual(out.background, { type: 'solid', color: 'background' });
  const [rect, ring, value, label, text, spark, clock] = out.elements;
  assert.equal(rect.fill, 'text/4');
  assert.equal(ring.colors, undefined, 'the ring runs from accent to secondary');
  assert.equal(ring.gradient, true);
  assert.equal(value.color, undefined);
  assert.equal(value.label_color, undefined);
  assert.equal(label.color, 'label');
  assert.equal(text.color, undefined);
  assert.deepEqual([spark.color, spark.fill], ['accent', 'accent/25']);
  assert.deepEqual([clock.color, clock.second_color, clock.ticks], [undefined, 'accent', 'label/50']);
  const pictured = applyTheme({ background: { type: 'image', image: 'abc', fit: 'cover', dim: 0.3 }, elements: [] }, theme);
  assert.deepEqual(pictured.background, { type: 'image', image: 'abc', fit: 'cover', dim: 0.3 });
});

test('element boxes: round ones around their centre, text by its alignment', () => {
  const ring = { type: 'ring', center: [0.5, 0.5], radius: 0.2, thickness: 0.04 };
  const b = boxOf(ring, SQUARE);
  [0.28, 0.28, 0.72, 0.72].forEach((v, i) => near(b[i], v));
  const w = boxOf(ring, WIDE);
  near(w[2] - w[0], 0.44 / 4, 1e-6);
  near(w[3] - w[1], 0.44, 1e-6);
  const left = boxOf({ type: 'text', text: 'CPU', pos: [0.1, 0.5], size: 0.06, align: 'left' }, SQUARE);
  near(left[0], 0.1);
  assert.ok(left[2] > 0.2);
  const right = boxOf({ type: 'text', text: 'CPU', pos: [0.9, 0.5], size: 0.06, align: 'right' }, SQUARE);
  near(right[2], 0.9);
  const bar = boxOf({ type: 'bar', rect: [0.1, 0.2, 0.5, 0.05] }, SQUARE);
  assert.deepEqual(bar, [0.1, 0.2, 0.6, 0.25]);
  const v = boxOf({ type: 'value', pos: [0.5, 0.5], size: 0.2, label: 'CPU' }, SQUARE);
  assert.ok(v[1] < 0.5 - 0.07 && v[3] > 0.5, 'a label above makes the box taller upwards');
  assert.deepEqual(unionBox([[0, 0.1, 0.2, 0.3], [0.1, 0, 0.5, 0.2]]), [0, 0, 0.5, 0.3]);
  for (const k of KINDS) assert.equal(boxOf(newElement(k), SQUARE).length, 4, k);
});

test('moving, resizing and the grid', () => {
  const ring = { type: 'ring', center: [0.5, 0.5], radius: 0.2, thickness: 0.04 };
  moveBy(ring, 0.1, -0.05);
  assert.deepEqual(ring.center, [0.6, 0.45]);
  resizeTo(ring, [0.1, 0.1, 0.5, 0.9], SQUARE);
  assert.deepEqual(ring.center, [0.3, 0.5]);
  near(ring.radius, 0.18, 1e-6);
  const bar = { type: 'bar', rect: [0.1, 0.2, 0.5, 0.05] };
  moveBy(bar, 0.05, 0.05);
  assert.deepEqual(bar.rect, [0.15, 0.25, 0.5, 0.05]);
  resizeTo(bar, [0.1, 0.1, 0.9, 0.2], SQUARE);
  assert.deepEqual(bar.rect, [0.1, 0.1, 0.8, 0.1]);
  const text = { type: 'text', text: 'Hello', pos: [0.5, 0.5], size: 0.05 };
  const before = boxOf(text, SQUARE);
  resizeTo(text, [before[0], before[1], before[2], before[1] + (before[3] - before[1]) * 2], SQUARE);
  near(text.size, 0.1);
  const value = { type: 'value', value: 'x', pos: [0.5, 0.5], size: 0.1, label: 'CPU' };
  const vb = boxOf(value, SQUARE);
  resizeTo(value, vb, SQUARE);
  boxOf(value, SQUARE).forEach((x, i) => near(x, vb[i]));
  assert.equal(snap(0.237, 0.05), 0.25);
  assert.equal(snap(0.237, 0), 0.237);
});

test('drawing order and groups', () => {
  const list = ['a', 'b', 'c', 'd'];
  assert.equal(reorder(list, 1, 'up'), 2);
  assert.deepEqual(list, ['a', 'c', 'b', 'd']);
  assert.equal(reorder(list, 2, 'top'), 3);
  assert.equal(reorder(list, 3, 'bottom'), 0);
  assert.deepEqual(list, ['b', 'a', 'c', 'd']);
  assert.equal(reorder(list, 0, 'down'), 0);

  const layout = { groups: [{ name: 'Group 1' }], elements: [{ type: 'text', group: 'Group 1' }, { type: 'text' }, { type: 'bar', group: 'Group 1' }] };
  assert.deepEqual(membersOf(layout, 'Group 1'), [0, 2]);
  assert.equal(freeGroupName(layout), 'Group 2');
  assert.ok(renameGroup(layout, 'Group 1', ' In games '));
  assert.deepEqual(layout.elements.map((e) => e.group), ['In games', undefined, 'In games']);
  layout.groups.push({ name: 'Other' });
  assert.ok(!renameGroup(layout, 'Other', 'In games'), 'two groups never share a name');
  assert.ok(!renameGroup(layout, 'Other', '  '));
  removeGroup(layout, 'In games');
  assert.deepEqual(layout.groups, [{ name: 'Other' }]);
  assert.ok(layout.elements.every((e) => !('group' in e)));
  removeGroup(layout, 'Other');
  assert.equal(layout.groups, undefined, 'no groups left: none saved');

  const only = { name: 'g', when: 'only', programs: ['cs2.exe'] };
  assert.equal(groupShows(only, []), false);
  assert.equal(groupShows(only, ['CS2']), true, 'case and .exe don’t matter, as in the service');
  assert.equal(groupShows({ ...only, when: 'except' }, ['cs2']), false);
  assert.equal(groupShows({ name: 'g' }, []), true);
  assert.equal(groupShows({ name: 'g', hidden: true }, []), false);
});

test('several elements line up, spread out and are found under a point', async () => {
  const { align, distribute, stackAt, within, suitsOf, boundElement, bindTo, pasteCopies } = await import('../js/lib/lcd-design.js');
  const list = [
    { type: 'bar', value: 'a', rect: [0.1, 0.1, 0.2, 0.05] },
    { type: 'bar', value: 'b', rect: [0.5, 0.3, 0.1, 0.05] },
    { type: 'bar', value: 'c', rect: [0.3, 0.5, 0.3, 0.05] },
  ];
  align(list, [0, 1, 2], 'left', SQUARE);
  assert.deepEqual(list.map((e) => e.rect[0]), [0.1, 0.1, 0.1]);
  align(list, [0, 1, 2], 'right', SQUARE);
  assert.deepEqual(list.map((e) => Math.round((e.rect[0] + e.rect[2]) * 1000)), [400, 400, 400]);
  distribute(list, [0, 1, 2], 'down', SQUARE);
  const gaps = [list[1].rect[1] - list[0].rect[1] - 0.05, list[2].rect[1] - list[1].rect[1] - 0.05];
  near(gaps[0], gaps[1]);
  near(list[0].rect[1], 0.1);
  near(list[2].rect[1], 0.5);
  // A big box over a small one: clicked, the top one first, then the one beneath.
  const stack = [{ type: 'bar', value: 'x', rect: [0.4, 0.4, 0.1, 0.1] }, { type: 'rect', rect: [0, 0, 1, 1] }];
  assert.deepEqual(stackAt(stack, 0.45, 0.45, SQUARE), [1, 0]);
  assert.deepEqual(stackAt(stack, 0.1, 0.1, SQUARE), [1]);
  assert.deepEqual(within(stack, [0.42, 0.42, 0.6, 0.6], SQUARE), [0, 1]);
  assert.equal(suitsOf({ w: 480, h: 480, round: true }), 'round');
  assert.equal(suitsOf({ w: 720, h: 1280 }), 'tall');
  assert.equal(suitsOf(WIDE), 'wide');
  // Dropped from the data browser: bound, with the value's range and unit.
  const g = boundElement('ring', 'cpu.temp', { unit: '°C', min: 0, max: 100 }, 0.3, 0.4, SQUARE);
  assert.deepEqual([g.type, g.value, g.min, g.max, g.center], ['ring', 'cpu.temp', 0, 100, [0.3, 0.4]]);
  const n = boundElement('value', 'sensor:v', { unit: 'V', decimals: 2, min: 0, max: 2 }, 0.5, 0.5, SQUARE, 'Vcore');
  assert.deepEqual([n.unit, n.decimals, n.label], ['V', 2, 'Vcore']);
  bindTo(n, 'cpu.temp', { unit: '°C', decimals: 0, min: 0, max: 100 });
  assert.deepEqual([n.value, n.unit, n.decimals, n.max], ['cpu.temp', '°', undefined, 100]);
  // Pasted: moved off the originals in the same layout, groups it lacks dropped.
  const [p] = pasteCopies([{ type: 'bar', value: 'a', rect: [0.1, 0.1, 0.2, 0.05], group: 'CPU' }], { groups: [] }, true);
  assert.deepEqual([p.rect[0], p.group], [0.13, undefined]);
});

test('applying a theme keeps colours that already are the theme’s', () => {
  const out = applyTheme({ elements: [
    { type: 'ring', value: 'x', colors: [{ pos: 0, color: 'good' }, { pos: 1, color: 'critical' }] },
    { type: 'ring', value: 'x', colors: [{ pos: 0, color: '#ff0000' }] },
    { type: 'value', value: 'x', color: 'warn', plate: { color: '#ffffff10' } },
  ] }, { ...DEFAULT_THEME, name: 'X' });
  assert.equal(out.elements[0].colors.length, 2);
  assert.equal(out.elements[1].colors, undefined);
  assert.equal(out.elements[2].color, 'warn');
  assert.equal(out.elements[2].plate.color, 'text/6');
  assert.deepEqual(boxOf({ type: 'text', text: 'A', pos: [0.5, 0.5], size: 0.1, plate: { padding: 0.05 } }, SQUARE)[0] < boxOf({ type: 'text', text: 'A', pos: [0.5, 0.5], size: 0.1 }, SQUARE)[0] - 0.04, true);
});

// The designer draws what the screen shows (crates/candela-lcd/src/render): the
// same date and time, colours mixed the same way, zoom and text size the same.
test('the designer writes the time and date as the screen does', () => {
  const at = new Date(2026, 11, 30, 14, 5, 9); // a Wednesday
  const day = timeFields(at, { twelve: false, monthFirst: false });
  assert.equal(fillTime('{time}', day), '14:05');
  assert.equal(fillTime('{time:12} {time.ampm:12}', day), '2:05 PM');
  assert.equal(fillTime('{date}', day), 'Wed 30 Dec');
  assert.equal(fillTime('{date.weekday:3}, {date.month} {date.day} {date.year}', day), 'Wed, December 30 2026');
  assert.equal(fillTime('{time.second}', day), '09');
  const us = timeFields(new Date(2026, 0, 1, 0, 7), { twelve: true, monthFirst: true });
  assert.equal(fillTime('{time} {time.ampm}', us), '12:07 AM');
  assert.equal(fillTime('{time:24}', us), '00:07');
  assert.equal(fillTime('{date}', us), 'Thu, Jan 1');
  // Signals and escaped braces are left for fillTemplate().
  assert.equal(fillTime('{cpu.temp} {{time}} {time.minute}', day), '{cpu.temp} {{time}} 05');
  assert.deepEqual(timeValues(at), { 'time.hour': 14, 'time.minute': 5, 'time.second': 9, 'date.day': 30, 'date.month': 12, 'date.year': 2026 });
});

test('the designer mixes colour stops, writes numbers and sizes units as the screen does', () => {
  const stops = [{ pos: 0, color: '#000000' }, { pos: 0.5, color: '#ff0000' }, { pos: 1, color: '#0000ff' }];
  assert.equal(colorAt(stops, -1, '#fff'), '#000000');
  assert.equal(colorAt(stops, 0.25, '#fff'), '#800000');
  assert.equal(colorAt(stops, 0.75, '#fff'), '#800080');
  assert.equal(colorAt(stops, 2, '#fff'), '#0000ff');
  assert.equal(colorAt([], 0.5, '#123456'), '#123456');
  assert.equal(formatNumber(41.96, 0), '42');
  assert.equal(formatNumber(-0.04, 1), '0.0');
  assert.equal(formatNumber(undefined, 0), '--');
  assert.deepEqual(unitSize('°C'), { size: 0.5, gap: 0.03 });
  assert.deepEqual(unitSize('%'), { size: 0.42, gap: 0.05 });
  assert.deepEqual(unitSize('W', 0.1), { size: 0.42, gap: 0.1 });
});

test('the designer zooms elements around the middle and grows text as the screen does', () => {
  const value = { type: 'value', pos: [0.25, 0.5], size: 0.1, max_width: 0.4, plate: { padding: 0.02 } };
  const v = scaledElement(value, 1.5, 2);
  near(v.pos[0], 0.125); near(v.pos[1], 0.5);
  near(v.size, 0.3); near(v.max_width, 0.6); near(v.plate.padding, 0.06);
  assert.equal(value.size, 0.1, 'the layout itself stays');
  const bar = scaledElement({ type: 'bar', rect: [0.1, 0.8, 0.8, 0.05] }, 0.5, 2);
  bar.rect.forEach((x, i) => near(x, [0.3, 0.65, 0.4, 0.025][i]));
  const ring = scaledElement({ type: 'ring', center: [0.5, 0.5], radius: 0.4, thickness: 0.05 }, 2, 1);
  near(ring.radius, 0.8); near(ring.thickness, 0.1);
  assert.equal(scaledElement(value, 1, 1), value);
});

test('a picture with a shape fills the largest box of it, as the service draws it', () => {
  assert.deepEqual(shapedBox({}, [0, 0, 100, 200]), [0, 0, 100, 200]);
  assert.deepEqual(shapedBox({ aspect: 1 }, [0, 0, 100, 200]), [0, 50, 100, 100]);
  assert.deepEqual(shapedBox({ aspect: 1, place: 'top' }, [0, 0, 100, 200]), [0, 0, 100, 100]);
  assert.deepEqual(shapedBox({ aspect: 1, place: 'bottom' }, [0, 0, 100, 200]), [0, 100, 100, 100]);
  assert.deepEqual(shapedBox({ aspect: 1 }, [0, 0, 300, 100]), [100, 0, 100, 100]);
});

test('a sparkline is drawn from its samples as the screen draws it', () => {
  const r = { x: 0, y: 0, w: 100, h: 50, line: 2 };
  assert.deepEqual(sparkPoints([5], r, { samples: 11 }), [], 'one value: nothing yet');
  const pts = sparkPoints([0, 10, null, 5], r, { samples: 11 });
  // The newest at the right edge, a tenth of the width apart; lowest at the bottom.
  assert.deepEqual(pts.map((p) => p[0]), [80, 90, 100]);
  assert.deepEqual(pts.map((p) => p[1]), [49, 1, 25]);
  // A fixed range, and only the last `samples`.
  assert.deepEqual(sparkPoints([0, 20, 30, 40], r, { samples: 2, min: 0, max: 40 }).map((p) => p[1]), [13, 1]);
  // A range of its own is at least 5 for a temperature, 10 for a percentage, a tenth of the value
  // otherwise, or the graph's own least span: a small wobble stays small.
  const ys = (e, v) => sparkPoints(v, r, { samples: 2, ...e }).map((p) => Math.round(p[1]));
  assert.deepEqual(ys({ value: 'aio.coolant_temp' }, [30, 31]), [30, 20]);
  assert.deepEqual(ys({ value: 'cpu.load' }, [30, 31]), [27, 23]);
  assert.deepEqual(ys({ value: 'gpu.power' }, [100, 100]), [25, 25]);
  assert.deepEqual(ys({ value: 'cpu.load', min_span: 0 }, [30, 31]), [49, 1]);
  assert.deepEqual(ys({ value: 'cpu.load', min: 30 }, [30, 31]), [49, 44]);
  // All the same: in the middle.
  assert.deepEqual(sparkPoints([7, 7], r, { samples: 2 }).map((p) => p[1]), [25, 25]);
});

test('a gradient goes along its angle across its own rectangle', () => {
  assert.deepEqual(gradientEnds(10, 20, 100, 50, 180).map(Math.round), [60, 20, 60, 70]);
  assert.deepEqual(gradientEnds(10, 20, 100, 50, 90).map(Math.round), [10, 45, 110, 45]);
});

test('boxes and aligning go by the words as measured when the page measures them', () => {
  const a = { type: 'text', text: 'iii', pos: [0.5, 0.2], size: 0.1, align: 'left' };
  const b = { type: 'text', text: 'WWWWWW', pos: [0.3, 0.5], size: 0.1, align: 'left' };
  // Measured: "iii" 0.3 wide, the other 0.1, whatever the guess says.
  const measure = (e) => (e.text === 'iii' ? 0.3 : 0.1);
  near(boxOf(a, SQUARE, measure)[2] - boxOf(a, SQUARE, measure)[0], 0.3);
  near(boxOf(b, SQUARE, measure)[2] - boxOf(b, SQUARE, measure)[0], 0.1);
  const list = [structuredClone(a), structuredClone(b)];
  alignAll(list, [0, 1], 'right', SQUARE, measure);
  near(boxOf(list[0], SQUARE, measure)[2], boxOf(list[1], SQUARE, measure)[2]);
  // Without it, the guess as before.
  assert.ok(boxOf(b, SQUARE)[2] - boxOf(b, SQUARE)[0] > 0.3);
});
