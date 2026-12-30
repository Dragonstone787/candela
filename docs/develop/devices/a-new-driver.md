# Write a driver

This page goes through a finished driver, from the USB ids to the tests. It's the one for AMD's Wraith Prism, a CPU
cooler with a logo, a lit fan and a ring of 15 LEDs, and with about 500 lines including the tests it's one of the
smallest we have. Keep
[`crates/candela-drivers/src/amd_wraith_prism.rs`](../../../crates/candela-drivers/src/amd_wraith_prism.rs) open next to
this page. For your own driver there's a [checklist](#your-own-driver) at the end.

You need some Rust, but you don't need the cooler. We didn't have one either, which is why this driver is still
experimental.

Check first whether you [need a driver](overview.md) at all, and read the [safety rules](safety-rules.md).

## Step 1: describe the protocol

Before any code, you need a description of what the device understands. [Protocols and the clean
room](protocols-and-clean-room.md) explains how to write one and why we want it.

The driver uses only a few of the cooler's messages. Each one is 64 bytes long, filled up with zeros, and the cooler
answers it with 64 bytes of its own:

| Message | Bytes |
|---|---|
| What is your version? | `12 20` |
| Candela drives the LEDs | `41 03`, then "apply" |
| Set LEDs | `C0 01`, count, `00`, then `id r g b` for each LED |
| Apply | `51 28 00 00 E0` |
| Load the stored lighting | `50 00` |
| The cooler drives its LEDs again | `41 00`, then "apply" |

Put a short version of the description into a comment at the top of your file: what the driver runs, whether anybody has
tried it, which description it's built from and what's odd about the device.

## Step 2: say which device it is

```rust
pub const DRIVER: &str = "amd_wraith_prism";

pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "AMD",
    name: "Wraith Prism",
    vid: 0x2516,
    pid: Some(0x0051),
    interface: Some(1),
    usage_page: Some(0xFF00),
    usage: None,
    collection: None,
    experimental: true,
}];
```

One USB device often has several HID interfaces. A mouse, for example, has one for moving and another for its settings.
With `interface`, `usage_page`, `usage` and `collection` you pick the one that takes the lighting messages.
`candela probe` shows these values for every device on your PC. Fill in as many as you know, because `None` means that
anything goes. There's one exception: an entry without a `usage_page` never matches a LampArray collection (page 0x59,
usage 0x01).

New drivers always start with `experimental: true`.

## Step 3: build the messages

Messages that are always the same are constants. The ones with values in them come from small functions:

```rust
const HOST: &[u8] = &[0x41, 0x03];
const APPLY: &[u8] = &[0x51, 0x28, 0x00, 0x00, 0xE0];
const START: [&[u8]; 2] = [HOST, APPLY];
const HAND_BACK: [&[u8]; 4] = [LOAD_STORED, HOST, COOLER, APPLY];

/// The colours of `leds`, one of the two lists above.
fn colours(leds: &[u8], colours: &[Rgb]) -> [u8; 64] {
    let mut out = vec![0xC0, 0x01, leds.len() as u8, 0];
    for (id, c) in leds.iter().zip(colours) {
        out.extend([*id, c.r, c.g, c.b]);
    }
    padded(&out)
}
```

Since these functions only build bytes, you can test them without any device.

## Step 4: write through the gate

The function `allowed` knows the six messages from above and nothing else, and the function that writes asks it first:

```rust
/// The only write: a message of the allow-list, and its answer.
fn ask(&mut self, p: &[u8; 64], fits: impl Fn(&[u8]) -> bool) -> DeviceResult<[u8; 64]> {
    if !allowed(p) {
        let why = laptop_usb::refused(p, "not a message for this device");
        tracing::error!("{}: {why}", self.info.name);
        return Err(DeviceError::Protocol(why));
    }
    // An answer that came late mustn't count for this message.
    drain(&mut self.io).map_err(classify)?;
    let mut report = [0u8; 65];
    report[1..].copy_from_slice(p);
    self.io.write(&report).map_err(classify)?;
    answer(&mut self.io, WAIT, |r| { /* copy it out if it fits */ })
        .map_err(classify)
}
```

