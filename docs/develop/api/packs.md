# Packs

A pack (`.candela-pack`) is one file to send to somebody. It holds screen layouts with the pictures they draw, lighting
looks, and games' effects and reactions with animations and areas. All routes on this page but the last are for this PC
only (403 from other computers).

## The file

A pack is a zip archive of at most 64 MB:

- `pack.json`:

  ```json
  { "kind": "candela-pack", "format": 1, "candela": "0.2.0", "name": "Hills at dusk", "author": "Joe",
    "screens": [{ "name": "Hills", "suits": "square", "size": [480, 480], "layout": { "elements": [] } }],
    "looks": [{ "name": "Evening", "scene": { "layers": [], "reactions": [] } }],
    "pictures": [{ "id": "bb42ff7dd9097627", "name": "Hills" }] }
  ```

  A pack has at most 16 screens, 16 looks and 64 pictures. `size` is the size of the screen the layout was made on. A
  `format` this version doesn't know is refused.

  Next to them it may hold games, animations and areas (see [Animations and game effects](animations.md)):

  ```json
  { "kind": "candela-pack", "format": 2, "candela": "0.3.1", "name": "Far Cry", "author": "Joe",
    "games": [{ "name": "Far Cry 6", "game": "icue_farcry6", "effects": [], "reactions": [] }],
    "animations": [{ "name": "Level up", "animation": { "duration_ms": 1600, "tracks": [{ "motion": "rise" }] } }],
    "areas": [{ "name": "WASD", "area": [{ "keys": ["KeyW", "KeyA", "KeyS", "KeyD"] }] }] }
  ```

  At most 16 games, 64 animations and 64 areas. A game has its id in `game` and at least one game effect or reaction,
  checked as a scene would check them. A pack with any of these says `"format": 2`, so versions before them refuse it
  in words. One without them stays `1`.
- `pictures/<id>.png`, `.jpg` or `.gif`: every picture a layout draws, except the cover of the song playing.
- `signature.json`: the [signature](#the-signature).

What belongs to one PC stays out of the file. A value that follows one exact sensor goes out under its common name
(`gpu.temp`) where that sensor alone gives it. Otherwise it keeps its name only when the name says nothing but where the
chip sits (`sensor:nvml/pci-1-0-0/hotspot`). If the name could hold a serial number, a UUID or a network adapter's id,
it becomes `sensor:own/<what it measures>`.

The web interface takes devices, monitors, microphones and sensors out of looks, games, animations and areas, both on
the way out and on the way in.

## The signature

Each PC has a key of its own (Ed25519). It is made with the first export and kept in the settings (`pack_key`, never
answered by the API). `signature.json` has the public key (`by`) and the signature (`signature`) of the text below. The
text starts with the pack's format and has a line for each other file, sorted by name:

```text
candela-pack 1
<SHA-256> <length> <name>
```

If a file was changed, added, removed or renamed, the signature no longer fits and the pack can't be added. The same
goes for a signed pack with a file of any other name than those above.

Nobody vouches for a key. Somebody can change a pack and sign it as their own, or leave the signature out. That's why
Candela remembers who signed the packs you added (`pack_makers`, the last 64) and says when an author's name comes with
another key. The code (`7F3A-91C2-04BE-11D0`) is a short form of the key, for two people to compare.

When a [setup file](settings.md) from elsewhere is imported, this PC keeps its own `pack_key` and `pack_makers`. A
backup made here brings them back.

## Making one

`POST /api/packs/export` with
`{"name", "author", "screens": [{"name", "suits", "size", "layout"}], "looks": [{"name", "scene"}]}` answers with the
file. It also takes `games`, `animations` and `areas`, as in the file. `author`, `size` and the lists can be left out.
The header `x-candela-signature` has the code of the key.

The answer is 400 without a name, with nothing in the pack, with more than it may hold, with a layout, scene, game,
animation or area that isn't valid, or when the pictures don't fit.

A value a screen or look follows goes out under its common name (`gpu.temp`) when one sensor alone gives that name
here; another sensor of this PC comes with an empty place, to be chosen on the other PC. `GET /api/packs/common_names`
answers `{"names": {"<sensor id>": "gpu.temp"}}`, so that the web interface treats looks, in a pack and in a look file,
as the service treats screens.

## Opening one

`POST /api/packs/read` with the pack as the body says what it holds and changes nothing:

```json
{ "name": "Hills at dusk", "author": "Joe", "candela": "0.2.0", "bytes": 14611, "pictures": 1,
  "screens": [{ "name": "Hills", "suits": "square", "picture": "data:image/jpeg;base64,…", "missing": 0 },
              { "name": "Later", "problem": "unknown element" }],
  "looks": [{ "name": "Evening", "scene": { "layers": [] } }],
  "games": [{ "name": "Far Cry 6", "game": "icue_farcry6", "problem": "the game “Far Cry 6”: …" }],
  "animations": [], "areas": [],
  "signature": { "is": "new", "author": "Joe", "code": "7F3A-91C2-04BE-11D0" } }
```

- `picture`: how the screen looks on this PC, at most 480 pixels on the long side. The pictures of one screen may take
  256 MB decoded, and those of the whole pack 768 MB. What goes beyond that isn't drawn.
- `missing`: how many of the screen's values this PC doesn't have.
- `problem`: why this version can't use a screen, look, game, animation or area. A game keeps its `game`. What this
  version can use comes as it is in the pack.
- `signature.is` is one of these:
  - `own`: the pack was exported on this PC.
  - `known`: you added a pack with this key before. `author` is the author that one had.
  - `renamed`: the same, but that one had another author, named in `author`.
  - `other`: you added a pack by an author of this name before, with another key.
  - `new`: neither is known.
  - `changed`: the signature doesn't fit.
  - `none`: the pack has no signature.

`POST /api/packs/add?screens=0,2` with the pack again adds the screens at those places in it to the user's own layouts
and keeps their pictures, all of them or none. The answer `{"screens": [{"name", "suits", "layout"}]}` has the ones that
weren't there already. A taken name gets a number ("Hills 2"). Pictures are decoded, checked and encoded again, as
[uploads](lcd-layouts.md#pictures-for-dashboards) are.

Without `screens` the route only remembers who signed the pack, because the web interface adds the rest itself: looks
with `PUT /api/lighting/library`, games into profiles, and animations and areas with `PUT /api/lighting/animations`. The answer is 400 for a pack that was changed and 409 when there is no room.

## A layout as a picture

`POST /api/lcd/layout/picture` with `{"layout", "suits", "size"}` answers with a JPEG of the layout as that kind of
screen would show it now. It has at most 480 pixels on the long side. Values this PC doesn't have show an example.
