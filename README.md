# <img src="web/icon.svg" width="48" height="48" align="center" alt=""> Candela

Candela controls the lights, fans and screens in your PC, whichever brands they come from. It runs in the background on
Windows and Linux, and you set it up in your browser. There's a Mac version too, but it [can do
less](docs/guide/install-macos.md#what-works-on-a-mac).

[Website](https://candelapc.com) · [Try it in your browser](https://candelapc.com/demo/) ·
[Documentation](https://candelapc.com/docs/) · [Discord](https://discord.gg/CGmvFxNQ6q)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/lighting-dark.webp">
  <img alt="Candela's Lighting page: a rainbow running over fans, memory, a graphics card, a monitor strip, a keyboard and a mouse" src="docs/images/lighting-light.webp">
</picture>

**Candela is still at an early stage.** Most of its drivers were written from descriptions of how a device talks, and
nobody has tried them on the real thing yet. We call these drivers experimental, and they stay off until you turn them
on. If you try one, please [tell us how it went](CONTRIBUTING.md#asking-for-a-device).

## What you can do with it

- Run one [effect](docs/guide/lighting.md) across the whole PC, or give each device its own
- Make the lights follow [music, your screen or a temperature](docs/guide/effects-and-reactions.md), or [what happens in
  a game](docs/guide/games.md)
- Control [fans and pumps](docs/guide/cooling.md) with curves, and get [a warning](docs/guide/alerts.md) when a pump
  stops
- [Tune the graphics card](docs/guide/graphics-card.md) yourself, or let Candela look for an undervolt
- Put [your own dashboard](docs/guide/screens.md) on the screen of a cooler or case, or on a spare monitor
- See frame rate and temperatures [on top of your game](docs/guide/on-screen-display.md)
- Take the noise out of [your microphone](docs/guide/audio.md) and give your stream its own mix
- Control [WLED, Hue, Govee, Nanoleaf](docs/guide/network-lights.md) and other lights on your network
- Switch things with [profiles](docs/guide/profiles.md), [hotkeys](docs/guide/hotkeys.md), [your
  phone](docs/guide/other-computers.md) or [Home Assistant](docs/guide/home-assistant.md)

The on-screen display, sound, screen colours, game lighting and hotkeys only work on Windows.

Candela has no account and no telemetry. [Privacy and safety](docs/guide/privacy-and-safety.md) lists what it does send,
and where.

## Install

Everything is on the [releases page](https://github.com/Dragonstone787/candela/releases).

**Windows 10 and 11:** Run `Candela-Setup.exe`. Windows warns you about an unknown publisher, because Candela isn't
code-signed. If you want RAM lighting, motherboard fans, the CPU temperature or graphics card tuning, tick **Install for
all users of this PC**. Then close the programs that have controlled your lights so far and do the [first
steps](docs/guide/first-steps.md). ([More about Windows](docs/guide/install-windows.md))

**Linux (x86-64, glibc 2.35 or newer: Ubuntu 22.04, Debian 12, Mint 21, Fedora 36 and later):** Unpack
`candela-linux-x64.zip` into `~/.local/opt`, link `candela` and `candelaw` into `~/.local/bin` and give your account
[access to the devices](docs/linux-permissions.md). [Turn on its
service](docs/guide/install-linux.md#start-candela-when-you-sign-in), then open the page with `~/.local/bin/candela
open`. ([More about Linux](docs/guide/install-linux.md))

**macOS 11 and later:** There's no download yet, so you have to [build it yourself](docs/guide/install-macos.md). That
takes a few commands.

If you only want to look around, turn on **Settings › This PC › Demo devices** after installing. Then you can try
everything with made-up hardware.

## Does it work with my hardware?

Search for it in the [list of all models](docs/guide/devices-list.md). There are more than 1,500 from over 60 brands,
but nearly all of them are still experimental. If yours isn't there, [these things may
help](docs/guide/devices.md#if-your-device-isnt-listed).

## Help

The [documentation](docs/README.md) explains every page of the program. If something doesn't work, look into
[Troubleshooting](docs/guide/troubleshooting.md) first, then [report it](CONTRIBUTING.md#reporting-a-bug). For questions
there's also [Discord](https://discord.gg/CGmvFxNQ6q). Please report security holes [in private](SECURITY.md).

## Join in

You can [connect a game](docs/develop/games/adapter-tutorial.md) or [describe a
fan](docs/develop/devices/device-rules-and-components.md) without writing code. The service is written in Rust and the
web interface in plain JavaScript with Lit. [CONTRIBUTING.md](CONTRIBUTING.md) and the [developer
docs](docs/develop/README.md) tell you where to start, and for your own scripts there's an [HTTP
API](docs/develop/api/README.md).

## Licence

Candela is open source under the Apache License 2.0 ([LICENSE](LICENSE), [NOTICE](NOTICE)). You can use, change and share
it, at home and at work, as long as you keep its notices and say what you changed. Code from other projects keeps [its own
licence](THIRD-PARTY-NOTICES.md).

There's no warranty, and you use Candela at your own risk. Please read the [disclaimer](docs/guide/disclaimer.md).

Candela is an independent project. None of the companies whose devices, programs or games it names made it, endorse it
or support it. Their names and trademarks belong to them and are only used to say what Candela works with.
