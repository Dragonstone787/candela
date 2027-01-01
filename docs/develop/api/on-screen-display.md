# On-screen display

The on-screen display (OSD, Windows) shows blocks of numbers, the song playing, the volume and notifications over games,
in layers. Groups put layers together, one under or beside the other. A main group can hold groups of its own (one
level). Layers and groups can show only in some games.

Each main group, and each layer on its own, is a window of Candela's own. It is top-most and click-through, never takes
the focus and is drawn with per-pixel transparency (`UpdateLayeredWindow`). It shows over games in borderless or
windowed mode, but a game in exclusive fullscreen covers it.

The OSD never touches the game. Candela opens no handle to a game process and only reads RivaTuner Statistics Server's
shared memory. Usually it looks at nothing but the size of the window in front. It only names the window's program, from
Windows' process list (a Toolhelp snapshot), while `allow` or `block`, or a group or a layer that is on, names a
program, while such a group or layer shows only in games, or while this PC's page asks.

## Asking

`GET /api/osd`:

```json
{
  "supported": true,
  "note": null,
  "settings": {
    "enabled": false, "hotkey": "Ctrl+Shift+O",
    "show_on": "all", "allow": [], "block": [],
    "style": { "label_color": "#a3a6ad", "value_color": "#ececee", "unit_color": "#8b8e95",
               "label_size": 12.0, "value_size": 17.0, "bold": false },
    "groups": [
      { "id": "left", "name": "Left", "enabled": true, "parent": "",
        "anchor": "top_left", "offset": [16, 16], "monitor": "foreground", "scale": 1.0, "opacity": 1.0,
        "arrange_from": "group", "direction": "down", "gap": 8.0, "align": "start", "fill": true,
        "background_from": "group", "background": { "plate": true, "…": "…" }, "plates": "each",
        "when": "always", "programs": [] },
      { "id": "racing", "name": "Racing", "enabled": true, "parent": "left",
        "anchor": "top_right", "offset": [16, 16], "monitor": "foreground", "scale": 1.0, "opacity": 1.0,
        "arrange_from": "group", "direction": "down", "gap": 6.0, "align": "end", "fill": false,
        "background_from": "group", "background": { "plate": false, "…": "…" }, "plates": "shared",
        "when": "only", "programs": ["acc.exe", "iracingsim64dx11.exe"] }
    ],
    "layers": [
      { "id": "main", "name": "Performance", "enabled": true, "kind": "metrics",
        "anchor": "top_left", "offset": [16, 16], "monitor": "foreground",
        "scale": 1.0, "opacity": 1.0, "background_from": "own",
        "background": { "plate": true, "color": "#111214", "opacity": 0.784, "radius": 6.0,
                        "padding": 8.0, "border_color": "#ffffff", "border_width": 0.0, "edge": "none" },
        "cover": true,
        "metrics": ["fps", "frame_time", "gpu_temp", "gpu_load", "cpu_temp", "cpu_load", "ram_used"],
        "line": false, "show": "always", "seconds": 6, "group": "", "when": "group", "programs": [] },
      { "id": "now_playing", "name": "Now playing", "enabled": false, "kind": "now_playing",
        "anchor": "bottom_left", "offset": [16, 64], "…": "…", "show": "on_change", "seconds": 6 },
      { "id": "volume", "name": "Volume", "enabled": false, "kind": "volume",
        "anchor": "bottom", "offset": [0, 96], "…": "…", "show": "on_change", "seconds": 2 },
      { "id": "notifications", "name": "Notifications", "enabled": true, "kind": "notifications",
        "anchor": "top_right", "offset": [16, 16], "…": "…", "alerts": true, "windows": "none",
        "sound": "none", "sound_volume": 80, "show": "always", "seconds": 8 }
    ],
    "fps_signals": false, "refresh_ms": 250, "grave_alerts": true
  },
  "status": {
    "running": false, "shown": false, "layers": [], "hidden_by_hotkey": false, "waiting": false,
    "preview_s": null, "hotkey": null, "hotkey_sign": null, "hotkey_error": null, "error": null
  },
  "foreground": { "process": "cs2.exe", "fullscreen": true },
  "frame_rate": {
    "measuring": false, "pid": null, "process": null, "fps": null, "frame_time_ms": null,
    "lows": null, "source": null, "rtss": false, "etw": "off", "problem": null
  },
  "metrics": [ { "id": "fps", "group": "FPS", "row": "FPS", "name": "Frame rate", "unit": "",
                 "description": "Frames per second of the app in front (…)" } ],
  "signals": [ { "name": "game.fps", "description": "…", "unit": "fps", "range": [0, 240] },
               { "name": "game.frame_time", "description": "…", "unit": "ms", "range": [0, 50] } ],
  "monitors": [ { "id": "\\\\?\\DISPLAY#DELA0F8#5&1b2c3d4&0&UID4353#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
                  "device": "\\\\.\\DISPLAY1", "name": "AW3423DW", "x": 0, "y": 0, "width": 2560,
                  "height": 1440, "primary": true, "scale": 1.25 } ],
  "known_programs": ["cs2.exe"],
  "volume_supported": true,
  "media_supported": true,
  "windows_notifications": { "supported": true, "denied": false, "off": false, "problem": null },
  "limits": { "layers": 16, "groups": 16, "metrics": 32, "offset": 4000, "gap": 64.0,
              "refresh_ms": [250, 1000] }
}
```

