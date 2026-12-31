use super::*;
use crate::corsair::Look;

fn far_cry() -> Who<'static> {
    Who { maker: Maker::Corsair, calls_itself: "FarCry6", title: "", app: "FarCry6" }
}

fn all(_: Maker, _: &str) -> bool {
    true
}

fn names(out: &Outbox) -> Vec<&str> {
    out.events.iter().map(|e| e.name.as_str()).collect()
}

#[test]
fn what_a_game_says_goes_onto_the_bus_under_its_id() {
    let reg = MakerGames::new();
    let t = Instant::now();
    reg.hear(&far_cry(), &Said::Event("FC6_Spotted", None), t);
    reg.hear(&far_cry(), &Said::State("SDKL_DayTime"), t);
    let out = reg.take(&all);
    assert_eq!(names(&out), ["icue_farcry6.fc6_spotted", "icue_farcry6.sdkl_daytime"]);
    assert_eq!(out.events[0].text.as_deref(), Some("FC6_Spotted"), "its own spelling, for the log");
    assert_eq!(out.values, [("icue_farcry6.sdkl_daytime".to_string(), 1.0)]);
    // Said again, a state that is so starts nothing; over, its signal is 0.
    reg.hear(&far_cry(), &Said::State("SDKL_DayTime"), t + AGAIN);
    reg.hear(&far_cry(), &Said::StateOver("SDKL_DayTime"), t + AGAIN);
    let out = reg.take(&all);
    assert!(out.events.is_empty());
    assert_eq!(out.values, [("icue_farcry6.sdkl_daytime".to_string(), 0.0)]);
    // A value, SteelSeries' way.
    let cs = Who { maker: Maker::SteelSeries, calls_itself: "CSGO", title: "Counter-Strike", app: "Counter-Strike" };
    reg.hear(&cs, &Said::Value("HEALTH", 42.0), t);
    let out = reg.take(&all);
    assert!(out.values.contains(&("steelseries_csgo.health".to_string(), 42.0)));
}

#[test]
fn a_name_said_a_hundred_times_a_second_does_not_flood_the_events() {
    let reg = MakerGames::new();
    let t = Instant::now();
    for i in 0..100 {
        reg.hear(&far_cry(), &Said::Event("SDKL_Shot", None), t + Duration::from_millis(i * 10));
    }
    assert_eq!(reg.take(&all).events.len(), 3, "one in each 334 ms");
    // Many names at once: at most 20 a second.
    for i in 0..100 {
        reg.hear(&far_cry(), &Said::Event(&format!("X_Name{i}"), None), t + Duration::from_secs(5));
    }
    assert_eq!(reg.take(&all).events.len(), 20);
    let heard = reg.names("icue_farcry6").unwrap().names.iter().find(|n| n.name == "SDKL_Shot").unwrap().heard;
    assert_eq!(heard, 100, "each counts as heard");
}

#[test]
fn a_game_that_goes_or_is_blocked_leaves_the_bus() {
    let reg = MakerGames::new();
    let t = Instant::now();
    reg.hear(&far_cry(), &Said::State("SDKL_Night"), t);
    assert_eq!(reg.take(&all).values.len(), 1);
    // Blocked: its events stay away, its values go.
    reg.hear(&far_cry(), &Said::Event("FC6_Spotted", None), t);
    let out = reg.take(&|_, app| app != "FarCry6");
    assert!(out.events.is_empty() && out.values.is_empty());
    assert_eq!(out.gone, ["icue_farcry6."]);
    assert!(reg.take(&|_, app| app != "FarCry6").gone.is_empty(), "once");
    assert_eq!(reg.take(&all).values.len(), 1, "back when it is let in");
    reg.leave(Maker::Corsair, "FarCry6");
    let out = reg.take(&all);
    assert_eq!((out.gone.as_slice(), out.values.len()), (["icue_farcry6.".to_string()].as_slice(), 0));
    let list = reg.list(&|_| false);
    assert_eq!((list.len(), list[0].running), (1, false), "it is kept");
    // A source switched off.
    reg.hear(&far_cry(), &Said::State("SDKL_Night"), t);
    reg.take(&all);
    reg.leave_all(Maker::Corsair);
    assert_eq!(reg.take(&all).gone, ["icue_farcry6."]);
}

