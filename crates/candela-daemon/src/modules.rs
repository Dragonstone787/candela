//! Modules: the protocols (driver modules) Candela speaks, the tools that come
//! as modules, which of them are installed, and the hardware on this PC they
//! support.
//!
//! Every module's code is built into Candela; "installed" means Candela uses it:
//! a module that isn't installed neither looks for its devices nor opens them.
//! Which ones are installed is the setting `modules`. Until it is set (a new
//! configuration, or one from before modules), the first device search sets it:
//! the modules whose hardware is on this PC or was before (devices in the
//! settings), and the SMBus ones, whose devices can't be found without them.
//! Afterwards hardware of a module that isn't installed is only pointed out (the
//! Devices and Modules pages offer to turn it on); nothing turns itself on.
//!
//! The driver modules come from the drivers' descriptors (`candela_drivers::DRIVERS`:
//! name, vendor, what they control, how they are opened); only the Modules page's
//! words for them are written here ([`WORDS`]). A tool ([`TOOLS`]: device capture,
//! lights for coding agents, the GPU stability test) drives no device: it is never installed until chosen, and installing it looks
//! for no devices. The optional modules ([`GAMES`]: War Thunder, [`SENSORS`]: the
//! WireView Pro II, [`MIC_EFFECTS`]: Elgato Wave Link and Candela's own
//! microphone effects) are like that too: their code is built in, but nothing of
//! them shows or runs (no Games card, no signals, no settings, no polling, no
//! serial port opened, no Wave Link or Audio effects card, nothing that looks
//! for Wave Link or connects to it) until installed. A configuration that already
//! uses one (War Thunder set up, a WireView signal in a profile, Wave Link's
//! remembered effects, a microphone's effects) brings it installed, once: when a
//! file from before them is read ([`migrate`]), or at the first device search.
//!
//! Finding hardware opens nothing: it lists USB devices (their ids) and HID
//! interfaces (with their usage pages, for entries that match on those).

use crate::config::Config;
use candela_drivers::rules::DeviceRule;
use candela_drivers::{Control, Open};
use nusb::MaybeFuture;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// What can be added to a module's devices.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Adds {
    /// Fans and strips on the device's channels or ports, set up on the device.
    Channels,
    /// Fan and strip layouts as components of the user's, for the ports and channels.
    Components,
    /// Device rules: new USB ids opened as a device the module knows.
    Rules,
}

impl Adds {
    pub fn key(self) -> &'static str {
        match self {
            Adds::Channels => "channels",
            Adds::Components => "components",
            Adds::Rules => "rules",
        }
    }
}

/// A module as the Modules page shows it.
pub struct Protocol {
    /// The module's id: for a driver's module the driver name, as devices
    /// (`info.driver`, the start of their ids) name it.
    pub id: &'static str,
    pub name: &'static str,
    pub vendor: &'static str,
    pub about: &'static str,
    /// `"lighting"`, `"screen"`, `"fans"` (fan headers, no lighting), `"settings"`
    /// (a device's own settings, no lighting: headsets), `"game"` (a game
    /// integration), `"sensor"` (a sensor source), `"readings"` (a device that is only
    /// read: a power supply, the Edge Hub), `"mic_effect"` (audio effects: an
    /// app's for microphones, which Candela keeps working, or Candela's own) or
    /// `"tool"` (drives no device of its own).
    pub kind: &'static str,
    pub adds: &'static [Adds],
    /// Its devices sit on the SMBus/I²C (RAM, graphics cards): they can't be found
    /// without the module, so it is installed at first.
    pub smbus: bool,
}

/// What the Modules page says about a driver's module and what can be added to its
/// devices: the words the drivers' descriptors don't hold, by module id. A test
/// checks them against the descriptors both ways.
struct Words {
    id: &'static str,
    about: &'static str,
    adds: &'static [Adds],
}

