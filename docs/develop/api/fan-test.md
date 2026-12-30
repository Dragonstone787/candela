# The fan test run, and fan curves from other programs

Both are parts of [Fan control](fans.md).

## The fan test run

The test run measures a fan's or pump's speed at each duty on the way down, the duty at which it stops, and the one at
which it starts again from standstill. It takes one channel, or several one after the other (about 2 minutes each). It
never starts by itself, only with the first request below. It only sets the channel under test: all others run on, and
that one's own settings keep running underneath.

- `POST /api/fans/test` with `{"channels": [{"device", "channel"}]}` (1 to 64) starts it and returns the run.
  - 400 with the reason when one of the channels can't be measured now, another run is going on, a graphics card test or
    tuning runs, a game runs, the PC goes to sleep, or a temperature is less than 15 °C below its critical level.
  - 403 for a graphics card's fan without administrator rights.
  - 404 for an unknown channel.
- `POST /api/fans/test/keep` with `{"id"}` says that whoever started the run is still there. Send it every 2 s or so,
  because a run not heard of for 10 s ends. It returns the run, or 404 for any run but the last.
- `POST /api/fans/test/stop` ends the run. When it answers, the fan has its settings' speed again. It returns the run,
  or `null` when there was none.
- `GET /api/fans/test` returns the run going on or the last one, or `null` without one since the service started. `test`
  in `GET /api/fans` has the same:

```json
{ "id": 1798106400123, "running": true,
  "channels": [
    { "device": "virtual:hub", "channel": "port1", "name": "Port 1", "device_name": "UNI HUB SL-INF",
      "state": "running", "step": "down", "duty": 60.0, "rpm": 1262, "progress": 28.4 },
    { "device": "virtual:aio", "channel": "pump", "name": "Pump", "device_name": "Galahad II LCD", "state": "waiting" } ],
  "temps": [ { "part": "cpu", "temp": 52.0, "limit": 85.0 } ],
  "ended": null }
```

