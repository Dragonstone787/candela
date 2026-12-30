# Lighting from games

Many games control keyboards and mice themselves, through a library from Razer, Corsair, Logitech or Alienware. Candela
can stand in for the maker's software. The game then thinks it's talking to the maker's program, and its colours show up
on all your devices.

This page is for people who work on that code. If you want your lights to react to a game, you need an
[adapter](overview.md) and no code.

> Corsair, Logitech and Alienware lighting is experimental. We tried it with the makers' SDK files or a test program, not
> with real games.

## How the games reach Candela

| | How | What gets installed | Code |
|---|---|---|---|
| Razer Chroma, library | Candela's `RzChromaSDK64.dll` or `RzChromaSDK.dll` | The library, in Windows' system folders | `crates/candela-chroma` |
| Razer Chroma, REST | `http://localhost:54235/razer/chromasdk` | Nothing | `candela-games/src/chroma/rest.rs` |
| Corsair iCUE | iCUE's named pipes. The game brings Corsair's own library | Nothing | `candela-games/src/corsair/` |
| Logitech G | Candela's library, which games find through the registry | The library and a registry entry | `crates/candela-logiled` |
| Alienware LightFX | Candela's `LightFX.dll` | The library | `crates/candela-lightfx` |

```mermaid
flowchart LR
  G1[Game] -->|loads| L[Candela's library] -->|UDP 47235| R[receiver]
  G2[Game or app] -->|HTTP 54235| REST[REST server]
  G3[Game with Corsair's library] -->|named pipes| P[Corsair server]
  R --> C[who is in charge]
  REST --> C
  P --> C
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

The REST server only answers programs on this PC. It refuses web pages (requests with an `Origin` header) and other host
names.

## Which game's colours you see

You see the colours of the game whose window is in front. If that window sends no lighting, you see the game that last
sent some. If one game uses several SDKs, the order in the **Game lighting** menu decides, but an SDK that only shows
black for a few seconds makes room for the next one. When the game stops sending, your own lighting fades back in.

Each key takes the colour of the same key in Razer's grid of 6 × 22. Mice, headsets and mousepads have grids of their
own, and all other devices show the game's main colour.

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

`cargo test -p candela-chroma -p candela-games` tests the libraries' calls with fake messages on every system. To build
the libraries themselves you need the [Windows target](../building.md#windows-from-linux).

## What doesn't work

- Corsair's SDK version 4 (`iCUESDK`) and its "game state" SDK, with which games only say what happens and leave the
  colours to iCUE.
- Games with Razer's helper library that checks for Razer's signature, and games with Logitech's loader built in.
  Candela shows no lighting from either.
- SteelSeries GameSense.
