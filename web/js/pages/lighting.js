// @ts-check
// Lighting page: one canvas in two modes (lighting-canvas.js), Effects at
// `#/lighting` (lighting-effects.js, the linked lighting of the running
// profile) and Arrange at `#/lighting/layout` (lighting-layout.js, where the
// devices sit). Every address of the page is one view: going from one to the
// other switches the mode in place (update), the stage as it was.

import { PAGES } from '../core.js';
import { lightingCanvas } from './lighting-canvas.js';
import { messages } from '../lib/i18n.js';

const t = messages('lighting', {
  title: 'Lighting',
});

PAGES.lighting = {
  title: t('title'),
  // `#/lighting`, `#/lighting/layout[/<device>]` and `#/lighting/reaction/<event>`:
  // the same view (`#/lighting/effects` leads to the first, lib/route.js).
  key: () => 'lighting',
  mount: (/** @type {HTMLElement} */ root, /** @type {AbortSignal} */ signal, rest = []) => lightingCanvas(root, signal, rest),
};
