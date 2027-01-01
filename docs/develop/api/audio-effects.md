# Audio effects

Candela has effects of its own for each microphone and each output (speakers, headphones). Every device has its own
chain, and every stage of a chain has its own switch.

A microphone's chain runs in this order:

1. The input gain comes first, so the gate, the compressor and the limiter work on the level it sets. By hand it goes
   from -24 to +36 dB.

   With `auto` the gain sets itself, within -20 to +30 dB, and brings the voice to `target_db` (-36 to -10 dBFS, -20 at
   first). It listens after noise removal, and only while the noise remover says that someone speaks. It finds the level
   of a new microphone within a few seconds. After that it moves slowly, at most 3 dB a second up and 8 down, but goes
   down at once when the voice nears full scale, and comes back within a second or two after. In pauses it stays where
   it is, so the noise between words is never turned up. It also keeps the user's usual level, so a shout or a laugh
   doesn't leave the voice after it too quiet. Once 10 s of the user's speech are known, a voice more than 8 dB under
   that level, such as a television while the user only listens, turns the gain up only 0.1 dB a second.
2. Low cut is a high-pass filter at 80 or 120 Hz.
3. Click removal (`strength` 0 to 100 %) takes out mouse and keyboard clicks, between words and while someone speaks. It
   finds them where a linear prediction of the voice fails and fills them in from the sound on both sides. The voice's
   own t, k, p and s stay.
4. Noise removal is `off`, `light` (RNNoise, little CPU) or `strong` (DeepFilterNet 3, better, but more CPU). While
   someone speaks it goes at most `reduction_db` deep, and in pauses `pause_db` deeper still (both 0 to 60 dB). The
   remover judges each 10 ms by how much of the sound it keeps. It holds a voice for 200 ms after its last word, but
   doesn't hold a click.

   After the remover, an expander turns down what is left between words by up to `expand_db` (0 to 40 dB) and ducks the
   clicks of keys and mice there. The remover's own judgement opens it.
5. The noise gate opens with `mode` `voice` when the voice stands out from the background noise and passes the
   threshold, with `level` whenever the sound passes the threshold. Either way it listens 30 ms ahead, so it's open
   before a word starts. It then holds, and closes smoothly down by `range_db`.
6. The equaliser is described below.
7. The compressor has a make-up gain that brings the level back up.
8. The limiter comes last and never lets the sound past its ceiling. Even when it's off, it keeps the sound under full
   scale.

An output's chain is a gain before the equaliser (`pre_gain`), the equaliser, the compressor, the limiter and the
output gain, for up to eight channels. `pre_gain` is off at 0 dB until set; an imported preamp goes there, so the
equaliser's boosts are turned down before they reach the compressor and the limiter. The equaliser works alike on every
channel. The compressor and the limiter work on all channels together: the loudest
channel sets the gain of all, so the picture between them stays put.

The equaliser has up to ten bands (`max_bands`), which run in the order of the list. Each is
`{"type", "on", "hz", "gain_db", "q"}`, with one of these types:

- `peak`, `low_shelf` and `high_shelf`: `gain_db` lifts or cuts. `q` is the width, or the slope of a shelf.
- `low_cut` and `high_cut`: 12 dB per octave. `q` is the shape of the corner (0.71 is flat), and `gain_db` isn't used.

The web interface draws the curve with the same maths as the effects (`web/js/lib/eq.js`, checked against the engine's
numbers). Earlier versions had four fixed bands: a low shelf, two peaks and a high shelf. They are the first four bands
of a list now, and a configuration from then is read as exactly those four.

## Strengths and presets

Noise removal has four strengths. `off` switches the remover off and keeps the reductions. The other three use
DeepFilterNet 3:

- `low`: 12 dB, and 12 dB more in pauses.
- `medium`: 24 and 24 dB. Clean voice has this one.
- `high`: 40 and 40 dB.

Each stands for a `noise.mode`, a `noise.reduction_db`, a `noise.pause_db` and a `noise.expand_db` (`noise_strengths` in
`GET`). Those values stay the setting, so any others can still be set exactly, for example RNNoise (`light`) for a slow
PC. A microphone's `noise_strength` says which strength its values are, or `custom` when they are none of the four.
Settings from before the strengths need nothing, as their strength follows from their values.

A preset sets every value, and each can be changed afterwards. A microphone has these:

- `off`: everything is off and the sound passes untouched.
- `clean_voice`: what a new microphone starts with. It has the automatic level to -20 dBFS, low cut at 80 Hz, click
  removal at 50 %, noise removal at Medium, a flat equaliser, light compression and the limiter at -1 dBFS. The gate is
  off, with its threshold at -50 dB.
- `broadcast`: Clean voice with a firmer compressor and a gentle equaliser for a radio voice. The noise removal's pauses
  do what its gate used to do.

An output has these:

- `flat`: what a new output starts with. Every stage is off, and the four flat bands are ready.
- `bass_boost`: a low shelf of +6 dB at 100 Hz, a little less at 400 Hz, the limiter on.
- `clear_voices`: less low end, more presence around 3 kHz, some compression, the limiter on.
- `night`: loud parts down and quiet ones up, by a strong compressor with make-up gain, the limiter on.

## The plugin on Windows

On Windows the effects run in Candela's audio plugin (`candela_apo.dll`, an audio processing object). It is
experimental, on outputs more so. Windows' audio engine runs it on each microphone and each output the user adds it to,
so every app that records from that microphone or plays to that output gets the processed sound. There is nothing for
Linux yet.

Adding the plugin to a device or removing it changes machine-wide settings. Candela's helper does that with
administrator rights, and Windows asks the user first (see `POST /api/micfx/plugin`). Windows Audio then restarts, so
all sound stops for a moment.

Once the plugin is on a device, the service, running as the user, writes that device's settings where the plugin reads
them. It does this on every change, at start, and when the module is installed or removed (removed, the effects are
off). `candela_micfx::file` defines the format, and microphones' and outputs' files are kept apart. The plugin reports
back what it does.

The noise removers run at 48 kHz only, Windows' usual rate for a microphone. At other rates the plugin skips that stage
and says so (`noise` `wrong_rate`). The other stages run at 16 to 192 kHz.

The plugin adds a fixed delay of one effects frame and a small margin. On a microphone the effects' own delay comes on
top, at 48 kHz 46 ms: 5 ms for click removal, 40 ms for noise removal, which also gives the gate its look-ahead, and 1
ms for the limiter. That makes 56 ms in all (`latency_ms`). At other rates the gate delays the sound by its 30 ms
itself.

While something is wrong the plugin passes the sound through untouched. A block whose effects weren't ready in time goes
out without them (`fallbacks`).

On an output the plugin sits once on the output's mix where it can. That is the endpoint slot, first in the driver's own
list, where it gets every app's sound summed and its limiter holds the sum under the ceiling. Otherwise it sits once on
each app's sound, in the stream slot, last in the driver's list. This happens with a Bluetooth headset's combined
device, or a driver whose endpoint slot doesn't process.

An output's chain adds no delay, because none of its stages looks ahead (the limiter acts on the sample that passes its
ceiling). The plugin takes 32-bit float sound only, at the output's own rate and channels, and changes no format. More
than eight channels, or a rate outside 16 to 192 kHz, pass untouched, and `problem` says so.

Whatever the settings, an output's limiter keeps the sum under a ceiling just under full scale (at full scale while no
stage can make the sound louder, so Flat changes nothing), the two gains stay within -30 and +12 dB, and the
equaliser's bands stay within ±12 dB (`output_limits`). Turning an output's effects off bypasses them: the plugin stays
on, but passes the sound on untouched after a short fade.

Sound that bypasses Windows' mixing never reaches the plugin:

- apps in exclusive mode (some games and music players, ASIO)
- Dolby or DTS sent on as it is to a receiver
- playback handed to the hardware, where a driver offers it (`offload`)

To get an output's sound back without Candela, turn off its "Audio enhancements" in Windows' sound settings, then remove
the plugin. Candela's lighting listens to the outputs, so it hears the processed sound.

### The plugin's settings file

`candela_micfx::file` defines the file. A plugin reads only its own kind's.

A microphone's is version 1 with `"kind": "input"`. Older plugins can read it too:

- Its `eq` has the `bands`, and also four fixed bands (`low_shelf`, `peak_1`, `peak_2`, `high_shelf`) standing for them.
  The oldest plugins ignore `bands` and `kind` and run those four without the other bands.
