# See a game's keys

Candela can show you on a drawing of the keyboard which keys a game uses. This is experimental and works with Elite
Dangerous, Factorio, Minecraft (Java Edition), Star Citizen and War Thunder. Candela only reads the game's own file, so
to change a key you have to go into the game.

1. Open **Keybinds › Games** and choose the game.
2. Click a key or a mouse button in the drawing to see what it does, or an action in the list to see its keys.

The buttons of sticks and the extra buttons of a mouse are only in the list.

Keys and mouse buttons that are already a [hotkey](hotkeys.md#make-a-hotkey) in Candela have a mark. **Free keys** under
the drawing shows which ones the game doesn't use, for example for push-to-talk in a voice chat. If you make a hotkey
with a key that does something in one of these games, the dialog says what.

Star Citizen and some other games only save the keys you've changed. The tab then says **Only what you changed is
shown**, and Candela can't tell you which keys are free. The same goes for **Not all of the game's keys are shown**,
which means that Candela couldn't read the whole file or that the file leaves keys out. Minecraft before 1.21.11, for
example, doesn't list the ones with F3. There are no free keys either if the file names a key Candela doesn't know,
because it could be one that looks free.

If Candela can't find the file, start the game once. Files on a network drive aren't read, and with administrator rights
Candela doesn't follow a game folder that is a link to another place.
