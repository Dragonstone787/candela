//! RivaTuner Statistics Server's shared memory (`RTSSSharedMemoryV2`), read only.
//!
//! While RTSS runs it keeps, for every app it measures, the frame count over its
//! last measuring period (about a second) and the time of the last frame. The
//! layout below follows RTSS's SDK header (`RTSSSharedMemory.h`, version 2): the
//! header gives the size, offset and number of the app entries, so newer RTSS
//! versions with longer entries still read the same.
//!
//! Header (all `u32`, little-endian):
//!
//! | offset | field |
//! |---|---|
//! | 0 | signature: `'RTSS'` (bytes `SSTR`) while valid, `0xDEAD` once RTSS lets go |
//! | 4 | version, `major << 16 \| minor`; 2.x here |
//! | 8 | size of one app entry |
//! | 12 | offset of the first app entry |
//! | 16 | number of app entries |
//!
//! App entry:
//!
//! | offset | field |
//! |---|---|
//! | 0 | process id (0: free entry) |
//! | 4 | executable path, `char[260]` |
//! | 264 | flags (the graphics APIs it uses) |
//! | 268, 272 | start and end of the measuring period (ms) |
//! | 276 | frames in that period |
//! | 280 | time of the last frame (µs) |
//!
//! The frame rate is `1000 * frames / (end - start)`, as the SDK says.

use crate::fps::FrameStats;
use std::time::{Duration, Instant};

/// The shared memory's name.
pub const SHARED_MEMORY_NAME: &str = "RTSSSharedMemoryV2";
/// `'RTSS'` as a C multi-character constant.
const SIGNATURE: u32 = 0x5254_5353;
const SIGNATURE_DEAD: u32 = 0xDEAD;
const HEADER_LEN: usize = 20;
const PATH_LEN: usize = 260;
/// The part of an app entry read here.
const ENTRY_LEN: usize = 284;
/// Sanity limits for what the header says.
const MAX_ENTRIES: usize = 4096;
const MAX_ENTRY_SIZE: usize = 1 << 20;
/// An entry RTSS hasn't updated for this long belongs to an app that stopped
/// presenting (minimised, or gone).
pub const STALE: Duration = Duration::from_millis(2500);

/// Something that holds the shared memory's bytes.
pub trait Memory {
    /// Copies `out.len()` bytes from `offset`; `false` if they are not all there.
    fn read(&self, offset: usize, out: &mut [u8]) -> bool;
}

impl Memory for [u8] {
    fn read(&self, offset: usize, out: &mut [u8]) -> bool {
        match offset
            .checked_add(out.len())
            .and_then(|end| self.get(offset..end))
        {
            Some(src) => {
                out.copy_from_slice(src);
                true
            }
            None => false,
        }
    }
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    let mut b = [0u8; 4];
    b.copy_from_slice(&bytes[offset..offset + 4]);
    u32::from_le_bytes(b)
}

/// Why the shared memory can't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Not initialised, or RTSS has let it go.
    NotRunning,
    /// A layout this code doesn't know.
    Unknown(String),
}

/// Where the app entries are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Table {
    pub version: u32,
    entry_size: usize,
    offset: usize,
    count: usize,
}

/// Reads and checks the header.
pub fn table(mem: &(impl Memory + ?Sized)) -> Result<Table, Problem> {
    let mut h = [0u8; HEADER_LEN];
    if !mem.read(0, &mut h) {
        return Err(Problem::Unknown("shorter than its header".into()));
    }
    match u32_at(&h, 0) {
        SIGNATURE => {}
        SIGNATURE_DEAD | 0 => return Err(Problem::NotRunning),
        other => return Err(Problem::Unknown(format!("signature {other:#010x}"))),
    }
    let version = u32_at(&h, 4);
    if version >> 16 != 2 {
        return Err(Problem::Unknown(format!(
            "version {}.{}",
            version >> 16,
            version & 0xFFFF
        )));
    }
    let (entry_size, offset, count) = (
        u32_at(&h, 8) as usize,
        u32_at(&h, 12) as usize,
        u32_at(&h, 16) as usize,
    );
    if !(ENTRY_LEN..=MAX_ENTRY_SIZE).contains(&entry_size)
        || offset < HEADER_LEN
        || count > MAX_ENTRIES
    {
        return Err(Problem::Unknown(format!(
            "app entries of {entry_size} bytes at {offset}, {count} of them"
        )));
    }
    Ok(Table {
        version,
        entry_size,
        offset,
        count,
    })
}

