# Alerts

An alert is a rule that watches a signal, the fans and pumps, or the critical temperatures, and then does something. It
can show a notice on every page of the web interface (and in the tray icon's tooltip and as a Windows notification), switch to
another profile while the alert lasts, or shut the PC down or put it to sleep after a countdown that can be cancelled.
Every alert that starts or ends and everything it does is logged, in the service's log and in `log` below (the last
100).

The rules are saved in the configuration as `alerts`. A configuration without them gets four rules that only notify: "A
fan or pump stopped", "Critical temperature", "WireView fault" (`wireview.fault` above 0.5) and "Fan control lost"
(`no_control` for 45 s).

Alerts on a reading that only some PCs have are added when that reading is first there, once per installation. One that
was deleted stays away, and none is added next to a rule with the same condition on the same signal. The configuration
keeps which were added in `alerts_offered`. They only notify:

| Name | When | |
|---|---|---|
| Power pin current high | `gpu.pin_current_max` above 9.2 A for 5 s | ASUS's own warning level for a pin of the 12V-2x6 connector (a pin is rated for 9.5 A). With an ROG Equalizer cable ASUS warns from 17 A, so raise the limit |
| Power pin without current | `gpu.pins_idle` above 0.5 for 10 s | A pin or wire has no contact, and the others carry its share |
| Drive too hot | `disk.temp_load` above 100 % for 30 s | The drive's own warning limit where it names one |
| Drive health warning | `disk.fault` above 0.5 | Copy what matters to another drive |
| Volume nearly full | `disk.used` above 90 % for 1 min | Off until you turn it on |
| Low battery | `battery.lowest` below 15 % for 1 min | Ends when the device charges or is turned off |
| A device warns of danger | `danger` | Added the first time a device's warning has the weight `danger` or `pump_fault` |

Their `text` names the pin, the drive, the volume or the device.

Alerts speak the language of the web interface (`language` of `GET /api/appearance`). That goes for `text`, `title`, and
the names in `live` and in `log`, whose lines stay as they were said. The service's log is in English. A rule's `name`
is the one saved, and `title` is the one to show. They are the same except for the rules above, whose English name is
said in the language until the user gives them another.

`GET /api/alerts`:

```json
{ "alerts": [ { "id": "a3", "name": "Coolant too warm", "title": "Coolant too warm", "enabled": true, "when": "above",
                "signal": "aio.coolant_temp", "limit": 45.0, "for_s": 10.0, "hysteresis": 2.0, "channels": [],
                "notify": true, "sound": "strong-alert", "sound_volume": 80,
                "profile": "Quiet", "power": "shutdown", "countdown_s": 60.0,
                "state": "on", "since_s": 42, "text": "AIO coolant temperature at 46.1 °C, above 45 °C for 10 s",
                "error": null, "value": 46.1, "value_text": null, "signal_name": "AIO coolant temperature", "unit": "°C" } ],
  "live": { "language": "en",
            "active": [ { "id": "a3", "edits": 0, "name": "Coolant too warm", "when": "above", "text": "…",
                          "since_s": 42, "notify": true, "sound": "strong-alert", "profile": "Quiet", "power": "shutdown" } ],
            "ended": [],
            "countdown": { "id": "a3", "name": "Coolant too warm", "action": "shutdown", "left_s": 37.0, "total_s": 60.0 } },
  "log": [ { "at_ms": 1797016434691, "alert": "a3", "name": "Coolant too warm", "what": "started", "text": "…" } ],
  "limits": { "alerts": 32, "for_s": [0.0, 3600.0], "power_for_s": 5.0, "countdown_s": [10.0, 600.0] },
  "power_grace_s": 120, "lost_grace_s": 60, "uptime_s": 403, "demo": false,
  "power_allowed": { "shutdown": "challenge", "suspend": "yes" } }
```

## A rule

A rule has a `name` (1 to 64 characters, unique), `enabled`, and `when`:

- `above` or `below`: `signal` is above (below) `limit` for `for_s` seconds. The alert ends once the value is back by
  `hysteresis`, at `limit − hysteresis` or less (`limit + hysteresis` or more).
  A rule sent without `limit` (or with `null`) is refused with 400 "above and below need a limit".
