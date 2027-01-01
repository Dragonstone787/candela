//! What the notifications layer shows, for alerts and notifications the test makes.

use super::super::tests::App;
use super::*;
use crate::alerts::{AlertRule, Condition};
use crate::osd::config::{Follow, GroupConfig, LayerKind};
use crate::osd::{MAX_LAYERS, migrate, picture, preview, uncover};
use candela_osd::Foreground;

fn notice(name: &str, age_s: u64) -> Notice {
    Notice {
        name: name.into(),
        text: format!("{name} happened"),
        age: Duration::from_secs(age_s),
        lasted: None,
        countdown: None,
        grave: false,
    }
}

fn note(title: &str, held_back: bool) -> Note {
    Note { app: "Chat".into(), title: title.into(), text: "Hello".into(), held_back }
}

fn looks() -> Looks {
    Looks::of(&TextStyle::default(), Lang::En)
}

/// The texts of a card, a row each.
fn said(b: &Block) -> Vec<&str> {
    b.rows
        .iter()
        .map(|r| match &r.content {
            Content::Paragraph { text, .. } | Content::Note(text) => text.as_str(),
            other => panic!("{other:?}"),
        })
        .collect()
}

fn all_said(cards: &[Block]) -> Vec<Vec<&str>> {
    cards.iter().map(said).collect()
}

/// An OSD that is on, with only its notifications layer on (`change` it).
fn app(name: &str, change: impl FnOnce(&mut LayerConfig)) -> App {
    let app = App::new(name);
    app.set(|c| {
        c.enabled = true;
        c.layers.retain(|l| l.kind == LayerKind::Notifications);
        change(&mut c.layers[0]);
    });
    app
}

/// What the overlay shows now: the cards' texts.
fn shown(app: &App) -> Vec<Vec<String>> {
    let views = app.tick(false).views;
    assert!(views.len() <= 1);
    let cards = views.iter().flat_map(|v| &v.scene.members);
    cards.map(|m| said(&m.block).into_iter().map(str::to_string).collect()).collect()
}

const FRESH: Duration = Duration::from_secs(8);

#[test]
fn an_alert_shows_in_full_then_by_name_while_it_lasts() {
    let cards = |alerts: Vec<Notice>, names| {
        let cards = alert_cards(alerts, FRESH, names, &looks());
        all_said(&cards).into_iter().map(|c| c.join(" | ")).collect::<Vec<_>>()
    };
    assert!(cards(Vec::new(), true).is_empty());
    let alerts = || vec![notice("Too hot", 300), notice("Pump stopped", 9), notice("Fan control lost", 7)];
    assert_eq!(cards(alerts(), true), ["Too hot | Pump stopped", "Fan control lost | Fan control lost happened"]);
    // Only news, if the user wants no more.
    assert_eq!(cards(alerts(), false), ["Fan control lost | Fan control lost happened"]);
    // One that is over says so for the rest of its seconds, then goes.
    let over = |age, lasted_ms| Notice { lasted: Some(Duration::from_millis(lasted_ms)), ..notice("Too hot", age) };
    assert_eq!(cards(vec![over(6, 3_200)], true), ["Too hot | Too hot happened; it lasted 3 s"]);
    assert_eq!(cards(vec![over(6, 400)], true), ["Too hot | Too hot happened; it lasted 1 s"]);
    assert!(cards(vec![over(8, 3_000)], true).is_empty());
    // Without a text only its name.
    assert_eq!(cards(vec![Notice { text: String::new(), ..notice("Too hot", 1) }], true), ["Too hot"]);
}

#[test]
fn a_countdown_shows_until_it_is_over() {
    let last = |action| Notice {
        countdown: Some((action, Duration::from_millis(41_300))),
        ..notice("Pump stopped", 60)
    };
    let cards = alert_cards(vec![last(PowerAction::Shutdown), notice("Too hot", 1)], FRESH, false, &looks());
    let texts = all_said(&cards);
    assert_eq!(
        texts[0],
        ["The PC shuts down in 42 s", "Pump stopped: Pump stopped happened", "Save your work: open programs close without saving. Or cancel it in Candela."]
    );
    assert_eq!(texts[1][0], "Too hot", "beside it, the news");
    let cards = alert_cards(vec![last(PowerAction::Suspend)], FRESH, true, &looks());
    assert_eq!(said(&cards[0])[0], "The PC goes to sleep in 42 s");
    // It stands out from an alert.
    let ink = |b: &Block| match &b.rows[0].content {
        Content::Paragraph { ink, .. } => (ink.color, ink.bold),
        other => panic!("{other:?}"),
    };
    assert_eq!(ink(&cards[0]), (DANGER, true));
    assert_eq!(ink(&looks().alert(&notice("Too hot", 1))), (WARN, true));
}

