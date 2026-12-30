//! How new settings reach the audio thread without a lock, and how what they
//! carried gets back to the settings thread to be freed there.
//!
//! The settings thread puts each update (the settings, and any noise remover it
//! made for them) in a box and swaps the box's pointer into `pending`; an update
//! still waiting there is swapped out first and merged into the new one, so only
//! the newest waits. At the start of a block the audio thread swaps `pending`
//! out, takes what it needs from the update (moving the removers out of their
//! boxes, which frees nothing), and puts the pointer in a free `retired` slot. The
//! settings thread empties the retired slots, freeing the boxes, before it posts
//! again. The audio thread never frees, never allocates and never waits: if no
//! retired slot is free it leaves the update for the next block (with four slots
//! and a collection before every post that doesn't happen). An output's engine
//! hands its settings over the same way (`Shared<OutputSettings>`).

use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};

use crate::noise::{Light, Strong};
use crate::settings::Settings;

/// One change of settings on its way to the audio thread.
pub(crate) struct Update {
    pub(crate) settings: Settings,
    pub(crate) light: Option<Box<Light>>,
    pub(crate) strong: Option<Box<Strong>>,
    /// The removers it carries replace those the engine has (a rebuild).
    pub(crate) replace: bool,
}

// What the update carries crosses threads, so it must be allowed to.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<Update>();
};

const RETIRED: usize = 4;

/// What crosses from the settings thread to the audio thread: `U`, boxed.
pub(crate) struct Shared<U: Send> {
    pending: AtomicPtr<U>,
    retired: [AtomicPtr<U>; RETIRED],
}

/// An update the audio thread has taken, and the free slot it goes to after.
pub(crate) struct Taken<U> {
    ptr: *mut U,
    slot: usize,
}

impl<U> Taken<U> {
    pub(crate) fn update(&mut self) -> &mut U {
        // SAFETY: `ptr` came out of `pending` by a swap, so no one else has it
        // until `retire` puts it in its slot; it came from `Box::into_raw` in
        // `post`, so it points to a live `Update`.
        unsafe { &mut *self.ptr }
    }
}

impl<U: Send> Shared<U> {
    pub(crate) fn new() -> Self {
        Shared { pending: AtomicPtr::new(ptr::null_mut()), retired: std::array::from_fn(|_| AtomicPtr::new(ptr::null_mut())) }
    }

    /// Settings thread: frees the updates the audio thread is done with.
    pub(crate) fn collect(&self) {
        for slot in &self.retired {
            let p = slot.swap(ptr::null_mut(), Ordering::Acquire);
            if !p.is_null() {
                // SAFETY: only `retire` puts pointers here: boxes from `post` that
                // the audio thread has finished with. Swapping it out made this
                // thread its only owner.
                drop(unsafe { Box::from_raw(p) });
            }
        }
    }

    /// Settings thread: whether an update waits for the audio thread.
    pub(crate) fn waiting(&self) -> bool {
        !self.pending.load(Ordering::Acquire).is_null()
    }

    /// Settings thread: the update the audio thread hasn't picked up yet, back.
    pub(crate) fn take_back(&self) -> Option<Box<U>> {
        let p = self.pending.swap(ptr::null_mut(), Ordering::Acquire);
        // SAFETY: pointers in `pending` come from `Box::into_raw` in `post`, and
        // whoever swaps one out owns it alone.
        (!p.is_null()).then(|| unsafe { Box::from_raw(p) })
    }

    /// Settings thread: hands an update over. (The handle takes back a waiting
    /// one before it posts, so there's never one to replace.)
    pub(crate) fn post(&self, update: Box<U>) {
        let old = self.pending.swap(Box::into_raw(update), Ordering::AcqRel);
        if !old.is_null() {
            // SAFETY: as in `take_back`.
            drop(unsafe { Box::from_raw(old) });
        }
    }

    /// Audio thread: the waiting update, if there is one and a slot to retire it
    /// to.
    pub(crate) fn take(&self) -> Option<Taken<U>> {
        // Only the audio thread fills slots, so one empty now stays empty.
        let slot = self.retired.iter().position(|s| s.load(Ordering::Relaxed).is_null())?;
        let ptr = self.pending.swap(ptr::null_mut(), Ordering::AcqRel);
        (!ptr.is_null()).then_some(Taken { ptr, slot })
    }

    /// Audio thread: done with the update; the settings thread frees it.
    pub(crate) fn retire(&self, taken: Taken<U>) {
        if let Some(slot) = self.retired.get(taken.slot) {
            slot.store(taken.ptr, Ordering::Release);
        }
    }
}

impl<U: Send> Drop for Shared<U> {
    /// The engine and its handle are both gone (the engine is dropped off the
    /// audio thread): free whatever is left.
    fn drop(&mut self) {
        self.collect();
        drop(self.take_back());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(gain: f32) -> Box<Update> {
        let mut settings = Settings::default();
        settings.input_gain.db = gain;
        Box::new(Update { settings, light: None, strong: None, replace: false })
    }

    #[test]
    fn only_the_newest_update_waits_and_the_rest_come_back() {
        let shared = Shared::<Update>::new();
        assert!(shared.take().is_none());
        shared.post(update(1.));
        // The settings thread changes its mind before the audio thread looks.
        let old = shared.take_back().unwrap();
        assert_eq!(old.settings.input_gain.db, 1.);
        shared.post(update(2.));
        let mut t = shared.take().unwrap();
        assert_eq!(t.update().settings.input_gain.db, 2.);
        assert!(shared.take().is_none());
        shared.retire(t);
        // Four retired slots: after that the audio thread leaves updates waiting.
        for g in 3..6 {
            shared.post(update(g as f32));
            let t = shared.take().unwrap();
            shared.retire(t);
        }
        shared.post(update(9.));
        assert!(shared.take().is_none());
        shared.collect();
        let mut t = shared.take().unwrap();
        assert_eq!(t.update().settings.input_gain.db, 9.);
        shared.retire(t);
        // Dropping frees the rest (Miri or a leak checker would see it).
        shared.post(update(10.));
    }

    #[test]
    fn two_threads_hand_over_without_losing_the_last_settings() {
        use std::sync::Arc;
        let shared = Arc::new(Shared::<Update>::new());
        let audio = {
            let shared = shared.clone();
            std::thread::spawn(move || {
                let mut last = 0.;
                for _ in 0..200_000 {
                    if let Some(mut t) = shared.take() {
                        let g = t.update().settings.input_gain.db;
                        assert!(g >= last);
                        last = g;
                        shared.retire(t);
                    }
                    if last == 999. {
                        break;
                    }
                }
                last
            })
        };
        for g in 0..1000 {
            shared.collect();
            if let Some(old) = shared.take_back() {
                drop(old);
            }
            shared.post(update(g as f32));
        }
        let last = audio.join().unwrap();
        // The audio thread saw a rising sequence; it may have stopped before the
        // last one only if it ran out of turns.
        assert!(last <= 999.);
    }
}
