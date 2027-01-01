//! What a test run found out about a fan or pump ([`super::measure`]): its speed at
//! each duty, the duty at which it stops and the one at which it starts again from
//! standstill. Saved per channel (`fan_measured` in the configuration), apart from the
//! channel's settings: it belongs to the fan on this PC, not to a profile or an export.
//!
//! It only counts for the controller and the number of fans it was measured on
//! ([`Measured::fits`]). A fan swapped for another shows in its speed: [`Watch`]
//! compares the speed with the measured one at the same duty.

use candela_core::{DeviceInfo, FanChannel, FanKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

/// Most points a table may have (a test run makes 12 or so).
const MAX_POINTS: usize = 64;

/// One channel's measurement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    /// When, Unix seconds.
    pub at: u64,
    /// What it was measured on: the controller's driver and product, and the number
    /// of fans on the channel.
    pub driver: String,
    pub controller: String,
    pub fans: u8,
    /// `[duty %, rpm]` where it turned, rising.
    pub points: Vec<[f64; 2]>,
    /// The highest duty at which it stood still; none when it turned at every duty the
    /// channel runs at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<f64>,
    /// The duty at which it started again from standstill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<f64>,
}

/// What may happen to a channel at low speed. Asked anew each time, of what the channel is
/// now: one measured as a fan may have been made a pump since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// It moves a cooler's water: it must turn at every speed, and 0 rpm is an alarm
    /// whatever was measured.
    Pump,
    /// It must turn at every speed too: a header that may be the processor cooler's, a
    /// graphics card's fan.
    Turns,
    /// A fan that may stand.
    MayStop,
}

/// Channels whose lowest speed is this or more never stop their fan on purpose, percent.
const ALWAYS_TURNS: f32 = 30.0;
/// A pump in the languages of the website, as people name a header it is plugged into.
const PUMPS: [&str; 3] = ["pump", "pompe", "bomba"];

/// Whether `name` says that a pump is there.
pub fn names_a_pump(name: &str) -> bool {
    let name = name.to_lowercase();
    PUMPS.iter().any(|p| name.contains(p))
}

/// Whether the user says a pump is plugged into a channel: "Connected here", else its
/// name (`label`).
pub fn says_pump(label: Option<&str>, connected: Option<super::config::Connected>) -> bool {
    match connected {
        Some(c) => c == super::config::Connected::Pump,
        None => label.is_some_and(names_a_pump),
    }
}

/// The floor of a fan channel that the user named a pump ([`counted`]), percent: what
/// the pump presets keep to.
pub const NAMED_PUMP_FLOOR: f32 = 50.0;

/// `ch` as fan control counts it, `pump` when the user says a pump is plugged in
/// ([`says_pump`]): a fan channel with a pump ("Pump" on a motherboard header) is a pump,
/// with the pump presets, a floor of [`NAMED_PUMP_FLOOR`] and full speed when it stands
/// still (once it has turned since the start, see [`super::control::Under::named_pump`]).
/// Its own name doesn't count here (a board calls a header "AIO_PUMP" whatever is
/// plugged in), only the user's word. A pump channel stays one.
pub fn counted(ch: &FanChannel, pump: bool) -> FanChannel {
    if ch.kind != FanKind::Fan || !pump {
        return ch.clone();
    }
    FanChannel {
        kind: FanKind::Pump,
        floor: Some(ch.floor.unwrap_or(0.0).max(NAMED_PUMP_FLOOR)),
        ..ch.clone()
    }
}

/// Whether [`counted`] makes a pump of `ch`.
pub fn named_pump(ch: &FanChannel, pump: bool) -> bool {
    ch.kind == FanKind::Fan && pump
}

impl Role {
    /// Of `ch`, `pump` when the user says a pump is plugged in ([`says_pump`]).
    pub fn of(ch: &FanChannel, pump: bool) -> Self {
        if ch.kind == FanKind::Pump || names_a_pump(&ch.name) || pump {
            Role::Pump
        } else if !ch.can_stop && ch.lowest_duty() >= ALWAYS_TURNS {
            Role::Turns
        } else {
            Role::MayStop
        }
    }
}

