//! A synthetic capture source that works on every platform: moving colours,
//! letterbox and pillarbox bars, sudden black frames, a static screen, capture
//! loss and games that take the screen away, following a looping script. The
//! tests drive the whole pipeline with it, and demo mode can show the effect
//! without a real capture backend.
//!
//! Like native capture it has a primary API and a fallback (named
//! [`FALLBACK_NAME`] in the status), so the capture thread's switching between
//! them can be tested: the fallback captures a [`TestScene::FullscreenGame`]
//! that the primary keeps losing, sees a [`TestScene::UnseenGame`] only as
//! black, can't open on a [`TestScene::Flapping`] one, and is the only one that
//! opens on a [`TestScene::Unduplicated`] desktop.

use super::{Api, CaptureError, Foreground, Grab, Session};
use crate::MonitorInfo;
use crate::pipeline::{RawFrame, RawPixels, Rotation};
use crate::tonemap::f32_to_f16;
use candela_core::color::srgb_to_linear;
use candela_core::screen::ScreenTarget;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The test pattern's monitor id.
pub(crate) const ID: &str = "test-pattern";
/// The backend names of its primary API and its fallback.
pub(crate) const NAME: &str = "test_pattern";
pub(crate) const FALLBACK_NAME: &str = "test_pattern_fallback";
/// The program whose window covers the monitor in the game scenes.
pub(crate) const GAME: &str = "game.exe";

/// One scene of a [`TestPattern`] script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestScene {
    /// One colour per edge: top red, right green, bottom blue, left yellow (the hues
    /// drift with [`TestPattern::speed`]).
    Edges,
    /// A rainbow around the centre, slowly turning.
    Rainbow,
    /// `Edges` inside 2.39:1 letterbox bars.
    Letterbox,
    /// `Edges` inside 4:3 pillarbox bars.
    Pillarbox,
    /// An all-black picture, which is how protected video captures.
    Black,
    /// The picture doesn't change: the backend reports "unchanged", like a static
    /// desktop does with DXGI.
    Static,
    /// Capture fails as when access is lost (UAC prompt, mode switch); reopening
    /// fails too until the scene ends.
    Lost,
    /// Capture can't be opened at all, as while the PC is locked.
    Locked,
    /// Access is lost again right after every reopen, as some fullscreen games
    /// cause: a reopened capture gives one black picture (what Windows hands over
    /// first then), and its next grab fails. The fallback can't capture it either
    /// (opening it fails). A window ([`GAME`]) covers the monitor.
    Flapping,
    /// A game in exclusive fullscreen that only the fallback captures: the
    /// primary flaps as in `Flapping`, the fallback shows the game (`Rainbow`).
    /// A window ([`GAME`]) covers the monitor.
    FullscreenGame,
    /// A game in exclusive fullscreen that the fallback opens on but sees only
    /// as black pictures: the primary flaps as in `Flapping`. A window
    /// ([`GAME`]) covers the monitor.
    UnseenGame,
    /// Desktop duplication can't be opened here (Candela runs on the graphics card
    /// that doesn't drive the monitor): opening the primary fails, the fallback
    /// shows the desktop (`Edges`).
    Unduplicated,
}

/// Settings of the synthetic capture source.
#[derive(Clone, Debug)]
pub struct TestPattern {
    pub width: u32,
    pub height: u32,
    /// Deliver half-float scRGB frames like an HDR monitor.
    pub hdr: bool,
    /// scRGB value of SDR white for `hdr` frames (SDR white in nits / 80).
    pub sdr_white: f32,
    /// How fast the `Edges` hues drift, in degrees per second (0 = fixed colours).
    pub speed: f32,
    /// Scenes with their durations, repeated forever.
    pub script: Vec<(TestScene, Duration)>,
    /// When the script started. Sessions reopened after a loss continue from here.
    pub start: Instant,
}

