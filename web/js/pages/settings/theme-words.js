// @ts-check
// The words of the parts editor (theme-parts.js): what the parts and roles of a
// theme are called, and where a colour came from. The engine (theme/engine.js)
// says that last in English, the theme's own keys and colours in it as they are.

import { messages, said } from '../../lib/i18n.js';

/** The parts, by the engine's PARTS. */
const part = messages('settings.theme-part', {
  page: 'Page and cards',
  text: 'Text',
  lines: 'Lines and focus',
  accent: 'Accent',
  status: 'Status',
  charts: 'Charts',
  stage: 'Scene editor',
  drawings: 'Device drawings',
  tiles: 'Dashboard tiles',
});

/** @param {string} id */
export const partName = (id) => part(/** @type {'page'} */ (id));

const ROLES = {
  canvas: 'Page',
  nav: 'Navigation',
  'surface-1': 'Cards',
  'surface-2': 'Inputs and wells',
  'surface-3': 'Selected rows',
  popover: 'Menus and popovers',
  hover: 'Hover',
  text: 'Text',
  'text-2': 'Secondary text',
  'text-3': 'Faint text',
  line: 'Lines',
  'line-strong': 'Control borders',
  focus: 'Focus ring',
  accent: 'Accent',
  'on-accent': 'Text on the accent',
  'accent-text': 'Links',
  ok: 'Good',
  warn: 'Warning',
  bad: 'Problem',
  'on-ok': 'Text on good',
  'on-warn': 'Text on warning',
  'on-bad': 'Text on problem',
  grid: 'Chart grid',
  track: 'Tracks',
  stage: 'Stage',
  'stage-grid': 'Stage grid',
  'stage-selection': 'Selection',
  'ill-plate': 'Plate',
  'ill-body': 'Body',
  'ill-detail': 'Details',
  'ill-stroke': 'Outlines',
  'ill-screen': 'Screens',
  'ill-diffuser': 'Diffusers',
  'led-off': 'LEDs that are off',
  'led-backdrop': 'Behind previews',
  'tile-temperature': 'Temperature',
  'tile-load': 'Load',
  'tile-fan': 'Fans',
  'tile-power': 'Power',
  'tile-clock': 'Clocks',
  'tile-game': 'Games',
  series: 'Series {n}',
  tag: 'Tag {n}',
};
const role = messages('settings.theme-role', ROLES);

/** A role's name: "Cards", "Series 3"; one without a name, its key. @param {string} id */
export function roleName(id) {
  const [, kind, n] = /^(series|tag)-(\d)$/.exec(id) ?? [];
  if (kind) return role(/** @type {'series'} */ (kind), { n });
  return Object.hasOwn(ROLES, id) ? role(/** @type {keyof typeof ROLES} */ (id)) : id;
}

messages('settings.theme-from', {
  chosen: 'chosen in Appearance',
  lighting: 'your lighting',
  dark: 'dark theme',
  light: 'light theme',
  graphite: 'graphite',
  stroke: 'stroke with {n} % accent',
  between: 'derived between text and cards',
  canvas: 'derived from the canvas',
  from: 'derived from {key}',
  derived: 'derived',
  palette: 'palette {hex}',
  equals: '{key} equals the text; {why}',
  // In brackets after one of these.
  used: 'most used',
  bw: 'black or white',
  none: 'no fitting palette colour',
  level: '{key} doesn\'t fit this level',
  cards: 'the cards take {key}',
  border: '{key} is a coloured border',
  faint: '{key} is too faint',
  strong: '{key} is too strong',
  grey: '{key} is grey',
  hue: '{key} is a status colour',
  textColour: 'the text colour',
  theCanvas: 'the canvas',
  moved: 'moved so that the status colours differ',
});

/** Where a colour came from: "palette #1a2b3c (editor.background doesn't fit this level)". @param {string} from */
export function fromText(from) {
  const say = (/** @type {string} */ text) => said('settings.theme-from', '', text);
  const at = /^(.*?) \((.*)\)$/.exec(from);
  return at ? `${say(at[1])} (${at[2].split(', ').map(say).join(', ')})` : say(from);
}
