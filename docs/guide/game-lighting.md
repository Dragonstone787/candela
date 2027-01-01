# Game lighting: Razer, Corsair, Logitech and others

Some games light keyboards and mice themselves, but only through the program of a maker such as Razer, Corsair or
SteelSeries. On Windows, Candela can take that program's place, and then the game lights all your devices, whatever
their brand.

1. Open **Games** and click **Game lighting**.
2. Turn on the kinds your games use. If you don't know, start with **Razer Chroma**.
3. For Razer, Logitech and Alienware, open **Apps, libraries and test…** and click **Install** next to the kind. Candela
   needs administrator rights for this and offers to restart with them.
4. Click **Show the test pattern** there. Your devices should show a rainbow with W, A, S and D in white.
5. Start the game. If it has a setting for lighting or Chroma, turn it on.

When the game closes, your own lighting comes back.

| Kind | Which games |
|---|---|
| Razer Chroma | Those that load Razer's library directly, and apps that use its web interface |
| Corsair iCUE | Those with Corsair's older libraries, such as Diablo IV and Far Cry 6. Close iCUE, there is nothing to install. |
| Logitech G | Those that bring Logitech's loader as a file, mostly made with Unity or Unreal |
| SteelSeries GameSense | Those that send events to SteelSeries GG. Close GG, there is nothing to install. |
| ASUS Aura | Those made with ASUS' Aura Ready Game SDK. There is nothing to install, but ASUS' GameSDK service, a part of Armoury Crate, must not run. |
| Alienware LightFX | Mostly from about 2009 to 2017. They light areas, not keys. |

About 40 games, Far Cry 6 among them, send no colours. They only say what happens, for example that it's night, that you
were spotted or that a menu is open, and iCUE has finished effects for that. Candela draws its own. Colours, movements and
timing are close to iCUE's, but not the same, and small pictures such as a logo on the keys are only a patch of light in
Candela. If a game says something that Candela has no lighting for, the log says which word it was. Please tell us, with
the name of the game.

SteelSeries games work in a similar way. Some send colours along with their events. Others only say that your health is at
40 or that you made a kill, and expect you to choose the lighting in SteelSeries GG. For those Candela shows bars on the
keyboard, with health on the F keys and ammunition below it, and short effects for what happens. ASUS has 19 finished
effects that games can ask for by name, "Scene_snow" for example, and Candela draws its own for each.

Each Corsair, SteelSeries and ASUS game has a page of its own in **Games**. It lists what the game says, and you can try
each one, switch it off or give it a look of your own. See [Make your own game
effects](game-effects.md#games-that-light-their-own-devices).

Only Razer Chroma has been tried with real games, the others with test programs.

Many Chroma games since 2019 and some Logitech games only accept the maker's signed library, and Candela can't light
those. If the test pattern works but the game stays dark, that is usually why.

## Before you install a library

The libraries run inside the games that load them, and some anti-cheat systems don't like files they don't know. Such a
game may stay dark or not start until you click **Remove**. If you play something with strict anti-cheat, don't install
them.

While Candela's Logitech library is installed, G HUB gets no lighting from games. **Remove** puts everything back as it
was.

If you want this for a single Chroma game only, skip **Install**. Copy `candela-chroma64.dll` from Candela's folder into
the game's folder instead and rename it to `RzChromaSDK64.dll`. For a 32-bit game, copy `candela-chroma32.dll` and
rename it to `RzChromaSDK.dll`.

## Keep an app or a device out of it

Wallpaper and music programs can send lighting too. **Apps, libraries and test…** lists every app that has done so, with
a **Block** button. Look there too if the lighting stays after you've closed a game.

To leave out a device, turn off **Game effects** on its **Settings** tab. If a game uses several kinds at once, the one
highest in the **Game lighting** menu wins, and you can change their order by dragging them.
