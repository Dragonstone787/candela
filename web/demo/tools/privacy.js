// @ts-check
// What must never be in the demo's recorded data: anything of the PC it was
// recorded on. Two checks over every text in it: patterns that give a person or a PC
// away wherever they come from (paths with a user name, addresses, serial-like
// strings, times), and the names of the very machine this runs on. The recorder
// stops when one hits, and a test looks at what is in the repository.

import { readdirSync, readFileSync } from 'node:fs';
import { homedir, hostname, networkInterfaces, userInfo } from 'node:os';

const TOKEN = 'a token or serial number';

/** @type {[string, RegExp][]} */
const PATTERNS = [
  ['a home folder', /(?:\/home\/|\/Users\/|\/root\/|[A-Za-z]:\\Users\\)[^\s"'<>]*/],
  ['a temporary or run-time folder', /(?:^|[\s"'(=])(?:\/tmp\/|\/var\/(?:tmp|folders)\/|\/run\/user\/)[^\s"']*/],
  ['an IPv4 address', /(?<![\w.])(?!127\.|0\.0\.0\.0|255\.255\.)(?:25[0-5]|2[0-4]\d|1?\d?\d)(?:\.(?:25[0-5]|2[0-4]\d|1?\d?\d)){3}(?![\w.])/],
  ['an IPv6 address', /(?<![\w:])(?:fe80|f[cd][0-9a-f]{2}|2[0-9a-f]{3}):[0-9a-f:]{4,}/i],
  ['a MAC address', /(?<![\w:-])[0-9a-f]{2}(?:[:-][0-9a-f]{2}){5}(?![\w:-])/i],
  ['a GUID', /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/i],
  [TOKEN, /(?<![0-9a-z#])(?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])[0-9a-f]{20,}(?![0-9a-z])/i],
  ['an e-mail address', /[\w.+-]+@[\w-]+\.[a-z]{2,}/i],
  ['a process of a Linux PC', /^(?:kworker\/|ksoftirqd|migration\/|systemd|dbus-|\(sd-pam\))/],
  ['a process number', /(?:^|\W)(?:socket|pid)[-:]\d+-\d{3,}/],
  ['a time (it changes with every recording)', /(?<!\d)(?:1[6-9]\d{11}|20[2-3]\d-[01]\d-[0-3]\dT\d\d:\d\d)/],
];

/** The first line of a small system file, or ''. @param {string} path */
const read = (path) => { try { return readFileSync(path, 'utf8').trim(); } catch { return ''; } };
/** @param {string} dir */
const list = (dir) => { try { return readdirSync(dir); } catch { return []; } };

/** Names too common to look for: they would be found in any text. */
const COMMON = /^(|unknown|none|default string|to be filled.*|system .*|not specified|n\/a|localhost|root|user|ubuntu|debian|linux|qemu.*|standard pc.*|virtio.*|\d{1,4}|.{1,3})$/i;

/**
 * Answers' fields that hold a file's or package's published checksum or version: the
 * same everywhere, whoever asks. Nothing else looks like them there.
 */
const CHECKSUMS = /(?:\.source\.(?:sha256|version|url)|^\/api\/lcd\/firmware\/downloads\S*sha256)$/;
/** The bundled themes' copyright lines name their authors as their licences ask. */
const NOTICES = /^\/api\/themes\S*\.copyright$/;

/** Marks a value that only counts as a whole text: the machine's and the user's name, which may be plain words. */
const ALONE = 'this machine’s or the user’s name';
/** Marks the programs running here. Many are plain words too, so only a list with several of them counts. */
const RUNS = 'programs running on this machine';

/**
 * What this machine is known by: its name, the user's, its addresses, and the
 * makes and serial numbers of its hardware.
 * @returns {[string, string][]}
 */
export function thisMachine() {
  const user = userInfo().username;
  /** @type {[string, string][]} */
  const out = [['the home folder', homedir()]];
  // A name that is a plain word ("code") only counts where a machine's name would be:
  // alone (see `privateIn`), after // or @, or before a domain.
  const host = hostname();
  out.push(...(/^[a-z]+$/i.test(host) ? [`//${host}`, `@${host}`, `${host}.local`, `${host}.lan`] : [host]).map((v) => /** @type {[string, string]} */ (['this machine’s name', v])));
  out.push([ALONE, host], [ALONE, user]);
  // The user's name too: in a path or an address.
  for (const part of [`/${user}/`, `\\${user}\\`, `${user}@`]) out.push(['the user’s name', part]);
  const line = read('/etc/passwd').split('\n').find((l) => l.startsWith(`${user}:`));
  const full = line?.split(':')[4]?.split(',')[0] ?? '';
  if (full.includes(' ')) out.push(['the user’s full name', full]);
  for (const nets of Object.values(networkInterfaces())) {
    for (const n of nets ?? []) if (!n.internal) out.push(['this machine’s address', n.address], ['this machine’s MAC address', n.mac]);
  }
  const cpu = read('/proc/cpuinfo').match(/^model name\s*:\s*(.+)$/m)?.[1] ?? '';
  out.push(['this machine’s processor', cpu.replace(/\s+\d+-Core Processor.*$/, '')]);
  for (const id of ['board_name', 'board_serial', 'product_name', 'product_serial', 'product_uuid', 'chassis_serial']) out.push(['this machine’s motherboard', read(`/sys/class/dmi/id/${id}`)]);
  for (const d of list('/sys/block')) for (const id of ['model', 'serial', 'wwid']) out.push(['a drive of this machine', read(`/sys/block/${d}/device/${id}`)]);
  for (const g of list('/proc/driver/nvidia/gpus')) {
    const info = read(`/proc/driver/nvidia/gpus/${g}/information`);
    out.push(['this machine’s graphics card', info.match(/^GPU UUID:\s*(\S+)/m)?.[1] ?? '']);
    // Its name says nothing by itself (the service's list of devices has it too), but it is not the demo's.
    out.push(['this machine’s graphics card', (info.match(/^Model:\s*(.+)$/m)?.[1] ?? '').trim()]);
  }
  for (const h of list('/sys/class/hidraw')) out.push(['a USB device of this machine', read(`/sys/class/hidraw/${h}/device/uevent`).match(/^HID_UNIQ=(.+)$/m)?.[1] ?? '']);
  out.push(['this machine’s id', read('/etc/machine-id')]);
  for (const name of new Set(list('/proc').filter((d) => /^\d+$/.test(d)).map((d) => read(`/proc/${d}/comm`)))) out.push([RUNS, name]);
  return out.filter(([, v]) => v && !COMMON.test(v.trim()) && !/^(00:){5}00$/.test(v));
}

/**
 * Everything private in `data`, as `where: what (the text)`.
 * @param {unknown} data
 * @param {[string, string][]} [machine]  {@link thisMachine}
 * @param {string} [at]
 * @returns {string[]}
 */
export function privateIn(data, machine = [], at = '') {
  if (Array.isArray(data)) {
    const here = data.filter((v) => typeof v === 'string' && machine.some(([what, name]) => what === RUNS && name === v));
    return [...(here.length > 2 ? [`${at}: ${RUNS} (${here.slice(0, 3).join(', ')}, …)`] : []), ...data.flatMap((v, i) => privateIn(v, machine, `${at}[${i}]`))];
  }
  if (data && typeof data === 'object') {
    return Object.entries(data).flatMap(([k, v]) => [...privateIn(k, machine, `${at}.${k} (the name)`), ...privateIn(v, machine, `${at}.${k}`)]);
  }
  const text = Number.isInteger(data) ? String(data) : data;
  if (typeof text !== 'string') return [];
  const out = [];
  for (const [what, pattern] of NOTICES.test(at) ? [] : PATTERNS) {
    if (what === TOKEN && CHECKSUMS.test(at)) continue;
    const m = text.match(pattern);
    if (m) out.push(`${at}: ${what} (${m[0].slice(0, 80)})`);
  }
  const low = text.toLowerCase();
  for (const [what, value] of machine) {
    if (what === RUNS) continue;
    const v = value.toLowerCase();
    // A field's own name (`code`) is the API's.
    if (what === ALONE ? low === v && !at.endsWith('(the name)') : low.includes(v)) out.push(`${at}: ${what} (${text.slice(0, 80)})`);
  }
  return out;
}
