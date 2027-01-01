//! What every adapter source shares: the rules engine, diagnostics, the process
//! filter, status and the line protocol of script and UDP adapters.

use crate::def::{check_name, full_name};
use crate::diag::Diag;
use crate::json;
use crate::process::ProcessWatcher;
use crate::rules::{MAX_SIGNALS_PER_ADAPTER, RuleEngine};
use candela_core::{Event, EventDesc, GameStatus, GameUpdate, SignalDesc};
use serde_json::{Map, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Longest line or datagram text accepted, in bytes.
pub(crate) const MAX_LINE_BYTES: usize = 1 << 20;

/// Most events kept between two polls (a flood beyond this is dropped).
const MAX_PENDING_EVENTS: usize = 256;

/// State and helpers shared by the adapter sources.
pub(crate) struct AdapterCore {
    pub id: String,
    pub name: String,
    pub engine: RuleEngine,
    pub diag: Diag,
    /// Push, UDP and script adapters count as not running after this long without data.
    pub stale: Duration,
    process: Option<String>,
    processes: Arc<ProcessWatcher>,
    signals: Vec<SignalDesc>,
    events_desc: Vec<EventDesc>,
    /// "In a match", from the `in_match` pointer or a `status` line.
    in_match: Option<bool>,
    /// Status text, from the `detail` pointer or a `status` line.
    detail: Option<String>,
    last_data: Option<Instant>,
    pending: Vec<Event>,
    dropped_events: u64,
    /// New signal names were refused since the adapter started (logged once).
    too_many_signals: bool,
    was_running: bool,
}

impl AdapterCore {
    pub(crate) fn new(
        id: String,
        name: String,
        engine: RuleEngine,
        stale: Duration,
        process: Option<String>,
        processes: Arc<ProcessWatcher>,
    ) -> Self {
        let signals = engine.signal_descs();
        let events_desc = engine.event_descs();
        Self {
            id,
            name,
            engine,
            diag: Diag::default(),
            stale,
            process,
            processes,
            signals,
            events_desc,
            in_match: None,
            detail: None,
            last_data: None,
            pending: Vec::new(),
            dropped_events: 0,
            too_many_signals: false,
            was_running: false,
        }
    }

    pub(crate) fn signal_descs(&self) -> Vec<SignalDesc> {
        self.signals.clone()
    }

    pub(crate) fn event_descs(&self) -> Vec<EventDesc> {
        self.events_desc.clone()
    }

    /// The `process` filter, if any.
    pub(crate) fn process(&self) -> Option<&str> {
        self.process.as_deref()
    }

    /// Whether the adapter may be active: it has no `process` filter, or its
    /// process runs.
    pub(crate) fn process_ok(&self) -> bool {
        self.process
            .as_deref()
            .is_none_or(|p| self.processes.is_running(p))
    }

    /// Whether data arrived within `stale`.
    pub(crate) fn fresh(&self, now: Instant) -> bool {
        self.last_data
            .is_some_and(|t| now.saturating_duration_since(t) <= self.stale)
    }

    /// Marks that data arrived.
    pub(crate) fn touch(&mut self, now: Instant) {
        self.last_data = Some(now);
        self.diag.data(now);
    }

    /// Runs one document through the signal and event rules.
    pub(crate) fn document(&mut self, doc: &Value, now: Instant) {
        self.touch(now);
        let events = self.engine.apply(doc, now);
        self.queue(events);
        if self.engine.has_in_match() {
            self.in_match = self.engine.in_match();
        }
        if self.engine.has_detail() {
            self.detail = self.engine.detail().map(str::to_string);
        }
    }

    /// Handles one line from a script's stdout or a UDP datagram: a line-protocol
    /// object, any other JSON document (through the rules), or text for the log.
    pub(crate) fn line(&mut self, line: &str, now: Instant) {
        let t = line.trim();
        if t.is_empty() {
            return;
        }
        match serde_json::from_str::<Value>(t) {
            Ok(Value::Object(map)) => self.object(map, now),
            Ok(doc @ Value::Array(_)) => self.document(&doc, now),
            Ok(_) => self.diag.log(format!("ignored (not a JSON object): {}", json::truncate(t, 200))),
            Err(_) => self.diag.log(json::truncate(t, 300)),
        }
    }

    /// Handles a JSON object from the line protocol:
    /// `{"signal", "value"}`, `{"signals": {...}}`, `{"event", "value", "text"}` and
    /// `{"status": {"in_match", "detail"}}`. Anything else goes through the rules.
    pub(crate) fn object(&mut self, map: Map<String, Value>, now: Instant) {
        let mut handled = false;
        if let (Some(Value::String(name)), Some(v)) = (map.get("signal"), map.get("value")) {
            handled = true;
            self.set_signal(name, v);
        }
        if let Some(Value::Object(signals)) = map.get("signals") {
            handled = true;
            for (name, v) in signals {
                self.set_signal(name, v);
            }
        }
        if let Some(Value::String(name)) = map.get("event") {
            handled = true;
            match check_name(name) {
                Ok(()) => {
                    let mut ev = Event::new(full_name(&self.id, name));
                    if let Some(v) = map.get("value").and_then(json::number) {
                        ev = ev.with_value(v as f32);
                    }
                    if let Some(Value::String(text)) = map.get("text") {
                        ev = ev.with_text(json::truncate(text, 200));
                    }
                    self.queue(vec![ev]);
                }
                Err(e) => self.diag.log(format!("ignored event: {e}")),
            }
        }
        if let Some(Value::Object(status)) = map.get("status") {
            handled = true;
            if let Some(v) = status.get("in_match") {
                self.in_match = Some(json::truthy(Some(v)));
            }
            if let Some(v) = status.get("detail") {
                self.detail = json::text(v);
            }
        }
        if handled {
            self.touch(now);
        } else {
            self.document(&Value::Object(map), now);
        }
    }

    fn set_signal(&mut self, name: &str, v: &Value) {
        if let Err(e) = check_name(name) {
            self.diag.log(format!("ignored signal: {e}"));
            return;
        }
        match json::number(v) {
            Some(n) => {
                if !self.engine.set_value(full_name(&self.id, name), n) && !self.too_many_signals {
                    self.too_many_signals = true;
                    self.diag.log(format!(
                        "too many signals: an adapter keeps {MAX_SIGNALS_PER_ADAPTER} names (besides the ones it declares); ignoring `{name}` and other new ones until it stops"
                    ));
                }
            }
            None => self
                .diag
                .log(format!("ignored signal `{name}`: {v} is not a number")),
        }
    }

    /// Queues events for the next poll result (at most [`MAX_PENDING_EVENTS`]).
    pub(crate) fn queue(&mut self, events: Vec<Event>) {
        for ev in events {
            if self.pending.len() >= MAX_PENDING_EVENTS {
                self.dropped_events += 1;
                if self.dropped_events == 1 || self.dropped_events.is_power_of_two() {
                    self.diag.log(format!(
                        "too many events at once; dropped {} so far",
                        self.dropped_events
                    ));
                }
                continue;
            }
            self.pending.push(ev);
        }
    }

    /// Builds the poll result. When the adapter stops running, its values and
    /// baselines are forgotten, so it starts afresh next time.
    pub(crate) fn update(&mut self, running: bool) -> GameUpdate {
        if !running && self.was_running {
            self.engine.reset();
            self.in_match = None;
            self.detail = None;
            self.too_many_signals = false;
        }
        self.was_running = running;
        let events = std::mem::take(&mut self.pending);
        let log = self.diag.take_outbox();
        if !running {
            return GameUpdate {
                status: GameStatus {
                    game: self.id.clone(),
                    ..Default::default()
                },
                signals: Vec::new(),
                events: Vec::new(),
                log,
            };
        }
        let in_match = self.in_match.unwrap_or(!self.engine.has_in_match());
        GameUpdate {
            status: GameStatus {
                game: self.id.clone(),
                running: true,
                in_match,
                detail: self.detail.clone(),
                info: None,
            },
            signals: self.engine.values(),
            events,
            log,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::def::parse;
    use serde_json::json;

    /// A core for adapter `t` of the given type with extra definition fields.
    pub(crate) fn core(kind: &str, extra: Value) -> AdapterCore {
        core_with(kind, extra, ProcessWatcher::spawn(Duration::from_secs(60)))
    }

    /// The same with the processes of `processes`.
    pub(crate) fn core_with(kind: &str, extra: Value, processes: Arc<ProcessWatcher>) -> AdapterCore {
        let mut def = json!({ "id": "t", "type": kind });
        match kind {
            "script" => def["command"] = json!(["x"]),
            "udp_json" => def["bind"] = json!("127.0.0.1:9"),
            "http_poll" if extra.get("urls").is_none() => def["url"] = json!("http://127.0.0.1:9/"),
            _ => {}
        }
        for (k, v) in extra.as_object().unwrap() {
            def[k] = v.clone();
        }
        let d = parse(&def, None).unwrap();
        AdapterCore::new(
            d.id,
            d.name,
            RuleEngine::new(d.rules),
            d.stale,
            d.process,
            processes,
        )
    }

    #[test]
    fn line_protocol_signals_events_and_status() {
        let mut c = core("script", json!({}));
        let now = Instant::now();
        c.line(r#"{"signal": "rpm", "value": 5400}"#, now);
        c.line(r#"{"signals": {"rpm": 5500, "gear": 3, "t.boost": true}}"#, now);
        c.line(r#"{"event": "kill", "value": 1.0, "text": "Destroyed a Tiger II"}"#, now);
        c.line(r#"{"status": {"in_match": true, "detail": "Tiger II"}}"#, now);
        let u = c.update(true);
        assert!(u.status.running && u.status.in_match);
        assert_eq!(u.status.detail.as_deref(), Some("Tiger II"));
        assert_eq!(
            u.signals,
            vec![("t.boost".into(), 1.0), ("t.gear".into(), 3.0), ("t.rpm".into(), 5500.0)]
        );
        assert_eq!(u.events.len(), 1);
        assert_eq!(u.events[0].name, "t.kill");
        assert_eq!(u.events[0].value, Some(1.0));
        assert_eq!(u.events[0].text.as_deref(), Some("Destroyed a Tiger II"));
        // Events are delivered once.
        assert!(c.update(true).events.is_empty());
        // `detail: null` clears the text; in_match false.
        c.line(r#"{"status": {"in_match": false, "detail": null}}"#, now);
        let u = c.update(true);
        assert!(!u.status.in_match);
        assert_eq!(u.status.detail, None);
    }

    #[test]
    fn a_sender_cannot_make_up_signals_without_end() {
        let mut c = core("udp_json", json!({}));
        let now = Instant::now();
        for i in 0..MAX_SIGNALS_PER_ADAPTER + 100 {
            c.line(&format!(r#"{{"signal": "s{i}", "value": 1}}"#), now);
        }
        let u = c.update(true);
        assert_eq!(u.signals.len(), MAX_SIGNALS_PER_ADAPTER);
        let warned: Vec<&String> = u.log.iter().filter(|l| l.contains("too many signals")).collect();
        assert_eq!(warned.len(), 1, "logged once: {:?}", u.log);
        assert!(warned[0].contains("`s512`"), "{}", warned[0]);
        // Known names still update; more new ones stay out, without more lines.
        c.line(r#"{"signals": {"s0": 7, "new": 1}}"#, now);
        let u = c.update(true);
        assert!(u.signals.contains(&("t.s0".into(), 7.0)));
        assert!(!u.signals.iter().any(|(n, _)| n == "t.new"));
        assert!(!u.log.iter().any(|l| l.contains("too many signals")));
        // Once it stops, it starts afresh: room again, and a new warning if needed.
        c.update(false);
        c.line(r#"{"signal": "new", "value": 1}"#, now);
        assert_eq!(c.update(true).signals, vec![("t.new".into(), 1.0)]);
    }

    #[test]
    fn other_objects_go_through_the_rules() {
        let mut c = core(
            "script",
            json!({ "signals": [{ "name": "speed", "path": "/car/speed" }],
                    "events": [{ "name": "gear_up", "path": "/car/gear", "on": "increase" }] }),
        );
        let now = Instant::now();
        c.line(r#"{"car": {"speed": 10, "gear": 1}}"#, now);
        c.line(r#"{"car": {"speed": 20, "gear": 2}}"#, now);
        let u = c.update(true);
        assert_eq!(u.signals, vec![("t.speed".into(), 20.0)]);
        assert_eq!(u.events.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["t.gear_up"]);
        // A game document that merely has a "status" string is not a status line.
        c.line(r#"{"status": "ok", "car": {"speed": 30}}"#, now);
        assert_eq!(c.update(true).signals, vec![("t.speed".into(), 30.0)]);
    }

    #[test]
    fn bad_lines_are_logged_not_fatal() {
        let mut c = core("script", json!({}));
        let now = Instant::now();
        c.line("starting up...", now);
        c.line("42", now);
        c.line(r#"{"signal": "bad name", "value": 1}"#, now);
        c.line(r#"{"signal": "x", "value": "fast"}"#, now);
        c.line(r#"{"event": "", "value": 1}"#, now);
        c.line("   ", now);
        let log = c.diag.lines();
        assert_eq!(log.len(), 5, "{log:?}");
        assert_eq!(log[0], "starting up...");
        assert!(log[1].contains("not a JSON object"));
        assert!(log[2].contains("ignored signal"));
        assert!(log[3].contains("not a number"));
        assert!(log[4].contains("ignored event"));
        assert!(c.update(true).signals.is_empty());
    }

    #[test]
    fn without_in_match_data_means_in_a_match() {
        let mut c = core("http_push", json!({}));
        c.document(&json!({ "a": 1 }), Instant::now());
        assert!(c.update(true).status.in_match);
        let mut c = core("http_push", json!({ "in_match": "/round/phase" }));
        assert!(!c.update(true).status.in_match, "no document yet");
        c.document(&json!({ "round": { "phase": "live" } }), Instant::now());
        assert!(c.update(true).status.in_match);
        c.document(&json!({ "player": {} }), Instant::now());
        assert!(!c.update(true).status.in_match);
    }

    #[test]
    fn stopping_forgets_values_and_baselines() {
        let mut c = core(
            "http_push",
            json!({ "signals": [{ "name": "k", "path": "/k" }],
                    "events": [{ "name": "kill", "path": "/k", "on": "increase" }],
                    "detail": "/map" }),
        );
        let now = Instant::now();
        c.document(&json!({ "k": 1, "map": "x" }), now);
        assert_eq!(c.update(true).signals.len(), 1);
        let u = c.update(false);
        assert!(!u.status.running && u.signals.is_empty() && u.status.detail.is_none());
        // A new start: the next document is a baseline.
        c.document(&json!({ "k": 5 }), now);
        let u = c.update(true);
        assert!(u.events.is_empty());
        assert_eq!(u.signals, vec![("t.k".into(), 5.0)]);
    }

    #[test]
    fn freshness_follows_stale_ms() {
        let mut c = core("http_push", json!({ "stale_ms": 1000 }));
        let t0 = Instant::now();
        assert!(!c.fresh(t0));
        c.touch(t0);
        assert!(c.fresh(t0 + Duration::from_millis(999)));
        assert!(!c.fresh(t0 + Duration::from_millis(1001)));
    }

    #[test]
    fn event_floods_are_capped() {
        let mut c = core("script", json!({}));
        let now = Instant::now();
        for _ in 0..(MAX_PENDING_EVENTS + 50) {
            c.line(r#"{"event": "spam"}"#, now);
        }
        assert_eq!(c.update(true).events.len(), MAX_PENDING_EVENTS);
        assert!(c.diag.lines().iter().any(|l| l.contains("too many events")));
    }

    #[test]
    fn process_filters_use_the_watcher() {
        let c = core("http_push", json!({ "process": "surely-not-running-candela-test.exe" }));
        assert_eq!(c.process(), Some("surely-not-running-candela-test.exe"));
        assert!(!c.process_ok());
        assert!(core("http_push", json!({})).process_ok());
    }
}
