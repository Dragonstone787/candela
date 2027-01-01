# Scene

The scene is the lighting of the active profile, which is the one running now and may be one an auto-profile rule
switched to. It has a stack of linked layers (drawn across the whole canvas), reactions, game effects, and the devices
that have effects of their own.

`GET /api/scene` returns the scene. It always has `devices`, which is `{}` when every device is linked.

`PUT /api/scene` replaces the scene and saves it into the active profile. A `devices` field in the body replaces the
per-device effects. Without one the current ones are kept, so an editor of the linked layers can't wipe device effects
it didn't load. `game_effects` is kept the same way when the body has none. The answer is `{"ok": true}`, or 400 with
the error, in which case the previous scene keeps running.
Debounce rapid edits such as slider drags (about 150 ms).

Two pages can edit the scene at once. For that, the answers of `GET` and `PUT /api/scene` carry an `ETag` for the linked
effects (the layers and the reactions). A `PUT` with that tag in `If-Match` is refused with 412
(`{"error": "these effects were changed somewhere else meanwhile"}`) once something else has set them, and nothing
changes. Without `If-Match`, or with `*`, a `PUT` always saves. The effects of a device and of a group (`GET`, `PUT` and
`DELETE /api/devices/{id}/scene` and `/api/groups/{id}/scene`) have tags of their own, so editing one doesn't get in the
way of another.

`scene_gen` in the [status](status.md) and in the live connection's status goes up whenever a scene is set. A page that
shows effects then reads its part again and compares the tag.

```json
{
  "layers": [
    { "name": "Base", "enabled": true, "effect": { "type": "rainbow_wave", "speed": 0.15 },
      "blend": "normal", "opacity": 1.0, "devices": null, "zones": null },
    { "name": "GPU heat", "effect": { "type": "gauge",
        "value": { "signal": "gpu.temp", "input": [30, 90], "output": [0, 1], "smoothing": 1.0 } },
      "blend": "normal", "opacity": 0.8, "devices": ["virtual:gpu"] }
  ],
  "reactions": [
    { "enabled": true, "event": "wt.kill",
      "effect": { "type": "ripple", "color": "#ffbe00", "duration_ms": 900, "width": 0.15, "origin": null },
      "devices": null, "scale_by_value": false }
  ],
  "devices": {
    "virtual:hub": { "layers": [ { "name": "Fan", "effect": { "type": "chase" }, "zones": [0] } ],
                     "over_linked": false }
  }
}
```

- Layers draw from bottom (first) to top. `devices: null` means all devices. `zones` and `leds` are only used by layers
  of a device's own effects (see below) and ignored here.
