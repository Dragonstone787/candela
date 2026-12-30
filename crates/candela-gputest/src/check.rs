//! The checker: decides whether a dispatch's results are right, bit for bit.
//!
//! - **The reference** for a seed is taken once per run (description 7.1 step 4):
//!   the full grid runs twice; both runs, and both copies within each, must agree
//!   bit for bit, and the integer words at sample positions must equal the CPU's
//!   own result (description 5.1, C's twelve positions plus a few random ones).
//!   A reference that fails any of that is itself a wrong result.
//! - **Every dispatch** is then compared whole, every word of both copies, with
//!   the reference (description 5.2: "a sampled check misses errors"). A word that
//!   differs counts; so does a job whose two copies differ from each other.
//! - **The memory check** reads the counters the verify dispatch left: how many
//!   words differed from the pattern and every bit that was wrong.

use crate::kernel::{self, STATS_WORDS, WORDS_PER_JOB};
use crate::rng::Rng;
use serde::{Deserialize, Serialize};

/// What went wrong, counted. All zero: nothing wrong.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Errors {
    /// Result words that differ from the reference.
    pub wrong_words: u64,
    /// Jobs whose two copies came out different.
    pub copies_differ: u64,
    /// Memory words that didn't hold their pattern.
    pub memory_words: u64,
    /// Words of rendered or traced pictures that differ from the card's own
    /// reference picture (`scene.rs`).
    #[serde(default)]
    pub frame_words: u64,
    /// Every bit that was wrong in a result or memory word, or-ed together.
    pub bits: u32,
    /// The reference didn't repeat or didn't match the CPU.
    pub reference: u64,
    /// The first wrong result, in words.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub first: Option<String>,
}

impl Errors {
    /// Anything wrong at all.
    pub fn any(&self) -> bool {
        self.count() > 0
    }

    /// One number for "errors so far".
    pub fn count(&self) -> u64 {
        self.wrong_words + self.memory_words + self.frame_words + self.reference
    }

    pub fn add(&mut self, other: &Errors) {
        self.wrong_words += other.wrong_words;
        self.copies_differ += other.copies_differ;
        self.memory_words += other.memory_words;
        self.frame_words += other.frame_words;
        self.bits |= other.bits;
        self.reference += other.reference;
        if self.first.is_none() {
            self.first.clone_from(&other.first);
        }
    }
}

/// The CPU's check positions for a grid of `capacity` jobs: C's fixed ones (0, 1,
/// 2, 7, 31, 255, 1023, 4095, a quarter, half, three quarters, the last) that fit,
/// and `extra` random ones.
pub fn sample_jobs(capacity: u32, extra: usize, rng: &mut Rng) -> Vec<u32> {
    let n = capacity.max(1);
    let mut out: Vec<u32> = [0, 1, 2, 7, 31, 255, 1023, 4095, n / 4, n / 2, 3 * (n / 4), n - 1]
        .into_iter()
        .filter(|&j| j < n)
        .collect();
    out.extend((0..extra).map(|_| rng.below(u64::from(n)) as u32));
    out.sort_unstable();
    out.dedup();
    out
}

/// One job's two words for one copy, untagged.
fn job_words(out: &[u32], copy: u32, job: u32, capacity: u32, tag_word: u32) -> [u32; 2] {
    [
        out[kernel::out_index(copy, job, capacity, 0)] ^ tag_word,
        out[kernel::out_index(copy, job, capacity, 1)] ^ tag_word,
    ]
}

