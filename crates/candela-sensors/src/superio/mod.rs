//! Motherboard fan headers and sensors through the board's Super I/O chip
//! (Nuvoton, ITE, Fintek), built from `docs/protocols/super-io.md` alone (clean
//! room: no other project's code was read).
//!
//! - **Windows:** PawnIO's LpcIO module, one instance per port pair (0x2E/0x2F and
//!   0x4E/0x4F), every access under the ISA mutex (3.1, 3.5). [`source`] reads
//!   fan speeds, temperatures (labelled by their source, 4.1.6) and voltages at
//!   the pin; [`device`] drives the headers of the chips Candela may control.
//! - **Linux:** the existing hwmon source keeps reading; [`sysfs`] drives the
//!   headers through the kernel's nct6775, it87 and nct6683 drivers' files.
//!   Candela never touches I/O ports on Linux.
//!
//! Control (section 1): the Nuvoton classic layout (NCT6779D to NCT6799D,
//! NCT6701D, NCT5585D) on both systems; ITE chips with separate 8-bit duty
//! registers, first chip only, on Windows and through the kernel's own it87 on
//! Linux; and, experimental, MSI's NCT6687D on the boards of open question 47
//! (customer id and board name giving the same map, 7.3.3.1), on Windows through
//! the fan engine's configuration transaction and on Linux through the kernel's
//! own nct6683. Everything else is read only. A header is taken over only after the
//! user picks a mode for it, one at a time, with its saved bytes on disk before
//! the first write ([`records`]), and handed back as 7.5 says: when the user asks,
//! when Candela stops, before the system sleeps and on the next start after a
//! crash.
//!
//! **The I/O lock (open question 2), the project lead's decision:** on Windows
//! Candela clears the Nuvoton hardware monitor's I/O lock, and only so: on classic
//! chips from the NCT6791D on, bit 4 of register 0x28 of logical device 0x0B
//! alone, by a read-modify-write, only when it reads set (at detection and after a
//! resume). When the vendor id stops reading later in a session (the lock came
//! back), it is cleared once more; the third time in a session Candela stops
//! reading that chip and reports that the board's firmware keeps locking the
//! monitor. Every clearing is logged and shown in the chip's details. Besides the
//! keys and the device selection (0x07) it is the only configuration register
//! Candela writes; [`gate`] lets nothing else through and its tests prove it.
//!
//! Files: [`chips`] (section 2), [`gate`] (the allow-list), [`lpc`] (the module,
//! the mutex), [`detect`] (7.1, section 5), [`regs`] (3.3, section 4), [`read`]
//! (7.2), [`control`] (7.3 to 7.5), [`board`] (the chips of one PC, 7.6, the lock
//! policy), [`headers`] (section 9), [`records`] (7.3 step 3, 7.6), [`rescue`]
//! (7.6 as open question 45 has it), [`device`] (the fan channels, 7.4, 7.7,
//! 7.8), [`sysfs`] (7.9), [`source`] (the sensors).

// The PawnIO path runs on Windows only and the hwmon path on Linux only; both
// are built and tested everywhere.
#[cfg_attr(not(windows), allow(dead_code))]
mod board;
#[cfg_attr(not(windows), allow(dead_code))]
mod chips;
#[cfg_attr(not(windows), allow(dead_code))]
mod control;
#[cfg_attr(not(windows), allow(dead_code))]
mod detect;
mod device;
#[cfg_attr(not(windows), allow(dead_code))]
mod gate;
mod headers;
#[cfg_attr(not(windows), allow(dead_code))]
mod lpc;
#[cfg_attr(not(windows), allow(dead_code))]
mod read;
mod records;
#[cfg_attr(not(windows), allow(dead_code))]
mod regs;
#[cfg_attr(not(windows), allow(dead_code))]
mod rescue;
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod source;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod sysfs;
#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests;

pub use chips::BoardName;

use candela_core::Device;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The driver name of the fan devices (and of their descriptor).
pub const DRIVER: &str = "superio";

