//! One Candela device per chip whose headers Candela may drive, "Motherboard fans
//! (chip)": its fan channels are the board's headers (7.1 step 4, section 9),
//! pumps with their floor. The same device runs over PawnIO on Windows
//! ([`super::board::LpcBackend`]) and over the hwmon files on Linux
//! ([`super::sysfs::SysfsBackend`]).
//!
//! - **Take-over** (7.3) only when the service first sets a channel, that is
//!   after the user picked a mode for it; one header per step.
//! - **Updates** (7.4): the duty only when it changes, at most once a second, and
//!   only while the previous round showed the header in manual mode. A duty that
//!   comes sooner is kept and written when the second is over (with the next duty
//!   or the next reading), so the newest one always lands.
//! - **Read-back** (7.3.1 step 6, 7.3.2 step 7): within 2 s of the take-over a
//!   round must show the mode still manual and the duty reached (ITE: the duty
//!   register holding it). If the mode isn't manual, or no round shows the duty
//!   by then, the header is handed back and the user told (open question 23).
//!   A take-over write that doesn't read back inside its own hold (open question
//!   42) hands the header back at once.
//! - **Another program** (7.8): once the read-back passed, a managed header whose
//!   mode isn't manual any more, or (ITE) whose duty register changed without
//!   Candela, isn't written again, isn't handed back, and keeps its record.
//!   Before that, 7.3.2 step 7 applies and it is handed back (open question 30).
//!   Either counts only when a second, later round says the same: one wrong read
//!   (the firmware selecting another bank in between) doesn't end control. Until
//!   that round nothing new is written to the header.
//! - A new duty whose write failed may be in the chip anyway: the rounds take it
//!   as well as the last one written, and it is written again with the next round.
//! - **Hand-back** (7.5): on `Hardware`, retried every second for 10 s; then
//!   manual 255 and the record kept. A hand-back that failed isn't final: the header
//!   stays Candela's, every request for it is answered with an error, `Hardware`
//!   tries again, and while not even manual 255 went out the readings try again
//!   every [`STUCK_RETRY`] until it is back or at full speed. A header this device
//!   counts as free but that Candela still holds (a device turned off and on, its
//!   record kept) is handed back on `Hardware` too. When Candela gives up on reading a chip, its
//!   managed headers are handed back too, so none stays at its last duty. `Release` keeps the record and sends only a
//!   duty still waiting for its second (the exit setting, which must not be lost).
//! - **Sleep and wake** (7.7): the service hands the fans back on its suspend
//!   notice (exit settings, then `Release`). `start` after a `stop` waits 3 s and
//!   opens the chip again (7.1, then 7.6 for what is on disk); the headers are
//!   then taken over afresh, with fresh saved bytes, as the service sets them.

use super::headers::{Header, PUMP_FLOOR, Use};
use super::regs::{duty_byte, duty_percent, floor_byte};
use super::{Clock, DRIVER};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanChannel,
    FanReading, FanSet, OutputMode, Rgb, SleepLighting, ZoneInfo,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a take-over has to show its duty (section 8).
pub(crate) const READ_BACK: Duration = Duration::from_secs(2);
/// Hand-backs: retried this often, for this long (7.5).
pub(crate) const RETRY_EVERY: Duration = Duration::from_secs(1);
pub(crate) const RETRY_FOR: Duration = Duration::from_secs(10);
/// Duty writes: at most one a second per header (7.4).
pub(crate) const WRITE_EVERY: Duration = Duration::from_secs(1);
/// After a resume: wait this long before opening the chip again (7.7).
pub(crate) const RESUME_WAIT: Duration = Duration::from_secs(3);
/// A header whose hand-back and full speed both failed: tried again this often.
pub(crate) const STUCK_RETRY: Duration = Duration::from_secs(5);

/// A hand-back that failed (7.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub text: String,
    /// Manual 255 went out: the header runs at full speed.
    pub full: bool,
}

