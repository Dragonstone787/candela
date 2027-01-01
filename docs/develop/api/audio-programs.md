# Programs, ChatMix and game profiles

These routes are behind Programs and Game profiles on the Audio page: each program's output, volume and ChatMix tag,
ChatMix itself, and audio profiles that follow the game in front. All of it works without a driver or a virtual device.
Nothing runs while none of it is used, that is with no output chosen, ChatMix, quieter music and game profiles off, and
nothing left to put back. Every route is for this PC only. Other computers get 403 for reads too, because the answers
name the programs that run.

A program is known by its program file in lower case, `spotify.exe` on Windows, and by the process binary on Linux
(`firefox`). Its output is where it plays:

- On Windows this is the per-app output of Settings › System › Sound › Volume mixer, which Windows keeps per program.
  Candela reads and sets it for every process of the program that has sound open. It uses Windows' undocumented
  `AudioPolicyConfig` interface as EarTrumpet does, whose code is ported (see THIRD-PARTY-NOTICES.md).
- On Linux the program's streams are moved to that output, a PulseAudio sink on PulseAudio or PipeWire. This goes
  through `pactl`, which must be installed (`pulseaudio-utils`).

Candela keeps the choice and sets it again whenever the program plays elsewhere, for example because it was restarted or
Windows forgot the output. It checks this every 2 s while a program has an output chosen. An output that isn't connected
waits until it is.

## ChatMix

One value from −100 (all game) to +100 (all chat) turns the programs tagged `game` and those tagged `chat` against each
other. The tag is kept per program, and `music` is one that ChatMix leaves alone. At 0 both sides play at their own
level. Towards −100 the Chat programs go down to silence (−50: half their level), towards +100 the Game programs do. The
other side always stays at its own level.

ChatMix changes the program's own volume: Windows' session volume, or the stream's volume on Linux. If the user sets a
level meanwhile, Candela works out the program's own level from it and the share it plays at, so nothing jumps.

Every level ChatMix changes is first written to `audio-chatmix-journal.json` next to the settings. It is put back when
ChatMix is turned off, when the program's tag goes, when the service stops, or at the next start after a crash. A level
the user changed since stays, and a program that isn't running gets its level back when it runs again. Programs that are
an audio mix's channel are left alone (`in_mix`), because their Windows volume is the channel's monitor level.

A headset's ChatMix dial drives the value while `dial` is on (the default) and a headset Candela runs reports one:

- SteelSeries Arctis: `chatmix_game` and `chatmix_chat`, read as chat − game.
- HyperX Cloud Alpha S: `chat_mix`, −8..+8, times 12.5.
- HyperX Cloud Alpha 2 (its base): `chat_dial`, −5..+5, times 20.
- Astro: `balance` in % game, read as (50 − balance) × 2.

The dial counts from its first move after ChatMix is on. The slider (`PATCH` `value`) wins until the dial moves again. A
headset that also applies its own ChatMix to its two USB outputs (Arctis) does both.

### Quieter music while someone talks

With `quiet_music.enabled` on, programs tagged `music` fade down to `level` percent of their own level while a program
tagged `chat` plays a voice, and back up when it is quiet again. ChatMix itself may be off.

- Candela tells talk by how loud the Chat programs play, from the level meter Windows keeps for each program. Nothing is
  recorded, and your own voice isn't in it. Louder than −40 dB twice within 0.35 s counts as talk, which a single click
  never is, and 1.3 s of silence ends it. A message sound of the chat program can count as talk.
- It listens ten times a second, only while a Chat program and a Music program both play. The fade takes 0.4 s from full
  to silence, and 1.5 s back.
- The levels go through ChatMix's journal, so they are put back the same way. The journal is written once when a call
  and music play together, not for every fade.
- Music in an audio mix's channel is left alone, as under ChatMix.
- This works on Windows only (`supported`), as PulseAudio's `pactl` can't tell how loud a program plays.

## Game profiles

A game profile is a row in a table of programs. Each row has a headphones effects preset, a microphone effects preset, a
ChatMix value and a default output, and null leaves any of them as it is.

On Windows a row applies while its program is in front. The window in front is the one the on-screen display sees, and
one Candela can't name changes nothing. Elsewhere (Linux) the window in front isn't known, so the first row whose
program runs applies. When no row applies, `everything_else` does if it is set, and otherwise everything a row changed
goes back. A change counts after 2 s, so switching windows for a moment changes nothing.

- The headphones preset is an output's: `flat`, `bass_boost`, `clear_voices` or `night`. It goes, switched on, to the
  row's output, else to the default output. The microphone preset (`off`, `clean_voice`, `broadcast`) goes to the
  default microphone. Both need the Audio effects module (`effects: true`) and Candela's audio plugin on that device
  (Windows), and without them nothing is written.

  The presets are written where the plugin reads that device's settings, without being saved. The device's own settings
  (`GET /api/micfx`) come back when the row stops applying, when the service stops and at its next start.
  `GET /api/micfx` shows the preset as `profile_preset` on the device. When the user changes that device
  (`PATCH /api/micfx`), the preset ends there and their settings run from then.