#[test]
fn rubbish_and_thousands_of_names_do_not_fill_the_register() {
    let reg = MakerGames::new();
    let t = Instant::now();
    let clock = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    for name in ["", "\u{7}\u{8}", "äöü", &"x".repeat(5000)] {
        reg.hear_at(&far_cry(), &Said::Event(name, None), t, clock);
    }
    let kept: Vec<_> = reg.names("icue_farcry6").unwrap().names.into_iter().filter(|n| n.heard > 0).collect();
    assert_eq!(kept.len(), 1, "only the long one, cut");
    assert_eq!(kept[0].name.len(), words::LONGEST_NAME);
    reg.take_over(HashSet::from(["icue_farcry6.keep_me".to_string()]));
    reg.hear_at(&far_cry(), &Said::Event("Keep_Me", None), t, clock);
    for i in 0..2000u64 {
        let later = clock + Duration::from_secs(i + 1);
        reg.hear_at(&far_cry(), &Said::Event(&format!("N_{i}"), None), t, later);
    }
    let kept = reg.names("icue_farcry6").unwrap().names;
    let heard: Vec<_> = kept.iter().filter(|n| n.heard > 0).collect();
    assert_eq!(heard.len(), MOST_NAMES);
    assert!(heard.iter().any(|n| n.name == "Keep_Me"), "a name the user took over stays");
    assert!(heard.iter().any(|n| n.name == "N_1999") && !heard.iter().any(|n| n.name == "N_0"));
    // Games: at most 128, the one heard longest ago goes.
    for i in 0..200u64 {
        let name = format!("Game{i}");
        let who = Who { maker: Maker::SteelSeries, calls_itself: &name, title: "", app: "" };
        reg.hear_at(&who, &Said::Event("KILL", None), t, clock + Duration::from_secs(i * 60));
        reg.leave(Maker::SteelSeries, &name);
    }
    let list = reg.list(&|_| false);
    assert_eq!(list.len(), MOST_GAMES);
    assert!(list.iter().any(|g| g.id == "icue_farcry6"), "it is there still");
    assert!(list.iter().any(|g| g.id == "steelseries_game199") && !list.iter().any(|g| g.id == "steelseries_game0"));
}

#[test]
fn the_file_keeps_what_was_heard_and_is_written_only_after_a_change() {
    let reg = MakerGames::new();
    let t = Instant::now();
    assert_eq!(reg.to_file(), None);
    reg.hear(&far_cry(), &Said::Event("FC6_Spotted", None), t);
    reg.hear(&far_cry(), &Said::Declared("FC6_Health", Kind::Value, Some([0.0, 200.0])), t);
    let text = reg.to_file().expect("something new");
    assert_eq!(reg.to_file(), None, "once");
    let again = MakerGames::new();
    again.read_file(&text);
    let names = again.names("icue_farcry6").unwrap();
    assert!(names.seen.is_some());
    let spotted = names.names.iter().find(|n| n.name == "FC6_Spotted").unwrap();
    assert_eq!((spotted.heard, spotted.kind, spotted.on), (1, Kind::Event, false));
    let health = names.names.iter().find(|n| n.name == "FC6_Health").unwrap();
    assert_eq!((health.heard, health.range), (0, Some([0.0, 200.0])), "announced, never heard");
    assert!(!again.list(&|_| false)[0].running, "not there before it says something");
}

