//! The records of the fan and pump channels the service drives on USB and the
//! network: [`FILE`] next to the configuration, the third record beside the
//! motherboard's headers (`superio-fans.json`) and the graphics cards' fans
//! (`fans/gpu.rs`). They say what the emergency service rescues after a crash or a
//! freeze; the link says when.
//!
//! - An entry per channel the service took over: how to find and open its device
//!   again, the channel, its rescue ([`Rescue`]), decided when the entry is
//!   written, and how its driver says it can be rescued ([`RescueBy`]), so the
//!   emergency service decides without opening anything. An entry written before
//!   that was recorded counts as "not known": it is left as it is, and stays until
//!   the service takes the channel over again. It is written before the first write to the channel, and removed
//!   once the channel was handed back or got its exit setting; on a device given back
//!   only as a whole (Corsair's hubs, [`Kept::by_stop`]), once the device's stop went
//!   through. A clean end leaves no file. Never with `--demo` (but for the guard's test switch, which records
//!   the demo's virtual devices only).
//! - The file is written as a whole through a temporary one
//!   (`candela_core::files::write`), and removed when it holds no entry. One that
//!   can't be read is left alone: never trusted, never overwritten; then nothing is
//!   recorded until it is gone, and the log says so.

use candela_core::{FanChannel, FanKind, RescueBy};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The records' file name, next to the configuration.
pub const FILE: &str = "fan-records.json";
/// The largest records file read: some thousand channels.
const LIMIT: u64 = 1 << 20;

/// What a channel gets from the emergency service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rescue {
    /// Handed back to the motherboard or the device's own control.
    Hardware,
    /// Full speed within the channel's limits.
    Full,
}

impl Rescue {
    /// The rescue of `ch`, whose setting for "when Candela stops" in force hands it
    /// back or not (`hands_back`; the default where a channel can be handed back):
    /// handed back then, and where the channel only hands back; full speed
    /// everywhere else, whatever quiet speed or "keep" was chosen for a normal quit:
    /// after a crash in the middle of a game a quiet speed is wrong.
    pub fn of(hands_back: bool, ch: &FanChannel) -> Self {
        if ch.only_hands_back || (hands_back && ch.can_hand_back) { Rescue::Hardware } else { Rescue::Full }
    }
}

/// How the device is found again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Place {
    /// A native HID driver's interface: its USB ids, and the path it had.
    Hid { vid: u16, pid: u16, path: String, experimental: bool },
    /// An AIO's lighting and cooling (candela-lcd), by its USB ids.
    Aio { vid: u16, pid: u16, path: String, experimental: bool },
    /// Raw USB or a serial port its driver finds itself (the FLEX fans' cable, the
    /// HYTE hubs): its ids and its place.
    Usb { vid: u16, pid: u16, path: String, experimental: bool },
    /// A cluster on the Lian Li wireless controller.
    Wireless,
    /// A demo device (the guard's test switch only).
    Virtual,
    /// Found another way (an OpenRGB server, the network, a bus): the emergency
    /// service can't open it.
    Other { what: String },
}

impl Place {
    /// Whether its driver is experimental (wireless clusters always are).
    pub fn experimental(&self) -> bool {
        match self {
            Place::Hid { experimental, .. } | Place::Aio { experimental, .. } | Place::Usb { experimental, .. } => {
                *experimental
            }
            Place::Wireless => true,
            Place::Virtual | Place::Other { .. } => false,
        }
    }
}

/// One channel the service took over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The device's id (`DeviceInfo::id`).
    pub device: String,
    pub driver: String,
    pub vendor: String,
    /// Its name, for the log.
    pub name: String,
    pub place: Place,
    pub channel: String,
    pub kind: FanKind,
    pub rescue: Rescue,
    /// How its driver says it can be rescued; "not known" in a file from before.
    #[serde(default)]
    pub rescued_by: RescueBy,
}

