// @ts-check
// The parts of the PC the Monitor page shows (docs/develop/api/sensors.md, Parts): each
// reading's part as the service sends it, or one made from its hardware for an
// older service; a graphics card's power by its sources with their
// differences; what a source group's "Belongs to" menu offers; where a
// graphics card sits ("PCIEX16_1", else its PCI address) and when its title
// says so (two or more cards); which history name keeps a reading. Pure: the
// tests use it as it is.

import { fmtNum, fmtValue, sensorHardware } from './format.js';
import { messages } from './i18n.js';
import { originName, partName, placeName } from './reading-names.js';

/** @typedef {import('../state.js').Reading} Reading */
/** @typedef {import('../state.js').SensorPart} SensorPart */
/** @typedef {import('../state.js').PartPower} PartPower */
/** @typedef {import('../state.js').ReadingPart} ReadingPart */

const t = messages('monitor.parts', {
  // The overview's panels and the kinds of part.
  processor: 'Processor',
  graphics_card: 'Graphics card',
  memory: 'Memory',
  cooling: 'Cooling',
  fans: 'Fans',
  power: 'Power supply',
  board: 'Motherboard',
  storage: 'Storage',
  network: 'Network',
  device: 'Device',
  other: 'Other',
  calculated: 'Calculated',
  // A key figure's name, by its role.
  'role.temperature': 'Temperature',
  'role.load': 'Load',
  'role.power': 'Power',
  'role.clock': 'Clock',
  'role.used': 'Used',
  'role.free': 'Free',
  'role.coolant': 'Coolant',
  'role.pump': 'Pump',
  'role.fan': 'Fans',
  'role.current': 'Current',
  'role.voltage': 'Voltage',
  'role.read': 'Read',
  'role.write': 'Write',
  'role.down': 'Download',
  'role.up': 'Upload',
  // What a power source measures.
  'measures.cable': 'cable',
  'measures.connector': 'connector',
  'measures.board': 'whole card',
  // A difference between two sources: "Δ 3.4 W (0.9 %)".
  delta: 'Δ {w} W ({pct} %)',
  // A source's difference to the first: "+17.5 W (4.7 %)".
  diff: '{sign}{w} W ({pct} %)',
  // A source group's menu.
  belongsTo: 'Belongs to',
  belongsToOf: '{source} ({hardware}) belongs to',
  auto: 'As Candela decides ({part})',
  own: 'On its own',
  // A graphics card's place in its menu: "PCIEX16_1 · 01:00.0".
  pci: 'PCI {pci}',
  // A graphics card's menu.
  rename: 'Rename…',
  first: 'First',
});

/** The value of a part's choice that keeps a source group apart (docs/develop/api/sensors.md, PUT /api/sensors/parts). */
export const OWN = 'own';

/** The kinds of part the overview has a panel for, in its order. */
export const PANEL_KINDS = /** @type {const} */ (['processor', 'graphics_card', 'cooling', 'memory', 'power']);

/** A kind of part for people: "Graphics card". @param {string} kind */
export const kindName = (kind) => t(/** @type {any} */ (Object.hasOwn(KIND_KEYS, kind) ? kind : 'other'));
const KIND_KEYS = { processor: 1, graphics_card: 1, memory: 1, cooling: 1, fans: 1, power: 1, board: 1, storage: 1, network: 1, device: 1, other: 1, calculated: 1 };

/** A key figure's name: "Temperature". @param {string} role */
export const roleName = (role) => t(/** @type {any} */ (`role.${role}`));

/** What a power source measures, for people. @param {string} measures */
export const measuresName = (measures) => t(/** @type {any} */ (`measures.${measures}`));

/**
 * Each reading's part: the one it carries, else its hardware's (an older
 * service): `hw:<hardware key>`, named as `sensorHardware` names it, its source
 * group its id's first two pieces.
 * @param {Reading[]} readings
 * @returns {ReadingPart[]}
 */
