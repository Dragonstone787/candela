# The emergency service

If Candela crashes or freezes, nobody runs the fans any more. So there's a second process of the same program,
`candela --guard`, that waits for this to happen and then sets the fans to full speed or gives them back to the
hardware. In the code it's called the guard, and it's in `guard.rs` and the folder `guard/` in
`crates/candela-daemon/src/`.

The service starts the guard after it has claimed the hardware and before it opens any device. While the service is
alive, the guard opens nothing. It gets the service's `--config`, `--no-hid` and `--experimental` and has its own
process group. On Linux it ignores SIGINT, SIGHUP and SIGTERM.

There's no guard with `--demo` (only with the hidden test switch `--guard-on-demo`, for the demo's virtual devices) or
with the hidden `--no-guard`, which you need for a debugger.

## How it notices

The service sends single bytes to the guard's stdin (`guard/link.rs`):

- `b` about once a second, as long as fan control has finished a round in the last 10 s. This byte comes from a thread
  of its own (`guard::follow`), so a guard that doesn't read can't block fan control.
- `s` when the PC goes to sleep.
- `h` when Candela quits and has handed the fans back.

If the pipe closes, the service is gone. If the guard wakes up 60 times in a row without getting a byte, the service is
frozen. That only counts after the first `b` and not after `s` or `h`. The guard counts its own wake-ups and not the
time, because the clock jumps when the PC sleeps. It then ends the frozen service, on Windows with exit code 102, so
that `candelaw` treats it as a crash.

A driver can also ask for a rescue. `candela_drivers::asetek::rescue_wanted` does so for a Corsair cooler from Asetek
that Silicon Labs' library hasn't reached for 30 s while Candela controls its pump or fans. The service then stops
sending `b`, and the guard ends it. One `b` still goes out after an `s` and to a guard that was started again, because
without it the guard would never begin to count.

If the guard itself dies, the service starts it again, up to 5 times an hour. After that the log says how long there
won't be one, and every page shows that the emergency service isn't running (`emergency_service` in `GET /api/status`).
The guard only writes to the service's log when it does something.

## What it knows about the fans

`fan-records.json` next to the settings has an entry for each channel on USB or the network that fan control has taken
over (`guard/records.rs`). The entry is written before the first command to the channel and removed when Candela lets go
of the channel.

Each entry is read for itself. One that this version can't read, because a newer version wrote it, stays in the file as
it is. A file that can't be read at all is never trusted nor overwritten. At the start, after the rescue has had its own
look at it, the service moves it aside as `fan-records.json.bad` and begins a new one. A write that fails is tried
again with the next change, and meanwhile every page says so (`emergency_service` in `GET /api/status`).

An entry says what to do with the channel: `hardware` if the user chose to hand it back when Candela stops, or if the
channel can only be handed back, and `full` for all others. It also says how the driver can rescue the channel
(`rescued_by`, see below). Entries from older versions don't have that, so they count as "not known". The guard leaves
those channels alone, and the entry stays until the service takes the channel over again.

Corsair's COMMANDER CORE family and iCUE LINK hub can only be given back as a whole, when the driver stops them
(`candela_drivers::opening_takes`). Their opening takes every channel, so each one has an entry while the device is
taken, also one that fan control doesn't set (a hub Candela only lights). Such a channel's entry says `hardware`. The
entries stay until that stop has worked, even if a channel was set back to the device's own control before. Until then, the worker's status says that the device is taken (`WorkerStatus::taken`) and
that its fans aren't handed back (`fans_left`).

The motherboard's fan headers (`superio-fans.json`) and the fans of graphics cards have their own records.

## The rescue

The guard, `candela --hand-back-fans` (which `candelaw` calls) and the service at its start all use the same function
(`guard/rescue.rs`). It goes through these steps:

1. Claim the hardware. A service that starts in the meantime waits for up to 2 minutes.
2. Hand back the motherboard's headers and the fans of the graphics cards.
3. Open each device from the records again, pumps first, and call `Device::rescue_fans` for the channels that are
   rescued "by one set".
