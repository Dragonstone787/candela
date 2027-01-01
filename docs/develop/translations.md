# Translations

Candela speaks English, German, French, Spanish and Brazilian Portuguese. Everything except English was translated with
AI, and nobody who speaks the language has checked every line yet. If you find something that sounds wrong, please
correct it. That's the easiest change you can make to Candela.

## Correct a text

1. Search for it, for example with `grep -rn "the wrong words" web/js/i18n/de/ crates/candela-daemon/src app/*/src`.
2. Change the text between the quotes. Leave names in braces such as `{name}` alone.
3. Start the [demo](fake-devices.md#the-demo), choose the language under **Settings › General › Language** and look at
   it.
4. Run `npm --prefix web run check` and send the change.

If you don't use git, just open an issue. Tell us the page, the text and what it should say.

## Style

Keep a translation as short and plain as the English, and don't turn a label into a sentence. German uses *du*, French
*vous*, Spanish *tú* and Brazilian Portuguese *você*. Check that the text still fits, because German often needs more
room than English.

Some things stay as they are: product names, units, device names, names a board gives its own sensors ("Chassis 1",
"Tctl"), error messages from the API, and the log.

Be exact with texts about settings, drivers and administrator rights, and ask if you're not sure what one means.

## How it works

The English text is in the code, at the top of the module that shows it:

```js
const t = messages('cooling', {
  title: 'Cooling',
  speed: 'Speed: {rpm} rpm',
  fans: { none: 'No fans', one: '{n} fan', other: '{n} fans' },
});

t('speed', { rpm: 1200 });   // Speed: 1200 rpm
t('fans', { n: 3 });         // 3 fans
```

Each translation is in the file for its area and has the same keys:

```js
// web/js/i18n/de/cooling.js
export default {
  cooling: {
    title: 'Kühlung',
    speed: 'Drehzahl: {rpm} U/min',
    fans: { none: 'Keine Lüfter', one: '{n} Lüfter', other: '{n} Lüfter' },
  },
};
```

The area is the part of the name before the first dot, so `settings.general` is in `settings.js`. If a translation is
missing, the page shows the English text, and `npm --prefix web run check` names the key. For numbers you can use the plural forms of the language (`one`, `few`, `many` and
so on), and `other` always has to be there.

## If you write new texts

- Write whole sentences with placeholders instead of putting them together from pieces, because other languages have a
  different word order.
- For lists, numbers and dates there are `formatList`, `formatNumber` and `formatDate` in `js/lib/i18n.js`.
- For readings, use `fmtValue`, `fmtNum` or `fmtFixed` from `js/lib/format.js` and not `toFixed`, because some languages
  write a comma. Only the value of an `<input type="number">` needs a point, and `fieldNum` gives you that. The kit's
  number fields and those of `js/ui.js` are text fields that read a point or a comma with `readNumber` from
  `js/lib/number.js`, so use them for numbers people type.
- Call `t()` when you draw something, not at the top of a module that loads at the start. That's why a table of labels
  has to be a function or use getters.
- Each scope belongs to one module. If your page imports a module from another area, add that area to `PAGE_AREAS` in
  `web/js/language.js`.
- Use `inSentence(label)` for a label inside a sentence. It makes the label lower case, except in German, which keeps
  its capital letter.
- What gets saved stays English. A new layer is saved as "Rainbow" and shown as "Regenbogen".
- Compare ids or what the service sent, never the text on the screen.

A test finds texts in the templates that don't go through `t()`. If one has to stay there, such as a product name, write
`i18n-ignore` in that line.

## Texts from the service

Most texts of the service stay English. For those that need a translation, there are four ways.

People read alerts and [quick control](api/quick-control.md) without the page, so the service translates them itself.
Each text is a list of five with English first, in `crates/candela-daemon/src/alerts/words.rs`, `quick/words.rs` and
`osd/words.rs`. The last file is for labels on the on-screen display, so keep those short. `Lang` in `language.rs` picks
the right text and fills in `{name}`. The language is the one from **Settings › General › Language**, or the one of
Windows if that's on *Automatic*. Texts in the history stay in the language they were written in.

Names from a fixed list, for example the presets for audio and cooling, have an id, and the page has a message
`preset.<id>` for each. If the page doesn't know an id, it shows the name from the service.

For some sentences, `said(scope, 'said.', text)` in `js/lib/i18n.js` looks for the same English sentence among the
page's messages and shows its translation. `{why}` in a sentence can be another such sentence, and `{n}` is always a
number. If nothing matches, the original is shown. Device errors, the news on Home and the stream mix use this.

Long lists that only the service has go through `served(scope, text)`, where the key is the English text itself. Only
the descriptions of modules have the module's id as their key, because they're long. The lists have their own areas:
`service` (events of games, graphics cards, importing audio settings), `readings` (sensors, values, on-screen display,
built-in layouts of screens), `catalogue` (modules), `guides` (how to set up a game), `system` (drivers and programs
Candela needs) and `drivers` (options of devices and screens). What is saved or sent stays English here too.

Don't call `said` or `served` directly, because these modules do it for you:

| Texts | Module in `web/js/lib/` |
| --- | --- |
| Names of sensors, values, fans and metrics | `reading-names.js` |
| Zones of a device ("Port 1 · Fan 2") | `reading-names.js`, `zoneName(name)` |
| Built-in layouts of a screen | `reading-names.js`, `layoutName(text)` |
| Where a value comes from, or why it's missing | `reading-names.js`, `originName(text)`, `missingText(text)` |
| Modules: names, descriptions, connections, features | `module-words.js` |
| Setting up a game | `guide-words.js`, `guideText(text)` |
| Drivers and programs Candela needs, and installing them | `system-words.js` |
| Options of devices and screens: labels, choices, units, help | `device-words.js`, `optionText(text)`, `optionName(option)` |
| What a device can show while the PC sleeps | `device-words.js`, `sleepNote(text)` |
| Warnings about a setup just typed: strips longer than the edge, a layout gone | `device-words.js`, `setupWarning(text)` |
| Effects: names, descriptions, settings | `effect-catalogue.js` (area `effects`) |
| Events of games | `event-words.js` |
| Importing audio settings: what to know about the other programs, fixed reasons, unreadable files | `audio.js`, `importText(text)` |
| Importing lighting: the warning, why something is left out, how a device was matched | `lighting-import.js`, `importSaid(text)` |
| Graphics cards: warnings, reasons, results | `gpu-words.js`, `gpuSaid(text)` |
| Why a game has no data | `game-diagnostics.js` |

These tests make sure that the page and the service don't drift apart:

- `web/test/service-words.test.js` fails if the page has a text that the service doesn't use.
- `web/test/service-names.test.js` reads the Rust code and fails if the service has a new sensor, fan, value or
  on-screen display metric without a translation. If a name shouldn't be translated, put it into the list `KEEP`.
- `web/test/service-said.test.js` fails if a module, a step for setting up a game or a sentence about this PC has no
  translation. The page doesn't have the English description of a module, so `web/test/fixtures/module-abouts.json` has
  a hash of it. If you change a description, change the four translations first and then the hash. The test tells you
  which one.
- `web/test/device-words.test.js` fails if a driver has an option, a choice, a help text or a note about sleep without a
  translation, or if a translation isn't used any more. The test looks at `DeviceOption::…(` and at constants named
  `…_HELP`. If you have a table of choices somewhere else, add it to `TABLES`.

One test looks at the pages themselves. `web/test/browser/translated.test.js` opens every page of the demo, and what
its buttons open, in a German whose texts carry marks (⟦Kühlung⟧). Anything without a mark has to be a name, a unit or
a number, from the demo's own data or from the lists in that file. So it finds what no other test can: a text that
never went through `t()` or one of the modules above, wherever it comes from.

A [manufacturer's package](../makers/README.md) brings its own translations. `served` and `sensorName` use them for
what the package's own devices say, and only where Candela has no words of its own.

A device's notes on its About tab and its messages stay English.

The tests have one gap. They only notice new sentences about graphics cards once these are in the demo's recorded
answers (`web/demo/data`), because the code puts them together from pieces. Until somebody adds the sentences to
`gpu-words.js`, they show up in English.

## This site

The website and the user guide come in the same five languages. The English texts are in `site/pages/` and
`site/static/`, and the others in `site/i18n/<language>.mjs`. If you change an English text, change its translations
too. `node site/build.mjs` stops if a translation is missing or isn't used any more.

A page of the guide is translated as a whole, in `site/i18n/<language>/guide/` with the same file name. If there's no
translation, the site shows the English page and says so. The dev docs are only in English.

## The tray app

`app/candela-app/src/words/` has the same kind of lists as the service, and uses its `language.rs`: `menu.rs`,
`messages.rs` for message boxes and the start page, and `alerts.rs`.

- The app takes the language from the service (`alerts.language` in `/api/status`) and remembers it in `app.json` for
  when the service isn't running. Before it has ever heard from the service, it uses the language of Windows.
- The menu changes its language without a restart. Texts that depend on something go through `MenuView` or `ScreensMenu`
  for that, and fixed ones need a line in `TrayMenu::speak`.
- Windows' menus don't wrap, so keep items short. A test allows 45 characters.
- The page mentions menu items by name. `web/test/tray-words.test.js` fails if the two are different.
- An error has two texts (`Why`): one for the user in their language, and one in English for the log. Answers from
  Windows or the API aren't translated.

## Setup and the uninstaller

The lists for both are in `app/candela-setup/src/words/`: `steps.rs` for what is being done, `setup.rs`, `uninstall.rs`
and `problems.rs`.

- Setup and the uninstaller use the display language of Windows, or English if we don't have that language. To test
  another one, start Setup with `CANDELA_LANGUAGE` set to `de`, `fr`, `es`, `pt` or `en`.
- Each text is a `Said`, as in `say(&setup::IS_IN).with("dir", dir)`. Setup's windows show it in their language with
  `here()`, but printed text is always English, and so are the log, `--silent` and the help on the command line.
- The window measures its texts and grows with them (`layout.rs`). A long result gets a scroll bar.
- Tests fail if a language or a `{name}` is missing, if a text doesn't fit at 100 to 300 % scaling, or if the English
  mentions settings, administrator rights or "all users" and a translation doesn't. The widths of the characters are in
  `layout/tests/widths.rs`. If you use a new character, add it there.
- `web/test/setup-words.test.js` fails if Setup uses another name for a page or a button than the program does.

## Notifications

Windows cuts off titles after 63 characters and texts after 255, so a test checks the longest ones.

## Add a language

1. Add it to `LANGUAGES` in `web/js/lib/i18n.js`. With `machine: true`, Settings says that it was made with AI and asks
   for corrections.
2. Make a folder `web/js/i18n/<language>/` with a file for each area (`AREAS` in `web/js/language.js`).
3. Add the language's two texts to the inline script in `web/index.html`, which shows them if a file is missing at the
   start and nothing else could load.
4. Add the files to `crates/candela-daemon/src/web/assets.rs`.
5. Add a sixth text everywhere in `alerts/words.rs`, `quick/words.rs`, `osd/words.rs` and in the `words/` of the tray
   app and Setup, and an entry in `Lang`. The compiler tells you what's missing.
6. The website takes its languages from the same list, so from step 1 on it can't be built without
   `site/i18n/<language>.mjs`: the site's texts with their translations, as in `site/i18n/de.mjs`. Whole pages of the
   guide can follow in `site/i18n/<language>/guide/`. `node site/build.mjs /tmp/site` names every text still missing.
7. Run `npm --prefix web run check`, which compares the keys and placeholders with the English ones and lists what isn't
   translated yet.
