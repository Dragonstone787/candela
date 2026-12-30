//! Pump and fan speed of the Lian Li Galahad II LCD (`0416:7391`) and Galahad II
//! Vision (`7395`): two fan channels, `pump` and `fans`, of the AIO's lighting device
//! ([`super::lianli_aio_lighting`]), sent over the AIO's shared connection
//! ([`super::lianli_aio`]).
//!
//! **Experimental**, untested on real hardware. The commands are lian-li-linux's
//! (`hydroshift_lcd`, MIT; marked tested on the Galahad II LCD) and FanControl.LianLi's
//! (`Galahad2Protocol`, MIT), which agree:
//! - pump `8A [source, duty %]` and fans `8B [source, duty %]`, as A-commands
//!   (report 1); source 0: the AIO's controller runs the duty, 1: the motherboard
//!   header drives it. Source 1 goes to the pump only (a real `7395` handed its pump
//!   over): no public driver sends it to these AIOs' fans, so the fans have no
//!   hand-back and the allow-list refuses it (third check, `docs/research/lianli.md`
//!   T.7);
//! - the handshake (`81`) reply carries the fan and pump speeds and the coolant
//!   temperature (parsed in [`super::lianli_aio`]); L-Connect asks for it every second.
//!
//! # Safety
//!
//! - The pump never gets less than 50 %, the floor of both
//!   lian-li-linux and FanControl.LianLi; the fans never less than 10 %, L-Connect's
//!   minimum (at 0 % they would still turn, about 300 rpm on the Trinity).
//! - On the sister Galahad II Trinity commanded duties survive a power cut and there
//!   is no thermal failsafe (FanControl.LianLi, on hardware). For the LCD and Vision
//!   no public source says whether they keep a duty: that is known for the Trinity
//!   only, and is assumed here. So a command goes out when it changes (or after the
//!   AIO was reset or the PC woke, and once more when it has settled after a wake),
//!   and an unchanged one again every [`REPEAT`] (third check: the AIO may have
//!   dropped to its own values without Candela noticing; FanControl.LianLi's 15 s is
//!   the slowest any public driver repeats it), never as a fast stream. The service
//!   sends each channel's exit setting when it stops managing it (by default 100 %
//!   for both; the pump may instead go back to the motherboard).
//! - No speed goes out before the AIO has answered a firmware request or a handshake
//!   on its connection ([`AioConn::answered`], third check): until then the channels
//!   say they wait for the cooler.
//! - Changes are thinned out too ([`Side::flush`]): a duty within [`DEADBAND`] of the
//!   one written is not written, and one change follows another only after
//!   [`MIN_INTERVAL`]; the latest wish goes out once that has passed. Safety never
//!   waits: a rise of [`LARGE_RISE`] or more, full speed (the service's critical
//!   override, a stalled pump, a lost sensor), the pump's hand-back to the motherboard, the
//!   first command and the first after an AIO reset go out at once. Nor does the
//!   exit setting: a release first writes the channel's last command if the AIO
//!   doesn't have it yet, however small or soon the change ([`Side::settle`]). While
//!   that can't go out (the AIO is starting, a write failed) the release fails, and
//!   the command stays with the thread, which sends it as soon as it can.
//! - Nothing is sent, and the AIO isn't even opened for fan control, until the
//!   service sets a channel. Then fan control opens (or joins) the AIO's connection
//!   and holds it until both channels are released. Speeds and the coolant
//!   temperature are shown whenever the connection is open anyway (screen or
//!   lighting), without sending anything for them.
//!
//! # Timing
//!
//! A command waits for the AIO's start-up (about 12 s after the AIO is opened, run by
//! a small thread of fan control's own unless the screen or the lighting already
//! did), then goes out at once. While fan control holds the AIO that thread also asks
//! for the status once a second when nobody else did.

use super::lianli_aio::{AioConn, CMD_SET_FAN_SPEED, CMD_SET_PUMP_SPEED, Status};
use crate::clock::Clock;
use candela_core::products::lianli::galahad_ii;
use candela_core::{DeviceError, DeviceResult, FanReading, FanSet, SensorKind, SensorReading};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Channel ids, as the product model lists them
/// ([`galahad_ii::GalahadIi`]'s `fan_channels`).
pub const PUMP: &str = galahad_ii::PUMP_CHANNEL;
pub const FANS: &str = galahad_ii::FANS_CHANNEL;
/// The pump's floor in percent (lian-li-linux and FanControl.LianLi).
pub const PUMP_FLOOR: u8 = galahad_ii::PUMP_FLOOR;
/// The fans' minimum in percent (L-Connect's slider).
pub const FAN_MIN: u8 = galahad_ii::FAN_MIN_DUTY;
const SOURCE_AIO: u8 = 0;
const SOURCE_MOTHERBOARD: u8 = 1;
/// The duty sent with a hand-back to the motherboard. L-Connect sends its curve's
/// duty with source 1 and the AIO probably ignores it; full speed is safe either way.
const HAND_BACK_DUTY: u8 = 100;
/// A status older than this isn't shown (as the screen's readings).
const STATUS_MAX_AGE: Duration = Duration::from_secs(5);
/// While fan control holds the AIO, the status is asked for this often (L-Connect's
/// rate) unless someone else did.
const STATUS_POLL: Duration = Duration::from_secs(1);
/// A duty this close to the one written (in percent points) is not written: the
/// curve's small wanderings don't reach the AIO's memory.
pub const DEADBAND: u8 = 2;
/// The shortest time between two writes to a channel, unless safety says otherwise.
pub const MIN_INTERVAL: Duration = Duration::from_secs(3);
/// A rise of this many percent points (or more) goes out at once.
pub const LARGE_RISE: u8 = 10;
/// An unchanged command goes out again this often (third check).
pub const REPEAT: Duration = Duration::from_secs(15);
/// Why a speed doesn't go out yet.
const WAITING: &str = "waiting for the cooler: it hasn't answered since Candela opened it";

