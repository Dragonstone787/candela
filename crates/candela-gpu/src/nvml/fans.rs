//! NVIDIA graphics card fans through NVML (see [`crate::fans`]).
//!
//! Each NVML fan number is a fan of its own. NVML gives fans no names; cards with
//! fans in groups (the sides and the middle, say) usually have one number per
//! group, and [`fan_names`] names the groups of the cards Candela knows.

use super::{read_error, write_error};
use crate::backend::WriteError;
use crate::fans::{FanSpeed, GpuFan, GpuFans};
use crate::model::Vendor;
use nvml_wrapper::enums::device::FanControlPolicy;
use nvml_wrapper::{Device, Nvml};

/// Every NVIDIA GPU that has fans, read. Reads only.
pub(super) fn read(nvml: &Nvml) -> Vec<GpuFans> {
    let count = nvml.device_count().unwrap_or(0);
    let mut out = Vec::new();
    for index in 0..count {
        let Ok(dev) = nvml.device_by_index(index) else {
            continue;
        };
        let Ok(uuid) = dev.uuid() else {
            continue;
        };
        let fans = dev.num_fans().unwrap_or(0);
        if fans == 0 {
            continue;
        }
        let names = fan_names(dev.pci_info().ok().and_then(|p| p.pci_sub_system_id));
        // Names only for the fans they were made for.
        let names = if names.len() == fans as usize {
            names
        } else {
            &[]
        };
        let name = dev.name().unwrap_or_else(|_| format!("NVIDIA GPU {index}"));
        let name = if name.starts_with("NVIDIA") {
            name
        } else {
            format!("NVIDIA {name}")
        };
        // The range a program may set: an RTX 3090 says 30-100 %, so it can't stop
        // its fans while a program sets them (its own control can).
        let (min_percent, max_percent, unsupported) = match dev.min_max_fan_speed() {
            Ok((min, max)) if min <= max && max > 0 => {
                (f64::from(min), f64::from(max.min(100)), None)
            }
            Ok((min, max)) => (
                0.0,
                100.0,
                Some(format!(
                    "The driver reports no usable fan speed range ({min}-{max} %)"
                )),
            ),
            Err(e) => (0.0, 100.0, Some(read_error(&e))),
        };
        out.push(GpuFans {
            id: format!("nvml:{uuid}"),
            name,
            vendor: Vendor::Nvidia,
            backend: "nvml",
            experimental: false,
            writes_need_admin: true,
            min_percent,
            max_percent,
            unsupported,
            fans: (0..fans)
                .map(|i| fan(&dev, i, names.get(i as usize).copied()))
                .collect(),
            pci: crate::nvml_live::pci(&dev),
        });
    }
    out
}

fn fan(dev: &Device<'_>, index: u32, name: Option<&str>) -> GpuFan {
    GpuFan {
        index,
        name: name.map(str::to_string),
        percent: dev.fan_speed(index).ok().map(f64::from),
        rpm: dev.fan_speed_rpm(index).ok(),
        auto: dev
            .fan_control_policy(index)
            .ok()
            .map(|p| p == FanControlPolicy::TemperatureContinousSw),
    }
}

/// ASUS's PCI vendor id.
const ASUS: u16 = 0x1043;
/// ASUS ROG Astral cards (RTX 50 series), by their PCI subsystem's model id.
const ASTRAL: [u16; 13] = [
    0x89EA, 0x8A61, 0x89EC, 0x89ED, 0x89E3, 0x89E4, 0x89E5, 0x89DE, 0x89DF, 0x8A2E, 0x8A2B, 0x8A2C,
    0x8A45,
];
/// An Astral's four fans in two groups, as ASUS GPU Tweak III names them: the two
/// outer ones at the front, then the middle one with the one at the back. That
/// NVML's fan 0 is the sides (GPU Tweak's cooler 1) is still to be checked on a
/// real card.
const ASTRAL_FANS: [&str; 2] = ["Sides", "Center & rear"];

