# Device capture

The Device capture module records what a maker's app sends to a device while the user changes its settings one labelled
step at a time. It then lists which bytes each step changed, for adding the device to Candela. On Windows it uses the
system's own USB tracing (Event Tracing for Windows), which needs administrator rights but nothing to install. On Linux
it uses usbmon. Keyboard and mouse input is left out, and on a device with a keyboard what comes in on the maker's channel
keeps only its length unless the start asks to keep it (`keep_keyboard_answers`).

- It works while the module `capture` is installed (the setting `modules`, changed on the Modules page). Until then
  every route but the status answers 404 `{"error": "the Device capture module is off (Modules page)"}`, and removing
  the module stops a running capture.
- Every route is this PC's only (captures may hold private data).
- Listing devices opens none. A capture starts Windows' USB tracing or opens
  usbmon's capture devices only while it runs; nothing runs between captures. With
  `--no-hid` nothing is looked at.
- On Windows the tracing covers devices on USB 3 (xHCI) controllers, including USB 2 devices plugged into them. It keeps
  the first 4 KB of each transfer, and a capture notes how many were longer. `candela probe capture` checks the tracing
  on a PC.
- Every other device's transfers are dropped as they arrive, before their data is read: Windows' handle says whose they
  are. They are only counted (`dropped.other_devices`).
- A capture made with Windows' tracing also keeps a summary of it (`etw`, below), so one whose transfers came without
  their data says why.
- Captures are kept as `<id>.candela-capture.json` in `captures/` next to the configuration file
  (`%APPDATA%\candela\captures` on Windows, `~/.config/candela/captures` on Linux).
- A capture keeps at most 250 000 packets or 32 MB of data (the rest is only
  counted, and `full` is `true`) and stops itself after an hour.

## The privacy filter

The filter is always on. Only the devices picked are kept, and of those it drops:

- the input of keyboards and mice, and also of digitizers and other pointers;
- everything of audio, video, image, printer, storage, smart-card, health and Bluetooth interfaces;
- isochronous data;
- the input of a device whose descriptors aren't known.

What was dropped is counted (`dropped`: `other_devices`, `input_reports`, `unknown_input`, `media`, `over_limit`).

A keyboard's or mouse's own channel of its maker (a vendor interface, vendor-defined HID reports) is kept, because
settings travel there. A few keyboards send key state there too.

Serial numbers are never stored. The reply to the request for the serial number's string is kept with its characters set
to zero. When the device descriptor isn't known, this goes for all strings but the language list. An input report read
over control (`GET_REPORT` of type Input) is also kept zeroed where the report itself would be dropped, and counted with
the dropped ones.

## Asking

`GET /api/capture/status`:

```json
{ "installed": true,
  "backend": { "platform": "windows", "method": "etw", "ready": false, "installed": true,
               "restart_needed": false, "rights": false, "interfaces": [],
               "problem": "Windows lets only administrators trace USB devices: restart Candela with administrator rights to capture.",
               "links": [] },
  "running": { "id": "20261210-153012-4f2a", "devices": ["UNI HUB SL-INF"], "running": true,
               "live": { "id": "20261210-153012-4f2a", "elapsed_us": 61234000, "packets": 312, "bytes": 19968,
                         "dropped": { "other_devices": 4120, "input_reports": 0, "unknown_input": 0,
                                      "media": 0, "over_limit": 0 },
                         "step_packets": 12, "steps": 3, "step": "fan 1 → 50 %", "full": false },
               "handed_back": [ { "id": "lianli_uni_hub_slinf:0cf2:a102:…", "name": "UNI HUB SL-INF",
                                  "kind": "device" } ],
               "take_back": true },
  "last": { "id": "20261210-150101-9c1d", "error": null, "by_itself": false, "taken_back": null,
            "notes": null, "taking_back": false },
  "folder": "C:\\Users\\me\\AppData\\Roaming\\candela\\captures" }
```