4. If something didn't work, try again every 2 s for up to 30 s, but don't wait for a device that is gone. A channel
   the opened device no longer lists, such as a fan that was taken out or replaced, leaves the records once a try
   failed and the device still lists its channels without it after 20 s or at the last try. A device that lists no
   channels yet keeps the entry, and so does an error alone.

A device gets up to 40 s, all of them together 90 s, and after 2 minutes the process ends no matter what. If an update
is still on trial on Windows, the guard first waits 15 s, in case the old version comes back and takes over the fans
itself.

A device is left alone with `--no-hid`, if native drivers are off, if its driver is experimental and those are off, if
its module isn't on, or while the maker's program runs its fans. Everything the rescue couldn't do stays in the records
for the next start. The log only says "at full speed" or "handed back" if both the command and the release after it have
worked.

## What a driver has to do

The driver sets `FanChannel::rescued_by` for each channel. There are three values.

"Not known" is the default. The guard doesn't open the device and logs that it was left as it is.

"By one set" means that `set_fan` with `Duty(100)` or `Hardware` works on a device that was only opened and never
started. It may take effect in the call itself, with the `fan_readings` after it, or when the call is repeated every 2 s
because the driver isn't ready yet. The `Release` after it must not undo it, and if the release fails, the rescue has
failed.

You may only use "by one set" if there's a test for it. The test has to open the mock without `start`, call
`rescue_fans` with full speed (and `Hardware` if the channel can be handed back), and compare all the bytes that go out.
If the driver can say "not yet", the test has to ask again like the guard does.

Some devices need more than one command: the HydroShift II by cable, Corsair's Hydro coolers, the older ones from
Asetek, the COMMANDER family, the iCUE LINK hub and NZXT. Their drivers have their own `Device::rescue_fans` with the
same kind of test. `WithParts` passes the call on.

"By itself" means that the device goes back to its own control when Candela stops sending. The device's description has
to say so as a fact and with a time, and the driver quotes that sentence. The guard doesn't open the device and just
removes the entry.