impl Entry {
    pub fn key(&self) -> (String, String) {
        (self.device.clone(), self.channel.clone())
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Body {
    #[serde(default)]
    channels: Vec<Entry>,
}

/// The records file.
#[derive(Clone, Debug)]
pub struct RecordFile {
    path: PathBuf,
}

impl RecordFile {
    /// The file next to the configuration at `config`.
    pub fn next_to(config: &Path) -> Self {
        Self { path: config.with_file_name(FILE) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    /// Every entry; none without the file. `Err`: it can't be read (left alone),
    /// is larger than [`LIMIT`], or is a link while links are refused (a process
    /// with administrator rights, `candela_games::files`).
    pub fn load(&self) -> Result<Vec<Entry>, String> {
        let text = match candela_games::files::read_text(&self.path, LIMIT) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("{} can't be read: {e}", self.path.display())),
        };
        serde_json::from_str::<Body>(&text)
            .map(|b| b.channels)
            .map_err(|e| format!("{} can't be read ({e}); it is left as it is, and can be deleted", self.path.display()))
    }

    /// Writes `entries` as the whole file (removes it when there are none).
    pub fn store(&self, entries: &[Entry]) -> Result<(), String> {
        if entries.is_empty() {
            return match candela_core::files::remove(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    Err(format!("can't remove {}: {e}", self.path.display()))
                }
                _ => Ok(()),
            };
        }
        let text = serde_json::to_vec_pretty(&Body { channels: entries.to_vec() }).map_err(|e| e.to_string())?;
        candela_core::files::write(&self.path, &text).map_err(|e| format!("can't write {}: {e}", self.path.display()))
    }
}

/// The service's side of the records: what the file holds, and which of its entries
/// this run took over.
#[derive(Debug, Default)]
pub struct Kept {
    /// `None`: nothing is recorded (a demo, a test).
    file: Option<RecordFile>,
    /// The file's entries as far as known.
    entries: Vec<Entry>,
    /// The file can't be read: nothing is written until it is gone.
    broken: bool,
    /// The keys this run wrote: only those are removed when let go of. (Entries an
    /// earlier run left, of devices that weren't there, stay until a rescue finds them
    /// or this run takes them over.)
    ours: HashSet<(String, String)>,
    /// Record the demo's virtual devices only (the guard's test switch).
    only_virtual: bool,
    /// The service stops: nothing is recorded any more (a round of fan control still
    /// under way reaches no device then).
    closed: bool,
    /// That writing failed was logged.
    said: bool,
}

impl Kept {
    /// The records next to `config`, as the file holds them now (after the start's
    /// rescue). `only_virtual`: a demo with the guard's test switch.
    pub fn open(config: &Path, only_virtual: bool) -> Self {
        let file = RecordFile::next_to(config);
        let (entries, broken) = match file.load() {
            Ok(entries) => (entries, false),
            Err(e) => {
                tracing::warn!("fan records: {e}; Candela's emergency service can't rescue USB fans and pumps meanwhile");
                (Vec::new(), true)
            }
        };
        Self { file: Some(file), entries, broken, only_virtual, ..Default::default() }
    }

    /// Whether channels of a device found at `place` are recorded.
    pub fn records(&self, place: &Place) -> bool {
        self.file.is_some() && (*place == Place::Virtual) == self.only_virtual
    }

    /// Records `entry` (replacing its channel's) before the first write to it: writes
    /// the file only when that changes it.
    pub fn take(&mut self, entry: Entry) {
        if !self.records(&entry.place) || self.broken || self.closed {
            return;
        }
        let key = entry.key();
        self.ours.insert(key.clone());
        if self.entries.contains(&entry) {
            return;
        }
        self.entries.retain(|e| e.key() != key);
        self.entries.push(entry);
        self.save();
    }

    /// Whether this run holds `key` already, with `rescue` and `by` (or records
    /// nothing).
    pub fn holds(&self, key: &(String, String), rescue: Rescue, by: RescueBy) -> bool {
        self.file.is_none()
            || self.broken
            || (self.ours.contains(key)
                && self.entries.iter().any(|e| e.key() == *key && e.rescue == rescue && e.rescued_by == by))
    }

    /// The service stops: see [`Kept::closed`].
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// Whether the channel of `key` goes back only with its whole device, by the device's
    /// stop (`candela_drivers::opening_takes`: Corsair's hubs). Its entry stays until the
    /// device says that stop went through (`WorkerStatus::taken`, `fans_left`).
    pub fn by_stop(&self, key: &(String, String)) -> bool {
        self.entries.iter().any(|e| e.key() == *key && candela_drivers::opening_takes(&e.driver))
    }

    /// The keys this run took over and still holds.
    pub fn ours(&self) -> Vec<(String, String)> {
        let mut keys: Vec<_> = self.ours.iter().cloned().collect();
        keys.sort();
        keys
    }

