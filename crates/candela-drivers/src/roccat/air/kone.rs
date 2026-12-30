//! The Kone Pro Air mouse (section 16): three messages, all of 64 bytes, on one
//! collection that answers there too.
//!
//! | Message (rest 00) | What |
//! |---|---|
//! | `10 0A 01 00 00`, `10 0A 01 00 01` | program is there, is gone |
//! | `10 10 0B 00 09 64 64 64 06` + 2 colours | a frame |
//!
//! Which of its two LEDs is left isn't known. The frames may only show while the
//! effect stored in the mouse is the maker's own moving one (16.7): the notes say what
//! to do then, Candela never writes the stored lighting.
//!
//! The first two are answered. For frames the maker's program looks for an answer but
//! doesn't check it, so whether they get one isn't known: silence only counts as a
//! sleeping mouse once a frame was answered (section 14). A still picture goes out
//! again now and then, as on every device; that is also when a sleep is noticed.

use super::{LEN, Talk};
use crate::hid_util::{HidIo, classify};
use crate::read_only::{answer, drain};
use candela_core::{DeviceError, DeviceResult, Rgb, ZoneInfo, ZoneLayout};
use std::sync::atomic::AtomicBool;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Whether Candela lights one of these mice on its cable.
pub(super) static CABLED: AtomicBool = AtomicBool::new(false);

/// Byte 5 of an answer: done. Otherwise byte 6 is an error number.
const DONE: u8 = 0xAC;

/// Section 16.2.
const ANSWER: Duration = Duration::from_millis(50);
/// From any message to the next. Section 16.4 wants it between frames; it covers the
/// 3 and 5 ms before a message too.
const GAP: Duration = Duration::from_millis(30);
/// No frame answered for this long, once one was: the mouse sleeps.
const SILENCE: Duration = Duration::from_secs(1);

/// A message with the 00 hidapi wants in front.
type Message = [u8; LEN + 1];

const fn message(start: &[u8]) -> Message {
    let mut m = [0; LEN + 1];
    let mut i = 0;
    while i < start.len() {
        m[1 + i] = start[i];
        i += 1;
    }
    m
}

const THERE: Message = message(&[0x10, 0x0A, 0x01, 0x00, 0x00]);
const GONE: Message = message(&[0x10, 0x0A, 0x01, 0x00, 0x01]);
/// A frame with both LEDs off.
const FRAME: Message = message(&[0x10, 0x10, 0x0B, 0x00, 0x09, 0x64, 0x64, 0x64, 0x06]);
/// Where a frame's colours are.
const COLOURS: std::ops::Range<usize> = 10..16;

fn frame(leds: &[Rgb]) -> Message {
    let mut m = FRAME;
    for (at, c) in m[COLOURS].chunks_exact_mut(3).zip(leds) {
        at.copy_from_slice(&[c.r, c.g, c.b]);
    }
    m
}

/// The allow-list, asked right before the only write: section 16.3's three messages to
/// the letter, but for a frame's colours. All of 16.5 is refused with everything else.
pub(super) fn allowed(m: &[u8]) -> Result<(), String> {
    let mut dark = m.to_vec();
    if let Some(colours) = dark.get_mut(COLOURS) {
        colours.fill(0);
    }
    if m == THERE || m == GONE || dark == FRAME {
        Ok(())
    } else {
        Err(format!(
            "not one of its messages: {:02X?}",
            &m[..m.len().min(7)]
        ))
    }
}

pub(super) struct Kone<I> {
    io: I,
    zones: [ZoneInfo; 1],
    /// A Start went out: a stop has to say that Candela is gone.
    told: bool,
    /// When the last message had gone out (or the mouse was opened).
    last: Instant,
    /// When a frame was last answered since Start.
    answered: Option<Instant>,
}

impl<I: HidIo> Kone<I> {
    pub(super) fn new(io: I) -> Self {
        let mut leds = ZoneInfo::new("Mouse", 2, ZoneLayout::Linear);
        leds.led_names = vec!["LED 1".into(), "LED 2".into()];
        Self {
            io,
            zones: [leds],
            told: false,
            last: Instant::now(),
            answered: None,
        }
    }

    /// Until the next message may go out.
    fn pause(&self) {
        sleep(GAP.saturating_sub(self.last.elapsed()));
    }

    /// The only write.
    fn send(&mut self, m: &Message) -> DeviceResult<()> {
        allowed(m).map_err(DeviceError::Protocol)?;
        self.pause();
        let sent = self.io.write(m).map(drop).map_err(classify);
        self.last = Instant::now();
        sent
    }

    /// Sends one of the first two, up to `tries` times, until it is answered. `false`:
    /// no answer, or an error, after which it isn't sent again.
    fn ask(&mut self, m: &Message, tries: usize) -> DeviceResult<bool> {
        for _ in 0..tries {
            self.pause();
            drain(&mut self.io)?;
            self.send(m)?;
            let said = answer(&mut self.io, ANSWER, |r| match r {
                [a, b, _, _, _, state, error, ..] if [*a, *b] == m[1..3] => {
                    if *state != DONE {
                        tracing::debug!("Kone Pro Air: error {error:02X}");
                    }
                    Some(*state == DONE)
                }
                _ => None,
            });
            match said {
                Err(DeviceError::Timeout) => {}
                said => return said,
            }
        }
        Ok(false)
    }

    /// Whether the mouse stopped answering frames: looks for the last one's answer.
    fn silent(&mut self) -> DeviceResult<bool> {
        let look = Duration::from_millis(1);
        match answer(&mut self.io, look, |r| {
            r.starts_with(&FRAME[1..3]).then_some(())
        }) {
            Ok(()) => self.answered = Some(Instant::now()),
            Err(DeviceError::Timeout) => {}
            Err(e) => return Err(e),
        }
        drain(&mut self.io)?;
        Ok(self.answered.is_some_and(|t| t.elapsed() >= SILENCE))
    }
}

impl<I: HidIo> Talk for Kone<I> {
    const FPS: f32 = 30.0;
    const NOTES: &'static [&'static str] = &[
        "Untested. Candela saves nothing on the mouse. Close ROCCAT Swarm first.",
        "If the colours don't show, choose Swarm's own moving effect (AIMO) in ROCCAT Swarm once.",
    ];

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn start(&mut self, tries: usize) -> DeviceResult<bool> {
        self.told = true;
        self.answered = None;
        self.ask(&THERE, tries)
    }

    fn frame(&mut self, colours: &[Rgb]) -> DeviceResult<bool> {
        self.pause();
        if self.silent()? {
            return Ok(false);
        }
        self.send(&frame(colours))?;
        Ok(true)
    }

    fn stop(&mut self, tries: usize) -> DeviceResult<()> {
        if std::mem::take(&mut self.told) {
            self.ask(&GONE, tries)?;
        }
        Ok(())
    }
}
