# Graphics card

The **Performance** page shows what your card runs at and lets you make it quieter, cooler or faster. Nothing changes on
the card until you apply something, start a tuning run or set up a preset that applies by itself.

The easiest way is to let Candela find an undervolt, which gives you the same speed with less heat. Save your work
and close your games first, because a value that goes too far can freeze the PC during the search.

1. Open **Modules**, search for **GPU stability test** and turn it on.
2. Open **Performance**. On **Tune automatically**, click **Start** under **Efficient**. The page says how long the
   search takes.
3. When the search is done, click **Apply** under the result.
4. Play for a few evenings. If a game crashes, click **GPU to stock**.

<picture><source media="(prefers-color-scheme: dark)" srcset="../images/guide/performance-tune-dark.webp"><img alt="The Performance page: the card's readings and thermal map on the left, the three goals of the automatic tuning on the right" src="../images/guide/performance-tune-light.webp"></picture>

Besides **Efficient** there is **Balanced**, which gives up a little speed where that saves a lot of power, and
**Faster**, which goes for higher clocks at the card's own voltage. **Search length** sets how sure the result is.

Candela tries one value at a time, checks it with the [stability test](stability-test.md) and keeps the last good one
less a margin. The search never uses more voltage than the card does at stock, never raises the power limit, and
remembers what failed. Even so, a passed test is no promise for every game. If you wonder what the chart shows
meanwhile, look at [how to read it](graphics-card-by-hand.md#read-the-chart-of-a-search).

## See what it brought

Run the benchmark on the **Benchmark** tab before and after the tuning. Each run takes about a minute and a half, and
the percentages show the difference from your newest result at stock. There is more on the [Benchmark](benchmark.md)
page.

<picture><source media="(prefers-color-scheme: dark)" srcset="../images/guide/performance-bench-dark.webp"><img alt="The Benchmark tab: results with their score, power, score per watt and temperatures, each with its difference from the result at stock" src="../images/guide/performance-bench-light.webp"></picture>

## Quieter without tuning

Open **Set by hand**, lower **Power limit** by 10 to 20 percent, click **Apply**, then **Keep**. A lower power limit
costs little speed and can't make a card unstable.

You can also choose the clocks yourself, or give one game values of its own. How that works is in [Tune the graphics
card by hand](graphics-card-by-hand.md).

## Keep the values after a restart

A card forgets its values when the PC restarts. To have Candela set them again, turn on **Apply at start** under **Start
and diagnostics**. If MSI Afterburner, GPU Tweak or AMD Software also sets values at start, the last one wins, so let
only one of them do it.

After a crash, a driver update or a change of card, Candela starts with stock clocks and asks before it applies anything
again.

## Back to stock at once

Click **GPU to stock** on **Performance** or in the menu of Candela's icon in the taskbar. You can also give it a hotkey
under **Keybinds › Hotkeys**. In a terminal, `candela gpu-stock` does the same, even when Candela isn't running.

If the PC crashes as soon as it has started, start Windows in Safe Mode and make an empty file named `no-gpu-apply` in
`%APPDATA%\candela` (on Linux in `~/.config/candela`). As long as that file is there, Candela sets nothing on the card.

## Temperatures and the power plug

On cards whose sensors Candela knows, such as the ROG Astral RTX 5090, each dot on the picture of the card is one
sensor. The ROG Astral has eight, and nobody knows for certain which reading belongs to which of them. **Find which
sensor is which** works it out with you.

The hot spot of RTX 50 cards and the memory temperature of RTX 40 and 50 cards need [PawnIO and administrator
rights](install-windows.md#give-candela-administrator-rights) on Windows, because NVIDIA's driver no longer gives them
out.

ROG Astral RTX 5080 and 5090 cards and a WireView Pro II measure the current of every pin of the power plug. An
[alert](alerts.md) tells you when a pin carries too much or nothing.

## If something is grey

The line next to it says why. Most often administrator rights are missing, which Candela needs to change values but not
to read them. On Linux, only root may change a card's values. Candela runs as your account there, so it reads the
values and leaves them as they are. Don't start it with `sudo`: that makes a second Candela with settings of its own,
and its page doesn't open in your browser.

AMD cards are experimental and need **Modules › Experimental drivers**. Intel cards can't be tuned.

If you see **Another program's values are on this card**, reset them in that program first, or choose **Put stock on the
card first, then search**.

Other programs may show a different memory clock. Candela shows the effective one, like GPU-Z, while NVIDIA's own tools
show half of it.