/// Opens or joins the AIO's shared connection.
pub(crate) type Connect = Arc<dyn Fn() -> DeviceResult<AioConn> + Send + Sync>;
/// The AIO's connection if someone holds it open; never opens it.
pub(crate) type Peek = Arc<dyn Fn() -> Option<AioConn> + Send + Sync>;

/// A speed command's payload: `[source, duty %]`.
pub type SpeedPayload = [u8; 2];

/// The AIO's status before it has measured anything: 1.0 °C with both speeds at 0
/// (the screen driver ignores it the same way).
fn placeholder(s: &Status) -> bool {
    s.coolant_temp == 1.0 && s.fan_rpm == 0 && s.pump_rpm == 0
}

/// The command byte of channel `ch` (0 pump, 1 fans).
fn command(ch: usize) -> u8 {
    if ch == 0 {
        CMD_SET_PUMP_SPEED
    } else {
        CMD_SET_FAN_SPEED
    }
}

/// What setting channel `ch` (0 pump, 1 fans) sends; `None` for a release. A duty
/// is rounded and kept at or above the channel's minimum (the pump's floor). Only the
/// pump can be handed back.
pub fn speed_payload(ch: usize, set: FanSet) -> DeviceResult<Option<SpeedPayload>> {
    let min = if ch == 0 { PUMP_FLOOR } else { FAN_MIN };
    Ok(match set {
        FanSet::Duty(d) => {
            let duty = if d.is_nan() {
                100
            } else {
                d.round().clamp(f32::from(min), 100.0) as u8
            };
            Some([SOURCE_AIO, duty])
        }
        FanSet::Hardware if ch == 0 => Some([SOURCE_MOTHERBOARD, HAND_BACK_DUTY]),
        FanSet::Hardware => {
            return Err(DeviceError::Unsupported("the fans can't be handed back".into()));
        }
        FanSet::Release => None,
    })
}

/// Fan control's state, shared with its thread.
struct Side {
    /// The AIO connection while a channel is managed.
    conn: Option<AioConn>,
    /// Per channel (pump, fans): the command Candela wants, while managed.
    want: [Option<SpeedPayload>; 2],
    /// Per channel: the command last written on `conn`, and the connection's epoch
    /// then (after a reset or a wake it is written again).
    written: [Option<(SpeedPayload, u64)>; 2],
    /// Per channel: when that was.
    written_at: [Option<Instant>; 2],
    /// The thread must end.
    stop: bool,
    /// The AIO went away.
    gone: bool,
}

/// Whether `want` must be written now, the AIO having `written` (with the epoch
/// then) since `written_at`; `epoch` is the connection's now ([`AioConn::epoch`]).
fn due(
    want: SpeedPayload,
    written: Option<(SpeedPayload, u64)>,
    written_at: Option<Instant>,
    epoch: u64,
    now: Instant,
) -> bool {
    let Some((have, _)) = written.filter(|w| w.1 == epoch) else {
        return true; // First, or a reset or wake since: the AIO may have lost it.
    };
    if have == want {
        // Again now and then: the AIO may have dropped it unnoticed.
        return written_at.is_none_or(|t| now.saturating_duration_since(t) >= REPEAT);
    }
    if have[0] != want[0] || want[1] == 100 || want[1] >= have[1].saturating_add(LARGE_RISE) {
        return true; // Another source, full speed or a large rise: safety first.
    }
    if want[1].abs_diff(have[1]) < DEADBAND {
        return false;
    }
    written_at.is_none_or(|t| now.saturating_duration_since(t) >= MIN_INTERVAL)
}

impl Side {
    /// Writes each wanted command the AIO should get now (see [`due`]): new, after
    /// an AIO reset, changed by enough and not too soon after the last write, or
    /// unchanged for [`REPEAT`]. What waits is written by a later call (the thread
    /// calls every second). Before the start-up is done, and before the AIO has
    /// answered, nothing is sent.
    fn flush(&mut self, now: Instant) -> DeviceResult<()> {
        let Some(conn) = self.conn.clone() else {
            return Ok(());
        };
        let epoch = conn.epoch();
        for ch in 0..2 {
            let Some(cmd) = self.want[ch] else { continue };
            if !due(cmd, self.written[ch], self.written_at[ch], epoch, now) {
                continue;
            }
            // One that fails may have arrived: nobody knows what the AIO has then, and
            // the wish goes out again even if it is what was written before.
            let had = self.written[ch].take();
            if !conn.send_control(command(ch), &cmd)? {
                self.written[ch] = had;
                return Ok(()); // Not started or not answered yet: the thread sends it then.
            }
            self.written[ch] = Some((cmd, epoch));
            self.written_at[ch] = Some(now);
        }
        Ok(())
    }

    /// Writes channel `ch`'s last command unless the AIO has it, ignoring the
    /// thinning: before a release, so the exit setting (sent just before it) is
    /// never held back for good. Before the start-up is done nothing goes out, which is
    /// an error here: the AIO still runs at the speed from before.
    fn settle(&mut self, ch: usize, now: Instant) -> DeviceResult<()> {
        let (Some(conn), Some(cmd)) = (self.conn.clone(), self.want[ch]) else {
            return Ok(());
        };
        let epoch = conn.epoch();
        if self.written[ch] == Some((cmd, epoch)) {
            return Ok(());
        }
        if !conn.send_control(command(ch), &cmd)? {
            return Err(DeviceError::Io(
                "the AIO is still starting or hasn't answered; its last speed goes out after that".into(),
            ));
        }
        self.written[ch] = Some((cmd, epoch));
        self.written_at[ch] = Some(now);
        Ok(())
    }
}

struct Core {
    side: Mutex<Side>,
    wake: Condvar,
}