const WORDS: &[Words] = &[
    Words {
        id: "corsair_lighting_node",
        about: "Corsair's controllers with LED channels: the Commander Pro (with its fans and temperature probes), the Lighting Node Pro and Core, the iCUE LS100 kit and the LT100 towers. They can't tell what is plugged in, so the fans and strips on each channel are set up on the device, as in iCUE's Lighting Setup, from Candela's layouts or your own.",
        adds: &[Adds::Channels, Adds::Components, Adds::Rules],
    },
    Words {
        id: "corsair_commander_core",
        about: "The iCUE COMMANDER CORE that comes with ELITE CAPELLIX and ELITE LCD coolers, its 2022 revision (COMMANDER ST) and the COMMANDER CORE XT: lighting, the fans and pump, and temperatures. It detects how many LEDs each port has, so the fans and the pump head light up by themselves (only a fan's size is chosen; a cooler's ports start with the fans from its box); a device with a count Candela has no layout for takes one you make or import. An ELITE LCD head that doesn't report its ring is lit as 24 or 29 LEDs by its version, with a check on its LED layout, and its LCD cap is drawn and handed back with it. Also the iCUE COMMANDER DUO in its USB mode, left alone until you put one of its fans under fan control or choose Candela's colours for its two ARGB ports, lit with the LED counts it finds when it powers up.",
        // No rules: its driver runs fans and a pump, so no rule may name its devices
        // (`candela_drivers::rules::may_be_like`).
        adds: &[Adds::Components],
    },
    Words {
        id: "corsair_hydro",
        about: "Corsair's Hydro coolers with a USB cable of their own: the H100i and H115i RGB PLATINUM and the H100i RGB PLATINUM SE, the H60i, H100i, H115i and H150i RGB PRO XT, and the H60i, H100i, H115i and H150i RGB ELITE (black and white). The pump head's LEDs one by one (and the fans' on PLATINUM kits), the fans' speed, the pump's mode (quiet, balanced or extreme) and the liquid temperature. Nothing is ever saved on the cooler; fan settings go out only once fan control manages one of its fans, and when Candela stops, those fans follow a curve the cooler runs by itself.",
        // No rules: the driver opens each id of its table only as itself.
        adds: &[],
    },
    Words {
        id: "asetek",
        about: "Corsair's older liquid coolers that Asetek made, with a USB cable of their own: the Hydro H80i GT, H100i GTX, H110i GTX, H80i v2, H100i v2 and H115i, and the H100i, H115i and H150i PRO. One still colour for the pump head, the pump's speed (on the H80i GT, H100i GTX, H110i GTX, H80i v2, H100i v2 and H115i in 17 levels, not in percent), the fans' speed and the liquid temperature; the H80i PRO is only read. Nothing is ever saved on the cooler, and nothing hands the pump and fans back to it: when Candela stops, the pump runs at full speed (on those six, at its highest level) and the fans at the speed set for that, unless another program has the cooler open then. On Windows it needs Corsair's driver as iCUE installs it, or WinUSB, with which iCUE and FanControl lose the cooler until you undo that in Device Manager. On Corsair's driver, while iCUE or its Corsair service runs, Candela leaves the cooler to them, the pump at full speed and the fans at their speed for when Candela stops. Experimental: never tried on one of these coolers. The EVGA CLC and NZXT Kraken X31 to X61 coolers are recognised and left alone: their one USB id stands for two kinds of cooler that can't be told apart.",
        // No rules, as for the Hydro coolers.
        adds: &[],
    },
    Words {
        id: "corsair_psu",
        about: "Corsair's HXi and RMi power supplies with a USB cable (from the HX550i and RM550i to the HX1500i and the HX1200i of 2025): input voltage and current, output power, the 12 V, 5 V and 3.3 V rails' voltage, current and power, two temperatures, the fan's speed and duty, and the uptime, as sensors and signals. Read only: Candela never changes a setting of the power supply. On Linux, while the kernel's corsair-psu driver has it, Candela leaves it to the kernel.",
        // No rules, as for the Hydro coolers.
        adds: &[],
    },
    Words {
        id: "corsair_axi",
        about: "Corsair's AX760i, AX860i, AX1200i, AX1500i and AX1600i power supplies on their digital link: the input, the output power, each rail's voltage, current and power, the 12 V channels, the temperatures and the fan's speed, as sensors. Read only: Candela never changes a setting of the power supply, and leaves it alone while iCUE, its Corsair service or Open Link Hub runs. On Windows it needs Corsair's driver as iCUE installs it, with iCUE and its Corsair service stopped, or WinUSB. The AX850i, AX1000i and AX1300i aren't read. Untested on real hardware.",
        // No rules: a power supply is only opened by its own ids.
        adds: &[],
    },
    Words {
        id: "corsair_icue_link",
        about: "The iCUE LINK System Hub and every device on its chains: QX, RX and LX fans, LINK AIO coolers, water-cooling blocks and LINK strips. The hub reports what is connected and in what order, so the lighting sets itself up (only strips on a LINK adapter need their LED count); a COMMANDER DUO's ports are lit with the LEDs the hub counted; a device type or model Candela has no layout for takes one you make or import.",
        // No rules: its driver runs fans and a pump, so no rule may name its devices
        // (`candela_drivers::rules::may_be_like`).
        adds: &[Adds::Components],
    },
    Words {
        id: "corsair_peripherals",
        about: "Corsair keyboards (from the K55 to the K100, the Vanguard 96, MAKR 75, Galleon 100 SD and Clipper Pro Mini 60), mice and mousemats, the ST100 headset stand and the Void, HS70, Virtuoso and HS80 headsets, on their cable or through their wireless receiver: per-key or per-zone lighting that is never saved on the device, and the battery of wireless ones. Headsets keep their own lighting until Candela's colours are chosen for them, because their mute button doesn't work while Candela lights them. The Virtuoso RGB Wireless XT's sidetone and auto-off timer can be set too, and the headset keeps them. While Candela lights a keyboard, its extra keys (G keys, a dial, the lock key) do nothing of their own, and on some older mice the DPI buttons don't either; the device says which. On Windows the keyboard's extra keys can be hotkeys (Keybinds page).",
        adds: &[Adds::Rules],
    },
    Words {
        id: "corsair_xc7",
        about: "The 31 LEDs and the liquid temperature of Corsair's XC7 ELITE LCD CPU block, over the same USB connection as its screen.",
        adds: &[],
    },
    Words {
        id: "lianli_uni_hub_slinf",
        about: "The wired UNI HUB for UNI FAN SL-INF: lighting and speed of up to four rows of fans. How many fans sit on each port is set on the device.",
        // No rules: its driver runs fans, so no rule may name its devices
        // (`candela_drivers::rules::may_be_like`).
        adds: &[Adds::Channels],
    },
    Words {
        id: "lianli_uni_hub",
        about: "The wired UNI HUBs for UNI FAN SL, AL, SL V2 and AL V2: lighting and speed of up to four rows of fans. How many fans sit on each port is set on the device.",
        // No rules: its driver runs fans, so no rule may name its devices
        // (`candela_drivers::rules::may_be_like`).
        adds: &[Adds::Channels],
    },
    Words {
        id: "lianli_tl_fan",
        about: "The UNI FAN TL controller, which also drives the UNI FAN TL LCD fans (not their screens): speed of the fans on its four ports, which it finds by itself, and one colour per fan once Candela colours are chosen on the device.",
        adds: &[],
    },
    Words {
        id: "lianli_galahad2_trinity",
        about: "The Galahad II Trinity and Trinity Performance AIO coolers: pump and fan speed, and one colour for each ring of the pump head and for the fans once Candela colours are chosen on the device.",
        adds: &[],
    },
    Words {
        id: "lianli_strimer_plus",
        about: "The wired Strimer Plus, the controller of Lian Li's lit 24-pin and GPU power cables: the LEDs of its strips one by one.",
        adds: &[],
    },
    Words {
        id: "lianli_edge_hub",
        about: "The Edge Hub Advanced, read-only: the temperatures of its two GPU power connectors and of the air in the hub, as sensors.",
        adds: &[],
    },
    Words {
        id: "lianli_wireless",
        about: "The L-Wireless SYNC controller's two dongles and the devices paired to them: UNI FAN SL-INF, SL V3, TL and CL Wireless fans, SL-INF, TL, SL and CL FLEX and P28 V2 fans, HydroShift II LCD-C and LCD-S Wireless coolers (lighting, pump, fans, coolant), the Strimer Plus Wireless, the LANCOOL 217 INF and Vector V150 INF cases' fans and the Universal Screen 8.8″ Wireless's lighting are built in; a fan type Candela doesn't know takes a layout you make or import.",
        adds: &[Adds::Components],
    },
    Words {
        id: "lianli_flex_usb",
        about: "UNI FAN SL-INF, TL, SL and CL FLEX fans and P28 V2 fans on their own USB cable: the speed of the fans on each cable, up to four, and the lighting of the CL FLEX and P28 V2 ones. Nothing is sent by cable while the Lian Li L-Wireless module drives the same fans, or another program may. The screens of the LCD fans have a module of their own. Untested on real hardware.",
        // No rules: the lowest speed and the LEDs go by the product id.
        adds: &[],
    },
    Words {
        id: "lianli_aio",
        about: "The lighting, pump and fans of Lian Li's AIO coolers with a screen, over the same USB connection as the screen: the Galahad II LCD and Vision, and the pump and fans of the HydroShift II LCD Circle and Square (whose ring light shows the AIO's own lighting).",
        adds: &[],
    },
    Words {
        id: "nzxt",
        about: "NZXT's Kraken coolers (X42 to X72 and M22, X53 to X73, Z53 to Z73, 2023 and 2024), its Smart Device, Grid+, HUE 2, RGB & Fan and H1 V2 controllers, the fans of its Control Hub, and the lighting of its N7 motherboards: pump and fan speed, the liquid temperature, and the LEDs one by one (slowly on the Kraken 2024 Elite, and not while its screen shows a live dashboard). They report what is plugged into their LED channels, so the lighting sets itself up; a plain ARGB strip on a board's header doesn't report itself: set its LEDs. The boards' lighting is untested. The Krakens' screens have a module of their own.",
        adds: &[Adds::Components],
    },
    Words {
        id: "thermaltake",
        about: "Thermaltake's controllers of the Riing fans (the first Riing, Riing Plus, Riing Trio and Riing Quad) and the LED fan box: fan speed and lighting of each of the five ports, one colour per port on the first Riing. Say on the device how many LEDs hang on each port and which one drives a pump, which then never gets less than 60 %. Also the iRGB Plus power supply, read only: voltages, currents, temperature and fan speed. Nothing is saved on the devices. Untested on real hardware.",
        // No rules: each id is opened only as itself, by its family's messages.
        adds: &[Adds::Components],
    },
    Words {
        id: "phanteks_nexlinq",
        about: "Phanteks' NexLinq Hub, Hub V2 and V3 case controller, read only: the speed and duty of the fans on each port, and whether a port follows the motherboard. Their lights are the HID LampArray module's. Candela sets no speed, as the hub may save each one, but tells it the CPU's and GPU's temperature, which ports on a temperature curve of NexLinq follow. Untested on real hardware.",
        // No rules: the vendor id is a chip maker's, so only the known ids are opened.
        adds: &[],
    },
    Words {
        id: "fractal_adjust",
        about: "Fractal Design's Adjust Pro Hub and Radius cooler, read only: each port's speed and duty, and the duty the motherboard asks for. The motherboard header they hang on sets their speed; the device page says when that cable is missing. Their lights are the HID LampArray module's. Untested on real hardware.",
        // No rules: the driver opens each id of its table only as itself.
        adds: &[],
    },
    Words {
        id: "bequiet_io",
        about: "be quiet!'s IO Controller and Dark Power Pro 14 IO power supply, only read: Candela sets no speed and no LED on a be quiet! device. On the IO Controller, the white Light Loop IO LCD 360 gives the speeds of its pump and fans, the coolant temperature and the power used; the other Light Loop IO LCD models, the Dark Rock Pro 6 IO LCD and the Light Wings Pro IO are only named. The power supply gives its temperature, fan speed, input power and each rail's voltage and current. The IO Controller Pro, the Dark Perk mice and the power supply with USB id 373f:0025 or 0026 aren't opened. The coolers' screens aren't driven. Untested on real hardware.",
        // No rules: the family's other ids are screens, keyboards and firmware loaders.
        adds: &[],
    },
    Words {
        id: "aquacomputer",
        about: "Aqua Computer's D5 Next, Octo, Quadro, Farbwerk, Farbwerk 360, High Flow Next, High Flow USB, Leakshield, Ampinel, Aquastream Ultimate and XT, Aquaero 5 and 6 and Poweradjust 3: temperatures, flow, fan and pump speeds and electrical values, as sensors. Read only: nothing can be sent to them, so set them up in aquasuite. On Linux the kernel's own driver gives these values and Candela leaves the devices to it. Untested on real hardware.",
        // No rules: each product has its own report layout.
        adds: &[],
    },
    Words {
        id: "msi_psu",
        about: "MSI's MEG Ai1000P, Ai1300P, Ai1600 and Ai1600T and MPG Ai1300TS and Ai1600TS power supplies on their USB cable: voltages, currents, output power, efficiency, temperature and fan speed, as sensors. The TS models also report the current of each pin of their two 12V-2x6 connectors, and the device page says when one is overloaded. Read only: Candela never changes a setting of the power supply. Untested on real hardware.",
        // No rules: another model's table may be laid out in another way.
        adds: &[],
    },
    Words {
        id: "nzxt_e_psu",
        about: "NZXT's E500, E650 and E850 power supplies on their USB cable: temperature, fan speed, and each rail's voltage, current and power, as sensors. Read only: Candela never changes a setting of the power supply, and leaves it alone while NZXT CAM or CoolerControl runs. Untested on real hardware.",
        // No rules: a power supply is only opened by its own ids.
        adds: &[],
    },
    Words {
        id: "gigabyte_waterforce",
        about: "Gigabyte's AORUS WATERFORCE X 240, 280 and 360: the liquid's temperature and the speed and duty of the pump and the fans, as sensors. Read only: what the cooler keeps of a setting isn't known, and pictures can only be stored in its screen, so both stay with Gigabyte Control Center, which can run at the same time. Untested on real hardware. On Linux the kernel's own driver gives these values and Candela leaves the cooler to it.",
        // No rules: other WATERFORCE coolers have other messages.
        adds: &[],
    },
    Words {
        id: "cooler_master",
        about: "Cooler Master's ARGB LED Controller and Small ARGB Controller (firmware from 2021 on), the ARGB Gen 2 A1, A1 V2 and A1 Mini, the MM712 mouse on its cable, each key of the MasterKeys Pro S, Pro L and Pro L White and of European MK750, SK630 and SK650 boards (US and Japanese boards of those three get one colour), and the MP750 mats. The Gen 2 controllers find what hangs on their ports; on the first two you set how many LEDs each port has. Nothing is saved on the devices but the mats, which save every change: those only get one still colour or off, seldom, and their own effect is replaced. Untested on real hardware.",
        // No rules: later keyboards and mice share the vendor id and may keep what
        // they are sent.
        adds: &[Adds::Components],
    },
    Words {
        id: "amd_wraith_prism",
        about: "The lights of AMD's Wraith Prism CPU cooler over its USB cable: logo, fan and each LED of the ring. Plug in its USB cable or its RGB cable, not both. Nothing is saved on the cooler, and it gets its own lighting back when Candela stops. Untested on real hardware.",
        adds: &[],
    },
    // No device rules: HYTE's other hubs use the same messages with other meanings
    // (docs/protocols/hyte-nexus.md, section 2.3).
    Words {
        id: "hyte_nexus",
        about: "HYTE's Nexus Portal NP50 and the THICC Q60 cooler: the strips and kits on their ports, the logo and the cooler's display surround, the fans on the ports and the 4-pin header, the pump, and temperatures. Fans and pump are one switch on the hub, so Candela runs them once each has a mode; the pump never gets less than 50 %. Nothing is saved on the hub: about five seconds after Candela stops, for whatever reason, its own cooling and lighting are back. The THICC Q80 isn't opened. Untested on real hardware. Close HYTE Nexus: only one program can use the port. The Q60's screen isn't driven.",
        adds: &[],
    },
    Words {
        id: "arctic_fan_controller",
        about: "The ARCTIC Fan Controller: the speed of its ten channels, read and set. Mark a channel with a pump on it as one in LED layout; it then never gets less than 50 %. Nothing is stored on it: it keeps the last speed until it loses power. Untested on real hardware. On Linux a kernel with its own driver for it keeps it, and Candela shows the readings only. ARCTIC's RGB Controller isn't driven.",
        adds: &[],
    },
    Words {
        id: "razer_fan_controller",
        about: "Razer's PWM PC Fan Controller: the speed of the fans on its eight ports, and fan control for the four-wire ones, never below 33 %. Nobody knows whether it stores each speed it is given, so Candela sends one only when it changes by 5 % or more, small changes at most every 30 seconds. Untested on real hardware. While Razer Synapse, Libre Hardware Monitor or Fan Control runs, Candela leaves the fans to it. On Linux a kernel with its own driver for it keeps it, and Candela shows the readings only.",
        adds: &[],
    },
    Words {
        id: "msi_coreliquid",
        about: "MSI's MEG and MPG Coreliquid coolers (S360, S280, X360, X240, D360, D240, K360 and K240): the speeds of the pump and the fans and the liquid's temperature (not on the K360 and K240). Candela sets the speeds of the S360, S280, X360, X240 and K360; the D360, D240 and K240, and a cooler that doesn't say which model it is, are only read. The pump never runs below 60 % and a fan never below 20 %; nothing is saved, and when Candela lets go, the pump runs at 100 %. The K360's ring isn't driven. The screens of the S and X coolers have a module of their own. Untested on real hardware. While MSI Center runs, Candela leaves the speeds to it.",
        // No rules: the driver opens each id of its table only as itself.
        adds: &[],
    },
    Words {
        id: "asus_ryujin",
        about: "ASUS' ROG Ryujin II 360, Ryujin III 360 (also White and EVA) and Ryujin III Extreme: the liquid's temperature, the pump, the fan in the pump head and the II's fan box. On the III Candela can also run the pump, never below 30 %, and that fan; when Candela lets go, the motherboard's header drives the pump again. The II is only read, as it may store a speed. Untested on real hardware. While Armoury Crate runs, Candela leaves the speeds to it. On Linux a kernel with its own driver for the cooler keeps it.",
        // No rules: the driver opens each id of its table only as itself.
        adds: &[],
    },
    Words {
        id: "asus_aura_usb",
        about: "The Aura controller on ASUS motherboards: the board's own LEDs and its ARGB headers. How many LEDs hang on each header is set on the device.",
        adds: &[Adds::Channels, Adds::Components, Adds::Rules],
    },
    Words {
        id: "msi_mystic_light",
        about: "The Mystic Light controller on MSI motherboards: the board's own LEDs, its JPIPE strips and JRGB headers, and its ARGB headers (JRAINBOW, JCORSAIR, and JARGB_V2 and JAF on 800-series boards, which are untested). How many LEDs hang on each ARGB header is set on the device. Only the boards in Candela's list are driven, and of the 800 series only the boards an open-source driver lists as tried on real hardware; nothing is saved on the board, and it gets its own lighting back whenever Candela stops.",
        adds: &[Adds::Channels, Adds::Components],
    },
    Words {
        id: "gigabyte_rgb_fusion2",
        about: "The RGB Fusion 2.0 controller on Gigabyte motherboards (ITE IT8297, IT5702, IT5711 and IT82950 chips) and Gigabyte's GC-USB module: the board's own lights and its addressable headers. How many LEDs hang on each header is set on the device; nothing is ever saved on the controller.",
        // No rules: ITE's vendor id is shared with other makers' devices and an
        // update mode, so only the five known ids are ever opened.
        adds: &[Adds::Channels, Adds::Components],
    },
    Words {
        id: "asrock_polychrome_usb",
        about: "The Polychrome USB controller on ASRock motherboards: its 12 V and ARGB headers and the board's own LEDs. The board stores how many LEDs each header has; Candela lights at most that many. ASRock's Polychrome RGB must not run at the same time.",
        adds: &[Adds::Channels, Adds::Components],
    },
    // No device rules: a map only fits the keyboards it was written down for.
    Words {
        id: "asus_rog_keyboard",
        about: "ASUS ROG and TUF keyboards, untested: the Strix Scope and Flare, Claymore, Falchion, Azoth and TUF K families, wired, through their dongle or on a ROG Omni receiver. Lighting per key (the TUF K1 and K5: five zones) and the battery. Nothing is saved on the keyboard, but except on the first Claymore Candela can't call its own lighting back: Candela's last colours stay until the keyboard is switched off and on or its profile is changed.",
        adds: &[],
    },
    Words {
        id: "asus_rog_mouse",
        about: "ASUS ROG and TUF mice, wired or through their receiver: the Harpe II with its settings, and, untested, the lighting and battery of the Gladius II and III, Chakram, Pugio, Strix Impact, Keris, Spatha X, Harpe Ace and TUF M3 and M5 families, also on a ROG Omni receiver. Candela's colours are never saved on the mouse.",
        adds: &[Adds::Rules],
    },
    // No device rules: each id is driven the way its monitor takes, and 0b05 is also
    // the vendor of ASUS's boards, keyboards and mice.
    Words {
        id: "asus_rog_monitor",
        about: "The lights on the back or the stand of ASUS ROG monitors connected to the PC by USB: the Strix XG27AQ, XG27AQM, XG279Q, XG27W, XG32VC, the XG32VQ or Swift PG27UQ (one USB id that public drivers name both ways), XG27AQDMG, XG27ACDNG and XG27UCG, the Swift PG32UQ, PG43UQ, PG248QP, PG32UQX, PG35VQ, PG32UCDM, PG32UCDMR and PG32UCDP, and the ROG Aura Monitor Light Bar. Nothing of the picture is touched and nothing is saved on the monitor. No way to give the lights back to the monitor is known: when Candela stops, they are left off. Not tested on real monitors. Armoury Crate must not set the lighting at the same time.",
        adds: &[],
    },
    // No device rules: each of its entries takes a whole vendor id, so none is a
    // device a rule may be like (`candela_drivers::rules::may_be_like`).
    Words {
        id: "keychron_qmk",
        about: "Keychron keyboards with per-key RGB, through the VIA protocol of their QMK firmware, and those of Lemokey, its gaming brand (untested). On boards whose keys Candela knows, the Keybinds page changes what each key and the knob do; the keyboard keeps that itself. While another program uses the keyboard (Keychron Launcher, the VIA or Vial app), Candela sends it nothing: if Candela stops then, the keyboard keeps Candela's lighting until Candela opens it again.",
        adds: &[],
    },
    Words {
        id: "razer",
        about: "Razer keyboards, keypads, mice, mousemats, headset stands, mouse docks, the Charging Pad Chroma and the Chroma Addressable RGB Controller, on a cable or through their receiver; mice paired with a receiver or the Mouse Dock Pro are lit through it. Also the keyboards of Blade and Book laptops, Kraken headsets (the older ones, the Kitty Edition, the V4, V4 Pro and Kitty V3 Pro, not the V3 family), the Barracuda X Chroma, the Tiamat 7.1 V2, the Seiren V3 Chroma, Nommo speakers, Leviathan V2 soundbars and the Chroma accessories (Core enclosures, Mug Holder, HDK, Case Lighting Kit, Laptop and Monitor Stands, Laptop Cooling Pad, Mouse Bungee V3, Lian Li O11 and Tomahawk cases, Raptor 27, Thunderbolt docks, Seiren Emote). None of it has been tried on hardware yet. Nothing is saved on the device: when Candela stops, the lighting the device reported comes back, or Candela's last colours stay until it is switched off and on (a laptop until it restarts). A laptop's fan, power and battery settings and the Cooling Pad's fan are never touched.",
        adds: &[Adds::Components, Adds::Rules],
    },
    Words {
        id: "logitech_hidpp",
        about: "Logitech G mice, keyboards, headsets, the G560 speakers and the POWERPLAY mat, on their cable or through their LIGHTSPEED or Unifying receiver: lighting by zone or per key, the battery, and a headset's sidetone and auto power-off, written only when you change them. No lighting is saved on the device, and it gets its own lighting back when Candela stops. The older per-key keyboards (G810, G910, G610, G410, G512, G513, G PRO) aren't supported yet. The newer G515, G512 X, G316, G713, G715, G915 X, PRO X 60 and PRO X TKL boards and the G305 X and PRO 2 mice are untested: each is lit only through the lighting feature it reports. Behind a Logi Bolt receiver, untested: only the names and batteries of its mice and keyboards; nothing near the pairing can be sent.",
        adds: &[Adds::Rules],
    },
    // No device rules: only the listed ids are ever opened, each on its own
    // interface (docs/protocols/logitech-centurion.md, section 2).
    Words {
        id: "logitech_centurion",
        about: "Logitech's newer headsets: the PRO X 2 LIGHTSPEED, G522, G325 and PRO X3 through their LIGHTSPEED receiver, and the ASTRO A20 X through its transmitter or on its cable. Their battery, whether the microphone is muted, and the settings the headset keeps (sidetone, auto sleep, the mute light, voice prompts, battery protection), written only when you change them. The PRO X 2's equaliser and the G522's lighting go to the headset's working memory only, and again whenever it comes back; the G522 gets its own lighting back when Candela stops.",
        adds: &[],
    },
    Words {
        id: "elgato_wave",
        about: "Elgato's Wave microphones and XLR interfaces: the Wave:1, Wave:3, Wave Neo, Wave XLR, XLR Dock, Wave:3 MK.2, Wave XLR MK.2, XLR Dock MK.2 and Wave XLR Pro. Gain, mute, headphone level, the microphone in the headphones and each model's own settings (ClipGuard, low cut, the MK.2 models' voice tune, dynamics and equaliser), read from the device and written only when you change them (the Wave XLR and XLR Dock forget theirs at power-off and get back the ones you set); the Wave XLR's ring colours and the Wave Neo's light levels, which the device forgets. The audio driver stays attached, phantom power is never switched and Candela never saves anything on the device; the MK.2 models and the Pro keep the settings they are given, so a change goes out once it has stood still for a second. On Windows only the first-generation models (Wave:1, Wave:3, Wave Neo, Wave XLR and XLR Dock), through Elgato's driver, which Wave Link installs: Wave Link needn't run, and while it does Candela shows their settings and leaves them to it. The MK.2 models and the Pro are Linux only for now.",
        adds: &[],
    },
    Words {
        id: "steelseries",
        about: "SteelSeries mice (Rival, Sensei, Aerox, Prime) and Apex keyboards, on a cable or through their receiver, and the battery of wireless mice. Arctis headsets: their battery, and their audio settings (sidetone, microphone level, volume limiter, auto-off, mute light, equaliser, noise cancelling), with the ChatMix dial and the microphone's mute as sensors; Candela sends the settings again each time the headset comes back. Nothing is saved on the devices: they show their own lighting again at their next power-up.",
        adds: &[Adds::Rules],
    },
    // No device rules: HP and Kingston use the two vendor ids for printers, storage
    // and the microphones' audio devices too, so the driver opens only the ids in
    // its own list (docs/protocols/hyperx.md, section 2.6).
    Words {
        id: "hyperx",
        about: "HyperX keyboards (Alloy Origins, Elite and Rise, Origins 2, Eve 1800 and others), Pulsefire mice, Fury and Pulsefire mousepads, and the QuadCast, DuoCast, SoloCast 2 Pro and FlipCast microphones, on a cable or through their receiver; also the Cloud Flight 2 headset's lights (nothing else of it). Nothing is saved on the devices: they show their own lighting again shortly after Candela stops, except the Pulsefire Dart and Haste Wireless, which keep Candela's last colour until they lose power. A muted QuadCast 2 or 2 S shows its lights dark.",
        adds: &[],
    },
    // No device rules: a new id may be a headset of another protocol line, or one
    // of HP's keyboards and mice, which share the vendor id.
    Words {
        id: "hyperx_headset",
        about: "HyperX Cloud wireless headsets through their dongle (Cloud II, Cloud II Core, Cloud III, Cloud III S, Cloud Alpha, Cloud Flight, Cloud Flight S and Cloud Stinger 2 Wireless): the battery, whether the headset is on, the microphone, and the headset's own settings (sidetone, auto power-off, voice prompts, the microphone's mute, the Cloud II Core's noise gate, the Cloud III S's equaliser), changed only when you change them. No lighting.",
        adds: &[],
    },
    // No device rules: vendors 0951 and 03f0 are shared with many other products,
    // and an id the description doesn't name may be one of the headsets it forbids
    // (docs/protocols/hyperx-headsets.md, section 2.2).
    Words {
        id: "hyperx_cloud",
        about: "More HyperX headsets: the Cloud Alpha 2 Wireless through its base station (the battery, sidetone and its level, the game/chat dial, the active EQ preset, and the dial ring's lights in Candela's colours), the wired Cloud Alpha S (sidetone, the microphone's mute and the game/chat balance), the wired Cloud III (sidetone and its level) and the Cloud Core Wireless and Cloud Stinger Core Wireless (the battery, whether the headset is on, the Stinger's microphone mute). Settings are written only when you change them. The Alpha 2's ring goes back to its own rainbow when Candela stops; its button lights and ring brightness are never changed.",
        adds: &[],
    },
    Words {
        id: "jabra_link",
        about: "The battery and name of the headset behind a Jabra Link 380 or Link 390 dongle, and of the Evolve2 65 Flex and Evolve3 75 on their cable. Read only: no setting is written, and calls and the mute button stay with the system. Untested on real hardware.",
        // No rules: another id may put its headset at another address.
        adds: &[],
    },
    Words {
        id: "poly_dongle",
        about: "The battery of the headset behind a Poly BT700 or Plantronics BT600 dongle, and the talk time it has left. Read only: no setting is written, and calls and the mute button stay with the system. Untested on real hardware.",
        // No rules: the two dongles want different reports.
        adds: &[],
    },
    // No device rules: an unknown Wooting id may be a board in update mode, which
    // the driver never opens (docs/protocols/wooting.md, section 2).
    Words {
        id: "wooting",
        about: "Wooting's analog keyboards (One, Two, Two HE, 60HE, 80HE and their versions) and the UwU RGB keypad, on old and current firmware: live colours on every key. Nothing is saved on the keyboard; when Candela stops, the lighting of its active profile comes back.",
        adds: &[],
    },
    // No device rules: SDL lights other makers' pads differently, and the driver
    // opens Sony's own only.
    Words {
        id: "sony_playstation",
        about: "Sony's DualShock 4 (both versions, and through Sony's USB wireless adapter), DualSense and DualSense Edge, on a cable or over Bluetooth: the light bar in Candela's colours, the DualSense's player lights and mute light, and the battery. A pad gets nothing from Candela until you choose Candela's colours for it, so games and Steam Input keep its light bar otherwise; over Bluetooth, Candela's first colours switch the pad to its full reports, which games that read it through DirectInput (without SDL or Steam Input) can't read until the pad is turned off. Nothing is saved on the pad. Ported from SDL.",
        adds: &[],
    },
    // No device rules: eh-fifty knows one base station, and another ASTRO product
    // may speak something else.
    Words {
        id: "astro",
        about: "The ASTRO A50 wireless headset (Gen 4) through its base station in PC mode: its microphone level, sidetone, noise gate, alert volume and active equaliser preset, which the base station applies at once and forgets when unplugged (Candela never saves them on it, and sends them again whenever it starts and when the headset comes back); the battery, the game/voice balance and whether the headset is on and docked. The equaliser presets and the firmware are shown, never changed. The base station in console mode is recognised and left alone.",
        adds: &[],
    },
    // No device rules: only the two base stations' ids are ever opened, on
    // interface 8 (docs/protocols/astro-a50-gen5.md, section 2).
    Words {
        id: "astro_gen5",
        about: "The ASTRO A50 wireless headset (5th generation) and the ASTRO A50 X through their base station: the settings the base station keeps and hands to the headset (sidetone, the microphone noise gate, the base light, and on the A50 X the headset tones and the sleep timer), written only when you change them; the battery, whether the headset is on and docked, the game/voice mix, the headset volume and the A50 X's microphone mute. Which curve each equaliser plays and the firmware are shown, never changed.",
        adds: &[],
    },
    // No device rules: the driver opens MSI's keyboard controller 1038:1122 only;
    // another device would need another protocol and another key layout.
    Words {
        id: "msi_laptop_keyboard",
        about: "The SteelSeries per-key keyboards of MSI laptops (GE63, GE73, GE75, GL63, GS63, GS65, GS73, GS75, GT63 and GX63): live colours on every key. The keyboard can't tell which laptop it sits in, so the laptop's model is picked on the device (GE63 until one is chosen). Nothing is saved on the keyboard; when Candela stops, the keys keep their last colours until something else sets them.",
        adds: &[],
    },
    // No device rules: Alienware's monitors under the same vendor id froze programs
    // and computers when written to, so only the listed ids are opened
    // (docs/protocols/alienfx.md, section 2.6).
    Words {
        id: "alienfx",
        about: "The lighting of Alienware and Dell G laptops (keyboard zones, logos, light bars) and of Alienware Aurora and Area-51 desktops, on the AW-ELC controller, and of the Alienware 13, 17 R3 and 17 R4 and the older Area-51. Not tested on real computers. The controller takes about a second per change, so animated effects look choppy. Where it doesn't say which model it is in, pick the model on the device. Nothing is stored in the controller: when Candela stops, the last colours stay until the computer restarts. Per-key Alienware keyboards, Alienware's external keyboards, mice and monitors aren't supported.",
        adds: &[],
    },
    // No device rules: ITE's ids don't tell the protocol, and a wrong report has hung
    // one of these controllers (docs/protocols/lenovo-legion.md, sections 2.6 and 11).
    Words {
        id: "lenovo_legion",
        about: "The keyboards of Lenovo Legion, LOQ and IdeaPad Gaming laptops from 2020 on: the 4-zone keyboards (2020 to 2024) by zone or with one of their own effects, the Legion 7 and 7S of 2020 and 2021 per key, and the Spectrum per-key keyboards (2022 to 2025) with their light bar, vents and logo. Not tested on real laptops. A Spectrum keyboard shows Candela's colours only while its active profile has an Aurora Sync effect, which you add in Lenovo Vantage or Legion Space. Nothing is saved on the keyboard. The 24-zone keyboards of 2025 (Legion 5, Pro 5, LOQ) and the Legion 9 of 2025 belong to the HID LampArray module.",
        adds: &[],
    },
    // No device rules: ASUS's other products with this report (the AniMe Matrix, the
    // Slash, the Ally) read it differently (docs/protocols/asus-laptop.md, section 1).
    Words {
        id: "asus_laptop_keyboard",
        about: "The USB keyboards of ASUS ROG and TUF laptops, with the light bar, lid logo and rear strip some have: per key, in four zones or in one zone, as the keyboard says. Keyboards without a direct mode show one colour or one of their own effects. Not tested on real laptops. Nothing is saved on the keyboard: it keeps the last colours until the laptop restarts. The AniMe Matrix, the Slash bar and TUF keyboards that aren't on USB aren't driven; keyboards with Windows Dynamic Lighting belong to the HID LampArray module.",
        adds: &[],
    },
    // No device rules: the controller shares its vendor id with Lian Li, so the
    // driver opens only 0CF2:5130 on I²C (docs/protocols/acer-nitro.md, section 2).
    Words {
        id: "acer_nitro",
        about: "The keyboard light of Acer Nitro and Predator laptops with ENE's KB5130 controller on I²C: its keyboard zones, and the logo and extra light where the keyboard lists them, in live colours. Not tested on real laptops. Nothing is saved on the keyboard: the last colours stay until the laptop is switched off. The start-up wave and the keyboard's own effects aren't used.",
        adds: &[],
    },
    // No device rules: one source only, and nobody knows what HP's other
    // controllers make of these messages (docs/protocols/hp-omen.md, section 2).
    Words {
        id: "hp_omen_30l",
        about: "The seven lights of HP's Omen 30L desktop (logo, light bar, front fans, CPU cooler), each in one still colour or off. Whether the controller saves them isn't known, so effects that move aren't sent to it. Not tested on a real 30L. It keeps the last colours when Candela stops. Its own effects aren't used. The OMEN laptops' keyboards have a module of their own.",
        adds: &[],
    },
    // No device rules: the keyboard has no USB ids, it is a call into the laptop's
    // BIOS (docs/protocols/hp-omen.md, section 2).
    Words {
        id: "hp_omen_laptop",
        about: "The four-zone keyboard light of HP OMEN laptops, set through the laptop's BIOS, in still colours. Whether the BIOS saves them isn't known, so effects that move aren't sent, and at most one change a second. Not tested on a real laptop. On Windows it needs administrator rights; on Linux the files of hp-omen-linux-module, a kernel module Candela doesn't install. When Candela stops, the keyboard gets back the colours it had; after a crash or a failed call it keeps Candela's last colours, perhaps even over a restart, and after a failed call Candela leaves it alone until you look for devices again. OMEN Gaming Hub must not set the lighting at the same time. Keyboards with a light for every key aren't driven.",
        adds: &[],
    },
    // No device rules: no USB ids, any headset whose sound says it is one.
    Words {
        id: "usb_audio",
        about: "The standard sound controls of USB headsets Candela has no driver for: sidetone, its level and the microphone's automatic gain, and on Linux the microphone's level and mute too. Any maker's headset whose sound says it is a headset counts; webcams, stand microphones, audio interfaces, speakerphones and Bluetooth headsets don't. Candela reads them from the headset and writes only what you change, again when the headset comes back. Headsets Candela has a driver for get the controls their driver has no setting for. No lighting. Not tested on real headsets.",
        adds: &[],
    },
    // No device rules: 048d:8910 shares its report with the Legion and Gigabyte
    // controllers, and ITE's other ids use other values in the same messages
    // (docs/protocols/ite-laptop-keyboards.md, sections 2 and 2.1).
    Words {
        id: "ite_laptop",
        about: "The per-key keyboards of Clevo and Tuxedo laptops on ITE's 8291 or 829x controller, with live colours on every key, and the light bar some have, in one still colour. Not tested on real laptops. Nothing is saved on the keyboard: when Candela stops, the keys keep their last colours. ITE's other keyboards and light bars in these laptops aren't driven; keyboards with Windows Dynamic Lighting belong to the HID LampArray module.",
        adds: &[],
    },
    // No device rules: the three backlights next to these keyboards are left alone,
    // as every way to colour them is assumed to save (docs/protocols/aorus-laptops.md,
    // sections 1 and 11).
    Words {
        id: "aorus_laptop",
        about: "The keyboards of the AORUS 15 BKF, 16X and 17X laptops, in one still colour. Not tested on real laptops. Each laptop's second light device, which Gigabyte calls the backlight, is never opened, and other Gigabyte laptops aren't driven; keyboards with Windows Dynamic Lighting belong to the HID LampArray module.",
        adds: &[],
    },
    // No device rules: an unknown ROCCAT or Turtle Beach id may speak another of
    // their protocols, where the same report ids mean other things, so the driver
    // opens only the ids it lists (docs/protocols/roccat.md, section 2).
    Words {
        id: "roccat",
        about: "ROCCAT and Turtle Beach keyboards with AIMO lighting: the Magma, Turtle Beach Magma and Magma Mini by zone, and per key the Pyro, Vulcan 100, 120, 121, 122 and TKL, Vulcan Pro, Vulcan TKL Pro (also the Japanese one), Vulcan II, Vulcan II Max, Vulcan II Mini, Vulcan II Mini Air and Turtle Beach Vulcan II TKL Pro. Also ROCCAT's mice: the Kone Pro Air, and on a cable the Kone AIMO, Kone AIMO 16K, Kone Pro, Kone XTD (a few changes a second), Burst Core and Burst Pro (all untested). Nothing is saved on the device unless you turn on a Magma's \"Take over the saved effect\"; when Candela stops, the lighting stored in its active profile comes back (not certain yet for the Mini Air and the mice).",
        adds: &[],
    },
    // No device rules: nobody knows whether the series' other boards speak the
    // keypad's protocol (docs/protocols/turtle-beach-kp7.md, section 2).
    Words {
        id: "turtle_beach_kp7",
        about: "Turtle Beach's Command Series KP7 keypad: its 28 lit keys, the three status lights and the two lights in the wrist rest, live. Nothing is saved on the keypad: soon after Candela stops, its own lighting is back. Untested on real hardware. Close Turtle Beach Swarm II while Candela lights it. The KB5 and KB7 keyboards of the series aren't driven.",
        adds: &[],
    },
    // No device rules: Holtek's vendor id is many makers', and a board updating its
    // firmware has another id (docs/protocols/ducky.md, section 1).
    Words {
        id: "ducky",
        about: "Ducky's One 2 RGB, Shine 7, One 2 RGB TKL and One Series RGB keyboards: each key's colour. The One Series is live, nothing is saved on it, and it should show its profile's lighting again when Candela stops. The others get still colours only, as it isn't known whether they keep each change, and keep the last colours when Candela stops. Untested on real hardware.",
        adds: &[],
    },
    // No device rules: only the three ids are opened, and only when the keyboard
    // answers with its version text (docs/protocols/das-keyboard.md, section 1).
    Words {
        id: "das_keyboard",
        about: "The Das Keyboard 4Q, 5Q and 5QS: each key's colour and the Q button's, live. Untested on real hardware. Nothing is saved on the keyboard. When Candela stops, it keeps the last colours, very likely until it is plugged in again.",
        adds: &[],
    },
    // No device rules: Gigabyte's coolers share the vendor id
    // (docs/protocols/aorus-peripherals.md, section 1).
    Words {
        id: "gigabyte_aorus_mouse",
        about: "Gigabyte's AORUS M2 mouse: its light, live. Untested on real hardware. Nothing is saved on the mouse. When Candela stops, it keeps the last colour, very likely until it is plugged in again. The AORUS ATC800 cooler and C300 Glass case aren't driven.",
        adds: &[],
    },
    // No device rules: the driver takes every product id of VIRPIL's vendor id on
    // its LED collection, as the ids change with a profile or a firmware update
    // (docs/protocols/virpil-vpc.md, section 2.1).
    Words {
        id: "virpil_vpc",
        about: "VIRPIL Controls (VPC) joysticks, throttles and panels: the LEDs of the grips (Constellation Alpha, WarBRD, Alpha Prime) through their stick base, the MongoosT-50CM2 and CM3 throttles' button LEDs, and Control Panel #1 and #2 and the SharKa-50, also chained to another device's OUT/AUX port. Live colours only, 64 of them (four levels per colour); nothing is saved on the device, which shows its profile's colours again when Candela stops. Grips with several LEDs (Alpha Prime, AeroMax, others) are listed by slot, as nobody knows their order yet: find them with the LED walk. On firmware from 2026-10-27 on, a stick base starts with that layout. Close the VPC Configuration Tool and other LED tools while Candela runs.",
        adds: &[],
    },
    // No device rules: only a wheel base's own serial port and a wheel's joystick
    // interface are opened, by exact id (docs/protocols/sim-wheels.md, section 2).
    Words {
        id: "moza_wheel",
        about: "MOZA wheel bases (R3, R5, R9, R12, R16, R21) and the Universal Hub: the rev lights and button lights of the rim on them, on the ES and ESX on or off only, and the light bars of the R16 and R21 Ultra. A game's revs drive the rev lights through a gauge effect. Force feedback and everything stored on the wheel are never touched; the rim shows its own look again when Candela stops. Untested on real wheels. Close MOZA Pit House, SimHub and boxflat while Candela lights the wheel: only one program can use its port. The original CS, the FSR V1 and the CM2 dash aren't driven.",
        adds: &[],
    },
    Words {
        id: "logitech_wheel",
        about: "The five rev lights of Logitech's G29, G27 and G923 (PlayStation/PC, in PC mode), on or off: their colours are fixed. A game's revs drive them through a gauge effect. Force feedback is never touched. Untested on real wheels. The G920, G923 for Xbox, G PRO and RS50 aren't driven.",
        adds: &[],
    },
    // No device rules: Saitek's other devices take other messages
    // (docs/protocols/logitech-x56.md, section 11).
    Words {
        id: "logitech_x56",
        about: "The light of Logitech's (formerly Saitek's) X56: one colour on the stick, one on the throttle, live. Nothing is saved on them, and their axes and buttons are never read. When Candela stops they keep the last colour, very likely until they are plugged in again. Untested on a real X56.",
        adds: &[],
    },
    // No device rules: nobody knows how Creative's other devices read these messages,
    // and the G6 saves every change (docs/protocols/creative-g6.md, section 8).
    Words {
        id: "creative_g6",
        about: "The logo of Creative's Sound BlasterX G6, in one still colour or off. The G6 saves every colour it is told, so effects that move aren't sent to it. It keeps the last colour when Candela stops. Its sound settings are never touched. Untested on a real G6.",
        adds: &[],
    },
    // No device rules for the three monitor drivers: only the ids the description
    // names are opened, and MSI's one id stands for many models told apart by the
    // version they report (docs/protocols/monitor-lighting.md, section 2).
    Words {
        id: "lg_monitor",
        about: "The light ring on the back of LG's UltraGear 27GN950 and 38GL950G monitors: 48 LEDs, live, through the monitor's USB cable to the PC. Only the switch to PC-driven colours and the live colours are sent, never the monitor's other lighting modes or its settings; it goes back to its own lighting soon after Candela stops. Untested on real monitors.",
        adds: &[],
    },
    Words {
        id: "msi_monitor",
        about: "The lighting of MSI's MAG, MPG and NXG monitors that share one USB id, through the monitor's USB cable to the PC: live colours, never saved on the monitor. Candela first asks the monitor which layout it has and leaves it alone when the answer isn't one it knows. When Candela stops the lights go dark; the monitor very likely shows its own lighting again once it is switched off and on. Untested on real monitors.",
        adds: &[],
    },
    Words {
        id: "cooler_master_monitor",
        about: "The light on the stand of Cooler Master's GM27-FQS ARGB and GM34-CWQ ARGB monitors: 47 LEDs, live, through the light's own micro-USB cable to the PC. The monitor's built-in effects, which it saves, are never sent; when Candela stops it should show its own effect again. Untested on real monitors.",
        adds: &[],
    },
    Words {
        id: "hid_lamparray",
        about: "Keyboards, mice, laptops and lights of any maker that work with Windows' Dynamic Lighting: they describe their own lamps (where each one sits, which key it lights, its colours) through the HID LampArray standard. Candela takes the lamps while it runs and gives them back to the device's own lighting when it stops. Only devices no other module drives, and only once it is on: finding one never turns it on.",
        adds: &[],
    },
    Words {
        id: "via",
        about: "Keyboards of any maker with VIA or Vial firmware (QMK), and Sharkoon's SKILLER SGK50 S2, S3 and S4: the keyboard's own effects in Candela's colours, and per-key colours on Vial keyboards with VialRGB. Candela changes the lighting in the keyboard's memory only and writes back what it found when it stops; it never saves the lighting on the keyboard. While another program uses the keyboard (the VIA or Vial app), Candela sends it nothing: if Candela stops then, the keyboard keeps Candela's lighting until Candela opens it again. On keyboards whose keys Candela knows, the keys you change on the Keybinds page are saved on the keyboard. It asks only keyboards it can recognise without sending anything (Vial keyboards and the listed ones); add any other with a device rule. Only once it is on: finding one never turns it on.",
        adds: &[Adds::Rules],
    },
    Words {
        id: "asus_ene_gpu",
        about: "The ENE lighting controller of ASUS graphics cards, reached through the graphics driver's I²C bus.",
        adds: &[],
    },
    Words {
        id: "asus_aura_gpu",
        about: "Older ASUS cards, mostly ROG Strix, reached through the graphics driver's I²C bus: GeForce GTX 10 and 16 and RTX 20, Radeon RX 400 to RX 5700 and Vega, each in one colour. Untested; nothing is saved on the card, which shows its earlier lighting again when Candela stops. Some cards may show a colour only once it is saved: those don't change.",
        adds: &[],
    },
    Words {
        id: "gigabyte_gpu",
        about: "The lighting controllers of Gigabyte and AORUS GeForce GTX 10 to RTX 50 and Radeon RX 6000 to RX 9000 cards, reached through the graphics driver's I²C bus: by card, one colour, up to five zones, or parts of it such as fans and logos. Radeon RX 9000 cards on Windows only where the card has the older five-zone controller. Untested on most cards; nothing is saved on the card.",
        adds: &[],
    },
    Words {
        id: "evga_gpu",
        about: "EVGA's GeForce RTX 30 cards, reached through the graphics driver's I²C bus: the logos on the front, the end plate and the back and the ARGB header, each in one colour. Untested; nothing is saved on the card, which shows its earlier lighting again when Candela stops. Also EVGA's GeForce GTX 1080 FTW, GTX 1070 FTW and GTX 1070 Ti FTW2 in one colour: when Candela stops, a still colour or off that the card showed comes back, an effect of its own doesn't. With still colours only, as whether they save them isn't known: the GTX 1080 Ti cards and the GTX 1080 and 1070 FTW2, each lit part in one colour, and the RTX 20 cards in one colour. The RTX 20 Black cards are found but not lit.",
        adds: &[],
    },
    Words {
        id: "galax_gpu",
        about: "Three Galax and KFA2 cards, reached through the graphics driver's I²C bus: the GeForce RTX 5080 and RTX 5070 Ti EX Gamer 1-Click OC and the RTX 4080 SG 1-Click OC, each in one colour. Untested; nothing is saved on the card, which shows its earlier lighting again when Candela stops. Also eight older RTX 20 and RTX 30 cards, with still colours only, as whether they save them isn't known; one whose lighting controller doesn't say it is Galax's is left alone until the service starts again.",
        adds: &[],
    },
    Words {
        id: "palit_gpu",
        about: "Palit and Gainward cards, GeForce GTX 10 to RTX 50, and PNY's XLR8 cards of the GeForce RTX 20 and 30 series, reached through the graphics driver's I²C bus, each in one colour. Only a card whose lighting controller says it is Palit's, and whose first registers read as expected, is lit. Untested. Cards with firmware 180 or 250 save nothing and, when Candela stops, show their earlier lighting again if it is one that Candela gives too; others only get still colours or an effect of their own, as whether they save them isn't known, and the GTX 10 cards still colours only.",
        adds: &[],
    },
    Words {
        id: "asrock_gpu",
        about: "ASRock's Radeon RX 7900 and RX 9000 cards and its Arc B580 Steel Legend, on Linux only (Radeon cards from Linux 6.15): the ARGB header, the top side and the fans, each in one colour. The lights flash white at each change, so the card gets still colours unless you turn on its Moving effects, at one change a second. Untested; nothing is saved on the card, which keeps the last colours when Candela stops.",
        adds: &[],
    },
    Words {
        id: "pny_gpu",
        about: "PNY's GeForce RTX 40 XLR8 and RTX 50 ARGB Epic-X cards, reached through the graphics driver's I²C bus: one colour each for the fan and the two sides of an RTX 40 card, and every LED of an RTX 50 card. Still colours or an effect of the card's own only, as it isn't known whether the card saves them. A card that doesn't take the first colour is left alone until the service starts again. Untested; the card keeps the last colours when Candela stops.",
        adds: &[],
    },
    Words {
        id: "msi_gpu",
        about: "MSI's GeForce GTX 10 to RTX 50 and Radeon RX 5000 to RX 7000 cards, reached through the graphics driver's I²C bus, each in one colour. RTX 40 cards get still colours only, RTX 50 cards still colours or an effect of the card's own, as it isn't known whether they save them; they keep the last colour when Candela stops. Older cards change live and save nothing; one that had a still colour gets it back when Candela stops. Untested.",
        adds: &[],
    },
    Words {
        id: "colorful_gpu",
        about: "Colorful's GeForce RTX 30 to RTX 50 cards, reached through the graphics driver's I²C bus: one colour, or 38 LEDs on cards such as the RTX 4090 Neptune and the RTX 4070 Vulcan. Also the RTX 2070 SUPER Advanced, with still colours or an effect of its own only. A card whose lighting controller isn't of the kind its ids say is left alone. Untested; the card keeps the last colours when Candela stops.",
        adds: &[],
    },
    Words {
        id: "zotac_gpu",
        about: "Zotac's GeForce RTX 20 to RTX 40 cards, reached through the graphics driver's I²C bus, each in one colour. RTX 50 cards are found but not lit yet. The card keeps every change, so it only gets still colours or an effect of its own, and seldom. Untested; it keeps the last lighting when Candela stops.",
        adds: &[],
    },
    Words {
        id: "powercolor_gpu",
        about: "PowerColor's Red Devil cards, Radeon RX 5700 to RX 9070 XT, reached through the graphics driver's I²C bus, each in one colour. The card keeps every change, so it only gets still colours or an effect of its own, and seldom. One that follows the motherboard's ARGB header is left alone. Untested; it keeps the last lighting when Candela stops.",
        adds: &[],
    },
    Words {
        id: "sapphire_gpu",
        about: "Sapphire's Nitro+ cards, Radeon RX 400, RX 500 and Vega, reached through the graphics driver's I²C bus, each in one colour. Still colours only, as it isn't known whether the card saves them. The RX 5000 to RX 9000 cards are found but not lit: owners report cards whose lighting couldn't be changed any more. Untested; the card keeps the last colour when Candela stops.",
        adds: &[],
    },
    Words {
        id: "nvidia_illumination",
        about: "The lighting zones of NVIDIA graphics cards, such as the Founders Edition's front, top and back lights, through NVIDIA's own driver: NVAPI's illumination zones, on Windows and on Linux with driver 525 or newer. Candela changes only the values the zones show now, never the ones the card keeps, and gives back what they showed when it stops. Cards another graphics card module drives are left to that one.",
        adds: &[],
    },
    Words {
        id: "corsair_dram",
        about: "The light bars of Corsair DDR5 sticks, over the memory's SMBus through PawnIO (needs administrator rights). Only on boards with an AMD processor: Candela can't use Intel's memory bus yet.",
        adds: &[],
    },
    Words {
        id: "superio",
        about: "The motherboard's own fan and pump headers, through its Super I/O chip: Nuvoton NCT6779D to NCT6799D, NCT6701D and NCT5585D, ITE chips with 8-bit duty registers (the first chip of a board), and, experimental, MSI's NCT6687D on the MSI boards the public drivers control. On Windows through PawnIO (needs administrator rights), which also reads the chip's fan speeds, temperatures and voltages; on Linux through the kernel's nct6775, it87 and nct6683 drivers. A header is written only after you pick a mode for it, and it goes back to the board's own control as its settings say. The NCT6683D, the NCT6686D, the NCT6687D on other boards, the second ITE chip of Gigabyte boards, the IT8689E and (from its version 2) the IT8688E on Gigabyte boards, ITE chips whose outputs are set up the other way round, Fintek and older chips are read only; on Windows only headers 2 and 3 of the IT8613E are set. Only once it is on, and with experimental drivers on.",
        adds: &[],
    },
    Words {
        id: "dram_lighting",
        about: "The lighting of RGB memory sticks other than Corsair's DDR5 ones, over the memory's SMBus through PawnIO (needs administrator rights; only on boards with an AMD processor, as Candela can't use Intel's memory bus yet): G.Skill Trident Z5 RGB and Z5 Neo RGB, G.Skill Trident Z RGB, T-Force Delta RGB and GeIL Super Luce RGB, T-Force Xtreem ARGB, Corsair's DDR4 sticks (Vengeance RGB PRO, PRO SL and RS, Dominator Platinum RGB), Kingston FURY Beast and Renegade RGB (still colours only) and HyperX Predator and Fury RGB. Not tested on real sticks yet. Each family has its own switch, off until you turn it on, because a wrong write on the memory bus can harm a stick for good. Candela recognises G.Skill's Trident Z Lighting Control and T-Force Blitz by the folders they install into: if one is in another folder, or Candela can't see where T-Force Blitz runs from, close it before you turn memory lighting on. Candela finds the sticks' makers in the firmware's memory table (on Linux also in the kernel's SPD files), probes nothing for makers it doesn't cover and never writes a stick's memory; nothing is saved on a stick, though whether Kingston's lighting chip keeps what it is sent isn't known yet. Only once you turn it on: it never turns itself on.",
        adds: &[],
    },
    Words {
        id: "asus_rog_lcd",
        about: "The LCD on ROG motherboards such as the Crosshair X870E Extreme.",
        adds: &[],
    },
    Words {
        id: "corsair_lcd",
        about: "The round screens of Corsair's iCUE LINK LCD pump cover, iCUE LINK XD5 and XD6 ELITE LCD, ELITE LCD pump caps, XC7 ELITE LCD block and NAUTILUS LCD CAP: Candela's pictures, live, with nothing stored on the screen, which gets its own display back whenever Candela stops. The iCUE NEXUS isn't driven.",
        adds: &[],
    },
    Words {
        id: "deepcool_digital",
        about: "The status displays of DeepCool's Digital coolers and cases (AK, AG, LS SE, LD, LQ and LP coolers, the Digital Pro, G2 and Nyx models, the ASSASSIN IV VC VISION, the CH cases): temperatures, loads, power, clock and fan speeds from Candela's sensors, about once a second, in °C or °F. Nothing is saved on the display.",
        adds: &[],
    },
    Words {
        id: "asus_ryujin_lcd",
        about: "The screens of the ROG Ryujin II (320×240) and Ryujin III Extreme (640×480, firmware 0104 or newer): Candela's dashboards. Each is off, and untouched, until you turn it on under Devices. While the Ryujin II shows pictures it gives no coolant or speed readings, maybe until the next power cut. Nothing is stored on the cooler, and pump and fans aren't touched. Untested.",
        adds: &[],
    },
    Words {
        id: "deepcool_lcd",
        about: "The picture screens in the pump heads of DeepCool's LT360 VISION, SPARTACUS 360 and 420, LM240 and LM360 (WinUSB on Windows): Candela's dashboards. Nothing is stored on the cooler; rotation and brightness are done in the picture. Pump, fans and lights stay with the motherboard. Untested.",
        adds: &[],
    },
    Words {
        id: "elgato_stream_deck",
        about: "Elgato Stream Decks as a screen: one picture or dashboard seen through the keys, the + and + XL's touch strip and the Neo's info bar. Untested on real hardware. Each deck is off, and untouched, until you turn it on under Devices. Quit Elgato's Stream Deck app first: only one program can draw on the keys. Pressing keys and turning dials does nothing in Candela. Nothing is stored on the deck, which shows its own picture again when you turn it off.",
        adds: &[],
    },
    Words {
        id: "idcooling_lcd",
        about: "The 240×240 screen of ID-COOLING's FX240 LCD and FX360 LCD: Candela's dashboards. Nothing is stored on the cooler; rotation and brightness are done in the picture. Pump and fans stay with the motherboard. Untested.",
        adds: &[],
    },
    Words {
        id: "lianli_hid_lcd",
        about: "The screens of Lian Li AIO pump heads that talk HID.",
        adds: &[],
    },
    Words {
        id: "lianli_tl_lcd",
        about: "The screens of UNI FAN TL LCD fans, each fan a USB device of its own. The fans' lighting and speed are on their controller, which this module leaves alone.",
        adds: &[],
    },
    Words {
        id: "lianli_usb_lcd",
        about: "Lian Li screens on raw USB (WinUSB on Windows): the HydroShift II LCD and OLED Curve, the Lancool 207 Digital, the Universal Screen 8.8″ and its LED ring, the Vision 9.2″, the TL Flex and SL Infinity Flex LCDs, and the screens of the UNI FAN SL V3 and TL V2 wireless LCD fans.",
        adds: &[],
    },
    Words {
        id: "msi_coreliquid_lcd",
        about: "The screens of MSI's MEG Coreliquid S360 and S280 and Coreliquid X360 and X240 coolers: the page of numbers they draw themselves, with up to five values you pick. No pictures, as the screen would store them. Each is off, and untouched, until you turn it on under Devices, because it may keep the page for good: when Candela stops, the page stays, with zeros, until MSI Center brings your own back. The screens of the D360, D240 and K360 aren't driven. Untested.",
        adds: &[],
    },
    Words {
        id: "thermalright_digital",
        about: "The digit display of Thermalright's digital coolers (Assassin X 120 R, Peerless Assassin 120, RK120, AK120, Frozen Horizon and Frozen Magic Digital, LC1, LC2, the LF series, CZ1): the values you pick, CPU temperature and usage at first. Nothing is saved on the display; it goes dark when Candela stops.",
        adds: &[],
    },
    Words {
        id: "thermalright_hid_lcd",
        about: "Thermalright's cooler screens that talk HID, from 240×240 to 1280×480 (Frozen Warframe, Elite Vision, Core Vision, Trofeo Vision and others), for Candela's dashboards. The screen says which model it is; nothing is stored on it. Untested.",
        adds: &[],
    },
    Words {
        id: "thermalright_usb_lcd",
        about: "Thermalright's cooler screens on raw USB (WinUSB on Windows), from 320×240 to 1920×462 (Grand Vision, Core Vision, Stream Vision, Mjolnir Vision, Trofeo Vision and others), for Candela's dashboards. The screen says which model it is; nothing is stored on it. Untested.",
        adds: &[],
    },
    Words {
        id: "thermalright_disk_lcd",
        about: "Thermalright's cooler screens that the system takes for an empty USB disk (240×240, 320×240 or 320×320, such as the Frozen Warframe 420 Black ARGB's), for Candela's dashboards. Other disks are never opened. The screen says which size it is; Candela stores nothing on it. On Windows it needs administrator rights. Untested.",
        adds: &[],
    },
    Words {
        id: "thermaltake_lcd",
        about: "The 3.9-inch screens (480×128) of Thermaltake's Tower 500 case and RC Pro cooler, and the round 2.1-inch one (480×480) of the Toughliquid Ultra and Floe RC Ultra: Candela's dashboards. Nothing is stored on them. The coolers' screens are only driven with firmware 1.0.5.4. Untested.",
        adds: &[],
    },
    Words {
        id: "nzxt_kraken_lcd",
        about: "The screens of NZXT's Kraken coolers. The Kraken 2023 Elite, 2024 Elite and 2024 Plus, and the Kraken 2023 on firmware 2, show Candela's dashboards, streamed the way NZXT CAM streams them and never stored in the cooler's picture memory; every Kraken with a screen can go back to its own liquid-temperature screen. On Windows the frames go through WinUSB, which must be bound to the cooler's frame interface.",
        adds: &[],
    },
    Words {
        id: "steelseries_base_screen",
        about: "The small OLED screens in the base stations of SteelSeries' Arctis Nova Pro Wireless and Arctis Nova Pro (GameDAC) headsets: Candela's dashboards in one colour, live, with nothing stored on the base, which shows its own screen again when Candela stops. The picture moves by a pixel every minute against burn-in. The headset's settings and battery are the SteelSeries module's. Untested.",
        adds: &[],
    },
    Words {
        id: "turing_smart_screen",
        about: "Turing Smart Screens and XuanFang panels: small USB screens on a serial port that show Candela's dashboards.",
        adds: &[],
    },
    Words {
        id: "turing_usb_lcd",
        about: "Turing (TURZX) screens that are a USB device of their own (WinUSB on Windows), from 2.1″ to 14.5″: Candela's dashboards and the brightness. Nothing is stored in the screen; its own clip returns when it loses power. Untested.",
        adds: &[],
    },
    Words {
        id: "valkyrie_lcd",
        about: "The 480×480 screen of the Valkyrie VK B360-LCD cooler (WinUSB on Windows): Candela's dashboards. Nothing is stored on the cooler; rotation and brightness are done in the picture. Pump, fans and lights stay with the motherboard. Valkyrie's other screens aren't supported. Untested.",
        adds: &[],
    },
];

