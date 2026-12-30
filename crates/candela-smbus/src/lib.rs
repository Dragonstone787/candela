//! Native SMBus/I²C lighting drivers, so Candela does not need OpenRGB running.
//!
//! Several kinds of devices are supported, all **experimental** until tested on real
//! hardware:
//!
//! - ASUS GeForce RTX 30 to 50 and Radeon RX 6000/7000/9000 cards with an ENE lighting
//!   controller ([`ene`]), among them the ROG Astral RTX 5090 and the TUF Gaming
//!   RX 7900 XTX, through the card's I²C port: NVAPI ([`nvapi`]) or AMD's ADL
//!   ([`adl`]) on Windows, `/dev/i2c-N` on Linux ([`linux`]; Radeon cards need
//!   Linux 6.15 or newer, which gives amdgpu's OEM I²C bus a device).
//! - Gigabyte and AORUS GeForce GTX 10 to RTX 50 and Radeon RX 6000 to 9000 cards
//!   ([`gigabyte_gpu`]), among them the RTX 3090 Gaming OC, through the same port.
//! - EVGA GeForce GTX 10 to RTX 30 cards ([`evga_gpu`]), through the same port.
//! - Galax and KFA2 GeForce RTX 20 to 50 cards ([`galax_gpu`]), likewise.
//! - Palit and Gainward GeForce GTX 10 to RTX 50 cards, and PNY RTX 20 and 30 cards
//!   with the same controller ([`palit_gpu`]), likewise.
//! - Sapphire's Nitro+ Radeon RX 400, RX 500 and Vega cards ([`sapphire_gpu`]),
//!   likewise; its newer cards are only named.
//! - ASRock Radeon RX 7900 and RX 9000 cards and the Arc B580 Steel Legend
//!   ([`asrock_gpu`]), on Linux only.
//! - PNY GeForce RTX 40 XLR8 and RTX 50 ARGB Epic-X cards ([`pny_gpu`]), MSI
//!   GeForce GTX 10 to RTX 50 and Radeon RX 5000 to RX 7000 cards ([`msi_gpu`]) and
//!   Colorful GeForce RTX 30 to 50 cards ([`colorful_gpu`]), through the same port.
//! - Zotac GeForce RTX 20 to 50 cards ([`zotac_gpu`]) and PowerColor's Red Devil
//!   Radeon RX 5000 to 9000 cards ([`powercolor_gpu`]), through the same port. They
//!   keep every change, so they only get lighting that stands still, or one of their
//!   own effects.
//! - Older ASUS cards, GeForce GTX 10 to RTX 20 and Radeon RX 400 to
//!   RX 5700 ([`asus_aura_gpu`]), through the same port.
//! - Corsair DDR5 sticks such as the Dominator Titanium ([`corsair_dram`]) on the
//!   AMD chipset SMBus: PawnIO on Windows ([`pawnio`]), `/dev/i2c-N` on Linux.
//! - NVIDIA cards whose driver lists lighting zones, such as the Founders Edition
//!   cards ([`nvidia_illumination`]): no bus of Candela's, but NVIDIA's own driver
//!   through NVAPI's illumination zones (`nvapi64.dll` on Windows,
//!   `libnvidia-api.so.1` on Linux). Cards the drivers above light are left to
//!   them.
//! - Other makers' RGB memory sticks on the same bus ([`dram_lighting`]): ENE-chip
//!   sticks (G.Skill Trident Z5 RGB, Z5 Neo RGB and Trident Z RGB, T-Force Delta
//!   RGB, GeIL Super Luce RGB), T-Force Xtreem ARGB and Corsair's
//!   DDR4 sticks (Vengeance RGB PRO, PRO SL, RS, Dominator Platinum), Kingston FURY
//!   (still colours only) and HyperX sticks. A module the user installs, with a
//!   switch per family that stays off until the user turns it on.
//!
//! The daemon calls [`detect`] next to the HID detection. It returns the devices
//! plus notes for the user (PawnIO missing, administrator rights needed, unknown
//! controller versions, ...).
//!
//! The PawnIO loader in [`pawnio`] (loading `PawnIOLib.dll` and a module blob,
//! running the module's functions) is not tied to the SMBus: candela-sensors
//! uses it, together with [`sysmutex`], to read CPU temperatures through other
//! PawnIO modules.
//!
//! Three read-only readers for the sensors and the GPU page live here too, next to
//! the NVAPI and PawnIO code they share: [`asus_power`] (ASUS Power Detector+, the per-pin
//! currents of ROG Astral cards, on the ENE controller's port, sharing its lock
//! from [`ports`]), [`nvapi_monitor`] (NVIDIA's hot spot, memory junction
//! temperature, boost clock and core voltage on Windows) and [`nvidia_temps`] (the
//! hot spot and the memory temperatures NVAPI doesn't give, through PawnIO).
//!
//! # Safety rules
//!
//! - Every bus is wrapped in a [`bus::SharedBus`] that only forwards transactions
//!   to the addresses its driver needs (0x67 on ASUS graphics cards, the card's own
//!   listed address or two on the other makers', 0x18..=0x1F on the chipset SMBus for
//!   Corsair sticks, and for the other sticks only the addresses of
//!   [`dram_lighting::addresses`], each stick's handle narrowed to its own) and
//!   gives each transaction a deadline.
//! - Detection runs exactly the identification reads OpenRGB runs, at the
//!   addresses it uses (a subset for RAM: the DDR4 range is not probed), and
//!   nothing is written before a device is identified, but the question some
//!   makers' controllers answer with their identity. No quick-write probes.
//! - No save command is ever sent to a device: the ENE apply register only ever gets
//!   0x01 (0xAA would save to flash), another maker's card only ever gets its
//!   identity question, the static mode, colours and some of its own effects, the
//!   Corsair commit register 0x82 is never written, and NVIDIA's lighting zones only
//!   ever get their active values, never the stored defaults. A card that keeps every
//!   change by itself, or may, is only told what is new, and seldom
//!   ([`candela_core::OutputMode::Still`]).
//! - [`dram_lighting`] checks every request against its allow-list right before
//!   it goes out: it never writes to an SPD, a DDR5 hub, a PMIC, a thermal sensor,
//!   a Kingston or HyperX chip or anything at 0x78 and above, finds the makers in
//!   the firmware's memory table (or Linux's SPD files) instead of reading SPDs
//!   over the bus, and probes nothing for a maker they don't name.
//! - On Windows every chipset SMBus transaction holds the global SMBus mutex
//!   ([`sysmutex`]), which PawnIO's SMBus modules ask their programs to hold, and
//!   OpenRGB does.
//!
//! # References and licences
//!
//! Protocols were learned by reading OpenRGB (GPL-2.0-or-later: ENE SMBus and
//! Corsair DRAM controllers and detectors, the NVAPI, PawnIO and Linux bus
//! backends) and OpenLinkHub (GPL-3.0-or-later: the memory driver), with
//! SignalRGB's plugins as a cross-check. No code or comments were copied; this
//! crate is an independent implementation of the documented behaviour, written
//! for Candela. [`dram_lighting`] was built in Candela's clean-room process, from
//! the written description in `docs/protocols/dram-lighting.md` alone, without
//! reading those projects' code (its sources are listed there and in
//! THIRD-PARTY-NOTICES.md), and so were the graphics card drivers other than
//! [`ene`] and [`nvidia_illumination`], from `docs/protocols/gpu-lighting.md`.
//!
//! Used from projects whose licences were checked:
//!
//! - AMD's ADL SDK (MIT, github.com/GPUOpen-LibrariesAndSDKs/display-library): the
//!   `ADLI2C`, `AdapterInfo` and `ADLPMLogDataOutput` layouts, the I²C line and
//!   action constants, the PMLog sensor indices and the ADL2 function signatures. `atiadlxx.dll` comes with the AMD driver and is
//!   loaded at runtime.
//! - NVIDIA NVAPI headers (MIT, github.com/NVIDIA/nvapi): the interface ids of
//!   `NvAPI_Initialize`, `NvAPI_Unload`, `NvAPI_EnumPhysicalGPUs`,
//!   `NvAPI_GPU_GetPCIIdentifiers`, `NvAPI_GPU_GetBusId` and
//!   `NvAPI_GPU_GetBusSlotId`, the `NV_I2C_INFO_V3` layout, the
//!   `NVAPI_I2C_SPEED_*` values and status codes. `NvAPI_I2CReadEx/WriteEx` are not
//!   in NVIDIA's headers; their ids are the ones OpenRGB uses. For
//!   [`nvidia_illumination`]: the `NV_GPU_CLIENT_ILLUM_*` structures and values and
//!   the ids of `NvAPI_GPU_ClientIllumZonesGetInfo`, `...ZonesGetControl`,
//!   `...ZonesSetControl`, `NvAPI_GPU_ClientIllumDevicesGetInfo` and
//!   `NvAPI_GPU_GetFullName`.
//! - nvidia_FE_lighting (MIT, github.com/intel00000/nvidia_FE_lighting): ported
//!   into [`nvidia_illumination`] and the Linux loader of [`nvapi::library`]; see
//!   their docs.
//! - PawnIO (driver GPL-2.0 with an exception for programs using its IOCTL
//!   interface; `PawnIOLib` LGPL-2.1): only the exported function names and
//!   signatures of `PawnIOLib.dll`, which is loaded at runtime from the PawnIO
//!   installation and never shipped or linked.
//! - PawnIO.Modules (LGPL-2.1-or-later): the `SmbusPIIX4` module's function names
//!   and input/output layouts. The signed module blob is read from a file at
//!   runtime, not embedded.

