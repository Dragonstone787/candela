//! Shutting the PC down or suspending it, for an alert whose countdown ran out.
//! Behind [`Power`], so tests use a fake and the demo mode only logs: nothing here
//! runs in a test build (see [`for_service`]).

use super::PowerAction;
use std::sync::Arc;

/// What turns the PC off.
pub trait Power: Send + Sync {
    /// Shuts the PC down and turns it off. On Windows open programs are closed
    /// without asking to save: the countdown was the time for that, and one that
    /// asks would hold the shutdown back until somebody answers.
    fn shutdown(&self) -> Result<(), String>;
    /// Puts the PC to sleep. May return only once it wakes up again.
    fn suspend(&self) -> Result<(), String>;
}

/// Carries `action` out with `power`.
pub fn run(power: &dyn Power, action: PowerAction) -> Result<(), String> {
    match action {
        PowerAction::None => Ok(()),
        PowerAction::Shutdown => power.shutdown(),
        PowerAction::Suspend => power.suspend(),
    }
}

/// Only says what it would do: the demo mode, and test builds.
pub struct LogOnly;

impl Power for LogOnly {
    fn shutdown(&self) -> Result<(), String> {
        tracing::warn!("alert: the PC would shut down now (demo mode: only logged)");
        Ok(())
    }
    fn suspend(&self) -> Result<(), String> {
        tracing::warn!("alert: the PC would go to sleep now (demo mode: only logged)");
        Ok(())
    }
}

/// The PC's own: Windows asks the system, Linux asks systemd.
struct System;

/// The power for a service: the real one unless `demo`, never in a test build.
pub fn for_service(demo: bool) -> Arc<dyn Power> {
    if demo || cfg!(test) {
        Arc::new(LogOnly)
    } else {
        Arc::new(System)
    }
}

#[cfg(windows)]
impl Power for System {
    fn shutdown(&self) -> Result<(), String> {
        use windows::Win32::System::Shutdown::{
            EWX_FORCE, EWX_POWEROFF, ExitWindowsEx, SHTDN_REASON_FLAG_PLANNED,
            SHTDN_REASON_MAJOR_HARDWARE, SHTDN_REASON_MINOR_ENVIRONMENT,
        };
        win::shutdown_privilege()?;
        let reason = SHTDN_REASON_MAJOR_HARDWARE | SHTDN_REASON_MINOR_ENVIRONMENT | SHTDN_REASON_FLAG_PLANNED;
        // Forced in the first call: once a shutdown that waits for programs is under
        // way, Windows starts no second one. With EWX_FORCE Windows closes the open
        // programs and shows no screen that waits for the user; EWX_POWEROFF turns the
        // power off. (ExitWindowsEx shuts down the PC of the session it is called in;
        // InitiateSystemShutdownEx is for other computers and shows a dialog.) Nor is
        // Candela asked: the caller waits until no screen's memory is written.
        // SAFETY: plain flags; Windows starts the shutdown and returns.
        unsafe { ExitWindowsEx(EWX_POWEROFF | EWX_FORCE, reason) }
            .map_err(|e| format!("Windows refused to shut down: {e}"))
    }

