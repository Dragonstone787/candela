//! Hardware monitoring sources for Candela's sensor tree and sensor-bound effects.
//!
//! [`sources`] builds the sources that are enabled and available here:
//!
//! | source | platform | ids |
//! |---|---|---|
//! | hwmon (+ RAPL package power) | Linux | `hwmon/k10temp-pci-00c3/temp1`, `powercap/intel-rapl:0/power` |
//! | NVML, with NVAPI and PawnIO's NVIDIA module on Windows | Linux, Windows | `nvml/pci-1-0-0/temp`, `nvml/pci-1-0-0/vram_sensor3` |
//! | GPU counters (D3DKMT): AMD, Intel and other non-NVIDIA cards | Windows | `d3dkmt/pci-3-0-0/temp` |
//! | AMD hot spot and memory temperatures, load, power, fan %, VRAM used (ADL PMLog) | Windows | `adl/pci-3-0-0/hotspot` |
//! | system (sysinfo) | all | `system/cpu/load`, `system/mem/load` |
//! | CPU temperature through PawnIO | Windows | `pawnio/cpu/tctl`, `pawnio/cpu/tccd1` |
//! | HWiNFO shared memory | Windows | `hwinfo/f0000300-0/1000000` |
//! | LibreHardwareMonitor web server | all (`lhm_url`) | `lhm/amdcpu/0/temperature/2` |
//! | WireView Pro II | Linux, Windows | `wireview/1A2B3C4D5E6F/pin3_current` |
//! | drives: speed and free space; temperature and health on Windows | Linux, Windows | `drive/samsung_ssd_990_pro_2tb-1a2b3c4d/read`, `volume/c/used` |
//! | network adapters' speeds | Linux, Windows | `net/ens18/down` |
//! | ASUS Power Detector+ (ROG Astral cards' 12V-2x6 pins) | Linux, Windows | `asus_power/pci-1-0-0/pin3_current` |
//!
//! Ids stay the same across reboots. Sources that do device or network I/O run
//! on their own threads, so one `read()` pass over all sources only copies the
//! latest values. [`aliases`] turns raw readings into friendly signals such as
//! `cpu.temp` or `wireview.current_max`, described by [`alias_catalog`];
//! [`alias_sources`] says which readings each one comes from.

// Built everywhere so its tests run anywhere; it reads on Windows only.
#[cfg_attr(not(windows), allow(dead_code))]
mod adl;
mod aliases;
mod asus_power;
// Built everywhere so its tests run anywhere; it reads on Windows only.
#[cfg_attr(not(windows), allow(dead_code))]
mod d3dkmt;
mod drives;
mod gpu_name;
mod hwinfo;
mod lhm;
#[cfg(any(target_os = "linux", windows))]
mod net;
mod nvml;
mod pawnio_cpu;
mod poller;
#[cfg(any(target_os = "linux", windows))]
mod rate;
mod system;
mod util;
mod wireview;

#[cfg(target_os = "linux")]
mod hwmon;

pub mod superio;

#[cfg(windows)]
mod win;

#[cfg(all(test, target_os = "linux"))]
mod testutil;

pub use aliases::{GpuPin, alias_catalog, alias_sources, aliases, aliases_held, is_worked_out, primary_hwinfo_gpu, primary_windows_gpu};
pub use d3dkmt::{GRAPHICS_HANDLES_MAX, amd_card_listed, graphics_handles};
pub use drives::nvme::drive_warnings;
pub use drives::{DriveTemp, drive_temps};
pub use gpu_name::looks_integrated;
pub use nvml::{card_keys as nvml_card_keys, first_nvml_card, is_gpu_fan, nvml_card_of};
pub use wireview::wireview_faults;

/// Stops (`true`) or resumes (`false`) every access through PawnIO's kernel
/// driver: the CPU temperature source closes its PawnIO handle, which unloads its
/// module, and has no readings until resumed; so do the motherboard's source and the
/// readers of NVIDIA cards, the GPU page's too. The service sets it while an
/// auto-profile rule pauses SMBus devices. Returns the previous setting.
pub fn pause_kernel_access(paused: bool) -> bool {
    candela_smbus::nvidia_temps::pause(paused)
}

use candela_core::SensorSource;
use poller::Polled;
use serde::{Deserialize, Serialize};

fn d_true() -> bool {
    true
}