pub use bus::pause_memory_bus;

/// The note for a board whose memory sticks sit on Intel's SMBus, which Candela can't
/// use yet: it lights memory only over AMD's.
pub const INTEL_MEMORY_BUS: &str = "this board has Intel's memory bus, which Candela can't use yet: \
                                    RAM lighting works only on boards with an AMD processor";

/// Whether this PC's processor is Intel's (CPUID's vendor), so its memory sticks sit on
/// Intel's SMBus.
pub fn intel_processor() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: every x86-64 processor has CPUID, which only reads. (Newer
        // toolchains declare the intrinsic safe, hence the allow.)
        #[allow(unused_unsafe)]
        let r = unsafe { std::arch::x86_64::__cpuid(0) };
        let vendor: Vec<u8> = [r.ebx, r.edx, r.ecx].iter().flat_map(|v| v.to_le_bytes()).collect();
        vendor == b"GenuineIntel"
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

pub mod adl;
pub mod asrock_gpu;
pub mod asus_aura_gpu;
pub mod asus_power;
pub mod bus;
pub mod card_bus;
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
mod card_light;
pub mod colorful_gpu;
pub mod conflicts;
pub mod corsair_dram;
pub mod dram_lighting;
pub mod ene;
pub mod evga_gpu;
pub mod galax_gpu;
pub mod gigabyte_gpu;
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
mod gpu_cards;
pub mod linux;
pub mod mock;
pub mod msi_gpu;
pub mod nvapi;
pub mod nvapi_monitor;
pub mod nvidia_illumination;
pub mod nvidia_temps;
pub mod palit_gpu;
pub mod pawnio;
pub mod pci;
pub mod pny_gpu;
pub mod powercolor_gpu;
pub mod ports;
pub mod sapphire_gpu;
pub mod sysmutex;
pub mod zotac_gpu;

use candela_core::Device;
use gpu_cards::GpuDrivers;
#[cfg(windows)]
use gpu_cards::KnownCard;
pub use gpu_cards::{GpuDriver, ListedCard};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use pawnio::SleepMode;

/// User settings for these drivers, meant to live in the daemon's configuration.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmbusSettings {
    /// Folder holding PawnIO's `SmbusPIIX4.bin`. Default: the folder of the
    /// running executable.
    pub pawnio_module_dir: Option<PathBuf>,
    /// How the PawnIO module waits for the bus (Windows).
    pub sleep_mode: SleepMode,
    /// ENE controller versions to drive like the known AUMA0-E6K5-1113 family. Empty
    /// by default: unknown versions are refused, and the note names the version.
    pub trusted_ene_versions: Vec<String>,
    /// The memory-stick families of [`dram_lighting`], each off until the user
    /// turns it on.
    pub dram_lighting: dram_lighting::DramSettings,
}

