// The Modules page without the DOM: what each kind of module is and where its
// Open leads, the page's addresses, and the hardware search (which supported
// device, device rule or sensor source a search names, and whether Candela
// supports it). The brands and what is on this PC are in lib/brands.js.

import { messages } from './i18n.js';

const t = messages('shell.hardware', { unknown: 'Unknown device {id}' });

/** `0cf2:a1f0`, `0x0CF2 0xA1F0` or `0cf2 a1f0` → `{ vid, pid }`, else null. */
export function parseUsbId(text) {
  const m = /^\s*(?:0x)?([0-9a-f]{1,4})\s*[:\s/]\s*(?:0x)?([0-9a-f]{1,4})\s*$/i.exec(String(text || ''));
  return m ? { vid: m[1].toLowerCase().padStart(4, '0'), pid: m[2].toLowerCase().padStart(4, '0') } : null;
}

/** A device's USB id as `vid:pid` (or the vendor alone), '' without one. */
export const usbId = (d) => (d.vid ? `${d.vid}${d.pid ? `:${d.pid}` : ''}` : '');

/** A tool (kind `tool`, such as Device capture) drives no hardware. */
export const isTool = (m) => m?.kind === 'tool';

/** Whether every word of the search appears in one of `texts` (arrays count word by word). */
export const searchHit = (query, ...texts) => {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const hay = texts.flat().filter(Boolean).join(' ').toLowerCase();
  return words.every((w) => hay.includes(w));
};

/**
 * What a search finds in the hardware: every supported device of every module
 * (on or off), the device rules on this PC and the sensor sources. A USB id that is no known model but has the maker's id of a
 * module's devices is possibly supported when that module takes device rules.
 * Returns `[{ name, vendor, usb, verdict, reason, module, here, family, rule, sensor, why }]`,
 * best first; `verdict` is `supported` (tested), `possible` (untested, or through
 * a device rule), `unknown` or `left_out` (a driver leaves it out on purpose: `why`
 * says why, and no device rule may take it); `reason` says why: `tested`, `untested`,
 * `rule` (a device rule on this PC), `sensor`, `version` (an unknown model a device
 * rule may open), `maker` (only the maker is known) or `left_out`.
 * @param {string} query
 * @param {{ modules?: any[], rules?: any[], sensors?: any[], leftOut?: any[] }} [from]  `leftOut`: `GET /api/modules`' `left_out`
 */
export function hardwareSearch(query, { modules = [], rules = [], sensors = [], leftOut = [] } = {}) {
  const q = query.trim();
  if (q.length < 2) return [];
  const out = [];
  const asked = parseUsbId(q);
  const vidOnly = /^(?:0x)?[0-9a-f]{4}$/i.test(q) ? q.slice(-4).toLowerCase() : null;
  const byId = Boolean(asked || vidOnly);
  const usbHit = (vid, pid) => (asked ? asked.vid === vid && asked.pid === pid : vidOnly ? vid === vidOnly : false);
  for (const m of modules) {
    if (isTool(m)) continue;
    for (const d of m.devices || []) {
      if (!(usbHit(d.vid, d.pid) || (!byId && searchHit(q, d.name, d.vendor, usbId(d), m.name, m.english, d.features)))) continue;
      out.push({
        name: d.name, vendor: d.vendor, usb: usbId(d), module: m, here: !!d.found, connection: d.via ? d.connection : null,
        verdict: d.tested ? 'supported' : 'possible',
        reason: d.tested ? 'tested' : 'untested',
      });
    }
  }
  for (const r of rules) {
    const [vid, pid] = String(r.usb || '').split(':');
    if (!(usbHit(vid, pid) || (!byId && searchHit(q, r.name, r.vendor, r.usb)))) continue;
    out.push({ name: r.name, vendor: r.vendor, usb: r.usb, module: modules.find((m) => m.id === r.module) || null, here: false, verdict: 'possible', reason: 'rule' });
  }
  if (!byId) {
    for (const s of sensors) {
      if (!searchHit(q, s.name, s.vendor, s.features)) continue;
      // A source that is a module too (the WireView Pro II) is found as that.
      if (out.some((x) => x.name === s.name && x.vendor === s.vendor)) continue;
      out.push({ name: s.name, vendor: s.vendor, usb: '', module: null, here: false, sensor: true, verdict: 'supported', reason: 'sensor' });
    }
  }
  // What a driver leaves out on purpose: by its id, or by its name.
  for (const x of leftOut) {
    const usb = usbId(x);
    if (!(asked ? usbHit(x.vid, x.pid) : !byId && x.name && searchHit(q, x.name))) continue;
    if (out.some((y) => y.usb === usb)) continue;
    const m = modules.find((y) => y.id === x.module) || null;
    out.push({ name: x.name || usb, vendor: x.name ? m?.vendor || '' : '', usb, module: m, here: false, verdict: 'left_out', reason: 'left_out', why: String(x.why || '') });
  }
  // A USB id that is no known model, from a maker a module speaks to.
  if (asked && !out.length) {
    for (const m of modules.filter((x) => !isTool(x) && (x.devices || []).some((d) => d.vid === asked.vid))) {
      const rule = (m.adds || []).includes('rules');
      out.push({
        name: t('unknown', { id: `${asked.vid}:${asked.pid}` }), vendor: m.vendor, usb: `${asked.vid}:${asked.pid}`, module: m, here: false, family: true, rule,
        verdict: rule ? 'possible' : 'unknown', reason: rule ? 'version' : 'maker',
      });
    }
  }
  const rank = { supported: 0, possible: 1, unknown: 2, left_out: 3 };
  return out.sort((a, b) => Number(b.here) - Number(a.here) || rank[a.verdict] - rank[b.verdict] || `${a.vendor} ${a.name}`.localeCompare(`${b.vendor} ${b.name}`));
}