`settings` is as stored (`osd` in the configuration):

- `show_on`: `"all"` (over any window), `"fullscreen"` or `"listed"`.
  - `"fullscreen"` shows it only over a window that covers its monitor, fullscreen or borderless fullscreen. The desktop,
    the taskbar and a maximised window with a title bar don't count.
  - `"listed"` shows it only over the programs in `allow` and those a group or a layer that is on shows `only` in. These
    programs always have the display over them, whatever `show_on` says.
  - A program in `block` never has the display over it, even if it is in one of the other lists.
  - Programs are executable names (`"cs2.exe"`). Case and `.exe` don't matter.
- `groups`, each placed like a layer with `anchor`, `offset` and `monitor`. `scale` and `opacity` are for all its
  layers, on top of theirs. Its layers are those whose `group` is its `id`, in the order of `layers`.
  - `direction`: how they follow one another, `"down"` (each under the one before), `"up"`, `"right"` or `"left"`. `gap`
    is the pixels between them at 100 % (0 to 64), and `align` lines them up across at `"start"` (left or top),
    `"middle"` or `"end"`. A layer that shows nothing at the moment takes no room.
  - The group is one window, drawn where its first layer lies in the order. While it is off (`enabled: false`), none of
    its layers shows.
  - `background`: the style that its layers with `background_from: "group"` take.
  - `plates`: where that style goes. `"shared"` (the default) draws one plate behind everything in the group if the
    style has a plate or a border. Nothing inside then draws a plate or border of its own, but text edges stay. `"each"`
    gives every layer and sub-group that takes the group's background a plate in that style, and draws none around all.
  - `fill`: `true` makes every item of the group as wide as the widest (for `"down"` and `"up"`) or as tall as the
    tallest (for `"right"` and `"left"`), so that plates per item line up. What an item shows keeps `align` inside it.
    With one plate around all, `fill` changes nothing visible. If the field is missing, as in files of earlier versions,
    it is `false`. The page makes new groups with `true`.
  - `when` and `programs`: as a layer's, for its layers that follow their group.
- A group with a `parent` is a sub-group, one item of its main group. `parent` is the `id` of a main group, which is one
  without a parent.
  - The sub-group's layers follow one another inside it. It sits among the main group's own layers where its first layer
    lies in `layers`, or last if it has no layers. The main group's `gap` lies between all its items, layers and
    sub-groups alike.
  - It has no place of its own: `anchor`, `offset` and `monitor` are kept but not used. `scale` and `opacity` are on top
    of the main group's.
  - `arrange_from`: `"group"` (the default) takes the main group's `direction`, `gap`, `align` and `fill`, and `"own"`
    its own. With `fill`, a sub-group is as wide as the main group's widest item, and its own items then fill the
    sub-group.
  - `background_from`: `"group"` (the default) takes the main group's `background` as one plate around the sub-group, or
    no plate if the main group has one around all. Its layers that take their group's background then take the main
    group's style. `"own"` uses the sub-group's own `background` and `plates`.
  - `when`: `"group"` follows the main group's programs. Any other value is a rule of its own, for its layers that
    follow it.
  - A sub-group takes no room while it is off or none of its layers shows over the program in front, and the rest close
    up. A main group that is off hides its sub-groups too.
