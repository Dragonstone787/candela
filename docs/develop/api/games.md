# Games and events

`GET /api/games` lists every running integration, both the built-in ones and user adapters (see [Adapters](adapters.md)
for files, diagnostics and editing):

```json
{
  "games": [ { "id": "wt", "name": "War Thunder", "kind": "builtin",
               "status": { "game": "wt", "running": true, "in_match": true, "detail": "MiG-21bis",
                           "info": { "aircraft": { "type": "mig-21_bis", "name": "MiG-21bis",
                                                   "ias_limit": 1360, "mach_limit": 2.2,
                                                   "ias": 1310, "mach": 1.15, "margin": 0.96,
                                                   "g": 4.2, "g_limit": [-7.4, 13.1], "g_margin": 0.32 },
                                     "overspeed": { "warning": 0.95, "release": 0.92, "on": true },
                                     "overg": { "warning": 0.9, "release": 0.87, "on": false },
                                     "limits": { "aircraft": 1200, "with_load": 1180, "game_version": "2.63.0.17",
                                                 "date": "2026-12-17",
                                                 "file": "C:\\Users\\…\\AppData\\Roaming\\candela\\war-thunder-limits.json" } } },
               "signals": [ { "name": "wt.throttle", "description": "...", "unit": "%", "range": [0, 1] } ],
               "events": [ { "name": "wt.kill", "description": "You destroyed an enemy" },
                           { "name": "wt.overg", "description": "...", "state": "wt.overg" } ],
               "values": { "wt.throttle": 0.8 },
               "diagnostics": { "last_error": null, "log": [], "restarts": 0, "last_data_age_s": 0.1 } } ],
  "recent_events": [ { "at_s": 12.5, "event": { "name": "wt.kill", "text": "..." }, "reactions": 1,
                       "effects": ["ripple #ffbe00, 0.9 s on all devices"] } ]
}
```

`kind` and `diagnostics` mean the same as in `GET /api/adapters`. The diagnostics are refreshed after every poll.
`status.info` is what the game's page shows besides the values, and integrations without one leave it out. War Thunder's
is described [below](#the-table-of-aircraft-limits).

An event with `state` starts a state that lasts. The signal it names is on (above 0.5) for as long as the state does,
and a reaction can last that long too (`hold`, see [Scene](scene.md)). These events have one, and events without `state`
are moments:

- War Thunder's `wt.overspeed` and `wt.overg`
- War Thunder's events from a level (`wt.low_fuel`, the mission's and the match's)
- those of an adapter's `above`, `below` and `match` rules (see [Adapters](adapters.md))

`recent_events` are the last 200 events, each with how many reactions it started and what they were (`effects`, left out
when none).

An integration that fails inside Candela counts as not running at once. That would be a bug, such as data its parser
didn't expect. `running` turns false, the integration's values leave the signals, and nothing waits on it (automatic
updates hold back while a game runs). It is polled again after a pause of 1 s, which doubles up to 30 s while it keeps
failing. With its next good answer it shows as running again. The game log and the service log say what happened.

## Game log

The service also writes a plain text log, `game-events.log`, next to its own log (`%LOCALAPPDATA%\candela\` on Windows,
`~/.local/share/candela/` on Linux). It has:

- each integration's diagnostics lines
- War Thunder's battles
- every kill-feed line with what became of it (`→ wt.kill`, `→ not about you`, `→ about you, but not recognised`,
  `→ not read: your player name is not known yet`)
- for every event, the reactions it started (`effects  wt.kill → ripple #ffbe00, 0.9 s on all devices`, or
  `→ no effect: none is set up for this event`)

The log starts over beyond 2 MB and keeps one older copy as `game-events.old.log`. `candela events` prints its last 40
lines, or with `--all` the whole file, and then follows it.

### Events of your own

`POST /api/events` with `{"name": "my.event", "value": 0.5, "text": "optional"}` queues an event, so any script or tool
can trigger reactions. It returns `{"queued": true}`.

- `name` must be 1 to 128 characters and not blank (400 `event name must be 1 to 128 characters`).
- `value` must be a finite number (400 `an event's value must be a finite number`).
- `text` over 256 characters is cut to 256, ending in `…`.

The same limits apply to events from every source, game adapters included. At most 1024 events wait for the render loop.
Beyond that, new ones are dropped.

## Games that light through a maker's program

Some games light the devices through iCUE, SteelSeries GG or ASUS' service, and some of them only say what happens:
names such as `FC6_Spotted`, for which the maker's program has the colours. While Candela stands in for that program
(see [Games that light the devices](game-lighting.md)), each of these games is a game of its own in the list, with
`source: "maker"`:

```json
{ "id": "icue_farcry6", "name": "Far Cry 6", "kind": "maker", "source": "maker", "maker": "corsair",
  "calls_itself": "FarCry6", "steam_app": 2369390, "program": null, "seen": "2026-12-30T21:10:00Z", "sends": "names",
  "status": { "game": "icue_farcry6", "running": true, "in_match": false, "detail": null },
  "signals": [ { "name": "icue_farcry6.fc_day", "description": "Day", "unit": "", "range": [0, 1] } ],
  "events": [ { "name": "icue_farcry6.fc_day", "description": "Day", "state": "icue_farcry6.fc_day" },
              { "name": "icue_farcry6.fc6_spotted", "description": "Spotted" } ],
  "values": { "icue_farcry6.fc_day": 1 } }
```

- `id`: `icue_`, `steelseries_` or `aura_`, then the name the game gives itself in small letters and digits only.
  ASUS' games give none, so theirs is the name of their program without `.exe`.
- `maker`: `corsair`, `steelseries` or `asus`. `calls_itself`: that name as the game spells it.
- `seen`: when the game last said something (UTC), `null` for a game Candela knows of but hasn't heard on this PC.
- `sends`: `names` (it only names what happens), `values` (it also sends numbers, such as health) or `colours` (it
  lights the devices itself, so Candela has no looks to show for it).
- `steam_app` and `program`: how Candela recognises the game on this PC, `null` when it doesn't know.
- `running`: the game is saying something now, its source is on and the settings don't block it (`games.chroma.blocked`,
  by the name `GET /api/chroma` lists for it).

