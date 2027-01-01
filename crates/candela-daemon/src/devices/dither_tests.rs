//! A device slower than the render loop that dithers: the frames its worker mixes
//! (`worker::Sampler`) keep the dim levels where they are.

use super::worker::Sampler;
use super::{Posted, Taken};
use candela_core::output::dither;
use std::time::{Duration, Instant};

/// The mean red value of 200 writes at `write` a second of a frame drawn at
/// `render` a second, all of red `level` (in 8.8 fixed point), each frame
/// dithered by the engine; with `fine`, also handed over before rounding.
fn mean_of_writes(render: f64, write: f64, level: u16, fine: bool) -> f64 {
    let start = Instant::now();
    let at = |s: f64| start + Duration::from_secs_f64(s);
    let posted = |i: u64| Posted {
        colors: vec![dither([level, 0, 0], i, 0)],
        fine: fine.then(|| vec![[level, 0, 0]]),
        at: at(i as f64 / render),
    };
    let mut sampler = Sampler::default();
    let mut taken: Option<u64> = None;
    let mut sum = 0.0;
    for j in 1..=200u64 {
        // A write starts a little after its moment, and takes the newest frame.
        let now = j as f64 / write + 0.0013;
        let newest = (now * render).floor() as u64;
        if taken != Some(newest) {
            let skipped = (newest > 0 && taken != Some(newest - 1)).then(|| posted(newest - 1));
            sampler.push(Taken { frame: posted(newest), skipped, dropped: 0 });
            taken = Some(newest);
        }
        sum += f64::from(sampler.sample(at(now)).unwrap()[0].r);
    }
    sum / 200.0
}

#[test]
fn a_slow_device_that_dithers_shows_dim_levels_as_they_are() {
    for (render, write) in [(50.0, 40.0), (37.5, 30.0), (60.0, 40.0)] {
        for share in [0.10, 0.25, 0.33, 0.50, 0.75] {
            let level = 100 * 256 + (share * 256.0) as u16;
            let want = f64::from(level) / 256.0;
            let mean = mean_of_writes(render, write, level, true);
            assert!((mean - want).abs() <= 0.02, "{render}/{write} at {share}: {mean} for {want}");
        }
    }
    // Mixing frames dithered already lifts them (as it did).
    let lifted = mean_of_writes(50.0, 40.0, 100 * 256 + 64, false);
    assert!(lifted - 100.25 > 0.03, "{lifted}");
}
