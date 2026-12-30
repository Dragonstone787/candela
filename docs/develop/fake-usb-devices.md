# Fake USB devices

`candela-fakeusb` is a development tool that pretends to be USB devices and offers them over the network. On a test PC
with Windows or Linux they look as if they were plugged in, and Candela opens them with its real drivers. The tool isn't
in any release.

This page has all the details. If you just want to know which kinds of fake devices there are, see [Fake
devices](fake-devices.md).

## What a test with it tells you

The fakes behave the way our [descriptions](devices/protocols-and-clean-room.md) of the devices say. So a test with them
tells you whether the driver does what its description says, and whether everything on the way works in Windows: the
ids, the descriptors, the report lengths, the endpoints, and one answer for each command.

It doesn't tell you whether the description is right, so in the end you still need the real hardware. Where a
description doesn't say anything, we had to guess, for example the exact bytes of the report descriptor, the texts, the
timing, and how fans and temperatures react. Those guesses are [listed below](#what-we-had-to-guess) and in the file of
each device.

The fakes answer instantly and don't simulate USB errors or other programs that use the same device. You can tell each
of them to hang, though, and make the Coreliquid lose answers.

## The devices

| Name | Ids | What it is |
|---|---|---|
| `lighting-node-pro` | `1b1c:0c0b` | Two channels with up to 204 LEDs, firmware 0.10.4, a serial number with 32 hex digits |
| `commander-pro` | `1b1c:0c10` | The same lighting, six fan headers (4-pin fans on 1 and 2, a 3-pin fan on 3, nothing on 4 to 6), four probes (1 and 2 connected), three voltage rails, firmware 0.9.212, no serial number |
| `coreliquid-s360` | `0db0:6a05` | The controller of an MSI cooler, with a pump, radiator fans and a cap fan, their speeds and duties, the temperature of the liquid, and the five blocks of settings it stores. No serial number. The screen is a USB device of its own and isn't included |
| `keychron-q6-he-8k` | `3434:1060` | A keyboard with its key map (four layers with 6 rows and 22 columns, and the knob), its lighting settings and a light under each of the 108 keys |
| `example-hub` | `1209:0001` | The hub from [`makers/example`](../../makers/example) with two strips, a fan, a pump, a screen of 512 x 200 pixels and firmware in two slots. Use it to try a [manufacturer's package](../makers/README.md) |
| `usb-headset` | `1209:0002` | A USB Audio Class 1.0 headset with headphones, a microphone and sidetone, and no HID interface. Each copy has its own serial number (`HS0001`, `HS0002` and so on). Use it to try a headset's standard controls |

The two Corsair devices answer every command with one 16-byte report. They keep the colour of each LED (`32`) and show
the colours at a commit (`33`), but only on channels in software state (`38 ch 02`). After 20 seconds without a commit,
the channels go back to hardware state.

The speed of a fan moves towards the last duty from `23`, with a time constant of 0.8 s. Full speed is 2000 rpm for
4-pin and 1500 rpm for 3-pin fans, and a header without a fixed duty runs at 40 %. Temperatures change by ±0.5 °C, and
rise by up to 3 °C when the fans get slower.

Some commands are forbidden for Candela (`35`, `37`, `39`, `3B`, `04`, `05`, `24` to `29` and so
on). The fake answers them and records them under `forbidden`, so a test can check that Candela never sends one. Unknown
commands get the status `01` and are recorded under `unknown`.

The Coreliquid starts as if it had just been switched on, in mode 4 with fans at 60 %, the cap fan at 50 % and the pump
at 100 %. It only accepts settings if both halves arrive (`40`, then `41`), keeps the first four duties and temperatures
of each block, and changes its duties by 4 points in 3 s. Candela must not feed it temperatures (`85`), so a feed is
recorded under `forbidden`, and anything the description doesn't have under `unknown`.

The Keychron answers every request with one 32-byte report, which is the request with the answer filled in, or with `FF`
in front if it doesn't know the request. It doesn't type anything.

In its state, `changed` lists the keys that aren't as delivered, and `writes` has every change in order. `refused` has
what it was asked for but doesn't do: resetting the keys (`06`), jumping to the bootloader (`0B`) and writing a whole
block of keys at once (`13`). `lighting.stored` counts the requests that write the lighting to its memory (`09`,
`A8 02`), and has to stay 0.

The made-up hub has a second interface of class FF with a bulk endpoint (02) for its screen. Its Microsoft OS 2.0
descriptors name WINUSB for it, so Windows sets it up without an installer. Its state has the screen's `brightness`
(`null` while it shows its own picture), how many `pictures` and `bytes` it got, and whether the last one was a whole
`jpeg`. New firmware (`B0` to `B3`) goes into its second slot. It takes a file that begins with `HUB` and the version,
then stays silent for two seconds as if it restarted, and comes back with the new version. Told to `hang` in the
middle, it behaves like a device whose update stops.

The made-up headset has an audio control interface and two streaming interfaces, one for playback and one for the
microphone, 16 bits at 48 kHz. Its units: the stream goes through a mixer and a feature unit with volume and mute to the
headphones (terminal type 0402, Headset). The microphone goes to a feature unit with volume, mute and automatic gain and
from there to the PC, and also through a second feature unit (volume and mute), which is the sidetone, into the mixer.
Every unit answers `GET_CUR`, `GET_MIN`, `GET_MAX`, `GET_RES` and `SET_CUR`. A request for a control a unit doesn't have
is stalled and recorded under `unknown`. The state has each unit's values, the chosen alternate settings, the sampling
rate, and in `sets` every `SET_CUR` with its time in seconds since the device was made, so a test can check that
Candela writes nothing nobody asked for. Reads are never recorded. `mic-mute` and `mic-unmute` act like the button on
its cable, and `forget` empties `sets`.

The isochronous endpoints are only in its descriptors. A transfer to one comes back at once with every packet failed
(`-EXDEV`) and no data, and counts in `iso_refused`. Playing sound to it or recording from it doesn't work, but the
system's sound settings and the controls do.
## Use it

```sh
cargo build -p candela-fakeusb
target/debug/candela-fakeusb list
target/debug/candela-fakeusb serve --device lighting-node-pro --device commander-pro \
    [--bind 0.0.0.0:3240] [--http 127.0.0.1:7841|off] [--log packets.jsonl] [--verbose]
```

The tool runs as a normal user, without root or a kernel module. The devices get the bus ids `1-1`, `1-2` and so on, in
the order you name them. You can name one twice, and if that device has a serial number, the two get different ones.
When you stop the tool with Ctrl+C, the devices are gone everywhere.

On Windows, install [usbip-win2](https://github.com/vadimgrn/usbip-win2) and use its `usbip.exe`:

```sh
usbip list -r <the other PC's address>            # what it exports
usbip attach -r <the other PC's address> -b 1-2   # plug one in
usbip detach -a                                   # unplug everything again
```

Candela only opens these devices if their module and experimental drivers are on. You can turn both on through the API.

With `--log` you get one line of JSON for each report and event, for example
`{"t":…,"device":"commander-pro","busid":"1-2","dir":"out","via":"interrupt","len":63,"hex":"2301410000…"}`. `dir` is
`out` (to the device) or `in`, and `via` is `interrupt` or `set_report`.

The address after `--http` shows what the devices have received:

| Request | What you get |
|---|---|
| `GET /` | A readable summary |
| `GET /state` | Everything as JSON |
| `GET /state/<busid or name>` | One device as JSON |
| `GET /do/<busid or name>/<what>` | Tells a device to do something |

Every device knows `hang` and `work`. A device that hangs doesn't take any interrupt OUT reports, so the PC's writes
stay open, but it still answers control requests. It hangs until you send `work`, or until it's unplugged or its USB
connection is reset. The Coreliquid also knows `quiet` (it stops answering), `answer` (it starts again), `lose-<n>` (the
next n answers get lost) and `liquid-<°C>`.

For example, this shows the colour of LED 5 on channel 1:
`curl -s 127.0.0.1:7841/state/1-2 | jq '.state.lighting.channels[1].shown[5]'`. For the duty of fan 2 it's
`jq '.state.fans[1].fixed_duty'`.

## Add a device

1. Write `crates/candela-fakeusb/src/devices/<name>.rs`. It needs a `pub static SPEC: HidSpec` with the ids, strings,
   endpoints, power and report descriptor, from which the USB part makes the other descriptors and answers all standard
   requests. It also needs a type that implements `FakeDevice`. Its `output_report` gets each output report, with the
   report id first if there is one, and returns the input reports. `state` and `summary` describe the device, and `tell`
   takes commands from a test.
2. Add it to `KINDS` in `devices/mod.rs`.
3. Only use the driver, its description or your own captures for its behaviour, never the source code of another
   project. List everything you guessed on this page.
4. Write unit tests for its commands, if possible with the golden packets from the protocol note.

A device can have one more interface with a bulk endpoint out (`bulk` in its `HidSpec`). A device that isn't HID, like
the headset, gives its own configuration descriptor (`config_descriptor`), its interfaces for the device list
(`interfaces`) and answers the requests it knows itself (`control`); everything else still goes through `usb.rs`.
Isochronous transfers go to `isochronous` and are refused. `get_feature` handles feature reads, and the server finds
interrupt endpoints by their address.

## What we had to guess

- Lighting Node Pro: the description has the shape of the report descriptor, which is the vendor usage page FFC0 with
  usage 01, a 16-byte input report, a 64-byte output report and an empty feature report, 33 bytes in total. The bytes
  themselves, the logical range and the usages 02 to 04 are ours. `bcdDevice` is 0x000A, because it seems to follow the
  middle number of the firmware. The endpoints (IN 81 and OUT 01 with 64 bytes, 1 ms, self-powered, 50 mA) are published
  for the Lighting Node Core, and we assume they're the same here. The serial number and the device id (`03`) are made
  up.
- Commander Pro: the report descriptor, the endpoints, the power, `bcdDevice` and the missing serial number are from the
  description. The name "Commander PRO", which fans and probes are connected, how speeds and temperatures behave and the
  voltages are ours.
- Both Corsair devices: for wrong arguments the fake answers `01` (a channel above 1, a plane above 2, more than 50
  LEDs, past LED 204, a port state other than 01 or 02) or `10` (a fan header `21`/`23` of 6 or more). The description
  only has `10` for rails and probes. `34` (begin) only marks the channel, because we don't know what it does on real
  ones. The fakes also treat SET_REPORT(output) like an interrupt OUT report and stall GET_REPORT, although neither is
  part of the protocol.
- Coreliquid S360: the ids, the usage page and usage, the reports and their length, the status, the blocks and the modes
  are from the description. The bytes of the report descriptor (one collection with the reports `D0` and `01`, 63 bytes
  after the id), the strings, the endpoints 81 and 01 with 64 bytes, 1 ms, 100 mA, `bcdDevice` 0x0100 and the full
  speeds (pump 3400, fans 2000, cap fan 4300 rpm) are ours. It only has the HID interface, which is interface 1 on the
  real cooler. Curves and modes that follow a temperature count as 50 %. The liquid stays at 34 °C unless you change it.
- Keychron Q6 HE 8K: the shape of the report descriptor is from the description of VIA and Vial, which is usage page
  FF60, usage 61, 32 bytes in with usage 62 and 32 bytes out with usage 63, no report ids, 25 bytes in total. The
  strings, `bcdDevice` 0x0100, the endpoints IN 81 and OUT 02 with 32 bytes every 1 ms, 500 mA, the firmware text, the
  first lighting and its 24 effects are ours. No key is ever held down.
- USB headset: everything is ours, from the USB Audio Class 1.0 rules: the ids (`1209:0002`, a test id), the strings and
  serial numbers, the unit numbers and how they are wired, the ranges and first values (headphones -40 to 0 dB in steps
  of 0.5 at -10 dB, sidetone -30 to 0 dB in steps of 1 at -12 dB, microphone -12 to +12 dB in steps of 0.75 at 0 dB with
  automatic gain on), 100 mA, the endpoint sizes and their sync types (adaptive out, asynchronous in) and that only 48
  kHz can be chosen. Real headsets often put a HID interface for their buttons beside it; this one has none.

## USB/IP

`src/usbip.rs` implements version 1.1.1 from the Linux kernel's `Documentation/usb/usbip_protocol.rst`:

- `OP_REQ_DEVLIST` lists the devices that aren't attached yet.
- `OP_REQ_IMPORT` attaches one, and is refused if the device is already attached.
- `USBIP_CMD_SUBMIT` and `USBIP_CMD_UNLINK` carry the control, interrupt IN, interrupt OUT and bulk OUT transfers.

An interrupt IN transfer waits until the device has a report. The answers to each output report are queued and go to the
oldest waiting IN transfer, in order. The devices run at full speed, and isochronous transfers don't work.