- `accent: true` on a layer (left out when `false`) draws its effect in the accent colour (`led_accent`, see
  [Appearance](themes.md#appearance)). When the accent changes, the layer follows without starting again. The accent
  takes the place of the effect's `color` or `colors`, and shades of it, dark to full, take the place of its `palette`.
  Its `background` stays. The effect keeps its own colours, which count again with `accent` off. Spectrum cycle and
  screen ambience have no colours of their own, so `accent` does nothing there.
- `album: true` on a layer (left out when `false`) draws its effect in the colours of the album cover of the song that's
  playing.
  - A cover gives one to four colours, starting with the one there is most of. Each is at full brightness and strongly
    coloured. A black and white cover gives white.
  - The colours take the places the accent would, and a `palette` goes through all of them. With both fields on, `album`
    comes before `accent`.
  - The colours of the next song fade in over 1.5 s.
  - While there is no song, no cover, or `now_playing` is off (see [Sound](sound.md)), the layer draws as it would
    without the field.
  - The live connection's status has the colours (`album`).
- The `gauge` effect shows a value from 0 to 1, usually bound to a sensor or a game signal such as `wt.fuel`. Its `mode`
  is `fill` (a bar) or `color` (one colour along the palette). For the bar there is a `direction`:
  - `along` (the default): each zone fills from its first LED to its last.
  - `left_to_right`, `right_to_left`, `bottom_to_top`, `top_to_bottom`: one bar across all the LEDs the layer lights, by
    where they sit. LEDs level with each other light together. That can be one row of a keyboard picked with `leds`, or
    RAM sticks side by side through a linked layer's `devices`. When all the LEDs sit level in that direction, as on a
    flat strip filled bottom to top, there is only one step: every LED shows the palette's colour at the value.
  - `custom`: the LEDs fill one at a time in `order`, which is picked on the device. It lists `[from, to]` runs of LED
    indices, counted from 0 across the device's zones and running backwards when `from > to`. LEDs that aren't in the
    order aren't part of the gauge and show the layers below. On a layer that covers several devices, each fills in that
    order: `"direction": "custom", "order": [[10, 0], [11, 21]]` fills the first stick from its far end, then the second
    from its near end.
- `sweep` takes `tail` (0 to 1, the glow behind the band), and `chase` takes `count` (1 to 8 on a zone at once). Both
  take `bounce` (there and back). Without these fields they look as they always did.
- A band narrower than the step between neighbouring LEDs of a zone in its direction would fall between them: the
  `sweep` effect, and the `ripple` and `sweep` reactions, draw it at least that wide and dimmer to match, worked out
  once for each layout. The saved `width` stays as it is.
- The `chase` effect laps each zone. Its last LED and its first are one step apart like any other two, so a comet runs
  evenly round a fan ring (and round each `ring` part, see [Parts](device-placement.md#parts)).
- The `audio` effect lights to the sound the PC plays (see [Sound and the song playing](sound.md)):
  `{"type": "audio", "mode": "spectrum", "palette": "heat", "direction": "along", "pulse": "beat", "sensitivity": 1.0, "smoothing_ms": 0.0, "rise_ms": 0.0, "flash_limit": true, "background": "#000000"}`.
  `{"type": "audio"}` alone is valid too.
  - `mode`: `level` is a bar that fills with `audio.level`, coloured along the palette. `spectrum` spreads the 16 bands
    along the bar, bass first. `pulse` lights every LED with `audio.beat`, or with `audio.level` if `"pulse": "level"`
    is set, and spreads the palette across the LEDs.
  - `direction` works as in the gauge.
  - `sensitivity` (0.25 to 4) multiplies the values, `smoothing_ms` (0 to 1000) adds fall time and `rise_ms` (0 to
    300) rise time.
  - `flash_limit` (default `true`) keeps a pulse on the beat to at most three flashes a second, each rising over 60 ms
    and never below 35 % of its peak while beats keep coming. Only `false` shows every beat as it comes. A binding to
    `audio.beat` (or a source's `beat`) always goes through the same limit.
  - `background` is the colour of the unlit part, and of all LEDs while nothing plays.
  - `source` gives the layer a source of its own, one of those of `GET /api/audio/devices`
    (`{"kind": "input", "id": "…", "name": "…"}`, see [Sound and the song playing](sound.md)). The layer then reads
    `audio.src.<tag>.*`. Without it, the choice on the Audio page counts (`audio.sources`).
- Param: a number, or a binding to a signal (see [Bindings](#bindings) below).
- Reaction `event`: an exact event name, a prefix like `"wt.*"`, or `"*"`.
- Reaction types:
  - `flash` (`color`, `duration_ms`)
  - `ripple` (`color`, `duration_ms`, `width`, and `origin`, which is `[x, y]` or null for the centre)
  - `pulse` (`color`, `count`, `period_ms`)
  - `strobe` (`color`, `duration_ms`, `hz`). `hz` is 3 when left out, the most flashes a second WCAG 2.3.1 allows. It
    used to be 12, and a saved `hz` is kept.
  - `sweep` (`color`, `duration_ms`, `angle`, `width`)
  - `solid`, the "Steady colour" (`color`, `duration_ms`, default 1000, and `fade_ms`, 0 to 1000, default 150). It never
    flashes: it fades in over `fade_ms`, stays at full strength and fades out over `fade_ms`. When it plays once, each
    fade takes at most half its length. `{"type": "solid", "color": "#ffb000"}` alone is valid.
  - `animation` (`duration_ms`, `pause_ms`, `tracks`): an animation of up to eight tracks, see
    [Animations and game effects](animations.md#as-a-reaction). With `hold` it repeats with its pause and fades out over
    350 ms at the end.
- `under: true` on a reaction (left out when `false`) draws it beneath what a game lights itself, in place of over it.
- `game_effects`: animations shown from a game's values, such as a heartbeat while health is low. They are drawn over
  the layers and beneath the reactions, see [Game effects](animations.md#game-effects).
- A `flash`, `pulse` or `strobe` without `hold` whose event comes again less than a third of a second after the last
  one doesn't start anew: the one running goes back up to full, stays there until a third of a second after the last
  event, and fades out once. A burst of hits is one glow, at most three flashes a second.
- `scale_by_value`: the event's `value` (0 to 1) scales the reaction's strength.
- `hold` (optional, a signal's name, at most 128 characters): the reaction lasts while that signal is on (above 0.5).
  It's for a state rather than a moment, such as War Thunder's `wt.overspeed` and `wt.overg`. Without `hold` the
  reaction plays once.
  - The name can also be a threshold's event (`gpu_hot`, see [Thresholds](signals.md#thresholds)). The reaction then
    lasts while that rule's reading is past its value, until it comes back by the hysteresis. A signal of the same name
    doesn't matter.
  - An event that has a state says so: `state` in its entry of `GET /api/games` and `GET /api/adapters` names the signal
    to hold for (see [Games and events](games.md)). A threshold's event is its own state. "Stay on while it lasts" in
    the web interface sets `hold` to that name.
  - A flash or a steady colour eases in, stays lit and fades out once the signal goes off or stale, or the game stops. A
    steady colour stays on exactly as long as the state and fades over its `fade_ms`. A pulse, strobe, ripple or sweep
    goes round again and ends with the round under way.
  - The reaction always plays at least once, whatever the signal, so a test event plays like any other reaction. However
    often the event comes while it lasts, it plays only one at a time. It draws over the reactions that don't hold, so a
    flood of hits can't hide it.
  - A state that is on already when the scene starts (a profile switch, an edit, a start of the service) starts its
    reaction without an event, fading in over half a second, so "Low health" shows whichever came first. This goes for
    the first 5 seconds after the change, so a signal that comes a moment later counts too.

A scene is checked before it runs. A number that its field can't hold gives 400 naming the place,
`layers[0].effect.angle: 1e+39 is out of range`, and the previous scene keeps running. For example, `1e39` in a field
that holds a 32-bit float would become infinity, which the configuration file can't keep. The engine also refuses
non-finite numbers itself, for scenes that don't come through the API. Its error names the layer
(`layer 1 (Wave): effect.angle is not a finite number`).

## Size limits

Every layer is drawn for its LEDs in every frame, so a scene that comes in must fit these limits. They apply to
`PUT /api/scene`, a device's or group's effects, a profile and an imported profile file. A scene over a limit is refused
with 400 naming the list, such as `too many layers: 65 (at most 64)`,
`layer 3 (Fire): too many palette stops: 80 (at most 64)` or `device lianli:xyz: too many layers: 65 (at most 64)`, and
the previous scene keeps running.

| List | At most |
|---|---|
| layers: the linked ones, and each device's or group's own | 64 |
| reactions | 128 |
| game effects, and the levels of each | 64, 16 |
| tracks in the animations of all game effects and reactions together | 2048 |
| shapes among those tracks | 256 |
| devices with effects of their own, and ids in a layer's or reaction's `devices` | 128 |
| groups with effects of their own | 16 |
| palette stops, and an effect's `colors` | 64 |
| a layer's `zones` | 256 |
| a layer's `leds` ranges, and a gauge's `order` runs | 4096 |
| a screen ambience layer's `map` (ranges along the monitor edges) | 256 |
| characters in a reaction's `event`, a binding's `signal` and `combine.with` | 256 |
| items in any other list | 4096 |

`PUT /api/scene` checks what it was sent. Game effects that it keeps are counted together with the reactions it was sent;
device and group effects that it keeps are not counted again. A saved scene over the limits, from an older version or a file edited by hand, still loads and runs as it is. To change it,
remove layers (or stops, ...) until it fits.

Editing the running scene keeps its animations going. A layer left as it was keeps running wherever it moved. A layer
that was edited in place (same position and effect type), or that is found by its name, carries on from its current
phase with its sparkles, smoothing and fades, so a speed or colour change doesn't restart it. Adding, removing and
reordering layers leaves the others running. Switching profiles crossfades instead (see [Profiles](profiles.md)).

## Bindings

A bindable parameter (`opacity`, `speed`, a gauge's `value`, …) takes a number or a binding:

```json
{ "signal": "gpu.temp", "input": [40, 85], "output": [0, 1],
  "curve": [[30, 0], [60, 0.2], [80, 1]], "smoothing": 0.5, "smooth_ms": 500,
  "hysteresis": 1.5, "combine": { "op": "max", "with": "cpu.temp" }, "fallback": 0 }
```

Only `signal` is needed. The newer fields (`curve`, `smooth_ms`, `hysteresis`, `combine`) are left out when unset, so
older bindings read, save and behave as before. This is what happens every frame:

1. The input is the value of `signal`. `combine` joins that value with the signal `with`, by `min`, `max`, `avg` (their
   mean), `sum` or `diff` (`signal` minus `with`). When one of the two is missing or stale, `min`, `max` and `avg` use
   the other one, while `sum` and `diff` count as missing.
2. `hysteresis` (0 or more, in the signal's units, default 0) makes the binding keep the input it last used until the
   value moves by this much. It starts over while the signal is missing.
3. The input is mapped to the output. A `curve` has 2 to 32 `[in, out]` points sorted by `in`, joined by straight lines
   and flat beyond the first and last. Two points at the same `in` make a step, with the second one counting from that
   input on. Without a curve, `input` is mapped linearly onto `output` and clamped, as before.
4. The output is smoothed exponentially. The time constant is `smooth_ms` (0 to 600 000 ms, and 0 turns it off), else
   `smoothing` in seconds, as before.

`fallback` is the value while the signal is missing or stale (see [Signals](signals.md#signals)). By default it is the
bottom of the mapping: `output[0]`, or the first curve point's output.

Bindings are checked as the scene is read. A bad one gets the scene refused with 422 and a message that names the
binding, such as `the binding to gpu.temp: a curve needs at least 2 points (this one has 1)` or
`the binding to gpu.temp: curve points must be sorted by input: point 2 (at 50) comes after point 1 (at 60)`. A
parameter of `1e39` is refused the same way (`1e39 is too large for a parameter`). An empty `signal` is accepted,
because editors save one while the user picks a signal.

## Per-device effects

A device listed in the scene's `devices` has effects of its own ("this device only") and is *unlinked*: the linked
layers skip it. With `over_linked: true` its layers draw over the linked layers instead of replacing them.

Each frame is drawn in this order:

1. The canvas starts black.
2. The linked layers draw on every LED except those of unlinked devices (unless `over_linked`).
3. Each device's own layers draw on that device's LEDs only.
4. Reactions draw over everything, with their own `devices` filter.

More about a device's own effects:

- A device's layers are positioned in the device's own space. Its zones are stacked as bands in a unit square, as if the
  device filled the whole canvas, and its placement, rotation, mirror and parts don't matter. So a rainbow wave crosses
  the device once wherever it sits on the canvas. `lx, ly` in `GET /api/layout` are these positions. Shapes keep the
  device's true proportions, from the width and height of its placement: rings and spirals stay round, plasma and
  watercolour blotches aren't stretched, and an angle such as 45° is one on the device. Positions and speeds stay as
  they are, so left to right and top to bottom look the same as before.
- A layer's `zones` (zone indices) limits it to those zones of the device; `null` means all zones. A layer's `devices`
  is ignored here.
- A layer's `leds` limits it to those LEDs of the device, such as one row of a keyboard: `"leds": [[17, 37]]`. Each
  `[first, last]` pair holds LED indices counted from 0 across the device's zones, both ends included. Absent or `null`
  means every LED. With `zones` too, only the picked LEDs in those zones count. Indices past the device's last LED are
  ignored. The field is saved only when set.
- A device's effects can also have layers below the linked lighting. With `over_linked: true` they
  are one stack around it. `below` (bottom first) draws onto black. Then the linked lighting is mixed onto it with
  `linked_blend` (a blend mode, `normal` by default) and `linked_opacity` (0 to 1, 1 by default), and `layers` draw over
  that.
  - With the linked lighting at full strength and a normal blend, the layers below don't show. `screen`, `add`,
    `lighten` or a lower opacity let them through.
  - Without `over_linked`, `below` simply draws before `layers`.
  - The three fields are saved only when set, so a scene saved before they existed loads as it was. An older web
    interface that sends only `layers` and `over_linked` replaces the stack with those.
  - Groups take the same fields.
  - Errors name a layer below as `device lianli:xyz below layer 1 (Heat): ...`.
- **Lights off**: `"off": true` draws the device black and keeps its stack as it is (`layers`, `below`, `over_linked`
  and the rest) for when it comes back on. A linked device switched off gets `{"layers": [], "over_linked": true, "off":
  true}`. The mark is saved only when set, so scenes without it are on, and a version before it ignores the mark and
  draws the stack. An entry with no layer and no `over_linked` is dark too, which is how web interfaces before the mark
  turned a device off. Reactions still draw over it.
- Entries for devices that aren't connected are kept (profiles outlive devices) but draw nothing.
- A screen-ambience layer in a device's effects starts screen capture like a linked one, while that device is connected.
  With `unmapped: canvas` its LEDs sample the screen at their position in the device's own space, so the whole picture
  spans the device.
- If any layer, linked or of a device, fails to build, the whole scene is refused and the old one keeps running. Errors
  name the layer, and the device for device layers: `device lianli:xyz layer 2 (Fire): unknown palette ...`.

`GET /api/devices/{id}/scene` returns `{"linked": true, "scene": null}` or
`{"linked": false, "scene": {"layers": [...], "over_linked": false}}` from the running scene. It works for any id.

`PUT /api/devices/{id}/scene` with `{"layers": [...], "over_linked": false}` gives the device effects of its own
(unlinking it) or replaces them. It saves the scene into the active profile, like `PUT /api/scene`. The answer is
`{"ok": true}`, 400 with the error when a layer doesn't build (the previous scene keeps running), or 404 when the id
isn't in `GET /api/devices`.

`PATCH /api/devices/{id}/scene` with `{"off": true}` switches the device's lights off in the active profile. The entry
gets the mark above, and a linked device gets an entry for it. `{"off": false}` switches them on again: the mark goes, and
so does an entry that then holds nothing of its own, which links the device again. Switching off needs a device that is in
`GET /api/devices` (404 otherwise), switching on takes any id. The answer is `{"ok": true}` with the new tag, and `If-Match`
works as for `PUT`.

`DELETE /api/devices/{id}/scene` links the device again by removing its entry, and saves. The answer is `{"ok": true}`,
also when the device was already linked. Any id works, so effects of a device that is gone can be removed.

## Device groups

Devices of one kind can share one set of effects, like all memory sticks. The group `memory` is every connected memory
stick. The scene keeps a group's effects in `groups` (`{"memory": {"layers": [...], "over_linked": false}}`, left out
when empty):

- The layers are drawn across all the members in the group's own space. Their LEDs keep their places on the canvas,
  stretched over the box around them (half a step in from each side, as in a device's own space). So a wave crosses the
  sticks, and a gauge from bottom to top fills them like one meter.
- The members are unlinked like devices with their own effects (unless `over_linked`, which draws the group's layers
  over the linked ones).
- A member's own effects (`devices`) replace the group's on that member, or draw over them with `over_linked`.
- A layer's `devices` picks members (one layer for one stick). `zones` and `leds` aren't used here.
- The effects are kept while no member is connected, and draw nothing then.

`GET /api/groups` lists the groups:
`[{"id": "memory", "name": "Memory", "kind": "memory", "members": [{"id": "...", "name": "...", "own": false}], "linked": true}]`.
`own` means that the member has effects of its own, and `linked` that the group has none.

`GET /api/groups/{id}/scene` returns `{"linked": true, "scene": null}` or
`{"linked": false, "scene": {"layers": [...], "over_linked": false}}`.

`PUT /api/groups/{id}/scene` with `{"layers": [...], "over_linked": false}` sets the group's effects, and `"layers": []`
turns the members off. `PATCH /api/groups/{id}/scene` with `{"off": true}` or `{"off": false}` switches the members' lights
off and on as for a device and keeps the group's layers. `DELETE /api/groups/{id}/scene` links the members again. Both save into the active profile like
`PUT /api/scene`. An unknown group gets 404, and a layer that doesn't build 400. `PUT /api/scene` keeps the groups when
its body has no `groups` field, as it keeps `devices`.
