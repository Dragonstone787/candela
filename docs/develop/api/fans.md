# Fan control

Some devices drive fans or pumps, among them:

- the Lian Li UNI HUB SL-INF, with a channel `port1` to `port4` for each port that has fans in its LED layout
- the Galahad II LCD and Vision, with the channels `pump` and `fans` on the AIO's lighting device. The SL-INF version
  has no `fans`, because its fans run off a UNI HUB.
- in demo mode, virtual twins of these two (`virtual:hub` with `port1` to `port3`, `virtual:aio` with `pump` and
  `fans`). Their speed is simulated. The virtual hub's fans stop below 22 % and start again at 30 %, as many ordinary
  fans do.

Candela sets the channels' speed about once a second, from each channel's settings. Device views list the channels as
`fan_channels`. They follow the device's physical setup, so a hub port set to 0 fans loses its channel. If that channel
was managed, it's left at its exit setting first.

## Hands off by default

A channel without settings is `unmanaged`: Candela sends its device nothing about it. It doesn't even ask the hub for
speeds or open the AIO for such a channel, so its `rpm` may be `null`. (The AIO's speeds show while its screen or
lighting has it open anyway.)

Settings are global and saved in the configuration as `fans.{device}.{channel}`. A running profile may set some channels
over them, without changing them (see [Profiles](profiles.md): fans and graphics cards).

## Asking

`GET /api/fans`:

```json
{
  "tick_age_s": 0.4,
  "channels": [
    { "device": "virtual:aio", "device_name": "Galahad II LCD", "channel": "pump", "name": "Pump",
      "label": null, "connected": null, "pump_header": true, "kind": "pump", "fans": 1, "has_rpm": true,
      "rpm": 2650, "duty": 60.0, "temp": 52.0, "state": "ok", "error": null,
      "off": null, "no_test": null, "preset_sensors": ["cpu.temp"],
      "measured": { "at": 1798106400, "controller": "Galahad II LCD", "fans": 1, "fits": true,
                    "points": [[50.0, 2258.0], [60.0, 2513.0], [80.0, 2999.0], [100.0, 3458.0]],
                    "stops_below": null, "starts_at": null },
      "limits": { "min_duty": 50.0, "max_duty": 100.0, "floor": 50.0, "can_stop": false },
      "config": { "mode": "preset", "label": null, "duty": 70.0, "preset": "balanced",
                  "sensor": "cpu.temp", "points": [[40.0, 60.0], [60.0, 65.0], [75.0, 80.0], [85.0, 100.0]],
                  "smooth": true, "hysteresis": 2.0, "response_s": 2.0, "fallback_duty": 100.0,
                  "skip": [], "on_exit": "duty", "exit_duty": 100.0 } } ],
  "curves": [ { "id": "c1", "name": "Case fans", "sensors": ["cpu.temp", "gpu.temp"], "combine": "max",
                "points": [[40.0, 25.0], [60.0, 45.0], [80.0, 100.0]], "smooth": true, "hysteresis": 2.0,
                "response_s": 2.0, "channels": [ { "device": "virtual:hub", "channel": "port1" } ] } ],
  "sensors": [ { "id": "cpu.temp", "name": "CPU", "hardware": null, "value": 52.0, "unit": "°C", "presets": true } ],
  "presets": [ { "id": "quiet", "name": "Quiet", "kind": "fan", "description": "...",
                 "sensor": "cpu.temp", "points": [[40.0, 28.0], [60.0, 35.0], [75.0, 60.0], [88.0, 100.0]] } ],
  "safety": { "enabled": true, "cpu_critical": 95.0, "gpu_critical": 90.0, "coolant_critical": 60.0,
              "hysteresis": 5.0, "game_cpu_temp": 80.0, "active": false, "reason": null },
  "test": null
}
```

Channels come in device order, and `device_name` is the user's name for the device. `tick_age_s` is the time in seconds
since fan control last ran its channels, or `null` before its first run. Fan control runs about once a second, so a
value that keeps growing means it has stopped.

