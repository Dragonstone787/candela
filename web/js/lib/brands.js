// The Modules page's brands and what is on this PC, without the DOM: which
// brand's tile each module is under, what it is called there, what a tile says,
// and the cells of "This PC". A module whose devices come from several brands
// people know (memory sticks: G.Skill, TeamGroup, GeIL, Corsair; ROCCAT and Turtle
// Beach) is under each of them, with that brand's devices counted; one for any
// maker's hardware is under "Any brand". A module the tables here don't know is
// under its vendor as the service gives it (test/brands.test.js).

import { drivesHardware, openOf } from './hardware.js';
import { moduleName } from './module-words.js';

/** Modules for any maker's hardware, and Candela's own features: tiles of their own, the last ones. */
export const ANY = 'Any brand';
export const OWN = 'Candela';

/**
 * The brands of the modules whose `vendor` isn't the name on the box, by module id.
 * @type {Readonly<Record<string, string[]>>}
 */
export const BRANDS_BY_ID = Object.freeze({
  superio: [ANY], // Nuvoton, ITE and Fintek: chips, on every maker's boards
  astro_gen5: ['ASTRO'], // sold as ASTRO, made by Logitech
  astro: ['ASTRO'],
  virpil_vpc: ['VIRPIL'],
  war_thunder: [OWN],
  virtual_cable: [OWN], // software for Candela's stream mix; nobody owns it as hardware
  roccat: ['ROCCAT', 'Turtle Beach'],
});

/** The names in a vendor that is several ("Galax, KFA2", "Alienware / Dell"). @param {unknown} vendor */
export const namesOf = (vendor) => String(vendor || '').split(/,| \/ /).map((s) => s.trim()).filter(Boolean);

/** The brands a module is under, one at least. @param {any} m @returns {string[]} */
export function brandsOf(m) {
  if (Object.hasOwn(BRANDS_BY_ID, m.id)) return BRANDS_BY_ID[m.id];
  const names = m.vendor === 'Any maker' ? [] : namesOf(m.vendor);
  return names.length ? [...new Set(names)] : [ANY];
}

/** A brand's part of its address. @param {string} name */
export const slugOf = (name) => name.toLowerCase().normalize('NFKD').replace(/\p{M}/gu, '').replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-|-$/g, '') || 'other';

/**
 * A module's devices that are `brand`'s: all of them, but for a module under
 * several brands (a device sold under two of them counts with both, one of none
 * of them with the first).
 * @param {any} m @param {string} brand
 */
export function devicesOf(m, brand) {
  const devs = Array.isArray(m.devices) ? m.devices : [];
  const brands = brandsOf(m);
  if (brands.length < 2) return devs;
  return devs.filter((/** @type {any} */ d) => {
    const names = namesOf(d.vendor);
    return names.includes(brand) || (brand === brands[0] && !names.some((n) => brands.includes(n)));
  });
}

/**
 * A module's name under its brand: without the brand in front, where what is
 * left still names it ("Uni Hub", not "(QMK and VIA)" or "and Turtle Beach …").
 * @param {any} m @param {string} [brand]
 */
export function shortName(m, brand = brandsOf(m)[0]) {
  // (`english`: the service's name, once lib/module-words.js has said the module.)
  const name = String(m.english || m.name || m.id);
  return moduleName(withoutBrand(name, brand));
}

/** @param {string} name @param {string} brand */
function withoutBrand(name, brand) {
  if (!name.toLowerCase().startsWith(`${brand.toLowerCase()} `)) return name;
  const rest = name.slice(brand.length + 1);
  if (!/^[\p{L}\p{N}]/u.test(rest) || /^(and|or)\b/i.test(rest)) return name;
  // A sentence of its own now, but "iCUE" stays as it is written.
  return /^\p{Ll}{2}/u.test(rest) ? rest[0].toUpperCase() + rest.slice(1) : rest;
}

/** Software another maker installs, which Candela only finds (the Virtual cable). @param {any} m */
export const isExternal = (m) => m?.kind === 'external';
/** A feature: what drives no hardware (games, audio, tools, software of another maker). @param {any} m */
export const isFeature = (m) => !drivesHardware(m);
/**
 * The features, by kind (`kinds`: the categories in the page's order), then by
 * name: turning one on or off moves none of them.
 * @param {any[]} modules @param {string[]} [kinds]
 */
export function features(modules, kinds = []) {
  const at = (/** @type {any} */ m) => (kinds.indexOf(m.category) + 1) || kinds.length + 1;
  return modules.filter(isFeature).sort((a, b) => at(a) - at(b) || String(a.name).localeCompare(String(b.name)));
}
/** Whether something of a module is on this PC: in use, or found. @param {any} m */
export const isHere = (m) => m.connected.length > 0 || m.found > 0;
/** Whether a module's hardware or app is here but the module is off. @param {any} m */
export const isWaiting = (m) => !m.installed && m.found > 0 && !isExternal(m);

/**
 * A brand's tile.
 * @typedef {{ name: string, slug: string, modules: any[], on: number, here: boolean, waiting: number, devices: number, many: boolean, kinds: string[] }} Brand
 */

/** How a device's name says how it is connected, which makes no other model: "(receiver)", "(wired)". */
const LINK = /\s*\((?:receiver|wired|wireless|cable|usb cable|xbox receiver|second id|bluetooth|dongle)\)\s*$/i;

