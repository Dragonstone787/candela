// @ts-check
// The words of a controller's LED ports and of the picker beside them
// (editors/led-ports.js, editors/part-picker.js).

import { messages } from '../lib/i18n.js';
import { span } from '../lib/led-parts.js';

export const t = messages('devices.ports', {
  title: 'LED ports',
  about: 'About LED ports',
  help: 'What hangs on each port, in cable order from the controller outwards. Any wired 5 V ARGB fan or strip fits any port, whoever made it.',
  helpFirst: 'The blue dot is a part’s first LED. Turn or mirror the drawing until it sits as in your PC.',
  check: 'Check',
  checkTitle: 'Light each part in its own colour on the real hardware, its first LED white',
  checking: 'Each part shows its colour for 8 seconds; its first LED is white.',
  checkFailed: 'Couldn’t light the parts',
  nothingToCheck: 'Nothing is set up on the ports yet.',
  undo: 'Undo',
  redo: 'Redo',
  loadFailed: 'Couldn’t read the LED ports: {why}',
  tryAgain: 'Try again',
  notSaved: 'Not saved: {why}',
  notApplied: 'Not applied.',
  allPorts: 'All ports',
  used: '{n} of {max} LEDs',
  leds: { one: '{n} LED', other: '{n} LEDs' },
  add: 'Add',
  addTo: 'Add to {port}',
  empty: 'Nothing connected',
  chain: '{port}, in cable order',
  fixed: 'Set by the controller',
  fixedAbout: 'About {port}',
  fixedHelp: 'The controller sets how many LEDs this port has. The parts you add only say what those LEDs are; the ones left over stay a plain strip.',
  rest: { one: '{n} LED left over', other: '{n} LEDs left over' },
  overPort: { one: '{n} LED too many', other: '{n} LEDs too many' },
  overAll: { one: '{n} LED too many in all', other: '{n} LEDs too many in all' },
  few: 'At least {n} LEDs',
  full: 'At most {n} entries on a port',
  amps: 'About {a} A at white',
  ampsOf: 'About {a} of {max} A at white',
  keep: 'Keep within {max} A',
  ampsAbout: 'About the current of {port}',
  ampsHelp: 'Estimated at 50 mA an LED in full white, the most an ARGB LED takes. A port asked for more than its rating can brown out, turn the last LEDs pink or trip. Keep within dims a frame only when it would ask for more.',
  // An entry.
  group: '{count} × {name}',
  each: { one: '{count} × {n} LED', other: '{count} × {n} LEDs' },
  howMany: 'How many {name}',
  ledsOf: 'LEDs of {name}',
  turn: 'Turn 90°',
  mirror: 'Mirror',
  nearer: 'Nearer the controller',
  further: 'Further from the controller',
  remove: 'Remove',
  edit: 'Edit',
  more: 'More for {name}',
  fan: 'Fan header',
  noFan: 'None',
  removed: '{name} removed',
  added: '{name} added',
  gone: 'Its file is missing',
  countOpen: 'LED count unconfirmed',
  orderOpen: 'LED order unconfirmed',
  bothOpen: 'LEDs unconfirmed',
  aboutPart: 'About {name}',
  countHelp: 'The LED count rests on one source. If the next part on the port is off by a few LEDs, choose another count, or use a universal part and count them.',
  orderHelp: 'Where the first LED sits and which way they run isn’t known. The blue dot is the first LED: turn or mirror the part until it matches yours.',
  // What a part's plug needs.
  'plug.argb.corsair': 'Needs an ARGB-to-Corsair adapter',
  'plug.any.corsair': 'Needs an adapter to Corsair’s plug',
  'plug.argb.nzxt': 'Needs an ARGB-to-NZXT adapter',
  'plug.any.nzxt': 'Needs an adapter to NZXT’s plug',
  'plug.corsair.argb': 'Needs a Corsair RGB-to-ARGB adapter',
  'plug.nzxt.argb': 'Needs NZXT’s 5 V ARGB adapter',
  'plug.lianli.argb': 'Needs Lian Li’s ARGB adapter',
  // The picker.
  editOn: 'Edit on {port}',
  find: 'Find a fan or strip',
  kind: 'Kind',
  fans: 'Fans',
  strips: 'Strips',
  blocks: 'Blocks',
  universal: 'Universal',
  brands: 'Brand',
  all: 'All',
  own: 'Your own',
  generic: 'Generic',
  cant: 'Can’t go on this port',
  noMatch: 'No match',
  useUniversal: 'Use a universal part',
  noneChosen: 'Nothing chosen',
  size: 'Size',
  sizeMm: '{a} mm',
  sizesMm: '{a}–{b} mm',
  twoSizes: '{a} / {b} mm',
  twoLeds: '{a} / {b} LEDs',
  manyLeds: '{a}–{b} LEDs',
  ledCount: 'LEDs each',
  number: 'How many',
  save: 'Save',
  // A universal part.
  part: 'Part',
  aFan: 'Fan',
  aStrip: 'Strip',
  length: 'Length',
  ledNumber: 'LEDs',
  shape: 'LEDs sit',
  centre: 'Centre',
  frame: 'Frame',
  both: 'Both',
  sides: 'Sides',
  start: 'First LED',
  startHelp: '0° is at the top, 90° at the right, seen from the lit side. Or click where it sits in the drawing.',
  direction: 'Direction',
  clockwise: 'Clockwise',
  anticlockwise: 'Anticlockwise',
  name: 'Name',
  optional: 'Optional',
  fanName: 'ARGB fan {mm}',
  stripName: 'LED strip {mm} mm',
  runName: 'LED strip',
  findOut: 'Find out',
  ledsLit: 'LEDs lit',
  allLit: 'All lit',
  cancel: 'Cancel',
  litFan: { one: '{n} LED is lit. Press + until the whole fan is.', other: '{n} LEDs are lit. Press + until the whole fan is.' },
  litStrip: { one: '{n} LED is lit. Press + until the whole strip is.', other: '{n} LEDs are lit. Press + until the whole strip is.' },
  litOut: 'The light went out.',
  lightAgain: 'Light again',
  cantLight: 'The LEDs can’t be lit: {why}',
});

