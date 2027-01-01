// @ts-check
// The parts on a controller's plain LED ports (docs/develop/api/device-setup.md, "Parts for a plain LED
// port"), without a DOM: what a picker offers, what an entry of a port is, where its
// LEDs sit, what fits, and the edits. Entries are the service's own (`led_channels`):
// an edit changes only the fields it is about, so whatever else an entry has goes
// back as it came.

/** The universal part's id in an entry. */
export const UNIVERSAL = 'generic.universal';
/** A common strip: 60 LEDs a metre. */
const PITCH_MM = 1000 / 60;
/** A strip's row in the drawing: at most a metre long, this far from the next. */
const ROW_LEDS = 60;
const ROW_GAP = 14;

/**
 * How a part is drawn: its box in millimetres and its LEDs in wire order,
 * `[x, y, x, y, …]`; `copies`: `[led, x, y]`, where an LED shows a second time.
 * @typedef {{ kind: 'fan' | 'strip' | 'block', box: number[], at: number[], copies?: number[][] }} Look
 */
/** @typedef {{ kind?: 'fan' | 'strip', size_mm?: number, length_mm?: number, shape?: string, start_deg?: number, clockwise?: boolean, name?: string }} Universal */
/** @typedef {{ component?: string, count?: number, leds?: number, fan?: string, turn?: number, mirror?: boolean, universal?: Universal }} Entry */
/** @typedef {{ devices: Entry[], keep_within?: boolean }} Channel */
/**
 * A part as `GET /api/parts` lists it.
 * @typedef {{ id: string, family: string, brand: string, name: string, title: string, kind: 'fan' | 'strip' | 'block', size_mm: number, box_mm: number[],
 *   leds: number, leds_confirmed: boolean, at: number[], copies?: number[][], other_counts?: { leds: number, at: number[], copies?: number[][] }[],
 *   plug: string, order: string, order_known: boolean, words: string, note: string, generic: boolean, own: boolean }} Part
 */
/** Parts that differ in size only: one tile. @typedef {{ id: string, brand: string, name: string, kind: Part['kind'], own: boolean, generic: boolean, parts: Part[] }} Family */
/** @typedef {{ brand: string, name: string, kind: string, reason: string, words: string }} Unsupported */
/** @typedef {{ families: Family[], byId: Map<string, Part>, brands: string[], unsupported: Unsupported[], universal: any, maxEntries: number, maxCount: number }} Catalogue */
/** A port as `GET …/ports` lists it. @typedef {{ port: number, name: string, min_leds: number, max_leds: number, fixed: boolean, count?: { can: boolean, max: number, reason: string | null },
 *   rated_ma?: number | null }} Port */

/** What an LED takes at full white, as the service estimates it (LED_MA). */
export const LED_MA = 50;

/** The current `leds` LEDs take in full white, in A. @param {number} leds */
export const whiteAmps = (leds) => (Math.max(0, leds) * LED_MA) / 1000;

const num = (/** @type {unknown} */ v, d = 0) => (Number.isFinite(Number(v)) && v !== null && v !== '' ? Number(v) : d);
const clamp = (/** @type {number} */ v, /** @type {number} */ lo, /** @type {number} */ hi) => Math.min(hi, Math.max(lo, v));
const round = (/** @type {number} */ v) => Math.round(v * 100) / 100;

/* ─── What there is to pick ─── */

/**
 * `GET /api/parts` as the picker needs it: the sizes of one product together, the
 * brands with the most products first, the user's own before them and Candela's
 * generic rings last.
 * @param {any} list @returns {Catalogue}
 */
