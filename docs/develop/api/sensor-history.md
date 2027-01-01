# Sensor history

The service logs readings once a second to files of its own (`crates/candela-daemon/src/history.rs` says how). By
default it logs these, as far as the PC has them: the CPU's and GPU's temperature, load and power, the GPU's hot spot,
memory temperature and clock, the coolant, the WireView's power, the speed of every fan and pump that reports one, the
drives' temperature, reading and writing, and the network's down and up. Any other reading can be added.

Each second is kept for 24 hours, then each minute's lowest, average and highest value for 30 days. You can set both,
and the most the files may take. The service also keeps what happened (events), for as long as the minutes: profile
switches, games starting and ending, GPU tuning, the fan safety, devices failing and coming back, alerts, the service
starting and stopping, and the PC going to sleep and waking. Times are kept in UTC, so sleep, a clock put back or
daylight saving time don't mix them up.

Paired computers can read the readings and events too, but the settings are changed from this PC only. The live values
are in `/api/live` (see [Live updates](README.md#live-updates)).

## Times

`from` and `to` take one of these:

- milliseconds since 1970
- `now`
- a time back from now (`-30s`, `-90m`, `-24h`, `-7d`)
- an ISO 8601 time with its offset (`2026-12-12T08:00:00Z`, `2026-12-12T09:00:00%2B01:00`). A `+` must be sent as `%2B`.

They must lie between 1970 and 2100 and at most 400 days apart, with `from` before `to`. A parameter that is unknown,
missing or out of range gets 400 with the reason.

## Readings over time

`GET /api/history?readings=cpu.temp,coolant&from=-24h&to=now&points=600`:

```json
{ "from": 1765440000000, "to": 1765526400000, "step_s": 300, "source": "minutes",
  "t": [1765440000000, 1765440300000, 1765440600000],
  "readings": [ { "name": "cpu.temp", "label": "CPU", "unit": "°C",
                  "min": [41.25, 41.5, 40.75], "avg": [45.07, 44.9, 43.12], "max": [61.5, 58.25, 49.0] },
                { "name": "coolant", "label": "Coolant", "unit": "°C",
                  "min": [null, 30.9, 31.0], "avg": [null, 31.04, 31.1], "max": [null, 31.2, 31.2] } ],
  "latest_ms": 1765526399000 }
```

- `readings`: 1 to 32 names, comma-separated, as `GET /api/history/readings` lists them. A name never logged comes back
  with empty steps.
- `from` and `to`: the last hour when left out (`to` is now, `from` an hour before `to`).
- `points` (1 to 4000, default 600): about how many steps. The step is the shortest that gives no more steps than that,
  or one more when the range doesn't start on a step. The steps there are: 1, 2, 5, 10, 15 and 30 seconds, 1, 2, 5, 10,
  15 and 30 minutes, 1, 2, 3, 6 and 12 hours, and a day.
- `step`: instead of `points`, one of those steps in seconds, for at most 4000 steps. `step=1` over the last hour is
  each second.
- `t`: each step's start. Steps are aligned in UTC, so 5-minute steps start at :00, :05 and so on. They are also whole:
  the first and the last cover all their seconds, even those just outside the range.
- `source`: steps under a minute come from the seconds, longer ones from the minutes. A range that starts before the
  seconds kept comes in minutes (`step_s` 60) when the minutes go back further.
- 1-second steps from the seconds give `v`, each second's value. Other steps give `min`, `avg` and `max`. `null` means
  that there was no value then: no such sensor yet, logging off, or the PC asleep. Values are kept to 0.01 (°C, A and
  others), 0.1 (%, W, fps), 1 (RPM, MHz) or 0.001 (V).
- `latest_ms`: the last second logged. Values not written to the files yet count too, so while logging runs an answer
  reaches about now.

## What is logged

`GET /api/history/readings` lists what is logged and what could be.

```json
{ "readings": [ { "name": "cpu.temp", "label": "CPU", "unit": "°C", "group": "Common",
                  "default": true, "logged": true, "available": true, "stored": true },
                { "name": "fan:corsair_commander_pro:ABC/fan1", "label": "Rear fan (Commander PRO)", "unit": "RPM",
                  "group": "Fans and pumps", "default": true, "logged": true, "available": true, "stored": true },
                { "name": "sensor:hwmon/nct6799/in0", "label": "Vcore", "unit": "V", "group": "Nuvoton NCT6799",
                  "default": false, "logged": false, "available": true, "stored": false } ],
  "max_logged": 512, "max_asked": 32 }
```

- `group`:
  - `Common`: the usual readings this PC has now.
  - `Fans and pumps`.
  - Each sensor's part, see [Parts](sensors.md#parts).
  - `Other`: a script's or a game's value that is logged.
  - `Not available now`: logged, without a value now.
  - `Kept from before`: in the files only.
- `part`: the key of the part its values belong to (`cpu`, `gpu:pci-1-0-0`, a fan channel's device's part). It is there
  where that is known and a single part. All drives together have none.
- `from`: the ids of the sensor readings it comes from now. That is a sensor's own id, or what is behind a common name:
  `gpu.temp` ← `["nvml/pci-1-0-0/temp"]`, or several for a maximum, an average or a sum. With it a page can graph the
  right reading of any card.
- `default`: logged unless excluded. `logged`: logged with the settings now. `available`: has a value now. `stored`: in
  the files.

`GET /api/history/settings`:

```json
{ "settings": { "enabled": true, "readings": ["cpu.clock"], "excluded": ["wireview.power"],
                "raw_hours": 24, "days": 30, "max_mb": 256, "game_frames": false },
  "status": { "logging": true, "readings": 14, "error": null, "bytes": 4194304, "files": 31,
              "oldest_ms": 1765500000000 },
  "defaults": ["cpu.temp", "cpu.load", "cpu.power", "gpu.temp", "gpu.hotspot", "gpu.vram_temp", "gpu.load", "gpu.power",
               "gpu.clock", "coolant", "mem.load", "pc.power", "wireview.power", "disk.temp", "disk.read", "disk.write", "net.down", "net.up"],
  "limits": { "raw_hours": [1, 168], "days": [1, 365], "max_mb": [16, 65536], "readings": 512 } }
```

- `readings`: logged besides the defaults. `excluded`: defaults not logged, a fan or pump too
  (`fan:<device>/<channel>`). Names have no spaces or commas, and at most 512 are logged.
- `raw_hours`: how long each second is kept. `days`: how long the minutes and the events are kept.
- `max_mb`: the most the files may take. Past it the oldest seconds go first, then the oldest minutes and events.
  Removing by age doesn't trust a date more than two days after the newest record: nothing goes by age until that
  date held for an hour, then at most one day of records per hour, so a wrong date doesn't take the history.
- `status.error`: why the folder can't be used, for example a full drive. It is tried again every minute, and logging
  starts once it can be used.
- `enabled: false` stops logging and recording events, and [game sessions](game-sessions.md) too. What was kept stays
  until it is too old.
- `game_frames`: the frame rate is measured whenever a game runs, for its session.
- `status` as in `GET /api/status` (`history`).

`PUT /api/history/settings` (this PC only) takes any of the fields of `settings` and leaves the others as they are. It
saves them and answers like the `GET`. What the new settings don't keep is removed at once. A value out of range or an
unknown field gets 400, a wrong type 422.

## Export

`GET /api/history/export?readings=cpu.temp,coolant&from=-24h&to=now` downloads the history as a CSV file for a
spreadsheet, `candela-history-<date of to>.csv`:

```text
time,CPU (°C),Coolant (°C)
2026-12-11T08:00:00Z,45.25,31.2
2026-12-11T08:00:01Z,46,
```

- The file is UTF-8 with a byte order mark (so Excel reads "°C" right), and its lines end in CR LF.
- The header row has `time`, then each reading's label and unit. When two read the same, their names follow in `[ ]`. A
  label starting with `=`, `+`, `-` or `@` gets a `'`, so it is never a formula.
- Each step has a row: its start in ISO 8601 UTC, then each reading's value. With 1-second steps that is the second's
  own, else the step's average. Empty means no value.
- The parameters are the same as for `GET /api/history`. Without `points` or `step` the steps are the finest that fit:
  at most 100,000 rows and 2,000,000 values, so a day of 8 readings comes in seconds. A `step` that would give more gets 400.
- `&session=<id>` adds columns with [what the graphics card ran with](game-sessions.md) in that game session, the same
  in every row. An unknown session gets 404.

## What happened

`GET /api/history/events?from=-24h&to=now&kinds=game,alert&limit=1000` gives what happened, oldest first.

```json
{ "from": 1765440000000, "to": 1765526400000, "more": false,
  "events": [ { "t": 1765481523000, "kind": "game", "what": "started", "text": "War Thunder started",
                "subject": "War Thunder" },
              { "t": 1765482011412, "kind": "alert", "what": "raised",
                "text": "Critical temperature: too hot (CPU): every fan and pump Candela controls runs at full speed",
                "subject": "a2" } ] }
```

- `from` is a day before `to` when left out.
- `kinds` (default all), comma-separated, each with its values of `what`:
  - `service`: `started`, `stopped`
  - `power`: `sleep`, `wake`, `end_cancelled`
  - `profile`: `switched`
  - `game`: `started`, `ended`
  - `gpu`: `changed`, `trial`, `kept`, `undone`, `reset`, `preset`, `applied`, `apply_failed`, `accepted`, `stock_back`,
    `start_off`, `driver_changed`
  - `fan_safety`: `started`, `ended`
  - `device`: `connected`, `disconnected`, `error`, `reconnected`, `failed`
  - `alert`: `raised`, `cleared`, `shutdown`, `suspend`
- `text` is for people. `subject`, when there is one, is what it is about: the game, the device's or the GPU's id, the
  alert's id, the profile, the part.
- When a rule switched the profile, the text says why (`Profile Call: the microphone is in use`). For a rule that waits
  for the microphone, a full-screen game or a device, other computers get `Profile Call: an automatic rule applies`.
- `program`: `true` for a game known only by its program's name (`game.exe started`). Paired computers don't get those.
- `limit` (1 to 5000, default 1000): only the newest that many come. `more` says that older ones were left out.

`POST /api/events` is something else: it fires an event for the effects (see [Games and events](games.md)). It has no
`GET`.
