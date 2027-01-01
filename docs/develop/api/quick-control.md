# Quick control, hotkeys and the tray

One list of simple actions, and what uses it: the command line, hotkeys, the tray icon, the Stream Deck, Home Assistant.

## Quick control

The global hotkeys, `candela do` on the command line, the Stream Deck plugin (`integrations/streamdeck/`) and Home
Assistant all use the same actions, so they behave the same: the lighting on and off, its brightness, a saved look, a
profile, the cooling profile, a graphics card's preset, the PC's volume and song, the microphone, a mixer channel, Wave
Link's re-arm, the monitors' brightness, the on-screen display and a shutdown called off. The values these show come
from here too.

### Asking

`GET /api/quick` answers with the current state. With `?sensors=cpu.temp,coolant` (up to 32 names, joined by commas) it
has the values of those too:

```json
{ "lighting": true, "brightness": 0.6, "profile": "Gaming", "profiles": ["Calm", "Gaming"],
  "cooling": "quiet",
  "cooling_profiles": [ { "id": "quiet", "name": "Quiet" }, { "id": "balanced", "name": "Balanced" },
                        { "id": "performance", "name": "Performance" }, { "id": "custom", "name": "Custom" } ],
  "sensors": [
    { "name": "cpu.temp", "signal": "cpu.temp", "label": "CPU", "value": 54.2, "unit": "°C", "text": "54 °C" },
    { "name": "coolant", "signal": "aio.coolant_temp", "label": "Coolant", "value": 31.46, "unit": "°C",
      "text": "31.5 °C" } ] }
```

- `lighting`: the brightness is above 0; off is brightness 0.
- `cooling`: the preset that every fan and pump Candela controls has. It is `"custom"` when they differ (or one has a
  fixed speed or a curve), and `null` when Candela controls none.
- `sensors`: a signal's name (`cpu.temp`, `sensor:<id>`; see [Signals](signals.md#signals)), or `coolant`.
  - `coolant` is the coolant temperature wherever it comes from: an AIO's own `aio.coolant_temp`, else a temperature
    sensor named for the coolant or the liquid, as fan control's safety finds it.
  - `value` is `null` and `text` `"–"` when the signal has had no value for 5 seconds.
  - `text` is rounded for people: whole numbers, one decimal for the coolant and currents, two for volts.

With `?sound=true` it has the PC's sound too, as Home shows it. This is for this PC only, as changing the sound is.
Other computers get `"sound": null`, and their asking starts nothing.

```json
{ "sound": { "volume": { "level": 0.4, "muted": false },
             "song": { "title": "Teardrop", "artist": "Massive Attack", "playing": true, "art": "5f3a" } } }
```

- `volume`: the default output's, 0 to 1; `null` where it can't be read.
- `song`: from the app the media keys control; `null` when none has one. `art` is the key of its cover
  (`GET /api/media/art?v=<key>`), or `null`. Asking counts as a use of the song: it is watched while somebody asks.

### Doing

`POST /api/quick` with `{"action": …}` does it and answers like the `GET` (without `sensors`), with what it did in
English as `done` (`"Profile: Gaming"`):

