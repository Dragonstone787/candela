# Zones and options of particular products

These are the zones and options Candela gives the products it models. `GET /api/devices` has the same for the devices on
this PC.

## AIO lighting (Galahad II LCD and Vision)

The pump-head and fan lighting of these AIOs is one lighting device (`source: "hid"`, `kind: "cooler"`, experimental).
Its id is `lianli_aio:0416:7391:<serial or USB port>`, with `7395` for the Vision, and its name is "Galahad II LCD
lighting" or "Galahad II Vision lighting". `info.product` is `lianli.galahad2_lcd`. The Vision has none and is drawn
like the LCD, with `exact: false`.

The device is laid out like the product. Its drawing has the fans in a row across the top and the pump head below them,
with the AIO's LCD id in `screen`:

- `Pump head`: 12 LEDs, `points`. They form two vertical light bars of 6 on the left and right edges of the pump head's
  square screen. The order of the LEDs isn't known. Candela assumes one loop, down the left bar and up the right one;
  the `pump_order` option also offers "both bars top to bottom". The order only affects the preview, because the pump
  head shows one colour. If the pump head is mounted turned, rotate the device on the canvas.
- `Fans` (standard and "other ARGB" versions only): `points`, `resizable: [8, 50]`, 24 by default. These are the fans on
  the AIO's fan-lighting channel, with 8 LEDs each: 24 for a 360 radiator, 16 for a 280 with 140 mm fans. They are drawn
  as rings of 8 in a row, clockwise with LED 0 at the top. The number of rings follows the LED count, which is also sent
  to the AIO with the fan lighting. The SL-INF version has no `Fans` zone. Its fans run off their own UNI HUB SL-INF,
  and nothing is sent to the fan channel.

The output is `live` with `max_fps` 30. The driver averages the pump head's LEDs and the fans' LEDs itself. The device
shares its USB connection with the LCD screen of the same AIO. A rescan recreates lighting devices but never interrupts
the screen, and either of the two can be turned off without affecting the other.

Options:

- `mode` (`choice`):
  - `"AIO's own lighting"`, the default, sends nothing at all. The AIO isn't even opened for it.
  - `"Candela colours"` shows the engine's colours. The pump head gets one colour, the average of its LEDs, because
    nobody knows how it takes per-LED colours. The colour is sent only when it visibly changes, at most `max_rate` times
    a second. The fans get the average of their own LEDs, throttled the same way. They get no live fan frames (B-command
    `14`): no public driver sends those to these AIOs, and the driver's allow-list refuses them.
  - The AIO's own effects are `"Static colour"`, `"Rainbow"`, `"Rainbow morph"`, `"Breathing"`, `"Runway"` and
    `"Meteor"`. The Galahad II LCD also has `"Ticker tape"`, `"Fluctuation"`, `"Transmit"`, `"Colourful starry night"`,
    `"Static starry night"`, `"Big bang"`, `"Burst"`, `"Colours morph"` and `"Bounce"`.
  - With `"Motherboard ARGB"` the motherboard's ARGB header drives the lights, and `"Off"` turns them off. These two and
    the AIO's own effects are sent when chosen or changed and once after each start, never per frame.
- `max_rate` (`number`, 0.2 to 1 per second, default 1): for Candela colours only.
- `fan_direct` and `fan_effect` no longer exist. A saved configuration that names them still loads, but they change
  nothing.
- `color_1` to `color_4` (`color`), `speed` and `brightness` (`choice`, five steps from `"Slowest"`/`"Lowest"` to
  `"Fastest"`/`"Highest"`) and `direction` (`"Clockwise"`, `"Counter-clockwise"`): for the AIO's own effects.
  `"Static colour"` uses `color_1`.
- While the AIO runs one of its own effects, the fans hold its first colour, because the sources number the fans' other
  effects differently.