/// Detection settings.
#[derive(Clone, Debug, Default)]
pub struct DetectOptions {
    /// These drivers are untested on real hardware: nothing is probed unless set.
    pub experimental: bool,
    /// Driver names to skip: [`ene::DRIVER`] (`"asus_ene_gpu"`),
    /// [`asus_aura_gpu::DRIVER`] (`"asus_aura_gpu"`),
    /// [`gigabyte_gpu::DRIVER`] (`"gigabyte_gpu"`),
    /// [`evga_gpu::DRIVER`] (`"evga_gpu"`),
    /// [`galax_gpu::DRIVER`] (`"galax_gpu"`),
    /// [`palit_gpu::DRIVER`] (`"palit_gpu"`),
    /// [`asrock_gpu::DRIVER`] (`"asrock_gpu"`),
    /// [`pny_gpu::DRIVER`] (`"pny_gpu"`),
    /// [`msi_gpu::DRIVER`] (`"msi_gpu"`),
    /// [`colorful_gpu::DRIVER`] (`"colorful_gpu"`),
    /// [`zotac_gpu::DRIVER`] (`"zotac_gpu"`),
    /// [`powercolor_gpu::DRIVER`] (`"powercolor_gpu"`),
    /// [`sapphire_gpu::DRIVER`] (`"sapphire_gpu"`),
    /// [`nvidia_illumination::DRIVER`] (`"nvidia_illumination"`),
    /// [`corsair_dram::DRIVER`] (`"corsair_dram"`) and/or [`dram_lighting::DRIVER`]
    /// (`"dram_lighting"`).
    pub disabled_drivers: Vec<String>,
    pub settings: SmbusSettings,
    /// Ids of the devices the caller runs already, or keeps turned off
    /// (`asus_ene_gpu:pci-03:00.0`, `corsair_dram:piix4-0`): their buses are left
    /// alone, not even probed, so looking for what is missing never disturbs them.
    /// The memory SMBus is one bus for both memory drivers: any of their devices
    /// on it (`dram_lighting:piix4-0:58`) leaves it alone. An NVIDIA card's
    /// lighting zones (`nvidia_illumination:pci-01:00.0`) are left alone the same
    /// way.
    pub skip: Vec<String>,
    /// The firmware's memory table (raw SMBIOS as Windows'
    /// `GetSystemFirmwareTable('RSMB')` gives it), which [`dram_lighting`] needs to
    /// know the sticks' makers, and [`corsair_dram`] to know how many Corsair
    /// sticks should answer. On Linux the kernel's copy is read when this is
    /// `None`.
    pub memory_table: Option<Vec<u8>>,
    /// Only the memory bus: graphics cards and NVIDIA's lighting zones aren't
    /// looked for (a quiet look again for memory sticks that didn't answer).
    pub only_ram: bool,
    /// When not empty, only the buses of these devices are looked at (by id, as in
    /// `skip`): devices whose bus was lost, opened afresh on their own. Every other
    /// bus is left alone, not even probed. A memory device's id stands for the
    /// whole memory bus.
    pub only: Vec<String>,
    /// A device that was lost or in trouble is opened afresh: what this process
    /// shares between opens is renewed too, as a restart of the service would. A
    /// Radeon card gets a new ADL context ([`adl::win::Api::renewed`]; holders of
    /// the old one, the sensors, keep theirs until they let go), and a graphics
    /// card's I²C port whose lock a stalled call still holds gets a new lock
    /// ([`ports::unstick`]). NVAPI needs nothing more: every look loads it again
    /// (`NvAPI_Initialize`) and lists the cards anew, which is what NVIDIA's
    /// headers ask for after `NVAPI_HANDLE_INVALIDATED` (see [`nvapi`]).
    pub fresh: bool,
}