impl Failure {
    pub(crate) fn new(text: impl Into<String>, full: bool) -> Self {
        Self {
            text: text.into(),
            full,
        }
    }
}

/// What the chip shows of the header's duty (for the read-back and 7.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Watch {
    /// Nuvoton: the duty the header runs at now, which must reach the duty.
    DutyNow,
    /// ITE: the duty register itself, which must hold it.
    DutyRegister,
    /// Linux: only the mode (`pwmN_enable`).
    ModeOnly,
}

/// The chip, for the device's name and details.
#[derive(Clone, Debug)]
pub(crate) struct ChipInfo {
    pub name: String,
    pub maker: String,
    /// Part of the device id: the base address (Windows) or the hwmon device (Linux).
    pub key: String,
    pub location: String,
    pub details: Vec<String>,
    pub watch: Watch,
}

/// One header in a round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeaderNow {
    pub rpm: Option<u32>,
    /// 0 to 255.
    pub now: Option<u8>,
    pub manual: Option<bool>,
}

/// The headers as the last round read them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Snapshot {
    /// Increases with every round, so that a round can be told to be newer than a
    /// write.
    pub seq: u64,
    pub headers: Vec<(u8, HeaderNow)>,
}

impl Snapshot {
    pub(crate) fn get(&self, n: u8) -> Option<HeaderNow> {
        self.headers.iter().find(|(h, _)| *h == n).map(|(_, v)| *v)
    }
}

/// What a take-over learned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TakeResult {
    /// The saved bytes are the BIOS's (the header wasn't manual already).
    pub bios: bool,
    /// The duty now, read right after (Nuvoton, G5).
    pub now: Option<u8>,
    /// The mode read back right after (ITE, G9).
    pub manual: Option<bool>,
    /// A write of the take-over read back as something else (open question 42):
    /// what happened. The header is armed and saved, so it is handed back.
    pub read_back: Option<String>,
}

/// The chip under the device.
pub(crate) trait Backend: Send {
    fn chip(&self) -> ChipInfo;
    /// Every header the board wires.
    fn all_headers(&self) -> Vec<Header>;
    /// The headers to show as channels now (10.2 hides some until they show a
    /// speed or a duty change).
    fn headers(&self) -> Vec<Header>;
    /// The last round; with `fresh`, a new one unless the last is recent. `managed`:
    /// the headers Candela set (Linux reads only those).
    fn snapshot(&mut self, fresh: bool, managed: &[u8]) -> Option<Snapshot>;
    fn take_over(&mut self, header: u8, duty: u8, lowest: u8) -> Result<TakeResult, DeviceError>;
    fn set_duty(&mut self, header: u8, duty: u8) -> Result<(), DeviceError>;
    /// 7.5 with its retries and failure path; the record goes when it worked.
    fn hand_back(&mut self, header: u8) -> Result<(), Failure>;
    /// 7.5 once, without the retries, then its failure path: for a header whose
    /// hand-back failed before.
    fn hand_back_once(&mut self, header: u8) -> Result<(), Failure>;
    /// Whether Candela still holds `header` (taken over earlier, its saved setting
    /// kept), though this device counts it as the board's.
    fn held(&mut self, _header: u8) -> bool {
        false
    }
    /// After [`Backend::set_duty`] of `header` failed: why the header must be
    /// handed back, if it must (the EC layout's fan engine didn't take the change,
    /// 7.3.3.1). The other chips: never.
    fn undone(&mut self, _header: u8) -> Option<String> {
        None
    }
    /// After [`Backend::set_duty`] of `header` failed: whether the board or another
    /// program took the header back before anything was written (the EC layout's
    /// manual bit read clear before the request), so Candela stands down (7.8).
    fn taken_back(&mut self, _header: u8) -> bool {
        false
    }
    /// After [`Backend::take_over`] of `header` failed: whether Candela no longer
    /// holds it (nothing written, its record dropped), so its slot is free (a
    /// parked header the board took back).
    fn let_go(&mut self, _header: u8) -> bool {
        false
    }
    /// Why the chip isn't read any more this session, if so.
    fn stopped(&self) -> Option<String> {
        None
    }
    /// 7.1 again (and 7.6), after a resume or a restart.
    fn reopen(&mut self) -> Result<(), DeviceError>;
    /// Lets go of the chip until [`Backend::reopen`].
    fn close(&mut self);
    fn clock(&self) -> Arc<dyn Clock>;
}