/// Measurements by device id, then channel id.
pub type All = BTreeMap<String, BTreeMap<String, Measured>>;

/// Where a fan stops and starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    /// It stands still at this duty and below.
    pub stopped: f64,
    /// The lowest duty at which it kept turning.
    pub lowest: f64,
    /// From standstill it turns from here on.
    pub starts: f64,
}

impl Measured {
    /// Made from what a run saw, in any order: `[duty, rpm]` where it turned.
    pub fn new(at: u64, info: &DeviceInfo, ch: &FanChannel, points: &[[f64; 2]]) -> Self {
        let mut points = points.to_vec();
        points.sort_by(|a, b| a[0].total_cmp(&b[0]));
        points.dedup_by(|a, b| a[0] == b[0]);
        // More duty is never less speed: a reading a little off would make rpm mean two
        // duties.
        let mut most: f64 = 0.0;
        for p in &mut points {
            most = most.max(p[1].round());
            p[1] = most;
        }
        Self {
            at,
            driver: info.driver.clone(),
            controller: info.name.clone(),
            fans: ch.fans,
            points,
            stopped_at: None,
            starts_at: None,
        }
    }

    /// It was measured on this controller with as many fans, and the table can be used
    /// (the file may have been edited by hand).
    pub fn fits(&self, info: &DeviceInfo, ch: &FanChannel) -> bool {
        self.driver == info.driver && self.controller == info.name && self.fans == ch.fans && self.sound()
    }

    fn sound(&self) -> bool {
        let duty = |d: f64| (0.0..=100.0).contains(&d);
        (2..=MAX_POINTS).contains(&self.points.len())
            && self.points.iter().all(|[d, r]| duty(*d) && r.is_finite() && *r > 0.0)
            && self.points.windows(2).all(|w| w[0][0] < w[1][0] && w[0][1] <= w[1][1])
            && [self.stopped_at, self.starts_at].into_iter().flatten().all(duty)
            && self.stopped_at.is_none_or(|s| s < self.points[0][0])
    }

    /// Where it stops and starts, for a fan that stopped in the run. Only one that may stop
    /// has that: standing still is never normal for a pump, whatever was measured (as a
    /// fan, before the user said what it is, or on a bad reading).
    pub fn edge(&self, role: Role) -> Option<Edge> {
        if role != Role::MayStop {
            return None;
        }
        let (stopped, lowest) = (self.stopped_at?, self.points.first()?[0]);
        Some(Edge { stopped, lowest, starts: self.starts_at?.max(lowest) })
    }

    /// The lowest duty at which one that must always turn did: what it runs at least at.
    /// (Of a pump nothing measured counts; its floor does.)
    pub fn turns_from(&self, role: Role) -> Option<f64> {
        self.points.first().filter(|_| role == Role::Turns).map(|p| p[0])
    }

    /// Its speed at `duty`, between the points in a straight line.
    pub fn rpm_at(&self, duty: f64) -> f64 {
        super::curve::duty_at(&self.points, duty, false)
    }
}

/// The measurement of `channel`, if it has one that counts for it.
pub fn of<'a>(all: &'a All, info: &DeviceInfo, ch: &FanChannel) -> Option<&'a Measured> {
    all.get(&info.id)?.get(&ch.id).filter(|m| m.fits(info, ch))
}

/// How a fan's speed compares with the measured one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Off {
    Slower,
    Faster,
}

/// A fan takes this long to get to a new speed, and controllers report late: its speed
/// is compared with the slowest and the fastest it was asked for in that time.
const LAG: Duration = Duration::from_secs(12);
/// Clearly off for this long without a break.
const OFF_FOR: Duration = Duration::from_secs(60);
/// Slower than this share of the measured speed is clearly slower, and no longer from
/// the second on (three fans on one channel of which one stands: two thirds).
const SLOWER: [f64; 2] = [0.75, 0.82];
const FASTER: [f64; 2] = [1.35, 1.25];
/// A difference smaller than this isn't clear, rpm.
const LEAST: f64 = 100.0;

