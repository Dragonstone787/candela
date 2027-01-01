//! `http_poll` adapters: GET one or more JSON addresses at a fixed interval.

use crate::core::AdapterCore;
use crate::def::Urls;
use crate::diag::Diag;
use crate::http::{self, FetchError};
use candela_core::{EventDesc, GameSource, GameStatus, GameUpdate, SignalDesc, SourceDiagnostics};
use serde_json::{Map, Value};
use std::time::{Duration, Instant};

/// Poll interval while the game does not answer.
const BACKOFF: Duration = Duration::from_secs(2);
/// Missed answers in a row before a game that answered counts as gone: one late
/// answer doesn't make the lights drop out.
const GONE_AFTER: u32 = 3;

/// Polls a game's local HTTP API.
pub(crate) struct HttpPollSource {
    core: AdapterCore,
    agent: ureq::Agent,
    urls: Urls,
    interval: Duration,
    /// Missed answers in a row since the last one.
    misses: u32,
}

impl HttpPollSource {
    pub(crate) fn new(core: AdapterCore, urls: Urls, interval: Duration, timeout: Duration) -> Self {
        Self {
            core,
            agent: http::agent(timeout),
            urls,
            interval,
            misses: GONE_AFTER,
        }
    }

    /// Fetches the document: the response of `url`, or `{name: response}` for
    /// `urls`. `None` when nothing answered.
    fn fetch(&mut self) -> Option<Value> {
        match &self.urls {
            Urls::One(url) => match http::get_json(&self.agent, url) {
                Ok(doc) => {
                    self.core.diag.clear_error();
                    Some(doc)
                }
                Err(e) => {
                    failed(&mut self.core.diag, url, &e);
                    None
                }
            },
            Urls::Named(list) => {
                let mut doc = Map::new();
                let mut problems = Vec::new();
                let mut refused = None;
                for (name, url) in list {
                    match http::get_json(&self.agent, url) {
                        Ok(v) => {
                            doc.insert(name.clone(), v);
                        }
                        // Nothing listens, or the game hangs: the other addresses
                        // will not answer either, so stop here.
                        Err(e @ (FetchError::Refused | FetchError::Timeout)) => {
                            refused = Some((url.clone(), e));
                            break;
                        }
                        Err(e) => problems.push(format!("{name} ({url}): {e}")),
                    }
                }
                if doc.is_empty() {
                    match refused {
                        Some((url, e)) => failed(&mut self.core.diag, &url, &e),
                        None => self.core.diag.error(problems.join("; ")),
                    }
                    return None;
                }
                if let Some((url, e)) = refused {
                    problems.push(format!("{url}: {e}"));
                }
                if problems.is_empty() {
                    self.core.diag.clear_error();
                } else {
                    self.core.diag.error(problems.join("; "));
                }
                Some(Value::Object(doc))
            }
        }
    }
}

/// Records a failed request.
fn failed(diag: &mut Diag, url: &str, e: &FetchError) {
    match e {
        // Expected whenever the game is not running: no log line.
        FetchError::Refused => {
            diag.quiet_error(format!("{url}: connection refused (the game is not running)"));
        }
        e => diag.error(format!("{url}: {e}")),
    }
}

