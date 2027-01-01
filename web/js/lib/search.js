// @ts-check
// Matching for search (docs/develop/website-frame.md, "Search"), without the DOM: the words
// typed match in any order, each as the start of a word, accents and case
// ignored. A match in the title counts most, then the keywords, then the line
// under it.

/**
 * What search finds: its title, the line under it, more words it is found by,
 * and its group ('pages', 'devices', 'sensors', 'settings', 'actions').
 * @typedef {{ title: string, sub?: string, keywords?: string[], group?: string }} Findable
 */

/** Text without accents, in lower case: "Lüfter" is "lufter". @param {string} s */
export const fold = (s) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

/** The words of a text, folded. @param {string} s */
export const wordsOf = (s) => fold(s).split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/**
 * How well `item` matches the words typed (`query`, as wordsOf gives them):
 * null when one of them starts no word of it. Higher is better.
 * @param {Findable} item
 * @param {string[]} query
 */
export function score(item, query) {
  if (!query.length) return 0;
  const title = wordsOf(item.title);
  const keys = wordsOf((item.keywords ?? []).join(' '));
  const sub = wordsOf(item.sub ?? '');
  let total = 0;
  for (const q of query) {
    const inTitle = title.findIndex((w) => w.startsWith(q));
    if (inTitle >= 0) {
      // A whole word counts more than its start; the first word more than later
      // ones; any word of the title more than a keyword (5 at least, against 4).
      total += (title[inTitle] === q ? 12 : 8) - Math.min(inTitle, 3);
      continue;
    }
    if (keys.some((w) => w.startsWith(q))) { total += 4; continue; }
    if (sub.some((w) => w.startsWith(q))) { total += 2; continue; }
    return null;
  }
  // The title starting with what was typed comes first.
  if (fold(item.title).startsWith(query.join(' '))) total += 6;
  return total;
}

/**
 * The items that match `text`, best first (the order they came in among equals).
 * @template {Findable} T
 * @param {T[]} items
 * @param {string} text
 * @param {number} [max]
 * @returns {T[]}
 */
export function find(items, text, max = 50) {
  const query = wordsOf(text);
  /** @type {{ item: T, s: number, i: number }[]} */
  const hits = [];
  items.forEach((item, i) => {
    const s = score(item, query);
    if (s !== null) hits.push({ item, s, i });
  });
  hits.sort((a, b) => b.s - a.s || a.i - b.i);
  return hits.slice(0, max).map((h) => h.item);
}

/**
 * The recent picks (their ids, newest first) with `id` put first, at most `max`.
 * @param {string[]} recent
 * @param {string} id
 * @param {number} [max]
 */
export function remember(recent, id, max = 8) {
  return [id, ...recent.filter((r) => r !== id)].slice(0, max);
}
