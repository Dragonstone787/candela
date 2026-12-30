//! The load's arithmetic, as the CPU computes it: the same steps the compute
//! shader runs (`shader.rs` builds it from these constants), so the CPU can
//! recompute any job's integer result exactly.
//!
//! One invocation runs one *job* in one of two *copies*: invocation `g` of a
//! dispatch of `jobs` jobs runs copy `g / jobs`, job `g % jobs`, so the two copies of
//! a job sit `jobs` invocations apart, in different workgroups and so on different
//! compute units (description 5.2: "work scheduling spreads the two copies over
//! different SMs"). Each job writes two words:
//!
//! - **the integer word**: a chain of bijective integer steps (multiply by an odd
//!   number and add, xor-shift, rotate), so a difference at any step can never be
//!   lost again (description 5.2); with memory traffic on, every fourth step also
//!   reads a word of the large memory buffer at a scrambled address and folds in
//!   its difference from the pattern written there (zero while memory holds). The
//!   CPU recomputes this word exactly ([`int_chain`]).
//! - **the float word**: four logistic-map chains (`x = r·x·(1−x)`, `r` in
//!   3.92–3.99: bounded in (0, 1) and chaotic, so a difference grows instead of
//!   dying out, description 5.2) keep the float units busy; the raw bits of each
//!   chain go into a second integer chain on every step. Float rounding may differ
//!   between drivers (contraction, description 5.2), so this word is checked
//!   against the same pipeline's own first result on the same card, taken twice
//!   and compared (description 7.1 step 4), never against the CPU.
//!
//! Both words are xored with a word made from the dispatch's *tag* (a counter),
//! so a result left over from an earlier dispatch (work that never ran) can't pass
//! for a new one.

use serde::{Deserialize, Serialize};

/// Invocations per workgroup.
pub const GROUP: u32 = 64;
/// Words at the start of each result buffer for the memory check's counters
/// (word 0: wrong words, word 1: every wrong bit, or-ed).
pub const STATS_WORDS: usize = 16;
/// Words each job writes.
pub const WORDS_PER_JOB: usize = 2;
/// How many float chains each job runs.
pub const FLOAT_CHAINS: u32 = 4;
/// Every this many steps (a power of two), a step reads the memory buffer while
/// memory traffic is on.
pub const GATHER_EVERY: u32 = 4;

/// `mode`: the compute jobs.
pub const MODE_COMPUTE: u32 = 0;
/// `mode`: write the memory pattern of `pass` over the whole memory buffer.
pub const MODE_FILL: u32 = 1;
/// `mode`: read the memory buffer back and count the words that differ from the
/// pattern of `pass` (one atomic add per invocation, never per word, so a badly
/// failing card can't stall the dispatch into a reset: description 5.1, A).
pub const MODE_VERIFY: u32 = 2;

/// The golden ratio's 32 bits: spreads counters over the word.
pub const GOLD: u32 = 0x9E37_79B9;
/// Mixed into the seed before it seeds the jobs.
pub const SEED_SALT: u32 = 0x632B_E5AB;
/// The float-mix chain's start, from the integer chain's.
pub const MIX_SALT: u32 = 0x85EB_CA6B;
/// The integer chain's multiplier (odd: a bijection modulo 2³²).
pub const CHAIN_MUL: u32 = 0x2C1B_3C6D;
/// The float-mix chain's multiplier (odd).
pub const MIX_MUL: u32 = 0x0100_0193;
/// Per float chain, xored into its start word.
pub const CHAIN_SALT: u32 = 0x27D4_EB2F;
/// Added to the tag's word.
pub const TAG_SALT: u32 = 0x7F4A_7C15;
/// The memory address hash's multiplier for the job.
pub const ADDR_MUL: u32 = 0x0100_0193;

/// The push constants every dispatch gets: twelve 32-bit words, in this order
/// (the shader's `Params` block, offsets 0, 4, …, 44).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Push {
    pub mode: u32,
    /// Jobs in this dispatch (compute).
    pub jobs: u32,
    /// Jobs the result buffer has room for: copy 1's results start there.
    pub capacity: u32,
    /// Steps per job.
    pub iters: u32,
    pub seed: u32,
    pub tag: u32,
    /// Memory traffic on (1) or off (0).
    pub gather: u32,
    /// The memory pattern's pass number.
    pub pass: u32,
    /// Memory buffer words − 1 (a power of two − 1).
    pub mask: u32,
    /// Test only: 0, or job + 1 whose copy 1 gets one bit flipped (compute), or
    /// any value to count one wrong word (verify). Never set outside tests and
    /// the worker's `--inject-flip`.
    pub flip: u32,
    /// Invocations in a fill or verify dispatch (the grid's stride).
    pub threads: u32,
    /// Memory buffer words (fill, verify).
    pub words: u32,
}

impl Push {
    /// The words as the shader reads them.
    pub fn words(&self) -> [u32; 12] {
        [
            self.mode,
            self.jobs,
            self.capacity,
            self.iters,
            self.seed,
            self.tag,
            self.gather,
            self.pass,
            self.mask,
            self.flip,
            self.threads,
            self.words,
        ]
    }

