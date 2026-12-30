// The list of devices on the front page, made from what the program itself says about its drivers (recorded for the
// demo in web/demo/data/modules.json), with the limits a model has. The limits are written down here by hand, from the
// drivers: how often a device can be told a colour (`Capabilities::live`), whether it takes colours that stand still
// only (`Capabilities::still`), how many colours it can show. A rule that fits no model stops the build.
import fs from 'node:fs';

const STILL = 'Still colours only', OWN = 'Still colours or its own effects', ONE = 'One colour', PART = 'One colour per part', AIR = '10 changes a second wirelessly';
const a = (n) => (n === 1 ? '1 change a second' : `${n} changes a second`), upTo = (n) => `Up to ${n} changes a second`;

/** Driver, the models meant (all of the driver's when left out), what limits them. The first rule that fits counts. */
const LIMITS = [
  // fans and coolers
  ['lianli_tl_fan', null, 'One colour per fan', a(1)],
  ['lianli_galahad2_trinity', null, a(1)],
  ['lianli_aio', /Galahad/, 'Pump and fans one colour each', a(1)],
  ['lianli_wireless', null, 'Live effects 5 times a second'],
  // The SL-INF hub: what a full one reached on a real PC (6.6). The others: from the pauses between their reports.
  ['lianli_uni_hub_slinf', null, 'About 7 changes a second with four ports'],
  ['lianli_uni_hub', /SL/, 'Up to 6 changes a second with four ports'],
  ['lianli_uni_hub', /AL/, 'Up to 3 changes a second with four ports'],
  ['lianli_strimer_plus', null, a(1)],
  ['asetek', /Hydro (?!H80i PRO)/, ONE, STILL],
  ['nzxt', /2024 Elite/, a(1), 'not while its screen moves'],
  ['nzxt', /Kraken [XZM]\d/, upTo(10)],
  ['thermaltake', /controller|fan box/, '20 changes a second, shared by its fans'],
  ['cooler_master', /MP750/, ONE, STILL],
  ['cooler_master', /MK750|SK6[35]0/, 'One colour unless European'],
  // boards, desktops and laptops
  ['msi_mystic_light', /X570 (GAMING P|GODLIKE|ACE|CREATION|TOMAHAWK)|A620M-B/, 'One colour per header', upTo(10)],
  ['hp_omen_30l', null, PART, STILL],
  ['hp_omen_laptop', null, 'Four zones', STILL],
  ['aorus_laptop', null, ONE, STILL],
  ['ite_laptop', /Light bar/, STILL],
  ['ite_laptop', /829x/, upTo(10)],
  ['asus_laptop_keyboard', /keyboard/, 'Some models one colour, 2 changes a second'],
  ['alienfx', /AW-ELC/, a(1)],
  ['alienfx', null, upTo(10)],
  // keyboards, mice, headsets, game controllers
  ['ducky', /One 2/, STILL],
  ['das_keyboard', null, upTo(10)],
  ['creative_g6', null, ONE, STILL],
  ['roccat', /Kone XTD/, a(4)],
  ['asus_rog_keyboard', /Wireless|Omni/, AIR],
  ['steelseries', /^(Aerox|Prime|Rival).*receiver|^Rival 3 Wireless/, AIR],
  ['razer', /^Kraken (7\.1|Tournament|Ultimate)/, upTo(10)],
  ['logitech_x56', null, 'One colour each for stick and throttle'],
  ['logitech_wheel', null, 'Rev lights on or off, fixed colours'],
  ['virpil_vpc', null, '64 colours'],
  // graphics cards
  ['asus_ene_gpu', null, upTo(10)],
  ['asus_aura_gpu', null, ONE, upTo(10)],
  ['gigabyte_gpu', /RTX 50|RX 90/, PART, '1 or 2 changes a second'],
  ['gigabyte_gpu', null, PART, upTo(10)],
  ['evga_gpu', /RTX 20|GTX 1080 Ti/, PART, STILL],
  ['evga_gpu', /GTX 10/, PART, 'some models still colours only'],
  ['evga_gpu', /RTX 30/, PART, upTo(10)],
  ['galax_gpu', /RTX [23]0/, ONE, STILL],
  ['galax_gpu', null, ONE, upTo(10)],
  ['palit_gpu', /GTX 10/, ONE, STILL],
  ['palit_gpu', null, ONE, 'some models still colours only'],
  ['asrock_gpu', null, 'Linux only', PART, 'flashes at changes'],
  ['pny_gpu', null, OWN],
  ['powercolor_gpu', null, ONE, OWN],
  ['msi_gpu', /RTX 40/, ONE, STILL],
  ['msi_gpu', /RTX 50/, ONE, OWN],
  ['msi_gpu', null, ONE, upTo(10)],
  ['colorful_gpu', /2070/, OWN],
  ['colorful_gpu', null, 'Some models one colour', upTo(10)],
  ['zotac_gpu', null, ONE, OWN],
  ['sapphire_gpu', null, ONE, STILL],
  ['nvidia_illumination', null, PART, upTo(10)],
  // memory
  ['dram_lighting', /^FURY/, STILL],
  ['dram_lighting', null, upTo(10)],
  ['corsair_dram', null, upTo(10)],
  // screens
  ['asus_rog_lcd', null, 'Moving pictures 4 times a second'],
  ['corsair_lcd', null, 'Moving pictures 10 times a second'],
  ['msi_monitor', null, upTo(10)],
  ['steelseries_base_screen', null, 'One colour without greys'],
  ['deepcool_digital', null, 'Numbers only, no pictures'],
  ['thermalright_digital', null, 'Numbers only, no pictures'],
];
const DARK = 'Not driven', PLUGS = / \((?:wired|wireless|cable|receiver|USB cable|optical|SpeedNova receiver|Xbox receiver|second id)\)$/;

