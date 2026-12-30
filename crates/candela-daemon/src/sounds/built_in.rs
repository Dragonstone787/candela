//! Candela's own sounds, designed for Android and Firefox OS, and by Google for any app.
//! `scripts/make-sounds.mjs` says which is from where, and makes the files.

use super::wav::{Clip, Head};

/// One of Candela's sounds.
pub struct BuiltIn {
    pub id: &'static str,
    pub name: &'static str,
    file: &'static [u8],
}

const fn sound(id: &'static str, name: &'static str, file: &'static [u8]) -> BuiltIn {
    BuiltIn { id, name, file }
}

/// They, as the page lists them, the last nine from calm to urgent. The first stands in
/// for a sound that isn't there.
pub static BUILT_IN: [BuiltIn; 20] = [
    sound("ariel", "Ariel", include_bytes!("files/ariel.wav")),
    sound("carme", "Carme", include_bytes!("files/carme.wav")),
    sound("cascade", "Cascade", include_bytes!("files/cascade.wav")),
    sound("chime", "Chime", include_bytes!("files/chime.wav")),
    sound("elara", "Elara", include_bytes!("files/elara.wav")),
    sound("europa", "Europa", include_bytes!("files/europa.wav")),
    sound("iapetus", "Iapetus", include_bytes!("files/iapetus.wav")),
    sound("io", "Io", include_bytes!("files/io.wav")),
    sound("rhea", "Rhea", include_bytes!("files/rhea.wav")),
    sound("salacia", "Salacia", include_bytes!("files/salacia.wav")),
    sound("tethys", "Tethys", include_bytes!("files/tethys.wav")),
    sound("ambient", "Ambient", include_bytes!("files/ambient.wav")),
    sound("simple-1", "Simple 1", include_bytes!("files/simple-1.wav")),
    sound("simple-2", "Simple 2", include_bytes!("files/simple-2.wav")),
    sound("decorative-1", "Decorative 1", include_bytes!("files/decorative-1.wav")),
    sound("decorative-2", "Decorative 2", include_bytes!("files/decorative-2.wav")),
    sound("strong", "Strong", include_bytes!("files/strong.wav")),
    sound("alert", "Alert", include_bytes!("files/alert.wav")),
    sound("strong-alert", "Strong alert", include_bytes!("files/strong-alert.wav")),
    sound("urgent", "Urgent", include_bytes!("files/urgent.wav")),
];

/// The sounds only 0.2.0-beta.2 had, and the one now most like each.
const BEFORE: [(&str, &str); 8] = [
    ("ping", "rhea"),
    ("drop", "carme"),
    ("holo", "cascade"),
    ("uplink", "io"),
    ("sonar", "iapetus"),
    ("radio", "europa"),
    ("tactical", "urgent"),
    ("beacon", "urgent"),
];

pub fn find(id: &str) -> Option<&'static BuiltIn> {
    BUILT_IN.iter().find(|b| b.id == id)
}

/// What a setting that names `sound` has now.
pub fn now(sound: String) -> String {
    match BEFORE.iter().find(|(before, _)| *before == sound) {
        Some((_, now)) => (*now).into(),
        None => sound,
    }
}

impl BuiltIn {
    pub fn seconds(&self) -> f64 {
        Head::read(self.file, self.file.len() as u64).map_or(0.0, |h| h.frames as f64 / f64::from(h.rate))
    }

    pub fn clip(&self) -> Result<Clip, String> {
        Clip::read(self.file).map(|(clip, _)| clip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sounds::{NONE, WINDOWS, valid_id};

    #[test]
    fn each_is_short_begins_at_once_and_ends_softly() {
        for b in &BUILT_IN {
            let clip = b.clip().unwrap();
            assert_eq!((clip.rate, clip.channels), (48_000, 2), "{}", b.id);
            assert_eq!(clip.seconds(), b.seconds() as f32);
            assert!((0.2..3.0).contains(&b.seconds()), "{}: {} s", b.id, b.seconds());
            let s = &clip.samples;
            let loudest = |s: &[i16]| s.iter().map(|v| v.unsigned_abs()).max().unwrap();
            // Within 0.15 s it is heard (some swell), and it doesn't click.
            assert!(loudest(&s[..14_400]) > loudest(s) / 20, "{} begins late", b.id);
            assert!(loudest(&s[..2]) < 100 && loudest(&s[s.len() - 2..]) < 100, "{}", b.id);
            // Its last twentieth of a second: nothing is cut off there.
            let last = loudest(&s[s.len() - 4_800..]);
            assert!(last < loudest(s) / 50, "{} still sounds: {last}", b.id);
        }
    }

    #[test]
    fn they_are_as_loud_as_a_sound_of_the_users_and_on_both_sides() {
        for b in &BUILT_IN {
            let clip = b.clip().unwrap();
            let power = |c: &Clip, side: usize| -> f64 {
                c.samples.iter().skip(side).step_by(2).map(|s| f64::from(*s).powi(2)).sum()
            };
            let db = |a: f64, b: f64| 10.0 * (a / b).log10();
            let apart = db(power(&clip, 0), power(&clip, 1));
            assert!(apart.abs() < 6.0, "{}: {apart:.1} dB apart", b.id);
            // What the service would make of its file, were it the user's.
            let evened = clip.clone().evened().unwrap();
            let off = db(power(&clip, 0), power(&evened, 0));
            assert!(off.abs() < 4.0, "{}: {off:.1} dB off", b.id);
        }
    }

    #[test]
    fn they_are_found_by_their_ids_which_no_other_sound_can_have() {
        for b in &BUILT_IN {
            assert!(std::ptr::eq(find(b.id).unwrap(), b));
            assert!(!valid_id(b.id), "{} looks like an own sound", b.id);
            assert!(![WINDOWS, NONE].contains(&b.id));
            assert_eq!(now(b.id.into()), b.id);
        }
        assert!(find("bagpipe").is_none());
    }

    #[test]
    fn a_sound_there_was_before_is_one_there_is_now() {
        for (before, after) in BEFORE {
            assert!(find(before).is_none() && find(after).is_some(), "{before}");
            assert_eq!(now(before.into()), after);
        }
        for other in [WINDOWS, NONE, "", "0123456789abcdef", "bagpipe"] {
            assert_eq!(now(other.into()), other);
        }
    }
}
