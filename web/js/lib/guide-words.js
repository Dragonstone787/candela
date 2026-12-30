// @ts-check
// How a game is set up, in the language on show: the text of a built-in data source
// before the file it asks for (lib/adapters.js, describeTemplate). The words are in
// the area `guides`, under the English texts, as a data source the user saved keeps
// its own copy of them, which may be older or changed: that one stays as it is.

import { served } from './i18n.js';

/** @param {string} intro */
export const guideText = (intro) => served('guides.steps', intro);