- The ChatMix value stands in for the slider and the dial while the row applies. ChatMix itself must be on.
- The output becomes Windows' default output (multimedia and console roles), through the undocumented `IPolicyConfig`,
  as EarTrumpet does. On Linux it becomes the default sink. The previous default comes back when no row sets one any
  more, if the default is still the row's.

## Asking and changing

`GET /api/audio/apps`:

```json
{ "supported": true, "backend": "windows", "error": null,
  "outputs": [ { "id": "{0.0.0.00000000}.{…}", "name": "Speakers (Realtek(R) Audio)", "default": true, "linked": null },
               { "id": "{0.0.0.00000000}.{…}", "name": "Headset Earphone (Arctis Nova 7)", "default": false,
                 "linked": { "id": "steelseries:2202:…", "name": "Arctis Nova 7", "kind": "headset",
                             "battery": { "percent": 80, "charging": false }, "by": "usb_id" } } ],
  "inputs": [ { "id": "{0.0.1.00000000}.{…}", "name": "Microphone (Wave:3)", "default": true, "linked": null } ],
  "programs": [
    { "exe": "aces.exe", "name": "War Thunder", "running": true, "playing": true,
      "volume": 1.0, "heard": 0.5, "muted": false, "plays_on": ["{0.0.0.00000000}.{…}"],
      "output": "{0.0.0.00000000}.{…}", "output_name": "Headset Earphone (Arctis Nova 7)", "output_connected": true,
      "output_set": true,
      "tag": "game", "chatmix": { "state": "turned_down", "share": 0.5 },
      "icon": "/api/audio/apps/aces.exe/icon?v=3f1c0a9b5d2e4c71" },
    { "exe": "discord.exe", "name": "discord.exe", "running": false, "playing": false,
      "volume": null, "heard": null, "muted": null, "plays_on": [],
      "output": null, "output_name": null, "output_connected": null,
      "output_set": null,
      "tag": "chat", "chatmix": { "state": "own_level", "share": 1.0 }, "icon": null } ] }
```

- `backend`: `windows`, `pulse` (Linux), `demo` or `none`, with `supported: false` elsewhere. `error` says why the
  programs couldn't be listed (`pactl` missing, the sound devices can't be opened), and the lists are empty then.
- `outputs`, `inputs`: as in `GET /api/audio/devices`, with `linked` (on Linux too, where that route lists nothing yet).
  Their ids are what `output` takes.
