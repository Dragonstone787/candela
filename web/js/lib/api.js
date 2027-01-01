// @ts-check
// The API client (no DOM; it needs only fetch). The contract is docs/develop/api/README.md.

import { messages } from './i18n.js';
import { isObj } from './util.js';
import { tradeForKey } from './page-key.js';

const t = messages('shell.api', {
  cantReach: 'Can\'t reach the Candela service.',
  slow: 'The Candela service didn\'t answer within {s} s.',
  unsupported: 'This version of the Candela service does not support that yet.',
  answered: 'The service answered {status}',
  signIn: 'This browser isn’t signed in to Candela on this PC.',
});

/** How long a request may take before the website gives up on it, in ms. */
export const TIMEOUT = 15000;
/**
 * For requests that wait on hardware, Windows or the network: installing an update
 * or a driver, flashing a screen, a prompt for administrator rights, a rescan.
 */
export const LONG_TIMEOUT = 120000;

export class ApiError extends Error {
  /**
   * @param {string} message
   * @param {number} status  The HTTP status, 0 when there was no answer.
   * @param {string} path
   * @param {boolean} [missing]  The endpoint doesn't exist in this service build.
   */
  constructor(message, status, path, missing = false) {
    super(message);
    this.status = status;
    this.path = path;
    // The endpoint doesn't exist in this service build (an older version).
    this.missing = missing;
    /** No answer within the time allowed. */
    this.timeout = false;
    /** This browser is on another computer and isn't paired with the service yet. */
    this.pairing = false;
    /** This browser is on the PC Candela runs on and isn't signed in (the local token). */
    this.local = false;
    /** The answer's fields. @type {Record<string, unknown> | null} */
    this.data = null;
  }
}

/**
 * @typedef {object} ApiOptions
 * @property {number} [timeout]  Milliseconds before giving up ({@link TIMEOUT} by default).
 * @property {AbortSignal} [signal]  Gives up at once when it is aborted: the service is told, too.
 * @property {boolean} [keepalive]  Sent though the page goes away meanwhile.
 * @property {string | null} [match]  The tag of the state this change was made for: the
 *   service refuses it (412) when something else changed that state meanwhile.
 * @property {(tag: string | null) => void} [onTag]  Gets the tag of the state the answer is about.
 * @property {boolean} [file]  The answer is a file: resolves to `{ blob, headers }`.
 */

/** @type {(() => void) | null} */
let pairingNeeded = null;
/**
 * Runs `fn` whenever the service answers that this browser must be paired first
 * (401 with `pairing: true`): a browser on another computer needs the pairing code
 * shown in Settings on the PC Candela runs on.
 * @param {(() => void) | null} fn
 */
export function whenPairingNeeded(fn) { pairingNeeded = fn; }

/** @type {(() => void) | null} */
let signInNeeded = null;
/**
 * Runs `fn` whenever the service answers that this browser must sign in first (401
 * with `local: true`, or a status with `signed_in: false`): a browser on the PC
 * Candela runs on needs the cookie that opening Candela from its tray icon or
 * `candela open` gives it.
 * @param {(() => void) | null} fn
 */
export function whenSignInNeeded(fn) { signInNeeded = fn; }

/** When the Candela app was last asked to sign its window in again. */
let appAsked = 0;
/**
 * Not signed in: inside the Candela app's window, the app signs it in again (it
 * has the token: after a new token, a fresh window profile); at most every 10 s.
 */
function signIn() {
  // Signed in before pages had keys (an update since): the session gets one, and
  // the page starts again with it.
  tradeForKey().then((got) => { if (got) globalThis.location?.reload(); });
  signInNeeded?.();
  const ipc = /** @type {any} */ (globalThis).ipc;
  if (typeof ipc?.postMessage !== 'function' || Date.now() - appAsked < 10000) return;
  appAsked = Date.now();
  try { ipc.postMessage('sign-in'); } catch { /* not the app's window after all */ }
}

