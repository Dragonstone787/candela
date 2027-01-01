# Games that light the devices (Razer, Corsair, Logitech, SteelSeries, ASUS, LightFX)

Some games light devices themselves through a maker's SDK. Candela stands in for those SDKs (see
`candela_games::chroma`). Each one is a source with an id and its own switch in the settings, all off at first:

| Source | Settings | How its games reach Candela |
|---|---|---|
| `razer` | `games.chroma`: `{"enabled": false, "blocked": []}` | Razer's Chroma SDK: Candela's library, and the REST API |
| `corsair` | `games.corsair`: `{"enabled": false}` | Corsair's SDK: the service answers in iCUE's place (Windows, experimental) |
| `logitech` | `games.logitech`: `{"enabled": false}` | Logitech's LED SDK: Candela's library (experimental) |
| `steelseries` | `games.steelseries`: `{"enabled": false}` | SteelSeries GameSense: a web server in SteelSeries GG's place (Windows, experimental) |
| `asus` | `games.asus`: `{"enabled": false}` | ASUS' Aura Ready Game SDK: a web server in the place of ASUS' GameSDK service (experimental) |
| `lightfx` | `games.lightfx`: `{"enabled": false}` | Alienware's LightFX: Candela's library (experimental) |

`games.lighting`: `{"order": ["razer", "corsair", "logitech", "steelseries", "asus", "lightfx"]}` decides when one game
uses several of them: the first wins. Unknown ids are dropped and missing ones added at the end. `games.chroma.blocked` applies to every
source. Turning a source off forgets its games and leaves the others alone.

## The Razer Chroma endpoints

- The REST API is on `localhost:54235` (IPv4, and IPv6 where available), as Razer Synapse serves it. It runs while
  `games.chroma.enabled` is on. When another program already serves the port (Razer Synapse), Candela doesn't take it.
  - `GET /razer/chromasdk` returns the version.
  - `POST /razer/chromasdk` with the app's info (`title`, ...) opens a session and returns
    `{"sessionid": 1, "uri": "http://localhost:<port>/chromasdk"}`. That address is a listener of its own, for the
    requests below.
  - `PUT /chromasdk/<device>` shows an effect. The device is `keyboard`, `mouse`, `headset`, `mousepad`, `keypad` or
    `chromalink`. The effect is `{"effect": "CHROMA_STATIC", "param": {"color": 255}}`, `CHROMA_CUSTOM`,
    `CHROMA_CUSTOM_KEY`, `CHROMA_CUSTOM2` or `CHROMA_NONE`, with colours as `0x00BBGGRR`.
  - `POST` with the same path and body stores the effect and returns `{"id": "…", "result": 0}`.
  - `PUT /chromasdk/effect` with `{"id"}` or `{"ids": [...]}` shows stored effects, and `DELETE /chromasdk/effect`
    forgets them.
  - `PUT /chromasdk/heartbeat` returns `{"tick": n}`, and `DELETE /chromasdk` ends the session. A session without a
    request for 15 seconds ends too.
  - Results are Razer's codes: `0` success, `87` invalid parameter, `1168` not found, `5023` no such session, `50` not
    supported.
  - Requests with an `Origin` header (web pages) get 403, and so do those with a `Host` that isn't `localhost`,
    `127.0.0.1` or `[::1]`.
- Candela's game libraries send what games show as UDP datagrams to `127.0.0.1:47235`. The format is described in
  `crates/candela-games/src/chroma/wire.rs`; its first bytes name the library. The receiver runs while `razer`,
  `logitech` or `lightfx` is on. Flashes, pulses and fades reach the service as one message each, and the service plays
  them. Next to `candela.exe` are a 64-bit and a 32-bit file to stand in for each maker's library:
  - `candela-chroma64.dll` and `candela-chroma32.dll` for `RzChromaSDK64.dll` and `RzChromaSDK.dll`
  - `candela-logiled64.dll` and `candela-logiled32.dll` for the library behind Logitech's LED SDK
  - `candela-lightfx64.dll` and `candela-lightfx32.dll` for `LightFX.dll`
