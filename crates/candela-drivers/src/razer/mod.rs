//! Razer keyboards, keypads, mice, mousemats, headset stands, mouse docks, the
//! Charging Pad Chroma and the Chroma Addressable RGB Controller, over Razer's 90-byte HID
//! feature report; also the keyboards of Blade and Book laptops, the Kraken Kitty
//! Edition and the Tiamat 7.1 V2, Nommo speakers, Leviathan soundbars and the
//! Chroma accessories (Core enclosures, Mug Holder, HDK, Case Lighting Kit, Laptop
//! Stands, Mouse Bungee V3, Lian Li O11 and Tomahawk cases, Raptor 27, Thunderbolt
//! docks, Seiren Emote) over the same report, the older Kraken headsets, the
//! Kraken V4 family and the Barracuda X Chroma in their own formats ([`kraken`]),
//! and the Seiren V3 Chroma microphone in its own ([`seiren`]).
//!
//! Built from the clean-room descriptions `docs/protocols/razer.md` (the section
//! numbers below are that file's unless they say otherwise) and
//! `docs/protocols/razer-2.md`, and Candela's own code. Every device is
//! experimental until it has been tried on hardware.
//!
//! # Protocol
//!
//! Every command is one 90-byte feature report with report id 0: status (00),
//! transaction id, packet count (0000), protocol type (00), data size, command class
//! and id, 80 argument bytes, an XOR checksum of bytes 2 to 87 and a reserved byte
//! (section 4). The device's answer to the last command is fetched with a
//! get-feature request; it echoes the class, id and transaction id and carries a
//! status: new, busy, done, refused, "the device behind the receiver didn't
//! answer", not supported (section 5). What Candela sends ([`protocol`]):
//!
//! | Request | Meaning |
//! |---|---|
//! | `0F 03 00 00 rr ff ll` RGB… | a frame row, extended set |
//! | `0F 02 00 00 08` | show the frame, extended set |
//! | `03 0B FF rr ff ll` RGB…, `03 0A 05 00` | the same, standard set (BlackWidow Chroma V2, laptops, Core) |
//! | `03 0C ff ll` RGB… | one-row frame (Chroma Mug Holder, Firefly of 2016, DeathStalker Chroma, Mamba and Naga Chroma) |
//! | `03 02 00 id 00`, `03 01 00 id rr gg bb` | one LED's static mode and colour, not saved (section 16.12: DeathAdder Chroma, Naga Epic Chroma, Tartarus Chroma) |
//! | `03 82 01 id`, `03 81 01 id` | read the same, put back at stop |
//! | `00 81`, `00 82`, `00 86` | firmware, serial number, keyboard layout |
//! | `0F 80`, `0F 81 id` | the lighting regions, and the effects of one |
//! | `00 BF` | the devices paired with a receiver or the Mouse Dock Pro |
//! | `05 84`, `0F 82 pp id`, `0F 84 pp id` | active profile, saved effect, brightness |
//! | `0F 02 00 id …`, `0F 04 00 id bb` | an effect and a brightness, not saved |
//! | `00 84`, `00 04 mm 00` | device mode (Mouse Dock Pro, Charging Pad Chroma and Mug Holder only) |
//! | `00 84` | the Blade 14's keep-alive (razer-2.md 7.1) |
//! | `0E 84 01`, `03 83 01 05`, `03 03 00 id bb` | brightness of the laptops, the Core and the Mug Holder: read, and set unsaved |
//! | `07 80`, `07 84` | battery level and charging |
//! | `0F 88 06` | the ARGB controller's channel sizes |
//!
//! The ARGB controller takes its colours as one 320-byte report per channel on its
//! interface 1, without a reply (section 4); its commands go to interface 0. The
//! Leviathan V2 and V2 X and the Nommo V2 and V2 Pro put report id 07 in front of the message instead of 00
//! (razer-2.md section 3).
//!
//! # Nothing is saved
//!
//! Every report passes [`protocol::allowed`] (or [`protocol::allowed_argb`]) right
//! before it is sent, and nothing else reaches the device: the requests above with
//! storage byte 00 on every lighting command, the device mode only to the two
//! accessories that need it. Saving an effect or a brightness, profiles, pairing,
//! DPI, the ARGB channel sizes and everything else section 11 lists are refused;
//! so is everything section 11 of razer-2.md lists: the laptops' logo LED, Fn-key
//! mode, fan, power mode, boost and charge limit, the standard set's effects, the
//! device mode on the laptops and the Kitty Edition. The commands only some
//! products take (the device mode, the one-row frame, one LED's colour and effect,
//! the standard set's brightness, the laptops' brightness read) go only to those
//! products' USB ids.
//!
//! # Sequences (section 7)
//!
//! Opening reads the firmware version (which also settles the transaction id), the
//! keyboard layout (for ANSI or ISO key names), the lighting regions with their
//! effects (a device whose regions all lack the custom frame is not driven), the
//! paired devices of a receiver or the Mouse Dock Pro (each known one is lit
//! through it, as zones of the same Candela device), the battery and the ARGB
//! channel sizes. Starting reads every region's saved effect and brightness (in
//! the active profile on the three Huntsman V3 models that report it), sets driver
//! mode on the Mouse Dock Pro and the Charging Pad Chroma, and turns the brightness
//! up to full where it was read. A frame is every row, then the show-frame command;
//! on a wireless path each message waits for its final reply. Stopping puts the
//! device mode back first, then every effect and brightness read at start, all with
//! storage byte 00. A device that reported nothing to put back (and the standard
//! set, which has no reads) keeps Candela's last colours until it is switched off
//! and on; the capabilities' notes say so.
//!
//! The laptops, the Core and the Mug Holder (razer-2.md 7.1, 7.2): no effect can
//! be put back (the standard set's effects are forbidden), so the last frame stays
//! until the laptop restarts or the accessory is unplugged; their brightness is
//! read at start (`0E 84`, else `03 83`), turned up and put back at stop, all
//! unsaved. The Mug Holder also goes into driver mode and back. The Blade 14 (2021
//! and 2022) gets a device-mode read when nothing else went out for 2 seconds.
//!
//! The DeathAdder Chroma, Naga Epic Chroma and Tartarus Chroma have no frame: each
//! LED's effect and colour are read at start, the static mode is set once, and the
//! read values go back at stop, all with first argument 00 (section 16.12). The
//! Laptop Cooling Pad is also a fan controller, so it gets lighting frames and
//! reads and no other write; there is no fan command in the driver at all.
//!
//! # Guesses and quirks
//!
//! - The products of section 16 come from one or two sources and none was tried.
//!   For most only the interface number is known; the Windows collection follows the
//!   other products' (section 16.1). Their battery isn't read, because it isn't
//!   described (section 14).
//! - The Pro Type Ultra and the white DeathAdder Essential have white LEDs: they get
//!   the brightest channel of each colour on all three.
//! - Where the sources disagree on a transaction id (†), OpenRazer's value is tried
//!   first with the firmware read, then the other (section 5).
//! - Where they disagree on a matrix size, the smaller one is used unless a region
//!   record names the other (reading a record's last two bytes as rows and columns
//!   is itself a guess, section 10).
//! - The saved effect's reply is read as the arguments of `0F 02` (section 10's
//!   guess) and put back only when it echoes the request.
//! - A sleeping wireless device (status 04, or busy until the time runs out) gets
//!   no frames; it is asked again every 30 seconds and gets the whole frame when it
//!   answers.
//! - After the system resumes the service starts every device afresh, which sets
//!   driver mode again where it is needed (section 7).
//! - Products whose Windows interface isn't described are matched on Linux only;
//!   where the platforms' interfaces differ (the Nommo Chroma and Pro, the Kraken
//!   Kitty Edition, the Lian Li O11), each platform gets its own entry.
//! - Laptops OpenRazer gives no frames, and the two whose row width the sources
//!   dispute, get one black frame row at open, which is never shown (no show-frame
//!   command follows): a refusal (status 03 or 05) closes the device, or picks the
//!   other width (razer-2.md 2.1, 9.4).
//! - The Blade of Late 2016 gets its frames with transaction id 0x3F and the rest
//!   with the id the firmware read settled (OpenRazer, razer-2.md 2.1).
//! - The extended accessories' brightness goes through LED id 00 (OpenRazer); where
//!   that is refused, the brightness is left as it is rather than tried with 05.
//! - On Windows each exchange holds the named mutex that OpenRGB holds while it
//!   writes to a Razer device, `Global\RazerLinkReadWriteGuardMutex` (section 12).

use crate::SupportedDevice;
use crate::corsair_guard::Guard;
use crate::descriptors::Opened;
use crate::hid_util::{self, HidIo, classify};
use candela_core::with_parts::{Ports, WithParts};
use candela_core::device::Battery;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, ZoneInfo,
};
use hidapi::HidApi;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod keymaps;
mod kraken;
#[cfg(test)]
mod kraken_tests;
mod layout;
mod models;
mod protocol;
mod seiren;
#[cfg(test)]
mod seiren_tests;
#[cfg(test)]
mod tests;

use layout::Map;
use models::{Kind, Model, Set};
use protocol::{ARGB_CHANNELS, Cmd, KeyStandard, MAX_ROW_LEDS, Permits, Reply, Request};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "razer";

const VID: u16 = 0x1532;

/// Top-level collections section 2 names (usage page, usage).
const CONSUMER: (u16, u16) = (0x000C, 0x0001);
const MOUSE: (u16, u16) = (0x0001, 0x0002);
/// The BlackWidow V4 family before firmware 1.5, and the V4 75%.
const DESKTOP_0: (u16, u16) = (0x0001, 0x0000);
/// The Naga V3 Pro's collection, on whichever interface has it (OpenRGB); also the
/// Nommo speakers' and the Kraken Kitty Edition's on Windows (razer-2.md 2.3, 2.6).
const DESKTOP_3: (u16, u16) = (0x0001, 0x0003);
/// The Core's collection (razer-2.md 2.7).
const VENDOR_FF00: (u16, u16) = (0xFF00, 0x0001);

const fn entry(
    pid: u16,
    name: &'static str,
    interface: Option<i32>,
    usage: Option<(u16, u16)>,
) -> SupportedDevice {
    let (usage_page, usage) = match usage {
        Some((page, usage)) => (Some(page), Some(usage)),
        None => (None, None),
    };
    SupportedDevice {
        driver: DRIVER,
        vendor: "Razer",
        name,
        vid: VID,
        pid: Some(pid),
        interface,
        usage_page,
        usage,
        collection: None,
        experimental: true,
    }
}

