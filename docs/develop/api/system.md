# System, sleep and updates

This PC, what Candela does when nobody is at it, and new versions.

## System

These requests are behind Settings → General and This PC: how Candela starts with Windows, the drivers and programs it
relies on, and the other lighting programs it watches for. Every request here answers 403 to other computers (when
`bind` makes the service listen on the network), because the answer names installed programs, and the changes install
drivers and change what starts with Windows.

`GET /api/system`

```json
{ "platform": "windows", "admin": false, "winget": true, "winget_note": null,
  "autostart": { "supported": true, "service": "user", "task_name": "Candela (Jo)",
                 "task_disabled": false, "task_unreadable": false,
                 "entry_disabled": false, "elsewhere": null, "app": true,
                 "app_disabled": false, "can_elevate": true, "admin_refusal": null,
                 "linux_unit": null },
  "tray_icon": true,
  "dependencies": [
    { "id": "pawnio", "name": "PawnIO", "kind": "Driver",
      "needed_for": ["RAM lighting", "the CPU temperature"], "label": null,
      "optional": false, "state": "missing", "version": null, "detail": null,
      "fix": "Install it here: Windows asks for permission, then Candela uses it right away.",
      "install": { "method": "direct", "methods": ["direct", "winget"],
                   "package": "namazso.PawnIO", "update": false,
                   "version": "2.2.0", "source": "GitHub", "prompt": true },
      "links": [ { "label": "pawnio.eu", "url": "https://pawnio.eu" } ],
      "actions": [], "job": null } ],
  "programs": [
    { "app": "L-Connect", "devices": "Lian Li fans, hubs and AIOs", "running": true,
      "processes": ["l-connect 3", "lconnectservice"],
      "installed": { "name": "L-Connect 3", "version": "1.10.3" }, "installed_known": true,
      "running_known": true,
      "autostart": { "supported": true, "known": true, "on": true, "keep_off": false,
                     "services": "manual", "has_services": true, "admin_needed": false,
                     "warning": "Without L-Connect’s service, Lian Li fans may run at full speed.",
                     "note": null,
                     "entries": [
        { "id": "service:L-Connect Service", "kind": "service", "name": "L-Connect Service",
          "label": "L-Connect Service",
          "command": "\"C:\\Program Files\\L-Connect 3\\L-Connect-Service.exe\"",
          "on": true, "start": "automatic", "switchable": true, "kept": null, "shared": null,
          "with": [], "by_candela": false, "needs_admin": true } ] } } ] }
```

- `admin` (Windows, `null` elsewhere): this run has administrator rights.
- `winget` (`null` off Windows): Windows' package manager is there and can install. A winget older than 1.6.3482 counts
  as missing, because it no longer works since Microsoft retired its servers, and `winget_note` says so.
  - Candela only uses the App Installer's `winget.exe` in the account's own WindowsApps folder, never one found through
    `PATH`.
  - Candela never uses winget while it has administrator rights: that folder is the account's own, and winget would run
    with those rights too. Then `winget` is `false` without even looking for it (finding its version starts it), and
    `winget_note` says that Candela installs with the makers' own installers instead.
- `autostart` is how Candela starts with the system:
  - `service`: `admin` (this account's login task, with the user's administrator rights), `user` (the Run entry
    "Candela", without them) or `off`.
  - `task_name`: each Windows account has a login task of its own, "Candela (*account*)". The task older versions made,
    "Candela", counts while it is this account's (its account is this one, or can't be read). Setting up the account's
    own task removes it. Another account's is left alone.
  - `task_disabled`: the task exists but is turned off in the Task Scheduler.
  - `task_unreadable`: the task exists, but this account may not read it. Candela then doesn't know whether it starts
    this copy, and choosing `admin` sets it up again.
  - `entry_disabled`: the Run entry is switched off under Startup apps.
  - `elsewhere`: a task or entry starts a Candela in another folder (that folder).
  - `app`: the tray app's Run entry "Candela App" is on (`null` without `candela-app.exe`).
  - `can_elevate`: a Windows prompt elevates this same account (an administrator). For a standard user it would elevate
    another account, so `admin` isn't offered.
  - `admin_refusal`: `null`, or why `admin` can't be chosen. That is the case when the account can change Candela's
    folder (or `candela.exe`, or a folder above it) without administrator rights. Any program the user runs could then
    replace Candela there and have Windows start it with those rights at the next sign-in. Together with
    `"service": "admin"` it means that a login task made before this check still does so. The check asks Windows what
    the account's token without administrator rights may do, and refuses when it can't tell.
  - `supported` is `false` off Windows, and `task_name` is `null` there. On Linux `linux_unit` says whether the systemd
    user service `candela.service` is enabled.
