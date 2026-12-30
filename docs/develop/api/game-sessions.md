# Game sessions

A session is one time a game was played: from when to when, how hot the PC got, what it drew and, where the frame rate
was measured, how it ran. Its figures are worked out once, when the game is over, and kept much longer than the
[history's](sensor-history.md) values (`crates/candela-daemon/src/sessions.rs`). Anything else, such as a benchmark, can
be recorded by hand.

Paired computers can read the sessions too, but not which program it was. They get no `game` and `program`, and an empty
`name` for a game known only by its program's name. They do get what the graphics card ran with (`gpu`), because a
preset's name is in their `GET /api/gpu` too. Everything that changes something is for this PC only.

## What is recorded

- A game is a program Candela knows as one: the games it follows, those Steam and the Epic Games Launcher installed, and
  the programs of automatic profiles that count as games (the rule is on, switches to a profile and its `game` isn't
  `false`) and aren't known to be something else. A game whose integration says that it runs
  counts too, and so does a program that fills the screen and that the automatic profiles take for a game. The history
  marks a game's start and end by the same programs.
- A session begins when the game is seen and ends when it is gone. If the game is back within 5 minutes, it goes on in
  the same session: after a crash, after Candela was started again, or after a short sleep. The time in between isn't
  counted (`played_ms`).
- Less than 2 minutes isn't kept, except by hand. A recording by hand ends after 24 hours if nobody stops it.
- At most 1000 sessions are kept, for at most 730 days. The oldest go first.
- With the history off nothing is recorded. The sessions already there stay and can be deleted.
- A crash of the PC loses at most the last minute.

## The list

`GET /api/sessions` lists the sessions, newest first. `?game=aces` gives those of one game, `&limit=3` (1 to 1000) the
newest of them.

```json
{ "enabled": true, "error": null,
  "sessions": [ {
    "id": "1766603700000", "kind": "game", "name": "War Thunder", "game": "aces", "program": "aces.exe",
    "begin": 1766603700000, "end": 1766610420000, "played_ms": 6720000, "profile": "Gaming",
    "gpu": { "driver": "581.15", "tuning": { "kind": "preset", "preset": "Quiet", "power_limit_w": 450.0, "core_offset_mhz": 120.0 } },
    "readings": { "cpu.temp": { "avg": 61.2, "max": 72.4 }, "gpu.power": { "avg": 241.0, "max": 312.0 },
                  "fan": { "avg": 1130.0, "max": 1480.0, "of": "Front intake" } },
    "energy": { "cpu_wh": 164.3, "gpu_wh": 449.9 },
    "frames": { "fps": 117.6, "low_1": 83.9, "low_01": 61.2, "under_60": 0.004, "frames": 790272, "seconds": 6720.0 },
    "running": false, "icon": "/api/games/icons/wt" } ],
  "most": 1000, "days": 730,
  "frames": { "supported": true, "measured": false, "problem": null } }
```

- `enabled`: the history is on. `error`: why the sessions can't be kept or read now.
- `kind`: `game` or `manual` (by hand).
- `game`: the program's name in lower case without `.exe`, the same for the same game. A recording by hand has none.
  `game` and `program` are there only on this PC.
- `begin` and `end`: milliseconds since 1970. While the game runs (`running`), `end` is now and the figures are those so
  far.
- `profile`: the one that was on the longest.
- `gpu`: what the graphics card ran with ([below](#what-the-graphics-card-ran-with)).
- `readings`: average and highest over the time the game ran, of those this PC has: `cpu.temp`, `cpu.load`, `cpu.power`,
  `gpu.temp`, `gpu.hotspot`, `gpu.load`, `gpu.power`, `gpu.clock`, `coolant` and `fan`. `fan` is the fastest fan of each
  moment, and its `of` says which one was the fastest.
- `energy`: watt-hours the processor and the graphics card used, where their power is known.
- `frames`: left out where the frame rate wasn't measured ([below](#the-frame-rate)).
- The outer `frames`: whether this system can measure the frame rate (`supported`), whether it is measured for every
  game (`measured`), and why it can't be now (`problem`).

## One session

`GET /api/sessions/{id}` answers `{"session": {…}, "previous": {…}, "frames": {…}}`. `previous` is the last time the
same game ran, or null. For a recording by hand it is the last one of the same name. An unknown session gets 404.

The readings over a session's time come from the history, as long as that has them:
`GET /api/history?readings=gpu.temp&from=<begin>&to=<end>`, and `/api/history/export` for a CSV file. With
`&session=<id>` each row of that file also has what the graphics card ran with: the columns `GPU driver` and
`GPU tuning` (the preset's name, `Default` or `own settings`), and one for each of the numbers below, as far as they are
known.

## What the graphics card ran with

`gpu` tells whether a difference to the last session comes from a new driver or an undervolt, or just from chance. Every
part of it may be missing, and sessions from before Candela noted it have none. `gpu` never names the card: no id,
serial number or place in the PC.

- `driver`: the driver's version, as its maker writes it. That is `576.02`, not Windows' `32.0.15.7602`, and AMD
  Software's version where Windows knows it.
- `tuning.kind`: `preset` while the card had every value of a saved preset (`preset`: its name then), `default` at the
  card's defaults, `own` for anything else.
- The numbers that weren't the card's defaults: `power_limit_w` (NVIDIA) or `power_limit_pct` (AMD), `core_offset_mhz`,
  `mem_offset_mhz`, `voltage_mv` (AMD) and `core_clock_max_mhz` (the clock limit, with which NVIDIA cards are
  undervolted).

`driver` and `tuning` are those of most of the session. No driver is asked for this
(`crates/candela-daemon/src/sessions/card.rs`).

- `driver` is the one the system has installed, looked up when a session begins or goes on
  (`crates/candela-daemon/src/system/driver.rs`). On Windows it comes from the registry, on Linux from
  `/sys/module/nvidia/version`. AMD's and Intel's drivers on Linux are the kernel's own and have no version. `driver` is
  left out when the PC has several cards and it can't be told which one the readings are of.
- `tuning` is what Candela has in memory. With values from Candela on the card, it reads the card every second anyway.
  Without them `kind` is `default`, and values another program set aren't seen. If something else read the card
  meanwhile, such as an open Performance page, and that reading shows some, `tuning` is left out.
- `tuning` is also left out when it wasn't known for longer than any one tuning was on, for example during an automatic
  tuning.

## The frame rate

The frame rate is counted when the on-screen display measures it anyway. With `game_frames` in the [history's
settings](sensor-history.md) it is measured from the service's start, since a game's anti-cheat may refuse a count that
begins while it runs. It is counted for a game while the game runs, and the history then logs `game.fps`. That is off at
first, because on Windows it needs administrator rights or a running RivaTuner Statistics Server. Linux and macOS don't
measure it.

- `fps`: the frames divided by the time they took, not an average of averages.
- `low_1` and `low_01`: the frame rate of the slowest 1 % and 0.1 % of all frames of the session. They come from a count
  of frames by their time in steps of 1 %, so hours of frames take no more memory than a minute
  (`crates/candela-osd/src/tally.rs`). They are left out with RivaTuner, which doesn't share each frame's time, and when
  more than a twentieth of the frames came from frame generation that couldn't be told (see the [on-screen
  display](on-screen-display.md#the-lows-and-the-frame-time-graph)).
- `under_60`: the part of the time, 0 to 1, in seconds that had fewer than 60 frames.
- `frames`, `seconds`: how many were counted, and over how long. Only frames of the game's own programs, in front,
  count.
- A gap of more than 2.5 seconds between two frames is a pause and not a frame. Loading screens that draw stay in,
  because nothing tells them from the game.
- All of `frames` is left out when less than 10 seconds or a tenth of the time was measured.

## Record by hand

`POST /api/sessions/start` (this PC only) with `{"name": "Cinebench"}` starts a recording and answers
`{"session": {…}}`. The name may be left out and is cut to 80 characters. The answer is 409 while a recording runs, or
with the history off. The recording's frame rate is that of the program that was in front the longest, if something
measures it.

`POST /api/sessions/stop` (this PC only) ends it and answers with the session, or 409 when none runs.
`GET /api/sessions` shows whether one runs.

## Delete

`DELETE /api/sessions/{id}` (this PC only) deletes one session. It answers 409 while the session runs and 404 for an
unknown one. `DELETE /api/sessions` (this PC only) deletes all but those that run and answers `{"deleted": 12}`.

## The files

The files are in the history's folder. `sessions.jsonl` has a line of JSON for each session (about half a kilobyte).
`sessions-open.json` is what runs now, written when a session begins or ends and every minute. A line that can't be read
is left out, and one of a newer version of Candela is kept as it is. A file that can't be read at all isn't written over
until everything is deleted.
