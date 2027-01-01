//! Other lighting programs (and their background services) that fight Candela over
//! the same devices: both send colours, and the LEDs flicker between the two, or a
//! device keeps the other program's setup. They are found by process name (two of
//! them also by their program's folder, [`running`]); only when the user asks
//! ([`stop`]) are they ended. Settings → This PC lists every one
//! of them ([`watched`]), running or not, with its "Installed apps" entry.

use serde::Serialize;

/// A lighting program, found by the start of its process names (lowercase,
/// without `.exe`), so its helpers and services are found too.
struct VendorApp {
    name: &'static str,
    /// What it fights over.
    devices: &'static str,
    /// The makers of those devices, lowercase, as parts of a device's vendor
    /// (`DeviceInfo::vendor`); empty for programs that drive every device, or the
    /// devices of [`VendorApp::drivers`].
    makers: &'static [&'static str],
    /// The drivers of those devices (`DeviceInfo::driver`), for a program that fights
    /// over one kind of device, whatever its maker: the Vial app over VIA and Vial
    /// keyboards. Empty for the others.
    drivers: &'static [&'static str],
    prefixes: &'static [&'static str],
    /// Lowercase parts of its name under Windows' "Installed apps" (empty for
    /// programs that are only ever unpacked, never installed).
    installed: &'static [&'static str],
}

/// SteelSeries GG (and the SteelSeries Engine before it), which only matters with a
/// module for the devices it drives installed (see [`for_modules`]).
pub const STEELSERIES_APP: &str = "SteelSeries GG";

/// ASUS's program, which may hold the motherboard's LCD panel (`lcd/panel.rs`).
pub const ARMOURY_APP: &str = "Armoury Crate / Aura";

/// Thermal Grizzly's WireView app, which only matters with the WireView module
/// installed (see [`for_modules`]).
pub const WIREVIEW_APP: &str = "WireView (Thermal Grizzly)";

/// Elgato's Wave Link. On Windows it changes the first-generation Wave devices'
/// settings through Elgato's driver, as Candela does there, and both may hold a
/// device at once (section 12 of docs/protocols/elgato-wave-windows.md). So while
/// it runs, wherever that is, Candela tells the user so and shows those settings
/// without sending any ([`managed_by`]): it doesn't fight a value Wave Link sets.
/// It is not a conflict Candela offers to stop on Windows, and its own Wave Link
/// module needs it running there; as a conflict ([`for_modules`]) it counts only on
/// Linux, with the Wave devices' module installed.
pub const WAVE_LINK_APP: &str = "Elgato Wave Link";

/// Elgato's Stream Deck app, which draws on every deck it finds. It matters only while
/// Candela draws on one too ([`for_modules`]): otherwise it runs on purpose, also for
/// Candela's own plugin in it.
pub const STREAM_DECK_APP: &str = "Elgato Stream Deck";

/// nvidia_FE_lighting, which only matters with the module for NVIDIA cards'
/// lighting zones installed (see [`for_modules`]).
pub const FE_LIGHTING_APP: &str = "nvidia_FE_lighting";

/// The Vial app, which only matters with the VIA and Vial keyboards' module or Keychron's
/// installed (see [`for_modules`]).
pub const VIAL_APP: &str = "Vial";

/// Process names of [`VendorApp::prefixes`] matched whole, not as the start of a name:
/// words other programs' names may begin with. The Vial app's; Zotac FireStorm's,
/// PowerColor KeyStone 26.10's and EVGA LED Sync's, as
/// [`candela_smbus::conflicts::WHOLE_NAMES`] has them.
const WHOLE_NAMES: &[&str] = &["vial", "firestorm", "keystone", "ledsync"];

/// Whether process `name` (lowercase, without `.exe`) is one of `app`'s.
fn is_of(app: &VendorApp, name: &str) -> bool {
    app.prefixes
        .iter()
        .any(|pre| if WHOLE_NAMES.contains(pre) { name == *pre } else { name.starts_with(pre) })
}

/// Whether `app` fights over a device by `vendor` (lowercase) of `driver`: one of its
/// makers' or drivers', or any device for a program that drives every device.
fn fights_over(app: &VendorApp, vendor: &str, driver: &str) -> bool {
    if app.makers.is_empty() && app.drivers.is_empty() {
        return true;
    }
    app.makers.iter().any(|m| vendor.contains(m)) || app.drivers.contains(&driver)
}

/// Fan controllers (drivers) whose maker's program sets the same fans, and that
/// program. When it starts, fan control lets go of them as it does when Candela stops
/// (their exit settings), because the last speeds would follow no temperature any more
/// should the program not set them (its lighting part alone may run). Then it sends
/// them nothing while the program runs (section 12 of docs/protocols/arctic.md,
/// razer-pwm-fan-controller.md, msi-coreliquid.md, asus-ryujin.md and
/// bequiet-io-center.md), except full speed at a critical temperature. Each must come
/// before the maker's others in [`VENDOR_APPS`]: [`managed_by`] names the first that
/// runs. The emergency service leaves them to the program too. Not Corsair's older
/// Asetek coolers: iCUE can have one only through Corsair's driver, so their driver
/// says when fan control leaves them to it (`candela_core::Device::fans_left_to`), and
/// the emergency service always rescues them.
pub const FANS_LEFT_TO_MAKER: &[(&str, &str)] = &[
    (candela_drivers::arctic_fan_controller::DRIVER, "ARCTIC Fan Controller"),
    (candela_drivers::razer_fan_controller::DRIVER, "Razer Synapse"),
    (candela_drivers::msi_coreliquid::DRIVER, "MSI Mystic Light"),
    (candela_drivers::asus_ryujin::DRIVER, ARMOURY_APP),
    (candela_drivers::bequiet_io::DRIVER, "IO Center"),
];

/// Programs other than the makers' that set the fans of these controllers (drivers)
/// too, with the start of their process names (lowercase, without `.exe`). While one
/// runs, fan control lets go of them as of [`FANS_LEFT_TO_MAKER`] ([`fans_set_by`]):
/// Libre Hardware Monitor and Fan Control, which is built on it, put a port of Razer's
/// fan controller on a fixed duty whenever their user controls it (third check,
/// razer-pwm-fan-controller.md, section 12 and question 9). Candela can't tell whether
/// they do, so it counts while they run. The description doesn't give their process
/// names: the programs' names are used. Windows programs: on Linux `fancontrol` is
/// another tool.
pub const FANS_SET_BY_OTHERS: &[(&str, &str, &[&str])] = &[
    (candela_drivers::razer_fan_controller::DRIVER, "Libre Hardware Monitor", &["librehardwaremonitor"]),
    (candela_drivers::razer_fan_controller::DRIVER, "Fan Control", &["fancontrol"]),
];

/// The program of [`FANS_SET_BY_OTHERS`] among `running` (as for [`conflicts`]) that
/// sets the fans of a device of `driver`.
pub fn fans_set_by(running: &[String], driver: &str) -> Option<&'static str> {
    FANS_SET_BY_OTHERS
        .iter()
        .find(|(d, _, prefixes)| *d == driver && running.iter().any(|p| prefixes.iter().any(|pre| p.starts_with(pre))))
        .map(|(_, app, _)| *app)
}

/// The memory-stick module ([`candela_smbus::dram_lighting`]).
const DRAM: &str = candela_smbus::dram_lighting::DRIVER;

/// The modules MSI's programs matter with ([`ONLY_WITH`]).
const MSI_MODULES: &[&str] = &[
    DRAM,
    candela_drivers::msi_mystic_light::DRIVER,
    candela_drivers::msi_coreliquid::DRIVER,
    candela_lcd::drivers::msi_coreliquid_lcd::DRIVER,
    candela_smbus::msi_gpu::DRIVER,
    candela_drivers::msi_monitor::DRIVER,
];

/// What MSI's lighting programs fight over.
const MSI_DEVICES: &str =
    "MSI motherboard, graphics card, memory and monitor lighting, and Coreliquid coolers and their screens";

/// Programs that matter only with one of these modules installed: the WireView
/// app with the WireView module, nvidia_FE_lighting with the NVIDIA lighting zones
/// module, the Vial app with the VIA and Vial keyboards' module or Keychron's, the X56's and the
/// Sound BlasterX G6's programs with their modules, the memory makers' apps with the
/// memory-stick module, the board makers' apps with it or with their boards',
/// graphics cards' or laptops' lighting module, the monitor makers' apps with their
/// monitors' module, and SteelSeries GG with a module for SteelSeries devices or MSI
/// laptops' per-key keyboards.
const ONLY_WITH: &[(&str, &[&str])] = &[
    ("ARCTIC Fan Controller", &[candela_drivers::arctic_fan_controller::DRIVER]),
    (WIREVIEW_APP, &[crate::modules::WIREVIEW]),
    (FE_LIGHTING_APP, &[candela_smbus::nvidia_illumination::DRIVER]),
    (VIAL_APP, &[candela_drivers::via::DRIVER, candela_drivers::keychron_qmk::DRIVER]),
    ("Logitech X56 software", &[candela_drivers::logitech_x56::DRIVER]),
    ("Sound Blaster Command", &[candela_drivers::creative_g6::DRIVER]),
    ("Creative App", &[candela_drivers::creative_g6::DRIVER]),
    ("G.Skill Trident Z Lighting Control", &[DRAM]),
    ("Kingston FURY CTRL", &[DRAM]),
    ("T-Force Blitz", &[DRAM]),
    ("MSI Mystic Light", MSI_MODULES),
    ("MSI Dragon Center", MSI_MODULES),
    (
        "Gigabyte Control Center / RGB Fusion",
        &[
            DRAM,
            candela_drivers::gigabyte_rgb_fusion2::DRIVER,
            candela_smbus::gigabyte_gpu::DRIVER,
            candela_drivers::aorus_laptop::DRIVER,
        ],
    ),
    ("EVGA Precision X1", &[candela_smbus::evga_gpu::DRIVER]),
    ("EVGA LED Sync", &[candela_smbus::evga_gpu::DRIVER]),
    ("Xtreme Tuner", &[candela_smbus::galax_gpu::DRIVER]),
    ("ThunderMaster", &[candela_smbus::palit_gpu::DRIVER]),
    ("EXPERTool", &[candela_smbus::palit_gpu::DRIVER]),
    ("PNY VelocityX", &[candela_smbus::pny_gpu::DRIVER, candela_smbus::palit_gpu::DRIVER]),
    ("iGame Center", &[candela_smbus::colorful_gpu::DRIVER]),
    ("Zotac FireStorm", &[candela_smbus::zotac_gpu::DRIVER]),
    ("PowerColor Keystone", &[candela_smbus::powercolor_gpu::DRIVER]),
    ("Sapphire TriXX", &[candela_smbus::sapphire_gpu::DRIVER]),
    ("ASRock Polychrome", &[DRAM, candela_drivers::asrock_polychrome_usb::DRIVER, candela_smbus::asrock_gpu::DRIVER]),
    (
        STEELSERIES_APP,
        &[
            candela_drivers::steelseries::DRIVER,
            candela_lcd::drivers::steelseries_base_screen::DRIVER,
            candela_drivers::msi_laptop_keyboard::DRIVER,
        ],
    ),
    ("MSI Gaming OSD", &[candela_drivers::msi_monitor::DRIVER]),
    ("LG UltraGear Control Center", &[candela_drivers::lg_monitor::DRIVER]),
];

/// Whether program `app` matters with these settings: the programs of
/// [`ONLY_WITH`] only with one of their modules installed, Wave Link as
/// [`WAVE_LINK_APP`] says, the Stream Deck app with a Stream Deck turned on in
/// Candela, every other always.
pub fn for_modules(app: &str, cfg: &crate::config::Config) -> bool {
    if app == WAVE_LINK_APP {
        return cfg!(target_os = "linux") && crate::modules::installed(cfg, candela_drivers::elgato_wave::DRIVER);
    }
    if app == STREAM_DECK_APP {
        let driver = candela_lcd::drivers::elgato_stream_deck::DRIVER;
        return crate::modules::installed(cfg, driver)
            && cfg.lcds.iter().any(|(id, s)| s.enabled && id.split(':').next() == Some(driver));
    }
    ONLY_WITH
        .iter()
        .find(|(name, _)| *name == app)
        .is_none_or(|(_, modules)| modules.iter().any(|m| crate::modules::installed(cfg, m)))
}

/// OpenRGB, which runs for Candela while Candela takes devices from its server
/// (see [`matters`]).
pub const OPENRGB_APP: &str = "OpenRGB";

/// Whether program `app` is worth a warning with these settings: as
/// [`for_modules`] says, and OpenRGB only while Candela takes no devices from an
/// OpenRGB server (one turned on in the settings or given on the command line).
/// With one, OpenRGB runs on purpose, set up to leave Candela's own devices alone.
pub fn matters(app: &str, cfg: &crate::config::Config, ov: &crate::config::Overrides) -> bool {
    for_modules(app, cfg) && (app != OPENRGB_APP || ov.openrgb(cfg).is_empty())
}

