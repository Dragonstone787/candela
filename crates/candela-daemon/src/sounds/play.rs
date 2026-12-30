//! Playing sounds on this PC's default output: each on a thread of its own, so
//! nothing waits for one, and [`AT_ONCE`] at most.

use super::wav::Clip;
use crate::state::lock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Most sounds at the same time; more are left out.
const AT_ONCE: usize = 4;
/// The same sound again within this long isn't played: two alerts that come on
/// together would only make it louder.
const SAME: Duration = Duration::from_millis(800);

/// Where sounds are played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Windows' default output.
    #[cfg_attr(not(windows), allow(dead_code))]
    Speakers,
    /// Nowhere: the demo where Candela can't play sounds, and tests.
    Pretend,
    /// Candela can't play sounds here.
    #[cfg_attr(windows, allow(dead_code))]
    Missing,
}

impl Output {
    /// `demo`: a system Candela can't play on pretends to.
    pub fn new(demo: bool) -> Output {
        #[cfg(windows)]
        if !cfg!(test) {
            return Output::Speakers;
        }
        if demo || cfg!(test) { Output::Pretend } else { Output::Missing }
    }

    /// Plays `clip` at `volume` (percent) to its end, or until `stop` is set.
    fn play(self, clip: &Clip, volume: u8, stop: &AtomicBool) -> Result<(), String> {
        match self {
            Output::Pretend => {
                crate::micfx_test::wait(clip.seconds(), stop);
                Ok(())
            }
            #[cfg(windows)]
            Output::Speakers => {
                use crate::micfx_host::sound_win::{Pcm, play};
                let gain = gain(volume) / 32768.0;
                let samples: Vec<f32> = clip.samples.iter().map(|s| f32::from(*s) * gain).collect();
                let pcm = Pcm { rate: clip.rate, channels: clip.channels, samples: &samples };
                match play(None, &pcm, stop) {
                    Err(_) if stop.load(Ordering::Acquire) => Ok(()),
                    played => played,
                }
            }
            _ => {
                let _ = gain(volume);
                Err("Candela can play sounds on Windows only".into())
            }
        }
    }
}

/// How much of a sound's level `volume` percent is. Ears hear in steps, so half
/// way is a quarter of the level: 12 dB less.
fn gain(volume: u8) -> f32 {
    (f32::from(volume.min(100)) / 100.0).powi(2)
}

/// A sound playing now.
#[derive(Debug)]
struct Playing {
    sound: String,
    since: Instant,
    /// The page tries it out.
    trial: bool,
    stop: Arc<AtomicBool>,
}

/// The sounds playing now, in [`super::Sounds`].
#[derive(Debug)]
pub struct Player {
    output: Output,
    playing: Arc<Mutex<Vec<Playing>>>,
    closed: AtomicBool,
}

/// A place among the sounds playing, given up when it is dropped.
pub struct Turn {
    playing: Arc<Mutex<Vec<Playing>>>,
    stop: Arc<AtomicBool>,
    output: Output,
}

impl Turn {
    pub fn play(&self, clip: &Clip, volume: u8) -> Result<(), String> {
        self.output.play(clip, volume, &self.stop)
    }

    /// Whether it was told to stop.
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        lock(&self.playing).retain(|p| !Arc::ptr_eq(&p.stop, &self.stop));
    }
}

impl Player {
    pub fn new(output: Output) -> Self {
        Self { output, playing: Arc::default(), closed: AtomicBool::new(false) }
    }

    pub fn supported(&self) -> bool {
        self.output != Output::Missing
    }

    /// A place for `sound`; `None` while too many play, the same one just began, or
    /// Candela is stopping. A `trial` always gets one, in place of the last trial.
    pub fn turn(&self, sound: &str, trial: bool) -> Option<Turn> {
        if self.closed.load(Ordering::SeqCst) {
            return None;
        }
        let mut playing = lock(&self.playing);
        if trial {
            stop_trials(&playing);
        } else if playing.len() >= AT_ONCE || playing.iter().any(|p| p.sound == sound && p.since.elapsed() < SAME) {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        playing.push(Playing { sound: sound.into(), since: Instant::now(), trial, stop: Arc::clone(&stop) });
        Some(Turn { playing: Arc::clone(&self.playing), stop, output: self.output })
    }

    /// Stops the sound the page tries out, if one plays.
    pub fn stop_trial(&self) {
        stop_trials(&lock(&self.playing));
    }

    /// Stops every sound and plays no more.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        for p in lock(&self.playing).iter() {
            p.stop.store(true, Ordering::Release);
        }
    }
}

fn stop_trials(playing: &[Playing]) {
    for p in playing.iter().filter(|p| p.trial) {
        p.stop.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_sound_once_a_few_at_a_time_and_none_after_the_end() {
        let player = Player::new(Output::Pretend);
        let first = player.turn("io", false).unwrap();
        assert!(player.turn("io", false).is_none(), "it just began");
        let others: Vec<Turn> = ["a", "b", "c"].iter().map(|s| player.turn(s, false).unwrap()).collect();
        assert!(player.turn("d", false).is_none(), "four play");
        drop(others);
        assert!(player.turn("d", false).is_some());
        drop(first);
        let again = player.turn("io", false).unwrap();
        player.close();
        assert!(again.stopped());
        assert!(player.turn("e", false).is_none() && player.turn("e", true).is_none());
    }

    #[test]
    fn a_trial_stops_the_one_before_it_and_no_alert() {
        let player = Player::new(Output::Pretend);
        let alert = player.turn("tethys", false).unwrap();
        let first = player.turn("tethys", true).unwrap();
        let second = player.turn("tethys", true).unwrap();
        assert_eq!((alert.stopped(), first.stopped(), second.stopped()), (false, true, false));
        player.stop_trial();
        assert_eq!((alert.stopped(), second.stopped()), (false, true));
        // Stopped, it is over at once.
        let clip = Clip { rate: 8_000, channels: 1, samples: vec![0; 8_000 * 15] };
        let began = Instant::now();
        second.play(&clip, 100).unwrap();
        assert!(began.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn where_it_cant_play_it_says_so() {
        let player = Player::new(Output::Missing);
        assert!(!player.supported());
        let clip = Clip { rate: 8_000, channels: 1, samples: vec![0; 80] };
        let why = player.turn("io", true).unwrap().play(&clip, 80).unwrap_err();
        assert_eq!(why, "Candela can play sounds on Windows only");
    }

    #[test]
    fn half_the_volume_is_a_quarter_of_the_level() {
        assert_eq!((gain(100), gain(50), gain(0), gain(255)), (1.0, 0.25, 0.0, 1.0));
    }
}
