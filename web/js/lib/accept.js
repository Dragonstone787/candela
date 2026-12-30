// @ts-check
// Which files a file control takes, as its `accept` says (".json,.vsix",
// "image/*", "application/json"): checked on the files themselves when they are
// dropped or chosen, and guessed from the types alone while they are dragged
// over (a drag shows types, never names).

import { listText } from './format.js';
import { messages } from './i18n.js';

/** Types browsers give files of these extensions (enough to tell while dragging). */
const TYPE_OF = /** @type {Record<string, string>} */ ({
  '.json': 'application/json',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.gif': 'image/gif',
  '.webp': 'image/webp',
  '.svg': 'image/svg+xml',
  '.txt': 'text/plain',
  '.csv': 'text/csv',
  '.zip': 'application/zip',
});

/** Extensions whose files come with types that vary, but always of one family. */
const FAMILY_OF = /** @type {Record<string, string>} */ ({
  '.vsix': 'application/',
  ...Object.fromEntries(['.mp3', '.m4a', '.aac', '.wav', '.flac', '.ogg', '.oga', '.opus', '.weba'].map((e) => [e, 'audio/'])),
});

/** What a family of types is called in a message. */
const FAMILY = { image: 'image', audio: 'audio', video: 'video', text: 'text' };
const t = messages('shell.accept', FAMILY);

/**
 * The parts of an accept list, lower case: ".json", "image/*", "application/json".
 * @param {string} accept
 * @returns {string[]}
 */
export function parseAccept(accept) {
  return String(accept || '').split(',').map((s) => s.trim().toLowerCase()).filter(Boolean);
}

/** @param {string} type @param {string} rule */
const typeMatches = (type, rule) => (rule.endsWith('/*') ? type.startsWith(rule.slice(0, -1)) : type === rule);

/**
 * Whether a file fits the accept list (an empty list takes any file).
 * @param {{ name: string, type: string }} file
 * @param {string[]} accept  from parseAccept()
 */
export function fileFits(file, accept) {
  if (!accept.length) return true;
  const name = String(file.name || '').toLowerCase();
  const type = String(file.type || '').toLowerCase();
  return accept.some((rule) => (rule.startsWith('.') ? name.endsWith(rule) : !!type && typeMatches(type, rule)));
}

/**
 * Whether a dragged file of this type can fit: true, false, or null when that
 * can't be told before the drop (no type, or an extension of no known type).
 * @param {string} type
 * @param {string[]} accept
 * @returns {boolean | null}
 */
export function typeFits(type, accept) {
  if (!accept.length) return true;
  const t = String(type || '').toLowerCase();
  if (!t) return null;
  let unsure = false;
  for (const rule of accept) {
    if (rule.startsWith('.')) {
      const known = TYPE_OF[rule];
      if (known === t) return true;
      // Of no known type: it may be this one, unless its family rules that out
      // (a .vsix is never an image).
      if (!known && (!FAMILY_OF[rule] || t.startsWith(FAMILY_OF[rule]))) unsure = true;
    } else if (typeMatches(t, rule)) {
      return true;
    }
  }
  return unsure ? null : false;
}

/**
 * The accept list in words: ".json or .vsix", "image". Extensions of a family the
 * list has go without saying ("audio" for "audio/*,.mp3").
 * @param {string[]} accept
 */
export function acceptText(accept) {
  const words = [...new Set(accept.filter((rule) => !accept.includes(`${FAMILY_OF[rule]}*`)).map((rule) => {
    if (rule.startsWith('.')) return rule;
    const [family, sub] = rule.split('/');
    return sub !== '*' ? rule : Object.hasOwn(FAMILY, family) ? t(/** @type {keyof typeof FAMILY} */ (family)) : family;
  }))];
  return listText(words, 'disjunction');
}
