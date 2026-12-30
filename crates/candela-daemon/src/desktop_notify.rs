//! Alerts on a Linux desktop: a notification through the desktop's own service
//! (`org.freedesktop.Notifications`), sent with `notify-send` from libnotify, as
//! Candela already calls `pactl`, `xdg-open` and `systemctl`. On Windows the tray app
//! shows them.
//!
//! [`available`] says whether one would reach anybody: `notify-send` is there and the
//! session bus has the service, or can start it. A PC without a desktop (a server)
//! has neither, and the page says so instead of promising a notification.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The D-Bus name of the desktop's notifications.
const SERVICE: &str = "org.freedesktop.Notifications";
/// How long [`available`]'s answer is kept: a desktop can start after the service.
const KEEP: Duration = Duration::from_secs(60);

/// Shows `title` and `body` as a notification, without waiting for it; `critical`
/// ones (a countdown, a fan or pump that stopped) stay until they are closed. (Tests
/// see what the alerts would send in `AlertService::notified` instead.)
#[cfg_attr(test, allow(dead_code))]
pub fn send(title: &str, body: &str, critical: bool) {
    let Some(program) = find("notify-send") else {
        tracing::warn!("no notification for {title:?}: notify-send isn't installed");
        return;
    };
    let args = arguments(title, body, critical);
    let title = title.to_string();
    std::thread::spawn(move || {
        if let Err(why) = run(&program, &args) {
            tracing::warn!("no notification for {title:?}: {why}");
        }
    });
}

/// Runs `program` (`notify-send`) with `args` to its end.
fn run(program: &Path, args: &[String]) -> Result<(), String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("notify-send said {:?}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// The most characters of a title or text: a notification shows a few lines.
const MOST: usize = 400;

/// `notify-send`'s arguments for one notification. The texts name devices and
/// sensors, which people name themselves: no control characters (a NUL would keep
/// `notify-send` from starting), not too long, and the text with `&`, `<` and `>`
/// escaped, as the service reads it as markup; and its backslashes doubled, as
/// `notify-send` turns `\n` or `\074` in it into characters first.
fn arguments(title: &str, body: &str, critical: bool) -> Vec<String> {
    let plain = |text: &str| -> String {
        text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MOST).collect()
    };
    let body = plain(body).replace('\\', "\\\\").replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let urgency = if critical { "critical" } else { "normal" };
    ["--app-name=Candela", "--icon=dialog-warning", "--urgency", urgency, "--"]
        .map(str::to_string)
        .into_iter()
        .chain([plain(title), body])
        .collect()
}

/// Whether a notification would reach somebody here: `None` until it is known. The
/// answer is kept for [`KEEP`], then asked again on a thread of its own, so nobody
/// waits for `busctl`.
pub fn available() -> Option<bool> {
    static LAST: Mutex<(Option<(Instant, bool)>, bool)> = Mutex::new((None, false));
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (known, asking) = *last;
    if known.is_none_or(|(at, _)| at.elapsed() >= KEEP) && !asking {
        last.1 = true;
        std::thread::spawn(|| {
            let answer = find("notify-send").is_some() && (on_bus() || activatable(&data_dirs()));
            *LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (Some((Instant::now(), answer)), false);
        });
    }
    known.map(|(_, answer)| answer)
}

/// A program in `PATH`.
fn find(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

/// Whether a program on the session bus owns [`SERVICE`] now (a desktop's shell).
fn on_bus() -> bool {
    let Some(busctl) = find("busctl") else {
        return false;
    };
    Command::new(busctl)
        .args(["--user", "--timeout=2", "status", SERVICE])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The folders whose `dbus-1/services` list what the session bus can start.
fn data_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = dirs::data_dir().into_iter().collect();
    let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|d| !d.is_empty());
    dirs.extend(shared.as_deref().unwrap_or("/usr/local/share:/usr/share").split(':').map(PathBuf::from));
    dirs
}

/// Whether the session bus can start a program for [`SERVICE`] (dunst, mako and
/// the like install a file for it).
fn activatable(dirs: &[PathBuf]) -> bool {
    dirs.iter()
        .filter_map(|d| std::fs::read_dir(d.join("dbus-1/services")).ok())
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .any(|text| names(&text, SERVICE))
}

/// Whether a D-Bus service file says `Name=service`.
fn names(text: &str, service: &str) -> bool {
    text.lines().any(|l| l.trim().strip_prefix("Name=").is_some_and(|n| n.trim() == service))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_countdown_stays_and_an_alert_goes_by_itself() {
        let alert = arguments("Pump stopped", "-1 rpm", false);
        assert_eq!(alert, ["--app-name=Candela", "--icon=dialog-warning", "--urgency", "normal", "--", "Pump stopped", "-1 rpm"]);
        assert_eq!(arguments("Loop too warm", "Shuts the PC down in 60 s", true)[3], "critical");
        // Names people give: plain text, whatever is in them.
        let named = arguments("Fan <1>\0", "R&D <b>rig</b>\nstopped", false);
        assert_eq!(named[5..], ["Fan <1> ", "R&amp;D &lt;b&gt;rig&lt;/b&gt; stopped"]);
        assert_eq!(arguments(&"x".repeat(5000), "", false)[5].len(), MOST);
        // notify-send decodes \074 to <: it gets \\074, which it decodes to \074.
        assert_eq!(arguments("t", r"C:\Games \074b\076", false)[6], r"C:\\Games \\074b\\076");
    }

    /// A stand-in for `notify-send` that writes down what it was given.
    #[test]
    fn notify_send_gets_the_title_and_text_as_they_are() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("candela-notify-send-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (program, got) = (root.join("notify-send"), root.join("got"));
        let script = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n[ \"$7\" != fail ] || {{ echo no bus >&2; exit 1; }}\n", got.display());
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        run(&program, &arguments("Pump stopped", "Shuts the PC down in 60 s; `$HOME` stays", true)).unwrap();
        let said = std::fs::read_to_string(&got).unwrap();
        assert_eq!(said, "--app-name=Candela\n--icon=dialog-warning\n--urgency\ncritical\n--\nPump stopped\nShuts the PC down in 60 s; `$HOME` stays\n");
        assert_eq!(run(&program, &arguments("x", "fail", false)), Err("notify-send said \"no bus\"".into()));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_notification_service_the_bus_can_start_counts() {
        let root = std::env::temp_dir().join(format!("candela-notify-{}", std::process::id()));
        let services = root.join("share/dbus-1/services");
        std::fs::create_dir_all(&services).unwrap();
        let dirs = [Path::new("/nowhere").to_path_buf(), root.join("share")];
        assert!(!activatable(&dirs));
        std::fs::write(services.join("org.freedesktop.Notifications.service"), "[D-BUS Service]\nName=org.freedesktop.Notifications.Extra\n").unwrap();
        assert!(!activatable(&dirs));
        std::fs::write(services.join("fr.emersion.mako.service"), "[D-BUS Service]\nName=org.freedesktop.Notifications\nExec=/usr/bin/mako\n").unwrap();
        assert!(activatable(&dirs));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