const VENDOR_APPS: &[VendorApp] = &[
    VendorApp {
        name: "L-Connect",
        devices: "Lian Li fans, hubs and AIOs",
        makers: &["lian li"],
        drivers: &[],
        // "L-Connect 3.exe" and its service.
        prefixes: &["l-connect", "lconnect", "l_connect"],
        installed: &["l-connect"],
    },
    VendorApp {
        name: "iCUE",
        devices: "Corsair devices",
        makers: &["corsair"],
        drivers: &[],
        // iCUE 5's device services run without its window; CorsairService and the
        // LLA service drive the coolers' screens too (docs/protocols/corsair-coolers-psu.md,
        // section 12).
        prefixes: &["icue", "corsair.service", "corsairservice", "corsairdevicecontrol", "corsairdevicelister", "cuellaccess"],
        installed: &["icue"],
    },
    // FanXpert, part of Armoury Crate, programs the motherboard's Super I/O chip as
    // Candela's motherboard fans do (section 12 of docs/protocols/super-io.md). MSI
    // Center's, Gigabyte's and other fan programs' process names aren't known
    // there: the motherboard fan devices' notes name those programs instead.
    VendorApp {
        name: ARMOURY_APP,
        devices: "ASUS motherboard, graphics card, memory, mouse, keyboard and monitor lighting, Ryujin coolers and their screens, and the motherboard's fans (FanXpert)",
        makers: &["asus"],
        drivers: &[],
        // The app (the Store app's `ArmouryCrate` and its session helper), its
        // service, the Aura lighting service, Aura's parts that light Windows' Dynamic
        // Lighting devices and Kingston memory sticks (`AacAmbientLighting.exe` and
        // `AacKingstonDramHal_x64.exe`, two and three sources; section 16 of
        // docs/research/makers-programs-process-names.md), the devices' framework
        // (`asus_framework`, section 7.3 of docs/protocols/windows-autostart.md) and
        // the AURA Creator Store app. Not every "Aac" process: other makers' programs
        // install ASUS's parts too. ASUS's shared services (ROG Live, AXSP, the
        // updater, the driver tools) are left out: other ASUS programs use them
        // (question 14 there).
        prefixes: &[
            "armourycrate", "lightingservice", "aacambientlighting", "aackingstondramhal", "asus_framework",
            "auracreator",
        ],
        installed: &["armoury crate", "aura lighting", "aura service"],
    },
    // Logitech's programs, as section 12 of docs/protocols/logitech-hidpp.md names
    // them (their process names are recalled there, not checked on a real system).
    // Section 12 of logitech-headsets.md and logitech-centurion.md names G HUB for
    // the headsets too: it sets their sidetone, and whenever a Centurion headset
    // connects it takes the G522's lighting and writes the PRO X 2's equaliser.
    // Section 12 of astro-a50-gen5.md names it for the ASTRO A50 (5th generation)
    // and A50 X base stations too (their driver's vendor is "Logitech"): it writes
    // both equalisers when it starts.
    // Windows Dynamic Lighting also drives Logitech's LIGHTSYNC devices, through a
    // virtual LampArray device; it is a part of Windows, not a program with
    // processes of its own, so the Logitech driver says so in its notes instead.
    VendorApp {
        name: "Logitech G HUB",
        devices: "Logitech G mice, keyboards, headsets and speakers",
        makers: &["logitech"],
        drivers: &[],
        // "lghub", "lghub_agent" and "lghub_updater".
        prefixes: &["lghub"],
        installed: &["logitech g hub", "lghub"],
    },
    VendorApp {
        name: "Logitech Gaming Software",
        devices: "older Logitech G mice, keyboards and headsets",
        makers: &["logitech"],
        drivers: &[],
        // Its "LCore" process.
        prefixes: &["lcore"],
        installed: &["logitech gaming software"],
    },
    // The X56's own program sets its light (section 12 of
    // docs/protocols/logitech-x56.md, which doesn't name its processes, question 5:
    // its name is used). For "saitek", as the driver calls the maker: a program for
    // "logitech" would count as managing every Logitech device ([`managed_by`]).
    VendorApp {
        name: "Logitech X56 software",
        devices: "the light of the X56 stick and throttle",
        makers: &["saitek"],
        drivers: &[],
        prefixes: &["x56", "logitech x56"],
        installed: &["x56"],
    },
    // Creative's programs set the G6's light when their user changes it (section 12 of
    // docs/protocols/creative-g6.md, which doesn't name their processes, question 5:
    // their names are used).
    VendorApp {
        name: "Sound Blaster Command",
        devices: "the light of the Sound BlasterX G6",
        makers: &["creative"],
        drivers: &[],
        prefixes: &["sound blaster command", "soundblastercommand", "sbcommand"],
        installed: &["sound blaster command"],
    },
    VendorApp {
        name: "Creative App",
        devices: "the light of the Sound BlasterX G6",
        makers: &["creative"],
        drivers: &[],
        prefixes: &["creative app", "creativeapp"],
        installed: &["creative app"],
    },
    // These two hold the serial port of their devices while they run, so Candela
    // can't open it (section 12 of docs/protocols/hyte-nexus.md and sim-wheels.md).
    // The descriptions don't give their process names (their questions 22 and 17):
    // their names are used, as for Razer Synapse.
    VendorApp {
        name: "HYTE Nexus",
        devices: "HYTE's NP50 hub and THICC coolers",
        makers: &["hyte"],
        drivers: &[],
        prefixes: &["hyte nexus", "hytenexus"],
        installed: &["hyte nexus"],
    },
    VendorApp {
        name: "MOZA Pit House",
        devices: "MOZA wheel bases and the lights on their rims",
        makers: &["moza"],
        drivers: &[],
        prefixes: &["moza pit house", "mozapithouse", "pit house", "pithouse"],
        installed: &["pit house"],
    },
    VendorApp {
        name: "ARCTIC Fan Controller",
        devices: "the ARCTIC Fan Controller",
        makers: &["arctic"],
        drivers: &[],
        // The description names neither the program nor its processes (question 3 in
        // docs/protocols/arctic.md): the product's name is used.
        prefixes: &["arctic fan controller", "arcticfancontroller", "arctic_fan_controller"],
        installed: &["arctic fan controller"],
    },
    VendorApp {
        name: "Razer Synapse",
        devices: "Razer keyboards, mice, laptops, headsets, speakers, accessories and the fan controller",
        makers: &["razer"],
        drivers: &[],
        // Its name as a process and an "Installed apps" entry would carry it: the
        // Razer driver's description names the program, not its processes.
        prefixes: &["razer synapse", "razersynapse"],
        installed: &["razer synapse"],
    },
    VendorApp {
        name: WAVE_LINK_APP,
        devices: "Elgato Wave microphones' settings",
        makers: &["elgato"],
        drivers: &[],
        // Its name as a process and an "Installed apps" entry would carry it, and
        // its process on Windows, `Elgato.WaveLink.exe` (section 12 of
        // docs/protocols/elgato-wave-windows.md). It reads and writes the settings
        // blocks many times a second, so its changes and Candela's would undo
        // each other.
        prefixes: &["wave link", "wavelink", "elgato wave link", "elgato.wavelink"],
        installed: &["wave link"],
    },
    VendorApp {
        name: STREAM_DECK_APP,
        devices: "Stream Decks turned on in Candela",
        // Not "elgato" alone: that would make it the Wave devices' program too
        // ([`managed_by`]). The decks are screens, whose maker isn't looked up here.
        makers: &["elgato stream deck"],
        drivers: &[],
        // Its name as a process and an "Installed apps" entry would carry it: not in
        // the sources (question 14 of docs/protocols/elgato-stream-deck.md).
        prefixes: &["stream deck", "streamdeck", "elgato stream deck", "elgato.streamdeck"],
        installed: &["stream deck"],
    },
    VendorApp {
        name: "OpenRazer",
        devices: "Razer keyboards, mice, laptops, headsets, speakers and accessories (Linux)",
        makers: &["razer"],
        drivers: &[],
        // Its daemon, `openrazer-daemon`; Linux cuts process names to 15 characters.
        prefixes: &["openrazer"],
        // Linux only: never under "Installed apps".
        installed: &[],
    },
    // razer-laptop-control's daemon sends its stored effect, brightness, logo,
    // power mode and fan speed to a Blade's keyboard (section 12 of
    // docs/protocols/razer-2.md). The description doesn't give its process name:
    // the project's name is used, as for Razer Synapse.
    VendorApp {
        name: "razer-laptop-control",
        devices: "Razer Blade laptops' keyboards (Linux)",
        makers: &["razer"],
        drivers: &[],
        prefixes: &["razer-laptop", "razer_laptop"],
        installed: &[],
    },
    // NZXT's own program and the Linux daemon that drives NZXT coolers, as section 12
    // of docs/protocols/nzxt.md and nzxt-2.md names them. CAM's process is `NZXT
    // CAM.exe`, CoolerControl's are `coolercontrold` and `coolercontrol` (section 6 of
    // docs/research/wave1-open-questions.md). CAM's helper is `cam_helper.exe` (three
    // sources), CAM 3 ran as `CAM_V3.exe` with its service `CAMService.exe` (two file
    // sites; section 17 of docs/research/makers-programs-process-names.md). CAM 4's
    // service, `CAMService`, keeps running after CAM is closed; its file is probably
    // a `service.exe` in CAM's folder, a name too common to look for.
    VendorApp {
        name: "NZXT CAM",
        devices: "NZXT Kraken coolers, their screens, NZXT fan and lighting controllers, and E-series power supplies",
        makers: &["nzxt"],
        drivers: &[],
        prefixes: &["nzxt cam", "cam_helper", "cam_v3", "camservice"],
        installed: &["nzxt cam"],
    },
    VendorApp {
        name: "CoolerControl",
        devices: "NZXT Kraken coolers, their screens, NZXT controllers and E-series power supplies (Linux)",
        makers: &["nzxt"],
        drivers: &[],
        prefixes: &["coolercontrol"],
        // Linux only: never under "Installed apps".
        installed: &[],
    },
    // Section 12 of docs/protocols/thermaltake.md. It runs as `TT RGB Plus.exe` in
    // its versions 1.x (section 15 of docs/research/makers-programs-process-names.md,
    // two file sites); what 2.0 and 3.0 run as isn't known.
    VendorApp {
        name: "TT RGB PLUS",
        devices: "Thermaltake fan controllers, power supplies and screens",
        makers: &["thermaltake"],
        drivers: &[],
        prefixes: &["tt rgb plus"],
        installed: &["tt rgb plus"],
    },
    // Section 12 of docs/protocols/phanteks-nexlinq.md, without its process names.
    VendorApp {
        name: "NexLinq",
        devices: "Phanteks NexLinq hubs",
        makers: &["phanteks"],
        drivers: &[],
        prefixes: &["nexlinq", "phanteks nexlinq", "phanteks_nexlinq"],
        installed: &["nexlinq"],
    },
    // Section 12 of docs/protocols/bequiet-io-center.md, without its process names.
    VendorApp {
        name: "IO Center",
        devices: "be quiet! IO controllers, coolers, power supplies and mice",
        makers: &["be quiet"],
        drivers: &[],
        prefixes: &["io center", "iocenter", "io_center"],
        installed: &["io center"],
    },
    // Section 12 of docs/protocols/cooler-master.md (and of monitor-lighting.md, for
    // the monitors' light), without their process names.
    VendorApp {
        name: "Cooler Master MasterPlus / MasterCTRL",
        devices: "Cooler Master ARGB controllers, mice, mouse mats, keyboards and monitors' light, and AMD's Wraith Prism",
        makers: &["cooler master"],
        drivers: &[],
        prefixes: &["masterplus", "masterctrl", "cooler master"],
        installed: &["masterplus", "masterctrl"],
    },
    VendorApp {
        name: "HyperX NGENUITY",
        devices: "HyperX keyboards, mice, mousepads, microphones and headsets",
        makers: &["hyperx"],
        drivers: &[],
        // The app (NGenuity2.exe) and NGENUITY Legacy's helper (NGenuity2Helper.exe).
        prefixes: &["ngenuity"],
        // The current NGENUITY is a download from hyperx.com, under "Installed
        // apps"; only NGENUITY Legacy also came from the Microsoft Store, whose
        // apps aren't among the entries Candela reads (section 7.8 of
        // docs/protocols/windows-autostart.md).
        installed: &["ngenuity"],
    },
    // The memory and board makers' apps that drive memory-stick lighting (section
    // 12 of docs/protocols/dram-lighting.md); the board makers' apps drive their
    // boards' lighting too (`msi_mystic_light`, `gigabyte_rgb_fusion2`,
    // `asrock_polychrome_usb`). Each entry says where its names come from. Neither
    // that description nor question 25 of docs/protocols/gigabyte-rgb-fusion2.md
    // gives Gigabyte's process names: "gigabytecontrolcenter" is the project lead's
    // unchecked guess, and its "Installed apps" names are the app's names as section
    // 12 gives them (question 14 of docs/protocols/dram-lighting.md). They matter only
    // with the modules of [`ONLY_WITH`].
    // G.Skill's program runs as `Gaming.exe` and keeps its helper `hid.exe` running
    // (section 12 of docs/research/makers-programs-process-names.md, three sources
    // each): names other programs have too (Microsoft's `GamingServices.exe` begins
    // with "gaming"), so only the program's folder tells them apart. A process of those
    // names in its folder goes by the folder's part and its name
    // (`candela_smbus::conflicts::with_folder`, [`running`]), which is its prefix. Its
    // "Installed apps" entry is "Trident Z Lighting Control".
    VendorApp {
        name: candela_smbus::conflicts::GSKILL_APP,
        devices: "G.Skill memory lighting",
        makers: &["g.skill"],
        drivers: &[],
        prefixes: &[candela_smbus::conflicts::GSKILL_FOLDER],
        installed: &[candela_smbus::conflicts::GSKILL_INSTALLED],
    },
    // Its service `FuryControllerService.exe` (section 13 there, one source); the
    // window's file and the "Installed apps" entry aren't known.
    VendorApp {
        name: "Kingston FURY CTRL",
        devices: "Kingston FURY and HyperX memory lighting",
        makers: &["kingston", "hyperx"],
        drivers: &[],
        prefixes: &["furycontrollerservice"],
        installed: &[],
    },
    // TeamGroup's T-Force Blitz runs as `Blitz.exe`, as the Blitz.gg game companion
    // does, so only the folder tells them apart (section 14 there, one source): found
    // as G.Skill's program is. Its "Installed apps" entry is "Blitz" by Team Group Inc.,
    // while Candela doesn't read publishers and Blitz.gg's entry is probably "Blitz"
    // too, so none is matched.
    VendorApp {
        name: candela_smbus::conflicts::TFORCE_APP,
        devices: "TeamGroup T-Force memory lighting",
        makers: &["teamgroup", "t-force"],
        drivers: &[],
        prefixes: &[candela_smbus::conflicts::TFORCE_FOLDER],
        installed: &[],
    },
    VendorApp {
        name: "MSI Mystic Light",
        devices: MSI_DEVICES,
        makers: &["msi"],
        drivers: &[],
        // MSI Center's service program, Mystic Light's services and its LED
        // keeper, as section 7.12 of docs/protocols/windows-autostart.md names
        // them. MSI Center's central service runs as `MSI.CentralServer.exe` too
        // (section 6 of docs/research/wave1-open-questions.md, one source); it isn't
        // among these, while the memory sticks' list has it.
        prefixes: &["msi_central_service", "mystic_light", "mysticlight", "lightkeeperservice", "ledkeeper"],
        installed: &["mystic light"],
    },
    // MSI's program before MSI Center: `DragonCenter.exe`, its service
    // `DragonCenter_Service.exe` and `APP_Dragon_Center_Keeper.exe`, "Installed apps"
    // entry "Dragon Center" (section 18 of
    // docs/research/makers-programs-process-names.md, one source). Its Mystic Light
    // parts, `LEDKeeper2.exe` and `LightKeeperService.exe`, count as Mystic Light.
    // MSI Portal X isn't looked for: no source names a process or an "Installed apps"
    // entry of it (section 6 there).
    VendorApp {
        name: "MSI Dragon Center",
        devices: MSI_DEVICES,
        makers: &["msi"],
        drivers: &[],
        prefixes: &["dragoncenter", "app_dragon_center"],
        installed: &["dragon center"],
    },
    VendorApp {
        name: "Gigabyte Control Center / RGB Fusion",
        devices: "Gigabyte motherboard, graphics card, memory and AORUS laptop keyboard lighting",
        makers: &["gigabyte"],
        drivers: &[],
        // It drives the AORUS laptops' keyboards too (`aorus_laptop`, section 12 of
        // docs/protocols/aorus-laptops.md). Gigabyte Control Center also runs as GCC.exe. Not here: names are compared
        // in lower case without ".exe", and Candela offers to stop what matches, so it
        // would stop the compiler of that name. `candela_smbus::conflicts` looks for
        // it with its letter case before a Gigabyte card is written to.
        prefixes: &["rgbfusion", "gigabytecontrolcenter"],
        installed: &["rgb fusion", "gigabyte control center"],
    },
    // `PrecisionX_x64.exe` and `PrecisionXServer.exe`, "Installed apps" entry "EVGA
    // Precision X1" (section 1 of docs/research/makers-programs-process-names.md, three
    // sources).
    VendorApp {
        name: "EVGA Precision X1",
        devices: "EVGA graphics card lighting",
        makers: &["evga"],
        drivers: &[],
        prefixes: &["precisionx"],
        installed: &["evga precision"],
    },
    // EVGA LED Sync, a program of its own that Precision X1 carries: `LEDSync.exe`,
    // "Installed apps" entry "LED Sync" (the same section, one source), matched whole
    // ([`WHOLE_NAMES`]): whether other programs' names begin with it wasn't checked.
    VendorApp {
        name: "EVGA LED Sync",
        devices: "EVGA graphics card lighting",
        makers: &["evga"],
        drivers: &[],
        prefixes: &["ledsync"],
        installed: &["led sync"],
    },
    // The older versions' `Xtreme Tuner.exe` and `XtremeTuner Plus.exe`, "Installed
    // apps" entries "XtremeTuner" and "XtremeTuner Plus" (section 2 there, one source
    // each). What today's version for RTX 20 to RTX 50 runs as is in no source.
    VendorApp {
        name: "Xtreme Tuner",
        devices: "Galax and KFA2 graphics card lighting",
        makers: &["galax", "kfa2"],
        drivers: &[],
        prefixes: &["xtreme tuner", "xtremetuner"],
        installed: &["xtremetuner"],
    },
    // ThunderMaster runs as `ThPanel.exe` (three sources), EXPERTool as `TBPanel.exe`
    // (four file sites); "Installed apps" entries "Thunder Master v4.14" and "EXPERTool
    // v11.5" and so on (sections 3 and 4 there).
    VendorApp {
        name: "ThunderMaster",
        devices: "Palit graphics card lighting",
        makers: &["palit"],
        drivers: &[],
        prefixes: &["thpanel"],
        installed: &["thunder master"],
    },
    VendorApp {
        name: "EXPERTool",
        devices: "Gainward graphics card lighting",
        makers: &["gainward"],
        drivers: &[],
        prefixes: &["tbpanel"],
        installed: &["expertool"],
    },
    // `VelocityX.exe`, "Installed apps" entry "VelocityX" (section 5 there, one
    // source). The NVIDIA FrameView and PresentMon files it carries run with other
    // programs too: not looked for.
    VendorApp {
        name: "PNY VelocityX",
        devices: "PNY graphics card lighting",
        makers: &["pny"],
        drivers: &[],
        prefixes: &["velocityx"],
        installed: &["velocityx"],
    },
    // `iGameCenter.exe` with its service and updater, iGame Center Lite's
    // `iGC.Lite.exe`, and iGame Dynamik Light, Colorful's other lighting program:
    // `iGame.DynamikLight.exe` and `iGame.LightingService.exe`; "Installed apps"
    // entries "iGameCenter version 2.0.0.48" and so on, and "iGame Dynamik Light"
    // (section 7 there, one source each).
    VendorApp {
        name: "iGame Center",
        devices: "Colorful graphics card lighting",
        makers: &["colorful"],
        drivers: &[],
        prefixes: &["igamecenter", "igc.lite", "igame.dynamiklight", "igame.lightingservice"],
        installed: &["igamecenter", "igame dynamik light"],
    },
    // `FireStorm.exe` (section 8 there, three sources), matched whole
    // ([`WHOLE_NAMES`]): the Second Life viewer runs as `Firestorm-Releasex64.exe`, a
    // game launcher as `FirestormLauncher.exe`. Its "Installed apps" entry isn't
    // known (the viewer's is "Firestorm-Releasex64").
    VendorApp {
        name: "Zotac FireStorm",
        devices: "Zotac graphics card lighting",
        makers: &["zotac"],
        drivers: &[],
        prefixes: &["firestorm"],
        installed: &[],
    },
    // KeyStone 25.x runs as `PowerColor_Keystone.exe`, 26.10 as `Keystone.exe`,
    // matched whole ([`WHOLE_NAMES`]; NVIDIA's old nView has a `Keystone.exe` too),
    // DevilZone, the program before KeyStone, as `DevilZone.exe`, one source each;
    // "Installed apps" entries "POWERCOLOR KEYSTONE" and "PowerColor DevilZone 1.3.2"
    // and so on (section 9 there).
    VendorApp {
        name: "PowerColor Keystone",
        devices: "PowerColor graphics card lighting",
        makers: &["powercolor"],
        drivers: &[],
        prefixes: &["powercolor_keystone", "keystone", "devilzone"],
        installed: &["powercolor keystone", "devilzone"],
    },
    // `TRIXX.exe`, "Installed apps" entry "Sapphire TRIXX 9.0.0" and so on (section 11
    // there, three file sites); what versions 10 and 11 run as isn't known.
    VendorApp {
        name: "Sapphire TriXX",
        devices: "Sapphire graphics card lighting",
        makers: &["sapphire"],
        drivers: &[],
        prefixes: &["trixx"],
        installed: &["sapphire trixx"],
    },
    // `AsrPolychromeRGB.exe` (four sources) and its launcher `PolychromeLauncher.exe`
    // (one source); "Installed apps" entry "ASRRGBLED v2.0.205" and so on (section 10
    // there).
    VendorApp {
        name: "ASRock Polychrome",
        devices: "ASRock motherboard, graphics card and memory lighting",
        makers: &["asrock"],
        drivers: &[],
        prefixes: &["asrpolychrome", "polychromelauncher"],
        installed: &["asrrgbled"],
    },
    VendorApp {
        name: "TRCC (Thermalright)",
        devices: "Thermalright digital displays and AIO screens",
        makers: &["thermalright"],
        drivers: &[],
        // TRCC and the newer ModernTRCC, which pa120-lite names as holding the display,
        // and TRCC's helpers USBLCD.exe and USBLCDNEW.exe, which hold the screens.
        prefixes: &["trcc", "moderntrcc", "usblcd"],
        installed: &["trcc"],
    },
    VendorApp {
        name: "TURZX (Turing)",
        devices: "Turing USB screens",
        makers: &["turing"],
        drivers: &[],
        prefixes: &["turzx"],
        installed: &["turzx"],
    },
    VendorApp {
        name: "Myth.Cool (Valkyrie)",
        devices: "Valkyrie cooler screens",
        makers: &["valkyrie"],
        drivers: &[],
        // Its process name isn't described: the program's name as a process and an
        // "Installed apps" entry would carry it, assumed.
        prefixes: &["myth.cool", "mythcool"],
        installed: &["myth.cool"],
    },
    // ASTRO's app for the A50 (Gen 4) talks to its base station over the interface
    // Candela uses (see the astro driver). eh-fifty names the app, not its
    // processes: these are its name as a process and an "Installed apps" entry
    // would carry it, not checked on a real system.
    VendorApp {
        name: "ASTRO Command Center",
        devices: "the ASTRO A50 (Gen 4) base station's settings",
        makers: &["astro"],
        drivers: &[],
        prefixes: &["astro command center", "astrocommandcenter"],
        installed: &["astro command center"],
    },
    VendorApp {
        name: "Open Link Hub",
        devices: "Corsair devices (Linux)",
        makers: &["corsair"],
        drivers: &[],
        // A service that holds Corsair headsets in software mode from start to stop
        // and sends its own settings at every connect (section 12 of
        // docs/protocols/corsair-headsets.md). Its name as a process would carry it:
        // the descriptions name the program (written as one word by the project),
        // not its processes.
        prefixes: &["openlinkhub", "open link hub"],
        // Linux only: never under "Installed apps".
        installed: &[],
    },
    // HeadsetControl (the same section) is a command-line program that runs only
    // for a moment, so there is nothing to watch for; its lights-off command leaves
    // a Void headset's mute button dead (7.2 there).
    // DeepCool's programs, as section 12 of docs/protocols/deepcool-digital.md
    // names them. They write values to the same status displays, which then flip
    // between the two programs' values.
    VendorApp {
        name: "DeepCool Digital",
        devices: "DeepCool's digital status displays",
        makers: &["deepcool"],
        drivers: &[],
        // "deepcool-digital.exe", as the description gives it. Its "Installed apps"
        // entry is assumed to carry the program's name.
        prefixes: &["deepcool-digital"],
        installed: &["deepcool digital"],
    },
    VendorApp {
        name: "DeepCreative",
        devices: "DeepCool's digital status displays and screens",
        makers: &["deepcool"],
        drivers: &[],
        // The description doesn't know its process (question 16 there): its name as
        // a process and an "Installed apps" entry would carry it, assumed.
        prefixes: &["deepcreative"],
        installed: &["deepcreative"],
    },
    VendorApp {
        name: "Turtle Beach Swarm II",
        devices: "ROCCAT and Turtle Beach keyboards, keypads and mice",
        makers: &["roccat", "turtle beach"],
        drivers: &[],
        // "Turtle Beach Swarm II.exe", the only program file section 12 of
        // docs/protocols/roccat.md names. The Turtle Beach Device Service
        // installed with it doesn't send colours (same section).
        prefixes: &["turtle beach swarm"],
        installed: &["turtle beach swarm"],
    },
    VendorApp {
        name: "ROCCAT Swarm",
        devices: "older ROCCAT keyboards and mice",
        makers: &["roccat", "turtle beach"],
        drivers: &[],
        // Its name as a process and an "Installed apps" entry would carry it: the
        // ROCCAT driver's description names the program, not its processes.
        prefixes: &["roccat swarm"],
        installed: &["roccat swarm"],
    },
    // Its service repaints the lights while it runs and rewrites the stored lighting
    // each time it starts (section 12 of docs/protocols/alienfx.md). alien-tools
    // drives the same devices; its processes' names aren't known there.
    VendorApp {
        name: "Alienware Command Center",
        devices: "Alienware and Dell G lighting",
        makers: &["alienware", "dell"],
        drivers: &[],
        prefixes: &["awcc"],
        installed: &["alienware command center"],
    },
    // Lenovo's programs and the free ones for its keyboards, as section 12 of
    // docs/protocols/lenovo-legion.md names them: mostly in words, so each is looked
    // for spaced, joined and dotted (question 22 there). Lenovo's bare "utility"
    // process is left out, as other programs' processes start with that too.
    VendorApp {
        name: "Lenovo Vantage / Legion Space",
        devices: "Lenovo Legion, LOQ and IdeaPad Gaming keyboards",
        makers: &["lenovo"],
        drivers: &[],
        prefixes: &[
            "lenovo vantage", "lenovovantage", "lenovo.vantage", "lenovo.modern.imcontroller", "imcontroller",
            "legion space", "legionspace", "legion zone", "legionzone", "lztray", "lzservice",
        ],
        installed: &["lenovo vantage", "legion space", "legion zone"],
    },
    VendorApp {
        name: "Lenovo Legion Toolkit",
        devices: "Lenovo Legion, LOQ and IdeaPad Gaming keyboards",
        makers: &["lenovo"],
        drivers: &[],
        prefixes: &["lenovo legion toolkit", "lenovolegiontoolkit", "lenovo.legion.toolkit"],
        installed: &["lenovo legion toolkit"],
    },
    VendorApp {
        name: "L5P-Keyboard-RGB",
        devices: "Lenovo Legion, LOQ and IdeaPad Gaming 4-zone keyboards",
        makers: &["lenovo"],
        drivers: &[],
        prefixes: &["l5p-keyboard-rgb", "l5p_keyboard_rgb"],
        // Portable: never under "Installed apps".
        installed: &[],
    },
    // Acer's PredatorSense and NitroSense drive the Nitro and Predator keyboards'
    // KB5130 controller (`acer_nitro`), and HP's OMEN Gaming Hub with its OMEN Light
    // Studio the Omen 30L's lighting (`hp_omen_30l`) and the OMEN laptops' keyboards
    // (`hp_omen_laptop`); but neither description names their processes (section 12
    // of docs/protocols/acer-nitro.md and hp-omen.md), nor does
    // docs/research/makers-programs-process-names.md, and Candela offers to end what
    // matches. The drivers' notes name them instead.
    // VIRPIL's VPC Configuration Tool and VPC LED Control, and the third-party LED
    // tools for VPC devices (ViLA, CockpitLink and others), fight over the VPC LEDs
    // (`virpil_vpc`), and the Configuration Tool saves through the same report; but
    // none of their process names is known yet (questions 7 and 13 of
    // docs/protocols/virpil-vpc.md). The driver's notes name them instead.
    // Gigabyte Control Center and RGB Fusion 2.0 drive Gigabyte motherboards'
    // lighting (`gigabyte_rgb_fusion2`) too, but the names of their processes,
    // services and "Installed apps" entries aren't known yet: question 25 of
    // docs/protocols/gigabyte-rgb-fusion2.md.
    // SteelSeries GG drives SteelSeries lighting and writes the Arctis headsets'
    // settings at its start and at every reconnect (section 12 of
    // docs/protocols/steelseries-headsets.md). Its processes are named in
    // SteelSeries' own help ("SteelSeriesGG.exe", "SteelSeriesGGClient.exe"), and
    // the older SteelSeries Engine runs as "SteelSeriesEngine.exe"; the
    // Engine also lights the per-key keyboards of MSI laptops (`msi_laptop_keyboard`).
    // It counts only with a module that drives these ([`ONLY_WITH`]). HeadsetControl,
    // Linux Arctis Manager, Arctis Sound Manager and nova-chatmix-linux write the
    // headsets' settings too; their process names aren't known yet (section 12 of
    // docs/protocols/steelseries.md).
    VendorApp {
        name: STEELSERIES_APP,
        devices: "SteelSeries lighting and headsets, and MSI laptops' per-key keyboards",
        makers: &["steelseries"],
        drivers: &[candela_drivers::msi_laptop_keyboard::DRIVER],
        prefixes: &["steelseriesgg", "steelseriesengine"],
        installed: &["steelseries gg", "steelseries engine"],
    },
    // Clevo's Control Center (and resellers' versions of it) drives the keyboards
    // and light bars of `ite_laptop`, but its processes' and "Installed apps"
    // entries' names aren't known from section 12 of
    // docs/protocols/ite-laptop-keyboards.md; nor are those of Tuxedo's programs.
    // The driver's notes name them instead.
    // The Vial app takes the first report it reads from a VIA or Vial keyboard as its
    // answer, Candela's replies too, and its later writes store what it read (section 12
    // of docs/protocols/via.md). Its build names it "Vial" and its Windows installer puts
    // it in as `Vial.exe` (docs/research/wave1-open-questions.md, section 6), so its
    // process is "vial", matched whole ([`WHOLE_NAMES`]): other programs' names may begin
    // with it. Its "Installed apps" entry is "Vial", left out: too short to be matched as
    // part of a name. VIA and Vial keyboards come from any maker, so it counts for the
    // devices of the VIA driver and of Keychron's, which speak on the same interface; both
    // pause for it by themselves too (question 18). The VIA app runs in a browser, where
    // no process tells of it, and no public source names a process of its desktop
    // program.
    VendorApp {
        name: VIAL_APP,
        devices: "VIA and Vial keyboards",
        makers: &[],
        drivers: &[candela_drivers::via::DRIVER, candela_drivers::keychron_qmk::DRIVER],
        prefixes: &["vial"],
        installed: &[],
    },
    VendorApp {
        name: "SignalRGB",
        devices: "every lighting device",
        makers: &[],
        drivers: &[],
        prefixes: &["signalrgb"],
        installed: &["signalrgb"],
    },
    VendorApp {
        name: OPENRGB_APP,
        devices: "every lighting device",
        makers: &[],
        drivers: &[],
        prefixes: &["openrgb"],
        installed: &["openrgb"],
    },
    VendorApp {
        name: "G-Helper",
        devices: "ASUS mouse lighting and settings, and keyboards",
        makers: &["asus"],
        drivers: &[],
        prefixes: &["ghelper"],
        // Portable: never under "Installed apps".
        installed: &[],
    },
    // Linux's daemon for ASUS laptops (section 12 of docs/protocols/asus-laptop.md).
    VendorApp {
        name: "asusctl (asusd)",
        devices: "ASUS laptop keyboards",
        makers: &["asus"],
        drivers: &[],
        prefixes: &["asusd"],
        installed: &[],
    },
    VendorApp {
        name: FE_LIGHTING_APP,
        devices: "NVIDIA graphics cards' lighting zones (Founders Edition)",
        makers: &["nvidia"],
        drivers: &[],
        // Its Windows app, and on Linux its `felight` tool, which its boot service
        // and login entry (`fe-lighting-startup`) run to apply its settings again.
        prefixes: &["nvidia_fe_lighting", "felight", "fe-lighting"],
        installed: &[],
    },
    VendorApp {
        name: WIREVIEW_APP,
        devices: "the WireView Pro II's USB port (Candela then can't read it)",
        makers: &["thermal grizzly"],
        drivers: &[],
        // The portable "WireView2.exe" and other versions of the app.
        prefixes: &["wireview"],
        // Portable: never under "Installed apps".
        installed: &[],
    },
    // MSI's monitors' program (section 12 of docs/protocols/monitor-lighting.md): the
    // part to stop so that another program can talk to the monitor, as section 6 of
    // docs/research/wave1-open-questions.md names it (one source). Its "Installed
    // apps" name isn't known.
    VendorApp {
        name: "MSI Gaming OSD",
        devices: "MSI monitors' lighting",
        makers: &["msi"],
        drivers: &[],
        prefixes: &["monitormicrokeydetector"],
        installed: &[],
    },
    // LG's monitors' program: `LG UltraGear Control Center.exe` and its start-up
    // helper `LGGamingMonitorControlStartupApp.exe`, "Installed apps" entry "LG
    // UltraGear™ Control Center" (section 18 of
    // docs/research/makers-programs-process-names.md, one source). For the light
    // ring's driver rather than the maker "lg", which is a part of "Elgato" too.
    VendorApp {
        name: "LG UltraGear Control Center",
        devices: "LG UltraGear monitors' lighting",
        makers: &[],
        drivers: &[candela_drivers::lg_monitor::DRIVER],
        prefixes: &["lg ultragear control center", "lggamingmonitorcontrol"],
        installed: &["ultragear™ control center", "ultragear control center"],
    },
];