impl DetectOptions {
    fn enabled(&self, driver: &str) -> bool {
        !self.disabled_drivers.iter().any(|d| d == driver)
    }

    /// Whether the device `driver` opens on the bus `key` is one to leave alone.
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    pub(crate) fn skips(&self, driver: &str, key: &str) -> bool {
        let named = |ids: &[String]| {
            ids.iter()
                .any(|id| id.strip_prefix(driver).and_then(|rest| rest.strip_prefix(':')) == Some(key))
        };
        named(&self.skip) || (!self.only.is_empty() && !named(&self.only))
    }

    /// Whether the memory bus `key` is one to leave alone: a device of either
    /// memory driver is on it ([`corsair_dram`]'s one for all its sticks,
    /// `corsair_dram:piix4-0`, or one of [`dram_lighting`]'s, one for each stick,
    /// `dram_lighting:piix4-0:58`).
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    pub(crate) fn skips_ram(&self, key: &str) -> bool {
        let on_bus = |ids: &[String]| {
            ids.iter().any(|id| {
                [corsair_dram::DRIVER, dram_lighting::DRIVER].iter().any(|driver| {
                    id.strip_prefix(driver)
                        .and_then(|rest| rest.strip_prefix(':'))
                        .and_then(|rest| rest.strip_prefix(key))
                        .is_some_and(|stick| stick.is_empty() || stick.starts_with(':'))
                })
            })
        };
        on_bus(&self.skip) || (!self.only.is_empty() && !on_bus(&self.only))
    }
}

/// The key of the chipset SMBus port the RAM sticks are on: the Corsair RAM
/// device's id is `corsair_dram:piix4-0`, the other sticks'
/// `dram_lighting:piix4-0:<address>`.
pub const RAM_BUS: &str = "piix4-0";

/// A GPU Candela has no entry for. A card of a maker whose cards Candela lights gets a note; the graphics built
/// into the processor (whose subsystem ids are the mainboard's, so on an ASUS
/// board they look like an ASUS card) carry no lighting and are only logged, once
/// per run. Only a maker whose driver is on (`on`) gets a note.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub(crate) fn unlisted_gpu(ids: &pci::PciIds, on: GpuDrivers, notes: &mut Vec<String>) {
    if pci::is_integrated_gpu(ids) {
        static SEEN: std::sync::Mutex<Vec<pci::PciIds>> = std::sync::Mutex::new(Vec::new());
        let mut seen = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !seen.contains(ids) {
            seen.push(*ids);
            tracing::info!(
                "{ids} is the processor's integrated graphics (its subsystem is the mainboard's), \
                 not a graphics card: it has no lighting to look for"
            );
        }
    } else if GpuDrivers::new(|_| true).find(ids).is_some() {
        // A driver that is off has it.
    } else if let Some(maker) = on.iter().find(|d| d.is_makers(ids)).map(GpuDriver::maker) {
        notes.push(format!(
            "{maker} graphics card {ids} is not in Candela's list of cards with a known lighting \
             controller; not probed"
        ));
    }
}

/// What [`detect`] found.
#[derive(Default)]
pub struct Detected {
    pub devices: Vec<Box<dyn Device>>,
    /// Human-readable notes for the user.
    pub notes: Vec<String>,
    /// The memory bus was looked at for Corsair sticks (it wasn't left alone).
    pub corsair_looked: bool,
    /// Fewer Corsair sticks answered than the firmware's memory table lists: the
    /// caller looks again later ([`corsair_dram::Missing::look`]).
    pub corsair_missing: Option<corsair_dram::Missing>,
}

