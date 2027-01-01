# Settings and the whole setup

The settings of the service, the file they are in, and moving everything to another PC.

## Settings

`GET /api/settings`

```json
{
  "bind": "127.0.0.1:7733", "tailscale": false, "fps": 60, "brightness": 1.0, "profile_fade_ms": 400, "demo": false, "hid": true,
  "experimental_drivers": false, "openrgb": [ { "host": "127.0.0.1", "port": 6742, "enabled": true } ],
  "sensors": { "hwmon": true, "nvml": true, "gpu_counters": true, "system": true, "drives": true,
               "network": true, "pawnio_cpu": true,
               "hwinfo": true, "lhm_url": null, "wireview": true, "wireview_port": null,
               "asus_power": true },
  "games": { "war_thunder": { "enabled": true, "url": "http://127.0.0.1:8111", "player_name": null,
                               "find_name_in_logs": false, "game_logs": null, "overspeed_warning": 0.95,
                               "overg_warning": 0.9 },
             "adapters": true, "auto_profiles": [], "chroma": { "enabled": false, "blocked": [] },
             "logitech": { "enabled": false }, "corsair": { "enabled": false }, "lightfx": { "enabled": false },
             "lighting": { "order": ["razer", "corsair", "logitech", "lightfx"] },
             "companions": [] },
  "screen": { "enabled": true, "max_fps": 30 }, "startup": { "open_window": false, "delay_s": 0 },
  "optional_modules": [],
  "smbus": { "pawnio_module_dir": null, "sleep_mode": "short_busy", "trusted_ene_versions": [] },
  "hold_in_games": false,
  "developer": { "debug_log": false, "console": false, "show_update_rates": false },
  "developer_status": { "level_from_env": false, "console_available": true, "in_terminal": false,
                        "console_open": false, "log_file": "C:\\Users\\…\\candela.log" },
  "effective": { "bind": "...", "fps": 60, "demo": true, "hid": true, "experimental_drivers": false, "openrgb": [] },
  "config_path": "..."
}
```

