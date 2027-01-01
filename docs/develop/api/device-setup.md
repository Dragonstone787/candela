# Setup and stored settings of a device

What is plugged into a controller, and the settings a device keeps in its own memory.

## Setup

Some devices need more than options to describe how they are set up. `GET
/api/devices/{id}/setup` returns the structured setup, or 404 when the device has
none:

```json
{ "kind": "monitor_backlight",
  "value": { "channels": [ { "mode": "single", "monitor": { "diagonal_in": 27.0, "aspect": [16, 9] },
                             "direction": "clockwise",
                             "strips": [ { "length_mm": 250, "edge": "left", "monitor": 0 }, "…" ] },
                           { "mode": "none", "monitor": { "diagonal_in": 27.0, "aspect": [16, 9] },
                             "direction": "clockwise", "strips": [] } ],
             "fit": "physical" },
  "limits": { "channels": ["Lighting Channel 1", "Lighting Channel 2"], "channel_leds": 138,
              "total_leds": 192, "max_strips": 8, "strip_lengths_mm": [250, 350, 450, 1400],
              "leds_per_m": 60, "modes": ["none", "single", "dual", "ultrawide", "strips"],
              "directions": ["clockwise", "counterclockwise"], "fits": ["physical", "stretched"],
              "edges": ["top", "right", "bottom", "left"], "diagonal_in": [10, 100],
              "aspects": [[16, 9], [16, 10], [21, 9], [43, 18], [32, 9]] },
  "warnings": [] }
```

`PUT /api/devices/{id}/setup` with `{"value": {...}}` (or the value itself) checks the setup, applies it on the device's
thread, saves it and rebuilds the layout, so the layout generation changes. The saved setup (`setup` in the device's
settings) is applied again every time the device is opened, after its options. For a disabled device the value is only
checked and saved. Returns the updated device, 400 with a message when the value is invalid (nothing changes), or 404
when the device has no setup.

### `monitor_backlight` (Corsair LS100)

There is one entry per lighting channel, in the order iCUE names them ("Lighting Channel 1", "Lighting Channel 2").
Missing channels are `none`. The zones follow: zone `i` is channel `i`, with as many LEDs as its strips have, laid out
around the monitor.

- `mode`: how the channel's strips are arranged. Only `mode` is required.
  - `none`: nothing attached.
  - `single`: strips L 250, T 450, R 250, B 450 mm, 84 LEDs.
  - `ultrawide`: L 250, T 450 + 450, R 250, B 450 + 450, 138 LEDs, as iCUE's Ultrawide Monitor Mode.
  - `dual`: two monitors side by side, 138 LEDs. The left monitor has L 250, T 450, B 450 and the right one T 450, R
    250, B 450, with no strips on the inner edges.
  - `strips`: your own chain.
- `monitor`: the picture's diagonal in inches and its aspect ratio (`[43, 18]` for a 3440 × 1440 34″). The default is
  27″ 16:9. Both monitors of `dual` are this size.
- `direction`, seen from the front: `clockwise` (the default) starts at the bottom-left corner going up the left side,
  `counterclockwise` at the bottom-right going up the right side. These are iCUE's two choices.
- `strips`: the chain in order. In `strips` mode it is used as given, with at most 8 strips. In the other modes it is
  derived from the preset, and anything sent is replaced. Each strip has:
  - `length_mm`: 250, 350, 450 or 1400 mm, which is 15, 21, 27 or 84 LEDs (60 per metre).
  - `edge`: `top`, `right`, `bottom`, `left`, or `null` for a strip that isn't on a monitor.
  - `monitor`: 0, or 1 for the right monitor of two.
- `fit`: how the screen-ambience edge map spreads the LEDs. With `physical` each LED samples the screen where it really
  is. With `stretched` each edge's LEDs are spread over the whole edge.
- Limits: 138 LEDs per channel and 192 in all (Corsair). The strips of an edge are centred on it end to end, each LED at
  the middle of its 16.67 mm pitch. Strips longer than the monitor (with its bezels, taken as 8 mm) are allowed with a
  `warnings` entry, such as the ultrawide preset's 900 mm on a 34″ 21:9 edge.
