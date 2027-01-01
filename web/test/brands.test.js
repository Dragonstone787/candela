// The Modules page's brands and "This PC" (js/lib/brands.js): every module the
// service has is under a tile, whatever its vendor is, and every device or
// module is on This PC once.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { ANY, brandList, BRANDS_BY_ID, brandsOf, devicesOf, features, isWaiting, modelCount, OWN, pageOf, shortName, slugOf, thisPc } from '../js/lib/brands.js';

const read = (/** @type {string} */ p) => readFileSync(new URL(`../../crates/${p}`, import.meta.url), 'utf8');

/** A module as `GET /api/modules` gives it. @param {Record<string, any>} m @returns {any} */
const mod = (m) => ({ kind: 'lighting', category: 'Lighting', installed: false, found: 0, connected: [], devices: [], ...m });

/**
 * The modules of the service by name and vendor: the drivers'
 * (candela-drivers' descriptors), the ones written in modules.rs, and the
 * Virtual cable. Ids that are a constant of the driver are read as its path.
 */
function realModules() {
  const drivers = [...read('candela-drivers/src/descriptors.rs').matchAll(/\bid:\s*("?[\w:]+"?),\s*name:\s*"([^"]+)",\s*vendor:\s*"([^"]*)"/g)];
  const own = [...read('candela-daemon/src/modules.rs').matchAll(/\bid:\s*("?[\w:]+"?),\s*name:\s*"([^"]+)",\s*vendor:\s*"([^"]*)"/g)];
  assert.ok(drivers.length > 40, `${drivers.length} drivers read from descriptors.rs`);
  assert.ok(own.length >= 6, `${own.length} modules read from modules.rs`);
  const vendor = /"vendor":\s*"([^"]+)"/.exec(read('candela-daemon/src/virtual_cable.rs'))?.[1];
  assert.ok(vendor, 'the Virtual cable\'s vendor read');
  const id = (/** @type {string} */ s) => (s.startsWith('"') ? s.slice(1, -1) : s.replace(/::DRIVER$/, '').split('::').at(-1) ?? s);
  return [...drivers, ...own].map(([, i, name, v]) => mod({ id: id(i), name, vendor: v })).concat(mod({ id: 'virtual_cable', kind: 'external', name: 'Virtual cable', vendor }));
}

