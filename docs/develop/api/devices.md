# Devices

`GET /api/devices` returns an array of devices:

```json
{
  "id": "virtual:hub",
  "name": "UNI HUB SL-INF",
  "info": { "id": "...", "name": "...", "vendor": "Lian Li", "kind": "fan", "driver": "virtual",
            "location": "...", "serial": null, "firmware": null,
            "product": "lianli.uni_hub_sl_inf" },
  "zones": [ { "name": "Port 1 · Fan 1", "led_count": 20, "resizable": null,
               "layout": { "type": "points", "points": [[0.5, 0.34]] },
               "led_names": ["Hub ring 1", "..."], "rect": [0.0, 0.0, 0.333, 0.294],
               "product": "lianli.sl_inf_120" } ],
  "capabilities": { "output": { "type": "live", "max_fps": 60.0 }, "keepalive_ms": null, "notes": [] },
  "source": "virtual",
  "facts": { "link": null, "coolant": false, "memory": "never", "firmware": "never" },
  "enabled": true,
  "linked": true,
  "placement": { "x": 3, "y": 3, "w": 22.89, "h": 25.5, "rotation": 0, "mirror": false },
  "parts": [],
  "link": null,
  "calibration": { "brightness": 1.0, "balance": [1.0, 1.0, 1.0] },
  "output": { "gamma": "srgb", "dither": false },
  "still": null,
  "reactions": true,
  "status": { "state": "running", "error": null, "frames": 1234, "fps": 59.8,
              "fps_min": 41.0, "fps_avg": 57.9, "fps_max": 60.1, "write_ms": 2.1, "write_ms_max": 9.8,
              "unchanged": 0.0, "health": "connected", "last_error": null, "reconnects": 0,
              "panics": 0, "retry_in_s": null },
  "in_engine": true,
  "options": [ { "key": "fans_1", "label": "Fans on port 1", "help": "...", "type": "number",
                 "min": 0, "max": 4, "step": 1, "unit": "fans", "value": 3, "default": 3,
                 "group": "layout" } ],
  "paused": false,
  "held": false,
  "handed_back": null,
  "hand_to": null,
  "hand_to_apps": [ "L-Connect", "SignalRGB", "OpenRGB" ],
  "left_to_app": [],
  "setup": null,
  "sleep": { "look": { "look": "keep" },
             "choices": { "off_and_dim": true,
                          "effects": [ { "id": "rainbow", "label": "Rainbow", "stored": false } ] },
             "supported": true },
  "fan_channels": [ { "id": "port1", "name": "Port 1", "kind": "fan" } ]
}
```

- `id`: most USB devices have their serial number in it. When two of one driver report the same one, the first
  found keeps that id and each other one gets its USB port added (`…:usb-1-4.2:1.0`; on Windows its HID path), which
  stays the same as long as it stays in that port. Such an id is kept in the settings (`twins`), and one whose id with
  its port is known keeps it, also when the system lists it first or it is found alone, so the two never swap. Both
  then have the note "Same serial number as the other …, told apart by the USB port." Its sensors' ids start with its
  own id, and the emergency service finds each by its port too, the one with the plain id by the place it recorded.
- `facts`: what the driver states about the device, for its About tab; where it states nothing, the page says
  nothing. `link`: `cable`, `receiver`, `bluetooth` or `network`, from the driver, or from the end of the name it gives
  the device ("… (wired)", "… (receiver)"); null when not known, also for a product with "Wireless" in its name.
  `coolant`: it reads the temperature of the coolant. `memory`: `never` when nothing that may write to its memory is
  there (an effect it keeps for the sleep, keys it keeps, a setting it keeps itself), `when_asked` otherwise; null for
  one that takes still colours only, one on the network, OpenRGB's and a maker's package's. `firmware`: `never` for
  Candela's own drivers, none of which updates firmware; null for a maker's package.
