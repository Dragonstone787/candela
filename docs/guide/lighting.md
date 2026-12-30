# Lighting

1. Open **Lighting** and click the layer in the list on the left.
2. Click **Choose effect** and pick one.
3. Set its colours, speed and direction on the right. Your devices show every change right away.

All devices share one picture, so a wave runs from one into the next. You don't have to save anything: your changes go
into the [profile](profiles.md) that is running, and **Undo** (Ctrl+Z) takes them back.

<picture><source media="(prefers-color-scheme: dark)" srcset="../images/lighting-dark.webp"><img alt="The Lighting page: the layers on the left, the devices in the middle, the settings of the Rainbow wave layer on the right" src="../images/lighting-light.webp"></picture>

## Mix several effects

Lighting is a stack of layers in which the upper ones cover the lower ones. **Add layer** puts a new one on top. To
limit a layer to some devices or to single LEDs, choose **Only some** under **Applies to** and click or drag over them
in the drawing. On a keyboard you can also take a whole row or column.

**Name and mixing** sets how strongly a layer covers what is below it. The layer's **…** menu copies, hides and deletes
it.

For everything in one colour, add a layer with **Solid colour** on top. You can turn that layer off again with its
switch.

If you like what you have, **Looks › Save as a look…** keeps it under a name. You find your looks again under **Looks ›
Looks and palettes…**, where you can also share one as a file or as text.

To put several looks into one file, use **Looks › Export…**. The file can also hold [screens with their
pictures](design-a-screen.md#give-your-screens-to-somebody), and **Add from a file…** opens it.

## Give one device its own light

Open the device under **Devices** and set **Mode** on its **Lighting** tab to **This device only**. Then add layers as
above, or click **Start from linked lighting** to begin with what the device showed before.

The normal mode is **Linked**, and **Lights off** keeps the device dark. **Built-in**, which not every device has, plays
an effect stored in the device itself, so it goes on while Candela is closed. Lights off, here or with the device's
switch on Home, keeps the device's layers in the profile, and they come back when you turn it on again.

To keep the shared lighting and only draw something over it, stay on **Linked** and use **Add above**.

## Put the devices where they really are

A wave only looks right if Candela knows where things stand.

1. Open **Lighting › Arrange** and choose **PC case** or **Desk** as the **Backdrop**.
2. Drag each device to its place. You can turn and mirror it on the right.
3. If you don't know which fan is which, select one and click **Identify**. The real fan then blinks.

The fans on a hub are one row for each port, so front, top and rear can go to different places. **Place separately**
gives a part of a device its own place too, and **Split** cuts a strip into pieces. **Rejoin** undoes both.

<picture><source media="(prefers-color-scheme: dark)" srcset="../images/guide/lighting-arrange-dark.webp"><img alt="Arrange: the devices in front of a PC case, with the selected device's place and size on the right" src="../images/guide/lighting-arrange-light.webp"></picture>

## Tell Candela what is plugged in

Many controllers can't tell which fans or strips are connected to them. If lights are missing or run in the wrong order,
open the controller under **Devices**, go to its **LED layout** tab and choose what is on each port. When you point at
an LED in the drawing, the real one lights up.

## Brightness

The row at the bottom of the sidebar dims everything, and the slider at the top of a device's page dims only that
device. If white looks blue on one device and yellow on the next, adjust **Colour balance** on the device's **Settings**
tab.

On Windows, **Settings › This PC** can dim the lights or turn them off when the screen goes off or the PC is locked.
**LCD screens too**, on from the start, does the same to the screens of coolers, cases and motherboards.
Some devices also let you choose what they do while the PC sleeps or is off. You find that on the device's own
**Settings** tab.

## Why a device doesn't join in

If the device has its own light, the line below the layers says so. Open that line and click the device to change it.

Some devices only get still colours, because they may store every colour they are sent and moving effects would wear out
their memory. **Shows** on the device's **Lighting** tab says what you see there instead.

Wireless fans, RAM and graphics cards can't change their colours as often as USB devices, so fast effects look stepped
on them. If a game stutters, turn on **Settings › This PC › Hold lighting in games**, and the lights of the RAM and the
graphics card stand still while you play.

If the colours flicker or jump back, another lighting program is running. **Devices** names the program and has a
**Stop** button for it.

If everything stays in one colour whatever you change, a quick light is on. Click **Back to** in the message on
**Lighting**.
