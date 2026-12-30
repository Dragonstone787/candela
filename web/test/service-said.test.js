// The texts of the service the website looks up by their English in the areas
// `catalogue` (modules), `guides` (how a game is set up) and `system` (drivers,
// installs, other lighting programs): each one the service has is in words, so a new
// one isn't left in English unnoticed. The texts are read from the Rust sources by the
// function they stand in; the modules from the demo's recorded answer, which a test of
// the service (web/tests/modules.rs) holds against the service itself.
import { afterEach, beforeEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { setLanguage } from '../js/lib/i18n.js';
import { brandsOf, shortName } from '../js/lib/brands.js';
import { describeTemplate } from '../js/lib/adapters.js';
import { guideText } from '../js/lib/guide-words.js';
import { connectionName, featureName, moduleAbout, moduleName } from '../js/lib/module-words.js';
import { missingText, originName } from '../js/lib/reading-names.js';
import { systemPart, systemSaid } from '../js/lib/system-words.js';
import catalogueDe from '../js/i18n/de/catalogue.js';
import guidesDe from '../js/i18n/de/guides.js';
import readingsDe from '../js/i18n/de/readings.js';
import systemDe from '../js/i18n/de/system.js';
import systemEs from '../js/i18n/es/system.js';
import systemFr from '../js/i18n/fr/system.js';
import systemPt from '../js/i18n/pt-BR/system.js';
import { items, read, shipped, tokens } from './rust-source.js';

const AREAS = { ...catalogueDe, ...guidesDe, ...readingsDe, ...systemDe };

// A language in which every known text shows that it is: «Lighting». (An `about` goes by
// the module's id: «corsair_xc7».) That the four languages have the same keys and
// placeholders is i18n-catalogs.test.js's.
beforeEach(() => setLanguage('de', Object.fromEntries(Object.entries(AREAS).map(([scope, words]) => [scope, Object.fromEntries(Object.keys(words).map((text) => [text, `«${text}»`]))]))));
afterEach(() => setLanguage('en'));

/** Whether a text is in words, each sentence of it. @param {string} text */
const marked = (text) => /^«[^]*»$/.test(text) && !/(^|» )[^«» ]/.test(text.replace(/«(?:[^«»]|«[^«»]*»)*»/g, '«»'));
/** @param {string} path */
const data = (path) => JSON.parse(readFileSync(new URL(path, import.meta.url), 'utf8'));

/** @type {any[]} */
const modules = data('../demo/data/modules.json').modules;

/** Names of modules that are only a maker's and a product's. */
const PRODUCTS = ['Corsair Lighting Node', 'Corsair Commander Core', 'Corsair iCUE LINK', 'Razer PWM PC Fan Controller', 'Lian Li UNI HUB (SL-INF)', 'Lian Li UNI HUB (SL, AL, SL V2, AL V2)', 'Lian Li Galahad II Trinity', 'Lian Li Strimer Plus',
  'Lian Li Edge Hub Advanced', 'Lian Li L-Wireless', 'Elgato Wave', 'AMD Wraith Prism', 'ASUS Aura (USB)', 'MSI Mystic Light (USB)', 'Gigabyte RGB Fusion 2.0 (USB)', 'ASRock Polychrome (USB)', 'Logitech G (HID++)', 'SteelSeries', 'Creative Sound BlasterX G6',
  'HID LampArray (Dynamic Lighting)', 'ID-COOLING FX LCD', 'Turing Smart Screens', 'War Thunder', 'WireView Pro II', 'Elgato Wave Link', 'Wave Link'];

test('every module’s name is in words, whole and as its brand’s page shortens it, or is a product’s own', () => {
  assert.ok(modules.length > 100);
  const names = new Set(modules.flatMap((m) => [m.name, ...brandsOf(m).map((brand) => shortName({ ...m, name: m.name }, brand))]));
  const lacking = [...names].filter((name) => !name.startsWith('«') && moduleName(name) === name && !PRODUCTS.some((p) => p === name || p.endsWith(` ${name}`)));
  assert.deepEqual(lacking, []);
});

test('no name, connection or feature is translated that no module has', () => {
  const plain = (/** @type {string} */ text) => text.replace(/^«|»$/g, '');
  const names = new Set(modules.flatMap((m) => [m.name, ...brandsOf(m).map((brand) => plain(shortName(m, brand)))]));
  assert.deepEqual(Object.keys(catalogueDe['catalogue.names']).filter((name) => !names.has(name)), []);
  assert.deepEqual(Object.keys(catalogueDe['catalogue.about']).filter((id) => !modules.some((m) => m.id === id)), []);
});

test('how the devices are connected and what Candela can do with them is in words', () => {
  const devices = modules.flatMap((m) => m.devices ?? []);
  const lacking = (/** @type {string[]} */ texts, /** @type {(t: string) => string} */ say) => [...new Set(texts)].filter((x) => x && say(x) === x);
  assert.deepEqual(lacking(devices.map((d) => d.connection), connectionName).filter((x) => !['USB', 'I²C', 'SMBus'].includes(x)), []);
  assert.deepEqual(lacking(devices.flatMap((d) => d.features ?? []), featureName), []);
});

test('what each module does is in words, and those say what the English says today', () => {
  assert.deepEqual(modules.filter((m) => moduleAbout(m) === m.about).map((m) => m.id), []);
  // The descriptions go by the module's id: a changed English one would leave the others
  // saying the old thing. This keeps what they were translated from.
  const now = Object.fromEntries(modules.map((m) => [m.id, createHash('sha256').update(m.about).digest('hex').slice(0, 12)]));
  const file = './fixtures/module-abouts.json';
  const was = data(file);
  const changed = Object.keys({ ...was, ...now }).filter((id) => was[id] !== now[id]);
  assert.deepEqual(changed, [], `The English description of these modules changed. Say the same in js/i18n/*/catalogue.js, then put this into test/${file.slice(2)}:\n${changed.map((id) => `  "${id}": "${now[id]}",`).join('\n')}`);
});

test('how each built-in game is set up is in words', () => {
  const texts = tokens(read('candela-games/src/templates.rs')).flatMap((x) => (x.str && x.str.includes('description') ? [...x.str.matchAll(/"description"\s*:\s*("(?:[^"\\]|\\.)*")/g)].map((m) => JSON.parse(m[1])) : []));
  const recorded = data('../demo/data/adapters-templates.json').templates.map((/** @type {any} */ d) => d.description);
  assert.ok(recorded.length >= 12);
  const intros = new Set([...texts.filter((x) => x.length > 200), ...recorded].map((x) => describeTemplate(x).intro));
  assert.deepEqual([...intros].filter((x) => guideText(x) === x), []);
  assert.deepEqual(Object.keys(guidesDe['guides.steps']).filter((x) => !intros.has(x)), []);
});

/* ─── This PC ─── */

/** The texts in the functions and tables `names` of a source file of the daemon. @param {string} file @param {string[]} names */
function textsIn(file, names) {
  const all = items(shipped(tokens(read(`candela-daemon/src/${file}`))));
  return names.flatMap((name) => {
    const own = all.filter((list) => list[1]?.t === name);
    assert.ok(own.length, `${file}: ${name}`);
    return own.flatMap((list) => list.flatMap((x) => (x.str !== undefined ? [x.str] : [])));
  });
}

/** A text of the source as the page gets it: a number of values, nothing for an ending that may be empty, else something. @param {string} text */
const filled = (text) => text.trim()
  .replace(/(?<=^(?:Reading|Running) .*)\(\{\}\)/, '(4 values)')
  .replace(/\{\} installer/, 'PawnIO\'s installer')
  .replace(/(?<=[\w.?])\{[^}]*\}/g, '')
  .replace(/\{[^}]*\}/g, '7');

/** Texts of those functions that aren't sentences for the page: names, ids, ends of a sentence put together. @param {string} text */
const isSentence = (text) => /[a-z]{2}.* .*[a-z]{2}/.test(text) && !/^ in \{|^ \(driver|^\{\w+\} \{\w+\}/.test(text);
/** With nothing where another of these sentences goes. @param {string} text */
const alone = (text) => text.replace(/ \{update_why\}$/, '');

test('what the service says of the drivers and programs is in words', () => {
  const texts = textsIn('system/deps.rs', ['pawnio', 'winusb', 'webview2', 'nvidia', 'amd', 'hwinfo', 'lhm', 'udev', 'i2c', 'pawnio_notice']).filter(isSentence)
    .filter((x) => !['Microsoft Edge WebView2 Runtime', 'AMD Software: Adrenalin Edition'].includes(x));
  assert.ok(texts.length > 60, String(texts.length));
  assert.deepEqual(texts.map((x) => filled(alone(x))).filter((x) => systemPart(x) === x && !marked(systemSaid(x)) && !marked(systemSaid(`${x}.`))), []);
  // The short words beside a name, and the links.
  const parts = [...tokens(read('candela-daemon/src/system/deps.rs')).flatMap((x, i, all) => (x.str && all[i - 2]?.t === 'link' ? [x.str] : [])), 'Driver', 'Runtime', 'Program', 'Setup', 'Not running', 'Not found', 'Off', 'Not set up'];
  assert.deepEqual(parts.filter((x) => systemPart(x) === x), ['pawnio.eu', 'L-Connect 3', 'Zadig', 'WebView2 Runtime', 'hwinfo.com', 'LibreHardwareMonitor']);
  // The WinUSB card's lines for each device, after its name: the driver it is on (`on(…, "WinUSB")`),
  // what to do (USB_FIXES), why an AXi's library isn't used (usbxpress/library.rs), and why a cooler
  // is left alone until the PC restarts (the words of `hung!` in asetek/mark.rs).
  const deps = tokens(read('candela-daemon/src/system/deps.rs'));
  const drivers = deps.flatMap((x, i, all) => (x.t === 'on' && all[i + 1]?.t === '(' && all[i + 3]?.t === ',' && all[i + 4]?.str ? [`NZXT Kraken: ${all[i + 4].str}.`] : []));
  assert.equal(drivers.length, 2, drivers.join());
  const fixes = textsIn('system/deps.rs', ['USB_FIXES']).map((fix) => `NZXT Kraken: ${fix}`);
  assert.equal(fixes.length, 5, fixes.join());
  const library = items(shipped(tokens(read('candela-drivers/src/usbxpress/library.rs')))).filter((list) => list[1]?.t === 'why')
    .flatMap((list) => list.flatMap((x) => (x.str !== undefined ? [`Corsair AX1600i: ${filled(x.str)}.`] : [])));
  assert.equal(library.length, 2, library.join());
  const mark = tokens(read('candela-drivers/src/asetek/mark.rs'));
  const hung = mark.find((x, i) => x.str !== undefined && mark.slice(i - 7, i).some((y) => y.t === 'hung'));
  assert.ok(hung, 'asetek/mark.rs: hung!');
  library.push(`Corsair Hydro H150i PRO: ${hung.str}.`);
  assert.deepEqual([...drivers, ...fixes, ...library].filter((x) => !marked(systemSaid(x))), []);
  // Several devices without a usable driver stand in one sentence, joined with "; ": each is said.
  const winusb = textsIn('system/deps.rs', ['winusb']);
  assert.ok(winusb.includes('; '), 'winusb() joins the devices otherwise');
  const missing = winusb.filter((x) => /^\{\} has /.test(x)).map(filled);
  assert.equal(missing.length, 2, missing.join());
  const joined = `${[...missing, ...library.map((x) => x.slice(0, -1))].join('; ')}.`;
  assert.deepEqual(systemSaid(joined).split('; ').filter((x) => !marked(x)), []);
});

test('what an install says, and how it ends, is in words', () => {
  const texts = [
    ...textsIn('system/install.rs', ['ELEVATED', 'winget', 'run_winget', 'outcome']),
    ...textsIn('system/official.rs', ['text', 'check_signer', 'trust', 'ended', 'downloading_text']),
    ...textsIn('system/official_win.rs', ['start', 'start_elevated', 'wait', 'check_rights']),
    ...textsIn('system/mod.rs', ['winget']),
    // Put together from pieces there.
    'Starting to install PawnIO…', 'PawnIO can\'t be installed from here.', 'winget is installing PawnIO… Windows may ask for permission.', 'Installed. Candela used winget.',
    'Installed. Candela used winget, because the direct way failed. The download failed: pawnio.eu answered HTTP 404.',
    'The download failed: pawnio.eu answered HTTP 404. winget couldn\'t install it either: The download failed: is this PC online? winget said: no.',
    'The download failed: pawnio.eu answered HTTP 404. Install it from its website instead.',
    'Installed with namazso\'s own installer 2.2.0, downloaded from GitHub. Restart Windows to finish.', 'Updated for this Windows account with Microsoft\'s own installer 1, downloaded from Microsoft.',
    'Checking the download: its size, its SHA-256 and Windows\' signature check.', 'Waiting for the Windows prompt: confirm it to install PawnIO. It may wait in the taskbar.', 'Installing PawnIO…',
  ].filter(isSentence).map(filled);
  assert.ok(texts.length > 70, String(texts.length));
  // (The last is the API's; the rights of a folder that can't be read stay Windows' own.)
  assert.deepEqual(texts.filter((x) => !marked(systemSaid(x)) && !/^installing is possible on Windows only|^Windows couldn't check the folder/i.test(x)), []);
});

test('what other lighting programs control, and what Candela did about them, is in words', () => {
  const vendors = tokens(read('candela-daemon/src/vendors.rs'));
  // The constants that are one text (`const NAME: &str = "…";`), for a `devices:` that names one.
  const constants = new Map(items(vendors).flatMap((list) => {
    const value = list.slice(list.findIndex((x) => x.t === '=') + 1).filter((x) => x.t !== ';');
    return list[0]?.t === 'const' && value.length === 1 && value[0].str !== undefined ? [[list[1].t, String(value[0].str)]] : [];
  }));
  const devices = vendors.flatMap((x, i, all) => {
    if (x.t !== 'devices' || all[i + 1]?.t !== ':') return [];
    const value = all[i + 2];
    if (value?.str) return [String(value.str)];
    if (!/^[A-Z][A-Z0-9_]*$/.test(value?.t ?? '')) return [];
    return [constants.get(String(value?.t)) ?? assert.fail(`devices: ${value?.t} names no text in vendors.rs`)];
  });
  assert.ok(devices.length > 50);
  assert.deepEqual([...new Set(devices)].filter((x) => systemPart(x) === x), []);
  const known = shipped(tokens(read('candela-daemon/src/vendor_startup/known.rs')));
  // Who shares a part: programs by name, and a few in words.
  const programs = new Set(shipped(tokens(read('candela-daemon/src/vendors.rs'))).flatMap((x) => (x.str ? [x.str] : [])));
  const shared = known.flatMap((x, i) => {
    if (x.t !== 'with' || known[i + 2]?.t !== '&') return [];
    const end = known.findIndex((y, j) => j > i && y.t === ']');
    return known.slice(i, end).flatMap((y) => (y.str ? [y.str] : []));
  }).concat(known.flatMap((x, i) => (x.t === 'ASUS_TOO' && known[i - 1]?.t === 'const' ? known.slice(i, known.findIndex((y, j) => j > i && y.t === ';' && j > i + 6)).flatMap((y) => (y.str ? [y.str] : [])) : [])));
  assert.ok(shared.length > 10, shared.join());
  assert.deepEqual([...new Set(shared)].filter((x) => systemPart(x) === x && !programs.has(x)), []);
  const warnings = known.flatMap((x, i) => (x.t === 'warning' && known[i + 2]?.t === 'Some' ? [String(known[i + 4].str)] : []));
  assert.ok(warnings.length >= 6);
  const notes = [...textsIn('vendor_startup/keep_stopped.rs', ['tick']).filter((x) => /kept starting again|^\{\} started again, and/.test(x)), ...textsIn('vendor_startup.rs', ['recheck']).filter((x) => /turned its start/.test(x))];
  assert.equal(notes.length, 3);
  const failed = ['Run value LGHUB: it is gone', 'service CorsairService: Windows didn\'t keep the change', 'Store app task X: Candela runs as another Windows account than the one signed in', `task X: ${textsIn('vendor_startup.rs', ['NEEDS_ADMIN'])[0]}`];
  assert.deepEqual([...warnings, ...notes.map(filled), ...failed].filter((x) => !marked(systemSaid(x))), []);
});

test('a sentence with a name, a path or Windows’ own words in it keeps them', () => {
  setLanguage('de', systemDe);
  assert.equal(systemSaid(String.raw`Installed in C:\Program Files\PawnIO. Reading the CPU temperature (4 values).`), String.raw`Installiert in C:\Program Files\PawnIO. Liest die CPU-Temperatur (4 Werte).`);
  assert.equal(systemSaid('PawnIO\'s setup stopped with code 5: Access is denied.'), 'Das Setup von PawnIO endete mit dem Code 5: Access is denied.');
  assert.equal(systemSaid('Installed. Candela used winget, because the direct way failed. The download failed: pawnio.eu answered HTTP 404.'),
    'Installiert. Candela hat winget benutzt, weil der direkte Weg fehlschlug. Der Download ist fehlgeschlagen: pawnio.eu antwortete mit HTTP 404.');
  assert.equal(systemSaid('Something a newer service says.'), 'Something a newer service says.');
});

test('a sentence of several devices joined with "; " is said device by device, and one the words have whole stays whole', () => {
  setLanguage('fr', systemFr);
  assert.equal(systemSaid('NZXT Kraken (interface 0) has the HidUsb driver; SL-INF Wireless receiver has no driver.'), 'NZXT Kraken (interface 0) a le pilote HidUsb\u00a0; SL-INF Wireless receiver n’a pas de pilote.');
  assert.equal(systemSaid('NZXT Kraken has no driver; something a newer service says.'), 'NZXT Kraken has no driver; something a newer service says.');
  for (const [language, words] of Object.entries({ de: systemDe, fr: systemFr, es: systemEs, 'pt-BR': systemPt })) {
    setLanguage(language, words);
    const own = words['system.said'];
    assert.deepEqual(Object.keys(own).filter((x) => x.includes('; ') && systemSaid(x) !== own[x]), []);
  }
});

/* ─── Where readings come from ─── */

test('where the Monitor’s readings come from, and why a frame rate is missing, is in words', () => {
  const sources = ['lhm.rs', 'd3dkmt.rs', 'net/linux.rs', 'net/windows.rs', 'drives/linux.rs', 'drives/windows.rs', 'superio/source.rs', 'pawnio_cpu/mod.rs', 'hwmon/mod.rs', 'adl.rs', 'hwinfo.rs', 'asus_power.rs', 'nvml.rs', 'wireview/mod.rs', 'system.rs']
    .flatMap((file) => items(shipped(tokens(read(`candela-sensors/src/${file}`)))).filter((list) => list[1]?.t === 'name' || list[1]?.t === 'NAME').flatMap((list) => list.flatMap((x) => (x.str ? [x.str] : []))));
  assert.ok(sources.length >= 14, sources.join());
  const demo = textsIn('monitor/demo.rs', ['sources']).filter((x) => /^Demo /.test(x));
  const PRODUCT = ['LibreHardwareMonitor', 'hwmon', 'AMD ADL', 'HWiNFO', 'ASUS Power Detector+', 'NVML', 'WireView Pro II', 'ADLX'];
  assert.deepEqual([...sources, ...demo, ...textsIn('monitor.rs', ['UPDATE_RATES']), 'devices', 'System', 'Device'].filter((x) => originName(x) === x && !PRODUCT.includes(x)), []);
  const frames = tokens(read('candela-osd/src/frames.rs')).flatMap((x) => (x.str && /RivaTuner/.test(x.str) ? [filled(x.str)] : []));
  assert.equal(frames.length, 4);
  assert.deepEqual([...frames, ...textsIn('monitor.rs', ['run']).filter((x) => /repeated crashes/.test(x))].filter((x) => missingText(x) === x), []);
});
