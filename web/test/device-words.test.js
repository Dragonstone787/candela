// The options of the devices, screens and lights: each label, choice, unit and help
// text a driver has is in words in every language, and so is what a device can show
// while the PC sleeps; and no text is translated that no driver has. The texts are read
// from the Rust sources: what stands in `DeviceOption::…(`, and the tables below for
// what is put together elsewhere.
import { afterEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { catalogue, LANGUAGES, setLanguage } from '../js/lib/i18n.js';
import { optionName, optionText, setupWarning, sleepNote } from '../js/lib/device-words.js';
import de from '../js/i18n/de/drivers.js';
import es from '../js/i18n/es/drivers.js';
import fr from '../js/i18n/fr/drivers.js';
import pt from '../js/i18n/pt-BR/drivers.js';
import readingsDe from '../js/i18n/de/readings.js';
import devicesDe from '../js/i18n/de/devices.js';
import devicesEs from '../js/i18n/es/devices.js';
import devicesFr from '../js/i18n/fr/devices.js';
import devicesPt from '../js/i18n/pt-BR/devices.js';
import { zoneName } from '../js/lib/reading-names.js';
import { items, read, shipped, sources, tokens } from './rust-source.js';

const WORDS = { de, es, fr, 'pt-BR': pt };
/** Every known text shows that it is: «Speed». */
const mark = () => setLanguage('de', Object.fromEntries(Object.entries(de).map(([scope, words]) => [scope, Object.fromEntries(Object.keys(words).map((text) => [text, `«${text}»`]))])));
afterEach(() => setLanguage('en'));

/** @typedef {import('./rust-source.js').Token} Token */

/** The sources with drivers in them, by name. @type {Map<string, Token[]>} */
const code = new Map(sources().filter((f) => /^candela-(core|drivers|lcd|net|sensors|smbus|daemon|audio)\//.test(f)).map((f) => [f, shipped(tokens(read(f)))]));
const everyText = new Set([...code.values()].flatMap((list) => list.flatMap((x) => (x.str ? [x.str] : []))));

/** The tokens of the brackets that open at `at`, cut at their commas. @param {Token[]} list @param {number} at */
function args(list, at) {
  const out = /** @type {Token[][]} */ ([[]]);
  let depth = 0;
  for (let i = at + 1; i < list.length; i++) {
    const t = list[i].t ?? '';
    if (/^[([{]$/.test(t)) depth++;
    if (/^[)\]}]$/.test(t) && depth-- === 0) break;
    if (t === ',' && depth === 0) out.push([]);
    else out[out.length - 1].push(list[i]);
  }
  return out;
}

/** The texts of the constants, by `file:NAME` and by `NAME`. @type {Map<string, string[]>} */
const constants = new Map();
for (const [file, list] of code) {
  for (const own of items(list)) {
    const name = own[1]?.t ?? '';
    if (!/^(const|static)$/.test(own[0]?.t ?? '') || !/^[A-Z][A-Z0-9_]+$/.test(name)) continue;
    const texts = own.flatMap((x) => (x.str !== undefined ? [x.str] : []));
    constants.set(`${file}:${name}`, texts);
    if (!constants.has(name)) constants.set(name, texts);
  }
}

/** The texts of an argument, those of the constants it names too. @param {string} file @param {Token[]} [arg] */
const textsOf = (file, arg) => (arg ?? []).flatMap((x) => (x.str !== undefined ? [x.str] : constants.get(`${file}:${x.t}`) ?? (/^[A-Z][A-Z0-9_]{3,}$/.test(x.t ?? '') ? constants.get(x.t ?? '') : null) ?? []));

/** The functions and tables that hold choices, labels or help texts for options put together elsewhere. @type {Record<string, string[]>} */
const TABLES = {
  'candela-audio/src/controls/mod.rs': ['label', 'help'],
  'candela-core/src/products/lianli.rs': ['label'],
  'candela-drivers/src/alienfx/elc.rs': ['NOT_LISTED'],
  'candela-drivers/src/asus_aura_usb.rs': ['label'],
  'candela-drivers/src/asus_laptop_keyboard/boards.rs': ['EFFECTS'],
  'candela-drivers/src/asus_rog_mouse.rs': ['SLEEP_AFTER'],
  'candela-drivers/src/corsair_commander_core/mod.rs': ['RING_CHOICES'],
  'candela-drivers/src/corsair_hydro/message.rs': ['label'],
  'candela-drivers/src/elgato_wave/fields.rs': ['BAND_TYPES', 'DIAL_THREE', 'DIAL_TWO', 'EXPANDER_SETTINGS', 'COMPRESSOR_SETTINGS', 'wave_xlr', 'xlr_dock', 'wave3', 'wave1', 'neo', 'input', 'mk2', 'pro'],
  'candela-drivers/src/gigabyte_rgb_fusion2/mod.rs': ['label'],
  'candela-drivers/src/hyperx_headset/mod.rs': ['minutes_label', 'label_minutes'],
  'candela-drivers/src/ite_laptop/keys.rs': ['WIRINGS'],
  'candela-drivers/src/lenovo_legion/four_zone.rs': ['EFFECTS'],
  'candela-drivers/src/lianli_uni_hub_slinf.rs': ['EFFECTS'],
  'candela-drivers/src/logitech_centurion/equaliser.rs': ['name'],
  'candela-drivers/src/logitech_centurion/settings.rs': ['minutes'],
  'candela-drivers/src/logitech_hidpp/audio.rs': ['minutes'],
  'candela-drivers/src/nzxt/mod.rs': ['CHOICES'],
  'candela-drivers/src/steelseries/headset/mod.rs': ['NOISE_MODES', 'AUTO_OFF_STEPS', 'CURVE_PRESETS', 'BASE_PRESETS', 'settings'],
  'candela-drivers/src/virpil_vpc/layout.rs': ['label'],
  'candela-drivers/src/virpil_vpc/mod.rs': ['GRIP_COMMANDS', 'GRIP_GROUPS'],
  'candela-lcd/src/drivers/asus_rog_lcd.rs': ['name', 'CHOICES'],
  'candela-lcd/src/drivers/lianli_aio_lighting.rs': ['MOTHERBOARD', 'EFFECTS', 'SCOPES'],
  'candela-lcd/src/drivers/thermalright_digital/mod.rs': ['FROM_DISPLAY'],
};

/** Texts that are the same in every language: products, games, units, standards, terms. */
const KEEP = new RegExp(`^(?:${[
  String.raw`[\d.]+(?: ?(?:Hz|%|°|ms|s|dB))?`, 'DPI|fps|ms|s|dB|/s|%|°|°C|°F|Hz|:1|Q', 'ANSI|ISO|JIS|DDP|E1\\.31', '[RGB], [RGB], [RGB]', 'A|B',
  // Names of products, of games, and of a maker's own modes.
  'Candela|Control Panel #\\d|Streaming|MOBA|Shooter',
  'Apex Legends|Baldur\'s Gate 3|Modern Warfare II|Warzone 2|Destiny 2|Diablo IV|Fortnite|GTA V|Minecraft|Overwatch 2|PUBG|Siege|Rocket League',
].join('|')})$`);

/** A text of the source as the page gets it: a number for each value, or what goes there. @param {string} text */
const filled = (text) => text
  .replace('{unread}', ' Candela can\'t read it from the headset: it shows what it last sent.')
  .replace(/^Equaliser \{\}$/, 'Equaliser 80 Hz')
  .replace(/\{[^}]*\}/g, '7');

/** Every text of the options: labels, help, choices, units. @type {Set<string>} */
const options = new Set();
let found = 0;
for (const [file, list] of code) {
  list.forEach((x, i) => {
    if (x.t !== 'DeviceOption' || list[i + 1]?.t !== '::' || list[i + 3]?.t !== '(' || !/^(number|boolean|choice|color)$/.test(list[i + 2].t ?? '')) return;
    found++;
    const kind = list[i + 2].t;
    const given = args(list, i + 3);
    for (const arg of [given[1], given[2], ...(kind === 'choice' ? [given[3]] : []), ...(kind === 'number' ? [given[4]] : [])]) textsOf(file, arg).forEach((text) => options.add(text));
  });
}
// An option written out (`DeviceOption { … }`): the labels, choices and help texts of the function, impl or constant it stands in.
for (const [file, list] of code) {
  if (file.startsWith('candela-core/src/device')) continue;
  for (const own of items(list).filter((l) => l.some((x, i) => x.t === 'DeviceOption' && l[i + 1]?.t === '{'))) {
    found++;
    own.forEach((x) => { if (x.str && /^[A-Z\d]/.test(x.str)) options.add(x.str); });
  }
}
for (const [name, texts] of constants) if (/_HELP$|:HELP_/.test(name)) texts.forEach((text) => options.add(text));
for (const [file, names] of Object.entries(TABLES)) {
  for (const name of names) {
    const own = items(code.get(file) ?? []).filter((list) => list[1]?.t === name);
    assert.ok(own.length, `${file}: ${name}`);
    // (Beside them stand the options' keys, "gain_lock", and ends such as " (XLR 1)".)
    own.forEach((list) => list.forEach((x) => { if (x.str && /^[A-Z\d]/.test(x.str)) options.add(x.str); }));
  }
}
options.delete('');

/** Why a device offers what it does for the sleep, and the effects it offers. @type {{ notes: Set<string>, effects: Set<string> }} */
const sleep = { notes: new Set(), effects: new Set() };
for (const [file, list] of code) {
  for (const own of items(list).filter((l) => l.some((x) => x.t === 'SleepLighting'))) {
    own.forEach((x, i) => {
      if (own[i + 1]?.t !== '(' || !/^(\.|::)$/.test(own[i - 1]?.t ?? '')) return;
      if (/^with_(stored_)?effect$/.test(x.t ?? '')) textsOf(file, args(own, i + 1)[1]).forEach((text) => sleep.effects.add(text));
      // (A device's own notes are given with `with_note` too, in other functions.)
      if (x.t === 'with_note' || (x.t === 'none' && own[i - 2]?.t === 'SleepLighting')) textsOf(file, args(own, i + 1)[0]).forEach((text) => sleep.notes.add(text));
    });
  }
}

test('every option of a driver is in words', () => {
  mark();
  assert.ok(found > 150 && options.size > 450, `${found} options, ${options.size} texts`);
  const lacking = [...options].filter((text) => !KEEP.test(text) && optionText(filled(text)) === filled(text));
  assert.deepEqual(lacking, [], 'Add these to drivers.options in js/i18n/*/drivers.js');
});

test('what a device shows while the PC sleeps is in words', () => {
  mark();
  assert.ok(sleep.notes.size > 15 && sleep.effects.size > 3, `${sleep.notes.size} notes, ${sleep.effects.size} effects`);
  assert.deepEqual([...sleep.notes].filter((text) => sleepNote(text) === text), []);
  assert.deepEqual([...sleep.effects].filter((text) => optionText(text) === text), []);
});

test('what the service warns of in a setup just typed is in words: strips longer than the edge, a layout gone', () => {
  const corsair = read('candela-core/src/products/corsair.rs'), channels = read('candela-core/src/products/channels.rs').replace(/\\\n\s*/g, '');
  // The sentences as the service puts them together.
  for (const part of ['"{}: {total} mm of strips on the {}{} edge, which is {len:.0} mm long"', '["left monitor\'s ", "right monitor\'s "]', 'Edge::Top => "top"', 'Edge::Left => "left"']) assert.ok(corsair.includes(part), part);
  assert.ok(channels.includes('"{}: the layout {component} is missing (its file deleted?); it is lit as a plain strip of {} LEDs"'));
  // Every language has each, with the places of the English.
  const english = /** @type {Record<string, string>} */ (catalogue()['devices.setupWarnings']);
  const places = (/** @type {string} */ text) => [...new Set(text.match(/\{\w+\}/g) ?? [])].sort().join();
  for (const words of [devicesDe, devicesEs, devicesFr, devicesPt]) {
    const own = words['devices.setupWarnings'];
    assert.deepEqual(Object.keys(own).sort(), Object.keys(english).sort());
    assert.deepEqual(Object.keys(own).filter((k) => places(own[k]) !== places(english[k])), []);
  }
  setLanguage('de', { ...devicesDe, 'readings.zones': { 'Port 2': 'Anschluss 2' } });
  assert.equal(setupWarning('Lighting Channel 1: 700 mm of strips on the top edge, which is 597 mm long'), 'Lighting Channel 1: 700 mm Streifen am oberen Rand, der 597 mm lang ist');
  assert.equal(setupWarning('Lighting Channel 2: 400 mm of strips on the right monitor\'s left edge, which is 336 mm long'), 'Lighting Channel 2: 400 mm Streifen am linken Rand des rechten Monitors, der 336 mm lang ist');
  assert.equal(setupWarning('Port 2: the layout my-ring is missing (its file deleted?); it is lit as a plain strip of 12 LEDs'), 'Anschluss 2: Das Layout my-ring fehlt (seine Datei gelöscht?); es leuchtet als einfacher Streifen mit 12 LEDs');
  assert.equal(setupWarning('A warning of next year'), 'A warning of next year');
});

test('the zones of the devices are named in words', () => {
  setLanguage('de', { 'readings.zones': Object.fromEntries(Object.keys(readingsDe['readings.zones']).map((text) => [text, `«${text}»`])) });
  // The first text after `Zone::…` or `Zone {`, unless it is put together from names or is a note.
  const names = new Set();
  for (const [file, list] of code) {
    if (/^candela-(daemon|sensors)/.test(file)) continue;
    list.forEach((x, i) => {
      if (!/^Zone(Info)?$/.test(x.t ?? '') || !/^(::|\{)$/.test(list[i + 1]?.t ?? '')) return;
      const next = list.slice(i + 1, i + 26).find((y) => y.str !== undefined || y.t === ';');
      if (next?.str && !/^\{name\}|: /.test(next.str)) names.add(filled(next.str));
    });
  }
  assert.ok(names.size > 30, String(names.size));
  assert.deepEqual([...names].filter((name) => zoneName(name).split(' · ').some((part) => !/^«.*»$/.test(part))), []);
  // A board's own name for its header stays.
  assert.equal(zoneName('ADD_GEN2_12 · plug 1'), 'ADD_GEN2_12 · «plug 1»');
  assert.equal(zoneName(undefined), '');
});

test('no text is translated that no driver has', () => {
  // Several "Effect colour 1" in one row; the rest is put together from two texts.
  const AURA = Object.keys(de['drivers.options']).filter((text) => text.startsWith('What the LEDs do when Candela stops or pauses. '));
  const PUT_TOGETHER = new Set([...AURA, 'Effect colours', 'How loud you hear your own voice.', 'One band of the headset\'s equaliser, in dB.']);
  const stale = Object.values(de).flatMap((words) => Object.keys(words)).filter((text) => !/\{\w+\}/.test(text) && !everyText.has(text) && !PUT_TOGETHER.has(text));
  assert.deepEqual(stale, []);
});

test('every language has the same texts, with the same places in them', () => {
  assert.deepEqual(Object.keys(WORDS).sort(), LANGUAGES.map((l) => l.id).filter((id) => id !== 'en').sort());
  const places = (/** @type {string} */ text) => [...new Set(text.match(/\{\w+\}/g) ?? [])].sort().join();
  for (const [lang, words] of Object.entries(WORDS)) {
    for (const [scope, own] of Object.entries(/** @type {Record<string, Record<string, string>>} */ (words))) {
      assert.deepEqual(Object.keys(own), Object.keys(/** @type {any} */ (de)[scope]), `${lang}, ${scope}`);
      assert.deepEqual(Object.entries(own).filter(([text, said]) => places(text) !== places(said)), [], lang);
    }
  }
});

test('a text put together is said in the language, and its numbers with its decimal mark', () => {
  setLanguage('de', de);
  assert.equal(optionText('7.5 minutes'), '7,5 Minuten');
  assert.equal(optionText('EQ band 2 gain (XLR 1)'), 'EQ-Band 2: Verstärkung (XLR 1)');
  assert.equal(optionText('E1.31 start universe'), 'E1.31-Startuniversum');
  assert.equal(optionText('How loud your microphone is. Not yet tested on hardware.'), 'Wie laut dein Mikrofon ist. Noch nicht an Hardware getestet.');
  assert.match(optionText('Which keys the keyboard has, for its drawing and the keys the colours go to. Automatic takes ISO, split space bar, as the keyboard reported.'), /Automatisch nimmt ISO, geteilte Leertaste, wie die Tastatur gemeldet hat\.$/);
  // One the website doesn't know shows as it came, and an option without a label by its key.
  assert.equal(optionText('Something a newer driver has, 2.5'), 'Something a newer driver has, 2.5');
  assert.equal(optionName({ key: 'pump_speed' }), 'Pump speed');
  setLanguage('en');
  assert.equal(optionText('7.5 minutes'), '7.5 minutes');
});
