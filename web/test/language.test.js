// Following the language set in Candela (web/js/language.js): the page loads again once,
// and not at all in a browser that keeps nothing.
import { afterEach, test } from 'node:test';
import assert from 'node:assert/strict';

/** A browser in English whose storage works, or is blocked. @param {boolean} keeps */
function browser(keeps) {
  /** @type {Map<string, string>} */
  const kept = new Map();
  const blocked = () => { throw new Error('storage is blocked'); };
  let loads = 0;
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { language: 'en', languages: ['en'] } });
  Object.defineProperty(globalThis, 'location', { configurable: true, value: { reload: () => { loads += 1; } } });
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: keeps
      ? { getItem: (/** @type {string} */ k) => kept.get(k) ?? null, setItem: (/** @type {string} */ k, /** @type {string} */ v) => kept.set(k, v), removeItem: (/** @type {string} */ k) => kept.delete(k) }
      : { getItem: blocked, setItem: blocked, removeItem: blocked },
  });
  return { loads: () => loads };
}

const before = Object.fromEntries(['navigator', 'location', 'localStorage'].map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
afterEach(() => {
  for (const [k, d] of Object.entries(before)) {
    if (d) Object.defineProperty(globalThis, k, d);
    else Reflect.deleteProperty(globalThis, k);
  }
});

test('another language in the settings loads the page again, once', async () => {
  const { followLanguage } = await import('../js/language.js');
  const b = browser(true);
  followLanguage('de');
  assert.equal(b.loads(), 1);
  followLanguage('de');
  assert.equal(b.loads(), 1, 'it is remembered');
});

test('a browser that keeps nothing stays in its own language instead of loading for ever', async () => {
  const { followLanguage } = await import('../js/language.js');
  const b = browser(false);
  followLanguage('de');
  followLanguage('de');
  assert.equal(b.loads(), 0);
});
