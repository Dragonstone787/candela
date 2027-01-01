// @ts-check
// The banners about the whole app (docs/develop/website-frame.md, "The frame"): under the page
// header, on every page, in a fixed order; the safety banner (a part too hot, a
// fan stopped) in <body>, over everything, dialogs included (kit/banner.js).
// notices.js, alert-notice.js and updates.js say what they show:
//
//   setBanner('saving', { tone: 'bad', heading: 'Settings can’t be saved', text: why });
//   setBanner('saving', null);   // gone
//
// Screen readers hear a banner as it appears: "bad" and "safety" ones as
// alerts, the others as a status (kit/banner.js).

import { html, render, repeat, signal } from '../base/lit.js';
import '../kit/banner.js';

/**
 * A banner: its key (one banner per key), tone, heading and text (strings or
 * templates), actions (a template of buttons), and whether × hides it; then
 * `onDismiss` is told, to remember it.
 * @typedef {{ key: string, tone: 'info' | 'ok' | 'warn' | 'bad' | 'safety', heading: unknown, text?: unknown,
 *   actions?: unknown, dismissible?: boolean, onDismiss?: () => void }} Banner
 */

/** The order banners show in, by key; keys not listed come last. */
const ORDER = ['hot', 'pairing', 'offline', 'countdown', 'firmware', 'saving', 'alerts', 'recovered', 'gpu', 'update'];
const rank = (/** @type {string} */ key) => {
  const i = ORDER.indexOf(key);
  return i < 0 ? ORDER.length : i;
};

/** The banners on show, in order. */
export const banners = signal(/** @type {Banner[]} */ ([]));
/** @type {Map<string, Banner>} */
const byKey = new Map();

/**
 * Shows banner `key` (replacing the one before it), or none.
 * @param {string} key
 * @param {Omit<Banner, 'key'> | null} spec
 */
export function setBanner(key, spec) {
  if (spec) byKey.set(key, { ...spec, key });
  else if (!byKey.delete(key)) return;
  banners.value = [...byKey.values()].sort((a, b) => rank(a.key) - rank(b.key));
  showSafety();
}

/** × on banner `key`: gone, and its owner is told. @param {string} key */
export function dismissBanner(key) {
  const b = byKey.get(key);
  setBanner(key, null);
  b?.onDismiss?.();
}

/** Where the safety banners are, in <body>. @type {HTMLElement | null} */
let safetyBox = null;

/** The safety banners: in <body>, each in the top layer while it shows. */
function showSafety() {
  const list = banners.value.filter((b) => b.tone === 'safety');
  if (!list.length && !safetyBox) return;
  if (!safetyBox) {
    safetyBox = document.createElement('div');
    safetyBox.className = 'shell-safety';
    document.body.append(safetyBox);
  }
  render(html`${repeat(list, (b) => b.key, (b) => html`<cd-banner tone="safety" .heading=${b.heading} .text=${b.text ?? ''}
    .actions=${b.actions ?? null} ?dismissible=${!!b.dismissible} @close=${() => dismissBanner(b.key)}></cd-banner>`)}`, safetyBox);
  makeRoom(/** @type {HTMLElement | null} */ (safetyBox.querySelector('cd-banner')));
}

/** Watches the safety banner's height, while one shows. @type {ResizeObserver | null} */
let roomFor = null;

/**
 * The safety banner is a strip over the top of the window: the shell moves down
 * by its height (--shell-safety-h, css/shell.css), so it covers no title or link.
 * @param {HTMLElement | null} banner
 */
function makeRoom(banner) {
  roomFor?.disconnect();
  roomFor = null;
  const root = document.documentElement.style;
  if (!banner) { root.removeProperty('--shell-safety-h'); return; }
  roomFor = new ResizeObserver(() => root.setProperty('--shell-safety-h', `${Math.ceil(banner.getBoundingClientRect().height)}px`));
  roomFor.observe(banner);
}