/// A running program that may fight Candela.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Conflict {
    pub app: &'static str,
    pub devices: &'static str,
    /// Its running processes, as the process list names them.
    pub processes: Vec<String>,
}

/// The lighting programs among `running` (as for [`conflicts`]) that fight over
/// these devices, each its maker and driver (`DeviceInfo::vendor`, `DeviceInfo::driver`),
/// by name.
pub fn still_running(running: &[String], devices: &[(String, String)]) -> Vec<&'static str> {
    let devices: Vec<(String, &str)> = devices.iter().map(|(v, d)| (v.to_lowercase(), d.as_str())).collect();
    conflicts(running)
        .into_iter()
        .filter(|c| {
            VENDOR_APPS.iter().any(|app| {
                app.name == c.app && devices.iter().any(|(vendor, driver)| fights_over(app, vendor, driver))
            })
        })
        .map(|c| c.app)
        .collect()
}

/// The lighting programs a device by `vendor` of `driver` (`DeviceInfo::vendor`,
/// `DeviceInfo::driver`) can be handed to while they run (`handoff.rs`): its maker's
/// and its driver's, then those for every maker's devices, each only where it `matters`
/// (`matters`).
pub fn for_device(vendor: &str, driver: &str, matters: impl Fn(&str) -> bool) -> Vec<&'static str> {
    let vendor = vendor.to_lowercase();
    let own = VENDOR_APPS
        .iter()
        .filter(|app| app.makers.iter().any(|m| vendor.contains(m)) || app.drivers.contains(&driver));
    let any = VENDOR_APPS.iter().filter(|app| app.makers.is_empty() && app.drivers.is_empty());
    own.chain(any)
        .map(|app| app.name)
        .filter(|name| matters(name))
        .collect()
}

