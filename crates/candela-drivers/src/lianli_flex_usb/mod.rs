//! Lian Li's UNI FAN TL, SL-INF, SL and CL FLEX fans, their LCD models and the P28 V2
//! on their own USB cable: the receiver of each group of one to four fans is a USB
//! device (`43A8:0101` to `0107`).
//!
//! **Experimental**, untested on real hardware. Built from the clean-room description
//! [`docs/protocols/lianli-flex.md`](../../../../docs/protocols/lianli-flex.md) alone
//! (the section numbers below are that file's) and Candela's own code. The same fans
//! on an L-Wireless controller are [`crate::lianli_wireless`]'s, which lends this
//! driver their drawings and the order of their LEDs.
//!
//! # Protocol
//!
//! 64-byte messages and replies over the two endpoints of the only interface
//! ([`usb`]). Candela knows four messages ([`wire`]): the version, the status, the
//! duties and the live colours. A reply starts with its message's command; one that
//! starts with another is skipped. Replies to colours aren't waited for, only taken
//! from the receiver after each frame. Neither duties nor colours are saved on it.
//!
//! # What goes out, and when
//!
//! - **Opening** asks for the status, up to three times if no answer comes, and for the
//!   version. **Starting** asks for the status again.
//! - **Colours** follow the lighting, and go out again about every second while it
//!   stands still: on the P28 V2 (`0105`) and the CL FLEX (`0107`) only, where a public
//!   driver streams them (third check). The others get no colours by cable: no zones,
//!   and the gate refuses every colour message. Their lighting stays what the
//!   receiver shows, or comes by radio.
//! - **Fan speed by cable** on the SL-INF FLEX (`0103`), the SL FLEX (`0106`) and the CL
//!   FLEX (`0107`) rests on one public driver that nobody reports having tried, and
//!   L-Connect sends none there (third check); their note says so.
//! - **Fan speed**: nothing before a mode is chosen for the fans. The status is read
//!   once more first, because a fan the receiver isn't known to have gets 0. Then the
//!   duty goes out about every second, and the status is read for the speeds.
//! - **Stopping** gives no lighting back: that would touch what is saved (section 7).
//!   The receiver also keeps the last duty, so the service leaves the fans at the speed
//!   chosen for that, 100 % by default. If it didn't, or that speed wasn't taken,
//!   [`Device::stop`] sends full speed.
//!
//! # Safety
//!
//! - No duty is below the model's floor ([`wire::Group::duty`]), whatever is asked
//!   for. Stopping the fans isn't offered: section 6.1 says to keep to the floor.
//! - [`wire::allowed`], asked right before the only write, refuses everything but the
//!   four messages: a duty below the floor (0 and 6, which hands the fans to the
//!   motherboard, among them), colours on a receiver that gets none by cable or for LEDs
//!   the group doesn't have, SL FLEX colours above their power limit, and all of
//!   section 11.
//! - **An odd status** (other fans than the product id stands for, another number of
//!   them than one to four, no address or another one) ends everything: nobody could
//!   speed the fans up from then on. So those known last get full speed, once: when they
//!   are held at a speed, and when one is asked for while the status is odd, which would
//!   be dropped for good otherwise. So do fans the odd status reports beyond them. Fans
//!   that run too fast harm nothing.
//! - **A low speed outlives the connection**: the receiver keeps it when its cable drops
//!   out. So [`Reach`] remembers, as long as Candela runs, which groups a cable may have
//!   left below full speed, until they take it or are left at the speed chosen for that.
//!   Whoever opens the receiver next ends it where the service can't: beside the radio,
//!   and when the status is odd by then.
//! - When only the number of fans changes, all those there now get the duty, and the
//!   device is opened afresh.
//! - A status that doesn't come costs the speed shown, never the duty: that goes to the
//!   fans known last. A fan added at that very moment gets 0 until the next status that
//!   comes. It is asked for right after the duty, then every five seconds.
//! - A message that fails goes out once more ([`usb`]). A duty that isn't accepted, or not
//!   answered, is an error the service counts; it sends the duty again a second later.
//! - **Fans on the radio too** (section 7): while Candela's L-Wireless controller drives
//!   them, or another program may through a controller, nothing goes out by cable, or both
//!   ways would fight over them. Not even a question does, but the one at the opening:
//!   only its answer says which fans they are. [`Reach`] knows who drives them, and is
//!   asked before anything is sent. If that starts while Candela holds their speed by
//!   cable, they get full speed once, as at a stop: the receiver would keep the last duty
//!   until the radio sends one.
//!
//! Section 14 lists what nobody knows yet; where it matters here, the code says so.

