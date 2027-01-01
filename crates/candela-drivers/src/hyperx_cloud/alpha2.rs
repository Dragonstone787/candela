//! The Cloud Alpha 2 Wireless, through its base station's controller (section
//! 7.1): link, battery, the audio block and the dial ring.
//!
//! The base answers every request on its interrupt pipe, and also hands Candela
//! the replies to other programs' requests and the acknowledgement of every ring
//! packet: a reply is picked out by its command and sub-command (section 5), and
//! whatever else comes meanwhile is read for its notifications and dropped.

use super::protocol::{self, Alpha2Battery, Alpha2Report, Block};
use super::{
    AWAY, BATTERY_EVERY, Changes, Clock, KEY_LEVEL, KEY_SIDETONE, Meta, NOTE_EXPERIMENTAL,
    NOTE_NGENUITY, NOTE_RULE, PAUSED, RULE_NO_SETTINGS, Timing, checked, device_info, flag, key_of,
    level_option, millis, pause, reading, sidetone_option,
};
use crate::hid_util::{HidIo, classify};
use candela_core::device::Battery;
use candela_core::sensor::{SensorKind, SensorReading};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult, Resend, Rgb,
    SleepLighting, ZoneInfo, ZoneLayout,
};
use serde_json::Value;
use std::time::{Duration, Instant};

/// The base falls back to its own rainbow 1 to 2 s after the last frame: the last
/// frame goes out again at least this often (section 7.1).
const HOLD: Duration = Duration::from_millis(400);
/// At most this many frames a second (section 8).
const MAX_FPS: f32 = 20.0;
/// After a link or audio block request without a valid answer, everything is read
/// again this much later.
const RETRY: Duration = Duration::from_secs(30);
/// The most reports skipped while waiting for one reply: the vendor app's own
/// queries come about 75 times a second.
const MAX_SKIPPED: usize = 512;
/// The most reports read at once when nothing is awaited.
const MAX_DRAIN: usize = 128;

/// The ring's LED positions (section 9): LED 0 at the bottom, clockwise, evenly
/// spaced; in the zone's box, y grows downwards.
fn ring_points() -> Vec<[f32; 2]> {
    (0..protocol::RING_LEDS)
        .map(|i| {
            let a = (i as f32) * std::f32::consts::TAU / protocol::RING_LEDS as f32;
            [0.5 - 0.5 * a.sin(), 0.5 + 0.5 * a.cos()]
        })
        .collect()
}

/// The HID handle and the allow-list in front of it.
pub(crate) struct Port<I: HidIo> {
    pub(crate) io: I,
    /// The audio block read just before: the one block the next packet may write
    /// back. Any packet sent uses it up.
    pub(super) fresh: Option<Block>,
    last_write: Option<Instant>,
    gap: Duration,
    /// Whether the audio block may be written at all ([`Meta::settings`]).
    settings: bool,
}

impl<I: HidIo> Port<I> {
    /// The only write: `p` must pass the allow-list right before it goes out.
    /// `in_frame`: a ring packet after the first of its frame, which goes out
    /// without the gap.
    pub(super) fn send(&mut self, p: &[u8], in_frame: bool) -> DeviceResult<()> {
        let fresh = self.fresh.take().filter(|_| self.settings);
        protocol::alpha2_allowed(p, fresh.as_ref())
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        if !in_frame && let Some(at) = self.last_write {
            pause(self.gap.saturating_sub(at.elapsed()));
        }
        self.io.write(p).map_err(classify)?;
        self.last_write = Some(Instant::now());
        Ok(())
    }

