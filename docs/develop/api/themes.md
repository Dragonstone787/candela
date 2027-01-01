# Themes and appearance

The web interface's colour themes and how it looks (Settings → Appearance). There are three kinds of themes: Candela's
own (`candela-light`, `candela-dark` and `candela-hc`, high contrast), the ones that ship with Candela (T3 Code's twelve
and fourteen VS Code themes, see THIRD-PARTY-NOTICES.md), and the user's own, one file each in `themes/` beside the
configuration file. Every screen can read them. Changes, imports and Open VSX work only from the PC Candela runs on,
like the other settings.

`GET /api/themes`

```json
{
  "themes": [
    { "id": "candela-dark", "origin": "builtin", "name": "Candela Dark", "type": "dark",
      "family": "Candela", "pair": "candela-light", "css": false,
      "colors": { "editor.background": "#0f1115ff", "foreground": "#e6e8ebff" } },
    { "id": "dracula", "origin": "bundled", "name": "Dracula", "type": "dark", "licence": "MIT",
      "copyright": "Copyright (c) 2016 Dracula Theme",
      "source": { "publisher": "dracula-theme", "extension": "theme-dracula", "version": "2.25.1",
                  "url": "https://open-vsx.org/extension/dracula-theme/theme-dracula",
                  "sha256": "f4d8c28f…", "file": "theme/dracula.json" },
      "css": false, "colors": { "editor.background": "#282a36ff" },
      "palette": [ { "hex": "#282a36", "count": 9, "syntax": false } ] }
  ],
  "problems": [ { "file": "broken.json", "why": "not valid JSON: a key is missing at line 3, column 5" } ],
  "gen": 4
}
```

- `origin`: `builtin`, `bundled` or `user`. `type`: `dark`, `light`, `hc` (high contrast on dark) or `hcLight`. The list
  starts with Candela's own, then come T3 Code's themes, the VS Code themes that ship with Candela, and the user's. T3
  Code's are those with `source.extension` `t3code`.
- `pair` and `family`: a light theme and a dark theme that go together, such as Candela Light and Candela Dark, are a
  pair. `pair` is the other theme's id and `family` the pair's name (`Candela`, `Catppuccin`, `T3 Code`).
  - Both fields are only there when both themes are, each names the other as its `pair` in its file, and one is light
    (`light`, `hcLight`) and the other dark (`dark`, `hc`).
  - The family is the one the light theme's file gives, else the dark theme's, else the light theme's name without
    "Light" and "Dark".
  - The themes that ship with Candela come in pairs where their makers made both halves: Candela, T3 Code, T3 Chat,
    Grove, Ocean, Ember, Iris, Catppuccin, GitHub, Solarized, Rosé Pine and Gruvbox.
- `colors`: in the file's order, each `#rrggbbaa`. A theme keeps only the keys Candela reads or writes. Those are the VS
  Code keys of `crates/candela-daemon/src/themes/keys.txt` and Candela's own key of each colour role (`candela.accent`,
  `candela.status.ok`, …). The page turns them into its colour roles (`web/js/theme/engine.js`).
- `palette`: the theme's colours in the order they first appear, each with how often the theme uses it (`count`). They
  are read from all of the theme's colours when it is imported, token colours and every key included. There are at most
  512, and past that the most used ones are kept. `syntax` marks colours of code. Candela's own themes have no palette,
  so the page reads their colours from `colors`.
- `css`: whether the theme has custom CSS (`GET /api/themes/{id}/css`).
- `problems`: the user's files that can't be used, and why. Every file is checked each time it is read. These can't be
  used:
  - a file whose name isn't an id (`^[a-z0-9][a-z0-9-]{0,47}$` and `.json`) or is one of Candela's
  - a link, a FIFO or anything but a plain file
  - a file over 650 KB, or one that isn't a theme
  - files past the first 32 (by name) or past 2 MB together
- `gen` counts the changes since the service started.

