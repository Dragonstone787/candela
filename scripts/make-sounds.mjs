// Candela's own sounds for alerts and messages (crates/candela-daemon/src/sounds/files/):
// sounds designed for Android and Firefox OS (Apache License 2.0) and Google's for any
// app (CC BY 4.0); see THIRD-PARTY-NOTICES.md. Fetches them and makes each the WAV file
// Candela plays: cut to the sound, without rumble, all equally loud.
//
//   node scripts/make-sounds.mjs [--out DIR] [--zip FILE] [name …]
//
// `--zip`: a copy of Google's ZIP file, instead of fetching its 17 MB from the Internet
// Archive (which turns down who asks often).
//
// The browser of the website's tests reads them (web/test/browser/harness.js says where
// it is looked for), so there is nothing to install.

import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { inflateRawSync } from 'node:zlib';
import { findChromium, findPlaywright, missing } from '../web/test/browser/harness.js';

/**
 * Where a set is: a folder, or a ZIP file (`zip`, with its SHA-256) and a folder in it.
 * @typedef {{ at: string, by: string, zip?: [string, string], files?: Promise<Map<string, Buffer>> }} Set
 */
/** @type {Set} */
const ANDROID = {
  at: 'https://raw.githubusercontent.com/aosp-mirror/platform_frameworks_base/1cdfff555f4a21f71ccc978290e2e212e2f8b168/data/sounds/',
  by: 'The Android Open Source Project, Apache License 2.0',
};
/** @type {Set} */
const FIREFOX_OS = {
  at: 'https://raw.githubusercontent.com/mozilla-b2g/gaia/975a35c0f5010df341e96d6c5ec60217f5347412/shared/resources/media/notifications/',
  by: 'Mozilla Foundation, Apache License 2.0',
};
/** The "product sounds" of Material Design. Google no longer offers the file; this is the Internet Archive's copy. @type {Set} */
const GOOGLE = {
  zip: ['https://web.archive.org/web/20250501031307id_/https://storage.googleapis.com/material-design/downloads/material_product_sounds.zip',
    'b6fbc8021585c297c288f5a44e8e2998186e0ad8e7cc94209cf1549799f7ea28'],
  at: 'material_product_sounds/wav/02 Alerts and Notifications/',
  by: 'Google, CC BY 4.0',
};

/** Each one's name, and the file it is made from. @type {Record<string, [Set, string]>} */
const SOUNDS = {
  Ariel: [ANDROID, 'notifications/material/ogg/Ariel_48k.ogg'],
  Carme: [ANDROID, 'notifications/material/ogg/Carme_48k.ogg'],
  Cascade: [FIREFOX_OS, 'notifier_trickleup.opus'],
  Chime: [FIREFOX_OS, 'notifier_chime.opus'],
  Elara: [ANDROID, 'notifications/material/ogg/Elara_48k.ogg'],
  Europa: [ANDROID, 'notifications/material/ogg/Europa_48k.ogg'],
  Iapetus: [ANDROID, 'notifications/material/ogg/Iapetus_48k.ogg'],
  Io: [ANDROID, 'notifications/material/ogg/Io_48k.ogg'],
  Rhea: [ANDROID, 'notifications/material/ogg/Rhea_48k.ogg'],
  Salacia: [ANDROID, 'notifications/material/ogg/Salacia_48k.ogg'],
  Tethys: [ANDROID, 'notifications/material/ogg/Tethys_48k.ogg'],
  Urgent: [ANDROID, 'alarms/material/ogg/Timer_48k.ogg'],
  Ambient: [GOOGLE, 'notification_ambient.wav'],
  'Simple 1': [GOOGLE, 'notification_simple-01.wav'],
  'Simple 2': [GOOGLE, 'notification_simple-02.wav'],
  'Decorative 1': [GOOGLE, 'notification_decorative-01.wav'],
  'Decorative 2': [GOOGLE, 'notification_decorative-02.wav'],
  Strong: [GOOGLE, 'notification_high-intensity.wav'],
  Alert: [GOOGLE, 'alert_simple.wav'],
  'Strong alert': [GOOGLE, 'alert_high-intensity.wav'],
};

const RATE = 48_000;
/** Each one's loudest 0.4 s, as ears weigh it, and its highest peak: dB below full scale. */
const LOUD_DB = -15;
const PEAK_DB = -1;
/** What is this far below the loudest is no longer the sound: before it, and after it. */
const BEGINS_DB = -50;
const ENDS_DB = -65;
/** Hz. */
const RUMBLE = 60;