impl Core {
    fn lock(&self) -> MutexGuard<'_, Side> {
        self.side.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Fan control's thread: the AIO's start-up when nobody has run it, then the
/// commands that waited for it (for the start-up, or for [`MIN_INTERVAL`]), and a
/// status request once a second when nobody else asked.
fn pace(core: Arc<Core>, conn: AioConn, name: &'static str, clock: Arc<dyn Clock>) {
    let stopped = || core.lock().stop;
    if let Err(e) = conn.initialize(&stopped) {
        if !stopped() {
            tracing::warn!("{name}: AIO start-up failed: {e}");
            core.lock().gone = matches!(e, DeviceError::Disconnected);
        }
        return;
    }
    loop {
        {
            let mut side = core.lock();
            if side.stop {
                return;
            }
            if let Err(e) = side.flush(clock.now()) {
                if matches!(e, DeviceError::Disconnected) {
                    side.gone = true;
                    return;
                }
                tracing::warn!("{name}: speed command failed: {e}");
            }
        }
        if let Err(e) = conn.poll_status(STATUS_POLL) {
            if matches!(e, DeviceError::Disconnected) {
                core.lock().gone = true;
                return;
            }
            tracing::debug!("{name}: status request failed: {e}");
        }
        let side = core.lock();
        if side.stop {
            return;
        }
        drop(
            core.wake
                .wait_timeout(side, STATUS_POLL)
                .unwrap_or_else(|e| e.into_inner()),
        );
    }
}

/// The pump and fan channels of one Galahad II LCD or Vision.
pub(crate) struct AioFans {
    /// The AIO's name, for logs and as the coolant sensor's hardware.
    name: &'static str,
    /// The coolant sensor's id.
    sensor_id: String,
    clock: Arc<dyn Clock>,
    connect: Connect,
    peek: Peek,
    core: Arc<Core>,
    pacer: Option<JoinHandle<()>>,
    /// Run the thread (tests step it with `tick` instead).
    pub(crate) threaded: bool,
}

impl AioFans {
    /// `device_id`: the lighting device's id, which the coolant sensor's id starts with.
    pub(crate) fn new(
        name: &'static str,
        device_id: &str,
        clock: Arc<dyn Clock>,
        connect: Connect,
        peek: Peek,
    ) -> Self {
        Self {
            name,
            sensor_id: format!("{device_id}/coolant"),
            clock,
            connect,
            peek,
            core: Arc::new(Core {
                side: Mutex::new(Side {
                    conn: None,
                    want: [None; 2],
                    written: [None; 2],
                    written_at: [None; 2],
                    stop: false,
                    gone: false,
                }),
                wake: Condvar::new(),
            }),
            pacer: None,
            threaded: true,
        }
    }

    /// Sets a channel: opens or joins the AIO for the first one, writes the command
    /// at once when the AIO has started (otherwise its thread sends it when it has),
    /// and lets go of the AIO once both are released.
    pub(crate) fn set(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let ch = match channel {
            PUMP => 0,
            FANS => 1,
            _ => {
                return Err(DeviceError::Unsupported(format!(
                    "no fan channel {channel}"
                )));
            }
        };
        let Some(cmd) = speed_payload(ch, set)? else {
            return self.release(ch);
        };
        if self.core.lock().conn.is_none() {
            self.open()?;
        }
        let mut side = self.core.lock();
        if side.gone {
            return Err(DeviceError::Disconnected);
        }
        side.want[ch] = Some(cmd);
        let result = side.flush(self.clock.now());
        side.gone |= matches!(result, Err(DeviceError::Disconnected));
        let waiting = !side.conn.as_ref().is_some_and(AioConn::answered);
        drop(side);
        self.core.wake.notify_all();
        match result {
            // Kept: the thread sends it once the AIO has answered.
            Ok(()) if waiting => Err(DeviceError::Unsupported(WAITING.into())),
            r => r,
        }
    }

    fn open(&mut self) -> DeviceResult<()> {
        let conn = (self.connect)()?;
        {
            let mut side = self.core.lock();
            side.conn = Some(conn.clone());
            side.written = [None; 2];
            side.written_at = [None; 2];
            side.stop = false;
            side.gone = false;
        }
        if self.threaded {
            let (core, name, clock) = (Arc::clone(&self.core), self.name, Arc::clone(&self.clock));
            let spawned = std::thread::Builder::new()
                .name(format!("aio-fans-{name}"))
                .spawn(move || pace(core, conn, name, clock));
            match spawned {
                Ok(t) => self.pacer = Some(t),
                Err(e) => {
                    self.close();
                    return Err(DeviceError::Io(format!("cannot start the fan thread: {e}")));
                }
            }
        }
        Ok(())
    }

    /// Ends the thread and lets go of the connection (the AIO closes unless screen
    /// or lighting holds it). Sends nothing; commands that never went out are dropped.
    fn close(&mut self) {
        self.core.lock().stop = true;
        self.core.wake.notify_all();
        if let Some(t) = self.pacer.take() {
            let _ = t.join();
        }
        let mut side = self.core.lock();
        side.conn = None;
        side.want = [None; 2];
        side.written = [None; 2];
        side.written_at = [None; 2];
        side.stop = false;
        side.gone = false;
    }

    /// Lets go of channel `ch` after writing its last command (the exit setting)
    /// if it still waited. If that fails the channel is kept, for the thread to send the
    /// command and the service to ask again, unless nothing goes through this
    /// connection any more (a write that hung closes it too).
    fn release(&mut self, ch: usize) -> DeviceResult<()> {
        let mut side = self.core.lock();
        let settled = side.settle(ch, self.clock.now());
        side.gone |= matches!(settled, Err(DeviceError::Disconnected | DeviceError::Timeout));
        if settled.is_err() && !side.gone {
            return settled;
        }
        side.want[ch] = None;
        side.written[ch] = None;
        side.written_at[ch] = None;
        let idle = side.want.iter().all(Option::is_none);
        drop(side);
        if idle {
            self.close();
        }
        settled
    }

    /// The latest status from whichever connection is open (fan control's, the
    /// lighting's `lighting`, or the screen's, found without opening anything), if
    /// it is recent.
    fn status(&self, lighting: Option<AioConn>) -> Option<Status> {
        let own = self.core.lock().conn.clone();
        let conn = own.or(lighting).or_else(|| (self.peek)())?;
        let s = conn.status()?;
        (self.clock.now().saturating_duration_since(s.at) <= STATUS_MAX_AGE).then_some(s)
    }