/** What a model does. Two drivers name what any of theirs can do for all of them: the headset part is taken from the others here. */
const works = (driver, d) => {
  if (driver === 'steelseries') return /Arctis/.test(d.name) ? ['Headset settings', 'Battery'] : d.features.filter((f) => f !== 'Headset settings');
  return driver === 'corsair_peripherals' && !/Virtuoso|Void|HS\d/.test(d.name) ? d.features.filter((f) => f !== 'Headset settings') : d.features;
};

/** Every model once: [brand, name, kind, what works, tested, limits], with the texts in lists of their own. */
export function devices(modules) {
  const lists = { kinds: [], does: [], limits: [] }, at = (list, x) => { const k = lists[list].indexOf(x); return k < 0 ? lists[list].push(x) - 1 : k; };
  const rows = new Map(), used = new Set();
  for (const m of modules) for (const d of m.devices || []) {
    const brand = d.vendor === 'Any maker' ? '' : d.vendor, dark = d.features[0] === DARK;
    const name = d.name.trim().replace(PLUGS, '').replace(/, still colours$/, ''), key = (brand + '|' + name).toLowerCase();
    const rule = dark ? -1 : LIMITS.findIndex(([id, models]) => id === m.id && (!models || models.test(d.name)));
    if (rule >= 0) used.add(rule);
    const limits = rule < 0 ? [] : LIMITS[rule].slice(2), row = rows.get(key);
    // The same model behind another plug or on another controller: once, with all it can do there.
    if (row) { if (dark) continue; if (row.dark) { row.does = []; row.dark = false; } row.does = [...new Set([...row.does, ...works(m.id, d)])]; row.tested ||= d.tested; if (!row.limits.length) row.limits = limits; continue; }
    rows.set(key, { brand, name, kind: m.category, does: [...works(m.id, d)], tested: d.tested, limits, dark });
  }
  const unused = LIMITS.filter((_, i) => !used.has(i));
  if (unused.length) throw new Error('site/devices.mjs: no model fits ' + unused.map((r) => `${r[0]} ${r[1] || ''}`).join(', '));
  const text = (l) => l.map((t, i) => (i && /^[A-Z][a-z]/.test(t) && !/^Linux/.test(t) ? t[0].toLowerCase() + t.slice(1) : t)).join(', ');
  return { ...lists, rows: [...rows.values()].map((r) => [r.brand, r.name, at('kinds', r.kind), r.does.map((f) => at('does', f)), r.tested ? 1 : 0, r.limits.length ? at('limits', text(r.limits)) : -1]) };
}
export const modulesOf = (file) => { const find = (o) => { if (!o || typeof o !== 'object') return null; if (Array.isArray(o.modules)) return o.modules; for (const v of Object.values(o)) { const r = find(v); if (r) return r; } return null; }; return find(JSON.parse(fs.readFileSync(file, 'utf8'))); };
