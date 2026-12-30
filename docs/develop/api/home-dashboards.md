# Home's dashboards

The dashboards are the tabs of Home, the web interface's start page (`#/home/<id>`). Each one is made of sections of
cards. The web interface draws them, and the service checks them and keeps them in the configuration file
(`dashboards`). The **Overview** is always there and always first. Until it is edited it is `auto` and has no sections:
the web interface builds it from the hardware this PC has.

The service also takes and keeps the layouts `pc` (the picture of the PC with readings beside it) and `controls` (a
column of controls for each part), and tiles that go with them, for apps that use them. The web interface shows only the
sections, and only the cards it knows.

`GET /api/dashboards`:

```json
{ "version": 1,
  "dashboards": [
    { "id": "overview", "name": "Overview", "auto": true, "sections": [] },
    { "id": "desk", "name": "Desk", "sections": [
      { "id": "main", "title": "Temperatures", "span": 2, "show": "always", "cards": [
        { "id": "cpu-temp", "type": "gauge", "w": 1, "h": 2, "reading": "cpu.temp" },
        { "id": "stat:sensor:nvml/gpu0/clock_memory", "type": "stat", "w": 2, "h": 2,
          "reading": "sensor:nvml/gpu0/clock_memory" },
        { "id": "device:kb", "type": "device", "w": 4, "h": 2, "reading": "openrgb:0" } ] } ] },
    { "id": "pc", "name": "My PC", "layout": "pc", "sections": [], "pc": [
      { "id": "cpu", "type": "readings", "side": "left", "device": "aio:pump",
        "readings": ["cpu.temp", "cpu.load"] },
      { "id": "game", "type": "game", "side": "right" } ] },
    { "id": "board", "name": "Controls", "layout": "controls", "sections": [],
      "columns": ["lighting", "fans", "gpu", "sound", "screens"] } ],
  "limits": { "dashboards": 16, "sections": 16, "cards": 48, "cards_total": 160, "name": 40, "w": 8, "h": 6,
              "readings": 8, "beside": 8 },
  "types": ["quick", "alerts", "gauge", "stat", "meter", "fans", "pump", "gpu-fans", "curve",
            "power", "pins", "gpu-preset", "effect", "device", "temperatures", "gpu", "game",
            "lighting", "sound", "screens", "readings"],
  "layouts": ["tiles", "pc", "controls"],
  "beside": ["readings", "fans", "game"],
  "columns": ["lighting", "fans", "gpu", "sound", "screens"] }
```

- A dashboard: `id` (1 to 40 letters, digits, `-` or `_`; it goes in the address), `name` (1 to 40 characters), `auto`
  (the Overview only), `layout` (one of `layouts`), and what each layout shows: `sections`, `pc` and `columns`.
  - Without `layout`, a dashboard keeps the one it has, and a new one gets `tiles`.
  - `sections`, `pc` and `columns` are kept whatever the layout, so changing it loses nothing. `pc` and `columns` are
    left out for a layout the dashboard never had.
- `pc`: at most 8 cards beside the picture, each with `id`, `type` (one of `beside`), `side` (`left` or `right`),
  `device` (the lighting device its line goes to; left out: no line) and `readings` (at most 8 signals).
- `columns`: the control board's columns in order, each at most once.
- A section: `id` (as a dashboard's, unique on its dashboard), `title` (at most 40 characters, may be empty), `span`
  (the tracks of the grid it wants: 2 or 4), `show` (`always`, `game`: while a game runs, `alert`: while an alert is
  on), `cards` and `equal` (every card a tile of one size, whatever its `w` and `h`; left out: no).
- A card: `id` (at most 160 characters, unique on its dashboard), `type` (one of `types`), `w` (columns of its section's
  grid, 1 to 8, or `"full"`), `h` (rows, 1 to 6) and `reading`.
  - `reading` is for the cards of one reading or one thing. It is a signal, a pump's `device/channel` or a lighting
    device's id. Signals are for example `cpu.temp`, `sensor:<id>` and `coolant`, and also the web interface's own
    `memory` and `whole-pc`.
  - A card whose reading or device this PC doesn't have is not shown. In edit mode the web interface says "No data".
- Card types:
  - `stat` and `gauge` show one reading, `meter` the memory, and `pins` the 12V-2x6 connector's currents.
  - `curve` shows the cooling presets and `gpu-preset` the graphics presets.
  - `temperatures`, `gpu`, `game`, `lighting`, `sound` and `screens` are tiles of what this PC has of it. `readings` is
    a tile of the card's own `readings` (at most 8 signals).
  - `quick` was Home's Now card (profile, lights, brightness, presets). Those are the sidebar's now. The web interface
    shows a saved `quick` card as the cooling presets (`curve`), or not at all on a dashboard that already has a `curve`
    card.

`PUT /api/dashboards` with `{"version": 1, "dashboards": [...]}` replaces them all and answers like `GET`. `version` may
be left out, but another number gives 400.

A dashboard sent without `layout` keeps the layout, `pc` and `columns` saved under its id, so a page from before there
were layouts loses nothing. The Overview is put first, and put back as `auto` when it is left out. `[]` goes back to the
automatic Overview alone. Fields the service doesn't know are dropped.

These give 400, and nothing is saved:

- a dashboard, section or card over the limits, or a size outside the grid
- an unknown card type or column
- an id used twice, an empty name or a control character in text
- `auto` on another dashboard than the Overview

A body of the wrong shape gives 422.

Any computer that may use the API may change the dashboards, a paired phone too, because they are how Home looks and not
settings of this PC. Open pages hear of a change (`dashboards`, see [Live updates](README.md#live-updates)).