export function catalogue(list) {
  /** @type {Map<string, Family>} */
  const families = new Map();
  /** @type {Map<string, Part>} */
  const byId = new Map();
  for (const p of /** @type {Part[]} */ (Array.isArray(list?.parts) ? list.parts : [])) {
    byId.set(p.id, p);
    const f = families.get(p.family);
    if (f) f.parts.push(p);
    else families.set(p.family, { id: p.family, brand: p.brand || '', name: p.name, kind: p.kind, own: !!p.own, generic: !!p.generic, parts: [p] });
  }
  const all = [...families.values()];
  for (const f of all) f.parts.sort((a, b) => a.size_mm - b.size_mm);
  const group = (/** @type {Family} */ f) => (f.own ? -1 : f.generic ? 1 : 0);
  const sizes = new Map();
  for (const f of all) sizes.set(f.brand, (sizes.get(f.brand) ?? 0) + 1);
  all.sort((a, b) => group(a) - group(b) || sizes.get(b.brand) - sizes.get(a.brand) || a.brand.localeCompare(b.brand));
  return {
    families: all,
    byId,
    brands: [...new Set(all.filter((f) => !f.own).map((f) => f.brand))],
    unsupported: Array.isArray(list?.unsupported) ? list.unsupported : [],
    universal: list?.universal ?? {},
    maxEntries: num(list?.max_entries, 16),
    maxCount: num(list?.max_count, 12),
  };
}

/** What a search reads: small letters, "be quiet!" as "bequiet" too. @param {string[]} words */
const hay = (words) => { const s = words.join(' ').toLowerCase(); return `${s} ${s.replace(/[^\p{L}\p{N}\s]/gu, '')} ${s.replace(/[^\p{L}\p{N}]/gu, '')}`; };

/**
 * The families of a kind and brand, or (`q`) those every word of a search is in,
 * of any kind; and, for a search only, what a plain port can't light.
 * @param {Catalogue} cat
 * @param {{ q?: string, kind?: string, brand?: string }} want  `brand` "own": the user's own.
 * @returns {{ found: Family[], cant: Unsupported[] }}
 */
export function findParts(cat, { q = '', kind = '', brand = '' }) {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length) {
    const has = (/** @type {string[]} */ texts) => { const s = hay(texts); return words.every((w) => s.includes(w)); };
    return {
      found: cat.families.filter((f) => has([f.brand, f.name, ...f.parts.flatMap((p) => [p.title, p.words, String(p.size_mm)])])),
      cant: cat.unsupported.filter((u) => has([u.brand, u.name, u.words])),
    };
  }
  return {
    found: cat.families.filter((f) => (!kind || f.kind === kind) && (!brand || (brand === 'own' ? f.own : !f.own && f.brand === brand))),
    cant: [],
  };
}

/** The families in their order, by brand (the user's own under "own"). @param {Family[]} list @returns {[string, Family[]][]} */
export function byBrand(list) {
  /** @type {Map<string, Family[]>} */
  const out = new Map();
  for (const f of list) {
    const b = f.own ? 'own' : f.brand;
    out.set(b, [...(out.get(b) ?? []), f]);
  }
  return [...out];
}

/** The least and the most of some numbers: [8, 8] for all alike. @param {number[]} list */
export const span = (list) => [Math.min(...list), Math.max(...list)];

/* ─── The universal part ─── */

/** Points on a circle round the middle of a fan of side `s`, `[x, y, …]`. */
function ring(/** @type {number} */ s, /** @type {number} */ n, /** @type {number} */ radius, start = 0, clockwise = true) {
  return Array.from({ length: n }, (_, i) => {
    const a = ((start + ((clockwise ? 360 : -360) / n) * i) * Math.PI) / 180;
    return [round(s / 2 + radius * s * Math.sin(a)), round(s / 2 - radius * s * Math.cos(a))];
  }).flat();
}

/** Down the right edge and up the left one, from the LED nearest to `start` (as the service lays them). */
function sides(/** @type {number} */ s, /** @type {number} */ n, /** @type {number} */ start, /** @type {boolean} */ clockwise) {
  const right = Math.ceil(n / 2);
  const column = (/** @type {number} */ of, /** @type {number} */ i) => (of > 1 ? 0.12 + (0.76 * i) / (of - 1) : 0.5);
  const at = [
    ...Array.from({ length: right }, (_, i) => [0.95, column(right, i)]),
    ...Array.from({ length: n - right }, (_, i) => [0.05, 1 - column(n - right, i)]),
  ];
  const away = (/** @type {number[]} */ [x, y]) => {
    const d = ((((Math.atan2(x - 0.5, 0.5 - y) * 180) / Math.PI - start) % 360) + 360) % 360;
    return Math.min(d, 360 - d);
  };
  let first = 0;
  at.forEach((p, i) => { if (away(p) + 0.01 < away(at[first])) first = i; });
  const turned = [...at.slice(first), ...at.slice(0, first)];
  return (clockwise ? turned : [turned[0], ...turned.slice(1).reverse()]).flatMap((p) => p.map((v) => round(v * s)));
}

