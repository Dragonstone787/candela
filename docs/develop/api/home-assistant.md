# Home Assistant (MQTT)

Candela can show this PC in Home Assistant through an MQTT broker, such as Home Assistant's Mosquitto add-on. Home
Assistant finds it by MQTT discovery, as one device with a light (the lighting on and off, and its brightness), a select
for the profile, one for the cooling profile, and the chosen sensors. It is off by default.

`GET /api/mqtt` (this PC only, as it names the broker and its user):

```json
{ "enabled": true, "host": "192.168.1.10", "port": 1883, "username": "candela", "password_set": true,
  "tls": false, "ca_file": "", "discovery_prefix": "homeassistant", "node_id": "gaming_pc",
  "name": "", "default_name": "GAMING-PC",
  "control": { "lighting": true, "cooling": false },
  "sensors": ["cpu.temp", "gpu.temp", "coolant", "cpu.load", "gpu.load"],
  "default_sensors": ["cpu.temp", "gpu.temp", "coolant", "cpu.load", "gpu.load"],
  "interval_s": 10,
  "status": { "state": "connected", "error": null, "since_s": 42.5, "retry_s": null,
              "entities": ["Lighting", "Profile", "CPU temperature"], "last_command": "Lighting off" } }
```

- `password_set`: a password is saved. The API never shows the password. It is kept in the configuration file, which
  only this Windows account can read.
- `control`: what Home Assistant may change, per area, like a paired computer's permissions.
  - `lighting` (on by default): the light and the profile.
  - `cooling` (off by default, as fans are this PC's): the cooling profile (Quiet, Balanced, Performance, or Custom,
    which brings back what each fan ran before). Without it, a profile that changes fans,
    graphics cards, monitors or mice isn't switched to.
  - With both off, Home Assistant only gets values: the light and the selects aren't offered, and commands are refused.
- `node_id`: the device's id in topics (the PC's name, made safe, until set). `name`: its name in Home Assistant
  (`default_name`, the PC's name, when empty).
- `sensors`: up to 32 names, as `GET /api/quick/sensors` lists them. They are sent when they change, at most every
  `interval_s` seconds (2 to 3600, 10 by default). The light and the selects are sent when they change, at most twice a
  second.
- `status.state`: `off`, `connecting`, `connected` or `error`. `error` then says why ("the broker refused the user name
  or password"), and `retry_s` is the pause before the next try (1 second, doubling up to 60). `entities` is what Home
  Assistant sees now, and `last_command` what it last asked for and what came of it.

`PUT /api/mqtt` (this PC only) takes any of `enabled`, `host`, `port`, `username`, `password` (`""` or `null` removes
it; left out, it stays), `tls`, `ca_file`, `discovery_prefix`, `node_id`, `name`, `control`, `sensors` and `interval_s`,
and answers like the `GET`. Turning it on needs a host. A change restarts the link.

Any other field or a wrong value gets a 400, and nothing is changed. The host is a name or an address without `mqtt://`,
a port or a path. The port is 1 to 65535. `node_id` is letters, digits, `_` and `-`. The prefix has no `+`, `#` or
spaces.

- Topics:
  - `candela/<node_id>/status` is `online` or `offline`, kept by the broker. Candela says `offline` when it stops. When
    the PC or Candela goes away without a word, the link's last will says it.
  - States are on `candela/<node_id>/lighting` (`{"state": "ON", "brightness": 60, "color_mode": "brightness"}`, the
    brightness in percent), `…/profile`, `…/cooling` and `…/sensor/<id>` (`cpu.temp` becomes `cpu_temp`).
  - Commands come on `…/lighting/set` (that JSON, or `ON` and `OFF`), `…/profile/set` and `…/cooling/set`, and do what
    `POST /api/quick` does. A command the broker kept (published with the retain flag) is ignored, because it would be
    carried out again at every connect.
  - The client id is `candela-<node_id>`. One longer than MQTT's 23 characters is cut and ends in five digits made from
    the whole `node_id`, so two PCs whose names start alike don't take each other's connection.
- Discovery uses `<prefix>/light/<node_id>/lighting/config` and the like. The broker doesn't keep these messages.
  Candela sends them again whenever Home Assistant says it is back (`<prefix>/status` `online`), so no entity outlives
  its settings as a ghost. Entities the settings no longer include are removed.
- The link runs on a thread of its own, only while it is on, so a slow or missing broker holds nothing else up. The link
  then tries again after a growing pause. Keep-alive is 30 seconds.
- TLS (`tls`, usually port 8883) uses rustls, without OpenSSL. It trusts Mozilla's root certificates (built in) and
  those in `ca_file`, a PEM file, for a broker with a certificate of its own making. Client certificates aren't
  supported.
