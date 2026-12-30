//! The live values of an NVIDIA card beyond the basics in [`crate::nvml`]: every
//! fan ([`fans`]), the load, video memory, PCI Express link, video engines and PCI ids from
//! NVML, and on Windows what only NVAPI reports (the hot spot and memory junction
//! temperatures, the base and boost clocks, the core voltage; see
//! [`candela_smbus::nvapi_monitor`]), the voltage asked by itself right after
//! the core clock. Reads only.

use crate::model::{FanLive, Live, Pci, PcieLink, TempsNote, VramSensor};
use nvml_wrapper::Device;
use nvml_wrapper::bitmasks::device::ThrottleReasons;

/// NVML reports up to this many fans; more would be a bad answer.
const MAX_FANS: u32 = 8;
const MIB: f64 = 1024.0 * 1024.0;

/// Reads the card's `fans` (each fan reading costs the driver ~0.7 ms of a processor:
/// see [`crate::fans::READINGS_EVERY`]).
pub(crate) fn fans(dev: &Device<'_>, fans: u32) -> Vec<FanLive> {
    (0..fans.min(MAX_FANS))
        .map(|i| FanLive {
            percent: dev.fan_speed(i).ok().map(f64::from),
            rpm: dev.fan_speed_rpm(i).ok().map(f64::from),
        })
        .collect()
}

/// Adds what NVML has beyond the basics and the fans ([`fans`]) to `live`.
pub(crate) fn add(live: &mut Live, dev: &Device<'_>) {
    if let Ok(u) = dev.utilization_rates() {
        live.load_pct = Some(f64::from(u.gpu));
        live.mem_load_pct = Some(f64::from(u.memory));
    }
    if let Ok(m) = dev.memory_info() {
        live.vram_used_mb = Some(m.used as f64 / MIB);
        live.vram_total_mb = Some(m.total as f64 / MIB);
    }
    live.power_limit_w = dev.enforced_power_limit().ok().filter(|mw| *mw > 0).map(|mw| f64::from(mw) / 1000.0);
    live.power_capped = dev.current_throttle_reasons().ok().map(|r| r.contains(ThrottleReasons::SW_POWER_CAP));
    live.encoder_pct = dev.encoder_utilization().ok().map(|u| f64::from(u.utilization));
    live.decoder_pct = dev.decoder_utilization().ok().map(|u| f64::from(u.utilization));
    live.pcie = match (dev.current_pcie_link_gen(), dev.current_pcie_link_width()) {
        (Ok(generation), Ok(width)) if generation > 0 && width > 0 => Some(PcieLink {
            generation,
            width,
            max_generation: dev.max_pcie_link_gen().ok(),
            max_width: dev.max_pcie_link_width().ok(),
        }),
        _ => None,
    };
}

/// The card's PCI address and ids.
pub(crate) fn pci(dev: &Device<'_>) -> Option<Pci> {
    let p = dev.pci_info().ok()?;
    pci_from(&p.bus_id, p.pci_device_id, p.pci_sub_system_id?)
}

/// From NVML's bus id (`00000000:01:00.0`) and its combined ids (device id in
/// the high 16 bits, vendor in the low).
fn pci_from(bus_id: &str, device_id: u32, subsystem: u32) -> Option<Pci> {
    let mut parts = bus_id.rsplit(':');
    let (dev_fn, bus) = (parts.next()?, parts.next()?);
    let (device, function) = dev_fn.split_once('.')?;
    Some(Pci {
        bus: u8::from_str_radix(bus, 16).ok()?,
        device: u8::from_str_radix(device, 16).ok()?,
        function: u8::from_str_radix(function, 16).ok()?,
        vendor: device_id as u16,
        device_id: (device_id >> 16) as u16,
        subsystem_vendor: subsystem as u16,
        subsystem_device: (subsystem >> 16) as u16,
    })
}

/// The core voltage through NVAPI (Windows), asked by itself: right after the
/// core clock ([`crate::nvml`]'s `live`).
#[cfg(windows)]
pub(crate) fn nvapi_voltage(
    monitor: Option<&mut candela_smbus::nvapi_monitor::win::Monitor>,
    pci: Option<&Pci>,
    name: &str,
) -> Option<f64> {
    use candela_smbus::nvapi_monitor::Ask;
    let (m, p) = (monitor?, pci?);
    m.read(p.bus, p.device, name, Ask::VOLTAGE)?.core_mv
}

/// Adds the rest of what NVAPI reports for the card at `pci` (Windows): the
/// temperatures and the base and boost clocks (the voltage came with the clock).
#[cfg(windows)]
pub(crate) fn add_nvapi(
    monitor: Option<&mut candela_smbus::nvapi_monitor::win::Monitor>,
    live: &mut Live,
    pci: Option<&Pci>,
    name: &str,
) {
    use candela_smbus::nvapi_monitor::Ask;
    let (Some(m), Some(p)) = (monitor, pci) else {
        return;
    };
    let Some(s) = m.read(p.bus, p.device, name, Ask { voltage: false, ..Ask::ALL }) else {
        return;
    };
    live.hotspot_c = live.hotspot_c.or(s.hotspot_c);
    live.vram_temp_c = live.vram_temp_c.or(s.vram_c);
    live.base_clock_mhz = s.base_mhz;
    live.boost_clock_mhz = s.boost_mhz;
}

