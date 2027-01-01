# Effects and reactions

An effect is what a layer shows all the time. A reaction plays for a moment when something happens, for example when you
are hit in a game. Both are on the [Lighting](lighting.md) page.

Most effects have a colour gradient you can change. **Accent colour** replaces it with the colour of Candela's theme,
and **Album cover** with the colours of the song that is playing in Spotify, a browser or most other players.

## Show a temperature as a light

1. Click **Add layer** and choose **Gauge**.
2. Click **Value** and pick a reading, such as the GPU temperature.
3. Choose the **Mode**. **Fill** draws a bar, and **Colour** shows a single colour that changes as the value rises.
4. Limit it under **Applies to**, for example to the RAM or a row of keys.

**Direction** sets which way the bar fills. With **Along each zone**, every fan or stick fills on its own.

## Match the light to the screen

On Windows, add a layer with **Screen ambience**, pick your monitor and click **Use the … around your monitor** for the
strips behind it. If the strips aren't set up yet, do that first on the device's [LED
layout](lighting.md#tell-candela-what-is-plugged-in) tab. The picture stays on your PC. Candela follows one monitor at a time:
with a layer for each of two monitors, only the first one's strips light.

## Light up with music

On Windows, add a layer with **Audio** and choose **Level**, **Spectrum** or **Pulse**, which flashes on the beat.
**Sound from** sets what it listens to, which can be the output, one program or a microphone. A microphone has to be
allowed first, on the **Audio** page under **Lighting and screens**.

## Let a reading control an effect

Click the lightning symbol next to a setting, then pick a reading and its range. A wave can then run faster as the
graphics card gets warmer, for example.

## React to a game

1. Add the game on the [Games](games.md) page.
2. Open **Lighting** and click the game under **When something happens**.
3. Choose **Subtle**, **Recommended** or **Intense**.

To change a single moment, click it in the list. The switch next to the game's name turns all
of its reactions off. A moment can also play an animation of your own: choose **Animation** and click **Edit the
animation**. For lights that follow a game's values, such as a health bar, see [Make your own game
effects](game-effects.md).

<picture><source media="(prefers-color-scheme: dark)" srcset="../images/guide/reactions-dark.webp"><img alt="The reactions of War Thunder: the pack at the top, then each moment with its animation" src="../images/guide/reactions-light.webp"></picture>

## React to a temperature

Click **+** next to **When something happens** and choose **A reading crosses a value…**. Set the reading, the value and
the animation. With **Stay on while it lasts**, the light stays on for as long as the reading is over that value. It
also comes on by itself, fading in, if the reading is over the value already when you switch profiles.

If you also want a message, or want the PC to shut down, use an [alert](alerts.md#set-an-alert-of-your-own).

## React to music

Click **+** next to **When something happens** and choose **On the beat** or **When the music starts** under **Music**.
Candela then listens to the sound, also without a sound layer. It reacts at most 3 times a second.

## See what a coding agent is doing

Your keyboard can glow amber while Claude Code or Codex waits for you. [Lights for coding agents](coding-agents.md)
explains how to set that up.

## A word on flashing

The strobe animation flashes three times a second unless you set it faster. Faster flashing can trigger seizures in
people with photosensitive epilepsy. Candela warns you when you set **Strobe**, **Pulse** or **Flash** to more than
that. **Steady colour** doesn't flash. An **Audio** pulse on the beat flashes at most three times a second, however fast
the music is, and never goes fully dark between beats. It warns you as well if you switch off **Limit flashes**.
Events that come quickly one after the other, such as damage in a fight, keep a flash lit instead of flashing each time.

## Nothing happens

If a game's reactions don't play, open the game on the **Games** page and look at **Recent events**. If the list stays
empty while you play, the game isn't connected yet. Reactions also belong to a profile, so a game with its own profile
needs them there.

If a gauge stays empty, its reading has no value right now. If the music effect stays dark, the layer's settings say
why. **Nothing playing** means there is no sound on the device you chose under **Sound from**.
