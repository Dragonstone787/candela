# Stability test

The stability test tells you whether your graphics card is stable with the values it has now, whichever program set
them. It works the card as hard as a game does and checks every result, so it can find an error before a game crashes.
The test is experimental.

1. Open **Modules**, search for **GPU stability test** and turn it on.
2. Close games and other programs that use the card.
3. Open **Performance** and click **Quick test** on **Tune automatically**. The test takes about 5 minutes.

The test doesn't change clocks, voltage or fans. **Stop** ends it at once, and you find the results under **Results and
crashes**.

While you tune, run the quick test after each step. **Thorough test** takes about 35 minutes and adds ray tracing, a
slow warm-up and a cold start, so run it once at the end. **One step** repeats a single kind of work.

## Read the result

If the test passed, the card made no error in this time. That is a good sign but no promise, so play your most demanding
game too.

If the test failed, go back one step with the clock offset or the undervolt and test again. **Voltage and clock** shows
which clock the card held at each voltage, with a cross where a result was wrong.

If the test fails even at stock values, look for other programs that set clocks. If there are none, check the
temperatures, the power plugs and the driver.

## When it stops by itself

During the test the card gets warm and loud. The test stops at 87 °C on NVIDIA cards and 90 °C on AMD, or when the hot
spot or the memory gets too hot.

On cards that measure their power plug, the test also stops when a pin carries too much or nothing. If that happens,
shut the PC down and check the plug and the cable.

If the PC crashes during a test, the run counts as failed, and Candela says so at the next start.

## Find out why a game crashed

While the module is on, Candela watches the system's logs for errors of the graphics driver. When the driver fails, you
find the time, the game, and the clock, temperature and power of the last seconds under **Results and crashes**.

If crashes aren't recorded, Candela may not be allowed to read those logs. Add your account to the group
`systemd-journal` on Linux or **Event Log Readers** on Windows, then sign in again.

If it says **This card can't be tested**, update the graphics driver and restart Candela.
