// A pretend service for the LED ports (editors/led-ports.js) and the picker beside
// them: `GET /api/parts` with a part of every sort (counts and places as
// crates/candela-core/src/products has them), and controllers whose ports,
// setup and counting light answer as docs/develop/api/device-setup.md, "Parts for a plain LED port" says.
import { pretend } from './site-service.js';
import { reply } from './harness.js';

const enc = encodeURIComponent;
const r2 = (v) => Math.round(v * 100) / 100;

/** A ring on a fan of side `s`: `radius` as part of the side. */
const ring = (n, radius, start = 0, cw = true) => (s) => Array.from({ length: n }, (_, i) => {
  const a = ((start + (cw ? 1 : -1) * (360 / n) * i) * Math.PI) / 180;
  return [r2(s / 2 + radius * s * Math.sin(a)), r2(s / 2 - radius * s * Math.cos(a))];
}).flat();
/** Points given as parts of the side. */
const dots = (list) => (s) => list.flat().map((v) => r2(v * s));
const all = (...g) => (s) => g.flatMap((f) => f(s));
const hub = (n, start = 0, cw = true) => ring(n, 0.17, start, cw);
const frame = (n, start = 0, cw = true) => ring(n, 0.45, start, cw);
/** Along a square frame, clockwise from the middle of the top. */
const square = (n) => dots(Array.from({ length: n }, (_, i) => {
  const t = ((4 * i) / n + 0.5) % 4, side = Math.floor(t), f = 0.05 + 0.9 * (t % 1);
  return [[f, 0.05], [0.95, f], [1 - f, 0.95], [0.05, 1 - f]][side];
}));
const CORNERS = [[0.05, 0.2], [0.11, 0.11], [0.2, 0.05], [0.8, 0.05], [0.89, 0.11], [0.95, 0.2], [0.95, 0.8], [0.89, 0.89], [0.8, 0.95], [0.2, 0.95], [0.11, 0.89], [0.05, 0.8]];
const TOP = [[0.042, 0.208], [0.125, 0.125], ...Array.from({ length: 8 }, (_, i) => [0.208 + 0.0834 * i, 0.042]), [0.875, 0.125], [0.958, 0.208]];

const TWO = 'With an adapter that has one plug it isn’t known whether the fan takes 20 LEDs (the hub, then the frame) or 12 (the hub repeats the frame’s first 8). If the next fan on the port is off by 8 LEDs, choose 12.';

/** @type {any[]} */
const PARTS = [];
/** Fans of the sizes given. `more`: fields of the list, `{}` in none of them. */
function fans(brand, family, name, sizes, leds, draw, more = {}) {
  for (const s of sizes) {
    PARTS.push({
      id: `${family}_${s}`, family, brand, name, title: sizes.length > 1 ? `${name} ${s}` : name, kind: 'fan', size_mm: s, box_mm: [s, s],
      leds, leds_confirmed: true, at: draw(s), plug: 'argb', order: 'one_source', order_known: more.order !== 'unknown',
      words: '', note: '', generic: false, own: false, ...more, ...(more.other ? { other_counts: more.other(s) } : {}), other: undefined,
    });
  }
}
function strip(brand, family, name, sizes, more = {}) {
  for (const [mm, n] of sizes) {
    PARTS.push({
      id: `${family}_${mm}`, family, brand, name, title: sizes.length > 1 ? `${name} ${mm} mm` : name, kind: 'strip', size_mm: mm, box_mm: [mm, 12],
      leds: n, leds_confirmed: true, at: Array.from({ length: n }, (_, i) => [r2((mm / n) * (i + 0.5)), 6]).flat(), plug: 'argb', order: 'confirmed', order_known: true,
      words: '', note: '', generic: false, own: false, ...more,
    });
  }
}
/** A two-zone Lian Li fan's 12 LED wiring: the hub shows the frame's first 8 again. */
const twelve = (hubAt, frameAt) => (s) => [{ leds: 12, at: frameAt(s), copies: Array.from({ length: 8 }, (_, i) => [i, ...hubAt(s).slice(2 * i, 2 * i + 2)]) }];
const BOTH = [120, 140];
const C = { plug: 'corsair', order: 'confirmed' };
const L = { plug: 'lianli', order: 'unknown' };

