// @ts-check
// A game's events in words (no DOM). Their descriptions come from the service or a
// data source's file in English, "You were hit; the value is 0.5, or 1 for severe
// damage (needs player_name)": a heading, and what to know about it. This module
// takes them apart and has the words of the language on show for the ones Candela
// brings (js/i18n/<language>/service.js, `service.events`); any other description,
// a file of one's own, shows as it came.

import { language, messages, served } from './i18n.js';

const tr = messages('shell.event-words', {
  needsYourInGameName: 'Needs your in-game name.',
});

/** A part of a description as a sentence of its own: "the value is 1" → "The value is 1." @param {string} s */
const sentence = (s) => `${s[0].toUpperCase()}${s.slice(1).replace(/\.?$/, '.')}`;

/**
 * A description's heading and the sentences about it: "You were hit; the value is
 * 0.5 (needs player_name)" → "You were hit" and "The value is 0.5.", "Needs your
 * in-game name." The heading is '' when it says nothing.
 * @param {unknown} description
 * @returns {{ title: string, notes: string[] }}
 */
export function describeEvent(description) {
  let d = String(description || '').trim();
  const notes = [];
  if (/\(needs player_name\)\s*$/i.test(d)) { d = d.replace(/\s*\(needs player_name\)\s*$/i, ''); notes.push(tr('needsYourInGameName')); }
  const semi = d.indexOf(';');
  let title = semi > 0 ? d.slice(0, semi).trim() : d;
  const rest = semi > 0 ? d.slice(semi + 1).trim() : '';
  if (rest) notes.unshift(served('service.events', sentence(rest)));
  // A closing aside, "(near its airspeed or Mach limit)", is detail for the note.
  const aside = /\s*\(([^()]+)\)\s*$/.exec(title);
  if (aside && aside.index > 0) { title = title.slice(0, aside.index); notes.unshift(served('service.events', sentence(aside[1]))); }
  title = title.replace(/\.$/, '');
  return { title: title === 'None' ? '' : served('service.events', title), notes };
}

/** A whole description in the language on show, as one text. @param {unknown} description */
export function eventDescription(description) {
  if (language() === 'en') return String(description || '');
  const { title, notes } = describeEvent(description);
  return notes.length ? `${title}. ${notes.join(' ')}` : title;
}

/** A description within a line, "War Thunder: you were hit": "Kill" → "kill", "HP low" stays, and so does German. @param {unknown} description */
export function eventInLine(description) {
  const text = (language() === 'en' ? String(description) : describeEvent(description).title).trim().replace(/\.$/, '');
  return language() !== 'de' && /^\p{Lu}\p{Ll}/u.test(text) ? text[0].toLowerCase() + text.slice(1) : text;
}
