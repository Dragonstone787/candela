//! The store: sounds kept, listed, replaced and deleted, and what is played for a
//! setting.

use super::*;
use std::time::{Duration, Instant};

/// A folder of its own, gone afterwards.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("candela-sounds-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn sounds(&self) -> Arc<Sounds> {
        Arc::new(Sounds::new(&self.0.join("config.json"), false))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A tone's WAV file.
fn tone(seconds: f64, channels: u16) -> Vec<u8> {
    let samples = (0..(8_000.0 * seconds) as usize)
        .flat_map(|i| std::iter::repeat_n(((i as f64 * 0.3).sin() * 9_000.0) as i16, usize::from(channels)))
        .collect();
    Clip { rate: 8_000, channels, samples }.file("inside")
}

#[test]
fn sounds_are_kept_as_candelas_own_files_and_listed_by_name() {
    let dir = Dir::new("keep");
    let sounds = dir.sounds();
    assert!(sounds.supported() && sounds.list().is_empty());
    // A junk chunk after the sound: what is kept is Candela's own file.
    let mut upload = tone(0.5, 2);
    upload.extend_from_slice(b"junk\x08\0\0\0<script>");
    let bell = sounds.add("C:\\Users\\me\\Music\\Zebra Bell.mp3", &upload).unwrap();
    assert!(valid_id(&bell.id), "{}", bell.id);
    assert_eq!((bell.name.as_str(), bell.seconds), ("Zebra Bell", 0.5));
    let kept = std::fs::read(dir.0.join("sounds").join(format!("{}.wav", bell.id))).unwrap();
    assert_eq!(kept.len() as u64, bell.bytes);
    assert!(!kept.windows(8).any(|w| w == b"<script>"));
    assert_eq!(Clip::read(&kept).unwrap().0.channels, 1, "both channels were the same");
    let ant = sounds.add("ant", &tone(1.0, 1)).unwrap();
    assert_eq!(sounds.list(), [ant.clone(), bell.clone()]);
    // Another start finds them; files that aren't sounds of Candela's it passes over.
    for (name, bytes) in [("notes.wav", kept.clone()), ("0123456789abcdef.wav", b"RIFF".to_vec()), ("0123456789abcdee.txt", kept)] {
        std::fs::write(dir.0.join("sounds").join(name), bytes).unwrap();
    }
    let again = dir.sounds();
    assert_eq!(again.list(), [ant.clone(), bell.clone()]);
    assert!(again.exists(&ant.id) && again.exists("ariel") && again.exists(NONE) && again.exists(WINDOWS));
    for no in ["", "Ariel", "0123456789abcdef", "../config", "0123456789abcde/"] {
        assert!(!again.exists(no), "{no}");
    }
    assert!(again.remove(&ant.id).unwrap());
    assert!(!again.remove(&ant.id).unwrap() && !again.remove("../config").unwrap());
    assert_eq!(again.list(), [bell]);
}

#[test]
fn a_setups_sound_keeps_its_id_and_name() {
    let (here, there) = (Dir::new("put-here"), Dir::new("put-there"));
    let bell = here.sounds().add("Bell", &tone(0.5, 1)).unwrap();
    let file = std::fs::read(here.0.join("sounds").join(format!("{}.wav", bell.id))).unwrap();
    let sounds = there.sounds();
    assert_eq!(sounds.put(&bell.id, &file).unwrap(), bell);
    assert_eq!(std::fs::read(there.0.join("sounds").join(format!("{}.wav", bell.id))).unwrap(), file, "the same file");
    // Again, another in its place: still one.
    let longer = sounds.put(&bell.id, &tone(1.0, 1)).unwrap();
    assert_eq!((longer.name.as_str(), sounds.list()), ("inside", vec![longer.clone()]));
    assert!(matches!(sounds.put("../../x", &file), Err(AddError::Sound(_))));
}

#[test]
fn what_isnt_a_sound_and_too_many_are_refused() {
    let dir = Dir::new("refuse");
    let sounds = dir.sounds();
    let why = |r: Result<SoundInfo, AddError>| r.unwrap_err();
    assert_eq!(why(sounds.add("x", b"ID3 an MP3")), AddError::Sound("this isn't a WAV file".into()));
    assert_eq!(why(sounds.add("x", &tone(16.0, 1))), AddError::Sound("it is longer than 15 seconds".into()));
    let silent = Clip { rate: 8_000, channels: 1, samples: vec![0; 8_000] }.file("");
    assert_eq!(why(sounds.add("x", &silent)), AddError::Sound("there is nothing to hear in it".into()));
    assert!(sounds.list().is_empty() && !dir.0.join("sounds").exists(), "nothing was written");
    // Fifty at most; replacing one is still possible.
    let small = tone(0.05, 1);
    let ids: Vec<String> = (0..MAX_SOUNDS).map(|i| sounds.add(&i.to_string(), &small).unwrap().id).collect();
    assert_eq!(why(sounds.add("x", &small)), AddError::Full("Candela keeps at most 50 sounds: delete some first".into()));
    assert!(sounds.put(&ids[0], &small).is_ok());
}