| Driver | Devices | Rescued | Proof |
|---|---|---|---|
| `arctic_fan_controller` | ARCTIC Fan Controller | by one set | `the_emergency_service_rescues_with_one_set` |
| `asetek` | Hydro H80i GT, H100i GTX, H110i GTX, H80i v2, H100i v2, H115i | by one set | `the_emergency_service_rescues_g5_pump_and_fans_with_one_set`. The opening sends only clear to send (`the_rescue_opens_with_clear_to_send_only`). Then come the pump's highest level and after it the full-speed fan curve, both whichever channels were asked for. If either fails for any reason but the cooler gone or in use, the configuration message goes out once per try (every 2 s for up to 30 s) with the LED dark, and then both again (`a_g5_rescue_that_fails_sends_the_configuration_once_and_both_again`). Before the first byte, the cooler must have one of the ten ids and be at its recorded USB place, interface 0 must not be HID, must have the variant's bulk endpoints and be claimed, and the lock must be held. On Windows it's the same through WinUSB. Through Silicon Labs' library, nothing is sent at the opening and the messages go out in one opening of the cooler (`the_rescue_works_on_both_ways`). An opening that fails is tried again with the next try (`a_rescue_whose_opening_fails_on_the_library_way_is_tried_again`) |
| `asetek` | Hydro H100i, H115i, H150i PRO | by one set | `the_emergency_service_rescues_g6_pump_and_fans_with_one_set`. The opening sends only clear to send (`the_rescue_opens_with_clear_to_send_only`). Then the pump is set to 100 %, and after it every fan to 100 %, whichever channels were asked for |
| `asus_ryujin` | Ryujin III pump | by one set | `the_emergency_service_gives_the_pump_back_with_one_set` |
| `asus_ryujin` | Ryujin III pump head fan | not known | can only be handed back to the duty it had before Candela, and a fresh process doesn't know that duty |
| `corsair_commander_core` | COMMANDER CORE, CORE XT, ST | by one set | `the_emergency_service_hands_the_cores_back_with_one_set`. The hand-back after opening afresh counts once it's answered with `00`. The opening may set the LED port types again and sends the start-up speeds first. If the hand-back isn't answered with `00`, full speed on every header follows |
| `corsair_commander_core` | COMMANDER DUO | by one set | `the_emergency_service_hands_the_duo_back_with_one_set`. The opening sends the hand-back, which counts once it's answered with `00`. If it isn't, full speed on both headers follows |
| `corsair_hydro` | Hydro PLATINUM, PLATINUM SE, PRO XT, ELITE (two fan channels; firmware 1.1.0 or later) | by one set | `the_emergency_service_rescues_hy2_fans_and_the_pump_with_one_set` |
| `corsair_hydro` | H150i RGB PRO XT, H150i RGB ELITE (firmware 1.1.0 or later) | by one set | `the_emergency_service_rescues_hy3_fans_and_the_pump_with_one_set` |
| `corsair_hydro` | coolers on firmware older than 1.1.0 | not known | Candela doesn't set their fans |
| `corsair_icue_link` | iCUE LINK hub | by one set | `the_emergency_service_hands_the_hub_back_with_one_set`. The rescue's opening switches the hub to software mode and sends the first speeds, and the LEDs are dark for a second or two. After that only the hand-back goes out, which counts once it's answered with `00` or `03`. A hub that other programs keep reading doesn't fall back by itself |
| `corsair_lighting_node` | Commander Pro, Obsidian 1000D | by one set | `the_emergency_service_rescues_commander_pro_fans_with_one_set` |
| `hyte_nexus` | Nexus Portal NP50, THICC Q60 | by itself | the device drops software control after 5 s without a status request |
| `lianli_aio_lighting` (candela-lcd) | Galahad II LCD, Galahad II Vision | by one set | `the_emergency_service_rescues_both_channels_with_one_set` |
| `lianli_flex_usb` | FLEX receivers on their USB cable | by one set | `the_emergency_service_rescues_the_fans_with_one_set` |
| `lianli_galahad2_trinity` | Galahad II Trinity | by one set | `the_emergency_service_rescues_both_with_one_set` |
| `lianli_h2_aio` (candela-lcd) | HydroShift II LCD Circle and Square on USB | by one set | `the_emergency_service_rescues_pump_and_fans_with_one_set` |
| `lianli_tl_fan` | TL fan controller | by one set | `the_emergency_service_rescues_ports_with_one_set` |
| `lianli_uni_hub` | UNI HUB SL, AL, SL V2, AL V2 | by one set | `the_emergency_service_rescues_ports_with_one_set` |
| `lianli_uni_hub_slinf` | UNI HUB SL-INF | by one set | `the_emergency_service_rescues_ports_with_one_set` |
| `lianli_wireless` | L-Wireless fans, HydroShift II Wireless | by one set | `the_emergency_service_rescues_fans_and_pump_with_one_set` |
| `msi_coreliquid` | MSI Coreliquid S, X, K360 | by one set | `the_emergency_service_hands_everything_back_with_one_set` |
| `nzxt` | Kraken X42/X52/X62/X72 | by one set | `the_emergency_service_rescues_an_a_kraken_with_one_set` |
| `nzxt` | Kraken X53/X63/X73, Z53/Z63/Z73, 2023, 2023 Elite, 2024 Elite, 2024 Plus | by one set | `the_emergency_service_rescues_b_krakens_with_one_set` |
| `nzxt` | Smart Device V1, Grid+ V3 | by one set | `the_emergency_service_rescues_c_controllers_with_one_set` |
| `nzxt` | Smart Device V2, RGB & Fan Controllers, H1 V2 | by one set | `the_emergency_service_rescues_d_and_e_controllers_with_one_set` |
| `nzxt` | Control Hub | by one set | `the_emergency_service_rescues_hub_fans_with_one_set` |
| `razer_fan_controller` | Razer PWM PC Fan Controller | by one set | `the_emergency_service_rescues_a_port_with_one_set` |
| `superio` | MSI boards with an NCT6687D (experimental) | its own record, by the board's fan engine | `the_crash_recovery_hands_back_an_ec_header_and_proves_the_board_first`. If a change was left pending, nothing is written, the record is kept and the user is told: `a_crash_between_request_and_done_leaves_the_request_and_the_record` |
| `thermaltake` | Riing controllers | by one set | `the_emergency_service_rescues_ports_with_one_set` |
| the demo's virtual devices | | by one set | `one_set_rescues_the_demos_fans` |

