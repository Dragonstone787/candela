# Where devices are on the layout

The web interface's layout is a canvas from 0 to 100 on both axes. Every device has a rectangle on it (`placement`, see
[Devices](devices.md)). This page covers pieces of a device with a place of their own, where a device goes by itself,
and the drawings.

## Parts

A part places a piece of a device on the canvas on its own. That piece can be a whole zone (one fan of a hub), several
whole zones (a hub port's row of fans) or a run of LEDs of a zone (one strip of a daisy chain). Parts only move LEDs on
the canvas; the LEDs keep their order in the device's frames.

```json
{ "parts": [ { "zone": 1, "start": 0, "count": null, "name": "Rear fan",
               "x": 70, "y": 20, "w": 14, "h": 14, "rotation": 0, "mirror": false },
             { "zone": 0, "start": 20, "count": 20, "name": "Top strip",
               "x": 10, "y": 2, "w": 60, "h": 3, "rotation": 0, "mirror": false } ] }
```

- `zone`: zone index; `start`: first LED of the run within the zone (default 0); `count`: number of LEDs, or `null` (the
  default) for the rest of the zone; `name`: an optional label (trimmed, at most 64 characters). The rectangle fields
  are those of `placement`.
- `zones` (only present when set): the part holds this many whole zones from `zone`, 2 or more. `start` and `count` are
  then 0 and `null`. The zones keep their arrangement from the device's drawing (their `rect`s), and the box around them
  fills the part rectangle.
- `group` (only present when set): the row the part holds (`"Port 2"`). Its zones are looked up by that name whenever
  the layout is built, so the part follows the row when fan counts change. While the row has no fans, the part is
  ignored but kept.
- `header` (only present when set): what is on a motherboard's header, by its name in the drawing's `headers` (see
  [Headers](#headers) below). Its zones are looked up by that name. `label` beside it, which is only read and never
  saved, is what to call it: the component the setup names (`"QL120 RGB"`), else the header.
- `ring` (only present when `true`): the part is a ring, such as one fan of an ARGB header's chain. Its LEDs sit evenly
  round the part rectangle, clockwise with the first at the top, instead of where the zone's layout puts them.
  - Effects that go round a zone (Chase, and Gauge filling `along` its zone) go round this ring. Other effects,
    screen-ambience edge maps and Chroma key names keep the zone's own numbering.
  - It works for a part of one zone, whether a run of it or the whole zone. A part of several zones ignores it.
- `PATCH` with `parts` replaces the whole list (`[]` removes all parts). A device has at most 64 parts; with more, the
  answer is 400 and nothing in the request is applied. `count` is at least 1. Parts are saved per device, like
  `placement` (not per profile).
- Parts claim LEDs in list order; an LED already claimed by an earlier part stays with it. A part whose zone or LED
  range doesn't fit the device's current zones is ignored for the layout but kept, because zones can shrink and grow
  again.
- A part covering its whole zone lays the zone out with the zone's own layout (ring, matrix, ...) inside the part
  rectangle. For a part covering a run, the run's bounding box is stretched to fill the part rectangle on each axis
  along which the run has extent, so a run of a strip spans the width. An axis without extent stays centred. Then the
  part's `mirror` and `rotation` apply around its own centre.
- `link` (only present when set): the part moves with the devices that have this `link` (see `link` in
  [Devices](devices.md)) and stays where it is when its own device moves. An AIO's pump head on a motherboard's CPU
  socket moves with the board this way (see [CPU sockets](#cpu-sockets) below). A link is trimmed and has at most 64
  characters; `""` or left out means not linked.
- LEDs in no part stay in the device rectangle. Zones that parts cover completely give up their band, and the remaining
  zones share the rectangle as bands. If every LED is in a part, the device rectangle holds no LEDs. It is still the
  device's handle in an editor, except for a device placed as its rows (see [Rows](#rows)).

## Rows

Some devices come in rows, such as a UNI HUB SL-INF with fans on two or more ports, which has one row per port. The
device's `rows` lists them. Such a device is always placed as its rows: one part per row, with `group` set to the row's
name and no `link`, so each row is placed, moved and turned on its own. The device then has no place of its own on the
layout, as every LED is in a row, and editors show no box for it.

The service keeps this at start, after each scan and whenever the rows change. That also brings over layouts saved by an
older version:
- A row without a part gets one, exactly where the row sits in the device's placement. The first time, that placement is
  saved with it. A part of exactly a row's zones without a `group` (saved before rows had names) becomes that row.
- A part whose row is gone (a port set to no fans) is removed; the other rows stay where they were placed. Rows are
  found by name, so a row follows its fans when the zones before it change.
- A device down to one row is one piece again: it goes where that row was, and its row parts are removed.
- Other parts of the device (a run of a zone, a pump head on a socket) are kept. A `PATCH` that leaves the row parts out
  gets them back.

## Headers

What is on a motherboard's addressable headers is placed the same way: one part per item of its drawing's `headers` (a
strip, or a row of the same fans), with `header` set. Unlike a hub, the board keeps its own box and place:
- Only headers with LEDs have items. A header without any isn't on the layout, in the drawing's outline or in the
  device's `parts`; its setup still lists it.
- A new item goes just below the board, or to the nearest place with room.
- The part of a header that has no LEDs any more is kept in the settings and used again when the LEDs are back.
  - `PATCH` with `parts` doesn't remove it, unless a part sent is on the same header. The parts sent and kept are at
    most 64 together, with those sent coming first.
  - When other parts are set up on the header, their item takes its place and name.
  - A `header` name the board doesn't have is left out when saved.
- `PATCH` with `parts` that leave out an item puts it back with the board: it hangs below the board and moves with it.
  It stays so (`headers_with_board` in the device's settings) until a part holds it again.
- A header the user placed already (whole, or runs of it) stays as it is.
- A header's part doesn't move when its board does (editors leave it).
- 12 V RGB headers have one LED whether or not something is plugged in, so they are drawn on the board and aren't items.

`POST /api/devices/{id}/split_rows` is kept for older pages. It makes sure the rows are placed, leaves rows already
placed where they are, and returns the device; 400 for a device without rows.

## CPU sockets

A zone whose drawing says `"mount": "cpu"` (an AIO's pump head, a CPU block) can sit on a motherboard's CPU socket (a
`slots` entry of kind `cpu`). It then becomes a part of its own that holds the whole zone, centred on the socket at the
board's scale and turned like the board, with the proportions of the drawing. The part's `link` is the board's, so
moving the board takes it along; the board gets a link if it had none. The rest of the device (a radiator and its fans)
stays where it is.
- By itself: the service does this when a device with such a zone and a board with a socket are both on the layout and
  that zone was never placed on its own. It takes the free socket nearest to the pump head (a second AIO takes the next
  one) and saves the board's and the device's first placements with it.
  - It happens once per device, for new devices and for layouts saved by an older version alike. A pump head already
    placed on its own (by hand) is left where it is.
  - Afterwards the pump head stays wherever it is put, and rejoining it into the device keeps it there.
- `POST /api/devices/{id}/pump_on_socket` does it now. With `{}` it takes the free socket nearest to the pump head (the
  device's own pump head doesn't count as taking one), with `{"board": "<device id>", "socket": "AM5"}` that socket. A
  part already holding the zone moves there and keeps its name.
  - It returns the device. 400 when the device has no such zone on the layout, no board with a socket is on the layout,
    every socket is taken, or the socket isn't found.
  - Unlinking is `PATCH` with the part's `link` removed.

## PCIe slots

A graphics card can be locked in a motherboard's PCIe x16 slot (a `slots` entry of kind `gpu`, named `PCIEX16_1`,
`PCIEX16_2` … from the CPU outwards). It then lies along the slot at the board's scale, turned and mirrored like the
board, with its bracket end at the board's rear edge and its top edge 4 mm above the slot. It gets the board's `link`
(the board gets one if it had none), and the slot is kept in the card's settings as `mount`.

Whenever the layout is rebuilt, the service puts each mounted card where its slot is now. Moving or turning the board,
or giving it another shape, takes the card along, and a card moved on its own goes back into its slot. A card whose slot
is gone (a board with fewer slots now) takes the board's first free one.
- `POST /api/devices/{id}/gpu_in_slot` with `{}` puts the card in the free slot nearest to it, or with
  `{"board": "<device id>", "slot": "PCIEX16_2"}` in that slot. It returns the device. 400 when the device isn't a
  graphics card on the layout, no board with a PCIe slot is on the layout, every slot is taken, the slot isn't found, or
  only one of `board` and `slot` is given.
- `DELETE /api/devices/{id}/gpu_in_slot`, or `PATCH` with `"mount": null`, takes it out. The card stays where it is (or
  goes to the `placement` sent with it) and loses its link. The web interface sends
  `{"placement": ..., "mount": null, "link": ""}` when the user drags a card away. Any other `mount` value is refused
  (400).

## Board shape

A motherboard Candela doesn't know by name is drawn in the shape the user picks. It can be of any brand: ASUS boards
without a spec, MSI, Gigabyte, ASRock, a board through OpenRGB. The shape is saved in the board's settings as `board`:

```json
{ "form": "atx", "screen": "none", "io_rgb": false, "chipset_rgb": false, "dimms": 4 }
```

- `form`: `eatx` (277 × 305 mm), `atx` (244 × 305), `micro_atx` (244 × 244) or `mini_itx` (170 × 170). Boards are drawn
  upright, the rear I/O at the top left.
- `screen`: an LCD, which becomes the drawing's `screen`. It is upright on the I/O cover (`io_cover`, as ASUS's 5"
  panel), lying on the VRM heatsink above the socket (`vrm`, as Gigabyte's and MSI's), lying on the chipset (`chipset`)
  or not there (`none`). Mini-ITX boards take `io_cover` instead of `vrm`.
- `io_rgb`, `chipset_rgb`: a lit I/O cover or chipset heatsink (diffuser in the drawing).
- `dimms`: 2 or 4 memory slots (Mini-ITX boards always have 2).
- Every field may be left out (the defaults above). `PATCH {"board": {...}}` sets the shape and `{"board": null}` goes
  back to the default.
  - The board's drawing and its slots follow: `CPU`, `DIMM_A1` … or `DIMM_A`, `DIMM_B`, and `PCIEX16_1` … (E-ATX has
    three x16 slots, ATX and Micro-ATX two, Mini-ITX one).
  - Its saved placement follows too, keeping its scale and its top-left corner, as do a pump head on its socket and
    cards in its slots. LEDs keep their places in the board's drawing.
  - 400 for a board with a drawing of its own (`board` is `null` in its view).

## Default placement

A device without a saved placement starts at its kind's usual spot (a case on the left, the desk below) at its true
size. That is its drawing's `size_mm` at 16 mm per canvas unit, as the canvas is 1.6 m square. A 120 mm fan is 7.5 units
wide, and a Dominator Titanium stick (its top edge, 135.9 × 7.7 mm) is 8.49 × 0.48, upright (rotated 90°).

## Placements follow their drawing

A saved placement remembers the size of the product drawing it was made for (`drawing_mm` in the device's settings). The
drawing can change size, for example when fans are added to a hub port, an AIO's fan row is turned off or an LS100 is
set up for another monitor. The placement then keeps its scale on each axis and takes the new size, so the drawing is
never stretched. The top-left corner stays (the centre for rotated devices). Parts still inside the old rectangle move
and grow with it, and parts of whole zones keep their zones' proportions.

Product drawings are real sizes: they may be scaled but are never stretched. A placement whose proportions are off by
more than 2 % (saved before sizes were kept, or sent stretched) is fitted back to them, at the scale of the side nearer
the true size. If a device's only zone is the whole drawing (a RAM stick) and it was placed as a part of its own, the
device is moved to where that part is and the part is dropped.

Generic drawings (no product) and parts that are runs of LEDs keep whatever shape the user gave them.

## Drawings

`GET /api/devices/{id}/drawing` returns a front-view line drawing of the product, in millimetres, with every LED placed
on it:

```json
{ "gen": 7,
  "size_mm": [360.0, 223.05],
  "product": { "id": "lianli.galahad2_lcd", "name": "Galahad II LCD", "vendor": "Lian Li",
               "variant": "360 · stock fans" },
  "exact": true,
  "paths": [ { "role": "body", "d": "M150.1 150 L210 150 A6 6 0 0 1 …", "lod": 1, "zone": null },
             { "role": "diffuser", "d": "M146.4 154.38 …", "lod": 1, "zone": 0 } ],
  "leds": [ { "x": 148.25, "y": 157.31, "w": 3.0, "h": 6.0, "shape": "rect", "zone": 0, "copies": [] } ],
  "zones": [ { "name": "Pump head", "start": 0, "count": 12, "product": "lianli.galahad2_lcd.pump",
               "rect_mm": [143.93, 150.0, 72.15, 73.05], "mount": "cpu" } ],
  "screen": { "lcd": "virtual_lcd:aio", "rect_mm": [154.14, 160.66, 51.72, 51.72] } }
```

- `size_mm`: the product's width and height, which its placement is the rectangle of. Origin top-left, y down.
- `full_mm` (only when larger): the width and height of all that is drawn. What is plugged into a motherboard's headers
  hangs below the board, at `y` over `size_mm[1]`.
- `headers` (only when there are any): what is on a motherboard's headers, those with LEDs only:
  `{"name": "ADD_GEN2_3 · QL120 RGB · 1–3", "header": "ADD_GEN2_3", "label": "QL120 RGB", "zone": 0, "zones": 3}` (see
  [Headers](#headers)).
- `leds`: exactly one entry per LED, in output order (all zones concatenated, as in frames and `/api/layout`).
  - `x`, `y`: the LED's centre. The engine places LED `i` at `(x / size_mm[0], y / size_mm[1])` in the device's own
    space, so the drawing and the effects agree. That is the `lx, ly` of `/api/layout`; where there is a `full_mm`, the
    engine divides by that.
  - `w`, `h`: the size to draw it. `shape`: `dot` (a circle), `rect` (a strip SMD or light-bar segment) or `key` (a
    keycap face).
  - `copies`: further places that show the same colour without being addressable, such as the SL-INF frame strip's twin
    on the fan's bottom edge. Draw them lit like the LED.
- `zones`: per zone its name, first LED (`start`) and `count` in `leds`, the component id (`product`, or null) and its
  area `rect_mm` `[x, y, w, h]`. `mount` (only present when set) is the kind of slot of another product the zone sits
  on. It is `"cpu"` for a pump head or CPU block (the Galahad II LCD's pump head, Corsair's pump heads and XC5/XC7
  blocks), which the layout puts on a board's CPU socket (see [CPU sockets](#cpu-sockets)).
- `paths`: SVG path data in millimetres. Use the even-odd fill rule (rings are drawn as two circles).
  - `role`: `body` (the filled silhouette; stroke its outline), `detail` (lines inside: hubs, blades, keycaps, slots),
    `recess` (an opening one looks into, darker: a cooler's fins), `trim` (a metal strip or bracket, lighter), `screen`
    (an LCD's picture area), `diffuser` (a light guide or strip that glows with its zone's LEDs), `outline` (a thin line
    that isn't the product's body: a zone's area in a generic drawing, an empty chain).
  - `lod`: 1 silhouette, 2 main details, 3 fine details.
  - `zone`: the zone a path belongs to (diffusers, chains), for highlighting, or null.
- `product`: catalogue id, product name, vendor and the configuration drawn (`variant`, or null). `exact: false` marks a
  generic drawing made from the zones for products Candela has no model of. There `product.id` is `generic.<kind>`
  (`generic.fan`, `generic.led_strip`, ...), `product.name` like "Generic fan", `vendor` null and `variant` the LED
  count ("8 LEDs").
- `screen`: for products with an LCD (the Galahad II LCD's pump head, the X870E Extreme's I/O cover, a COMMANDER CORE's
  ELITE LCD pump head), the LCD's id (`GET /api/lcds`) and the picture's area, where its live preview goes. `screen` is
  null for products without one. `lcd` is null when the screen isn't known (not running, or not paired: see
  `screen_pairing`). `"round": true` (only present when set) is for a round screen paired with the device, drawn clipped
  to a circle.
- `slots` (only when there are any): places where another device goes, as
  `{"kind": "memory", "name": "DIMM_A1", "rect_mm": [x, y, w, h]}`. The layout offers to put a device of that kind
  (`DeviceKind`) on a slot: centred on it, along its long side, at the board's scale. Motherboard drawings are upright,
  with the rear I/O at the top left and the slots below the socket.
  - Kind `cpu` is a CPU socket, where a zone with `"mount": "cpu"` goes, centred and turned like the board (see [CPU
    sockets](#cpu-sockets)). It is a list, because a dual-socket board has two, `CPU1` and `CPU2`. Every motherboard
    drawing has at least one. On ASUS's AM5 boards it is `AM5`, where their form factor has it. On generic and unknown
    boards it is `CPU`, where ATX boards usually have it (a guess).
  - Kind `gpu` is a PCIe x16 slot (`PCIEX16_1` …), where a graphics card goes, along the slot with its bracket at the
    board's rear edge (see [PCIe slots](#pcie-slots)).
- `gen`: the layout generation (as in `/api/status`). Refetch the drawing when it changes. Options in the `layout`
  group, the setup and zone sizes change drawings.

Drawings carry no logos or trademarks. They are drawn from published dimensions. Where a maker gives none, as for the
ROG Astral's light bar, the shape follows product photos. The docs of `candela_core::products` say for each product what
is a guess.

## Layout (canvas preview)

`GET /api/layout`

```json
{
  "gen": 2,
  "canvas": [100, 100],
  "devices": [ { "id": "...", "name": "...", "kind": "fan",
                 "placement": { "x": 6, "y": 4, "w": 16, "h": 16, "rotation": 0, "mirror": false },
                 "parts": [], "led_start": 0, "led_count": 20,
                 "zones": [ { "name": "Rings", "led_count": 20 } ] } ],
  "leds": [ [0.14, 0.08, 0, -1, 0.5, 0.28], [0.15, 0.09, 0, -1, 0.6, 0.32] ]
}
```

Each `leds` entry is `[x, y, deviceIndex, part, lx, ly]`:

- `x`, `y`: the LED's position on the canvas, normalised to 0..1.
- `deviceIndex`: index into `devices`.
- `part`: index into that device's `parts` of the part holding the LED, `-1` when it is in the device rectangle.
- `lx`, `ly`: the LED's position in the device's own space, 0..1 (see [Per-device
  effects](scene.md#per-device-effects)), for per-device previews.

LED `i` is the `i`-th colour in a live preview frame. Placements and parts are in canvas units (0..100). Clients that
only need positions can read the first three values.