| `action` | Does |
| --- | --- |
| `lighting_toggle` | Off when on, else back on. |
| `lighting_on` | Back to the brightness it had before it went off (full when unknown); nothing when on. |
| `lighting_off` | Brightness 0. The brightness before is kept for `lighting_on` (`lighting_restore` in the configuration). The web interface's sun button and the tray icon's Lighting use these two, so every place brings back the same brightness. |
| `brightness_up`, `brightness_down` | Up to the next 10 % (from off, 10 %); down to the 10 % below, 5 % at least. |
| `brightness` with `"value"` (0 to 1) | That brightness. |
| `profile_next`, `profile_previous` | The next or previous profile by name, going round. |
| `profile` with `"name"` | That profile; 404 when there is none. |
| `cooling` with `"preset"` | `quiet`, `balanced` or `performance` on every fan and pump Candela controls. `custom` brings back what each ran before the first of them (404 when none has anything to go back to). |
| `cooling_cycle` | Quiet, Balanced, Performance, Custom (only while a channel has something to go back to), then Quiet again. |
| `wavelink_rearm` | Switches Elgato Wave Link's effects that should be on off and on again (see [Elgato Wave Link](wave-link.md)). 409 while Wave Link isn't connected, 404 while the Wave Link module isn't installed. |
| `gpu_stock` | "GPU to stock": every graphics card's clocks back to stock, the offsets first (`POST /api/gpu/stock`). This PC only. |
| `gpu_preset` with `"card"` and `"preset"` | That preset of that graphics card, for good. Nobody is at the page to keep or undo it, so its values must have been applied there and kept before, on this driver ([`kept`](gpu-presets.md)). Otherwise 409 with why not. |
| `look` with `"name"` | A saved look over the profile's lighting, as quick lighting is. It stays until it is asked for again, another one is, or the profile changes. |
| `volume` with `"value"` (0 to 1) | The default output's volume; muted or not stays. 400 outside 0 to 1. |
| `mute` with `"on"` | The default output muted, or not. |
| `volume_up`, `volume_down`, `volume_mute` | What a keyboard's volume keys do, to the default output: louder also turns a muted one on. |
| `media_play_pause`, `media_next`, `media_previous` | What the media keys do, in the app they control. |
| `microphone_toggle` | Windows' default microphones muted, or on again. |
| `microphone_talk` | Hold to talk: the microphone is on while the key is down. Only a hotkey can (400). The microphones it mutes are first written to `hold-to-talk-journal.json` next to the settings; they are on again when the hotkey goes, the service stops or the session ends, or at the next start after a crash. One that was muted before stays muted. |
| `mixer_mute` with `"channel"` and `"mix"` (`both`, `stream`, `monitor`; `both` when left out) | A channel of Audio mixes muted there, or heard again. |
| `monitor_brightness_up`, `monitor_brightness_down` | Every monitor that answers up to its next 10 %, or down to the 10 % below. 0 % is a monitor's darkest, not off. |
| `monitor_brightness` with `"value"` (0 to 1) | Every monitor that answers to that. 400 outside 0 to 1. |
| `display_toggle` | The on-screen display hidden or shown again, or switched on when it is off. |
| `key_press` with `"keys"` | Presses that key (`F5`, `Shift+M`, `Escape`) and holds it for as long as the hotkey is held. Only a hotkey can (400). See [Pressing a key](#pressing-a-key). |
| `cancel_shutdown` | Calls off a shutdown or sleep that an alert counts down to; 409 when there is none. |

The volume and the song are Windows'. The answer is 409 where they can't be changed (no output, nothing playing, another
system). Candela never changes the volume by itself and saves nothing of it. In demo mode the volume's actions change
only what the demo shows, and the song can't be controlled (409).

The brightness is saved as `PATCH /api/settings` saves it.

A cooling profile changes only the channels Candela runs itself (a fixed speed, a preset or a curve). It never takes
over a channel Candela leaves alone or has handed back to the motherboard, unlike the Cooling page, which asks first.
Pumps get their own preset of the same name, which keeps the pump's minimum. 404 when Candela controls no fan or pump.
Each channel keeps what it ran before the first cooling profile (its mode and preset, as `before_profile` in the
configuration) until its mode or preset is set again otherwise; `custom` brings that back, and a shared curve deleted
meanwhile gives way to the next one it follows, or to its own points. Channels the running profile sets stay as it
sets them: `done` names them (`"Cooling: Quiet; “Gaming” keeps Pump"`).

Paired computers may use the profile actions, as they may `POST /api/profiles/{name}/activate`, with the same limit: 403
when the switch changes fans, graphics cards, monitors or mice. The others are this PC's (403 to other computers). 422
for an unknown action.

### Every action

`GET /api/quick/actions` lists every action there is something to do with on this PC, with what can be chosen for it
now, for a page or a plugin to offer:

```json
{ "actions": [
  { "id": "lighting_toggle", "group": "lighting", "name": "Lighting on/off", "needs": [], "repeats": false,
    "key_only": false },
  { "id": "brightness", "group": "lighting", "name": "Brightness", "needs": ["value"], "repeats": false,
    "key_only": false, "number": { "field": "value", "min": 0, "max": 1, "step": 0.05 } },
  { "id": "profile", "group": "profiles", "name": "Profile", "needs": ["name"], "repeats": false,
    "key_only": false, "choices": [ { "set": { "name": "Gaming" }, "label": "Gaming" } ] } ] }
```

- `group` is `lighting`, `profiles`, `cooling`, `graphics`, `sound`, `pc` or `keys`.
- `needs`: the fields that go with the action. `choices` have the fields to `set` (a graphics card's with the card as
  `detail`).
- `repeats`: holding its key goes on. On a numbered button of a stick or a button box (`stick`, `controller`) one press
  goes 10 steps at most and stops once a step changes nothing, as their switches may stay on.
- `key_only`: only a hotkey can.

### On the command line

`candela do ACTION [VALUE…]` does the same through the running service: `candela do lighting_toggle`,
`candela do profile Gaming`, `candela do brightness 30` (percent). `candela do --list` shows every command there is on
this PC.

On Linux this is the way to have hotkeys, because a program can't register keys itself there: set the command as a
shortcut in the desktop's keyboard settings.

`--config PATH` and `--bind ADDR` say which service, and `--` ends the options, for a name that starts with dashes. The
exit code is 0 when it was done, 1 when not (with why), and 2 for a command that can't be read.

The listed commands have names in quotes, so that a shell takes them literally. Some names can't be written that way:
those with a control character, and on Windows also those with a double quote, `$`, `%` or a backtick. Their command is
left to be typed: `candela do profile NAME`.

### Sensors

`GET /api/quick/sensors`: what a key, the tray icon or Home Assistant can show, with the values now. The coolant comes
first (when there is one), then the common signals that have a value, then every sensor under its hardware.

```json
{ "sensors": [
  { "name": "coolant", "label": "Coolant", "group": "Common", "unit": "°C", "text": "31.5 °C" },
  { "name": "cpu.temp", "label": "CPU", "group": "Common", "unit": "°C", "text": "54 °C",
    "description": "CPU temperature" },
  { "name": "sensor:lhm/nvme0/temp", "label": "Composite Temperature", "group": "Samsung SSD 990 PRO",
    "unit": "°C", "text": "41 °C" } ] }
```

## The monitors' brightness

This is the brightness in the monitors' own menus, set over their cables with DDC/CI (Windows). The sliders under the
row at the foot of the sidebar, the actions above and [profiles](profiles.md#monitors) all set it here.

`GET /api/displays/brightness`:

```json
{ "supported": true, "monitors": [
  { "id": "\\\\?\\DISPLAY#DELA0F8#5&1b2c3d4&0&UID4353#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
    "name": "AW3423DW", "hdr": false, "level": 70, "error": null },
  { "id": "\\\\?\\DISPLAY#GSM7706#5&1b2c3d4&0&UID4357#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
    "name": "Television", "hdr": false, "level": null, "error": "the monitor doesn't answer" } ] }
```

- `level`: in percent, whatever scale the monitor has. It is `null` while it isn't known. `error` then says why, or is
  `null` when nobody has asked the monitor yet.
- `hdr`: HDR is on. Many monitors then ignore their brightness.
- `supported`: `false` where it can't be set at all (not on Windows).
- `?fresh=false` gives what the service knows, without asking the monitors. Other computers always get that.

`PUT /api/displays/brightness` with `{"id": "…", "level": 60}` sets one monitor, or without an `id` every one that
answers. It answers like the `GET` once that is done. 400 above 100, 404 for a monitor that isn't there, 409 when it
doesn't answer. This PC only.

- A monitor may be slow, or never answer. Each is asked on a thread of its own, and whoever asks waits 3 seconds at
  most. A monitor whose call takes longer is asked nothing more until that call comes back.
- A monitor may store every value it gets. So a change is one write and nothing is faded. While a slider moves, a
  monitor gets a value every 250 ms at most: the newest one.
- Some monitors wake up when they are asked anything. So nothing is asked regularly. A value is read when a page shows
  it and it is older than 5 seconds, and before a step when it is older than 30 seconds.
- Left out are laptops' own panels, monitors that mirror each other (they can't be told apart), and contrast.

## Hotkeys

A hotkey is a key, or a button of the mouse or of another device, that does one of quick control's actions from any
program (Windows). Hotkeys are set on the Keybinds page; there is none at first. One key does one thing; one thing may
have several keys.

The service registers the keys with `RegisterHotKey`, on a thread of its own, together with the on-screen display's key.
They are not a keyboard hook. So they work whatever window is in front, with or without administrator rights on either
side, and also while the Candela app is closed. What a key does runs elsewhere, so a slow action never holds up the next
key, and "GPU to stock" waits for nothing. A key that another program has is tried again every minute.

A key is written as `Ctrl+Alt+G`, `Win+Shift+F9`, `Ctrl+Alt+Up`, `Alt+NumpadPlus` or `F13`: the modifiers in this order,
then the key by the name Windows has for it with the keyboard layout in use. So Ctrl+Shift+Z is the key labelled Z on a
German keyboard too, where that key is in another place than on an American one. Keys whose label depends on the layout
have neutral names (`Oem3`), and `sign` says what stands on them (`Ö`). The names of the mouse's buttons, of other
devices' buttons and of the keys that only a keyboard tells of are below.

`GET /api/hotkeys`, with `?language=de` for `last.text` in that language (`en`, `de`, `fr`, `es`, `pt-BR`):

```json
{ "supported": true, "note": true, "talk_muted": false, "admin": false,
  "hotkeys": [
    { "id": "k1", "key": "Ctrl+Alt+Oem3", "sign": "Ö", "do": { "action": "profile", "name": "Gaming" },
      "name": "Profile: Gaming", "what": "Gaming", "on": true, "state": "works",
      "types": [], "last": { "at": 1798028400, "ok": true, "text": "Profile: Gaming" } },
    { "id": "k2", "key": "Ctrl+Alt+Q", "sign": null, "do": { "action": "gpu_stock" }, "name": "GPU to stock",
      "what": null, "on": true, "state": "taken", "types": [ { "text": "@", "language": "de-DE" } ], "last": null } ],
  "display": { "key": "Ctrl+Shift+O", "sign": null, "on": false, "state": "off" } }
```

- `do`: what `POST /api/quick` takes. `name` and `what` (the profile, the look, how bright) are English; the web
  interface has words of its own for each action.
- `state`:
  - `works`: it can be pressed. For a mouse button that is while the service looks at the buttons.
  - `off`: switched off. It keeps its key from nobody.
  - `gone`: the profile, the look or the module it is for isn't there. The hotkey comes back with it.
  - `same_key`: another one before it has the key.
  - `taken`: another program has it.
  - `no_keyboard`: only a keyboard tells of this key, and none that has it runs.
  - `no_device`: the device of a numbered button isn't plugged in or can't be read.
  - `starting`: not registered yet.
  - `unreadable`: written by hand into the settings.
  - `unsupported`: not on Windows, where hotkeys are kept and do nothing.
- `device`: for a numbered button, what its device is called; `null` otherwise.
- `types`: the characters nobody can type any more while this is a hotkey, on the keyboard layouts of this account.
  AltGr is Ctrl+Alt to Windows, so Ctrl+Alt+Q takes `@` away from a German keyboard.
- `last`: what it did last since the service started, or why not; `at` in seconds since 1970.
- `note`: whether what a hotkey did shows on the screen for a moment (`PATCH /api/hotkeys` with `{"note": false}` turns
  that off). It is a card of the display's notifications layer and appears in that layer's place, even while the layer
  or the display is off. Exclusive fullscreen covers it.
- `talk_muted`: hold to talk keeps the microphone muted, and every key for it is on a device that is gone. Candela
  leaves it muted and shows one note; `POST /api/quick` with `{"action": "microphone_toggle"}` turns it on.
- Hold to talk asks whether its key is down once as it is pressed, before the microphone opens. When the key reads up
  then, Windows hides it (a window with administrator rights is in front, and the service has none): that press works
  as an on/off switch, the next one mutes again, and the first time a note says so.
- `admin`: whether the service has administrator rights (Windows; null elsewhere). Without them, the hotkey dialog
  says that hold to talk works as a switch over a window that has them.
- `display`: the on-screen display's key. It is set with `PUT /api/osd`.

Everything below is for this PC only. The first three answer like the `GET`, once Windows has taken or refused the keys
(up to 2 seconds).

- `POST /api/hotkeys` with `{"key": "Ctrl+Alt+G", "do": {"action": "profile", "name": "Gaming"}}` adds one (`on`: `true`
  unless said otherwise). At most 64.
- `PATCH /api/hotkeys/{id}` with any of `key`, `do` and `on` changes one.
- `DELETE /api/hotkeys/{id}` removes one.
- 409 when another hotkey or the display has the key. With `"replace": true` that hotkey goes, or the display is left
  without a key.
- 404 for a hotkey, a profile or a look there isn't. 422 for a body of the wrong shape.
- 400 for a key that can't be one. A key set before one of these rules goes on working.
  - One that types something without Ctrl, Alt or Win, and one like Insert without any modifier.
  - F12, which Windows keeps for debuggers, and Windows' own (Alt+Tab, Ctrl+Alt+Delete, Alt+F4, Win+L).
  - Pause or Scroll Lock with Ctrl: the keyboard sends Break instead, so the key never comes.
  - A turn of a dial for `microphone_talk`, which has to be held.
  - The left or right mouse button.

`POST /api/hotkeys/check` says what a pressed key is and what there is to say about it. The body is the key as a browser
saw it, `{"code": "Semicolon", "ctrl": true, "alt": true, "shift": false, "win": false}`, or `{"key": "Ctrl+Alt+Q"}`.
`code` is `KeyboardEvent.code`, the place on the keyboard; the service knows what is there with the layout in use.
`except` is the id of the hotkey it is for, which may have the key already.

With `"press": true` the key is one for a hotkey to press. The answer is then `key`, `sign` and `problem`, which is
`unpressable` (no key of an ordinary keyboard, or one Windows keeps for itself), `own` (one of Candela's own hotkeys) or
`null`.

```json
{ "key": "Ctrl+Alt+Oem3", "sign": "Ö", "problem": null, "used_by": null, "types": [], "common": false,
  "taken": false, "heard": null, "device": null, "shared": false }
```

- `problem`: why it can't be a hotkey: `types`, `alone`, `debugger`, `windows`, `break` (as above) or `unknown` (no key
  Candela knows, with `key` `null`).
- `used_by`: the hotkey that has it (`id`, `do`, `name`, `what`; `id` `osd` for the display). `taken`: another program
  has it.
- `common`: most programs do something with it themselves (Ctrl+C).
- A digit of the number pad is another key to Windows while Num Lock is off (Numpad1 is End, Numpad2 Down …). A hotkey
  on one registers that key with the same modifiers too while Num Lock is off (on, it stays free for other programs),
  unless another hotkey has it: then `num_lock` (`{"key": "Ctrl+End", "name": "Next profile"}`) says that it works with
  Num Lock on only.
- `heard`: `null` for a key Windows knows. For one that only a keyboard tells of, whether one does now; for a numbered
  button, whether its device can be read now.
- `device`: what the device of a numbered button is called.
- `shared`: a button of the mouse, a stick or a gamepad, which the program in front gets too. It takes nothing from
  anyone, so `types`, `common` and `taken` say nothing for it.
- `games`: what the key or the mouse's button does in the games on this PC whose keys were read, three games at most:
  `[{"id": "war_thunder", "name": "War Thunder", "actions": ["Bail out"]}]` (see [Game keys](keyboards.md#game-keys)).
  It is left out when no game has the key.
  - Only a binding of exactly this key with exactly these modifiers counts.
  - `actions` has six at most. `more` says how many the game has besides, and is left out when none.
  - One look at the games' files serves the checks of the next 5 seconds, as the dialog checks at each press.

`POST /api/hotkeys/pause` with `{"seconds": 20}` lets go of every key for that long (at most 60; 0 ends it), so that a
page can be told a key that is a hotkey already.

### Keys that only a keyboard tells of

While Candela lights a Corsair keyboard, its extra keys do nothing of their own: the keyboard tells the program that
lights it, and Windows never hears of them. Candela can use them as hotkeys (Windows; experimental, as the driver is).
It listens only while a hotkey has such a key or a page waits for one, and only to these keys.

Their names, with or without modifiers in front, are `G1` to `G18`, `M1` to `M3`, `MacroRecord`, `Profile`,
`Brightness`, `WinLock`, `GameMode`, `StreamDeck`, `Copilot`, `Logo`, `DialLeft`, `DialPress` and `DialRight`. The media
keys as the keyboard tells of them are `KeyboardMute`, `KeyboardVolumeDown`, `KeyboardVolumeUp`, `KeyboardPrevious`,
`KeyboardPlay`, `KeyboardNext` and `KeyboardStop`. `GET /api/keyboards` says which ones a connected keyboard has.

`POST /api/hotkeys/heard` with `{"seconds": 20}` (at most 60) waits for one of them, as no browser sees it pressed. It
answers `{"key": "Ctrl+G1"}`, or `{"key": null}` when there was none. Meanwhile such a key does nothing else.

### Buttons of other devices

Sticks, throttles, pedals, button boxes and gamepads of any maker have numbered buttons (Windows), and so does a Stream
Deck Candela shows something on. They are `Button1` to `Button128`, `Hat1Up` (`Right`, `Down`, `Left`), and for a Stream
Deck's knobs `Dial1Left`, `Dial1Press` and `Dial1Right`. The device follows, as in `Button5@3344-0194-1a2b3c4d`: its USB
vendor and product id, and a short number of its own where two of a kind can be told apart. Modifiers of the keyboard
can stand in front. `GET /api/keyboards` lists the devices with their keys (`controllers`).

The service reads such a device only while a hotkey has one of its buttons or a page asks, and never writes to it. A
Stream Deck's keys come with the connection its pictures go through. A game goes on seeing the buttons. Axes and
triggers aren't buttons, and a switch that is on when the device is opened is no press.

`POST /api/hotkeys/pressed` with `{"seconds": 20, "after": 41}` waits until one of these keys, or of those only a
keyboard tells of, is pressed or let go:
`{"count": 42, "last": "Button5@3344-0194-1a2b3c4d", "down": ["Button5@3344-0194-1a2b3c4d"]}`. `count` is what to ask
with next (without `after`, the next change counts). `last` is the key pressed last, and `down` has those held now. What
a key is for happens all the same.

### Pressing a key

`{"action": "key_press", "keys": "Shift+F5"}` has a hotkey press another key, with `SendInput`. It takes a key as
hotkeys are written, and also `Escape`, `CapsLock`, `NumLock` and a modifier alone (`ShiftLeft`, `ControlRight`, …).

The key goes down with the hotkey and up with it, with its own modifiers. Those of the hotkey are let go meanwhile;
others that are held stay. A turn of a knob is a short press. Windows drops the key for a program with administrator
rights when the service has none.

The arrows, Insert, Delete, Home, End, Page Up, Page Down, Print Screen, Pause and Num Lock go out with their own scan
codes and the extended flag where they have one, not with those of the numeric pad. The service counts the keys it
holds: two hotkeys that press the same key, or share Shift, let go of it with the last one, and a key it holds sets off
none of its own hotkeys (Shift+F5 while a button presses F5 and Shift is held). A key-up sent while the permission
prompt or the lock screen is in front goes out again once the desktop is back, if the key is still down. The web
interface offers `key_press` on a keyboard's key only without modifiers, as the keyboard's repeats would reach the
program in front; one made before goes on working.

400 for a key nothing can press (a button, a key only a keyboard tells of, Ctrl+Alt+Delete, Win+L) and for one of
Candela's own hotkeys.

### Buttons of the mouse

The wheel's press and the two side buttons of any mouse can be hotkeys, alone or with modifiers in front: `MouseMiddle`,
`MouseBack` and `MouseForward`. `Mouse3`, `Mouse4` and `Mouse5` are read as these, and written as these. The left and
right buttons are refused (400), as every program needs them; the wheel's turns aren't keys.

`RegisterHotKey` takes keys only. So while a hotkey has such a button, and only then, the service asks Windows for the
three buttons about every 10 ms (`GetAsyncKeyState`; no hook). A press is a button going down, with the modifiers held
exactly as the hotkey has them. A very short click counts too, and holding a button doesn't repeat. The program in front
gets the click as well: "back" still goes back in a browser.

`microphone_talk` on a button mutes again when the button is up, when the hotkey changes or goes, while hotkeys pause,
and when the service stops. `key_press` lets go of its key then.

## Temperatures in the tray

The Candela app's tray icon (Windows) shows the chosen values in its tooltip: by default the CPU, GPU and coolant
temperatures, those there are. It can also draw one value as the icon itself, like HWiNFO's tray icons (off by default).

The app draws them, and the service runs nothing for this. The app asks `GET /api/tray` only when `GET /api/status` says
one is on (`tray`). It does so with its other questions every 10 seconds and when the pointer is on the icon, and every
3 seconds while a value is the icon.

`GET /api/tray`:

```json
{ "tooltip": true, "sensors": [], "icon": "gpu.temp", "defaults": ["cpu.temp", "gpu.temp", "coolant"],
  "lines": ["CPU 54 °C", "GPU 49 °C", "Coolant 31.5 °C"],
  "icon_value": { "name": "gpu.temp", "label": "GPU", "value": 49.0, "unit": "°C", "text": "49",
                  "tooltip": "GPU 49 °C" } }
```

- `sensors`: the values in the tooltip, in order; empty for `defaults`. `lines`: the tooltip's lines now, without values
  that have none.
- `lines`, `icon_value.label`, `.text` and `.tooltip` are in the interface's language, with its decimal mark
  (`"Kühlmittel 31,5 °C"`). A sensor's own label stays as the sensor names it. `GET /api/quick` keeps the English names.
- `icon_value.text`: what fits a 16-pixel icon (`"54"`, `"105"`, `"4.8k"`). It is `null` while there is no value, and
  the app then shows Candela's own icon.

`PUT /api/tray` (this PC only) takes any of `tooltip` (`true` or `false`), `sensors` (up to 6 names; `null` or `[]` for
the defaults) and `icon` (a name; `null` or `""` for none) and answers like the `GET`; 400 for anything else.
