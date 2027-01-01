# Audio mixes

Audio mixes are channels of sound mixed into a real microphone. Every app that records it (OBS, Discord, a browser) gets
your voice and the mix together, without a driver or a virtual device on Windows. They come with the Audio effects
module (`micfx`). The stream mix goes out through Candela's audio plugin on that microphone, which adds it after its
effects. On the Audio page they are under Programs and Stream. They are experimental.

A channel is one of these:

- `{"kind": "app", "exe": "spotify.exe"}`: one program's sound, with that of the programs it started. Windows' process
  loopback captures it, on Windows 10 2004 (build 19041) or newer.
- `{"kind": "output", "id": …}`: everything an output plays.
- `{"kind": "input", "id": …}`: another input, such as another microphone or line-in.

Only the programs the user adds are captured, and Candela's own programs never are.

Each channel has a stream fader, which sets how loud it is in the stream mix. A program's channel also has a monitor
fader, which sets how loud you hear it. Each is `{"level": 0..1, "muted": bool}` with a linear level: 1 is as it plays,
0 is silent.

The monitor level is the program's own volume in Windows' Volume mixer (its audio session's), and the program keeps
playing to your output as before. When the user changes that volume in the Volume mixer, it becomes the channel's
monitor level and is saved: once it has stood still for 3 s, and always before a mute, another change of the mixes and
the service's stop, whether the page is open or not. Process loopback records after that volume, so Candela multiplies the capture by stream / monitor, at
most 1000 times, to keep the stream level independent of it.

"Stream only" means the monitor is muted or at 0. Candela then sets the program's volume to −60 dB (0.001), which is
near silent but not muted, so the stream still gets its sound. Where Windows only gives 16-bit capture, a program's
volume stays at −20 dB at least.

Windows keeps a program's volume for its next run. Candela therefore notes each volume in a journal next to the settings
(`audio-mixes-journal.json`) before it changes it, and puts it back in these cases:

- The channel is removed.
- The mixes stop, because the module is removed or the service stops.
- The service starts again after a crash.
- Candela is uninstalled. The uninstaller runs `candela.exe --restore-mixes` as the user. Removed for all users from
  Windows' Installed apps, it runs with administrator rights and can't, so its last page says, when the journal is
  there, that programs may still have a mix's volume.

A volume the user has changed since stays as the user set it. A program that isn't running gets its volume back once it
runs and Candela starts.

The mixes never change Windows' per-app output choices. Choosing a program's output with `PATCH /api/audio/apps/{exe}`
is another feature. Another way of monitoring, where a program is moved to a silent output and played back by Candela,
is not built.

## The echo guard

A program that records the microphone can't be a channel, because everyone it sends your voice to would hear themselves.
`POST` refuses it. If a channel's program starts recording the microphone later, the channel is `held_back` until it
stops.

An output channel carries everything that plays on that output. It is `held_back` while a program that records the
microphone has sound open on it (`why` names the program). The microphone the stream mix goes out of can't be an input
channel.

## How the mix reaches the plugin

There is one shared-memory ring per microphone, which the service writes and the plugin reads (`ring`, `plugin_mix`). It
can be made in two ways:

1. The service makes `Local\CandelaMix.<id>` in the user's session, and the plugin opens it by that session's name
   (`ring.route` `local`, `plugin_mix.route` `session`). SYSTEM and the user have all access, Local Service and the
   Windows Audio service can map it for reading and writing, and nobody else can. It has medium integrity, so sandboxed
   programs can't reach it.
2. Where that fails, the plugin makes `Global\CandelaMix.<id>` itself (map read and write for signed-in users), and the
   service opens it (`global`, `engine`).

The service logs which one worked and why another didn't. The plugin reports its side (`plugin_mix.route`,
`plugin_mix.error`) and what the audio engine's token is (`plugin_mix.engine`: integrity level, AppContainer,
restricting SIDs, account and enabled privileges). The service logs the token once.

Without a ring, or with one that is stale or invalid, the microphone's sound passes unchanged. The plugin never waits
for the mix. The mix is written about 15 ms ahead of the plugin, and only while an app records the microphone
(`ring.reading`). A limiter keeps voice and mix under full scale.

## Into a virtual cable