- `pump_scope` (`choice`, `"0 (as L-Connect)"` or `"2 (as lian-li-linux)"`): the scope byte of every pump-light command.
  L-Connect always sends 0 on this AIO; 2 comes from the Galahad II Trinity's two light rings.
- `variant` (`choice`, group `layout`): `"Standard (stock fans on the AIO)"` (default),
  `"SL-INF (fans on a UNI HUB SL-INF)"` or `"Other ARGB fans or strips on the AIO"`.
- `fan_lighting` (on/off, default on, group `layout`): whether the fans' lighting cable is plugged into the AIO. When
  it's off, there is no `Fans` zone.
- `pump_order` (`choice`, group `layout`): `"Loop: down the left bar, up the right bar"` (default) or
  `"Both bars top to bottom"`.
- Groups: `mode`, the colours, `speed`, `brightness` and `direction` are `lighting`, and `max_rate` is `output`.
  `pump_scope` has no group, as it is a driver option.

Nobody knows whether the AIO stores each lighting command in flash memory. That's why nothing is streamed by default and
Candela colours is throttled. When the device stops (a rescan, `enabled: false`, the service exiting), Candela sends
nothing and the AIO keeps its last setting. The first command after Candela opens the AIO waits for its start-up, about
12 s, unless its screen already runs.

## Zones of the other modelled products

The docs of `candela_core::products` give the sources and say what is a guess.

