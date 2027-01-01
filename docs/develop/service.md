# The service while it runs

This page follows the service from its start to its end: what it does, what happens if something breaks, and what you
have to keep in mind when you add a thread, a driver or a route. Paths are in `crates/candela-daemon/src/` unless they
say otherwise. For an overview, start with the [structure](architecture.md).

## Starting

`main.rs` goes through these steps in order, so that a service that can't run stops before it touches a device:

1. On Windows, make sure that DLLs only load from System32 (`elevation::restrict_dll_search`). The other Windows helpers
   that the service, the tray app and Setup share are in `elevation.rs` as well.
2. Check that this is the only service for this account (`instance.rs`). On Windows this works with a private namespace
   only this account can create, elsewhere with a lock on `service.lock`. If there's another one, this one ends with
   exit code 0. A service with a different `--config` counts as separate here.
3. Claim the hardware (`hardware_claim.rs`). Only one service per computer can do that, and neither `--config` nor a
   demo gets around it. Then the [emergency service](#the-emergency-service) starts.
4. Read the update journal. An interrupted update is undone, and if one is on trial, the trial goes on
   ([Releasing](releasing.md#how-an-update-gets-installed)).
5. Read the settings.
6. Open the port. If 7733 is taken, the service tries the next ones up to 7743, unless you've set a port with `--bind`
   or in the settings. An address from the settings that can't be had gives way to `127.0.0.1`, the same port or the
   next free ones (`listening.rs`); one from `--bind` ends the start. Then it writes `instance.json`, which only this account can read, with the process, the address
   and a secret for the tray app and `candela open`. Before these two trust the address, they check with
   `GET /api/status?nonce=` that the service there knows the secret (`instance_file.rs`).
7. Read the local token from `local-token.txt`, or make one the first time (`local_token.rs`). `--open-local-api` skips
   this step.
8. Look for devices and start the threads.

## Settings

`config/lenient.rs` reads `config.json`. A part it can't read is put aside under `unreadable` and tried again every
time, so a newer version may get it back. The migrations are there too (`version`, `CURRENT_VERSION`), and so is
`check_numbers`, which finds values out of range and is also used by the API.

If the file isn't JSON at all, `config/store.rs` moves it aside and uses the last good copy (`config.json.bak`) or the
defaults. A missing file next to that copy uses the copy too; only a folder with neither is a first start. A file that
can't be opened (another program holds it at sign-in) is tried again for 25 seconds, then goes the same way. When it
can't be moved aside either, which is usual for a file a program holds on Windows, the file stays as it is: the service
runs from the last good copy in memory and writes neither file, `save_error` and a tray notice say so, and once a minute
it looks whether the file can be read. Then it starts again and loads it. Without a last good copy the start ends, and
the tray app says so, also at sign-in. The last good copy is the file as it was at the
last start, but a changed pairing code, address or Tailscale switch goes into it at once.

`state.save_config()` only queues a save. `flush_config()` writes right away, which is for the end of the service. If
saving fails, you see it in `/api/status` and on the page.

## When something fails

If a thread panics, the log says which one and where. What happens next depends on the thread; the code is in
`supervise.rs` and `devices/worker.rs`.

The render thread starts again after 1 s, and later after up to 30 s.

A device's thread catches the panics of its driver. It logs an error at most every 30 s and starts the device again
after 1 to 30 s, but gives up after 3 panics in a row (`failed`). After 3 failed restarts it opens the device again. If
the new handles don't last a minute either (`WorkerStatus::cycles`), it waits 30 s, then 60 s. After the
fourth time in a row it stops until somebody looks for devices again, or until the PC wakes from sleep: then each
device given up gets one more try, 2 s after the one before.

LCD screens are handled the same way in `LcdManager`, except for the panel on ASUS motherboards. That one gets ten tries
in total, no matter what failed (`lcd/panel.rs`).

If a device's thread hasn't heard from fan control for 10 s, it sets its channels to 100 %. Fan control also asks for
100 % itself after 3 failed rounds. What happens at a critical temperature is in `fans/safety.rs`.

## The emergency service

If the whole service crashes or freezes, a second process rescues the fans. It's started with the service and waits.
[The emergency service](emergency-service.md) explains how it works and what a driver has to do for it.

## The card bus process

On Windows, NVIDIA's I²C calls run in a process of their own, `candela --card-bus`, because they leak graphics handles.
See [The card bus process](card-bus.md).

## Mouse settings of a profile

A profile can change settings that a mouse stores itself. `profile_devices.rs` says what the profile wants, and
`devices/for_now.rs` sets it with `Device::set_option_for_now` on the device's own thread.

- Before that, the mouse's own values are written to `devices-journal.json`, under a name for the device itself
  (`Device::itself`) that is the same with the cable and with the receiver.
- Some devices save everything they have when you save one setting, the profile's values included. So before
  `set_option` runs, `ForNow::change` puts the mouse's own values back and reads them. If that fails, nothing is saved.
- A value that is neither the profile's nor the mouse's own was changed by somebody else, and it stays.
- The mouse's own values come back whenever the worker lets go of the device: when it's paused, turned off, or the
  service ends. While the PC sleeps, the profile's values stay, and they are set again after it wakes up.

## The log

People attach the log to public issues, and the problem report removes everything in quotes from it (`report/log.rs`).
So two rules apply to every log line and to every error that can end up in one:

- Put everything a person has named in quotes with `{name:?}`: profiles, lights, sound devices, programs, windows,
  files, servers and paths of a request.
- For a device, use `said()` from `candela_core::device`. You get the name from the driver, or the name in quotes if
  somebody gave it to the device, as with a light on the network, an OpenRGB device or a dashboard window.

A test in `report/lines.rs` reads the log lines from the source code and fails if a value is neither in quotes nor on
its list of harmless ones. If you add a part to Candela that logs something, add the part to a list in `report/log.rs`.
The parts that talk to the hardware are exempt from the test, because they only name products.

## Plugging in and unplugging

Every 2.5 s, `hotplug.rs` checks which USB devices are there. No driver opens a device for that.

- If the interface of a running device is missing twice in a row, the device is told that it was unplugged.
- If there's new hardware, or a device is due for another try, a scan starts that only opens those
  (`DeviceManager::scan` with `ScanKind::Auto`).
- Never open a device twice, because the questions a driver asks at the start would end up in the middle of the running
  thread's conversation. That's why a scan gets a list of the USB ids it may open.
- Devices behind the same source are looked for together: the wireless fans of one radio, RAM and graphics cards on one
  bus, everything from one OpenRGB server.
- Outside of Windows, this thread also notices that the PC slept, because the clock has then jumped more than 10 s
  further than the process's own time.

## Restarting after a crash on Windows

The login task runs `candelaw --background`, which starts the service and starts it again after a crash, or if the
emergency service has ended it (`bin/candelaw.rs`). A service that was started by an update or by `candela open` has no
`candelaw`, so it starts one for itself with `candelaw --watch-service <process id> <its arguments>` (`watched.rs`).
After an update it only does so once the trial is over.

## Sleep, shutdown, lock

On Windows, a hidden window on its own thread gets the messages about shutdown, sleep, the display and the lock
(`session_events.rs`).

Fans always come first. At shutdown the order is fans, game lighting, render, games, and then the screens and the
lighting.

- A channel whose exit setting is a fixed speed stays at its current speed when the PC shuts down
  (`fans::control::power_off_exit`), so the fans don't change while Windows is closing. On a device that remembers its
  speed without power, a pump gets at least its exit speed and a fan at least 60 % (or its exit speed, if that's lower),
  because the PC may start without Candela next time.
- The records of fans that were handed back are removed before the devices are released (`session_events::hand_back`),
  or the next start would think there was a crash. Corsair's hubs lose their records once their stop has worked
  (`DeviceManager::stop_all`). The service also ends the emergency service, which has asked Windows to be closed after
  it, and starts no new one while the session ends.
- If Windows cancels a shutdown, `candelaw` starts the service again (`EndWatch`).
- After waking up, every running device is started again.
- A stability test or tuning search, and a screen's firmware update, keep the PC awake while they run
  (`session_events::StayAwake`; on Linux through `systemd-inhibit`, where it is there). A sleep all the same ends a
  test's step without a verdict ("the PC went to sleep"), and the run with it, both when Windows announces it and when
  the wake is noticed only afterwards (`session_events::sleeps`).
- When the screen is dark or the PC is locked, every frame is multiplied by a factor in `DeviceManager::post_frame`.

Some devices can show something while the PC sleeps (`sleep_lighting.rs`, `devices/sleep.rs`). The driver says what in
`Device::sleep_lighting` and shows it in `Device::show_sleep`. Before sleep, each device's thread gets `Suspend` and
`Command::Sleep` with one deadline for both, and a thread that's late skips the effect. Only
`Device::store_sleep_effect` may write to the flash, and only when the user has picked an effect the device keeps there.

On other systems, Candela doesn't find out about sleep or shutdown in advance yet. A logind listener would have to call
`session_events::suspending`, `resumed` and `session_ending`.

## Threads that wait

Fan control, sensors, alerts and the history do something every now and then. In between they wait with
`state.shutdown.wait_until` or `wait_while` (`shutdown.rs`), which wake up at once when the service stops. Don't use
short sleeps that check a flag. If you change something that a `wait_while` asks about, call `state.shutdown.ring()`
right after the change.

## The render loop

`render.rs` draws with the `Engine`, whose files are in `candela-core/src/`. It draws at the frame rate set at most, and
no faster than whatever takes frames needs (`frame_rate`): a quarter more than the fastest running device's `max_fps`,
so that `worker::Sampler` has a picture between two frames for each, 30 for a page's preview, and at least 30. Previews
and canvas pictures keep their own beat (`next_after`). Effects have to move by `dt` and never by a count of frames,
because the rate changes while they run.

The loop rests while `Engine::is_settled()` is true, which means that nothing moves, no fade, reaction or highlight is running, and the
last two pictures were the same. While it rests, it checks bound signals every 33 ms, and new viewers and game lighting
every 100 ms. It still sends one frame a second.

If you change what the devices show without going through the engine, you have to call `state.render_wake.wake()`.

A device's thread sometimes sends a frame again even if it hasn't changed (`Device::resend`), because some devices
accept a frame without showing it.

### Devices that only take still colours

`OutputMode::Still` is for devices that store every colour they get, or might do so ([Safety
rules](devices/safety-rules.md#devices-that-save-every-colour)).

- They get a frame when it has stayed the same for 0.9 s. If the lighting doesn't stand still, they get one colour that
  fits it (`Engine::one_colour`), the accent colour, or one of their own effects (`DeviceSettings::still_shows`).
- A driver lists the device's own effects in `Device::own_effects`, each with what it looks like (`OwnKind`), and starts
  one in `Device::play_own`. `Engine::own_play` picks the one that is closest to the lighting (`close_to` in
  `engine/own_play.rs`).
- `StillRecord` in `devices/still_record.rs` limits the writes. 60 are allowed at once, then one every ten minutes, or
  one an hour if the device definitely stores every change (`Device::still_wear`). Starting an effect counts as well.
  The count is kept in `still-writes.json` next to the settings, so a restart doesn't reset it. A time in it later than
  now (written while the date was ahead) counts as now, when read and when used. If the file can't be
  read, it's renamed to `.bad`, and all devices count as used up from then on. While no write is allowed, the device's
  status says when the next one is.
- Some devices, for example some lamps, only tell you what they are once they're connected. Return `Still` until you
  know. Candela notices the change within a second.
- These devices are written to so rarely that Candela wouldn't notice if one is gone. With
  `Capabilities::with_keepalive`, `Device::keepalive` checks now and then without writing anything.

### The picture behind the Lighting page

While a page needs it, `Engine::render_grid` draws the linked layers again on a grid of points. It uses layers of its
own and copies the clock of each running one. If your effect has a clock or a phase, implement `Effect::clock` and
`set_clock` and move the clock by `ctx.clock_dt()`. Otherwise the picture and the LEDs drift apart.

### Loops for wireless fans

Some wireless fans play a recorded loop, and `Engine::device_cycles` (`engine/cycle.rs`) draws one cycle for them. If
your effect colours each LED independently, only colour `shown_leds` (`effects.rs`). If it remembers something for each
LED or adapts to the LEDs it lights, colour all of them. A test checks this for every effect.

## Signals

Signals are in `candela-core/src/signals.rs`. Every value expires: after 10 s for sensors, after 30 s or three polls for
games, or whenever you say with `set_for`. Reading skips old values, so nobody has to delete them. Thresholds are
calculated when a value comes in (`signals/thresholds.rs`), and their events wait there for the render loop.

## The sensor history

The code is in `history.rs` and `history/`. A thread takes the readings every second and keeps them in memory. They're
written to the files every minute, and the lowest, average and highest value of each minute follow every 15 minutes.
When the service stops, everything is written.

The files are in the folder `history` next to the logs, or next to the settings with `--config`: `sec-<n>.hist` with the
seconds of one hour, `min-<n>.hist` with the minutes of one day, and `evt-<n>.hist` with the events. New records are
only added at the end of a file, and each has a checksum. `format.rs` describes them.

- After a crash, the last record may be broken, and the file then ends before it. Missing minutes are calculated from
  the seconds.
- Old data is deleted by age. If the folder is still too large after that, the oldest data goes first.
- If the disk doesn't work, 10 minutes stay in memory, and Candela tries again every 10 minutes. `/api/status` says why.
- Anything can add an event with `state.history.event(kind, what, text, subject)`. Events have their own queue, so you
  never wait for the disk. The same event is only kept once in 5 s.
- A query (`history/query.rs`) only holds the lock while it notes which parts of the files it needs. Steps under a
  minute come from the seconds, longer ones from the minutes.

## Game sessions

The code is in `sessions.rs` and `sessions/`. What gets recorded, and the routes, are in [Game
sessions](api/game-sessions.md).

- The sessions have no thread of their own: the history calls `sessions::tick` every second. Without a game, that only
  looks at the list of running programs, which the profiles need anyway. With one, it reads ten more values. Two
  sessions at once took 0.03 % of one core in a debug build.
- `programs/running.rs` decides which program is a game, for the sessions and for the marks in the history.
- `sessions/track.rs` decides when a session begins and ends. The time and the running programs are passed in, so the
  tests can play through a whole evening in a moment.
- Frames come from the same reader as the on-screen display (`game_frames`). They're counted by their duration in
  `candela-osd/src/tally.rs`, which doesn't need more memory after hours. The lows calculated from it are at most 1 %
  off the exact ones.
- `sessions/card.rs` notes every 10 seconds how the graphics card is running. It uses what the service already knows
  (`candela_gpu::Service::last_read`, `gpu::watch::tuned_cards`), so it doesn't ask or wake a driver. The version of the
  driver is read once when a session begins or goes on, from where the system stores it (`system/driver.rs`: Windows'
  registry, `/sys` on Linux). All sources have to return the same text for the same driver, or it looks like a new one.
- `sessions/store.rs` writes the file with the finished sessions anew with every change, and the running session every
  minute.

## Alerts, notifications and sounds

The service decides when an alert is on. The tray app shows the Windows notification (`notices.rs` and `win/notify.rs`
in `app/candela-app/src/`).

- The app reads `/api/status` every 10 s, and right away when the service sets the event `Local\Candela.App.Look`
  (`tray.rs`), so that the notification and the sound come together.
- Each time an alert comes on, there's one notification. An alert that was already on less than 2 minutes ago counts as
  the same one, so a fan that keeps stopping doesn't spam you. If another fan joins in or the rule was changed, there's
  a new one.
- Since Windows 10 2004 the notifications are marked as urgent, so that they can show in Do Not Disturb, which Windows
  11 turns on in games. Windows asks the user once whether that's okay, and the app only reads the answer. In a quiet
  moment the app introduces its alerts with one notification of its own (`App::introduce_alerts`).
- Windows only shows notifications of programs it knows. So the app writes
  `HKCU\Software\Classes\AppUserModelId\Candela.App` when it starts, and the uninstaller removes the key. The
  uninstaller also removes `Software\Candela\Boot`, where the service notes this start of Windows and what its search
  for memory sticks did in it.

The service plays the sounds itself (`sounds.rs`, `sounds/`), because the Windows sounds a program can use stay silent
in Do Not Disturb. The built-in ones in `sounds/files/` were made for Android and Firefox OS, and by Google for any app.
`scripts/make-sounds.mjs` downloads them, cuts them and makes them equally loud, and the tests check their length,
loudness and clicks. If a user adds a sound, the page converts it to WAV and the service writes it again, so only the
samples and the name are kept.

## A request to the API

`web.rs` builds the router. A request goes through these steps:

1. the security headers (`request_checks::security_headers`)
2. the checks of `Host` and `Origin` (`request_checks::middleware`)
3. pairing, for other computers (`web/pairing.rs`)
4. the local token, for programs on this PC (`web/local_auth.rs`)

There are two listeners for the same router, the normal one and one on the PC's Tailscale address if that setting is on
(`web/tailscale.rs`). `web/listener.rs` limits the connections of other computers for both together.

- A route that changes something on the system has to call `from_this_pc(peer)` first. Add it to the list in
  `web/tests/security.rs` and to [The HTTP API](api/README.md#this-pc-only). A check compares the two.
- If a request has lighting or profiles in its body, read it with `parse_checked`, which tells the caller which part has
  the wrong shape (422) or which number doesn't fit (400).
- A request must never wait for a device or the network. Pass the work to the thread that owns it.
