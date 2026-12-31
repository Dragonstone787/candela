//! `shared_memory` adapters: the game keeps its values in memory it shares with other
//! programs under a name (a named file mapping), always up to date. Most racing
//! simulators do (RaceRoom's `$R3E`, Automobilista 2's `$pcars2$`), and Guild Wars 2
//! through Mumble's `MumbleLink`.
//!
//! The values are read as a datagram's are (`layout`, `magic`, `array`; see
//! `binary.rs`), all `maps` into one document, a state.
//!
//! The memory is opened, copied and closed again for every look, so Candela never
//! keeps it alive after the game: that it is there says the game runs. Nothing of the
//! game itself is opened. What is copied while the game writes can mix two moments,
//! which single numbers hardly show.
//!
//! Outside Windows the memory is a file in `/dev/shm`, where bridges for Wine put it.

use crate::binary::Packet;
use crate::core::AdapterCore;
use candela_core::{EventDesc, GameSource, GameStatus, GameUpdate, SignalDesc, SourceDiagnostics};
use serde_json::{Map, Value};
use std::io::ErrorKind;
use std::time::{Duration, Instant};

/// Poll interval while there is no shared memory.
const IDLE_INTERVAL: Duration = Duration::from_secs(1);

/// Copies at most so many bytes from the start of the shared memory of a name.
pub(crate) type Read = fn(&str, usize) -> std::io::Result<Vec<u8>>;

/// Reads a game's shared memory.
pub(crate) struct MemorySource {
    core: AdapterCore,
    maps: Vec<(String, Packet)>,
    interval: Duration,
    read: Read,
}

impl MemorySource {
    pub(crate) fn new(core: AdapterCore, maps: Vec<(String, Packet)>, interval: Duration) -> Self {
        Self { core, maps, interval, read: system::read }
    }

    /// One that reads what `read` says instead of a game's memory.
    #[cfg(test)]
    pub(crate) fn pretended(core: AdapterCore, maps: Vec<(String, Packet)>, read: Read) -> Self {
        Self { read, ..Self::new(core, maps, Duration::from_millis(50)) }
    }

    /// The document of all the maps, or why there is none.
    fn look(&self) -> Result<Value, String> {
        let mut doc = Map::new();
        let mut why = None;
        for (name, packet) in &self.maps {
            let data = match (self.read)(name, packet.span()) {
                Ok(data) => data,
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    why.get_or_insert(format!("the game has no shared memory called {name} (yet)"));
                    continue;
                }
                Err(e) => {
                    why.get_or_insert(format!("cannot read the shared memory {name}: {e}"));
                    continue;
                }
            };
            if !packet.matches(&data) {
                why.get_or_insert(format!("the shared memory {name} was ignored: it doesn't have the `magic` bytes"));
                continue;
            }
            doc.extend(packet.decode(&data).unwrap_or_default());
        }
        match why {
            // One of several may be there before the others.
            Some(why) if doc.is_empty() => Err(why),
            _ => Ok(Value::Object(doc)),
        }
    }
}

impl GameSource for MemorySource {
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
        if last.running { self.interval } else { self.interval.max(IDLE_INTERVAL) }
    }

    fn poll(&mut self) -> GameUpdate {
        if !self.core.process_ok() {
            let process = self.core.process().unwrap_or_default().to_string();
            self.core.diag.quiet_error(format!("waiting for {process} to run"));
            return self.core.update(false);
        }
        match self.look() {
            Ok(doc) => {
                self.core.diag.clear_error();
                self.core.document(&doc, Instant::now());
                self.core.update(true)
            }
            Err(why) => {
                self.core.diag.quiet_error(why);
                self.core.update(false)
            }
        }
    }

    fn diagnostics(&self) -> SourceDiagnostics {
        self.core.diag.snapshot()
    }
}

