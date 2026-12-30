//! The service's own threads and memory, for Settings → Expert, Diagnostics
//! (`GET /api/diagnostics/threads`): how much CPU each thread used over a short
//! window. Linux reads `/proc/self/task`; Windows lists the threads of this
//! process and asks `GetThreadTimes`, which counts in steps of the clock tick
//! (about 16 ms), so small numbers need a long window there. Elsewhere the list
//! is empty.

use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

/// One thread at one moment: its name and the CPU time it has used so far.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadTime {
    /// The system's id of the thread.
    pub id: u64,
    pub name: String,
    /// CPU time used since the thread started.
    pub cpu: Duration,
}

/// The threads of one name over a window.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Usage {
    pub name: String,
    /// How many threads have the name.
    pub threads: usize,
    /// Their CPU time over the window, in percent of one core.
    pub cpu_pct: f64,
}

/// What the threads of each name used between two looks `span` apart, the
/// busiest first. A thread that started in between counts from zero; one that
/// ended in between is missing.
pub fn usage(before: &[ThreadTime], after: &[ThreadTime], span: Duration) -> Vec<Usage> {
    let secs = span.as_secs_f64();
    if secs <= 0.0 {
        return Vec::new();
    }
    let start: HashMap<u64, Duration> = before.iter().map(|t| (t.id, t.cpu)).collect();
    let mut names: BTreeMap<&str, (usize, Duration)> = BTreeMap::new();
    for t in after {
        let used = t
            .cpu
            .saturating_sub(start.get(&t.id).copied().unwrap_or_default());
        let entry = names.entry(&t.name).or_default();
        entry.0 += 1;
        entry.1 += used;
    }
    let mut out: Vec<Usage> = names
        .into_iter()
        .map(|(name, (threads, used))| Usage {
            name: name.to_owned(),
            threads,
            cpu_pct: used.as_secs_f64() / secs * 100.0,
        })
        .collect();
    out.sort_by(|a, b| {
        b.cpu_pct
            .total_cmp(&a.cpu_pct)
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// The service's threads now.
#[cfg(target_os = "linux")]
pub fn threads() -> Vec<ThreadTime> {
    let Ok(dir) = std::fs::read_dir("/proc/self/task") else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|entry| {
            let id = entry.file_name().to_str()?.parse().ok()?;
            let path = entry.path();
            let name = std::fs::read_to_string(path.join("comm")).ok()?;
            let cpu = std::fs::read_to_string(path.join("schedstat"))
                .ok()
                .and_then(|s| schedstat_time(&s))
                .or_else(|| {
                    let stat = std::fs::read_to_string(path.join("stat")).ok()?;
                    stat_time(&stat)
                })?;
            Some(ThreadTime {
                id,
                name: name.trim_end().to_owned(),
                cpu,
            })
        })
        .collect()
}

/// The service's memory in use now (resident: what Linux calls RSS), in bytes.
#[cfg(target_os = "linux")]
pub fn memory() -> Option<u64> {
    vm_rss(&std::fs::read_to_string("/proc/self/status").ok()?)
}

/// The first number of `/proc/…/schedstat`: nanoseconds on a CPU.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn schedstat_time(s: &str) -> Option<Duration> {
    s.split_whitespace()
        .next()?
        .parse()
        .ok()
        .map(Duration::from_nanos)
}

/// User and system time from `/proc/…/stat` (fields 14 and 15), for kernels
/// without schedstat. They count clock ticks, 100 a second on Linux.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn stat_time(s: &str) -> Option<Duration> {
    // The name, in parentheses, can hold spaces and parentheses itself: the
    // fields after it start at the state, field 3.
    let mut fields = s.get(s.rfind(')')? + 1..)?.split_whitespace();
    let user: u64 = fields.nth(14 - 3)?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    Some(Duration::from_millis((user + system) * 10))
}

/// `VmRSS` from `/proc/…/status`, in bytes.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn vm_rss(status: &str) -> Option<u64> {
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
    let kb: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kb * 1024)
}

/// The service's threads now.
#[cfg(windows)]
pub fn threads() -> Vec<ThreadTime> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;

    // SAFETY: no arguments to get wrong.
    let pid = unsafe { GetCurrentProcessId() };
    // SAFETY: a snapshot of the system's threads, closed below.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` is a THREADENTRY32 with its size set, as both ask.
    let mut more = unsafe { Thread32First(snapshot, &mut entry) }.is_ok();
    while more {
        if entry.th32OwnerProcessID == pid
            && let Some(t) = thread_time(entry.th32ThreadID)
        {
            out.push(t);
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot, &mut entry) }.is_ok();
    }
    // SAFETY: the snapshot from above, closed once.
    unsafe {
        let _ = CloseHandle(snapshot);
    }
    out
}

