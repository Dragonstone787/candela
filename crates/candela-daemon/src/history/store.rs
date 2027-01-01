//! The history's files: segments per tier, an index of their records, writing
//! and removing old ones.
//!
//! Files are `sec-00000001.hist`, `min-…` and `evt-…` in the history folder, one
//! sequence per tier. Every run of the service writes new segments: old files are
//! only read and, once old enough, removed. A tier starts a new segment when its
//! segment covers [`Tier::span_ms`], passes [`MAX_SEGMENT`] bytes, or when the
//! clock went back (times only rise within a segment of seconds or minutes).
//!
//! Nothing is ever synced to the disk: a write cut short (a crash, the power
//! going) leaves at most the last record torn, which reading ignores.

use super::block::{Block, Info};
use super::format::{
    self, Column, FILE_HEADER, MINUTES, NAMES, RECORD_HEADER, ROWS, RecordHeader, Summary, Tier,
};
use candela_games::files;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A segment grows to at most this many bytes.
pub const MAX_SEGMENT: u64 = 8 << 20;

impl Tier {
    /// How much time one segment of the tier covers at most.
    pub fn span_ms(self) -> i64 {
        match self {
            Tier::Seconds => 3_600_000,
            Tier::Minutes | Tier::Events => 86_400_000,
        }
    }
}

/// A record in a segment: where it starts and its header.
#[derive(Clone, Copy, Debug)]
pub struct RecordAt {
    pub offset: u64,
    pub head: RecordHeader,
}

/// One segment file, as far as it holds whole records.
#[derive(Clone, Debug)]
pub struct Segment {
    pub seq: u64,
    pub path: PathBuf,
    /// Bytes up to the end of its last whole record.
    pub size: u64,
    /// Its columns by index.
    pub columns: Vec<Option<Column>>,
    /// Its records other than names, in the order written.
    pub records: Vec<RecordAt>,
    /// The earliest and latest time in it (ms since 1970).
    pub first_ms: i64,
    pub last_ms: i64,
}

impl Segment {
    fn new(seq: u64, path: PathBuf) -> Self {
        Self {
            seq,
            path,
            size: FILE_HEADER as u64,
            columns: Vec::new(),
            records: Vec::new(),
            first_ms: i64::MAX,
            last_ms: i64::MIN,
        }
    }

    fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    fn add_record(&mut self, offset: u64, head: RecordHeader, payload: Option<&[u8]>) {
        self.size = offset + head.total();
        if head.kind == NAMES {
            for (i, c) in payload.and_then(format::parse_names).unwrap_or_default() {
                let i = i as usize;
                if i < 1 << 16 {
                    if self.columns.len() <= i {
                        self.columns.resize(i + 1, None);
                    }
                    self.columns[i] = Some(c);
                }
            }
            return;
        }
        self.first_ms = self.first_ms.min(head.first_ms);
        self.last_ms = self.last_ms.max(head.last_ms);
        self.records.push(RecordAt { offset, head });
    }

    fn overlaps(&self, from_ms: i64, to_ms: i64) -> bool {
        !self.is_empty() && self.first_ms <= to_ms && self.last_ms >= from_ms
    }
}

/// What a read takes from one segment: a stretch of whole records.
#[derive(Clone, Debug)]
pub struct Part {
    pub path: PathBuf,
    pub offset: u64,
    pub len: u64,
    pub columns: Vec<Option<Column>>,
}

impl Part {
    /// The part's bytes (whole records), read from its file.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        let mut f = File::open(&self.path)?;
        f.seek(SeekFrom::Start(self.offset))?;
        let mut buf = vec![0u8; usize::try_from(self.len).map_err(io::Error::other)?];
        f.read_exact(&mut buf)?;
        Ok(buf)
    }
}

/// One tier's segments, oldest first; the last may be open for writing.
#[derive(Debug)]
pub struct TierFiles {
    pub tier: Tier,
    pub segments: Vec<Segment>,
    /// The last segment, open for appending.
    file: Option<File>,
    /// The open segment's column indexes by name.
    names: HashMap<String, u32>,
    next_seq: u64,
}

impl TierFiles {
    fn new(tier: Tier) -> Self {
        Self {
            tier,
            segments: Vec::new(),
            file: None,
            names: HashMap::new(),
            next_seq: 1,
        }
    }

    /// The segment being written, if one is open.
    fn open_segment(&self) -> Option<&Segment> {
        self.file.as_ref().and(self.segments.last())
    }

    /// Whether `seg` is the one being written.
    fn is_open(&self, seq: u64) -> bool {
        self.open_segment().is_some_and(|s| s.seq == seq)
    }

    pub fn bytes(&self) -> u64 {
        self.segments.iter().map(|s| s.size).sum()
    }

