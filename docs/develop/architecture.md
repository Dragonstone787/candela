# Architecture

The main part of Candela is the service, a program called `candela` that runs in the background. It drives the hardware,
draws the lighting and serves the web interface you control it with. The tray app, the window, your phone and a Stream
Deck all use its HTTP API.

```mermaid
flowchart LR
  subgraph In["What comes in"]
    games["Games<br/>candela-games"]
    sensors["Sensors<br/>candela-sensors"]
    sound["Sound and screen<br/>candela-audio, candela-screen"]
  end

  bus(["Signal bus"])
  engine["Lighting engine<br/>candela-core"]
  fans["Fan control"]
  api["HTTP API and website<br/>candela-daemon, web/"]
  settings[("config.json")]

  subgraph Out["What goes out, one thread per device"]
    usb["USB lights and fans<br/>candela-drivers"]
    ram["RAM and graphics cards<br/>candela-smbus"]
    net["Network lights<br/>candela-net"]
    lcd["LCD screens<br/>candela-lcd"]
  end

  games --> bus
  sensors --> bus
  sound --> engine
  bus --> engine
  bus --> fans
  bus --> lcd
  engine --> usb
  engine --> ram
  engine --> net
  fans --> usb
  api <--> engine
  api <--> settings
  clients["Browser, tray app,<br/>phone, scripts"] <--> api
```

## From a signal to light

Let's say a game reports a speed of 180.

1. The adapter's thread asks the game, takes `speed` from the answer and puts `game.speed = 180` on the signal bus,
   where the temperatures, loads and fan speeds are too. Every value expires if nobody renews it, so a game that has
   crashed can't leave a light on. (`candela-core/src/signals.rs`)
2. The engine draws a frame of the scene, which is a stack of layers with effects. A signal can control a setting of an
   effect, for example the length of a bar from 0 to 250. The layers are drawn on a canvas on which every device has its
   place. (`candela-core/src/engine.rs`, `effects.rs`, `scene.rs`)
3. Reactions are drawn on top. If you get hit in the game, for example, a short effect plays over everything else.
   (`candela-core/src/reactions.rs`)
4. The colours are adjusted to the device: its brightness, its output curve and the 8 bits it has per channel.
   (`candela-core/src/output.rs`)
5. The render thread puts the frame into the device's mailbox. The mailbox only has room for one frame, so a slow device
   always gets the newest one. (`candela-daemon/src/render.rs`, `devices.rs`)
6. The device's own thread takes the frame out and sends it, using the driver to turn the colours into bytes. No other
   thread talks to the device. (`candela-daemon/src/devices/worker.rs`, `candela-drivers`)

All of this happens 60 times a second unless the user sets another rate. While nothing moves, the engine waits for a
change and only sends about one frame a second.

## The crates

A crate is what Rust calls a package. All of Candela's are in `crates/`.

| Crate | What it does |
|---|---|
| `candela-core` | Colours, effects, scenes, the engine, signals, the `Device` trait and the product drawings. It doesn't read or send anything itself |
| `candela-daemon` | The service: threads, settings, the HTTP API, profiles, fan control, updates |
| `candela-drivers` | Drivers for USB devices, and `DRIVERS`, the table with every driver in Candela |
| `candela-smbus` | Lighting of RAM and graphics cards. On Windows, NVIDIA's I²C calls [run in their own process](card-bus.md) |
| `candela-lcd` | LCD screens and the dashboards on them |
| `candela-net` | Lights on the network: WLED, Hue, Govee, Nanoleaf, LIFX and others |
| `candela-openrgb` | A client for OpenRGB servers. Off unless you add one |
| `candela-sensors` | Temperatures, loads, fan speeds, and the motherboard's fan headers |
| `candela-gpu` | Graphics card tuning: power, clocks, voltage, fans |
| `candela-gputest` | The stability test for the graphics card. Runs in its own process |
| `candela-games` | Game adapters, War Thunder, and which game is running |
| `candela-chroma`, `candela-logiled`, `candela-lightfx` | Small libraries that games load instead of the ones from Razer, Logitech and Alienware |
| `candela-audio` | Records and analyses sound, volume, the current song, Wave Link, and the standard controls of USB headsets |
| `candela-micfx`, `candela-apo` | Audio effects, and the Windows plugin that runs them |
| `candela-screen` | The colours of your monitor, for ambient light |
| `candela-osd` | The on-screen display in games, the frame rate, and the rules for hotkeys |
| `candela-kbd` | Reads, changes and writes Windows keyboard layouts |
| `candela-displays` | The monitors: permanent ids and names, HDR, refresh rate and brightness |
| `candela-capture` | Device capture |
| `candela-maker` | The packages that manufacturers publish, and the kit to make them |
| `candela-fakeusb` | Fake USB devices for tests. Not in any release |

