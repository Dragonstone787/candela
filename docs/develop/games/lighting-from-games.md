# Lighting from games

Many games control keyboards and mice themselves, through the software of Razer, Corsair, Logitech, SteelSeries, ASUS or
Alienware. Candela can stand in for that software. The game then thinks it's talking to the maker's program, and its colours show up
on all your devices.

This page is for people who work on that code. If you want your lights to react to a game, you need an
[adapter](overview.md) and no code.

> All but Razer's is experimental. We tried it with the makers' SDK files or a test program, not with real games.

## How the games reach Candela

| | How | What gets installed | Code |
|---|---|---|---|
| Razer Chroma, library | Candela's `RzChromaSDK64.dll` or `RzChromaSDK.dll` | The library, in Windows' system folders | `crates/candela-chroma` |
| Razer Chroma, REST | `http://localhost:54235/razer/chromasdk` | Nothing | `candela-games/src/chroma/rest.rs` |
| Corsair iCUE | iCUE's named pipes. The game brings Corsair's own library | Nothing | `candela-games/src/corsair/` |
| Logitech G | Candela's library, which games find through the registry | The library and a registry entry | `crates/candela-logiled` |
| SteelSeries GameSense | A web server, whose address is in a file that games read | Only that file | `candela-games/src/gamesense/` |
| ASUS Aura | A web server on port 27339 | Nothing | `candela-games/src/aura/` |
| Alienware LightFX | Candela's `LightFX.dll` | The library | `crates/candela-lightfx` |

```mermaid
flowchart LR
  G1[Game] -->|loads| L[Candela's library] -->|UDP 47235| R[receiver]
  G2[Game or app] -->|HTTP 54235| REST[REST server]
  G3[Game with Corsair's library] -->|named pipes| P[Corsair server]
  G4[Game] -->|HTTP| W[SteelSeries' or ASUS' server]
  R --> C[who is in charge]
  REST --> C
  P --> C
  W --> C
  C --> M[colours on your devices]
```

## If you change this code

The libraries run inside the game, so if one crashes, the game crashes too. Keep them small. They have no settings, open
no files and never wait, and all they do is turn each call into a UDP message to `127.0.0.1:47235`.

The format of these messages is described at the top of `candela-games/src/chroma/wire.rs`. The library and the service
can have different versions, so you can add to the format but not change what's already there.

Candela only installs, replaces and removes its own files. It can tell them apart from a maker's files, which it leaves
alone.

Don't copy code from the makers. What our libraries answer comes from public headers and our own descriptions.

The web servers only answer programs on this PC. They refuse web pages (requests with an `Origin` header) and other host
names.

## Games that only say what happens

Corsair has a second library, the game state SDK, and most of the games on Corsair's own list use it, Far Cry 6 among
them. It talks over the same pipes, but sends only names. A **state** such as `FC6_TimeNight` holds until the game ends
it, an **event** such as `FC6_Spotted` is over by itself. iCUE has an effect file for each name.

We don't use those files, and please don't open them for a change here either. `corsair/looks.rs` takes a name apart into
words, finds the first one it knows in its table and gets a motion, four colours and a rank from it. A colour in the name
replaces the table's, so `SDKL_PulseRed` is a red pulse. A game we've never seen lights up too if its names are clear.

Many names aren't. Nobody can guess the colours of `FRFR_World03` from its words, so `corsair/own.rs` lists about 290 names
with their motion, speed, colours and rank, nearly all of them from one game only. A name in that list skips the word
table. The list has to stay sorted by name.

The colours and times are near to what iCUE 4.33 sends to a keyboard, to strips and to fans for the same names. The
looks themselves are Candela's own drawing.

`corsair/stage.rs` keeps the states and events that count and draws them over each other. The rank decides what is on
top: time of day, place, weather, signs, alerts, injuries, death, victory or defeat, menus. A state without a known word
shows nothing, an event a soft pulse.

SteelSeries' and ASUS' games use the same looks. `signs.rs` adds other words for the same thing (`frag` for `kill`,
`burning` for `fire`), and Razer's library goes through it too when a game names an event and never sends a colour.

The log lists every name a game sends through Corsair's library, once. To add a word, put it into `WORDS`, above the words that should lose
against it, and run `cargo test -p candela-games corsair`. One of the tests makes sure that no look flashes a whole
device faster than three times a second. Please keep it that way, because fast flashes can cause seizures.

## SteelSeries and ASUS

Both makers let games post JSON to a web server on the PC, and both have published how. `gamesense/mod.rs` and
`aura/mod.rs` answer the requests, `candela-daemon/src/chroma/local.rs` has the server around them.

A SteelSeries game finds the server through `%PROGRAMDATA%\SteelSeries\SteelSeries Engine 3\coreProps.json`. SteelSeries
GG writes the same file, so Candela writes it only while GG isn't running and removes it when you turn the source off.
ASUS' port never changes. While the maker's own software runs, Candela stays out of the way and looks again every
10 seconds.

SteelSeries' events have a value and usually handlers, which say which keys or zones take which colour at which value:
`gamesense/handlers.rs` works that out, `gamesense/zones.rs` knows where the zones are. An event without handlers gets a
bar or a look from `gamesense/own.rs`, by its name or the number of its icon. Handlers for screens and vibration are
accepted and ignored. So are handlers written in SteelSeries' Lisp, because Candela never runs code that a game sends.