The MSI boards' NCT6687D is in this table although it has its own record. Its rescue goes through the board's fan engine
(`superio/rescue.rs`), and it's the same from the guard, from `candela --hand-back-fans` and at the service's start.

Corsair's hubs are opened for a rescue the same way as for normal use, which means that the opening takes them over
(software mode, first speeds) before they're handed back. To avoid that, the driver would have to know that it's opening
the hub for a rescue. That would change its protocol code and `DetectOptions`, so we left it as it is.

## When Corsair's hubs lose their entries

This is only about the hubs that are given back as a whole. The service waits up to 5 s for a worker to stop
(`Timing::stop_wait`). Stopping a COMMANDER CORE takes about 3.6 s in the worst case, with 3 tries of up to 1 s each
while another program holds the lock.

- When Candela quits, `hand_back_fans` (3 s) first sets the fans to their exit speeds, and the entries stay. The guard
  gets its "handed back" while they're still there. Then `DeviceManager::stop_all` stops all devices at the same time
  and waits up to 5 s. The entries of those that have stopped by then are removed (`records_after_hand_back`). If a stop
  has failed or is still running when the process ends, the entry stays, and the guard rescues the device as soon as the
  pipe closes (`Act::Rescue`, even after "handed back").
- When a device is paused, its worker stops it, however long that takes. Fan control removes the entries in its next
  round after that. A stop that fails is reported once in the log and in the device's status. The worker tries again
  after 1 s, then after longer and longer pauses up to 30 s. Fan control also sends the exit settings again for the
  channels that are still open, which triggers another try.
- If a device is opened while it's paused, by a scan or because a rule pauses it at the start, it's stopped right away.
  After that it's the same as above. The device is taken again when the pause ends.
- For sleep, the fans get their exit settings, but the device isn't stopped, because it's opened again after waking up.
  The entries stay.
- When Windows shuts down, restarts or signs out, it's like quitting, as long as Windows lets the process run: 1.5 s for
  the exit settings, up to 2 s for the screens, then up to 5 s for the stops. After that the guard is ended. Whatever is
  left is rescued at the next start.
- If the device is turned off or handed to its maker's program, the service waits up to 5 s for the stop. If the stop
  worked, fan control removes the entries in its next round. If the device disappears from the list because its driver
  or module was switched off, the entries stay, because fan control doesn't find out how the device was left. That's the
  same for every driver.
- After a crash or a freeze, the entries are still there, even if it happened between handing back and stopping, and the
  guard rescues the device.

The service never interrupts a driver; it only stops waiting for it. An exit setting or a stop can take longer, for
example on an NZXT Kraken that is waiting for a frame of its screen. The worker's status then doesn't say that the fans
were handed back, the entries stay, and the guard or the next start takes care of them.

## When the guard steps back

If a new service is about to start, the old one ends its guard after handing back the fans, and the new service does the
rescue at its start. That's the case after an update, after a restart with administrator rights, and at the end of the
session, because a new service starts if Windows cancels it.

While Setup or the uninstaller stop Candela and change its files, they hold a mutex called
`Global\Candela.Guard.StandDown` (`app/candela-setup/src/win/procs.rs`). A guard that sees the mutex ends without doing
anything. The service doesn't start a new guard, and `--hand-back-fans` does nothing either. The mutex only counts while
somebody holds it and if it was made by this account, the administrators or the system. Other accounts can look at it
but can't hold it. One exception: when the uninstaller has to end a service by force (another account's, whose token it doesn't
have), it lets go of the mutex, ends that service, waits up to 95 seconds for the guard's rescue, and then holds the
mutex again before it deletes the files (`app/candela-setup/src/stopping.rs`).