    fn suspend(&self) -> Result<(), String> {
        use windows::Win32::System::Power::SetSuspendState;
        win::shutdown_privilege()?;
        // Sleep (not hibernate), not forced, wake-up events allowed.
        // SAFETY: plain flags; returns once the PC is awake again.
        if unsafe { SetSuspendState(0, 0, 0) } == 0 {
            return Err(format!(
                "Windows refused to go to sleep: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::PCWSTR;

    /// Turns on the right to shut the PC down in this process's token (every
    /// account has it, switched off until a program asks).
    pub fn shutdown_privilege() -> Result<(), String> {
        let mut token = HANDLE::default();
        // SAFETY: this process's own token, closed below.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) }
            .map_err(|e| format!("can't open this program's token: {e}"))?;
        let mut luid = LUID::default();
        // SAFETY: a constant privilege name and a LUID to fill.
        let looked = unsafe { LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut luid) };
        let result = looked
            .map_err(|e| format!("can't look up the shutdown right: {e}"))
            .and_then(|()| {
                let tp = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Privileges: [LUID_AND_ATTRIBUTES {
                        Luid: luid,
                        Attributes: SE_PRIVILEGE_ENABLED,
                    }],
                };
                // SAFETY: one privilege in a correctly built TOKEN_PRIVILEGES.
                unsafe { AdjustTokenPrivileges(token, false, Some(std::ptr::from_ref(&tp)), 0, None, None) }
                    .map_err(|e| format!("can't turn on the shutdown right: {e}"))
            });
        // SAFETY: the token opened above, closed once.
        let _ = unsafe { CloseHandle(token) };
        result
    }
}

#[cfg(not(windows))]
impl Power for System {
    fn shutdown(&self) -> Result<(), String> {
        systemctl("poweroff")
    }
    fn suspend(&self) -> Result<(), String> {
        systemctl("suspend")
    }
}

#[cfg(not(windows))]
fn systemctl(what: &str) -> Result<(), String> {
    let out = std::process::Command::new("systemctl")
        .arg(what)
        .output()
        .map_err(|e| format!("can't run systemctl {what}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "systemctl {what} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Linux: what logind answers this account when it asks to shut the PC down and to
/// suspend it, as `{"shutdown": …, "suspend": …}`: "yes", "challenge" (only with an
/// administrator's password, which nobody types for an alert), "no" or "na" (not
/// here). Only the account in front of the screen gets "yes" by default; a service
/// on a PC nobody sits at, or over SSH, gets "challenge". `None` elsewhere and until
/// known; asked again every minute on a thread of its own, so nobody waits.
pub fn allowed() -> Option<serde_json::Value> {
    #[cfg(target_os = "linux")]
    {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        static LAST: Mutex<(Option<(Instant, serde_json::Value)>, bool)> = Mutex::new((None, false));
        let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let stale = last.0.as_ref().is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(60));
        if stale && !last.1 {
            last.1 = true;
            std::thread::spawn(|| {
                let ask = |method| ask_logind(method).map_or(serde_json::Value::Null, serde_json::Value::from);
                let answer = serde_json::json!({ "shutdown": ask("CanPowerOff"), "suspend": ask("CanSuspend") });
                *LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (Some((Instant::now(), answer)), false);
            });
        }
        last.0.as_ref().map(|(_, answer)| answer.clone())
    }
    #[cfg(not(target_os = "linux"))]
    None
}

/// logind's answer to `method` (`CanPowerOff`, `CanSuspend`): a question only.
#[cfg(target_os = "linux")]
fn ask_logind(method: &str) -> Option<String> {
    let out = std::process::Command::new("busctl")
        .args(["--system", "--timeout=2", "call", "org.freedesktop.login1", "/org/freedesktop/login1"])
        .args(["org.freedesktop.login1.Manager", method])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| logind_answer(&String::from_utf8_lossy(&out.stdout))).flatten()
}

/// The word of busctl's answer `s "challenge"`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn logind_answer(said: &str) -> Option<String> {
    let word = said.trim().strip_prefix("s ")?.trim().strip_prefix('"')?.strip_suffix('"')?;
    (!word.is_empty()).then(|| word.to_string())
}

#[test]
fn logind_answers_are_read_as_busctl_prints_them() {
    assert_eq!(logind_answer("s \"challenge\"\n").as_deref(), Some("challenge"));
    assert_eq!(logind_answer("s \"yes\""), Some("yes".into()));
    assert_eq!((logind_answer(""), logind_answer("b true"), logind_answer("s \"\"")), (None, None, None));
}

/// A power that only records what it was asked, for tests.
#[cfg(test)]
#[derive(Default)]
pub struct Fake {
    pub asked: std::sync::Mutex<Vec<PowerAction>>,
    /// What it answers to a shutdown instead of taking it.
    pub refusal: std::sync::Mutex<Option<String>>,
}

#[cfg(test)]
impl Power for Fake {
    fn shutdown(&self) -> Result<(), String> {
        self.asked.lock().unwrap().push(PowerAction::Shutdown);
        self.refusal.lock().unwrap().clone().map_or(Ok(()), Err)
    }
    fn suspend(&self) -> Result<(), String> {
        self.asked.lock().unwrap().push(PowerAction::Suspend);
        Err("the fake can't sleep".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_builds_never_get_the_real_power() {
        // Whatever the mode, a test build only logs: `System` is never made here.
        for demo in [false, true] {
            let p = for_service(demo);
            assert_eq!(run(p.as_ref(), PowerAction::Shutdown), Ok(()));
            assert_eq!(run(p.as_ref(), PowerAction::Suspend), Ok(()));
        }
        let fake = Fake::default();
        assert_eq!(run(&fake, PowerAction::None), Ok(()));
        assert!(run(&fake, PowerAction::Suspend).is_err());
        assert_eq!(*fake.asked.lock().unwrap(), [PowerAction::Suspend]);
    }
}