/* ─── What each kind of module is ─── */

/**
 * Every module kind the service knows (`GET /api/modules`,
 * crates/candela-daemon/src/modules.rs; test/module-places.test.js checks that
 * each has its row): whether it drives hardware, and where its Open leads once
 * it is on (a device's own page is opened from the device).
 * @type {Readonly<Record<string, { hardware: boolean, open?: string }>>}
 */
export const MODULE_KINDS = Object.freeze({
  lighting: { hardware: true },
  screen: { hardware: true },
  fans: { hardware: true },
  // A device's own settings without lighting: headsets.
  settings: { hardware: true },
  // A device that is only read: a power supply, the Edge Hub.
  readings: { hardware: true },
  // A sensor source for one product: the WireView Pro II.
  sensor: { hardware: true, open: '#/monitor' },
  // A feature with a page of its own: Device capture.
  tool: { hardware: false },
  // A game integration (the Games page has it) and audio effects.
  game: { hardware: false, open: '#/games' },
  mic_effect: { hardware: false, open: '#/audio' },
  // Software another maker installs, which Candela only finds: VB-Audio's
  // VB-CABLE, for the Audio page's stream mix.
  external: { hardware: false, open: '#/audio' },
});

/** The modules whose Open leads elsewhere than their kind's. @type {Readonly<Record<string, string>>} */
const OPENS = Object.freeze({
  war_thunder: '#/games/wt',
  wavelink: '#/audio/devices/input',
  capture: '#/modules/extensions/capture',
  gpu_stability: '#/gpu-test',
  keyboard_layouts: '#/keyboard/layouts',
});

/** @param {any} m */
const kindOf = (m) => (Object.hasOwn(MODULE_KINDS, m?.kind ?? '') ? MODULE_KINDS[m.kind] : null);

/** Whether a module drives hardware; one of a kind the table lacks, when it lists devices. @param {any} m */
export const drivesHardware = (m) => kindOf(m)?.hardware ?? (m?.devices || []).length > 0;

/** Where a module's Open leads once it is on, null for none. @param {any} m @returns {string | null} */
export const openOf = (m) => (Object.hasOwn(OPENS, m?.id ?? '') ? OPENS[m.id] : kindOf(m)?.open ?? null);

/* ─── The page's addresses ─── */

/**
 * What the side sheet shows: a brand's modules, or a module (and an editor to open
 * on it: `new/<fit>`, `rule/<usb id>`, or `custom`), a manufacturer's package, or
 * adding one (`add`: the repository to look at, '' for none yet).
 * @typedef {{ brand: string } | { module: string, more: string[] } | { maker: string } | { add: string }} ModulesSheet
 */

/** The page's tabs and filters until 2026-12-22: their addresses open the page, a module's under one the module. */
const OLD_PARTS = ['devices', 'extensions', 'sub-modules', 'installed', 'installable', 'found', 'all', 'features'];

/** The address of the experimental drivers' switch on the page (`#/modules/experimental`), and its row's id. */
export const EXPERIMENTAL = 'experimental';

/**
 * The sheet an address of the Modules page names (its parts after `modules`),
 * null for the page alone; `old`: whether it is an address of the tabs or the library that were;
 * `row`: the setting to mark on the page.
 * @param {string[]} rest
 * @returns {{ sheet: ModulesSheet | null, old: boolean, row?: string }}
 */
export function parseModulesRoute(rest) {
  if (rest[0] === EXPERIMENTAL) return { sheet: null, old: rest.length > 1, row: EXPERIMENTAL };
  let parts = rest.filter(Boolean);
  const n = parts.length;
  while (parts.length && OLD_PARTS.includes(parts[0])) parts = parts.slice(1);
  const old = parts.length < n;
  const [a, b] = parts;
  if (!a) return { sheet: null, old };
  if (a === 'library') return { sheet: null, old: true };
  if (a === 'brand') return { sheet: b ? { brand: b } : null, old };
  if (a === 'maker') return { sheet: b ? { maker: b } : null, old };
  // `#/modules/add/example/candela`: a manufacturer can link to its package.
  if (a === 'add') return { sheet: { add: parts.slice(1, 3).join('/') }, old };
  return { sheet: { module: a, more: parts.slice(1) }, old };
}

/** The address of a sheet of the Modules page, of the page alone for null. @param {ModulesSheet | null} sheet */
export function modulesHref(sheet) {
  const parts = !sheet ? [] : 'brand' in sheet ? ['brand', sheet.brand] : 'maker' in sheet ? ['maker', sheet.maker]
    : 'add' in sheet ? ['add', ...sheet.add.split('/')] : [sheet.module, ...sheet.more];
  return ['#/modules', ...parts.filter(Boolean).map(encodeURIComponent)].join('/');
}