- `tray_icon` (Windows, `null` elsewhere): Candela's icon in the notification area is on. It is the Candela app's icon.
  With this on, the service also starts the app when it starts in the background itself and the app isn't running in the
  Windows session. The app then opens in the tray, without its window and without administrator rights. With it off,
  an alert that notifies or a countdown still starts the app (see [Alerts](alerts.md)).
- `dependencies`, required ones first. On Windows these are `pawnio`, `winusb`, `webview2`, `nvidia`, `amd` (only with
  an AMD graphics card), `hwinfo` and `lhm`, on Linux `udev`, `i2c`, `nvidia` and `lhm`.
  - `state` is one of these:
    - `ok` or `missing`.
    - `outdated`: PawnIO before 2.2.0. FACEIT's anti-cheat blocks 2.0, and 2.1.0 can crash Windows 10 1809 to 1909.
      `install` then offers the update.
    - `problem`: there, but Candela can't use it yet. `fix` says why.
    - `not_needed`: nothing connected needs it, or it is an optional program that isn't set up.
    - `unknown`.
  - `label`: a short status for the badge when the state's word would mislead ("Not running").
  - `needed_for`: phrases that read after "Needed for". `optional`: Candela works without it.
  - `install`: set when the page can install or update it. `update` means that it updates an installed version.
    `methods` are the ways it may take, in the order they are tried, and `method` is the first:
    - `direct`: the maker's own installer (PawnIO's from its GitHub releases, Microsoft's WebView2 bootstrapper), at a
      version Candela pins. `version` and `source` name it. Candela runs it only if it is exactly the pinned file (size
      and SHA-256) with a valid signature from its maker. This works with or without administrator rights. `prompt`
      means that Windows asks for permission before it runs (PawnIO, while Candela has no administrator rights).
      WebView2 needs no permission: without administrator rights it installs for this Windows account only.
    - `winget`: winget installs `package` (`upgrade` for an update). It only comes after `direct`, and only while
      Candela has no administrator rights. 
  - `actions`: `admin` (running with administrator rights fixes it), `sensors` (its settings are in Settings → This PC).
  - `job`: the latest install from the page, running or finished in the last 10 minutes:
    `{"state": "running"|"done"|"failed", "step", "method", "progress", "message", "elapsed_s"}`.
    - While it runs, `step` is `downloading`, `checking` (size, SHA-256 and signature), `prompt` (waiting for the user
      to answer the Windows prompt) or `installing`. `progress` is how much of the download has arrived (0 to 1, `null`
      in other steps). Both are `null` once it has finished.
    - `method` is the way it took (`direct` or `winget`).
    - `message` says what it does, then how it ended, in a sentence for the page: which way installed it, and why winget
      did.
  - PawnIO is found through its "Installed apps" entry and `PawnIOLib.dll`. The module files next to `candela.exe`,
    administrator rights and the CPU temperature source's error decide `problem`.
  - WinUSB looks at the connected devices that need it (the SL-INF Wireless dongles, Lian Li USB screens) and the driver
    Windows gave each. Nothing is opened.
  - `amd` (AMD Software: Adrenalin Edition) is listed when Windows has an AMD display adapter (PCI vendor 1002). It has
    the driver version (and the Adrenalin version), and is a `problem` when `amdadlx64.dll` is missing (ADLX, which
    AMD's tools use for the card's values). AMD publishes no winget package for it, so it links to AMD's driver download
    page.
