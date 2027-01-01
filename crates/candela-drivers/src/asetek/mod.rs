//! Corsair's older liquid coolers that Asetek made, on their own vendor-class USB link
//! (not HID): the Hydro H80i GT, H100i GTX, H110i GTX, H80i v2, H100i v2 and H115i
//! (fifth generation, "G5") and the Hydro H150i PRO, H115i PRO and H100i PRO (sixth
//! generation, "G6"); the H80i PRO (`0c16`) is only read. The EVGA CLC and the old
//! NZXT Krakens (`2433:b200`) are listed as recognised and never opened: one id carries
//! two message sets nobody can tell apart.
//!
//! **Experimental**, never tried on a cooler; on Linux and on Windows (through Corsair's
//! driver or WinUSB, section 3.3). Built from the clean-room description
//! [`docs/protocols/asetek.md`](../../../../docs/protocols/asetek.md) alone (the section
//! and instruction numbers below are that file's) and Candela's own code.
//!
//! # Protocol
//!
//! Requests go out as bulk writes on interface 0, each answered with one bulk read
//! ([`link`]: raw USB in [`usb`], usbfs on Linux and WinUSB on Windows; Silicon Labs'
//! library over Corsair's driver in [`library`]); on raw USB a vendor control request to
//! the USB bridge ("clear to send") comes first. G5 has four messages, each answered by
//! the same 32-byte status report: configuration (the LED, the alert, PWM fans), a fan
//! curve the cooler runs on its liquid temperature, the pump and the status request. G6
//! has one short request per value: reads of the firmware, liquid temperature, pump and
//! fan speeds, and settings of the pump duty, a fan's duty or curve, and the colour
//! ([`wire`]).
//!
//! # What goes out, and when
//!
//! - **Opening** (section 7.1, instruction 4): the USB descriptors are read (nothing is
//!   sent): interface 0 not HID, with the variant's two bulk endpoints. Then clear to
//!   send, then G6 the firmware read, which must echo `AA` in 7 bytes, or G5 the
//!   configuration message (the description's choice: every source sends it first),
//!   with the LED dark, whose 32-byte answer must echo `10` at offset 11. When no answer
//!   comes in time, clear to send and the message go out again: three tries, a second
//!   apart. An answer of the wrong form: it is closed at once, said once in the log, and
//!   sent nothing more.
//! - **Readings** once a second: G5 the status request when no other message brought a
//!   status within the second; G6 the liquid temperature, the pump and each fan. The
//!   answer to the status request needs only its 32 bytes (whether it echoes `14` isn't
//!   known, section 4.4). A reading answered in the wrong form shows no value that
//!   round, and the round goes on. After ten rounds in a row with such a reading, the
//!   cooler's warning says so, until a round reads all right.
//! - **Pump and fans**: nothing before the user gives a channel a mode (safety rule 7).
//!   Then a duty goes out when it changes: G5 the pump as one of its 17 levels
//!   (Candela's 50 % the lowest, 100 % the highest: the sources disagree on what the
//!   value means, instruction 5) and the fans as a flat curve with the 60 °C tail
//!   (liquidctl's filling, section 4.2), so they go to full speed by themselves if the
//!   liquid gets hot while Candela is gone; G6 the pump never below 50 % and each fan's
//!   duty. Fans never go below Candela's floor of 20 %.
//! - **Letting go** (a release, a stop): nothing hands the channels back to the cooler
//!   (section 7.5), so none offers that. As section 7.5 and instruction 8 choose, the
//!   pump is left at full speed (G5 its highest level), whatever its speed for "When
//!   Candela stops"; the fans keep theirs: full speed stays full speed, and a G6 fan
//!   left below it gets a curve the cooler runs instead of its fixed duty, that duty up
//!   to 59 °C and full speed from 60 °C, as G5's fans have all the time. Settings that
//!   may not have arrived go out once more. A channel whose let-go fails stays Candela's:
//!   fan control tries again once a tick, for at most 30 ticks (the exit settings, the
//!   release, a stop), then at the service's end. After a stop, until the next start,
//!   a channel whose let-go went through is sent nothing for these tries: the same exit
//!   setting again leaves it let go of. After a configuration message that may have
//!   arrived, a channel already let go of sends its let-go again with the next round of
//!   readings, one try a round, until it goes through.
//! - **Lighting**: one still colour, sent only when it changes. G5 carries it in the
//!   configuration message (black is the LED dark); what the cooler had from Candela for
//!   the pump and fans goes out again after it, as liquidctl saw a cooler take curves
//!   again only after a configuration message. After one that may have arrived without
//!   its answer, the pump and fans go out again with their next settings. G6: the colour
//!   list with the colour twice, then "show".
//! - **The PC's sleep**: no lighting is sent before it; the pump and fans are let go of
//!   as at a stop (the pump at full speed, G5 its highest level; the fans at their
//!   setting for "When Candela stops"). After the wake ([`Device::start`] after
//!   [`Device::stop`]) the cooler is opened afresh as above (G5 with the LED as last set)
//!   and the pump and fans go out again with the next settings (section 7.6, instruction
//!   9). Never a USB reset.
//! - **A failed exchange** is not repeated at once: no reading or colour goes out for a
//!   second, and the next round tries again. A setting of the pump or the fans always
//!   gets its try. An answer of the wrong form leaves the value missing and keeps
//!   nothing back. After 8 s without any answer the cooler is reported as not answering
//!   and closed; the service opens it afresh now and then.
//!
//! # Safety
//!
//! - [`gate`] holds the allow-list, exactly section 6 by variant and product id, and
//!   [`gate::Port`] is the only way to the link: every message and control request is
//!   checked right before it goes out. Nothing is ever stored on the cooler.
//! - **Other programs** (section 12): on raw USB interface 0 is claimed for each
//!   exchange and let go of after it, never taken from another program; a claim that
//!   fails is reported as "in use by another program". On Linux and on WinUSB that is
//!   the only rule: no running program counts there. Each exchange holds the lock
//!   Corsair programs share.
//! - **iCUE, through Corsair's driver**, the only way iCUE can have the cooler: when
//!   iCUE or its Corsair service is first seen, Candela steps aside. In that exchange
//!   the driver sends the pump's stop setting itself (full speed, G5 its highest
//!   level); then fan control lets go of the channels it manages as at a stop
//!   ([`Device::fans_left_to`]: the fans at their speed for when Candela stops). Then
//!   nothing goes out, readings and colours included, until both have stopped, but a
//!   let-go, a stop and full speed (a critical temperature), which are always tried:
//!   when another program has the cooler open, they fail and say so. A lower speed is
//!   kept, for the let-go that follows it. What the cooler is still owed of the let-go
//!   the driver tries again itself, at most once every 10 s, until it went out, and
//!   with it full speed asked for again or not gone out (the first after a let-go or a
//!   lower speed goes out at once; one that didn't go out is an error at every tick
//!   until it did). Then the cooler is opened afresh, from the identity on, and a
//!   colour set meanwhile shows. Before the service knows which programs run, Candela
//!   only waits: it lets go of nothing by itself; full speed, a release and a stop go
//!   out, and any other setting is kept.
//! - **Windows**: the way in is chosen by the driver that has the cooler ([`way_in`]):
//!   Corsair's driver (`SIUSBXP`) through Silicon Labs' library, loaded only from iCUE's
//!   folders under [`crate::usbxpress::library`]'s checks; WinUSB, which only the user
//!   puts on it, as raw USB with Linux's requests. No driver, or another: not opened,
//!   and the System page says what to do. Nothing is installed, bound or copied.
//!   Through the library the cooler is opened once for a round of readings or a setting
//!   ([`library`]). A call to the library that was given up ends that opening, and the
//!   cooler is opened afresh, from the identity on, before its next exchange: what a
//!   channel was owed goes out after it. When the library hasn't reached the cooler for
//!   30 s while a pump or fan channel is managed, the service stops its beat, so the
//!   emergency service ends it and rescues the cooler ([`rescue_wanted`]).
//! - **The emergency service** opens the cooler with steps 1 to 3 of section 7.1 only
//!   (the descriptors, the claim, clear to send; through the library nothing: each try's
//!   messages open it, [`detect_for_rescue`]), never leaves it to a program that runs,
//!   and rescues the pump and fans with one set
//!   ([`Device::rescue_fans`], instruction 8), each message's answer checked: G5 the pump
//!   at its highest level and the full-speed fan curve, and after a first try that failed
//!   for any reason but the cooler gone or in use, the configuration message once and
//!   both again; G6 the pump at 100 % and every fan at 100 %. Every channel is set,
//!   whichever were asked for.
//! - These coolers have no serial number: twins are told apart by their USB port.
//!
//! Section 14 lists what nobody knows yet (questions 11 to 15).

mod gate;
mod library;
mod link;
mod mark;
mod models;
#[cfg(test)]
mod tests;
mod usb;
mod wire;

pub use mark::{FILE as MARK_FILE, NOTE_HUNG_SHORT, Start as MarkStart, set_place as set_mark_place};
pub use models::SUPPORTED;

use crate::corsair_guard::Guard;
use crate::read_only::{MakersApp, makers_program};
use candela_core::sleep::{SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanChannel,
    FanReading, FanSet, OutputMode, Resend, Rgb, SensorKind, SensorReading, ZoneInfo, ZoneLayout,
};
use gate::{Gate, Port};
use link::{Fault, Link, LinkResult};
use models::{CORSAIR, Model, RECOGNISED_ONLY, Variant, model_of};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use wire::{Curve, FULL, Message, Status, command};

/// Driver name used in [`crate::SupportedDevice::driver`].
pub const DRIVER: &str = "asetek";

/// At most one still colour a second.
const EVERY: Duration = Duration::from_secs(1);
/// The worker calls [`Device::keepalive`] every half of this: once a second.
const KEEPALIVE: Duration = Duration::from_secs(2);
/// A reading round when none was tried for this long: once a second (section 7.3), a
/// little less so the once-a-second calls never find it not quite due.
const POLL: Duration = Duration::from_millis(900);
/// Readings older than this are not shown.
const STALE: Duration = Duration::from_secs(3);
/// How often the opening sends the identity while no answer comes.
const IDENTITY_TRIES: u32 = 3;
/// After this many rounds in a row with a reading of the wrong form, the warning says so.
const ODD_ROUNDS: u32 = 10;
/// The pump's id, and the fans' on G5 (both on one header).
const PUMP: &str = "pump";
const G5_FANS: &str = "fans";

