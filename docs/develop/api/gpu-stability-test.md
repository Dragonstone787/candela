# GPU stability test

The GPU stability test module (`gpu_stability`, a tool) runs game-like work on a graphics card and checks every result.
Clocks and voltages that aren't stable then show up as wrong results (or as a crash) before a game finds them. While
installed, it also watches the system's logs for the graphics driver failing, and keeps the card's last seconds and the
game that ran.

- **The test writes nothing to a card**: no clock, voltage, power limit or fan, no driver setting, no reset. It only
  runs its own work (Vulkan compute, loaded at run time) and reads the card's sensors, as Candela always does. The
  [automatic tuning](gpu-automatic-tuning.md) is the module's one part that writes, and it does so through one guard. A
  test in the service (`nothing_here_changes_a_card`) and one in the crate (`nothing_in_the_crate_writes_to_a_card`)
  fail on any call that could change a card.
- It works while the module `gpu_stability` is installed (the setting `modules`, changed on the Modules page). Until
  then every route but the status answers 404 `{"error": "the GPU stability test module is off (Modules page)"}`.
  Removing the module stops a running test and the crash watcher.
- Every route is this PC's only (403 from another computer, even paired).
- The work runs in a process of its own, `candela gpu-test-worker`. The service starts it and talks JSON lines with it,
  so a driver crash takes down the worker and not the service.
- Before each step the run is written to disk. A run found open at the next start (the PC or the service crashed during
  it) counts its running step as unstable.
- A run stops by itself:
  - when the card gets too hot: NVIDIA 87 °C on the GPU, 100 °C at its hot spot or on its memory; AMD 90, 105 and 100
    °C; others 90, 100 and 100 °C. The memory of RTX 50 cards has a lower limit (`limits`, below);
  - when the card isn't the one it started on;
  - when the worker stops answering for 8 s;
  - on the first wrong result. That step fails, and the rest don't run.
- Where the pins of the 12 V plug are read (ASUS Power Detector+, WireView Pro II), a run also stops when a pin carries
  more than its rated 9.5 A for 5 s. It stops at once above 12.5 A, or when a pin carries nothing while the others carry
  current.
  - The step and the run then have no verdict, and the run has `why` (below).
  - A start is refused (409, "Not started: …") while a pin is above its rating, or carries nothing while the others do.
  - Without a reading nothing stops, unless the last one was above the rating: the run then stops when the 5 s are up.
- After a run the card idles for 20 s, still being read, before the run ends.
- Runs and crash records are kept as JSON in `gpu-test/runs/` and `gpu-test/crashes/` next to the configuration file
  (`folder` in the status).
- `--demo` keeps them in memory, lists three demo cards and runs a simulated load (no worker, no Vulkan). It has one
  wrong result on purpose in the Quick preset's second step, and a demo crash record.

## Asking

`GET /api/gpu-test`:

```js
{ "installed": true, "demo": false,
  "writes_nothing": "The test runs its own work on the card and reads the card's sensors. It changes nothing on the card: …",
  "cards": [ { "id": "nvml:GPU-0a1b2c3d-1111-2222-3333-444455556666", "name": "NVIDIA GeForce RTX 3090", "vendor": "nvidia",
               "testable": true, "why_not": null, "device": "NVIDIA GeForce RTX 3090", "matched": "by its UUID",
               "voltage": false, "running": false,
               "limits": { "core_c": 87.0, "hotspot_c": 100.0, "memory_c": 100.0 },
               "reading": { "at_ms": 1797502272123, "clock_mhz": 210.0, "mem_clock_mhz": 405.0, "voltage_mv": null,
                            "power_w": 18.4, "temp_c": 41.0, "hotspot_c": null, "mem_temp_c": null, "load_pct": 0.0 } } ],
  "vulkan": { "available": true, "problem": null },
  "presets": [ { "id": "quick", "name": "Quick", "seconds": 311,
                 "steps": [ { "kind": "warm_up", "name": "Warm-up", "seconds": 20 }, … ] },
               { "id": "thorough", "name": "Thorough", "seconds": 2070, "steps": [ … ] } ],
  "steps": [ { "kind": "frames_60", "name": "Game at 60 fps", "about": "One frame of work every 16.7 ms, …",
               "seconds": 60, "min_seconds": 5, "max_seconds": 900, "work": "compute", "work_name": "Compute" }, … ],
  "live": null,
  "watcher": { "on": true, "reading": true,
               "sources": [ { "source": "kernel_log", "name": "Kernel log", "reading": false,
                              "problem": "the kernel log is restricted to administrators on this system (kernel.dmesg_restrict)" },
                            { "source": "journal", "name": "Kernel messages in the system journal", "reading": true },
                            { "source": "nvml_xid", "name": "NVIDIA driver error events", "reading": true },
                            { "source": "uevent", "name": "Graphics device events", "reading": true } ] },
  "folder": "/home/me/.config/candela/gpu-test" }
```