/// Compares a channel's speed with the measured one, from tick to tick.
#[derive(Debug, Default)]
pub struct Watch {
    /// The duties of the last [`LAG`].
    asked: VecDeque<(Instant, f64)>,
    since: Option<(Off, Instant)>,
    off: Option<Off>,
}

impl Watch {
    /// Takes a tick's duty and speed. A fan that stands still isn't slow: that is a
    /// stall, and said as one.
    pub fn saw(&mut self, now: Instant, m: Option<&Measured>, duty: Option<f64>, rpm: Option<u32>) {
        let (Some(m), Some(duty)) = (m, duty) else {
            *self = Self::default();
            return;
        };
        self.asked.push_back((now, duty));
        // (The one in force when that time began counts too.)
        while self.asked.get(1).is_some_and(|(t, _)| now.saturating_duration_since(*t) >= LAG) {
            self.asked.pop_front();
        }
        let whole = self.asked.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) >= LAG);
        let Some(rpm) = rpm.filter(|r| *r > 0 && whole).map(f64::from) else {
            self.since = None;
            return;
        };
        let duties = || self.asked.iter().map(|(_, d)| *d);
        let least = duties().fold(f64::INFINITY, f64::min);
        let (slow, fast) = (m.rpm_at(least), m.rpm_at(duties().fold(0.0, f64::max)));
        // Below the slowest measured the table knows nothing.
        let known = least >= m.points[0][0];
        let i = |o: Off| usize::from(self.off == Some(o));
        let now_off = if known && rpm < slow * SLOWER[i(Off::Slower)] && slow - rpm >= LEAST {
            Some(Off::Slower)
        } else if rpm > fast * FASTER[i(Off::Faster)] && rpm - fast >= LEAST {
            Some(Off::Faster)
        } else {
            None
        };
        self.since = match (now_off, self.since) {
            (None, _) => None,
            (Some(o), Some((was, t))) if o == was => Some((o, t)),
            (Some(o), _) => Some((o, now)),
        };
        match self.since {
            None => self.off = None,
            Some((o, t)) if now.saturating_duration_since(t) >= OFF_FOR => self.off = Some(o),
            Some(_) => {}
        }
    }

    pub fn off(&self) -> Option<Off> {
        self.off
    }
}

/// Forgets a channel's measurement; false when it had none.
pub fn remove(all: &mut All, device: &str, channel: &str) -> bool {
    let Some(m) = all.get_mut(device) else {
        return false;
    };
    let had = m.remove(channel).is_some();
    if m.is_empty() {
        all.remove(device);
    }
    had
}

#[cfg(test)]
pub(super) mod tests {
    #[test]
    fn a_fan_channel_the_user_named_a_pump_counts_as_one() {
        let named = |name: Option<&str>| says_pump(name, None);
        let header = FanChannel::fan("fan2", "AIO_PUMP", 1).with_min_duty(20.0);
        assert_eq!(counted(&header, named(None)), header, "the board's name alone doesn't");
        assert_eq!(counted(&header, named(Some("Loop"))), header);
        for name in ["Pump", "D5 pump", "Pompe", "Bomba"] {
            let ch = counted(&header, named(Some(name)));
            assert_eq!((ch.kind, ch.floor, ch.lowest_duty()), (FanKind::Pump, Some(50.0), 50.0), "{name}");
            assert!(named_pump(&header, named(Some(name))));
        }
        let real = FanChannel::pump("pump", "Pump", 60.0);
        assert_eq!(counted(&real, named(Some("Pump"))), real);
        assert!(!named_pump(&real, named(Some("Pump"))));
    }

