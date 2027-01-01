# Cooling

Candela doesn't touch a fan until you tell it to. When you're ready:

1. Close anything else that controls the same fans, such as the maker's program or another fan tool. When two programs
   set the same fan, its speed keeps jumping.
2. Open **Cooling** and click **Quiet**, **Balanced** or **Performance** next to **Cooling profile**.
3. Candela asks before it takes fans over from the motherboard or the device. Click **Control them**.

All fans and pumps now follow the CPU temperature, a graphics card's fans the card's, and pumps never go below their
minimum. You can give a preset another sensor or several, such as the graphics card and the CPU. A coolant temperature
isn't offered there: the presets are made for the CPU and would stay slow on coolant. Only a PC that gives Candela no
CPU temperature can use it. If that's all you want, stop reading here.

Each fan and pump remembers what it ran before the first profile. **Custom** brings that back, so your own curves and
speeds are one click away, also from a hotkey or Home Assistant. Fans that the running profile sets stay as it sets
them, and the page names them.

<picture><source media="(prefers-color-scheme: dark)" srcset="../images/guide/cooling-curve-dark.webp"><img alt="The Cooling page with a fan open: its mode, its curve with the point it runs at now, and the last ten minutes" src="../images/guide/cooling-curve-light.webp"></picture>

## Set up a single fan

Click the fan and choose a mode. **Preset** is a ready-made curve, **Curve** is one you draw yourself, and **Fixed** is
the same speed all the time. **Hardware** gives the fan back to the motherboard or the device, and with **Leave alone**
Candela ignores the fan. A fan that Candela ran until then first gets what **When Candela stops** says, which can be
full speed.

For your own curve, pick the **Sensor** that the fan should follow and drag the points. Double-click to add a point, or
drag a point off the chart to remove it. Then click **Apply**.

For fans on a radiator, use the coolant temperature if your cooler reports it. That temperature changes slowly, so the
fans don't rev up every time you open a program. If they still go up and down, raise **Response** or **Hysteresis**
below the curve.

[Fan curves in detail](fan-curves.md) explains how several fans can share a curve, how a fan can follow two sensors, and
how to skip a speed at which it hums.

A few hubs and coolers can only be controlled as a whole, so Candela runs all of their fans as soon as it runs one, or
as soon as it lights them. The [notes on single devices](device-notes.md#fan-hubs-and-controllers) say which ones.

## Pumps

The simplest setup is one speed all the time, which you set with **Fixed**. If your pump is plugged into a
fan header on the motherboard, choose **Pump** under **Connected here** in the header's **Advanced** settings. A name
with "Pump" in it does the same. Candela then treats it as a pump: it never stops it or runs it below 50 %, offers the
pump presets, and goes back to 100 % when you quit. A header the board itself names a pump's always stays one.

## What Candela does when something goes wrong

When in doubt, Candela makes noise. The fans and pumps it controls go to full speed when the CPU reaches 95 °C, the
graphics card 90 °C or the coolant 60 °C, and stay there until it is 5 °C cooler. The coolant counts when one of your
curves follows it, or when Candela reads it from a cooler it drives itself; a coolant sensor that only another program
reads doesn't count otherwise. You can change these limits under **Safety on** at the top of the page.

A fan also goes to full speed when its sensor disappears, and the page then says **Sensor lost**. A curve that follows
two sensors and loses one follows the other one in the meantime, and the page says which sensor has no value. Very often
that is the CPU temperature, because PawnIO or the administrator rights are missing. When Candela starts or the PC wakes
up, the fans wait up to 3 seconds for the first reading. A pump that stands still is also set to full speed. On a header
named "Pump" that happens once it has shown a speed; a header without a speed signal always reads 0.

When you quit Candela, fans go back to the motherboard and pumps go to 100 %. You can change that for each one under
**Advanced › When Candela stops**. Some devices keep the last speed when Candela is gone, even without power, so Candela
leaves them at a safe one. When the PC shuts down or restarts, fans that don't go back to the motherboard keep the
speed they run at instead.

If Candela crashes or hangs for a minute, a second small process takes over. It gives the fans of the motherboard and
the graphics card back and runs all others at full speed. A few devices can't be rescued like this yet, and the log says
which.

On the Devices page a hub's row then says how many of its fans stand still, and fans that turn at very different
speeds show their range instead of one average. If you want a message when a fan or pump stops, set up an [alert](alerts.md).

After you import a setup or a profile from a file, its fans run at least as fast as **Balanced** at first, and the page
shows **From a file, not kept yet**. Look through the speeds and press **Keep**.

## A fan is missing, or can't be set

For a hub, first tell Candela on the hub's **LED layout** tab how many fans are on each port.

A controller with saved fan settings that Candela can't find or open stays on the page with **Not found** and its fans
by name. **Reconnect** tries again. The alert **A fan or pump can’t be controlled** covers it too. If you took the
device out for good, **Forget** deletes its fan settings, and the group and the alert go away.

Fans on the motherboard need two switches on the **Modules** page, **Motherboard fans** and **Experimental drivers**. On
Windows they also need [PawnIO and administrator rights](install-windows.md#give-candela-administrator-rights), on Linux
[a rule of their own](../linux-permissions.md#motherboard-fan-headers-super-io).

The fans of an NVIDIA card need administrator rights too. On Linux only root may set them, so Candela only shows their
speed there ([why](graphics-card.md#if-something-is-grey)). AMD's fan settings are on the
[Performance](graphics-card.md) page. If a fan says **Can't set speeds** or **Needs administrator rights**, those rights
are usually what is missing.