    /// Closes the open segment: the next write starts a new one.
    fn close(&mut self) {
        self.file = None;
        self.names.clear();
    }

    /// Makes sure a segment is open that can take records from `first_ms` to
    /// `last_ms` of `bytes` more: a new one when there is none, the open one is
    /// full or covers its span, or the times go back.
    fn ready(&mut self, dir: &Path, first_ms: i64, last_ms: i64, bytes: u64) -> io::Result<()> {
        if let Some(seg) = self.open_segment() {
            let full = seg.size + bytes > MAX_SEGMENT && !seg.is_empty();
            let span = !seg.is_empty() && last_ms - seg.first_ms >= self.tier.span_ms();
            // Events may come a moment out of order; rows only ever rise.
            let back = !seg.is_empty() && self.tier != Tier::Events && first_ms <= seg.last_ms;
            if !(full || span || back) {
                return Ok(());
            }
            self.close();
        }
        loop {
            let seq = self.next_seq;
            self.next_seq += 1;
            let path = dir.join(format!("{}-{seq:08}.hist", self.tier.prefix()));
            let mut file = match files::create(&path, OpenOptions::new().append(true).create_new(true)) {
                Ok(f) => f,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            };
            if let Err(e) = file.write_all(&format::file_header(self.tier)) {
                drop(file);
                let _ = files::remove(&path);
                return Err(e);
            }
            self.segments.push(Segment::new(seq, path));
            self.file = Some(file);
            self.names.clear();
            return Ok(());
        }
    }

    /// The open segment's column for `info`, and whether it is new; a new one is
    /// kept at the scale of its unit.
    fn column(&mut self, info: &Info) -> (u32, Column, bool) {
        let seg = self.segments.last_mut().expect("a segment is open");
        if let Some(&i) = self.names.get(&info.name)
            && let Some(Some(c)) = seg.columns.get(i as usize)
        {
            return (i, c.clone(), false);
        }
        let i = seg.columns.len() as u32;
        let c = Column {
            name: info.name.clone(),
            label: info.label.clone(),
            unit: info.unit.clone(),
            scale: format::scale_for(&info.unit),
        };
        seg.columns.push(Some(c.clone()));
        self.names.insert(info.name.clone(), i);
        (i, c, true)
    }

    /// Appends whole records (`bytes`, holding the records `heads` in order) to
    /// the open segment. A failed write closes it: the next starts a new one, and
    /// what the failed one left is never read.
    fn append(&mut self, bytes: &[u8], heads: &[RecordHeader], names: Option<&[u8]>) -> io::Result<()> {
        let Some(file) = self.file.as_mut() else {
            return Err(io::Error::other("no segment open"));
        };
        #[cfg(test)]
        if let Some(kind) = fail_writes() {
            self.close();
            return Err(io::Error::from(kind));
        }
        if let Err(e) = file.write_all(bytes) {
            self.close();
            return Err(e);
        }
        let seg = self.segments.last_mut().expect("a segment is open");
        let mut at = seg.size;
        for h in heads {
            let payload = (h.kind == NAMES).then_some(names).flatten();
            seg.add_record(at, *h, payload);
            at += h.total();
        }
        Ok(())
    }

    /// The stretches of segments with records between `from_ms` and `to_ms`.
    pub fn parts(&self, from_ms: i64, to_ms: i64) -> Vec<Part> {
        let mut out = Vec::new();
        for seg in self.segments.iter().filter(|s| s.overlaps(from_ms, to_ms)) {
            let hits: Vec<&RecordAt> = seg
                .records
                .iter()
                .filter(|r| r.head.first_ms <= to_ms && r.head.last_ms >= from_ms)
                .collect();
            let (Some(first), Some(last)) = (hits.first(), hits.last()) else { continue };
            out.push(Part {
                path: seg.path.clone(),
                offset: first.offset,
                len: last.offset + last.head.total() - first.offset,
                columns: seg.columns.clone(),
            });
        }
        out
    }

    /// The earliest time the tier holds.
    pub fn first_ms(&self) -> Option<i64> {
        self.segments.iter().filter(|s| !s.is_empty()).map(|s| s.first_ms).min()
    }

    /// The latest time the tier holds.
    pub fn last_ms(&self) -> Option<i64> {
        self.segments.iter().filter(|s| !s.is_empty()).map(|s| s.last_ms).max()
    }
}

#[cfg(test)]
thread_local! {
    static FAIL_WRITES: std::cell::Cell<Option<io::ErrorKind>> = const { std::cell::Cell::new(None) };
}

/// Tests: makes this thread's writes fail like a full disk.
#[cfg(test)]
pub fn set_fail_writes(kind: Option<io::ErrorKind>) {
    FAIL_WRITES.with(|f| f.set(kind));
}

#[cfg(test)]
fn fail_writes() -> Option<io::ErrorKind> {
    FAIL_WRITES.with(std::cell::Cell::get)
}

