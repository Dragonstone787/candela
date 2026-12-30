// Packs the plugin folder into com.candela.streamDeckPlugin, the file Stream
// Deck installs with a double-click: a zip with com.candela.sdPlugin/ in it.
// Run `npm run build` first (`npm run pack` does both).
//
// Usage: node scripts/pack.js [out-file]

import { readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { deflateRawSync } from 'node:zlib';

const root = fileURLToPath(new URL('..', import.meta.url));
const name = 'com.candela.sdPlugin';
const folder = path.join(root, name);
const out = path.resolve(process.argv[2] ?? path.join(root, 'com.candela.streamDeckPlugin'));

if (!statSync(path.join(folder, 'bin', 'plugin.js'), { throwIfNoEntry: false })) {
  console.error('bin/plugin.js is missing: run npm run build first');
  process.exit(1);
}

/** The folder's files and folders, as paths inside the zip; not logs or dotfiles. */
function walk(dir, inZip) {
  const entries = [{ zip: `${inZip}/`, file: null }];
  for (const e of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    if (e.name.startsWith('.') || (dir === folder && e.name === 'logs')) continue;
    const full = path.join(dir, e.name);
    if (e.isDirectory()) entries.push(...walk(full, `${inZip}/${e.name}`));
    else if (e.isFile()) entries.push({ zip: `${inZip}/${e.name}`, file: full });
  }
  return entries;
}

const CRC = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = CRC[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

// 1 January 2026, so the same files make the same package.
const DOS_TIME = 0;
const DOS_DATE = ((2026 - 1980) << 9) | (1 << 5) | 1;

const locals = [];
const central = [];
let offset = 0;
for (const { zip, file } of walk(folder, name)) {
  const data = file ? readFileSync(file) : Buffer.alloc(0);
  const packed = data.length ? deflateRawSync(data, { level: 9 }) : data;
  const method = data.length ? 8 : 0;
  const nameBytes = Buffer.from(zip, 'utf8');
  const crc = crc32(data);
  const head = Buffer.alloc(30);
  head.writeUInt32LE(0x04034b50, 0);
  head.writeUInt16LE(20, 4);
  head.writeUInt16LE(0x0800, 6); // UTF-8 names
  head.writeUInt16LE(method, 8);
  head.writeUInt16LE(DOS_TIME, 10);
  head.writeUInt16LE(DOS_DATE, 12);
  head.writeUInt32LE(crc, 14);
  head.writeUInt32LE(packed.length, 18);
  head.writeUInt32LE(data.length, 22);
  head.writeUInt16LE(nameBytes.length, 26);
  head.writeUInt16LE(0, 28);
  locals.push(head, nameBytes, packed);

  const entry = Buffer.alloc(46);
  entry.writeUInt32LE(0x02014b50, 0);
  entry.writeUInt16LE(20, 4);
  entry.writeUInt16LE(20, 6);
  entry.writeUInt16LE(0x0800, 8);
  entry.writeUInt16LE(method, 10);
  entry.writeUInt16LE(DOS_TIME, 12);
  entry.writeUInt16LE(DOS_DATE, 14);
  entry.writeUInt32LE(crc, 16);
  entry.writeUInt32LE(packed.length, 20);
  entry.writeUInt32LE(data.length, 24);
  entry.writeUInt16LE(nameBytes.length, 28);
  // Extra field, comment, disk and internal attributes: none.
  entry.writeUInt32LE(file ? 0 : 0x10, 38); // the MS-DOS folder flag for folders
  entry.writeUInt32LE(offset, 42);
  central.push(entry, nameBytes);
  offset += head.length + nameBytes.length + packed.length;
}
const centralSize = central.reduce((n, b) => n + b.length, 0);
const end = Buffer.alloc(22);
end.writeUInt32LE(0x06054b50, 0);
end.writeUInt16LE(central.length / 2, 8);
end.writeUInt16LE(central.length / 2, 10);
end.writeUInt32LE(centralSize, 12);
end.writeUInt32LE(offset, 16);
writeFileSync(out, Buffer.concat([...locals, ...central, end]));
console.log(`${out}: ${central.length / 2} entries`);