export function partsOf(readings) {
  const has = (/** @type {Reading} */ r) => !!r.part && typeof r.part.key === 'string' && !!r.part.key;
  // The others' hardware, told apart among themselves only.
  const others = readings.filter((r) => !has(r));
  const hw = new Map(sensorHardware(others.map((x) => ({ hardware: x.hardware, id: x.id, label: x.label, kind: x.kind }))).map((h, i) => [others[i], h]));
  return readings.map((r) => {
    const p = r.part;
    if (p && has(r)) {
      return { key: p.key, name: String(p.name || p.key), kind: String(p.kind || 'other'), source: String(p.source || ''), group: String(p.group || '') };
    }
    const h = hw.get(r) ?? { key: r.hardware, name: r.hardware };
    const id = String(r.id);
    return {
      key: `hw:${h.key}`, name: h.name || '', kind: id.startsWith('calc/') ? 'calculated' : 'other', source: '',
      group: id.split('/').slice(0, 2).join('/'),
    };
  });
}

/**
 * A difference to the headline power: "Δ 3.4 W (0.9 %)", its sign left out.
 * @param {number | undefined} w @param {number | undefined} pct
 */
export function deltaText(w, pct) {
  if (typeof w !== 'number' || !Number.isFinite(w)) return '';
  return t('delta', { w: fmtValue(Math.abs(w), 'W'), pct: fmtValue(Math.abs(pct ?? 0), '%') });
}

/**
 * A source's difference to the headline power with its sign: "+17.5 W (4.7 %)".
 * @param {number | undefined} w @param {number | undefined} pct
 */
export function diffText(w, pct) {
  if (typeof w !== 'number' || !Number.isFinite(w)) return '';
  const sign = w > 0 ? '+' : w < 0 ? '−' : '';
  return t('diff', { sign, w: fmtValue(Math.abs(w), 'W'), pct: fmtValue(Math.abs(pct ?? 0), '%') });
}

/**
 * A graphics card's power as one line: each source that measures the same
 * thing with its value, then their difference ("WireView 412.0 W ·
 * Power Detector+ 409.0 W · Δ 3.0 W (0.7 %)"); a source that measures the
 * whole card follows with what it measures.
 * @param {PartPower | null | undefined} power
 */
export function powerLine(power) {
  if (!power || !Array.isArray(power.sources) || !power.sources.length) return '';
  const w = (/** @type {number} */ v) => `${fmtValue(v, 'W')} W`;
  const same = power.sources.filter((s) => s.same);
  const other = power.sources.filter((s) => !s.same);
  const out = same.map((s) => `${s.source} ${w(s.value)}`);
  const second = same[1];
  if (second && typeof power.margin_w === 'number') out.push(deltaText(power.margin_w, second.delta_pct));
  for (const s of other) out.push(`${s.source} ${w(s.value)} (${measuresName(s.measures)})`);
  return out.join(' · ');
}

/**
 * The overview's short form of the margin between the sources that measure the
 * same thing in whole watts ("±3"; under 1 W in tenths), or '' with one such source.
 * @param {PartPower | null | undefined} power
 */
export function marginText(power) {
  if (!power || typeof power.margin_w !== 'number' || !Number.isFinite(power.margin_w)) return '';
  const m = Math.abs(power.margin_w);
  return `±${fmtNum(m, m >= 1 ? 0 : 1)}`;
}

/**
 * Where a graphics card sits, for people: its slot's name ("PCIEX16_1", a
 * number as "Slot 2"), else its PCI address; '' for another part.
 * @param {Pick<SensorPart, 'slot' | 'pci'> | null | undefined} p
 */
export function cardPlace(p) {
  if (!p) return '';
  const slot = typeof p.slot === 'string' ? p.slot.trim() : '';
  if (slot) return /\p{L}/u.test(slot) ? slot : placeName(`Slot ${slot}`);
  return typeof p.pci === 'string' ? p.pci : '';
}

/**
 * A graphics card's slot and address in one line for its menu ("PCIEX16_1 ·
 * PCI 01:00.0"; the address alone without a slot); '' for another part.
 * @param {Pick<SensorPart, 'slot' | 'pci'> | null | undefined} p
 */
export function cardWhere(p) {
  if (!p || typeof p.pci !== 'string') return '';
  const slot = typeof p.slot === 'string' && p.slot.trim() ? cardPlace({ slot: p.slot }) : '';
  return [slot, t('pci', { pci: p.pci })].filter(Boolean).join(' · ');
}