/// How long each tier is kept, and the most bytes all of them may take.
#[derive(Clone, Copy, Debug)]
pub struct Keep {
    pub seconds_ms: i64,
    pub minutes_ms: i64,
    pub events_ms: i64,
    pub max_bytes: u64,
}

/// The history folder's segments.
#[derive(Debug)]
pub struct Store {
    pub dir: PathBuf,
    tiers: [TierFiles; 3],
    age: AgeGuard,
}

/// A clock this far after the newest record is doubted: set wrong by hand, by
/// another system on the same PC, or broken.
const AHEAD_MS: i64 = 2 * 86_400_000;
/// How long such a clock must hold before anything goes by age.
const STEADY: Duration = Duration::from_secs(3600);
/// Removing by age goes at most one day of records ahead per hour.
const DAY_MS: i64 = 86_400_000;

/// Records no further apart than this are one stretch of the service running.
const TOGETHER_MS: i64 = 5 * 60_000;

/// Keeps a wrong date from removing the history by age: see [`Store::trim`].
#[derive(Debug, Default)]
struct AgeGuard {
    /// How far removal by age had come in the runs before, when a date far ahead of
    /// the records before it was still doubted ([`behind`]).
    before: Option<i64>,
    /// When a clock far ahead of the records was seen: then, and the date then.
    ahead: Option<(Instant, i64)>,
    /// The time removal by age went by last, and when.
    went: Option<(Instant, i64)>,
}

impl AgeGuard {
    /// The time to remove by age against, or none in this run.
    fn now(&mut self, now_ms: i64, mono: Instant, newest: Option<i64>) -> Option<i64> {
        if let Some(was) = self.before.take().filter(|was| *was < now_ms) {
            // Doubted before this start, and still.
            self.ahead = Some((mono, now_ms));
            self.went = Some((mono, was));
            return None;
        }
        if let Some((at, wall)) = self.ahead {
            let held = mono.saturating_duration_since(at);
            let drift = (now_ms - wall) - held.as_millis() as i64;
            if drift.abs() > 60_000 || held < STEADY {
                if drift.abs() > 60_000 {
                    // Moved again: an hour from now.
                    self.ahead = Some((mono, now_ms));
                }
                // Removal by age goes ahead only from the end of that hour.
                if let Some(went) = self.went.as_mut() {
                    went.0 = mono;
                }
                return None;
            }
        } else if let Some(newest) = newest.filter(|n| now_ms - n > AHEAD_MS) {
            self.ahead = Some((mono, now_ms));
            self.went = Some((mono, newest));
            return None;
        }
        let to = match self.went {
            Some((at, was)) => {
                // One day per hour: 24 times as fast as the clock.
                let ms = mono.saturating_duration_since(at).as_millis() as i64;
                now_ms.min(was.saturating_add(ms.saturating_mul(DAY_MS / 3_600_000)))
            }
            None => now_ms,
        };
        if to >= now_ms {
            self.ahead = None;
        }
        self.went = Some((mono, to));
        Some(to)
    }
}

/// How far removal by age has come, told by the records alone (`times`: the first and
/// last time of each), if a jump of more than [`AHEAD_MS`] in them is still doubted: a
/// service started again with a wrong date finds its newest records at that date, and
/// goes on where it was, not at once.
fn behind(mut times: Vec<(i64, i64)>) -> Option<i64> {
    times.sort_unstable();
    let mut went: Option<i64> = None;
    let mut stretch: Option<(i64, i64)> = None;
    let hour = STEADY.as_millis() as i64;
    let end = |went: &mut Option<i64>, (from, to): (i64, i64)| {
        if let Some(w) = went {
            *w = w.saturating_add((to - from).saturating_mul(DAY_MS / 3_600_000));
            if *w >= to {
                *went = None;
            }
        }
    };
    for (first, last) in times {
        match stretch.as_mut() {
            Some(s) if first - s.1 <= TOGETHER_MS => s.1 = s.1.max(last),
            _ => {
                if let Some(done) = stretch.replace((first, last)) {
                    end(&mut went, done);
                    if first - done.1 > AHEAD_MS && went.is_none() {
                        // Nothing goes in the first hour after the jump.
                        went = Some(done.1 - hour * (DAY_MS / 3_600_000));
                    }
                }
            }
        }
    }
    if let Some(done) = stretch {
        end(&mut went, done);
    }
    went
}

