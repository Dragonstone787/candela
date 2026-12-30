# LED layouts and drawings

Candela draws each effect once on a large canvas and then looks up the colour at the place of each LED, so it has to
know where the LEDs are. This page is for drivers. If you only want to describe a fan or a strip, you can do that
[without code](device-rules-and-components.md#components).

## Zones

A zone is a part of the device that a user would give a name, such as a fan, a header or the keys. `Device::zones`
returns the zones, and `write_frame` gets all their colours in one list, in the same order.

```rust
ZoneInfo::new("Ring", 15, ZoneLayout::Ring).with_rect([0.0, 0.0, 1.0, 1.0])
```

| Layout | The LEDs are | For example |
|---|---|---|
| `Single` | one light, or several that always have the same colour | A logo |
| `Linear` | in a row | Strips |
| `Ring` | on a circle, clockwise from the top | Fans |
| `Matrix` | in a grid with gaps. `map[row * width + col]` is the LED there, or `None` | Keyboards |
| `Points` | wherever you say, with one `[x, y]` from 0 to 1 for each | Everything else |

`with_rect([x, y, w, h])` puts the zone in its place on the device, from 0 to 1. If you leave it out, the zones are
stacked on top of each other as bands. That's fine for two strips, but not for a cooler with a fan and a pump.

If the user decides how many LEDs there are, as on an ARGB header, use `resizable(min, max)` and write `set_zone_size`
too. With `led_names` you can name single LEDs, such as the keys of a keyboard.

Sort out the wiring inside the driver. For the rest of Candela, a ring always starts at the top and goes clockwise, even
if the chip counts differently. If you don't know where it starts, add an option for it like [the example
driver](a-new-driver.md#options).

## The drawing

Every device gets a simple drawing that fits its kind, with the LEDs where the zones have them. For most drivers that's
enough.

For a product with its own look you can write a product model. It makes the zones and the drawing from the same numbers
in millimetres, so they always match:

```rust
let mut b = ModelBuilder::new("example.light_bar", [200.0, 100.0]);
b.path(PathRole::Body, 1, "M 0 0 L 200 0 L 200 100 L 0 100 Z".into());
b.zone(ZoneSpec::new(
    "Bar",
    [10.0, 10.0, 180.0, 20.0],
    vec![LedSpec::dot(20.0, 20.0, 4.0), LedSpec::dot(180.0, 20.0, 4.0)],
));
let model = b.build();   // model.zones and model.drawing
```

The id is `vendor.product`, and it needs an entry in
[`catalog.rs`](../../../crates/candela-core/src/products/catalog.rs). The driver returns `model.zones` from `zones` and
`model.drawing` from `drawing`. Use the product's real size, because the canvas first places all devices next to each
other at their true size.

| Role of a path | What it is |
|---|---|
| `Body` | The filled outline |
| `Detail` | Edges, screws, fan blades |
| `Recess` | An opening, darker than the body, such as a vent or the fins of a cooler |
| `Trim` | A metal strip or bracket, lighter than the body |
| `Screen` | The glass of a display |
| `Diffuser` | The part that lights up |
| `Outline` | A line around everything |

The number after the role is the level of detail: 1 is the silhouette, 2 the main details, 3 the fine ones. The page
shows level 2 once the drawing covers more area than a square of 96 pixels, and level 3 from 240 pixels.

An LED is a `LedSpec::dot`, a `rect` or a `key`. With `with_copy` its colour shows in a second place too, for example on
a strip that is mirrored on the other side.

Draw a plain front view from published measurements, like a technical drawing. Don't trace photos, and leave out logos
and trademarks. Leave out glow and shine too, because the light comes from the LEDs. In the comment at the top, say
where the measurements are from and which ones you guessed.

Good examples are [`lianli.rs`](../../../crates/candela-core/src/products/lianli.rs) with a fan and a hub full of them,
and [`keychron.rs`](../../../crates/candela-core/src/products/keychron.rs) with a keyboard.

## Parts that plug in

A hub or a motherboard header can't tell what's plugged into it, and the driver doesn't guess. The user picks a
component for each port, which brings its own LEDs and drawing. The code for that is in
[`channels.rs`](../../../crates/candela-core/src/products/channels.rs), and the fans and strips Candela knows are in
[`parts.rs`](../../../crates/candela-core/src/products/parts.rs).

If you add a fan there, we need the number of LEDs, their order and where you know that from. If you don't know the
order, say so.

## Look at the result

The quickest way is [the demo](../fake-devices.md#the-demo). Open **Lighting** and give the device a slow rainbow, and
you'll see at once if the order is wrong.

The tests for a model use `assert_consistent` from
[`products/mod.rs`](../../../crates/candela-core/src/products/mod.rs). It checks that each LED in the drawing is where
the lighting engine thinks it is.
