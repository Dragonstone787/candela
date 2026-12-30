# Automatic tuning

The module of the [GPU stability test](gpu-stability-test.md) can also search for better values, on one card at a time.
A search works towards one of three goals, and the stability test checks each value. The routes, `/api/gpu-tune`, answer
404 while the module isn't installed, and are this PC's only.

- `efficient`: the same clocks at lower voltage.
  - NVIDIA: the core clock limit is held at the highest clock the card reaches at stock, and the core clock offset is
    raised under it. The card then reaches that clock lower on its voltage curve.
  - AMD: the voltage offset is lowered.
- `balanced`: as `efficient`, then a lower top clock while that saves much more power than it costs speed.
  - Each step must give at least 1 % more work per watt, and the share of stock's power it saves must be at least twice
    the share of stock's speed it loses. Each figure is the mean of two loads: full power, and the heavy step below the
    power limit.
  - At least 90 % of the stock speed is kept under both loads. That floor is fixed, not an option of the API.
- `faster`: higher core and memory clocks at stock voltage, without a voltage raise or a higher power limit. The memory
  offset stops where the memory check gets more than 0.5 % slower, because the memory's error correction retrying looks
  like a slower card, not like wrong results.

## How a search goes

1. The card's stock values are written, before the load starts and takes its references. NVIDIA's clock limit is reset
   too.
2. Stock is measured: a warm-up, a game at 60 fps, full power, the heavy step a little under the power limit, the memory
   check, short spikes and bursts (for the stock voltage of those patterns) and ray tracing. A card that isn't stable at
   stock isn't tuned.
3. One value at a time is moved in equal coarse steps until one doesn't hold. Each step is checked with full power and
   ray tracing last. After a wrong result, fine steps follow from the last good value. A hang, a lost card or a driver
   fault ends the search (below).
4. The result is the last good value less a margin of two fine steps (three for `thorough`), never past stock. The
   memory's reference is measured right before its steps start, and each value is compared with the fastest so far. Its
   result is the fastest offset less the margin.
5. The result is confirmed. For `standard` that is a two-minute heat soak at full power, the Quick preset's work, a
   rendered game, a ray-traced step and a cold start.