`GET /api/themes/{id}` returns one theme, as in the list, or 404 if there is none. `GET /api/themes/{id}/css` returns a
Candela theme's custom CSS as `text/css`, or 404 when it has none. The page checks the CSS again before it applies it,
in a layer of its own, and removes everything in it that could load a file (see [Themes](../themes.md#custom-css)).

`PUT /api/themes/{id}` (this PC only) saves a theme of the user's, new (201) or replaced (200), and answers with the
theme as saved. The body is a theme file in VS Code's format (`name`, `type`, `colors`) with Candela's own fields:
`family`, `pair`, `palette`, `licence`, `copyright`, `source` and `candela: {"css": "…"}`. The file is written whole or
not at all (written beside the old one, then renamed).

- The id has lowercase letters, digits and `-`, at most 48 characters (400 otherwise). Some ids give 403: those of
  Candela's own and the bundled themes, and the names `system`, `default`, `import`, `openvsx`, `safe`, `new`, `con`,
  `prn`, `aux`, `nul`, `com1`–`com9` and `lpt1`–`lpt9`.
- `name`: 1 to 48 characters. Control and text-direction characters are left out.
- `family`: at most 48 characters, cleaned like `name`. `pair`: a theme's id (400 `pair: "../x" is not a theme id`
  otherwise). The pair shows in `GET` once that theme names this one back.
- `colors`: 1 to 1000. Keys Candela doesn't read are left out. A colour is `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`,
  `color(srgb r g b)` or `color(display-p3 r g b)`, the last two also with `/ alpha`. Display P3 is clipped to sRGB. Any
  other value gives 400 `editor.background: "url(x)" is not a colour`.
- `palette`: at most 512. `licence` has at most 64 characters, `copyright` 400 and the details of `source` 200 each.
  `source.url` must be `https`, `source.sha256` 64 hex digits.
- Custom CSS (`candela.css`): at most 100 000 characters and no NUL.
  - It may not load files. `@import`, `image-set()`, `src()` and a `url()` other than `data:` or `#id` give 400 `the
    custom CSS loads files: remove @import, image-set(), src() and every url() that isn't data: or #id`. Text in strings
    and comments doesn't count.
  - A `}` that closes nothing would let the rules after it out of the theme's layer, so it gives 400 `the custom CSS has
    a } with no { before it, on line 3`.
  - The same check runs when a theme file is imported and when the files in `themes/` are read.
- The user can have at most 32 themes, 2 MB together. More gives 409 `Candela keeps at most 32 themes of yours: delete
  one first`.

`DELETE /api/themes/{id}` (this PC only) answers `{"deleted": "mine"}`. If it was the theme for light or dark, Candela
Light or Dark takes its place, and its changed parts go too. Candela's own and the bundled themes give 403.

## Importing

`POST /api/themes/import?name=<the file's name>` (this PC only) takes the file as the body: a VS Code theme (`.json`,
comments and trailing commas allowed, at most 256 KB) or an extension package (`.vsix`, at most 20 MB; more gives 413).
Nothing is saved until the user picks:

```js
{
  "import": "c5b96fe68484b71db87b5ffb1ef9f9b0",
  "themes": [
    { "index": 0, "origin": "user", "name": "GitHub Light Default", "type": "light", "licence": "MIT",
      "source": { "publisher": "GitHub", "extension": "github-vscode-theme", "version": "6.6.1",
                  "sha256": "0f6efa42…", "file": "themes/light-default.json" },
      "css": false, "colors": { … }, "palette": [ … ], "family": "GitHub Default", "pair": 3 }
  ],
  "skipped": [ { "file": "Broken Theme", "why": "it has no editor background" } ],
  "notes": [ "The theme includes another file (./base.json), which only its extension package has: the colours of that file are left out." ]
}
```