- `when`, of a layer or a group, comes on top of `show_on`, `allow` and `block`, which say where the display shows at
  all.
  - `"always"`: over every program. A layer with `always` in a group shows in every game at the group's place.
  - `"games"`: over a window that covers its monitor, as `show_on: "fullscreen"` tells one, and over a program Candela
    knows as a game, also in a window. Those are the programs of the game integrations and of the automatic profile
    rules, and installed Steam and Epic games. With nothing in front it doesn't show.
  - `"only"`: only over the `programs` listed. `"except"`: over every program but those.
  - `"group"`: a layer follows its group. This is a layer's default, and for a layer on its own it means always.
- `background`: the plate and the text's edge. Sizes are in pixels at 100 %.
  - `plate` (a plate behind the text), its `color` and `opacity` (0 to 1), `radius` (corners, 0 to 24), `padding` (0 to
    32), `border_color` and `border_width` (0 to 4; 0 is none).
  - `edge`: `"none"`, `"outline"` (a thin dark line all around the text) or `"shadow"` (a dark copy a pixel down and
    right).
  - Layers of earlier versions had `plate` (`true` or `false`) instead. `false` reads as bare text with an outline and 2
    pixels of padding.
- `refresh_ms`: how often the OSD is drawn while it shows: 250, 500, 750 or 1000.
- `style`: the text style every item takes. It has colours as `"#rrggbb"`, sizes in pixels at 100 % (8 to 48; units are
  as large as labels) and `bold`.