This is the only `write` in the whole driver, and the check is right above it. That matters here because the cooler also
has a "save" message, `50 55`, which is only one byte away from the harmless `50 00`. With the
[gate](safety-rules.md#the-gate) it can't go out by mistake.

The buffer has 65 bytes for a message of 64, because hidapi wants the report id in front. If the device doesn't number
its reports, the id is `00`.

Every read needs a time limit, here 100 ms. Otherwise a device that hangs would hang Candela as well. `classify` turns
the system's error into one Candela knows: `Disconnected` if the device is gone, `Timeout` if it's worth another try.

## Step 5: open the device

```rust
struct WraithPrism<I> { io: I, /* … */ }

impl<I: HidIo> WraithPrism<I> {
    fn open(io: I, info: DeviceInfo) -> DeviceResult<Self> {
        // … zones, state …
        // Only a cooler that answers in the known form is sent anything else.
        let version = d.must(VERSION, |r| r.starts_with(VERSION))?;
```

`I` is a real HID device when Candela runs and a pretend one in the tests. The driver doesn't notice the difference, so
you can test it without hardware. Build yours the same way.

The first message asks for the version, which changes nothing on the cooler. If the answer doesn't look right, `open`
fails and the driver sends nothing more.

The public `open(api, found)` is at the end of the file. It opens the interface, makes an id with `hid_util::device_id`
and calls the function above. Candela saves the user's settings under this id, so it has to be the same after a restart,
and two devices of the same model need different ones.

### Zones

Zones are the parts of the device that a user sees, here "Logo", "Fan" and "Ring".

```rust
zones: vec![
    zone("Logo", 1, ZoneLayout::Single, [0.4, 0.4, 0.2, 0.2]),
    zone("Fan", 1, ZoneLayout::Single, [0.2, 0.2, 0.6, 0.6]),
    zone("Ring", RING.len(), ZoneLayout::Ring, [0.0, 0.0, 1.0, 1.0]),
],
```

Each zone has a name, the number of LEDs, how they are arranged, and a rectangle: left, top, width and height, from 0 to
1 of the whole device. The effects use these positions, so a wave crosses the ring the way it would look from outside.
There's more about zones in [LED layouts and drawings](led-layouts-and-drawings.md).

## Step 6: implement `Device`

Candela talks to every driver through the `Device` trait in [`device.rs`](../../../crates/candela-core/src/device.rs).
Most of its methods have a default, and a lighting driver usually writes only these:

| Method | What it does here |
|---|---|
| `info`, `zones` | Return what `open` prepared |
| `capabilities` | `Capabilities::live(30.0)`, so at most 30 frames a second, and two notes for the device page |
| `start` | Sends "Candela drives the LEDs" and "apply", and forgets what was shown |
| `write_frame` | Sends the colours |
| `forget_shown` | Forgets what was shown, so the next frame is sent completely |
| `options`, `set_option` | The driver's settings |
| `sleep_lighting`, `show_sleep` | What the device can show while the PC sleeps |
| `stop` | Gives the device back |

Every device has its own thread, and all of these methods are called from it. So you don't need locks, and a slow device
doesn't slow down the others.

### Frames

`write_frame` gets the colours of all LEDs in one list, zone after zone.

```rust
let (middle, ring) = colors.split_at(LOGO_FAN.len());
let messages = [colours(LOGO_FAN, middle), colours(RING, &self.ring(ring))];
for (i, m) in messages.into_iter().enumerate() {
    if self.shown[i] == Some(m) {
        continue;
    }
    // … send it; remember it once the cooler has answered
```

A message that is the same as last time isn't sent again. The driver only remembers a message once the cooler has
answered it, so a lost one goes out again with the next frame. After five messages in a row without an answer,
`write_frame` returns `Disconnected` and Candela looks for the device again.

The colours already include the user's brightness, so send them as they are.

### Options

We don't know for sure where the ring starts and which way it runs, so the driver lets the user turn it:

```rust
DeviceOption::number(
    OPTION_TURN,
    "Turn the ring",
    "Moves the ring's first LED, if patterns start in the wrong place.",
    (0.0, last, 1.0),
    "LEDs",
    self.turn as f64,
    0.0,
)
.in_group(OPTION_GROUP_LAYOUT),
```

The device page shows options by itself, so you don't have to build anything for them. Candela saves the values and sets
them again each time the device opens, sometimes before `start`. In `set_option`, call `DeviceOption::check` first. It
compares the value with the option's limits.

If the device keeps an option in its own memory, mark it with `.on_device(value)`. If it can also take the value without
saving it, add `.for_now()` and write `set_option_for_now`, so that a profile can change the option while a game runs.
Only do that if you know that the value is gone after a power loss, and never save anything in `set_option_for_now`.
Write a test that looks at everything the driver sent. There's one to copy in `asus_rog_mouse.rs`.

### Give it back

```rust
fn stop(&mut self) -> DeviceResult<()> {
    self.forget_shown();
    if !self.taken {
        return Ok(());
    }
    for m in HAND_BACK {
        self.must(m, |_| true)?;
    }
    self.taken = false;
    Ok(())
}
```

`stop` loads the cooler's stored lighting and lets the cooler run its LEDs again. If Candela never took them, it sends
nothing. Keep this method short, because it also runs when the PC shuts down.

## Step 7: tell Candela about it

The driver needs four entries. If you forget one, a test tells you which.

1. `crates/candela-drivers/src/lib.rs` gets `pub mod amd_wraith_prism;`.
2. `crates/candela-drivers/src/descriptors.rs` gets an entry in `DRIVERS`. The search for devices, the list of modules
   and `candela probe` all use this table.

   ```rust
   Descriptor {
       id: amd_wraith_prism::DRIVER,
       name: "AMD Wraith Prism",
       vendor: "AMD",
       module: amd_wraith_prism::DRIVER,
       devices: amd_wraith_prism::SUPPORTED,
       parts: &[],
       experimental: true,
       controls: &[Lighting],
       open: Open::Hid(|api, info, _| alone(amd_wraith_prism::open(api, info))),
   },
   ```

3. `crates/candela-daemon/src/modules.rs` gets a `Words` entry with the text for the Modules page.
4. `crates/candela-daemon/src/web.rs` gets a line in `HARDWARE` with the category, the features, the connection and the
   notes.

A few other places need an update as well:

- `docs/linux-permissions.md` needs the udev rule for the USB id. A test compares that page with the drivers.
- `crates/candela-daemon/src/vendors.rs` lists the makers' programs. Add the one for your device if it gets in Candela's
  way.
- `THIRD-PARTY-NOTICES.md` has to say where your facts are from.
- The list of devices in the user guide is written by `scripts/docs-devices.py --candela target/debug/candela`. If
  owners need to know something about the device, put it into `docs/guide/device-notes.md`.

## Step 8: a pretend device for the tests

In the tests, `MockIo` from [`hid_util.rs`](../../../crates/candela-drivers/src/hid_util.rs) takes the place of the
hardware. It records what the driver sends and returns the answers you prepared. If the device answers every message,
wrap it in `Answering` and give it a rule:

```rust
let rule: Rule = Box::new(move |w| match w[1] {
    _ if quiet.load(Ordering::Relaxed) => Vec::new(),
    0x12 => vec![packet("12 20 00 00 00 00 00 00 56 00 31 00 2E 00 30 00 31 00 …", 64)],
    // What the others answer isn't known.
    _ => vec![packet("AB", 64)],
});
```

This driver has four tests, and yours should have the same four:

| Test | What it checks |
|---|---|
| `a_session_matches_the_golden_packets` | Opens, starts, sends a frame, sends the same frame again and stops. Every byte has to be as in the description's golden packets |
| `a_silent_cooler_ends_the_session` | No answer, a wrong answer, and answers that stop in the middle |
| `the_ring_can_be_turned_and_reversed` | The options, also with wrong values |
| `nothing_else_can_be_sent` | All 65,536 pairs of first bytes, of which only the known ones may pass, and every forbidden message. Those are all refused, and nothing is written |

Run them with:

```sh
cargo test -p candela-drivers amd_wraith_prism
cargo clippy -p candela-drivers --all-targets -- -D warnings
```

These two check the entries from step 7:

```sh
cargo test -p candela-daemon modules
cargo test -p candela-daemon hardware_words
```

## Step 9: try it on the real thing

Wait until the tests pass, and only use hardware whose owner knows that this is a first try.

1. Close the maker's app and its services.
2. Start Candela, turn on **Experimental drivers** on the Modules page and install your module.
3. Set one plain colour. Then try each zone alone, and after that a pattern that shows the direction.
4. Quit Candela. The device should show its own lighting again.
5. Unplug it from power and plug it back in. If it looks like it did before you started, nothing was saved.
6. Unplug it while Candela is running, then plug it in again.

If you can, [record](capturing.md) the maker's app doing the same things and compare that with what Candela sends. In
the pull request, write what you tried and on which device.

## Your own driver

- [ ] There is a description of the protocol, with sources, golden packets and forbidden messages.
- [ ] The ids match as few devices as possible, and `experimental` is `true`.
- [ ] Only one function writes, and it checks the allow-list.
- [ ] `open` asks something harmless first and gives up if the answer is wrong.
- [ ] The device id is the same after a restart and different for two devices.
- [ ] `start`, `write_frame`, `keepalive`, `stop` and `show_sleep` save nothing on the device.
- [ ] Every read has a time limit, and no pause is longer than the protocol needs.
- [ ] `write_frame` only sends what changed, and `forget_shown` makes it send everything.
- [ ] `stop` gives the device back, and sends nothing if Candela never took it.
- [ ] Fans and pumps have a safe minimum and get nothing before the user has chosen something.
- [ ] There are tests for the golden packets, a silent device, the options and the gate.
- [ ] The four entries, the udev rule, the maker's program, the credits and the device list are done.
- [ ] Clippy has no complaints, also [for Windows](../building.md#windows-from-linux).
