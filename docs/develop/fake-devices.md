# Fake devices

You can work on nearly all of Candela without owning a single RGB fan. The [demo](#the-demo) is enough for the web
interface, effects, games and screenshots. The tests of a driver use a [mock](#mocks), and if you want to try the driver
in a real Windows, there are [fake USB devices](#fake-usb-devices).

## The demo

```sh
cargo run -p candela-daemon -- --demo --no-hid --web-dir web \
    --config demo/config.json --open-local-api
```

[Building](building.md#run-the-demo) explains the options. If Candela is installed, you can use that one instead: quit
it and write `candela` in place of `cargo run -p candela-daemon --`.

You get about ten devices with lights: a hub with fans, a cooler, a motherboard, a graphics card, RAM, a keyboard, a
mouse and a strip. There are also two LCD screens, fans and pumps that react when you set them, and a moving picture
that stands in for your monitor in the ambient light. Things a test machine usually doesn't have are pretended as well,
such as sound devices, Wave Link and a Tailscale address.

All of this only exists in memory. The demo opens no real graphics card, and it changes nothing on the PC itself:
starting with Windows, installs, other lighting programs and the games' libraries are refused while it runs, and an
alert that would shut the PC down only writes to the log. The demo still looks for updates, but it never installs one,
whatever Settings › Updates says.

Some things stay real. The readings come from your PC's own sensors. On Windows the sound devices are your own, so the
Audio pages change real volumes. Without `--no-hid` your USB devices are opened and driven, and the emergency service
doesn't run in a demo, so nothing hands a pump or a fan back if the demo crashes.

The code of the devices is in [`virtual_device.rs`](../../crates/candela-core/src/virtual_device.rs), that of the
screens in [`virtual_lcd.rs`](../../crates/candela-lcd/src/virtual_lcd.rs). If the file you give `--config` is in
another folder, you get a fresh Candela with its own settings, adapters and components, but you still can't run two at
once.

### The demo on the website

The demo on Candela's website runs without a service. It's the normal web interface with one more module,
`web/demo/demo.js`, which answers `fetch('/api/…')` and the live connection in the browser. Nothing from `web/demo/`
ends up in Candela itself.

```sh
node site/serve.mjs     # then open http://127.0.0.1:5185
```

This shows the whole website with the demo in it.

The answers in `web/demo/data/` are recorded. If you change what the API answers, run `scripts/record-demo.sh` and read
the `git diff`. The script starts the service with `--demo --no-hid`, so quit your own Candela first.

If you add a GET route, the recording stops and `demo-data.test.js` fails until you say in `web/demo/tools/plan.js` what
the demo should do with the route: keep the recorded answer, work it out in the browser, or leave it out, with the
reason.

The readings, the lights, the screens, a game and a device to record (`capture.js`, with the guide and the pretend
maker's app in `maker.js`) are worked out in the browser. `routes.js` has everything a visitor can change, and those
changes stay until "Start over". The demo refuses all other changes with one sentence, and that includes the changes of
a new page until you add them to `routes.js`.

The recording must not have anything private in it. The recorder replaces what it finds about your PC and stops if
something still looks like a path, an address, a serial number or a name (`web/demo/tools/privacy.js`). A test checks
the recording once more.

### Games

The [adapter tutorial](games/adapter-tutorial.md) comes with a pretend game, a small Python script. You can also fire a
game's events by hand with **Try it** on its page.

## Mocks

| Mock | Takes the place of | Where |
|---|---|---|
| `MockIo` | A HID device | `candela-drivers/src/hid_util.rs` |
| `Answering` | A HID device that answers by a rule | `candela-drivers/src/read_only.rs` |
| `ReplayIo` | A HID device, played back from a recording | `candela-drivers/src/hid_util.rs` |
| `MockBus` | An LCD screen over HID or raw USB, with its own clock | `candela-lcd/src/transport/mock.rs` |

[Write a driver](devices/a-new-driver.md#step-8-a-pretend-device-for-the-tests) shows how to use them.

## Fake USB devices

`candela-fakeusb` pretends to be USB devices and offers them over the network with USB/IP. When another computer or a
virtual machine attaches them, they look as if they were plugged in there. Windows loads its HID driver, and Candela
opens them with its real driver.

```sh
cargo run -p candela-fakeusb -- list
cargo run -p candela-fakeusb -- serve --device commander-pro --log packets.jsonl
```

On the test machine, attach them with [usbip-win2](https://github.com/vadimgrn/usbip-win2) on Windows, or with
`usbip attach` on Linux, which needs root and the module `vhci-hcd`.

| Fake | What it pretends to be |
|---|---|
| `lighting-node-pro` | Corsair's Lighting Node Pro |
| `commander-pro` | Corsair's Commander Pro with lighting, six fan headers and four probes |
| `coreliquid-s360` | The controller of an MSI cooler |
| `keychron-q6-he-8k` | A Keychron keyboard with its keys, layers and lights |
| `example-hub` | The made-up Hub Pro from `makers/example`, with two strips, a fan and a pump |

`http://127.0.0.1:7841/state` shows what the fake has received, such as the colour of each LED, the speed of a fan and
whether anything forbidden arrived. `/do/<name>/hang` makes it hang, so that it takes no more reports.

The fakes behave the way the [descriptions](devices/protocols-and-clean-room.md) of the devices say. A test with them
shows that the driver follows its description and that everything works through Windows, but you only find out with the
real device whether the description is right.

To add one, write a file in `crates/candela-fakeusb/src/devices/` with its descriptor and its answers, using only the
description, and add it to `KINDS`. Everything else is in [Fake USB devices](fake-usb-devices.md).
