# Lights on the network

The user can add WLED, Govee and Nanoleaf lights, Philips Hue bridges, and Elgato, LIFX, Twinkly, Yeelight and WiZ
lights on the network. Each becomes a device with `source: "network"` and the id `wled:<mac>`, `govee:<device id>`,
`nanoleaf:<serial>`, `hue:<bridge id>`, `elgato:<serial>`, `lifx:<serial>`, `twinkly:<mac>`, `yeelight:<id>` or
`wiz:<mac>`. The device opens from the settings without asking the network anything, and its worker then reaches the
light. A light that doesn't answer shows as `reconnecting` and comes back by itself when it answers again.

Philips Hue bridges, Elgato, LIFX, Twinkly, Yeelight and WiZ lights are experimental. They open only with experimental
drivers on, and are listed in `experimental_found` (`GET /api/status`) otherwise.

Everything but `GET` is for this PC only (403 otherwise). A light's pairing token (a Hue bridge's application key and
client key) never leaves the service.

`GET /api/netlights` lists the lights added and the kinds Candela drives:

```json
{ "lights": [ { "id": "wled:60019423b441", "kind": "wled", "kind_name": "WLED",
                "host": "192.168.1.40", "port": null, "name": "Desk strip", "model": "esp32",
                "firmware": "0.15.0", "paired": false, "leds": 120, "matrix": null, "panels": 0,
                "experimental": false, "hue": null } ],
  "kinds": [ { "id": "wled", "name": "WLED", "pairs": false, "port": 80, "experimental": false },
             { "id": "govee", "name": "Govee", "pairs": false, "port": 4003, "experimental": false },
             { "id": "nanoleaf", "name": "Nanoleaf", "pairs": true, "port": 16021, "experimental": false },
             { "id": "hue", "name": "Philips Hue", "pairs": true, "port": 443, "experimental": true },
             { "id": "elgato", "name": "Elgato", "pairs": false, "port": 9123, "experimental": true },
             { "id": "lifx", "name": "LIFX", "pairs": false, "port": 56700, "experimental": true },
             { "id": "twinkly", "name": "Twinkly", "pairs": false, "port": 80, "experimental": true },
             { "id": "yeelight", "name": "Yeelight", "pairs": false, "port": 55443, "experimental": true },
             { "id": "wiz", "name": "WiZ", "pairs": false, "port": 38899, "experimental": true } ] }
```

- `kind`: `wled`, `govee`, `nanoleaf`, `hue`, `elgato`, `lifx`, `twinkly`, `yeelight` or `wiz`.
- `paired`: whether Candela has the light's token (Nanoleaf, Hue).
- `leds`: 1 for an Elgato light.
- `matrix`: `[width, height]` of a WLED matrix or a LIFX Ceiling light, else `null`.
- `panels`: a Nanoleaf's lit panels.
- `experimental`: its driver hasn't been tried with real hardware yet.
- `hue`, for a Hue bridge (else `null`): `{"bridge_id": "001788FFFE23BFC2",
  "trust": "signify", "diyhue": false, "area": {"id": "…", "name": "TV area",
  "channels": ["Gradient strip 1", "Gradient strip 2", "Lamp"]}, "lights": [{"id":
  "…", "name": "Desk lamp"}]}`. The keys and the pin are never in it.
  - `trust`: how Candela recognises the bridge's HTTPS certificate. `signify` means it is signed by Signify's roots for
    that bridge id. `pinned` is for a bridge Signify didn't sign, such as diyHue, and means the certificate it showed
    when it was paired.
  - `area`: the entertainment area Candela streams to (`null`: none), with a channel name for each LED.
  - `lights`: the lights outside the area that Candela colours one at a time.

Adding, finding and changing lights:

- `POST /api/netlights` `{"kind": "wled", "host": "192.168.1.40", "port": null}` reads the light at that address and
  adds it, or updates it when it is added already. `host` is a host name or an IP address, and `port` is only needed
  when it isn't the kind's usual one. A `host` pasted from a browser is cut down: `http://`, the path and spaces go,
  and a port in it (`192.168.1.40:8080`) counts when `port` is null. A Govee light takes no port.
  - Returns `{"light": {…}, "notes": [ … ]}`, with the notes of the device search that opens it.
  - 400 for a bad address, 502 when the light doesn't answer or answers something else. A Nanoleaf or Hue bridge that
    isn't paired yet answers 502 too ("pair the Nanoleaf first").
  - A Hue bridge paired already is read again with what pairing gave, at the address given.
- `POST /api/netlights/pair` (same body) pairs a Nanoleaf or a Hue bridge.
  - For a Nanoleaf it asks for a token. The user first holds the light's power button for 5 to 7 seconds, until its
    lights flash, and then has 30 seconds. The light is read and added as above. 502 with the light's answer when it
    isn't in pairing mode.
  - For a Hue bridge (`"kind": "hue"`) the user presses its link button first and has 30 seconds. Candela reads the
    bridge's `/api/config` over HTTPS to learn its id and certificate; nothing secret goes out on that connection. Then
    it decides how to trust the bridge (see `hue.trust`) and refuses a Philips bridge with a certificate Signify didn't
    sign. Last, it asks for an application key and a client key on a connection that trusts only that bridge. The bridge
    is added with no area chosen yet; one paired again keeps the area and lights chosen before.
