import { test } from 'node:test';
import assert from 'node:assert/strict';
import { alignmentPositions, dataCodewords, formatBits, qrCode, qrPath, rsGenerator, rsRemainder, versionBits } from '../js/lib/qr.js';

test('each version holds the data codewords the standard gives', () => {
  /** Data codewords by version: L, M, Q, H (ISO/IEC 18004, table 7). */
  const TABLE = {
    1: [19, 16, 13, 9], 2: [34, 28, 22, 16], 3: [55, 44, 34, 26], 4: [80, 64, 48, 36], 5: [108, 86, 62, 46],
    6: [136, 108, 76, 60], 7: [156, 124, 88, 66], 10: [274, 216, 154, 122], 40: [2956, 2334, 1666, 1276],
  };
  for (const [v, want] of Object.entries(TABLE)) {
    assert.deepEqual(['L', 'M', 'Q', 'H'].map((e) => dataCodewords(Number(v), /** @type {any} */ (e))), want, `version ${v}`);
  }
});

test('Reed–Solomon: the error codewords of a known message', () => {
  // "HELLO WORLD" at 1-M, as worked through in the usual tutorials.
  const data = [32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17];
  assert.deepEqual([...rsRemainder(data, rsGenerator(10))], [196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
});

test('format and version information, and where the alignment patterns go', () => {
  assert.equal(formatBits('M', 0), 0b101010000010010);
  assert.equal(formatBits('L', 0), 0b111011111000100);
  assert.equal(formatBits('Q', 0), 0b011010101011111);
  assert.equal(formatBits('H', 0), 0b001011010001001);
  assert.equal(formatBits('L', 7), 0b110100101110110);
  assert.equal(versionBits(7), 0x07c94);
  assert.equal(versionBits(8), 0x085bc);
  assert.equal(versionBits(40), 0x28c69);
  assert.deepEqual(alignmentPositions(1), []);
  assert.deepEqual(alignmentPositions(2), [6, 18]);
  assert.deepEqual(alignmentPositions(7), [6, 22, 38]);
  assert.deepEqual(alignmentPositions(32), [6, 34, 60, 86, 112, 138]);
  assert.deepEqual(alignmentPositions(36), [6, 24, 50, 76, 102, 128, 154]);
  assert.deepEqual(alignmentPositions(40), [6, 30, 58, 86, 114, 142, 170]);
});

test('a code: the smallest version that holds the text, its finders, timing and format', () => {
  const url = 'http://192.168.1.20:7777/#/pair?code=4821-9930';
  const code = qrCode(url, { ecl: 'M' });
  assert.equal(code.version, 4, `${url.length} bytes at M`);
  assert.equal(code.size, 33);
  assert.ok(code.mask >= 0 && code.mask <= 7);
  // The finders: a dark ring, a light ring, a dark centre of three.
  for (const [x0, y0] of [[0, 0], [code.size - 7, 0], [0, code.size - 7]]) {
    for (let y = 0; y < 7; y++) {
      for (let x = 0; x < 7; x++) {
        const d = Math.max(Math.abs(x - 3), Math.abs(y - 3));
        assert.equal(code.dark(x0 + x, y0 + y), d !== 2, `finder at ${x0},${y0}`);
      }
    }
  }
  for (let i = 8; i < code.size - 8; i++) assert.equal(code.dark(i, 6), i % 2 === 0, 'timing');
  assert.ok(code.dark(8, code.size - 8), 'the dark module');
  // The format information, read back from both copies.
  let a = 0;
  let b = 0;
  const first = [[8, 0], [8, 1], [8, 2], [8, 3], [8, 4], [8, 5], [8, 7], [8, 8], [7, 8], [5, 8], [4, 8], [3, 8], [2, 8], [1, 8], [0, 8]];
  first.forEach(([x, y], i) => { a |= (code.dark(x, y) ? 1 : 0) << i; });
  for (let i = 0; i < 8; i++) b |= (code.dark(code.size - 1 - i, 8) ? 1 : 0) << i;
  for (let i = 8; i < 15; i++) b |= (code.dark(8, code.size - 15 + i) ? 1 : 0) << i;
  assert.equal(a, formatBits('M', code.mask));
  assert.equal(b, a);
});

test('more error correction needs a bigger symbol; a fixed mask is kept; too long a text is refused', () => {
  const text = 'Candela pairing';
  assert.deepEqual(['L', 'M', 'Q', 'H'].map((e) => qrCode(text, { ecl: /** @type {any} */ (e) }).version), [1, 2, 2, 3]);
  assert.equal(qrCode(text, { mask: 5 }).mask, 5);
  assert.equal(qrCode('é'.repeat(10), { ecl: 'L' }).version, 2, 'UTF-8: two bytes each');
  assert.equal(qrCode('x'.repeat(2953), { ecl: 'L' }).version, 40, 'the most a code holds');
  assert.throws(() => qrCode('x'.repeat(2954), { ecl: 'L' }), RangeError);
});

test('the path draws each run of dark modules once, inside the quiet zone', () => {
  const code = qrCode('A', { ecl: 'L', mask: 0 });
  const d = qrPath(code);
  assert.match(d, /^M4 4h7v1h-7z/, 'the top left finder starts the first row');
  let area = 0;
  for (const m of d.matchAll(/h(\d+)v1/g)) area += Number(m[1]);
  let dark = 0;
  for (let y = 0; y < code.size; y++) for (let x = 0; x < code.size; x++) dark += code.dark(x, y) ? 1 : 0;
  assert.equal(area, dark);
});