/// Interface `interface`, the top-level collection with `usage`. On Linux the
/// interface is one hidraw node, which hidapi lists once per top-level collection,
/// so the same entry finds it there.
const fn hid(pid: u16, name: &'static str, interface: i32, usage: (u16, u16)) -> SupportedDevice {
    entry(pid, name, Some(interface), Some(usage))
}

/// Interface `interface`, any collection.
const fn node(pid: u16, name: &'static str, interface: i32) -> SupportedDevice {
    entry(pid, name, Some(interface), None)
}

/// Interface `interface` of a product whose Windows collection is only known by
/// analogy (section 16.1): the consumer collection on interface 3, the mouse one
/// on 0 and 2. On Linux, where the interface alone finds the node, any collection.
const fn by_analogy(pid: u16, name: &'static str, interface: i32) -> SupportedDevice {
    if cfg!(windows) {
        hid(
            pid,
            name,
            interface,
            if interface == 3 { CONSUMER } else { MOUSE },
        )
    } else {
        node(pid, name, interface)
    }
}

/// A laptop's keyboard: interface 2, usage page 0x0001, usage 0x0002 (razer-2.md
/// 2.1, OpenRGB's; the other sources' interfaces 1 and 0 are question 3).
const fn blade(pid: u16, name: &'static str) -> SupportedDevice {
    hid(pid, name, 2, MOUSE)
}

