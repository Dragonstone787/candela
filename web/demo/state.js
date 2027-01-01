// @ts-check
// What the visitor changed in the demo: kept in this browser's local storage, never
// sent anywhere, and gone with "Start over". What isn't changed is what was recorded.

import { clone, isObj } from '../js/lib/util.js';

/** Where it is kept. */
export const KEY = 'candela.demo';

/** The website's own keys in this browser start with this; "Start over" removes them all. */
const OURS = 'candela.';

/**
 * The demo's settings. A change is saved at once.
 * @typedef {object} State
 * @property {{ [name: string]: { scene: any, fans: any, gpu: any, displays?: any, devices?: any } }} profiles  Each with the monitors (`displays`) and mice (`devices`) it sets.
 * @property {string} selected
 * @property {any} quick  The quick lighting over the profile, or null.
 * @property {any} library  Saved looks and palettes.
 * @property {number} brightness
 * @property {number} before  The brightness before the lights went off.
 * @property {any} settings  Changed fields of `/api/settings`.
 * @property {any} appearance
 * @property {any[]} dashboards
 * @property {{ [key: string]: any }} fans  Each channel's settings, by `device/channel`.
 * @property {any[]} curves
 * @property {any} safety
 * @property {{ [id: string]: any }} screens  Each LCD screen's settings.
 * @property {{ level: number, muted: boolean }} volume
 * @property {{ effects: { [device: string]: import('./sound.js').Effects }, programs: { [exe: string]: { volume: number, muted: boolean } } }} sound  What was changed on a sound device, and on a program's volume.
 * @property {any} osd  The on-screen display's settings.
 * @property {{ list: any[], note: boolean }} hotkeys
 * @property {any[]} alerts  The rules.
 * @property {{ values: { [id: string]: any }, presets: { [id: string]: any[] }, at_start: boolean, after_sleep: boolean }} gpu  What is set on each graphics card, and its presets.
 * @property {{ [id: string]: number }} monitors  Each monitor's brightness, in percent.
 * @property {{ own: any[], areas: any[] }} animations  The visitor's own animations and areas.
 * @property {any[]} [themes]  The visitor's own themes, as `GET /api/themes` lists them, with their custom CSS (`css_text`).
 */

/** A short name for the recorded data, so changes to another version's data aren't taken for this one's. @param {string} text */
export const stampOf = (text) => {
  let h = 5381;
  for (let i = 0; i < text.length; i++) h = (Math.imul(h, 33) ^ text.charCodeAt(i)) >>> 0;
  return h.toString(36);
};

export class Store {
  /** @param {Storage | null} storage @param {string} stamp @param {State} recorded */
  constructor(storage, stamp, recorded) {
    this.storage = storage;
    this.stamp = stamp;
    /** @type {State} */
    this.state = clone(recorded);
    try {
      const kept = JSON.parse(storage?.getItem(KEY) ?? 'null');
      if (isObj(kept) && kept.stamp === stamp && isObj(kept.state)) Object.assign(this.state, kept.state);
    } catch { /* unreadable: as recorded */ }
  }

  save() {
    try { this.storage?.setItem(KEY, JSON.stringify({ stamp: this.stamp, state: this.state })); } catch { /* full or refused: until the page closes */ }
  }
}

/** Forgets every change, and what the website itself kept. @param {Storage} storage */
export function startOver(storage) {
  for (const key of Array.from({ length: storage.length }, (_, i) => storage.key(i))) if (key?.startsWith(OURS)) storage.removeItem(key);
}
