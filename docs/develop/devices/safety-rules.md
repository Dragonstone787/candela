# Safety rules

A lighting program can kill a motherboard. It has happened, with another program and expensive boards, and without a
chip programmer there was no way to repair them. That's why every driver has to follow these rules, and why we don't
merge one that breaks them.

1. Never write to the device's flash or EEPROM while the lighting runs. Colours, effects and speeds go to its working
   memory. The only things you may store are those the user asks for, such as a mouse setting or a wallpaper.
2. Send only messages from the driver's own list. All writes go through one function that checks the list, and a test
   shows that this function refuses everything else.
3. Ask before you write, because the USB id alone doesn't tell you what's inside. Request the version or something else
   that changes nothing, and if the answer looks wrong, leave the device alone.
4. Give the device back. When Candela stops, the device shows its own lighting again and runs its own cooling.
5. No firmware updates, bootloaders or resets. Leave those commands out of the driver completely, even as unused code.
6. Keep to the device's pace. If it needs pauses, a keepalive or a power limit, the driver takes care of that.
7. Don't touch a fan or a pump until the user has picked a mode for it, and never run a pump slower than is safe.
8. A new driver is experimental until somebody has tried it on the real device. Until then, Candela only opens the
   device when the user has turned on **Experimental drivers**.

## Why we don't save anything on the device

Flash memory survives about ten thousand to a hundred thousand writes. We send up to 30 frames a second, so if every
frame were saved, the memory could be worn out in less than an hour.

Saving also makes mistakes permanent. A wrong colour in the working memory is gone when you unplug the device. A saved
setting that crashes the controller crashes it again every time it gets power. Besides, people want their old lighting
back after they close Candela.

Some devices save things without saying so. In a few protocols the byte for "store this" is in the middle of a normal
colour message, and in others an "apply" saves everything the device shows at that moment. So the description has to say
for each message whether the device keeps it.

A few devices can store an effect for when the PC is off. That goes through `Device::store_sleep_effect`, which is only
called when the user picks such an effect. Two other methods of the [`Device`
trait](../../../crates/candela-core/src/device.rs) may write flash, and also only when the user changes something:
`keeps_keys` for what a key does, and `set_option` for an option the device keeps itself (`on_device`). No other method
may.

### Devices that save every colour

Some devices have no working memory for colours at all. For those, use `OutputMode::Still`. Candela then waits until the
lighting stands still before it writes, skips colours the device already shows, and writes nothing at the start or the
end. After 60 writes in a short time it slows down to one every ten minutes, and a restart doesn't reset that count.

Use this mode as well if nobody knows whether the device saves its colours. `Device::still_wear` tells Candela more:
return `StillWear::STORES` if it's certain that every change is stored, and Candela only allows one write an hour after
the first 60. Add `.costing(n)` if one change takes `n` writes. The details are in [The service while it
runs](../service.md#devices-that-only-take-still-colours).

With some devices you have to change a stored setting before you can drive them at all, for example the one for who
controls the fans. Read it first, only write it if it's different, and put the old value back at the end.

## What has gone wrong before

In 2020, users of another lighting program picked an effect on their MSI board. The LEDs flickered red, and after that
the lighting controller was gone from USB for good. Neither a BIOS update nor taking out the battery helped.

Later people found out why. On one board the program sent a settings report with one byte missing in the middle, so
everything behind the gap moved by one place, including the "store" byte. On another it used the layout of a different
controller variant. In both cases the controller saved the broken settings and crashed at every start from then on.

Our driver for these boards therefore [checks](../../../crates/candela-drivers/src/msi_mystic_light/gate.rs) the exact
length and layout of every report. It asks the controller which variant it is, and a report with the store byte set
can't go out.

USB ids can fool you too. Chip makers such as Holtek, ITE, Nuvoton and WCH sell to many brands, and sometimes two
products have the same id but different firmware. A message that means "set a colour" on one can mean something else on
the other. So match as much as you can: vendor id, product id, interface and usage page. Compare the product text, the
report lengths and the version as well, and never match everything from a chip maker's vendor id.

Even correct messages can wear a device out. Fractal's Adjust hub has a message for the fan table that goes straight
into permanent memory. If we sent it with every step of a fan curve, the memory would be worn out at some point. That's
why Candela only reads this hub.

## The gate

The gate is the function that checks the messages. This one is from
[`amd_wraith_prism.rs`](../../../crates/candela-drivers/src/amd_wraith_prism.rs):

```rust
/// The allow-list: exactly the messages of section 6.
fn allowed(p: &[u8; 64]) -> bool {
    let fixed = [VERSION, LOAD_STORED, HOST, COOLER, APPLY];
    fixed.iter().any(|m| *p == padded(m))
        || [LOGO_FAN, RING].iter().any(|leds| {
            let end = 4 + 4 * leds.len();
            p[..4] == [0xC0, 0x01, leds.len() as u8, 0]
                && p[4..end].iter().step_by(4).eq(leds.iter())
                && p[end..].iter().all(|&b| b == 0)
        })
}
```

A gate is a list of what is allowed, because nobody knows all the dangerous commands. It looks at the whole message: the
length, the header, the ids in it and the padding. Only the colours and speeds are free, and those have to be in range.

Call the gate in the one function that writes, so that later changes can't get around it. Then write a test that throws
a lot of wrong messages at it, including those the description forbids, and checks that nothing reaches the device.

## Fans and pumps

Wrong colours are annoying, but wrong fan speeds overheat a PC. So be extra careful here.

- `Device::fan_channels` says what each channel is, how slow it may run and whether it may stop. Pumps always need a
  minimum.
- A channel nobody has set is never written.
- Candela sends the wanted speed again and again. If that stops for 10 seconds, the device's worker sets the channels it
  runs to 100 %. Your driver doesn't have to do that, but it has to return an error when a write fails.
- When Candela stops, each channel gets the setting the user chose for that case.
- The emergency service only uses channels marked with `FanChannel::rescued_by_one_set`. Set that mark only if a test
  shows that a single command on a freshly opened device reaches the channel, and that closing the device doesn't undo
  it. [More about the emergency service](../service.md#the-emergency-service)

## If you're not sure, only read

A driver that shows temperatures and fan speeds and never writes is useful too, and it's a lot easier to build.
[`fractal_adjust.rs`](../../../crates/candela-drivers/src/fractal_adjust.rs) is one of them, and the parts that such
drivers share are in [`read_only.rs`](../../../crates/candela-drivers/src/read_only.rs).

Always start with a [pretend device](a-new-driver.md#step-8-a-pretend-device-for-the-tests), and don't experiment on
hardware you can't afford to lose.
