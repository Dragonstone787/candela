# The module

The module is the code that talks to your device, a WebAssembly file without WASI. In Rust you write it with the library
`candela-sdk`, which every project of the kit has. In C and C++ use [`candela.h`](../../makers/sdk/candela.h). Zig and
others work too, as long as they can build for `wasm32` without a standard library that needs files.

## With the library

Your device is one type. Only `open` is required, and the others have a default.

```rust
use candela_sdk::*;

#[derive(Default)]
struct Hub {
    brightness: u32,
}

impl Device for Hub {
    fn open(&mut self, _: &Opened) -> Result<Description> {
        self.brightness = 100;
        Ok(Description::new()
            .firmware("1.3.0")
            .fps(60.0)
            .zone(Zone::row("Strip", 20))
            .setting(Setting::number("brightness", "Highest brightness", 10.0..=100.0, 5.0, "%", 100.0)))
    }

    fn frame(&mut self, colours: &[Rgb]) -> Result {
        let mut report = [0u8; 65];
        report[1] = 0xA0;
        for (to, colour) in report[2..].chunks_exact_mut(3).zip(colours) {
            let c = colour.at(self.brightness);
            to.copy_from_slice(&[c.r, c.g, c.b]);
        }
        hid::output(&report).say("The hub didn't take the colours")
    }

    fn setting(&mut self, _: &str, value: &str) -> Result {
        self.brightness = value.parse().unwrap_or(100);
        Ok(())
    }
}

candela_sdk::device!(Hub);
```

