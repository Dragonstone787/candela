//! What an NVMe drive says about its health: the SMART / Health Information log
//! page (02h) of the NVM Express Base Specification, whose first bytes Microsoft's
//! `NVME_HEALTH_INFO_LOG` names the same way.

/// The log page's number and length.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const HEALTH_LOG: u32 = 0x02;
pub(crate) const HEALTH_LOG_LEN: usize = 512;

/// The Critical Warning's bit for "a temperature is out of its range": the drive's
/// temperature alert is for that.
const TOO_HOT: u32 = 1 << 1;
/// Candela's own bit, above the drive's eight: a SATA drive that predicts its
/// failure (SMART's one sure statement).
pub(crate) const WILL_FAIL: u32 = 1 << 8;

/// A drive's health, as far as it tells.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Health {
    /// NVMe's Critical Warning byte, or [`WILL_FAIL`].
    pub warnings: u32,
    /// How much of its rated life is used, percent; over 100 is allowed.
    pub life_used: Option<f64>,
    /// How much of its spare blocks is left, percent.
    pub spare: Option<f64>,
    /// Its overall ("composite") temperature, °C.
    pub temp: Option<f64>,
}

/// The health in the log page. `None` for a page no drive sends (empty).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn parse(log: &[u8]) -> Option<Health> {
    if log.len() < HEALTH_LOG_LEN || log[..6].iter().all(|b| *b == 0) {
        return None;
    }
    let kelvin = u16::from_le_bytes([log[1], log[2]]);
    let (spare, threshold, used) = (log[3], log[4], log[5]);
    Some(Health {
        warnings: u32::from(log[0]),
        life_used: Some(f64::from(used)),
        // Percentages; a drive that doesn't count its spare says 0 of 0.
        spare: (spare <= 100 && (spare > 0 || threshold > 0)).then_some(f64::from(spare)),
        temp: (kelvin > 0).then(|| f64::from(kelvin) - 273.0).filter(|t| (-40.0..=150.0).contains(t)),
    })
}

/// What a drive's `warning` reading says, for people; empty for none. A drive that
/// is only too hot isn't among them.
pub fn drive_warnings(value: f64) -> Vec<&'static str> {
    const TEXTS: [(u32, &str); 6] = [
        (WILL_FAIL, "it expects to fail soon"),
        (1 << 2, "it reports errors and isn't reliable any more"),
        (1 << 3, "it can only be read any more"),
        (1 << 0, "its spare blocks are nearly used up"),
        (1 << 4, "its protection against power loss failed"),
        (1 << 5, "its persistent memory isn't reliable any more"),
    ];
    let bits = if value.is_finite() && value > 0.0 { value as u32 } else { 0 };
    let known = TEXTS.iter().filter(|(bit, _)| bits & bit != 0).map(|(_, text)| *text);
    let mut out: Vec<&str> = known.collect();
    if out.is_empty() && bits & !TOO_HOT != 0 {
        out.push("it reports a warning");
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A log page: warning byte, temperature in kelvin, spare, its threshold, used.
    pub(crate) fn page(warning: u8, kelvin: u16, spare: u8, threshold: u8, used: u8) -> Vec<u8> {
        let mut p = vec![0; HEALTH_LOG_LEN];
        p[0] = warning;
        p[1..3].copy_from_slice(&kelvin.to_le_bytes());
        (p[3], p[4], p[5]) = (spare, threshold, used);
        p
    }

    #[test]
    fn reads_the_health_log() {
        let h = parse(&page(0, 314, 100, 10, 3)).unwrap();
        assert_eq!(h, Health { warnings: 0, life_used: Some(3.0), spare: Some(100.0), temp: Some(41.0) });
        // Worn out: more than 100 % of its rated life, the spare below its threshold.
        let h = parse(&page(0b1, 340, 4, 10, 112)).unwrap();
        assert_eq!((h.warnings, h.life_used, h.spare), (1, Some(112.0), Some(4.0)));
        // No spare count, no temperature.
        let h = parse(&page(0, 0, 0, 0, 1)).unwrap();
        assert_eq!((h.spare, h.temp), (None, None));
        assert_eq!(parse(&page(0, 65_535, 255, 0, 1)).unwrap().temp, None);
        assert_eq!(parse(&[0; HEALTH_LOG_LEN]), None, "an empty page");
        assert_eq!(parse(&[1; 40]), None, "too short");
    }

    #[test]
    fn warnings_in_words() {
        assert!(drive_warnings(0.0).is_empty());
        assert!(drive_warnings(f64::NAN).is_empty());
        assert!(drive_warnings(2.0).is_empty(), "too hot has an alert of its own");
        assert_eq!(drive_warnings(1.0), ["its spare blocks are nearly used up"]);
        assert_eq!(drive_warnings(f64::from(WILL_FAIL)), ["it expects to fail soon"]);
        assert_eq!(drive_warnings(14.0), ["it reports errors and isn't reliable any more", "it can only be read any more"]);
        assert_eq!(drive_warnings(64.0), ["it reports a warning"], "a bit a later drive has");
    }
}
