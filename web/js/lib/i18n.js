// @ts-check
// The words the website shows go through t(), so they can be translated
// (docs/develop/translations.md). English is the source: each
// page keeps its English messages in one place, and a translation that lacks a
// key shows the English one.
//
// Each page (and the shell) keeps its English messages in one place and gets
// its own t():
//
//   const t = messages('cooling', {
//     title: 'Cooling',
//     fans: { one: '{n} fan', other: '{n} fans' },
//   });
//   t('title');            // 'Cooling'
//   t('fans', { n: 3 });   // '3 fans'
//
// A message is a string, or its plural forms by the plural category of `n`
// (Intl.PluralRules: zero, one, two, few, many, other; `other` is required),
// and `none` for exactly 0 in any language ('No fans').
//
// The translations live in js/i18n/<language>/<area>.js, one module per area,
// each `export default { <scope>: { <key>: <message> } }`. A scope's area is the
// part of its name before the first dot (`settings.general` is in `settings`);
// js/language.js loads the shell's area at the start and a page's areas before
// the page's module, so a page may call t() as its module loads. The shell's own
// modules load before any translation and call t() only as they draw.
//
// This module is pure (no DOM): the tests use it as it is.

/** @typedef {string | Partial<Record<Intl.LDMLPluralRule | 'none', string>> & { other: string }} Message */

/**
 * The languages the website has, English first. `machine`: translated with AI,
 * which the language picker and Settings say.
 * @type {readonly { id: string, name: string, english: string, machine: boolean }[]}
 */
export const LANGUAGES = Object.freeze([
  { id: 'en', name: 'English', english: 'English', machine: false },
  { id: 'de', name: 'Deutsch', english: 'German', machine: true },
  { id: 'fr', name: 'Français', english: 'French', machine: true },
  { id: 'es', name: 'Español', english: 'Spanish', machine: true },
  { id: 'pt-BR', name: 'Português (Brasil)', english: 'Brazilian Portuguese', machine: true },
]);

/** English messages, by scope (a page's name, or 'shell'). @type {Map<string, Record<string, Message>>} */
const english = new Map();
/** Translated messages, by scope. @type {Map<string, Record<string, Message>>} */
const translated = new Map();
let lang = 'en';
/** @type {Intl.PluralRules | null} */
let plurals = null;

/**
 * Fills the {placeholders} of `text` from `values`; unknown ones stay as they are.
 * @param {string} text
 * @param {Record<string, unknown>} [values]
 */
export function format(text, values) {
  if (!values) return text;
  return text.replace(/\{(\w+)\}/g, (m, k) => (Object.hasOwn(values, k) ? String(values[k]) : m));
}

/**
 * The text of `msg` for `values` (its plural form for `values.n`).
 * @param {Message} msg
 * @param {Record<string, unknown>} [values]
 */
function textOf(msg, values) {
  if (typeof msg === 'string') return format(msg, values);
  plurals ??= new Intl.PluralRules(lang);
  const n = values?.n === undefined || values.n === null ? NaN : Number(values.n);
  const form = !Number.isFinite(n) ? msg.other : (n === 0 && msg.none) || (msg[plurals.select(n)] ?? msg.other);
  return format(form, values);
}

/**
 * Registers the English messages of `scope` and gives its t(): the message of a
 * key, in the language on show, with `values` filled in. A key without a message
 * gives the key itself, so a missing one shows instead of breaking the page.
 * @template {Record<string, Message>} M
 * @param {string} scope  'shell', or a page's name ('settings.general')
 * @param {M} messagesEn
 * @returns {(key: keyof M & string, values?: Record<string, unknown>) => string}
 */
export function messages(scope, messagesEn) {
  english.set(scope, messagesEn);
  return (key, values) => {
    const msg = translated.get(scope)?.[key] ?? english.get(scope)?.[key];
    return msg === undefined ? key : textOf(msg, values);
  };
}

/** What a {placeholder} of `english` stands for in `text`, when `text` says that; {n} is a number ("3", "1,950") or a range ("1–6"). @param {string} english @param {string} text */
function read(english, text) {
  /** @type {Set<string>} */
  const named = new Set();
  const pattern = english.split(/\{(\w+)\}/).map((part, i) => {
    if (i % 2 === 0) return part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    if (named.has(part)) return `\\k<${part}>`;
    named.add(part);
    return part === 'n' ? '(?<n>\\d[\\d.,–]*)' : `(?<${part}>.*)`;
  });
  const found = new RegExp(`^${pattern.join('')}$`, 's').exec(text);
  return found && { ...found.groups };
}

/**
 * A sentence the service wrote, in the language on show: the first message of
 * `scope` whose key starts with `prefix` and whose English says the same, with what
 * stands at its {placeholders}: a name as it is, a number at {n}, and at {why} (or {why2}) another
 * such sentence (`nested` says it, when it isn't this one's scope). One that no
 * message says, a newer service's or Windows' own, stays as it is.
 * @param {string} scope @param {string} prefix  'said.' @param {string} text
 * @param {(why: string) => string} [nested]
 * @returns {string}
 */
