# The web interface

Everything you see of Candela is a web page that the service serves from the folder `web/`. It's plain JavaScript and
CSS without a build step, so the browser gets the files as they are. Two small libraries are in the repository:
[Lit](https://lit.dev) for templates and Preact Signals for live values.

## Try it

Start the demo with `--web-dir web` as in [Building](building.md#run-the-demo). Then open `web/js/pages/home.js`, change
the text of `title` and reload the page to see it.

This doesn't work with an installed Candela, because there the files are inside the program.

## What is where

| In `web/` | What |
|---|---|
| `js/main.js` | The start, which registers every page |
| `js/pages/` | One module for each page, loaded when you open it for the first time |
| `js/kit/` | Buttons, sliders, dialogs, graphs and other components |
| `js/editors/` | Editors that several pages use |
| `js/lib/` | Functions that don't touch the page, so they're easy to test |
| `js/shell/` | Everything around the pages: navigation, header, banners, search |
| `js/base/` | What all components are based on |
| `js/state.js` | Live values: connection, status, sensors |
| `js/i18n/` | Translations |
| `css/` | `tokens.css` with the colours and sizes, then one file for each page and component |
| `vendor/` | Lit and Signals, unchanged |

Older pages build their elements with a helper called `h()`, and newer ones use Lit. Please use Lit and the kit for new
code.

## A component

```js
// @ts-check
import { CdElement } from '../base/element.js';
import { html } from '../base/lit.js';
import { messages } from '../lib/i18n.js';
import { followSensors, sensors } from '../state.js';
import '../kit/card.js';

const t = messages('home.hottest', {
  title: 'Hottest',
  value: '{name}: {degrees} °C',
  none: 'Nothing above {degrees} °C',
});

class CdHottest extends CdElement {
  static properties = { from: { type: Number } };

  constructor() {
    super();
    this.from = 60;
  }

  connectedCallback() {
    super.connectedCallback();
    followSensors(this.life);                // asks for the sensors as long as it is on the page
  }

  render() {
    const top = (sensors.value?.readings ?? [])   // reading a signal: it renders again when it changes
      .filter((r) => r.kind === 'temperature' && (r.value ?? 0) >= this.from)
      .sort((a, b) => (b.value ?? 0) - (a.value ?? 0))[0];
    const text = top
      ? t('value', { name: top.label, degrees: Math.round(top.value ?? 0) })
      : t('none', { degrees: this.from });
    return html`<cd-card heading=${t('title')}>${text}</cd-card>`;
  }
}
customElements.define('cd-hottest', CdHottest);
```

`CdElement` draws right into the page instead of a shadow root, so the normal style sheets work.

If you read a signal's `.value` in `render()`, the component renders again whenever the value changes. Don't write to a
signal while rendering.

`this.life` is an `AbortSignal` that ends when the element leaves the page. Pass it to every listener, timer and
request, or they'll keep running after the page is closed.

Set properties in the constructor and not as class fields, because a class field would hide the property that Lit
defines.

## Rules

Tests check most of these rules.

- Build pages from the kit and don't make your own buttons or boxes. `#/kit` in a running Candela shows every component
  in every state, and there's also [a list](website-kit.md#the-kit). If you need something that isn't there, add it to
  the kit with a sample.
- Take colours from the theme with `var(--…)` from `css/tokens.css`, never `#ff0000`. Don't use gradients, glow or blur.
  LED colours only appear in drawings and swatches.
- Don't write `style="…"` in templates, because the security policy blocks it. Use a class, or `.style=${…}` for a
  calculated value.
- Put every text through `t()`, see [Translations](translations.md).
- Keep texts short. A page shows labels and values, and explanations go behind the "?" (`cd-help`) or into the user
  guide.
- Pages fill the window and adapt to their own width with container queries. Look at your page at 390, 1280 and 1920
  pixels.
- Everything has to work with the keyboard. Controls need a name, rows that open something are buttons, and Escape
  closes what's open.
- The "⋯" and the right click show the same menu, with `actions()` from `kit/menu.js`.
- Addresses, tokens and serial numbers go through `cd-secret`, so that people don't share them in a screenshot.
- Only ask the service for what is visible.

## How to

### Add a file

Add new modules and style sheets to `crates/candela-daemon/src/web/assets.rs`, because only the files listed there get
into the program. A test fails until you do. Style sheets also need a line in `web/app.css`, in their layer.

Import with relative paths like `../kit/tabs.js`, not `/js/kit/tabs.js`, so that the browser gets all files from the
same version.

### Add a setting

1. Add the field to the service's settings with a default ([where settings live](architecture.md#where-settings-live)).
2. Add a row to the right module in `js/pages/settings/`. For an on/off setting that's
   `switchRow({ id, heading, help, path })`, which saves by itself and shows Saved and Undo.
3. Put it on a tab (`tab-general.js`, `tab-pc.js`, `tab-connections.js`, `tab-updates.js` or `tab-expert.js`).
4. Add the setting to `search-index.js` so that the search finds it. A test opens every entry in a browser.

### Add a page

1. Write the module in `js/pages/`. It has to set `PAGES.<name>`.
2. Call `registerPage` in `main.js`.
3. Add the page to `NAV` in `js/shell/pages.js`, and its name to `js/shell/words.js`.
4. Add the module to `assets.rs`.

`<cd-page heading=…>` gives your page the title, the actions and the tabs that all pages have.

### Add something to the search

Use `registerSearchProvider({ id, group, items })` from `js/shell/search.js`.

### Show a device

The service sends a [drawing](devices/led-layouts-and-drawings.md) in millimetres, and `cd-device-art` shows it with
live LEDs.

## Talk to the service

```js
import { api } from '../lib/api.js';
const status = await api.get('/api/status');
await api.patch('/api/settings', { fps: 30 });
```

All routes are in [The HTTP API](api/README.md). You don't have to request live values, because they come over a
WebSocket and are already in `state.js`. An older service may not have your route yet, so treat a 404 as "not there" and
not as an error.

Another window, a phone or the service may change the same thing meanwhile. A route that takes a whole list (saved
looks, rules, dashboards, a game's reactions, kept screen layouts and themes) is saved with `saveMerged` from
`js/lib/list-change.js`: it reads the list again right before and puts in only this page's change, by name or id, and
one window's saves go one after the other. Each time the live connection opens again, also after the page was in the
background, `core.js` says `reconnected`: a page loads again what it shows, without touching a field or dialog in use.

## Before you send it

```sh
npm --prefix web ci          # once
npm --prefix web run check
```

The second command runs ESLint, checks the types in files that start with `// @ts-check`, and runs the tests. The
browser tests are explained in [Testing](testing.md#the-web-page). Then look at your page once more in light and dark.

If you want to know more:

- [Kit, layout and themes](website-kit.md) has all the details about components, colours and layers
- [Pages, frame and Settings](website-frame.md) is about loading, the header, banners, search and menus
