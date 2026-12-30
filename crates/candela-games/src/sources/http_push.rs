//! `http_push` adapters: games POST JSON to `/api/adapters/{id}/push`; the
//! service puts each document in the adapter's inbox, drained on every poll.

use crate::PushInbox;
use crate::core::AdapterCore;
use candela_core::{EventDesc, GameSource, GameStatus, GameUpdate, SignalDesc, SourceDiagnostics};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Poll interval while data arrives (draining the inbox is cheap).
const ACTIVE_INTERVAL: Duration = Duration::from_millis(50);
/// Poll interval while nothing arrives.
const IDLE_INTERVAL: Duration = Duration::from_millis(200);

/// Receives documents a game pushes.
pub(crate) struct HttpPushSource {
    core: AdapterCore,
    inbox: PushInbox,
}

impl HttpPushSource {
    pub(crate) fn new(core: AdapterCore, inbox: PushInbox) -> Self {
        Self { core, inbox }
    }

    fn drain(&self) -> Vec<Value> {
        let mut q = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
        q.drain(..).collect()
    }
}

impl GameSource for HttpPushSource {
    fn id(&self) -> &str {
        &self.core.id
    }

    fn display_name(&self) -> &str {
        &self.core.name
    }

    fn signals(&self) -> Vec<SignalDesc> {
        self.core.signal_descs()
    }

    fn events(&self) -> Vec<EventDesc> {
        self.core.event_descs()
    }

    fn poll_interval(&self, last: &GameStatus) -> Duration {
        if last.running {
            ACTIVE_INTERVAL
        } else {
            IDLE_INTERVAL
        }
    }

    fn poll(&mut self) -> GameUpdate {
        let docs = self.drain();
        let now = Instant::now();
        if !self.core.process_ok() {
            let process = self.core.process().unwrap_or_default().to_string();
            self.core.diag.quiet_error(if docs.is_empty() {
                format!("waiting for {process} to run")
            } else {
                format!("ignoring pushed data: {process} is not running")
            });
            return self.core.update(false);
        }
        for doc in &docs {
            self.core.document(doc, now);
        }
        let running = self.core.fresh(now);
        if running {
            self.core.diag.clear_error();
        } else {
            let id = self.core.id.clone();
            self.core.diag.quiet_error(format!(
                "no data within {} s: is the game set up to send to /api/adapters/{id}/push?",
                self.core.stale.as_secs_f32()
            ));
        }
        self.core.update(running)
    }

    fn diagnostics(&self) -> SourceDiagnostics {
        self.core.diag.snapshot()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PushRegistry;
    use crate::core::tests::core;
    use serde_json::json;

    #[test]
    fn pushed_documents_are_applied_in_order() {
        let reg = PushRegistry::new();
        let inbox = reg.register("t", Some("secret".into()));
        let mut s = HttpPushSource::new(
            core(
                "http_push",
                json!({ "token": "secret", "in_match": "/round/phase",
                        "signals": [{ "name": "health", "path": "/player/state/health", "scale": 0.01 }],
                        "events": [{ "name": "hurt", "path": "/player/state/health", "on": "decrease" }] }),
            ),
            inbox,
        );
        let u = s.poll();
        assert!(!u.status.running, "nothing pushed yet");
        assert!(s.diagnostics().last_error.unwrap().contains("/api/adapters/t/push"));
        assert_eq!(s.poll_interval(&u.status), IDLE_INTERVAL);

        let doc = |hp: u32| json!({ "auth": { "token": "secret" }, "round": { "phase": "live" },
                                    "player": { "state": { "health": hp } } });
        reg.push("t", doc(100), None).unwrap();
        reg.push("t", doc(80), None).unwrap();
        reg.push("t", doc(50), None).unwrap();
        let u = s.poll();
        assert!(u.status.running && u.status.in_match);
        assert_eq!(u.signals, vec![("t.health".to_string(), 0.5)]);
        let values: Vec<f32> = u.events.iter().map(|e| e.value.unwrap()).collect();
        assert_eq!(values, vec![20.0, 30.0], "each document counts, oldest first");
        assert_eq!(s.poll_interval(&u.status), ACTIVE_INTERVAL);
        assert_eq!(s.diagnostics().last_error, None);
        // Without new data the values stay until the adapter goes stale.
        assert_eq!(s.poll().signals, vec![("t.health".to_string(), 0.5)]);
    }

    #[test]
    fn going_stale_stops_the_adapter() {
        let reg = PushRegistry::new();
        let inbox = reg.register("t", None);
        let mut s = HttpPushSource::new(core("http_push", json!({ "stale_ms": 100 })), inbox);
        reg.push("t", json!({ "a": 1 }), None).unwrap();
        assert!(s.poll().status.running);
        std::thread::sleep(Duration::from_millis(150));
        let u = s.poll();
        assert!(!u.status.running);
        assert!(u.signals.is_empty());
    }

    #[test]
    fn the_process_filter_discards_pushes() {
        let reg = PushRegistry::new();
        let inbox = reg.register("t", None);
        let mut s = HttpPushSource::new(
            core("http_push", json!({ "process": "surely-not-running-candela-test" })),
            inbox,
        );
        reg.push("t", json!({ "a": 1 }), None).unwrap();
        assert!(!s.poll().status.running);
        assert!(s.diagnostics().last_error.unwrap().contains("ignoring pushed data"));
        assert!(reg.push("t", json!({}), None).is_ok(), "the inbox stays registered");
    }
}
