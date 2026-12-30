//! The full-power load: a compute shader meant to take the card to its power
//! limit, where a demanding game takes it too, with every result checked.
//!
//! What draws power, from what vendors and studies publish: many independent
//! single-precision multiply-adds at once, as in the matrix products NVIDIA's own
//! power diagnostic and FIRESTARTER use, with memory traffic on top; and operands
//! whose bits change from one operation to the next (`docs/protocols/
//! gpu-stability-testing.md`, 9.5). The other compute load (`shader.rs`) has one
//! serial integer chain and four float chains whose bits are mixed on every step,
//! which leaves most of a card's float units idle, and reads single words
//! at random, which stalls the cores.
//!
//! One invocation runs one job in one of two copies, exactly as in `kernel.rs`,
//! and writes the same two words:
//!
//! - **the integer word**: [`crate::kernel::int_chain`], one step per round, which
//!   the CPU recomputes; the difference of every word of memory read from its
//!   pattern is folded in (zero while memory holds);
//! - **the float word**: the bits of [`Mix::chains`] independent chains of
//!   `x = x·x + c` (`c` in −1.98…−1.88: bounded in −2…2 and chaotic, the
//!   logistic map in another form, so a difference grows instead of dying out),
//!   one multiply-add per step, folded in after each round of [`Mix::unroll`]
//!   steps. It is checked against the card's own reference, as the other
//!   load's float word is.
//!
//! Memory is read in blocks at scrambled places, a workgroup's invocations side by
//! side in one block, so whole cache lines stream in and the cores don't wait.
//!
//! Which mix draws the most differs from card to card, so there are several
//! ([`MIXES`]); the service tries each for a moment and keeps the one the card
//! draws the most with.

use crate::kernel::GROUP;

/// `mode` of the push constants: the full-power jobs of mix `mode − MODE_POWER`.
pub const MODE_POWER: u32 = 16;

/// One make-up of the load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mix {
    /// Independent float chains per job.
    pub chains: u32,
    /// Steps of every chain per round.
    pub unroll: u32,
    /// Memory words a job reads per round.
    pub reads: u32,
}

impl Mix {
    /// Multiply-adds per job and round.
    pub fn fmas(&self) -> u32 {
        self.chains * self.unroll
    }
}

/// The mixes, by number: from many memory reads to few, each with twice the
/// multiply-adds per word read of the one before (16 to 256). Which ones reach a
/// card's limit depends on how many cores it has for its memory, so the row covers
/// cards from an RTX 3090 (about 70 multiply-adds per word its memory delivers) to
/// an RTX 4090 (about 180).
pub const MIXES: [Mix; 5] = [
    Mix { chains: 2, unroll: 8, reads: 1 },
    Mix { chains: 4, unroll: 8, reads: 1 },
    Mix { chains: 16, unroll: 8, reads: 2 },
    Mix { chains: 16, unroll: 8, reads: 1 },
    Mix { chains: 16, unroll: 16, reads: 1 },
];

/// The mix that runs where the card's power can't be read: the middle one.
pub const UNREAD: usize = 2;

/// Words of one block of memory: what a workgroup reads side by side at most, per
/// round. The buffer is a power of two of them.
pub const BLOCK_WORDS: u32 = GROUP * 4;

/// The mix to load a card with: `tried` is each mix's power (W) and core clock
/// (MHz) as read. The highest power decides. At its power limit a card draws the
/// same with every mix that gets there, and clocks lower the denser the mix is;
/// of those within 2 % of the highest power it is the one with the highest clock,
/// since games at the limit run at high clocks too, and a clock offset or a
/// lowered voltage fails there first. `None` without a power reading.
pub fn choose(tried: &[(usize, Option<f64>, Option<f64>)]) -> Option<usize> {
    let most = tried.iter().filter_map(|t| t.1).max_by(f64::total_cmp)?;
    tried
        .iter()
        .filter(|t| t.1.is_some_and(|w| w >= most * 0.98))
        .max_by(|a, b| a.2.unwrap_or(0.0).total_cmp(&b.2.unwrap_or(0.0)).then(b.0.cmp(&a.0)))
        .map(|t| t.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mix_reads_within_its_block() {
        for m in MIXES {
            assert!(m.reads >= 1 && m.reads * GROUP <= BLOCK_WORDS, "{m:?}");
        }
        assert!(BLOCK_WORDS.is_power_of_two());
        let per_word: Vec<u32> = MIXES.iter().map(|m| m.fmas() / m.reads).collect();
        assert_eq!(per_word, [16, 32, 64, 128, 256]);
        assert!(UNREAD < MIXES.len());
    }

    #[test]
    fn the_mix_is_the_one_at_the_limit_with_the_highest_clock() {
        // As read on an RTX 3090 (350 W): four at the limit, one held by its heat.
        let w = |i, w, mhz| (i, Some(w), Some(mhz));
        assert_eq!(choose(&[w(0, 347.0, 1625.0), w(1, 348.9, 1458.0), w(2, 346.0, 1376.0), w(3, 344.0, 1488.0), w(4, 326.3, 1507.0)]), Some(0));
        // Below the limit: the one that draws the most, whatever its clock.
        assert_eq!(choose(&[w(0, 410.0, 2840.0), w(1, 470.0, 2820.0), w(2, 380.0, 2850.0)]), Some(1));
        // The first of equals; a mix without a reading is no candidate; no reading
        // at all, no answer.
        assert_eq!(choose(&[(0, Some(300.0), None), (1, Some(300.0), None)]), Some(0));
        assert_eq!(choose(&[(0, None, Some(3000.0)), w(1, 200.0, 1500.0)]), Some(1));
        assert_eq!(choose(&[(0, None, None), (1, None, None)]), None);
        assert_eq!(choose(&[]), None);
    }
}
