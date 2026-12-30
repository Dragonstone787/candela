# Components, shared files and device rules

JSON files that teach Candela a part or a device without code. How to write them, step by step:
[Device rules and components](../devices/device-rules-and-components.md).

## Components

A component is the LED layout of a part on a controller Candela already speaks to,
as a JSON file (`candela.component/1`, see `candela_core::products::component`):

```json
{ "format": "candela.component/1", "id": "user.my_fan", "name": "My fan",
  "vendor": "Lian Li", "kind": "fan", "size_mm": [120, 120],
  "groups": [
    { "name": "Hub ring", "shape": "ring", "count": 8, "center": [60, 60], "radius": 20,
      "start_deg": 0, "clockwise": true, "led_mm": 4 },
    { "name": "Outer ring", "shape": "ring", "count": 24, "center": [60, 60], "radius": 54,
      "start_deg": 180, "clockwise": false },
    { "name": "Bar", "shape": "line", "count": 10, "from": [10, 110], "to": [110, 110], "reverse": true },
    { "name": "Spots", "shape": "points", "points": [[5, 5], [115, 5]] },
    { "name": "Arc", "shape": "arc", "count": 5, "center": [60, 60], "radius": 40,
      "start_deg": -90, "end_deg": 90 }
  ],
  "fits": ["lianli_wireless:200"], "description": "", "author": "", "version": 1 }
```

- Positions are millimetres from the box's top-left corner, and angles are degrees clockwise from 12 o'clock. The wire
  runs group after group, each from its first LED (`reverse` turns a group round).
- `kind` picks the drawing: `fan`, `round` (a pump head or a block), `strip` or `other`.
- `mount` (optional): `"cpu"` for a pump head or CPU block, which the layout puts on a motherboard's CPU socket.
- `id`: 3 to 64 lower-case letters, digits, `.`, `_`, `-`.
- `fits`: where the component can be used.
  - `lianli_wireless:<code>`: a fan of that type on Lian Li's L-Wireless controller.
  - `corsair_icue_link:<type>`: every model of a device type on a Corsair iCUE LINK hub.
    `corsair_icue_link:<type>:<model>` is that model only. Both are decimal numbers, as the hub reports them.
  - `argb`: a plain addressable fan or strip. It goes on any LED channel (an `led_channels` setup: a motherboard's ARGB
    header, a Lighting Node, an NZXT hub, ...) and, matched by its LED count, on a Commander CORE's RGB ports.
  - `corsair_rgb`: a fan, strip or block on Corsair's older RGB channels and ports. It is chosen by hand on any LED
    channel, and matched by its LED count on a Commander CORE's ports first. A part that fits `corsair_rgb` fits `argb`
    too, but not the other way round.
- `copies` (optional): `[{"led": 0, "at": [x, y]}]`, second places where an LED (from 0, in wire order) shows, at most 512.
- A component has at most 255 LEDs and 16 groups, sides of 5 to 2000 mm, and every LED in the box (give or take 10 %).

When several components fit a slot, the user's own wins, else Candela's. Candela has `lianli.sl_inf_wireless_120` for
fan types 36–39, one for every other wireless fan type it knows, and the iCUE LINK devices listed under Modules. For an
iCUE LINK device, among components from the same source, one made for its model wins over one for every model of its
type.

- `GET /api/components` returns `{"components": [{"id", "name", "vendor", "kind", "source"
  ("built_in", "user"), "led_count", "fits", "fits_text" (the fits named:
  "Lian Li wireless fan type 36", "iCUE LINK QX RGB"), "version", "description",
  "author"}], "notes": [...]}`. `notes` are files in `<config dir>/components/` that couldn't be used. The other makers'
  wired fans and strips (`GET /api/parts`) are in this list too.
- `GET /api/components/{id}` returns
  `{"component": {...}, "source", "preview": {"led_count", "positions": [[x, y], ...], "names": [...]}}`.
- `POST /api/components/check` with a component checks it without saving: `{"ok":
  true, "preview": {...}}`, or 400 with what is wrong.
- `PUT /api/components/{id}` saves the user's component as `<config dir>/components/<id>.json`, puts it in use and looks
  for devices again: `{"ok": true, "notes": [...]}`. The body's `id` must match. Candela's own components can't be
  replaced, with two exceptions: its layouts of Lian Li's wireless fans other than the SL-INF, and the other makers'
  wired fans and strips. Those come back when the user's file is deleted.
- `DELETE /api/components/{id}` deletes the user's component's file, then looks for devices again.

`PUT` and `DELETE` write files, so they only work from the PC Candela runs on (403 otherwise).

### Device rules

A device rule (`candela.device/1`, see `candela_drivers::rules`) has a driver
open a device it doesn't know by its USB ids, as one it does know:

```json
{ "format": "candela.device/1", "id": "asus.aura_rev2",
  "name": "Aura LED controller (rev. 2)", "vendor": "ASUS",
  "usb": { "vid": "0b05", "pid": "19f1" }, "like": { "vid": "0b05", "pid": "19af" } }
```

- `like` must be a HID device Candela supports. Its driver decides the model from the `like` ids, so the device is
  driven exactly as that one. The driver may not run fans, a pump or power (`candela_drivers::rules::may_be_like`). The
  one exception is the Lighting Node driver's lighting-only devices (`RULE_GETS_LIGHTING_ONLY`).
- `usb` must not be a device Candela supports.

The device is matched with the known device's interface filters and is always experimental: with experimental drivers
off it is listed as found but not opened. It keeps its own device id, and shows the rule's name (and vendor, if set).
Corsair's peripherals and the HyperX headsets open a rule's device without its settings.

