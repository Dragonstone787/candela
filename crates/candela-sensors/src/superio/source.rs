//! The chips' sensors on Windows (7.2): fan speeds, the duty each header runs at,
//! temperatures labelled by their source (4.1.6) or the board's names (section
//! 9), and voltages at the pin. One round per chip a second at most, shared with
//! the fan devices. Ids: `superio/<base>/fan2`, `superio/<base>/systin`,
//! `superio/<base>/in0`, `superio/<base>/duty2`.

use super::board::{Board, ChipState, ROUND_AGE};
use crate::poller::BlockingSource;
use candela_core::{SensorKind, SensorReading};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long an open that failed is left before it is tried again.
const RETRY_OPEN: Duration = Duration::from_secs(30);

/// The readings of one chip's last round.
pub(crate) fn readings(chip: &ChipState) -> Vec<SensorReading> {
    let Some((_, round)) = &chip.last else {
        return Vec::new();
    };
    let f = &chip.found;
    let hardware = format!("{} {}", f.chip.maker, f.chip.name);
    let prefix = format!("superio/{:04x}", f.base);
    let name = |n: u8| {
        chip.headers
            .iter()
            .find(|h| h.n == n)
            .map_or_else(|| format!("Fan {n}"), |h| h.name.clone())
    };
    let mut out = Vec::new();
    for fan in &round.fans {
        if let Some(rpm) = fan.rpm {
            out.push(SensorReading::new(
                format!("{prefix}/fan{}", fan.n),
                &hardware,
                SensorKind::Fan,
                name(fan.n),
                f64::from(rpm),
            ));
        }
    }
    for o in &round.outputs {
        if let Some(now) = o.now {
            out.push(SensorReading::new(
                format!("{prefix}/duty{}", o.n),
                &hardware,
                SensorKind::Load,
                format!("{} duty", name(o.n)),
                (f64::from(now) * 1000.0 / 255.0).round() / 10.0,
            ));
        }
    }
    for t in &round.temps {
        out.push(SensorReading::new(
            format!("{prefix}/{}", t.key),
            &hardware,
            SensorKind::Temperature,
            &t.label,
            t.value,
        ));
    }
    for v in &round.volts {
        out.push(SensorReading::new(
            format!("{prefix}/{}", v.key),
            &hardware,
            SensorKind::Voltage,
            &v.label,
            (v.value * 1000.0).round() / 1000.0,
        ));
    }
    out
}

/// Opens the shared board (and says whether it was opened just now).
pub(crate) type Open = Box<dyn FnMut() -> Result<(Arc<Mutex<Board>>, bool), String> + Send>;

/// The sensor source over the shared board.
pub(crate) struct SuperIoSource {
    open: Open,
    board: Option<Arc<Mutex<Board>>>,
    failed: Option<(Instant, String)>,
}

impl SuperIoSource {
    pub(crate) fn new(open: Open) -> Self {
        Self {
            open,
            board: None,
            failed: None,
        }
    }
}

impl BlockingSource for SuperIoSource {
    fn name(&self) -> &str {
        "Motherboard (Super I/O)"
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        if crate::pawnio_cpu::KERNEL_PAUSED.load(Ordering::SeqCst) {
            // Let go, so that PawnIO unloads the module while a game runs.
            self.board = None;
            anyhow::bail!("paused while an auto-profile rule pauses PawnIO access");
        }
        let board = match &self.board {
            Some(b) => Arc::clone(b),
            None => {
                if let Some((at, why)) = &self.failed
                    && at.elapsed() < RETRY_OPEN
                {
                    anyhow::bail!("{why}");
                }
                match (self.open)() {
                    Ok((b, _)) => {
                        self.failed = None;
                        self.board = Some(Arc::clone(&b));
                        b
                    }
                    Err(why) => {
                        self.failed = Some((Instant::now(), why.clone()));
                        anyhow::bail!("{why}");
                    }
                }
            }
        };
        let mut b = board.lock().unwrap_or_else(|e| e.into_inner());
        b.look_again();
        if b.chips.is_empty() {
            let why = if b.notes.is_empty() {
                "no Super I/O chip Candela knows answered".to_string()
            } else {
                b.notes.join("; ")
            };
            anyhow::bail!("{why}");
        }
        let mut out = Vec::new();
        for ci in 0..b.chips.len() {
            b.refresh(ci, ROUND_AGE);
            // An old round isn't the present: a curve must fall back, not follow it.
            if b.is_current(ci) {
                out.extend(readings(&b.chips[ci]));
            }
        }
        if out.is_empty() {
            let why = b.chips.iter().find_map(|c| c.stopped.clone());
            anyhow::bail!(
                "{}",
                why.unwrap_or_else(|| "the chip can't be read at the moment".into())
            );
        }
        Ok(out)
    }
}

/// The source of this PC (Windows).
#[cfg(windows)]
pub(crate) fn windows_source() -> SuperIoSource {
    super::windows::source()
}
