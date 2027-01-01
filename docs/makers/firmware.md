# New firmware

Candela can tell users about new firmware for your devices, and install it if the device allows. Both come from a list
that you sign and publish yourself, apart from your package: new firmware needs no new package.

**On this page:** [The list](#the-list) · [Publish it](#publish-it) · [Who sees what](#who-sees-what) ·
[Install it](#install-it) · [With the module](#with-the-module) · [With a UF2 file](#with-a-uf2-file) ·
[When something goes wrong](#when-something-goes-wrong)

## The list

`firmware/firmware.json` in your project, by the product's `id`, and the files beside it:

```json
{
  "hub_pro": [
    {
      "version": "1.4.0",
      "date": "2026-12-20",
      "kind": "recommended",
      "notes": "The pump starts more quietly.",
      "page": "https://example.com/support",
      "from": "1.2.0",
      "file": "hub_pro-1.4.0.bin"
    },
    { "version": "1.3.0", "date": "2026-10-02", "notes": "The first version." }
  ]
}
```

| Field | What it is |
|---|---|
| `version` | One to four numbers. The same one that your module gives as `firmware` |
| `date` | The day it came out |
| `kind` | `normal` (if it is missing), `recommended` or `security` |
| `notes` | What is new |
| `page` | An address with more, or with your own updater |
| `hardware` | The revisions it is for, as your module gives them in `hardware`. All if it is missing |
| `from` | The oldest version it may be installed over |
| `withdrawn` | Why nobody should have this version any more |
| `file` | What Candela installs, at most 64 MB. Without it there is only the notice |

## Publish it

```sh
candela-maker firmware path/to/your/folder acme.key
```

That checks the list and writes `acme.candela-firmware`, signed with the key of your packages. Make one release named
`firmware` (its tag) in your repository, and put the list and the files into it. For the next version replace the list
there and add the new file.

Candela downloads the whole list once a day and compares it on the user's PC. Nobody learns who has which device. A list
that is older than the one a PC has seen never counts.

## Who sees what

- The device's settings show the installed version and a link to a newer one. **Settings › Updates** shows the
  installed version and the newest one. The others that Candela can install are in the row's menu: newer ones as
  **Install**, older ones as **Go back to**. When the newest needs another version first (`from`), the row's button
  installs that one.
- `recommended` also shows a dot in the menu until the user decides: **Install**, **Later** or **Skip**.
- `security`, and a version that replaces a withdrawn one, also shows one notification in Windows.

Nothing is ever installed by itself. Users can also install an older version, if your device takes it.

## Install it

`update` in the product says how. Only devices that survive a power cut in the middle are updated:

```json
"update": {
  "recovers": "two_slots",
  "cooling_goes_on": true,
  "minutes": 3,
  "messages": [
    { "report": "output", "starts": "00 B0", "length": 65, "about": "makes room for new firmware" },
    { "report": "output", "starts": "00 B1", "length": 65, "about": "56 bytes of it" }
  ]
}
```

| Field | What it is |
|---|---|
| `recovers` | `two_slots`: it starts the old version while the new one isn't whole. `update_mode`: it comes back in update mode, and the update is repeated |
| `cooling_goes_on` | `true` if its fans and pumps run on meanwhile. Without it a product with some can't be updated |
| `usb` | How the device is there in update mode, if that is another way: [USB ids](package.md#usb-ids) |
| `messages` | Everything the module may send while it installs. The product's other messages don't go out then |
| `minutes` | How long it takes at most, 5 if it is missing, at most 30 |
| `drive`, `begin` | In place of `messages`, for a device that becomes a drive, see below |

Such a product needs an entry on Candela's list of manufacturers ([Become verified](README.md#get-verified)), or
experimental drivers on.

## With the module

Your module's `update` gets the bytes. It runs in a copy of the module of its own: nothing else was called before.

```rust
fn update(&mut self, update: &Update) -> Result {
    let mut part = [0u8; 56];
    let mut at = 0;
    loop {
        let n = update.bytes(at, &mut part)?;
        if n == 0 { break }
        // Send it, and wait for the device's answer.
        at += n;
        update.done(at);
    }
    // Start the new firmware.
    Ok(())
}
```

Return when the device has everything and restarts, or when it has left for update mode. Candela waits for it, calls
`update` again if the device is waiting there (`update.waiting`), and is content only when the device is back and says
the new version itself. Check on the device that the file is one of yours: a signature in it is the best way.

## With a UF2 file

A device that becomes a drive for UF2 files (such as those with an RP2040 or an ESP32-S3) needs no code for it:

```json
"update": {
  "recovers": "update_mode",
  "drive": "ACME-HUB",
  "begin": { "report": "output", "data": "00 BF", "length": 65 }
}
```

`begin` is the message that makes it that drive, and `drive` the `Board-ID` in the drive's `INFO_UF2.TXT`. Give it one of
your own: a drive with another board's name never gets your file.

## When something goes wrong

- During the update Candela sends the device nothing else. It keeps the PC awake, and its own update and a shutdown it
  was asked for wait. Setup and the uninstaller stop nothing meanwhile and ask the user to try again later.
- After a power cut or a fault, Candela says at its next start that the update isn't finished, and offers to go on.
  The message stays on every page until the update is finished or the device is back as usual. On the PC itself the user
  can also say that the device isn't there any more (sent back, say): after one question Candela forgets the update and
  deletes the file it kept to finish it.
- If a version turns out to be bad, give it `withdrawn` with the reason and sign the list again. Who has it is told the
  same day, and nobody can install it any more.