#[test]
fn no_alert_goes_unsaid_when_there_are_many() {
    let many: Vec<Notice> = (0..12).map(|i| notice(&format!("Alert {i}"), 5)).collect();
    let cards = alert_cards(many, FRESH, false, &looks());
    let texts = all_said(&cards);
    // The latest three in full, the others by name, the oldest of them counted.
    assert_eq!(texts[0], ["Alert 3", "Alert 4", "Alert 5", "Alert 6", "Alert 7", "Alert 8", "and 3 more"]);
    assert_eq!(texts[1..].iter().map(|c| c[0]).collect::<Vec<_>>(), ["Alert 9", "Alert 10", "Alert 11"]);
}

#[test]
fn windows_notifications_show_for_their_seconds() {
    let n = Notifications::default();
    n.take([note("a", true), note("b", false)]);
    let titles = |last: Duration, which| -> Vec<String> {
        n.recent(last, which).into_iter().map(|n| n.title).collect()
    };
    assert_eq!(titles(FRESH, FromWindows::HeldBack), ["a"], "Windows showed the other itself");
    assert_eq!(titles(FRESH, FromWindows::All), ["a", "b"]);
    let ago = |s| Instant::now().checked_sub(Duration::from_secs(s)).unwrap();
    lock(&n.arrived)[0].0 = ago(9);
    assert_eq!(titles(FRESH, FromWindows::All), ["b"]);
    // Forgotten once no layer can show it any more.
    lock(&n.arrived)[0].0 = ago(31);
    n.take([note("c", true)]);
    assert_eq!(titles(Duration::MAX, FromWindows::All), ["b", "c"]);
    n.take((0..40).map(|i| note(&i.to_string(), true)));
    assert_eq!(titles(Duration::MAX, FromWindows::All).len(), MAX_KEPT);
}

#[test]
fn a_notification_is_put_the_way_the_font_can_draw_it() {
    let font = Font::embedded();
    // A PC with Cyrillic and Japanese fonts, and none for Hebrew.
    let can = |c: char| {
        !candela_lcd::render::text::emoji(c)
            && (font.has(c) || ('\u{400}'..='\u{4ff}').contains(&c) || ('\u{3040}'..='\u{9fff}').contains(&c))
    };
    let read = |title: &str, text: &str| {
        let n = readable(Note { app: "Chat 💬".into(), title: title.into(), text: text.into(), held_back: true }, &can, Lang::En);
        assert_eq!((n.app.as_str(), n.held_back), ("Chat", true));
        (n.title, n.text)
    };
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(read("Grüße 😀", "Bis\tgleich! 👍👍\n\n um 8"), pair("Grüße", "Bis gleich!\num 8"));
    // Other scripts come from the PC's fonts: who wrote and what.
    assert_eq!(read("Привет", "Ты придёшь сегодня?"), pair("Привет", "Ты придёшь сегодня?"));
    assert_eq!(read("Alex", "今日はどうですか"), pair("Alex", "今日はどうですか"));
    assert_eq!(read("Дмитрий 👋", "田中 😀"), pair("Дмитрий", "田中"));
    // In a script no font has there is nothing to read: only that it came.
    assert_eq!(read("שלום", "מה שלומך"), pair("New notification", ""));
    assert_eq!(read("👍", "ok"), pair("", "ok"));
    let (title, text) = read(&"long ".repeat(100), &"text ".repeat(300));
    assert_eq!(title.chars().count(), MAX_TITLE);
    assert!(title.ends_with('…') && text.chars().count() <= MAX_TEXT);
}

