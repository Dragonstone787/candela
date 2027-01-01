# Tune the graphics card by hand

Candela can [look for an undervolt by itself](graphics-card.md), and for most cards that is the easier way. If you'd
rather choose the values yourself, open **Set by hand** on the **Performance** page.

## Change the clocks

Move a slider and click **Apply**. Candela asks **Keep these values?** If you don't click **Keep**
within 15 seconds, the old ones come back, so a black screen undoes itself.

Good steps are 15 to 30 MHz for the core and 100 to 250 MHz for the memory. MSI Afterburner counts memory offsets by
half, so +1000 MHz there is +2000 MHz here.

Run the [stability test](stability-test.md) after every few steps, and go back one if it finds an error.

## Lower the voltage

On an AMD card you can lower **Core voltage** itself, if the driver offers it. NVIDIA gives other programs no way to set
the voltage itself. You get a lower voltage by combining a higher core offset with a clock limit, and that combination
is what **Efficient** looks for.

## Read the chart of a search

While **Tune automatically** looks for values, a chart shows the clock the card holds at each voltage. The further left
the dots of a value are, the less voltage the card needs for the same clock. The card picks its voltage itself, and
Candela only changes the clocks. "45 mV less" beside a value was measured and compared with stock at the same clock. As
long as the card hasn't run at a clock that stock reached too, that place stays empty.

## Other values for one game

Set the values the game should run with and click **Save as preset** on the **Presets** tab. Then switch to the game's
[profile](profiles.md) and pick the preset under **While profile "…" runs**.

## Take over profiles from another program

The **Presets** tab can import your profiles from MSI Afterburner. Those of ASUS GPU Tweak III are shown, not imported yet.