    /// Speeds from the latest status (none from the start-up placeholder, so it can't
    /// pass for a stopped pump), and the duty each channel was last set to (none
    /// while the motherboard drives it).
    pub(crate) fn readings(&self, lighting: Option<AioConn>) -> Vec<FanReading> {
        let status = self.status(lighting).filter(|s| !placeholder(s));
        let side = self.core.lock();
        let duty = |ch: usize| {
            side.written[ch]
                .filter(|(cmd, _)| cmd[0] == SOURCE_AIO)
                .map(|(cmd, _)| f32::from(cmd[1]))
        };
        vec![
            FanReading::new(
                PUMP,
                status.as_ref().map(|s| u32::from(s.pump_rpm)),
                duty(0),
            ),
            FanReading::new(FANS, status.as_ref().map(|s| u32::from(s.fan_rpm)), duty(1)),
        ]
    }

    /// The coolant temperature from the latest status, when it is valid.
    pub(crate) fn sensors(&self, lighting: Option<AioConn>) -> Vec<SensorReading> {
        let Some(s) = self.status(lighting) else {
            return Vec::new();
        };
        if !s.coolant_valid || s.coolant_temp <= 0.0 || placeholder(&s) {
            return Vec::new();
        }
        let celsius = (f64::from(s.coolant_temp) * 10.0).round() / 10.0;
        vec![SensorReading::new(
            self.sensor_id.clone(),
            self.name,
            SensorKind::Temperature,
            "Coolant",
            celsius,
        )]
    }

    /// One step of the thread, for tests that don't run it: the start-up if it
    /// isn't done, the commands that waited, a status request.
    #[cfg(test)]
    pub(crate) fn tick(&mut self) -> DeviceResult<()> {
        let conn = self.core.lock().conn.clone();
        let Some(conn) = conn else {
            return Ok(());
        };
        conn.initialize(&|| false)?;
        self.core.lock().flush(self.clock.now())?;
        conn.poll_status(STATUS_POLL)
    }
}

impl Drop for AioFans {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::lianli_aio::testing::{answering, connect_mock};
    use crate::drivers::lianli_aio::{
        self, A_HEADER, A_LEN, CMD_GET_FIRMWARE, CMD_HANDSHAKE, REPORT_A, a_command,
    };
    use crate::transport::mock::MockBus;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Rig {
        bus: MockBus,
        opens: Arc<AtomicUsize>,
        key: String,
    }

    impl Rig {
        fn new(key: &str) -> Self {
            let bus = MockBus::new();
            answering(&bus);
            Self {
                bus,
                opens: Arc::new(AtomicUsize::new(0)),
                key: format!("test:fans:{key}"),
            }
        }

        fn fans(&self) -> AioFans {
            let (bus, key, opens) = (self.bus.clone(), self.key.clone(), Arc::clone(&self.opens));
            let connect: Connect = Arc::new(move || connect_mock(&key, &bus, &opens));
            let key = self.key.clone();
            let peek: Peek = Arc::new(move || lianli_aio::existing(&key));
            let mut f = AioFans::new(
                "Galahad II LCD",
                "lianli_aio:0416:7391:test",
                self.bus.clock(),
                connect,
                peek,
            );
            f.threaded = false;
            f
        }

        fn opens(&self) -> usize {
            self.opens.load(Ordering::SeqCst)
        }

        /// The speed commands written, as `(command, payload)`.
        fn speed_writes(&self) -> Vec<(u8, Vec<u8>)> {
            self.bus
                .hid_writes()
                .iter()
                .filter(|w| {
                    w[0] == REPORT_A && matches!(w[1], CMD_SET_PUMP_SPEED | CMD_SET_FAN_SPEED)
                })
                .map(|w| (w[1], w[A_HEADER..A_HEADER + w[5] as usize].to_vec()))
                .collect()
        }
    }

    /// Before the AIO has answered, a speed is kept but not sent, and the channel
    /// says why (third check).
    #[track_caller]
    fn waiting(r: DeviceResult<()>) {
        assert!(matches!(&r, Err(DeviceError::Unsupported(m)) if m == WAITING), "{r:?}");
    }

    #[test]
    fn speed_commands_are_byte_exact() {
        assert_eq!(speed_payload(0, FanSet::Duty(70.4)).unwrap(), Some([0, 70]));
        assert_eq!(speed_payload(1, FanSet::Duty(35.5)).unwrap(), Some([0, 36]));
        // The pump never below 50 %, the fans never below 10 %, nothing above 100 %.
        assert_eq!(speed_payload(0, FanSet::Duty(20.0)).unwrap(), Some([0, 50]));
        assert_eq!(speed_payload(0, FanSet::Duty(-5.0)).unwrap(), Some([0, 50]));
        assert_eq!(speed_payload(1, FanSet::Duty(0.0)).unwrap(), Some([0, 10]));
        assert_eq!(speed_payload(1, FanSet::Duty(250.0)).unwrap(), Some([0, 100]));
        assert_eq!(speed_payload(0, FanSet::Duty(f32::NAN)).unwrap(), Some([0, 100]));
        // Hand-back: source 1 (the motherboard header), full speed as the duty byte.
        assert_eq!(speed_payload(0, FanSet::Hardware).unwrap(), Some([1, 100]));
        // Not for the fans: no public driver sends source 1 there (third check).
        assert!(matches!(speed_payload(1, FanSet::Hardware), Err(DeviceError::Unsupported(_))));
        assert_eq!(speed_payload(1, FanSet::Release).unwrap(), None);
        // The whole report: report 1, the command, the length, then the payload.
        let report = a_command(CMD_SET_PUMP_SPEED, &[0, 70]);
        assert_eq!(report.len(), A_LEN);
        assert_eq!(
            &report[..8],
            &[0x01, 0x8A, 0x00, 0x00, 0x00, 0x02, 0x00, 0x46]
        );
        assert!(report[8..].iter().all(|b| *b == 0));
        assert_eq!(
            &a_command(CMD_SET_FAN_SPEED, &[1, 100])[..8],
            &[0x01, 0x8B, 0, 0, 0, 2, 1, 100]
        );
    }

