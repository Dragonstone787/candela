# Contributing to Candela

You don't need to write code to help. If you try an experimental driver and tell us whether it works, or record what
your device's own app sends, that's often worth more than code.

If you'd like to ask something first, come to [Discord](https://discord.gg/CGmvFxNQ6q).

If you found a security hole, please don't open an issue. [SECURITY.md](SECURITY.md) says where to send it.

## Asking for a device

Open a **Device request** and tell us the model, its USB ids and what Candela should do with it. `candela probe` lists
the ids of everything that's plugged in, as `VID:PID`.

Maybe Candela knows your device already, but the driver is experimental. Then turn on **Modules › Experimental
drivers**, try it and tell us what works. As soon as somebody has confirmed a driver on the real device, it's no longer
experimental. Please add the output of `candela probe --json`. It shows what Candela makes of every device in your PC
and doesn't open any of them.

### Recording a capture

A recording of what the maker's app sends to your device is the biggest help you can give us. Candela has a module for
it, **Device capture**. You change one thing at a time in the app and write down what you changed, and Candela records
the messages. It takes about fifteen minutes, and [this page](docs/develop/devices/capturing.md) goes through it step by
step.

If you already have a `.pcap` or `.pcapng` from Wireshark, attach it to the request and write down what you changed and
when.

## Reporting a bug

Open a **Bug report** and describe what you did, what you expected and what happened. Please add the problem report:

1. Turn on **Debug log** under **Settings › Expert** and make the bug happen again.
2. Click **Problem report** on the same page, then **Copy**. `candela report` prints the same text in a terminal.
3. Read it, untick what you don't want to send, and paste it into the issue.

The report leaves out passwords, addresses, serial numbers and names.

## Game integrations

Many games only need an adapter, a small file that you make in Candela without writing code. [The
tutorial](docs/develop/games/adapter-tutorial.md) takes about half an hour. With **Share** you can give the adapter to
other people, and they add it with **Import a game…**.

If that isn't enough for your game, open a **Game integration request** and tell us what the game publishes, for example
a telemetry API, game-state integration or log files. Candela never reads a game's memory and never injects anything, so
we can't support a game that publishes nothing.

## Changing the code

If you're planning something big, open an issue first so we can talk about it. The [developer
docs](docs/develop/README.md) explain how Candela is built. To see it running with pretend devices, without it touching
your own:

```sh
cargo run -p candela-daemon -- --demo --no-hid --web-dir web \
    --config demo/config.json --open-local-api
```

Only one Candela can run on a computer, so quit your own first. [Building](docs/develop/building.md) lists what you have
to install and explains the options.

Before you send a pull request, run the tests and Clippy for everything, and the checks of the web interface if you
changed it (Node 22 or newer):

```sh
scripts/test-all.sh
npm --prefix web ci
npm --prefix web run check
```

Code for Windows also has to pass Clippy for `x86_64-pc-windows-gnu`, which [works from
Linux](docs/develop/building.md#windows-from-linux). More about all of this is in [Testing](docs/develop/testing.md).
The tests never touch real hardware. If you run a driver on a real device, close the maker's app first.

### Rules for drivers

Please read the [safety rules](docs/develop/devices/safety-rules.md) before you write a driver, because a wrong message
can break a device for good. These are the most important ones:

- Colours, effects and speeds never go into a device's flash or EEPROM, which wears out. Only something the user wants
  to save may be written there, such as a mouse setting or a wallpaper.
- Keep to the device's pace, its keepalive and its power limits.
- Don't send anything to a fan or a pump until the user has picked a mode for it, and never run a pump below its safe
  minimum. When Candela stops, every channel goes back to its exit setting.
- A new driver is experimental until somebody has confirmed it on the real device.

Don't copy code from GPL projects such as OpenRGB, liquidctl or OpenLinkHub. If you learned from such a project how a
device talks, the driver has to be built in a [clean room](docs/develop/devices/protocols-and-clean-room.md), where one
person writes down the facts and somebody else writes the code. You can port code from MIT, Apache and BSD projects.
Name the project, the file and the licence at the top of your file and in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

### Rules for all code

- A feature that's turned off costs nothing. It has no polling, no threads and no helper processes, and the web
  interface does nothing while no page is open.
- Never inject into a game or open its process.
- Old settings files still have to load. Give new fields `#[serde(default)]` and a default that keeps what Candela does
  today.
- Match the code around you, write comments that say why, and put the tests next to the code.
- Don't run `cargo fmt`. The code isn't formatted with it, so it would change files all over the project.
- Don't leave a TODO or FIXME. Finish it, or say in the pull request what's missing.
- The web interface is plain HTML, CSS and JavaScript with Lit and has no build step. Please don't add glow or bloom.

### Recording a replay trace

If you have the real device, you can record a conversation with it and play it back in a test. That way we can check a
changed driver without the device. [Replay traces](crates/candela-drivers/tests/README.md) explains how.

## Licence

Candela is open source under the Apache License 2.0 ([LICENSE](LICENSE), [NOTICE](NOTICE)). Anyone may use, change, share
and sell it. What you send in is under the same licence (its section 5).
