//! "Detect connected devices" (attached-device-detection.md 4.5): what the HUE 2
//! family's lighting controllers, the Smart Device (first version) and the Grid+ V3
//! report about what is plugged into them.
//!
//! Only reads. D's accessories are asked for again (`20 03`, a read); fan kinds
//! come from the statuses the device sends by itself, or from the detection Candela
//! ran when it took the fans. Fan detection on request (`60 03`) is never sent for
//! this: it resets every fan's speed (section 11). C's report is its last status:
//! asking again would mean its start messages, which make it run every fan at 40 %
//! while it looks.

use super::models::{self, Lighting, Model, Variant};
use super::variant_c::Strand;
use super::{Nzxt, variant_de};
use crate::hid_util::HidIo;
use candela_core::{
    Attached, AttachedChannel, AttachedDevice, AttachedFan, Detection, DeviceError, DeviceResult,
    FanFound,
};

/// Which devices report what is attached: D's lighting controllers their accessories
/// and fans, the hub its fans, C its fans and the accessories on its LED channel.
pub(super) fn detection(model: &Model) -> Detection {
    match (model.variant, model.lighting) {
        (Variant::D, Lighting::Channels(_)) | (Variant::C | Variant::H, _) => Detection::READS,
        _ => Detection::NONE,
    }
}

/// A fan kind as the status and the detection reply give it: 0 none, 1 DC, 2 PWM.
fn fan_kind(kind: u8) -> FanFound {
    match kind {
        0 => FanFound::Nothing,
        1 => FanFound::ThreePin,
        2 => FanFound::FourPin,
        _ => FanFound::Fan,
    }
}

/// Channel `c`'s accessories in chain order, the same ones in a row counted together.
fn channel(c: usize, ids: &[u8; variant_de::SLOTS]) -> AttachedChannel {
    let mut devices: Vec<AttachedDevice> = Vec::new();
    for &id in ids.iter().filter(|&&id| id != 0) {
        let (name, leds) = match models::find_accessory(id) {
            Some(a) => (a.name.to_string(), a.leds.map(usize::from)),
            None => (format!("accessory {id:02X}"), None),
        };
        match devices.last_mut() {
            Some(last) if last.name == name && last.leds == leds => last.count += 1,
            _ => devices.push(AttachedDevice::new(name, leds)),
        }
    }
    AttachedChannel::of(format!("Channel {}", c + 1), devices)
}

/// What hangs on C's LED channel, one of them.
fn strand_device(strand: Strand, count: u8) -> AttachedDevice {
    let name = match strand {
        Strand::HuePlus => "HUE+ LED strip".to_string(),
        Strand::AerRgb => "Aer RGB fan".to_string(),
        Strand::Unknown(k) => format!("accessory kind {k}"),
    };
    AttachedDevice::new(name, strand.size().map(|(each, _)| each)).times(usize::from(count))
}

impl<I: HidIo> Nzxt<I> {
    pub(super) fn attached(&mut self) -> DeviceResult<Attached> {
        if !detection(self.model).reads {
            return Err(DeviceError::Unsupported(
                "this device can't tell what is plugged into it".into(),
            ));
        }
        // The hub's LED channels aren't lit (part 2, question 30): its fans only.
        let mut found = match self.model.variant {
            Variant::C | Variant::H => Attached::default(),
            _ => self.accessories_now()?,
        };
        // The statuses waiting: they carry the fan kinds.
        self.drain()?;
        match self.model.variant {
            Variant::C => self.report_statuses(&mut found),
            Variant::H => self.fans_h(&mut found),
            _ => self.fans_d(&mut found),
        }
        Ok(found)
    }