/// The driver modules, in the drivers' order: one per module the descriptors name,
/// with its main driver's name and vendor (the driver whose id it has), and the
/// Modules page's words for it.
pub static PROTOCOLS: LazyLock<Vec<Protocol>> = LazyLock::new(|| {
    candela_drivers::DRIVERS
        .iter()
        .filter(|d| d.module == d.id)
        .map(|d| {
            let words = WORDS.iter().find(|w| w.id == d.id);
            Protocol {
                id: d.id,
                name: d.name,
                vendor: d.vendor,
                about: words.map_or("", |w| w.about),
                kind: kind_of(d),
                adds: words.map_or(&[], |w| w.adds),
                smbus: matches!(d.open, Open::Smbus),
            }
        })
        .collect()
});

/// What a driver's module is to the Modules page: `"screen"`, `"lighting"`,
/// `"fans"` for fan or pump headers without lighting (the board's own),
/// `"settings"` for a device's own settings without lighting (a headset's), or
/// `"readings"` for a device that is only read (a power supply, the Edge Hub, a fan
/// hub).
fn kind_of(d: &candela_drivers::Descriptor) -> &'static str {
    if d.has(Control::Screen) {
        "screen"
    } else if d.has(Control::Lighting) {
        "lighting"
    } else if d.has(Control::Fans) || d.has(Control::Pump) {
        "fans"
    } else if d.has(Control::Settings) {
        "settings"
    } else {
        "readings"
    }
}