/// The lighting programs among `running` (as for [`conflicts`]), by name.
pub fn running_apps(running: &[String]) -> std::collections::BTreeSet<&'static str> {
    conflicts(running).into_iter().map(|c| c.app).collect()
}

/// The maker's own program among `running` (as for [`conflicts`]) that keeps the
/// settings of a device by `vendor` (`DeviceInfo::vendor`): a headset's sidetone,
/// equaliser and the like. Candela leaves them to it while it runs, as it sends
/// them again by itself (on connect, on profile changes) and would undo Candela's.
/// Programs for every maker's devices (OpenRGB, SignalRGB) leave those settings
/// alone, so they don't count.
pub fn managed_by(running: &[String], vendor: &str) -> Option<&'static str> {
    let vendor = vendor.to_lowercase();
    conflicts(running).into_iter().map(|c| c.app).find(|name| {
        VENDOR_APPS
            .iter()
            .any(|app| app.name == *name && app.makers.iter().any(|m| vendor.contains(m)))
    })
}

/// What the drivers hear of the maker's program for a device by `vendor`
/// ([`candela_drivers::on_makers_program`]): [`managed_by`], once `ready` says the
/// list of running programs tells what runs. Before, right after the start, the
/// maker's program may well run.
pub fn makers_app(ready: bool, running: &[String], vendor: &str) -> candela_drivers::MakersApp {
    use candela_drivers::MakersApp;
    if !ready {
        return MakersApp::NotKnown;
    }
    managed_by(running, vendor).map_or(MakersApp::NoneRuns, MakersApp::Runs)
}

/// The running processes as the functions here take them: the watcher's names
/// ([`candela_games::ProcessWatcher::running`]), and a process of the names that only
/// a program's folder tells ([`candela_smbus::conflicts::BY_FOLDER`]) once more by the
/// name `candela_smbus::conflicts::with_folder` gives it when it is that program's.
pub fn running(processes: &candela_games::ProcessWatcher) -> Vec<String> {
    with_folders(processes.running(), &processes.named(&folder_names()), candela_smbus::conflicts::gskill_installed)
}

/// The process names only a program's folder tells whose they are
/// ([`candela_smbus::conflicts::BY_FOLDER`]).
fn folder_names() -> std::collections::BTreeSet<String> {
    candela_smbus::conflicts::BY_FOLDER
        .iter()
        .flat_map(|(_, files, _)| files.iter().map(|f| f.to_string()))
        .collect()
}