    /// One report, waiting at most `wait`; `None` if none came.
    fn read(&mut self, wait: Duration) -> DeviceResult<Option<Vec<u8>>> {
        let mut buf = vec![0u8; protocol::LEN_64];
        match self.io.read_timeout(&mut buf, millis(wait)).map_err(classify) {
            Ok(n) => {
                buf.truncate(n);
                Ok(Some(buf))
            }
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// The Cloud Alpha 2 Wireless' base station.
pub struct Alpha2<I: HidIo> {
    pub(crate) port: Port<I>,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    timing: Timing,
    clock: Clock,
    started: bool,
    /// Whether the headset is linked to the base, as last heard.
    linked: bool,
    /// Whether the link should be read again (the base said the headset is back).
    reread: bool,
    /// When to read it all again, after a request the base didn't answer.
    retry_at: Option<Instant>,
    battery: Option<Alpha2Battery>,
    /// The last valid audio block, while the headset is linked.
    block: Option<Block>,
    /// The last frame Candela sent, and when.
    frame: Option<[Vec<u8>; 3]>,
    frame_at: Option<Instant>,
    next_battery: Instant,
    changes: Changes,
    /// Requests in a row that got no answer.
    silent: u32,
}

impl<I: HidIo> Alpha2<I> {
    /// Opens the base behind `io` and reads it (section 7.1, "Open").
    pub(crate) fn connect(io: I, meta: Meta, timing: Timing, clock: Clock) -> DeviceResult<Self> {
        let now = clock.now();
        let mut d = Self {
            port: Port {
                io,
                fresh: None,
                last_write: None,
                gap: timing.gap,
                settings: meta.settings,
            },
            info: device_info(meta, "Cloud Alpha 2 Wireless"),
            zones: vec![ZoneInfo::new(
                "Ring",
                protocol::RING_LEDS,
                ZoneLayout::Points {
                    points: ring_points(),
                },
            )],
            timing,
            clock,
            started: false,
            linked: false,
            reread: false,
            retry_at: None,
            battery: None,
            block: None,
            frame: None,
            frame_at: None,
            next_battery: now,
            changes: Changes::default(),
            silent: 0,
        };
        d.read_all()?;
        Ok(d)
    }

    /// Takes what a report says that wasn't asked for: the base's notifications.
    fn notice(&mut self, r: &[u8]) {
        match protocol::alpha2_parse(r) {
            Alpha2Report::Linked(false) => self.gone(),
            Alpha2Report::Linked(true) => {
                if !self.linked {
                    tracing::info!("{}: the headset is back", self.info.name);
                }
                self.reread = true;
            }
            Alpha2Report::Level(pct) if self.linked => {
                if let Some(b) = &mut self.battery {
                    b.percent = pct;
                }
            }
            _ => {}
        }
    }

    /// The headset is off or out of range: battery and audio settings unknown.
    fn gone(&mut self) {
        if self.linked {
            tracing::info!("{}: the headset is off or out of range", self.info.name);
        }
        self.linked = false;
        self.battery = None;
        self.block = None;
        self.changes.clear();
    }

    /// Reads whatever is waiting, for its notifications.
    fn drain(&mut self) -> DeviceResult<()> {
        for _ in 0..MAX_DRAIN {
            match self.port.read(Duration::ZERO)? {
                Some(r) => self.notice(&r),
                None => break,
            }
        }
        Ok(())
    }

    /// Waits up to a second for the report that `pick` takes, reading the others
    /// for their notifications.
    fn wait_for<T>(&mut self, pick: impl Fn(&[u8]) -> Option<T>) -> DeviceResult<Option<T>> {
        let deadline = Instant::now() + self.timing.reply;
        for _ in 0..MAX_SKIPPED {
            let left = deadline.saturating_duration_since(Instant::now());
            let Some(r) = self.port.read(left)? else {
                break;
            };
            if let Some(v) = pick(&r) {
                self.silent = 0;
                return Ok(Some(v));
            }
            self.notice(&r);
        }
        self.silent += 1;
        if self.silent == 2 {
            tracing::warn!(
                "{}: the base doesn't answer; if it was used by another computer or a virtual \
                 machine, unplug it and plug it in again",
                self.info.name
            );
        }
        Ok(None)
    }

    /// Sends one read request and waits for its data reply.
    fn ask(&mut self, cmd: [u8; 2]) -> DeviceResult<Option<Vec<u8>>> {
        self.port.send(&protocol::alpha2_request(cmd), false)?;
        let want = [cmd[0] + 1, cmd[1]];
        self.wait_for(|r| r.starts_with(&want).then(|| r.to_vec()))
    }

    fn read_link(&mut self) -> DeviceResult<()> {
        self.reread = false;
        let reply = self.ask(protocol::ASK_LINK)?.map(|r| protocol::alpha2_parse(&r));
        self.retry_at = reply.is_none().then(|| self.clock.now() + RETRY);
        match reply {
            Some(Alpha2Report::Link(true)) => {
                if !self.linked {
                    tracing::debug!("{}: the headset is linked", self.info.name);
                }
                self.linked = true;
            }
            // No answer: the link is unknown, so nothing is shown or written.
            _ => self.gone(),
        }
        Ok(())
    }

    fn read_battery(&mut self) -> DeviceResult<()> {
        self.next_battery = self.clock.now() + BATTERY_EVERY;
        let reply = self.ask(protocol::ASK_BATTERY)?;
        if let Some(Alpha2Report::Battery(b)) = reply.map(|r| protocol::alpha2_parse(&r)) {
            self.battery = b;
        }
        Ok(())
    }

    /// Reads the audio block; `None` if no valid block came.
    fn read_block(&mut self) -> DeviceResult<Option<Block>> {
        let block = match self.ask(protocol::ASK_BLOCK)?.map(|r| protocol::alpha2_parse(&r)) {
            Some(Alpha2Report::Block(b)) => b,
            _ => None,
        };
        self.block = block;
        Ok(block)
    }

    /// The link, and while the headset is linked its battery and audio block.
    fn read_all(&mut self) -> DeviceResult<()> {
        self.drain()?;
        self.read_link()?;
        if self.linked {
            self.read_battery()?;
            if self.read_block()?.is_none() {
                self.retry_at = Some(self.clock.now() + RETRY);
            }
        }
        Ok(())
    }

    /// Sends one sidetone change (section 7.1, "The user changes the sidetone"):
    /// the block read again just before, only bytes 4 and 5 changed, then read
    /// once more.
    fn write_sidetone(&mut self, on: Option<bool>, level: Option<u8>) -> DeviceResult<()> {
        if !self.linked {
            return Err(DeviceError::Unsupported(AWAY.into()));
        }
        self.drain()?;
        let block = self.read_block()?.ok_or_else(|| {
            DeviceError::Protocol("the base sent no valid audio block; nothing was written".into())
        })?;
        let mut new = block;
        if let Some(on) = on {
            new[protocol::BLOCK_SIDETONE] = u8::from(on);
        }
        if let Some(level) = level {
            new[protocol::BLOCK_LEVEL] = level.min(protocol::ALPHA2_LEVEL_MAX);
        }
        if new == block {
            return Ok(());
        }
        self.port.fresh = Some(block);
        self.port.send(&protocol::alpha2_block_write(&new), false)?;
        let ack = self.wait_for(|r| match protocol::alpha2_parse(r) {
            Alpha2Report::Ack { cmd, sub, accepted } if [cmd, sub] == protocol::WRITE_BLOCK => {
                Some(accepted)
            }
            _ => None,
        })?;
        // Read back what the base has now, whatever the answer was.
        self.read_block()?;
        match ack {
            Some(true) => Ok(()),
            Some(false) => Err(DeviceError::Protocol(
                "the base refused the sidetone change".into(),
            )),
            None => Err(DeviceError::Timeout),
        }
    }

    /// Sends the user's changes that are due; both settings go in one write.
    fn flush(&mut self) -> DeviceResult<()> {
        let due = self.changes.due(self.clock.now());
        if due.is_empty() {
            return Ok(());
        }
        let mut on = None;
        let mut level = None;
        for (key, v) in due {
            match key {
                KEY_SIDETONE => on = v.as_bool(),
                _ => level = v.as_u64().map(|l| l.min(u64::from(protocol::ALPHA2_LEVEL_MAX)) as u8),
            }
        }
        self.write_sidetone(on, level)
    }

    /// The periodic work: notifications, the link when the base says the headset
    /// is back or didn't answer last time, the battery once a minute, the user's
    /// changes.
    fn housekeeping(&mut self) -> DeviceResult<()> {
        self.drain()?;
        if self.reread || self.retry_at.is_some_and(|at| self.clock.now() >= at) {
            self.read_all()?;
        } else if self.linked && self.clock.now() >= self.next_battery {
            self.read_battery()?;
        }
        self.flush()
    }

    fn send_frame(&mut self, packets: &[Vec<u8>; 3]) -> DeviceResult<()> {
        for (i, p) in packets.iter().enumerate() {
            self.port.send(p, i > 0)?;
        }
        self.frame_at = Some(self.clock.now());
        Ok(())
    }
}

impl<I: HidIo> Device for Alpha2<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        // The service calls the keepalive at half of this: every 0.4 s.
        let caps = Capabilities::live(MAX_FPS)
            .with_keepalive(HOLD * 2)
            .with_note(NOTE_EXPERIMENTAL)
            .with_note(
                "The ring shows Candela's colours only while Candela sends them: the base goes \
                 back to its own rainbow about two seconds after Candela stops. The six button \
                 lights and the ring's brightness are kept in the base and Candela never changes \
                 them.",
            )
            .with_note(NOTE_NGENUITY)
            .with_note(
                "The HyperX Alpha 2 dock widget (Omarchy) streams the ring too: with both, the \
                 ring flickers. Stop it to use Candela's colours.",
            );
        if self.port.settings { caps } else { caps.with_note(NOTE_RULE) }
    }

    /// Nothing to set up: the first frame takes the ring over.
    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        let packets = protocol::ring_frame(colors);
        self.send_frame(&packets)?;
        self.frame = Some(packets);
        // The acknowledgements, and anything else waiting, so the queue never fills.
        self.housekeeping()
    }

