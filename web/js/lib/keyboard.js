// @ts-check
// Keyboard layouts of the user's own (no DOM): the shape of the drawn keyboard
// (kit/keyboard.js) and what stands on its keys, and what the page
// (pages/keyboard/layouts.js) works out about a layout, the ready-made ones among
// them. The contract is `/api/keyboard`
// (docs/develop/api/keyboards.md, "Keyboard layouts"). A key's place goes by the name browsers give
// it (`KeyboardEvent.code`): the one a US keyboard has there, whatever is printed
// on it and whichever layout is on.

import { isObj } from './util.js';

/**
 * What a key types with Shift or AltGr held or without: nothing (null), a text, or
 * an accent that waits for the next letter.
 * @typedef {{ text: string, accent?: boolean } | null} Typed
 * @typedef {{ code: string, changed: boolean, plain: Typed, shift: Typed, altgr: Typed, shift_altgr: Typed }} Key
 *   A key of `POST /api/keyboard/preview`; `changed`: it types something else than in the layout it is made from.
 */

/**
 * A key of the drawing: `code` for one that types a character, else the sign on it;
 * `w`, its width in quarters of a key.
 * @typedef {{ code: string, sign?: string, w: number }} Drawn
 */

/** @param {string} codes @returns {Drawn[]} */
const keys = (codes) => codes.split(' ').map((code) => ({ code, w: 4 }));
/** @param {string} sign @param {number} w @returns {Drawn} */
const other = (sign, w) => ({ code: '', sign, w });

/**
 * The keyboard's rows, each 15 keys wide. `shape`: "iso", as in Europe (a key beside
 * the left Shift, a high Enter with a key left of it), or "ansi", as in America.
 * `ro`: the key beside the right Shift that Brazilian keyboards have.
 * @param {string} shape
 * @param {{ ro?: boolean }} [more]
 * @returns {Drawn[][]}
 */
export function keyboardRows(shape, { ro = false } = {}) {
  const ansi = shape === 'ansi';
  const last = ro ? [...keys('IntlRo'), other('⇧', 7)] : [other('⇧', 11)];
  return [
    [...keys('Backquote Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal'), other('⌫', 8)],
    [other('⇥', 6), ...keys('KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight'),
      ansi ? { code: 'Backslash', w: 6 } : other('⏎', 6)],
    [other('⇪', 7), ...keys('KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote'),
      ...(ansi ? [other('⏎', 9)] : [...keys('Backslash'), other('', 5)])],
    [...(ansi ? [other('⇧', 9)] : [other('⇧', 5), ...keys('IntlBackslash')]),
      ...keys('KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash'), ...last],
  ];
}

/**
 * The keyboard someone most likely has: the American shape for a US layout, else
 * the European one.
 * @param {string | null | undefined} id  Windows' name of the layout printed on it ("00000407").
 */
export const likelyShape = (id) => (/0409$/.test(String(id ?? '')) ? 'ansi' : 'iso');

/** A character as it can be seen: a space or an unseen sign as "␣", a mark that sits on a letter with a circle under it. @param {unknown} typed */
function seen(typed) {
  const text = isObj(typed) && typeof typed.text === 'string' ? typed.text : '';
  if (/^[\p{Z}\p{Cc}\p{Cf}]+$/u.test(text)) return '␣';
  return /^\p{M}/u.test(text) ? `◌${text}` : text;
}

/**
 * What stands on a key, as on a real one: a letter once, as a capital; else Shift's
 * character over the plain one. AltGr's are at the right.
 * @param {Partial<Key> | null | undefined} key
 * @returns {{ letter: boolean, plain: string, shift: string, altgr: string, shiftAltgr: string }}
 */
export function onKey(key) {
  const [plain, shift, altgr, shiftAltgr] = [key?.plain, key?.shift, key?.altgr, key?.shift_altgr].map(seen);
  const letter = plain !== shift && plain.toUpperCase() === shift;
  return {
    letter,
    plain: letter || plain === shift ? '' : plain,
    shift: shift || plain,
    altgr,
    // Shift and AltGr often gives the letter's other case, which says nothing new.
    shiftAltgr: shiftAltgr.toLowerCase() === altgr.toLowerCase() ? '' : shiftAltgr,
  };
}

/** What a key is called: what stands on it, one after the other ("[ {"). @param {Partial<Key> | null | undefined} key */
export function keyName(key) {
  const on = onKey(key);
  return [on.plain, on.shift, on.altgr, on.shiftAltgr].filter(Boolean).join(' ');
}

/**
 * The place next to `code` in a direction, as the arrow keys go; `code` itself at
 * the edge.
 * @param {Drawn[][]} rows @param {string} code
 * @param {'left' | 'right' | 'up' | 'down' | 'first' | 'last'} way
 */
export function nextKey(rows, code, way) {
  // Each row's character keys with the middle of each, in quarters from the left.
  const places = rows.map((row) => {
    let x = 0;
    return row.map((k) => { x += k.w; return { code: k.code, at: x - k.w / 2 }; }).filter((k) => k.code);
  });
  const r = places.findIndex((row) => row.some((k) => k.code === code));
  if (r < 0) return code;
  const row = places[r];
  const i = row.findIndex((k) => k.code === code);
  switch (way) {
    case 'left': return row[Math.max(0, i - 1)].code;
    case 'right': return row[Math.min(row.length - 1, i + 1)].code;
    case 'first': return row[0].code;
    case 'last': return /** @type {{ code: string }} */ (row.at(-1)).code;
    default: {
      const other = places[r + (way === 'up' ? -1 : 1)];
      if (!other) return code;
      return other.reduce((best, k) => (Math.abs(k.at - row[i].at) < Math.abs(best.at - row[i].at) ? k : best)).code;
    }
  }
}