#[test]
fn an_alert_shows_over_the_game_until_it_ends() {
    let app = app("notify-alert", |_| {});
    let rule = |name: &str, notify| AlertRule {
        id: name.into(),
        name: name.into(),
        when: Condition::Above,
        signal: "test.temp".into(),
        limit: 45.0,
        for_s: 0.0,
        notify,
        ..crate::alerts::default_rules().remove(0)
    };
    lock(&app.state.config).alerts = vec![rule("Loop too warm", true), rule("Only logged", false)];
    let round = |temp: f32| {
        lock(&app.state.signals).set("test.temp", temp);
        crate::alerts::tick(&app.state);
    };
    round(40.0);
    assert!(shown(&app).is_empty());
    round(46.0);
    assert_eq!(shown(&app), [["Loop too warm", "test.temp at 46, above 45"]]);
    // Hidden with the key like the rest of the OSD; without alerts, nothing.
    assert!(app.tick(true).views.is_empty());
    app.set(|c| c.layers[0].alerts = false);
    assert!(shown(&app).is_empty());
    app.set(|c| c.layers[0].alerts = true);
    round(40.0);
    assert_eq!(shown(&app), [["Loop too warm", "test.temp at 46, above 45; it lasted 1 s"]]);
    // An alert that was turned off isn't one that is on.
    lock(&app.state.config).alerts.clear();
    round(46.0);
    assert_eq!(shown(&app).len(), 1);
}

/// Windows says nothing for a notification it holds back; the layer can.
#[test]
fn a_notification_windows_holds_back_can_have_a_sound() {
    let app = app("notify-sound", |_| {});
    let heard = || std::mem::take(&mut *lock(&app.state.sounds.played));
    app.set(|c| c.layers[0].windows = FromWindows::All);
    shown(&app);
    take(&app.state, vec![note("held", true)]);
    assert!(heard().is_empty(), "none unless the user wants one");
    app.set(|c| (c.layers[0].sound, c.layers[0].sound_volume) = ("io".into(), 40));
    shown(&app);
    // Those Windows shows come with its own sound; several at once are one ping.
    take(&app.state, vec![note("seen", false)]);
    assert!(heard().is_empty());
    take(&app.state, vec![note("held", true), note("held too", true)]);
    assert_eq!(heard(), [("io".to_string(), 40)]);
    // Windows' own sound too is Candela's to play then.
    app.set(|c| c.layers[0].sound = crate::sounds::WINDOWS.into());
    shown(&app);
    take(&app.state, vec![note("seen", false)]);
    assert!(heard().is_empty());
    take(&app.state, vec![note("held", true)]);
    assert_eq!(heard(), [("windows".to_string(), 40)]);
    assert_eq!(shown(&app).len(), 4, "and the latest show");
}

#[test]
fn notifications_show_only_if_wanted_and_never_anywhere_else() {
    let app = app("notify-windows", |_| {});
    app.state.osd.notifications.take([note("held", true), note("seen", false)]);
    assert!(shown(&app).is_empty(), "off unless the user wants them");
    assert!(!app.state.osd.notifications.are_wanted(), "and nobody looks for them");
    app.set(|c| c.layers[0].windows = FromWindows::HeldBack);
    assert_eq!(shown(&app), [["Chat", "held", "Hello"]]);
    assert!(app.state.osd.notifications.are_wanted());
    app.set(|c| c.layers[0].windows = FromWindows::All);
    assert_eq!(shown(&app).len(), 2);
    // At most four cards: the latest.
    app.state.osd.notifications.take((0..5).map(|i| note(&i.to_string(), true)));
    assert_eq!(shown(&app).iter().map(|c| c[1].as_str()).collect::<Vec<_>>(), ["1", "2", "3", "4"]);
    // A preview and the settings page have made-up ones, the API none.
    let cfg = lock(&app.state.config).osd.clone();
    for want in [Want::Overlay { force: true }, Want::Picture { local: true }, Want::Picture { local: false }] {
        let s = scene(&app.state, &cfg, &cfg.layers[0], want).unwrap();
        let cards: Vec<Block> = s.members.into_iter().map(|m| m.block).collect();
        assert_eq!(all_said(&cards).iter().map(|c| c[0]).collect::<Vec<_>>(), ["A fan or pump stopped", "Chat"]);
        assert!(!format!("{cards:?}").contains("Hello"));
    }
    // While a layer wants them, this PC's own settings are asked: not in a test.
    app.set(|c| c.layers[0].windows = FromWindows::None);
    let v = super::super::view(&app.state, Vec::new(), true);
    assert_eq!(
        v["windows_notifications"],
        json!({ "supported": candela_osd::SUPPORTED, "denied": false, "off": false, "problem": null })
    );
    for (problem, denied, off) in [(Problem::Denied, true, false), (Problem::Off, false, true)] {
        *lock(&app.state.osd.notifications.problem) = Some(problem);
        let v = super::super::view(&app.state, Vec::new(), true);
        let v = &v["windows_notifications"];
        assert_eq!((v["denied"].as_bool(), v["off"].as_bool()), (Some(denied), Some(off)));
        assert!(v["problem"].as_str().unwrap().contains("Settings"));
    }
}

