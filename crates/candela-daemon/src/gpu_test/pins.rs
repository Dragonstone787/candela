//! The power plug while Candela itself loads a card fully: a run stops when a
//! 12 V pin carries more than it is rated for, or one carries nothing while the
//! others do. The currents come from the sensor thread (ASUS Power Detector+, a
//! WireView: [`crate::gpu_sensors`]), once a second; without a reading nothing
//! stops, as there is nothing to go by.
//!
//! - Above [`PIN_RATING_A`] for [`OVER_FOR_S`]: stop. A short peak is within what
//!   the plug takes.
//! - Above [`PIN_ALERT_A`], or a pin without current under load: stop at once.
//! - Readings that go stale after a reading above the rating don't end the count:
//!   the last thing known is a pin above its rating, so the run stops when the
//!   time is up. Stale after a sound reading, they stop nothing (a search ends
//!   then on its own rule, `gpu_tune::session`).

use super::cards::Card;
use crate::gpu_sensors::{self, PIN_ALERT_A, PIN_RATING_A, PinAmps, Plug, idle_pins};
use crate::state::AppState;

/// A pin may be above its rating this long, s.
pub const OVER_FOR_S: f64 = 5.0;

/// What to do about it, after every stop and refusal.
const WHAT_TO_DO: &str = "Shut the PC down, then check that the plug sits all the way in at the card and that the cable isn't bent right behind it";

/// A pin's current in words: "10.2 A".
fn amps(a: f64) -> String {
    format!("{a:.1} A")
}

/// The pin with the highest current, 1 to 6, and that current.
fn highest(p: &PinAmps) -> (usize, f64) {
    p.iter().enumerate().fold((1, f64::MIN), |m, (i, a)| if *a > m.1 { (i + 1, *a) } else { m })
}

/// What must stop a run at once.
fn at_once(p: &PinAmps) -> Option<String> {
    let (pin, a) = highest(p);
    if a > PIN_ALERT_A {
        return Some(format!("pin {pin} of the power plug carried {} (it is rated for {})", amps(a), amps(PIN_RATING_A)));
    }
    let idle = idle_pins(p);
    let first = idle.first()?;
    let rest = p.iter().sum::<f64>() / (p.len() - idle.len()) as f64;
    Some(format!("pin {first} of the power plug carried no current while the others carried {}", amps(rest)))
}

/// Why a run isn't started on these pins, with what to do.
pub fn refusal(p: &PinAmps) -> Option<String> {
    let (pin, a) = highest(p);
    let why = at_once(p).or_else(|| (a > PIN_RATING_A).then(|| format!("pin {pin} of the power plug carries {} (it is rated for {})", amps(a), amps(PIN_RATING_A))))?;
    Some(format!("Not started: {why}. {WHAT_TO_DO}."))
}

/// One plug through a run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PinWatch {
    /// Since when a pin is above its rating, s, and the highest it had since.
    over: Option<(f64, usize, f64)>,
}

impl PinWatch {
    /// The pins at `t` seconds (`None`: no fresh reading): why the run must
    /// stop now, with what to do.
    pub fn look(&mut self, t: f64, pins: Option<&PinAmps>) -> Option<String> {
        if let Some(p) = pins {
            if let Some(why) = at_once(p) {
                return Some(format!("{why}. {WHAT_TO_DO}"));
            }
            let (pin, a) = highest(p);
            self.over = match self.over {
                _ if a <= PIN_RATING_A => None,
                Some((since, _, m)) if a > m => Some((since, pin, a)),
                Some(o) => Some(o),
                None => Some((t, pin, a)),
            };
        }
        let (since, pin, a) = self.over?;
        (t - since >= OVER_FOR_S).then(|| {
            format!(
                "pin {pin} of the power plug carried up to {} for {} s (it is rated for {}). {WHAT_TO_DO}",
                amps(a),
                OVER_FOR_S,
                amps(PIN_RATING_A)
            )
        })
    }
}

/// The plugs of a run on one card, and each one's watch.
pub struct Plugs {
    pub plugs: Vec<Plug>,
    watches: Vec<PinWatch>,
}