- `programs`: first those with sound open, without system sounds and Candela's own programs. Then come those Candela
  remembers (an output or a tag) that aren't running, with `running: false` and the levels null.
  - `volume`: the program's own level 0..1, the loudest of its sessions or streams. Under ChatMix it is the level the
    program has without ChatMix.
  - `heard`: the level it plays at now.
  - `muted`: all of its sessions or streams are muted.
  - `plays_on`: the outputs it plays on now, by id.
  - `output`: the output chosen for it, or null for the default. `output_name` is that output's name now, or when it was
    chosen, and `output_connected` says whether it is there. `output_set` says whether the system has that output set
    for it now (null with none chosen, or while it isn't running). A program that plays elsewhere with it set must start
    again to move; the page then says "Plays on Speakers, chosen Headset" in amber and why.
  - `chatmix.state`: `off` (ChatMix off, or no tag), `own_level` (tagged and playing at its own level, because the value
    is 0 or on its side, or the tag is `music`), `turned_down` (playing at `share` of its own level, which also happens
    to `music` while someone talks) or `in_mix` (an audio mix's channel, left alone). `share` is what its tag gets at
    the value now.
  - `icon`: the address of the program's own icon (`GET /api/audio/apps/{exe}/icon`) while the service has one. Null on
    Linux, in the demo, and where none was found. Ask for it only when it is given.

`GET /api/audio/apps/{exe}/icon[?v=<key>]` (this PC only) gives program `exe`'s own icon as a PNG, 64 pixels square,
with an `ETag` of its key. The Windows shell reads it from the program's file, as Explorer shows it. The program is
looked up by its file name among those with sound open, by the process ids the service holds for its sessions, and among
the icons already found of those that had. The request names no path, and none is opened from it. 404 for a name that
isn't a program's file name, or a program without an icon found.

With the key that `icon` carries, the answer may be kept for good
(`Cache-Control: private, max-age=31536000, immutable`). Without it, or with another key, it isn't kept (`no-store`), as
with `GET /api/media/art`. The service keeps a found icon an hour and "none" two minutes, for at most 256 programs. An
icon over 256 kB isn't served. Icons belong to the programs' makers. Candela bundles and downloads none. It only reads
them from this PC's own copy of the program while it runs.

`PATCH /api/audio/apps/{exe}` takes any of these:

- `"output"`: an output's id from `outputs`, or null for the default output. It is kept, and set at once if the program
  runs. An id that isn't listed now gives 400. When the system refuses the output, it gives 502 and Candela tries again
  while the program plays.
- `"tag"`: `"game"`, `"chat"`, `"music"` or null. It is kept.
- `"volume"` (0..1) and `"muted"`: set now on every session or stream of the program, and not kept. Windows and
  PulseAudio keep a program's volume for its next run themselves. 409 when the program has no sound open. Under ChatMix
  the volume is its own level, and it plays at its share of it.

It answers `{"ok": true, "program": {…}}` with the program as `GET` lists it. 400 for a bad value, an unknown key or a
name that isn't a file name, and nothing changes then. A program with neither output nor tag is forgotten. At most 256
programs are remembered.

`GET /api/audio/chatmix`:

```json
{ "enabled": true, "value": -20, "setting": 0, "source": "dial", "game": 1.0, "chat": 0.8,
  "dial": { "use": true, "found": { "device": "steelseries:2202:…", "name": "Arctis Nova 7", "value": -20 } },
  "quiet_music": { "supported": true, "enabled": true, "level": 30, "active": true, "talking": false },
  "programs": [ { "exe": "aces.exe", "tag": "game", "state": "own_level", "share": 1.0 },
                { "exe": "discord.exe", "tag": "chat", "state": "turned_down", "share": 0.8 } ],
  "turned_down": ["discord.exe"], "problems": [] }
```

- `value`: the value now. `source` says where it comes from: `setting`, `dial` or `game_profile`.
- `setting`: the slider's value, which is kept.
- `game`, `chat`: each side's share of its own level at `value`.
- `dial.found`: the headset dial last read, as a ChatMix value, or null for none.
- `quiet_music`: `enabled` and `level` as set, `active` while a call and music play (Candela listens for talk),
  `talking` while someone talks.
- `programs`: the tagged programs.
- `turned_down`: those whose level ChatMix has changed now (journaled, running or not).
- `problems`: the last few things that went wrong, such as a level that couldn't be set. They are also logged.

`PATCH /api/audio/chatmix` takes any of these, keeps them and answers as `GET`:

- `"enabled"`: a bool. Turning ChatMix off puts every level back.
- `"value"`: a whole number −100..100. This is the slider, which wins over the dial until the dial moves.
- `"dial"`: a bool.
- `"quiet_music"`: `"enabled"`, a bool, and `"level"`, a whole number 0..100. Either alone leaves the other.

A change counts within a quarter of a second.

`GET /api/audio/game-profiles`:

```js
{ "enabled": true,
  "rows": [ { "program": "aces.exe", "name": "War Thunder", "headphones": "bass_boost", "microphone": "broadcast",
              "chatmix": -40, "output": "{0.0.0.00000000}.{…}", "output_name": "Headset Earphone (Arctis Nova 7)" } ],
  "everything_else": { "program": "", "headphones": "flat", "microphone": null, "chatmix": 0, "output": null },
  "active": "aces", "in_front": "aces.exe", "how": "foreground", "effects": true,
  "presets": { "headphones": [ { "id": "flat", "name": "Flat" }, … ],
               "microphone": [ { "id": "off", "name": "Off" }, … ] },
  "problems": [] }
```

- `active`: the row that applies, by its program without `.exe`, lower case. `"*"` is everything else, and null none
  (everything as the user set it).
- `in_front`: the program in front as last seen (Windows), else null.
- `how`: `foreground` (Windows) or `running` (elsewhere, see above).
- `effects`: the Audio effects module is installed, so the presets can apply.
- `presets`: the ids and names the rows take.

`PATCH /api/audio/game-profiles` takes any of `"enabled"` (bool), `"rows"` (the whole table, at most 64 rows) and
`"everything_else"` (a row without a program, or null). A row has these fields:

- `program`: a file name, compared without case or `.exe`. Each may be there once.
- `name`: optional, up to 64 characters.
- `headphones`, `microphone`, `chatmix` (−100..100) and `output` (an output's id): each null to leave it as it is.
- `output_name`: optional. The service sets it to the output's name while that is listed, and keeps the one it had
  while it isn't. A row's output is found by its id, else by this name when exactly one output has it (plugged into
  another USB port). One that isn't there when the row applies is made the default once it comes, while the row
  still applies and nobody changed the default output meanwhile.
- The default output a row set, and the one before it, are written to ChatMix's journal too. At the next start after a
  crash or a power cut the one before comes back, if the row's is still the default.

The change is kept, and the answer is as `GET`'s. A row that applies now applies again with its new values, and turning
the profiles off puts everything back. 400 for a bad value and 422 for a field that isn't a row's, and nothing is kept
then.

## In demo mode

With `--demo` and the demo's sound devices the programs are the demo's three (Spotify, War Thunder `aces.exe`, Firefox)
on its three outputs (`backend` `demo`). Outputs, volumes and ChatMix change only what the demo shows, and nothing on
the PC changes.
