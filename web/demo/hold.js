// @ts-check
// The demo keeps nothing in the visitor's browser until they do something in it: the website
// notes its look and language as it opens, and the page around the demo gives it its theme,
// both before anybody has touched it. Until a key or a press inside the demo, what is written
// to its storage stays in memory, and is read back from there. The first write after one puts
// all of it into the storage.

/**
 * @param {Storage} storage  The browser's; its methods are replaced on `methods`.
 * @param {{ methods?: Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>, inputs?: EventTarget, real?: (e: Event) => boolean, kept?: () => void }} [o]
 *   `real`: whether a person did it, and `kept`: called once, when the storage is first written.
 */
export function holdWrites(storage, { methods = Storage.prototype, inputs = globalThis, real = (e) => e.isTrusted, kept } = {}) {
  /** What was written so far, and not into the storage. @type {Map<string, string> | null} */
  let held = new Map();
  let touched = false;
  const { getItem, setItem, removeItem } = methods;

  // A click or a change alone is what a screen reader or a voice makes.
  const INPUTS = ['pointerdown', 'keydown', 'click', 'input', 'change'];
  /** @param {Event} e */
  const touch = (e) => {
    if (!real(e)) return;
    touched = true;
    for (const kind of INPUTS) inputs.removeEventListener(kind, touch, true);
  };
  for (const kind of INPUTS) inputs.addEventListener(kind, touch, true);

  methods.getItem = function (key) {
    return (this === storage ? held?.get(String(key)) : undefined) ?? getItem.call(this, key);
  };
  methods.removeItem = function (key) {
    if (this === storage) held?.delete(String(key));
    removeItem.call(this, key);
  };
  methods.setItem = function (key, value) {
    if (this !== storage || !held) { setItem.call(this, key, value); return; }
    held.set(String(key), String(value));
    if (!touched) return;
    const all = held;
    held = null;
    for (const [k, v] of all) setItem.call(storage, k, v);
    kept?.();
  };
}