#[test]
fn known_games_are_listed_when_they_are_on_this_pc_with_the_names_candela_has_looks_for() {
    let reg = MakerGames::new();
    assert!(reg.list(&|_| false).is_empty());
    let list = reg.list(&|k| k.steam_app == Some(2_369_390));
    assert_eq!(list.len(), 1);
    let g = &list[0];
    assert_eq!((g.id.as_str(), g.name.as_str(), g.running, g.seen.as_deref()), ("icue_farcry6", "Far Cry 6", false, None));
    assert!(g.events.iter().any(|e| e.name.starts_with("icue_farcry6.fc6_")), "{:?}", g.events);
    let names = reg.names("icue_farcry6").unwrap();
    assert!(names.names.iter().all(|n| n.heard == 0 && n.name.starts_with("FC6_")));
    assert!(reg.names("icue_nothing").is_none());
    // Heard, a name it has a look for counts once.
    reg.hear(&far_cry(), &Said::State(&names.names[0].name), Instant::now());
    let after = reg.names("icue_farcry6").unwrap().names;
    assert_eq!(after.len(), names.names.len());
    assert_eq!((after[0].heard, after[0].on, after[0].kind), (1, true, Kind::State));
}

#[test]
fn a_game_that_sends_colours_has_no_looks_of_candelas() {
    let reg = MakerGames::new();
    let t = Instant::now();
    reg.hear(&far_cry(), &Said::State("SDKL_PulseRed"), t);
    assert!(reg.names("icue_farcry6").unwrap().names[0].look.is_some());
    reg.hear(&far_cry(), &Said::Colours, t);
    let names = reg.names("icue_farcry6").unwrap();
    assert_eq!(names.sends, Sends::Colours);
    assert!(names.names[0].look.is_none());
}

#[test]
fn ids_go_by_maker_and_by_what_a_game_calls_itself() {
    assert_eq!(id_of(Maker::Corsair, "FarCry6").as_deref(), Some("icue_farcry6"));
    assert_eq!(id_of(Maker::Asus, "Game.exe").as_deref(), Some("aura_gameexe"));
    assert_eq!(full_name("icue_farcry6", "SDKL_BloodSplatter").as_deref(), Some("icue_farcry6.sdkl_bloodsplatter"));
    assert_eq!(Maker::of_id("steelseries_csgo"), Some(Maker::SteelSeries));
    assert_eq!(Maker::of_id("icue_"), None);
    assert_eq!(Maker::of_id("cs2"), None);
}

#[test]
fn every_name_has_the_nearest_animation_to_candelas_look() {
    let reg = MakerGames::new();
    let t = Instant::now();
    reg.hear(&far_cry(), &Said::Event("FC6_Spotted", None), t);
    let cs = Who { maker: Maker::SteelSeries, calls_itself: "CSGO", title: "", app: "" };
    reg.hear(&cs, &Said::Value("HEALTH", 42.0), t);
    let asus = Who { maker: Maker::Asus, calls_itself: "Game", title: "", app: "" };
    reg.hear(&asus, &Said::State("Scene_snow"), t);
    reg.hear(&asus, &Said::Value("Health", 58.0), t);
    let anim = |id: &str, name: &str| reg.names(id).unwrap().names.into_iter().find(|n| n.name == name).unwrap().animation;
    let spotted = anim("icue_farcry6", "FC6_Spotted").expect("a look of words");
    assert_eq!(spotted, Look::of("FC6_Spotted", true).unwrap().animation());
    // SteelSeries' bars and ASUS' health fill along their keys.
    for (id, name, key) in [("steelseries_csgo", "HEALTH", "F1"), ("aura_game", "Health", "F12")] {
        let a = anim(id, name).unwrap();
        let track = &a.tracks[0];
        assert_eq!(track.motion, candela_core::animation::Motion::Wipe, "{name}");
        assert!(track.area.as_ref().unwrap()[0].keys.as_ref().unwrap().iter().any(|k| k == key), "{name}");
    }
    assert!(anim("aura_game", "Scene_snow").is_some());
}