- Lian Li UNI FAN SL-INF Wireless (`lianli_wireless:<RF address, 12 hex digits>`, experimental, `source: "hid"`,
  `kind: "fan"`, `product: "lianli.sl_inf_wireless_120"`): one device per cluster bound to the L-Wireless SYNC
  controller (driver `lianli_wireless`, ids `0416:8040` and `1a86:e304`). `serial` is the RF address
  `aa:bb:cc:dd:ee:ff`, and `location` is like `usb 1-4 · RF channel 8 · receiver slot 2`.
  - Zones `"Fan 1"` … from left to right, 44 LEDs each. They are mirrored when the receiver is on the right (drawing
    variant `"3 fans · receiver on the right"`).
  - Output `live` at 20 fps (frames from the effects), `keepalive_ms: 2000`. `status.playback` says what reaches the
    fans: a loop they play on their own, or live uploads, at most min(5, 6.6 ÷ clusters) a second.
  - Fan channel `fans` (`min_duty: 11`, `can_stop: false`, `can_hand_back: false`, `has_rpm: true`, `fans` = the
    cluster's fans). `hardware` and release stop the sending, which also ends the radio's own full-speed fallback. So
    the channel runs at 100 % when Candela stops, unless it was given another exit speed. The reading is the slowest fitted
    fan's rpm, so that one that stands still shows (on a water block slots 0 to 2; slot 3 is the pump).
  - Discovery only reads the controller's device list. Candela never binds new devices, unbinds any, changes the
    controller's radio channel, saves to the fans' flash (`0x15`) or sends the motherboard light sync (`0x27`).
  - Option `put_back` ("Put it back", on/off, default on): a cluster that reports a wrong channel or receiver slot is
    sent back to the controller's channel with a bind message. Nothing is saved on the fans.
  - While experimental drivers are off, the rescan's "found but not opened" note may list "Lian Li L-Wireless SYNC
    controller".
- Lian Li's other wireless devices on the same controller (experimental). Driver, id, `serial`, `location`, output,
  playback and safety rules are the same as above. The zones and the LED order are lian-li-linux's, with the sources in
  `lianli_wireless/layouts.rs`. The names are like `"UNI FAN TL Wireless · 3 fans (…51:51:51)"` or
  `"Strimer Plus Wireless (…61:61:61)"`.
  - UNI FAN SL V3, TL and CL Wireless clusters (`kind: "fan"`): `product` is the component that lights them,
    `lianli.sl_v3_wireless`, `lianli.tl_wireless`, `lianli.cl_wireless` or the user's own. Zones `"Fan 1"` … of 40, 26
    and 24 LEDs, never mirrored. Fan channel `fans` as above, with `min_duty` 14 (SL V3), 11 (TL LED) or 10 (TL LCD, CL;
    RL120 too). A CL's PWM skips 153 to 155, as L-Connect's does.
  - UNI FAN SL-INF, TL, SL and CL FLEX and P28 V2 clusters (`kind: "fan"`): `product` is the built-in
    `lianli.sl_inf_v3_wireless`, `lianli.tl_v3_wireless`, `lianli.sl_v4_wireless`, `lianli.cl_v2_wireless` or
    `lianli.p28_v2_wireless`, or the user's own. Zones `"Fan 1"` … of 44, 26, 26, 24 and 9 LEDs; the SL-INF FLEX is
    mirrored when the receiver is on the left. Fan channel `fans` with `min_duty` 10, 11, 14, 10 and 10. The CL FLEX
    skips the same PWM values as the CL.
  - HydroShift II LCD-C and LCD-S Wireless (`kind: "cooler"`, `product` `lianli.hydroshift2_lcd_c_wireless` or
    `lianli.hydroshift2_lcd_s_wireless`): zones `"Pump Head"` (24 LEDs), then `"Fan 1"` … (24 each).
    - Fan channel `fans` (`min_duty: 10`) when fans report to it.
    - Pump channel `pump` (`kind: "pump"`, `floor` and `min_duty` 64 on the LCD-C, 50 on the LCD-S,
      `can_hand_back: false`): a share of 2500 rpm on the LCD-C, 3200 rpm on the LCD-S. It is sent at once and then
      every second, as the pump timer in the cooler's parameter frame (RF `0x21`, with lian-li-linux's default screen
      settings). The reading is the pump's rpm.
    - Sensor `<device id>/coolant` (`kind: "temperature"`, "Coolant").
  - Strimer Plus Wireless (`kind: "led_strip"`, `product` `lianli.strimer_plus_wireless`, drawing variant like
    `"4 lines of 29 LEDs"`): zones `"Segment 1"` …, one per line. Only device types 1-4 are supported.
  - LANCOOL 217 INF and Vector V150 INF (`kind: "fan"`, `product` `lianli.lancool_217_wireless` or
    `lianli.lancool_v150_wireless`): zones `"Front"` (80 or 72 LEDs) and `"Rear"` (16). The V150 has a fan channel
    `fans` (`min_duty: 10`) when fans report to it; the 217 has none.
  - Universal Screen 8.8″ Wireless (`kind: "other"`, `product` `lianli.universal_screen_88_wireless`): zone
    `"Screen Ring"`, 88 LEDs. Their order is a guess.

  A note in the capabilities of the CL Wireless, the two cases and the Universal Screen says that lian-li-linux hasn't
  tested them on hardware either. The FLEX and P28 V2 fans have a note that they are untested. The radio never sends RF
  `0x19` (the screen's theme switch) or any other command outside its allow-list (`lianli_wireless/protocol.rs`,
  `gate`).
- Lian Li SL-INF, TL, SL and CL FLEX and P28 V2 fans on their own USB cable (driver `lianli_flex_usb`, ids `43a8:0101`
  to `43a8:0107`; id `lianli_flex_usb:43a8:<product id>:<address, 12 hex digits>`, experimental, `source: "hid"`,
  `kind: "fan"`): one device per cable. `serial` is the address `aa:bb:cc:dd:ee:ff`, `location` is like `usb 1-4.2`, and
  `product` is that of the same fans on the wireless controller. There are no options.
  - Only the P28 V2 (`43a8:0105`) and the CL FLEX (`43a8:0107`) get colours by cable. They have the zones and the
    drawing of the wireless fans, with output `live` at 20 fps and `keepalive_ms: 2000`. The others have no zones and no
    drawing, as no public driver sends them colours by cable.
  - Fan channel `fans` (`min_duty` 11 for TL, 14 for SL, 10 for SL-INF and CL FLEX, 8 for P28 V2; `can_stop: false`,
    `can_hand_back: false`, `keeps_without_power: true`). Its rpm is the slowest fan's.
  - The same fans can be a device of the wireless controller too. Nothing is sent by cable while that device is started
    and was heard within the last 10 seconds. The same goes while the fans are bound to a controller on USB that Candela
    doesn't use (handed back, its module off, taken by another program). `status.warning` says why.
  - When that begins, a speed held by cable becomes 100 % first, also one from before the cable dropped out. When it
    ends, the cable takes over without a rescan.
