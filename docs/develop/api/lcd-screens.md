# LCD screens

LCD screens are small displays on hardware: the 5″ panel of the ASUS ROG Crosshair X870E Extreme motherboard and the
screens of Lian Li AIO pump heads. The screens of [screen ambience](screen-ambience.md) are something else, namely
monitors. The LCD drivers are experimental, so Candela only opens real LCD screens while the native drivers (`hid`) and
experimental drivers are on.

`--demo` adds two virtual screens. `virtual_lcd:aio` is a square screen of 480×480, like the Galahad II LCD's, which
takes live frames and reports simulated AIO readings. `virtual_lcd:motherboard` is a 720×1280 panel that behaves like
the ASUS one, and its preview is an impression of the real panel. The demo's lighting devices include a matching AIO,
`virtual:aio`. Its zones are `Pump head`, the two 6-LED bars, and `Fans`, three 8-LED rings, laid out like the real
cooler's.

Each screen has its own thread. Starting a screen can take a while (about 12 s for the Lian Li HID models), but no API
call waits for that. Rescans keep running screens and only open new ones.

A screen that was unplugged or failed ends with `state: "error"`, and the presence check opens it again (see
[Devices](devices.md)). The first time, that happens at once. If the screen ends again before it ran for a minute, the
next tries come after 30 s and then after 60 s. After 4 such ends in a row Candela gives the screen up. It stays listed
with `status.gave_up: true` and an `error` that says so, and automatic searches leave it closed. It gets one more try
each time it is plugged in again and each time the PC wakes, without its count starting afresh. To try again yourself,
rescan (`POST /api/devices/rescan`) or turn the screen off and on. Once a screen has run for a minute, its failures are
forgotten. The presence check also opens screens that are plugged in later. A screen that was found and couldn't be
opened is tried again after 10 s, then after pauses three times as long each time, up to an hour.