/// The names of a card's NVML fans, in NVML's order, from its PCI subsystem id
/// (the model's 16-bit id above the card maker's); none for cards Candela doesn't
/// know.
pub(super) fn fan_names(sub_system_id: Option<u32>) -> &'static [&'static str] {
    let Some(id) = sub_system_id else {
        return &[];
    };
    let (model, maker) = ((id >> 16) as u16, (id & 0xFFFF) as u16);
    if maker == ASUS && ASTRAL.contains(&model) {
        &ASTRAL_FANS
    } else {
        &[]
    }
}

/// Sets a fan of GPU `id` (`nvml:<uuid>`) to a fixed speed, or hands it back.
pub(super) fn set(nvml: &Nvml, id: &str, index: u32, speed: FanSpeed) -> Result<(), WriteError> {
    let uuid = id
        .strip_prefix("nvml:")
        .ok_or_else(|| WriteError::NotFound(format!("{id} is not an NVIDIA GPU")))?;
    let mut dev = nvml.device_by_uuid(uuid).map_err(write_error)?;
    match speed {
        // Also switches the fan to manual control.
        FanSpeed::Percent(p) => dev
            .set_fan_speed(index, p.round().clamp(0.0, 100.0) as u32)
            .map_err(write_error),
        // NVML's own hand-back, then the automatic policy as well: the first
        // alone has been reported to leave a fan at a fixed speed (NVIDIA's
        // forum, 2022). Either taking is enough; both failing is an error.
        FanSpeed::Auto => {
            let default = dev.set_default_fan_speed(index);
            let policy =
                dev.set_fan_control_policy(index, FanControlPolicy::TemperatureContinousSw);
            match (default, policy) {
                (Err(e), Err(_)) => Err(write_error(e)),
                (Err(e), Ok(())) => {
                    tracing::debug!(
                        "{id} fan {index}: the default speed call failed ({e}); the automatic policy took"
                    );
                    Ok(())
                }
                (Ok(()), Err(e)) => {
                    tracing::debug!(
                        "{id} fan {index}: the automatic policy call failed ({e}); the default speed took"
                    );
                    Ok(())
                }
                (Ok(()), Ok(())) => Ok(()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_rog_astral_names_its_two_fan_groups() {
        assert_eq!(fan_names(Some(0x89EA_1043)), ["Sides", "Center & rear"]);
        assert_eq!(fan_names(Some(0x8A45_1043)).len(), 2);
        // Another maker's model of the same number, an ASUS card Candela doesn't
        // know, and none at all.
        assert!(fan_names(Some(0x89EA_1462)).is_empty());
        assert!(fan_names(Some(0x1234_1043)).is_empty());
        assert!(fan_names(None).is_empty());
    }

    /// Reads the fans of the NVIDIA GPUs of the machine running the tests, if it
    /// has any. Reads only: nothing is ever set here.
    #[test]
    fn reads_this_machines_fans_without_setting_them() {
        let backend = match super::super::NvmlBackend::open() {
            Ok(b) => b,
            Err(why) => {
                eprintln!("no NVIDIA GPU to read: {why}");
                return;
            }
        };
        for i in 0..backend.nvml.device_count().unwrap_or(0) {
            if let Ok(pci) = backend.nvml.device_by_index(i).and_then(|d| d.pci_info()) {
                eprintln!(
                    "GPU {i}: PCI {:08x}, subsystem {:08x?}, fan names {:?}",
                    pci.pci_device_id,
                    pci.pci_sub_system_id,
                    fan_names(pci.pci_sub_system_id)
                );
            }
        }
        for card in read(&backend.nvml) {
            eprintln!(
                "{} {}: {}-{} % ({:?}), fans {:?}",
                card.id, card.name, card.min_percent, card.max_percent, card.unsupported, card.fans
            );
            assert!(card.id.starts_with("nvml:GPU-"), "{}", card.id);
            assert!(card.min_percent <= card.max_percent && card.max_percent <= 100.0);
            assert!(!card.fans.is_empty());
            for (i, f) in card.fans.iter().enumerate() {
                assert_eq!(f.index, i as u32);
                if let Some(p) = f.percent {
                    assert!((0.0..=100.0).contains(&p), "{p}");
                }
            }
        }
    }
}