impl Plugs {
    pub fn of(s: &AppState, card: &Card) -> Plugs {
        let plugs = gpu_sensors::plugs(s, card.identity.pci.map(|p| (p.bus, p.device, p.function.unwrap_or(0))));
        Plugs { watches: vec![PinWatch::default(); plugs.len()], plugs }
    }

    /// The currents of each plug's pins now (`None`: no fresh reading).
    pub fn read(&self, s: &AppState) -> Vec<Option<PinAmps>> {
        self.plugs.iter().map(|p| gpu_sensors::pin_amps(s, p)).collect()
    }

    /// `read`, `t` seconds into the run: the highest current of a pin of the card's
    /// own plug, and why the run must stop now, if it must.
    pub fn look(&mut self, t: f64, read: &[Option<PinAmps>]) -> (Option<f64>, Option<String>) {
        let mut why = None;
        for (w, p) in self.watches.iter_mut().zip(read) {
            let stop = w.look(t, p.as_ref());
            why = why.or(stop);
        }
        let own = self.plugs.iter().zip(read).filter(|(p, _)| p.of_card).find_map(|(_, a)| a.as_ref());
        (own.map(|a| highest(a).1), why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FINE: PinAmps = [8.1, 8.4, 8.0, 8.2, 8.3, 8.1];

    fn one(pin: usize, a: f64) -> PinAmps {
        let mut p = FINE;
        p[pin - 1] = a;
        p
    }

    #[test]
    fn a_pin_above_its_rating_stops_after_five_seconds_and_a_peak_does_not() {
        let mut w = PinWatch::default();
        for t in 0..60 {
            assert_eq!(w.look(f64::from(t), Some(&FINE)), None);
        }
        // Four seconds above, then below: the count starts again.
        for t in 60..64 {
            assert_eq!(w.look(f64::from(t), Some(&one(3, 9.8))), None);
        }
        assert_eq!(w.look(64.0, Some(&FINE)), None);
        for (t, a) in [(65, 9.6), (66, 10.2), (67, 9.7), (68, 9.7), (69, 9.7)] {
            assert_eq!(w.look(f64::from(t), Some(&one(3, a))), None, "{t}");
        }
        let why = w.look(70.0, Some(&one(3, 9.7))).unwrap();
        assert!(why.starts_with("pin 3 of the power plug carried up to 10.2 A for 5 s (it is rated for 9.5 A). Shut the PC down"), "{why}");
    }

    #[test]
    fn far_above_and_a_dead_pin_stop_at_once() {
        let why = PinWatch::default().look(0.0, Some(&one(6, 12.6))).unwrap();
        assert!(why.starts_with("pin 6 of the power plug carried 12.6 A"), "{why}");
        let why = PinWatch::default().look(0.0, Some(&one(2, 0.02))).unwrap();
        assert!(why.starts_with("pin 2 of the power plug carried no current while the others carried 8.1 A"), "{why}");
        // An idle card: every pin low says nothing.
        assert_eq!(PinWatch::default().look(0.0, Some(&[0.5, 0.0, 0.4, 0.5, 0.6, 0.4])), None);
    }

    #[test]
    fn a_reading_that_goes_stale_above_the_rating_still_stops_the_run() {
        let mut w = PinWatch::default();
        assert_eq!(w.look(0.0, Some(&one(1, 10.0))), None);
        assert_eq!(w.look(4.0, None), None);
        assert!(w.look(5.0, None).unwrap().starts_with("pin 1 "));
        // Stale after a sound one, or never there: nothing to go by.
        let mut w = PinWatch::default();
        assert_eq!(w.look(0.0, Some(&FINE)), None);
        assert_eq!(w.look(100.0, None), None);
        assert_eq!(PinWatch::default().look(100.0, None), None);
    }

    #[test]
    fn a_start_is_refused_while_a_pin_is_above_its_rating_or_dead() {
        assert_eq!(refusal(&FINE), None);
        assert!(refusal(&one(4, 9.6)).unwrap().starts_with("Not started: pin 4 of the power plug carries 9.6 A (it is rated for 9.5 A). Shut"));
        assert!(refusal(&one(5, 0.0)).unwrap().contains("no current"));
        assert_eq!(refusal(&[0.4; 6]), None);
    }
}