impl TestPattern {
    /// A 256 x 144 SDR pattern following `script`, starting now.
    pub fn new(script: Vec<(TestScene, Duration)>) -> Self {
        Self {
            width: 256,
            height: 144,
            hdr: false,
            sdr_white: 2.5,
            speed: 0.0,
            script,
            start: Instant::now(),
        }
    }

    /// Fixed edge colours forever.
    pub fn edges() -> Self {
        Self::new(vec![(TestScene::Edges, Duration::from_secs(3600))])
    }

    /// A loop through every scene with drifting colours, for demo mode.
    pub fn demo() -> Self {
        let s = Duration::from_secs;
        Self {
            speed: 30.0,
            ..Self::new(vec![
                (TestScene::Rainbow, s(6)),
                (TestScene::Letterbox, s(6)),
                (TestScene::Black, s(2)),
                (TestScene::Edges, s(4)),
                (TestScene::Lost, s(2)),
                (TestScene::Pillarbox, s(6)),
                (TestScene::Static, s(2)),
            ])
        }
    }

    /// The scene `t` seconds after `start`.
    pub fn scene_at(&self, t: f64) -> TestScene {
        let total: f64 = self.script.iter().map(|(_, d)| d.as_secs_f64()).sum();
        let Some(&(first, _)) = self.script.first() else {
            return TestScene::Edges;
        };
        if total <= 0.0 {
            return first;
        }
        let mut t = t.rem_euclid(total);
        for &(scene, d) in &self.script {
            let d = d.as_secs_f64();
            if t < d {
                return scene;
            }
            t -= d;
        }
        first
    }

    /// The pattern as a monitor entry for `GET /api/screens` (index 0).
    pub fn monitor(&self) -> MonitorInfo {
        MonitorInfo {
            index: 0,
            id: ID.into(),
            name: "Test pattern".into(),
            width: self.width,
            height: self.height,
            primary: true,
            hdr: self.hdr,
        }
    }

    fn elapsed(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// The picture of `scene` at `t` seconds; the same inputs give the same image.
    pub(crate) fn render(&self, scene: TestScene, t: f64) -> RawFrame {
        let (w, h) = (self.width.max(1) as usize, self.height.max(1) as usize);
        let drift = (t as f32 * self.speed).rem_euclid(360.0);
        let edges = [0.0, 120.0, 240.0, 60.0].map(|hue| hsv(hue + drift));
        let (x0, y0, x1, y1) = match scene {
            TestScene::Letterbox => {
                let bar = ((h as f32 - w as f32 / 2.39) / 2.0).max(0.0).round() as usize;
                (0, bar, w, h - bar)
            }
            TestScene::Pillarbox => {
                let bar = ((w as f32 - h as f32 * 4.0 / 3.0) / 2.0).max(0.0).round() as usize;
                (bar, 0, w - bar, h)
            }
            _ => (0, 0, w, h),
        };
        let spin = t as f32 * 40.0;
        // sRGB-encoded colour of a pixel.
        let pixel = |x: usize, y: usize| -> [f32; 3] {
            if scene == TestScene::Black || x < x0 || x >= x1 || y < y0 || y >= y1 {
                return [0.0; 3];
            }
            let u = (x - x0) as f32 + 0.5;
            let v = (y - y0) as f32 + 0.5;
            let (u, v) = (u / (x1 - x0) as f32, v / (y1 - y0) as f32);
            if scene == TestScene::Rainbow {
                return hsv((v - 0.5).atan2(u - 0.5).to_degrees() + spin);
            }
            // Nearest edge: top, right, bottom, left.
            let d = [v, 1.0 - u, 1.0 - v, u];
            let mut best = 0;
            for i in 1..4 {
                if d[i] < d[best] {
                    best = i;
                }
            }
            edges[best]
        };
        let pixels = if self.hdr {
            let mut out = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                for x in 0..w {
                    let [r, g, b] = pixel(x, y).map(|c| srgb_to_linear(c) * self.sdr_white);
                    out.extend([r, g, b, 1.0].map(f32_to_f16));
                }
            }
            RawPixels::Rgba16f(out)
        } else {
            let mut out = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                for x in 0..w {
                    let [r, g, b] = pixel(x, y).map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                    out.extend([b, g, r, 255]);
                }
            }
            RawPixels::Bgra8(out)
        };
        RawFrame {
            width: w as u32,
            height: h as u32,
            pixels,
            rotation: Rotation::Identity,
            sdr_white: self.sdr_white,
        }
    }
}