/// The note returned when experimental drivers are off.
pub const EXPERIMENTAL_NOTE: &str = "Native graphics card and RAM lighting (ASUS, Gigabyte and other makers' cards, NVIDIA \
lighting zones, Corsair DDR5) is experimental and untested on real hardware; enable experimental \
drivers to use it.";

/// Finds the supported graphics cards and RAM sticks and opens them.
///
/// A graphics card is skipped while a program that writes to its maker's cards runs
/// ([`GpuDriver::clash`]). NVIDIA cards' lighting zones are looked for
/// after the buses, without the cards the I²C drivers know while they are on.
/// Blocking: probing the RAM addresses takes about 100 ms, more when another
/// program holds the SMBus, and each NVIDIA card's lighting is read with 30 ms
/// between calls, so call it from a worker thread.
pub fn detect(opts: &DetectOptions) -> Detected {
    let mut out = Detected::default();
    if !opts.experimental {
        out.notes.push(EXPERIMENTAL_NOTE.into());
        return out;
    }
    let on = GpuDrivers::new(|d| opts.enabled(d.id()) && !opts.only_ram);
    let ram = opts.enabled(corsair_dram::DRIVER);
    let zones = opts.enabled(nvidia_illumination::DRIVER) && !opts.only_ram;
    // Only when the user turned a family on (each is off by default).
    let dram = opts.enabled(dram_lighting::DRIVER) && opts.settings.dram_lighting.any();
    if !on.any() && !ram && !zones && !dram {
        return out;
    }
    let running = conflicts::running_processes();
    let gpu = without_clashes(on, &running, &mut out.notes);
    let clash = conflicts::find(&running, conflicts::RAM_CONFLICTS);
    if ram && !clash.is_empty() {
        out.notes.push(format!(
            "{} is running and may also drive the RAM lighting; close it to avoid flicker.",
            clash.join(", ")
        ));
    }
    if gpu.any() || ram || dram {
        platform::detect(opts, gpu, ram, dram, &mut out);
    }
    if zones {
        // The I²C drivers keep their cards while they are on, also when a program
        // they clash with runs now.
        nvidia_illumination::detect(opts, on, &mut out);
    }
    out
}

/// The graphics card drivers of `on` that no program among `running` clashes with,
/// and a note for each that one does.
fn without_clashes(on: GpuDrivers, running: &[String], notes: &mut Vec<String>) -> GpuDrivers {
    let mut open = on;
    for driver in on.iter() {
        let clash = driver.clash(running).join(", ");
        if clash.is_empty() {
            continue;
        }
        open = open.without(driver);
        if driver == GpuDriver::AsusAura && on.has(GpuDriver::Ene) {
            // The same programs, already named for ASUS's cards.
            continue;
        }
        notes.push(if driver == GpuDriver::Ene {
            format!(
                "ASUS graphics card lighting is not opened while {clash} runs: the card's controller is \
                 only safe with a single writer. Close it (Armoury Crate's LightingService can be \
                 stopped under Services) and rescan."
            )
        } else {
            format!(
                "{} graphics card lighting is not opened while {clash} runs. Close it and rescan.",
                driver.maker()
            )
        });
    }
    open
}

#[cfg(target_os = "linux")]
mod platform {
    pub(crate) use crate::linux::detect;
}

#[cfg(windows)]
mod platform {
    use crate::adl::{self, AdlBus};
    use crate::bus::SharedBus;
    use crate::nvapi;
    use crate::pci::PciAddress;
    use crate::{DetectOptions, Detected, GpuDrivers, KnownCard, corsair_dram, dram_lighting, ene, pawnio};

    pub(crate) fn detect(
        opts: &DetectOptions,
        gpu: GpuDrivers,
        corsair: bool,
        dram: bool,
        out: &mut Detected,
    ) {
        if gpu.any() {
            detect_gpus(opts, gpu, out);
        }
        if corsair || dram {
            detect_ram(opts, corsair, dram, out);
        }
    }

    /// NVIDIA cards through NVAPI, Radeon cards through ADL. A vendor's missing
    /// driver is only worth a note when neither driver is there. Without a driver
    /// that has Radeon cards ADL isn't loaded.
    fn detect_gpus(opts: &DetectOptions, on: GpuDrivers, out: &mut Detected) {
        let nvidia = detect_nvidia(opts, on, out);
        if !on.drive(ene::AMD) {
            out.notes.extend(nvidia.err());
            return;
        }
        let amd = detect_radeon(opts, on, out);
        if let (Err(a), Err(b)) = (&nvidia, &amd) {
            out.notes.push(a.clone());
            out.notes.push(b.clone());
        }
    }

    /// Starts the card's bus over `backend` and opens the card on it.
    fn open_card(
        opts: &DetectOptions,
        out: &mut Detected,
        card: KnownCard,
        backend: Box<dyn crate::bus::Bus>,
        (key, location): (String, String),
    ) {
        let opened = SharedBus::spawn(backend, &card.addresses())
            .map_err(|e| format!("{}: {e}", card.name()))
            .and_then(|bus| card.open(bus, key, location, &opts.settings));
        match opened {
            Ok(dev) => out.devices.push(dev),
            Err(note) => out.notes.push(note),
        }
    }