/**
 * A supported device that stands for a whole family, not one model: any product of
 * a maker (a USB vendor id without a product id: Keychron's QMK keyboards) or any
 * maker's (VIA keyboards, LampArray devices).
 * @param {any} d
 */
export const isFamily = (d) => (!!d?.vid && !d.pid) || String(d?.vendor || '') === 'Any maker';

/**
 * How many models `devices` are: different names, the cable and the receiver of one
 * mouse one model, a block of USB ids of one controller one model; `many` when one of
 * them is a whole family.
 * @param {any[]} devices @returns {{ n: number, many: boolean }}
 */
export function modelCount(devices) {
  const names = new Set(devices.map((d) => String(d?.name || '').replace(LINK, '').trim().toLowerCase()).filter(Boolean));
  return { n: names.size, many: devices.some(isFamily) };
}

/**
 * The brands, those with something on this PC first, then by name; "Any brand"
 * and Candela's own features last. A brand's modules: what is on this PC first,
 * then those that are on, then by name.
 * @param {any[]} modules @returns {Brand[]}
 */
export function brandList(modules) {
  /** @type {Map<string, any[]>} */
  const map = new Map();
  for (const m of modules) {
    for (const b of brandsOf(m)) {
      const list = map.get(b);
      if (list) list.push(m); else map.set(b, [m]);
    }
  }
  const last = (/** @type {string} */ n) => (n === OWN ? 2 : n === ANY ? 1 : 0);
  return [...map].map(([name, mods]) => ({
    name,
    slug: slugOf(name),
    modules: mods.sort((a, b) => Number(isHere(b)) - Number(isHere(a)) || Number(b.installed) - Number(a.installed) || shortName(a, name).localeCompare(shortName(b, name))),
    on: mods.filter((m) => m.installed).length,
    here: mods.some(isHere),
    waiting: mods.filter(isWaiting).length,
    ...(() => { const c = modelCount(mods.flatMap((m) => devicesOf(m, name))); return { devices: c.n, many: c.many }; })(),
    kinds: [...new Set(mods.map((m) => String(m.category || '')))],
  })).sort((a, b) => last(a.name) - last(b.name) || Number(b.here) - Number(a.here) || a.name.localeCompare(b.name));
}

/* ─── This PC ─── */

/**
 * A cell of "This PC": a device, by its name, or a module by its own.
 * - `off`: found, its module off;
 * - `experimental`: found, its driver needs experimental drivers;
 * - `not_open`: its module is on, but it isn't open;
 * - `incomplete`: a virtual cable with one end missing;
 * - `in_use`: a device Candela drives;
 * - `on`: a module that is on with nothing connected (`idle`), or no hardware.
 * @typedef {'off' | 'experimental' | 'not_open' | 'incomplete' | 'in_use' | 'on'} HereState
 * @typedef {{ key: string, name: string, vendor: string, count: number, module: any, state: HereState, idle: boolean, device: any }} Here
 */

/** What waits for the user first, then what is in use, then the modules that are on with nothing connected. @type {readonly HereState[]} */
const ORDER = ['off', 'experimental', 'not_open', 'incomplete', 'in_use', 'on'];

/**
 * The cells of "This PC", each device or module once.
 * @param {any[]} modules @param {any[]} found  `modules` and `found` of `GET /api/modules`
 * @returns {Here[]}
 */
export function thisPc(modules, found) {
  const byId = new Map(modules.map((m) => [m.id, m]));
  /** @type {Here[]} */
  const out = [];
  const seen = new Set();
  const add = (/** @type {Omit<Here, 'key'>} */ x, /** @type {string} */ key) => {
    let k = key;
    for (let i = 2; out.some((o) => o.key === k); i++) k = `${key}#${i}`;
    out.push({ ...x, key: k });
  };
  for (const f of found) {
    const module = byId.get(f.module) || null;
    seen.add(f.module);
    const state = f.state === 'not_installed' ? 'off' : ORDER.includes(f.state) ? f.state : 'not_open';
    add({ name: String(f.name || f.module), vendor: String(f.vendor || ''), count: Number(f.count) || 1, module, state, idle: false, device: f.device || null }, `${f.module}:${f.device?.id || f.name}`);
  }
  for (const module of modules) {
    if (seen.has(module.id)) continue;
    const own = { vendor: String(module.vendor || ''), count: 1, module, idle: false, device: null };
    const name = String(module.name || module.id);
    if (module.connected.length) {
      for (const d of module.connected) add({ ...own, name: String(d.name || d.id), state: 'in_use', device: d }, `${module.id}:${d.id}`);
    } else if (isWaiting(module)) add({ ...own, name, state: 'off' }, module.id);
    else if (module.installed) add({ ...own, name, state: isExternal(module) && module.external?.state === 'incomplete' ? 'incomplete' : 'on', idle: drivesHardware(module) }, module.id);
  }
  return out.sort((a, b) => ORDER.indexOf(a.state) - ORDER.indexOf(b.state) || a.name.localeCompare(b.name));
}

/** Where a module that is on opens; null while it is off or has no page. @param {any} m */
export const pageOf = (m) => (m?.installed ? openOf(m) : null);