- LED names say where each LED is: `"Strip 2 (top) · LED 1"`.

### `led_channels` (controllers whose LED port just sends colours)

These controllers only send colours down a wire and can't detect what is attached: a motherboard's ARGB headers (ASUS
Aura, MSI Mystic Light, Gigabyte RGB Fusion 2, ASRock Polychrome), Corsair Lighting Node Pro, Commander Pro and Lighting
Node Core, NZXT hubs' unknown accessories, Razer's ARGB controller, the Lian Li Galahad II's "Custom" fans, resizable
OpenRGB zones, and the demo's board and cooler. The value has the fans and strips on each channel, in the order the data
line runs through them.

The parts are shared: any component that fits `argb` (or `corsair_rgb`) goes on any of these channels, whoever made it.
Each controller keeps its own protocol. A channel set up here is sized through the controller's own zone resizing, so
the bytes sent are those of its LED count. A channel whose size the controller fixes is never resized, and its parts
only name its LEDs.

```json
{ "kind": "led_channels",
  "value": { "channels": [
      { "devices": [ { "component": "generic.argb.fan120_8", "count": 3, "leds": 8,
                       "fan": "nct6798:sio/fan2" },
                     { "leds": 20 } ] },
      { "devices": [] } ] },
  "limits": { "channels": ["ARGB header 1", "ARGB header 2"], "channel_leds": 120,
              "limits": [ { "name": "ARGB header 1", "min_leds": 0, "max_leds": 120, "fixed": false },
                          { "name": "ARGB header 2", "min_leds": 0, "max_leds": 120, "fixed": false } ],
              "total_leds": 240,
              "max_entries": 16, "max_count": 12,
              "layouts": [ { "id": "generic.argb.fan120_8", "name": "ARGB fan 120 mm, 8 LEDs",
                             "vendor": "Generic", "kind": "fan", "leds": 8, "size_mm": [120, 120],
                             "generic": true }, "…" ] },
  "warnings": [] }
```

- `kind`: `led_channels` is what the service sends and saves. `corsair_channels`, the kind before parts were shared,
  means the same and is still read, from a saved setup or a `PUT` by an older page.
- `channels`: one entry per channel (missing ones are empty), with at most 16 `devices` entries each. An entry is one
  of:
  - `count` (1 to 12) devices of one `component` that fits `argb` or `corsair_rgb`. `limits.layouts` lists these, best
    first: the user's own, then Candela's. `generic: true` marks Candela's generic parts.
  - `leds`: a plain strip of that many LEDs nobody described.
