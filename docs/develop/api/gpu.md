# GPU tuning

Candela can change the power limit and the core and memory clock offsets of NVIDIA graphics cards, through NVML on
Windows and Linux. AMD cards are experimental: Windows goes through ADLX, and on Linux the amdgpu driver's overdrive
table takes voltage and clocks, but no power limit. Candela also sets NVIDIA's core clock limit and target temperature,
and AMD's current limit (TDC), core voltage, minimum core clock and fan tuning. Every change stays within the card's own
limits.

Candela never overwrites what is on a card by itself. At start it doesn't even open the GPU drivers, unless "Apply at
start" is on. It reads when asked, keeps a reading for 0.9 s, and closes the drivers again two minutes after the last
request. It writes only what a request asks for, except when it has to undo its own changes or put stock clocks back
([The crash check](#the-crash-check)). Values another program set (MSI Afterburner, AMD Software) show as they are.

Changes are refused from other computers (see [Network access](README.md#network-access)) and from other web pages (the
request checks).

## Asking

`GET /api/gpu` also answers other computers. Poll it only while a page shows it:

```json
{
  "gpus": [
    { "id": "nvml:GPU-0a1b2c3d-1111-2222-3333-444455556666", "vendor": "nvidia", "backend": "nvml",
      "name": "NVIDIA GeForce RTX 3090", "driver_version": "595.112.07", "experimental": false,
      "live": { "core_clock_mhz": 210.0, "mem_clock_mhz": 405.0, "power_w": 16.25, "temp_c": 45.0,
                "hotspot_c": null, "vram_temp_c": null, "fan_percent": 0.0, "fan_rpm": 0.0 },
      "power_limit": { "field": "power_limit_w", "supported": true, "unit": "W", "current": 350.0,
                       "default": 350.0, "min": 100.0, "max": 350.0, "step": 1.0, "changed": false,
                       "saved": null, "writable": false, "needs_admin": true,
                       "reason": "Needs root: on Linux only root can change it, and Candela runs as your account" },
      "core_offset": { "field": "core_offset_mhz", "unit": "MHz", "current": 0.0, "default": 0.0,
                       "min": -1000.0, "max": 1000.0, "step": 1.0, "…": "…" },
      "mem_offset": { "field": "mem_offset_mhz", "unit": "MHz", "min": -2000.0, "max": 6000.0, "…": "…" },
      "core_clock_max": { "field": "core_clock_max_mhz", "unit": "MHz", "current": 2130.0, "default": 2130.0,
                          "min": 240.0, "max": 2130.0, "unreported": true, "takes_no_limit": true,
                          "no_limit": true, "…": "…" },
      "temp_target": { "field": "temp_target_c", "unit": "°C", "current": 83.0, "default": null,
                       "min": 65.0, "max": 91.0, "…": "…" },
      "factory_reset": false,
      "notes": ["Clock offsets apply to the highest performance state (P0), the one games run in."] }
  ],
  "apply_at_start": false,
  "apply_after_sleep": false,
  "after_sleep": null,
  "start_skipped": null,
  "start_off": null,
  "start_unclean": {},
  "start_switch": null,
  "start_switch_file": "C:\\Users\\me\\AppData\\Roaming\\candela\\no-gpu-apply",
  "start_delay_s": 20,
  "start_window_s": 60,
  "watching": false,
  "trials": {},
  "revert_failed": {},
  "stock_back": {},
  "journal_restored": null,
  "admin": false,
  "experimental": false,
  "notes": ["AMD: no AMD driver found"],
  "presets": { "nvml:GPU-0a1b2c3d-…": [
    { "id": "default", "name": "Default", "builtin": true, "used_by": [] },
    { "id": "oc", "name": "OC", "values": { "core_offset_mhz": 150.0, "mem_offset_mhz": 500.0 },
      "used_by": ["Gaming"], "problem": null } ] },
  "profile_presets": { "nvml:GPU-0a1b2c3d-…": { "profile": "Gaming", "preset": "oc", "name": "OC",
                                                "state": "applied", "error": null } }
}
```

- `id`: `nvml:<GPU UUID>` for NVIDIA and `adlx:<16 hex digits>` for AMD on Windows. The AMD id comes from the Windows
  device instance and is stable while the card stays in its slot. On Linux an AMD card has `amdgpu:<PCI address>`. The
  cards of demo mode are `demo:gpu0`, `demo:gpu1`, `demo:gpu2` and `demo:gpu3`, a second card of `demo:gpu0`'s model.
- Where the card sits, for cards with a PCI address: `pci.address` ("01:00.0"), `part` (its part key on Monitor,
  `gpu:pci-1-0-0`), `slot` (left out where the system doesn't name it) and `place` (the slot's name, else the address).
  They are the same as in `GET /api/sensors` ([Graphics cards](sensors.md#graphics-cards)). A card the user named has
  that `name`, and the driver's name is in `auto_name`. The cards come in the user's order.
- Each control (`power_limit`, `core_offset`, `mem_offset`) has these fields:
    - `supported`: the card and driver offer it. If they don't, the values are `null` and `reason` says what the driver
    answered.
  - `unit`: `W`, `%` or `MHz`.
  - `current`: what the card runs with now, whoever set it.
  - `default`: the driver's default. It is 0 for offsets and `null` if unknown.
  - `min` and `max`: the card's own limits. `step` is meant for a slider.
  - `changed`: `current` isn't `default`.
  - `saved`: the value Candela last set, which "Apply at start" applies.
    - `writable`, `needs_admin` and `reason`: whether the value can be changed now, and why not.
  - `field`: the key to send in `PUT /api/gpu/{id}`.
  - `unreported`: the driver can't report the value, so `current` is what Candela set since it started, else the
    default. Such a value is written even when it seems to be there already, and Reset always writes it.
- Other controls work the same way, but only where the vendor's interface has them. Where the card doesn't offer one, it
  has `supported: false`.
  - NVIDIA's `core_clock_max` (`core_clock_max_mhz`): the highest core clock, from the lowest clock of P0 up to the
    card's maximum. It is set through NVML's locked clocks (RTX 20 series and newer).
    - "No limit" is the default and a value of its own. Send `"core_clock_max_mhz": null` to remove the limit. Leaving
      the field out changes nothing. Any number is a limit at that clock, the maximum too. A number outside the span the
      card states at the time of writing is refused.
    - The control has `takes_no_limit: true`. When no limit is set it also has `no_limit: true`, and `current` shows the
      maximum. `saved_no_limit: true` means that "no limit" is saved. Presets and saved values hold `null` the same way.
    - NVML can't read the limit back (`unreported`), so Candela remembers the one it set for the rest of the boot.
  - NVIDIA's `temp_target` (`temp_target_c`, °C): the target temperature (NVML's acoustic threshold, as
    `nvidia-smi -gtt`). NVML states no default.
  - AMD's, each with the driver's default where it states one:
    - `tdc_limit` (`tdc_limit_pct`): the current limit in percent of the card's own.
    - `voltage` (`voltage_mv`): the core voltage, an absolute maximum before RDNA 4 and an offset from RDNA 4 on.
    - `core_clock_min` (`core_clock_min_mhz`): the minimum core clock.
    - `zero_rpm` (`zero_rpm`, unit `toggle`): 1 is on, 0 is off.
    - `fan_min` (`fan_min_rpm`) and `fan_target` (`fan_target_rpm`).
    - `acoustic_limit` (`fan_acoustic_limit_mhz`): AMD's minimum acoustic limit.
- AMD's power limit has the field `power_limit_pct` and is in percent of the card's own limit, so 0 % is stock. ADLX has
  maximum clocks and no offsets, so Candela shows them as offsets from the driver's default (0), like NVIDIA's. Cards
  before RDNA get the power limit only. Changing AMD values needs experimental drivers on, and `experimental` on the GPU
  and the `reason` of its controls say so. Reading never needs them.
- `live`: clocks, power, temperature and fan, `null` where the card doesn't report them.
  - `hotspot_c` is the hottest point of the die. AMD's comes from ADLX, else from ADL's PMLog. NVIDIA's comes from
    NVAPI, or on RTX 50 cards from PawnIO's module, both on Windows only.
  - `vram_temp_c` is the memory. AMD's comes from ADL's PMLog. NVIDIA's is NVML's memory temperature field, which mostly
    data-centre cards with HBM fill, else NVAPI's value, else the hottest of `vram_sensors`.
- More in `live`, each `null` (or empty) where the card or driver doesn't report it:
  - `fans`: every fan in the driver's order, `[{"percent": 30.0, "rpm": 1100.0}]`. NVIDIA's come from NVML and are read
    with every reading only while a page is open or something else uses them, else every 5 s (see
    [Sensors](sensors.md#sources)). AMD has none, because ADLX has one fan value. `fan_percent` and `fan_rpm` stay the
    first fan's.
  - `power_limit_w`: the power limit the card keeps to now, in W. `power_capped` (NVIDIA) says whether that limit holds
    the clock down now.
  - `load_pct` (the GPU), `mem_load_pct` (the memory controller), `encoder_pct` and `decoder_pct` (the video engines);
    `vram_used_mb` and `vram_total_mb` (MiB).
  - `pcie`: `{"generation": 1, "width": 16, "max_generation": 5, "max_width": 16}`, the link now and the fastest the
    card and board can do. Cards slow the link down while idle.
  - NVIDIA, from NVML: `sm_clock_mhz` and `video_clock_mhz`, and `power_module_w` and `power_memory_w` (NVML's module
    and memory power scopes, which GeForce cards don't have).
  - NVIDIA, from NVML: `pcie_errors`, the PCI Express counters the driver gives, each since it loaded,
    `[{"id": "replay", "count": 0}, {"id": "recovery", "count": 9}]`. It is empty without them. The ids are `replay`,
    `replay_rollover`, `recovery` (link retraining, not an error), `correctable`, `non_fatal`, `fatal`, `receiver`,
    `lcrc`, `lane`, `unsupported_req`, `bad_tlp`, `bad_dllp`, `nak_received` and `nak_sent`.
  - `core_voltage_mv`: from ADLX for AMD, and from NVAPI on Windows for NVIDIA.
  - NVIDIA on Windows, from NVAPI: `base_clock_mhz` and `boost_clock_mhz`, the clocks the driver runs the card at with
    the current core offset included. The boost clock is the number ASUS GPU Tweak III shows. NVAPI also gives
    `hotspot_c` and `vram_temp_c` (the memory junction, RTX 30 and older) where NVML has none. These calls only read:
    Candela changes NVIDIA cards only through NVML.
  - NVIDIA on Windows, through PawnIO's signed module, which can only read: the hot spot of
    RTX 50 cards, and `vram_sensors` of RTX 30, 40 and 50 cards. That is each memory sensor that gives a value, in °C,
    `[{"id": 3, "c": 62.0}, …]`, or `null` without any. `id` is the module's number for the sensor's place. Which memory
    chip that is isn't known. The sensors are read once a second at most.
  - `temps_note`: why the hot spot or the memory has no value, `{"code": "pawnio_missing", "message": "…"}`. It is
    `null` while nothing is missing, and always on RTX 30 and older. Codes: `pawnio_missing`, `pawnio_old` (PawnIO
    refused the module or lacks its functions), `no_rights` (no administrator rights), `paused` (a profile rule keeps
    Candela off the driver while a game runs), `failed`.
  - AMD, from ADL's PMLog: `mcd_hotspot_c` (the hottest memory cache die, Navi 31 and 32), and the voltage regulators
    `vr_core_c`, `vr_soc_c` and `vr_mem_c` (the hotter of two memory regulators). The memory temperature is one value
    for the whole memory.
  - `mem_clock_mhz` is the driver's number. On NVIDIA cards GPU Tweak III and GPU-Z show twice that, the effective rate:
    28,002 MHz for an RTX 5090's 14,001. So does the Performance page. NVML's memory offset (`mem_offset_mhz`) counts at
    that effective rate, so MSI Afterburner's +1000 MHz is +2000 here.
- `pci`: `{"address": "01:00.0", "id": "10DE:2B85", "subsystem": "1043:89E3"}`, or `null` where the driver doesn't say.
  That is the card's PCI address, its GPU's vendor and device ids, and the card maker's subsystem ids, which tell models
  apart.
- `memory`: the card's memory chips, for the thermal map. It is `null` where nothing is known, and so is each value
  Candela can't tell:

  ```json
  { "bus_width_bits": 384, "bus_width_from": "driver", "vram_mb": 24576.0,
    "type": "GDDR6X", "chip": "GA102", "chips": 24, "chip_gb": 1.0, "per_side": 12,
    "clamshell": true, "front": { "top": 3, "left": 4, "right": 4, "bottom": 1 },
    "front_from": "table" }
  ```

  - `bus_width_bits` is NVML's (`bus_width_from: "driver"`). ADLX states none, so AMD cards get the chip's from
    Candela's table (`"table"`). `vram_mb` is NVML's or ADLX's. `type` is ADLX's, else the table's.
  - `per_side` is the number of chips on the front, the bus width over 32. `clamshell: true` means as many
    again on the back.
  - `front` is where the front's chips sit around the GPU, with the PCI Express edge at the bottom. The places come from
    the table's photographed board (`front_from: "table"`), else the chips are spread evenly (`"count"`). The back's are
    the same, mirrored.
  - HBM cards have `type: "HBM"` and no chips.

  Nothing here is a temperature.
- `card_modes`: the card maker's own modes for this model, where Candela knows their values, else `[]`. Today that is
  ASUS GPU Tweak III's Default and OC mode for the ROG Astral RTX 5090 OC (subsystem `1043:89E3`). Each is
  `{"id": "oc", "name": "OC mode", "card": "ASUS ROG Astral RTX 5090 OC", "values": {"core_offset_mhz": 30.0, "mem_offset_mhz": 0.0, "power_limit_w": 600.0}, "about": "…", "source": "…"}`.
  - `values` are the `PUT /api/gpu/{id}` fields that set the mode, in this card's units. A power target in percent
    becomes watts of this card's default. A mode whose values can't be stated for the card (no default power limit) is
    left out.
  - `source` says where the numbers come from.
  - A mode is applied like any other change (the Performance page sends it with `confirm_s`), and nothing about modes is
    stored.
- `power_detector`: ASUS Power Detector+, the current of each 12 V pin of the card's 12V-2x6 connector. Only ASUS ROG
  Astral cards that Candela recognises by `pci` have it. The sensor thread reads it (see
  [Hardware monitor](sensors.md)):

  ```json
  { "card": "ROG Astral RTX 5090 OC", "confirmed": true, "state": "ok",
    "levels": { "low_a": 0.01, "warn_a": 9.2, "alert_a": 12.5, "critical_a": 17.0 }, "rating_a": 9.5,
    "pins": [ { "pin": 1, "amps": 8.1, "max_amps": 8.7, "volts": 11.94, "watts": 96.7, "level": "normal" } ],
    "level": "normal", "watts": 589.1, "amps": 49.3, "max_amps": 8.4, "imbalance_pct": 2.2,
    "input_v": 11.93, "total_w": 596.0,
    "thermal_map": { "top": 40.0, "left": 39.0, "right": 40.0, "bottom": 41.0, "centre": 45.0, "fan_rpm": 1280.0 },
    "board": { "confirmed": false, "model": "1043:89E3", "words": [
      { "word": 0, "id": "w0", "name": "Left VRM", "part": "vrm", "side": "left", "c": 40.5, "raw": "0x0195" } ],
      "layout": { "id": "astral-5090", "name": "ROG Astral RTX 5090 (board CG14530BS)", "spots": [
        { "name": "SU317", "x": 0.11, "y": 0.16, "place": "top of the left VRM column, by the bracket", "word": 7, "words": [0, 7] } ] },
      "placed": { "w5": "SU313" } } }
  ```

  - `state`: `ok` (fresh readings), `off` (experimental drivers are off), `waiting` (no reading yet) or `error`. Without
    readings, `message` says why. `confirmed: false` means that no owner has reported readings from this model yet.
  - `levels` are ASUS's, as GPU Tweak III has them. A pin below `low_a` is a `warning`, because no current means a bad
    contact, and so is one from `warn_a`. From `alert_a` it is an `alert`, from `critical_a` it is `critical`. There GPU
    Tweak III shuts the PC down; Candela doesn't. `rating_a` is what a 12V-2x6 pin is rated for. `level` is the worst
    pin's.
  - Each of the pins 1 to 6, in ASUS's numbering, has `amps`, `volts`, `watts`, `level` and `max_amps`, the most since
    Candela started reading.
  - Over all pins there are `watts` and `amps` (the sums), `max_amps` (the busiest pin now), `imbalance_pct` (how far
    the busiest pin is above the average), `input_v` (pin 6's voltage, GPU Tweak III's input voltage) and `total_w` (the
    card's total power as GPU Tweak III counts it, from the chip's own power channel).
  - `thermal_map`, on cards that have one: GPU Tweak III's four board temperatures around the GPU (°C), with the GPU
    temperature from `live` as `centre`. `fan_rpm` is the fastest fan, as GPU Tweak III shows it next to the map.
  - `board`, on cards with the map:
    - `words`: each of the chip's eight board temperatures that reads, w0 first, with its `word`, `id` (`w0` … `w7`) and
      `name` (by GPU Tweak III's side: Left VRM, Top, Right VRM, Top, Bottom, Right VRM, Not on GPU Tweak III's map,
      Left VRM). `part` is `vrm` or `board`, and `side` the side of GPU Tweak III's map it counts to, `null` for w6. `c`
      is in °C, and `raw` is the word as the chip sent it, 0.1 °C.
    - `confirmed: false`: which sensor on the board each word is isn't known.
    - `model`: the card model (ASUS's PCI subsystem vendor and device).
    - `layout`: the board's sensor chips, or `null` for a board Candela doesn't know. Each has its place in words and as
      fractions of the board (`x` from the display bracket, `y` from the top edge to the PCI Express edge). `words` are
      the two words it may be, assumed from GPU Tweak III's sides. `word` is the one to show there: the owner's placing,
      else Candela's guess. Each word is at one chip.
    - `placed`: where the owner found words on this model (`PUT /api/gpu/board-sensors/{model}`), word id to chip.
- Top level:
  - `admin`: administrator rights (root on Linux), or `null` where it can't be known. NVIDIA's driver takes changes only
    with them.
  - `experimental`: experimental drivers are on.
  - `notes`: why a vendor's cards are missing.
  - `trials`: the changes waiting to be kept, by GPU id, with the seconds left (`{"<id>": {"seconds_left": 9.6}}`; see
    [Changing a card](#changing-a-card)).

## Naming a board's sensors

`PUT /api/gpu/board-sensors/{model}` with `{ "placed": { "w5": "SU313" } }` saves where the owner found Power
Detector+'s board words on this card model. The GPU page's "Find which sensor is which" places them this way. `model` is
`power_detector.board.model`, such as `1043:89E3`. The request replaces the model's placing and is saved (config
`gpu_board_sensors`), and `{ "placed": {} }` forgets it. These are only labels: nothing is written to the card.

A model without a board Candela knows is 404. A word other than `w0`–`w7`, a chip not on the board, or one chip given to
two words is 400. Answers `{ "model", "placed" }`.

## Changing a card

`PUT /api/gpu/{id}` (this PC only) takes any of `power_limit_w` (NVIDIA, watts, may have decimals), `power_limit_pct`
(AMD, whole percent), `core_offset_mhz` and `mem_offset_mhz` (whole MHz), and the fields of the other controls above
(whole numbers). A field for a control the card's interface doesn't have is refused.

Every value is first checked against a fresh reading of the card's limits and step. If there is any problem, nothing is
written. Values the card already has aren't written again. Then the card is read back:

```json
{ "ok": true,
  "results": [ { "setting": "power_limit", "field": "power_limit_w", "requested": 300.0,
                 "applied": 300.0, "written": true, "ok": true, "error": null } ],
  "skipped": [], "factory": null,
  "gpu": { "…": "the GPU as in GET, read after the change" } }
```

`applied` is what the card reports afterwards. It may round a value or keep its old one.

The values of one request are one change. They are written safer first: a clock limit before a raised offset, a lowered
clock before a lowered voltage. When the driver refuses one, the writing stops there and the values already written are
written back. So the card never keeps half of what was asked, such as a raised offset without its clock limit or a
lowered voltage at the old clock. The answer is still 200, with `ok: false`:

- The refused value has `ok: false` and the driver's `error`.
- The ones after it have `"written": false` and the error "not written: …".
- The ones written back have `"undone": true`. If it is `false`, the write-back failed too and that value is still on
  the card. The card is then listed under `revert_failed` and the service keeps trying (see below).

Nothing of such a change is saved or goes on trial. When the card took a change whole, its values are saved for "Apply
at start" (`gpu.saved.<id>` in the configuration). A value set back to its default is forgotten instead, so "Apply at
start" never writes a default over another program's value.

Errors:

- 400: an unknown field, a value outside the card's limits or not a whole number, or a control that is unsupported,
  fixed, refused earlier in this run, or needs experimental drivers.
- 403: another computer, or the driver needs administrator rights ("Needs admin mode…", "Needs root…").
- 404: no such GPU.
- 409: a change on trial waits (see below).

A control the driver refuses as not supported is greyed out for the rest of the run.

With `"confirm_s": 15` (1 to 60 seconds) in the body, the change goes on trial, like a display resolution change. It is
written and read back as above but not saved. Unless `POST /api/gpu/{id}/keep` keeps it within that time, the service by
itself writes back the values the card had before. So values that black out the screen or hang the PC undo themselves.
The answer adds `"trial": {"seconds_left": 15.0}`, which is `null` without `confirm_s`, or when nothing was written and
no change waits.

Another change on trial joins the one waiting: the time starts again, and undoing goes back to the values from before
the first. A change without `confirm_s` gets 409 while one waits. A reset ends the trial, and changes still waiting when
the service stops are undone.

`POST /api/gpu/{id}/keep` (this PC only, no body) keeps the change on trial, saves it for "Apply at start" as a plain
change would be, and answers like `GET`. `POST /api/gpu/{id}/revert` (this PC only, no body) writes back the values from
before at once and answers like the `PUT`. Both answer 409 when no change on that card waits: it was undone when the
time ran out, or kept already.

A write-back only counts when the driver took every value and the card reads back what was asked (within its step). If
the driver refuses or skips a value, or the card reads back something else, the card is listed under `revert_failed`, by
GPU id: `{"error": "Core clock offset: …", "tries": 1, "retry_in_s": 4.8}`. It may still have the values tried. The
service tries again by itself after 5 s, then 30 s, then 2 minutes, and writes back only the values that didn't go back
yet. `retry_in_s` is `null` after the last try. When the service stops, it tries once more. Meanwhile:

- A change gets 409.
- `POST /api/gpu/{id}/revert` tries again at once, and answers 502 with why when it fails again.
- `POST /api/gpu/{id}/keep` leaves the card as it is and stops trying. Nothing is saved for "Apply at start".
- A reset that succeeds ends it too.

Before a change goes on trial, and before a profile's first preset on a card, the values to write back are written to
`gpu-journal.json` next to the configuration file. Keep, undo and a successful reset drop them. If the service was
killed, say, and starts again in the same boot, it finds them, writes them back first and says so in `journal_restored`
(`null` otherwise). A journal from an earlier boot is dropped, as the cards started at stock.

Changes, undos, resets, preset applies and profile switches on one card run one after the other.

`POST /api/gpu/{id}/reset` (this PC only, the body is optional) writes the driver's defaults for the values that differ
from them: the default power limit, offsets 0, no clock limit, AMD's stock voltage and fan settings. Then it reads the
card back, answers like the `PUT` and forgets that GPU's saved values.

- Values without a stated default are left alone. NVIDIA's target temperature gets the one read first in this boot.
- Values that can't be changed at all are left alone and listed in `skipped`.
- A reset isn't one change: each value that can go back does. Two things stay for safety: the clock limit while a raised
  offset didn't go back, and lowered clocks while the voltage didn't.
- A change on trial stays on trial when the reset couldn't write every value.
- With `{"factory": true}`, only where `factory_reset` is `true` (AMD), it runs AMD's own reset instead, which also
  resets AMD Software's fan, voltage and automatic tuning. The answer then has empty `results` and
  `"factory": {"ok": true}` or `{"ok": false, "error": "…"}`.

## At start and after sleep

`PUT /api/gpu` (this PC only) with `{"apply_at_start": bool}` (default off) answers like `GET`. With it on, Candela
writes the saved values once when it starts, on a thread that ends when done. After the wait at start (`start_delay_s`,
see [The start guard](#the-start-guard)) it tries at once. Cards not found yet, after a driver update for example, are
tried again after 15 s and then after another 45 s.

It writes only values the card doesn't have already. Values that no longer fit the card, or need administrator rights
Candela doesn't have, are skipped and logged. A card's saved values are one change, as in `PUT /api/gpu/{id}`: when the
driver refuses one, the others are written back and the card stays as it was. A raised NVIDIA offset is never written
without the clock limit saved with it, and a lowered AMD voltage never without the lower clock saved with it (logged).

NVIDIA resets its values when the PC restarts or the driver reloads, and AMD keeps its own tuning in AMD Software.

`{"apply_after_sleep": bool}` in the same `PUT` (default off) is about waking from sleep or hibernation. The stock
clocks always go back first then (see [The crash check](#the-crash-check)). With this setting on, Candela afterwards
writes the saved values again by itself instead of asking. It waits `start_delay_s` after the wake for the driver to
settle and goes through the same steps as "Apply at start": the made-with check, the start switch, the crash check, one
change per card, and the watch window of `start_window_s`. A driver reset, a lost card or a driver install in that
window switches both settings off, and `start_off` says why.

It does nothing for a card a profile's preset is on, one held by a search, or one whose stock didn't go back.
`after_sleep` is what it did after the last wake: `{"at_ms", "applied": bool, "text"}`, or `null` before the first. When
it didn't apply, the card's `stock_back` note says why in `detail` and the page asks as without the setting.

## The start guard

The start guard is a set of checks around "Apply at start":

- The wait: the thread writes only `start_delay_s` (20 s) after the service starts, so that the driver can settle.
  Profiles' presets wait for it. After the wait, and before each further try, it looks again: a card is left alone when
  "Apply at start" was switched off, its saved values changed or were reset, it has a note or a change on trial, or
  "GPU to stock" was asked meanwhile (also on a card that was already at stock).
- Made with: Candela notes the driver version and the card (name, PCI ids) with the saved values (`"made"` in the `gpu`
  settings, by GPU id), with each preset and with each tuning result. Values made with another driver or on another card
  aren't written. `stock_back` then has a note with `cause` `driver_changed` (below) and the page asks. Saved values
  from before Candela noted drivers count as made with the current driver and card.
- The watch window: before anything is written, the cards and an open window are noted in the crash check's file. For
  `start_window_s` (60 s) afterwards a driver reset, a lost card or a driver install on those cards switches "Apply at
  start" off. So does a start that finds the file of an earlier boot with the window still open, because the PC went
  down within it.
- The lock-out: each start that finds the file of an earlier boot in which "Apply at start" wrote counts for its cards
  (`start_unclean`, by GPU id). At the second count "Apply at start" is switched off. A clean end of such a boot clears
  the count.
- Once "Apply at start" was switched off, `apply_at_start` is `false` and `start_off` says why:
  `{"reason", "at_ms", "cards"}`. The setting stays off until the user turns it on again (`PUT /api/gpu` with
  `{"apply_at_start": true}`), which clears `start_off` and the counts (kept in `gpu-start-guard.json` next to the
  configuration file). `apply_after_sleep` is switched off along with it.
- The start switch: `candela --no-gpu-apply`, or a file named `no-gpu-apply` (or `no-gpu-apply.txt`) next to the
  configuration file (`start_switch_file`), which can be made from Windows' Safe Mode. No GPU values go on a card at
  that start, neither from "Apply at start" nor from profiles' presets. `start_switch` says why (`null` when off) and
  `start_skipped` starts with "the start switch is on". The setting itself doesn't change.
- `watching`: the crash watcher runs. It does while the stability test module is installed, and whenever Candela has
  tuned values on a card (below).

## The crash check

The crash check keeps "Apply at start" from putting the PC into a crash loop. While values Candela applied are on a
card, `gpu-applied.json` next to the configuration file records the PC's boot. That covers values applied at start or by
hand (a change on trial once kept). A clean end of the service and the end of the Windows session remove the file.

- A file left from an earlier boot means the PC went down with the values on: a crash, a freeze, a power cut. That start
  applies nothing and says why in `start_skipped` (and `gpu_start_skipped` in `GET /api/status`). The next start applies
  the values again.
- A file from the same boot means that only the service restarted, and changes nothing.

Cards with tuned clocks are the exception in both cases: stock goes back on them, and "Apply at start" waits for the
user's answer.

An applied "Efficient" result on NVIDIA is a clock limit plus a positive core offset. After a driver reset, a wake from
sleep or a lost card the limit may be gone while the offset stays, and NVML can't tell. So stock goes back on a card
with tuned values after certain events. Tuned values are the core and memory clock offsets, the core clock limit and the
voltage, from the Performance page (saved or on trial) or a profile's preset. The events are:

- Every GPU event of the stability test module's crash watcher: an NVIDIA Xid, a Windows TDR, an amdgpu reset or fault,
  a wedged card. Hardware errors and the PC's own shutdowns don't count.
- The PC wakes from sleep.
- A card is lost under the stability test.
- Candela starts and finds the crash check's file, because the service or the PC stopped with the values on.
- A driver was installed or the card restarted: the driver version changes between two readings, the card is missing
  from the readings and comes back, or the logs say so.
- "GPU to stock" (below).

The crash watcher runs whenever tuned values are on a card, with or without the module. Without it, the watcher only
reads the logs and makes no crash records or extra readings. An event that names no card counts for every card with
tuned values. A card the automatic tuning holds is left to the search, which puts stock back itself.

Only the tuned values are written: the offsets to 0 first, then the clock limit, each read back. A change on trial is
dropped without writing its values back, but its other values, such as a power limit, go back as on undo. The driver may
still be coming back, so the service tries at once and then again after waits of 5 s, 20 s and 60 s (at start: 15 s and
45 s).

Nothing is applied again by itself: "Apply at start" and profiles leave the card alone until the user answers. Only
`apply_after_sleep` changes that, after a wake. `stock_back` in `GET /api/gpu` has a note by GPU id, kept in
`gpu-stock-back.json` next to the configuration file across restarts:

```js
"stock_back": { "nvml:GPU-0a1b2c3d-…": {
  "card_name": "NVIDIA GeForce RTX 3090", "cause": "driver_reset",
  "heading": "Stock clocks are back after a driver reset; apply again?",
  "detail": "NVIDIA Xid 13 on 01:00: graphics engine exception",
  "at_ms": 1765000000000, "restored": true,
  "values": { "core_offset_mhz": 90.0, "core_clock_max_mhz": 1950.0 } } }
```

- `cause`:
  - `driver_reset`, `device_lost`, `resume`, `start`, `driver_install` and `device_restart`: the events above.
  - `emergency`: "GPU to stock".
  - `voltage_above`: see [The voltage while tuned values are on](#the-voltage-while-tuned-values-are-on).
  - `tuning`: a search of the automatic tuning couldn't put stock back at its end, and Candela tries again.
  - `driver_changed`: nothing was written. The card's saved values, or with `preset` that profile's preset, were made
    with another driver or card, and `heading` names the change ("driver 560.94 → 566.03", "a different card"). They
    stay off the card until the user answers in one of the ways below.
- `restored`: `false` when stock couldn't be put back. `error` then says why, and so does the heading ("Stock clocks
  couldn't be put back after …"). The next event tries again.
- `values`: the card's saved values to apply again. The page's "Apply again" sends them as a `PUT /api/gpu/{id}` with
  its usual warnings and trial. It is empty when nothing was kept.

The user can answer a `driver_changed` note in three ways:

- "Apply anyway" is `POST /api/gpu/{id}/accept-driver`. The driver and card now count as theirs, for the saved values
  and every preset of the card. The page then applies the saved values through its usual trial, and a profile applies
  its preset by itself. The request answers like `GET`, or 409 when no such note waits.
- "Re-run the confirmation" uses `confirm`: `{"record_id", "goal"}` of the tuning result holding the values, for
  `POST /api/gpu-tune/start`. It is there only while the module is installed.
- `keep-stock`, as for every other note.

A `PUT /api/gpu/{id}` (or a preset applied) with any of the tuned values, or a reset, answers any note.
`POST /api/gpu/{id}/keep-stock` (this PC only, no body) keeps stock: it forgets the card's saved clock and voltage
values, while its other saved values stay. It writes nothing and answers like `GET`, or 409 when the card has no note.

## The voltage while tuned values are on

Candela watches the voltage of an AMD card while values the automatic tuning found are on it, if the driver reports the
voltage. Values count as the tuning's when each is at stock or between stock and a search's result, so a proposal
lowered from it counts too. Values typed beyond a result aren't watched.

The ceiling is the highest voltage that search read at stock (`ceiling_mv` of the [result](gpu-automatic-tuning.md)).
The card is read every 0.5 s while such values are on it, and not at all otherwise. A voltage above the ceiling plus its
tolerance (the driver's voltage step, at least 6 mV) for more than 2 s puts stock back as above, once. The note has
`cause` `voltage_above`, the heading "Stock clocks are back: the voltage went above what this card uses at stock" and
the reading in `detail` ("1,093 mV at 2,480 MHz; at stock this card used at most 1,076 mV"). The page offers no "Apply
again" then: the same values would do it again.

NVIDIA cards aren't watched after a search. Their clock offset moves the clocks along the card's own voltage curve and
the clock limit only caps them. Besides, NVML reads no voltage, and reading NVAPI that often stalls games.

A stability test run with such values on the card holds every reading to the same rules as a
[search](gpu-automatic-tuning.md) and stops its step on the first one over. This goes for both vendors, where the
voltage is read.

## GPU to stock

`POST /api/gpu/stock` (this PC only, no body) puts every card back to stock now. A running search stops and puts its own
stock back. Every other card with tuned values Candela set, a change on trial, or values that aren't stock gets the
offsets to 0 first, then the clock limit, each read back. It also gets a `stock_back` note (`cause` `emergency`), so
nothing goes on again by itself. Power limits and fans stay.

Answers `{"cards": [{"id", "name", "ok", "error"?, "note"?}]}`. `note` is "already at stock", the search's, or what was
left as it is. A core voltage whose stock value the driver doesn't state (AMD on Windows) can't be put back. It is left,
lowered clocks are left with it, and the rest goes back. The card still counts as `ok`, and `note` and the `stock_back`
note's `detail` say to reset the voltage in AMD Software.

The same runs from quick control (`gpu_stock`), its global hotkey, the tray icon's menu ("GPU to stock") and the command
line. `candela gpu-stock [--config PATH] [--bind ADDR]` asks the running service. When none answers, it writes the cards
itself through the drivers, the offset first and then the limit. Its exit code is 0 when every card is at stock.

## In the settings file

The settings are
`"gpu": {"apply_at_start": false, "apply_after_sleep": false, "saved": {"<gpu id>": {"power_limit_w": 300.0, "core_offset_mhz": 150.0}}, "presets": {"<gpu id>": [{"id": "oc", "name": "OC", "values": {"core_offset_mhz": 150.0}}]}}`
in the configuration file. `PATCH /api/settings` doesn't take `gpu`: saved values are written to the card at the next
start, so they don't come from the network.

In demo mode virtual cards show up. `demo:gpu0` and `demo:gpu3` are NVIDIA-like and writable without administrator
rights. `demo:gpu1` is AMD-like: percent, experimental, needs administrator rights, no memory offset, a factory reset.
`demo:gpu2` is an AMD card with Linux's overdrive table, for the automatic tuning.