/// Devices handled by this driver (section 2). Those marked `cfg(not(windows))`
/// have no described Windows collection, so they are left alone there rather than
/// sent reports on a guessed one (section 3: "don't try").
pub const SUPPORTED: &[SupportedDevice] = &[
    // Keyboards.
    hid(0x024E, "BlackWidow V3", 3, CONSUMER),
    hid(0x025A, "BlackWidow V3 Pro (wired)", 2, MOUSE),
    // Interface 2 (section 16.8).
    by_analogy(0x025C, "BlackWidow V3 Pro (receiver)", 2),
    hid(0x0A24, "BlackWidow V3 Tenkeyless", 2, MOUSE),
    hid(0x0258, "BlackWidow V3 Mini HyperSpeed (wired)", 3, CONSUMER),
    hid(
        0x0271,
        "BlackWidow V3 Mini HyperSpeed (receiver)",
        3,
        CONSUMER,
    ),
    hid(0x0287, "BlackWidow V4", 3, CONSUMER),
    hid(0x0287, "BlackWidow V4", 3, DESKTOP_0),
    hid(0x028D, "BlackWidow V4 Pro", 3, CONSUMER),
    hid(0x028D, "BlackWidow V4 Pro", 3, DESKTOP_0),
    hid(0x0293, "BlackWidow V4 X", 2, MOUSE),
    hid(0x02A5, "BlackWidow V4 75%", 3, DESKTOP_0),
    hid(0x02B3, "BlackWidow V4 Pro 75% (wired)", 3, CONSUMER),
    hid(0x02B4, "BlackWidow V4 Pro 75% (receiver)", 2, MOUSE),
    hid(
        0x02D7,
        "BlackWidow V4 Tenkeyless HyperSpeed (wired)",
        3,
        CONSUMER,
    ),
    hid(
        0x02D5,
        "BlackWidow V4 Tenkeyless HyperSpeed (receiver)",
        2,
        MOUSE,
    ),
    hid(
        0x02D4,
        "BlackWidow V4 Low Profile Tenkeyless HyperSpeed (wired)",
        3,
        CONSUMER,
    ),
    hid(
        0x02D2,
        "BlackWidow V4 Low Profile Tenkeyless HyperSpeed (receiver)",
        2,
        MOUSE,
    ),
    by_analogy(0x02B9, "BlackWidow V4 Mini HyperSpeed (wired)", 3),
    by_analogy(0x02BA, "BlackWidow V4 Mini HyperSpeed (receiver)", 3),
    hid(0x0228, "BlackWidow Elite", 2, MOUSE),
    hid(0x0221, "BlackWidow Chroma V2", 2, MOUSE),
    hid(0x026C, "Huntsman V2", 3, CONSUMER),
    hid(0x026B, "Huntsman V2 Tenkeyless", 3, CONSUMER),
    hid(0x0266, "Huntsman V2 Analog", 3, CONSUMER),
    hid(0x0257, "Huntsman Mini", 2, MOUSE),
    hid(0x0282, "Huntsman Mini Analog", 3, CONSUMER),
    hid(0x02A6, "Huntsman V3 Pro", 3, CONSUMER),
    hid(0x02A7, "Huntsman V3 Pro Tenkeyless", 3, CONSUMER),
    by_analogy(0x02B0, "Huntsman V3 Pro Mini", 3),
    by_analogy(0x02CF, "Huntsman V3 Pro 8KHz", 3),
    by_analogy(0x02EA, "Huntsman V3 HE Magnetic TKL 8KHz", 3),
    hid(0x0226, "Huntsman Elite", 2, MOUSE),
    hid(0x0243, "Huntsman Tournament Edition", 2, MOUSE),
    hid(0x02A1, "Ornata V3", 2, MOUSE),
    hid(0x028F, "Ornata V3", 2, MOUSE),
    hid(0x02A3, "Ornata V3 Tenkeyless", 2, MOUSE),
    hid(0x0294, "Ornata V3 X", 2, MOUSE),
    hid(0x02A2, "Ornata V3 X", 2, MOUSE),
    hid(0x025D, "Ornata V2", 2, MOUSE),
    hid(0x0295, "DeathStalker V2", 3, CONSUMER),
    hid(0x0292, "DeathStalker V2 Pro (wired)", 3, CONSUMER),
    hid(0x0290, "DeathStalker V2 Pro (receiver)", 2, MOUSE),
    hid(
        0x0298,
        "DeathStalker V2 Pro Tenkeyless (wired)",
        3,
        CONSUMER,
    ),
    hid(
        0x0296,
        "DeathStalker V2 Pro Tenkeyless (receiver)",
        2,
        MOUSE,
    ),
    hid(0x025E, "Cynosa V2", 2, MOUSE),
    hid(0x022A, "Cynosa Chroma", 2, MOUSE),
    by_analogy(0x02CD, "Joro", 3),
    // Section 16.2.
    by_analogy(0x02D0, "Huntsman V3 Pro Tenkeyless 8KHz", 3),
    by_analogy(0x02D8, "Huntsman Signature Edition", 3),
    by_analogy(0x02D1, "Huntsman V3 Pro Mini 8KHz", 3),
    hid(0x02E4, "Huntsman V3 HE Magnetic Mini 65% 8KHz", 3, CONSUMER),
    by_analogy(0x02E6, "Huntsman V3 Pro Low-Profile Tenkeyless 8KHz", 3),
    by_analogy(0x02E5, "Huntsman V3 Tenkeyless 8KHz", 3),
    by_analogy(0x02B1, "Huntsman V3 X Tenkeyless", 2),
    by_analogy(0x02CC, "BlackWidow V4 Low-Profile HyperSpeed (wired)", 3),
    by_analogy(0x02C9, "BlackWidow V4 Low-Profile HyperSpeed (receiver)", 2),
    by_analogy(0x02F0, "BlackWidow V4 75% XBOX 25 Anniversary Edition", 3),
    by_analogy(0x02E3, "Reclusa X Mini 65%", 2),
    by_analogy(0x02EB, "Tartarus V2 Pro", 3),
    by_analogy(0x022B, "Tartarus V2", 2),
    by_analogy(0x0269, "Huntsman Mini (Japanese)", 2),
    by_analogy(0x0A23, "Turret for Xbox One, Gears of War 5 (keyboard)", 2),
    // Older keyboards and keypads (sections 16.4 and 16.12).
    hid(0x0227, "Huntsman", 2, MOUSE),
    hid(0x021E, "Ornata Chroma", 2, MOUSE),
    hid(0x0241, "BlackWidow (2019)", 2, MOUSE),
    hid(0x0203, "BlackWidow Chroma", 2, MOUSE),
    hid(0x0209, "BlackWidow Tournament Edition Chroma", 2, MOUSE),
    hid(0x0211, "BlackWidow Chroma Overwatch", 2, MOUSE),
    hid(0x0216, "BlackWidow X Chroma", 2, MOUSE),
    hid(0x021A, "BlackWidow X Chroma Tournament Edition", 2, MOUSE),
    hid(0x022C, "Cynosa Chroma Pro", 2, MOUSE),
    hid(0x023F, "Cynosa Lite", 2, MOUSE),
    hid(0x0237, "BlackWidow Essential", 2, MOUSE),
    hid(0x0277, "Pro Type Ultra (wired)", 2, MOUSE),
    hid(0x027B, "Pro Type Ultra (receiver)", 2, MOUSE),
    hid(0x0204, "DeathStalker Chroma", 2, MOUSE),
    hid(0x0207, "Orbweaver Chroma", 2, MOUSE),
    hid(0x0208, "Tartarus Chroma", 2, MOUSE),
    // Mice.
    hid(0x0084, "DeathAdder V2", 0, MOUSE),
    hid(0x007C, "DeathAdder V2 Pro (wired)", 0, MOUSE),
    hid(0x007D, "DeathAdder V2 Pro (receiver)", 0, MOUSE),
    hid(0x008C, "DeathAdder V2 Mini", 0, MOUSE),
    hid(0x0098, "DeathAdder Essential V2", 0, MOUSE),
    hid(0x0099, "Basilisk V3", 3, CONSUMER),
    hid(0x00AA, "Basilisk V3 Pro (wired)", 0, MOUSE),
    hid(0x00AB, "Basilisk V3 Pro (receiver)", 0, MOUSE),
    hid(0x00CC, "Basilisk V3 Pro 35K (wired)", 0, MOUSE),
    hid(0x00CD, "Basilisk V3 Pro 35K (receiver)", 0, MOUSE),
    hid(0x00CB, "Basilisk V3 35K", 3, CONSUMER),
    hid(0x00B9, "Basilisk V3 X HyperSpeed", 0, MOUSE),
    hid(0x0085, "Basilisk V2", 0, MOUSE),
    hid(0x0086, "Basilisk Ultimate (wired)", 0, MOUSE),
    hid(0x0088, "Basilisk Ultimate (receiver)", 0, MOUSE),
    hid(0x0078, "Viper", 0, MOUSE),
    hid(0x008A, "Viper Mini", 0, MOUSE),
    hid(0x007A, "Viper Ultimate (wired)", 0, MOUSE),
    hid(0x007B, "Viper Ultimate (receiver)", 0, MOUSE),
    hid(0x008F, "Naga Pro (wired)", 0, MOUSE),
    hid(0x0090, "Naga Pro (receiver)", 0, MOUSE),
    hid(0x00A7, "Naga V2 Pro (wired)", 0, MOUSE),
    hid(0x00A8, "Naga V2 Pro (receiver)", 0, MOUSE),
    hid(0x008D, "Naga Left-Handed Edition", 0, MOUSE),
    by_analogy(0x0096, "Naga X", 3),
    // Any interface with this collection (OpenRGB, low confidence). On Linux the
    // collection names the same interface, whose hidraw node hidapi lists with it.
    entry(0x00E7, "Naga V3 Pro (wired)", None, Some(DESKTOP_3)),
    entry(0x00E8, "Naga V3 Pro (receiver)", None, Some(DESKTOP_3)),
    hid(0x00A3, "Cobra", 0, MOUSE),
    hid(0x00AF, "Cobra Pro (wired)", 0, MOUSE),
    hid(0x00B0, "Cobra Pro (receiver)", 0, MOUSE),
    hid(0x006C, "Mamba Elite", 0, MOUSE),
    // Section 16.6.
    hid(0x00E2, "Basilisk V4 Pro (wired)", 3, CONSUMER),
    hid(0x00E3, "Basilisk V4 Pro (receiver)", 3, CONSUMER),
    by_analogy(0x00EB, "Basilisk V4 HyperSpeed (wired)", 3),
    by_analogy(0x00EA, "Basilisk V4 HyperSpeed (receiver)", 3),
    by_analogy(0x00DA, "Cobra HyperSpeed (wired)", 0),
    by_analogy(0x00DB, "Cobra HyperSpeed (receiver)", 0),
    by_analogy(0x00D6, "Basilisk V3 Pro 35K Phantom Green (wired)", 0),
    by_analogy(0x00D7, "Basilisk V3 Pro 35K Phantom Green (receiver)", 0),
    by_analogy(0x00D0, "Pro Click V2 (wired)", 0),
    by_analogy(0x00D1, "Pro Click V2 (receiver)", 0),
    by_analogy(0x00C7, "Pro Click V2 Vertical (wired)", 0),
    by_analogy(0x00C8, "Pro Click V2 Vertical (receiver)", 0),
    by_analogy(0x00D3, "Basilisk Mobile (wired)", 0),
    by_analogy(0x00D4, "Basilisk Mobile (receiver)", 0),
    by_analogy(0x00A1, "DeathAdder V2 Lite", 0),
    by_analogy(0x0059, "Lancehead (wired)", 0),
    by_analogy(0x005A, "Lancehead (receiver)", 0),
    by_analogy(0x0060, "Lancehead Tournament Edition", 0),
    by_analogy(0x0070, "Lancehead Wireless (2019) (wired)", 0),
    by_analogy(0x006F, "Lancehead Wireless (2019) (receiver)", 0),
    by_analogy(0x0073, "Mamba Wireless (2018) (wired)", 0),
    by_analogy(0x0072, "Mamba Wireless (2018) (receiver)", 0),
    by_analogy(0x005C, "DeathAdder Elite", 0),
    by_analogy(0x006E, "DeathAdder Essential", 0),
    by_analogy(0x0071, "DeathAdder Essential White Edition", 0),
    by_analogy(0x0064, "Basilisk", 0),
    by_analogy(0x0065, "Basilisk Essential", 0),
    by_analogy(0x006A, "Abyssus Elite D.Va Edition", 0),
    by_analogy(0x006B, "Abyssus Essential", 0),
    by_analogy(0x0091, "Viper 8KHz", 0),
    by_analogy(0x0093, "Naga Classic (2020)", 0),
    by_analogy(0x0067, "Naga Trinity", 0),
    by_analogy(0x0050, "Naga Hex V2", 0),
    by_analogy(0x0A22, "Turret for Xbox One, Gears of War 5 (mouse)", 0),
    by_analogy(0x0046, "Mamba Tournament Edition", 0),
    by_analogy(0x0053, "Naga Chroma", 0),
    by_analogy(0x0044, "Mamba (2015) (wired)", 0),
    by_analogy(0x0045, "Mamba (2015) (receiver)", 0),
    // Section 16.12.
    hid(0x0043, "DeathAdder Chroma", 0, MOUSE),
    hid(0x003E, "Naga Epic Chroma", 0, MOUSE),
    // Mousemats, stands, docks and controllers.
    hid(0x0C04, "Firefly V2", 0, MOUSE),
    hid(0x0C08, "Firefly V2 Pro", 0, MOUSE),
    hid(0x0C01, "Goliathus Chroma", 0, MOUSE),
    hid(0x0C02, "Goliathus Chroma Extended", 0, MOUSE),
    hid(0x0C06, "Goliathus Chroma 3XL", 0, MOUSE),
    hid(0x0C05, "Strider Chroma", 0, MOUSE),
    by_analogy(0x0C00, "Firefly (2016)", 0),
    // The mat of the pair, whose frame also holds the mouse's two LEDs (section
    // 16.6). The mouse's own id, 0069, is left out: what it takes is open.
    by_analogy(0x0068, "Firefly HyperFlux", 0),
    hid(0x0F20, "Base Station V2 Chroma", 0, MOUSE),
    hid(0x0F08, "Base Station Chroma", 0, MOUSE),
    hid(0x007E, "Mouse Dock Chroma", 0, MOUSE),
    hid(0x00A4, "Mouse Dock Pro", 0, MOUSE),
    hid(0x00F1, "Mouse Dock V2 Pro", 3, CONSUMER),
    hid(0x0F26, "Charging Pad Chroma", 0, CONSUMER),
    // Commands on interface 0 (any collection); `open` adds interface 1 for colours.
    node(0x0F1F, "Chroma Addressable RGB Controller", 0),
    // Blade and Book laptops' keyboards (razer-2.md 2.1).
    blade(0x0205, "Blade Stealth (2016)"),
    blade(0x020F, "Blade QHD (2016)"),
    blade(0x0210, "Blade Pro (Late 2016)"),
    blade(0x0220, "Blade Stealth (Late 2016)"),
    blade(0x0224, "Blade (Late 2016)"),
    blade(0x0225, "Blade Pro (2017)"),
    blade(0x022D, "Blade Stealth (Mid 2017)"),
    blade(0x022F, "Blade Pro FullHD (2017)"),
    blade(0x0232, "Blade Stealth (Late 2017)"),
    blade(0x0233, "Blade 15 (2018)"),
    blade(0x0234, "Blade Pro (2019)"),
    blade(0x0239, "Blade Stealth (2019)"),
    blade(0x023A, "Blade 15 (2019) Advanced"),
    blade(0x023B, "Blade 15 (2018) Base"),
    blade(0x0240, "Blade 15 (2018) Mercury"),
    blade(0x0245, "Blade 15 (Mid 2019) Mercury"),
    blade(0x0246, "Blade 15 (2019) Base"),
    blade(0x024A, "Blade Stealth (Late 2019)"),
    blade(0x024B, "Blade Advanced (Late 2019)"),
    blade(0x024C, "Blade Pro (Late 2019)"),
    blade(0x024D, "Blade 15 Studio Edition (2019)"),
    blade(0x0252, "Blade Stealth (Early 2020)"),
    blade(0x0253, "Blade 15 Advanced (2020)"),
    blade(0x0255, "Blade 15 Base (Early 2020)"),
    blade(0x0256, "Blade Pro 17 (Early 2020)"),
    blade(0x0259, "Blade Stealth (Late 2020)"),
    blade(0x0268, "Blade 15 Base (Late 2020)"),
    blade(0x026A, "Book 13 (2020)"),
    blade(0x026D, "Blade 15 Advanced (Early 2021)"),
    blade(0x026E, "Blade 17 Pro (Early 2021)"),
    blade(0x026F, "Blade 15 Base (Early 2021)"),
    blade(0x0270, "Blade 14 (2021)"),
    blade(0x0276, "Blade 15 Advanced (Mid 2021)"),
    blade(0x0279, "Blade 17 Pro (Mid 2021)"),
    blade(0x027A, "Blade 15 Base (2022)"),
    blade(0x028A, "Blade 15 Advanced (Early 2022)"),
    blade(0x028B, "Blade 17 (2022)"),
    blade(0x028C, "Blade 14 (2022)"),
    blade(0x029D, "Blade 14 (2023)"),
    blade(0x029E, "Blade 15 (2023)"),
    blade(0x029F, "Blade 16 (2023)"),
    blade(0x02B7, "Blade 16 (second id)"),
    blade(0x02A0, "Blade 18 (2023)"),
    blade(0x02B6, "Blade 14 (2024)"),
    blade(0x02B8, "Blade 18 (2024)"),
    blade(0x02C5, "Blade 14 (2025)"),
    blade(0x02C6, "Blade 16 (2025)"),
    blade(0x02C7, "Blade 18 (2025)"),
    blade(0x02E0, "Blade 16 (2026)"),
    blade(0x02E1, "Blade 18 (2026)"),
    // Headsets on the 90-byte report (razer-2.md 2.3). The Kitty Edition: OpenRGB's
    // interface 1 on Windows, OpenRazer's interface 0 on Linux (question 12).
    #[cfg(windows)]
    hid(0x0F19, "Kraken Kitty Edition", 1, DESKTOP_3),
    #[cfg(not(windows))]
    node(0x0F19, "Kraken Kitty Edition", 0),
    node(0x0F03, "Tiamat 7.1 V2", 0),
    // The Kraken headsets in their own formats ([`kraken`]): the memory format on
    // interface 3, the V4 format on interface 5 (razer-2.md 2.2, 2.5).
    hid(0x0501, "Kraken 7.1", 3, CONSUMER),
    hid(0x0506, "Kraken 7.1 (second id)", 3, CONSUMER),
    hid(0x0504, "Kraken 7.1 Chroma", 3, CONSUMER),
    hid(0x0510, "Kraken 7.1 V2", 3, CONSUMER),
    hid(0x0520, "Kraken Tournament Edition", 3, CONSUMER),
    hid(0x0527, "Kraken Ultimate", 3, CONSUMER),
    hid(0x056B, "Kraken V4 (wired)", 5, kraken::V4_USAGE),
    hid(0x056C, "Kraken V4 (receiver)", 5, kraken::V4_USAGE),
    hid(0x0587, "Kraken Kitty V3 Pro (wired)", 5, kraken::V4_USAGE),
    hid(0x0588, "Kraken Kitty V3 Pro (receiver)", 5, kraken::V4_USAGE),
    hid(0x0567, "Kraken V4 Pro (wired)", 5, kraken::V4_USAGE),
    hid(0x0568, "Kraken V4 Pro (receiver)", 5, kraken::V4_USAGE),
    by_analogy(0x0574, "Barracuda X Chroma", 3),
    // Speakers (razer-2.md 2.6). The Nommos' interface 1 isn't visible on Linux,
    // where their commands go to interface 0's 0001:0000 collection.
    #[cfg(windows)]
    hid(0x0517, "Nommo Chroma", 1, DESKTOP_3),
    #[cfg(not(windows))]
    hid(0x0517, "Nommo Chroma", 0, DESKTOP_0),
    #[cfg(windows)]
    hid(0x0518, "Nommo Pro", 1, DESKTOP_3),
    #[cfg(not(windows))]
    hid(0x0518, "Nommo Pro", 0, DESKTOP_0),
    hid(0x0532, "Leviathan V2", 2, CONSUMER),
    hid(0x054A, "Leviathan V2 X", 0, CONSUMER),
    hid(0x055C, "Nommo V2", 0, CONSUMER),
    hid(0x055A, "Nommo V2 Pro", 0, CONSUMER),
    // Accessories (razer-2.md 2.7).
    hid(0x0215, "Core", 0, VENDOR_FF00),
    hid(0x0F1A, "Core X Chroma", 2, MOUSE),
    hid(0x0F07, "Chroma Mug Holder", 0, MOUSE),
    hid(0x0F09, "Chroma HDK", 2, MOUSE),
    hid(0x0F0E, "Chroma PC Case Lighting Kit", 2, MOUSE),
    hid(0x0F0D, "Laptop Stand Chroma", 0, MOUSE),
    hid(0x0F2B, "Laptop Stand Chroma V2", 0, MOUSE),
    // razer.md 16.7.
    by_analogy(0x0F59, "Monitor Stand Chroma", 0),
    by_analogy(0x0F5A, "Laptop Monitor Stand Chroma", 0),
    by_analogy(0x0F43, "Laptop Cooling Pad", 0),
    by_analogy(0x0F27, "Tomahawk Gaming Desktop", 0),
    hid(0x0F1D, "Mouse Bungee V3 Chroma", 0, MOUSE),
    // OpenRGB's interface 2 on Windows, OpenRazer's interface 0 on Linux
    // (question 12).
    #[cfg(windows)]
    hid(0x0F13, "Lian Li O11 Dynamic Razer Edition", 2, MOUSE),
    #[cfg(not(windows))]
    node(0x0F13, "Lian Li O11 Dynamic Razer Edition", 0),
    // Interface 0 (OpenRazer); on Windows the description's guess, the collection
    // with usage page 0x0001.
    #[cfg(windows)]
    page(0x0F17, "Tomahawk ATX", 0, 0x0001),
    #[cfg(not(windows))]
    node(0x0F17, "Tomahawk ATX", 0),
    // No Windows source, and on Linux only "the interface with protocol 0": 0 is a
    // guess (question 18).
    #[cfg(not(windows))]
    node(0x0F12, "Raptor 27", 0),
    #[cfg(not(windows))]
    node(0x0F28, "Raptor 27 (165 Hz)", 0),
    // Any interface with the consumer collection: on the Thunderbolt 4 Dock that
    // keeps out the 0001:0003 collection OpenRGB takes for a headset (section 11).
    entry(0x0F21, "Thunderbolt 4 Dock Chroma", None, Some(CONSUMER)),
    entry(0x0F52, "Thunderbolt 5 Dock Chroma", None, Some(CONSUMER)),
    entry(0x0F1B, "Seiren Emote", None, Some(CONSUMER)),
    // A 64-byte report of its own ([`seiren`]).
    by_analogy(seiren::PID, seiren::NAME, 3),
];