| Other folders | What it is |
|---|---|
| `web/` | The web interface. Plain JavaScript that is built into the service |
| `app/candela-app` | The tray app and the window for Windows |
| `app/candela-setup` | The installer and uninstaller for Windows |
| `integrations/streamdeck` | A plugin for Elgato's Stream Deck app |
| `site/` | Candela's website |
| `fuzz/` | Fuzzing of the parsers |

`candela-core` doesn't use any of the others, and `candela-daemon` uses nearly all of them. A few of the rest share
code, such as `candela-lcd`, which uses the HID part of `candela-drivers`. If a driver needs something from the daemon,
move that code to the core or pass it in.

## Threads

Candela uses normal threads that are allowed to block. Only the web server is asynchronous (Tokio).

| Thread | What it does |
|---|---|
| `render` | Draws the frames |
| `dev-<name>` | One for each device, and the only one that talks to it |
| `lcd-<name>` | One for each LCD screen |
| `sensors`, `sensors-<source>` | Read the sensors, usually once a second |
| `fans` | Fan curves and temperature limits |
| `game-<id>` | One for each game adapter |
| `process-watcher` | Notices which programs are running |
| `devices-watch` | Notices when something is plugged in or unplugged |
| `history` | Stores the readings |
| `config-save` | Writes the settings file |
| `tokio-rt-worker` | The HTTP API |

You can see them under **Settings › Expert › Diagnostics** or with `GET /api/diagnostics/threads`.

If a driver panics, only the thread of its device is affected. That thread starts the device again after a pause and
gives up after a few tries. The render thread is restarted after a panic too. If fan control doesn't answer for ten
seconds, the devices set their fans to 100 % by themselves. (`devices/worker.rs`, `supervise.rs`, [more about
this](service.md#when-something-fails))

Never hold a lock while you talk to hardware or the network, and never let a web request wait for a device. Give the
work to the device's thread instead.

## Start and stop

If the service can't run, it should find that out before it touches a device. So it first checks that no other Candela
is running, for this account (`instance.rs`) and for the hardware (`hardware_claim.rs`). Then it finishes or undoes an
interrupted update, reads the settings and opens port 7733. Only after that does it look for devices and start the
threads (`candela-daemon/src/main.rs`).

When the service stops or the PC goes to sleep, the fans come first and get the setting the user chose for that. After
them, it hands back the screens and the lighting (`session_events.rs`).

## Where settings live

| What | Windows | Linux |
|---|---|---|
| Settings (`config.json`) | `%APPDATA%\candela` | `~/.config/candela` |
| Your adapters, components, device rules and themes | Folders next to it | Folders next to it |
| Logs, sensor history, the local token | `%LOCALAPPDATA%\candela` | `~/.local/share/candela` |

If you use another file with `--config`, the folders are next to that one.

In the code, all settings are in one structure, `Config` in `candela-daemon/src/config.rs`. Every field has a default so
that an old file always loads. When you add a field, give it `#[serde(default)]`. If Candela can't read a part of the
file, it puts that part aside and shows a warning (`config/lenient.rs`).

One thread saves the settings about 0.3 seconds after a change. It writes a new file first and then replaces the old one
with it. The last good version stays in `config.json.bak` (`config/store.rs`).

## The API and the web interface

The web interface uses the same HTTP API as your scripts and gets live values over a WebSocket
(`candela-daemon/src/web.rs`, `web/`). Programs on this PC need a token, which `candela token` prints, and
`candela open` signs the browser in. Other computers have to be paired first.

Everything that could harm the PC, such as files, updates and tuning, only works from the PC itself. If you add a route
that changes something on the system, it has to call `from_this_pc`. A test in
`candela-daemon/src/web/tests/security.rs` lists these routes and fails if a new one is missing.

All routes are in [The HTTP API](api/README.md).

## How Candela finds a driver

`DRIVERS` in `candela-drivers/src/descriptors.rs` is a table with one entry for each driver: its USB ids, its module,
what it controls and how to open it. Detection, the Modules page, `candela probe` and several tests all use this table,
so Candela doesn't know a driver that isn't in it. See [Write a driver](devices/a-new-driver.md).

## Where to find things

| What | Start here |
|---|---|
| An effect | `candela-core/src/effects.rs` |
| What an API route does | `route("/api/…")` in `candela-daemon/src/web.rs` |
| A page of the web interface | `web/js/pages/` |
| Why a device isn't opened | `candela probe`, then `detect` in `candela-drivers/src/lib.rs` |
| Fan curves and limits | `candela-daemon/src/fans/` |
| Profiles that switch by themselves | `candela-daemon/src/profiles.rs` |
| Updates | `candela-daemon/src/update.rs` |
| Start, sleep, plugging in, history, notifications | [The service while it runs](service.md) |

Nearly every module starts with a comment that says what it does and why.
