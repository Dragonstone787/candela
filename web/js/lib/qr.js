// @ts-check
// QR codes (no DOM), written from the standard (ISO/IEC 18004): text in byte
// mode (UTF-8), error correction L, M, Q or H, versions 1 to 40, and the mask
// with the lowest penalty. <cd-qr> draws one: the pairing address for a phone.

/** @typedef {'L' | 'M' | 'Q' | 'H'} Ecl */
/** @typedef {{ version: number, size: number, ecl: Ecl, mask: number, dark: (x: number, y: number) => boolean }} QrCode */

/** The two bits of each level in the format information, and its row in the tables. */
const LEVEL = /** @type {Record<Ecl, { bits: number, row: number }>} */ ({ L: { bits: 1, row: 0 }, M: { bits: 0, row: 1 }, Q: { bits: 3, row: 2 }, H: { bits: 2, row: 3 } });

/** Error correction codewords per block, by level and version (index 0 unused). */
const ECC_PER_BLOCK = [
  [0, 7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
  [0, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
  [0, 13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
  [0, 17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
];
/** Error correction blocks, by level and version (index 0 unused). */
const BLOCKS = [
  [0, 1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
  [0, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
  [0, 1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
  [0, 1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81],
];

/* ─── Reed–Solomon over GF(256), x⁸ + x⁴ + x³ + x² + 1 ─── */

/** @param {number} a @param {number} b */
function gfMul(a, b) {
  let out = 0;
  for (let i = 7; i >= 0; i--) {
    out = (out << 1) ^ ((out >>> 7) * 0x11d);
    out ^= ((b >>> i) & 1) * a;
  }
  return out & 0xff;
}

/** The generator of `degree` error codewords: the product of (x − 2^i), highest power first, without its leading 1. @param {number} degree */
export function rsGenerator(degree) {
  const g = new Uint8Array(degree);
  g[degree - 1] = 1;
  let root = 1;
  for (let i = 0; i < degree; i++) {
    for (let j = 0; j < degree; j++) {
      g[j] = gfMul(g[j], root);
      if (j + 1 < degree) g[j] ^= g[j + 1];
    }
    root = gfMul(root, 0x02);
  }
  return g;
}

/**
 * The error correction codewords of `data`: the remainder of its division by the generator.
 * @param {ArrayLike<number>} data
 * @param {Uint8Array} generator
 */
export function rsRemainder(data, generator) {
  const out = new Uint8Array(generator.length);
  for (const b of Array.from(data)) {
    const factor = b ^ out[0];
    out.copyWithin(0, 1);
    out[out.length - 1] = 0;
    for (let i = 0; i < out.length; i++) out[i] ^= gfMul(generator[i], factor);
  }
  return out;
}

/* ─── The function patterns ─── */

/** Where the alignment patterns' centres are, along each axis. @param {number} version */
export function alignmentPositions(version) {
  if (version === 1) return [];
  const count = Math.floor(version / 7) + 2;
  const last = version * 4 + 17 - 7;
  const step = version === 32 ? 26 : Math.ceil((version * 4 + 4) / (count * 2 - 2)) * 2;
  const out = [6];
  for (let i = count - 2; i >= 0; i--) out.push(last - i * step);
  return out;
}

/**
 * The format information (15 bits): the level and the mask, with its BCH code,
 * masked as the standard says.
 * @param {Ecl} ecl @param {number} mask
 */
export function formatBits(ecl, mask) {
  const data = (LEVEL[ecl].bits << 3) | mask;
  let rem = data;
  for (let i = 0; i < 10; i++) rem = (rem << 1) ^ ((rem >>> 9) * 0x537);
  return ((data << 10) | rem) ^ 0x5412;
}

/** The version information (18 bits, versions 7 and up). @param {number} version */
export function versionBits(version) {
  let rem = version;
  for (let i = 0; i < 12; i++) rem = (rem << 1) ^ ((rem >>> 11) * 0x1f25);
  return (version << 12) | rem;
}

/** A symbol being drawn: its modules and which of them the function patterns take. */
class Grid {
  /** @param {number} version */
  constructor(version) {
    this.version = version;
    this.size = version * 4 + 17;
    this.dark = new Uint8Array(this.size * this.size);
    this.fixed = new Uint8Array(this.size * this.size);
    this.#patterns();
  }

  /** @param {number} x @param {number} y @param {boolean} dark */
  set(x, y, dark) {
    const i = y * this.size + x;
    this.dark[i] = dark ? 1 : 0;
    this.fixed[i] = 1;
  }

  #patterns() {
    const { size } = this;
    for (let i = 0; i < size; i++) {
      this.set(6, i, i % 2 === 0);
      this.set(i, 6, i % 2 === 0);
    }
    // Finders with their light separators.
    for (const [cx, cy] of [[3, 3], [size - 4, 3], [3, size - 4]]) {
      for (let dy = -4; dy <= 4; dy++) {
        for (let dx = -4; dx <= 4; dx++) {
          const x = cx + dx;
          const y = cy + dy;
          const d = Math.max(Math.abs(dx), Math.abs(dy));
          if (x >= 0 && x < size && y >= 0 && y < size) this.set(x, y, d !== 2 && d !== 4);
        }
      }
    }
    const at = alignmentPositions(this.version);
    for (let i = 0; i < at.length; i++) {
      for (let j = 0; j < at.length; j++) {
        // None over a finder.
        if ((i === 0 && j === 0) || (i === 0 && j === at.length - 1) || (i === at.length - 1 && j === 0)) continue;
        for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) this.set(at[i] + dx, at[j] + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
      }
    }
    this.format(0);
    if (this.version >= 7) {
      const bits = versionBits(this.version);
      for (let i = 0; i < 18; i++) {
        const dark = ((bits >>> i) & 1) === 1;
        const a = size - 11 + (i % 3);
        const b = Math.floor(i / 3);
        this.set(a, b, dark);
        this.set(b, a, dark);
      }
    }
  }

  /** Draws the format information, both copies, and the dark module. @param {number} bits */
  format(bits) {
    const { size } = this;
    const bit = (/** @type {number} */ i) => ((bits >>> i) & 1) === 1;
    for (let i = 0; i <= 5; i++) this.set(8, i, bit(i));
    this.set(8, 7, bit(6));
    this.set(8, 8, bit(7));
    this.set(7, 8, bit(8));
    for (let i = 9; i < 15; i++) this.set(14 - i, 8, bit(i));
    for (let i = 0; i < 8; i++) this.set(size - 1 - i, 8, bit(i));
    for (let i = 8; i < 15; i++) this.set(8, size - 15 + i, bit(i));
    this.set(8, size - 8, true);
  }

  /** The modules left for data and error correction. */
  get free() {
    let n = 0;
    for (const f of this.fixed) n += f ? 0 : 1;
    return n;
  }

  /**
   * The modules for data, in the order they take bits: two columns at a time
   * from the right, up and down in turn, past the vertical timing pattern.
   * @returns {number[]} indexes into `dark`
   */
  order() {
    const { size } = this;
    const out = [];
    for (let right = size - 1; right >= 1; right -= 2) {
      if (right === 6) right = 5;
      const upward = ((right + 1) & 2) === 0;
      for (let v = 0; v < size; v++) {
        const y = upward ? size - 1 - v : v;
        for (let j = 0; j < 2; j++) {
          const i = y * size + right - j;
          if (!this.fixed[i]) out.push(i);
        }
      }
    }
    return out;
  }

  /** Flips the data modules the mask says. @param {number} mask */
  flip(mask) {
    const { size } = this;
    for (let y = 0; y < size; y++) {
      for (let x = 0; x < size; x++) {
        const i = y * size + x;
        if (!this.fixed[i] && MASKS[mask](x, y)) this.dark[i] ^= 1;
      }
    }
  }

  /** How bad the symbol is to read, by the standard's four rules. */
  penalty() {
    const { size, dark } = this;
    const at = (/** @type {number} */ x, /** @type {number} */ y) => dark[y * size + x];
    let p = 0;
    for (const line of [(/** @type {number} */ a, /** @type {number} */ b) => at(b, a), (/** @type {number} */ a, /** @type {number} */ b) => at(a, b)]) {
      for (let a = 0; a < size; a++) {
        // Runs of five or more alike.
        let run = 1;
        for (let b = 1; b <= size; b++) {
          if (b < size && line(a, b) === line(a, b - 1)) { run++; continue; }
          if (run >= 5) p += run - 2;
          run = 1;
        }
        // Something like a finder: 1:1:3:1:1 with four light on one side.
        for (let b = 0; b + 11 <= size; b++) {
          let s = '';
          for (let k = 0; k < 11; k++) s += line(a, b + k);
          if (s === '10111010000' || s === '00001011101') p += 40;
        }
      }
    }
    for (let y = 0; y + 1 < size; y++) {
      for (let x = 0; x + 1 < size; x++) {
        const c = at(x, y);
        if (c === at(x + 1, y) && c === at(x, y + 1) && c === at(x + 1, y + 1)) p += 3;
      }
    }
    let darkCount = 0;
    for (const d of dark) darkCount += d;
    p += 10 * Math.floor(Math.abs((darkCount * 100) / dark.length - 50) / 5);
    return p;
  }
}

/** The eight masks: whether the module at (x, y) flips. */
const MASKS = [
  (/** @type {number} */ x, /** @type {number} */ y) => (x + y) % 2 === 0,
  (/** @type {number} */ x, /** @type {number} */ y) => y % 2 === 0,
  (/** @type {number} */ x) => x % 3 === 0,
  (/** @type {number} */ x, /** @type {number} */ y) => (x + y) % 3 === 0,
  (/** @type {number} */ x, /** @type {number} */ y) => (Math.floor(y / 2) + Math.floor(x / 3)) % 2 === 0,
  (/** @type {number} */ x, /** @type {number} */ y) => ((x * y) % 2) + ((x * y) % 3) === 0,
  (/** @type {number} */ x, /** @type {number} */ y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0,
  (/** @type {number} */ x, /** @type {number} */ y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0,
];

/** Modules for data and error correction in a version, counted once. @type {number[]} */
const FREE = [];
/** @param {number} version */
const freeModules = (version) => (FREE[version] ??= new Grid(version).free);

/**
 * How many data codewords a version holds at a level.
 * @param {number} version @param {Ecl} ecl
 */
export function dataCodewords(version, ecl) {
  const row = LEVEL[ecl].row;
  return Math.floor(freeModules(version) / 8) - ECC_PER_BLOCK[row][version] * BLOCKS[row][version];
}

/**
 * The QR code of `text`: the smallest version that holds it at the level asked.
 * @param {string} text
 * @param {{ ecl?: Ecl, mask?: number, minVersion?: number }} [opts]  `mask`: 0–7, or −1 for the best.
 * @returns {QrCode}
 */
export function qrCode(text, { ecl = 'M', mask = -1, minVersion = 1 } = {}) {
  const bytes = new TextEncoder().encode(text);
  let version = Math.max(1, minVersion);
  const bitsFor = (/** @type {number} */ v) => 4 + (v < 10 ? 8 : 16) + bytes.length * 8;
  while (version <= 40 && bitsFor(version) > dataCodewords(version, ecl) * 8) version++;
  if (version > 40) throw new RangeError(`Too long for a QR code: ${bytes.length} bytes.`);

  // The data: byte mode, the count, the bytes, the terminator, then padding.
  const capacity = dataCodewords(version, ecl) * 8;
  /** @type {number[]} */
  const bits = [];
  const put = (/** @type {number} */ n, /** @type {number} */ value) => { for (let i = n - 1; i >= 0; i--) bits.push((value >>> i) & 1); };
  put(4, 0b0100);
  put(version < 10 ? 8 : 16, bytes.length);
  for (const b of bytes) put(8, b);
  put(Math.min(4, capacity - bits.length), 0);
  put((8 - (bits.length % 8)) % 8, 0);
  for (let pad = 0xec; bits.length < capacity; pad ^= 0xec ^ 0x11) put(8, pad);
  const data = new Uint8Array(capacity / 8);
  for (let i = 0; i < bits.length; i++) data[i >>> 3] |= bits[i] << (7 - (i & 7));

  // Blocks with their error correction, interleaved.
  const row = LEVEL[ecl].row;
  const blocks = BLOCKS[row][version];
  const eccLen = ECC_PER_BLOCK[row][version];
  const raw = Math.floor(freeModules(version) / 8);
  const shortBlocks = blocks - (raw % blocks);
  const shortLen = Math.floor(raw / blocks);
  const generator = rsGenerator(eccLen);
  /** @type {Uint8Array[]} */
  const parts = [];
  /** @type {Uint8Array[]} */
  const eccs = [];
  for (let b = 0, k = 0; b < blocks; b++) {
    const len = shortLen - eccLen + (b < shortBlocks ? 0 : 1);
    const part = data.subarray(k, k + len);
    k += len;
    parts.push(part);
    eccs.push(rsRemainder(part, generator));
  }
  /** @type {number[]} */
  const codewords = [];
  for (let i = 0; i <= shortLen - eccLen; i++) for (const part of parts) if (i < part.length) codewords.push(part[i]);
  for (let i = 0; i < eccLen; i++) for (const e of eccs) codewords.push(e[i]);

  // Into the symbol: the codewords' bits in order; any left over stay light.
  const grid = new Grid(version);
  const order = grid.order();
  for (let i = 0; i < order.length && i < codewords.length * 8; i++) grid.dark[order[i]] = (codewords[i >>> 3] >>> (7 - (i & 7))) & 1;

  let chosen = mask;
  if (chosen < 0 || chosen > 7) {
    let best = Infinity;
    for (let m = 0; m < 8; m++) {
      grid.flip(m);
      grid.format(formatBits(ecl, m));
      const p = grid.penalty();
      if (p < best) { best = p; chosen = m; }
      grid.flip(m);
    }
  }
  grid.flip(chosen);
  grid.format(formatBits(ecl, chosen));
  const { size } = grid;
  const dark = grid.dark;
  return { version, size, ecl, mask: chosen, dark: (x, y) => x >= 0 && y >= 0 && x < size && y < size && dark[y * size + x] === 1 };
}

/**
 * An SVG path of the dark modules, a run of them in a row a rectangle, inside a
 * light margin of `quiet` modules (the standard asks for four).
 * @param {QrCode} code @param {number} [quiet]
 */
export function qrPath(code, quiet = 4) {
  let d = '';
  for (let y = 0; y < code.size; y++) {
    for (let x = 0; x < code.size; x++) {
      if (!code.dark(x, y)) continue;
      let run = 1;
      while (code.dark(x + run, y)) run++;
      d += `M${x + quiet} ${y + quiet}h${run}v1h-${run}z`;
      x += run - 1;
    }
  }
  return d;
}
