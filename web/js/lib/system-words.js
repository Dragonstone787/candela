// @ts-check
// What the service says of this PC (GET /api/system, /api/system/pawnio) in the
// language on show: the drivers and programs Candela needs, what an install is
// doing and how it went, and what other lighting programs control. The words are in
// the area `system`, under the English texts. What Windows, winget or a server
// answered stays as it came, within the sentence that tells it.

import { language, served } from './i18n.js';

/** What something is for or which part it is, as a list names it: "RAM lighting", "Driver", "the motherboard's fan headers". @param {string} text */
export const systemPart = (text) => served('system.parts', text);

/**
 * A sentence of the service, or one it joins of several with "; " (the WinUSB driver's
 * devices: "Kraken has the HidUsb driver; receiver has no driver."), each said when each is
 * known: a {device} of the whole would take in the others. French puts a space before the ";".
 * @param {string} one
 */
function sentence(one) {
  const all = one.endsWith('.') ? one.slice(0, -1).split('; ').map((x) => `${x}.`) : [];
  const each = all.map((x) => served('system.said', x));
  if (all.length < 2 || each.some((x, i) => x === all[i])) return served('system.said', one);
  return each.map((x, i) => (i < each.length - 1 ? x.replace(/\.$/, '') : x)).join(language() === 'fr' ? '\u00a0; ' : '; ');
}

/**
 * What the service says in whole sentences, said one by one: several stand together
 * ("Installed. Restart Windows to finish.").
 * @param {string} text @returns {string}
 */
export const systemSaid = (text) => (text ? text.split(/(?<=[.?]) (?=[A-Z]|winget )/).map(sentence).join(' ') : text);