    /// "Connected here" says it, whatever the name: a pump on a header called "AIO"
    /// gets a pump's protection; "Fan" keeps a header named "Pump" a fan, but a pump
    /// header stays a pump.
    #[test]
    fn connected_here_says_what_is_plugged_in() {
        use super::super::config::Connected;
        let header = FanChannel::fan("fan2", "Fan 2", 1);
        assert!(says_pump(Some("AIO"), Some(Connected::Pump)));
        assert!(says_pump(None, Some(Connected::Pump)));
        assert!(!says_pump(Some("Pump"), Some(Connected::Fan)));
        let ch = counted(&header, says_pump(Some("AIO"), Some(Connected::Pump)));
        assert_eq!(ch, counted(&header, says_pump(Some("Pump"), None)), "exactly the protection a name gives");
        assert_eq!((ch.kind, ch.lowest_duty()), (FanKind::Pump, 50.0));
        assert_eq!(Role::of(&header, says_pump(Some("AIO"), Some(Connected::Pump))), Role::Pump);
        assert_eq!(counted(&header, says_pump(Some("Pump"), Some(Connected::Fan))), header);
        let real = FanChannel::pump("pump", "Pump", 60.0);
        assert_eq!(counted(&real, says_pump(None, Some(Connected::Fan))), real);
        assert_eq!(Role::of(&real, false), Role::Pump);
    }

    use super::*;
    use candela_core::DeviceKind;

    pub fn info(driver: &str, name: &str) -> DeviceInfo {
        DeviceInfo {
            id: "hub".into(),
            name: name.into(),
            vendor: String::new(),
            kind: DeviceKind::Fan,
            driver: driver.into(),
            location: String::new(),
            serial: None,
            firmware: None,
            product: None,
        }
    }

    /// A fan that stops at 21 %, turns from 24 % on (500 rpm) to 2100 at 100 %, and
    /// starts at 30 %.
    pub fn stops() -> Measured {
        let ch = FanChannel::fan("port1", "Port 1", 3);
        let mut m = Measured::new(1, &info("d", "Hub"), &ch, &[[100.0, 2100.0], [50.0, 1050.4], [24.0, 500.0]]);
        (m.stopped_at, m.starts_at) = (Some(21.0), Some(30.0));
        m
    }

    #[test]
    fn a_table_rises_and_belongs_to_its_controller() {
        let ch = FanChannel::fan("port1", "Port 1", 3);
        let m = stops();
        assert_eq!(m.points, [[24.0, 500.0], [50.0, 1050.0], [100.0, 2100.0]]);
        assert_eq!((m.rpm_at(10.0), m.rpm_at(37.0), m.rpm_at(75.0)), (500.0, 775.0, 1575.0));
        assert_eq!(m.edge(Role::MayStop), Some(Edge { stopped: 21.0, lowest: 24.0, starts: 30.0 }));
        assert!(m.fits(&info("d", "Hub"), &ch));
        assert!(!m.fits(&info("d", "Another hub"), &ch) && !m.fits(&info("e", "Hub"), &ch));
        assert!(!m.fits(&info("d", "Hub"), &FanChannel::fan("port1", "Port 1", 2)), "a fan fewer");
        // A reading a little off: never less speed for more duty.
        let odd = Measured::new(1, &info("d", "Hub"), &ch, &[[50.0, 1000.0], [40.0, 1010.0], [100.0, 2000.0]]);
        assert_eq!(odd.points, [[40.0, 1010.0], [50.0, 1010.0], [100.0, 2000.0]]);
        // Written by hand: not used.
        let bad = |change: &dyn Fn(&mut Measured)| {
            let mut m = stops();
            change(&mut m);
            m.fits(&info("d", "Hub"), &ch)
        };
        assert!(!bad(&|m| m.points.truncate(1)));
        assert!(!bad(&|m| m.points[1][0] = 24.0));
        assert!(!bad(&|m| m.points[2][1] = f64::NAN));
        assert!(!bad(&|m| m.starts_at = Some(130.0)));
        assert!(!bad(&|m| m.stopped_at = Some(30.0)));
        // Never stopped: no edge.
        assert_eq!(Measured { stopped_at: None, starts_at: None, ..stops() }.edge(Role::MayStop), None);
    }

