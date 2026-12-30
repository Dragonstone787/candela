// @ts-check
// Finding a control again after its part of the page was built anew (no DOM of its
// own: it works on anything shaped like an element, so it can be tested in Node).

/**
 * @typedef {object} ElementLike
 * @property {string} tagName
 * @property {ElementLike | null} parentElement
 * @property {(name: string) => string | null} getAttribute
 */

/** Attributes that name a control or the item it belongs to, whatever its text says. */
const STABLE = ['data-key', 'data-role', 'data-fk', 'data-device', 'data-lcd', 'data-i'];

/**
 * A key for `el` that a rebuilt copy of it shares: the stable attributes of the
 * element and of its ancestors below `root` (a row's `data-i`, a card's
 * `data-device`), and, when the element itself has none, what describes it (its
 * kind, name and label). Two controls can share a key; {@link findAgain} then goes
 * by their order.
 * @param {ElementLike} el
 * @param {ElementLike} root
 */
export function placeKey(el, root) {
  const parts = [];
  let own = false;
  for (let n = /** @type {ElementLike | null} */ (el); n && n !== root; n = n.parentElement) {
    for (const a of STABLE) {
      const v = n.getAttribute(a);
      if (v != null) {
        parts.push(`${a}=${v}`);
        if (n === el) own = true;
        break;
      }
    }
  }
  const attr = (/** @type {string} */ name) => el.getAttribute(name) || '';
  const self = own ? el.tagName : [el.tagName, attr('type'), attr('name'), attr('aria-label'), attr('placeholder')].join('|');
  return `${parts.reverse().join('/')}#${self}`;
}

/**
 * Where `el` is among `all` (the candidates in document order): its key and its
 * position among the candidates with the same key.
 * @param {ElementLike} el
 * @param {ElementLike[]} all
 * @param {ElementLike} root
 * @returns {{ key: string, nth: number }}
 */
export function placeOf(el, all, root) {
  const key = placeKey(el, root);
  const same = all.filter((x) => placeKey(x, root) === key);
  return { key, nth: Math.max(0, same.indexOf(el)) };
}

/**
 * The control at `place` among `all` after a rebuild: the same key at the same
 * position, else the last one with that key, else null.
 * @template {ElementLike} T
 * @param {T[]} all
 * @param {{ key: string, nth: number }} place
 * @param {ElementLike} root
 * @returns {T | null}
 */
export function findAgain(all, place, root) {
  const same = all.filter((x) => placeKey(x, root) === place.key);
  return same[place.nth] || same[same.length - 1] || null;
}