| Function | When Candela calls it |
|---|---|
| `open` | The device is open. Ask it what Candela should know, and describe it |
| `start`, `frame`, `stop` | Candela takes over the lighting, shows a picture, and gives the lighting back |
| `keepalive` | Nothing was sent for as long as `keepalive` in the description says |
| `setting`, `resize` | The user changed a setting, or the number of LEDs in a zone |
| `poll` | About once a second. Return what you read |
| `fan` | A fan or pump gets a new speed |
| `press`, `draw`, `touch` | A button on the device's page, a [drawing area](#drawing-areas), a click on one |
| `picture`, `screen` | A picture for a [screen](#screens), and its brightness |
| `update` | Install [new firmware](firmware.md#with-the-module) |

`hid` has the reports, and `data` what goes over raw USB or a serial port. `say` adds the sentence that users read when
something fails. `wait`, `now` and `log` are there too.

The library is a folder in your project, so nothing changes until you want it to. `candela-maker library` replaces it
with a newer one.

## Test it

On your PC the same code runs against a pretended device, with plain `cargo test`:

```rust
testing::answer(&[0x00, 0x80], &[0x80, 1, 3, 0]);
let mut hub = Hub::default();
hub.open(&Opened::product("hub")).unwrap();
hub.frame(&[Rgb::new(255, 0, 0); 20]).unwrap();
assert_eq!(testing::sent().last().unwrap()[..5], [0x00, 0xA0, 255, 0, 0]);
```

## What you write

Without the library, you write the functions that Candela calls. All numbers are `i32`. Return 0 if it worked and anything else if it didn't.

| Function | When Candela calls it |
|---|---|
| `candela_buffer(len)` | Before it hands something over. Return the address of `len` free bytes, and Candela writes there |
| `candela_open(len)` | The device is open. The buffer has the lines `product=…`, `vid=…`, `pid=…` and `serial=…`. Call `describe` in here |
| `candela_start()` | Candela takes over the lighting |
| `candela_frame(len)` | There's a new picture. The buffer has red, green and blue for each LED, zone after zone |
| `candela_stop()` | The device goes back to its own lighting |
| `candela_keepalive()` | Nothing was sent for `keepalive_ms` |
| `candela_option(len)` | The user changed a setting. The buffer has `key=value` |
| `candela_resize(zone, leds)` | The user changed the number of LEDs in a zone |
| `candela_poll()` | About once a second. Call `report` in here |
| `candela_fan(fan, percent)` | A fan gets a new speed. `fan` is its place in `maker.json`, starting at 0. If `percent` is -1, the fan goes back to the device |
| `candela_press(len)` | A button on the device's page was pressed. The buffer has its key |
| `candela_draw(len)` | The buffer has the id of a drawing area. Call `draw` in here |
| `candela_touch(len)` | The buffer has the lines `area=…`, `what=` (`down`, `move` or `up`), `x=…` and `y=…` |
| `candela_picture(len, screen)` | The buffer has a picture for a screen, by its place in `maker.json`, starting at 0 |
| `candela_screen(screen, brightness)` | Candela shows pictures on the screen now, at 0 to 100. With -1 it goes back to its own |
| `candela_update(len)` | Install new firmware. The buffer has the lines `product=…`, `vid=…`, `pid=…`, `mode=` (`usual` or `update`), `to=…` and `size=…` |

Only the first two are required, and you also have to export `memory`. A product with screens needs `candela_picture`,
and one with buttons or drawing areas on its page needs the functions for them.

## What you can call

Import these from `candela_1`.

| Function | What it does |
|---|---|
| `send(how, pointer, len)` | Sends an output report (`how` 0), a feature report (1), an output report on the control pipe (2), or data (3). The first byte of a report is its id |
| `receive(how, pointer, len, ms)` | Waits for an input report (0) or data (3), or reads the feature report (1) or input report (2) whose id is the first byte. Returns the number of bytes |
| `wait(ms)` | Waits, up to 2 seconds at a time |
| `describe(pointer, len)` | Says what the device has, see below |
| `report(pointer, len)` | Says what you read from it, see below |
| `draw(pointer, len)` | Says what a drawing area shows, see below |
| `firmware(offset, pointer, len)` | Only in `candela_update`: reads the new firmware. Returns the number of bytes, 0 at its end |
| `progress(percent)` | Only in `candela_update`: how much of it is on the device |
| `fail(pointer, len)` | A sentence for the user about what went wrong. Return something other than 0 after it |
| `log(pointer, len)` | Writes a line to Candela's log |
| `now()` | Milliseconds since the module started, as `i64` |

What you send always starts with the report id, which is 0 if your device has none. What you receive only starts with it
if your device uses report ids. That's how the operating systems do it, so a device without them gets 65 bytes and
answers with 64. Data has no report id.

Data arrives in pieces. One `receive` may give you part of an answer, or two answers at once, so count the bytes or look
for the end. Your firmware should drop a message that stops in the middle after a few hundred milliseconds, so that a PC
that crashed can't leave it waiting.

`send` and `receive` return a negative number if something went wrong:

| Number | Why |
|---|---|
| -1 | No answer in time |
| -2 | Refused. The message isn't on your list, sets a fan too slow, or the device would store it and you've sent too many of those |
| -3 | The device or the system refused it |
| -4 | The device is gone |
| -5 | The call itself was wrong |

## Describe the device

`describe` takes JSON. If something changes, you can call it again.

```json
{
  "firmware": "1.3.0",
  "fps": 60,
  "zones": [
    { "name": "Strip 1", "leds": 60, "between": [1, 120] },
    { "name": "Ring", "leds": 16, "layout": { "type": "ring" } }
  ],
  "options": [
    { "key": "brightness", "label": "Highest brightness", "type": "number",
      "min": 10, "max": 100, "step": 5, "unit": "%", "value": 100, "default": 100,
      "help": "Limits the strips' power.", "group": "output" }
  ],
  "notes": []
}
```

| Field | What it is |
|---|---|
| `firmware`, `hardware` | The device's version, and its revision if you name revisions in your [list of firmware](firmware.md) |
| `fps` | How many pictures a second the device can take, 30 if you leave it out, 120 at most |
| `still_every_ms` | Use this instead of `fps` if the device only takes lighting that doesn't move. It gets one change in this time |
| `keepalive_ms` | Set this if the device goes back to its own lighting when it doesn't hear anything for that long |
| `zones[].leds`, `between` | The number of LEDs. If the user sets it, `between` has the lowest and the highest number |
| `zones[].layout` | `single`, `linear` (the default), `ring`, `matrix` (`width`, `height` and `map` with an LED or `null` for each cell) or `points` (`points` with `[x, y]` from 0 to 1 for each LED) |
| `zones[].place` | Where the zone is on the device: left, top, width, height, from 0 to 1 |
| `zones[].led_names` | A name for each LED, for example the keys |
| `options` | Settings for the user. `type` is `number`, `bool`, `choice` (with the choices in `options`) or `color` |
| `options[].group` | Where the setting is shown: `mouse`, `lighting`, `output`, `layout` or `audio`. Without a group it's in the device's settings |
| `options[].on_device` | The device remembers the setting, so Candela doesn't set it at every start. `value` can be `null` until you've read it |
| `notes` | Up to 10 sentences the user should know |

You can have up to 8192 LEDs, 64 zones and 100 options.

## Report readings

`report` takes JSON too. Leave out what your device doesn't tell you.

```json
{
  "fans": [{ "id": "fan", "rpm": 1200, "percent": 50 }],
  "sensors": [{ "id": "water", "name": "Water", "kind": "temperature", "value": 31.5 }],
  "battery": { "percent": 80, "charging": false },
  "warning": null
}
```

`kind` is `temperature` (°C), `fan` (rpm), `voltage`, `current`, `power`, `clock` (MHz), `load` (%), `data` (GB),
`throughput`, `energy` or `other`. A `warning` stays on the device's page until you send a report without it.

## Drawing areas

Drawing areas are for what no control can show: a curve to drag, a map of your ports, the current of each strip.
`maker.json` says where the area is on [the device's page](package.md#the-devices-own-page) and how large it is. Candela
only asks for it while somebody looks at it.

```rust
fn draw(&mut self, _: &str, canvas: &mut Canvas) -> Result {
    canvas
        .rect([0.0, 0.0, 320.0, 86.0], 6.0, Paint::Panel)
        .line(&self.curve, Paint::Accent, 2.0)
        .text("2.1 A", [312.0, 20.0], 13.0, Align::Right, Paint::Text);
    Ok(())
}
```

Without the library, `draw` takes a JSON list of shapes, in the area's own units:

```json
[
  { "is": "rect", "at": [0, 0, 320, 86], "fill": "panel", "round": 6 },
  { "is": "circle", "at": [40, 40, 12], "line": "accent", "width": 2 },
  { "is": "arc", "at": [80, 40, 20], "from": 0, "to": 270, "line": "good", "width": 4 },
  { "is": "path", "points": [[0, 80], [100, 20], [320, 40]], "line": "#ff8800", "width": 2 },
  { "is": "text", "text": "2.1 A", "at": [312, 20], "size": 13, "fill": "text", "align": "right" },
  { "is": "picture", "file": "pictures/hub.webp", "at": [200, 10, 60, 60] }
]
```

The colours `text`, `dim`, `line`, `panel`, `accent`, `good`, `warn` and `bad` fit both the light and the dark look. Your
own colour, `#rrggbb`, is right for the colour of an LED. An `arc` goes from one angle to another in degrees, 0 at the
top and clockwise. A `path` with `fill` is closed. An area can have up to 2000 shapes with 20,000 points.

`touch` gets clicks and drags in the same units. Settings that it changes are saved when the drag ends, so call
`describe` with the new value. People who can't see the area read its `label`, so put the numbers that matter on the
page as readings too.

## Screens

`picture` gets each picture ready in the format from [`maker.json`](package.md#screens): turned, small enough, and with
the colours in the right order. Put your header in front of it and send it.

```rust
fn picture(&mut self, _screen: usize, picture: &[u8]) -> Result {
    let mut message = b"PIC".to_vec();
    message.extend((picture.len() as u32).to_le_bytes());
    message.extend(picture);
    data::send(&message).say("The screen didn't take a picture")
}

fn screen(&mut self, _screen: usize, brightness: Option<u8>) -> Result {
    // None: the device shows its own picture again.
    hid::output(&[0x00, 0xC0, brightness.unwrap_or(0xFF)])
}
```

`candela-maker try --device` shows a picture with four coloured corners for three seconds: red and green at the top,
blue and white below them. You see at once whether it's the right way up and whether red and blue are swapped.

Lighting, fans and screens of one device never run at the same time, so a colour waits while a picture goes out. If your
device has room for it, send large pictures over raw USB rather than HID.

## Limits

| | |
|---|---|
| Memory | 8 MB |
| One call | 1 second for `candela_frame` and `candela_draw`, 3 seconds for `candela_picture`, 10 seconds for `candela_open`, 4 seconds for the others |
| Work in one call | 50 million steps for `candela_frame` and `candela_draw`, 400 million for `candela_picture`, 1000 million for `candela_open`, 200 million for the others |
| `candela_update` | As long as `minutes` in `maker.json` says |
| Lines in the log | 50 |
| A page | 24 sections of 1 to 48 items each |
| Sensors | 64; the ones after that are left out |

If a module goes over one of the first three limits, Candela stops it and starts it again with empty memory. Log lines
after the first 50 are dropped. `try` shows you how long a frame takes. The module runs in an interpreter, so keep
heavy calculations out of it.

There are no files, no network, no date and no random numbers. If your compiler adds `wasi` imports, Candela refuses the
package. Build for `wasm32-unknown-unknown` to avoid that.
