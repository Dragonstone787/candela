// @ts-check
// What the Candela app's window on Windows (app/candela-app) and the page it shows
// tell each other. In a browser this does nothing.
//
// - Ten minutes after its window was minimised or closed, the app closes the
//   web view to free its memory. First it asks `candelaHolds()` what that would
//   lose: "unsaved" (changes that aren't saved), "dialog" (an open dialog, such as
//   an import), or "" (nothing: the page opens again where it was).
// - The page tells the app its background, once it is there and whenever the theme
//   changes: the window opens in that colour next time, before any page is there.

import { unsavedWork } from './core.js';
import { onColors } from './kit/clock.js';

/** What closing the page would lose. @returns {'unsaved' | 'dialog' | ''} */
function holds() {
  if (unsavedWork(null).length) return 'unsaved';
  // The search's dialog holds nothing worth keeping.
  return document.querySelector('dialog:modal:not(.shell-palette)') ? 'dialog' : '';
}

/** The page's background as `#rrggbb`, or '' where it isn't one plain colour. */
function background() {
  const rgb = /^rgb\((\d+), (\d+), (\d+)\)$/.exec(getComputedStyle(document.body).backgroundColor);
  return rgb ? `#${rgb.slice(1).map((n) => Number(n).toString(16).padStart(2, '0')).join('')}` : '';
}

/** The page is there: the app may ask it, and hears its background. */
export function startAppWindow() {
  Object.assign(window, { candelaHolds: holds });
  const ipc = /** @type {any} */ (globalThis).ipc;
  if (typeof ipc?.postMessage !== 'function') return;
  let told = '';
  const tell = () => {
    const now = background();
    if (!now || now === told) return;
    told = now;
    ipc.postMessage(`background ${now}`);
  };
  onColors({ draw: tell }, new AbortController().signal);
}