const NOTE_STOP_G5: &str = "Nothing hands the pump and fans back to the cooler: when Candela stops, the pump runs \
    at its highest level and the fans at the speed set for that (full speed unless you \
    choose otherwise), unless another program has the cooler open then. Fans left below full speed follow a curve the cooler runs itself, at full speed by 60 °C liquid \
    temperature. The LED keeps Candela's last colour until the cooler loses power.";
const NOTE_STOP_G6: &str = "Nothing hands the pump and fans back to the cooler: when Candela stops, the pump runs \
    at full speed and the fans at the speed set for that (full speed unless you choose \
    otherwise), unless another program has the cooler open then. Fans left below full speed follow a curve the cooler runs itself, at full speed by 60 °C liquid \
    temperature. The LED keeps Candela's last colour until the cooler loses power.";
const NOTE_ICUE: &str = "On Corsair's driver, while iCUE or its Corsair service runs, Candela leaves the cooler to \
    them as when it stops, then sends it nothing but full speed when too hot.";
const NOTE_LEVELS: &str = "Its pump takes 17 levels, not a speed in percent: 50 % in Candela is the lowest level \
    and 100 % the highest. How fast each level runs isn't known.";
const NOTE_READS_ONLY: &str = "Candela only reads this cooler (its liquid temperature and the speeds of its pump \
    and fans): one public driver knows it, and only on Windows.";
const NOTE_SLEEP_G5: &str = "No lighting is sent to the cooler before the PC sleeps: it keeps its colour. The pump \
    goes to its highest level and the fans to their speed for when Candela stops, unless another program has the \
    cooler open then.";
const NOTE_SLEEP_G6: &str = "No lighting is sent to the cooler before the PC sleeps: it keeps its colour. The pump \
    goes to full speed and the fans to their speed for when Candela stops, unless another program has the cooler \
    open then.";

/// The waits; none in tests.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// How long an answer may take (section 8: 1 s).
    reply: Duration,
    /// After a failed exchange no reading or colour goes out for this long; the
    /// opening's identity is tried again after it.
    quiet: Duration,
    /// Without an answer for this long the cooler is reported as not answering.
    silent: Duration,
    /// Which of Corsair's programs runs is looked up at most this often (the service
    /// reads its list every few seconds).
    programs: Duration,
    /// While Candela steps aside, what the cooler is still owed of the let-go is tried
    /// again at most this often.
    owed_every: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        reply: Duration::from_secs(1),
        quiet: Duration::from_secs(1),
        silent: Duration::from_secs(8),
        programs: Duration::from_secs(1),
        owed_every: Duration::from_secs(10),
    };
}

/// A pump or fan channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Pump,
    /// A fan channel, from 0.
    Fan(u8),
}

/// What Candela keeps of one channel.
#[derive(Clone, Debug, Default)]
struct Channel {
    /// The duty fan control asked for last, %, within the channel's limits; `None`
    /// before it set one.
    duty: Option<f32>,
    /// The message the cooler has from Candela for it, as far as is known: `None`
    /// before one went out, or after one failed on the way (it may have arrived or
    /// not).
    sent: Option<Message>,
    /// Fan control manages it now (set, and not released since).
    managed: bool,
    /// It was let go of, and a configuration message that may have arrived may have
    /// undone that: its let-go goes out again with the next round of readings, one try
    /// a round, and with the pump and fans after the next configuration message.
    owed: bool,
    /// While Candela steps aside for iCUE: the setting last tried since (gone out or
    /// not; third fix round, point 5), never a let-go: a let-go and fan control asking
    /// for less clear it, with `again` and `unsent` (fourth fix round, point 1).
    tried: Option<Message>,
    /// While Candela steps aside: `tried` was asked for again, or didn't go out, and
    /// waits for the driver's own try ([`Cooler::retry_owed`]).
    again: bool,
    /// While Candela steps aside: why `tried` didn't go out, the error of its last try
    /// (the first, or the driver's own); `None` once it went out. A repeat that waits
    /// returns it.
    unsent: Option<DeviceError>,
}

/// A reading and when it came.
type Fresh<T> = Option<(T, Instant)>;

fn fresh<T: Copy>(v: Fresh<T>) -> Option<T> {
    v.filter(|(_, at)| at.elapsed() < STALE).map(|(v, _)| v)
}

/// What the cooler reported last.
#[derive(Clone, Copy, Debug, Default)]
struct Readings {
    liquid: Fresh<f32>,
    pump_rpm: Fresh<u16>,
    fan_rpm: [Fresh<u16>; 3],
}

/// One of the coolers.
pub(crate) struct Cooler<L: Link> {
    port: Port<L>,
    model: &'static Model,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    timing: Timing,
    /// The colour the LED shows from Candela, if known (G5: black while it is dark).
    shown: Option<Rgb>,
    pump: Channel,
    fans: Vec<Channel>,
    readings: Readings,
    /// When the last reading round was tried, and why it failed.
    polled: Option<Instant>,
    poll_error: Option<DeviceError>,
    /// When the last answer came (on G5 every answer is the status).
    heard: Option<Instant>,
    /// After a failed exchange: nothing goes out before then, and why.
    quiet: Option<(Instant, Fault)>,
    /// Since when exchanges have gone unanswered.
    silent_since: Option<Instant>,
    /// Another program had the cooler at the last try.
    in_use: bool,
    /// It was stopped (a pause, the PC's sleep): the next start opens it afresh.
    stopped: bool,
    /// Why it was closed (it answered as none of these coolers would, or stopped
    /// answering): nothing more goes out.
    closed: Option<String>,
    /// Rounds of readings in a row with a reading of the wrong form; why the round going
    /// on now had one.
    odd_rounds: u32,
    odd_now: Option<String>,
    /// Whether iCUE or its Corsair service runs (the service's list): through Corsair's
    /// driver Candela steps aside while either does; before the service knows it only
    /// waits (full speed, a release and a stop go out, other settings are kept). On raw
    /// USB never asked: none runs.
    running: Running,
    /// What it said last, and when it was asked.
    looked: Option<(Instant, MakersApp)>,
    /// The program Candela steps aside for now, which the warning names.
    left_to: Option<&'static str>,
    /// The cooler is to be opened afresh, from the identity on, before anything else
    /// goes out: it wasn't opened yet (iCUE ran), iCUE ran meanwhile, or a call to
    /// Silicon Labs' library was given up.
    reopen: bool,
    /// Answers of the wrong form to the identity in a row while it is opened afresh:
    /// at [`IDENTITY_TRIES`] it is left alone.
    odd_opens: u32,
    /// The colour the LED is to show once the cooler is opened afresh: one set while
    /// Candela stepped aside, or the one it had from Candela before (iCUE may have
    /// changed it).
    owed_colour: Option<Rgb>,
    /// While Candela steps aside: when the driver last tried what the cooler is owed of
    /// the let-go ([`Cooler::retry_owed`]), or a setting was first tried (fifth fix
    /// round, point 2).
    owed_tried: Option<Instant>,
}

/// Whether one of Corsair's programs runs now.
pub(crate) type Running = Box<dyn Fn() -> MakersApp + Send>;

/// The warning while iCUE runs (the AXi power supplies' words), and what the cooler
/// was left with.
const ICUE: &str = "iCUE";
const ICUE_RUNS: &str = "iCUE or its Corsair service is running, so Candela leaves the cooler to them until both are stopped.";
const NOT_LET_GO: &str = "The pump and fans keep their last speeds until Candela lets go of them.";
/// What a let-go or full speed meets when iCUE has the cooler open.
const ICUE_HAS_IT: &str = "another program (iCUE, for example) has the cooler open, so Candela can't reach it";
/// What a reading meets before the service knows which programs run.
const NOT_KNOWN: &str = "Candela doesn't know yet whether iCUE or its Corsair service runs, so it waits";
/// How long Silicon Labs' library may stay without reaching a cooler whose pump or fans
/// Candela sets before the service stops its beat ([`rescue_wanted`]).
const OUT_OF_REACH_FOR: Duration = Duration::from_secs(30);

/// Coolers Silicon Labs' library hasn't reached since then (the library stuck in a call,
/// or calls to it given up) while Candela managed one of their pump or fan channels, by
/// device id, with their names. A line outlives its cooler: a service that drops it
/// (too many failures in a row) and can't open it again, or closes it on purpose
/// (turned off, handed back, its module or a switch off), leaves its pump and fans at
/// their last speeds all the same. An opening that reaches the library ends the line.
static OUT_OF_REACH: Mutex<BTreeMap<String, (String, Instant)>> = Mutex::new(BTreeMap::new());

fn out_of_reach() -> std::sync::MutexGuard<'static, BTreeMap<String, (String, Instant)>> {
    OUT_OF_REACH.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the service's beat asks before it goes out (`guard.rs`): a cooler Silicon Labs'
/// library hasn't reached for 30 s on end while Candela set its pump or fans, said for
/// the log. While the library hangs the pump and fans keep their last speeds, and only
/// the emergency service changes that, once it has ended the service for not beating:
/// Windows then closes the service's openings, and the rescue opens the cooler afresh.
/// `None` otherwise, whatever the AXi power supplies on the same library do.
/// Each such cooler gets a mark first ([`mark`]): a service started in this start of
/// the PC leaves it alone.
pub fn rescue_wanted() -> Option<String> {
    wanted_after(OUT_OF_REACH_FOR)
}

/// [`rescue_wanted`] with the coolers out of reach for `limit` at least.
fn wanted_after(limit: Duration) -> Option<String> {
    let due = out_of_reach_for(limit);
    for (id, _) in &due {
        mark::marks().leave(id);
    }
    due.into_iter().next().map(|(_, why)| why)
}

/// The line of the cooler `id` goes, and with it the mark this service left it: its
/// beat isn't held any more.
fn line_gone(id: &str) {
    out_of_reach().remove(id);
    mark::marks().forget(id);
}

