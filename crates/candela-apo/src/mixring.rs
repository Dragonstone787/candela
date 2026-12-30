//! The stream mix's ring: Candela's own format for handing the stream mix from
//! the service (the writer, in the signed-in user's session) to Candela's capture
//! plugin on the microphone (the reader, in Windows' audio engine), through a
//! named section of shared memory (docs/protocols/windows-audio-mixes.md,
//! section 4). Plain Rust, tested everywhere; the standard library only.
//!
//! One copy for the plugin (`candela-apo`, which reads) and the mixer
//! (`candela-audio`'s `mixes`, which writes and includes this file).
//!
//! - **Layout.** A 4096-byte header page, then the audio: `capacity` frames of
//!   stereo 32-bit float, interleaved. Frame `n` (counted from 0 since the
//!   section was made) is at index `n % capacity`. Little-endian; the writer's
//!   fields and the reader's sit in different 64-byte lines (section 4.2).
//! - **Untrusted.** Whoever can write the section can put sound into every
//!   recording of the microphone, so the reader checks every header field and
//!   bounds every index against the size it mapped; anything wrong means "no
//!   ring": the microphone passes untouched (section 3.8.4).
//! - **Order.** The writer stores the frames first, then the write position with
//!   release ordering; the reader loads it with acquire ordering before the
//!   frames, and the same the other way for the read position. Samples are `f32`
//!   bits in 32-bit atomics: a frame overwritten while it is read is a wrong
//!   sample, never undefined behaviour.
//! - **The reader's call** ([`Reader::add`]) runs on the engine's real-time
//!   thread: it never waits, allocates, logs or makes a system call, and can't
//!   panic (section 4.5, and the capture description's section 8.1).

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The bytes `C` `D` `M` `X` read as a little-endian 32-bit number.
pub const MAGIC: u32 = 0x584D_4443;
/// The layout's version.
pub const LAYOUT_VERSION: u16 = 1;
/// The header's size, and where the audio starts.
pub const HEADER_SIZE: u32 = 4096;
pub const AUDIO_OFFSET: u32 = 4096;
/// The frames the ring holds (section 8.4): a power of two between the limits.
pub const CAPACITY: u32 = 32768;
pub const MIN_CAPACITY: u32 = 4096;
pub const MAX_CAPACITY: u32 = 65536;
/// Channels in the ring: left and right.
pub const CHANNELS: u32 = 2;
/// The sample format: 32-bit float, interleaved.
pub const FORMAT_F32: u32 = 1;
/// The flags' bits: the mix runs; the writer's limiter works (for display).
pub const FLAG_RUNNING: u32 = 1;
pub const FLAG_LIMITING: u32 = 2;
/// The name's part before the microphone's GUID (section 4.1).
pub const NAME_PREFIX: &str = "CandelaMix.";
/// How far the writer keeps ahead of the reader, in milliseconds (section 8.4).
pub const TARGET_LEAD_MS: u32 = 15;
/// A lead this many times the target makes the reader jump back to the target.
pub const JUMP_LEADS: u64 = 4;
/// Processing calls without a new write position after which the reader takes
/// the writer as gone.
pub const STALE_CALLS: u32 = 20;
/// The owner's call counter standing still for this many of another instance's
/// calls lets that instance take over.
pub const OWNER_CALLS: u32 = 20;
/// The read position standing still this long tells the writer nobody records.
pub const READER_GONE_MS: u64 = 200;
/// The fade when the mix starts and stops being added, in milliseconds.
pub const FADE_MS: u32 = 5;
/// The writer never gets further ahead of the read position than the capacity
/// less this many frames.
pub const WRITE_MARGIN: u64 = 4096;
/// The soft clip's knee, -1 dBFS: the sum of the voice and the mix passes
/// unchanged below it (section 9.4).
pub const CLIP_KNEE: f32 = 0.891_250_9;

/// The header's offsets (section 4.2).
pub mod at {
    pub const MAGIC: usize = 0;
    /// The layout version (low 16 bits) and the header's size (high 16 bits),
    /// stored as one 32-bit word.
    pub const VERSION: usize = 4;
    pub const AUDIO: usize = 8;
    pub const CAPACITY: usize = 12;
    pub const CHANNELS: usize = 16;
    pub const FORMAT: usize = 20;
    pub const RATE: usize = 24;
    pub const FLAGS: usize = 28;
    pub const WRITE: usize = 64;
    pub const MIC_RATE: usize = 72;
    pub const MIC_CHANNELS: usize = 76;
    pub const READ: usize = 128;
    pub const CALLS: usize = 136;
    pub const UNDERRUNS: usize = 144;
    pub const JUMPS: usize = 148;
    pub const OWNER: usize = 152;
}

/// A section's bytes as mapped: a base aligned to 8 bytes and a length, used
/// only through atomics and only inside the length.
#[derive(Clone, Copy, Debug)]
pub struct Region {
    base: *mut u8,
    len: usize,
}

// SAFETY: the region is only reached through atomics, which any thread may use.
unsafe impl Send for Region {}
// SAFETY: as above.
unsafe impl Sync for Region {}

impl Region {
    /// The region of `len` bytes at `base`; `None` when it is null, not aligned
    /// to 8 bytes or shorter than the header.
    ///
    /// # Safety
    /// `base` points at `len` bytes mapped for reading and writing for as long as
    /// the region (or a copy of it) is used.
    pub unsafe fn new(base: *mut u8, len: usize) -> Option<Region> {
        let ok = !base.is_null() && (base as usize).is_multiple_of(8) && len >= HEADER_SIZE as usize;
        ok.then_some(Region { base, len })
    }

