# Test recordings, who hears the microphone, measuring

What the Audio page offers beside the [effects](audio-effects.md) themselves.

## Test recordings

A test recording is five seconds from a microphone as every app gets them, so after Candela's effects, to hear what they
do. It works from this PC only (every route refuses other computers with 403) and with the module installed. One
recording or playback runs at a time, and another meanwhile gives 409.

On Windows the microphone needs Candela's audio plugin on it (else 400). Without the plugin, `"plain": true` records the
microphone as it is, without Candela's effects (400 where the plugin is on it). In demo mode a pretended microphone
records a made-up voice over noise, with less noise with its effects, and opens no sound device. Elsewhere there are no
test recordings yet (`available` false, `why`).

The takes stay in the service's memory and go only to this PC. They are dropped after 10 minutes, at the next recording,
or by `DELETE`, whatever page is open.

- `POST /api/micfx/test-recording` with `{"microphone": id}` starts the recording and answers the status at once. These
  are optional:
  - `"seconds"`: 1 to 10, 5 without.
  - `"play_on"`: an output's id as `GET /api/audio/devices` lists it, or `"default"`. The takes are played there once
    recorded.
  - `"compare": true`: a second take straight after the first, with the microphone's effects off, so say the same thing
    twice. It needs the microphone's effects on (400 otherwise). The service writes the plugin's settings with the
    effects off, so every app recording that microphone gets it untouched for those seconds. Then it writes them back as
    configured, also when the take fails or is stopped, and at the next start if the service stopped in between.
  - `"plain": true`: one take named "Without Candela's effects" (`plain`). It can't be combined with `compare` (400).

  A microphone that isn't a Windows recording device, a `seconds` outside its range, other keys or values of the wrong
  type give 400.
- `GET /api/micfx/test-recording`:
  `{"available": true, "why": null, "state": "ready", "microphone": id, "phase": null, "playing": null, "seconds": 5.0, "compare": true, "plain": false, "elapsed_ms": null, "takes": [{"id": "effects", "name": "With effects", "seconds": 5.0, "rate": 48000, "peak_db": -11.8, "url": "/api/micfx/test-recording/effects.wav?recording=3"}, {"id": "effects_off", "name": "Effects off", …}], "error": null, "expires_in_ms": 598000}`.
  - `state`: `idle`, `recording`, `playing` (`playing` names the take), `ready` or `failed`. `error` says in words what
    failed: the microphone sent no sound, the recording was stopped, …
  - `phase`: the take being made while recording, `effects`, `effects_off` or `plain`. `elapsed_ms` counts since it
    began.
  - `peak_db`: the take's loudest sample in dB below full scale, or `null` for silence.
  - `url`: each recording's takes have their own (`?recording=` its number), so a player never keeps an earlier one.
- `GET /api/micfx/test-recording/{take}.wav` (`effects.wav`, `effects_off.wav`, `plain.wav`): the take as a WAV file for
  the page's player (16-bit PCM, one channel, at the microphone's rate). `Cache-Control: no-store`; 404 without the
  take.
- `POST /api/micfx/test-recording/play` with `{"take": "effects" | "effects_off" | "plain", "output": id | "default"}`:
  plays the take on that output and answers the status at once (`playing`). 404 without that take.
- `DELETE /api/micfx/test-recording`: stops what runs and drops the takes. A comparison's settings are written back. If
  the service stops during a comparison's take without effects, it writes the effects back before it goes.

## Who hears this

`GET /api/micfx/listeners?microphone=<id>` says which programs record from that microphone now, and whether their sound
goes through Candela's effects. It works from this PC only, with the module installed:
`{"microphone": id, "listed": true, "why": null, "programs": [{"exe": "Discord.exe", "name": "Discord", "icon": "/api/audio/apps/discord.exe/icon?v=…", "through": "effects", "chat": true}], "elsewhere": [{"exe", "name", "icon", "chat", "input": id, "input_name": "Wave Link Stream", "plugin": "can_add", "plugin_why": null, "via": null}], "wavelink": {"running": true, "records": "effects"}}`.

- `programs`: Windows' active recording sessions on the microphone, one per program, without Candela's own.
  - `through`:
    - `effects`: the plugin processes the microphone. In the endpoint slot every shared-mode recording gets the effects,
      raw ones included.
    - `some`: in the stream slot, fewer of the plugin's instances run than programs record. A raw recording skips the
      plugin, and which one it is isn't known.
    - `around`: the program has recorded for 3 seconds while the plugin processes nothing. It uses exclusive mode or
      another way past Windows' audio effects.
    - `checking`: still within those 3 seconds.
    - `no_plugin`: Candela's plugin isn't on the microphone.
    - `effects_off`: the microphone's effects are off.
    - `paused`: off for a moment, for a measurement or a comparison take.
    - `passthrough`: the plugin passes the sound untouched (`problem` in `GET /api/micfx`).
  - `chat`: one of the chat programs Candela knows (Discord, Teams, Zoom, Slack, TeamSpeak, Mumble). Its own noise
    suppression, echo cancellation and automatic gain can be turned off.
  - `icon`: as `GET /api/audio/apps` gives it, or `null`.