/// The coolers out of reach for `limit` at least: their ids, and why, for the log.
fn out_of_reach_for(limit: Duration) -> Vec<(String, String)> {
    out_of_reach()
        .iter()
        .filter(|(_, (_, since))| since.elapsed() >= limit)
        .map(|(id, (name, since))| {
            let why = format!(
                "Silicon Labs' library hasn't reached the {name} for {} s while Candela sets its pump and fans, so the \
                 service stops its beat: the emergency service ends it and tries to set the cooler to full speed",
                since.elapsed().as_secs()
            );
            (id.clone(), why)
        })
        .collect()
}

/// What Candela says while it steps aside for `app`.
fn said_for(app: &str) -> String {
    if app == ICUE {
        ICUE_RUNS.to_string()
    } else {
        format!("{app} is running, so Candela leaves the cooler to it until it stops.")
    }
}

/// The pump and fan channels of `model`.
fn channels(model: &Model) -> Vec<Which> {
    std::iter::once(Which::Pump).chain((0..model.fans).map(Which::Fan)).collect()
}

/// Fan control's view of `which` on `model`.
fn fan_channel(model: &Model, which: Which) -> FanChannel {
    // The emergency service rescues them with one set
    // (`the_emergency_service_rescues_g5_pump_and_fans_with_one_set` and `..._g6_...`).
    let ch = match (which, model.variant) {
        (Which::Pump, _) => FanChannel::pump(PUMP, "Pump", f32::from(wire::PUMP_FLOOR)),
        (Which::Fan(_), Variant::G5) => FanChannel::fan(G5_FANS, "Fans", 2),
        (Which::Fan(i), Variant::G6) => FanChannel::fan(format!("fan{}", i + 1), format!("Fan {}", i + 1), 1),
    };
    // The pump is let go of at full speed, whatever its exit setting (section 7.5).
    let ch = match which {
        Which::Pump => ch.always_left_at_full(),
        Which::Fan(_) => ch.with_min_duty(f32::from(wire::FAN_LOWEST)),
    };
    // The cooler keeps its last setting until it loses power: at a shutdown each
    // channel gets its exit speed, not the speed it runs at.
    ch.without_hand_back().kept_without_power().rescued_by_one_set()
}

/// The fan channels the cooler with product id `pid` offers once it is open, without
/// opening one (the service's tests use them): none for the H80i PRO, which is only
/// read, or for an id that isn't one of these coolers.
pub fn channels_of(pid: u16) -> Vec<FanChannel> {
    let Some(model) = model_of(CORSAIR, pid).filter(|m| !m.reads_only) else {
        return Vec::new();
    };
    channels(model).into_iter().map(|w| fan_channel(model, w)).collect()
}

/// The LED's state for a colour: lit in it, or dark for black (00 00 00 isn't dark on
/// G5, section 4.1).
fn lit(c: Rgb) -> Option<Rgb> {
    (c != Rgb::BLACK).then_some(c)
}

/// The opening's exchange (section 7.1, steps 3 to 5): clear to send, then the first
/// message and the answer that proves the cooler. The firmware, and on G5 the status.
fn identify<L: Link>(port: &mut Port<L>, colour: Option<Rgb>) -> LinkResult<([u8; 4], Option<Status>)> {
    let first = match port.model().variant {
        Variant::G5 => wire::configuration(colour),
        Variant::G6 => wire::g6_firmware(),
    };
    let reply = {
        let mut s = port.session()?;
        s.control(wire::CLEAR_TO_SEND)?;
        s.exchange(&first)?
    };
    match port.model().variant {
        Variant::G5 => {
            let st = wire::status(&reply, command::CONFIG).map_err(Fault::Odd)?;
            Ok((st.firmware, Some(st)))
        }
        Variant::G6 => Ok((wire::firmware(&reply).map_err(Fault::Odd)?, None)),
    }
}

/// The identity, tried again while no answer comes in time (it may have been lost): at
/// most `tries` tries, a second apart. An answer of the wrong form is tried again only
/// when the cooler was proven before (`odd_too`: opened afresh, when an answer meant for
/// another program, or one that came late, may come first).
fn identify_tries<L: Link>(
    port: &mut Port<L>,
    colour: Option<Rgb>,
    timing: Timing,
    tries: u32,
    odd_too: bool,
) -> LinkResult<([u8; 4], Option<Status>)> {
    let mut tried = 1;
    loop {
        match identify(port, colour) {
            Err(Fault::Timeout) if tried < tries => {}
            Err(Fault::Odd(_)) if odd_too && tried < tries => {}
            r => return r,
        }
        tried += 1;
        std::thread::sleep(timing.quiet);
    }
}

/// The rescue's opening (section 7.1, steps 1 to 3; the descriptors were checked):
/// the cooler taken and clear to send, nothing more. Its own messages follow.
fn clear_to_send<L: Link>(port: &mut Port<L>) -> LinkResult<()> {
    port.session()?.control(wire::CLEAR_TO_SEND)
}

/// Whether an exchange that failed with `f` may have reached the cooler: all but those
/// where nothing went out.
fn reached(f: &Fault) -> bool {
    !matches!(f, Fault::InUse | Fault::Busy | Fault::Refused(_) | Fault::LeftTo(_))
}

/// Why an opening failed, for the user.
fn opening_failed(f: Fault) -> String {
    match f {
        Fault::Odd(why) => format!("it answered as none of these coolers would ({why}), so it is left alone"),
        Fault::Timeout => "no answer to the first message, so it is left alone".into(),
        f => DeviceError::from(f).to_string(),
    }
}

impl<L: Link> Cooler<L> {
    fn channel(&self, which: Which) -> &Channel {
        match which {
            Which::Pump => &self.pump,
            Which::Fan(i) => &self.fans[usize::from(i)],
        }
    }

    fn channel_mut(&mut self, which: Which) -> &mut Channel {
        match which {
            Which::Pump => &mut self.pump,
            Which::Fan(i) => &mut self.fans[usize::from(i)],
        }
    }

    fn channels(&self) -> Vec<Which> {
        channels(self.model)
    }

    /// The channel called `id`.
    fn which(&self, id: &str) -> Option<Which> {
        if self.model.reads_only {
            return None;
        }
        if id == PUMP {
            return Some(Which::Pump);
        }
        match self.model.variant {
            Variant::G5 => (id == G5_FANS).then_some(Which::Fan(0)),
            Variant::G6 => id
                .strip_prefix("fan")
                .and_then(|n| n.parse::<u8>().ok())
                .and_then(|n| n.checked_sub(1))
                .filter(|&i| i < self.model.fans)
                .map(Which::Fan),
        }
    }

    fn id_of(&self, which: Which) -> String {
        match (which, self.model.variant) {
            (Which::Pump, _) => PUMP.into(),
            (Which::Fan(_), Variant::G5) => G5_FANS.into(),
            (Which::Fan(i), Variant::G6) => format!("fan{}", i + 1),
        }
    }

    fn fan_channel(&self, which: Which) -> FanChannel {
        fan_channel(self.model, which)
    }

    /// The message for `which` at `duty`. When Candela lets go: the pump at full speed
    /// (section 7.5; G5 its highest level), and a G6 fan below full speed on the curve
    /// the cooler runs instead of the duty.
    fn message(&self, which: Which, duty: f32, leaving: bool) -> Message {
        let pump = if leaving { f32::from(FULL) } else { duty };
        match (which, self.model.variant) {
            (Which::Pump, Variant::G5) => wire::g5_pump(pump),
            (Which::Pump, Variant::G6) => wire::g6_pump(pump),
            (Which::Fan(_), Variant::G5) => wire::g5_curve(&Curve::flat(wire::fan_percent(duty))),
            (Which::Fan(i), Variant::G6) => {
                let p = wire::fan_percent(duty);
                if leaving && p < FULL {
                    wire::g6_curve(i, &Curve::flat(p))
                } else {
                    wire::g6_fan(i, duty)
                }
            }
        }
    }

    /// What normal operation does after an exchange: when one failed, readings and
    /// lighting keep quiet for a while; one that got no answer at all counts toward
    /// "stopped answering". An answer of the wrong form is an answer: it does neither.
    fn note<T>(&mut self, r: &LinkResult<T>) {
        self.reach(r.as_ref().err());
        let now = Instant::now();
        match r {
            Ok(_) => {
                (self.silent_since, self.in_use, self.heard, self.quiet) = (None, false, Some(now), None);
            }
            // A bug, or Candela stepped aside for iCUE: nothing went out.
            Err(Fault::Refused(_) | Fault::LeftTo(_)) => {}
            Err(Fault::Odd(_)) => {
                (self.silent_since, self.in_use) = (None, false);
            }
            // The library's call was given up: opened afresh before the next exchange.
            Err(f @ Fault::Stuck(_)) => {
                self.reopen = true;
                self.quiet = Some((now + self.timing.quiet, f.clone()));
            }
            Err(f) => {
                self.in_use = *f == Fault::InUse;
                if *f == Fault::Timeout {
                    self.silent_since.get_or_insert(now);
                }
                self.quiet = Some((now + self.timing.quiet, f.clone()));
            }
        }
    }

    /// Keeps this cooler's line in [`OUT_OF_REACH`] on Silicon Labs' library: from the
    /// first exchange that found the library stuck or a call given up while one of its
    /// pump or fan channels was managed, until one reaches the library again (any answer,
    /// none in time, or "in use") or none is managed. Raw USB keeps none.
    fn reach(&self, f: Option<&Fault>) {
        if self.port.takes_requests() {
            return;
        }
        match f {
            // Nothing was tried.
            Some(Fault::Refused(_) | Fault::LeftTo(_) | Fault::Busy) => {}
            Some(Fault::Stuck(_)) if self.managed() => {
                out_of_reach().entry(self.info.id.clone()).or_insert_with(|| (self.info.name.clone(), Instant::now()));
            }
            _ => line_gone(&self.info.id),
        }
    }

    /// Whether fan control manages one of its pump or fan channels.
    fn managed(&self) -> bool {
        self.channels().into_iter().any(|w| self.channel(w).managed)
    }

    /// Which of Corsair's programs runs, asked at most once a [`Timing::programs`].
    fn programs(&mut self) -> MakersApp {
        if let Some((at, now)) = self.looked
            && at.elapsed() < self.timing.programs
        {
            return now;
        }
        let now = (self.running)();
        self.looked = Some((Instant::now(), now));
        now
    }