/// Interface `interface`, any collection on usage page `usage_page`.
#[cfg(windows)]
const fn page(pid: u16, name: &'static str, interface: i32, usage_page: u16) -> SupportedDevice {
    SupportedDevice {
        usage_page: Some(usage_page),
        ..entry(pid, name, Some(interface), None)
    }
}

/// The ARGB controller's interface for its colour reports.
const COLOUR_INTERFACE: i32 = 1;
/// The named mutex OpenRGB holds for each report to a Razer device on Windows
/// (section 12).
const MUTEX: &str = "Global\\RazerLinkReadWriteGuardMutex";
/// How long to wait for that mutex.
const LOCK_WAIT_MS: u32 = 100;
/// Sends of a request that gets no final reply (OpenRGB sends a read up to 3 times).
const SENDS: usize = 3;
/// Reads of one reply, 2 ms apart: cabled, behind a receiver (section 5).
const READS_CABLED: usize = 25;
const READS_WIRELESS: usize = 50;
/// How long a reply may stay new or busy (section 8, a guess).
const PATIENCE_CABLED: Duration = Duration::from_millis(100);
const PATIENCE_WIRELESS: Duration = Duration::from_millis(500);
/// Frame-rate caps (section 8's suggestion, to be measured).
const FPS_CABLED: f32 = 30.0;
const FPS_WIRELESS: f32 = 15.0;
const FPS_ARGB: f32 = 30.0;
/// The current frame is sent again this often while nothing changes: a cheap
/// repair for a device that lost it (section 7, "Keepalive").
const REPEAT_CABLED: Duration = Duration::from_secs(5);
/// The service calls the keepalive at half of this, so every 10 seconds.
const REPEAT_WIRELESS: Duration = Duration::from_secs(20);
/// A wireless device that stopped answering is asked again after a second, then
/// after twice as long each time, up to 30 seconds (section 7, a guess): what looks
/// like sleep may have been one bad moment of the radio.
const PROBE_FIRST: Duration = Duration::from_secs(1);
const PROBE_EVERY: Duration = Duration::from_secs(30);
/// Frame messages in a row without any reply before a device counts as asleep. A
/// receiver whose device sleeps says so or stays busy (section 7).
const MISSES: u8 = 3;
/// The battery is read again this often while the device runs.
const BATTERY_EVERY: Duration = Duration::from_secs(60);
/// The Blade 14 drops Candela's lighting after 2.5 s without a message
/// (razer-2.md 7.1): the service calls `keepalive` after this long without a frame.
const KEEP_AWAKE: Duration = Duration::from_secs(2);

const NOTE_EXTENDED: &str = "Candela saves nothing on the device. When Candela stops, it puts back the \
    lighting the device reported at start; where it reported none, Candela's last colours stay until the \
    device is unplugged or switched off and on.";
const NOTE_STANDARD: &str = "Candela saves nothing on the device. When Candela stops, its last colours \
    stay until the device is unplugged or switched off and on, which brings its own lighting back.";
const NOTE_LAPTOP: &str = "Candela saves nothing on the laptop. When Candela stops, its last colours stay \
    until the laptop restarts, which brings its own lighting back; the keyboard's brightness goes back to what \
    it was.";
const NOTE_ACCESSORY: &str = "Candela saves nothing on the device. When Candela stops, its last colours stay \
    until the device is unplugged or switched off and on, which brings its own lighting back; its brightness \
    goes back to what it was.";
const NOTE_WIRELESS: &str = "Wireless: while the device sleeps or is out of range, updates pause; it is \
    asked now and then, at least every 30 seconds, and gets the current colours as soon as it answers.";

const NOTE_BATTERY_LIGHT: &str = "While Candela runs, its colours replace the light with which the dock \
    shows the mouse's battery, the warning at a low level included.";

/// Pauses between messages and reads.
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// At least this long between two messages (section 8).
    gap: Duration,
    /// Between the last frame row and the show-frame command (section 7).
    before_show: Duration,
    /// Between two reads of a reply that isn't final (section 5).
    poll: Duration,
    /// Before a refused read is sent again (section 5).
    retry: Duration,
    /// Whether each model's wait between a write and its first read applies
    /// (section 8).
    reply_waits: bool,
}

impl Timing {
    const REAL: Timing = Timing {
        gap: Duration::from_millis(1),
        before_show: Duration::from_millis(1),
        poll: Duration::from_millis(2),
        retry: Duration::from_millis(10),
        reply_waits: true,
    };
}

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

/// Time source for the sleep and battery timers; tests swap in a manual clock.
#[derive(Clone, Default)]
struct Clock(Option<Arc<Mutex<Instant>>>);

impl Clock {
    fn now(&self) -> Instant {
        match &self.0 {
            Some(t) => *t.lock().unwrap_or_else(|e| e.into_inner()),
            None => Instant::now(),
        }
    }
}

/// Where a request goes: what the device may be sent, how long it takes to answer,
/// and whether replies to frame messages are read too.
#[derive(Clone, Copy, Debug)]
struct Route {
    permits: Permits,
    wait: Duration,
    /// A receiver, or a device paired with one: every message waits for its final
    /// reply, which may take longer (sections 5 and 7).
    wireless: bool,
}

impl Route {
    fn reads(self) -> usize {
        if self.wireless {
            READS_WIRELESS
        } else {
            READS_CABLED
        }
    }

    fn patience(self) -> Duration {
        if self.wireless {
            PATIENCE_WIRELESS
        } else {
            PATIENCE_CABLED
        }
    }
}

/// How a request was answered (section 5).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer {
    /// Status 02.
    Done(Reply),
    /// Status 03, also after the one resend, or a status section 5 doesn't name.
    Refused,
    /// Status 05: the device lacks the command.
    Unsupported,
    /// Status 04, or new or busy until the time ran out behind a receiver: the
    /// device is asleep, off or out of range.
    Asleep,
    /// Nothing that matches came back.
    Silent,
}

/// How a frame message went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Posted {
    /// Out, and answered where the reply is read.
    Out,
    /// Nothing that matches came back.
    Silent,
    /// Status 04, or busy until the time ran out.
    Asleep,
}

/// What reading a reply found.
enum Settled {
    Final(Reply),
    /// It stayed new or busy.
    Pending,
    /// Nothing matched.
    Nothing,
}

/// A HID handle with the pacing, the shared lock and the allow-list.
struct Port<I: HidIo> {
    io: I,
    guard: Guard,
    timing: Timing,
    last_tx: Option<Instant>,
}

impl<I: HidIo> Port<I> {
    fn new(io: I, guard: Guard, timing: Timing) -> Self {
        Self {
            io,
            guard,
            timing,
            last_tx: None,
        }
    }

    /// Waits until the last message is at least the gap ago.
    fn pace(&self) {
        if let Some(last) = self.last_tx {
            let since = last.elapsed();
            if since < self.timing.gap {
                pause(self.timing.gap - since);
            }
        }
    }

    /// Sends `req` if the allow-list lets it through to a device with `permits`.
    fn send(&mut self, req: &Request, permits: Permits) -> DeviceResult<()> {
        let report = req.report_as(permits.report_id());
        protocol::allowed(&report, permits).map_err(|why| {
            DeviceError::Protocol(format!("Candela refused to send {}: {why}", req.cmd))
        })?;
        self.pace();
        let sent = self.io.send_feature_report(&report).map_err(classify);
        self.last_tx = Some(Instant::now());
        sent
    }