/** Two or more graphics cards (not integrated ones) with a PCI address. @param {SensorPart[]} parts */
export const severalCards = (parts) => parts.filter((p) => p.kind === 'graphics_card' && !p.integrated && typeof p.pci === 'string').length > 1;

/**
 * A part's name and, with several graphics cards, where a card sits, for a
 * title in two styles ("RTX 3090" and a quiet "01:00.0").
 * @param {SensorPart | null | undefined} p @param {SensorPart[]} parts
 * @returns {{ name: string, place: string }}
 */
export function partTitle(p, parts) {
  if (!p) return { name: '', place: '' };
  const place = p.kind === 'graphics_card' && !p.integrated && severalCards(parts) ? cardPlace(p) : '';
  return { name: partName(p.name), place };
}

/**
 * A card's name without its maker's words ("NVIDIA GeForce RTX 3090" as
 * "RTX 3090"), so the model stays readable next to where the card sits. A name
 * the user gave stays as it is.
 * @param {SensorPart} p
 */
export function shortCard(p) {
  const own = typeof p.auto_name === 'string' && p.auto_name !== p.name;
  if (own) return p.name;
  const short = p.name.replace(/^(nvidia|amd|intel)(\(r\))?\s+/i, '').replace(/^(geforce|radeon)(\(tm\))?\s+/i, '').trim();
  return short || p.name;
}

/**
 * A title for a tight place (a panel's or a card's head): with where the card
 * sits beside it, an automatic name goes without its maker's words.
 * @param {SensorPart | null | undefined} p @param {SensorPart[]} parts
 */
export function tightTitle(p, parts) {
  const title = partTitle(p, parts);
  return p && title.place ? { name: shortCard(p), place: title.place } : title;
}

/** A title as plain text: "RTX 3090 · 01:00.0". @param {{ name: string, place: string }} t */
export const titleText = ({ name, place }) => (place ? `${name} · ${place}` : name);

/** A part of kind `power` that is a WireView (a meter on a card's cable), not a power supply. @param {SensorPart} p */
export const isWireView = (p) => p.kind === 'power'
  && ((Array.isArray(p.sources) && p.sources.includes('WireView')) || (Array.isArray(p.groups) && p.groups.some((g) => g?.source === 'WireView')));

/**
 * A power figure counted in what the PC draws: its part, the reading, the
 * history name that keeps it and its value now (null: none now).
 * @typedef {{ part: string, id: string, history: string, value: number | null }} PowerTerm
 */

/**
 * What the PC draws, as far as its parts tell. A power supply that reports its
 * output (a part of kind `power` that isn't a WireView, with a `power` figure)
 * gives the total (`by: 'psu'`; two or more: their sum). Otherwise the total is
 * the sum of the processor's power and each graphics card's headline power
 * (`by: 'parts'`): one figure per card, so a card measured by several sources
 * counts once, and a WireView is never added on top (placed, it is its card's
 * headline; on its own, it measures a card that is already counted). The
 * cards and the processor are there in both cases, for their own figures.
 * `others`: a power supply's other key figures (current, voltage). null when
 * nothing reports power now.
 * @param {SensorPart[]} parts @param {Map<string, Reading>} byId
 * @returns {{ by: 'psu' | 'parts', total: number | null, psus: SensorPart[], psu: PowerTerm[], cards: PowerTerm[], cpu: PowerTerm[],
 *   others: { role: string, id: string, history: string, value: number }[] } | null}
 */