    /// Why Candela steps aside now (through Corsair's driver, where iCUE can have the
    /// cooler): iCUE or its Corsair service runs (the warning says so, and fan control
    /// leaves the fans to it), or it waits because the service doesn't know yet. Only a
    /// let-go, a stop and full speed go out meanwhile ([`Device::set_fan`]). When iCUE is
    /// first seen, the pump's stop setting goes out at once ([`Cooler::pump_let_go_now`]).
    /// Once iCUE ran, what the cooler has from Candela isn't known any more: it is opened
    /// afresh, from the identity on, once neither runs, and the colour Candela wants on
    /// it shows then.
    fn left(&mut self) -> Option<String> {
        let (app, why) = match self.programs() {
            MakersApp::NoneRuns => (None, None),
            MakersApp::NotKnown => (None, Some(NOT_KNOWN.to_string())),
            MakersApp::Runs(app) => (Some(app), Some(said_for(app))),
        };
        if let Some(app) = app
            && self.left_to.is_none()
        {
            tracing::info!("{}: {}", self.info.name, said_for(app));
            // Set first: the pump's let-go below goes out as Candela steps aside, and
            // fan control hears of it only once this call has returned.
            self.left_to = Some(app);
            self.reopen = true;
            self.owed_colour = self.owed_colour.or(self.shown);
            self.shown = None;
            self.forget_tried();
            self.pump_let_go_now();
        }
        // Both have stopped: fan control drives what it manages again, and nothing it
        // manages is owed a let-go any more. iCUE may have changed anything meanwhile:
        // from now on nothing is skipped as already there (fifth fix round, point 1),
        // and a channel let go of owes its let-go again, which goes out with the next
        // round of readings, after the opening afresh, as that opening would have made
        // it owed anyway.
        if app.is_none() && self.left_to.is_some() {
            self.forget_sent();
            self.forget_tried();
        }
        self.left_to = app;
        why
    }

    /// iCUE or its Corsair service first seen (second fix round, point 5a): the pump's
    /// stop setting goes out at once, in this exchange (full speed, G5 its highest
    /// level), not 2 to 5 s later from fan control, which iCUE might beat to the cooler.
    /// Owed while it didn't go out ([`Cooler::retry_owed`]). A pump Candela never set
    /// gets nothing. The fans' stop settings still come from fan control.
    fn pump_let_go_now(&mut self) {
        self.owed_tried = Some(Instant::now());
        if self.pump.duty.is_none() {
            return;
        }
        match self.send(Which::Pump, true) {
            Ok(()) => self.pump.owed = false,
            Err(e) => {
                tracing::debug!("{}, pump: its full speed as Candela steps aside: {e}", self.info.name);
                self.pump.owed = true;
            }
        }
    }

    /// What was tried while Candela stepped aside is forgotten (as it steps aside, and
    /// when it drives the cooler again).
    fn forget_tried(&mut self) {
        for which in self.channels() {
            let ch = self.channel_mut(which);
            (ch.tried, ch.again, ch.unsent) = (None, false, None);
        }
    }

    /// While Candela steps aside (point 5b): what the cooler is still owed of the
    /// let-go (the pump's full speed that didn't go out, a fan's stop setting fan control
    /// gave that didn't) goes out again, at most once every [`Timing::owed_every`], in one
    /// opening, until it went out; with it a setting asked for again or that didn't go
    /// out (full speed at a critical temperature, third fix round, point 5). Nothing
    /// else, and nothing once nothing waits.
    fn retry_owed(&mut self) {
        let waits = self.channels().into_iter().any(|w| self.channel(w).owed || self.channel(w).again);
        if !waits || self.owed_tried.is_some_and(|t| t.elapsed() < self.timing.owed_every) {
            return;
        }
        self.owed_tried = Some(Instant::now());
        self.at_once(|c| {
            c.send_owed();
            c.send_again();
        });
    }

    /// While Candela steps aside: the settings that wait ([`Channel::again`]), one try
    /// each. One that is the channel's let-go too (full speed) carries what it owes.
    fn send_again(&mut self) {
        for which in self.channels() {
            let ch = self.channel(which);
            let Some(m) = ch.tried.clone().filter(|_| ch.again) else {
                continue;
            };
            let let_go = ch.duty.is_some_and(|d| m == self.message(which, d, true));
            match self.ask_set(&m) {
                Ok(()) => {
                    let ch = self.channel_mut(which);
                    (ch.sent, ch.again, ch.unsent) = (Some(m), false, None);
                    ch.owed &= !let_go;
                }
                Err(f) => {
                    if reached(&f) {
                        self.channel_mut(which).sent = None;
                    }
                    let e = self.failed(f);
                    tracing::debug!("{}, {}: its setting again: {e}", self.info.name, self.id_of(which));
                    self.channel_mut(which).unsent = Some(e);
                }
            }
        }
    }

    /// Whether `which`'s let-go went out (it is let go of, or the cooler has its let-go
    /// message), as far as is known.
    fn let_go(&self, which: Which) -> bool {
        let ch = self.channel(which);
        ch.duty.is_some_and(|d| !ch.owed && (!ch.managed || ch.sent.as_ref() == Some(&self.message(which, d, true))))
    }

    /// The warning while Candela steps aside for `app`: what the cooler was left with,
    /// as known now. Channels Candela never set aren't named.
    fn left_words(&self, app: &str) -> String {
        let said = said_for(app);
        let set = |w: Which| self.channel(w).duty.is_some();
        let fans: Vec<Which> = (0..self.model.fans).map(Which::Fan).filter(|&w| set(w)).collect();
        let pump_left = set(Which::Pump) && self.let_go(Which::Pump);
        let pump_kept = set(Which::Pump) && !pump_left;
        let fans_left = !fans.is_empty() && fans.iter().all(|&w| self.let_go(w));
        let fans_kept = !fans.is_empty() && !fans_left;
        let pump = match self.model.variant {
            Variant::G5 => "the pump at its highest level",
            Variant::G6 => "the pump at full speed",
        };
        let left: Vec<&str> = [(pump_left, pump), (fans_left, "the fans at their speed for when Candela stops")]
            .into_iter()
            .filter_map(|(done, what)| done.then_some(what))
            .collect();
        let mut words = said;
        if !left.is_empty() {
            words += &format!(" Candela left {}.", left.join(" and "));
        }
        match (pump_kept, fans_kept) {
            (true, true) => words += &format!(" {NOT_LET_GO}"),
            (true, false) => words += " The pump keeps its last speed until Candela lets go of it.",
            (false, true) => words += " The fans keep their last speeds until Candela lets go of them.",
            (false, false) => {}
        }
        words
    }

    /// The opening again, from the identity on (section 7.1, instruction 9): clear to
    /// send and the first message, at most `tries` times while no answer comes in time
    /// or one of the wrong form, a second apart (G5 with the LED as Candela wants it).
    /// What the cooler had from Candela is forgotten: the pump and fans go out again
    /// with their next settings, and a channel let go of sends its let-go again with the
    /// next round of readings. What earlier failures left (the quiet second, since when
    /// nothing answers, the readings of the wrong form) is reset only once the cooler
    /// answered as one of these coolers.
    fn open_afresh(&mut self, tries: u32) -> LinkResult<()> {
        self.forget_sent();
        (self.readings, self.polled, self.poll_error, self.heard) = (Readings::default(), None, None, None);
        let colour = self.owed_colour.or(self.shown).and_then(lit);
        let (firmware, status) = identify_tries(&mut self.port, colour, self.timing, tries, true)?;
        (self.quiet, self.silent_since, self.odd_rounds, self.odd_now) = (None, None, 0, None);
        (self.reopen, self.in_use, self.odd_opens) = (false, false, 0);
        self.info.firmware = Some(wire::version(firmware));
        if let Some(st) = status {
            self.take_status(&st);
            self.shown = Some(colour.unwrap_or(Rgb::BLACK));
            self.owed_colour = None;
        } else {
            self.shown = None;
        }
        self.heard = Some(Instant::now());
        Ok(())
    }

    /// [`Cooler::open_afresh`] before an exchange that is due, one try: three answers in
    /// a row as none of these coolers would give close it; anything else leaves the
    /// opening due, tried again after the quiet second.
    fn open_again(&mut self) -> LinkResult<()> {
        match self.open_afresh(1) {
            Ok(()) => Ok(()),
            Err(Fault::Odd(why)) => {
                self.odd_opens += 1;
                if self.odd_opens >= IDENTITY_TRIES {
                    return Err(Fault::Other(self.answered_otherwise(&why)));
                }
                Err(Fault::Other(format!("its answer to the first message, opened again, is of the wrong form ({why})")))
            }
            Err(f) => {
                self.in_use = f == Fault::InUse;
                Err(f)
            }
        }
    }

