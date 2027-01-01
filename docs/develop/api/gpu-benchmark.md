# GPU benchmark

The benchmark measures what a graphics card does, for example before and after an undervolt, a preset or a new driver.
It is part of the module `gpu_stability` (the [GPU stability test](gpu-stability-test.md)). While the module isn't
installed, every route answers 404. Every route is this PC's only (403 from another computer, even paired).

- **It writes nothing to a card.** It notes which values were on it (`values`). Tests in the service and in the crate
  `candela-gputest` fail on any call that could change a card.
- **One run at a time**, shared with the stability test and the automatic tuning: each answers 409 while another runs.
  `live` of `GET /api/gpu-test` and `GET /api/gpu-tune` is `null` while a benchmark runs.
- Heat, a fault of the card's driver in the logs, a card that went away and the voltage watch of tuned values end it, as
  they end a test. The temperatures are the test's `limits`. The result is then `failed`, with the parts measured so far
  and no score.
- There are two kinds: Candela's own (`kind` `candela`) and installed programs (`program`). Only results of the same
  `kind`, `program.id` and `version` may be compared.
- With `--demo` the page has made-up results. Its own benchmark takes a quarter of the time, and programs only pretend
  to open.

## Candela's benchmark

It does the same work on every card and every day, as fast as the card can. Sizes, seeds and shaders are fixed, and
nothing is fitted to the card's speed. It runs in a process of its own (`candela gpu-bench-worker`; code:
`crates/candela-gputest/src/bench.rs`).

It takes 96 seconds: 20 s of warm-up, then four parts of 19 s. The first 7 s of each part don't count, because a card's
power control needs some seconds with a new load. The 12 s after them are measured.

| Part | `id` | Work | Unit |
| --- | --- | --- | --- |
| Rendering | `render` | 36,000 textured, partly see-through triangles in 3840 × 2160 | fps |
| Memory | `memory` | 512 MB read and written again and again | GB/s |
| Ray tracing | `rays` | 1920 × 1080 with up to 8 bounces | fps |
| Computing | `compute` | arithmetic on floats | TFLOPS |

- Every picture and every result is compared with the card's own from the start. The first wrong one ends the run as
  `failed`, without a score.
- `score` is the geometric mean of the parts, each divided by what the reference card does, times 10,000. The reference
  is an RTX 3090 at stock (350 W).
- A card without ray tracing runs the other three parts. Its results have `version` 2 instead of 1, so they aren't
  compared with results that have it.
- If you change the work, take new version numbers. A test holds a fingerprint of everything the card is given.

## Installed programs

| `id` | Program | `mode` |
| --- | --- | --- |
| `furmark2` | FurMark 2 | `itself` |
| `3dmark` | 3DMark | `you` |
| `superposition` | Unigine Superposition | `you` |
| `heaven` | Unigine Heaven | `you` |
| `valley` | Unigine Valley | `you` |
| `cinebench` | Cinebench | `you` |
| `q2rtx` | Quake II RTX | `you` |

- With `mode` `itself`, Candela starts the program's test, which ends by itself. With `you`, Candela opens the program
  and the user starts its test there.
- Programs are found in Steam's library folders, in Windows' list of installed apps and in the folder their setup
  suggests, never by searching the disk. Outside Windows none is found. Nothing is downloaded or installed.
- They are opened by Explorer as the signed-in user, without administrator rights.
- FurMark 2 runs its one-minute test at 2560 × 1440. It refuses a test larger than the screen, and Candela then starts
  the one at 1920 × 1080, or at 1280 × 720. Such a result has `version` 2 or 3 instead of 1, and `why` says it.
- Recording starts when the program draws and, for `you`, keeps the card busy. It ends with the program or with Stop,
  and after 30 minutes at the latest. For `you`, moments in which the card was mostly idle (menus, loading) don't count.
  The first and last 2 seconds of a recording of 15 s or more never do.
- The frames come from the on-screen display's counter, which counts the window in front. Without the counter `low_1` is
  `null`, `fps` is what FurMark wrote into its own list of results (`_scores.csv` in its folder) or `null`, and `why`
  says so. Cinebench draws no frames on the screen, so its result only has the power and the temperatures.

## Asking

`GET /api/gpu-bench`:

