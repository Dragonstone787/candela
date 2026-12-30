# Fans, strips and renamed devices, without code

Two kinds of small JSON files teach Candela about new hardware:

- A component describes something you plug into a controller, such as a fan or a strip, and says where its LEDs are.
- A device rule says that a USB device with an unknown id works like one Candela already knows.

You can make both in the program and send them to others as a file or as text.

## Where to find them

Open **Modules** and click the module of your controller, for example the one for your motherboard's ARGB headers or
your fan hub. Then click **Add** under **Custom hardware**.

| Entry | What you get |
|---|---|
| **New device type** or **New fan type** | A component with two rings to start from |
| **New one-ring fan** | A component with one ring |
| **New strip** | A component with one line |
| **New device rule** | A device rule |
| **Import a file…** | Opens a file somebody sent you |

The menu only shows what fits that module. Below it are the lists with Candela's own components and yours. **Copy to
change** makes a copy of one of Candela's, which is often the quickest start.

You can only change these lists on the PC Candela runs on.

## Components

A component is a box in millimetres with groups of LEDs in it. The groups are in the order in which the wire goes
through them. This is a 120 mm fan with 8 LEDs in the hub and 24 around the frame:

```json component
{
  "format": "candela.component/1",
  "id": "user.my_fan",
  "name": "My fan",
  "vendor": "Example",
  "kind": "fan",
  "size_mm": [120, 120],
  "groups": [
    { "name": "Hub ring", "shape": "ring", "count": 8,
      "center": [60, 60], "radius": 20 },
    { "name": "Frame", "shape": "ring", "count": 24,
      "center": [60, 60], "radius": 54,
      "start_deg": 180, "clockwise": false }
  ],
  "fits": ["argb"],
  "version": 1
}
```

The first LED is at the top of the hub ring. After those 8, the wire goes to the bottom of the frame, which is 180°, and
continues anticlockwise.

### Find out the order

The order of the LEDs isn't in any data sheet, so you have to try it out.

1. Make a component with the right number of LEDs. Count them, or raise the number until the last one lights up.
2. Put the component on the port and give it a slow rainbow or a single moving light.
3. Look where the light starts and which way it runs.
4. Change `start_deg`, `clockwise` or `reverse` and look again.

### The fields

| Field | What it is |
|---|---|
| `format` | `candela.component/1` |
| `id` | 3 to 64 lower-case letters, digits, `.`, `_`, `-`, starting with a letter or a digit. We start our own with `user.` |
| `name` | Up to 80 characters |
| `vendor` | Up to 60 characters, optional |
| `kind` | Which drawing it gets: `fan` (default), `round` (a pump head or block), `strip` or `other` |
| `size_mm` | Width and height of the box, 5 to 2000 mm |
| `groups` | 1 to 16 groups with at most 255 LEDs together |
| `fits` | Where it can be used, see below |
| `description`, `author` | Up to 600 and 80 characters, optional |
| `version` | A whole number. Raise it with each change so that people can tell copies apart |
| `mount` | `cpu` for a pump head or CPU block. The layout then puts it on the motherboard's socket |
| `copies` | More places where an LED shows, for example on a mirrored strip: `[{ "led": 0, "at": [10, 110] }]`. `led` counts from 0 |

Positions are in millimetres from the top left corner of the box, seen from the lit side. Angles are in degrees,
clockwise from 12 o'clock. The LEDs have to be inside the box, but they may stick out by a tenth of its longer side.

### The shapes

Each group has a `name` (up to 40 characters) and a `shape`. With `reverse: true` its order runs the other way, and
`led_mm` is the size an LED is drawn at, from 1 to 30 (default 4).

| `shape` | Fields | The LEDs are |
|---|---|---|
| `ring` | `count`, `center`, `radius`, `start_deg` (default 0), `clockwise` (default true) | spread evenly around a circle |
| `arc` | `count`, `center`, `radius`, `start_deg`, `end_deg` | spread from one angle to the other, with one at each end |
| `line` | `count`, `from`, `to` | spread from one point to the other, with one at each end |
| `points` | `points` | exactly at these points, in this order |

