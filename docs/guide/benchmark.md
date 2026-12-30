# Benchmark

The benchmark shows how fast your graphics card is and how much power it takes for that. Run it before and after an
undervolt or a driver update to see the difference.

1. Open **Modules**, search for **GPU stability test** and turn it on. The benchmark is part of it.
2. Close games and other programs that use the card.
3. Open **Performance** and start the benchmark on the **Benchmark** tab. It takes about a minute and a half.

The benchmark changes nothing on the card. It notes which values the card had during the run.

## Read the result

A higher score means a faster card. An RTX 3090 with its normal values gets about 10,000 points. For an undervolt, look
at **Score per watt**, which should go up while the score hardly moves.

Two runs with the same values always differ a little, so ignore anything below 1 %. A warm room or a card still hot from
a game costs some speed too.

If the benchmark failed with a wrong result, the values on the card aren't stable. Go one step back and run the
[stability test](stability-test.md).

## Use another benchmark

On Windows, Candela can also record FurMark 2, 3DMark, Unigine Superposition, Heaven and Valley, Cinebench and Quake II
RTX, if you have them installed. FurMark runs by itself. In the others you start the test yourself, and Candela records
until you close the program or click **Stop**.

These runs get no score from Candela. Only compare them with runs of the same program and the same settings.

## If it stops

The benchmark stops at the same temperatures as the stability test, which is 100 °C for the hot spot of an NVIDIA card.
Let the card cool down or raise the fan speed. If a pin of the power plug carried too much or nothing, shut the PC down
and check the plug.

If the benchmark needs free video memory, close games and browsers. If it says that it can't run on this card, update
the graphics driver and restart Candela.
