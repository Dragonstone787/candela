# Games

In some games your lights can react to what happens, with a red flash when you're hit or a ring when you score. For any
other game, Candela can switch the lighting, the on-screen display and the sound when it starts.

## Let a game control the lights

1. Open **Games** and click **Add** on your game under **With game events**. If the game isn't there, look under **Not
   found on this PC**. Some games ask for a setting or two first.
2. Read **Setting up …** on the game's page. Most games open it right after **Add**; for the others, click the game's
   tile, then **Game page**. In most games you have to change one setting, once.
3. Under **Lights when things happen**, the profile that runs has **Recommended** already. Choose **Subtle** or
   **Intense** if you like.
4. Click the number of events below the packs to open their list, and **Try it** next to an event to see it on your
   lights. The pencil next to it changes the event's lights.

For lights that follow the game's values, such as a health bar on the keyboard, see [Make your own game
effects](game-effects.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/guide/game-lights-dark.webp">
  <img alt="Lights when things happen: four packs, and below them the events of the game, each with a switch, a look and Try it" src="../images/guide/game-lights-light.webp">
</picture>

| Game | What you have to do |
|---|---|
| American Truck Simulator, Euro Truck Simulator 2 | Install the [ETS2 Telemetry Server](https://github.com/Funbit/ets2-telemetry-server) and keep it running |
| Assetto Corsa, Assetto Corsa Competizione | Nothing |
| Automobilista 2, Project CARS 2 | Set Shared Memory to Project CARS 2 in the game's options |
| BeamNG.drive | Turn on the OutGauge and MotionSim protocols, address 127.0.0.1, port 4444 |
| Counter-Strike 2, Dota 2 | Save the text from the game's page as a file in the game's folder |
| DCS World | Add a script to the game's `Export.lua` |
| DiRT Rally 2.0 | Change one line in a settings file |
| EA SPORTS WRC | Save a text from the game's page as a file and add an entry to another one |
| Elite Dangerous | Nothing |
| EVE Online | Nothing |
| F1 25 | Turn on UDP Telemetry, address 127.0.0.1, port 20777, format 2025 |
| Fallout 4 | Turn on Pip-Boy App Enabled |
| Forza Horizon 5 and 6, Forza Motorsport | Turn on Data Out, address 127.0.0.1, port 5300, 5302 or 5301 |
| Guild Wars 2 | Nothing |
| Live for Speed | Change four lines in a settings file |
| Minecraft: Java Edition | [Install a mod](#minecraft) |
| Path of Exile, Path of Exile 2 | Nothing |
| RaceRoom | Nothing |
| Rocket League | Turn on the Stats API in a settings file |
| Star Wars: The Old Republic | Turn on combat logging |
| Voices of the Void | Install a small mod with UE4SS |
| War Thunder | Enter your in-game name in its **Settings**, so Candela can tell your kills from everybody else's |
| Wreckfest 2 | Change one line in a settings file |

Not every game says the same things. A racing game tells nearly everything about the car, Path of Exile only deaths, new
levels and areas. Many of these games haven't been tried with the real game yet, so if something doesn't react, please
tell us.

The game's page in Candela has the details and the lines to copy. Games that light Razer, Corsair, Logitech, SteelSeries,
ASUS or Alienware devices themselves work in another way, see [Game lighting](game-lighting.md).

This works best with the game in English. In other languages Candela knows only some of the game's messages, so a hit
can show as a kill. You can add the missing words in
[a file of your own](../develop/api/games.md#more-words-for-the-kill-feed).

## Minecraft

Minecraft: Java Edition needs [Candela's mod](https://github.com/Dragonstone787/candela-minecraft). The same jar works
with these mod loaders:

| Mod loader | Minecraft versions |
| --- | --- |
| Forge | 1.7.10 to 26.4.1 |
| NeoForge | 1.20.1 to 26.4.1 |
| Fabric (Fabric API isn't needed) | 1.14 to 26.4.1 |
| Quilt | 1.14.4 to 26.3 |

Put the jar into the `mods` folder, click **Add** on Minecraft in Candela and start the game. The mod finds Candela by
itself.

The lights flash when you're hurt and pulse slowly while your health is low. They also change colour in the Nether,
under water, in lava and so on, unless you turn off **Colours while something lasts**.

## Any other game

Click the game's tile. There you choose the [profile](profiles.md) that runs with it, what the [on-screen
display](on-screen-display.md) shows, its [sound](audio.md#another-sound-for-each-game), and programs that should start
with it, such as TrackIR for War Thunder.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/guide/games-dark.webp">
  <img alt="The Games page: tiles for games with game events and for other games" src="../images/guide/games-light.webp">
</picture>

Candela starts these programs without administrator rights. With **Close with the game** on, it also asks them to close
when the game ends.

For a few games, Candela can also [show which keys they use](game-keys.md).

If a game publishes its data but isn't in the list, you can connect it without programming, see
[the tutorial](../develop/games/adapter-tutorial.md). **⋯ › Import a game…** adds one that somebody else has made.

## Is it safe with anti-cheat?

Candela only reads what a game publishes itself and never opens the game to look into its memory. Some racing games and
Guild Wars 2 put their values into memory they share with other programs, and that is what Candela reads. The exceptions
are mods you install yourself and the libraries for [game lighting](game-lighting.md#before-you-install-a-library).
There is more about this in [Privacy and safety](privacy-and-safety.md#games-and-anti-cheat).

## If it doesn't work

While the game runs, look at **Live** and **Data source** on its page in Candela. If no data arrives, the setting in the
game is missing or a game update turned it off again. Go through the steps under **Setting up …** once more and restart
the game.

If data arrives but the lights don't react, check that the profile that runs now has a pack chosen, such as
**Recommended**, and that **Game effects** is on in the device's **Settings**. If only the RAM and the graphics card
stand still, turn off **Settings › This PC › Hold lighting in games**.

For Counter-Strike 2 and Dota 2, check that the file in the game's folder is the one from the game's page, with the token
in it instead of the word TOKEN. After **New token** it needs saving again.
