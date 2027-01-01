# Connect a game

To make your lights react to a game, for example to your health, a goal or the rev limiter, you need an adapter. That's
a JSON file that says where the game publishes its data and which parts of it matter. This page explains what adapters
do and where to find a game's data. The [tutorial](adapter-tutorial.md) makes one from start to finish.

Some games already light up keyboards from Razer, Corsair, Logitech or Alienware by themselves. Candela can show those
colours on all your devices without an adapter, as described in [Lighting from games](lighting-from-games.md).

## What an adapter does

```text
the game  →  adapter  →  signals (numbers that change)      →  gauges, meters, the on-screen display
                      →  events  (moments that happen once)  →  flashes, pulses, sweeps
```

You write the file in the program or in your own editor. Candela itself doesn't have to be changed for it.

Candela comes with finished adapters for some games, which are called templates. When you click **Add** on a game's
tile, you get your own copy of its template. War Thunder (`wt`) is built in and written in Rust,
because an adapter file isn't enough for it. Its code is in `crates/candela-games/src/wt/`.

## Find the game's data

Candela only uses what a game gives out itself, through an official interface, a log or a mod you installed. It never
opens the game to read its memory and never injects anything, because that gets players banned. We don't accept adapters
that work that way. Memory a game shares with other programs on purpose is fine.

Search for the name of your game together with "telemetry", "API", "UDP", "game state integration", "log file" or
"stream overlay". The instructions of streaming tools and simulator dashboards help too, because those programs need the
same data.

| The game … | Type | Look at this template |
|---|---|---|
| has a small web server on your PC, or a tool adds one | [`http_poll`](adapter-reference.md#type-http_poll) | Euro Truck Simulator 2, American Truck Simulator |
| can send its state to an address ("game state integration") | [`http_push`](adapter-reference.md#type-http_push) | Counter-Strike 2, Dota 2 |
| sends UDP with a table of byte positions ("Data Out", "UDP telemetry") | [`udp_binary`](adapter-reference.md#type-udp_binary) | Forza Horizon 5 and 6, Forza Motorsport, F1 25, BeamNG.drive, Wreckfest 2, EA SPORTS WRC, DiRT Rally 2.0, Live for Speed |
| shares its values in memory for dashboards or voice chat ("shared memory", "MumbleLink") | [`shared_memory`](adapter-reference.md#type-shared_memory) | RaceRoom, Automobilista 2, Assetto Corsa, Guild Wars 2 |
| runs Lua or other scripts that can open a socket | [`udp_json`](adapter-reference.md#type-udp_json) | DCS World |
| has a data stream on a TCP port | [`tcp_json`](adapter-reference.md#type-tcp_json) | Rocket League |
| writes a log while you play | [`file`](adapter-reference.md#type-file) | Elite Dangerous, and with [`patterns`](adapter-reference.md#patterns) EVE Online, Star Wars: The Old Republic, Path of Exile |
| only has a mod loader | [`file`](adapter-reference.md#type-file), written by the mod | Voices of the Void |
| does something else | [`script`](adapter-reference.md#type-script) | Elite Dangerous (Python script) |

Fallout 4 has a type of its own, [`pipboy`](adapter-reference.md#type-pipboy).

If more than one row fits your game, take the one further up. A `script` needs an extra program, and on Windows it
doesn't run while Candela has administrator rights.

Be careful with competitive online games, where even a mod loader the game allows can upset the anti-cheat. If you know
of a problem, mention it in the adapter's description.

When your adapter works, play with it for an evening and watch what `candela events` prints. After that you can [share
it](sharing-an-adapter.md) or offer it to us as a template.

## In the code

The code for games is in `crates/candela-games`:

| Where | What |
|---|---|
| `def.rs`, `binary.rs`, `prepare.rs` | Read and check an adapter file |
| `sources/` | How the data comes in, one file for each type |
| `rules.rs` | Turns documents into signals and events. It doesn't read or send anything itself, so it's easy to test |
| `core.rs` | What all types share: whether the game runs, the line format of scripts, limits |
| `templates.rs`, `templates/` | The templates |
| `push.rs`, `tokens.rs` | Inboxes and tokens for `http_push` |
| `wt/` | The built-in game, War Thunder |
| `pipboy.rs` | The messages of Fallout 4's Pip-Boy app |
| `chroma/`, `corsair/` | Lighting that comes from games |

The looks that the program suggests for a new event come from `web/js/lib/game-library.js`: a table for each built-in
game, else the event's own `meaning`, else `meaning()`, which guesses from the event's name what happened.
