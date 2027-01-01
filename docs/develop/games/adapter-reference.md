# Adapter reference

Here you can look up every type and every field. If you've never made an adapter, start with the
[tutorial](adapter-tutorial.md).

An adapter is one JSON file in the `adapters` folder next to Candela's settings. The `type` and its fields say where the
data comes from, `decode`, `select` and `divide` can rearrange it, and `signals` and `events` pick out what you need. A
signal called `speed` in the adapter `my_game` is `my_game.speed` everywhere else in Candela.

> A test compares the tables on this page with the code. If you add a field to `crates/candela-games`, add it here too.

On this page: [Rules for the whole file](#rules-for-the-whole-file) · [Fields of every
adapter](#fields-of-every-adapter) · types [`http_poll`](#type-http_poll), [`http_push`](#type-http_push),
[`udp_json`](#type-udp_json), [`udp_binary`](#type-udp_binary), [`shared_memory`](#type-shared_memory),
[`tcp_json`](#type-tcp_json), [`pipboy`](#type-pipboy), [`file`](#type-file), [`script`](#type-script) · [Signals](#signals) · [Events](#events) · [Conditions](#conditions-when) ·
[Reshaping](#reshaping-a-document) · [States and records](#states-and-records) · [Limits](#limits)

## Rules for the whole file

- Candela refuses fields it doesn't know and suggests what you may have meant:
  ``unknown field `interval` (did you mean `interval_ms`?)``. Fields that start with `_` or `$` are comments, such as
  `"_note": "the port is set in the game's options"`.
- A pointer says where in the document a value is ([JSON Pointer, RFC 6901](https://www.rfc-editor.org/rfc/rfc6901)).
  `/car/speed` is `speed` inside `car`, and `/players/0/health` is the health of the first player. In a name, write `~1`
  for a `/` and `~0` for a `~`.
- `true` counts as 1, `false` as 0, and a text with a number in it (`"42"`) as that number.
- If a value is missing from a document, the signal keeps its last value and the event waits.
- With `in_match`, out of a match (in the game's menu) a missing value goes to rest instead: the signal to 0 (or the
  end of its range nearest to 0), and the state of an `above`, `below` or `match` event off.

## Fields of every adapter

| Field | Type | Default | What it does |
|---|---|---|---|
| `id` | text | the file's name | Names the adapter and starts the names of its signals and events. 1 to 64 lowercase letters, digits and `_`. Some are [reserved](#reserved-ids) |
| `type` | text | needed | Where the data comes from: `http_poll`, `http_push`, `udp_json`, `udp_binary`, `shared_memory`, `tcp_json`, `pipboy`, `file` or `script` |
| `name` | text | the id | What people see. At most 100 characters |
| `description` | text | none | Shown on the game's page. Put the setup steps here: the text before the first empty line is shown as text, the rest as lines to copy |
| `enabled` | yes/no | `true` | `false` keeps the file without running it |
| `process` | text | none | The game's program, such as `game.exe`. The adapter only runs while the program does. A file name, not a path; big and small letters and `.exe` don't matter |
| `steam_app` | number | none | The game's number on Steam. Candela uses it to find the game on this PC and its pictures |
| `in_match` | pointer | none | "You are playing" while the value there is `true`, a number other than 0, or a text that isn't empty. Without it: whenever data arrives |
| `detail` | pointer | none | A short text to show, such as the map or the car |
| `stale_ms` | number | `5000` | After how many milliseconds without data the game counts as not running. 100 to 86,400,000. For the types where the game sends: `http_push`, `udp_json`, `udp_binary`, `script`; for `tcp_json` and `file` see there. `shared_memory` and `pipboy` don't need it |
| `decode` | pointers | none | Reads a text that holds JSON as JSON. See [`decode`](#decode) |
| `select` | list | none | Picks one element of a list. See [`select`](#select) |
| `divide` | list | none | Divides one value by another. See [`divide`](#divide) |
| `signals` | list | none | The numbers to follow. See [Signals](#signals) |
| `events` | list | none | The moments to look for. See [Events](#events) |

### Reserved ids

Candela's own signals use these names: `wt`, `cpu`, `gpu`, `mem`, `disk`, `net`, `battery`, `wireview`, `aio`,
`sensor`, `audio`, `media`, `agents`, `candela`. The API uses `templates` and `reload`. Candela doesn't load an adapter
with one of these ids and says so on Home. To fix that, change its id and the name of its file, and pick its signals
again in your lights and alerts.

## Type `http_poll`

Candela keeps asking an address for the game's state. Use this type for games and tools with a small web server.

```json adapter
{
  "id": "my_game", "type": "http_poll",
  "url": "http://127.0.0.1:8123/state",
  "interval_ms": 100,
  "signals": [ { "name": "speed", "path": "/car/speed" } ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `url` | text | needed, or `urls` | The address. It starts with `http://` |
| `urls` | names and addresses | none | Several addresses, 1 to 16. The first part of a pointer is then the address's name |
| `interval_ms` | number | `250` | How often to ask, in milliseconds. 20 to 3,600,000 |
| `timeout_ms` | number | `1000` | How long to wait for an answer. 50 to 5000 |

With several addresses:

```json adapter
{
  "id": "my_game", "type": "http_poll",
  "urls": { "state": "http://127.0.0.1:8123/state", "map": "http://127.0.0.1:8123/map" },
  "detail": "/map/name",
  "signals": [ { "name": "speed", "path": "/state/car/speed" } ]
}
```

- A name in `urls` has 1 to 32 letters, digits, `_`, `-` or `.`.
- A game that answered counts as running until it misses three answers in a row. Then Candela only asks every 2
  seconds, or every `interval_ms` if that's longer.
- `https://` doesn't work. Candela only reads `http://` addresses.

## Type `http_push`

The game sends its state to Candela. Counter-Strike 2, Dota 2 and other games with "game state integration" do this.

```json adapter
{
  "id": "my_game", "type": "http_push",
  "stale_ms": 15000,
  "signals": [ { "name": "health", "path": "/player/health", "scale": 0.01 } ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `token` | text | Candela makes one | A password every push must carry. At most 256 characters, no spaces. Leave it out |

The game sends a `POST` with a JSON document to this address:

```text
http://127.0.0.1:7733/api/adapters/my_game/push?token=…
```

- The complete address with the token is on the game's page under **Data source**. The game can also send the token in
  the document at `/auth/token`, as Counter-Strike 2 does.
- If you leave out `token`, Candela makes a random one when it first loads the adapter. The token is stored in
  `.push-tokens.json` and not in the adapter, so you can share the adapter's file.
- Some games send less often when nothing happens. Make `stale_ms` longer than those pauses, or the game keeps switching
  between running and not running.
- If more than 64 documents are waiting, the oldest are dropped.

## Type `udp_json`

The game sends JSON in UDP datagrams. This type suits mods and export scripts.

```json adapter
{
  "id": "my_game", "type": "udp_json",
  "bind": 4123,
  "signals": [ { "name": "speed", "path": "/car/speed" } ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `bind` | port or address | needed | Where to listen. `4123` takes data from this PC only; `"0.0.0.0:4123"` from other computers too |

- A datagram contains one document, or several with line breaks between them.
- A datagram can also use the [line format of scripts](script-adapters.md#what-your-program-prints), which sends signals
  and events by name. Those don't need a `path` in the file.
- Only one program can listen on a port. If the game already sends to another tool, see whether you can add a second
  target in the game.
- With `process`, Candela takes the port only while the game runs, and lets it go a minute after the game ended, so
  other tools can have it meanwhile.

## Type `udp_binary`

The game sends datagrams with raw numbers. Forza, F1 and most racing simulators do this, and their makers publish a
table with the position of each value.

```json adapter
{
  "id": "my_racer", "type": "udp_binary",
  "bind": 5300, "length": 324,
  "layout": [
    { "name": "race_on", "offset": 0, "type": "i32le" },
    { "name": "rpm_max", "offset": 8, "type": "f32le" },
    { "name": "rpm", "offset": 16, "type": "f32le", "unit": "rpm", "range": [0, 10000] }
  ],
  "in_match": "/race_on",
  "divide": [ { "as": "revs", "value": "/rpm", "by": "/rpm_max" } ],
  "signals": [ { "name": "revs", "path": "/revs" } ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `bind` | port or address | needed | As for [`udp_json`](#type-udp_json) |
| `layout` | list | needed, or `packets` | Where each value is. See [`layout`](#layout) |
| `length` | number or list | any | Only datagrams with this many bytes. 1 to 65,507, or a list of up to 16 sizes |
| `magic` | text, object or list | none | Only datagrams with these bytes. See [`magic`](#magic) |
| `packets` | list | none | Several kinds of datagram on one port. See [`packets`](#packets) |

Every value in the layout becomes a signal without an entry in `signals`. Each datagram also becomes a document like
`{"race_on": 1, "rpm": 5400, …}`, so `in_match`, `detail`, `divide` and events can use `/rpm`.

### `layout`

The list has 1 to 512 entries:

| Field | Type | Default | What it does |
|---|---|---|---|
| `name` | text | needed | The signal's name, and the value's place in the document |
| `offset` | number | needed | The position of its first byte, counted from 0 |
| `type` | text | needed | How it is stored, see below |
| `bit` | number | the whole value | Only this bit of a whole number, as 0 or 1. 0 is the lowest bit |
| `scale` | number | `1` | The stored value is multiplied by this |
| `description` | text | none | Shown to people |
| `unit` | text | none | Such as `km/h` |
| `range` | two numbers | `[0, 1]` | The lowest and highest value you expect |

Types: `u8` and `i8` (one byte), `u16le`, `i16le`, `u32le`, `i32le`, `u64le`, `i64le` (whole numbers), `f32le`, `f64le`
(numbers with a fraction). The types with `u` are never negative, those with `i` can be. `le` means that the low byte
comes first, which is what nearly every game does. If yours sends the high byte first, use `be`, as in `f32be`.

If a datagram is too short for a value, that value is left out.

Some games put all the lamps of the dashboard into one number, one bit for each lamp. Give every lamp an entry of its own
with the same `offset` and `type` and another `bit`:

```json adapter
{
  "id": "my_racer", "type": "udp_binary",
  "bind": 4444,
  "layout": [
    { "name": "blinker_left", "offset": 44, "type": "u32le", "bit": 5 },
    { "name": "blinker_right", "offset": 44, "type": "u32le", "bit": 6 }
  ]
}
```

### `magic`

`magic` is bytes in hex that the datagram has to contain. A text like `"e907"` means the bytes at the start. For another
place, use an object:

| Field | Type | Default | What it does |
|---|---|---|---|
| `offset` | number | `0` | Where the bytes are |
| `hex` | text | needed | 1 to 64 bytes, such as `"4c 47 4f 54"` |

You can also give a list of up to 8 texts or objects, and then all of them have to match.

### `packets`

F1 and some other games send many kinds of datagram to one port. For those games, use `packets` instead of `layout`,
`length` and `magic`. Each datagram is read by the first entry that matches it.

```json adapter
{
  "id": "my_racer", "type": "udp_binary", "bind": 20777,
  "packets": [
    {
      "name": "telemetry",
      "magic": [ { "offset": 0, "hex": "e907" }, { "offset": 6, "hex": "06" } ],
      "array": { "start": 29, "size": 60, "count": 22, "index": { "offset": 27, "type": "u8" } },
      "layout": [ { "name": "speed", "offset": 0, "type": "u16le", "unit": "km/h", "range": [0, 350] } ]
    },
    {
      "name": "lights_out",
      "magic": [ { "offset": 0, "hex": "e907" }, { "offset": 6, "hex": "03" }, { "offset": 29, "hex": "4c474f54" } ],
      "layout": [ { "name": "player_car", "offset": 27, "type": "u8" } ]
    }
  ],
  "events": [ { "name": "lights_out", "path": "/packet", "on": "match", "pattern": "^lights_out$" } ]
}
```

The list has 1 to 64 entries, with at most 512 values in total:

| Field | Type | Default | What it does |
|---|---|---|---|
| `name` | text | needed | The kind's name. It is in the document as `/packet`, so an event can wait for it |
| `description` | text | none | A note for people |
| `magic` | as above | needed, or `length` | Which datagrams are of this kind |
| `length` | as above | needed, or `magic` | The same, by size |
| `array` | object | none | The datagram has a list of cars or players, and you want one of them |
| `layout` | list | needed | As above. With `array`, offsets count from the start of the chosen element |

`array` picks your own car or player out of a list:

| Field | Type | Default | What it does |
|---|---|---|---|
| `start` | number | needed | Where the list starts |
| `size` | number | needed | Bytes per element, at least 1 |
| `count` | number | as many as fit | How many elements there are. A number past it skips the datagram; F1 sends 255 while you watch others |
| `index` | object | needed | Where the datagram says which element is yours |

`index`:

| Field | Type | Default | What it does |
|---|---|---|---|
| `offset` | number | needed | Where that number is, from the start of the datagram |
| `type` | text | `u8` | A whole-number type from the list above |

Two kinds can only use the same name for a value if both read it from the same `offset`, with the same `type`, `bit` and
`scale`, and neither has an `array`. With `packets`, each datagram is a [record](#states-and-records).

## Type `shared_memory`

Some games put their values into a piece of memory that they share with other programs, always up to date. Most racing
simulators do this for dashboards and motion seats, and Guild Wars 2 does it for voice chat. The game makes this memory
for others and gives it a name, and its makers publish what is where. Candela opens it by that name and only reads it.
It never opens the game itself.

```json adapter
{
  "id": "my_racer", "type": "shared_memory",
  "map": "$R3E",
  "layout": [
    { "name": "speed", "offset": 1392, "type": "f32le", "scale": 3.6, "unit": "km/h", "range": [0, 350] },
    { "name": "gear", "offset": 1408, "type": "i32le", "range": [-1, 8] }
  ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `map` | text | needed, or `maps` | The memory's name, such as `$R3E` or `Local\\acpmf_physics` (the second `\` is JSON's) |
| `layout` | list | needed, or `maps` | Where each value is. See [`layout`](#layout) |
| `magic` | text, object or list | none | Only read memory with these bytes, such as the number of its version. See [`magic`](#magic) |
| `maps` | list | none | Several pieces of memory. See [`maps`](#maps) |
| `interval_ms` | number | `50` | How often to look, in milliseconds. 20 to 3,600,000 |

- The game counts as running while the memory is there. If other programs make memory of the same name, add `process`.
- Candela opens the memory for each look and closes it again, so it doesn't keep it alive after the game.
- Outside Windows, Candela reads the file of that name in `/dev/shm`.

### `maps`

Some games share several pieces, and some keep a list of all the cars in one. Then use `maps` instead of `map`, `layout`
and `magic`. All values end up in one document, so each needs a name of its own. The same memory can be there twice,
once for its single values and once for the list:

```json adapter
{
  "id": "my_racer", "type": "shared_memory",
  "maps": [
    { "map": "$pcars2$", "layout": [ { "name": "rpm", "offset": 6852, "type": "f32le", "range": [0, 10000] } ] },
    {
      "map": "$pcars2$",
      "array": { "start": 28, "size": 100, "count": 64, "index": { "offset": 20, "type": "i32le" } },
      "layout": [ { "name": "position", "offset": 84, "type": "u32le", "range": [1, 32] } ]
    }
  ]
}
```

The list has 1 to 8 entries, with at most 512 values in total:

| Field | Type | Default | What it does |
|---|---|---|---|
| `map` | text | needed | The memory's name |
| `magic` | as above | none | Leave this piece out if it doesn't have these bytes |
| `array` | object | none | One element of a list, as for [`packets`](#packets). `count` is needed here |
| `layout` | list | needed | As above. With `array`, offsets count from the start of the chosen element |

## Type `tcp_json`

Candela connects to a port of the game and reads the JSON it sends. Rocket League's Stats API works like this.

```json adapter
{
  "id": "my_game", "type": "tcp_json",
  "connect": "127.0.0.1:49123",
  "events": [ { "name": "goal", "path": "/Event", "on": "match", "pattern": "^GoalScored$" } ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `connect` | port or address | needed | The game's port on this PC (`49123`), or an address with port |

- The game counts as running while the connection is open. Without one, Candela tries again every 2 seconds.
- Without `in_match`, you count as playing as long as messages arrive within `stale_ms`.
- Each message is a [record](#states-and-records). If one is longer than 1 MiB, Candela closes the connection.

## Type `pipboy`

This type is only for Fallout 4, which can show your Pip-Boy on a phone. Candela connects to the game as the phone's app
would and only listens.

```json adapter
{
  "id": "my_fallout", "type": "pipboy",
  "process": "Fallout4.exe",
  "divide": [ { "as": "health", "value": "/PlayerInfo/CurrHP", "by": "/PlayerInfo/MaxHP" } ],
  "signals": [ { "name": "health", "path": "/health" } ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `connect` | port or address | `127.0.0.1:27000` | Where the game listens |

- The document has the parts `/PlayerInfo`, `/Status` and `/Stats` of the Pip-Boy, with the game's own names. The
  inventory, the map and the quests are left out.
- The game talks to one app at a time. While another one is connected, Candela says so and tries again every 2 seconds.

## Type `file`

Candela follows a text file, either a log that the game writes or a file from a mod.

```json adapter
{
  "id": "my_game", "type": "file",
  "process": "MyGame.exe",
  "path": "%USERPROFILE%\\Saved Games\\My Game\\Journal.*.log",
  "events": [ { "name": "kill", "path": "/event", "on": "match", "pattern": "^Bounty$" } ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `path` | text or list | needed | The file. `%NAME%` is a Windows variable, `~` at the start is your home folder. `*` and `?` work in the file's name, not in folders; the newest file that fits is followed. Without a folder it is in the `adapters` folder. At most 1024 characters. A list of up to 8 is for games that write elsewhere when they come from another shop; the newest file of all is followed |
| `patterns` | list | none | Takes lines of text apart. See [`patterns`](#patterns) |
| `keep` | list of texts | none | Groups of `patterns` that later lines have too, at most 16 |

- `%GAME%` in a path is the game's folder, which Candela finds with `steam_app`. `%DOCUMENTS%` is your Documents folder,
  also when Windows keeps it on another drive or in OneDrive.
- Only new lines count, not what was in the file before Candela opened it. If the game starts a newer file, Candela
  reads that one from the beginning.
- A line with JSON is a document. Every other line becomes the document `{"line": "the text"}`, so you can look at
  `/line`:

  ```json event
  { "name": "crash", "path": "/line", "on": "match", "pattern": "^crash: " }
  ```

- Each line is a [record](#states-and-records).
- With administrator rights on Windows, Candela doesn't follow links to a file and only reads what your own account may
  read.
- With `process`, the game counts as running while the program runs and the file exists. Without it, lines have to
  arrive within `stale_ms`.

### `patterns`

A combat log says a lot in one line. With `patterns` you give the parts names, using groups of a regular expression:

```json adapter
{
  "id": "my_game", "type": "file",
  "path": "%DOCUMENTS%\\My Game\\combat_*.txt",
  "patterns": [
    { "name": "login", "pattern": "^(?<me>\\w+) enters the world$" },
    { "name": "hit", "pattern": "^(?<from>\\w+) hits (?<to>\\w+) for (?<damage>[0-9]+)$" }
  ],
  "keep": ["me"],
  "events": [
    {
      "name": "hurt", "path": "/pattern", "on": "match", "pattern": "^hit$", "value": "/damage", "scale": 0.001,
      "when": { "path": "/to", "equals_path": "/me" }
    }
  ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `name` | text | needed | What such a line is called. It is in the document as `/pattern` |
| `pattern` | text | needed | The regular expression. A group `(?<damage>[0-9]+)` becomes `/damage`. At most 1000 characters |

The first pattern that fits a line reads it. `Rat hits Nova for 35` becomes
`{"line": "Rat hits Nova for 35", "pattern": "hit", "from": "Rat", "to": "Nova", "damage": "35", "me": "Nova"}`.

`me` isn't in that line. It is there because of `keep`: Candela remembers the last value of such a group and adds it to
the lines that follow. If Candela starts while you play, it looks for these values in what the file already has, but
events of that time don't fire. A group can't be called `line` or `pattern`.

## Type `script`

Candela starts a program of yours and reads what it prints. Use this type when no other one works. How to write the
program is on [a page of its own](script-adapters.md).

```json adapter
{
  "id": "my_game", "type": "script",
  "command": ["python3", "my_game.py"],
  "signals": [ { "name": "heat", "description": "Reactor heat" } ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `command` | list of texts | needed | The program and what is passed to it, up to 256 texts. No shell reads it |
| `cwd` | text | the `adapters` folder | The folder it runs in |
| `env` | names and values | none | Environment variables to add. Values are texts, numbers or yes/no |

On Windows, a script doesn't run while Candela has administrator rights, because the script would get them too. Many
people run Candela like that, so use another type if you want to share the adapter.

## Signals

Each entry follows one number, and there can be up to 512 of them.

```json signal
{ "name": "health", "path": "/player/health", "scale": 0.01, "description": "Health", "range": [0, 1] }
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `name` | text | needed | 1 to 64 letters, digits, `_`, `-` or `.` |
| `path` | pointer | needed | Where the number is. Only `script` and `udp_json` may leave it out, for a signal the program sends by name |
| `scale` | number | `1` | The number is multiplied by this … |
| `offset` | number | `0` | … and then this is added |
| `description` | text | none | Shown to people |
| `unit` | text | none | Such as `km/h` |
| `range` | two numbers | `[0, 1]` | The lowest and highest value you expect, after `scale` and `offset`. They must differ |
| `when` | object | always | Only read it while a [condition](#conditions-when) holds |

## Events

Each entry watches one value and fires when the rule in `on` is met. There can be up to 512 of them.

```json event
{ "name": "low_health", "path": "/player/health", "on": "below", "threshold": 30, "cooldown_ms": 5000 }
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `name` | text | needed | As for signals. Candela guesses a look from it: see [the tutorial](adapter-tutorial.md#9-choose-the-lights) |
| `path` | pointer | needed | The value to watch. Only `script` and `udp_json` may leave it out |
| `on` | text | needed with `path` | The rule, see below |
| `threshold` | number | none | The line for `above` and `below`; needed there |
| `pattern` | text | none | The regular expression for `match`; needed there. At most 1000 characters |
| `cooldown_ms` | number | `0` | Ignore repeats for this long. Up to 86,400,000 |
| `value` | pointer | none | Only for `match`: a number to use as the event's value |
| `scale` | number | `1` | The event's value is multiplied by this |
| `description` | text | none | Shown to people, as the event's title. Write what happened: "You got a kill" |
| `when` | object | always | Only look while a [condition](#conditions-when) holds |
| `key` | pointer | none | When the value there changes, start over with a new starting point. For counters that begin again each round |
| `meaning` | text | guessed | What it means for the lights, so that the suggested looks fit: `win`, `good`, `level`, `hit`, `hurt`, `hurt_value` (the value says how much), `low_health`, `warn`, `fire`, `death`, `loss`, `start`, `end` or `other`. Without it, Candela guesses from the name |

| `on` | Fires when | The event's value |
|---|---|---|
| `increase` | the number goes up | by how much |
| `decrease` | the number goes down | by how much, as a positive number |
| `above` | the number crosses `threshold` upwards | the number |
| `below` | the number crosses `threshold` downwards | the number |
| `change` | the value is a different one, of any kind | the number, if it is one |
| `match` | the text starts to fit `pattern` | the number at `value`, if there is one. The event also carries the text |

The first document is only the starting point and doesn't fire anything, so you can start Candela in the middle of a
match. The exception is `match` with [records](#states-and-records).

## Conditions: `when`

A signal or event with `when` only looks at documents for which the condition is true. When the condition becomes true
again, the event begins with a new starting point.

```json event
{ "name": "kill", "path": "/player/kills", "on": "increase",
  "when": { "path": "/player/id", "equals_path": "/me/id" } }
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `path` | pointer | needed | The value to test |
| `equals` | anything | none | It must be exactly this |
| `equals_path` | pointer | none | It must be the same as the value there |
| `matches` | text | none | It must fit this regular expression |
| `not` | yes/no | `false` | Turn the answer round |

You can only use one of `equals`, `equals_path` and `matches`. Without any of them, the value just has to be there and
not 0, false or empty. The condition in the example keeps the kills of a teammate you're watching from counting as
yours.

## Reshaping a document

Before Candela reads the signals and events, it applies `decode`, `select` and `divide`, in this order. Each can have up
to 16 entries.

### `decode`

Some games put JSON inside a text: `{"Event": "UpdateState", "Data": "{\"Speed\": 90}"}`. With `"decode": "/Data"` (or a
list of pointers), Candela reads that text as JSON and `/Data/Speed` works. A text that isn't JSON stays a text.

### `select`

With `select` you take one element out of a list and give it a name, for example to find out which of ten players is
you:

```json adapter
{
  "id": "my_game", "type": "http_poll", "url": "http://127.0.0.1:8123/state",
  "select": [
    { "as": "me", "from": "/players", "where": { "path": "/id", "equals_path": "/active_player" } }
  ],
  "signals": [ { "name": "health", "path": "/me/health" } ]
}
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `as` | text | needed | The new name |
| `from` | pointer | needed | The list |
| `where` | object | needed | Which element |
| `last` | yes/no | `false` | Take the last that fits, not the first |

`where`:

| Field | Type | Default | What it does |
|---|---|---|---|
| `path` | pointer | needed | A value **inside each element** |
| `equals` | anything | none | It must be exactly this |
| `equals_path` | pointer | none | It must be the same as the value there **in the whole document** |
| `not` | yes/no | `false` | Turn the answer round |

Without `equals` and `equals_path`, the value just has to be there and not 0, false or empty. If there's no value at
`equals_path`, nothing is picked.

### `divide`

With `divide` you turn a value and its maximum into a number from 0 to 1.

```json divide
{ "as": "revs", "value": "/car/rpm", "by": "/car/max_rpm" }
```

| Field | Type | Default | What it does |
|---|---|---|---|
| `as` | text | needed | The result's name: here `/revs` |
| `value` | pointer | needed | What is divided |
| `by` | pointer | needed | What it is divided by |

If one of the two values is missing or the one at `by` is 0, there is no result.

## States and records

With `http_poll`, `http_push`, `udp_json`, `shared_memory`, `pipboy`, `script`, and `udp_binary` with a `layout`, the documents tell you again and
again how things are at the moment. We call these states. With states, `match` fires once when the text starts to fit.
An event with `above`, `below` or `match` also gives you a signal of the same name, which is 1 while the rule is met and
0 otherwise. The program uses that signal for looks such as **Red while it lasts, steady**. You don't get it if two
events have the same name or a signal already uses that name.

With `file`, `tcp_json`, and `udp_binary` with `packets`, the documents tell you what happened, one thing after another.
Those are records, and they work a bit differently:

- `match` fires for every record that fits, so two kills in a row are two events.
- `when` picks the records a rule looks at.
- `in_match`, `detail` and `key` only change if a record has them.
- `increase`, `above` and the others compare with the last record that had the value.
- `above`, `below` and `match` don't give you a signal.

## Limits

| What | Limit |
|---|---|
| The file | 1 MiB |
| Signals, events | 512 each |
| Regular expressions | 64 per adapter |
| One line, message or `decode` text | 1 MiB |
| Shared memory | the first 1 MiB of each piece |
| Signals a script or `udp_json` sender names itself, beyond those in the file | 512 |
| Events in one go | 256; the rest is dropped, with a line in the log |

How quickly a light can follow depends on the type. `http_poll` and `shared_memory` look as often as you say in `interval_ms`. While data
comes in, Candela looks at a `file` 10 times a second and at all other types 20 times a second.
