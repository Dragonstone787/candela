# GPU presets

A preset is a named set of values for one card (by GPU id), like the user modes of a card maker's tuning tool. `presets`
in `GET /api/gpu` lists them by GPU id, including those of cards that aren't there now:

- "Default" (`"builtin": true`) comes first: the card's defaults, as Reset writes them.
- Then the user's presets, each with its `values` (the fields of `PUT /api/gpu/{id}`).
- `used_by`: the profiles that apply the preset.
- `problem`: why its values don't fit the card any more (after a driver update, say), or `null`.
- `made_with`: the driver and card it was made with (`{"driver", "card", "ids"}`), or `null` before it was first
  stamped. A preset is stamped when it is saved, changed or applied and kept.
- `made_differs`: what changed since (the driver, the card), or `null`.
- `kept`: whether these values were applied to the card and kept.
  - `true`: they were. A hotkey, quick control and a profile have no trial, so they only apply a preset with `true`.
  - `false`: the preset was saved from the sliders or a request, or imported, or its values changed since. It becomes
    `true` when the preset, or the same values on the page, is applied and kept, or applied without a trial. A preset
    saved from values the user kept has `true` at once.
  - `null`: unknown, for a preset from an old settings file that a profile applies. The profile goes on doing so, and
    hotkeys leave it alone.
  - A preset that comes with an imported setup has `false`, whatever its file says, unless this PC has the same preset
    already. The card's saved values from such a file become the preset `"Imported"`, which has `false` too.

Every request is from this PC only, and answers `{"presets": [the card's list], "preset": {the one changed}}`:

- `POST /api/gpu/{id}/presets` with `{"name"}` saves the card's values now: every value Candela can change on it. With
  `"values"` too, it saves those, checked against the card's limits as a change would be.
  - Names are 1 to 40 characters, unique on the card (ignoring case), and not "Default".
  - The id comes from the name (`OC +150` → `oc-150`) and stays when the preset is renamed.
  - A card keeps at most 20 presets.
  - 400 for a bad name or bad values (an unknown field, a value the card doesn't offer or out of its range, none at
    all), 404 for an unknown card, 422 for other keys.
- `PUT /api/gpu/{id}/presets/{preset}` changes a preset:
  - `"name"` renames it.
  - `"values"` replaces its values, or `"current": true` takes the card's values now (not both).
  - Other values take `kept` away, unless the card has the new ones, kept. A profile that applies the preset gets the
    new values once they are kept.
- `DELETE /api/gpu/{id}/presets/{preset}` deletes it. Profiles that apply it stop doing so, and `"unlinked"` names them.
  The card keeps the values it has.
- `POST /api/gpu/{id}/presets/{preset}/apply` applies it as a change. The preset's values go through the same checks as
  `PUT /api/gpu/{id}`, with `{"confirm_s": 15}` for a trial. The body is optional and takes only `confirm_s`. The answer
  is as for the `PUT`, with `"preset"` and `"trial"`.
  - `default` applies as a reset (`POST /api/gpu/{id}/reset`).
  - 400 for values that don't fit the card.
  - 403 for a card that needs administrator rights Candela doesn't have.
  - 409 while a change waits to be kept (without `confirm_s`) or a write-back failed.
- `default` can't be changed or deleted (400). An unknown preset gets 404.

`profile_presets` says what profiles' presets did to each card, by GPU id: the `profile`, the `preset` and its `name`,
and the `state`:

- `applied`: the preset's values are on the card.
- `changed`: values were changed on the Performance page since. Those stay.
- `waiting`: a change on the Performance page waits to be kept.
- `skipped`: the preset wasn't applied. That's so after a crash, while the start switch is on, while a `stock_back` note
  waits, when the preset was made with another driver or card (the note asks), or when it was never applied and kept
  (`kept`).
- `failed`: the card refused, and `error` says why.
- `restore_failed`: the values from before couldn't be written back yet. Candela tries again every 30 seconds.

The crash check counts a profile's preset on a card like values applied by hand.

## Import from other programs

MSI Afterburner's and ASUS GPU Tweak III's saved profiles become presets. Their files are only read, never written
(read-only, with full sharing; a file caught while its program saved it is read once more after a second). The programs
are never started or stopped.

On Windows Candela looks in Afterburner's `Profiles` folder in `MSI Afterburner` under Program Files (and Program Files
(x86)), and in GPU Tweak III's `TuningProfiles` folder in `ASUS\GPUTweakIII`. Elsewhere only a `folder` named in the
request is searched, and the page doesn't offer the import. Both routes work from this PC only (403 otherwise).

