# Animations and game effects

An animation is a short piece of lighting made of tracks. Each track is a motion (a wave, a ring, a heartbeat, rain …)
drawn over the lights, or over part of them. Animations play as [reactions](scene.md) to events and in game effects,
which show them from a game's values: red pulses while health is low, a bar of fuel, a ring for each kill in a streak.

The web interface draws animations itself for its previews, with `web/js/lib/animation.js`, the same drawing as the
service's. `web/test/fixtures/animation.json`, written by a test of the service, keeps the two within 2 of 255 of each
other.

## An animation

```json
{ "duration_ms": 1200, "pause_ms": 0, "tracks": [
  { "motion": "still", "colors": ["#280000"] },
  { "motion": "heartbeat", "colors": ["#ff0000"] } ] }
```

- `duration_ms`, 100 to 20000: one round.
- `pause_ms`, 0 to 10000: the rest between two rounds when it repeats.
- `tracks`, 1 to 8, drawn from the first (at the bottom) to the last.

A track:

| Field | Default | Meaning |
|---|---|---|
| `motion` | needed | one of the [motions](#motions) |
| `colors` | the motion's | 1 to 8 colours |
| `area` | everything | the lights it draws on, see [Areas](#areas) |
| `fit` | `"device"` | `device`: every device shows the whole picture. `area`: the picture is stretched over the part of each device the area takes. `canvas`: one picture across the whole desk, as Lighting's canvas has it |
| `start_ms`, `length_ms` | 0, to the end | when it shows within a round |
| `runs` | 1 | how often the motion runs within `length_ms`, 0.1 to 50 |
| `fade_in_ms`, `fade_out_ms` | 0, 0 | within its time |
| `angle` | 0 | degrees: 0 is left to right, 90 top to bottom |
| `size` | the motion's | 0.02 to 2: how wide the band, ring or bolt is |
| `softness` | the motion's | 0 to 1: how soft its edges are |
| `origin` | `[0.5, 0.5]` | where it starts, 0 to 1 across and down |
| `opacity` | 1 | 0 to 1 |
| `blend` | `"normal"` | `normal`, `add`, `multiply`, `screen`, `lighten` or `darken` |

Some motions happen once (a flash, a ring, lightning) and repeat whole when `runs` is more than 1. The others go on and
run faster instead, at most four times their own pace. A motion that goes on doesn't jump from one round to the next: a
wave carries on where it was.

Nothing flashes more than three times a second. A run of a motion that flashes takes at least 334 ms, whatever the
animation says, and a round that starts its flashes again comes at most three times a second.

A wrong animation is refused with 400 in words, such as `track 2 (ring): the size must be 0.02 to 2, not 3`.

## Motions

`GET /api/effects` lists them under `motions`, in the order the web interface offers them, with the fields each uses
and its own values:

```json
{ "motions": [ { "id": "wave", "group": "moving", "uses": ["angle", "size", "softness"], "colors": 2,
                 "size": 0.25, "softness": 1.0, "seconds": 1.0, "goes_on": false } ] }
```

- `group`: `whole` (the same on every light: still, breathe, heartbeat, alarm …), `moving` (waves, wipes, chases,
  rainbow, rise), `shapes` (rings, bursts, a cross, claws, splatter, a health bar …), `nature` (sky, rain, snow, flames,
  water, aurora, lightning) or `texture` (grain, sparkle, confetti, matrix).
- `colors`: how many colours it has of its own. It takes up to 8.
- `seconds`: its own pace. `goes_on`: whether it goes on or happens once.

Devices without keys (fans, strips, mice, memory) show the shapes that need a keyboard, such as the cross or claws, as a
whole, with `fit` device or area. With `canvas` every light shows its own place in the picture.

## Patterns

A track of the motion `pattern` shows a picture the user drew, in frames, and can move it as a whole. The picture is in
the track's `pattern`:

```json
{ "motion": "pattern", "colors": ["#ff1744", "#ffc4d0"], "pattern": {
  "frames": [[".......", "..1.1..", ".11111.", "..111..", "...1...", "......."],
             [".11.11.", "1211111", "1111111", ".11111.", "..111..", "...1..."]],
  "order": "round", "fade": 0.35, "move": "beat", "repeat": false } }
```

| Field | Default | Meaning |
|---|---|---|
| `frames` | needed | 1 to 32 frames. A frame is a list of rows, every row of every frame as long as the first. A cell is `.` for nothing or `1` to `8` for the track's colour of that number (past the last colour, the last) |
| `order` | `"round"` | `round`: the frames in turn. `back`: in turn and back again, without showing the ends twice |
| `fade` | 0 | 0 to 1: how much of each frame's time blends into the next |
| `move` | `"none"` | `none`, `slide`, `sway`, `turn`, `grow`, `shrink`, `beat` or `breathe` |
| `repeat` | false | the picture lies next to itself over and over instead of once |

A pattern has at most 48 columns and 24 rows, and at most 12288 cells in all its frames together. A wrong one is refused
with 400, for example `track 1 (pattern): its pattern: frame 2 has 5 rows, the first 6`.

The track's own fields work as for the other motions:

- `runs`: one run shows every frame once, in equal steps. With `back` a run has as many steps as there are frames, so
  there and back takes nearly two runs.
- `size`, 1 by default: the picture covers each device (or the area, or the desk, as `fit` says). At 0.5 it covers half
  of it, round `origin`.
- `softness`, 0 by default: cells blend into their neighbours toward their edges.
- `angle`: the way `slide` and `sway` go, 0 left to right and 90 top to bottom.

The movements, each once a run:

- `slide` moves the picture across: from out of sight on one side to out of sight on the other, or with `repeat` by
  its own width (or height), so that it runs on without a seam.
- `sway` moves it to and fro along `angle`, an eighth of its width (or height) each way.
- `turn` turns it once round `origin`, clockwise.
- `grow` takes it from nothing to its size, `shrink` from its size to nothing. They start again each run, as a flash
  does.
- `beat` makes it 15 % larger and smaller. `breathe` fades it in and out.

A pattern is drawn in its cells: each light shows the cell under it. A device with few lights, such as a strip or a
mouse, shows what it stands for. Each light of a strip shows the columns between it and its neighbours, all rows mixed.
A device of up to four lights that don't make a line shows the part of the picture nearest to each. A fan's ring shows
the cells under its lights. A picture that fills its grid shows on all of them.

A pattern counts its own flashes. When a quarter of its cells or more light up at once, that is a flash, and a run
takes at least 334 ms for each one. A pattern that never flashes runs at most four times a second.

A typical pattern, a keyboard's 24 × 6 cells in two to eight frames, is 0.5 to 2 kB of JSON. The
largest possible (32 frames of 16 × 24 cells) is about 15 kB as the service writes it and 31 kB in a pack's `pack.json`,
which is written with line breaks. A `pack.json` may be 4 MiB: it holds 64 animations (a pack's most) with one such
track each, or 16 animations of eight such tracks. A request may be 2 MB, which is about 17 animations of eight such
tracks. Drawing eight pattern tracks of 32 frames over 1000 lights takes about 0.5 ms a frame on a Ryzen 9 7950X3D,
against 0.3 ms for eight waves. Working out a pattern's flashes takes about 3 ms, once, when the animation is laid out.

## Shapes with keyframes

A track of the motion `shape` shows one shape (a circle, a heart, some keys …) that changes from keyframe to keyframe:
it moves, grows, turns, changes colour or turns into another form, and Candela works out everything in between. Several
shapes at once are several tracks. The shape is in the track's `shape`, which only this motion takes:

```json
{ "motion": "shape", "colors": ["#2f7bff", "#ff2a6d"], "runs": 1,
  "shape": {
    "keyframes": [
      { "at": 0, "form": "circle", "x": 0.1, "y": 0.45, "w": 1, "h": 1 },
      { "at": 0.5, "form": "heart", "x": 0.5, "y": 0.45, "w": 5, "h": 5, "color": 2, "ease": [0.3, -0.3, 0.3, 1.3], "bend": [0, -1.5] },
      { "at": 1, "form": "keys", "keys": ["KeyW", "KeyA", "KeyS", "KeyD"], "x": 0.15, "y": 0.5, "w": 3, "h": 2, "turn": 90, "opacity": 0.6 } ],
    "edge": "whole", "cover": 0.5, "trail_ms": 200, "end": "again" } }
```

A keyframe:

| Field | Default | Meaning |
|---|---|---|
| `at` | needed | when within one run, 0 to 1. Each keyframe comes at or after the one before; 1 to 32 of them |
| `form` | needed | `circle`, `square`, `triangle`, `diamond`, `star`, `heart`, `cross`, `arrow`, `keys` or `drawing` |
| `keys` | | with `keys`: 1 to 128 key names, as in [areas](#areas). The form is the keys as they lie on a keyboard |
| `cells` | | with `drawing`: rows of `.` and `1`, as a pattern's frame, at most 48 × 24 |
| `x`, `y` | needed | its middle in the track's picture, 0 to 1 across and down; −0.5 to 1.5, so that it can come in from outside |
| `w`, `h` | needed | its width and height in keys, 0.25 to 40. A form fills them exactly: 3 × 3 is three keys wide and high |
| `turn` | 0 | degrees clockwise, −3600 to 3600, so that it can turn several times between two keyframes |
| `line` | 0 | 0 filled, else an outline that many keys thick (up to 20), inwards |
| `color` | 1 | which of the track's colours |
| `opacity` | 1 | 0 to 1 |
| `ease` | `[0.4, 0, 0.2, 1]` | how it goes on to the next keyframe: a cubic Bézier curve, x 0 to 1 and y −1 to 2, or `"hold"` (it stays, then jumps) or `"bounce"` |
| `bend` | `[0, 0]` | how far the middle of the way to the next keyframe is pulled aside, in keys, across and down |

Between two keyframes the place, size, turn, line and opacity follow the curve. Where the curve goes above 1 or below 0
the shape swings over in place, size and turn, never in colour, opacity or form. Colours mix in linear light. Any form
turns into any other: the two are blended by their distance to the edge, so a circle becomes a heart without a jump.

The shape as a whole:

| Field | Default | Meaning |
|---|---|---|
| `edge` | `"whole"` | `whole`: a light is fully on or off. `soft`: it is as bright as the shape's edge over it, `softness` (the track's) keys wide |
| `cover` | 0.5 | with `whole`: how much of a key the shape must cover to light it, 0.2 to 0.8 |
| `trail_ms` | 0 | 0 to 3000: what the shape leaves behind goes dark over this long, in the colour it had there |
| `end` | `"again"` | `again`: after the last keyframe it stays until the run ends, then starts over. `round`: after the last keyframe it goes on into the first, so a loop has no jump. `back`: there and back within one run |

With `whole` a key counts as a rectangle of its real width (the space bar 6.25 keys, a Shift key 2.25 …), from its
name's standard place, or from its neighbours when it has none. A light without a key counts as one key's square, or as
its share of the device. A key is on when the shape covers at least `cover` of it. A shape of about one key or less
(up to 1.3 keys of area), or one that covers no key enough, lights exactly one key: the one it lies on most, in a gap the
nearest. So a point never vanishes and never lights two keys, and it steps from key to key as it moves. Further than a
key away from every light it lights nothing. The trail is the only thing that isn't fully on or off. The service and the
website decide every key the same way; `web/test/fixtures/shape.json`, written by a test of the service, holds them to it.

One key as a measure: on a keyboard, the distance between two letter keys. In a picture without a keyboard (a fan, a
strip, or `fit: canvas` on a desk without one), the picture's height divided by 6.25; for a single row of lights, the
distance between two of them. A fan or a strip shows the shape while it passes over its share of the picture.

`runs` says how many runs fit in `length_ms`. A shape counts its own flashes, once when the animation is laid out, from
moments over a run with the trail: a run takes at least 334 ms for each time a quarter of the picture or more lights up at
once.

A wrong shape is refused with 400, for example `track 1 (shape): its shape: keyframe 2: its width in keys must be 0.25 to
40, not 50`. A shape track is typically 0.3 to 1.5 kB of JSON; the largest possible, 32 keyframes that are each a drawing
of 48 × 24 cells, is about 45 kB. Drawing eight shape tracks over 1000 lights takes about 0.5 ms a frame on a Ryzen 9
7950X3D, about 4 ms with a trail, against 0.1 ms for eight waves.

A frame has room for about 7 ms of game effects and reactions on that PC. The engine counts beforehand what those that
show will take, from the lights they cover, their motion and the size of their shapes. When it's too much, trails get
shorter first. If that isn't enough, the lowest ones are left out until the rest fits, and the topmost always shows. An
animation that is too much on its own goes without its lowest tracks. Fine drawings take the most, because every key and
light is near one of their edges. The service writes a line to its log when something gets shorter or is left out. The
presets stay far below the limit: the heaviest takes about a seventh of it with its trail.

## Areas

An area is a list of 1 to 16 parts. A light belongs to it when it is in any of them. Within a part, everything given
must hold:

```json
[ { "keys": ["KeyW", "KeyA", "KeyS", "KeyD"] }, { "kinds": ["fan", "cooler"] },
  { "devices": ["asus-mouse:0b05:1"], "leds": [[0, 3]] }, { "kinds": ["keyboard"], "box": [0, 0, 0.5, 1] } ]
```

- `keys`: places on a keyboard (`KeyW`, `Space`, `F1`, named as a browser's `KeyboardEvent.code` names them). They fit
  every keyboard.
- `kinds`: device kinds as the [devices](devices.md) list has them (`keyboard`, `mouse`, `fan`, `led_strip` …).
- `devices`: device ids. `leds`: `[first, last]` pairs as in a layer's `leds`, only with exactly one device.
- `box`: `[left, top, right, bottom]` of each device, 0 to 1, in the device's own space.
- An empty part (`{}`) is everything.

## As a reaction

A reaction of the type `animation` plays one when its event comes (see [Scene](scene.md)):

```json
{ "event": "wt.kill", "effect": { "type": "animation", "duration_ms": 900, "tracks": [
  { "motion": "ring", "colors": ["#ffe070", "#ffa000"] } ] } }
```

- With `hold` it repeats, with its pause, while the state lasts, and fades out over 350 ms at the end. A state that ends
  within the first round lets that round play out.
- `scale_by_value` and `devices` work as for the other reactions.
- `under: true` draws it beneath what a game lights itself (see [Games that light the devices](game-lighting.md)), in
  place of over it.

## Game effects

A scene has `game_effects`, at most 64, later ones drawn over earlier ones. They are drawn over the layers and a game's
own lighting, and beneath the reactions. With `under: true` they go beneath the game's own lighting too. A device with
"Game effects" switched off shows none, as with reactions.

```json
{ "id": "k3f9", "name": "Low health", "enabled": true, "game": "cs2",
  "when": { "type": "value", "signal": "cs2.health" },
  "levels": [ { "from": 0, "animation": { "duration_ms": 1200, "tracks": [{ "motion": "heartbeat" }] } },
              { "from": 25, "animation": { "duration_ms": 2000, "tracks": [{ "motion": "breathe" }] }, "opacity": 0.6 },
              { "from": 60 } ],
  "margin": 2, "blend": false, "bar": null, "only": null, "under": false }
```

`when` says what the levels are over:

- `{"type": "value", "signal", "of"}`: the signal's value now. With `of` (another signal) it is `signal / of * 100`,
  and nothing while `of` is 0.
- `{"type": "change", "signal", "way", "within_ms"}`: by how much the value went `up`, `down` or either way (`any`)
  within that time (default 1000 ms, at most 600000).
- `{"type": "event", "event", "count_ms"}`: without `count_ms`, the event's value (1 when it has none). With it, how
  often the event came within that time, this one included, as for a kill streak.

`levels`, 1 to 16 with `from` going up: a level counts from its `from` up to the next one's. Below the first level
nothing shows, and a level without `animation` shows nothing either. `opacity` is 0 to 1. For a value:

- `play`: `while` (the default) repeats the animation while the value is in the level. `once` plays it when the value
  gets there.
- `entered`, for `once`: `any` (the default), `rising` or `falling`.

A change or an event always plays once. If a higher level is reached within the same change, that one starts.

- `margin`: how far the value must go back over a border before the level changes back. Going up to a higher level
  happens at once.
- `blend` (a value, `while`): between two levels' `from` the two pictures are mixed by where the value is.
- `bar` (a value, `while`): `{"from": 0, "to": 100, "angle": 0, "fit": "area", "whole": false}` shows only the lights up
  to the value, along `angle`. Each light stands for a value and shows the level that value is in, so a health bar can
  be red at its low end and green at its high end. With `whole` all of them show the level of the value now. The last
  light dims in and out.
- `only`: `{"match": "all", "rules": [{"signal": "cs2.alive", "above": 0.5}]}`, 1 to 8 rules with `above` and `below`
  at or past. `match` is `all` or `any`. A signal that isn't there doesn't hold.
- `game`: the game it belongs to, for the web interface. It doesn't stop the effect for other games.

A value that isn't there, or has gone stale, shows nothing. The first value after that never plays a `once`, so a game
starting at full health doesn't play "healed". An effect plays a `once` at most every 334 ms, and the highest level that
came meanwhile plays then. An effect that stops fades out over 350 ms.

Only the effects that show cost time while drawing. One that shows nothing costs a look at its signal each frame, and
the service rests as before when nothing moves. On a Ryzen 9 7950X3D, eight effects of four tracks each over 1000 lights
take about 1.1 ms a frame while all of them play, with four of them blending two levels. With none playing they take
about 11 µs.

`PUT /api/scene` without `game_effects` keeps the ones there are, as an older page wouldn't know them. A wrong game
effect is refused with 400, such as `game effect "Low health": level 2 (from 25): levels must start higher and higher`.

## The library

`GET /api/lighting/animations` gives the program's presets and the user's own animations and areas, the same for every
profile:

```json
{ "presets": [ { "id": "low_health", "group": "status", "name": "Low health", "animation": { "duration_ms": 1200,
                   "tracks": [{ "motion": "still", "colors": ["#280000"] }, { "motion": "heartbeat" }] } } ],
  "own": [ { "id": "a1", "name": "My hit", "animation": { "duration_ms": 600, "tracks": [{ "motion": "flash" }] } } ],
  "areas": [ { "id": "w1", "name": "WASD", "area": [{ "keys": ["KeyW", "KeyA", "KeyS", "KeyD"] }] } ] }
```

The presets come in the groups `hits`, `alerts`, `wins`, `status`, `racing`, `nature`, `motion` and `calm`. The
website's demo answers with the same list from its recording (`web/demo/data/api.json`).

`PUT /api/lighting/animations` with `{"own", "areas"}` replaces those lists, and one left out stays as it is. There can
be at most 128 of each, with ids and names of 1 to 64 characters and no id twice. Each must be an animation or an area
this version can draw (400 otherwise, naming it). Only one already kept, exactly as it is, isn't checked again: an
animation a newer version saved, with a motion this one doesn't know, comes back with the list and stays.

## Trying one

`POST /api/lighting/animations/try` shows something on the lights and saves nothing:

- `{"animation": {"duration_ms": 600, "tracks": [{"motion": "flash"}]}}` plays the animation once, over everything
  else. The answer is `{"ok": true}`.
- `{"game_effect": {"name": "Low health", "when": …, "levels": […]}, "value": 20}` shows a game effect as if its
  value were that. For an event or a change, it plays the level of that value. The answer is
  `{"ok": true, "lasts_s": 10}`. The trial ends by itself ten seconds after the last call, so a page that closes in the
  middle leaves nothing behind. Call again to keep it going.
- `{"stop": true}` ends a trial.

It needs what changing the lighting needs (see [Network access](README.md#network-access)).