/** The length of a strip of `leds` LEDs when nobody says it. @param {number} leds */
export const usualLength = (leds) => clamp(Math.round(leds * PITCH_MM), 20, 5000);

/** A strip of `leds` LEDs, `length` mm long, in rows of at most a metre. @param {number} leds @param {number} [length] @returns {Look} */
export function stripLook(leds, length = usualLength(leds)) {
  const n = Math.max(1, Math.round(leds));
  const rows = clamp(Math.ceil(length / (ROW_LEDS * PITCH_MM) - 1e-6), 1, n);
  const per = Math.ceil(n / rows);
  const pitch = Math.min(length / n, (ROW_LEDS * PITCH_MM) / per);
  const at = Array.from({ length: n }, (_, i) => [round(((i % per) + 0.5) * pitch), (Math.floor(i / per) + 0.5) * ROW_GAP]).flat();
  return { kind: 'strip', box: [round(Math.min(n, per) * pitch), Math.ceil(n / per) * ROW_GAP], at };
}

/**
 * A universal part of `leds` LEDs as the service lays it. `radii`: the list's
 * `universal` (`centre_radius`, `frame_radius`).
 * @param {Universal} u @param {number} leds @param {any} [radii] @returns {Look}
 */
export function universalLook(u, leds, radii = {}) {
  const n = Math.max(1, Math.round(leds));
  if (u.kind === 'strip') return stripLook(n, u.length_mm ?? usualLength(n));
  const s = u.size_mm ?? 120;
  const start = u.start_deg ?? 0;
  const cw = u.clockwise !== false;
  const centre = num(radii.centre_radius, 0.17);
  const frame = num(radii.frame_radius, 0.45);
  const hub = Math.max(1, Math.round(n / 3));
  /** @type {number[]} */
  let at;
  if (u.shape === 'centre') at = ring(s, n, centre, start, cw);
  else if (u.shape === 'sides') at = sides(s, n, start, cw);
  else if (u.shape === 'both' && n > hub) at = [...ring(s, hub, centre, start, cw), ...ring(s, n - hub, frame, start, cw)];
  else at = ring(s, n, frame, start, cw);
  return { kind: 'fan', box: [s, s], at };
}

/** A universal part to start from. @param {'fan' | 'strip'} [kind] @returns {Entry} */
export const newUniversal = (kind = 'fan') => ({
  component: UNIVERSAL, count: 1, leds: 12,
  universal: kind === 'strip' ? { kind } : { kind, size_mm: 120, shape: 'frame', start_deg: 0, clockwise: true },
});

/** The angle a point is at round the middle of a box, degrees clockwise from 12 o'clock, to `step`. */
export function angleAt(/** @type {number} */ dx, /** @type {number} */ dy, step = 5) {
  const deg = (Math.atan2(dx, -dy) * 180) / Math.PI;
  return ((Math.round(deg / step) * step) % 360 + 360) % 360;
}

/* ─── What is on a port ─── */

/**
 * An entry as it is shown. `what`: a "part" of the list, a "universal" one, a "run"
 * of LEDs nobody described, or one that is "gone" (its file deleted, or a pump head
 * these ports no longer offer): `name` is then what is still known of it.
 * `counts`: the LED counts it may have, more than one where it can be chosen.
 * @typedef {{ what: 'part' | 'universal' | 'run' | 'gone', leds: number, count: number, look: Look, part: Part | null, name: string, counts: number[] }} Shown
 */

/**
 * @param {Entry} e @param {Catalogue} cat
 * @param {any[]} [layouts]  The setup's `limits.layouts`: a part saved before that isn't in the list any more is still named there.
 * @returns {Shown}
 */
