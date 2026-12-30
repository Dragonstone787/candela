# Modules

Every kind of hardware and every extra in Candela is a module that you can turn on or off. A module that is off does
nothing at all.

1. Open **Modules**. **This PC** lists the hardware Candela found.
2. Click **Turn on** next to the device you want to use. If it says **Not tested**, turn on **Experimental drivers**
   too.
3. Click **Open** to go to the device.

To see whether a device is supported, type its name or USB id into the search. [Supported devices](devices.md) explains
the answers.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/guide/modules-dark.webp">
  <img alt="Modules, with a search for Kraken 2023: six results, all possibly supported" src="../images/guide/modules-light.webp">
</picture>

## Before you turn on experimental drivers

Experimental drivers were written from descriptions of how the devices work, without the device at hand. Some may not
work, and a device may behave oddly until you cut its power. Close the maker's own program before you try one, and
please [say how it went](troubleshooting.md#report-a-problem), even if it works.

## Extras

The extras are under **Features**, except the WireView, which is under its brand, Thermal Grizzly. All of them are off
at first.

| Module | What it adds |
|---|---|
| Audio effects | [Effects for microphones and speakers](audio.md), and [another sound for your stream](stream-sound.md) |
| Keyboard layouts | [Windows layouts of your own](change-keys.md#add-a-keyboard-layout) |
| War Thunder | [Lights from the game](games.md) |
| GPU stability test | [A test for a tuned graphics card](stability-test.md), and a [benchmark](benchmark.md) |
| Wave Link | [Elgato's effects come back after sleep](stream-sound.md#with-elgato-wave-link) |
| WireView Pro II | Power readings from Thermal Grizzly's WireView |
| Coding agents | [Lights for Claude Code and Codex](coding-agents.md) |
| Device capture | [Recording a device for a new driver](../develop/devices/capturing.md) |

**HID LampArray** and **VIA** cover keyboards and lights of many makers. They never turn themselves on, because Windows
or the maker's program may use the same devices.

## Add a package from a manufacturer

Some manufacturers support their devices in Candela themselves. If you have plugged in such a device, its package is
already under **From manufacturers**. If it isn't there:

1. Click **Add package**.
2. Type the address of the manufacturer's repository, or choose the file you downloaded.
3. Look at which devices the package drives and click **Add**.

**Verified** means that somebody checked who made the package. If it says **Not verified**, add it only when you have
the address from the manufacturer's own website. Candela leaves the fans and pumps of such a package alone until you
turn on experimental drivers.

New versions of a package are in **Settings › Updates**. If one may do more than before, Candela always asks first.

## If it doesn't work

If your device isn't under **This PC**, search for it. If the search says **Unknown**, you can [ask for
it](../../CONTRIBUTING.md#asking-for-a-device).

If the module is on but nothing is connected, close the maker's program and click **Rescan** in **Devices**. On Linux,
also check the [access to devices](../linux-permissions.md). If it says **Native drivers are off**, turn on **Settings ›
This PC › Native USB drivers**.