/// `running` with the processes of `named` (each with where its program is) that are
/// the programs of [`candela_smbus::conflicts::BY_FOLDER`], by the names
/// `candela_smbus::conflicts::with_folder` gives them. `gskill_installed` is asked at
/// most once, for a path that isn't known.
fn with_folders(
    mut running: Vec<String>,
    named: &[candela_games::Named],
    gskill_installed: impl Fn() -> bool,
) -> Vec<String> {
    let mut installed: Option<bool> = None;
    for n in named {
        let found = candela_smbus::conflicts::with_folder(
            &n.name,
            || n.path.clone(),
            || *installed.get_or_insert_with(&gskill_installed),
        );
        if let Some(name) = found
            && !running.contains(&name)
        {
            running.push(name);
        }
    }
    running
}

/// The lighting programs among `running` (lowercase process names without `.exe`,
/// as [`running`] gives them).
pub fn conflicts(running: &[String]) -> Vec<Conflict> {
    VENDOR_APPS
        .iter()
        .filter_map(|app| {
            let processes: Vec<String> = running.iter().filter(|p| is_of(app, p)).cloned().collect();
            (!processes.is_empty()).then_some(Conflict {
                app: app.name,
                devices: app.devices,
                processes,
            })
        })
        .collect()
}

/// An entry of Windows' "Installed apps" (the uninstall keys in the registry).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct InstalledApp {
    pub name: String,
    pub version: Option<String>,
}

/// A lighting program Candela watches for, as Settings → This PC shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Watched {
    pub app: &'static str,
    pub devices: &'static str,
    pub running: bool,
    /// Its running processes (lowercase, without `.exe`).
    pub processes: Vec<String>,
    /// Its "Installed apps" entry, when one was found.
    pub installed: Option<InstalledApp>,
    /// Whether "Installed apps" tells about it: they could be read (Windows) and
    /// the program has an installer (not a portable one).
    pub installed_known: bool,
    /// Whether its processes tell whether it runs: false for a program whose
    /// process names Candela doesn't know, which `running` never shows running.
    pub running_known: bool,
}

/// Every lighting program Candela knows, running or not: `running` as for
/// [`conflicts`], `installed` the "Installed apps" entries (`None` where they
/// can't be read).
pub fn watched(running: &[String], installed: Option<&[InstalledApp]>) -> Vec<Watched> {
    VENDOR_APPS
        .iter()
        .map(|app| {
            let processes: Vec<String> = running.iter().filter(|p| is_of(app, p)).cloned().collect();
            let entry = installed.and_then(|list| {
                list.iter()
                    .find(|e| {
                        let name = e.name.to_lowercase();
                        app.installed.iter().any(|part| name.contains(part))
                    })
                    .cloned()
            });
            Watched {
                app: app.name,
                devices: app.devices,
                running: !processes.is_empty(),
                processes,
                installed: entry,
                installed_known: installed.is_some() && !app.installed.is_empty(),
                running_known: !app.prefixes.is_empty(),
            }
        })
        .collect()
}

/// What stopping a program did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Stopped {
    pub app: String,
    /// What was stopped: `"l-connect 3"`, `"service LightingService"`.
    pub stopped: Vec<String>,
    /// What wasn't, with why.
    pub failed: Vec<String>,
}

/// A process name as [`conflicts`] compares it: lowercase, without `.exe`.
fn process_name(name: &std::ffi::OsStr) -> String {
    let n = name.to_string_lossy().to_lowercase();
    n.strip_suffix(".exe").map(str::to_string).unwrap_or(n)
}

/// A process's name as [`running`] gives it, for ending it: [`process_name`], or for
/// the names that only a program's folder tells, the name
/// `candela_smbus::conflicts::with_folder` gives it from `exe`, the path of its
/// program. Only a path counts here: a process whose path isn't known is never
/// ended as G.Skill's on the word of "Installed apps" alone.
fn listed_name(name: &std::ffi::OsStr, exe: Option<&std::path::Path>) -> String {
    let plain = process_name(name);
    let path = || exe.map(|e| e.to_string_lossy().into_owned());
    candela_smbus::conflicts::with_folder(&plain, path, || false).unwrap_or(plain)
}

/// The name of the lighting program called `app`, as Candela knows it.
pub fn name_of(app: &str) -> Option<&'static str> {
    vendor(app).ok().map(|v| v.name)
}

/// The lighting program called `app`.
fn vendor(app: &str) -> Result<&'static VendorApp, String> {
    VENDOR_APPS
        .iter()
        .find(|v| v.name == app)
        .ok_or_else(|| format!("unknown program {app:?}"))
}

/// How ending a process went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    Yes,
    /// Windows didn't let Candela end it.
    Refused,
    /// It had ended already.
    Gone,
}

/// The processes of `vendor` among `running` (process id, name as
/// [`process_name`] gives it) that are in `confirmed`: what the user saw and agreed
/// to end.
fn targets(vendor: &VendorApp, confirmed: &[String], running: &[(u32, String)]) -> Vec<(u32, String)> {
    running
        .iter()
        .filter(|(_, name)| is_of(vendor, name) && confirmed.contains(name))
        .cloned()
        .collect()
}

/// Ends `theirs` with `end`, except the processes of Windows services (`services`:
/// name, process id), which Windows would only start again: those are stopped
/// through Windows instead.
fn end_programs(
    vendor: &VendorApp,
    theirs: &[(u32, String)],
    services: &[(String, u32)],
    mut end: impl FnMut(u32) -> Ended,
) -> Stopped {
    let mut out = Stopped {
        app: vendor.name.to_string(),
        ..Default::default()
    };
    for (pid, name) in theirs.iter().filter(|(pid, _)| !services.iter().any(|s| s.1 == *pid)) {
        match end(*pid) {
            Ended::Yes | Ended::Gone => out.stopped.push(name.clone()),
            Ended::Refused => out.failed.push(format!("{name}: Windows did not let Candela end it")),
        }
    }
    out
}

/// Stops lighting program `app` (one of the programs [`conflicts`] knows): ends
/// its programs, then stops its Windows services through Windows (ending a
/// service's process only makes Windows start it again). Services that need
/// administrator rights while Candela runs without them are stopped by Candela
/// run once more with those rights, which Windows asks the user for. Only
/// processes that [`conflicts`] would name *and* that are in `confirmed` (what the
/// user saw and agreed to) are touched.
pub fn stop(app: &str, confirmed: &[String]) -> Result<Stopped, String> {
    stop_with(app, confirmed, true)
}

/// As [`stop`]; with `ask_rights` false, services that need administrator rights
/// Candela doesn't have are left running and named in `failed` instead of
/// Windows asking the user (for "Keep it stopped", which runs unasked).
pub fn stop_with(app: &str, confirmed: &[String], ask_rights: bool) -> Result<Stopped, String> {
    let vendor = vendor(app)?;
    let running = listed()?;
    let theirs = targets(vendor, confirmed, &running);
    #[cfg(windows)]
    let services = crate::winctl::services_of(&theirs.iter().map(|t| t.0).collect::<Vec<_>>());
    #[cfg(not(windows))]
    let services: Vec<(String, u32)> = Vec::new();
    // Programs first: a vendor's tray program may start its service again.
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut out = end_programs(vendor, &theirs, &services, end_process);
    #[cfg(windows)]
    stop_services(&services, &mut out, ask_rights)?;
    #[cfg(not(windows))]
    let _ = ask_rights;
    Ok(out)
}

/// The running processes of every session (process id, name as [`listed_name`] gives
/// it), from the system's list. No process is opened for it, as for the game list:
/// anti-cheat systems watch for programs that open the game, and "Keep it stopped"
/// runs during games. Only processes of [`folder_names`] are asked where their
/// program is, without a handle either.
#[cfg(windows)]
fn listed() -> Result<Vec<(u32, String)>, String> {
    let names = folder_names();
    let all = candela_games::all_processes(|n| names.contains(n)).map_err(|e| format!("cannot list processes: {e}"))?;
    Ok(all
        .into_iter()
        .map(|p| (p.pid, listed_name(std::ffi::OsStr::new(&p.name), p.path.as_deref().map(std::path::Path::new))))
        .collect())
}

/// As on Windows, from `/proc`, which needs no handles.
#[cfg(not(windows))]
fn listed() -> Result<Vec<(u32, String)>, String> {
    let mut sys = sysinfo::System::new().map_err(|e| format!("cannot list processes: {e}"))?;
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    Ok(sys
        .processes()
        .iter()
        .map(|(pid, p)| (pid.as_u32(), listed_name(p.name(), p.exe())))
        .collect())
}

/// Ends process `pid`, opened only with the right to end it.
#[cfg(windows)]
fn end_process(pid: u32) -> Ended {
    use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: a process number only; the handle is closed below.
    let handle = match unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
        Ok(h) => h,
        // No such process (any more).
        Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ended::Gone,
        Err(_) => return Ended::Refused,
    };
    // SAFETY: our handle, with the right to end the process; closed once.
    let ended = unsafe { TerminateProcess(handle, 1) }.is_ok();
    // SAFETY: as above.
    unsafe {
        let _ = CloseHandle(handle);
    }
    if ended { Ended::Yes } else { Ended::Refused }
}

#[cfg(not(windows))]
fn end_process(pid: u32) -> Ended {
    let Ok(mut sys) = sysinfo::System::new() else {
        return Ended::Refused;
    };
    let pid = sysinfo::Pid::from_u32(pid);
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
    match sys.process(pid) {
        Some(p) if p.kill() => Ended::Yes,
        Some(_) => Ended::Refused,
        None => Ended::Gone,
    }
}