    /// `f`'s exchanges in one opening of the cooler: through Silicon Labs' library
    /// opened once and closed after ([`Link::hold`]); raw USB claims it for each.
    fn at_once<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.port.hold();
        let r = f(self);
        self.port.unhold();
        r
    }

    /// Closes it after an answer of the wrong form to the identity: the reason, for
    /// the user.
    fn answered_otherwise(&mut self, why: &str) -> String {
        let why = format!("The {} answered as none of these coolers would ({why}): Candela leaves it alone.", self.info.name);
        tracing::warn!("{why}");
        self.closed = Some(why.clone());
        why
    }

    /// The fault of the exchange that failed, while readings and lighting keep quiet
    /// after it.
    fn waiting(&mut self) -> Option<Fault> {
        let (until, f) = self.quiet.as_ref()?;
        if Instant::now() < *until {
            return Some(f.clone());
        }
        self.quiet = None;
        None
    }

    /// One exchange of normal operation, its answer read by `read`: none once it is
    /// closed. A reading or a colour waits while it keeps quiet after one that failed,
    /// and so does the opening again, which comes before anything else; a setting of
    /// the pump or the fans always gets its try. While Candela steps aside only those
    /// settings go out ([`Device::set_fan`] lets only a let-go and full speed through),
    /// without the opening again.
    fn ask<T>(&mut self, m: &Message, read: impl FnOnce(&[u8]) -> Result<T, String>) -> LinkResult<T> {
        if let Some(why) = &self.closed {
            return Err(Fault::Other(why.clone()));
        }
        let aside = self.left();
        if let Some(why) = &aside
            && !m.sets_fans()
        {
            return Err(Fault::LeftTo(why.clone()));
        }
        // A decided exception (second fix round, point 4), as the rescue's: full speed,
        // a let-go and a stop put the cooler in its safe state, and the gate passes them
        // for this id only, so while Candela steps aside or waits they go out without
        // the opening again, even before the identity was ever sent. Any other setting
        // waits (`set` keeps it).
        let reopen = self.reopen && aside.is_none();
        if (!m.sets_fans() || reopen)
            && let Some(f) = self.waiting()
        {
            return Err(f);
        }
        if reopen
            && let Err(f) = self.open_again()
        {
            let r = Err(f);
            self.note(&r);
            return r;
        }
        let r = self.port.exchange(m).and_then(|reply| read(&reply).map_err(Fault::Odd));
        self.note(&r);
        r
    }

    /// A reading: `None` for an answer of the wrong form, which leaves the value
    /// missing; an exchange that failed otherwise is the error.
    fn reading<T>(&mut self, m: &Message, read: impl FnOnce(&[u8]) -> Result<T, String>) -> LinkResult<Option<T>> {
        match self.ask(m, read) {
            Ok(v) => Ok(Some(v)),
            Err(Fault::Odd(why)) => {
                tracing::debug!("{}: a reading not taken ({why})", self.info.name);
                self.odd_now = Some(why);
                Ok(None)
            }
            Err(f) => Err(f),
        }
    }

    /// A G5 message, whose answer is the status: taken as the readings.
    fn ask_g5(&mut self, m: &Message) -> LinkResult<()> {
        let command = m.command();
        let st = self.ask(m, |r| wire::status(r, command))?;
        self.take_status(&st);
        Ok(())
    }

    /// A G6 setting or colour message, whose answer echoes it.
    fn ask_g6(&mut self, m: &Message) -> LinkResult<()> {
        let command = m.command();
        self.ask(m, |r| wire::echoed(r, command))
    }

    /// A setting of normal operation, by variant.
    fn ask_set(&mut self, m: &Message) -> LinkResult<()> {
        match self.model.variant {
            Variant::G5 => self.ask_g5(m),
            Variant::G6 => self.ask_g6(m),
        }
    }

    fn take_status(&mut self, st: &Status) {
        let now = Instant::now();
        self.readings.liquid = Some((st.liquid, now));
        self.readings.pump_rpm = Some((st.pump_rpm, now));
        self.readings.fan_rpm[0] = Some((st.fan_rpm, now));
    }

    /// `f` as the device's error: a cooler that has given no answer at all for a while
    /// is closed and reported as not answering, so the service opens it afresh now and
    /// then.
    fn failed(&mut self, f: Fault) -> DeviceError {
        if let Some(why) = &self.closed {
            return DeviceError::NotAnswering(why.clone());
        }
        if f == Fault::InUse && self.left_to.is_some() {
            return DeviceError::Io(ICUE_HAS_IT.into());
        }
        let silent = self.silent_since.is_some_and(|t| t.elapsed() >= self.timing.silent);
        if silent && f == Fault::Timeout {
            let why = format!(
                "The {} stopped answering; Candela opens it again now and then. Its pump and fans keep their \
                 last setting until then.",
                self.info.name
            );
            tracing::warn!("{why}");
            self.closed = Some(why.clone());
            return DeviceError::NotAnswering(why);
        }
        f.into()
    }

    /// Sends `which`'s message for its duty when the cooler isn't known to have it.
    fn send(&mut self, which: Which, leaving: bool) -> DeviceResult<()> {
        let Some(duty) = self.channel(which).duty else {
            return Ok(());
        };
        let m = self.message(which, duty, leaving);
        // While Candela steps aside the cooler may have anything from iCUE: a let-go
        // that went out isn't sent again; a setting (full speed) goes out at once the
        // first time after a let-go or a lower speed, and the same again (fan control
        // sends it every tick while too hot) or after it failed waits for the driver's
        // own try, in one opening for all channels (third fix round, point 5), no
        // sooner than [`Timing::owed_every`] after the last try, this first one
        // included (fifth fix round, point 2): each opening and close disturbs another
        // program's reads. A repeat that waits is the error of the last try for as long
        // as the setting hasn't gone out, and only then `Ok`. A let-go is never such a
        // setting (fourth fix round, point 1): it clears what was tried, whether it goes
        // out, is there already or fails.
        let aside = self.left_to.is_some();
        if leaving {
            let ch = self.channel_mut(which);
            (ch.tried, ch.again, ch.unsent) = (None, false, None);
        }
        let ch = self.channel(which);
        if ch.sent.as_ref() == Some(&m) && (leaving || !aside) {
            return Ok(());
        }
        if aside && !leaving && ch.tried.as_ref() == Some(&m) {
            let ch = self.channel_mut(which);
            ch.again = true;
            return ch.unsent.clone().map_or(Ok(()), Err);
        }
        let r = self.ask_set(&m);
        let let_go = m == self.message(which, duty, true);
        let ch = self.channel_mut(which);
        let paced = aside && !leaving;
        if paced {
            (ch.tried, ch.again, ch.unsent) = (Some(m.clone()), r.is_err(), None);
            self.owed_tried = Some(Instant::now());
        }
        let ch = self.channel_mut(which);
        match r {
            Ok(()) => {
                ch.sent = Some(m);
                // Its let-go went out.
                ch.owed &= !let_go;
                Ok(())
            }
            Err(f) => {
                // Unless nothing went out, nobody knows what it has now.
                if reached(&f) {
                    ch.sent = None;
                }
                let e = self.failed(f);
                if paced {
                    self.channel_mut(which).unsent = Some(e.clone());
                }
                Err(e)
            }
        }
    }

    /// Nobody knows what the cooler has for the pump and the fans any more (after a
    /// configuration message that may have arrived): each goes out again with its next
    /// setting.
    fn forget_sent(&mut self) {
        for which in self.channels() {
            self.unsent(which);
        }
    }

    /// `which` isn't known to be on the cooler any more: fan control's next setting
    /// sends it again, and one already let go of owes its let-go.
    fn unsent(&mut self, which: Which) {
        let ch = self.channel_mut(which);
        ch.sent = None;
        ch.owed = !ch.managed && ch.duty.is_some();
    }

    /// The let-go of the channels that owe it, one try each (with a round of readings).
    /// While Candela steps aside, a channel whose setting that waits is its let-go too
    /// (full speed in a critical episode) gets it from [`Cooler::send_again`] instead
    /// (fifth fix round): sent as a let-go it would clear what was tried, so fan
    /// control's next tick would send the same once more at once.
    fn send_owed(&mut self) {
        for which in self.channels() {
            let ch = self.channel(which);
            let carried = ch.again && ch.duty.is_some_and(|d| ch.tried.as_ref() == Some(&self.message(which, d, true)));
            if !ch.owed || carried {
                continue;
            }
            match self.send(which, true) {
                Ok(()) => {
                    let ch = self.channel_mut(which);
                    (ch.owed, ch.managed) = (false, false);
                }
                Err(e) => tracing::debug!("{}, {}: its let-go again: {e}", self.info.name, self.id_of(which)),
            }
        }
    }

    /// After a stop (until the next start): whether `which` was let go of at `duty` and
    /// the cooler has that let-go. The service, trying again the let-go of another
    /// channel, sends every channel's exit setting again; this one stays let go of.
    fn let_go_at(&self, which: Which, duty: f32) -> bool {
        let ch = self.channel(which);
        self.stopped
            && !ch.managed
            && ch.duty == Some(duty)
            && ch.sent.as_ref() == Some(&self.message(which, duty, true))
    }

    /// Counts the rounds with a reading of the wrong form (the round's `r`): after
    /// [`ODD_ROUNDS`] in a row the warning says so, and the log once, until a round
    /// reads all right.
    fn tally(&mut self, r: &LinkResult<()>) {
        match (self.odd_now.take(), r) {
            (Some(why), _) => {
                self.odd_rounds = self.odd_rounds.saturating_add(1);
                if self.odd_rounds == ODD_ROUNDS {
                    tracing::warn!(
                        "{}: readings keep coming in a form Candela doesn't know ({why}); they aren't shown",
                        self.info.name
                    );
                }
            }
            (None, Ok(())) => self.odd_rounds = 0,
            (None, Err(_)) => {}
        }
    }

    /// After a G5 configuration message: what the cooler had from Candela for the pump
    /// and the fans, once more, in the order of section 7.2, and the let-go a channel
    /// owes. When one fails, neither it nor any after it is known to be on the cooler.
    fn restore(&mut self) -> DeviceResult<()> {
        let channels = self.channels();
        for (n, &which) in channels.iter().enumerate() {
            let ch = self.channel(which);
            let m = match (&ch.sent, ch.owed, ch.duty) {
                (Some(m), _, _) => m.clone(),
                (None, true, Some(duty)) => self.message(which, duty, true),
                _ => continue,
            };
            if let Err(f) = self.ask_g5(&m) {
                for &later in &channels[n..] {
                    self.unsent(later);
                }
                return Err(self.failed(f));
            }
            let ch = self.channel_mut(which);
            (ch.sent, ch.owed) = (Some(m), false);
        }
        Ok(())
    }

    /// One G6 round of readings: the liquid, the pump, each fan. A reading answered in
    /// the wrong form shows no value this round, and the round goes on; one without an
    /// answer ends it.
    fn g6_round(&mut self) -> LinkResult<()> {
        let now = Instant::now;
        let t = self.reading(&wire::g6_liquid(), wire::liquid)?;
        self.readings.liquid = t.map(|t| (t, now()));
        let p = self.reading(&wire::g6_pump_speed(), wire::pump_speed)?;
        self.readings.pump_rpm = p.map(|p| (p, now()));
        for c in 0..self.model.fans {
            let s = self.reading(&wire::g6_fan_speed(c), |r| wire::fan_speed(r, c))?;
            self.readings.fan_rpm[usize::from(c)] = s.map(|s| (s, now()));
        }
        Ok(())
    }

    /// The G5 status request: a status of the wrong form (not 32 bytes) shows no values
    /// this round.
    fn g5_round(&mut self) -> LinkResult<()> {
        match self.reading(&wire::g5_status(), |r| wire::status(r, command::STATUS))? {
            Some(st) => self.take_status(&st),
            None => self.readings = Readings::default(),
        }
        Ok(())
    }

    /// A round of readings, when none was tried for a second (G5: and no status came
    /// with another message within it), after the let-go a channel owes.
    fn poll_due(&mut self) -> DeviceResult<()> {
        if let Some(why) = &self.closed {
            return Err(DeviceError::NotAnswering(why.clone()));
        }
        let recent = |t: Option<Instant>| t.is_some_and(|t| t.elapsed() < POLL);
        if self.model.variant == Variant::G5 && recent(self.heard) {
            return Ok(());
        }
        if recent(self.polled) {
            return self.poll_error.clone().map_or(Ok(()), Err);
        }
        self.polled = Some(Instant::now());
        self.poll_error = None;
        // Candela steps aside: nothing is read, and the round waits without an error
        // (the warning says why).
        if self.left().is_some() {
            self.readings = Readings::default();
            self.retry_owed();
            return Ok(());
        }
        // One opening for the round, the let-go owed and a colour owed.
        let r = self.at_once(|c| {
            c.send_owed();
            let r = match c.model.variant {
                // A let-go owed went out: its answer is the status.
                Variant::G5 if recent(c.heard) => Ok(()),
                Variant::G5 => c.g5_round(),
                Variant::G6 => c.g6_round(),
            };
            if r.is_ok() {
                c.show_owed();
            }
            r
        });
        self.tally(&r);
        r.map_err(|f| {
            let e = self.failed(f);
            self.poll_error = Some(e.clone());
            e
        })
    }

    /// The duty the cooler runs `which` at from Candela, %, when fan control manages it
    /// and the cooler took it.
    fn duty_shown(&self, which: Which) -> Option<f32> {
        let ch = self.channel(which);
        let m = ch.sent.as_ref().filter(|_| ch.managed)?;
        Some(match (which, self.model.variant) {
            (Which::Pump, Variant::G5) => wire::g5_pump_percent(m.bytes()[1]),
            _ => f32::from(wire::fan_percent(ch.duty?)),
        })
    }

    /// Lets go of `which`: the pump at full speed (G5 its highest level), a fan at its
    /// last duty (a G6 fan below full speed on a curve instead), sent once more if the
    /// cooler may not have it. Fan control manages it until that went through. What was
    /// tried while Candela steps aside the let-go clears, gone through or not
    /// ([`Cooler::send`]; fourth fix round, point 1).
    fn leave(&mut self, which: Which) -> DeviceResult<()> {
        self.send(which, true)?;
        let ch = self.channel_mut(which);
        (ch.managed, ch.owed) = (false, false);
        Ok(())
    }

    /// A setting of `which`. While Candela steps aside, a let-go and full speed (a
    /// critical temperature) go out all the same; a lower duty is kept, for the let-go
    /// that follows it (fan control's exit setting, then the release) or for when
    /// Candela drives the cooler again.
    fn set(&mut self, which: Which, set: FanSet) -> DeviceResult<()> {
        let aside = self.left().is_some();
        match set {
            FanSet::Duty(d) => {
                let duty = self.fan_channel(which).clamp(d);
                if self.let_go_at(which, duty) {
                    return Ok(());
                }
                let ch = self.channel_mut(which);
                (ch.duty, ch.managed) = (Some(duty), true);
                // While Candela steps aside a let-go still owed stays owed; full speed
                // that waits doesn't once fan control asks for less, and the next full
                // speed (a new critical episode) goes out at once.
                ch.owed &= aside;
                if aside && duty < f32::from(FULL) {
                    (ch.tried, ch.again, ch.unsent) = (None, false, None);
                    return Ok(());
                }
                self.send(which, false)
            }
            FanSet::Hardware => Err(DeviceError::Unsupported(
                "nothing takes these channels over: give them a speed".into(),
            )),
            // A let-go that fails while Candela steps aside is owed: the driver tries it
            // again itself ([`Cooler::retry_owed`]).
            FanSet::Release => self.leave(which).inspect_err(|_| {
                if aside {
                    self.channel_mut(which).owed = true;
                }
            }),
        }
    }

    /// `c` on the LED: G5 the configuration message, then what the cooler had from
    /// Candela for the pump and the fans once more; G6 the colour list and "show".
    fn show(&mut self, c: Rgb) -> DeviceResult<()> {
        self.shown = None;
        let r = match self.model.variant {
            Variant::G5 => self.ask_g5(&wire::configuration(lit(c))),
            Variant::G6 => self
                .ask_g6(&wire::g6_colours(c))
                .and_then(|()| self.ask_g6(&wire::g6_show())),
        };
        if let Err(f) = r {
            // A configuration message that may have arrived may have changed what the
            // pump and the fans run at.
            if self.model.variant == Variant::G5 && reached(&f) {
                self.forget_sent();
            }
            return Err(self.failed(f));
        }
        self.shown = Some(c);
        if self.model.variant == Variant::G5 {
            self.restore()?;
        }
        Ok(())
    }

    /// The colour owed since Candela stepped aside, once the cooler was opened afresh
    /// (on G5 the identity carried it already); kept when it fails.
    fn show_owed(&mut self) {
        if let Some(c) = self.owed_colour.filter(|_| !self.reopen)
            && self.show(c).is_ok()
        {
            self.owed_colour = None;
        }
    }

    /// The rescue's exchange: as normal operation, but neither kept quiet by an earlier
    /// failure nor closed by silence; its answer checked, a G5 status taken.
    fn rescue_ask(&mut self, m: &Message) -> LinkResult<()> {
        let command = m.command();
        match self.model.variant {
            Variant::G5 => {
                let st = self
                    .port
                    .exchange(m)
                    .and_then(|r| wire::status(&r, command).map_err(Fault::Odd))?;
                self.take_status(&st);
                Ok(())
            }
            Variant::G6 => self
                .port
                .exchange(m)
                .and_then(|r| wire::echoed(&r, command).map_err(Fault::Odd)),
        }
    }

    /// Notes what the rescue left `which` at: full speed (a G5 pump its highest level),
    /// if `r` says it went out.
    fn rescued(&mut self, which: Which, m: Message, r: &LinkResult<()>) {
        let ch = self.channel_mut(which);
        ch.duty = Some(f32::from(FULL));
        ch.managed = false;
        ch.sent = r.is_ok().then_some(m);
    }
}

