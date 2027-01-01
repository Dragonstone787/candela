//! AMD graphics cards' readings on Windows that Windows' own GPU counters
//! ([`crate::d3dkmt`]) don't have, through the PMLog of AMD's ADL
//! (`atiadlxx.dll`, installed with the driver): the hot spot (junction) and
//! memory (VRAM) temperatures, the GPU load, the power draw in watts, the fan
//! speed in percent, the core voltage and the VRAM in use. The GPU counters
//! already give the edge temperature, the clocks and the fan's RPM, so those
//! aren't read here twice. Reads only, never an Overdrive setting.
//!
//! The ADL context is the process's shared one from `candela-smbus` (the Radeon
//! lighting driver uses it too), so every ADL call goes through one lock.
//!
//! Ids: `adl/pci-<bus>-<device>-<function>/hotspot`, `.../load` and so on, the
//! same key as the GPU counters' readings of the same card.

use crate::gpu_name::display_name;
use crate::util::reading;
use candela_core::{SensorKind, SensorReading};
use candela_smbus::adl::PmLog;

/// The key of a card: its PCI location, written like the GPU counters' key.
pub(crate) fn card_key(bus: u8, device: u8, function: u8) -> String {
    format!("pci-{bus}-{device}-{function}")
}

/// One card's readings, with ids `adl/<key>/...`. `name` is the name ADL gives
/// the card; `vram_used_mb` the dedicated memory in use.
pub(crate) fn map_card(key: &str, name: &str, p: &PmLog, vram_used_mb: Option<i32>) -> Vec<SensorReading> {
    use SensorKind as K;
    let hardware = display_name(name);
    let mut out = Vec::with_capacity(13);
    let mut push = |id: &str, kind: K, label: &str, value: Option<f64>, unit: &str| {
        if let Some(v) = value {
            out.push(reading(format!("adl/{key}/{id}"), hardware.as_str(), kind, label, v, unit));
        }
    };
    push("hotspot", K::Temperature, "GPU hot spot", p.hotspot_c, "°C");
    push("vram_temp", K::Temperature, "GPU memory", p.vram_c, "°C");
    push("mcd_hotspot", K::Temperature, "Memory cache die hot spot", p.mcd_hotspot_c, "°C");
    push("vr_core_temp", K::Temperature, "Core VRM", p.vr_core_c, "°C");
    push("vr_soc_temp", K::Temperature, "SoC VRM", p.vr_soc_c, "°C");
    push("vr_mem_temp", K::Temperature, "Memory VRM", p.vr_mem_c, "°C");
    push("load", K::Load, "GPU core", p.gfx_load_pct, "%");
    push("mem_ctrl_load", K::Load, "Memory controller", p.mem_load_pct, "%");
    push("board_power", K::Power, "Board power", p.board_power_w, "W");
    push("power", K::Power, "GPU chip power (TGP)", p.asic_power_w, "W");
    push("fan", K::Load, "Fan speed", p.fan_pct, "%");
    push("voltage", K::Voltage, "GPU core", p.gfx_mv.map(|mv| mv / 1000.0), "V");
    push(
        "vram_used",
        K::Data,
        "VRAM used",
        vram_used_mb.map(|mb| f64::from(mb) / 1024.0),
        "GB",
    );
    out
}

/// One line per supported PMLog sensor with its raw value, for the debug log.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn describe_sensors(supported: &[(usize, i32)]) -> String {
    if supported.is_empty() {
        return "none supported".into();
    }
    supported
        .iter()
        .map(|(i, v)| format!("{i} {}={v}", candela_smbus::adl::pmlog_sensor_name(*i)))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(windows)]
pub(crate) use win::AdlSource;

#[cfg(windows)]
mod win {
    use super::{card_key, describe_sensors, map_card};
    use crate::poller::{BlockingSource, Reopened};
    use candela_core::SensorReading;
    use candela_smbus::adl::WithoutPmlog;
    use candela_smbus::adl::win::Api;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// How often the card list is refreshed.
    const RESCAN_EVERY: Duration = Duration::from_secs(60);
    /// Opened again with a new context after failing for this long.
    const REOPEN_AFTER: Duration = Duration::from_secs(30);
    const NO_CARD: &str = "no AMD GPU reports PMLog sensors";

    #[derive(PartialEq)]
    struct Card {
        index: i32,
        key: String,
        name: String,
    }

    pub(crate) struct AdlSource {
        api: Arc<Api>,
        cards: Vec<Card>,
        /// When the list was last looked at; `None`: on the next poll (`Instant` can't
        /// go back before the PC's start, so a time that far back can't say it).
        last_scan: Option<Instant>,
        /// Those without a PMLog (their VRAM in use is all they give), as of the last
        /// look at the list.
        without_pmlog: WithoutPmlog,
        /// What ADL reports has been written to the debug log since the card list
        /// last changed (written the first time the debug log is on).
        dumped: bool,
    }