/**
 * Calls the API and returns the answer's JSON (or text). Rejects with an
 * {@link ApiError}: the service's own error text when it sent one, `missing` when
 * this service build lacks the endpoint, `timeout` when no answer came in time.
 * @param {string} method
 * @param {string} path
 * @param {unknown} [body]  Sent as JSON; a file (a Blob) is sent as it is.
 * @param {ApiOptions} [options]
 * @returns {Promise<any>}
 */
export async function api(method, path, body, { timeout = TIMEOUT, signal, keepalive = false, match, onTag, file = false } = {}) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), timeout);
  /** @type {RequestInit & { headers: Record<string, string> }} */
  const opts = { method, cache: 'no-store', headers: {}, signal: signal ? AbortSignal.any([ctrl.signal, signal]) : ctrl.signal, ...(keepalive ? { keepalive } : {}) };
  if (match) opts.headers['If-Match'] = match;
  if (body instanceof Blob) {
    opts.headers['Content-Type'] = 'application/octet-stream';
    opts.body = body;
  } else if (body !== undefined) {
    opts.headers['Content-Type'] = 'application/json';
    opts.body = JSON.stringify(body);
  }
  let res;
  let text;
  try {
    res = await fetch(path, opts);
    if (file && res.ok) return { blob: await res.blob(), headers: res.headers };
    text = await res.text();
  } catch {
    if (signal?.aborted) throw new ApiError('Nobody waits for this answer any more.', 0, path);
    if (ctrl.signal.aborted) {
      const err = new ApiError(t('slow', { s: Math.round(timeout / 1000) }), 0, path);
      err.timeout = true;
      throw err;
    }
    throw new ApiError(t('cantReach'), 0, path);
  } finally {
    clearTimeout(timer);
  }
  let data = null;
  if (text) {
    try { data = JSON.parse(text); } catch { data = text; }
  }
  if (!res.ok) {
    const own = isObj(data) && typeof data.error === 'string' && data.error;
    const missing = !own && (res.status === 404 || res.status === 405);
    const msg = own
      || (typeof data === 'string' && data.trim().slice(0, 400))
      || (missing ? t('unsupported') : t('answered', { status: `${res.status} ${res.statusText}`.trim() }));
    const err = new ApiError(msg, res.status, path, missing);
    err.data = isObj(data) ? data : null;
    err.pairing = res.status === 401 && isObj(data) && data.pairing === true;
    err.local = res.status === 401 && isObj(data) && data.local === true;
    if (err.pairing) pairingNeeded?.();
    if (err.local) signIn();
    throw err;
  }
  // The status a browser that isn't signed in gets: only what finds the service.
  if (isObj(data) && data.signed_in === false && path.startsWith('/api/status')) {
    const err = new ApiError(t('signIn'), 401, path);
    err.data = data;
    err.local = true;
    signIn();
    throw err;
  }
  onTag?.(res.headers.get('ETag'));
  return data;
}
/** @param {string} p @param {ApiOptions} [o] */
api.get = (p, o) => api('GET', p, undefined, o);
/** @param {string} p @param {unknown} [b] @param {ApiOptions} [o] */
api.post = (p, b, o) => api('POST', p, b, o);
/** @param {string} p @param {unknown} [b] @param {ApiOptions} [o] */
api.put = (p, b, o) => api('PUT', p, b, o);
/** @param {string} p @param {unknown} [b] @param {ApiOptions} [o] */
api.patch = (p, b, o) => api('PATCH', p, b, o);
/** @param {string} p @param {ApiOptions} [o] */
api.del = (p, o) => api('DELETE', p, undefined, o);

/**
 * Whether the service gave no answer at all (it stopped, hangs, or can't be
 * reached), as opposed to answering with an error.
 * @param {unknown} err
 */
export const unanswered = (err) => err instanceof ApiError && err.status === 0;

/** Endpoints this service build doesn't have, so they aren't asked again. */
const missingEndpoints = new Set();
/**
 * GET that returns null when the endpoint doesn't exist in this service build.
 * @param {string} path
 * @returns {Promise<any>}
 */
export async function apiMaybe(path) {
  if (missingEndpoints.has(path)) return null;
  try { return await api.get(path); } catch (e) {
    if (e instanceof ApiError && e.missing) { missingEndpoints.add(path); return null; }
    throw e;
  }
}