    #[test]
    fn the_handshake_reply_carries_speeds_and_coolant() {
        // A real Galahad II Vision's reply (FanControl.LianLi): fan 0, pump 2910 rpm, 21.6 °C.
        let r = [
            0x01, 0x81, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x0b, 0x5e, 0x01, 0x15, 0x06,
        ];
        let s = lianli_aio::parse_status(&r, std::time::Instant::now()).unwrap();
        assert_eq!((s.fan_rpm, s.pump_rpm, s.coolant_valid), (0, 2910, true));
        assert!((s.coolant_temp - 21.6).abs() < 1e-4);
    }

    #[test]
    fn nothing_is_opened_or_sent_until_a_channel_is_set() {
        let rig = Rig::new("hands_off");
        let fans = rig.fans();
        for _ in 0..5 {
            let r = fans.readings(None);
            assert!(r.iter().all(|r| r.rpm.is_none() && r.duty.is_none()));
            assert!(fans.sensors(None).is_empty());
        }
        drop(fans);
        assert_eq!(rig.opens(), 0);
        assert!(rig.bus.hid_writes().is_empty());
    }

    /// Third check (T.7): no speed before the AIO has answered once (`81` or `86`).
    /// Until then the channel says it waits, and the wanted speed is kept.
    #[test]
    fn an_aio_that_doesnt_answer_gets_no_speed() {
        let rig = Rig::new("silent");
        rig.bus.respond(|_| vec![]);
        let mut fans = rig.fans();
        waiting(fans.set(PUMP, FanSet::Duty(70.0)));
        for _ in 0..40 {
            let _ = fans.tick();
            rig.bus.clock().sleep(Duration::from_secs(2));
            waiting(fans.set(PUMP, FanSet::Duty(70.0)));
        }
        assert!(!rig.bus.hid_writes().is_empty(), "it was asked");
        assert!(rig.speed_writes().is_empty(), "no speed without an answer");
        assert_eq!(fans.readings(None)[0].duty, None, "nothing was set");
        // It answers: the kept speed goes out, and later ones at once.
        answering(&rig.bus);
        let _ = fans.tick();
        fans.tick().unwrap();
        assert_eq!(rig.speed_writes(), vec![(CMD_SET_PUMP_SPEED, vec![0, 70])]);
        fans.set(PUMP, FanSet::Duty(90.0)).unwrap();
        assert_eq!(rig.speed_writes()[1..], [(CMD_SET_PUMP_SPEED, vec![0, 90])]);
    }

    #[test]
    fn a_duty_waits_for_the_start_up_then_goes_out_once() {
        let rig = Rig::new("start_up");
        let mut fans = rig.fans();
        waiting(fans.set(PUMP, FanSet::Duty(70.0)));
        assert_eq!(rig.opens(), 1, "the first managed channel opens the AIO");
        assert!(
            rig.bus.hid_writes().is_empty(),
            "nothing before the start-up"
        );
        waiting(fans.set(PUMP, FanSet::Duty(65.0)));

        fans.tick().unwrap(); // The start-up, the newest command, a status request.
        let cmds: Vec<u8> = rig.bus.hid_writes().iter().map(|w| w[1]).collect();
        // The start-up's handshake is 2 s old by then, so a fresh one follows.
        assert_eq!(
            cmds,
            vec![
                CMD_GET_FIRMWARE,
                CMD_HANDSHAKE,
                CMD_SET_PUMP_SPEED,
                CMD_HANDSHAKE
            ]
        );
        assert_eq!(rig.speed_writes(), vec![(CMD_SET_PUMP_SPEED, vec![0, 65])]);

        // Once started, a change goes out at once; an unchanged one not at all.
        rig.bus.clear_events();
        fans.set(PUMP, FanSet::Duty(65.0)).unwrap();
        fans.set(FANS, FanSet::Duty(40.0)).unwrap();
        fans.set(PUMP, FanSet::Duty(80.0)).unwrap();
        fans.set(PUMP, FanSet::Duty(80.2)).unwrap();
        assert_eq!(
            rig.speed_writes(),
            vec![
                (CMD_SET_FAN_SPEED, vec![0, 40]),
                (CMD_SET_PUMP_SPEED, vec![0, 80])
            ]
        );
        for _ in 0..7 {
            fans.tick().unwrap();
            rig.bus.clock().sleep(Duration::from_secs(2));
        }
        assert_eq!(
            rig.speed_writes().len(),
            2,
            "no stream of unchanged commands"
        );
        // Unchanged, both go out again every 15 s (third check), in case the AIO
        // lost one.
        rig.bus.clock().sleep(REPEAT - Duration::from_secs(14));
        fans.tick().unwrap();
        assert_eq!(
            rig.speed_writes()[2..],
            [(CMD_SET_PUMP_SPEED, vec![0, 80]), (CMD_SET_FAN_SPEED, vec![0, 40])]
        );

        // After the AIO was reset (the screen's recovery) both go out again.
        rig.bus.clear_events();
        lianli_aio::existing(&rig.key).unwrap().note_reset();
        fans.tick().unwrap();
        assert_eq!(
            rig.speed_writes(),
            vec![
                (CMD_SET_PUMP_SPEED, vec![0, 80]),
                (CMD_SET_FAN_SPEED, vec![0, 40])
            ]
        );
    }