#[test]
fn a_preview_has_nothing_of_what_is_off_and_a_picture_says_so() {
    let app = app("notify-samples", |l| l.alerts = false);
    preview(&app.state, 5, None);
    assert!(app.tick(false).views.is_empty());
    let empty = picture(&app.state, "notifications", 1.0, true).unwrap();
    app.set(|c| c.layers[0].windows = FromWindows::HeldBack);
    let one = picture(&app.state, "notifications", 1.0, true).unwrap();
    app.set(|c| c.layers[0].alerts = true);
    let two = picture(&app.state, "notifications", 1.0, true).unwrap();
    assert!(empty.height < one.height && one.height < two.height);
    assert_eq!(app.tick(false).views.len(), 1);
    *lock(&app.state.osd.preview_until) = None;
}

#[test]
fn the_cards_grow_away_from_the_edge_and_take_the_groups_place() {
    let app = app("notify-place", |l| l.windows = FromWindows::All);
    app.state.osd.notifications.take([note("first", true), note("second", true)]);
    let laid = |app: &App| {
        let v = app.tick(false).views.remove(0);
        (v.key, v.look.anchor, v.scene)
    };
    let (key, anchor, s) = laid(&app);
    assert_eq!((key.as_str(), anchor, s.stack.direction), ("notifications", Anchor::TopRight, Direction::Down));
    assert!(s.stack.fill && s.members.iter().all(|m| m.backdrop.has_plate()));
    app.set(|c| c.layers[0].anchor = Anchor::BottomRight);
    assert_eq!(laid(&app).2.stack.direction, Direction::Up, "the first stays at the bottom");
    // In a group: one item of it, growing from the group's edge, on its background.
    app.set(|c| {
        let mut g = GroupConfig { id: "hud".into(), anchor: Anchor::TopLeft, ..GroupConfig::default() };
        g.background.plate = true;
        g.background.color = "#102030".into();
        c.groups = vec![g];
        c.layers[0].group = "hud".into();
        c.layers[0].background_from = Follow::Group;
        c.layers[0].scale = 1.5;
    });
    let (key, _, s) = laid(&app);
    assert_eq!((key.as_str(), s.members.len()), ("group:hud", 1));
    let member = &s.members[0];
    assert_eq!((member.key.as_str(), member.scale), ("notifications", 1.5));
    let cards = member.group.as_ref().unwrap();
    assert_eq!((cards.members.len(), cards.stack.direction), (2, Direction::Down));
    assert_eq!(cards.members[0].backdrop.fill[..3], [0x10, 0x20, 0x30]);
}

#[test]
fn settings_of_earlier_versions_get_the_layer_once() {
    let ids = |file: &Value| -> Vec<String> {
        file["osd"]["layers"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap().into()).collect()
    };
    let before = json!({ "osd": { "layers": [{ "id": "main" }, { "id": "notifications", "kind": "volume" }] } });
    let after = migrate(before);
    assert_eq!(ids(&after), ["main", "notifications", "notifications_2"]);
    assert_eq!(ids(&migrate(after.clone())).len(), 3);
    let osd: OsdConfig = serde_json::from_value(after["osd"].clone()).unwrap();
    let l = &osd.layers[2];
    assert_eq!((l.kind, l.enabled, l.alerts, l.windows), (LayerKind::Notifications, true, true, FromWindows::None));
    assert_eq!((l.show, l.seconds), (LayerShow::Always, 8));
    // No layers of its own: the default ones have it. No room: it is left alone.
    let plain = json!({ "osd": { "enabled": true } });
    assert_eq!(migrate(plain.clone()), plain);
    let full = json!({ "osd": { "layers": vec![json!({ "id": "x" }); MAX_LAYERS] } });
    assert_eq!(migrate(full.clone()), full);
}

/// A hotkey did something `ago`.
fn noted(app: &App, ago: Duration) {
    *lock(&app.state.osd.notifications.note) = Some(("Profile: Gaming".into(), Instant::now().checked_sub(ago).unwrap()));
}

