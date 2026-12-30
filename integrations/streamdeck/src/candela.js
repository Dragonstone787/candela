// Finds Candela's service on this PC and talks to its API. This runs in the
// plugin's Node.js side only: the property inspector is a web page, and Candela
// refuses web pages from other sites.
//
// Candela is found the way `candela open` and the tray app find it: its
// instance file names the address and holds a secret, and Candela proves it
// knows that secret (`GET /api/status?nonce=…`). Several Windows accounts may
// each run a Candela of their own, so the plugin never guesses the address: when
// the file doesn't find it, it uses only an address the user set.
//
// Candela answers programs on this PC only with the account's local token
// (`local-token.txt` next to the instance file, which only the account can read),
// sent as `Authorization: Bearer`. The plugin sends it only to the Candela the
// instance file found, and only right after that Candela proved again, for a
// fresh nonce, that it knows the file's secret (requests that start together
// share one proof): a program that took the port after Candela ended never gets
// it. A proof that fails sends nothing more, and Candela is looked for again.
// Never to an address the user set, which nothing proves (that Candela must then
// run with --open-local-api).

import { createHmac, randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

/** How long one request may take. */
export const TIMEOUT_MS = 3000;
/** The longest answer read (a status with many devices is a few kB). */
const MAX_ANSWER = 4 * 1024 * 1024;
/** What the proof's message starts with (as in `instance_file.rs`). */
const PROOF_CONTEXT = 'candela-status:';

/**
 * The instance file: `candela/instance.json` in the account's local app data
 * (`%LOCALAPPDATA%` on Windows).
 * @param {Record<string, string | undefined>} [env]
 * @param {string} [platform]
 * @param {string} [home]
 */
export function instancePath(env = process.env, platform = process.platform, home = os.homedir()) {
  if (platform === 'win32') {
    const base = env.LOCALAPPDATA || path.win32.join(home, 'AppData', 'Local');
    return path.win32.join(base, 'candela', 'instance.json');
  }
  if (platform === 'darwin') return path.posix.join(home, 'Library', 'Application Support', 'candela', 'instance.json');
  const xdg = env.XDG_DATA_HOME;
  const base = xdg && path.posix.isAbsolute(xdg) ? xdg : path.posix.join(home, '.local', 'share');
  return path.posix.join(base, 'candela', 'instance.json');
}

/** The local token's file, next to the instance file `instanceFile`. */
export function tokenPathFor(instanceFile) {
  return path.join(path.dirname(instanceFile), 'local-token.txt');
}

/**
 * The local token in `file`: 32 to 128 hex digits (as Candela reads it); null
 * when there is none to read.
 * @param {string} file
 */
export async function readToken(file) {
  const text = await readFile(file, 'utf8').catch(() => null);
  const token = text?.trim() ?? '';
  return /^[0-9a-fA-F]{32,128}$/.test(token) ? token : null;
}

/**
 * `127.0.0.1:7733`, `[::1]:7733` or `localhost:7733` as `{host, port}`; null for
 * anything else (a name, no port, a wildcard address).
 * @param {unknown} text
 * @returns {{ host: string, port: number } | null}
 */
export function parseAddress(text) {
  const s = String(text ?? '').trim();
  const m = /^\[([^\]]+)\]:(\d{1,5})$/.exec(s) || /^([^:[\]\s]+):(\d{1,5})$/.exec(s);
  if (!m) return null;
  let host = m[1];
  if (host.toLowerCase() === 'localhost') host = '127.0.0.1';
  if (!net.isIP(host) || host === '0.0.0.0' || host === '::') return null;
  const port = Number(m[2]);
  return port >= 1 && port <= 65535 ? { host, port } : null;
}

/** Whether `host` is this PC (an address the API takes as "this PC" for sure). */
export function isLoopback(host) {
  return /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host) || host === '::1';
}

/**
 * The instance file's text as `{id, target, secret}`; null unless it names an
 * id, a process and an address (and, if it has a secret, one that is text), as
 * Candela reads it.
 * @param {string} text
 */