mod usb;
mod wire;

#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::hid_util::HidIo;
use crate::lianli_wireless::{self, REACH, Reach, mac_text};
use candela_core::products::{Drawing, Model as Shape};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanChannel,
    FanReading, FanSet, OutputMode, Rgb, ZoneInfo,
};
use nusb::MaybeFuture;
use std::time::{Duration, Instant};
pub(crate) use wire::Group;
use wire::{LEN, MODELS, Message, Model, Status};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "lianli_flex_usb";

const VENDOR: &str = "Lian Li";
const VID: u16 = 0x43A8;

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// The receivers of section 2.3. They are raw USB, not HID: [`detect`] finds them.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x0101, "UNI FAN TL FLEX (USB cable)"),
    entry(0x0102, "UNI FAN TL LCD FLEX (USB cable)"),
    entry(0x0103, "UNI FAN SL-INF FLEX (USB cable)"),
    entry(0x0104, "UNI FAN SL-INF LCD FLEX (USB cable)"),
    entry(0x0105, "UNI FAN P28 V2 (USB cable)"),
    entry(0x0106, "UNI FAN SL FLEX (USB cable)"),
    entry(0x0107, "UNI FAN CL FLEX (USB cable)"),
];

/// The channel of all a group's fans.
const FANS: &str = "fans";
/// Frames a second. The description names no limit, so no more than the same fans take
/// by radio.
const MAX_FPS: f32 = 20.0;
/// How long a reply may take, and the status (section 8).
const REPLY: Duration = Duration::from_millis(100);
const STATUS_REPLY: Duration = Duration::from_millis(300);
/// How often the status is asked for at the opening.
const TRIES: usize = 3;
/// How long the next status waits after one that didn't come, and the end of a session
/// that starts with an odd one.
const RETRY: Duration = Duration::from_secs(5);
/// The most replies taken after a frame: more than one has messages.
const WAITING: usize = 32;

struct Link<I> {
    io: I,
    /// The fans as the last status had them, which the gate goes by. `None`: not ones
    /// Candela may drive here.
    group: Option<Group>,
}

impl<I: HidIo> Link<I> {
    /// The only write.
    fn send(&mut self, m: &Message) -> DeviceResult<()> {
        wire::allowed(m, self.group.as_ref()).map_err(DeviceError::Protocol)?;
        match self.io.write(m)? {
            LEN => Ok(()),
            n => Err(DeviceError::Io(format!("{n} of {LEN} bytes were sent"))),
        }
    }

    /// Takes the replies that are there, so that they never pile up.
    fn drain(&mut self) -> DeviceResult<()> {
        for _ in 0..WAITING {
            match self.io.read_timeout(&mut [0; LEN], 0) {
                // Nothing there.
                Err(DeviceError::Timeout) => break,
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                // A read that failed is out of the way too. Left there, it would pass for
                // the next message's reply.
                Ok(_) | Err(_) => {}
            }
        }
        Ok(())
    }

    /// Sends `m` and waits for its reply.
    fn ask(&mut self, m: &Message, patience: Duration) -> DeviceResult<Vec<u8>> {
        // An old reply to the same command would be taken for this one's.
        self.drain()?;
        self.send(m)?;
        let deadline = Instant::now() + patience;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let mut buf = [0; LEN];
            let n = self.io.read_timeout(&mut buf, left.as_millis() as i32)?;
            if n > 0 && buf[0] == m[0] {
                return Ok(buf[..n].to_vec());
            }
            if left.is_zero() {
                return Err(DeviceError::Timeout);
            }
        }
    }

    fn status(&mut self) -> DeviceResult<Status> {
        let reply = self.ask(&wire::status_request(), STATUS_REPLY)?;
        Status::parse(&reply).ok_or_else(|| DeviceError::Protocol("an unreadable status".into()))
    }
}

