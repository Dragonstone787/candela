//! The emergency service's rescue ([`Device::rescue_fans`]). After Candela crashed or
//! froze, the last duty stays with nothing on the device to raise it (7.5). The
//! emergency service then opens the device afresh (the open of section 7.1,
//! [`super::connect`]), never starts or stops it, and asks each channel Candela had
//! taken over for full speed, or a Kraken channel for its hand-back, pumps first.
//! Only messages normal operation sends go out, in its order (7.2), and no lighting:
//!
//! - **A:** its status, which carries the firmware, if none came at the open (tables
//!   only from firmware 4 on); then both channels' tables together, the pump's
//!   first, as at the first takeover. A channel not asked for gets full speed with
//!   them, and one table counts only with the other.
//! - **B:** the start messages went out at the open. One table per channel asked
//!   for, then the status (asked for on the BZ and the BN, sent by itself on the BX,
//!   whose next one is waited for), which must show the duty. Only a status that
//!   came after the table counts (question 27). Nobody streams the screen here, so
//!   the frame lock a table takes on the streamed Krakens is free (question 28).
//! - **C:** its start reports (the Smart Device V1 had them at the open), then its
//!   first status report, which ends its own detection (7.1); then full speed on
//!   every fan channel, as the start may have changed every duty. Its duty can't be
//!   read back (section 5).
//! - **D, E:** the update interval, fan detection and its answer; then full speed on
//!   every fan channel, as it reset every duty, those it found empty too (a fan it
//!   missed would keep what the detection left it at, question 29); then the status,
//!   which must show the duty on the channels it found.
//! - **H:** the start line went out at the open: one duty per channel asked for (it
//!   changes only that fan), then the status.
//!
//! A device that isn't ready (A without a status, C whose detection hasn't ended, D
//! or E whose detection hasn't answered) fails the channels that wait for it. The
//! duties go out all the same where a start or a detection may already have changed
//! them, and the next try goes on from there: it waits for the status or the answer
//! again, without a new start, and sends again only what that makes necessary, and a
//! Kraken's table whose read-back showed another duty (question 26).
//! Nothing is released afterwards: a Kraken keeps its table and a controller its duty
//! (7.5), and the rescue holds nothing back that a release would send.

use super::cooling::{FULL, Want};
use super::models::{Cooling, Variant};
use super::{C_DETECTION, DRAIN_MAX, FAN, FIRST_STATUS_A, Nzxt, PUMP, REPLY_TRIES, REPLY_WAIT};
use super::{FIRST_STATUS_BX, kept_out, variant_a, variant_b, variant_c, variant_de};
use crate::hid_util::HidIo;
use candela_core::{Device, DeviceError, DeviceResult, FanSet};
use std::time::{Duration, Instant};

/// C: how long a later try waits for a status report, which comes about five times
/// a second (8.1).
const C_STATUS_WAIT: Duration = Duration::from_secs(1);

/// Per channel asked for: whether its rescue worked.
type Done = Vec<(String, DeviceResult<()>)>;

fn no_channel(channel: &str) -> DeviceError {
    DeviceError::Unsupported(format!("no fan channel {channel}"))
}

fn no_release() -> DeviceError {
    DeviceError::Unsupported("a rescue sets full speed or hands back, never lets go".into())
}

/// Each channel asked for fails with `e`, or with its own error.
fn failed<T>(sets: &[(String, FanSet)], asked: &[DeviceResult<T>], e: DeviceError) -> Done {
    sets.iter()
        .zip(asked)
        .map(|((channel, _), a)| {
            let why = a.as_ref().err().unwrap_or(&e).clone();
            (channel.clone(), Err(why))
        })
        .collect()
}

impl<I: HidIo> Nzxt<I> {
    /// See the module's documentation.
    pub(super) fn rescue(&mut self, sets: &[(String, FanSet)]) -> Done {
        match self.model.cooling {
            Cooling::Kraken { .. } => self.rescue_kraken(sets),
            Cooling::Fans(_) => self.rescue_controller(sets),
            Cooling::Off => sets
                .iter()
                .map(|(channel, _)| (channel.clone(), Err(no_channel(channel))))
                .collect(),
        }
    }