#[cfg(windows)]
mod system {
    use crate::sources::rights;
    use std::io::{Error, ErrorKind};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Storage::FileSystem::READ_CONTROL;
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Memory::{
        FILE_MAP_READ, MEM_COMMIT, MEMORY_BASIC_INFORMATION, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// The mapping's handle, closed when dropped.
    struct Mapping(HANDLE);

    impl Drop for Mapping {
        fn drop(&mut self) {
            // SAFETY: a handle this owns, closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Copies up to `most` bytes from the start of the mapping called `name`. With
    /// administrator rights only one that the user's ordinary programs may read too:
    /// the adapter's file is theirs, and what it reads shows in the API.
    pub(super) fn read(name: &str, most: usize) -> std::io::Result<Vec<u8>> {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let check = rights::elevated();
        let access = if check { FILE_MAP_READ | READ_CONTROL } else { FILE_MAP_READ };
        // SAFETY: a NUL-terminated name; the handle is closed by `Mapping`.
        let handle = unsafe { OpenFileMappingW(access, 0, wide.as_ptr()) };
        if handle.is_null() {
            return Err(Error::last_os_error());
        }
        let mapping = Mapping(handle);
        if check && !rights::account_may_read_memory(mapping.0)? {
            return Err(Error::new(ErrorKind::PermissionDenied, "it can only be read with administrator rights, which Candela doesn't use for data sources"));
        }
        // SAFETY: the view is of the whole mapping and read-only. VirtualQuery says how
        // many bytes of it are there; no more are copied, into a buffer of that length,
        // and the view is unmapped once, after the copy. Windows makes the copy, out of
        // this process's own memory: a page that can't be read (of a file on a drive
        // that is gone, say) is an error then, where touching it would end Candela.
        // Another program may write to the memory meanwhile, which nothing here refers to.
        unsafe {
            let view = MapViewOfFile(mapping.0, FILE_MAP_READ, 0, 0, 0);
            if view.Value.is_null() {
                return Err(Error::last_os_error());
            }
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            let result = if VirtualQuery(view.Value, &mut info, std::mem::size_of_val(&info)) == 0 {
                Err(Error::last_os_error())
            } else if info.State != MEM_COMMIT {
                Err(Error::other("nothing is in it"))
            } else {
                let mut out = vec![0u8; info.RegionSize.min(most)];
                let mut copied = 0;
                if ReadProcessMemory(GetCurrentProcess(), view.Value, out.as_mut_ptr().cast(), out.len(), &mut copied) == 0 {
                    Err(Error::last_os_error())
                } else {
                    out.truncate(copied);
                    Ok(out)
                }
            };
            UnmapViewOfFile(view);
            result
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::io::Read;

    pub(super) fn read(name: &str, most: usize) -> std::io::Result<Vec<u8>> {
        let name = name.strip_prefix("Local\\").or_else(|| name.strip_prefix("Global\\")).unwrap_or(name);
        if matches!(name, "." | "..") {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        let mut out = Vec::new();
        crate::files::open_with(&std::path::Path::new("/dev/shm").join(name), true)?.take(most as u64).read_to_end(&mut out)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tests::core;
    use crate::def::{Transport, parse};
    use serde_json::json;
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static MEMORY: RefCell<HashMap<String, Vec<u8>>> = RefCell::default();
    }

    fn pretended(name: &str, most: usize) -> std::io::Result<Vec<u8>> {
        MEMORY.with_borrow(|m| m.get(name).map(|d| d[..d.len().min(most)].to_vec())).ok_or_else(|| ErrorKind::NotFound.into())
    }

    fn put(name: &str, data: &[u8]) {
        MEMORY.with_borrow_mut(|m| m.insert(name.into(), data.to_vec()));
    }

    fn source(def: Value) -> MemorySource {
        let mut full = json!({ "id": "t", "type": "shared_memory" });
        full.as_object_mut().unwrap().extend(def.as_object().unwrap().clone());
        let Transport::SharedMemory { maps, interval } = parse(&full, None).unwrap().transport else { panic!() };
        let mut s = MemorySource::new(core("shared_memory", def), maps, interval);
        s.read = pretended;
        s
    }

    #[test]
    fn values_events_and_the_end() {
        let mut s = source(json!({ "map": "$T", "magic": "03",
            "layout": [{ "name": "health", "offset": 4, "type": "f32le" }, { "name": "far", "offset": 100, "type": "u8" }],
            "events": [{ "name": "hurt", "path": "/health", "on": "decrease" }] }));
        let u = s.poll();
        assert!(!u.status.running && u.signals.is_empty());
        assert_eq!(s.diagnostics().last_error.as_deref(), Some("the game has no shared memory called $T (yet)"));
        assert_eq!(s.poll_interval(&u.status), Duration::from_secs(1));
        let memory = |health: f32| [&[3u8, 0, 0, 0][..], &health.to_le_bytes()].concat();
        put("$T", &memory(1.0));
        let u = s.poll();
        assert!(u.status.running);
        assert_eq!((u.signals, s.poll_interval(&u.status)), (vec![("t.health".to_string(), 1.0)], Duration::from_millis(50)));
        put("$T", &memory(0.25));
        let u = s.poll();
        assert_eq!((u.events[0].name.as_str(), u.events[0].value), ("t.hurt", Some(0.75)));
        put("$T", &[9; 8]);
        assert!(!s.poll().status.running);
        assert!(s.diagnostics().last_error.unwrap().contains("`magic`"));
    }

    #[test]
    fn several_maps_are_one_document() {
        let mut s = source(json!({ "interval_ms": 100, "maps": [
            { "map": "Local\\a", "layout": [{ "name": "me", "offset": 0, "type": "u8" }] },
            { "map": "Local\\a", "array": { "start": 1, "size": 2, "count": 3, "index": { "offset": 0 } }, "layout": [{ "name": "place", "offset": 1, "type": "u8" }] },
            { "map": "b", "layout": [{ "name": "top", "offset": 0, "type": "u8" }] }],
            "divide": [{ "as": "part", "value": "/place", "by": "/top" }],
            "signals": [{ "name": "part", "path": "/part" }] }));
        put("Local\\a", &[2, 0, 11, 0, 12, 0, 5]);
        assert_eq!(s.poll().signals.len(), 2, "the other memory isn't there yet");
        put("b", &[10]);
        let u = s.poll();
        let value = |n: &str| u.signals.iter().find(|(k, _)| k == n).unwrap().1;
        assert_eq!((value("t.me"), value("t.place"), value("t.top"), value("t.part")), (2.0, 5.0, 10.0, 0.5));
        // Nobody is watched: the array has no such element, the rest is still read.
        put("Local\\a", &[255, 0, 11]);
        assert!(s.poll().status.running);
    }

    #[test]
    fn real_shared_memory() {
        let name = format!("candela-memory-test-{}", std::process::id());
        assert_eq!(system::read(&name, 8).unwrap_err().kind(), ErrorKind::NotFound);
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
            use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile};
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // SAFETY: a mapping of 100 bytes that this test makes, writes 3 bytes to and
            // closes again.
            unsafe {
                let mapping = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, 100, wide.as_ptr());
                assert!(!mapping.is_null());
                let view = MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, 0);
                std::ptr::copy_nonoverlapping([1u8, 2, 3].as_ptr(), view.Value.cast(), 3);
                assert_eq!(system::read(&name, 3).unwrap(), [1, 2, 3]);
                assert_eq!(system::read(&name, 1 << 20).unwrap().len(), 4096, "a page, no more");
                UnmapViewOfFile(view);
                CloseHandle(mapping);
            }
        }
        #[cfg(target_os = "linux")]
        {
            let path = std::path::Path::new("/dev/shm").join(&name);
            std::fs::write(&path, [1, 2, 3]).unwrap();
            let read = (system::read(&format!("Local\\{name}"), 2), system::read(&name, 9));
            std::fs::remove_file(&path).unwrap();
            assert_eq!((read.0.unwrap(), read.1.unwrap()), (vec![1, 2], vec![1, 2, 3]));
        }
        assert_eq!(system::read(&name, 8).unwrap_err().kind(), ErrorKind::NotFound, "Candela keeps nothing open");
    }
}
