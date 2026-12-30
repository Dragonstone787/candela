//! What kind of thing a Steam app is (a game, an application such as Wallpaper
//! Engine, a tool, a demo), from the list Steam keeps on this PC of the apps it
//! knows: `appcache/appinfo.vdf`, which Steam's newer versions split into 256
//! files, `appcache/appinfo/appinfo_XX.vdf`.
//!
//! The layouts are those the README of SteamDatabase's SteamAppInfo documents:
//! - versions 39 to 41, one file: a header, then for each app its id, the size of
//!   its entry, some fixed fields and its details as binary key-values, of which
//!   only `appinfo` › `common` › `type` is read. Version 41 names keys by their
//!   place in a table of strings at the end of the file;
//! - version 42, 256 files: an index names each app's type as a number.
//!
//! Steam writes these files, but nothing in them is trusted: every size is
//! checked against the file and a limit, and anything unexpected (another
//! version, a wrong size) means that the kind isn't known, never a guess.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// Largest file read (many hundreds of owned apps make some tens of MB).
const MAX_FILE: u64 = 512 << 20;
/// Largest entry of one app read.
const MAX_ENTRY: u32 = 8 << 20;
/// Most apps in one file.
const MAX_APPS: usize = 1_000_000;
/// Largest table of strings (version 41) and index (version 42) read.
const MAX_TABLE: u64 = 32 << 20;
/// How deep key-values may be nested.
const MAX_DEPTH: usize = 64;
/// How many files version 42 has.
const SHARDS: u32 = 256;

const V39: u32 = 0x0756_4427;
const V40: u32 = 0x0756_4428;
const V41: u32 = 0x0756_4429;
const V42: u32 = 0x0756_442A;

/// Steam's own word for each kind that is no game (lowercase), and its number in
/// version 42's index. Demos, betas and what isn't known count as games.
const NO_GAMES: &[(&str, u32)] = &[
    ("application", 0x2),
    ("tool", 0x4),
    ("driver", 0x80),
    ("config", 0x100),
    ("video", 0x800),
    ("music", 0x2000),
    ("series", 0x4000),
];

/// What was read of one file, kept while the file stays the same.
struct Kept {
    path: PathBuf,
    changed: Option<SystemTime>,
    len: u64,
    asked: BTreeSet<u32>,
    found: BTreeMap<u32, bool>,
}

/// The files read last (one or two Steam installs, with up to 256 files each).
static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
/// Most files kept.
const MAX_KEPT: usize = 600;

/// Which of `apps` are games, as the Steam install at `root` says: true for a
/// game, false for a program that is none. Apps whose kind can't be read are left
/// out.
pub(crate) fn games(root: &Path, apps: &BTreeSet<u32>) -> BTreeMap<u32, bool> {
    let cache = root.join("appcache");
    let mut out = cached(&cache.join("appinfo.vdf"), apps, read_single);
    // The split files, for what the one file didn't say.
    let mut shards: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for app in apps.iter().filter(|a| !out.contains_key(a)) {
        shards.entry(shard_of(*app)).or_default().insert(*app);
    }
    for (shard, apps) in shards {
        let path = cache.join("appinfo").join(format!("appinfo_{shard:02x}.vdf"));
        // The documentation writes the number in hex without saying in which case.
        let path = if path.is_file() { path } else { path.with_file_name(format!("appinfo_{shard:02X}.vdf")) };
        out.extend(cached(&path, &apps, |f, len, apps| read_shard(f, len, shard, apps)));
    }
    out
}

/// What `read` finds of `apps` in the file at `path`; nothing when it is missing
/// or too large, and the last answer when the file is still the same.
fn cached(
    path: &Path,
    apps: &BTreeSet<u32>,
    read: impl Fn(&mut BufReader<File>, u64, &BTreeSet<u32>) -> Option<BTreeMap<u32, bool>>,
) -> BTreeMap<u32, bool> {
    let Ok(file) = File::open(path) else { return BTreeMap::new() };
    let Ok(meta) = file.metadata() else { return BTreeMap::new() };
    if !meta.is_file() || meta.len() > MAX_FILE {
        return BTreeMap::new();
    }
    let (changed, len) = (meta.modified().ok(), meta.len());
    let pick = |found: &BTreeMap<u32, bool>| found.iter().filter(|(a, _)| apps.contains(a)).map(|(a, g)| (*a, *g)).collect();
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = kept.iter().find(|k| k.path == path)
        && changed.is_some()
        && k.changed == changed
        && k.len == len
        && apps.is_subset(&k.asked)
    {
        return pick(&k.found);
    }
    let found = read(&mut BufReader::new(file), len, apps).unwrap_or_else(|| {
        tracing::debug!("{} can't be read as Steam's list of apps", path.display());
        BTreeMap::new()
    });
    kept.retain(|k| k.path != path);
    if kept.len() >= MAX_KEPT {
        kept.remove(0);
    }
    let out = pick(&found);
    kept.push(Kept { path: path.to_path_buf(), changed, len, asked: apps.clone(), found });
    out
}