- `running`: the capture that runs now, or `null`.
  - `handed_back`: Candela's devices and screens handed back for the capture (see below).
  - `take_back`: whether Candela takes them back when the capture ends ("Take it back after the capture"; `POST
    /api/capture/take_back_after` changes it).
- `last`: the capture that ended last, `null` until one has ended in this run.
  - `by_itself`: it ended without a stop, because its hour was over or its source went away.
  - `taken_back` (`[{"id", "name", "kind"}]`) and `notes`: what Candela took back of what was handed back for the
    capture, `null` while nothing was. `taking_back` is `true` while it still does.
- `backend.method`: `"etw"` (Windows' USB tracing), `"usbmon"` or `null` (other systems, or `--no-hid`: `problem` then
  says so).
- `backend.problem`: what is missing. On Windows that is only administrator rights (`rights`; `POST /api/admin` restarts
  Candela with them), on Linux the usbmon module (`sudo modprobe usbmon`) or root.
- `backend.installed` is always `true` on Windows, and `restart_needed` always `false`. Both are left from USBPcap,
  which Candela no longer uses.

`GET /api/capture/devices` lists the connected USB devices (hubs left out), from
the system's device lists only:

```json
{ "devices": [ { "id": "0cf2:a102@001-4.2", "vid": "0cf2", "pid": "a102", "name": "UNI HUB SL-INF",
                 "vendor": "Lian Li", "product": "UNI HUB", "manufacturer": "Lian Li", "known": true,
                 "driver": "lianli_uni_hub_slinf", "location": "4.2", "bus": "001", "address": 5,
                 "speed": "full",
                 "interfaces": [ { "number": 1, "class": 3, "class_name": "HID", "subclass": 0, "protocol": 0,
                                   "collections": [ { "page": "ff00", "usage": "0001", "name": "vendor FF00" } ] } ],
                 "usage_pages": ["ff00"], "private_input": false, "keyboard": false,
                 "candela": [ { "id": "lianli_uni_hub_slinf:0cf2:a102:…", "name": "UNI HUB SL-INF",
                                "kind": "device", "handed_back": false, "by": null, "off": false } ],
                 "candela_uses": true, "handed_back": false } ],
  "problem": null }
```