- A channel's `state`:
  - `waiting`.
  - `running`. `step` is `down`, or `start` while the run looks for the duty that starts the fan.
  - `done`, with `measured` as in a channel's view, but without `fits`.
  - `failed`, with `why`: `not_turning` (0 rpm at full speed), `no_reading`, `same_speed` (less than 5 % between full
    and slowest) or `no_start` (it stopped and 100 % didn't start it).
  - `left`: the run ended before.
- `ended` is `{"how", "what"}`. The values of `how`:
  - `done` and `stopped`.
  - `hot`. `what` is the part and its temperature, e.g. `["gpu", 80.4]`, or `null`.
  - `sensor`.
  - `frozen`: the CPU temperature didn't move by 0.1 °C for a minute.
  - `device`. `what` is its error, or `null`.
  - `stalled`: a pump stood still.
  - `sleep`.
  - `game`. `what` says which.
  - `gpu_test` and `changed`.
  - `page`: the run wasn't heard of.
  - `time` and `crashed`.
- `temps` are the temperatures the run watches, each with the level at which the run ends.
- `DELETE /api/fans/{device}/{channel}/measured` forgets a measurement (`{"ok": true}`, 404 without one).

*What it does.* The run goes from full speed down in steps (100, 90, 80, 70, 60, 50, 40, 35, 30 %, then 3 % at a time)
to the lowest duty the channel may run at. Each step is held 7 to 20 s, until the speed is steady, and the first one 12
s at least. When the fan stands, the run goes up 3 % every 5 s until it turns. The floor, the lowest duty and every
other rule of the channel hold as always. So a pump is measured from its floor up and never stopped, and a graphics
card's fan only in the range its card allows (30 to 100 % on an RTX 3090).

*What must turn.* A pump that reads 0 rpm twice ends the run (`stalled`), and nothing of it is saved. A single 0 may be
a bad reading, so the pump is asked again. A pump is a channel of `kind` `pump`, or one whose name or `label` says so
("pump", "Pumpe", "pompe", "bomba").

A channel that can't stop and never runs below 30 % is measured down to where it stops, and the run goes on with the
next one. That's the processor's header, headers without a name and most graphics cards' fans. Only other fans are
stopped to find where they start.

`no_test` names what can't be measured:

- `no_rpm`: no speed is reported.
- `no_fans`.
- `mode`: Candela doesn't set its speed (`unmanaged` or `hardware`).
- `device`: the device isn't running, is paused or handed back.
- `program`: its maker's program sets it.
- `admin`.
- `no_cpu`: there's no CPU temperature to watch, which every channel but a graphics card's fan needs.
- `sensor`: a temperature the channel follows is missing, or for a graphics card's fan the card's.
- `trouble`: the fan stands, or refuses its speed.

*When it ends.* The run ends at once, with the fan back at its settings' speed, when one of these happens:

- The CPU, a graphics card or the coolant comes within 10 °C of its critical level, or the override is on. The level is
  the one set, or the default where that is lower. These levels count also with the override turned off.
- A temperature that was there at the start is lost, or isn't one a part can have (0 °C, above 150 °C).
- The CPU's temperature stands still (`frozen`): a sensor that hangs goes on reporting its last value.
- The device is lost, paused, handed back, refuses a speed or doesn't answer.
- The PC goes to sleep or shuts down.
- A game starts, or a graphics card test or tuning.
- The channel's settings change, also by a profile.
- The page is gone.
- A channel takes longer than 6 minutes.
- Fan control fails.

What was measured of the channels before stays. If the run left a fan standing and its settings ask for any speed, the
fan is started first: with its push (below), or, while its start isn't known, at 100 % until it turns, 15 s at most. If
the service itself crashes, what holds for any managed fan holds here (see [Exit
settings](fans.md#how-the-controller-behaves)).

*What is kept.* `measured` is saved as `fan_measured` in the configuration. It has:

- `at` (Unix seconds), `controller` and `fans`.
- `points`: `[%, rpm]` where the fan turned, rising.
- `stops_below`, the lowest duty at which it kept turning, and `starts_at`. Both are `null` for a fan that never
  stopped.
- `fits`, in a channel's view: `false` when the controller or the number of fans is another now, so the measurement
  isn't used. A fan swapped for another shows as `off`.

For a channel that must turn (above), `stops_below` and `starts_at` are `null` whatever was measured. What the channel
is now decides that. So a fan made a pump later is never stopped, and 0 rpm is an alarm there again.

The measurement belongs to the fan on this PC: profiles and an exported setup leave it out.

*What it is used for.* The web interface shows and sets speeds in rpm with it, while settings stay in percent. The alert
`slower` (see [Alerts](alerts.md)) compares with it.

A fan that stopped in the run also no longer stands at a duty too low for it. Asked for a duty at which it stood, it
gets 0 % (or the channel's lowest). Between that and `stops_below` it runs at `stops_below`.

From standstill the fan gets a push, 5 % above `starts_at`, until it turns and 3 s more. The push comes at once when the
fan is asked for `starts_at` or more, or when its sensor is lost. When it's asked for less, the push comes after 30 s,
so that the fan doesn't stop and start all the time. One that stands for 3 s though it should turn gets the push too.

A channel that must turn runs at least at the lowest duty of its table (a pump at its floor).

## Import from other programs

The fan curves of Rem0o's FanControl, CoolerControl and lm-sensors' fancontrol become shared curves. Their files are
only read, never written (read-only, with full sharing; one that doesn't parse is read once more after a second). The
programs and their services are never started, stopped or signalled, and a fancontrol temperature command is never run.

Candela looks in these places:

- on Windows, FanControl's `Configurations` folder next to a running `FanControl.exe` (or its service), under
  `FanControl` in Program Files and Program Files (x86), and in Scoop's `persist\fancontrol`, and SpeedFan's
  `speedfansens.cfg` in its program folder
- on Linux, `/etc/coolercontrol/config.toml` and `/etc/fancontrol`
- anywhere, a `folder` (or file) named in the request

Both routes work from this PC only (403 otherwise).

- `GET /api/fans/import` (`?folder=` adds one more folder or file, `?backups=1` FanControl's `Backups`):
  `{"searched", "files", "located", "stop_other", "room"}`.
  - `files`: each
    `{"program", "program_name", "path", "file", "modified", "backup", "version", "newer", "active", "offers", "idle", "notes"}`,
    or with `problem` when it can't be read (a damaged file, another program's JSON). `program` is `fan_control`,
    `cooler_control`, `fancontrol` or `speedfan`. `active` marks the FanControl configuration its `CACHE` names, which
    is listed first. `idle` are outputs the other program doesn't drive. They aren't imported.
  - Each offer has:
    - `key`: what `POST` names.
    - `name`.
    - `kind`: `graph`, `linear`, `flat`, `mix`, `trigger`, `auto`, `sync`, `manual`, CoolerControl's profile kinds,
      `fancontrol` or `speedfan`.
    - `outputs`: the other program's fans that run it, each `{"id", "name", "device", "path", "match"}`. `match` is
      `{"device", "channel", "name", "sure", "why"}` and only a suggestion.
    - `outcome`: see below.
    - `sources`: its sensors, each `{"id", "name", "device", "note", "match"}`, with `match` being
      `{"signal", "signal_name", "sure", "why"}`.
    - `left_out`: `{"what", "why"}` for response times, step limits, start and stop speeds (the fan test run measures
      them), force apply and functions Candela has no equivalent of.
    - `notes`, `importable` and `needs_accept`.
    - `calculated`: how many calculated sensors saving makes.
  - `outcome` is one of these:
    - `{"type": "curve", "points", "inputs", "combine", "hysteresis", "error", "exact"}`: points in °C and %, joined by
      straight lines. `error` is the largest difference from the other program's curve in percent points. It comes from
      reducing to 8 points or converting RPM.
    - `{"type": "highest", "curves"}`: a mix that takes the highest of curves that aren't one. Each has its `name` and
      the fields of `curve`. They're saved as shared curves of their own, for one fan to follow them all.
    - `{"type": "fixed", "duty"}`.
    - `{"type": "hand_back"}`.
    - `{"type": "no", "why", "members", "approx"}`: `members` are the keys of the curves a mix combines, which are
      offered on their own. `approx` is a curve that behaves differently (a trigger's or an auto curve's two points) and
      is saved only on request.
  - Matching goes by the other program's names. FanControl's `/lpc/<chip>/control/<n>` is header `n + 1` of the
    motherboard fans of that chip, and `NVApiWrapper/<i>-…/control/<k>` is fan `k + 1` of the `i`-th NVIDIA card. Its
    temperatures map to `cpu.temp`, `gpu.temp`, `gpu.hotspot` or the LHM reading of the same id. CoolerControl matches
    by device and channel names, fancontrol by the hwmon's device path and name (an outdated file matches nothing).
    `sure: false` asks the user to check. Without a suggestion the user has to pick. SpeedFan's curves are shown, never
    importable.
  - `located`: programs whose fan settings Candela can't read yet, and where they are on this PC
    (`{"program_name", "path", "why"}`: iCUE, Fan Xpert, Armoury Crate, Argus Monitor's registry key, NZXT CAM,
    L-Connect 3, MSI Center).
  - `room`: how many more shared curves and calculated sensors fit.
- `POST /api/fans/import` with `{"path", "offer"}` reads the file again and saves the offer as a new shared curve
  (`smooth: false`, `response_s` 2), with the calculated sensors it follows (a moving average, an offset, a difference,
  the lowest or highest of several). No channel follows the new curve, so nothing is applied.
  - These fields are optional: `name`, `sensors` (`{"<the other program's sensor id>": "<Candela signal>"}`, for sensors
    without a sure match or to change one), `approximate`, `accept_error` (needed when the curve moves by more than 5
    %), and the `folder` and `backups` of the `GET`.
  - The name is the other program's, cut to 64 characters, with " (2)" on a clash.
  - A `highest` offer saves all its curves or, when one can't be saved, none. One that was imported before, for another
    fan, isn't saved twice.
  - The answer is `{"ok", "curve", "curves", "calculated", "outputs", "left_out", "stop_other"}`, where `curve` is the
    first of `curves`.
  - 400 for an offer that isn't a curve, a sensor to choose, a choice Candela doesn't read, an error not accepted or no
    room. 404 for a file the search doesn't find or an offer the file doesn't have.