    /// The mapped length in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Never empty: [`Region::new`] refuses less than the header.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn word(&self, at: usize) -> Option<&AtomicU32> {
        if !at.is_multiple_of(4) || at.checked_add(4)? > self.len {
            return None;
        }
        // SAFETY: inside the mapping, aligned (the base is aligned to 8 and `at`
        // to 4); the mapping outlives `self` (Region::new).
        Some(unsafe { AtomicU32::from_ptr(self.base.add(at).cast()) })
    }

    fn wide(&self, at: usize) -> Option<&AtomicU64> {
        if !at.is_multiple_of(8) || at.checked_add(8)? > self.len {
            return None;
        }
        // SAFETY: as in `word`, aligned to 8.
        Some(unsafe { AtomicU64::from_ptr(self.base.add(at).cast()) })
    }

    /// The 32-bit number at `at`; 0 outside the region.
    pub fn load32(&self, at: usize, order: Ordering) -> u32 {
        self.word(at).map_or(0, |w| w.load(order))
    }

    pub fn store32(&self, at: usize, value: u32, order: Ordering) {
        if let Some(w) = self.word(at) {
            w.store(value, order);
        }
    }

    /// The 64-bit number at `at`; 0 outside the region.
    pub fn load64(&self, at: usize, order: Ordering) -> u64 {
        self.wide(at).map_or(0, |w| w.load(order))
    }

    pub fn store64(&self, at: usize, value: u64, order: Ordering) {
        if let Some(w) = self.wide(at) {
            w.store(value, order);
        }
    }

    fn add32(&self, at: usize, by: u32) {
        if let Some(w) = self.word(at) {
            w.fetch_add(by, Ordering::Relaxed);
        }
    }

    /// Compare and exchange of the 64-bit number at `at`; false outside it.
    fn swap64(&self, at: usize, from: u64, to: u64) -> bool {
        self.wide(at).is_some_and(|w| w.compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire).is_ok())
    }

    /// Sample `index` of the audio area (frame × channels + channel).
    fn sample(&self, index: usize) -> Option<&AtomicU32> {
        self.word(index.checked_mul(4)?.checked_add(AUDIO_OFFSET as usize)?)
    }
}

/// What the header says the ring holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Frames, a power of two.
    pub capacity: u32,
    pub channels: u32,
}

impl Geometry {
    /// The recommended ring: 32768 frames of stereo float.
    pub const STANDARD: Geometry = Geometry { capacity: CAPACITY, channels: CHANNELS };

    /// The section's size in bytes: the header page and the audio.
    pub fn bytes(&self) -> usize {
        AUDIO_OFFSET as usize + self.capacity as usize * self.channels as usize * 4
    }
}

/// Why a header isn't a ring the reader takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// No magic (yet): nobody made the ring, or it isn't finished.
    Magic,
    Version,
    HeaderSize,
    AudioOffset,
    Capacity,
    Channels,
    Format,
    /// The header asks for more than was mapped.
    Size,
}

impl Invalid {
    /// The problem in words, for the status.
    pub fn word(self) -> &'static str {
        match self {
            Invalid::Magic => "no ring header",
            Invalid::Version => "another layout version",
            Invalid::HeaderSize => "a wrong header size",
            Invalid::AudioOffset => "a wrong audio offset",
            Invalid::Capacity => "a capacity out of range",
            Invalid::Channels => "a channel count other than 2",
            Invalid::Format => "a sample format other than float",
            Invalid::Size => "more than the section holds",
        }
    }
}

/// Checks every creator's field of the header against the rules (section 4.2)
/// and the size mapped.
pub fn check(region: &Region) -> Result<Geometry, Invalid> {
    if region.load32(at::MAGIC, Ordering::Acquire) != MAGIC {
        return Err(Invalid::Magic);
    }
    let version = region.load32(at::VERSION, Ordering::Relaxed);
    if version & 0xFFFF != u32::from(LAYOUT_VERSION) {
        return Err(Invalid::Version);
    }
    if version >> 16 != HEADER_SIZE {
        return Err(Invalid::HeaderSize);
    }
    if region.load32(at::AUDIO, Ordering::Relaxed) != AUDIO_OFFSET {
        return Err(Invalid::AudioOffset);
    }
    let capacity = region.load32(at::CAPACITY, Ordering::Relaxed);
    if !capacity.is_power_of_two() || !(MIN_CAPACITY..=MAX_CAPACITY).contains(&capacity) {
        return Err(Invalid::Capacity);
    }
    let channels = region.load32(at::CHANNELS, Ordering::Relaxed);
    if channels != CHANNELS {
        return Err(Invalid::Channels);
    }
    if region.load32(at::FORMAT, Ordering::Relaxed) != FORMAT_F32 {
        return Err(Invalid::Format);
    }
    let geometry = Geometry { capacity, channels };
    if geometry.bytes() > region.len() {
        return Err(Invalid::Size);
    }
    Ok(geometry)
}

/// Writes a new ring's header into a section the caller just made (the page file
/// gives zeros): the creator's fields, the writer's at 0 and the magic last
/// (section 4.4). The reader's fields are left as they are. `false` when the
/// section is too small for `capacity` frames or the capacity breaks the rules.
pub fn create_header(region: &Region, capacity: u32) -> bool {
    let geometry = Geometry { capacity, channels: CHANNELS };
    if !capacity.is_power_of_two() || !(MIN_CAPACITY..=MAX_CAPACITY).contains(&capacity) || geometry.bytes() > region.len() {
        return false;
    }
    region.store32(at::MAGIC, 0, Ordering::Release);
    region.store32(at::VERSION, u32::from(LAYOUT_VERSION) | (HEADER_SIZE << 16), Ordering::Relaxed);
    region.store32(at::AUDIO, AUDIO_OFFSET, Ordering::Relaxed);
    region.store32(at::CAPACITY, capacity, Ordering::Relaxed);
    region.store32(at::CHANNELS, CHANNELS, Ordering::Relaxed);
    region.store32(at::FORMAT, FORMAT_F32, Ordering::Relaxed);
    region.store32(at::RATE, 0, Ordering::Relaxed);
    region.store32(at::FLAGS, 0, Ordering::Relaxed);
    for reserved in (32..64).step_by(4) {
        region.store32(reserved, 0, Ordering::Relaxed);
    }
    region.store64(at::WRITE, 0, Ordering::Relaxed);
    region.store32(at::MAGIC, MAGIC, Ordering::Release);
    true
}

