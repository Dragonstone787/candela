# Adapters (custom game integrations)

Every game integration is an adapter, whether it's built in or user-defined. User adapters are JSON files in
`adapters/`, a folder next to the configuration file (for example `~/.config/candela/adapters/cs2.json`). Candela loads
them at start and whenever they are reloaded. An adapter's signals and events are named `<id>.<name>`, for example
`cs2.health` and `cs2.kill`. The signals disappear when the adapter stops running.

Adapters only use what games publish themselves: local telemetry servers, game-state integration pushes, log files and
your own scripts. Candela never reads game memory or injects anything into a game.

`GET /api/adapters`

```json
{
  "dir": "/home/me/.config/candela/adapters",
  "dir_error": null,
  "enabled": true,
  "adapters": [
    { "id": "wt", "name": "War Thunder", "kind": "builtin", "builtin": true, "enabled": true,
      "file": null, "error": null,
      "status": { "game": "wt", "running": false, "in_match": false, "detail": null },
      "diagnostics": { "last_error": null, "log": [], "restarts": 0, "last_data_age_s": null },
      "values": {}, "signals": [ { "name": "wt.throttle", "description": "...", "unit": "", "range": [0, 1] } ],
      "events": [ { "name": "wt.kill", "description": "..." } ], "push_url": null, "push_token": null },
    { "id": "cs2", "name": "Counter-Strike 2", "kind": "http_push", "builtin": false, "enabled": true,
      "file": "/home/me/.config/candela/adapters/cs2.json", "error": null,
      "status": { "game": "cs2", "running": true, "in_match": true, "detail": "de_dust2" },
      "diagnostics": { "last_error": null, "log": [], "restarts": 0, "last_data_age_s": 0.4 },
      "values": { "cs2.health": 1.0 }, "signals": [], "events": [],
      "push_url": "/api/adapters/cs2/push", "push_token": "4077c366c574fd76d473d3d9d30d8157" }
  ]
}
```

