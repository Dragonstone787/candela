# Fan curves in detail

Once a fan [runs on a curve](cooling.md#set-up-a-single-fan), there is more you can do with that curve. All of this is
on the **Cooling** page too.

## One curve for several fans

Go to **Cooling › Curves** and click **New curve**. Draw the curve, tick the fans under **Used by** and click
**Create**. When you change the curve later, all of these fans change with it.

## A fan that cools the CPU and the graphics card

Add a second sensor to the fan's curve. With **Hottest** the fan follows whichever is warmer, and with **Average** the
middle of the two. If each sensor needs its own curve, choose **+ Another curve**, and the fan runs at the higher of the
two speeds.

## Skip a speed at which a fan hums

Open **Advanced** in the fan's settings and add that range under **Skip speeds**. The fan passes through it quickly and
never stays there.

## Test the fans and set rpm instead of percent

Give the fan a mode and click **Test fans…**. The test takes about two minutes per fan and finds out at which speed the
fan stops and what it needs to start again. It needs the CPU temperature, and it ends by itself if something gets too
warm.

After the test you can switch **Speeds in** to **rpm** under **Advanced**.

## Other speeds for a game or the night

A [profile](profiles.md) can have its own fan speeds, for a game or for the night. You set them under **While profile
"…" runs** in the fan's settings.

## Take over curves from another program

**Cooling › Curves › Import from other programs** reads curves from FanControl on Windows, and from CoolerControl and
fancontrol on Linux.
