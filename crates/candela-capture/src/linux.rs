//! Linux: live capture through usbmon's binary interface
//! (`Documentation/usb/usbmon.rst`): `/dev/usbmonN`, one per bus, readable by root
//! only. Each reader waits with `poll` (a tenth of a second at a time, so a stop is
//! seen at once) and takes one event per `MON_IOCX_GETX`, header and data.
//!
//! Only the buses of the selected devices are opened; everything else on them is
//! dropped by the session. Status checks read `/sys`, and only ask the system
//! whether `/dev/usbmon*` could be read (`access`): nothing is opened. Read access
//! counts as much as root.

use crate::backend::{Backend, LiveCapture, QUEUE, Status};
use crate::devices::{self, UsbDevice};
use crate::event::UsbEvent;
use crate::format::source;
use crate::session::{Bystander, Target};
use std::collections::BTreeSet;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// usbmon.
pub struct Usbmon;

/// `struct mon_get_arg`.
#[repr(C)]
struct MonGetArg {
    hdr: *mut libc::c_void,
    data: *mut libc::c_void,
    alloc: libc::size_t,
}

const MON_IOC_MAGIC: u32 = 0x92;
/// `MON_IOCT_RING_SIZE`, `_IO(MON_IOC_MAGIC, 4)`.
const MON_IOCT_RING_SIZE: libc::Ioctl = libc::_IO(MON_IOC_MAGIC, 4);
/// `MON_IOCX_GETX`, `_IOW(MON_IOC_MAGIC, 10, struct mon_get_arg)`.
const MON_IOCX_GETX: libc::Ioctl = libc::_IOW::<MonGetArg>(MON_IOC_MAGIC, 10);
/// The kernel buffer asked for (the kernel caps it near 1.2 MB).
const RING_BYTES: libc::c_ulong = 1 << 20;
/// Most data taken per event.
const DATA_MAX: usize = 64 * 1024;
/// A batch goes to the session after this many events or this long.
const BATCH: usize = 256;
const BATCH_AGE: Duration = Duration::from_millis(50);