Each name the game says becomes `<id>.<name>`, in small letters, digits and `_`, so `FC6_Spotted` is
`icue_farcry6.fc6_spotted`. The kinds are:

- An event is a moment, and goes onto the bus as an event (with the value the game gave, if any).
- A state holds until the game ends it. Its signal is 1 while it lasts, 0 once it's over, and an event of the same name
  marks its start, so a reaction can `hold` on it.
- A value is a signal with the number the game sent (SteelSeries' events with a range of more than 0 to 1, and ASUS'
  health, which is 100, 58 or 25 for high, medium and low).

The values stay on the bus for 3 seconds and are set again every second while the game runs. They go at once when the
game ends or says it gives the lighting back, when its source is switched off, and when the settings block it. An event
of one name goes onto the bus at most every 334 ms, and a game's events at most 20 times a second, so a game that names
every bullet doesn't flood the event list.

The list also has games Candela knows of before they ever ran: about 40 games with Corsair's game state SDK, found on
this PC by their Steam app, their program or their title. Another computer on the network only sees the games heard on
this one.

Candela keeps the games it heard in `maker-games.json` next to the game log, at most 128 games with 512 names each. It
writes the file at most every 30 seconds when a game, a name or a range is new, every 10 minutes when names were only
heard again, and when the service stops, never from the render loop or while answering a request. The file takes up to
4 MB: beyond that it leaves out the games heard longest ago. A game that sends more names makes room by dropping the one it said longest ago, leaving out names that are on
now or that the running profile reacts to. A full list drops the game heard longest ago, and the known games last.
Names are cut to 64 bytes and the names games give themselves to 48, control characters taken out, before they are kept
or written to a log. A name without a letter or a digit is left out.

### The names of one game

`GET /api/games/{id}/names` lists what one of these games says, heard or known (404 for other ids):

```js
{ "maker": "corsair", "calls_itself": "FarCry6", "seen": "2026-12-30T21:10:00Z", "sends": "names",
  "names": [ { "name": "FC6_Spotted", "event": "icue_farcry6.fc6_spotted", "label": "Spotted", "kind": "event",
               "heard": 3, "on": false, "under": false, "animation": { "duration_ms": 1200, "tracks": [ … ] } },
             { "name": "FC_Day", "event": "icue_farcry6.fc_day", "label": "Day", "kind": "state",
               "heard": 1, "on": true, "under": true, "animation": { … } } ] }
```

