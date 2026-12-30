# Games that light the devices (Razer Chroma, Logitech, LightFX, Corsair)

Some games light devices themselves through a maker's SDK. Candela stands in for those SDKs (see
`candela_games::chroma`). Each one is a source with an id and its own switch in the settings, all off at first:

| Source | Settings | How its games reach Candela |
|---|---|---|
| `razer` | `games.chroma`: `{"enabled": false, "blocked": []}` | Razer's Chroma SDK: Candela's library, and the REST API |
| `corsair` | `games.corsair`: `{"enabled": false}` | Corsair's SDK: the service answers in iCUE's place (Windows, experimental) |
| `logitech` | `games.logitech`: `{"enabled": false}` | Logitech's LED SDK: Candela's library (experimental) |
| `lightfx` | `games.lightfx`: `{"enabled": false}` | Alienware's LightFX: Candela's library (experimental) |

`games.lighting`: `{"order": ["razer", "corsair", "logitech", "lightfx"]}` decides when one game uses several of them:
the first wins. Unknown ids are dropped and missing ones added at the end. `games.chroma.blocked` applies to every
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

## Which game is in charge

The game in charge is the one whose window is in front (by process), else the one that showed something last. Games in
`blocked` never are. They go by the name `GET /api/chroma` lists, in any case. If the game uses several sources, the
first of the order shows. A source that has shown nothing but black for a few seconds gives way to the next one that
shows a colour.

Senders name themselves (title, program, process id). Blocking therefore filters well-behaved apps and is no security
control: any program on this PC could claim another's name, just as it can change the lighting through this API.

The game's lighting replaces the scene on every device with `reactions` on, mapped by where the device's keys and zones
are (see [Lighting that comes from games](../games/lighting-from-games.md)). Game reactions and highlights still draw
over it.

## Asking and testing

`GET /api/chroma`

```js
{
  "enabled": true, "blocked": [], "order": ["razer", "corsair", "logitech", "lightfx"], "active": "Some Game",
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
    "corsair": { "enabled": false, "listening": false, "error": null, "reason": null, "clients": 0 }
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
- `apps[].kind`: `library`, `rest` or `test`. `apps[].source`: a source's id, `null` for the test pattern.
- `apps[].last_event`: the last name a game gave to what happens in it, with Corsair's game state SDK or Razer's library.

`POST /api/chroma/library` with `{"action": "install"}` or `{"action": "remove"}` copies Candela's library into Windows'
system folders (`System32` for 64-bit, `SysWOW64` for 32-bit games) or removes Candela's copies. A copy that a running
game holds is removed at the next Windows start. The request needs administrator rights and only works from this PC.
Files that aren't Candela's are left alone.

An optional `"source"` says which library: `razer` (the default), `logitech` or `lightfx`. Logitech's is also put into
the registry, where games look for it. Candela remembers what was there, and removing the library puts it back exactly,
unless another program has changed it since.

The answer is `{"ok": true, "notes": [...], "status": {…}}` with the status above.

`POST /api/chroma/test` shows a test pattern for 8 seconds, as if an app did, even when `enabled` is off. It answers
`{"ok": true, "seconds": 8}`.