    impl AdlSource {
        /// `None` without the AMD driver. Opened again with a new ADL context when no
        /// card could be read for a while (a driver update or reset), and when no card
        /// had these sensors at the start.
        pub(crate) fn source() -> Option<Reopened<Self>> {
            let api = match Api::shared() {
                Ok(a) => a,
                Err(e) => {
                    tracing::debug!("ADL not available: {e}");
                    return None;
                }
            };
            let first = Self::with(api);
            if let Err(why) = &first {
                tracing::info!("ADL: {why}");
            }
            let source = Reopened::new("AMD ADL", REOPEN_AFTER, first, || Self::with(Api::renewed()?));
            Some(source.waiting_longer())
        }

        fn with(api: Arc<Api>) -> Result<Self, String> {
            let mut src = Self {
                api,
                cards: Vec::new(),
                last_scan: Some(Instant::now()),
                without_pmlog: WithoutPmlog::default(),
                dumped: false,
            };
            src.scan()?;
            if src.cards.is_empty() {
                return Err(NO_CARD.into());
            }
            let names: Vec<String> = src.cards.iter().map(|c| format!("{} ({}, ADL adapter {})", c.name, c.key, c.index)).collect();
            tracing::info!("ADL: reading {}", names.join(", "));
            Ok(src)
        }

        /// The AMD GPUs whose PMLog or VRAM use has anything Candela reads, the
        /// graphics cards before the integrated GPUs.
        /// An error in the list is the source's error, not "no cards".
        fn scan(&mut self) -> Result<(), String> {
            self.last_scan = Some(Instant::now());
            let mut gpus = self.api.gpus()?;
            gpus.sort_by_key(|g| g.integrated == Some(true));
            let mut without_pmlog = WithoutPmlog::default();
            let cards: Vec<Card> = gpus
                .into_iter()
                .filter(|g| g.ids.is_none_or(|ids| ids.vendor == 0x1002))
                .filter(|g| {
                    let pmlog = self.api.pmlog(g.index).inspect_err(|e| {
                        without_pmlog.note(g.index, *e);
                    });
                    pmlog.is_ok_and(|o| !o.readings().is_empty())
                        || self.api.vram_used_mb(g.index).is_some()
                })
                .map(|g| Card {
                    index: g.index,
                    key: card_key(g.bus, g.device, g.function),
                    name: if g.name.is_empty() { "AMD GPU".into() } else { g.name },
                })
                .collect();
            if cards != self.cards {
                self.dumped = false;
            }
            self.cards = cards;
            self.without_pmlog = without_pmlog;
            Ok(())
        }

        /// Writes to the debug log what ADL reports for every adapter: its index,
        /// PCI location, name, ids, whether it is integrated, which PMLog sensors
        /// it supports with their raw values, and its VRAM in use.
        fn dump(&self) {
            let gpus = match self.api.gpus() {
                Ok(g) => g,
                Err(e) => {
                    tracing::debug!("ADL dump: {e}");
                    return;
                }
            };
            for g in gpus {
                let integrated = match g.integrated {
                    Some(true) => "integrated",
                    Some(false) => "discrete",
                    None => "integrated or discrete unknown",
                };
                let pmlog = match self.api.pmlog(g.index) {
                    Ok(o) => describe_sensors(&o.supported()),
                    Err(e) => e.to_string(),
                };
                let used = self.api.vram_used_mb(g.index).map_or_else(|| "unknown".to_string(), |mb| format!("{mb} MB"));
                let read = if self.cards.iter().any(|c| c.index == g.index) { "read" } else { "not read" };
                tracing::debug!(
                    "ADL dump: adapter {} PCI {:02x}:{:02x}.{} \"{}\" {} ({integrated}, {read}); VRAM used {used}; PMLog: {pmlog}",
                    g.index,
                    g.bus,
                    g.device,
                    g.function,
                    g.name,
                    g.pnp,
                );
            }
        }
    }

    impl BlockingSource for AdlSource {
        fn name(&self) -> &str {
            "AMD ADL"
        }

        fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
            if self.last_scan.is_none_or(|t| t.elapsed() >= RESCAN_EVERY) {
                if let Err(e) = self.scan() {
                    self.last_scan = None;
                    anyhow::bail!("{e}");
                }
                if self.cards.is_empty() {
                    anyhow::bail!(NO_CARD);
                }
            }
            // The debug log may be turned on long after the start.
            if !self.dumped && tracing::enabled!(tracing::Level::DEBUG) {
                self.dumped = true;
                self.dump();
            }
            let mut out = Vec::new();
            let mut failed = None;
            for c in &self.cards {
                let used = self.api.vram_used_mb(c.index);
                if self.without_pmlog.has(c.index) && used.is_some() {
                    out.extend(map_card(&c.key, &c.name, &Default::default(), used));
                    continue;
                }
                match self.api.pmlog(c.index) {
                    Ok(o) => out.extend(map_card(&c.key, &c.name, &o.readings(), used)),
                    Err(_) if used.is_some() => out.extend(map_card(&c.key, &c.name, &Default::default(), used)),
                    Err(e) => failed = Some(format!("{}: {e}", c.name)),
                }
            }
            if let Some(e) = failed {
                self.last_scan = None;
                if out.is_empty() {
                    anyhow::bail!("{e}");
                }
                tracing::debug!("ADL: {e}");
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the PMLog of an RX 7900 XTX under load gives (see
    /// `candela_smbus::adl`'s Navi 31 test): the hot spot from the GCD sensor, the
    /// chip's power without the board's.
    fn rx7900xtx() -> PmLog {
        PmLog {
            edge_c: Some(63.0),
            hotspot_c: Some(86.0),
            vram_c: Some(74.0),
            mcd_hotspot_c: Some(71.0),
            vr_core_c: Some(68.0),
            vr_soc_c: None,
            vr_mem_c: Some(64.0),
            gfx_clock_mhz: Some(2498.0),
            mem_clock_mhz: Some(1249.0),
            fan_rpm: Some(1712.0),
            fan_pct: Some(41.0),
            gfx_load_pct: Some(97.0),
            mem_load_pct: Some(58.0),
            gfx_mv: Some(1063.0),
            asic_power_w: Some(338.0),
            board_power_w: None,
        }
    }

    fn find<'a>(r: &'a [SensorReading], id: &str) -> &'a SensorReading {
        r.iter().find(|x| x.id == id).unwrap_or_else(|| panic!("no {id}"))
    }

    #[test]
    fn maps_what_the_pmlog_has_and_the_gpu_counters_dont() {
        let key = card_key(3, 0, 0);
        assert_eq!(key, "pci-3-0-0");
        let r = map_card(&key, "AMD Radeon RX 7900 XTX", &rx7900xtx(), Some(6_144));
        let ids: Vec<&str> = r.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "adl/pci-3-0-0/hotspot",
                "adl/pci-3-0-0/vram_temp",
                "adl/pci-3-0-0/mcd_hotspot",
                "adl/pci-3-0-0/vr_core_temp",
                "adl/pci-3-0-0/vr_mem_temp",
                "adl/pci-3-0-0/load",
                "adl/pci-3-0-0/mem_ctrl_load",
                "adl/pci-3-0-0/power",
                "adl/pci-3-0-0/fan",
                "adl/pci-3-0-0/voltage",
                "adl/pci-3-0-0/vram_used",
            ],
            "the edge temperature, clocks and fan RPM are the GPU counters' (no duplicates)"
        );
        assert!(r.iter().all(|x| x.hardware == "AMD Radeon RX 7900 XTX"));
        let h = find(&r, "adl/pci-3-0-0/hotspot");
        assert_eq!((h.value, h.kind, h.unit.as_str()), (86.0, SensorKind::Temperature, "°C"));
        let p = find(&r, "adl/pci-3-0-0/power");
        assert_eq!((p.value, p.kind, p.unit.as_str()), (338.0, SensorKind::Power, "W"));
        assert_eq!(find(&r, "adl/pci-3-0-0/load").value, 97.0);
        assert_eq!(find(&r, "adl/pci-3-0-0/fan").unit, "%");
        assert_eq!(find(&r, "adl/pci-3-0-0/voltage").value, 1.063);
        assert_eq!(find(&r, "adl/pci-3-0-0/vram_used").value, 6.0);

        let one = map_card(&key, "x", &PmLog { hotspot_c: Some(70.0), ..PmLog::default() }, None);
        assert_eq!(one.len(), 1, "an unsupported sensor gives no reading");
    }

    #[test]
    fn the_integrated_gpu_is_named_so() {
        let p = PmLog { gfx_load_pct: Some(3.0), ..PmLog::default() };
        let r = map_card("pci-21-0-0", "AMD Radeon(TM) Graphics", &p, Some(310));
        assert!(r.iter().all(|x| x.hardware == "AMD Radeon(TM) Graphics (integrated)"));
    }

    #[test]
    fn describes_the_supported_sensors() {
        assert_eq!(describe_sensors(&[]), "none supported");
        assert_eq!(
            describe_sensors(&[(8, 54), (50, 86)]),
            "8 TEMPERATURE_EDGE=54, 50 TEMPERATURE_HOTSPOT_GCD=86"
        );
    }
}