Rules are files in `<config dir>/devices/`, read at every rescan. The rescan notes say which rule opened a device, and
as which one. A file that can't be used is skipped with a rescan note. Reasons are bad JSON, an unknown `like`, a `like`
whose driver runs fans, a pump or power, ids Candela supports by now, a duplicate id or duplicate ids.

### Lian Li wireless fans

The L-Wireless controller reports a type code for each fan. A bound cluster (1-4 fans) becomes a device when a component
fits its first fan's code (`lianli_wireless:<code>`). Candela's own fit 20-63, the FLEX and P28 V2 fans among them, and
the water blocks' fans, 126 and 127. Clusters no component fits get a rescan note naming the code
(`lianli_wireless:200`).

The device has one zone per fan with the component's LEDs, at most 255 LEDs per cluster. The zones are mirrored when the
receiver is on the right for SL-INF fans and for fan types Candela doesn't drive (lit by a component only), and when it
is on the left for SL-INF FLEX fans.

Only SL-INF, SL V3, TL and CL Wireless, FLEX and P28 V2 fans get a fan channel, by type code and whichever component
lights them. Other fans are lighting only, and the radio sends them no speed commands at all.

## Shared files: import, and device rules

Components, device rules and game adapters are JSON files people can send each
other (exported from another Candela, or written by hand). An imported file is
checked with the parser that loads its kind and saved as the user's own. (Themes
have `POST /api/themes/import`.)

| Kind | Format | Folder |
| --- | --- | --- |
| `component` | `candela.component/1` (see [Components](#components)) | `<config dir>/components/` |
| `device` | `candela.device/1` (see [Device rules](#device-rules)) | `<config dir>/devices/` |
| `adapter` | an adapter file (see [Adapter files](adapters.md#adapter-files)) | the adapters folder |

Adapters have no vendor, author or version fields of their own, so shared ones
carry them as `_vendor`, `_author` and `_version` (a whole number); the adapter
loader skips fields starting with `_`.

`POST /api/import` takes `{"text", "kind"?, "save"?, "replace"?}`. `text` is the file (at most 256 KB of JSON). `kind`
(`component`, `device`, `adapter`) is found from the file when left out: from the `format` `candela.component/1` or
`candela.device/1`, else from an adapter's `type`. Without `save` it only checks:

```json
{ "ok": true, "saved": false, "kind": "device",
  "item": { "id": "friend.aura_rev3", "name": "Aura LED controller (rev. 3)", "vendor": "ASUS",
            "description": "", "author": "a friend", "version": 1,
            "details": { "usb": "0b05:19f3", "like": "0b05:19af" } },
  "modules": ["asus_aura_usb"], "existing": "none", "clash": null, "notes": [] }
```

- `details`: `fits` and `led_count` for components, `usb` and `like` for device
  rules, `type`, `process` and `reads` for adapters.
- `modules`: the modules the file adds to. For a component that depends on what it fits, for a rule on the device it is
  opened like.
- `existing`: `none`, `same` (these bytes are there already) or `own` (another file of yours with this id).
- `clash`: another file that has the id or, for rules, opens the same device. It is never saved over.
- A component with the id of one of Candela's own that can be replaced (see `PUT /api/components/{id}`) takes its place,
  and a note says so. The ids of Candela's other components are refused.
- Adapters:
  - `details.reads` lists every address, file or port the adapter reads (`url`, `urls`, `path`, `bind`, `connect`), so
    it can be shown before a file from someone else is saved.
  - A `token` is left out (a note says so), so every PC makes its own push token.
  - Script adapters and adapters naming a program are refused, because they run code. So is the id of a built-in game.
  - An adapter that reaches beyond this PC can be imported, since the user may have written it for a second PC of
    theirs. That is one with a `url`, `urls` or `connect` whose host isn't `localhost` or a loopback address, or a
    `path` on a network share. `notes` names each such address, so it shows before the file is saved.

With `"save": true` the file is written where its kind lives (`<id>.json`) and put in use: for components and device
rules Candela looks for devices again, and adapters are reloaded. `notes` adds what that said. A file already there with
the id is only replaced with `"replace": true` (409 with `"needs_replace": true` otherwise).

Errors: 400 (not valid, or not the `kind` asked for), 403 (only from the PC Candela runs on, checking included), 409.

`GET /api/device-rules` lists the usable rules in `<config dir>/devices/`:

```json
{ "rules": [ { "id": "friend.aura_rev3", "name": "Aura LED controller (rev. 3)", "vendor": "ASUS",
               "usb": "0b05:19f3", "like": "0b05:19af", "like_name": "ASUS Aura LED controller (motherboard)",
               "module": "asus_aura_usb", "file": "friend.aura_rev3.json",
               "rule": { "format": "candela.device/1", "...": "..." } } ],
  "refused": [ { "id": "friend.hub_rev2", "...": "...", "module": "lianli_uni_hub_slinf",
                 "reason": "like 0cf2:a102: its driver runs fans, a pump or power; a rule can't open another device with it",
                 "note": "device rule \"friend.hub_rev2.json\": like 0cf2:a102: …" } ],
  "notes": ["device rule \"friend.hub_rev2.json\": like 0cf2:a102: …"] }
```

- `rule`: the file as it reads.
- `notes`: files that can't be used.
- `refused`: those of them that read as a rule but fail its checks, for a `like` that is refused now or ids Candela
  drives by now. They have the fields of `rules`, plus `reason` and their `note`. One with the id of a usable rule is
  left out.

`DELETE /api/device-rules/{id}` deletes the file of the rule (usable or refused) and looks for devices again:
`{"ok": true, "notes": [...]}`. This PC only; 404 when no rule has that id.
