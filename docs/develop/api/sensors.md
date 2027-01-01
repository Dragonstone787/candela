# Hardware monitor

`GET /api/sensors` (poll about once a second):

```json
{
  "sources": [ { "name": "hwmon", "ok": true, "error": null, "readings": 14 } ],
  "readings": [ { "id": "hwmon/k10temp/temp1", "hardware": "AMD Ryzen 9 9950X3D", "kind": "temperature",
                  "label": "Tctl", "value": 54.2, "unit": "°C", "min": 41.0, "max": 77.5, "avg": 52.9,
                  "part": { "key": "cpu", "name": "AMD Ryzen 9 9950X3D", "kind": "processor",
                            "source": "hwmon", "group": "hwmon/k10temp" } } ],
  "parts": [ { "key": "gpu:pci-1-0-0", "name": "ROG Astral GeForce RTX 5090 OC", "kind": "graphics_card",
               "pci": "01:00.0", "slot": "PCIEX16_1", "place": "PCIEX16_1",
               "title": "ROG Astral GeForce RTX 5090 OC",
               "sources": ["NVML", "Power Detector+", "WireView"], "readings": 57,
               "groups": [ { "key": "wireview/0123456789AB", "source": "WireView", "hardware": "WireView Pro II",
                             "auto": "gpu:pci-1-0-0", "chosen": null, "part": "gpu:pci-1-0-0", "movable": true,
                             "targets": [], "pick": false } ],
               "figures": [ { "role": "temperature", "id": "nvml/pci-1-0-0/temp", "history": "gpu.temp" },
                            { "role": "power", "id": "wireview/0123456789AB/power", "history": "wireview.power" } ],
               "power": { "headline": "wireview/0123456789AB/power", "value": 412.0, "margin_w": 3.0, "too_far": false,
                          "sources": [ { "id": "wireview/0123456789AB/power", "source": "WireView", "measures": "cable",
                                         "value": 412.0, "same": true, "too_far": false },
                                       { "id": "asus_power/pci-1-0-0/power", "source": "Power Detector+",
                                         "measures": "connector", "value": 409.0, "delta_w": -3.0, "delta_pct": -0.73,
                                         "same": true, "allowed_w": 20.6, "too_far": false },
                                       { "id": "nvml/pci-1-0-0/power", "source": "NVML", "measures": "board",
                                         "value": 430.0, "delta_w": 18.0, "delta_pct": 4.37, "same": false,
                                         "too_far": false } ] } } ],
  "update_rates": false,
  "graphics_cards": { "as_one": false, "order": ["gpu:pci-1-0-0"] }
}
```

Readings are sorted by hardware, then kind, then label. `kind` is one of `temperature`, `fan`, `voltage`, `current`,
`power`, `clock`, `load`, `data`, `throughput`, `energy`, `other`. `min`, `max` and `avg` cover the current session, or
the time since the last reset. The `update rates` source has each lighting device's frames per second
(`candela/<device id>/update_rate`).

## Sources

