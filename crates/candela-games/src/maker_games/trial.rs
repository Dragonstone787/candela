//! One name played as if the game had said it, with Candela's own look for it: an
//! event once, a state for [`TRIAL`].

use super::Kind;
use crate::chroma::Act;
use crate::corsair::{Look, Stage};
use candela_core::ChromaFrame;
use std::time::{Duration, Instant};

/// How long a state that is tried lasts.
pub const TRIAL: Duration = Duration::from_secs(3);

/// What a trial lights, for [`crate::chroma::ChromaHub::play`].
pub struct Trial(Stage);

impl Trial {
    pub fn new(name: &str, look: Look, kind: Kind, now: Instant) -> Self {
        let mut stage = Stage::default();
        let event = kind == Kind::Event;
        stage.play(name, look, event, now);
        if !event {
            stage.finish(name, now + TRIAL);
        }
        Self(stage)
    }
}

impl Act for Trial {
    fn shows(&self, now: Instant) -> bool {
        !self.0.over(now)
    }

    fn lit(&self, now: Instant) -> bool {
        self.0.lit_at(now)
    }

    fn draw(&self, frame: &mut ChromaFrame, now: Instant) {
        if !self.0.over(now) {
            self.0.draw_over(frame, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_tried_lasts_three_seconds_and_an_event_its_own_time() {
        let t = Instant::now();
        let look = Look::of("SDKL_PulseRed", false).unwrap();
        let state = Trial::new("SDKL_PulseRed", look, Kind::State, t);
        assert!(state.shows(t + Duration::from_millis(2900)) && state.lit(t + Duration::from_secs(1)));
        assert!(!state.shows(t + Duration::from_secs(4)));
        let event = Trial::new("SDKL_PulseRed", look, Kind::Event, t);
        assert!(event.shows(t + Duration::from_millis(100)));
        assert!(!event.shows(t + Duration::from_secs_f32(look.seconds() + 0.1)));
    }
}
