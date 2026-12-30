//! A run's readings for the page (`GET /api/gpu-test/samples`): one point a
//! second at most, with the step and the values that were on the card then, kept
//! in memory from the run's start until the next one starts.

use candela_gputest::coverage::Sample;
use candela_gputest::pattern::StepKind;
use serde::Serialize;
use std::collections::VecDeque;

/// Points are at least this far apart, ms (readings come every 500 ms, a little
/// early at times).
const APART_MS: i64 = 950;
/// Four hours of them.
const MAX_POINTS: usize = 4 * 3600;

/// One reading.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Point {
    /// When, ms since 1970: later than the point before.
    pub at: i64,
    pub clock_mhz: Option<f64>,
    pub volt_mv: Option<f64>,
    pub power_w: Option<f64>,
    pub temp_c: Option<f64>,
    pub hotspot_c: Option<f64>,
    pub vram_c: Option<f64>,
    /// The highest current of a 12 V pin of the card's power plug.
    pub pin_a: Option<f64>,
    pub load_pct: Option<f64>,
    /// The step that ran; `None` before the first and after the last.
    pub step: Option<&'static str>,
    pub group: Option<usize>,
}

/// What a group of steps was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    /// The stock measurement, or a test on a card at stock.
    Stock,
    /// Values a search tries.
    Try,
    /// The confirmation of its result.
    Confirm,
    /// The result's measurement, or a test with the card's own values on it.
    Result,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupState {
    Now,
    Held,
    Failed,
    Stopped,
}

/// The values that were on the card for a stretch of the run.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Group {
    pub id: usize,
    pub kind: GroupKind,
    /// "Stock", or the values: "+90 MHz · 1950 MHz".
    pub text: String,
    pub state: GroupState,
}

/// The run's points and groups.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Log {
    points: VecDeque<Point>,
    groups: Vec<Group>,
    power_limit_w: Option<f64>,
    pins: bool,
}

/// The group of a run that leaves the card as it is: stock, or its values `text`.
pub fn on_card(text: &str) -> (GroupKind, String) {
    if text.is_empty() { (GroupKind::Stock, "Stock".into()) } else { (GroupKind::Result, text.into()) }
}

/// What the route answers.
#[derive(Clone, Debug, Serialize)]
pub struct View<'a> {
    pub run: Option<&'a str>,
    pub card: Option<&'a str>,
    pub power_limit_w: Option<f64>,
    /// What a pin is rated for; `None` while no pin has been read.
    pub pin_rating_a: Option<f64>,
    pub points: Vec<Point>,
    pub groups: &'a [Group],
    pub next: i64,
}

impl Log {
    /// Takes a reading, unless the last point is less than a second old.
    pub fn add(&mut self, r: &Sample, step: Option<StepKind>) {
        self.power_limit_w = r.power_limit_w.or(self.power_limit_w);
        self.pins |= r.pin_a.is_some();
        if self.points.back().is_some_and(|p| r.at_ms - p.at < APART_MS) {
            return;
        }
        if self.points.len() >= MAX_POINTS {
            self.points.pop_front();
        }
        self.points.push_back(Point {
            at: r.at_ms,
            clock_mhz: r.clock_mhz,
            volt_mv: r.voltage_mv,
            power_w: r.power_w,
            temp_c: r.temp_c,
            hotspot_c: r.hotspot_c,
            vram_c: r.mem_temp_c,
            pin_a: r.pin_a,
            load_pct: r.load_pct,
            step: step.map(StepKind::id),
            group: self.groups.last().filter(|g| g.state == GroupState::Now).map(|g| g.id),
        });
    }

    /// Other values are on the card from now on.
    pub fn begin(&mut self, kind: GroupKind, text: String) {
        self.end(GroupState::Held);
        self.groups.push(Group { id: self.groups.len(), kind, text, state: GroupState::Now });
    }

    /// No group yet.
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// How the group that runs went.
    pub fn end(&mut self, state: GroupState) {
        if let Some(g) = self.groups.last_mut().filter(|g| g.state == GroupState::Now) {
            g.state = state;
        }
    }

    /// The points after `since`, and every group.
    pub fn view<'a>(&'a self, run: &'a str, card: &'a str, since: i64) -> View<'a> {
        let points: Vec<Point> = self.points.iter().skip_while(|p| p.at <= since).copied().collect();
        View {
            run: Some(run),
            card: Some(card),
            power_limit_w: self.power_limit_w,
            pin_rating_a: self.pins.then_some(crate::gpu_sensors::PIN_RATING_A),
            next: points.last().map_or(since, |p| p.at),
            points,
            groups: &self.groups,
        }
    }
}

/// The answer before any run.
pub fn nothing(since: i64) -> View<'static> {
    View { run: None, card: None, power_limit_w: None, pin_rating_a: None, points: Vec::new(), groups: &[], next: since }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64) -> Sample {
        Sample { at_ms: ms, clock_mhz: Some(2000.0), ..Sample::default() }
    }

    #[test]
    fn a_point_a_second_and_only_the_new_ones() {
        let mut l = Log::default();
        l.begin(GroupKind::Stock, "Stock".into());
        for k in 0..20 {
            l.add(&at(1_000_000 + k * 500), Some(StepKind::Power));
        }
        let v = l.view("r", "c", 0);
        assert_eq!(v.points.iter().map(|p| p.at).collect::<Vec<_>>(), (0..10).map(|k| 1_000_000 + k * 1000).collect::<Vec<_>>());
        assert_eq!((v.points[0].step, v.points[0].group, v.next), (Some("power"), Some(0), 1_009_000));
        assert_eq!(l.view("r", "c", 1_007_000).points.len(), 2);
        let none = l.view("r", "c", 1_009_000);
        assert_eq!((none.points.len(), none.next, none.groups.len()), (0, 1_009_000, 1));
        // A clock set back: no point goes back in time.
        l.add(&at(500_000), None);
        assert_eq!(l.view("r", "c", 0).points.len(), 10);
    }

    #[test]
    fn a_group_ends_when_the_next_begins_and_points_between_have_none() {
        let mut l = Log::default();
        l.begin(GroupKind::Stock, "Stock".into());
        l.begin(GroupKind::Try, "+90 MHz".into());
        l.end(GroupState::Failed);
        l.end(GroupState::Held);
        l.add(&at(1), None);
        let v = serde_json::to_value(l.view("r", "c", 0)).unwrap();
        assert_eq!(v["groups"][0]["state"], "held");
        assert_eq!(v["groups"][1], serde_json::json!({ "id": 1, "kind": "try", "text": "+90 MHz", "state": "failed" }));
        assert_eq!(v["points"][0]["group"], serde_json::Value::Null);
        assert_eq!(v["points"][0]["step"], serde_json::Value::Null);
        // The rating only where pins are read, the limit as last read.
        assert_eq!(v["pin_rating_a"], serde_json::Value::Null);
        l.add(&Sample { pin_a: Some(8.4), power_limit_w: Some(600.0), ..at(2) }, None);
        let v = l.view("r", "c", 0);
        assert_eq!((v.pin_rating_a, v.power_limit_w), (Some(9.5), Some(600.0)));
    }

    #[test]
    fn four_hours_are_kept() {
        let mut l = Log::default();
        for k in 0..(MAX_POINTS as i64 + 10) {
            l.add(&at(k * 1000), None);
        }
        let v = l.view("r", "c", -1);
        assert_eq!((v.points.len(), v.points[0].at), (MAX_POINTS, 10_000));
    }
}