/// The duty Candela holds the fans at.
#[derive(Clone, Copy, Debug)]
struct Held {
    duty: u8,
    /// The receiver said it took it.
    taken: bool,
}

/// The fans on one receiver.
struct FlexFans<I> {
    link: Link<I>,
    info: DeviceInfo,
    shape: Shape,
    /// Who else may drive them.
    reach: &'static Reach,
    /// What it was opened with, which its zones and its fan channel stand for.
    opened: Group,
    /// The fans as the last status that made sense had them.
    known: Group,
    /// The last status of this group.
    status: Status,
    /// The last frame, to be sent again while the lighting stands still.
    frame: Vec<Message>,
    /// `None` while the fans aren't Candela's to run.
    held: Option<Held>,
    /// The status is odd, and the fans got full speed for it.
    raised: bool,
    /// No status is asked for the speeds before this, and an odd one doesn't end the
    /// session.
    read_again: Option<Instant>,
}

impl<I: HidIo> FlexFans<I> {
    /// Asks the receiver what it has and sends nothing else. The error is for the user:
    /// why it is left alone.
    fn connect(
        io: I,
        model: &'static Model,
        location: &str,
        reach: &'static Reach,
    ) -> Result<Self, String> {
        let mut link = Link { io, group: None };
        let mut asked = 1;
        let status = loop {
            match link.status() {
                Ok(status) => break status,
                // A lost answer would keep it shut until the next look for devices.
                Err(e) if asked < TRIES && !matches!(e, DeviceError::Disconnected) => asked += 1,
                Err(e) => return Err(format!("it doesn't say which fans it has ({e})")),
            }
        };
        let group = match status.group(model) {
            Ok(group) => group,
            Err(why) => {
                if let Some(group) = reach.slow(&status.address) {
                    // Nobody else ends that.
                    let group = status.with_added(group);
                    link.group = Some(group);
                    let reply = link.ask(&group.duties(255), REPLY);
                    if reply.is_ok_and(|r| r.get(1) == Some(&0)) {
                        reach.set_slow(&status.address, None);
                    }
                }
                return Err(format!("{why}, so it is left alone"));
            }
        };
        let (product, shape) =
            lianli_wireless::fan_model(status.first_type(), group.fans(), group.right())
                .ok_or("Candela has no drawing of its fans")?;
        // Only shown, so it may be missing: nothing more goes out if others drive them.
        let silent = reach.why_silent(&status.address, &status.controller, Instant::now());
        let version = match silent {
            Some(_) => None,
            None => link.ask(&wire::version_request(), REPLY).ok(),
        };
        let address = mac_text(&status.address);
        let fans = match group.fans() {
            1 => "1 fan".to_string(),
            n => format!("{n} fans"),
        };
        let info = DeviceInfo {
            // By the group's address, which stays the same in another USB port.
            id: format!(
                "{DRIVER}:{VID:04x}:{:04x}:{}",
                model.pid,
                address.replace(':', "")
            ),
            name: format!("{} · {fans} (…{})", model.family.name(), &address[9..]),
            vendor: VENDOR.into(),
            kind: DeviceKind::Fan,
            driver: DRIVER.into(),
            location: location.into(),
            serial: Some(address),
            firmware: version.and_then(|reply| wire::version(&reply)),
            product: Some(product),
        };
        reach.slow_group(&status.address, group);
        link.group = Some(group);
        Ok(Self {
            link,
            info,
            shape,
            reach,
            opened: group,
            known: group,
            status,
            frame: Vec::new(),
            held: None,
            raised: false,
            read_again: None,
        })
    }