/** @typedef {import('../lib/led-parts.js').Shown} Shown */
/** @typedef {import('../lib/led-parts.js').Entry} Entry */

/** What an entry is called. @param {Entry} e @param {Shown} s */
export function nameOf(e, s) {
  if (s.name) return s.name;
  if (s.what === 'run') return t('runName');
  return e.universal?.kind === 'strip' ? t('stripName', { mm: e.universal.length_mm ?? Math.round(s.look.box[0]) }) : t('fanName', { mm: s.look.box[0] });
}

/** An entry with its number: "3 × UNI FAN SL 120". @param {Entry} e @param {Shown} s */
export const withCount = (e, s) => (s.count > 1 ? t('group', { count: s.count, name: nameOf(e, s) }) : nameOf(e, s));

/**
 * What a part's plug needs on a port, '' for nothing. `adapters` is the service's
 * own list, in English: the words for a plug this version doesn't know.
 * @param {string | undefined} plug @param {string} port @param {Record<string, string | null> | undefined} adapters
 */
export function adapterText(plug, port, adapters) {
  const said = plug && adapters?.[plug];
  if (!said) return '';
  for (const key of [`plug.${plug}.${port}`, `plug.any.${port}`]) {
    const text = t(/** @type {any} */ (key));
    if (text !== key) return text;
  }
  return said;
}

/** Why it doesn't fit, in words. @param {{ why: 'leds' | 'few' | 'entries' | 'total', n: number }} w */
export const wrongText = ({ why, n }) => t(/** @type {const} */ ({ leds: 'overPort', few: 'few', entries: 'full', total: 'overAll' })[why], { n });

/** A family's sizes: "120 / 140 mm". @param {number[]} mm */
export function sizesText(mm) {
  const [a, b] = span(mm);
  if (a === b) return t('sizeMm', { a });
  return t(mm.length === 2 ? 'twoSizes' : 'sizesMm', { a, b });
}

/** A family's LEDs: "18 / 20 LEDs". @param {number[]} leds */
export function ledsText(leds) {
  const [a, b] = span(leds);
  if (a === b) return t('leds', { n: a });
  return t(new Set(leds).size === 2 ? 'twoLeds' : 'manyLeds', { a, b });
}

/** What isn't sure about a part, in a few words; '' when all is. @param {import('../lib/led-parts.js').Part | null} p */
export function openText(p) {
  if (!p) return '';
  const count = p.leds_confirmed === false, order = p.order_known === false;
  return count && order ? t('bothOpen') : count ? t('countOpen') : order ? t('orderOpen') : '';
}

/** What to know about a part, in paragraphs, for its "?". @param {import('../lib/led-parts.js').Part | null} p @returns {string[]} */
export const partHelp = (p) => (p ? [p.note, p.leds_confirmed === false && !p.note ? t('countHelp') : '', p.order_known === false ? t('orderHelp') : ''].filter(Boolean) : []);