A SteelSeries game's value looks like this: `{"name": "HEALTH", "event": "steelseries_demoracer.health", "label":
"Health", "kind": "value", "range": [0, 100], "heard": 4, "on": false, "under": false, "value": 75, "animation": {…}}`.

- `name`: as the game sends it. `event`: the name on the bus. `label`: its words, without the game's mark in front
  (`FC6_MenuMain` is `Menu main`).
- `kind`: `event`, `state` or `value`. A value has its `range` (0 to 100 when the game gave none) and, while the game
  runs, its `value`.
- `heard`: how often it was said on this PC, counting a value once per change. Names Candela only knows of have 0.
- `on`: a state that holds now. `under`: the name is a surrounding (time of day, place, weather), which Candela draws
  beneath the rest.
- `animation`: how Candela shows the name unless the profile does (see [Scene](scene.md) for the format). It's left
  out when Candela shows nothing for the name, and for games that send their own colours.

A reaction in the running profile whose event, or the state it holds for, is exactly one of these names takes the place
of Candela's look for it, and so does a game effect whose signal or event is. A pattern such as `icue_farcry6.*` takes
nothing over, and a rule that is switched off leaves the name dark. When every look of the game that is on is taken
over, the game lights nothing itself and the profile's own lighting shows. When a taken name is a surrounding, or a
switched-on reaction or game effect is drawn beneath the games' lighting (`under`), the game leaves the lights it has
nothing for as they are, so what lies beneath shows there.

### Trying a name

`POST /api/games/{id}/names/try` with `{"name": "FC6_Spotted"}` plays a name as if the game had said it. `name` may
also be the `event`. A value takes `"value"`, or the top of its range without one. An event goes onto the bus once, a
state is on for 3 seconds, and a value is set for 3 seconds. The answer is:

```json
{ "event": "icue_farcry6.fc6_spotted", "kind": "event", "taken": false, "lit": true }
```

`lit` says whether Candela's own look plays on the lights, for 3 seconds. It doesn't when the profile takes the name
over (`taken`), when Candela has no look for it, and while the game's source is switched off. A name the game doesn't
have, and an id that isn't one of these games, get 404. A new trial takes the place of the maker's last one.

## Game catalogue and icons

`GET /api/games/catalog` lists every game Candela can follow: the built-in integrations, the user's adapters, and the
templates whose id no adapter has taken. It also says whether the game is installed on this PC and where its icon is:

```json
{ "games": [ { "id": "cs2", "name": "Counter-Strike 2", "source": "template", "enabled": false,
               "error": null, "process": "cs2.exe", "steam_app": 730, "installed": true,
               "icon": "/api/games/icons/cs2", "cover": "/api/games/art/cs2/cover",
               "hero": "/api/games/art/cs2/hero", "logo": null,
               "module": null, "module_installed": null, "needs_setup": false } ],
  "looking": false }