impl<L: Link> Device for Cooler<L> {
    fn facts(&self) -> candela_core::Facts {
        // Every one of them reads its coolant's temperature.
        candela_core::Facts { coolant: true, ..Default::default() }
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        if self.model.reads_only {
            return Capabilities {
                output: OutputMode::EffectsOnly,
                keepalive_ms: None,
                notes: Vec::new(),
            }
            .with_keepalive(KEEPALIVE)
            .with_note(NOTE_READS_ONLY);
        }
        let caps = Capabilities::still(EVERY).with_keepalive(KEEPALIVE);
        let caps = match self.model.variant {
            Variant::G5 => caps.with_note(NOTE_LEVELS).with_note(NOTE_STOP_G5),
            Variant::G6 => caps.with_note(NOTE_STOP_G6),
        };
        // Only through Corsair's driver can iCUE have the cooler.
        if self.port.takes_requests() { caps } else { caps.with_note(NOTE_ICUE) }
    }

    fn warning(&self) -> Option<String> {
        if let Some(why) = &self.closed {
            return Some(why.clone());
        }
        if let Some(app) = self.left_to {
            return Some(self.left_words(app));
        }
        if self.in_use {
            return Some(format!("The {} is {}.", self.info.name, link::IN_USE));
        }
        (self.odd_rounds >= ODD_ROUNDS).then(|| {
            format!(
                "Some readings of the {} come in a form Candela doesn't know, so they aren't shown.",
                self.info.name
            )
        })
    }

