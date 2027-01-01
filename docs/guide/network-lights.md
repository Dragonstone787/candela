# Lights on the network

Candela can control WLED, Govee, Nanoleaf, Philips Hue, Elgato, LIFX, Twinkly, Yeelight and WiZ lights. They follow your
effects, the screen, music and games like any other device.

1. Get the light ready as described in the table below.
2. Open **Devices** and click **Add a device › A light on the network**.
3. Choose the kind and click **Search the network**, or type its **Address**, such as `192.168.1.50`.
4. For Nanoleaf and Hue, press the button on the light or bridge, then click **Pair** within 30 seconds.
5. Click **Add**, then drag the light to its place under **Lighting › Arrange**.

WLED, Govee and Nanoleaf work right away. For the others you have to turn on **Modules › Experimental drivers**, because
nobody has tried them on real lights yet.

| Light | Do this first | What it shows |
|---|---|---|
| WLED | Nothing | Every LED, live |
| Govee | Turn on **LAN Control** in the Govee Home app and quit Govee Desktop | One colour, or segments |
| Nanoleaf | Hold the controller's power button for 5 to 7 seconds until it flashes | One colour for each panel |
| Philips Hue | Make an entertainment area in the Hue app | Up to ten lights live, others slowly |
| Elgato | Nothing | One colour. Key Lights and the Ring Light show the nearest white. |
| LIFX | Nothing | A colour for each zone. Bulbs aren't supported yet. |
| Twinkly | Set it up in the Twinkly app | Every LED |
| Yeelight | Turn on **LAN Control** in the Yeelight app, and **Save light state automatically** off | One colour |
| WiZ | Turn on **Allow local communication** in the WiZ app | One still colour, or two scenes of its own |

A Govee strip shows one colour at first. If the strip works with Govee's DreamView, you can set its number of segments
on the **LED layout** tab. After you've changed the strip on a WLED controller or added Nanoleaf panels, click **Read it again** on the
controller's **About** tab. When a light was added to or taken out of the Hue entertainment area, Candela takes the area
over as it is now and says how many channels it has.

## Good to know

Candela doesn't change a light's own settings, rooms or scenes. It searches the network when you ask it to, and by itself
for a light that has stopped answering. While it uses a Hue area, the Hue app and Hue Sync can't. Quick flashes in
games may come a bit late, because Wi-Fi is slower than USB.

To give a light back, turn it off in **Devices** or quit Candela. Most lights then return to what they showed before,
but a WiZ lamp keeps the last colour. If you turn an Elgato, WiZ or Yeelight light off at its switch or in its own app, it stays
off and Candela leaves it alone until you take it back.

## If it doesn't work

If the search finds nothing, the PC and the light are probably in different networks, for example because one of them is
in the guest Wi-Fi. Look up the light's address in your router and type it in.

If Govee doesn't answer, allow Candela in the firewall (UDP port 4002) and check **LAN Control**. A Yeelight that
changes only once a second also needs Candela allowed in the firewall, because the lamp connects back to the PC.

**Reconnecting** means that the light doesn't answer right now. Candela connects to it again by itself. If the router
gave the light a new address, for example after a power cut, Candela looks for it after 1, 5 and 30 minutes and then
once an hour, and keeps the new address it finds.