    /// Whatever a table says of stopping, it only counts for a fan that may stand now.
    #[test]
    fn only_a_fan_that_may_stand_has_a_speed_it_stops_at() {
        let header = |low: f32| FanChannel::fan("fan2", "Fan 2", 1).with_min_duty(low);
        let role = |ch: &FanChannel, label: Option<&str>| Role::of(ch, says_pump(label, None));
        assert_eq!(role(&FanChannel::pump("pump", "Drive", 50.0), None), Role::Pump);
        assert_eq!(role(&header(0.0), None), Role::MayStop);
        assert_eq!(role(&header(20.0).with_stop(true), Some("Front")), Role::MayStop);
        assert_eq!(role(&header(30.0), None), Role::Turns, "the processor's, or one without a name");
        assert_eq!(role(&FanChannel::fan("fan7", "AIO_PUMP", 1).with_stop(true), None), Role::Pump);
        for name in ["Pumpe", "W_PUMP+", "Pompe", "Bomba de agua", "Bomba d'água"] {
            assert_eq!(role(&header(0.0), Some(name)), Role::Pump, "{name}");
        }
        let m = stops();
        assert!(m.edge(Role::MayStop).is_some());
        assert_eq!((m.edge(Role::Pump), m.edge(Role::Turns)), (None, None));
        assert_eq!([Role::Pump, Role::Turns, Role::MayStop].map(|r| m.turns_from(r)), [None, Some(24.0), None]);
    }

    #[test]
    fn slower_than_measured_takes_a_minute_of_clearly_slower() {
        let (t0, m) = (Instant::now(), stops());
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut w = Watch::default();
        // Another duty each few seconds and a fan that follows late: never off.
        for s in 0..300 {
            let duty = if (s / 6) % 2 == 0 { 50.0 } else { 80.0 };
            let late = if ((s + 600 - 5) / 6) % 2 == 0 { 50.0 } else { 80.0 };
            w.saw(at(s), Some(&m), Some(duty), Some(m.rpm_at(late) as u32));
            assert_eq!(w.off(), None, "at {s} s");
        }
        // One of three fans on the channel stands: two thirds of the speed.
        let mut w = Watch::default();
        for s in 0..70 {
            w.saw(at(s), Some(&m), Some(80.0), Some(1120));
            assert_eq!(w.off(), None, "at {s} s");
        }
        for s in 70..75 {
            w.saw(at(s), Some(&m), Some(80.0), Some(1120));
        }
        assert_eq!(w.off(), Some(Off::Slower));
        // A little faster isn't enough to take it back, the measured speed is.
        w.saw(at(75), Some(&m), Some(80.0), Some(1300));
        assert_eq!(w.off(), Some(Off::Slower));
        w.saw(at(76), Some(&m), Some(80.0), Some(1650));
        assert_eq!(w.off(), None);
        // Another fan, much faster.
        for s in 80..160 {
            w.saw(at(s), Some(&m), Some(80.0), Some(2900));
        }
        assert_eq!(w.off(), Some(Off::Faster));
        // Standing still is a stall, not slow; without readings or a measurement nothing is said.
        for (rpm, m) in [(Some(0), Some(&m)), (None, Some(&m)), (Some(100), None)] {
            let mut w = Watch::default();
            (0..200).for_each(|s| w.saw(at(s), m, Some(80.0), rpm));
            assert_eq!(w.off(), None, "{rpm:?}");
        }
    }

    #[test]
    fn a_measurement_is_forgotten() {
        let mut all: All = BTreeMap::from([("hub".to_string(), BTreeMap::from([("port1".to_string(), stops())]))]);
        assert!(!remove(&mut all, "hub", "port2") && !remove(&mut all, "x", "port1"));
        assert!(remove(&mut all, "hub", "port1"));
        assert!(all.is_empty());
    }
}