export function powerDraw(parts, byId) {
  const value = (/** @type {string} */ id) => {
    const v = byId.get(id)?.value;
    return typeof v === 'number' && Number.isFinite(v) ? v : null;
  };
  const terms = (/** @type {SensorPart[]} */ list) => list.flatMap((p) => {
    const f = (Array.isArray(p.figures) ? p.figures : []).find((x) => x.role === 'power' && byId.has(x.id));
    return f ? [{ part: p.key, id: f.id, history: f.history, value: value(f.id) }] : [];
  });
  const usable = parts.filter((p) => !p.integrated && !p.unplaced);
  const psus = usable.filter((p) => p.kind === 'power' && !isWireView(p) && terms([p]).length);
  const psu = terms(psus);
  const cards = terms(usable.filter((p) => p.kind === 'graphics_card'));
  const cpu = terms(usable.filter((p) => p.kind === 'processor'));
  /** @param {PowerTerm[]} list */
  const sum = (list) => list.reduce((/** @type {number | null} */ a, x) => (x.value === null ? a : (a ?? 0) + x.value), null);
  const by = psu.some((x) => x.value !== null) ? 'psu' : 'parts';
  const total = by === 'psu' ? sum(psu) : sum([...cards, ...cpu]);
  if (total === null) return null;
  const others = psus.flatMap((p) => (Array.isArray(p.figures) ? p.figures : [])
    .filter((f) => f.role !== 'power')
    .flatMap((f) => { const v = value(f.id); return v === null ? [] : [{ role: f.role, id: f.id, history: f.history, value: v }]; }));
  return { by, total, psus: by === 'psu' ? psus : [], psu: by === 'psu' ? psu : [], cards, cpu, others: by === 'psu' ? others : [] };
}

/** Graphics cards first in the order the user chose (the service's order is that already). @param {SensorPart[]} parts */
export const graphicsCards = (parts) => parts.filter((p) => p.kind === 'graphics_card' && !p.integrated && typeof p.pci === 'string');

/**
 * A graphics card's own items for its menu: where it sits, Rename… and First
 * (with two or more cards).
 * @param {SensorPart} p @param {SensorPart[]} parts
 * @param {{ rename: () => void, first: () => void }} run
 * @returns {import('../kit/menu.js').MenuItem[]}
 */
export function cardItems(p, parts, run) {
  if (p.kind !== 'graphics_card' || typeof p.pci !== 'string') return [];
  const cards = graphicsCards(parts);
  /** @type {import('../kit/menu.js').MenuItem[]} */
  const items = [{ group: cardWhere(p) }, { label: t('rename'), icon: 'edit', run: run.rename }];
  if (cards.length > 1 && !p.integrated) items.push({ label: t('first'), checked: cards[0]?.key === p.key, run: run.first });
  return items;
}

/**
 * What a source group's "Belongs to" menu offers: as Candela decides (the part
 * the rules give it), on its own, and the parts of its kind the service lists
 * (`targets`; each other part from an older service); the one it is in checked.
 * @param {import('../state.js').PartGroup} group
 * @param {SensorPart[]} parts
 * @param {(part: string | null) => void} choose  `null`: as Candela decides.
 * @param {boolean} [named]  Names the group in the heading (a menu with several groups).
 * @returns {import('../kit/menu.js').MenuItem[]}
 */
export function belongsToItems(group, parts, choose, named = false) {
  const nameOf = (/** @type {string} */ key) => { const p = parts.find((x) => x.key === key); return p ? titleText(partTitle(p, parts)) : key; };
  const chosen = group.chosen ?? null;
  /** @type {import('../kit/menu.js').MenuItem[]} */
  const items = [
    { group: named ? t('belongsToOf', { source: originName(group.source), hardware: group.hardware }) : t('belongsTo') },
    { label: t('auto', { part: nameOf(group.auto) }), checked: chosen === null, radio: true, disabled: !group.movable, run: () => choose(null) },
    { label: t('own'), checked: chosen === OWN, radio: true, disabled: !group.movable, run: () => choose(OWN) },
  ];
  const targets = Array.isArray(group.targets) ? group.targets : null;
  const list = targets
    ? targets.map((k) => parts.find((p) => p.key === k)).filter((p) => !!p)
    : parts.filter((p) => p.key !== group.auto && p.kind !== 'calculated' && !p.key.startsWith('src:'));
  for (const p of /** @type {SensorPart[]} */ (list)) {
    items.push({ label: titleText(partTitle(p, parts)), checked: chosen === p.key, radio: true, disabled: !group.movable, run: () => choose(p.key) });
  }
  return items;
}

/** Common values worked out from a reading, never its own value (is_worked_out in crates/candela-sensors/src/aliases.rs). */
const WORKED_OUT = new Set(['disk.temp_load', 'disk.fault', 'wireview.fault', 'wireview.imbalance']);