/** @param {string} url */
async function fetched(url) {
  const got = await fetch(url);
  if (!got.ok) throw new Error(`${url}: ${got.status}`);
  return Buffer.from(await got.arrayBuffer());
}

/** The files in a ZIP file, by name. @param {Buffer} zip */
function unzipped(zip) {
  /** @type {Map<string, Buffer>} */
  const files = new Map();
  const end = zip.lastIndexOf('PK\x05\x06', undefined, 'latin1');
  for (let at = zip.readUInt32LE(end + 16), left = zip.readUInt16LE(end + 10); left > 0; left--) {
    const [name, extra, comment] = [28, 30, 32].map((i) => zip.readUInt16LE(at + i));
    const head = zip.readUInt32LE(at + 42);
    const from = head + 30 + zip.readUInt16LE(head + 26) + zip.readUInt16LE(head + 28);
    const packed = zip.subarray(from, from + zip.readUInt32LE(at + 20));
    files.set(zip.toString('utf8', at + 46, at + 46 + name), zip.readUInt16LE(at + 10) ? inflateRawSync(packed) : packed);
    at += 46 + name + extra + comment;
  }
  return files;
}

/** @param {Set} set @param {string} path */
async function original(set, path) {
  if (!set.zip) return fetched(set.at + path);
  const [url, sum] = set.zip;
  set.files ??= (copy ? Promise.resolve(readFileSync(copy)) : fetched(url)).then((zip) => {
    if (createHash('sha256').update(zip).digest('hex') !== sum) throw new Error(`${copy ?? url} isn't the file it was`);
    return unzipped(zip);
  });
  const file = (await set.files).get(set.at + path);
  if (!file) throw new Error(`${url} has no ${path}`);
  return file;
}

const factor = (/** @type {number} */ db) => 10 ** (db / 20);
const highest = (/** @type {Float64Array[]} */ sides) => Math.max(...sides.map((x) => x.reduce((m, v) => Math.max(m, Math.abs(v)), 0)));

/** `x` through a filter of the second order. @param {Float64Array} x @param {number[]} b @param {number[]} a */
function through(x, b, a) {
  const y = new Float64Array(x.length);
  for (let i = 0; i < x.length; i++) {
    y[i] = (b[0] * x[i] + b[1] * (x[i - 1] ?? 0) + b[2] * (x[i - 2] ?? 0) - a[1] * (y[i - 1] ?? 0) - a[2] * (y[i - 2] ?? 0)) / a[0];
  }
  return y;
}

/** @param {Float64Array} x @param {number} hz @param {number} q */
function withoutBelow(x, hz, q = Math.SQRT1_2) {
  const w = 2 * Math.PI * hz / RATE;
  const c = Math.cos(w);
  const k = Math.sin(w) / (2 * q);
  return through(x, [(1 + c) / 2, -1 - c, (1 + c) / 2], [1 + k, -2 * c, 1 - k]);
}

/** The loudest 0.4 s in dB, as ears weigh them: high tones are louder to them. @param {Float64Array[]} sides */
function loudness(sides) {
  const g = 10 ** (4 / 40);
  const w = 2 * Math.PI * 1682 / RATE;
  const c = Math.cos(w);
  const k = Math.sin(w) * Math.SQRT2 * Math.sqrt(g);
  const heard = sides.map((x) => withoutBelow(through(x,
    [g * (g + 1 + (g - 1) * c + k), -2 * g * (g - 1 + (g + 1) * c), g * (g + 1 + (g - 1) * c - k)],
    [g + 1 - (g - 1) * c + k, 2 * (g - 1 - (g + 1) * c), g + 1 - (g - 1) * c - k]), 38, 0.5));
  const span = 0.4 * RATE;
  const power = (/** @type {number} */ i) => heard.reduce((sum, x) => sum + (x[i] ?? 0) ** 2, 0);
  let now = 0;
  let most = 0;
  for (let i = 0; i < heard[0].length; i++) {
    now += power(i) - power(i - span);
    most = Math.max(most, now);
  }
  return 10 * Math.log10(most / span) - 0.691;
}

