# Manufacturers

With a package from their own repository, manufacturers bring their own devices into Candela. What is in a package is
described in [Your devices in Candela](../../makers/README.md). The code is in `crates/candela-maker` (the format, the
closed box) and `crates/candela-daemon/src/makers.rs` (adding, versions).

## The list

`GET /api/makers`:

```json
{
  "makers": [
    { "id": "example", "name": "Example Lighting", "version": "1.0.0", "about": "Hubs.",
      "website": "https://example.com", "support": "https://example.com/support",
      "sha256": "9f2c…", "key": "5353 67B5 2AEA 8E78", "verified": false, "verified_until": null, "logo": null,
      "texts": { "de": { "Hubs.": "Hubs.", "colours": "Farben" } },
      "products": [
        { "id": "hub_pro", "name": "Hub Pro", "kind": "controller", "usb": ["1209:0001"],
          "picture": "/api/makers/example/files/pictures/hub.webp?v=9f2c5a10b7d3",
          "like": null, "replaces": false, "waits": false,
          "screens": [ { "name": "Screen", "width": 512, "height": 200 } ],
          "messages": [ { "report": "output", "starts": "00 A0", "length": 65, "about": "colours" } ],
          "fans": [ { "name": "Pump", "kind": "pump", "lowest": 40.0 } ] } ],
      "on": true, "stopped": null, "fans_off": true, "repository": "example/candela",
      "previous": null, "installed_at": 1766830000,
      "devices": [ { "id": "maker_example:…", "name": "Hub Pro", "kind": "controller" } ],
      "available": { "version": "1.1.0", "name": "1.1.0", "notes": "…", "url": "https://github.com/…",
                     "published_at": "2026-12-20T10:00:00Z", "prerelease": false, "size": 91234,
                     "more": [ { "kind": "message", "starts": "00 B0", "about": "the ring" } ] },
      "choice": null, "went_back_from": null, "gave_up": null,
      "checked_at": 1766833600, "error": null }
  ],
  "listed": [ { "id": "acme", "name": "Acme", "website": "https://acme.example", "repository": "acme/candela" } ]
}
```

- `verified`: the key is on Candela's list of manufacturers, for all USB ids of the package.
- `verified_until`: the last day of the package's entry, once it has passed, while the package stays verified because
  it was installed by then (`2027-12-31`); else `null`. A version installed after that day isn't verified.
- `key`: the number of the key, for comparing by eye.
- `logo`: the address of the package's logo, only while the package is verified.
- `texts`: the package's own translations of what it says here, by language and English text.
- `products[].like`: the product of Candela's whose driver this one uses.
- `products[].replaces`: Candela's own driver leaves the device to the package.
- `products[].waits`: the device has a serial port or raw USB, or Candela knows that it has fans, a pump or the PC's
  power. It isn't given to this package
  while nobody vouches for the package and experimental drivers are off.
