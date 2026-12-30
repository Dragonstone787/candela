// @ts-check
// What the service reports about itself, as text for people (no DOM): a
// configuration recovered at start, the pairing link for other computers, the
// sound it listens to, and the lighting while the PC is idle.

import { messages } from './i18n.js';
import { isObj } from './util.js';
import { sentenceCase } from './format.js';

const t = messages('shell.service', {
  title: 'Candela couldn’t read all of its settings',
  backup: 'It started from the last copy that loaded correctly.',
  defaults: 'It started with default settings.',
  kept: 'The file is kept as {file}.',
  // The lighting while the PC is idle.
  'now.full': 'Now: full brightness.',
  'now.off': 'Now: off.',
  'now.offWhy': 'Now: off, because {why}.',
  'now.dim': 'Now: dimmed to {n} %.',
  'now.dimWhy': 'Now: dimmed to {n} %, because {why}.',
  'why.screen': 'the screen is off',
  'why.locked': 'the PC is locked',
  'why.both': 'the screen is off and the PC is locked',
});

/** The words of soundStatus, which the Audio page shows, in one place for translations. */
const sound = messages('audio.lib.listening', {
  off: 'Off.',
  demoOn: 'Demo: listening to a made-up song.',
  demoIdle: 'Demo: a made-up song plays while something uses the sound.',
  unsupported: 'Not supported on this system.',
  on: 'Listening to {device}.',
  onDefault: 'Listening to the default output.',
  silent: 'Listening to {device}: nothing plays.',
  silentDefault: 'Listening to the default output: nothing plays.',
  lost: 'Lost the sound device; trying again.',
  lostWhy: 'Lost the sound device; trying again. {why}',
  idle: 'Not listening: nothing uses the sound now.',
  untitled: 'Something plays, without a title.',
  playing: 'Playing',
  paused: 'Paused',
  nothing: 'No app is playing anything.',
  cantRead: 'Can’t read it.',
  cantReadWhy: 'Can’t read it: {why}',
  demoSongs: 'Demo: made-up songs show while something uses them.',
  notWatching: 'Not watching: nothing shows the song now.',
});

/**
 * The banner for a configuration Candela couldn't read in full when it started
 * (`status.config.recovered`), or null. `key` names this recovery, so a dismissed
 * banner stays away until a start brings other problems.
 * @param {unknown} recovered
 * @returns {{ title: string, problems: string[], lines: string[], key: string } | null}
 */
export function recoveryNotice(recovered) {
  if (!isObj(recovered)) return null;
  const problems = (Array.isArray(recovered.problems) ? recovered.problems : [])
    .filter((p) => typeof p === 'string' && p.trim())
    .map((p) => capitalised(p.trim()));
  const movedTo = typeof recovered.moved_to === 'string' && recovered.moved_to ? recovered.moved_to : null;
  const lines = [];
  if (recovered.from === 'backup') lines.push(t('backup'));
  else if (recovered.from === 'defaults') lines.push(t('defaults'));
  if (movedTo) lines.push(t('kept', { file: movedTo }));
  return {
    title: t('title'),
    problems,
    lines,
    key: JSON.stringify([movedTo, problems]),
  };
}

/**
 * A sentence from the service with a capital first letter, unless it starts with a
 * path or a name whose case matters (`tmp/config.json couldn't be read`).
 * @param {string} s
 */
function capitalised(s) {
  const first = s.split(/\s/, 1)[0];
  return /^[a-z]+,?$/.test(first) ? sentenceCase(s) : s;
}

/**
 * `host:port` or `[v6]:port` as [host, port].
 * @param {unknown} s
 * @returns {[string, string]}
 */
function hostAndPort(s) {
  const t = String(s ?? '').trim();
  const v6 = /^\[([^\]]*)\](?::(\d+))?$/.exec(t);
  if (v6) return [v6[1], v6[2] || ''];
  const i = t.lastIndexOf(':');
  return i < 0 || t.indexOf(':') !== i ? [t, ''] : [t.slice(0, i), t.slice(i + 1)];
}
/** @param {string} host */
const isLoopback = (host) => /^(localhost|127(\.\d{1,3}){3}|::1|::ffff:127(\.\d{1,3}){3})$/i.test(host);
/** @param {string} host */
const isAnyAddress = (host) => host === '' || host === '0.0.0.0' || host === '::';
/** @param {string} host */
const urlHost = (host) => (host.includes(':') ? `[${host}]` : host);

/**
 * The link that pairs another computer: `link` from `GET /api/pairing` after this
 * PC's address. The service can't name that address when it listens on every one
 * (0.0.0.0): then the page's own address is used when it isn't this PC's
 * loopback, else a placeholder the user fills in (`placeholder`).
 * @param {unknown} pairing  The answer of `GET /api/pairing`.
 * @param {string} [pageHost]  `location.host`.
 * @returns {{ url: string, placeholder: boolean }}
 */
export function pairingLink(pairing, pageHost = '') {
  const p = isObj(pairing) ? pairing : {};
  const [host, port] = hostAndPort(p.bind);
  const path = typeof p.link === 'string' ? p.link : '';
  let at = isAnyAddress(host) ? null : urlHost(host);
  if (at === null) {
    const [page] = hostAndPort(pageHost);
    if (page && !isLoopback(page) && !isAnyAddress(page)) at = urlHost(page);
  }
  return { url: `http://${at ?? '<this PC’s address>'}${port ? `:${port}` : ''}${path}`, placeholder: at === null };
}