/// One app RTSS measures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub pid: u32,
    /// Its executable's path, as RTSS stores it.
    pub path: String,
    pub flags: u32,
    /// The measuring period, in milliseconds.
    pub time0: u32,
    pub time1: u32,
    /// Frames presented in it.
    pub frames: u32,
    /// The last frame's time, in microseconds.
    pub frame_time_us: u32,
}

impl App {
    /// The frame rate over the last measuring period.
    pub fn fps(&self) -> Option<f64> {
        let period = self.time1.wrapping_sub(self.time0);
        (self.time0 != 0 && self.frames > 0 && period > 0 && period < 60_000)
            .then(|| 1000.0 * f64::from(self.frames) / f64::from(period))
    }

    /// The frame rate, and the last frame's time (or the average one when RTSS
    /// didn't give it).
    pub fn stats(&self) -> Option<FrameStats> {
        let mut s = FrameStats::from_fps(self.fps()?)?;
        if self.frame_time_us > 0 {
            s.frame_time_ms = self.frame_time_us as f32 / 1000.0;
        }
        Some(s)
    }

    /// The executable's file name (`cs2.exe`).
    pub fn file_name(&self) -> &str {
        self.path.rsplit(['\\', '/']).next().unwrap_or(&self.path)
    }
}

fn entry(mem: &(impl Memory + ?Sized), t: &Table, index: usize) -> Option<App> {
    let at = t.offset.checked_add(index.checked_mul(t.entry_size)?)?;
    let mut pid = [0u8; 4];
    if !mem.read(at, &mut pid) || u32::from_le_bytes(pid) == 0 {
        return None;
    }
    let mut e = [0u8; ENTRY_LEN];
    if !mem.read(at, &mut e) {
        return None;
    }
    let path = &e[4..4 + PATH_LEN];
    let len = path.iter().position(|&b| b == 0).unwrap_or(PATH_LEN);
    Some(App {
        pid: u32_at(&e, 0),
        path: String::from_utf8_lossy(&path[..len]).into_owned(),
        flags: u32_at(&e, 264),
        time0: u32_at(&e, 268),
        time1: u32_at(&e, 272),
        frames: u32_at(&e, 276),
        frame_time_us: u32_at(&e, 280),
    })
}

/// Every app in the table.
pub fn apps(mem: &(impl Memory + ?Sized), t: &Table) -> Vec<App> {
    (0..t.count).filter_map(|i| entry(mem, t, i)).collect()
}

/// The entry of process `pid`.
pub fn find(mem: &(impl Memory + ?Sized), t: &Table, pid: u32) -> Option<App> {
    if pid == 0 {
        return None;
    }
    (0..t.count).find_map(|i| entry(mem, t, i).filter(|a| a.pid == pid))
}

/// Notices when RTSS stops updating the entry of the app in front (it stopped
/// presenting), by when its numbers last changed.
#[derive(Debug, Default)]
pub struct Freshness {
    last: Option<(u32, u32, u32, Instant)>,
}

impl Freshness {
    /// Whether `app`'s numbers changed within [`STALE`] of `now`.
    pub fn fresh(&mut self, app: &App, now: Instant) -> bool {
        match self.last {
            Some((pid, time1, frames, since))
                if pid == app.pid && time1 == app.time1 && frames == app.frames =>
            {
                now.saturating_duration_since(since) <= STALE
            }
            _ => {
                self.last = Some((app.pid, app.time1, app.frames, now));
                true
            }
        }
    }
}

#[cfg(windows)]
pub use imp::{Mapping, Reader};

