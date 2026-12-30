# Candela for Stream Deck

This plugin for Elgato's Stream Deck app puts Candela on your keys and dials. Each key shows what it controls, with a
short label at the top and the value below in large text.

| Action | On a key | On a dial of the Stream Deck + |
| --- | --- | --- |
| **Lighting on/off** | Switches the lighting, or always turns it on or off. The key shows On or Off and the brightness as a bar | Turn it to change the brightness in steps of 5 %, press it or tap the strip to switch the lighting |
| **Brightness** | 10 % up, 10 % down or a value you set | The same as above |
| **Profile** | The next or previous lighting profile, or one you choose. A key for one profile is marked while that profile runs | – |
| **Cooling profile** | Quiet, Balanced or Performance for all fans and pumps that Candela controls, or the next of the three | – |
| **Value** | Shows a temperature, a load or any other reading in Candela. Press the key to read it again | – |

When you turn the lighting off, its brightness goes to 0. When you turn it on again, it gets the brightness it had. A
**Brightness** key set to 0 % turns the lighting off in the same way.

If Candela isn't running, the keys say **Not running**, and Stream Deck shows its warning sign when you press one.

## What you need

- Windows 10 or 11 and version 6.5 or newer of the Stream Deck app
- Candela on the same PC and under the same Windows account

## Install it

The plugin isn't in Candela's releases yet, so you have to build it. You need Node.js 22 or newer.

```sh
cd integrations/streamdeck
npm ci
npm run pack
```

Double-click `com.candela.streamDeckPlugin`, the file you get. Stream Deck asks whether it should install the plugin,
and then you find the actions under **Candela** in its list.

To remove the plugin, right-click one of its actions in that list and choose **Uninstall**.

You can also install it without packing. Run `npm run build`, quit Stream Deck, copy the folder `com.candela.sdPlugin`
to `%APPDATA%\Elgato\StreamDeck\Plugins\` and start Stream Deck again. To remove it, quit Stream Deck and delete the
folder.

## If it doesn't find Candela

The plugin normally finds Candela by itself. If it can't, for example because Candela runs under another account, type
the address into the **Address** field in the settings of the key, such as `127.0.0.1:7733`. Because the plugin can't
check who answers at an address you typed in, it doesn't send your token there. Candela then has to run with
`--open-local-api`.

The plugin's log is in its folder, under `com.candela.sdPlugin\logs\`.

## How it works

Candela writes its address and a secret into `%LOCALAPPDATA%\candela\instance.json`, which only your account can read.
The plugin asks the program at this address to prove that it knows the secret (`GET /api/status?nonce=…`). That way it
never talks to another program or to somebody else's Candela.

After that it signs in with the token from `%LOCALAPPDATA%\candela\local-token.txt`, which only your account can read
either. It asks for a new proof right before it sends the token, and reads the file again when you make a new token in
Candela's settings.

The settings page of a key is a web page, and Candela refuses requests from web pages. So it asks the plugin for the
list of profiles and values, and the plugin asks Candela.

The plugin uses `GET /api/quick` and `POST /api/quick`, as Candela's hotkeys do ([Quick
control](../../docs/develop/api/quick-control.md)). It reads the state every 2 seconds, or every 5 while it can't find
Candela, and only while one of its keys or dials is visible. A key gets a new picture only when something has changed.

## Work on the plugin

```sh
npm ci
npm run check     # build, then the tests
```

In `src/`, Stream Deck starts `plugin.js`. The actions are in `actions.js`, and `logic.js` decides what a key sends and
shows. `hub.js` has what all keys share, and `candela.js` finds Candela and talks to its API. The folder
`com.candela.sdPlugin/` is the plugin itself, with `manifest.json`, the pictures and the settings page in `ui/`.
`npm run build` bundles the code into `bin/plugin.js` with Rollup, like Elgato's template.

The tests don't need a Stream Deck or Candela. `test/plugin.test.js` starts the built plugin just as Stream Deck would
and plays both Stream Deck and Candela.

## Licence

The plugin is part of Candela and has the same licence, the Apache License 2.0 ([LICENSE](../../LICENSE)). The build
copies it to `bin/LICENSE.txt`.

The finished plugin contains Elgato's Stream Deck SDK (`@elgato/streamdeck`, `@elgato/utils`, `@elgato/schemas`; MIT,
Copyright (c) Corsair Memory Inc.) and the packages `ws` and `zod` (MIT). The build checks that Candela may use the
licence of every package in it, and writes their notices to `bin/THIRD-PARTY-NOTICES.txt`. The build tools (Rollup and
its plugins) are MIT too and aren't part of the finished plugin.
