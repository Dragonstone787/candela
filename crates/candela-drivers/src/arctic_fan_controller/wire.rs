//! The controller's three reports (section 4), and the allow-list: the only thing
//! Candela sends is the report with all ten duties.

/// Input and output report 01, with the id.
pub(super) const LEN: usize = 32;
pub(super) const CHANNELS: usize = 10;
/// Readings from the controller, and the duties to it.
pub(super) const VALUES: u8 = 0x01;
/// The controller's word on the last duties.
pub(super) const VERDICT: u8 = 0x02;

pub(super) type Duties = [u8; CHANNELS];

/// Sets the duty (percent) of every channel.
pub(super) fn duties(duties: &Duties) -> [u8; LEN] {
    let mut m = [0u8; LEN];
    m[0] = VALUES;
    m[1..=CHANNELS].copy_from_slice(duties);
    m
}

/// The allow-list, asked right before the only write.
pub(super) fn allowed(m: &[u8]) -> Result<(), String> {
    let fine = m.len() == LEN
        && m[0] == VALUES
        && m[1..=CHANNELS].iter().all(|&d| d <= 100)
        && m[CHANNELS + 1..].iter().all(|&b| b == 0);
    if fine {
        return Ok(());
    }
    Err(format!(
        "not the fan controller's duties: {:02X?} ({} bytes)",
        &m[..m.len().min(12)],
        m.len()
    ))
}

/// What the controller says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Said {
    /// About once a second, unasked.
    Values {
        duties: Duties,
        rpm: [u16; CHANNELS],
    },
    Accepted,
    Refused,
}

pub(super) fn parse(report: &[u8]) -> Option<Said> {
    match *report {
        [VALUES, ..] if report.len() == LEN => {
            let mut duties = [0; CHANNELS];
            duties.copy_from_slice(&report[1..=CHANNELS]);
            let mut rpm = [0; CHANNELS];
            for (r, b) in rpm.iter_mut().zip(report[CHANNELS + 1..].chunks(2)) {
                *r = u16::from_le_bytes([b[0], b[1]]);
            }
            // Something else than percent: not this controller's report.
            duties
                .iter()
                .all(|&d| d <= 100)
                .then_some(Said::Values { duties, rpm })
        }
        [VERDICT, 0x00, ..] => Some(Said::Accepted),
        [VERDICT, 0x01, ..] => Some(Said::Refused),
        _ => None,
    }
}