    /// Why nothing may go out by cable now.
    fn silent(&self) -> Option<&'static str> {
        let s = &self.status;
        self.reach
            .why_silent(&s.address, &s.controller, Instant::now())
    }

    /// [`Self::silent`], for a caller about to send. A speed held by cable ends with
    /// full speed, as at a stop: the receiver would keep it until a speed comes by
    /// radio, and Candela only sends one there once a mode is chosen for it.
    fn give_way(&mut self) -> DeviceResult<Option<&'static str>> {
        let why = self.silent();
        if why.is_some() {
            if self.slow() {
                self.full()?;
            }
            // The radio may slow them down again.
            self.raised = false;
        }
        Ok(why)
    }

    /// The cable may have left the fans below full speed, this instance or an earlier one.
    fn slow(&self) -> bool {
        self.held.is_some() || self.reach.slow(&self.status.address).is_some()
    }

    /// Reads the status; what goes out from here on follows the fans it reports. If it
    /// is odd that is nothing, so fans held at a speed get full speed first.
    fn look(&mut self) -> DeviceResult<()> {
        let status = self
            .link
            .status()
            .inspect_err(|e| tracing::debug!("{}: no status: {e}", self.info.name))?;
        self.link.group = None;
        if status.address == self.status.address {
            self.link.group = status.group(self.opened.model()).ok();
            self.status = status;
        }
        if let Some(group) = self.link.group {
            self.known = group;
            self.raised = false;
            self.reach.slow_group(&self.status.address, group);
        } else if self.slow()
            && let Err(e) = self.full()
        {
            // They stay held, so every later call tries again.
            tracing::debug!("{}: full speed for an odd status: {e}", self.info.name);
        }
        Ok(())
    }

    /// Full speed for the fans known last, whatever the status says now. Candela is done
    /// with them once they take it.
    fn full(&mut self) -> DeviceResult<()> {
        let all = self.status.with_added(self.known);
        let now = self.link.group.replace(all);
        let full = self.give(all.duty(100.0));
        self.link.group = now;
        if full.is_ok() {
            self.held = None;
            self.raised = now.is_none();
        }
        full
    }

    /// Fails when the receiver has other fans than it was opened with, so the service
    /// opens it afresh.
    fn unchanged(&self) -> DeviceResult<()> {
        if self.link.group == Some(self.opened) {
            Ok(())
        } else {
            Err(DeviceError::Disconnected)
        }
    }

    /// Runs all the fans at `duty`.
    fn give(&mut self, duty: u8) -> DeviceResult<()> {
        let group = self.link.group.ok_or(DeviceError::Disconnected)?;
        // It may get through even if its reply doesn't.
        self.held = Some(Held { duty, taken: false });
        if duty < 255 {
            self.reach.set_slow(&self.status.address, Some(group));
        }
        let reply = self.link.ask(&group.duties(duty), REPLY)?;
        if reply.get(1) != Some(&0) {
            return Err(DeviceError::Protocol(
                "the receiver refused the fan speed".into(),
            ));
        }
        self.held = Some(Held { duty, taken: true });
        if duty == 255 {
            self.reach.set_slow(&self.status.address, None);
        }
        Ok(())
    }

    /// Sends the last frame, if there is one.
    fn show(&mut self) -> DeviceResult<()> {
        if self.give_way()?.is_some() {
            return Ok(());
        }
        if self.link.group.is_none() && self.read_again.is_some_and(|t| Instant::now() < t) {
            // See `start`.
            return Ok(());
        }
        self.unchanged()?;
        for m in &self.frame {
            self.link.send(m)?;
        }
        self.link.drain()
    }
}