- `limits.limits`: each channel's own limits.
  - `max_leds` is the most the channel takes, and `min_leds` the fewest when it has any.
  - `fixed: true` is a size the controller keeps (Razer's ARGB channels). The parts may not add up to more, and the LEDs
    they leave are a plain run `"… · Rest of the channel (N LEDs)"`.
  - `rated_ma`, left out where the maker names none: the current the maker rates the port for (MSI's ARGB headers:
    3000).
- `keep_within: true` (optional, on a channel, off by default): every frame that would ask the port for more than its
  `rated_ma` is dimmed to it on its way to the device, counted at 50 mA an LED at full white. A frame that asks for less
  is sent as it is. Without a rating it is dropped.
- `limits.total_leds` (or `null`): the most all channels take together (an ASUS controller's total).
- `limits.channel_leds`: the largest `max_leds`, for older pages.
- Over any limit the `PUT` is refused (400) with a message that says by how much: `"ARGB header 1
  has 128 LEDs: 8 over the 120"`, `"the channels have 216 LEDs together: 16 over
  the 200"`.
- `fan` (optional, on a component entry): the fan header that spins it, `"<device id>/<fan channel id>"` as
  `GET /api/fans` lists them. It is checked (400 `no fan …` when there is no such fan channel) and shown, but nothing is
  sent for it.
- `turn` and `mirror` (optional, on a component entry and on a plain run): how the part is mounted. `turn` is 90, 180 or
  270, how far it is turned clockwise; any other turn is refused (400). `mirror: true` mirrors it left to right, before
  the turn.
  - Both only move the part's LEDs in the drawing and on the canvas. The order the colours are sent in, the zones' names
    and the rows stay, and turning the row on the canvas comes on top.
  - A plain run that is turned or mirrored gets a zone of its own, like a part.
- The part `generic.universal` is described in the entry itself (see "Parts for a plain LED port"):
  `{"component": "generic.universal", "count": 2, "leds": 9, "universal": {...}}`. It isn't in `limits.layouts`.
- A pump head of a Corsair cooler (`corsair.rgb.*_pump`) isn't offered on these ports any more, as it only plugs into a
  Commander CORE. A setup saved with one still loads, and `limits.layouts` then has it.
- An entry with a `component` that can't be read (a count of 400) is refused (400), not
  taken for a plain run.
- `leds` next to a component is filled in by the service with the component's LED count. Only a part that lists
  `other_counts` (Lian Li's AL and SL-INF: 20 or 12) takes one of those instead. If a component goes missing later
  because its file was deleted, it is lit as a plain strip of that many LEDs, with a `warnings` entry, so the devices
  after it keep their colours.

Before a setup is applied, `value` mirrors the channels' zone sizes (`[{ "leds": 40 }]` or `[]`). A zone sized by hand
(`POST …/zones/{zone}`, the saved `zone_sizes`) still works and shows here as a plain strip.

A setup with nothing but plain strips keeps the controller's own zones and drawing. Once a part is on a channel, every
device gets its own zone `"<channel> · <position> · <part>"` and its drawing below the controller's. The channel's zone
can then no longer be resized by hand, and saving the setup drops the saved `zone_sizes`. The LEDs of every frame are
the same as for the channel sized to its LED count.

### Parts for a plain LED port

`GET /api/parts` returns every wired fan, strip and block that can go on a plain LED port, of every brand and the user's
own, for a picker. The list is the same for every device and port, so ask once and keep it. It has an `ETag`, and
`If-None-Match` with it answers 304 while nothing changed (a component of the user's changes it).

```json
{ "parts": [
    { "id": "lianli.al_120", "family": "lianli.al", "brand": "Lian Li",
      "name": "UNI FAN AL", "title": "UNI FAN AL 120", "kind": "fan", "size_mm": 120,
      "box_mm": [120, 120], "leds": 20, "leds_confirmed": false,
      "at": [37.4, 51.8, "…"],
      "other_counts": [ { "leds": 12, "at": ["…"], "copies": [[0, 37.4, 51.8], "…"] } ],
      "plug": "lianli", "order": "one_source", "order_known": true,
      "words": "", "note": "With an adapter that has one plug …",
      "generic": false, "own": false } ],
  "unsupported": [ { "brand": "Corsair", "name": "iCUE LINK QX RGB", "kind": "fan",
                     "reason": "Only works on an iCUE LINK hub", "words": "qx120 qx140" } ],
  "universal": { "component": "generic.universal", "kinds": ["fan", "strip"],
                 "sizes_mm": [80, 92, 120, 140, 200], "length_mm": [20, 5000],
                 "shapes": ["centre", "frame", "both", "sides"],
                 "centre_radius": 0.17, "frame_radius": 0.45, "max_name": 60 },
  "max_entries": 16, "max_count": 12 }
```

- `id` is the entry's `component`. Parts with the same `family` are one product in several sizes: `name` is the family's
  name, `title` this size's, and `size_mm` a fan's side or a strip's length. `kind` is `fan`, `strip` or `block`.
  `words` are more words to find the part by.
- `at`: the LEDs in wire order, `[x, y, x, y, …]` in millimetres in the `box_mm`, the first LED first. `copies` (when
  there are any) is `[led, x, y]`, a second place where LED `led` (from 0) shows.
- `plug`: `argb` (the standard 3-pin plug), `corsair`, `nzxt` or `lianli`; what it
  needs on a port is the port's `adapters`.
- `order`: how well the place of the first LED and the direction are known: `confirmed`, `one_source` (angles may be
  some degrees off), `unknown` or `own` (the user's file). An `unknown` part is drawn from 12 o'clock clockwise, so let
  the user turn and mirror it. Only for such a part is `order_known` `false`.
- `leds_confirmed: false`: the LED count rests on one source, or depends on the adapter.
- `other_counts`: other LED counts this part may have; an entry chooses one with its
  `leds`.
- `own: true`: a component of the user's; `generic: true`: Candela's rings of 8, 12, 16
  and 24 LEDs.
- `unsupported`: what a plain port can't light, with the reason in a few words, so a
  search can say so.

#### The universal part

It is an entry with `component` `generic.universal`, `leds` (1 to the port's `max_leds`) and:

```js
"universal": { "kind": "fan", "size_mm": 120, "shape": "both", "start_deg": 30,
               "clockwise": false, "name": "Rear fan" }
"universal": { "kind": "strip", "length_mm": 300, "name": "Desk" }
```

- A fan:
  - `size_mm`: one of `sizes_mm` (default 120).
  - `shape`: `frame` is the default, a ring on the frame with the radius `frame_radius` of the size. `centre` is a ring
    round the hub (`centre_radius`). `both` puts a third of the LEDs, rounded, on the hub first, then the rest on the
    frame. `sides` goes down the right edge and up the left one.
  - `start_deg`: where the first LED sits, in whole degrees from 0 to 359 clockwise from 12 o'clock.
  - `clockwise`: `true` by default.
- A strip: `length_mm`, drawn in rows of at most a metre. Left out, it is 60 LEDs a metre.
- `name` (optional, at most 60 characters): what its zones are called.
- A version of Candela from before this part lights it as a plain strip of as many LEDs.

`GET /api/devices/{id}/ports` returns the ports of a device with an `led_channels` setup (404
for any other):

```json
{ "ports": [ { "port": 0, "name": "ARGB header 1", "min_leds": 0, "max_leds": 120,
               "fixed": false, "used": 48, "free": 72,
               "unfit": { "corsair.rgb.ql120": "34 LEDs: this port takes 30" },
               "count": { "can": true, "max": 120, "reason": null } } ],
  "total_leds": 500, "used_leds": 48,
  "plug": "argb",
  "adapters": { "argb": null, "corsair": "Needs a Corsair RGB-to-ARGB adapter",
                "nzxt": "Needs NZXT's 5 V ARGB adapter", "lianli": "Needs Lian Li's ARGB adapter" },
  "counting": { "port": 0, "leds": 7, "ends_in_s": 112 } }
```

- `port` is the channel's place in the setup's `channels`.
- `unfit`: the parts with more LEDs than the port takes even when it is empty, by id with the reason. Whether another
  part still fits beside what is there is its `leds` against `free`, and against `total_leds` minus `used_leds` where
  the total isn't `null`. A `fixed` port without parts is one run of all its LEDs, so `free` is 0 until that run is
  replaced.
- `adapters`: by the `plug` of a part, what it needs on this device's ports; `null`:
  nothing.
- `count`: whether the port's LEDs can be counted (below), up to `max`, else the
  `reason`.
- `rated_ma` (or `null`) and `keep_within`: the port's rating and whether it is kept within it, as in the setup. The
  page shows the estimate at white under the port (50 mA an LED), against the rating where there is one.

`POST /api/devices/{id}/ports/{port}/count` with `{"leds": 7}` helps the user find out how many LEDs are plugged in. The
first 7 LEDs of the port light up white (dimmed to about 2 A in all) and nothing else on the device. Another call with
another number changes it, and `{"leds": 0}` or `DELETE /api/devices/{id}/ports/{port}/count` stops it. It answers
`{"port", "leds", "max", "ends_in_s"}`. Paired computers may call it, like the highlight.

- The count ends by itself two minutes after the last call. It also ends when the device's setup, an option or a zone's
  size changes, when the device is paused or stopped, and when the PC goes to sleep. A page that closes should stop it
  (`fetch` with `keepalive`).
- It also works on a port whose LED count isn't set yet: while counting, the port gets as many LEDs as it can take
  (`count.max`), then its own count again. Nothing is saved, in the settings or on the device, and the device's zones,
  drawing and setup stay as they are for every other request.
- 404 for a port that isn't there, 400 when the port can't be counted. That is the case with OpenRGB, which saves its
  file with every new size, and a Lian Li AIO, which may keep the count. An ASUS board whose option to switch its
  headers to Gen 1 is on can't either, because the count might switch it.

### `memory_slots` (memory: Corsair DDR5, the demo's sticks)

Which slot each stick is in, how many slots the board has, and how the drawing is turned:

```json
{ "kind": "memory_slots",
  "value": { "slots": 4, "rotation": 0, "sticks": { "s19": 2, "s1b": 4 } },
  "limits": { "max_slots": 16, "rotations": [0, 90, 180, 270],
              "sticks": [ { "id": "s19", "name": "Stick 1 (0x19)", "leds": 11, "left": false },
                          { "id": "s1b", "name": "Stick 2 (0x1B)", "leds": 11, "left": false } ] },
  "warnings": [] }
```

- `slots`: 1 to 16, at least the number of sticks. Default 4 (8, 12 or 16 for more
  sticks).
- `sticks`: each stick's slot, from 1.
  - By default two sticks of four slots are in slots 2 and 4 (A2 and B2, where board manuals put them), one stick is in
    slot 2, and more start from slot 1.
  - Sticks left out take their default slot if it is free, else the first free one.
  - Two sticks in one slot are refused (400). Unknown ids are ignored.
- `rotation`: 0 (upright, the first slot on the left), 90, 180 or 270 degrees
  clockwise, the whole drawing turned like iCUE's DRAM view.
- Zones, and so the LEDs of every frame, follow the slots: the stick in the first
  occupied slot is zone 1.
- `limits.sticks[].left`: the stick is left to another program (`lit_by`). It keeps its slot and zone, with `leds` 0.

## Edge map

`GET /api/devices/{id}/edge_map` returns the screen-ambience edge map that a `monitor_backlight` setup implies, one
entry per strip on a monitor edge. It is ready for a `screen_ambience` layer's `map` (see
[Screens](screen-ambience.md)). Devices without such a setup answer 404.

```json
{ "map": [ { "device": "corsair_lighting_node:1b1c:0c1e:X", "zone": 0, "first": 0, "count": 15,
             "edge": "left", "start": 0.847, "end": 0.153 },
           { "device": "…", "zone": 0, "first": 15, "count": 27, "edge": "top", "start": 0.138, "end": 0.863 } ],
  "monitors": [ { "channel": 0, "monitor": 0, "name": "Lighting Channel 1", "map": [ "…" ] } ],
  "unmapped": "off" }
```

`map` has every entry. `monitors` has them per monitor, for one layer per monitor. For `dual` that is two, named
"Lighting Channel 1 · left monitor" and "· right monitor". `start` and `end` are the first and last LED's place along
the edge, clamped to 0..1. `unmapped` is the suggested setting for the layer: LEDs no entry covers stay transparent.

A `PUT …/setup` that moves the strips (another direction, a strip added, a new
monitor) changes the `screen_ambience` layers of every profile with it: where a
layer's entries for the device are still the old `map`, or the old map of one of
`monitors`, they are replaced by the new ones. Entries changed by hand stay.

## Settings the device keeps itself

Some options are settings the device stores in its own memory, such as a mouse's DPI stages and polling rate. They carry
`"on_device": true`, and a mouse's are in `group: "mouse"`, shown on the device's Mouse tab. Their `value` is what was
last read from the device, `null` until read.

The service never saves these options in the configuration and never applies them when the device opens.
`PATCH /api/devices/{id}` with `options` sends a change to the device at once, and the device keeps it. For that the
device must be running: a disabled one answers 400. `null` sets the option's default on the device.

`POST /api/devices/{id}/refresh` has a running device read those settings again and returns the device. For a mouse it
also reads the battery level, shown in `capabilities.notes` as `"Battery 76 %, charging"`. 400 when the device isn't
running or doesn't answer (a wireless mouse may be asleep).

`POST /api/devices/{id}/detect` has a running device read what is plugged into it ("Detect connected devices") and
returns the report. It works for devices whose `detection.reads` is true. It only reads, and nothing is saved, on the
device or in the settings: the user sets the device up with what was found, through its setup or options. 400 when the
device can't tell, isn't running or doesn't answer.

```json
{ "channels": [ { "name": "Channel 1", "devices": [ { "name": "F120 RGB", "leds": 18, "count": 2 } ],
                  "leds": 36 },
                { "name": "Channel 2", "devices": [], "unknown": true } ],
  "fans": [ { "name": "Fan 1", "found": "four_pin" }, { "name": "Port 2", "found": "fan", "count": 3 } ],
  "probes": [ { "name": "Probe 1", "connected": true } ],
  "notes": [ "…" ] }
```

- `channels[].devices` lists what is on a channel from the controller outwards. `leds` is the count per device, `null`
  when not known, and `count` is how many of them are in a row.
- `channels[].leds` is the channel's count as the controller counted or keeps it, left out when not known.
- `unknown` marks a channel the controller can't tell anything about.
- A fan's `found` is `nothing`, `fan`, `three_pin`, `four_pin`, `pump` or `detecting` (still looking after power-up: ask
  again). `count` is the fans on a port, where counted.

Every device has `detection: {reads, guided}`. `guided` means its LED channels are set up step by step in the web
interface instead, which lights LEDs and asks what lights. Nothing is sent but ordinary colours, dimmed as the count
light is, so no step asks more than about 2 A of a port. Where a port can be counted (`count.can` in `GET …/ports`), the
web interface lights its first LEDs through `POST …/ports/{port}/count` and saves nothing until the user saves what was
found. Elsewhere it lights them with `POST …/highlight` and makes the channel as long as it can be while that runs, so
every LED it may have can be lit. It does so through the requests a manual setup uses: `PUT …/setup` with one strip of
`channel_leds`, or `POST …/zones/{zone}` with the zone's largest count. It saves what was found the same way, or sets
the channel back when the user cancels.

## Headset settings

A headset's own settings are options in `group: "audio"`, shown on its Headset tab. Those the headset keeps itself carry
`"on_device": true`, as above; their `value` is `null` while it is off or out of range. The others it forgets when it is
switched off. They are saved like any option and sent again whenever the headset connects.

- **The headset is off or out of range.** A change to a setting it forgets is saved all the same, and the driver sends
  it when the headset is back. `PATCH /api/devices/{id}` then answers 200 with the device and
  `"pending": {"sidetone": "the headset is off or out of range: ..."}`: the options saved but not sent yet, with the
  driver's words. A setting the headset keeps itself is handled the same way if its driver holds on to the change
  (HyperX, Logitech, Corsair). Otherwise it can't be changed meanwhile (400).
- **Its maker's program runs** (`managed_by`, for example SteelSeries GG or Logitech G HUB, as Settings → This PC lists
  them). That program sends its own settings by itself, so Candela leaves them to it. A change answers 400
  (`"Logitech G HUB keeps G PRO X 2's settings while it runs: quit it to change them in Candela"`). When the headset
  opens, its saved settings aren't sent, and a note says so. Battery and status readings carry on.

## Screen of a device

`PUT /api/devices/{id}/screen` (from this PC only) picks the screen of a device whose `screen_pairing` isn't null.

- `{"screen": "<screen id>"}`: a screen among its `choices`. Picking a screen takes it from any device it was picked
  for.
- `{"screen": "none"}`: no screen at all.
- `{"screen": "auto"}`: Candela's rule again, which is the only one of each, else the same USB hub, else none.

The pick is kept in the settings (`screen_picks`) by the device's and the screen's serial numbers, so it follows them to
another USB port. Returns the device with its new `screen_pairing`. 400 for a device without such a screen, a screen it
can't have, or a device or screen without a serial number, 404 for an unknown device.