- Corsair iCUE LINK System Hub (`corsair_icue_link:1b1c:0c3f:<serial>`, experimental, `source: "hid"`, `kind: "cooler"`
  with a pump or AIO on its chains, else `"fan"`, `product: "corsair.icue_link_hub"`, `firmware` like `"2.9.488"`):
  - One zone per lit device on its two chains, in channel order (1–12 the first LINK port, 13–24 the second). Zones are
    named `"<channel> · <device>"` (`"1 · QX120 RGB"`, `"4 · H150i pump head"`). Each is laid out by its component,
    whose id is the zone's `product` (such as `corsair.icue_link.qx120_rgb`). Devices without LEDs (RX, RX MAX, the VRM
    fan) have no zone.
  - Identical neighbours make a drawing group (a row) named `"QX120 RGB · 1–3"`. Rows start placed on their own.
  - A device whose LED count isn't known (an unknown type, an XG3 HYBRID, one that doesn't describe itself) gets no
    colours. Neither does anything after it on the chain, as the colour stream is one buffer for the hub. The rescan
    note names its fit (`corsair_icue_link:<type>:<model>`), and a component made for that fit lights it.
  - Options in group `layout`: `layout_<device id>` for a device several components fit (the hub reports a QX120 and a
    QX140 alike), and `adapter_leds_<device id>` (0 to 204) for a LINK adapter's strips.
  - Output `live` at 30 fps, `keepalive_ms: 2000`.
  - One fan channel per fan and pump. Its id is the device's own id in lower case, and it is named like its zone
    (`min_duty: 20` for fans, `floor: 50` for pumps, `can_stop: false`).
  - `hardware` and release put a channel back on its default, since the hub runs no stored settings while Candela holds
    it. By default fans follow the hottest coolant reading, with 50 % up to 35 °C and 100 % from 45 °C, or run at 50 %
    without a reading. Pumps run at 70 %, and at 100 % from 50 °C.
  - Sensors `<device id>/<device's id>/temp` for every device that reports a temperature
    (`"H150i pump head coolant (4)"`, `"QX120 RGB air (1)"`). Nothing is sent to an HX1000i SHIFT CRYSTAL, so its pin
    currents aren't read.
  - A COMMANDER DUO is two zones, `"3 · COMMANDER DUO port 1"` and `"4 · COMMANDER DUO port 2"`.
  - Opening the hub switches it to software mode to read its device list. Stopping and closing switch it back, and it
    then runs the settings iCUE stored in it. Only the commands on the driver's allow-list are sent.