/// Takes the reference from two full runs of the same seed (`a` with tag `tag_a`,
/// `b` with `tag_b`): copy 0's words, untagged, two per job. Refuses when the runs
/// or the copies disagree, or an integer word at a sample position isn't the CPU's
/// (`cpu`: job and its integer word).
pub fn take_reference(
    a: &[u32],
    tag_a: u32,
    b: &[u32],
    tag_b: u32,
    capacity: u32,
    cpu: &[(u32, u32)],
) -> Result<Vec<u32>, Errors> {
    let (ta, tb) = (kernel::tag_word(tag_a), kernel::tag_word(tag_b));
    let mut errors = Errors::default();
    let mut reference = Vec::with_capacity(capacity as usize * WORDS_PER_JOB);
    for job in 0..capacity {
        let a0 = job_words(a, 0, job, capacity, ta);
        let a1 = job_words(a, 1, job, capacity, ta);
        let b0 = job_words(b, 0, job, capacity, tb);
        let b1 = job_words(b, 1, job, capacity, tb);
        for w in 0..WORDS_PER_JOB {
            let bad = [a1[w], b0[w], b1[w]].iter().filter(|&&x| x != a0[w]).count() as u64;
            if bad > 0 {
                errors.reference += bad;
                errors.bits |= (a0[w] ^ a1[w]) | (a0[w] ^ b0[w]) | (a0[w] ^ b1[w]);
                if errors.first.is_none() {
                    errors.first = Some(format!(
                        "reference: job {job} word {w}: {:08x} {:08x} {:08x} {:08x}",
                        a0[w], a1[w], b0[w], b1[w]
                    ));
                }
            }
        }
        reference.extend_from_slice(&a0);
    }
    for &(job, want) in cpu {
        let got = reference[job as usize * WORDS_PER_JOB];
        if got != want {
            errors.reference += 1;
            errors.bits |= got ^ want;
            if errors.first.is_none() {
                errors.first = Some(format!("job {job}: the card {got:08x}, the CPU {want:08x}"));
            }
        }
    }
    if errors.any() { Err(errors) } else { Ok(reference) }
}

/// Compares a dispatch's results (`out`: the whole result buffer, counters
/// first) for its first `jobs` jobs, both copies, with `reference`.
pub fn check(out: &[u32], jobs: u32, capacity: u32, tag: u32, reference: &[u32]) -> Errors {
    let t = kernel::tag_word(tag);
    let mut e = Errors::default();
    for job in 0..jobs.min(capacity) {
        let want = &reference[job as usize * WORDS_PER_JOB..(job as usize + 1) * WORDS_PER_JOB];
        let c0 = job_words(out, 0, job, capacity, t);
        let c1 = job_words(out, 1, job, capacity, t);
        if c0 != c1 {
            e.copies_differ += 1;
        }
        for (copy, got) in [c0, c1].iter().enumerate() {
            for w in 0..WORDS_PER_JOB {
                if got[w] != want[w] {
                    e.wrong_words += 1;
                    e.bits |= got[w] ^ want[w];
                    if e.first.is_none() {
                        e.first = Some(format!(
                            "job {job} copy {copy} word {w}: {:08x}, should be {:08x}",
                            got[w], want[w]
                        ));
                    }
                }
            }
        }
    }
    e
}

/// What a verify dispatch counted (the counters at the start of its buffer).
pub fn memory_counters(out: &[u32]) -> Errors {
    let wrong = u64::from(out[0]);
    Errors {
        memory_words: wrong,
        bits: if wrong > 0 { out[1] } else { 0 },
        first: (wrong > 0).then(|| format!("memory: {wrong} words wrong, bits {:08x}", out[1])),
        ..Errors::default()
    }
}