/// The GUID of a microphone's endpoint id (`{0.0.1.00000000}.{guid}`) or of a GUID
/// in braces: the last braces' content, lower case; `None` without one.
pub fn endpoint_guid(endpoint: &str) -> Option<String> {
    let t = endpoint.trim();
    let open = t.rfind('{')?;
    let inner = t.get(open + 1..)?.strip_suffix('}')?;
    let ok = inner.len() == 36
        && inner.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        });
    ok.then(|| inner.to_ascii_lowercase())
}

/// The ring's name for microphone `endpoint` without a namespace:
/// `CandelaMix.<guid>` (section 4.1). The plugin creates it under this name
/// (step 2 of section 3.8.3: in the engine's session, global by Windows' rule).
pub fn ring_name(endpoint: &str) -> Option<String> {
    endpoint_guid(endpoint).map(|g| format!("{NAME_PREFIX}{g}"))
}

/// The name the service creates the ring under, in its own session (step 1).
pub fn local_name(endpoint: &str) -> Option<String> {
    ring_name(endpoint).map(|n| format!("Local\\{n}"))
}

/// The name the plugin opens the service's ring by: the session-qualified name
/// for console session `session` (step 1).
pub fn session_name(session: u32, endpoint: &str) -> Option<String> {
    ring_name(endpoint).map(|n| format!("Session\\{session}\\{n}"))
}

/// The name the service opens the plugin's ring by (step 2).
pub fn global_name(endpoint: &str) -> Option<String> {
    ring_name(endpoint).map(|n| format!("Global\\{n}"))
}

/// Frames in `ms` milliseconds at `rate`, rounded up.
pub fn frames_in(ms: u32, rate: u32) -> u64 {
    (u64::from(rate) * u64::from(ms)).div_ceil(1000)
}

/// What the reader reports in the header, read by the writer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReaderStats {
    pub read: u64,
    pub calls: u64,
    pub underruns: u32,
    pub jumps: u32,
    pub owner: u64,
}

/// The writer's end (the service): puts mixed frames into a ring whose header is
/// valid.
#[derive(Clone, Copy, Debug)]
pub struct Writer {
    region: Region,
    geometry: Geometry,
}

impl Writer {
    /// The writer of the ring in `region`, its header checked.
    pub fn attach(region: Region) -> Result<Writer, Invalid> {
        Ok(Writer { geometry: check(&region)?, region })
    }

    pub fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// The header is still the one attached to (nobody made it anew differently).
    pub fn valid(&self) -> bool {
        check(&self.region) == Ok(self.geometry)
    }

    /// The microphone's rate and channels as the plugin reported them; `None`
    /// until it has, or when the numbers make no sense.
    pub fn microphone(&self) -> Option<(u32, u32)> {
        let rate = self.region.load32(at::MIC_RATE, Ordering::Acquire);
        let channels = self.region.load32(at::MIC_CHANNELS, Ordering::Acquire);
        ((8_000..=384_000).contains(&rate) && (1..=32).contains(&channels)).then_some((rate, channels))
    }

    pub fn write_position(&self) -> u64 {
        self.region.load64(at::WRITE, Ordering::Relaxed)
    }

    pub fn read_position(&self) -> u64 {
        self.region.load64(at::READ, Ordering::Acquire)
    }

    /// Frames written and not read yet (0 when the reader is ahead, which only a
    /// reader that resynchronised can be).
    pub fn fill(&self) -> u64 {
        self.write_position().saturating_sub(self.read_position())
    }

    /// Frames the writer may still write: the capacity less [`WRITE_MARGIN`]
    /// ahead of the read position at most.
    pub fn room(&self) -> u64 {
        (u64::from(self.geometry.capacity).saturating_sub(WRITE_MARGIN)).saturating_sub(self.fill())
    }

    /// The rate of the frames written from now on (the microphone's).
    pub fn set_rate(&self, rate: u32) {
        self.region.store32(at::RATE, rate, Ordering::Release);
    }

    pub fn rate(&self) -> u32 {
        self.region.load32(at::RATE, Ordering::Relaxed)
    }

    pub fn set_flags(&self, flags: u32) {
        self.region.store32(at::FLAGS, flags & (FLAG_RUNNING | FLAG_LIMITING), Ordering::Release);
    }

    pub fn flags(&self) -> u32 {
        self.region.load32(at::FLAGS, Ordering::Relaxed)
    }

    /// What the reader reports.
    pub fn stats(&self) -> ReaderStats {
        ReaderStats {
            read: self.read_position(),
            calls: self.region.load64(at::CALLS, Ordering::Relaxed),
            underruns: self.region.load32(at::UNDERRUNS, Ordering::Relaxed),
            jumps: self.region.load32(at::JUMPS, Ordering::Relaxed),
            owner: self.region.load64(at::OWNER, Ordering::Relaxed),
        }
    }