    /// Removes the entries of `keys` (handed back, or at their exit settings).
    pub fn let_go(&mut self, keys: &[(String, String)]) {
        let before = self.entries.len();
        self.entries.retain(|e| !keys.contains(&e.key()));
        for k in keys {
            self.ours.remove(k);
        }
        if self.entries.len() != before {
            self.save();
        }
    }

    fn save(&mut self) {
        let Some(file) = &self.file else {
            return;
        };
        // (Not over one that became unreadable meanwhile.)
        if file.load().is_err() {
            if !self.said {
                tracing::warn!("fan records: {} can't be read: left as it is, nothing recorded", file.path().display());
                self.said = true;
            }
            self.broken = true;
            return;
        }
        match file.store(&self.entries) {
            Ok(()) => self.said = false,
            Err(e) if !self.said => {
                tracing::warn!("fan records: {e}; Candela's emergency service may not rescue these fans and pumps");
                self.said = true;
            }
            Err(e) => tracing::debug!("fan records: {e}"),
        }
    }

    /// The entries as the service knows them (for tests and the log).
    #[cfg(test)]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fans::{FanConfig, FanMode, OnExit};

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("candela-fan-records-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    pub(crate) fn entry(device: &str, channel: &str, rescue: Rescue) -> Entry {
        Entry {
            device: device.into(),
            driver: "corsair_lighting_node".into(),
            vendor: "Corsair".into(),
            name: "Commander Pro".into(),
            place: Place::Hid { vid: 0x1b1c, pid: 0x0c10, path: "/dev/hidraw9".into(), experimental: false },
            channel: channel.into(),
            kind: FanKind::Fan,
            rescue,
            rescued_by: RescueBy::OneSet,
        }
    }

    #[test]
    fn the_rescue_for_each_kind_of_channel_and_exit_setting() {
        let fan = FanChannel::fan("port1", "Port 1", 1);
        let pump = FanChannel::pump("pump", "Pump", 50.0);
        let kept = FanChannel::fan("port1", "Port 1", 1).without_hand_back();
        let only = FanChannel::fan("port1", "Port 1", 1).always_handed_back();
        let with = |on_exit: Option<OnExit>| FanConfig { mode: FanMode::Fixed, on_exit, exit_duty: Some(30.0), ..Default::default() };
        // As fan control decides it: by the exit setting in force.
        let rescue = |saved: FanConfig, ch: &FanChannel| Rescue::of(saved.effective(ch).on_exit == OnExit::Hardware, ch);
        // Defaults: a fan goes back to the motherboard, a pump to a speed.
        assert_eq!(rescue(with(None), &fan), Rescue::Hardware);
        assert_eq!(rescue(with(None), &pump), Rescue::Full);
        assert_eq!(rescue(with(Some(OnExit::Hardware)), &fan), Rescue::Hardware);
        assert_eq!(rescue(with(Some(OnExit::Hardware)), &pump), Rescue::Hardware);
        // A quiet exit speed or "keep" is wrong after a crash: full speed.
        assert_eq!(rescue(with(Some(OnExit::Duty)), &fan), Rescue::Full);
        assert_eq!(rescue(with(Some(OnExit::Keep)), &fan), Rescue::Full);
        assert_eq!(rescue(with(Some(OnExit::Keep)), &pump), Rescue::Full);
        // Nothing takes it over: full speed, whatever the setting says.
        assert_eq!(rescue(with(Some(OnExit::Hardware)), &kept), Rescue::Full);
        assert_eq!(rescue(with(None), &kept), Rescue::Full);
        // It only hands back: that, whatever the setting says.
        assert_eq!(rescue(with(Some(OnExit::Duty)), &only), Rescue::Hardware);
        assert_eq!(rescue(with(Some(OnExit::Keep)), &only), Rescue::Hardware);
    }

    #[test]
    fn entries_are_written_when_taken_and_removed_when_let_go_of() {
        let d = dir("take");
        let config = d.join("config.json");
        let file = RecordFile::next_to(&config);
        let mut kept = Kept::open(&config, false);
        assert!(!file.exists(), "nothing taken: no file");
        kept.take(entry("hub", "port1", Rescue::Hardware));
        assert_eq!(file.load().unwrap(), [entry("hub", "port1", Rescue::Hardware)], "on disk at once");
        kept.take(entry("hub", "port2", Rescue::Full));
        // The same again: unchanged; another rescue: replaced.
        kept.take(entry("hub", "port1", Rescue::Hardware));
        kept.take(entry("hub", "port2", Rescue::Hardware));
        assert_eq!(file.load().unwrap(), [entry("hub", "port1", Rescue::Hardware), entry("hub", "port2", Rescue::Hardware)]);
        kept.let_go(&[("hub".into(), "port1".into())]);
        assert_eq!(file.load().unwrap(), [entry("hub", "port2", Rescue::Hardware)]);
        kept.let_go(&kept.ours());
        assert!(!file.exists(), "a clean end leaves no file");
        let _ = std::fs::remove_dir_all(d);
    }

