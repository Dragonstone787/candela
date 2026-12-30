//! The troubleshooting log every source keeps for the adapters page.

use crate::json::truncate;
use candela_core::SourceDiagnostics;
use std::collections::VecDeque;
use std::time::Instant;

/// How many log lines a source keeps.
pub(crate) const LOG_LINES: usize = 50;

/// Longest log line kept, in characters.
const MAX_LINE: usize = 400;

/// Most lines waiting for the game log between two polls (a flood is cut short).
const MAX_OUTBOX: usize = 500;

/// Recent problems and log lines of one source.
#[derive(Debug, Default)]
pub(crate) struct Diag {
    last_error: Option<String>,
    log: VecDeque<String>,
    restarts: u32,
    last_data: Option<Instant>,
    /// Lines for the service's game log, taken with every poll result.
    outbox: Vec<String>,
    /// Lines that didn't fit in the outbox since the last poll.
    outbox_dropped: usize,
}

impl Diag {
    /// Adds a line to the log, dropping the oldest beyond [`LOG_LINES`]; it goes to
    /// the game log too.
    pub(crate) fn log(&mut self, line: impl AsRef<str>) {
        let line = truncate(line.as_ref().trim_end(), MAX_LINE);
        self.trace(&line);
        if self.log.len() >= LOG_LINES {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }

    /// A line for the game log only (too chatty for the adapters page): every HUD
    /// message and what became of it, for instance.
    pub(crate) fn trace(&mut self, line: impl AsRef<str>) {
        if self.outbox.len() >= MAX_OUTBOX {
            self.outbox_dropped += 1;
            return;
        }
        self.outbox.push(truncate(line.as_ref().trim_end(), MAX_LINE));
    }

    /// The game-log lines since the last call.
    pub(crate) fn take_outbox(&mut self) -> Vec<String> {
        let mut out = std::mem::take(&mut self.outbox);
        if self.outbox_dropped > 0 {
            out.push(format!("({} more lines left out)", self.outbox_dropped));
            self.outbox_dropped = 0;
        }
        out
    }

    /// Records a problem. It is logged only when it differs from the current
    /// problem, so a failure that repeats on every poll appears once.
    pub(crate) fn error(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        if self.last_error.as_deref() != Some(msg.as_str()) {
            self.log(&msg);
            self.last_error = Some(msg);
        }
    }

    /// Records a problem without logging it (for expected states such as "the
    /// game is not running").
    pub(crate) fn quiet_error(&mut self, msg: impl Into<String>) {
        self.last_error = Some(msg.into());
    }

    /// The source works again.
    pub(crate) fn clear_error(&mut self) {
        self.last_error = None;
    }

    /// Data arrived just now.
    pub(crate) fn data(&mut self, now: Instant) {
        self.last_data = Some(now);
    }

    /// A script was restarted.
    pub(crate) fn restarted(&mut self) {
        self.restarts = self.restarts.saturating_add(1);
    }

    /// The current problem, if any.
    #[cfg(test)]
    pub(crate) fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// The log lines, oldest first.
    #[cfg(test)]
    pub(crate) fn lines(&self) -> Vec<String> {
        self.log.iter().cloned().collect()
    }

    /// The state for [`candela_core::GameSource::diagnostics`].
    pub(crate) fn snapshot(&self) -> SourceDiagnostics {
        SourceDiagnostics {
            last_error: self.last_error.clone(),
            log: self.log.iter().cloned().collect(),
            restarts: self.restarts,
            last_data_age_s: self.last_data.map(|t| t.elapsed().as_secs_f64()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_keeps_the_newest_lines() {
        let mut d = Diag::default();
        for i in 0..(LOG_LINES + 10) {
            d.log(format!("line {i}"));
        }
        let lines = d.lines();
        assert_eq!(lines.len(), LOG_LINES);
        assert_eq!(lines[0], "line 10");
        assert_eq!(lines.last().unwrap(), &format!("line {}", LOG_LINES + 9));
    }

    #[test]
    fn repeated_errors_are_logged_once() {
        let mut d = Diag::default();
        d.error("connection refused");
        d.error("connection refused");
        d.error("connection refused");
        assert_eq!(d.lines().len(), 1);
        d.clear_error();
        assert_eq!(d.last_error(), None);
        d.error("connection refused");
        assert_eq!(d.lines().len(), 2);
        d.quiet_error("not running");
        assert_eq!(d.last_error(), Some("not running"));
        assert_eq!(d.lines().len(), 2);
    }

    #[test]
    fn snapshots_report_data_age_and_restarts() {
        let mut d = Diag::default();
        assert_eq!(d.snapshot().last_data_age_s, None);
        d.data(Instant::now());
        d.restarted();
        let s = d.snapshot();
        assert!(s.last_data_age_s.unwrap() < 1.0);
        assert_eq!(s.restarts, 1);
    }

    #[test]
    fn log_and_trace_lines_go_to_the_game_log() {
        let mut d = Diag::default();
        d.log("connected");
        d.trace("HUD message");
        d.error("refused");
        d.error("refused");
        assert_eq!(d.take_outbox(), ["connected", "HUD message", "refused"]);
        assert_eq!(d.lines(), ["connected", "refused"], "trace lines stay out of the page's log");
        assert!(d.take_outbox().is_empty());
        for i in 0..(MAX_OUTBOX + 3) {
            d.trace(format!("line {i}"));
        }
        let out = d.take_outbox();
        assert_eq!(out.len(), MAX_OUTBOX + 1);
        assert_eq!(out.last().unwrap(), "(3 more lines left out)");
    }

    #[test]
    fn long_lines_are_cut() {
        let mut d = Diag::default();
        d.log("x".repeat(2000));
        assert!(d.lines()[0].chars().count() <= MAX_LINE + 1);
    }
}
