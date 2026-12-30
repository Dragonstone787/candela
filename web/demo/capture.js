// @ts-check
// Device capture in the demo (docs/develop/api/device-capture.md): it records what a pretend maker's app
// (maker.js) sends to a pretend fan hub and lists which bytes each step changed, in the words
// Candela uses (crates/candela-capture/src/diff.rs). The hub and its messages are made up.

import { clamp, num } from '../js/lib/util.js';
import { SOURCE } from './public.js';

/** @typedef {import('./service.js').DemoService} DemoService */
/** A message to the hub. @typedef {{ t: number, channel: string, data: number[] }} Packet */
/** @typedef {{ label: string, start: number, end: number | null }} Step */
/** @typedef {{ id: string, from: number, note: string, steps: Step[], packets: Packet[], end: number | null }} Session */

const HUB = { id: 'ffff:0001@001-3', vid: 'ffff', pid: '0001', name: 'Demo fan hub', vendor: 'Demo' };
const COLOUR = 'feature report 04', SPEED = 'feature report 03', ALIVE = 'endpoint 2 OUT';
/** Other devices' transfers a second, left out. */
const OTHERS = 37;

const hex = (/** @type {number} */ b) => b.toString(16).toUpperCase().padStart(2, '0');
const spaced = (/** @type {number[]} */ d) => d.map(hex).join(' ');
const joined = (/** @type {number[]} */ d) => d.map(hex).join('').toLowerCase();
const same = (/** @type {number[]} */ a, /** @type {number[]} */ b) => a.every((x, i) => x === b[i]);
const rgb = (/** @type {string} */ c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));

export class Capture {
  /** @param {() => number} now  Seconds since 1970. */
  constructor(now) {
    this.now = now;
    /** The maker's app: what it shows, and since when it is open. @type {{ open: number | null, colour: string, speed: number }} */
    this.app = { open: null, colour: '#0000ff', speed: 30 };
    /** @type {Session | null} */
    this.running = null;
    /** The saved ones, the newest first. @type {Session[]} */
    this.saved = [];
    this.last = null;
    this.counter = 0;
    this.alive = 0;
  }

  /* ─── The maker's app ─── */

  /** Opened, it tells the hub everything it has set; then it says once a second that it is there. @param {boolean} on */
  open(on) {
    this.tick();
    this.app.open = on ? this.now() : null;
    if (!on) return;
    this.alive = this.now();
    this.send(SPEED, [3, 1, this.app.speed]);
    this.send(COLOUR, [4, 0, ...rgb(this.app.colour)]);
  }

  /** @param {string} colour  "#rrggbb" */
  colour(colour) { this.app.colour = colour; this.send(COLOUR, [4, 0, ...rgb(colour)]); }
  /** @param {number} percent */
  speed(percent) { this.app.speed = clamp(Math.round(percent), 20, 100); this.send(SPEED, [3, 1, this.app.speed]); }

  /** @param {string} channel @param {number[]} data  From the report's id; the rest is zeros. */
  send(channel, data) {
    this.tick();
    this.running?.packets.push({ t: this.now(), channel, data: [...data, ...Array(8 - data.length).fill(0)] });
  }

  /** The once-a-second messages up to now. */
  tick() {
    if (this.app.open === null) return;
    for (; this.alive <= this.now(); this.alive++) {
      this.counter = (this.counter + 1) % 256;
      this.running?.packets.push({ t: this.alive, channel: ALIVE, data: [5, this.counter, 0, 0, 0, 0, 0, 0] });
    }
  }

  /* ─── What the page asks ─── */

  /** `GET /api/capture/status` */
  status() {
    this.tick();
    const r = this.running;
    return {
      installed: true, last: this.last, folder: '%APPDATA%\\candela\\captures',
      backend: { platform: 'windows', method: 'etw', ready: true, installed: true, restart_needed: false, rights: true, interfaces: [], problem: null, links: [] },
      running: r && { id: r.id, devices: [HUB.name], running: true, live: this.counts(r), handed_back: [], take_back: true },
    };
  }