export function describe(e, cat, layouts = []) {
  const count = Math.max(1, num(e.count, 1));
  if (e.component == null) {
    const leds = num(e.leds);
    return { what: 'run', leds, count: 1, look: stripLook(leds), part: null, name: '', counts: [leds] };
  }
  if (e.component === UNIVERSAL) {
    const leds = num(e.leds);
    return { what: 'universal', leds, count, look: universalLook(e.universal ?? {}, leds, cat.universal), part: null, name: e.universal?.name ?? '', counts: [leds] };
  }
  const part = cat.byId.get(e.component);
  if (part) {
    const other = part.other_counts?.find((o) => o.leds === e.leds && e.leds !== part.leds);
    const of = other ?? part;
    return {
      what: 'part', leds: of.leds, count, part, name: part.title,
      look: { kind: part.kind, box: part.box_mm, at: of.at, copies: of.copies },
      counts: [part.leds, ...(part.other_counts ?? []).map((o) => o.leds)],
    };
  }
  const old = layouts.find((l) => l?.id === e.component);
  const leds = num(e.leds ?? old?.leds);
  const box = Array.isArray(old?.size_mm) ? old.size_mm : null;
  return {
    what: 'gone', leds, count, part: null, name: String(old?.name ?? e.component), counts: [leds],
    look: box ? { kind: 'block', box, at: ring(box[0], leds, 0.4) } : stripLook(leds),
  };
}

/** An entry's LEDs. @param {Entry} e @param {Catalogue} cat @param {any[]} [layouts] */
export function entryLeds(e, cat, layouts = []) {
  const s = describe(e, cat, layouts);
  return s.leds * s.count;
}

/** @param {Entry[]} list @param {Catalogue} cat @param {any[]} [layouts] */
export const listLeds = (list, cat, layouts = []) => list.reduce((n, e) => n + entryLeds(e, cat, layouts), 0);

/**
 * Why a port can't have `used` LEDs in `entries` entries, or null: "leds" (`n` over
 * its limit), "few" (`n` under the fewest it takes), "entries" (`n` is the most), or
 * "total" (`n` over what the controller takes on all ports, `all` LEDs together).
 * @param {Port} port
 * @param {{ used: number, entries?: number, maxEntries?: number, all?: number, total?: number | null }} now
 * @returns {{ why: 'leds' | 'few' | 'entries' | 'total', n: number } | null}
 */
export function wrong(port, { used, entries = 0, maxEntries = Infinity, all = 0, total = null }) {
  if (entries > maxEntries) return { why: 'entries', n: maxEntries };
  if (used > port.max_leds) return { why: 'leds', n: used - port.max_leds };
  if (total != null && all > total) return { why: 'total', n: all - total };
  if (used > 0 && used < port.min_leds && !port.fixed) return { why: 'few', n: port.min_leds };
  return null;
}

/* ─── Edits: each gives a new list ─── */

/** What makes two entries the same part mounted the same way. @param {Entry} e */
const sameKey = (e) => JSON.stringify(canon({ ...e, count: 1 }));

/** Adds an entry at the end; the same part as the last one counts up there. @param {Entry[]} list @param {Entry} e @param {number} maxCount @returns {Entry[]} */
export function withEntry(list, e, maxCount) {
  const last = list.at(-1);
  const n = num(last?.count, 1) + num(e.count, 1);
  if (last?.component != null && n <= maxCount && sameKey(last) === sameKey(e)) return [...list.slice(0, -1), { ...last, count: n }];
  return [...list, e];
}

/** Moves entry `from` so it stands at `to`. @template T @param {T[]} list @param {number} from @param {number} to @returns {T[]} */
export function moved(list, from, to) {
  const out = [...list];
  const [e] = out.splice(from, 1);
  out.splice(clamp(to, 0, out.length), 0, e);
  return out;
}

/** Changes entry `i`; a field set to undefined goes. @param {Entry[]} list @param {number} i @param {Partial<Entry>} change @returns {Entry[]} */
export const changed = (list, i, change) => list.map((e, k) => (k === i ? /** @type {Entry} */ (Object.fromEntries(Object.entries({ ...e, ...change }).filter(([, v]) => v !== undefined))) : e));

/** @param {Entry} e @returns {Partial<Entry>} */
export const turnedOn = (e) => { const turn = (num(e.turn) + 90) % 360; return { turn: turn || undefined }; };
/** @param {Entry} e @returns {Partial<Entry>} */
export const mirroredOn = (e) => ({ mirror: e.mirror ? undefined : true });

/**
 * The setup's channels, one for each port. A port whose size the controller sets
 * reads as one run of all its LEDs until parts are named on it: the same as nothing,
 * and the first part replaces it.
 * @param {any} value @param {Port[]} ports @returns {Channel[]}
 */