    #[test]
    fn after_a_wake_the_speeds_go_out_at_once_and_again_when_the_aio_settled() {
        let rig = Rig::new("wake");
        let mut fans = rig.fans();
        waiting(fans.set(PUMP, FanSet::Duty(70.0)));
        fans.tick().unwrap();
        rig.bus.clear_events();
        lianli_aio::woke_where(|k| k == rig.key);
        let t0 = rig.bus.elapsed();
        let speed = (CMD_SET_PUMP_SPEED, vec![0, 70]);
        for _ in 0..60 {
            fans.set(PUMP, FanSet::Duty(70.0)).unwrap();
            let since = rig.bus.elapsed() - t0;
            // Once at the wake, again when the AIO settled, then every 15 s.
            let n = match since.checked_sub(lianli_aio::WAKE_SETTLE) {
                None => 1,
                Some(after) => 2 + (after.as_secs() / REPEAT.as_secs()) as usize,
            };
            assert_eq!(rig.speed_writes(), vec![speed.clone(); n], "{since:?} after the wake");
            rig.bus.clock().sleep(Duration::from_secs(1));
        }
    }

    #[test]
    fn a_dead_handle_ends_fan_control_so_it_opens_a_fresh_one() {
        let rig = Rig::new("dead_handle");
        let screen = connect_mock(&rig.key, &rig.bus, &rig.opens).unwrap();
        let mut fans = rig.fans();
        waiting(fans.set(PUMP, FanSet::Duty(60.0)));
        fans.tick().unwrap();
        rig.bus.fail_hid_writes(1, crate::transport::mock::Fail::Timeout);
        assert!(fans.set(PUMP, FanSet::Duty(100.0)).is_err());
        assert!(matches!(fans.set(PUMP, FanSet::Duty(100.0)), Err(DeviceError::Disconnected)));
        // The service opens the device again, while the screen still holds the old
        // connection.
        drop(fans);
        let mut fans = rig.fans();
        waiting(fans.set(PUMP, FanSet::Duty(100.0)));
        assert_eq!(rig.opens(), 2);
        rig.bus.clear_events();
        fans.tick().unwrap();
        assert_eq!(rig.speed_writes(), vec![(CMD_SET_PUMP_SPEED, vec![0, 100])]);
        drop(screen);
    }

    /// A write that reports an error may have arrived: the speed from before goes out
    /// again when it is wanted again.
    #[test]
    fn after_a_failed_write_the_old_speed_goes_out_again() {
        let rig = Rig::new("failed_write");
        let mut fans = rig.fans();
        waiting(fans.set(PUMP, FanSet::Duty(80.0)));
        fans.tick().unwrap();
        rig.bus.fail_hid_writes(1, crate::transport::mock::Fail::Stall);
        assert!(fans.set(PUMP, FanSet::Hardware).is_err());
        rig.bus.clear_events();
        fans.set(PUMP, FanSet::Duty(80.0)).unwrap();
        assert_eq!(rig.speed_writes(), vec![(CMD_SET_PUMP_SPEED, vec![0, 80])]);
    }

    #[test]
    fn what_goes_out_at_once_and_what_waits() {
        let t0 = Instant::now();
        let soon = t0 + Duration::from_secs(1);
        let later = t0 + MIN_INTERVAL;
        let had = |duty: u8| Some(([SOURCE_AIO, duty], 0u64));
        let due_at = |want: u8, have: u8, now: Instant| due([SOURCE_AIO, want], had(have), Some(t0), 0, now);
        // The first command, and the first after a reset, at once.
        assert!(due([SOURCE_AIO, 50], None, None, 0, t0));
        assert!(due([SOURCE_AIO, 50], had(50), Some(t0), 1, soon), "the AIO was reset since");
        // Unchanged, or within the deadband: never.
        assert!(!due_at(50, 50, later));
        assert!(!due_at(51, 50, later) && !due_at(49, 50, later));
        // Outside the deadband: once the minimum interval has passed.
        assert!(!due_at(53, 50, soon) && due_at(53, 50, later));
        assert!(!due_at(40, 50, soon) && due_at(40, 50, later), "falls wait");
        // Safety never waits: a large rise, full speed, a hand-back.
        assert!(due_at(60, 50, soon), "a rise of {LARGE_RISE} points");
        assert!(due_at(100, 95, soon), "full speed");
        assert!(due([SOURCE_MOTHERBOARD, 100], had(50), Some(t0), 0, soon));
    }

    #[test]
    fn small_changes_are_thinned_out_and_safety_goes_out_at_once() {
        let rig = Rig::new("thinned");
        let mut fans = rig.fans();
        let clock = rig.bus.clock();
        waiting(fans.set(PUMP, FanSet::Duty(60.0)));
        fans.tick().unwrap(); // The start-up, then 60 % goes out.
        assert_eq!(rig.speed_writes(), vec![(CMD_SET_PUMP_SPEED, vec![0, 60])]);
        rig.bus.clear_events();
        // Within the deadband: not written, however long it stays.
        fans.set(PUMP, FanSet::Duty(61.0)).unwrap();
        clock.sleep(Duration::from_secs(10));
        fans.tick().unwrap();
        assert!(rig.speed_writes().is_empty());
        // A wish right after a write waits for the minimum interval: the newest one
        // goes out then (the thread flushes every second).
        fans.set(PUMP, FanSet::Duty(56.0)).unwrap();
        assert_eq!(rig.speed_writes(), vec![(CMD_SET_PUMP_SPEED, vec![0, 56])], "the last write was 10 s ago");
        rig.bus.clear_events();
        fans.set(PUMP, FanSet::Duty(60.0)).unwrap();
        fans.set(PUMP, FanSet::Duty(63.0)).unwrap();
        clock.sleep(Duration::from_secs(1));
        fans.tick().unwrap();
        assert!(rig.speed_writes().is_empty(), "too soon");
        clock.sleep(MIN_INTERVAL);
        fans.tick().unwrap();
        assert_eq!(rig.speed_writes(), vec![(CMD_SET_PUMP_SPEED, vec![0, 63])]);
        rig.bus.clear_events();
        // A large rise and full speed go out at once, right after another write.
        fans.set(PUMP, FanSet::Duty(75.0)).unwrap();
        fans.set(PUMP, FanSet::Duty(100.0)).unwrap();
        assert_eq!(
            rig.speed_writes(),
            vec![(CMD_SET_PUMP_SPEED, vec![0, 75]), (CMD_SET_PUMP_SPEED, vec![0, 100])]
        );
        rig.bus.clear_events();
        // Back down: after the interval. The pump's floor still holds.
        fans.set(PUMP, FanSet::Duty(20.0)).unwrap();
        assert!(rig.speed_writes().is_empty());
        clock.sleep(MIN_INTERVAL);
        fans.tick().unwrap();
        assert_eq!(rig.speed_writes(), vec![(CMD_SET_PUMP_SPEED, vec![0, PUMP_FLOOR])]);
        // Over a minute of a curve wandering by 3 points every second, at most one
        // write per interval.
        rig.bus.clear_events();
        for k in 0..60u32 {
            let duty = if k % 2 == 0 { 60.0 } else { 63.0 };
            fans.set(PUMP, FanSet::Duty(duty)).unwrap();
            clock.sleep(Duration::from_secs(1));
            fans.tick().unwrap();
        }
        let n = rig.speed_writes().len();
        assert!((1..=21).contains(&n), "{n} writes in 60 s");
    }

