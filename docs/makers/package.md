# maker.json

This file says who you are and what your products can do. The kit's `check` finds mistakes in it and tells you where
they are. For a complete example, see [`makers/example/maker.json`](../../makers/example/maker.json).

## The file

```json
{
  "format": "candela.maker/2",
  "maker": "example",
  "name": "Example Lighting",
  "version": "1.0.0",
  "about": "Two strips, a fan and a pump.",
  "website": "https://example.com",
  "support": "https://example.com/support",
  "products": []
}
```

| Field | What it is |
|---|---|
| `format` | `candela.maker/2`. The older `candela.maker/1` has no pictures, drawing, page, screens, updates or connections other than HID |
| `maker` | Your id: 2 to 32 small letters, digits or `_`. Never change it, or your users lose their settings |
| `name` | Your name: letters from A to Z, digits, spaces and `. , - & + ' !` |
| `version` | `1.4.0`, or `1.4.0-beta.1` for a test version |
| `about` | One or two sentences, up to 600 characters |
| `website`, `support` | Addresses that start with `https://` |
| `logo` | A [picture](#pictures) in the package. It only shows while your package is verified |
| `products` | 1 to 200 products |

Candela doesn't accept fields it doesn't know, so that you notice typos.

## Products

```json
{
  "id": "hub_pro",
  "name": "Hub Pro",
  "kind": "controller",
  "usb": [{ "vid": "1209", "pid": "0001", "usage_page": "ff00" }],
  "module": "hub.wasm",
  "messages": [],
  "fans": []
}
```

| Field | What it is |
|---|---|
| `id` | Its id in the package. Never change it |
| `name` | The name on the box |
| `kind` | `motherboard`, `gpu`, `memory`, `fan`, `cooler`, `led_strip`, `keyboard`, `mouse`, `mousepad`, `headset`, `display`, `controller`, `power_supply` or `other`. The picture and the place on the layout depend on it |
| `usb` | How Candela recognises the device, see below |
| `module` | The file with the code. Several products can use the same one, and `candela_open` tells it which product it is |
| `messages` | Everything the module may send |
| `fans` | The fans and pumps it drives |
| `screens` | Its [screens](#screens) |
| `picture` | A photo of it, a [picture](#pictures) in the package |
| `drawing` | Where its LEDs are, a [drawing](#the-drawing) in the package |
| `page` | What [its page](#the-devices-own-page) shows |
| `update` | How its [firmware is installed](firmware.md#install-it) |
| `same_serial` | `true` if all units have the same serial number. Candela then tells them apart by their USB port |
| `like` | Instead of `module` and everything that belongs to it: the USB id of a product that Candela already drives and that works exactly like yours, `"1b1c:0c1a"` |

Products with `like` use Candela's own driver. If that driver is experimental, users have to turn on experimental
drivers.

## USB ids

`vid` and `pid` are the two ids in hex. Many devices have several HID interfaces, and with `interface`, `usage_page` and
`usage` you say which one is yours. All three are optional, and the last two are in hex as well. If you leave them out,
Candela takes the first interface that fits, and that's often the wrong one.

Two products can't have the same id and interface. If Candela has its own driver for the id, your package gets the
device. Users see that before they add the package.

## Raw USB and serial ports

`by` says how the device is reached: `hid` (the default), `bulk` or `serial`. A product can have HID and one of the
others, for example a cooler whose screen takes its pictures on an endpoint of its own:

```json
"usb": [
  { "vid": "1209", "pid": "0001", "usage_page": "ff00" },
  { "vid": "1209", "pid": "0001", "by": "bulk", "out": "02" }
]
```

| Field | What it is |
|---|---|
| `out`, `in` | For `bulk`: the endpoints, below `80` and above it. Without them Candela takes the interface's first ones |
| `baud` | For `serial`: the speed, 115200 if you leave it out |

What goes this way has `"report": "data"` in the list of messages.

Raw USB needs an interface of class `FF`, and on Windows its WinUSB driver. Your device can ask for that driver itself,
so that nobody has to install anything: its firmware needs Microsoft's OS 2.0 descriptors with `WINUSB` in them.

A serial port is found by the USB id of the device. Candela refuses the ids of plain USB-to-serial chips and of
development boards, because nobody knows what is behind them, so your product needs an id of its own.

Two units of one product that each have HID and another connection need serial numbers of their own. Otherwise Candela
can't tell which two belong together.

## Messages

List every kind of message the module sends. If one isn't here, Candela doesn't send it and the module gets an error.

```json
[
  { "report": "output", "starts": "00 A0", "length": 65, "about": "colours of up to 20 LEDs" },
  { "report": "output", "starts": "00 A4 00", "length": 65, "about": "the fan's speed",
    "speeds": [{ "fan": "fan", "at": 3, "full": 100, "hands_back": 255 }] },
  { "report": "output", "starts": "00 5A", "length": 65, "stores": true, "about": "keeps the colour" }
]
```

| Field | What it is |
|---|---|
| `report` | `output`, `feature`, `output_control` (an output report on the control pipe) or `data` (raw USB or a serial port) |
| `starts` | The first bytes in hex, starting with the report id (`00` if there is none; `data` has no report id). `??` means any byte |
| `length` | The longest it can be, with the report id: up to 4096 bytes, `data` up to 1 MB |
| `about` | What it does. Users see this |
| `stores` | `true` if the device stores it in its memory, which wears out |
| `speeds` | Where the speed of a fan or pump is, see below |
| `frees` | Ids of fans that go back to the device's own control with this message |

Be as exact as you can: `00 A0` is better than `00`. If a message matches several entries, the limits of all of them
count.

Data has no ends of its own, so the device counts bytes to know where a message stops. As soon as one kind of `data` has
`speeds`, `frees` or `stores`, all `data` of the product goes out at exactly its `length`, and kinds that start alike
need the same length. On a serial port they can then have at most 4096 bytes. If a call runs out of time, the rest of
the message still goes out before the next one.

## Fans and pumps

```json
{
  "id": "pump", "name": "Pump", "kind": "pump", "lowest": 40,
  "safe": [{ "report": "output", "data": "00 A4 01 64", "length": 65 }]
}
```

| Field | What it is |
|---|---|
| `id`, `name` | Its id in the package, and the name users see |
| `kind` | `fan` or `pump` |
| `lowest` | The lowest speed in percent. At least 20 for a pump |
| `can_stop` | `true` if the fan stops at 0 %. Not possible for a pump |
| `hands_back` | `true` if the device can control it by itself again |
| `rpm` | `false` if the device doesn't report the speed |
| `safe` | One to eight messages that make it safe without your code |

Candela sends the `safe` messages when your module has crashed. The last one has to set this fan to full speed or give
it back to the device, and none of them may slow down another fan.

Candela also checks the speed in every message, in case your module has a bug. For that it has to know where the speed
is, so add `speeds` to the message that sets it:

| Field | What it is |
|---|---|
| `fan` | The id of the fan or pump |
| `at` | Which byte the speed is in. The report id is byte 0 |
| `full` | The number for full speed, 100 if you leave it out. If this number or `hands_back` is above 255, the speed takes two bytes |
| `low_first` | `true` if the lower of the two bytes comes first |
| `hands_back` | The number that gives the fan back to the device. It has to be higher than `full` |

Candela refuses every message with a speed below `lowest`. If one message sets several fans, list all of them.

## Screens

Your module only sends pictures. Candela draws them, so its dashboards, its designer, photos, videos and games' data work
on your screen as on any other.

```json
"screens": [
  { "id": "front", "name": "Screen", "width": 512, "height": 200, "format": "jpeg", "most_bytes": 60000,
    "fps": 10, "brightness": true }
]
```

| Field | What it is |
|---|---|
| `id`, `name` | Its id in the package, and the name users see |
| `width`, `height` | In pixels, as people look at it: 16 to 2560 |
| `round` | `true` if it's round |
| `format` | `jpeg`, `rgb565` (two bytes for each pixel, the lower one first), `rgb565_high_first`, `rgb888` or `bgr888` |
| `quality` | For JPEGs, 1 to 100, 85 if you leave it out |
| `most_bytes` | The largest JPEG it takes. A picture that would be larger gets a lower quality |
| `turned` | 90, 180 or 270 if the panel is built in turned. Candela turns each picture to the right by that much |
| `fps` | The most pictures a second it takes, up to 60 |
| `brightness` | `true` if the module can set its brightness |
| `again_every_ms` | Set this if it goes back to its own picture when it doesn't get one this often |

A picture can have up to 3 MB, and a product up to 4 screens.

## Pictures

Pictures are PNG or WebP files in the package, for example `pictures/hub.webp`, up to 2 MB and 4096 pixels each way.
WebP files are smaller. Candela doesn't take other formats, because an SVG can hold scripts.

A product's `picture` shows on its page and in the list of devices. Use one with a transparent background, because
Candela has a light and a dark look.

## The drawing

A file such as `drawings/hub.json` says where on the product each LED is. Candela then shows the light on your product's
picture, and effects run across it the way it's built.

```json
{
  "size_mm": [160, 90],
  "picture": "pictures/hub_top.webp",
  "screen": [16, 20, 128, 50],
  "zones": [
    { "along": [[8, 9], [152, 9]], "shape": "rect" },
    { "ring": [80, 45, 20] }
  ]
}
```

Everything is in millimetres from the top left corner.

| Field | What it is |
|---|---|
| `size_mm` | Width and height of the product |
| `picture` | A photo from the front that shows only the product, from edge to edge |
| `paths` | Lines instead of a photo: `role` (`body`; `detail` for lines on it; `recess` for an opening, darker; `trim` for a metal strip, lighter; `screen`, `diffuser` or `outline`), `d` (path data as in SVG), `detail` from 1 (always shown) to 3 (only when it's large), and `zone` for a diffuser that glows with that zone |
| `screen` | Where the picture of its screen goes: left, top, width, height |
| `zones` | Where the LEDs of each zone are, in the order the module describes them |

Each zone has one of these:

| Field | Its LEDs are |
|---|---|
| `leds` | At these points |
| `along` | Spread evenly along a line through these points, however many there are |
| `ring` | On a circle, given by its middle and radius. The first LED is at the top, and they go clockwise |
| `within` | In a rectangle (left, top, width, height), as the zone's own layout has them |

`size` (width and height) and `shape` (`dot`, `rect` or `key`) say how one LED looks.

## The device's own page

This says what goes together on your product's page, from top to bottom. Candela draws it with its own controls, so it
fits both looks, a phone, a keyboard and every language.

```json
"page": [
  {
    "title": "Loop",
    "help": "What the water does.",
    "items": [
      { "show": "reading", "of": "water", "as": "graph" },
      { "show": "fan", "id": "pump" },
      { "show": "button", "key": "fill", "label": "Fill the loop",
        "confirm": "The pump runs at full speed for a minute. Keep the tank full." }
    ]
  }
]
```

A section has a `title`, `help` (behind its "?") and `items`:

| `show` | What it is |
|---|---|
| `option` | One of the module's settings: `key` |
| `reading` | A sensor, or a fan's speed: `of` with its id, `as` with `value`, `bar` (from `min` to `max`) or `graph` (the last minutes) |
| `fan` | A fan or pump with its speed and the way to its curve: `id` |
| `button` | `key`, `label`, `help`, and `confirm`, which Candela asks first. The module's `press` gets the key |
| `picture` | `file`, a picture in the package, and `label`, what it shows for people who can't see it |
| `text` | `text` |
| `link` | `label` and `url`, starting with `https://` |
| `area` | A [drawing area](module.md#drawing-areas): `id`, `label`, `width`, `height`, `fps` (10 if you leave it out, at most 30), and `touch` if it takes clicks and drags |

Candela leaves out what the device doesn't have. Settings that no section names stay in the device's settings.

## Other languages

Write everything in English, in `maker.json` and in what the module says. For other languages put a file into `texts/`,
named `de.json`, `es.json`, `fr.json` or `pt-BR.json`, with each English text and its translation:

```json
{ "Fill the loop": "Kreislauf füllen", "Water": "Wasser", "Strip {n}": "Streifen {n}" }
```

`{n}` stands for a number. `candela-maker try` prints which texts have no translation yet. Candela uses them for your own
devices only.

## The package file

The kit makes `<maker>-<version>.candela-maker`. The file contains `maker.json` and the modules, and also
`practice/<product>.json`, the pictures, drawings and texts, `LICENSE` and `README.md` if you have them.

| | Limit |
|---|---|
| The file | 16 MB |
| Unpacked | 32 MB, 256 files |
| One module | 2 MB |

At the start of the file are your public key and an Ed25519 signature over everything after it, in the format of
minisign. The signed comment has the maker's name and the version in it, so nobody can pass off one package as another.
Candela checks the signature and the comment before it reads the rest, and again at every start.