/// One thread of this process: its name (its description, which Rust sets from
/// the thread's name) and CPU time.
#[cfg(windows)]
fn thread_time(id: u32) -> Option<ThreadTime> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME, HLOCAL, LocalFree};
    use windows::Win32::System::Threading::{
        GetThreadDescription, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
    };

    // SAFETY: a handle that can only read, closed below.
    let handle = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id) }.ok()?;
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    // SAFETY: four FILETIMEs to write to.
    let times =
        unsafe { GetThreadTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) };
    // SAFETY: the description is a string Windows allocated, freed with LocalFree.
    let name = unsafe { GetThreadDescription(handle) }
        .ok()
        .map(|text| unsafe {
            let name = text.to_string().unwrap_or_default();
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
            name
        })
        .unwrap_or_default();
    // SAFETY: the handle from above, closed once.
    unsafe {
        let _ = CloseHandle(handle);
    }
    times.ok()?;
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some(ThreadTime {
        id: id.into(),
        name: if name.is_empty() {
            "(no name)".to_owned()
        } else {
            name
        },
        // FILETIMEs count 100 ns.
        cpu: Duration::from_nanos((ticks(kernel) + ticks(user)).saturating_mul(100)),
    })
}

/// The service's memory in use now (its working set, which is what Linux calls
/// RSS; Task Manager shows the private part of it), in bytes.
#[cfg(windows)]
pub fn memory() -> Option<u64> {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;

    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: this process's pseudo handle and a structure of the size given.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    ok.as_bool().then_some(counters.WorkingSetSize as u64)
}

/// The service's threads now (not read on this system).
#[cfg(not(any(target_os = "linux", windows)))]
pub fn threads() -> Vec<ThreadTime> {
    Vec::new()
}

/// The service's memory in use now (not read on this system).
#[cfg(not(any(target_os = "linux", windows)))]
pub fn memory() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(id: u64, name: &str, ms: u64) -> ThreadTime {
        ThreadTime {
            id,
            name: name.into(),
            cpu: Duration::from_millis(ms),
        }
    }

    #[test]
    fn usage_adds_up_threads_of_a_name_busiest_first() {
        let before = [
            at(1, "render", 100),
            at(2, "dev", 50),
            at(3, "dev", 70),
            at(4, "gone", 10),
        ];
        let after = [
            at(1, "render", 110),
            at(2, "dev", 70),
            at(3, "dev", 75),
            // Started in between: all of its time is new.
            at(5, "new", 4),
        ];
        let u = usage(&before, &after, Duration::from_secs(2));
        let got: Vec<(&str, usize, f64)> = u
            .iter()
            .map(|u| (u.name.as_str(), u.threads, u.cpu_pct))
            .collect();
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!((got[0].0, got[0].1), ("dev", 2));
        assert!((got[0].2 - 1.25).abs() < 1e-9, "25 ms in 2 s: {got:?}");
        assert_eq!(got[1].0, "render");
        assert!((got[1].2 - 0.5).abs() < 1e-9);
        assert!((got[2].2 - 0.2).abs() < 1e-9);
        // An id used again by a thread with less time doesn't go below zero.
        assert_eq!(
            usage(&[at(9, "x", 50)], &[at(9, "x", 5)], Duration::from_secs(1))[0].cpu_pct,
            0.0
        );
        assert!(usage(&before, &after, Duration::ZERO).is_empty());
    }

    #[test]
    fn proc_files_are_read() {
        assert_eq!(
            schedstat_time("123456789 2000 31\n"),
            Some(Duration::from_nanos(123_456_789))
        );
        assert_eq!(schedstat_time(""), None);
        // A name with spaces and parentheses; user 250 and system 50 ticks.
        let stat = "4242 (dev-(a) b) S 1 1 1 0 -1 4194624 10 0 0 0 250 50 0 0 20 0 30 0 1000 0";
        assert_eq!(stat_time(stat), Some(Duration::from_secs(3)));
        assert_eq!(stat_time("4242 (cut"), None);
        let status = "Name:\tcandela\nVmPeak:\t  900 kB\nVmRSS:\t   63600 kB\nThreads:\t27\n";
        assert_eq!(vm_rss(status), Some(63_600 * 1024));
        assert_eq!(vm_rss("Name:\tx\n"), None);
    }

    #[test]
    #[cfg(any(target_os = "linux", windows))]
    fn this_process_is_listed() {
        // Busy until the list says so: how soon it gets its turn is the computer's business.
        let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = std::sync::Arc::clone(&seen);
        let busy = std::thread::Builder::new()
            .name("busy-test".into())
            .spawn(move || {
                let mut n = 0u64;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    n = std::hint::black_box(n + 1);
                }
            })
            .unwrap();
        let end = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let mine = threads().into_iter().find(|t| t.name == "busy-test");
            if mine.as_ref().is_some_and(|t| t.cpu >= Duration::from_millis(5)) {
                break;
            }
            if std::time::Instant::now() > end {
                seen.store(true, std::sync::atomic::Ordering::Relaxed);
                panic!("not listed with its time: {mine:?}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        seen.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(memory().is_some_and(|m| m > 1 << 20));
        busy.join().unwrap();
    }
}