- `known`: Candela has a driver for the device (`driver`, named from the drivers' lists).
- `private_input`: a keyboard or mouse (`true`), not (`false`) or unknown (`null`).
- `keyboard`: it has a keyboard or keypad interface, so what comes in on its maker's channel keeps only its length
  unless the start keeps it.
- `candela`: Candela's devices and screens on this USB device, found by their USB ids. While two of the same model are
  connected, chosen for the capture or not, they are told apart by their bus and ports too (a HID device on Windows by
  its instance id). One whose place Candela can't tell is listed for each of them.
  - `handed_back` and `by` (`user` or `capture`): see [Hand back](device-connection.md#hand-back).
  - `off`: turned off in the settings, or a screen built into a device turned off.
- `candela_uses`: one of them is on and not handed back, so Candela drives the device now. Hand it back while the
  maker's app is in charge.
- `handed_back`: Candela handed back what it had on the device.
- On failure, or with `--no-hid`, `devices` is empty and `problem` says why.

## Handing devices over, and capturing

- `POST /api/capture/hand_back` with `{"devices": ["0cf2:a102@001-4.2"]}` hands back what Candela drives on those USB
  devices, each with what goes with it (as `POST /api/devices/{id}/hand_back` does). It does so for the running capture
  when that captures one of those devices, else for the next one. That capture takes them back when it ends.
  - Answers `{"handed_back": [{"id", "name", "kind"}], "fans": [...], "following": [...], "notes": [...]}`.
  - When a fan channel would stay at a speed with nothing else to change it, it hands nothing back and answers 409 with
    the plan of all of them (`together`, `fans`, `following`, `notes`, `confirm`), `"needs_confirm": true` and an
    `error`. Send `"confirm": true` once the user has agreed.
- `POST /api/capture/take_back` with `{"devices": [...]}` takes back what was
  handed back on those USB devices (by anyone), with what went with it, and
  answers `{"taken_back": [...], "notes": [...]}`.
- `POST /api/capture/start` with
  `{"devices": ["0cf2:a102@001-4.2"], "note": "L-Connect 3.1", "hand_back": true, "take_back": true}` starts a capture
  and answers `{"running": {…}, "following": [...], "notes": [...]}`, with `running` as in the status.
  - With `hand_back`, it first hands back what Candela drives on those devices, as above. When a fan needs the user's
    `"confirm": true`, it answers 409 with the plan of all of them and nothing starts. `following` and `notes` are those
    of what it handed back.
  - `running.handed_back` has what it handed back and what was handed back for a capture before. `take_back` (default
    `true`) is `running.take_back`.
  - `keep_keyboard_answers` (default `false`, "Keep the keyboard's answers") keeps what a device with a keyboard
    interface sends on its maker's channel as it came. Without it those transfers and input reports read over control
    are kept with their bytes set to zero, counted in `dropped.input_reports`. Keys pressed while it records can be in
    what is kept.
  - 400 for no devices or more than 16, or with the backend's reason. That may be
    `Windows lets only administrators trace USB devices: …`, or that Windows' tracing doesn't see the device, which
    happens on an old USB 2-only controller. What the start handed back is then taken back unless `take_back` is
    `false`. What was handed back before it stays.
  - 404 for an id that isn't in the device list (list them again). 409 while a capture runs; a second start waits for
    one that is starting.
- The saved capture's notes say who drove the devices while it ran, as Candela checks every second:
  - "Handed back by Candela for this capture, so only the maker's app drove it: …" for what stayed handed back all
    along;
  - "Candela drove this for part of the capture, so some packets may be its own: …" for what was handed back or taken
    back meanwhile;
  - "Candela drove this during the capture too, so some packets may be its own: …" for what it drove all along.
- `POST /api/capture/take_back_after` with `{"take_back": false}` sets
  `running.take_back` while a capture runs, and answers `{"running": {…}}`; 409
  while none runs.
- `POST /api/capture/step` with `{"label": "fan 1 → 50 %"}` starts a step and ends the one before; `{"end": true}` ends
  the open step. A step lasts until the next one, its end or the stop. Answers `{"step": 0, "running": {…}}`, where
  `step` is `null` after an end. Labels are cut to 200 characters, and a capture has at most 1000 steps. 400 for an
  empty label, 409 while nothing runs.
- `POST /api/capture/stop` saves the capture and answers `{"session": Summary, "taken_back": [{"id", "name", "kind"}],
  "notes": [...]}`.
  - It takes back what was handed back for the capture (`running.handed_back`). With the body `{"take_back": false}`
    that stays handed back until it is taken back by `POST /api/capture/take_back` or on the Devices page.
  - After a capture that ended by itself, a stop answers for that one, once, as if it had stopped it. What was taken
    back already is in `taken_back`. 409 when no capture runs and none ended by itself since.
  - However a capture ends (stopped, by itself, the module removed, or a start that failed), Candela takes back what was
    handed back for it while `running.take_back` is `true`, and only that. What the user handed back themselves (`by`
    `user`) stays handed back, also what they handed back again during the capture.

  A summary:

  ```json
  { "id": "20261210-153012-4f2a", "created": "2026-12-10T15:30:12Z", "duration_us": 61234000,
    "source": "etw", "platform": "windows", "note": "L-Connect 3.1",
    "devices": [ { "name": "UNI HUB SL-INF", "vendor": "Lian Li", "vid": "0cf2", "pid": "a102" } ],
    "steps": 3, "packets": 312, "dropped": { "…": 0 }, "dropped_total": 4120, "size": 48211,
    "data_problem": "None of the 3,012 transfers that moved data came with it: Windows' USB tracing logged each transfer but not its bytes. Events that came: 21 (control transfer done) ×1,414, 27 (bulk/interrupt transfer done) ×1,598. To see why, run `candela probe capture` …" }
  ```

  `source`: `etw` (Windows' USB tracing), `usbmon`, `candela` (Candela's own
  recorder), `import`, or `usbpcap` (captures made with USBPcap by older
  versions).

  `data_problem` is there only when transfers that moved data came without it. A capture with an `etw` summary is judged
  by that, whether all or some of them came without data, and the text names the events that came. Any other capture
  gets it when none of its packets holds data although their kind or setup packet says data moved.
- `GET /api/capture/sessions` returns `{"sessions": [Summary, …], "notes": ["<file>:
  why it couldn't be read"]}`, newest first.
- `GET /api/capture/sessions/{id}?from=0&limit=200` returns the session:
  - `session`: its summary.
  - `capture`: the capture without its packets. That is the devices with their interfaces, endpoints, collections and
    descriptors, the steps with `start_us` and `end_us`, `dropped`, notes, and `etw` for a capture made with Windows'
    USB tracing.
  - `changes` and `changes_text`: what each step changed.
  - `packets`: with `limit` (at most 5000), a page of the packets (`packets_from`, `packets_total`).
  - `send`: a GitHub issue for the capture, filled in, and the names of the exported files.

  ```json
  { "changes": [ { "step": 0, "label": "fan 1 → 50 %", "commands": 4, "unchanged": 3,
                   "changes": [ { "dev": 0, "channel": "feature report E0", "len": 4, "prefix": "e02000",
                                  "new": false, "count": 1, "before": "e020001e", "after": "e0200032",
                                  "bytes": [ { "from": 3, "to": 3, "before": "1E", "after": "32", "values": 2,
                                               "hint": "30 → 50", "label_match": 50 } ],
                                  "text": "feature report E0, byte 3: 1E → 32 (30 → 50, as in the label)" } ],
                   "volatile": ["endpoint 2 OUT: byte 1 (counting up) changes in nearly every command"] } ],
    "changes_text": "1. fan 1 → 50 %\n   feature report E0, byte 3: 1E → 32 (30 → 50, as in the label)\n…",
    "packets": [ { "t_us": 1234567, "dev": 0, "type": "control", "ep": 0, "dir": "out",
                   "setup": "2109e00300000400", "report": "feature", "report_id": 224,
                   "data": "e0200032", "step": 0 } ],
    "packets_from": 0, "packets_total": 312,
    "send": { "url": "https://github.com/<updates.repo>/issues/new?labels=device-capture&title=…&body=…",
              "title": "Device capture: UNI HUB SL-INF (0cf2:a102)", "body": "…",
              "files": ["<id>.candela-capture.json", "<id>.pcapng"] } }
  ```

  Per step, `changes` lists the commands that changed and how, and `volatile` the bytes that change in nearly every
  command (counters). `label_match` means the new value is a number in the step's label. A capture without steps (an
  import) has one entry, `{"step": null, "label": "Whole capture"}`. Byte offsets count from the report id, as in
  hidapi's buffers.

  `send.url` opens a GitHub issue in `updates.repo` with the summary and the change list filled in, and for Windows'
  tracing its keywords and `data_problem`. The exported file is attached to it by hand.

  `capture.etw` says how Windows' USB tracing went. It holds counts only, and other devices' events are counted per
  kind, without their size:

  ```json
  { "providers": [ { "name": "Microsoft-Windows-USB-UCX", "keywords_first": "0x8001", "keywords": "0x8181",
                     "keyword_names": ["Default", "PartialDataBusTrace", "FullDataBusTrace", "Rundown"] },
                   { "name": "Microsoft-Windows-USB-USBHUB3", "keywords_first": "0x8001", "keywords": "0x8001",
                     "keyword_names": ["Default", "Rundown"] } ],
    "events": [ { "provider": "Microsoft-Windows-USB-UCX", "id": 29, "version": 1,
                  "what": "bulk/interrupt transfer done, with data", "count": 1820, "other_devices": 222,
                  "min_bytes": 176, "max_bytes": 236, "with_data": 1598, "without_data": 0,
                  "layout": "tdh", "builtin_fallback": 0, "unreadable": 0, "data_unread": 0 } ],
    "transfers": 3012, "with_data": 3012, "without_data": 0, "data_bytes": 96384, "mdl_only": 0,
    "cut": 0, "merged": 1598, "unnamed_endpoint": 0, "unreadable": 0, "builtin_fallback": 0,
    "data_unread": 0,
    "layouts": [ { "provider": "Microsoft-Windows-USB-UCX", "id": 29, "version": 1,
                   "fields": "fid_UcxController pointer, …, fid_URB_TransferData uint8[fid_URB_TransferDataLength]" } ],
    "events_lost": 0, "buffers_lost": 0, "notes": [] }
  ```

  - `keywords_first`: the keywords while the selected devices were looked for. `keywords`: those while capturing, with
    their names.
  - `events`: one entry per kind of event (`provider`, `id`, `version`; `what` in words).
    - `count`: how many came. `other_devices` of them were only counted, and `min_bytes` and `max_bytes` are the payload
      sizes of the rest.
    - `with_data` and `without_data`: the completions that moved data, with it and without it.
    - `layout`: where the event's layout came from: `tdh` (Windows' own), `builtin` or `none`.
    - `builtin_fallback`: how often the built-in layout had to read the event because Windows' didn't fit.
    - `data_unread`: how many said Windows logged their data although no layout could read it. Then Candela's
      description of the event is wrong, not Windows' logging.
  - The totals: `transfers` is the selected devices' completed transfers.
    - `with_data` and `without_data` are those of them that moved data. `mdl_only` is how many of the latter had a
      buffer that was an MDL only.
    - `data_bytes`, and `cut` for transfers longer than the 4 KB Windows logs.
    - `merged`: a completion Windows logged as two or three events, kept once.
    - `unnamed_endpoint`, `unreadable`, `builtin_fallback` and `data_unread`.
  - `layouts`: Windows' own description of the events that carry data (field names and types only).
  - `events_lost` and `buffers_lost`: the events and buffers Windows dropped.
  - `notes`: the tracing's notes. Those about the transfers without data are here too; the capture's own `notes` leave
    them to `data_problem`.