    /// A Kraken: a table for each channel asked for (both together on A).
    fn rescue_kraken(&mut self, sets: &[(String, FanSet)]) -> Done {
        let has_fan = self.model.cooling == (Cooling::Kraken { fan: true });
        // Full speed within the channel's limits, or Candela's sloped table for a
        // hand-back: no command brings the cooler's own table back (7.5).
        let asked: Vec<DeviceResult<(usize, Want)>> = sets
            .iter()
            .map(|(channel, set)| {
                let (slot, ch) = match channel.as_str() {
                    "pump" => (PUMP, self.pump_channel()),
                    "fan" if has_fan => (FAN, self.kraken_fan_channel()),
                    _ => return Err(no_channel(channel)),
                };
                match *set {
                    FanSet::Duty(d) => Ok((slot, Want::Flat(ch.clamp(d).round() as u8))),
                    FanSet::Hardware => Ok((slot, Want::Sloped)),
                    FanSet::Release => Err(no_release()),
                }
            })
            .collect();
        let mut wants = [None; 2];
        for &(slot, want) in asked.iter().flatten() {
            wants[slot] = Some(want);
        }
        let tables = self.rescue_tables(wants, has_fan);
        let mut done: Done = sets
            .iter()
            .zip(&asked)
            .map(|((channel, _), a)| {
                let result = match a {
                    Ok((slot, _)) => tables[*slot].clone(),
                    Err(e) => Err(e.clone()),
                };
                (channel.clone(), result)
            })
            .collect();
        // The channels asked for count as managed while their duties are read back:
        // the BZ and BN are asked for their status only then.
        let held = [self.tables[PUMP].want, self.tables[FAN].want];
        for (slot, want) in wants.into_iter().enumerate() {
            if want.is_some() {
                self.tables[slot].want = want;
            }
        }
        // Where a duty is read back, a status after the tables (question 27): the BX's
        // next one, which it sends by itself every 0.5 s; the BZ and BN's answer (a
        // failed read leaves the results as they are).
        let checks = asked
            .iter()
            .any(|a| matches!(a, Ok((slot, Want::Flat(_))) if tables[*slot].is_ok()));
        match self.model.variant {
            Variant::Bx if checks => {
                let deadline = Instant::now() + FIRST_STATUS_BX;
                let _ = self.await_report(variant_b::is_status, deadline, DRAIN_MAX);
            }
            Variant::Bz | Variant::Bn if checks => {
                let _ = self.refresh();
            }
            _ => {}
        }
        let duties: Vec<Option<u8>> = asked
            .iter()
            .map(|a| match a {
                Ok((slot, Want::Flat(d))) if self.heard_since_table(*slot) => Some(*d),
                _ => None,
            })
            .collect();
        self.read_back(sets, &mut done, &duties);
        // A table the read-back doubts goes out again with the next try (question 26).
        for ((_, result), a) in done.iter().zip(&asked) {
            if let Ok((slot, Want::Flat(_))) = a
                && tables[*slot].is_ok()
                && result.is_err()
            {
                self.tables[*slot].doubted = true;
            }
        }
        self.tables[PUMP].want = held[PUMP];
        self.tables[FAN].want = held[FAN];
        done
    }

    /// Whether a status came after the last table `slot` got (B; always on A, whose
    /// duty is read from the table Candela sent).
    fn heard_since_table(&self, slot: usize) -> bool {
        self.tables[slot].sent.is_none_or(|sent| {
            self.readings
                .kraken_at
                .is_some_and(|heard| heard > sent.at)
        })
    }