    /// Sends an ARGB colour report (section 4), which gets no reply.
    fn send_colours(&mut self, report: &[u8]) -> DeviceResult<()> {
        protocol::allowed_argb(report).map_err(|why| {
            DeviceError::Protocol(format!("Candela refused to send a colour report: {why}"))
        })?;
        let Some(_held) = self.guard.lock(LOCK_WAIT_MS) else {
            tracing::debug!(
                "Razer: another program kept the shared lock; a colour report was skipped"
            );
            return Ok(());
        };
        self.pace();
        let sent = self.io.send_feature_report(report).map_err(classify);
        self.last_tx = Some(Instant::now());
        sent
    }

    /// One read of the reply. A failed read counts as nothing read; only a device
    /// that is gone is an error.
    fn read(&mut self, report_id: u8) -> DeviceResult<Option<Reply>> {
        let mut buf = [0u8; protocol::REPORT_LEN];
        buf[0] = report_id;
        match self.io.get_feature_report(&mut buf).map_err(classify) {
            Ok(n) if n > 8 => Ok(Reply::parse(&buf)),
            Ok(_) => Ok(None),
            Err(DeviceError::Disconnected) => Err(DeviceError::Disconnected),
            Err(_) => Ok(None),
        }
    }

    /// Reads until the reply to `req` is final, or the reads or the time run out
    /// (section 5). Replies to other requests are stale and read past.
    fn settle(&mut self, req: &Request, route: Route) -> DeviceResult<Settled> {
        if self.timing.reply_waits {
            pause(route.wait);
        }
        let deadline = Instant::now() + route.patience();
        let mut pending = false;
        for i in 0..route.reads() {
            if i > 0 {
                if Instant::now() >= deadline {
                    break;
                }
                pause(self.timing.poll);
            }
            match self.read(route.permits.report_id())? {
                Some(r) if r.answers(req) && r.is_final() => return Ok(Settled::Final(r)),
                Some(r) if r.answers(req) => pending = true,
                _ => {}
            }
        }
        Ok(if pending {
            Settled::Pending
        } else {
            Settled::Nothing
        })
    }

    /// Sends a request whose answer matters and returns it: sent again when nothing
    /// final comes back (three sends at most), a read once more 10 ms after a
    /// refusal, never while a relayed device is still busy (section 5).
    fn ask(&mut self, req: &Request, route: Route) -> DeviceResult<Answer> {
        let read = req.cmd.is_read();
        let mut refused = false;
        for _ in 0..SENDS {
            let settled = {
                let Some(_held) = self.guard.lock(LOCK_WAIT_MS) else {
                    tracing::debug!(
                        "Razer: another program kept the shared lock; {} not sent",
                        req.cmd
                    );
                    return Ok(Answer::Silent);
                };
                self.send(req, route.permits)?;
                self.settle(req, route)?
            };
            match settled {
                Settled::Final(r) => match r.status {
                    protocol::status::OK => return Ok(Answer::Done(r)),
                    protocol::status::TIMEOUT => return Ok(Answer::Asleep),
                    protocol::status::UNSUPPORTED => return Ok(Answer::Unsupported),
                    protocol::status::FAILED if read && !refused => {
                        refused = true;
                        pause(self.timing.retry);
                    }
                    // Refused again, a refused write, or a status section 5 doesn't
                    // name: not sent again.
                    _ => return Ok(Answer::Refused),
                },
                Settled::Pending if route.wireless => return Ok(Answer::Asleep),
                Settled::Pending | Settled::Nothing => {}
            }
        }
        Ok(if refused {
            Answer::Refused
        } else {
            Answer::Silent
        })
    }

    /// Sends one frame message. On a cable its reply isn't read; on a wireless path
    /// it is, until it is final, before anything else goes out (section 7).
    fn post(&mut self, req: &Request, route: Route) -> DeviceResult<Posted> {
        let Some(_held) = self.guard.lock(LOCK_WAIT_MS) else {
            tracing::debug!(
                "Razer: another program kept the shared lock; {} skipped",
                req.cmd
            );
            return Ok(Posted::Out);
        };
        self.send(req, route.permits)?;
        if !route.wireless {
            return Ok(Posted::Out);
        }
        Ok(match self.settle(req, route)? {
            Settled::Final(r) if r.status == protocol::status::TIMEOUT => Posted::Asleep,
            // Done, refused ("carry on with the next frame") or not supported.
            Settled::Final(_) => Posted::Out,
            Settled::Pending => Posted::Asleep,
            Settled::Nothing => Posted::Silent,
        })
    }
}

/// What `start` read or changed, for `stop` to put back.
#[derive(Clone, Debug, Default, PartialEq)]
struct Saved {
    /// The transaction id the device mode answered to, and the mode to set again.
    mode: Option<(u8, u8)>,
    lights: Vec<SavedLight>,
    /// The early Chroma devices' LEDs (section 16.12): id, effect and colour read.
    leds: Vec<(u8, u8, Rgb)>,
    /// The standard set's brightness: LED id and the value read (razer-2.md 7.1,
    /// 7.2).
    standard: Option<(u8, u8)>,
}

/// The saved lighting of one LED id, as far as it was read.
#[derive(Clone, Debug, PartialEq)]
struct SavedLight {
    led: u8,
    effect: Option<protocol::Effect>,
    brightness: Option<u8>,
}

/// One device the handle reaches: the opened one, or one paired with its receiver
/// (section 3).
struct Target {
    model: &'static Model,
    /// What it may be sent beyond every device's commands, by its real USB id.
    permits: Permits,
    tid: u8,
    /// A reply confirmed `tid` (else the device slept when it was probed).
    tid_known: bool,
    /// Replies are read after every message, frames too.
    wireless: bool,
    /// Reached through the opened device's receiver.
    paired: bool,
    map: Map,
    /// Where its LEDs start in a frame.
    first_led: usize,
    /// The LED ids of its region list, if it answered one.
    regions: Option<Vec<u8>>,
    /// Commands it answered "not supported" to: not sent again.
    unsupported: Vec<Cmd>,
    saved: Saved,
    /// Taken over since `start`: `stop` puts back what `saved` holds.
    taken: bool,
    /// While it sleeps: when to ask it again.
    asleep: Option<Instant>,
    /// How long until it is asked the next time; doubles with each time.
    probe_after: Duration,
    /// Frame messages in a row that nothing answered.
    misses: u8,
    battery: Option<Battery>,
    battery_at: Option<Instant>,
    /// The colours last given, sent again when it wakes.
    last: Option<Vec<Rgb>>,
    firmware: Option<String>,
    serial: Option<String>,
    /// The ARGB controller's LED count per channel.
    channels: [u8; ARGB_CHANNELS],
}

impl Target {
    fn new(model: &'static Model, pid: u16, wireless: bool, paired: bool) -> Self {
        Self {
            model,
            permits: Permits::for_pid(pid).with_report_id(model.report_id),
            tid: model.tid,
            tid_known: false,
            wireless,
            paired,
            map: Map {
                rows: 0,
                cols: 0,
                zones: Vec::new(),
                cells: Vec::new(),
            },
            first_led: 0,
            regions: None,
            unsupported: Vec::new(),
            saved: Saved::default(),
            taken: false,
            asleep: None,
            probe_after: PROBE_FIRST,
            misses: 0,
            battery: None,
            battery_at: None,
            last: None,
            firmware: None,
            serial: None,
            channels: [0; ARGB_CHANNELS],
        }
    }

    fn route(&self) -> Route {
        Route {
            permits: self.permits,
            wait: Duration::from_micros(u64::from(self.model.wait_us)),
            wireless: self.wireless,
        }
    }
}

/// Facts about the opened interface, gathered by [`open`].
struct Meta {
    /// Its USB product id, which may differ from the model's when a device rule
    /// opens it as a product it is like.
    pid: u16,
    id: String,
    location: String,
    serial: Option<String>,
}

impl Meta {
    fn of(info: &hidapi::DeviceInfo) -> Self {
        Self {
            pid: info.product_id(),
            id: hid_util::device_id(DRIVER, info),
            location: info.path().to_string_lossy().into_owned(),
            serial: info
                .serial_number()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
        }
    }
}

/// A Razer device and the devices paired with it.
struct Razer<I: HidIo> {
    port: Port<I>,
    /// The ARGB controller's interface 1, which takes the colours.
    colours: Option<Port<I>>,
    info: DeviceInfo,
    /// The opened device first, then the ones paired with it.
    targets: Vec<Target>,
    zones: Vec<ZoneInfo>,
    clock: Clock,
    started: bool,
}

impl<I: HidIo> Razer<I> {
    /// Opens `model` on `port` (and the ARGB controller's colour interface): the
    /// reads of section 7, "Open". The notes are for the user.
    fn connect(
        port: Port<I>,
        colours: Option<Port<I>>,
        model: &'static Model,
        meta: Meta,
        clock: Clock,
    ) -> DeviceResult<(Self, Vec<String>)> {
        let suffix = match (model.has_twin(), model.receiver) {
            (false, _) => "",
            (true, false) => " (wired)",
            (true, true) => " (wireless)",
        };
        let mut d = Razer {
            port,
            colours,
            info: DeviceInfo {
                id: meta.id,
                name: format!("Razer {}{suffix}", model.name),
                vendor: "Razer".into(),
                kind: device_kind(model.kind),
                driver: DRIVER.into(),
                location: meta.location,
                serial: meta.serial,
                firmware: None,
                product: None,
            },
            targets: vec![Target::new(model, meta.pid, model.receiver, false)],
            zones: Vec::new(),
            clock,
            started: false,
        };
        d.discover(0)?;
        let mut notes = Vec::new();
        if model.lists_paired() && d.targets[0].asleep.is_none() {
            d.add_paired(&mut notes)?;
        }
        d.place_zones();
        d.info.firmware = d.targets[0].firmware.clone();
        if d.info.serial.is_none() {
            d.info.serial = d.targets[0].serial.clone();
        }
        Ok((d, notes))
    }

    /// Asks target `t`, and keeps track of what the answer says about it. Any final
    /// status but 0x04 means the device answered, so it is awake (section 5).
    fn ask(&mut self, t: usize, req: Request) -> DeviceResult<Answer> {
        if self.targets[t].unsupported.contains(&req.cmd) {
            return Ok(Answer::Unsupported);
        }
        let route = self.targets[t].route();
        let answer = self.port.ask(&req, route)?;
        match answer {
            Answer::Done(_) | Answer::Refused => self.targets[t].asleep = None,
            Answer::Unsupported => {
                let tg = &mut self.targets[t];
                tg.unsupported.push(req.cmd);
                tg.asleep = None;
            }
            Answer::Asleep if route.wireless => self.fall_asleep(t),
            // A cabled device has no receiver to time out behind.
            Answer::Asleep => return Ok(Answer::Refused),
            Answer::Silent => {}
        }
        Ok(answer)
    }