/// Clears the counters before a verify dispatch.
pub fn clear_counters(out: &mut [u32]) {
    out[..STATS_WORDS].fill(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::{Push, int_chain, out_index, out_words, tag_word};

    /// What a correct card writes: the CPU's twin of the shader, with a float word
    /// that is any fixed function of the job (the CPU can't know the real one).
    fn simulate(p: &Push) -> Vec<u32> {
        let mut out = vec![0u32; out_words(p.capacity)];
        let t = tag_word(p.tag);
        for copy in 0..2 {
            for job in 0..p.jobs {
                out[out_index(copy, job, p.capacity, 0)] = int_chain(job, p.seed, p.iters) ^ t;
                out[out_index(copy, job, p.capacity, 1)] = kernel::hash32(job ^ 0x5555) ^ t;
            }
        }
        out
    }

    fn reference_for(p: &Push) -> Vec<u32> {
        let a = simulate(&Push { tag: 1, jobs: p.capacity, ..*p });
        let b = simulate(&Push { tag: 2, jobs: p.capacity, ..*p });
        let cpu: Vec<(u32, u32)> = sample_jobs(p.capacity, 4, &mut Rng::new(3))
            .into_iter()
            .map(|j| (j, int_chain(j, p.seed, p.iters)))
            .collect();
        take_reference(&a, 1, &b, 2, p.capacity, &cpu).expect("a correct card's reference")
    }

    const P: Push = Push { mode: 0, jobs: 200, capacity: 256, iters: 64, seed: 9, tag: 77, gather: 0, pass: 0, mask: 0, flip: 0, threads: 0, words: 0 };

    #[test]
    fn a_correct_dispatch_passes() {
        let r = reference_for(&P);
        let e = check(&simulate(&P), P.jobs, P.capacity, P.tag, &r);
        assert_eq!(e, Errors::default());
        assert!(!e.any());
    }

    #[test]
    fn every_injected_bit_flip_is_caught() {
        let r = reference_for(&P);
        let good = simulate(&P);
        // A flip in any word of any job and copy that ran, at any bit.
        for job in [0, 1, 63, 64, 127, 199] {
            for copy in 0..2 {
                for word in 0..2 {
                    for bit in [0, 13, 31] {
                        let mut out = good.clone();
                        out[out_index(copy, job, P.capacity, word)] ^= 1 << bit;
                        let e = check(&out, P.jobs, P.capacity, P.tag, &r);
                        assert_eq!((e.wrong_words, e.copies_differ, e.bits), (1, 1, 1 << bit), "job {job} copy {copy} word {word} bit {bit}");
                        assert!(e.any() && e.first.is_some());
                    }
                }
            }
        }
    }

    #[test]
    fn the_same_error_in_both_copies_is_caught_too() {
        let r = reference_for(&P);
        let mut out = simulate(&P);
        out[out_index(0, 5, P.capacity, 0)] ^= 4;
        out[out_index(1, 5, P.capacity, 0)] ^= 4;
        let e = check(&out, P.jobs, P.capacity, P.tag, &r);
        assert_eq!((e.wrong_words, e.copies_differ), (2, 0));
    }

    #[test]
    fn results_left_from_an_earlier_dispatch_dont_pass() {
        // The work never ran: the buffer still holds the last dispatch's results.
        let r = reference_for(&P);
        let stale = simulate(&Push { tag: P.tag - 1, ..P });
        let e = check(&stale, P.jobs, P.capacity, P.tag, &r);
        assert_eq!(e.wrong_words, u64::from(P.jobs) * 4);
    }

    #[test]
    fn a_reference_that_doesnt_repeat_or_disagrees_with_the_cpu_is_refused() {
        let full = Push { jobs: P.capacity, ..P };
        let a = simulate(&Push { tag: 1, ..full });
        let mut b = simulate(&Push { tag: 2, ..full });
        b[out_index(1, 100, P.capacity, 1)] ^= 0x100;
        let e = take_reference(&a, 1, &b, 2, P.capacity, &[]).unwrap_err();
        assert_eq!((e.reference, e.bits), (1, 0x100));
        // Both runs agree, but the integer word isn't what the CPU computes.
        let b = simulate(&Push { tag: 2, ..full });
        let cpu = [(7, int_chain(7, P.seed, P.iters) ^ 1)];
        assert_eq!(take_reference(&a, 1, &b, 2, P.capacity, &cpu).unwrap_err().reference, 1);
    }

    #[test]
    fn sample_positions_fit_the_grid() {
        let s = sample_jobs(5000, 4, &mut Rng::new(1));
        assert!(s.contains(&0) && s.contains(&4095) && s.contains(&4999) && s.contains(&2500));
        assert!(s.iter().all(|&j| j < 5000));
        assert_eq!(sample_jobs(8, 0, &mut Rng::new(1)), vec![0, 1, 2, 4, 6, 7]);
    }

    #[test]
    fn memory_counters_say_how_many_words_and_which_bits() {
        let mut out = vec![0u32; STATS_WORDS];
        assert!(!memory_counters(&out).any());
        out[0] = 3;
        out[1] = 0x81;
        let e = memory_counters(&out);
        assert_eq!((e.memory_words, e.bits, e.count()), (3, 0x81, 3));
        clear_counters(&mut out);
        assert!(!memory_counters(&out).any());
    }
}
