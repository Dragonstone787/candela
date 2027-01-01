# Profiles

- `GET /api/profiles` returns
  `{"active": "War Thunder", "selected": "Default", "auto": {"process": "aces.exe", "profile": "War Thunder", "pause_devices": [], "time": null}, "paused": [], "profiles": ["Default", "War Thunder"], "quick": null}`.
  - `active`: the profile running now. `GET /api/status` reports it as `active_profile`.
  - `selected`: the user's choice, which is active again once no auto-profile rule applies.
  - `auto`: the rule in effect (the first that applies), or `null`. It also has the rule's `fullscreen_game`,
    `microphone` (`false` when it doesn't wait for them) and `device` (or `null`; see Auto-profiles). While an alert
    switches the profile (see [Alerts](alerts.md)), `auto` is the alert's rule:
    `{"process": "", "profile": "Quiet", "pause_devices": [], "time": null, "alert": "Coolant too warm"}`.
  - `auto_index`: the place of `auto` in `games.auto_profiles` (0 for the first rule), or `null` (no rule, or an
    alert's).
  - `paused`: the devices that the rules that apply pause, all of them together.
  - `quick`: the quick lighting showing over the profile (see [Quick lighting](effects.md#quick-lighting) under
    Lighting), or `null`.
  - `summary`: what each profile sets, by name (below).

  When a rule waits for a full-screen game, the microphone or a device, other computers don't learn that. They get
  `"private": true` in place of those three fields. Otherwise a paired phone would see from `active` when the microphone
  is in use. The live status and `games.auto_profiles` of `GET /api/settings` do the same.

  The live status's `profile` carries the same fields without `profiles` and `summary`.

  With `summary` a page can show every profile from this one answer:
  `{"Night": {"layers": [{"name": "Warm", "effect": {"type": "solid", "color": "#ff8800"}}], "own_layers": [], "own_devices": 0, "reactions": 2, "fans": 3, "gpu": 1, "displays": 0}}`.
  - `layers`: the linked layers that are on, bottom first as in the scene, with their effects.
  - `own_layers`: the layers that are on in the devices and groups with effects of their own. `own_devices` is how many
    of those there are.
  - `reactions`: how many reactions the profile has.
  - `fans`: the fan channels it sets.
  - `gpu`: the graphics cards it gives a preset.
  - `displays`: the monitors it sets (see below).
- `GET /api/profiles/{name}` returns that profile's scene, including its per-device effects (`devices`). Which devices
  are linked is part of the profile, so duplicating, exporting and importing a profile carries that too. Device
  placements and parts are not part of profiles.
- `PUT /api/profiles/{name}` with a scene creates or replaces the profile. The scene is validated first, and applied
  immediately if this is the active profile. The body is the whole scene: unlike with `PUT /api/scene`, a body without
  `devices` means no per-device effects.
- `POST /api/profiles/{name}/activate` switches to the profile and makes it the selected one. If an auto-profile rule is
  in effect, the manual choice wins until that rule stops applying. Until then `auto` stays set, and its devices stay
  paused. A paired computer gets 403 when the switch changes fans, graphics cards, monitors or mice, which means that
  the profile running now and this one set them differently (see below).
- `DELETE /api/profiles/{name}` deletes the profile with its fan and GPU settings, unless it is the active or selected
  one. Because those settings go with it, this works from this PC only (403 otherwise). The alerts that switched to it
  switch to none, and `{"ok": true, "alerts": ["CPU too hot"]}` names them. Rules and hotkeys that switch to it stay,
  and do nothing until it is there again.
- `POST /api/profiles/{name}/rename` with `{"to": "Late night"}` renames the profile and answers
  `{"ok": true, "name": "Late night"}`. It also works from this PC only (403 otherwise), because the fan and GPU
  settings and the rules go with the profile.
  - The name is trimmed and must be 1 to 64 characters (400). The answer is 409 when another profile has the name, and
    404 for an unknown profile. The same name changes nothing, but another case is another name.
  - Everything that names the profile follows: its scene, its fan and GPU settings, the selected and the running
    profile, the automatic rules (`games.auto_profiles`) and the alerts that switch to it.
  - What is running goes on as it is. That covers the lighting, an alert that is on, and a rule in effect with a choice
    by hand over it. A GPU preset on a card isn't written again.
- `POST /api/profiles/{name}/duplicate` with `{"to": "Night 2"}` copies the profile and answers
  `{"ok": true, "name": "Night 2"}`, with the same checks of the name as a rename (400, 409, 404). The copy takes its
  fan, GPU, monitor and device settings as they are saved, so a device that isn't plugged in doesn't stop it. From a
  paired computer only the lighting is copied. Nothing that switches to the profile switches to the copy.

## Fans and graphics cards

A profile can also set fan channels, a GPU preset for each graphics card, [the monitors](#monitors) and [a mouse's
settings](#mouse-settings). It carries only what the user puts in it. These settings are saved as
`profile_settings.{name}` in the configuration, not in the scene. [Profile files](#profile-files) have the fans and
presets too, but not the monitors and mice.

- `GET /api/profiles/{name}/settings` returns
  `{"fans": {"virtual:hub": {"port1": {"mode": "fixed", "duty": 70}}}, "gpu": {"demo:gpu0": "oc"}, "displays": {}, "devices": {}, "active": true, "gpu_status": {…}, "display_status": {…}, "device_status": {…}}`,
  or 404 for an unknown profile. `active` says whether the profile runs now. `gpu_status` is the same as
  `profile_presets` in `GET /api/gpu`. `display_status` and `device_status` tell what the running profile did to the
  monitors and mice.
- `PUT /api/profiles/{name}/settings` takes any of `"fans"`, `"gpu"`, `"displays"` and `"devices"`. Each part given
  replaces the profile's part, and the answer is the same as for `GET`.
  - `fans` names channels by device id, then channel id. Each has `mode` and, as the mode needs, `preset`, `duty` or
    `curve` (a shared curve's id). No other fields are taken. They are checked like `PUT /api/fans/{device}/{channel}`:
    - 404 for a channel that isn't there. A channel the profile already has, unchanged, is kept even when its device is
      unplugged.
    - 400 for another field, a missing or unknown `mode`, a value out of range or an unknown curve.
    - 403 for a graphics card fan's speed without administrator rights.
  - `gpu` maps GPU ids to one of the card's presets (`presets` in `GET /api/gpu`), or to `default`: the card's defaults,
    as `POST /api/gpu/{id}/reset` writes them. Any other value is 400.
  - Only this PC may change them (403 from other computers), as with `PUT /api/fans/{device}/{channel}` and
    `PUT /api/gpu/{id}`. Other keys get 422.

While the profile runs, each channel it names runs with the profile's fields in place of the channel's own settings
(`fans.{device}.{channel}`):
- The channel's own settings aren't changed. Whatever the profile doesn't set also stays the channel's own: the sensor a
  preset follows, the response time, what happens on exit.
- `GET /api/fans` shows the profile's fields under the channel's `profile`.
- When a profile runs that doesn't name the channel, its own settings run again from the next control step.
- A shared curve that was deleted counts as not set, so the channel's own settings run.
- Switching fast writes nothing extra: each control step runs what is in force.

A graphics card the profile names gets the preset's values:
- They are written once the profile has run for 2 seconds. Switching back and forth faster writes nothing.
- They go through the same checks as `PUT /api/gpu/{id}` (`default` as a reset). There is no trial, though, and they
  aren't saved for "Apply at start".
- The values the card had before the first profile's preset are written back when a profile runs that names no preset
  for the card. That also happens when the service stops, the PC sleeps or the session ends.
- Values the user changes on the Performance page meanwhile stay. They aren't written back, and the same preset isn't
  written over them again. A profile with another preset for the card writes that preset's values.
- A profile's preset waits while a change on the Performance page waits to be kept, or while its write-back failed.
- After the PC went down with tuned values on a card (see the crash check under GPU tuning), profiles change no card
  until values are applied on the Performance page or the service starts again.
- A card that refuses a preset (no administrator rights, say) isn't tried again until the profile or the preset changes.
  A card that isn't there is tried again every 30 seconds.

## Monitors

A profile can turn HDR on or off on a monitor and set its refresh rate and its
[brightness](quick-control.md#the-monitors-brightness) (Windows).

`GET /api/displays` lists the monitors shown on now:

```json
{ "supported": true, "displays": [ { "id": "\\\\?\\DISPLAY#DELA0F8#5&1b2c3d4&0&UID4353#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
  "name": "AW3423DW", "width": 3440, "height": 1440, "hdr": false, "refresh": 165, "refresh_rates": [165, 120, 60] } ] }
```

- `id`: the monitor on its connector. It stays the same after a restart, and when other monitors come and go.
- `hdr`: whether HDR is on, or `null` where the monitor (or a policy) has none.
- `refresh`: the refresh rate in Hz. `refresh_rates`: those the monitor has at the resolution shown now.
- `supported`: `false` where monitors can't be set (not on Windows).

`displays` in `PUT /api/profiles/{name}/settings` maps ids to what the profile sets:
`{"<id>": {"hdr": true, "refresh": 120, "brightness": 80, "name": "AW3423DW"}}`. `hdr`, `refresh` and `brightness` (in
percent) are each optional, and a monitor with none of them isn't kept. `name` is shown while the monitor isn't
connected. A refresh rate outside 2 to 1000 Hz, a brightness above 100, a wrong id or more than 16 monitors get 400.

- The settings are applied once the profile has run for 2 seconds, HDR first and the brightness last. A profile that a
  rule for a program starts sets them at once, since some games look for HDR only as they start. A brightness that
  a profile set goes back before HDR changes, because a monitor may keep one brightness with HDR and another without.
- A monitor that doesn't answer for its brightness is asked three times, 15 seconds apart. After that it isn't asked
  again until the profile or its settings change or the monitor comes back. While Windows has the screens off, no
  monitor is asked, and the brightness is set once they are on.
- A refresh rate must be one Windows lists for the resolution shown now. Candela first asks Windows whether it can be
  set. Nothing is saved in Windows: signing in again brings back the user's own rate, and a profile that still runs sets
  its rate again.
- When a profile runs that doesn't set the monitor, the monitor gets back what it had before the first profile that did.
  That also happens when the service stops.
- What the user or a game changes meanwhile stays.
- What a monitor had before is first written to `displays-journal.json` next to the settings, so it goes back after a
  crash. When the PC shuts down or the user signs out, the monitors stay as they are and go back at the next start. A
  monitor that isn't connected when the profile ends gets its values back when it is there again.
- `display_status` has, by id, a `state`: `applied`, `changed` (by the user or a game since), `not_connected` (looked
  for every 15 seconds) or `failed`. The reason for `failed` is in `error`, and Candela doesn't try again until the
  profile or its settings change.
- Paired computers can't switch to a profile that sets the monitors differently, as with fans and graphics cards.

## Mouse settings

A profile can set options that a device keeps itself, if its driver can set them just for now. Those have `for_now` in
[`options`](devices.md). Today these are the DPI stages, the polling rate and motion sync of the ROG Harpe II mice.

`devices` in `PUT /api/profiles/{name}/settings` maps device ids to option values:
`{"asus_rog_mouse:…": {"dpi_1": 1600, "polling_rate": "1000 Hz"}}`. Values come back as the option writes them (a number
moved to the nearest step). An option a profile can't set or a value that doesn't fit gets 400, and an unknown device 404.
What the profile already has, unchanged, is kept while the device isn't there.

- The values are set once the profile has run for 2 seconds, and never saved on the device.
- The device's own values come back when a profile runs that doesn't set them, when the device is paused, turned off or
  handed back, and when the service stops. They are written to `devices-journal.json` next to the settings before
  anything is set, so they come back after a crash too.
- What another program changes on the device meanwhile stays, now and when the profile ends.
- `PATCH /api/devices/{id}` of an option the device keeps (`on_device`) first puts the device's own values back, because
  the device saves everything it has at that moment. Then it saves the change, and sets the profile's other values
  again. The value just changed stays in force until the profile starts again. If the own values can't be put back, the
  request fails and nothing is saved.
- A wireless mouse that slept or was off gets the values again when it is back. One that doesn't answer is tried every
  15 seconds.
- A mouse has one id on its cable and another through its receiver. Values set for one count for both once the service
  has seen both (`itself` in `GET /api/devices`).
- `device_status` has, by id, a `state`: `applied`, `waiting` (not tried yet), `changed` (the options in `changed` keep
  the user's value), `not_answering`, `not_connected`, `paused`, `off` or `failed`, with the reason in `error`.
- Paired computers can't switch to a profile that sets them differently.

## Crossfade

Switching profiles, by `activate` or by an auto-profile rule, crossfades from the old scene to the new one. The time is
`profile_fade_ms` (a setting, 400 by default; 0 switches at once). The old scene keeps running while it fades out,
blended in linear light with an S-curve. A switch in the middle of a fade fades out from what shows at that moment.

There is no fade at the service's start or when the scene is the same. Edits stay immediate too: `PUT /api/scene`,
device and group scenes, and `PUT` of the running profile.

## Profile files

`GET /api/profiles/{name}/export` downloads a profile as a file
(`Content-Disposition: attachment; filename="Night.candela-profile.json"`, with a `filename*` for names outside ASCII).
An unknown profile gets 404. Format 2 holds the whole profile:

- the scene
- what the profile sets besides the lighting (`fans` and `gpu`, as `GET /api/profiles/{name}/settings` gives them)
- the shared fan curves those channels follow
- the auto-profile rules that switch to the profile
- names for the ids, so a person can read the file

A file is meant to be passed on, so a USB device is named without its serial number or port:
`driver:vid:pid:#<hash>`. An import puts back the id of the device on this PC with that hash. Files from older
versions, with the whole ids, still import.

`holds` says all that in words:

```js
{ "kind": "candela-profile", "format": 2, "exported_by": "Candela 0.2.0", "name": "Night",
  "holds": ["lighting: 3 layers", "fan settings for 1 channel",
            "1 shared fan curve those channels follow", "a GPU preset for 1 graphics card",
            "1 auto-profile rule that switches to it"],
  "scene": { "layers": [ … ], "reactions": [ … ], "devices": { … } },
  "fans": { "corsair_commander_pro:1b1c:0c10:#3f2a…": { "fan1": { "mode": "curve", "curve": "c1" } } },
  "fan_curves": [ { "id": "c1", "name": "Quiet", "sensors": ["cpu.temp"], "points": [[40, 20], [80, 90]], … } ],
  "gpu": { "nvidia:0": "oc" },
  "auto_profiles": [ { "enabled": true, "process": "game.exe", "profile": "Night", "pause_devices": [] } ],
  "names": { "devices": { "corsair_commander_pro:1b1c:0c10:#3f2a…": "Commander Pro" }, "gpu_presets": { "nvidia:0/oc": "Overclock" } } }
```

`POST /api/profiles/import` takes such a file as its body (up to 1 MiB). Add `"replace": true` to overwrite a profile of
that name, or change `name` to import it under another. An import over the running profile takes effect at once (its
fans and GPU preset too). Format 1 files (the scene only) still import, and leave the profile's other settings as they
are. From this PC, a format 2 file also brings:

- Fan channels. One this PC doesn't have is kept for when it's there (like a scene's devices) and named in `absent`. One
  it has is checked like a change on the Fan control page. If it doesn't fit, it is left out and listed in `skipped`
  with the reason.
- The shared curves that the channels follow (those in a channel's `curves` too). If this PC has the same curve as in
  the file, that one is used. Otherwise the file's curve is added. When this PC has another curve with that id, the new
  one gets a new id and the channels follow it. Past 32 curves a curve is left out, together with the channels that
  follow it.
- GPU presets. A preset in the file is a link to one saved on this PC, as the file carries no tuning values. It applies
  when this PC's card has that preset, or for `"default"`. Otherwise it is named in `absent` as not applied.
- Rules, unless the same rule is there already. They switch to the profile under its name in the file. Rules with a
  condition older versions don't know (`fullscreen_game`, `microphone`, `device`) are in `newer_auto_profiles`, so that
  such a version takes the file without them. The field is left out when there are none. A file exported on another
  computer has none of those rules (see `private` above), and `holds` says so.

From a paired computer only the scene comes in, because fans, graphics cards and rules change only from this PC.
`skipped` says so (`{"what": "fans", …}`). The answer:

```json
{ "ok": true, "name": "Night", "replaced": false, "format": 2,
  "took": { "lighting": true, "fan_channels": 2, "fan_curves": 1, "gpu": 1, "auto_rules": 1 },
  "absent": [ { "kind": "fan_channel", "id": "corsair-commander-pro:…/fan1", "name": "Commander Pro" },
              { "kind": "gpu_preset", "id": "nvidia:0", "name": "Overclock" },
              { "kind": "device", "id": "razer:…", "name": "" } ],
  "skipped": [ { "what": "fan_channel", "id": "virtual:hub/port2", "why": "…" } ] }
```

`took.fans_unkept` (`true`, else left out) means that fan settings came in that this PC didn't have. They run carefully
until they are kept (see [Settings from a file](fans.md#settings-from-a-file)).

The kinds in `absent` are `device` (lighting kept for it), `fan_channel` (kept) and `gpu_preset` (not applied). Those in
`skipped` are `fans` (from a paired computer), `fan_channel` and `fan_curve`.

| Status | When |
|---|---|
| 400 | `kind` isn't `candela-profile`; `format` is missing or newer than 2 ("a newer version of Candela made this file…"); `name` isn't 1 to 64 characters; `replace` isn't `true` or `false`; no `scene`; a number out of range (`scene: layers[0]…`); a scene over the size limits (`scene: too many layers: 65 (at most 64)`, see [Scene](scene.md)); a layer that doesn't build; a malformed part of format 2 (`fans: dev/ch: mode is missing`, `fan_curves: "Quiet": …`, more than 32 curves or 64 rules, `auto_profiles: …`) |
| 422 | a scene or part of the wrong shape (`scene: layers: …`, `fans: …`) |
| 409 | a profile of that name exists and `replace` isn't `true`: `a profile named "Night" exists: send "replace": true to replace it` |
| 413 | the body is over 1 MiB |

The import is the POST method of `/api/profiles/{name}`, so a profile named "import" still works with GET, PUT and
DELETE. POST on any other name gets 405. Components and device rules aren't in the file, because they describe hardware.
A whole setup moves with Settings › General › Backup (see [Whole setup](settings.md#whole-setup)).

## Lighting from other programs

Candela can read the profiles that other RGB programs saved and save them as new Candela profiles. It looks in these
places:

- OpenRGB's configuration folder: its JSON profiles, `.orp` files, old `.orp.bak` copies only where no JSON has the
  name, and the Effects Plugin's old sets
- on Windows, G HUB's `LGHUB` folder: `settings.db` with its `-wal` log, both read into memory, so SQLite never opens
  the live file
- on Windows, iCUE's `CUE5`, `CUE4` and `CUE` profile folders
- on Windows, Armoury Crate's `LightingService` folder: `LastProfile.xml` and `script\LastScript.xml`
- anywhere, a `folder` (or file) named in the request, which also finds iCUE exports (`.cueprofile`) and Razer Synapse 3
  exports (`.ChromaEffects`)

The other programs' files are only read. The programs are never started, stopped or asked anything. Both requests work
from this PC only (403 otherwise).

- `GET /api/lighting/import` (`?folder=` adds one more folder or file) returns
  `{"searched", "programs", "located", "devices", "fight"}`.
  - `programs` lists the programs (`openrgb`, `openrgb_effects`, `ghub`, `icue`, `aura`, `razer`), each as
    `{"program", "program_name", "files"}`. Each file is
    `{"program", "path", "file", "modified", "old", "version", "notes", "profiles"}`. A file that can't be read has
    `problem` (damaged, cut short, Synapse 4's JSON, an iCUE ZIP container).
  - Each profile is `{"key", "name", "labels", "devices", "left_out", "notes", "importable"}`, with `labels` such as "In
    use" (G HUB) or "iCUE starts with this one".
  - Each device is `{"key", "name", "hint", "pieces", "left_out", "notes", "importable", "match", "preview"}`.
    - `pieces`: what the device shows (`{"from", "what", "place", "approx", "opacity"}`). `approx` says why a value is
      only close.
    - `match`: `{"device", "name", "sure", "why"}`, a suggestion only. It is sure by serial, USB ids or I2C address. By
      model name or kind it says "check". Without a suggestion the user picks. For an entry that names the memory as a
      whole (Aura's) with several sticks here, `also` lists the other sticks' ids, offered with `device` as one choice.
    - `preview`: `{"device", "name", "layers", "left_out", "notes"}`, the layers on the suggested device in words.
  - `located`: SignalRGB, MSI Center and SteelSeries GG where found (`{"program_name", "path", "why"}`). Their format
    isn't known.
  - `devices`: this PC's devices with lighting (`{"id", "name", "vendor", "kind"}`), for the pickers.
  - `fight`: what the page says about the other program still running.
- `POST /api/lighting/import` with
  `{"items": [{"path", "profile", "name", "devices": {"<their device key>": "<Candela device id>"}}], "folder"}` (at
  most 64 items) reads each file again and saves each item as a new profile. Nothing is applied. A device key can also
  name a list of Candela devices, such as every memory stick, and each gets the same layers.
  - Every device's layers go on that device's own stack (`devices` of the scene, not over the linked lighting). There
    are no linked layers, and devices not listed are skipped.
  - Per-LED pictures become one solid layer per colour over its LED ranges. At most 16 colours are kept. The others show
    the nearest kept one, and the answer says so.
  - The profile's name is the item's (else the other program's), cut to 64 characters, with " (2)" on a clash.
  - The answer is `{"ok", "saved", "results", "fight"}`. Each result is `{"path", "profile", "ok", "name", "devices"}`
    (per device its `layers`, `left_out` and `notes`) or `{"ok": false, "error"}`.
  - 400 when no item could be saved (the errors joined), for an empty or too long list, a device Candela doesn't have
    now, an item without devices, or a file the search doesn't find.

## Auto-profiles

They live in the settings (`games.auto_profiles`):

```json
[ { "enabled": true, "process": "aces.exe", "profile": "War Thunder", "pause_devices": [] },
  { "enabled": true, "process": "", "profile": "Night", "pause_devices": [],
    "time": { "from": "22:00", "to": "07:00", "days": ["fri", "sat"] } },
  { "enabled": true, "process": "", "profile": "Flying", "pause_devices": [],
    "device": { "usb": "044f:0402", "name": "Joystick - HOTAS Warthog" }, "fullscreen_game": true } ]
```

A rule applies while it is enabled and everything it waits for is so: its `process` runs, the local time is in its
`time` window, and the same for `fullscreen_game`, `microphone` and `device`. A rule can leave conditions out, but it
needs at least one of them. Process names are case-insensitive and `.exe` is optional.

Rules are checked about every 2 seconds, in order, at once when they change, and as soon as the list of running
programs is new (it is read every 2 seconds). Every rule that applies pauses its
devices, and the first one chooses the profile. If its `profile` is empty or names no existing profile, the selected
profile keeps running and the rule only pauses devices.

When no rule applies any more, the selected profile comes back. Automatic switches are never saved: the configuration
only stores the selected profile. A manual choice ends early if another rule takes over (another game starts).

- `process`: a program of that name runs in this Windows session. A game of the games library (`GET /api/programs`,
  `kind` `game`) whose first program the rule names also counts while another of its programs runs from its folder
  (`bg3_dx11.exe` for a rule for `bg3.exe`). The program counts at once when it starts and ends about 10 seconds after it
  was last seen, so a game that starts itself anew keeps its profile and its paused devices. A rule changed or removed
  meanwhile counts at once, and so does a profile chosen by hand.
- `game` (`true` or `false`; left out: `true`): whether `process` is a game. The web interface sets it when the program
  is typed or picked: `true` for one picked from the games or known as one, else `false`. The program counts as a game
  (for the game hold, the game sessions, the on-screen display's games and automatic updates) only while the rule is
  on, switches to a profile and `game` isn't `false`.
- `time`: `from` is included and `to` is not. A `to` earlier than `from` runs over midnight, and equal times last a
  whole day from `from`. `days` are the days a window *starts* on, so a Friday 22:00–07:00 window lasts into Saturday
  morning. They are `mon` … `sun` or the full English names, in any case; empty or left out means every day. The time is
  the PC's local time. A change to summer or winter time counts at once, one to another time zone within a quarter of
  an hour.
- `fullscreen_game` (`true`; left out: doesn't matter): a game fills the screen. This is known on Windows only, so
  elsewhere such a rule never applies. A game is what the on-screen display takes for one: a program that covers its
  whole monitor and isn't known to be something else. One that Candela knows or that is installed counts until it exits,
  also behind another window. Another program counts only while it fills the screen.
- `microphone` (`true`): a program records from a microphone, whichever (which one is neither kept nor shown). Mixers
  that record all the time don't count: Wave Link, Voicemeeter, NVIDIA Broadcast. On Windows the audio sessions say so,
  on Linux ALSA's recording streams. It isn't known on macOS.
- `device`: `{"usb": "044f:0402", "name": "…"}`, a device of that vendor and product id is plugged in or connected over
  Bluetooth. Candela takes that from the system's list of devices and opens none. A wireless device counts by its
  receiver. `name` is what the device was called when it was chosen, to show it by. A serial number is never read or
  kept, so two of the same model are the same.

The last three are damped: a game or a device counts after 2 seconds, a microphone after 3, and each ends about 10
seconds after it was last so.

Some rules are refused with 400:

- one that waits for nothing:
  `auto-profile rule 2: the process name is empty (give a process, a time or another condition)`
- a time that can't be read: `auto-profile rule 2: time.from must be a time such as "18:30"…`
- a device without its ids:
  `auto-profile rule 2: device.usb must be the device's vendor and product id such as "044f:0402"…`

In `config.json` and setup files a rule with one of the last three conditions has `switch_to` instead of `profile`. An
older version would otherwise follow the rule without the condition. This way it sets aside only that rule (see the
notes on `unreadable`), and the rule is back after the next update. Both names are read everywhere, and the API answers
`profile`.

`GET /api/triggers` (this PC only) says in `available` which of the three this system can tell. `now` says what is so at
the moment, for what the enabled rules wait for. It has `null` for what none waits for, and `devices` lists the ids that
are plugged in.

With `?devices=true` the answer also lists the devices to choose from, Candela's own first (`candela`), by the names
they have there. `name` is empty for one that doesn't say:

```json
{ "available": { "fullscreen_game": true, "microphone": true, "device": true },
  "now": { "fullscreen_game": false, "microphone": null, "devices": ["044f:0402"] },
  "devices": [ { "usb": "1b1c:0c10", "name": "Case fans", "candela": true },
               { "usb": "044f:0402", "name": "Joystick - HOTAS Warthog", "candela": false } ] }
```

## Pausing devices, and what waits for a game

`pause_devices` lists device ids to pause while the rule applies. A paused device is released to its hardware mode and
gets no I/O until the game exits. This is meant for SMBus RAM and GPU lighting, which needs a kernel driver that some
anti-cheat systems may object to. The device also stays paused through rescans. It can still be resized and its options
changed.

While the paused devices include one Candela reaches over the SMBus (graphics-card or RAM lighting), Candela stays off
the kernel driver until the game exits. The CPU temperature and an NVIDIA card's hot spot and memory temperatures aren't
read through PawnIO then, and the `CPU (PawnIO)` sensor source says so in its `error`. On Windows the motherboard's fan
device (`superio:…`) is paused with them. OpenRGB devices don't count.

Automatic updates wait while a game runs. That means a game integration is running, or a rule applies because its
program runs and counts as a game (see `game`), or a game fills the screen. A rule with only a time, a device or the microphone doesn't count.

They also wait while a screen's firmware or flash is being written (`job` of `GET /api/lcd/firmware` is `running`, or a
flash write is under way), because the restart would cut it off. An install asked for then (`POST /api/update/install`,
`/install_admin`) isn't started, and `error` says to install when that has finished. When the service is told to stop
meanwhile, it waits up to 5 minutes for the write to finish before it closes the screens.

## Programs and icons

`GET /api/processes` returns `{"running": ["aces.exe", "steam.exe", ...]}`: the lowercase names of running programs, for
picking one in the UI. On Windows they end in `.exe`, and Windows' own programs are left out. Candela's own programs are
left out on every system. On Linux a Windows program run by Wine or Proton is there twice: by its process name, which may be
a thread's (an Unreal game's is `gamethread`), and by the first word of its command line, the game's own file name.

`GET /api/programs` lists the programs one may pick, for an OSD group or layer shown only for some programs, or for an
automatic profile:

```js
{ "front": { "process": "cs2.exe", "fullscreen": true },
  "running": ["cs2", "discord", ...],
  "games": [ { "process": "cs2.exe", "name": "Counter-Strike 2", "sources": ["candela", "profiles", "steam"],
               "steam_app": 730, "icon": "/api/games/icons/cs2", "kind": "game",
               "running": true, "front": true, "others": ["csgo_launcher.exe"] } ],
  "looking": false }
```

- `looking`: Candela is looking for installed games right now, so `games` may be about to change. Ask again in a second.
  The list never waits for that look, except for the very first one after a start, which gets up to a second.
- `front`: the program of the window in front and whether it covers its whole monitor. It is `null` when not known
  (always outside Windows).
- `running`: as `GET /api/processes`.
- `games`: one entry per program (the same in any case, `.exe` optional). `sources` says where it is from:
  - `candela`: the games of `GET /api/games/catalog` that name a program.
  - `profiles`: the automatic profiles' `process`.
  - `steam`: the app manifests of every Steam library, without Proton, the Steam runtimes and Steamworks'
    redistributables.
  - `epic`: the Epic Games Launcher's manifests in `%ProgramData%\Epic\EpicGamesLauncher\Data\Manifests` (Windows only).

  `name` is Candela's, else the store's, else the program. `icon` is Candela's game icon, else Steam's
  (`/api/programs/icons/steam/{app}`), else `null`. Running programs come first, then by name.

  An installed game's `process` is its most likely program, and up to 5 more are in `others`. Candela looks at the
  `*.exe` files of the game's folder (on Linux also its native programs: files allowed to run that start with ELF's
  mark, not `*.so`), at most 4 folders down and 4000 entries read, without installers, crash
  reporters, anti-cheat services and helpers. Those named like the game and Unreal's `-Win64-Shipping` builds come
  first, launchers and deeper files last. For Epic it's the program the launcher starts first.
- `kind`: `"game"`, `"app"` or `null`.
  - `"app"` is a Steam app that is no game: an application, a tool, a video or music (Wallpaper Engine). Candela goes by
    the type in Steam's own list of apps (`appcache/appinfo.vdf` or `appcache/appinfo/`), else by a short list of known
    ids. An app whose type isn't known is a game, and so is an `app` Candela has a data source for.
  - `null` is for a program from `profiles` alone.
- `running` of a game: one of its own programs runs in this user's session.
  - For an installed game that is a program named like its `process` or one of its `others`, whose path is in the game's
    folder. Its launchers and tools don't count, and the names in `others` alone say nothing about whether the game
    runs. Where Windows doesn't say the path, only the most likely program counts. The path comes from the system's
    process list: no process is opened.
  - A game from `candela` runs when the program it names does, wherever it is (as its integration sees it), and so does
    the store's entry of the same game.
- `front` of a game: it runs and the window in front is its.

A program from `profiles` alone (`obs64.exe` given an automatic profile) is not a game. The Games page shows a program
found by `steam` or `epic`, or from `candela` when the catalog's game is `installed`. It shows an `app` only with
something set for it.

Candela looks for installed games in the background, when the list is asked for and the last look is more than 10 minutes
old. It reads the stores' manifests and walks only the folders of games that are new or updated, or that it last walked
more than a day ago. What it found there is kept in `installed-games.json` next to Candela's log. `?refresh=1` walks
every folder again and answers when that is done, which can take a minute with many games on a hard disk. Only files are
read, never a running game.

`GET /api/programs/icons/steam/{app}` answers with the icon Steam keeps of app `app` in `appcache/librarycache`
(`image/jpeg` or `image/png`, at most 1 MB), 404 without one.

`GET /api/programs/start-menu` lists the Start menu's shortcuts, to choose a program to start (Programs that start with
a game, below). It covers the `Start Menu\Programs` folders of the signed-in user and of all users, `.lnk` files only,
by name. At most 5 folders down and 10 000 entries are read, and 2000 listed. The list is empty outside Windows. The
user is the account Candela runs as. `folder` is where in the menu the shortcut is:

```json
{ "programs": [ { "name": "TrackIR 5", "folder": "NaturalPoint",
    "path": "C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\NaturalPoint\\TrackIR 5.lnk" } ] }
```

All three routes are for this PC only.

## Programs that start with a game

`games.companions` of the settings is a list of rules (Windows; changed with `PATCH /api/settings`, the whole list at
once). When one of a rule's `games` or `when` programs starts, Candela starts `program`.

```json
{ "enabled": true, "name": "TrackIR 5", "games": ["aces.exe", "SpaceEngineers2.exe"], "when": ["my-sim.exe"],
  "program": "C:\\Program Files (x86)\\TrackIR5\\TrackIR5.exe", "args": "", "close": true }
```

- `games`: games of the library, each by its `process` in `GET /api/programs`.
  - A game runs when `running` there says so: one of its own programs runs, from its own folder. Its launchers, its
    helpers (`node.exe`) and a program of the same name elsewhere don't count. Where the path isn't known (off Windows,
    or Windows doesn't say it), only its most likely program counts, by its name. A game Candela can follow (`candela`
    in `sources`) goes by its program's name.
  - When an update changes a game's `process`, the only game with the old one in `others` is meant.
  - A game that isn't installed never runs. One installed since is found when its program runs or the Games page is
    open, and counts from its next start.
- `when`: other programs, by their file names alone, wherever they run from. Rules saved before `games` existed have all
  the programs of their games here and go on like that, helpers included. Adding the program to the game again on the
  Games page puts the game in their place.
- `games` and `when` together: 1 to 32 file names (any case, `.exe` optional), never paths. Either may be left out.
- `program`: the full path of an `.exe` or a shortcut (`.lnk`) on a drive, at most 512 characters. A network path isn't
  allowed.
- `args`: at most 1024 characters. `name` (optional): a label.

There can be at most 64 rules, one per program with the same arguments. Anything else is 400,
`games.companions: rule 2: …`.

The program starts when none of `games` and `when` ran and one now does. Candela looks every 2 s at the system's process
list and opens no process. What runs already when Candela starts, or when the rule is made, is no start. Nothing is
started while a program of the same file name runs; a shortcut counts as its target. Explorer starts the program as the
signed-in user, without administrator rights whatever Candela has. While Explorer isn't running Candela tries again for
60 s, then not until the next start.

The game has ended when none of `games` and `when` was seen for 10 s. With `close`, the program is then asked to close
(`WM_CLOSE` to its visible main windows), once, and only if this rule started it since Candela runs. Nothing is ever
ended by force.

The rules stay on this PC. They aren't in an exported setup, a backup or a profile file, and an import can't bring any.
Paired computers don't see them.

`GET /api/games/companions` (this PC only) says what became of each, in the rules' order:
`{"rules": [{"program": "C:\\…\\TrackIR5.exe", "args": "", "state": "started", "at": 1798000000}]}`. These are the
values of `state`:

- `off`, `waiting`, `starting` and `closing`
- `started` and `closed`, with `at` in Unix seconds
- `already_running`: the program ran already, so it wasn't started and won't be closed later
- `failed`, with `error`
- `still_open`: asked to close or without a window to ask, and still running 15 s later