    /// Opens it afresh after a pause or the PC's sleep (section 7.6, instruction 9):
    /// clear to send and the first message again; the pump and fans go out again with
    /// the next settings, and a channel still let go of sends its let-go again with the
    /// next round of readings (the first message may have undone it). Nothing goes out
    /// at the first start: the opening did it all.
    fn start(&mut self) -> DeviceResult<()> {
        if let Some(why) = &self.closed {
            return Err(DeviceError::NotAnswering(why.clone()));
        }
        if !self.stopped {
            return Ok(());
        }
        // Candela steps aside: opened once it doesn't, before the first exchange.
        if self.left().is_some() {
            (self.stopped, self.reopen) = (false, true);
            self.forget_sent();
            return Ok(());
        }
        match self.at_once(|c| c.open_afresh(IDENTITY_TRIES)) {
            Ok(()) => {
                self.stopped = false;
                Ok(())
            }
            Err(Fault::Odd(why)) => Err(DeviceError::Protocol(self.answered_otherwise(&why))),
            // It stays stopped: the next start tries again.
            Err(f) => {
                self.in_use = f == Fault::InUse;
                Err(f.into())
            }
        }
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "expected {total} colours, got {}",
                colors.len()
            )));
        }
        let Some(&c) = colors.first() else {
            return Ok(());
        };
        if self.stopped {
            return Ok(());
        }
        // Candela steps aside: nothing goes out, and the frame isn't an error (the
        // warning says why). The colour shows once the cooler is opened afresh.
        if self.left().is_some() {
            self.owed_colour = Some(c);
            return Ok(());
        }
        if self.shown == Some(c) {
            self.owed_colour = None;
            return Ok(());
        }
        if let Some(f) = self.waiting() {
            return Err(self.failed(f));
        }
        let r = self.at_once(|me| me.show(c));
        if r.is_ok() {
            self.owed_colour = None;
        }
        r
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// Never: a colour goes out only when it changes.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    /// A round of readings once a second.
    fn keepalive(&mut self) -> DeviceResult<()> {
        if self.stopped {
            return Ok(());
        }
        self.poll_due()
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        channels_of(self.model.pid)
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        if self.model.reads_only {
            return match set {
                FanSet::Release => Ok(()),
                _ => Err(DeviceError::Unsupported("Candela only reads this cooler".into())),
            };
        }
        let which = self
            .which(channel)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        self.at_once(|c| c.set(which, set))
    }

    /// The emergency service's rescue on a cooler opened for it ([`detect_for_rescue`],
    /// instruction 8): G5 the pump at its highest level, then the full-speed fan curve,
    /// and when either failed for any reason but the cooler gone or in use, the
    /// configuration message once (the LED as last set, or dark) and both again; G6 the
    /// pump at 100 %, then every fan at 100 %. Every channel is set whichever were asked
    /// for: nothing gets slower than full speed. Each message's answer is checked, and no
    /// earlier failure holds one back. Nothing more goes out after it; the cooler keeps
    /// these until it loses power.
    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        if self.model.reads_only || self.closed.is_some() {
            let why = DeviceError::Unsupported("Candela sets nothing on this cooler".into());
            return sets.iter().map(|(c, _)| (c.clone(), Err(why.clone()))).collect();
        }
        let gone = |r: &LinkResult<()>| matches!(r, Err(Fault::Gone | Fault::InUse));
        // One opening for the rescue's messages.
        self.port.hold();
        let results: Vec<(Which, LinkResult<()>)> = match self.model.variant {
            Variant::G5 => {
                let pump = wire::g5_pump(f32::from(FULL));
                let fans = wire::g5_curve(&Curve::flat(FULL));
                let mut p = self.rescue_ask(&pump);
                let mut f = if gone(&p) { p.clone() } else { self.rescue_ask(&fans) };
                if (p.is_err() || f.is_err()) && !gone(&p) && !gone(&f) {
                    let colour = self.shown.and_then(lit);
                    let r = self.rescue_ask(&wire::configuration(colour));
                    self.shown = r.is_ok().then(|| colour.unwrap_or(Rgb::BLACK));
                    p = self.rescue_ask(&pump);
                    f = if gone(&p) { p.clone() } else { self.rescue_ask(&fans) };
                }
                self.rescued(Which::Pump, pump, &p);
                self.rescued(Which::Fan(0), fans, &f);
                vec![(Which::Pump, p), (Which::Fan(0), f)]
            }
            Variant::G6 => {
                let mut out = Vec::new();
                let pump = wire::g6_pump(f32::from(FULL));
                let mut last = self.rescue_ask(&pump);
                self.rescued(Which::Pump, pump, &last);
                out.push((Which::Pump, last.clone()));
                for c in 0..self.model.fans {
                    let fan = wire::g6_fan(c, f32::from(FULL));
                    if !gone(&last) {
                        last = self.rescue_ask(&fan);
                    }
                    self.rescued(Which::Fan(c), fan, &last);
                    out.push((Which::Fan(c), last.clone()));
                }
                out
            }
        };
        self.port.unhold();
        sets.iter()
            .map(|(id, _)| {
                let r = match self.which(id) {
                    None => Err(DeviceError::Unsupported(format!("no fan channel {id}"))),
                    Some(w) => results
                        .iter()
                        .find(|(x, _)| *x == w)
                        .map_or(Err(DeviceError::Disconnected), |(_, r)| r.clone().map_err(DeviceError::from)),
                };
                (id.clone(), r)
            })
            .collect()
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        if self.model.reads_only {
            return Vec::new();
        }
        // A failed round shows as missing readings.
        if !self.stopped {
            let _ = self.poll_due();
        }
        let r = self.readings;
        self.channels()
            .into_iter()
            .map(|w| {
                let rpm = match w {
                    Which::Pump => fresh(r.pump_rpm),
                    Which::Fan(i) => fresh(r.fan_rpm[usize::from(i)]),
                };
                FanReading::new(self.id_of(w), rpm.map(u32::from), self.duty_shown(w))
            })
            .collect()
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        if !self.stopped {
            let _ = self.poll_due();
        }
        let id = &self.info.id;
        let hardware = &self.info.name;
        let reading = |key: String, kind, label: String, value: f64| {
            SensorReading::new(format!("{id}/{key}"), hardware.clone(), kind, label, value)
        };
        let r = self.readings;
        let mut out = Vec::new();
        if let Some(t) = fresh(r.liquid) {
            out.push(reading("liquid".into(), SensorKind::Temperature, "Liquid temperature".into(), f64::from(t)));
        }
        // The cooler only read shows its speeds here, having no channels.
        if self.model.reads_only {
            if let Some(p) = fresh(r.pump_rpm) {
                out.push(reading("pump".into(), SensorKind::Fan, "Pump".into(), f64::from(p)));
            }
            for i in 0..usize::from(self.model.fans) {
                if let Some(s) = fresh(r.fan_rpm[i]) {
                    out.push(reading(format!("fan{}", i + 1), SensorKind::Fan, format!("Fan {}", i + 1), f64::from(s)));
                }
            }
        }
        out
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(match self.model.variant {
            Variant::G5 => NOTE_SLEEP_G5,
            Variant::G6 => NOTE_SLEEP_G6,
        })
    }

    /// Never: the cooler keeps its colour while the PC sleeps.
    fn show_sleep(&mut self, _: &SleepShow<'_>) -> DeviceResult<()> {
        Err(DeviceError::Unsupported("no lighting is sent to the cooler before the PC sleeps".into()))
    }

    /// The channels fan control still manages (no release came, or the let-go failed)
    /// are let go of as at a release (the pump at full speed, G5 its highest level). One
    /// whose let-go fails stays managed: fan control tries again once a tick, for at most
    /// 30 ticks (its exit settings, the release, this stop), then at the service's end.
    /// Until the next start, a channel already let go of is sent nothing for these tries
    /// (`let_go_at`). The LED keeps Candela's last colour until the cooler loses power.
    /// Whatever runs and whatever is known, the let-go goes out or the stop fails: while
    /// Candela steps aside for iCUE too, and a cooler closed with a channel still
    /// managed says it isn't let go of. One opening for the whole stop.
    fn stop(&mut self) -> DeviceResult<()> {
        self.stopped = true;
        if let Some(why) = &self.closed {
            if self.managed() {
                return Err(DeviceError::NotAnswering(why.clone()));
            }
            return Ok(());
        }
        self.at_once(|c| {
            let mut result = Ok(());
            for which in c.channels() {
                if c.channel(which).managed
                    && let Err(e) = c.leave(which)
                    && result.is_ok()
                {
                    result = Err(e);
                }
            }
            result
        })
    }

    fn fans_left_to(&self) -> Option<String> {
        self.left_to.map(str::to_string)
    }
}

/// How a cooler is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opening {
    /// For the service (section 7.1): the identity, then on G6 a first round of readings.
    Service,
    /// For the emergency service's rescue: steps 1 to 3 only, then its own messages
    /// ([`Device::rescue_fans`]); through Silicon Labs' library nothing, each try's
    /// messages open the cooler.
    Rescue,
}

/// Opens a cooler on `link`, as `opening` says. `place` is its USB port. While Candela
/// steps aside (`running`: iCUE or its Corsair service runs, through Corsair's driver),
/// or waits because the service doesn't know yet, the service's opening sends nothing:
/// the cooler is opened before its first exchange once neither runs. The rescue doesn't
/// ask.
pub(crate) fn connect<L: Link>(
    link: L,
    gate: Gate,
    place: &str,
    guard: Guard,
    timing: Timing,
    opening: Opening,
    running: Running,
) -> Result<Cooler<L>, String> {
    let model = gate.model();
    let name = format!("Corsair {}", model.name);
    let id = device_id(model.pid, place);
    let mut port = Port::new(link, gate, guard, timing.reply);
    let later = opening == Opening::Service && running() != MakersApp::NoneRuns;
    // One opening for the identity and the first round of readings.
    port.hold();
    let opened = match opening {
        _ if later => Ok((None, None)),
        Opening::Service => identify_tries(&mut port, None, timing, IDENTITY_TRIES, false)
            .map(|(firmware, status)| (Some(firmware), status)),
        // Through the library nothing: a try of the rescue that can't open the cooler is
        // followed by another (`rescue.rs`), each opening it for its messages.
        Opening::Rescue if !port.takes_requests() => Ok((None, None)),
        Opening::Rescue => clear_to_send(&mut port).map(|()| (None, None)),
    };
    // An opening that reached the library ends what an earlier one of this cooler kept
    // out of reach ([`OUT_OF_REACH`]); one stuck in it keeps that.
    if opening == Opening::Service && !later && !port.takes_requests() && !matches!(opened, Err(Fault::Stuck(_))) {
        line_gone(&id);
    }
    let (firmware, status) = opened.map_err(|f| {
        let why = opening_failed(f);
        tracing::warn!("{name} (usb {place}): {why}");
        why
    })?;
    let info = DeviceInfo {
        id,
        name,
        vendor: "Corsair".into(),
        kind: DeviceKind::Cooler,
        driver: DRIVER.into(),
        location: format!("usb {place}"),
        serial: None,
        firmware: firmware.map(wire::version),
        product: None,
    };
    let zones = if model.reads_only {
        Vec::new()
    } else {
        vec![ZoneInfo::new("Pump head", 1, ZoneLayout::Single)]
    };
    let mut cooler = Cooler {
        port,
        model,
        info,
        zones,
        timing,
        // G5: dark, from the configuration message.
        shown: status.map(|_| Rgb::BLACK),
        pump: Channel::default(),
        fans: vec![Channel::default(); usize::from(model.fans)],
        readings: Readings::default(),
        polled: None,
        poll_error: None,
        heard: firmware.map(|_| Instant::now()),
        quiet: None,
        silent_since: None,
        in_use: false,
        stopped: false,
        closed: None,
        odd_rounds: 0,
        odd_now: None,
        running,
        looked: None,
        left_to: None,
        reopen: later,
        odd_opens: 0,
        owed_colour: None,
        owed_tried: None,
    };
    match status {
        _ if later => {}
        Some(st) => cooler.take_status(&st),
        None if opening == Opening::Service => {
            cooler.polled = Some(Instant::now());
            let r = cooler.g6_round();
            cooler.tally(&r);
            if let Err(f) = r {
                cooler.poll_error = Some(f.into());
            }
        }
        None => {}
    }
    cooler.port.unhold();
    if later {
        let _ = cooler.left();
    }
    Ok(cooler)
}

/// The device id of the cooler with product id `pid` at USB `place`. No serial number:
/// the USB port tells twins apart (section 2).
fn device_id(pid: u16, place: &str) -> String {
    format!("{DRIVER}:{CORSAIR:04x}:{pid:04x}:{place}")
}

