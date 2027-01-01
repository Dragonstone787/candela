# Reconnecting, handing back, sleep and reset

Everything about whether Candela has a device now: opening it again, looking for new ones, letting another program have
it, and what it shows while the PC sleeps.

## Reconnect

`POST /api/devices/{id}/reconnect` and `POST /api/lcds/{id}/reconnect` (from this PC only) close one device or screen
completely and open it afresh. They're for a device that keeps reconnecting or was given up, for one that runs but looks
wrong after sleep or a hub's hiccup, and for a screen whose live pictures stopped. The Devices page offers it in each
device's menu, not for one that stopped answering (that needs a reset), and asks first for a fan controller that runs, as
its fans follow the device's own control for a moment. A look for devices does the same for one in trouble. For the ASUS motherboard panel the
count of tries starts over.

404 for an unknown id; 409 while the device or screen is turned off, handed back or being flashed.

## Looking for devices again

`POST /api/devices/rescan` (this PC only) looks for devices again. It opens what isn't open, retries failed devices and
drops devices that went away and weren't found again. Devices that run and haven't changed keep running. Only devices
that were added, removed, turned off or on, or changed (their device rule, the components they use, the SMBus settings)
are stopped or opened. Paused devices stay paused. The rescan also looks for LCD screens that aren't open yet, and
leaves running ones alone (see [LCD screens](lcd-screens.md)). Returns `{"notes": ["..."], "devices": 9, "lcds": 2}`.

Every rescan asks the OpenRGB servers again, so devices OpenRGB has found since are opened, while that server's running
devices go on. If a device's id changed because another controller now shares its serial number, it is recognised by its
name, location and serial. An OpenRGB device whose `location` contains the HID path of a device a native driver already
opened is skipped with a note, so no device is driven twice. The presence check asks a server again whenever one of its
devices is reconnecting.

While the native drivers are on, the service also reads the USB device lists every 2.5 s, which sends nothing to any
device. On Windows it does so only when what is plugged in changed, because the system opens each HID device for a
moment to ask what it is.

- A running device whose interface is gone counts as unplugged. Its worker hands back what it can and ends, and the
  device shows as `reconnecting`.
- When hardware appears, or a device is due for another try and its hardware is there, the service searches for just
  those and for new LCD screens. Everything that runs is left alone.

A device that was found but couldn't be opened isn't in the list; `GET /api/devices/unopened`, below, has it. While it
stays plugged in, the service tries it again after 10 s, and then after pauses that are three times as long each time,
up to an hour, or up to 2 minutes when fan control sets the device's fans. A rescan tries it at once. There are
exceptions:

- A device that is turned off isn't opened again on its own, and one with a `hand_to` program not while that runs.
- Opening an iCUE LINK hub or a Commander Core takes it from the program that runs it. So these wait while iCUE runs,
  and are tried three times unless fan control sets their fans.
- An LCD screen that couldn't be opened is tried three times too.

A device that fails in other ways is started again in place, after the same growing pause. After 3 failed restarts it is
opened afresh, if it can be found again on its own. When its fresh openings keep ending within a minute, because it
fails or goes away again, Candela waits 30 s and then 60 s before the next one. After 4 in a row it is given up
(`failed`) until a rescan, and its fans keep their exit settings meanwhile. One whose managed fans couldn't be left at
those isn't given up but tried every 2 minutes. Errors are logged at most once per device every 30 s, with a count of
the ones left out.

`GET /api/devices/unopened` lists what is plugged in and has a driver, but couldn't be opened:
`[{"name": "Keychron Q6 HE 8K", "why": "no reply to …", "busy": false}]`. `why` is the driver's reason, in English.
`busy` means another program uses the device, so Candela left it alone and tries again every 15 s. A device that is
turned off, or in the list of devices already, isn't here.

## Hand back

Candela can let go of a device for a while, so the device's own lighting or its maker's app takes over, and take it back
later. That is also how you record what the maker's app sends (see [Device capture](device-capture.md)).

