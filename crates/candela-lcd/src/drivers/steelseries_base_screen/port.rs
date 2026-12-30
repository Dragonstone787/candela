//! The way out to a base: the handle behind the allow-list, one message at a time
//! ([`candela_drivers::steelseries::Turns`]). [`Port::send`] is the only place this
//! driver writes, and it never reads.

use super::reports::{self, Bits, HAND_BACK, HEAD, Half, Panel};
use crate::clock::Clock;
use candela_core::{DeviceError, DeviceResult};
use candela_drivers::hid_util::HidIo;
use candela_drivers::steelseries::{Side, Turns};
use std::sync::Arc;
use std::time::Duration;

/// Waits before a failed message goes out again (section 5: growing).
const RETRIES: [Duration; 3] = [
    Duration::from_millis(1),
    Duration::from_millis(4),
    Duration::from_millis(9),
];

/// A message to a base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    Output(Vec<u8>),
    Feature(Vec<u8>),
}

/// The allow-list: the draws of this panel's two halves, whole, and the hand-back,
/// byte for byte. Everything else is refused, and with it all of section 11: the
/// save (`06 09`), the screen settings (`06 83`, `06 89`) and firmware messages. The
/// brightness (`06 85`) and the settings read (`06 80`) are refused too: nobody
/// knows whether a base keeps a brightness by itself (open question 1), and a read
/// would have a reply on the interface the headset's driver reads.
pub fn allowed(panel: &Panel, draw_len: usize, report: &Report) -> Result<(), String> {
    match report {
        Report::Output(m) if m[..] == HAND_BACK => Ok(()),
        Report::Output(_) => Err("the only output report is the hand-back".into()),
        Report::Feature(m) => {
            if m.len() != draw_len {
                return Err(format!("a draw is {draw_len} bytes, not {}", m.len()));
            }
            if ![Half::Left, Half::Right]
                .iter()
                .any(|&h| m[..HEAD] == panel.head(h))
            {
                return Err("the only feature report draws one half of the picture".into());
            }
            let (data, rest) = m[HEAD..].split_at(panel.data_len());
            if rest.iter().any(|&b| b != 0) {
                return Err("the bytes after the pixels are zero".into());
            }
            // Rows below the picture stay dark (section 4.1).
            let per_column = (panel.rows() / 8) as usize;
            let spare = panel.rows() - panel.height;
            let last = !(0xFFu8 >> spare);
            if data
                .iter()
                .skip(per_column - 1)
                .step_by(per_column)
                .any(|b| b & last != 0)
            {
                return Err("the rows below the picture stay dark".into());
            }
            Ok(())
        }
    }
}

pub struct Port {
    hid: Box<dyn HidIo>,
    panel: &'static Panel,
    draw_len: usize,
    turns: Arc<Turns>,
    clock: Arc<dyn Clock>,
    /// The base shows Candela's picture: it keeps the last one until it is handed
    /// back (section 7).
    drawn: bool,
    /// The PC is going to sleep: nothing goes out until the screen is started again.
    asleep: bool,
}

impl Port {
    pub fn new(
        hid: Box<dyn HidIo>,
        panel: &'static Panel,
        draw_len: usize,
        turns: Arc<Turns>,
        clock: Arc<dyn Clock>,
    ) -> Port {
        Port {
            hid,
            panel,
            draw_len,
            turns,
            clock,
            drawn: false,
            asleep: false,
        }
    }

    /// Sends one message, again up to three times when the write fails at once. A
    /// message that timed out isn't sent again: the base may have drawn it
    /// (section 5), and a silent device ends in an error sooner.
    pub fn send(&mut self, report: &Report) -> DeviceResult<()> {
        allowed(self.panel, self.draw_len, report)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        let mut waits = RETRIES.iter();
        loop {
            let sent = {
                let _turn = self.turns.take(Side::Screen);
                match report {
                    Report::Output(m) => self.hid.write(m).and_then(|n| {
                        if n < m.len() {
                            return Err(DeviceError::Io(format!(
                                "only {n} of {} bytes went out",
                                m.len()
                            )));
                        }
                        Ok(())
                    }),
                    Report::Feature(m) => self.hid.send_feature_report(m),
                }
            };
            match (sent, waits.next()) {
                (Err(DeviceError::Io(_)), Some(&wait)) => self.clock.sleep(wait),
                (sent, _) => return sent,
            }
        }
    }

    /// Draws the whole picture: both halves go out even when the first fails
    /// (section 5), unless the base is gone. The first error is returned.
    pub fn draw(&mut self, bits: &Bits) -> DeviceResult<()> {
        if self.asleep {
            return Ok(());
        }
        // Also after an error: a half may have arrived.
        self.drawn = true;
        let mut out = Ok(());
        for half in [Half::Left, Half::Right] {
            let report = Report::Feature(reports::draw(self.panel, bits, half, self.draw_len));
            match self.send(&report) {
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                sent => out = out.and(sent),
            }
        }
        out
    }

    /// Gives the panel back to the base's own screen. Nothing goes out while the PC
    /// goes to sleep: it was handed back then.
    pub fn hand_back(&mut self) -> DeviceResult<()> {
        if self.asleep {
            return Ok(());
        }
        self.send(&Report::Output(HAND_BACK.to_vec()))?;
        self.drawn = false;
        Ok(())
    }

    /// The PC goes to sleep: a picture would stay lit all the while (section 7), so
    /// the panel is handed back and nothing more goes out until [`Port::wake`].
    pub fn sleep(&mut self) -> DeviceResult<()> {
        let sent = if self.drawn { self.hand_back() } else { Ok(()) };
        self.asleep = true;
        sent
    }

    pub fn wake(&mut self) {
        self.asleep = false;
    }

    pub fn asleep(&self) -> bool {
        self.asleep
    }
}