/// Runs `once` until it works, every [`RETRY_EVERY`] for [`RETRY_FOR`] (7.5).
pub(crate) fn retry(
    clock: &dyn Clock,
    once: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let start = clock.now();
    loop {
        let e = match once() {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        if clock.now().duration_since(start) >= RETRY_FOR {
            return Err(e);
        }
        clock.sleep(RETRY_EVERY);
    }
}

/// The message of a hand-back that failed for good.
pub(crate) fn failed_message(error: &str, full: Result<(), String>) -> String {
    let full = match full {
        Ok(()) => "it now runs at full speed".to_string(),
        Err(e) => format!("full speed couldn't be set either ({e})"),
    };
    format!(
        "the header couldn't be handed back to the board ({error}); {full}; its saved setting stays on disk for the next start"
    )
}

#[derive(Clone, Debug)]
struct Managed {
    /// The duty last written.
    last: u8,
    /// The duty last asked for: differs from `last` while a write waits for
    /// [`WRITE_EVERY`].
    wanted: u8,
    written: Instant,
    /// The round count when Candela last wrote; only later rounds judge it.
    seq: u64,
    confirm_by: Instant,
    confirmed: bool,
    /// The round that first showed the header as not Candela's any more (not
    /// manual, or an ITE duty Candela didn't write): only a later round saying the
    /// same counts.
    doubt: Option<u64>,
    /// A duty whose write failed: the chip may hold it all the same.
    tried: Option<u8>,
}

#[derive(Clone, Debug)]
enum State {
    /// The board's: nothing sent.
    Free,
    Managed(Managed),
    /// Released while manual (an exit setting that keeps a speed, a pump's by
    /// default: open question 31): nothing sent, the record kept.
    Parked,
    /// Another program or the board took it (7.8), or it didn't take Candela's
    /// duty: not written again this session. The text says why.
    Refused(String),
    /// The hand-back failed (7.5), the record kept: still Candela's. `full`: at
    /// full speed; otherwise tried again from `next` on.
    Failed {
        why: String,
        full: bool,
        next: Instant,
    },
}

struct Slot {
    header: Header,
    lowest: u8,
    seen_rpm: bool,
    state: State,
    /// [`State::Refused`] only because the header's mode went back to automatic:
    /// what the board's firmware does at a wake from sleep (7.7), which Linux
    /// doesn't announce. The next start after a stop takes it again.
    to_auto: bool,
}

impl Slot {
    fn id(&self) -> String {
        format!("header{}", self.header.n)
    }

    fn channel(&self) -> FanChannel {
        match self.header.use_ {
            Use::Pump => FanChannel::pump(self.id(), &self.header.name, PUMP_FLOOR),
            _ => FanChannel::fan(self.id(), &self.header.name, u8::from(self.seen_rpm))
                .with_min_duty(self.header.lowest()),
        }
    }
}

/// The motherboard fan device of one chip.
pub(crate) struct BoardFans {
    info: DeviceInfo,
    backend: Box<dyn Backend>,
    clock: Arc<dyn Clock>,
    watch: Watch,
    slots: Vec<Slot>,
    stopped_before: bool,
    notes: Vec<String>,
}

impl BoardFans {
    pub(crate) fn new(backend: Box<dyn Backend>) -> Self {
        let chip = backend.chip();
        let clock = backend.clock();
        let slots = backend
            .all_headers()
            .into_iter()
            .filter(|h| h.use_ != Use::SpeedOnly)
            .map(|header| {
                let lowest = floor_byte(header.lowest());
                Slot {
                    header,
                    lowest,
                    seen_rpm: false,
                    state: State::Free,
                    to_auto: false,
                }
            })
            .collect();
        Self {
            info: DeviceInfo {
                id: format!("{DRIVER}:{}", chip.key),
                name: format!("Motherboard fans ({})", chip.name),
                vendor: chip.maker.clone(),
                kind: DeviceKind::Motherboard,
                driver: DRIVER.to_string(),
                location: chip.location.clone(),
                serial: None,
                firmware: None,
                product: None,
            },
            backend,
            clock,
            watch: chip.watch,
            slots,
            stopped_before: false,
            notes: Vec::new(),
        }
    }

    fn slot(&self, channel: &str) -> Option<usize> {
        self.slots.iter().position(|s| s.id() == channel)
    }

    fn note(&mut self, i: usize, text: String) {
        let h = &self.slots[i].header;
        let line = format!("{} (header {}): {text}", h.name, h.n);
        // A line already noted isn't logged again (a refusal may come every round).
        if !self.notes.contains(&line) {
            tracing::warn!("{}: {line}", self.info.name);
            self.notes.push(line);
        }
    }

    fn last_seq(&mut self) -> u64 {
        self.backend.snapshot(false, &[]).map_or(0, |s| s.seq)
    }

    fn duty(&mut self, i: usize, percent: f32) -> DeviceResult<()> {
        let n = self.slots[i].header.n;
        let lowest = self.slots[i].lowest;
        let duty = duty_byte(self.slots[i].channel().clamp(percent)).max(lowest);
        let now = self.clock.now();
        match self.slots[i].state.clone() {
            State::Refused(why) => Err(DeviceError::Unsupported(why)),
            // Not "unsupported": the header isn't the board's again.
            State::Failed { why, .. } => Err(DeviceError::Io(why)),
            State::Free | State::Parked => {
                let r = match self.backend.take_over(n, duty, lowest) {
                    Ok(r) => r,
                    Err(e) => {
                        // Nothing written and nothing held any more: Hardware sends
                        // nothing for it.
                        if self.backend.let_go(n) {
                            self.slots[i].state = State::Free;
                        }
                        return Err(e);
                    }
                };
                let seq = self.last_seq();
                if !r.bios {
                    self.note(
                        i,
                        "it was in manual mode already when Candela took it over: the BIOS's setting isn't known, so handing it back restores what was there".into(),
                    );
                }
                self.slots[i].state = State::Managed(Managed {
                    last: duty,
                    wanted: duty,
                    written: now,
                    seq,
                    confirm_by: now + READ_BACK,
                    confirmed: r.now == Some(duty),
                    doubt: None,
                    tried: None,
                });
                if let Some(why) = r.read_back {
                    return Err(self.give_up(i, &format!("a setting didn't hold: {why}")));
                }
                if r.manual == Some(false) {
                    return Err(self.give_up(
                        i,
                        "the board keeps control of this header (it didn't stay in manual mode)",
                    ));
                }
                Ok(())
            }
            State::Managed(mut m) => {
                // 7.4: only while the previous round showed it manual; one round
                // that doesn't holds the duty back until the next one.
                if let Some(snap) = self.backend.snapshot(false, &[])
                    && snap.seq > m.seq
                    && snap.get(n).and_then(|h| h.manual) == Some(false)
                    && Self::gone(&mut m, snap.seq)
                {
                    return Err(self.stand_down(i, true));
                }
                m.wanted = duty;
                self.slots[i].state = State::Managed(m);
                self.flush(i, false)
            }
        }
    }

    /// Writes a managed header's wanted duty if it isn't the one last written:
    /// once [`WRITE_EVERY`] has passed since the last write, or at once with
    /// `now_anyway` (the header is being let go of: its exit duty must land).
    fn flush(&mut self, i: usize, now_anyway: bool) -> DeviceResult<()> {
        let State::Managed(m) = &self.slots[i].state else {
            return Ok(());
        };
        let (wanted, last, written) = (m.wanted, m.last, m.written);
        let now = self.clock.now();
        // After a failed write the chip may hold that duty: the wanted one goes out
        // again even if it is the one last written.
        let sent = wanted == last && m.tried.is_none();
        if sent || !(now_anyway || now.duration_since(written) >= WRITE_EVERY) {
            return Ok(());
        }
        // One round said the header isn't Candela's: wait for the next to say.
        if m.doubt.is_some() && !now_anyway {
            return Ok(());
        }
        let n = self.slots[i].header.n;
        if let Err(e) = self.backend.set_duty(n, wanted) {
            // The lead's decision on a rejected configuration: after its three
            // attempts the header goes back to the board, as after a take-over.
            if let Some(why) = self.backend.undone(n) {
                return Err(self.give_up(i, &format!("a setting didn't hold: {why}")));
            }
            // The manual bit read clear in the write's own hold: believed when a
            // round, or an earlier read, says the same.
            if self.backend.taken_back(n) {
                let seq = self.last_seq();
                if let State::Managed(m) = &mut self.slots[i].state
                    && !Self::gone(m, seq)
                {
                    return Err(e);
                }
                return Err(self.stand_down(i, true));
            }
            // The duty may have reached the chip: the rounds accept it, and it is
            // written again once its second is over.
            if let State::Managed(m) = &mut self.slots[i].state {
                m.tried = Some(wanted);
            }
            return Err(e);
        }
        let seq = self.last_seq();
        if let State::Managed(m) = &mut self.slots[i].state {
            m.last = wanted;
            m.tried = None;
            m.written = now;
            m.seq = seq;
        }
        Ok(())
    }

    /// A round `seq` says the header isn't Candela's any more: whether an earlier
    /// round said so too (the first such round only marks it).
    fn gone(m: &mut Managed, seq: u64) -> bool {
        match m.doubt {
            Some(first) => seq > first,
            None => {
                m.doubt = Some(seq);
                false
            }
        }
    }

    /// The text of [`Self::stand_down`].
    const TAKEN: &str = "another program or the board took this header back; Candela stopped writing it and didn't hand it back (that would undo the other program's choice); its saved setting is kept";

    /// 7.8: someone else has the header now. `to_auto`: all that showed it is the mode,
    /// back to automatic, not another duty.
    fn stand_down(&mut self, i: usize, to_auto: bool) -> DeviceError {
        let why = Self::TAKEN.to_string();
        self.note(i, why.clone());
        self.slots[i].state = State::Refused(why.clone());
        self.slots[i].to_auto = to_auto;
        DeviceError::Unsupported(why)
    }

    /// The read-back failed: hand it back and say why.
    fn give_up(&mut self, i: usize, why: &str) -> DeviceError {
        let n = self.slots[i].header.n;
        match self.backend.hand_back(n) {
            Ok(()) => {
                let text = format!("{why}; Candela handed it back to the board");
                self.note(i, text.clone());
                self.slots[i].state = State::Refused(text.clone());
                DeviceError::Unsupported(text)
            }
            Err(f) => self.failed(i, format!("{why}; {}", f.text), f.full),
        }
    }

    /// A hand-back that failed: the header stays Candela's, and the answer is an
    /// error.
    fn failed(&mut self, i: usize, text: String, full: bool) -> DeviceError {
        self.note(i, text.clone());
        self.slots[i].state = State::Failed {
            why: text.clone(),
            full,
            next: self.clock.now() + STUCK_RETRY,
        };
        DeviceError::Io(text)
    }

    fn hardware(&mut self, i: usize) -> DeviceResult<()> {
        let n = self.slots[i].header.n;
        let once = match &self.slots[i].state {
            State::Managed(_) | State::Parked => false,
            // Tried again, once: its 10 s of tries went by already.
            State::Failed { .. } => true,
            // Taken over before (by this device before it was turned off, say) and
            // still held, its saved setting kept.
            State::Free if self.backend.held(n) => false,
            // 7.8: another program's now; handing back would undo its choice.
            State::Free | State::Refused(_) => return Ok(()),
        };
        let r = if once {
            self.backend.hand_back_once(n)
        } else {
            self.backend.hand_back(n)
        };
        match r {
            Ok(()) => {
                self.slots[i].state = State::Free;
                Ok(())
            }
            Err(f) => Err(self.failed(i, f.text, f.full)),
        }
    }

    /// A header whose hand-back and full speed both failed is tried again every
    /// [`STUCK_RETRY`].
    fn retry_stuck(&mut self) {
        let now = self.clock.now();
        for i in 0..self.slots.len() {
            let State::Failed {
                full: false, next, ..
            } = &self.slots[i].state
            else {
                continue;
            };
            if now < *next {
                continue;
            }
            let n = self.slots[i].header.n;
            match self.backend.hand_back_once(n) {
                Ok(()) => {
                    self.note(i, "it was handed back to the board after all".into());
                    self.slots[i].state = State::Free;
                }
                Err(f) => {
                    let _ = self.failed(i, f.text, f.full);
                }
            }
        }
    }

    /// Judges a fresh round (7.3 read-back, 7.8).
    fn check(&mut self, snap: &Snapshot) {
        let now = self.clock.now();
        for i in 0..self.slots.len() {
            let n = self.slots[i].header.n;
            let Some(h) = snap.get(n) else { continue };
            if h.rpm.is_some_and(|r| r > 0) {
                self.slots[i].seen_rpm = true;
            }
            let State::Managed(m) = &mut self.slots[i].state else {
                continue;
            };
            if snap.seq <= m.seq {
                continue;
            }
            let duty_seen = match self.watch {
                Watch::DutyNow | Watch::DutyRegister => {
                    h.now == Some(m.last) || (h.now.is_some() && h.now == m.tried)
                }
                Watch::ModeOnly => true,
            };
            if !m.confirmed {
                if h.manual == Some(false) {
                    let gone = Self::gone(m, snap.seq);
                    if gone || now >= m.confirm_by {
                        let _ = self.give_up(
                            i,
                            "the board keeps control of this header (its mode didn't stay manual)",
                        );
                    }
                } else if duty_seen && h.manual == Some(true) {
                    m.confirmed = true;
                    m.doubt = None;
                } else if now >= m.confirm_by {
                    let _ =
                        self.give_up(i, "the header didn't take the duty Candela set within 2 s");
                }
            } else if h.manual == Some(false)
                || (self.watch == Watch::DutyRegister && h.now.is_some() && !duty_seen)
            {
                let to_auto = h.manual == Some(false);
                if Self::gone(m, snap.seq) {
                    let _ = self.stand_down(i, to_auto);
                }
            } else {
                m.doubt = None;
            }
        }
    }
}

impl Device for BoardFans {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities {
            output: OutputMode::EffectsOnly,
            keepalive_ms: None,
            notes: Vec::new(),
        }
        .with_note(
            "Experimental: the board's fan headers, through its Super I/O chip. Candela writes a header only after you pick a mode for it, saves what the board had first, and hands it back when you choose Hardware and after a crash, and when Candela stops or the PC goes to sleep if the header's setting for that is Hand back.",
        )
        // Section 12: the makers' programs and other fan programs write the same
        // registers or files.
        .with_note(
            "Only one program should control these headers: not ASUS's FanXpert (Armoury Crate), MSI Center, Gigabyte's tools, FanControl, or fancontrol and CoolerControl on Linux at the same time. A header follows whichever program wrote it last; when another program takes one over, Candela stops writing it and leaves it to that program.",
        );
        caps.notes.extend(self.backend.chip().details);
        caps.notes.extend(self.notes.iter().cloned());
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        if self.stopped_before {
            // 7.7: the chip may have lost its state; open it again after 3 s.
            self.clock.sleep(RESUME_WAIT);
            self.backend.reopen()?;
            // The open handed back what it could from the records (7.6); what is
            // still held is handed back on Hardware. A header the board put back to
            // automatic did what boards do at a wake (7.7 step 4): taken again, with
            // its note gone. One another program set a duty of its own stays its.
            for s in &mut self.slots {
                let woke = matches!(s.state, State::Refused(_)) && s.to_auto;
                if woke {
                    let line = format!("{} (header {}): {}", s.header.name, s.header.n, Self::TAKEN);
                    self.notes.retain(|l| *l != line);
                }
                if woke || matches!(s.state, State::Managed(_) | State::Parked | State::Failed { .. }) {
                    s.state = State::Free;
                    s.to_auto = false;
                }
            }
        }
        Ok(())
    }

    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        let shown = self.backend.headers();
        self.slots
            .iter()
            .filter(|s| shown.iter().any(|h| h.n == s.header.n))
            .map(Slot::channel)
            .collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let Some(i) = self.slot(channel) else {
            return Err(DeviceError::Unsupported(format!(
                "no fan channel {channel}"
            )));
        };
        match set {
            FanSet::Duty(percent) => self.duty(i, percent),
            FanSet::Hardware => self.hardware(i),
            FanSet::Release => {
                // The exit duty may have come within a second of the last write.
                let sent = self.flush(i, true);
                if sent.is_ok() && matches!(self.slots[i].state, State::Managed(_)) {
                    self.slots[i].state = State::Parked;
                }
                sent
            }
        }
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        let managed: Vec<u8> = self
            .slots
            .iter()
            .filter(|s| matches!(s.state, State::Managed(_)))
            .map(|s| s.header.n)
            .collect();
        let snap = self.backend.snapshot(!managed.is_empty(), &managed);
        if let Some(s) = &snap {
            self.check(s);
        }
        // A chip no longer read can't be watched: its fans go back to the board
        // rather than stay at their last duty.
        if let Some(why) = self.backend.stopped() {
            for i in 0..self.slots.len() {
                if matches!(self.slots[i].state, State::Managed(_)) {
                    let _ = self.give_up(i, &format!("the chip is no longer read ({why})"));
                }
            }
        }
        self.retry_stuck();
        // Duties that waited for their second go out now (after the round was
        // judged: a header another program took isn't written again).
        for i in 0..self.slots.len() {
            if let Err(e) = self.flush(i, false) {
                self.note(i, format!("its speed couldn't be set: {e}"));
            }
        }
        let shown = self.backend.headers();
        self.slots
            .iter()
            .filter(|s| shown.iter().any(|h| h.n == s.header.n))
            .map(|s| {
                let h = snap
                    .as_ref()
                    .and_then(|x| x.get(s.header.n))
                    .unwrap_or_default();
                // What Candela sent; none while the board drives the header (the
                // sensor source shows the board's duty).
                let duty = match &s.state {
                    State::Managed(m) => Some(duty_percent(m.last)),
                    _ => None,
                };
                FanReading::new(s.id(), h.rpm, duty)
            })
            .collect()
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("No lighting: these are the board's fan headers.")
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.stopped_before = true;
        let mut left_as_it_is = false;
        for i in 0..self.slots.len() {
            if let Err(e) = self.flush(i, true) {
                self.note(i, format!("its last speed couldn't be set: {e}"));
                left_as_it_is |= matches!(self.slots[i].state, State::Managed(_));
            }
            if matches!(self.slots[i].state, State::Managed(_)) {
                self.slots[i].state = State::Parked;
            }
            left_as_it_is |= matches!(self.slots[i].state, State::Failed { full: false, .. });
        }
        // A header that got neither its last setting nor full speed: the chip stays open,
        // so that the worker's tries while the device is paused (a game runs) reach it.
        // The stop after one that works closes it.
        if !left_as_it_is {
            self.backend.close();
        }
        Ok(())
    }
}
