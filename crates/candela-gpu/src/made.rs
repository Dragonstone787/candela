//! Which driver and which card a set of values was made with: kept with the
//! saved values ("Apply at start"), each preset and each result of the
//! automatic tuning, so values made on one driver aren't put on another by
//! themselves (docs/protocols/gpu-tuning-safety-survey.md, candidate 1: a
//! driver can change the curve, boost or voltage behaviour under the same
//! offsets; one driver capped overclocked cards, and a curve stable on one
//! driver timed out on the next).
//!
//! Only what the reading states is compared: the driver's version, and the
//! card's name and PCI ids (an AMD card is known by its slot, so another card
//! in the same slot keeps the id; the ids tell it apart). NVIDIA cards are
//! known by their UUID already.

use crate::model::GpuReading;
use serde::{Deserialize, Serialize};

/// The driver and card a set of values was made with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeWith {
    /// The driver's version as the backend states it; `None`: it doesn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
    /// The card's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub card: String,
    /// The card's PCI ids (`10DE:2B85 1043:89E3`), where the driver states them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<String>,
}

impl MadeWith {
    /// What `gpu` is now.
    pub fn of(gpu: &GpuReading) -> Self {
        Self {
            driver: gpu.driver_version.clone().filter(|d| !d.trim().is_empty()),
            card: gpu.name.clone(),
            ids: gpu.pci.map(|p| {
                format!("{:04X}:{:04X} {:04X}:{:04X}", p.vendor, p.device_id, p.subsystem_vendor, p.subsystem_device)
            }),
        }
    }

    /// How `gpu` differs from what the values were made with, in words
    /// ("driver 560.94 → 566.03"), or `None` when it is the same driver and
    /// card. A driver version that can't be read now, after one was known,
    /// counts as a change (it can't be shown to be the same).
    pub fn differs(&self, gpu: &GpuReading) -> Option<String> {
        let now = Self::of(gpu);
        let mut what = Vec::new();
        if self.ids.is_some() && now.ids.is_some() && self.ids != now.ids {
            what.push(format!(
                "a different card ({} {} → {} {})",
                self.card,
                self.ids.as_deref().unwrap_or_default(),
                now.card,
                now.ids.as_deref().unwrap_or_default()
            ));
        } else if !self.card.is_empty() && self.card != now.card {
            what.push(format!("a different card ({} → {})", self.card, now.card));
        }
        match (&self.driver, &now.driver) {
            (Some(a), Some(b)) if a != b => what.push(format!("driver {a} → {b}")),
            (Some(a), None) => what.push(format!("driver {a} → a version that can't be read")),
            (None, Some(b)) => what.push(format!("a driver of unknown version → {b}")),
            _ => {}
        }
        (!what.is_empty()).then(|| what.join(", "))
    }

    /// In words: "driver 566.03".
    pub fn words(&self) -> String {
        match &self.driver {
            Some(d) => format!("driver {d}"),
            None => "a driver of unknown version".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeGpu;

    #[test]
    fn the_same_driver_and_card_match_and_changes_are_named() {
        let g = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090").reading();
        let made = MadeWith::of(&g);
        assert_eq!(made.driver.as_deref(), Some("fake 1.0"));
        assert_eq!(made.differs(&g), None);
        let mut newer = g.clone();
        newer.driver_version = Some("fake 2.0".into());
        assert_eq!(made.differs(&newer).as_deref(), Some("driver fake 1.0 → fake 2.0"));
        let mut unread = g.clone();
        unread.driver_version = None;
        assert!(made.differs(&unread).unwrap().contains("can't be read"));
        // Another card in the same slot (AMD's id is the slot).
        let mut amd = FakeGpu::amd("amdgpu:0000:03:00.0", "AMD Radeon RX 7900 XTX");
        amd.pci = Some(crate::Pci { bus: 3, device: 0, function: 0, vendor: 0x1002, device_id: 0x744C, subsystem_vendor: 0x1002, subsystem_device: 0x0E3B });
        let before = MadeWith::of(&amd.reading());
        amd.pci.as_mut().unwrap().device_id = 0x7550;
        amd.name = "AMD Radeon RX 9070 XT".into();
        let said = before.differs(&amd.reading()).unwrap();
        assert!(said.starts_with("a different card (AMD Radeon RX 7900 XTX 1002:744C"), "{said}");
        // Stored as JSON without empty parts.
        let json = serde_json::to_string(&MadeWith { driver: None, card: String::new(), ids: None }).unwrap();
        assert_eq!(json, "{}");
    }
}