- `GET /api/gpu/import` (`?folder=` adds one more folder or file):
  `{"available", "searched", "cards", "unmatched", "reapply"}`.
  - `available`: Windows. `searched`: the folders looked in. `reapply`: the sentence for the page that those programs
    put their own values back each time they start.
  - `cards`: per card `{"gpu", "name", "profiles", "notes"}`. Afterburner files are matched by the PCI ids and place in
    their name (the bus number there is decimal: `BUS_10` is "0a:00.0"). When none is at the card's place, the files of
    the same ids come, newest first, with a note. AMD cards are matched by their ids only, because the AMD driver
    doesn't tell Candela the bus.
  - Each profile has:
    - `program` (`afterburner` or `gpu_tweak`), `program_name`, `path`, `file` and `modified` (seconds since 1970).
    - `set`: `Startup` or `Profile1` … `Profile5`. For GPU Tweak III it's the profile's place in the file, `"0"` for the
      first, or `null` for a file that can't be read.
    - `label`: "Slot 1", "Applied by Afterburner at its start", or GPU Tweak III's mode name.
    - `at_start`.
    - `fit`: for Afterburner `place`, `moved` or `ids`. For GPU Tweak III `folder` (the card's ids are in the card
      folder's name), `only` (the only card) or `chosen` (an exported file offered to every card).
    - `importable`, `why_not`, `translation` and `notes`.
  - Empty sets (a slot never saved, the start-up set while Afterburner applies nothing at start) aren't listed.
  - `translation` has:
    - `values`: the preset's values, in `PUT /api/gpu/{id}`'s fields. `core_clock_max_mhz: null` is no limit.
    - `lines`: each value with `setting`, `field`, `value`, `unit` and `from`, what in the file it comes from.
    - `skipped`: `{"what", "why"}` for a voltage raise, fans, or a value outside the card's limits, which is never
      clamped.
    - `notes`.
    - `curve`: `shape` (`uniform`, `flattened` or `shaped`), `flat_mhz`, `knee_mv`, `offset_mhz`, `stock_from`,
      `stock_at_knee_mhz`, `faster_below` and `least_below` (`{"mhz", "mv"}`: below the knee Candela's curve runs the
      card faster than the file's), `best_mhz` and `warning`.
    - `refused`.
  - Units: Afterburner's kHz become MHz. Its memory offset counts half the effective rate, so +1000 MHz there is +2000
    here. Its power limit (percent of the default on NVIDIA) becomes watts.
  - Afterburner's curves: a flattened curve becomes a core clock limit at its flat clock, together with the offset that
    brings the card's stock curve to it at the knee. A shaped curve becomes the one offset that keeps every point at or
    below the file's, with no limit.
  - GPU Tweak III's profiles also have:
    - `builtin_mode` (Default, OC or Silent mode), `exported` and `model_match` (the file's model text names this card).
    - `read`: what the file says (`element`, `model`, `gpu_clock_mhz`, `memory_clock_mhz`, `power_target_pct`,
      `temp_target_c` as the file has them, `curve` as `[mV, MHz]` pairs, `curve_mode`, `exchanged`, `curve_problem`,
      `unreadable`, `never`), or `problem` when the file can't be read.
  - Of a GPU Tweak III profile only the V/F curve is translated, and only with its curve switch on. That works as for
    Afterburner's (a flat top as a clock limit and an offset). A file that holds the curve's voltages and clocks
    exchanged (made for GPU Tweak III's import by another tool) is read the right way round, with a note. The slider
    values are never translated: what GPU Tweak III stores there isn't confirmed yet. The curve needs the card's stock
    V/F curve, which Candela doesn't read yet, so for now `why_not` says so.
  - `unmatched`: files that are no card's here (`{"path", "program_name", "why"}`).
- `POST /api/gpu/import` with `{"gpu", "path", "set", "name"}` (and the `folder` of the `GET`, when it came from there)
  reads the set again, translates it for the card now and saves it as a new preset. Nothing is applied, and the preset
  isn't `kept` until the user has applied and kept it.
  - For a GPU Tweak III file, `set` is the profile's number from the `GET`, and the card is one the file was offered to.
  - The answer is that of `POST /api/gpu/{id}/presets`, with `translation`.
  - 400 for a set that can't be imported, another card's file or a bad name. 404 for a file the search doesn't find or
    an unknown card.
