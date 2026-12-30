//! The frame rate of the app in front (the window that has the focus).
//!
//! - With the rights for it, Candela's ETW session counts presents, also while
//!   RivaTuner Statistics Server runs: it sees every program, also one RTSS
//!   leaves out, and each frame's time. It starts the first time it is needed and
//!   stops when the [`FrameRate`] is dropped.
//! - Without administrator rights Windows refuses it; then RTSS's numbers are
//!   used while it runs, and [`Reading::note`] says what is missing otherwise. A
//!   program RTSS doesn't measure gets no frame rate ([`Reading::not_in_rtss`]).
//! - Refused although Candela has the rights ([`Etw::Refused`]): a game's
//!   anti-cheat may refuse a new session while it runs. It is tried again after
//!   [`REFUSED_RETRY`], and RTSS stands in meanwhile.
//!
//! With the ETW session, each frame of the app in front is kept for its 1 % and
//! 0.1 % lows and the frame-time graph ([`crate::frametimes`]); RTSS's numbers
//! have neither. [`FrameRate::news`] gives what each look newly saw, for a tally of
//! a whole game ([`crate::tally`]).
//!
//! Which process is in front comes from `GetForegroundWindow` and
//! `GetWindowThreadProcessId`; its name from a Toolhelp snapshot of the process
//! list. Neither opens the game's process.

use crate::fps::FrameStats;
use crate::frametimes::{FrameGraph, Lows};
use serde::Serialize;
use std::time::Duration;

/// A session refused although Candela has the rights is tried again this much later.
pub const REFUSED_RETRY: Duration = Duration::from_secs(60);

/// Where a frame rate came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// RivaTuner Statistics Server's shared memory.
    Rtss,
    /// Candela's ETW session.
    Etw,
}

/// Candela's ETW session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Etw {
    /// Not started: nothing asked yet.
    #[default]
    Off,
    Running,
    /// Windows refused it: no administrator rights.
    Denied,
    /// Windows refused it although Candela has the rights: a game's anti-cheat may
    /// (tried again after [`REFUSED_RETRY`]).
    Refused,
    /// It failed otherwise (tried again later).
    Failed,
}

impl Etw {
    /// What Windows' "access denied" means: with the rights to trace (`rights`),
    /// something else refused it, so it is tried again after a while; without them
    /// it stays refused.
    pub fn denied(rights: bool) -> (Self, Option<Duration>) {
        if rights { (Self::Refused, Some(REFUSED_RETRY)) } else { (Self::Denied, None) }
    }
}

/// Where the frame rate comes from, with Candela's own session in state `etw` (as
/// far as it was just tried) and RivaTuner Statistics Server running or not
/// (`rtss`): Candela counts itself whenever it can, RTSS only stands in.
pub fn source(etw: Etw, rtss: bool) -> Option<Source> {
    match (etw, rtss) {
        (Etw::Running, _) => Some(Source::Etw),
        (_, true) => Some(Source::Rtss),
        (_, false) => None,
    }
}

/// One look at the app in front.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Reading {
    /// The process of the window in front.
    pub pid: Option<u32>,
    /// Its executable's name, when known.
    pub process: Option<String>,
    pub fps: Option<f32>,
    pub frame_time_ms: Option<f32>,
    pub source: Option<Source>,
    /// The 1 % and 0.1 % lows of the last ten seconds (from the ETW session only).
    pub lows: Option<Lows>,
    /// The frame-time graph's points (from the ETW session only; not sent to the
    /// website).
    #[serde(skip)]
    pub graph: Option<FrameGraph>,
    /// RivaTuner Statistics Server runs.
    pub rtss: bool,
    /// RTSS gives the frame rate, but it doesn't measure the program in front
    /// (excluded there, or a game's anti-cheat keeps it out).
    pub not_in_rtss: bool,
    pub etw: Etw,
    /// Why there is no way to measure the frame rate, for people.
    pub problem: Option<String>,
}

impl Reading {
    pub fn stats(&self) -> Option<FrameStats> {
        Some(FrameStats {
            fps: self.fps?,
            frame_time_ms: self.frame_time_ms?,
        })
    }

    /// Why the frame rate can't be measured at all (neither RTSS nor the ETW
    /// session), for a few words on the OSD itself.
    pub fn note(&self) -> Option<NoRate> {
        if !crate::SUPPORTED {
            return Some(NoRate::NotHere);
        }
        match (self.rtss, self.etw) {
            (false, Etw::Denied) => Some(NoRate::NeedsRights),
            (false, Etw::Failed | Etw::Refused) => Some(NoRate::Failed),
            _ => None,
        }
    }
}

/// Why there is no frame rate ([`Reading::note`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoRate {
    /// Not on this system.
    NotHere,
    /// It takes RTSS or administrator rights ([`NEEDS_RTSS_OR_ADMIN`]).
    NeedsRights,
    /// Windows' graphics events couldn't be traced.
    Failed,
}