`effective` includes command-line overrides, which are never saved. Some settings have routes of their own and aren't
here: sound (`/api/audio`), the on-screen display (`/api/osd`), GPU tuning (`/api/gpu`), idle lighting (`/api/idle`),
fan safety (`/api/fans/safety`), thresholds (`/api/thresholds`), the pairing code (`/api/pairing`), hotkeys
(`/api/hotkeys`), temperatures in the tray (`/api/tray`), Home Assistant (`/api/mqtt`), and `updates` (see
[Updates](system.md#updates)).

### Changing settings

`PATCH /api/settings` (this PC only) takes any subset of `bind`, `tailscale`, `fps`, `brightness`, `profile_fade_ms`,
`demo`, `hid`, `experimental_drivers`, `openrgb`, `sensors`, `games`, `screen`, `smbus`, `hold_in_games`, `startup`,
`updates` and `developer`. It returns `{"ok": true, "notes": [...], "restart_required": false}`.

Device-related changes trigger a rescan, and sensor and game changes restart those threads. A `games` change starts
again only the integrations whose definition changed. A new `bind` address needs a restart. `tailscale` (see [Network
access](README.md#network-access)) doesn't: the answer comes once the service listens there, or no longer does.

- `profile_fade_ms`: how long a profile switch crossfades (see [Profiles](profiles.md)), 400 by default. 0 switches at
  once, and more than 10 000 counts as 10 000.
- `hold_in_games` (default off): the lighting of graphics cards, RAM and other devices on the SMBus (see `game_hold` in
  Status) holds still while a game runs. Those devices get no frames, keep their last colours and see no traffic. That
  is for PCs where this traffic stalls a game's frames. A change applies within a second.
  - A game runs when an integration says its game runs (`GET /api/games`).
  - It also counts when the program of a game in the library (`GET /api/games/catalog`) or of an auto-profile rule runs.
    This goes by the names in the process list, and no process is opened. A rule counts only while it is on, switches to
    a profile and its `game` isn't `false`, and never for a program known to be no game (`kind` `app` in
    `GET /api/programs`).
  - On Windows it also counts when the window in front fills its monitor (fullscreen or borderless; a maximised window
    with a title bar doesn't) and its program may
    be a game. Browsers, video players, chat, remote desktops, office programs, wallpapers, Windows' own programs and
    those of Steam's that are no games count only from an installed game's folder.
  - The hold starts 3 s after a game appears, so a profile an auto-profile rule switches to shows first. It ends 5 s
    after the last sign of the game.
  - A device whose last frame was almost black (no channel of 24 or more) gets frames for up to 4 s more, until a bright
    one, which it keeps.
  - Any change to what the lighting draws during a game shows on those devices for the crossfade and 1 s, then they hold
    again. That can be a profile switch, a scene edit, the brightness, a device's setting, an identify flash, or the
    screen dimming and back. While the lighting is dimmed (screen off, PC locked) nothing holds.
  - Reactions and game values don't show on held devices.
- `openrgb`: each server once. A server counts as listed twice when the port is the same, and the host too apart from
  case and spaces. That gives 400 `the OpenRGB server 127.0.0.1:6742 is listed twice`, since its devices would be opened
  twice. A configuration file that lists a server twice is read with it once, where it first was, and it is used if any
  of its entries was. `effective.openrgb` lists each server once too, also when the command line names one of the file's
  again.
- `fps` (kept within 1 to 240) and `brightness` (0 to 1) must be finite numbers: `1e39` gives 400 `fps is out of range`.
- A section that isn't an object (`"games": 5`) gives 400 `games must be an object of the settings to change`. A number
  that a field inside a section can't hold gives 400 `<section>.<path>: … is out of range`.
- `sensors.gpu_counters` (Windows, default on): the `Windows GPU counters` source for AMD and Intel graphics cards, and
  the `AMD ADL` source for AMD cards' hot spot and memory temperatures (see [Hardware monitor](sensors.md)).
- `sensors.drives` and `sensors.network` (default on): the `Drives` and the `Network` source (see [Hardware
  monitor](sensors.md)).
- `games.war_thunder.find_name_in_logs` (default off): read your name from War Thunder's own log files when
  `player_name` is empty (see [War Thunder](games.md#war-thunder-built-in)).
- `games.war_thunder.overspeed_warning` (0.5 to 1, default 0.95; else 400): where the overspeed warning starts, as a
  fraction of the aircraft's nearer speed limit (see [War Thunder](games.md#war-thunder-built-in)).
- `games.war_thunder.overg_warning` (0.5 to 1, default 0.9; else 400): where the over-G warning starts, as a fraction of
  the G the aircraft's wings take the way it pulls (see [War Thunder](games.md#war-thunder-built-in)).
- `startup` (merged like `sensors`), which `GET /api/status` has too, for the app:
  - `open_window` (default off): the Candela app opens its window when Windows starts it at sign-in, instead of staying
    in the tray.
  - `delay_s` (0 to 120, default 0; more gives 400): when Candela starts in the background within two minutes of signing
    in to Windows, it waits this long before looking for devices.
- `optional_modules` (read only): the optional modules installed (see [Modules](modules.md#modules)). The web interface
  shows their settings only then.
- `hid` switches all native drivers: USB HID devices and LCD screens, and the graphics-card and RAM drivers over
  SMBus/I²C.
- `modules` (present once decided) lists the installed modules. It is changed with `PUT /api/modules/{id}`, not here.
- `smbus`, whose changes trigger a rescan:
  - `pawnio_module_dir` is the folder holding PawnIO's `SmbusPIIX4.bin` (default: next to `candela.exe`).
  - `sleep_mode` is how PawnIO waits for the bus: `short_busy`, or `always_sleep` as OpenRGB does.
  - `trusted_ene_versions` lists graphics-card controller versions to drive although they are not on the known list. An
    unknown version is refused, and its name appears in the rescan notes.
  - `dram_lighting` has a switch for each family of memory sticks whose lighting Candela looks for, all off by default:
    `ene_ddr5`, `ene_ddr4`, `ene_ddr4_move` (needs `ene_ddr4`), `xtreem`, `kingston` (Kingston FURY with still colours
    only, and HyperX) and `corsair_ddr4`. `GET /api/modules` has them as `switches`, with what each covers and what can
    go wrong.
- `sensors`, `games`, `screen` and `smbus` are merged into the current values (JSON merge patch, RFC 7386). Send only
  the fields you change, for example `{"games": {"war_thunder": {"player_name": "me"}}}`. `null` restores a field's
  default. Lists (`openrgb`, `games.auto_profiles`, `games.companions`, `pause_devices`) are replaced as a whole. Other
  computers get a rule of `games.auto_profiles` without its private conditions, see [Profiles](profiles.md).
- `sensors.pawnio_cpu` (Windows): the `CPU (PawnIO)` source reads the CPU temperature through PawnIO. Its readings are
  `pawnio/cpu/tctl`, `pawnio/cpu/tdie` (only Ryzen 1600X/1700X/1800X/2700X and Threadripper 1000/2000),
  `pawnio/cpu/tccd<n>` per reporting CCD, and `pawnio/cpu/package` on Intel. Without PawnIO, administrator rights or the
  module file it has `ok: false` and the reason in `error`. For `cpu.temp` it ranks before HWiNFO and
  LibreHardwareMonitor.
- `sensors.asus_power` (default on): the `ASUS Power Detector+` source for ROG Astral cards (see [Hardware
  monitor](sensors.md)). It also needs experimental drivers on. Turning those on or off restarts the sensors.
- `developer` takes effect at once:
  - `debug_log` logs Candela's own crates at debug level. If the `RUST_LOG` environment variable is set, that decides
    instead (`developer_status.level_from_env`).
  - `console` opens a window that shows the log live. It exists on Windows when Candela runs without a terminal
    (`developer_status.console_available`). The window is a process of its own (`candela --log-window`), so closing it
    only sets `console` back to false (`developer_status.console_open` follows) and leaves Candela running.
  - `show_update_rates` lists each device's update rate with its part in `GET /api/sensors` (the Monitor page).
- Some changes inside `games` leave the game integrations (and script adapters) running. A change to
  `games.auto_profiles` alone only re-checks the rules. One to `games.chroma`, `games.logitech`, `games.lightfx`,
  `games.corsair`, `games.steelseries`, `games.asus` or `games.lighting` alone starts or stops what those sources need.
  One to `games.companions` counts from the next look.
- `screen.max_fps` is clamped to 1..60. `screen.enabled: false` stops capture. Screen-ambience layers then hold their
  colours and fade out.
- An invalid patch returns 400 and changes nothing. Examples are a bad `bind`, a section that doesn't parse, or an
  auto-profile rule with neither a `process` nor a `time`.

## The configuration file

The file is `config.json` in `%APPDATA%\candela\` on Windows and in `~/.config/candela/` on Linux, or the one given with
`--config`. It carries `"version": 7`. Old files always load, and are brought up to date when read:

- version 1 gets the optional modules it uses (see [Modules](modules.md#modules))
- versions 1 to 3 get, once, the default alerts that came since and the on-screen display's notifications layer
- versions 1 to 4 get their hotkeys as a list
- versions 1 to 5 get that notifications layer in a free corner, where it lay over something and nobody had moved it
- versions 1 to 6 get `hold_in_games` off

How the file is read and written, and what it holds:

- **Parts this version can't read** don't stop Candela. That can be an effect a newer version added, a number out of
  range, or a value written by mistake. Such parts are set aside under `"unreadable"` and the rest loads. Each has its
  place, its value, why, and for settings what was used instead. Every time the file is read they are put back where
  they were, so a version that reads them gets them back. A setting changed since isn't overwritten. `GET /api/status`
  counts them (`config.unreadable`).
- **A file that isn't JSON at all** is moved to `config.broken-<date>-<time>.json`. Candela then starts from
  `config.json.bak`, the last file that loaded cleanly (kept at each clean start), else from defaults.
  `config.recovered` in `GET /api/status` says which. Deleting `config.json` still starts from defaults.
- A file that a newer version of Candela wrote is first copied to `config.v<format>.json`, or to
  `config.v<format>-2.json` and so on if there is one already.
- **Saving.** Changes are written about 300 ms after the first of them, on a thread of their own. They go to a temporary
  file that is flushed to disk before it replaces the old one (on Linux the folder is flushed too). Temporary files a
  crash left behind are removed at the next start, once 10 minutes old. A save that fails is logged, shown in
  `GET /api/status` (`config.save_error`) and sent to the web interface (see [Live updates](README.md#live-updates)).
  The next good save clears it.
- **What it holds**, besides the settings above:
  - `devices`, per device: `name`, `enabled`, `placement`, `parts` with `ring` and `link`, `link`, `pump_placed` (the
    pump head was put on a CPU socket once), `headers_with_board` (header items put back with their motherboard, see
    [Headers](device-placement.md#headers)), `zone_sizes`, `calibration`, `output`, `reactions`, `options`, `setup`, and
    `sleep`, the look while the PC sleeps or is off (left out while it is `keep`)
  - `twins`: the ids two devices with one serial number were told apart by, their USB port added, so that each keeps
    its id at the next start whatever order the system lists them in ([Devices](devices.md)); left out while empty
  - `lcds`, `profiles` and `active_profile`, `profile_fade_ms`, `modules`, `tray_icon`
  - `network_lights` ([Lights on the network](network-lights.md)), `dashboards` ([Home dashboards](home-dashboards.md)),
    `lighting_library` ([Saved looks and own palettes](effects.md#saved-looks-and-own-palettes)) and `appearance`
    ([Appearance](themes.md#appearance))
  - `window_screens` ([Dashboard windows](lcd-screens.md#dashboard-windows)), `screen_themes` and `screen_layouts`
    ([Themes and My layouts](lcd-layouts.md#themes-and-my-layouts)), `screen_picks` ([Screen of a
    device](device-setup.md#screen-of-a-device)), and `lcd_patched_firmware`, the panels that carry the patched firmware
    ([Panel firmware](lcd-screens.md#panel-firmware-the-x870e-extremes-panel-only))
  - `profile_settings`, what a profile sets besides its lighting ([Fans and graphics
    cards](profiles.md#fans-and-graphics-cards))
  - `pack_key` and `pack_makers` ([Packs](packs.md#the-signature))
  - `fans` and `fan_curves` ([Fan control](fans.md)), `fan_safety` (Fan control, Safety), `fan_measured` ([The fan test
    run](fan-test.md#the-fan-test-run)), `thresholds` ([Signals](signals.md#signals)), `idle` ([Idle lighting, sleep and
    signing out](system.md#idle-lighting-sleep-and-signing-out))
  - `audio` ([Sound and the song playing](sound.md)), `wavelink` ([Elgato Wave Link](wave-link.md)), `micfx` and
    `micfx_outputs` (Audio effects: each microphone's and each output's, by its id), and `micfx_saved` ([Saved
    presets](audio-effects.md#saved-presets))
  - `mixes` (Audio mixes): the microphone the stream mix goes out of, by its id and name, and the channels. Left out
    while there is neither.
  - `audio_apps` (Programs, ChatMix and game profiles): `programs` by program file with `output`, `output_name` and
    `tag`, `chatmix` with `enabled`, `value`, `dial` and `quiet_music` (`enabled`, `level`), and `game_profiles` with
    `enabled`, `rows` and `everything_else`. Left out while all are as by default.
  - `sensor_parts` ([Parts](sensors.md#parts)), `graphics_cards` ([Graphics cards](sensors.md#graphics-cards)),
    `gpu_board_sensors` ([Naming a board's sensors](gpu.md#naming-a-boards-sensors)) and `history` ([Sensor
    history](sensor-history.md))
  - `osd` ([On-screen display](on-screen-display.md)), `gpu` ([GPU tuning](gpu.md)), `calculated_sensors` (Hardware
    monitor, Calculated sensors), `alerts` ([Alerts](alerts.md)), `pairing_code` ([Network
    access](README.md#network-access))
  - `hotkeys` and `hotkey_note` ([Hotkeys](quick-control.md#hotkeys)), `tray_temps` and `lighting_restore` ([Quick
    control](quick-control.md#quick-control)), `keyboard` (Keyboard layouts: `layouts`), `mqtt` (Home Assistant),
    `updates` ([Updates](system.md#updates))
  - `vendor_autostart`, the other lighting programs kept from starting with Windows or kept stopped, by name:
    `keep_off`, `services`, what each entry Candela changed was before (`changed`), the shared parts the user picked
    (`include`), and `keep_stopped`. Left out while there are none.

New fields have defaults, so a file from an older version loads as it is. `games.war_thunder.find_name_in_logs` takes
the place of `find_player_name` (no longer read), auto-profile rules take an optional `time`, and `updates.channel` is
set from an older file's `prerelease`.

## Whole setup

Settings › General › Backup puts everything set up in Candela into one file, to move it to another PC or keep it. The
backups made before imports and updates are there too. Every route here is for this PC only (403 to paired computers).
Bodies are limited to 101 MB (413 beyond).

### The file

`Candela-setup-2026-12-20.candela-setup` (`application/zip`) holds `manifest.json`, `config.json` and the files kept
beside the configuration:

- `config.json` is the configuration without this PC's fields: `bind`, `tailscale`, `updates.repo`,
  `lcd_patched_firmware`, `smbus.pawnio_module_dir`, `mqtt.node_id`, `games.companions`, `alerts_offered`,
  `vendor_autostart`, `fan_measured` and `twins`.
- Those files are in `themes/`, `adapters/`, `components/`, `devices/` (device rules), `sounds/` (part `sensors`, with
  the alerts) and `pictures/`. Each picture may have up to 16 MB, and all together 64 MB, the oldest first. The rest is
  listed in `left_out`. A component, device rule or adapter file put in by hand under a name a setup file can't hold
  (`Front fans (2).json`) goes in as `<its id>.json`. What can't go in (another file has its id, a script adapter's
  program) is listed in `left_out`.
- Not in it are logs, the sensor history's data, captures, GPU test and tuning results, downloads, the audio plugin's
  files, the copies of what a keyboard's keys did (`keyboards/`), manufacturers' packages (`makers/`), the War Thunder
  files `war-thunder-limits.json` and `war-thunder-phrases.json`, and the backups.

Secrets are left out unless asked for: `pairing_code`, `pack_key`, `mqtt.password`, network lights' `token` and Hue
`client_key` (left `""`), and the game adapters' push tokens. `manifest.json`:

```js
{ "kind": "candela-setup", "format": 1, "candela": "0.2.0",
  "made": "2026-12-20 14:03:01", "made_s": 1797771781, "pc": "GAMING-PC",
  "why": "export", "secrets": false,
  "secrets_left_out": ["the Home Assistant (MQTT) password", "the pairing of the network light Shapes"],
  "left_out": [ { "what": "the picture Big", "why": "it is larger than 16 MB", "part": "screens", "file": "pictures/p7.png" } ],
  "parts": [ { "id": "profiles", "title": "Profiles, with their fans, graphics cards and automatic switches", "bytes": 5321, "files": [] }, … ],
  "files": [ { "name": "config.json", "bytes": 48211, "sha256": "…" }, … ] }
```

`why` is `export`, `by_hand`, `before_import`, `before_restore` or `before_update` (with `update_to`). The parts, by id:
`profiles` (with `profile_settings` and the auto-profile rules), `lighting`, `devices`, `fans`, `sensors`, `screens`,
`audio`, `games`, `gpu`, `appearance`, `osd`, `connections` (OpenRGB servers, network lights, Home Assistant),
`settings` (start-up, updates, hotkeys, keyboard layouts, tray icon, developer, the pairing code).

- `GET /api/setup/export[?secrets=true]` downloads the file
  (`Content-Disposition: attachment; filename="Candela-setup-2026-12-20.candela-setup"`, `Cache-Control: no-store`).
  When it left something out, `X-Candela-Left-Out` says what: `[{"what", "why"}, …]` as JSON, percent-encoded, at most
  20 entries and then `{"more": n}`.
- `POST /api/setup/import/read` with a file as the body (any content type) reads it and changes nothing:

  ```js
  { "kind": "candela-setup", "format": 1, "candela": "0.2.0", "made": "2026-12-20 14:03:01",
    "made_s": 1797771781, "pc": "GAMING-PC", "why": "export", "update_to": null,
    "secrets": false, "secrets_left_out": [ … ], "migrated_from": null, "bytes": 81234,
    "parts": [ { "id": "profiles",
                 "holds": [ { "kind": "profile", "count": 3, "names": ["Default", "Night", "Game"] } ],
                 "here": [ { "kind": "profile", "count": 1, "names": ["Default"] } ],
                 "same": false, "bytes": 5321,
                 "absent": [ { "kind": "device", "id": "razer:…", "name": "Huntsman" } ],
                 "refused": null, "later": false, "unkept": true }, … ] }
  ```

  Each part has these fields:
  - `holds` and `here`: what the file holds and what this PC has, which is what applying replaces. Both are counts by
    kind with up to 8 names. A card's saved values are in `here` only for a backup, since a file's don't replace them.
  - `same`: both are alike.
  - `absent`: what the file names that this PC doesn't have (`device`, `fan_channel`, `screen`, `gpu`). It is kept for
    when they're there.
  - `pair_again`: network lights without their key, and `Home Assistant (MQTT)` when its password must be entered again.
  - `left_out`: what the file left out of the part.
  - `skipped`: files that won't be applied, with why (a script adapter).
  - `notes`: what applying it changes besides. An alert whose profile isn't there switches to none, which is never a
    refusal.
  - `refused`: why the part can't be applied, or `null` when it can.
  - `later`: whether it leaves something for the next start.
  - `unkept`: whether it brings something that counts in full only once it is kept here (below).
  - `held`: for a file that isn't this PC's backup, what of the part stays as it is here although the file has it
    otherwise: `{"what": "home_assistant" | "memory_lighting" | "microphones"}` (below).
  - `asks_untested` (part `devices` only): the file has untested drivers on and this PC off.
  - `addresses`: every address the part reaches beyond this PC, or might: `{"kind", "name", "address"}` with `kind`
    `home_assistant`, `openrgb`, `light`, `war_thunder` or `adapter`. For a game `address` says what it reaches, in
    the words of the games' own import.

  `migrated_from` is the configuration format an older Candela wrote. It is read as `config.json` would be.
- `POST /api/setup/import?parts=profiles,fans[&untested=true]` with the same file applies those parts:
  `{"ok": true, "result": {"backup": {…}, "applied": ["profiles", "fans"], "refused": {"sensors": "alerts: …"}, "skipped": [ … ], "later": ["settings"], "unkept": ["profiles", "fans"], "start_stays_off": false, "notes": [ … ]}}`.
  409 while another import or restore runs.

  The current setup is backed up first (`backup`, as in the list below). When that fails, nothing changes (500). This
  PC's files that the file doesn't have are removed only when that backup holds them and would bring them back: what it
  left out (a picture over the limits), a script adapter (which no import writes) and what the file holds that its
  checks refused stay. A part
  that fails its checks is refused alone, and the rest is applied. Running things follow at once, as when the settings
  change on their own pages. A running device whose setup or LED count the file doesn't have is opened again once, after
  the other changes, since only opening it takes those back. `later` names the parts that wait for the next start (start-up settings, the tray icon
  turned off, graphics cards' saved values).

  Secrets the file doesn't carry stay as they are, but only for the same destination. This PC's broker password stays
  when the file names the same broker, and a light's key for the same light at the same address (else `pair_again` names
  it). The pairing code, `pack_key` and `pack_makers` (see [Packs](packs.md#the-signature)) are never taken from an
  uploaded file, only from a restored backup.

  Fans and graphics cards are not taken at the file's word. It may come from a PC that is cooled differently, and nobody
  is asked about each value. `unkept` names the parts that brought something this PC has to keep first:
  - **Graphics cards**: `gpu.saved` (what "Apply at start" and "Apply again after sleep" write) stays this PC's. Values
    of the file that differ come in as a preset of the card, `"Imported"` (`"Imported 2"`, …) with `kept: false`, unless
    one of its presets has them already. Presets from the file have `kept: false` too. The switches come in as they are
    and act on what is applied and kept here.
  - **Fans** (parts `fans`, `profiles`, and `sensors` for a calculated sensor a curve follows): channels run carefully
    when this PC didn't have their settings, curves or profiles' settings. That lasts until
    `POST /api/fans/imported/keep` (see [Settings from a file](fans.md#settings-from-a-file)).
  - **Devices**: a port this PC has as a pump (`…_drives: "Pump"`) stays one, and `…_may_stop` isn't turned on.

  A file that isn't this PC's backup doesn't decide either what this PC switches on for itself: `mqtt.enabled` and
  `mqtt.control` stay this PC's (and a link that is on here goes off when the file names another broker), so do
  `smbus` (memory lighting), `audio.enabled` and `audio.layer_inputs`, and `audio.sources` takes only the input devices
  this PC listens to already. Alerts with a `power` action come in switched off, unless this PC
  has the same one on, and a note names them. `experimental_drivers` comes from the file only with `untested=true`.

  Alerts and calculated sensors that fail their own check are left out with a note; the rest of the part comes in.

  A restored backup of this PC comes back as it was. `start_stays_off` says that "Apply at start" or "Apply again after
  sleep" is on in the file or backup and stays off, since the start guard switched them off ([gpu.md](gpu.md)). Only the
  user turns them on again.
- `GET /api/setup/backups` lists the backups, newest first:
  `{"backups": [ { "name": "Candela-setup-2026-12-20-140301-before-import.candela-setup", "bytes": 81234, "made": "2026-12-20 14:03:01", "made_s": 1797771781, "why": "before_import", "update_to": null, "candela": "0.2.0", "secrets": true }, … ], "keep": 10, "max_bytes": 268435456, "folder": "…\\candela\\backups"}`.
  500 with the reason when the folder can't be read (a link in its place, while Candela runs with administrator rights).
- `POST /api/setup/backups` backs up now: `{"ok": true, "backup": {…}}`.
- `GET /api/setup/backups/{name}` downloads a backup, and `GET /api/setup/backups/{name}/read` reads it like an import.
- `POST /api/setup/backups/{name}/restore` with `{"parts": ["profiles", …]}` applies those parts like an import. A
  backup `before_restore` is made first.
- `DELETE /api/setup/backups/{name}` deletes a backup.

A name that isn't a backup's gives 404.

Backups live in `backups/` beside `config.json`. They always have the secrets and are written like the configuration
(owner only). One is made before every import and restore and before every update the service installs, and by hand. The
newest 10 are kept, at most 256 MB together. The newest is never deleted, nor is the one being restored (the next
oldest goes in its place).

| Status | When |
|---|---|
| 400 | not a setup file, or a damaged one (a file missing, larger than its limit, or not what the manifest says); a name outside the fixed set (`../x`, another folder, a leading dot, another extension); a newer setup format or configuration ("a newer version of Candela made this file…"); no parts, or one that isn't a part |
| 403 | from another computer |
| 404 | no such backup |
| 409 | another import or restore is under way |
| 413 | the body is over 101 MB |