    fn fall_asleep(&mut self, t: usize) {
        let now = self.clock.now();
        let tg = &mut self.targets[t];
        if tg.asleep.is_none() {
            tracing::info!(
                "Razer {}: not answering; it is probably asleep, off or out of range. Its lighting resumes when it answers",
                tg.model.name
            );
        }
        tg.asleep = Some(now + tg.probe_after);
    }

    /// Sends one frame message to target `t`; `false`: it sleeps, and the rest of the
    /// frame waits until it wakes.
    fn post(&mut self, t: usize, req: &Request) -> DeviceResult<bool> {
        let route = self.targets[t].route();
        let posted = self.port.post(req, route)?;
        let tg = &mut self.targets[t];
        match posted {
            Posted::Out => {
                tg.misses = 0;
                tg.probe_after = PROBE_FIRST;
                return Ok(true);
            }
            Posted::Silent => {
                tg.misses += 1;
                if tg.misses < MISSES {
                    return Ok(true);
                }
            }
            Posted::Asleep => {}
        }
        tg.misses = 0;
        self.fall_asleep(t);
        Ok(false)
    }

    /// Section 7, "Open", for target `t`: transaction id and firmware, serial number,
    /// keyboard layout, regions, battery, ARGB channel sizes; then its map.
    fn discover(&mut self, t: usize) -> DeviceResult<()> {
        self.probe_tid(t)?;
        let model = self.targets[t].model;
        let tid = self.targets[t].tid;
        if self.awake(t)
            && !self.targets[t].paired
            && let Answer::Done(r) = self.ask(t, protocol::serial(tid))?
        {
            self.targets[t].serial = protocol::serial_number(&r);
        }
        let mut keys = KeyStandard::Unknown;
        if self.awake(t)
            && model.layout.has_keys()
            && let Answer::Done(r) = self.ask(t, protocol::layout(tid))?
        {
            keys = protocol::key_standard(&r);
        }
        let mut alt = self.awake(t) && model.set == Set::Extended && self.read_regions(t)?;
        if model.trial && self.awake(t) {
            alt = self.try_frames(t)?;
        }
        if self.awake(t) && model.battery_tid.is_some() {
            self.read_battery(t)?;
        }
        if model.is_argb() {
            self.read_channels(t)?;
        }
        let tg = &mut self.targets[t];
        tg.map = layout::build(model.layout, keys, alt, &tg.channels);
        Ok(())
    }

    fn awake(&self, t: usize) -> bool {
        self.targets[t].asleep.is_none()
    }

    /// Settles the transaction id with a firmware read (section 5): OpenRazer's
    /// value first, then the other source's (†). The first that gets status 02
    /// wins; else the first the device answered at all. A cabled device that
    /// answers neither is not one this driver can talk to; a wireless one sleeps.
    fn probe_tid(&mut self, t: usize) -> DeviceResult<()> {
        let model = self.targets[t].model;
        let route = self.targets[t].route();
        let mut answered = None;
        for tid in model.tids() {
            match self.port.ask(&protocol::firmware(tid), route)? {
                Answer::Done(r) => {
                    let tg = &mut self.targets[t];
                    tg.tid = tid;
                    tg.tid_known = true;
                    tg.asleep = None;
                    tg.firmware = Some(protocol::firmware_version(&r));
                    return Ok(());
                }
                Answer::Asleep if route.wireless => {
                    self.fall_asleep(t);
                    return Ok(());
                }
                Answer::Silent => {}
                Answer::Refused | Answer::Unsupported | Answer::Asleep => {
                    answered.get_or_insert(tid);
                }
            }
        }
        if let Some(tid) = answered {
            let tg = &mut self.targets[t];
            tg.tid = tid;
            tg.tid_known = true;
            tg.asleep = None;
            return Ok(());
        }
        if route.wireless {
            self.fall_asleep(t);
            return Ok(());
        }
        let ids: Vec<String> = model.tids().map(|t| format!("{t:#04X}")).collect();
        Err(DeviceError::Protocol(format!(
            "no reply to the firmware read (00 81) with transaction id {}; this may not be the interface \
             Razer's commands go to",
            ids.join(" or ")
        )))
    }

    /// Reads the region list and each region's effects (section 7). Refuses a
    /// device whose regions all answer and none offers the custom frame; returns
    /// whether a region record names the other source's matrix size (†).
    fn read_regions(&mut self, t: usize) -> DeviceResult<bool> {
        let model = self.targets[t].model;
        let tid = self.targets[t].tid;
        let Answer::Done(r) = self.ask(t, protocol::regions(tid))? else {
            return Ok(false);
        };
        let records = protocol::regions_of(&r);
        if records.is_empty() {
            return Ok(false);
        }
        let mut all_read = true;
        let mut frames = false;
        for rec in &records {
            match self.ask(t, protocol::region_effects(tid, rec[0]))? {
                Answer::Done(e) => {
                    frames |=
                        protocol::region_effects_of(&e).contains(&protocol::EFFECT_CUSTOM_FRAME);
                }
                _ => all_read = false,
            }
            if !self.awake(t) {
                return Ok(false);
            }
        }
        self.targets[t].regions = Some(records.iter().map(|r| r[0]).collect());
        // The ARGB controller's colours don't go through effect 08.
        if all_read && !frames && !model.is_argb() {
            return Err(DeviceError::Unsupported(format!(
                "Razer {} lists its lighting regions, but none can show a custom frame, so it can't be lit live",
                model.name
            )));
        }
        Ok(model
            .layout
            .alt_size()
            .is_some_and(|size| records.iter().any(|r| (r[3], r[4]) == size)))
    }

    /// One black row of the standard set's frame, asked for its status and never
    /// shown (no show-frame command follows), on a laptop section 2.1 of razer-2.md
    /// isn't sure takes frames: at the width section 2 gives, then at the other
    /// source's (9.4). Returns whether the other width was taken; a device that
    /// refuses both (status 03 or 05) is closed and sent nothing more.
    fn try_frames(&mut self, t: usize) -> DeviceResult<bool> {
        let model = self.targets[t].model;
        let tid = model.frame_tid.unwrap_or(self.targets[t].tid);
        let first =
            layout::build(model.layout, KeyStandard::Unknown, false, &[0; ARGB_CHANNELS]).cols;
        let other = model.layout.alt_size().map(|(_, cols)| cols);
        for (i, cols) in [Some(first), other].into_iter().flatten().enumerate() {
            let black = vec![Rgb::BLACK; cols as usize];
            match self.ask(t, protocol::standard_row(tid, 0, 0, &black))? {
                Answer::Refused | Answer::Unsupported => {
                    // A refusal is remembered as "not supported"; the next width
                    // is a new question.
                    self.targets[t].unsupported.retain(|&c| c != Cmd::STANDARD_ROW);
                }
                _ => return Ok(i > 0),
            }
        }
        Err(DeviceError::Unsupported(format!(
            "Razer {} refused Candela's frame rows (03 0B), so it can't be lit live; Candela leaves it alone",
            model.name
        )))
    }

    /// Battery level and charging (section 10); `true` when the level came back.
    fn read_battery(&mut self, t: usize) -> DeviceResult<bool> {
        let Some(tid) = self.targets[t].model.battery_tid else {
            return Ok(false);
        };
        let Answer::Done(level) = self.ask(t, protocol::battery(tid))? else {
            return Ok(false);
        };
        let charging = match self.ask(t, protocol::charging(tid))? {
            Answer::Done(r) => protocol::charging_of(&r),
            _ => self.targets[t].battery.is_some_and(|b| b.charging),
        };
        let now = self.clock.now();
        let tg = &mut self.targets[t];
        tg.battery = Some(Battery {
            percent: protocol::battery_percent(&level),
            charging,
        });
        tg.battery_at = Some(now);
        Ok(true)
    }

    /// The ARGB controller's channel sizes, read and never written (section 7).
    fn read_channels(&mut self, t: usize) -> DeviceResult<()> {
        let Answer::Done(r) = self.ask(t, protocol::argb_sizes())? else {
            return Err(DeviceError::Protocol(
                "it didn't report its channel sizes (0F 88)".into(),
            ));
        };
        let sizes = protocol::argb_sizes_of(&r);
        if sizes.iter().all(|&n| n == 0) {
            return Err(DeviceError::Unsupported(
                "no LEDs are set up on any of its channels; set the channel sizes in Razer Synapse (Candela \
                 never changes them)"
                    .into(),
            ));
        }
        self.targets[t].channels = sizes;
        Ok(())
    }

    /// Reads the paired devices (section 7) and adds each one section 2 lists as a
    /// target reached through this handle with its own transaction id.
    fn add_paired(&mut self, notes: &mut Vec<String>) -> DeviceResult<()> {
        let tid = self.targets[0].tid;
        let Answer::Done(r) = self.ask(0, protocol::paired(tid))? else {
            return Ok(());
        };
        for slot in protocol::paired_devices(&r) {
            let Some(model) = models::find(slot.pid) else {
                notes.push(format!(
                    "A device paired with it (1532:{:04x}) isn't one Candela knows; it is left alone.",
                    slot.pid
                ));
                continue;
            };
            // Its own entry (section 10), the same product under its other id, a
            // device listed twice, and the products that are never paired: the
            // ARGB controller and the two accessories that take the device mode.
            let known = self
                .targets
                .iter()
                .any(|t| t.model.pid == model.pid || t.model.name == model.name);
            if known || model.is_argb() || model.device_mode {
                continue;
            }
            self.targets.push(Target::new(model, slot.pid, true, true));
            let t = self.targets.len() - 1;
            match self.discover(t) {
                Ok(()) => notes.push(format!(
                    "Razer {} is paired with it; Candela lights it through it, as zones of this device.",
                    model.name
                )),
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(e) => {
                    self.targets.pop();
                    notes.push(format!("Razer {} is paired with it but left alone: {e}", model.name));
                }
            }
        }
        Ok(())
    }

    /// Lays the targets' zones end to end.
    fn place_zones(&mut self) {
        let mut zones = Vec::new();
        let mut first = 0;
        for tg in &mut self.targets {
            tg.first_led = first;
            first += tg.map.led_count();
            for z in &tg.map.zones {
                let mut z = z.clone();
                if tg.paired {
                    z.name = format!("{}: {}", tg.model.name, z.name);
                }
                zones.push(z);
            }
        }
        self.zones = zones;
    }