impl Store {
    /// Opens the folder (made if missing) and reads the index of every segment in
    /// it. Segments without a whole record are removed; files this version can't
    /// read are left alone.
    pub fn open(dir: &Path) -> io::Result<Self> {
        files::make_dir(dir)?;
        let mut tiers = Tier::ALL.map(TierFiles::new);
        for entry in std::fs::read_dir(dir)? {
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            let Some((tier, seq)) = parse_name(&path) else { continue };
            let files = &mut tiers[tier.index()];
            files.next_seq = files.next_seq.max(seq + 1);
            match scan(&path, seq) {
                Ok(Some((t, seg))) if t == tier => {
                    if seg.is_empty() {
                        let _ = files::remove(&path);
                    } else {
                        files.segments.push(seg);
                    }
                }
                Ok(Some(_)) => tracing::warn!("history: {} holds another tier; left alone", path.display()),
                Ok(None) => {}
                Err(e) => tracing::warn!("history: cannot read {}: {e}", path.display()),
            }
        }
        for files in &mut tiers {
            files.segments.sort_by_key(|s| s.seq);
        }
        let times = tiers.iter().flat_map(|t| &t.segments).flat_map(|s| &s.records).map(|r| (r.head.first_ms, r.head.last_ms));
        let age = AgeGuard { before: behind(times.collect()), ..AgeGuard::default() };
        Ok(Self { dir: dir.to_path_buf(), tiers, age })
    }

    pub fn tier(&self, tier: Tier) -> &TierFiles {
        &self.tiers[tier.index()]
    }

    /// Bytes all segments take.
    pub fn bytes(&self) -> u64 {
        self.tiers.iter().map(TierFiles::bytes).sum()
    }

    /// How many segment files there are.
    pub fn files(&self) -> usize {
        self.tiers.iter().map(|t| t.segments.len()).sum()
    }

    /// Closes the open segments.
    pub fn close(&mut self) {
        for t in &mut self.tiers {
            t.close();
        }
    }

    /// Writes per-second rows.
    pub fn write_rows(&mut self, block: &Block<f32>) -> io::Result<()> {
        self.write(
            Tier::Seconds,
            ROWS,
            block,
            |v, scale| format::quantize(f64::from(v), scale),
            format::rows_payload,
        )
    }

    /// Writes per-minute summaries.
    pub fn write_minutes(&mut self, block: &Block<Summary>) -> io::Result<()> {
        self.write(Tier::Minutes, MINUTES, block, |s, scale| s.quantize(scale), format::minutes_payload)
    }

    /// Writes a block as a record of `kind`: each column's cells kept at its scale
    /// by `quantize`, the record made by `payload`.
    fn write<V: Copy, Q>(
        &mut self,
        tier: Tier,
        kind: u8,
        block: &Block<V>,
        quantize: impl Fn(V, u8) -> Option<Q>,
        payload: impl Fn(&[i64], &[(u32, Vec<Option<Q>>)]) -> Vec<u8>,
    ) -> io::Result<()> {
        let (Some(first), Some(last)) = (block.times.first(), block.times.last()) else {
            return Ok(());
        };
        let (first_ms, last_ms) = (first * 1000, last * 1000);
        let files = &mut self.tiers[tier.index()];
        files.ready(&self.dir, first_ms, last_ms, 0)?;
        let mut new = Vec::new();
        let mut cols = Vec::new();
        for col in &block.cols {
            if col.cells.iter().all(Option::is_none) {
                continue;
            }
            let (i, c, is_new) = files.column(&col.info);
            let cells = col.cells.iter().map(|v| v.and_then(|v| quantize(v, c.scale))).collect();
            if is_new {
                new.push((i, c));
            }
            cols.push((i, cells));
        }
        let payload = payload(&block.times, &cols);
        write_with_names(files, first_ms, last_ms, kind, &payload, &new)
    }

    /// Writes events: their time (ms since 1970) and JSON.
    pub fn write_events(&mut self, events: &[(i64, String)]) -> io::Result<()> {
        let dir = self.dir.clone();
        let files = &mut self.tiers[Tier::Events.index()];
        let Some(first_ms) = events.iter().map(|e| e.0).min() else {
            return Ok(());
        };
        let last_ms = events.iter().map(|e| e.0).max().unwrap_or(first_ms);
        let payload = format::events_payload(events);
        files.ready(&dir, first_ms, last_ms, payload.len() as u64)?;
        let rec = format::record(format::EVENTS, first_ms, last_ms, &payload);
        let head = format::parse_header(&rec).expect("a record just made");
        files.append(&rec, &[head], None)
    }

    /// The stretches of `tier`'s segments with records between the two times.
    pub fn parts(&self, tier: Tier, from_ms: i64, to_ms: i64) -> Vec<Part> {
        self.tier(tier).parts(from_ms, to_ms)
    }

    /// Removes segments older than `keep` allows, then the oldest ones while
    /// everything takes more than `keep.max_bytes`: seconds first (keeping the
    /// newest two segments, an hour or more), then minutes, then events (keeping
    /// each one's newest). The segments being written stay. Returns how many files
    /// went.
    ///
    /// A date more than two days after the newest record removes nothing by age
    /// until it held for an hour, and then at most one day of records goes by age
    /// per hour: a wrong date doesn't take the history, nor after a restart with it.
    /// The size limit holds.
    pub fn trim(&mut self, now_ms: i64, keep: Keep) -> usize {
        self.trim_at(now_ms, Instant::now(), keep)
    }