```

- `looking`: Candela is looking for some of the games again, so `installed`, `icon` and the pictures may be about to
  change. Ask again in a second.
- `source`: `builtin`, `adapter`, `template` or `module`. The last is for War Thunder while its module isn't
  installed. `module` then names it, and `module_installed` is `false`. Installing it with `PUT /api/modules/war_thunder`
  adds the game.
- `enabled`: the integration is on and loads. It's always `false` for templates and modules.
- `error`: why an adapter's file can't be used (not valid JSON, or refused when checked), as `GET /api/adapters` says
  it, else `null`.
- `needs_setup`: the user has to do something first. That applies to War Thunder when it's on, has no player name and
  doesn't read it from the game's logs.
- `cover`, `hero`, `logo`: the game's library pictures that Steam keeps on this PC, or `null`.
  - They are the tall cover (`library_600x900_2x.jpg`, else `library_600x900.jpg`), the wide banner (`library_hero.jpg`)
    and the logo (`logo.png`).
  - Candela looks in `appcache/librarycache`, both for `<steam_app>_library_600x900.jpg` and in the folder
    `<steam_app>/`. It also looks one folder below that, where newer Steam versions keep them.
  - `GET /api/games/art/{id}/{kind}` (`kind`: `cover`, `hero` or `logo`) answers with the file (`image/jpeg` or
    `image/png`, at most 8 MB), and with 404 for other games, kinds and missing files.
  - Like the icons, these pictures are never bundled or downloaded. Without them the web interface draws a tile with the
    game's initials.
- `installed`: the game's program (`process`) was found, or Steam lists the app as installed. Candela looks for the
  program in the game's Steam install (the libraries in `libraryfolders.vdf`, the folder in
  `appmanifest_<steam_app>.acf`) or in its own install folder (War Thunder: the Gaijin launcher's).
- `icon`: `null` when no icon was found. The web interface then shows a neutral glyph.

`GET /api/games/icons/{id}` answers with that icon (`image/png` or `image/jpeg`, 404 without one). Game icons belong to
the games' publishers, so Candela never bundles or downloads them. It takes them, while it runs, from the user's own
copy of the game:

- On Windows it's the icon of the game's program, read from the file by the Windows shell (`SHDefExtractIconW`, 64 px,
  made into a PNG). If that fails, it's the icon file that Steam's "Installed apps" entry for the game names.
- Elsewhere, and when those fail, it's the small icon Steam keeps in `appcache/librarycache`.

Only files are read, never the running game. What was found is kept for an hour, or two minutes when nothing was found.

## Minecraft (through Candela's mod)

Minecraft: Java Edition publishes nothing, so Candela has a mod for it, in
[a repository of its own](https://github.com/Dragonstone787/candela-minecraft). It runs on the player's side only, with
Forge from Minecraft 1.7.10 on and with NeoForge, Fabric and Quilt. It feeds the `minecraft` template, an `http_push`
adapter.

### How the mod finds Candela

While a push adapter with the id `minecraft` is loaded, the account's own service writes `minecraft.json` into its local
data folder (`%LOCALAPPDATA%\candela` on Windows, `~/.local/share/candela` on Linux). The same service writes
`instance.json` there (see `instance` under `GET /api/status`).

```json
{
  "format": "candela.minecraft/1",
  "url": "http://127.0.0.1:7733/api/adapters/minecraft/push",
  "token": "<the adapter's push token, 32 hex digits>"
}
```

The file is written every time the integrations are loaded or reloaded, unless it says the same already. A wildcard
listen address is written as `127.0.0.1`, an IPv6 address in brackets. The file is removed when the adapter is deleted,
switched off or broken, and when the service stops.

Because the file holds the token, only the account can read it (mode 0600 on Linux, an access list of the account alone
on Windows). It is never written through a link while Candela has administrator rights.

Launchers (the Minecraft Launcher, CurseForge, Prism, ...) keep their instances in folders of their own. The mod
therefore looks in this one place, and the player types nothing. It pushes to `url` with `?token=`, and reads the file
again after a failed connection or a refused push (403: the token changed, 404: the data source is off). While there is
no file, or Candela doesn't answer, the mod drops its documents. It tries again after 1 second, then twice as long each
time up to 10 seconds, and at once when the file changes. It logs each change of state once.

Pushes go from a thread of their own, one at a time, and only the newest document waits. The game never waits for
Candela.

### What it sends

The mod sends the whole state every time: ten times a second in a world, and once a second in the menus, so Candela sees
the game running. When something happened (hurt, died, respawned, a new level, joined or left a world, another
dimension, a totem), it sends at once. This is format 1:

```json
{"format": 1, "mod": "0.2.0", "session": 1, "in_world": true, "in_menu": false, "paused": false,
 "detail": "Overworld, Plains",
 "player": {"health": 17, "max_health": 20, "absorption": 0, "low_health": false, "dead": false,
            "food": 19, "saturation": 3.4, "armor": 0, "air": 300, "max_air": 300, "xp_level": 0,
            "xp_progress": 0, "on_fire": false, "in_water": false, "underwater": false,
            "in_lava": false, "freezing": 0, "game_mode": "survival"},
 "effects": {"poison": 0, "wither": 0, "regeneration": 0, "night_vision": 0, "fire_resistance": 0,
             "water_breathing": 0, "invisibility": 0, "blindness": 0, "darkness": 0, "nausea": 0,
             "hunger": 0, "slowness": 0, "speed": 0, "strength": 0, "levitation": 0,
             "slow_falling": 0},
 "world": {"dimension": "minecraft:overworld", "overworld": true, "nether": false, "end": false,
           "biome": "minecraft:plains", "time": 1100, "hour": 7.1, "night": false,
           "raining": false, "thundering": false, "rain": 0, "thunder": 0, "light": 15},
 "counters": {"damage": 3, "deaths": 0, "respawns": 0, "totems": 0}}