  /** @param {Session} s */
  counts(s) {
    const t = (s.end ?? this.now()) - s.from, step = s.steps.at(-1), open = step && step.end === null ? step : null;
    return {
      id: s.id, elapsed_us: Math.round(t * 1e6), packets: s.packets.length, bytes: s.packets.length * 8, full: false,
      dropped: { other_devices: Math.floor(t * OTHERS), input_reports: 0, unknown_input: 0, media: 0, over_limit: 0 },
      step_packets: open ? s.packets.filter((p) => p.t >= open.start).length : 0, steps: s.steps.length, step: open?.label ?? null,
    };
  }

  devices() {
    return { problem: null, devices: [{ ...HUB, product: 'Fan hub', manufacturer: HUB.vendor, known: false, driver: null, location: '3', bus: '001', address: 5, speed: 'full', interfaces: [], usage_pages: ['ff00'], private_input: false, candela: [], candela_uses: false, handed_back: false }] };
  }

  /** @param {DemoService} s @param {any} body */
  start(s, body) {
    if (this.running) throw s.refuse(409, 'a capture runs already');
    if (!body.devices?.includes(HUB.id)) throw s.refuse(400, 'choose a device first');
    const t = this.now(), when = new Date(t * 1000).toISOString();
    this.tick();
    this.running = { id: `${when.slice(0, 10).replaceAll('-', '')}-${when.slice(11, 19).replaceAll(':', '')}-${(Math.floor(t * 1000) % 65536).toString(16).padStart(4, '0')}`, from: t, note: String(body.note ?? '').slice(0, 200), steps: [], packets: [], end: null };
    return { running: this.status().running, following: [], notes: [] };
  }

  /** @param {DemoService} s @param {any} body */
  step(s, body) {
    const r = this.running, label = String(body.label ?? '').trim().slice(0, 200), t = this.now();
    if (!r) throw s.refuse(409, 'no capture runs');
    if (!body.end && !label) throw s.refuse(400, 'a step needs a name');
    this.tick();
    const before = r.steps.at(-1);
    if (before) before.end ??= t;
    if (!body.end) r.steps.push({ label, start: t, end: null });
    return { step: body.end ? null : r.steps.length - 1, running: this.status().running };
  }

  /** @param {DemoService} s */
  stop(s) {
    const r = this.running;
    if (!r) throw s.refuse(409, 'no capture runs');
    this.tick();
    r.end = this.now();
    const step = r.steps.at(-1);
    if (step) step.end ??= r.end;
    this.running = null;
    this.saved.unshift(r);
    this.last = { id: r.id, error: null, by_itself: false, taken_back: null, notes: null, taking_back: false };
    return { session: this.summary(r), taken_back: [], notes: [] };
  }

  /** @param {Session} s */
  summary(s) {
    const { packets, bytes, dropped, elapsed_us } = this.counts(s), { name, vendor, vid, pid } = HUB;
    return { id: s.id, created: new Date(s.from * 1000).toISOString(), devices: [{ name, vendor, vid, pid }], note: s.note, steps: s.steps.length, packets, size: 1900 + bytes * 21, duration_us: elapsed_us, source: 'etw', platform: 'windows', dropped, dropped_total: dropped.other_devices, data_problem: null };
  }

  sessions() { return { sessions: this.saved.map((s) => this.summary(s)), notes: [] }; }

  /** @param {DemoService} s @param {string} id */
  named(s, id) {
    const it = this.saved.find((x) => x.id === id);
    if (!it) throw s.refuse(404, 'there is no such capture');
    return it;
  }

