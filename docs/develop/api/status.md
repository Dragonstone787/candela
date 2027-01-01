# Status, diagnostics and problem reports

How the service is, what else runs that wants the same devices, how to stop it, and what to look at when something is
wrong.

## Status

`GET /api/status` answers with the whole status. A program on this PC that hasn't signed in gets only `version`,
`instance`, `uptime_s`, `proof` and `"signed_in": false` (see [Signing in on this
PC](README.md#signing-in-on-this-pc)). With `GET /api/status?nonce=<16 to 128 hex digits>` the answer also has the
`proof` described below. With the token you get this:

```json
{ "version": "0.1.3", "instance": "4f1c2a9b8e7d6c5b4f1c2a9b8e7d6c5b",
  "experimental_found": [], "modules_missing": [],
  "conflicts": [ { "app": "L-Connect", "devices": "Lian Li fans, hubs and AIOs",
                   "processes": ["l-connect 3", "lconnectservice"] } ],
  "admin": null, "can_elevate": null, "uptime_s": 12.3, "fps_target": 60, "fps_limit": 60, "fps": 59.9, "render_ms": 0.05, "idle": false,
  "devices": 9, "leds": 469, "brightness": 1.0, "lit_anyway": [], "active_profile": "Default", "demo": true,
  "layout_gen": 2, "scene_gen": 5, "platform": "linux", "desktop_notifications": true,
  "config": { "recovered": null, "unreadable": 0, "save_error": null },
  "data_sources_failed": [ { "id": "battery", "name": "My wheel" } ],
  "this_pc": true, "config_path": "/home/me/.config/candela/config.json",
  "gpu_start_skipped": null, "emergency_service": null,
  "game_hold": { "devices": ["asus_ene_gpu:piix4_0:42"], "holding": true,
                 "reason": "Counter-Strike 2 is running" },
  "notices": [], "listening": null,
  "tray": { "temps": true, "icon": false } }
```

- `alerts`: the alerts on now, those that ended a moment ago and the countdown to a shutdown or sleep, as `live` in
  `GET /api/alerts`: `{"active": [], "ended": [], "countdown": null}`. See [Alerts](alerts.md).
- `firmware`: new firmware of manufacturers' devices that the tray app shows a notification for, once: firmware that
  closes a security hole or replaces a withdrawn version. Usually `[]`, otherwise entries like the alerts':
  `[{"id": "firmware-example-hub_pro", "name": "New firmware: Hub Pro", "text": "Version 1.4.0 closes a security hole.", "since_s": 40}]`.
  See [New firmware](makers.md#new-firmware).
- `history`: the sensor history (see [Sensor history](sensor-history.md)):
  `{"logging": true, "readings": 14, "error": null, "bytes": 4194304, "files": 31, "oldest_ms": 1765500000000}`.
  `logging` is false while it is off in the settings or after a write failed. After a failed write `error` says why
  ("logging stopped: the disk is full; Candela tries again every 10 minutes"). `readings` counts the readings with a
  value in the last second.
- `listening`: `null`, or the website address saved in the settings couldn't be had at this start:
  `{"wanted": "192.168.1.20:7733", "why": "…", "on": "127.0.0.1:7733"}`. Candela then listens on this PC only and runs
  everything else; `notices` has a notice of it for the tray app. It tries the address again every 15 seconds. Once it
  can be had, Candela listens there as well, and `listening` and the notice go. When the address is changed in the settings meanwhile,
  Candela stops trying the old one and opens nothing there; `listening` and the notice go, and the new address counts
  from the next start.
- `desktop_notifications`: on Linux, whether an alert's notification reaches somebody: `notify-send` is installed and
  the session bus has the desktop's notification service (`org.freedesktop.Notifications`) or can start it. It is
  `null` on Windows and macOS, and in the first moments after the start, until it is known. It is looked at again every
  minute.
- `lit_anyway`: with the brightness at 0 (lights off), the names of the devices that stay lit because Candela doesn't
  drive them now: paused for another program by an automatic profile rule, handed back to their own lighting, or
  playing only effects of their own. Candela sends them nothing. Empty while the lights are on.
- `scene_gen`: goes up whenever a scene is set (an edit, another profile), in this run of the service. See
  [Scene, "Two pages at once"](scene.md#scene).
- `tray`: what the Candela app shows in the tray besides its icon. `temps` stands for the values in its tooltip, and
  `icon` for a value drawn as the icon (see [Quick control, "Temperatures in the
  tray"](quick-control.md#temperatures-in-the-tray)). The app asks `GET /api/tray` only when one of them is on.
- `data_sources_failed`: the user's data sources that are on but whose files can't be used, for Home's status line.
  `GET /api/adapters` says why (see [Adapters](adapters.md)).
- `gpu_start_skipped`: why "Apply at start" didn't apply the GPU values at this start (see [GPU tuning](gpu.md)), else
  `null`. It is `null` again once values are applied or the setting is switched.
- `emergency_service`: `null` while Candela's emergency service runs, and in a run that has none (a demo, `--no-guard`).
  Otherwise it says why the service doesn't run. Every page shows it (see [The service while it runs, "The emergency
  service"](../service.md#the-emergency-service)).
  - `{"why": "too_often", "starts": 5, "again_in_s": 2400}`: it ended 5 times within an hour. `again_in_s` is the time
    until Candela may start another.
  - `{"why": "failed", "error": "…"}`: it can't be started.
  - `{"why": "records", "error": "…"}`: it runs, but the channels fan control took over can't be written to its records
    (`fan-records.json`), so it couldn't rescue them. Candela tries again with the next change.
- `game_hold`: graphics card and RAM lighting that holds still during a game (the setting `hold_in_games`, see
  [Settings](settings.md#settings)).
  - `devices`: the connected devices it applies to, which are those whose lighting goes over the SMBus. They are the
    ones with Candela's own SMBus drivers, NVIDIA cards' lighting zones, and OpenRGB's devices on `I2C`. In demo mode
    it's the demo graphics card and memory.
  - `holding`: their lighting holds still now. It is `false` while one of them still takes frames before its hold
    begins, because it just started, is being identified, or shows an almost black moment.
  - `reason`: why, while it holds (`"Counter-Strike 2 is running"`, `"game.exe fills the screen"`). Other computers get
    `null`, as the reason can name a program that runs.
- `instance`: this run's id, 32 hex digits chosen at random when the service starts.

  The account's own service is the one with the account's own configuration file. It also writes the id to
  `instance.json` in its local data folder (`%LOCALAPPDATA%\candela` on Windows, `~/.local/share/candela` on Linux),
  with its address, process id and a secret:
  `{"id": "…", "pid": 1234, "addr": "127.0.0.1:7734", "port": 7734, "secret": "<64 hex digits>"}`. Only the account can
  read the file (mode 0600 on Linux, an access list of the account alone on Windows). A second service of the same
  account stops at once ("Candela already runs for this account at …").

  The same folder holds `minecraft.json` for Candela's Minecraft mod while that data source runs (see [Adapters,
  Minecraft](games.md#minecraft-through-candelas-mod)).
- `proof` (only with `nonce`): the HMAC-SHA256 of the text `candela-status:` followed by the nonce, as 64 lowercase hex
  digits. The key is the secret's text (its 64 hex digits). `proof` is `null` if this run has no secret, and a `nonce`
  that isn't 16 to 128 hex digits gets 400.

  Anyone can read the id, so the id alone proves nothing. The tray app and `candela open` find their own service through
  the file and send a fresh random nonce. They trust only an answer with the file's id and the right proof, which
  another account's program that took the address can't give. The secret itself is never sent. A file without `secret`
  was written by a version from before there was one. Such a service is trusted by its id as before.
- `fps_target` is the frame rate set (`fps` in [Settings](settings.md)), and the lights are never drawn faster.
  `fps_limit` is the rate they are drawn at now, which is no faster than the fastest thing that takes frames needs: a
  quarter more than the fastest device's own rate, 30 for a preview on a page, and at least 30. `fps` is the rate
  measured over the last second.
- `idle`: nothing on the LEDs moves, or the lights are off with no preview to draw, so the render loop rests. `fps` is
  then about 1 (see [Live updates](README.md#live-updates)).
- `config`: the configuration file (see [Settings, "The configuration file"](settings.md#the-configuration-file)).
  - `recovered` is `null`, or what happened at this start:
    `{"from": "file" | "backup" | "defaults", "moved_to": "<path>" | null, "problems": ["…"]}`. With `file` it loaded,
    with parts set aside or reset. With `backup` it couldn't be read, so it was moved to `moved_to` and
    `config.json.bak` was used. With `defaults` neither could be read.
  - `unreadable` counts the parts kept in the file under `unreadable`.
  - `save_error` is the last failed save. Candela tries it again by itself every 45 seconds, and it is `null` again after a save works.
- `this_pc`: the request comes from this PC (see [Network access](README.md#network-access)). The web interface hides or
  disables what other computers can't change.
- `experimental_found`: names of connected devices that wait for experimental drivers, while those are off.
- `admin` (Windows; `null` elsewhere): whether Candela runs with administrator rights, which RAM lighting over SMBus
  needs.
- `can_elevate` (Windows; `null` elsewhere): whether a Windows prompt for administrator rights elevates this same
  account. It is `false` for an account that isn't an administrator, whose prompt asks for another account's password.
  The pages then show the note without the button, since `POST /api/admin` can't work.
- `conflicts`: other lighting programs running now, found by their process names, with their running processes. LEDs
  flicker when both programs send colours, and some devices keep the other program's setup. Candela only reads the
  process list for this and ends none of them. OpenRGB isn't listed while Candela takes devices from an OpenRGB server
  (one turned on in `openrgb`, or given with `--openrgb`), because it then runs for Candela.

### Other lighting programs

`POST /api/conflicts/stop` with `{"app": "L-Connect", "processes": ["l-connect 3"]}` ends those processes and stops the
Windows services among them. `app` is the app name of a `conflicts` entry, and `processes` are those the user confirmed.
Only processes that `conflicts` names are touched, and of those only the confirmed ones. Some services need
administrator rights. If Candela runs without them, it is run once more with those rights to stop such a service, and
Windows asks the user first. If something was stopped, Candela then scans for devices again. Returns
`{"app", "stopped": ["l-connect 3", "service LightingService"], "failed": ["…: why"]}`, or 400 for an unknown app.

`GET /api/conflicts/autostart?app=iCUE` (Windows) says what starts that program with Windows:
`{"app": "iCUE", "autostart": {...}}`. `autostart` is as in the program's entry in `programs` of `GET /api/system` (see
[System](system.md#system)). 400 for an unknown app.

`POST /api/conflicts/autostart` with
`{"app": "iCUE", "start_with_windows": false, "entries": ["run_machine:Corsair iCUE5 Software", "service:CorsairService"], "services": "manual"}`
keeps that program from starting with Windows:

- `entries` are the `id`s of the entries the user saw and confirmed. They are turned off, and Candela remembers to keep
  the program off.
- `services` (optional; the saved choice when left out) is `manual` (start type Manual, the default) or `disabled` (they
  don't start at all, even when the program asks). Sent again while the program is off, it changes the services to that
  start type.
- With `"start_with_windows": true` everything Candela changed for the program is put back as it was, and the choice is
  forgotten. `entries` and `services` aren't needed then.

It returns
`{"app", "changed": ["service CorsairService"], "failed": ["…: why"], "needs_admin": false, "autostart": {...}}`.
`needs_admin` is `true` when some entries need administrator rights Candela doesn't have. They are left as they are. 400
for an unknown app, and off Windows.

The user may also turn off some shared parts: ASUS's background services, updater and driver tools (`opt_in` entries).
They are never turned off with a program by default, only when their `id` is among `entries`. Candela then remembers
them (`included`), switches them and keeps them off like the program's own entries, and puts them back with the program.
The ids of other shared or never-switched entries are ignored.

`POST /api/conflicts/keep-stopped` with `{"app": "iCUE", "keep_stopped": true}` (any system) has Candela end that
program again whenever its processes appear. It does so the way `POST /api/conflicts/stop` does, but without asking for
administrator rights. Services that need them are left running and logged. They don't make Candela stop the program
again until something else of it appears.

Candela waits 5, 10, 20 and 40 seconds between stops, and logs each stop with what was stopped. After 5 stops within 10
minutes it gives up, logs that and says so in `keep_stopped.note`. The program is then left running until Candela starts
again, the user stops it with `POST /api/conflicts/stop`, or the user turns this on again. Candela has no action of its
own that opens these programs, so a program kept stopped is ended even when the user opens it.

With `false` Candela no longer stops the program. Start with Windows is a separate choice and stays as it is. The
setting is saved in `vendor_autostart` (`keep_stopped`). The route returns `{"app", "keep_stopped": {...}}` as in
`programs` of `GET /api/system`, or 400 for an unknown app.

This is all that Candela changes:

- For a Run value or a Startup-folder file, its switch under Startup apps. That is the `StartupApproved` value Task
  Manager and Settings write: off, with the time it was turned off. Turning it on again writes back the exact bytes that
  were there, or removes the value when there was none.
- For a scheduled task (with a sign-in, boot or session trigger), its Enabled flag.
- For a service, its start type, Manual or Disabled. Turning it on again puts back its start type and its delayed-start
  flag as they were.

Nothing is deleted, renamed or rewritten. RunOnce, drivers, Windows' own tasks and parts, what a motherboard's firmware
installs, and the programs' own settings are never touched. What each entry was before is kept in the settings
(`vendor_autostart`), so turning an entry on again also works after a restart or a reinstall of Candela.

Some entries are only listed, or belong to more than one program:

- Store apps' startup tasks are only listed (Armoury Crate's and AURA Creator's packages among them). They are switched
  in Windows' Settings → Apps → Startup.
- Entries several programs use are listed with each of them and changed by none: Corsair Device Control Service, the
  Razer Chroma SDK, ENE's parts, ASUS's Ambient lighting package.
- ASUS's background services (ROG Live, AXSP, the certificate service), its updater and its driver tools are shared too,
  and changed only when the user picks them.
- Programs in Windows' own folder count as nobody's, with two exceptions: ASUS's `AsusUpdateCheck.exe` (its updater),
  and Armoury Crate's download tool in the driver store, which is listed and never changed.
- A folder with Windows' duplicate suffix (`Corsair iCUE5 Software (1)`) counts as the folder of that name.

### Kept off

While a program is kept off, Candela looks at its entries again when Candela starts, when one of the program's processes
appears (and 90 s later), and when its "Installed apps" version changes (looked at every 10 minutes). An entry the
program turned back on, or a new one (a renamed Run value, a task registered again), is turned off again, logged, and
named once in `autostart.note`. Nothing is looked at while no program is kept off. Linux: not yet
(`"supported": false`).

`POST /api/conflicts/stop`, `GET` and `POST /api/conflicts/autostart`, `POST /api/conflicts/keep-stopped`,
`POST /api/admin` and `POST /api/shutdown` answer 403 to other computers (see [Network
access](README.md#network-access)).

### Administrator rights, and stopping

`POST /api/admin` (Windows) makes Candela run with administrator rights. It sets up the login task the way
`PUT /api/system/autostart` with `{"service": "admin"}` does, with the same checks and messages: unless this account's
task is on and starts this copy, it is made anew with administrator rights. Windows asks the user, and the answer is
400 if they decline. Afterwards Candela looks whether this account now has the task on for this copy, and answers 400
with the reason if not: the prompt may have run as another account (an account that isn't an administrator, or the
hidden account of Windows 11's Administrator protection). Then it starts a helper and stops. The helper waits for this
process to end and starts Candela through the task. Returns `{"ok": true, "restarting": true}`. When Candela comes back
without the rights after all, the page that asked says so.

The answer is 400 when Candela has the rights already, and on other systems. It is also 400 when the account can change
Candela's folder without administrator rights, because it is a folder of the account's own rather than Program Files.
Any program the user runs could put its own `candela.exe` there and have Windows start it with those rights. That check
comes before any Windows prompt and also applies when an older login task exists. The message says so and names the way
out (start without administrator rights, or install for all users). `GET /api/system` has it as
`autostart.admin_refusal`.

`POST /api/shutdown` stops the service the proper way, as Ctrl+C does. The managed fan channels get their exit settings
first. Then every device is handed back to its own effect, and LCD screens to their own picture. Returns `{"ok": true,
"flash_busy": false, "flash_wait_s": 0, "firmware_busy": false}` at once. `flash_busy` is `true` while a screen's
memory is being written (a panel firmware update or a flash write) or a [manufacturer's device gets new
firmware](makers.md#new-firmware). The stop then waits for the write, at most `flash_wait_s` seconds (300 for a
screen, the package's own limit for its firmware), and the process must not be ended meanwhile; the tray app's Restart
and Setup wait as long. `firmware_busy` is `true` for a package's firmware: Setup and the uninstaller ask
`GET /api/lcd/firmware` first and then stop nothing and refuse. Versions before these fields
answer `{"ok": true}`. On Windows, closing the service's console window does the same. So does the end of the Windows session (signing
out, restarting, shutting down), which Windows waits for (see [Idle lighting, sleep and signing
out](system.md#idle-lighting-sleep-and-signing-out)).

## Diagnostics

`GET /api/diagnostics/threads?ms=1000` measures the service's threads for `ms` milliseconds (100 to 60000; 1000 by
default). The answer says how much CPU the threads of each name used in that time, the busiest first, and how much
memory is in use. Settings → Expert → Diagnostics measures 5 s at a time.

```json
{ "window_s": 1.0, "cores": 16, "cpu_pct": 4.1, "memory_bytes": 71352320,
  "threads": [ { "name": "lcd-Virtual AIO", "threads": 1, "cpu_pct": 0.97 },
               { "name": "render", "threads": 1, "cpu_pct": 0.55 },
               { "name": "tokio-rt-worker", "threads": 4, "cpu_pct": 0.3 } ] }
```

- `cpu_pct`: CPU time over the window in percent of one core (100: one core busy all the time), for all threads together
  and for each name. Threads with one name (the web server's workers, say) are added up. Linux keeps 15 characters of a
  name.
- `memory_bytes`: the memory in use, or `null` where it can't be read. On Linux it is `VmRSS`, on Windows the working
  set, whose private part Task Manager shows.

Linux reads `/proc/self/task`. Windows asks `GetThreadTimes`, which counts in steps of the clock tick (about 16 ms), so
a short window is coarse there. A minute (`ms=60000`) gives small numbers well. Elsewhere `threads` is empty. A thread
that ends during the window is missing, and one that starts counts from zero.

## The log

`GET /api/log?lines=300` returns the service's last log lines as `{"lines": [...], "status": {…}}`, oldest first and
without colour codes. Up to 2000 lines are kept in memory. `status` is the `developer_status` of
[`GET /api/settings`](settings.md#settings). The route answers only on the PC Candela runs on (403 otherwise), since the
log names devices, folders and programs.

`POST /api/log/page-error` with `{"message", "file", "line"}` is how the website tells the log about an error that broke
a page, since the window has no console. It answers 204. The log takes the message's first line, at most 300
characters, and at most ten such errors an hour. It too answers only on the PC Candela runs on.

The log file, `candela.log`, moves on to `candela.1.log` at 5 MB, and that one to `candela.2.log`. There are three files
at most.

## Licences

`GET /api/licences/candela` answers `{"text": "…"}` with Candela's notice and licence. `GET /api/licences/others` does
the same with the licence texts of everything in it (`THIRD-PARTY-LICENSES.txt` beside the program). It answers 404 in a
build without that file, one made from the source.

## Problem report

`GET /api/report` makes the text for an issue, like Settings → Expert, **Problem report**, and `candela report` in a
terminal. It answers only on the PC Candela runs on (403 otherwise). It takes a second, because it looks at the threads
that long:

```json
{ "name": "candela-report-0.2.0-2026-12-24.txt",
  "head": "Candela problem report, 2026-12-24 10:11 UTC\n…",
  "sections": [ { "id": "versions", "title": "Versions", "text": "== Versions ==\nCandela 0.2.0\n…" } ] }
```

The file is `head` and the `text` of each section that isn't left out, with an empty line before each. It is English
whatever the web interface's language. It has at most about 60,000 characters, so it fits an issue on GitHub. Candela
sends it nowhere.

| Section | What is in it |
| --- | --- |
| `versions` | Candela, the system and its version, administrator rights, command-line flags (without their values), the settings file's state |
| `modules` | installed, found without their module, other lighting programs running (those Candela knows) |
| `devices` | each device and screen: its driver's name for it, id, firmware, state, error, last error, reconnects; the sensor sources |
| `settings` | a line for each setting that isn't the default |
| `log` | each warning and error of the log files once, then the newest lines |
| `threads` | the CPU of Candela's threads and its memory; on Windows its graphics handles, and the process for NVIDIA's I²C calls ([more](../card-bus.md)) |

What is private is left out twice over (`crates/candela-daemon/src/report/`):

- **Each section is made from a list of what may show.**
  - Every text field of the settings has a rule (`settings.rs`). A password or token shows as `[set]`. Names you gave or
    go by, servers, folders, programs and serial numbers show as `[name 1]`, `[account 1]`, `[address 1]`, `[path 1]`,
    `[program 1]`, `[serial 1]`, and the same thing keeps its number. Of profiles, layouts, alerts and the like only the
    count shows. A test reads the fields from the configuration's type and fails for one without a rule.
  - The log's lines show for the parts of Candela listed in `log.rs`. The parts that name songs, programs and games show
    only that they wrote a line. Texts in quotes are left out, because every name somebody gave is written in quotes. A
    test watches over that (see [The log](../service.md#the-log)).
- **The finished text is gone over once more**. First this hides every value hidden above, the local token, this
  account's and this computer's name, the programs and whatever has a name in the settings, however short and also as an
  address has it (`Lenas%20Abend`). Then it hides what looks like an IP or MAC address, an e-mail address, a serial
  number, a key or a folder that isn't Candela's or the system's.

`POST /api/report/mask` with `{ "text": "…" }` answers `{ "text": "…" }`: the same text gone over as the finished
report is, with the devices' serial numbers known as well. Pages copy through it what may end up in public, such as
**Copy diagnostics** on a device's About tab. It changes nothing, so a paired computer may ask too. The text has at most
256 KB (400 otherwise).

`candela report [--out FILE] [--without SECTION]…` asks the running service. When none runs, it makes the report from
the settings file and the log files, then without `devices` and `threads`. It prints the report, or writes it to a new
file.