- `GET /api/capture/sessions/{id}/export?format=json|pcapng|replay&device=0` downloads the capture
  (`Content-Disposition: attachment`). 400 for an unknown format or device.
  - `json`: `<id>.candela-capture.json` (`application/json`).
  - `pcapng`: `<id>.pcapng` (`application/x-pcapng`) for Wireshark, with USBPcap's link type. The descriptors are put in
    as USBPcapCMD does, and the step labels are packet comments.
  - `replay`: `<id>-device<N>.jsonl` (`application/x-ndjson`), a replay trace of device N; see
    `crates/candela-drivers/tests/README.md`.
- `DELETE /api/capture/sessions/{id}` answers `{"ok": true}`; 404 for an unknown
  capture.
- `POST /api/capture/import?devices=1:5,1:7&note=…` imports a file sent as the body: pcap, pcapng or a
  `.candela-capture.json`, up to 128 MB.
  - A pcap or pcapng file without `devices` is only surveyed, and nothing is kept:
    `{"format": "pcapng", "linktypes": [249], "events": 16, "skipped": 0, "devices": [{"key": "1:5", "bus": 1, "address": 5, "vid": "0cf2", "pid": "a102", "transfers": 8, "private_input": false, "interfaces": ["HID"], "name": "UNI HUB SL-INF", "vendor": "Lian Li"}]}`.
    `vid`, `pid` and `name` are `null` when the file lacks the device's descriptors. A file naming more than 1024
    devices lists the first 1024, as no real capture has that many.
  - With `devices`, those are imported through the privacy filter and saved: `{"session": Summary}`.
  - A capture file is saved as it is, with a new id if its id is taken.
  - 400 for a file that is none of these, a link type other than USB (USBPcap 249, usbmon 189 or 220), or an unknown
    device key.