A hand-back isn't saved: it lasts until the device is taken back or the service restarts. The lasting way is to turn the
device off (`PATCH /api/devices/{id}` with `enabled: false`), which is the only saved state for "left to another
program". Handing back with `"always": true` does both: it hands back what goes and turns it off. Taking back a device
that is turned off turns it on again, with what is turned off on its hardware.

- `GET /api/devices/{id}/hand_back` says what handing the device back does, and changes nothing:
  `{"id": "virtual:aio", "kind": "device", "name": "...", "together": [{"id", "name", "kind"}], "fans": [...], "following": [...], "notes": [...], "confirm": false, "handed_back": null}`.
  - `together`: everything Candela has open on the same hardware, which goes with the device. The device itself comes
    first.
    - Every device on the same USB device goes along, such as the fans of one wireless controller or two interfaces of
      one product. This counts only where the USB device is known exactly, not by a stand-in key that two of the same
      model would share.
    - An AIO's lighting goes with its screen (see [LCD screens](lcd-screens.md)), and the memory sticks of one maker on
      one OpenRGB server go together.
    - SMBus devices (each memory stick has an address of its own), other OpenRGB devices and network devices each go
      alone.
    - A Corsair memory kit is one device, so it goes whole. With more than one stick the notes say so, and that each
      stick can be left to another program on its own instead (its `lit_by` option, below).
  - `fans`: what each fan and pump channel of those devices does meanwhile,
    `{"device", "device_name", "channel", "name", "kind", "can_hand_back", "after", "duty", "text"}`. Channels Candela
    doesn't manage are left out, unless they can't be handed back.
    - `after: "hardware"`: goes back to the motherboard's or the device's own control. A channel in "hand back" mode
      that is kept as it is on exit is on its own control already, so it has this too.
    - `after: "duty"`: stays at `duty` %, its exit speed, never below the channel's floor.
    - `after: "last_speed"`: stays at its last speed, which is `duty` when known.
    - `after: "as_is"`: Candela doesn't set its speed now.
    - `text` says the same as a sentence ("Pump on Galahad II LCD: stays at 100 % until you take the device back."). For
      a channel that can't be handed back to anything (`can_hand_back: false`) it adds "Nothing else sets its speed".
    - A graphics card's lighting takes the card's fans with it, matched by the card's PCI address. They go back to the
      card's own control (`after` `hardware`, "Fan 1 on NVIDIA GeForce RTX 4090: goes back to the card's own control
      until you take ROG Astral lighting back.") and follow their settings again once the lighting is taken back. Where
      Candela can't tell which card the lighting is on, a note says that Candela keeps setting the fans.
  - `following`: the managed fans and pumps of other devices whose curves follow a sensor of what goes,
    `{"device", "device_name", "channel", "name", "kind", "after", "duty", "text"}`. `after` is `others` when they
    follow their other sensors, or `fallback` when there's no other sensor and they run at their speed for a lost
    sensor, `duty` %. A sensor handed back raises no `lost` alert meanwhile (see [Alerts](alerts.md)).
  - `notes`: what else to know.
  - `confirm`: a channel would stay at a speed with nothing else changing it, so handing back needs `"confirm": true`.
- `POST /api/devices/{id}/hand_back` (this PC only) hands the device back, with `{"confirm": true, "always": true}`
  (both optional) or no body. It stops everything in `together` exactly as turning it off does: first each fan channel's
  exit setting, then the driver's stop. Then it closes the devices so another program can open them.
  - Returns `{"handed_back": {...}, "together": [...], "fans": [...], "following": [...], "notes": [...]}`, with
    `handed_back` as in the device list. The notes are the plan's. One more names a device that is still letting go
    after the usual wait of a few seconds; it closes as soon as it can.
  - When a confirmation is needed and missing, it answers 409 with the plan above, `"needs_confirm": true` and an
    `error`, and hands nothing back.
  - A device handed back already answers with its hand-back as it is. If a capture or a program had handed it back, it
    becomes the user's (`by` `user`), so neither takes it back.
  - With `"always": true` every device and screen that goes is turned off too (saved: `enabled: false`), so it stays
    with the other program after a restart.