On Windows the stream mix can also go into VB-Audio's VB-CABLE instead of being added to the microphone. Apps then
record it from the cable's other end ("CABLE Output") as a microphone of its own, and the real microphone stays as it
is. VB-CABLE has to be installed (the Virtual cable module, see [Modules](modules.md#modules)); Candela never downloads
or installs it.

The service plays the mix into the cable itself. It captures the microphone as every app records it, so after the
effects of Candela's audio plugin when the plugin is on it. It mixes that with the channels at their stream levels and
plays the sum into "CABLE Input", with a shared-mode WASAPI stream at the cable's rate, kept 20 ms ahead. The cable's
clock paces the mix. Every capture, the voice too, is held to it by the same drift control the ring uses. The plugin is
not needed for this. It adds nothing to the microphone meanwhile, and no ring is written.

The plugin couldn't do this job. It runs inside Windows' audio engine on one device's stream and can't open another
device. Putting it on the cable's own endpoint would need Windows' permission and an audio restart for another maker's
driver, and the voice would still be on the real microphone, out of its reach.

The delay is the microphone's capture period, the voice's 20 ms buffer, the 20 ms lead and VB-CABLE's own buffer (set in
VB-Audio's control panel). While the mix goes into the cable, neither of its ends can be a channel, and a program
recording "CABLE Output" is held back like one recording the microphone.

On Linux the plan is PipeWire virtual devices without any privilege: one virtual output per channel that programs can be
moved to, and the stream mix as a virtual microphone. `pipewire` lists them. The connection that would create them isn't
built yet, so the state there is `unavailable` and nothing is created. Candela never writes PipeWire's or WirePlumber's
files.

## Asking

`GET /api/mixes` also answers while the module isn't installed, but then `installed` is false and nothing else is of
use:

```json
{ "installed": true, "backend": "windows", "app_capture": true, "app_capture_why": null, "build": 26100,
  "microphone": { "id": "{0.0.1.00000000}.{…}", "name": "Microphone (Wave:3)", "connected": true },
  "channels": [
    { "id": "spotify", "name": "Spotify", "source": { "kind": "app", "exe": "spotify.exe" }, "kind": "app",
      "stream": { "level": 0.6, "muted": false }, "monitor": { "level": 0.3, "muted": false },
      "state": "running", "why": null, "capture": "float32", "session_level": 0.3,
      "ppm": 12.5, "fill_ms": 20.1, "underruns": 0, "dropped": 0 },
    { "id": "speakers", "name": "Speakers", "source": { "kind": "output", "id": "{0.0.0.00000000}.{…}" }, "kind": "output",
      "stream": { "level": 1, "muted": false }, "monitor": null, "state": "running", "why": null,
      "capture": null, "session_level": null, "ppm": -3.0, "fill_ms": 19.8, "underruns": 0, "dropped": 0 } ],
  "stream_mix": { "state": "added", "text": "Stream mix is added to Microphone (Wave:3)." },
  "ring": { "route": "local", "name": "Local\\CandelaMix.…", "error": null, "reading": true, "rate": 48000,
            "channels": 1, "limiting": false, "underruns": 0, "jumps": 0 },
  "plugin": { "state": "running", "added": true, "…": "as a microphone's plugin in GET /api/micfx" },
  "plugin_mix": { "route": "session", "error": "", "mixing": true, "underruns": 0, "jumps": 0,
                  "engine": "integrity 0x4000; app container no; restricted no; user S-1-5-19; privileges …" },
  "problem": null, "pipewire": null,
  "inputs": [ { "id": "{0.0.1.00000000}.{…}", "name": "Microphone (Wave:3)", "default": true } ],
  "outputs": [ { "id": "{0.0.0.00000000}.{…}", "name": "Speakers", "default": true } ],
  "devices_error": null, "max_channels": 16, "max_name": 64,
  "output": "microphone",
  "cable": null,
  "cables": [ { "id": "{0.0.0.00000000}.{…}", "name": "VB-CABLE", "family": "vb_cable",
                "playback": { "id": "{0.0.0.00000000}.{…}", "name": "CABLE Input (VB-Audio Virtual Cable)" },
                "recording": { "id": "{0.0.1.00000000}.{…}", "name": "CABLE Output (VB-Audio Virtual Cable)" } } ],
  "cables_offered": true, "cables_error": null, "cable_status": null }
```

- `output`: where the stream mix goes out of, `microphone` (the plugin adds it) or `cable`.
- `cable`: the virtual cable chosen, with `id` (its playback end's), `name`, `playback`, `recording` and `connected`
  (found now). It is kept while the mix goes out of the microphone again.
- `cables`: the virtual cables found with both ends, VB-CABLE first. `family` is what the Modules page's Virtual cable
  says. `cables_offered` is false where none are looked for (not Windows), and `cables_error` is set when Windows
  couldn't list them.
- `cable_status`, while the mix goes into a cable:
  `{"state": "running" | "waiting" | "failed" | "resting", "why", "rate", "voice": "running" | "none" | "waiting" | "failed", "voice_why", "lead_ms", "underruns"}`.
- `stream_mix.state`, with `text` saying it in words:
  - `added`: an app records the microphone and gets the mix.
  - `idle`: the mix is added whenever an app records the microphone, but none does now. Into a cable: it goes in
    whenever a program records the cable's other end, and none does now.
  - `no_microphone`: no microphone is chosen.
  - `no_plugin`: Candela's audio plugin isn't on the microphone. Add it in the microphone's settings on the Audio page.
  - `plugin_not_loaded`: the plugin hasn't started yet on the microphone.
  - `plugin_refused`: the plugin isn't working on the microphone.
  - `no_channels`: there is no channel yet. Into a cable, there is neither a microphone nor a channel.
  - `unreachable`: the ring can't be shared with the plugin. `ring.error` or `plugin_mix.error` says why.
  - `failed`: see `problem`.
  - `unavailable`: no mixes here (Linux, or a system the backend can't run on).
  - `cable`: "Stream mix plays into VB-CABLE: programs record it from CABLE Output (VB-Audio Virtual Cable)."
  - `no_cable`: the chosen cable isn't there.
- A channel's `state`:
  - `running`.
  - `waiting`: its program isn't running or plays nothing yet, or its device isn't there.
  - `held_back`: its program records the microphone, or a program that does plays on this output (`why`).
  - `failed`: Windows refused to capture it (`why`).
  - `unsupported`: this Windows can't capture one program.
  - `not_recordable`: the program plays but its capture stays silent, as with a call's audio or protected content.
  - `resting`: for 30 seconds nobody heard the stream mix (no program recorded the microphone or the cable's other
    end, and the Mixer's meters weren't open), so the captures and the cable's playback are closed. They open again as
    soon as a program records, within about half a second. Where Windows can't tell who records, they stay open.
- A channel's `capture` is `float32` or `pcm16`, and `session_level` is the program's volume in Windows now. `ppm` is
  the clock-drift correction and `fill_ms` the buffer's fill.
- `app_capture`: false where one program's sound can't be captured (before Windows 10 2004), with `app_capture_why`.
  Outputs and inputs still can be.

`GET /api/mixes/levels` gives the peaks since the last read:
`{"channels": {"spotify": 0.62, "speakers": 0.4}, "mix": 0.7}`. They are on the meters' decibel scale, where 0 is −60
dBFS or less and 1 is full scale. The page asks about ten times a second while it shows them.

`GET /api/mixes/programs` gives the programs with sound open now, for adding one:
`{"programs": [{"exe": "spotify.exe", "name": "Spotify", "playing": true, "records_microphone": false}]}`. One with
`records_microphone` can't be added.

## Changing

Changes work from this PC only (other computers get 403). While the module isn't installed they give 404 with `error`
`audio mixes come with the Audio effects module, which is off (Modules page)`. Each answers like `GET /api/mixes` and is
saved in the configuration's `mixes`.

- `PATCH /api/mixes` takes either or both of these:
  - `{"microphone": id}`, a recording device's id or `""` for none: the microphone the stream mix goes out of. With a
    cable it is your voice in the mix. A microphone that isn't connected, or is an input channel, gives 400.
  - `{"output": "cable"}` sends the stream mix into a cable, `{"output": "microphone"}` out of the microphone again.
    `"cable": id` may name the cable by its playback end's id from `cables`. Without it, Candela takes the one chosen
    before, else VB-CABLE, else the first found. It gives 400 when no cable is installed (the error names VB-Audio's
    page), when the cable has only one end, when one of its ends is a channel, or where cables aren't looked for.
- `POST /api/mixes/channels` with `{"source": {…}}` and optionally `"name"` (at most 64 characters, else the program's
  or the device's name) adds a channel. Its `id` comes from the name. Its stream fader starts full, and a program's
  monitor fader at its volume in Windows now.
  - 409 when the source is a channel already.
  - 400 for a program that records the microphone, for Candela itself, and for a program where one program's sound can't
    be captured.
  - 400 for a device that isn't connected, the microphone itself, an end of the cable the mix goes into, or a 17th
    channel.
- `PATCH /api/mixes/channels/{id}` with `"stream"` and/or `"monitor"` (`{"level": 0..1}`, `{"muted": bool}` or both)
  and/or `"name"`. A monitor level for an output's or an input's channel gives 400, and an unknown id 404.
- `DELETE /api/mixes/channels/{id}` removes the channel. A program's volume in Windows goes back to what it was before
  Candela changed it, unless the user changed it since.

## In demo mode

With `--demo` the mixes are pretended (`backend` `demo`): nothing is captured and no volume on the PC changes. There are
four programs with moving meters. War Thunder (`aces.exe`) and Spotify play, Firefox is quiet, and Discord records the
microphone, so it is held back. The stream mix is added to the microphone once the pretended plugin is on it.

The demo also pretends VB-CABLE is installed (`CABLE Input` and `CABLE Output` among its sound devices), so the stream
mix can be sent into it.