- `programs`: every lighting program Candela watches for, running or not, with its running processes and its "Installed
  apps" entry. `POST /api/conflicts/stop` stops one. OpenRGB is left out while Candela takes devices from an OpenRGB
  server, as in `conflicts`.
  - `installed_known` is `false` where installed programs can't be read, and for portable programs: G-Helper, Thermal
    Grizzly's WireView app.
  - `running_known` is `false` for a program whose process names Candela doesn't know. It is then never shown running.
    There are no such programs any more, since G.Skill's Trident Z Lighting Control and T-Force Blitz are found by their
    folders. Their processes are listed as `\g.skill\trident z lighting control\hid` and `\team group inc\blitz`.
- `programs[].autostart`: what starts the program with Windows (`{"supported": false}` off Windows).
  - `known`: Candela knows where this program starts from. It doesn't yet for T-Force Blitz, ASTRO Command Center,
    DeepCool's apps and a few others.
  - `on`: an entry Candela can switch starts it now.
  - `keep_off`: the user turned Start with Windows off, and Candela keeps it off (see `POST /api/conflicts/autostart`).
    Candela keeps its record of what it switched off until every part is back on, so a turn-on that needed
    administrator rights finishes at the next start. The uninstaller runs `candela.exe --restore-startups`, which turns
    every recorded entry and service back on, prints `FAILED <program>: <entry>: <why>` for each one it couldn't, and
    exits with 2 when some need administrator rights (the uninstaller then runs it once more elevated).
  - `services`: `manual` or `disabled`, for its services while it is off. `has_services`: it has some Candela can
    switch.
  - `admin_needed`: Candela runs without administrator rights and some entry needs them.
  - `warning`: what may stop working while the program doesn't start (fans, an updater).
  - `note`: `{"text", "at"}` (seconds since 1970) when the program turned its start with Windows back on and Candela
    turned it off again, else `null`.
