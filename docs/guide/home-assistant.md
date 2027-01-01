# Home Assistant

Your PC can show up in Home Assistant as a light, together with your profiles and temperatures, so that "Movie night"
dims the PC too. You need Home Assistant's MQTT integration and a broker, such as the Mosquitto add-on.

1. Open **Settings › Connections › Home Assistant**.
2. Enter the broker's address, and its user name and password under **Login**.
3. Turn on **Share this PC**.
4. In Home Assistant, open **Settings › Devices & services › MQTT**. Your PC is there under its own name, and you don't
   have to write anything into Home Assistant's configuration.

You get one light with a brightness for all your lighting, a list to choose the profile, and the temperatures and loads
of the CPU and the graphics card. Under **Shared sensors** you can add other readings, up to 32. Candela sends them
every 10 seconds unless you change **Sensor updates**. A shared sensor carries the name of its part, so two drives
are told apart. When its part is away, for example a drive that is unplugged, the sensor keeps its name and unit in
Home Assistant. A new sensor appears there once it has its first reading.

## What Home Assistant may change

At first, Home Assistant can only change the lighting and the profile. If you also want it to change the cooling, or to
run profiles that change fans, the graphics card, monitors or a mouse, turn on **Cooling** under **Remote control**.

Everybody who can write to your broker can use what you allow here, so give the broker a password.

## Dim the PC when the TV turns on

This is an automation for Home Assistant. Replace the two names with your own.

```yaml
triggers:
  - trigger: state
    entity_id: media_player.tv
    to: "on"
actions:
  - action: light.turn_on
    target:
      entity_id: light.my_pc_lighting
    data:
      brightness_pct: 20
```

## Use an encrypted connection

Turn on **Encryption**, for which the port is usually 8883. If your broker has a certificate of its own, choose its CA
file (PEM). Client certificates aren't supported.

## If it doesn't work

If Candela can't connect, check the address, the port and the login. Candela keeps trying by itself.

If Candela is connected but Home Assistant shows nothing, the MQTT integration is missing there, or its discovery prefix
isn't `homeassistant`. If you have two PCs and only one of them shows up, change the **Device id** of one. When two PCs use the same one, the
setting says "Another PC uses this device id".

Other MQTT programs can read the values too, under topics that start with `candela/`. For your own scripts there is
[the HTTP API](../develop/api/README.md).