fans('Corsair', 'corsair.rgb.ql', 'QL RGB', BOTH, 34, all(ring(4, 0.15), ring(6, 0.1, 30), ring(12, 0.467, 345), ring(12, 0.408, 330)), C);
fans('Corsair', 'corsair.rgb.ll', 'LL RGB', BOTH, 16, all(ring(4, 0.15, 0, false), ring(12, 0.45, 300, false)), C);
fans('Corsair', 'corsair.rgb.hd', 'HD RGB', BOTH, 12, ring(12, 0.458, 45, false), C);
fans('Corsair', 'corsair.rgb.ml_elite', 'ML RGB ELITE', BOTH, 8, hub(8, 67.5), C);
fans('Corsair', 'corsair.rgb.af_elite', 'AF RGB ELITE', BOTH, 8, hub(8, 67.5), C);
fans('Corsair', 'corsair.rgb.sp_elite', 'SP RGB ELITE', BOTH, 8, hub(8, 67.5), { ...C, words: 'sp pro ar120' });
fans('Corsair', 'corsair.rgb.ml_pro', 'ML PRO RGB', BOTH, 4, hub(4, 0, false), C);
fans('Corsair', 'corsair.rs', 'RS ARGB', [120], 8, hub(8));
strip('Corsair', 'corsair.rgb.led_strip', 'RGB LED strip', [[410, 10]], { plug: 'corsair' });
strip('Corsair', 'corsair.rgb.ls100', 'LS100 strip', [[250, 15], [350, 21], [450, 27], [1400, 84]], { plug: 'corsair' });
for (const [id, name, mm, n] of [['xc7', 'XC7 / XC9 block', 80, 16], ['xd5', 'XD5 pump', 70, 10]]) {
  PARTS.push({
    id: `corsair.rgb.${id}`, family: `corsair.rgb.${id}`, brand: 'Corsair', name, title: name, kind: 'block', size_mm: mm, box_mm: [mm, mm], leds: n, leds_confirmed: true,
    at: ring(n, 0.36)(mm), plug: 'corsair', order: 'confirmed', order_known: true, words: 'hydro x', note: '', generic: false, own: false,
  });
}
fans('Lian Li', 'lianli.sl', 'UNI FAN SL', BOTH, 16, square(16), L);
fans('Lian Li', 'lianli.sl_v2', 'UNI FAN SL V2', BOTH, 16, square(16), { ...L, leds_confirmed: false });
fans('Lian Li', 'lianli.al', 'UNI FAN AL', BOTH, 20, all(ring(8, 0.2, 290), dots(CORNERS)), { plug: 'lianli', leds_confirmed: false, note: TWO, other: twelve(ring(8, 0.2, 290), dots(CORNERS)) });
fans('Lian Li', 'lianli.sl_inf', 'UNI FAN SL-INF', BOTH, 20, all(ring(8, 0.16), dots(TOP)), { ...L, leds_confirmed: false, words: 'infinity', note: TWO, other: twelve(ring(8, 0.16), dots(TOP)) });
for (const p of PARTS) if (p.family === 'lianli.sl_inf') p.copies = TOP.map(([x, y], i) => [8 + i, r2(x * p.size_mm), r2((1 - y) * p.size_mm)]);
fans('Lian Li', 'lianli.st', 'ST120', [120], 12, frame(12), L);
fans('NZXT', 'nzxt.f_rgb', 'F RGB (2021)', BOTH, 18, frame(18, 90), { plug: 'nzxt', words: 'f120 f140' });
fans('NZXT', 'nzxt.f_core', 'F RGB Core', BOTH, 8, hub(8), { plug: 'nzxt', order: 'unknown' });
strip('NZXT', 'nzxt.hue2_strip', 'HUE 2 strip', [[200, 6], [250, 8], [300, 10]], { plug: 'nzxt' });
fans('Arctic', 'arctic.p_argb', 'P A-RGB', BOTH, 12, hub(12, 300), { words: 'p12 p14 pwm pst' });
fans('be quiet!', 'bequiet.light_wings', 'Light Wings', [120], 18, frame(18, 27));
fans('Cooler Master', 'cooler_master.halo', 'MF Halo', BOTH, 24, all(hub(8, 70), frame(16, 75)), { words: 'masterfan mf120 mf140' });
fans('Phanteks', 'phanteks.m25', 'M25 D-RGB', BOTH, 12, hub(12), { order: 'unknown' });
for (const n of [8, 12, 16, 24]) fans('Generic', `generic.argb.fan_${n}`, `ARGB fan, ${n} LEDs`, BOTH, n, frame(n), { generic: true, order: 'unknown' });