    /// The last frame again, so the base doesn't fall back to its rainbow.
    fn keepalive(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        let due = self.frame_at.is_none_or(|at| self.clock.now() >= at + HOLD);
        if let Some(packets) = self.frame.clone().filter(|_| due) {
            self.send_frame(&packets)?;
        }
        self.housekeeping()
    }

    fn resend(&self) -> Resend {
        Resend::DEFAULT
    }

    fn options(&self) -> Vec<DeviceOption> {
        if !self.port.settings {
            return Vec::new();
        }
        let block = self.block.filter(|_| self.linked);
        vec![
            sidetone_option(block.map(|b| b[protocol::BLOCK_SIDETONE] == 1)),
            level_option(
                protocol::ALPHA2_LEVEL_MAX,
                "How loud you hear your own voice, 0 to 20.",
                block.map(|b| b[protocol::BLOCK_LEVEL]),
            ),
        ]
    }

    /// A change of the user's goes out at once (a slider at most every half
    /// second, its last value then at the next keepalive), never while the
    /// headset is away or Candela is paused.
    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let key = key_of(key).ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = checked(key, value, Some(protocol::ALPHA2_LEVEL_MAX))?;
        if !self.port.settings {
            return Err(DeviceError::Unsupported(RULE_NO_SETTINGS.into()));
        }
        if !self.started {
            return Err(DeviceError::Unsupported(PAUSED.into()));
        }
        if !self.linked {
            return Err(DeviceError::Unsupported(AWAY.into()));
        }
        if self.block.is_none() {
            return Err(DeviceError::Unsupported(
                "The base sent no valid audio settings, so Candela changes none of them".into(),
            ));
        }
        debug_assert!(key == KEY_SIDETONE || key == KEY_LEVEL);
        self.changes.put(key, value);
        self.flush()
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        self.read_all()
    }

    fn battery(&self) -> Option<Battery> {
        let b = self.battery.filter(|_| self.linked)?;
        Some(Battery {
            percent: b.percent,
            charging: b.charging,
        })
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let info = &self.info;
        let mut v = vec![flag(info, "headset_connected", "Headset connected", self.linked)];
        if !self.linked {
            return v;
        }
        if let Some(b) = self.battery {
            let (celsius, volts) = (f64::from(b.celsius), f64::from(b.millivolts) / 1000.0);
            v.push(reading(
                info,
                "battery_temperature",
                SensorKind::Temperature,
                "Battery temperature",
                celsius,
            ));
            v.push(reading(info, "battery_voltage", SensorKind::Voltage, "Battery voltage", volts));
        }
        if let Some(b) = self.block {
            if let Some(step) = protocol::dial_step(&b) {
                let label = "Game/chat dial (−5 game, +5 chat)";
                // A name of its own: its steps go to ±5, the Alpha S's `chat_mix` to ±8.
                v.push(reading(info, "chat_dial", SensorKind::Other, label, f64::from(step)));
            }
            let preset = f64::from(protocol::eq_preset(&b));
            v.push(reading(info, "eq_preset", SensorKind::Other, "Active EQ preset", preset));
        }
        v
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(
            "The base shows its own rainbow about two seconds after Candela's last frame, so it \
             can't stay dark or lit while the PC sleeps.",
        )
    }

    /// Nothing to hand back: the base shows its rainbow again by itself.
    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        self.frame = None;
        self.frame_at = None;
        self.changes.clear();
        Ok(())
    }
}
