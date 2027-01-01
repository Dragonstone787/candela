# Themes

Themes for Candela are JSON files in the format of VS Code colour themes. You can use any VS Code theme in Candela, and
a theme you make for Candela works in VS Code. This page is about making a theme. If you only want to pick or change
one, see [Appearance](../guide/appearance.md).

## Your first theme

Save this as `night-shift.json`:

```json theme
{
  "name": "Night Shift",
  "type": "dark",
  "colors": {
    "editor.background": "#10141a",
    "foreground": "#dfe6ee",
    "focusBorder": "#ffb454"
  }
}
```

Open **Settings › Appearance › Add theme** and choose the file. Three colours are enough, because Candela works out the
panels, the borders, the hover colours and the colours of the graphs from them.

You don't even need a file. **Create theme** makes a theme from two colours, and under **Colours** you can see and
change every colour Candela uses.

## The most important keys

| Key | What it colours |
|---|---|
| `editor.background` | The page |
| `sideBar.background` | The navigation |
| `editorWidget.background` | Cards |
| `foreground`, `descriptionForeground` | Text, and less important text |
| `panel.border` | Lines |
| `focusBorder`, `button.background` | The accent colour of buttons, selections and switches |
| `testing.iconPassed`, `editorWarning.foreground`, `errorForeground` | Good, warning, error |
| `charts.blue`, `charts.orange`, … | Lines in graphs |

All keys are in [`keys.txt`](../../crates/candela-daemon/src/themes/keys.txt). Those that start with `candela.` are for
things VS Code doesn't have, for example `candela.led.off` for an LED that's off and `candela.drawing.body` for the body
of a drawn fan. Candela's own themes in [`themes/builtin/`](../../crates/candela-daemon/src/themes/builtin/) are good
examples.

If a text would be hard to read on its background, Candela changes one of the two colours a little and shows you the
change under **Contrast**.

### Light and dark

If your theme has a light and a dark version, let each one name the other: `"pair": "day-shift"` in one and
`"pair": "night-shift"` in the other. With `"family": "Shift"` they show up under one name.

## Custom CSS

If colours aren't enough, a theme can bring its own CSS:

```json theme
{
  "name": "Night Shift Square",
  "type": "dark",
  "colors": { "editor.background": "#10141a", "foreground": "#dfe6ee", "focusBorder": "#ffb454" },
  "candela": { "css": "[data-part=\"card\"] { border-radius: 0; }" }
}
```

Only use the `data-part` names from this table. We keep them from version to version and announce a change one version
ahead, while class names and the structure of the page can change at any time. Buttons, switches and lists don't have a
name, but you can change them with the colours or through the part around them.

| Where | Names |
|---|---|
| Around the page | `app`, `nav`, `nav-item`, `now`, `search`, `page-header`, `breadcrumbs`, `page-title`, `tabs`, `tab`, `page`, `top-bar`, `tab-bar`, `banner` |
| Containers | `section`, `card`, `toolbar`, `popover`, `menu`, `sheet`, `tooltip`, `setting-row`, `file-drop` |
| Controls | `input`, `swatch`, `colour-area`, `secret` |
| Values | `stat`, `stat-value`, `stat-unit`, `gauge`, `meter`, `graph`, `legend`, `table`, `table-row`, `sparkline`, `status-chip`, `progress` |
| Lighting and devices | `dashboard`, `dash-card`, `device-art`, `stage`, `inspector`, `curve` |
| Protected | `safety` (the safety banner), `qr` (the QR code for pairing a phone) |

Custom CSS has a few limits:

- The CSS can't load anything. `@import`, `image-set()`, `src()` and `url()` are refused, except `url()` with `data:` or
  `#id`.
- It's in a layer called `theme` after all of Candela's own CSS, so it can change everything. If a `}` closes too
  much and the rules would end up outside that layer, Candela refuses the CSS.
- The safety banner and the QR code can't be hidden, not even with `!important`.
- The limit is 100,000 characters.

If a theme makes Candela unusable, you can [get the normal look back](../guide/appearance.md#get-the-normal-look-back).

## Share it

**Export** gives you the file. You can also publish the theme as a VS Code extension on [Open VSX](https://open-vsx.org)
under an open licence, and then everybody can find it in the search under **Add theme**.

## How it works inside

| Part | Where |
|---|---|
| Reads, checks and stores themes | `crates/candela-daemon/src/themes/` |
| Turns a theme into colour roles | `web/js/theme/engine.js` |
| The roles for Candela Light and Dark | `web/css/tokens.css` |
| Puts them on the page | `web/js/theme/appearance.js`, `apply.js` |
| Cleans a theme's CSS | `web/js/theme/css.js`, and `themes/css.rs` in the service |

The page never uses a colour directly, only a role such as `--accent`. There are about seventy roles, and the engine
fills them from the theme's keys. If you need a new one, add it to `tokens.css` for light and dark, to the map in the
engine, and as `candela.<name>` to `keys.txt`.

A script makes the bundled themes in `themes/bundled/`, so don't edit them by hand. To update one, change its version
and SHA-256 in `bundled.rs`, run `scripts/bundle-themes.sh` and read the diff. If the copyright has changed, update
`THIRD-PARTY-NOTICES.md` too.

OK, warning and problem must never look alike. On a background of medium lightness there is no room to make them
readable and keep their hues, so the engine moves the background and the cards away from the middle until the three
differ (`STATES_APART` in the engine), and the Contrast sheet lists that move. "Make my own" keeps the moved background
in the theme it writes.

`web/test/theme-engine.test.js` checks the contrast of all built-in and bundled themes, and the three status colours
over a grid of backgrounds.