- Each of the `entries` in it has:
  - `id`: what `POST /api/conflicts/autostart` takes.
  - `kind`: `run_user`, `run_machine`, `run_machine_32` (the 32-bit Run key), `startup_user`, `startup_all`, `task`,
    `service` or `packaged` (a Store app's startup task).
  - `name`: the Run value's or file's name, the task's path, the service's name, or the package family and task id.
    `label`: a service's display name or a Store app task's name.
  - `command`: what it starts. `on`: it starts with Windows now.
  - `start`: a service's start type: `automatic`, `automatic_delayed`, `manual`, `disabled`.
  - `switchable`: Candela switches it for this program. `kept` says why not: `shared`, `store_app`, `battery`
    (G-Helper's charge-limit task), `unknown_value`, `policy`, `other_account`, `driver` (came with a driver package,
    only shown).
  - `shared` and `with`: a part several programs use, what it is and who uses it. `opt_in`: a shared part the user may
    turn off with this program. `included`: they did, so it is switched with it.
  - `by_candela`: Candela changed it and knows how it was. `needs_admin`.

  The entries are listed at most every 20 seconds while the page asks.
- `programs[].keep_stopped` (any system): `{"on": true, "gave_up": false, "note": {"text", "at"}}`. `on`: Candela keeps
  the program stopped (`POST /api/conflicts/keep-stopped`). `gave_up`: it stopped trying after too many stops. `note`:
  the latest stop or the giving up, else `null`.

### Installing drivers and programs

`POST /api/system/install` with `{"id": "pawnio"}` installs (or updates) a dependency whose `install` is set. It answers
with the dependency at once and works on a thread of its own, which `GET /api/system` follows through `job`. An unknown
id is 404, one that can't be installed from here 400, and one that is being installed 409. It tries the ways in
`install.methods`:

1. `direct`: Candela downloads the pinned installer over HTTPS from its maker's own address, into a new folder under
   `C:\ProgramData` that only administrators and SYSTEM may change. Without administrator rights it is a folder of the
   account's own, and before the download starts, the account loses the right to add files or change the folder's
   rights.

   Candela checks the file there: the pinned size and SHA-256, then Windows' signature check (`WinVerifyTrust`) and the
   signer's name and root certificate. It keeps the file open, so that nothing can change or replace it until the
   installer has finished. It runs the file from that folder by its full path with fixed arguments, without a shell:
   `-install -silent` for PawnIO, `/silent /install` for WebView2. Without administrator rights PawnIO's installer
   starts through the Windows prompt ("runas"), and declining it ends the job. Afterwards the folder is deleted.
2. `winget`, only after the direct way failed before anything ran (no connection, a download that isn't the pinned
   file):
   `winget install --id <package> --exact --source winget --silent --accept-package-agreements --accept-source-agreements --disable-interactivity`
   (`upgrade` for an update). winget checks the download against the manifest's hash and asks Windows for administrator
   rights when the installer needs them. A file with a wrong signature, a declined prompt or an installer that failed
   never goes on to winget.

After PawnIO is installed, devices are scanned again and the hardware monitor starts over, so RAM lighting and the CPU
temperature use it right away. [Releasing](../releasing.md#pinned-installers) says which installers Candela pins and how
a newer version gets there.

`GET /api/system/pawnio` (this PC only) says whether the web interface should ask for PawnIO:

```js
{ "show": true,
  "reasons": [ { "what": "aio", "names": ["Galahad II LCD"], "text": "…" },
               { "what": "ram", "names": ["CMH32GX5M2B6000C30"], "text": "…" } ],
  "dependency": { "id": "pawnio", "state": "missing", "install": { ... }, "job": null } }
```

`show` is `true` while PawnIO is missing (or being installed from the page) and this PC needs it. The reasons are:

- `aio`: a cooler with a pump is connected and no CPU temperature comes from elsewhere (HWiNFO or LibreHardwareMonitor).
- `ram`: the RAM module is installed and the PC's memory table (SMBIOS) lists Corsair RGB memory.

`names` are the cooler or the memory part numbers, and `dependency` is the `pawnio` entry of `dependencies` above. Linux
has no PawnIO, so `show` is always `false` there.

### Starting with the system

`PUT /api/system/autostart` with `{"service": "off"|"user"|"admin", "app": bool}` (either part may be left out) changes
how Candela starts with Windows and returns the new `autostart`. `app` is the icon in the notification area. It sets the
app's Run entry and the setting `tray_icon` (saved), and `true` also starts the app now unless it runs.

Creating or deleting the login task needs administrator rights. Without them Candela runs itself once more with them,
which Windows asks the user for. If the user declines, the answer is 400 and nothing changes. The task is registered
through the Task Scheduler's API from its definition in memory. Afterwards Candela looks whether this account has the
task on and starting this copy, and answers 400 with the reason if not, since the prompt may have run as another
account.

Choosing a mode again repairs it. A disabled task is created again, a switched-off entry is switched back on, and a task
or entry starting another copy, or one whose program can't be read, is pointed at this one.

`admin` gets 400 off Windows, when `can_elevate` is false, and when `admin_refusal` is set. In the last case the answer
has that message, also for setting up a disabled task again. While another change runs, the answer is 409.
`candela install` (without `--user`) refuses the same way, before any prompt.

## Idle lighting, sleep and signing out

This is what Candela does when the screen turns off, the PC is locked or goes to sleep, and when the Windows session
ends. On Windows these events come to a hidden window of the service. Elsewhere nothing reports them, except waking from
sleep, which the service notices by its clock.

`GET /api/idle`:

```json
{ "screen_off": { "action": "keep", "level": 30 },
  "locked": { "action": "keep", "level": 30 },
  "screens": true,
  "session": { "screen_off": false, "locked": false },
  "dim": 1.0,
  "supported": true }
```

- `screen_off` (the screen turned off) and `locked` (the PC is locked): `action` is `keep` (the default), `dim` (to
  `level` percent of the brightness) or `off`.
- `screens`: whether the LCD screens follow these rules too (`true` by default).
- `session`: what Windows last reported. `dim`: the brightness factor in force now. When both apply, the darker one
  wins.
- `supported`: `false` off Windows, where the settings are kept but do nothing.

`PATCH /api/idle` with `screen_off` and/or `locked` objects, and/or `screens`, merges them field by field (`null`
restores a default), saves them as `idle` in the configuration, applies them at once and returns the view. Unknown
fields, a `level` over 100 and a `screens` that isn't `true`, `false` or `null` give 400.

Dimming works as `brightness` does, on the light before each device's output curve, so devices with different curves dim
alike and dim colours keep their hue. It doesn't change `brightness`, and the web interface's preview stays at full
brightness. Dimmed to 0 (`off`), the lighting rests (see [Resting](README.md#resting)).

With `screens`, the LCD screens follow without storing a brightness: `dim` darkens the pictures they're sent (a look the
screen plays itself stays as it is), and `off` turns a screen off, or shows black where it has no off. They come back as
soon as the session does. Their own brightness and the lighting's aren't touched.

Before the PC sleeps, the managed fans get their exit settings, because the PC may not come back to Candela. The
lighting is left as it is, except on devices with a look of their own for the sleep (`sleep` in Devices: off, dimmed or
one of their effects). After the PC wakes, every running device is started afresh, as it may have lost power. Fan
control takes its channels again, and unplugged devices are found by the presence check (see [Devices](devices.md)).

When the user signs out, restarts or shuts down, everything is handed back at once, fans first, then LCD screens and
lighting. Windows is asked to wait until that is done. Devices with a look for the time the PC is off show it instead of
being handed back.

## Updates

`GET /api/update` tells the version and what the updater is doing:

```json
{ "current": "0.1.0", "state": "idle", "progress": null, "error": null,
  "checked_at": 1765216800, "updated_from": null, "package": "candela-windows-x64.zip",
  "repo": "Dragonstone787/candela", "repo_locked": false,
  "needs_admin": false, "note": null,
  "available": { "version": "0.2.0", "tag": "v0.2.0", "name": "Candela 0.2.0",
                 "notes": "...", "url": "https://github.com/…/releases/tag/v0.2.0",
                 "published_at": "2026-12-20T18:00:00Z", "prerelease": false,
                 "size": 7340032 },
  "signed": true, "signing_note": null,
  "installing": null, "choice": null, "went_back_from": null, "packages": [], "firmware": false,
  "rolled_back": { "version": "0.1.17", "reason": "Candela 0.1.17 stopped (exit code 3) before it answered" } }
```

- `state`: `idle`, `checking`, `confirming` (Candela's own window asks whether to go back, see
  [Other versions](#other-versions)), `downloading` (with `progress` 0..1), `installing` or `restarting` (installed; the
  service shuts down and the new version starts with the same command line).
- `available`: the newest release of `repo` that is newer than this build and has this platform's `package`, else
  `null`. It follows the channel (see [Settings](settings.md#settings)): releases only, or pre-releases too. A check reads
  GitHub's last 20 releases, and the last 100 when none of those is on the channel (a stable release behind many betas). Versions
  compare by semver's rules (`rc.10` comes after `rc.9`).
- `error`: the last check's or install's failure. `updated_from`: the version this run replaced.
- A download that breaks off stays in the download folder, and the next try asks GitHub only for the rest (`Range`).
  The checksum and the signature judge the whole file as before: if one that was gone on with doesn't match, it is
  deleted and fetched whole. A version whose download failed (no connection, a download that broke off or doesn't
  match) is tried again on its own after 1, 6 and 24 hours, then once a day. A version whose install failed after the
  download isn't tried again on its own in this run.
- GitHub is asked without an account, so it allows 60 requests an hour for the whole internet connection, other
  programs and computers on it included. When they are used up (403 or 429), `error` says so and when it works again if
  GitHub tells, and no request goes to GitHub before then. A running Candela asks about six times a day: the check at
  start and every six hours, and the [list of manufacturers](makers.md) once a day. A failed check is tried again after 1,
  5, 15 and 60 minutes, then every hour.
- `repo`: where updates come from. That is `updates.repo`, except while they are installed with administrator rights
  (Candela runs with them, or `needs_admin`). Then `repo_locked` is `true` and `repo` is Candela's own repository
  whatever the settings say. The configuration file is the user's, so any program running as the user could otherwise
  name its own releases and have them run with those rights.
- `needs_admin`: only administrators can change Candela's folder (an installation for all users, in Program Files) and
  this run doesn't have their rights. Updates then aren't installed on their own. `POST /api/update/install` only sets
  `error`, and `POST /api/update/install_admin` installs them. `note` says so in a sentence for people (`null`
  otherwise). Candela finds out by creating and deleting a file in the folder before each check.
- `signed`: this build has Candela's release key, and installs only releases whose `SHA256SUMS` the key signed
  (`SHA256SUMS.minisig`, its trusted comment naming the release's tag). `signing_note`: `null` when signed, else a
  sentence that says that only checksums are checked.
- `installing`: the version being installed, from `downloading` on. It isn't `available` when the user picked another
  one.
- `choice`: what the user decided about `available`: `{"kind": "later", "until": 1798300800}`, `{"kind": "skip"}`,
  `{"kind": "went_back"}` or `null`. With one, no page points the version out and it isn't installed on its own.
- `went_back_from`: the version the user went back from to this one, else `null`.
- `packages`: newer versions of [manufacturers' packages](makers.md), and new firmware that matters for their devices,
  that nobody decided about yet, as `["Example Lighting 1.4.0"]`.
- `firmware`: a manufacturer's device is getting new firmware now, or its update failed or was cut off. See
  [New firmware](makers.md#new-firmware).
- `rolled_back`: `null`, or the update that didn't work, after which this version came back, and why. That version isn't
  installed on its own again, but `POST /api/update/install` still installs it. When that was a step back to an older
  version with its settings, `settings_backup` names the backup made just before, which holds this version's settings.

### Release notes

`GET /api/update/notes?version=0.2.0` answers with one release's notes, or this version's without `version`:
`{"version", "name", "notes" (Markdown), "url", "published_at"}`. They are for "What's new" after an update, when the
release that was installed is no longer `available`. They come from the release on GitHub (tag `v<version>`, else
`<version>`, in `repo`), or from `available` when it is that version.

The last 8 versions asked for are remembered for the run, a failure for a minute. GitHub is asked for at most 3 versions
a minute. Past that, a version not remembered yet gets 429. The answer is 400 when `version` isn't a plain version
(digits, letters, `.`, `-` and `+`, at most 64 characters), and 502 with the reason when GitHub can't be asked or has no
such release.

### Later and Skip

`POST /api/update/choice` keeps what the user decided about the version available, for every window and browser. It
takes `{"version": "0.2.0", "choice": "later"}` (seven days), `"skip"`, or `"offer"`, which takes either back, and
answers with the status. The choice counts for that version only: a newer one is offered at once. Only this PC may send
it, and a `version` that isn't the one available gets 400. The choices are in `update-choices.json` beside the
configuration file.

### Other versions

`GET /api/update/versions` lists what can be installed over this version, newest first:
`{"current", "versions": [{"version", "name", "url", "published_at", "prerelease", "older", "size", "problems", "settings_from"}]}`.
They are the channel's releases that have this platform's package and, in a build with the release key, a signature.

- `problems` has the ids of faults known to be in that version (`gpu_tuning`, `wireless_fans`).
- `settings_from` is when the newest backup made with it was made, in seconds since 1970, or `null`.

GitHub's answer is remembered for ten minutes, a failure for one. When GitHub can't be asked, the answer is 502 with the
reason.

`POST /api/update/install` and `/install_admin` take an optional body naming one of them:
`{"version": "0.2.0", "settings": true}`. `settings` (default `false`) also puts back that backup. Today's pairing code
stays, so one replaced since then stays replaced. After an older version was installed, `updates.auto_install` is off
and nothing newer is installed on its own until the user updates again. The setting is then as it was before.

Any program running as the user can send this request. So a service that has administrator rights asks in a window of
its own before it goes back (`state` `confirming`), which Windows keeps programs without those rights from answering.
"No" leaves `error` saying so. On other systems such a service refuses, and `candela update --install --to`
does it.

### Installing a version

`POST /api/update/check` looks now. `POST /api/update/install` installs `available`, or the version its body names
(checking first if needed). Both are this PC's only (see [Network access](README.md#network-access)) and answer with the
status at once, while the work runs in the background.

Before the service installs an update (on its own, by `install` or with administrator rights by `install_admin`) it
backs up the whole setup, `why` `before_update` with `update_to` (see [Whole setup](settings.md#whole-setup)). A backup
that can't be made is logged and the update goes on. `candela update --install` run by hand makes none.

A package is installed only when its SHA-256 matches the release. In builds with the release key the release's
`SHA256SUMS` must carry the key's signature (`SHA256SUMS.minisig`), and GitHub's digest, when there is one, must agree.
Without the key, GitHub's digest or `SHA256SUMS` is enough. The unpacked program must then start (`candela --version`
exits 0 within 30 s and names the new version) before any file is replaced.

The swap is journaled (`update-journal.json` in the program folder), so one cut short is undone at the next start. The
new version is on trial until it answers its own `GET /api/status`. If it doesn't within 60 s, stops with an error or
crashes, the old files are put back and the old version starts again (`rolled_back`). While this version is still on
trial, `POST /api/update/install` sets `error` to "the last update is still being confirmed: try again in a minute". The
files a release replaced stay next to it as `<name>.old` until the trial confirms it. Leftovers are deleted only for
Candela's own files, never a user's `notes.old`.

`POST /api/update/install_admin` (Windows, while `needs_admin`) installs with administrator rights:
`candela update --install --config <this service's configuration file>` runs with them, which Windows asks the user for
first. The request answers with the status at once (`installing`), and the service waits for the update in the
background. It ends in one of these ways:

- Exit code 0: the service restarts into the new version as after its own install. The tray app restarts into its new
  copy too.
- Declined: back to `idle` with `available` kept and an `error` that says so.
- Nothing newer after all: `available` becomes `null`.
- Any other failure: its message is in `error`.

Like `/api/admin`, it answers 403 to other computers and other sites. It answers 400 off Windows and when it isn't
needed (`needs_admin` is `false`: use `/api/update/install`), and 409 while the updater checks or installs.

`candela update [--install] [--to VERSION] [--config PATH]` is that updater on the command line, without the service. It
reads the update settings (repository, channel) from the configuration file the way the service does, and looks for the
newest release, or `--to`'s, which may be an older one. When run with administrator rights, it looks in Candela's own
repository. With `--install` it downloads the release, checks its SHA-256 and signature, checks that the new program
starts and swaps the files into its own folder, as above. It keeps a journal but has no trial, because the service that
runs next may lack the rights to put files back. It prints one line and starts or restarts nothing. The exit codes are:

- 0: a newer version was found (and installed).
- 3: already up to date.
- 1: failed, with the error on stderr.
- 2: wrong arguments.

### Settings of the updater

Settings: `updates: { check, auto_install, repo, channel, prerelease }`.

- `channel`: `"stable"` (the default: releases only) or `"beta"` (GitHub pre-releases too: betas and release
  candidates). Saved in the configuration file.
- `prerelease` (`true` while `channel` is `"beta"`) is kept for older web interfaces and configuration files. When a
  `PATCH` or a file has it, it decides the channel (`true` beta, `false` stable). New clients send `channel` only.
- Older versions kept a GitHub `token` here. It is no longer read: a `PATCH` or a file that has one is taken without
  it, and the service saves its configuration file and the last good copy without it at start.
- `repo` decides what code Candela installs, so it is only read from the configuration file. A `PATCH` that asks to
  change it, or whose merged result would differ, answers 400. Sending it back unchanged, even with spaces around it, is
  fine.