/// Which sensor sources to use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SensorConfig {
    /// Linux hwmon (CPU, motherboard, NVMe, DDR5, fan controllers...).
    #[serde(default = "d_true")]
    pub hwmon: bool,
    /// NVIDIA GPUs through NVML.
    #[serde(default = "d_true")]
    pub nvml: bool,
    /// Other graphics cards (AMD, Intel) through Windows' own GPU counters
    /// (Windows only): temperature, fan, power and clocks, as Task Manager has them;
    /// on AMD cards also the hot spot and memory temperatures through AMD's ADL.
    #[serde(default = "d_true")]
    pub gpu_counters: bool,
    /// CPU and memory load.
    #[serde(default = "d_true")]
    pub system: bool,
    /// HWiNFO shared memory (Windows only).
    #[serde(default = "d_true")]
    pub hwinfo: bool,
    /// The CPU temperature through PawnIO (Windows only): AMD Ryzen, Threadripper
    /// and EPYC, and Intel Core. Needs PawnIO and administrator rights.
    #[serde(default = "d_true")]
    pub pawnio_cpu: bool,
    /// LibreHardwareMonitor's web server, e.g. `"http://127.0.0.1:8085/data.json"`.
    #[serde(default)]
    pub lhm_url: Option<String>,
    /// Thermal Grizzly WireView Pro II over USB serial (auto-detected).
    #[serde(default = "d_true")]
    pub wireview: bool,
    /// Force the WireView serial port instead of auto-detecting it.
    #[serde(default)]
    pub wireview_port: Option<String>,
    /// ASUS Power Detector+: the 12V-2x6 pin currents of ROG Astral cards, read
    /// through the card's I²C port. The service also needs experimental drivers
    /// on for it, until it is confirmed on a real card.
    #[serde(default = "d_true")]
    pub asus_power: bool,
    /// The motherboard's Super I/O chip through PawnIO (Windows only): fan speeds,
    /// temperatures and voltages. The service also needs experimental drivers on
    /// for it, and the motherboard fans module.
    #[serde(default = "d_true")]
    pub superio: bool,
    /// The drives: how much each reads and writes, how full each volume is, and on
    /// Windows each drive's temperature and health (on Linux hwmon has the temperature).
    #[serde(default = "d_true")]
    pub drives: bool,
    /// What each network adapter receives and sends.
    #[serde(default = "d_true")]
    pub network: bool,
}

impl Default for SensorConfig {
    fn default() -> Self {
        Self {
            hwmon: true,
            nvml: true,
            gpu_counters: true,
            system: true,
            hwinfo: true,
            pawnio_cpu: true,
            lhm_url: None,
            wireview: true,
            wireview_port: None,
            asus_power: true,
            superio: true,
            drives: true,
            network: true,
        }
    }
}

