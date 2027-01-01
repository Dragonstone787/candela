# Signals and thresholds

A signal is a value with a name. Sensors, games and your own scripts publish them; lighting, fan curves, screens and
alerts follow them.

## Signals

`GET /api/signals` returns `{"signals": {"cpu.temp": 54.2}, "catalog": [{"name",
"description", "unit", "range": [a, b]}], "sensors": [{"name": "sensor:nvml/pci-1-0-0/temp",
"hardware": "NVIDIA GeForce RTX 5090", "part": "ROG Astral GeForce RTX 5090 OC",
"part_key": "gpu:pci-1-0-0", "label": "GPU core", "kind": "temperature",
"unit": "°C", "min": 31.0, "max": 78.5}], "from": {"gpu.temp": ["sensor:nvml/pci-1-0-0/temp"]}}`.

`sensors` says what each `sensor:<id>` signal is, in the hardware monitor's order, so pickers can name the signals and
group them by their part of the PC (Hardware monitor, "Parts"). Devices' update rates are always in it, whatever the
Monitor page shows. `min` and `max` are the lowest and highest value seen since the sensor appeared (or the last reset),
for ranges such as a fan's highest speed.

`from` says which sensors each friendly signal that has a value is read from now, as the service chooses them: the one
it takes, the highest of a maximum, every one of an average or a sum. A picker shows a friendly signal and its sensor
as one reading by it, without rules of its own.

They aren't kept either: alerts, calculated sensors and the sensor history refuse them (400), the game log leaves
the game out, and `GET /api/quick`, Home Assistant and a screen's hardware-monitor slots show no value for them.

### Signals go stale

`signals` holds fresh values only. A signal that isn't updated within its lifetime is left out here and reads as missing
everywhere: bindings use their `fallback`, LCD dashboards show no value, and thresholds wait for it. The lifetimes are:

- Sensor readings, LCD screens' readings and other values Candela measures: 10 s. They are written every second.
- Game and adapter values: 30 s, or three poll intervals for a source polled more slowly. A running integration
  republishes everything at every poll, and removes its signals when it stops.
- Pushed values: 30 s, or their `ttl`. A fan curve and a calculated sensor take them for that whole time, while a
  hardware reading counts there for 3 s only.

### Setting signals

`POST /api/signals` with `{"name": value, ...}` sets signals from scripts or other tools, for example
`{"stream.viewers": 12, "obs.recording": 1}`. It returns `{"ok": true, "set": 2}`.

- Values must be finite numbers, not strings or booleans. Names have 1 to 128 characters. A request with an invalid
  entry sets nothing (400).
- `"ttl": 600` sets how many seconds the values stay fresh unless pushed again: 0.1 to 86400, default 30 (`null` too). A
  bad one gives 400 `ttl must be a number of seconds from 0.1 to 86400` and sets nothing. `ttl` doesn't count as a
  signal, and no signal can be called `ttl`.
- A request may have at most 256 signals. Pushes can't grow the signal list beyond 4096 signals, and stale ones don't
  count. Game integrations count against the same 4096. Beyond that limit their new names are left out (logged once in
  the game log), while the values they have keep updating.
- A push from another computer that names a hardware reading (`sensor:*`, the friendly aliases, LCD screens' readings)
  gets 403 and sets nothing, since the fans and the too-hot check follow them. While an enabled alert may shut down or
  suspend the PC, the same goes for a signal such an alert watches, also through calculated sensors. Signals under names
  of their own stay open to other computers, and a fan curve may follow them. This PC's own scripts may push anything.

### Names

Every sensor is also a signal named `sensor:<id>`. The sensor sources add friendly aliases (such as `cpu.temp`,
`gpu.temp` and `gpu.power`). Games publish their own signals (for example `wt.*` for War Thunder), and LCD screens their
readings (`aio.coolant_temp`, see [LCD screens](lcd-screens.md)). For building bindings, the catalog lists the friendly,
game and LCD signals with their typical ranges. It also has:

- the sound: `audio.level`, `audio.peak`, `audio.beat`, `audio.bass`, `audio.mid`, `audio.treble` and `audio.band.0` …
  `audio.band.15`, all 0..1, and `media.playing` (0 or 1), see [Sound and the song playing](sound.md)
- on Windows, `game.fps` and `game.frame_time` (ms) while the frame rate is measured, and with Windows' graphics events
  the lows `game.fps_low_1` and `game.fps_low_01`, see [On-screen display](on-screen-display.md)
- what the whole PC draws: `pc.power` (W), and `pc.power_measured`, 1 when power supplies report their output and 0
  when it is the processor and every graphics card added up, as Monitor's Power panel counts it
- with the Coding agents module, `agents.waiting`, `agents.working` and `agents.done` (0 or 1), see [Coding
  agents](modules.md#coding-agents)

## Thresholds

A threshold fires an event when a signal crosses a value. When `gpu.temp` rises above 80, for example, it fires
`gpu_hot`, and the reactions of every profile can use that event. The rules are global, like the game integrations, and
saved in the configuration as `thresholds`. They are checked as values come in, so they cost nothing while no rule
exists or their signals are quiet.

A rule on a sound value (`audio.*`, such as `audio.beat`) fires at most 3 times a second. When an enabled reaction of
the profile plays on its event, the sound is listened to even without an audio layer. The Effects page offers two such
rules ready made: "On the beat" (`audio.beat` above 0.5, `on_beat`) and "When the music starts" (`audio.level` above
0.15, `music_starts`).

`GET /api/thresholds`:

```json
{ "thresholds": [ { "enabled": true, "signal": "gpu.temp", "above": 80.0, "hysteresis": 3.0, "event": "gpu_hot" } ],
  "status": [ { "value": 83.5, "above": "tripped", "below": null } ] }
```

`status` follows the rules' order. `value` is the signal's fresh value, or `null`. Each side (`above` and `below`) has
one of these states:

- `armed`: a crossing fires.
- `tripped`: it fired, or the value was already past the line when first seen. It waits for the value to come back by
  `hysteresis`.
- `null`: there is no such side or no value, or the rule is off.

A side that is `tripped` with a fresh value is the event's state: a reaction with `hold` set to the rule's event lasts
while it is (see `hold` under Scenes).

`PUT /api/thresholds` with `{"thresholds": [ … ]}` replaces every rule, saves and applies them, and answers
`{"ok": true}`. Rules that didn't change keep their state, so saving doesn't fire them again. New rules start from the
current value without firing. There can be at most 64 rules (400 `at most 64 thresholds`). A bad rule gives 422 with its
place and why:
``thresholds[0]: threshold on gpu.temp: give `above` (fire when the value rises above it), `below`, or both``.

- `signal` and `event` (each 1 to 128 characters) are required, and so is at least one of `above` and `below`.
  `hysteresis` (0 or more) defaults to 0, and `enabled` to `true`.
- `above: X` fires when the value goes from X or less to more than X. It can fire again once the value is below X −
  `hysteresis`.
- `below: Y` fires when the value goes from Y or more to less than Y. It can fire again once the value is above Y +
  `hysteresis`.
- With both, either crossing fires: `{"above": 95, "below": 20}` is "outside 20 to 95".
- A rule never fires on a level: not on the signal's first value, nor on the first after it was missing or stale.
- The event is `{"name": "gpu_hot", "value": 83.5, "text": "gpu.temp rose above 80"}` (or `fell below`), with the
  signal's raw value. It is logged and shown like any other event.