    /// [`Store::trim`] at the monotonic time `mono`.
    pub fn trim_at(&mut self, now_ms: i64, mono: Instant, keep: Keep) -> usize {
        let mut removed = 0;
        let newest = Tier::ALL.iter().filter_map(|t| self.tier(*t).last_ms()).max();
        let by_age = self.age.now(now_ms, mono, newest);
        for tier in Tier::ALL {
            let age = match tier {
                Tier::Seconds => keep.seconds_ms,
                Tier::Minutes => keep.minutes_ms,
                Tier::Events => keep.events_ms,
            };
            let files = &mut self.tiers[tier.index()];
            let old: Vec<u64> = files
                .segments
                .iter()
                .filter(|s| {
                    !files.is_open(s.seq) && (s.is_empty() || by_age.is_some_and(|now| s.last_ms < now - age))
                })
                .map(|s| s.seq)
                .collect();
            removed += remove(files, &old);
        }
        for (tier, keep_newest) in [(Tier::Seconds, 2), (Tier::Minutes, 1), (Tier::Events, 1)] {
            while self.bytes() > keep.max_bytes {
                let files = &mut self.tiers[tier.index()];
                let closed: Vec<u64> = files
                    .segments
                    .iter()
                    .filter(|s| !files.is_open(s.seq))
                    .map(|s| s.seq)
                    .collect();
                let room = files.segments.len().saturating_sub(keep_newest);
                let Some(&oldest) = closed.first().filter(|_| room > 0) else { break };
                if remove(files, &[oldest]) == 0 {
                    break;
                }
                removed += 1;
            }
        }
        removed
    }
}

/// Writes a record of `kind`, after a names record for the `new` columns.
fn write_with_names(
    files: &mut TierFiles,
    first_ms: i64,
    last_ms: i64,
    kind: u8,
    payload: &[u8],
    new: &[(u32, Column)],
) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(payload.len() + 2 * RECORD_HEADER);
    let mut heads = Vec::new();
    let names = (!new.is_empty()).then(|| {
        let refs: Vec<(u32, &Column)> = new.iter().map(|(i, c)| (*i, c)).collect();
        format::names_payload(&refs)
    });
    if let Some(names) = &names {
        let rec = format::record(NAMES, first_ms, first_ms, names);
        heads.push(format::parse_header(&rec).expect("a record just made"));
        bytes.extend_from_slice(&rec);
    }
    let rec = format::record(kind, first_ms, last_ms, payload);
    heads.push(format::parse_header(&rec).expect("a record just made"));
    bytes.extend_from_slice(&rec);
    let result = files.append(&bytes, &heads, names.as_deref());
    if result.is_err() {
        // The new columns weren't written: they are named again in the next segment.
        if let Some(seg) = files.segments.last_mut()
            && files.file.is_none()
        {
            for (i, _) in new {
                if let Some(c) = seg.columns.get_mut(*i as usize) {
                    *c = None;
                }
            }
        }
    }
    result
}

/// Removes the segments `seqs` (files and index). Returns how many went.
fn remove(files: &mut TierFiles, seqs: &[u64]) -> usize {
    let mut n = 0;
    files.segments.retain(|s| {
        if !seqs.contains(&s.seq) {
            return true;
        }
        match files::remove(&s.path) {
            Ok(()) => {
                n += 1;
                false
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                n += 1;
                false
            }
            Err(e) => {
                tracing::warn!("history: cannot remove {}: {e}", s.path.display());
                true
            }
        }
    });
    n
}

/// `sec-00000012.hist` → (seconds, 12).
fn parse_name(path: &Path) -> Option<(Tier, u64)> {
    let name = path.file_name()?.to_str()?;
    let stem = name.strip_suffix(".hist")?;
    let (prefix, seq) = stem.split_once('-')?;
    let tier = Tier::ALL.into_iter().find(|t| t.prefix() == prefix)?;
    if seq.is_empty() || !seq.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((tier, seq.parse().ok()?))
}