/// The modules that are tools: they drive no device, so nothing installs them but
/// the user, and installing one looks for no devices.
pub const TOOLS: &[Protocol] = &[Protocol {
    id: crate::capture::MODULE_ID,
    name: "Device capture",
    vendor: "Candela",
    about: "Records what a maker's app sends to a device while you change its settings one labelled step at a time, and lists which bytes each step changed, for adding the device to Candela. Exports for Wireshark and for an issue report. Nothing else to install: it uses Windows' own USB tracing (capturing needs administrator rights) or usbmon on Linux. Keys and mouse movements are left out, and what a keyboard sends on its maker's channel keeps only its length unless you keep it.",
    kind: "tool",
    adds: &[],
    smbus: false,
}, Protocol {
    id: crate::agents::MODULE_ID,
    name: "Coding agents",
    vendor: "Candela",
    about: "Lights for coding agents such as Claude Code and Codex: the keyboard, or the devices you choose, glows in one colour while an agent waits for your answer, in another while it works and in a third once it is done. The agents run a small command of Candela's at those moments (their hooks); this page shows the lines to paste into their settings. Only the state, the agent's name and its session's id reach Candela, and nothing leaves this PC.",
    kind: "tool",
    adds: &[],
    smbus: false,
}, Protocol {
    id: crate::gpu_test::MODULE_ID,
    name: "GPU stability test",
    vendor: "Candela",
    about: "Checks whether a graphics card computes correctly under game-like loads (frames at 60, 144 and 240 fps, spikes, loading screens, bursts after idle, memory traffic): every result is checked, and the clocks and voltages the card ran at are recorded, so you see which ones were tested and where an error happened. While it is on it also watches the driver's log for resets and crashes and keeps the card's last readings and the game that ran. The test itself changes nothing on the card. On the Performance page it adds a Stability and tuning section to each card: the tests, and automatic tuning (Efficient, Balanced, Faster) that tries values one at a time within strict rules, checks each with the test and puts stock back at the end; a result goes on the card only when you apply it. Needs a Vulkan driver.",
    kind: "tool",
    adds: &[],
    smbus: false,
}, Protocol {
    id: crate::keyboard::MODULE_ID,
    name: "Keyboard layouts",
    vendor: "Candela",
    about: "Windows keyboard layouts of your own: any layout Windows has, with the keys where you want them. Type on a German keyboard with the US layout and keep Y and Z where they are printed, or change any two character keys over. Candela makes a real Windows layout and puts it into your list of keyboards: you change to it with Win+Space, letters and shortcuts move together, and it works in every program, also while Candela isn't running. Putting one on the PC or taking it off asks for Windows' permission. Windows on a PC with an x64 processor; the sign-in screen keeps its own keyboard, and Japanese and Korean layouts can't be changed. Your layouts stay in Windows when you turn this module off: remove them on its page first if you no longer want them.",
    kind: "tool",
    adds: &[],
    smbus: false,
}];

