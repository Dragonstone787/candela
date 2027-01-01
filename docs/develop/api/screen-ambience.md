# Screens (screen ambience)

Screens here are monitors. For the small displays on hardware, see [LCD screens](lcd-screens.md).

The `screen_ambience` effect colours LEDs from the picture at the edges of a monitor, like an ambient-light TV. It is
meant for LED strips behind a monitor. Capture only runs while an enabled layer uses the effect, be it a linked layer or
one of a connected device's own effects.

Candela captures the picture through the operating system's screen-capture interfaces and never touches game processes.
On Windows that is DXGI desktop duplication, which OBS and Discord also use, and Windows.Graphics.Capture while a game
keeps taking the screen away from it. The picture is downscaled on the GPU to a small grid (64 cells on the long side),
so capture costs very little CPU.

Protected video (DRM) captures as black. The effect then holds the last colours for `hold_ms` (500 by default) and fades
out over `fade_ms` (1000) instead of flashing. It does the same when capture is lost. While a game runs, a black picture
is the game's own and the LEDs follow it at once. A game counts as running, as for the games' SMBus hold, when a game
integration says so, when the program of a library game or an automatic rule runs, or on Windows when a window fills its
monitor and its program isn't a browser, a video player or the like.

A lost capture is opened again after 0.1 s, then less often, up to every 2 s. While the PC is locked or a prompt for
administrator rights is up, the pauses grow up to 15 s.

`GET /api/screens`

```json
{
  "screens": [ { "index": 0, "id": "\\\\?\\DISPLAY#DELA0F8#5&1b2c3d4&0&UID4353#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
                 "name": "DELL U2723QE", "width": 3840, "height": 2160, "primary": true, "hdr": false } ],
  "capture": { "active": true, "screen": 0, "screen_id": "\\\\?\\DISPLAY#DELA0F8#…", "fps": 30.0,
               "state": "ok", "backend": "dxgi", "error": null }
}
```

Each screen has a stable `id`. On Windows it is the monitor's device path, which carries the monitor's own ids on its
connector, or else the GDI name such as `\\.\DISPLAY1`. The demo's test pattern is `test-pattern`. A screen-ambience
layer with `screen_id` follows that monitor while it is connected, wherever it is in the list, so plugging in another
monitor doesn't switch the picture. Without that monitor the layer goes by its `screen` index, so an editor should set
both. Only one monitor is captured at a time: the one the first screen-ambience layer follows (linked layers first, then
the device scenes, then the groups). A layer on another monitor gets no picture and fades out, so with two monitors one
backlight stays dark. The Effects page says "Only one monitor at a time" on such a layer.

`capture.screen` is the index actually captured and `capture.screen_id` its id.

`capture.state` is one of these:

- `idle`: no layer uses the screen, the lights are off, or the screen is off or the PC locked (nobody looks: the layers
  fade out as without a picture).
- `ok`
- `black`: the picture is all black, for example protected video.
- `lost`: capture failed and is being retried.
- `unsupported`: there is no capture backend on this platform (Linux, for now).

A game in exclusive fullscreen can take the screen away from desktop duplication right after every reopen, so that
capture is lost again and again. The last real picture is held then, and `error` says so and names the program whose
window fills the monitor. The name is from the list of running programs, and the program's process isn't opened. If
nothing can be captured at all for 10 seconds, for example because the PC was locked, the held picture is let go.

`capture.backend` is `dxgi` (desktop duplication), `wgc` (Windows.Graphics.Capture, Windows 10 1903 or later), or
`test_pattern` in the demo. Capture switches to `wgc` by itself while desktop duplication keeps being lost, and stays
with it while it delivers pictures. It goes back to `dxgi` once the window in front no longer fills the monitor, or
after five minutes to try again. It also switches when desktop duplication can't be opened five times in a row (about
3 s), as on a laptop where Candela runs on the graphics card that doesn't drive the monitor, or while four other
programs capture. It then keeps `wgc` for the five minutes, window or not. A locked PC or a UAC prompt doesn't count. A
`wgc` that shows nothing, or only black, within three seconds is given up for a
minute. Candela asks Windows to draw no capture border, but builds before 20348 (Windows 10) can't leave it out. There a
yellow border surrounds the monitor while `wgc` captures.

Capture needs Windows 10 1607 or later, and the service has to run in the user's desktop session (not as a session-0
Windows service). On a platform without a backend, screen 0 is a moving test pattern in `--demo` mode, with letterbox
bars and black-frame episodes, so the effect can be tried anywhere.

## Edge maps

Each entry of the effect's `map` parameter (kind `edge_map`) places a range of LEDs along one monitor edge:

```json
{ "device": "corsair_lighting_node:1b1c:0c1e:XXXX", "zone": 0, "first": 0, "count": 21,
  "edge": "left", "start": 1.0, "end": 0.0 }
```

- `device`, `zone`: the device id and zone index.
- `first`, `count`: the LEDs within the zone, so one zone of chained strips can cover several edges. `first` defaults to
  0, and `count: null` means to the end of the zone.
- `edge`: `top`, `right`, `bottom` or `left`, as seen from in front of the monitor.
- `start`, `end`: where the first and last LED of the range sit along the edge, 0..1. The edge runs from left to right
  for `top` and `bottom`, and from top to bottom for `left` and `right`. `start > end` means the strip runs the other
  way.

LEDs that no entry covers follow the effect's `unmapped` setting. For a monitor backlight with a setup (the LS100),
`GET /api/devices/{id}/edge_map` builds the entries from its strips (see [Edge map](device-setup.md#edge-map)).

With `letterbox` on (the default) the effect leaves out letterbox and pillarbox bars. A new bar counts once the opposite
side has had one too for 2 s. Subtitles and logos don't shrink the bars: a line counts as bar while at least three
quarters of it is dark, and a bar stays while its outer sixteenths stay dark. Centred subtitles of up to seven eighths
of the width therefore sit inside it. Picture that really fills a bar shrinks it after 0.5 s.