/**
 * The history name that keeps each reading, among those logged: a friendly
 * signal made of that reading alone (`gpu.temp`), or its own `sensor:<id>`.
 * @param {{ name: string, logged?: boolean, from?: string[] }[]} catalogue  `GET /api/history/readings`.
 * @returns {Map<string, string>} reading id → history name
 */
export function loggedNames(catalogue) {
  /** @type {Map<string, string>} */
  const out = new Map();
  for (const e of catalogue) {
    if (!e || !e.logged || typeof e.name !== 'string') continue;
    if (e.name.startsWith('sensor:')) out.set(e.name.slice(7), e.name);
  }
  for (const e of catalogue) {
    if (!e || !e.logged || typeof e.name !== 'string' || e.name.startsWith('sensor:') || WORKED_OUT.has(e.name)) continue;
    if (Array.isArray(e.from) && e.from.length === 1 && typeof e.from[0] === 'string' && !out.has(e.from[0])) out.set(e.from[0], e.name);
  }
  return out;
}

/**
 * The parts that are a drive Candela asks itself (`drive/…`) and that have no
 * temperature from any source.
 * @param {Reading[]} readings @param {(r: Reading) => ReadingPart} partOf
 * @returns {Set<string>} their keys
 */
export function givesNoTemperature(readings, partOf) {
  const out = new Set(readings.filter((r) => /^drive\/[^/]+\/(read|write)$/.test(r.id)).map((r) => partOf(r).key));
  for (const r of readings) if (r.kind === 'temperature') out.delete(partOf(r).key);
  return out;
}

/** Alike readings of one kind (same name but a number) fold into a summary row from this many on. */
export const SET_MIN = 8;
/** A connector's pins fold from this many on (a 12V-2x6 has six). */
const PIN_SET_MIN = 4;
/** Stands for a number in a label's pattern. */
const NUM = '\u0001';

/**
 * Alike readings of one kind from one source on one part ("CPU #0" to "CPU #15").
 * @typedef {{ key: string, label: string, ids: string[] }} ReadingSet
 */

/**
 * The name of alike readings from the first and the last: the number that
 * differs between them as a range ("CPU #0–15", "12V pin 1–6 current").
 * @param {string} first @param {string} last
 */
export function setLabel(first, last) {
  const a = first.split(/(\d+)/);
  const b = last.split(/(\d+)/);
  if (a.length !== b.length) return `${first} – ${last}`;
  const differ = a.map((x, i) => (x !== b[i] ? i : -1)).filter((i) => i >= 0);
  if (differ.length !== 1 || differ[0] % 2 === 0) return `${first} – ${last}`;
  const at = differ[0];
  return a.map((x, i) => (i === at ? `${x}–${b[i]}` : x)).join('');
}

/**
 * The summary rows of readings in order: in each part's source group and
 * kind, readings whose names differ only by numbers, SET_MIN or more of them
 * (PIN_SET_MIN for a connector's pins).
 * @param {Reading[]} order @param {(r: Reading) => ReadingPart} partOf
 */
export function readingSets(order, partOf) {
  /** @type {Map<string, { pattern: string, members: Reading[] }>} */
  const buckets = new Map();
  for (const r of order) {
    const label = String(r.label);
    if (!/\d/.test(label)) continue;
    const pattern = label.replace(/\d+/g, NUM);
    const p = partOf(r);
    const key = `${p.key}\u0000${p.group}\u0000${r.kind}\u0000${pattern}\u0000${r.unit}`;
    const b = buckets.get(key);
    if (b) b.members.push(r); else buckets.set(key, { pattern, members: [r] });
  }
  /** @type {Map<string, ReadingSet>} */
  const sets = new Map();
  /** @type {Map<string, string>} */
  const setOf = new Map();
  for (const { pattern, members } of buckets.values()) {
    if (members.length < (/pin/i.test(pattern) ? PIN_SET_MIN : SET_MIN)) continue;
    const first = members[0];
    const p = partOf(first);
    const key = `set:${p.key}/${p.group}/${first.kind}/${pattern.replaceAll(NUM, '#')}`;
    sets.set(key, { key, label: setLabel(String(first.label), String(members[members.length - 1].label)), ids: members.map((r) => r.id) });
    for (const r of members) setOf.set(r.id, key);
  }
  return { sets, setOf };
}