/// Reads a segment's index: its records' headers (and its names). Stops at the
/// first record that doesn't check out or is cut short. `None` for a file that
/// isn't a segment this version reads.
fn scan(path: &Path, seq: u64) -> io::Result<Option<(Tier, Segment)>> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let mut head = [0u8; FILE_HEADER];
    if size < FILE_HEADER as u64 {
        // Cut short as it was made: nothing in it.
        return Ok(Some((tier_of(path), Segment::new(seq, path.to_path_buf()))));
    }
    f.read_exact(&mut head)?;
    let Some(tier) = format::parse_file_header(&head) else {
        return Ok(None);
    };
    let mut seg = Segment::new(seq, path.to_path_buf());
    let mut at = FILE_HEADER as u64;
    let mut rh = [0u8; RECORD_HEADER];
    while at + RECORD_HEADER as u64 <= size {
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut rh)?;
        let Some(h) = format::parse_header(&rh) else { break };
        if at + h.total() > size {
            break;
        }
        let payload = if h.kind == NAMES {
            let mut p = vec![0u8; h.len as usize];
            f.read_exact(&mut p)?;
            if !h.checks(&p) {
                break;
            }
            Some(p)
        } else {
            None
        };
        seg.add_record(at, h, payload.as_deref());
        at += h.total();
    }
    Ok(Some((tier, seg)))
}