    /// The tables of a Kraken's rescue, the pump's first: the result for each of its
    /// two channels (one not asked for has nothing to say).
    fn rescue_tables(&mut self, wants: [Option<Want>; 2], has_fan: bool) -> [DeviceResult<()>; 2] {
        let a = self.model.variant == Variant::A;
        if a && !self.a_tables {
            // Its firmware comes with its status (7.1), which may not have come at the
            // open: tables only from firmware 4 on.
            let deadline = Instant::now() + FIRST_STATUS_A;
            if let Err(e) = self.await_report(
                |r| variant_a::parse_status(r).is_some(),
                deadline,
                DRAIN_MAX,
            ) {
                return [Err(e.clone()), Err(e)];
            }
            if !self.a_tables {
                let e = if self.info.firmware.is_some() {
                    DeviceError::Unsupported(
                        "its firmware takes no duty tables (4 or later needed)".into(),
                    )
                } else {
                    DeviceError::Protocol(
                        "it sent no status yet, so its firmware is unknown".into(),
                    )
                };
                return [Err(e.clone()), Err(e)];
            }
        }
        // A: both channels' tables together until both went out (7.2, question 18); a
        // channel not asked for gets full speed, or what it already has from this
        // rescue.
        let together = a && !self.a_joined;
        let now = Instant::now();
        let mut done = [Ok(()), Ok(())];
        for slot in [PUMP, FAN] {
            let want = match wants[slot] {
                Some(want) => want,
                None if together && (slot == PUMP || has_fan) => {
                    self.tables[slot].pacer.has().unwrap_or(Want::Flat(FULL))
                }
                None => continue,
            };
            // A later try goes on from there: a table the cooler already has from this
            // rescue doesn't go out again (except A's, which go together), unless the
            // last read-back showed another duty (question 26).
            let doubted = std::mem::take(&mut self.tables[slot].doubted);
            if together || doubted || self.tables[slot].pacer.has() != Some(want) {
                // A hand-back must go out, as full speed must.
                done[slot] = match self.write_table(slot, want, now, true) {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(kept_out()),
                    Err(e) => Err(e),
                };
            }
        }
        if together {
            match (&done[PUMP], &done[FAN]) {
                (Ok(()), Ok(())) => self.a_joined = true,
                (Err(e), Ok(())) => done[FAN] = Err(e.clone()),
                (Ok(()), Err(e)) => done[PUMP] = Err(e.clone()),
                _ => {}
            }
        }
        done
    }