/// Adds what PawnIO's NVIDIA module gave (NVML's and NVAPI's own values come first),
/// and why a value is still missing, if one is.
#[cfg_attr(not(windows), allow(dead_code))]
fn add_temps(live: &mut Live, hotspot_c: Option<f64>, sensors: Vec<VramSensor>, note: Option<TempsNote>) {
    live.hotspot_c = live.hotspot_c.or(hotspot_c);
    live.vram_temp_c = live.vram_temp_c.or(sensors.iter().map(|s| s.c).reduce(f64::max));
    live.vram_sensors = (!sensors.is_empty()).then_some(sensors);
    live.temps_note = note.filter(|_| live.hotspot_c.is_none() || live.vram_temp_c.is_none());
}

/// The cards PawnIO's NVIDIA module reads for this backend (Windows;
/// [`candela_smbus::nvidia_temps`]). The sensors share each one's handle, which closes
/// with its last user.
#[cfg(windows)]
#[derive(Default)]
pub(crate) struct ModuleCards(Vec<(Pci, Option<std::sync::Arc<candela_smbus::nvidia_temps::ThisCard>>)>);

#[cfg(windows)]
impl ModuleCards {
    /// Adds what the module reads on the card at `pci`, which has just answered NVML.
    pub(crate) fn add(&mut self, live: &mut Live, pci: Option<&Pci>, name: &str) {
        use candela_smbus::nvidia_temps::{Location, card};
        let Some(p) = pci else {
            return;
        };
        let at = match self.0.iter().position(|(q, _)| q == p) {
            Some(i) => i,
            None => {
                let at = Location { bus: p.bus, device: p.device, function: p.function };
                self.0.push((*p, card(at, name)));
                self.0.len() - 1
            }
        };
        let Some(card) = &self.0[at].1 else {
            return;
        };
        let a = card.read();
        let sensors = a.temps.memory.iter().map(|s| VramSensor { id: s.id, c: s.c }).collect();
        let note = a.note.map(|n| TempsNote { code: n.why.code(), message: n.message });
        add_temps(live, a.temps.hotspot_c, sensors, note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pci_ids_from_nvml() {
        // The dev server's RTX 3090 as nvidia-smi reports it.
        let p = pci_from("00000000:00:1B.0", 0x2204_10DE, 0x4043_1458).unwrap();
        assert_eq!(
            p,
            Pci {
                bus: 0,
                device: 0x1B,
                function: 0,
                vendor: 0x10DE,
                device_id: 0x2204,
                subsystem_vendor: 0x1458,
                subsystem_device: 0x4043,
            }
        );
        assert_eq!(
            serde_json::to_value(p).unwrap(),
            serde_json::json!({"address": "00:1b.0", "id": "10DE:2204", "subsystem": "1458:4043"})
        );
        let astral = pci_from("00000000:01:00.0", 0x2B85_10DE, 0x89E3_1043).unwrap();
        assert_eq!((astral.bus, astral.subsystem_device), (1, 0x89E3));
        assert!(pci_from("garbage", 0, 0).is_none());
    }

    #[test]
    fn the_modules_temperatures_fill_what_nvidia_keeps_to_itself() {
        let sensors = || vec![VramSensor { id: 0, c: 60.0 }, VramSensor { id: 3, c: 62.0 }];
        // An RTX 50: neither value from NVAPI.
        let mut live = Live::default();
        add_temps(&mut live, Some(71.5), sensors(), None);
        assert_eq!((live.hotspot_c, live.vram_temp_c), (Some(71.5), Some(62.0)), "the hottest sensor");
        assert_eq!(
            serde_json::to_value(&live).unwrap()["vram_sensors"],
            serde_json::json!([{"id": 0, "c": 60.0}, {"id": 3, "c": 62.0}])
        );
        // An RTX 3090: NVAPI's values stay.
        let mut live = Live { hotspot_c: Some(66.0), vram_temp_c: Some(80.0), ..Live::default() };
        add_temps(&mut live, None, sensors(), None);
        assert_eq!((live.hotspot_c, live.vram_temp_c), (Some(66.0), Some(80.0)));
        assert_eq!(live.vram_sensors.map(|s| s.len()), Some(2));
    }

    #[test]
    fn the_note_is_only_there_while_a_value_is_missing() {
        let note = || Some(TempsNote { code: "pawnio_missing", message: "why".into() });
        let mut live = Live::default();
        add_temps(&mut live, None, Vec::new(), note());
        assert_eq!((live.vram_sensors.clone(), live.temps_note.clone()), (None, note()));
        assert_eq!(serde_json::to_value(&live).unwrap()["temps_note"]["code"], "pawnio_missing");
        let mut live = Live { hotspot_c: Some(66.0), ..Live::default() };
        add_temps(&mut live, None, Vec::new(), note());
        assert_eq!(live.temps_note, note(), "the memory of an RTX 40");
        let mut live = Live { hotspot_c: Some(66.0), vram_temp_c: Some(80.0), ..Live::default() };
        add_temps(&mut live, None, Vec::new(), note());
        assert_eq!(live.temps_note, None);
    }
}
