# Keyboards and keyboard layouts

What the keys of a keyboard do, which letters Windows makes of them, and what they do in games.

## Keyboards

The Keybinds page gets its devices here: the keyboards with their keys, and the mice, sticks, gamepads and Stream Decks
beside them.

`GET /api/keyboards`:

```json
{ "keys": { "KeyY": { "key": "Z" }, "BracketLeft": { "key": "Oem1", "sign": "Ü" }, "…": {} },
  "keyboards": [
    { "id": "hid:3434:1061:…", "name": "Q6 HE 8K", "connected": true, "keeps_keys": true, "size": "100", "iso": true, "has_fn": true,
      "extras": [ { "name": "F13", "code": "F13", "side": "top_right" } ] },
    { "id": "hid:1b1c:1b7d:…", "name": "K100 RGB", "connected": true, "keeps_keys": false, "size": "100", "iso": false, "has_fn": true,
      "extras": [ { "name": "G1", "key": "G1", "side": "left" },
                  { "name": "Dial", "key": "DialPress", "turns": ["DialLeft", "DialRight"], "side": "top_left" } ] } ],
  "mice": [
    { "id": "hid:0b05:1c0d:…", "itself": "asus:…", "name": "ROG Harpe II Ace", "connected": true, "settings": true } ],
  "controllers": [
    { "id": "3344-0194-1a2b3c4d", "name": "VPC Stick MT-50CM2", "kind": "stick", "keys": ["Button1", "Button2", "Hat1Up"] },
    { "id": "0fd9-0084-0a0b0c0d", "name": "Stream Deck +", "kind": "deck", "columns": 4, "keys": ["Button1", "Dial1Left"] } ],
  "stream_decks": [ { "id": "elgato:…", "name": "Stream Deck MK.2" } ] }
```

- `keys`: which key is at each place of a keyboard, with the keyboard layout in use. Places are named as browsers name
  them (`KeyboardEvent.code`). `key` is written as hotkeys are, and `sign` is what stands on the key where that name
  doesn't say. Places without a key that can be a hotkey are left out.