/// The longest sounds there are: a few fit, and the message says why no more do.
#[test]
fn the_sounds_together_stay_small_enough_for_a_backup() {
    let dir = Dir::new("full");
    let sounds = dir.sounds();
    let samples = (0..48_000 * MAX_SECONDS as usize * 2).map(|i| if i % 7 < 3 { 9_000 } else { -9_000 }).collect();
    let long = Clip { rate: 48_000, channels: 2, samples }.file("");
    assert!(long.len() as u64 <= MAX_FILE);
    let mut kept = 0;
    let why = loop {
        match sounds.add("long", &long) {
            Ok(_) => kept += 1,
            Err(e) => break e,
        }
    };
    assert_eq!(why, AddError::Full("Candela keeps at most 24 MB of sounds: delete some first".into()));
    assert_eq!(kept, 8);
    assert!(sounds.list().iter().map(|s| s.bytes).sum::<u64>() <= MAX_STORED);
}

#[test]
fn a_setting_plays_its_sound_and_never_nothing_by_mistake() {
    let dir = Dir::new("play");
    let sounds = dir.sounds();
    let bell = sounds.add("Bell", &tone(0.5, 1)).unwrap();
    for (sound, volume) in [(NONE, 80), (WINDOWS, 80), ("io", 40), (bell.id.as_str(), 100), ("0123456789abcdef", 60)] {
        sounds.play(sound, volume);
    }
    let played: Vec<(String, u8)> = std::mem::take(&mut *lock(&sounds.played));
    let windows = (WINDOWS.to_string(), 80);
    assert_eq!(played, [windows, ("io".into(), 40), (bell.id.clone(), 100), ("0123456789abcdef".into(), 60)]);
    // The last one isn't there: the first of Candela's own was played in its place.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !lock(&sounds.missed).contains("0123456789abcdef") {
        assert!(Instant::now() < deadline, "it was never looked for");
        std::thread::sleep(Duration::from_millis(5));
    }
    let with = |sound: &str, stand_in: bool| {
        let mut got = None;
        let played = sounds.with_clip(sound, stand_in, |c| {
            got = Some(c.clone());
            Ok(())
        });
        (played, got)
    };
    assert_eq!(with("0123456789abcdef", true), (Ok(()), BUILT_IN[0].clip().ok()));
    assert_eq!(with("a sound of a later version", true).1, BUILT_IN[0].clip().ok());
    assert_eq!(with(&bell.id, false).1.map(|c| c.samples.len()), Some(4_000));
    // The page's play button says what is wrong instead.
    assert_eq!(sounds.try_out("bagpipe", 80), Err("there is no such sound".into()));
    assert_eq!(sounds.try_out("io", 80), Ok(true));
    sounds.shutdown();
    assert_eq!(sounds.try_out("io", 80), Err("Candela is stopping".into()));
}

/// 0.2.0-beta.2 had others: an alert and a display saved by it keep a sound.
#[test]
fn a_setting_that_names_a_sound_there_was_before_has_the_one_most_like_it() {
    use serde_json::{from_value, json};
    let rule = |sound: serde_json::Value| {
        let rule: crate::alerts::AlertRule =
            from_value(json!({ "name": "Hot", "when": "critical", "sound": sound })).unwrap();
        rule.sound
    };
    let layer = |sound: serde_json::Value| {
        let layer: crate::osd::LayerConfig = from_value(json!({ "kind": "notifications", "sound": sound })).unwrap();
        layer.sound
    };
    assert_eq!((rule(json!("sonar")), layer(json!("holo"))), ("iapetus".into(), "cascade".into()));
    for kept in ["rhea", WINDOWS, NONE, "0123456789abcdef"] {
        assert_eq!((rule(json!(kept)), layer(json!(kept))), (kept.into(), kept.into()));
    }
}

#[test]
fn names_are_file_names_without_folder_and_extension() {
    for (given, kept) in [
        ("/home/me/ding.dong.ogg", "ding.dong"),
        ("Mr. Bell", "Mr. Bell"),
        ("  .mp3", "Sound"),
        ("", "Sound"),
        ("a\u{7}b\n.WAV", "ab"),
    ] {
        assert_eq!(clean_name(given), kept, "{given:?}");
    }
    assert_eq!(clean_name(&"ä".repeat(200)).chars().count(), MAX_NAME);
}