export function parseInstance(text) {
  let v;
  try {
    v = JSON.parse(text);
  } catch {
    return null;
  }
  if (!v || typeof v !== 'object') return null;
  const id = typeof v.id === 'string' ? v.id.trim() : '';
  const target = parseAddress(v.addr);
  const pid = v.pid;
  if (!id || !target || !Number.isInteger(pid) || pid < 0 || pid > 0xffffffff) return null;
  let secret = null;
  if (v.secret !== undefined) {
    secret = typeof v.secret === 'string' ? v.secret.trim() : '';
    if (!secret) return null;
  }
  return { id, target, secret };
}

/**
 * The proof of `secret` for `nonce`: HMAC-SHA256 with the secret's text as the
 * key, of `candela-status:` and the nonce, as hex.
 */
export function proofOf(secret, nonce) {
  return createHmac('sha256', secret).update(PROOF_CONTEXT + nonce).digest('hex');
}

/**
 * Whether a `GET /api/status?nonce=` answer comes from the instance the file
 * names: its id, and the proof of its secret (when the file has one).
 */
export function answeredBy(instance, status, nonce) {
  if (!status || status.instance !== instance.id) return false;
  if (!instance.secret) return true;
  return typeof status.proof === 'string' && status.proof === proofOf(instance.secret, nonce);
}

/** An answer other than 2xx: Candela's own words in `message`. */
export class ApiError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

/**
 * One request to Candela: no `Origin`, a JSON body, the JSON answer; signed in
 * with `token` when given.
 * @param {{ host: string, port: number }} target
 * @param {string} method
 * @param {string} urlPath
 * @param {unknown} [body]
 * @param {number} [timeoutMs]
 * @param {string | null} [token]
 */
export function request(target, method, urlPath, body, timeoutMs = TIMEOUT_MS, token = null) {
  return new Promise((resolve, reject) => {
    const data = body === undefined ? null : Buffer.from(JSON.stringify(body));
    /** @type {Record<string, string | number>} */
    const headers = { Accept: 'application/json' };
    if (token) headers.Authorization = `Bearer ${token}`;
    if (data) Object.assign(headers, { 'Content-Type': 'application/json', 'Content-Length': data.length });
    const req = http.request(
      { host: target.host, port: target.port, method, path: urlPath, headers, agent: false },
      (res) => {
        const chunks = [];
        let size = 0;
        res.on('data', (c) => {
          size += c.length;
          if (size > MAX_ANSWER) req.destroy(new Error('Candela’s answer is too long'));
          else chunks.push(c);
        });
        res.on('end', () => {
          clearTimeout(timer);
          let json = null;
          try {
            json = JSON.parse(Buffer.concat(chunks).toString('utf8'));
          } catch {
            // Not JSON: said below by the status alone.
          }
          const status = res.statusCode ?? 0;
          if (status >= 200 && status < 300) resolve(json);
          else reject(new ApiError(status, typeof json?.error === 'string' ? json.error : `Candela answered ${status}`));
        });
        res.on('error', (e) => {
          clearTimeout(timer);
          reject(e);
        });
      },
    );
    const timer = setTimeout(() => req.destroy(new Error('Candela did not answer in time')), timeoutMs);
    req.on('error', (e) => {
      clearTimeout(timer);
      reject(e);
    });
    req.end(data ?? undefined);
  });
}

/**
 * Candela's service, found when needed and found again after a request fails.
 */
export class Candela {
  /**
   * @param {object} [o]
   * @param {string} [o.file]  The instance file.
   * @param {string} [o.tokenFile]  The local token's file (next to the instance file).
   * @param {() => string} [o.address]  The address set in the plugin (empty: none).
   * @param {number} [o.timeoutMs]
   */
  constructor({ file = instancePath(), tokenFile = tokenPathFor(file), address = () => '', timeoutMs = TIMEOUT_MS } = {}) {
    this.file = file;
    this.tokenFile = tokenFile;
    /** The local token, for the Candela the instance file found. @type {string | null} */
    this.token = null;
    this.address = address;
    this.timeoutMs = timeoutMs;
    /** @type {{ host: string, port: number, how: 'file' | 'address', instance?: { id: string, secret: string | null } } | null} */
    this.target = null;
    /** @type {Promise<any> | null} */
    this.finding = null;
    /** The proof asked for now, which requests starting together share. @type {Promise<boolean> | null} */
    this.proving = null;
    /** Why the last search found nothing, for the property inspector. */
    this.problem = '';
  }