test('every module of the service is under a brand, with a name there', () => {
  const all = realModules();
  // No vendor field was missed by the reading above.
  const written = (read('candela-drivers/src/descriptors.rs').match(/^\s+vendor:\s*"/gm) ?? []).length;
  assert.ok(all.length >= written, `${written} vendors in descriptors.rs, ${all.length} modules read`);
  const brands = brandList(all);
  for (const m of all) {
    const under = brands.filter((b) => b.modules.includes(m));
    assert.deepEqual(under.map((b) => b.name).sort(), [...brandsOf(m)].sort(), m.id);
    assert.ok(under.length >= 1, `${m.id} is under a tile`);
    for (const b of under) assert.ok(shortName(m, b.name).trim(), m.id);
  }
  assert.equal(new Set(brands.map((b) => b.slug)).size, brands.length, 'every brand has an address of its own');
  assert.ok(!brands.some((b) => /any maker/i.test(b.name)), 'no vendor field’s "Any maker" as a brand');
  assert.deepEqual(brands.slice(-2).map((b) => b.name), [ANY, OWN], 'any brand and Candela’s own last');
});

test('the brands written by module id are of modules the service has', () => {
  const src = read('candela-drivers/src/descriptors.rs') + read('candela-daemon/src/modules.rs') + read('candela-daemon/src/virtual_cable.rs');
  for (const id of Object.keys(BRANDS_BY_ID)) assert.match(src, new RegExp(`\\b${id}\\b`), id);
});

test('a brand or module the table does not know keeps its vendor as given', () => {
  const odd = mod({ id: 'new_thing', name: 'Zyx Glow bar', vendor: 'Zyx & Söhne', kind: 'hologram' });
  assert.deepEqual(brandsOf(odd), ['Zyx & Söhne']);
  assert.equal(slugOf('Zyx & Söhne'), 'zyx-sohne');
  assert.equal(shortName(odd), 'Zyx Glow bar');
  assert.deepEqual(brandList([odd]).map((b) => [b.name, b.modules.length]), [['Zyx & Söhne', 1]]);
  for (const vendor of ['', undefined, null, 'Any maker', ' , ']) assert.deepEqual(brandsOf(mod({ id: 'x', vendor })), [ANY], String(vendor));
  assert.deepEqual(brandsOf(mod({ id: 'toString', vendor: 'V' })), ['V'], 'no inherited names');
  assert.equal(slugOf('***'), 'other');
  assert.equal(shortName(mod({ id: 'nameless', name: '', vendor: 'V' })), 'nameless');
});

test('a module of several brands is under each, with that brand’s devices', () => {
  const ram = mod({ id: 'ene_dram', name: 'ENE memory', vendor: 'G.Skill, TeamGroup', devices: [
    { name: 'Trident', vendor: 'G.Skill' }, { name: 'Delta', vendor: 'TeamGroup' }, { name: 'Other', vendor: 'Nobody' },
  ] });
  assert.deepEqual(brandsOf(ram), ['G.Skill', 'TeamGroup']);
  assert.deepEqual(devicesOf(ram, 'G.Skill').map((d) => d.name), ['Trident', 'Other'], 'a device of neither counts once, with the first');
  assert.deepEqual(devicesOf(ram, 'TeamGroup').map((d) => d.name), ['Delta']);
  const laptops = mod({ id: 'alienfx', name: 'Alienware lighting', vendor: 'Alienware / Dell', devices: [{ name: 'AW-ELC', vendor: 'Alienware / Dell' }, { name: '17 R4', vendor: 'Alienware' }] });
  assert.deepEqual(brandsOf(laptops), ['Alienware', 'Dell']);
  assert.deepEqual(devicesOf(laptops, 'Alienware').map((d) => d.name), ['AW-ELC', '17 R4']);
  assert.deepEqual(devicesOf(laptops, 'Dell').map((d) => d.name), ['AW-ELC'], 'a device sold under both brands is under each');
  assert.deepEqual(brandList([ram]).map((b) => b.devices), [2, 1]);
});

test('the brand is cut from a name only where the rest still names it', () => {
  const name = (/** @type {string} */ n, /** @type {string} */ v) => shortName(mod({ id: 'x', name: n, vendor: v }));
  assert.equal(name('Lian Li Uni Hub', 'Lian Li'), 'Uni Hub');
  assert.equal(name('Corsair keyboards, mice and headsets', 'Corsair'), 'Keyboards, mice and headsets');
  assert.equal(name('Corsair iCUE LINK', 'Corsair'), 'iCUE LINK');
  assert.equal(name('Keychron (QMK and VIA)', 'Keychron'), 'Keychron (QMK and VIA)');
  assert.equal(name('ROCCAT and Turtle Beach keyboards', 'ROCCAT'), 'ROCCAT and Turtle Beach keyboards');
  assert.equal(name('Corsairs', 'Corsair'), 'Corsairs');
});

test('the brands with something here first; a brand counts what waits', () => {
  const list = brandList([
    mod({ id: 'a', name: 'Alpha one', vendor: 'Alpha' }),
    mod({ id: 'z', name: 'Zeta hub', vendor: 'Zeta', found: 1 }),
    mod({ id: 'z2', name: 'Zeta Aio', vendor: 'Zeta', installed: true }),
    mod({ id: 'q', name: 'Anything', vendor: 'Any maker', installed: true, connected: [{ id: '1', name: 'Q' }] }),
  ]);
  assert.deepEqual(list.map((b) => [b.name, b.here, b.waiting, b.on]), [['Zeta', true, 1, 1], ['Alpha', false, 0, 0], [ANY, true, 0, 1]]);
  assert.deepEqual(list[0].modules.map((m) => m.id), ['z', 'z2']);
});

test('This PC: what waits, then in use, then on with nothing connected; each once', () => {
  const modules = [
    mod({ id: 'use', name: 'In use', installed: true, connected: [{ id: 'd1', name: 'Hub' }, { id: 'd2', name: 'Hub' }] }),
    mod({ id: 'wait', name: 'Waiting', found: 1 }),
    mod({ id: 'both', name: 'Both', found: 1 }),
    mod({ id: 'idle', name: 'Idle', installed: true }),
    mod({ id: 'micfx', kind: 'mic_effect', name: 'Audio effects', installed: true }),
    mod({ id: 'cable', kind: 'external', name: 'Cable', installed: true, found: 1, external: { state: 'incomplete' } }),
    mod({ id: 'no_cable', kind: 'external', name: 'No cable' }),
    mod({ id: 'off', name: 'Off' }),
  ];
  const found = [
    { module: 'both', name: 'Keyboard', vendor: 'V', count: 2, state: 'not_installed', device: null },
    { module: 'gone', name: 'Orphan', vendor: 'V', state: 'some_new_state' },
  ];
  const cells = thisPc(modules, found);
  assert.deepEqual(cells.map((c) => [c.name, c.state, c.idle]), [
    ['Keyboard', 'off', false], ['Waiting', 'off', false], ['Orphan', 'not_open', false], ['Cable', 'incomplete', false],
    ['Hub', 'in_use', false], ['Hub', 'in_use', false], ['Audio effects', 'on', false], ['Idle', 'on', true],
  ]);
  assert.equal(new Set(cells.map((c) => c.key)).size, cells.length);
  assert.equal(cells[0].count, 2);
  assert.equal(cells.find((c) => c.name === 'Orphan')?.module, null, 'found for a module the list lacks: still shown');
  assert.equal(isWaiting(modules[6]), false);
});

test('the features: what drives no hardware, by kind and then by name, whether on or off', () => {
  const list = features([
    mod({ id: 'capture', kind: 'tool', name: 'Device capture', category: 'Tools', installed: true }),
    mod({ id: 'odd', kind: 'tool', name: 'A new one', category: 'Something new' }),
    mod({ id: 'gpu', kind: 'lighting', name: 'Card', category: 'Graphics cards' }),
    mod({ id: 'wt', kind: 'game', name: 'War Thunder', category: 'Games' }),
    mod({ id: 'ed', kind: 'game', name: 'Elite Dangerous', category: 'Games', installed: true }),
  ], ['Games', 'Tools']);
  assert.deepEqual(list.map((m) => m.id), ['ed', 'wt', 'capture', 'odd']);
});

test('a module has a page to open only while it is on', () => {
  assert.equal(pageOf(mod({ id: 'war_thunder', kind: 'game' })), null);
  assert.equal(pageOf(mod({ id: 'war_thunder', kind: 'game', installed: true })), '#/games/wt');
});

test('a tile counts models: the cable and the receiver of one mouse are one, a block of ids of one controller one; a whole family is many', () => {
  const thermaltake = mod({ id: 'tt', name: 'Thermaltake', vendor: 'Thermaltake', devices: [
    ...Array.from({ length: 16 }, (_, i) => ({ name: 'Riing controller', vendor: 'Thermaltake', vid: '264a', pid: (0x1f41 + i).toString(16) })),
    { name: 'Level 20 RS (receiver)', vendor: 'Thermaltake', vid: '264a', pid: '3001' }, { name: 'Level 20 RS (wired)', vendor: 'Thermaltake', vid: '264a', pid: '3002' },
  ] });
  const keychron = mod({ id: 'kq', name: 'Keychron (QMK)', vendor: 'Keychron', devices: [{ name: 'Keychron keyboard (QMK)', vendor: 'Keychron', vid: '3434', pid: null }] });
  const [k, t] = brandList([thermaltake, keychron]);
  assert.deepEqual([k.name, k.many], ['Keychron', true]);
  assert.deepEqual([t.name, t.devices, t.many], ['Thermaltake', 2, false]);
  assert.deepEqual(modelCount([{ name: 'VIA or Vial keyboard', vendor: 'Any maker', vid: null, pid: null }]), { n: 1, many: true });
});
