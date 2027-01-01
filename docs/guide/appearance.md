# Appearance

Under **Settings › Appearance** you make Candela light or dark, or give it a theme you know from VS Code. This changes
the window, not your lights, and you can only do it on the PC itself.

**Colour scheme** has **Light** and **Dark**. **System** follows the setting of your device, and **By time** is light
from 7:00 to 19:00 unless you change the hours.

To pick a theme, click a card under **Themes**. Each card has a light and a dark half, so you can mix two themes by
clicking one half of each.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/guide/appearance-dark.webp">
  <img alt="Settings, Appearance: the colour scheme and the cards of the themes" src="../images/guide/appearance-light.webp">
</picture>

## Add a theme from VS Code

Click **Add theme**, search Open VSX by name or open a `.json` or `.vsix` file, and click **Install**. Candela only
takes the colours from a theme and doesn't run anything in it. The search only lists themes under an open licence, and
says how many it left out. If an extension has several themes, tick the ones you want.

## Change colours

Under **Colours** you change single colours of the theme you use now. If a colour is hard to read, Candela makes it a
little lighter or darker by itself. You can turn that off under **Contrast**.

**Accent colour** is the colour of buttons and switches. **My lighting** takes it from the effect that is running, so
the window matches your PC. It also works the other way round: turn on **Colours for lighting**, and the palettes on the
**Lighting** page offer the colours of your theme.

If you want to fit more on the page, set **Density** to **Compact**.

## Get the normal look back

If a theme made the page unreadable, press **Ctrl+Shift+Alt+R** in Candela's window. **Reset theme** in the menu of the
taskbar icon does the same, and so does `candela theme reset` in a terminal. You keep your own themes.

To look at the page once without the theme, add `?safe` to the address: `http://127.0.0.1:7733/?safe`.

## Change the language

**Settings › General › Language** has English, Deutsch, Français, Español and Português (Brasil). All but English were
translated with AI, so some sentences may sound odd.

If you want to write a theme yourself, see [Themes](../develop/themes.md).