    /// `Err` is the note for a missing or unusable ADL.
    fn detect_radeon(opts: &DetectOptions, on: GpuDrivers, out: &mut Detected) -> Result<(), String> {
        let api = if opts.fresh { adl::win::Api::renewed() } else { adl::win::Api::shared() }
            .map_err(|e| format!("{e}: Radeon lighting unavailable"))?;
        for gpu in api.gpus()? {
            let Some(ids) = gpu.ids else { continue };
            // The Radeon in a Ryzen processor carries the motherboard's subsystem
            // ids (ASUS's on an ASUS board): it has no lighting of its own.
            if ids.vendor != ene::AMD || gpu.integrated == Some(true) {
                continue;
            }
            let Some(card) = on.find(&ids) else {
                crate::unlisted_gpu(&ids, on, &mut out.notes);
                continue;
            };
            let pci = PciAddress {
                bus: gpu.bus,
                device: gpu.device,
                function: gpu.function,
            };
            let key = format!("pci-{pci}");
            if opts.skips(card.driver().id(), &key) {
                continue;
            }
            let location = format!("ADL adapter {} (PCI {pci}), OEM I2C line", gpu.index);
            let line = adl::win::Line::new(api.clone(), gpu.index);
            let lock = format!("adl:{key}");
            if opts.fresh {
                crate::ports::unstick(&lock, crate::ports::UNSTICK_PATIENCE);
            }
            let mutex = crate::ports::shared_mutex(crate::ports::AMD_MUTEX);
            let backend = card.locked(AdlBus::new(line, location.clone()), &lock, mutex);
            open_card(opts, out, card, backend, (key, location));
        }
        Ok(())
    }

    /// `Err` is the note for a missing or unusable NVAPI.
    fn detect_nvidia(opts: &DetectOptions, on: GpuDrivers, out: &mut Detected) -> Result<(), String> {
        let api = nvapi::win::Api::shared()?;
        if !api.has_i2c() {
            return Err(nvapi::NO_I2C_NOTE.into());
        }
        let gpus = api.gpus()?;
        for gpu in gpus {
            let Some(ids) = gpu.ids else { continue };
            let Some(card) = on.find(&ids) else {
                crate::unlisted_gpu(&ids, on, &mut out.notes);
                continue;
            };
            let pci = gpu.address.map(|a: PciAddress| a.to_string());
            let key = pci.as_ref().map_or_else(|| format!("nvapi-{}", gpu.index), |p| format!("pci-{p}"));
            if opts.skips(card.driver().id(), &key) {
                continue;
            }
            let location = format!(
                "NVAPI GPU {} (PCI {}), I2C port {}",
                gpu.index,
                pci.as_deref().unwrap_or("address unknown"),
                nvapi::RGB_PORT
            );
            // Shares the port's lock with the Power Detector+ reader (crate::ports).
            let lock = crate::ports::nvapi_port_key(gpu.address, gpu.index, nvapi::RGB_PORT);
            if opts.fresh {
                crate::ports::unstick(&lock, crate::ports::UNSTICK_PATIENCE);
            }
            let port = crate::card_bus::port(&api, &gpu, location.clone(), card.nvapi_speed());
            let mutex = crate::ports::shared_mutex(crate::ports::NVIDIA_MUTEX);
            open_card(opts, out, card, card.locked(port, &lock, mutex), (key, location));
        }
        Ok(())
    }