- iCUE's named pipes are `\\.\pipe\CorsairUtilityEngine\{4A48E328-2134-4D19-B31F-764ADEFB844C}` with `_in`, `_out` and
  `_callback`. Candela serves them while `games.corsair.enabled` is on (Windows only). Games with Corsair's lighting SDK
  bring Corsair's own library, which looks for iCUE there, so nothing is installed and nothing of Candela's runs in the
  game.
  - Each game then gets three pipes of its own, and at most 16 games are served at once. Only programs of this Windows
    account on this PC can open the pipes.
  - Games are told of a keyboard, a mouse with 4 zones and a mouse mat with 15. The mat also gives the colour of fans,
    RAM and strips. LEDs those don't have are ignored.
  - Versions 1 to 3 of the SDK are covered, but nobody has tried it with a game yet.
  - Games with Corsair's game state SDK (`CgSDK`) name what happens and leave the colours to iCUE. Candela draws [looks
    of its own](../games/lighting-from-games.md#games-that-only-say-what-happens) for the names.
  - Version 4 of the SDK (`iCUESDK.x64_2019.dll`) isn't covered.

- SteelSeries' web server has a free port on `127.0.0.1`. The file
  `%PROGRAMDATA%\SteelSeries\SteelSeries Engine 3\coreProps.json` says which, as `{"address": "127.0.0.1:51777"}`. Candela
  writes it while `games.steelseries.enabled` is on (Windows only) and removes it afterwards.
  - Requests are SteelSeries' own, for example `POST /game_event` with
    `{"game": "MY_GAME", "event": "HEALTH", "data": {"value": 42}}`. The answer is 200 with `{}`, or 400 with
    `{"error": "…"}`.
  - `/game_metadata`, `/register_game_event`, `/bind_game_event`, `/remove_game_event`, `/remove_game`, `/stop_game`,
    `/game_heartbeat` and `/multiple_game_events` work too. What is for screens, vibration, clips or SteelSeries' Lisp is
    accepted and not used.
  - A game that is silent for 15 seconds, or for the time it asked for (1 to 60 seconds), gives the devices back.
  - Lights flash at most three times a second, also when a game asks for more.
- ASUS' web server is `http://127.0.0.1:27339/AuraSDK`, while `games.asus.enabled` is on.
  - `PUT /AuraSDK/AuraDevice` sets colours, `POST /AuraSDK/Event` says what happens, `POST /AuraSDK/bind_event` and
    `/AuraSDK/register_event` prepare events, and `DELETE /AuraSDK` ends it all. Answers are `{"result": "0"}` with ASUS'
    codes.
  - A game stays until it says so or its process ends. Off Windows, where Candela doesn't know the process, it stays until
    it has been silent for 10 minutes.
- Both refuse web pages and other host names, as Razer's does.

## Which game is in charge

The game in charge is the one whose window is in front (by process), else the one that showed something last. Games in
`blocked` never are. They go by the name `GET /api/chroma` lists, in any case. If the game uses several sources, the
first of the order shows. A source that has shown nothing but black for a few seconds gives way to the next one that
shows a colour.

Senders name themselves (title, program, process id). Blocking therefore filters well-behaved apps and is no security
control: any program on this PC could claim another's name, just as it can change the lighting through this API.

The game's lighting replaces the scene on every device with `reactions` on, mapped by where the device's keys and zones
are (see [Lighting that comes from games](../games/lighting-from-games.md)). Game reactions and highlights still draw
over it, and reactions and game effects with `under` beneath it, where it leaves the lights dark.

## Games of their own

What a game says through Corsair's, SteelSeries' or ASUS' SDK also makes it a game of its own, as the integrations
are: `GET /api/games` lists it with `source: "maker"`, and its names are events and signals such as
`icue_farcry6.fc6_spotted` (see [Games that light through a maker's program](games.md#games-that-light-through-a-makers-program)).
A blocked game and the games of a source that is switched off send nothing onto the bus.

The running profile can change how a name looks. A reaction or game effect on exactly that name takes the place of
Candela's look for it: the game's stage leaves the name out, and so do SteelSeries' bars and ASUS' health bar and presets. The game then counts as showing light only for what is left. The service looks at the profile's rules again
whenever its scene changes.

## Asking and testing

`GET /api/chroma`

```js
{
  "enabled": true, "blocked": [], "order": ["razer", "corsair", "logitech", "steelseries", "asus", "lightfx"], "active": "Some Game",
  "rest": { "port": 54235, "listening": true, "error": null, "sessions": 0, "session_ports": [] },
  "library": { "port": 47235, "listening": true, "error": null, "datagrams": 120, "invalid": 0, "last_error": null },
  "files": [ { "name": "RzChromaSDK64.dll", "bits": "x64", "path": "C:\\Windows\\system32\\RzChromaSDK64.dll",
               "state": "installed", "shipped": true },
             { "name": "RzChromaSDK.dll", "bits": "x86", "path": "C:\\Windows\\SysWOW64\\RzChromaSDK.dll",
               "state": "missing", "shipped": true } ],
  "sources": {
    "razer": { "enabled": true },
    "logitech": { "enabled": true,
                  "files": [ { "name": "CandelaLogitechLed.dll", "bits": "x64", "state": "installed", … }, … ],
                  "registry": [ { "bits": "x64", "state": "ours", "path": "C:\\Windows\\system32\\CandelaLogitechLed.dll",
                                  "before": "C:\\Program Files\\LGHUB\\sdks\\sdk_legacy_led_x64.dll" },
                                { "bits": "x86", "state": "missing", "path": null, "before": null } ] },
    "lightfx": { "enabled": false, "files": [ { "name": "LightFX.dll", "bits": "x64", "state": "foreign", … }, … ] },
    "corsair": { "enabled": false, "listening": false, "error": null, "reason": null, "clients": 0 },
    "steelseries": { "enabled": true, "listening": true, "error": null, "reason": null, "clients": 1 },
    "asus": { "enabled": false, "listening": false, "error": null, "reason": null, "clients": 0 }
  },
  "apps": [ { "id": 3, "name": "Some Game", "exe": "game.exe", "kind": "library", "source": "razer", "pid": 4242,
              "devices": ["keyboard", "chroma_link"], "active": true, "blocked": false, "frames": 1830,
              "last_frame_s": 0.02, "last_event": null } ]
}
```

- `enabled`, `blocked`, `rest` and `files` at the top belong to Razer Chroma. `library` is the receiver of all the
  libraries, and `sources` has what belongs to each source.
- `files[].state`: `missing`, `installed` (Candela's, from this version), `outdated` (Candela's, from another version,
  and replaced when Candela starts with administrator rights), `foreign` (another program's, never touched) or
  `unreadable`. `path` is `null` off Windows.
- `files[].source`: the state of the library file next to `candela.exe`. Every program of the user can write to
  Candela's folder, so the service only copies a file whose SHA-256 is the one recorded in `candela.exe` when it was
  built. The state is `ok`, `changed` (another file, refused), `missing`, or `not_built` (a build without the library).
  `shipped` is `source == "ok"`.
- `sources.logitech.registry`: the library that 64-bit and 32-bit games find as Logitech's, a value in Windows'
  registry.
  - `state` is `missing` (none), `ours` (Candela's), `foreign` (another program's, Logitech G HUB's for example) or
    `unreadable`. `path` is the library's path.
  - While the library is Candela's, `before` is the path from before, if there was one. Logitech's own software is then
    installed, and gets no lighting from games until Candela's library is removed.
- `sources.corsair`: `listening` is on while games can connect, and `clients` is the number of games connected now.
  - `error` says why games can't connect: Corsair iCUE is running, another program has its pipes, or this isn't Windows.
    `reason` is the kind of error, for programs that show it in their own words: `icue`, `windows` or `other`.
  - While iCUE runs, games talk to it and Candela keeps out. Candela looks again every 10 seconds, and lets its games go
    when iCUE starts.
- `sources.steelseries` and `sources.asus` say the same, with other kinds of errors in `reason`: `maker` (the maker's
  software is running), `taken` (another program answers in its place), `windows` or `other`.
- `apps[].kind`: `library`, `rest` (Razer's REST API and the web servers of SteelSeries and ASUS) or `test`. `apps[].source`: a source's id, `null` for the test pattern.
- `apps[].last_event`: the last name a game gave to what happens in it, with Corsair's game state SDK,
  Razer's library, GameSense or ASUS' SDK.

`POST /api/chroma/library` with `{"action": "install"}` or `{"action": "remove"}` copies Candela's library into Windows'
system folders (`System32` for 64-bit, `SysWOW64` for 32-bit games) or removes Candela's copies. A copy that a running
game holds is renamed to `<name>.candela-old`, so its name is free at once (for games that start, and for a new
install or update), and the renamed file is deleted at the next Windows start. The request needs administrator rights
and only works from this PC.
Files that aren't Candela's are left alone.

An optional `"source"` says which library: `razer` (the default), `logitech` or `lightfx`. Logitech's is also put into
the registry, where games look for it. Candela remembers what was there, and removing the library puts it back exactly,
unless another program has changed it since.

The answer is `{"ok": true, "notes": [...], "status": {…}}` with the status above.

`POST /api/chroma/test` shows a test pattern for 8 seconds, as if an app did, even when `enabled` is off. It answers
`{"ok": true, "seconds": 8}`.
