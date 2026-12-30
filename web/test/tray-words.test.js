// What the website says about the menu of Candela's icon on Windows: it names an item
// as the menu does, in every language (app/candela-app/src/words/menu.rs).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = (/** @type {string} */ path) => readFileSync(new URL(path, import.meta.url), 'utf8');

/** The menu's texts, by their name there: English, German, French, Spanish, Portuguese. */
const MENU = Object.fromEntries([...read('../../app/candela-app/src/words/menu.rs')
  .matchAll(/const ([A-Z_]+): Text = \[([\s\S]*?)\];/g)]
  .map(([, name, texts]) => [name, [...texts.matchAll(/"([^"]*)"/g)].map((m) => m[1])]));
const LANGS = ['en', 'de', 'fr', 'es', 'pt-BR'];

/** Message `key` of `scope` in the five languages; the English is in `file`. */
async function message(/** @type {string} */ file, /** @type {string} */ scope, /** @type {string} */ key) {
  const quoted = key.replace(/\W/g, '\\$&');
  const english = new RegExp(`^\\s*'?${quoted}'?: '((?:[^'\\\\]|\\\\.)*)'`, 'm').exec(read(`../js/${file}`))?.[1];
  assert.ok(english, `${file} has ${key}`);
  const others = await Promise.all(LANGS.slice(1).map(async (lang) =>
    (await import(`../js/i18n/${lang}/${scope.split('.')[0]}.js`)).default[scope][key]));
  return [english, ...others];
}

test('a page that sends you to the menu of Candela’s icon names the item as the menu does', async () => {
  for (const [file, scope, key, item] of [
    ['editors/lcd-windows.js', 'screens.window', 'onWindowsText', 'SCREENS'],
    ['pages/settings/appearance.js', 'settings.appearance', 'resetHelp', 'RESET_THEME'],
    ['pages/settings/system.js', 'settings.system', 'trayIconOff', 'QUIT'],
  ]) {
    assert.equal(MENU[item]?.length, 5, item);
    (await message(file, scope, key)).forEach((text, i) => {
      assert.ok(text.includes(MENU[item][i]), `${LANGS[i]}: ${JSON.stringify(text)} names ${JSON.stringify(MENU[item][i])}`);
    });
  }
});

test('what the website and the menu both do has one name', async () => {
  for (const [file, scope, key, item] of [
    ['pages/settings/system.js', 'settings.system', 'withWindows', 'AUTOSTART'],
    ['pages/gpu.js', 'performance', 'toStock', 'GPU_STOCK'],
    ['pages/settings/updates.js', 'settings.updates', 'quit', 'QUIT_ALL'],
    ['alert-notice.js', 'shell.alerts', 'shutdown.cancel', 'CANCEL_SHUTDOWN'],
  ]) {
    (await message(file, scope, key)).forEach((text, i) => {
      // ("Quit Candela (hand devices back)", "Cancel the shutdown ({time})")
      assert.equal(MENU[item][i].replace(/ \(.*\)$/, ''), text, LANGS[i]);
    });
  }
});
