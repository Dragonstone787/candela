// @ts-check
// The names of readings in the language on show. The service names sensors and
// values in English ("Fan 2 duty", "CPU load, all cores"), and lists, sums and
// saved choices go by those names and by the ids: only what is shown is said here.
// A fixed name is looked up by its English in the area `readings`; one with a
// number or a name in it by the messages below. A name neither knows stays as it
// is: another program's (HWiNFO), a chip's own (Tctl), one the user gave.

import { formatNumber, language, makersWords, messages, ownWords, said, served, wordsAdded } from './i18n.js';

messages('shell.readingNames', {
  display: 'Display {n}',
  displayOf: '{name} (Display {n})',
  band: 'Sound: band {n} of {of} ({from} to {to})',
  pin12: '12V pin {n}',
  pin: 'Pin {n}',
  plugPin: 'Connector {plug} pin {n}',
  railOf: '{volts} V rail {n}',
  rail: '{volts} V rail',
  channelOf: '{volts} V channel {n}',
  fan4: 'Fan {n} (4-pin)',
  fan3: 'Fan {n} (3-pin)',
  portFan: 'Port {port} fan {n}',
  fan: 'Fan {n}',
  pump: 'Pump {n}',
  port: 'Port {n}',
  wire: 'Wire {n}',
  probe: 'Temperature probe {n}',
  external: 'External temperature {n}',
  software: 'Software sensor {n}',
  calculated: 'Calculated sensor {n}',
  memorySensor: 'Memory sensor {n}',
  sensor: 'Sensor {n}',
  flow: 'Flow {n}',
  temperature: 'Temperature {n}',
  voltageN: 'Voltage {n}',
  currentN: 'Current {n}',
  powerN: 'Power {n}',
  energyN: 'Energy {n}',
  frequencyN: 'Frequency {n}',
  humidityN: 'Humidity {n}',
  word: 'Board: {name} (word {n})',
  coolantOf: '{name} coolant ({n})',
  airOf: '{name} air ({n})',
  blockOf: '{name} block ({n})',
  temperatureOf: '{name} temperature ({n})',
  usedOf: '{name}: used',
  freeOf: '{name}: free',
  // What a part measures; the part ("Pin 3", a drive's letter) is said by itself.
  duty: '{why} duty',
  speed: '{why} speed',
  current: '{why} current',
  voltage: '{why} voltage',
  power: '{why} power',
  energy: '{why} energy',
  limit: '{why} limit',
  battery: '{why} battery',
  used: '{why} used',
  free: '{why} free',
  // (A fan the motherboard's header drives.)
  onBoard: '{why} (motherboard)',
});

/** What was said before: lists are drawn again with every reading. @type {Map<string, string>} */
const known = new Map();

let knownAt = 0;

/** @param {string} scope @param {string} text @param {(text: string) => string} say */
function kept(scope, text, say) {
  if (!text || language() === 'en') return text;
  if (knownAt !== wordsAdded()) {
    knownAt = wordsAdded();
    known.clear();
  }
  const key = `${scope}\n${text}`;
  let is = known.get(key);
  if (is === undefined) {
    is = say(text);
    if (known.size > 2000) known.clear();
    known.set(key, is);
  }
  return is;
}

/** A sensor's name in Candela's words, or null. @param {string} text @returns {string | null} */
function ownSensor(text) {
  const fixed = ownWords('readings.sensors', text);
  if (fixed !== null) return fixed;
  // A rail's voltage with the language's decimal sign: "3,3-V-Schiene".
  const local = text.replace(/^(-?\d+)\.(\d+)(?= V rail)/, (_, whole, part) => formatNumber(Number(`${whole}.${part}`)));
  const named = said('shell.readingNames', '', local, (part) => ownSensor(part) ?? part);
  return named === local ? null : named;
}

/** @param {string} text @returns {string} */
const saySensor = (text) => ownSensor(text) ?? makersWords(text);

/** A screen's name: one without its own is numbered ("Display 2", "LG (Display 1)"). @param {unknown} name */
export const screenName = (name) => said('shell.readingNames', 'display', String(name ?? ''));

/** A sensor's name ("Fan 2 duty", "GPU core") as the service labels it. @param {string} label */
export const sensorName = (label) => kept('sensors', label, saySensor);