/// The file the saved bytes go to, next to the configuration.
pub const RECORDS_FILE: &str = "superio-fans.json";

/// Time, so that the tests can run the waits of section 8 without waiting.
pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> Instant;
    fn sleep(&self, d: Duration);
}

/// The real clock.
pub(crate) struct RealClock;

impl Clock for RealClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

static RECORDS_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Where the saved bytes of taken-over headers go (`superio-fans.json` next to
/// the configuration). Until it is set, no header is taken over.
pub fn set_records_file(path: PathBuf) {
    *RECORDS_PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
}

pub(crate) fn records_file() -> Option<PathBuf> {
    RECORDS_PATH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// The hwmon device names whose headers Candela drives on Linux (7.9), for the
/// udev rule in `docs/linux-permissions.md` that lets the service write their
/// `pwmN` and `pwmN_enable` files.
pub fn linux_hwmon_names() -> impl Iterator<Item = &'static str> {
    sysfs::DRIVEN.iter().map(|(name, _, _)| *name)
}

/// What the last [`recover_at_start`] couldn't do, which only a restart of the PC
/// fixes: shown with the notes of [`devices`] until the next recovery.
static ATTENTION: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn set_attention(texts: Vec<String>) {
    *ATTENTION.lock().unwrap_or_else(|e| e.into_inner()) = texts;
}

/// Hands back what an earlier run left taken over (7.6), as open question 45 has
/// it and nothing more: run once at start, before anything else (the caller makes
/// sure no running Candela holds the hardware). Does nothing (and opens nothing)
/// when no record is on disk. On Windows each record gets one mutex hold in which
/// its chip is proven to be the record's (a set I/O lock is never cleared here),
/// ITE chips pass the polarity test, and the hand-back's writes are read back.
/// Returns what it did, for the log; what needs a restart of the PC is also shown
/// with the notes of [`devices`].
pub fn recover_at_start() -> Vec<String> {
    let Some(path) = records_file() else {
        return Vec::new();
    };
    match records::RecordFile::new(path.clone()).load_checked() {
        Ok(r) if r.is_empty() => {
            set_attention(Vec::new());
            return Vec::new();
        }
        Ok(_) => {}
        Err(e) => {
            let text = format!(
                "the saved settings of the headers Candela had taken over: {e}; nothing was handed back; {}",
                rescue::RESTART
            );
            set_attention(vec![text.clone()]);
            return vec![text];
        }
    }
    #[cfg(windows)]
    {
        let done = windows::recover(path);
        set_attention(
            done.iter()
                .filter(|r| r.restart)
                .map(|r| r.text.clone())
                .collect(),
        );
        done.into_iter().map(|r| r.text).collect()
    }
    #[cfg(target_os = "linux")]
    {
        set_attention(Vec::new());
        sysfs::recover_at_start(&sysfs::SysRoot::default(), path)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        vec!["motherboard fan headers aren't supported on this system".into()]
    }
}

/// The motherboard fan devices of this PC: one per chip whose headers Candela may
/// drive. The second list says what was found but isn't controlled, and why.
pub fn devices() -> (Vec<Box<dyn Device>>, Vec<String>) {
    let Some(path) = records_file() else {
        return (
            Vec::new(),
            vec!["motherboard fan headers: the service didn't say where to keep their saved settings".into()],
        );
    };
    #[cfg(windows)]
    let (devices, mut notes) = windows::devices(path);
    #[cfg(target_os = "linux")]
    let (devices, mut notes) = sysfs::devices(&sysfs::SysRoot::default(), path);
    #[cfg(not(any(windows, target_os = "linux")))]
    let (devices, mut notes): (Vec<Box<dyn Device>>, Vec<String>) = {
        let _ = path;
        (Vec::new(), Vec::new())
    };
    for text in ATTENTION.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        let note = format!("motherboard fans: {text}");
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    (devices, notes)
}