- Corsair iCUE COMMANDER CORE (`corsair_commander_core:1b1c:0c1c|0c32|0c2a:…`, experimental, interface 0, usage page
  `FF42`; `kind: "cooler"` with an AIO attached, else `"fan"`; `product` `corsair.commander_core` or
  `corsair.commander_core_xt`; `firmware` like `"2.11.221"`). `0c32` is the 2022 revision, also called COMMANDER ST, and
  `0c2a` is the CORE XT.
  - The controller measures how many LEDs are on each RGB port and on the AIO port, so there is one zone per lit port:
    `"Pump · H150i ELITE CAPELLIX pump head"` (the AIO's model from its radiator size, when it says) and
    `"Fan 1 · QL120 RGB"` … `"Fan 6 · …"`.
  - Each zone is laid out by the first component that fits `corsair_rgb` with that many LEDs. A fan comes first on a fan
    port, a pump head on the AIO port. Next comes one that fits `argb` with that many (a generic ARGB fan of 8, 12 or 16
    LEDs). A count no component has gets a plain ring.
  - The CORE XT's 3-pin port can't be detected. It is one plain zone `"RGB port"`, as iCUE set it up.
  - Identical fans in a row make a drawing group `"QL120 RGB · fans 1–2"`.
  - Opening it reads the properties `03`, `65` (pump port), `57` (pump version) and `58` (radiator size), then the
    endpoints `20`, `1a`, `17`, `21` and `1e`. Every answer is logged at debug level (`COMMANDER CORE detection`). A
    cooler counts as attached when fan header 0 reads a pump, the pump turns faster than 200 rpm, or property `65` reads 0.
  - With a cooler attached, `name` is the cooler's (`"iCUE H150i ELITE LCD"`). The model comes from the radiator size,
    the line from the pump version and from whether an ELITE LCD module `1b1c:0c33|0c39` is connected. With such a
    module, the pump head's drawing has the screen inside its ring and the device has `screen_pairing`.
  - If the cooler doesn't report its ring, `20` is read again after 0.5 s and 2 s. A ring that still isn't reported is
    lit as option `pump_ring` says (group `layout`: `"24 LEDs"`, `"29 LEDs"` or `"Not lit"`, kept per controller), and a
    note says it wasn't measured. The default is 24 LEDs for pump versions 3, 5 and 6 and 29 for 1 and 2. For an unknown
    version it is 24 with an LCD module, else 29.
  - On a cooler's fan ports a layout of the user's own comes first, then the fans from the cooler's box: ML RGB ELITE
    with an ELITE LCD, AF RGB ELITE with an ELITE LCD XT, and the 140 mm ones with a 280 or 420 mm radiator.
  - Option `layout_port<channel>` (group `layout`) is for a port several components fit (a QL120 or a QL140).
  - When the controller's LED port types don't match what it detected, Candela sets them and a note says so. Otherwise
    nothing is written. While a cooler is attached, the pump port keeps the pump head's type (`01 08`, which iCUE writes
    on every start) whether or not the ring was reported. A device with an LED count no Corsair fan type has stays dark,
    with a rescan note.
  - Output `live` at 30 fps (20 on `0c32`), `keepalive_ms: 2000`. Frames are cut to the controller's report length,
    taken from its HID descriptor, and sent again at least every 3 s.
  - Fan channels `pump` (`floor: 60`) and `fan1` … `fan6` (`min_duty: 20`) for the headers with something on them.
    `hardware` and release put a channel back on its default, since the controller runs no stored settings while Candela
    holds it. By default fans run at 50 % up to 35 °C coolant and at 100 % from 45 °C, or at 50 % without a reading. The
    pump runs at 75 %, and at 100 % from 50 °C.
  - Sensors `<device id>/coolant` and `/probe` (CORE), `/probe1` and `/probe2` (XT).
  - Opening it switches it to software mode. Stopping and closing close the colour stream and switch it back. Only the
    commands on the driver's allow-list are sent.

  The iCUE COMMANDER DUO in its USB mode (`0c56`, `product: "corsair.commander_duo"`) has zones `"ARGB port 1"` and
  `"ARGB port 2"`, each with the LEDs it counted at power-up (endpoint `20`). A port with none, or with more than 50,
  has no zone. It has the channels `fan1` and `fan2` and the sensors `/probe1` and `/probe2`. Option `mode` is
  `"Own lighting"` (the default) or `"Candela colours"`. The DUO stays in hardware mode until Candela colours is chosen
  or one of its fans is managed. Output `live` at 20 fps, `keepalive_ms: 2000`. Endpoints `1d` and `1e` and the apply
  step are never used on it.
