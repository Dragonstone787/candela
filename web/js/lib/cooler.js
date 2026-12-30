// A cooler on a CORSAIR COMMANDER CORE's pump port, on the Devices page: the
// check of the pump head ring's size when the controller didn't measure it
// (docs/protocols/corsair-commander-core-lcd.md, section 9.4), and which ELITE
// LCD cap is its screen (the device's `screen_pairing`; lcd/pairing.rs in the
// service). No DOM here.

import { messages } from './i18n.js';

const tr = messages('devices.cooler-lib', {
  'pair.none': 'No screen: you said this cooler has no LCD cap.',
  'pair.missing': 'The LCD cap you picked for this cooler isn’t connected.',
  'pair.picked': 'Its screen is {name}, as you picked.',
  'pair.hub': 'Its screen is {name}: the two are on the same USB hub. If that’s wrong, pick the right one.',
  'pair.only': 'Its screen is {name}, the only LCD cap connected.',
  'pair.noCap': 'No LCD cap is connected, so the pump head is drawn without its screen.',
  'pair.cantTell': 'Candela can’t tell which LCD cap belongs to this cooler: pick it, and Candela remembers it by both serial numbers.',
  cap: 'LCD cap',
  capSerial: '{name} (serial …{end})',
  auto: 'Let Candela pair it',
  gone: 'The one picked before (not connected)',
  noScreen: 'No screen',
  green: 'green',
  blue: 'blue',
  white: 'white',
  yellow: 'yellow',
  magenta: 'magenta',
  cyan: 'cyan',
  portColour: 'port {port} {colour}',
  ringFans: 'For {s} seconds the ring lights red and each fan in its port’s colour ({list}).',
  ringDark: 'For {s} seconds the ring lights red and the fans dark.',
  ringSays: 'A ring all red with every fan in one colour means the size is right. Red on the first fan means the size is too large; a fan’s colour on the ring means it is too small.',
});

/** The option the service offers while the ring wasn't measured. */
export const RING_OPTION = 'pump_ring';
/** The ring check lights the pump head's ring in this colour… */
export const RING_COLOR = '#ff0000';
/** …and each fan port in one of these, port 1 first. */
export const PORT_COLORS = ['#00ff00', '#0000ff', '#ffffff', '#ffff00', '#ff00ff', '#00ffff'];
/** How long the ring check lights the cooler (the service's longest highlight). */
export const RING_CHECK_MS = 10000;
/** The names of the fan ports' colours, for the text beside the check. */
const COLOR_NAMES = [() => tr('green'), () => tr('blue'), () => tr('white'), () => tr('yellow'), () => tr('magenta'), () => tr('cyan')];

/** The colour of fan port `port` (1 and up) in the ring check. @param {number} port */
export const portColor = (port) => PORT_COLORS[(Math.max(1, port) - 1) % PORT_COLORS.length];

/**
 * The ring check as a highlight (`POST /api/devices/{id}/highlight`): the pump
 * head's zone ("Pump · …") red and each fan port's zone ("Fan N · …") port N's
 * colour, the rest dark. It only colours the LEDs Candela streams anyway;
 * nothing is written to the cooler. Null without a pump head zone.
 * @param {any[]} zones the device's zones, `{ name, led_count }` in LED order
 * @returns {{ ranges: { start: number, count: number, color: string }[], fill: string, ms: number } | null}
 */
export function ringCheck(zones) {
  let start = 0;
  let ring = false;
  /** @type {{ start: number, count: number, color: string }[]} */
  const ranges = [];
  for (const z of Array.isArray(zones) ? zones : []) {
    const count = Math.max(0, Math.floor(Number(z?.led_count) || 0));
    const name = String(z?.name || '');
    const fan = /^Fan (\d+) · /.exec(name);
    if (name.startsWith('Pump · ')) {
      ring = true;
      if (count) ranges.push({ start, count, color: RING_COLOR });
    } else if (fan && count) ranges.push({ start, count, color: portColor(Number(fan[1])) });
    start += count;
  }
  return ring ? { ranges, fill: '#000000', ms: RING_CHECK_MS } : null;
}

/**
 * What to look for while the ring check is lit, by the fan ports there are.
 * @param {any[]} zones the device's zones
 */
export function ringCheckText(zones) {
  const ports = (Array.isArray(zones) ? zones : [])
    .map((z) => /^Fan (\d+) · /.exec(String(z?.name || '')))
    .filter((m) => m !== null)
    .map((m) => Number(m[1]));
  const colors = ports.slice(0, 3).map((p) => tr('portColour', { port: p, colour: COLOR_NAMES[(p - 1) % COLOR_NAMES.length]() }));
  const s = RING_CHECK_MS / 1000;
  const first = ports.length ? tr('ringFans', { s, list: `${colors.join(', ')}${ports.length > 3 ? ', …' : ''}` }) : tr('ringDark', { s });
  return `${first} ${tr('ringSays')}`;
}

/**
 * The screen line of a cooler whose screen is an LCD cap of its own: which cap
 * it shows and why, or why none.
 * @param {any} p the device's `screen_pairing`
 */
export function pairingText(p) {
  if (!p || typeof p !== 'object') return '';
  const choices = Array.isArray(p.choices) ? p.choices : [];
  if (p.pick === 'none') return tr('pair.none');
  if (p.pick === 'missing') return tr('pair.missing');
  if (p.screen) {
    const name = choiceLabel(choices.find((c) => c?.id === p.screen) || { id: p.screen });
    if (p.how === 'picked') return tr('pair.picked', { name });
    if (p.how === 'hub') return tr('pair.hub', { name });
    return tr('pair.only', { name });
  }
  if (!choices.length) return tr('pair.noCap');
  return tr('pair.cantTell');
}

/** An LCD cap in the list; its serial number's end is enough to tell two apart, and gives less away. @param {any} c `{ id, name, serial }` */
export function choiceLabel(c) {
  const name = String(c?.name || c?.id || tr('cap'));
  return c?.serial ? tr('capSerial', { name, end: String(c.serial).slice(-4) }) : name;
}

/**
 * The choices of the screen picker: Candela's rule, each cap connected, none.
 * @param {any} p the device's `screen_pairing`
 * @returns {{ value: string, label: string, disabled?: boolean }[]}
 */
export function screenOptions(p) {
  const choices = Array.isArray(p?.choices) ? p.choices : [];
  return [
    { value: 'auto', label: tr('auto') },
    ...choices.filter((c) => c?.id).map((c) => ({ value: String(c.id), label: choiceLabel(c) })),
    ...(p?.pick === 'missing' ? [{ value: 'missing', label: tr('gone'), disabled: true }] : []),
    { value: 'none', label: tr('noScreen') },
  ];
}

/** The picker's value: the user's pick, or "auto". @param {any} p */
export const screenValue = (p) => (typeof p?.pick === 'string' ? p.pick : 'auto');
