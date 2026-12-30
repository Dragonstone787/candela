// @ts-check
// What shouldn't be read off a shared, streamed or remotely viewed screen (no
// DOM): which parts of a text are private, and the stand-in drawn blurred in
// their place (kit/secret.js, kit/input.js). Private are addresses on the
// network, the user name in a path, a device's serial number, and what the caller
// names (a token). This PC's own addresses (127.*, ::1, 0.0.0.0), ports, device
// names and USB ids aren't.

/** @typedef {'' | 'address' | 'user' | 'serial' | 'secret'} Kind  '' is a part anyone may read. */
/** @typedef {{ text: string, kind: Kind }} Part */

const LETTERS = 'abcdefghijkmnopqrstuvwxyz023456789';

/** The stand-in of each value seen, so a value keeps its own while the website runs. @type {Map<string, string>} */
const standIns = new Map();

/**
 * Random letters and digits as long as `value`, its separators kept: nothing of
 * the value can be worked out from it but its length and shape.
 * @param {string} value
 */
export function standIn(value) {
  let s = standIns.get(value);
  if (s === undefined) {
    const chars = [...value];
    const random = new Uint8Array(chars.length);
    // At most 65,536 bytes at a time.
    for (let i = 0; i < random.length; i += 65536) crypto.getRandomValues(random.subarray(i, i + 65536));
    s = chars.map((c, i) => (/[\s.:\-_@/\\]/.test(c) ? c : LETTERS[random[i] % LETTERS.length])).join('');
    standIns.set(value, s);
  }
  return s;
}

const V4 = /(?<![\w.])(?:\d{1,3}\.){3}\d{1,3}(?![\w]|\.\d)/g;
/** Hexadecimal groups between colons: an IPv6 or a MAC address, or neither. */
const COLONS = /(?<![\w:.])[\da-f]{0,4}(?::[\da-f]{0,4}){2,8}(?![\w:]|\.\d)/gi;
/** `C:\Users\NAME\…`, `/Users/NAME/…` and `/home/NAME/…`; a name with spaces only when more of the path follows. */
const FOLDER = /((?:[a-z]:[\\/]+Users|(?<=(?<![#\w])|\/\w)\/(?:Users|home))[\\/]+)([^\\/:*?"<>|\r\n]+(?=[\\/])|[^\\/:*?"<>|\s,;)]+)/gi;
/** The end of a device's id (`driver:vid:pid:serial`): its serial number, unless it says where it is plugged in. */
const USB_ID = /(\b[a-z]\w*:[\da-f]{4}:[\da-f]{4}:)(?!usb-|_|com\d|tty)([\w.-]+)/gi;
/** The id of a light on the network (its own number, often its MAC address), or an OpenRGB device's with a serial number. */
const NET_ID = /(\b(?:(?:wled|govee|nanoleaf|hue|elgato|yeelight|lifx|twinkly|wiz):|openrgb:\S+?:serial-))([\w.-]+)/gi;

/** @param {string} ip */
const v4Private = (ip) => {
  const n = ip.split('.').map(Number);
  return n.every((x) => x <= 255) && n[0] !== 127 && n[0] !== 0;
};

/** @param {string} s */
function colonsPrivate(s) {
  if (/^([\da-f]{2}:){5}[\da-f]{2}$/i.test(s)) return true;
  const short = s.split('::').length - 1;
  const groups = s.split(':').filter(Boolean);
  if (short > 1 || (short ? groups.length > 7 : groups.length !== 8 || s.split(':').length !== 8)) return false;
  // `::` is every address, `::1` this PC.
  return groups.length > 0 && !/^[0:]*:0*1$/.test(s);
}

/**
 * A text in parts, the private ones with what they are.
 * @param {string} text
 * @param {readonly unknown[]} [secrets]  More that is private in it: a token, a server's name, a serial number.
 * @returns {Part[]}
 */
export function splitPrivate(text, secrets = []) {
  /** @type {{ at: number, end: number, kind: Kind }[]} */
  const found = [];
  const low = text.toLowerCase();
  for (const s of secrets) {
    const what = typeof s === 'string' ? s.toLowerCase() : '';
    for (let at = what ? low.indexOf(what) : -1; at >= 0; at = low.indexOf(what, at + what.length)) found.push({ at, end: at + what.length, kind: 'secret' });
  }
  for (const m of text.matchAll(V4)) {
    // "version 1.2.3.4" is no address.
    if (v4Private(m[0]) && !/\bv(ersion)? ?$/i.test(text.slice(0, m.index))) found.push({ at: m.index, end: m.index + m[0].length, kind: 'address' });
  }
  for (const m of text.matchAll(COLONS)) if (colonsPrivate(m[0])) found.push({ at: m.index, end: m.index + m[0].length, kind: 'address' });
  /** @type {[RegExp, Kind][]} */
  const second = [[FOLDER, 'user'], [USB_ID, 'serial'], [NET_ID, 'serial']];
  for (const [pattern, kind] of second) {
    for (const m of text.matchAll(pattern)) {
      const at = m.index + m[1].length;
      if (kind !== 'user' || !/^(public|default|all users)$/i.test(m[2])) found.push({ at, end: at + m[2].length, kind });
    }
  }
  found.sort((a, b) => a.at - b.at || b.end - a.end);
  /** @type {Part[]} */
  const parts = [];
  let done = 0;
  for (const f of found) {
    if (f.end <= done) continue;
    const at = Math.max(f.at, done);
    if (at > done) parts.push({ text: text.slice(done, at), kind: '' });
    parts.push({ text: text.slice(at, f.end), kind: f.kind });
    done = f.end;
  }
  if (done < text.length) parts.push({ text: text.slice(done), kind: '' });
  return parts;
}

/** Whether a text has a private part. @param {string} text @param {readonly unknown[]} [secrets] */
export const hasPrivate = (text, secrets) => splitPrivate(text, secrets).some((p) => p.kind);

/** What stands for a private part where nothing can be blurred: a tooltip, a name for screen readers. */
export const DOTS = '•••';

/** A text with dots for its private parts. @param {string} text @param {readonly unknown[]} [secrets] */
export const maskPrivate = (text, secrets) => splitPrivate(text, secrets).map((p) => (p.kind ? DOTS : p.text)).join('');