    /// Section 7, "Start", for target `t`: active profile, saved effects and
    /// brightness, device mode, brightness to full.
    fn take_over(&mut self, t: usize) -> DeviceResult<()> {
        let tg = &mut self.targets[t];
        // The mode it had before Candela: read again after its sleep, it could be
        // Candela's driver mode.
        tg.saved = Saved { mode: tg.saved.mode, ..Saved::default() };
        tg.taken = true;
        let model = tg.model;
        let tid = tg.tid;
        // The standard set has no effect reads (section 7): its last frame stays at
        // stop. Only the brightness of the laptops, the Core and the Mug Holder is
        // read (razer-2.md 7.1, 7.2).
        if model.set == Set::PerLed {
            self.take_leds(t)?;
        } else if model.frames_only {
            // Lighting frames and nothing else: what it showed stays unread, and
            // Candela's last frame stays at stop.
        } else if model.set.is_standard() {
            self.read_standard_brightness(t)?;
        } else if !self.read_saved_lighting(t, tid)? {
            return Ok(());
        }
        if !self.awake(t) {
            return Ok(());
        }
        // Only the products whose USB ids section 7 names: a device rule that
        // opens another product as one of them doesn't get it (section 11: the
        // Tartarus Pro restarts).
        if model.device_mode && self.targets[t].permits.device_mode() {
            self.driver_mode(t)?;
        }
        // Full brightness, unsaved, so Candela's colours aren't dimmed; only where
        // the old value was read, so it can go back (section 7, step 4).
        let max = model.brightness_max;
        let raise: Vec<u8> = self.targets[t]
            .saved
            .lights
            .iter()
            .filter(|l| l.brightness.is_some_and(|b| b != max))
            .map(|l| l.led)
            .collect();
        for led in raise {
            self.ask(t, protocol::set_brightness(tid, led, max))?;
        }
        if let Some((led, old)) = self.targets[t].saved.standard
            && old != max
        {
            self.ask(t, protocol::set_standard_brightness(tid, led, max))?;
        }
        Ok(())
    }

    /// The extended set's saved effects and brightness (section 7, "Start", steps
    /// 1 and 2). `false`: the device fell asleep while being read, and is read
    /// again when it wakes.
    fn read_saved_lighting(&mut self, t: usize, tid: u8) -> DeviceResult<bool> {
        let model = self.targets[t].model;
        let mut profile = protocol::FIRST_PROFILE;
        if model.active_profile
            && let Answer::Done(r) = self.ask(t, protocol::active_profile())?
        {
            profile = protocol::active_profile_of(&r).unwrap_or(protocol::FIRST_PROFILE);
        }
        let leds = self.targets[t]
            .regions
            .clone()
            .unwrap_or_else(|| vec![model.led_id]);
        for led in leds {
            let effect = match self.ask(t, protocol::saved_effect(tid, profile, led))? {
                Answer::Done(r) => protocol::saved_effect_of(&r, profile, led),
                _ => None,
            };
            let brightness = match self.ask(t, protocol::brightness(tid, profile, led))? {
                Answer::Done(r) => Some(protocol::brightness_of(&r)),
                _ => None,
            };
            if !self.awake(t) {
                // It fell asleep while being read: it is read again when it wakes.
                let tg = &mut self.targets[t];
                tg.taken = false;
                tg.saved = Saved { mode: tg.saved.mode, ..Saved::default() };
                return Ok(false);
            }
            self.targets[t].saved.lights.push(SavedLight {
                led,
                effect,
                brightness,
            });
        }
        Ok(true)
    }

    /// The standard set's brightness, where the product's USB id allows it: a
    /// laptop's with `0E 84`, or `03 83` if that is "not supported"; the Core's and
    /// the Mug Holder's with `03 83` and transaction id 0xFF (razer-2.md 6.1, 6.2).
    /// Nothing read, nothing changed.
    fn read_standard_brightness(&mut self, t: usize) -> DeviceResult<()> {
        let tg = &self.targets[t];
        let Some(led) = tg.permits.standard_brightness() else {
            return Ok(());
        };
        let laptop = tg.permits.laptop();
        let tid = if laptop { tg.tid } else { protocol::TID_FF };
        let mut value = None;
        if laptop {
            match self.ask(t, protocol::laptop_brightness(tid))? {
                Answer::Done(r) => value = Some(protocol::laptop_brightness_of(&r)),
                Answer::Unsupported => {}
                _ => return Ok(()),
            }
        }
        if value.is_none()
            && let Answer::Done(r) = self.ask(t, protocol::standard_brightness(tid))?
        {
            value = Some(protocol::standard_brightness_of(&r));
        }
        self.targets[t].saved.standard = value.map(|v| (led, v));
        Ok(())
    }

    /// The early Chroma devices (section 16.12): reads each LED's effect and colour,
    /// then sets the static mode its colours show in, once.
    fn take_leds(&mut self, t: usize) -> DeviceResult<()> {
        let tid = self.targets[t].tid;
        for &led in self.targets[t].model.leds {
            let effect = match self.ask(t, protocol::read_led_effect(tid, led))? {
                Answer::Done(r) => protocol::led_effect_of(&r, led),
                _ => None,
            };
            let colour = match self.ask(t, protocol::read_led_colour(tid, led))? {
                Answer::Done(r) => protocol::led_colour_of(&r, led),
                _ => None,
            };
            if let (Some(effect), Some(colour)) = (effect, colour) {
                self.targets[t].saved.leds.push((led, effect, colour));
            }
            self.ask(t, protocol::led_effect(tid, led, protocol::LED_STATIC))?;
        }
        Ok(())
    }

    /// The Mouse Dock Pro and the Charging Pad Chroma: reads the device mode, then
    /// sets driver mode (section 7). Both go with transaction id 0x3F as OpenRazer
    /// sends them to these two (G16), else with the device's own.
    fn driver_mode(&mut self, t: usize) -> DeviceResult<()> {
        let own = self.targets[t].tid;
        // The Mug Holder: no source gives the mode's own transaction id; its own.
        let mut tids = if self.targets[t].model.set == Set::OneRow {
            Vec::new()
        } else {
            vec![protocol::TID_3F]
        };
        if !tids.contains(&own) {
            tids.push(own);
        }
        let mut answered = None;
        for &tid in &tids {
            if let Answer::Done(r) = self.ask(t, protocol::mode(tid))? {
                let (mode, param) = protocol::device_mode(&r);
                // Only modes 00 and 03 may be sent (section 11); anything else is
                // put back as normal mode.
                let old = if param == 0x00
                    && matches!(mode, protocol::MODE_NORMAL | protocol::MODE_DRIVER)
                {
                    mode
                } else {
                    protocol::MODE_NORMAL
                };
                answered = Some((tid, old));
                break;
            }
        }
        // Unread, the mode goes back to normal, which it "normally" is (section 7).
        let (tid, old) = answered.unwrap_or((tids[0], protocol::MODE_NORMAL));
        self.targets[t].saved.mode.get_or_insert((tid, old));
        self.ask(t, protocol::set_mode(tid, protocol::MODE_DRIVER))?;
        Ok(())
    }

