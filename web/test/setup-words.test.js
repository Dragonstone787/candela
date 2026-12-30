// What Setup and the uninstaller say about Candela's own pages: they name a page and
// what is on it as the website does, in every language
// (app/candela-setup/src/words/setup.rs and uninstall.rs).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = (/** @type {string} */ path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const LANGS = ['en', 'de', 'fr', 'es', 'pt-BR'];

/** Setup's texts, by their name there: English, German, French, Spanish, Portuguese. */
const SETUP = Object.fromEntries(['setup', 'uninstall'].flatMap((file) =>
  [...read(`../../app/candela-setup/src/words/${file}.rs`).matchAll(/^ {4}([A-Z_]+) = \[([\s\S]*?)\];/gm)]
    .map(([, name, texts]) => [name, [...texts.matchAll(/"((?:[^"\\]|\\.)*)"/g)]
      .map((m) => m[1].replaceAll('\\u{a0}', '\u{a0}').replaceAll('\\"', '"'))])));

/** Message `key` of `scope` in the five languages, with its `english`. */
async function message(/** @type {string} */ scope, /** @type {string} */ key, /** @type {string} */ english) {
  const others = await Promise.all(LANGS.slice(1).map(async (lang) =>
    (await import(`../js/i18n/${lang}/${scope.split('.')[0]}.js`)).default[scope][key]));
  return [english, ...others];
}

const SETTINGS = ['settings', 'title', 'Settings', 'pages/settings.js'];
const GENERAL = ['shell.settings', 'general', 'General', 'pages/settings/search-index.js'];
const WITH_WINDOWS = ['settings.system', 'withWindows', 'Start with Windows', 'pages/settings/system.js'];

test('Setup names Candela’s pages as the website does', async () => {
  for (const [name, ...places] of /** @type {[string, ...string[][]][]} */ ([
    ['TASK_NOT_MOVED', SETTINGS, GENERAL, WITH_WINDOWS],
    ['TASK_STILL_OLD', SETTINGS, GENERAL, WITH_WINDOWS],
    ['LIBRARY_NAMED', ['shell', 'page.games', 'Games', 'shell/words.js'],
      ['games.integrations', 'title', 'Game lighting', 'pages/games-integrations.js']],
    ['PLUGIN_STAYS', ['shell', 'page.audio', 'Audio', 'shell/words.js'],
      ['audio.lib.micfx', 'action.remove', 'Remove from this device', 'lib/micfx.js']],
    ['LAYOUTS_STAY', ['shell', 'page.keyboard', 'Keybinds', 'shell/words.js'],
      ['keyboard', 'layouts', 'Layouts', 'pages/keyboard.js']],
  ])) {
    assert.equal(SETUP[name]?.length, 5, name);
    for (const [scope, key, english, file] of places) {
      assert.ok(read(`../js/${file}`).includes(`'${english}'`), `${file} has ${english}`);
      (await message(scope, key, english)).forEach((label, i) => {
        assert.ok(SETUP[name][i].includes(label), `${LANGS[i]}: ${name} names ${JSON.stringify(label)}: ${SETUP[name][i]}`);
      });
    }
  }
});

test('Setup names the tray menu’s item as the menu does', () => {
  const menu = /const AUTOSTART: Text = \[([\s\S]*?)\];/.exec(read('../../app/candela-app/src/words/menu.rs'))?.[1] ?? '';
  const items = [...menu.matchAll(/"([^"]*)"/g)].map((m) => m[1]);
  assert.equal(items.length, 5);
  items.forEach((item, i) => assert.ok(SETUP.ELSEWHERE[i].includes(item), `${LANGS[i]}: ${item}`));
});