- They also ignore the keys of the newer stages (`input_gain`, `declick`, the gate's `mode`).
- `gain` is there for older plugins, which run it after the limiter. It is the input gain where that turns the sound
  down, else 0 dB, so they never push the sound past their limiter.

An output's file is version 2 with `"kind": "output"`, so a plugin that doesn't know outputs refuses it.

### The module

The effects are the Audio effects module (`micfx`, vendor `Candela`, kind `mic_effect`, category `Audio`; see
[Modules](modules.md#modules)). It is optional and not installed at first. Until it is, `GET /api/micfx` lists no
devices, and `PATCH /api/micfx` and `POST /api/micfx/plugin` answer 404 with `error`
`the Audio effects module is off (Modules page)`. Other computers get 403 first.

Removing the module turns the effects off in the plugin. The plugin itself stays on its microphones and outputs until it
is removed from them, or by Candela's uninstaller. The configuration keeps `micfx` and `micfx_outputs` for when the
module is installed again.

## Asking

`GET /api/micfx`:

```json
{ "installed": true,
  "host": { "available": true, "why": null, "busy": false, "outputs": true, "outputs_why": null,
            "demo": false, "status": null },
  "microphones": [
    { "id": "{0.0.1.00000000}.{…}", "name": "Microphone (Wave:3)", "connected": true, "default": true,
      "enabled": true, "preset": "clean_voice", "noise_strength": "medium", "profile_preset": null,
      "muted": false, "hold_to_talk": false, "bluetooth": false,
      "plugin": { "state": "running", "added": true, "cause": null, "why": null, "result": null, "message": null,
                  "slot": "endpoint", "processing": true, "passthrough": false, "bypassed": false, "problem": null,
                  "format": "float32", "rate": 48000, "channels": 1, "latency_ms": 56.2, "blocks": 0,
                  "fallbacks": 0, "noise": "strong", "last_block_ms": 1765700000000, "outdated": false,
                  "offload": false, "effect_pack": false, "switched_off": false, "input_peak_db": -9.4,
                  "input_gain_db": 11.5, "clipping": false,
                  "noise_health": { "state": "working", "problem": null, "message": null, "restarts": 1,
                                    "last_restart": { "at_ms": 1765699990000, "problem": "silent_output",
                                                      "reason": "The noise remover put out silence while the microphone had sound, so it was taken out" } } },
      "settings": {
        "input_gain": { "on": true, "db": 0.0, "auto": true, "target_db": -20.0 },
        "low_cut": { "on": true, "hz": 80 },
        "declick": { "on": true, "strength": 50.0 },
        "noise": { "mode": "strong", "reduction_db": 24.0, "pause_db": 24.0, "expand_db": 25.0 },
        "gate": { "on": false, "mode": "voice", "threshold_db": -50.0, "attack_ms": 2.0, "hold_ms": 300.0,
                  "release_ms": 250.0, "range_db": 10.0 },
        "eq": { "on": true, "bands": [
          { "type": "low_shelf", "on": true, "hz": 120.0, "gain_db": 0.0, "q": 0.71 },
          { "type": "peak", "on": true, "hz": 400.0, "gain_db": 0.0, "q": 1.0 },
          { "type": "peak", "on": true, "hz": 3000.0, "gain_db": 0.0, "q": 1.0 },
          { "type": "high_shelf", "on": true, "hz": 10000.0, "gain_db": 0.0, "q": 0.71 } ] },
        "compressor": { "on": true, "threshold_db": -20.0, "ratio": 2.5, "attack_ms": 10.0, "release_ms": 150.0,
                        "knee_db": 6.0, "makeup_db": 3.0 },
        "limiter": { "on": true, "ceiling_db": -1.0 } } } ],
  "outputs": [
    { "id": "{0.0.0.00000000}.{…}", "name": "Speakers (Realtek(R) Audio)", "connected": true, "default": true,
      "enabled": false, "preset": "flat",
      "plugin": { "state": "running", "added": true, "slot": "endpoint", "processing": true, "bypassed": true,
                  "format": "float32", "rate": 48000, "channels": 2, "latency_ms": null, "noise": null,
                  "offload": false, "…": null },
      "settings": {
        "eq": { "on": false, "bands": [ "… the four flat bands …" ] },
        "compressor": { "on": false, "threshold_db": -20.0, "ratio": 2.5, "attack_ms": 10.0, "release_ms": 150.0,
                        "knee_db": 6.0, "makeup_db": 3.0 },
        "limiter": { "on": false, "ceiling_db": -1.0 },
        "gain": { "on": false, "db": 0.0 } } } ],
  "devices_error": null,
  "presets": [ { "id": "off", "name": "Off" }, { "id": "clean_voice", "name": "Clean voice" },
               { "id": "broadcast", "name": "Broadcast" } ],
  "noise_strengths": [ { "id": "off", "name": "Off", "mode": "off", "reduction_db": null, "pause_db": null, "expand_db": null },
                       { "id": "low", "name": "Low", "mode": "strong", "reduction_db": 12.0, "pause_db": 12.0, "expand_db": 15.0 },
                       { "id": "medium", "name": "Medium", "mode": "strong", "reduction_db": 24.0, "pause_db": 24.0, "expand_db": 25.0 },
                       { "id": "high", "name": "High", "mode": "strong", "reduction_db": 40.0, "pause_db": 40.0, "expand_db": 40.0 } ],
  "output_presets": [ { "id": "flat", "name": "Flat" }, { "id": "bass_boost", "name": "Bass boost" },
                      { "id": "clear_voices", "name": "Clear voices" }, { "id": "night", "name": "Night" } ],
  "limits": { "gate.threshold_db": { "min": -80.0, "max": 0.0, "step": 1.0, "unit": "dB" },
              "eq.hz": { "min": 20.0, "max": 20000.0, "step": 1.0, "unit": "Hz" }, "…": {} },
  "output_limits": { "gain.db": { "min": -30.0, "max": 12.0, "step": 0.5, "unit": "dB" },
                     "eq.gain_db": { "min": -12.0, "max": 12.0, "step": 0.5, "unit": "dB" }, "…": {} },
  "low_cut_hz": [80, 120],
  "max_bands": 10 }
```

- `installed`: whether the module is installed. Only then does the Audio page show a device's effects and how they
  stand. Without the module the page offers to turn it on, and a device's settings say what it would bring.
- `host`: whether the effects can run on this PC.
  - `available`, and `why` not: `Not available on Linux yet` on Linux,
    `This build of Candela has no audio plugin (a development build)` in a Windows build made without it.
  - `busy`: one of the plugin's jobs is running.
  - `outputs`: whether the plugin runs on outputs here, which it does wherever it runs at all. `outputs_why` says why
    not, as `why` does.
  - `demo`: the plugin is only pretended (demo mode). `status` then says so in words, else it's `null`.
- `microphones` and `outputs`: first the input and output devices `GET /api/audio/devices` lists now (`connected`, and
  `default` for the system's default). Listing them opens nothing. Then come those the configuration remembers that
  aren't connected, with the name they were last listed by. While the module isn't installed there are none.
  - `enabled`: the device's effects are on.
  - `settings`: the device's own. Until changed, a microphone has Clean voice's and an output Flat's.
  - `preset`: the preset of its kind that the settings are exactly, else `null`.
  - `noise_strength`, on a microphone only: the strength of its noise removal (`off`, `low`, `medium`, `high`, or
    `custom`).
  - `profile_preset`: the preset a game profile runs on the device now in place of its settings (Game profiles, under
    `/api/audio/apps`), else `null`. `settings` still shows the device's own. A `PATCH` for the device ends the
    profile's preset there until the profile applies again.
  - `muted`, on a microphone: its own mute switch in Windows, read each time this is asked (nothing polls it). `null`
    where it can't be read (not connected, not Windows).
  - `hold_to_talk`: the hotkey of that name mutes the microphone while its key is up, so that mute is no fault.
  - `bluetooth`: it is connected by Bluetooth, where Windows hands its sound over below the 48 kHz noise removal needs.

  A device's settings are kept by its id. Windows can list a microphone or an output under a new id, for example on
  another USB port, after a driver was reinstalled or when it's paired again. If the new id has no settings of its own,
  it takes those remembered under the device's name. Windows' "2- " before the name is ignored. This happens only when
  exactly one remembered device of that name isn't listed and exactly one listed device of that name has no settings.
  The old id is then forgotten. The plugin has to be added again, because Windows keeps it by id. A program's output
  (`/api/audio/apps`) is found the same way.
- `plugin`: Candela's audio plugin on the device, read without changing anything. `null` where the effects can't run
  (`host.available` false) and for an id that isn't a Windows endpoint's.
  - `state`:
    - `not_added`: the plugin isn't on the device.
    - `running`: it is on the device and has reported in since Windows started.
    - `not_loaded`: it is on the device but not running. `cause` says why, and `why` in words: `not_reported`, nothing
      has come from it since Windows started, which is so after every start until an app records from the device or
      plays to it, and no fault; `removed`, Windows took it off again as a driver update does; `moved`, something moved
      it from its place among an output's effects; `switched_off`, the device's "Audio enhancements" are off in
      Windows' settings.
    - `blocked`: the last try found Windows' protected audio keeping the unsigned plugin out. The page explains the
      switch and offers `allow_unsigned`.
    - `refused`: the last job refused or failed, see `message`.
  - `added`: Candela's record of the plugin on this device is there.
  - `result` and `message`: the last job's result for this device when it wasn't `done` (a word of
    `POST /api/micfx/plugin`'s `job.result`), and the same in words. They are kept until the device's next job, while
    the service runs.
  - `slot`: `endpoint` (once for the microphone, raw recordings included) or `stream` (once for each recording app). In
    the stream slot, apps that ask for the raw, unprocessed sound bypass the plugin.
  - `streams`: how many of the plugin's instances run on the device now, while it processes. In the stream slot that is
    one per recording that isn't raw. `null` otherwise and from an older plugin.
  - `processing`: an app records (or plays) through the plugin now.
  - `passthrough`: the plugin passes the sound untouched because of `problem`. `problem` can also say why new settings
    couldn't be read, and the last good ones stay then.
  - `bypassed`: an output's effects are off, so the plugin passes the sound on untouched, as it should.
  - `format`, `rate`, `channels`: the sound the plugin locked on (`float32`, Hz, the channel count), or `null` before it
    reported one.
  - `latency_ms`: the delay the plugin adds.
  - `blocks`: the blocks it took since it locked.
  - `fallbacks`: blocks that went out without the effects because they weren't ready in time. On an output, these were
    passed on untouched after a fault.
  - `noise`: the noise remover (`off`, `light`, `strong`, `wrong_rate`, `not_built` or `failed`), or `null` on an
    output.
  - `last_block_ms`: when the last block went through (ms since 1970), `null` before the first.
  - `offload`: the output's driver can hand playback to the hardware, which then skips the effects.
  - `effect_pack`: Windows' Voice Clarity is linked to the microphone (its effects key names the effect pack). While
    that's on, it most likely takes the place of the plugin. The page tells the user to turn it off for that microphone,
    and a `not_loaded` result's `message` says so too.
  - `switched_off`: the device's "Audio enhancements" are off in Windows' settings. Candela reads this and never changes
    it.
  - `input_peak_db`: a microphone's loudest sample over the plugin's last report (about a second), as it reached the
    plugin before any effect, in dB below full scale. `null` while no app records, on an output and from older plugins.
  - `clipping`: a microphone's sound reached the plugin at full scale in the last 10 seconds, so it clipped before
    Candela. No effect can undo that. The level must come down in Windows or on the microphone, and the page says so.
  - `input_gain_db`: the input gain a microphone's effects run now, in dB. That is the one set, or where the automatic
    level has turned it (for "Auto +12 dB"). `null` while no app records, on an output and from older plugins.
  - `outdated`: the plugin on the device is older than this version's. Each plugin file carries a level, raised only
    when what the plugin does changes, and the one on the device has a lower one or none. Another release with the same
    level doesn't count as older. `add` puts this version's on every
    device that has the plugin, under a new file name, and deletes the old file once Windows Audio runs the new one.
    Setup does the same after an update in an installation for all users (`candela --micfx-host renew`).
  - `noise_health`: whether a microphone's noise removal really works, and not only whether it's on (below). It comes
    once the plugin has reported, and is `null` on an output.
- `devices_error`: why the sound devices couldn't be listed, else `null`. On Linux, outside demo mode, they can't be
  yet.
- `limits`: every value's range, step and unit by its path in the settings (`gate.threshold_db`). All bands of the
  equaliser share `eq.hz`, `eq.gain_db` and `eq.q`. `unit` is `dB`, `Hz`, `ms`, `%` (the click removal's strength), `:1`
  (the compressor's ratio) or empty (Q). Times are in milliseconds, levels in dB, and the gate's threshold, the
  compressor's threshold and the limiter's ceiling in dB below full scale. Three values are a choice instead:
  `noise.mode` (`off`, `light` or `strong`), `gate.mode` (`voice` or `level`) and `low_cut.hz` (one of `low_cut_hz`).
- `output_limits`: the same for an output, with its gain (`gain.db`, -30 to +12 dB) and the equaliser's bands (±12 dB).
  The plugin clamps them there.
- `max_bands`: the most bands an equaliser has (10).
- `saved`: the saved presets, imported from other programs (see below). It is left out while there are none. Each is
  `{"name", "output", "from", "device", "settings", "enabled"}`:
  - `output`: true for an output's, false for a microphone's.
  - `from`: the program and file it came from.
  - `device`: the device it is for, or `null` for any of its kind.
  - `settings`: some of a device's settings, as `PATCH /api/micfx` takes them.
  - `enabled`: whether it turns the effects on or off, or `null` when it leaves them.

`noise_health.state` is one of these:

- `off`: noise removal is off in the settings the plugin runs.
- `idle`: no app records now, so nothing runs.
- `starting`: it's on, with the remover ready or warming up. So it is in the first second of a recording, before any
  sound has passed.
- `working`: it's on, and the remover runs on the sound.
- `not_working`: it's on, but removes no noise. `problem` says why, `message` in words.
- `unknown`: an older plugin, which says only which remover it made.

`noise_health.problem` is one of these:

- `not_built`: the plugin was built without that remover.
- `wrong_rate`: the microphone isn't at 48 kHz. The message says where to set it.
- `load_failed`: the model didn't load.
- `not_loaded`: the remover the settings ask for wasn't made.
- `not_called`: the remover was ready, but didn't run on 3 seconds of sound.
- `not_a_number` or `silent_output`: the remover put out broken sound, or silence for half a second while the microphone
  had sound. It was taken out, and the sound goes on without it.
- `no_audio`: the effects got no sound for 3 seconds while an app recorded, as after a wake or a format change.
- `effects_failed`: the effects failed and the sound passed untouched.
- `not_applied`: the service's own. The plugin runs noise removal off, well after the service wrote settings that have
  it on.

The plugin restarts what it can. For `load_failed`, `not_loaded`, `not_called`, `not_a_number` and `silent_output` it
puts a new remover in place of the old. For `no_audio` and `effects_failed` it makes new effects with the same settings.
`not_built` and `wrong_rate` it only reports. The first restart comes at once and the next after 2 seconds, with the
wait doubling to a minute. After a minute of working noise removal this starts over. `restarts` counts them since an app
started recording. `last_restart` is the last one, else `null`: `at_ms` (ms since 1970), and what it was for (`problem`
and `reason`).

## Changing

`PATCH /api/micfx` (this PC only) saves a device's settings and answers like the `GET`. It takes `{"microphone": id}` or
`{"output": id}` (one device, not both), with an `id` that `GET` lists, connected or not, and any of these:

- `"enabled"`: true or false.
- `"preset"`: a microphone's `off`, `clean_voice`, `broadcast`, or an output's `flat`, `bass_boost`, `clear_voices`,
  `night`. It sets every value.
- `"noise_strength"`, for a microphone: `off`, `low`, `medium` or `high`. It sets the noise removal's mode and
  reductions, over the preset's.
- `"settings"`: some of them, such as `{"gate": {"threshold_db": -40}}`. They are merged over the rest key by key, and
  over those of a preset or a strength in the same change. So
  `{"noise_strength": "high", "settings": {"noise": {"reduction_db": 24}}}` is DeepFilterNet at 24 dB, 40 dB more in
  pauses.

`{"eq": {"bands": […]}}` replaces the whole list (at most ten). Fields a band leaves out take a flat peak's: `on`, 1
kHz, 0 dB, Q 1. A change to one of a microphone's four fixed bands (`{"eq": {"peak_2": {"gain_db": 3}}}`) goes to the
band that stands for it.

A device that is connected keeps the name it is listed by. At most 64 microphones and 64 outputs are remembered, and
another gives 400.

A connected microphone's `"muted"` (`true` or `false`) turns its own mute switch in Windows. It isn't saved with the
device, and a device isn't remembered for it alone. For an output, or a microphone that isn't connected, it gives 400.

When the plugin is on the device, the new settings go to it at once. With an output's `enabled` false, it passes the
sound on untouched. The writes happen in the order of the changes, and each sends the settings saved when its turn
comes.

When something is wrong, nothing changes and `error` says what:

- 400 for other keys, a key that isn't one of its kind's settings', more than ten bands, or a low cut other than 80 or
  120 Hz.
- 400 for a preset of the other kind, a `noise_strength` other than those four, or one for an output.
- 400 for a value outside its limits, for example `micfx.settings.gate.threshold_db must be between -80 and 0 dB` or
  `micfx.settings.eq.bands.2.q must be between 0.1 and 10`. An output's own limits read
  `micfx.settings.gain.db must be between -30 and 12 dB`.
- 422 for a value of the wrong type (`error` names where).

A microphone's change may also carry `"microphone_gain_db"`, the microphone's own gain in dB. Candela sets it in one of
two places (`gain.place` of a [measurement](microphone-tests.md#set-up-by-measuring)):

- Windows' level for the microphone (its endpoint volume, kept within its range)
- the gain of an Elgato Wave whose driver Candela runs and that lets it be written (Wave XLR, XLR Dock, Wave Neo)

Where Candela doesn't set the gain (a Wave:3's or Wave:1's dial, Wave Link running, a microphone without a level), this
gives 400 and nothing changes. So does a value that isn't a number of dB, or one for an output. The settings in the same
change are checked first, and taken back when the gain can't be set. The gain isn't kept with the device's settings: the
page's Undo sends the value from before.

## The Volume

One control is enough for a microphone's level. With `input_gain.auto` on it is `input_gain.target_db`, how loud the
voice comes out (-36 to -10 dBFS). With it off it is `input_gain.db`, the gain by hand (-24 to +36 dB).
`plugin.input_gain_db` says where the automatic level has turned it.

## Saved presets

To use a saved preset, send its `settings` (and its `enabled`, when not `null`) with `PATCH /api/micfx` for a device of
its kind. It sets what it holds and leaves the rest.

`DELETE /api/micfx/saved` (this PC only) with `{"name"}` forgets one and answers like the `GET`, or gives 404 when there
is none of that name. At most 64 are kept, with names of at most 64 characters.

## Audio settings from other programs

Candela can import equalisers and audio settings that these programs saved:

- Equalizer APO: its `config.txt` and what it includes, where its registry key says, and Peace's
- AutoEq files
- SteelSeries Sonar: its database, read from a copy in memory with its `-wal` file, never the live file
- Logitech G HUB: `settings.db`, the same way
- Solaar: `config.yaml`
- EasyEffects: its output and input presets (the first equaliser that isn't bypassed; when all are, the first, switched off)

The files are only read. The programs are never started, stopped or asked anything, and nothing is written to a device.
Both routes work from this PC only (403 otherwise).

- `GET /api/audio/import` answers `{"searched", "programs", "located", "unknown", "outputs", "inputs", "after"}`.
  `?folder=` adds one more folder or file: an AutoEq file, a `.peace` file, an EasyEffects preset or a `config.txt`.
  - `programs`: by program (`equalizer_apo`, `peace`, `autoeq`, `sonar`, `ghub`, `solaar`, `easyeffects`), each
    `{"program", "program_name", "note", "files"}`. Each file is
    `{"program", "path", "file", "modified", "version", "notes", "items"}`, or has a `problem` when it can't be read.
  - Each item is
    `{"key", "name", "target", "labels", "problem", "importable", "settings", "enabled", "match", "lines", "notes"}`:
    - `target`: `output` or `microphone` (Candela's effects, importable as a saved preset), `headset` (a headset's own
      settings, only shown, with `pointer` saying where to set them) or `listed` (nothing of it fits Candela).
    - `settings` and `enabled`: what the saved preset would hold.
    - `lines`: the translation, each `{"found", "from", "candela", "quality", "why"}` with `quality` `exact`,
      `approximate` or `left_out`.
    - `match`: `{"device", "name", "sure", "why"}`, a suggestion only. It is sure by Equalizer APO's endpoint GUID or a
      headset's serial. By name, or for the only device that fits, it says "check". With none the user picks.
  - `located`: programs whose files were found but whose format isn't known (iCUE 5's equaliser presets, Razer Synapse),
    `{"program_name", "path", "why"}`.
  - `unknown`: the programs Candela can't read yet, in words.
  - `outputs` and `inputs`: this PC's sound devices (`{"id", "name", "equalizer_apo"}`) for the pickers.
  - `after`: what to do about the other program afterwards.
- `POST /api/audio/import` with `{"items": [{"path", "item", "name", "device"}], "folder"}` (at most 64 items) reads
  each file again and saves each output's or microphone's item as a saved preset. Nothing is applied.
  - `device` is the device's id, or `null` for any. The name is the item's (else the other program's), cut to 64
    characters, with " (2)" on a clash.
  - It answers `{"ok", "saved", "results"}`, each result `{"path", "item", "ok", "name", "output"}` or
    `{"ok": false, "error"}`.
  - 400 when no item could be saved (the errors joined), for an empty or too long list, a headset's or listed item, a
    device Candela doesn't list now, or a file the search doesn't find.

## Putting the plugin on a device

`POST /api/micfx/plugin` (this PC only, Windows) runs one of the plugin's jobs for a microphone or an output. It takes
`{"microphone": id, "action": …}` or `{"output": id, "action": …}` with the id of a Windows recording or playback
device, as `GET` lists it. Candela's helper does the job with administrator rights, which Windows asks the user for
first, and only then. The actions:

- `add` puts the plugin on the device. It keeps the driver's own effects and records what was there, so that removing
  the plugin puts exactly that back.

  Candela tries the endpoint slot first, and the stream slot when the endpoint slot can't be used or doesn't process. It
  restarts Windows Audio and checks that the plugin processes. On a microphone an app's stream is opened for a moment,
  its sound never read. On an output silence plays for up to 3 seconds, and the plugin must report processing at the
  output's mix format. Then the device's settings go to the plugin.

  Everything is put back at once when nothing processes. The same happens on an output when Windows can't play to it, or
  when the driver's effects, the output's format or the default output aren't as before afterwards. An output is refused
  before anything changes when another program's effects are on it, when it is set to a coded format, or when Candela
  doesn't understand its effects key.
- `allow_unsigned` is offered when `add` found Windows' protected audio keeping the plugin out (`state` `blocked`). It
  records Windows' protected-mode value as found (absent, 0 or 1; one record for microphones and outputs) and sets it to 1.
  Windows then loads audio plugins that Microsoft hasn't certified, Candela's included. After that it adds the plugin as
  `add` does.

  The value goes back exactly as found when the plugin is removed from the last microphone or output, or at once when
  this add doesn't work and no device has the plugin. Nothing else sets it, and no other security setting is ever
  changed.
- `remove` puts the device's effects back as recorded and restarts Windows Audio. After the last microphone or output,
  the plugin's registration, files and keys go too, and the protected-mode value goes back as found.

When the job has run, it answers like the `GET`, with `job`:
`{"microphone": id, "action": "add", "result": "done", "message": "Done"}` (`"output": id` for an output). `message`
says the result in words. `result` is `done`, or why not:

- `failed`: everything was put back.
- `equalizer_apo`: Equalizer APO is on that device.
- `not_checked`: no stream could be opened to check, because another app holds the device.
- `no_plugin`: `candela_apo.dll` is missing or not this build's.
- `effects_off`: the device's "Audio enhancements" are off in Windows' sound settings.
- `not_understood`: the plugin is on the device without Candela's record of it.
- `old_windows`: Windows is older than Windows 10 version 1803.
- `add_on`: another program's effects are on the output. `message` names the program where it can be read.
- `coded_format`: the output is set to send a coded format, such as Dolby or DTS.
- `playback_failed`: Windows couldn't play to the output with the plugin on it.
- `not_as_before`: the plugin ran, but the output's other effects, its format or the default output changed.
- `no_effects_key`, `settings_framework`, `no_usable_slot`, `blocked`, `not_loaded`, `no_endpoint`, `unsafe_folder`,
  `switched_off`, `no_audio_key` or `usage`.

A job can take a minute or more, because the prompt waits for the user and Windows Audio restarts up to three times. One
runs at a time, and another meanwhile gives 409. A declined permission prompt gives 400 (`error`), and nothing changes.
Where the plugin isn't available it gives 400 with `host.why`. These give 400 as well: an `action` other than `add`,
`remove` or `allow_unsigned`, other keys, or an id that isn't a device of the kind named (a recording device's for
`microphone`, a playback device's for `output`).