/// The War Thunder module's id: its settings' key (`games.war_thunder`).
pub const WAR_THUNDER: &str = "war_thunder";
/// The WireView module's id: its settings' key (`sensors.wireview`).
pub const WIREVIEW: &str = "wireview";
/// The Wave Link module's id: its settings' key (`wavelink`).
pub const WAVELINK: &str = "wavelink";
/// The Audio effects module's id: its settings' key (`micfx`).
pub const MICFX: &str = "micfx";

/// Whether the Modules page lists module `id` on this PC. Wave Link is an app for
/// Windows, and the Audio effects run in a Windows audio plugin: elsewhere they are
/// left out, unless one is on already (so it can be turned off). `windows_audio`:
/// Windows, or the demo, which pretends to be it.
pub fn listed_here(id: &str, windows_audio: bool, installed: bool) -> bool {
    windows_audio || installed || !matches!(id, WAVELINK | MICFX)
}

/// Game integrations built into Candela that are installed like modules.
pub const GAMES: &[Protocol] = &[Protocol {
    id: WAR_THUNDER,
    name: "War Thunder",
    vendor: "Gaijin Entertainment",
    about: "Reads War Thunder's local telemetry (http://127.0.0.1:8111) while the game runs: speed, altitude, engine, damage, and kills and deaths from the game's messages, as signals and events for the lighting. Nothing touches the game: it only asks the game's own telemetry page, which the game serves for that.",
    kind: "game",
    adds: &[],
    smbus: false,
}];

/// Sensor sources for one product, installed like modules.
pub const SENSORS: &[Protocol] = &[Protocol {
    id: WIREVIEW,
    name: "WireView Pro II",
    vendor: "Thermal Grizzly",
    about: "The graphics card's power connector, measured by the WireView Pro II over its USB data cable: power, current per pin and its imbalance, voltage, temperature and faults, as sensors and signals. Found by its serial port (USB id 0483:5740); one can be set in Settings → This PC.",
    kind: "sensor",
    adds: &[],
    smbus: false,
}];

/// Effects for microphones and outputs, installed like modules, without a device
/// of their own (the Modules page's "Audio"): an app's effects that Candela keeps
/// working, and Candela's own (the Elgato Wave microphones' own settings are the
/// `elgato_wave` driver's module).
pub const MIC_EFFECTS: &[Protocol] = &[
    Protocol {
        id: WAVELINK,
        name: "Wave Link",
        vendor: "Elgato",
        about: "Re-arms the effects Elgato Wave Link 3 sometimes leaves dead after sign-in or waking (noise removal, Voice Focus and any other effect on its channels and inputs): switched on, but doing nothing until they are switched off and on again. Candela talks to Wave Link on this PC only and only switches effects that are already there on or off: levels, routing and the microphone's own settings are never touched. Windows 11; experimental, not tried with a real Wave Link yet. Its card is on the Audio page, under Inputs.",
        kind: "mic_effect",
        adds: &[],
        smbus: false,
    },
    Protocol {
        id: MICFX,
        name: "Audio effects",
        vendor: "Candela",
        about: "Candela's own effects for each microphone and each output, set up on each device's page on the Audio page, under Devices. For a microphone: an input gain, low cut, click removal (mouse and keyboard clicks), noise removal (RNNoise, or DeepFilterNet for stronger removal), a noise gate that listens for the voice, an equaliser of up to ten bands, a compressor and a limiter, with the presets Clean voice and Broadcast. For speakers and headphones: the equaliser, a compressor and a limiter, with the presets Flat, Bass boost, Clear voices and Night. On Windows they run in Candela's audio plugin on the microphones and outputs you choose, so every app records or plays the processed sound; putting the plugin on a device or taking it off asks for Windows' permission and restarts Windows Audio. With them come audio mixes (the Audio page's Mixer): programs, outputs and other inputs as channels with a stream level and a level you hear, mixed into the microphone the plugin is on, so every app recording it gets voice and mix, without a driver. Experimental. Not supported on Linux yet.",
        kind: "mic_effect",
        adds: &[],
        smbus: false,
    },
];

/// Every module: the driver modules, the games, the sensor sources, the
/// microphone effects, then the tools.
pub fn all() -> impl Iterator<Item = &'static Protocol> {
    PROTOCOLS.iter().chain(GAMES).chain(SENSORS).chain(MIC_EFFECTS).chain(TOOLS)
}