- Lian Li UNI HUB SL-INF (`lianli_uni_hub_slinf:0cf2:a102:<USB port>`, `product: "lianli.sl_inf_120"`). All UNI hubs
  report the same serial number, so the id comes from the USB port (on Windows, the HID path).
  - One zone per fan, `"Port 1 · Fan 1"` … in port and chain order, with 20 LEDs each: `Hub ring 1`–`8`, then
    `Frame strip 1`–`12`, left to right along the top edge. The drawing repeats the frame strip on the bottom edge as
    `copies`.
  - Options `fans_1` … `fans_4` (group `layout`): fans per port, 0–4.
  - Option `builtin_effects` ("Smooth built-in effects", on/off, default on, group `output`): a ring whose lighting is
    breathing, a spectrum cycle or a rainbow runs the hub's matching effect, which is set once, instead of live frames.
    `status.playback` says what runs.
  - Driver options `packet_gap`, `colour_transfer` and `led_limit`. `colour_transfer` is `"Interrupt pipe"` (the
    default) or `"Control pipe (SET_REPORT)"`, which is untested on the hub. If the hub refuses it, Candela goes back to
    the interrupt pipe by itself.
  - Options in group `lighting`: `mode`, `color_1` … `color_4`, `effect_speed`, `effect_brightness` and
    `effect_direction`. `mode` ("Lighting") is `"Candela colours"` (the default, live frames), `"Off"` or one of the
    hub's own effects: `"Rainbow"`, `"Rainbow morph"`, `"Static colour"`, `"Breathing"`, `"Breathing rainbow"`,
    `"Colour cycle"`, `"Meteor"`, `"Meteor rainbow"`, `"Runway"`, `"Stack"`, `"Tide"`, `"Heartbeat"`.
  - An own effect is sent once when chosen: per LED port its colours and effect, then the commit `E0 60 00 01`. The hub
    animates it itself, and live frames are ignored meanwhile.
  - The fan count of a port is sent once before its first update and again when it changes. Each update sends the
    colours of every changed port first, then their static-effect commands.
- Corsair LS100 (`corsair_lighting_node:1b1c:0c1e:…`, `product: "corsair.ls100"`): zones `"Lighting Channel 1"` and
  `"Lighting Channel 2"` from the setup. They aren't resizable (`POST …/zones/{zone}` is refused).
  - Output `live` at up to `max_fps` frames a second, fewer when the packets don't fit (about 25 for one 84-LED strip,
    15 for two).
  - `power_limit` (default 1.0, off): 0.5 matches iCUE, which never sends the LS100 more than half brightness.
  - `max_fps` ("Update rate", 10–60): the default is 25, because Corsair states 25 updates a second "with no
    flickering". Faster has only been tried on one LS100. The Lighting Nodes also default to 25, as iCUE drives them,
    and the other models to 30.
  - `command_pause` ("Command pause", 0–2 ms, default 2): the shortest time between two messages.
  - `icue_channel_order` (group `layout`, default on): zone 0, iCUE's Lighting Channel 1, drives the controller's
    channel byte `0x01`. The Corsair Lighting Protocol's author found that iCUE numbers them that way; it is unverified.
- Corsair LT100 Smart Lighting Towers (`corsair_lighting_node:1b1c:0c23:…`): like a Lighting Node Core with one channel
  of at most 108 LEDs (27 a tower, 27 at first). No colour value above 127 is sent.
