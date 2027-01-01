# Dashboard layouts and pictures

What a dashboard on an LCD screen or in a dashboard window is made of. The screens themselves are in
[LCD screens](lcd-screens.md).

## Dashboard layouts

A layout is JSON. Positions are fractions of the width (`x`) and height (`y`). Sizes (radii, thicknesses, font sizes)
are fractions of the shorter side, so one layout fits every square or round screen. Angles are degrees clockwise from 12
o'clock. A colour is `"#rrggbb"` or `"#rrggbbaa"`, or a theme colour: `accent`, `secondary`, `text`, `label`,
`background` or `background_end`. A theme colour can be faded to a percentage of its opacity (`"accent/20"`). Elements draw in order.

```json
{ "name": "Example", "background": { "type": "solid", "color": "#0b0f17" },
  "elements": [
    { "type": "ring", "value": "cpu.temp", "min": 20, "max": 95, "center": [0.5, 0.5],
      "radius": 0.42, "thickness": 0.06, "gradient": true,
      "colors": [ { "pos": 0, "color": "#2fd1ff" }, { "pos": 1, "color": "#ff3b6b" } ] },
    { "type": "value", "value": "cpu.temp", "pos": [0.5, 0.5], "size": 0.2, "unit": "°", "label": "CPU" },
    { "type": "text", "text": "GPU {gpu.temp:1} °C", "pos": [0.5, 0.75], "size": 0.06 } ] }
```

- Layout: `name`, `background`, `mask_round` (default `true`: black outside the circle of round screens), `smoothing_ms`
  (default 250), `theme`, `groups`, `elements`. `smoothing_ms` is how long a gauge glides to a new reading, fast at
  first, until it stands exactly at it. With 0 it jumps.