  /** Forgets where Candela is (after a failure, or a new address setting). */
  forget() {
    this.target = null;
  }

  /** Where Candela is now; null when it can't be found. */
  async find() {
    if (this.target) return this.target;
    // One search at a time, however many keys ask.
    this.finding ??= this.search().finally(() => {
      this.finding = null;
    });
    return this.finding;
  }

  async search() {
    const text = await readFile(this.file, 'utf8').catch(() => null);
    const instance = text === null ? null : parseInstance(text);
    if (instance && (await proves(instance.target, instance, this.timeoutMs))) {
      this.token = await readToken(this.tokenFile);
      return this.found({ ...instance.target, how: 'file', instance });
    }
    const own = String(this.address() || '').trim();
    if (own) {
      const target = parseAddress(own);
      if (!target || !isLoopback(target.host)) {
        this.problem = `“${own}” isn’t an address on this PC, such as 127.0.0.1:7733`;
        return null;
      }
      const status = await request(target, 'GET', '/api/status', undefined, this.timeoutMs).catch(() => null);
      if (typeof status?.instance === 'string') {
        this.token = null;
        return this.found({ ...target, how: 'address' });
      }
      this.problem = `Candela doesn’t answer at ${own}`;
      return null;
    }
    this.problem = instance ? 'Candela isn’t running' : 'Candela isn’t running, or has never run for this Windows account';
    return null;
  }

  found(target) {
    this.target = target;
    this.problem = '';
    return target;
  }

  /**
   * A request to Candela. A network failure forgets the address, so the next
   * request looks for Candela again (it may have restarted on another port). A
   * refusal for want of the token reads the token again once (a new one was
   * made in Candela's Settings) and tries again.
   * @param {string} method
   * @param {string} urlPath
   * @param {unknown} [body]
   */
  async call(method, urlPath, body) {
    const target = await this.find();
    if (!target) throw new Error(this.problem || 'Candela isn’t running');
    const send = async () => {
      const token = target.how === 'file' ? this.token : null;
      if (token && !(await this.proved(target))) {
        if (this.target === target) this.forget();
        throw new Error('Candela isn’t running');
      }
      return request(target, method, urlPath, body, this.timeoutMs, token);
    };
    try {
      return await send();
    } catch (e) {
      if (e instanceof ApiError && e.status === 401 && target.how === 'file') {
        const token = await readToken(this.tokenFile);
        if (token && token !== this.token) {
          this.token = token;
          return send();
        }
      }
      if (!(e instanceof ApiError)) this.forget();
      throw e;
    }
  }

  /**
   * Whether the Candela at `target` (found through the instance file) proves
   * again, for a fresh nonce, that it knows the file's secret: asked before every
   * request with the token; requests that start while one is asked share it.
   */
  proved(target) {
    if (!target.instance) return Promise.resolve(false);
    this.proving ??= proves(target, target.instance, this.timeoutMs).finally(() => {
      this.proving = null;
    });
    return this.proving;
  }
}

/**
 * Whether the Candela at `target` is the one `instance` names: asked with a
 * fresh nonce, it answers with the instance's id and the proof of its secret.
 * @param {{ host: string, port: number }} target
 * @param {{ id: string, secret: string | null }} instance
 * @param {number} timeoutMs
 */
export async function proves(target, instance, timeoutMs) {
  const nonce = randomBytes(16).toString('hex');
  const status = await request(target, 'GET', `/api/status?nonce=${nonce}`, undefined, timeoutMs).catch(() => null);
  return answeredBy(instance, status, nonce);
}
