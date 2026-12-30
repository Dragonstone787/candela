# Candela documentation

If you're new here, install Candela on [Windows](guide/install-windows.md), [Linux](guide/install-linux.md) or [a
Mac](guide/install-macos.md), then do the [first steps](guide/first-steps.md). They take a few minutes, and at the end
your lights are on.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/lighting-dark.webp">
  <img alt="The Lighting page of the demo: a rainbow over fans, memory, a graphics card, a monitor strip, a keyboard and a mouse" src="images/lighting-light.webp">
</picture>

To find out whether your hardware works, look at [supported devices](guide/devices.md) and the [notes on single
devices](guide/device-notes.md). You can also try Candela [without any
hardware](guide/first-steps.md#try-candela-without-hardware).

## Lights

- [Lighting](guide/lighting.md): effects, layers, and where your devices sit
- [Effects and reactions](guide/effects-and-reactions.md): light that follows music, the screen or a temperature
- [Games](guide/games.md): light that follows what happens in a game
- [Game lighting](guide/game-lighting.md): games that bring their own lighting
- [Lights on the network](guide/network-lights.md): WLED, Hue, Govee and more

## Fans and the graphics card

- [Cooling](guide/cooling.md): fans, pumps and curves
- [Graphics card](guide/graphics-card.md): make it quieter or faster
- [Stability test](guide/stability-test.md) and [benchmark](guide/benchmark.md): find out whether a change holds and
  whether it was worth it
- [Monitor](guide/monitor.md): all the readings, now and over time
- [Alerts](guide/alerts.md): a warning when something goes wrong

## Screens and sound

- [LCD screens](guide/screens.md) on coolers, cases and motherboards
- [On-screen display](guide/on-screen-display.md) in games
- [Audio](guide/audio.md): your microphone, and the volume of every program

## Everyday things

- [Profiles](guide/profiles.md) that switch when a game starts
- [Hotkeys](guide/hotkeys.md), mouse buttons, gamepads, the taskbar icon and the Stream Deck
- [Your phone and other computers](guide/other-computers.md)
- [Home Assistant](guide/home-assistant.md)

## Candela itself

- [Modules](guide/modules.md): turn features and hardware on and off
- [Appearance](guide/appearance.md), [updates](guide/updates.md), and [settings and
  backup](guide/settings-and-backup.md)
- [Troubleshooting](guide/troubleshooting.md) and [questions and answers](guide/faq.md)
- [Privacy and safety](guide/privacy-and-safety.md): what Candela sends, and to whom
- [Disclaimer](guide/disclaimer.md): what you use at your own risk
- [Privacy on this website](guide/website-privacy.md): what happens when you open it

## Advanced

- [Fan curves in detail](guide/fan-curves.md): shared curves, two sensors, speeds in rpm
- [Tune the graphics card by hand](guide/graphics-card-by-hand.md), with other values for a single game
- [Design your own screen](guide/design-a-screen.md) and give it to somebody
- [Sound for your stream](guide/stream-sound.md): viewers hear something else than you do
- [Change what your keys do](guide/change-keys.md), and [see a game's keys](guide/game-keys.md)
- [Lights for coding agents](guide/coding-agents.md): see when Claude Code or Codex needs you
- [Candela on a server](guide/server.md) and on the [command line](guide/command-line.md)
- [WinUSB on Windows](guide/winusb.md) and [device access on Linux](linux-permissions.md), when a device won't open

## Build something

You don't have to write code to [connect a game](develop/games/adapter-tutorial.md), which takes about half an hour, or
to [describe a fan or strip](develop/devices/device-rules-and-components.md). You can also:

- [Record what your device's own app sends](develop/devices/capturing.md), so somebody can write a driver
- [Write a driver](develop/devices/overview.md) in Rust
- [Make a theme](develop/themes.md) or [translate Candela](develop/translations.md)
- [Control Candela from a script](develop/api/README.md)
- [Bring in your own products](makers/README.md), if you make hardware
- [Work on Candela itself](develop/README.md)

If you're curious how Candela works inside, read about its [architecture](develop/architecture.md) or about [how we find
out what a device understands](develop/devices/protocols-and-clean-room.md). Every page is in the [table of
contents](SUMMARY.md). Please report security holes [in private](../SECURITY.md).