fn u32_of(r: &mut impl Read) -> Option<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).ok()?;
    Some(u32::from_le_bytes(b))
}

/// `len` bytes, which the caller has checked against the file.
fn bytes_of(r: &mut impl Read, len: usize) -> Option<Vec<u8>> {
    let mut b = vec![0u8; len];
    r.read_exact(&mut b).ok()?;
    Some(b)
}

/* ─── Versions 39 to 41: one file ─── */

/// Which of `apps` are games, from the one file of `len` bytes. None for another
/// version or a file that isn't whole.
fn read_single<R: Read + Seek>(r: &mut BufReader<R>, len: u64, apps: &BTreeSet<u32>) -> Option<BTreeMap<u32, bool>> {
    let magic = u32_of(r)?;
    let _universe = u32_of(r)?;
    // Where the apps start and end, and how many fixed bytes an entry begins with.
    let (mut at, end, fixed, keys) = match magic {
        V39 => (8u64, len, 40usize, Keys::Plain),
        V40 => (8, len, 60, Keys::Plain),
        V41 => {
            let mut b = [0u8; 8];
            r.read_exact(&mut b).ok()?;
            let table = u64::try_from(i64::from_le_bytes(b)).ok()?;
            if table < 16 || table > len || len - table > MAX_TABLE {
                return None;
            }
            r.seek(SeekFrom::Start(table)).ok()?;
            let data = bytes_of(r, usize::try_from(len - table).ok()?)?;
            let keys = Keys::of_table(&data)?;
            r.seek(SeekFrom::Start(16)).ok()?;
            (16, table, 60, keys)
        }
        _ => return None,
    };
    let mut out = BTreeMap::new();
    for _ in 0..MAX_APPS {
        if end - at < 4 {
            return None;
        }
        let app = u32_of(r)?;
        // The last entry is an app id of 0.
        if app == 0 {
            return Some(out);
        }
        if end - at < 8 {
            return None;
        }
        let size = u32_of(r)?;
        at += 8;
        if u64::from(size) > end - at {
            return None;
        }
        at += u64::from(size);
        if apps.contains(&app) && size <= MAX_ENTRY {
            let entry = bytes_of(r, size as usize)?;
            if let Some(kind) = entry.get(fixed..).and_then(|kv| kind_of(kv, &keys)) {
                out.insert(app, is_game(&kind));
            }
            if out.len() == apps.len() {
                return Some(out);
            }
        } else {
            r.seek_relative(i64::from(size)).ok()?;
        }
    }
    None
}

/// Whether an app of this kind (Steam's word) is a game.
fn is_game(kind: &str) -> bool {
    let kind = kind.trim();
    !NO_GAMES.iter().any(|(k, _)| k.eq_ignore_ascii_case(kind))
}

/// How the keys of the key-values are written.
enum Keys {
    /// As text.
    Plain,
    /// As the place of their text in the table of strings: how many there are, and
    /// the places of the three keys that are read.
    Table { count: u32, appinfo: BTreeSet<u32>, common: BTreeSet<u32>, kind: BTreeSet<u32> },
}

/// A key that matters here.
#[derive(Clone, Copy, PartialEq)]
enum Key {
    AppInfo,
    Common,
    Type,
    Other,
}

impl Keys {
    /// The table of strings: how many, then each with a 0 at its end. None unless
    /// it holds as many as it says.
    fn of_table(data: &[u8]) -> Option<Self> {
        let count = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
        let (mut appinfo, mut common, mut kind) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let mut rest = &data[4..];
        for i in 0..count {
            let end = rest.iter().position(|b| *b == 0)?;
            match named(&rest[..end]) {
                Key::AppInfo => appinfo.insert(i),
                Key::Common => common.insert(i),
                Key::Type => kind.insert(i),
                Key::Other => false,
            };
            rest = &rest[end + 1..];
        }
        Some(Self::Table { count, appinfo, common, kind })
    }

