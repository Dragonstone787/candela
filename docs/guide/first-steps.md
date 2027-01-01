# First steps

These steps start once Candela is installed and its window is open. If you aren't there yet, go back to the page for
[Windows](install-windows.md), [Linux](install-linux.md) or [Mac](install-macos.md).

1. Close the programs that have controlled your lights so far, including the makers' own. When two programs drive the
   same device, it flickers. If you missed one, the **Devices** page names it and has a **Stop** button.
2. Open **Modules** at the bottom of the sidebar. **This PC** lists the hardware Candela found. Click **Turn on** or
   **Set up** next to the things you want to use.
3. This will probably take you to a switch called **Experimental drivers**. Nearly every driver needs it, because most
   have never been tried on the real device. Read [what that means](devices.md#what-experimental-means) before you turn
   it on.
4. Look at **Devices**, where your hardware should be now. If you have two of the same thing, choose **Identify** in a
   device's menu and the real one lights up.
5. Go to **Lighting**, click the layer in the list, then **Choose effect**. All your devices show the effect you pick.

Your fans haven't changed, because Candela leaves them alone until you set them up under [Cooling](cooling.md). The
exception is [hubs and coolers that can only be driven as a whole](device-notes.md#fan-hubs-and-controllers), once
Candela lights them.

If you can't find something, press Ctrl+F to search the pages, your devices and every setting.

## My device isn't there

Search for it on the **Modules** page, which says whether Candela knows the device and whether its driver was tested. If
Candela doesn't know it, [there is still something you can do](devices.md#if-your-device-isnt-listed).

On Windows, RAM lighting and the CPU temperature also need a driver called PawnIO and [administrator
rights](install-windows.md#give-candela-administrator-rights).

If the device is listed but stays dark, or keeps jumping back to its old colours, another lighting program is still
running. Close it. Some devices also have to be powered off and on once after that.

## Change the lights quickly

The row at the bottom of the sidebar shows the running profile and the brightness. Click it to switch profiles, dim
everything, put on a quick light or change the [brightness of your
monitors](hotkeys.md#change-the-brightness-of-your-monitors). The sun next to it turns all lights off and back on at the
brightness they had, also when a hotkey or the tray icon turned them off. A device that an automatic profile left to
another program, or that you handed back to its own lighting, stays lit: the row then says "Off, except" and names it.

A quick light only covers your own lighting, which comes back when you click the bookmark in that row, when the profile
changes or when Candela restarts.

## Try Candela without hardware

Turn on **Settings › This PC › Demo devices**. You get a set of made-up devices to light and move around.

## When you quit

**Quit Candela** gives every device back, fans first. The fans go to what is set under **When Candela stops**, and the
lights to whatever is stored in the device. The same happens when you sign out. When the PC shuts down or restarts,
fans that don't go back to the motherboard keep the speed they run at.