/// Fully saturated, full value hue (degrees) as sRGB-encoded RGB.
fn hsv(hue: f32) -> [f32; 3] {
    let h = hue.rem_euclid(360.0) / 60.0;
    let x = 1.0 - ((h % 2.0) - 1.0).abs();
    match h as u32 {
        0 => [1.0, x, 0.0],
        1 => [x, 1.0, 0.0],
        2 => [0.0, 1.0, x],
        3 => [0.0, x, 1.0],
        4 => [x, 0.0, 1.0],
        _ => [1.0, 0.0, x],
    }
}

fn lost() -> CaptureError {
    CaptureError::Lost {
        message: "test pattern: simulated capture loss".into(),
        // DXGI_ERROR_ACCESS_LOST, as desktop duplication reports it.
        code: Some(0x887A_0026_u32 as i32),
    }
}

fn locked() -> CaptureError {
    CaptureError::NoAccess {
        message: "test pattern: the PC is locked".into(),
        // E_ACCESSDENIED, as opening desktop duplication reports it.
        code: Some(0x8007_0005_u32 as i32),
    }
}

fn unduplicated() -> CaptureError {
    CaptureError::Lost {
        message: "test pattern: the current display mode can't be captured".into(),
        // DXGI_ERROR_UNSUPPORTED, as opening desktop duplication reports it.
        code: Some(0x887A_0004_u32 as i32),
    }
}

/// Whether a window covers the monitor in `scene`.
fn game(scene: TestScene) -> bool {
    matches!(
        scene,
        TestScene::Flapping | TestScene::FullscreenGame | TestScene::UnseenGame
    )
}

/// Opens the pattern with `api` as whichever monitor `target` asks for: it
/// answers to its own id and to every index.
pub(crate) fn open(
    pattern: &TestPattern,
    target: &ScreenTarget,
    api: Api,
) -> Result<Box<dyn Session>, CaptureError> {
    let fails = match pattern.scene_at(pattern.elapsed()) {
        TestScene::Locked => return Err(locked()),
        TestScene::Lost => true,
        // A game the fallback can't capture either.
        TestScene::Flapping => api == Api::Fallback,
        TestScene::Unduplicated if api == Api::Primary => return Err(unduplicated()),
        _ => false,
    };
    if fails {
        return Err(lost());
    }
    let monitors: Arc<[String]> = Arc::new([ID.to_string()]);
    Ok(Box::new(PatternSession {
        pattern: pattern.clone(),
        screen: target.resolve(&monitors),
        monitors,
        fallback: api == Api::Fallback,
        delivered: false,
    }))
}

struct PatternSession {
    pattern: TestPattern,
    screen: u32,
    monitors: Arc<[String]>,
    /// The session stands for the fallback API.
    fallback: bool,
    delivered: bool,
}