```json component
{
  "format": "candela.component/1",
  "id": "user.odd_part",
  "name": "One of each shape",
  "kind": "other",
  "size_mm": [120, 120],
  "groups": [
    { "name": "Arc", "shape": "arc", "count": 5, "center": [60, 60], "radius": 40,
      "start_deg": -90, "end_deg": 90 },
    { "name": "Bar", "shape": "line", "count": 10, "from": [10, 110], "to": [110, 110],
      "reverse": true },
    { "name": "Corners", "shape": "points", "points": [[5, 5], [115, 5]], "led_mm": 6 }
  ],
  "fits": ["argb"],
  "copies": [{ "led": 0, "at": [20, 80] }]
}
```

### Where it fits

| `fits` | Where |
|---|---|
| `argb` | Every port that just sends colours down a wire: a motherboard's ARGB header, a channel of a Lighting Node, an OpenRGB zone where you can set the LED count |
| `corsair_rgb` | Corsair's older 4-pin RGB channels and ports. These parts are offered on `argb` ports too |
| `lianli_wireless:<code>` | A fan of this type on Lian Li's wireless controller |
| `corsair_icue_link:<type>` | Every model of this type on an iCUE LINK hub |
| `corsair_icue_link:<type>:<model>` | Only this model |

The last three are for controllers that know what is plugged in. If yours reports a code Candela doesn't know, click
**Look for devices again** on the Devices page, and a note tells you the number to put here.

If several components fit, yours is used before Candela's.

## Device rules

```json rule
{
  "format": "candela.device/1",
  "id": "user.aura_rev_9",
  "name": "Aura LED controller (rev. 9)",
  "vendor": "ASUS",
  "usb": { "vid": "0b05", "pid": "19f9" },
  "like": { "vid": "0b05", "pid": "19af" }
}
```

This rule tells Candela to open the USB device `0b05:19f9` like `0b05:19af`, ASUS's Aura LED controller.

| Field | What it is |
|---|---|
| `format` | `candela.device/1` |
| `id`, `name`, `vendor`, `description`, `author`, `version` | The same as for a component |
| `usb` | The ids of the new device in hex |
| `like` | The ids of a HID device Candela supports |

Only write a rule if your device really has the same controller inside. A different one can read the messages as
something you don't want. [Here is how to find out](overview.md#is-it-really-the-same-controller).

A device opened by a rule always counts as experimental, so nothing happens until **Experimental drivers** is on. The
driver sends it exactly what it would send the known device. A rule never takes over a device Candela already supports.

Some things don't work with rules, on purpose:

- `like` can't be a device whose driver runs fans, a pump or a power supply, because nobody has checked your variant.
  The only exception is Corsair's lighting devices from the Lighting Node driver (Lighting Node Pro and Core, LS100,
  LT100, SPEC-OMEGA RGB). A rule only gets their lighting, and a test makes sure of that. A Commander Pro doesn't work.
- `usb` can't be a device that a driver avoids for a good reason, for example because it's in the middle of a firmware
  update or known to use another protocol. The error message tells you the reason.
- A rule never opens a security key, a bar code scanner or a card reader, whatever its ids. Candela tells them apart by
  their HID usage pages (F1D0, 8C and 8E).
- If a rule opens your device as one of Corsair's peripherals or as a headset from HyperX, SteelSeries or Logitech G
  (HID++), you only get lighting and readings, and no settings such as sidetone or auto-off.
- Some drivers check the real ids and refuse other devices. Some modules don't offer rules at all, because their driver
  runs fans or because the maker's other devices may read the same messages differently.

If your rule works, please [open an issue](../../../CONTRIBUTING.md#asking-for-a-device) with the ids. Then we add the
device to Candela and nobody else needs the rule.

## The files

Each component and each rule is one file next to Candela's settings, in `%APPDATA%\candela` on Windows and
`~/.config/candela` on Linux. Components are in the folder `components`, rules in `devices`. The program names the files
`<id>.json`, and so does an exported setup, but any name works.

Candela reads the files when it starts and each time it looks for devices. If it can't use one, it leaves that file out
and shows a note with the reason. A rule that isn't allowed, such as an old one for a fan hub, stays in the list as *not
used*, so you can delete it. You find it under **Device rules** in its module, or on the Modules page itself if Candela
doesn't know the `like` device.

To share a component or a rule, click **Share** in the editor. The other person opens it with **Import a file…**, sees
what's in it and saves it. These files only have numbers and names in them, so nobody can sneak in code.

The code for components is in [`component.rs`](../../../crates/candela-core/src/products/component.rs) and the one for
rules in [`rules.rs`](../../../crates/candela-drivers/src/rules.rs). The API is under [Shared
files](../api/components.md#shared-files-import-and-device-rules).