/// The explanation behind [`NoRate::NeedsRights`].
pub const NEEDS_RTSS_OR_ADMIN: &str = "Start RivaTuner Statistics Server, or run Candela with administrator rights, \
     to see the frame rate: without RTSS Candela counts frames with Windows' graphics events, which Windows only \
     lets administrators and members of the Performance Log Users group trace.";

/// The explanation behind [`Etw::Refused`].
pub const REFUSED: &str = "Windows refused Candela's count of frames although Candela has the rights for it: a game's \
     anti-cheat may refuse it. Candela tries again every minute; RivaTuner Statistics Server can measure the frame \
     rate meanwhile.";

/// When RivaTuner Statistics Server runs with administrator rights and Candela
/// doesn't, Windows may keep its shared memory from Candela.
pub const RTSS_NEEDS_ADMIN: &str = "RivaTuner Statistics Server runs, but Windows doesn't let Candela read \
     its numbers without administrator rights: run Candela with administrator rights to see the frame rate.";

#[cfg(windows)]
pub use imp::FrameRate;

#[cfg(not(windows))]
/// The frame rate of the app in front; not measured on this system.
#[derive(Debug, Default)]
pub struct FrameRate;

#[cfg(not(windows))]
impl FrameRate {
    pub fn new() -> Self {
        Self
    }

    pub fn poll(&mut self) -> Reading {
        Reading {
            problem: Some(crate::NOT_SUPPORTED.to_string()),
            ..Reading::default()
        }
    }

    pub fn news(&self) -> Option<crate::News<'_>> {
        None
    }
}

#[cfg(windows)]
mod imp {
    use super::{Etw, NEEDS_RTSS_OR_ADMIN, REFUSED, RTSS_NEEDS_ADMIN, Reading, Source};
    use crate::etw::{self, Session, StartError};
    use crate::fps::PresentTracker;
    use crate::frametimes::FrameTimes;
    use crate::rtss;
    use crate::tally::News;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    /// After a failed start, the ETW session is tried again this much later.
    const RETRY: Duration = Duration::from_secs(30);

    /// Measures the frame rate of the app in front; see the module docs.
    pub struct FrameRate {
        rtss: rtss::Reader,
        fresh: rtss::Freshness,
        tracker: Arc<Mutex<PresentTracker>>,
        /// The frame times of the app in front, from the tracker.
        times: FrameTimes,
        session: Option<Session>,
        etw: Etw,
        etw_error: Option<String>,
        retry_at: Option<Instant>,
        /// The last process looked up by id, and its name.
        name: Option<(u32, Option<String>)>,
        /// RTSS's measuring period (frames, ms) that the last look saw first.
        period: Option<(u32, u32)>,
        /// The last period seen: its process, start and end.
        last_period: Option<(u32, u32, u32)>,
    }

    impl Default for FrameRate {
        fn default() -> Self {
            Self::new()
        }
    }

    impl FrameRate {
        pub fn new() -> Self {
            Self {
                rtss: rtss::Reader::new(),
                fresh: rtss::Freshness::default(),
                tracker: Arc::new(Mutex::new(PresentTracker::new(etw::ticks_per_second()))),
                times: FrameTimes::new(etw::ticks_per_second()),
                session: None,
                etw: Etw::Off,
                etw_error: None,
                retry_at: None,
                name: None,
                period: None,
                last_period: None,
            }
        }

        /// What the last [`FrameRate::poll`] saw first of the app in front: each frame,
        /// and each of RTSS's measuring periods, comes once. (A frame comes a little
        /// after it happened: `crate::frametimes::SETTLE`.)
        pub fn news(&self) -> Option<News<'_>> {
            match self.period {
                Some((frames, ms)) => Some(News::Period { frames, ms }),
                None => Some(self.times.news()).filter(|n| !n.is_empty()).map(|times| match self.times.doubtful() {
                    0 => News::Frames(times),
                    doubtful => News::Doubtful { times, doubtful },
                }),
            }
        }