export function said(scope, prefix, text, nested = (why) => said(scope, prefix, why)) {
  const own = translated.get(scope);
  if (!own || !text) return text;
  for (const [key, msg] of Object.entries(english.get(scope) ?? {})) {
    if (!key.startsWith(prefix) || typeof msg !== 'string') continue;
    const values = own[key] === undefined ? null : read(msg, text);
    if (!values) continue;
    return textOf(own[key], Object.fromEntries(Object.entries(values).map(([k, v]) => [k, k.startsWith('why') ? nested(v) : v])));
  }
  return text;
}

/** The English texts of a scope or a package that have {placeholders}, once asked for (see find). @type {Map<object, string[]>} */
const filled = new Map();

/**
 * What the manufacturers' packages say in the language on show (GET /api/makers/texts):
 * what their connected devices say that no other does, and each package's own texts.
 * @type {{ devices: Record<string, string>, packages: Record<string, Record<string, string>> }}
 */
let makers = { devices: {}, packages: {} };

/** The scopes with what devices say of themselves: the only ones a package's words count in. */
const OF_DEVICES = ['drivers.options', 'readings.zones', 'readings.sensors'];

/**
 * A text of data the service sends in English (an event's description), in the
 * language on show: Candela's own translation of it, else, for what a device says, that of
 * the manufacturer's package it came with.
 * @param {string} scope @param {string} text
 * @returns {string}
 */
export function served(scope, text) {
  return ownWords(scope, text) ?? (OF_DEVICES.includes(scope) ? makersWords(text) : text);
}

/**
 * A text of data the service sends in English, in Candela's own words: the messages of
 * `scope`, an area of the translations that has no messages() of its own, stand under the
 * English texts themselves. One with {placeholders} says every text like it, as in said():
 * a name or a value as it is, a number at {n}, another text of the scope at {why}. Null
 * for one without a translation.
 * @param {string} scope @param {string} text
 * @returns {string | null}
 */
export function ownWords(scope, text) {
  return find(translated.get(scope), text, (why) => ownWords(scope, why) ?? why);
}

/** What the package of the device that says `text` calls it, or `text`: by the whole text only. @param {string} text */
export const makersWords = (text) => (Object.hasOwn(makers.devices, text) ? String(makers.devices[text]) : text);

/** A text of `maker`'s package (on its device's own page) in its own words, or `text`. @param {string} maker @param {string} text */
export function packageText(maker, text) {
  const words = Object.hasOwn(makers.packages, maker) ? makers.packages[maker] : {};
  if (Object.hasOwn(words, text)) return String(words[text]);
  for (const key of like(words)) {
    const found = numbers(key, text);
    if (found) return found.reduce((is, n) => is.replace('{n}', () => n), String(words[key]));
  }
  return text;
}

/**
 * The numbers that stand at each {n} of `pattern` when it says `text`, or null. A package
 * wrote the pattern, so it is no regular expression: it looks at the text once
 * (crates/candela-maker/src/texts.rs does the same).
 * @param {string} pattern @param {string} text @returns {string[] | null}
 */
function numbers(pattern, text) {
  const [start, ...parts] = pattern.split('{n}');
  if (!text.startsWith(start)) return null;
  const found = [];
  let at = start.length;
  for (const part of parts) {
    const n = /^\d+(?:[.,–]\d+)*/.exec(text.slice(at))?.[0];
    if (!n || !text.startsWith(part, at + n.length)) return null;
    found.push(n);
    at += n.length + part.length;
  }
  return at === text.length ? found : null;
}

/** The English texts of `words` with {placeholders}. @param {Record<string, unknown>} words */
function like(words) {
  let keys = filled.get(words);
  if (!keys) filled.set(words, keys = Object.keys(words).filter((key) => /\{\w+\}/.test(key)));
  return keys;
}

/** Puts in what the packages say now. @param {any} words  as GET /api/makers/texts answers */
export function setMakersWords(words) {
  makers = { devices: words?.devices ?? {}, packages: words?.packages ?? {} };
  filled.clear();
  added += 1;
}

/** The text of `words` (by the English ones) that says `text`, or null. @param {Record<string, Message> | undefined} words @param {string} text @param {(why: string) => string} nested */
function find(words, text, nested) {
  if (!words || !text) return null;
  if (Object.hasOwn(words, text)) return typeof words[text] === 'string' ? words[text] : null;
  for (const key of like(words)) {
    const values = read(key, text);
    if (values) return textOf(words[key], Object.fromEntries(Object.entries(values).map(([k, v]) => [k, k.startsWith('why') ? nested(v) : v])));
  }
  return null;
}

/**
 * Sets the language and its messages (scope → key → message); keys without one
 * stay English.
 * @param {string} language  A BCP 47 tag, such as 'de'.
 * @param {Record<string, Record<string, Message>>} [byScope]
 */
export function setLanguage(language, byScope = {}) {
  lang = language;
  plurals = null;
  translated.clear();
  addMessages(byScope);
}