The `devices` source holds what devices measure themselves, refreshed by fan control. While Candela has the Galahad II
open, its coolant temperature is there (`<device id>/coolant`, hardware "Galahad II LCD"). A wireless device's battery
is `<device id>/battery` (%, as the device last told it, gone while it sleeps or is off, or while it charges at a level it can't tell; behind one receiver the emptiest). `battery.lowest` is the lowest battery of those in use and not
charging, or 100 while there is none.

The `system` source's average processor clock (`system/cpu/clock`) is cpufreq's on Linux. On Windows it is the base
clock times the counter `\Processor Information(_Total)\% Processor Performance`, which is above 100 % while the
processor boosts, or sysinfo's clock, which never shows the boost, when the counter gives nothing. There `cpu.clock`
takes HWiNFO's and LibreHardwareMonitor's average first. The single CPUs' clocks are sysinfo's.

The `HWiNFO` source (Windows, HWiNFO with shared memory on) drops its readings once HWiNFO's poll time hasn't moved for
10 s or five of its polling periods, whichever is longer. It then has `ok: false` and the reason in `error`. This
happens when HWiNFO hung, or crashed while another program keeps its shared memory open. Curves then fall back as for
any lost sensor.

The `NVML` source (setting `sensors.nvml`, on by default) names each NVIDIA card by its PCI location, like the GPU
counters below: `nvml/pci-<bus>-<device>-<function>/temp`, `load`, `power`, `clock_graphics`, `vram_used` and the rest.
The PCI domain comes first where it isn't 0, and a card without a location goes by its UUID. NVML's own numbering of the
cards may change between restarts, while the location stays as long as the card is in its slot. The card with the lowest
PCI location (NVML's first) feeds `gpu.temp` and the other GPU signals.

NVIDIA's driver needs about 0.7 ms of processor time for each reading of a fan, against a few µs for any other reading.
A card's fans (`nvml/<card>/fan1`, `fan1_rpm` and so on, and `gpu.fan`) are therefore read every second only while
something uses them, and every 5 s otherwise. They are used while a page is open, while a threshold rule watches one,
and for 10 s after anything took one from the signals: fan control, alerts, calculated sensors, the history, the
on-screen display, a screen's dashboard, lighting bound to one, MQTT, automatic profiles, or `GET /api/sensors` and
`GET /api/signals`. In between the last values stay and keep the age of their reading, so `gpu.fan` and the fans'
`sensor:` signals don't count as fresh for whatever asks for the last few seconds. `GET /api/gpu` follows the same rule.
Fan control of a card's own fans reads them itself whenever it needs them.

Earlier versions saved ids with NVML's number (`nvml/gpu0/temp`) in fan curves, dashboards, the on-screen display and
profiles. When the service starts, such an id is moved to the card that has that number. While NVML can't be read, the
ids stay as they are.

The `Windows GPU counters` source (Windows, setting `sensors.gpu_counters`, on by default) reads graphics cards other
than NVIDIA's through Windows itself. These are the values Task Manager shows:

- `d3dkmt/pci-<bus>-<device>-<function>/temp` (°C)
- `clock_graphics` (MHz, the 3D engine) and `clock_memory` (MHz)
- `power_load` (% of the card's power limit, because Windows reports no watts)
- `fan_rpm`, only where the driver reports a fan (0 is stopped)
- `vram_total` (GB, dedicated)

Only cards whose driver answers (WDDM 2.4 or newer) are listed, and never Microsoft's software adapter. The adapters are
looked for again every 30 s, and the list is logged when it changes. An integrated GPU has that in its name: "AMD
Radeon(TM) Graphics (integrated)" is the Radeon of a Ryzen processor. Intel's UHD, Iris and plain "Intel(R) Graphics"
get it too. Without an NVIDIA card, these readings feed `gpu.temp`, `gpu.clock`, `gpu.power_load` and, with ADL's
`vram_used`, `gpu.vram_load`. A graphics card goes before an integrated GPU, then the one with the most video memory
wins. They rank below NVML and above HWiNFO and LibreHardwareMonitor.

The `AMD ADL` source (Windows, same setting) adds what the GPU counters don't have, for the Radeon RX 5000 and newer. It
only reads, from the PMLog of AMD's ADL (`atiadlxx.dll`, which comes with the driver). The readings have the same key
and name as the GPU counters' readings of that card:

- `adl/pci-<bus>-<device>-<function>/hotspot` (°C). On Navi 31 and 32 it is the graphics die's where the card reports
  only that.
- `vram_temp` (°C) and `mcd_hotspot` (°C, the hottest memory cache die of an RX 7900 or 7800)
- `load` (%) and `mem_ctrl_load` (%, the memory controller)
- `board_power` (W, newer drivers) and `power` (W, the chip's: TGP on RDNA 3)
- `fan` (% of the fan's maximum) and `voltage` (V)
- `vram_used` (GB, from `ADL2_Adapter_DedicatedVRAMUsage_Get`)

Sensors the card marks unsupported are left out, and so are values no GPU reads (a 0 °C temperature, 255 %). The rest
feeds `gpu.hotspot`, `gpu.vram_temp`, `gpu.load`, `gpu.power` (the board's, else the chip's), `gpu.fan` and
`gpu.vram_load`. The values come from the GPU counters' card, else from a graphics card before an integrated GPU. They
rank like the GPU counters, so above HWiNFO and LibreHardwareMonitor. While NVML reads an NVIDIA card they are left out,
so they are never another card's than `gpu.temp`.

With the debug log on, the ADL source writes once what ADL reports for every adapter: index, PCI location, name,
integrated or not, every supported PMLog sensor with its raw value, and VRAM in use. The GPU counters write their raw
values.

From HWiNFO the GPU signals come from the first `GPU [#n]` that isn't an integrated GPU. From LibreHardwareMonitor they
come from an NVIDIA card, then an AMD one, and an integrated GPU last.

NVML adds `encoder_load` and `decoder_load` (%) on every system. Where the card reports a memory temperature, which is
mostly data-centre cards with HBM, it also adds `nvml/<card>/vram_temp`. That feeds `gpu.vram_temp` first.

On Windows, the NVML source also reads what only NVIDIA's NVAPI reports (reads only): `nvml/<card>/hotspot` ("GPU hot
spot", not on RTX 50), `vram_temp` ("GPU memory junction", RTX 30 and older) and `voltage` ("GPU core", V). Through
PawnIO's signed module, which can only read, it adds the `hotspot` of RTX 50 cards. For RTX 30, 40 and 50 cards it adds
`vram_sensor<n>` ("Memory sensor 3") for each memory sensor, and their hottest is `vram_temp` ("GPU memory") where
nothing else gives one. The module's readings need PawnIO and administrator rights. They pause with the CPU temperature
while a rule keeps Candela off the driver for a game. All of these feed `gpu.hotspot` and `gpu.vram_temp` first.

The `ASUS Power Detector+` source (Linux and Windows, setting `sensors.asus_power`, and only while experimental drivers
are on) reads the 12V-2x6 connector of ASUS ROG Astral cards through the card's I²C port, once a second:

- `asus_power/pci-<bus>-<device>-<function>/pin<n>_current` (A), `pin<n>_voltage` (V) and `pin<n>_power` (W) for pins 1
  to 6 in ASUS's numbering
- `power` (the pins' sum, W), `current` (A) and `current_max` (the busiest pin, A)
- `imbalance` (how far the busiest pin is above the average, %)
- `pins_idle`: how many pins carry nothing (below 0.1 A) while the others carry 2 A or more on average
- `input_voltage` (V) and `total_power` (W, as GPU Tweak III counts it)
- `thermal_top`, `thermal_left`, `thermal_right` and `thermal_bottom` (°C, GPU Tweak III's thermal map), every 5 seconds

It only reads the chip, at its one address, and only on cards it recognises by their PCI subsystem ids. It takes turns
with the card's lighting driver on the port and keeps reading while lighting holds still during games. A read that fails
its checks gives no values rather than wrong ones. Its signals are `gpu.pin_current_max` (the busiest pin),
`gpu.pins_idle` and `gpu.connector_power` (the pins' sum), and two default alerts watch the first two (see
[Alerts](alerts.md)).

The `Drives` source (Windows and Linux, setting `sensors.drives`, on by default) reads the PC's drives without a driver
and never writes to one:

- `drive/<model>-<hash>/read` and `write` (MB/s, a million bytes), every second. They come from the system's own
  counters, so the drive isn't asked.
- `temp` (°C) and `temp_limit` (°C, where the drive warns by its own account), Windows only, every 5 seconds. An NVMe
  drive's come from Windows' temperature property, else from its health log.
- `life_used` (%, by the maker's count, may pass 100) and `spare` (%, the spare blocks left), both NVMe only, Windows
  only, every 5 minutes.
- `warning`, Windows only, every 5 minutes: 0, or the bits of what the drive warns of: 1 the spare is low, 2 too hot or
  too cold, 4 unreliable after errors, 8 read-only, 16 its backup power failed, 32 its persistent memory, 256 a SATA
  drive that expects to fail. A SATA drive says only whether it expects to fail, because its other SMART values mean
  something else with each maker.
- `volume/<key>/used` (%) and `free` (GB), every minute: drive letters (`volume/c/used`) on Windows, mounted partitions
  of 1 GB or more on Linux.

`<hash>` is the first 8 hexadecimal digits of the SHA-256 of the drive's name and serial number, so an id stays the same
in another slot. The serial number itself is in no id, name or log. Of two drives of one model the second is named "…
#2".

A hard disk that rests is never woken. Candela asks it only while it works (in the 30 seconds after its last transfer,
which the system counts itself) and in the first 5 minutes after the PC starts. Otherwise the disk keeps its last
values. Removable drives are left out, and a USB drive's temperature and health aren't read. Windows' questions need no
administrator rights by their definition, and one that Windows refuses is left out.

On Linux the kernel's hwmon chips give the temperature (`hwmon/nvme-…/temp1` and `temp1_max`, `hwmon/drivetemp-…`), also
every 5 seconds and for hard disks only while they work. The health would take root, so it isn't read.

The drives feed these signals:

- `disk.temp`: the hottest.
- `disk.temp_load`: how close the closest is to its limit, in percent of it. A drive that names no limit gets 80 °C if
  it is NVMe and 65 °C otherwise.
- `disk.fault`: 1 while a drive warns of anything but its temperature.
- `disk.used`: the fullest volume.
- `disk.read` and `disk.write`: all drives added up.

The `Network` source (Windows and Linux, setting `sensors.network`, on by default) has what each network adapter
receives and sends: `net/<adapter>/down` and `up` (Mbit/s, a million bits), every second, from the system's own
counters. `net.down` and `net.up` are all adapters added up. `<adapter>` is the interface's name on Linux
(`net/ens18/down`) and the adapter's name with a hash of its number on Windows. LibreHardwareMonitor's and HWiNFO's
network adapters come in Mbit/s too, so the numbers on one page can be compared; their drives stay in MB/s.

Only real adapters count, because the traffic of a VPN, a bridge or a virtual machine goes through one of them or stays
in the PC. An adapter that never received or sent anything isn't listed. MAC addresses, IP addresses and network names
are in no id, name or log. A USB adapter that Linux names by its MAC address gets a hash.

`POST /api/sensors/reset` resets every `min`, `max` and `avg` to the current value.

`POST /api/sensors/look-again` starts the sources afresh, as a change of their settings does. A WireView port that
answered nothing three times is left alone until it is plugged in again; its source says so in `sources` (`error`), and
this tries it again. From this PC only (403 otherwise).

## Parts

Each reading's `part` is the part of the PC it belongs to. One part gathers every source that reads the same hardware. A
graphics card's driver readings, its ASUS Power Detector+, a WireView on its cable and its lighting's update rate are
one part (`crates/candela-daemon/src/sensor_parts.rs`). `hardware` and the ids are as before, so nothing that keeps an
id changes.

- `key` stays the same while the hardware does.
- `name` is for people. Parts of one name without a PCI address are numbered ("Generic Memory #2"). Two graphics cards
  of one model never are, because their place tells them apart (see [Graphics cards](#graphics-cards) below).
- `kind` is `processor`, `graphics_card`, `memory`, `cooling`, `fans`, `power`, `board`, `storage`, `network`, `device`,
  `other` or `calculated`.
- `source` is the source's short name: "NVML", "Power Detector+", "WireView", "hwmon", "System", "Device" for what a
  device Candela drives reports, "Candela" for an update rate, and so on.
- `group` is the reading's *source group*, the readings of one source for one piece of hardware: `nvml/pci-1-0-0`,
  `wireview/<serial>`, `hwmon/<chip>`, a device's id, `candela/<device id>` for an update rate, `calc`.

Candela decides the part of each source group by these rules:

- Processor (`cpu`): the system source's CPU readings, the CPU temperature chips (k10temp, coretemp, zenpower...), RAPL,
  PawnIO, and HWiNFO's and LibreHardwareMonitor's CPU.
- Graphics card (`gpu:pci-<bus>-<device>-<function>`): by its PCI place, whichever source reads it (NVML, Windows' GPU
  counters, ADL, ASUS Power Detector+, hwmon's amdgpu and nouveau chips). Two cards are two parts, even of one model. A
  graphics card's lighting joins it by the PCI place in its id, else by its model ("RTX 5090") when only one card has
  that model. HWiNFO's and LibreHardwareMonitor's GPUs join by their model too. `integrated: true` marks the processor's
  GPU.
- A WireView belongs to the only graphics card that isn't integrated. With two or more, it is a part of its own (kind
  `power`) until the user says which card it is on. Candela doesn't guess the card ASUS Power Detector+ reads, because
  that says nothing about which cable the WireView is on.
- When two cards have the same model, a source group joined by its model alone (lighting, HWiNFO, LibreHardwareMonitor)
  is a part of its own until the user chooses.
- Memory (`memory`): the system's memory and swap, the DIMMs' temperature chips and memory lighting.
- Motherboard (`board`): its Super I/O chip (hwmon or PawnIO), ACPI's temperatures and motherboard lighting.
- A device Candela drives (`dev:<device id>`): what it reports and its update rate. Its device kind decides the part's
  kind: a cooler is `cooling`, a fan hub `fans`, a power supply `power`. A USB device's hwmon chip with the same name
  joins it.
- A drive (`drive:<model>-<hash>`, kind `storage`): what Candela reads of it. Its hwmon chip and HWiNFO's and
  LibreHardwareMonitor's readings join it by its name while one drive has that name. The volumes (`volumes`, kind
  `storage`) are one part.
- A network adapter (`net:<adapter>`, kind `network`).
- The calculated sensors (`calculated`).
- Anything else is a part of its own per source group (`src:<group>`).

`parts` lists the parts by kind, with the graphics cards in the user's order. Each part has its `sources`, how many
`readings`, its source groups (`groups`) and the key `figures`.

Each of `groups` has:

- `auto`: the part Candela chooses.
- `chosen`: the user's choice or `null`.
- `part`: where the group is now.
- `movable`: `false` for the calculated sensors.
- `targets`: the parts it may be put in, which are those of its kind. For a graphics card's source these are the other
  cards, but not an integrated GPU for a WireView.
- `pick`: it waits for the user because two or more graphics cards would fit.

`figures` are what an overview shows, by `role`:

- a processor's and a graphics card's `temperature`, `load`, `power`, `clock`
- memory's `load`, `used`, `free`
- cooling's `coolant`, `pump`, `fan`
- a power part's `power`, `current`, `voltage`
- a drive's `temperature`, `read`, `write`
- a network adapter's `down`, `up`

Each figure comes with the history name that keeps that reading: a common name (`gpu.temp`) where it comes from exactly
that reading, else `sensor:<id>`.

A graphics card measured more than once has `power`. The headline comes from the most direct measurement, in this order:
`cable` (a WireView on the 12V-2x6 cable), `connector` (ASUS Power Detector+, the card's 12V-2x6 pins), `board` (the
driver: the whole board with the PCIe slot's share, often estimated). Each other measurement has its difference from the
headline (`delta_w`, `delta_pct`).

The cable and the connector carry the same current (`same: true`), and their gap is the `margin_w`. `too_far` marks a
gap larger than both 5 % of the larger value and 10 W, and `allowed_w` is the gap allowed. No accuracy is stated for
either meter, so this is a plain margin. The board's power is a different quantity. It is shown with its difference but
never marked.

A graphics card also has:

- `pci`: its PCI address ("01:00.0", bus:device.function, as `lspci` writes it). On Linux the domain comes first where
  it isn't 0 ("0001:01:00.0").
- `slot`: the slot's name where the system gives one, left out otherwise.
- `place`: the slot's name ("PCIEX16_1", or "Slot 27" for a number alone), else the address.
- `title`: the name, with the place when there are two or more graphics cards that aren't integrated ("NVIDIA GeForce
  RTX 3090 · PCIEX16_1").

A card the user named has that `name`, and Candela's in `auto_name`. `unplaced: true` marks a part made only of source
groups that wait for the user (`pick`). Pages show "Belongs to" for it and no overview panel.

The slot names come from these places (`crates/candela-daemon/src/gpu_slots.rs`, read once per run):

- The firmware's SMBIOS slot table (type 9): its designation, such as "PCIEX16_1", with the slot's segment, bus and
  device. On Linux that is `/sys/firmware/dmi/tables/DMI`, readable by root only.
- Linux's PCI slots (`/sys/bus/pci/slots/*/address`, named by number).
- Windows' slot number of a device (`DEVPKEY_Device_UINumber`).

The card's own address is tried first, then the bridges above it, the nearest first, because a slot holds the card's
upstream port. Without any, `slot` is left out and the address is the place.

`update_rates` says whether devices' update rates are listed, which Settings › Expert › Rates on Monitor
(`developer.show_update_rates`) decides. When it is off, they are left out of `readings`, `parts` and `sources`, and a
device with nothing else is no part. They stay signals (`sensor:candela/<device id>/update_rate`) for dashboards,
effects, alerts and calculated sensors, and `GET /api/signals` lists them.

`PUT /api/sensors/parts` (this PC only) with `{"group": "wireview/0123456789AB", "part": "gpu:pci-1-0-0"}` puts a source
group in another part. `"part": "own"` puts it in a part of its own, and `"part": null` back where Candela puts it. The
choice is saved in the settings (`sensor_parts`, by group, at most 256). If its part isn't there now, the choice waits
and Candela decides meanwhile. The calculated sensors can't be moved.

Every page sees the same parts, each with the part's `title`. `GET /api/signals` gives each sensor's `part` (name) and
`part_key`, `GET /api/quick/sensors` groups the sensors by part, and `GET /api/history/readings` gives each name's
`part` and the readings it comes from.

### Graphics cards

`graphics_cards` in `GET /api/sensors` has `as_one` (Monitor's overview shows the cards as one panel) and `order` (the
cards' part keys, the first first). `PUT /api/sensors/cards` (this PC only) changes them. Each field may be left out:

```json
{ "card": "gpu:pci-2-0-0", "name": "Bottom card", "order": ["gpu:pci-2-0-0", "gpu:pci-1-0-0"], "as_one": true }
```

- `card` with `name`: the card's name, 1 to 64 characters, without spaces around it or control characters. If `name` is
  `null`, empty or left out, the card gets Candela's name again. A name needs its card, and the card must be there now
  (400 otherwise). The name is kept with the model of the card it was given to (`"rtx 3090"`).
- `order`: part keys, the first first. Cards not listed follow in Candela's order.
- `as_one`: true or false.

Answers `{"ok": true, "graphics_cards": {…}}` with the settings as kept. The setting `graphics_cards` has `names` (by
part key, `{"name": "Bottom card", "model": "rtx 3090"}`), `order` and `as_one`, with at most 32 names and 32 keys in
`order`. Each key is a PCI address (`gpu:pci-<bus>-<device>-<function>`). The whole-setup export carries the setting in
the sensors' part, and an import refuses settings that break these rules. At start, entries that break them are dropped
with a warning in the log.

Cards are kept by their PCI address, so a name stays with the slot. A card moved to another slot comes up with Candela's
name. The old entry stays, does nothing, and is used again if a card of that model goes back. A name is ignored while a
card of another model is at that address, but a name saved without a model never is.

Names and the order apply to Monitor, Home, Performance (`GET /api/gpu`) and the parts' names in `GET /api/signals`.
`gpu.temp` and the other friendly GPU signals stay on the card the drivers list first, whatever the order, so fan curves
and alerts that use them don't move to another card. The card they came from is kept while the service runs: while it is
gone, for example while its driver restarts, they have no value instead of another card's or the processor's own GPU's,
so the fans' lost-sensor speed and the alerts step in. A card that ranks higher and comes later, such as a driver that
loads late, takes over.

In demo mode (`--demo`) the pretend ROG Astral GeForce RTX 5090 OC (PCI 01:00.0) is read three ways: made-up NVML
readings (`nvml/pci-1-0-0/…`), a pretend Power Detector+ (`asus_power/pci-1-0-0/…`) and a pretend WireView
(`wireview/DEMO0WV2/…`). Their power is a few watts apart, as with real measurements. A second card of the same model
sits at 02:00.0, with made-up NVML readings and a load of its own, so the WireView waits for "Belongs to". The pretend
slots are PCIEX16_1 and PCIEX16_2.

## Calculated sensors

Candela works out these values from other signals every second, for fan curves, shared curves, bindings, alerts, the
on-screen display and LCD dashboards. A value can be the coolant minus the room temperature (the usual target for a
water loop), a sensor plus an offset, an average over time, or the highest, lowest or average of several. Each is the
signal `sensor:calc/<id>` and the hardware-monitor reading `calc/<id>` (hardware `Calculated`, kind `temperature` when
its unit is °C). So it shows in `GET /api/sensors`, `GET /api/signals` and the fan curves' sensor list like any sensor.
They are saved in the configuration as `calculated_sensors`.

`GET /api/sensors/calculated`:

```json
{ "sensors": [ { "id": "loop_delta", "name": "Loop delta-T", "kind": "difference",
                 "inputs": ["aio.coolant_temp", "sensor:hwmon/nct6799/temp2"], "offset": 0.0, "window_s": 30.0,
                 "signal": "sensor:calc/loop_delta", "value": 6.2, "unit": "°C", "missing": null, "error": null } ],
  "limits": { "sensors": 32, "inputs": 8, "window_s": [2.0, 600.0], "offset": 1000.0, "name": 64 } }
```

- `kind`: `difference` (the first input minus the second), `offset` (one input plus `offset`), `moving_average` (one
  input's average over the last `window_s` seconds), or `max`, `min` or `average` (of 2 to 8 inputs).
- `inputs`: signal names (1 to 128 characters). Other calculated sensors are allowed, but never in a loop.
- `value` (rounded to 2 decimals) and `unit` (the first input's) are those of the last second. A missing input makes the
  value missing, never a made-up one: `value` is `null` and `missing` names the input. Fan curves that follow it then
  fall back as for a lost sensor, and bindings use their `fallback`.
- An average over time averages the values of its window. It starts again when its input or window changes.
- Temperatures (°C) go through the fan curves' plausibility check first. A reading at or below 0 °C or above 150 °C is
  no reading, and a jump of more than 20 °C counts once it holds for 2 s.
- The fan safety's too-hot check keeps reading the real temperatures. A curve that follows a calculated sensor counts as
  following its inputs.

`POST /api/sensors/calculated` with `{"name": "Loop delta-T", "kind": "difference", "inputs": [...]}` makes one
(`offset` is 0 and `window_s` 30 by default). Its `id` is taken from the name, and the answer is
`{"ok": true, "sensor": {...}}`. `PUT /api/sensors/calculated/{id}` changes one. It keeps its id, so whatever follows it
keeps following. `DELETE` removes it (404 for an unknown id).

Names are 1 to 64 characters and unique. A wrong sensor gets 400 with the reason, such as
`a difference takes two sensors: the first minus the second` or
`Loop delta-T would follow itself through other calculated sensors`. Only the sensor added or changed is checked on its
own; the whole list for its number, names and loops. One that fails its check has its `error` and never blocks another, and a deletion is never refused. These three answer other computers 403.