    /// Writes interleaved stereo `frames` after the write position, as many as
    /// there is [`Writer::room`] for, then publishes the new position. Returns
    /// the frames written.
    pub fn write(&self, frames: &[f32]) -> usize {
        let ch = self.geometry.channels as usize;
        let n = ((frames.len() / ch) as u64).min(self.room()) as usize;
        let start = self.write_position();
        let mask = u64::from(self.geometry.capacity) - 1;
        for (f, frame) in frames.chunks_exact(ch).take(n).enumerate() {
            let slot = ((start + f as u64) & mask) as usize * ch;
            for (c, v) in frame.iter().enumerate() {
                if let Some(s) = self.region.sample(slot + c) {
                    s.store(v.to_bits(), Ordering::Relaxed);
                }
            }
        }
        self.region.store64(at::WRITE, start + n as u64, Ordering::Release);
        n
    }

    /// Silence: `frames` frames of zeros (a fresh lead).
    pub fn write_silence(&self, frames: usize) -> usize {
        let ch = self.geometry.channels as usize;
        let n = (frames as u64).min(self.room()) as usize;
        let start = self.write_position();
        let mask = u64::from(self.geometry.capacity) - 1;
        for f in 0..n {
            let slot = ((start + f as u64) & mask) as usize * ch;
            for c in 0..ch {
                if let Some(s) = self.region.sample(slot + c) {
                    s.store(0, Ordering::Relaxed);
                }
            }
        }
        self.region.store64(at::WRITE, start + n as u64, Ordering::Release);
        n
    }
}

/// A ring as the reader mapped it: the header checked once, on the worker
/// thread, against the size it mapped. The real-time call checks the header
/// again each time, but every index stays inside what was checked here.
#[derive(Clone, Copy, Debug)]
pub struct View {
    region: Region,
    geometry: Geometry,
    mask: u64,
}

impl View {
    pub fn check(region: Region) -> Result<View, Invalid> {
        let geometry = check(&region)?;
        Ok(View { region, geometry, mask: u64::from(geometry.capacity) - 1 })
    }

    pub fn region(&self) -> &Region {
        &self.region
    }

    pub fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// The creator's fields still say what was checked: a few loads, no
    /// allocation, for the real-time call.
    fn unchanged(&self) -> bool {
        let r = &self.region;
        r.load32(at::MAGIC, Ordering::Acquire) == MAGIC
            && r.load32(at::VERSION, Ordering::Relaxed) == u32::from(LAYOUT_VERSION) | (HEADER_SIZE << 16)
            && r.load32(at::AUDIO, Ordering::Relaxed) == AUDIO_OFFSET
            && r.load32(at::CAPACITY, Ordering::Relaxed) == self.geometry.capacity
            && r.load32(at::CHANNELS, Ordering::Relaxed) == self.geometry.channels
            && r.load32(at::FORMAT, Ordering::Relaxed) == FORMAT_F32
    }

    fn frame(&self, n: u64) -> (f32, f32) {
        let slot = (n & self.mask) as usize * self.geometry.channels as usize;
        let get = |i: usize| self.region.sample(i).map_or(0.0, |s| f32::from_bits(s.load(Ordering::Relaxed)));
        let (l, r) = (get(slot), get(slot + 1));
        // What isn't a number, or is far too loud, counts as silence.
        let sane = |v: f32| if v.is_finite() && v.abs() <= 8.0 { v } else { 0.0 };
        (sane(l), sane(r))
    }
}

/// What one call of [`Reader::add`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Added {
    /// Mix frames were added (fading in, steady or fading out).
    pub mixing: bool,
    /// Fewer frames were there than the block needed.
    pub underrun: bool,
    /// The read position moved to resynchronise.
    pub jumped: bool,
    /// This instance publishes the positions.
    pub owner: bool,
}

/// The reader's end, for one instance of the plugin on the microphone: adds the
/// ring's frames to each processed block (section 4.5).
#[derive(Clone, Debug)]
pub struct Reader {
    /// This instance's token in the owner field (never 0).
    token: u64,
    /// The microphone's rate and channels (the lock's).
    rate: u32,
    channels: usize,
    /// The target lead and the fade, in frames at the microphone's rate.
    lead: u64,
    fade: u32,
    /// Where the fade is: 0 (silent) to `fade` (full).
    gain: u32,
    /// This instance's read position (published while it owns the ring).
    read: u64,
    /// `read` follows the ring (false until the first contact, and after a loss).
    synced: bool,
    last_write: u64,
    /// Calls with the write position unchanged.
    still: u32,
    /// The owner's call counter as last seen, and calls it stood still.
    seen_calls: u64,
    owner_still: u32,
}

impl Reader {
    /// A reader for an instance locked at `rate` with `channels` channels; `token`
    /// tells it apart in the owner field (0 is taken as 1).
    pub fn new(token: u64, rate: u32, channels: usize) -> Reader {
        let rate = rate.max(1);
        Reader {
            token: token.max(1),
            rate,
            channels: channels.max(1),
            lead: frames_in(TARGET_LEAD_MS, rate),
            fade: frames_in(FADE_MS, rate).max(1) as u32,
            gain: 0,
            read: 0,
            synced: false,
            last_write: 0,
            still: 0,
            seen_calls: 0,
            owner_still: 0,
        }
    }

    pub fn token(&self) -> u64 {
        self.token
    }

    /// The target lead in frames.
    pub fn lead(&self) -> u64 {
        self.lead
    }

    /// Nothing to add: the fade starts again from silence when the mix comes
    /// back. Without frames there is nothing to fade out with. A writer taken as
    /// gone stays gone until its position moves.
    fn lost(&mut self) -> Added {
        self.gain = 0;
        self.synced = false;
        Added::default()
    }