- Corsair Lighting Node Pro, Commander Pro and Lighting Node Core
  (`corsair_lighting_node:1b1c:0c0b|0c10|0c1a|1d00|1d04:…`). This includes the controllers built into the Obsidian 1000D
  (a Commander Pro) and the SPEC-OMEGA RGB (a Lighting Node Pro whose channel 1 is the case's 30-LED front strip).
  - Until an `led_channels` setup is applied (see [Setup](device-setup.md#setup)), there is one resizable zone per
    channel, `"Channel 1"` (and `"Channel 2"`), with a generic drawing.
  - With a setup, there is one zone per device on the channels, in data-line order (`"Channel 1 · 2 · QL120 RGB"`),
    drawn from the devices' components (`product` `corsair.commander_pro`, `corsair.lighting_node_pro` or
    `corsair.lighting_node_core`). A channel that is one plain run of LEDs, or nothing, keeps its `"Channel 1"` zone.
    The zones are then not resizable (`POST …/zones/{zone}` is refused).
  - The options are the LS100's `power_limit` and `max_fps`, which defaults to 25 on the Lighting Nodes and 30 on the
    others. On a Commander Pro or 1000D with more than 204 LEDs in all, `power_limit` defaults to 204 divided by that
    count (rounded down to 0.05) and caps both channels together. A value the user sets caps each channel, as on the
    others.
  - The Commander Pro and 1000D also have fan channels `fan1` … `fan6` for the headers that report a fan
    (`min_duty: 20`, `can_stop: false`). Options `fan1_drives` … `fan6_drives` (`"Fan"` or `"Pump"`, group `layout`)
    mark a header as a pump's, which never gets less than 50 %. Only a fixed duty is ever sent, only when it changes and
    only to channels under Candela's control.
  - The fan speeds and the probes (sensors `<device id>/temp1` … `/temp4`) are read only while some channel is under
    Candela's control.
  - `hardware` and release send nothing. The controller keeps the last duty, as no command brings back the setting iCUE
    stored. So its channels have `limits.can_hand_back: false` and run at 100 % when Candela stops, unless given another
    exit speed.
  - On Linux, the controller has no fan channels while the `corsair-cpro` kernel driver has it; hwmon shows them. On
    Windows every exchange of the family holds `Global\CorsairLinkReadWriteGuardMutex`.
- Corsair DDR5 memory (`corsair_dram:piix4-0`, `kind: "memory"`, `product: "corsair.ddr5_memory"`): all the Corsair
  sticks on the chipset SMBus are one device, named after their model ("Corsair Dominator Titanium RGB DDR5").
  - One zone per stick, `"Stick 1 (0x19)"` …, numbered in address order and listed in the order of the slots they are in
    (the `memory_slots` setup). A Dominator Titanium's zone is its light bar of 11 LEDs (`led_count` 12 stays an expert
    option).
  - The drawing shows the sticks' top edges as seen through a side window (135.9 × 7.7 mm each), upright side by side,
    with empty slots as outlines. The slots are 9.5 mm apart like those in Candela's board drawings, so the upright
    drawing fits a board's memory slots as it is. The setup says how it is turned.
  - Each stick's options carry its address. `s19_fitted` ("Stick 1 (0x19): Light bar fitted"; off: no LEDs, nothing
    sent) and `s19_reverse` ("…: Light bar turned round") are in group `layout`. `s19_led_count` is the LED count.
  - `s19_lit_by` ("…: Lit by", group `use`) is `Candela` (the default) or `Another program`. Another program's stick is
    sent nothing: its zone keeps its place with 0 LEDs, its drawing shows it unlit, and the other sticks carry on. The
    choice is saved like every option; `hand_to` with `parts` sets it only while a program runs.
  - Output `live` at the slowest stick's rate. Each stick gets its part of every frame in one go (one hold of the
    SMBus).
  - One SMBus segment has room for eight sticks (0x18 to 0x1F). Sticks of a second segment would be `b1s18` … and
    `"Stick 9 (bus 2, 0x18)"`.
  - Detection allows for other programs on the bus (iCUE, OpenRGB, sensor tools). Each stick's information block is read
    in one go. A stick that doesn't answer, or answers garbled, is tried again a few times, well within a second.
  - When the firmware's memory table (SMBIOS) lists more Corsair DDR5 sticks than answered, a note names them. The
    service looks again after 30 s and then at growing intervals, eight times within about half an hour, without
    touching the sticks that run. When one answers, the memory's devices are opened again together with it.
