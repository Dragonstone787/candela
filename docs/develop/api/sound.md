# Sound and the song playing

Lighting and LCD screens can follow the sound the PC plays and show the song playing. On Windows, Candela listens with
the system's own capture (WASAPI, the interface OBS and Discord use for desktop audio) to the sources chosen in
`audio.sources`. By default that is the default output device, and a change of default is followed at once. The song
comes from the system's media controls, that is from the session the media keys control. Nothing is injected anywhere.

## Sources

Each source is `{"kind": …}`, and several are mixed into one sound:

- `default_output` and `default_input`: what the default output plays, and the default input (microphone), each
  following a change of default.
- `{"kind": "output", "id", "name"}`: what one output device plays (loopback). `{"kind": "input", "id", "name"}`: one
  input device (a microphone or line-in). `id` is the system's (`GET /api/audio/devices`), `name` the device's name when
  it was chosen. While a chosen device isn't connected, the default device of its kind stands in for it and
  `capture.notes` says so. Candela listens to the device again when it comes back.
- `{"kind": "app", "exe": "spotify.exe", "name"}`: what one app plays, with the processes it started (process loopback
  capture, Windows 10 version 2004 and later). There can be at most one. While the app isn't running, Candela looks for
  it every few seconds. With nothing else chosen, `capture.state` is `lost` then, with `error` "… isn't running; waiting
  for it".

A source that can't be opened while others are (a microphone another program holds for itself) is named in
`capture.notes`. Candela tries it again after 30 seconds, then every five minutes, and at once when a device comes, goes
or becomes the default. The sources that work are opened anew only once it opens.

An audio layer can have a `source` of its own. It is listened to apart and published as `audio.src.<tag>.level`,
`.beat`, `.band.0` …, with the global names after `audio.`. `<tag>` is eight hex digits of the source's key, the same
for the same device or app. At most four such sources listen at once. Input devices for layers need
`audio.layer_inputs`, which is off by default and can be set from this PC only, as a scene can be changed from other
computers.

## Signals

These are all 0..1 and come about 60 times a second, except `media.playing`, which is 0 or 1:

- `audio.level` and `audio.peak`: loudness on a decibel scale.
- `audio.beat`: 1 on a beat, then falling.
- `audio.bass` (below 250 Hz), `audio.mid` (250 Hz to 4 kHz) and `audio.treble` (above 4 kHz).
- `audio.band.0` … `audio.band.15`: 16 bands from 30 Hz to 16 kHz.

`media.title` and `media.artist` are texts for LCD templates only, not signals. They are empty while no app has a media
session.

With auto gain (the default), sound shows alike at any volume. The scale follows the recent loudness, but never goes
below −30 dBFS, so noise stays dark.

The sources run only while something uses them. That is an enabled audio layer or a binding to an `audio.*` or `media.*`
signal in the running scene (linked layers, device scenes of present devices, groups), or an LCD screen that showed one
of their values in the last 5 s. They keep running for 2 s after the last use, so editing a scene doesn't restart them.
Then their thread ends and their signals go away: bindings use their fallbacks and audio layers go dark. While nothing
uses them there is no thread.

On Linux neither the sound nor choosing devices is supported yet (`unsupported`, no thread), because PulseAudio and
PipeWire monitor sources aren't read yet. In demo mode there, made-up things stand in: a generated song (one per source,
at its own tempo), devices with levels and three songs.

## Asking and changing

`GET /api/audio`:

```json
{ "settings": { "enabled": true, "auto_gain": true, "now_playing": true,
                "sources": [ { "kind": "default_output" } ], "layer_inputs": false },
  "supported": { "capture": true, "media": true },
  "in_use": { "audio": true, "media": false },
  "capture": { "active": true, "state": "ok", "backend": "wasapi",
               "device": "Speakers (Realtek(R) Audio)", "sample_rate": 48000, "channels": 2, "error": null,
               "notes": [] },
  "layer_sources": [ { "source": { "kind": "default_input" }, "label": "the default input",
                       "capture": { "active": true, "state": "silent", "…": "…" } } ],
  "layer_sources_skipped": [],
  "media": { "active": false, "state": "idle", "now": null, "error": null, "art": null },
  "texts": { "media.title": "…", "media.artist": "…" },
  "text_catalog": [ { "name": "media.title", "description": "Media: title of the song or video playing" },
                    { "name": "media.artist", "description": "Media: its artist" } ] }
```

