//! How much drawing one picture of the lights may take.
//!
//! Each animation keeps to its own limits, but a scene may have many that show at the
//! same moment, and a shape drags up to sixteen earlier moments behind it as its trail.
//! All of it is drawn in every frame, inside the engine's lock, so a scene made to be
//! heavy (a pack or a setup file may come from anyone) would stop the lights and keep
//! the website waiting. So what a picture takes is counted beforehand, in lights drawn:
//! [`Load`]. When everything that shows takes more than [`MOST`], trails are drawn from
//! fewer earlier moments; when it is too much even without them, the lowest ones are left
//! out until the rest fits, and an animation too heavy on its own goes without its lowest
//! tracks. None of the editor's presets takes more than a seventh of it over a thousand
//! lights.
//!
//! It is counted, not timed: the same scene looks the same on every PC, and nothing
//! flickers because something else kept the processor busy.

/// What a picture may take, in lights drawn by a plain motion (about 65 ns each on a PC
/// of 2024): some 7 ms.
pub const MOST: u64 = 100_000;
/// The most earlier moments a trail is drawn from.
pub const TRAIL: usize = 16;

/// What drawing something once takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Load {
    /// Without trails.
    pub plain: u64,
    /// One earlier moment of each trail.
    pub moment: u64,
}

impl std::ops::AddAssign for Load {
    fn add_assign(&mut self, o: Self) {
        self.plain = self.plain.saturating_add(o.plain);
        self.moment = self.moment.saturating_add(o.moment);
    }
}

impl std::iter::Sum for Load {
    fn sum<I: Iterator<Item = Self>>(all: I) -> Self {
        all.fold(Load::default(), |mut sum, l| {
            sum += l;
            sum
        })
    }
}

/// The room one picture has, shared out from the lowest thing drawn to the topmost.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// What must still be left out.
    excess: u64,
    /// What is still to come.
    left: u64,
    trail: usize,
}

impl Room {
    /// For a picture of everything in `all`, each of which asks for its place with
    /// [`Room::take`] afterwards, the lowest first.
    pub fn of(all: impl Iterator<Item = Load>) -> Self {
        Room::within(MOST, all.sum())
    }

    /// The same with room for `most` and everything together taking `all`.
    pub fn within(most: u64, all: Load) -> Self {
        let trail = match most.saturating_sub(all.plain).checked_div(all.moment) {
            Some(n) => n.min(TRAIL as u64) as usize,
            None => TRAIL,
        };
        Room { excess: all.plain.saturating_sub(most), left: all.plain, trail }
    }

    /// Whether something taking `load` is drawn, and from how many earlier moments its
    /// trails are at most. The topmost always is, whatever it takes: an animation has left
    /// out what is too much on its own before (see [`super::Placed::new`]).
    pub fn take(&mut self, load: Load) -> Option<usize> {
        self.left = self.left.saturating_sub(load.plain);
        if self.excess > 0 && load.plain > 0 && self.left > 0 {
            self.excess = self.excess.saturating_sub(load.plain);
            return None;
        }
        Some(self.trail)
    }

    /// Whether something is left out or drawn with less of a trail.
    pub fn is_short(&self) -> bool {
        self.excess > 0 || self.trail < TRAIL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(plain: u64, moment: u64) -> Load {
        Load { plain, moment }
    }

    fn shown(all: &[Load]) -> Vec<Option<usize>> {
        let mut room = Room::of(all.iter().copied());
        all.iter().map(|l| room.take(*l)).collect()
    }

    #[test]
    fn what_fits_is_drawn_whole() {
        assert_eq!(shown(&[load(1000, 0), load(2000, 500), load(0, 0)]), [Some(TRAIL); 3]);
        assert!(!Room::of([load(MOST, 0)].into_iter()).is_short());
    }

    #[test]
    fn trails_get_shorter_first() {
        // Room for 50 000 of trails, 10 000 a moment.
        assert_eq!(shown(&[load(30_000, 4000), load(20_000, 6000)]), [Some(5); 2]);
        assert!(Room::of([load(50_000, 10_000)].into_iter()).is_short());
    }

    #[test]
    fn then_the_lowest_are_left_out_and_the_topmost_never_is() {
        let all = [load(40_000, 1), load(5000, 0), load(60_000, 1), load(30_000, 1)];
        assert_eq!(shown(&all), [None, Some(0), Some(0), Some(0)]);
        assert_eq!(shown(&[load(MOST, 0), load(10 * MOST, 7)]), [None, Some(0)]);
        assert_eq!(shown(&[load(u64::MAX / 2, 1), load(u64::MAX / 2, u64::MAX)]), [None, Some(0)]);
    }
}