    /// Bytes of the push constants.
    pub const SIZE: u32 = 48;
}

/// A 32-bit integer hash (xor-shift and multiply rounds): every input bit moves
/// every output bit. Used for seeds, addresses and the memory pattern.
pub fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

/// The seed as the jobs use it.
pub fn seed_mix(seed: u32) -> u32 {
    hash32(seed.wrapping_add(SEED_SALT))
}

/// The memory pattern: what word `addr` holds after the fill of pass `pass`. It
/// depends on the address and the pass, and every other pass inverts every bit
/// (description 5.1, A and B), so neither a cache nor a stuck bit can pass it.
pub fn pattern(addr: u32, pass: u32) -> u32 {
    let p = hash32(addr ^ pass.wrapping_mul(GOLD));
    if pass & 1 == 1 { !p } else { p }
}

/// The memory word step `k` of job `job` reads (`mask`: words − 1).
pub fn gather_addr(job: u32, k: u32, mixed_seed: u32, mask: u32) -> u32 {
    hash32(job.wrapping_mul(ADDR_MUL).wrapping_add(k) ^ mixed_seed) & mask
}

/// The integer chain's start for job `job`.
pub fn chain_start(job: u32, mixed_seed: u32) -> u32 {
    hash32(job ^ mixed_seed)
}

/// One step of the integer chain: a bijection of `h` for every `k`.
pub fn chain_step(h: u32, k: u32) -> u32 {
    let h = h.wrapping_mul(CHAIN_MUL).wrapping_add(k);
    let h = h ^ (h >> 15);
    h.rotate_left(7)
}

/// Job `job`'s integer word, untagged, with memory intact: what the shader
/// writes for it (xor the tag's word). With memory traffic on, the shader folds
/// `mem[a] ^ pattern(a, pass)` into the chain every [`GATHER_EVERY`] steps: zero
/// while memory holds, so the word is the same with traffic on or off.
pub fn int_chain(job: u32, seed: u32, iters: u32) -> u32 {
    let mut h = chain_start(job, seed_mix(seed));
    for k in 0..iters {
        h = chain_step(h, k);
    }
    h
}

/// The word every result of a dispatch with tag `tag` is xored with.
pub fn tag_word(tag: u32) -> u32 {
    tag.wrapping_mul(GOLD).wrapping_add(TAG_SALT)
}

/// Where job `job`'s word `word` of copy `copy` sits in a result buffer (after
/// the counters).
pub fn out_index(copy: u32, job: u32, capacity: u32, word: usize) -> usize {
    STATS_WORDS + (copy as usize * capacity as usize + job as usize) * WORDS_PER_JOB + word
}

/// Words a result buffer for `capacity` jobs holds.
pub fn out_words(capacity: u32) -> usize {
    STATS_WORDS + 2 * capacity as usize * WORDS_PER_JOB
}

/// Invocations a compute dispatch of `jobs` jobs runs (both copies).
pub fn compute_groups(jobs: u32) -> u32 {
    (2 * jobs).div_ceil(GROUP)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chain_step_is_a_bijection() {
        // Two different states never meet in one step (spot check over a range and
        // over high bits), so a difference is never lost.
        let mut seen = std::collections::HashSet::new();
        for h in 0..70_000u32 {
            assert!(seen.insert(chain_step(h, 5)));
        }
        // A single flipped bit anywhere stays a difference after many steps.
        for bit in 0..32 {
            let (mut a, mut b) = (0x1234_5678u32, 0x1234_5678u32 ^ (1 << bit));
            for k in 0..1000 {
                a = chain_step(a, k);
                b = chain_step(b, k);
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn the_pattern_depends_on_address_and_pass_and_inverts_every_other_pass() {
        assert_ne!(pattern(0, 0), pattern(1, 0));
        assert_ne!(pattern(7, 0), pattern(7, 2));
        // Odd passes are the inverse of what the same hash gives.
        assert_eq!(pattern(9, 1), !hash32(9 ^ GOLD));
        // No address holds the same word two passes in a row.
        assert!((0..4096).all(|a| pattern(a, 3) != pattern(a, 4)));
    }

    #[test]
    fn jobs_are_reproducible_and_differ_by_seed_and_job() {
        assert_eq!(int_chain(5, 1, 300), int_chain(5, 1, 300));
        assert_ne!(int_chain(5, 1, 300), int_chain(6, 1, 300));
        assert_ne!(int_chain(5, 1, 300), int_chain(5, 2, 300));
        assert!(gather_addr(5, 4, seed_mix(1), 1023) <= 1023);
    }

    #[test]
    fn the_push_constants_are_twelve_words() {
        assert_eq!(std::mem::size_of::<Push>() as u32, Push::SIZE);
        let p = Push { mode: 1, words: 12, ..Push::default() };
        assert_eq!(p.words()[0], 1);
        assert_eq!(p.words()[11], 12);
        assert_eq!(out_index(1, 0, 10, 1), STATS_WORDS + 21);
        assert_eq!(out_words(10), STATS_WORDS + 40);
        assert_eq!(compute_groups(32), 1);
        assert_eq!(compute_groups(33), 2);
    }
}
