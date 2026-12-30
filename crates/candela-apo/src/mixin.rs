//! The stream mix added to the microphone (docs/protocols/windows-audio-mixes.md,
//! sections 3.8 and 4.5), plain Rust, tested everywhere: the service mixes the
//! inputs the user chose into a ring of shared memory (`mixring.rs`), and the
//! capture plugin adds it to each block after its own effects ran, so noise
//! removal and the gate never act on music.
//!
//! - The plugin's mix thread (`mixmap.rs`, Windows) opens or makes the section,
//!   maps it, checks its header and publishes the mapping here ([`Shared::publish`]).
//! - The processing call ([`MixIn::run`]) takes whatever is published, adds the
//!   ring's frames ([`Reader::add`]) and marks that it used it while it does: the
//!   mix thread unmaps a mapping only after taking it back ([`Shared::withdraw`]),
//!   which waits until the processing call is out of it. The processing call
//!   itself never waits.
//! - Without a mapping, with a header that isn't right, or with a service that
//!   stopped writing, the microphone passes exactly as the effects left it.

use crate::mixring::{Reader, View};
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// What the mix thread and the processing call share, and what the status reads.
pub struct Shared {
    /// The mapping published to the processing call (a box of the mix thread's),
    /// null while there is none.
    view: AtomicPtr<View>,
    /// The processing call is using the mapping it loaded.
    busy: AtomicBool,
    /// This instance's token in the ring's owner field.
    pub token: u64,
    /// A mix is being added now.
    pub mixing: AtomicBool,
    /// The calls that found too few frames while a mix ran, and the jumps.
    pub underruns: AtomicU64,
    pub jumps: AtomicU64,
    /// Which way the mix thread reached the ring (`session`, `engine`, `none`; ""
    /// before it tried) and the last error, for the status.
    reach: Mutex<(&'static str, String)>,
    /// The engine's token in words, as the mix thread read it (open question 6).
    engine: Mutex<String>,
}

impl Shared {
    pub fn new(token: u64) -> Arc<Shared> {
        Arc::new(Shared {
            view: AtomicPtr::new(std::ptr::null_mut()),
            busy: AtomicBool::new(false),
            token: token.max(1),
            mixing: AtomicBool::new(false),
            underruns: AtomicU64::new(0),
            jumps: AtomicU64::new(0),
            reach: Mutex::new(("", String::new())),
            engine: Mutex::new(String::new()),
        })
    }

    /// The mix thread's report on the engine's token.
    pub fn set_engine(&self, text: &str) {
        text.clone_into(&mut self.engine.lock().unwrap_or_else(PoisonError::into_inner));
    }