- `capture.state`: `idle` (nothing uses the sound), `ok`, `silent` (capturing, but nothing has played for 0.5 s), `lost`
  (the device went away; retrying) or `unsupported`.
- `capture.backend`: `wasapi`, or `synthetic` (the demo's song).
- `media.state`: `idle`, `ok`, `unsupported` or `error`.
- `media.now`: `{"title", "artist", "playing", "app"}`, or `null` while no app has a session.
- `media.art`: the key of the song's cover (`"3fa9c2d180"`), which changes with the picture. `null` while what plays has
  none, or nothing is watched. `GET /api/media/art?v=<key>` gives the cover.
- `in_use`: what used the sources at the last frame (the scene or screens).
- `capture.device`: what is listened to, with the names joined by " + ".
- `capture.notes`: a chosen device that isn't connected and what stands in for it, or an app that isn't running.
- `layer_sources`: the audio layers' own sources and their capture.
- `layer_sources_skipped`: those not listened to, with `reason` `inputs_off` (an input, and `layer_inputs` is off) or
  `too_many` (over four).

`PATCH /api/audio` (this PC only) with any of
`{"enabled": bool, "auto_gain": bool, "now_playing": bool, "layer_inputs": bool, "sources": [ … ]}` saves them (`audio`
in the configuration) and answers `{"ok": true, "settings": {…}}`. These settings aren't part of `/api/settings`.

- `enabled: false` stops both sources at once.
- `now_playing: false` stops reading the song.
- `layer_inputs: false` stops the layers' input sources.
- Changing `auto_gain` or `sources` restarts the capture.
- Unknown keys and values that aren't booleans give 400. So do `sources` that are empty, more than 8, the same source
  twice, more than one app, or an empty id.

`GET /api/media/art[?v=<key>]` gives the cover of the song playing, as the media session has it. On Windows that is the
session's `Thumbnail`, in demo mode the made-up songs' covers. It is cut to its middle square, made at most 128 pixels a
side, and sent as a PNG with an `ETag` of its key. 404 while what plays has no cover.

With the key of `media.art` the answer may be kept for good (`Cache-Control: private, max-age=31536000, immutable`).
Without it, or with another key, it is the cover now and isn't kept (`no-store`). The picture is made once per song.
Nothing is ever fetched from the internet: Candela only has the picture the app hands the media session.

`GET /api/audio/devices[?inputs=true][&input=<id>]` says what there is to listen to, with levels:

```json
{ "supported": true, "error": null, "this_pc": true, "app_capture": true,
  "outputs": [ { "id": "{0.0.0.00000000}.{…}", "name": "Speakers (Realtek(R) Audio)", "default": true, "bluetooth": false, "linked": null },
               { "id": "{0.0.0.00000000}.{…}", "name": "Headset Earphone (Arctis Nova 7)", "default": false, "bluetooth": false,
                 "linked": { "id": "steelseries:2202:…", "name": "Arctis Nova 7", "kind": "headset",
                             "battery": { "percent": 80, "charging": false }, "by": "usb_id" } } ],
  "inputs": [ { "id": "{0.0.1.00000000}.{…}", "name": "Microphone (USB Audio)", "default": true, "bluetooth": false, "linked": null } ],
  "apps": [ { "exe": "spotify.exe", "name": "Spotify", "playing": true } ],
  "levels": { "output:{0.0.0.00000000}.{…}": 0.71, "app:spotify.exe": 0.64 },
  "inputs_measured": false, "meter_range_db": 60 }
```

- Asking starts a thread that lists the devices every 2 s, so devices plugged in or out show up, and reads levels about
  20 times a second. It stops 3 s after the last ask. The first ask waits up to 1.5 s for the list (409 if it isn't
  there yet).
- `levels`: 0..1 on a 60 dB scale, by source key (`output:<id>`, `input:<id>`, `app:<exe>`). Those of outputs and apps
  come from the system's own meters, and nothing is recorded. Those of inputs come only from this PC, because measuring
  opens them and Windows shows the microphone in use meanwhile: `input=<id>` measures that one, and `inputs=true` all
  but those on Bluetooth (`bluetooth: true`), because opening a Bluetooth headset's microphone switches the headset to
  its call sound. `inputs_measured` says whether any input was measured.
- `apps`: the apps with sound open on an output device, by program file, without system sounds. Other computers get
  `apps: []` and `levels: {}` (`this_pc: false`).
- `supported: false`, with `error`, where devices can't be listed. That is so on Linux, where `GET /api/audio/apps`
  lists the outputs and inputs (see "Programs, ChatMix and game profiles").
- `linked`: the Candela device (`GET /api/devices`) the sound device belongs to, or null. It has the device's `id`,
  `name`, `kind`, `battery` (as last read, or null; `{ "percent": null, "charging": true }` while it charges at a level that can't be told) and `by`, how the two were matched:
  - `usb_port`: both hang on the same USB device (Linux, from sysfs: the sound card's `sysfs.path` and the HID
    interface's).
  - `usb_id`: exactly one running device has the sound device's USB vendor and product id. On Windows they come from the
    endpoint's device path (`{1}.USB\VID_1038&PID_2202&MI_00\…`), on Linux from the card's `device.vendor.id` and
    `device.product.id`.

  Twins of one model have the same ids and link only by their USB port, so on Windows neither links. A headset wins over
  another device on the same USB device. Nothing is opened for any of this.

## Sounds

These are the sounds of an alert (`sound` of a rule, see [Alerts](alerts.md)) and of a message Windows holds back
(`sound` of a notifications layer, see [On-screen display](on-screen-display.md)): twenty of Candela's own, and the
user's. The service plays them on the default output, so they are heard in Do Not Disturb and over full-screen programs,
where Windows is silent. Up to four play at once, and the same one not twice within 0.8 s.

`"windows"` is the sound Windows has for notifications. With an alert, Windows plays it. For a message it holds back,
the service plays the file that Windows' sound settings name for "Notification". It plays nothing when they have none,
and `ariel` when the file can't be read.

So far sounds play on Windows only. In demo mode elsewhere they are pretended to be played.

- `GET /api/sounds`:

  ```js
  { "supported": true,
    "built_in": [ { "id": "ariel", "name": "Ariel", "seconds": 1.54 }, … ],
    "own": [ { "id": "81baab9a34732932", "name": "Door bell", "seconds": 1.2, "bytes": 211754,
               "used_by": ["Coolant too warm", "Notifications"] } ],
    "stored": 211754,
    "limits": { "max_sounds": 50, "max_stored": 25165824, "max_bytes": 3145728, "max_seconds": 15 } }
  ```

  `built_in`: `ariel`, `carme`, `cascade`, `chime`, `elara`, `europa`, `iapetus`, `io`, `rhea`, `salacia`, `tethys`, and
  from calm to urgent `ambient`, `simple-1`, `simple-2`, `decorative-1`, `decorative-2`, `strong`, `alert`,
  `strong-alert`, `urgent`.

  `used_by` names the alerts and layers that have the sound. `stored` is the bytes of all of the user's. `supported` is
  `false` where Candela can't play sounds.
- `POST /api/sounds?name=Door%20bell.wav` with a WAV file as the body (16-bit PCM, one or two channels, 8 to 48 kHz)
  keeps it and answers 201 with its entry. Candela makes it as loud as its own sounds. The web interface turns any sound
  file the browser can read (MP3, M4A, OGG, FLAC …) into such a file and cuts it to 15 s. 400 when it isn't such a file,
  is longer or has nothing to hear in it, 409 when there is no room for another, 413 over 3 MB.
- `DELETE /api/sounds/{id}` deletes one of the user's. Alerts that have it get `"windows"` again, layers `"none"`, and
  `{"ok": true, "changed": ["Coolant too warm"]}` names them. 404 for an unknown id and for Candela's own.
- `POST /api/sounds/play` with `{"sound": "ariel", "volume": 80}` plays one to try it (also `"windows"`), in place of
  the last one tried. It answers when the sound is over: `{"ok": true, "finished": true}`, or `finished` `false` when it
  was stopped. 404 for a sound that doesn't exist, and 502 with the reason when it can't be played (no output device, or
  Windows has no sound for notifications).
- `POST /api/sounds/stop` stops it.

All but the list are for this PC only. The files are in `sounds/` beside `config.json`, one `<id>.wav` each with its
name inside.
