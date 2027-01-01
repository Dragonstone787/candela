# Supported devices

Candela has drivers for more than 1,500 models. To look yours up, open **Modules** and type the brand, the model or the
USB id into the search. Next to the device it says **Supported**, **Possibly supported** (there is a driver, but nobody
has tried it on the real thing) or **Unknown**.

If you haven't installed Candela, use [the list of every model](devices-list.md).

## What experimental means

Nearly every driver is experimental, which means that it was written from a description of how the device talks and has
never been tried on the real one. It may not work, and the device may act oddly until you power it off and on.

To use these drivers, turn on **Modules › Experimental drivers**. If one of them runs your cooler, watch the pump and
the temperatures for the first minutes. Please [say how it went](troubleshooting.md#report-a-problem), even if
everything works, because that is how a driver stops being experimental.

## Brands

<!-- brands: written by scripts/docs-devices.py -->

| Kind | Brands |
|---|---|
| [Fans and coolers](devices-list.md#fans-and-coolers) | AMD, ARCTIC, ASUS, be quiet!, Corsair, EVGA and NZXT, HYTE, Lian Li, MSI, NZXT, Razer, Thermaltake |
| [Keyboards and mice](devices-list.md#keyboards-and-mice) | Acer, Alienware, ASUS, Clevo, Corsair, Das Keyboard, Dell, Ducky, Gigabyte, HP, HyperX, Keychron, Lemokey, Lenovo, Logitech, MSI, Razer, ROCCAT, Sharkoon, SteelSeries, Turtle Beach, Tuxedo, Wooting |
| [Headsets](devices-list.md#headsets) | ASTRO Gaming, HyperX, Jabra, Logitech, Plantronics, Poly |
| [Microphones and audio interfaces](devices-list.md#microphones-and-audio-interfaces) | Creative, Elgato |
| [Motherboards](devices-list.md#motherboards) | ASRock, ASUS, Gigabyte, HP, ITE, MSI, Nuvoton |
| [Memory](devices-list.md#memory) | Corsair, G.Skill, GeIL, Kingston, TeamGroup |
| [Graphics cards](devices-list.md#graphics-cards) | ASRock, ASUS, Colorful, EVGA, Gainward, Galax, Gigabyte, KFA2, MSI, NVIDIA, Palit, PNY, PowerColor, Sapphire, Zotac |
| [LED strips and controllers](devices-list.md#led-strips-and-controllers) | Cooler Master, Corsair, Lian Li |
| [Screens](devices-list.md#screens) | ASUS, Cooler Master, Corsair, DeepCool, Elgato, ID-COOLING, LG, Lian Li, MSI, NZXT, SteelSeries, Thermalright, Thermaltake, Turing, Valkyrie |
| [Game controllers](devices-list.md#game-controllers) | Logitech, MOZA, Saitek, Sony, VIRPIL Controls |
| [Sensors](devices-list.md#sensors) | Aqua Computer, Corsair, Fractal Design, Gigabyte, Lian Li, MSI, NZXT, Phanteks, Thermal Grizzly |

<!-- /brands -->

ITE and Nuvoton make the chips that drive the fan headers on many motherboards.

A few things work whatever the brand:

- keyboards with VIA or Vial, and devices with Windows Dynamic Lighting (HID LampArray). You have to turn on their
  modules yourself, because other programs may drive the same devices.
- ARGB fans and strips on a controller Candela knows, once you have chosen what is plugged in on the controller's **LED
  layout** tab
- [lamps on your network](network-lights.md)
- everything OpenRGB drives, through [its server](#use-openrgb-for-other-devices)
- readings and tuning of NVIDIA and AMD [graphics cards](graphics-card.md)

What works differs from device to device. The **About** tab of each device says what Candela does with it. Some devices
have a choice to make or a limit to know about, and you'll find those in the [notes on single devices](device-notes.md).

## If your device isn't listed

Your device may be a newer version of one that is listed. Search for its USB id in **Modules**. On Windows you find the
id in Device Manager, under the device's **Details › Hardware Ids**. If Candela says **Possibly supported**, click
**Make a device rule**, and Candela treats your device like the one it knows. This doesn't work for anything that runs
fans, a pump or power.

A fan or strip on a known controller doesn't need a driver. Choose a similar part on the **LED layout** tab, or add your
own in the controller's module under **Custom hardware**.

If OpenRGB can drive your device, [use it together with Candela](#use-openrgb-for-other-devices).

Otherwise somebody has to write a driver, and you can help without programming. The **Device capture** module records
what the maker's program sends, and a driver is made from that recording. [Capturing](../develop/devices/capturing.md)
explains how.

## Use OpenRGB for other devices

If OpenRGB can light something that Candela can't, start OpenRGB's SDK server, on this PC or on another one. Then add it
in Candela under **Settings › Connections** with **Add server**. In OpenRGB, leave on only the devices that Candela has
no driver for, or the two programs fight over the others. A server that starts after Candela is asked again every 30
seconds until it answers.

## It is listed but doesn't work

If the device doesn't show up, its module is off or it needs **Experimental drivers**. **Modules › This PC** says which.
A note at the top of **Devices** says it too. **Dismiss** hides the note in this browser until Candela finds another
device.

If it says **Not responding** or **Stopped**, another program holds the device or the connection was lost. Close the
program, then use **Reconnect** in the device's menu or **Try again**.

If the lights are in the wrong place, choose the right fans and strips on the [LED
layout](lighting.md#tell-candela-what-is-plugged-in) tab.

On Windows, some fans and screens only open with a certain driver, see [WinUSB on Windows](winusb.md).
