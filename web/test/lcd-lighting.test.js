import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  backdrop, backdropFor, backdropSvg, backgroundLuminance, contrast, fromLinear, hexOf, lightingNow, litLayout, luminance, pick, readable, toLinear,
} from '../js/lib/lcd-lighting.js';

const linear = (/** @type {string} */ hex) => [1, 3, 5].map((i) => toLinear(parseInt(hex.slice(i, i + 2), 16) / 255));
/** `n` lights in a row, each in the colour `at(i)` gives. */
const row = (/** @type {number} */ n, /** @type {(i: number) => string} */ at) => Array.from({ length: n }, (_, i) => ({ x: i / n, y: 0, rgb: linear(at(i)) }));
const hueOf = (/** @type {string} */ hex) => { const c = fromLinear(linear(hex)); return (Math.atan2(c.b, c.a) * 180) / Math.PI; };
// square_gauges' background, a gradient of the theme's
const GAUGES = { background: { type: 'linear_gradient', angle: 160, stops: [{ pos: 0, color: 'background' }, { pos: 1, color: 'background/58' }] }, elements: [] };

test('the colours are the service\'s for the same lights', () => {
  // As the renderer's test lights_all_one_orange_red_on_square_gauges (render/lighting.rs) has them.
  const gauges = JSON.parse(readFileSync(new URL('../../crates/candela-lcd/src/render/presets/square_gauges.json', import.meta.url), 'utf8'));
  const now = lightingNow(gauges, { from: 'all', lights: row(16, () => '#ff2000') }, {}, { width: 480, height: 480 });
  assert.deepEqual(now, { from: 'all', accent: '#ff2000', secondary: '#c51600', amount: 1 });
});

test('a colour round trip through Oklab', () => {
  for (const hex of ['#ff0000', '#00ff00', '#0000ff', '#808080', '#2fd1ff']) assert.equal(hexOf(fromLinear(linear(hex))), hex);
});

test('two halves give two colours, one colour a deeper second one', () => {
  const two = pick(row(10, (i) => (i < 5 ? '#ff0000' : '#0000ff')));
  assert.ok(two);
  assert.ok(Math.abs(hueOf(hexOf(two.accent)) - hueOf('#ff0000')) < 3, 'red first');
  assert.ok(Math.abs(hueOf(hexOf(two.secondary)) - hueOf('#0000ff')) < 3, 'blue second');
  const one = pick(row(10, () => '#00ff00'));
  assert.ok(one && one.secondary.l < one.accent.l, 'a deeper green');
  assert.equal(one.lit, 1);
});

test('white lights give white, dark ones nothing, opposite hues no grey', () => {
  const white = pick(row(8, (i) => (i === 3 ? '#ff0000' : '#ffffff')));
  assert.ok(white && Math.hypot(white.accent.a, white.accent.b) < 0.01, 'one red among white is still white');
  assert.equal(pick(row(8, () => '#050505'))?.lit, 0);
  assert.equal(lightingNow(GAUGES, { from: 'all', lights: row(8, () => '#000000') }, {}, { width: 480, height: 480 }), null);
  assert.equal(lightingNow(GAUGES, { from: 'all', lights: [] }, {}, { width: 480, height: 480 }), null);
  // Red and cyan mixed all along one half: one of them, not grey.
  const mixed = pick(row(16, (i) => (i % 2 ? '#ff0000' : '#00ffff')));
  assert.ok(mixed && Math.hypot(mixed.accent.a, mixed.accent.b) > 0.1, 'still colourful');
});

test('colours stand out from the background by 3 to 1', () => {
  const back = backgroundLuminance(GAUGES);
  for (const hex of ['#0000ff', '#200040', '#ff0000', '#00ff00', '#404040']) {
    const shown = readable(fromLinear(linear(hex)), back, true);
    assert.ok(contrast(luminance(shown), back) >= 2.99, `${hex} → ${shown}`);
    assert.ok(Math.abs(hueOf(shown) - hueOf(hex)) < 6 || hex === '#404040', `${hex} keeps its hue: ${shown}`);
  }
  // On a light theme colours go darker.
  const paper = { theme: { text: '#202020', background: '#f4f1ea' }, background: { type: 'solid', color: 'background' } };
  const dark = readable(fromLinear(linear('#ffff00')), backgroundLuminance(paper), false);
  assert.ok(luminance(dark) < luminance('#ffff00') && contrast(luminance(dark), backgroundLuminance(paper)) >= 2.99, dark);
});

test('a rainbow glides along its colours', () => {
  const rainbow = (/** @type {number} */ t) => row(24, (i) => {
    const h = ((i / 24 + t) % 1) * 6, f = h - Math.floor(h), k = Math.floor(h);
    const [r, g, b] = [[1, f, 0], [1 - f, 1, 0], [0, 1, f], [0, 1 - f, 1], [f, 0, 1], [1, 0, 1 - f]][k];
    return `#${[r, g, b].map((v) => Math.round(v * 255).toString(16).padStart(2, '0')).join('')}`;
  });
  let was = null;
  for (let t = 0; t < 1; t += 0.01) {
    const p = pick(rainbow(t));
    assert.ok(p && Math.hypot(p.accent.a, p.accent.b) > 0.08, `colourful at ${t}`);
    const h = (Math.atan2(p.accent.b, p.accent.a) * 180) / Math.PI;
    if (was !== null) assert.ok(Math.min(Math.abs(h - was), 360 - Math.abs(h - was)) < 12, `a step of ${h - was}° at ${t}`);
    was = h;
  }
});