- ASUS Aura USB on the ROG Crosshair X870E Extreme (`product: "asus.rog_crosshair_x870e_extreme"`, recognised by its
  DMI/SMBIOS name): zones `"ADD_GEN2_12 · plug 1"`, `"ADD_GEN2_12 · plug 2"`, `"ADD_GEN2_3"` and `"ADD_GEN2_4"`,
  resizable 0–120 each and 500 together. The last one is confirmed on the board; the order of the others is from the
  manual.
  - They are drawn as chains below the board. The board shows its LCD in `screen` and its CPU socket `AM5` and memory
    slots `DIMM_A1` to `DIMM_B2` in `slots`. The slots are named from the CPU socket outwards, which is a guess.
  - The ROG Crosshair X870E Glacial is drawn the same way (`asus.rog_crosshair_x870e_glacial`).
- ASUS Aura USB on the other AM5 X670 and X870 boards Candela knows (recognised by their DMI/SMBIOS name, suffixes such
  as `WIFI`, `WIFI7`, `NEO` or `BTF` allowed): `asus.rog_crosshair_x870e_hero`, `_x870e_dark_hero`, `_x870e_apex`,
  `_x670e_extreme`, `_x670e_hero`, `_x670e_gene`; `asus.rog_strix_x870e_e`, `_x870e_a`, `_x870e_h`, `_x870_f`,
  `_x870_a`, `_x870_i`, `_x670e_e`, `_x670e_f`, `_x670e_a`, `_x670e_i`; `asus.tuf_gaming_x870e_plus`, `_x870_plus`,
  `_x870_pro`, `_x670e_plus`; `asus.prime_x870_p`, `_x670e_pro`, `_x670_p`; `asus.proart_x870e_creator`,
  `_x670e_creator`.
  - Zones `"Onboard LEDs"` (if any), `"RGB_HEADER1"` … (as many as ASUS's spec page lists, when the controller's onboard
    channel has room) and `"ADD_GEN2_1"` … (0–500 each; beyond the documented headers `"ARGB header n"`).
  - The drawing has the board's form factor, its CPU socket (`cpu`, `AM5`) and its memory slots in `slots`: `DIMM_A1` to
    `DIMM_B2`, or `DIMM_A` and `DIMM_B` on two-slot boards.
  - Other boards have zones `"ARGB header n"` (0–500) and `"12 V RGB header n"` and a generic board drawing.
- ASUS ROG Astral RTX 5090 (air-cooled models; `product: "asus.rog_astral_rtx5090"`): the controller's LED groups as
  `"Light bar"` (and `"Light bar (end)"`, or `"Light bar (part n)"`), sharing one bar along the card's top edge. Option
  `led1_at` (`"Bracket end"`, `"Power-connector end"`; group `layout`).
- ASUS TUF Gaming Radeon RX 7900 XTX (`product: "asus.tuf_rx7900xtx"`): the controller's LED groups as `"Light bar"` (or
  `"Light bar (part n)"`), sharing one straight bar on the card's top edge. Option `led1_at` (`"Bracket end"`,
  `"Far end"`; group `layout`).
- ASUS ROG Harpe II Extreme Edition 20 (`asus.rog_harpe2_ee20`): one zone `"Logo"` on the palm. The Harpe II Ace
  (`asus.rog_harpe2_ace`) has `"Scroll wheel"` instead. On Windows the receiver's lighting collection is matched by its
  place in the path (`mi_02&col03`).
- Keychron Q6 HE 8K (`3434:1060` ANSI, `1061` ISO guessed; `product: "keychron.q6_he_8k"`): one zone `"Keys"` with every
  LED at its key's centre and the key names in `led_names` (from the cells the keyboard reports). Other Keychron boards
  keep the matrix grid and a generic drawing.