- `lost`: `signal` has no value for `for_s` seconds. After the service starts, sensors first get `lost_grace_s` (60 s)
  to appear. A sensor of a device or screen handed back (see [Hand back](device-connection.md#hand-back)) isn't lost
  meanwhile. Nor is one that an automatic rule stops by keeping Candela off PawnIO in a game (the processor's
  temperatures, the motherboard chip's readings, an NVIDIA card's hot spot and memory), while it does and for 60 s
  after.
- `stalled`: a fan or pump stopped for `for_s` seconds. This is fan control's own check: 0 rpm while it should turn.
  `channels` (`[{"device", "channel"}]`) limits the rule to those. Empty is every fan and pump that reports its speed.
- `slower`: a fan or pump that a test run measured (see [The fan test run](fan-test.md#the-fan-test-run) under Fan
  control) turns, but clearly slower than then. That means below 75 % of the speed measured at the same duty, and at
  least 100 rpm slower, for a minute plus `for_s` seconds.
  - After a new duty the speed first has 12 s to follow.
  - The alert is over again from 82 % on. A fan that stands is `stalled`, not this.
  - `channels` limits the rule to those. Empty is every measured one.
  - No rule is there for it by default.
- `no_control`: the speed Candela should set doesn't reach a fan or pump for `for_s` seconds, because its controller is
  gone, doesn't answer or refuses it.
  - `text` names the fans by device, with the reason.
  - `channels` limits the rule to those. Empty is every fan and pump whose speed Candela sets. Devices paused, turned
    off or handed back, and fans left to their maker's program, don't count.
  - A controller with a saved speed that isn't found or doesn't open counts too, after 60 s (`missing` in
    `GET /api/fans`).
  - A controller that comes back after a moment (Candela opens it again within 30 s at first) shouldn't alert, so give
    it 45 s or so.
- `critical`: the processor, the graphics card or the coolant reached its critical temperature, the levels of the fan
  safety (see [Fan control](fans.md), Safety). It judges by itself, whether Candela runs a fan or not and also with the
  safety off; the fans' own rule is unchanged. A part whose sensor goes away while too hot keeps it on. The processor
  alone never shuts the PC down or sends it to sleep, since it protects itself: it notifies, and a power action counts
  down only while the graphics card or the coolant is too hot, from the moment one is.
- `danger`: a device's warning (`warning` in [Devices](devices.md)) has the weight `danger` or `pump_fault`
  (`warning_weight`) for `for_s` seconds: an MSI power supply with a pin or connector over its limit, an MSI cooler that
  doesn't take the speeds or whose liquid is hot, a Corsair cooler that reports a pump fault. `text` is the device's
  name with its driver's sentence, in English. A pump fault also counts as a stopped pump for `stalled`.

Only fresh signals count as values (3 s), and temperatures go through the fan curves' plausibility check (see
[Calculated sensors](sensors.md#calculated-sensors)). A missing value neither starts nor ends an alert: one that is on
stays on, and one waiting for `for_s` starts counting again. Changing, turning off or deleting a rule ends its alert.

## What a rule does

`notify` (default `true`) shows the alert on every page, and as a Windows notification (the tray app's). When the tray
app doesn't run, because its icon is turned off or the app was closed, the service starts it for an alert that notifies
or a countdown. It tries once at a time, not again for 30 minutes after a try failed, and never in demo mode.

`sound` is what an alert that notifies sounds like: `"windows"` (the default: Windows' own sound, with the
notification), `"none"`, or a sound the service plays at `sound_volume` percent (1 to 100, default 80; see
[Sounds](sound.md#sounds)). With a sound from the service the notification itself is silent, and the sound also plays
when Windows holds the notification back. It plays when the alert comes on and when another fan or pump joins it. It
doesn't play when the alert comes on again within 2 minutes of its end, unless the rule was changed. A rule with a new
`sound` that doesn't exist gets 400. One whose sound has gone since plays `ariel`.

`profile` (a profile name, or `null`) runs that profile while the alert lasts. A rule added or changed must name a
profile there is (400); another rule's profile that is gone blocks nothing. Deleting a profile leaves the rules that
switched to it with `profile` `null`. When the alert ends, the profile chosen
before comes back. The alert's profile wins over the auto-profile rules, and `GET /api/profiles` shows it as `auto` with
`"alert": "<name>"`. The user's own choice of a profile still wins, as over any rule. With several alerts asking, the
first in the list wins.

`power` is `none` (default), `shutdown` or `suspend` (sleep).

## Shutting down

A rule with a power action must hold for at least 5 s (`for_s`), so one bad reading can't do it. When its alert starts,
a countdown of `countdown_s` (10 to 600, default 60) runs first. It is shown in `live.countdown`, on every page of the
web interface and by the tray app, which opens its window for it. One countdown runs at a time. There is none in the
first `power_grace_s` (120 s) after the service starts, so a PC that starts hot can't turn itself off again and again.

On Linux, `power_allowed` has logind's answers to this account's `CanPowerOff` and `CanSuspend`: `"yes"`, `"challenge"`
(only with an administrator's password, so an alert's shutdown would be refused), `"no"` or `"na"`. It is `null` on
Windows and macOS, in the demo mode, and until the answers are known. They are asked again every minute. The page says
so under **Power** when the answer isn't `"yes"`, and the guide's [Alerts](../../guide/alerts.md#on-linux) has a polkit
rule for it.

`POST /api/alerts/cancel` cancels the countdown, from this PC or a paired computer, and answers
`{"ok": true, "cancelled": true, "live": {...}}` (`cancelled` is `false` when none ran). The PC then stays on while that
alert lasts. It can count down again only after the alert ends and starts again.

The countdown stops by itself when the alert ends or its rule changes, and when the PC wakes from sleep. After a wake it
starts over, in full, only once the alert is still on with a fresh reading, so the time asleep never counts. Alerts on
stalled fans and on the critical temperature wait 15 s after the wake for that. Those on slower fans, fans without
control and lost sensors wait 60 s.

On Windows the shutdown is forced (`ExitWindowsEx` with `EWX_POWEROFF | EWX_FORCE`) and turns the PC off fully. Open
programs are closed without asking to save, since one that asks would hold the shutdown back until somebody answers: the
countdown is the time to save or cancel. Sleep is sleep, not hibernation, and not forced. Linux uses `systemctl poweroff`
and `systemctl suspend`. In demo mode it is only logged.

A forced end can't be refused, so a shutdown never starts while a screen's memory is being written (a panel firmware
update or a flash write). It waits for the write, at most 300 s, logged as `waiting`, and then happens if the alert is
still on. Meanwhile `live.countdown` stays, with `left_s` 0, and `POST /api/alerts/cancel` still cancels it. If the PC
still runs 2 minutes after the order, that is logged once as `still_on`, with what the system answered.

## State and changes

Each rule has these:

- `state`: `on`, `waiting` (the condition holds, not yet for `for_s`; `since_s` counts), `ok`, `off` (not enabled),
  `invalid` (`error` says why; also while it is off) or `unwatched` (a `critical` rule with none of the three temperatures).
- `watched` (an enabled `critical` rule): the parts it has a temperature of (`cpu`, `gpu`, `coolant`). Its entry in
  `live.active` has `full_speed`: whether the fan safety runs the fans at full speed for it.
- `text`: what started it. For a stopped fan or pump, a critical temperature, the power pins and the WireView, a drive's
  health and fans without control it also says what to do now; where that would pass the 255 characters of a Windows
  notification, what to do comes first. The log keeps the text without it.
- `value`, `signal_name` and `unit`: the signal of rules that watch one. `value_text` says it as a person would, in the
  screen's language, for the signals of the offered alerts ("Fast SSD, 47 °C of 70 °C", "All drives fine", "All 6 pins
  carry current", "Mouse, 58 %"), else `null`.

`live` has these:

- `live.active`: the alerts on now.
- `live.language`: the language they speak (`en`, `de`, `fr`, `es` or `pt-BR`).
- `live.ended`: those that ended in the last 30 s, with `ended_s`, the seconds since. So a client that looks less than
  every second still hears of one that came and went.

Two fields of an alert say whether there is news:

- `joined_s`: the seconds since the last fan or pump that joined. An alert gets it when another fan or pump has had the
  same trouble for `for_s` while a `stalled`, `slower` or `no_control` alert is on. It is then logged as `started`
  again, but not for a fan or pump that was fine for less than 2 minutes.
- `edits`: how often a rule was changed, turned off or deleted while its alert was on, since the service started. An
  alert with a higher number is a new one, not the same trouble again.

`log` is newest first. `what` is `started`, `ended`, `countdown`, `stopped` (the countdown stopped because the alert
ended, or only the processor is still too hot), `cancelled`, `waiting` (the shutdown waits for a screen's memory),
`shutdown`, `suspend`, `failed` or `still_on` (the PC still runs 2 minutes after the order to shut down).
After a start the service adds what the history kept of the last 30 days (`started`, `ended`, `waiting`, `shutdown`,
`suspend`, `still_on`), once the history is open, older than what came since.

`POST /api/alerts` with a rule (without `id`) adds it and answers `{"ok": true, "alert": {...}}` with its new `id`.
`PUT /api/alerts/{id}` replaces one and `DELETE /api/alerts/{id}` removes it (404 for an unknown id). There can be at
most 32 rules. A wrong rule gets 400 with the reason, such as
`a rule that shuts the PC down must hold for at least 5 seconds, so one bad reading can't do it`. Only the rule added
or changed is checked: one that is `invalid` (edited by hand in the file) never blocks another, can be switched off as
it is, and a deletion is never refused. These three answer other computers 403.