- `keyboards`: the keyboards Candela lists, also those behind a receiver.
  - `connected` is `false` for one that was unplugged, is off or in trouble.
  - `size` is how much of a full keyboard it has, in percent (`100`, `96`, `80`, `75`, `65`, `60`).
  - `iso`: it has the European shape, with a key beside the left Shift and a tall Enter.
  - `has_fn`: an Fn key stands where others have the right Windows key.
  - `extras`: the keys it has besides, with the side they are on (`left`, `top_left`, `top_right`). `code` is given
    where the PC knows such a key, and `key` (for a dial `turns` too) where only the keyboard tells of it (see
    [Hotkeys](quick-control.md#hotkeys)).

  All this is worked out from the names of the keyboard's lights and from the keys it tells of, and left out where they
  don't say.
- `keeps_keys`: the keyboard itself stores what its keys do, and Candela can change that.
- `mice`: the mice Candela lists, each once.
  - `itself` stays the same whether a mouse is connected by its cable or through its receiver. `id` is the way it is
    listed, which is the connected way where there is one.
  - `name` is the one the user gave it, else its own.
  - `settings`: its page has settings of its own (`#/devices/{id}/mouse`).

  Any mouse's middle and side buttons can be hotkeys ([Hotkeys](quick-control.md#hotkeys)), listed or not. A mouse's
  battery is on its device's page.
- `controllers`: the devices with numbered buttons ([Buttons of other
  devices](quick-control.md#buttons-of-other-devices)) that are plugged in.
  - `kind` is `stick`, `gamepad`, `controller` (throttles, pedals, button boxes), `deck` or `pedals` (a Stream Deck
    Pedal).
  - `keys` is what can be a hotkey, written there with `@` and the `id` after it.
  - `columns`: how a Stream Deck's keys stand.
- `stream_decks`: the Stream Decks Candela lists (the LCD screens of the `elgato_stream_deck` driver) and shows nothing
  on. Their keys are set in the Stream Deck app, with Candela's plugin.

### Keys stored in the keyboard

Keyboards with QMK firmware keep in their own memory what each key and each turn of the knob does, on several layers.
Candela can change that over the cable, on the Keychron and Lemokey boards whose shape it knows (511 product ids). The
change works on any computer, without Candela. The keyboard's own firmware writes it to the keyboard's settings memory;
the firmware itself is never written.

This is experimental and needs experimental drivers on, like the lights of these keyboards. `GET` is open to paired
computers; changing keys is for this PC only.

`GET /api/keyboards/{id}/keys` reads them from the keyboard anew (shortened):

```json
{ "name": "Keychron Q6 HE 8K ANSI knob",
  "board": { "width": 22.5, "height": 6.25,
             "keys": [ { "cell": "0.0", "x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0 } ],
             "knobs": [ { "cell": "0.13", "x": 14.0, "y": 0.0, "w": 1.0, "h": 1.0 } ] },
  "layers": [ { "role": "mac" }, { "role": "mac_fn" }, { "role": "windows" }, { "role": "windows_fn" } ],
  "in_use": 2,
  "map": { "0.0": [41, 1, 41, 1], "2.6": [28, 1, 28, 1] },
  "turns": [ [ [170, 169], [30760, 30759], [170, 169], [30760, 30759] ] ],
  "numbers": { "1": { "is": "below" }, "28": { "is": "key", "code": "KeyY" }, "41": { "is": "key", "code": "Escape" },
               "21025": { "is": "layer", "how": "held", "layer": 1 } },
  "offered": [ { "group": "typing", "numbers": [4, 5, 6] } ],
  "copy": { "at": 1798028400 }, "changed": [ { "at": { "layer": 2, "cell": "2.6" }, "first": 28 } ], "elsewhere": 0 }
```

- `board`: every key's place and size in key widths (`step` for a key with a step, `turn` in degrees), by its `cell`,
  the row and column of the matrix. A knob's `cell` is its press, where it has one.
- `layers`: `role` is `mac`, `mac_fn`, `windows`, `windows_fn`, `base`, `fn`, `empty` or `null` when nobody knows.
  `in_use`: the base layer the keyboard is on (its switch for Mac and Windows), if it says so.
- `map`: the number of each cell on each layer. `turns`: the numbers of each knob, on each layer, turned left and right.
- `numbers`: what those numbers do.
  - `{"is": "nothing"}`, or `"below"` (as on the layer below).
  - `"key"`: `code` is a place, and what it types is up to the PC's layout. `with` has the modifiers sent along.
  - `"tap_with"`, `"tap_layer"`, `"next_with"`, `"layer"` (`how`, `layer`), `"fn_pair"`, `"macro"` (`n`), `"named"`
    (`name`: `mac_control`, `light_next`, …) or `"unknown"`.
- `offered`: the numbers a key can be given, by group.
- `copy`: when Candela kept a copy of the keys, before its first change; `null` when it never changed one.
- `changed`: what is different now from that copy, with the number it had at `first`.
- `elsewhere`: how many keys differ from how Candela left them. Another program changed them, or a firmware update or a
  reset put them back. A change of other keys keeps them counted; only `keep` (or putting them back) ends that.

`PATCH /api/keyboards/{id}/keys` with `{"changes": [{"at": {"layer": 2, "cell": "2.6"}, "was": 28, "to": 29}]}` changes
keys. With `"at": {"layer": 2, "knob": 0, "turn": "left"}` it changes a turn of a knob. `was` is what the page showed
there: a key that does something else by now isn't touched (409). `with` (`["Ctrl", "Shift"]`; `right: true` for the
right-hand ones) puts modifiers in front of a plain key.

One key after the other is written and read back. The answer is the `GET`'s with `result`, which is
`{"written": 2, "error": null}` when all went well. When the keyboard didn't take a key, `error` has a `code`
(`changed`, `not_taken`, `refused`, `unchecked`, `device`) and `text`, and the keys before it are changed.

- `unchecked`: another program began to use the keyboard just after the key went out, so Candela couldn't read it back.
  The key is counted in `written`.
- `refused`: Candela didn't send the key. A key that hadn't gone out yet when another program began to use the keyboard
  gets this too, as nothing more is sent while that program uses it.

When another program came in between, the keys in the answer are what the keyboard had, with the changes that went out.
A `GET` once that program is closed reads them again.

When there is something to ask the user first, the answer is 409 with `warnings`, and nothing is changed. The same
request with `"sure": true` changes the keys. `why` in a warning is one of these:

- `no_way`: the last key that leads to `layer` goes.
- `dead`: the key is set to do what the layer below does, and there is nothing below, so it does nothing.
- `other_system`: the same, but the layer below is the other system's (the Mac's or Windows').
- `stuck`: the keyboard can stay on a layer without a way back.
- `leaves`: the keyboard leaves its cable, and Candela can't reach it any more.
- `system`: the whole keyboard changes to the Mac's or Windows' layers and stays there.
- `power`: the key switches the computer off or puts it to sleep.
- `windows`: Win with F13 to F24, which Windows uses itself.
- `typing`: the key changes a setting the keyboard keeps, and typing looks broken afterwards.
- `rollover`: the key changes how the keyboard sends its keys. Some old computers don't see it with full rollover.

Other errors:

- 400 for a key the keyboard doesn't have, for a device that keeps no keys, and for a number that is never given to a
  key (the bootloader, a reset of the settings, what Candela doesn't know).
- 404 when there is no such keyboard.
- 502 when it doesn't run, sleeps or doesn't answer, or another program uses it.
- 500 when the copy can't be written or used. Nothing goes to the keyboard then.

The copies are in `keyboards/` next to the settings, one file per keyboard. A file has the keys from before Candela's
first change (`first`, never replaced) and as Candela left them (`last`). The copies aren't part of an exported setup.

- `POST /api/keyboards/{id}/keys/restore` with `{"to": "first"}` writes back what differs from before Candela's first
  change, and with `{"to": "last"}` what differs from how Candela left it. It answers like `PATCH`; 404 without a copy.
- `POST /api/keyboards/{id}/keys/keep` with `{}` says that what the keyboard has now is right, though Candela left it
  otherwise (`elsewhere` becomes 0). Nothing is written to the keyboard.

## Game keys

The Games tab of the Keybinds page shows which keys a game has bindings for. Candela finds the file the game keeps them
in and reads it. Nothing is ever written to a game's file or into a game's folder.

Both routes are readable by paired computers, like `GET /api/keyboards`. No answer holds a path, since paths hold the
user's name: a file is named by its last part only.

A file is looked for when a page asks (or the hotkey dialog, below), and read again only when its time or size changed.
It is never read at intervals, and never because a game started.

Candela looks in the user's own folders, the game's folder and Steam's, with these limits:

- It never looks on a network share (on Linux, a folder mounted from NFS, SMB and the like), nor at anything in a Steam
  library on one.
- While Candela has administrator rights, it follows no link, nor a game's folder that is itself one.
- Files over 4 MB aren't read, nor files that hold far more than a game's do (more than 5,000 actions, 40 bindings of
  one action or 50 keys held together). Those are `cant_read`.

A game whose folder may be anywhere (Star Citizen) is found where its program runs from right now, where it was found
last time, by its launcher's records, or in the folders its installer suggests. The last place is kept in
`game-folders.json` in the account's local Candela folder, beside `instance.json`, and in no answer, problem report or
exported setup.

`GET /api/games/keys`: every game Candela has a description for, those on this PC first.

```json
{ "games": [
  { "id": "war_thunder", "name": "War Thunder", "state": "read", "experimental": true,
    "complete": false, "holds": "changes", "actions": 312, "bound": 290,
    "file": { "name": "machine.blk", "changed": 1798000000 } },
  { "id": "star_citizen", "name": "Star Citizen", "state": "read", "experimental": true,
    "complete": false, "holds": "changes", "actions": 41, "bound": 41,
    "file": { "name": "actionmaps.xml", "changed": 1798000000, "from": "PTU" } },
  { "id": "elite", "name": "Elite Dangerous", "state": "cant_read", "experimental": true,
    "error": { "text": "The file ends in the middle of a binding.", "line": 212 } },
  { "id": "minecraft", "name": "Minecraft", "state": "not_here", "experimental": true }
] }
```

- `state`:
  - `read`.
  - `no_file`: the game is on this PC, but its file with the keys wasn't found (never started, or kept elsewhere).
  - `cant_read`: found, but not understood. `error` has the `text` in English and the `line` where it is known.
  - `not_here`: the game wasn't found on this PC.
- `experimental`: nobody has compared what Candela shows with the game yet.
- `complete`, `holds`, `actions`, `bound` (how many actions have at least one binding), `file` (`changed` in seconds
  since 1970): only with `read`.
- `file.from`: which of several installs of the game the file is from. It is a word out of the game's fixed list (Star
  Citizen: `LIVE`, `PTU`, `EPTU`, `HOTFIX`, `TECH-PREVIEW`), never a folder name, and is left out for a game with one
  place. When there are several, the file that changed last is read.

`GET /api/games/keys/{id}`: one game, with its bindings.

```json
{ "id": "war_thunder", "name": "War Thunder", "state": "read", "experimental": true,
  "complete": false, "holds": "changes", "preset": "keyboard_shooter_ver3", "layout": null,
  "groups": [ { "id": "aircraft", "name": "Aircraft" }, { "id": "tank", "name": "Tank" } ],
  "actions": [
    { "id": "ID_BAILOUT", "name": "Bail out", "group": "aircraft", "changed": false,
      "bindings": [ [ { "key": "KeyJ" } ] ] },
    { "id": "ID_ROCKETS", "name": "Rockets", "group": "aircraft", "changed": true,
      "bindings": [ [ { "key": "ControlLeft" }, { "key": "KeyR" } ], [ { "mouse": "back" } ],
                    [ { "other": "Joystick 1, button 5" } ] ] },
    { "id": "ID_FLAPS", "name": "Flaps", "group": "aircraft", "changed": true, "bindings": [] }
  ],
  "unknown": 2,
  "file": { "name": "machine.blk", "changed": 1798000000 } }
```

- `complete`: every action of the game is there with what it does now. When it's `false`, no key can be said to be free.
  That is the case:
  - when the file holds only what the player changed and Candela has no defaults for the rest (War Thunder; Star
    Citizen, whose published defaults are of 3.23 and older);
  - when the file builds on a preset Candela doesn't read;
  - when only part of the game's bindings could be found;
  - when the file ends in the middle of a line (as one cut off does) or a key's line was too long to read;
  - when the file doesn't show that it holds every action (Minecraft before 1.21.11, without F3's keys).
- `holds`: what the game's file holds by its description, whatever this file turned out to be. `all` is every action
  with what it does, `changes` only what the player changed. It is always there beside `complete`. `complete` false with
  `holds` `all` means part of the file couldn't be read or isn't the whole of the game's keys.
- `preset`: what the file builds on, where it says, as a short name (letters, digits, `_`, `-`, `.`). `layout`: the
  keyboard layout the file names (`de-DE`), where it does. Both are `null` otherwise, also where the file has something
  else there (a path). Letters in a file that names keys by letter are placed by that layout, else by the one in use.
- `groups`: in the order to show them; an action's `group` is one of their ids or `null`.
- `actions`: in the file's order within a group.
  - `name`: from the game's description, else the id tidied (`v_toggle_scan_mode` gives "Toggle scan mode").
  - `changed`: the player set it; `false` for a default.
  - `bindings`: each a list of parts held together; `[]` for none.
  - `short`, where the description has one: a shorter name (8 letters at most, "Gas +") for a drawn key, where a word
    of `name` would be cut.

  An id, a name and the words of a part are 100 characters at most, an error's text 200. Longer ones are cut, ending in
  `…`.
- A part is one of:
  - `{"key": "<place>"}`, named as browsers name it (`KeyboardEvent.code`, as `keys` above).
  - `{"mouse": "<button>"}`.
  - `{"stick": {"device": "<name>", "button": 3}}`: a stick's or pad's button by its number on the device, 1 first;
    `device` is `""` where the file names none. War Thunder's sticks come so; the page says them in its own words.
  - `{"stick_axis": 2}`, `{"mouse_axis": 0}`: an axis by the game's number.
  - `{"code": 250}`: a key by the game's own number that Candela can't place (counted in `unknown`).
  - `{"other": "<words>"}`: anything else, to show as it is (another game's stick or pad button, "held", or a key name
    Candela doesn't know). Key names Candela doesn't know are counted in `unknown`.
- `mouse` is one of `left`, `right`, `middle`, `back` (the rear side button, Windows' X1), `forward` (the front one,
  X2), `wheel_up` (turned away from you), `wheel_down`, `wheel_left`, `wheel_right`, or `button4` and up.
  - `button4` and up name a button by its number, for one nobody can place. The built-in games don't need `button4` and
    `button5`; `button6` and up are buttons past the fifth.
  - Minecraft's old `key.mouse.2` and `key.mouse.3` count as names Candela doesn't know, because it isn't certain which
    buttons they are.
- With another `state` than `read`: the same fields, `actions` and `groups` empty, `error` as in the list. 404 for an id
  without a description.

The hotkey dialog's `POST /api/hotkeys/check` (see [Hotkeys](quick-control.md#hotkeys)) also answers `games`: what the
key does in the games on this PC whose keys were read. It has three games at most, with six actions each at most, and is
left out when no game has the key. Only bindings that are exactly the key and its modifiers count, so Ctrl+Alt+J doesn't
match a game's plain J. The dialog checks at each press, so one look at the games serves the checks of the next 5
seconds. The two routes above always look afresh.

With `--demo` both routes answer three made-up games, one complete, one with changes only and one whose file can't be
read, and no game of this PC.

`candela keys check GAME FILE [--layout TAG]` reads a file with a game's description (its id, or a description file) and
writes what it found. It is for comparing a file with the game and for writing descriptions. It reads only the files
named, and names them by their last part, like the answers.

## Keyboard layouts

These are Windows keyboard layouts of the user's own: a layout Windows has, with keys in other places. An example is the
US layout for programming on a German keyboard, with Y and Z where they are printed. Accent keys can type at once
instead of waiting for the next letter. Candela makes a layout of the same kind as Windows' own and puts it into the
user's list, where Win+Space changes to it. Windows does the typing, which goes on without Candela.

This is the **Keyboard layouts** module (`keyboard_layouts`; see [Modules](modules.md#modules)), for Windows on PCs with
an x64 processor. It is optional and off at first. Every route is for this PC only, and answers 404 while the module is
off. On other systems than Windows, `GET` answers `{"available": false, …}` and the others 400.

`GET /api/keyboard`:

```json
{ "available": true, "busy": false, "error": null,
  "layouts": [ { "id": "3f0c…", "name": "US on a German keyboard", "base": "00000409", "letters": "00000407", "swaps": [],
                 "accents_at_once": false, "language": "de-DE", "instead": false,
                 "state": "on", "languages": ["de-DE"], "moved": ["Y", "Z"], "known": true } ],
  "windows": [ { "id": "00000409", "name": "US", "mine": true, "usable": true } ],
  "languages": [ { "tag": "de-DE", "layouts": ["00000407"] } ] }
```

- `layouts`: Candela's.
  - `base`: the Windows layout it starts from.
  - `letters`: another one whose places the letters take.
  - `swaps`: pairs of keys that change places as well (`[["KeyY", "KeyZ"]]`).
  - `language`: the language of the user's list it goes under (`null`: the base's).
  - `instead`: it takes the base layout's place in that list.
  - `state`: `on`, `off` (on the PC, but not in this user's list), `changed` (the PC has it as it was before the last
    change) or `missing`.
  - `moved`: the characters of the keys that changed places.
  - `known`: it is in Candela's settings. One that isn't was made by another account, or before the settings were
    started anew.
- `windows`: the layouts Windows has. `mine`: the user's list has it. `usable: false`: Candela can't start from it
  (Japanese, Korean).
- `languages`: the user's languages with the layouts under each.
- `error`: why the list couldn't be read. `busy`: a layout is being changed.

`POST /api/keyboard/preview` with `{"base", "letters", "swaps", "accents_at_once"}` says what each key would type and
changes nothing. It answers:

- `keys`: per key `code`, `changed`, and `plain`, `shift`, `altgr` and `shift_altgr`. Each of these four is
  `{"text": "ö"}`, with `"accent": true` for one that waits for the next letter, or `null`.
- `moved`, and `accents` (the base has accent keys).

`POST /api/keyboard/layouts` makes a layout from `name` (at most 60 characters), `base`, `letters`, `swaps`,
`accents_at_once`, `language` and `instead`. `PUT /api/keyboard/layouts/{id}` changes one; the same content again puts a
layout on the PC that isn't there. `DELETE /api/keyboard/layouts/{id}` takes it off the list and the PC.

Each needs administrator rights, which Windows asks for when Candela has none. So an answer can take as long as the user
does (Windows says no by itself after two minutes). They answer like the `GET`, with `result`:
`{"id", "code", "error"}`. `code`:

| `code` | Means |
| --- | --- |
| `done` | It worked. |
| `declined` | Nobody agreed to Windows' prompt. The layout stays in the settings (`missing`). |
| `still_used` | It is off this user's list. Someone else signed in on this PC has it in theirs, so it stays on the PC. |
| `no_base` | Windows doesn't have the layout it starts from any more. |
| `unusable` | Candela can't make it from that layout. |
| `not_taken` | It is on the PC, but Windows doesn't load it. The user's list is as it was. |
| `failed`, `usage` | Anything else, in `error`. |

The answer is 400 for a name that is taken or empty, a language the user doesn't have, a layout in which nothing is
different, or more than 50 layouts. It is 409 while another one is being changed.