- `label`: the user's name for the channel ("Front intake"), or `null`. `name` is the device's own ("Port 1").
- `connected`: what the user says is plugged in, `fan` or `pump` ("Connected here"), or `null`. A fan channel with
  `pump`, or without a choice and a `label` that names a pump ("Pump", "Pompe", "Bomba"), counts as one: `kind` is
  `pump`, `limits.floor` is 50 unless its own is higher, and it gets the pump presets and defaults. `fan` doesn't make
  a pump channel a fan: `pump_header` is `true` for a channel its device itself calls a pump's. A stalled one is driven at 100 % only once it
  has read more than 0 rpm since the start, since a header without a speed signal reads 0 all along.
- `fans`: how many fans are on the channel. A pump has 1. A hub port has the count set in the hub's options, 0 when
  there are none.
- `rpm`: the latest speed, or `null` if there's no reading. A channel has one tachometer, no matter how many fans are
  chained to it.
- `duty`: the duty Candela commands, rounded to 0.1 %. For an unmanaged channel it's what the device reports, which is
  usually `null`. In `hardware` mode it's `null`.
- `temp`: the temperature the curve used (preset and curve modes), or `null` while the sensor is lost. Temperatures are
  checked before a curve uses them. Loads and power aren't. A reading at or below 0 °C or above 150 °C counts as no
  reading. A jump of more than 20 °C from the value last used is only followed once it has held for 2 s, and until then
  the last value is used.