    pub fn engine(&self) -> String {
        self.engine.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The mix thread's report: the step that reached the ring and the last error.
    pub fn set_reach(&self, route: &'static str, error: &str) {
        let mut r = self.reach.lock().unwrap_or_else(PoisonError::into_inner);
        r.0 = route;
        error.clone_into(&mut r.1);
    }

    pub fn reach(&self) -> (&'static str, String) {
        self.reach.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Hands `view` to the processing call; one published before must have been
    /// taken back first ([`Shared::withdraw`]): it is handed back here if not.
    pub fn publish(&self, view: Box<View>) -> Option<Box<View>> {
        let old = self.withdraw();
        self.view.store(Box::into_raw(view), Ordering::SeqCst);
        old
    }

    /// Whether a mapping is published.
    #[cfg(test)]
    pub fn published(&self) -> bool {
        !self.view.load(Ordering::SeqCst).is_null()
    }

    /// Takes the mapping back from the processing call, waiting (on the mix
    /// thread, a millisecond at a time) until the processing call is out of it;
    /// after this it may be unmapped.
    pub fn withdraw(&self) -> Option<Box<View>> {
        let old = self.view.swap(std::ptr::null_mut(), Ordering::SeqCst);
        if old.is_null() {
            return None;
        }
        while self.busy.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.mixing.store(false, Ordering::Relaxed);
        // SAFETY: made by `Box::into_raw` in `publish`, and no longer reachable
        // from the processing call (swapped out, and the call that held it left).
        Some(unsafe { Box::from_raw(old) })
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let old = *self.view.get_mut();
        if !old.is_null() {
            // SAFETY: as in `withdraw`; nobody else holds the shared state now.
            drop(unsafe { Box::from_raw(old) });
        }
    }
}

/// A random token for the owner field (never 0): the standard library's random
/// hash keys over the time and an address.
pub fn token() -> u64 {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    h.write_u128(now);
    h.write_usize(std::ptr::addr_of!(now) as usize);
    h.finish().max(1)
}

/// The processing call's end: the reader for this lock's format.
pub struct MixIn {
    shared: Arc<Shared>,
    reader: Reader,
}

impl MixIn {
    /// For a lock at `rate` with `channels` channels.
    pub fn new(shared: Arc<Shared>, rate: u32, channels: usize) -> MixIn {
        let reader = Reader::new(shared.token, rate, channels);
        MixIn { shared, reader }
    }

    /// Adds the stream mix to `block` (interleaved, the lock's channels), in
    /// place, if a ring is published and good; else leaves it as it is. Never
    /// waits, allocates or makes a system call.
    pub fn run(&mut self, block: &mut [f32]) {
        let s = &*self.shared;
        s.busy.store(true, Ordering::SeqCst);
        let published = s.view.load(Ordering::SeqCst);
        // SAFETY: a mapping published by the mix thread stays mapped while
        // `busy` is set after it was loaded (see `Shared::withdraw`).
        let view = unsafe { published.as_ref() };
        let added = self.reader.add(view, block);
        s.busy.store(false, Ordering::SeqCst);
        s.mixing.store(added.mixing, Ordering::Relaxed);
        if added.underrun && added.mixing {
            s.underruns.fetch_add(1, Ordering::Relaxed);
        }
        if added.jumped {
            s.jumps.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixring::{CAPACITY, FLAG_RUNNING, Geometry, Region, Writer, create_header};
    use crate::pipe::{Layout, Step, pipe};

    struct Section(Vec<u64>);

    impl Section {
        fn standard() -> (Section, Region) {
            let mut s = Section(vec![0; Geometry::STANDARD.bytes() / 8]);
            let len = s.0.len() * 8;
            // SAFETY: the vector outlives every use in the test.
            let r = unsafe { Region::new(s.0.as_mut_ptr().cast(), len) }.unwrap();
            assert!(create_header(&r, CAPACITY));
            (s, r)
        }
    }

    #[test]
    fn the_effects_output_passes_untouched_without_a_ring() {
        let shared = Shared::new(token());
        let mut mix = MixIn::new(Arc::clone(&shared), 48_000, 2);
        let voice: Vec<f32> = (0..960).map(|i| ((i as f32) * 0.11).sin() * 0.7).collect();
        let mut block = voice.clone();
        mix.run(&mut block);
        assert_eq!(block, voice, "bit-identical");
        assert!(!shared.mixing.load(Ordering::Relaxed));
    }

    #[test]
    fn a_published_ring_is_added_after_the_effects_and_taken_back_safely() {
        let (_s, r) = Section::standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        w.write(&vec![0.25f32; 4000 * 2]);
        let shared = Shared::new(42);
        let mut mix = MixIn::new(Arc::clone(&shared), 48_000, 1);
        assert!(shared.publish(Box::new(View::check(r).unwrap())).is_none());
        assert!(shared.published());
        // The effects' output first (here: the pipe with no effects, at its delay),
        // then the mix on top.
        let layout = Layout { rate: 48_000, channels: 1, max_frames: 480, engine_latency: 0 };
        let (mut front, mut back) = pipe(layout);
        struct Pass;
        impl crate::pipe::Effects for Pass {
            fn process(&mut self, _: &mut [f32]) {}
        }
        let mut block = vec![0.1f32; 480];
        front.run(&mut block);
        while let Step::Worked(_) = back.step(&mut [Pass]) {}
        mix.run(&mut block);
        assert!(shared.mixing.load(Ordering::Relaxed));
        assert!((block[479] - 0.25).abs() < 1e-6, "the voice is still in its delay: the mix alone");
        assert_eq!(w.stats().owner, 42);
        // Taken back: the processing call passes the sound again.
        let view = shared.withdraw().unwrap();
        assert!(!shared.published() && !shared.mixing.load(Ordering::Relaxed));
        let mut quiet = vec![0.1f32; 480];
        mix.run(&mut quiet);
        assert!(quiet.iter().all(|v| *v == 0.1));
        crate::mixring::release_owner(&view, shared.token);
        assert_eq!(w.stats().owner, 0);
    }

    #[test]
    fn the_mix_in_allocates_nothing() {
        let (_s, r) = Section::standard();
        let w = Writer::attach(r).unwrap();
        w.set_rate(48_000);
        w.set_flags(FLAG_RUNNING);
        let shared = Shared::new(7);
        shared.publish(Box::new(View::check(r).unwrap()));
        let mut mix = MixIn::new(Arc::clone(&shared), 48_000, 2);
        let mut count = 0;
        for round in 0..200 {
            // The writer misses now and then: underruns and fades run too.
            if round % 9 != 4 {
                w.write(&vec![0.2f32; 480 * 2]);
            }
            let mut block = vec![0.05f32; 480 * 2];
            count += crate::counting::counted(|| mix.run(&mut block));
        }
        assert_eq!(count, 0, "the processing call allocated");
        assert!(shared.underruns.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn tokens_differ_and_are_never_zero() {
        let (a, b) = (token(), token());
        assert!(a != 0 && b != 0 && a != b);
        assert_eq!(Shared::new(0).token, 1);
    }
}
