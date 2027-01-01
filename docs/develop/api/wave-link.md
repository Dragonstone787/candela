# Elgato Wave Link

After sign-in or waking, Elgato Wave Link 3 (Windows) sometimes leaves its effects dead: switched on, but doing nothing
until they are switched off and on again. Candela can do that for it (experimental).

Candela talks to Wave Link's own local interface, the one the Stream Deck uses. This is JSON-RPC 2.0 over a WebSocket on
127.0.0.1. The port is in a file Wave Link writes (`ws-info.json` in its package's `LocalState`, read again at every
connection). If Wave Link doesn't answer there, Candela tries 1884 to 1893. Candela presents the origin `streamdeck://`
and nothing more. It names itself `Candela/<version>` in the `User-Agent`, because the interface has no field for a
client's name.

It accepts Wave Link 3.x (`getApplicationInfo`: `appID` `EWL`, `interfaceRevision` 1 or later). Another version, or
answers not shaped as Candela knows them, turn the feature off (`state` `incompatible`, with why), and Candela looks
again ten minutes later. While Wave Link isn't running, Candela looks again quietly, with pauses growing from 1 s to 30
s. While Wave Link isn't installed, it looks every five minutes. A sign-in or wake makes it look at once.

All this belongs to the Wave Link module (`wavelink`, kind `mic_effect`, category `Audio`; see
[Modules](modules.md#modules)), which is optional and not installed at first. Until it is installed, the client doesn't
start, so nothing looks for Wave Link's port file or connects, and quick control doesn't list its action
`wavelink_rearm`. That action and the routes below except `GET` answer 404 with `error`
`the Wave Link module is off (Modules page)` (other computers get 403 first).

Installing the module (`PUT /api/modules/wavelink` with `{"installed": true}`) starts the client at once, as in the
middle of a session, so no window opens. Removing it stops the client and closes the connection. An effect that is being
switched off and on is switched back on first. The configuration's `wavelink` stays either way.

Candela sends Wave Link the reads (`getApplicationInfo`, `getInputDevices`, `getChannels`, `getMixes`) and one write,
which switches an existing effect on or off: `setChannel` or `setInputDevice` carrying only the ids and one effect's
`isEnabled`. It also listens to the notifications Wave Link sends anyway. An allow-list in front of the one function
that sends refuses anything else. Levels, mutes, mixes, outputs, the mic settings (gain, Clipguard, low cut), effects
added or removed and plugins' parameters are never touched.

- Candela remembers which effects should be on (`wavelink` in the configuration). It keeps them by ids, so a renamed
  channel or effects in a new order still find the same effect. At first they are as Wave Link has them when Candela
  first sees them, once its lists have settled. After that they are as switched on the card. Switching an effect in Wave
  Link itself doesn't change what Candela keeps.
- A re-arm switches each effect that should be on off and on again, if Wave Link lists it and can run it. Then the
  switches are read back, and one that came up off is switched on again after 5, 15 and 45 s. When the connection
  breaks between an effect's off and on, the next connection switches it on first, also with re-arms by themselves off.
- Channels and inputs can be left out of re-arms (`excluded` in the configuration and below, by ids; on the card
  **Re-arm** unticked for an input or channel). No re-arm switches their effects or waits for them, whether it comes by
  itself or on request, and a retry under way drops them too. Their effects stay remembered and can still be switched.
  None are left out at first.
- Candela re-arms by itself (`auto_rearm`, on by default) only in a two-minute window, never mid-session. The window
  opens after the service starts with the session (within five minutes of sign-in), after signing in again (unlocking),
  after waking, and after Wave Link starts or comes back. Candela waits until Wave Link is ready: the effects that
  should be on are listed, and the lists haven't changed for 5 s. From 30 s after connecting it goes ahead without those
  still missing.
- On request it re-arms with `POST /api/wavelink/rearm`, with quick control's `wavelink_rearm` (a hotkey, the Stream
  Deck, `candela do`) or with the card's button.
- All this runs only where Wave Link can run (Windows). Elsewhere nothing runs (`state` `off`, `supported: false`), and
  requests that would reach Wave Link get 409 (404 without the module, as everywhere).

## Asking and changing

`GET /api/wavelink` always answers, also without the module:

```json
{ "supported": true, "installed": true, "state": "connected", "message": null, "version": "3.2.5.3731",
  "seen": true, "auto_rearm": true, "excluded": [ { "channel": "…" } ],
  "channels": [ { "id": "…", "name": "Microphone", "rearm": true, "effects": [
      { "channel": "…", "effect": "…", "name": "Voice Focus", "on": true, "wanted": true, "supported": true } ] } ],
  "inputs": [ { "device": "…", "device_name": "Wave:3", "id": "…", "name": "Wave:3", "wave": true, "rearm": true,
      "effects": [ { "device": "…", "input": "…", "effect": "…", "name": "Noise removal", "on": true,
                     "wanted": true, "supported": true } ] } ],
  "mixes": [ { "id": "…", "name": "Stream Mix" } ],
  "busy": null, "window": null, "retry_in_s": null,
  "last": { "at_ms": 1797147720000, "cause": "wake", "outcome": "done", "rearmed": 2,
            "stayed_off": [], "missing": [], "message": "Re-armed 2 effects (1 left out)." } }
```

- `installed`: whether the Wave Link module is installed. The Audio page shows the card in a Wave microphone's settings
  with both `installed` and `supported`. With `supported` alone it points to the module on the Modules page there.
  Without the module `state` is `off` and the lists are empty, and `seen` and `auto_rearm` are what the configuration
  keeps.
- `state`: `off` (not running: not Windows, the module not installed, or the service stopping), `absent` (Wave Link
  isn't running or isn't installed), `connected`, or `incompatible` (`message` says why).
- `seen`: Wave Link has been connected to once (remembered).
- `excluded`: the channels and inputs re-arms leave out, `{"channel"}` or `{"device", "input"}` by ids. Those Wave Link
  doesn't list now are there too, and an empty list means none are left out. A channel's or input's `rearm` is false
  while it is among them.
- Effects: `on` is Wave Link's switch now, `wanted` what Candela keeps. With `supported: false`, Wave Link says the
  effect can't run, and it isn't re-armed. Clipguard and the other mic settings aren't listed.
- `busy`: `waiting` (a window is open, and Candela waits for Wave Link to be ready), `rearming`, `retrying`
  (`retry_in_s` until the next try), else `null`.
- `window`: `{"cause", "left_s"}` while one is open.
- `last`: the last re-arm since the service started, or `null`.
  - `cause`: `start`, `sign_in`, `wake`, `wave_link` or `request`.
  - `outcome`: `done`, `partly` or `failed` (some or all stayed off after the retries: `stayed_off`), `not_ready` (the
    window ended before Wave Link was ready, and nothing was switched) or `nothing` (no effect that should be on is
    listed).
  - `missing`: effects that should be on but aren't listed or can't run, by name. Those on a channel or input left out
    aren't missing. `message` counts them (`(1 left out)`).

`PATCH /api/wavelink` (this PC only) with `{"auto_rearm": bool}` and/or
`{"excluded": [{"channel": id} | {"device": id, "input": id}, …]}` saves them and answers like the `GET`, with the new
`rearm` at once. `excluded` is the whole list, at most 256, and one named twice counts once. The choice applies from the
next re-arm or retry, not in the middle of one. Other keys, a value that isn't a boolean, or an entry that isn't one
channel's id or one device's and input's give 400 and change nothing.

`POST /api/wavelink/rearm` (this PC only) re-arms now and answers like the `GET`, with `busy` `rearming`. `last` shows
the result when it ends. 409 while Wave Link isn't connected (`error` says why).

`PUT /api/wavelink/effect` (this PC only) with `{"channel", "effect", "on"}` or `{"device", "input", "effect", "on"}`
(the ids `GET` lists) switches the effect in Wave Link and keeps it as what should be. It answers like the `GET` once
Wave Link has answered. 404 for an effect Wave Link doesn't list, 409 while Wave Link isn't connected, 502 when Wave
Link refuses or doesn't answer within 10 s, 422 for a body that doesn't name one effect.

Without the Wave Link module, `PATCH /api/wavelink`, `POST /api/wavelink/rearm` and `PUT /api/wavelink/effect` give the
404 above and change nothing, even when a `PUT` body doesn't name one effect.