```

- `session` counts the worlds (and servers) joined since the game started.
- `counters` only go up while the game runs, so a dropped push loses nothing: the template's events are their increases.
  `damage` is in half hearts, golden hearts included.
- `effects`: each effect's level (1 for level I), 0 without it.
- `low_health`: on when health is at 30 % of the maximum or less, until it is above 40 % again.
- `night`: 19:00 to 5:00 in the game, where days pass (never in the Nether or the End). The weather counts only under an
  open sky.
- `time`: ticks into the day (0 at sunrise). `hour`: the clock (6 at sunrise).
- `light`: 0 to 15 where the player stands. `freezing`: 0 to 1 in powder snow.
- What the player's version of Minecraft doesn't have stays 0: `totems` before 1.11 and `freezing` before 1.17. Biomes
  before 1.9 have no ids, so the mod makes them from the names.
- Outside a world (`in_world` false) every value is 0 or false and the texts are empty, so tints and held reactions go
  off. The events that would take the menus for something happening (`surfaced`, `out_of_air`, `hungry`) only count in a
  world. The weather and day events start again in each dimension, and `level_up` and the `entered_*` events in each
  session.

Its events (`minecraft.<name>`) are `damage` (the value: hearts lost), `low_health`, `death`, `respawn`, `level_up`
(levels gained), `joined_world`, `left_world`, `entered_nether`, `entered_end`, `entered_overworld`, `fire`, `lava`,
`underwater`, `surfaced`, `out_of_air`, `hungry`, `poisoned`, `withered`, `rain`, `rain_stop`, `thunderstorm`,
`nightfall`, `sunrise` and `totem`. Its signals are the values above. `minecraft.health` is health over the maximum and
`minecraft.air` the air left, both 0 to 1.

### Default lighting

Saving a `minecraft` adapter where there was none (the Games page's **Add**) gives the selected profile Minecraft's
reactions and tints (`candela_core::scene::minecraft`), as adding War Thunder gives it its reactions. The reactions are
the **Recommended** pack of Minecraft's page:

- a red flash when hurt (full for a heart or more)
- a red heartbeat while health is low (it holds on `minecraft.low_health`)
- three red pulses on death
- a green ring for a new level and a golden one for a totem

The tints go on top of the profile's layers, and their opacity follows a signal: an orange-red Nether, a purple End,
blue under water, ice blue while freezing, orange in lava and flames while on fire. Without the game they are invisible.

Reactions are added unless the profile reacts to a `minecraft.` event already, and tints unless a layer follows a
`minecraft.` signal already. Nothing is added when they wouldn't fit the profile's limits, or when the adapter is saved
again.

### Borderless fullscreen

The mod's settings are in `config/candela-client.toml` in the game's folder, and also under Mods, Config.

- `borderless_fullscreen` (on by default, Windows only) makes fullscreen (F11, or Video Settings) a borderless window
  instead of exclusive fullscreen, so screen capture keeps seeing the game. The window covers the monitor the game is
  on, at the resolution Windows gives it.
- `send_game_state` (on by default) can be switched off to stop the pushes.

## War Thunder (built in)

The built-in `wt` adapter reads the game's local telemetry server (`games.war_thunder.url`, default
`http://127.0.0.1:8111`), which only answers while the game runs. It publishes `wt.*` signals (throttle, rpm, speed,
altitude, fuel, g-load, gear, crew, kills, overspeed, over-G, ...) and these events: `wt.kill`, `wt.hit`,
`wt.hit_taken`, `wt.crew_lost`, `wt.destroyed`, `wt.fire`, `wt.achievement`, `wt.mission_success`, `wt.mission_fail`,
`wt.match_start`, `wt.match_end`, `wt.low_fuel`, `wt.overspeed` and `wt.overg`. `GET /api/adapters` lists them all with
descriptions.