An ASUS game sends colours, or names. It may also register events of its own, each with the path of a GIF. Candela reads
that file, if it's on a local drive, and plays it on the lights. A second file whose name starts with `1Zone_` is for
everything that isn't a keyboard.

Where a game lights only some keys, the user's own lighting stays on the others. A `ChromaGrid` has a cover for each cell
for that.

## Games of their own

What these games say also goes to `candela-games/src/maker_games/`, the register. Each game becomes a game of its own
(`icue_farcry6`, `steelseries_<game>`, `aura_<program>`), and each name an event, a state or a value on the bus
(`icue_farcry6.fc6_spotted`). The API is in [Games and events](../api/games.md#games-that-light-through-a-makers-program).

- The three servers tell the register what they hear (`MakerGames::hear` with a `Said`) and when a game goes
  (`leave`). They never wait for it: the register only keeps what it heard, under its lock.
- `candela-daemon/src/chroma/makers.rs` runs a thread of its own. It wakes when something was heard, at the latest
  every second, and puts what waits onto the bus (`sync`), lists the games in `state.games` with the kind `maker`, and
  writes `maker-games.json`, for something new at most every 30 seconds and for counts every 10 minutes. So every page and command that walks over the games sees these
  too.
- `maker_games/known.rs` lists the games with Corsair's game state SDK that `corsair/own.rs` has names for, with their
  titles and Steam apps as the Steam store gives them, and the marks their names start with. A game we haven't looked
  up gets no Steam app rather than a guess.
- `maker_games/words.rs` checks everything a game sends before it's kept or logged: control characters out, at most 64
  bytes for a name and 48 for a game, and ids of small letters, digits and `_`.
- `view.rs` answers the API, with each name's look as an `Animation` (`Look::animation()` for Corsair's names,
  `gamesense::animation_of` and `aura::animation_of` for the others' bars and presets).

When the scene changes, the thread asks `candela_core::game::names_taken` which names the profile's reactions and game
effects name exactly, and hands them to the register (`MakerGames::take_over`). The register shares them as `Taken`
with the hub and the servers, and each game's `Stage` gets a `Skip` that leaves those names out of what it draws and of
whether it lights anything. A taken surrounding, or any switched-on rule drawn beneath the games (`under`, what
`Engine::draws_under` says), makes the stage draw as `draw_over` does, so the lights it has nothing for stay as they
are. SteelSeries' bars and ASUS' health bar and films go by the same `Skip`.
The hub keys its kept frame on how often the taken names changed, so a change shows at once.

`--demo` has two of these games, as if they had run: Far Cry 6 with a few of its names, and a made-up racing game that
told SteelSeries GG its health and boost.

## Which game's colours you see

You see the colours of the game whose window is in front. If that window sends no lighting, you see the game that last
sent some. If one game uses several SDKs, the order in the **Game lighting** menu decides, but an SDK that only shows
black for a few seconds makes room for the next one. When the game stops sending, your own lighting fades back in.

Each key takes the colour of the same key in Razer's grid of 6 × 22. Mice, headsets and mousepads have grids of their
own, and all other devices show the game's main colour. For the games that only say what happens there is more to show:
each fan, strip and memory module gets a small picture of 8 × 8 cells (`ChromaFrame::rest`), with the sky at the top and
the ground at the bottom. LEDs in a line show it from corner to corner. Signs that only point at keys stay off there.

## Try it without a game

On the **Games** page, open **Game lighting**, then **Apps, libraries and test…**, and click **Show the test pattern**.
For 8 seconds you get a rainbow on the keyboard with W, A, S and D in white.

If Razer Chroma is turned on, you can also talk to the REST server yourself:

```sh
curl -X POST http://localhost:54235/razer/chromasdk -H "Content-Type: application/json" \
     -d '{"title": "My test", "description": "x", "author": {"name": "me", "contact": "x"}, "device_supported": ["keyboard"], "category": "application"}'
# answers {"sessionid": …, "uri": "http://localhost:PORT/chromasdk"}
curl -X PUT http://localhost:PORT/chromasdk/keyboard -H "Content-Type: application/json" \
     -d '{"effect": "CHROMA_STATIC", "param": {"color": 255}}'
```

The colour is `0xBBGGRR`, so 255 is red. A session ends when it sends nothing for 15 seconds.

ASUS' server is as easy to ask, on Linux too, with **ASUS Aura** turned on:

```sh
curl http://127.0.0.1:27339/AuraSDK/Event -H "Content-Type: application/json" -d '{"event": "Scene_snow"}'
curl -X DELETE http://127.0.0.1:27339/AuraSDK
```

`cargo test -p candela-chroma -p candela-games` tests the libraries' calls with fake messages on every system. To build
the libraries themselves you need the [Windows target](../building.md#windows-from-linux).

## What doesn't work

- Corsair's SDK version 4 (`iCUESDK`), and in the game state SDK the requests for single keys and progress bars, whose
  messages we don't know.
- Games with Razer's helper library that checks for Razer's signature, and games with Logitech's loader built in.
  Candela shows no lighting from either.
- Razer's newest SDK, which names events and leaves the colours to Razer's software. It loads a library only if Razer has
  signed it, and we don't work around that.
- MSI Ambient Link. We found no description of how games reach it.