    /// A fan controller: the start its fans need, then full speed.
    fn rescue_controller(&mut self, sets: &[(String, FanSet)]) -> Done {
        let fans = usize::from(self.model.cooling.fans());
        let asked: Vec<DeviceResult<usize>> = sets
            .iter()
            .map(|(channel, set)| {
                let n = channel
                    .strip_prefix("fan")
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|n| n.checked_sub(1))
                    .filter(|&n| n < fans)
                    .ok_or_else(|| no_channel(channel))?;
                // A hand-back gets full speed too: nothing takes a controller's channel
                // over (7.5). (No record asks for one: these channels can't be handed
                // back.)
                match set {
                    FanSet::Release => Err(no_release()),
                    _ => Ok(n),
                }
            })
            .collect();
        if let Err(e) = self.rescue_start().and_then(|started| self.rescue_wait(started)) {
            return failed(sets, &asked, e);
        }
        // C, D and E: the start or the detection may have changed every fan's duty, so
        // each gets full speed; H's duty message changes only the fan it names.
        let every = self.model.variant != Variant::H;
        let again = std::mem::take(&mut self.resend);
        let mut sent: Vec<Option<DeviceResult<()>>> = vec![None; fans];
        for (n, sent) in sent.iter_mut().enumerate() {
            if !every && !asked.iter().any(|a| matches!(a, Ok(m) if *m == n)) {
                continue;
            }
            // D, E: a channel the detection found empty gets full speed too, where it
            // does nothing; a fan the detection missed would keep what it left it at
            // (question 29).
            let duty = self.rescue_duty(n);
            if !again && self.slots[n].sent == Some(duty) {
                *sent = Some(Ok(()));
                continue;
            }
            let r = if self.model.variant == Variant::C {
                self.port.send(&variant_c::duty(n as u8, duty))
            } else {
                self.port.message(&variant_de::duty(n, duty))
            };
            self.slots[n].sent = r.is_ok().then_some(duty);
            *sent = Some(r);
        }
        let waiting = self.not_ready();
        let mut done: Done = sets
            .iter()
            .zip(&asked)
            .map(|((channel, _), a)| {
                let result = match a {
                    Err(e) => Err(e.clone()),
                    Ok(n) => match sent[*n].clone().unwrap_or(Ok(())) {
                        Ok(()) => waiting.clone().map_or(Ok(()), Err),
                        Err(e) => Err(e),
                    },
                };
                (channel.clone(), result)
            })
            .collect();
        // C's duty can't be read back (section 5): Candela only knows what it sent. Nor
        // can an empty channel's on D and E, which reports none.
        if self.model.variant != Variant::C {
            let duties: Vec<Option<u8>> = asked
                .iter()
                .map(|a| match a {
                    Ok(n) if !self.found_empty(*n) => Some(self.rescue_duty(*n)),
                    _ => None,
                })
                .collect();
            self.read_back(sets, &mut done, &duties);
        }
        done
    }

    /// D, E: fan channel `n` is empty by the detection's answer.
    fn found_empty(&self, n: usize) -> bool {
        matches!(self.model.variant, Variant::D | Variant::E)
            && self.fan_types.is_some_and(|t| t[n] == 0)
    }

    /// Full speed for fan `n` of a controller, within its limits.
    fn rescue_duty(&self, n: usize) -> u8 {
        self.controller_channel(n).clamp(f32::from(FULL)).round() as u8
    }

    /// The start a controller's fans need, unless the open or an earlier try sent it:
    /// C's start reports, D and E's update interval and fan detection, with its
    /// answer, H's start line. Whether it went out now.
    fn rescue_start(&mut self) -> DeviceResult<bool> {
        if self.fans_started {
            return Ok(false);
        }
        match self.model.variant {
            Variant::C => self.start_c()?,
            Variant::H => self.start_hub()?,
            _ => self.detect()?,
        }
        Ok(true)
    }

    /// Waits for what says that the device is ready. C: its first status report since
    /// its start, which ends its own detection (7.1), until the time the detection may
    /// take is up, on a later try a moment. D and E, on a later try: the answer to the
    /// detection that went out, which isn't sent again; coming late, it means that the
    /// detection reset the duties that went out before it, so they go out again.
    fn rescue_wait(&mut self, started: bool) -> DeviceResult<()> {
        match self.model.variant {
            Variant::C => {
                if let Some(since) = self.detecting {
                    let deadline = (since + C_DETECTION).max(Instant::now() + C_STATUS_WAIT);
                    let status = |r: &[u8]| variant_c::parse_status(r).is_some();
                    self.await_report(status, deadline, DRAIN_MAX)?;
                }
            }
            Variant::D | Variant::E if !started && self.fan_types.is_none() => {
                let reply = self.await_report(
                    |r| r.len() >= 2 && r[..2] == [0x61, 0x03],
                    Instant::now() + REPLY_WAIT,
                    REPLY_TRIES,
                )?;
                self.fan_types = reply.as_deref().and_then(variant_de::parse_detection);
                if self.fan_types.is_some() {
                    self.resend = true;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Why a controller isn't ready yet, after [`Self::rescue_wait`].
    fn not_ready(&self) -> Option<DeviceError> {
        let why = match self.model.variant {
            Variant::C if self.detecting.is_some() => {
                "it sent no status since its start, so its own fan detection may not be over"
            }
            Variant::D | Variant::E if self.fan_types.is_none() => {
                "its fan detection hasn't answered"
            }
            _ => return None,
        };
        Some(DeviceError::Protocol(why.into()))
    }

    /// The default rescue's check: a duty the device reads back (from a fresh status;
    /// on A from the table Candela sent) must be the one sent, or the channel fails.
    /// One it can't read leaves the result as it is.
    fn read_back(&mut self, sets: &[(String, FanSet)], done: &mut Done, duties: &[Option<u8>]) {
        let checked = |r: &DeviceResult<()>, d: &Option<u8>| r.is_ok() && d.is_some();
        if !done.iter().zip(duties).any(|((_, r), d)| checked(r, d)) {
            return;
        }
        let readings = self.fan_readings();
        for (((channel, _), (_, result)), duty) in sets.iter().zip(done.iter_mut()).zip(duties) {
            let Some(duty) = duty.filter(|_| result.is_ok()) else {
                continue;
            };
            let got = readings
                .iter()
                .find(|r| r.channel == *channel)
                .and_then(|r| r.duty);
            if let Some(got) = got
                && (got - f32::from(duty)).abs() > 1.0
            {
                *result = Err(DeviceError::Protocol(format!(
                    "it reads {got:.0} %, not {duty} %"
                )));
            }
        }
    }
}