Kills, hits and deaths are read from the HUD messages (`/hudmsg`, the kill feed) by sentence structure and by the words
between the names. Candela knows the English words and a part of the Russian, German, French, Chinese, Spanish and
Japanese ones, and [a file](#more-words-for-the-kill-feed) adds others. The kill feed lists everyone's kills, so only messages that start or end with the
player's name and vehicle fire events. Other players' kills do nothing. Attackers and targets without a name (AI units,
`ZSU-23-4V destroyed Name (Tiger E)`) are understood. The kill feed has no hit points or module damage: damage arrives
as "critically damaged", "severely damaged" and "set afire". `wt.crew_lost` (tank crew knocked out) comes from the
gauges and needs no name.

The player's name is `games.war_thunder.player_name`. When that is empty and `find_name_in_logs` is on (off by default),
Candela takes the name the game writes to its own log when you log in. The log is `.game_logs/*.clog` in the game
folder. Candela finds that folder through the Gaijin launcher's folder and the Steam libraries, or you set `game_logs`
to it. Only the name is taken from the log, and nothing touches the game process. `find_name_in_logs` replaces
`find_player_name`, which was on by default and is no longer read. If the game hides your name ("display my real nick"
off), set `player_name` to the name the kill feed shows you as.

`games.war_thunder.hud_patterns` adds your own rules: `[{"pattern": "regex with {player}", "event": "wt.my_event"}]`,
where `{player}` stands for your name.

### Overspeed warning

This warning and the over-G warning need a table of aircraft limits. Candela doesn't come with one, because the numbers
are the game's. Without the user's own file (see [the table](#the-table-of-aircraft-limits)) neither warning starts.
`events` and `signals` then leave out `wt.overspeed`, `wt.overspeed_margin`, `wt.overg` and `wt.overg_margin`, and War
Thunder's page doesn't show them.

Every aircraft has an indicated airspeed and a Mach number above which its wings are damaged or torn off. Low down the
airspeed limit comes first. High up, where the air is thin, a jet like the MiG-21 reaches its Mach limit at a much lower
airspeed.

- `wt.overspeed_margin` is how close the aircraft is to the nearer limit. It is the airspeed divided by its limit or the
  Mach number divided by its limit, whichever is higher (1 at the limit). It needs an aircraft whose limits Candela
  knows and valid `/state` values (`IAS, km/h` and `M`).
- `wt.overspeed` turns to 1 when the margin reaches `games.war_thunder.overspeed_warning` (0.95 unless set; 0.5 to 1,
  else 400). It stays there until the margin is 0.03 below that, so a speed hovering at the threshold doesn't flicker.
- The event `wt.overspeed` fires each time the state turns on, also when Candela connects during a dive. Its value is
  the margin, at most 1. Its text is the aircraft and the nearer limit, `MiG-21bis: Mach 2.12 of 2.2`.

The switch on War Thunder's page adds a red flash held while `wt.overspeed` is on, over every other effect (see `hold`
under Scenes).

There is no warning for tanks, ships, helicopters, the hangar, loading screens and `/state` that isn't valid. Swing-wing
aircraft get none, because the telemetry doesn't say how their wings are swept, and neither do aircraft whose limits
aren't known. After a HUD message said you were destroyed there is none until the next vehicle (with `player_name`), so
what the telemetry shows while you watch others never warns.

### Over-G warning

An aircraft's wings take only so much load before they break, whether you pull (positive G) or push (negative G). How
many G that is depends on how heavy the aircraft is, so the limit grows as fuel burns. For each way it is
`2 × wing_load / ((mass + fuel) × 9.80665)`. The warning needs an aircraft whose wing load Candela knows and valid
`/state` values (`Ny`, the load factor, and `Mfuel, kg`, the fuel left).

- `wt.overg_margin` is `Ny` divided by the pull limit, or by the push limit when `Ny` is negative (1 at the limit).
- `wt.overg` turns to 1 when the margin reaches `games.war_thunder.overg_warning` (0.9 unless set; 0.5 to 1, else 400),
  and stays there until the margin is 0.03 below that.
- The event `wt.overg` fires each time the state turns on. Its value is the margin, at most 1. Its text is the aircraft,
  the load and the limit, `MiG-21bis: 11.9 of 13.0 G`.

The switch on War Thunder's page adds a steady amber held while `wt.overg` is on, over every other effect.

There is no warning in the same cases as for overspeed (tanks, the hangar, `/state` not valid, after being destroyed),
nor for aircraft whose wing load isn't known. If the table knows no aircraft's load the warning stays off, and Candela
doesn't guess a G threshold in its place. Swing-wing aircraft do get this warning, with the weakest of their wing
positions.

Bombs, rockets, missiles and gun pods aren't in the telemetry, and neither is the crew. With a payload the wings break a
little sooner than the warning says.

### More words for the kill feed

If the game runs in another language, Candela may take a hit for a kill or miss
that a vehicle was lost. `war-thunder-phrases.json` next to the configuration file
(`%APPDATA%\candela`, `~/.config/candela`) tells it more words. It is read at the
start of each battle when it changed, and adds to the words Candela has.

```json
{ "kill": ["shot down", "destroyed"], "fire": ["set afire"],
  "critical": ["critically damaged"], "severe": ["severely damaged"],
  "destroyed": ["has crashed."], "award": ["has achieved \"%s\""],
  "first_strike": ["has delivered the first strike!"],
  "other": ["has disconnected from the game."] }
```

Each list holds what the game writes after the first name, copied from the kill
feed. `%s` stands for an award's name. `destroyed` is for messages about one
player's own loss, `other` for messages that should do nothing. Every list can be
left out. A file with an unknown list in it isn't used, and the log says so.

### The table of aircraft limits

The table is `war-thunder-limits.json` next to the configuration file (`%APPDATA%\candela`, `~/.config/candela`). When
the file changed, it is read again at the start of the next battle. New events and signals show once War Thunder's
integration starts again.

```json
{ "game_version": "2.64.0.1", "date": "2027-01-20",
  "aircraft": { "mig-21_bis": { "name": "MiG-21bis", "ias": 1360, "mach": 2.2,
                                "wing_load": [-265000, 470000], "mass": 6000, "fuel": 3500 },
                "f_14b": { "name": "F-14B", "sweep": [[1000, 0.96], [1350, 2], [1500, 2.4]] } } }
```

An aircraft goes by its name in the game's telemetry (`/indicators` `type`). These are its fields:

- `ias`: its indicated airspeed limit in km/h
- `mach`: its Mach limit
- `sweep`: both limits per wing position of a swing wing, forward to swept back
- `wing_load`: the force one half wing takes before it breaks, `[negative, positive]` in newtons
- `mass`: the empty mass with oil, in kg
- `fuel`: a full load, in kg

`name`, `game_version` and `date` are only shown.

Entries whose numbers can't be right are left out: an airspeed outside 100 to 3000 km/h, or a Mach number outside 0.2 to 4.
`wing_load`, `mass` and `fuel` go together or not at all, so an entry with only some of them is left out too. The same
goes for a mass outside 100 to 200,000 kg, or loads that give less than 1 G or more than 40 G with full tanks.

War Thunder's `status.info` in `GET /api/games` has:

- `aircraft`: the aircraft you fly, `null` otherwise. It has its `type` in the telemetry, its `name`, and `ias_limit`
  and `mach_limit` (or `sweep`, `[ias, mach]` per wing position, forward to swept back). While `/state` is valid there
  are also `ias`, `mach` and `margin` (only for known limits of a fixed wing), and `g` (the load factor), with `g_limit`
  (`[push, pull]` with the fuel left) and `g_margin` when its wing load is known.
- `overspeed` and `overg`: where each warning starts (`warning`) and ends (`release`), and whether it is `on`.
- `limits`: how many aircraft the table has and how many of them with a wing load (`with_load`), its `game_version` and
  `date`, and where it is or would be (`file`).

`GET /api/games/wt/overspeed-warning` says whether the active profile turns the lights red while the state lasts:
`{"profile": "Default", "event": "wt.overspeed", "reactions": 1, "enabled": 1}`. `reactions` counts its reactions to
`wt.overspeed`, and `enabled` those that are on.

`PUT /api/games/wt/overspeed-warning` with `{"enabled": true}` turns them on, and adds the default one to a profile that
has none. `{"enabled": false}` turns them off, keeping them as they are. The answer is the same as for `GET`, or 400
when the profile has no room for another reaction.

`GET` and `PUT /api/games/wt/overg-warning` do the same for the over-G warning's reactions (`wt.overg`). The default one
is a steady amber held while it lasts.

War Thunder counts as running only while the telemetry answers like the game's: `/map_info.json` with a boolean `valid`
first, then any endpoint in its usual shape. Another program on the port, error pages, other JSON and redirects don't
count. Redirects aren't followed, so a request can't be sent anywhere else. The only address asked is `url` (`http://`
only; by default this PC's own port 8111), and nothing goes to or comes from Gaijin's servers.