impl<I: HidIo> Device for FlexFans<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// None on a receiver that gets no colours by cable.
    fn zones(&self) -> &[ZoneInfo] {
        if self.opened.model().streams {
            &self.shape.zones
        } else {
            &[]
        }
    }

    fn drawing(&self) -> Option<Drawing> {
        self.opened
            .model()
            .streams
            .then(|| self.shape.drawing.clone())
    }

    fn capabilities(&self) -> Capabilities {
        let model = self.opened.model();
        let mut caps = if model.streams {
            Capabilities::live(MAX_FPS)
                // Half of it is the pace of an unchanged frame.
                .with_keepalive(Duration::from_secs(2))
                .with_note("Untested. Nothing is saved on the fans. They probably keep the last colours when Candela stops.")
        } else {
            Capabilities {
                output: OutputMode::EffectsOnly,
                keepalive_ms: None,
                notes: Vec::new(),
            }
            .with_note("Untested. Nothing is saved on the fans.")
            .with_note("No colours by cable: no public driver sends them to these fans.")
        };
        caps = caps.with_note(format!(
            "Fan speed: {} % at least, never stopped.",
            model.lowest
        ));
        if matches!(model.pid, 0x0103 | 0x0106 | 0x0107) {
            caps = caps.with_note(
                "Fan speed by cable: one public driver sets it, and nobody reports having tried it.",
            );
        }
        if model.streams && model.family == lianli_wireless::Family::SlFlex {
            caps = caps.with_note("Very bright colours are dimmed a little, to limit the current.");
        }
        if model.streams && self.status.follows_board {
            caps = caps.with_note(
                "Its lighting follows the motherboard: turn that off in L-Connect to see Candela's colours.",
            );
        }
        caps
    }

    /// Nothing goes out before the first colours but the question which fans there are:
    /// they may have been swapped while it was stopped. Without an answer they count as
    /// the ones known last, as everywhere. A speed still held stays known, so that
    /// [`Self::stop`] ends it whatever happens here.
    fn start(&mut self) -> DeviceResult<()> {
        self.frame.clear();
        self.read_again = None;
        if self.silent().is_some() {
            return Ok(());
        }
        if let Err(e @ DeviceError::Disconnected) = self.look() {
            return Err(e);
        }
        if self.link.group.is_none() {
            // An odd status. Ending here, a speed the user chose would never be asked for,
            // and the fans would keep whatever they had. So the session lasts a little,
            // without colours: what is asked for meanwhile becomes full speed.
            self.read_again = Some(Instant::now() + RETRY);
            return Ok(());
        }
        self.unchanged()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if !self.opened.model().streams {
            // No colours by cable (third check); what a frame checks besides stays.
            return self.show();
        }
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "expected {total} colours, got {}",
                colors.len()
            )));
        }
        let family = self.opened.model().family;
        let bytes = lianli_wireless::fan_bytes(family, colors, self.opened.right());
        self.frame = wire::frame(&bytes);
        self.show()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.show()
    }

    fn warning(&self) -> Option<String> {
        self.silent().map(String::from)
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        // Nothing takes the fans over. Whether the receiver keeps the last duty without
        // power is an open question, so it counts as if it did.
        // Opened, the cable takes a duty at once and says whether the receiver took it;
        // the release sends it again if not: the emergency service rescues the fans with
        // one set (`the_emergency_service_rescues_the_fans_with_one_set`).
        let channel = FanChannel::fan(FANS, "Fans", self.opened.fans())
            .with_min_duty(f32::from(self.opened.model().lowest))
            .without_hand_back()
            .kept_without_power()
            .rescued_by_one_set();
        vec![channel]
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        if channel != FANS {
            return Err(DeviceError::Unsupported(format!(
                "no fan channel {channel}"
            )));
        }
        match set {
            FanSet::Duty(percent) => {
                if let Some(why) = self.give_way()? {
                    return Err(DeviceError::Unsupported(why.into()));
                }
                // Before the first duty, and after an odd status. No answer is no reason
                // to keep the duty back.
                if self.held.is_none() || self.link.group.is_none() {
                    let _ = self.look();
                }
                if self.link.group.is_none() {
                    if !self.raised {
                        self.full()?;
                    }
                    return Err(DeviceError::Disconnected);
                }
                self.give(self.opened.duty(percent))?;
                self.unchanged()
            }
            FanSet::Hardware => Err(DeviceError::Unsupported(
                "nothing would run these fans instead".into(),
            )),
            FanSet::Release => {
                if self.slow() && self.silent().is_some() {
                    // The cable can't speed them up any more, whatever they were to be left at.
                    return self.full();
                }
                // The speed to leave them at goes out once more if it wasn't taken. If it
                // isn't now either (or the status is odd), full speed follows at the stop.
                if let Some(Held { duty, taken: false }) = self.held {
                    self.give(duty)?;
                }
                self.held = None;
                self.reach.set_slow(&self.status.address, None);
                Ok(())
            }
        }
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        let mut rpm = None;
        let due = self.read_again.is_none_or(|t| Instant::now() >= t);
        if self.held.is_some() && due && self.silent().is_none() {
            match self.look() {
                Ok(()) => {
                    self.read_again = None;
                    rpm = self.link.group.and_then(|g| self.status.slowest(&g));
                }
                Err(_) => self.read_again = Some(Instant::now() + RETRY),
            }
        }
        let duty = self.held.filter(|h| h.taken);
        let duty = duty.map(|h| (f32::from(h.duty) * 100.0 / 255.0).round());
        vec![FanReading::new(FANS, rpm, duty)]
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // The service has let go of the fans by now. If it hasn't, or they didn't take
        // the speed for the end, they would keep one nobody watches any more.
        let left = if self.slow() { self.full() } else { Ok(()) };
        self.held = None;
        left
    }
}