    #[test]
    fn speeds_and_coolant_come_from_the_status() {
        let rig = Rig::new("telemetry");
        let mut fans = rig.fans();
        waiting(fans.set(PUMP, FanSet::Duty(60.0)));
        fans.tick().unwrap();
        // The start-up's handshake: fan 600 rpm, pump 2400 rpm, 37.5 °C.
        let r = fans.readings(None);
        assert_eq!(r[0], FanReading::new(PUMP, Some(2400), Some(60.0)));
        assert_eq!(
            r[1],
            FanReading::new(FANS, Some(600), None),
            "the fans weren't set"
        );
        let s = fans.sensors(None);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].id, "lianli_aio:0416:7391:test/coolant");
        assert_eq!(
            (s[0].kind, s[0].label.as_str(), s[0].value),
            (SensorKind::Temperature, "Coolant", 37.5)
        );
        assert_eq!(s[0].hardware, "Galahad II LCD");

        // A status request goes out once a second at most, while fan control holds the AIO.
        rig.bus.clear_events();
        fans.tick().unwrap();
        let handshakes = || {
            rig.bus
                .hid_writes()
                .iter()
                .filter(|w| w[1] == CMD_HANDSHAKE)
                .count()
        };
        assert_eq!(handshakes(), 0, "the last one is fresh");
        rig.bus.clock().sleep(Duration::from_millis(1100));
        fans.tick().unwrap();
        assert_eq!(handshakes(), 1);

        // Old news isn't shown.
        rig.bus.clock().sleep(Duration::from_secs(6));
        assert!(fans.readings(None).iter().all(|r| r.rpm.is_none()));
        assert!(fans.sensors(None).is_empty());

