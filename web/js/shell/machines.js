// @ts-check
// Which machine this window controls, and the other machines linked to it
// (docs/develop/website-frame.md, "The frame"; the roadmap's "This PC just works, other
// machines are linked"). The side nav's top row says it when it matters, so
// nobody changes the fans of the wrong PC: nothing on this PC with nothing
// linked, the machine's name when the window controls another one, and a
// switcher once machines are linked.
//
// Today a window controls the PC whose Candela serves it: this PC, or another
// one this browser was paired with, which the status says (`this_pc: false`).
// Linking machines (one app, several machines) isn't built yet: until it is
// the list of linked machines stays empty, and setLinkedMachines() below is
// the one place that feature gives it.

import { signal } from '../base/lit.js';
import { language } from '../lib/i18n.js';
import { hasPrivate } from '../lib/private.js';
import { on } from '../core.js';
import { t } from './words.js';

/**
 * A machine linked to this one: its name, the address of its Candela (the
 * website that controls it, `http://192.168.1.20:7733/`), whether it answers
 * now, and when it last did (ms since 1970; 0 when never). `thisPc` marks the
 * PC this window runs on, listed when the window controls another one (named
 * "This PC" then).
 * @typedef {{ id: string, name: string, address: string, online: boolean, lastSeen: number, thisPc?: boolean }} LinkedMachine
 */

/**
 * The machine this window controls: its name ('' for this PC, said as "This
 * PC", and for one without a name, "Remote"), whether it is the PC this window runs on, and its address. Whether it
 * answers is the live connection's state (`now.conn`, shell/now-state.js): the
 * only connection a window has is to the machine it controls.
 * @typedef {{ name: string, thisPc: boolean, address: string }} ControlledMachine
 */

/** The machine this window controls; this PC until the status says otherwise. */
export const controlled = signal(/** @type {ControlledMachine} */ ({ name: '', thisPc: true, address: location.origin }));

/** The other machines linked to this one (none until linking exists). */
export const linkedMachines = signal(/** @type {readonly LinkedMachine[]} */ ([]));

/**
 * The linked machines, from the feature that links them (the roadmap's
 * "Linked machines"; it doesn't exist yet). The navigation's switcher lists them.
 * @param {readonly LinkedMachine[]} list
 */
export function setLinkedMachines(list) {
  linkedMachines.value = Object.freeze([...list]);
}

/**
 * The status says whether this window runs on the PC its Candela runs on. The
 * service doesn't give its PC's name, so another PC is called by the name this
 * browser reached it at (`gaming-pc.local`); one reached at an IP address has
 * none: the address isn't for every screen to show.
 */
on('status', (/** @type {any} */ s) => {
  const thisPc = s?.this_pc !== false;
  const name = thisPc || hasPrivate(location.hostname) ? '' : location.hostname;
  const was = controlled.value;
  if (was.thisPc !== thisPc || was.name !== name) controlled.value = { name, thisPc, address: location.origin };
});

/** The controlled machine's name as the navigation shows it. */
export const machineName = () => controlled.value.name || t(controlled.value.thisPc ? 'machine.thisPc' : 'machine.remote');

/**
 * When a machine last answered, in words ("Last seen 3 hours ago"); '' for
 * never.
 * @param {number} at  ms since 1970
 * @param {number} [nowMs]
 */
export function seenText(at, nowMs = Date.now()) {
  if (!at) return '';
  const s = Math.max(0, (nowMs - at) / 1000);
  const rtf = new Intl.RelativeTimeFormat(language(), { numeric: 'auto' });
  const [n, unit] = /** @type {[number, Intl.RelativeTimeFormatUnit]} */ (s < 60 ? [0, 'second'] : s < 3600 ? [Math.round(s / 60), 'minute']
    : s < 86400 ? [Math.round(s / 3600), 'hour'] : [Math.round(s / 86400), 'day']);
  return t('machine.seen', { when: rtf.format(-n, unit) });
}