/// The note the service lists the `model` at USB `place` with instead of opening it,
/// when its mark leaves it alone (second fix round, point 2): only on Silicon Labs'
/// library, where Corsair's driver hung, and never for the rescue.
fn left_alone_by_mark(model: &Model, place: &str, way: &Way, opening: Opening, marks: &mark::Marks) -> Option<String> {
    held_back(model.pid, place, way, opening, marks).then(|| note(model, place, mark::NOTE_HUNG))
}

/// Whether a mark of this start of the PC holds back the cooler with product id `pid` at
/// USB `place`: only on Silicon Labs' library and for the service.
fn held_back(pid: u16, place: &str, way: &Way, opening: Opening, marks: &mark::Marks) -> bool {
    *way == Way::Library && opening == Opening::Service && marks.held_back(&device_id(pid, place))
}

/// What a cooler that isn't opened is listed with.
fn note(model: &Model, place: &str, why: &str) -> String {
    format!("Corsair {} (usb {place}): {why}", model.name)
}

// ---- Finding the coolers ----

/// What [`detect`] found.
#[derive(Default)]
pub struct Detected {
    pub devices: Vec<Found>,
    /// The place of every cooler on USB, opened or not ([`usb_path`]).
    pub present: Vec<String>,
    /// Coolers that couldn't be opened, and why, for the user.
    pub notes: Vec<String>,
}

/// A cooler that was opened, with its place and ids.
pub struct Found {
    pub path: String,
    pub ids: (u16, u16),
    pub device: Box<dyn Device>,
}

/// What Candela does with a model, for the lists of supported devices
/// ([`crate::listed`]): the EVGA and NZXT id nothing, the H80i PRO only readings.
pub(crate) fn driven(pid: u16) -> crate::listing::Driven {
    match model_of(CORSAIR, pid) {
        _ if pid == RECOGNISED_ONLY.1 => crate::listing::Driven::Not,
        Some(m) if m.reads_only => crate::listing::READ_ONLY,
        _ => crate::listing::Driven::All,
    }
}

/// The systems Candela drives these coolers on (section 3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum System {
    Linux,
    Windows,
    /// Nothing is looked for or opened.
    Other,
}

impl System {
    pub(crate) const THIS: System = if cfg!(target_os = "linux") {
        System::Linux
    } else if cfg!(windows) {
        System::Windows
    } else {
        System::Other
    };
}

/// How a cooler is reached (section 3.3, the lead's decision 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// Raw USB ([`usb::UsbLink`]): usbfs on Linux, WinUSB on Windows where the user put
    /// it on the cooler.
    RawUsb,
    /// Silicon Labs' library over Corsair's driver ([`library::LibLink`]).
    Library,
    /// None: left alone, and why.
    LeftAlone(String),
}

/// Not opened: neither Corsair's driver nor WinUSB has it.
const NEEDS_DRIVER: &str = "needs Corsair's driver (iCUE installs it) or WinUSB; see Settings › This PC";
/// Not opened: another system.
const ELSEWHERE: &str = "Candela drives these coolers on Linux and Windows only";

/// The one place that picks the way in, by system and the driver that has the cooler
/// (on Windows the device's service). Nothing is ever detached, bound or written to the
/// system.
pub(crate) fn way_in(system: System, driver: Option<&str>) -> Way {
    match system {
        // No driver binds these ids (section 3.3); one that holds interface 0 makes the
        // claim fail, and the cooler is left to it.
        System::Linux => Way::RawUsb,
        System::Windows => match driver {
            Some(d) if d.eq_ignore_ascii_case(crate::usbxpress::SERVICE) => Way::Library,
            Some(d) if d.eq_ignore_ascii_case("winusb") => Way::RawUsb,
            None => Way::LeftAlone(NEEDS_DRIVER.into()),
            Some(d) => {
                Way::LeftAlone(format!("its driver ({d}) is neither Corsair's nor WinUSB; see Settings › This PC"))
            }
        },
        System::Other => Way::LeftAlone(ELSEWHERE.into()),
    }
}

/// Whether coolers are looked for here.
const HERE: bool = !matches!(System::THIS, System::Other);

/// Which of Corsair's programs counts for a cooler reached `way` (`look`: which runs, by
/// maker, from the service's list). Only through Corsair's driver can iCUE have the
/// cooler (section 3.3), so only there, for the service, iCUE and its Corsair service
/// count ([`icue_only`]); on raw USB (Linux, WinUSB) none does, and a claim another
/// program holds says it; the rescue never asks.
fn programs_for(way: &Way, opening: Opening, look: fn(&str) -> MakersApp) -> Running {
    match (way, opening) {
        (Way::Library, Opening::Service) => Box::new(move || icue_only(look("Corsair"))),
        _ => Box::new(|| MakersApp::NoneRuns),
    }
}

/// iCUE and its Corsair service (the service's list names them iCUE) out of Corsair's
/// programs; not known stays not known. Open Link Hub doesn't count: it reaches these
/// coolers through Linux's usbfs only.
fn icue_only(now: MakersApp) -> MakersApp {
    match now {
        MakersApp::Runs(ICUE) | MakersApp::NotKnown => now,
        MakersApp::Runs(_) | MakersApp::NoneRuns => MakersApp::NoneRuns,
    }
}

/// The place of a cooler Candela drives, as `usb:1b1c:<pid>:<bus>-<ports>`; `None` for
/// any other USB device, and on other systems than Linux and Windows.
pub fn usb_path(info: &nusb::DeviceInfo) -> Option<String> {
    let model = model_of(info.vendor_id(), info.product_id()).filter(|_| HERE)?;
    Some(format!("usb:{CORSAIR:04x}:{:04x}:{}", model.pid, crate::lianli_wireless::place(info)))
}

fn coolers() -> Vec<(&'static Model, nusb::DeviceInfo)> {
    if !HERE {
        return Vec::new();
    }
    use nusb::MaybeFuture;
    match nusb::list_devices().wait() {
        Ok(list) => list
            .filter_map(|d| Some((model_of(d.vendor_id(), d.product_id())?, d)))
            .collect(),
        Err(e) => {
            tracing::debug!("{DRIVER}: listing USB devices: {e}");
            Vec::new()
        }
    }
}

/// The driver that has a cooler, and Windows' instance id of it: on Windows the
/// device's service as Windows names it; nothing elsewhere.
fn driver_of(info: &nusb::DeviceInfo) -> (Option<String>, String) {
    #[cfg(windows)]
    {
        (info.driver().map(str::to_string), info.instance_id().to_string_lossy().into_owned())
    }
    #[cfg(not(windows))]
    {
        let _ = info;
        (None, String::new())
    }
}

/// For the This PC page (fourth fix round, point 4): the short sentence that says a mark
/// of this start of the PC holds back the connected cooler `info` (only on Corsair's
/// driver, through Silicon Labs' library; fifth fix round, point 4: not the whole note),
/// or `None`. Nothing is opened and nothing is sent.
pub fn left_alone(info: &nusb::DeviceInfo) -> Option<&'static str> {
    let model = model_of(info.vendor_id(), info.product_id())?;
    let place = crate::lianli_wireless::place(info);
    let way = way_in(System::THIS, driver_of(info).0.as_deref());
    page_note(model.pid, &place, &way, &mark::marks())
}

/// [`left_alone`] by the cooler's product id, USB place and way in.
fn page_note(pid: u16, place: &str, way: &Way, marks: &mark::Marks) -> Option<&'static str> {
    held_back(pid, place, way, Opening::Service, marks).then_some(mark::NOTE_HUNG_SHORT)
}

/// Names of the coolers on USB, for the "found but not opened" list (nothing is
/// opened).
pub fn present() -> Vec<String> {
    coolers()
        .iter()
        .map(|(m, _)| format!("Corsair {}", m.name))
        .collect()
}

/// Finds the coolers on USB and opens those `wanted` takes, by place and ids. Never
/// `2433:b200` or any id but the ten of section 2, and nothing on other systems than
/// Linux and Windows.
pub fn detect(wanted: &dyn Fn(&str, (u16, u16)) -> bool) -> Detected {
    find(wanted, Opening::Service)
}

/// The same for the emergency service's rescue: each cooler opened with steps 1 to 3
/// of section 7.1 only (no identity, no readings), for [`Device::rescue_fans`]; on
/// Silicon Labs' library, loaded under the same checks, nothing goes out before the
/// rescue's own messages.
pub fn detect_for_rescue(wanted: &dyn Fn(&str, (u16, u16)) -> bool) -> Detected {
    find(wanted, Opening::Rescue)
}

fn find(wanted: &dyn Fn(&str, (u16, u16)) -> bool, opening: Opening) -> Detected {
    let mut out = Detected::default();
    for (model, info) in coolers() {
        let Some(path) = usb_path(&info) else {
            continue;
        };
        out.present.push(path.clone());
        let ids = (CORSAIR, model.pid);
        if !wanted(&path, ids) {
            continue;
        }
        let Some(gate) = Gate::for_device(info.vendor_id(), info.product_id()) else {
            continue;
        };
        let place = crate::lianli_wireless::place(&info);
        let (driver, instance) = driver_of(&info);
        let way = way_in(System::THIS, driver.as_deref());
        if let Some(note) = left_alone_by_mark(model, &place, &way, opening, &mark::marks()) {
            out.notes.push(note);
            continue;
        }
        let running = programs_for(&way, opening, makers_program);
        let opened = match way {
            Way::RawUsb => usb::UsbLink::open(&info, model)
                .and_then(|link| connect(link, gate, &place, Guard::new(), Timing::REAL, opening, running))
                .map(|c| Box::new(c) as Box<dyn Device>),
            Way::Library => match crate::usbxpress::library::loaded() {
                crate::usbxpress::library::Loaded::Ready(runner) => {
                    let link = library::LibLink::new(runner, model.pid, instance);
                    connect(link, gate, &place, Guard::new(), Timing::REAL, opening, running)
                        .map(|c| Box::new(c) as Box<dyn Device>)
                }
                other => Err(format!("{}; see Settings › This PC", other.why().unwrap_or_default())),
            },
            Way::LeftAlone(why) => Err(why),
        };
        match opened {
            Ok(device) => out.devices.push(Found {
                path,
                ids,
                device,
            }),
            Err(why) => out.notes.push(note(model, &place, &why)),
        }
    }
    out
}