    /// Takes the owner field when it is free, or when the owner's call counter
    /// stood still for [`OWNER_CALLS`] of this instance's calls.
    fn claim(&mut self, r: &Region) -> bool {
        let owner = r.load64(at::OWNER, Ordering::Acquire);
        if owner == self.token {
            return true;
        }
        if owner == 0 {
            return r.swap64(at::OWNER, 0, self.token) || r.load64(at::OWNER, Ordering::Acquire) == self.token;
        }
        let calls = r.load64(at::CALLS, Ordering::Relaxed);
        if calls == self.seen_calls {
            self.owner_still = self.owner_still.saturating_add(1);
        } else {
            self.seen_calls = calls;
            self.owner_still = 0;
        }
        if self.owner_still >= OWNER_CALLS && r.swap64(at::OWNER, owner, self.token) {
            self.owner_still = 0;
            // Go on from where the old owner stopped, if that is plausible.
            self.synced = false;
            return true;
        }
        false
    }

    /// Gives the owner field back (unlocking), if this instance holds it.
    pub fn release(&self, view: &View) {
        release_owner(view, self.token);
    }

    /// Adds the ring's frames to `block` (interleaved, this reader's channels), in
    /// place: left and right averaged into one channel, left and right into two,
    /// into the first two of more (section 9.3), at the fade's gain, and the sum
    /// soft-clipped while a mix is added (section 9.4). Without a ring, with a
    /// header that isn't right, at another rate, or with a writer that stood
    /// still for [`STALE_CALLS`] calls, `block` is left exactly as it was.
    pub fn add(&mut self, view: Option<&View>, block: &mut [f32]) -> Added {
        let Some(view) = view else {
            return self.lost();
        };
        let r = &view.region;
        if !view.unchanged() || r.load32(at::RATE, Ordering::Acquire) != self.rate {
            return self.lost();
        }
        let write = r.load64(at::WRITE, Ordering::Acquire);
        if write == self.last_write {
            self.still = self.still.saturating_add(1);
        } else {
            self.last_write = write;
            self.still = 0;
        }
        let running = r.load32(at::FLAGS, Ordering::Relaxed) & FLAG_RUNNING != 0;
        if self.still >= STALE_CALLS {
            return self.lost();
        }
        let owner = self.claim(r);
        let mut out = Added { owner, ..Added::default() };
        if owner {
            r.store32(at::MIC_RATE, self.rate, Ordering::Relaxed);
            r.store32(at::MIC_CHANNELS, self.channels as u32, Ordering::Relaxed);
        }
        if !self.synced {
            let published = r.load64(at::READ, Ordering::Acquire);
            // The owner goes on from the published position when it fits; any
            // other instance starts one lead behind the writer.
            self.read = if owner && published <= write && write - published <= self.lead * JUMP_LEADS {
                published
            } else {
                write.saturating_sub(self.lead)
            };
            self.synced = true;
        }
        if write < self.read || write - self.read > self.lead * JUMP_LEADS || write - self.read > u64::from(view.geometry.capacity) {
            self.read = write.saturating_sub(self.lead);
            out.jumped = true;
        }
        let ch = self.channels;
        let frames = block.len() / ch;
        let available = write - self.read;
        let take = available.min(frames as u64) as usize;
        out.underrun = take < frames;
        let mut mixed = false;
        for (f, frame) in block.chunks_exact_mut(ch).enumerate() {
            if running && f < take {
                self.gain = (self.gain + 1).min(self.fade);
            } else {
                self.gain = self.gain.saturating_sub(1);
            }
            if self.gain == 0 {
                continue;
            }
            let (left, right) = if f < take { view.frame(self.read + f as u64) } else { (0.0, 0.0) };
            let g = self.gain as f32 / self.fade as f32;
            mixed = true;
            match frame {
                [one] => *one = soft_clip(*one + (left + right) * 0.5 * g),
                [a, b, ..] => {
                    *a = soft_clip(*a + left * g);
                    *b = soft_clip(*b + right * g);
                }
                [] => {}
            }
        }
        self.read += take as u64;
        out.mixing = mixed;
        if owner {
            r.store64(at::READ, self.read, Ordering::Release);
            r.store64(at::CALLS, r.load64(at::CALLS, Ordering::Relaxed).wrapping_add(1), Ordering::Relaxed);
            if out.underrun && running {
                r.add32(at::UNDERRUNS, 1);
            }
            if out.jumped {
                r.add32(at::JUMPS, 1);
            }
        }
        out
    }
}

/// Gives the owner field back if `token` holds it: when an instance unlocks, from
/// its mix thread, so another instance can take over at once.
pub fn release_owner(view: &View, token: u64) {
    view.region.swap64(at::OWNER, token, 0);
}