/// Builds every enabled source that is available on this machine.
///
/// hwmon and NVML are left out when there is nothing to read. The HWiNFO and
/// WireView sources are created whenever they are enabled on a platform that
/// supports them, because HWiNFO may be started and a WireView plugged in (or
/// enumerated after a slow boot) later; until then they report no readings.
/// The PawnIO CPU source is created on Windows whenever it is enabled, so its
/// error can say what is missing (PawnIO, administrator rights, the module file,
/// a supported processor).
pub fn sources(cfg: &SensorConfig) -> Vec<Box<dyn SensorSource>> {
    let mut out: Vec<Box<dyn SensorSource>> = Vec::new();

    #[cfg(target_os = "linux")]
    if cfg.hwmon {
        let src = hwmon::HwmonSource::new(hwmon::SysPaths::default());
        if src.is_empty() {
            tracing::info!("hwmon: no sensor chips found");
        } else {
            out.push(Box::new(Polled::spawn(src)));
        }
    }

    if cfg.nvml
        && let Some(src) = nvml::NvmlSource::source()
    {
        out.push(Box::new(Polled::spawn(src)));
    }

    #[cfg(windows)]
    if cfg.gpu_counters
        && let Some(src) = d3dkmt::D3dkmtSource::open()
    {
        out.push(Box::new(Polled::spawn(src)));
    }

    #[cfg(windows)]
    if cfg.gpu_counters
        && let Some(src) = adl::AdlSource::source()
    {
        out.push(Box::new(Polled::spawn(src)));
    }

    if cfg.system
        && let Some(src) = system::SystemSource::new()
    {
        out.push(Box::new(src));
    }

    #[cfg(windows)]
    if cfg.pawnio_cpu {
        out.push(Box::new(Polled::spawn(pawnio_cpu::PawnIoCpuSource::new(
            pawnio_cpu::WindowsPlatform::new(),
        ))));
    }

    #[cfg(windows)]
    if cfg.superio {
        out.push(Box::new(Polled::spawn(superio::source::windows_source())));
    }

    #[cfg(windows)]
    if cfg.hwinfo {
        out.push(Box::new(hwinfo::HwinfoSource::new()));
    }

    if let Some(url) = cfg
        .lhm_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        out.push(Box::new(Polled::spawn(lhm::LhmSource::new(url))));
    }

    if cfg.asus_power
        && let Some(src) = asus_power::AsusPowerSource::source()
    {
        out.push(Box::new(Polled::spawn(src)));
    }

    #[cfg(any(target_os = "linux", windows))]
    if cfg.drives {
        out.push(Box::new(Polled::spawn(drives::Drives::new())));
    }

    #[cfg(any(target_os = "linux", windows))]
    if cfg.network {
        out.push(Box::new(Polled::spawn(net::Network::new())));
    }

    if cfg.wireview {
        let port = cfg.wireview_port.clone().filter(|p| !p.trim().is_empty());
        // Elsewhere ports cannot be found automatically.
        if cfg!(any(target_os = "linux", windows)) || port.is_some() {
            out.push(Box::new(Polled::spawn(wireview::WireViewSource::new(port))));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Instant::now() - x` panics when the PC started less than `x` ago, as it may
    /// right after a boot. Code that runs outside tests says what it means
    /// otherwise (`checked_sub`, or a time that isn't there yet): in no crate of the
    /// workspace does it subtract from the moment now.
    #[test]
    fn no_code_goes_back_from_now_before_the_pc_started() {
        fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|n| n != "tests" && n != "target") {
                        rust_files(&path, out);
                    }
                } else if path.extension().is_some_and(|e| e == "rs") && path.file_name().is_some_and(|n| n != "tests.rs") {
                    out.push(path);
                }
            }
        }
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        rust_files(&crates, &mut files);
        assert!(files.len() > 100, "{}", files.len());
        let mut found = Vec::new();
        for file in files {
            let src = std::fs::read_to_string(&file).unwrap();
            // What comes after a file's tests is tests too.
            let code = src.find("#[cfg(test)]\nmod tests").map_or(src.as_str(), |t| &src[..t]);
            if code.contains(concat!("Instant::now()", " -")) {
                found.push(file.display().to_string());
            }
        }
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn config_defaults_from_empty_json() {
        let cfg: SensorConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(cfg, SensorConfig::default());
    }

    /// What a look at each of the new sources costs, on this machine's own drives and
    /// adapters. `cargo test -p candela-sensors --release -- --ignored --nocapture costs`
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "a measurement"]
    fn costs() {
        use poller::BlockingSource;
        /// This thread's CPU time, ns.
        fn cpu() -> u64 {
            let s = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
            s.split(' ').next().unwrap().parse().unwrap()
        }
        // The load of the processor and the memory, to compare.
        if let Some(mut s) = system::SystemSource::new() {
            let t = cpu();
            for _ in 0..500 {
                let _ = s.read();
            }
            println!("{}: {} µs a look", s.name(), (cpu() - t) / 500_000);
        }
        let mut sources: [Box<dyn BlockingSource>; 2] = [Box::new(drives::Drives::new()), Box::new(net::Network::new())];
        for s in &mut sources {
            let t = cpu();
            let _ = s.poll();
            let first = cpu() - t;
            let (t, n) = (cpu(), 500);
            let mut readings = 0;
            for _ in 0..n {
                readings = s.poll().map_or(0, |r| r.len());
            }
            println!("{}: {readings} readings, first look {} µs, then {} µs each", s.name(), first / 1000, (cpu() - t) / n / 1000);
        }
    }

    /// Builds the real sources of this machine and reads them twice. Nothing is
    /// opened for writing; on the dev VM this finds hwmon (Commander Pro),
    /// NVML (if a driver is present) and the system source.
    #[test]
    fn sources_of_this_machine() {
        let cfg = SensorConfig {
            wireview: false,
            ..SensorConfig::default()
        };
        let mut srcs = sources(&cfg);
        assert!(srcs.iter().any(|s| s.name() == "system"));
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let mut all = Vec::new();
        for s in &mut srcs {
            if let Ok(r) = s.read() {
                all.extend(r);
            }
        }
        assert!(all.iter().any(|r| r.id == "system/cpu/load"));
        let names = aliases(&all);
        assert!(names.iter().any(|(n, _)| n == "cpu.load"));
    }
}