- `pair`: here, the place of the theme's other half in this list, for a light theme that of the dark one. A pair is the
  package's one light and one dark theme whose names are the same without the words "Light" and "Dark". `family` is that
  name: "GitHub Light Default" and "GitHub Dark Default" give "GitHub Default". A theme without a pair has neither.
- `skipped`: themes of the package that can't be read. The others still can.
- `notes`: what a lone file leaves out.

A theme needs `editor.background` (or `editorPane.background`). Its type comes from the package (`uiTheme`), else the
file's `type`, else its background. `include` is followed inside a package, and `tokenColors` may name a TextMate theme
(`.tmTheme`) there.

A package is read in the service only, and nothing in it is ever run. These limits hold:

- At most 5000 entries and 100 MB unpacked, with each entry compressed at most 200 to 1. No ZIP64 and no archive split
  across disks.
- Every path is relative and inside the package: no `..` out, no leading `/` or `\`, no drive letter, no NUL. No two
  entries have the same path, and links are never read.
- At most 100 themes, of which you tick the ones to keep, 320 theme files read in all and 2000 token rules, with each theme file at most 256 KB. Includes go
  at most 8 deep and never in a circle.

One import (or install) runs at a time, and another gives 409.

`POST /api/themes/import/{import}` (this PC only) with `{"pick": [0, 3]}` saves the themes picked under new ids made
from their names (`github-light-default`, then `-2`, `-3`, …) and answers `{"ids": ["github-light-default", …]}`.

- When both halves of a pair are picked, each file names the other's new id as its `pair` and keeps the `family`, so
  `GET /api/themes` lists them as a pair. A half picked alone is saved without either.
- A pick that isn't in the import gives 400, and the import still waits. When the picks don't all fit (32 themes), none
  is saved (409).
- Once its themes are saved, the import is used up. It also ends after 15 minutes or when another import starts (404
  `that import is over: open the file again`).

## Open VSX

The service contacts open-vsx.org only for these two requests, when the user searches or installs. The page never does.

`GET /api/themes/openvsx/search?q=dracula` (this PC only) returns Open VSX's colour themes for the words, at most 8, the
most downloaded first. Only those Candela can install are listed: under an open licence (0BSD, Apache-2.0, BSD-2-Clause,
BSD-3-Clause, CC0-1.0, ISC, MIT, MPL-2.0 or Unlicense), with colour themes in their manifest, and with no other licence
there. The service looks at 16 extensions, and at 16 more when fewer than 8 of them are left. `closed` counts the ones
it left out because their licence isn't an open one. The words, at most 100 characters, go to open-vsx.org.

```json
{ "extensions": [ { "namespace": "dracula-theme", "name": "theme-dracula",
    "display_name": "Dracula Theme Official", "description": "The official Dracula Theme…",
    "version": "2.25.1", "licence": "MIT", "downloads": 483792,
    "source_url": "https://github.com/dracula/visual-studio-code.git" } ],
  "closed": 3 }