/// The soft clip: unchanged up to [`CLIP_KNEE`], then bent smoothly towards full
/// scale, which it never passes.
pub fn soft_clip(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let a = x.abs();
    if a <= CLIP_KNEE {
        return x;
    }
    let room = 1.0 - CLIP_KNEE;
    let bent = CLIP_KNEE + room * ((a - CLIP_KNEE) / room).tanh();
    bent.copysign(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A section in ordinary memory, aligned to 8.
    struct Section(Vec<u64>);

    impl Section {
        fn new(bytes: usize) -> Section {
            Section(vec![0; bytes.div_ceil(8)])
        }

        fn region(&mut self) -> Region {
            let len = self.0.len() * 8;
            // SAFETY: the vector outlives every use in the test.
            unsafe { Region::new(self.0.as_mut_ptr().cast(), len) }.unwrap()
        }

        fn bytes(&self, at: usize, n: usize) -> Vec<u8> {
            self.0.iter().flat_map(|w| w.to_le_bytes()).skip(at).take(n).collect()
        }
    }

    fn standard() -> (Section, Region) {
        let mut s = Section::new(Geometry::STANDARD.bytes());
        let r = s.region();
        assert!(create_header(&r, CAPACITY));
        (s, r)
    }

    fn hex(text: &str) -> Vec<u8> {
        text.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn the_name_is_the_microphones_guid() {
        let id = "{0.0.1.00000000}.{6b0f3a52-9d1c-4e7a-8b25-3c4d5e6f7a81}";
        assert_eq!(local_name(id).as_deref(), Some(r"Local\CandelaMix.6b0f3a52-9d1c-4e7a-8b25-3c4d5e6f7a81"));
        assert_eq!(session_name(1, id).as_deref(), Some(r"Session\1\CandelaMix.6b0f3a52-9d1c-4e7a-8b25-3c4d5e6f7a81"));
        assert_eq!(global_name(id).as_deref(), Some(r"Global\CandelaMix.6b0f3a52-9d1c-4e7a-8b25-3c4d5e6f7a81"));
        assert_eq!(ring_name("{6B0F3A52-9D1C-4E7A-8B25-3C4D5E6F7A81}").as_deref(), Some("CandelaMix.6b0f3a52-9d1c-4e7a-8b25-3c4d5e6f7a81"));
        assert_eq!(ring_name("demo-in-mic"), None);
        assert_eq!(ring_name("{0.0.1.00000000}.{6b0f3a52-9d1c-4e7a-8b25-3c4d5e6f7a8}"), None);
        assert_eq!(ring_name("{0.0.1.00000000}.{6b0f3a52x9d1c-4e7a-8b25-3c4d5e6f7a81}"), None);
    }

    #[test]
    fn the_size_is_a_header_page_and_the_audio() {
        assert_eq!(Geometry::STANDARD.bytes(), 266_240);
        assert_eq!(frames_in(TARGET_LEAD_MS, 48_000), 720);
        assert_eq!(frames_in(FADE_MS, 44_100), 221);
    }

    #[test]
    fn the_header_matches_the_golden_values() {
        // Section 13.4: after 10 s with a 48 kHz mono microphone, the writer 15 ms ahead.
        let (s, r) = standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        r.store64(at::WRITE, 480_720, Ordering::Relaxed);
        r.store32(at::MIC_RATE, 48_000, Ordering::Relaxed);
        r.store32(at::MIC_CHANNELS, 1, Ordering::Relaxed);
        r.store64(at::READ, 480_000, Ordering::Relaxed);
        assert_eq!(s.bytes(0, 32), hex("43 44 4D 58  01 00  00 10  00 10 00 00  00 80 00 00  02 00 00 00  01 00 00 00  80 BB 00 00  01 00 00 00"));
        assert_eq!(s.bytes(64, 8), hex("D0 55 07 00 00 00 00 00"));
        assert_eq!(s.bytes(72, 8), hex("80 BB 00 00  01 00 00 00"));
        assert_eq!(s.bytes(128, 8), hex("00 53 07 00 00 00 00 00"));
        assert_eq!(w.fill(), 720, "15 ms");
        assert_eq!(w.microphone(), Some((48_000, 1)));
    }

    #[test]
    fn every_creators_field_is_checked() {
        let (_s, r) = standard();
        assert_eq!(check(&r), Ok(Geometry::STANDARD));
        let broken: [(usize, u32, Invalid); 7] = [
            (at::MAGIC, 0x584D_4444, Invalid::Magic),
            (at::VERSION, 2 | (HEADER_SIZE << 16), Invalid::Version),
            (at::VERSION, 1 | (2048 << 16), Invalid::HeaderSize),
            (at::AUDIO, 8192, Invalid::AudioOffset),
            (at::CAPACITY, 3000, Invalid::Capacity),
            (at::CHANNELS, 3, Invalid::Channels),
            (at::FORMAT, 2, Invalid::Format),
        ];
        for (offset, value, why) in broken {
            let (_s, r) = standard();
            r.store32(offset, value, Ordering::Relaxed);
            assert_eq!(check(&r), Err(why), "{why:?}");
        }
        for capacity in [2048, 131_072] {
            let (_s, r) = standard();
            r.store32(at::CAPACITY, capacity, Ordering::Relaxed);
            assert_eq!(check(&r), Err(Invalid::Capacity));
        }
        // A capacity the mapping can't hold.
        let (_s, r) = standard();
        r.store32(at::CAPACITY, 65_536, Ordering::Relaxed);
        assert_eq!(check(&r), Err(Invalid::Size));
        // A region shorter than the header isn't one.
        let mut tiny = Section::new(1024);
        // SAFETY: the vector lives through the call.
        assert!(unsafe { Region::new(tiny.0.as_mut_ptr().cast(), 1024) }.is_none());
        assert!(!create_header(&standard().1, 65_536), "too big for the section");
    }

    fn sine(n: u64, c: usize) -> f32 {
        ((n as f32) * 0.013 + c as f32 * 0.7).sin() * 0.25
    }

    /// Writes frames `from..to` of the test signal.
    fn produce(w: &Writer, from: u64, to: u64) {
        let frames: Vec<f32> = (from..to).flat_map(|n| [sine(n, 0), sine(n, 1)]).collect();
        assert_eq!(w.write(&frames) as u64, to - from);
    }

    #[test]
    fn the_reader_adds_what_the_writer_wrote_a_lead_later() {
        let (_s, r) = standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        let view = View::check(r).unwrap();
        let mut reader = Reader::new(7, 48_000, 2);
        let lead = reader.lead();
        // The writer keeps one lead ahead: silence first, then the signal.
        assert_eq!(w.write_silence(lead as usize), lead as usize);
        let mut produced = 0;
        let mut heard = Vec::new();
        for _ in 0..50 {
            produce(&w, produced, produced + 480);
            produced += 480;
            let mut block = vec![0.0f32; 480 * 2];
            let added = reader.add(Some(&view), &mut block);
            assert!(added.owner && !added.underrun && !added.jumped);
            heard.extend(block);
        }
        // After the fade, every frame is the signal one lead late.
        let fade = frames_in(FADE_MS, 48_000) as usize;
        for (f, pair) in heard.chunks(2).enumerate().skip(fade + lead as usize) {
            let n = f as u64 - lead;
            assert!((pair[0] - sine(n, 0)).abs() < 1e-6 && (pair[1] - sine(n, 1)).abs() < 1e-6, "frame {f}");
        }
        let stats = w.stats();
        assert_eq!((stats.read, stats.calls, stats.underruns, stats.jumps, stats.owner), (50 * 480, 50, 0, 0, 7));
        assert_eq!(w.fill(), lead);
        assert_eq!(w.microphone(), Some((48_000, 2)), "the owner reports the microphone");
    }

    #[test]
    fn the_fade_in_takes_five_milliseconds() {
        let (_s, r) = standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        let frames = vec![0.5f32; 2000 * 2];
        w.write(&frames);
        let view = View::check(r).unwrap();
        let mut reader = Reader::new(1, 48_000, 1);
        let mut block = vec![0.0f32; 480];
        reader.add(Some(&view), &mut block);
        let fade = frames_in(FADE_MS, 48_000) as usize;
        assert!((block[0] - 0.5 / fade as f32).abs() < 1e-6, "the first frame is the fade's first step");
        assert!(block.windows(2).take(fade - 1).all(|w| w[1] > w[0]), "rising");
        assert!(block[fade..].iter().all(|v| (*v - 0.5).abs() < 1e-6), "then full: (left + right) / 2");
    }

    #[test]
    fn without_a_ring_or_with_a_bad_one_the_microphone_passes_bit_identical() {
        let voice: Vec<f32> = (0..960).map(|i| ((i as f32) * 0.37).sin() * 0.95).collect();
        let mut reader = Reader::new(3, 48_000, 2);
        let mut block = voice.clone();
        assert_eq!(reader.add(None, &mut block), Added::default());
        assert_eq!(block, voice);
        let (_s, r) = standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        w.write(&vec![0.3f32; 4000]);
        let view = View::check(r).unwrap();
        // A header changed after mapping: another magic, a capacity, the channels.
        for (offset, value) in [(at::MAGIC, 0u32), (at::CAPACITY, 16_384), (at::CHANNELS, 1), (at::FORMAT, 7)] {
            let before = r.load32(offset, Ordering::Relaxed);
            r.store32(offset, value, Ordering::Relaxed);
            let mut block = voice.clone();
            assert!(!reader.add(Some(&view), &mut block).mixing);
            assert_eq!(block, voice, "offset {offset}");
            r.store32(offset, before, Ordering::Relaxed);
        }
        // Another rate than the microphone's: the writer hasn't caught up.
        w.set_rate(44_100);
        let mut block = voice.clone();
        reader.add(Some(&view), &mut block);
        assert_eq!(block, voice);
        // Nothing marked running: nothing added either.
        w.set_rate(48_000);
        w.set_flags(0);
        let mut block = voice.clone();
        assert!(!reader.add(Some(&view), &mut block).mixing);
        assert_eq!(block, voice);
    }

    #[test]
    fn a_writer_that_stands_still_for_twenty_calls_is_gone() {
        let (_s, r) = standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        w.write(&vec![0.2f32; 2000 * 2]);
        let view = View::check(r).unwrap();
        let mut reader = Reader::new(9, 48_000, 1);
        let voice = vec![0.05f32; 480];
        for _ in 0..30 {
            let mut block = voice.clone();
            reader.add(Some(&view), &mut block);
        }
        // The owner counts its calls while the writer counts as there: the call
        // that saw the position, then those without a move, up to the limit.
        assert_eq!(w.stats().calls, u64::from(STALE_CALLS));
        let mut block = voice.clone();
        assert_eq!(reader.add(Some(&view), &mut block), Added::default());
        assert_eq!(block, voice, "nothing added once gone");
        // It moves again: mixed again, faded in from silence.
        w.write(&vec![0.2f32; 480 * 2]);
        let mut block = vec![0.0f32; 480];
        assert!(reader.add(Some(&view), &mut block).mixing);
        assert!(block[0] > 0.0 && block[0] < 0.2 / 100.0);
        assert_eq!(w.stats().calls, u64::from(STALE_CALLS) + 1);
    }

    #[test]
    fn a_writer_far_ahead_or_behind_makes_the_reader_jump_back_to_one_lead() {
        let (_s, r) = standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        let view = View::check(r).unwrap();
        let mut reader = Reader::new(5, 48_000, 2);
        produce(&w, 0, 1000);
        let mut block = vec![0.0f32; 480 * 2];
        reader.add(Some(&view), &mut block);
        // Far more than four leads ahead.
        produce(&w, 1000, 1000 + 5000);
        let mut block = vec![0.0f32; 480 * 2];
        let added = reader.add(Some(&view), &mut block);
        assert!(added.jumped);
        assert_eq!(w.read_position(), w.write_position() - reader.lead() + 480);
        assert_eq!(w.stats().jumps, 1);
        // A writer behind the reader (it began anew): back to one lead behind it.
        r.store64(at::WRITE, 100, Ordering::Release);
        let mut block = vec![0.0f32; 480 * 2];
        let added = reader.add(Some(&view), &mut block);
        assert!(added.jumped && added.underrun);
        assert_eq!(w.stats().jumps, 2);
    }

    #[test]
    fn too_few_frames_are_an_underrun_and_the_rest_is_silence() {
        let (_s, r) = standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        w.write(&vec![0.4f32; 1200 * 2]);
        let view = View::check(r).unwrap();
        let mut reader = Reader::new(2, 48_000, 2);
        // The owner starts from the published position: two whole blocks.
        for _ in 0..2 {
            let mut block = vec![0.0f32; 480 * 2];
            assert!(!reader.add(Some(&view), &mut block).underrun);
        }
        let mut block = vec![0.0f32; 480 * 2];
        let added = reader.add(Some(&view), &mut block);
        assert!(added.underrun && added.mixing);
        assert_eq!(w.stats().underruns, 1);
        assert_eq!(w.fill(), 0);
        assert!((block[2 * 239] - 0.4).abs() < 1e-6, "240 frames");
        assert!(block[2 * 240..].iter().all(|v| *v == 0.0), "then nothing to fade out with");
    }

    #[test]
    fn a_second_instance_reads_privately_and_takes_over_from_a_silent_owner() {
        let (_s, r) = standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        let view = View::check(r).unwrap();
        let mut first = Reader::new(11, 48_000, 1);
        let mut second = Reader::new(22, 48_000, 1);
        let mut at_frame = 0;
        let step = |at_frame: &mut u64| {
            produce(&w, *at_frame, *at_frame + 480);
            *at_frame += 480;
        };
        produce(&w, 0, 720);
        at_frame += 720;
        for _ in 0..5 {
            step(&mut at_frame);
            assert!(first.add(Some(&view), &mut vec![0.0; 480]).owner);
            assert!(!second.add(Some(&view), &mut vec![0.0; 480]).owner);
        }
        assert_eq!(w.stats().owner, 11);
        assert_eq!(w.stats().calls, 5, "only the owner counts");
        // The owner stops (its stream ended without unlocking yet): after twenty
        // of the second's calls, the second owns the ring.
        let mut took = None;
        for call in 0..30 {
            step(&mut at_frame);
            if second.add(Some(&view), &mut vec![0.0; 480]).owner {
                took = Some(call);
                break;
            }
        }
        assert_eq!(took, Some(OWNER_CALLS as usize - 1));
        assert_eq!(w.stats().owner, 22);
        // The first gives it back only if it still holds it: it doesn't.
        first.release(&view);
        assert_eq!(w.stats().owner, 22);
        second.release(&view);
        assert_eq!(w.stats().owner, 0);
    }

    #[test]
    fn the_ring_maps_onto_one_two_or_more_channels() {
        let (_s, r) = standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        let frames: Vec<f32> = (0..3000).flat_map(|_| [0.2f32, 0.6]).collect();
        w.write(&frames);
        let view = View::check(r).unwrap();
        let fade = frames_in(FADE_MS, 48_000) as usize;
        let mut mono = Reader::new(1, 48_000, 1);
        let mut block = vec![0.0f32; 480];
        mono.add(Some(&view), &mut block);
        assert!((block[fade] - 0.4).abs() < 1e-6, "the average");
        let mut four = Reader::new(4, 48_000, 4);
        let mut block = vec![0.1f32; 480 * 4];
        four.add(Some(&view), &mut block);
        let frame = &block[fade * 4..fade * 4 + 4];
        assert!((frame[0] - 0.3).abs() < 1e-6 && (frame[1] - 0.7).abs() < 1e-6);
        assert_eq!(&frame[2..], &[0.1, 0.1], "the others get nothing");
    }

    #[test]
    fn the_sum_is_soft_clipped_only_while_mixing() {
        assert_eq!(soft_clip(0.5), 0.5);
        assert_eq!(soft_clip(-CLIP_KNEE), -CLIP_KNEE);
        assert!(soft_clip(3.0) <= 1.0 && soft_clip(3.0) > 0.99, "full scale at most");
        assert!(soft_clip(-3.0) >= -1.0);
        assert!(soft_clip(0.95) < 0.95 && soft_clip(0.95) > CLIP_KNEE);
        assert_eq!(soft_clip(f32::NAN), 0.0);
        let mut last = 0.0;
        for i in 0..2000 {
            let y = soft_clip(i as f32 * 0.002);
            assert!(y >= last, "monotonic");
            last = y;
        }
        // A loud voice without a mix stays as it is, past full scale too.
        let mut reader = Reader::new(1, 48_000, 1);
        let mut block = vec![1.4f32; 480];
        reader.add(None, &mut block);
        assert!(block.iter().all(|v| *v == 1.4));
    }

    #[test]
    fn the_writer_keeps_its_margin_and_the_reader_ignores_wild_samples() {
        let (_s, r) = standard();
        let w = Writer::attach(r).unwrap();
        assert_eq!(w.room(), u64::from(CAPACITY) - WRITE_MARGIN);
        let lots = vec![0.1f32; 40_000 * 2];
        assert_eq!(w.write(&lots) as u64, u64::from(CAPACITY) - WRITE_MARGIN);
        assert_eq!(w.write(&lots), 0, "full until the reader moves");
        // Samples that aren't numbers, or absurdly loud, are silence to the reader.
        let (_s, r) = standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        w.write(&[f32::NAN, f32::INFINITY].repeat(2000));
        w.write(&[1e9f32, -1e9].repeat(2000));
        let view = View::check(r).unwrap();
        let mut reader = Reader::new(1, 48_000, 2);
        let mut block = vec![0.0f32; 480 * 2];
        reader.add(Some(&view), &mut block);
        assert!(block.iter().all(|v| *v == 0.0));
    }
}
