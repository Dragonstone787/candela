// The site's languages: those of the program (web/js/lib/i18n.js). English is written in the pages; every other language
// has one file with the English text and its translation (i18n/de.mjs), and i18n/de/guide/… for whole pages. The program's
// own words for features and effects are taken from its translations. A text without a translation, or a translation
// whose text is gone, fails the build.
import fs from 'node:fs';
import path from 'node:path';
import { LANGUAGES } from '../web/js/lib/i18n.js';

export { LANGUAGES };
const HERE = path.join(import.meta.dirname, 'i18n'), PROGRAM = path.join(import.meta.dirname, '../web/js/i18n');
/** A language's folder on the site: none for English. @param {string} id */
export const dirOf = (id) => (id === 'en' ? '' : id.toLowerCase() + '/');

let lang = 'en', own = {}, program = {}; const missing = new Map(), used = new Set();
export const language = () => lang;
/** The language of what is built next. @param {string} id */
export async function speak(id) {
  lang = id; own = {}; program = {}; if (id === 'en') return;
  own = (await import(path.join(HERE, id + '.mjs'))).default;
  const [catalogue, effects] = await Promise.all(['catalogue', 'effects'].map((f) => import(path.join(PROGRAM, id, f + '.js')).then((m) => m.default)));
  program = { ...catalogue['catalogue.features'], ...effects['effects.catalogue'] };
}
// French sets a space that doesn't break before these signs and inside its quotes.
export const spaced = (s) => (lang === 'fr' ? s.replace(/ ([?!:;»%])/g, '\u00a0$1').replace(/« /g, '«\u00a0') : s);
/** `text` in the language of the page. {name} is filled in from `values`, {a} and {/a} with a link's two ends. @param {string} text @param {Record<string, string | number>} [values] @param {string} [key]  The program's name of an effect. */
export function t(text, values, key) {
  let s = text;
  if (lang !== 'en') { if (Object.hasOwn(own, text)) used.add(lang + '|' + text); s = own[text] ?? program[key ?? text]; if (s === undefined) { missing.set(lang, (missing.get(lang) || new Set()).add(text)); s = text; } }
  return spaced(s).replace(/\{(\/?\w+)\}/g, (m, k) => (values && k in values ? String(values[k]) : m));
}
/** The Markdown file of a page in the language on show, and whether it is translated. @param {string} src  docs/guide/disclaimer.md */
export const sourceOf = (src) => { const own = 'site/i18n/' + lang + src.slice(4); return lang !== 'en' && fs.existsSync(path.join(import.meta.dirname, '..', own)) ? { file: own, translated: true } : { file: src, translated: lang === 'en' }; };
/** The texts of the scripts in static/, `say('…')` there: for words.js. @param {string} folder */
export const scripted = (folder) => Object.fromEntries([...new Set(fs.readdirSync(folder).filter((f) => f.endsWith('.js')).flatMap((f) => [...fs.readFileSync(path.join(folder, f), 'utf8').matchAll(/\bsay\((?:'((?:[^'\\]|\\.)*)'|"([^"]*)")/g)].map((m) => (m[1] ?? m[2]).replaceAll("\\'", "'"))))].map((s) => [s, t(s)]));
/** What is wrong with the translations, as lines of text. */
export async function problems() {
  const out = [...missing].flatMap(([l, s]) => [...s].map((x) => `i18n/${l}.mjs has no translation of: ${x}`));
  for (const { id } of LANGUAGES) if (id !== 'en') for (const k of Object.keys((await import(path.join(HERE, id + '.mjs'))).default)) if (!used.has(id + '|' + k)) out.push(`i18n/${id}.mjs: no page has this text any more: ${k}`);
  return out;
}