```js
{ "cards": [ { "id": "nvml:GPU-0a1b2c3d-1111-2222-3333-444455556666", "name": "NVIDIA GeForce RTX 3090",
               "can": true, "why": null } ],
  "seconds": 96,
  "running": null,
  "programs": [ { "id": "furmark2", "name": "FurMark 2", "found": true, "mode": "itself",
                  "website": "https://www.geeks3d.com/furmark/", "picture": null }, … ],
  "results": [ { "id": "20261225-101112-123", "at": 1797502272123,
                 "card": "nvml:GPU-0a1b2c3d-1111-2222-3333-444455556666", "card_name": "NVIDIA GeForce RTX 3090",
                 "kind": "candela", "program": null, "version": 1, "driver": "621.47", "name": "",
                 "values": { "kind": "tuning", "name": "Efficient", "text": "+90 MHz · 1950 MHz" },
                 "state": "done", "why": null, "score": 10040.0,
                 "parts": [ { "id": "render", "name": "Rendering", "value": 175.0, "unit": "fps", "power_w": 301.2 }, … ],
                 "fps": 175.0, "low_1": null, "seconds": 48.0, "power_w": 292.4, "score_per_w": 34.34,
                 "clock_mhz": 1893.0, "volt_mv": 906.0, "temp_c": 68.0, "hotspot_c": 79.0, "vram_c": 84.0,
                 "pin_a": null, "limited": false, "energy_wh": 3.9 }, … ],
  "results_unread": null }
```

- `cards[].can` and `why`: whether Candela's own benchmark can run on the card, and why not.
- `seconds`: how long Candela's own benchmark takes.
- `results`: the newest first, 200 at most (`gpu-bench/results.json` next to the configuration file).
- `results_unread`: `null`, or `{ "kind", "detail" }` when the saved results aren't shown. `set_aside`: the file was
  damaged, is kept as `results.json.bad`, and a new one begins. `newer`: a newer version of Candela wrote it; it is left
  as it is and no result is kept until that version is back. `unreadable`: it can't be read or set aside. `detail` is
  the error in English.
- The values of a result are averages over the measured `seconds`. Only the temperatures and `pin_a` (the current on the
  busiest pin of the power plug, where a sensor reads it) are the highest. What a card doesn't report is `null`.
- `values.kind`: `stock`, `tuning` (an automatic tuning's result, `name` is its goal), `preset`, `manual`, or `other`
  (another program's, or changed while it ran).
- `limited`: the card was at its power limit for at least half of the time.
- `state`: `done`, `stopped` or `failed`. A run stopped before its first part isn't kept. `why` says why it failed, or
  what is missing from it.
- `program`: `{ "id", "name" }`, and `version` where its installation states one.
- `score` and `score_per_w` are `null` for programs and for runs that didn't end.

While one runs, `running` is:

```js
{ "id": "20261225-101112-123", "card": "nvml:GPU-…", "kind": "candela", "program": null,
  "state": "running", "part": "render", "part_name": "Rendering", "elapsed_s": 41.5, "total_s": 97.0,
  "live": { "fps": 174.9, "power_w": 321.0, "clock_mhz": 1790.0, "temp_c": 77.0 } }
```

- `state`: first `starting`. Candela's own benchmark is then `warming` and `running`. A program is `waiting` (it's open,
  the user starts its test) and `recording`. Both end with `finishing`.
- `program` is the program's id here (`"furmark2"`), not `{ "id", "name" }` as in a result. Its name and `mode` are in
  `programs`.
- `total_s` is `null` for programs, because Candela can't know how long their test takes.

## Starting, stopping, results

- `POST /api/gpu-bench/start` with `{"card": id}` runs Candela's own benchmark, with
  `{"card": id, "program": "furmark2"}` an installed one. It answers `{"running": …}`.
  - 400: the card can't be measured (with the reason) or the program isn't installed.
  - 404: no such card or program.
  - 409: something runs already, the card is too hot, a pin of its power plug is above its rating or dead, or the
    program is open already (`itself` only).
- Heat, a pin of the power plug and a fault of the driver end a benchmark as they end a [stability
  test](gpu-stability-test.md). The result is `failed`, with the reason in `why`. The run's readings are in
  `GET /api/gpu-test/samples`.
- `POST /api/gpu-bench/stop` ends the run and answers `{"stopping": true}`. Candela's own is `stopped` then. The
  recording of a program whose test the user started is `done`. One that Candela started is `stopped`, and the program
  is asked to close.
- `PUT /api/gpu-bench/results/{id}` with `{"name": "Before the undervolt"}` names a result (60 characters at most; an
  empty name takes it away) and answers `{"result": …}`.
- `DELETE /api/gpu-bench/results/{id}` deletes one.

If Candela or the PC goes down during a benchmark, there's a `failed` result with the reason at the next start.
