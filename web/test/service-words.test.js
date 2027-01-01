// The service's own sentences on the website (lib/i18n.js `said`, and names by the
// service's ids): in the language on show, and word for word what the service says,
// so that a sentence changed there and not here is noticed.
import { afterEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { catalogue, messages, said, served, setLanguage } from '../js/lib/i18n.js';
import { importText } from '../js/lib/audio.js';
import { channelsOf, captureProblem, streamLine } from '../js/lib/mixes.js';
import { presetName, presetsOf } from '../js/lib/micfx.js';
import { presetWords } from '../js/lib/fans.js';
import { deviceError, healthOf } from '../js/lib/devices.js';
import { PRESET_STOPS } from '../js/lib/color.js';
import { catalogueWords, effectText, englishTexts } from '../js/lib/effect-catalogue.js';
import { layerNameAfter, shownName } from '../js/lib/effect-words.js';
import { describeEvent, eventDescription, eventInLine } from '../js/lib/event-words.js';
import { diagnosticText } from '../js/lib/game-diagnostics.js';
import { eventText } from '../js/lib/history.js';
import { builtInOf, layoutName, ownLayout, partName, placeName } from '../js/lib/reading-names.js';
import audioDe from '../js/i18n/de/audio.js';
import audioFr from '../js/i18n/fr/audio.js';
import coolingDe from '../js/i18n/de/cooling.js';
import effectsDe from '../js/i18n/de/effects.js';
import gamesDe from '../js/i18n/de/games.js';
import homeDe from '../js/i18n/de/home.js';
import performanceDe from '../js/i18n/de/performance.js';
import readingsDe from '../js/i18n/de/readings.js';
import serviceDe from '../js/i18n/de/service.js';
import shellDe from '../js/i18n/de/shell.js';
import shellEs from '../js/i18n/es/shell.js';
import shellFr from '../js/i18n/fr/shell.js';
import shellPt from '../js/i18n/pt-BR/shell.js';

afterEach(() => setLanguage('en'));

const rust = (/** @type {string[]} */ ...paths) => paths.map((p) => readFileSync(new URL(`../../crates/${p}`, import.meta.url), 'utf8')).join('\n')
  // A string over several lines is one.
  .replace(/\\\n\s*/g, '');

/** A text with every {placeholder} the same. @param {string} text */
const shape = (text) => text.replace(/\{\w*\}/g, '{}');

messages('test-said', {
  title: 'It is {a}',
  'said.both': '{a} plays {b} and {a} stays',
  'said.dots': 'Why? {why}.',
  'said.is': '{a} is {b}',
  'said.dark': 'dark',
});

test('a sentence of the service is said in the language on show, one nobody knows stays', () => {
  const de = (/** @type {string} */ text) => said('test-said', 'said.', text);
  assert.equal(de('Pump is on'), 'Pump is on', 'English');
  setLanguage('de', { 'test-said': { title: 'Es ist {a}', 'said.both': '{a} spielt {b}, {a} bleibt', 'said.is': '{a}: {b}', 'said.dots': 'Warum? {why}.', 'said.dark': 'dunkel' } });
  assert.equal(de('Pump is on'), 'Pump: on');
  assert.equal(de('X (1) plays Y+ and X (1) stays'), 'X (1) spielt Y+, X (1) bleibt');
  assert.equal(de('X plays Y and Z stays'), 'X plays Y and Z stays', 'the same name twice');
  assert.equal(de('Why? Pump is off.'), 'Warum? Pump: off.', 'a sentence within one');
  assert.equal(de('Why? dark.'), 'Warum? dunkel.');
  assert.equal(de('dark is dark'), 'dark: dark', 'a name stays, whatever it says');
  assert.equal(de('Whyx Pump.'), 'Whyx Pump.');
  assert.equal(de('It is so'), 'It: so', 'only the keys of the prefix');
  assert.equal(de(''), '');
});

test('the stream mix’s state and the channels’ hints speak the language', () => {
  setLanguage('de', audioDe);
  const line = (/** @type {string} */ state, /** @type {string} */ text) => streamLine({ stream_mix: { state, text } }).text;
  assert.equal(line('added', 'Stream mix is added to Microphone (Wave:3).'), 'Der Stream-Mix ist zu Microphone (Wave:3) hinzugefügt.');
  assert.equal(
    line('cable', "Stream mix plays into VB-CABLE: programs record it from CABLE Output. Your voice isn't in it: Microphone (Wave:3) isn't connected."),
    'Der Stream-Mix spielt in VB-CABLE: Programme nehmen ihn von CABLE Output auf. Deine Stimme ist nicht dabei: Microphone (Wave:3) ist nicht verbunden.',
  );
  assert.equal(line('plugin_not_loaded', "Candela's audio plugin on Mic hasn't started yet."), 'Candelas Audio-Plugin auf Mic ist noch nicht gestartet.');
  assert.equal(line('new_state', 'Something new.'), 'Something new.');
  const v = {
    channels: [
      { id: '1', name: 'Spotify', source: { kind: 'app', exe: 'spotify.exe' }, state: 'waiting', why: "Spotify isn't running" },
      { id: '2', name: 'Discord', source: { kind: 'app', exe: 'discord.exe' }, state: 'held_back', why: 'Discord records Mic, so it stays out of the stream mix: everyone it sends your voice to would hear themselves back' },
      { id: '3', name: 'X', source: { kind: 'app', exe: 'x.exe' }, state: 'failed', why: 'Access is denied.' },
    ],
    app_capture: false,
    app_capture_why: "one program's sound can be captured from Windows 10 version 2004 on (build 19041); this is build 18363",
  };
  assert.deepEqual(channelsOf(v).map((c) => c.why), [
    'Spotify läuft nicht',
    'Discord nimmt Mic auf und bleibt deshalb aus dem Stream-Mix: Alle, denen es deine Stimme schickt, würden sich selbst hören',
    'Access is denied.',
  ]);
  assert.equal(captureProblem(v), 'Der Ton eines einzelnen Programms lässt sich ab Windows 10 Version 2004 aufnehmen (Build 19041); hier ist es Build 18363');
  setLanguage('fr', audioFr);
  assert.equal(channelsOf(v)[0].why, 'Spotify n’est pas lancé');
});

test('the presets have their names by id; one the page doesn’t know has the service’s', () => {
  const fx = { presets: [{ id: 'off', name: 'Off' }, { id: 'clean_voice', name: 'Clean voice' }, { id: 'podcast', name: 'Podcast' }], output_presets: [{ id: 'night', name: 'Night' }] };
  assert.deepEqual(presetsOf(fx, 'input').map((p) => p.name), ['Off', 'Clean voice', 'Podcast']);
  setLanguage('de', { ...audioDe, ...coolingDe });
  assert.deepEqual(presetsOf(fx, 'input').map((p) => p.name), ['Aus', 'Klare Stimme', 'Podcast']);
  assert.equal(presetName(fx, 'output', 'night'), 'Nacht');
  assert.deepEqual(presetWords({ id: 'quiet', kind: 'pump', name: 'Quiet', description: 'x' }), { name: 'Leise', description: 'Das Minimum der Pumpe (50 %), bis die CPU warm wird.' });
  assert.deepEqual(presetWords({ id: 'mine', name: 'Mine', description: 'x' }), { name: 'Mine', description: 'x' });
});

test('a device in trouble says so in the language, whatever led to it', () => {
  assert.equal(deviceError('device disconnected'), 'device disconnected');
  assert.equal(deviceError(undefined), '');
  setLanguage('de', shellDe);
  assert.equal(healthOf({ health: 'reconnecting', retry_in_s: 4 })?.detail, 'Verbindet neu … nächster Versuch in 4 s.');
  assert.equal(deviceError('device disconnected'), 'Gerät getrennt');
  assert.equal(deviceError('start failed: timed out waiting for the device'), 'Start fehlgeschlagen: das Gerät antwortet nicht');
  assert.equal(
    deviceError('it failed again each time it was opened (5 times in a row): fan control: I/O error: pipe'),
    'bei jedem Öffnen wieder ausgefallen (5-mal in Folge): Lüftersteuerung: E/A-Fehler: pipe',
  );
  assert.equal(
    deviceError('still failing after 5 restarts: device disconnected; not found when its bus was opened afresh; Candela tries again in 2 min'),
    'fällt nach 5 Neustarts immer noch aus: Gerät getrennt; nach dem neuen Öffnen des Busses nicht gefunden; Candela versucht es in 2 min wieder',
  );
  assert.equal(deviceError('Unplug the hub to reset it.'), 'Unplug the hub to reset it.', 'a driver’s own');
});

test('every step of a hung Corsair hub is said in the language on show', () => {
  // As the service puts them together (usb_reset.rs, usb_power.rs, corsair_lighting_node.rs).
  const node = "The Lighting Node Pro stopped answering. Unplug its USB cable or switch the PC fully off (it's powered over SATA) to reset it. Close iCUE if it runs.";
  const lt100 = 'The LT100 stopped answering. Unplug its USB cable and its power to reset it. Close iCUE if it runs.';
  const saving = `${node} Its USB power saving is on, which can cause this: turn it off on this page.`;
  const later = `${lt100} Its USB power settings changed after it last started: they apply once it is plugged in again or the PC restarts.`;
  const steps = [
    node, lt100, saving, later,
    'It stopped answering at 14:32; Candela resets its USB connection.',
    'It stopped answering at 14:32; its USB connection was reset, and Candela opens it again.',
    `${saving} It stopped at 14:32: Reset starts its USB connection again.`,
    `${node} It stopped at 14:32, and Candela couldn't reset its USB connection: access denied.`,
    `${later} It stopped at 14:32. Candela reset it 3 times in the last hour and leaves it now.`,
    'stopped answering at 14:32, USB port reset, works again',
    'stopped answering at 14:32, USB device restarted, works again',
  ];
  for (const [lang, words] of /** @type {const} */ ([['de', shellDe], ['es', shellEs], ['fr', shellFr], ['pt-BR', shellPt]])) {
    setLanguage(lang, words);
    for (const text of steps) {
      const shown = deviceError(text);
      assert.notEqual(shown, text, `${lang}: ${text}`);
      // Every part of it, not only its end.
      for (const part of ['stopped', 'Unplug', 'USB power', 'Reset starts', 'works again']) assert.ok(!shown.includes(part), `${lang}: ${shown}`);
      assert.ok(shown.includes('14:32') || !text.includes('14:32'), shown);
    }
  }
  setLanguage('de', shellDe);
  assert.equal(deviceError(`${saving} It stopped at 14:32: Reset starts its USB connection again.`),
    'Der Lighting Node Pro antwortet nicht mehr. Zieh sein USB-Kabel ab oder schalte den PC ganz aus (er wird über SATA versorgt), um ihn zurückzusetzen. Schließ iCUE, falls es läuft. '
    + 'Seine USB-Energiesparfunktion ist an, was das verursachen kann: Schalte sie auf dieser Seite aus. Er hängt seit 14:32: Zurücksetzen startet seine USB-Verbindung neu.');
});

test('what happened is said in the language on show, by its kind', () => {
  /** @param {string} kind @param {string} text */
  const say = (kind, text) => eventText(/** @type {any} */ ({ t: 0, kind, what: '', text }));
  assert.equal(say('service', 'Candela 0.2.0 started'), 'Candela 0.2.0 started');
  setLanguage('de', { ...homeDe, ...shellDe, ...performanceDe, ...serviceDe });
  assert.equal(say('service', 'Candela 0.2.0 started'), 'Candela 0.2.0 gestartet');
  assert.equal(say('game', 'Hollow Knight started'), 'Hollow Knight gestartet');
  assert.equal(say('profile', 'Profile Day and Night, chosen by hand'), 'Profil Day and Night, von Hand gewählt');
  assert.equal(say('profile', 'Profile Red: valorant.exe is running and the microphone is in use (18:00–23:00)'), 'Profil Red: valorant.exe läuft und das Mikrofon wird benutzt (18:00–23:00)');
  assert.equal(say('profile', 'Profile Red: back to the selected profile'), 'Profil Red: zurück zum gewählten Profil');
  assert.equal(say('device', 'Hub: Top stopped working: device disconnected'), 'Hub: Top ausgefallen: Gerät getrennt');
  assert.equal(say('device', 'Hub is gone'), 'Hub ist weg');
  assert.equal(say('fan_safety', 'CPU temperature 96.0 °C reached its critical 95 °C: every fan and pump Candela controls runs at full speed'),
    'Temperatur zu hoch (CPU): 96.0\u00a0°C, kritisch ab 95\u00a0°C. Alle Lüfter und Pumpen, die Candela steuert, laufen mit voller Drehzahl');
  // An alert was said in its language.
  assert.equal(say('alert', 'Pumpe steht: Pump'), 'Pumpe steht: Pump');
  assert.equal(say('gpu', 'RTX 5090: a driver’s own words'), 'RTX 5090: a driver’s own words');
  assert.equal(say('gpu', 'RTX 5090: stock clocks put back after a driver install'), 'RTX 5090: Standardtakte zurück (Treiberinstallation)');
  assert.equal(say('gpu', 'RTX 5090: preset Quiet on trial for 20 s: power limit 450 W, core clock offset +100 MHz'), 'RTX 5090: Vorgabe Quiet auf Probe für 20 s: Leistungsgrenze 450 W, Kerntaktversatz +100 MHz');
  assert.equal(say('power', 'The PC woke up'), 'Der PC ist aufgewacht');
});

test('the English texts are the service’s, word for word', () => {
  const english = catalogue();
  const mixes = shape(rust('candela-daemon/src/mixes.rs', 'candela-audio/src/mixes/guard.rs', 'candela-audio/src/mixes/windows.rs', 'candela-audio/src/mixes/demo.rs'));
  for (const [key, text] of Object.entries(english['audio.lib.mixes'])) {
    if (!key.startsWith('said.')) continue;
    // (The service adds the sentence on the voice itself.)
    const [first, ...more] = shape(String(text)).split(/(?<=\.)(?= Your voice)/);
    const end = first.startsWith('Stream mix plays') ? '{}"' : '"';
    for (const part of [`${first}${end}`, ...more.map((x) => `${x}"`)]) assert.ok(mixes.includes(`"${part}`), `${key}: ${text}`);
  }
  const devices = shape(rust('candela-daemon/src/devices.rs', 'candela-daemon/src/devices/worker.rs', 'candela-core/src/device.rs', 'candela-daemon/src/fans/mod.rs', 'candela-daemon/src/fans/gpu.rs',
    'candela-daemon/src/usb_reset.rs', 'candela-daemon/src/usb_power.rs', 'candela-drivers/src/corsair_lighting_node.rs'));
  for (const [key, text] of Object.entries(english['shell.device'])) {
    // (The hints for a Corsair controller come after what they explain.)
    const own = shape(String(text)).replace(/^timed out waiting for the device\. /, '');
    // (What a hung hub's USB power saving adds starts with its space.)
    const added = own.startsWith('{} Its USB power') && devices.includes(`" ${own.slice(3)}`);
    if (key.startsWith('said.')) assert.ok(added || devices.includes(own.startsWith('{}; ') ? own : `"${own}`), `${key}: ${text}`);
  }
  const cards = rust('candela-daemon/src/gpu.rs', 'candela-daemon/src/gpu/stock_back.rs', 'candela-daemon/src/gpu/start_guard.rs', 'candela-daemon/src/gpu/emergency.rs', 'candela-daemon/src/gpu/profile.rs', 'candela-daemon/src/gpu/presets.rs', 'candela-daemon/src/gpu/journal.rs');
  const events = shape(rust('candela-daemon/src/main.rs', 'candela-daemon/src/session_events.rs', 'candela-daemon/src/history/events.rs', 'candela-daemon/src/profiles.rs', 'candela-daemon/src/fans/mod.rs').replace(/\{t:\.1\}|\{:\.0\}/g, '{}'));
  for (const [key, text] of Object.entries(english['home.events'])) {
    // (Put together from its parts: "a and b", and why a device stopped.)
    if (key === 'profile.both') assert.ok(events.includes('.join(" and ")'));
    // (A graphics card's: put together from its name, what happened and its values.)
    else if (key.startsWith('gpu.')) for (const part of String(text).split(/\{\w+\}|: |, |; |(?= on trial)/)) assert.ok(cards.includes(part.trim()), `${key}: ${part}`);
    else if (key.startsWith('device.')) {
      const own = shape(String(text)).replace(/: \{\}$/, '');
      assert.ok(events.includes(`"${own}"`) || events.includes(`"${own}{}"`), `${key}: ${text}`);
    } else assert.ok(events.includes(`"${shape(String(text))}"`), `${key}: ${text}`);
  }
  const fans = rust('candela-daemon/src/fans/presets.rs');
  for (const text of Object.values(english['cooling.presets'])) assert.ok(fans.includes(`"${text}"`), String(text));
  const micfx = rust('candela-micfx/src/settings.rs', 'candela-micfx/src/output.rs');
  for (const [key, text] of Object.entries(english['audio.lib.micfx'])) {
    if (key.startsWith('preset.')) assert.ok(micfx.includes(`"${text}"`) && micfx.includes(`"${key.slice(7)}"`), key);
  }
});

/** The catalogue as the service sent it to the demo site. */
const data = (/** @type {string} */ name) => JSON.parse(readFileSync(new URL(`../demo/data/${name}`, import.meta.url), 'utf8'));
const kept = data('api.json')['/api/effects'];
const recorded = kept.file ? data(kept.file) : kept.is;

test('every text of the effects catalogue has words, and each is one the service says', () => {
  const known = new Set(englishTexts());
  const missing = new Set();
  const need = (/** @type {unknown} */ text) => { if (typeof text === 'string' && text && !known.has(text)) missing.add(text); };
  for (const e of [...recorded.effects, ...recorded.reactions]) {
    need(e.name); need(e.description);
    for (const p of e.params) { need(p.label); need(p.help); (p.option_labels || []).forEach(need); (p.marks || []).forEach((/** @type {[number, string]} */ m) => need(m[1])); }
  }
  // Marks and choices that are only numbers or units read the same everywhere.
  assert.deepEqual([...missing].filter((t) => /[a-z]{3}/.test(t)), []);
  const service = rust('candela-core/src/effects.rs', 'candela-core/src/effect_words.rs', 'candela-core/src/audio.rs', 'candela-daemon/src/web.rs').replace(/\\"/g, '"');
  // The palettes come by their ids, and the website makes a name of each.
  const palettes = new Set(Object.keys(PRESET_STOPS));
  assert.deepEqual(englishTexts().filter((t) => !service.includes(`"${t}"`) && !palettes.has(t.toLowerCase())), []);
});

// A card in the library has two lines for what an effect does: about 60 characters.
test('every description in the library fits on its card, in every language', async () => {
  const devicesEn = readFileSync(new URL('../js/pages/devices/model.js', import.meta.url), 'utf8');
  const long = [];
  for (const lang of ['en', 'de', 'es', 'fr', 'pt-BR']) {
    const words = lang === 'en' ? {} : { ...(await import(`../js/i18n/${lang}/effects.js`)).default, ...(await import(`../js/i18n/${lang}/devices.js`)).default };
    setLanguage(lang, words);
    const texts = [...recorded.effects, ...recorded.reactions].map((/** @type {any} */ e) => effectText(e.description || ''));
    // The layers made ready from a reading, at the top of the library.
    for (const key of ['stat.colourText', 'stat.levelText']) {
      texts.push(lang === 'en' ? (devicesEn.match(new RegExp(`'${key}': '([^']*)'`)) || [])[1] : words['devices.model']?.[key]);
    }
    for (const text of texts) {
      assert.ok(text, `${lang}: a description is missing`);
      if (text.length > 60) long.push(`${lang} (${text.length}): ${text}`);
    }
  }
  assert.deepEqual(long, []);
});

test('the help of a setting names its choices as the list shows them, not by the words of the code', () => {
  const wrong = [];
  for (const e of [...recorded.effects, ...recorded.reactions]) {
    for (const p of e.params) {
      const help = String(p.help || '');
      // A signal by its id (wt.fuel), a choice by its id (left_to_right, "custom:").
      if (/\b[a-z]{2,}\.[a-z_]{2,}\b/.test(help)) wrong.push(`${e.kind}.${p.key}: ${help}`);
      for (const id of p.options || []) {
        if (new RegExp(`\\b${id}\\b(?=:|\\s+and|\\s+the)|\\b${id}_|_${id}\\b`).test(help) || (id.includes('_') && help.includes(id))) wrong.push(`${e.kind}.${p.key} (${id}): ${help}`);
      }
    }
  }
  assert.deepEqual(wrong, []);
});

test('the effects catalogue in German keeps the English names, and unknown texts stay', () => {
  setLanguage('de', effectsDe, shellDe);
  const c = catalogueWords(recorded);
  const wave = c.effects.find((/** @type {any} */ e) => e.kind === 'rainbow_wave');
  assert.equal(wave.name, 'Regenbogenwelle');
  assert.equal(wave.en, 'Rainbow wave');
  assert.equal(wave.params.find((/** @type {any} */ p) => p.key === 'speed').label, 'Geschwindigkeit');
  assert.equal(effectText('An effect of next year'), 'An effect of next year');
  // A layer is saved under the English name and shows the German one; a name of one's own stays.
  assert.equal(layerNameAfter('', null, wave, null), 'Rainbow wave');
  assert.equal(shownName('Rainbow wave', wave), 'Regenbogenwelle');
  assert.equal(shownName('My wave', wave), 'My wave');
  // The first profile's layer, as the service names it.
  assert.match(rust('candela-core/src/scene.rs'), /LayerSpec::new\(\s*"Rainbow",\s*EffectSpec::rainbow_wave/);
  assert.equal(shownName('Rainbow', wave), 'Regenbogenwelle');
  assert.equal(layerNameAfter('Rainbow', wave, { kind: 'solid', name: 'Einfarbig', en: 'Solid colour' }), 'Solid colour');
});

/**
 * The events Candela brings, by their descriptions: `events` the ones that are sure
 * to be an event's (War Thunder's code, the templates' `events`),
 * `texts` every text of those files, among them all the events'.
 */
function gameTexts() {
  const dir = new URL('../../crates/candela-games/src/', import.meta.url);
  const read = (/** @type {string} */ f) => readFileSync(new URL(f, dir), 'utf8').replace(/\\\n\s*/g, '');
  const strings = (/** @type {string} */ s, /** @type {RegExp} */ re) => [...s.matchAll(re)].map((m) => { try { return JSON.parse(m[1]); } catch { return ''; } });
  const DESCRIPTION = /"description":\s*("(?:[^"\\]|\\.)*")/g;
  const code = read('wt/mod.rs');
  const templates = [read('templates.rs'), ...readdirSync(new URL('templates/', dir)).filter((f) => f.endsWith('.json')).map((f) => read(`templates/${f}`))].join('\n');
  const events = strings(code, DESCRIPTION);
  for (const m of templates.matchAll(/"events": \[/g)) {
    // To the bracket that closes the list, past those within texts.
    let depth = 1;
    let end = m.index + m[0].length;
    for (const part of templates.slice(end).matchAll(/"(?:[^"\\]|\\.)*"|[[\]]/g)) {
      if (part[0] === '[') depth++;
      else if (part[0] === ']' && --depth === 0) { end += part.index; break; }
    }
    events.push(...strings(templates.slice(m.index, end), DESCRIPTION));
  }
  return { events, texts: strings(`${code}\n${templates}`, /("(?:[^"\\\n]|\\.)*")/g) };
}

test('every event of the games Candela knows has words, and each is one a game’s description says', () => {
  const words = serviceDe['service.events'];
  setLanguage('en');
  const { events, texts } = gameTexts();
  const parts = (/** @type {string[]} */ list) => new Set(list.flatMap((d) => { const { title, notes } = describeEvent(d); return [title, ...notes]; }));
  const need = parts(events);
  need.delete('Needs your in-game name.');
  assert.ok(need.size > 120, String(need.size));
  assert.deepEqual([...need].filter((t) => t && !Object.hasOwn(words, t)), []);
  const known = parts(texts);
  assert.deepEqual(Object.keys(words).filter((t) => !known.has(t)), []);
});

test('an event’s description in the language on show, one of a file of one’s own as it came', () => {
  const hit = 'You were hit; the value is 0.5, or 1 for severe damage (needs player_name)';
  setLanguage('en');
  assert.equal(eventDescription(hit), hit);
  assert.equal(eventInLine(hit), 'you were hit; the value is 0.5, or 1 for severe damage (needs player_name)');
  setLanguage('de', { ...shellDe, ...serviceDe });
  assert.deepEqual(describeEvent(hit), { title: 'Du wurdest getroffen', notes: ['Der Wert ist 0,5, oder 1 bei schwerem Schaden.', 'Braucht deinen Namen im Spiel.'] });
  assert.equal(eventDescription(hit), 'Du wurdest getroffen. Der Wert ist 0,5, oder 1 bei schwerem Schaden. Braucht deinen Namen im Spiel.');
  assert.equal(eventInLine(hit), 'Du wurdest getroffen');
  assert.deepEqual(describeEvent('My own event; with a note'), { title: 'My own event', notes: ['With a note.'] });
});

test('every text the website looks up by its English is one the service says: graphics cards, sensors, values, metrics', () => {
  const root = new URL('../../crates/', import.meta.url);
  const files = readdirSync(root).flatMap((c) => {
    const src = new URL(`${c}/src/`, root);
    return existsSync(src) ? readdirSync(src, { recursive: true, encoding: 'utf8' }).filter((f) => /\.(rs|json)$/.test(f)).map((f) => new URL(f.replaceAll('\\', '/'), src)) : [];
  });
  const service = files.map((f) => readFileSync(f, 'utf8')).join('\n').replace(/\\\n\s*/g, '').replace(/\\"/g, '"');
  // Most stand in a line of their own; only the rest is looked for in all of it.
  const texts = new Set([...service.matchAll(/"([^"\n]*)"/g)].map((m) => m[1]));
  // Put together there: with the maker's name, with a count, and with a band's edges.
  const composed = [/^AMD (tuning|fan control) is experimental/, /^1 memory word changed$/, /^Sound: (bass|mid|treble) \(/, /^Demo card (2 )?\(/];
  // Zones: a name with a number of its own ("Built-in strip 1") or an address behind it, and what stands behind another ("Port 1 · Fan 2").
  // (A plug of a board's header comes from the board's own table.)
  composed.push(/^plug \{n\}$/, /^(LED channel|Built-in strip) \{n\}$/, /^Stick \{n\} \(\{id\}\)$/);
  const behind = (/** @type {string} */ t) => shapes.includes(` · ${shape(t)}"`);
  const shapes = shape(service);
  for (const [scope, words] of [...Object.entries(readingsDe), ['service.gpu', serviceDe['service.gpu']]]) {
    const gone = Object.keys(words).filter((t) => !texts.has(t) && !composed.some((re) => re.test(t)) && !service.includes(`"${t}"`) && !shapes.includes(`"${shape(t)}"`) && !(scope === 'readings.zones' && behind(t)));
    assert.deepEqual(gone, [], String(scope));
  }
});

test('no text of an import ends in a section of a description nobody has: “(14)”, “(description 6.5)”', () => {
  const found = [];
  for (const part of ['audio_import', 'lighting_import']) {
    const dir = new URL(`../../crates/candela-daemon/src/${part}/`, import.meta.url);
    for (const f of readdirSync(dir).filter((x) => x.endsWith('.rs') && x !== 'tests.rs')) {
      const code = readFileSync(new URL(f, dir), 'utf8').split(/\n#\[cfg\(test\)\]/)[0].replace(/\\\n\s*/g, '');
      for (const m of code.matchAll(/"([^"\n]*)"/g)) {
        if (/\S \((?:[\w-]+\.md |description )?\d+(?:\.\d+)*\)/.test(m[1])) found.push(`${part}/${f}: ${m[1]}`);
      }
    }
  }
  assert.deepEqual(found, []);
});

test('what the import of lighting says, the warning, why something is left out and how a device was matched, is in words in every language', async () => {
  const dir = new URL('../../crates/candela-daemon/src/lighting_import/', import.meta.url);
  const read = (/** @type {string} */ f) => readFileSync(new URL(f, dir), 'utf8').split(/\n#\[cfg\(test\)\]/)[0].replace(/\\\n\s*/g, '');
  const code = readdirSync(dir).filter((f) => f.endsWith('.rs') && f !== 'tests.rs').map(read).join('\n');
  /** The literal at the start of `rest`, as it is or in a format!(). @param {string} rest */
  const literal = (rest) => /^\s*(?:format!\()?"([^"]*)"/.exec(rest)?.[1];
  const texts = new Set();
  // Why something is left out: the second of skip(what, why).
  for (const at of [...code.matchAll(/\bskip\(/g)].map((m) => m.index + m[0].length)) {
    let depth = 0, quoted = false, i = at;
    for (; i < code.length; i += 1) {
      const c = code[i];
      if (c === '"') quoted = !quoted;
      else if (!quoted && c === '(') depth += 1;
      else if (!quoted && c === ')') { if (depth === 0) break; depth -= 1; } else if (!quoted && c === ',' && depth === 0) break;
    }
    const why = code[i] === ',' ? literal(code.slice(i + 1)) : undefined;
    if (why !== undefined) texts.add(why);
  }
  // How a device was matched, and the warning.
  for (const m of read('matching.rs').matchAll(/Some\((?:format!\()?"([^"]*)"/g)) texts.add(m[1]);
  texts.add(/const FIGHT: &str = "([^"]*)"/.exec(code)?.[1]);
  // A file that can't be read, of a kind with no words of its own.
  assert.ok(code.includes('"this kind of export can’t be read yet"'));
  texts.add('this kind of export can’t be read yet');
  texts.delete('');
  const shapes = [...texts].map((t) => shape(String(t))).sort();
  assert.ok(shapes.length >= 40, String(shapes.length));
  for (const lang of ['de', 'es', 'fr', 'pt-BR']) {
    const words = (await import(`../js/i18n/${lang}/service.js`)).default['service.lightingImport'];
    assert.deepEqual(Object.keys(words).map(shape).sort(), shapes, lang);
  }
  // As lighting-import.js says them.
  const importSaid = (/** @type {unknown} */ text) => served('service.lightingImport', String(text));
  setLanguage('de', serviceDe);
  assert.match(importSaid([...texts].find((t) => String(t).startsWith('The other program'))), /^Das andere Programm /);
  assert.equal(importSaid('the zone 3 isn’t known'), 'die Zone 3 ist nicht bekannt');
  assert.equal(importSaid('2 devices of this kind: choose one'), '2 Geräte dieser Art: Wähle eines');
  assert.equal(importSaid('A reason of next year'), 'A reason of next year');
});

/**
 * The literal that is the last argument of the call whose arguments start at `at`, as it
 * is, in a Some() or a format!(); undefined for one that isn't a literal.
 * @param {string} code @param {number} at
 */
function lastLiteral(code, at) {
  let depth = 0, quoted = false, last = at, i = at;
  for (; i < code.length; i += 1) {
    const c = code[i];
    if (c === '"' && code[i - 1] !== '\\') quoted = !quoted;
    else if (quoted) continue;
    else if ('([{'.includes(c)) depth += 1;
    else if (')]}'.includes(c)) { if (depth === 0) break; depth -= 1; } else if (c === ',' && depth === 0) last = i + 1;
  }
  return /^\s*(?:Some\()?(?:format!\()?"([^"]*)"(?:\.into\(\))?\)?\s*$/.exec(code.slice(last, i))?.[1];
}

test('what the import of audio settings says about the other programs, why a line is close or left out and why a file can’t be read, is in words, each text one the service says', async () => {
  const code = rust('candela-daemon/src/audio_import/mod.rs');
  const part = (/** @type {RegExp} */ re) => re.exec(code)?.[0] ?? '';
  const said = [part(/const AFTER[^]*?\n\];/), part(/const UNKNOWN[^]*?\n\];/), part(/fn note\(self\)[^]*?\n {4}\}/)].map((s) => [...s.matchAll(/"([^"\n]+)"/g)].map((m) => m[1]));
  assert.deepEqual(said.map((x) => x.length), [4, 3, 4]);
  // Why a line is only close or left out (the last of what makes a line, the second of
  // Solaar's left()), and why a file can't be read: those without a value in them.
  const dir = new URL('../../crates/candela-daemon/src/audio_import/', import.meta.url);
  const all = readdirSync(dir).filter((f) => f.endsWith('.rs') && f !== 'tests.rs')
    .map((f) => readFileSync(new URL(f, dir), 'utf8').split(/\n#\[cfg\(test\)\]/)[0].replace(/\\\n\s*/g, '')).join('\n');
  const why = [
    ...[...all.matchAll(/(?:Line::left_out|Line::approx|\.left_out|\.band)\(/g)].map((m) => lastLiteral(all, m.index + m[0].length)).filter((x) => x !== undefined && !x.includes('{')),
    ...[...all.matchAll(/\bleft\([^,]*, "([^"]*)", &mut it\)/g)].map((m) => m[1]),
    ...[...all.matchAll(/return Err\("([^"]*)"\.into\(\)\)/g)].map((m) => m[1]),
  ];
  assert.equal(new Set(why).size, 28, JSON.stringify(why));
  for (const lang of ['de', 'es', 'fr', 'pt-BR']) {
    const words = (await import(`../js/i18n/${lang}/service.js`)).default['service.audioImport'];
    assert.deepEqual(Object.keys(words).sort(), [...new Set([...said.flat(), ...why])].sort(), lang);
  }
  assert.equal(importText(said[1][0]), said[1][0]);
  setLanguage('de', serviceDe);
  assert.match(importText(said[1][0]), /^HyperX NGENUITY und /);
  assert.equal(importText('A program of next year.'), 'A program of next year.');
});

test('a graphics card’s place: a slot known by its number is said in the language on show, a name on the board stays', () => {
  assert.match(rust('candela-daemon/src/sensor_parts.rs'), /format!\("Slot \{s\}"\)/);
  setLanguage('es', { ...readingsDe, ...shellEs });
  assert.deepEqual([placeName('Slot 27'), placeName('PCIEX16_1'), placeName('0000:01:00.0')], ['Ranura 27', 'PCIEX16_1', '0000:01:00.0']);
  assert.deepEqual([partName('NVIDIA GeForce RTX 3090 · Slot 27'), partName('System memory'), partName('RTX 5090 · PCIEX16_1')],
    ['NVIDIA GeForce RTX 3090 · Ranura 27', 'Arbeitsspeicher', 'RTX 5090 · PCIEX16_1']);
});

test('a screen’s layout: the copy of a built-in one is saved under its English name, and shown in the language on show', () => {
  setLanguage('de', { ...readingsDe, ...shellDe });
  assert.equal(ownLayout('Twin rings'), 'Twin rings (yours)');
  assert.equal(builtInOf(ownLayout('Twin rings')), 'Twin rings');
  assert.equal(layoutName('Twin rings'), readingsDe['readings.layouts']['Twin rings']);
  assert.equal(layoutName('Twin rings (yours)'), `${readingsDe['readings.layouts']['Twin rings']} (deins)`);
  assert.equal(layoutName('Mein Layout'), 'Mein Layout');
});

test('why a game has no data: said in the language on show, word for word the service’s', () => {
  const games = rust('candela-games/src/wt/mod.rs', 'candela-games/src/sources/http_poll.rs', 'candela-games/src/sources/http_push.rs',
    'candela-games/src/sources/udp.rs', 'candela-games/src/sources/memory.rs', 'candela-games/src/sources/tcp.rs', 'candela-games/src/sources/pipboy.rs', 'candela-games/src/sources/file.rs', 'candela-games/src/sources/script.rs');
  const service = shape(games.replaceAll('{:.1}', '{}')
    .replaceAll('/api/adapters/{id}/push', '{}').replaceAll('udp://{}', '{}').replaceAll('tcp://{}', '{}'));
  for (const [key, text] of Object.entries(catalogue()['games.diagnostics'])) assert.ok(service.includes(shape(String(text))), `${key}: ${text}`);
  setLanguage('de', gamesDe);
  assert.equal(diagnosticText('waiting for cs2.exe to run'), 'wartet, bis cs2.exe läuft');
  assert.equal(diagnosticText('the game has no shared memory called $R3E (yet)'), 'das Spiel hat (noch) keinen gemeinsamen Speicher namens $R3E');
  assert.equal(diagnosticText('waiting for f1_25.exe to run, then listening on udp://127.0.0.1:20777'), 'wartet, bis f1_25.exe läuft, und hört dann auf udp://127.0.0.1:20777');
  assert.equal(diagnosticText('no data within 5 s: is the game set up to send to /api/adapters/minecraft/push?'), 'seit 5 s keine Daten: Ist das Spiel so eingerichtet, dass es an /api/adapters/minecraft/push sendet?');
  assert.equal(diagnosticText('tcp://127.0.0.1:20777: connection refused (the game is not running, or its data output is off)'),
    'tcp://127.0.0.1:20777: Verbindung abgelehnt (das Spiel läuft nicht oder seine Datenausgabe ist aus)');
  assert.equal(diagnosticText('receiving on udp://0.0.0.0:4444: in use'), 'receiving on udp://0.0.0.0:4444: in use');
});