impl Session for PatternSession {
    fn backend(&self) -> &'static str {
        if self.fallback { FALLBACK_NAME } else { NAME }
    }

    fn screen(&self) -> u32 {
        self.screen
    }

    fn monitors(&self) -> Option<Arc<[String]>> {
        Some(Arc::clone(&self.monitors))
    }

    fn grab(&mut self, _timeout: Duration) -> Result<Grab, CaptureError> {
        let t = self.pattern.elapsed();
        let scene = match self.pattern.scene_at(t) {
            TestScene::Lost | TestScene::Locked => return Err(lost()),
            TestScene::Flapping if self.fallback => return Err(lost()),
            TestScene::FullscreenGame if self.fallback => TestScene::Rainbow,
            TestScene::UnseenGame if self.fallback => TestScene::Black,
            scene if game(scene) && self.delivered => return Err(lost()),
            scene if game(scene) => TestScene::Black,
            TestScene::Static if self.delivered => return Ok(Grab::Unchanged),
            TestScene::Static => TestScene::Edges,
            scene => scene,
        };
        self.delivered = true;
        Ok(Grab::Frame(self.pattern.render(scene, t)))
    }

    fn foreground(&self, name: bool) -> Option<Foreground> {
        let covers = game(self.pattern.scene_at(self.pattern.elapsed()));
        let process = match (name, covers) {
            (false, _) => "",
            (true, true) => GAME,
            (true, false) => "explorer.exe",
        };
        Some(Foreground {
            process: process.into(),
            covers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::Processor;

    #[test]
    fn script_loops() {
        let s = Duration::from_secs;
        let p = TestPattern::new(vec![(TestScene::Edges, s(2)), (TestScene::Black, s(1))]);
        assert_eq!(p.scene_at(0.0), TestScene::Edges);
        assert_eq!(p.scene_at(2.5), TestScene::Black);
        assert_eq!(p.scene_at(3.5), TestScene::Edges);
        assert_eq!(TestPattern::new(vec![]).scene_at(1.0), TestScene::Edges);
    }

    #[test]
    fn edges_pattern_has_one_colour_per_edge() {
        let p = TestPattern::edges();
        let f = Processor::new(0, 64).process(&p.render(TestScene::Edges, 0.0), 0.0);
        assert_eq!((f.width(), f.height()), (64, 36));
        assert_eq!(f.pixel(32, 0), [1.0, 0.0, 0.0], "top red");
        assert_eq!(f.pixel(63, 18), [0.0, 1.0, 0.0], "right green");
        assert_eq!(f.pixel(32, 35), [0.0, 0.0, 1.0], "bottom blue");
        assert_eq!(f.pixel(0, 18), [1.0, 1.0, 0.0], "left yellow");
    }

    #[test]
    fn bars_and_black_scenes() {
        let p = TestPattern::edges();
        let mut proc = Processor::new(0, 64);
        let letterbox = p.render(TestScene::Letterbox, 0.0);
        let mut f = proc.process(&letterbox, 0.0);
        for i in 1..=75 {
            f = proc.process(&letterbox, f64::from(i) / 30.0);
        }
        // 18 of 144 rows are 4.5 cells; the half-covered row counts as bar.
        assert_eq!(f.content(), candela_core::CellRect::new(0, 5, 64, 31));
        assert!(
            (f.pixel(32, 4)[0] - 0.5).abs() < 1e-3,
            "row 4 is half bar, half picture"
        );
        let pillars = Processor::new(0, 64).process(&p.render(TestScene::Pillarbox, 0.0), 0.0);
        assert_eq!(pillars.pixel(0, 18), [0.0; 3]);
        assert_eq!(
            pillars.pixel(9, 18),
            [1.0, 1.0, 0.0],
            "content starts after 8 cells"
        );
        let black = Processor::new(0, 64).process(&p.render(TestScene::Black, 0.0), 0.0);
        assert!(black.is_black());
    }

    #[test]
    fn hdr_pattern_matches_sdr_after_tone_mapping() {
        let sdr = TestPattern::edges();
        let hdr = TestPattern {
            hdr: true,
            sdr_white: 3.0,
            ..TestPattern::edges()
        };
        let a = Processor::new(0, 64).process(&sdr.render(TestScene::Edges, 0.0), 0.0);
        let b = Processor::new(0, 64).process(&hdr.render(TestScene::Edges, 0.0), 0.0);
        assert!(matches!(
            hdr.render(TestScene::Edges, 0.0).pixels,
            RawPixels::Rgba16f(_)
        ));
        let (pa, pb) = (a.pixel(32, 0), b.pixel(32, 0));
        assert!(
            pb[0] > 0.9 && pb[0] <= pa[0] && pb[1] < 1e-3,
            "{pa:?} vs {pb:?}"
        );
    }

    #[test]
    fn sessions_follow_the_script() {
        let ms = Duration::from_millis;
        let mut p = TestPattern::new(vec![
            (TestScene::Lost, ms(200)),
            (TestScene::Static, ms(10_000)),
        ]);
        let target = ScreenTarget::from(0);
        assert!(open(&p, &target, Api::Primary).is_err(), "reopening fails while lost");
        assert!(open(&p, &target, Api::Fallback).is_err(), "the fallback too");
        p.start -= ms(300);
        let mut s = open(&p, &target, Api::Primary).unwrap();
        assert_eq!(s.backend(), "test_pattern");
        assert_eq!(
            (s.screen(), s.monitors().as_deref()),
            (0, Some(&[ID.to_string()][..]))
        );
        let by_id = ScreenTarget {
            index: 3,
            id: Some(ID.into()),
        };
        assert_eq!(open(&p, &by_id, Api::Primary).unwrap().screen(), 0, "found by its id");
        assert_eq!(
            open(&p, &ScreenTarget::from(2), Api::Primary).unwrap().screen(),
            2,
            "any index"
        );
        assert!(
            matches!(s.grab(ms(1)), Ok(Grab::Frame(_))),
            "a first picture"
        );
        assert!(
            matches!(s.grab(ms(1)), Ok(Grab::Unchanged)),
            "then nothing changes"
        );
        assert_eq!(
            s.foreground(true),
            Some(Foreground {
                process: "explorer.exe".into(),
                covers: false
            }),
            "the desktop in front"
        );
    }

    #[test]
    fn only_the_fallback_captures_a_fullscreen_game() {
        let target = ScreenTarget::from(0);
        let game = TestPattern::new(vec![(TestScene::FullscreenGame, Duration::from_secs(60))]);
        let mut primary = open(&game, &target, Api::Primary).unwrap();
        assert_eq!(primary.backend(), NAME);
        let Ok(Grab::Frame(first)) = primary.grab(Duration::ZERO) else {
            panic!("a first picture");
        };
        assert_eq!(first, game.render(TestScene::Black, 0.0), "black");
        let Err(CaptureError::Lost { code, .. }) = primary.grab(Duration::ZERO) else {
            panic!("then lost");
        };
        assert_eq!(code, Some(0x887A_0026_u32 as i32));
        assert_eq!(
            primary.foreground(true),
            Some(Foreground {
                process: GAME.into(),
                covers: true
            })
        );
        assert_eq!(primary.foreground(false).unwrap().process, "", "the name only when asked");

        let mut fallback = open(&game, &target, Api::Fallback).unwrap();
        assert_eq!(fallback.backend(), FALLBACK_NAME);
        for _ in 0..3 {
            let Ok(Grab::Frame(raw)) = fallback.grab(Duration::ZERO) else {
                panic!("the fallback keeps delivering");
            };
            assert_ne!(raw, game.render(TestScene::Black, 0.0));
        }

        let flapping = TestPattern::new(vec![(TestScene::Flapping, Duration::from_secs(60))]);
        assert!(open(&flapping, &target, Api::Fallback).is_err(), "nor this one");
        assert!(open(&flapping, &target, Api::Primary).is_ok());

        let unseen = TestPattern::new(vec![(TestScene::UnseenGame, Duration::from_secs(60))]);
        let mut fallback = open(&unseen, &target, Api::Fallback).unwrap();
        for _ in 0..3 {
            let Ok(Grab::Frame(raw)) = fallback.grab(Duration::ZERO) else {
                panic!("the fallback opens and delivers");
            };
            assert_eq!(raw, unseen.render(TestScene::Black, 0.0), "only black");
        }
        assert!(fallback.foreground(false).unwrap().covers);
        let mut primary = open(&unseen, &target, Api::Primary).unwrap();
        assert!(matches!(primary.grab(Duration::ZERO), Ok(Grab::Frame(_))));
        assert!(primary.grab(Duration::ZERO).is_err(), "the primary flaps");
    }
}