- `POST /api/netlights/search` `{"seconds": 4}` looks for lights for 1 to 10 seconds (4 by default). Nothing listens
  before or after.
  - WLED, Nanoleaf, Hue bridges (`_hue._tcp`, the id from the TXT record's `bridgeid`) and Elgato (`_elg._tcp`) are
    found with mDNS.
  - The others have searches of their own: Govee multicast and broadcast to port 4001, with answers on UDP port 4002;
    LIFX broadcast to port 56700; Twinkly broadcast to port 5555, then each light's description; Yeelight multicast to
    port 1982; WiZ broadcast to port 38899, then what each lamp is.
  - Every search goes out from each of this PC's own private IPv4 addresses (10/8, 172.16/12, 192.168/16) on an
    adapter that is up, so a VPN or a virtual machine's adapter doesn't take it, and the answers are joined. Never from
    loopback or another address. When the system names none, from the one it picks.
  - Returns
    `{"found": [ {"kind": "wled", "kind_name": "WLED", "host": "192.168.1.40", "port": null, "name": "Desk strip", "model": "", "id": "wled:60019423b441", "added": true} ], "notes": [ … ], "searched_from": ["192.168.1.20"]}`.
    `added`: the light is in the list already. `searched_from`: the addresses the search went out from.
  - A note names the LIFX, Twinkly, Yeelight and WiZ lights that were found but are left alone because Candela can't
    drive them. Another says when another program holds Govee's answer port.
- `POST /api/netlights/{id}/read` reads the light again at its address, after its LEDs, panels or name changed in its
  own app, and opens it with what it says. Same answer as adding. 502 when another light answers at that address now. A
  Hue bridge's chosen area and lights are read as the bridge has them now (their channels and names), and those gone
  from the bridge are dropped.
- `POST /api/netlights/{id}/hue/choices` reads a Hue bridge's entertainment areas and lights to choose from, and only
  reads the bridge:
  `{"areas": [{"id": "…", "name": "TV area", "channels": 4, "lights": ["Gradient strip", "Lamp"], "busy": false}], "lights": [{"id": "…", "name": "Desk lamp", "color": true, "areas": []}], "chosen": {…}}`.
  - `busy`: another app streams to the area now.
  - `color`: the light shows colours (white lights can't be chosen).
  - `areas` of a light: the areas it is in.
  - `chosen`: the bridge's `hue` as `GET` shows it.
  - 400 for a light that isn't a Hue bridge, 502 when the bridge doesn't answer or no longer takes Candela's key.
- `PUT /api/netlights/{id}/hue` `{"area": "…" | null, "lights": ["…"]}` saves what Candela drives on the bridge: one
  entertainment area (made in the Hue app; 1 to 20 channels) and up to 50 lights outside it. Each is described as the
  bridge has it now, and nothing on the bridge changes. Same answer as adding. 502 for an area or light the bridge
  doesn't have, a light inside the chosen area, or a white light.
- `DELETE /api/netlights/{id}` forgets the light and its token and lets go of it;
  its place on the layout stays. `{"ok": true, "notes": [ … ]}`, 404 for an unknown
  id.

The settings keep the lights as `network_lights`, with what Candela read of them, the Nanoleaf token, and a Hue bridge's
keys, certificate pin and choice. `GET /api/settings` doesn't show them.

How the devices of some kinds behave:

- A LIFX light's device has the zone `"Strip"`, or `"Face"` and `"Uplight"` on a Ceiling light. Each frame goes out
  until the light acknowledges it and not again after that, at most 20 messages a second. At the end the light gets its
  colours and power back.
- A Twinkly light's device has the zone `"Lights"` with the shape scanned in its app, else `"Strip"`. Its session token
  stays in the service's memory. Frames go out over UDP (port 7777), the last one again about once a second. When
  another app keeps taking the light, Candela stops sending and says so (`warning`). At the end the light gets its
  earlier mode back.
- A Yeelight lamp's device has the zone `"Light"`, or `"Background light"` for a ceiling light. Its id is
  `yeelight:at-<address>` when it was added by its address and no search reached it.
  - The lamp may store its colours unless it says it doesn't or the option `autosave_off` is on. While it may, its
    output is `still`, with effects of its own (`Breathing`, `Colour cycle`, `Fire`) if it plays colour flows. Otherwise
    its output is `live`.
  - When the device starts, the search asks which lamp answers. Another id is an error, and without an answer
    `autosave_off` doesn't count. An `at-` lamp doesn't have that option.
  - Live effects go over a connection the lamp opens to a free TCP port of this PC.
  - When someone else changes the lamp, Candela stops sending and says so (`warning`). At the end the lamp gets its
    colour and power back.
- A WiZ lamp's device has the zone `"Light"` and the output `still`, with its own scenes `Fireplace` and `Party`. Each
  change is one UDP message, sent again only when the lamp says that it doesn't show it. Candela asks the lamp what it
  shows about every ten seconds. When someone else changed it, Candela stops sending and says so (`warning`). At the end
  the lamp keeps what it shows.
- A Hue bridge's device first notes each chosen light's state (on, colour, gradient, brightness). It then starts the
  area's stream (`PUT …/entertainment_configuration/{id}` `{"action": "start"}`) and sends the area's channels over DTLS
  (port 2100) 25 times a second, or every 5 s while nothing changes. An area another app streams to is left alone: the
  device reports it and tries again later. When Candela lets go, it stops the stream and puts each light back as it
  found it.