6. Stock is measured a second time (`baseline_after`). `gain` is against the mean of both stock measurements. A
   difference no larger than the two are apart is none (`nothing`: "… The card at stock, measured before and after, was
   as far apart itself (…).").

At the end the card has its stock values again, whatever happened. The result goes on the card only when the user
applies it on the Performance page, with `PUT /api/gpu/{id}` and the same warnings and "Keep these values?" as every
change.

When the confirmation fails, the value that asks most of the card backs off: a lowered voltage first, else a raised
offset or clock, and never a lowered clock or clock limit. It goes back one fine step after the first failure, then two,
four and eight. A fifth failure ends the search as `failed`, with no `result` and nothing in `apply`. `reason` names the
values, which are in the failed values.

An `efficient` search whose values are stock in everything but the clock limit (no offset held beyond the margin) is
`nothing`, because the limit alone is no undervolt.

The steps below are the fine ones. The coarse ones are twice as large, and a driver with a coarser step of its own gets
that.

- NVIDIA:
  - core clock offset: +15 MHz, up to +300 MHz. For `efficient` and `balanced` it goes further in the same steps, to the
    driver's range and at most +1000 MHz, while the voltage at the clock limit is read and the card ran at its power
    limit and traced rays at stock;
  - memory offset: +50 MHz, up to +1500 MHz;
  - for `balanced`, the clock limit: −60 MHz per step, at most 600 MHz below the top.
- AMD, the same on Windows and Linux and within the driver's range (`OD_RANGE` on Linux):
  - voltage offset: −10 mV, at most 200 mV below stock (or the driver's floor);
  - core clock offset (or maximum clock) +25 MHz and memory +20 MHz, each at most +300 MHz;
  - for `balanced`, the maximum clock (or the clock offset): −50 MHz per step.

When nothing failed, the search hasn't found the card's edge. It then ended at its bound, or where the voltage at the
clock limit is 15 % below stock's at that clock. Whether an edge was found or not, the result is the last value less the
margin, but at most the farthest one whose voltage was no more than 10 % below stock's, because a value is only checked
for a minute or two. Where the voltage isn't read, a result without an edge is at most half the reach. `notes` says each
of these.

The clock limit is checked, because `efficient` and `balanced` on NVIDIA hold the offset under a limit that can't be
read back from the driver. Two readings in a row under load (20 % or more) with the clock more than one clock step (15
MHz) above the limit put stock back at once. The search ends as `failed` with no result: "the card ran above its clock
limit: 1,980 MHz with a limit of 1,950. …". (`candela_gpu::guard::over_clock_limit` and `LimitWatch`.)

A search needs its readings:

- Without the card's power, clock or temperature it doesn't start (409, "Not started: the card's power can't be read
  now, …").
- When one of them is gone for 10 s, it ends with stock back. The same goes for the voltage and the plug's pins, if they
  were read before.
- A pin of the power plug that carries too much, or nothing, ends it as it ends a test. Stock goes back first, then the
  load stops, and the result has `why` with the code `pin_current`.

Every write goes through one guard (`candela_gpu::guard`, with the GPU service's guarded writes). Before anything is
written, it refuses:

- more voltage than stock;
- any power, current or temperature limit, fan, P-state, firmware or driver timeout setting. Only the voltage offset,
  the core and memory clock offsets and the core clock limit can be set;
- a value outside the range the driver reports, or off its step;
- a top clock above stock for `efficient` and `balanced`.

Every value is read back after it is written. One the card doesn't hold puts stock back and ends the search. So do
readings that make no sense: a range or stock value that changed since the search began, an impossible temperature,
clock, voltage or power, readings out of time order, or a voltage curve that falls as the clock rises.

A search stops at lower temperatures than a test: NVIDIA 84 °C on the GPU, 95 °C at its hot spot and 96 °C on its
memory; AMD 88, 100 and 96 °C.

While a search runs, the card is held: `PUT /api/gpu/{id}` and the other changes answer 400 "automatic tuning runs on
this card". Nothing is saved on the card.

The measured voltage is checked too, because keeping every setting at or below stock isn't enough. On AMD cards the
firmware picks the voltage for a clock from its own curve, so a higher top clock can run at more voltage than stock ever
did. The voltage is read on AMD under Linux (the amdgpu driver's `in0_input`), on AMD under Windows (ADLX) and on NVIDIA
under Windows (NVAPI). On NVIDIA under Linux it isn't read at all, as NVML has no voltage.

Where the card reports its voltage, every reading of the stock measurement is kept: the highest voltage, the highest in
each load pattern, and the stock curve in 100 MHz bands of the core clock. Every reading with other values on the card
(each step of the search, the confirmation, the game) is then held against it. The tolerance is the driver's voltage
step, at least 6 mV. Two readings in a row over one of these stop the step:

- For every goal: the highest stock voltage of the same load pattern plus the tolerance. For a pattern the stock
  measurement didn't run, it is the highest of all. A reading on the stock curve is allowed: no more than stock read at
  that clock (its band and the one above) or, faster than stock ever ran, no more than the highest of all.
- For `efficient` and `balanced`, also the stock curve plus the tolerance: the highest stock reading in the reading's
  own clock band and the band above. For a band stock never reached, it is the lowest band above it that stock did
  reach.

Stock then goes back at once (the offsets first), before the step ends, and the step has no verdict on the card.

- `efficient` and `balanced` end there (`failed`, no result), and `volt_stop` says what was read.
- `faster` keeps the last value that held below it and goes on with the next setting. When the first core step is
  already over, "The core can't be faster at stock voltage", and only the memory is raised.

Without a readable voltage, `faster` on an AMD card raises the memory only (`goals[].note` says why). On NVIDIA nothing
changes, because the clock offset moves the clocks along the card's own curve and the clock limit only caps them. What
is checked after Apply is in [The voltage while tuned values are on](gpu.md#the-voltage-while-tuned-values-are-on).

Before each value is written, the values and stock are written to `gpu-test/tuning-active.json`. A file found there at
the next start means the PC or the service crashed during the search. The service then:

- puts that card's stock values back;
- doesn't apply the saved GPU values at that start. `start_note` says so, and what came of it: stock back, or not;
- marks the search `stopped` and adds the values to the failed values;
- removes the file once stock is back. If stock can't be put back, the file stays and the next start tries again.

A file whose card isn't listed at that start (after its tries) is removed too, as there is nothing to put back. The note
says so, and later starts apply saved values as usual. `POST /api/gpu-tune/start-note/dismiss` (no body) takes the note
away: `{"dismissed": true}` (`false` when there was none).

Some events stop a search at its next reading: a driver reset, a lost card or a GPU event the crash watcher sees, the PC
going to sleep or waking from it, or demo mode switched (`PATCH /api/settings` refuses that while a search runs). Stock goes back at
once (offsets first), and the value on the card doesn't count. A search keeps the PC awake, so a sleep is one someone
asked for, and the step ends without a verdict.

After a driver failure (a reset, a lost card, a hang, a logged fault) no value on the card is offered:

- While values are searched, those that passed before are kept as `unconfirmed`, one fine step further back than the
  margin. They are closer to the edge than a wrong result says, and need a confirmation.
- When the fault came in between two steps or through the logs, those aren't kept either.
- In the confirmation or the game step there is no result (`failed`).

A panic in the search ends it like any other end, with stock back. When stock can't be put back, the card stays held
while Candela tries again, and its GPU page note (`cause` `tuning`) says so.

Without a memory temperature (NVML on Linux reads none for GDDR memory), no memory clock is raised, and `goals[].note`
and the result's `heat_note` say so. A temperature that goes away for three seconds while the memory clock is raised
puts stock back and ends the search. PawnIO's module closing for a game with an anti-cheat does that, for example. What
passed before is kept `unconfirmed`. In the game step the search goes on, because those values were confirmed before it.

Confirming a result again (`confirm`) passes the same plan as a new search on the card now.

Only NVIDIA and AMD cards can be tuned. A card must also be testable (a Vulkan device matched for sure).

- NVIDIA, through NVML: core and memory clock offsets and the locked clock range. This needs administrator or root
  rights.
- AMD, experimental: on Windows through ADLX, on Linux through the amdgpu driver's overdrive table
  (`pp_od_clk_voltage`), which needs root and the overdrive bit in `amdgpu.ppfeaturemask`.
- Intel cards aren't tuned (`why_not` says why).

## Asking

`GET /api/gpu-tune`:

```js
{ "demo": false,
  "cards": [ { "id": "nvml:GPU-afc4…", "name": "NVIDIA GeForce RTX 3090", "supported": true, "why_not": null,
               "testable": true, "test_why_not": null, "running": false,
               "voltage": { "readable": true, "watched": false,
                            "note": "The clock offsets Candela uses don't change voltages: …" },
               "heat": "Heat stops: the GPU at 84 °C, the hot spot at 95 °C, the memory at 96 °C.",
               "goals": [ { "id": "efficient", "name": "Efficient", "about": "The same clocks at lower voltage: …",
                            "available": true, "why_not": null, "note": null,
                            "lengths": [ { "id": "quick", "seconds": 1246, "minutes": 21 },
                                         { "id": "standard", "seconds": 1953, "minutes": 33 },
                                         { "id": "thorough", "seconds": 4426, "minutes": 74 } ] }, … ],
               "latest": [ { "id": "20261217-100000-000", "card_id": "nvml:GPU-afc4…", "card_name": "NVIDIA GeForce RTX 3090",
                             "goal": "efficient", "goal_name": "Efficient", "length": "standard", "length_name": "Standard",
                             "state": "found", "reason": null,
                             "started_ms": 1797500000000, "ended_ms": 1797501500000, "confirmed": true,
                             "result": "core clock offset +90 MHz, core clock limit 1950 MHz",
                             "apply": { "core_offset_mhz": 90.0, "core_clock_max_mhz": 1950.0, "mem_offset_mhz": 0.0 },
                             "gain": { "speed_pct": 4.1, "power_w": -0.4, "at_limit": true, "light_speed_pct": 0.2,
                                       "light_power_w": -21.5, "game_power_w": -20.7, "memory_pct": null, "nothing": false,
                                       "text": "At the power limit: +4 % faster; below it: the same speed, 22 W less; a game at 60 fps: 21 W less." },
                             "game_minutes": null, "tried": 5, "ceiling_mv": 923.0, "volt_stop": null,
                             "voltage_note": "Every reading with tuned values on the card was held against what it used at stock: at most 923 mV (4 readings), with 6 mV of tolerance." } ],
               "proposal": null } ],
  "rules": [ "Never more voltage than stock; …", … ],
  "tests": [ { "id": "quick", "name": "Quick", "seconds": 311, "steps": [ … ] }, … ],
  "game": { "found": true, "name": "Quake II RTX", "folder": "/home/me/.steam/steam/steamapps/common/Quake II RTX",
            "starts_game": false },
  "end_with": [ { "id": "q2rtx", "name": "Quake II RTX", "found": true }, { "id": "furmark2", "name": "FurMark 2", "found": true } ],
  "game_running": null,
  "max_game_minutes": 30,
  "lengths": [ { "id": "quick", "name": "Quick", "about": "About two thirds of the time: …", "default": false },
               { "id": "standard", "name": "Standard", "about": "Each value is checked with …", "default": true },
               { "id": "thorough", "name": "Thorough", "about": "About three times as long per value, …", "default": false } ],
  "live": null,
  "start_note": null }
```

- `lengths`: how long a search checks each value, in words, with the default marked.
  - Quick checks each value briefly with the compute load only, full power and ray tracing, and confirms in a short run.
    Its result is less certain.
  - Standard checks with game-like frames (one step rendered), load changes, full power and ray tracing.
  - Thorough checks about three times as long. It holds the card at full power until its temperature stops rising,
    confirms with every step for longer, and keeps three fine steps back from the edge instead of two.
- `goals[].lengths`: each length's estimated time for that goal on this card, as `seconds` and as `minutes` rounded up
  ("about 14 min"). It is empty for a goal that can't run.
- `length` and `length_name` of a result say how it was found (`standard` for records from before lengths). The
  `gain.text` of a quick or thorough result ends with a sentence saying so ("Found with a quick search: each value was
  checked briefly, so this result is less certain than a standard search's.").
- `cards[].supported` and `why_not`: whether the card's values can be tuned here. `goals[].available` and `why_not` say
  it per goal (for example no clock limit to hold).
- `testable` and `test_why_not`: whether the stability test can run on the card. `tests` has the test's presets, for
  Quick and Thorough on the page.
- `cards[].voltage`:
  - `readable`: whether the card reports its voltage, from the driver now;
  - `watched`: whether values found here are watched after Apply (AMD cards whose voltage is read);
  - `note`: the same in words. For NVIDIA without a voltage: "This card's voltage can't be read; the clock offsets
    Candela uses don't change voltages: …".
- `goals[].note`: a limit of the goal on this card. On an AMD card whose voltage isn't read, `faster` raises the memory
  only. Without a memory temperature, no goal raises the memory.
- `cards[].heat`: the heat stops a search could use, from the temperatures the card reports now ("… This card doesn't
  report its hot spot and memory temperatures, so those stops can't fire."). It is `null` for a card that can't be
  tuned. A result's `heat_note` says the same from its stock measurement.
- `latest`: the newest finished search of each goal.
  - `state`:
    - `found`: a result that held through the confirmation and gains something.
    - `nothing`: nothing better than stock held, or it gains nothing measurable (`gain.text` says so).
    - `unconfirmed`: it held during the search, but the confirmation didn't finish. `reason` says why, and the page
      offers Confirm before Apply.
    - `failed`: no values, and `reason` says why. The search couldn't run, the card failed at stock, the clock limit
      didn't hold, or the confirmation failed every time.
    - `stopped`.
  - `passed`: what a confirmed result was tested with, in words ("Passed 6 minutes of tests"; `tested_s` in the record),
    else `null`. A result is never called stable.
  - `notes`: what the search noted, in words:
    - it ended with nothing failed ("The search stopped at core clock offset +510 MHz, where its voltage was 15 % below
      stock's, with nothing failed: this card's edge wasn't found, so the result stays well short of that value.");
    - a value nearer the edge passed the short checks, and the result stays at 10 % less voltage ("The short checks
      passed up to core clock offset +540 MHz, but a game runs for hours: the result uses at most 10 % less voltage than
      stock.");
    - saved values were on the card when it started;
    - the card was warmer in one measurement than in the other.
  - `apply`: the fields of `PUT /api/gpu/{id}` that put the result on the card.
  - `gain` compares the result with stock, measured the same way:
    - `speed_pct` and `power_w`: the work per second at full power, and its power;
    - `at_limit` (left out when false): both ran at the card's power limit, so the watts are the same by definition and
      the gain is speed;
    - `light_speed_pct` and `light_power_w`: the same two for the heavy step, under the limit;
    - `game_power_w`: the power of the game at 60 fps (the same work at any clock);
    - `memory_pct`: the memory check's speed.
  - `ceiling_mv`: the highest voltage the card used at stock, which every reading with other values was held against
    (`null` where the voltage isn't read). `voltage_note` says how, or why not.
  - `volt_stop`: where the voltage stopped the search, with the reading ("The core can't be faster at stock voltage:
    1,093 mV at 2,480 MHz; at stock this card used at most 1,076 mV."), or `null`. A value tried that went above it has
    `held: false` and `why` "the voltage went above stock: …".
- `proposal`: offered after a crash (a record of the crash watcher) while a result was applied (the saved values are the
  result's). It moves one value back towards stock by two fine steps, the one that most likely caused the crash: the
  memory offset when the card crashed low on its curve with the memory raised, else the core. The proposal is in `text`,
  with `apply`, `setting`, `from`, `to`, `record_id` and `crash_id`. Once the saved values are the proposal's, they
  become the result.
- `game`: whether Quake II RTX is installed (from Steam's library manifests). This is for older pages; newer ones use
  `end_with`. Candela doesn't start the game. With `game_minutes` a search ends with a step of that many minutes in
  which the user plays it, while Candela records the card and checks that the values hold (a crash or a driver reset
  counts as not holding). Without the game nothing changes.
- `end_with`: what a search can end with: Quake II RTX, found or not, and every installed benchmark Candela knows ([GPU
  benchmark](gpu-benchmark.md)).
- `live`: the run going on (a test, or a search with `tune`), or the last one, as `GET /api/gpu-test/live` has it. A
  search's steps have `label`, the values they checked. `tune` has:
  - `goal` and `goal_name`;
  - `stage`: `starting`, `baseline`, `search`, `balance`, `confirm`, `measure` (stock measured again), `game`,
    `restoring` or `done`;
  - `doing`, in words, and `values`, the values on the card now, in words;
  - `tried`: each value tried, with `setting`, `value`, `values`, `held` and `why`;
  - `baseline`: stock's measurements;
  - `state`, `result`, `apply`, `gain` and `confirmed`.
- `start_note`: why the saved GPU values weren't applied at this start (a crash during a search) and whether stock is
  back, or `null`. `POST /api/gpu-tune/start-note/dismiss` clears it.
- `curve_note`: what can't be checked before a search: a voltage-frequency curve another tool or NVIDIA's scanner
  changed.
- Per card also:
  - `saved_left`: the fields of `PUT /api/gpu/{id}` that put the saved values back ("Apply the saved values again" on
    the page). It is there when the newest search on the card started with values Candela had applied (the record's
    `saved_at_start`) and the card is still at stock, and `null` otherwise.
  - `driver`: its driver version now.
  - `foreign`: offsets on the card that aren't stock and that Candela didn't set, from another tuning program, in words.
    It is `null` otherwise.
  - `failed_values`: values that failed on the card with that driver, newest first, with `text`, `why` and `at_ms`.
    `text` names the values that asked more of the card and, in brackets, what they were tried under: "core clock offset
    +75 MHz (with core clock limit 1890 MHz)".
- In `latest` also:
  - `made_with`: the driver the search ran with, in words.
  - `made_differs`: what changed since, the driver or the card. The result should then be confirmed again.
  - `failed_before`: only for a result holding values that failed since. It says why, and the result's `apply` is then
    empty.

## Failed values

Values are kept as failed, per card and driver version, in `failed-values.json` in the module's folder:

- when they hung the card, lost it, came with a driver fault (or an event that counts as one) or gave wrong results, in
  a search, a confirmation or the game step;
- when they were on the card as Candela or the PC went down during a search.

An entry has:

- `values`: the values that asked more of the card than stock: less voltage, a raised offset or clock. Core and memory
  are kept apart, by the step that failed. A lowered clock or clock limit is never a failed value: a "Balanced" step
  that fails is noted as the offset under that limit.
- `with`: what they were tried under: NVIDIA's clock limit, a lowered clock. Entries from before this field have none
  and mean what they meant.
- `hung`: the values hung the card, lost it or reset its driver (older entries: read from `why`). Values a little closer
  to stock are then covered too: within 10 % of the failed value's distance from stock, and at least three fine steps. A
  clock limit less than three of `balanced`'s steps lower gives no relief.

An entry covers values that ask at least as much in each of its values and give no more relief than its `with`. An
offset that failed without a clock limit is therefore still tried under one, while one that failed under a limit is
failed without it too.

No later search writes covered values. It counts such a value as failed without trying it (`why` "failed before (…)"). A
confirmation of them is refused (400), and no result or proposal holding them is offered. A new driver version starts a
list of its own.

`DELETE /api/gpu-tune/failed/{card}` forgets the card's list (every driver version): `{"cleared": n}`. It is a 409 while
a search runs on the card.

## Starting and stopping

`POST /api/gpu-tune/start` with `{"card": "<id>", "goal": "efficient"}` starts a search. The answer is `{"live": …}`.
The body can also have:

- `"length": "quick" | "standard" | "thorough"`: how long each value is checked (default `standard`; another word is a
  400).
- `game_minutes` (1 to 30): ends the search with that many minutes of the game. With `"end_with": "<id>"` beside it, the
  search ends with that program instead, which Candela opens as the signed-in user. FurMark 2 runs its test for those
  minutes by itself, on the tuned card where there are several, and is closed. In the others the user starts the test,
  as `live.tune.doing` says. Only the time the tuned card was busy counts (`game_minutes` in the result), and a note says
  so when that was less than four fifths of the step. A Stop or a pin of the power plug while stock is measured again
  ends the search before the program starts.
- `"confirm": "<result id>"`: confirms that result's values again instead of searching, with the length's confirmation.
- `"reset_first": true` (the user agreed): puts stock on the card first, then searches.

Errors:

- 400, with the reason: a card or goal that can't be tuned.
- 404: a card or result that isn't there.
- 409: a test or a search runs, a change of the card is on trial ("Keep these values?"), or the card is too hot to
  start.
- 409 too while another program's values are on the card (`foreign`), unless `reset_first` is sent. A search measures
  stock first and would take them for stock.

`POST /api/gpu-tune/stop` stops the search, and stock goes back on the card. The answer is `{"stopping": true}`, or
`false` when none runs.

`GET /api/gpu-tune/results` has every search, newest first, as in `latest`.

`GET /api/gpu-tune/results/{id}` has one as kept, with:

- `stock`: the card's limits and stock values;
- `baseline` and `tuned`: the measurements. `work_per_s`, `power_w`, `clock_mhz`, `voltage_mv`, `power_limit_w`,
  `limited` and `temp_c` are at full power. `light` has the heavy step's. `game_power_w` and `mem_gbps` are there too;
- `tried` in full;
- `result`: the values by setting;
- `crashed_at`;
- `ceiling`: the stock voltage measured, `null` without a readable voltage. It has `max_mv`, `max_at_mhz`, `patterns` by
  load pattern, `bands` by each 100 MHz band's lowest clock (with `median_mv`, `max_mv` and `readings`), `tolerance_mv`
  and `readings`;
- `made`: the driver and card it ran with;
- `failed_values`: every value that failed on the card, with any driver version, newest first: `card_id`, `driver`,
  `values` (`setting`, `value`, `stock`), `text`, `why`, `at_ms` and `record_id`.

`DELETE /api/gpu-tune/results/{id}` deletes one (409 while the search runs).

`POST /api/gpu-tune/results/{id}/dismiss` with `{"crash": "<crash id>"}` answers `{"result": …}`. The proposal after
that crash isn't offered again.

The runs of a search are in the test's history too (`GET /api/gpu-test/runs`). Their `tuning` is the goal. Each step has
`label` (the values it checked) and `measured` (the step's averages, with `power_limit_w` and `limited`). A search's
readings for a graph are in `GET /api/gpu-test/samples` ([the stability test](gpu-stability-test.md#a-runs-readings)).

## In the demo

In `--demo` two of the demo cards can be tuned:

- The first is a simulated NVIDIA card that gives wrong results above +105 MHz of core offset and +1100 MHz of memory
  offset. Its memory is fastest at +600 MHz.
- The third, `demo:gpu2` ("Demo AMD GPU (overdrive)"), is a simulated AMD card with a maximum core clock of 2430 MHz.
  Its firmware picks the voltage from its own curve, so `faster` shows the voltage stop at its first core step and
  raises the memory only. It gives wrong results below −70 mV of voltage offset.

`--demo` also lists simulated cards modelled on real ones, with ids `demo:sim-<key>`: `rtx3080`, `rtx3090`, `rtx4090`,
`rtx5060ti`, `rtx5070`, `rtx5090`, `rx6800xt`, `rx7900xtx` and `rx9070xt` (driver version `simulated`). Each runs a
model of its card (stock voltage/frequency curve, power limit, heat, memory) with the values set on it. Its chip has a
hidden margin that is the same in every run. Beyond it the steps give wrong results, then hang or lose the device.

The environment variable `CANDELA_DEMO_GPUS` chooses these cards: unset or `all`, `none`, or a comma-separated list of
keys. Their numbers are simulation only.
