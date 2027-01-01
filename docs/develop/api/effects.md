# Effects, saved looks and quick lighting

What `effect` in a layer or a reaction can be, and lighting that isn't kept in the profile. Layers and reactions are in
[Scene](scene.md).

## Effects catalog

`GET /api/effects`

```json
{
  "effects": [ { "kind": "rainbow_wave", "name": "Rainbow wave", "description": "...",
                 "params": [ { "key": "speed", "label": "Speed", "kind": "bindable", "min": -2, "max": 2, "help": "..." } ],
                 "example": { "type": "rainbow_wave", "speed": 0.25, "scale": 1.0, "angle": 0.0, "saturation": 1.0 } } ],
  "palettes": ["rainbow", "fire", "heat", "..."],
  "blend_modes": ["normal", "add", "multiply", "screen", "lighten", "darken"],
  "reactions": [ { "kind": "flash", "name": "Flash", "description": "...",
                   "example": { "type": "flash", "color": "#ffbe00", "duration_ms": 450 } } ],
  "motions": [ { "id": "wave", "group": "moving", "uses": ["angle", "size", "softness"], "colors": 2,
                 "size": 0.25, "softness": 1.0, "seconds": 1.0, "goes_on": false } ]
}
```

`motions` are what the tracks of an animation can show, with the fields each uses (see
[Motions](animations.md#motions)).

Parameter `kind` decides the input widget:

| kind | value |
|---|---|
| `color` | `"#rrggbb"` |
| `colors` | `["#rrggbb", ...]` |
| `number` | a number within `min`..`max`; with `"int": true` a whole number, and with `step` in steps of that size |
| `bindable` | a number, or a binding (see [Bindings](scene.md#bindings)) |
| `palette` | a preset name, or `[{"pos": 0..1, "color": "#rrggbb"}, ...]` |
| `choice` | one of `options` |
| `bool` | `true` or `false` |
| `monitor` | a screen index from `GET /api/screens`; an editor also writes that screen's `id` into the effect's `screen_id` (see [Screens](screen-ambience.md)) |
| `edge_map` | a list of LED ranges mapped to monitor edges (see [Edge maps](screen-ambience.md#edge-maps)) |
| `tracks` | an animation's tracks (see [An animation](animations.md#an-animation)) |

Editors should fall back to a JSON text field for parameter kinds they don't know.

Each parameter may also say how to show it, in words rather than numbers. An editor that ignores these fields still
shows a plain field:

| field | meaning |
|---|---|
| `show` | `speed`: Still to Fast, with a Reverse switch for a range below zero; `direction`: an angle as arrows; `percent`: a share of 0..1 as a percentage; `seconds`: milliseconds shown in seconds |
| `unit` | the unit after the value (`s`, `°`, `×`), not in the label |
| `option_labels` | words for a `choice`'s `options`, in the same order; the value stored is still the option |
| `marks` | words for points along a `number`'s range, as `[value, "words"]` pairs from `min` to `max` (`[[0, "Hard bands"], [1, "Flowing"]]`); an editor can show the nearest one as the value in words, or as ticks |
| `shown_if` | `{"key": "shape", "values": ["spiral", "radial"]}`: the parameter matters only while the effect's `shape` is one of those; an editor can hide it otherwise (the value stays in the effect) |
| `advanced` | `true` for a setting few people change, kept under "More" |

An effect may say `"retired": true`, because another effect does the same. Layers saved with it load, look and edit as
before, but menus shouldn't offer it for new layers. Gradient (`gradient`) is retired: a Rainbow wave with the palette,
still or slow, at `scale` 0.5 shows the palette once across the setup, without the jump from its last colour to its
first.

Reactions list their settings in `params` too, in the same form.

Rainbow wave (`rainbow_wave`) takes `speed`, `scale` (how many times the colours come round across the canvas), `angle`,
`saturation`, and:

- `shape`: `"straight"` (default), `"spiral"` (one arm round a centre; `angle` turns it) or `"radial"` (rings out of a
  centre; a negative speed draws them in).
- `center_x`, `center_y`: the centre for a spiral or rings, 0..1 across and down (default 0.5, 0.5).
- `softness`: at 1 (default) the colours flow into each other. Towards 0 they become bands with sharper edges, one band
  per palette colour.
- `palette`: the wave's colours (default `"rainbow"`, the classic hue wheel). The palette changes only the colours,
  never the motion, shape or bands. Cut into bands, each of its colours gets a band.
  - A palette comes round if its last colour is its first, as in `"rainbow"`, `"party"` or `"pastel"`. The wave then
    flows round.
  - With a palette that doesn't, such as `"ocean"` or `"sunset"`, each wave goes from the first colour to the last and
    back again, so it never jumps from the last colour to the first.
- `flow`: 0 (default) gives even bands. Towards 1 their edges ripple and bleed like wet paint. The ripples go round once
  a lap, so the wave still comes round exactly (devices that play a loop get one lap).

A watercolour wave is soft pastel washes flowing into each other and slowly changing colour. You get it from a Rainbow
wave with the `"pastel"` palette and some flow:

```json
{ "type": "rainbow_wave", "palette": "pastel", "flow": 0.5, "scale": 0.7, "speed": 0.08 }
```

It goes straight, as a spiral or as rings like any wave (`shape`).

Watercolour (`watercolour`) is soft blotches of colour drifting and bleeding into each other. It takes `palette`
(default `"watercolour"`), `speed` (default 0.15), `size` (blotch size, 1 = about two across the canvas), `softness` (0
= crisp blotches with darker rims, 1 = fully blended; default 0.6) and `saturation` (default 1). For paint that flows
across the setup as a wave, see the watercolour wave above.

## Pause and slow motion

`GET /api/scene/clock` gives `{"speed": 1}`. `PUT /api/scene/clock` with `{"speed": 0.25}` runs the layers' animations
on the devices at that share of their speed. 0 pauses them, and reactions keep their time. This lasts for 180 s after
the last request (`hold_s` in the answer), then the animations run at full speed again. The speed is never saved.
Outside 0..1 it gives 400.

## Saved looks and own palettes

`GET /api/lighting/library` gives `{"looks": [{"name": "Evening", "scene": {...}}], "palettes": [{"name": "Sunrise",
"stops": [{"pos": 0, "color": "#ff4400"}, ...]}]}`, the same for every profile.

`PUT /api/lighting/library` replaces both lists. There can be at most 64 of each, with names of 1 to 64 characters. Each
look is a scene, and each palette has two stops or more (400 otherwise). A look also has to fit the scene's
[size limits](scene.md#size-limits) (400 naming the look).

The web interface shares looks and palettes as files:
`{"format": "candela.lighting/1", "looks": [ … ], "palettes": [ … ]}`, with the lists as above. Either may be missing.
The web interface writes and reads these files itself (`web/js/lib/look-files.js`) and leaves out what names a part of
one PC:

- the ids of devices (a layer or reaction with `devices` comes with `"enabled": false`), monitors and sound sources
- `sensor:<id>` signals (the binding stays, with an empty `signal`)

`POST /api/import` refuses such a file and says where it goes.

## Quick lighting

Quick lighting is a look shown over the linked lighting for a while, without changing the profile (the sidebar's quick
lighting). `PUT /api/lighting/quick` with `{"name": "Rainbow wave", "effect": {"type": "rainbow_wave", "speed": 0.25}}`
draws that effect as one layer, in place of the active profile's lighting on every device. It crossfades as a profile
switch does.

- The effect is checked as a layer's is: unknown types, bad values and a scene over its limits get 400.
- `name` is optional, at most 64 characters, and "Quick lighting" without one.
- `accent` is optional too. `true` draws the effect in the accent colour, as a layer's does (see [Scene](scene.md)).

The quick look also covers devices with their own effects (`devices` in the scene, "This device only") and group scenes,
which come back when it ends. Reactions, the master brightness and the lights switch still apply.

Nothing is saved. `GET /api/scene` and the profile stay as they were, and edits to them save as usual and show once the
quick look ends. It ends on `DELETE /api/lighting/quick`, on any profile switch (by hand or by an auto-profile rule or
alert) and on a restart. A second `PUT` replaces it.

`GET /api/lighting/quick` gives `{"quick": {"name": "Rainbow wave", "effect": {...}, "accent": false}, "profile":
"Default"}`, with `"quick": null` when none shows. `GET /api/profiles` and the live status's `profile` carry the same
`quick`.
