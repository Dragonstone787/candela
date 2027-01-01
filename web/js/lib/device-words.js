// @ts-check
// What the drivers say of their own options, in the language on show: the labels,
// choices, units and help texts of a device's settings, and what it can show while
// the PC sleeps. The words are in the area `drivers`, under the English texts, and
// one without a translation shows in English. Only what is shown: a choice is saved
// and sent as the driver wrote it.

import { humanize, languageMark } from './format.js';
import { messages, said, served } from './i18n.js';
import { zoneName } from './reading-names.js';

/** A label, choice, unit or help text of an option. @param {unknown} text @returns {string} */
export function optionText(text) {
  const english = String(text ?? '');
  const shown = served('drivers.options', english);
  // A number out of the English text ("7.5 minutes") gets the decimal mark of the language; "E1.31" isn't one.
  return shown === english ? shown : shown.replace(/(?<![\w.])(\d+)\.(\d+)(?![\w.]*\.?\d)/g, `$1${languageMark()}$2`);
}

/** An option's label, or its key put into words. @param {{ key: string, label?: string }} o */
export const optionName = (o) => (o.label ? optionText(o.label) : humanize(o.key));

/** Why a device offers no other look while the PC sleeps, or what to know about it. @param {unknown} text */
export const sleepNote = (text) => served('drivers.sleep', String(text ?? ''));

// What the service warns of in a setup just typed: strips longer than the monitor's
// edge (products/corsair.rs), a part's layout gone (products/channels.rs). The two
// monitors' patterns come first: the one for a single monitor would take them too.
messages('devices.setupWarnings', {
  'warn.stripsLeft': '{channel}: {mm} mm of strips on the left monitor\'s {whyEdge} edge, which is {len} mm long',
  'warn.stripsRight': '{channel}: {mm} mm of strips on the right monitor\'s {whyEdge} edge, which is {len} mm long',
  'warn.strips': '{channel}: {mm} mm of strips on the {whyEdge} edge, which is {len} mm long',
  'warn.missing': '{whyPort}: the layout {id} is missing (its file deleted?); it is lit as a plain strip of {n} LEDs',
  'warn.top': 'top',
  'warn.right': 'right',
  'warn.bottom': 'bottom',
  'warn.left': 'left',
});

/**
 * A warning about a device's setup in the language on show; an edge and a port's name
 * in words of their own. One no message says stays as it came.
 * @param {unknown} text
 */
export function setupWarning(text) {
  const english = String(text ?? '');
  /** @param {string} part */
  const nested = (part) => {
    const own = said('devices.setupWarnings', 'warn.', part, (x) => x);
    return own !== part ? own : zoneName(part);
  };
  return said('devices.setupWarnings', 'warn.', english, nested);
}