/**
 * A sensor's name by its id too: the name of a calculated sensor is the user's own.
 * @param {string} id  With or without `sensor:`. @param {string} label
 */
export const sensorNameOf = (id, label) => (/^(sensor:)?calc\//.test(id) ? label : sensorName(label));

/** What a value of the catalogue is ("CPU load, all cores", a game's "Engine RPM"), by its description. @param {string} description */
export const valueName = (description) => kept('values', description, (text) => {
  for (const scope of ['readings.values', 'readings.games']) {
    const is = served(scope, text);
    if (is !== text) return is;
  }
  return said('shell.readingNames', 'band', text);
});

const clock = messages('readings.clock', {
  'time.hour': 'Hour',
  'time.minute': 'Minute',
  'time.second': 'Second',
  'date.day': 'Day',
  'date.month': 'Month',
  'date.year': 'Year',
});
const CLOCK = /** @type {const} */ (['time.hour', 'time.minute', 'time.second', 'date.day', 'date.month', 'date.year']);

/** What a part of the time or date is that a screen shows ("Second" for `time.second`); any other name as it is. @param {string} name @returns {string} */
export const clockName = (name) => { const part = CLOCK.find((x) => x === name); return part ? clock(part) : name; };

/**
 * A temperature or value a fan curve follows (`GET /api/fans`, `sensors`): a value's
 * description, or a sensor's name behind its device's ("Demo SSD · Temperature").
 * @param {string} name
 */
export function sourceName(name) {
  const at = name.lastIndexOf(' · ');
  return at < 0 ? valueName(name) : `${partName(name.slice(0, at))} · ${sensorName(name.slice(at + 3))}`;
}

/**
 * A reading's short name as the history and the readings by name label it: a sensor's or a fan's, or a value's.
 * @param {string} name  `sensor:…`, `fan:…` or a value's (`cpu.temp`). @param {string} label
 */
export const readingName = (name, label) => (name.startsWith('sensor:') ? sensorNameOf(name, label) : name.startsWith('fan:') ? sensorName(label) : valueName(label));

/** A fan channel's name (`GET /api/fans`): the one the user gave it, else the device's own. @param {any} c */
export const channelName = (c) => c.label || c.config?.label || sensorName(String(c.name || '')) || c.channel;

/**
 * A zone's name as the driver gives it ("Port 1 · Fan 2", "Pump head · inner ring"), or a row of
 * zones ("Port 2"); a board's own name for a header (ADD_GEN2_3) and a product's stay.
 * @param {string | undefined} name @returns {string}
 */
export const zoneName = (name) => kept('zones', name ?? '', (text) => text.split(' · ').map((part) => served('readings.zones', part)).join(' · '));

/** Where the Monitor's readings come from: a driver, a program or a part of the PC ("Motherboard (Super I/O)"). @param {string} name */
export const originName = (name) => served('readings.origins', name);

/** Why readings or a frame rate are missing, where the service says it in its own words; a driver's error stays as it came. @param {string} text */
export const missingText = (text) => served('readings.missing', text);

/** A metric of the on-screen display, its name or its description. @param {string} text */
export const metricName = (text) => served('readings.osd', text);

const t = messages('shell.screen-layouts', { yours: '{name} (yours)' });

/** What a copy of the built-in layout `name` is saved as. @param {string} name */
export const ownLayout = (name) => `${name} (yours)`;
/** The built-in layout a layout's name says it is a copy of. @param {string} name */
export const builtInOf = (name) => name.replace(/ \(yours\)$/, '');
/** A screen's layout, its name or its description (`GET /api/lcd/presets`); one of the user's own keeps its name. @param {string} text */
export function layoutName(text) {
  const base = builtInOf(text);
  const name = served('readings.layouts', base);
  return base === text ? name : t('yours', { name });
}

const tPlace = messages('shell.card-place', { slot: 'Slot {n}' });

/** Where a graphics card sits, as the service says it: "PCIEX16_1" stays, a slot known by its number is "Slot 27". @param {string} place */
export const placeName = (place) => place.replace(/^Slot (\d+)$/, (_, n) => tPlace('slot', { n }));

/** A part of the PC: "System memory", "Volumes"; a product's name stays, with its place in words ("RTX 3090 · Slot 27"). @param {string} name */
export const partName = (name) => served('readings.parts', name).replace(/(?<= · )Slot \d+$/, placeName);
