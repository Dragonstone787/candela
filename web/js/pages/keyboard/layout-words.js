// @ts-check
// What Keybinds › Layouts and its editor say alike (no DOM): the name a layout gets,
// and how putting one on the PC ended (`result` of `/api/keyboard`; docs/develop/api/keyboards.md,
// "Keyboard layouts").

import { DVORAK, MAX_NAME, freeName } from '../../lib/keyboard.js';
import { messages } from '../../lib/i18n.js';

const t = messages('keyboard.words', {
  unknownLayout: 'layout {id}',
  withLetters: '{base} with {letters} letters',
  myKeys: '{base} (my keys)',
  atOnce: '{base} (no dead keys)',
  usAccents: 'US with accents',
  usAccentsLetters: 'US with accents, {letters} letters',
  // How a change ended.
  added: '“{name}” is in your list: Win+Space changes to it.',
  declined: 'Windows didn’t get your permission, so this PC keeps what it had.',
  declinedKept: 'Windows didn’t get your permission, so this PC keeps what it had. Your layout is kept here; save it again for another try.',
  noBase: 'Windows doesn’t have the layout this one starts from.',
  unusable: 'Candela can’t change the layout this one starts from.',
  stillUsed: 'It is out of your list. Another account that is signed in still has it, so it stays on this PC.',
  notTaken: 'The layout is on this PC, but Windows didn’t load it, so your list is as it was. Try again after signing out and in.',
  failed: 'Windows didn’t let Candela do it: {why}',
  asks: 'Windows asks for your permission now. After that it can take a few seconds, as Windows checks the new file first.',
});

/** Windows' permission prompt waits for its answer, two minutes at most, and then the job itself runs. */
export const TIMEOUT = 200000;

/**
 * @typedef {{ name: string, base: string, letters: string | null, swaps: [string, string][], accents_at_once: boolean,
 *   language: string | null, instead: boolean }} Draft  A layout as the service takes it.
 * @typedef {Draft & { id: string, state: 'on' | 'off' | 'changed' | 'missing', languages: string[], moved: string[], known: boolean }} Layout
 * @typedef {{ available: boolean, error: string | null, busy: boolean, layouts: Layout[],
 *   windows: { id: string, name: string, mine: boolean, usable: boolean }[], languages: { tag: string, layouts: string[] }[],
 *   result?: { id: string, code: string, error: string | null } }} View  `GET /api/keyboard`
 * @typedef {{ keys: import('../../lib/keyboard.js').Key[], moved: string[], accents: boolean }} Drawn  `POST /api/keyboard/preview`
 */

/** The parts of a layout the service takes. @param {Draft} d @returns {Draft} */
export const asDraft = (d) => ({
  name: d.name, base: d.base, letters: d.letters, swaps: d.swaps, accents_at_once: d.accents_at_once, language: d.language, instead: d.instead,
});

/** A Windows layout's name. @param {View} view @param {string | null} id */
export const nameOf = (view, id) => view.windows.find((w) => w.id === id)?.name ?? t('unknownLayout', { id: id ?? '' });

/** What a layout's letters are called after: Dvorak's are nobody's country. @param {View} view @param {string} id */
export const lettersName = (view, id) => (id === DVORAK ? 'Dvorak' : nameOf(view, id));

/**
 * What a layout is called until the user gives it a name.
 * @param {View} view @param {{ base: string, letters: string | null, swaps?: [string, string][], accents_at_once: boolean }} d
 */
export function nameFor(view, d) {
  const base = nameOf(view, d.base);
  const named = d.letters ? t('withLetters', { base, letters: lettersName(view, d.letters) })
    : d.accents_at_once && !d.swaps?.length ? t('atOnce', { base }) : '';
  return named && [...named].length <= MAX_NAME ? named : t('myKeys', { base });
}

/**
 * What a ready-made layout is called.
 * @param {View} view @param {import('../../lib/keyboard.js').Ready} ready @param {Drawn} drawn
 */
export function readyName(view, ready, drawn) {
  if (ready.kind !== 'accents') return nameFor(view, ready);
  const named = drawn.moved.length && ready.letters ? t('usAccentsLetters', { letters: lettersName(view, ready.letters) }) : '';
  return named && [...named].length <= MAX_NAME ? named : t('usAccents');
}

/** `name`, or the next one free. @param {View} view @param {string} name @param {string | null} [own]  This layout's id. */
export const free = (view, name, own) => freeName(name, [...view.windows, ...view.layouts.filter((l) => l.id !== own)].map((l) => l.name));

/** That Windows is asking. */
export const asksText = () => t('asks');

/** That a layout is on. @param {string} name */
export const addedText = (name) => t('added', { name });

/**
 * What went wrong, in words; '' when a change went through.
 * @param {View['result']} result @param {boolean} [kept]  What the user made is kept, to try again.
 */
export function trouble(result, kept = false) {
  switch (result?.code) {
    case undefined:
    case 'done': return '';
    case 'declined': return kept ? t('declinedKept') : t('declined');
    case 'no_base': return t('noBase');
    case 'unusable': return t('unusable');
    case 'still_used': return t('stillUsed');
    case 'not_taken': return t('notTaken');
    default: return t('failed', { why: result?.error ?? '' });
  }
}