- `theme`: `name`, the colours `accent`, `secondary`, `text`, `label`, `background` and `background_end` (where the
  background's gradients end; unset, the background at 47 % over black), the colours by value `good`, `warn` and
  `critical`, `font` and `corners`.
  - `font` is `regular`, `bold`, `condensed` or `italic`, all drawn from Candela's one font. `corners` is `round`,
    `soft` or `square`.
  - A layout without a theme uses Candela's: accent `#2fd1ff`, secondary `#8a5cff`, text `#ffffff`, label `#8fa3c0`,
    background `#0b0f17`, background_end `#05070b`, good `#2ee6a6`, warn `#ffd23f`, critical `#ff3b6b`.
  - With a theme, rings, bars and particles without `colors` take the accent, or accent to secondary if they have a
    gradient. Numbers' labels without `label_color` take the label colour. The corners apply to rings' caps, bars'
    rounding and boxes' corners.
  - On a screen that takes its colours from the lighting (its `lighting` setting, see
    [LCD screens](lcd-screens.md#changing-a-screen)), the lights' two colours take the place of `accent` and
    `secondary`. Where rings, bars and particles run through `good`, `warn` and `critical` in `colors`, these follow as
    well: `good` takes the accent, `critical` the secondary colour and `warn` the colour halfway between. Where `good` or
    `warn` stands alone for one line of several, in a graph, a dot, a title or the only entry of `colors`, `warn` takes
    the accent and `good` a colour that can be told from it: the secondary one, or a paler accent while the lights have
    one colour. With nothing in the accent beside it, `good` takes the accent too. Rings, bars and particles without `colors` take the accent even without a theme. Thresholds, numbers,
    `text` and `label` and colours written as `#rrggbb` keep their own, so a layout can fix a colour that must stay.
- `groups`: `[{"name": "Stats", "hidden": false, "when": "only", "programs": ["eldenring.exe"]}]`, at most 32. An
  element names its group in `group`. A hidden group's elements don't draw. `when` is `always`, `only` (they show only
  while one of `programs` runs) or `except` (they show except then), as for the on-screen display's groups.
- `background`: `solid` (`color`), `linear_gradient` (`stops`, `angle`: CSS direction, default 180), `radial_gradient`
  (`stops`, `center`, `radius`). `stops` are `[{"pos": 0..1, "color"}]`.
- `ring`: `value`, `min` (0), `max` (100), `center`, `radius`, `thickness`, `start_angle` (-135), `sweep` (270; 360 is a
  full ring), `track`, `colors`, `gradient` (colours along the arc rather than by value), `round_caps` (true),
  `thresholds`.
- `bar`: `value`, `min`, `max`, `rect` (`[x, y, width, height]`), `track`, `colors`, `gradient`, `vertical`, `rounding`
  (0 to 1), `thresholds`.
- `thresholds` (rings, bars, numbers, graphs): colours by value, `[{"above": 80, "color": "critical"}]`, at most 8. When
  the value is strictly above a threshold, the element takes that colour in place of its own. If it is above several,
  the highest one wins. A graph's line goes by its latest value.
- `value`: a big number, with these fields:
  - `value`, `pos`, `size`, `decimals`, `scale`, `unit`, `label`, `label_pos` (`above` or `below`), `color`,
    `label_color`, `align` (`left`, `center`, `right`) and `thresholds`.
  - `colors` with `min`/`max`: colour by value.
  - `max_width`: a fraction of the width. The number, unit and label shrink to fit it, for screens narrower than the
    layout was drawn for.
  - `prefix` and `suffix`: words before and after the number, in its size.
  - `unit_gap`: the gap before the unit, a fraction of the size, 0 to 1. Unset, it is a little, and less for a degree
    sign.
- Numbers and texts also take these fields:
  - `font`: as the theme's, for this element alone.
  - `plate`: a box behind them, with `color` (default `"text/8"`), `corner`, `padding` (default 0.02), `border` (a
    colour) and `border_width` (default 0.008). The sizes are fractions of the shorter side, 0 to 1.
  - `shadow`: a copy behind them, with `color` (default `#000000a0`) and `offset` (`[right, down]`, default
    `[0.006, 0.006]`, each at most 0.2).
- `text`: `text` with `{signal}` placeholders, written as in the hardware monitor's slot templates (see [Changing a
  screen](lcd-screens.md#changing-a-screen)), `pos`, `size`, `color`, `align`, `max_width` (shrinks the text to fit) and
  `fallback`.
  - `fallback` is shown instead when none of the placeholders has a value, for example because no song is playing or
    this PC doesn't have the sensor. `""` shows nothing.
  - Placeholders can also name the text values `{media.title}` and `{media.artist}`, the song playing (see [Sound and
    the song playing](sound.md)), and the local date and time (below). Decimals are ignored for the song. All of these
    work in the slot templates too.
  - Showing an `audio.*` or `media.*` value starts those sources, as a scene that uses them does.
- `sparkline`: a history graph with `value`, `rect`, `min`/`max` (automatic when absent), `samples` (60), `interval_ms`
  (1000), `color`, `fill` and `line_width`. An automatic range spans at least `min_span`: unset, 5 for a temperature,
  10 for a percentage and a tenth of the value otherwise, so a steady reading draws a steady line. It widens at once
  for a new high or low and narrows a little with each sample. A time without a reading (a sensor gone, the PC asleep)
  leaves a gap in the line.
- `circle` (`center`, `radius`) and `rect` (`rect`, `corner`), each with `fill`, `stroke` and `stroke_width`. In place
  of `fill`, a `rect` can take `stops`: a gradient across it along `angle` (CSS direction, default 180: downwards). A
  shade from clear to dark, for example, keeps text readable over any picture.
- `clock`: the hands of an analog clock showing the local time. No hands are drawn while the time is unknown. Its fields
  are `center`, `radius` (to the outer end of the marks), `width` (the minute hand's, default 0.02; the hour hand is
  wider, the second hand thinner), `color` (hour and minute hands), `second_color` (no second hand without) and `ticks`
  (the 60 marks around the face; none without).
- `particles`: dots circling `center` in a band around `radius`, each at its own pace, size and brightness, twinkling.
  - `spread` (how far they stray inside and outside `radius`, default 0.04), `count` (48; 1 to 200), `size` (the largest
    dot's radius, 0.008), `speed` (degrees a second, default 24; negative turns them anticlockwise; at most 3600),
    `colors`, `glow` (true).
  - Bound to a `value` (with `min`/`max`), they circle faster as it rises, at a fifth of `speed` at `min` and all of it
    at `max`, and take the colour of the value in `colors`. Unbound, each keeps a colour of its own from `colors`.
  - They move in every frame, so a screen showing them is drawn at its full frame rate.
- `image`: a picture, with `image` (a kept picture's id, or `media.art` for the cover of the song playing), `rect`
  (`[x, y, width, height]`), `fit` and `opacity` (0 to 1, default 1).
  - `fit` is `cover` (the default: fills the rect and cuts off what sticks out), `contain` (the whole picture) or
    `stretch`.
  - `aspect` (width over height, optional) draws the picture in the largest box of that shape inside the rect, so a
    cover with `"aspect": 1` stays square on any screen. `place` puts that box at the `top`, in the `middle` (the
    default) or at the `bottom` when the rect is taller; across it is always in the middle.
  - The background `image` takes `image`, `fit` and `dim` (0 to 1: how much darker it is drawn).
  - Nothing is drawn for a picture Candela doesn't keep, or for the cover while no player shares one.
  - Animated GIFs play at their own timing as far as the frame rate allows. Frames between two screen frames are
    skipped.
  - Showing `media.art` starts the song source, as `{media.title}` does.
- Every element takes `group` (see `groups`).
- A layout has at most 64 elements, and a text at most 200 bytes.

## Built-in layouts

`GET /api/lcd/presets` lists the built-in dashboard layouts:

```json
{ "presets": [ { "id": "square_tiles", "name": "Four tiles", "suits": "square", "shape": "rectangle",
                 "description": "Square screens, such as 480×480 AIO pump heads", "sizes": [[480, 480]],
                 "lcds": ["virtual_lcd:aio"], "bindings": ["cpu.temp", "gpu.temp", "cpu.load", "gpu.load", "mem.load"],
                 "layout": { "...": "..." } } ] }
```

`suits` is the kind of screen: `round`, `square`, `tall` or `wide`. Tall ones are portrait panels such as 720×1280 and
1080×2288, more than 1.25 times as tall as wide. Wide ones are bar screens such as 1920×480, 1280×400 and 800×480, more
than 1.6 times as wide as tall. `sizes` are typical resolutions, and `lcds` the connected screens of that kind. Any
preset works on any screen, but may be cut off or stretched.

## Checking a layout

`POST /api/lcd/layout/check` validates and lints a layout without applying it. Send
`{"layout": <preset id or layout object>, "lcd": "virtual_lcd:aio"}`. Instead of `lcd` you can give a size
(`"width": 480, "height": 480, "shape": "round"`). With neither, there is no lint.

```json
{ "ok": true, "error": null, "warnings": ["element 4 may be cut off by the round screen"],
  "bindings": ["cpu.temp", "gpu.power"], "missing_signals": ["gpu.power"], "missing_pictures": [],
  "unreadable_pictures": [], "elements": 5, "preset": null }
```

- A layout that can't be used comes back with `"ok": false` and an `error` that names the element.
- `missing_signals` are bound signals that have no value right now.
- `missing_pictures` are pictures the layout names that Candela doesn't keep (see
  [Pictures for dashboards](#pictures-for-dashboards)). They are drawn as nothing.
- `unreadable_pictures` are kept pictures that can't be read for a screen, each as `{"id", "name", "why"}`. They are
  drawn as nothing too.
- A band running edge to edge (a `rect` across the whole width or height, without a stroke) draws no warning, because it
  is meant to be cut by a round screen's frame.

A malformed request gets a 400, an unknown `lcd` a 404.

## Themes and My layouts

`GET /api/lcd/themes` lists the themes to choose: `{"themes": [...], "yours": [...]}`. `themes` are Candela's, the first
being the default, and `yours` the user's own. Each is a `theme` as above. `PUT /api/lcd/themes` with `{"yours": [...]}`
replaces the user's own and returns the same as `GET`. There can be at most 32, with names of 1 to 64 bytes that are
unique whatever their case. A theme in a layout is a copy, so changing or deleting a saved theme changes no layout.

`GET /api/lcd/layouts` lists the user's own layouts ("My layouts" in the designer):
`{"yours": [{"name", "suits", "layout"}]}`. `suits` is the kind of screen the layout was made for and is offered for
(`round`, `square`, `tall`, `wide`, as for presets). `PUT /api/lcd/layouts` with `{"yours": [...]}` replaces them and
returns the same as `GET`. There can be at most 64, each layout must be valid, and the names of 1 to 64 bytes are unique
for each kind of screen whatever their case. Using a layout copies it into the screen's settings. A [pack](packs.md)
takes layouts to another PC with their pictures.

## The date and time

Text placeholders show the local time, written as the PC writes it. On Windows, the region settings decide between a 12-
and a 24-hour clock and whether the day or the month comes first. Elsewhere the locale's territory does (`LC_ALL`,
`LC_TIME`, `LANG`). `en_US`, for example, gives a 12-hour clock and the month first.

| Placeholder | Shows |
|---|---|
| `{time}` | `14:05`, or `2:05` with a 12-hour clock |
| `{time.ampm}` | `AM` or `PM` with a 12-hour clock, nothing with a 24-hour one |
| `{time.hour}` | `14`, or `2` with a 12-hour clock |
| `{time.minute}`, `{time.second}` | `05`, `09` |
| `{date}` | `Wed 16 Dec`, or `Wed, Dec 16` where the month comes first |
| `{date.weekday}` | `Wednesday`; `{date.weekday:3}`: `Wed` |
| `{date.day}` | `16` |
| `{date.month}` | `December`; `{date.month:3}`: `Dec` |
| `{date.year}` | `2026` |

`{time:12}` and `{time:24}` (also on `time.hour` and `time.ampm`) choose the clock whatever the PC uses.

`time.hour`, `time.minute`, `time.second`, `date.day`, `date.month` and `date.year` also work as the `value` of a ring,
bar, number or graph. A bar of `time.second` from 0 to 59 fills once a minute. These names are not signals, so layouts
don't list them in `bindings` or `missing_signals`.

## Pictures for dashboards

Pictures for `image` elements and backgrounds are kept in the `pictures` folder next to `config.json`. Candela decodes
every upload, checks it against the limits and encodes it again. The file that was sent is never kept or served.
Pictures are for live frames only, and nothing is written to a screen's flash.

`GET /api/lcd/pictures` lists them, newest first:

```json
{ "pictures": [
    { "id": "bb42ff7dd9097627", "name": "Neon rings", "format": "gif", "width": 240, "height": 240,
      "frames": 24, "duration_ms": 1920, "bytes": 178887, "created": 1797015977,
      "used_by": ["virtual_lcd:aio"], "used_by_layouts": [] } ],
  "album_art": "media.art", "album_art_used_by": [], "stored": 178887,
  "limits": { "max_pictures": 200, "max_stored": 536870912, "max_bytes": 16777216, "max_side": 10000,
              "max_pixels": 32000000, "max_gif_pixels": 4194304, "max_frames": 1000,
              "still_side": 2560, "animation_side": 800, "animation_pixels": 33554432 } }
```

- `id`: 16 hexadecimal digits, by which layouts name the picture.
- `format`: how Candela keeps it, `gif` for animations, `jpeg` for photos sent as JPEG and `png` for the rest.
- `frames`: above 1 it is an animation, and `duration_ms` is one loop of it.
- `bytes`: the kept file. `created`: seconds since 1970.
- `used_by`: the screens whose saved layout draws it. `album_art_used_by` is the same for `media.art`.
- `used_by_layouts`: the names of the layouts kept under My layouts (`screen_layouts`) that draw it.
- `stored`: the bytes of all kept pictures.

`POST /api/lcd/pictures?name=Neon%20rings` keeps the PNG, JPEG or GIF file sent as the body (any `Content-Type`) and
answers 201 with its entry. It only works from this PC (403 from other computers).

The file may have at most `max_bytes` bytes and `max_side` pixels on a side. A still picture may have at most
`max_pixels` pixels, an animated GIF at most `max_gif_pixels` per frame and `max_frames` frames. Candela keeps still
pictures at most `still_side` pixels on the long side and animations at most `animation_side`. An animation is kept
smaller still if all its frames together would have more than `animation_pixels` pixels, because each of these pixels
takes a byte in memory. JPEG pictures are turned as their EXIF orientation says. Animations loop forever, and GIF frames
of 0 or 10 ms show for 100 ms, as in browsers.

Errors:

- 415: the file is not PNG, JPEG or GIF. WebP and video are refused too, but the web interface first turns stills the
  browser can read into PNG.
- 413: over a limit.
- 400: a damaged file.
- 409: `max_pictures` pictures or `max_stored` bytes are kept already.

`GET /api/lcd/pictures/{id}` answers with the kept file (`image/png`, `image/jpeg` or `image/gif`). An id always shows
the same picture, so the answer may be cached for good. `DELETE /api/lcd/pictures/{id}` deletes it (from this PC only)
and answers `{"deleted": "<id>"}`. Layouts that name it draw nothing in its place until they are changed. Both give 404
for an unknown id.

Videos are not supported, because decoding them needs a large decoder library or a helper program, and Candela stays
small. The renderer takes an animation as frames with how long each shows, so a video source could feed it the same way.