/// What [`detect`] found.
#[derive(Default)]
pub struct Detected {
    pub devices: Vec<Found>,
    /// The place of every receiver on USB, opened or not ([`usb_path`]).
    pub present: Vec<String>,
    /// Problems and receivers left alone, for the user.
    pub notes: Vec<String>,
}

/// A receiver that was opened, with its place and ids.
pub struct Found {
    pub path: String,
    pub ids: (u16, u16),
    pub device: Box<dyn Device>,
}

fn model_of(info: &nusb::DeviceInfo) -> Option<&'static Model> {
    MODELS
        .iter()
        .find(|m| (info.vendor_id(), info.product_id()) == (VID, m.pid))
}

/// What Candela does with a receiver, for the lists of supported devices
/// ([`crate::listed`]): the speed of its fans, and their colours only where it gets
/// them by cable ([`Model::streams`]).
pub(crate) fn driven(pid: u16) -> crate::listing::Driven {
    match MODELS.iter().find(|m| m.pid == pid) {
        Some(m) if !m.streams => crate::listing::Driven::Only(&[crate::Control::Fans]),
        _ => crate::listing::Driven::All,
    }
}

/// The place of a receiver Candela drives, as `usb:<vid>:<pid>:<bus>-<ports>`; `None`
/// for any other USB device.
pub fn usb_path(info: &nusb::DeviceInfo) -> Option<String> {
    let model = model_of(info)?;
    let place = lianli_wireless::place(info);
    Some(format!("usb:{VID:04x}:{:04x}:{place}", model.pid))
}

fn receivers() -> Vec<(&'static Model, nusb::DeviceInfo)> {
    match nusb::list_devices().wait() {
        Ok(list) => list.filter_map(|d| Some((model_of(&d)?, d))).collect(),
        Err(e) => {
            tracing::debug!("{DRIVER}: listing USB devices: {e}");
            Vec::new()
        }
    }
}

/// Names of the receivers on USB, for the "found but not opened" list (nothing is
/// opened).
pub fn present() -> Vec<String> {
    receivers()
        .iter()
        .map(|(model, _)| format!("{VENDOR} {} (USB cable)", model.family.name()))
        .collect()
}

/// Finds the receivers on USB and opens those `wanted` takes, by place and ids.
/// Call it after [`lianli_wireless::detect`], which finds out who has the controller.
pub fn detect(wanted: &dyn Fn(&str, (u16, u16)) -> bool) -> Detected {
    let mut out = Detected::default();
    for (model, info) in receivers() {
        let Some(path) = usb_path(&info) else {
            continue;
        };
        out.present.push(path.clone());
        let ids = (VID, model.pid);
        if !wanted(&path, ids) {
            continue;
        }
        let location = lianli_wireless::location(&info);
        let opened = usb::Receiver::open(&info)
            .and_then(|io| FlexFans::connect(io, model, &location, &REACH));
        match opened {
            Ok(device) => out.devices.push(Found {
                path,
                ids,
                device: Box::new(device),
            }),
            Err(why) => {
                let name = model.family.name();
                out.notes
                    .push(format!("{VENDOR} {name} ({location}): {why}"));
            }
        }
    }
    out
}