/// Stops `services`, asking for administrator rights once for those that need them.
#[cfg(windows)]
fn stop_services(services: &[(String, u32)], out: &mut Stopped, ask_rights: bool) -> Result<(), String> {
    use crate::winctl::{Elevated, run_elevated, services_of, stop_service};
    let mut denied: Vec<&(String, u32)> = Vec::new();
    for s in services {
        match stop_service(&s.0) {
            Ok(()) => out.stopped.push(format!("service {}", s.0)),
            Err(_) => denied.push(s),
        }
    }
    if !ask_rights {
        for s in denied {
            out.failed.push(format!("service {}: {}", s.0, crate::vendor_startup::NEEDS_ADMIN));
        }
        return Ok(());
    }
    let names: Vec<&str> = denied.iter().map(|s| s.0.as_str()).filter(|n| !n.contains('"')).collect();
    if names.is_empty() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let args = std::iter::once("--stop-services".to_string())
        .chain(names.iter().map(|n| format!("\"{n}\"")))
        .collect::<Vec<_>>()
        .join(" ");
    let why = match run_elevated(&exe, &args) {
        Ok(_) => None,
        Err(Elevated::Declined) => Some("needs administrator rights, which were declined".to_string()),
        Err(Elevated::Failed(e)) => Some(e),
    };
    // Which are still running.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let pids: Vec<u32> = denied.iter().map(|s| s.1).collect();
    let running = services_of(&pids);
    for s in denied {
        if running.iter().any(|r| r.0 == s.0) {
            let reason = why.clone().unwrap_or_else(|| "Windows did not stop it".into());
            out.failed.push(format!("service {}: {reason}", s.0));
        } else {
            out.stopped.push(format!("service {}", s.0));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On Windows nothing here opens a process to list it ("Keep it stopped" runs
    /// during games, and anti-cheat systems watch for programs that open the game):
    /// `sysinfo`, which opens every process to read its memory, is only for the
    /// other systems, and the one process opened is one to end, with that right only.
    #[test]
    fn on_windows_processes_are_listed_without_opening_them() {
        let src = include_str!("vendors.rs");
        let code = &src[..src.find("#[cfg(test)]\nmod tests").expect("the tests")];
        let uses: Vec<usize> = code.match_indices("sysinfo::").map(|(i, _)| i).collect();
        assert!(!uses.is_empty());
        for at in uses {
            let start = code[..at].rfind("\nfn ").or_else(|| code[..at].rfind("\npub fn ")).expect("its function");
            let before = &code[..start];
            let attr = &before[before.rfind("\n\n").unwrap_or(0)..];
            assert!(attr.contains("#[cfg(not(windows))]"), "sysinfo on Windows: {}", &code[start..at]);
        }
        let opens: Vec<&str> = code.match_indices("OpenProcess(").map(|(i, _)| &code[i..i + 41]).collect();
        assert_eq!(opens, ["OpenProcess(PROCESS_TERMINATE, false, pid"], "{opens:?}");
    }

    /// Devices of these makers, of a driver no program is matched by.
    fn of(makers: &[&str]) -> Vec<(String, String)> {
        makers.iter().map(|m| (m.to_string(), "test".to_string())).collect()
    }

    /// With every program running, `managed_by` names the one that sets these fans.
    #[test]
    fn fans_are_left_to_the_program_that_sets_them() {
        let all: Vec<String> = VENDOR_APPS.iter().flat_map(|a| a.prefixes.iter().map(|p| p.to_string())).collect();
        for (driver, app) in FANS_LEFT_TO_MAKER {
            let vendor = candela_drivers::descriptor(driver).unwrap().vendor;
            assert_eq!(managed_by(&all, vendor), Some(*app), "{driver}");
        }
    }

    /// Corsair's older Asetek coolers aren't in the list, whose programs the emergency
    /// service leaves the fans to: on WinUSB and on Linux iCUE can't have them, and their
    /// driver says itself when it steps aside for iCUE (on Corsair's driver).
    #[test]
    fn asetek_coolers_are_never_left_by_the_list() {
        let asetek = candela_drivers::asetek::DRIVER;
        assert!(FANS_LEFT_TO_MAKER.iter().all(|(driver, _)| *driver != asetek));
        assert!(FANS_SET_BY_OTHERS.iter().all(|(driver, ..)| *driver != asetek));
    }

    /// Libre Hardware Monitor and Fan Control set the Razer controller's fans like
    /// Synapse; for no other device, and they aren't lighting programs.
    #[test]
    fn other_programs_that_set_fans_are_found() {
        let razer = candela_drivers::razer_fan_controller::DRIVER;
        let running = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(fans_set_by(&running(&["explorer", "librehardwaremonitor"]), razer), Some("Libre Hardware Monitor"));
        assert_eq!(fans_set_by(&running(&["fancontrol"]), razer), Some("Fan Control"));
        assert_eq!(fans_set_by(&running(&["explorer", "hwinfo64"]), razer), None);
        assert_eq!(fans_set_by(&running(&["fancontrol"]), candela_drivers::arctic_fan_controller::DRIVER), None);
        assert!(conflicts(&running(&["librehardwaremonitor", "fancontrol"])).is_empty());
    }

    #[test]
    fn vendor_programs_and_their_services_are_found() {
        let running: Vec<String> = [
            "explorer", "l-connect 3", "lconnectservice", "lightingservice", "aacambientlighting",
            "aces", "steam", "icue", "corsair.service",
        ]
        .map(String::from)
        .to_vec();
        let found = conflicts(&running);
        let apps: Vec<&str> = found.iter().map(|c| c.app).collect();
        assert_eq!(apps, ["L-Connect", "iCUE", "Armoury Crate / Aura"]);
        assert_eq!(found[0].processes, ["l-connect 3", "lconnectservice"]);
        assert!(conflicts(&["explorer".to_string(), "candela".to_string()]).is_empty());
        // iCUE's CorsairService on its own (it holds the coolers' screens).
        let service = conflicts(&["corsairservice".to_string()]);
        assert_eq!(service.iter().map(|c| c.app).collect::<Vec<_>>(), ["iCUE"]);
        // Thermal Grizzly's app holds the WireView's port.
        let wv = conflicts(&["wireview2".to_string()]);
        assert_eq!(wv.iter().map(|c| c.app).collect::<Vec<_>>(), ["WireView (Thermal Grizzly)"]);
        // Armoury Crate's Store app, its helpers and AURA Creator; not ASUS's
        // shared services.
        let running = [
            "armourycrate", "armourycrate.usersessionhelper", "asus_framework", "auracreator", "rogliveservice",
            "atkexcomsvc", "asusupdate", "adu", "asus mb manager",
        ]
        .map(String::from);
        let ac = conflicts(&running);
        assert_eq!(ac.iter().map(|c| c.app).collect::<Vec<_>>(), ["Armoury Crate / Aura"]);
        assert_eq!(ac[0].processes, ["armourycrate", "armourycrate.usersessionhelper", "asus_framework", "auracreator"]);
        // DeepCool's app holds its displays.
        let dc = conflicts(&["deepcool-digital".to_string(), "explorer".to_string()]);
        assert_eq!(dc.iter().map(|c| c.app).collect::<Vec<_>>(), ["DeepCool Digital"]);
        // Logitech's app with its agent and updater, and its older app.
        let running = ["lghub", "lghub_agent", "lghub_updater", "lcore", "explorer"].map(String::from);
        let lg = conflicts(&running);
        assert_eq!(lg.iter().map(|c| c.app).collect::<Vec<_>>(), ["Logitech G HUB", "Logitech Gaming Software"]);
        assert_eq!(lg[0].processes, ["lghub", "lghub_agent", "lghub_updater"]);
        // NZXT's program, and the Linux daemon that drives NZXT coolers.
        let running = ["nzxt cam", "coolercontrold", "explorer"].map(String::from);
        let nz = conflicts(&running);
        assert_eq!(nz.iter().map(|c| c.app).collect::<Vec<_>>(), ["NZXT CAM", "CoolerControl"]);
        // The Linux service that holds Corsair headsets in software mode.
        let olh = conflicts(&["openlinkhub".to_string(), "bash".to_string()]);
        assert_eq!(olh.iter().map(|c| c.app).collect::<Vec<_>>(), ["Open Link Hub"]);
        assert_eq!(olh[0].processes, ["openlinkhub"]);
    }

    #[test]
    fn the_drivers_hear_of_nzxt_cam_only_once_the_programs_are_read() {
        use candela_drivers::MakersApp;
        let cam = ["nzxt cam", "explorer"].map(String::from);
        let other = ["explorer"].map(String::from);
        // Right after the start the list is empty, or not yet true.
        assert_eq!(makers_app(false, &[], "NZXT"), MakersApp::NotKnown);
        assert_eq!(makers_app(false, &other, "NZXT"), MakersApp::NotKnown);
        assert_eq!(makers_app(false, &cam, "NZXT"), MakersApp::NotKnown);
        assert_eq!(makers_app(true, &other, "NZXT"), MakersApp::NoneRuns);
        assert_eq!(makers_app(true, &cam, "NZXT"), MakersApp::Runs("NZXT CAM"));
        let daemon = ["coolercontrold".to_string()];
        assert_eq!(makers_app(true, &daemon, "NZXT"), MakersApp::Runs("CoolerControl"));
        assert_eq!(makers_app(true, &cam, "MSI"), MakersApp::NoneRuns);
    }

    #[test]
    fn only_programs_of_the_devices_makers_are_still_running_for_them() {
        let running: Vec<String> = ["explorer", "l-connect 3", "icue", "signalrgb"]
            .map(String::from)
            .to_vec();
        // The maker as a device names it, in any case and with more words.
        assert_eq!(
            still_running(&running, &of(&["LIAN LI Industrial"])),
            ["L-Connect", "SignalRGB"]
        );
        assert_eq!(
            still_running(&running, &of(&["Corsair"])),
            ["iCUE", "SignalRGB"]
        );
        // Programs for every maker count for any device; makers' own don't.
        assert_eq!(still_running(&running, &of(&["NZXT"])), ["SignalRGB"]);
        assert!(still_running(&["l-connect 3".into()], &of(&["Corsair"])).is_empty());
        assert!(still_running(&["explorer".into()], &of(&["Lian Li"])).is_empty());
    }

    #[test]
    fn only_the_makers_own_program_manages_a_devices_settings() {
        let running: Vec<String> = ["explorer", "lghub_agent", "signalrgb"].map(String::from).to_vec();
        assert_eq!(managed_by(&running, "Logitech"), Some("Logitech G HUB"));
        assert_eq!(managed_by(&running, "LOGITECH G"), Some("Logitech G HUB"));
        // A program for every maker's devices manages no device's settings.
        assert_eq!(managed_by(&running, "Corsair"), None);
        assert_eq!(managed_by(&["explorer".into()], "Logitech"), None);
    }

    #[test]
    fn every_known_program_is_listed_with_its_installed_entry() {
        let running: Vec<String> = ["explorer", "signalrgb", "signalrgbservice"].map(String::from).to_vec();
        let installed = vec![
            InstalledApp { name: "L-Connect 3".into(), version: Some("1.10.0".into()) },
            InstalledApp { name: "Steam".into(), version: None },
            InstalledApp { name: "SignalRgb".into(), version: Some("2.4.11".into()) },
        ];
        let list = watched(&running, Some(&installed));
        assert_eq!(list.len(), VENDOR_APPS.len());
        let by = |n: &str| list.iter().find(|w| w.app == n).unwrap();
        let lc = by("L-Connect");
        assert!(!lc.running && lc.processes.is_empty() && lc.installed_known);
        assert_eq!(lc.installed.as_ref().map(|i| i.name.as_str()), Some("L-Connect 3"));
        let srgb = by("SignalRGB");
        assert!(srgb.running);
        assert_eq!(srgb.processes, ["signalrgb", "signalrgbservice"]);
        assert_eq!(srgb.installed.as_ref().and_then(|i| i.version.as_deref()), Some("2.4.11"));
        assert!(by("iCUE").installed.is_none());
        // Portable programs aren't called "not installed".
        assert!(!by("G-Helper").installed_known && !by("WireView (Thermal Grizzly)").installed_known);
        // Where installed programs can't be read, nothing claims to be missing.
        let unknown = watched(&running, None);
        assert!(unknown.iter().all(|w| !w.installed_known && w.installed.is_none()));
        // Every program is told running or not by its processes: since 2026-12-24 also
        // G.Skill's, by its folder, whose row said only "Installed" before.
        assert!(list.iter().all(|w| w.running_known), "no row needs the \"Installed\" badge");
        assert!(!by("G.Skill Trident Z Lighting Control").running);
    }

    #[test]
    fn steelseries_gg_is_found_and_matters_with_a_steelseries_module() {
        for process in ["steelseriesgg", "steelseriesggclient", "steelseriesengine"] {
            let found = conflicts(&[process.to_string()]);
            assert_eq!(found.iter().map(|c| c.app).collect::<Vec<_>>(), [STEELSERIES_APP], "{process}");
        }
        let with = |m: &[&str]| crate::config::Config { modules: Some(m.iter().map(|m| m.to_string()).collect()), ..Default::default() };
        assert!(!for_modules(STEELSERIES_APP, &with(&[])), "no note without a cause");
        assert!(!for_modules(STEELSERIES_APP, &with(&[candela_drivers::via::DRIVER])));
        for m in [candela_drivers::steelseries::DRIVER, candela_drivers::msi_laptop_keyboard::DRIVER] {
            assert!(for_modules(STEELSERIES_APP, &with(&[m])), "{m}");
        }
        assert!(for_device("SteelSeries", candela_drivers::steelseries::DRIVER, |_| true).contains(&STEELSERIES_APP));
    }

    #[test]
    fn swarm_is_found_by_its_program_name() {
        let running = ["turtle beach swarm ii", "turtle beach device service", "explorer"].map(String::from);
        let found = conflicts(&running);
        assert_eq!(found.iter().map(|c| c.app).collect::<Vec<_>>(), ["Turtle Beach Swarm II"]);
        assert_eq!(found[0].processes, ["turtle beach swarm ii"]);
        assert_eq!(conflicts(&["roccat swarm".to_string()])[0].app, "ROCCAT Swarm");
    }

    #[test]
    fn laptop_makers_programs_are_found_for_their_devices() {
        let running = ["awccservice".to_string(), "explorer".to_string()];
        for vendor in ["Alienware", "Dell", "Alienware / Dell"] {
            assert_eq!(still_running(&running, &of(&[vendor])), ["Alienware Command Center"], "{vendor}");
        }
        assert!(still_running(&running, &of(&["ASUS"])).is_empty());
        let running =
            ["lenovovantage", "lenovolegiontoolkit", "l5p-keyboard-rgb", "lztray", "utility"].map(String::from);
        assert_eq!(
            still_running(&running, &of(&["Lenovo"])),
            ["Lenovo Vantage / Legion Space", "Lenovo Legion Toolkit", "L5P-Keyboard-RGB"]
        );
        assert_eq!(conflicts(&running)[0].processes, ["lenovovantage", "lztray"]);
        let running = ["armourycrate", "ghelper", "asusd"].map(String::from);
        assert_eq!(
            still_running(&running, &of(&["ASUS"])),
            ["Armoury Crate / Aura", "G-Helper", "asusctl (asusd)"]
        );
    }

    #[test]
    fn the_wireview_app_matters_only_with_its_module() {
        let mut cfg = crate::config::Config { modules: Some(vec![]), ..Default::default() };
        assert!(!for_modules(WIREVIEW_APP, &cfg) && for_modules("iCUE", &cfg));
        cfg.modules = Some(vec![crate::modules::WIREVIEW.into()]);
        assert!(for_modules(WIREVIEW_APP, &cfg));
        // nvidia_FE_lighting likewise, with the NVIDIA lighting zones module.
        assert!(!for_modules(FE_LIGHTING_APP, &cfg));
        cfg.modules = Some(vec![candela_smbus::nvidia_illumination::DRIVER.into()]);
        assert!(for_modules(FE_LIGHTING_APP, &cfg) && !for_modules(WIREVIEW_APP, &cfg));
        let found = conflicts(&["felight".into(), "nvidia_fe_lighting".into()]);
        assert_eq!(found.iter().map(|c| c.app).collect::<Vec<_>>(), [FE_LIGHTING_APP]);
    }

    #[test]
    fn memory_and_board_makers_apps_matter_with_their_modules() {
        // The names docs/research/makers-programs-process-names.md gives (sections 10
        // and 13); until 2026-12-24 this test ran the guessed "furyctrl" and "polychrome
        // rgb", and G.Skill's and T-Force's guessed names, which nothing runs as.
        let running: Vec<String> = [
            "furycontrollerservice", "msi_central_service", "mystic_light_service", "rgbfusion",
            "gigabytecontrolcenter", "asrpolychromergb",
        ]
        .map(String::from)
        .to_vec();
        let found: Vec<&str> = conflicts(&running).iter().map(|c| c.app).collect();
        assert_eq!(
            found,
            [
                "Kingston FURY CTRL",
                "MSI Mystic Light",
                "Gigabyte Control Center / RGB Fusion",
                "ASRock Polychrome",
            ]
        );
        // G.Skill's and T-Force's programs run under names other programs have too:
        // by those names alone neither is found running, only by their folders
        // (`programs_told_by_their_folders_are_listed_running`). T-Force Blitz left the
        // list for a while on 2026-12-24 and is back since its folder tells it.
        assert!(conflicts(&["gaming".into(), "hid".into(), "blitz".into()]).is_empty());
        let memory_only = ["G.Skill Trident Z Lighting Control", "T-Force Blitz"];
        for (name, _) in ONLY_WITH {
            assert!(vendor(name).is_ok(), "{name} is a known program");
        }
        // Without the modules none matters; with the memory-stick module all do;
        // with a board's lighting module, that board's maker's app does.
        let mut cfg = crate::config::Config { modules: Some(vec![]), ..Default::default() };
        assert!(found.iter().all(|app| !for_modules(app, &cfg)));
        assert!(for_modules("Armoury Crate / Aura", &cfg), "as before");
        cfg.modules = Some(vec![candela_drivers::msi_mystic_light::DRIVER.into()]);
        assert!(for_modules("MSI Mystic Light", &cfg) && !for_modules("Kingston FURY CTRL", &cfg));
        cfg.modules = Some(vec![candela_smbus::gigabyte_gpu::DRIVER.into()]);
        assert!(for_modules("Gigabyte Control Center / RGB Fusion", &cfg) && !for_modules("MSI Mystic Light", &cfg));
        assert!(conflicts(&["gcc".to_string()]).is_empty(), "a compiler");
        // Gigabyte Control Center drives the AORUS laptops' keyboards too.
        cfg.modules = Some(vec![candela_drivers::aorus_laptop::DRIVER.into()]);
        assert!(for_modules("Gigabyte Control Center / RGB Fusion", &cfg) && !for_modules("MSI Mystic Light", &cfg));
        cfg.modules = Some(vec![DRAM.into()]);
        assert!(found.iter().chain(&memory_only).all(|app| for_modules(app, &cfg)));
        cfg.modules = Some(vec![candela_smbus::msi_gpu::DRIVER.into()]);
        assert!(memory_only.iter().all(|app| !for_modules(app, &cfg)));
    }

    #[test]
    fn a_card_makers_program_matters_with_its_cards_module() {
        for (process, app, driver) in [
            ("thpanel", "ThunderMaster", candela_smbus::palit_gpu::DRIVER),
            ("firestorm", "Zotac FireStorm", candela_smbus::zotac_gpu::DRIVER),
            ("keystone", "PowerColor Keystone", candela_smbus::powercolor_gpu::DRIVER),
            ("trixx", "Sapphire TriXX", candela_smbus::sapphire_gpu::DRIVER),
            ("ledsync", "EVGA LED Sync", candela_smbus::evga_gpu::DRIVER),
        ] {
            let found: Vec<&str> = conflicts(&[process.to_string()]).iter().map(|c| c.app).collect();
            assert_eq!(found, [app]);
            let maker = candela_drivers::descriptor(driver).unwrap().vendor;
            assert!(for_device(maker, "test", |_| true).contains(&app), "{app}");
            let with = |module: &str| crate::config::Config { modules: Some(vec![module.into()]), ..Default::default() };
            assert!(for_modules(app, &with(driver)) && !for_modules(app, &with(DRAM)), "{app}");
        }
    }

    #[test]
    fn the_vial_app_counts_for_via_keyboards_of_any_maker_with_their_module() {
        use candela_drivers::{keychron_qmk, via};
        let running = ["vial".to_string()];
        let found: Vec<&str> = conflicts(&running).iter().map(|c| c.app).collect();
        assert_eq!(found, [VIAL_APP]);
        // Its whole name only: a program whose name begins with it isn't it.
        assert!(conflicts(&["vialer".to_string()]).iter().all(|c| c.app != VIAL_APP));
        assert!(!watched(&["vialer".to_string()], None).iter().any(|w| w.app == VIAL_APP && w.running));
        // For the keyboards of the VIA driver and Keychron's, whatever their maker; not
        // for those makers' other devices. (Until 2026-12-24 it counted for Sharkoon's
        // devices, the listed boards' maker, only.)
        let keyboard = |maker: &str, driver: &str| vec![(maker.to_string(), driver.to_string())];
        for (maker, driver) in [("Sharkoon", via::DRIVER), ("Another maker", via::DRIVER), ("Keychron", keychron_qmk::DRIVER)] {
            assert_eq!(still_running(&running, &keyboard(maker, driver)), [VIAL_APP], "{maker}");
            assert!(for_device(maker, driver, |_| true).contains(&VIAL_APP), "{maker}");
        }
        assert!(still_running(&running, &of(&["Sharkoon", "Corsair"])).is_empty());
        assert!(!for_device("Sharkoon", "test", |_| true).contains(&VIAL_APP));
        let with = |modules: Vec<String>| crate::config::Config { modules: Some(modules), ..Default::default() };
        assert!(for_modules(VIAL_APP, &with(vec![via::DRIVER.into()])));
        assert!(for_modules(VIAL_APP, &with(vec![keychron_qmk::DRIVER.into()])));
        assert!(!for_modules(VIAL_APP, &with(vec![DRAM.into()])));
    }

    #[test]
    fn the_x56s_and_the_g6s_programs_count_for_those_devices_only() {
        use candela_drivers::{creative_g6, logitech_x56};
        let running = ["x56_hotas", "sbcommand", "creative app", "explorer"].map(String::from);
        let found: Vec<&str> = conflicts(&running).iter().map(|c| c.app).collect();
        assert_eq!(found, ["Logitech X56 software", "Sound Blaster Command", "Creative App"]);
        assert_eq!(still_running(&running, &of(&["Saitek"])), ["Logitech X56 software"]);
        assert_eq!(still_running(&running, &of(&["Creative"])), ["Sound Blaster Command", "Creative App"]);
        // A Logitech mouse or headset keeps getting its settings from Candela.
        assert_eq!(managed_by(&running, "Logitech"), None);
        let mut cfg = crate::config::Config { modules: Some(vec![]), ..Default::default() };
        assert!(found.iter().all(|app| !for_modules(app, &cfg)));
        cfg.modules = Some(vec![logitech_x56::DRIVER.into()]);
        assert!(for_modules(found[0], &cfg) && !for_modules(found[1], &cfg));
        cfg.modules = Some(vec![creative_g6::DRIVER.into()]);
        assert!(!for_modules(found[0], &cfg) && for_modules(found[1], &cfg) && for_modules(found[2], &cfg));
    }

    #[test]
    fn msi_monitor_programs_count_with_the_monitors_module_only() {
        // Section 12 of docs/protocols/monitor-lighting.md: MSI Center (Mystic Light)
        // and Gaming OSD drive MSI's monitors. Gaming OSD is found by the one process
        // section 6 of docs/research/wave1-open-questions.md names, Dragon Center by
        // its own since section 18 of docs/research/makers-programs-process-names.md
        // names them (until 2026-12-24 it wasn't looked for). LG's program runs as
        // "lg ultragear control center", not as the joined name.
        let running = ["monitormicrokeydetector", "gamingosd", "dragoncenter", "ultragearcontrolcenter"].map(String::from);
        let found: Vec<&str> = conflicts(&running).iter().map(|c| c.app).collect();
        assert_eq!(found, ["MSI Dragon Center", "MSI Gaming OSD"]);
        assert_eq!(conflicts(&running)[1].processes, ["monitormicrokeydetector"]);
        let mut cfg = crate::config::Config { modules: Some(vec![]), ..Default::default() };
        assert!(!for_modules("MSI Mystic Light", &cfg) && !for_modules("MSI Gaming OSD", &cfg));
        assert!(!for_modules("MSI Dragon Center", &cfg));
        cfg.modules = Some(vec![candela_drivers::msi_mystic_light::DRIVER.into()]);
        assert!(for_modules("MSI Mystic Light", &cfg) && !for_modules("MSI Gaming OSD", &cfg));
        assert!(for_modules("MSI Dragon Center", &cfg));
        cfg.modules = Some(vec![candela_drivers::msi_monitor::DRIVER.into()]);
        assert!(for_modules("MSI Mystic Light", &cfg) && for_modules("MSI Gaming OSD", &cfg));
        assert!(for_modules("MSI Dragon Center", &cfg));
        // Dragon Center counts with every module Mystic Light counts with.
        let modules = |app: &str| ONLY_WITH.iter().find(|(n, _)| *n == app).unwrap().1;
        assert_eq!(modules("MSI Dragon Center"), modules("MSI Mystic Light"));
        assert_eq!(vendor("MSI Dragon Center").unwrap().devices, vendor("MSI Mystic Light").unwrap().devices);
    }

    /// LG's program counts for the light ring's driver only, not for every maker whose
    /// name holds "lg" (Elgato).
    #[test]
    fn lgs_program_counts_for_its_monitors_only() {
        let lg = "LG UltraGear Control Center";
        let lg_monitor = candela_drivers::lg_monitor::DRIVER;
        let running = ["lg ultragear control center".to_string()];
        assert_eq!(conflicts(&running).iter().map(|c| c.app).collect::<Vec<_>>(), [lg]);
        let monitor = vec![("LG".to_string(), lg_monitor.to_string())];
        assert_eq!(still_running(&running, &monitor), [lg]);
        assert!(for_device("LG", lg_monitor, |_| true).contains(&lg));
        assert!(still_running(&running, &of(&["Elgato"])).is_empty());
        assert!(!for_device("Elgato", "test", |_| true).contains(&lg));
        assert_eq!(managed_by(&running, "Elgato"), None);
        let with = |module: &str| crate::config::Config { modules: Some(vec![module.into()]), ..Default::default() };
        assert!(for_modules(lg, &with(lg_monitor)) && !for_modules(lg, &with(DRAM)));
    }

    /// The makers' programs of docs/research/makers-programs-process-names.md, by the
    /// process names it gives as Task Manager's Details tab shows them, lowered and cut
    /// as the service does: each is found as its program. The look-alikes it names are
    /// found as none, nor are the names Candela may not take (generic ones, and those
    /// only a program's folder could tell).
    #[test]
    fn the_makers_programs_are_found_by_their_real_names() {
        let key = candela_games::program_key;
        let found = [
            ("PrecisionX_x64.exe", "EVGA Precision X1"),
            ("PrecisionXServer.exe", "EVGA Precision X1"),
            ("LEDSync.exe", "EVGA LED Sync"),
            ("Xtreme Tuner.exe", "Xtreme Tuner"),
            ("XtremeTuner Plus.exe", "Xtreme Tuner"),
            ("ThPanel.exe", "ThunderMaster"),
            ("THPanel.exe", "ThunderMaster"),
            ("TBPanel.exe", "EXPERTool"),
            ("VelocityX.exe", "PNY VelocityX"),
            ("iGameCenter.exe", "iGame Center"),
            ("iGameCenter.Service.exe", "iGame Center"),
            ("iGameCenter.Update.exe", "iGame Center"),
            ("iGC.Lite.exe", "iGame Center"),
            ("iGame.DynamikLight.exe", "iGame Center"),
            ("iGame.LightingService.exe", "iGame Center"),
            ("FireStorm.exe", "Zotac FireStorm"),
            ("PowerColor_Keystone.exe", "PowerColor Keystone"),
            ("Keystone.exe", "PowerColor Keystone"),
            ("DevilZone.exe", "PowerColor Keystone"),
            ("AsrPolychromeRGB.exe", "ASRock Polychrome"),
            ("PolychromeLauncher.exe", "ASRock Polychrome"),
            ("TRIXX.exe", "Sapphire TriXX"),
            ("FuryControllerService.exe", "Kingston FURY CTRL"),
            ("TT RGB Plus.exe", "TT RGB PLUS"),
            ("ArmouryCrate.exe", ARMOURY_APP),
            ("ArmouryCrate.Service.exe", ARMOURY_APP),
            ("ArmouryCrate.UserSessionHelper.exe", ARMOURY_APP),
            ("LightingService.exe", ARMOURY_APP),
            ("AacAmbientLighting.exe", ARMOURY_APP),
            ("AacKingstonDramHal_x64.exe", ARMOURY_APP),
            ("AacKingstonDramHal_x86.exe", ARMOURY_APP),
            ("asus_framework.exe", ARMOURY_APP),
            ("NZXT CAM.exe", "NZXT CAM"),
            ("cam_helper.exe", "NZXT CAM"),
            ("CAMService.exe", "NZXT CAM"),
            ("CAM_V3.exe", "NZXT CAM"),
            ("DragonCenter.exe", "MSI Dragon Center"),
            ("DragonCenter_Service.exe", "MSI Dragon Center"),
            ("APP_Dragon_Center_Keeper.exe", "MSI Dragon Center"),
            ("LEDKeeper2.exe", "MSI Mystic Light"),
            ("LightKeeperService.exe", "MSI Mystic Light"),
            ("LG UltraGear Control Center.exe", "LG UltraGear Control Center"),
            ("LGGamingMonitorControlStartupApp.exe", "LG UltraGear Control Center"),
        ];
        for (process, app) in found {
            let apps: Vec<&str> = conflicts(&[key(process)]).iter().map(|c| c.app).collect();
            assert_eq!(apps, [app], "{process}");
        }
        let never = [
            "Firestorm-Releasex64.exe", "Firestorm-Release.exe", "FirestormLauncher.exe", "KeystoneSomething.exe",
            "GamingServices.exe", "GamingServicesNet.exe", "Gaming.exe", "hid.exe", "Blitz.exe", "service.exe",
            "gcc.exe", "portal2.exe", "XtuService.exe", "AsrXTU.exe", "FrameView_x64.exe", "PresentMon_x64.exe",
            "DtsHPXV2Apo4Service.exe", "AacSetup.exe", "AacSetupAIO.exe",
        ];
        for process in never {
            assert!(conflicts(&[key(process)]).is_empty(), "{process}");
        }
        // Their "Installed apps" entries, as the page gives them; the Second Life
        // viewer's and the Blitz.gg app's are no program's.
        let entries = [
            ("EVGA Precision X1", "EVGA Precision X1"),
            ("LED Sync", "EVGA LED Sync"),
            ("XtremeTuner", "Xtreme Tuner"),
            ("XtremeTuner Plus", "Xtreme Tuner"),
            ("Thunder Master v4.14", "ThunderMaster"),
            ("EXPERTool v11.5", "EXPERTool"),
            ("VelocityX", "PNY VelocityX"),
            ("iGameCenter version 2.0.0.48", "iGame Center"),
            ("iGame Dynamik Light", "iGame Center"),
            ("POWERCOLOR KEYSTONE", "PowerColor Keystone"),
            ("PowerColor DevilZone 1.3.2", "PowerColor Keystone"),
            ("ASRRGBLED v2.0.205", "ASRock Polychrome"),
            ("Sapphire TRIXX 9.0.0", "Sapphire TriXX"),
            ("Trident Z Lighting Control", "G.Skill Trident Z Lighting Control"),
            ("G.SKILL Trident Z Lighting Control", "G.Skill Trident Z Lighting Control"),
            ("TT RGB Plus", "TT RGB PLUS"),
            ("NZXT CAM 4.52.2", "NZXT CAM"),
            ("Dragon Center", "MSI Dragon Center"),
            ("LG UltraGear™ Control Center", "LG UltraGear Control Center"),
        ];
        let installed_as = |name: &str| -> Vec<&str> {
            let list = [InstalledApp { name: name.into(), version: None }];
            watched(&[], Some(&list)).into_iter().filter(|w| w.installed.is_some()).map(|w| w.app).collect()
        };
        for (entry, app) in entries {
            assert_eq!(installed_as(entry), [app], "{entry}");
        }
        for entry in ["Firestorm-Releasex64", "Firestorm-Release", "Blitz"] {
            assert!(installed_as(entry).is_empty(), "{entry}");
        }
    }

    /// G.Skill's and T-Force's programs, found by their folders through the watcher's
    /// seam (no real process is looked at): Settings → This PC says they run, and the
    /// processes it shows are those that may be ended.
    #[test]
    fn programs_told_by_their_folders_are_listed_running() {
        use candela_games::Named;
        use candela_smbus::conflicts::{GSKILL_APP, TFORCE_APP};
        let named = |name: &str, path: Option<&str>| Named { name: name.into(), path: path.map(str::to_string) };
        let apps = |running: &[String]| conflicts(running).into_iter().map(|c| c.app).collect::<Vec<_>>();
        // The paths as the watcher gets them from Windows.
        let gskill = r"\Device\HarddiskVolume3\Program Files (x86)\G.SKILL\Trident Z Lighting Control";
        let running = with_folders(
            ["explorer", "hid", "gaming", "blitz", "gamingservices"].map(String::from).to_vec(),
            &[
                named("hid", Some(&format!(r"{gskill}\hid.exe"))),
                named("gaming", Some(&format!(r"{gskill}\Gaming.exe"))),
                named("blitz", Some(r"\Device\HarddiskVolume3\Users\Jo\AppData\Local\Programs\Blitz\Blitz.exe")),
            ],
            || panic!("every path is known"),
        );
        let list = watched(&running, Some(&[]));
        let by = |n: &str| list.iter().find(|w| w.app == n).unwrap();
        let g = by(GSKILL_APP);
        assert!(g.running && g.running_known);
        assert_eq!(g.processes, [r"\g.skill\trident z lighting control\hid", r"\g.skill\trident z lighting control\gaming"]);
        // The Blitz.gg app isn't T-Force Blitz.
        let t = by(TFORCE_APP);
        assert!(!t.running && t.running_known && !t.installed_known);
        assert_eq!(apps(&running), [GSKILL_APP]);
        // T-Force Blitz in Team Group's folder, on another drive and in other letters.
        let blitz = [named("blitz", Some(r"D:\TEAM GROUP INC\TeamGroup\BLITZ.EXE"))];
        let running = with_folders(vec!["blitz".into()], &blitz, || false);
        assert_eq!(apps(&running), [TFORCE_APP]);
        assert!(watched(&running, None).iter().any(|w| w.app == TFORCE_APP && w.running));
        // Elsewhere, nobody's.
        let elsewhere = [named("hid", Some(r"C:\Program Files\Another Maker\hid.exe")), named("gaming", Some(r"C:\Games\Gaming.exe"))];
        assert!(apps(&with_folders(vec![], &elsewhere, || true)).is_empty());
        // A path that isn't known: G.Skill's names while its "Installed apps" entry is
        // there (asked once), never Blitz.
        let asked = std::cell::Cell::new(0);
        let unknown = [named("hid", None), named("gaming", None), named("blitz", None)];
        let running = with_folders(vec![], &unknown, || {
            asked.set(asked.get() + 1);
            true
        });
        assert_eq!(asked.get(), 1);
        assert_eq!(apps(&running), [GSKILL_APP]);
        assert!(with_folders(vec![], &unknown, || false).is_empty());
        // Ending one wants its path: without it, no process is G.Skill's to end.
        let exe = std::path::Path::new(r"C:\Program Files (x86)\G.SKILL\Trident Z Lighting Control\hid.exe");
        let hid = std::ffi::OsStr::new("hid.exe");
        assert_eq!(listed_name(hid, Some(exe)), r"\g.skill\trident z lighting control\hid");
        assert_eq!(listed_name(hid, None), "hid");
        assert_eq!(listed_name(std::ffi::OsStr::new("HID.EXE"), Some(std::path::Path::new(r"C:\Tools\hid.exe"))), "hid");
        assert_eq!(listed_name(std::ffi::OsStr::new("L-Connect 3.EXE"), None), "l-connect 3");
        let shown = [r"\g.skill\trident z lighting control\hid".to_string(), "hid".to_string()];
        let theirs = targets(vendor(GSKILL_APP).unwrap(), &shown, &[(5, listed_name(hid, Some(exe))), (6, listed_name(hid, None))]);
        assert_eq!(theirs, [(5, shown[0].clone())]);
    }

    /// The service's lists match these names whole as `vendors.rs` does.
    #[test]
    fn the_cards_lists_whole_names_are_matched_whole_here_too() {
        for name in candela_smbus::conflicts::WHOLE_NAMES {
            assert!(WHOLE_NAMES.contains(name), "{name}");
            assert!(VENDOR_APPS.iter().any(|app| app.prefixes.contains(name)), "{name}");
            let longer = format!("{name}something");
            assert!(conflicts(std::slice::from_ref(&longer)).is_empty(), "{longer}");
        }
    }

    #[test]
    fn wave_link_matters_only_where_candela_drives_wave_devices() {
        let mut cfg = crate::config::Config { modules: Some(vec![]), ..Default::default() };
        assert!(!for_modules(WAVE_LINK_APP, &cfg));
        cfg.modules = Some(vec![candela_drivers::elgato_wave::DRIVER.into()]);
        assert_eq!(for_modules(WAVE_LINK_APP, &cfg), cfg!(target_os = "linux"));
        let found = conflicts(&["wavelink".to_string()]);
        assert_eq!(found.iter().map(|c| c.app).collect::<Vec<_>>(), [WAVE_LINK_APP]);
        // Its process on Windows: while it runs, the Wave devices' settings are
        // shown and not sent, on every system.
        let running = ["elgato.wavelink".to_string()];
        assert_eq!(conflicts(&running).iter().map(|c| c.app).collect::<Vec<_>>(), [WAVE_LINK_APP]);
        assert_eq!(managed_by(&running, "Elgato"), Some(WAVE_LINK_APP));
        assert_eq!(managed_by(&running, "Logitech"), None);
        assert_eq!(managed_by(&[], "Elgato"), None);
    }

    #[test]
    fn the_stream_deck_app_matters_only_with_a_deck_turned_on() {
        let driver = candela_lcd::drivers::elgato_stream_deck::DRIVER;
        let id = format!("{driver}:0fd9:0080:A1");
        let mut cfg = crate::config::Config { modules: Some(vec![driver.into()]), ..Default::default() };
        assert!(!for_modules(STREAM_DECK_APP, &cfg), "Candela's plugin needs the app");
        let mut deck = crate::config::LcdSettings::first(&id);
        cfg.lcds.insert(id.clone(), deck.clone());
        assert!(!for_modules(STREAM_DECK_APP, &cfg), "set up, still off");
        deck.enabled = true;
        cfg.lcds.insert(id, deck);
        assert!(for_modules(STREAM_DECK_APP, &cfg));
        cfg.modules = Some(vec![]);
        assert!(!for_modules(STREAM_DECK_APP, &cfg));
        // It is no Wave device's program.
        let running = ["streamdeck".to_string()];
        assert_eq!(conflicts(&running).iter().map(|c| c.app).collect::<Vec<_>>(), [STREAM_DECK_APP]);
        assert_eq!(managed_by(&running, "Elgato"), None);
        assert!(!for_device("Elgato", "test", |_| true).contains(&STREAM_DECK_APP));
    }

    #[test]
    fn openrgb_is_no_conflict_while_candela_takes_devices_from_it() {
        use crate::config::{Config, OpenRgbServer, Overrides};
        let server = |enabled| OpenRgbServer { host: "127.0.0.1".into(), port: 6742, enabled };
        let mut cfg = Config { modules: Some(vec![]), ..Default::default() };
        let ov = Overrides::default();
        assert!(matters(OPENRGB_APP, &cfg, &ov), "OpenRGB on its own fights Candela");
        cfg.openrgb.push(server(false));
        assert!(matters(OPENRGB_APP, &cfg, &ov), "a server turned off doesn't count");
        cfg.openrgb[0].enabled = true;
        assert!(!matters(OPENRGB_APP, &cfg, &ov));
        assert!(matters("SignalRGB", &cfg, &ov), "other programs still do");
        assert!(!matters(WIREVIEW_APP, &cfg, &ov), "and the WireView app still needs its module");
        // A server given on the command line counts too.
        cfg.openrgb.clear();
        let ov = Overrides { openrgb: vec![server(true)], ..Default::default() };
        assert!(!matters(OPENRGB_APP, &cfg, &ov));
        assert!(conflicts(&["openrgb".into()]).iter().any(|c| c.app == OPENRGB_APP), "the name it is found by");
    }

    #[test]
    fn only_known_programs_can_be_stopped() {
        // Refused before any process is looked at.
        assert!(stop("explorer", &[]).unwrap_err().contains("unknown program"));
        assert_eq!(process_name(std::ffi::OsStr::new("L-Connect 3.EXE")), "l-connect 3");
    }

    /// Tests never end a real process: the process list and the ending are made up.
    #[test]
    fn only_confirmed_processes_of_the_program_are_ended() {
        let openrgb = vendor("OpenRGB").unwrap();
        let running: Vec<(u32, String)> = [
            (10, "openrgb"),
            (11, "openrgb-helper"),
            (12, "explorer"),
            (13, "openrgbservice"),
            (14, "signalrgb"),
        ]
        .map(|(pid, name)| (pid, name.to_string()))
        .to_vec();
        // What the user didn't confirm, or another program's, is left alone.
        let confirmed = ["openrgb".to_string(), "openrgbservice".to_string(), "signalrgb".to_string()];
        let theirs = targets(openrgb, &confirmed, &running);
        assert_eq!(theirs, [(10, "openrgb".to_string()), (13, "openrgbservice".to_string())]);

        // A service is stopped through Windows, not ended.
        let mut ended = Vec::new();
        let services = [("OpenRGBService".to_string(), 13)];
        let out = end_programs(openrgb, &theirs, &services, |pid| {
            ended.push(pid);
            Ended::Yes
        });
        assert_eq!(ended, [10]);
        assert_eq!(out.app, "OpenRGB");
        assert_eq!((out.stopped, out.failed), (vec!["openrgb".to_string()], Vec::<String>::new()));

        // Windows refusing, or a process that is gone already.
        let out = end_programs(openrgb, &theirs, &[], |pid| if pid == 10 { Ended::Refused } else { Ended::Gone });
        assert_eq!(out.stopped, ["openrgbservice"]);
        assert_eq!(out.failed, ["openrgb: Windows did not let Candela end it"]);
    }
}