    /// Section 7, "Stop", for target `t`: the device mode first, then every effect
    /// and brightness read at start, with storage byte 00. One that sleeps is asked
    /// once more whether it is back.
    fn hand_back(&mut self, t: usize) -> DeviceResult<()> {
        if !self.awake(t) {
            self.targets[t].asleep = Some(self.clock.now());
            if !self.wake(t)? {
                self.targets[t].taken = false;
                return Ok(());
            }
        }
        let saved = std::mem::take(&mut self.targets[t].saved);
        self.targets[t].taken = false;
        let tid = self.targets[t].tid;
        let mut requests = Vec::new();
        if let Some((mode_tid, mode)) = saved.mode {
            requests.push(protocol::set_mode(mode_tid, mode));
        }
        for l in &saved.lights {
            if let Some(e) = &l.effect {
                requests.push(protocol::put_back(tid, e));
            }
            if let Some(b) = l.brightness {
                requests.push(protocol::set_brightness(tid, l.led, b));
            }
        }
        for &(led, effect, colour) in &saved.leds {
            requests.push(protocol::led_colour(tid, led, colour));
            requests.push(protocol::led_effect(tid, led, effect));
        }
        if let Some((led, b)) = saved.standard {
            requests.push(protocol::set_standard_brightness(tid, led, b));
        }
        let mut first_err = None;
        for req in requests {
            match self.ask(t, req) {
                Ok(_) => {}
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
            if !self.awake(t) {
                break;
            }
        }
        first_err.map_or(Ok(()), Err)
    }

    /// Asks a sleeping device whether it answers again, when it is time to:
    /// its battery where it has one, else its firmware. A read it answered "not
    /// supported" isn't sent again, so it isn't the one asked. `true`: it answers.
    /// One that woke shows its own lighting (section 7), so it is taken over again.
    fn wake(&mut self, t: usize) -> DeviceResult<bool> {
        let now = self.clock.now();
        match self.targets[t].asleep {
            None => return Ok(true),
            Some(next) if now < next => return Ok(false),
            Some(_) => {}
        }
        let tg = &mut self.targets[t];
        tg.probe_after = (tg.probe_after * 2).min(PROBE_EVERY);
        let battery = tg.model.battery_tid.is_some() && !tg.unsupported.contains(&Cmd::BATTERY);
        let firmware = !tg.unsupported.contains(&Cmd::FIRMWARE);
        let tid = tg.tid;
        match (tg.tid_known, battery, firmware) {
            (true, true, _) => {
                self.read_battery(t)?;
            }
            (true, false, true) => {
                self.ask(t, protocol::firmware(tid))?;
            }
            // The transaction id isn't settled yet, or nothing else is left to ask.
            _ => self.probe_tid(t)?,
        }
        if !self.awake(t) {
            self.targets[t].asleep = Some(now + self.targets[t].probe_after);
            return Ok(false);
        }
        self.targets[t].taken = false;
        tracing::info!("Razer {}: answers again", self.targets[t].model.name);
        Ok(true)
    }

    /// Shows `colors` (its own LEDs) on target `t`: woken and taken over first where
    /// needed.
    fn frame_to(&mut self, t: usize, colors: Vec<Rgb>) -> DeviceResult<()> {
        self.targets[t].last = Some(colors.clone());
        if !self.wake(t)? {
            return Ok(());
        }
        if self.started && !self.targets[t].taken {
            self.take_over(t)?;
            if !self.awake(t) {
                return Ok(());
            }
        }
        if self.targets[t].model.is_argb() {
            return self.send_channels(t, &colors);
        }
        self.send_frame(t, &colors)
    }

    /// One frame (section 7, "Each frame"): every row in one message (25 LEDs at
    /// most), 1 ms, then the show-frame command.
    fn send_frame(&mut self, t: usize, colors: &[Rgb]) -> DeviceResult<()> {
        let tg = &self.targets[t];
        let mut rows = tg.map.rows_of(colors);
        if tg.model.white {
            // White LEDs only: equal parts, as bright as the colour's brightest
            // (section 16.4).
            for c in rows.iter_mut().flatten() {
                let level = c.r.max(c.g).max(c.b);
                *c = Rgb::new(level, level, level);
            }
        }
        let tid = tg.model.frame_tid.unwrap_or(tg.tid);
        let set = tg.model.set;
        if set == Set::PerLed {
            // Each LED's own colour, shown at once (section 16.12).
            for (&led, &c) in tg.model.leds.iter().zip(&rows[0]) {
                if !self.post(t, &protocol::led_colour(tid, led, c))? {
                    return Ok(());
                }
            }
            return Ok(());
        }
        let standard = set.is_standard();
        let width = if set == Set::OneRow {
            protocol::ONE_ROW_MAX
        } else {
            MAX_ROW_LEDS
        };
        for (r, row) in rows.iter().enumerate() {
            for (k, chunk) in row.chunks(width).enumerate() {
                let first = (k * width) as u8;
                let req = match set {
                    Set::Standard => protocol::standard_row(tid, r as u8, first, chunk),
                    Set::OneRow => protocol::one_row(tid, first, chunk),
                    Set::Extended | Set::PerLed => {
                        protocol::frame_row(tid, r as u8, first, chunk)
                    }
                };
                if !self.post(t, &req)? {
                    return Ok(());
                }
            }
        }
        pause(self.port.timing.before_show);
        let show = if standard {
            protocol::standard_show(tid)
        } else {
            protocol::show_frame(tid)
        };
        self.post(t, &show).map(drop)
    }

    /// The ARGB controller's frame: one colour report per channel that has LEDs.
    fn send_channels(&mut self, t: usize, colors: &[Rgb]) -> DeviceResult<()> {
        let rows = self.targets[t].map.rows_of(colors);
        let sizes = self.targets[t].channels;
        let Some(port) = self.colours.as_mut() else {
            return Err(DeviceError::Protocol(
                "the colour interface isn't open".into(),
            ));
        };
        for (ch, &n) in sizes.iter().enumerate().filter(|(_, n)| **n > 0) {
            port.send_colours(&protocol::argb_frame(ch as u8, &rows[ch][..n as usize]))?;
        }
        Ok(())
    }

    /// Reads the battery of every target that has one and is due (once a minute).
    fn poll_battery(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        for t in 0..self.targets.len() {
            let tg = &self.targets[t];
            let due = tg.model.battery_tid.is_some()
                && tg.asleep.is_none()
                && tg
                    .battery_at
                    .is_none_or(|at| now.saturating_duration_since(at) >= BATTERY_EVERY);
            if due {
                // Also when the read fails, so a failing read isn't tried every frame.
                self.targets[t].battery_at = Some(now);
                self.read_battery(t)?;
            }
        }
        Ok(())
    }

    /// The frame rate the slowest path allows: 30 a second on a cable, 15 behind a
    /// receiver, fewer when the waits for replies add up (section 8).
    fn max_fps(&self) -> f32 {
        let mut cap = f32::MAX;
        let mut seconds = 0.0f32;
        for tg in &self.targets {
            if tg.model.is_argb() {
                cap = cap.min(FPS_ARGB);
                continue;
            }
            let messages = tg.map.messages() as f32;
            if tg.wireless {
                cap = cap.min(FPS_WIRELESS);
                // The wait before the first read, one more read, the gap.
                seconds += messages * (tg.model.wait_us as f32 / 1e6 + 0.003);
            } else {
                cap = cap.min(FPS_CABLED);
                seconds += messages * 0.0015;
            }
        }
        let by_time = if seconds > 0.0 { 1.0 / seconds } else { cap };
        cap.min(by_time).floor().max(1.0)
    }
}

fn device_kind(kind: Kind) -> DeviceKind {
    match kind {
        Kind::Keyboard => DeviceKind::Keyboard,
        Kind::Mouse => DeviceKind::Mouse,
        Kind::Mousemat => DeviceKind::Mousepad,
        Kind::Controller => DeviceKind::Controller,
        Kind::Laptop => DeviceKind::Keyboard,
        Kind::Headset => DeviceKind::Headset,
        Kind::Monitor => DeviceKind::Display,
        Kind::Strip => DeviceKind::LedStrip,
        Kind::Stand | Kind::Dock | Kind::ChargingPad | Kind::Speaker | Kind::Accessory => {
            DeviceKind::Other
        }
    }
}

impl<I: HidIo> Device for Razer<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let wireless = self.targets.iter().any(|t| t.wireless);
        let model = self.targets[0].model;
        let note = match (model.set.is_standard(), model.kind) {
            (false, _) if model.frames_only => NOTE_STANDARD,
            (false, _) => NOTE_EXTENDED,
            (true, Kind::Laptop) => NOTE_LAPTOP,
            (true, _) if model.standard_brightness.is_some() => NOTE_ACCESSORY,
            (true, _) => NOTE_STANDARD,
        };
        let every = if self.targets.iter().any(|t| t.model.keep_awake) {
            KEEP_AWAKE
        } else if wireless {
            REPEAT_WIRELESS
        } else {
            REPEAT_CABLED
        };
        let mut caps = Capabilities::live(self.max_fps())
            .with_keepalive(every)
            .with_note(note);
        if wireless {
            caps = caps.with_note(NOTE_WIRELESS);
        }
        let paired: Vec<String> = self
            .targets
            .iter()
            .filter(|t| t.paired)
            .map(|t| format!("Razer {}", t.model.name))
            .collect();
        if matches!(model.pid, models::MOUSE_DOCK_PRO | models::MOUSE_DOCK_V2_PRO) {
            caps = caps.with_note(NOTE_BATTERY_LIGHT);
        }
        if !paired.is_empty() {
            caps = caps.with_note(format!(
                "Also lights {}, paired with it, through it.",
                paired.join(" and ")
            ));
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        for t in 0..self.targets.len() {
            self.targets[t].taken = false;
            // A sleeping device is taken over when it wakes.
            if self.awake(t) {
                self.take_over(t)?;
            }
        }
        if self.targets[0].model.is_argb() {
            // Sent once at start, not saved; nobody reads its reply (section 7).
            let route = self.targets[0].route();
            self.port
                .post(&protocol::show_frame(protocol::TID_3F), route)?;
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.total_leds() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.total_leds()
            )));
        }
        for t in 0..self.targets.len() {
            let tg = &self.targets[t];
            let own = colors[tg.first_led..tg.first_led + tg.map.led_count()].to_vec();
            self.frame_to(t, own)?;
        }
        self.poll_battery()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        for t in 0..self.targets.len() {
            // The Blade 14's keep-alive (razer-2.md 7.1), where its USB id allows it.
            let tg = &self.targets[t];
            if tg.model.keep_awake && tg.permits.mode_read() && tg.taken {
                let tid = tg.tid;
                self.ask(t, protocol::mode(tid))?;
            }
            if let Some(last) = self.targets[t].last.clone() {
                self.frame_to(t, last)?;
            }
        }
        self.poll_battery()
    }

    /// A whole frame, every reply awaited, costs a wireless device battery; it keeps
    /// the last one by itself (section 7).
    fn resend(&self) -> Resend {
        if self.targets.iter().any(|t| t.wireless) {
            Resend::SLOW
        } else {
            Resend::DEFAULT
        }
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        for t in 0..self.targets.len() {
            if self.awake(t) {
                self.read_battery(t)?;
            }
        }
        Ok(())
    }

    /// The emptiest battery of the devices that answer now; none while they sleep or
    /// are off, so an old level isn't shown or warned about as today's.
    fn battery(&self) -> Option<Battery> {
        self.targets.iter().filter(|t| t.asleep.is_none()).filter_map(|t| t.battery).min_by_key(|b| b.percent)
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        let mut first_err = None;
        for t in 0..self.targets.len() {
            if !self.targets[t].taken {
                continue;
            }
            match self.hand_back(t) {
                Ok(()) => {}
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        first_err.map_or(Ok(()), Err)
    }
}

/// Opens one matched HID interface; for the ARGB controller also its colour
/// interface (section 7: "give up if either is missing").
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    // The entry's id decides the model: a device rule opens a new id as the
    // device it names.
    let pid = entry.pid.unwrap_or(info.product_id());
    if let Some(headset) = kraken::find(pid) {
        return kraken::open(api, info, headset);
    }
    if pid == seiren::PID {
        return seiren::open(api, info);
    }
    let Some(model) = models::find(pid) else {
        return (
            Err(format!("no Razer product with id 1532:{pid:04x}")),
            Vec::new(),
        );
    };
    let io = match hid_util::open_device(api, info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    let colours = if model.is_argb() {
        match colour_interface(api, info) {
            Ok(io) => Some(Port::new(io, Guard::named(MUTEX, "Razer"), Timing::REAL)),
            Err(e) => return (Err(e), Vec::new()),
        }
    } else {
        None
    };
    let meta = Meta::of(info);
    let port = Port::new(io, Guard::named(MUTEX, "Razer"), Timing::REAL);
    match Razer::connect(port, colours, model, meta, Clock::default()) {
        Ok((device, notes)) => (Ok(with_parts(device)), notes),
        Err(e) => (Err(e.to_string()), Vec::new()),
    }
}

/// The ARGB controller with the shared parts setup on its channels (see
/// [`candela_core::with_parts`]): their sizes are the controller's, read at open
/// and never written, so parts go on a channel up to its size and the LEDs left
/// over stay a plain run. Other devices as they are.
fn with_parts<I: HidIo + 'static>(device: Razer<I>) -> Box<dyn Device> {
    if device.colours.is_none() {
        return Box::new(device);
    }
    let fixed = (0..device.zones.len()).collect();
    WithParts::wrap(Box::new(device), Ports::default().with_fixed(fixed))
}

/// The ARGB controller's interface 1 on the same USB device as `info`.
fn colour_interface(api: &HidApi, info: &hidapi::DeviceInfo) -> Result<hid_util::HidHandle, String> {
    let key = hid_util::physical_key(info);
    api.device_list()
        .find(|i| {
            i.vendor_id() == info.vendor_id()
                && i.product_id() == info.product_id()
                && i.interface_number() == COLOUR_INTERFACE
                && hid_util::physical_key(i) == key
        })
        .ok_or_else(|| "its colour interface (USB interface 1) is missing".to_string())
        .and_then(|i| hid_util::open_device(api, i))
}