/**
 * Adds the translated messages of an area that has loaded (scope → key → message).
 * @param {Record<string, Record<string, Message>>} byScope
 */
export function addMessages(byScope) {
  for (const [scope, msgs] of Object.entries(byScope)) translated.set(scope, { ...translated.get(scope), ...msgs });
  filled.clear();
  added += 1;
}

let added = 0;
/** Counts up when words were added: what was said before may be said in other words now. */
export const wordsAdded = () => added;

/** The language on show, a BCP 47 tag ('en' at first). */
export const language = () => lang;

/** The language's entry in LANGUAGES, English's for one it doesn't have. @param {string} [id] */
export const languageInfo = (id = lang) => LANGUAGES.find((l) => l.id === id) ?? LANGUAGES[0];

/** The area of a scope: the part of its name before the first dot. @param {string} scope */
export const areaOf = (scope) => scope.split('.')[0];

/**
 * The language to show: `choice` when the website has it, else the first of the
 * browser's languages (`preferred`, like navigator.languages) it has, by the
 * whole tag or its language alone (`de-AT` → `de`, `pt-PT` → `pt-BR`), else English.
 * @param {string} choice  The setting: a tag, or '' for the browser's.
 * @param {readonly string[]} [preferred]
 */
export function pickLanguage(choice, preferred = []) {
  const ids = LANGUAGES.map((l) => l.id);
  if (choice && ids.includes(choice)) return choice;
  for (const tag of preferred) {
    const exact = ids.find((id) => id.toLowerCase() === String(tag).toLowerCase());
    if (exact) return exact;
    const base = String(tag).split('-')[0].toLowerCase();
    const same = ids.find((id) => id.split('-')[0].toLowerCase() === base);
    if (same) return same;
  }
  return 'en';
}

/**
 * A list written the way the language on show writes it: "a, b and c".
 * @param {readonly string[]} items
 * @param {Intl.ListFormatType} [type]  'conjunction' (and, at first) or 'disjunction' (or)
 */
export const formatList = (items, type = 'conjunction') => new Intl.ListFormat(lang, { type }).format(items);

/**
 * A label within a sentence: in small letters, but as it is in German, where a
 * noun keeps its capital.
 * @param {string} label
 */
export const inSentence = (label) => (lang === 'de' ? label : label.toLowerCase());

/**
 * A number written the way the language on show writes it, in the browser's region:
 * 12,345.6 in Spanish in Mexico, 12’345.6 in German in Switzerland.
 * @param {number} n
 * @param {Intl.NumberFormatOptions} [options]
 */
export const formatNumber = (n, options) => new Intl.NumberFormat(regional(), options).format(n);

/**
 * The language on show with the browser's region, if it has it: dates in English
 * are 24 Dec in Britain and Dec 24 in the US.
 */
export const regional = () => {
  const of = (/** @type {string} */ tag) => tag.toLowerCase().split('-')[0];
  return (globalThis.navigator?.languages ?? []).map(writable).find((l) => l && of(l) === of(lang)) ?? lang;
};

/**
 * A browser's language as Intl takes it, or '' when it can't. On Linux, Chromium
 * may add the system's variant: "en-US@posix" where no language is set, which Intl
 * throws at.
 * @param {string} tag
 */
export function writable(tag) {
  const plain = String(tag).split('@')[0];
  try {
    return Intl.getCanonicalLocales(plain)[0] ?? '';
  } catch {
    return '';
  }
}

/**
 * A date or time written the way the language on show writes it, in the browser's region.
 * @param {Date | number} date
 * @param {Intl.DateTimeFormatOptions} [options]
 */
export const formatDate = (date, options) => new Intl.DateTimeFormat(regional(), options).format(date);

/** Formats of a time of day by region and what they show: an axis asks for the same at every drawing. @type {Map<string, Intl.DateTimeFormat>} */
const clocks = new Map();

/**
 * A time of day as the reader's clock writes it, in the browser's region: "20:15"
 * on a 24-hour clock, "8:15 PM" on a 12-hour one (no leading zero); with
 * `seconds`, the seconds too. `more` adds other parts, such as the day and month.
 * @param {Date | number} time
 * @param {{ seconds?: boolean } & Intl.DateTimeFormatOptions} [opts]
 */
export function formatTime(time, { seconds = false, ...more } = {}) {
  const where = regional();
  const key = `${where} ${seconds} ${JSON.stringify(more)}`;
  let f = clocks.get(key);
  if (!f) {
    const twelve = new Intl.DateTimeFormat(where, { hour: 'numeric' }).resolvedOptions().hour12;
    f = new Intl.DateTimeFormat(where, { ...more, hour: twelve ? 'numeric' : '2-digit', minute: '2-digit', ...(seconds ? { second: '2-digit' } : {}) });
    clocks.set(key, f);
  }
  return f.format(time);
}

/**
 * Every English message, by scope: what a translation starts from.
 * @returns {Record<string, Record<string, Message>>}
 */
export function catalogue() {
  return Object.fromEntries(english);
}