/** Only the sound: what comes before it and after it goes, without a click at either end. @param {Float64Array[]} sides */
function cut(sides) {
  const level = Float64Array.from(sides[0], (_, i) => Math.max(...sides.map((x) => Math.abs(x[i]))));
  const from = Math.max(0, level.findIndex((v) => v > highest([level]) * factor(BEGINS_DB)) - 0.002 * RATE);
  const step = 0.01 * RATE;
  const parts = Array.from({ length: Math.ceil(level.length / step) }, (_, i) => Math.hypot(...level.subarray(i * step, (i + 1) * step)));
  const last = parts.findLastIndex((v) => v > Math.max(...parts) * factor(ENDS_DB));
  return sides.map((x) => {
    const y = x.slice(from, (last + 2) * step);
    const rise = (/** @type {number} */ i, /** @type {number} */ over) => (i < over ? (1 - Math.cos(Math.PI * i / over)) / 2 : 1);
    return y.map((v, i) => v * rise(i, 0.001 * RATE) * rise(y.length - 1 - i, 0.03 * RATE));
  });
}

/** @param {Float64Array[]} sides */
function finished(sides) {
  const clean = cut(sides).map((x) => withoutBelow(withoutBelow(x, RUMBLE), RUMBLE));
  const gain = Math.min(factor(LOUD_DB - loudness(clean)), factor(PEAK_DB) / highest(clean));
  return clean.map((x) => x.map((v) => v * gain));
}

/** A chunk of a WAV file. @param {string} id @param {...(Buffer | string)} parts */
function chunk(id, ...parts) {
  const body = Buffer.concat(parts.map((p) => Buffer.from(p)));
  const head = Buffer.alloc(8);
  head.write(id, 'latin1');
  head.writeUInt32LE(body.length, 4);
  return Buffer.concat([head, body, Buffer.alloc(body.length % 2)]);
}

/** 48 kHz, 16 bit, with its name and whose it is inside. @param {string} name @param {string} by @param {Float64Array[]} sides */
function wav(name, by, sides) {
  const format = Buffer.alloc(16);
  [1, sides.length, RATE, 0, sides.length * 2, 16].forEach((v, i) => (i === 2 ? format.writeUInt32LE(v, 4) : format.writeUInt16LE(v, [0, 2, 4, 8, 12, 14][i])));
  format.writeUInt32LE(RATE * sides.length * 2, 8);
  const data = Buffer.alloc(sides[0].length * sides.length * 2);
  sides.forEach((x, s) => x.forEach((v, i) => data.writeInt16LE(Math.round(v * 32767), (i * sides.length + s) * 2)));
  const info = chunk('LIST', 'INFO', chunk('INAM', `${name}\0`), chunk('ICOP', `${by}\0`), chunk('ICMT', 'Changed for Candela: cut, evened out\0'));
  return chunk('RIFF', 'WAVE', chunk('fmt ', format), info, chunk('data', data));
}

const wanted = process.argv.slice(2);
const option = (/** @type {string} */ name) => (wanted.includes(name) ? wanted.splice(wanted.indexOf(name), 2)[1] : undefined);
const out = option('--out') ?? fileURLToPath(new URL('../crates/candela-daemon/src/sounds/files/', import.meta.url));
const copy = option('--zip');
const unknown = wanted.filter((n) => !SOUNDS[n]);
const why = unknown.length ? `there is no ${unknown.join(', ')}: ${Object.keys(SOUNDS).join(', ')}` : await missing();
if (why) throw new Error(why);
mkdirSync(out, { recursive: true });
const browser = await (await findPlaywright()).chromium.launch({ executablePath: findChromium() ?? undefined });
const page = await browser.newPage();
for (const [name, [set, path]] of Object.entries(SOUNDS)) {
  if (wanted.length && !wanted.includes(name)) continue;
  const file = await original(set, path);
  const sides = await page.evaluate(async ([file, rate]) => {
    const { buffer } = Uint8Array.from(atob(String(file)), (c) => c.charCodeAt(0));
    const sound = await new OfflineAudioContext(2, 1, Number(rate)).decodeAudioData(buffer);
    return [0, 1].map((s) => [...sound.getChannelData(Math.min(s, sound.numberOfChannels - 1))]);
  }, [file.toString('base64'), RATE]);
  const done = finished(sides.map((x) => Float64Array.from(x)));
  writeFileSync(join(out, `${name.toLowerCase().replaceAll(' ', '-')}.wav`), wav(name, set.by, done));
  console.log(`${name}: ${(done[0].length / RATE).toFixed(2)} s`);
}
await browser.close();