/// The usbmon devices the kernel offers, from sysfs.
fn interfaces() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir("/sys/class/usbmon")
        .map(|d| {
            d.flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    names.sort_by_key(|n| {
        n.trim_start_matches("usbmon")
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    });
    names.into_iter().map(|n| format!("/dev/{n}")).collect()
}

fn loaded() -> bool {
    Path::new("/sys/class/usbmon").is_dir() || Path::new("/sys/module/usbmon").is_dir()
}

fn is_root() -> bool {
    // SAFETY: a plain query of this process's effective user.
    unsafe { libc::geteuid() == 0 }
}

/// Whether this process may read every one of `paths`, asked without opening them.
fn readable(paths: &[String]) -> bool {
    !paths.is_empty()
        && paths.iter().all(|p| {
            std::ffi::CString::new(p.as_str()).is_ok_and(|c| {
                // SAFETY: a zero-terminated path; nothing is opened.
                unsafe { libc::access(c.as_ptr(), libc::R_OK) == 0 }
            })
        })
}

/// The one command that gives this process's user read access to the usbmon
/// devices, until they are made again (the next start of the PC, or of usbmon).
fn access_command() -> String {
    // SAFETY: a plain query of this process's effective user.
    let uid = unsafe { libc::geteuid() };
    format!("sudo setfacl -m u:{uid}:r /dev/usbmon*")
}

/// What capturing needs and has: `loaded` usbmon, `root`, `readable` devices.
fn status_of(loaded: bool, root: bool, readable: bool, interfaces: Vec<String>) -> Status {
    let rights = root || readable;
    let problem = if !loaded {
        Some("the usbmon kernel module isn't loaded: `sudo modprobe usbmon`".to_string())
    } else if !rights {
        Some("capturing needs read access to /dev/usbmonN: run Candela as root while capturing, or give it read access".to_string())
    } else {
        None
    };
    Status {
        platform: "linux".into(),
        method: Some(source::USBMON.into()),
        ready: loaded && rights,
        installed: Some(loaded),
        restart_needed: false,
        rights: Some(rights),
        command: (loaded && !rights).then(access_command),
        interfaces,
        problem,
        links: Vec::new(),
    }
}

/// What a failed open of a usbmon device means.
fn open_error(path: &str, err: &std::io::Error) -> String {
    match err.raw_os_error() {
        Some(libc::EACCES) | Some(libc::EPERM) => {
            format!(
                "{path}: capturing needs read access to it (run Candela as root while capturing, or `{}`)",
                access_command()
            )
        }
        Some(libc::ENOENT) => {
            format!("{path} doesn't exist: load the usbmon kernel module (sudo modprobe usbmon)")
        }
        _ => format!("{path}: {err}"),
    }
}

impl Backend for Usbmon {
    fn status(&self) -> Status {
        let loaded = loaded();
        let interfaces = interfaces();
        let readable = loaded && readable(&interfaces);
        status_of(loaded, is_root(), readable, interfaces)
    }

    fn devices(&self) -> Result<Vec<UsbDevice>, String> {
        devices::list()
    }

    fn start(&self, targets: &[UsbDevice]) -> Result<LiveCapture, String> {
        if targets.is_empty() {
            return Err("choose at least one device".into());
        }
        let buses: BTreeSet<u16> = targets
            .iter()
            .map(|t| t.busnum)
            .filter(|b| *b != 0)
            .collect();
        if buses.is_empty() {
            return Err("the chosen devices have no bus number".into());
        }
        let all = devices::list().unwrap_or_default();
        let mut fds = Vec::new();
        for bus in &buses {
            let path = format!("/dev/usbmon{bus}");
            let c_path = std::ffi::CString::new(path.clone()).map_err(|e| e.to_string())?;
            // SAFETY: a NUL-terminated path; the descriptor is owned right away.
            let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
            if fd < 0 {
                return Err(open_error(&path, &std::io::Error::last_os_error()));
            }
            // SAFETY: `fd` was just opened and nothing else owns it.
            let fd = unsafe { OwnedFd::from_raw_fd(fd) };
            // A bigger kernel buffer, so bursts aren't lost; a refusal is harmless.
            // SAFETY: an integer argument, as the ioctl takes.
            unsafe { libc::ioctl(fd.as_raw_fd(), MON_IOCT_RING_SIZE, RING_BYTES) };
            fds.push((path, fd));
        }
        let (tx, rx) = sync_channel(QUEUE);
        let stop = Arc::new(AtomicBool::new(false));
        let notes = Arc::new(Mutex::new(Vec::new()));
        let mut threads = Vec::new();
        for (path, fd) in fds {
            let (tx, stop, notes) = (tx.clone(), Arc::clone(&stop), Arc::clone(&notes));
            let t = std::thread::Builder::new()
                .name("capture-usbmon".into())
                .spawn(move || read_loop(&path, fd, &stop, &tx, &notes))
                .map_err(|e| format!("starting the capture: {e}"))?;
            threads.push(t);
        }
        drop(tx);
        let chosen: Vec<Target> = targets
            .iter()
            .map(|t| Target {
                device: t.capture_device(),
                bus: t.busnum,
                address: u16::from(t.address),
            })
            .collect();
        let bystanders = all
            .iter()
            .filter(|d| buses.contains(&d.busnum) && !targets.iter().any(|t| t.id == d.id))
            .map(|d| Bystander {
                bus: d.busnum,
                address: u16::from(d.address),
                vid: d.vid,
                pid: d.pid,
            })
            .collect();
        Ok(LiveCapture::new(
            source::USBMON,
            rx,
            chosen,
            bystanders,
            Box::new(move || {
                stop.store(true, Ordering::SeqCst);
                for t in threads {
                    let _ = t.join();
                }
                std::mem::take(&mut *notes.lock().unwrap_or_else(|e| e.into_inner())).into()
            }),
        ))
    }
}

/// The length of the data that follows an event header (`len_cap`, in this
/// machine's byte order).
fn captured_len(hdr: &[u8; 64]) -> usize {
    let w = [hdr[36], hdr[37], hdr[38], hdr[39]];
    u32::from_ne_bytes(w) as usize
}

/// Reads one bus until stopped or the session goes away.
fn read_loop(
    path: &str,
    fd: OwnedFd,
    stop: &AtomicBool,
    tx: &SyncSender<Vec<UsbEvent>>,
    notes: &Mutex<Vec<String>>,
) {
    let mut hdr = [0u8; 64];
    let mut data = vec![0u8; DATA_MAX];
    let mut batch: Vec<UsbEvent> = Vec::new();
    let mut since = Instant::now();
    let mut problem: Option<String> = None;
    while !stop.load(Ordering::SeqCst) {
        let mut pfd = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        let ready = unsafe { libc::poll(&mut pfd, 1, 100) };
        if ready < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            problem = Some(format!("{path}: {e}"));
            break;
        }
        if ready > 0 && pfd.revents & libc::POLLIN != 0 {
            let mut arg = MonGetArg {
                hdr: hdr.as_mut_ptr().cast(),
                data: data.as_mut_ptr().cast(),
                alloc: data.len(),
            };
            // SAFETY: `arg` points at 64 bytes for the header and `alloc` bytes of data.
            let r = unsafe { libc::ioctl(fd.as_raw_fd(), MON_IOCX_GETX, &mut arg) };
            if r < 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                problem = Some(format!("{path}: {e}"));
                break;
            }
            let n = captured_len(&hdr).min(data.len());
            let mut packet = hdr.to_vec();
            packet.extend_from_slice(&data[..n]);
            if let Ok(Some(ev)) = UsbEvent::from_usbmon(&packet, true, cfg!(target_endian = "big"))
            {
                batch.push(ev);
            }
        } else if ready > 0 && pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            problem = Some(format!("{path} closed"));
            break;
        }
        if !batch.is_empty() && (batch.len() >= BATCH || since.elapsed() >= BATCH_AGE) {
            if tx.send(std::mem::take(&mut batch)).is_err() {
                break;
            }
            since = Instant::now();
        }
    }
    if !batch.is_empty() {
        let _ = tx.send(batch);
    }
    if let Some(p) = problem {
        tracing::warn!("capture: {p}");
        notes.lock().unwrap_or_else(|e| e.into_inner()).push(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_numbers_and_headers() {
        // The generic Linux encoding (x86, ARM): _IO(0x92, 4) and
        // _IOW(0x92, 10, three pointer-sized fields).
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        {
            assert_eq!(i128::from(MON_IOCT_RING_SIZE), 0x9204);
            assert_eq!(i128::from(MON_IOCX_GETX), 0x4018_920A);
        }
        let mut hdr = [0u8; 64];
        hdr[36..40].copy_from_slice(&7u32.to_ne_bytes());
        assert_eq!(captured_len(&hdr), 7);
        let e = std::io::Error::from_raw_os_error(libc::EACCES);
        assert!(open_error("/dev/usbmon1", &e).contains("root"));
        let e = std::io::Error::from_raw_os_error(libc::ENOENT);
        assert!(open_error("/dev/usbmon1", &e).contains("modprobe usbmon"));
    }

    #[test]
    fn read_access_counts_as_much_as_root() {
        let devs = || vec!["/dev/usbmon0".to_string(), "/dev/usbmon1".to_string()];
        let reads = status_of(true, false, true, devs());
        assert!(reads.ready && reads.rights == Some(true) && reads.problem.is_none());
        assert_eq!(reads.command, None);
        let root = status_of(true, true, false, devs());
        assert!(root.ready && root.command.is_none());
        let neither = status_of(true, false, false, devs());
        assert!(!neither.ready && neither.rights == Some(false));
        let command = neither.command.unwrap();
        assert!(command.starts_with("sudo setfacl -m u:") && command.ends_with(":r /dev/usbmon*"), "{command}");
        assert!(neither.problem.unwrap().contains("read access"));
        // Not loaded: loading it comes first.
        let unloaded = status_of(false, false, false, Vec::new());
        assert!(!unloaded.ready && unloaded.command.is_none());
        assert!(unloaded.problem.unwrap().contains("modprobe"));
        // Nothing to read is never readable.
        assert!(!readable(&[]));
        assert!(!readable(&["/nonexistent/usbmon9".to_string()]));
    }

    /// Reads /sys only; never opens /dev/usbmon*.
    #[test]
    fn status_reads_sysfs_only() {
        let s = Usbmon.status();
        assert_eq!(s.method.as_deref(), Some("usbmon"));
        assert_eq!(s.ready, s.installed == Some(true) && s.rights == Some(true));
        assert!(s.ready || s.problem.is_some());
    }
}