- `cards`: the graphics cards Candela reads (the GPU readings' cards).
  - `testable`: a card can be tested only when exactly one Vulkan device is that card for sure: by its UUID (NVIDIA),
    its PCI address or its adapter LUID (Windows), as `matched` says. The test never guesses which device is which.
    Otherwise `why_not` says why, and the card isn't tested.
  - `voltage`: whether the card's core voltage is read. Without it the coverage is by clock alone.
- `vulkan.available` is `false`, with `problem`, when no Vulkan loader or device could be listed. It is `null` while the
  module isn't installed.
- `steps`: what one step can be. `kind` is one of:
  - `warm_up`, `frames_60`, `frames_144`, `frames_240`, `medium`, `spikes`, `ramp`, `burst_after_idle`, `loading` and
    `heavy`;
  - `power`: full power, the load that takes the card to its power limit. `warm_up` and `heat_soak` run it too. The run
    first tries five mixes of it and keeps the one that draws the most. Of those within 2 % of that power it takes the
    one with the highest clock. Its `notes` say which;
  - `memory` and `cold_start`;
  - the rendered steps `scene_60`, `scene_144`, `scene_240`, `scene_spikes` and `scene_full`. They have the same
    patterns as the compute ones, but each unit of work is an offscreen frame of textured, depth-tested and blended
    triangles, checked bit for bit against a picture taken at stock;
  - `ray_trace`: frames traced with ray queries, checked the same way;
  - `heat_soak`: full power until the temperature stops rising (less than 1 °C over 60 s), for at least 90 s.
- `work` says which load a step runs: `compute`, `scene` (`work_name` "Rendering") or `rays` ("Ray tracing"). The steps
  of the presets have it too. On a card that can't run a rendered or traced load, or whose pictures don't repeat at
  stock, those steps run the compute load with the same pattern, and the step's `note` says so.
- `watcher.sources`: what the crash watcher reads. A source it can't read has `reading: false`, a `problem` and, where
  the user can allow it, `how_to_allow`. Candela never changes a system setting to read a log. `source` is one of:
  - `kernel_log` (`/dev/kmsg`);
  - `journal` (`journalctl -k`);
  - `nvml_xid` (NVIDIA's driver error events);
  - `uevent` (the kernel's device events);
  - `windows_system` and `windows_application` (Windows' System and Application event logs).

## Starting and stopping

`POST /api/gpu-test/start` starts a run with `{"card": "<id>", "preset": "quick"}` (or `"thorough"`). For a single step,
send `{"card": "<id>", "step": "frames_144", "seconds": 60}`, with `seconds` from the step's `min_seconds` to its
`max_seconds`. The answer is `{"live": …}` (below).

- 400, with the reason: the card can't be tested, the preset or step doesn't exist, or the seconds are out of range.
- 404: the card isn't there.
- 409: a test runs, or the card is too hot to start.

`POST /api/gpu-test/stop` stops the running test. Its step has no verdict. The answer is `{"stopping": true}`, or
`false` when none runs.

`GET /api/gpu-test/live` answers `{"live": …}` with the running test, or the last one since the service started (`null`
before the first):

```js
{ "live": { "run_id": "20261217-152336-755", "card_id": "nvml:GPU-0a1b…", "card_name": "NVIDIA GeForce RTX 3090",
            "preset": "quick", "state": "running", "step": 1, "phase": "frames", "stopping": false,
            "steps": [ { "kind": "warm_up", "name": "Warm-up", "seconds": 20, "state": "pass" },
                       { "kind": "frames_60", "name": "Game at 60 fps", "seconds": 30, "state": "running" }, … ],
            "step_elapsed_s": 12.4, "run_elapsed_s": 33.1, "total_s": 311,
            "errors": 0, "dispatches": 2975,
            "reading": { "at_ms": 1797521028437, "clock_mhz": 1941.0, "voltage_mv": null, "power_w": 354.0, "temp_c": 57.4, … },
            "trace": [ { "t": 0.0, "clock_mhz": 210.0, "load_pct": 0.0, "power_w": 24.0 }, … ],
            "busy": [ 100, 100, 0, 0, 100 ], "busy_t": 21.0,
            "coverage": [ { "clock_mhz": 1935.0, "volt_mv": null, "seconds": 6.1, "busy_seconds": 6.1,
                            "samples": 12, "errors": 0, "max_temp_c": 57.4 }, … ],
            "voltage": false, "limits": { "core_c": 87.0, "hotspot_c": 100.0, "memory_c": 100.0 },
            "device": "NVIDIA GeForce RTX 3090", "matched": "uuid" } }
```

- `limits`: the temperatures the test stops at. NVIDIA has 87, 100 and 100 °C, and 96 °C for the memory of RTX 50 cards:
  no number for GDDR7 is published, so the automatic tuning's lower one counts. AMD has 90, 105 and 100 °C.
- `state`: `starting` (the worker is getting the card ready), `running`, `cooling` (the card idles after the run) or
  `done`. Once it is done, `result` says in words how it ended. `errors_text` describes the wrong results so far.
- A step's `state`: `waiting`, `running`, `pass`, `fail` (with `reason`) or `no_verdict` (stopped, too hot, or the card
  changed; with `reason`).
- `trace`: clock, load and power twice a second, for the last 90 s. `t` is the seconds since the run started.
- `busy`: the test's own share of each 100 ms (%), newest last. `busy_t` is the time of the first. The bursts of the
  frame-like steps show in it.
- `coverage`: the time so far in each bin of 15 MHz (`clock_mhz`, its lower edge) and, where the voltage is read, 12.5
  mV (`volt_mv`). `errors` counts the wrong results found while the card was in that bin. `busy_seconds` is the part of
  the time the test's work ran.
- `matched`: `uuid`, `pci_address`, `luid`, `only_of_vendor` or `cpu_mode`.
- `reading` also has these, each `null` where it isn't read:
  - `power_limit_w`;
  - `power_capped`: the driver says the power limit holds the clock down (NVIDIA);
  - `pin_a`: the highest current of a pin of the card's plug, in A.

## A run's readings

`GET /api/gpu-test/samples?since=<ms>` has the readings for a graph. They are those of the run going on (a test, a
search or a benchmark), or of the last one until the next starts:

```json
{ "run": "20261225-203000-123", "card": "nvml:GPU-0a1b…", "power_limit_w": 600, "pin_rating_a": 9.5,
  "points": [ { "at": 1766700000000, "clock_mhz": 2820, "volt_mv": 1050, "power_w": 571, "temp_c": 64,
                "hotspot_c": 78, "vram_c": 70, "pin_a": 8.4, "load_pct": 99, "step": "power", "group": 0 } ],
  "groups": [ { "id": 0, "kind": "stock", "text": "Stock", "state": "held" },
              { "id": 1, "kind": "try", "text": "+90 MHz · 1950 MHz", "state": "now" } ],
  "next": 1766700000500 }
```

- `points`: one a second at most, and only those after `since` (leave it out for all). Ask again with `next`. A reading
  the card doesn't give is `null`. `step` is the step's `kind`, and `group` is the group it belongs to.
- `groups`: the stretches with the same values on the card. All of them are always there.
  - `kind`: `stock`, `try` (a value of a search), `confirm` or `result`.
  - `state`: `now`, `held`, `failed` or `stopped`.
- `pin_rating_a` is `null` until a pin was read in this run.
- At most 4 hours are kept, in memory only. Before the first run `run` is `null` and the lists are empty.

## Runs

`GET /api/gpu-test/runs` lists the runs, newest first (at most 200):

```json
{ "runs": [ { "id": "20261217-152336-755", "card_id": "nvml:GPU-0a1b…", "card_name": "NVIDIA GeForce RTX 3090",
              "preset": "quick", "step": null, "state": "fail", "reason": "Game at 60 fps failed: 1 wrong result",
              "started_ms": 1797521016755, "ended_ms": 1797521066805, "steps": 11, "passed": 1,
              "errors": 1, "covered_s": 51.8, "clock_span": [210.0, 1995.0], "voltage": false,
              "loads": [ { "work": "compute", "name": "Compute", "seconds": 45.1, "frames": 0, "steps": 9, "instead": 0 },
                         { "work": "scene", "name": "Rendering", "seconds": 5.0, "frames": 1540, "steps": 1, "instead": 0 },
                         { "work": "rays", "name": "Ray tracing", "seconds": 0.0, "frames": 0, "steps": 0, "instead": 0 } ] } ] }
```

- `loads`: the time each load ran (by the steps that ran it) and the frames drawn and checked. `instead` counts that
  load's steps which ran the compute load because the card couldn't run it.
- `why`: a reason the page knows,
  `{"code": "pin_current", "text": "pin 3 of the power plug carried 12.9 A (it is rated for 9.5 A). …"}`. It is left out
  otherwise.
- `state`: `running`, `pass`, `fail` or `no_verdict`.

A run that was open when the PC or the service crashed is `fail`. Its running step counts as unstable, and `reason` says
so. The same goes for a run that was still setting its load up (it keeps `preparing: true` on disk for that time), where
the first step takes the failure. A run whose file is there but cut off, because the PC went down while it was written,
is listed as `fail` too, on an unknown card and without steps.

A step ends at once, as `fail`:

- on its first wrong result;
- when the device is lost or stops answering (it keeps what it had counted until then);
- when the logs name a fault of this card or its driver.

While the load is set up, a lost device, a hang, a timeout or results that don't repeat fail the first step the same
way, and the rest don't run. A load that can't start for another reason (no Vulkan driver, the card refused) leaves
every step `no_verdict`.

`GET /api/gpu-test/runs/{id}` is the run as kept, with `summary` (as in the list), `coverage` (the whole run's),
`voltage` and `errors_text`. Each of its `steps` has:

- `kind`, `seconds`, `state`, `reason`, `started_ms` and `ended_ms`;
- `start`: the card's reading before it;
- `coverage`, `dispatches`, `busy_pct`, `max_temp_c` and `max_power_w`;
- `events`: the driver resets and faults of this card the logs named while it ran. These are an event with this card's
  PCI address, an event of its vendor's driver, and a display driver timeout;
- `other_events`: what else the logs named meanwhile, tied to no card, such as a WHEA hardware error or another driver's
  live kernel dump. They are never a reason to fail. The run's `notes` name them too, and the field is left out when
  empty;
- `work`: the load it ran;
- `frames`: the rendered or traced frames checked;
- `note`: why it ran another load than its own;
- `measured`: the averages of a finished step: `work_per_s`, `mem_gbps`, `power_w`, `clock_mhz`, `voltage_mv`,
  `power_limit_w`, and `limited`, whether the card ran at its power limit;
- `errors`: `wrong_words`, `copies_differ`, `reference`, `memory_words`, `frame_words` (wrong words in rendered or
  traced pictures), `bits` and `first`, the first wrong word described in words.

The run also keeps:

- the Vulkan `device` it ran on, how it was `matched`, and the `seed` of its work;
- `notes`: the load's size and timings. For the rendered and traced loads they also have the picture size, detail, frame
  time and references, or why these loads aren't on this card;
- `boot`: which start of the PC it ran in.

`DELETE /api/gpu-test/runs/{id}` deletes one (409 while it runs).

## Crashes

`GET /api/gpu-test/crashes` has the crash records, newest first, and `watcher` (as in the status):

```js
{ "crashes": [ { "id": "20261217-122324-816", "at_ms": 1797510204816, "source": "kernel log",
                 "event": { "kind": "nvidia_xid", "xid": 79, "pci": { "domain": 0, "bus": 1, "device": 0, "function": null },
                            "pid": 4242, "process": "aces" },
                 "summary": "Crashed at 1,783 MHz, 875 mV, 72 °C, 328 W while War Thunder ran: NVIDIA Xid 79 on 01:00: the GPU has fallen off the bus",
                 "card_id": "nvml:GPU-0a1b…", "card_name": "NVIDIA GeForce RTX 3090",
                 "readings": [ { "at_ms": 1797510193816, "clock_mhz": 1888.0, "voltage_mv": 893.0, … }, … ],
                 "last": { "at_ms": 1797510204816, "clock_mhz": 1783.0, "voltage_mv": 875.0, … },
                 "game": "War Thunder", "test": null,
                 "text": "NVRM: Xid (PCI:0000:01:00): 79, pid=4242, name=aces, GPU has fallen off the bus." } ],
  "corrected": { "count": 312, "last_ms": 1797512520000 },
  "watcher": { … } }
```

A record is made for each graphics driver failure a log names: an NVIDIA Xid, an AMD ring timeout, reset or fault, an
Intel GPU hang or reset, a DRM device that gave up, a Windows display driver reset (TDR) or a WHEA hardware error. A
crash of Candela's own test process that the service ended is not recorded.

A WHEA event at the level of a warning or below is an error the PC corrected itself (event 17, often from a PCI Express
port). It makes no record: `corrected` counts them, with the time of the last one, and is `null` while there were none.
An event without a level stays a hardware error. The same event on the same card within a minute of the last one joins
that record: `repeats` says how many more times it came, `last_ms` when it came last. Both are left out of a record
that came once.

- `event`: its `kind` and what the log said of it.
- `readings`: the card's readings once a second for the seconds before. When the service had just started, they come
  from the GPU readings' history.
- `last`: the last reading before the event.
- `game`: the game Candela knew was running.
- `test`: the GPU stability test's run and step, if one ran.

After a restart, Candela reads the logs once for what happened during a run that was still open. On Linux this is the
previous start's kernel log, on Windows the event log since that run started.

`DELETE /api/gpu-test/crashes/{id}` deletes one.