- `elsewhere`, only while the microphone's effects are on: programs recording from another input and not from this one.
  Wave Link itself is left out.
  - `plugin`: how Candela's plugin stands on that input. `added` means it runs with that input's own settings. `can_add`
    means the add job's own checks pass, read without changing anything; whether Windows then runs it is only known once
    it is added. The others are `cannot_add` (`plugin_why` in words) and `unknown`.
  - `via`: `wavelink` when Wave Link records this microphone and that input is one of Wave Link's ("Wave Link …"). The
    program then gets this microphone through Wave Link, as `wavelink.records` says.
- `wavelink`: `running` (Wave Link records or plays) and `records` (how its own recording of this microphone stands, a
  `through` word, or `null`).
- `listed`: false, with `why`, where Candela can't read which programs record (not Windows, outside demo mode).

A missing `microphone` gives 400.

## Set up by measuring

Candela measures four seconds of the room, then six of the voice, both before any of its effects, and says what to set
from them. Nothing changes until the page applies the result with `PATCH /api/micfx`. It works from this PC only, with
the module installed, where test recordings can be made. One measurement runs at a time, and never together with a test
recording (409 either way).

- `POST /api/micfx/measure` with `{"microphone": id}` starts and answers the status at once. Other keys give 400.

  A microphone with the plugin and its effects on is measured with them off (`bypass`). The plugin gets its settings
  with the effects off for those seconds, so every program recording the microphone hears it untouched meanwhile. They
  go back as configured when the measurement ends, fails or is stopped, and at the service's next start if it stopped in
  between.
- `GET /api/micfx/measure`:
  `{"available": true, "why": null, "state": "done", "microphone": id, "bypass": false, "elapsed_ms": null, "phase_ms": null, "quiet_ms": 4000, "voice_ms": 6000, "result": {…}, "problem": null, "error": null}`.
  - `state`: `idle`, `quiet` (the room), `voice`, `done` or `failed`.
  - `problem`, when it failed: `silent` (only silence came), `no_voice` (no voice stood out of the room), `too_short` or
    `failed`, with `error` in words.
  - `elapsed_ms` and `phase_ms`: how far through the part now, and its length.
  - `result` stays 10 minutes.
- `result`:
  `{"levels": {"room_db", "voice_db", "voice_peak_db", "max_peak_db", "voice_seconds", "clipped"}, "advice": {"distance_db", "too_far", "gain_change_db", "gain_to_db", "gain_short_db", "noise_strength", "target_db", "gate_on", "gate_threshold_db"}, "gain": {"place", "name", "now_db", "min_db", "max_db"}, "apply": {"settings": {"input_gain": {"on": true, "auto": true, "target_db": -20}, "gate": {"on": false}}, "noise_strength": "medium", "microphone_gain_db": 15}}`.
  - `levels`: in dBFS before any effect, the room's (median), the voice's (its loudness while talking) and its peaks.
  - `too_far`: the voice is less than 10 dB over the room. No setting fixes that: the microphone has to come closer.
  - `gain_change_db`: how far the microphone's own gain should move so the voice peaks near -12 dBFS (0: leave it).
  - `gain_to_db`: where a gain that Candela sets goes, within its range.
  - `gain_short_db`: what the range leaves of the move. The automatic volume makes it up.
  - `noise_strength`: `low` from 30 dB apart, `medium` from 20, else `high`.
  - `gate_on` and `gate_threshold_db`: where a gate would sit. It opens between the room and the voice as the gate hears
    them (after the volume, before noise removal), and is off when they are too close. Apply leaves the gate off all the
    same, because the noise removal's expander (`noise.expand_db`, part of the strength) quiets the pauses.
  - `gain.place`:
    - `windows`: Windows' level for the microphone.
    - `device`: an Elgato Wave's gain, through Candela's driver. `name` is the device.
    - `dial`: a Wave:3's or Wave:1's dial. The user has to turn it, because Candela doesn't.
    - `wavelink`: Wave Link runs and keeps the gain, so it has to be set there.
    - `unknown`.
  - `apply`: what `PATCH /api/micfx` takes besides the microphone. `microphone_gain_db` is there only where Candela sets
    the gain.
- `DELETE /api/micfx/measure`: stops a measurement (the effects come back) and forgets the result.

In demo mode the takes are made up (a room's hiss, a quiet voice in it) and Windows' level for a microphone is pretended
(-10 to +30 dB, from 0).

## In demo mode

The demo has made-up sound devices (`--demo` where the system's can't be listed: Linux). `GET /api/audio/devices` then
lists three outputs (`demo-out-speakers`, the default, `demo-out-headset`, `demo-out-monitor`) and three inputs
(`demo-in-mic`, the default, `demo-in-headset`, `demo-in-line`) with moving levels. The plugin is only pretended
(`host.demo`, `host.status`; `outputs` true), and nothing on the PC changes. Outside the demo there are no demo devices
and no pretended plugin.

A job takes about a second, on outputs too (`job` names the `output`):

- `add` puts the plugin on (`running`, `processing`). A microphone then has a `latency_ms` of 56 ms, its `noise` as its
  settings ask, `noise_health` `working` (or `off`) and an `input_peak_db` of -14 dB. Its `input_gain_db` is the gain
  set, or the automatic level's for a voice at -26 dBFS.
- `remove` takes it off.
- `allow_unsigned` adds it where `add` was kept out. `demo-in-headset` is kept out as by Windows' protected audio
  (`blocked`) until `allow_unsigned` has been used once, so the page's button for it can be tried.

A device the demo doesn't list gives `no_endpoint`.