/**
 * The ways another device reaches this PC, each with the link that pairs it:
 * through Tailscale (first) while Candela answers there, and through the local
 * network while the website's address is open to it. Empty when only this PC
 * reaches Candela.
 * @param {unknown} pairing  The answer of `GET /api/pairing`.
 * @param {string} [pageHost]  `location.host`.
 * @returns {{ via: 'tailscale' | 'lan', url: string, placeholder: boolean }[]}
 */
export function pairingWays(pairing, pageHost = '') {
  const p = isObj(pairing) ? pairing : {};
  const ts = isObj(p.tailscale) ? p.tailscale : {};
  /** @type {{ via: 'tailscale' | 'lan', url: string, placeholder: boolean }[]} */
  const ways = [];
  const at = typeof ts.bind === 'string' && ts.bind ? ts.bind : '';
  if (at) ways.push({ via: 'tailscale', url: pairingLink({ ...p, bind: at }).url, placeholder: false });
  // The website's address may be the Tailscale one itself; and a page opened there
  // doesn't tell the address on the local network.
  const [own] = hostAndPort(at);
  if (p.lan && !(own && hostAndPort(p.bind)[0] === own)) {
    ways.push({ via: 'lan', ...pairingLink(p, own && hostAndPort(pageHost)[0] === own ? '' : pageHost) });
  }
  return ways;
}

/**
 * @typedef {object} SoundLine
 * @property {string} text
 * @property {'' | 'ok' | 'warn'} kind
 * @property {string} [detail]
 * @property {string[]} [notes]  Warnings: a chosen device that isn't connected and what stands in.
 */

/**
 * What the Audio page says about listening and the song playing, from
 * `GET /api/audio`. `demo`: the service runs demo devices, which make up a song
 * where the system has no sound capture.
 * @param {unknown} audio
 * @param {{ demo?: boolean }} [opts]
 * @returns {{ capture: SoundLine, media: SoundLine }}
 */
export function soundStatus(audio, { demo = false } = {}) {
  const a = isObj(audio) ? audio : {};
  const s = isObj(a.settings) ? a.settings : {};
  const sup = isObj(a.supported) ? a.supported : {};
  const c = isObj(a.capture) ? a.capture : {};
  const m = isObj(a.media) ? a.media : {};
  const device = typeof c.device === 'string' && c.device ? c.device : '';
  /** @type {SoundLine} */
  let capture;
  if (s.enabled === false) capture = { text: sound('off'), kind: '' };
  else if (c.backend === 'synthetic' || (demo && !sup.capture && c.state !== 'lost')) {
    capture = { text: sound(c.state === 'ok' ? 'demoOn' : 'demoIdle'), kind: c.state === 'ok' ? 'ok' : '' };
  } else if (c.state === 'unsupported' || (!sup.capture && !['ok', 'silent', 'lost'].includes(c.state))) {
    capture = { text: sound('unsupported'), kind: '' };
  } else if (c.state === 'ok') capture = { text: sound(device ? 'on' : 'onDefault', { device }), kind: 'ok' };
  else if (c.state === 'silent') capture = { text: sound(device ? 'silent' : 'silentDefault', { device }), kind: '' };
  else if (c.state === 'lost' && typeof c.error === 'string' && /waiting for it$/.test(c.error)) {
    // Only an app was chosen, and it isn't running.
    capture = { text: `${sentenceCase(c.error)}.`, kind: '' };
  } else if (c.state === 'lost') capture = { text: c.error ? sound('lostWhy', { why: sentenceCase(String(c.error)) }) : sound('lost'), kind: 'warn' };
  else capture = { text: sound('idle'), kind: '' };
  const notes = Array.isArray(c.notes) ? c.notes.filter((n) => typeof n === 'string' && n).map((n) => `${sentenceCase(n)}.`) : [];
  if (notes.length && (c.state === 'ok' || c.state === 'silent')) capture.notes = notes;

  /** @type {SoundLine} */
  let media;
  const now = isObj(m.now) ? m.now : null;
  if (s.enabled === false || s.now_playing === false) media = { text: sound('off'), kind: '' };
  else if (m.state === 'ok' && now) {
    const song = [now.title, now.artist].filter((x) => typeof x === 'string' && x).join(' — ');
    media = { text: song || sound('untitled'), kind: 'ok', detail: [sound(now.playing ? 'playing' : 'paused'), typeof now.app === 'string' ? now.app : null].filter(Boolean).join(' · ') };
  } else if (m.state === 'ok') media = { text: sound('nothing'), kind: '' };
  else if (m.state === 'error') media = { text: m.error ? sound('cantReadWhy', { why: m.error }) : sound('cantRead'), kind: 'warn' };
  else if (demo && !sup.media) media = { text: sound('demoSongs'), kind: '' };
  else if (m.state === 'unsupported' || !sup.media) media = { text: sound('unsupported'), kind: '' };
  else media = { text: sound('notWatching'), kind: '' };
  return { capture, media };
}

/**
 * The lighting now, from `GET /api/idle`: full, dimmed or off, and why.
 * @param {unknown} idle
 * @returns {string}
 */
export function idleNow(idle) {
  const i = isObj(idle) ? idle : {};
  const dim = typeof i.dim === 'number' && Number.isFinite(i.dim) ? i.dim : 1;
  if (dim >= 0.999) return t('now.full');
  const sess = isObj(i.session) ? i.session : {};
  const why = sess.screen_off && sess.locked ? t('why.both') : sess.screen_off ? t('why.screen') : sess.locked ? t('why.locked') : '';
  const n = Math.round(dim * 100);
  if (n <= 0) return why ? t('now.offWhy', { why }) : t('now.off');
  return why ? t('now.dimWhy', { n, why }) : t('now.dim', { n });
}