/// What a hotkey did shows whether the OSD is on, off or hidden, always in one place
/// and once.
#[test]
fn what_a_hotkey_did_shows_for_a_moment_on_or_off() {
    let app = app("note", |l| l.windows = FromWindows::All);
    let keys = |hidden| app.tick(hidden).views.iter().map(|v| v.key.clone()).collect::<Vec<_>>();
    // Alone it is the layer's, and it joins the cards that are there.
    noted(&app, Duration::ZERO);
    assert_eq!(keys(false), ["notifications"]);
    assert_eq!(shown(&app), [["Profile: Gaming"]]);
    app.state.osd.notifications.take([note("held", true)]);
    assert_eq!(shown(&app).concat(), ["Chat", "held", "Hello", "Profile: Gaming"]);
    // A second such layer doesn't repeat it.
    app.set(|c| {
        let mut second = c.layers[0].clone();
        (second.id, second.windows) = ("second".into(), FromWindows::None);
        c.layers.push(second);
    });
    assert_eq!(keys(false), ["notifications"]);
    // Hidden with the key, or with the layers off: a window of its own, at the layer's place.
    app.set(|c| (c.layers[0].anchor, c.layers[0].offset) = (Anchor::BottomLeft, [7, 9]));
    assert_eq!(keys(true), [NOTE]);
    app.set(|c| c.layers.iter_mut().for_each(|l| l.enabled = false));
    let view = app.tick(false).views.remove(0);
    assert_eq!((view.key.as_str(), view.look.anchor, view.look.offset), (NOTE, Anchor::BottomLeft, [7, 9]));
    assert_eq!(said(&view.scene.members[0].block), ["Profile: Gaming"]);
    // So too with the OSD off. Gone, the overlay waits a little for the next one before it
    // closes.
    app.set(|c| c.enabled = false);
    assert_eq!(keys(false), [NOTE]);
    noted(&app, NOTE_FOR);
    let t = app.tick(false);
    assert!(t.views.is_empty() && !t.stop);
    noted(&app, NOTE_LINGER);
    assert!(app.tick(false).stop);
}

#[test]
fn a_hotkeys_note_goes_with_the_group_and_stays_away_from_a_blocked_program() {
    let app = app("note-group", |l| l.group = "hud".into());
    app.set(|c| c.groups = vec![GroupConfig { id: "hud".into(), anchor: Anchor::TopLeft, ..GroupConfig::default() }]);
    noted(&app, Duration::ZERO);
    let views = app.tick(false).views;
    assert_eq!(views.iter().map(|v| v.key.as_str()).collect::<Vec<_>>(), ["group:hud"]);
    assert_eq!(views[0].scene.members[0].group.as_ref().unwrap().members[0].key, NOTE);
    // The group is off: at its place.
    app.set(|c| c.groups[0].enabled = false);
    let views = app.tick(false).views;
    assert_eq!((views.len(), views[0].key.as_str(), views[0].look.anchor), (1, NOTE, Anchor::TopLeft));
    // Without such a layer it is where the standard one would be.
    app.set(|c| c.layers.clear());
    assert_eq!(app.tick(false).views[0].look.anchor, Anchor::TopRight);
    app.set(|c| c.block.push("cs2".into()));
    app.front(Some(Foreground { process: "notepad.exe".into(), fullscreen: false }));
    assert_eq!(app.tick(false).views.len(), 1);
    app.front(Some(Foreground { process: "cs2.exe".into(), fullscreen: true }));
    assert!(app.tick(false).views.is_empty());
}

#[test]
fn a_hotkeys_note_leaves_out_what_the_font_lacks() {
    let n = Notifications::default();
    n.say("Look: Neon 👍");
    assert_eq!(n.said(NOTE_FOR).as_deref(), Some("Look: Neon"));
    // A profile's name in another script, when the PC has a font for it.
    n.say("Profile: Игра");
    let cyrillic = Font::embedded().can_draw('И');
    assert_eq!(n.said(NOTE_FOR).as_deref(), Some(if cyrillic { "Profile: Игра" } else { "Profile:" }));
}

/// Every character of the alerts' texts has a glyph in the overlay's font: none would
/// leave a gap ("„", "’", "ã" and the no-break space before a unit).
#[test]
fn the_font_has_every_character_of_every_language() {
    let font = Font::embedded();
    for (name, texts) in words::ALL {
        for text in *texts {
            let missing: Vec<char> = text.chars().filter(|c| !font.has(*c)).collect();
            assert!(missing.is_empty(), "{name}: {missing:?} in {text}");
        }
    }
    assert!(font.has('\u{a0}'));
}

