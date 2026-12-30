// What administrator rights are for, as the tray app's questions, Setup, the Devices page and
// Settings › This PC say it: the same four things in the same order, in every language. Who
// answers "without" has to know that more than RAM lighting goes.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = (/** @type {string} */ path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const LANGS = ['en', 'de', 'fr', 'es', 'pt-BR'];
const NEEDS = [
  ['RAM lighting', 'motherboard fan', 'CPU temperature', 'graphics card tuning'],
  ['RAM-Beleuchtung', 'Mainboard-Lüfter', 'CPU-Temperatur', 'Grafikkarten-Tuning'],
  ['éclairage de la RAM', 'ventilateurs de la carte mère', 'température du CPU', 'réglage de la carte graphique'],
  ['iluminación de la RAM', 'ventiladores de la placa base', 'temperatura de la CPU', 'ajuste de la tarjeta gráfica'],
  ['iluminação da RAM', 'ventoinhas da placa-mãe', 'temperatura da CPU', 'ajuste da placa de vídeo'],
];

/** The five texts of a `const NAME: Text = [...]` in a Rust file of the tray app. */
const rust = (/** @type {string} */ text, /** @type {string} */ name) =>
  [...new RegExp(`const ${name}: Text = \\[([\\s\\S]*?)\\];`).exec(text)?.[1].matchAll(/"((?:[^"\\]|\\.)*)"/g) ?? []].map((m) => m[1]);

/** Message `key` of `scope` in the five languages; the English is in `file`. */
async function message(/** @type {string} */ file, /** @type {string} */ scope, /** @type {string} */ key) {
  const english = new RegExp(`^\\s*${key}: '((?:[^'\\\\]|\\\\.)*)'`, 'm').exec(read(`../js/${file}`))?.[1];
  const others = await Promise.all(LANGS.slice(1).map(async (lang) =>
    (await import(`../js/i18n/${lang}/${scope.split('.')[0]}.js`)).default[scope][key]));
  return [english, ...others];
}

function namesAll(/** @type {string} */ where, /** @type {(string|undefined)[]} */ texts) {
  assert.equal(texts.length, 5, where);
  texts.forEach((text, i) => {
    const at = NEEDS[i].map((thing) => text?.indexOf(thing) ?? -1);
    assert.ok(at.every((n, j) => n >= 0 && (j === 0 || n > at[j - 1])), `${where}, ${LANGS[i]}: ${JSON.stringify(text)}`);
  });
}

test('every place that asks for administrator rights or does without names what they are for', async () => {
  const tray = read('../../app/candela-app/src/words/messages.rs');
  for (const name of ['ASK_ADMIN', 'ASK_PLAIN', 'ASK_WITHOUT_RIGHTS']) namesAll(name, rust(tray, name));
  namesAll('Setup', read('../../app/candela-setup/src/words/setup.rs').split('\n').filter((l) => l.includes('(RAM') || l.includes('(éclairage') || l.includes('(ilumina')));
  namesAll('noAdmin', await message('pages/devices/notices.js', 'devices.notices', 'noAdmin'));
  namesAll('modeUserText', await message('pages/settings/system.js', 'settings.system', 'modeUserText'));
  namesAll('adminHelp', await message('pages/settings/system.js', 'settings.system', 'adminHelp'));
});
