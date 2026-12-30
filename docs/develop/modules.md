# Modules

On the Modules page, users decide what Candela does on their PC. All the code is already in the program, so a module is
a switch and not a plugin. While it's off, it doesn't look for devices, starts no thread and shows no page.

| Kind | For example | Who turns it on |
|---|---|---|
| Driver | Corsair Lighting Node, NZXT, ASUS Aura | Candela at the first start, if it finds the hardware. After that only the user |
| Driver that has to be asked for | HID LampArray, VIA, motherboard fans, RAM from other makers, USB headsets | Only the user, because these are riskier or could take a device from another program |
| Game | War Thunder | The user |
| Sensor | WireView Pro II | The user |
| Audio | Wave Link, audio effects | The user |
| Tool | Device capture, GPU stability test | The user |

The setting `modules` in `config.json` lists the modules that are on. After the first start, Candela only points out new
hardware and doesn't turn anything on by itself.

Packages from manufacturers are something else. They bring code from outside, with its own versions, which runs in a
sandbox. See [Your devices in Candela](../makers/README.md) and [the API](api/makers.md).

On the page, a module is on or off. The code and the API still use the old name `installed` for one that's on, although
nothing gets downloaded.

## If you write a driver

You get the module for free, because the list is made from `DRIVERS` ([step
7](devices/a-new-driver.md#step-7-tell-candela-about-it)). You only write the text for the page. Drivers that belong
together, such as those for a cooler and its screen, can share a module by having the same `module` in their
descriptors.

`adds` in the module's `Words` says what users can add:

| `adds` | What the page offers |
|---|---|
| `Adds::Channels` | Fans and strips on its channels. They're set up on the device's own page |
| `Adds::Components` | [Components](devices/device-rules-and-components.md#components) |
| `Adds::Rules` | [Device rules](devices/device-rules-and-components.md#device-rules). Leave this out if other products use the same messages for something else, or if the driver runs fans, a pump or a power supply. A test checks the second case |

## Add another module

First think about whether your feature needs to be a module. It should be one if most people don't need it and if it
costs something while it's on, such as a connection, regular requests or a risk. Don't make a module for just a page or
a setting, or the Modules page gets too full.

1. Add an entry in `crates/candela-daemon/src/modules.rs` to the list for its kind (`GAMES`, `SENSORS`, `MIC_EFFECTS`,
   `TOOLS`), with the id, name, vendor, text and `kind`.
2. Check `modules::installed(&cfg, "my_module")` before you do anything. While the module is off, there must be no
   thread, no timer and no request.
3. Make sure the module starts and stops while Candela is running, because users don't restart for this.
4. Let its API routes return 404 while it's off.
5. In the web interface, `MODULE_KINDS` and `OPENS` in `web/js/lib/hardware.js` say where **Open** goes. If the module
   has its own page, add it as `optional` to `NAV` in `web/js/shell/pages.js`.
6. Write a test that nothing of the module runs or shows while it's off.

If the feature was there before it became a module, the people who use it shouldn't lose it. For the first modules,
`migrate` in `modules.rs` turned on those whose settings showed that they were used. It only runs for settings files
from before that time, so a new module needs a migration of its own.

The API routes are under [Modules](api/modules.md#modules).