```

`POST /api/themes/openvsx/install` (this PC only) with
`{"namespace": "dracula-theme", "name": "theme-dracula", "version": "2.25.1"}` downloads the package (at most 20 MB, 2
minutes). The service checks its SHA-256 against the one Open VSX publishes, and that the package's own manifest names
the same extension and version, and the same licence or none. Then it answers like an import. Open VSX's errors, and a package that isn't
what it says, give 502 with the reason. Each request to open-vsx.org has 10 seconds, https only.

## Appearance

`GET /api/appearance`

```json
{
  "mode": "system", "light": "candela-light", "dark": "candela-dark",
  "light_from": "07:00", "dark_from": "19:00", "accent": "theme", "exact": [], "custom_css": true, "lighting_from_theme": false, "density": "comfortable", "language": "",
  "parts": { "dracula": { "candela.accent": "#ff79c6ff" } },
  "system": { "dark": true, "accent": "#0078d4ff", "high_contrast": false },
  "lighting": "#ff2a00", "led_accent": "#267bff"
}
```

- `mode`: `system`, `light`, `dark` or `time`. `system` follows Windows on this PC and, on another computer or a phone,
  that device. `time` is light from `light_from` until `dark_from` and dark the rest of the day, by the clock of the
  device looking.
- `light` and `dark`: the theme for each. One that is gone reads as Candela Light or Dark.
- `light_from`, `dark_from`: the times of day of the `time` mode, `HH:MM` (00:00 to 23:59), `07:00` and `19:00` at
  first. They are kept in the other modes. A `PUT` that would make them equal gives 400. `6:45` is saved as `06:45`.
- `accent`: `theme` (the theme's own), `windows` (Windows' accent colour), `graphite` (no hue) or `lighting` (the main
  colour of the lighting, `lighting` below). The web interface makes an accent from Windows or the lighting readable.
- `exact`: themes shown with their own colours. Only status colours and text on the accent are still made readable,
  since they carry warnings.
- `custom_css`: whether the custom CSS of Candela themes applies.
- `lighting_from_theme`: the Lighting page offers the theme's colours.
- `density`: `comfortable` or `compact`. A touch screen shows comfortable sizes either way.
- `language`: the web interface's language, a language tag such as `de` or `pt-BR`. With `""` (at first) it is the
  language of the browser if the web interface has it, else English. A tag without a translation shows English. Anything
  that isn't a language tag gives 400.
- `parts`: colours changed in Settings, by theme: Candela's own keys (`candela.*`) with `#rrggbbaa`. At most 64 themes
  and 128 parts each. Any theme can be changed this way, Candela's own too.
- `system`: this PC's light or dark mode, accent colour and high contrast, as Windows has them. `null` where they can't
  be read (not on Windows).
- `lighting`: the main colour of the lighting running now, `#rrggbb`, or `null` when it has none. It is described below.
- `led_accent`: the accent as the LEDs show it, `#rrggbb`. Layers in the accent colour use it, and so do `still` devices
  whose lighting moves without a colour of its own. It is also described below.

`lighting` comes from the scene, not from the LEDs. It is taken from the layer that shows most, which is the top one
that is on, lights every device and covers the layers under it. If none covers, it is the lowest. If that layer has no
colour, the first one above it that has one counts. Layers in the accent colour (`accent`, see [Scene](scene.md)) don't
count, so the accent never follows itself.

A solid colour or a sweep gives its colour, and breathing, a chase, rain or twinkles the first colour with a hue. A
palette, also a sound effect's, gives its most colourful colour of the hue most of it has. White, greys, black, a
rainbow, the screen and random twinkles give `null`. While `accent` is `lighting` and a page is connected, a change goes
out within a second as an `appearance` message.

`led_accent` is the accent that `accent` says, with the same hue at full brightness and strongly saturated. Graphite,
white and greys are white. The theme's accent is that of the theme for light or dark, whichever the mode has on this PC
(light if the mode is `system` and that isn't known). If there is no accent from Windows or the lighting, the theme's is
used. While something shows it, a change goes out as an `appearance` message.

`PUT /api/appearance` (this PC only) takes any of the fields above but `system`, `lighting` and `led_accent`, and
answers like `GET`. `parts` goes by theme, and `null` clears a theme's parts. An unknown field, a theme that isn't
there, a key that isn't one of Candela's own or a value that isn't a colour gives 400 and changes nothing.

`POST /api/appearance/reset` (this PC only) goes back to settings that can't hide anything: mode `system`, Candela Light
and Dark without changed parts, the themes' own accent, and custom CSS off. Themes, the other themes' parts and the
times of the `time` mode stay. It answers like `GET`. The web interface's Ctrl+Shift+Alt+R, the tray menu's Reset theme
and `candela theme reset` send it. While the service is stopped, `candela theme reset` changes the configuration file
instead.

`GET /api/system/appearance` returns `system` alone.

Changes go to live clients (see [Live updates](README.md#live-updates)).