const LINK = 'Only works on an iCUE LINK hub', RADIO = 'Lit by radio: it has no lighting cable';
export const PARTS_LIST = {
  parts: PARTS,
  unsupported: [
    { brand: 'Corsair', name: 'iCUE LINK QX RGB', kind: 'fan', reason: LINK, words: 'qx120 qx140' },
    { brand: 'Corsair', name: 'iCUE LINK LX RGB', kind: 'fan', reason: LINK, words: 'lx120' },
    { brand: 'Lian Li', name: 'UNI FAN TL', kind: 'fan', reason: 'Only works on its own controller', words: 'tl120 lcd' },
    { brand: 'Lian Li', name: 'UNI FAN SL Wireless', kind: 'fan', reason: RADIO, words: 'v3' },
  ],
  universal: { component: 'generic.universal', kinds: ['fan', 'strip'], sizes_mm: [80, 92, 120, 140, 200], length_mm: [20, 5000], shapes: ['centre', 'frame', 'both', 'sides'], centre_radius: 0.17, frame_radius: 0.45, max_name: 60 },
  max_entries: 16, max_count: 12,
};
const byId = new Map(PARTS.map((p) => [p.id, p]));

const ADAPTERS = {
  argb: { argb: null, corsair: 'Needs a Corsair RGB-to-ARGB adapter', nzxt: "Needs NZXT's 5 V ARGB adapter", lianli: "Needs Lian Li's ARGB adapter" },
  corsair: { argb: 'Needs an ARGB-to-Corsair adapter', corsair: null, nzxt: "Needs an adapter to Corsair's plug", lianli: "Needs an adapter to Corsair's plug" },
  nzxt: { argb: 'Needs an ARGB-to-NZXT adapter', corsair: "Needs an adapter to NZXT's plug", nzxt: null, lianli: "Needs an adapter to NZXT's plug" },
};

const zone = (name, n) => ({ name, led_count: n, layout: { points: Array.from({ length: n }, (_, k) => [(k + 0.5) / Math.max(1, n), 0.5]) } });
const each = (e) => (e.component == null || e.component === 'generic.universal' ? e.leds : byId.get(e.component)?.other_counts?.some((o) => o.leds === e.leds) ? e.leds : byId.get(e.component)?.leds ?? e.leds ?? 0);

/**
 * One controller. `ports`: `{ name, max, min?, fixed?, count? }` with what is on each
 * (`devices`); `own`: zones of its own before them.
 * @param {{ id: string, name: string, kind?: string, vendor: string, driver: string, plug: 'argb' | 'corsair' | 'nzxt', own?: [string, number][],
 *   ports: { name: string, max: number, min?: number, fixed?: boolean, count?: any, devices?: any[] }[], total?: number | null, detection?: any, layouts?: any[] }} o
 */
