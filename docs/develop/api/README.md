# The HTTP API

Everything the web interface does goes through this API, so your own scripts and programs can do it too.

**On this page:** [Pages](#pages) · [First request](#first-request) · [Request checks](#request-checks) ·
[Signing in on this PC](#signing-in-on-this-pc) · [Network access](#network-access) · [Live updates](#live-updates) ·
[Website files](#website-files)

## Pages

| Page | What is on it |
|---|---|
| **The service** | |
| [Status, diagnostics and problem reports](status.md) | Status, other lighting programs, administrator rights, stopping, threads, the log, the problem report |
| [Settings and the whole setup](settings.md) | The settings, the configuration file, the whole setup as one file, backups |
| [System, sleep and updates](system.md) | Drivers and programs to install, starting with the system, idle lighting and sleep, updates |
| [Modules and coding agents](modules.md) | Which drivers and parts are installed; lights for coding agents |
| [Manufacturers](makers.md) | Manufacturers' own packages: adding, versions, the list of manufacturers |
| [Themes and appearance](themes.md) | Colour themes, importing them, Open VSX, the appearance settings |
| [Home's dashboards](home-dashboards.md) | The tabs and cards of the start page |
| **Devices** | |
| [Devices](devices.md) | The list of devices with every field, changing one, output curve, highlight, what is supported |
| [Reconnecting, handing back, sleep and reset](device-connection.md) | Opening a device again, a new search, handing it to another program, sleep, resetting a Corsair hub |
| [Setup and stored settings of a device](device-setup.md) | What is plugged into a controller, parts of a plain LED port, stored settings, headsets |
| [Where devices are on the layout](device-placement.md) | Parts, rows, headers, CPU socket and PCIe slot on the layout; drawings; the canvas preview |
| [Zones and options of particular products](device-products.md) | Zones, options and ids of particular products |
| [Lights on the network](network-lights.md) | WLED, Govee, Nanoleaf, Hue, Elgato, LIFX, Twinkly, Yeelight, WiZ |
| [Components, shared files and device rules](components.md) | LED layouts of fans and strips, device rules, importing shared files |
| [Device capture](device-capture.md) | Recording what a maker's program sends to a device |
| **Lighting** | |
| [Scene](scene.md) | Layers, reactions, bindings to signals, effects of one device or a group |
| [Effects, saved looks and quick lighting](effects.md) | The effects and their settings, pause, saved looks, quick lighting |
| [Animations and game effects](animations.md) | Animations and their motions, areas, effects from a game's values, the library, trying one |
| [Profiles](profiles.md) | Profiles, profile files, lighting from other programs, auto-profiles, programs that start with a game |
| [Screens](screen-ambience.md) | Monitors as a source of colours |
| **Fans and graphics cards** | |
| [Fan control](fans.md) | Fan and pump channels, curves, the safety override |
| [The fan test run, and fan curves from other programs](fan-test.md) | Measuring a fan's speeds; fan curves from other programs |
| [GPU tuning](gpu.md) | Graphics cards: values, changing them, the crash check |
| [GPU presets](gpu-presets.md) | Presets, and presets from other programs |
| [GPU benchmark](gpu-benchmark.md) | Candela's benchmark and installed ones, with their results |
| [GPU stability test](gpu-stability-test.md) | The stability test: runs and crash records |
| [Automatic tuning](gpu-automatic-tuning.md) | The search for better values |
| **Values** | |
| [Hardware monitor](sensors.md) | Readings, the parts of the PC, calculated sensors |
| [Signals and thresholds](signals.md) | Named values, setting your own, thresholds that fire events |
| [Alerts](alerts.md) | Rules that notify, switch the profile or shut the PC down |
| [Sensor history](sensor-history.md) | Readings of the last 24 hours and 30 days, and what happened |
| [Game sessions](game-sessions.md) | How each game ran, how hot the PC got and what it drew |
| **Screens** | |
| [LCD screens](lcd-screens.md) | LCD screens: modes, settings, stored pictures, firmware, dashboard windows |
| [Dashboard layouts and pictures](lcd-layouts.md) | The format of dashboards, themes, pictures |
| [Packs](packs.md) | Screens with their pictures, lighting looks, games, animations and areas in one signed file |
| [On-screen display](on-screen-display.md) | The display over games: layers, frame rate, lows |
| **Sound** | |
| [Sound and the song playing](sound.md) | What the lighting listens to, the song playing, sounds of alerts |
| [Audio effects](audio-effects.md) | Effects for microphones and outputs |
| [Test recordings, who hears the microphone, measuring](microphone-tests.md) | Test recordings, who hears the microphone, setting up by measuring |
| [Audio mixes](audio-mixes.md) | Programs and sounds mixed into the microphone |
| [Programs, ChatMix and game profiles](audio-programs.md) | Each program's output and volume, ChatMix, game profiles |
| [Elgato Wave Link](wave-link.md) | Keeping Elgato Wave Link's effects alive |
| **Games** | |
| [Games and events](games.md) | Running games, events, the catalogue; Minecraft and War Thunder |
| [Adapters](adapters.md) | Adapter files: list, save, delete, push |
| [Games that light the devices](game-lighting.md) | Lighting that games send through the SDKs of Razer, Logitech, Corsair, SteelSeries, ASUS and Alienware |
| **Control from elsewhere** | |
| [Quick control, hotkeys and the tray](quick-control.md) | Actions for keys and scripts, `candela do`, hotkeys, the tray icon |
| [Keyboards and keyboard layouts](keyboards.md) | Keys stored in a keyboard, games' keys, Windows keyboard layouts |
| [Home Assistant (MQTT)](home-assistant.md) | Home Assistant over MQTT |

A check in CI (`scripts/check-docs.py`) compares these pages with the routes in the code, so every route is here.

## First request

```sh
curl -H "Authorization: Bearer $(candela token)" http://127.0.0.1:7733/api/signals
curl -H "Authorization: Bearer $(candela token)" -H "Content-Type: application/json" \
     -X POST -d '{"action": "lighting_toggle"}' http://127.0.0.1:7733/api/quick
```

The first command reads the signals, the second turns the lighting off or back on. Both send the token that
`candela token` prints, because every program on this PC has to [sign in](#signing-in-on-this-pc).

By default the service listens on `http://127.0.0.1:7733`. You can change that with `--bind` or the `bind` setting. Each
Windows account runs a service of its own, so the port may be taken already. The default address then moves on to the
next free port, up to 7743. An address set with `--bind` is used as it is, or not at all. One saved in the settings that
can't be had at the start gives way to `127.0.0.1` with the same port, or the next free one, so everything else still
runs; `listening` in [`GET /api/status`](status.md) and a banner say so.

Requests and responses are JSON. Errors come back with a 4xx or 5xx status and `{"error": "message"}`. That includes
request bodies the service can't read: 400 for broken JSON, 415 without `Content-Type: application/json`, and 422 for
JSON of the wrong shape.

Scenes, device and group scenes and profiles are checked field by field, and the error message names the place. You get
422 ``layers: invalid type: integer `5`, expected a sequence``, for example, or 400
`layers[0].effect.angle: 1e+39 is out of range` for a number the field can't hold.

Device ids and profile names can contain characters such as `:`, so always put them through `encodeURIComponent` in
paths.

## Request checks

Script adapters can run programs, and these checks are what keeps a web page from creating one. They look at three
headers, and a request that fails a check gets 403. The log gets one line a minute about such requests, with how many
more came.

- `Host` must be `localhost` or an IP address, optionally with a port. This blocks DNS-rebinding attacks from web pages.
  The check covers every path, the web interface's files included. A request without a `Host` header is refused too. A
  `Host` without a port counts as port 80. A `GET` or `HEAD` of a page (not `/api/`) under a name gets, with its 403, a
  small HTML page that links the address that works: `localhost` and the port on this PC, else this PC's address the
  connection came in on.
- `Origin`, if there is one, must be the service's own, with the same host and port as `Host`. This applies to all
  requests to `/api/`, whatever their method, to requests on any path that change something (`POST`, `PUT`, `PATCH`,
  `DELETE`), and to the WebSocket. An `Origin` of `null`, which sandboxed frames and `file:` pages send, is refused as
  well.
- Requests to `/api/`, whatever their method, are refused when the browser marks them `Sec-Fetch-Site: cross-site` or
  `same-site`. The second means another port of this PC. The web interface's own requests are `same-origin`, and an
  address typed in or opened by `candela open` is `none`.

Reads of the API are checked too because some of them do something: `GET /api/audio/devices?inputs=true` opens the
microphones, and `GET /api/update/notes` and `GET /api/update/versions` ask GitHub.

A link on another site may still open the web interface's files, `/local` and `/pair`.

Tools such as `curl`, scripts and game-state integrations send neither `Origin` nor `Sec-Fetch-Site`, so they pass these
checks. They still have to sign in (next section).

## Signing in on this PC

On Windows the service can run with administrator rights, and every program and every account on the PC can reach
`127.0.0.1`. That's why a request to `/api/` from this PC needs the **local token**.

The token is 64 hex digits (256 random bits) in the file `local-token.txt` in the account's local data folder. That
folder is `%LOCALAPPDATA%\candela` on Windows, `~/.local/share/candela` on Linux and
`~/Library/Application Support/candela` on macOS. Only the account can read the file: it has mode 0600, or on Windows an
access list of the account alone. The service makes the token at its first start and keeps it across restarts and
updates.

Without the token the answer is 401, with `WWW-Authenticate: Bearer realm="Candela"`:

```json
{ "error": "sign in to Candela on this PC first: open Candela from its tray icon or run `candela open`; scripts send the token `candela token` prints as `Authorization: Bearer <token>`",
  "local": true }
```

- **Scripts** send `Authorization: Bearer <token>` with every request. `candela token` prints the token. If it can't, it
  says why: no service has made a token yet, or the file belongs to another account.

  ```sh
  curl -H "Authorization: Bearer $(candela token)" http://127.0.0.1:7733/api/devices
  ```

  ```powershell
  $t = candela token
  Invoke-RestMethod http://127.0.0.1:7733/api/devices -Headers @{ Authorization = "Bearer $t" }
  ```

  A script can also read `local-token.txt` itself. It then has to trim the line end.
- **Browsers** get the cookie `candela_local_<port>` (`HttpOnly`, `SameSite=Strict`, `Path=/`, for 30 days). The
  cookie holds a browser session, never the token. A session is `<id>.<mac>`: an id (32 hex digits, the first 8 are the
  day it was made, counted from 1970, the rest random), and the HMAC-SHA256 of `candela-local-session-2:` and the id
  with the token as the key (64 hex digits). The service keeps no list of sessions. A session lasts across restarts as long
  as the token stays the same, and a new token ends every session. A session made 30 days ago or more is refused like a
  wrong one. When a browser uses a session made on an earlier day, the answer sets the cookie again with a new session of
  today, so only a browser that leaves Candela unused for 30 days has to sign in again. Browsers send the cookie to every
  port of the host, so any other web server on this PC that the browser opens gets the session too.
  Sessions work only in the cookie. As `Authorization: Bearer` they are refused, and nothing gets the token from them.
- So the cookie is only half. The page that `/local` opens also gets a **key**, `<id>.<mac>` with an id of 24 hex digits
  and the HMAC-SHA256 of `candela-local-page:` and the id. It keeps the key in `localStorage` (`candela.pageKey`), which
  browsers keep apart for each port. The page sends it as the header `X-Candela-Key`, as a second WebSocket subprotocol
  `candela-key.<key>` after `candela` (which the service answers with), and in a download's address as `candela_key`
  (`GET` only). A key ends with the token, as a session does. A request that carries the cookie without the key gets the
  web interface's files and the pictures of makers' packages, games and programs (`GET /api/makers/{id}/files/{name}`,
  `/api/games/icons/…`, `/api/games/art/…`, `/api/programs/icons/…`, `/api/audio/apps/{exe}/icon`), and is refused
  everywhere else like one without a cookie. The token as `Authorization: Bearer` needs no key, for any route and for
  `/api/live`.
- Sessions made before pages had keys (signed with `candela-local-session:`) only trade themselves: `POST /api/local/key`
  with such a cookie answers `{"key": "…"}` and sets the cookie to a session of today. A page that was open while
  Candela was updated does this by itself and starts again. With the token, or a session and its key, the answer is a
  key alone; with a session alone, 401. Nothing makes those older sessions any more, so they end within 30 days.
- A browser gets its session with a ticket, so that the token is never in an address:
  1. A program that has the token asks `POST /api/local/ticket` for a ticket, with the token or a session. This works
     from this PC only. The answer is `{"ticket": "<32 hex digits>", "link": "/local?ticket=…", "expires_s": 10}`.
  2. The browser opens `GET /local?ticket=…`. This works once and within 10 seconds. The service sets the cookie and
     answers with a short page (`Cache-Control: no-store`) that keeps the page's key and goes on to `/`, and a
     `#/route` after the link stays. If the ticket is wrong, used or expired, the answer is 303 to `/` without the
     cookie.

  `candela open` and the tray app do this for you. The tray app signs its window in again whenever the web interface
  says that it isn't signed in, for example after a new token or with a fresh window profile.
- On a PC that several accounts use, another account's program could get in between. When `candela open` or the tray app
  opens the link in a browser, the ticket is in the browser's command line while it starts, and other accounts' programs
  can read command lines. In those seconds one of them could open the link first. That program then has a browser
  session and can do what that browser could do, but it never gets the token. The browser the link was meant for isn't
  signed in then and says so. Opening Candela again signs that browser in. The other session ends with a new token
  ([Settings](settings.md#settings)).
- Candela's own programs are the tray app, `candela open`, `candela theme reset`, `candela report`, `candela gpu-stock`,
  Setup and the Stream Deck plugin. They send the token only to the service their instance file names, and only right
  after it proved itself for a fresh nonce (`GET /api/status?nonce=…`, see [Status](status.md#status)). A program that
  took the port after the service ended gets nothing.
- WebSocket upgrades (`/api/live`) need the token, or a session and its key, in the same way. The web interface's
  cookie goes with them and the key as the subprotocol. A client that asks for no subprotocol gets none back.
- Tokens and sessions are compared in constant time. The local token never counts from another computer. Requests from
  there need the pairing code ([Network access](#network-access)).
- These work without a token:
  - The web interface's files, which is everything outside `/api/`. The page that says how to sign in has to load.
  - `/local`, `/pair` and `POST /api/pair`. The last two are for pairing, which needs the pairing code.
  - `POST /api/adapters/{id}/push`. Games send it from an address in their own files. Each push needs its adapter's own
    token and only brings game state in.
  - `GET /api/status`. Without a token it answers only what finds and proves the service:
    `{"version": "…", "instance": "…", "uptime_s": 12.3, "signed_in": false}`, with `proof` for a `nonce` (see
    [Status](status.md#status)). The tray app, `candela open`, Setup and the updater find the service with it. The web
    interface shows its "not signed in" page on that answer and on the 401.
- `GET /api/local` (this PC only) answers `{"open": false, "file": "<path of local-token.txt>"}`.
- `POST /api/local/rotate` (this PC only) makes a new token. Every browser and script signed in with the old one must
  sign in again, and tickets not used yet are void. The live connections of this PC's pages end within a few seconds. The browser that asked gets a session of the new token
  and its page a key of it (`{"ok": true, "file": "…", "key": "…"}`). The button for it is in Settings › Connections, "Programs on this PC".
- `--open-local-api` starts the service with the local API open, as it was before the token. It's meant for demo,
  development and test runs, and the service logs a warning at start. `GET /api/local` then says `"open": true`, tickets
  set no cookie, and `POST /api/local/rotate` answers 409. Nothing in the API can switch it.

## Network access

By default only this PC reaches the service. Other computers can reach it with `bind` set to an address open to them
(`0.0.0.0:7733`, a LAN address), or with `tailscale` on (below). They must pair first, and some routes stay with this
PC.

A request counts as coming from this PC in two cases:

- Its address is a loopback address: `127.0.0.1` or `::1`, also as `::ffff:127.0.0.1`.
- Its address is the one it reached the service on. If the service is bound to `192.168.1.20:7733`, the PC's own
  requests come from `192.168.1.20`, and only the PC itself can open such a connection.

A request whose address isn't known counts as another computer.

### Pairing

A request to `/api/` from another computer needs the pairing code that Settings shows on this PC. Without a valid one
the answer is 401, with `WWW-Authenticate: Bearer realm="Candela"`:

```json
{ "error": "pair this browser with Candela first: enter the pairing code shown in Settings on the PC it runs on",
  "pairing": true }
```

- A browser pairs once, with `POST /api/pair` and `{"code": "…"}`. The answer is 200 `{"ok": true}` and sets the cookie
  `candela_pairing_<port>` (`HttpOnly`, `SameSite=Strict`, for a year). With a wrong code it is 401
  `{"error": "that isn't the pairing code: copy it again from Settings on the PC Candela runs on"}`. The port is in the
  cookie's name because browsers keep cookies per host, not per port.
- There is also a link for pairing: `GET /pair?code=…` sets the same cookie and answers 303 to `/`, or 401.
- Tools send `Authorization: Bearer <code>` with every request.
- A code is 20 characters of Crockford's base 32 (100 random bits from the system), shown in groups of four. Case,
  spaces and dashes don't matter, and I, L and O read as 1, 1 and 0. Codes are compared in constant time.
- No code is needed for the web interface's files (everything outside `/api/`), so that a browser can show the pairing
  dialog. `POST /api/pair` itself needs none either, nor does `POST /api/adapters/{id}/push`, because adapters have
  their own token. The [request checks](#request-checks) come first, for every request.
- `GET /api/pairing` (this PC only) returns the code:
  `{"code": "ABCD-EFGH-JKMN-PQRS-TVWX", "reachable": true, "lan": false, "bind": "127.0.0.1:7733", "tailscale": {…}, "link": "/pair?code=ABCD-EFGH-JKMN-PQRS-TVWX"}`.
  The first such request makes the code, and until then no other computer can pair.
  - `reachable`: other devices reach the service now, either by `bind` or through Tailscale. `lan` is true when `bind`
    is an address beyond this PC. `tailscale` is described [below](#tailscale).
  - `link` goes after this PC's address as the other computer reaches it. The service doesn't know that address when it
    listens on `0.0.0.0`.
- `POST /api/pairing/rotate` (this PC only) makes a new code and answers the same way. Every browser and tool paired
  with the old code must pair again, and their live connections end within a few seconds.
- Other computers can hold 64 connections open between them, including those through Tailscale, and 16 from one address.
  One more is closed at once. A new connection of theirs whose first request's head isn't all there after 20 seconds is
  closed too, and so is one that is quiet both ways for 5 minutes after it, even while an answer waits for it to read. The live connection's heartbeat keeps it
  open. This PC's own connections are never counted.
- A wrong code is logged at most once a minute, with how many more came.
- The code is kept in the configuration file as `pairing_code`. `GET /api/settings` doesn't show it.

### Tailscale

With the setting `tailscale` on, the service also listens on this PC's own Tailscale addresses, whatever `bind` says. It
uses the port it really has. The setting is off by default and is changed with `PATCH /api/settings` (this PC only).

The service opens and closes there at once, without a restart. It follows Tailscale connecting, disconnecting or
changing its address within about 5 seconds. Closing ends the connections that came that way.

`tailscale` in `GET /api/pairing` says how it stands, looked up when asked:

```json
{ "installed": true, "on": true, "connected": true, "state": "listening",
  "address": "100.101.102.103", "bind": "100.101.102.103:7733", "error": null }
```

- `installed`: Tailscale is on this PC.
- `connected`: Tailscale has an address in its network now. Only an address on Tailscale's own adapter and in its range
  (100.64.0.0/10 or fd7a:115c:a1e0::/48) counts. On macOS this is always `false`.
- `state` is one of these:
  - `off`
  - `not_connected`: the setting is on, but there is no address.
  - `listening`
  - `covered`: `bind` already answers there, so there is no second listener.
  - `failed`: `error` says why, without the address. The service tries again every 5 seconds.
- `address`: where devices reach the service, IPv4 where there is one. `bind` is the same with the port, and `link` goes
  after it. Both are `null` in the states other than `listening` and `covered`.

Requests that come this way are another computer's in every respect. The same checks apply, they need the pairing code,
and this PC's routes answer 403. The local token never counts. This PC's own requests to its Tailscale address count as
this PC's, as above.

The `Host` check stays: the address works, a MagicDNS name is refused (403).

`tailscale serve` or another proxy on this PC isn't supported. It reaches the service from loopback, like a program on
this PC. The answer is 403 with a name as `Host`, else 401 without the local token. The pairing code doesn't count
there.

### This PC only

Paired computers can read everything, with the exceptions below, and control the lighting. That includes scenes, device
and group scenes, profiles (saving, activating, export, and import of their lighting), the device layout, highlights,
events, signals and thresholds, and the lights for coding agents.

Changing the system stays with this PC. The routes in this list answer 403
`{"error": "only possible from the PC Candela runs on"}` to other computers. A test
(`crates/candela-daemon/src/web/tests/security.rs`) walks every route that isn't a `GET` and fails when one is neither
on its list for this PC nor on the one for paired computers. Another walks every `GET` route, and each must be on its
list as this PC's, open to paired computers, or open without what stays on this PC. `scripts/check-docs.py` compares the list for this PC with
this one.

- **Devices:** `POST /api/devices/rescan`, `PATCH /api/devices/{id}`,
  `POST /api/devices/{id}/hand_back`, `PUT /api/devices/{id}/hand_to`,
  `POST /api/devices/{id}/reconnect`, `PUT /api/devices/{id}/screen`, `PUT /api/devices/{id}/sleep`,
  `POST /api/devices/{id}/take_back`, `POST /api/devices/{id}/usb-power-saving`,
  `POST /api/devices/{id}/usb-reset`, `POST /api/netlights`, `POST /api/netlights/pair`,
  `POST /api/netlights/search`, `DELETE /api/netlights/{id}`, `PUT /api/netlights/{id}/hue`,
  `POST /api/netlights/{id}/hue/choices`, `POST /api/netlights/{id}/read`,
  `PUT, DELETE /api/components/{id}`, `POST /api/import`, `DELETE /api/device-rules/{id}`,
  `POST /api/devices/{id}/page/press`, `POST /api/devices/{id}/page/areas/{area}`.
- **Manufacturers' packages:** `POST /api/makers`, `POST /api/makers/look`, `POST /api/makers/look_at_file`,
  `PUT, DELETE /api/makers/{id}`, `POST /api/makers/{id}/check`, `POST /api/makers/{id}/choice`,
  `POST /api/makers/{id}/install`, `GET /api/makers/{id}/versions`, `POST /api/firmware/choice`,
  `POST /api/firmware/install`, `POST /api/firmware/forget`.
- **LCD screens:** `PATCH /api/lcds/{id}`, `POST /api/lcds/{id}/flash/{slot}`,
  `POST /api/lcds/{id}/flash/{slot}/erase`, `POST /api/lcds/{id}/hand_back`,
  `POST /api/lcds/{id}/reconnect`, `POST /api/lcds/{id}/take_back`, `POST /api/lcd/firmware/check`,
  `POST /api/lcd/firmware/downloads`, `POST /api/lcd/firmware/downloads/open`,
  `POST /api/lcd/firmware/flash`, `PUT /api/lcd/layouts`, `POST /api/lcd/pictures`,
  `DELETE /api/lcd/pictures/{id}`, `PUT /api/lcd/themes`, `POST /api/lcd/windows`,
  `PATCH, DELETE /api/lcd/windows/{id}`.
- **Packs:** `POST /api/packs/export`, `GET /api/packs/common_names`, `POST /api/packs/read`, `POST /api/packs/add`.
- **Lighting, profiles:** `GET, POST /api/lighting/import`, `DELETE /api/profiles/{name}`,
  `POST /api/profiles/{name}/rename`, `PUT /api/profiles/{name}/settings`,
  `PUT /api/displays/brightness`, `GET /api/triggers`,
  `GET /api/processes`, `GET /api/programs`, `GET /api/programs/icons/steam/{app}`,
  `GET /api/programs/start-menu`.
- **Fans:** `DELETE /api/fans/{device}`, `POST /api/fans/curves`,
  `PUT, DELETE /api/fans/curves/{id}`,
  `GET, POST /api/fans/import`, `PUT /api/fans/safety`, `POST /api/fans/test`,
  `POST /api/fans/imported/keep`, `POST /api/fans/test/keep`, `POST /api/fans/test/stop`, `PUT /api/fans/{device}/{channel}`,
  `DELETE /api/fans/{device}/{channel}/measured`.
- **Graphics cards:** `PUT /api/gpu`, `GET, POST /api/gpu/import`, `POST /api/gpu/stock`,
  `PUT /api/gpu/{id}`, `POST /api/gpu/{id}/accept-driver`, `POST /api/gpu/{id}/keep`,
  `POST /api/gpu/{id}/keep-stock`, `POST /api/gpu/{id}/presets`,
  `PUT, DELETE /api/gpu/{id}/presets/{preset}`, `POST /api/gpu/{id}/presets/{preset}/apply`,
  `POST /api/gpu/{id}/reset`, `POST /api/gpu/{id}/revert`, `GET /api/gpu-bench`,
  `PUT, DELETE /api/gpu-bench/results/{id}`, `POST /api/gpu-bench/start`,
  `POST /api/gpu-bench/stop`, `GET /api/gpu-test`,
  `GET /api/gpu-test/crashes`, `DELETE /api/gpu-test/crashes/{id}`, `GET /api/gpu-test/live`,
  `GET /api/gpu-test/runs`, `GET, DELETE /api/gpu-test/runs/{id}`, `POST /api/gpu-test/start`,
  `POST /api/gpu-test/stop`, `GET /api/gpu-tune`, `DELETE /api/gpu-tune/failed/{card}`,
  `GET /api/gpu-tune/results`, `GET, DELETE /api/gpu-tune/results/{id}`,
  `POST /api/gpu-tune/results/{id}/dismiss`, `POST /api/gpu-tune/start`,
  `POST /api/gpu-tune/start-note/dismiss`, `POST /api/gpu-tune/stop`.
- **Sensors, alerts:** `POST /api/sensors/calculated`, `PUT, DELETE /api/sensors/calculated/{id}`,
  `PUT /api/sensors/cards`, `PUT /api/sensors/parts`, `POST /api/sensors/look-again`, `PUT /api/history/settings`,
  `POST /api/sessions/start`, `POST /api/sessions/stop`, `DELETE /api/sessions`,
  `DELETE /api/sessions/{id}`, `POST /api/alerts`, `PUT, DELETE /api/alerts/{id}`.
- **Sound:** `PATCH /api/audio`, `GET /api/media/art`, `GET /api/mixes/programs`, `GET /api/audio/apps`, `PATCH /api/audio/apps/{exe}`,
  `GET /api/audio/apps/{exe}/icon`, `GET, PATCH /api/audio/chatmix`,
  `GET, PATCH /api/audio/game-profiles`, `GET, POST /api/audio/import`, `POST /api/sounds`,
  `POST /api/sounds/play`, `POST /api/sounds/stop`, `DELETE /api/sounds/{id}`, `PATCH /api/micfx`,
  `GET /api/micfx/listeners`, `GET, POST, DELETE /api/micfx/measure`, `POST /api/micfx/plugin`,
  `DELETE /api/micfx/saved`, `GET, POST, DELETE /api/micfx/test-recording`,
  `POST /api/micfx/test-recording/play`, `GET /api/micfx/test-recording/{file}`, `PATCH /api/mixes`,
  `POST /api/mixes/channels`, `PATCH, DELETE /api/mixes/channels/{id}`, `PATCH /api/wavelink`,
  `PUT /api/wavelink/effect`, `POST /api/wavelink/rearm`.
- **Games:** `POST /api/adapters/reload`, `PUT, DELETE /api/adapters/{id}`,
  `POST /api/chroma/library`, `POST /api/chroma/test`, `GET /api/games/companions`.
- **Screen, tray, keys:** `PUT /api/osd`, `POST /api/osd/preview`, `PUT /api/tray`,
  `POST, PATCH /api/hotkeys`, `POST /api/hotkeys/check`, `POST /api/hotkeys/heard`,
  `POST /api/hotkeys/pause`, `POST /api/hotkeys/pressed`, `PATCH, DELETE /api/hotkeys/{id}`,
  `PATCH /api/keyboards/{id}/keys`, `POST /api/keyboards/{id}/keys/keep`,
  `POST /api/keyboards/{id}/keys/restore`, `GET /api/keyboard`, `POST /api/keyboard/layouts`,
  `PUT, DELETE /api/keyboard/layouts/{id}`, `POST /api/keyboard/preview`.
- **Modules, capture:** `PUT /api/modules/{id}`, `GET /api/capture/devices`,
  `POST /api/capture/hand_back`, `POST /api/capture/import`, `GET /api/capture/sessions`,
  `GET, DELETE /api/capture/sessions/{id}`, `GET /api/capture/sessions/{id}/export`,
  `POST /api/capture/start`, `GET /api/capture/status`, `POST /api/capture/step`,
  `POST /api/capture/stop`, `POST /api/capture/take_back`, `POST /api/capture/take_back_after`.
- **Settings, looks:** `PATCH /api/settings`, `GET, POST /api/setup/backups`,
  `GET, DELETE /api/setup/backups/{name}`, `GET /api/setup/backups/{name}/read`,
  `POST /api/setup/backups/{name}/restore`, `GET /api/setup/export`, `POST /api/setup/import`,
  `POST /api/setup/import/read`, `PUT /api/appearance`, `POST /api/appearance/reset`,
  `POST /api/themes/import`, `POST /api/themes/import/{token}`, `POST /api/themes/openvsx/install`,
  `GET /api/themes/openvsx/search`, `PUT, DELETE /api/themes/{id}`, `GET, PUT /api/mqtt`,
  `PATCH /api/idle`.
- **The service, the PC:** `GET /api/system`, `PUT /api/system/autostart`,
  `POST /api/system/install`, `GET /api/system/pawnio`, `GET, POST /api/conflicts/autostart`,
  `POST /api/conflicts/keep-stopped`, `POST /api/conflicts/stop`, `POST /api/update/check`,
  `POST /api/update/choice`, `POST /api/update/install`, `POST /api/update/install_admin`, `POST /api/admin`,
  `POST /api/shutdown`, `GET /api/log`, `POST /api/log/page-error`, `GET /api/report`, `GET /api/local`,
  `POST /api/local/rotate`, `POST /api/local/ticket`, `POST /api/local/key`, `GET /api/pairing`,
  `POST /api/pairing/rotate`.

Some of these have an exception, or a reason to know:

- `PATCH /api/devices/{id}` is refused only when it carries `options` or `enabled`. Driver options are the hardware's
  own settings, and a device switched off takes its fans and pump away from Candela.
- `POST /api/quick` does its profile actions for paired computers and nothing else. `GET /api/quick?sound=true` gives
  them `null` for the volume and the song (see [Quick control](quick-control.md)).
- `GET /api/displays/brightness` gives other computers what is known, without asking the monitors.
- `GET /api/audio/devices` answers other computers without apps, levels or measuring inputs.
- `GET /api/lcds` and a screen's preview leave out, for other computers, colours that come from lights copying the
  monitor (see [LCD screens](lcd-screens.md)).
- `GET /api/profiles`, the live status, the rules in `GET /api/settings`, `GET /api/history/events` and a profile's
  export don't tell other computers that a rule waits for the microphone, a full-screen game or a device (see
  [Profiles](profiles.md)).
- Deleting or renaming a profile takes its fan and GPU settings with it, and renaming changes the rules.
- Every `/api/setup/` route is on the list, as an export may hold secrets and a backup always does.
- `GET` and `PUT /api/mqtt` name the broker and its user.
- `POST /api/alerts/cancel` works from paired computers, so a countdown to a shutdown can be stopped from any of them.
- `POST /api/signals` from another computer can't set hardware readings, and while an alert may shut down or suspend
  the PC, nor what such an alert watches (see [Signals](signals.md)).
- `GET /api/system/appearance` (light or dark, and the accent colour) is open, so other screens can follow this PC's.

Other computers also see a little less in a few answers:

- `GET /api/adapters` gives them no push tokens, and `GET /api/adapters/{id}` shows them a `token` as `"(hidden)"`.
- `GET /api/settings` has no `games.companions` for them.
- No full path, as it holds the account's name: `config_path` in `GET /api/status` and `GET /api/settings` is `null`,
  `GET /api/adapters` has no `dir`, and adapters' files, War Thunder's limits file and their errors go by the file's name.
- Whether a program records the microphone, and how loud it is: `GET /api/mixes` says the stream mix is `added` while
  none does, without `ring` and `plugin_mix`; `GET /api/mixes/levels` is empty; `GET /api/micfx` leaves out the live
  parts of each microphone's `plugin` (`processing`, `streams`, `blocks`, `last_block_ms`, `input_peak_db`,
  `input_gain_db`, `clipping`, `noise_health`, `fallbacks`).
- The song or video playing: `media` in `GET /api/audio` is `null` and `texts` empty.
- Whether the PC is locked or its screen off: `session` and `dim` in `GET /api/idle` are `null`.
- A game known only by its program's name has no name in `GET /api/sessions` and isn't in `GET /api/history/events` for
  them. They don't get a session's `game` and `program` either.

The checks for this PC run inside the routes. A paired computer whose body doesn't parse therefore gets the 422 before
the 403, and nothing is done either way.

### 401 or 403

401 means that something is missing:

- With `"pairing": true` it means "pair first": another computer asked without a valid code.
- With `"local": true` it means "sign in first": a program on this PC asked without the local token.

403 means "not from there": a refused `Host` or `Origin` ([Request checks](#request-checks)), another computer on one of
the routes above, or an adapter push without its token.

### Security headers

Every answer carries `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and this
`Content-Security-Policy`:

```text
default-src 'self'; script-src 'self' 'sha256-…'; style-src 'self'; img-src 'self' data: blob:;
connect-src 'self' ws://<host>; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'
```

- `script-src` lists the SHA-256 of each inline script of the page actually served (built in, or from `--web-dir`), so
  no `'unsafe-inline'` is needed. To hash them, the service reads the page (up to 4 MB).
- `ws://<host>` names the live WebSocket for IPv4 and `localhost` hosts. An IPv6 address can't be written in a policy,
  so `'self'` covers it there.
- `style-src 'self'` blocks `style="…"` attributes and `setAttribute('style', …)`. Setting styles through the DOM
  (`el.style.color`, `cssText`) works. Inline event handlers are blocked too.
- A `304 Not Modified` and the answer to `HEAD` carry no policy, so the one the browser keeps with a cached page stays
  as it is.

Text longer than about a packet goes packed (`Content-Encoding: gzip`) to other computers whose request takes gzip,
never to this PC's own programs. The `ETag` is a weak one then (`W/"…"`).

## Live updates

`GET /api/live` upgrades to a WebSocket. The service sends updates only while at least one client is connected. A
message from the client may be 4096 bytes at most, and a larger one closes the socket. A client that doesn't take a
message within 10 seconds is dropped. The web interface connects again by itself.

The first two kinds of message are binary, the others are text:

- **Binary preview frames** carry the colours of the LEDs. Byte 0 is `0x01`, bytes 1–4 are the layout generation (u32,
  little-endian), then come `r, g, b` for each LED in layout order. If the generation differs from the last
  `/api/layout`, fetch the layout again.

  About 30 frames per second come while something moves, and about one a second while nothing does (`idle`). One more
  comes at once after any change or when a client connects. A client that shows no LEDs says so with the text message
  `{"type": "leds", "on": false}` and gets none. `"on": true` brings them back, with one frame at once. While no client
  takes them, none are made. Other computers get the LEDs that a Screen ambience layer lights as black, so this PC's
  screen doesn't leave it. The devices themselves and this PC's pages show them as they are.
- **Binary canvas pictures** go only to a client that asked for them. Such a picture is the linked lighting drawn over a
  grid of points, as LEDs at those places would show it. The grid covers the part of the canvas the client shows. The
  Lighting page uses it for its "Effect" background behind the devices.
  - Asking: send the text message `{"type": "canvas", "on": true, "view": [left, top, right, bottom]}`. `view` is the
    part shown, 0–1 of the canvas and kept inside it. Without `view` it's the whole canvas. Send the message again when
    the view changes. `{"type": "canvas", "on": false}` stops the pictures, and so does closing the socket. Nothing is
    drawn while no client asks.
  - The message: byte 0 is `0x02`, bytes 1–2 are the columns and 3–4 the rows (u16, little-endian). Bytes 5–20 are the
    part covered (left, top, right, bottom, f32 little-endian). Then come `r, g, b` for every cell, row by row from the
    top left. Each cell is the colour at its centre.
  - Size: the longer side has 96 cells at first, and the other is in proportion. After that it has between 64 and 256,
    following what the lighting costs to draw: finer while the pictures take under 1.25 ms, coarser past 2.5 ms. The
    size can therefore change between messages.
  - Rate: at most 15 a second while the lighting moves. A still picture is sent once after each request, then only when
    it changes and with the one-a-second keep-alive.
  - Content: every linked layer (with its blending and the parameters bound to signals, at the moment the LEDs show) and
    the reactions for every device. Left out are device and group effects, Razer Chroma lighting, highlights, a profile
    switch's fade, and layers and reactions limited to some devices. Each grid row counts as one zone, so effects that
    run "along each zone" run along the rows.
  - Several clients: each gets the picture of its own view, and clients that show the same part share one. With more
    than three different views, the third picture covers the rest together (the box around them), so a client may get
    more than it shows. Each message says what it covers. Draw it at that place.
  - Other computers get pictures of their own, in which Screen ambience layers are drawn black. They cost nothing
    while no other computer watches.
- **Status** (text, every second):
  `{"type": "status", "fps": 59.9, "fps_limit": 60, "render_ms": 0.09, "idle": false, "layout_gen": 3, "scene_gen": 5, "album": ["#ff5a00", "#2b5cff"], "devices": [{"id": "...", "status": {...}, "held": false, "handed_back": false, "plays": null}], "screens_handed_back": ["virtual_lcd:aio"], "profile": {"active": "Default", "selected": "Default", "auto": null, "paused": []}, "fans": [{"device": "...", "channel": "port1", "rpm": 1180, "duty": 46.0, "state": "ok"}]}`.
  - `layout_gen` is the layout generation, as in the preview frames, for a client that takes none.
  - `scene_gen` goes up whenever a scene is set (see [Scene](scene.md)).
  - `album` has the colours of the cover of the song playing, or `[]` while no lighting or screen needs the song.
  - `profile` has the same meaning as in `GET /api/profiles`, so pages can follow automatic switches.
  - `devices`: a device's `status` is as in `GET /api/devices` (with `health`), so reconnects show live. A paused
    device's `status.state` is `paused`. `held` is as in `GET /api/devices`, and `plays` is `still.plays` there.
    `handed_back` says that the device is handed back. Since when and with what are in `GET /api/devices`, which a page
    fetches again when this changes.
  - `screens_handed_back` has the ids of the screens handed back. A page fetches `GET /api/lcds` again when they change.
  - `fans` has every fan channel's latest speed, duty and state, as in `GET /api/fans`, sorted by device and channel id.
  - `alerts` (the alerts on now and the countdown, if one runs) is as in `GET /api/status`.
- **Event** (text, for each event): `{"type": "event", "entry": {"at_s": 12.5, "event": {...}, "reactions": 1}}`.
- **Configuration** (text): `{"type": "config", "save_error": "…"}` when saving the configuration file fails, and
  `{"type": "config", "save_error": null}` when saving works again.
- **Themes** (text): `{"type": "themes", "gen": 5}` when a theme is saved, imported or deleted. Fetch `GET /api/themes`
  again then. When the appearance settings change, `{"type": "appearance", "appearance": {...}}` comes, as
  `GET /api/appearance` has it.
- **Monitors** (text): `{"type": "monitors", "monitors": [...]}`, as in `GET /api/displays/brightness`, when a slider,
  an action or a profile changed their brightness.
- **Dashboards** (text): `{"type": "dashboards"}` when Home's dashboards were saved. Fetch `GET /api/dashboards` again
  then.
- **Heartbeat** (text): `{"type": "heartbeat"}` when nothing else went out to that client for 2 s. The status comes
  every second while the render loop runs, but that loop can pause while the connection is fine. With the heartbeat a
  client hears something at least every 2 s. The web interface takes a socket that stays quiet for 5 s as stalled (the
  service stopped, or the connection died without closing) and connects again. Other clients can ignore the heartbeat.

### Resting

While nothing on the LEDs moves (a single colour, say) and no fade, reaction or highlight runs, the render loop rests
instead of drawing the same frame 60 times a second. `idle` is `true` then and `fps` is about 1.

The loop wakes at once when anything changes: the scene, devices, brightness, highlights, output curves, an event. While
resting it looks every 100 ms for a new live-preview client and for Razer Chroma lighting, and every 33 ms at the
signals the scene's parameters are bound to. It still sends one frame a second.

The loop also rests while the lights are off and no preview is open. The lights are off when the brightness is 0, or
when the lighting is dimmed to 0 because the screen is off or the PC is locked (see [Idle lighting, sleep and signing
out](system.md#idle-lighting-sleep-and-signing-out)). Dimmed to 0, it rests with a preview open too, since nobody looks
at it then. A device that dithers (see [Output curve](devices.md#output-curve)) keeps the loop awake.

With the lights off, screen capture and the sound analysis for the lighting stop. LCD screens that show sound values
keep theirs. An open preview is then drawn only at its own rate, about 30 a second.

## Website files

The web interface is plain ES modules without a build step. Its files are compiled into the program, and each is listed
in `crates/candela-daemon/src/web/assets.rs`:

- `GET /` (`index.html`)
- `/app.css`, which imports the other sheets, such as `/style.css` and `/kit.css`, into their cascade layers
- `/icon.svg`, and `/manifest.webmanifest` with the icons of a phone's home screen under `/icons/`
- every module under `/js/` (the entry is `/js/main.js`)
- the two libraries under `/vendor/` (Lit and Preact Signals, as their projects publish them)

Answers carry their type and a strong `ETag`. A request whose `If-None-Match` names it gets `304 Not Modified`.

Every file but `index.html`, the manifest and its icons is served at two addresses:

- At its path, such as `/js/main.js`, with `Cache-Control: no-cache`: the browser asks again every time.
- At the address of the build, `/v/<build>/<path>`, with `Cache-Control: public, max-age=31536000, immutable`: the
  browser keeps the file and doesn't ask again. `<build>` is 16 hex digits, a hash of every file, so a new version has
  another. `app.css` there has the sheets it imports joined into it, each in its cascade layer. That makes one file
  instead of one per sheet.

`/` is asked again every time (`no-cache`) and names the build's address for the files it loads, such as
`<script type="module" src="/v/<build>/js/main.js">`. The modules and sheets load each other by relative addresses, so
the files of a page all come from one build:

- A new version's page loads only its own files.
- A page of the old version that is still open after an update loads what the browser kept of its build and gets a 404
  for the rest, never a file of the new version. A page that can't load then offers to load the web interface again.
- Another build's address, or `/v/` without one, is a 404.

With `--web-dir web` the listed files are read from that folder on every request, so edits show on reload. A missing one
falls back to the built-in copy. `/` then names no build, so every file is asked for again each time. A new file must be
added to the table in `assets.rs` (a test fails until it is). `/app.js` no longer exists.