    /// D: the accessories on each LED channel, asked for now.
    fn accessories_now(&mut self) -> DeviceResult<Attached> {
        let channels = match self.model.lighting {
            Lighting::Channels(n) => usize::from(n),
            _ => 0,
        };
        let Some(now) = self.read_accessories()? else {
            return Err(DeviceError::Protocol(
                "it didn't say what is plugged into its LED channels: try again".into(),
            ));
        };
        let now = &now[..now.len().min(channels)];
        // A board's channel that reports nothing may hold a plain ARGB strip, which
        // doesn't report itself (part 2, question 26): unknown, not empty.
        let board = self.model.board;
        let mut found = Attached {
            channels: now
                .iter()
                .enumerate()
                .map(|(c, ids)| {
                    if board && ids.iter().all(|&id| id == 0) {
                        AttachedChannel::unknown(format!("Channel {}", c + 1))
                    } else {
                        channel(c, ids)
                    }
                })
                .collect(),
            ..Attached::default()
        };
        let guessed = now
            .iter()
            .flatten()
            .filter_map(|&id| models::find_accessory(id))
            .find(|a| a.guessed);
        if let Some(a) = guessed {
            found.notes.push(format!(
                "The {}'s {} LEDs are a guess: no source gives the count.",
                a.name,
                a.leds.unwrap_or_default()
            ));
        }
        let then = self.accessories.as_deref().map(|a| &a[..a.len().min(channels)]);
        if then != Some(now) {
            found.notes.push(
                "This isn't what it reported when Candela opened it: turn the device off and on \
                 again under Devices to light what it found."
                    .into(),
            );
        }
        Ok(found)
    }

    /// H: the fans of its last status, which it sends by itself.
    fn fans_h(&self, found: &mut Attached) {
        let fans = usize::from(self.model.cooling.fans());
        for (n, c) in self.readings.channels[..fans].iter().enumerate() {
            let kind = if c.at.is_some() { fan_kind(c.kind) } else { FanFound::Detecting };
            found.fans.push(AttachedFan::new(format!("Fan {}", n + 1), kind));
        }
    }

    /// D: the fan kinds of the detection Candela ran when it took the fans, or of the
    /// statuses since (none come before it).
    fn fans_d(&self, found: &mut Attached) {
        let fans = usize::from(self.model.cooling.fans());
        if fans == 0 {
            return;
        }
        let channels = &self.readings.channels[..fans];
        let kinds: Option<Vec<u8>> = match self.fan_types {
            Some(types) => Some(types[..fans].to_vec()),
            None => channels
                .iter()
                .all(|c| c.at.is_some())
                .then(|| channels.iter().map(|c| c.kind).collect()),
        };
        match kinds {
            Some(kinds) => {
                found.fans = kinds
                    .iter()
                    .enumerate()
                    .map(|(n, &k)| AttachedFan::new(format!("Fan {}", n + 1), fan_kind(k)))
                    .collect();
            }
            None => found.notes.push(
                "Its fans show here once one of them is under Candela's fan control: the \
                 controller looks for fans only when asked, and that resets every fan's speed, \
                 so Candela doesn't ask just to show them."
                    .into(),
            ),
        }
    }

    /// C: what its last statuses said, one fan channel per status, the LED channel's
    /// accessories in each.
    fn report_statuses(&self, found: &mut Attached) {
        let fans = usize::from(self.model.cooling.fans());
        let channels = &self.readings.channels[..fans];
        let reported = channels.iter().any(|c| c.at.is_some());
        if reported {
            found.fans = channels
                .iter()
                .enumerate()
                .map(|(n, c)| {
                    let kind = if c.at.is_some() { fan_kind(c.kind) } else { FanFound::Detecting };
                    AttachedFan::new(format!("Fan {}", n + 1), kind)
                })
                .collect();
        }
        if self.model.lighting == Lighting::Chain {
            found.channels.push(match self.readings.strand {
                Some((_, 0)) => AttachedChannel::of("LED channel", Vec::new()),
                Some((strand, count)) => {
                    AttachedChannel::of("LED channel", vec![strand_device(strand, count)])
                }
                None => AttachedChannel::unknown("LED channel"),
            });
        }
        if self.detecting.is_some() || (reported && channels.iter().any(|c| c.at.is_none())) {
            found.notes.push(
                "It is still looking for what is plugged in (every fan at 40 % meanwhile): \
                 detect again in a few seconds."
                    .into(),
            );
        } else if !reported {
            found.notes.push(
                "It says what is plugged in only once it is started, which Candela does when one \
                 of its fans is put under fan control (it then runs every fan at 40 % for a few \
                 seconds while it looks)."
                    .into(),
            );
        } else {
            found.notes.push(
                "It looked for fans and accessories when Candela started it: plug in another, \
                 and turn the device off and on again under Devices to see it."
                    .into(),
            );
        }
    }
}