- `state`:
  - `unmanaged`: not under Candela's control.
  - `ok`.
  - `fallback`: the sensor has had no fresh value for 3 s, so the channel runs at `fallback_duty`. A reading counts as
    fresh for up to 3 s (a value pushed with `POST /api/signals` for its own `ttl`), so this can be 6 s after the last one. A curve with no value yet since Candela took the channel
    over, or since fan control's rounds stopped for more than 10 s (a sleep), waits those 3 s for its first one and asks
    for nothing meanwhile. While all of a channel's curves wait, nothing is sent: the state is `ok` and `duty` is what
    the device reports. The too-hot override doesn't wait.
  - `stalled`: 0 rpm for 10 s, or 5 s for a pump, at a duty that should turn it. That duty is the channel's minimum, or
    for fans that may stop the measured `starts_at`, or 30 % if they weren't measured. A stalled pump is driven at 100
    %. A hub port with 0 fans set never counts as stalled.
  - `error`: the device isn't running (disabled, failed) or refused the command, and `error` says why. A device that
    fails 5 fan commands in a row (about 5 s) is started afresh, with its managed channels left at their exit settings
    first. Two other cases also give this state:
    - The channel's exit setting never reached its device (see [Exit settings](#how-the-controller-behaves)). The state
      stays until it does or the channel is managed again.
    - The channel is a managed one of an ARCTIC, Razer, MSI, ASUS Ryujin or be quiet! fan controller, and the maker's
      program runs. `error` names the program. When it starts, the channel gets its exit setting, then nothing until the
      program ends, except 100 % at a critical temperature.
  - `paused`: the device is paused while a game runs (see [Profiles](profiles.md)). Its managed channels were left at
    their exit settings, and nothing is sent until the device is resumed. Only exit settings that didn't get through are
    sent again.
  - `critical`: a CPU, GPU or coolant temperature reached its critical level, so the channel runs at 100 % (see
    [Safety](#safety) below).
  - `degraded`: the channel follows the curve on fewer sensors than it names, or fewer of its curves, because the others
    have no fresh value now. `error` names them. With none left the state is `fallback`, and so it is while a lost
    curve's `fallback_duty` is the highest speed.
  - `assumed`: the channel follows the curve, but a game's auto-profile rule keeps Candela off PawnIO, so the CPU
    temperature the curve follows has no value. It's taken to be `game_cpu_temp` (see [Safety](#safety) below), so that
    the channel doesn't fall back for the whole game.
  - `testing`: a test run measures the channel now, so it runs at the run's duty.
- `measured`: what a test run measured of the channel (see [The fan test run](fan-test.md#the-fan-test-run)), or `null`.
  `no_test` says why it can't be measured now, or is `null`. `off` is `slower` or `faster` while the speed has been
  clearly off the measured one for a minute, else `null`.
- `limits.min_duty`: the lowest duty the hardware runs at. Lower settings run at this duty. On the SL-INF hub it's 10 %,
  where its fans still turn at about 210 rpm, so they never stop.
- `limits.floor`: a pump's safety minimum (50 % for the Galahad II). Settings below it are refused, and nothing below it
  is ever sent.
- `limits.can_stop`: the channel may be sent 0 %, so its fans stop if they can.
- `limits.can_hand_back: false`: nothing takes over when Candela lets go of the channel. The Commander Pro keeps the
  last duty, and the wireless SL-INF keeps it or goes to a speed of its own. That's why mode `hardware` is refused there
  and `on_exit` defaults to `duty` at 100 %. If `on_exit: "hardware"` is already saved, for example copied from another
  fan, it becomes that default.
- `limits.only_hands_back: true`: the device always takes the channel back by itself, so `on_exit` is always `hardware`
  there and `exit_duty` isn't kept.
- `limits.left_at_full: true`: the driver always leaves the channel at full speed when Candela lets go, as it does with
  the pumps of Corsair's older Asetek coolers. `on_exit` is always `duty` at 100 % there. A saved `on_exit` or
  `exit_duty` is ignored, not refused.
- `config`: the channel's own settings, with every default filled in (below).
- `curves`: what each curve asks for now, in their order, for a channel that follows several. Otherwise it's empty. An
  entry is `{"curve": "c1", "duty": 43.3, "temp": 52.0, "lost": false}`, where `curve` is `null` for the channel's own.
  The highest `duty` counts.
- `profile`: only there when the running profile sets the channel:
  - `name`: the profile.
  - `set`: the fields it sets.
  - `config`: the settings in force, as for `config`. It's `null` while they don't fit, for example because a shared
    curve was deleted. The channel's own settings run then, and `lost` is `true`.

`missing` lists fan controllers that have saved settings (a speed or a name for one of their fans) but aren't there
for 60 s: not found, or found but not opened (`error` says why). Each has `device`, `device_name`, `error` and its
`channels` (`channel`, `label`, `managed`). Graphics cards and devices turned off don't count. `DELETE
/api/fans/{device}` (from this PC only) deletes the saved fan settings of one listed there, so it and its alert go, and
answers `{"ok": true}`. While the device is there it answers 409 "the device is there, so its fan settings stay", for
a device without fan settings 404.

`sensors` lists what a curve can follow, with current values, in this order:

- the friendly temperature signals: `cpu.temp` ("CPU"), `gpu.temp`, `gpu.hotspot`, `gpu.vram_temp` and `wireview.temp`
- the devices' own sensors, such as the Galahad II's coolant (`sensor:<device id>/coolant`) while Candela has the AIO
  open
- the LCD screens' readings (`aio.coolant_temp`)
- every temperature sensor of the hardware monitor (`sensor:<id>`, named "hardware · label")
- other signals a channel uses, with `value: null` while they have none

A published signal also has `range`, its usual span (`gpu.power` 0 to 600 W), which the website takes for the axis of a
curve on it. For a reading without one in another unit than °C or %, it takes the highest of the last day from the
history. Any signal name works as a sensor, `POST /api/signals` values too. `presets` is `false` for a sensor a preset doesn't
run on (see below).

`presets` are Quiet, Balanced, Performance and Full speed, as curves on the CPU temperature (`sensor`). Each exists for
`kind` `fan` and for `pump` under the same id, so one choice can go to every channel. All of them reach 100 % by 88 °C,
and the pump ones never go below 50 %. A preset runs on the channel's `sensor` and `sensors`, but leaves out a coolant, a
calculated difference (or a calculated sensor made from a coolant) and anything not in °C, because on those it would stay
near its slowest speed. With none left it runs on `cpu.temp`, a graphics card's fans on `gpu.temp`. On a PC that has
given no `cpu.temp` since Candela started (Windows without PawnIO or administrator rights), a coolant counts as fit
after 3 seconds, because the preset would otherwise run at its fallback speed for good. The saved sensors stay as they
are, for the channel's own curve. A sensor without a reading yet counts as fit. A channel's `preset_sensors` says what
its preset runs on now (the running profile's settings included), `null` in another mode. The fan presets idle at
L-Connect's measured speeds on SL-INF 120 fans (about 590, 730, 1100 and 2100 rpm).

## Changing a channel

`PUT /api/fans/{device}/{channel}` changes a channel's settings. The body's fields are merged into the saved ones, and
`null` restores a field's default. Sending back a whole `config` works too. The answer is the channel, as in the list,
after one control step, so the new settings are already applied.

Unknown fields are refused. A setting that fails the checks returns 400 with a message and changes nothing. An unknown
device or channel returns 404.

| field | default | |
|---|---|---|
| `mode` | `unmanaged` | `unmanaged`, `hardware` (hand back to the motherboard or the device's own control), `fixed`, `preset`, `curve` |
| `label` | `null` | up to 64 characters; `""` clears it |
| `connected` | `null` | `fan` or `pump`: what is plugged in; `null` goes by `label` |
| `duty` | 50 (pumps 70) | `fixed` mode, 0-100 % |
| `preset` | `balanced` | a preset id of the channel's kind |
| `sensor` | `cpu.temp` | a signal name (1-128 characters) for `preset` and `curve` |
| `curve` | `null` | `curve` mode: the id of a shared curve to follow (see [Shared curves](#shared-curves)) instead of the channel's own sensors, points and tuning. Those stay saved for going back |
| `curves` | `null` | `curve` mode: the ids of more shared curves (up to 7) the channel follows beside `curve` or its own. The highest speed counts (see [Several curves](#several-curves)) |
| `sensors` | `null` | more signals the curve follows (up to 7, so 8 with `sensor`), e.g. `["gpu.temp"]` for one curve on the CPU and the graphics card |
| `combine` | `max` | how `sensor` and `sensors` make one temperature, out of those with a fresh value: `max` (the hottest) or `average` |
| `points` | the preset's | `curve` mode: 2 to 8 `[input, %]` points with distinct inputs, sorted on save. The input is in the sensor's unit (°C for temperatures, % for loads, W for power) and may be -100 to 100000, the duty 0-100 % |
| `smooth` | `true` | the curve through the points: monotone cubic (`true`) or straight lines |
| `hysteresis` | 2 | 0-100, in the sensor's unit: the curve only follows the sensor once it has moved this far from the value last used |
| `response_s` | 2 | s, 0-120: a new target is reached in a straight line over this time (0: at once) |
| `fallback_duty` | 100 | % while the sensor is lost |
| `skip` | `null` | speeds the fan hums at: up to 4 ranges `[from, to]` in %, each at least 1 wide. They're saved rising, and those that touch are joined (see [Speeds to skip](#speeds-to-skip)) |
| `on_exit` | `hardware` (pumps `duty`) | what a managed channel is left at when Candela stops managing it: `hardware`, `keep` (the last duty, but see [Exit settings](#how-the-controller-behaves)) or `duty`. When the PC shuts down or restarts (Windows), `duty` keeps the speed the channel runs at instead, on an alarm the higher of the two |
| `exit_duty` | 100 | % for `on_exit: duty` |

On a pump, `duty`, every curve point, `fallback_duty` and `exit_duty` must be at least the floor. On a fan, values below
`min_duty` are accepted and run at the minimum.

## Shared curves

A shared curve is made once, with its sensors, and any number of channels on any devices can follow it. Changing it
changes all of them. Shared curves are saved in the configuration under `fan_curves`, and `GET /api/fans` lists them as
`curves`, each with the `channels` following it.

- `POST /api/fans/curves` makes one: the Balanced fan curve on `cpu.temp`, named "Curve N", with the request's fields on
  top. `PUT /api/fans/curves/{id}` merges fields into one. Both return the curve and apply at once.
- The fields are:
  - `name`: 1-64 characters.
  - `sensors`: 1 to 8 signal names, each once. Temperatures, loads, power and anything else `sensors` lists will do.
  - `combine`: `max`, the default, where the highest value drives the curve, or `average`.
  - `points`: 2 to 8 `[input, %]`, the input in the sensors' unit.
  - `smooth`, `hysteresis` (0-100, in the sensors' unit) and `response_s` (0-120 s).
- The service gives the id (`c1`, `c2`, ...). There can be at most 32 curves.
- `channels: [{"device", "channel"}]` is optional on either request. It's the whole list of channels that follow the
  curve:
  - Listed channels switch to `mode: curve` with `curve: <id>` and keep their other settings. One that already follows
    the curve among others stays as it is.
  - A channel that followed the curve and isn't listed any more stops following this curve only. If it was the last one,
    the channel becomes `unmanaged` and is left at its exit setting.
  - Each listed channel must be a fan channel of a device that is there now, or one that follows the curve already.
    Otherwise the answer is 404.
  - Followers on devices that aren't there now (unplugged, not found yet) keep following when they aren't listed, so a
    list made while a device is away doesn't drop it.
- A channel can also pick a curve itself: `PUT /api/fans/{device}/{channel}` with `{"mode": "curve", "curve": "c1"}`. A
  curve that doesn't exist gets 400. A curve that the channel's saved settings still name but that was deleted meanwhile
  (the channel was on a preset then) is dropped by the next change that doesn't name it: back on `curve`, the channel
  follows its own points.
- A pump that follows a curve never runs below its floor: lower points run at the floor. A channel's `fallback_duty` and
  exit settings stay its own.
- `DELETE /api/fans/curves/{id}` removes a curve that no channel follows. If channels follow it, the answer is 400 and
  names them. With `?release=true` they stop following it first, and those that follow no other curve become
  `unmanaged`. The answer is `{"ok": true, "released": 2}`, where `released` is how many became `unmanaged`.
- A channel that follows a curve that no longer exists (an edited configuration file) runs at its `fallback_duty`, with
  state `fallback` and an `error` that says so.

## Several curves

A channel can follow several curves, e.g. one on the processor and one on the graphics card: `curve` (or its own curve,
with `curve: null`) and those in `curves`. It runs at the highest of them. Each is worked out as if the channel followed
it alone, with its own hysteresis and response time, so the speed doesn't jump when another one takes the lead.

A curve whose sensor is lost asks for the channel's `fallback_duty`, and the channel never runs slower than the other
curves ask for. The too-hot override judges what all of them follow.

In a profile, a channel's `curve` stands for all of its curves: without `curves` beside it, the channel follows that one
alone. A Candela older than `curves` ignores the field and follows the first curve.

## Speeds to skip

Inside a range of `skip` the fan runs at the range's upper edge, never slower than asked for, and it crosses the range
in one step. Coming down, it goes below the range once the speed asked for is 2 % under it. A range that reaches past
the channel's highest duty ends there.

At 100 % for a critical temperature, or on a stalled pump, nothing is skipped. Skipping works with and without a
measurement, for every mode but `unmanaged` and `hardware`.

## How the controller behaves

- **Curves.** Below the first point the duty is the first point's, above the last the last's. With `smooth: true` the
  curve is exactly the one d3's `curveMonotoneX` draws through the points (Steffen's monotone cubic). It never
  overshoots a point, so a rising set of points gives a rising curve. With two points it's the straight line.
- **Hysteresis and response.** Hysteresis keeps the fans from hunting when a temperature hovers around a point, and
  changes are smoothed over `response_s`. The first command after Candela takes a channel, a fallback and a stalled
  pump's 100 % apply at once. Settings apply when they are saved, so while a curve is being dragged in an editor, send
  it only on Apply.
- **Steady channels.** Each new speed can be seen in the lighting of Lian Li's wireless fans, so a curve that only
  hovers doesn't move them. They run at the average of the last 30 s and get a new speed once that is more than 5 %
  away, a lower one at most once a minute. 15 % more than they run at goes out at once, and more than 5 % after ten
  seconds. A fixed speed, a lost sensor, a critical temperature and a test run apply as on any other channel.
- **Exit settings.** When Candela stops managing a channel, it leaves the channel at its exit setting. By default fans
  go back to the motherboard and pumps to 100 %. This happens when the mode goes back to `unmanaged` (then nothing more
  is sent), when the service stops, when the device is disabled, handed back (see [Hand
  back](device-connection.md#hand-back)) or rescanned, when a rule pauses it for a game, and when the channel goes away
  (a hub's port set to no fans).
  - While its device is handed back or disabled, a channel's `state` is `error`, with the error "the device is handed
    back" or "the device is disabled".
  - A setting the device doesn't take is sent again each second while the device runs or is paused, up to 30 times.
    After that the channel's `state` is `error`, and `error` says that it may still run at the last speed. The setting
    is then only tried again the next time the device is let go of.
  - A device that is closed (handed back, disabled, the service stops) gets the setting again for up to 3.5 s. If it
    still didn't take it, `error` adds that the channel may still run at the last speed, also for a channel Candela
    doesn't manage any more. The setting then goes out when the device is opened again.
  - `keep` is the last speed only while the fan turns by its settings, so that no fan is left standing with nothing to
    start it again. A fan that stands, stopped by its curve or a test run, gets the speed that surely starts it: 5 %
    above its measured `starts_at`, or 100 % when that isn't known. One that a test run has slowed down gets the speed
    its settings ask for. A fan set to `fixed` 0 % stays off.
  - `duty` is raised in the same way if it's below the speed that starts a fan that stands and was measured. With an
    `exit_duty` of 0 %, a fan that may stop is left standing.
  - At a shutdown, a fan that stands and wasn't measured stays as it is, unless its device keeps its speed without
    power. On such a device `duty` leaves a pump at no less than its `exit_duty`, and a fan at no less than 60 %, or its
    `exit_duty` if that is lower.
  - If the service is killed or crashes, the [emergency service](../emergency-service.md) sets the fans it can reach to
    full speed or hands them back. A fan it can't rescue keeps its last speed. Without a rescue, the SL-INF hub reverts
    to the motherboard after a while, and the Galahad II keeps the last speed.
- **A fan found standing.** A fan may already stand when Candela takes its channel over (at Candela's start, after a USB
  dropout). If it wasn't measured and reads 0 rpm for 5 s though it is asked to turn, it gets 100 % until it turns and 3
  s more, 15 s at most. One that doesn't turn then is `stalled` at any speed, and isn't tried again until it was seen
  turning or is managed anew. A fan with a measured `starts_at` gets its push after 3 s, at 5 % above `starts_at`, until
  it turns and 3 s more, however long that takes. Without a speed reading none of this happens.
- **Pump floor.** Nothing below a pump's floor is ever sent: not from a setting, a preset, a fallback or an exit
  setting.
- **Fans first.** When the service stops, the PC goes to sleep or the Windows session ends, the managed channels get
  their exit settings before anything else is handed back.
- **If fan control stops working.** Each device runs its managed channels at 100 % once it has had no fan command for 10
  s, until commands come again. Fan control also asks for that at once after its control step failed 3 times in a row.

## Safety

The critical-temperature override is on by default and only touches managed channels. When the CPU, a graphics card or
the coolant reaches its critical level, every managed fan and pump runs at 100 %, hardware-mode channels included, until
that part is back below its level by `hysteresis`. Then the channels ramp down over their response time.

The CPU's and GPU's temperature (`cpu.temp`, `gpu.temp`) always count, whatever the curves follow. Other CPU, GPU and
coolant temperatures count when the managed channels' curves, their own or shared ones, follow them. The coolant that
Candela's own coolers measure (a screen's `aio.coolant_temp`, a device's coolant sensor) counts while any channel is
managed, whatever the curves follow, once it has read plausible (above 0 and at most 150 °C) and within 20 °C of the
reading before for 3 rounds in a row. A value a script pushes under the same name doesn't count that way, and since no
curve needs it, the override lets go of it as soon as it is gone.

- A part is judged by its main temperature (`cpu.temp`, `gpu.temp`) while that is fresh. So a curve on a GPU's hot spot
  doesn't trip the graphics card's level, and per-CCD sensors count as the CPU.
- `gpu.temp` is the first graphics card's. Another card's core temperature that a curve follows counts beside it, and
  the hottest of them is judged.
- Coolant is judged by the hottest coolant sensor followed: `aio.coolant_temp`, or a sensor labelled coolant, liquid or
  water.
- Raw `sensor:` ids are sorted by their hardware.
- A part whose temperature disappears while it holds the override keeps holding it until a fresh value is below the
  level by `hysteresis`, or the curves stop following that part.

`GET /api/fans/safety` returns the `safety` object above. While the override is on, `active` is `true`, `reason` says
what is hot (`"CPU 96.5 °C"`, the highest temperature each part reached), and every managed channel's `state` is
`critical`.

`PUT /api/fans/safety` takes any of these fields, and `null` restores a default:

- `enabled`
- `cpu_critical`, `gpu_critical`, `coolant_critical`: 30 to 120 °C, by default 95, 90 and 60
- `hysteresis`: 1 to 30 °C, by default 5
- `game_cpu_temp`: 50 to 100 °C, by default 80. Curves assume this CPU temperature while a game's rule pauses SMBus
  devices and with them PawnIO, unless another source such as HWiNFO still gives one. The CPU can't trip the override
  meanwhile, but if it already holds it, the override stays on.

The settings are saved as `fan_safety` in the configuration and apply at once. The answer is the object. Unknown fields
and values out of range give 400.

## Settings from a file

An imported setup or profile puts its fan settings on at once, and they may be from a PC that is cooled differently. So
channels whose settings this PC didn't have carry `"unkept": true`, in the list and in `fans.<device>.<channel>` of the
configuration. Their own settings, what a profile sets on them, the shared curves and the calculated sensors these
follow all count. Names don't. Until the settings are kept here, such a channel follows them with these limits:

- It never runs slower than the Balanced preset of its kind on `cpu.temp`, so it runs at 100 % while that has no value.
- `fallback_duty`, `on_exit` and `exit_duty` are at their defaults.
- A graphics card's fan is left alone, as if it were `unmanaged`.

`config` shows the settings as saved. A header with a pump's name here ("Pump") keeps that name when the file has
another.

`safety` has `"unkept": true` when its levels came from a file and are less careful than the defaults. Then the more
careful of the two counts, value by value: the override is on, with the lower critical temperature, the larger
`hysteresis` and the higher `game_cpu_temp`.

`POST /api/fans/imported/keep` (this PC only) keeps the settings as they are, for the channels there now and for the
safety: `{"ok": true, "channels": 3, "safety": false}`. Channels of a device that isn't connected stay marked until it
is and they are kept. Nothing else takes the mark away, `PUT` included, and neither the channels' route nor the safety's
takes `unkept`. A backup of this PC brings its own marks back, not new ones.

## Per device

- **Lian Li UNI HUB SL-INF**: each port (Port 1-4) has one PWM output and one tachometer, however many fans it chains.
  Ports with fans are channels. A duty goes out as 7-byte feature reports, when it changes and every 5 s: first
  motherboard PWM sync off for the port, then the duty (10-100 %). `hardware` turns the port's motherboard PWM sync back
  on, once. Speeds are read about once a second while at least one port is managed. Lighting runs unchanged alongside.
- **Galahad II LCD / Vision** (experimental): the pump (floor 50 %) and the radiator fans (minimum 10 %) over the AIO's
  USB connection, shared with its screen and lighting.
  - The first managed channel opens the AIO. Its start-up takes about 12 s, and commands wait for it. Once both channels
    are unmanaged again, fan control lets go.
  - The AIO is assumed to keep commanded speeds, even across a power cut, as the Galahad II Trinity does. So a command
    is sent when it changes or after the AIO was reset, and an unchanged one only every 15 s.
  - A new speed within 2 points of the last one sent isn't sent. Other changes wait until 3 s after the last command,
    and the newest then goes out. The first command, the first after a reset, a hand-back, 100 % and a rise of 10 points
    or more go out at once.
  - `hardware` hands the pump to the motherboard header the AIO is wired to. The fans can't be handed back
    (`can_hand_back` is `false`).
  - The handshake reply gives pump and fan speeds and the coolant temperature (`sensor:<device id>/coolant`, also in the
    hardware monitor).
  - On the SL-INF version (its `variant` option) the radiator fans hang off the UNI HUB, so the AIO only has its `pump`
    channel.
- Lian Li SL-INF Wireless clusters, the iCUE LINK hub, the Commander CORE and the Commander Pro: see their entries under
  Devices. Wireless fans run at 100 % when Candela stops sending them speeds for 10 s.

## Graphics card fans

Each fan of an NVIDIA card is a channel (through NVML, on Windows and Linux). AMD cards' fans aren't listed yet. The
channels come after the devices' channels:

- `device` is the GPU's id as in `GET /api/gpu`: `nvml:GPU-…`, or `demo:gpu0` in demo mode, with 2 fans. `device_name`
  is the card's name.
- `channel` is `fan1`, `fan2`, … for the driver's fans 0, 1, …, named "Fan 1", "Fan 2", …. An ASUS ROG Astral has ASUS's
  names for its two fan groups: fan 0 is "Sides", fan 1 "Center & rear". Astrals are known by PCI subsystem vendor
  `1043` and models `89EA`, `8A61`, `89EC`, `89ED`, `89E3`, `89E4`, `89E5`, `89DE`, `89DF`, `8A2E`, `8A2B`, `8A2C`,
  `8A45`.

They take the same settings as other channels (`fans.{gpu id}.{fan}` in the configuration) and follow shared curves and
the too-hot override. `PUT /api/fans/{device}/{channel}` with the GPU's id and the fan changes them. Differences:

- `limits.min_duty` and `max_duty` are the range the driver lets a program set (`nvmlDeviceGetMinMaxFanSpeed`), 30-100 %
  on an RTX 3090. So `can_stop` is `false` there: only the card's own control stops its fans. Speeds go out in whole
  percent, and only when they change.
- `hardware` is the card's own control. Neither it nor `unmanaged` writes anything. Only `fixed`, `preset` and `curve`
  set speeds. The critical-temperature override is the exception: while Candela reads the card's fans (one of them has a
  speed mode, or the Fan control page is open), it runs a fan in `hardware` mode at 100 % too, then gives it back.
- `sensor` defaults to `gpu.temp` when a request that sets a GPU fan's mode names none (and none is saved).
- A GPU fan always goes back to the card's own control when Candela lets go of it. That's why `on_exit` other than
  `hardware`, and `exit_duty`, are refused (400). It goes back:
  - when its mode changes to `unmanaged` or `hardware`
  - when the service stops, the PC sleeps or the session ends
  - when the control step failed 3 times in a row, or no control step ran for 10 s
  - when the GPU drivers are closed (no request for 2 minutes) or opened again (demo mode changed)
- While Candela runs a GPU fan, the file `gpu-fans.json` next to the configuration lists it
  (`{"fans": [{"gpu": "nvml:GPU-…", "fan": 0}]}`). If the service finds the file at its start, it gives those fans back
  before fan control starts, and keeps the file if that fails.
- A fan the card took back by itself (a driver reset) gets its speed again. A card that is gone shows its channels as
  `error` ("the graphics card isn't there any more").
- Setting a speed needs administrator rights (root on Linux), as GPU tuning does. Without them `fixed`, `preset` and
  `curve` are refused with 403 and the reason, and so is a shared curve that lists such a fan. A speed mode saved
  earlier shows as `error` with the reason and sets nothing. A driver that refuses anyway is asked no more until the
  service restarts (`error`).
- Each channel also has `gpu`:
  - `"name"`, `"vendor"` and `"fan"` (1, 2, …)
  - `"percent"` and `"auto"`: the speed the card aims for, and whether its own control runs the fan, as the driver
    reports them
  - `"min"` and `"max"`
  - `"blocked"`: why Candela can't set the speed now, or `null`
  - `"needs_admin"`
- The GPU drivers are only opened at start when a GPU fan has `fixed`, `preset` or `curve` saved (or `gpu-fans.json` is
  there). `GET /api/fans` opens them to list the fans. They are then read with every control step for 10 s, and closed 2
  minutes after the last request, as for the Performance page.
