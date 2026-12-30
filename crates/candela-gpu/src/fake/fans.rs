//! Fake graphics card fans ([`crate::fans`]): what a card's own control would
//! do, fixed speeds in memory, and the troubles a test can cause through the
//! [`WriteLog`](super::WriteLog) (a refusing driver, a card that falls off the
//! bus, a driver reset that hands every fan back).

use crate::backend::WriteError;
use crate::fans::{FanSpeed, GpuFan, GpuFans};
use crate::model::GpuReading;

/// The fans of a fake GPU.
#[derive(Clone, Debug, PartialEq)]
pub struct FakeFans {
    /// The GPU's id; the GPU must be on the same backend.
    pub gpu: String,
    /// The range a program may set, in percent.
    pub min: f64,
    pub max: f64,
    /// Each fan: `None` under the card's own control, `Some(p)` at a fixed speed.
    pub fixed: Vec<Option<f64>>,
    /// The driver can't set speeds on this card, with its reason.
    pub unsupported: Option<String>,
    /// The fans' names, as a card the backend knows has them.
    pub names: Vec<String>,
}

impl FakeFans {
    /// `count` fans a program may set from `min` to 100 %, under the card's own
    /// control.
    pub fn new(gpu: &str, count: usize, min: f64) -> Self {
        Self {
            gpu: gpu.to_string(),
            min,
            max: 100.0,
            fixed: vec![None; count],
            unsupported: None,
            names: Vec::new(),
        }
    }

    /// The same, with the fans named as a card the backend knows.
    pub fn named(mut self, names: &[&str]) -> Self {
        self.names = names.iter().map(|n| n.to_string()).collect();
        self
    }

    /// The fans as read, the card's own control following `gpu`'s temperature.
    pub(super) fn read(&self, gpu: &GpuReading) -> GpuFans {
        let auto = own_control(gpu.live.temp_c.unwrap_or(40.0));
        GpuFans {
            id: gpu.id.clone(),
            name: gpu.name.clone(),
            vendor: gpu.vendor,
            backend: gpu.backend,
            experimental: gpu.experimental,
            writes_need_admin: gpu.writes_need_admin,
            min_percent: self.min,
            max_percent: self.max,
            unsupported: self.unsupported.clone(),
            pci: gpu.pci,
            fans: self
                .fixed
                .iter()
                .enumerate()
                .map(|(i, fixed)| {
                    let percent = fixed.unwrap_or(auto);
                    GpuFan {
                        index: i as u32,
                        name: self.names.get(i).cloned(),
                        percent: Some(percent),
                        rpm: Some((percent * 33.0).round() as u32),
                        auto: Some(fixed.is_none()),
                    }
                })
                .collect(),
        }
    }

    /// Sets fan `index` as a driver would: within the range, or back to the
    /// card's control.
    pub(super) fn set(&mut self, index: u32, speed: FanSpeed) -> Result<(), WriteError> {
        if let Some(why) = &self.unsupported {
            return Err(WriteError::Unsupported(why.clone()));
        }
        let (min, max) = (self.min, self.max);
        let slot = self
            .fixed
            .get_mut(index as usize)
            .ok_or_else(|| WriteError::Failed(format!("the driver has no fan {index}")))?;
        match speed {
            FanSpeed::Percent(p) if !(min..=max).contains(&p) => {
                Err(WriteError::Failed(format!("{p} % is out of range")))
            }
            FanSpeed::Percent(p) => {
                *slot = Some(p);
                Ok(())
            }
            FanSpeed::Auto => {
                *slot = None;
                Ok(())
            }
        }
    }
}

/// What a card's own fan control does: the fans stand still below 50 °C, then
/// run from 30 % up to 100 % at 85 °C.
fn own_control(temp_c: f64) -> f64 {
    if temp_c < 50.0 {
        0.0
    } else {
        (30.0 + (temp_c - 50.0) * 2.0).clamp(30.0, 100.0).round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GpuBackend;
    use crate::fake::{FakeBackend, FakeGpu};

    #[test]
    fn fake_fans_follow_the_card_until_set_and_go_back() {
        let mut gpu = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 3090");
        gpu.live.temp_c = Some(60.0);
        let mut b = FakeBackend::new(vec![gpu]).with_fans(FakeFans::new("nvml:GPU-1", 2, 30.0));
        let log = b.log();
        let cards = b.read_fans();
        assert_eq!(cards.len(), 1);
        assert_eq!((cards[0].min_percent, cards[0].max_percent), (30.0, 100.0));
        assert_eq!(
            cards[0].fans[1].percent,
            Some(50.0),
            "60 °C under its own control"
        );
        assert_eq!(cards[0].fans[1].auto, Some(true));

        b.set_fan("nvml:GPU-1", 1, FanSpeed::Percent(70.0)).unwrap();
        let fan = b.read_fans()[0].fans[1].clone();
        assert_eq!(
            (fan.percent, fan.rpm, fan.auto),
            (Some(70.0), Some(2310), Some(false))
        );
        assert!(matches!(
            b.set_fan("nvml:GPU-1", 0, FanSpeed::Percent(10.0)),
            Err(WriteError::Failed(_))
        ));
        assert!(matches!(
            b.set_fan("nvml:GPU-1", 5, FanSpeed::Auto),
            Err(WriteError::Failed(_))
        ));
        assert!(matches!(
            b.set_fan("nvml:GPU-9", 0, FanSpeed::Auto),
            Err(WriteError::NotFound(_))
        ));

        // A driver reset hands every fan back.
        log.reset_fans("nvml:GPU-1");
        assert_eq!(b.read_fans()[0].fans[1].auto, Some(true));
        // A card that fell off the bus isn't listed and takes nothing.
        log.lose_gpu("nvml:GPU-1", true);
        assert!(b.read_fans().is_empty());
        assert!(matches!(
            b.set_fan("nvml:GPU-1", 0, FanSpeed::Auto),
            Err(WriteError::NotFound(_))
        ));
        log.lose_gpu("nvml:GPU-1", false);
        // A driver that refuses (no rights).
        log.refuse_fans(Some(WriteError::NoPermission("root".into())));
        assert!(matches!(
            b.set_fan("nvml:GPU-1", 0, FanSpeed::Percent(40.0)),
            Err(WriteError::NoPermission(_))
        ));
        assert_eq!(
            log.fan_sets(),
            [("nvml:GPU-1".to_string(), 1, FanSpeed::Percent(70.0))]
        );
    }

    #[test]
    fn the_demo_nvidia_gpu_has_two_fans() {
        let mut demo = FakeBackend::demo();
        let cards = demo.read_fans();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].id, "demo:gpu0");
        assert_eq!(cards[0].fans.len(), 2);
        assert!(!cards[0].writes_need_admin);
    }
}