- `kind`: `motherboard`, `gpu`, `memory`, `fan`, `cooler`, `led_strip`, `keyboard`,
  `mouse`, `mousepad`, `headset`, `display`, `controller`, `power_supply`, `virtual`,
  `other`.
- `info.product` (only present when set): the catalogue id of the product, for products Candela has a
  [drawing](device-placement.md#drawings) of. These are `lianli.uni_hub_sl_inf`, `lianli.galahad2_lcd`, `corsair.ls100`,
  `corsair.dominator_titanium`, `asus.rog_crosshair_x870e_extreme` and the other ASUS AM5 boards listed under Aura USB,
  `asus.rog_astral_rtx5090`, `asus.tuf_rx7900xtx`, `asus.rog_harpe2_ee20`, `asus.rog_harpe2_ace`, `keychron.q6_he_8k`,
  and `lianli.sl_inf_120` for a lone fan.
- `zones[].product` (only present when set): the catalogue id of the component a zone is. Examples are
  `lianli.sl_inf_120` for one fan of a hub, `lianli.galahad2_lcd.pump`, `lianli.galahad2_fan_120` / `_140`,
  `corsair.dominator_titanium.light_bar`, `keychron.q6_he_8k`, and `generic.argb_chain` for the chain of LEDs on an ARGB
  output.
- `zones[].layout.type`: `single`, `linear`, `ring`, `matrix` (`width`, `height`,
  `map`: row-major LED index or null), `points` (`points`: `[x, y]` in 0..1).
- `zones[].resizable`: `[min, max]` when the user must enter the LED count
  (ARGB headers, strip channels), otherwise `null`.
- `zones[].rect` (only present when set): `[x, y, w, h]` in 0..1, where the zone sits in the device's rectangle, which
  is also its place in device space. Devices have it when their zones aren't stacked, such as an AIO's fans in a row
  above its pump head. Zones without a `rect` share the rectangle as horizontal bands. Parts ignore it.
- `capabilities.output.type`: how the device takes its lighting. The engine only drives `live`, `zone_colors` and
  `still` devices (`in_engine`).
  - `live`: per LED, up to `max_fps`.
  - `zone_colors`: one colour per zone, up to `max_fps`.
  - `still`: only lighting that stands still. A frame goes out about a second after it last changed, and at most one
    every `min_interval_ms`. After 60 in quick succession the device gets only one every ten minutes, or one an hour if
    it's known to store every change. What it shows while effects move on it is under `still` below. A moving layer
    covered by an opaque one above doesn't count: black over a rainbow stands still. Identifying such a device answers
    409.
  - `loop_upload`: uploaded animations, at most one every `min_interval_ms`.
  - `effects_only`: only the device's own effects.
- `source`: `hid` (native USB drivers), `smbus` (native graphics-card and RAM drivers over SMBus/I²C), `super_io` (the
  motherboard's fan headers, through its Super I/O chip), `openrgb`, `virtual` or `network` (a light on the network that
  the user added, see [Lights on the network](network-lights.md)).
- `status.state`: `starting`, `running`, `paused`, `error`, `stopped` or `stopping`. A device is `stopping` while its
  old worker still lets go of it after a [hand-back](device-connection.md#hand-back), and `error` while it is
  reconnecting or has failed.
- `status.health`: whether Candela has the device.
  - `connected`: its worker runs it, or has it paused for a game.
  - `reconnecting`: the device failed or was unplugged. After a failure, Candela starts or opens it again after a pause
    that grows from 1 s to 30 s; `retry_in_s` is the seconds to the next try. An unplugged device is opened as soon as
    it's plugged in again, and `retry_in_s` is `null` until then. If a device keeps failing or going away within a
    minute of being opened afresh, Candela waits 30 s and then 60 s before the next try.
  - `failed`: Candela gave up. Either the driver crashed 3 times in a row, or the device failed again each time it was
    opened afresh, 4 times in a row; `error` says which. Its managed fans are at their exit settings by then: as long as
    they aren't, Candela goes on trying. Automatic searches leave a failed device alone. A rescan, or turning the device
    off and on, tries again.
  - `not_answering`: the device stopped taking commands while still plugged in, and only resetting it helps (more after
    this list).
  - `off`: turned off, or handed back (`handed_back`).
- `status.last_error`: the last error, kept after the device recovered (`error` is the current one). `reconnects` is how
  often the device was started or opened again after a failure, and `panics` how many driver panics were caught.
- `status.warning`: what the driver says the user should know now, while the device runs; left out when there is
  nothing. `status.warning_weight` is `danger` when hardware may come to harm, or `pump_fault` when the device reports
  that its pump fails, and is left out for a hint. Both raise the alert `danger` (see [Alerts](alerts.md)).
- `status.fps`: frames sent in the last second.
  - `fps_min`, `fps_avg` and `fps_max` cover the time since the device started, but only the seconds in which the
    picture kept changing. Seconds where nearly every frame repeated the last one are left out, so a still scene doesn't
    make a device look slow. They are `null` until there is such a second.
  - `write_ms` and `write_ms_max` are how long the last write and the slowest write took.
  - `unchanged` is how many frames a second were not sent because they repeated the picture before.
  - The rate is also a sensor, `candela/<device id>/update_rate`, with the device's name as its hardware and the unit
    `fps`.
- `status.resends`: still frames written again since the start, in case the device missed one. They count as
  `unchanged`, not in `frames` or `fps`. While the lighting stands still, a frame normally goes out again half a second
  after the last change, then every 5 s. Some drivers ask for another pace:
  - graphics cards and memory on the SMBus: a second after the change, then every 30 s;
  - NVIDIA cards' lighting zones (`nvidia_illumination`): once, a second after the change;
  - an LS100's Lighting Node and Dynamic Lighting (HID LampArray) devices: only the first time, as their keepalives send
    every LED again every few seconds;
  - SL-INF Wireless fans, the Galahad II's lighting and the Commander Core: never, as they check or repeat what they
    show themselves;
  - the graphics cards of `asus_aura_gpu`, `gigabyte_gpu`, `evga_gpu`, `galax_gpu`, `palit_gpu`, `asrock_gpu`,
    `pny_gpu`, `msi_gpu`, `colorful_gpu`, `zotac_gpu`, `powercolor_gpu` and `sapphire_gpu`: never, as they are only
    written to when the colour changes.
- `status.playback`: how the lighting reaches the device now. The devices that have it are SL-INF Wireless clusters,
  which play uploaded loops on their own, and the wired UNI HUB SL-INF while it runs effects of its own.
  - `{ "mode": "loop", "frames": 53, "period_s": 3.0, "fps": 17.7, "seamless": true }`: the device plays a loop by
    itself, `frames` frames over `period_s` seconds, `fps` a second. With `seamless: false` the loop is an exact cycle
    of lighting that repeats, such as a wave or breathing. With `true` it's lighting that never repeats (fire, plasma,
    twinkling), with its end faded into its start. That goes smooth first, long second: as many frames a second as the
    lighting needs (20 for fire, rain or twinkling, about 5 for Watercolour), and as long as fits the fans' memory at
    that pace, up to 10 s of quick lighting and 20 s of slow, at least 3 s (whole laps of a wave under it). There are
    fewer frames only when even that doesn't fit.
  - `{ "mode": "live", "fps": 4.7, "max_fps": 5.0, "reason": "the effect reacts to sound" }`: every change is an upload.
    `fps` is how many really went out a second over the last three seconds, 0 while the lighting stands still. `max_fps`
    is the most its turn on the radio allows now. `reason` says why the lighting can't loop: sound, the screen, a value
    it follows, a game reaction or Chroma game, a profile fading in, the device being identified, or a loop that doesn't
    fit the fans' memory. It's `null` when not known yet.
  - `{ "mode": "builtin", "what": "breathing on port 1", "fps": 0.0 }`: the device runs effects of its own that match
    the lighting. They are set once and animated on the device's own clock, so they're smooth but not in step with other
    devices. `what` says for the user which effect runs where. `fps` is the live updates a second that still went out
    lately for the rest of its LEDs. Once every LED is sent live again, `playback` is left out (`null`). The UNI HUB
    SL-INF does this for breathing and rainbows while its `builtin_effects` option is on.

  For these devices `status.fps` and the `update_rate` sensor are the rate the LEDs really change at (`playback.fps`).
  The frames a second the effects hand to the driver are in `status.fed_fps`; the driver loops them or sends what its
  link allows. `fps_min`, `fps_avg` and `fps_max` are left out (`null`), because they would measure the frames handed
  over.
- `linked`: `true` when the device follows the linked (canvas-wide) effects of the running scene, `false` when it has
  effects of its own ("this device only", see [Per-device effects](scene.md#per-device-effects)).
- `placement`: the device rectangle in canvas units (0..100). `rotation` is in degrees, clockwise around the rectangle's
  centre. `mirror` flips the device left-right in its own frame, before the rotation, for example for a fan mounted the
  other way round.
- `parts`: pieces of the device placed on their own (see [Parts](device-placement.md#parts)), `[]` when
  none. Parts of a row show the row's zones as the device has them now.
- `mount`: a graphics card's PCIe slot on the layout, `{"board": "<device id>",
  "slot": "PCIEX16_1"}`, or `null` (see [PCIe slots](device-placement.md#pcie-slots)).
- `board`: for a motherboard Candela doesn't know by name, what it looks like:
  `{"shape": {...}, "words": "ATX, 4 memory slots", "custom": false}`. Such a board gets the generic drawing. `custom`
  is `true` when the user picked the shape instead of the default. `null` for boards with a drawing of their own and for
  every other device (see [Board shape](device-placement.md#board-shape)).
- `output`: how the device's 8-bit values are made from the engine's linear light
  (see [Output curve](#output-curve) below).
- `still`: what a device that only takes lighting that stands still shows: `{"shows": "effect", "effects": ["Breathing",
  "Rainbow wave"], "plays": "Breathing"}`. It's `null` for every other device.
  - `shows`: the choice (`still_shows` of `PATCH`). With `effect` and `colour`, lighting that stands still shows as it
    is. While the lighting moves, `effect` plays whichever of the device's own effects comes closest, in the lighting's
    colours and at its pace. `colour` shows one colour then, and so does `effect` where none of them comes close: the
    main colour of what lights the device, or the accent (`led_accent`, see [Appearance](themes.md#appearance)) if
    there's no main colour. With neither, the device keeps what it shows. `accent` shows the accent whatever the
    lighting does, also where no layer reaches the device, but not with its lights off.
  - `effects`: the names of its own effects, `[]` for a device without any.
  - `plays`: the one it plays now, else `null`.
- `rows`: the rows the device comes in (`["Port 1", "Port 2"]` for a hub with fans
  on two ports), `[]` for other devices; see [Rows](device-placement.md#rows).
- `options`: driver settings such as power limits. The list may be empty.
  - `type`: `number` (`min`, `max`, `step`, `unit`), `bool`, `choice` (`options`: list of strings) or `color` (`value`
    and `default` are `"#rrggbb"`; show a colour field). Colours are saved as lower-case `#rrggbb`.
  - `value`: the current value, or the saved one for a disabled device. `default` is the driver's default.
  - `group` (only present when set): where the option belongs. Without a group it is a driver option
    ([Settings](settings.md#settings)).
    - `"lighting"`: the device's built-in lighting, so its own effects, colours and speed (the Lighting menu's
      "Built-in").
    - `"layout"`: the physical setup, such as which version of a product it is, how a part is mounted or what is fitted
      (the LED layout menu).
    - `"mouse"`: a mouse's own settings (its Mouse menu).
    - `"audio"`: a headset's own settings, such as sidetone, microphone level, auto-off and equaliser (its Headset menu,
      see [Headset settings](device-setup.md#headset-settings)).
    - `"use"`: who lights a part of the device, such as a memory stick's `lit_by` (the Settings tab's "Other lighting
      programs").
  - `on_device`: the device keeps the setting itself.
  - `for_now`: a [profile](profiles.md#mouse-settings) can set the option without saving it there.
- `own_options`: the options the running profile has set for now, with the device's own values, which come back
  afterwards: `{"dpi_1": 800}`. `{}` otherwise.
- `itself`: a name for the device itself that is the same on every connection. Only a device whose id depends on the
  connection has it, such as a mouse on its cable and through its receiver. `null` otherwise.
- `managed_by`: for a device with `"audio"` options, the maker's own program that
  keeps them while it runs (`"Logitech G HUB"`), else `null`; see [Headset settings](device-setup.md#headset-settings).
- `setup`: the kind of structured setup the device has (`"monitor_backlight"` for
  an LS100, `"memory_slots"` for memory), or `null`. See [Setup](device-setup.md#setup).
- `paused`: an auto-profile rule has paused the device while a game runs (see [Profiles](profiles.md)). A paused device
  is in its own hardware mode and gets no I/O. Its `status.state` is `paused` while its thread runs.
- `held`: the device's lighting holds still while a game runs (`hold_in_games`, see [Settings](settings.md#settings)).
  It keeps its last colours and gets no frames, but stays Candela's, so `status.state` stays `running`.
- `handed_back`: `null` while Candela has the device or it is turned off. Once it is [handed
  back](device-connection.md#hand-back), it says since when, by whom and with what:
  `{"since": "2026-12-12T15:30:12Z", "by": "user", "app": null, "with": [{"id": "virtual_lcd:aio", "name": "AIO screen", "kind": "screen"}]}`.
  - `by`: `user` (the Devices page), `capture` (for a capture, see [Device capture](device-capture.md)) or `app` (handed
    to the lighting program `app` while it runs, see `hand_to` below).
  - `with`: what went with the device (`kind` `device` or `screen`).

  The device is closed meanwhile, and the engine leaves it out (`in_engine: false`). `status.health` is `off` and
  `status.state` is `stopped`. While its old worker still lets go the state is `stopping`, and the worker may still set
  the fans' exit speeds.
- `hand_to`: what Candela does with the device while another lighting program runs (see
  [Hand back](device-connection.md#hand-back)). `null`, the default, keeps the device. Otherwise it is `{"app": "iCUE",
  "parts": ["s1f"], "confirmed": true}`, with `parts` left out while empty and `confirmed` while false.
- `hand_to_apps`: the programs the device can be handed to. Its maker's come first, then those for every maker's
  devices: SignalRGB, and OpenRGB unless Candela takes devices from an OpenRGB server.
- `left_to_app`: the device's parts that are left to that program now, because it runs (`[]` otherwise).
- `fan_channels`: the device's fan and pump channels (`kind` `fan` or `pump`),
  `[]` for most devices; see [Fan control](fans.md).
- `sleep`: what the device shows while the PC sleeps or is off (`look`) and what it offers (`choices`); see
  [While the PC sleeps or is off](device-connection.md#while-the-pc-sleeps-or-is-off). `supported` says whether the
  service hears of sleep and the session's end here (Windows only).
- `screen_pairing`: for a device whose screen is a USB device of its own beside it, else `null` (more after this list).
- `usb_power_saving`: whether Windows' USB power saving is on for the device: `{"on": true}`, or `false` once it's off.
  With it on, the hub can stop taking output reports a minute or two after Candela starts driving it. Only a Lighting
  Node Pro (1b1c:0c0b, 1b1c:1d04 in the SPEC-OMEGA RGB case) or Commander Pro (1b1c:0c10, 1b1c:1d00 in the Obsidian
  1000D) of the `corsair_lighting_node` driver on Windows has it; it's `null` for every other device. See [USB power
  saving of a Corsair hub](device-connection.md#usb-power-saving-of-a-corsair-hub).
- `page`: the device's own page as its manufacturer's package describes it, else `null`. See
  [A device's own page](#a-devices-own-page).
- `usb_reset`: `{"automatic": bool, "running": bool}` for a Lighting Node Pro (1b1c:0c0b, 1b1c:1d04) on Windows, `null`
  for every other device. `automatic` says whether Candela has the administrator rights to reset the hub's USB
  connection by itself when it stops answering, and `running` whether it's doing so now. See [Reset of a hung Corsair
  hub](device-connection.md#reset-of-a-hung-corsair-hub).

A device becomes `not_answering` when, for example, the writes to a Corsair Lighting Node Pro or Commander Pro time out.
Its driver closes it at the first such write and sends it nothing more, and `error` tells the user what to do. For these
two hubs that is to pull the USB cable and plug it in again, or to switch the PC fully off, as they're powered over
SATA. Candela opens the device again only now and then: after 30 s, then after 2, 5 and 10 minutes, and every 10 minutes
after that (`retry_in_s`). It never gives the device up. Plugging it in again, a rescan, or turning it off and on brings
a try at once. On Windows a Lighting Node Pro's USB connection is reset first (see [Reset of a hung Corsair
hub](device-connection.md#reset-of-a-hung-corsair-hub)).

`screen_pairing` is there for a COMMANDER CORE whose cooler has an ELITE LCD pump head. The LCD module
`corsair_lcd:1b1c:0c33|0c39:<serial>` shares no id, serial number or USB device with the controller, so Candela has to
work out which screen belongs to it:
`{"screen": "corsair_lcd:1b1c:0c33:…", "how": "only", "pick": null, "choices": [{"id": "…", "name": "…", "serial": "…"}]}`.

- `screen`: the screen the device shows, `null` for none.
- `how`: how the screen was found. `picked`: by the user. `only`: it's the one such screen left, and this the one such
  device. `hub`: the two are on the same USB hub, with no other of either there.
- `pick`: what the user picked. `null` leaves it to Candela's rule and `"none"` is no screen. Otherwise it's the picked
  screen's id, or `"missing"` when that screen isn't connected.
- `choices`: the screens the device may have. A screen goes with one device only.

The device's drawing shows that screen as its `screen` (round), and the screen's view names the device (`device`). The
screen is off while the device is, and handing the device back hands it back too. See
[Screen of a device](device-setup.md#screen-of-a-device).

## Changing a device

`PATCH /api/devices/{id}` takes any of `enabled`, `name` (`""` restores the device's own name), `placement`, `parts`,
`link`, `calibration`, `output`, `reactions`, `still_shows`, `board`, `mount` (only `null`) and `options`, and returns
the updated device. A request with `options` or `enabled` is only accepted from this PC (see [Network
access](README.md#network-access)).

- `enabled`: a change rescans devices.
- `calibration.brightness`: the device's own brightness (0..1), on top of the master brightness.
- `reactions: false` keeps game reactions off the device in every profile, whatever each reaction's `devices` list says.
  Those are the flashes, ripples and pulses that events trigger. The device's layers are unaffected: which layers reach
  it is chosen per profile (linked, own effects or off, see [Per-device effects](scene.md#per-device-effects)).
- `placement` and `parts` are kept on the canvas: clamped into 0..100, at least 0.25 in size (4 mm), with `rotation`
  normalised to 0..360. Changing either changes the layout generation. A placement of a product drawing, or of a part
  holding whole zones of one, comes back fitted to the drawing's proportions (see
  ["Placements follow their drawing"](device-placement.md#placements-follow-their-drawing)).
- `link` groups devices on the layout. Devices with the same link, such as RAM sticks and their motherboard, move
  together in the layout editor. A link is any text up to 64 characters (the web interface makes ids like
  `link-m2x8k1`), and `""` unlinks the device. Only the layout editor uses it. The service just keeps it, per device and
  not per profile, and changing it changes nothing else.
- `still_shows` (`"effect"`, `"colour"` or `"accent"`) is what a device that only takes lighting that stands still shows
  (`still` above). It counts at once, without opening the device again, and in every profile. The default is `effect`
  for a device with effects of its own, else `colour`. Every other device answers 400, and so does `effect` on a device
  without effects of its own.

### Options

`options` is an object of option keys and values, for example `{"options": {"power_limit": 0.5}}`. `null` resets an
option to its default and forgets the saved value.

Values are applied on the device's thread and take effect from the next frame. They are saved as the driver normalised
them, for example clamped to `min`..`max`, and applied again whenever the device is opened, before it starts. For a
disabled device, or one whose thread has failed, the value is only checked against the option's description and saved.

A value the driver rejects, or a key the device doesn't have, returns 400 and is not saved. Options are applied in key
order, and the first rejected value stops the request: the options after it and the request's other fields are not
applied.

Options can change the device's `capabilities` (its frame rate and notes), which the device view then shows. Some change
the device's zones, for example the number of fans on a hub port, and the layout generation then changes as well.

A USB headset's standard controls are options with keys that start with `uac_`: `uac_sidetone`, `uac_sidetone_level`
and `uac_mic_agc`, and on Linux also `uac_mic_level` and `uac_mic_mute`. They belong to devices of the driver
`usb_audio`, and to a headset of another driver when its module `usb_audio` and experimental drivers are on. Candela
writes them through the system's sound driver and reads them back. A device only has the ones the headset offers and its
driver has no setting of its own for.

## A device's own page

A [manufacturer's package](../../makers/package.md#the-devices-own-page) can say what goes together on its device's
page. `page` in the device's view is then:

```json
{ "picture": "/api/makers/example/files/pictures/hub.webp?v=9f2c5a10b7d3",
  "sections": [ { "title": "Loop", "help": "What the water does.", "items": [
    { "show": "reading", "of": "water", "as": "graph" },
    { "show": "fan", "id": "pump" },
    { "show": "button", "key": "fill", "label": "Fill the loop", "confirm": "Keep the tank full." },
    { "show": "area", "id": "power", "label": "The current of the strips", "width": 320, "height": 86, "fps": 10, "touch": true }
  ] } ] }
```

The items are those of `maker.json`, and `file` of a picture is an address on this service. Leave out what the device
doesn't have: an option that isn't in `options`, a reading that isn't in the answer below, a fan that isn't in
`fan_channels`.

- `GET /api/devices/{id}/page` answers with what the device's sensors measure now, by their ids on the page:
  `{"readings": {"water": {"label": "Water", "kind": "temperature", "value": 31.5, "unit": "°C"}}}`. Its fans are in
  [`GET /api/fans`](fans.md).
- `POST /api/devices/{id}/page/press` with `{"button": "fill"}` presses a button and answers with the device. For this
  PC only.
- `GET /api/devices/{id}/page/areas/{area}` answers with what a drawing area shows now:
  `{"shapes": [{"is": "rect", "at": [0, 0, 320, 86], "fill": "panel", "width": 1, "round": 6}]}`. The
  [shapes](../../makers/module.md#drawing-areas) are in the area's own units, in the order they are drawn.
- `POST /api/devices/{id}/page/areas/{area}` with `{"what": "down", "x": 12, "y": 30}` is a click or a drag on it:
  `down`, `move`, `up`. After `up` the answer is the device, before that `{"ok": true}`. For this PC only.

Options that a button or a drag changed are saved. A button or an area the page doesn't have is 404, and 409 with the
reason means the device's module couldn't do it.

## Output curve

The engine mixes light physically, in linear light. `output` says how a device's 8-bit values are made from it. The
default is `{"gamma": "srgb", "dither": false}`.

- `gamma`: one of these. Anything else gives 422, with a message ending in `expected "srgb",
  "linear" or a number from 1.0 to 3.0`.
  - `"srgb"`, the default: the curve a monitor expects.
  - `"linear"`: values in proportion to the light, for LEDs driven by PWM. Colours get deeper and mid-tones darker.
  - A number from 1.0 to 3.0: sends `light^(1/gamma)`. 2.2 is close to sRGB.
- `dither`: shows the levels between two 8-bit values by alternating between them
  from frame to frame, so slow fades and dim colours don't step. While a device
  dithers, its frames keep changing, so the render loop never rests. A device slower than the render loop, which is
  shown the lighting between two frames, mixes them before they are rounded and dithers once, as each write goes out,
  so its dim colours keep their level and tint.
- Either field may be left out and takes its default. A change applies from the next frame, without a rescan, and is
  saved in the device's settings only when it isn't the default.

## The LED count of a zone

`POST /api/devices/{id}/zones/{zone}` with `{"led_count": 120}` resizes a resizable
zone. Returns `{"zones": [...]}`, or 400 when the device is disabled or failed.

## Highlight

`POST /api/devices/{id}/highlight` overrides the device's output for a while, to
identify it or check its LED layout against the real thing:

```json
{ "ranges": [ { "start": 0, "count": 1, "color": "#ffffff" } ], "fill": "#000000", "ms": 1500 }
```

- Every LED shows `fill` (default black), except those in `ranges`, which show their `color`. A range gives LED indices
  in the device's output order, as `leds` in its drawing; `count` defaults to 1.
- The highlight is drawn over the scene, reactions included, and shows in the live preview too. The device's calibration
  and the master brightness still apply.
- It lasts `ms` milliseconds (default 1500, at most 10000). A new call replaces
  the running one; `ms: 0` ends it.
- To identify a device, send no ranges and a white `fill`. To walk the LEDs, make one call per LED with a range of one.
  To check strips, send one range per strip in different colours.
- Returns `{"ok": true}`. 404 for an unknown device. 400 for an invalid colour, a range past the device's LEDs, `ms`
  over 10000, or a device the engine doesn't drive (disabled or not live). 409 for one that only takes lighting that
  stands still (`still`).

## Supported hardware

`GET /api/supported` lists the hardware Candela knows:
`[{"type": "lighting", "driver", "vendor", "name", "vid": "1b1c", "pid": "0c10" | null, "experimental", "category": "Fans and coolers", "features": ["Lighting", "Fan speed"], "connection": "USB", "notes": "..." | null}]`

- `type`: `"lighting"` entries include the Galahad II LCD and Vision lighting (driver `lianli_aio`, pids `7391` and
  `7395`). The other types are:
  - `"smbus"`: the graphics-card and RAM drivers.
  - `"superio"`: the motherboard's fan headers, by the maker of the board's Super I/O chip. `vid` and `pid` are null.
  - `"lcd"`: the LCD screens. `usb_bulk` marks one driven over raw USB, which on Windows needs the WinUSB driver on that
    interface. `serial` or `disk` is true for one on a USB serial port, or one that is a USB disk to the system.
  - `"sensor"`: the sensor sources. `driver` is null, and `platform` is `"windows"`, `"linux"` or `""` for both.
- The devices an iCUE LINK hub drives on its chains are listed too, with `driver: "corsair_icue_link"`, `via: "iCUE LINK
  System Hub"` and the features "Lighting", "Fan speed" or "Pump speed". Their `vid` and `pid` are null, because the hub
  finds them and not their own USB ids.
- The HID LampArray driver (`driver: "hid_lamparray"`, vendor "Any maker") has `vid` and `pid` null too, because it
  takes any device with a LampArray collection.
- `category`: one of "Fans and coolers", "Motherboards", "Graphics cards", "Memory", "Keyboards and mice", "Game
  controllers", "LED strips and controllers", "Screens", "Sensors" and "Other".
