//! A game's keys read from samples of each game's file, written by hand for these tests
//! (`tests/fixtures/keys`; never a player's or a maker's file): every sample to the
//! actions it should give, by place and by letter, an unknown preset, a file cut off.

use candela_games::keys::{self, GameKeys, Letters, Part};
use std::path::PathBuf;

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/keys").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn read(game: &str, sample: &str) -> GameKeys {
    read_with(game, sample, &Letters::american())
}

fn read_with(game: &str, sample: &str, in_use: &Letters) -> GameKeys {
    let desc = keys::by_id(game).unwrap_or_else(|| panic!("no description {game}"));
    keys::read(desc, &fixture(sample), in_use).unwrap_or_else(|e| panic!("{sample}: {e}"))
}

/// An action in one line: `group id "name" *: Key+Key | mouse:back | words`, the `*` for a
/// changed one.
fn lines(keys: &GameKeys) -> Vec<String> {
    keys.actions
        .iter()
        .map(|a| {
            let bindings: Vec<String> = a
                .bindings
                .iter()
                .map(|b| {
                    b.parts
                        .iter()
                        .map(|p| match p {
                            Part::Key(k) => (*k).to_string(),
                            Part::Mouse(m) => format!("mouse:{m}"),
                            other => format!("({})", other.english().unwrap_or_default()),
                        })
                        .collect::<Vec<_>>()
                        .join("+")
                })
                .collect();
            format!(
                "{} {} \"{}\"{}: {}",
                a.group.as_deref().unwrap_or("-"),
                a.id,
                a.name,
                if a.changed { " *" } else { "" },
                bindings.join(" | ")
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------
// War Thunder
// ---------------------------------------------------------------------------

#[test]
fn war_thunder_s_changes_are_read_on_their_preset() {
    let keys = read("war_thunder", "war_thunder_machine.blk");
    assert_eq!(lines(&keys), [
        "common ID_HELP \"Help\" *: ",
        "common ID_SCREENSHOT \"Screenshot\" *: (Key 999)",
        "common ID_PTT \"Push to talk\" *: (Joystick, button 41)",
        "aircraft ID_BAILOUT \"Bail out\" *: KeyJ",
        "aircraft ID_ROCKETS \"Rockets\" *: ControlLeft+KeyR | mouse:back | (Made-up Stick, button 5)",
        "aircraft ID_FLAPS \"Flaps\" *: KeyF+KeyG",
        "aircraft ID_GEAR \"Landing gear\" *: KeyG",
        "tank ID_FIRE_GM \"Main gun\" *: mouse:left",
        "ship ID_SOMETHING_NEW_SHIP \"Something new ship\" *: Insert",
        "- throttle \"Throttle\" *: (Joystick axis 12)",
    ]);
    assert_eq!(keys.preset.as_deref(), Some("keyboard_shooter_ver3"));
    assert_eq!(keys.layout, None);
    // Changes only, and Candela has no table of the preset's defaults.
    assert!(!keys.complete);
    assert_eq!((keys.unknown, keys.unknown_names.as_slice()), (1, ["Key 999".to_string()].as_slice()));
    // Sticks, axes and unknown key numbers go out as data, for the page's own words.
    let json = |id: &str| serde_json::to_value(&keys.actions.iter().find(|a| a.id == id).unwrap().bindings).unwrap();
    assert_eq!(json("ID_SCREENSHOT"), serde_json::json!([[{ "code": 999 }]]));
    assert_eq!(json("ID_PTT"), serde_json::json!([[{ "stick": { "device": "", "button": 41 } }]]));
    assert_eq!(json("ID_ROCKETS")[2], serde_json::json!([{ "stick": { "device": "Made-up Stick", "button": 5 } }]));
    assert_eq!(json("throttle"), serde_json::json!([[{ "stick_axis": 12 }]]));
    let groups: Vec<&str> = keys.groups.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(groups, ["common", "aircraft", "tank", "ship"], "only groups with an action, in the description's order");
}

#[test]
fn war_thunder_names_places_whatever_the_layout() {
    let german = Letters::named("de-DE").unwrap();
    assert_eq!(read_with("war_thunder", "war_thunder_machine.blk", &german), read("war_thunder", "war_thunder_machine.blk"));
}

#[test]
fn war_thunder_s_exported_file_is_read_too() {
    let keys = read("war_thunder", "war_thunder_exported.blk");
    assert_eq!(lines(&keys), ["common ID_TACTICAL_MAP \"Tactical map\" *: KeyM", "aircraft ID_BAILOUT \"Bail out\" *: "]);
    assert_eq!(keys.preset.as_deref(), Some("keyboard_ver1"));
}

#[test]
fn war_thunder_s_broken_files_say_why() {
    let desc = keys::by_id("war_thunder").unwrap();
    let us = Letters::american();
    let e = keys::read(desc, &fixture("war_thunder_cut.blk"), &us).unwrap_err();
    assert_eq!(e.line, Some(30), "{e}");
    assert!(e.text.contains("ends in the middle"), "{e}");
    let e = keys::read(desc, b"\x00BBF\x03\x01\x02", &us).unwrap_err();
    assert!(e.text.contains("packed"), "{e}");
    let e = keys::read(desc, b"controls{\n  version:i=4\n  hotkeys{ ID_GEAR{ keyboardKey:i=34 } }\n}\n", &us).unwrap_err();
    assert_eq!((e.text.as_str(), e.line), ("The controls are of version 4, which the game no longer reads.", Some(1)));
    let e = keys::read(desc, b"settings{ x:i=1 }\n", &us).unwrap_err();
    assert!(e.text.contains("no controls"), "{e}");
    let e = keys::read(desc, b"include \"#/develop/other.blk\"\ncontrols{ version:i=5 }\n", &us).unwrap_err();
    assert!(e.text.contains("includes another"), "{e}");
}

// ---------------------------------------------------------------------------
// Star Citizen
// ---------------------------------------------------------------------------

/// The actions the file names, in one line each.
fn changed(keys: &GameKeys) -> Vec<String> {
    let ids: Vec<&str> = keys.actions.iter().filter(|a| a.changed).map(|a| a.id.as_str()).collect();
    lines(keys).into_iter().zip(&keys.actions).filter(|(_, a)| ids.contains(&a.id.as_str())).map(|(l, _)| l).collect()
}

#[test]
fn star_citizen_s_file_is_shown_as_it_is() {
    let keys = read("star_citizen", "star_citizen_actionmaps.xml");
    assert_eq!(lines(&keys), [
        "ship spaceship_movement/v_toggle_landing_system \"Landing gear\" *: AltLeft+KeyG",
        "ship spaceship_movement/v_strafe_forward \"Throttle forward\" *: (Made-up Stick Y axis)",
        "ship spaceship_movement/v_roll_left \"Roll left\" *: (Made-up Stick button 3)",
        "ship spaceship_movement/v_autoland \"Auto land\" *: ",
        "ship spaceship_weapons/v_weapon_launch_missile \"Weapon launch missile\" *: mouse:back+(held)",
        "ship spaceship_hud/mobiglas \"mobiGlas\" *: mouse:forward",
        "seat seat_general/v_eject \"Eject\" *: AltRight+KeyY | (Made-up Stick button 12)",
        "seat seat_general/v_operator_mode_cycle_forward \"Next operator mode\" *: ControlRight+(Made-up Stick button 27)",
        "vehicle vehicle_driver/v_brake \"Brake\" *: (Pad left shoulder)+(Pad A)",
        "on_foot player/mobiglas \"Mobiglas\" *: KeyQ+KeyE",
        "on_foot player/crouch \"Crouch\" *: KeyK+(double tap)",
        "on_foot player/toggle_flashlight \"Suit light\" *: (oem_102)",
    ]);
    // No defaults built in: the published ones are of 3.23 and older, and keys may have
    // moved since.
    assert!(keys.actions.iter().all(|a| a.changed));
    assert!(!keys.complete);
    assert_eq!((keys.preset, keys.layout), (None, None));
    assert_eq!((keys.unknown, keys.unknown_names.as_slice()), (1, ["oem_102".to_string()].as_slice()));
}

/// Star Citizen's description with made-up defaults: in the tests only.
fn star_citizen_with_defaults() -> keys::Description {
    keys::check_description(&String::from_utf8(fixture("star_citizen_with_defaults.json")).unwrap()).unwrap()
}

#[test]
fn a_description_s_defaults_fill_in_by_device() {
    let desc = star_citizen_with_defaults();
    let keys = keys::read(&desc, &fixture("star_citizen_actionmaps.xml"), &Letters::american()).unwrap();
    assert_eq!(changed(&keys), [
        "ship spaceship_movement/v_toggle_landing_system \"Landing gear\" *: AltLeft+KeyG",
        // The keyboard's default given up, the stick's axis instead.
        "ship spaceship_movement/v_strafe_forward \"Throttle forward\" *: (Made-up Stick Y axis)",
        // Only the stick named: the keyboard's default stays.
        "ship spaceship_movement/v_roll_left \"Roll left\" *: (Made-up Stick button 3) | KeyJ",
        "ship spaceship_movement/v_autoland \"Auto land\" *: ",
        "ship spaceship_weapons/v_weapon_launch_missile \"Weapon launch missile\" *: mouse:back+(held)",
        "ship spaceship_hud/mobiglas \"mobiGlas\" *: mouse:forward | F9",
        "seat seat_general/v_eject \"Eject\" *: AltRight+KeyY | (Made-up Stick button 12)",
        "seat seat_general/v_operator_mode_cycle_forward \"Next operator mode\" *: ControlRight+(Made-up Stick button 27) | mouse:right",
        "vehicle vehicle_driver/v_brake \"Brake\" *: (Pad left shoulder)+(Pad A) | KeyU",
        "on_foot player/mobiglas \"Mobiglas\" *: KeyQ+KeyE",
        "on_foot player/crouch \"Crouch\" *: KeyK+(double tap)",
        "on_foot player/toggle_flashlight \"Suit light\" *: (oem_102)",
    ]);
    // The rest from the table of defaults.
    let all = lines(&keys);
    for default in [
        "ship spaceship_movement/v_master_mode_cycle_long \"SCM / NAV mode\": KeyH+(held)",
        "ship spaceship_quantum/v_toggle_qdrive_engagement \"Quantum jump\": mouse:middle+(held)",
        "ship spaceship_defensive/v_shield_raise_level_forward \"Shields front\": Numpad3",
        "on_foot player/prone \"Prone\": End",
    ] {
        assert!(all.iter().any(|l| l == default), "{default} in {all:#?}");
    }
    assert!(!all.iter().any(|l| l.contains("v_strafe_up") || l.contains("foip_pushtotalk")), "no default where the facts have none");
    assert_eq!(keys.actions.len(), 12 + 20 - 9);
    assert!(!keys.complete, "the table isn't every action");
    assert_eq!((keys.preset, keys.layout), (None, None));
    assert_eq!((keys.unknown, keys.unknown_names.as_slice()), (1, ["oem_102".to_string()].as_slice()));
    let groups: Vec<&str> = keys.groups.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(groups, ["ship", "seat", "vehicle", "on_foot"]);
}

#[test]
fn star_citizen_names_places_whatever_the_layout() {
    let german = Letters::named("de-DE").unwrap();
    let french = Letters::named("fr-FR").unwrap();
    let us = read("star_citizen", "star_citizen_actionmaps.xml");
    assert_eq!(read_with("star_citizen", "star_citizen_actionmaps.xml", &german), us);
    assert_eq!(read_with("star_citizen", "star_citizen_actionmaps.xml", &french), us);
}

#[test]
fn star_citizen_s_exported_layout_is_read_too() {
    let keys = read("star_citizen", "star_citizen_exported.xml");
    assert_eq!(changed(&keys), [
        // Twice in the file: the later one counts.
        "ship spaceship_power/v_power_toggle \"Power on/off\" *: Numpad1",
        "ship spaceship_view/v_view_freelook_mode \"Free look\" *: (mouse1_2)",
    ]);
    assert_eq!(keys.unknown, 1);
}

#[test]
fn star_citizen_s_broken_files_say_why() {
    let desc = keys::by_id("star_citizen").unwrap();
    let us = Letters::american();
    let e = keys::read(desc, &fixture("star_citizen_cut.xml"), &us).unwrap_err();
    assert_eq!(e.line, Some(30), "{e}");
    assert!(e.text.contains("ends in the middle"), "{e}");
    let e = keys::read(desc, b"<!DOCTYPE x [<!ENTITY a \"b\">]>\n<ActionMaps/>", &us).unwrap_err();
    assert_eq!((e.text.as_str(), e.line), ("The file has a document type, which Candela doesn't read.", Some(1)));
    let e = keys::read(desc, b"<?xml version=\"1.0\"?>\n<Root/>", &us).unwrap_err();
    assert_eq!((e.text.as_str(), e.line), ("The file doesn't hold Star Citizen's key bindings.", Some(2)));
    // A file of nothing changed is a file all the same.
    let keys = keys::read(desc, b"<ActionMaps><ActionProfiles profileName=\"default\"/></ActionMaps>", &us).unwrap();
    assert!(keys.actions.is_empty() && !keys.complete);
}

// ---------------------------------------------------------------------------
// Elite Dangerous
// ---------------------------------------------------------------------------

/// A binds file of one action, in a layout.
fn elite(layout: Option<&str>, keys: &[&str]) -> Vec<u8> {
    let layout = layout.map(|l| format!("<KeyboardLayout>{l}</KeyboardLayout>")).unwrap_or_default();
    let slots: String = keys.iter().map(|k| format!("<Primary Device=\"Keyboard\" Key=\"{k}\" />")).collect();
    format!("<Root PresetName=\"Custom\" MajorVersion=\"4\" MinorVersion=\"2\">{layout}<SomeAction>{slots}</SomeAction></Root>").into_bytes()
}

/// The keys of [`elite`]'s action.
fn elite_keys(bytes: &[u8], in_use: &Letters) -> (String, usize) {
    let keys = keys::read(keys::by_id("elite").unwrap(), bytes, in_use).unwrap();
    let line = lines(&keys).pop().unwrap();
    (line.split_once(": ").unwrap().1.to_string(), keys.unknown)
}

#[test]
fn elite_s_file_holds_every_action() {
    let keys = read("elite", "elite_custom.4.2.binds");
    assert_eq!(lines(&keys), [
        // The first of a name counts, as in the game.
        "ship YawLeftButton \"Yaw left\": KeyA",
        "ship LandingGearToggle \"Landing gear out/in\": KeyG | (Stick 231D:0129 button 12)",
        "ship ToggleCargoScoop \"Cargo scoop out/in\": KeyJ+(held)",
        "ship OrbitLinesToggle \"Orbit lines on/off\": Equal | Backquote",
        "ship FireChaffLauncher \"Launch chaff\": ",
        "srv HeadlightsBuggyButton \"SRV headlights\": (Key_Frobnicate) | Numpad7",
        "srv SteerLeftButton_Buggy \"Steer left button buggy\": mouse:wheel_down",
        "on_foot HumanoidThrowGrenadeButton \"Throw grenade\": KeyQ+KeyE | (Pad lower face button)+(Pad left bumper)",
        "camera PhotoCameraToggle \"Photo camera\": ControlLeft+KeyK | mouse:back",
        "- YawAxisRaw \"Yaw axis raw\": (Stick 231D:0129 X axis)",
    ]);
    assert!(keys.complete, "the file holds every action");
    assert_eq!((keys.preset, keys.layout.as_deref()), (None, Some("en-US")));
    assert_eq!((keys.unknown, keys.unknown_names.as_slice()), (1, ["Key_Frobnicate".to_string()].as_slice()));
}

#[test]
fn elite_names_keys_by_the_letter_in_the_file_s_layout() {
    let us = Letters::american();
    let german = read_with("elite", "elite_german.4.2.binds", &us);
    assert_eq!(lines(&german), [
        "ship ToggleFlightAssist \"Flight assist on/off\": KeyY | KeyZ",
        "ship CycleNextSubsystem \"Next subsystem\": Minus | BracketLeft",
        "ship OrbitLinesToggle \"Orbit lines on/off\": Equal | BracketRight",
        "ship GalaxyMapOpen \"Open galaxy map\": IntlBackslash | Slash",
        "ship SystemMapOpen \"Open system map\": AltRight+Backslash | Backquote",
        "ship FocusLeftPanel \"Go to left panel\": Digit1",
    ]);
    assert_eq!((german.layout.as_deref(), german.unknown), (Some("de-DE"), 0));
    // The file's layout counts, not the one in use.
    let french = Letters::named("fr-FR").unwrap();
    assert_eq!(read_with("elite", "elite_german.4.2.binds", &french), german);
    // French: letters, the digit row by its signs, and M and the comma swapped.
    let fr = |k: &[&str]| elite_keys(&elite(Some("fr-FR"), k), &us);
    assert_eq!(fr(&["Key_A", "Key_Ampersand"]), ("KeyQ | Digit1".into(), 0));
    assert_eq!(fr(&["Key_M", "Key_Comma"]), ("Semicolon | KeyM".into(), 0));
    assert_eq!(fr(&["Key_é", "Key_ExclamationPoint"]), ("Digit2 | Slash".into(), 0));
    // No layout in the file: American, whatever the one in use.
    assert_eq!(elite_keys(&elite(None, &["Key_Z", "Key_Minus"]), &french), ("KeyZ | Minus".into(), 0));
    // A layout Candela has no table of: only names that don't hang on it are placed.
    let (keys, unknown) = elite_keys(&elite(Some("nb-NO"), &["Key_Z", "Key_Plus", "Key_RightAlt"]), &us);
    assert_eq!((keys.as_str(), unknown), ("(Key_Z) | (Key_Plus) | AltRight", 2));
    // Unless it is the one in use, which the service gets from Windows: its letters, not
    // the names of its signs.
    let norwegian = Letters::new(Some("nb-NO".into()), [('z', "KeyZ"), ('+', "Minus")]);
    assert_eq!(elite_keys(&elite(Some("nb-NO"), &["Key_Z", "Key_Plus"]), &norwegian), ("KeyZ | (Key_Plus)".into(), 1));
}

#[test]
fn elite_s_broken_files_say_why() {
    let desc = keys::by_id("elite").unwrap();
    let us = Letters::american();
    let e = keys::read(desc, &fixture("elite_cut.4.2.binds"), &us).unwrap_err();
    assert_eq!(e.line, Some(21), "{e}");
    assert!(e.text.contains("ends in the middle"), "{e}");
    let e = keys::read(desc, b"<Bindings/>", &us).unwrap_err();
    assert_eq!(e.text, "The file doesn't hold Elite Dangerous' key bindings.");
    let e = keys::read(desc, b"<Root><A><Primary Device=\"Keyboard\" Key=\"&custom;\"/></A></Root>", &us).unwrap_err();
    assert!(e.text.contains("entity"), "{e}");
}

// ---------------------------------------------------------------------------
// Minecraft
// ---------------------------------------------------------------------------

#[test]
fn minecraft_s_options_hold_every_key() {
    let keys = read("minecraft", "minecraft_options.txt");
    assert_eq!(lines(&keys), [
        "movement key.forward \"Forward\": KeyW",
        "movement key.left \"Left\": KeyA",
        "movement key.sprint \"Sprint\": ControlLeft",
        "gameplay key.attack \"Hit or mine\": mouse:left",
        "gameplay key.use \"Use or place\": mouse:right",
        "inventory key.hotbar.1 \"Hotbar 1\": Digit1",
        "inventory key.drop \"Drop item\": IntlBackslash",
        // An old id read as its new one.
        "inventory key.swapOffhand \"Swap hands\": KeyF",
        "multiplayer key.chat \"Chat\": mouse:back",
        "multiplayer key.playerlist \"Player list\": (scancode.86)",
        "misc key.smoothCamera \"Smooth camera\": ",
        "misc key.screenshot \"Screenshot\": (key.keyboard.media.play)",
        "debug key.debug.modifier \"Debug key (held with others)\": F3",
        "debug key.debug.overlay \"Debug screen\": F3",
        // Used with the debug modifier's key held.
        "debug key.debug.showHitboxes \"Hitboxes\": F3+KeyB",
        // Mods': Forge's key held with it, a name with spaces.
        "- key.jei.focusSearch \"Jei focus search\": ControlLeft+KeyF",
        "- key.jei.showRecipe \"Jei show recipe\": KeyR",
        "- Open the Mod Screen \"Open the mod screen\": Semicolon",
    ]);
    assert!(keys.complete);
    assert_eq!((&keys.preset, &keys.layout), (&None, &None));
    assert_eq!(keys.unknown_names, ["key.keyboard.media.play", "scancode.86"]);
    let german = Letters::named("de-DE").unwrap();
    assert_eq!(read_with("minecraft", "minecraft_options.txt", &german), keys, "places, whatever the layout");
}

/// Mods name their keys as they like; a `/` in one is part of the name.
#[test]
fn a_minecraft_mod_s_key_keeps_a_slash_in_its_name() {
    let desc = keys::by_id("minecraft").unwrap();
    let file = b"version:3955\nkey_Open/Close Map:key.keyboard.m\nkey_Zoom In/:key.keyboard.z\nkey_/:key.keyboard.x\n";
    let keys = keys::read(desc, file, &Letters::american()).unwrap();
    let names: Vec<&str> = keys.actions.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Open/Close map", "Zoom in/", "/"]);
}

#[test]
fn minecraft_s_cut_or_versionless_file() {
    // Cut off: what is there is read; the last action's key is gone with the rest.
    let keys = read("minecraft", "minecraft_cut.txt");
    let ids: Vec<&str> = keys.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["key.forward", "key.left", "key.sprint", "key.attack", "key.use"]);
    assert!(keys.actions.iter().find(|a| a.id == "key.sprint").unwrap().bindings.is_empty());
    assert!(!keys.complete, "it ends in the middle of a line, so more may be missing");
    let desc = keys::by_id("minecraft").unwrap();
    let e = keys::read(desc, b"autoJump:false\nkey_key.forward:key.keyboard.w\n", &Letters::american()).unwrap_err();
    assert_eq!(e.text, "The file has no `version` line, so the game doesn't use it.");
}

// ---------------------------------------------------------------------------
// Factorio
// ---------------------------------------------------------------------------

#[test]
fn factorio_s_controls_hold_every_key_with_its_default() {
    let keys = read("factorio", "factorio_config.ini");
    assert_eq!(lines(&keys), [
        "movement move-up \"Move up\": KeyW | (Pad up)",
        "basic rotate \"Rotate\" *: KeyT | (Pad X)",
        "basic reverse-rotate \"Reverse rotate\" *: ShiftLeft+KeyT",
        // The player took the key away.
        "basic show-info \"Show info (Alt mode)\" *: ",
        "basic build \"Build\" *: mouse:left | ControlLeft+ShiftLeft+mouse:left",
        "basic mine \"Mine\": mouse:right",
        "advanced shoot-enemy \"Shoot enemy\": (Pad right trigger)+(Pad A)",
        "quickbar quick-bar-button-1 \"Quick bar slot 1\": Digit1",
        "tools undo \"Undo\": ControlLeft+KeyZ",
        "tools larger-terrain-building-area \"Larger tile area\": NumpadAdd",
        "panels toggle-map \"Map\": Tab",
        "misc zoom-in \"Zoom in\": mouse:wheel_up",
        "- fp_toggle_interface \"Fp toggle interface\" *: ControlLeft+KeyR",
        "- helmod-open-close \"Helmod open close\": ControlLeft+F8",
        // A line the game no longer uses, harmless.
        "- quickbar-1 \"Quickbar 1\": (KEY60)",
    ]);
    assert!(keys.complete, "the file holds every control, its default as a comment");
    assert_eq!(keys.unknown_names, ["KEY60"]);
    let german = Letters::named("de-DE").unwrap();
    assert_eq!(read_with("factorio", "factorio_config.ini", &german), keys);
}

#[test]
fn factorio_s_file_cut_before_its_controls() {
    let desc = keys::by_id("factorio").unwrap();
    let bytes = fixture("factorio_config.ini");
    let e = keys::read(desc, &bytes[..90], &Letters::american()).unwrap_err();
    assert_eq!(e.text, "The file has no [controls] part.");
    // Cut in the middle of a line: that key is a name Candela doesn't know.
    let at = bytes.windows(9).position(|w| w == b"CONTROL +").unwrap() + 4;
    let keys = keys::read(desc, &bytes[..at], &Letters::american()).unwrap();
    assert_eq!(lines(&keys).last().unwrap(), "basic build \"Build\" *: mouse:left | (CONT)");
}

// ---------------------------------------------------------------------------
// Mouse buttons
// ---------------------------------------------------------------------------

/// The mouse names a description may give a named button (`left` … `wheel_down`): those
/// the facts give, by game, with the page and line that give each. Any other mouse name
/// comes out by its number (`button6`) or as a name Candela doesn't know.
const KNOWN_MOUSE: &[(&str, &str, &str, &str)] = &[
    ("war_thunder", "Mouse 0", "left", "game-key-files.md:325"),
    ("war_thunder", "Mouse 1", "right", "game-key-files.md:326"),
    ("war_thunder", "Mouse 2", "middle", "game-mouse-buttons.md:16"),
    ("war_thunder", "Mouse 3", "back", "game-mouse-buttons.md:17"),
    ("war_thunder", "Mouse 4", "forward", "game-mouse-buttons.md:18"),
    ("war_thunder", "Mouse 5", "wheel_up", "game-mouse-buttons.md:19"),
    ("war_thunder", "Mouse 6", "wheel_down", "game-mouse-buttons.md:20"),
    ("star_citizen", "mouse1", "left", "game-key-files.md:716"),
    ("star_citizen", "mouse2", "right", "game-key-files.md:717"),
    ("star_citizen", "mouse3", "middle", "game-mouse-buttons.md:21"),
    ("star_citizen", "mouse4", "back", "game-mouse-buttons.md:22"),
    ("star_citizen", "mouse5", "forward", "game-mouse-buttons.md:23"),
    ("star_citizen", "mwheel_up", "wheel_up", "game-mouse-buttons.md:24"),
    ("star_citizen", "mwheel_down", "wheel_down", "game-mouse-buttons.md:24"),
    ("elite", "Mouse_1", "left", "game-key-files.md:1091"),
    ("elite", "Mouse_2", "right", "game-key-files.md:1092"),
    ("elite", "Mouse_3", "middle", "game-mouse-buttons.md:25"),
    ("elite", "Mouse_4", "back", "game-mouse-buttons.md:26"),
    ("elite", "Mouse_5", "forward", "game-mouse-buttons.md:27"),
    ("elite", "Pos_Mouse_ZAxis", "wheel_up", "game-mouse-buttons.md:28"),
    ("elite", "Neg_Mouse_ZAxis", "wheel_down", "game-mouse-buttons.md:28"),
    ("minecraft", "key.mouse.left", "left", "game-key-files.md:1378"),
    ("minecraft", "key.mouse.1", "left", "game-key-files.md:1378"),
    ("minecraft", "key.mouse.right", "right", "game-key-files.md:1379"),
    ("minecraft", "key.mouse.middle", "middle", "game-mouse-buttons.md:29"),
    ("minecraft", "key.mouse.4", "back", "game-mouse-buttons.md:30"),
    ("minecraft", "key.mouse.5", "forward", "game-mouse-buttons.md:31"),
    ("factorio", "mouse-button-1", "left", "game-key-files.md:1608"),
    ("factorio", "mouse-button-2", "right", "game-key-files.md:1609"),
    ("factorio", "mouse-button-3", "middle", "game-mouse-buttons.md:32"),
    ("factorio", "mouse-button-4", "back", "game-mouse-buttons.md:33"),
    ("factorio", "mouse-button-5", "forward", "game-mouse-buttons.md:34"),
    ("factorio", "mouse-wheel-up", "wheel_up", "game-mouse-buttons.md:35"),
    ("factorio", "mouse-wheel-down", "wheel_down", "game-mouse-buttons.md:35"),
];

#[test]
fn a_mouse_button_is_named_only_where_the_facts_give_it() {
    for desc in keys::builtin() {
        for (name, value) in &desc.names {
            let Some(button) = value.strip_prefix("mouse:") else { continue };
            if keys::MOUSE_BUTTONS.contains(&button) {
                let known = KNOWN_MOUSE.iter().any(|(g, n, b, _)| *g == desc.id && n.eq_ignore_ascii_case(name) && *b == button);
                assert!(known, "{}: `{name}` as `{button}`, which no fact gives", desc.id);
            }
        }
    }
    // And each one the facts give is there, as they give it.
    for (game, name, button, line) in KNOWN_MOUSE {
        let desc = keys::by_id(game).unwrap();
        let key = if desc.keys.any_case { name.to_lowercase() } else { name.to_string() };
        assert_eq!(desc.names.get(&key).map(String::as_str), Some(format!("mouse:{button}").as_str()), "{game} `{name}` ({line})");
    }
    // What the facts leave open is not named: Minecraft's old `key.mouse.2` and `.3`.
    let minecraft = keys::by_id("minecraft").unwrap();
    let keys = keys::read(minecraft, b"version:3955\nkey_key.debug.overlay:key.keyboard.f3\nkey_key.pickItem:key.mouse.2\n", &Letters::american()).unwrap();
    assert_eq!(keys.unknown_names, ["key.mouse.2"]);
}