- `enabled`: the `games.adapters` setting (whether adapter files are loaded).
- `dir_error`: `null`, or the reason the adapters folder can't be used. One reason is a folder that is a link (a
  symbolic link or junction) while Candela has administrator rights (see [Adapter files](#adapter-files)).
- `kind`: `builtin`, `http_poll`, `http_push`, `udp_json`, `udp_binary`, `tcp_json`, `file` or `script` (`unknown` for a
  file whose type can't be read).
- `push_token`: the token that every push to an `http_push` adapter must carry (see below). It's `null` for other kinds,
  and for requests from other computers.
- `error`: why the file could not be loaded (bad JSON, invalid definition, duplicate id). Such an adapter is listed but
  doesn't run.
- `status`, `diagnostics`, `values`, `signals`, `events`: the state of the running integration. Disabled and broken
  adapters have the defaults (not running, empty).
- `diagnostics.log`: recent problems and, for scripts, their stderr lines.
- `push_url`: the path where an `http_push` adapter accepts data. Put the service's address in front of it. It's `null`
  for other kinds.

These are the other endpoints. An adapter id in a path must be 1 to 64 lowercase letters, digits and `_` (400
otherwise). The id is checked before any file is touched.

- `GET /api/adapters/templates` returns `{"templates": [ ...definitions ]}`, the games' adapters that come with Candela
  (see [Templates](#templates)), for a "new adapter" menu.
- `GET /api/adapters/{id}` returns `{"id", "file", "definition": {...}, "error"}` for a user adapter, and 404 for
  unknown and built-in ones. `error` is the load error, or `null`. A file that isn't valid JSON comes back with
  `"definition": null` and its contents in `text`, so that it can be fixed. Other computers see `"(hidden)"` in place of
  a `token` in the definition, and get `null` for `text`.
- `PUT /api/adapters/{id}` (this PC only) takes a definition, validates it, writes `<dir>/<id>.json` and starts that
  adapter again. It returns `{"ok": true}`, or 400 with the validation error, in which case nothing is written.
  - The definition's `id` must be the id in the path. If it's missing, Candela fills it in.
  - The file is written atomically, and the folder is created if it's missing. An adapter loaded from a file with
    another name keeps that file.
  - Ids of built-in integrations (such as `wt`) are refused. `templates` and `reload` can't be used as ids either (405).
  - Saving a `minecraft` adapter where there was none, which is how Minecraft is added, also gives the selected profile
    Minecraft's reactions and tints (see [Minecraft](games.md#minecraft-through-candelas-mod)).
- `DELETE /api/adapters/{id}` (this PC only) deletes the file and stops that adapter (404 if there is none).
- `POST /api/adapters/reload` (this PC only) re-reads the folder and starts every integration again. It returns
  `{"ok": true, "adapters": 3, "errors": ["cs2.json: ..."]}`, where `adapters` is the number of integrations running
  afterwards, including the built-in ones.
- `POST /api/adapters/{id}/push` hands a JSON document to an `http_push` adapter. The `Content-Type` doesn't matter, but
  a body that isn't JSON gets 400. Any computer that can reach the service may push, without pairing. Every push adapter
  has a token, and the request must carry it as `?token=` or as `auth.token` in the body. The answer is `{"ok": true}`,
  404 when there is no such push adapter, or 403 without the right token.

Saving or deleting an adapter (here or by an import) and changing the `games` settings restart only the integrations
whose definition changed. That can be the adapter file (or where it is), its push token, or the War Thunder settings.
Candela stops those integrations first and waits for them, so that script processes have ended and UDP ports are free.
`POST /api/adapters/reload` restarts all of them.

A game that stops answering counts as not running only after two failed polls in a row and 3 s.

## Adapter files

The [adapter reference](../games/adapter-reference.md) describes every type and field of an adapter file, with examples.
[Script adapters](../games/script-adapters.md) says what a program prints for a `script` adapter. This is what the API
does with a file:

- The id is 1 to 64 lowercase letters, digits and `_`, and must be unique. Without one, the file's name is used. Some
  ids are refused, with an error that says what uses the name: `wt` (built in), `templates` and `reload` (API
  routes), and the names other sources publish under, which are `cpu`, `gpu`, `mem`, `disk`, `net`, `battery`,
  `wireview`, `aio`, `sensor`, `audio`, `media`, `agents` and `candela`.
- A rule with `above`, `below` or `match` also publishes its state as a signal with the event's name (`<id>.<name>`).
  The signal is 1 while the number is past `threshold` or the text matches, else 0. The rule's entry in `events` names
  the signal in `state`, so a reaction can stay on while the state lasts.
  - No state is published when two rules share the name, or for adapters whose documents are records of what happened:
    `file`, `tcp_json`, and `udp_binary` with `packets`.
  - If the adapter has a signal with that name, the signal keeps its own value. It becomes the event's `state` only
    where both say the same: the rule is `above` 0.5 of the same `path`, without a `when`, and the signal has no
    `scale`, `offset` or `when`. That fits a value the game sends as true or false.
- An `http_push` file without a `token` gets a random one (32 hex digits) the first time the adapter loads. Candela
  keeps it in `.push-tokens.json` in the adapters folder, so edits and newer versions of the file don't change it.
  `GET /api/adapters` shows it to this PC as `push_token`. A token in the file works too, though the adapter's log
  suggests removing it.
- An adapter keeps at most 512 signal names that aren't listed in its file, and publishes them all again at every poll
  until it stops. Past that, new names are ignored, with one line in the adapter's log (`too many signals: ...`). The
  names it already has keep updating.
- `https://` is refused. Candela only reads `http://` addresses.
- Datagrams that don't fit (another `length`, other `magic`) are ignored. When nothing else arrives, the adapter's
  status says why.

### With administrator rights

While Candela runs with administrator rights (Windows), `script` adapters don't start their program. The program would
get those rights too, and the adapter file is in a folder that any program of the user can change. The adapter then
isn't running, and its `status.detail` says "Doesn't run while Candela has administrator rights".
`diagnostics.last_error` says what to do instead: run Candela without administrator rights, or start the program
yourself and have it send its signals and events to the API (`POST /api/signals` and `POST /api/events`, or an
`http_push` or `udp_json` adapter).

`file` adapters go on working, because Candela only reads the file and starts nothing. It follows no links then and, on
Windows, reads only files that the account can read without those rights. A game's log in the user's folders is such a
file. A file that only administrators may open isn't, and `last_error` says so.

While Candela has administrator rights (Windows) or runs as root, it also follows no links when it reads, writes or
deletes in the adapters folder. A folder or file that is a symbolic link or junction is refused (`dir_error`, or the
adapter's `error`), so a program of the user can't point an elevated Candela at other files.

## Templates

`GET /api/adapters/templates` returns the adapters that come with Candela. Each is a working example of its type:

| Id | Game | Type |
|---|---|---|
| `ets2` | Euro Truck Simulator 2 | `http_poll` |
| `ats` | American Truck Simulator | `http_poll` |
| `cs2` | Counter-Strike 2 | `http_push` |
| `dcs` | DCS World | `udp_json` |
| `forza` | Forza Horizon 5 | `udp_binary` |
| `elite_journal` | Elite Dangerous (journal) | `file` |
| `elite` | Elite Dangerous (Python script) | `script` |
| `votv` | Voices of the Void | `file` |
| `dota2` | Dota 2 | `http_push` |
| `rocket_league` | Rocket League | `tcp_json` |
| `f1_25` | F1 25 | `udp_binary` |
| `forza_motorsport` | Forza Motorsport | `udp_binary` |
| `minecraft` | Minecraft | `http_push` |
| `beamng` | BeamNG.drive | `udp_binary` |
| `wreckfest2` | Wreckfest 2 | `udp_binary` |
| `forza_horizon6` | Forza Horizon 6 | `udp_binary` |
| `ea_wrc` | EA SPORTS WRC | `udp_binary` |
| `dirt_rally2` | DiRT Rally 2.0 | `udp_binary` |
| `live_for_speed` | Live for Speed | `udp_binary` |
| `raceroom` | RaceRoom Racing Experience | `shared_memory` |
| `automobilista2` | Automobilista 2 and Project CARS 2 | `shared_memory` |
| `assetto_corsa` | Assetto Corsa | `shared_memory` |
| `assetto_corsa_competizione` | Assetto Corsa Competizione | `shared_memory` |
| `fallout4` | Fallout 4 | `pipboy` |
| `guild_wars2` | Guild Wars 2 | `shared_memory` |
| `eve_online` | EVE Online | `file` |
| `swtor` | Star Wars: The Old Republic | `file` |
| `path_of_exile` | Path of Exile | `file` |
| `path_of_exile2` | Path of Exile 2 | `file` |

A template's `description` holds the setup steps. The game's page shows the text before the first blank line, and what
follows it as lines to copy. For the `http_push` templates the description has the file to install; put the adapter's
push token in place of `TOKEN`. The larger templates are files of their own in `crates/candela-games/src/templates/`.
