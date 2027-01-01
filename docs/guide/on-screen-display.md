# On-screen display

The on-screen display puts the frame rate, temperatures and more over your game. This works on Windows. On Linux you
only get the preview.

1. Open **On-screen display** and turn it on at the top.
2. Click **Show on screen**. The display appears for a few seconds, so you see where it sits.
3. Start your game in **borderless** or **windowed** mode.

**Ctrl+Shift+O** hides the display and shows it again.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/guide/osd-dark.webp">
  <img alt="The On-screen display page: the preview at the left, the layers and the items of the selected one at the right" src="../images/guide/osd-light.webp">
</picture>

## Get the frame rate

To measure the frame rate, Candela needs administrator rights or RivaTuner Statistics Server, which comes with MSI
Afterburner. With administrator rights Candela counts the frames itself, also while RivaTuner runs. Without them it reads
the number from RivaTuner, and then the 1 % and 0.1 % lows and the frame-time graph are missing. With the display on and
a frame rate in a layer, Candela counts from its own start, because a game's anti-cheat may refuse it once the game runs.
**Display settings › Frame rate** says where the number comes from now.

## Choose what it shows

Select **Performance** under **Layers**. **Presets** has ready-made lists, from only the frame rate to everything.
**Add** puts in another value, and with the pencil next to a value you set its label and colours, or a rule such as "red
above 85".

Drag the layer in the preview to move it, or choose a corner under **Place**. **Layout** puts the values in rows or in
one line. If the values are hard to read over a bright game, change **Background** to **Glass** or **Dark plate**.

## Add more layers

**Add** under the layers has the song that is playing, the volume when you change it, and notifications. Notifications
are on from the start, so you notice a stopped pump in the middle of a game. A stopped fan or pump, a critical
temperature, too much current in a power pin and a countdown to a shutdown show for a few seconds even while the display
is off or hidden with its key. The layer's **Urgent** switch turns that off. You can let messages from other programs
through as well, but a recording of your whole screen shows them too.

Layers in a **Group** close the gap when one of them has nothing to show.

## Show it only in some games

For the whole display, open **Display settings › When it shows**. **Fullscreen windows** under **Over** hides the
display on the desktop and over maximised windows with a title bar, and under **Never over** you list the programs that shouldn't get it. For a single layer, select
it and change **Shows in**.

## Does it touch the game?

No. The display is a window that lies on top of the game and lets clicks through. Candela doesn't change the game and
doesn't read its memory. On some PCs a window over a borderless game adds a tiny delay. If you notice it, hide the
display with the hotkey. Urgent alerts still show for a few seconds.

## If it doesn't work

If you don't see the display in the game, the game runs in exclusive fullscreen, which covers every other window. Choose
borderless in the game's video settings.

If the frame rate is missing, run Candela [with administrator
rights](troubleshooting.md#run-candela-with-administrator-rights) or start RivaTuner. If RivaTuner runs but doesn't
measure the game, because the game is excluded there or keeps it out, the page says so. If **Source** says that a game's
anti-cheat may refuse the count, Candela tries again every minute. If the hotkey does nothing, another program probably
uses it. Choose another one under **Display settings › Show and hide**.

If the display only tells you that a message came, the message has letters that no font on your PC has. Emoji are
always left out.