export function controller(o) {
  let value = { channels: o.ports.map((p) => ({ devices: p.devices ?? (p.fixed ? [{ leds: p.max }] : []) })) };
  /** What was asked of it. @type {{ puts: any[], lights: any[], shows: any[] }} */
  const seen = { puts: [], lights: [], shows: [] };
  const state = { refuse: '', cantLight: '' };
  const zones = () => [
    ...(o.own ?? []).map(([n, k]) => zone(n, k)),
    ...value.channels.flatMap((c, i) => {
      const list = c.devices.flatMap((e) => Array.from({ length: e.component == null ? 1 : e.count ?? 1 }, () => [byId.get(e.component)?.title ?? e.universal?.name ?? '', each(e)]));
      const p = o.ports[i];
      if (!list.length) return [zone(p.name, p.fixed ? p.max : 0)];
      const rest = p.fixed ? p.max - list.reduce((n, [, k]) => n + k, 0) : 0;
      if (rest > 0) list.push([`Rest of the channel (${rest} LEDs)`, rest]);
      return list.map(([n, k], j) => zone(list.length > 1 ? `${p.name} · ${n || 'Strip'} ${j + 1}` : p.name, k));
    }),
  ];
  const used = (i) => (value.channels[i].devices.length ? value.channels[i].devices.reduce((n, e) => n + each(e) * (e.component == null ? 1 : e.count ?? 1), 0) : o.ports[i].fixed ? o.ports[i].max : 0);
  const device = () => ({
    id: o.id, name: o.name, linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
    info: { id: o.id, kind: o.kind ?? 'lighting_controller', name: o.name, driver: o.driver, vendor: o.vendor, product: o.name, location: 'usb', firmware: null, serial: null },
    calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
    capabilities: { output: { type: 'live', max_fps: 30 }, notes: [] }, options: [], parts: [], rows: [], fan_channels: [],
    status: { state: 'running', health: 'connected', error: null, fps_avg: 30 }, zones: zones(), setup: 'led_channels', detection: o.detection ?? { reads: false, guided: true },
  });
  const url = `/api/devices/${enc(o.id)}`;
  /** @type {any} */
  const api = {
    [`${url}/setup`]: ({ method, body }) => {
      if (method === 'PUT') {
        if (state.refuse) return reply(400, { error: state.refuse });
        const over = body.channels.findIndex((c, i) => c.devices.reduce((n, e) => n + each(e) * (e.component == null ? 1 : e.count ?? 1), 0) > o.ports[i].max);
        if (over >= 0) return reply(400, { error: `${o.ports[over].name}: too many LEDs` });
        value = body;
        seen.puts.push(body);
      }
      return { kind: 'led_channels', value, limits: { channels: o.ports.map((p) => p.name), max_entries: 16, max_count: 12, total_leds: o.total ?? null, layouts: o.layouts ?? [] }, warnings: [], zones: zones() };
    },
    [`${url}/ports`]: () => ({
      ports: o.ports.map((p, i) => ({
        port: i, name: p.name, min_leds: p.min ?? 0, max_leds: p.max, fixed: !!p.fixed, used: used(i), free: Math.max(0, p.max - used(i)), unfit: {},
        count: p.count ?? { can: !p.fixed, max: p.max, reason: p.fixed ? 'The controller reports its size itself' : null },
        rated_ma: p.rated ?? null,
      })),
      total_leds: o.total ?? null, used_leds: o.ports.reduce((n, _, i) => n + used(i), 0), plug: o.plug, adapters: ADAPTERS[o.plug], counting: null,
    }),
    [`${url}/highlight`]: ({ body }) => { seen.shows.push(body); return {}; },
  };
  o.ports.forEach((p, i) => {
    api[`${url}/ports/${i}/count`] = ({ method, body }) => {
      seen.lights.push(method === 'DELETE' ? 'off' : body.leds);
      if (method !== 'DELETE' && state.cantLight) return reply(400, { error: state.cantLight });
      return { port: i, leds: body?.leds ?? 0, max: p.max, ends_in_s: 120 };
    };
  });
  return { id: o.id, device, api, seen, state, get value() { return value; } };
}

/** The whole pretend service with these controllers. @param {ReturnType<typeof controller>[]} list @param {any} [more] */
export function portsService(list, more = {}) {
  const api = {
    '/api/devices': () => list.map((c) => c.device()),
    '/api/layout': { canvas: [100, 100], devices: [] },
    '/api/signals': { catalog: [], sensors: [], signals: {} },
    '/api/parts': PARTS_LIST,
    ...Object.assign({}, ...list.map((c) => c.api)),
    ...more,
  };
  return pretend(api);
}

/** A board with two ARGB headers and four LEDs of its own. @param {any} [more] */
export const board = (more = {}) => controller({
  id: 'asus:board', name: 'ROG board', kind: 'motherboard', vendor: 'ASUS', driver: 'asus_aura_usb', plug: 'argb', own: [['Onboard', 4]], total: 500,
  ports: [
    { name: 'ARGB header 1', max: 120 },
    { name: 'ARGB header 2', max: 120, devices: [{ component: 'lianli.sl_inf_120', count: 3, leds: 20 }] },
    { name: 'ARGB header 3', max: 120, devices: [{ component: 'corsair.rgb.ls100_450', count: 1, leds: 27 }] },
  ],
  ...more,
});
