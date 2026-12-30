# Kit, layout and themes

This page has the details of how the web interface is built: components, layout and colours. Read [The web
interface](website.md) first and come back when you need to look something up.

## The two libraries

[Lit 3](https://lit.dev) draws the page and [@preact/signals-core](https://github.com/preactjs/signals) holds the live
values. Both are unchanged in `web/vendor/`, so there's no CDN and no import map.

Only `js/base/lit.js` may import them, and everything else imports from `base/lit.js`, which ESLint checks. The types
come from the npm packages, through `paths` in `web/jsconfig.json`.

To update a library, copy the new file, change the version in `web/package.json` and `THIRD-PARTY-NOTICES.md`, run
`npm --prefix web ci`, and then the checks and the browser tests.

Older pages use `h()` and `fill()` from `core.js` and work next to the Lit pages. We move them over one at a time.

## Elements

All elements extend `CdElement` from `js/base/element.js`. They render into themselves, before the children they were
given, so style sheets, ids and ARIA references work everywhere. If your element needs a shadow DOM, write the reason
next to it.

Declare properties in `static properties` and set them in the constructor. `life` ends when the element leaves the page.
If something can't take an `AbortSignal`, clean it up in `disconnectedCallback`.

The signals in `js/state.js` are for things that several pages need. What only one element needs should stay a property.
When a signal changes, every element that read it in its last `render()` or `willUpdate()` renders again. Reading a
signal in an event handler doesn't have that effect. Write to a signal when data comes in, never while rendering, and
use `batch()` if you change several.

The security policy is `style-src 'self'`, so templates can't have `style="…"` or `styleMap`, but `.style=${…}` and
`style.setProperty` work. Don't use `unsafeHTML`. Lists use `repeat()` with keys, and inputs that the user changes bind
their value with `live()`.

Code that draws on a canvas does so in its own `requestAnimationFrame` and reads the signals there, not through Lit.

## The kit

The kit is in `js/kit/`, with styles in `web/kit.css` and `css/kit/`. The page `#/kit`, which isn't in the navigation,
shows every component in every state and in both themes. If you add a component, add a sample there and a browser test.

| For | Components |
|---|---|
| Controls | `cd-button`, `cd-field`, `cd-select`, `cd-switch`, `cd-segmented`, `cd-slider`, `cd-checkbox`, `cd-signal-field`, and `cd-help`, the "?" |
| Surfaces and states | `cd-card`, `cd-dialog` (`openDialog()`, `confirmDialog()`), `cd-sheet`, `cd-toast` (`toast()`), `cd-tabs`, `cd-badge`, `cd-note`, `cd-empty`, `cd-list` with `cd-item`, `cd-value-table`, `cd-event-list` |
| Layout | `cd-page`, `cd-section`, `cd-grid`, `cd-split`, `cd-stack`, `cd-toolbar`, `cd-form` with `cd-form-row`, `cd-prose` |
| Settings | `cd-setting-row` with the name, the help and the control of a setting. The row shows Saving…, Saved, Not saved, and why it's locked |
| Keys | `cd-hotkey` records a combination, `cd-keys` shows one, `cd-keymap` draws the user's keyboard, `cd-mousemap` a mouse, `cd-keyboard` the layout |
| Themes | `cd-theme-card`, `cd-contrast-report`, `cd-harvest`, `cd-part-row` |

Every control has a label, which `hide-label` hides from view but not from screen readers. Short help goes under the
control and long help behind the "?". A control can also have a status, an error and `disabled`. Controls stop the
browser's own `input` and `change` events and send their own, from the element that has `value` or `checked`.

A slider under a finger waits: what it tells comes once the finger moves along it or lifts, and a scroll that began on it
puts it back (`holdFingerInput()` in `js/lib/finger-slider.js`). `cd-slider`, `cd-colour-picker` and `fader()` have it;
a plain range input calls it.

Import each component from its own file, for example `import '../kit/tabs.js'`. `js/kit/index.js` would load the whole
kit. `test/pages.test.js` fails if a page shows a component that it didn't load.

### Private text

Network addresses, codes, tokens, user names and serial numbers are blurred, with random characters behind the blur,
until you click them.

| Where | Use |
|---|---|
| Text | `cd-secret` |
| A field | `<cd-input private>` |
| Text that may contain something private, such as an error or a path | `privateText()`, or `hidePrivate()` for nodes made with `h()` (`js/kit/secret.js`) |
| A `title` or `aria-label` | `maskPrivate()` (`js/lib/private.js`) |

Toasts, notes and banners do this by themselves.

## Layout

Every page gets its place from the frame, with the same left edge, the same gaps and the full width, so a page doesn't
set a width, margin or padding around its content.

`cd-grid` shows as many columns as fit between `min` and `max`. With `pack`, the grid stacks cards of different heights
like bricks and keeps the reading order. Don't use CSS columns for that, because the browser then lays out the whole
grid again whenever something changes. `cd-split` puts a list next to its details, or above them if there isn't enough
room.

Components adapt to their own width with container queries, and only the frame uses media queries. Only text has a
maximum width: `cd-prose` with 68 characters (`--measure`). Besides it, on a wide window a list of names with their
buttons stops at `--list-max` (1280 px), and settings with graphs and curves at `--dv-detail-max` (1280 px: a device's
settings and Cooling's open rows). A header's buttons end with the content under them.

Look at your page at 390, 1280, 1920, 2560 and 5120 pixels.

Each kind of page has a template:

| Template | Kit | Used by |
|---|---|---|
| Overview | `cd-grid min="360px"` | Home |
| List and details | `cd-split`, with `cd-item selected` for the current row | The curves on Cooling |
| Library | Tiles of the same size. The open one is in a `cd-sheet` and has its own address | Games, Profiles |
| Editor | Its own panes | Lighting, On-screen display |
| Settings | `cd-grid pack`, `cd-form` rows | Settings |
| Board | `.kit-ch-board` with a `cd-channel-row` for each channel, sorted by device. A row opens in place | Fans and pumps on Cooling, the Fans tab of a device |
| Monitor | `cd-grid pack` with cards | Monitor |
| Text | `cd-prose` | About, help |

## Layers

`index.html` only links `web/app.css`, which sets the order of the cascade layers and imports each sheet into one of
them:

```css
@layer safety, legacy, base, kit, shell, pages, theme;
```

A later layer wins, no matter which selectors it uses. So the kit, the frame and the new pages win over `legacy`
(`style.css`, for pages that aren't on the kit yet), and a theme's CSS can change all of them. For `!important` it's the
other way round: the first layer wins, which keeps the safety banner and the background of the QR code the way they are.

A new sheet needs a line `@import … layer(…)`. Rules outside of the layers would win over everything, so a test fails if
there are any.

## Colours

In `kit.css` and in a page's sheet, every colour is a `var()` with a role. Fixed colours aren't allowed, not even in
`rgb()` or `color-mix()`, and neither are gradients, glow or blur. Shadows are tokens or hard lines.
`test/kit-rules.test.js` checks all of this.

The roles are in `css/tokens.css`, once for light, once for dark and once for when the system is dark. A new role has to
be in all three. If the new role is mixed from another one, set it again in each of the three, because a custom property
is calculated where it was set. `data-theme` on an element shows that part of the page in the other theme.

How a theme's colours become roles is in [Themes](themes.md#how-it-works-inside).

## Density

With the compact setting, `<html>` has `data-density="compact"` and `css/tokens.css` makes `--type-body`,
`--type-label`, `--ctl-h`, `--ctl-h-sm`, `--row-h`, `--cell-h` and `--card-gap` smaller. On a touch screen, controls and
rows are always 44 px high. Your page adapts to both if you use these tokens instead of your own sizes.

## The theme on show

`js/theme/appearance.js` holds the appearance settings, puts the theme on the page and listens for changes.

Candela Light and Dark don't need a script, because `css/tokens.css` already draws them. For any other theme,
`js/theme/apply.js` puts the roles on `<html>`. The browser remembers the look (`candela.look`), and a script at the top
of `index.html` applies it before anything else loads. The theme engine only loads if the settings, the theme or
Candela's version have changed. While you pick a colour, `previewAppearance()` shows it, and shortly after you stop, the
colour is saved.

| Export | What it is |
|---|---|
| `theme` | A signal with the current theme: `id`, `kind`, `dark`, `series` (eight colours for charts) and `lighting` (its main colours, brighter for LEDs). `lighting` is null until a page calls `wantThemeLighting()` |
| `appearance` | The settings |
| `themeCssOf(id)` | A theme's own CSS as text |

The accent colour and the lighting are connected in the service, in `crates/candela-daemon/src/themes/accent.rs`. The
service sends the main colour of the running lighting for the accent "My lighting", and calculates `led_accent` for
effects in the accent colour, even if no page is open. `js/lib/accent.js` puts effects into the accent colour for
previews. Shared files in `web/test/fixtures/` make sure that both sides get the same result.

## A theme's own CSS

The page gets a theme's CSS as text from `GET /api/themes/{id}/css`, and `js/theme/css.js` puts it into its own sheet
inside `@layer theme { … }`. After the browser has parsed the sheet, the script removes everything that could load a
file, even if it's hidden behind escapes or `var()`. If the text breaks out of the layer, none of it is used.

The service checks the text before that, when a theme is saved, imported or read (`themes/css.rs`). The page and the
service have to agree on the cases in `web/test/fixtures/theme-css/cases.json`.

`css/safety.css` keeps the safety banner and the QR code readable. Its colours and sizes are written out, because a
theme can change every custom property.

What theme authors can rely on is in [Themes](themes.md#custom-css).

## Keyboard and screen readers

- Every control has a name. Help and errors are connected to it with `aria-describedby`.
- Dialogs take the focus and give it back. Escape closes popovers and dialogs, but Candela asks first if there's unsaved
  work.
- The arrow keys, Home and End move between tabs. A row that opens something is a button.
- Banners of the kinds `bad` and `safety` are read out at once, others after the current text. Values that change every
  second aren't read out.

The browser tests check the names in the accessibility tree.