- `POST /api/devices/{id}/take_back` (this PC only) takes the device back, with everything that went with it. It
  rescans, so they are opened and started as if just found.
  - Answers `{"taken_back": [{"id", "name", "kind"}], "notes": [...]}` with the rescan's notes, and a note for each
    lighting program still running that fights over them ("L-Connect is still running: close it first, or both drive the
    device").
  - On a device that is turned off (handed back always, or with `enabled: false`) it first turns the device on again,
    with every device and screen on its hardware that is turned off.
  - A device that can't be opened yet stays listed as `reconnecting` (`retry_in_s` 0) and is opened as soon as it can
    be. `status.state` is `stopping` while its old worker still lets go, whatever that worker says last.
  - 409 when the device is neither handed back nor turned off.
  - A device handed to a program (`by` `app`) and taken back here isn't handed to it again until that program has
    closed.
- `PUT /api/devices/{id}/hand_to` (this PC only) with `{"app": "iCUE", "parts": ["s1f"], "confirm": false}` saves what
  Candela does while that program runs. `app` is one of `hand_to_apps`, or `null` to keep the device. `parts` and
  `confirm` are optional.
  - Without `parts`, the whole device is handed back while the program runs (`by` `app`, `app` its name), as
    `POST .../hand_back` does. It is taken back when the program closes or the choice changes. When the plan says
    `confirm`, the request needs `"confirm": true`, and answers 409 like `POST .../hand_back` without it.
  - With `parts` (a memory kit's sticks, by the prefix of their `{part}_lit_by` option), only those sticks are left to
    the program while it runs. Their `lit_by` is set to `Another program` without saving it, and back to its saved value
    after. The rest of the device stays Candela's.
  - Candela looks every 3 s, and only while some device has such a choice or something is handed to a program. It never
    takes back what the user or a capture handed back, and leaves a device that is turned off as it is.
  - Answers with the device as `GET /api/devices` shows it. 400 for a program not in `hand_to_apps` or a part the device
    doesn't have, 404 for a device that isn't listed.

All of these answer 404 for a device that isn't listed.

While it is handed back, a device stays listed and closed. Rescans, hardware that appears, waking from sleep and profile
changes don't open it, nor any other interface of the same USB device. Its fan channels show `state` `error` with "the
device is handed back" (see [Fan control](fans.md)).

Plugged into another port meanwhile, the device stays handed back there. Candela takes the same model for it (its USB
ids, and its serial number when it has one) when that turns up while the one handed back is missing. A serial-port
device with a serial number is recognised on any port.

Nothing reaches the hardware the maker's app now has. While a device of the wireless controller or the motherboard's fan
headers are handed back, the search for those isn't made at all; a rescan says so for the fan headers. The bus of an
SMBus device handed back (a graphics card's I2C port, the memory's SMBus) is left alone.

## While the PC sleeps or is off

Each device can show something of the user's choosing while the PC sleeps, hibernates or is off. The choice is
`sleep.look` in its view, one of

- `{"look": "keep"}`: as it is, the default. The last colours stay while the PC sleeps, and when the session ends the
  device is handed back as usual (its driver's `stop`);
- `{"look": "off"}`: lights off;
- `{"look": "dim", "level": 20}`: the last colours at `level` percent (1 to 100) of the scene's brightness. If the
  lighting is already dimmed for a screen that is off or a locked PC (see [Idle lighting, sleep and signing
  out](system.md#idle-lighting-sleep-and-signing-out)), the darker of the two counts;
- `{"look": "effect", "effect": "rainbow"}`: one of the device's own effects, by
  `id`.

`sleep.choices` says what the device offers:

- `off_and_dim`: off and dimmed are frames it holds without the host.
- `effects`: its own effects, with `id`, `label` and `stored` (the effect lives in the device's flash memory). Left out
  when there are none.
- `note`: a text shown with the choices, when there is one. It says how long they hold, or why there are none.

A device may offer nothing but `keep`. Corsair's controllers go back to lighting of their own without the host, and on
Lian Li's Galahad II any command may be written to its flash.

On Windows the look goes out just before the PC sleeps or hibernates (`PBT_APMSUSPEND`), after the managed fans got
their exit settings. The service also asks for these notices with `RegisterSuspendResumeNotification`, since a PC with
Modern Standby sends them only to programs that ask; each sleep and each wake is taken once. Both share one deadline of 1.5 s, inside the 2 s Windows allows, and a device that isn't done by
then is skipped. When the session ends (signing out, restarting, shutting down: `WM_ENDSESSION`), the look goes out
after the fans too, within 1 s at most. Those devices are not handed back afterwards, so they keep it. When the PC
wakes, every device starts afresh.

When Windows wakes the PC by itself (`PBT_APMRESUMEAUTOMATIC` without `PBT_APMRESUMESUSPEND`, for a timer or an
update) while the display is off, a device that shows a look and has no fans or pumps keeps it. It wakes when the
display turns on, the PC is unlocked or Windows says a person woke it. If Windows never told the display's state, it
wakes after one minute. Devices with fans or pumps, LCD screens, alerts and connections start at once as always.

Effects are played from the device's working memory and written nowhere. A `stored` effect is written into the device
once, when it is chosen, and only switched to before a sleep. No driver has one yet.

`PUT /api/devices/{id}/sleep` (this PC only) with one of the looks above saves it in the device's settings and returns
the updated device. Choosing a `stored` effect that wasn't chosen already writes it into the device first. 400 when the
device doesn't offer the look or `level` is out of range, 404 for an unknown device, 502 when the device can't store the
effect because it is off or failed (nothing changes).

## USB power saving of a Corsair hub

`POST /api/devices/{id}/usb-power-saving` with `{"off": true}` (from this PC only, Windows) turns USB power saving off
for a device whose `usb_power_saving` isn't `null`. Candela does this as Corsair's own service does. In each instance of
the hub's USB id under `HKLM\SYSTEM\CurrentControlSet\Enum\USB\VID_1B1C&PID_0C0B` (or the hub's other id), it changes
four values in `Device Parameters`: `DeviceSelectiveSuspended`, `EnhancedPowerManagementEnabled`,
`SelectiveSuspendEnabled` and `AllowIdleIrpInD3`. A REG_DWORD above 0 becomes 0, a REG_BINARY is deleted and written
again as REG_DWORD 0, and a missing value is left alone. Power saving counts as on when any of them is on in any
instance: a REG_DWORD above 0, or a REG_BINARY with a byte that isn't 0.

This needs administrator rights. A service without them runs `candela.exe --usb-power-saving-off 1b1c:0c0b` with them,
and Windows asks first.

Answers `{"on": false, "restart_needed": true}`, because Windows applies the values when the hub starts again: unplugged
and plugged in, or the PC restarted. The state in each device's view is read when the device is opened and after this
change, not on every request.

400 without `"off": true`; 404 for an unknown device; 409 for a device it doesn't apply to, and on other systems; 403
when the prompt for administrator rights was declined; 502 when Windows refused the change or kept it on.

## Reset of a hung Corsair hub

A Lighting Node Pro whose `status.health` is `not_answering` only comes back when its USB connection starts again. On
Windows, with administrator rights, Candela does that by itself:

1. A moment after the hang it has the USB hub cycle the port of this one device. When that is refused, or didn't help
   the last time, it removes this one device from Windows' device tree and sets it up again.
2. Then it opens the device again.

It does this at most 3 times an hour, then it leaves the hub as described under `not_answering`. It does nothing when it
can't be sure of the port. `status.error` says what is going on, and once the hub works again `status.last_error` says
`"stopped answering at 18:44, USB port reset, works again"`. Commander Pros are never reset, because fans hang on them.

`POST /api/devices/{id}/usb-reset` (from this PC only, no body) does the same now, for a device whose `usb_reset` isn't
`null` and whose health is `not_answering`. A service without administrator rights runs
`candela.exe --usb-reset <instance id>` with them, and Windows asks first. Answers `{"reset": true}` once it is done.
404 for an unknown device; 409 for one it doesn't apply to, on other systems, and while it isn't hung or is being reset
already; 403 when the prompt was declined; 502 when it couldn't be reset.