/// The optional modules with settings of their own (games, sensor sources,
/// microphone effects), which settings from before can use already; not the tools.
fn with_settings() -> impl Iterator<Item = &'static Protocol> {
    GAMES.iter().chain(SENSORS).chain(MIC_EFFECTS)
}

pub fn find(id: &str) -> Option<&'static Protocol> {
    all().find(|p| p.id == id)
}

/// The module that installs driver `driver` (its descriptor's), if it has one.
pub fn of_driver(driver: &str) -> Option<&'static Protocol> {
    find(candela_drivers::descriptor(driver)?.module)
}

/// Driver modules only the user installs, never the first device search: HID
/// LampArray drives any maker's keyboards, mice and laptops that Windows'
/// Dynamic Lighting (or their maker's app) drives too, VIA any maker's QMK
/// keyboards that the VIA and Vial apps set up, and the motherboard's fan headers
/// are the board's own (and its maker's fan programs'), so they wait to be asked.
/// Memory sticks of other makers than Corsair wait too: a wrong write on the
/// memory bus can harm a stick for good, so that module (and each of its
/// families) is the user's choice. So do the HP OMEN laptops' keyboards: their
/// colours go through the laptop's BIOS, whose method also sets the fans and the
/// power limits. So do any maker's USB headsets, whose sound devices it reads.
/// (In the order of the drivers' list, as [`not_installed`] gives them.)
const CHOSEN_ONLY: &[&str] = &[
    candela_drivers::usb_audio::DRIVER,
    candela_drivers::hp_omen_laptop::DRIVER,
    candela_drivers::hid_lamparray::DRIVER,
    candela_drivers::via::DRIVER,
    candela_sensors::superio::DRIVER,
    candela_smbus::dram_lighting::DRIVER,
];

/// Whether module `id` is optional (a tool, a game, a sensor source, a microphone
/// effect or a driver only the user installs): never installed until chosen,
/// unless the settings already use it.
fn is_optional(id: &str) -> bool {
    TOOLS.iter().chain(with_settings()).any(|t| t.id == id) || CHOSEN_ONLY.contains(&id)
}

/// Whether the settings use optional module `id` already (from before it was a
/// module): War Thunder set up (its name, address, log folder or HUD messages) or
/// named in profiles, reactions, thresholds, automatic profiles, the on-screen
/// display, screens or fan curves; WireView with its port set or its signals named
/// there; Wave Link with its settings changed from the defaults (seen on this PC,
/// effects remembered, or re-arming by itself turned off); the microphone effects
/// with a microphone's effects on or their settings changed. Off in its own
/// settings counts as not used. `text` is those parts of the settings as JSON (see
/// [`used_text`]).
pub fn used(
    id: &str,
    games: &candela_games::GamesConfig,
    sensors: &candela_sensors::SensorConfig,
    wavelink: &candela_audio::wavelink::Settings,
    micfx: &BTreeMap<String, crate::micfx::Microphone>,
    text: &str,
) -> bool {
    match id {
        WAR_THUNDER => {
            let wt = &games.war_thunder;
            let set_up = wt.player_name.as_deref().is_some_and(|n| !n.trim().is_empty())
                || wt.url != candela_games::WarThunderConfig::default().url
                || wt.find_name_in_logs
                || wt.game_logs.is_some()
                || !wt.hud_patterns.is_empty()
                || wt.overspeed_warning != candela_games::WarThunderConfig::default().overspeed_warning
                || wt.overg_warning != candela_games::WarThunderConfig::default().overg_warning;
            let id = candela_games::WAR_THUNDER_ID;
            wt.enabled
                && (set_up
                    || text.contains(&format!("\"{id}."))
                    || text.contains(&format!("\"{id}\""))
                    || text.to_ascii_lowercase().contains(candela_games::WAR_THUNDER_PROCESS))
        }
        WIREVIEW => {
            sensors.wireview
                && (sensors.wireview_port.as_deref().is_some_and(|p| !p.trim().is_empty())
                    || text.contains("\"wireview.")
                    || text.contains("sensor:wireview/"))
        }
        WAVELINK => *wavelink != candela_audio::wavelink::Settings::default(),
        MICFX => crate::micfx::used(micfx),
        _ => false,
    }
}

/// The parts of the settings that can name a game's or sensor's signals, as JSON
/// text for [`used`].
fn used_text(cfg: &Config) -> String {
    let profiles = without_default_reactions(serde_json::to_value(&cfg.profiles).unwrap_or_default());
    serde_json::to_string(&(
        &profiles,
        &cfg.thresholds,
        &cfg.games.auto_profiles,
        &cfg.osd,
        &cfg.lcds,
        &cfg.fans,
        &cfg.fan_curves,
    ))
    .unwrap_or_default()
}

/// Profiles (as JSON) without War Thunder's default reactions
/// as Candela made them: every first profile had War Thunder's until it became a
/// module, so only reactions the user set up or changed say that a game is used.
fn without_default_reactions(mut profiles: serde_json::Value) -> serde_json::Value {
    use candela_core::reactions::ReactionRule;
    for scene in profiles.as_object_mut().into_iter().flat_map(|m| m.values_mut()) {
        if let Some(list) = scene.get_mut("reactions").and_then(serde_json::Value::as_array_mut) {
            list.retain(|r| {
                !serde_json::from_value::<ReactionRule>(r.clone())
                    .is_ok_and(|r| candela_core::scene::is_default_war_thunder_reaction(&r))
            });
        }
    }
    profiles
}

/// The optional modules (games, sensor sources, microphone effects) the settings
/// use already.
fn used_optional(cfg: &Config) -> Vec<&'static str> {
    let text = used_text(cfg);
    with_settings()
        .filter(|p| used(p.id, &cfg.games, &cfg.sensors, &cfg.wavelink, &cfg.micfx, &text))
        .map(|p| p.id)
        .collect()
}

/// For a configuration file from before the optional modules (format 1, read as
/// plain JSON): adds those its settings use to its installed modules, so War
/// Thunder and the WireView (and Wave Link or the microphone effects, for a file
/// with their settings) keep working. A file whose modules aren't decided yet gets them at the first device
/// search instead ([`initial`]).
pub fn migrate(mut file: serde_json::Value) -> serde_json::Value {
    let read = |key: &str| file.get(key).cloned().unwrap_or(serde_json::Value::Null);
    let games: candela_games::GamesConfig = serde_json::from_value(read("games")).unwrap_or_default();
    let sensors: candela_sensors::SensorConfig = serde_json::from_value(read("sensors")).unwrap_or_default();
    let wavelink: candela_audio::wavelink::Settings = serde_json::from_value(read("wavelink")).unwrap_or_default();
    let micfx: BTreeMap<String, crate::micfx::Microphone> = serde_json::from_value(read("micfx")).unwrap_or_default();
    let text = serde_json::to_string(&[
        without_default_reactions(read("profiles")),
        read("thresholds"),
        file.pointer("/games/auto_profiles").cloned().unwrap_or_default(),
        read("osd"),
        read("lcds"),
        read("fans"),
        read("fan_curves"),
    ])
    .unwrap_or_default();
    let Some(chosen) = file.get_mut("modules").and_then(serde_json::Value::as_array_mut) else {
        return file;
    };
    for p in with_settings() {
        if used(p.id, &games, &sensors, &wavelink, &micfx, &text) && !chosen.iter().any(|m| m == p.id) {
            tracing::info!("the settings use {}: installed as a module", p.name);
            chosen.push(p.id.into());
        }
    }
    file
}

/// The modules whose devices a component with `fit` lights: the fit's own module
/// (`lianli_wireless:42`, `corsair_icue_link:1`), for `corsair_rgb` both of
/// Corsair's modules with RGB channels and ports, and for `argb` every module whose
/// controllers have plain ARGB ports.
pub fn fit_modules(fit: &str) -> &'static [&'static str] {
    match fit.split(':').next().unwrap_or_default().trim() {
        "corsair_rgb" => &["corsair_lighting_node", "corsair_commander_core"],
        "argb" => &[
            "corsair_lighting_node",
            "corsair_commander_core",
            "asus_aura_usb",
            "msi_mystic_light",
            "gigabyte_rgb_fusion2",
            "asrock_polychrome_usb",
            "nzxt",
            "thermaltake",
            "cooler_master",
            "razer",
        ],
        "corsair_icue_link" => &["corsair_icue_link"],
        "lianli_wireless" => &["lianli_wireless"],
        _ => &[],
    }
}

/// Whether module `id` (or the module of driver `id`) is installed: every driver's
/// module counts as installed until the setting is decided, an optional one only
/// once chosen (or while the settings use it).
pub fn installed(cfg: &Config, id: &str) -> bool {
    // A manufacturer's package is on or off by itself (makers.rs): none of its devices
    // is there while it is off.
    if candela_maker::maker_of(id).is_some() {
        return true;
    }
    let module = candela_drivers::descriptor(id).map_or(id, |d| d.module);
    match &cfg.modules {
        Some(chosen) => chosen.iter().any(|x| x == module),
        None if is_optional(module) => used_optional(cfg).contains(&module),
        None => true,
    }
}

/// The optional modules installed (games, sensor sources, microphone effects,
/// tools), for the website to show or hide what belongs to them.
pub fn optional_installed(cfg: &Config) -> Vec<&'static str> {
    with_settings().chain(TOOLS).map(|p| p.id).filter(|id| installed(cfg, id)).collect()
}

/// Driver names of the modules that aren't installed, for the device searches.
pub fn not_installed(cfg: &Config) -> Vec<String> {
    candela_drivers::DRIVERS
        .iter()
        .filter(|d| !installed(cfg, d.module))
        .map(|d| d.id.to_string())
        .collect()
}

/// Hardware on this PC that a module supports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FoundHw {
    /// The module's id (driver name).
    pub module: &'static str,
    pub vendor: String,
    pub name: String,
    pub vid: String,
    pub pid: String,
    /// The supported entry it matched has been tested on real hardware.
    pub tested: bool,
    /// How many of them are connected.
    pub count: usize,
    /// A device rule matched it (not the module's own list).
    pub rule: Option<String>,
}

impl FoundHw {
    pub fn ids(&self) -> Option<(u16, u16)> {
        let hex = |s: &str| u16::from_str_radix(s, 16).ok();
        Some((hex(&self.vid)?, hex(&self.pid)?))
    }
}

/// One USB device as found: its ids, and for HID interfaces their usage page.
struct Seen {
    vid: u16,
    pid: u16,
    /// The same physical device (several HID interfaces, or USB and HID lists).
    key: String,
}

/// The connected hardware the modules support, found without opening anything:
/// the USB device list (exact ids), then the HID interfaces for entries that match
/// any product of a vendor by its usage page, and the device rules.
pub fn scan(rules: &[DeviceRule]) -> Vec<FoundHw> {
    let lighting = candela_drivers::supported_devices();
    let aio = candela_lcd::supported_lighting();
    let mut lcds = candela_lcd::supported_lcds();
    lcds.extend(candela_lcd::supported_disk_lcds());
    let hex = |v: u16| format!("{v:04x}");
    let mut out: Vec<FoundHw> = Vec::new();
    let mut keys: BTreeSet<(String, String)> = BTreeSet::new();
    let mut add = |module: &'static str, vendor: &str, name: &str, seen: &Seen, tested: bool, rule: Option<String>, keys: &mut BTreeSet<(String, String)>| {
        if !keys.insert((module.to_string(), seen.key.clone())) {
            return;
        }
        let (vid, pid) = (hex(seen.vid), hex(seen.pid));
        if let Some(f) = out.iter_mut().find(|f| f.module == module && f.vid == vid && f.pid == pid && f.name == name) {
            f.count += 1;
            return;
        }
        out.push(FoundHw {
            module,
            vendor: vendor.to_string(),
            name: name.to_string(),
            vid,
            pid,
            tested,
            count: 1,
            rule,
        });
    };
    // Every USB device by its ids (HID ones too: one entry per device).
    let usb: Vec<Seen> = match nusb::list_devices().wait() {
        Ok(list) => list
            .map(|d| Seen {
                vid: d.vendor_id(),
                pid: d.product_id(),
                key: format!("{:04x}:{:04x}:{}", d.vendor_id(), d.product_id(), usb_location(&d)),
            })
            .collect(),
        Err(e) => {
            tracing::debug!("listing USB devices: {e}");
            Vec::new()
        }
    };
    for seen in &usb {
        let ids = (seen.vid, seen.pid);
        if let Some(e) = lighting.iter().find(|e| e.pid.is_some() && (e.vid, e.pid.unwrap_or(0)) == ids) {
            add(module_of(e.driver), e.vendor, e.name, seen, !e.experimental, None, &mut keys);
        }
        if let Some(e) = aio.iter().find(|e| (e.vid, e.pid) == ids) {
            add(module_of(e.driver), e.vendor, e.name, seen, !e.experimental, None, &mut keys);
        }
        if let Some(e) = lcds.iter().find(|e| (e.vid, e.pid) == ids) {
            add(module_of(e.driver), e.vendor, e.name, seen, !e.experimental, None, &mut keys);
        }
    }
    // Entries for any product of a vendor need the HID usage page; rules match HID
    // interfaces too.
    let any_product: Vec<_> = lighting.iter().filter(|e| e.pid.is_none()).collect();
    let ruled: Vec<(&DeviceRule, candela_drivers::SupportedDevice)> =
        rules.iter().filter_map(|r| r.entry().map(|e| (r, e))).collect();
    if !any_product.is_empty() || !ruled.is_empty() {
        match candela_drivers::hid_util::search::list_all() {
            Ok(api) => {
                for info in api.device_list() {
                    // Two units of one model count twice, even when they report one
                    // serial number (every Lian Li UNI hub does).
                    let seen = || Seen {
                        vid: info.vendor_id(),
                        pid: info.product_id(),
                        key: candela_drivers::hid_util::physical_key(info),
                    };
                    if let Some(e) = any_product.iter().find(|e| e.takes(info, rules)) {
                        let (vendor, name) = candela_drivers::found_names(e, info);
                        add(module_of(e.driver), &vendor, &name, &seen(), !e.experimental, None, &mut keys);
                    } else if let Some((r, e)) = ruled.iter().find(|(_, e)| e.matches(info)) {
                        let name = if r.name.trim().is_empty() { e.name } else { r.name.trim() };
                        add(module_of(e.driver), e.vendor, name, &seen(), false, Some(r.id.clone()), &mut keys);
                    }
                }
            }
            Err(e) => tracing::debug!("listing HID devices: {e}"),
        }
    }
    out
}

/// The module a driver name belongs to (the static id, for the found list).
fn module_of(driver: &str) -> &'static str {
    of_driver(driver).map_or("other", |p| p.id)
}

/// Where a USB device sits (bus and ports), so two of the same kind count twice.
fn usb_location(d: &nusb::DeviceInfo) -> String {
    let ports: Vec<String> = d.port_chain().iter().map(u8::to_string).collect();
    format!("{}-{}", d.bus_id(), ports.join("."))
}

