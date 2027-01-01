# Modules and coding agents

This page is about which parts of Candela are installed, and about the one that has an API of its own: lights for coding
agents.

## Modules

Every kind of hardware Candela can drive is a module, which stands for a protocol (Corsair Lighting Node, ASUS Aura,
Lian Li's screens, ...). All modules are built into Candela. An installed one looks for its devices and drives them. One
that isn't installed neither looks for nor opens anything.

The setting `modules` says which are installed. While it isn't set (a new configuration, or one from before modules),
the first device search sets it to the modules whose hardware is connected or was before (devices and screens in the
settings). It adds the SMBus ones, whose devices can't be found without them: `asus_ene_gpu`, `asus_aura_gpu`,
`gigabyte_gpu`, `evga_gpu`, `galax_gpu`, `palit_gpu`, `asrock_gpu`, `pny_gpu`, `msi_gpu`, `colorful_gpu`, `zotac_gpu`,
`powercolor_gpu`, `sapphire_gpu`, `nvidia_illumination` and `corsair_dram`. HID LampArray, VIA and the motherboard's fan
headers (`superio`) are installed only by the user. After that nothing installs itself: hardware of a module that isn't
installed is pointed out instead.

The web interface and the service's messages call an installed module **on** and one that isn't **off**, because nothing
is copied or downloaded. The fields and states below keep their names.

`GET /api/modules`:

```json
{
  "modules": [
    { "id": "corsair_lighting_node", "name": "Corsair Lighting Node", "vendor": "Corsair",
      "about": "Corsair's controllers with LED channels, ...", "kind": "lighting",
      "category": "LED strips and controllers", "built_in": true, "installed": true,
      "devices": [ { "name": "iCUE LS100 Smart Lighting Kit", "vendor": "Corsair",
                     "vid": "1b1c", "pid": "0c1e", "tested": false, "found": true,
                     "features": ["Lighting"], "connection": "USB", "via": null } ],
      "connected": [ { "id": "corsair_lighting_node:1b1c:0c1e:...", "name": "iCUE LS100",
                       "kind": "led_strip", "setup": "ls100" } ],
      "found": 1, "adds": ["channels", "rules"], "components": 0, "rules": [] }
  ],
  "found": [
    { "module": "keychron_qmk", "module_name": "Keychron (QMK and VIA)", "vendor": "Keychron",
      "name": "Q6 HE 8K", "vid": "3434", "pid": "1060", "count": 1, "tested": false,
      "rule": null, "state": "not_installed", "device": null }
  ],
  "search": true,
  "decided": true,
  "experimental_drivers": false,
  "left_out": [
    { "vid": "1038", "pid": "150a", "module": "steelseries", "name": "QcK Prism Cloth",
      "why": "nobody knows whether the mat saves every colour" }
  ]
}
```

- `modules[].id`: the driver name that devices report as `info.driver` and start their ids with. Every driver in
  `GET /api/supported` has a module.
  - `devices` are the module's entries in `GET /api/supported`, with `features`, `connection` and `via` as they are
    there (for the search in the web interface).
  - `tested` means that the entry was confirmed on real hardware. The others are experimental, supported in theory:
    written from the protocol, and opened only with experimental drivers on.
  - `found` means that such hardware is connected.
- `kind`:
  - Drivers have `lighting`, `screen`, `fans` (fan headers without lighting: the motherboard's), `settings` (a device's
    own settings without lighting: a headset's) or `readings` (a device that is only read: a power supply).
  - The optional modules have `tool` (Device capture, Coding agents, the GPU stability test), `game` (`war_thunder`),
    `sensor` (`wireview`) or `mic_effect` (`wavelink`, `micfx`). No device search uses them or installs
    them. Their `category` is `Tools`, `Games`, `Sensors` or `Audio`. A sensor module's `devices` is its sensor source's
    entry in `GET /api/supported`. `wavelink` and `micfx` are listed only on Windows and in the demo, elsewhere only
    while they are on (so they can be turned off); the keyboard layouts' module only where it can work.
  - The Virtual cable (below) has `external`.
- `connected`: the devices (and screens, `kind: "lcd"`) open with the module now.
- `found`: how many of the module's devices the last search found. For `wavelink` it is 1 while Wave Link 3 is on this
  PC, else 0. Candela only checks whether its port file exists, and connects to nothing.
- `adds`: what can be added:
  - `channels`: fans and strips on its devices' channels or ports, set up on the device's LED layout.
  - `components`: fan types. The module's field `components` counts those that fit it.
  - `rules`: device rules for new USB ids. The module's field `rules` names the installed ones that open devices like
    its own. Each of `devices` says with `rule_like` whether a device rule may name it, and the rule editor offers only
    those. It has to be a HID device of this module whose driver doesn't run fans, a pump or power, or one whose driver
    gives a rule's device its lighting only (`candela_drivers::rules::may_be_like`).
- `found` (top level): the hardware on this PC that some module supports, as the last device search found it without
  opening anything. It goes by the ids in the USB device list, by the usage page of HID interfaces for entries that
  cover any product of a vendor, and by device rules. After those come open devices that no search finds (RAM and
  graphics cards on the SMBus, the wireless controller's fans).
  - `state`: `in_use` (open; `device` names it), `not_installed`, `experimental` (its driver is, and experimental
    drivers are off) or `not_open`. The last is installed but not open, perhaps because another program holds it, and
    the Devices page says why.
  - `count`: how many identical ones are connected.
- `search`: `false` while native drivers are off (`hid`, or `--no-hid`). Nothing is looked for then.
- `decided`: the setting `modules` is set.
- `left_out`: the USB ids the drivers leave alone on purpose (`candela_drivers::rules::never_opened`), which no device
  rule may take either. `name` is the model where the driver names one, else `null`; `why` is the driver's reason with
  "as above" spelled out and the protocol descriptions' section numbers left out. It is English. The search in the web
  interface shows such an id as one row, "Left out", with its reason and no device rule to make.

### The Virtual cable

The module `virtual_cable` (Windows and the demo only) is VB-Audio's VB-CABLE, which the stream mix can go into (see
[Audio mixes](audio-mixes.md)). It is another maker's driver with its own terms, installed with VB-Audio's own
installer. Candela never downloads, ships, installs or updates it. Nothing of it is in the setting `modules`, and
`PUT /api/modules/virtual_cable` gives 400 (`error`: VB-CABLE is installed with VB-Audio's own installer, ...).

It is listed last, with `kind` `external`, `category` `Audio` and `built_in` false. `installed` is true once Windows
lists VB-CABLE's endpoints, and `external` has what was found:

```json
{ "id": "virtual_cable", "name": "Virtual cable (VB-CABLE)", "vendor": "VB-Audio", "kind": "external",
  "installed": true, "found": 1, "…": "the other fields as any module's, empty",
  "external": {
    "state": "found", "url": "https://vb-audio.com/Cable/", "from": "VB-Audio",
    "gives": "The stream mix as a microphone of its own (\"CABLE Output\") in OBS, Discord and other programs.",
    "updates": "Updates come from VB-Audio's page; Candela doesn't look for them.",
    "cable": { "name": "VB-CABLE", "family": "vb_cable", "complete": true, "matched_by": "hardware_id",
               "playback": { "id": "{0.0.0.00000000}.{…}", "name": "CABLE Input (VB-Audio Virtual Cable)" },
               "recording": { "id": "{0.0.1.00000000}.{…}", "name": "CABLE Output (VB-Audio Virtual Cable)" } },
    "others": [ { "name": "VoiceMeeter VAIO", "family": "voicemeeter", "…": "…" } ],
    "error": null } }
```

- `external.state`: `found`, `incomplete` (only one of its ends is there) or `not_installed`.
- `cable` is VB-CABLE, and `others` are the other virtual cables found. Their `family` is `vb_cable_letter` for
  VB-Audio's A to D cables, `hifi`, `voicemeeter`, or `vb_audio` for another VB-Audio device.
- `error` is set when Windows couldn't list its sound devices.
- `matched_by` says how a cable was recognised. Candela looks at the sound adapter's hardware id first, read from the
  registry's device list: `VBAudioVACWDM` is VB-CABLE, and any id starting with `VBAudio` is VB-Audio's. Then it tries
  the adapter's own name ("VB-Audio Virtual Cable"), which renaming an endpoint doesn't change, and last the endpoints'
  names ("CABLE Input (…)"). The two ends are paired by their adapter.

Candela looks for cables again whenever the Modules page or the Audio page asks (at most every 2 seconds), so a cable
installed or removed shows at the next look. The Modules page asks again when its window gets the focus back.

`PUT /api/modules/{id}` with `{"installed": true}` installs a module, and Candela then looks for its devices.
`{"installed": false}` removes it: its devices go back to their own lighting, its screens to their own picture, and
nothing looks for them. The setting is saved, and devices are looked for again when it changes. The answer is
`{"module": {...}, "notes": [...]}`, the module as listed above and the notes of the device search. An unknown id gets
404, and other fields 422.

`GET /api/status` has two fields about modules:

- `modules_missing`: the found hardware whose module isn't installed, as
  `{ "module", "module_name", "vendor", "name" }`.
- `optional_modules`: the optional modules installed, tools included (such as
  `["war_thunder", "wireview", "wavelink", "micfx"]`).

### Optional modules

`war_thunder`, `wireview`, `wavelink` and `micfx` are off until installed. That also goes for a
configuration without `modules`, unless its settings use them (below). While one isn't installed, this is missing:

- War Thunder has no adapter, so it isn't in `GET /api/adapters` or `/api/games`. `GET /api/games/catalog` lists it with
  `source: "module"`. Its settings are left alone, and nothing polls its telemetry.
- WireView's readings, its `wireview.*` signals and its entry in Other lighting programs (`programs` of
  `GET /api/system`, `conflicts` of `GET /api/status`) are left out. The device search reports its USB id as off
  ("module is off").
- Wave Link's client doesn't run. Its routes and quick control's `wavelink_rearm` answer 404, all but
  `GET /api/wavelink`, and its hotkey action isn't listed (see [Elgato Wave Link](wave-link.md)).
- The Audio effects list no devices and take no change (see [Audio effects](audio-effects.md)).

Installing one also does this:

- `war_thunder` turns `games.war_thunder.enabled` on, and adds the default War Thunder reactions to the selected profile
  when it has no `wt.` reaction.
- `wireview` turns `sensors.wireview` on.
- `wavelink` starts its client at once. Removing it stops the client and closes its connection.

While `modules` is unset, an optional module the settings use counts as installed, and the first device search keeps it.
Configuration files of version 1 get the optional modules they use added to `modules` when they are read. The settings
use one when they have:

- War Thunder's player name or other setup
- a WireView port
- `wt.` and `wireview.` signals and events in profiles, thresholds, auto-profiles, the on-screen display, LCDs
  and fans
- Wave Link's settings (`wavelink`) changed from the defaults (Wave Link seen, effects remembered, a channel or input
  left out of re-arms, or `auto_rearm` off)
- a microphone in `micfx` with its effects on or its settings changed from Clean voice

## Coding agents

These are lights that show what coding agents such as Claude Code and Codex do. They work while the module
`coding_agents` is installed (the setting `modules`, changed on the Modules page). Until then the routes answer 404
`{"error": "the Coding agents module is off (Modules page)"}`.

Installing the module gives the active profile three reactions, unless it has some to `agents.` events. Each is a steady
colour on the keyboards (or on everything without one), held by the state's signal.

### The command

The agents tell Candela themselves, through the hooks in their own settings ([Claude
Code's](https://code.claude.com/docs/en/hooks), [Codex's](https://learn.chatgpt.com/docs/hooks)). The module's page
shows the lines for both. The hooks run

```sh
candela agent waiting|working|done|off [--name NAME]
```

The command reads the `session_id` and the `agent_id` (a sub-agent's, in Claude Code) of the JSON object the agent writes
to its standard input, and keeps or sends nothing else of it. Then it posts the state to this account's running service. It waits at most 0.3 s for its input and 0.8 s
for the service.

It prints nothing and always ends with exit code 0, also when Candela isn't running, the module is off or the arguments
are wrong. Only in a terminal does it say how the arguments go. On Windows the hooks run `candelaw.exe agent …`, which
shows no window and is done at once.

| State | Claude Code | Codex |
| --- | --- | --- |
| `working` | `UserPromptSubmit`, `PostToolBatch` | `UserPromptSubmit`, `PostToolUse` |
| `waiting` | `PermissionRequest`, `PreToolUse` of `AskUserQuestion`, `Notification` of `permission_prompt`, `elicitation_dialog`, `elicitation_url_dialog` and `agent_needs_input` | `PermissionRequest` |
| `done` | `Stop`, `StopFailure` | `Stop` |
| `off` | `Interrupt`, `SessionEnd`, `SubagentStop` (the sub-agent's state alone) | `Interrupt`, `SessionEnd` |

Neither agent has an event for a permission that was given, so `waiting` lasts until the step ends. The line for
`SubagentStop` came on 2026-12-31: the module's page says to paste the lines again. Older lines keep working, and a
sub-agent's state then lasts until the main agent's turn ends.

`POST /api/agents` is what the command sends:

```json
{ "state": "waiting", "name": "Claude", "session": "0d3c…", "agent": "a91f…" }
```

- `state`: `waiting`, `working`, `done`, or `off` (the session ended).
- `name` (up to 40 characters, "Agent" without one) and `session` (up to 128) together are one session, and each session
  has its own state. `agent` (up to 128, none for the main agent) is a sub-agent of the session, with a state of its own:
  the session shows its most urgent one, as `GET /api/agents` lists it. A sub-agent's `off` ends its state; the main
  agent's `done` or `off` ends those of all its sub-agents.
- The answer is the state that shows now, `{"state": "waiting"}`. `waiting` comes before `working` and `working` before
  `done`. It is `null` without a session.
- A session without news is forgotten 60 minutes after it said `waiting`, 30 after `working` and 5 after `done`. At most
  64 are kept.
- The signals `agents.waiting`, `agents.working` and `agents.done` are 1 for what shows and 0 for the others. Without a
  session there are none.
- Events of the same names, with the agent's name as `text`, come when what shows changes. They also come (without a
  text) when a profile with such a light starts to run, or a light is changed, while its state lasts.
- Paired computers may post a state too, for an agent that runs there. They get 403 while an alert that may shut down or
  suspend this PC watches one of these signals (as for `POST /api/signals`).

`GET /api/agents`:

```json
{ "state": "waiting",
  "agents": [ { "name": "Claude", "state": "waiting", "for_s": 12 } ],
  "lights": { "profile": "Default", "devices": ["corsair-k70:1b1c:1b4f"],
              "waiting": { "enabled": true, "color": "#ffb000" },
              "working": { "enabled": true, "color": "#005aff" },
              "done": { "enabled": true, "color": "#00ff50" } },
  "command": { "program": "C:\\Program Files\\Candela\\candelaw.exe", "windows": true } }
```

- `lights`: the active profile's reactions to the three events (`devices` `null`: all).
- `command`: the program the hooks run; `null` for other computers.

`PUT /api/agents/lights` changes the lights, only what the body has:
`{"waiting": {"enabled": true, "color": "#ffb000"}, "devices": null}`. A state without a light gets one when it is
turned on. An animation chosen in Lighting stays. The answer is `lights`, 400 when the profile has no room for another
reaction, or 422 for other fields.