fn tier_of(path: &Path) -> Tier {
    parse_name(path).map_or(Tier::Events, |(t, _)| t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-history-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn info(name: &str, unit: &str) -> Info {
        Info {
            name: name.into(),
            label: name.into(),
            unit: unit.into(),
        }
    }

    fn rows(from: i64, n: i64, v: f32) -> Block<f32> {
        let temp = info("cpu.temp", "°C");
        let mut b = Block::default();
        for t in from..from + n {
            b.push(t, [(&temp, v + (t - from) as f32 * 0.25)]);
        }
        b
    }

    /// Every value of `name` in the tier's files, in file order.
    fn read_all(store: &Store, name: &str) -> Vec<(i64, f64)> {
        let mut out = Vec::new();
        for part in store.parts(Tier::Seconds, i64::MIN, i64::MAX) {
            let buf = part.read().expect("read");
            for (_, h, payload) in format::records(&buf) {
                if h.kind != ROWS || !h.checks(payload) {
                    continue;
                }
                let rows = format::parse_rows(payload).expect("rows");
                for (i, data) in rows.columns {
                    let Some(Some(c)) = part.columns.get(i as usize) else { continue };
                    if c.name != name {
                        continue;
                    }
                    let cells = format::raw_cells(data, rows.times.len()).expect("cells");
                    for (t, q) in rows.times.iter().zip(cells) {
                        if let Some(q) = q {
                            out.push((*t, format::unquantize(q, c.scale)));
                        }
                    }
                }
            }
        }
        out
    }

    #[test]
    fn rows_written_are_read_back_after_a_restart() {
        let dir = temp_dir("roundtrip");
        let mut store = Store::open(&dir).expect("open");
        store.write_rows(&rows(1000, 60, 40.0)).expect("write");
        store.write_rows(&rows(1060, 60, 55.0)).expect("write");
        assert_eq!(store.tier(Tier::Seconds).segments.len(), 1);
        drop(store);
        let store = Store::open(&dir).expect("reopen");
        let values = read_all(&store, "cpu.temp");
        assert_eq!(values.len(), 120);
        assert_eq!(values[0], (1000, 40.0));
        assert_eq!(values[60], (1060, 55.0));
        assert_eq!(values[119], (1119, 55.0 + 59.0 * 0.25));
        assert_eq!(store.tier(Tier::Seconds).first_ms(), Some(1_000_000));
        assert_eq!(store.tier(Tier::Seconds).last_ms(), Some(1_119_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_torn_last_record_is_dropped_not_the_file() {
        let dir = temp_dir("torn");
        let mut store = Store::open(&dir).expect("open");
        store.write_rows(&rows(1000, 60, 40.0)).expect("write");
        store.write_rows(&rows(1060, 60, 50.0)).expect("write");
        let path = store.tier(Tier::Seconds).segments[0].path.clone();
        drop(store);
        // The last write cut short, at every length.
        let full = std::fs::read(&path).expect("file");
        let mut kept = Vec::new();
        for cut in [1usize, 10, 29, 30, 31, 100] {
            std::fs::write(&path, &full[..full.len() - cut]).expect("cut");
            let store = Store::open(&dir).expect("reopen");
            kept.push(read_all(&store, "cpu.temp").len());
        }
        assert_eq!(kept, vec![60; 6]);
        // Garbage after the records instead.
        std::fs::write(&path, [&full[..], &[0xA5, b'R', 1, 2, 3][..]].concat()).expect("write");
        let store = Store::open(&dir).expect("reopen");
        assert_eq!(read_all(&store, "cpu.temp").len(), 120);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_payload_skips_that_record_only() {
        let dir = temp_dir("payload");
        let mut store = Store::open(&dir).expect("open");
        store.write_rows(&rows(1000, 60, 40.0)).expect("write");
        store.write_rows(&rows(1060, 60, 50.0)).expect("write");
        let seg = store.tier(Tier::Seconds).segments[0].clone();
        drop(store);
        let mut bytes = std::fs::read(&seg.path).expect("file");
        let first = seg.records[0];
        bytes[(first.offset as usize) + RECORD_HEADER + 3] ^= 0xff;
        std::fs::write(&seg.path, bytes).expect("write");
        let store = Store::open(&dir).expect("reopen");
        let values = read_all(&store, "cpu.temp");
        assert_eq!(values.len(), 60);
        assert_eq!(values[0].0, 1060);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_clock_going_back_starts_a_new_segment() {
        let dir = temp_dir("back");
        let mut store = Store::open(&dir).expect("open");
        store.write_rows(&rows(5000, 60, 40.0)).expect("write");
        store.write_rows(&rows(1000, 60, 30.0)).expect("write");
        let segs = &store.tier(Tier::Seconds).segments;
        assert_eq!(segs.len(), 2);
        assert!(segs[0].seq < segs[1].seq);
        assert_eq!(read_all(&store, "cpu.temp").len(), 120);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn segments_end_after_their_span_and_every_run_starts_new_ones() {
        let dir = temp_dir("span");
        let mut store = Store::open(&dir).expect("open");
        store.write_rows(&rows(0, 60, 40.0)).expect("write");
        store.write_rows(&rows(3599, 1, 40.0)).expect("write");
        store.write_rows(&rows(3600, 1, 40.0)).expect("write");
        assert_eq!(store.tier(Tier::Seconds).segments.len(), 2);
        drop(store);
        let mut store = Store::open(&dir).expect("reopen");
        store.write_rows(&rows(3700, 1, 40.0)).expect("write");
        let segs = &store.tier(Tier::Seconds).segments;
        assert_eq!(segs.iter().map(|s| s.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_disk_closes_the_segment_and_writing_goes_on_later() {
        let dir = temp_dir("full");
        let mut store = Store::open(&dir).expect("open");
        store.write_rows(&rows(1000, 60, 40.0)).expect("write");
        set_fail_writes(Some(io::ErrorKind::StorageFull));
        let e = store.write_rows(&rows(1060, 60, 40.0)).expect_err("full");
        assert_eq!(e.kind(), io::ErrorKind::StorageFull);
        set_fail_writes(None);
        store.write_rows(&rows(1200, 60, 40.0)).expect("write again");
        let segs = &store.tier(Tier::Seconds).segments;
        assert_eq!(segs.len(), 2);
        // The new segment names its columns again.
        assert!(segs[1].columns.iter().flatten().any(|c| c.name == "cpu.temp"));
        assert_eq!(read_all(&store, "cpu.temp").len(), 120);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trimming_removes_old_segments_then_keeps_to_the_size_cap() {
        let dir = temp_dir("trim");
        let mut store = Store::open(&dir).expect("open");
        for h in 0..5 {
            store.write_rows(&rows(h * 3600, 600, 40.0)).expect("write");
        }
        store.write_events(&[(10, "{}".into())]).expect("events");
        assert_eq!(store.tier(Tier::Seconds).segments.len(), 5);
        let keep = Keep {
            seconds_ms: 3 * 3_600_000,
            minutes_ms: 86_400_000,
            events_ms: 86_400_000,
            max_bytes: u64::MAX,
        };
        // Now is just after the last rows: the two oldest hours are too old.
        let now = 5 * 3_600_000;
        assert_eq!(store.trim(now, keep), 2);
        assert_eq!(store.tier(Tier::Seconds).segments.len(), 3);
        // A cap below what is kept: the oldest seconds go, the newest two stay.
        let removed = store.trim(now, Keep { max_bytes: 1, ..keep });
        assert_eq!(removed, 1);
        assert_eq!(store.tier(Tier::Seconds).segments.len(), 2);
        assert_eq!(store.tier(Tier::Events).segments.len(), 1);
        let on_disk = std::fs::read_dir(&dir).expect("dir").count();
        assert_eq!(on_disk, store.files());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Started again with the wrong date, the newest records are at that date: the
    /// ones before still go no faster than before the restart.
    #[test]
    fn a_restart_with_a_wrong_date_does_not_remove_the_history() {
        let dir = temp_dir("ahead-restart");
        let mut store = Store::open(&dir).expect("open");
        for h in 0..5 {
            store.write_rows(&rows(h * 3600, 600, 40.0)).expect("write");
        }
        // Ten minutes at a date a year ahead, and a restart.
        let year = 365 * 86_400;
        store.write_rows(&rows(year, 600, 40.0)).expect("write");
        drop(store);
        let mut store = Store::open(&dir).expect("open");
        let keep = Keep {
            seconds_ms: 86_400_000,
            minutes_ms: 30 * 86_400_000,
            events_ms: 30 * 86_400_000,
            max_bytes: u64::MAX,
        };
        let (start, hour, now) = (Instant::now(), Duration::from_secs(3600), (year + 600) * 1000);
        assert_eq!(store.trim_at(now, start, keep), 0);
        assert_eq!(store.trim_at(now + 1_800_000, start + hour / 2, keep), 0);
        assert_eq!(store.trim_at(now + 3_600_000, start + hour, keep), 0);
        assert_eq!(store.tier(Tier::Seconds).segments.len(), 6);
        // It holds: a day of records an hour, so the old ones go in the end.
        let gone: usize = (2..5).map(|h| store.trim_at(now + i64::from(h) * 3_600_000, start + hour * h, keep)).sum();
        assert_eq!(gone, 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn how_far_removal_had_come_is_told_by_the_records() {
        const HOUR: i64 = 3_600_000;
        // Without a jump, or after days away of which enough hours have passed: in step.
        assert_eq!(behind(Vec::new()), None);
        assert_eq!(behind(vec![(0, HOUR), (30 * HOUR, 31 * HOUR)]), None);
        assert_eq!(behind(vec![(0, HOUR), (73 * HOUR, 78 * HOUR)]), None, "three days away, five hours back");
        // Three days away, just back: nothing has gone yet.
        assert_eq!(behind(vec![(0, HOUR), (73 * HOUR, 73 * HOUR + 60_000)]), Some(HOUR - 24 * HOUR + 24 * 60_000));
        // A year ahead for eleven hours in two stretches: ten days further.
        let year = 365 * 24 * HOUR;
        let went = behind(vec![(0, HOUR), (year, year + 5 * HOUR), (year + 5 * HOUR + 1000, year + 6 * HOUR), (year + 24 * HOUR, year + 29 * HOUR)]);
        assert_eq!(went, Some(HOUR + 10 * 24 * HOUR));
    }

    /// A date far ahead removes nothing by age at first, then one day of records per
    /// hour once it held; the size limit still holds.
    #[test]
    fn a_date_far_ahead_does_not_remove_the_history() {
        let dir = temp_dir("ahead");
        let mut store = Store::open(&dir).expect("open");
        for h in 0..5 {
            store.write_rows(&rows(h * 3600, 600, 40.0)).expect("write");
        }
        store.close();
        let mut store = Store::open(&dir).expect("open");
        let keep = Keep {
            seconds_ms: 86_400_000,
            minutes_ms: 30 * 86_400_000,
            events_ms: 30 * 86_400_000,
            max_bytes: u64::MAX,
        };
        let start = Instant::now();
        let hour = Duration::from_secs(3600);
        // A year ahead.
        let wrong = 5 * 3_600_000 + 365 * 86_400_000;
        assert_eq!(store.trim_at(wrong, start, keep), 0);
        assert_eq!(store.trim_at(wrong + 1_800_000, start + hour / 2, keep), 0, "not held for an hour yet");
        // The date moves again: the hour starts anew.
        let moved = wrong + 10 * 86_400_000;
        assert_eq!(store.trim_at(moved, start + hour, keep), 0);
        assert_eq!(store.trim_at(moved + 1_800_000, start + hour * 3 / 2, keep), 0);
        // Held for an hour: by age, one day of records per hour, so the first
        // hours' seconds go only after their day.
        let later = |h: u32| (moved + i64::from(h) * 3_600_000, start + hour + hour * h);
        let (w, m) = later(1);
        assert_eq!(store.trim_at(w, m, keep), 0, "a day after the newest record: still kept");
        let (w, m) = later(2);
        assert!(store.trim_at(w, m, keep) > 0, "past a day after them");
        assert_eq!(store.tier(Tier::Seconds).segments.len(), 0);
        // The size limit holds all the time.
        for h in 0..3 {
            store.write_rows(&rows(h * 3600, 600, 40.0)).expect("write");
        }
        let mut fresh = Store::open(&dir).expect("open");
        assert_eq!(fresh.trim_at(wrong, Instant::now(), keep), 0);
        assert_eq!(fresh.trim_at(wrong, Instant::now(), Keep { max_bytes: 1, ..keep }), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_that_are_not_segments_are_left_alone() {
        let dir = temp_dir("foreign");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("notes.txt"), "mine").expect("write");
        std::fs::write(dir.join("sec-00000007.hist"), b"CDLHST\x09S future").expect("write");
        std::fs::write(dir.join("min-00000002.hist"), b"CDL").expect("write");
        let mut store = Store::open(&dir).expect("open");
        assert!(dir.join("notes.txt").exists());
        assert!(dir.join("sec-00000007.hist").exists(), "a newer version's file stays");
        assert!(!dir.join("min-00000002.hist").exists(), "an empty segment goes");
        // New segments come after every number in use.
        store.write_rows(&rows(0, 1, 40.0)).expect("write");
        assert_eq!(store.tier(Tier::Seconds).segments[0].seq, 8);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