#[test]
fn a_layer_nobody_moved_leaves_a_corner_where_something_is() {
    let file = |groups: Value, others: Value, change: Value| {
        let mut own = serde_json::to_value(LayerConfig::notifications()).unwrap();
        own.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let mut layers = others;
        layers.as_array_mut().unwrap().push(own);
        json!({ "osd": { "groups": groups, "layers": layers } })
    };
    let goes = |groups: Value, others: Value| {
        let after = uncover(file(groups, others, json!({})));
        let osd: OsdConfig = serde_json::from_value(after["osd"].clone()).unwrap();
        osd.layers.last().map(|l| (l.anchor, l.offset)).unwrap()
    };
    let at = |id: &str, anchor: &str| json!({ "id": id, "anchor": anchor });
    let stays = (Anchor::TopRight, [16, 16]);
    assert_eq!(goes(json!([]), json!([at("main", "top_left")])), stays);
    // Over a group, or a layer of its own: the first corner where nothing is.
    let hud = || at("hud", "top_right");
    assert_eq!(goes(json!([hud()]), json!([])), (Anchor::TopLeft, [16, 16]));
    assert_eq!(goes(json!([]), json!([at("temps", "top_right")])), (Anchor::TopLeft, [16, 16]));
    assert_eq!(goes(json!([hud()]), json!([at("main", "top_left")])), (Anchor::BottomLeft, [16, 64]));
    let three = json!([at("main", "top_left"), at("song", "bottom_left")]);
    assert_eq!(goes(json!([hud()]), three), (Anchor::BottomRight, [16, 64]));
    let all = json!([at("main", "top_left"), at("song", "bottom_left"), at("clock", "bottom_right")]);
    assert_eq!(goes(json!([hud()]), all), stays, "nowhere free");
    // What is off isn't in the way, nor what a group places elsewhere.
    let off = json!([{ "id": "x", "anchor": "top_right", "enabled": false }]);
    assert_eq!(goes(off.clone(), off), stays);
    let sub = json!([at("left", "top_left"), { "id": "sub", "parent": "left", "anchor": "top_right" }]);
    assert_eq!(goes(sub, json!([{ "id": "main", "group": "sub", "anchor": "top_right" }])), stays);
    // Moved by the user, or in a group: it stays there.
    for change in [json!({ "offset": [16, 200] }), json!({ "monitor": "primary" }), json!({ "group": "hud" })] {
        let own = file(json!([hud()]), json!([]), change);
        assert_eq!(uncover(own.clone()), own);
    }
    // Parts that can't be read are passed over; a file without layers is left alone.
    let odd = uncover(file(json!([5, hud()]), json!(["x"]), json!({})));
    assert_eq!(odd["osd"]["layers"][1]["anchor"], "top_left");
    for plain in [json!({}), json!({ "osd": { "layers": "none" } })] {
        assert_eq!(uncover(plain.clone()), plain);
    }
}

/// A part critically hot shows over the game whatever the display is set to: hidden
/// with its key or off, in a window of its own. Not over a program it never shows
/// over, nor with its switch off; then the overlay ends.
#[test]
fn a_grave_alert_shows_while_the_display_is_off_or_hidden() {
    let app = app("grave", |_| {});
    let rule = |notify| AlertRule {
        id: "hot".into(),
        name: "Critical temperature".into(),
        when: Condition::Critical,
        signal: String::new(),
        for_s: 0.0,
        notify,
        ..crate::alerts::default_rules().remove(0)
    };
    lock(&app.state.config).alerts = vec![rule(true)];
    lock(&app.state.signals).set("gpu.temp", 95.0);
    crate::alerts::tick(&app.state);
    let apart = |hidden| {
        let views = app.tick(hidden).views;
        let cards = views.iter().filter(|v| v.key == NOTE).flat_map(|v| &v.scene.members);
        cards.map(|m| said(&m.block)[0].to_string()).collect::<Vec<_>>()
    };
    // Shown in its layer: not apart.
    assert_eq!(shown(&app)[0][0], "Critical temperature");
    assert!(apart(false).is_empty());
    assert_eq!(apart(true), ["Critical temperature"]);
    app.set(|c| c.enabled = false);
    assert!(!app.tick(false).stop);
    assert_eq!(apart(false), ["Critical temperature"]);
    app.set(|c| c.block.push("cs2".into()));
    app.front(Some(Foreground { process: "cs2.exe".into(), fullscreen: true }));
    assert!(app.tick(false).views.is_empty());
    app.set(|c| c.grave_alerts = false);
    assert!(app.tick(false).stop);
    // An alert whose rule doesn't notify has no card.
    let quiet = super::super::tests::App::new("grave-quiet");
    lock(&quiet.state.config).alerts = vec![rule(false)];
    lock(&quiet.state.signals).set("gpu.temp", 95.0);
    crate::alerts::tick(&quiet.state);
    assert!(quiet.tick(false).stop);
}