/// The modules installed at first: those whose hardware is connected (`found`) or
/// was before (devices and screens in the settings, by their drivers), and the
/// SMBus ones; then the optional modules the settings use already. Never a tool,
/// nor a driver only the user installs ([`CHOSEN_ONLY`]).
pub fn initial(found: &[FoundHw], cfg: &Config) -> Vec<String> {
    let mut known: BTreeSet<&'static str> = found.iter().map(|f| f.module).collect();
    let module_of_id = |id: &String| id.split(':').next().and_then(of_driver).map(|p| p.id);
    known.extend(cfg.devices.keys().chain(cfg.lcds.keys()).filter_map(module_of_id));
    let used = used_optional(cfg);
    PROTOCOLS
        .iter()
        .filter(|p| (p.smbus || known.contains(p.id)) && !is_optional(p.id))
        .chain(with_settings().filter(|p| used.contains(&p.id)))
        .map(|p| p.id.to_string())
        .collect()
}

/// Found hardware whose module isn't installed, for the Devices page.
pub fn missing(found: &[FoundHw], cfg: &Config) -> Vec<FoundHw> {
    found
        .iter()
        .filter(|f| f.module != "other" && !installed(cfg, f.module))
        .cloned()
        .collect()
}

/// Installs or removes module `id` in the setting (when it isn't decided yet,
/// every driver's module counts as installed until then, and the optional ones the
/// settings use). Returns whether anything changed.
pub fn set_installed(cfg: &mut Config, id: &str, on: bool) -> bool {
    if cfg.modules.is_none() {
        let used = used_optional(cfg);
        let all: Vec<String> =
            PROTOCOLS.iter().map(|p| p.id).filter(|id| !is_optional(id)).chain(used).map(str::to_string).collect();
        cfg.modules = Some(all);
    }
    let chosen = cfg.modules.get_or_insert_with(Vec::new);
    let was = chosen.iter().any(|x| x == id);
    if was == on {
        return false;
    }
    if on {
        chosen.push(id.to_string());
    } else {
        chosen.retain(|x| x != id);
    }
    // Catalogue order, so the file stays tidy.
    chosen.sort_by_key(|x| all().position(|p| p.id == x).unwrap_or(usize::MAX));
    true
}

/// The udev rules in the docs, checked against the drivers.
#[cfg(test)]
mod udev;

#[cfg(test)]
mod tests {
    use super::*;

    fn hw(module: &'static str) -> FoundHw {
        FoundHw {
            module,
            vendor: "V".into(),
            name: "N".into(),
            vid: "0001".into(),
            pid: "0002".into(),
            tested: false,
            count: 1,
            rule: None,
        }
    }