    /// Takes a key from the front of `kv`.
    fn take(&self, kv: &mut &[u8]) -> Option<Key> {
        match self {
            Self::Plain => Some(named(text(kv)?)),
            Self::Table { count, appinfo, common, kind } => {
                let i = u32::from_le_bytes(take(kv, 4)?.try_into().ok()?);
                if i >= *count {
                    return None;
                }
                Some(if appinfo.contains(&i) {
                    Key::AppInfo
                } else if common.contains(&i) {
                    Key::Common
                } else if kind.contains(&i) {
                    Key::Type
                } else {
                    Key::Other
                })
            }
        }
    }
}

fn named(key: &[u8]) -> Key {
    if key.eq_ignore_ascii_case(b"appinfo") {
        Key::AppInfo
    } else if key.eq_ignore_ascii_case(b"common") {
        Key::Common
    } else if key.eq_ignore_ascii_case(b"type") {
        Key::Type
    } else {
        Key::Other
    }
}

/// Takes `n` bytes from the front of `data`.
fn take<'a>(data: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, tail) = data.split_at_checked(n)?;
    *data = tail;
    Some(head)
}

/// Takes a text with a 0 at its end from the front of `data`, without the 0.
fn text<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
    let end = data.iter().position(|b| *b == 0)?;
    let out = &data[..end];
    *data = &data[end + 1..];
    Some(out)
}

/// The value of `appinfo` › `common` › `type` in binary key-values: each a byte
/// for the kind of value, the key and the value. None when there is none, or
/// something in front of it can't be read.
fn kind_of(mut kv: &[u8], keys: &Keys) -> Option<String> {
    // The sections open now, by their keys.
    let mut open: Vec<Key> = Vec::new();
    loop {
        let value = take(&mut kv, 1)?[0];
        // The end of a section.
        if matches!(value, 0x08 | 0x0B) {
            open.pop()?;
            if open.is_empty() {
                return None;
            }
            continue;
        }
        let key = keys.take(&mut kv)?;
        match value {
            0x00 => {
                if open.len() >= MAX_DEPTH {
                    return None;
                }
                open.push(key);
            }
            0x01 => {
                let s = text(&mut kv)?;
                if key == Key::Type && open == [Key::AppInfo, Key::Common] {
                    return Some(String::from_utf8_lossy(s).into_owned()).filter(|s| !s.trim().is_empty());
                }
            }
            // A whole number, a fraction, a pointer, a colour.
            0x02 | 0x03 | 0x04 | 0x06 => {
                take(&mut kv, 4)?;
            }
            // Long whole numbers.
            0x07 | 0x0A => {
                take(&mut kv, 8)?;
            }
            _ => return None,
        }
    }
}

/* ─── Version 42: 256 files ─── */

/// The file an app is in: the low byte of its id, mixed.
fn shard_of(app: u32) -> u32 {
    let mut h = app;
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h & (SHARDS - 1)
}

