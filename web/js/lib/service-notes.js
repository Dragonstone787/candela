// @ts-check
// What the service notes about a file someone else made, in the language on show:
// one table for the shared file window (shared_files.rs), the theme import
// (themes/import.rs), the setup import and the profile import (web/profile_files.rs).
// The warning about another computer comes first: it only helps somebody who can read it.
// A note no message says, a newer service's, stays in English.

import { messages, said } from './i18n.js';

messages('shell.serviceNotes', {
  trust: '{why}: save it only if you know that computer and trust the file',
  reaches: '`{key}` reaches another computer ({host})',
  mayReach: '`{key}` may reach another computer: Candela can\'t tell which one `{shown}` is',
  onShare: '`path` is on a network share ({path})',
  mayBeOnShare: '`path` may be on a network share: Candela can\'t tell where %{name}% is',
  unknownType: 'Candela can\'t tell what an adapter of type {type} reads: check the file before saving it',
  ownLayout: 'Candela has a layout of its own with this id: yours is used in its place until you delete it',
  adaptersOff: 'game adapters are switched off in the settings, so it runs once they are on',
  tokenLeftOut: 'the file\'s push token was left out: this PC makes its own',
  themeInclude: 'The theme includes another file ({file}), which only its extension package has: the colours of that file are left out.',
  themeTokens: 'The theme\'s token colours are in another file, which only its extension package has.',
  curvesMax: 'Candela keeps at most {n} fan curves',
  curveNotAdded: 'its fan curve wasn\'t added',
  onlyHere: 'fans, graphics cards and auto-profile rules change only from the PC Candela runs on',
});

/** A note or reason of the service in the language on show. @param {unknown} text @returns {string} */
export const serviceNote = (text) => said('shell.serviceNotes', '', String(text ?? ''));