A screen can only be changed (`PATCH`, the flash routes) from this PC (see [Network access](README.md#network-access)).

The ASUS motherboard's panel has a single count of tries, whatever failed: the panel wasn't found though it is in the
record of streaming firmware, it couldn't be opened, or its live pictures stopped. Candela makes 10 tries in a row
(`status.tries`), at least 20 s apart. They are close together at first and take about 15 minutes in all. After the
tenth nothing is sent any more, and the panel stays listed with its settings. The count goes back to 0 once a picture
has run for a minute. It also starts over in the cases below, with a try at once, but never sooner than 20 s after the
last one:

- on `POST /api/lcds/{id}/reconnect` or a rescan
- when another mode is chosen
- when the PC wakes
- when the panel is plugged in anew
- when Armoury Crate has ended

`GET /api/lcds` returns an array of screens, and `GET /api/lcds/{id}` returns one of them:

```json
{
  "id": "virtual_lcd:aio",
  "name": "Virtual AIO screen",
  "info": { "id": "virtual_lcd:aio", "name": "Virtual AIO screen", "vendor": "Candela", "driver": "virtual_lcd",
            "location": "virtual", "serial": null, "firmware": null, "width": 480, "height": 480, "shape": "rectangle" },
  "capabilities": { "live": { "max_fps": 30.0, "default_fps": 10.0, "format": "jpeg" }, "hw_monitor": null,
                    "builtin_wallpapers": 0, "builtin_animations": 0, "flash_images": null, "can_turn_off": true,
                    "has_device_mode": false, "brightness": true, "stops_readings": false, "keepalive_ms": null, "notes": ["..."] },
  "source": "virtual",
  "experimental": false,
  "oled": false,
  "enabled": true,
  "device": { "id": "virtual:aio", "name": "Galahad II LCD", "enabled": true },
  "device_off": false,
  "handed_back": null,
  "modes": ["dashboard", "idle", "off"],
  "unavailable_modes": [],
  "mode_now": "dashboard",
  "default_mode": "dashboard",
  "suits": "square",
  "settings": { "mode": "dashboard", "layout": "square_gauges", "fps": 10, "zoom": 100, "text_size": 100,
                "lighting": { "from": "own" }, "brightness": null, "wallpaper": 0, "animation": 0, "flash_slot": 0,
                "hw_monitor": null },
  "layout_error": null,
  "status": { "state": "running", "error": null, "frames": 1234, "fps": 9.8, "mode": "dashboard", "slots": [],
              "flashing": false, "unsure_slots": [], "notes": [], "preview": true, "gave_up": false, "tries": null,
              "lighting": { "from": "virtual:aio", "accent": "#ff5a36", "secondary": "#c2391b", "amount": 1.0 },
              "readings": { "aio.coolant_temp": 31.2, "aio.pump_rpm": 2650 } },
  "options": []
}
```

- `enabled` is the screen's own setting. `device` is the lighting device the screen is built into, for example the
  Galahad II LCD's lighting or the motherboard, as that device's drawing says. It is `null` if there is none. While that
  device is turned off, the screen is off too (`device_off: true`) and left to the device, as if it had been turned off
  on its own. The screen keeps its own setting and comes back with the device, unless it is turned off itself.
- `handed_back`: as for lighting devices, `null` or since when, by whom and with what (see
  [Hand back](device-connection.md#hand-back)). `GET` and `POST /api/lcds/{id}/hand_back` and
  `POST /api/lcds/{id}/take_back` work as the device routes do.
  - A screen and the lighting device it is built into are always handed back together. A HID screen also goes with
    everything else Candela has open on the same USB device.
  - While it is handed back, the screen is closed, and neither rescans nor the presence check open it. `status.state` is
    `stopped`, or `stopping` while its worker still lets go.
  - After it is taken back, the screen stays listed and is opened again as soon as its old worker has ended.
  - A dashboard window (`source: "window"`) has no hardware to hand back, so the request gets a 400.
- `info.shape`: `rectangle` or `round` (only the inscribed circle is visible). `width` and `height` are the native
  resolution.
- `capabilities`: what the screen can do.
  - `live`: it takes frames Candela draws, with `max_fps`, `default_fps` and `format`, which is `jpeg`, `png` or `raw`.
    With `raw` the screen gets pixels in its own format, and serial screens get only the part that changed.
  - `hw_monitor`: a hardware monitor the panel draws itself from label/value strings. It has `layouts`
    (`[{"id": "triple", "name": "Triple (3 gauges)", "slots": 3, "themes": []}]`), `themes` (numbers),
    `label_max_bytes`, `value_max_bytes` and `max_update_hz`. If a layout's `themes` is empty, it can have any of
    `themes`.
  - `builtin_wallpapers` and `builtin_animations`: how many the firmware has.
  - `flash_images`: `{"slots", "width", "height"}` of pictures stored in the panel's flash.
  - `has_device_mode`: it can go back to its own screen.
  - `stops_readings`: while it shows live pictures, its cooler gives no readings (the Ryujin II).
  - `keepalive_ms`: Candela sends keepalives this often.
  - `notes`: free text for the UI.
- `source`: `hid`, `usb` (raw USB bulk, or a USB disk to the system), `serial` (a USB serial port: Turing Smart Screens
  and XuanFang panels), `virtual` or `window` (a dashboard window on a monitor, see below).
- `oled`: the panel is an OLED, so `burn_in` is on unless it is turned off.
- `modes`: the modes this screen offers. `default_mode` is the one it uses until you choose, and `mode_now` the one in
  effect.
- `unavailable_modes`: modes the screen can't show now but the web interface lists all the same. One is the mode you
  chose, if the screen can't show it. It stays `settings.mode`, while `mode_now` is the fallback, which is never saved.
  The other is `dashboard` on every X870E Extreme panel without a record of its streaming firmware. Its dashboard
  settings are still given and can be changed. Each entry is `{"mode", "needs", "text", "max_fps", "default_fps"}`:
  - `needs`: `streaming_firmware` or `not_offered`.
  - `text`: for the chosen mode, the sentence that is in `status.error`, otherwise `null`.
  - `max_fps` and `default_fps`: the rates for `dashboard`, otherwise `null`.
- `suits`: which presets fit, `round`, `square`, `tall` or `wide`. Only screens that take live frames, or list
  `dashboard` as unavailable, have it. For others it is `null`.
- `settings`: the settings with the screen's defaults filled in (see `PATCH`). `layout` is a preset id or a layout
  object. `brightness` is `null` until you set it, and until then the screen keeps its own brightness. `hw_monitor` is
  `null` for screens without a hardware monitor.
- `layout_error`: why a saved layout can't be drawn (the default is shown instead), or `null`.
- `status.state`: `starting`, `running`, `stopping`, `stopped` or `error`. The other fields of `status`:
  - `mode`: what the screen was last switched to.
  - `frames` and `fps`: the pictures sent, in all and in the last second. A dashboard is drawn at `settings.fps` at most
    and sent only when it looks different: another printed number, a gauge that moved by a pixel, a graph's new sample,
    a clock's time, an animation's next picture. A gauge's glide to a new reading (`smoothing_ms` in the
    [layout](lcd-layouts.md)) draws until it has arrived.
  - `slots`: the hardware-monitor strings last sent, after filling in values and cutting them to the panel's limits.
  - `flashing`: a flash write or erase runs.
  - `unsure_slots`: flash slots whose last write or erase stopped half-way (see "Flash images").
  - `preview`: a preview picture exists.
  - `readings`: values the screen reports, also published as signals.
  - `lighting`: the lighting's colours the dashboard is drawn in now (see `lighting` under "Changing a screen"), or
    `null` while it shows its layout's own colours: the setting is off, the lights haven't come yet or they are off.
    `from` is whose lights they are, as found on this PC (`"all"` or a device's id). `accent` and `secondary` are the
    two colours, already made readable on the layout's background. `amount` is how much of them shows, from 0 (the
    layout's own colours) to 1. A layout's theme colours are mixed toward them by that much. Other computers get `null`
    while the lights copy the monitor. With the lights as the
    background, `backdrop` has them as a small picture: `{"cols": 24, "rows": 24, "colors": ["#1a0604", …]}`, row by
    row from the top. A layout with dark texts draws these cells lightened (to 70 % of the way to white), and one with
    a picture as its background doesn't draw them.
  - `notes`: things that are not errors, such as an option that couldn't be applied.
  - `live_stopped`: sending live pictures failed. The screen shows its own picture, and Candela tries again after a
    pause (`error` says when).
  - `gave_up`: Candela gave the screen up because it failed again each time it was opened (see above). A rescan tries
    again.
  - `tries`: the ASUS motherboard panel's tries while it has no picture, for example
    `{"count": 3, "limit": 10, "stopped": false, "reason": "no_answer"}`. Otherwise, and always for other screens, it is
    `null`. `count` is the try that runs or comes next. `stopped` means that the last one failed, and then `gave_up` is
    `true`. `reason` is `armoury_crate` (it is running), `not_found`, `not_opened` or `no_answer`.
  - `error`: what went wrong. While the screen runs, it says why the screen doesn't show what was chosen. Either the
    screen couldn't be switched to its mode yet, or it can't show the saved mode now. The latter happens with the
    dashboard on an X870E Extreme's panel without a record of its streaming firmware, which shows its hardware monitor
    instead.
- `options`: driver options, as for lighting devices.

## Modes

| `mode` | What the screen shows | Offered when |
|---|---|---|
| `dashboard` | A dashboard Candela draws from `layout` | `live` |
| `hardware_monitor` | The panel's own hardware monitor, fed with `hw_monitor.slots` | `hw_monitor` |
| `wallpaper` | Built-in wallpaper number `wallpaper` (from 0) | `builtin_wallpapers > 0` |
| `flash_image` | The picture in flash slot `flash_slot` | `flash_images` |
| `animation` | Built-in animation number `animation` | `builtin_animations > 0` |
| `device` | The device's own screen, such as an AIO's coolant display | `has_device_mode` |
| `idle` | Nothing new: Candela sends no frames, the screen keeps its picture | `live` without `has_device_mode` |
| `off` | Screen off | `can_turn_off` |

Panels with a hardware monitor show it by default. Screens that can go back to their own picture show a dashboard, and
so do virtual ones. The HydroShift II models are `idle`, because once Candela has drawn on them, their own coolant
display only comes back after a power cycle. A screen like that isn't even started while it is `idle`: Candela sends it
nothing until you choose another mode.

## Changing a screen

`PATCH /api/lcds/{id}` takes any of `enabled`, `mode`, `layout`, `fps`, `zoom`, `text_size`, `lighting`, `brightness`,
`wallpaper`, `animation`, `flash_slot`, `hw_monitor`, `rules`, `turn`, `burn_in` and `options`, and returns the updated screen. `null` resets a
field to the screen's default. Everything except `options` is checked against the screen first. If a field is invalid,
the request changes nothing and gets a 400 with the reason. The new settings are saved by screen id under `lcds` in the
configuration file and handed to the screen's thread, which applies them on its own.

- `mode`: one of `modes`.
- `layout`: a preset id from `GET /api/lcd/presets`, or a layout object (see
  [Dashboard layouts](lcd-layouts.md#dashboard-layouts)). Replaced as a whole.
- `rules`: other layouts while games run, for screens with dashboards:
  `[{"programs": ["eldenring.exe"], "layout": "square_tiles"}]`. There can be at most 8, and each `layout` is a preset
  id or a layout object. About once a second Candela checks which programs run. The first rule with a running program
  wins, and without one `layout` shows. Programs are named as in the on-screen display's groups, by file name without a
  path. The list is replaced as a whole, and `[]` or `null` removes the rules.
- `turn`: layouts shown one after the other with the screen's own, for screens with dashboards:
  `{"every_s": 15, "layouts": ["square_clock", {…}]}`. There can be at most 8, each a preset id or a layout object.
  - `layout` comes first, and each one shows for `every_s` seconds, 5 to 3600.
  - A rule whose game runs takes precedence.
  - After a change of `layout`, the new one stays for a minute, or for `every_s` if that is longer.
  - A graph goes on while its layout doesn't show.
  - `turn` is replaced as a whole. `null`, or no layout in it, ends the turns.
  - A picture alone is a layout without elements: `{"background": {"type": "image", "image": "<id>"}, "elements": []}`.
- `fps`: the dashboard frame rate, clamped to `1..max_fps`. The default is the driver's `default_fps`, at most 10. A
  frame is only sent when the picture changed. The ASUS panel gets an unchanged one again every 30 s, so that Candela
  notices if the panel left its live mode by itself.
- `zoom`: how much the dashboard is enlarged or shrunk around the middle of the screen, in percent, 50 to 200. The
  default, 100, is the size it was designed for. Use it for small screens, unused space at the edges or a frame that
  hides them. The chosen layout itself is not changed.
- `text_size`: the size of the dashboard's numbers and texts in percent, on top of the zoom, 50 to 250 (default 100).
  Screens without dashboards refuse `zoom` and `text_size`, and both are `null` in their `settings`.
- `lighting`: the dashboard takes its colours from the lighting: `{"from": "own", "background": false}`, both optional.
  `null` (the default) keeps the layout's own colours. It works with every layout and changes none.
  - `from` is whose lights: `"own"` (the device the screen is built into, `device` above; all devices for a screen
    without one), `"all"`, or a lighting device's id. An id this PC doesn't have, as in settings from another PC, is
    kept as it is and counts as `"own"` until that device is there.
  - The lights count as they are now, before the brightness and the devices' colour correction, with what draws on
    them: the scene, a game's lighting, reactions and a device's own effect. Two colours are made from them, the lights
    in two halves along the way they are laid out, and replace the theme's `accent` and `secondary`. Rings, bars, dots
    and graphs that use `good`, `warn` or `critical` as decoration take them too, and two lines of a graph stay two
    colours ([dashboard layouts](lcd-layouts.md) say which takes which). Thresholds, numbers, plain texts and colours
    given as `#rrggbb` keep their own.
  - Each colour keeps its hue and is made lighter (on a light layout: darker) until it stands out from the layout's
    background by at least 3 to 1. White or grey lights give white or grey. The colours glide to the lights' over
    about a quarter of a second, and a sudden change, such as a red flash, shows at once. Lights that go dark keep their
    colours for a moment, then the layout's own colours come back over less than a second.
  - `background: true` draws the lights behind the dashboard, blurred and dimmed, the outer lights at the screen's
    edges. A layout with a picture as its background keeps the picture.
  - The lights are taken only while a screen with the setting draws, at most 15 times a second, and still lights cost
    nothing more: the screen draws a new picture only when its colours change visibly, and never faster than its
    `fps` or about 15 times a second. While graphics card and memory lighting holds still in a game, a screen following such a device keeps its
    colours as well.
  - Lights that copy the monitor (a screen ambience layer) colour the dashboard like any others. What is made from them
    stays on this PC, as the lights' own preview does: other computers get `null` for `status.lighting` and no preview
    picture until a second after the last of these colours is gone.
  - Screens without dashboards refuse it, and it is `null` in their `settings`. Setup files carry it with the screen's
    other settings.
- `burn_in`: care against burn-in, `true` or `false`. A still dashboard then moves by a pixel every 3 minutes, in a
  small loop up to 2 pixels from its place, and a layout that has not changed for 30 minutes is dimmed to 70 % of what
  it shows. Somebody at the PC (its screen turned on, the session unlocked) or another layout ends the dimming. The
  default is on for screens with `oled: true` and off for all others; the website offers it for those and for dashboard
  windows. `settings.burn_in` says whether it is on.
- `brightness`: 0 to 100. The ASUS panel stores a standby setting along with the brightness, so its driver sends at most
  one change a second. Debounce sliders (the web interface waits about a second).
- `wallpaper`, `animation`, `flash_slot`: numbers from 0, below the screen's count.
- `hw_monitor`: `{"layout": "triple", "theme": 1, "slots": [{"label": "CPU TEMP", "value": "{cpu.temp:1} °C"}]}`.
  - It is merged field by field, but `slots` is replaced as a whole. `null` restores the defaults: CPU and GPU
    temperature, GPU power, CPU load and memory.
  - There can be at most 8 slots, and each layout shows its first `slots`. A theme must be one the layout has.
  - About once a second Candela fills in the templates and sends the strings. The driver sends only slots that changed.
  - Templates use `{signal}` or `{signal:decimals}` (0 to 6), and `{{` and `}}` for braces. A signal without a value
    shows as `--`.
  - The panel shows labels up to `label_max_bytes` and values up to `value_max_bytes` bytes of UTF-8 and cuts longer
    ones.
- `options`: `{"on_stop": "Screen off"}`, with the same rules as lighting-device options. They are applied in key order
  on the screen's thread, saved as the driver normalised them and applied again before every start. A value the driver
  rejects returns 400 and is not saved, and the options after it are not applied. If the screen is starting, turned off
  or failed, the value is only checked against the option's description and saved, then applied once the screen runs.
- `enabled: false` hands the screen back and closes it. The ASUS panel switches from the hardware monitor to a wallpaper
  (its `on_stop` option), the Lian Li HID models return to the AIO's own screen, and the HydroShift II keeps the last
  frame. The same happens to all screens when the service exits. A screen that is turned off is left alone. Only the
  first detection after the service starts opens it, to list it.
- `enabled: true` opens and starts the screen again. `enabled: null` sets the screen's default. That is off
  (`enabled: false`) for Elgato Stream Decks and the screens of ROG Ryujin II, Ryujin III Extreme and MSI Coreliquid
  coolers. They are listed but never opened until they are turned on for the first time.

## The picture it shows

`GET /api/lcds/{id}/preview` returns the last picture as `image/jpeg`: the frame Candela sent to a live screen, or the
virtual panel's own picture. Its `ETag` changes with the picture. As long as the picture is the same, a request with
that value in `If-None-Match` gets a 304, so polling 2 to 5 times a second is cheap. If there is no picture, because the
screen is off or shows something its firmware draws, the answer is 204 without a body. Other computers also get 204
while the dashboard has its colours from lights that copy the monitor. A dashboard window is only drawn
as long as somebody asks for its picture (see "Dashboard windows").

## Flash images (the ASUS panel)

These routes write the panel's flash memory, which wears out with writes. If a write fails half-way, the slot can be
unusable until it is written again. Before the first erase message the service notes the slot on disk, in
`lcd-slots-written.json` beside the settings, and takes the note away when the write or erase worked. While a slot is
noted the screen never shows it, also after sleep, a panel that left USB or a power cut: it shows built-in wallpaper 0,
`status.mode` says `wallpaper` and `status.unsure_slots` lists the slot. Store a picture in it again or erase it. They only run with `"confirm": true`, on a request like the web interface's
confirmed upload. The service never writes flash on its own, be it on a timer, a profile switch or at start.

- `POST /api/lcds/{id}/flash/{slot}` with `{"confirm": true, "width": 720, "height": 1280, "rgba": "<base64>"}` stores a
  picture in a slot and shows it. The saved mode becomes `flash_image` with that slot. `rgba` is the raw pixels, row by
  row from the top, 4 bytes per pixel, base64-encoded. The size must be exactly `capabilities.flash_images`, so crop and
  scale first (the web interface does it in the browser). The service encodes the JPEG the panel needs. Bodies up to
  16 MB.
- `POST /api/lcds/{id}/flash/{slot}/erase` with `{"confirm": true}` erases a slot. If the panel showed it, the panel
  switches to built-in wallpaper 0 and the saved mode follows.

Both return the updated screen or one of these errors:

- 400: no `confirm`, wrong size, bad base64, slot out of range or a screen without flash.
- 409: the screen is starting, turned off or busy, or the driver refused, for example a second write within 10 s.
- 500: the write failed.

The request checks apply as everywhere, so another web page can't send these requests.

## Panel firmware (the X870E Extreme's panel only)

These routes rewrite the firmware of the ROG Crosshair X870E Extreme's LCD panel (`0b05:1c83`, or `0b05:1c82` in update
mode) with one of two files the user supplies: ASUS's firmware 0109, or the community's patched 0109 ("streaming").
Candela ships no firmware and never changes the file. On Windows it can make the patched file with the community's
patcher that ships beside it (`patched_0109` below). The Glacial's panel (`0b05:1d93`) is never offered or accepted.

The ASUS ROG motherboard screens module, experimental drivers and USB devices have to be on. A screen's
`firmware_update` field is `true` for the Extreme's panel.

- `GET /api/lcd/firmware` returns `{"panels": [...], "job": {...} | null, "flash_busy": false, "firmware_busy": false}`.
  - `flash_busy`: a screen's memory is being written now, by this update or another write, or a manufacturer's device
    gets new firmware. Setup asks before it stops the service, and then waits as long as the stop does.
  - `firmware_busy`: it is a [manufacturer's device](makers.md#new-firmware) that gets new firmware. Setup and the
    uninstaller then stop nothing and refuse.
  - `panels` lists the Extreme's screen in normal mode (`{"lcd": "<screen id>", "name", "mode": "normal"}`) and a panel
    in update mode, which has no screen (`{"lcd": null, "name", "mode": "update"}`). A panel is in update mode when an
    earlier update failed, and it stays dark until one succeeds.
  - `job` is the last update since the service started. Poll it while an update runs. Its fields are `id`, `kind`
    (`stock_0109` or `patched_0109`), `lcd`, `state` (`running`, `done`, `failed`), `stage`, `chunks_done`,
    `chunks_total` (2047 parts of 4096 bytes), `error`, `erased` and `next`.
  - `stage` is one of `starting`, `entering_update_mode`, `waiting_for_update_mode`, `connecting`, `reading_info`,
    `erasing`, `announcing`, `writing`, `restarting`, `waiting_for_panel` and `done`.
  - `erased` means the update failed after the erase, so the panel stays in update mode. `next` says what to do now, or
    has a remark after success.
- `POST /api/lcd/firmware/check` with `{"data": "<base64 of the .bin file>"}` says what the file is, without sending
  anything to the panel.
  - A file Candela accepts gives `{"ok": true, "kind", "description", "version", "size", "sha256", "patcher_output",
    "reason": null}`. `patcher_output` means that the file is exactly what the community's patcher makes of ASUS's 0109,
    SHA-256 `6b7311dd6bd1a93ef5a6dc6aeb6a1e3eded260316699782b797dc4f461e4483b`, and not just a file with the patch's two
    markers.
  - Any other file gives `{"ok": false, ..., "reason": "<why Candela refuses it>"}`: wrong size, bad checksum, not this
    panel's firmware, another version, or neither ASUS's file nor the community's patch.
- `POST /api/lcd/firmware/flash` with `{"confirm": true, "data": "<base64>", "lcd": "<screen id>" | null}` starts the
  update and answers 202 with the job. The patched file also needs `"custom_firmware": true`, by which the user
  acknowledges third-party code. A panel in update mode is flashed from there, without `lcd`. Bodies up to 16 MB.
  - While the update runs, the screen's own worker is stopped, the ASUS panels are left out of rescans, and the PC
    doesn't go to sleep by itself (on Linux this needs `systemd-inhibit`). Afterwards the screen is opened again.
  - Instead of `data`, `"downloaded": "asus_0109"` takes ASUS's 0109 as Candela downloaded it (below). That file must
    still be ASUS's (400 otherwise, 409 before it was downloaded).
  - `"downloaded": "patched_0109"` takes the streaming firmware the bundled patcher made (below). It must still be
    exactly the patcher's output by SHA-256 (400 otherwise, 409 before it was made), and it still needs
    `"custom_firmware": true`.
  - 400: no `confirm`, no `custom_firmware` for the patched file, a file Candela refuses, bad base64, or a screen that
    isn't the Extreme's panel.
  - 409: the feature is off, there is no panel or more than one, it is the Glacial's panel, or an update is already
    running.

  The panel can't tell which firmware it runs, so the service keeps a record, `lcd_patched_firmware` in the
  configuration. It goes by the panel's serial number or, without one, stands for the one Extreme. A successful update
  with the patched file sets the record. Any other successful update clears it, and so does one that failed after its
  erase. An update that failed before the erase wrote nothing and leaves the record alone. If the only Extreme's serial
  number can't be read at a start, that panel counts as the recorded one and keeps its id and settings. A panel with
  another serial number never does.

  A panel in the record offers live pictures: `capabilities.live` (at most 4 frames a second, 3 by default) and the
  `dashboard` mode. On any other panel that mode doesn't exist and the driver refuses it.
- `GET /api/lcd/firmware/downloads` returns the downloads of the firmware dialogs: `{"folder", "folder_exists",
  "platform": {"os", "arch"}, "sources": {"tool": {"releases", "contacts"}, "asus_0109": {"url", "page", "sha256",
  "image", "image_sha256", "contacts"}}, "patcher": {"bundled", "program", "program_sha256", "problem", "project",
  "licence", "output_sha256"}, "saved": {"asus_0109": {"path", "size"} | null, "patched_0109": {"path", "size"} | null},
  "jobs": {"tool": {...} | null, "asus_0109": {...} | null, "patched_0109": {...} | null}}`. Poll it while a job runs.
  - `contacts` are the only hosts each download may reach.
  - `patcher` says whether this Candela has the community's patcher beside it (`bundled`, Windows only). `program` is
    where the patcher is, or where it should be if it's missing, and `program_sha256` the SHA-256 it was built with.
    Without a patcher, `problem` is `not_this_system` (not Windows) or `missing` (a development build).
  - A job has `id`, `what`, `state` (`running`, `done`, `failed`), `stage` (`asking`, `downloading`, `checking`,
    `patching`, `verifying`, `done`), `received` and `total` (bytes), `version`, `prerelease`, `name` and `path` (the
    saved file), `sha256`, `checked` (what the checksum was checked against, in words), `release` (the release's page),
    `problem` and `error` (in words).
  - A job's `problem` is one of `offline`, `refused`, `http`, `no_asset`, `no_checksum`, `mismatch`, `too_large`,
    `unreadable`, `save`, `no_patcher` and `patcher`.
- `POST /api/lcd/firmware/downloads` with `{"what": "asus_0109" | "tool" | "patched_0109"}` starts a download or, for
  `patched_0109`, makes the streaming firmware. It answers 202 with the job, or 409 while the same one runs. Nothing is
  downloaded otherwise, so there is no background traffic. Files go to `downloads` beside the settings file, a folder
  the service always owns, also when it runs under another account than the user's. Downloads use HTTPS only and follow
  redirects only to the source's own hosts. A file that fails its check is deleted. Nothing downloaded is unpacked and
  run.
  - `asus_0109`: ASUS's package
    `https://dlcdnets.asus.com/pub/ASUS/mb/SocketAM5/ROG_CROSSHAIR_X870E_EXTREME/ASUS_MB20245InchLCD_FW0109_UpdateTool_1.0.0.13.zip`
    (1 111 041 bytes). It must have ASUS's published SHA-256, which is pinned:
    `7d0f17ff087b1268ebd27a01e09d1c838fb6b2950ab6e86290079ed924a92c3a`. The image `ALDR4-S7R7-0109.bin` is inside the
    self-extracting update program in the zip. Candela reads that program as an archive and never runs it. The image is
    saved only if it is ASUS's firmware 0109 (SHA-256
    `c65c8a73ed1234289975c0fb0c1128c2d4daa397306754365319c75df72897f9`).
  - `tool`: the newest release of the community project X870E-LCD-Tool, from GitHub's public releases API without a
    token. Drafts are skipped, pre-releases are included. The hosts are `api.github.com`, `github.com`, and GitHub's
    download servers `objects.githubusercontent.com` and `release-assets.githubusercontent.com`. A release with nothing
    for this PC (Windows, today) fails with `no_asset`.
    - On Linux x86_64 Candela takes the patcher on its own, `x870e-lcd-patcher` (the package's program, byte for byte),
      when GitHub lists a SHA-256 for it. If the hash matches and the file is a Linux x86_64 program, it is saved
      unchanged except that it is made runnable. Otherwise it is deleted.
    - Else Candela takes the package for this PC, `x870e-lcd-tools-<os>-<arch>-*.tar.gz` (or `.zip`). It is saved
      unchanged if its SHA-256 is the one in the `.sha256` file published with it. GitHub's own digest must agree, and
      stands in when there is no such file.
  - `patched_0109` (Windows): the streaming firmware made on this PC. On Linux and macOS Candela doesn't run the patcher
    (see `tool` above).
    - The community's patcher is `x870e-lcd-patcher.exe` of X870E-LCD-Tool (GPL-3.0), built unchanged from a pinned
      commit and shipped beside `candela.exe` as a separate program. If it isn't there, or its SHA-256 isn't that of the
      one this build was made with, the job fails with `no_patcher` at once, before anything is downloaded.
    - Next, Candela needs ASUS's 0109. It takes the copy saved before if that still has the stock SHA-256, and otherwise
      downloads it as for `asus_0109`, from the same host.
    - The patcher runs on a copy of it in a new folder inside the downloads folder (`patching`), as
      `x870e-lcd-patcher patch ALDR4-S7R7-0109.bin --output ALDR4-S7R7-patched-0109.bin`, without a console window and
      for at most 60 s. Exit 0 is success, 1 a refusal or a file error, 2 a usage error. When Windows says another
      program holds the file, exit 1 is retried once after 2 s. Any failure is `patcher`.
    - The output must then have the pinned SHA-256 `6b7311dd6bd1a93ef5a6dc6aeb6a1e3eded260316699782b797dc4f461e4483b`
      and pass the image check (`verifying`, or `mismatch` if it doesn't). It is saved as `ALDR4-S7R7-patched-0109.bin`,
      and the run's folder is deleted.
    - Nothing is sent to the panel. The flash is a separate, confirmed `POST /api/lcd/firmware/flash`.
- `POST /api/lcd/firmware/downloads/open` opens the downloads folder in this PC's file manager (409 before anything was
  downloaded). While the service has administrator rights, Explorer opens the folder, so the file manager runs with the
  user's normal rights. If that fails, the 500's `error` names the folder.

## Readings

Screens that report values publish them as signals: `aio.coolant_temp` (°C), `aio.pump_rpm` and `aio.fan_rpm` (RPM).
They are listed in the `GET /api/signals` catalog while they exist and disappear when the screen stops.

## Dashboard windows

A dashboard window is a screen that is a window on a monitor, for example on a small second display, a panel in the
case's side or any other monitor. It is listed in `/api/lcds` like the other screens, with `source` `window` and an id
such as `window:1`, and its dashboard is chosen and edited the same way.

Candela draws it only while a window shows it. That can be the Candela app's full-screen window on Windows or the web
interface's page `#/screen/<id>` in any browser. The window fetches `GET /api/lcds/{id}/preview` with `If-None-Match`,
at the screen's frame rate or at least twice a second. When nobody has asked for 4 seconds, the screen's thread sleeps
until the next request wakes it. That request waits up to half a second for a freshly drawn picture instead of answering
with the old one. The pictures are JPEGs of quality 90 without halved colours, because they are shown big.

`GET /api/lcd/windows` lists them:

```json
{ "windows": [ { "id": "window:1", "name": "Side panel", "width": 1920, "height": 480 } ],
  "limits": { "max_windows": 8, "min_side": 64, "max_side": 7680, "max_pixels": 4096000,
              "max_name": 60 } }
```

`width` and `height` are the picture's size in pixels. Each side is `min_side` to `max_side`, and the whole picture has
at most `max_pixels` (2560 × 1600). For a bigger monitor, choose a smaller size of the same shape, and the window
stretches the picture. When the Candela app shows the window on a monitor, it sets the size to the monitor's, or to the
largest allowed of its shape.

The routes that change windows are for this PC only (403 from other computers):

- `POST /api/lcd/windows` with `{"name": "Side panel", "width": 1920, "height": 480}` makes a window and answers 201
  with it. Without `name` it is called "Dashboard window". It shows a dashboard from the start.
- `PATCH /api/lcd/windows/{id}` changes any of `name`, `width` and `height` and answers with the window. Its screen is
  opened again in the new size, with its dashboard and other settings.
- `DELETE /api/lcd/windows/{id}` removes the window with its settings (`{"ok": true}`). Its number is given to the next
  new window, which starts with the default settings.

Errors are 400 for a wrong field or value (the message says which), 404 for an unknown id, and 409 when there are
`max_windows` already.
