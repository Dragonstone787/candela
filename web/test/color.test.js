import { test } from 'node:test';
import assert from 'node:assert/strict';
import { effectSwatch, gradientCss, hexToRgb, normHex, orderPalettes, paletteStops, rgbToHex, sampleStops } from '../js/lib/color.js';

test('hex colours', () => {
  assert.equal(normHex('#ABC'), '#aabbcc');
  assert.equal(normHex('abc', false), null);
  assert.equal(normHex(' 112233 '), '#112233');
  assert.equal(normHex(5), null);
  assert.deepEqual(hexToRgb('#ff8000'), [255, 128, 0]);
  assert.equal(rgbToHex(255, 127.6, -3), '#ff8000');
});

test('palettes', () => {
  const stops = paletteStops([{ pos: 0, color: '#000000' }, { pos: 1, color: '#ffffff' }]);
  // Half way in OKLab, as the LEDs show it (fixtures/palette-samples.json).
  assert.equal(sampleStops(stops, 0.5), '#636363');
  assert.equal(sampleStops(stops, -1), '#000000');
  assert.equal(sampleStops(stops, 2), '#ffffff');
  assert.ok(paletteStops('rainbow').length > 2);
  assert.equal(paletteStops('nope'), null);
  assert.deepEqual(orderPalettes(['fire', 'ocean', 'zzz']), ['ocean', 'fire', 'zzz']);
  assert.match(gradientCss(stops), /^linear-gradient\(to right, #000000 0\.0%, #ffffff 100\.0%\)$/);
  assert.equal(effectSwatch({ type: 'solid', color: '#123456' }), '#123456');
});

test('hex colours with alpha, HSV and contrast, for the colour picker', async () => {
  const { parseHex, toHex, parseCssColour, rgbToHsv, hsvToRgb, contrastRatio, over } = await import('../js/lib/color.js');
  assert.deepEqual(parseHex('#5B9BFF'), { r: 91, g: 155, b: 255, a: 1 });
  assert.deepEqual(parseHex('fff'), { r: 255, g: 255, b: 255, a: 1 });
  assert.deepEqual(parseHex('#0008'), { r: 0, g: 0, b: 0, a: 136 / 255 });
  assert.equal(parseHex('#12345'), null);
  assert.equal(parseHex('blue'), null);
  assert.equal(toHex({ r: 91, g: 155, b: 255, a: 0.5 }), '#5b9bff');
  assert.equal(toHex({ r: 91, g: 155, b: 255, a: 0.5 }, true), '#5b9bff80');
  assert.equal(toHex({ r: 91, g: 155, b: 255, a: 1 }, true), '#5b9bff');
  assert.deepEqual(parseCssColour('rgb(1, 2, 3)'), { r: 1, g: 2, b: 3, a: 1 });
  assert.deepEqual(parseCssColour('rgba(1, 2, 3, 0.5)'), { r: 1, g: 2, b: 3, a: 0.5 });
  assert.deepEqual(parseCssColour('rgb(1 2 3 / 50%)'), { r: 1, g: 2, b: 3, a: 0.5 });
  assert.equal(toHex(/** @type {any} */ (parseCssColour('color(srgb 1 0.5 0)'))), '#ff8000');
  assert.equal(parseCssColour('var(--x)'), null);
  for (const hex of ['#000000', '#ffffff', '#5b9bff', '#c0322e', '#187a4c', '#808080']) {
    const back = toHex(hsvToRgb(rgbToHsv(/** @type {any} */ (parseHex(hex)))));
    assert.equal(back, hex, `${hex} round-trips through HSV`);
  }
  assert.deepEqual(rgbToHsv({ r: 255, g: 0, b: 0, a: 1 }), { h: 0, s: 1, v: 1 });
  assert.equal(Math.round(rgbToHsv({ r: 0, g: 0, b: 255, a: 1 }).h), 240);
  // WCAG's own figures: black on white is 21:1; #767676 on white is the AA edge (4.54:1).
  const white = { r: 255, g: 255, b: 255, a: 1 };
  assert.equal(contrastRatio({ r: 0, g: 0, b: 0, a: 1 }, white), 21);
  assert.equal(contrastRatio(/** @type {any} */ (parseHex('#767676')), white).toFixed(2), '4.54');
  assert.equal(contrastRatio(white, white), 1);
  assert.deepEqual(over({ r: 0, g: 0, b: 0, a: 0.5 }, white), { r: 127.5, g: 127.5, b: 127.5, a: 1 });
});
