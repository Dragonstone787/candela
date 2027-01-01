# Notes on single devices

Most devices need nothing but their module. These are the ones that need a setting, have a limit or do something you
wouldn't expect. Search the page for yours with Ctrl+F. Screens have [their own notes](screens.md#good-to-know), and so
do [lights on the network](network-lights.md).

Nearly all of these drivers are [experimental](devices.md#what-experimental-means).

## Fan hubs and controllers

### Lian Li UNI HUB

The hub can't count its fans, so set the number for each port on the **LED layout** tab. If you move the hub to another
USB port, Candela treats it as a new device. White gets 60 % of its full brightness at most, to protect the hub.

With fans on all four ports, an SL hub takes about 6 colour changes a second and an AL hub about 3, so moving effects
look stepped. With fewer ports in use, the hub is faster. A fan never goes below 42 % on SL and AL hubs, and never below
12 % on SL V2 and AL V2 hubs.

### Lian Li UNI HUB SL-INF

The fan count, the USB port and white work as on the UNI HUB above. With fans on all four ports this hub takes about 7
colour changes a second, with fewer ports more. That is why Plasma and other fast effects look stepped on it, in other
programs too.

Breathing, a colour cycle and a rainbow stay smooth, because the hub runs those by itself. As the hub keeps its own
time, these effects slowly drift away from your other devices. If you want everything in step, turn off **Smooth
built-in effects** on the hub's page.

The fans never stop. Their lowest speed is 10 %, about 210 rpm.

### Lian Li wireless fans

Pair the fans once in L-Connect 3, then close that program. On Windows the controller also needs the WinUSB driver that
L-Connect installs. Effects that repeat run on the fans themselves and are smooth. Effects that follow sound, the screen
or a game are sent by radio, at most 5 times a second. After Candela stops, the fans keep the last colours until
L-Connect runs or they lose power.

When the fans get a new speed, they can show the lighting saved in them for about a second. Candela therefore follows a
curve more calmly here than on other fans: it ignores short jumps in temperature, but speeds up at once when the
temperature really rises.

### Lian Li FLEX and P28 V2

Use their USB cable or the wireless controller, not both. If both could control the fans, Candela sends nothing by
cable and says why. By cable, only the CL FLEX and P28 V2 get Candela's lighting.

### Lian Li UNI FAN TL controller

The controller keeps its own lighting until you choose **Candela colours** under **Lighting** on its page. Each fan then
shows one colour.

### Corsair iCUE LINK System Hub, COMMANDER CORE and CORE XT

While Candela lights the hub, the settings stored by iCUE don't run, so Candela has to run every fan and pump on it,
even those you gave no mode. Fans get 50 %, rising to 100 % as the coolant goes from 35 to 45 °C. The pump gets 70 to 75
%, and 100 % at 50 °C. Without a coolant reading, fans stay at 50 % and the pump at 70 to 75 %. You can set your own
speeds on the [Cooling](cooling.md) page. The fan of an HXi SHIFT power supply on the LINK hub follows the power
supply's own temperature.

iCUE must be closed. When Candela stops, iCUE's stored settings come back.

### Corsair COMMANDER DUO

When the DUO is on its own USB cable, Candela leaves it alone until you give a fan a mode or choose Candela's colours.
From then on Candela runs all its fans: those you gave no mode run at 50 %.
If a pump is plugged into a fan header of a DUO or CORE XT, mark the header as **Pump** under **LED layout**. The pump
then gets at least 60 % while Candela sets its speed.

### Corsair Commander Pro and Lighting Nodes

These controllers can't tell what is plugged in, so build the chain under **LED layout** in the order the cable runs.
The Commander Pro keeps the last fan speed after Candela stops, even while the PC restarts, so set **When Candela
stops** for its fans. If you mark a header with a pump as **Pump**, it never goes below 50 %. If a Lighting Node Pro
doesn't react any more, click **Reset** on its page.

### Corsair LS100

If the wrong strips light up, turn off **iCUE channel numbering**. If long, bright strips flicker, connect the second
power cable Corsair recommends.

### HYTE Nexus and THICC

All fans share one switch, so Candela only runs them once every fan has a mode. About five seconds after Candela stops,
the fans run by themselves again. The THICC Q80 isn't supported.

With turbo off on a THICC cooler, its fans stay at 70 % or less and its pump runs slower, except at 100 %. The Cooling
page then shows the speed they really get, and the device says that turbo is off.

### Thermaltake Riing controllers

Set the number of LEDs for each port. A Floe Riing pump head has 12 (if that doesn't fit, try 6). Mark a port that must
never run slowly as **Pump**, and it stays at 60 % or more. Without Candela the fans keep their last speed until the PC
loses power. If the first Riing shows its own flowing colours instead of yours, turn on **Other colour byte**.

### ARCTIC Fan Controller

On Linux, Candela only shows the controller's readings while the kernel's own driver has it. If you set speeds through
that driver, set the pump's channel first, because the driver sends 40 % to every channel you haven't set yet.

### Others

- Razer PWM PC Fan Controller: it may store speeds, so Candela sends them rarely and the fans react slowly. While
  Synapse, Libre Hardware Monitor or Fan Control runs, Candela leaves the fans to that program.
- NZXT Control Hub: Candela controls only its fans, not its lighting. The Control Hub Lite isn't supported.
- be quiet! IO Controller: Candela only reads it.
- Lian Li Strimer Plus: a change across all strips takes about a second, and white gets half its brightness at most.

## Coolers

### Lian Li Galahad II LCD, Vision and Trinity

The lights stay as they are until you choose **Candela colours** under **Lighting** on the device's page. On the LCD and
Vision, the pump head and the fans each show one colour, which changes at most once a second. Choose your **version** on
the **LED layout** tab, because the fans of the SL-INF version are connected to their own hub.

The Trinity keeps the last speed even without power, and the LCD and Vision may do so too. The fans of these coolers
can't be given back to the motherboard, so leave **When Candela stops** at a safe speed.

### Lian Li HydroShift II LCD

One command sets the pump and all three fans together. If you give only one of the four a mode, the others run at full
speed, so give a mode to all of them. When Candela stops, they stay at their **When Candela stops** speed. The ring
keeps the cooler's own lighting. While the wireless controller controls the same cooler, Candela sends nothing by cable.

### Corsair ELITE LCD

If the ring of the pump head stays dark or its colours are shifted, choose 24 or 29 LEDs under **LED layout**. The check
on that tab lights the ring red, which shows you the right number.

### Corsair Hydro PLATINUM, PRO XT and ELITE

Nothing goes to the fans until you give one of them a mode. Then Candela runs all of them, and those you left alone
follow a curve inside the cooler that reaches 100 % at 60 °C.

### Corsair Hydro GT, GTX, v2 and PRO (Asetek)

Nobody has tried these coolers yet. On Windows they need Corsair's driver from iCUE, or WinUSB. With WinUSB, iCUE and
FanControl lose the cooler until you undo it. While iCUE or another program such as liquidctl has the cooler, Candela
leaves it alone and says so.

The pump head shows one still colour. On the H80i GT, H100i GTX, H110i GTX, H80i v2, H100i v2 and H115i, the pump has 17
levels instead of a speed, and the lowest is 50 %. PRO pumps never go below 50 % either, and no fan goes below 20 %.

There is no way to give the pump and fans back to the cooler's own control. When Candela stops, the pump runs at full
speed and the fans at their **When Candela stops** speed. After a shutdown a fan keeps its speed until the cooler loses
power.

If Corsair's driver hangs while Candela sets a speed, Candela tries to set full speed and then leaves the cooler alone
until the PC restarts. If the fans aren't at full speed then, restart the PC.

Candela only reads the H80i PRO. EVGA CLC and NZXT Kraken X31 to X61 aren't supported.

### NZXT Kraken 2024 Elite and Plus

The lights of the 2024 Elite change slowly, and not at all while its screen shows a live dashboard, so still colours and
slow effects suit it. The Kraken Plus 360 RGB isn't supported.

## Motherboards

### Lights

Set the number of LEDs for each ARGB header you use. On ASUS boards, the headers keep the board's own lighting until one
of them has LEDs set. Then Candela takes all of them, and those with 0 LEDs stay dark. If a header flickers, see
[Troubleshooting](troubleshooting.md#the-lights-flicker-or-show-the-wrong-colours). On an NZXT N7, set plain strips on
the **LED layout** tab.

What you plug into a header gets its own place on **Lighting › Arrange**, next to the board.

The HP Omen 30L may store every colour, so it only gets still ones. After 8 changes in a short while, Candela sends only
about one every 70 minutes.

### Fan headers

Pump headers never go below 50 %. The CPU's headers and those without a name never go below 30 %.

On MSI boards with an NCT6687D chip, fan control works only on some models. Candela only reads Chipset Fan, EZ-Connect
Fan and System Fan 7 of the 800 series. The same goes for boards with an NCT6683D or NCT6686D, Gigabyte boards with an
IT8689E or a newer IT8688E, and the second chip on Gigabyte boards. On Windows, only headers 2 and 3 of an IT8613E can
be set.

If Candela can't give a header back after a crash, it says so. Restart the PC, and the BIOS sets every header again.

## Memory

All sticks are one device with a zone for each. If they are in the wrong order, set **Memory slots** on the **LED
layout** tab. Candela reaches the sticks only on boards with an AMD processor: it can't use Intel's memory bus yet, and
on such a board the module says so.

Close other lighting programs before you turn on the module. Candela notices most of them, but not G.Skill's Trident Z
Lighting Control or T-Force Blitz when they are installed in an unusual folder.

- Corsair DDR5: each stick has 11 LEDs. Try 12 only if one stays dark.
- Other brands and DDR4 are in the module **RGB memory sticks**. Once it is on, its window under **Modules** has a switch for
  each family of sticks; each asks before it turns on and says what can go wrong.
- Kingston FURY: these get still colours only, at most one change a second. Candela looks for FURY and HyperX sticks
  only when every slot holds a Kingston stick.
- G.Skill and Kingston FURY DDR5: after you change sticks, restart the PC. A shutdown with Windows' Fast Startup isn't
  enough.
- On DDR4 boards with a stick from Crucial, Micron, Patriot or an unnamed maker, Candela skips some addresses. It
  doesn't find sticks that another program has moved to one of these.

Kingston and HyperX sticks normally get their own effect back when Candela stops. They keep Candela's last colours if
another lighting program is running at that moment or if there isn't enough time, for example at a shutdown.

## Graphics cards

When Candela stops, most cards show their earlier lighting again. Gigabyte and ASRock cards, cards that get still
colours only, and some older MSI cards keep the last colours.

Radeon cards on Linux need kernel 6.15 or newer, NVIDIA cards driver 525 or newer.

### Cards that get still colours only

These cards store every colour, or may, so Candela sends them no moving effects. **Shows** on the **Lighting**
tab says what you see instead.

- Zotac RTX 30 and 40, PowerColor, MSI and PNY RTX 40 and 50, Colorful RTX 2070 SUPER
- EVGA GTX 10 and RTX 20, except the GTX 1080 FTW, GTX 1070 FTW and GTX 1070 Ti FTW2. On Linux those three need NVIDIA's
  own driver.
- Palit and Gainward GTX 10, Galax and KFA2 RTX 20 and 30, Sapphire Nitro+

If one of these cards doesn't answer as expected, Candela leaves it alone until Candela is started again.

### ASUS

Candela doesn't open the card while Armoury Crate, OpenRGB or SignalRGB runs. If the card's lighting controller has a
version Candela doesn't know, **Devices** names that version. Please [report it](troubleshooting.md#report-a-problem).
To try the card anyway, add the version to `smbus.trusted_ene_versions` in
[`config.json`](troubleshooting.md#find-the-settings-and-the-logs).

Some older cards (GTX 10 to RTX 20, RX 400 to RX 5700) keep showing an effect of their own. Setting a still colour once
in ASUS's program may help.

### Gigabyte and AORUS

Candela sends nothing while Gigabyte Control Center, RGB Fusion or OpenRGB runs. RTX 50 and RX 9000 cards with several
zones change only once or twice a second. Fifteen cards, among them some RTX 40 Eagle and Aero, show up in **Devices**
but aren't lit, because it isn't known for sure which messages they take. If the lighting stops answering, cut the PC
from the mains for a while.

### Others

- ASRock: the lights flash white for a moment at each change, so they get still colours. Turn on **Moving effects**
  under **Lighting** on the card's page for effects anyway, at one change a second.
- Zotac RTX 30 and 40: the whole card gets one colour, and a strip plugged into it gets nothing. Some cards take no
  change at all, and then Candela shows an error.
- Zotac RTX 50, EVGA RTX 20 Black and Sapphire RX 5000 to RX 9000: found, but not lit.

## Keyboards, mice and headsets

### Devices with Dynamic Lighting (HID LampArray)

Turn on the module **HID LampArray** and **Experimental drivers**, then click **Rescan**. If the colours keep changing
back, turn off **Use Dynamic Lighting on my devices** in Windows' **Settings › Personalization › Dynamic Lighting**.

### Keyboards with VIA or Vial

Turn on **VIA and Vial keyboards** and **Experimental drivers**, then rescan. Most of these keyboards show their own
effect in Candela's colour. With VialRGB, every key gets its own colour.

Close VIA and Vial first. While Candela changes the colours, they can read wrong values from the keyboard and save them.
Candela itself saves no lighting on the keyboard. The VIA app and the keyboard's own lighting keys do, and they store
whatever shows at that moment.

If Candela can't recognise your keyboard for certain, add it in the module under **Custom hardware › Add › New device
rule**.

### Keychron

Close Keychron Launcher, VIA and Vial first, or Candela sends the keyboard nothing. On some models the keyboard paints
white over your colours, on the Caps Lock key while Caps Lock is on and on the Num Lock key while Num Lock is off. Most
models are drawn as a plain grid, but every key still gets its own colour.

### ASUS ROG and TUF

The keyboards show their own lighting again only after you switch them off and on, or change their profile. The
**Mouse** tab of a ROG Harpe II changes what the mouse itself stores: DPI, polling rate and sleep. A
[profile](profiles.md#fans-graphics-card-monitor-and-mouse) can set the first two without storing them.

### Cooler Master

European MK750, SK630 and SK650 boards get a colour for every key, others one colour for the whole keyboard. An MK750
with firmware 1.05 or newer isn't supported. MP750 mats save every colour, so they only get a single still one and keep
it when Candela stops.

### Ducky, Das Keyboard and AORUS M2

On a Ducky One Series RGB, set **Key layout** to ANSI (US) or ISO (Europe), or three keys may stay dark. The One 2 RGB,
Shine 7 and One 2 TKL get still colours only, and their Fn layer and macros may stop working until you plug them in
again. These three, the Das Keyboard 4Q, 5Q and 5QS and the AORUS M2 mouse keep the last colours when Candela stops.

### Headsets

Corsair headsets keep their own lighting at first. While they show Candela's colours, their mute button doesn't work. If
a SteelSeries Arctis Nova 3, 5 or 7 is missing after a start, unplug its dongle and plug it in again.

Most USB headsets have a few settings of their own that every sound driver can reach: sidetone, its level and the
headset's automatic gain. Turn on the module USB headsets and experimental drivers on the Modules page, and a headset
that Candela has no driver for shows up as a device with these settings on its Headset tab. A headset that Candela has a
driver for gets the ones its driver doesn't have among its own options. On Linux you also get the microphone's level and
mute here. On Windows those two stay on the Audio page, as they are in Windows, and the Headset tab has a link to them.

Candela only writes a setting you changed, and writes it again when the headset comes back with another value. The
settings stay with the headset on another USB port if it has a serial number. Candela looks at the headsets when it
searches for devices and when you open their tab, and not in between. If the microphone has Auto volume in its effects
on the Audio page, turn the headset's automatic gain off, because the two work against each other. Bluetooth headsets,
monitors' sound over HDMI and the mainboard's sound aren't covered.

### Laptops

- MSI: choose your model on the device's page.
- ASUS ROG and TUF: some keyboards get one colour for all keys, changed at most twice a second.
- Lenovo with a light for every key (2022 and later): first make a profile with an **Aurora Sync** effect in Lenovo's
  program.
- Acer Nitro and Predator: they keep Candela's last colours until you switch the laptop off.
- Clevo and Tuxedo: if the backslash, Enter or left Shift lights wrong, choose the other **Key wiring**. Their light bar
  gets still colours only.
- AORUS: the keyboard gets still colours only.
- HP OMEN with four zones: nobody has tried this one yet. The keyboard gets still colours only, at most one change a
  second. Candela needs administrator rights for it on Windows and hp-omen-linux-module on Linux. After a crash the
  keyboard may keep Candela's colours, perhaps even over a restart. Don't set the lighting in OMEN Gaming Hub at the
  same time.

## Controllers, wheels and flight sticks

- DualShock 4 and DualSense: games light these themselves, so Candela only does so after you choose its colours. Over
  Bluetooth, some older games then can't read the buttons, so use the cable or turn the pad off in Candela.
- MOZA wheels: close Pit House, SimHub and boxflat first. For shift lights, put a **Gauge** with the game's revs on the
  rim.
- Logitech G29 and G923: the wheel has to be in PC mode.
- VIRPIL: close the VPC Configuration Tool first. The lights have only 64 colours, so soft fades show steps.
- Logitech X56: it keeps the last colour until you plug it in again.

## Power supplies

### Corsair AX760i to AX1600i

Candela only reads these power supplies, and nobody has tried that yet. The AX850i, AX1000i and AX1300i aren't
supported, and an AX1200i shows nine of its ten 12 V channels. On Windows, Candela needs Corsair's driver from iCUE, or
WinUSB. With WinUSB, iCUE, FanControl and HWiNFO lose the power supply. While iCUE, its service or Open Link Hub runs,
Candela reads nothing.

### NZXT E500, E650 and E850

It isn't known for sure which connectors each 12 V rail feeds. While NZXT CAM or CoolerControl runs, Candela reads
nothing. If another program such as liquidctl reads one of these power supplies at the same time, both programs may show
wrong values.

## Sound devices

The Creative Sound BlasterX G6 stores every colour, so its logo gets one still colour. After 60 changes in a short
while, Candela sends at most one an hour.

While Wave Link runs, Candela leaves Elgato Wave microphones to it. On Windows, changing their settings needs Elgato's
driver, which comes with Wave Link. The MK.2 models and the Wave XLR Pro work on Linux only.

## Monitors

Candela controls the light through the monitor's USB cable, so plug that into the PC. On Cooler Master's GM27-FQS and
GM34-CWQ, the stand has a micro-USB cable of its own for this.

ASUS ROG monitors may also need Aura Sync turned on in their menu. Their lights stay off when Candela stops. Candela
leaves MSI monitors alone if it doesn't know their layout. An MSI monitor's light stays off when Candela stops, until the
monitor was without power once.