    /// The memory SMBus: Corsair DDR5 sticks ([`corsair_dram`]) and the sticks of
    /// [`dram_lighting`], each driver through a handle for its own addresses. Left
    /// alone while a device of either is on it ([`DetectOptions::skips_ram`]).
    fn detect_ram(opts: &DetectOptions, corsair: bool, dram: bool, out: &mut Detected) {
        if opts.skips_ram(crate::RAM_BUS) {
            return;
        }
        let Some(bus) = pawnio::open_ram_bus(&opts.settings, &mut out.notes) else {
            return;
        };
        let corsair_addresses: Vec<u8> = corsair_dram::addresses().collect();
        let mut allowed = Vec::new();
        if corsair {
            allowed.extend(&corsair_addresses);
        }
        if dram {
            allowed.extend(dram_lighting::addresses());
        }
        let bus = match SharedBus::spawn_memory(Box::new(bus), &allowed) {
            Ok(bus) => bus,
            Err(e) => {
                out.notes.push(format!("RAM lighting: {e}"));
                return;
            }
        };
        if corsair {
            let corsair_bus = bus.restricted(&corsair_addresses);
            corsair_dram::detect_kit(&corsair_bus, crate::RAM_BUS, opts.memory_table.as_deref(), out);
        }
        if dram {
            let board = dram_lighting::board(opts.memory_table.as_deref(), Default::default());
            dram_lighting::detect_on(&bus, crate::RAM_BUS, &opts.settings.dram_lighting, &board, out);
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use crate::{DetectOptions, Detected, GpuDrivers};

    pub(crate) fn detect(
        _opts: &DetectOptions,
        _gpu: GpuDrivers,
        _corsair: bool,
        _dram: bool,
        out: &mut Detected,
    ) {
        out.notes.push(
            "native graphics card and RAM lighting is only available on Windows and Linux".into(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_probed_unless_experimental_drivers_are_enabled() {
        // Returns before any platform code runs: no sysfs, DLL or device access.
        let found = detect(&DetectOptions::default());
        assert!(found.devices.is_empty());
        assert_eq!(found.notes, [EXPERIMENTAL_NOTE]);
    }

    #[test]
    fn disabling_every_driver_skips_the_platform() {
        // No sysfs, DLL or library access either: NVIDIA's library isn't loaded.
        // The memory-stick families are all off by default, so that driver skips
        // the platform too.
        let opts = DetectOptions {
            experimental: true,
            disabled_drivers: vec![
                ene::DRIVER.into(),
                asus_aura_gpu::DRIVER.into(),
                gigabyte_gpu::DRIVER.into(),
                evga_gpu::DRIVER.into(),
                galax_gpu::DRIVER.into(),
                palit_gpu::DRIVER.into(),
                asrock_gpu::DRIVER.into(),
                pny_gpu::DRIVER.into(),
                msi_gpu::DRIVER.into(),
                colorful_gpu::DRIVER.into(),
                zotac_gpu::DRIVER.into(),
                powercolor_gpu::DRIVER.into(),
                sapphire_gpu::DRIVER.into(),
                corsair_dram::DRIVER.into(),
                nvidia_illumination::DRIVER.into(),
            ],
            ..Default::default()
        };
        let found = detect(&opts);
        assert!(found.devices.is_empty());
        assert!(found.notes.is_empty());
    }

    #[test]
    fn running_devices_buses_are_skipped_by_their_ids() {
        let opts = DetectOptions {
            skip: vec!["asus_ene_gpu:pci-03:00.0".into(), "corsair_dram:piix4-0".into()],
            ..Default::default()
        };
        assert!(opts.skips(ene::DRIVER, "pci-03:00.0"));
        assert!(opts.skips(corsair_dram::DRIVER, RAM_BUS));
        assert!(!opts.skips(ene::DRIVER, "pci-04:00.0"));
        assert!(!opts.skips(ene::DRIVER, "pci-03:00"));
        assert!(!opts.skips(corsair_dram::DRIVER, "pci-03:00.0"));
    }

    #[test]
    fn the_memory_bus_is_skipped_for_a_device_of_either_memory_driver() {
        let skip = |ids: &[&str]| DetectOptions {
            skip: ids.iter().map(|id| id.to_string()).collect(),
            ..Default::default()
        };
        assert!(skip(&["corsair_dram:piix4-0"]).skips_ram(RAM_BUS));
        assert!(skip(&["dram_lighting:piix4-0:58"]).skips_ram(RAM_BUS));
        assert!(!skip(&["dram_lighting:piix4-1:58"]).skips_ram(RAM_BUS));
        assert!(!skip(&["dram_lighting:piix4-01:58"]).skips_ram(RAM_BUS));
        assert!(!skip(&["asus_ene_gpu:pci-03:00.0", "nvidia_illumination:piix4-0"]).skips_ram(RAM_BUS));
        assert!(!skip(&[]).skips_ram(RAM_BUS));
    }

    #[test]
    fn only_the_buses_named_are_looked_at() {
        let only = |ids: &[&str]| DetectOptions {
            only: ids.iter().map(|id| id.to_string()).collect(),
            ..Default::default()
        };
        // A graphics card whose bus was lost: its bus only, not the memory bus,
        // not another card, not NVIDIA's lighting zones.
        let gpu = only(&["asus_ene_gpu:pci-03:00.0"]);
        assert!(!gpu.skips(ene::DRIVER, "pci-03:00.0"));
        assert!(gpu.skips(ene::DRIVER, "pci-04:00.0"));
        assert!(gpu.skips(nvidia_illumination::DRIVER, "pci-03:00.0"));
        assert!(gpu.skips_ram(RAM_BUS));
        // A memory stick's id stands for the whole memory bus, and only for it.
        let ram = only(&["dram_lighting:piix4-0:58"]);
        assert!(!ram.skips_ram(RAM_BUS));
        assert!(ram.skips(ene::DRIVER, "pci-03:00.0"));
        assert!(!only(&["corsair_dram:piix4-0"]).skips_ram(RAM_BUS));
        // Empty: everything (but what `skip` names).
        assert!(!only(&[]).skips(ene::DRIVER, "pci-03:00.0") && !only(&[]).skips_ram(RAM_BUS));
        let both = DetectOptions {
            skip: vec!["asus_ene_gpu:pci-03:00.0".into()],
            ..only(&["asus_ene_gpu:pci-03:00.0"])
        };
        assert!(both.skips(ene::DRIVER, "pci-03:00.0"), "skip wins");
    }

    #[test]
    fn integrated_graphics_get_no_note_but_an_unlisted_asus_card_does() {
        let igpu = pci::PciIds {
            vendor: ene::AMD,
            device: 0x164E,
            subsystem_vendor: ene::ASUS,
            subsystem_device: 0x8877,
        };
        let mut notes = Vec::new();
        let (ene, gigabyte) = (GpuDriver::Ene, GpuDriver::Gigabyte);
        let on = GpuDrivers::of(&[ene, gigabyte]);
        unlisted_gpu(&igpu, on, &mut notes);
        unlisted_gpu(&igpu, on, &mut notes);
        assert!(notes.is_empty(), "{notes:?}");
        let asus = pci::PciIds { device: 0x7480, ..igpu };
        unlisted_gpu(&asus, on, &mut notes);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].starts_with("ASUS graphics card 1002:7480"), "{notes:?}");
        // A Gigabyte card with an NVIDIA GPU likewise; other makers' cards, and a
        // maker's cards while its driver is off, get none.
        let unknown = pci::PciIds {
            vendor: 0x10DE,
            device: 0x2489,
            subsystem_vendor: 0x1458,
            subsystem_device: 0x405A,
        };
        unlisted_gpu(&unknown, on, &mut notes);
        assert_eq!(notes.len(), 2);
        assert!(notes[1].starts_with("Gigabyte graphics card 10DE:2489"), "{notes:?}");
        unlisted_gpu(&pci::PciIds { subsystem_vendor: 0x1462, ..unknown }, on, &mut notes);
        unlisted_gpu(&asus, on.without(ene), &mut notes);
        unlisted_gpu(&unknown, on.without(gigabyte), &mut notes);
        assert_eq!(notes.len(), 2);
        // A listed card whose own driver is off, while ASUS's other one is on.
        let aura = GpuDrivers::of(&[GpuDriver::AsusAura]);
        let listed = pci::PciIds { device: 0x744C, subsystem_device: 0x0506, ..asus };
        unlisted_gpu(&listed, aura, &mut notes);
        assert_eq!(notes.len(), 2);
        unlisted_gpu(&asus, aura, &mut notes);
        assert_eq!(notes.len(), 3);
    }

    #[test]
    fn a_makers_program_closes_only_its_own_cards() {
        let (ene, gigabyte) = (GpuDriver::Ene, GpuDriver::Gigabyte);
        let on = GpuDrivers::of(&[ene, gigabyte]);
        let look = |on: GpuDrivers, names: &[&str]| {
            let running: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            let mut notes = Vec::new();
            (without_clashes(on, &running, &mut notes), notes)
        };
        assert_eq!(look(on, &["explorer.exe", "gcc.exe"]), (on, vec![]));
        let (open, notes) = look(on, &["LightingService.exe"]);
        assert_eq!(open, GpuDrivers::of(&[gigabyte]));
        assert!(notes.len() == 1 && notes[0].starts_with("ASUS") && notes[0].contains("LightingService.exe"));
        let (open, notes) = look(on, &["GCC.exe"]);
        assert_eq!(open, GpuDrivers::of(&[ene]));
        assert!(notes.len() == 1 && notes[0].starts_with("Gigabyte graphics card") && !notes[0].contains("Armoury"));
        let (open, notes) = look(on, &["OpenRGB.exe"]);
        assert!(!open.any() && notes.len() == 2);
        // ASUS's two drivers close together, with one note.
        let asus = GpuDrivers::of(&[ene, GpuDriver::AsusAura]);
        let (open, notes) = look(asus, &["LightingService.exe"]);
        assert!(!open.any() && notes.len() == 1, "{notes:?}");
        let (open, notes) = look(asus.without(ene), &["LightingService.exe"]);
        assert!(!open.any() && notes.len() == 1, "{notes:?}");
        // A driver that is off says nothing.
        let (open, notes) = look(GpuDrivers::of(&[ene]), &["GCC.exe"]);
        assert!(open.has(ene) && notes.is_empty());
    }

    #[test]
    fn settings_deserialise_with_defaults() {
        let s: SmbusSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, SmbusSettings::default());
        assert_eq!(s.sleep_mode, SleepMode::ShortBusy);
        let s: SmbusSettings = serde_json::from_str(
            r#"{"sleep_mode":"always_sleep","trusted_ene_versions":["AUMA0-E6K5-1115"],
                "pawnio_module_dir":"C:\\Candela"}"#,
        )
        .unwrap();
        assert_eq!(s.sleep_mode, SleepMode::AlwaysSleep);
        assert_eq!(s.trusted_ene_versions, ["AUMA0-E6K5-1115"]);
        assert_eq!(s.pawnio_module_dir, Some(PathBuf::from("C:\\Candela")));
    }
}