        /// Looks at the app in front now.
        pub fn poll(&mut self) -> Reading {
            let pid = foreground_pid();
            self.period = None;
            let mut r = Reading {
                pid,
                ..Reading::default()
            };
            // With the rights Candela counts itself; RTSS only stands in.
            self.ensure_etw();
            let memory = self.rtss.memory();
            r.rtss = memory.is_some();
            if let Some((mem, table)) = memory.filter(|_| super::source(self.etw, true) == Some(Source::Rtss)) {
                let app = pid.and_then(|p| rtss::find(mem, &table, p));
                self.times.reset();
                match app {
                    Some(app) => {
                        r.process = Some(app.file_name().to_string());
                        if self.fresh.fresh(&app, Instant::now())
                            && let Some(s) = app.stats()
                        {
                            (r.fps, r.frame_time_ms, r.source) =
                                (Some(s.fps), Some(s.frame_time_ms), Some(Source::Rtss));
                            let period = (app.pid, app.time0, app.time1);
                            if self.last_period.replace(period) != Some(period) {
                                self.period = Some((app.frames, app.time1.wrapping_sub(app.time0)));
                            }
                        }
                    }
                    None => {
                        r.not_in_rtss = pid.is_some();
                        r.process = pid.and_then(|p| self.name_of(p));
                    }
                }
            } else {
                if self.session.is_some() {
                    let now = etw::now();
                    let stats = {
                        let mut t = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
                        t.prune(now);
                        self.times.update(&t, pid, now);
                        pid.and_then(|p| t.stats(p, now))
                    };
                    if let Some(s) = stats {
                        (r.fps, r.frame_time_ms, r.source) =
                            (Some(s.fps), Some(s.frame_time_ms), Some(Source::Etw));
                        (r.lows, r.graph) = (self.times.lows(), self.times.graph());
                    }
                } else {
                    // Without a session there are no new frames.
                    self.times.reset();
                }
                r.process = pid.and_then(|p| self.name_of(p));
            }
            r.etw = self.etw;
            if !r.rtss {
                r.problem = match self.etw {
                    Etw::Denied if self.rtss.denied() => Some(RTSS_NEEDS_ADMIN.to_string()),
                    Etw::Denied => Some(NEEDS_RTSS_OR_ADMIN.to_string()),
                    Etw::Refused => Some(REFUSED.to_string()),
                    Etw::Failed => Some(format!(
                        "Counting frames with Windows' graphics events failed ({}); RivaTuner Statistics Server \
                         can measure the frame rate instead.",
                        self.etw_error.as_deref().unwrap_or("unknown error")
                    )),
                    Etw::Off | Etw::Running => None,
                };
            }
            r
        }

        /// Starts the ETW session unless Windows refused it, or it failed lately.
        fn ensure_etw(&mut self) {
            if let Some(s) = &self.session {
                if s.running() {
                    return;
                }
                // Stopped from outside (another tool stopping sessions).
                self.session = None;
                self.fail("the trace session was stopped".into());
            }
            let now = Instant::now();
            if self.etw == Etw::Denied || self.retry_at.is_some_and(|t| now < t) {
                return;
            }
            match Session::start(Arc::clone(&self.tracker)) {
                Ok(s) => {
                    self.session = Some(s);
                    self.etw = Etw::Running;
                    self.etw_error = None;
                    self.retry_at = None;
                }
                Err(StartError::AccessDenied) => {
                    let (etw, retry) = Etw::denied(has_rights());
                    match etw {
                        Etw::Refused => tracing::warn!(
                            "frame rate: Windows refused the trace session although Candela has the rights (a game's \
                             anti-cheat may); trying again in a minute"
                        ),
                        _ => tracing::info!("frame rate: {}", StartError::AccessDenied),
                    }
                    self.etw = etw;
                    self.retry_at = retry.map(|r| now + r);
                }
                Err(StartError::Failed(e)) => {
                    tracing::warn!("frame rate: {e}");
                    self.fail(e);
                }
            }
        }

        fn fail(&mut self, error: String) {
            self.etw = Etw::Failed;
            self.etw_error = Some(error);
            self.retry_at = Some(Instant::now() + RETRY);
        }