export function channelsOf(value, ports) {
  const list = Array.isArray(value?.channels) ? value.channels : [];
  return Array.from({ length: Math.max(ports.length, list.length) }, (_, i) => {
    const devices = Array.isArray(list[i]?.devices) ? list[i].devices : [];
    const [e] = devices;
    const all = ports[i]?.fixed && devices.length === 1 && e.component == null && !e.turn && !e.mirror && num(e.leds) === ports[i].max_leds;
    return { ...list[i], devices: all ? [] : devices };
  });
}

/** An entry with its fields in one order and what goes without saying left out. @param {Entry} e */
function canon(e) {
  const u = e.universal;
  return {
    ...(e.component != null ? { component: e.component, count: num(e.count, 1) } : {}),
    leds: num(e.leds), fan: e.fan || '', turn: num(e.turn), mirror: !!e.mirror,
    ...(e.component === UNIVERSAL ? { universal: u?.kind === 'strip'
      ? ['strip', u.length_mm ?? usualLength(num(e.leds)), u.name || '']
      : ['fan', u?.size_mm ?? 120, u?.shape ?? 'frame', u?.start_deg ?? 0, u?.clockwise !== false, u?.name || ''] } : {}),
  };
}

/** Whether two setups say the same (the service fills in what an entry leaves out). @param {Channel[]} a @param {Channel[]} b */
export const sameChannels = (a, b) => a.length === b.length
  && JSON.stringify(a.map((c) => c.devices.map(canon))) === JSON.stringify(b.map((c) => c.devices.map(canon)))
  && a.every((c, i) => !!c.keep_within === !!b[i].keep_within);

/* ─── On the real hardware ─── */

/** Whether zone `z` is (a part on) the port named `name`. @param {any} z @param {string} name */
export const zoneOfPort = (z, name) => z?.name === name || String(z?.name).startsWith(`${name} · `);

/**
 * The highlight that shows each part in a colour of its own, its first LED white.
 * A port starts where its first zone does (a board has LEDs of its own before them).
 * @param {{ names: string[], channels: Channel[], zones: any[], colors: string[], leds: (e: Entry) => { leds: number, count: number } }} o
 */
export function checkRanges({ names, channels, zones, colors, leds }) {
  /** @type {{ start: number, count: number, color: string }[]} */
  const out = [];
  let base = 0;
  channels.forEach((c, i) => {
    const zi = zones.findIndex((z) => zoneOfPort(z, names[i]));
    let at = zi >= 0 ? zones.slice(0, zi).reduce((n, z) => n + num(z?.led_count), 0) : base;
    let k = 0;
    for (const e of c.devices) {
      const s = leds(e);
      for (let j = 0; j < s.count; j++, k++, at += s.leds) {
        if (s.leds > 0) out.push({ start: at, count: s.leds, color: colors[k % colors.length] }, { start: at, count: 1, color: '#ffffff' });
      }
    }
    base = at;
  });
  return out;
}

/**
 * Counting a part's LEDs by lighting them: `light(n)` lights the port's first `n`,
 * `dark()` ends it. One request at a time, the last number asked for wins, so quick
 * presses don't queue up and the light never comes back on after a stop.
 * `told(error)` hears how each lighting went (null: lit).
 * @param {{ light: (leds: number) => Promise<unknown>, dark: () => Promise<unknown>, told?: (error: any) => void }} o
 */
export function ledCounter({ light, dark, told = () => {} }) {
  let want = 0;
  let shown = 0;
  /** @type {Promise<void> | null} */
  let running = null;
  async function run() {
    while (want !== shown) {
      const n = want;
      shown = n;
      try {
        await (n ? light(n) : dark());
        if (n && want === n) told(null);
      } catch (e) {
        if (n && want === n) told(e);
      }
    }
    running = null;
  }
  const go = () => { running ??= run(); return running; };
  return {
    /** Lights `n` LEDs. @param {number} n */
    set(n) { want = n; return go(); },
    /** Lights the same number again: the light went out by itself. */
    again() { if (want) shown = -1; return go(); },
    /** Ends it, once what is on its way has arrived. */
    stop() { want = 0; return go(); },
    /** Whether the light is on, or about to be. */
    get on() { return want > 0 || shown > 0; },
  };
}