impl GameSource for HttpPollSource {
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
            self.interval
        } else {
            self.interval.max(BACKOFF)
        }
    }

    fn poll(&mut self) -> GameUpdate {
        if !self.core.process_ok() {
            let process = self.core.process().unwrap_or_default().to_string();
            self.core.diag.quiet_error(format!("waiting for {process} to run"));
            return self.core.update(false);
        }
        match self.fetch() {
            Some(doc) => {
                self.misses = 0;
                self.core.document(&doc, Instant::now());
                self.core.update(true)
            }
            None => {
                self.misses = self.misses.saturating_add(1);
                self.core.update(self.misses < GONE_AFTER)
            }
        }
    }

    fn diagnostics(&self) -> SourceDiagnostics {
        self.core.diag.snapshot()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tests::core;
    use crate::http::tests::TestServer;
    use serde_json::json;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    fn source(extra: Value, urls: Urls) -> HttpPollSource {
        HttpPollSource::new(core("http_poll", extra), urls, Duration::from_millis(100), Duration::from_secs(1))
    }

    #[test]
    fn polls_map_values_and_fire_events() {
        let kills = Arc::new(AtomicU32::new(0));
        let k = Arc::clone(&kills);
        let server = TestServer::start(move |_| {
            (200, json!({ "speed": 120, "kills": k.load(Ordering::SeqCst), "map": "dust" }).to_string())
        });
        let mut s = source(
            json!({ "signals": [{ "name": "speed", "path": "/speed", "scale": 0.5 }],
                    "events": [{ "name": "kill", "path": "/kills", "on": "increase" }],
                    "detail": "/map" }),
            Urls::One(server.url("/state")),
        );
        let u = s.poll();
        assert!(u.status.running && u.status.in_match);
        assert_eq!(u.status.detail.as_deref(), Some("dust"));
        assert_eq!(u.signals, vec![("t.speed".to_string(), 60.0)]);
        assert!(u.events.is_empty(), "the first document is the baseline");
        kills.store(1, Ordering::SeqCst);
        let u = s.poll();
        assert_eq!(u.events.len(), 1);
        assert_eq!(s.poll_interval(&u.status), Duration::from_millis(100));
        assert_eq!(s.diagnostics().last_error, None);
        assert!(s.diagnostics().last_data_age_s.is_some());
    }

    #[test]
    fn named_urls_build_one_document() {
        let server = TestServer::start(|path| match path {
            "/state" => (200, r#"{"valid": true, "speed": 3}"#.into()),
            "/indicators" => (200, r#"{"rpm": 900}"#.into()),
            _ => (404, "{}".into()),
        });
        let urls = Urls::Named(vec![
            ("state".into(), server.url("/state")),
            ("ind".into(), server.url("/indicators")),
            ("gone".into(), server.url("/gone")),
        ]);
        let mut s = source(
            json!({ "urls": { "state": "http://x/", "ind": "http://x/", "gone": "http://x/" },
                    "signals": [{ "name": "speed", "path": "/state/speed" }, { "name": "rpm", "path": "/ind/rpm" }],
                    "in_match": "/state/valid" }),
            urls,
        );
        let u = s.poll();
        assert!(u.status.running && u.status.in_match);
        assert_eq!(u.signals, vec![("t.rpm".to_string(), 900.0), ("t.speed".to_string(), 3.0)]);
        let d = s.diagnostics();
        assert!(d.last_error.unwrap().contains("HTTP status 404"), "one address failing is reported");
    }

    #[test]
    fn a_closed_port_means_not_running_quietly() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut s = source(json!({}), Urls::One(format!("http://127.0.0.1:{port}/")));
        let u = s.poll();
        assert!(!u.status.running);
        assert_eq!(s.poll_interval(&u.status), BACKOFF, "backs off while the game is away");
        let d = s.diagnostics();
        assert!(d.last_error.unwrap().contains("connection refused"));
        assert!(d.log.is_empty(), "no log spam for a game that is not running");
    }

    #[test]
    fn a_game_that_answered_counts_as_gone_after_three_misses() {
        let answer = Arc::new(AtomicU32::new(1));
        let a = Arc::clone(&answer);
        let server = TestServer::start(move |_| if a.load(Ordering::SeqCst) == 1 { (200, "{}".into()) } else { (503, "{}".into()) });
        let mut s = source(json!({}), Urls::One(server.url("/")));
        assert!(s.poll().status.running);
        answer.store(0, Ordering::SeqCst);
        let running: Vec<bool> = (0..4).map(|_| s.poll().status.running).collect();
        assert_eq!(running, [true, true, false, false]);
        let gone = s.poll().status;
        assert_eq!(s.poll_interval(&gone), BACKOFF);
        answer.store(1, Ordering::SeqCst);
        assert!(s.poll().status.running, "back at once");
    }

    #[test]
    fn bad_json_is_reported() {
        let server = TestServer::start(|_| (200, "<html>".into()));
        let mut s = source(json!({}), Urls::One(server.url("/")));
        assert!(!s.poll().status.running);
        let d = s.diagnostics();
        assert!(d.last_error.unwrap().contains("not valid JSON"));
        assert_eq!(d.log.len(), 1);
        s.poll();
        assert_eq!(s.diagnostics().log.len(), 1, "the same error is logged once");
    }

    #[test]
    fn the_process_filter_skips_requests() {
        let hits = Arc::new(AtomicU32::new(0));
        let h = Arc::clone(&hits);
        let server = TestServer::start(move |_| {
            h.fetch_add(1, Ordering::SeqCst);
            (200, "{}".into())
        });
        let mut s = source(
            json!({ "process": "surely-not-running-candela-test.exe" }),
            Urls::One(server.url("/")),
        );
        assert!(!s.poll().status.running);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        assert!(s.diagnostics().last_error.unwrap().contains("waiting for"));
    }
}