- `products[].messages`: as in [maker.json](../../makers/package.md#messages).
- `stopped`: why nothing of the package runs although it is `on`. Either the list withdrew the version, or the file
  can't be read.
- `fans_off`: the package has fans or pumps (or a device that `waits`), but they are left alone, because it isn't
  verified and experimental drivers are off.
- `available`: a newer version. Its `more` lists what that version may do that the installed one may not. `kind` is
  `name`, `product`, `driver`, `usb`, `message`, `limit`, `fan` or `firmware`. Such a version is never installed by itself. `more`
  is only there after an automatic update stopped at that version.
- `choice`: what the user decided about `available`, as for [Candela's own updates](system.md#updates).
- `went_back_from`: the version the user left for an older one.
- `gave_up`: the version whose modules kept crashing, so that the one before came back.
- `listed`: manufacturers on Candela's list whose devices are plugged in, but whose package wasn't added.

## Adding one

Candela first looks at a package, and a second request adds it. All of this is for this PC only.

- `POST /api/makers/look` with `{"repository": "github.com/example/candela"}` downloads the newest package of that
  repository. For a package file there is `POST /api/makers/look_at_file` with the file as the body
  (`application/octet-stream`).
- Both answer with the package as in the list and three more fields. `installed` is the version of this manufacturer
  that is there, or `null`. `more` is what the package may do more than that one. `list_error` says why the list of
  manufacturers couldn't be loaded just now; the last one is used then. Nothing is added yet.
- `POST /api/makers` with `{"sha256": "9f2c…"}` adds the package that was looked at in the last hour. The answer is the
  list, with the id of the added package as `id`.

The answer is 400 with the reason in these cases:

- The signature doesn't fit, or the package has mistakes.
- Its key isn't the one the manufacturer's earlier version or the list has.
- Another package has the same USB ids.
- A device is one that no package can take over.

## Changing one

All of these are for this PC only and answer with the list, except `versions`.

- `PUT /api/makers/{id}` with `{"on": false}` turns the package off. Its devices go back to their own lighting, or to
  Candela's own driver.
- `DELETE /api/makers/{id}` removes the package with its files. The settings of its devices stay.
- `GET /api/makers/{id}/versions` asks the package's repository (at most every 5 minutes) and answers
  `{"versions": […]}`, the newest first. Each version has the fields of `available`, and also `installed`, `older`,
  `withdrawn` (the reason, or `null`) and `gave_up`. 502 if GitHub doesn't answer.
- `POST /api/makers/{id}/check` looks for a newer version now.
- `POST /api/makers/{id}/install` with `{"version": "1.1.0"}` installs any version of the repository, older ones too. If
  that version may do more than the installed one, or the installed one can't be read, nothing is installed yet and
  `asks` in the answer says what it may do more. The same request with `"agreed": true` then installs it. Otherwise
  `asks` is empty. The version before is kept on the PC and needs neither a download nor a question.
- `POST /api/makers/{id}/choice` with `{"version": "1.1.0", "choice": "later"}` saves what the user decided about a
  version: `later` (a week), `skip` or `offer` (offered again).

## Which version runs

Candela looks at the list and at every repository once a day, unless looking for updates is off
([Settings](settings.md#settings), `updates.check`). So that a withdrawn version isn't installed, the list is also
loaded before a package is looked at or installed and when versions are asked for, at most every 5 minutes.

With `updates.auto_install` newer versions are installed by themselves, and with the channel `beta` pre-releases too.
There are exceptions: a version that may do more is never installed by itself, nor is one the user put off or skipped,
and nothing is while the user stays on an older one.

Everything is kept in `makers/` beside `config.json`: `makers.json`, and for each manufacturer the installed package and
the one before, as they were downloaded. The signatures are checked again at every start. `makers.json` is read entry
by entry: an entry that can't be read is left out, the file is first copied to `makers.json.unreadable-<seconds>`, and
no package is deleted until the next start.

## Pictures and texts

- `GET /api/makers/{id}/files/{name}?v=9f2c5a10b7d3` answers with a picture of the package, `name` as in
  `pictures/hub.webp`. `v` is the beginning of the package's SHA-256, at least 12 digits, of the installed package or of
  the one being looked at. Anything that isn't one of its pictures is 404.
- `GET /api/makers/texts/{language}` (`de`, `es`, `fr`, `pt-BR`) answers with what the packages in use say in that
  language, by the English text. `packages` has all texts of each package by its id, for its devices' own pages.
  `devices` has the names of what the connected devices have (zones, settings, readings), and only those that no other
  device uses too.

## New firmware

`GET /api/firmware` says what the manufacturers' [lists of firmware](../../makers/firmware.md) know about the connected
devices, by the device's id. A device whose manufacturer has no list isn't in it.

```json
{
  "devices": {
    "maker_example:1209:0001:A1": {
      "maker": "example", "product": "hub_pro", "name": "Hub Pro", "installed": "1.3.0", "minutes": 3,
      "newest": "1.4.0", "newer": true, "withdrawn": null, "choice": null,
      "versions": [
        { "version": "1.4.0", "date": "2026-12-20", "kind": "recommended", "notes": "The pump starts more quietly.",
          "page": "https://example.com/support", "from": "1.2.0", "withdrawn": null, "cannot": null, "installed": false,
          "older": false } ]
    }
  },
  "job": { "maker": "example", "product": "hub_pro", "name": "Hub Pro", "to": "1.4.0", "at": 1766830000,
           "state": "running", "percent": 40, "restarting": false, "error": null },
  "interrupted": [],
  "on_battery": null
}
```

- `newest`: the newest version for the device, unless it has that one already.
- `newer`: the newest is known to be newer than the installed one. It is `false` when the device doesn't tell its
  version.
- `withdrawn`: why the installed version was withdrawn.
- `minutes`: how long an update takes at most, or `null` if Candela can't install one.
- `choice`: what the user decided about `newest`: `{"kind": "skip"}`, `{"kind": "later", "until": 1766830000}` or `null`.
- `versions[].older`: `true` for a version older than the installed one (installing it goes back), `false` for the
  installed one and newer ones, `null` when the device doesn't tell its version.
- `versions[].cannot`: why Candela can't install that version, or `null` if it can. `elsewhere`: the list only says that
  it exists, and `page` has more. `experimental`: nobody vouches for the package, and experimental drivers are off.
  `not_for_it`: another hardware revision, a version that can't go over the installed one, or a withdrawn one.
- `job`: the update that runs, or the last one since the start. `state` is `running`, `done`, or `failed` with `error`.
- `interrupted`: updates that a power cut or a fault ended, with `maker`, `product`, `name`, `at` and `to`, the version to
  go on with (`null` if there is none any more).
- `on_battery`: `{"percent": 45}` while the PC runs on its battery (`percent` is `null` when the system doesn't say),
  for the question before an update; `null` on mains, without a battery, or when the system doesn't tell.

These are for this PC only and answer like `GET /api/firmware`:

- `POST /api/firmware/install` with `{"maker": "example", "product": "hub_pro", "version": "1.4.0"}` starts an update, or
  goes on with one that was cut off. It answers 400 with the reason if it can't, among them a PC on its battery
  below 30 % ("Plug the laptop in first").
- `POST /api/firmware/choice` with the same fields and `"choice"` (`later`, `skip` or `offer`), as for packages.
- `POST /api/firmware/forget` with `{"maker": "example", "product": "hub_pro"}`: the device of an update in
  `interrupted` isn't there any more (sent back or lost). Its note and the file kept to finish it go. It answers 400
  while that update runs or when there is none of that product.

While an update runs, the device stays closed. Candela's own update, a shutdown, the end of the service, Setup and the
uninstaller wait for it or refuse. Firmware is never installed by itself. `firmware` in [`GET /api/status`](status.md)
has what the tray app shows a notification for, in the form of an [alert](alerts.md).

## The list of manufacturers

The list is the file `makers.candela-list` in the release `makers-list` of the public repository
`Dragonstone787/candela-makers`. It is signed with a key of its own, whose public half is built into Candela
(`crates/candela-daemon/src/makers/list.pub`). The kit signs it with `candela-maker list list.json <key>`.

```json
{
  "format": "candela.makers/1",
  "version": 7,
  "makers": [
    { "id": "example", "name": "Example Lighting", "website": "https://example.com",
      "repository": "example/candela", "key": "RWR4…",
      "usb": [ { "vid": "1209", "pids": ["0001"] } ],
      "until": "2027-12-31",
      "blocked": { "1.0.1": "it stops the pump" } }
  ]
}
```

- `version` counts up. An older list never replaces a newer one.
- `usb`: an entry without `pids` stands for all ids of that vendor. A package that names other ids isn't verified.
- `until`: the last day the entry counts.
- `blocked`: versions that don't run any more, with the reason. `stopped` (a text) stops all of them.
- A package that claims a listed id, or a name that looks like a listed one, with another key never runs.
