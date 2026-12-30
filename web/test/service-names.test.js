// The other way round of service-words.test.js: what the service names anew (a sensor,
// a kind of sensor, a fan, a value, a metric of the display) and nobody put in words is
// noticed. The names are read from the Rust sources by where they stand, so nothing else
// in them is taken for one. The graphics cards' sentences can't be found that way (they
// are put together from pieces, among as many log lines and errors): of them only those
// in the demo's recorded answers are looked at.
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { catalogue, setLanguage } from '../js/lib/i18n.js';
import { metricName, partName, sensorName, valueName } from '../js/lib/reading-names.js';
import { gpuSaid } from '../js/lib/gpu-words.js';
import monitorDe from '../js/i18n/de/monitor.js';
import readingsDe from '../js/i18n/de/readings.js';
import serviceDe from '../js/i18n/de/service.js';
import { items, read, shipped, sources, tokens } from './rust-source.js';

/** @typedef {import('./rust-source.js').Token} Token */

// A language in which every known text shows that it is: «Fan 1».
before(() => {
  const marked = (/** @type {[string, unknown][]} */ entries) => Object.fromEntries(entries.map(([k, text]) => [k, typeof text === 'string' ? `«${text}»` : text]));
  const messages = Object.entries(catalogue()).map(([scope, words]) => [scope, marked(Object.entries(words))]);
  const texts = Object.entries({ ...readingsDe, ...serviceDe }).map(([scope, words]) => [scope, marked(Object.keys(words).map((text) => [text, text]))]);
  setLanguage('de', Object.fromEntries([...messages, ...texts]));
});
after(() => setLanguage('en'));

const KINDS = tokens(/pub enum SensorKind \{([^}]*)\}/.exec(read('candela-core/src/sensor.rs'))?.[1] ?? '').flatMap((x) => (x.t && x.t !== ',' ? [x.t] : []));

test('every kind of sensor has a name', () => {
  assert.ok(KINDS.length >= 11, KINDS.join());
  assert.deepEqual(KINDS.filter((kind) => !Object.hasOwn(monitorDe.monitor, `kind.${kind.toLowerCase()}`)), []);
});

/** Names that stay as they are in every language: a product's and a chip's own, and the AXi's connector labels. */
const KEEP = new Set(['SM', 'VRAM', 'GPU', 'ChatMix 1', 'ChatMix 2', 'GPU/CPU {n}', 'SATA/PATA']);
/** The names HWiNFO and LibreHardwareMonitor give, which Candela looks for. */
const OTHERS = 'candela-sensors/src/aliases.rs';
const UNITS = new Set(['RPM', 'MHz', 'GB', 'MB/s', 'Wh', 'Hz', 'L/h']);
/** Tables of readings that don't say so in themselves. */
const TABLES = new Set(['READINGS', 'PCIE_FIELDS']);
/** Functions and constants that name readings apart from where they are made: every text in them is a name. */
const NAMED_APART = /** @type {Record<string, string[]>} */ ({ 'candela-drivers/src/corsair_axi/mod.rs': ['channel_name', 'WORKED_OUT'] });
const MAKES = new Set(['SensorKind', 'SensorReading', 'FanChannel']);

/** The text at `i`, past `&` and `format!(`. @param {Token[]} list @param {number} i */
function textAt(list, i) {
  while (list[i]?.t === '&') i++;
  return list[list[i]?.t === 'format!' ? i + 2 : i]?.str;
}

/**
 * The names of readings and fan channels in an item that makes some: beside a sensor's
 * kind, in a field `label`, or after an id ("fan1", "Fan 1"). (Those the Linux drivers'
 * own labels are turned into, `hwmon/names.rs`, stand alone and aren't found.)
 * @param {Token[]} list
 */
function namesIn(list) {
  if (!list.some((x) => MAKES.has(x.t ?? '')) && !TABLES.has(list[1]?.t ?? '')) return [];
  const found = /** @type {(string | undefined)[]} */ ([]);
  list.forEach((x, i) => {
    if (KINDS.includes(x.t ?? '')) {
      if (list[i + 1]?.t === ',') found.push(textAt(list, i + 2));
      const from = list[i - 1]?.t === '::' ? i - 2 : i;
      if (list[from - 1]?.t === ',') found.push(list[from - 2]?.str);
    } else if (x.t === 'label' && list[i + 1]?.t === ':') found.push(textAt(list, i + 2));
    else if (/^[a-z][\w{}/-]*$/.test(x.str ?? '') && list[i + 1]?.t === ',') found.push(textAt(list, i + 2));
  });
  // An id isn't a name, nor is what comes whole from somewhere else ("{} ({})").
  return found.flatMap((name) => (name && /^[A-Z\d{]/.test(name) && /[A-Za-z]{2}/.test(name.replace(/\{[^}]*\}/g, '')) ? [name] : []));
}

