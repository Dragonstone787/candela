//! What song titles in other scripts cost a screen: the time of a frame and the
//! memory of the process, with a title in Latin letters and in letters the
//! screens' own font lacks (which come from the PC's fonts). Not run by default:
//!
//! ```text
//! cargo test -p candela-lcd --test text_cost \
//!     --config 'profile.dev.package.candela-lcd.opt-level=3' -- --ignored --nocapture
//! ```
//!
//! With `CANDELA_TEXT_PICTURES=<folder>` it also writes each screen as a PNG there.

use candela_lcd::LcdShape;
use candela_lcd::encode::encode_png_rgba;
use candela_lcd::render::{Renderer, Values, defaults};
use std::time::{Duration, Instant};

struct Song(&'static str);

impl Values for Song {
    fn value(&self, _: &str) -> Option<f64> {
        Some(0.5)
    }

    fn text(&self, name: &str) -> Option<&str> {
        match name {
            "media.title" => Some(self.0),
            "media.artist" => Some("Artist"),
            _ => None,
        }
    }
}

/// The process's memory now and at most, in kB (Linux).
fn memory() -> (u64, u64) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    (field("VmRSS:"), field("VmHWM:"))
}

#[test]
#[ignore]
fn song_titles_in_other_scripts() {
    let layout = defaults::presets().into_iter().find(|p| p.id == "square_now_playing").expect("the preset").layout;
    let pictures = std::env::var_os("CANDELA_TEXT_PICTURES").map(std::path::PathBuf::from);
    println!("memory at the start: {:?} kB (now, most)", memory());
    for (name, title) in [
        ("latin", "Paranoid Android"),
        ("latin-long", "The Less I Know the Better (Live in Paris, Remastered 2024 Edition)"),
        ("cyrillic", "Группа крови на рукаве"),
        ("greek", "Τα παιδιά του Πειραιά"),
        ("hebrew", "שיר לשלום 1969"),
        ("arabic", "أنا لحبيبي"),
        ("japanese", "夜に駆ける"),
        ("chinese", "月亮代表我的心"),
        ("korean", "봄날 (Spring Day)"),
    ] {
        let mut r = Renderer::new(480, 480, LcdShape::Rectangle, layout.clone()).unwrap();
        let song = Song(title);
        // The first frame looks the letters up; the rest are what a screen pays.
        let started = Instant::now();
        let first = r.render_at(&song, Duration::ZERO);
        let first_ms = started.elapsed().as_secs_f64() * 1000.0;
        let frames = 60;
        let started = Instant::now();
        for i in 1..=frames {
            r.render_at(&song, Duration::from_millis(i * 100));
        }
        let each = started.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        let (now, most) = memory();
        println!("{name:<11} first frame {first_ms:7.2} ms, then {each:6.2} ms a frame; memory {now} kB now, {most} kB at most");
        if let Some(dir) = &pictures {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(format!("{name}.png")), encode_png_rgba(&first, 6)).unwrap();
        }
    }
    // A long title on each "Now playing" layout, at its screens' first size.
    if let Some(dir) = &pictures {
        for p in defaults::presets().into_iter().filter(|p| p.id.ends_with("_now_playing")) {
            let (w, h) = defaults::sizes(p.suits)[0];
            let mut r = Renderer::new(w, h, defaults::shape(p.suits), p.layout).unwrap();
            let frame = r.render_at(&Song("The Less I Know the Better (Live in Paris, Remastered 2024 Edition)"), Duration::ZERO);
            std::fs::write(dir.join(format!("{}.png", p.id)), encode_png_rgba(&frame, 6)).unwrap();
        }
    }
}