        fn name_of(&mut self, pid: u32) -> Option<String> {
            match &self.name {
                Some((p, name)) if *p == pid => name.clone(),
                _ => {
                    let name = process_name(pid);
                    self.name = Some((pid, name.clone()));
                    name
                }
            }
        }
    }

    /// Whether Windows lets this process trace graphics events: an administrator's
    /// rights (elevated), or the Performance Log Users group.
    fn has_rights() -> bool {
        use windows::Win32::Security::{
            CheckTokenMembership, CreateWellKnownSid, PSID, WinBuiltinAdministratorsSid,
            WinBuiltinPerfLoggingUsersSid,
        };
        [WinBuiltinAdministratorsSid, WinBuiltinPerfLoggingUsersSid].into_iter().any(|kind| {
            // SAFETY: the group's identifier is built into a buffer of the largest
            // identifier's size (68 bytes, aligned), then checked against this
            // process's token; every pointer refers to a live local value.
            unsafe {
                let mut sid = [0u32; 17];
                let mut size = size_of_val(&sid) as u32;
                let psid = PSID(sid.as_mut_ptr().cast());
                if CreateWellKnownSid(kind, None, Some(psid), &mut size).is_err() {
                    return false;
                }
                let mut member = windows::core::BOOL(0);
                CheckTokenMembership(None, psid, &mut member).is_ok() && member.as_bool()
            }
        })
    }

    /// The process of the window in front; never Candela itself.
    fn foreground_pid() -> Option<u32> {
        // SAFETY: plain Win32 calls with a local out-parameter; the window handle
        // is only passed back to Windows.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_invalid() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            (pid != 0 && pid != std::process::id()).then_some(pid)
        }
    }

    /// A process's executable name from a snapshot of the process list (no
    /// handle to the process itself is opened).
    fn process_name(pid: u32) -> Option<String> {
        // SAFETY: the snapshot handle is closed below; the entry is a local with
        // its size set as the API requires.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut e = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut found = None;
            let mut more = Process32FirstW(snap, &mut e).is_ok();
            while more {
                if e.th32ProcessID == pid {
                    let len = e
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(e.szExeFile.len());
                    found = Some(String::from_utf16_lossy(&e.szExeFile[..len]));
                    break;
                }
                more = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
            found
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_says_what_is_missing() {
        let denied = Reading {
            etw: Etw::Denied,
            ..Reading::default()
        };
        let with_rtss = Reading {
            rtss: true,
            etw: Etw::Denied,
            ..Reading::default()
        };
        let failed = Reading {
            etw: Etw::Failed,
            ..Reading::default()
        };
        if crate::SUPPORTED {
            assert_eq!(denied.note(), Some(NoRate::NeedsRights));
            assert_eq!(with_rtss.note(), None, "RTSS measures it");
            assert_eq!(failed.note(), Some(NoRate::Failed));
            assert_eq!(Reading::default().note(), None);
        } else {
            assert_eq!(denied.note(), Some(NoRate::NotHere));
            let r = FrameRate::new().poll();
            assert_eq!(r.problem.as_deref(), Some(crate::NOT_SUPPORTED));
            assert!(r.fps.is_none() && r.stats().is_none());
        }
    }

    #[test]
    fn candela_counts_itself_whenever_it_can_and_rtss_only_stands_in() {
        assert_eq!(source(Etw::Running, true), Some(Source::Etw));
        assert_eq!(source(Etw::Running, false), Some(Source::Etw));
        for etw in [Etw::Denied, Etw::Refused, Etw::Failed, Etw::Off] {
            assert_eq!(source(etw, true), Some(Source::Rtss), "{etw:?}");
            assert_eq!(source(etw, false), None, "{etw:?}");
        }
    }

    #[test]
    fn a_refusal_with_the_rights_is_tried_again_after_a_minute() {
        assert_eq!(Etw::denied(true), (Etw::Refused, Some(Duration::from_secs(60))));
        assert_eq!(Etw::denied(false), (Etw::Denied, None));
        let refused = Reading {
            etw: Etw::Refused,
            ..Reading::default()
        };
        if crate::SUPPORTED {
            assert_eq!(refused.note(), Some(NoRate::Failed));
        }
        assert!(REFUSED.contains("anti-cheat may refuse it") && REFUSED.contains("every minute"));
    }

    #[test]
    fn stats_need_both_numbers() {
        let r = Reading {
            fps: Some(120.0),
            frame_time_ms: Some(8.3),
            ..Reading::default()
        };
        assert_eq!(
            r.stats(),
            Some(FrameStats {
                fps: 120.0,
                frame_time_ms: 8.3
            })
        );
        let half = Reading {
            fps: Some(120.0),
            ..Reading::default()
        };
        assert_eq!(half.stats(), None);
    }

    #[test]
    fn readings_serialize_for_the_website() {
        let r = Reading {
            pid: Some(4242),
            process: Some("cs2.exe".into()),
            fps: Some(287.0),
            frame_time_ms: Some(3.47),
            source: Some(Source::Rtss),
            lows: None,
            graph: None,
            rtss: true,
            not_in_rtss: false,
            etw: Etw::Off,
            problem: None,
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["source"], "rtss");
        assert_eq!(v["etw"], "off");
        assert_eq!(v["not_in_rtss"], false);
        assert_eq!(serde_json::to_value(Etw::Refused).unwrap(), "refused");
        assert_eq!(v["process"], "cs2.exe");
        assert!(v["lows"].is_null() && v.get("graph").is_none());
        let etw = Reading {
            lows: Some(Lows {
                low_1: 97.5,
                low_01: 71.25,
                frames: 1440,
            }),
            graph: Some(FrameGraph {
                points: vec![7.0; 4],
                top_ms: 14.0,
            }),
            ..r
        };
        let v = serde_json::to_value(&etw).unwrap();
        assert_eq!(v["lows"], serde_json::json!({ "low_1": 97.5, "low_01": 71.25, "frames": 1440 }));
        assert!(v.get("graph").is_none(), "the graph stays in the service");
    }
}