        // The start-up placeholder (1.0 °C, both speeds 0) is neither a temperature
        // nor a stopped pump.
        let placeholder = [REPORT_A, CMD_HANDSHAKE, 0, 0, 0, 7, 0, 0, 0, 0, 1, 1, 0];
        rig.bus.push_hid(placeholder.to_vec());
        fans.tick().unwrap();
        assert!(fans.readings(None).iter().all(|r| r.rpm.is_none()));
        assert_eq!(fans.readings(None)[0].duty, Some(60.0));
        assert!(fans.sensors(None).is_empty());
        // A real 0 rpm is shown as it is. (First read the reply to the last request,
        // still waiting behind the placeholder.)
        let conn = lianli_aio::existing(&rig.key).unwrap();
        conn.io()
            .read(&mut [0u8; 64], Duration::from_millis(1))
            .unwrap();
        let stopped = [REPORT_A, CMD_HANDSHAKE, 0, 0, 0, 7, 0, 0, 0, 0, 1, 30, 0];
        rig.bus.clock().sleep(Duration::from_secs(2));
        rig.bus.push_hid(stopped.to_vec());
        fans.tick().unwrap();
        assert_eq!(fans.readings(None)[0].rpm, Some(0));
        assert_eq!(fans.sensors(None)[0].value, 30.0);
    }

    #[test]
    fn hand_back_and_release() {
        let rig = Rig::new("release");
        let mut fans = rig.fans();
        waiting(fans.set(FANS, FanSet::Duty(30.0)));
        waiting(fans.set(PUMP, FanSet::Duty(55.0)));
        fans.tick().unwrap();
        rig.bus.clear_events();
        // The fans can't be handed back (third check: no public driver sends source 1
        // there); the refusal sends nothing and keeps their speed. The pump can.
        assert!(matches!(fans.set(FANS, FanSet::Hardware), Err(DeviceError::Unsupported(_))));
        fans.set(PUMP, FanSet::Hardware).unwrap();
        assert_eq!(rig.speed_writes(), vec![(CMD_SET_PUMP_SPEED, vec![1, 100])]);
        assert_eq!(fans.readings(None)[1].duty, Some(30.0), "the fans keep Candela's speed");
        assert_eq!(fans.readings(None)[0].duty, None, "the motherboard drives the pump");
        fans.set(PUMP, FanSet::Duty(100.0)).unwrap();
        // Releasing one keeps the AIO open for the other; releasing both lets go.
        fans.set(FANS, FanSet::Release).unwrap();
        assert!(lianli_aio::existing(&rig.key).is_some());
        fans.set(PUMP, FanSet::Release).unwrap();
        assert!(
            lianli_aio::existing(&rig.key).is_none(),
            "closed: nobody else holds it"
        );
        assert_eq!(rig.speed_writes().len(), 2, "a release sends nothing");
        // Setting a channel again opens it again, and its command goes out afresh
        // once the AIO has answered.
        waiting(fans.set(PUMP, FanSet::Duty(100.0)));
        assert_eq!(rig.opens(), 2);
        assert!(fans.set("radiator", FanSet::Duty(50.0)).is_err());
    }

    /// The exit setting comes just before the release. Thinning would hold back a
    /// small or early change, and the release would then drop it for good: it goes
    /// out anyway.
    #[test]
    fn the_exit_setting_is_never_thinned_away() {
        let rig = Rig::new("exit_settings");
        let mut fans = rig.fans();
        waiting(fans.set(FANS, FanSet::Duty(60.0)));
        waiting(fans.set(PUMP, FanSet::Duty(80.0)));
        fans.tick().unwrap();
        rig.bus.clear_events();
        // Right after a write, a fall to the exit duty would wait, and one within
        // the deadband never go out at all.
        fans.set(FANS, FanSet::Duty(40.0)).unwrap();
        fans.set(PUMP, FanSet::Duty(79.0)).unwrap();
        assert!(rig.speed_writes().is_empty());
        fans.set(FANS, FanSet::Release).unwrap();
        fans.set(PUMP, FanSet::Release).unwrap();
        assert_eq!(
            rig.speed_writes(),
            vec![(CMD_SET_FAN_SPEED, vec![0, 40]), (CMD_SET_PUMP_SPEED, vec![0, 79])]
        );
        // An exit setting the AIO already has isn't written again.
        waiting(fans.set(PUMP, FanSet::Duty(70.0)));
        fans.tick().unwrap();
        rig.bus.clear_events();
        fans.set(PUMP, FanSet::Duty(70.0)).unwrap();
        fans.set(PUMP, FanSet::Release).unwrap();
        assert!(rig.speed_writes().is_empty());
    }

    /// The AIO may still run at a speed from before it was opened again, so the exit
    /// setting isn't done until it went out, after the start-up.
    #[test]
    fn a_release_before_the_start_up_waits_for_it() {
        let rig = Rig::new("early_release");
        let mut fans = rig.fans();
        waiting(fans.set(PUMP, FanSet::Duty(90.0)));
        waiting(fans.set(PUMP, FanSet::Hardware));
        assert!(fans.set(PUMP, FanSet::Release).is_err(), "nothing went out yet");
        assert!(rig.bus.hid_writes().is_empty());
        fans.tick().unwrap();
        fans.set(PUMP, FanSet::Hardware).unwrap();
        fans.set(PUMP, FanSet::Release).unwrap();
        assert_eq!(rig.speed_writes(), vec![(CMD_SET_PUMP_SPEED, vec![1, 100])], "once");
        assert!(lianli_aio::existing(&rig.key).is_none(), "let go of");
    }

    /// What the service does with the pump when it lets go of it: the exit setting and the
    /// release, and both again a second later while one of them fails, 30 times.
    fn let_go(rig: &Rig, fans: &mut AioFans) {
        for _ in 0..30 {
            let exit = fans.set(PUMP, FanSet::Duty(100.0));
            if exit.and(fans.set(PUMP, FanSet::Release)).is_ok() {
                return;
            }
            rig.bus.clock().sleep(Duration::from_secs(1));
            // (After a hang the thread finds its connection gone.)
            let _ = fans.tick();
        }
        panic!("the pump never got its exit setting");
    }

    #[test]
    fn the_exit_setting_reaches_the_pump_whatever_fails_on_the_way() {
        use crate::transport::mock::Fail;
        let exit = vec![(CMD_SET_PUMP_SPEED, vec![0, 100])];
        for (case, screen_on) in [("hang", false), ("hang", true), ("stall", false), ("stall", true)] {
            let rig = Rig::new(&format!("let_go_{case}_{screen_on}"));
            let screen = screen_on.then(|| connect_mock(&rig.key, &rig.bus, &rig.opens).unwrap());
            let mut fans = rig.fans();
            waiting(fans.set(PUMP, FanSet::Duty(50.0)));
            fans.tick().unwrap();
            rig.bus.fail_hid_writes(2, if case == "hang" { Fail::Timeout } else { Fail::Stall });
            assert!(fans.set(PUMP, FanSet::Duty(100.0)).is_err());
            assert!(fans.set(PUMP, FanSet::Release).is_err());
            rig.bus.clear_events();
            let_go(&rig, &mut fans);
            assert_eq!(rig.speed_writes(), exit, "after a {case}, the screen on: {screen_on}");
            drop(screen);
        }
        // Opened afresh, because it went away while Candela let go, or just before that.
        for before in [None, Some(50.0)] {
            let rig = Rig::new(&format!("let_go_fresh_{before:?}"));
            let mut fans = rig.fans();
            waiting(fans.set(PUMP, FanSet::Duty(50.0)));
            fans.tick().unwrap();
            drop(fans);
            rig.bus.clear_events();
            let mut fans = rig.fans();
            if let Some(duty) = before {
                waiting(fans.set(PUMP, FanSet::Duty(duty)));
                rig.bus.clock().sleep(Duration::from_secs(5));
            }
            let_go(&rig, &mut fans);
            assert_eq!(rig.speed_writes(), exit, "opened afresh, {before:?} wanted since");
        }
    }

    #[test]
    fn readings_from_the_screens_connection_open_nothing() {
        let rig = Rig::new("screen_holds_it");
        let screen = connect_mock(&rig.key, &rig.bus, &rig.opens).unwrap();
        screen.initialize(&|| false).unwrap();
        let fans = rig.fans();
        let r = fans.readings(None);
        assert_eq!((r[0].rpm, r[1].rpm), (Some(2400), Some(600)));
        assert_eq!(fans.sensors(None)[0].value, 37.5);
        assert_eq!(rig.opens(), 1, "only the screen opened it");
        assert!(rig.speed_writes().is_empty());
        drop(screen);
        assert!(
            fans.readings(None).iter().all(|r| r.rpm.is_none()),
            "closed with the screen"
        );
    }

    #[test]
    fn an_unplugged_aio_is_reported() {
        let rig = Rig::new("unplugged");
        let mut fans = rig.fans();
        rig.bus
            .fail_hid_writes(1, crate::transport::mock::Fail::Disconnected);
        waiting(fans.set(PUMP, FanSet::Duty(60.0)));
        assert!(matches!(fans.tick(), Err(DeviceError::Disconnected)));
        assert!(matches!(
            fans.set(PUMP, FanSet::Duty(70.0)),
            Err(DeviceError::Disconnected)
        ));
    }
}