    /// What an earlier run left of a device that wasn't there stays until this run
    /// takes the channel over.
    #[test]
    fn an_earlier_runs_entry_stays_until_taken_over() {
        let d = dir("earlier");
        let config = d.join("config.json");
        let file = RecordFile::next_to(&config);
        file.store(&[entry("gone", "port1", Rescue::Full)]).unwrap();
        let mut kept = Kept::open(&config, false);
        kept.take(entry("hub", "port1", Rescue::Hardware));
        kept.let_go(&kept.ours());
        assert_eq!(file.load().unwrap(), [entry("gone", "port1", Rescue::Full)]);
        kept.take(entry("gone", "port1", Rescue::Hardware));
        kept.let_go(&kept.ours());
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(d);
    }

    /// A file from before the entries said how a channel can be rescued: read as "not
    /// known" (the emergency service leaves those alone); written again with it.
    #[test]
    fn an_entry_from_before_counts_as_not_known() {
        let d = dir("before");
        let config = d.join("config.json");
        let file = RecordFile::next_to(&config);
        std::fs::write(
            file.path(),
            r#"{"channels": [{"device": "hub", "driver": "corsair_lighting_node", "vendor": "Corsair",
                "name": "Commander Pro", "place": {"by": "hid", "vid": 6940, "pid": 3088,
                "path": "/dev/hidraw9", "experimental": false}, "channel": "port1", "kind": "fan",
                "rescue": "full"}]}"#,
        )
        .unwrap();
        let old = file.load().unwrap();
        assert_eq!(old, [Entry { rescued_by: RescueBy::NotKnown, ..entry("hub", "port1", Rescue::Full) }]);
        // Taken over again, its entry gets the driver's word.
        let mut kept = Kept::open(&config, false);
        assert!(!kept.holds(&old[0].key(), Rescue::Full, RescueBy::OneSet));
        kept.take(entry("hub", "port1", Rescue::Full));
        assert_eq!(file.load().unwrap(), [entry("hub", "port1", Rescue::Full)]);
        assert!(std::fs::read_to_string(file.path()).unwrap().contains(r#""rescued_by": "one_set""#));
        assert!(kept.holds(&old[0].key(), Rescue::Full, RescueBy::OneSet));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_broken_file_is_left_alone() {
        let d = dir("broken");
        let config = d.join("config.json");
        let file = RecordFile::next_to(&config);
        std::fs::write(file.path(), "{ not json").unwrap();
        assert!(file.load().is_err());
        let mut kept = Kept::open(&config, false);
        kept.take(entry("hub", "port1", Rescue::Full));
        kept.let_go(&[("hub".into(), "port1".into())]);
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), "{ not json", "neither trusted nor overwritten");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn nothing_is_recorded_without_a_file_or_for_the_wrong_kind_of_run() {
        let mut none = Kept::default();
        none.take(entry("hub", "port1", Rescue::Full));
        assert!(none.entries().is_empty(), "a demo, a test");
        let d = dir("kinds");
        let config = d.join("config.json");
        let mut demo = Kept::open(&config, true);
        demo.take(entry("hub", "port1", Rescue::Full));
        assert!(!RecordFile::next_to(&config).exists(), "a demo records its virtual devices only");
        let mut virtual_hub = entry("virtual:hub", "port1", Rescue::Full);
        virtual_hub.place = Place::Virtual;
        demo.take(virtual_hub.clone());
        assert_eq!(RecordFile::next_to(&config).load().unwrap(), [virtual_hub.clone()]);
        let other = dir("kinds-real");
        let mut real = Kept::open(&other.join("config.json"), false);
        real.take(virtual_hub);
        assert!(real.entries().is_empty(), "a real run never records a virtual device");
        assert!(!RecordFile::next_to(&other.join("config.json")).exists());
        let _ = std::fs::remove_dir_all(d);
        let _ = std::fs::remove_dir_all(other);
    }
}