/** Whether the website has words for a sensor's name. @param {string} name */
function hasWords(name) {
  // With a number in each gap; one right after a word is an ending that may be empty.
  const filled = name.replace(/(?<=\w)\{[^}]*\}/g, '').replace(/\{[^}]*\}/g, '7');
  // ("Sensor" of a table's row gets its number later; "Volumes" is a part of the PC.)
  return [filled, `${filled} 7`].some((x) => sensorName(x) !== x) || partName(filled) !== filled;
}

test('every sensor and fan the service names has its name in words', () => {
  const seen = new Set();
  const missing = [];
  let apart = 0;
  for (const file of sources()) {
    if (file === OTHERS) continue;
    const all = items(shipped(tokens(read(file))));
    const named = all.filter((list) => NAMED_APART[file]?.includes(list[1]?.t ?? ''));
    apart += named.length;
    for (const name of [...all.flatMap(namesIn), ...named.flatMap((list) => list.flatMap((x) => (x.str !== undefined ? [x.str] : [])))]) {
      if (UNITS.has(name) || KEEP.has(name) || seen.has(name)) continue;
      seen.add(name);
      if (!hasWords(name)) missing.push(`${name} (${file})`);
    }
  }
  assert.deepEqual(missing, [], 'new names: `readings.sensors` in web/js/i18n/*/readings.js, or KEEP here for one that stays');
  assert.equal(apart, Object.values(NAMED_APART).flat().length, 'each of NAMED_APART is found');
  // The search still finds them: most of the names the website has.
  const known = Object.keys(readingsDe['readings.sensors']);
  const found = known.filter((name) => seen.has(name)).length;
  assert.ok(found > known.length * 0.8, `${found} of ${known.length}`);
});

test('every metric of the on-screen display has its name and its description in words', () => {
  const table = /const DEFS: &\[Def\] = &\[([\s\S]*?)\n\];/.exec(read('candela-daemon/src/osd/block.rs'))?.[1] ?? '';
  // def(Metric::Fps, "fps", "FPS", "Frame rate", "Frames per second …", …
  const metrics = table.split(/\bdef\(/).slice(1).map((def) => tokens(def).flatMap((x) => (x.str === undefined ? [] : [x.str])));
  assert.ok(metrics.length >= 18, String(metrics.length));
  assert.deepEqual(metrics.flatMap(([, , name, about]) => [name, about]).filter((text) => metricName(text) === text), []);
});

test('every value of the catalogue has its description in words', () => {
  const inFn = (/** @type {string} */ file, /** @type {string} */ name) => items(shipped(tokens(read(file)))).filter((list) => list[1]?.t === name).flat();
  const said = [
    // def("cpu.temp", "CPU temperature …", …), desc("audio.level", "Sound: …"), and by a name.
    ...[inFn('candela-sensors/src/aliases.rs', 'DEFS'), inFn('candela-daemon/src/lcd/mod.rs', 'reading_desc'), inFn('candela-daemon/src/audio.rs', 'signal_catalog'),
      inFn('candela-daemon/src/agents.rs', 'signal_catalog'), inFn('candela-daemon/src/osd.rs', 'signal_catalog')]
      .flatMap((list) => { assert.ok(list.length); return list.flatMap((x) => (x.str !== undefined && /^[A-Z]/.test(x.str) && x.str.includes(' ') ? [x.str] : [])); }),
    ...demo('signals').catalog.map((/** @type {any} */ v) => v.description),
  ];
  assert.ok(said.length > 100, String(said.length));
  // (With numbers in it, from a constant or a count: the demo's say them whole.)
  assert.deepEqual([...new Set(said)].filter((text) => !/\{[^}]*\}/.test(text) && valueName(text) === text), []);
});

/** What the service answered when the demo site was recorded. @param {string} name */
const demo = (name) => JSON.parse(readFileSync(new URL(`../demo/data/${name}.json`, import.meta.url), 'utf8'));

test('what the demo’s graphics cards say has words', () => {
  const api = demo('api');
  // The fields the pages show through gpuSaid().
  const SAID = new Set(['reason', 'about', 'notes', 'rules', 'note', 'heat', 'why_not', 'test_why_not', 'matched', 'curve_note', 'reapply', 'writes_nothing', 'start_switch', 'problem', 'warning', 'refused']);
  const texts = new Set();
  const walk = (/** @type {unknown} */ v, /** @type {string} */ field) => {
    if (typeof v === 'string') { if (SAID.has(field) && v) texts.add(v); }
    else if (Array.isArray(v)) for (const x of v) walk(x, field);
    else if (v) for (const [k, x] of Object.entries(v)) walk(x, k);
  };
  for (const path of ['/api/gpu', '/api/gpu-tune', '/api/gpu-test', '/api/gpu/import']) walk(api[path].is, '');
  assert.ok(texts.size > 30, String(texts.size));
  // (Why a maker's library wasn't loaded is the driver's own.)
  assert.deepEqual([...texts].filter((text) => gpuSaid(text) === text && !/^(NVIDIA|AMD): /.test(text)), []);
});
