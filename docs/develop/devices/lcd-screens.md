# Drivers for LCD screens

Screens on pump caps, motherboards and side panels have their own drivers in the crate
[`candela-lcd`](../../../crates/candela-lcd/src/lib.rs). Read [Write a driver](a-new-driver.md) first, because the
description, the gate, the pretend device and the entries work the same way. This page only covers what's different.

In the code, "LCD" is the display on a device. "Screen" alone often means the monitor on your desk.

## What the screen can do

| The device | What the driver does | An example |
|---|---|---|
| shows whatever picture you send, one after another | Encodes the pictures and sends them | [`idcooling_lcd.rs`](../../../crates/candela-lcd/src/drivers/idcooling_lcd.rs), 400 lines, HID |
| draws its own page with numbers | Sends the labels and values | [`asus_rog_lcd.rs`](../../../crates/candela-lcd/src/drivers/asus_rog_lcd.rs) |
| only has digits | Sends the digits | [`deepcool_digital/`](../../../crates/candela-lcd/src/drivers/deepcool_digital/) |
| shows a picture from its flash | Uploads it, but only when the user asks for it | [`asus_rog_lcd.rs`](../../../crates/candela-lcd/src/drivers/asus_rog_lcd.rs) |

Some screens can do several of these. The driver says which ones in `capabilities`, and the program shows the right
controls for them.

## Screens that only take pictures

Most coolers work like this, and for them you don't have to write much.
[`picture_screen.rs`](../../../crates/candela-lcd/src/drivers/picture_screen.rs) already handles the timing, rotation,
brightness, switching off and waking up after sleep. You write a `PictureLink`, which only contains the protocol:

```rust
pub trait PictureLink: Send {
    fn open(&mut self) -> DeviceResult<()>;               // find it and greet it
    fn begin(&mut self) -> DeviceResult<()>;              // before the first picture
    fn show(&mut self, payload: &[u8]) -> DeviceResult<()>;   // one picture, encoded
    fn end(&mut self, dark: bool) -> DeviceResult<()>;    // leave it to itself
    // … and a few more with defaults
}
```

You also fill in a small table with the highest frame rate, how often a picture that doesn't change has to be sent
again, and whether the screen can be switched off.

## All other screens

They implement `LcdDevice` from [`device.rs`](../../../crates/candela-lcd/src/device.rs):

| Method | What it does |
|---|---|
| `info`, `capabilities` | The size in pixels, round or rectangular, and what it can do |
| `start` | Wakes the screen. Never writes flash |
| `show_frame` | Shows one picture in exactly the size from `info` |
| `set_mode` | Off, the device's own screen, live, its built-in pages, or a stored picture |
| `set_brightness` | The backlight, 0 to 100 |
| `set_hw_monitor_slots` | The labels and values on the device's own page |
| `keepalive` | Called between pictures, at least as often as `keepalive_ms` says |
| `readings` | Values the device reports, such as the temperature of the coolant |
| `write_image_to_flash`, `erase_flash_image` | See below |
| `stop` | Gives the screen back |

Each screen has its own thread, so a slow upload doesn't hold up anything else.

## Storing pictures

Many screens can store pictures. Each upload wears out the memory a little, and an upload that breaks off can leave a
damaged picture behind. So the two methods that write flash need permission:

```rust
fn write_image_to_flash(&mut self, slot: u8, image: &Frame, consent: FlashWriteConsent)
    -> DeviceResult<()>;
```

`FlashWriteConsent::from_user_action()` may only be called right where the user has clicked the button for it, never
from a timer, a profile, a render loop or at the start.

Some screens store the brightness and the rotation as well. If you don't know whether yours does, change the picture
instead of the setting. `PictureScreen` does that unless you tell it otherwise.

## The pictures

`render` makes a finished `Frame` from the user's dashboard, and `encode` turns it into JPEG or PNG. Many screens only
accept one kind of JPEG, with a certain subsampling or a maximum size. Put that limit into the driver and into its gate.

Round screens get square pictures whose corners aren't visible. If the picture hasn't changed, only send it again if the
screen would otherwise forget it.

## HID and raw USB

HID screens use `HidIo`, the same as the lighting drivers. For raw USB there's `BulkIo`, and on Windows the interface
then needs the WinUSB driver.

With raw USB, only one program can have the interface. A transfer that was cut off can also leave an endpoint halted,
and then you need `clear_halt` or `reopen`. All transfers have a time limit.

There are also screens on serial ports (`turing/`), and one that shows up as a USB disk (`thermalright_disk_lcd/`).

## Tests

The pretend device is `MockBus` in [`transport/mock.rs`](../../../crates/candela-lcd/src/transport/mock.rs). It records
everything, gives the answers you prepared and can fail when you tell it to. Because it has its own clock, pauses don't
slow down the tests. Check at least these:

- one picture, cut into pieces, with the right header
- a picture that is too large
- a write that fails in the middle, and that the driver starts over after it
- off, on, and back to the device's own screen
- that nothing goes out that isn't on the allow-list, especially no flash messages

Run them with `cargo test -p candela-lcd`. Two drivers also have recorded sessions in
[`tests/replay.rs`](../../../crates/candela-lcd/tests/replay.rs). If you changed the messages on purpose, record them
again with `CANDELA_BLESS_TRACES=1` and read the diff.

## Where to add it

- [`drivers/mod.rs`](../../../crates/candela-lcd/src/drivers/mod.rs) gets a `pub mod`, the list of devices in
  `supported_lcds()`, and `open` in `detect()`.
- `candela-drivers` gets the `Descriptor` with `Open::Lcd { hid, usb }`, and the texts are as in [step
  7](a-new-driver.md#step-7-tell-candela-about-it).
- Add the driver to `off_at_first` if most people use this screen with another program. Candela then leaves the screen
  alone until they turn it on.