#[cfg(windows)]
mod imp {
    use super::{Memory, Problem, SHARED_MEMORY_NAME, Table, table};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE};
    use windows::Win32::System::Memory::{
        FILE_MAP_READ, MEM_COMMIT, MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS,
        MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery,
    };
    use windows::core::HSTRING;

    /// How often opening it is tried again while RTSS isn't running.
    const RETRY: Duration = Duration::from_secs(2);

    /// The mapped shared memory.
    pub struct Mapping {
        handle: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
        len: usize,
    }

    // SAFETY: a section handle and a mapped view may be used and closed from any
    // thread.
    unsafe impl Send for Mapping {}

    impl Mapping {
        /// Opens it; `Err(true)` when it exists but Windows refuses it to Candela
        /// (RTSS runs with rights Candela lacks), `Err(false)` when it isn't there.
        fn open() -> Result<Self, bool> {
            // SAFETY: plain Win32 calls; the view and handle are closed by `Drop`
            // (or right here when mapping fails), and VirtualQuery only reads the
            // view's size.
            unsafe {
                let handle =
                    OpenFileMappingW(FILE_MAP_READ.0, false, &HSTRING::from(SHARED_MEMORY_NAME))
                        .map_err(|e| e.code() == E_ACCESSDENIED)?;
                let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
                if view.Value.is_null() {
                    let _ = CloseHandle(handle);
                    return Err(false);
                }
                let mut info = MEMORY_BASIC_INFORMATION::default();
                let got = VirtualQuery(
                    Some(view.Value.cast_const()),
                    &mut info,
                    size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                // Only committed memory is there to read: a section made with
                // SEC_RESERVE has a size but no pages behind it.
                let len = if got == 0 || info.State != MEM_COMMIT { 0 } else { info.RegionSize };
                Ok(Self { handle, view, len })
            }
        }
    }

    impl Memory for Mapping {
        fn read(&self, offset: usize, out: &mut [u8]) -> bool {
            if offset
                .checked_add(out.len())
                .is_none_or(|end| end > self.len)
            {
                return false;
            }
            // SAFETY: the range lies inside the mapped view (checked above). RTSS
            // may be writing it meanwhile, as with its own SDK sample; a torn value
            // is at worst a wrong number for one update.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    (self.view.Value as *const u8).add(offset),
                    out.as_mut_ptr(),
                    out.len(),
                );
            }
            true
        }
    }

    impl Drop for Mapping {
        fn drop(&mut self) {
            // SAFETY: the view and handle were opened by `open` and are closed once.
            unsafe {
                let _ = UnmapViewOfFile(self.view);
                let _ = CloseHandle(self.handle);
            }
        }
    }

    /// Opens the shared memory while RTSS runs and lets go of it when RTSS does.
    #[derive(Default)]
    pub struct Reader {
        map: Option<Mapping>,
        next_try: Option<Instant>,
        denied: bool,
    }

    impl Reader {
        pub fn new() -> Self {
            Self::default()
        }

        /// RTSS runs, but Windows refused its shared memory to Candela at the
        /// last try.
        pub fn denied(&self) -> bool {
            self.denied
        }

        /// The shared memory and its table, when RTSS runs.
        pub fn memory(&mut self) -> Option<(&Mapping, Table)> {
            let now = Instant::now();
            if self.map.is_none() && self.next_try.is_none_or(|t| now >= t) {
                let opened = Mapping::open();
                self.denied = opened.as_ref().is_err_and(|denied| *denied);
                self.map = opened.ok();
                self.next_try = Some(now + RETRY);
            }
            let t = match table(self.map.as_ref()?) {
                Ok(t) => t,
                Err(e) => {
                    if let Problem::Unknown(what) = &e {
                        tracing::debug!(
                            "RivaTuner Statistics Server's shared memory: unknown layout ({what})"
                        );
                    }
                    // RTSS let go of it (or it is no RTSS we know): open it again later.
                    self.map = None;
                    return None;
                }
            };
            self.map.as_ref().map(|m| (m, t))
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Shared memory as RTSS 7.3 lays it out: entries of 6 KB after eight OSD
    /// slots, most of them free.
    pub(crate) fn memory(apps: &[(u32, &str, u32, u32, u32, u32)]) -> Vec<u8> {
        let (entry_size, offset, count) = (6 * 1024usize, 8 * 4608 + 64, 8usize);
        let mut m = vec![0u8; offset + entry_size * count];
        let put =
            |m: &mut Vec<u8>, at: usize, v: u32| m[at..at + 4].copy_from_slice(&v.to_le_bytes());
        m[0..4].copy_from_slice(b"SSTR");
        put(&mut m, 4, 0x0002_0016);
        put(&mut m, 8, entry_size as u32);
        put(&mut m, 12, offset as u32);
        put(&mut m, 16, count as u32);
        // Every other entry is free, so the search has to skip some.
        for (i, &(pid, path, time0, time1, frames, frame_time)) in apps.iter().enumerate() {
            let at = offset + entry_size * (2 * i + 1);
            put(&mut m, at, pid);
            m[at + 4..at + 4 + path.len()].copy_from_slice(path.as_bytes());
            put(&mut m, at + 264, 0x0100_0000);
            put(&mut m, at + 268, time0);
            put(&mut m, at + 272, time1);
            put(&mut m, at + 276, frames);
            put(&mut m, at + 280, frame_time);
        }
        m
    }

    fn two_games() -> Vec<u8> {
        memory(&[
            (
                4242,
                r"C:\Games\Counter-Strike 2\game\bin\win64\cs2.exe",
                1_000_000,
                1_001_000,
                287,
                3470,
            ),
            (777, "D:/Steam/eldenring.exe", 5000, 5500, 30, 0),
        ])
    }

    #[test]
    fn reads_the_table_and_the_apps() {
        let m = two_games();
        let t = table(&m[..]).unwrap();
        assert_eq!(t.version >> 16, 2);
        let apps = apps(&m[..], &t);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].pid, 4242);
        assert_eq!(apps[0].file_name(), "cs2.exe");
        assert_eq!(apps[0].flags, 0x0100_0000);
        assert_eq!(apps[1].file_name(), "eldenring.exe");
    }

    #[test]
    fn frame_rate_and_frame_time_of_an_app() {
        let m = two_games();
        let t = table(&m[..]).unwrap();
        let cs2 = find(&m[..], &t, 4242).unwrap();
        assert_eq!(cs2.fps(), Some(287.0));
        let s = cs2.stats().unwrap();
        assert_eq!((s.fps, s.frame_time_ms), (287.0, 3.47));
        // Without a last frame time, the average one.
        let elden = find(&m[..], &t, 777).unwrap();
        let s = elden.stats().unwrap();
        assert_eq!(s.fps, 60.0);
        assert!((s.frame_time_ms - 16.667).abs() < 0.01);
        assert_eq!(find(&m[..], &t, 1), None);
        assert_eq!(find(&m[..], &t, 0), None, "free entries are never found");
    }

    #[test]
    fn no_rate_without_a_measuring_period() {
        let m = memory(&[
            (1, "a.exe", 0, 1000, 60, 0),
            (2, "b.exe", 2000, 2000, 60, 0),
            (3, "c.exe", 100, 1100, 0, 0),
        ]);
        let t = table(&m[..]).unwrap();
        for pid in [1, 2, 3] {
            assert_eq!(find(&m[..], &t, pid).unwrap().stats(), None, "pid {pid}");
        }
        // The millisecond counter wrapping around between the two times.
        let m = memory(&[(4, "d.exe", u32::MAX - 499, 500, 100, 0)]);
        let t = table(&m[..]).unwrap();
        assert_eq!(find(&m[..], &t, 4).unwrap().fps(), Some(100.0));
    }

    #[test]
    fn headers_that_are_not_valid_rtss_memory() {
        let mut m = two_games();
        m[0..4].copy_from_slice(&0xDEADu32.to_le_bytes());
        assert_eq!(table(&m[..]), Err(Problem::NotRunning));
        m[0..4].copy_from_slice(&[0; 4]);
        assert_eq!(table(&m[..]), Err(Problem::NotRunning));
        m[0..4].copy_from_slice(b"XXXX");
        assert!(matches!(table(&m[..]), Err(Problem::Unknown(_))));
        let mut v1 = two_games();
        v1[4..8].copy_from_slice(&0x0001_0003u32.to_le_bytes());
        assert!(matches!(table(&v1[..]), Err(Problem::Unknown(e)) if e.contains("1.3")));
        let mut small = two_games();
        small[8..12].copy_from_slice(&100u32.to_le_bytes());
        assert!(matches!(table(&small[..]), Err(Problem::Unknown(_))));
        assert!(matches!(table(&[0u8; 8][..]), Err(Problem::Unknown(_))));
    }

    #[test]
    fn a_cut_off_memory_never_reads_past_its_end() {
        let m = two_games();
        let t = table(&m[..]).unwrap();
        // Only the first used entry fits.
        let cut = &m[..m.len() - 6 * 1024 * 5];
        let apps = apps(cut, &t);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].pid, 4242);
        assert_eq!(find(cut, &t, 777), None);
    }

    #[test]
    fn an_entry_rtss_stopped_updating_goes_stale() {
        let m = two_games();
        let t = table(&m[..]).unwrap();
        let app = find(&m[..], &t, 4242).unwrap();
        let mut f = Freshness::default();
        let t0 = Instant::now();
        assert!(f.fresh(&app, t0));
        assert!(f.fresh(&app, t0 + Duration::from_secs(2)));
        assert!(!f.fresh(&app, t0 + Duration::from_secs(3)));
        // New numbers: fresh again.
        let mut next = app.clone();
        next.time1 += 1000;
        next.frames = 290;
        assert!(f.fresh(&next, t0 + Duration::from_secs(4)));
        // Another app is judged on its own.
        let mut other = app;
        other.pid = 9;
        assert!(f.fresh(&other, t0 + Duration::from_secs(4)));
    }
}