    #[test]
    fn every_supported_driver_has_a_module() {
        let known: Vec<&str> = PROTOCOLS.iter().map(|p| p.id).collect();
        for entry in crate::web::supported_list() {
            if let Some(driver) = entry["driver"].as_str() {
                // Its own, or the one its descriptor names (the Universal Screen's
                // lighting comes with its screen's).
                assert!(of_driver(driver).is_some_and(|p| known.contains(&p.id)), "no module for driver {driver}");
            }
        }
        let mut ids = known.clone();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), PROTOCOLS.len(), "module ids are unique");
    }

    #[test]
    fn the_first_choice_is_what_this_pc_has() {
        let mut cfg = Config::default();
        cfg.devices.insert("asus_rog_mouse:0b05:1d7a:abc".into(), Default::default());
        let chosen = initial(&[hw("corsair_lighting_node")], &cfg);
        assert_eq!(
            chosen,
            ["corsair_lighting_node", "asus_rog_mouse", "asus_ene_gpu", "asus_aura_gpu", "gigabyte_gpu", "evga_gpu", "galax_gpu", "palit_gpu", "asrock_gpu", "pny_gpu", "msi_gpu", "colorful_gpu", "zotac_gpu", "powercolor_gpu", "sapphire_gpu", "nvidia_illumination", "corsair_dram"]
        );
        // Until the setting is decided every module counts as installed, but those
        // only the user installs.
        assert!(installed(&cfg, "keychron_qmk") && not_installed(&cfg) == CHOSEN_ONLY);
        cfg.modules = Some(chosen);
        assert!(!installed(&cfg, "keychron_qmk"));
        assert!(not_installed(&cfg).contains(&"keychron_qmk".to_string()));
        assert_eq!(missing(&[hw("keychron_qmk"), hw("corsair_lighting_node")], &cfg), [hw("keychron_qmk")]);
    }

    #[test]
    fn installing_and_removing_keeps_catalogue_order() {
        let mut cfg = Config {
            modules: Some(vec!["corsair_dram".into()]),
            ..Config::default()
        };
        assert!(set_installed(&mut cfg, "corsair_lighting_node", true));
        assert!(!set_installed(&mut cfg, "corsair_lighting_node", true), "already installed");
        assert_eq!(cfg.modules.as_deref().unwrap(), ["corsair_lighting_node", "corsair_dram"]);
        assert!(set_installed(&mut cfg, "corsair_dram", false));
        assert_eq!(cfg.modules.as_deref().unwrap(), ["corsair_lighting_node"]);
        // Undecided: everything was installed, so removing one keeps the rest.
        let mut fresh = Config::default();
        assert!(set_installed(&mut fresh, "keychron_qmk", false));
        assert_eq!(fresh.modules.as_ref().unwrap().len(), PROTOCOLS.len() - 1 - CHOSEN_ONLY.len());
    }

    #[test]
    fn a_driver_for_any_makers_devices_waits_to_be_chosen() {
        let id = candela_drivers::hid_lamparray::DRIVER;
        let mut cfg = Config::default();
        // Found on this PC, it is only offered: never installed by the first search.
        assert!(!installed(&cfg, id) && !initial(&[hw(id)], &cfg).iter().any(|m| m == id));
        assert_eq!(missing(&[hw(id)], &cfg), [hw(id)]);
        cfg.modules = Some(initial(&[hw(id), hw("keychron_qmk")], &cfg));
        assert!(!installed(&cfg, id) && installed(&cfg, "keychron_qmk"));
        assert!(set_installed(&mut cfg, id, true) && installed(&cfg, id));
        assert!(!not_installed(&cfg).iter().any(|d| d == id));
        // Removing another module first keeps it out too.
        let mut fresh = Config::default();
        assert!(set_installed(&mut fresh, "keychron_qmk", false) && !installed(&fresh, id));
    }

    #[test]
    fn the_motherboard_fans_wait_to_be_chosen() {
        let id = candela_sensors::superio::DRIVER;
        let mut cfg = Config::default();
        // Fan headers without lighting: their own kind of module.
        assert_eq!(find(id).map(|p| p.kind), Some("fans"));
        // Never installed by the first search, nor counted as installed before it.
        assert!(!installed(&cfg, id) && !initial(&[], &cfg).iter().any(|m| m == id));
        cfg.modules = Some(initial(&[], &cfg));
        assert!(!installed(&cfg, id) && not_installed(&cfg).iter().any(|d| d == id));
        assert!(set_installed(&mut cfg, id, true) && installed(&cfg, id));
        // Not even a motherboard fan device in the settings brings it.
        let mut known = Config::default();
        known.devices.insert(format!("{id}:0290"), Default::default());
        assert!(!initial(&[], &known).iter().any(|m| m == id), "only the user installs it");
    }

    #[test]
    fn memory_sticks_of_other_makers_wait_to_be_chosen_though_they_sit_on_the_smbus() {
        let id = candela_smbus::dram_lighting::DRIVER;
        let cfg = Config::default();
        // SMBus modules are installed at first, as their devices can't be found
        // without them; this one only when the user chooses it.
        assert!(find(id).is_some_and(|p| p.smbus));
        assert!(!installed(&cfg, id) && !initial(&[], &cfg).iter().any(|m| m == id));
        assert!(not_installed(&cfg).iter().any(|d| d == id));
        assert!(initial(&[], &cfg).iter().any(|m| m == candela_smbus::corsair_dram::DRIVER));
    }

    #[test]
    fn the_catalogue_is_made_from_the_drivers_descriptors() {
        for d in candela_drivers::DRIVERS {
            let p = find(d.module).unwrap_or_else(|| panic!("no module {} for the driver {}", d.module, d.id));
            assert!(std::ptr::eq(of_driver(d.id).unwrap(), p));
            if d.module == d.id {
                assert_eq!((p.name, p.vendor), (d.name, d.vendor), "{}", d.id);
                let kind = if d.has(Control::Screen) {
                    "screen"
                } else if d.has(Control::Lighting) {
                    "lighting"
                } else if d.has(Control::Fans) || d.has(Control::Pump) {
                    "fans"
                } else if d.has(Control::Settings) {
                    "settings"
                } else {
                    "readings"
                };
                assert_eq!(p.kind, kind, "{}", d.id);
                assert_eq!(p.smbus, matches!(d.open, Open::Smbus), "{}", d.id);
            }
        }
        for p in PROTOCOLS.iter() {
            assert!(candela_drivers::descriptor(p.id).is_some_and(|d| d.module == p.id), "{}", p.id);
        }
        // Every driver's module has the Modules page's words, and every word a module.
        for p in PROTOCOLS.iter() {
            assert!(
                WORDS.iter().any(|w| w.id == p.id && !w.about.is_empty()),
                "the module {} has no words in WORDS (modules.rs): what it is, and what can be added to it",
                p.id
            );
        }
        for (i, w) in WORDS.iter().enumerate() {
            assert!(PROTOCOLS.iter().any(|p| p.id == w.id), "WORDS has {} but no driver's module has that id", w.id);
            assert!(WORDS[..i].iter().all(|o| o.id != w.id), "{} twice", w.id);
        }
        // Tools, games, sensor sources and microphone effects drive nothing: no
        // descriptor, no words of a driver; ids unique.
        for t in TOOLS.iter().chain(with_settings()) {
            assert!(["tool", "game", "sensor", "mic_effect"].contains(&t.kind));
            assert!(candela_drivers::descriptor(t.id).is_none() && !WORDS.iter().any(|w| w.id == t.id));
            assert!(t.adds.is_empty() && !t.smbus && !t.about.is_empty());
        }
        let ids: Vec<&str> = all().map(|p| p.id).collect();
        assert!(ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id)), "{ids:?}");
        assert_eq!(ids.last(), Some(&crate::keyboard::MODULE_ID));
    }

    #[test]
    fn what_can_be_added_follows_the_drivers() {
        // Device rules open new ids through detection: only modules of HID drivers it opens.
        for p in PROTOCOLS.iter() {
            let d = candela_drivers::descriptor(p.id).unwrap();
            if p.adds.contains(&Adds::Rules) {
                assert!(matches!(d.open, Open::Hid(_)), "{}: rules need a HID driver", p.id);
                // A module offers rules only with a device a rule may name
                // (`candela_drivers::rules::may_be_like`): one of its exact ids, and
                // no fans, pump or power unless the driver gives a rule lighting only.
                assert!(
                    d.devices.iter().any(candela_drivers::rules::may_be_like),
                    "{}: no device of its driver may be a rule's like",
                    p.id
                );
            }
            // Fan types (components) fit exactly the modules a fit names.
            let fitted = ["corsair_rgb:0", "argb", "corsair_icue_link:0", "lianli_wireless:0"]
                .iter()
                .any(|f| fit_modules(f).contains(&p.id));
            assert_eq!(p.adds.contains(&Adds::Components), fitted, "{}", p.id);
            // Channels and fans need a driver that drives lighting or fans.
            if p.adds.contains(&Adds::Channels) {
                assert!(d.has(Control::Lighting), "{}", p.id);
            }
        }
    }

    #[test]
    fn a_tool_is_installed_only_when_chosen() {
        let id = crate::capture::MODULE_ID;
        let mut cfg = Config::default();
        // Undecided: every driver's module counts as installed, no tool.
        assert!(!installed(&cfg, id) && installed(&cfg, "keychron_qmk"));
        assert!(!initial(&[], &cfg).iter().any(|m| m == id));
        // Removing a driver's module first decides the rest without the tool.
        assert!(set_installed(&mut cfg, "keychron_qmk", false));
        assert!(!installed(&cfg, id));
        assert!(set_installed(&mut cfg, id, true));
        assert!(installed(&cfg, id));
        // Kept after the drivers' modules; never a driver to skip in device searches.
        assert_eq!(cfg.modules.as_ref().unwrap().last().map(String::as_str), Some(id));
        assert!(!not_installed(&cfg).iter().any(|d| d == id));
        assert!(set_installed(&mut cfg, id, false) && !installed(&cfg, id));
        let mut fresh = Config::default();
        assert!(set_installed(&mut fresh, id, true));
        assert_eq!(fresh.modules.as_ref().unwrap().len(), PROTOCOLS.len() - CHOSEN_ONLY.len() + 1);
    }

    #[test]
    fn games_and_sensor_sources_are_optional_modules() {
        let mut cfg = Config::default();
        // A new configuration: neither is installed, nor installed at first.
        for id in [WAR_THUNDER, WIREVIEW] {
            assert!(!installed(&cfg, id), "{id}");
            assert!(find(id).is_some_and(|p| p.adds.is_empty() && !p.smbus && !p.about.is_empty()));
        }
        assert!(!initial(&[], &cfg).iter().any(|m| m == WAR_THUNDER || m == WIREVIEW));
        assert_eq!(optional_installed(&cfg), Vec::<&str>::new());
        // Settings that use them bring them: War Thunder's name, a WireView signal.
        cfg.games.war_thunder.player_name = Some("Kampfwurst".into());
        cfg.thresholds = serde_json::from_value(serde_json::json!([{ "signal": "wireview.current_max", "above": 9.0, "event": "wv_hot" }])).unwrap();
        assert!(installed(&cfg, WAR_THUNDER) && installed(&cfg, WIREVIEW));
        let chosen = initial(&[], &cfg);
        assert!(chosen.ends_with(&[WAR_THUNDER.to_string(), WIREVIEW.to_string()]), "{chosen:?}");
        // Switched off in their own settings, they count as not used.
        cfg.games.war_thunder.enabled = false;
        cfg.sensors.wireview = false;
        assert!(!installed(&cfg, WAR_THUNDER) && !installed(&cfg, WIREVIEW));
        // Removing a driver's module first keeps what is used; chosen, they stay.
        let mut cfg = Config::default();
        cfg.sensors.wireview_port = Some("COM5".into());
        assert!(set_installed(&mut cfg, "keychron_qmk", false));
        assert!(installed(&cfg, WIREVIEW) && !installed(&cfg, WAR_THUNDER));
        cfg.sensors.wireview_port = None;
        assert!(installed(&cfg, WIREVIEW), "decided now");
        assert!(set_installed(&mut cfg, WAR_THUNDER, true));
        assert_eq!(optional_installed(&cfg), [WAR_THUNDER, WIREVIEW]);
        // Never a driver for device searches.
        assert!(!not_installed(&cfg).iter().any(|d| d == WAR_THUNDER || d == WIREVIEW));
    }

    #[test]
    fn modules_that_need_windows_audio_are_listed_only_there_or_while_on() {
        for id in [WAVELINK, MICFX] {
            assert!(listed_here(id, true, false), "{id} on Windows");
            assert!(!listed_here(id, false, false), "{id} on Linux");
            assert!(listed_here(id, false, true), "{id} on Linux, on already");
        }
        assert!(listed_here(WAR_THUNDER, false, false) && listed_here(WIREVIEW, false, false));
    }

    #[test]
    fn wave_link_is_an_optional_module_for_microphone_effects() {
        use serde_json::json;
        let p = find(WAVELINK).expect("the Wave Link module");
        assert_eq!((p.name, p.vendor, p.kind), ("Wave Link", "Elgato", "mic_effect"));
        assert!(p.adds.is_empty() && !p.smbus && !p.about.is_empty());
        assert!(all().any(|m| std::ptr::eq(m, p)) && is_optional(WAVELINK));
        // The Wave microphones' own settings are another module, a driver's, with
        // the microphones.
        let wave = find(candela_drivers::elgato_wave::DRIVER).expect("the Elgato Wave driver's module");
        assert!(wave.kind != "mic_effect" && !is_optional(wave.id));
        assert_eq!(crate::web::hardware_info(wave.id).0, "Microphones and audio interfaces");
        // A new configuration: not installed, nor by the first device search, and
        // never a driver for device searches.
        let mut cfg = Config::default();
        assert!(!installed(&cfg, WAVELINK));
        assert!(!initial(&[], &cfg).iter().any(|m| m == WAVELINK));
        assert!(!optional_installed(&cfg).contains(&WAVELINK));
        assert!(!not_installed(&cfg).iter().any(|d| d == WAVELINK));
        // Settings that use it bring it: Wave Link seen, effects remembered, or
        // re-arming by itself turned off.
        let remembered: candela_audio::wavelink::Settings =
            serde_json::from_value(json!({ "effects": [{ "channel": "mic", "effect": "vf", "on": true }] })).unwrap();
        let seen = candela_audio::wavelink::Settings { seen: true, ..Default::default() };
        let by_hand = candela_audio::wavelink::Settings { auto_rearm: false, ..Default::default() };
        for settings in [remembered, seen, by_hand] {
            cfg.wavelink = settings.clone();
            assert!(installed(&cfg, WAVELINK), "{settings:?}");
            assert!(initial(&[], &cfg).ends_with(&[WAVELINK.to_string()]), "{settings:?}");
            assert_eq!(optional_installed(&cfg), [WAVELINK]);
        }
        // Removing another module first keeps it while used; decided, it stays
        // until removed, and its settings stay too.
        assert!(set_installed(&mut cfg, "keychron_qmk", false));
        assert!(installed(&cfg, WAVELINK));
        cfg.wavelink = Default::default();
        assert!(installed(&cfg, WAVELINK), "decided now");
        cfg.wavelink.seen = true;
        assert!(set_installed(&mut cfg, WAVELINK, false) && !installed(&cfg, WAVELINK));
        assert!(cfg.wavelink.seen);
        assert!(set_installed(&mut cfg, WAVELINK, true));
        // Kept after the sensor sources, before the tools.
        assert!(set_installed(&mut cfg, crate::capture::MODULE_ID, true) && set_installed(&mut cfg, WIREVIEW, true));
        assert!(cfg.modules.as_ref().unwrap().ends_with(&[WIREVIEW.into(), WAVELINK.into(), crate::capture::MODULE_ID.into()]));
        // A file from before the optional modules that has Wave Link's settings gets
        // it; one with its defaults doesn't.
        let file = json!({ "version": 1, "modules": ["corsair_lighting_node"], "wavelink": { "seen": true, "auto_rearm": true, "effects": [] } });
        assert_eq!(migrate(file)["modules"], json!(["corsair_lighting_node", WAVELINK]));
        let plain = json!({ "version": 1, "modules": ["corsair_lighting_node"], "wavelink": { "seen": false, "auto_rearm": true, "effects": [] } });
        assert_eq!(migrate(plain.clone()), plain);
    }

    #[test]
    fn candelas_microphone_effects_are_an_optional_module() {
        use serde_json::json;
        let p = find(MICFX).expect("the Audio effects module");
        assert_eq!((p.name, p.vendor, p.kind), ("Audio effects", "Candela", "mic_effect"));
        assert!(p.adds.is_empty() && !p.smbus && is_optional(MICFX));
        assert!(p.about.contains("Linux") && p.about.contains("audio plugin") && p.about.contains("device's page on the Audio page") && p.about.contains("outputs"));
        // A new configuration: not installed, nor by the first device search, and
        // never a driver for device searches.
        let mut cfg = Config::default();
        assert!(!installed(&cfg, MICFX) && !initial(&[], &cfg).iter().any(|m| m == MICFX));
        assert!(!not_installed(&cfg).iter().any(|d| d == MICFX));
        // A microphone remembered with Clean voice and its effects off doesn't use
        // it; one with its effects on, or other settings, does.
        let mic = crate::micfx::Microphone { name: "Wave:3".into(), ..Default::default() };
        cfg.micfx.insert("mic-1".into(), mic.clone());
        assert!(!installed(&cfg, MICFX));
        for m in [
            crate::micfx::Microphone { enabled: true, ..mic.clone() },
            crate::micfx::Microphone { settings: candela_micfx::Preset::Broadcast.settings(), ..mic.clone() },
        ] {
            cfg.micfx.insert("mic-1".into(), m);
            assert!(installed(&cfg, MICFX));
            assert!(initial(&[], &cfg).ends_with(&[MICFX.to_string()]));
            assert_eq!(optional_installed(&cfg), [MICFX]);
        }
        // Decided, it stays until removed, and its settings stay too; kept after
        // Wave Link, before the tools.
        assert!(set_installed(&mut cfg, "keychron_qmk", false) && installed(&cfg, MICFX));
        assert!(set_installed(&mut cfg, MICFX, false) && !installed(&cfg, MICFX));
        assert_eq!(cfg.micfx.len(), 1);
        assert!(set_installed(&mut cfg, crate::capture::MODULE_ID, true) && set_installed(&mut cfg, WAVELINK, true));
        assert!(set_installed(&mut cfg, MICFX, true));
        assert!(cfg.modules.as_ref().unwrap().ends_with(&[WAVELINK.into(), MICFX.into(), crate::capture::MODULE_ID.into()]));
        // A file from before the optional modules with a microphone's effects on
        // gets it.
        let file = json!({ "version": 1, "modules": ["corsair_lighting_node"], "micfx": { "mic-1": { "name": "Wave:3", "enabled": true } } });
        assert_eq!(migrate(file)["modules"], json!(["corsair_lighting_node", MICFX]));
    }

    #[test]
    fn a_file_from_before_gets_the_optional_modules_it_uses() {
        use serde_json::json;
        let file = json!({
            "version": 1,
            "modules": ["corsair_lighting_node"],
            "games": { "war_thunder": { "enabled": true, "url": "http://127.0.0.1:8111", "player_name": null, "hud_patterns": [] } },
            "profiles": { "Game": { "layers": [{ "effect": "flash", "trigger": { "event": "wt.kill" } }] } },
            "osd": { "rows": [{ "signal": "sensor:wireview/ABC/power" }] }
        });
        let out = migrate(file.clone());
        assert_eq!(out["modules"], json!(["corsair_lighting_node", WAR_THUNDER, WIREVIEW]));
        // War Thunder's default reactions, which every first profile had, don't count.
        let starter = json!({
            "modules": [],
            "profiles": { "Default": { "layers": [], "reactions": candela_core::scene::war_thunder_reactions() } }
        });
        assert_eq!(migrate(starter.clone()), starter);
        let mut cfg = Config::default();
        cfg.ensure_profiles();
        cfg.profiles.get_mut("Default").unwrap().reactions = candela_core::scene::war_thunder_reactions();
        assert!(!installed(&cfg, WAR_THUNDER));
        // Not used, or switched off: nothing added; undecided modules stay so.
        let plain = json!({ "modules": ["keychron_qmk"], "games": { "war_thunder": { "enabled": true } } });
        assert_eq!(migrate(plain.clone()), plain);
        let mut off = file.clone();
        off["games"]["war_thunder"]["enabled"] = json!(false);
        off["sensors"] = json!({ "wireview": false });
        assert_eq!(migrate(off)["modules"], json!(["corsair_lighting_node"]));
        let mut undecided = file;
        undecided.as_object_mut().unwrap().remove("modules");
        assert_eq!(migrate(undecided.clone()), undecided);
        // The automatic profile for War Thunder's program counts too.
        let rule = json!({ "modules": [], "games": { "auto_profiles": [{ "process": "Aces.exe", "profile": "WT" }] } });
        assert_eq!(migrate(rule)["modules"], json!([WAR_THUNDER]));
    }

    #[test]
    fn a_game_effect_on_a_games_value_counts_as_using_the_game() {
        let mut cfg = Config::default();
        cfg.ensure_profiles();
        cfg.games.war_thunder.enabled = true;
        assert!(!used_optional(&cfg).contains(&WAR_THUNDER));
        let effect = serde_json::json!({ "when": { "type": "value", "signal": "wt.speed" }, "levels": [{ "from": 0 }] });
        cfg.profiles.get_mut("Default").unwrap().game_effects = vec![serde_json::from_value(effect).unwrap()];
        assert!(used_optional(&cfg).contains(&WAR_THUNDER));
    }

    #[test]
    fn drivers_are_judged_by_their_module() {
        let mut cfg = Config {
            modules: Some(vec!["lianli_aio".into(), "asus_rog_lcd".into()]),
            ..Config::default()
        };
        // A driver's name stands for its module (one and the same, so far).
        assert!(installed(&cfg, "lianli_aio") && installed(&cfg, "asus_rog_lcd"));
        assert!(!installed(&cfg, "lianli_hid_lcd"));
        let off = not_installed(&cfg);
        assert!(off.contains(&"lianli_hid_lcd".to_string()) && !off.contains(&"asus_rog_lcd".to_string()));
        assert_eq!(off.len(), candela_drivers::DRIVERS.len() - 2);
        // Devices and screens in the settings bring their modules at first.
        cfg.modules = None;
        cfg.lcds.insert("lianli_hid_lcd:0416:7391:abc".into(), Default::default());
        cfg.devices.insert("nope:0001:0002".into(), Default::default());
        let chosen = initial(&[hw("other")], &cfg);
        assert_eq!(chosen, ["asus_ene_gpu", "asus_aura_gpu", "gigabyte_gpu", "evga_gpu", "galax_gpu", "palit_gpu", "asrock_gpu", "pny_gpu", "msi_gpu", "colorful_gpu", "zotac_gpu", "powercolor_gpu", "sapphire_gpu", "nvidia_illumination", "corsair_dram", "lianli_hid_lcd"]);
        assert_eq!(module_of("lianli_hid_lcd"), "lianli_hid_lcd");
        assert_eq!(module_of("nope"), "other");
    }

    #[test]
    fn the_screen_and_smbus_crates_drive_what_the_descriptors_say() {
        use candela_drivers::Open;
        const SMBUS_DRIVERS: [&str; 16] = [
            candela_smbus::ene::DRIVER,
            candela_smbus::asus_aura_gpu::DRIVER,
            candela_smbus::gigabyte_gpu::DRIVER,
            candela_smbus::evga_gpu::DRIVER,
            candela_smbus::galax_gpu::DRIVER,
            candela_smbus::palit_gpu::DRIVER,
            candela_smbus::asrock_gpu::DRIVER,
            candela_smbus::pny_gpu::DRIVER,
            candela_smbus::msi_gpu::DRIVER,
            candela_smbus::colorful_gpu::DRIVER,
            candela_smbus::zotac_gpu::DRIVER,
            candela_smbus::powercolor_gpu::DRIVER,
            candela_smbus::sapphire_gpu::DRIVER,
            candela_smbus::nvidia_illumination::DRIVER,
            candela_smbus::corsair_dram::DRIVER,
            candela_smbus::dram_lighting::DRIVER,
        ];
        // Every screen and AIO lighting entry of candela-lcd has its driver's
        // descriptor, which says how it is reached.
        for e in candela_lcd::supported_lcds() {
            let d = candela_drivers::descriptor(e.driver).unwrap_or_else(|| panic!("no descriptor for {}", e.driver));
            let Open::Lcd { hid, usb } = d.open else { panic!("{} isn't opened by candela-lcd", d.id) };
            assert!(if e.usb_bulk { usb } else { hid }, "{} {}", e.driver, e.name);
            assert!(d.has(Control::Screen) && (e.experimental || !d.experimental), "{}", e.name);
        }
        for e in candela_lcd::supported_lighting() {
            let d = candela_drivers::descriptor(e.driver).unwrap_or_else(|| panic!("no descriptor for {}", e.driver));
            let Open::Lcd { hid, usb } = d.open else { panic!("{} isn't opened by candela-lcd", d.id) };
            assert!(if e.usb_bulk { usb } else { hid }, "{} {}", e.driver, e.name);
            assert!(d.has(Control::Lighting) && (e.experimental || !d.experimental), "{}", e.name);
        }
        // ...and every such descriptor has devices there.
        for d in candela_drivers::DRIVERS {
            match d.open {
                Open::Lcd { .. } => assert!(
                    candela_lcd::supported_lcds().iter().any(|e| e.driver == d.id)
                        || candela_lcd::supported_lighting().iter().any(|e| e.driver == d.id),
                    "candela-lcd lists no device of {}",
                    d.id
                ),
                Open::Smbus => assert!(
                    SMBUS_DRIVERS.contains(&d.id),
                    "candela-smbus has no driver {}",
                    d.id
                ),
                Open::Serial => assert!(
                    candela_lcd::supported_serial_lcds().iter().any(|e| e.driver == d.id),
                    "candela-lcd lists no serial screen of {}",
                    d.id
                ),
                Open::Disk => assert!(
                    candela_lcd::supported_disk_lcds().iter().any(|e| e.driver == d.id),
                    "candela-lcd lists no disk screen of {}",
                    d.id
                ),
                Open::SuperIo => assert_eq!(d.id, candela_sensors::superio::DRIVER, "candela-sensors has no driver {}", d.id),
                // The firmware's: its driver looks for it, and the hardware list names it.
                Open::Firmware => {
                    assert_eq!(d.id, candela_drivers::hp_omen_laptop::DRIVER, "no look for the devices of {}", d.id);
                    assert!(crate::web::supported_list().iter().any(|e| e["driver"] == d.id), "{}", d.id);
                }
                // A headset's sound devices: candela-audio looks for them, and the
                // hardware list names the driver.
                Open::Sound => {
                    assert_eq!(d.id, candela_audio::controls::DRIVER, "no look for the devices of {}", d.id);
                    assert!(crate::web::supported_list().iter().any(|e| e["driver"] == d.id), "{}", d.id);
                }
                Open::Hid(_) | Open::Usb | Open::SerialPort(_) => {}
            }
        }
        // Serial screens have their driver's descriptor too.
        for e in candela_lcd::supported_serial_lcds() {
            let d = candela_drivers::descriptor(e.driver).unwrap_or_else(|| panic!("no descriptor for {}", e.driver));
            assert!(matches!(d.open, Open::Serial) && d.has(Control::Screen) && e.experimental, "{}", e.name);
        }
        // So do those that are a USB disk.
        for e in candela_lcd::supported_disk_lcds() {
            let d = candela_drivers::descriptor(e.driver).unwrap_or_else(|| panic!("no descriptor for {}", e.driver));
            assert!(matches!(d.open, Open::Disk) && d.has(Control::Screen) && e.experimental, "{}", e.name);
        }
        for driver in SMBUS_DRIVERS {
            assert!(candela_drivers::descriptor(driver).is_some_and(|d| matches!(d.open, Open::Smbus)), "{driver}");
        }
        // The motherboard's fan headers: candela-sensors' driver, with its devices'
        // driver name.
        let superio = candela_drivers::descriptor(candela_sensors::superio::DRIVER);
        assert!(superio.is_some_and(|d| matches!(d.open, Open::SuperIo) && d.has(Control::Fans) && d.experimental));
    }
}
