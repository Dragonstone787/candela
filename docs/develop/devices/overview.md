# Do you need a driver?

Often not. Take the first row that fits your device.

| You have | Do this |
|---|---|
| A fan, a strip or anything else that plugs into a controller Candela already runs | Make a [component](device-rules-and-components.md#components), which tells Candela where the LEDs are. You do that in the program, in about ten minutes. |
| A controller Candela knows, but with another name or a new USB id | Write a [device rule](device-rules-and-components.md#device-rules), a few lines of JSON. |
| Something with Windows Dynamic Lighting | Install the module for it, [see below](#dynamic-lighting). |
| Anything else | [Write a driver](a-new-driver.md). You need Rust, and you have to know which bytes the device wants. If you don't program, [record what the maker's app sends](capturing.md) and ask for the device on GitHub. |

A screen on a pump cap or a side panel also needs a driver, but of [another kind](lcd-screens.md).

## Is it supported already?

Look for your device on the **Modules** page. If it's there but listed as untested, turn on **Experimental drivers**,
try it and [tell us how it went](../../../CONTRIBUTING.md#asking-for-a-device).

If it isn't there, run this:

```sh
candela probe
```

You get a list of your USB devices with their ids and the driver that would take each one. The command only asks the
system and sends nothing to the devices. `--json` gives you the same list as text you can put into a report.

On Windows you have to run it from Candela's own folder, which is `%LOCALAPPDATA%\Programs\Candela`, or
`C:\Program Files\Candela` if it was installed for all users.

## Dynamic Lighting

Devices with Dynamic Lighting tell the PC how many lamps they have, where the lamps are and which colours they can
show, so one driver works for all of them. The USB standard behind it is called HID LampArray.

Install the module **HID LampArray (Dynamic Lighting)** and turn on **Experimental drivers**. You have to pick this
module yourself: it would grab devices from every brand, so Candela doesn't suggest it. If Windows keeps changing the
colours, turn off **Use Dynamic Lighting on my devices** in the Windows settings.

LampArray is also the thing to use if you're building your own LED device with a microcontroller. It works in Windows
and in Candela right away, without anybody writing a driver.

## Is it really the same controller?

Two devices can look the same and have different controllers inside, so check that before you write a device rule. A
different controller can read Candela's messages as something else, and that has killed hardware before
([safety rules](safety-rules.md#what-has-gone-wrong-before)).

It's a good start if both devices use the same app with the same options. Next, compare the interface number, the usage
page and the report lengths in `candela probe --json`. All of them have to be equal. To be sure, [record a
capture](capturing.md) and check that the messages start with the same bytes as those in the driver of the device
Candela knows.