- `layers`, drawn in order, with later ones on top:
  - `id`: letters, digits, `_` and `-`, unique.
  - `kind`: `"metrics"`, `"now_playing"`, `"volume"` or `"notifications"`. A kind from a newer version is kept and not
    shown.
  - `group`: the main group or sub-group the layer is in, or `""` if it is on its own. In a group, its `anchor`,
    `offset` and `monitor` are kept, but the group's count.
  - `background_from`: in a group, `"group"` takes the group's background and `"own"` the layer's own `background`.
    `"own"` is the default, and layers of earlier versions read as that.
  - `anchor`: `top_left`, `top`, `top_right`, `left`, `center`, `right`, `bottom_left`, `bottom` or `bottom_right`.
  - `offset`: pixels at 100 % (scaled with the monitor's DPI), inwards from that edge or corner. From a middle, negative
    is left or up.
  - `monitor`: `"foreground"` (the monitor of the window in front), `"primary"`, or a monitor's `id` from `monitors`.
    While that one isn't connected, the primary one is used.
  - `background`: as described above.
  - `cover` (now playing, on by default): the song's cover (see `GET /api/media/art`) left of the title and artist, as
    tall as they are, with rounded corners. Without a cover the layer is just the text.
  - `line` (metrics, off by default): the rows side by side in one line instead of one under the other.
  - `show` and `seconds` (now playing and volume): `"on_change"` shows the layer for `seconds` after the song or the
    volume changes, `"always"` shows it all the time, or for now playing while something plays.
- `fps_signals`: measure the frame rate for lighting and LCD screens too, while the OSD doesn't show it.

A notifications layer shows a card for each notification, the oldest next to the edge the layer is placed by. At most
three alerts show in full, and the others share a card with their names. Other programs' notifications fill up to four
cards in all, but at least the latest one always shows.

- `alerts` (default `true`): Candela's alerts that notify (see [Alerts](alerts.md)), for `seconds` after they came on or
  another fan joined them. With `show` `"always"` (the default) their names stay while they last, with `"on_change"`
  nothing does. An alert that is about to turn the PC off or send it to sleep counts down all the while.
- `windows`: the notifications of other programs, for `seconds` after they came in. It is `"none"` (the default),
  `"held_back"` or `"all"`.
  - `"held_back"` shows only those Windows doesn't put on the screen itself because Do Not Disturb is on. Windows 11
    turns Do Not Disturb on by itself over a full-screen program unless the user has switched that off. Before Windows
    11 22H2, notifications are held back when a full-screen program is in front.
  - Candela looks for them when Windows notes that one came in (within a second) and every 10 s to make sure, and only
    while such a layer shows.
  - They are kept in memory for up to 30 s and are in no log, file or answer. The pictures and `POST /api/osd/preview`
    show made-up ones.
  - Letters the display's font lacks come from the PC's own fonts, as on the screens. Emoji and letters no font on
    the PC has are left out. A message of little else is `New notification`.
- `sound`: `"none"` (the default), `"windows"` or one of `GET /api/sounds`. It is played at `sound_volume` percent when
  Windows holds a notification back, since that comes without Windows' own sound. A notification that Windows shows
  doesn't play it, and neither do Candela's alerts, which have their own. A new `sound` that doesn't exist gets 400.

A configuration from before version 4 gets a notifications layer once, turned on. It goes to the top right, or if
something that is on is there, to the first free corner of top left, bottom left and bottom right.

A metrics layer's `metrics` are listed in order. An entry is either the id of a built-in one (see `metrics` below) or an
object. `{"metric": "gpu_temp", "label": "GPU", "style": {…}, "rules": […]}` is a built-in with a look of its own, and
`{"signal": "wt.speed", "label": "Speed", "unit": "km/h", "decimals": 0, "style": {…}, "rules": […]}` a signal.

- `style` holds any of the text style's fields. Those left out follow the text style.
- `rules`: `[{"op": ">", "value": 1000, "style": {"value_color": "#ff4040"}}]`, with `op` one of `>`, `>=`, `<`, `<=`,
  `=`, `!=`. The first rule that holds for the value changes its colours and weight, but not sizes.
- Neighbours of one group (FPS, GPU, CPU, RAM) share a row. A built-in with a label of its own starts a row that the
  next ones of its group join. A signal gets a row of its own, and so do the 1 % and 0.1 % lows and the frame-time
  graph.
- The graph has no label and spans the layer. Its rules hold for its slowest frame (ms).
- Entries a newer version wrote are kept in the file and not shown.

Older settings are read as before. `position`, `offset`, `scale`, `opacity`, `monitor`, `plate` and `metrics` become the
first layer, and `only_in_games` with `games` becomes `show_on: "fullscreen"` with those games in `allow`.

The rest of the answer:

- `status`:
  - `running`: its thread exists, because it is on or a preview runs. `shown`: something is on screen now. `layers`: the
    ids on screen.
  - `hidden_by_hotkey`: the key hid it. `waiting`: it is on, but not over the window in front. `preview_s`: seconds of a
    preview left.
  - `hotkey`: the key while it works. `hotkey_sign`: what stands on the key where its name doesn't say, such as `Ö` for
    `Oem3`.
  - `hotkey_error`: why the key doesn't work. Either another program has it, or it is a key that only the keyboard
    itself reports and no keyboard with it runs.
  - `error`: a window couldn't be made.
- `foreground`: the window in front and whether it covers its monitor. It is `null` where unknown, off Windows, and when
  asked from another computer.
- `monitors`: `id` belongs to the monitor on its connector and stays the same when other monitors come and go. `device`
  is Windows' number for it now, which moves. A `monitor` setting may be either. One stored by its number gets the `id`
  when the service starts.
- `known_programs`: the programs of the automatic profile rules that count as games (see `game` in [Profiles](profiles.md)),
  to offer for the lists. Empty when asked from another computer.
- `frame_rate`: the latest look at the app in front.
  - `measuring`: the frame-rate thread runs. `problem`: why the frame rate can't be measured, in a sentence.
  - `source`: `"rtss"`, `"etw"` or `null`. `rtss`: RivaTuner Statistics Server runs. `not_in_rtss`: RTSS stands in but
    doesn't measure the program in front. `etw`: `"off"`, `"running"`, `"denied"` (no administrator rights),
    `"refused"` (refused although Candela has the rights, as a game's anti-cheat may; tried again every minute) or
    `"failed"`.
  - `pid` and `process` are `null` when asked from another computer.
  - `lows`: `{"low_1": 97.5, "low_01": 71.2, "frames": 1440}`, the 1 % and 0.1 % lows of the last 10 seconds and how
    many frames they are of, or `null` (see [The lows and the frame-time graph](#the-lows-and-the-frame-time-graph)).
- `metrics`: the built-in metrics.
  - FPS: `fps`, `frame_time`, `fps_low_1`, `fps_low_01`, `frame_graph`.
  - GPU: `gpu_temp`, `gpu_hotspot`, `gpu_load`, `gpu_clock`, `gpu_memory_clock`, `gpu_power`, `gpu_vram`, `gpu_fan`.
  - CPU: `cpu_temp`, `cpu_load`, `cpu_clock`, `cpu_power`.
  - RAM: `ram_used`. VRAM and RAM fall back to a load in % where no size is known.
  - `row`: the label of the row the metric starts, as the display draws it in the web interface's language. That is its
    group's label, or `"1% low"` and `"0.1% low"` (in German `"1 % Low"`), and `null` for the graph.
- `volume_supported`, `media_supported`: whether the volume and the song playing can be read here (Windows; the volume
  in demo mode too).
- `windows_notifications`: whether Windows' notifications can be read. Windows is asked while a layer's `windows` isn't
  `none`. Otherwise this is what the last look said.
  - `supported`: this is Windows. `denied`: notification access is off in Windows' settings. `off`: notifications are
    turned off there, so Windows drops them.
  - `problem`: the reason in a sentence, or `null`.
- Off Windows the answer has `supported: false`,
  `note: "the on-screen display is not supported on this system (it is for Windows)"`, the same text in
  `frame_rate.problem`, and empty `signals` and `monitors`.

## A layer as a picture

`GET /api/osd/layers/{id}/picture?scale=1` draws a layer on its own as the overlay draws it, with the values now, as a
PNG (`Cache-Control: no-store`). The header `X-Candela-Size: 220x96` gives its size at 100 %. `scale` (0.25 to 4) only
adds pixels, for the page's zoom and the screen's pixel ratio.

`GET /api/osd/groups/{id}/picture?scale=1&program=cs2.exe` draws a group as its window shows it, with its layers that
are on. With `program` it has only those that show over that program in fullscreen. `-` stands for a program in a window
that is no game and that nothing names. A sub-group's picture is the sub-group as it looks in its main group. A group
with no layer to draw is a short note without parts.

Each part's place in the group at 100 % is in `X-Candela-Parts: main 0 0 220 96;volume 0 102 140 30` (id, x, y, width,
height, `;` between them). A main group's sub-groups are parts too, keyed `group:<id>`, each followed by its layers'
parts (`group:perf 0 0 236 112;fps 8 8 220 96;clock 0 120 140 30`).

Layers that show on a change are drawn anyway, with a sample where nothing plays. A now-playing layer with `cover` has a
neutral grey square where the song has no cover, nothing plays or the system can't say. Asked from another computer, the
now playing and volume layers are always samples. An unknown id gives 404. Asked from this PC, a frame-rate metric
starts measuring as the display would.

## The frame rate

Candela counts each app's frames itself with Windows' graphics events: ETW, as PresentMon does, with the DXGI, Direct3D
9 and display kernel present events. The session is named `Candela-FrameRate`. Windows allows it only with administrator
rights (or to members of Performance Log Users), and Candela runs it also while RivaTuner Statistics Server runs. Without
the rights, RTSS's numbers are used while its shared memory can be read. A session refused although Candela has the
rights is tried again every minute, since a game's anti-cheat may refuse it, and RTSS stands in meanwhile. Frame time is
RTSS's last one, or ETW's average over the last second.

The frame-rate thread runs while the settings want frames: `fps_signals`, a metrics layer that is on with a frame-rate
item while the display is on, or `game_frames` in the [history's settings](sensor-history.md). It then runs from the
service's start, since an anti-cheat may refuse a session made while its game runs. Otherwise it runs only while the OSD
shows a frame-rate metric (brought up by a preview, for example). It ends 5 s after nothing needs it and drops the
session. While it measures, it publishes `game.fps` and `game.frame_time` (ms). They are
removed when nothing presents in front or measuring stops.

## The lows and the frame-time graph

With Windows' graphics events Candela also keeps each frame's time, for up to 16384 frames, in memory taken once. A
frame's time is the time since the app's previous present (what PresentMon calls `MsBetweenPresents`).

The 1 % low is 1000 divided by the average time (ms) of the slowest 1 % of the frames of the last 10 seconds. Of n
frames that is ⌈n / 100⌉, at least one. The 0.1 % low is worked out likewise with ⌈n / 1000⌉. This is CapFrameX's "1%
low average", which averages the frames at or above the 99th percentile frame time: the same frames but for ties.
CapFrameX's "integral" lows, which it says are MSI Afterburner's, are another measure (the frame at which the slowest
frames add up to 1 % of the time) and can read higher or lower.

With frame generation whose frames the card spaces (DLSS on RTX 50 cards), the game presents a rendered frame's frames
together. After 8 such rounds in a row, each frame of a round gets an equal share of it. Runs of rounds too short to
tell leave the lows and the graph out when they are more than a twentieth of the frames.

Events arrive up to a second late, so a frame is counted 1.25 s after it happened. The lows wait for frames over at
least 1 s. The count starts over when another app is in front, or after a pause of more than 2.5 s (loading, minimised). After
alt-tab only frames from the moment the app came back in front count.
The lows are published as `game.fps_low_1` and `game.fps_low_01` while there are some, and removed like `game.fps`.

The frame-time graph shows the last 4 seconds in 120 points, each the slowest frame of its slice of time. Its top is
twice the average frame time, so steady frames sit halfway and a stutter reaches the top.

RTSS's shared memory has no time for each frame. While RTSS stands in, there are therefore no lows and no graph, and the
OSD says "not with RTSS".

## Changing

`PUT /api/osd` (this PC only) takes any of `enabled`, `hotkey`, `show_on`, `allow`, `block`, `style`, `groups`,
`layers`, `fps_signals` and `refresh_ms`, and returns the same view as `GET`. Fields left out keep their values, `null`
restores a default, and any other field gives 400 `unknown setting "x"`. `groups` and `layers` each replace the whole
list. Values are checked and tidied:

- `hotkey` is written canonically (`"shift+ctrl+p"` becomes `"Ctrl+Shift+P"`). `""` means no key. The rules are those of
  every hotkey (see [Hotkeys](quick-control.md#hotkeys)), and it can't be one that another hotkey has.
- `allow`, `block`: at most 64 programs of up to 64 characters. They are trimmed, a path is cut to its file name, and
  duplicates are dropped.
- `style` and items' styles: colours `"#rrggbb"`, sizes 8 to 48.
- `layers`: at most 16.
  - Ids are unique and have up to 32 characters, and so do names.
  - `scale` is clamped to 0.5 to 3, `opacity` to 0.2 to 1, each `offset` to −4000 to 4000 and `seconds` to 1 to 30.
  - `monitor` has at most 256 characters, and blank means `"foreground"`.
  - `group` must name one of `groups` (400 `there is no group "x"`). `programs` is as `allow`.
- `groups`: at most 16, with ids unique among groups.
  - `scale`, `opacity`, `offset` and `monitor` are as a layer's, `gap` is 0 to 64.
  - A main group's `when` of `"group"` is stored as `"always"`, a sub-group's stays.
  - `parent` must name another group that has no parent itself (400 `there is no group "x"`,
    `a group can't be in itself`, or `"x" is in a group itself; groups go one level deep`).
- `background`: colours `"#rrggbb"`. `opacity` is clamped to 0 to 1, `radius` to 0 to 24, `padding` to 0 to 32 and
  `border_width` to 0 to 4 in steps of 0.5.
- `refresh_ms`: kept to 250 to 1000, to the nearest 250.
- `metrics`: at most 32 per layer, each a known id or an entry as above. A signal has 1 to 128 characters, a label up to
  32 and a unit up to 16. `decimals` is 0 to 3, and there are at most 8 rules. A built-in entry with nothing of its own
  is written as its id.

Errors are 400 with the reason, such as `hotkey: O: keys that type something need Ctrl, Alt or Win with them`.

`POST /api/osd/preview` (this PC only) shows the OSD for `{"seconds": 6}`. The body is optional, and `seconds` is 1 to
30, 6 by default. The preview has every layer that is on, even while the display is off, hidden by its key or waiting.
The answer is `{"ok": true, "seconds": 6, "program": null}`. With `"program": "cs2.exe"` only the layers show that would
show if that program were in front, and `-` stands for one no group or layer names. It gives 400 off Windows, for a body
that isn't that JSON, and for a program that isn't a file name.

While the OSD is off there is no window and no thread. While it shows, it is updated every `refresh_ms` (4 times a
second by default). While it is hidden by its key or waiting, it is updated once a second, and the key acts at once
either way.