  /** `GET /api/capture/sessions/{id}` @param {DemoService} s @param {string} id @param {URLSearchParams} q */
  session(s, id, q) {
    const it = this.named(s, id), summary = this.summary(it), changes = changesOf(it), text = changes.map((c) => [`${num(c.step) + 1}. ${c.label}`, ...(c.changes.length ? c.changes.map((x) => `   ${x.text}`) : ['   nothing changed']), ...c.volatile.map((v) => `   (${v})`)].join('\n')).join('\n');
    const title = `Device capture: ${HUB.name} (${HUB.vid}:${HUB.pid})`, from = Number(q.get('from')) || 0;
    const body = [`**Device**: ${HUB.name} (${HUB.vendor}, ${HUB.vid}:${HUB.pid})`, `**Captured with**: Candela ${s.recorded['/api/status'].is.version} on windows (Windows' USB tracing), ${summary.created}, ${Math.floor(summary.duration_us / 1e6)} s`, `**Maker's app and version**: ${it.note}`, '', '### Steps and what changed', '```', text, '```'].join('\n');
    return {
      session: summary, changes, changes_text: text, capture: { devices: summary.devices, steps: it.steps.map((x) => ({ label: x.label, start_us: Math.round((x.start - it.from) * 1e6), end_us: Math.round(((x.end ?? it.from) - it.from) * 1e6) })), dropped: summary.dropped, notes: [], etw: null },
      packets_total: it.packets.length, packets_from: from,
      packets: it.packets.slice(from, from + Math.min(5000, Number(q.get('limit')) || 0)).map((p) => {
        const step = it.steps.findLastIndex((x) => p.t >= x.start && p.t <= num(x.end, Infinity)), report = p.channel === ALIVE ? {} : { report: 'feature', report_id: p.data[0] };
        return { t_us: Math.round((p.t - it.from) * 1e6), dev: 0, type: p.channel === ALIVE ? 'interrupt' : 'control', ep: p.channel === ALIVE ? 2 : 0, dir: 'out', data: joined(p.data), step: step < 0 ? null : step, ...report };
      }),
      send: { url: `${SOURCE}/issues/new?labels=device-capture&title=${encodeURIComponent(title)}&body=${encodeURIComponent(body)}`, title, body, files: [`${id}.candela-capture.json`, `${id}.pcapng`] },
    };
  }

  /** @param {DemoService} s @param {string} id */
  remove(s, id) { const it = this.named(s, id); this.saved = this.saved.filter((x) => x !== it); return { ok: true }; }
}

/** What each step changed: from what was last sent before it to what was last sent in it. @param {Session} s */
function changesOf(s) {
  return s.steps.map((step, i) => {
    const within = s.packets.filter((p) => p.t >= step.start && p.t < num(step.end, Infinity)), numbers = (step.label.match(/\d+/g) ?? []).map(Number);
    let unchanged = 0;
    const changes = [COLOUR, SPEED].flatMap((channel) => {
      const sent = within.filter((p) => p.channel === channel), before = s.packets.findLast((p) => p.channel === channel && p.t < step.start);
      sent.forEach((p, k) => { const was = sent[k - 1] ?? before; if (was && same(was.data, p.data)) unchanged++; });
      const last = sent.at(-1);
      if (!last || (before && same(before.data, last.data))) return [];
      if (!before) return [{ t: sent[0].t, dev: 0, channel, len: 8, prefix: joined(last.data.slice(0, 2)), new: true, count: sent.length, before: null, after: joined(last.data), bytes: [], text: `${channel}: first sent, ${spaced(last.data)}` }];
      const bytes = last.data.flatMap((after, at) => {
        const was = before.data[at], values = new Set([was, ...sent.map((p) => p.data[at])]).size;
        if (after === was) return [];
        const pct = (/** @type {number} */ v) => Math.floor((v * 100 + 127) / 255), big = Math.max(was, after) > 100;
        const hint = big ? `${was} → ${after}; ${pct(was)} % → ${pct(after)} % of 255` : `${was} → ${after}`, match = numbers.find((n) => n === after || (big && step.label.includes('%') && n === pct(after)));
        return [{ from: at, to: at, before: hex(was), after: hex(after), values, hint, label_match: match ?? null }];
      });
      const text = `${channel}, ${bytes.map((b) => `byte ${b.from}: ${b.before} → ${b.after} (${b.hint}${b.label_match === null ? '' : ', as in the label'}${b.values > 2 ? `, ${b.values} values` : ''})`).join('; ')}`;
      return [{ t: sent[0].t, dev: 0, channel, len: 8, prefix: joined(last.data.slice(0, 2)), new: false, count: sent.length, before: joined(before.data), after: joined(last.data), bytes, text }];
    }).sort((a, b) => a.t - b.t);
    const alive = within.some((p) => p.channel === ALIVE);
    return { step: i, label: step.label, commands: within.length, unchanged, changes, volatile: alive ? [`${ALIVE}: byte 1 (counting up) changes in nearly every command`] : [] };
  });
}
