# Monitor

**Monitor** shows every reading of your PC, from the temperatures to the network. Choose the time span at the top right,
from 1 minute to 30 days. Further down, under **All readings**, click a part to see everything it reports, or type into
the filter.

## Look back

While it runs, Candela records the main readings. It keeps every second of the last 24 hours, and one value a minute for
30 days.

When you point at a graph, all the others show the same moment. Hold Ctrl and turn the mouse wheel to zoom in. With
**+** you put another reading into the same graph, for example the pump's speed under a temperature.

The **Events** panel lists what happened, such as games that started, [alerts](alerts.md) and devices that were lost.
Where a graph is shaded, the PC or Candela was off. If a graph says **Since this page opened**, Candela isn't recording
that reading yet. Click **Log it** to change that.

## See how a game ran

When you play a game for 2 minutes or longer, Candela notes how long you played, how hot the PC got and how much power
it took. Open **Monitor › Game sessions** and click a session. Candela shows it next to the last time you played that
game, so you see whether a new driver or an undervolt did anything.

If you also want the frame rate, click **Measure the frame rate** once. That needs Windows, and administrator rights or
RivaTuner Statistics Server. Candela then counts from its own start, because a game's anti-cheat may refuse it once the
game runs.

**Record now** does the same for anything else, such as a benchmark. Candela keeps the last 1000 sessions for up to two
years. They are stored only on this PC, but a paired phone or computer can look at them too.

## Calculate a reading from others

Under **All readings**, the last card is **Calculated**. Click **New calculated sensor** there and pick a
**Difference**, an **Average** and so on. You can use the result in fan curves, alerts, lights and screens like any
other reading. For a water loop, coolant minus room temperature is a good one, because fans that follow it stay quiet on
hot days.

If a reading shows under the wrong part, open its **⋯** menu and choose **Belongs to**.

## Something is missing

On Windows, the CPU temperature needs [PawnIO and administrator
rights](install-windows.md#give-candela-administrator-rights). So do the hot spot of RTX 50 cards and the memory
temperature of RTX 40 and 50 cards, and on Linux NVIDIA doesn't give out those two at all. Candela can also take
readings from HWiNFO or LibreHardwareMonitor while they run. **Settings › This PC › Sensor sources** shows what each
source brings.

For the temperatures and fans of the motherboard, turn on **Motherboard fans** and **Experimental drivers** in
**Modules**.
