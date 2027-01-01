// @ts-check
// The second half of this browser's sign-in on the PC Candela runs on (see the
// service's web/local_auth.rs): the session's cookie goes to every port of the PC,
// so the page also keeps a key, in this address's own storage, and sends it with
// every request to the API: as the header X-Candela-Key (every fetch, through
// installPageKey), as the live connection's second subprotocol, and in the address
// of a link that can carry no header (a download, keyed()). The page `/local`
// opens keeps it there; a page signed in before keys gets one by itself
// (tradeForKey). Browsers on other computers have none and send none.

/** Where the key is kept (the service's `KEY_STORE`). */
export const KEY_STORE = 'candela.pageKey';
/** The header it goes in. */
export const KEY_HEADER = 'X-Candela-Key';

/** This page's key, '' without one. */
export function pageKey() {
  try { return globalThis.localStorage?.getItem(KEY_STORE) || ''; } catch { return ''; }
}

/** Keeps `key`, as a new token's answer gives it. @param {unknown} key */
export function keepPageKey(key) {
  if (typeof key !== 'string' || !/^[0-9a-f]{24}\.[0-9a-f]{64}$/.test(key)) return;
  try { globalThis.localStorage?.setItem(KEY_STORE, key); } catch { /* private mode: signed in for this page only */ }
}

/**
 * Whether `url` is a request to this service's API.
 * @param {string} url  As written in the page (`/api/…`), or whole.
 * @param {string} here  The page's address.
 */
export function toApi(url, here) {
  try {
    const u = new URL(url, here);
    return u.origin === new URL(here).origin && u.pathname.startsWith('/api/');
  } catch { return false; }
}

/**
 * `url` with the key in its address, for a link to the API that can carry no
 * header; as it is without a key, or elsewhere.
 * @param {string} url
 * @param {string} [key]
 * @param {string} [here]
 */
export function keyed(url, key = pageKey(), here = globalThis.location?.href ?? 'http://localhost/') {
  if (!key || !toApi(url, here)) return url;
  return `${url}${url.includes('?') ? '&' : '?'}candela_key=${encodeURIComponent(key)}`;
}

/** The live connection's subprotocols: `candela` and the key; none without a key. */
export function liveProtocols(key = pageKey()) {
  return key ? ['candela', `candela-key.${key}`] : undefined;
}

/**
 * The page's fetch, sending the key with each request to the API.
 * @param {typeof fetch} fetchNow
 * @param {() => string} key
 * @param {() => string} here
 * @returns {typeof fetch}
 */
export function withKey(fetchNow, key, here) {
  return (input, init) => {
    const k = key();
    const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
    if (!k || !toApi(url, here())) return fetchNow(input, init);
    const headers = new Headers(init?.headers ?? (input instanceof Request ? input.headers : undefined));
    headers.set(KEY_HEADER, k);
    return fetchNow(input, { ...init, headers });
  };
}

/** Sends the key with every fetch of this page from now on. Call once, first. */
export function installPageKey() {
  const g = /** @type {any} */ (globalThis);
  if (typeof g.fetch !== 'function' || g.fetch.candelaKey) return;
  const keyedFetch = withKey(g.fetch.bind(g), pageKey, () => g.location?.href ?? 'http://localhost/');
  /** @type {any} */ (keyedFetch).candelaKey = true;
  g.fetch = keyedFetch;
}

let traded = false;
/**
 * A page signed in before pages had keys gets one for its session (once per page
 * load): whether it did.
 */
export async function tradeForKey() {
  if (traded || pageKey()) return false;
  traded = true;
  try {
    const res = await fetch('/api/local/key', { method: 'POST', cache: 'no-store' });
    if (!res.ok) return false;
    const body = await res.json();
    keepPageKey(body?.key);
    return !!pageKey();
  } catch { return false; }
}
