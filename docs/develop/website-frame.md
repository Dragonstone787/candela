# Pages, frame and Settings

This page has the details of how pages load, of everything around them, and of the Settings page. Read [The web
interface](website.md) first and come back when you need to look something up.

## How pages load

`main.js` registers each page with a function that imports its module:

```js
registerPage('sensors', () => import('./pages/sensors.js'));
```

The module sets `PAGES.sensors`. A page in Lit is one element:
`PAGES.sensors = litPage('cd-sensors-page', { title, key })` (`js/base/page.js`). The element gets the rest of the
address as its `route`. When the address changes and the key stays the same, it gets a new `route` instead of being made
again.

At the start, only the frame loads. Search, the More sheet on phones and the element of the Now block load when they're
needed. A page's address works before the page has loaded, and the old page stays until the new one is ready. If a
module can't be loaded, for example because the service was updated, Candela says so and offers to reload.

A new address starts at the top. While one scrolls, the router writes the scroll position and the focused control into
the history entry's `view`, four times a second at most (`keepView()` in `js/core.js`). Back and Forward put both back
once the page is long enough, two seconds at most, and a scroll or key of the user's on the way ends the wait. Code that
changes the address with `history.replaceState` passes `history.state` on, so this stays.

If the mouse or the keyboard rests on a link for 65 ms, its page starts loading (`preloadOnIntent()`). In the search,
the page of the selected result loads ahead too. Nothing loads just because the browser has nothing to do. If there's
unsaved work, Candela asks about it once the next page has loaded.

Whatever has to run from the start belongs in the frame and not in a page.

`test/pages.test.js` fails if a page isn't registered, if the start imports a page, or if a page shows a component that
wasn't loaded.

## The frame

The frame is in `js/shell/` and `css/shell.css`, and `startShell()` in `js/shell/app.js` starts it.

| Window | Navigation | Space at the sides |
|---|---|---|
| under 600 px | Top bar and tab bar | 16 px |
| from 600 px | Narrow rail, 84 px | 24 px |
| from 1100 px | Side navigation, 240 px | 32 px |

In a window under 1000 px high the narrow rail shows its icons without names, which its tooltip shows (`SHORT_RAIL`
in `js/shell/app.js`), and under 760 px its rows are lower still. If a navigation must scroll anyway, `CdNav` marks it
with `data-more` while more of it lies below, and its lower edge fades.

`NAV` in `js/shell/pages.js` has the icon of each page, the key that opens it after G, and its `section` (`hardware`,
`system`, `automation`), or `foot: true` if it's at the bottom next to Settings. The names are in `js/shell/words.js` as
`page.<name>`.

- If a page only exists with a module, make it `optional` and add the module to `OPTIONAL`.
- If a page is under another one, like Device capture at `#/modules/extensions/capture`, add it to `MOUNTS` in
  `js/lib/route.js`. Its header then shows the pages above it.
- If an address changes, add a line to `REDIRECTS` so that old links and notifications still work.
- `controlled` in `js/shell/machines.js` says which PC this window controls.

`test/browser/consistency.test.js` opens every address at six widths and fails if a title, an edge or a width is in a
different place. If your page really has to be different, add it to `EXCEPT` with the reason.

## The page's header

The header has the title without anything added, one sentence under it at most, and the sections of the page as tabs.
Filters and tools of a tab stay in the page, and there's no second introduction. Only the page of a module or a game may
show its state next to the title.

| Page | How to set the header |
|---|---|
| Lit | `<cd-page heading=… description=… .actions=${…} .nav=${…} .crumbs=${…}>` (`js/kit/layout.js`) |
| Older | `pageHead(title, sub, actions, { crumbs, extra })` (`js/ui.js`) |
| Anything else | `claimHeader(owner, spec)` and `releaseHeader(owner)` (`js/shell/header.js`) |

If several visible elements want the header, the last one gets it, so a view inside a page can have its own.

Actions and tabs are drawn in the header and not in the page. Use arrow functions for their handlers, because methods
that read `this` don't work there.

When somebody opens a page, the focus goes to its title. The next Tab reaches the actions and tabs.

## Banners

Use a banner for something that lasts and concerns the whole program, and a toast for something the user has just done.

`setBanner(key, { tone, heading, text, actions, dismissible, onDismiss })` from `js/shell/banners.js` shows a banner,
and `setBanner(key, null)` removes it. `tone` is `info`, `ok`, `warn`, `bad` or `safety`, and `ORDER` says which banner
comes first. The safety banner is above everything, even an open dialog.

## Search

The search opens with Ctrl+F, Ctrl+K or the button, and finds pages, tabs, settings, devices, sensors and actions. Press
Ctrl+F twice for the browser's own search. This is how a page adds something:

```js
import { registerSearchProvider } from '../shell/search.js';
const remove = registerSearchProvider({
  id: 'cooling', group: 'devices',
  items: async () => [{ title: 'CPU fan', sub: 'Cooling', keywords: ['curve', 'rpm'],
    href: '#/cooling', reveal: 'fan-cpu' }],
});
```

`items` is a list or a function that is called each time the search opens. Each item has a `title` and can have `sub`,
`keywords`, `icon` and `shortcut`. An item either opens an `href`, where `reveal` is the id of the element to scroll to,
or does something with `run`.

The groups are `pages`, `devices`, `sensors`, `settings` and `actions`. If you register a provider with the same `id`
again, it replaces the first one. That's also how a page can replace the frame's own providers from
`js/shell/providers.js`.

The words can be in any order, and each one has to match the start of a word (`js/lib/search.js`). The best result
stands alone on top and is chosen, so Enter opens it. The groups follow in the order of their best result (`arrange()`
in `js/shell/search.js`). A reading found by search opens `#/monitor/reading/<id>`, which opens its card and marks its
row, and an item's `copy` gives it a Copy button and Ctrl+C.

## Context menus

A right click, Shift+F10 or the Menu key opens the same menu as the "⋯", so you only write the menu once:

```js
import { actions, copyValue, menuItems } from '../kit/menu.js';

const menu = { name: fan.name, items: () => [
  { label: t('open'), icon: 'fan', href: coolingHref(fan) },
  { label: t('rename'), icon: 'edit', run: () => rename(fan) },
  copyValue(`${fan.rpm} rpm`),
  { separator: true },
  { label: t('remove'), icon: 'trash', danger: true, run: () => remove(fan) },
] };
html`<li class="row" ${actions(menu)}>…
  <cd-menu label=${t('more', { name: fan.name })} .items=${menuItems(menu)}>
    <cd-button small ghost icon-only icon="more" label=${t('more', { name: fan.name })}></cd-button>
  </cd-menu></li>`;
```

`items` can be a function, which is called when the menu opens. If the function returns nothing, the surrounding element
is asked for its menu. For an element made with `h()`, use `setActions(el, spec)`. If one element stands for many
things, `name(target)` and `items(target)` get what was clicked.

In text fields, on selected text and with Shift held, you get the browser's own menu. Don't add your own `contextmenu`
listeners.

In a browser test, use `page.click(sel, { button: 'right' })` and then look for
`cd-context-menu [role="menu"]:popover-open`.

## Readings by hardware

In `GET /api/sensors`, every reading has a `part`, such as the CPU, a graphics card or a drive
([Parts](api/sensors.md#parts)). Group readings by `part.key` and show `part.name`. `sensorHardware()` in
`js/lib/format.js` does this for you.

Two graphics cards of the same model have the same name, so tell them apart by the key (`gpu:pci-1-0-0`). For the title,
use `partTitle()` or `titleText()`, which add where the card is if there are two.

## The Modules page

`js/lib/brands.js` lists a module under the brand in its `vendor`, unless `BRANDS_BY_ID` says something else. A test
reads the service's modules and fails if one would be missing. `MODULE_KINDS` in `js/lib/hardware.js` says where
**Open** goes.

## The Settings page

Settings has seven tabs, each with a board of cards. A test checks that none of them needs a scroll bar at 1440 × 900.

| File | What it does |
|---|---|
| `js/pages/settings.js` | The page with its addresses, side sheets and search |
| `settings/tab-<id>.js` | A tab: its `board()`, its `sheets` by address, and `uses`, which is what it needs from the service |
| `settings/<subject>.js` | The rows, as functions |
| `settings/board.js` | Building blocks: `boardCard`, `row`, `switchRow`, `opener`, `groupApply` |
| `settings/store.js` | The settings, the state of each row, and changes that wait for Apply |
| `settings/source.js` | `Source`, an answer of the service that is only requested while something shows it |
| `settings/search-index.js` | What the search finds |

Appearance has its own element, `cd-appearance-settings`.

A row is one line. Explanations go behind the "?" (`help`), and anything that needs more room goes into a side sheet
(`opener`).

- `switchRow({ id, heading, help, path })` is for on/off settings, and `row({ id, heading, help, content })` takes any
  control. Give that control the heading as its label, and `hide-label`.
- `setSetting(id, path, value)` sends the change right away, shows Saving…, Saved or Not saved, and offers Undo.
  `save(ids, fn, { done, undo })` does the same for other routes.
- If a change restarts something, put the change into a group in `GROUPS` with `stage()`. The top of the card then shows
  Apply and Cancel, and what will be restarted.
- When the page is open on another computer, rows are locked unless they have `anywhere: true`. Disable the control with
  `!here()`.
- The search index is a list of `row(tab, id, title, keywords)`, with the heading of the row as its title. `SHEET_OF`
  names the sheet a row is in, `pageRow` is for a setting on another page, and `OLD_CATEGORIES` and `OLD_ROWS` keep old
  addresses working. A browser test opens every entry.