/**
 * The swaps once `a` and `b` are changed over: the same two again undo the last
 * change.
 * @param {[string, string][]} swaps @param {string} a @param {string} b
 * @returns {[string, string][]}
 */
export function swapped(swaps, a, b) {
  const last = swaps.at(-1);
  if (last && last.includes(a) && last.includes(b)) return swaps.slice(0, -1);
  return [...swaps, [a, b]];
}

/** Windows' names for the layouts the ready-made ones are made from. */
const US = '00000409';
const INTERNATIONAL = '00020409';
const GERMAN = '00000407';
const COLEMAK = '00060409';
export const DVORAK = '00010409';

/** Whether a layout is one of English's (the last digits are the language). @param {string} id */
const english = (id) => /09$/.test(id);

/**
 * What `GET /api/keyboard` says of Windows' layouts.
 * @typedef {{ windows: { id: string, name: string, mine: boolean, usable: boolean }[], languages: { tag: string, layouts: string[] }[] }} Windows
 */

/**
 * The layout most likely printed on the user's keyboard: the first in their list that
 * isn't an English one, which is often there for programming, else the first.
 * @param {Windows} view
 */
export function likelyPrinted({ windows, languages }) {
  const usable = new Set(windows.filter((w) => w.usable).map((w) => w.id));
  const mine = languages.flatMap((l) => l.layouts).filter((id) => usable.has(id));
  return mine.find((id) => !english(id)) ?? mine[0] ?? (usable.has(US) ? US : '');
}

/**
 * A ready-made layout: `base` and `letters` are Windows' names, `letters` null where
 * they stay; `kind` says what it is for.
 * @typedef {{ kind: 'us' | 'accents' | 'own' | 'atOnce' | 'german' | 'colemak' | 'dvorak', base: string, letters: string | null, accents_at_once: boolean }} Ready
 */

/**
 * The layouts worth having with `printed` on the keyboard, the most useful first. Some
 * may change nothing there (US letters on a US keyboard): the drawing says which.
 * @param {Windows} view @param {string} printed
 * @returns {Ready[]}
 */
export function readyMade({ windows }, printed) {
  const usable = new Set(windows.filter((w) => w.usable).map((w) => w.id));
  const others = windows.filter((w) => w.mine && ![printed, US, INTERNATIONAL].includes(w.id)).map((w) => w.id);
  /** @param {Ready['kind']} kind @param {string} base @param {string | null} letters @param {boolean} [atOnce] @returns {Ready} */
  const made = (kind, base, letters, atOnce = false) => ({ kind, base, letters: letters === base ? null : letters, accents_at_once: atOnce });
  return [
    made('us', US, printed),
    made('accents', INTERNATIONAL, printed, true),
    ...others.map((id) => made('own', id, printed)),
    made('atOnce', printed, null, true),
    ...(english(printed) && !others.includes(GERMAN) ? [made('german', GERMAN, printed)] : []),
    made('colemak', printed, COLEMAK),
    made('dvorak', printed, DVORAK),
  ].filter((r) => usable.has(r.base) && (!r.letters || usable.has(r.letters)));
}

/**
 * The letters beyond A to Z a layout types with AltGr: those `printed` has on keys of
 * its own if there are any (a German keyboard's ä, ö, ü and ß), else the first few.
 * @param {Partial<Key>[]} keys @param {Partial<Key>[]} printed
 */
export function altgrLetters(keys, printed) {
  const special = (/** @type {Typed | undefined} */ typed) => {
    const text = typed?.text ?? '';
    return /^\p{Ll}$/u.test(text) && !/^[a-zµ]$/.test(text) ? [text] : [];
  };
  const has = keys.flatMap((k) => special(k.altgr));
  const wanted = new Set(printed.flatMap((k) => [...special(k.plain), ...special(k.shift)]));
  const both = has.filter((c) => wanted.has(c));
  return (both.length ? both : has.slice(0, 4)).sort((a, b) => a.localeCompare(b));
}

/** The most characters a layout's name may have (`keyboard/recipe.rs`, `MAX_NAME`). */
export const MAX_NAME = 60;

/**
 * A name no other layout has: `name`, else with a number after it.
 * @param {string} name @param {string[]} taken
 */
export function freeName(name, taken) {
  const has = new Set(taken.map((n) => n.toLowerCase()));
  const cut = (/** @type {string} */ end) => `${[...name].slice(0, MAX_NAME - end.length).join('').trimEnd()}${end}`;
  let free = cut('');
  for (let n = 2; has.has(free.toLowerCase()); n++) free = cut(` ${n}`);
  return free;
}

/**
 * A language of the user's as people say it: "German (Germany)".
 * @param {string} tag  "de-DE" @param {string} locale  The language on show.
 */
export function languageName(tag, locale) {
  try {
    return new Intl.DisplayNames([locale], { type: 'language', languageDisplay: 'standard' }).of(tag) ?? tag;
  } catch {
    return tag;
  }
}