/// Which of `apps` are games, from the index of split file number `shard` of
/// `len` bytes. None for another version or an index that isn't whole.
fn read_shard<R: Read>(r: &mut R, len: u64, shard: u32, apps: &BTreeSet<u32>) -> Option<BTreeMap<u32, bool>> {
    /// The header's size, and that of an entry's fields before its type.
    const HEADER: u64 = 44;
    const BEFORE_TYPE: usize = 37;
    let head = bytes_of(r, HEADER as usize)?;
    let field = |i: usize| u32::from_le_bytes([head[i * 4], head[i * 4 + 1], head[i * 4 + 2], head[i * 4 + 3]]);
    let (count, index, table, data) = (field(4), field(5), field(7), field(8));
    if field(0) != V42 || field(2) != shard || field(3) != SHARDS || count as usize > MAX_APPS || u64::from(index) > MAX_TABLE {
        return None;
    }
    if HEADER + u64::from(index) + u64::from(table) + u64::from(data) > len {
        return None;
    }
    let index = bytes_of(r, index as usize)?;
    let mut rest = &index[..];
    let mut out = BTreeMap::new();
    for _ in 0..count {
        let app = u32_of(&mut rest)?;
        let _data = take(&mut rest, 8)?;
        let size = u32_of(&mut rest)? as usize;
        let mut fields = take(&mut rest, size)?;
        take(&mut fields, BEFORE_TYPE)?;
        let kind = u32_of(&mut fields)?;
        // 0: Steam doesn't know either.
        if kind != 0 && apps.contains(&app) {
            out.insert(app, !NO_GAMES.iter().any(|(_, n)| *n == kind));
        }
    }
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::io::Cursor;

    /// Key-values written for a test, with keys as text or by their place in a table.
    struct Writer {
        out: Vec<u8>,
        table: Option<Vec<String>>,
    }

    impl Writer {
        fn key(&mut self, value: u8, key: &str) {
            self.out.push(value);
            match &mut self.table {
                None => {
                    self.out.extend(key.as_bytes());
                    self.out.push(0);
                }
                Some(t) => {
                    let i = t.iter().position(|k| k == key).unwrap_or_else(|| {
                        t.push(key.into());
                        t.len() - 1
                    });
                    self.out.extend((i as u32).to_le_bytes());
                }
            }
        }

        fn string(&mut self, key: &str, value: &str) {
            self.key(1, key);
            self.out.extend(value.as_bytes());
            self.out.push(0);
        }

        /// An app's details, with a `type` in other places too.
        fn app(&mut self, app: u32, kind: &str) {
            self.key(0, "appinfo");
            self.key(2, "appid");
            self.out.extend(app.to_le_bytes());
            self.string("type", "Decoy");
            self.key(0, "extended");
            self.string("type", "Decoy");
            self.out.push(8);
            self.key(0, "common");
            self.string("name", "Some App");
            self.key(7, "gameid");
            self.out.extend([0; 8]);
            self.key(0, "associations");
            self.string("type", "developer");
            self.out.push(8);
            if !kind.is_empty() {
                self.string("Type", kind);
            }
            self.out.extend([8, 8, 8]);
        }
    }

    /// The one file, of `version` (39 to 41), with these apps and their kinds.
    pub(crate) fn single(version: u32, apps: &[(u32, &str)]) -> Vec<u8> {
        let mut w = Writer { out: Vec::new(), table: (version == 41).then(Vec::new) };
        let mut out = (V39 + version - 39).to_le_bytes().to_vec();
        out.extend(1u32.to_le_bytes());
        if version == 41 {
            out.extend([0; 8]);
        }
        for (app, kind) in apps {
            w.out.clear();
            w.app(*app, kind);
            let fixed = if version == 39 { 40 } else { 60 };
            out.extend(app.to_le_bytes());
            out.extend(((fixed + w.out.len()) as u32).to_le_bytes());
            out.extend(vec![0xAA; fixed]);
            out.extend(&w.out);
        }
        out.extend(0u32.to_le_bytes());
        if let Some(table) = w.table {
            let at = out.len() as i64;
            out[8..16].copy_from_slice(&at.to_le_bytes());
            out.extend((table.len() as u32).to_le_bytes());
            for s in table {
                out.extend(s.as_bytes());
                out.push(0);
            }
        }
        out
    }

    /// Split file number `shard` with these apps and their kinds' numbers.
    fn split(shard: u32, apps: &[(u32, u32)]) -> Vec<u8> {
        let mut index = Vec::new();
        for (app, kind) in apps {
            index.extend(app.to_le_bytes());
            index.extend([0; 8]);
            index.extend(50u32.to_le_bytes());
            index.extend([0xAA; 37]);
            index.extend(kind.to_le_bytes());
            index.extend([0; 9]);
        }
        let mut out = Vec::new();
        for n in [V42, 1, shard, 256, apps.len() as u32, index.len() as u32, 0, 0, 5, 0, 0] {
            out.extend(n.to_le_bytes());
        }
        out.extend(index);
        out.extend([1, 2, 3, 4, 5]);
        out
    }

    fn read(data: &[u8], apps: &[u32]) -> Option<BTreeMap<u32, bool>> {
        read_single(&mut BufReader::new(Cursor::new(data)), data.len() as u64, &apps.iter().copied().collect())
    }

    const APPS: &[(u32, &str)] = &[(730, "game"), (431_960, "Application"), (1_000, "Tool"), (2_000, "demo"), (3_000, "Beta"), (4_000, "")];

    #[test]
    fn the_kind_of_each_app_is_read_from_every_version() {
        for version in [39, 40, 41] {
            let data = single(version, APPS);
            let got = read(&data, &[730, 431_960, 1_000, 2_000, 3_000, 4_000, 5_000]).unwrap();
            let want = BTreeMap::from([(730, true), (431_960, false), (1_000, false), (2_000, true), (3_000, true)]);
            assert_eq!(got, want, "version {version}: demos are games; no type, or no entry, isn't known");
        }
    }

    #[test]
    fn a_file_cut_short_or_of_another_version_says_nothing_wrong() {
        for version in [39, 40, 41] {
            let data = single(version, APPS);
            for n in 0..data.len() {
                // Cut: what is read before the cut is right, or nothing is.
                if let Some(got) = read(&data[..n], &[730, 431_960]) {
                    assert!(got.get(&730) != Some(&false) && got.get(&431_960) != Some(&true));
                }
            }
            let mut other = data.clone();
            other[0] = 0x26;
            assert_eq!(read(&other, &[730]), None);
            other[0] = 0x2A;
            assert_eq!(read(&other, &[730]), None, "version 42 is never one file");
        }
        assert_eq!(read(&[], &[730]), None);
        // An entry that says it is larger than the file.
        let mut long = single(40, APPS);
        long[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(read(&long, &[730]), None);
        // A table of strings that says it holds more than it does.
        let mut table = single(41, APPS);
        let at = i64::from_le_bytes(table[8..16].try_into().unwrap()) as usize;
        table[at..at + 4].copy_from_slice(&1_000u32.to_le_bytes());
        assert_eq!(read(&table, &[730]), None);
    }

    #[test]
    fn sections_nested_without_end_are_not_followed() {
        let mut kv = Vec::new();
        for _ in 0..100_000 {
            kv.extend([0, b'a', 0]);
        }
        assert_eq!(kind_of(&kv, &Keys::Plain), None);
        assert_eq!(kind_of(&[8], &Keys::Plain), None, "an end without a start");
        assert_eq!(kind_of(b"\x05a\0", &Keys::Plain), None, "an unknown kind of value");
    }

    #[test]
    fn the_split_files_say_it_in_their_index() {
        let data = split(7, &[(1, 1), (2, 2), (4, 4), (8, 8), (9, 0), (10, 0x10000)]);
        let ask = |d: &[u8], shard| read_shard(&mut Cursor::new(d), d.len() as u64, shard, &(0..20).collect());
        assert_eq!(ask(&data, 7), Some(BTreeMap::from([(1, true), (2, false), (4, false), (8, true), (10, true)])));
        assert_eq!(ask(&data, 8), None, "another file's number");
        for n in 0..data.len() {
            assert_eq!(ask(&data[..n], 7), None, "cut at {n}");
        }
        let mut other = data.clone();
        other[0] = 0x2B;
        assert_eq!(ask(&other, 7), None, "a version not known");
    }

    #[test]
    fn a_steam_folder_is_read_whichever_files_it_has_and_again_after_a_change() {
        let root = std::env::temp_dir().join(format!("candela-appinfo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = root.join("appcache");
        std::fs::create_dir_all(cache.join("appinfo")).unwrap();
        let apps = BTreeSet::from([730, 431_960]);
        assert!(games(&root, &apps).is_empty(), "no list");
        let shard = shard_of(431_960);
        std::fs::write(cache.join(format!("appinfo/appinfo_{shard:02x}.vdf")), split(shard, &[(431_960, 2)])).unwrap();
        assert_eq!(games(&root, &apps), BTreeMap::from([(431_960, false)]));
        std::fs::write(cache.join("appinfo.vdf"), single(41, &[(730, "Game")])).unwrap();
        let both = BTreeMap::from([(730, true), (431_960, false)]);
        assert_eq!(games(&root, &apps), both);
        assert_eq!(games(&root, &apps), both, "kept");
        std::fs::write(cache.join("appinfo.vdf"), single(41, &[(730, "Application"), (5, "Game")])).unwrap();
        assert_eq!(games(&root, &apps).get(&730), Some(&false), "the file changed");
        let _ = std::fs::remove_dir_all(&root);
    }

    proptest! {
        #[test]
        fn any_bytes_are_read_without_a_panic(
            version in 39u32..42, at in 0usize..2_000, bytes in proptest::collection::vec(any::<u8>(), 0..64),
        ) {
            let mut data = single(version, APPS);
            for (i, b) in bytes.iter().enumerate() {
                let n = data.len();
                data[(at + i) % n] = *b;
            }
            let _ = read(&data, &[730, 431_960, 4_000]);
            let mut data = split(3, &[(1, 1), (2, 2)]);
            for (i, b) in bytes.iter().enumerate() {
                let n = data.len();
                data[(at + i) % n] = *b;
            }
            let _ = read_shard(&mut Cursor::new(&data[..]), data.len() as u64, 3, &BTreeSet::from([1, 2]));
        }
    }
}
