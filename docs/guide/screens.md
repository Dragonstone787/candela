# LCD screens

Candela can show temperatures, songs and pictures on the small screens of coolers, cases, fans and motherboards, or on a
spare monitor.

1. Close the program that controls the screen now.
2. Open **Modules**, search for your cooler and turn on its screen module. Also turn on **Experimental drivers** on the
   same page, because none of the screen drivers has been tried on real hardware yet.
3. Open the cooler in **Devices** and go to its **Screen** tab.
4. Next to **Shows**, choose **Dashboard** and pick a **Layout**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/guide/screen-dark.webp">
  <img alt="The Screen tab of a cooler: the live picture at the left, the layouts to choose from at the right" src="../images/guide/screen-light.webp">
</picture>

To swap a value for another, click it under **Values on the screen** and type what you want, such as "hot spot" or
"coolant". If the text is too small, raise **Text size**. If a frame hides the edges of the picture, change **Zoom**.

## Colours from your lighting

Next to **Colours**, choose **Lighting** and the dashboard takes its colours from your lights as they are now. A red
cooler gives a red dashboard, and a rainbow moves through the screen as it moves through the fans. Under **From**, pick
whose lights count: the cooler's own, all your devices or one of the others. Turn on **Background** to see the lights
themselves behind the dashboard, blurred and dimmed.

Candela makes the colours bright enough to read. Numbers and warnings keep their own colours, and so do colours that a
layout sets as fixed codes like `#ff0000`. When the lights are off, the layout's own colours come back.

## Show your own picture

Under **Pictures** you can use a PNG, a JPEG or an animated GIF, as background or on the dashboard. Uploading works only
on the PC Candela runs on, and videos aren't supported.

You can also arrange the values yourself, switch between several layouts and give your screens to somebody else. See
[Design your own screen](design-a-screen.md).

## Use a monitor as a dashboard

1. Open **Devices**, click **+** and choose **A dashboard window**.
2. Give it a name and a size, and click **Add window**.
3. Choose its dashboard as you would for any other screen.
4. On Windows, right-click Candela's icon in the taskbar, open **Dashboard windows** and choose the monitor.

The window comes back on that monitor whenever Candela starts. If you don't have the icon, open the window's page in a
browser and double-click it for full screen.

## Good to know

- With ASUS's firmware, the screen of the ROG Crosshair X870E Extreme takes no live pictures, so Candela fills in the
  board's own hardware monitor instead. **Panel firmware** on the tab can install a firmware from a community project
  that allows live pictures, and can put ASUS's back. Both rewrite the panel's firmware, so read the warning first. If
  an update fails, the panel stays dark. Putting ASUS's firmware back should bring it back, but only one source says so
  and nobody has tested it. ASUS may refuse the warranty for a panel whose firmware was changed. This isn't for the
  Glacial.
- Uploading a wallpaper to that panel writes to its flash memory, so Candela asks you first.
- Digit displays and MSI's Coreliquid screens can't show dashboards, only numbers in their own style.
- After Candela has drawn on a HydroShift II, the cooler's own picture only comes back when you cut its power.
- On an OLED screen, such as the HydroShift II OLED Curve, **Burn-in care** is on: the picture moves by a pixel every few
  minutes, and a layout that stays the same for 30 minutes is dimmed until you use the PC again. A dashboard window on
  an OLED monitor can have it too.
- A Ryujin II may give no coolant temperature or speeds while it shows pictures.
- Stream Decks can show a dashboard under their keys. Quit Elgato's app first. The keys can then be
  [hotkeys](hotkeys.md#use-a-joystick-a-gamepad-or-a-stream-deck). If you want keys with pictures of
  their own, use [the plugin](hotkeys.md#use-a-stream-deck) instead.
- Windows shows some Thermalright coolers as an empty USB disk. Never format it, because it is the screen.

## If it doesn't work

If the screen isn't in **Devices**, turn on its module and **Experimental drivers**, then click **Rescan**. If it
flickers or Candela says it is in use, the maker's program is still running. **Devices** names the program and has a
**Stop** button.

If Candela finds the screen but can't open it, the screen probably needs [WinUSB](winusb.md). Some
coolers also take about 12 seconds to start. On Linux, Candela needs [access to the device](../linux-permissions.md).

If you see dashes instead of a number, this PC doesn't have that value.