test('decorations follow the lighting, thresholds and fixed colours keep theirs', () => {
  const layout = {
    elements: [
      { type: 'ring', value: 'cpu.load', colors: [{ pos: 0, color: 'good' }, { pos: 0.6, color: 'warn' }, { pos: 0.85, color: 'critical/50' }], thresholds: [{ above: 90, color: 'critical' }] },
      { type: 'bar', value: 'gpu.load' },
      { type: 'bar', value: 'ram', colors: [{ pos: 0, color: '#123456' }] },
      { type: 'value', value: 'cpu.temp', color: 'good' },
      { type: 'sparkline', value: 'cpu.temp', color: 'accent', fill: 'good/20' },
    ],
  };
  const out = litLayout(layout, { accent: '#ff0000', secondary: '#800000', amount: 1 });
  assert.equal(out.theme.accent, '#ff0000');
  assert.equal(out.theme.secondary, '#800000');
  assert.deepEqual(out.elements[0].colors.map((/** @type {any} */ s) => s.color), ['#ff0000', '#c00000', '#80000080']);
  assert.deepEqual(out.elements[0].thresholds, [{ above: 90, color: 'critical' }], 'a warning keeps its colour');
  assert.deepEqual(out.elements[1].colors, [{ pos: 0, color: 'accent' }], 'one without colours takes the accent');
  assert.equal(out.elements[2].colors[0].color, '#123456', 'a fixed colour stays');
  assert.equal(out.elements[3].color, 'good', 'a number keeps its colour');
  assert.equal(out.elements[4].fill, '#80000033', 'good stands for a second line: the lights’ second colour');
  assert.equal(layout.elements[0].colors[0].color, 'good', 'the layout itself is left as it was');
  // Half of the way: half of each.
  const half = litLayout(layout, { accent: '#ff0000', secondary: '#800000', amount: 0.5 });
  assert.equal(half.theme.accent, '#976980');
  assert.equal(litLayout(layout, { accent: '#ff0000', secondary: '#800000', amount: 0 }), layout);
  assert.equal(litLayout(layout, null), layout);
});

test('two lines of a chart stay two colours, each with its dot and title', () => {
  const layout = { elements: [
    { type: 'circle', fill: 'accent' }, { type: 'circle', fill: 'good' }, { type: 'text', text: 'GPU', color: 'good' }, { type: 'text', text: 'LAST', color: 'label' },
    { type: 'sparkline', value: 'gpu.temp', color: 'good' }, { type: 'sparkline', value: 'cpu.temp', color: 'accent' }, { type: 'sparkline', value: 'gpu.hotspot', color: 'warn' },
  ] };
  const colours = (/** @type {string} */ accent, /** @type {string} */ secondary) => litLayout(layout, { accent, secondary, amount: 1 }).elements.map((/** @type {any} */ e) => e.fill ?? e.color);
  const two = '#0080ff';
  assert.deepEqual(colours('#ff0000', two), ['accent', two, two, 'label', two, 'accent', '#ff0000'], 'the lights’ second colour where they have one');
  const [, red] = colours('#ff2000', '#c51600'), [, white] = colours('#ffffff', '#d0d0d0');
  const apart = (/** @type {string} */ p, /** @type {string} */ q) => { const [x, y] = [p, q].map((c) => fromLinear(linear(c))); return Math.hypot(x.l - y.l, x.a - y.a, x.b - y.b); };
  assert.ok(apart('#ff2000', red) > 0.1 && apart('#ffffff', white) > 0.1, `${red} ${white}`);
  const alone = { elements: [{ type: 'text', text: 'GPU', color: 'label' }, { type: 'sparkline', value: 'gpu.temp', color: 'good' }] };
  assert.equal(litLayout(alone, { accent: '#ff2000', secondary: '#c51600', amount: 1 }).elements[1].color, '#ff2000', 'on its own it is the first line');
});

test('the lights as the background: dim, light on light themes, never over a picture', () => {
  const cells = backdrop(row(8, (i) => (i < 4 ? '#ff0000' : '#0000ff')), 6, 4);
  assert.equal(cells.length, 24);
  assert.ok(cells.every((c) => luminance(c) <= 0.0201), 'dim enough for text');
  assert.ok(parseInt(cells[0].slice(1, 3), 16) > parseInt(cells[0].slice(5, 7), 16), 'red on the left');
  assert.ok(parseInt(cells[5].slice(5, 7), 16) > parseInt(cells[5].slice(1, 3), 16), 'blue on the right');
  const paper = { theme: { text: '#202020' } };
  assert.ok(backdropFor(paper, cells).every((c) => luminance(c) > 0.4), 'light behind dark text');
  const svg = backdropSvg(GAUGES, { cols: 6, rows: 4, colors: cells }, 480, 320, 1, 'b1');
  assert.equal((svg.match(/<rect/g) || []).length, 24);
  assert.match(svg, /feGaussianBlur/);
  assert.equal(backdropSvg({ background: { type: 'image', image: 'a.png' } }, { cols: 6, rows: 4, colors: cells }, 480, 320, 1, 'b2'), '');
  const now = lightingNow(GAUGES, { from: 'all', lights: row(8, () => '#ff0000') }, { background: true }, { width: 480, height: 240 });
  assert.deepEqual([now?.backdrop?.cols, now?.backdrop?.rows], [24, 12]);
});
